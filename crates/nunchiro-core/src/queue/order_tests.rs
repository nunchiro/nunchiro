// V2.5-41 (audit B14): hooks carry the hook process's creation time; an event with no turn state must
// neither move nor be dropped by the per-session hook clock. Fixed stamps, no clock reads.
use super::*;

fn queue(tag: &str) -> (PathBuf, Queue) {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-order-{tag}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Codex, 1).unwrap();
    (home, q)
}
fn hook(q: &mut Queue, event: &str, p: Value, at: u64) {
    q.observe("s", event, &p, "hook", at).unwrap();
}
fn turn(q: &mut Queue, id: &str, at: u64) {
    hook(q, "UserPromptSubmit", json!({"turn_id": id}), at);
    hook(q, "Stop", json!({"turn_id": id}), at + 1);
}

#[test]
fn sessionstart_does_not_order_out_turn_hooks() {
    let (home, mut q) = queue("start");
    // identity::watch path: core clock T2 lands before the turn's hooks stamped T1 < T2.
    hook(
        &mut q,
        "SessionStart",
        json!({"session_id": "agent-1"}),
        200,
    );
    hook(&mut q, "UserPromptSubmit", json!({"turn_id": "t1"}), 100);
    assert!(q.attention("s").working, "the prompt was ordered out");
    hook(&mut q, "Stop", json!({"turn_id": "t1"}), 101);
    assert_eq!(q.attention("s").completion_seq, 1);
    hook(&mut q, "Stop", json!({"turn_id": "t1"}), 101);
    assert_eq!(q.attention("s").completion_seq, 1, "counted once");
    fs::remove_dir_all(home).unwrap();
}

/// Ticket 1054: a lead got "worker done" lines while its worker was mid-job: a subagent's Stop counted as the
/// worker's turn end.
#[test]
fn a_subagents_stop_is_no_turn_end() {
    let (home, mut q) = queue("subagent-stop");
    hook(&mut q, "UserPromptSubmit", json!({"turn_id": "t1"}), 100);
    hook(&mut q, "Stop", json!({"agent_id": "sub-1"}), 101);
    let a = q.attention("s");
    assert!(a.working, "a subagent's Stop ended the turn");
    assert_eq!(a.completion_seq, 0);
    hook(
        &mut q,
        "Stop",
        json!({"turn_id": "t1", "agent_id": ""}),
        102,
    );
    assert_eq!(q.attention("s").completion_seq, 1, "the main Stop ends it");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn working_since_is_the_turn_start() {
    let (home, mut q) = queue("since");
    hook(&mut q, "UserPromptSubmit", json!({"turn_id": "t1"}), 100);
    hook(&mut q, "PreToolUse", json!({}), 150);
    assert_eq!(
        q.attention("s").working_since,
        100,
        "a later event in the turn kept the start"
    );
    hook(&mut q, "Stop", json!({"turn_id": "t1"}), 200);
    hook(&mut q, "UserPromptSubmit", json!({"turn_id": "t2"}), 300);
    assert_eq!(q.attention("s").working_since, 300);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn stale_stop_after_newer_prompt_still_dropped() {
    let (home, mut q) = queue("stale");
    turn(&mut q, "a", 100);
    hook(&mut q, "UserPromptSubmit", json!({}), 300);
    // A Stop with no turn id stamped before the newer prompt is the earlier turn's.
    hook(&mut q, "Stop", json!({}), 200);
    let a = q.attention("s");
    assert!(a.working, "a stale Stop finished the current turn");
    assert_eq!(a.completion_seq, 1);
    hook(&mut q, "Stop", json!({}), 301);
    assert_eq!(q.attention("s").completion_seq, 2);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn sessionstart_mid_turn_keeps_working_state() {
    let (home, mut q) = queue("mid");
    hook(&mut q, "UserPromptSubmit", json!({"turn_id": "t1"}), 100);
    hook(
        &mut q,
        "PermissionRequest",
        json!({"tool_name": "Bash", "tool_input": {"command": "touch x"}}),
        110,
    );
    let before = (q.attention("s"), q.items());
    // A late (resume) and an old (replayed) SessionStart.
    hook(
        &mut q,
        "SessionStart",
        json!({"session_id": "agent-1"}),
        120,
    );
    hook(&mut q, "SessionStart", json!({"session_id": "agent-1"}), 50);
    let after = (q.attention("s"), q.items());
    assert_eq!(after.0.working, before.0.working);
    assert_eq!(after.0.waiting, before.0.waiting);
    assert_eq!(after.0.completion_seq, before.0.completion_seq);
    assert_eq!(after.1, before.1, "items unchanged");
    // The turn it interrupted still completes, and a permission stamped between still applies.
    hook(&mut q, "Stop", json!({"turn_id": "t1"}), 115);
    assert_eq!(q.attention("s").completion_seq, 1);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn persisted_clock_from_sessionstart_does_not_hide_next_turn() {
    let (home, mut q) = queue("persist");
    turn(&mut q, "a", 100);
    hook(
        &mut q,
        "SessionStart",
        json!({"session_id": "agent-1"}),
        500,
    );
    drop(q);
    let mut q = Queue::open(&home).unwrap();
    turn(&mut q, "b", 200);
    assert_eq!(q.attention("s").completion_seq, 2);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn non_turn_arms_decided() {
    // Kinds that fall to `_ => {}` carry no turn state: none orders a turn's hooks out.
    for (event, p) in [
        ("SessionStart", json!({"session_id": "agent-1"})),
        (
            "Notification",
            json!({"message": "Claude needs your permission"}),
        ),
        ("SubagentStart", json!({"agent_id": "sub-1"})),
        ("PreToolUse", json!({"tool_name": "Bash", "tool_input": {}})),
        ("SessionEnd", json!({})),
    ] {
        let (home, mut q) = queue("arms");
        hook(&mut q, event, p, 200);
        turn(&mut q, "t1", 100);
        assert_eq!(
            q.attention("s").completion_seq,
            1,
            "{event} ordered the turn out"
        );
        fs::remove_dir_all(home).unwrap();
    }
    // A question PreToolUse raises an item, so it is a turn event and keeps the ordering.
    let (home, mut q) = queue("question");
    hook(
        &mut q,
        "PreToolUse",
        json!({"tool_name": "AskUserQuestion", "tool_input": {}}),
        200,
    );
    hook(&mut q, "PostToolUse", json!({}), 100);
    assert!(
        q.attention("s").waiting,
        "an older PostToolUse cleared a newer question"
    );
    fs::remove_dir_all(home).unwrap();
}

// Ticket 691: Codex 0.161 rollout lines for `request_user_input_async` (shape from the ticket 589 live run: `title`
// and plain-string options, `{"accepted":true}` at once, the answer later as a user message).
/// Seventh look (B S2-1): Claude runs two Write calls of one message one after the other. The first's result is in
/// the transcript before the second's permission request is asked, but the queue read it after that request
/// arrived (the transcript is read every tick, a hook at once): it took the second request's card, and Claude
/// waited at its prompt with the session "running" and nothing pending.
#[test]
fn w14_a_tool_result_written_before_a_request_leaves_its_card() {
    let (home, mut q) = queue("late-result");
    let ms =
        |t: &str| crate::usage::epoch(t).unwrap() as u64 * 1000 + t[20..23].parse::<u64>().unwrap();
    let result = |at: &str| {
        json!({"type":"user","timestamp":at,"uuid":at,
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"x","content":"ok"}]}})
    };
    let ask = |q: &mut Queue, file: &str, event: &str, at: &str| {
        hook(
            q,
            "PermissionRequest",
            json!({"tool_name":"Write","tool_input":{"file_path":file},"nunchiro_event_id":event}),
            ms(at),
        );
    };
    q.disk.sessions.get_mut("s").unwrap().kind = AgentKind::Claude;
    hook(
        &mut q,
        "UserPromptSubmit",
        json!({"prompt_id":"t1"}),
        ms("2026-11-18T01:57:30.000Z"),
    );
    ask(
        &mut q,
        "/w/lane-slug/BRIEF.md",
        "e1",
        "2026-11-18T01:57:34.000Z",
    );
    let first = q.items_of("s")[0].id.clone();
    q.remove(&first).unwrap(); // allowed on its card
    hook(
        &mut q,
        "PostToolUse",
        json!({"tool_name":"Write"}),
        ms("2026-11-18T01:57:35.400Z"),
    );
    ask(
        &mut q,
        "/w/lane-greet/BRIEF.md",
        "e2",
        "2026-11-18T01:57:35.450Z",
    );
    // The first call's result, written before the second request, read after it.
    let read = ms("2026-11-18T01:57:35.500Z");
    q.transcript(
        "s",
        "k".into(),
        1,
        &[result("2026-11-18T01:57:35.412Z")],
        read,
    )
    .unwrap();
    let items = q.items_of("s");
    assert!(
        matches!(&items[..], [i] if i.text.contains("lane-greet") && i.hook_event_id.as_deref() == Some("e2")),
        "the second request lost its card: {items:?}"
    );
    assert!(q.attention("s").waiting && q.attention("s").working);
    // Its own result, written after it, ends it as before.
    q.transcript(
        "s",
        "k".into(),
        2,
        &[result("2026-11-18T01:57:41.000Z")],
        read + 6000,
    )
    .unwrap();
    assert!(q.items_of("s").is_empty() && !q.attention("s").waiting);
    // A question a transcript record made is as old as its record: its result in the same read ends it.
    let asks = json!({"type":"assistant","timestamp":"2026-11-18T01:58:00.000Z","message":{"role":"assistant",
        "content":[{"type":"tool_use","id":"q1","name":"AskUserQuestion","input":{"questions":[]}}]}});
    q.transcript(
        "s",
        "k".into(),
        3,
        std::slice::from_ref(&asks),
        read + 30_000,
    )
    .unwrap();
    assert_eq!(q.items_of("s").len(), 1);
    q.transcript(
        "s",
        "k".into(),
        4,
        &[asks, result("2026-11-18T01:58:05.000Z")],
        read + 60_000,
    )
    .unwrap();
    assert!(q.items_of("s").is_empty(), "{:?}", q.items_of("s"));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn codex_async_question_waits_until_answered() {
    let (home, mut q) = queue("async");
    let item = |payload: Value| json!({"timestamp":"2026-11-14T10:00:00.000Z","type":"response_item","payload":payload});
    let event = |payload: Value| json!({"timestamp":"2026-11-14T10:00:00.000Z","type":"event_msg","payload":payload});
    let ask = |call: &str| {
        item(
            json!({"type":"function_call","name":"request_user_input_async","call_id":call,
        "arguments":"{\"questions\":[{\"title\":\"Which port?\",\"options\":[\"8080\",\"9090\"]}]}"}),
        )
    };
    let output = |call: &str, out: &str| {
        item(json!({"type":"function_call_output","call_id":call,"output":out}))
    };
    let user = |text: &str| {
        item(json!({"type":"message","role":"user","content":[{"type":"input_text","text":text}]}))
    };
    let mut at = 100;
    let mut read = |q: &mut Queue, records: &[Value]| {
        at += 1;
        q.transcript("s", "k".into(), at, records, at).unwrap();
        q.attention("s").waiting
    };
    let turn = event(json!({"type":"task_started","turn_id":"t1"}));
    assert!(
        read(&mut q, &[turn, user("pick a port"), ask("call_1")]),
        "the question waits"
    );
    // Look 11-17 N20: its card offers the options as choices, answered by a message (no keys).
    let open = q.items_of("s");
    let labels: Vec<_> = open[0].choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["8080", "9090"]);
    assert!(answered_by_message(&open[0]) && open[0].choices[0].keys.is_empty());
    assert!(
        read(&mut q, &[output("call_1", "{\"accepted\":true}")]),
        "accepted is not answered"
    );
    assert!(
        read(
            &mut q,
            &[event(json!({"type":"task_complete","turn_id":"t1"}))]
        ),
        "the turn's end keeps it"
    );
    assert!(!read(&mut q, &[user("8080")]), "the answer clears it");
    // A call the room's hook denied (sent to the lead) is not a question for the person.
    let denied = "Tool call blocked by PreToolUse hook: sent as ask m1 to your lead";
    assert!(
        !read(&mut q, &[ask("call_2"), output("call_2", denied)]),
        "a denied call"
    );
    // Another tool's output while the question is open leaves it.
    assert!(read(&mut q, &[ask("call_3"), output("call_x", "ok")]));
    assert!(!read(&mut q, &[user("9090")]));
    // The hook path: the tool result and Stop keep it, the next prompt clears it.
    let tool =
        json!({"tool_name":"request_user_input_async","tool_use_id":"call_4","tool_input":{}});
    hook(&mut q, "PreToolUse", tool.clone(), 200);
    hook(&mut q, "PostToolUse", tool, 201);
    hook(&mut q, "Stop", json!({}), 202);
    assert!(
        q.attention("s").waiting,
        "hook: kept past the tool result and Stop"
    );
    hook(&mut q, "UserPromptSubmit", json!({}), 203);
    assert!(!q.attention("s").waiting, "hook: the prompt clears it");
    fs::remove_dir_all(home).unwrap();
}

/// Epoch ms `NOON + ms` as a record writes it. One day, so the clock can go back in it.
const NOON: u64 = 1_767_268_800_000; // 2026-01-01T12:00:00Z
fn written(ms: u64) -> String {
    let (s, ms) = (12 * 3600 + ms / 1000, ms % 1000);
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("2026-01-01T{h:02}:{min:02}:{s:02}.{ms:03}Z")
}
fn prompt_of(turn: &str, ms: u64) -> Value {
    json!({"type":"user","uuid":format!("r-{turn}"),"promptId":turn,"timestamp":written(ms),
        "message":{"role":"user","content":"go"}})
}
fn end_at(ms: u64) -> Value {
    json!({"type":"assistant","timestamp":written(ms),"message":{"id":format!("m-{ms}"),"role":"assistant",
        "stop_reason":"end_turn","content":[{"type":"text","text":"Done."}]}})
}
fn command(turn: &str, ms: u64) -> Value {
    let mut record = prompt_of(turn, ms);
    record["message"]["content"] = "<command-name>/effort</command-name>".into();
    record
}
fn answer(turn: &str, ms: u64) -> Value {
    let mut record = prompt_of(turn, ms);
    record["message"]["content"] = "<local-command-stdout>ok</local-command-stdout>".into();
    record
}
/// A Claude session whose clock the test sets: each time is `NOON` and some ms.
struct Clock {
    home: PathBuf,
    q: Queue,
    end: u64,
}
impl Clock {
    fn new(tag: &str) -> Self {
        let (home, mut q) = queue(tag);
        q.disk.sessions.get_mut("s").unwrap().kind = AgentKind::Claude;
        Self { home, q, end: 0 }
    }
    fn hook(&mut self, event: &str, turn: &str, ms: u64) {
        hook(&mut self.q, event, json!({"prompt_id": turn}), NOON + ms);
    }
    /// The next records of file `key`, read at `ms`.
    fn read(&mut self, key: &str, records: &[Value], ms: u64) {
        self.end += 1;
        self.q
            .transcript("s", key.into(), self.end, records, NOON + ms)
            .unwrap();
    }
    fn turns(&self) -> (u64, bool) {
        let a = self.q.attention("s");
        (a.completion_seq, a.working)
    }
    fn restart(&mut self) {
        self.q.flush().unwrap();
        self.q = Queue::open(&self.home).unwrap();
    }
}
impl Drop for Clock {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn the_fixtures_write_the_time_that_the_queue_reads() {
    assert_eq!(crate::usage::epoch(&written(0)), Some((NOON / 1000) as i64));
}

/// The clock goes back while turn 2 runs. Its records are read before the clock has caught up, or after.
#[test]
fn a_clock_that_goes_back_inside_a_turn_ends_no_wrong_turn() {
    for (when, read) in [("before", 60_000), ("after", 200_000)] {
        for start_again in [false, true] {
            let what = format!("{when} the clock caught up, restart {start_again}");
            let mut c = Clock::new("clock-inside");
            c.hook("UserPromptSubmit", "a", 80_000);
            c.hook("Stop", "a", 95_000);
            c.hook("UserPromptSubmit", "b", 100_000);
            // Now the clock goes back to 50 s.
            c.read("k", &[prompt_of("a", 79_990), end_at(90_000)], read);
            assert_eq!(c.turns(), (1, true), "{what}: the end of turn 1");
            c.read("k", &[prompt_of("b", 99_990)], read + 1);
            if start_again {
                c.restart();
            }
            assert_eq!(c.turns(), (1, true), "{what}: the prompt of turn 2");
            c.read("k", &[end_at(55_000)], read + 2);
            assert_eq!(c.turns(), (2, false), "{what}: the end of turn 2");
        }
    }
}

/// The same, and the file is read from its start while turn 2 runs.
#[test]
fn a_file_read_again_shows_the_prompt_of_the_turn_again() {
    let mut c = Clock::new("clock-again");
    c.hook("UserPromptSubmit", "a", 80_000);
    c.hook("Stop", "a", 95_000);
    c.hook("UserPromptSubmit", "b", 100_000);
    let old = [prompt_of("a", 79_990), end_at(90_000)];
    c.read("k", &old, 60_000);
    c.read("k", &[prompt_of("b", 99_990)], 60_001);
    c.read("new", &old, 60_002);
    assert_eq!(c.turns(), (1, true), "the end of turn 1 in the new file");
    c.end = 0; // the same file, now shorter
    c.read("new", &old, 60_003);
    assert_eq!(c.turns(), (1, true), "the end of turn 1 in a shorter file");
    c.read("new", &[prompt_of("b", 99_990), end_at(55_000)], 60_004);
    assert_eq!(c.turns(), (2, false), "the end of turn 2");
}

/// The Stop hook of turn 1 is lost, so the prompt hook of turn 2 comes while turn 1 runs: what the file showed so far
/// says nothing about turn 2.
#[test]
fn the_end_of_a_turn_whose_stop_hook_was_lost_leaves_the_next() {
    let mut c = Clock::new("lost-stop");
    c.hook("UserPromptSubmit", "a", 80_000);
    c.read("k", &[prompt_of("a", 79_990)], 80_100);
    c.hook("UserPromptSubmit", "b", 100_000);
    c.read("k", &[end_at(90_000)], 100_100);
    assert_eq!(c.turns(), (0, true), "the end of turn 1");
    c.read("k", &[prompt_of("b", 99_990), end_at(110_000)], 110_100);
    assert_eq!(c.turns(), (1, false));
}

/// The clock goes back between two turns: turn 2 opens with an older time than all before, and ends.
#[test]
fn a_clock_that_goes_back_between_turns_keeps_the_next_turn() {
    for read in [20_000, 200_000] {
        let mut c = Clock::new("clock-between");
        c.hook("UserPromptSubmit", "a", 80_000);
        c.hook("Stop", "a", 95_000);
        c.read("k", &[prompt_of("a", 79_990), end_at(90_000)], 95_100);
        assert_eq!(c.turns(), (1, false));
        c.read("k", &[prompt_of("b", 10_000)], read);
        assert_eq!(c.turns(), (1, true), "read at {read}: turn 2 runs");
        c.read("k", &[end_at(15_000)], read + 1);
        assert_eq!(c.turns(), (2, false), "read at {read}: turn 2 ends");
    }
}

/// The answer of a slash command ends it, also when it was written before the prompt's hook: its command record, which has
/// the hook's id, stands directly before it. The answer of an earlier command ends nothing.
#[test]
fn a_command_ends_at_its_own_answer() {
    let mut c = Clock::new("command-answer");
    let effort = json!({"prompt_id": "b", "prompt": "/effort high"});
    hook(&mut c.q, "UserPromptSubmit", effort, NOON + 100_000);
    c.read("k", &[command("a", 99_900), answer("a", 99_900)], 100_100);
    assert_eq!(c.turns(), (0, true), "the answer of an earlier command");
    c.read("k", &[command("b", 99_990), answer("b", 99_990)], 100_200);
    assert_eq!(c.turns(), (1, false), "its own answer");
}

/// The hook of a command and its record have two different ids. No old answer ends the command. An answer written after
/// the hook ends it; one written before the hook proves nothing, so the command ends at its deadline.
#[test]
fn a_command_with_two_ids_ends_late_and_never_early() {
    let live = ["s".to_string()].into();
    let start = NOON + 100_000;
    for (written_at, ends_at_its_answer) in [(99_990, false), (100_050, true)] {
        let mut c = Clock::new("command-two-ids");
        let effort = json!({"prompt_id": "hook-b", "prompt": "/effort high"});
        hook(&mut c.q, "UserPromptSubmit", effort, start);
        c.read("k", &[command("a", 99_900), answer("a", 99_900)], 100_100);
        assert_eq!(c.turns(), (0, true), "the answer of an earlier command");
        c.read(
            "k",
            &[command("b", written_at), answer("b", written_at)],
            100_200,
        );
        assert_eq!(c.turns().1, !ends_at_its_answer, "answer at {written_at}");
        let deadline = start + commands::COMMAND_DEADLINE_MS + 200;
        c.q.tick(deadline, u64::MAX, &live).unwrap();
        assert_eq!(c.turns(), (1, false), "the deadline");
    }
}

/// A question of turn 1 and the result that answered it are read in turn 2: no card of turn 1 is left there.
#[test]
fn an_old_question_leaves_no_card_in_the_next_turn() {
    let mut c = Clock::new("old-question");
    c.hook("UserPromptSubmit", "a", 80_000);
    c.hook("Stop", "a", 95_000);
    c.hook("UserPromptSubmit", "b", 100_000);
    let ask = json!({"type":"assistant","timestamp":written(85_000),"message":{"role":"assistant",
        "content":[{"type":"tool_use","id":"q1","name":"AskUserQuestion","input":{"questions":[]}}]}});
    let mut result = prompt_of("a", 86_000);
    result["message"]["content"] =
        json!([{"type":"tool_result","tool_use_id":"q1","content":"yes"}]);
    for (n, record) in [ask, result].into_iter().enumerate() {
        c.read("k", &[record], 100_100);
        assert!(c.q.items_of("s").is_empty(), "record {n}");
        assert_eq!(c.turns(), (1, true), "record {n}");
    }
}

/// A prompt hook with the name of the held turn: Claude works on under that name, and its next Stop hook ends the turn.
#[test]
fn a_held_turn_that_goes_on_ends_at_its_next_stop() {
    let mut c = Clock::new("held-on");
    c.hook("UserPromptSubmit", "a", 80_000);
    let held = json!({"prompt_id": "a", "background_tasks": [{"id": "b1", "status": "running"}]});
    for (round, at) in [(1, 95_000), (2, 97_000)] {
        hook(&mut c.q, "Stop", held.clone(), NOON + at);
        assert_eq!(c.turns(), (round - 1, true), "held");
        c.hook("UserPromptSubmit", "a", at + 1_000);
        assert_eq!(c.turns(), (round, true), "it goes on");
    }
    c.hook("Stop", "a", 99_000);
    assert_eq!(c.turns(), (3, false), "its next Stop");
}

/// The turn's own prompt record is read after its Stop is held for a task: the turn stays held, and counts once.
#[test]
fn a_held_turn_stays_held_when_its_prompt_is_read() {
    let mut c = Clock::new("held-prompt");
    c.hook("UserPromptSubmit", "a", 80_000);
    let held = json!({"prompt_id": "a", "background_tasks": [{"id": "b1", "status": "running"}]});
    hook(&mut c.q, "Stop", held, NOON + 95_000);
    c.read("k", &[prompt_of("a", 79_990)], 95_100);
    assert_eq!(c.turns(), (0, true), "held");
    hook(
        &mut c.q,
        "SubagentStop",
        json!({"agent_id": "b1"}),
        NOON + 96_000,
    );
    assert_eq!(c.turns(), (1, false), "the task ended");
    c.read("k", &[prompt_of("a", 79_990), end_at(90_000)], 96_100);
    assert_eq!(c.turns(), (1, false), "its records");
}

/// A store of an older core has no time of the newest prompt: it loads, and turn 2 is not lost.
#[test]
fn a_store_without_the_time_of_the_prompt_loads() {
    let mut c = Clock::new("old-store");
    c.hook("UserPromptSubmit", "a", 80_000);
    c.hook("Stop", "a", 95_000);
    c.hook("UserPromptSubmit", "b", 100_000);
    c.q.flush().unwrap();
    let path = c.home.join("queue.json");
    let mut disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let session = disk["sessions"]["s"].as_object_mut().unwrap();
    session.remove("asked_at");
    session.remove("asked_read");
    fs::write(&path, disk.to_string()).unwrap();
    c.q = Queue::open(&c.home).unwrap();
    assert_eq!(c.turns(), (1, true));
    c.read("k", &[prompt_of("b", 99_990)], 110_000);
    assert!(c.turns().1, "turn 2 runs");
    let done = c.turns().0;
    c.read("k", &[end_at(105_000)], 110_001);
    assert_eq!(c.turns(), (done + 1, false));
}

/// The turn that a user record names: the hook's id. Claude's own records inside a turn name none, and a record of a
/// Claude that writes no `promptId` keeps its own id.
#[test]
fn a_prompt_record_names_its_turn_as_the_hook_does() {
    let named = |record: &Value| {
        let events = crate::waiting::transcript::events(AgentKind::Claude, record);
        assert_eq!(events[0].0, "UserPromptSubmit");
        events[0].1["prompt_id"].clone()
    };
    let mut record = prompt_of("a", 0);
    assert_eq!(named(&record), "a");
    record["isMeta"] = json!(true);
    assert_eq!(named(&record), Value::Null);
    record["promptId"] = Value::Null;
    assert_eq!(named(&record), "r-a");
    record["isMeta"] = json!(false);
    assert_eq!(named(&record), "r-a");
}
