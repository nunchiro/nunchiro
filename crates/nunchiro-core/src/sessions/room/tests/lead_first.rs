use super::super::lead_first::{self, At, Question, Right};
use super::*;
use crate::ledger::{Ask, CustodyHolder, Ledger};
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::tests::wait_for;

const LINE: &str = "a question of a worker waits for you: run nunchiro agent check";
const MINUTE: i64 = 60_000;

mod answer;
mod clock;
mod crash;
mod fixes;
mod refusal;
mod storage;
mod swap;

/// `Fix::room` whose lead is the Lead of the project `p`, with the worker `w1` on the open task "Port".
fn led(name: &str) -> (Fix, String, String, String) {
    let (mut f, lead, worker, _) = Fix::room(name);
    turn(&mut f, &lead);
    coordinate(&f, "p", &lead);
    let task = task(&f, "p", "Port");
    seat(&f, &task, &worker);
    (f, lead, worker, task)
}
/// The same with a worker on no task: it sits in a linked worktree of `p`, and the Lead started it.
fn loose(name: &str) -> (Fix, String, String) {
    let (mut f, lead, worker, _) = Fix::room(name);
    turn(&mut f, &lead);
    coordinate(&f, "p", &lead);
    f.core.entries.get_mut(&worker).unwrap().linked = Some(f.home.join("p"));
    (f, lead, worker)
}
fn coordinate(f: &Fix, place: &str, lead: &str) {
    Ledger::open(&f.home)
        .set_rule(&f.home.join(place), |p| {
            p.coordinator = Some(lead.into());
            Ok(())
        })
        .unwrap();
}
fn task(f: &Fix, place: &str, title: &str) -> String {
    let made = Ledger::open(&f.home).make(&f.home.join(place), None, title, &[], false, 1);
    made.unwrap().0.id
}
fn seat(f: &Fix, task: &str, worker: &str) {
    Ledger::open(&f.home)
        .seat_on(task, worker, "w1", None, 1, &|_| true)
        .unwrap();
}
fn change(f: &Fix, task: &str, edit: impl FnOnce(&mut crate::ledger::Task)) {
    Ledger::open(&f.home)
        .change_task_with_wakes(task, |t, _| {
            edit(t);
            Ok(true)
        })
        .unwrap();
}
fn new_event() -> String {
    crate::store::new_id().unwrap()
}
fn words(event: &str, text: &str) -> Value {
    let mut payload = question("AskUserQuestion");
    payload["tool_input"]["questions"][0]["question"] = text.into();
    // With it the screen and the hook would make two cards.
    payload.as_object_mut().unwrap().remove("agent_id");
    payload["nunchiro_event_id"] = event.into();
    payload["nunchiro_created"] = queue::now_ms().into();
    payload
}
fn ask_id(refusal: &Value) -> String {
    let said = &refusal["hookSpecificOutput"]["permissionDecisionReason"];
    let said = said.as_str().unwrap().strip_prefix("sent as ask ").unwrap();
    said.split(' ').next().unwrap().into()
}
fn told(f: &mut Fix, worker: &str, payload: Value, sent: bool) {
    let hook = Request::Session(crate::api::SessionReq::Hook {
        id: worker.into(),
        event: "PreToolUse".into(),
        payload,
    });
    if !sent {
        lead_first::question_unsent(&mut f.core, hook);
    }
}
fn asks_for(f: &mut Fix, worker: &str, text: &str) -> Option<String> {
    let payload = words(&new_event(), text);
    let refusal = hook(f, worker, "PreToolUse", payload.clone())?;
    told(f, worker, payload, true);
    Some(ask_id(&refusal))
}
fn asks(f: &mut Fix, worker: &str) -> String {
    asks_for(f, worker, "Which port?").expect("to the Lead")
}
/// As a crash: the agents run on.
fn restart(f: &mut Fix) {
    restart_over(f, |_| ());
}
fn restart_over(f: &mut Fix, files: impl FnOnce(&Path)) {
    let spare = f.home.join("spare");
    fs::create_dir_all(&spare).unwrap();
    let mut core = std::mem::replace(&mut f.core, Sessions::open(&spare).unwrap());
    core.leave().unwrap();
    drop(core);
    files(&f.home);
    f.core = Sessions::open(&f.home).unwrap();
    // These seats never draw an input box, so the redraw after a takeover would only take its whole time.
    f.core
        .entries
        .values_mut()
        .for_each(|e| e.observer.redraw = None);
    f.core.observe().unwrap();
}
/// The running core's own clock goes on by `ms`.
fn older(f: &mut Fix, ms: i64) {
    let right = right(f);
    right.asked -= ms;
    right.delivered = right.delivered.map(|at| at - ms);
    let stuck = &mut f.core.room.lead.list[0].stuck;
    *stuck = stuck.map(|since| since - ms);
}
fn right(f: &mut Fix) -> &mut Right {
    match &mut f.core.room.lead.list[0].at {
        At::Lead(right) => right,
        at => panic!("the Lead may not answer: {at:?}"),
    }
}
fn answers(f: &Fix, worker: &str) -> Vec<String> {
    let room = f.core.room_project(worker).unwrap();
    let all = Log::open(&f.home, &room).read().unwrap_or_default();
    let all = all.into_iter();
    let mine = all.filter(|m| m.to == worker && m.body.contains(" answered your question"));
    let owed = Ledger::open(&f.home).owed_wakes().unwrap().into_iter();
    let owed = owed.filter(|w| w.to == worker && w.line.starts_with("Owner answered ask "));
    let sent = fs::read(f.home.join("task-answers.json"));
    let sent = sent.map_or(vec![], |file| {
        let file: serde_json::Value = serde_json::from_slice(&file).unwrap();
        file["rows"].as_array().unwrap().clone()
    });
    let sent = sent.into_iter().filter(|r| r["ask"]["by"] == worker);
    let owed = owed.map(|w| w.line);
    let sent = sent.map(|r| r["answer"].as_str().unwrap().to_owned());
    mine.map(|m| m.body).chain(owed).chain(sent).collect()
}
fn reply(f: &mut Fix, by: &str, ask: &str, body: &str) -> Result<Vec<Message>, String> {
    f.call(
        by,
        Request::RoomReply {
            message: ask.into(),
            body: body.into(),
            project: None,
        },
    )
}
fn check(f: &mut Fix, id: &str) -> Vec<Message> {
    f.call(id, Request::RoomCheck { project: None }).unwrap()
}
/// One tick with the full check, which else runs once a second.
fn pass(f: &mut Fix) {
    f.core.room.lead.checked = None;
    f.core.tick().unwrap();
}
fn first(f: &Fix) -> &Question {
    f.core.room.lead.list.first().expect("no assignment")
}
/// The question cards in Decisions: (item id, task, text).
fn cards(f: &Fix) -> Vec<(String, String, String)> {
    let items = f.core.queue.owner_items().into_iter();
    items
        .filter_map(|i| match i.owner {
            Some(OwnerAsk::ItemAsk { task, text, .. }) => Some((i.id, task, text)),
            _ => None,
        })
        .collect()
}
fn lines(f: &Fix, id: &str) -> Vec<String> {
    sends(f, id)
        .into_iter()
        .filter(|(text, _)| text == LINE)
        .map(|(_, status)| status)
        .collect()
}
fn log(f: &Fix) -> Vec<Message> {
    Log::open(&f.home, &f.home.join("p")).read().unwrap()
}
fn owner(f: &mut Fix, item: &str, answer: Answer) -> Response {
    f.core.handle(
        crate::api::ApprovalReq::Answer {
            item: item.into(),
            answer,
            confirmed: true,
        }
        .into(),
    )
}

#[test]
fn a_question_goes_to_the_lead_who_answers_it() {
    let tools = [
        (AgentKind::Claude, "AskUserQuestion"),
        (AgentKind::Codex, "request_user_input"),
        (AgentKind::Codex, "request_user_input_async"),
    ];
    for (n, (kind, tool)) in tools.into_iter().enumerate() {
        let (mut f, lead, worker, _) = led(&format!("lf-go{n}"));
        f.core.entries.get_mut(&worker).unwrap().meta.kind = kind;
        let mut payload = words(&new_event(), "Which port?");
        payload["tool_name"] = tool.into();
        let d = hook(&mut f, &worker, "PreToolUse", payload.clone()).expect("denied");
        told(&mut f, &worker, payload, true);
        assert_eq!(
            d["hookSpecificOutput"]["permissionDecisionReason"],
            "sent as ask m1 to your lead; end your turn, the answer arrives as a message"
        );
        pass(&mut f);
        assert_eq!((questions(&f, &worker), cards(&f).len()), (0, 0));
        assert_eq!(lines(&f, &lead), ["delivered"], "one fixed line");
        let ask = check(&mut f, &lead).pop().unwrap();
        let (head, text) = ask
            .body
            .split_once("reply <this id> \"ask the owner\"\n")
            .unwrap();
        assert_eq!(text, "> Which port?\n>   1. 8080: the default\n>   2. 9090");
        assert!(head.contains("the worker's, not the owner's"), "{head}");
        reply(&mut f, &lead, &ask.id, "2").unwrap();
        let got = check(&mut f, &worker);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            got[0].body,
            "The Lead answered your question: Which port?\n> 9090"
        );
        assert!(f.core.room.lead.list.is_empty(), "its record ends");
        pass(&mut f);
        assert!(cards(&f).is_empty(), "answered: never in Decisions");
        assert!(
            reply(&mut f, &lead, &ask.id, "1")
                .unwrap_err()
                .contains("too late")
        );
    }
}

#[test]
fn the_text_says_what_the_worker_read_from_outside() {
    let (mut f, lead, worker, _) = led("lf-outside");
    crate::team::mark_outside(&f.home, &worker, crate::team::Source::Web).unwrap();
    asks(&mut f, &worker);
    let ask = check(&mut f, &lead).pop().unwrap();
    assert!(
        ask.body.contains("read outside content: web"),
        "{}",
        ask.body
    );
}

#[test]
fn the_open_task_decides_before_the_parent() {
    // Started by nobody here, on a task of the Lead's project: the Lead hears it, and the answer reaches its own room.
    let (mut f, lead, _, _) = led("lf-task-first");
    let other = f.session("w2", &f.home.join("wt3"), None);
    seat(&f, &task(&f, "p", "Host"), &other);
    let ask = asks(&mut f, &other);
    assert_eq!(first(&f).lead, lead);
    reply(&mut f, &lead, &ask, "8080").unwrap();
    let got = check(&mut f, &other);
    assert!(got[0].body.ends_with("\n> 8080"), "{got:?}");
    // Its own worker on a task of a project without a Lead: the parent does not count, so today's way holds.
    let (mut f, _, worker, _) = led("lf-other-place");
    let elsewhere = task_in_q(&f);
    seat(&f, &elsewhere, &worker);
    asks(&mut f, &worker);
    assert!(f.core.room.lead.list.is_empty());
    assert_eq!(
        log(&f)[0].body,
        "Which port?\n  1. 8080: the default\n  2. 9090\n"
    );
}
fn task_in_q(f: &Fix) -> String {
    fs::create_dir_all(f.home.join("q")).unwrap();
    task(f, "q", "Elsewhere")
}

#[test]
fn a_worker_without_a_task_is_heard_only_by_the_lead_that_started_it() {
    let (mut f, lead, worker) = loose("lf-loose");
    asks(&mut f, &worker);
    assert_eq!(
        (first(&f).lead.clone(), first(&f).asked.task.clone()),
        (lead, None)
    );
    let (mut f, _, worker) = loose("lf-loose-other");
    let rev = f.session("boss", &f.home.join("p"), None);
    f.core.entries.get_mut(&worker).unwrap().meta.parent = Some(rev.clone());
    f.core.grants.parents.insert(worker.clone(), rev);
    asks(&mut f, &worker);
    assert!(
        f.core.room.lead.list.is_empty(),
        "today's ask to its parent"
    );
}

#[test]
fn three_minutes_after_the_line_the_question_is_the_owners_once() {
    let (mut f, lead, worker, task) = led("lf-3min");
    let ask = asks(&mut f, &worker);
    pass(&mut f);
    right(&mut f).asked -= 12 * MINUTE;
    let at = right(&mut f).delivered.expect("delivered");
    right(&mut f).delivered = Some(at - 3 * MINUTE + 5_000);
    pass(&mut f);
    assert!(cards(&f).is_empty(), "the clock counts from the delivery");
    right(&mut f).delivered = Some(at - 3 * MINUTE);
    f.core.room.ttl_ms = Some(30 * MINUTE as u64);
    for _ in 0..3 {
        pass(&mut f);
    }
    let shown = cards(&f);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].1, task);
    assert!(log(&f).iter().all(|m| m.kind != Kind::Timeout));
    let late = reply(&mut f, &lead, &ask, "8080").unwrap_err();
    assert!(late.contains("only the owner answers it"), "{late}");
    assert!(check(&mut f, &worker).is_empty());
    owner(&mut f, &shown[0].0, Answer::Choose { index: 1 }).unwrap();
    assert!(cards(&f).is_empty());
    let got = answers(&f, &worker);
    assert!(got.len() == 1 && got[0].starts_with("The owner answered"));
}

#[test]
fn a_question_without_a_task_gets_one_card_of_its_own() {
    let (mut f, lead, worker) = loose("lf-own-card");
    let ask = asks(&mut f, &worker);
    reply(&mut f, &lead, &ask, "Ask the owner.").unwrap();
    pass(&mut f);
    let shown = cards(&f);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].1, "", "no task");
    let item = f.core.queue.owner_decision(&shown[0].0).unwrap();
    assert!(item.text.starts_with("w1: Which port?"), "{}", item.text);
    owner(&mut f, &shown[0].0, Answer::Choose { index: 0 }).unwrap();
    let got = check(&mut f, &worker);
    assert_eq!(
        got[0].body,
        "The owner answered your question: Which port?\n> 8080"
    );
    assert!(cards(&f).is_empty());
    assert!(reply(&mut f, &lead, &ask, "9090").is_err());
}

#[test]
fn ten_minutes_without_delivery_move_the_question_and_take_the_line_back() {
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let (mut f, lead, worker, _) = led(&format!("lf-10min-{kind:?}"));
        f.core.entries.get_mut(&lead).unwrap().meta.kind = kind;
        f.core.queue.acp_turn(&lead, true).unwrap();
        asks(&mut f, &worker);
        assert_eq!(lines(&f, &lead), ["queued"], "{kind:?} works");
        let steers = !f.core.send_meta.steers.is_empty();
        assert_eq!(steers, kind == AgentKind::Claude, "{kind:?}");
        let meta = &f.core.entries[&lead].meta;
        let mut rows = meta.send_log.iter().chain(&meta.send_queue);
        assert!(rows.all(|r| r.keys.is_empty()), "no Esc");
        assert!(f.core.queue.attention(&lead).working, "the turn goes on");
        older(&mut f, 10 * MINUTE - 5_000);
        pass(&mut f);
        assert!(cards(&f).is_empty());
        older(&mut f, 5_000);
        pass(&mut f);
        assert_eq!(cards(&f).len(), 1);
        assert_eq!(lines(&f, &lead), ["canceled"]);
        f.core.queue.acp_turn(&lead, false).unwrap();
        for _ in 0..3 {
            pass(&mut f);
        }
        assert_eq!(lines(&f, &lead), ["canceled"], "nothing after its turn");
        assert!(!shown(&mut f, &lead).contains(LINE));
        assert!(check(&mut f, &lead).is_empty(), "nor in its inbox");
    }
}

/// The Lead's terminal takes a paste, so the line waits for its Enter.
fn pasted(name: &str) -> (Fix, String, String) {
    let (mut f, lead, worker, _) = led(name);
    let pty = f.core.live(&lead).unwrap();
    crate::pty::write_seat_text(pty, &lead, b"\x1b[?2004h").unwrap();
    wait_for("the paste mode", &mut || {
        f.core.observe().unwrap();
        f.core.entries[&lead]
            .pty
            .as_ref()
            .unwrap()
            .bracketed_paste()
    });
    asks(&mut f, &worker);
    assert_eq!(lines(&f, &lead), ["attempting"]);
    (f, lead, worker)
}

#[test]
fn a_pasted_line_without_its_enter_has_not_reached_the_lead() {
    let (mut f, lead, _) = pasted("lf-paste");
    pass(&mut f);
    assert!(f.core.entries[&lead].delivery.pending_enter.is_some());
    assert_eq!(right(&mut f).delivered, None);
    older(&mut f, 10 * MINUTE);
    pass(&mut f);
    assert_eq!(cards(&f).len(), 1);
    let left = &f.core.entries[&lead].delivery;
    assert!(left.pending_enter.is_none() && left.left_typed);
    for _ in 0..3 {
        pass(&mut f);
    }
    assert_eq!(lines(&f, &lead), ["canceled"]);
}

#[test]
fn a_line_that_waits_for_its_retry_is_taken_back() {
    let (mut f, lead, _) = pasted("lf-retry");
    std::thread::sleep(Duration::from_millis(300));
    let long = Instant::now() - Duration::from_secs(60);
    let enter = f.core.entries.get_mut(&lead).unwrap();
    enter.delivery.pending_enter.as_mut().unwrap().written = long;
    wait_for("the dropped Enter", &mut || {
        f.core.tick().unwrap();
        lines(&f, &lead) == ["queued"]
    });
    f.core.queue.acp_turn(&lead, true).unwrap();
    assert_eq!(f.core.send_meta.retried.len(), 1, "an automatic retry");
    older(&mut f, 10 * MINUTE);
    pass(&mut f);
    assert_eq!(
        (lines(&f, &lead), cards(&f).len()),
        (vec!["canceled".into()], 1)
    );
}

#[test]
fn a_lead_that_cannot_answer_loses_the_question_at_once() {
    type Act = fn(&mut Fix, &str, &str);
    let acts: [(&str, Act); 6] = [
        ("closed", |f, lead, _| {
            f.core.entries.get_mut(lead).unwrap().meta.state = SessionState::Closed;
        }),
        ("failed", |f, lead, _| {
            f.core.entries.get_mut(lead).unwrap().meta.state = SessionState::Failed;
        }),
        ("limit", |f, lead, _| {
            let now = queue::now_ms() as i64 / 1000;
            let hour = (now / 3600 + 2) % 24;
            let line = format!("You've hit your 5-hour limit \u{b7} resets {hour}:00 (UTC)");
            let kind = AgentKind::Claude;
            crate::usage::observe_limit(&f.home, lead, kind, None, &line, now, &|_| 0);
            assert!(f.core.quota_until(lead).is_some());
        }),
        ("card", |f, lead, _| {
            hook(f, lead, "PreToolUse", question("AskUserQuestion"));
        }),
        ("text", |f, lead, _| key(f, lead, "x")),
        ("taken", |f, _, task| {
            change(f, task, |t| t.custody.holder = CustodyHolder::Owner);
        }),
    ];
    for (name, act) in acts {
        let (mut f, lead, worker, task) = led(&format!("lf-once-{name}"));
        let ask = asks(&mut f, &worker);
        pass(&mut f);
        assert!(cards(&f).is_empty(), "{name}");
        act(&mut f, &lead, &task);
        pass(&mut f);
        assert_eq!(cards(&f).len(), 1, "{name}");
        assert!(reply(&mut f, &lead, &ask, "8080").is_err(), "{name}");
    }
}

#[test]
fn a_lead_that_cannot_answer_is_not_asked() {
    let (mut f, lead, worker, _) = led("lf-busy");
    key(&mut f, &lead, "x");
    let payload = question("AskUserQuestion");
    assert!(hook(&mut f, &worker, "PreToolUse", payload).is_none());
    assert_eq!(questions(&f, &worker), 1, "the worker's own question card");
    assert!(log(&f).is_empty());
}

#[test]
fn any_change_of_the_task_ends_the_assignment() {
    type Act = fn(&Fix, &str, &str);
    let acts: [(&str, Act); 4] = [
        ("move", |f, worker, _| seat(f, &task(f, "p", "B"), worker)),
        ("back", |f, worker, a| {
            seat(f, &task(f, "p", "B"), worker);
            seat(f, a, worker);
        }),
        ("leave", |f, _, a| change(f, a, |t| t.seats.clear())),
        ("close", |f, _, a| {
            change(f, a, |t| {
                t.closed = Some(crate::ledger::Closed {
                    at: 2,
                    how: "done".into(),
                    open_work: false,
                });
            });
        }),
    ];
    for (name, act) in acts {
        for restart in [false, true] {
            let (mut f, lead, worker, a) = led(&format!("lf-{name}-{restart}"));
            let mut ask = asks(&mut f, &worker);
            pass(&mut f);
            if restart {
                self::restart(&mut f);
                pass(&mut f);
                ask = first(&f).message.clone();
            }
            act(&f, &worker, &a);
            let refused = reply(&mut f, &lead, &ask, "8080").unwrap_err();
            assert!(refused.contains("task changed"), "{name}: {refused}");
            assert_eq!(cards(&f).len(), 1, "{name}");
            pass(&mut f);
            assert_eq!(cards(&f).len(), 1, "{name}: once");
            assert!(check(&mut f, &worker).is_empty(), "{name}");
        }
    }
    let (mut f, lead, worker) = loose("lf-join");
    let ask = asks(&mut f, &worker);
    seat(&f, &task(&f, "p", "First"), &worker);
    let refused = reply(&mut f, &lead, &ask, "8080").unwrap_err();
    assert!(refused.contains("task changed"), "{refused}");
    assert_eq!(cards(&f).len(), 1);
}

#[test]
fn a_new_lead_does_not_answer_the_old_leads_question() {
    let (mut f, lead, worker, _) = led("lf-newlead");
    let ask = asks(&mut f, &worker);
    let next = f.session("lead2", &f.home.join("p"), None);
    coordinate(&f, "p", &next);
    let refused = reply(&mut f, &lead, &ask, "8080").unwrap_err();
    assert!(refused.contains("Lead changed"), "{refused}");
    assert!(cards(&f).is_empty());
    let ask = check(&mut f, &next).pop().unwrap();
    assert!(refused.contains(&ask.id), "{refused}");
    reply(&mut f, &next, &ask.id, "8080").unwrap();
}

#[test]
fn after_a_restart_the_lead_is_asked_again() {
    let (mut f, lead, worker, _) = led("lf-restart");
    let ask = asks(&mut f, &worker);
    pass(&mut f);
    restart(&mut f);
    // While the new core lets the Lead's terminal draw again, the line waits in its queue.
    let redraw = crate::waiting::Redraw::of(AgentKind::Claude, Some((160, 50)));
    f.core.entries.get_mut(&lead).unwrap().observer.redraw = redraw;
    f.core.observe().unwrap();
    pass(&mut f);
    let again = first(&f).clone();
    assert_eq!((f.core.room.lead.list.len(), again.asked.delivery), (1, 2));
    pass(&mut f);
    let mut held = lines(&f, &lead);
    held.sort();
    assert_eq!(held, ["delivered", "queued"], "during the redraw");
    f.core.entries.get_mut(&lead).unwrap().observer.redraw = None;
    pass(&mut f);
    assert_eq!(
        lines(&f, &lead),
        ["delivered", "delivered"],
        "told once more"
    );
    let refused = reply(&mut f, &lead, &ask, "8080").unwrap_err();
    assert!(refused.contains(&again.message), "{refused}");
    assert!(cards(&f).is_empty());
    assert_eq!(check(&mut f, &lead).len(), 1, "only the newest");
    reply(&mut f, &lead, &again.message, "8080").unwrap();
    // A core that comes back without its agents: the owner has the question.
    let (mut f, _, worker, _) = led("lf-restart-dead");
    asks(&mut f, &worker);
    f.core.save().unwrap();
    f.core.handle(Request::Stop).unwrap();
    f.core = Sessions::open(&f.home).unwrap();
    pass(&mut f);
    assert_eq!(cards(&f).len(), 1);
}

#[test]
fn two_questions_are_two_assignments_and_two_cards() {
    let (mut f, lead, worker, task) = led("lf-two");
    let a = asks(&mut f, &worker);
    assert_eq!(
        asks(&mut f, &worker),
        a,
        "the same question again is the same ask"
    );
    asks_for(&mut f, &worker, "Which host?").unwrap();
    assert_eq!(f.core.room.lead.list.len(), 2);
    let b = f.core.room.lead.list[1].message.clone();
    for ask in [&a, &b] {
        reply(&mut f, &lead, ask, "ask the owner").unwrap();
    }
    let shown = cards(&f);
    assert_eq!(shown.len(), 2, "{shown:?}");
    let of = |words: &str| shown.iter().find(|c| c.2.starts_with(words)).unwrap();
    owner(&mut f, &of("Which port?").0, Answer::Choose { index: 0 }).unwrap();
    assert_eq!(cards(&f).len(), 1, "the other question stays");
    f.core.retire_merge_card(&task).unwrap();
    assert_eq!(cards(&f).len(), 1, "also when its task closes");
    owner(&mut f, &of("Which host?").0, Answer::Choose { index: 1 }).unwrap();
    assert!(
        check(&mut f, &worker)[0]
            .body
            .starts_with("The owner answered")
    );
}

#[test]
fn the_question_of_a_closed_worker_leaves_no_card() {
    let (mut f, lead, worker) = loose("lf-gone");
    let ask = asks(&mut f, &worker);
    f.core.entries.get_mut(&worker).unwrap().meta.state = SessionState::Closed;
    pass(&mut f);
    assert!(cards(&f).is_empty());
    let end = log(&f).pop().unwrap();
    assert_eq!(end.outcome(), Some(&QuestionNote::Withdrawn));
    assert_eq!(end.reply_to, Some(ask));
    assert!(check(&mut f, &lead).is_empty());
}

#[test]
fn the_lead_gets_no_second_line_for_the_end_of_that_turn() {
    let (mut f, lead, worker) = loose("lf-wake");
    asks(&mut f, &worker);
    turn(&mut f, &worker);
    for _ in 0..3 {
        pass(&mut f);
    }
    assert_eq!(f.rows(&lead), [LINE]);
    let ask = first(&f).message.clone();
    reply(&mut f, &lead, &ask, "ask the owner").unwrap();
    pass(&mut f);
    assert_eq!(f.rows(&lead), [LINE]);
}

#[test]
fn a_late_answer_is_refused_before_the_next_check() {
    let (mut f, lead, worker, _) = led("lf-late");
    let ask = asks(&mut f, &worker);
    pass(&mut f);
    older(&mut f, 3 * MINUTE);
    let refused = reply(&mut f, &lead, &ask, "8080").unwrap_err();
    assert!(refused.contains("no answer in 3 minutes"), "{refused}");
    assert_eq!(cards(&f).len(), 1);
}

#[test]
fn a_session_that_waits_for_its_lead_says_so() {
    let (mut f, lead, worker, _) = led("lf-says");
    let ask = asks(&mut f, &worker);
    turn(&mut f, &worker);
    let asking = |f: &Fix| {
        let meta = &f.core.entries[&worker].meta;
        f.core.snapshot_session(meta).attention.asking
    };
    assert!(asking(&f));
    reply(&mut f, &lead, &ask, "8080").unwrap();
    assert!(!asking(&f));
}

fn task_request(operation: &str, task: &str, text: &str) -> Request {
    Request::Task {
        operation: operation.into(),
        id: Some(task.into()),
        text: text.into(),
        accept: vec![],
        project: None,
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}
/// Off the registry lock, as the socket serves it.
fn unlocked<T>(f: &mut Fix, act: impl FnOnce(&std::sync::Mutex<Sessions>) -> T) -> T {
    let spare = f.home.join("spare");
    fs::create_dir_all(&spare).unwrap();
    let core = std::mem::replace(&mut f.core, Sessions::open(&spare).unwrap());
    let core = std::sync::Mutex::new(core);
    let got = act(&core);
    f.core = core.into_inner().unwrap();
    got
}
/// `by` is the session that sends it, `None` the owner.
fn serve_task(f: &mut Fix, by: Option<&str>, request: Request) -> Response {
    let caller = by.map(|by| f.caller(by));
    unlocked(f, |core| {
        crate::ledger::dispatch(core, caller.as_ref(), request)
    })
}
fn task_ask(f: &mut Fix, by: &str, task: &str) {
    let mut request = task_request("ask", task, "Which port?");
    if let Request::Task { accept, .. } = &mut request {
        *accept = vec!["8080".into(), "9090".into()];
    }
    serve_task(f, Some(by), request).unwrap();
}

#[test]
fn task_ask_goes_to_the_owner_with_and_without_a_lead() {
    for dead in [false, true] {
        for restarted in [false, true] {
            let (mut f, lead, worker, task) = led(&format!("lf-taskask-{dead}-{restarted}"));
            let set =
                |f: &mut Fix, state| f.core.entries.get_mut(&lead).unwrap().meta.state = state;
            if dead {
                set(&mut f, SessionState::Closed);
            }
            let open = |f: &Fix| -> Ask {
                let task = Ledger::open(&f.home).of_seat(&worker).unwrap();
                task.ask.expect("the task holds its question")
            };
            task_ask(&mut f, &worker, &task);
            let first = open(&f);
            if restarted {
                set(&mut f, SessionState::Running);
                restart(&mut f);
                if dead {
                    set(&mut f, SessionState::Closed);
                }
            }
            pass(&mut f);
            task_ask(&mut f, &worker, &task);
            pass(&mut f);
            // The newest question takes the place of the one before: one card, one way to an answer.
            let (ask, shown) = (open(&f), cards(&f));
            assert_eq!(shown.len(), 1, "{shown:?}");
            assert_ne!(ask.id, first.id);
            let item = f.core.queue.owner_decision(&shown[0].0).unwrap();
            assert!(
                matches!(item.owner, Some(OwnerAsk::ItemAsk { ask_id, .. }) if ask_id == ask.id)
            );
            assert!(f.core.room.lead.list.is_empty() && lines(&f, &lead).is_empty());
            assert!(log(&f).is_empty(), "nothing in the room");
            owner(&mut f, &shown[0].0, Answer::Choose { index: 1 }).unwrap();
            pass(&mut f);
            assert!(cards(&f).is_empty());
            assert_eq!(answers(&f, &worker).len(), 1);
            let task = Ledger::open(&f.home).of_seat(&worker).unwrap();
            assert_eq!(task.ask, None);
        }
    }
}

#[test]
fn the_board_says_that_the_worker_waits_for_its_lead() {
    let board = |f: &mut Fix, id: &str| {
        let request = Request::Board(crate::api::BoardReq::BoardSnapshot);
        let Ok(Reply::BoardSnapshot { board }) = f.core.handle(request) else {
            panic!("no board")
        };
        let board = serde_json::to_value(board).unwrap();
        let cards = board["cards"].as_array().unwrap().clone();
        cards.into_iter().find(|c| c["id"] == id).unwrap()
    };
    let (mut f, lead, worker, task) = led("lf-board");
    let ask = asks(&mut f, &worker);
    turn(&mut f, &worker);
    let card = board(&mut f, &task);
    let said = "waits for its Lead";
    assert_eq!(
        (&card["item_status"], &card["why"], &card["wait_note"]),
        (&json!("waiting"), &json!(said), &json!(said))
    );
    assert_eq!(card["lead_wait"], true, "the note is the core's own");
    change(&f, &task, |t| {
        let on = crate::ledger::WaitOn::Other;
        t.wait = Some(crate::ledger::Wait::new(on, said, "user", 1).unwrap());
    });
    let card = board(&mut f, &task);
    assert_eq!(
        (&card["wait_note"], &card["lead_wait"]),
        (&json!(said), &json!(false))
    );
    change(&f, &task, |t| t.wait = None);
    assert_eq!(f.core.seat_now(&worker).state, "asks_lead");
    reply(&mut f, &lead, &ask, "ask the owner").unwrap();
    let card = board(&mut f, &task);
    assert_eq!(
        (&card["item_status"], &card["wait_note"]),
        (&json!("needs_you"), &json!(null))
    );
    let (mut f, lead, worker) = loose("lf-board-loose");
    let ask = asks(&mut f, &worker);
    turn(&mut f, &worker);
    assert_eq!(board(&mut f, &worker)["wait_note"], said);
    reply(&mut f, &lead, &ask, "8080").unwrap();
    assert_eq!(board(&mut f, &worker)["wait_note"], json!(null));
}

#[test]
fn r8_hears_keeps_legacy_lead_resolution_when_lead_moved() {
    let mut f = Fix::new("r8-legacy");
    let (proj_a, proj_b) = (f.home.join("a"), f.home.join("b"));
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();
    let lead_bot = save_bot(&f.home, "Lead", &proj_b, true);
    let s1 = f.session("lead-1", &proj_a, None);
    let s2 = f.session("lead-2", &proj_a, None);
    let (l_a, l_b) = if s1 < s2 { (s1, s2) } else { (s2, s1) };
    f.core.entries.get_mut(&l_a).unwrap().meta.project = proj_a;
    f.core.entries.get_mut(&l_a).unwrap().meta.teammate = Some(lead_bot.clone());
    f.core.entries.get_mut(&l_b).unwrap().meta.project = proj_b.clone();
    f.core.entries.get_mut(&l_b).unwrap().meta.teammate = Some(lead_bot);
    turn(&mut f, &l_a);
    turn(&mut f, &l_b);
    let worker = f.session("w1", &proj_b, None);
    let t = task(&f, "b", "Port");
    seat(&f, &t, &worker);
    asks(&mut f, &worker);
    assert_eq!(first(&f).lead, l_a);
}
