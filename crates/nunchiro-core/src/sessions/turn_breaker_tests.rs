//! Breaker tests for the turns of a Claude session, written from the task text alone. Hooks and transcript records tell
//! the core about the same turns, in an order that no one controls. Each case states what the core knows after each
//! batch: whether the session works, how many turns are finished, the lines its lead got, and whether a waiting message
//! is still held. A hook names its turn by `prompt_id`; a user record has that name as `promptId`, beside a `uuid` of
//! its own; the records of the model's answers have neither.
use super::tests::{Fix, statuses};
use super::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

const MAIL: &str = "waiting words";

/// One thing that reaches the core about turn `n`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ev {
    /// The prompt hook.
    P(u64),
    /// The Stop hook.
    S(u64),
    /// A batch with all records of the turn.
    R(u64),
    /// A batch with its prompt record only.
    Rp(u64),
    /// A batch with the records after its prompt.
    Re(u64),
}
use Ev::*;

/// A worker, and its lead, which is in a turn, so each line for it stays in its queue.
struct Seat {
    f: Fix,
    lead: String,
    worker: String,
    /// Turn `n` happens in the second `n` after this time.
    base: u64,
    /// When the next batch is read: later than all that came before it.
    clock: u64,
    file: u64,
    end: u64,
    /// The turns and lines at the last look; `None`: the lines are not checked.
    told: Option<(u64, usize)>,
    mail: bool,
}
impl Seat {
    fn new(name: &str) -> Self {
        let (mut f, lead, worker) = Fix::pair(&format!("turn-{name}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        let entry = f.core.entries.get_mut(&worker).unwrap();
        entry.meta.kind = AgentKind::Claude;
        entry.meta.parent = Some(lead.clone());
        // Young enough that a prompt hook is not refused as an old one.
        let base = queue::now_ms() - 60_000;
        let mut seat = Self {
            f,
            lead,
            worker,
            base,
            clock: base,
            file: 0,
            end: 0,
            told: None,
            mail: false,
        };
        seat.fresh();
        seat.told = Some((0, 0));
        seat
    }
    /// The worker as at its start, for the next order of a table. The lead's lines are not checked from here.
    fn fresh(&mut self) {
        let queue = &mut self.f.core.queue;
        queue.retain_sessions(|id| id != self.worker).unwrap();
        (queue.register(&self.worker, AgentKind::Claude, self.base)).unwrap();
        self.clock = self.base;
        self.file += 1;
        self.end = 0;
        self.told = None;
    }
    fn at(&self, turn: u64, ms: u64) -> u64 {
        self.base + turn * 1000 + ms
    }
    fn hook(&mut self, id: &str, at: u64, event: &str, payload: Value) {
        self.clock = self.clock.max(at);
        let event = queue::journal::Event {
            version: 1,
            event_id: id.into(),
            session_id: self.worker.clone(),
            event: event.into(),
            payload,
            created: at,
        };
        self.f.core.queue.replay(&event).unwrap();
    }
    fn prompt_at(&mut self, turn: u64, at: u64, text: &str) {
        let payload = json!({"prompt_id": format!("p{turn}"), "prompt": text});
        self.hook(&store::new_id().unwrap(), at, "UserPromptSubmit", payload);
    }
    /// A Stop hook of `turn`, with the background tasks that still run.
    fn stop_at(&mut self, turn: u64, at: u64, tasks: &[&str]) {
        self.hook(&store::new_id().unwrap(), at, "Stop", stop(turn, tasks));
    }
    fn read(&mut self, records: &[Value]) {
        self.clock += 1;
        self.end += 1;
        let (key, now) = (format!("file:{}", self.file), self.clock);
        let queue = &mut self.f.core.queue;
        (queue.transcript(&self.worker, key, self.end, records, now)).unwrap();
    }
    /// The transcript is another file now, read from its start.
    fn read_again(&mut self, records: &[Value]) {
        self.file += 1;
        self.end = 0;
        self.read(records);
    }
    fn feed(&mut self, ev: Ev) {
        match ev {
            P(n) => self.prompt_at(n, self.at(n, 0), "go"),
            S(n) => self.stop_at(n, self.at(n, 500), &[]),
            R(n) | Rp(n) | Re(n) => {
                let all = self.records(n);
                self.clock = self.clock.max(self.at(n, 420));
                self.read(match ev {
                    Rp(_) => &all[..1],
                    Re(_) => &all[1..],
                    _ => &all,
                });
            }
        }
    }
    /// What Claude writes in turn `n`: the prompt, a tool's result, the answer that ends it, and its duration.
    fn records(&self, n: u64) -> Vec<Value> {
        vec![
            user(self.at(n, 10), &format!("u{n}"), n, "go"),
            tool_result(self.at(n, 200), n),
            answer(self.at(n, 400), &format!("m{n}")),
            duration(self.at(n, 420)),
        ]
    }
    fn restart(&mut self) {
        self.f.core.queue.flush().unwrap();
        self.f.core.queue = queue::Queue::open(&self.f.home).unwrap();
    }
    fn state(&self) -> (bool, u64) {
        let a = self.f.core.queue.attention(&self.worker);
        (a.working, a.completion_seq)
    }
    fn note(&self) -> bool {
        let items = self.f.core.queue.items_of(&self.worker);
        items.iter().any(|i| i.kind == queue::Kind::Background)
    }
    /// A message for the worker, which waits for the end of its turn.
    fn mail(&mut self) {
        let (id, text) = (self.worker.clone(), MAIL.into());
        let req = SessionReq::AgentPrompt { id, text };
        self.f.core.handle(req.into()).unwrap();
        self.mail = true;
    }
    /// The state after a batch: the lead got one line for each turn that ended since the last look, and a message waits
    /// exactly as long as the session works.
    fn look(&mut self, why: &str, working: bool, turns: u64) {
        assert_eq!(self.state(), (working, turns), "(working, turns): {why}");
        self.side(why, working, turns);
    }
    /// A state that the events so far do not settle: only the number of turns is bounded.
    fn between(&mut self, why: &str, turns: RangeInclusive<u64>) {
        let (_, now) = self.state();
        assert!(turns.contains(&now), "{now} turns, not {turns:?}: {why}");
        if self.told.is_some() {
            self.f.core.wake_parents();
            self.told = Some((now, self.lines()));
        }
    }
    fn lines(&self) -> usize {
        let all = statuses(&self.f, &self.lead);
        let ended = |(text, _): &&(String, String)| text.starts_with("worker w1 ended a turn");
        all.iter().filter(ended).count()
    }
    fn side(&mut self, why: &str, working: bool, turns: u64) {
        if let Some((before, lines)) = self.told {
            self.f.core.wake_parents();
            self.f.core.wake_parents();
            let (new, ended) = (self.lines() - lines, turns - before);
            // Turns that end in one batch are told at one look, so one line may stand for them.
            let right = if ended < 2 {
                new as u64 == ended
            } else {
                new > 0 && new as u64 <= ended
            };
            assert!(right, "{new} lines for {ended} ended turns: {why}");
            self.told = Some((turns, lines + new));
        }
        if self.mail {
            self.f.core.deliver().unwrap();
            let queue = &self.f.core.entries[&self.worker].meta.send_queue;
            let held = queue
                .iter()
                .any(|s| s.content == MAIL && s.status == "queued");
            assert_eq!(held, working, "the message waits while a turn works: {why}");
            self.mail = working;
        }
    }
    /// Feeds each event and looks after it.
    fn walk(&mut self, steps: &[(Ev, bool, u64)]) {
        for (n, (ev, working, turns)) in steps.iter().enumerate() {
            self.feed(*ev);
            self.look(&format!("step {n}, {ev:?}"), *working, *turns);
        }
    }
}

fn stop(turn: u64, tasks: &[&str]) -> Value {
    let running = |id: &&str| json!({"id": id, "status": "running"});
    let tasks: Vec<Value> = tasks.iter().map(running).collect();
    json!({"prompt_id": format!("p{turn}"), "background_tasks": tasks, "last_assistant_message": format!("answer {turn}")})
}
/// Epoch ms as a transcript writes it (days to a date: Howard Hinnant's civil_from_days).
fn iso(ms: u64) -> String {
    let (days, day) = (ms / 86_400_000, ms % 86_400_000);
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    let (s, ms) = (day / 1000, day % 1000);
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{ms:03}Z")
}
fn user(at: u64, uuid: &str, turn: u64, text: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "promptId": format!("p{turn}"), "timestamp": iso(at),
        "message": {"role": "user", "content": text}})
}
/// A user record that Claude writes itself.
fn own(at: u64, uuid: &str, turn: u64, text: &str) -> Value {
    let mut v = user(at, uuid, turn, text);
    v["isMeta"] = true.into();
    v
}
fn feedback(at: u64, turn: u64) -> Value {
    let text = "Stop hook feedback:\n[check.sh]: the list is not complete";
    own(at, &format!("f{turn}"), turn, text)
}
fn image_note(at: u64, turn: u64) -> Value {
    let text = "[Image: source: /tmp/example.png]";
    own(at, &format!("i{turn}"), turn, text)
}
fn interrupt(at: u64, turn: u64) -> Value {
    user(
        at,
        &format!("x{turn}"),
        turn,
        "[Request interrupted by user]",
    )
}
fn tool_result(at: u64, turn: u64) -> Value {
    let mut v = user(at, &format!("r{turn}"), turn, "");
    v["message"]["content"] =
        json!([{"type": "tool_result", "tool_use_id": format!("c{turn}"), "content": "ok"}]);
    v
}
fn answer(at: u64, message: &str) -> Value {
    json!({"type": "assistant", "uuid": format!("a-{message}"), "timestamp": iso(at), "message": {"id": message,
        "role": "assistant", "stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}]}})
}
fn system(at: u64, subtype: &str, content: &str) -> Value {
    json!({"type": "system", "subtype": subtype, "uuid": format!("{subtype}-{at}"), "timestamp": iso(at),
        "content": content})
}
fn duration(at: u64) -> Value {
    system(at, "turn_duration", "")
}
/// What /compact asked at `at` writes when it has ended, in the order of the file: the command's own record comes after
/// the boundary and has an earlier time (98 of 98 real ones, by up to 144 s).
fn compacted(at: u64, turn: u64) -> Vec<Value> {
    let mut summary = user(
        at + 300,
        &format!("s{turn}"),
        turn,
        "The summary of before.",
    );
    summary["isCompactSummary"] = true.into();
    let command =
        "<command-name>/compact</command-name>\n<command-message>compact</command-message>";
    let answer = "<local-command-stdout>Compacted</local-command-stdout>";
    vec![
        system(at + 300, "compact_boundary", "Conversation compacted"),
        summary,
        user(at, &format!("k{turn}"), turn, command),
        user(at + 310, &format!("o{turn}"), turn, answer),
    ]
}
/// Every way to put `late` between `hooks`, each list in its own order.
fn orders(hooks: &[Ev], late: &[Ev]) -> Vec<Vec<Ev>> {
    match (hooks, late) {
        ([], rest) | (rest, []) => vec![rest.to_vec()],
        ([h, hooks_left @ ..], [l, late_left @ ..]) => {
            let put = |first: Ev, rest: Vec<Vec<Ev>>| {
                rest.into_iter().map(move |mut order| {
                    order.insert(0, first);
                    order
                })
            };
            put(*h, orders(hooks_left, late))
                .chain(put(*l, orders(hooks, late_left)))
                .collect()
        }
    }
}
fn turn_of(ev: Ev) -> u64 {
    match ev {
        P(n) | S(n) | R(n) | Rp(n) | Re(n) => n,
    }
}
/// Walks an order in which each turn's prompt hook comes first and the hooks keep their order. The newest prompt's turn
/// works until its first end of either source; every turn before it has ended.
fn check_order(p: &mut Seat, order: &[Ev]) {
    p.fresh();
    let (mut newest, mut ended) = (0, false);
    for (n, ev) in order.iter().enumerate() {
        p.feed(*ev);
        match ev {
            P(turn) => (newest, ended) = (*turn, false),
            S(turn) | R(turn) | Re(turn) => ended |= *turn == newest,
            Rp(_) => {}
        }
        let turns = newest - u64::from(!ended);
        p.look(&format!("{order:?}, step {n}"), !ended, turns);
    }
}
/// No record of a turn is there before its prompt hook ran.
fn possible(order: &[Ev]) -> bool {
    let first = |ev: Ev| order.iter().position(|e| *e == ev);
    let read = |ev: &&Ev| matches!(ev, R(_) | Rp(_) | Re(_));
    (order.iter().filter(read)).all(|ev| first(P(turn_of(*ev))) < first(*ev))
}

// Point 1: one real turn counts once.

#[test]
fn one_turn_counts_once_in_every_order() {
    let mut p = Seat::new("one");
    let hooks = [[P(1), S(1)], [S(1), P(1)]];
    for order in hooks.iter().flat_map(|h| orders(h, &[Rp(1), Re(1)])) {
        // Limit: a prompt hook that is slower than all records of its turn, and then a Stop hook, are one line too many.
        let at = |ev: Ev| order.iter().position(|e| *e == ev);
        if at(Re(1)) < at(P(1)) && at(P(1)) < at(S(1)) {
            continue;
        }
        p.fresh();
        let mut seen = vec![];
        for ev in &order {
            p.feed(*ev);
            seen.push(*ev);
            let why = format!("{order:?} after {ev:?}");
            let prompt = seen.contains(&P(1)) || seen.contains(&Rp(1));
            let end = seen.contains(&S(1)) || seen.contains(&Re(1));
            let first_is_stop = order[0] == S(1);
            match (prompt, end) {
                (true, false) => p.look(&why, true, 0),
                (true, true) if !first_is_stop => p.look(&why, false, 1),
                // A Stop with no prompt before it: the core may wait for the rest.
                _ => p.between(&why, 0..=1),
            }
        }
        p.look(&format!("{order:?}, all"), false, 1);
    }
}

#[test]
fn three_turns_with_late_records_in_every_order() {
    let mut p = Seat::new("three");
    let hooks = [P(1), S(1), P(2), S(2), P(3), S(3)];
    let all = orders(&hooks, &[R(1), R(2), R(3)]);
    for order in all.iter().filter(|o| possible(o)) {
        check_order(&mut p, order);
    }
}

#[test]
fn two_turns_with_split_records_in_every_order() {
    let mut p = Seat::new("split");
    let hooks = [P(1), S(1), P(2), S(2)];
    let all = orders(&hooks, &[Rp(1), Re(1), Rp(2), Re(2)]);
    for order in all.iter().filter(|o| possible(o)) {
        check_order(&mut p, order);
    }
}

/// Turn 1 is told by hooks only, turn 2 by records only, turn 3 by hooks only; then the other source tells each again.
#[test]
fn each_turn_from_another_source_counts_once() {
    let mut p = Seat::new("sources");
    p.walk(&[
        (P(1), true, 0),
        (S(1), false, 1),
        (Rp(2), true, 1),
        (Re(2), false, 2),
        (P(3), true, 2),
    ]);
    p.mail();
    p.walk(&[
        (R(1), true, 2),
        (P(2), true, 2),
        (S(2), true, 2),
        (Rp(3), true, 2),
        (S(3), false, 3),
        (Re(3), false, 3),
    ]);
}

/// No hook ever comes. The answer that ends a turn and the duration after it are two records of one end.
#[test]
fn three_turns_from_records_alone() {
    let mut p = Seat::new("records");
    for n in 1..=3 {
        let all = p.records(n);
        for (i, record) in all.iter().enumerate() {
            p.read(std::slice::from_ref(record));
            let ended = i >= 2;
            p.look(
                &format!("turn {n}, record {i}"),
                !ended,
                n - u64::from(!ended),
            );
        }
    }
}

/// The records are read first; both hooks of a turn come only when the next turn works.
#[test]
fn slow_hooks_after_the_records_add_no_turn() {
    let mut p = Seat::new("slow-hooks");
    p.walk(&[(Rp(1), true, 0), (Re(1), false, 1), (Rp(2), true, 1)]);
    p.mail();
    p.walk(&[
        (P(1), true, 1),
        (S(1), true, 1),
        (P(2), true, 1),
        (Re(2), false, 2),
        (S(2), false, 2),
        (Rp(3), true, 2),
        (S(3), false, 3),
        (P(3), false, 3),
        (Re(3), false, 3),
    ]);
}

// Point 2: an event from before the prompt of the working turn changes nothing.

/// Turns 1 and 2 are read record by record while turn 3 works.
#[test]
fn old_records_one_by_one_hold_the_message() {
    let mut p = Seat::new("old-records");
    p.walk(&[
        (P(1), true, 0),
        (S(1), false, 1),
        (P(2), true, 1),
        (S(2), false, 2),
        (P(3), true, 2),
    ]);
    p.mail();
    for n in 1..=2 {
        for (i, record) in p.records(n).iter().enumerate() {
            p.read(std::slice::from_ref(record));
            p.look(&format!("old turn {n}, record {i}"), true, 2);
        }
    }
    p.walk(&[(Rp(3), true, 2), (Re(3), false, 3), (S(3), false, 3)]);
}

/// One batch holds two ended turns and the start of the third, which works.
#[test]
fn one_batch_over_three_turns_leaves_the_last_working() {
    let mut p = Seat::new("one-batch");
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (P(2), true, 1)]);
    p.walk(&[(S(2), false, 2), (P(3), true, 2)]);
    p.mail();
    let batch = [p.records(1), p.records(2), p.records(3)[..2].to_vec()].concat();
    p.read(&batch);
    p.look("two old turns and the start of this one", true, 2);
    p.walk(&[(S(3), false, 3), (Re(3), false, 3)]);
    // The same batch with no hook at all.
    p.fresh();
    p.read(&batch);
    p.look("from records alone", true, 2);
    p.walk(&[(P(3), true, 2), (S(3), false, 3)]);
}

/// The Stop hook of turn 1 comes again: the same event, a copy, and a copy that is stamped after the prompt of turn 2.
#[test]
fn a_stop_that_comes_again_ends_no_newer_turn() {
    let mut p = Seat::new("stop-again");
    p.feed(P(1));
    let (at, id) = (p.at(1, 500), store::new_id().unwrap());
    p.hook(&id, at, "Stop", stop(1, &[]));
    p.look("turn 1", false, 1);
    p.feed(P(2));
    p.mail();
    p.hook(&id, at, "Stop", stop(1, &[]));
    p.look("the same event", true, 1);
    p.stop_at(1, at, &[]);
    p.look("a copy", true, 1);
    p.stop_at(1, p.at(2, 100), &[]);
    p.look("a copy with a later stamp", true, 1);
    p.restart();
    p.hook(&id, at, "Stop", stop(1, &[]));
    p.look("the same event after a restart", true, 1);
    p.walk(&[(S(2), false, 2), (S(1), false, 2), (R(2), false, 2)]);
}

/// The Stop hook of turn 1 is slower than the prompt hook of turn 2, which it does not end. Known: turn 1 has no count.
#[test]
fn a_stop_overtaken_by_the_next_prompt_does_not_end_it() {
    for restart in [false, true] {
        let mut p = Seat::new(&format!("overtaken-{restart}"));
        p.walk(&[(P(1), true, 0)]);
        p.feed(P(2));
        p.between("the end of turn 1 is not known yet", 0..=1);
        assert!(p.state().0, "turn 2 works");
        if restart {
            p.restart();
        }
        p.feed(S(1));
        p.between("turn 1 ended", 0..=1);
        let (_, n) = p.state();
        p.mail();
        p.look("the late Stop hook", true, n);
        p.walk(&[(R(1), true, n), (S(2), false, n + 1), (R(2), false, n + 1)]);
    }
}

// Point 3: no real turn is lost.

/// The core starts again after each step of a mixed order, and once after every step.
#[test]
fn a_restart_at_any_step_changes_nothing() {
    let steps = [
        (P(1), true, 0),
        (Rp(1), true, 0),
        (S(1), false, 1),
        (P(2), true, 1),
        (Re(1), true, 1),
        (Rp(2), true, 1),
        (Re(2), false, 2),
        (P(3), true, 2),
        (S(2), true, 2),
        (S(3), false, 3),
        (R(3), false, 3),
    ];
    let mut p = Seat::new("restart");
    for cut in 0..=steps.len() {
        p.fresh();
        for (n, (ev, working, turns)) in steps.into_iter().enumerate() {
            p.feed(ev);
            if n == cut || cut == steps.len() {
                p.restart();
            }
            let why = format!("restart at {cut}, step {n}, {ev:?}");
            p.look(&why, working, turns);
        }
    }
}

/// An interrupt has a record and no Stop hook. The next prompt can come before that record is read.
#[test]
fn an_interrupted_turn_counts_and_does_not_end_the_next() {
    let mut p = Seat::new("interrupt");
    p.walk(&[(P(1), true, 0), (Rp(1), true, 0)]);
    p.read(&[interrupt(p.at(1, 300), 1)]);
    p.look("read in time", false, 1);
    p.walk(&[(P(2), true, 1)]);
    let (asked, cut) = (p.records(2)[0].clone(), interrupt(p.at(2, 300), 2));
    p.feed(P(3));
    p.between("the interrupt is not read yet", 1..=2);
    assert!(p.state().0, "turn 3 works");
    p.read(&[asked, cut, p.records(3)[0].clone()]);
    // Known: turn 2 has no count of its own.
    p.between("the interrupt was read", 1..=2);
    let (_, n) = p.state();
    p.mail();
    p.read(&[tool_result(p.at(3, 200), 3)]);
    p.look("turn 3 goes on", true, n);
    p.walk(&[(S(3), false, n + 1), (Re(3), false, n + 1)]);
}

/// A prompt typed while turn 1 works, which Claude takes into that turn: one end, whichever name its Stop hook has.
#[test]
fn a_prompt_taken_into_the_turn_leaves_nothing_working() {
    for name in [1, 2] {
        let mut p = Seat::new(&format!("steer-{name}"));
        p.walk(&[(P(1), true, 0), (Rp(1), true, 0)]);
        p.prompt_at(2, p.at(1, 100), "and this");
        p.look("typed during the turn", true, 0);
        p.mail();
        p.read(&[
            json!({"type": "attachment", "uuid": "q1", "timestamp": iso(p.at(1, 150)),
            "attachment": {"type": "queued_command", "prompt": "and this"}}),
        ]);
        p.look("taken into the turn", true, 0);
        p.stop_at(name, p.at(1, 500), &[]);
        p.between("its Stop hook", 0..=1);
        p.feed(Re(1));
        p.look(&format!("all of it, Stop of p{name}"), false, 1);
        p.walk(&[(P(3), true, 1), (S(3), false, 2)]);
    }
}

/// A prompt typed while turn 1 works, which Claude keeps for a turn of its own.
#[test]
fn a_prompt_kept_for_its_own_turn_has_its_own_end() {
    let mut p = Seat::new("kept");
    p.walk(&[(P(1), true, 0)]);
    p.prompt_at(2, p.at(1, 100), "and then this");
    p.look("typed during turn 1", true, 0);
    p.stop_at(1, p.at(1, 500), &[]);
    p.between("turn 1 ended", 0..=1);
    p.read(&[p.records(1), p.records(2)[..1].to_vec()].concat());
    assert_eq!(p.state(), (true, 1), "turn 2 works");
    p.between("turn 2 began", 1..=1);
    p.mail();
    p.walk(&[(S(1), true, 1), (S(2), false, 2), (Re(2), false, 2)]);
}

/// The feedback of a Stop hook makes Claude go on: a turn with the name of the one before it, and no prompt hook. Limit: that
/// name is used up, so the second Stop hook is not taken, and the turn ends with its record.
#[test]
fn stop_hook_feedback_is_a_turn_of_its_own() {
    let mut p = Seat::new("feedback");
    let first = p.records(1)[..3].to_vec();
    let more = [feedback(p.at(1, 520), 1), answer(p.at(1, 800), "m1b")];
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    p.read(&first);
    p.look("the records of the first end", false, 1);
    p.read(&more[..1]);
    p.look("the feedback", true, 1);
    p.mail();
    p.read(&[tool_result(p.at(1, 600), 1)]);
    p.look("it works on", true, 1);
    p.stop_at(1, p.at(1, 850), &[]);
    p.look("the second Stop hook with the same name", true, 1);
    p.read(&more[1..]);
    p.look("the record of the second end", false, 2);
    p.walk(&[(P(2), true, 2), (S(2), false, 3), (R(2), false, 3)]);
}

/// The same feedback turn, read only after both its Stop hooks.
#[test]
fn feedback_read_late_is_counted_once() {
    let mut p = Seat::new("feedback-late");
    let more = vec![feedback(p.at(1, 520), 1), answer(p.at(1, 800), "m1b")];
    let all = [p.records(1)[..3].to_vec(), more].concat();
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    p.stop_at(1, p.at(1, 850), &[]);
    p.between("a second Stop hook with the same name", 1..=2);
    p.read(&all);
    p.between("both turns are read", 2..=2);
    assert!(!p.state().0);
}

/// The note about an image is a second user record of the same prompt. Known: read after the Stop hook it opens a turn.
#[test]
fn an_image_note_is_part_of_its_turn() {
    let mut p = Seat::new("image");
    p.walk(&[(P(1), true, 0), (Rp(1), true, 0)]);
    let note = image_note(p.at(1, 11), 1);
    p.read(std::slice::from_ref(&note));
    p.look("in time", true, 0);
    p.walk(&[(S(1), false, 1), (Re(1), false, 1)]);
    p.walk(&[(P(2), true, 1), (R(2), false, 2), (P(3), true, 2)]);
    p.mail();
    p.read(&[image_note(p.at(2, 12), 2)]);
    p.look("a note of turn 2 in turn 3", true, 2);
    p.walk(&[(S(3), false, 3)]);
}

/// A prompt that Claude writes by itself has no prompt hook. Its Stop hook can also come before its records.
#[test]
fn a_prompt_with_no_hook_is_a_turn() {
    let mut p = Seat::new("own-prompt");
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (R(1), false, 1)]);
    p.read(&[own(p.at(2, 10), "u2", 2, "Do the hourly check.")]);
    p.look("its record", true, 1);
    p.mail();
    p.walk(&[(S(2), false, 2), (Re(2), false, 2)]);
    p.feed(S(3));
    p.between("a Stop hook of an unknown turn", 2..=3);
    let mut all = p.records(3);
    all[0] = own(p.at(3, 10), "u3", 3, "Do the hourly check.");
    p.read(&all);
    assert_eq!(p.state(), (false, 3));
}

/// /compact at the prompt ends once, though its own record follows the boundary that ended it.
#[test]
fn compact_at_the_prompt_is_one_turn() {
    let mut p = Seat::new("compact");
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    p.prompt_at(2, p.at(2, 0), "/compact");
    p.look("/compact runs", true, 1);
    p.mail();
    p.read(&compacted(p.at(2, 10), 2));
    p.look("/compact ended", false, 2);
}

/// The records of /compact are read late: they do not end the turn that works.
#[test]
fn late_records_of_compact_do_not_end_the_next_turn() {
    let mut p = Seat::new("compact-late");
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (R(1), false, 1)]);
    p.prompt_at(2, p.at(2, 0), "/compact");
    p.look("/compact runs", true, 1);
    p.feed(P(3));
    p.between("the next prompt", 1..=2);
    let (_, n) = p.state();
    p.mail();
    p.read(&compacted(p.at(2, 10), 2));
    p.look("the late records of /compact", true, n);
    p.walk(&[(S(3), false, n + 1), (R(3), false, n + 1)]);
}

/// Claude compacts by itself inside turn 1: the turn goes on. The same records are read late in turn 2.
#[test]
fn a_compaction_inside_a_turn_ends_nothing() {
    let mut p = Seat::new("auto-compact");
    p.walk(&[(P(1), true, 0), (Rp(1), true, 0)]);
    p.read(&compacted(p.at(1, 100), 1)[..2]);
    p.look("inside turn 1", true, 0);
    p.walk(&[(S(1), false, 1), (P(2), true, 1)]);
    p.mail();
    p.read(
        &[
            compacted(p.at(1, 200), 1)[..2].to_vec(),
            p.records(1)[1..].to_vec(),
        ]
        .concat(),
    );
    p.look("late, in turn 2", true, 1);
    p.walk(&[(Rp(2), true, 1), (S(2), false, 2), (Re(2), false, 2)]);
}

/// A resumed session goes on with the count, and its transcript, which has the old turns, is read from its start. Known: an
/// old turn that no Stop hook ended counts again when the session is idle.
#[test]
fn a_resumed_session_counts_no_old_turn_again() {
    for asked_first in [false, true] {
        let mut p = Seat::new(&format!("resume-{asked_first}"));
        p.walk(&[(P(1), true, 0), (S(1), false, 1), (R(1), false, 1)]);
        p.walk(&[(P(2), true, 1), (S(2), false, 2), (R(2), false, 2)]);
        let old = [p.records(1), p.records(2)].concat();
        let next = "resumed1";
        p.f.core.queue.prepare_resume(&p.worker, next).unwrap();
        (p.worker, p.told) = (next.into(), None);
        p.look("the resumed session", false, 2);
        if asked_first {
            p.walk(&[(P(3), true, 2)]);
        }
        p.read_again(&old);
        p.look("the old turns", asked_first, 2);
        if !asked_first {
            p.walk(&[(P(3), true, 2)]);
        }
        p.walk(&[(Rp(3), true, 2), (S(3), false, 3), (Re(3), false, 3)]);
    }
}

/// The process of turn 2 ended in the turn, so its records have a start and no end. The session goes on idle in a new
/// run, and the transcript is read again from its start. Limit: the old start opens a turn. The next real turn ends it.
#[test]
fn an_old_turn_with_no_end_ends_with_the_next_one() {
    let mut p = Seat::new("no-end");
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    p.walk(&[(P(2), true, 1), (Rp(2), true, 1)]);
    let old = [p.records(1), p.records(2)[..2].to_vec()].concat();
    p.f.core.queue.close(&p.worker, false).unwrap();
    p.f.core
        .queue
        .prepare_resume(&p.worker, "resumed1")
        .unwrap();
    (p.worker, p.told) = ("resumed1".into(), None);
    p.look("the new run", false, 1);
    p.read_again(&old);
    p.look("the old records", true, 1);
    p.walk(&[(P(3), true, 1), (S(3), false, 2), (R(3), false, 2)]);
}

/// The transcript is read again from its start: with the session idle, with turn 4 working, and after a restart.
#[test]
fn a_transcript_read_again_counts_nothing_twice() {
    let mut p = Seat::new("again");
    // Known: a turn that no Stop hook ended counts again when the session is idle. These all had one.
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (R(1), false, 1)]);
    p.walk(&[(P(2), true, 1), (S(2), false, 2)]);
    p.walk(&[(P(3), true, 2), (S(3), false, 3)]);
    let old = [p.records(1), p.records(2), p.records(3)].concat();
    p.read_again(&old);
    p.look("idle", false, 3);
    p.feed(P(4));
    p.look("turn 4", true, 3);
    p.mail();
    p.read_again(&old);
    p.look("in turn 4", true, 3);
    p.restart();
    p.read_again(&[old.clone(), p.records(4)[..1].to_vec()].concat());
    p.look("after a restart, with the prompt of turn 4", true, 3);
    p.walk(&[(S(4), false, 4)]);
    p.read_again(&[]);
    for (n, record) in [old, p.records(4)].concat().iter().enumerate() {
        p.read(std::slice::from_ref(record));
        p.look(&format!("one by one, record {n}"), false, 4);
    }
}

/// The clock goes back by a minute between two turns, then inside a turn. The hooks with the earlier time are not taken:
/// the records open and end these turns.
#[test]
fn a_clock_that_goes_back_loses_no_turn() {
    let mut p = Seat::new("clock");
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    let old = p.records(1);
    p.base -= 60_000;
    p.clock = p.at(2, 0);
    p.feed(P(2));
    p.between("the prompt hook of turn 2", 1..=1);
    p.read(&[old, p.records(2)[..1].to_vec()].concat());
    p.look("turn 1, written by the old clock, and prompt 2", true, 1);
    p.mail();
    p.feed(S(2));
    p.between("the Stop hook of turn 2", 1..=2);
    p.walk(&[(Re(2), false, 2), (Rp(3), true, 2), (Re(3), false, 3)]);
    p.walk(&[(Rp(4), true, 3)]);
    p.base -= 30_000;
    p.clock = p.at(4, 500);
    p.walk(&[(Re(4), false, 4), (Rp(5), true, 4), (Re(5), false, 5)]);
}

// Point 4: a late Stop hook with background tasks.

/// The Stop hook of turn 1 says that a task runs, and comes when turn 2 works.
#[test]
fn a_late_stop_with_a_task_does_not_bind_it_to_the_next_turn() {
    for (n, (records, restart)) in [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        let mut p = Seat::new(&format!("late-task-{n}"));
        p.walk(&[(P(1), true, 0)]);
        if records {
            p.walk(&[(R(1), false, 1)]);
        }
        p.feed(P(2));
        p.between("turn 2 began", 0..=1);
        p.stop_at(1, p.at(1, 500), &["b1"]);
        // Known: the Stop is dropped whole, so turn 1 has no count without its records, and the note is not kept.
        p.between("turn 1 ended", 0..=1);
        let (_, n) = p.state();
        p.mail();
        p.look("the late Stop hook", true, n);
        if restart {
            p.restart();
            p.look("after a restart", true, n);
        }
        // A Stop that is held for a task settles after a minute; this one holds nothing.
        let live = BTreeSet::from([p.worker.clone()]);
        let later = p.clock + 200_000;
        p.f.core.queue.tick(later, u64::MAX, &live).unwrap();
        p.look("the clock does not end turn 2", true, n);
        let ended = json!({"agent_id": "b1"});
        let id = store::new_id().unwrap();
        p.hook(&id, p.at(2, 100), "SubagentStop", ended);
        p.look("the end of the task does not end turn 2", true, n);
        p.walk(&[(S(2), false, n + 1), (R(2), false, n + 1)]);
        assert!(!p.note(), "the task ended");
    }
}

/// The task of turn 1 runs on when turn 2 ends with no task of its own: turn 2 is not held for it.
#[test]
fn the_end_of_the_next_turn_does_not_wait_for_the_old_task() {
    let mut p = Seat::new("old-task");
    p.walk(&[(P(1), true, 0), (R(1), false, 1), (P(2), true, 1)]);
    p.stop_at(1, p.at(1, 500), &["b1", "b2"]);
    p.look("the late Stop hook", true, 1);
    p.mail();
    p.walk(&[(Rp(2), true, 1), (Re(2), false, 2), (S(2), false, 2)]);
    p.walk(&[(P(3), true, 2)]);
    p.stop_at(1, p.at(1, 500), &["b1", "b2"]);
    p.look("the same Stop hook two turns later", true, 2);
    p.walk(&[(S(3), false, 3)]);
}

/// The records ended turn 1, then its Stop hook brings the task, with no new prompt: the note stays, the count too.
#[test]
fn a_stop_with_a_task_after_the_records_keeps_the_note() {
    let mut p = Seat::new("note");
    p.walk(&[(P(1), true, 0), (R(1), false, 1)]);
    p.stop_at(1, p.at(1, 500), &["b1"]);
    p.between("the Stop hook after the records", 1..=1);
    assert!(p.note(), "the note about the task is kept");
    let done = "<task-notification><task-id>b1</task-id><status>completed</status>";
    p.read(&[
        json!({"type": "attachment", "uuid": "q1", "timestamp": iso(p.at(1, 700)),
        "attachment": {"type": "queued_command", "prompt": done}}),
    ]);
    assert_eq!(p.state(), (false, 1), "turn 1 is not counted again");
    assert!(!p.note(), "the task ended");
    p.between("the task ended", 1..=1);
    p.walk(&[(P(2), true, 1), (S(2), false, 2)]);
}

// Point 5: files of an older core.

/// The fields that a core wrote for a session before this change.
const OLD_FIELDS: [&str; 15] = [
    "last_event_at",
    "tasks",
    "kind",
    "attention",
    "items",
    "transcript_key",
    "transcript_offset",
    "transcript_discarding",
    "turn",
    "finished",
    "stop_pending",
    "stop_at",
    "registered",
    "local_command",
    "worked",
];
impl Seat {
    /// The core starts on a file that has only `fields` for the worker, with `set` in them.
    fn start_on_old_file(&mut self, fields: &[&str], set: Value) {
        self.f.core.queue.flush().unwrap();
        let path = self.f.home.join("queue.json");
        let mut disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let state = disk["sessions"][&self.worker].as_object_mut().unwrap();
        state.retain(|name, _| fields.contains(&name.as_str()));
        state.extend(set.as_object().unwrap().clone());
        fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
        self.f.core.queue = queue::Queue::open(&self.f.home).unwrap();
    }
}

/// An older core stopped while turn 2 worked. Known: a turn stored by the `uuid` of its record ends late.
#[test]
fn a_turn_in_an_old_file_ends() {
    for (n, (turn, first)) in [("p2", "p1"), ("p2", "u1")].into_iter().enumerate() {
        let mut p = Seat::new(&format!("old-file-{n}"));
        p.walk(&[(P(1), true, 0), (S(1), false, 1), (P(2), true, 1)]);
        p.mail();
        p.start_on_old_file(&OLD_FIELDS, json!({"turn": turn, "finished": [first]}));
        p.look(&format!("{turn} in the file"), true, 1);
        p.walk(&[(S(2), false, 2), (P(3), true, 2), (S(3), false, 3)]);
    }
    // The open turn has the `uuid` of its record. Its Stop hook names another turn; its records end it.
    let mut p = Seat::new("old-file-uuid");
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (P(2), true, 1)]);
    p.mail();
    p.start_on_old_file(&OLD_FIELDS, json!({"turn": "u2", "finished": ["u1"]}));
    p.look("u2 in the file", true, 1);
    p.walk(&[(S(2), true, 1), (Re(2), false, 2), (P(3), true, 2)]);
    p.walk(&[(S(3), false, 3), (R(3), false, 3)]);
    // The oldest file has no name of a turn at all.
    let mut p = Seat::new("oldest-file");
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (P(2), true, 1)]);
    p.start_on_old_file(&["kind", "attention", "items"], json!({}));
    p.look("no name in the file", true, 1);
    p.walk(&[(S(2), false, 2), (P(3), true, 2), (R(3), false, 3)]);
}

/// An older core held the Stop of turn 1 for a task: after its time it settles as before, once.
#[test]
fn a_held_stop_in_an_old_file_settles() {
    let mut p = Seat::new("old-held");
    p.walk(&[(P(1), true, 0)]);
    p.stop_at(1, p.at(1, 500), &["b1"]);
    p.look("held for the task", true, 0);
    p.start_on_old_file(&OLD_FIELDS, json!({"turn": "p1"}));
    p.look("held in the old file", true, 0);
    assert!(p.note(), "the note is in the old file");
    let live = BTreeSet::from([p.worker.clone()]);
    let later = p.at(1, 500) + queue::HELD_STOP_MS;
    p.f.core.queue.tick(later, u64::MAX, &live).unwrap();
    p.look("settled", false, 1);
    p.walk(&[(S(1), false, 1), (P(2), true, 1)]);
}

// Part 2: written with the change in view.

/// A prompt typed while turn 1 works, as a real hook tells it: with the id of the running turn. Its record has an id of
/// its own, and is the only start of its turn.
#[test]
fn a_typed_prompt_with_the_running_id_has_its_own_turn() {
    let mut p = Seat::new("typed");
    p.walk(&[(P(1), true, 0), (Rp(1), true, 0)]);
    p.prompt_at(1, p.at(1, 100), "and then this");
    p.look("typed during turn 1", true, 0);
    p.walk(&[(S(1), false, 1), (Re(1), false, 1), (Rp(2), true, 1)]);
    p.mail();
    p.walk(&[(S(1), true, 1), (S(2), false, 2), (Re(2), false, 2)]);
    // The records of both are read before the Stop hook of the first.
    p.walk(&[(P(3), true, 2)]);
    p.prompt_at(3, p.at(3, 100), "and then this");
    p.walk(&[(Rp(3), true, 2), (Re(3), false, 3), (Rp(4), true, 3)]);
    p.walk(&[(S(3), true, 3), (S(4), false, 4), (Re(4), false, 4)]);
}

/// The typed prompt has its turn, and the next prompt hook comes before the core reads any of its records. Limit: the Stop
/// hook of turn 2 came before its start was known, so turn 2 has no count of its own. Turn 3 runs on and ends once.
#[test]
fn a_typed_turn_read_after_the_next_prompt_leaves_that_prompt() {
    let mut p = Seat::new("typed-late");
    p.walk(&[(P(1), true, 0)]);
    p.prompt_at(1, p.at(1, 100), "and then this");
    p.walk(&[(S(1), false, 1), (S(2), false, 1), (P(3), true, 1)]);
    p.mail();
    p.read(&[p.records(1), p.records(2)].concat());
    p.look("the records of turns 1 and 2", true, 1);
    p.walk(&[(Rp(3), true, 1), (S(3), false, 2), (Re(3), false, 2)]);
}

/// A command runs, and a tool's result of the turn before it is read. The command has no Stop hook: its answer ends it.
#[test]
fn an_old_tool_result_does_not_keep_a_command_open() {
    for (n, records) in [0..4, 1..2].into_iter().enumerate() {
        let mut p = Seat::new(&format!("command-tool-{n}"));
        p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
        p.restart();
        p.prompt_at(2, p.at(2, 0), "/compact");
        p.look("/compact runs", true, 1);
        p.mail();
        p.read(&p.records(1)[records]);
        p.look("the rest of turn 1", true, 1);
        p.read(&compacted(p.at(2, 10), 2));
        let live = BTreeSet::from([p.worker.clone()]);
        let later = p.clock + 3_600_000;
        p.f.core.queue.tick(later, u64::MAX, &live).unwrap();
        p.look("/compact ended an hour ago", false, 2);
    }
}

/// The answer of the command before is read while the next command runs: at every distance between the two.
#[test]
fn the_answer_of_an_older_command_ends_no_newer_one() {
    let mut open = vec![];
    for gap in [100, 1_000, 4_000, 4_999, 5_001, 20_000] {
        let mut p = Seat::new(&format!("command-gap-{gap}"));
        let at = p.at(1, 0);
        p.prompt_at(1, at, "/model");
        p.prompt_at(2, at + 20 + gap, "/compact");
        p.between("/compact runs", 0..=1);
        p.mail();
        let model = "<command-name>/model</command-name>";
        let set = "<local-command-stdout>Set</local-command-stdout>";
        p.read(&[
            system(at + 10, "local_command", model),
            system(at + 20, "local_command", set),
        ]);
        p.f.core.deliver().unwrap();
        let sent = statuses(&p.f, &p.worker)
            .iter()
            .any(|(text, status)| text == MAIL && status == "delivered");
        open.push((gap, p.state().0, sent));
    }
    let wrong: Vec<_> = (open.iter().filter(|(_, works, sent)| !works || *sent)).collect();
    assert!(wrong.is_empty(), "(gap, works, message sent): {wrong:?}");
}

/// A Stop held for a task ends with that task, or with the next prompt. The records of its turn are read after that.
#[test]
fn late_records_of_a_held_turn_count_nothing() {
    for next in [false, true] {
        let mut p = Seat::new(&format!("held-late-{next}"));
        p.walk(&[(P(1), true, 0)]);
        p.stop_at(1, p.at(1, 500), &["b1"]);
        p.look("held for the task", true, 0);
        if next {
            p.feed(P(2));
            assert_eq!(p.state(), (true, 1), "the next prompt ends the held turn");
            p.between("its line", 1..=1); // the line follows the state at a look: the seat works again
            p.walk(&[(S(2), false, 2)]);
        } else {
            let (id, ended) = (store::new_id().unwrap(), json!({"agent_id": "b1"}));
            p.hook(&id, p.at(1, 600), "SubagentStop", ended);
            p.look("the task ended", false, 1);
        }
        let turns = 1 + u64::from(next);
        p.walk(&[(Rp(1), false, turns), (Re(1), false, turns)]);
    }
}

/// The record that started a task in turn 1 is read in turn 2, after the task ended.
#[test]
fn an_old_task_record_holds_no_newer_turn() {
    let mut p = Seat::new("task-record");
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    p.walk(&[(P(2), true, 1)]);
    let mut started = tool_result(p.at(1, 200), 1);
    started["toolUseResult"] = json!({"isAsync": true, "agentId": "b1"});
    p.read(&[started]);
    p.look("the start of the old task", true, 1);
    p.walk(&[(Rp(2), true, 1), (Re(2), false, 2), (S(2), false, 2)]);
}

/// The clock went back, and the prompt hook of turn 2 is the first that the core hears of it. Limit: the hook clock does not
/// take a hook with an earlier time, so turn 2 opens with its prompt record.
#[test]
fn a_turn_asked_by_an_earlier_clock_opens_with_its_record() {
    let mut p = Seat::new("clock-record");
    p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
    p.base -= 60_000;
    p.clock = p.at(2, 0);
    p.walk(&[(P(2), false, 1), (Rp(2), true, 1), (Re(2), false, 2)]);
}

// Part 3: what the full reviews found.

fn command(at: u64, turn: u64, name: &str) -> Value {
    let text = format!("<command-name>{name}</command-name>");
    user(at, &format!("k{turn}"), turn, &text)
}

/// A prompt hook names the held turn: Claude works on under that name. The records of the held part prove nothing for the
/// new part, and its own end ends it.
#[test]
fn records_of_a_held_part_leave_the_part_that_goes_on() {
    for (n, (restart, by_hook)) in [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        let mut p = Seat::new(&format!("goes-on-{n}"));
        p.walk(&[(P(1), true, 0)]);
        p.stop_at(1, p.at(1, 500), &["b1"]);
        p.look("held for the task", true, 0);
        p.prompt_at(1, p.at(1, 600), "and this");
        assert_eq!(p.state(), (true, 1), "it goes on");
        p.between("its line", 1..=1);
        p.mail();
        if restart {
            p.restart();
        }
        for (i, record) in p.records(1).iter().enumerate() {
            p.read(std::slice::from_ref(record));
            p.look(&format!("record {i} of the held part"), true, 1);
        }
        if by_hook {
            p.stop_at(1, p.at(1, 900), &[]);
        } else {
            p.read(&[answer(p.at(1, 800), "m1b")]);
        }
        p.look("its own end", false, 2);
        p.stop_at(1, p.at(1, 950), &[]);
        p.look("a Stop hook after the end", false, 2);
        p.read_again(&p.records(1));
        p.look("the records again", false, 2);
    }
}

/// Claude's own prompt has no hook, and its record is read while a newer card is open. The turn keeps the time of its
/// prompt: neither the late Stop hook nor the records of turn 1 touch it.
#[test]
fn a_prompt_of_claude_behind_a_card_keeps_its_time() {
    for again in [false, true] {
        let mut p = Seat::new(&format!("card-{again}"));
        p.walk(&[(P(1), true, 0), (R(1), false, 1)]);
        let (id, card) = (p.worker.clone(), "Allow this?".to_string());
        let queue = &mut p.f.core.queue;
        (queue.screen(&id, queue::Kind::Permission, card, vec![], p.base + 2_400)).unwrap();
        let own = own(p.at(2, 300), "u2", 2, "Do the hourly check.");
        p.told = None;
        p.clock = p.clock.max(p.at(2, 450));
        p.read(std::slice::from_ref(&own));
        p.look("its record", true, 1);
        if again {
            p.read_again(&p.records(1));
            p.look("the file from its start", true, 1);
            p.read(&[own]);
        }
        p.stop_at(1, p.at(1, 500), &["b1"]);
        p.look("the late Stop hook of turn 1", true, 1);
        assert!(!p.note(), "the task is not of this turn");
        p.hook(
            &store::new_id().unwrap(),
            p.at(2, 600),
            "SubagentStop",
            json!({"agent_id": "b1"}),
        );
        p.look("the old task ended", true, 1);
        p.walk(&[(Re(2), false, 2)]);
    }
}

/// The records end turn 1 before its hooks do. Limit: such an end does not use up the name, so slow hooks and a file that
/// is read again can each count the turn once more. Nothing is left working, and the next turn counts once.
#[test]
fn a_turn_that_its_records_ended_leaves_nothing_working() {
    for (n, hooks) in [&[][..], &[S(1)], &[P(1), S(1)]].into_iter().enumerate() {
        let mut p = Seat::new(&format!("by-records-{n}"));
        p.walk(&[(P(1), true, 0), (Rp(1), true, 0), (Re(1), false, 1)]);
        for ev in hooks {
            p.feed(*ev);
        }
        p.between("its slow hooks", 1..=2);
        assert!(!p.state().0, "after {hooks:?}");
        let next = "resumed1";
        p.f.core.queue.prepare_resume(&p.worker, next).unwrap();
        (p.worker, p.told) = (next.into(), None);
        p.read_again(&p.records(1));
        p.between("the resumed session", 1..=2);
        let (_, n) = p.state();
        p.look("the resumed session", false, n);
        p.walk(&[(P(2), true, n), (Rp(2), true, n), (S(2), false, n + 1)]);
    }
}

/// Claude goes on after an end that the records told first: the Stop hook of the second end has the same name, and brings
/// a task. The turn is held for that task.
#[test]
fn a_turn_that_goes_on_after_its_records_is_held_for_its_task() {
    let mut p = Seat::new("on-after-records");
    p.walk(&[
        (P(1), true, 0),
        (Rp(1), true, 0),
        (Re(1), false, 1),
        (S(1), false, 1),
    ]);
    p.read(&[feedback(p.at(1, 520), 1)]);
    p.look("the feedback", true, 1);
    p.mail();
    p.stop_at(1, p.at(1, 850), &["b1"]);
    p.look("held for the task", true, 1);
    assert!(p.note(), "the note about the task");
    p.hook(
        &store::new_id().unwrap(),
        p.at(1, 900),
        "SubagentStop",
        json!({"agent_id": "b1"}),
    );
    p.look("the task ended", false, 2);
}

/// A command that both its hooks told, then its records after a restart: one count.
#[test]
fn a_command_that_its_hooks_ended_counts_once() {
    for restart in [false, true] {
        let mut p = Seat::new(&format!("skill-{restart}"));
        p.prompt_at(1, p.at(1, 0), "/my-skill");
        p.walk(&[(S(1), false, 1)]);
        if restart {
            p.restart();
        }
        p.read(&[
            command(p.at(1, 1), 1, "/my-skill"),
            answer(p.at(1, 400), "m1"),
        ]);
        p.look("its records", false, 1);
    }
}

/// /compact with no prompt hook, as real ones, has its one line, also when the file is read again. Limit: read after a
/// restart, or after the clock went back, its time is before the last end that the core knows, so it has no line. The
/// session is idle after it, and the next turn counts once.
#[test]
fn compact_without_a_hook_has_its_line() {
    for (n, (restart, back, line)) in [(false, 0, 1), (true, 0, 0), (false, 30_000, 0)]
        .into_iter()
        .enumerate()
    {
        let mut p = Seat::new(&format!("compact-alone-{n}"));
        p.walk(&[(P(1), true, 0), (R(1), false, 1), (S(1), false, 1)]);
        if restart {
            p.restart();
        }
        p.base -= back;
        p.clock = p.at(2, 400);
        let all = compacted(p.at(2, 10), 2);
        p.read(&all);
        p.look("/compact ended", false, 1 + line);
        p.read_again(&all);
        p.look("its records again", false, 1 + line);
        p.walk(&[(Rp(3), true, 1 + line), (Re(3), false, 2 + line)]);
    }
}

/// The clock goes back while /compact runs, so its end has an earlier time than its start. Limit: when the file is read
/// again, it can count once more. The session is idle after it.
#[test]
fn compact_that_ends_by_an_earlier_clock_leaves_nothing_working() {
    let mut p = Seat::new("compact-clock");
    p.walk(&[(P(1), true, 0), (R(1), false, 1), (S(1), false, 1)]);
    let mut all = compacted(p.at(2, 10), 2);
    for (n, ms) in [(0, 300), (1, 300), (3, 310)] {
        all[n]["timestamp"] = iso(p.at(2, ms) - 30_000).into();
    }
    p.clock = p.at(2, 400);
    p.read(&all);
    p.look("/compact ended", false, 2);
    p.read_again(&all);
    p.between("its records again", 2..=3);
    assert!(!p.state().0, "idle");
}

/// A command ends, by its answer or by a compaction, when the hook of a skill already gave the turn the skill's name. The
/// records of the skill open its turn, and the message waits for its end.
#[test]
fn a_skill_typed_during_a_command_holds_the_message() {
    for (n, (typed, own_prompt)) in [(true, false), (true, true), (false, false), (false, true)]
        .into_iter()
        .enumerate()
    {
        let mut p = Seat::new(&format!("skill-in-command-{n}"));
        if typed {
            p.prompt_at(1, p.at(2, 0) - 50, "/compact");
        }
        p.prompt_at(2, p.at(2, 0), "/review");
        p.look("the command runs", true, 0);
        p.mail();
        let end = if typed {
            user(
                p.at(2, 5),
                "o1",
                1,
                "<local-command-stdout>Compacted</local-command-stdout>",
            )
        } else {
            system(p.at(2, 5), "compact_boundary", "Conversation compacted")
        };
        let mut all = vec![end];
        if own_prompt {
            all.push(command(p.at(2, 10), 2, "/review"));
            all.push(own(p.at(2, 11), "u2", 2, "Review the change."));
        } else {
            all.push(user(p.at(2, 10), "u2", 2, "Review the change."));
        }
        p.read(&all);
        assert_eq!(p.state(), (true, 1), "the skill works, case {n}");
        p.between("its line", 1..=1); // the line follows the state at a look: the seat works again
        p.look("the message waits", true, 1);
        p.read(&[tool_result(p.at(2, 200), 2)]);
        p.look("it works on", true, 1);
        p.walk(&[(S(2), false, 2), (Re(2), false, 2)]);
    }
}

/// The hook of /compact has another name than its record: one line.
#[test]
fn compact_with_two_names_counts_once() {
    let mut p = Seat::new("compact-names");
    p.walk(&[(P(1), true, 0), (S(1), false, 1), (R(1), false, 1)]);
    p.prompt_at(9, p.at(2, 0), "/compact");
    p.look("/compact runs", true, 1);
    p.mail();
    p.read(&compacted(p.at(2, 10), 2));
    p.look("/compact ended", false, 2);
}

impl Seat {
    fn send(&mut self, text: &str) {
        let (id, text) = (self.worker.clone(), text.into());
        let req = SessionReq::AgentPrompt { id, text };
        self.f.core.handle(req.into()).unwrap();
    }
    /// Whether the message is still in the queue after a delivery.
    fn waits(&mut self, text: &str) -> bool {
        self.f.core.deliver().unwrap();
        let queue = &self.f.core.entries[&self.worker].meta.send_queue;
        queue
            .iter()
            .any(|s| s.content == text && s.status == "queued")
    }
}

/// The clock went back while /review ran, so its command record has a later time than its end and opens a turn. Its name is
/// used up: a copy of its Stop hook does not end that turn, and message B waits for the end of A.
#[test]
fn a_copied_stop_of_a_command_does_not_release_the_next_message() {
    let mut p = Seat::new("copied-stop");
    p.prompt_at(1, p.at(1, 100), "/review");
    p.stop_at(1, p.at(1, 200), &[]);
    p.look("/review ended", false, 1);
    p.send("message A");
    assert!(!p.waits("message A"), "A went in");
    p.send("message B");
    assert!(p.waits("message B"), "B waits for A");
    p.clock = p.at(1, 350);
    p.read(&[command(p.at(1, 300), 1, "/review")]);
    assert!(p.waits("message B"), "after the late record");
    p.stop_at(1, p.at(1, 400), &[]);
    assert!(p.waits("message B"), "after the copied Stop hook");
    assert_eq!(p.state().1, 1, "/review counts once");
    p.feed(P(2));
    assert!(p.waits("message B"), "A works");
    p.feed(S(2));
    assert!(!p.waits("message B"), "A ended");
}

/// Message A went in after /review ended, and none of its turn is known yet. The late records of /review, which have no
/// name, end no turn, so message B waits for the end of A.
#[test]
fn late_records_of_a_command_do_not_release_the_next_message() {
    let mut p = Seat::new("in-flight");
    p.prompt_at(1, p.at(1, 0), "/review");
    p.walk(&[(S(1), false, 1)]);
    p.send("message A");
    assert!(!p.waits("message A"), "A went in");
    p.send("message B");
    assert!(p.waits("message B"), "B waits for A");
    let review = "<command-name>/review</command-name>";
    let done = "<local-command-stdout>Done</local-command-stdout>";
    p.read(&[
        system(p.at(1, 10), "local_command", review),
        system(p.at(1, 80), "local_command", done),
    ]);
    assert!(p.waits("message B"), "after the late records");
    assert_eq!(p.state(), (false, 1), "/review counts once");
    p.feed(P(2));
    assert!(p.waits("message B"), "A works");
    p.feed(S(2));
    assert!(!p.waits("message B"), "A ended");
}

/// A skill with no prompt hook works, the clock goes back, and the file is read again from its start: its answer ends it.
#[test]
fn a_skill_read_again_after_the_clock_went_back_ends() {
    let mut p = Seat::new("skill-clock");
    let mut all = vec![
        command(p.at(1, 0), 1, "/my-skill"),
        own(p.at(1, 1), "u1", 1, "Do the skill."),
        tool_result(p.at(1, 200), 1),
    ];
    p.clock = p.at(1, 300);
    p.read(&all);
    p.look("it works", true, 0);
    p.mail();
    p.base -= 30_000;
    p.clock = p.at(1, 900);
    all.push(answer(p.at(1, 800), "m1"));
    p.read_again(&all);
    p.look("its answer", false, 1);
}

/// A copy of the Stop hook of turn 1 with a later stamp, while a prompt of Claude's own works, which has no name: the copy
/// ends nothing, and the message waits.
#[test]
fn a_copy_of_an_old_stop_ends_no_turn_without_a_name() {
    for tasks in [&[][..], &["b1"]] {
        let mut p = Seat::new(&format!("copy-{}", tasks.len()));
        p.walk(&[(P(1), true, 0), (S(1), false, 1)]);
        p.read(&[own(p.at(2, 10), "u2", 2, "Do the hourly check.")]);
        p.look("Claude's own prompt", true, 1);
        p.mail();
        p.stop_at(1, p.at(2, 60), tasks);
        p.look("the copy", true, 1);
        p.hook(
            &store::new_id().unwrap(),
            p.at(2, 100),
            "SubagentStop",
            json!({"agent_id": "b1"}),
        );
        p.look("the task ended", true, 1);
        p.walk(&[(Re(2), false, 2)]);
    }
}

/// The records tell a task of turn 1 and its end; then the Stop hook of turn 1 comes and still lists the task. The next
/// command is not held for it, and the late end of the task does not end the command.
#[test]
fn a_late_stop_with_an_ended_task_does_not_touch_the_next_command() {
    let mut p = Seat::new("late-stop-command");
    p.walk(&[(P(1), true, 0)]);
    let mut started = tool_result(p.at(1, 200), 1);
    started["toolUseResult"] = json!({"isAsync": true, "agentId": "b1"});
    p.read(&[p.records(1)[0].clone(), started]);
    p.read(&[answer(p.at(1, 400), "m1")]);
    p.look("held for the task", true, 0);
    let done = "<task-notification><task-id>b1</task-id><status>completed</status>";
    p.read(&[
        json!({"type": "attachment", "uuid": "q1", "timestamp": iso(p.at(1, 450)),
        "attachment": {"type": "queued_command", "prompt": done}}),
    ]);
    p.look("the task ended", false, 1);
    p.stop_at(1, p.at(1, 500), &["b1"]);
    p.look("the late Stop hook", false, 1);
    p.read(&[command(p.at(2, 0), 2, "/compact")]);
    p.look("the command", true, 1);
    p.mail();
    p.hook(
        &store::new_id().unwrap(),
        p.at(2, 100),
        "SubagentStop",
        json!({"agent_id": "b1"}),
    );
    p.look("the late end of the task", true, 1);
    let done = "<local-command-stdout>Compacted</local-command-stdout>";
    p.read(&[user(p.at(2, 300), "o2", 2, done)]);
    p.look("its answer", false, 2);
}
