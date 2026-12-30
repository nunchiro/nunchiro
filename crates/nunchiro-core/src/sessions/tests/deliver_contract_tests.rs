//! L6-2 delivery safety contract tests: receipt veto, Enter-again gates, incarnation and uncertain resolution.
use super::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static HOOK_SERIAL: Mutex<()> = Mutex::new(());

fn answer_seat(paste: bool, current: &str) -> Flood {
    answer_seat_with(paste, current, |_| ())
}
fn answer_seat_with(paste: bool, current: &str, before: impl FnOnce(&Flood)) -> Flood {
    let mut f = unobserved("answer-seat", &box_bytes("", paste));
    before(&f);
    f.core.observe().unwrap();
    f.core.entries.get_mut(&f.id).unwrap().meta.agent_session_id = Some(current.into());
    write_answer(&f.home, &f.id);
    f.core.tick().unwrap();
    f
}
/// The answer to a question of task t1, which is open when the test did not make it before.
fn write_answer(home: &Path, by: &str) {
    let ledger = crate::ledger::Ledger::open(home);
    if ledger.list().unwrap().is_empty() {
        let (task, _) = ledger.make(home, None, "Pick", &[], false, 1).unwrap();
        assert_eq!(task.id, "t1");
    }
    let row = serde_json::json!({"task":"t1","place":home,"ask":{"id":"ask-a","text":"Which?","by":by,"at":1,"conversation":"first"},
        "answer":"one\n/two","state":"waiting","send_id":null,"incarnation":null});
    fs::write(
        home.join("task-answers.json"),
        serde_json::json!({"version":1,"rows":[row]}).to_string(),
    )
    .unwrap();
}
fn answer_row(f: &Flood) -> serde_json::Value {
    answer_in(&f.home)
}
fn answer_in(home: &Path) -> serde_json::Value {
    let bytes = fs::read(home.join("task-answers.json")).unwrap();
    serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["rows"][0].clone()
}

#[test]
fn answer_store_uses_only_the_asking_conversation() {
    let f = answer_seat(false, "second");
    assert_eq!(answer_row(&f)["state"], "waiting");
    assert!(got(&f).is_empty());
    use crate::queue::view::Device;
    for dev in [Device::MAC, Device::PAIRED] {
        let Reply::Snapshot { asks, .. } = f.core.snapshot(&dev).unwrap() else {
            panic!()
        };
        let row = asks.iter().find(|a| a.id == "answer:t1:ask-a");
        assert_eq!(row.is_some(), dev.mac, "owner receipt");
        if let Some(row) = row {
            assert_eq!(row.bound, "conversation");
            assert!(row.actions.is_empty());
            assert_eq!(row.who.session, f.id);
            assert!(!serde_json::to_string(row).unwrap().contains("/two"));
        }
    }
}

#[test]
fn answer_store_shows_only_what_the_user_may_still_have_to_do() {
    let mut f = answer_seat(false, "second");
    let path = f.home.join("task-answers.json");
    let mut file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // The state of the row, whether the question knows its conversation, and the line with or without the words.
    for (state, known, line) in [
        ("not_sure", true, Some(("unknown", true))),
        ("waiting", false, Some(("unsent", true))),
        ("sent", true, Some(("sent", false))),
        ("delivered", true, None),
    ] {
        let row = &mut file["rows"][0];
        row["state"] = state.into();
        row["send_id"] = (state != "waiting").then_some("answer-a").into();
        row["ask"]["conversation"] = known.then_some("first").into();
        fs::write(&path, file.to_string()).unwrap();
        let Reply::Snapshot { asks, .. } =
            f.core.snapshot(&crate::queue::view::Device::MAC).unwrap()
        else {
            panic!()
        };
        let shown = asks.iter().find(|a| a.id == "answer:t1:ask-a").map(|a| {
            let words = serde_json::to_string(&a.body).unwrap();
            (a.bound.as_str(), words.contains("one\\n/two"))
        });
        assert_eq!(shown, line, "{state}");
    }
    // Asked before the update: also the right session gets nothing.
    file["rows"][0]["state"] = "waiting".into();
    file["rows"][0]["send_id"] = serde_json::Value::Null;
    file["rows"][0]["ask"]["conversation"] = serde_json::Value::Null;
    fs::write(&path, file.to_string()).unwrap();
    f.core.entries.get_mut(&f.id).unwrap().meta.agent_session_id = Some("first".into());
    f.core.worker_slots.check_wakes_at = 0;
    f.core.tick().unwrap();
    assert_eq!(answer_row(&f)["state"], "waiting");
    assert!(got(&f).is_empty());
    // The same tick does send it when the question knows its conversation.
    file["rows"][0]["ask"]["conversation"] = "first".into();
    fs::write(&path, file.to_string()).unwrap();
    f.core.worker_slots.check_wakes_at = 0;
    f.core.tick().unwrap();
    assert_eq!(answer_row(&f)["state"], "sent");
}

#[test]
fn answer_store_sends_and_shows_nothing_after_the_task_closed() {
    let close = |f: &Flood| {
        let ledger = crate::ledger::Ledger::open(&f.home);
        let (task, _) = ledger.make(&f.home, None, "Pick", &[], false, 1).unwrap();
        assert_eq!(task.id, "t1");
        ledger.close(&task.id, "done", 2).unwrap();
    };
    // The right session is ready, so only the closed task holds the answer back.
    let mut f = answer_seat_with(false, "first", close);
    let path = f.home.join("task-answers.json");
    for (state, conversation) in [
        ("waiting", Some("first")),
        ("waiting", None),
        ("not_sure", Some("first")),
    ] {
        let mut file: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let row = &mut file["rows"][0];
        row["state"] = state.into();
        row["send_id"] = (state != "waiting").then_some("answer-a").into();
        row["ask"]["conversation"] = conversation.into();
        fs::write(&path, file.to_string()).unwrap();
        f.core.worker_slots.check_wakes_at = 0;
        f.core.tick().unwrap();
        assert_eq!(
            answer_row(&f)["state"],
            "closed",
            "{state} {conversation:?}"
        );
        let Reply::Snapshot { asks, .. } =
            f.core.snapshot(&crate::queue::view::Device::MAC).unwrap()
        else {
            panic!()
        };
        assert!(asks.iter().all(|a| a.id != "answer:t1:ask-a"));
        assert!(f.core.entries[&f.id].meta.send_queue.is_empty());
        assert!(got(&f).is_empty());
    }
}

#[test]
fn answer_store_sends_no_answer_that_an_older_core_left() {
    let old = |f: &Flood| {
        let ledger = crate::ledger::Ledger::open(&f.home);
        let (task, _) = ledger.make(&f.home, None, "Old", &[], false, 1).unwrap();
        let wake = |n: u32| crate::ledger::OwedWake {
            id: format!("answer-t1-ask-{n}"),
            to: f.id.clone(),
            line: format!("Owner answered ask ask-{n} on task t1: old"),
            at: 1,
        };
        ledger
            .change_task_with_wakes(&task.id, |_, owed| {
                owed.extend((0..256).map(wake));
                Ok(true)
            })
            .unwrap();
    };
    let mut f = answer_seat_with(false, "first", old);
    wait_got_cr(&f, 1);
    f.core.tick().unwrap();
    // The new answer went out at the same tick, so the tick did look.
    assert_eq!(got(&f), b"Owner answer t1 ask-a: \"one\\n/two\"\r");
    assert!(f.core.entries[&f.id].meta.send_queue.is_empty());
    let left = crate::ledger::Ledger::open(&f.home).owed_wakes().unwrap();
    assert_eq!(left.len(), 256);
}

#[test]
fn answer_store_terminal_refusal_never_requeues_the_paste() {
    let mut f = answer_seat(true, "first");
    assert_eq!(answer_row(&f)["state"], "sent");
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .screen
        .feed(b"\x1b[2J\x1b[HSelect model\r\n");
    enter_1085(&mut f);
    assert_eq!(answer_row(&f)["state"], "not_sure");
    f.core.tick().unwrap();
    assert!(f.core.entries[&f.id].meta.send_queue.is_empty());
    assert_eq!(cr_count(&f), 0);
}

const ANSWER_LINE: &str = r#"Owner answer t1 ask-a: "one\n/two""#;
/// The answer stands in the box with its Enter still to come, as after the paste.
fn pasted_answer() -> Flood {
    let mut f = answer_seat(true, "first");
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    assert!(entry.delivery.pending_enter.is_some());
    entry.observer.screen.feed(&box_bytes(ANSWER_LINE, true));
    f
}
/// The end of the answer pressed no key. The core knows the words as its own, so its next send clears them.
fn assert_marked(f: &mut Flood, enters: usize) {
    assert!(!got(f).contains(&0x15), "a key without a send");
    let delivery = &f.core.entries[&f.id].delivery;
    assert!(delivery.left_typed && delivery.uncleared);
    f.core.clear_box_first(&f.id.clone()).unwrap();
    let bytes = got(f);
    assert!(
        bytes.ends_with(b"\x15\x15\x15"),
        "the words stay in the box"
    );
    assert_eq!(cr_count(f), enters);
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(text.matches("Owner answer").count(), 1, "{text}");
}

#[test]
fn answer_store_taken_back_answer_never_goes_in_again() {
    let mut f = pasted_answer();
    let id = f.id.clone();
    f.core
        .handle(Request::Chat(crate::api::ChatReq::TakeBack {
            id: id.clone(),
        }))
        .unwrap();
    assert_eq!(answer_row(&f)["state"], "not_sure");
    assert!(f.core.entries[&id].meta.send_queue.is_empty());
    // Also not when the user lets every waiting line go.
    let entry = f.core.entries.get_mut(&id).unwrap();
    entry.observer.screen.feed(&box_bytes("", true));
    f.core.send_meta.later_rows.clear();
    f.core.flush_delivery().unwrap();
    assert_eq!(cr_count(&f), 0);
    let text = String::from_utf8(got(&f)).unwrap();
    assert_eq!(text.matches("Owner answer").count(), 1, "{text}");
}

#[test]
fn answer_store_marks_its_words_in_the_box_of_another_conversation() {
    let mut f = pasted_answer();
    f.core.entries.get_mut(&f.id).unwrap().meta.agent_session_id = Some("second".into());
    enter_1085(&mut f);
    assert_eq!(answer_row(&f)["state"], "not_sure");
    assert_marked(&mut f, 0);
}

#[test]
fn answer_store_marks_the_words_whose_enter_was_missed() {
    let mut f = answer_seat(false, "first");
    wait_got_cr(&f, 1);
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.observer.screen.feed(&box_bytes(ANSWER_LINE, false));
    let send = answer_row(&f)["send_id"].as_str().unwrap().to_string();
    let past = INFLIGHT_IDLE + Duration::from_millis(50);
    f.core.age_contract(&send, past);
    f.core.flush_delivery().unwrap();
    assert_eq!(answer_row(&f)["state"], "not_sure");
    assert_marked(&mut f, 1);
}

#[test]
fn answer_store_tick_writes_nothing_into_a_terminal() {
    let mut f = pasted_answer();
    f.core.entries.get_mut(&f.id).unwrap().meta.agent_session_id = Some("second".into());
    enter_1085(&mut f);
    assert_eq!(answer_row(&f)["state"], "not_sure");
    let before = got(&f);
    for state in ["not_sure", "closed"] {
        for shown in [ANSWER_LINE, "my own draft", "[Pasted text #1 +3 lines]"] {
            let mut row = answer_row(&f);
            row["state"] = state.into();
            fs::write(
                f.home.join("task-answers.json"),
                serde_json::json!({"version":1,"rows":[row]}).to_string(),
            )
            .unwrap();
            let entry = f.core.entries.get_mut(&f.id).unwrap();
            entry.observer.screen.feed(&box_bytes(shown, true));
            f.core.worker_slots.check_wakes_at = 0;
            f.core.tick().unwrap();
            assert_eq!(got(&f), before, "{state} {shown}");
        }
    }
}

#[test]
fn answer_store_sends_nothing_when_the_task_closes_just_before() {
    for closed in [true, false] {
        let open = |f: &Flood| {
            let ledger = crate::ledger::Ledger::open(&f.home);
            let (task, _) = ledger.make(&f.home, None, "Pick", &[], false, 1).unwrap();
            assert_eq!(task.id, "t1");
        };
        // The answer waits, because another conversation runs.
        let mut f = answer_seat_with(false, "second", open);
        let id = f.id.clone();
        f.core.entries.get_mut(&id).unwrap().meta.agent_session_id = Some("first".into());
        if closed {
            let ledger = crate::ledger::Ledger::open(&f.home);
            ledger.close("t1", "done", 2).unwrap();
        }
        // The send itself, as after a tick that still saw the task open.
        let line = ANSWER_LINE.to_string();
        let sent = (f.core).send_inner("answer:t1:ask-a", &id, line, vec![], true, false);
        assert_eq!(sent.is_err(), closed);
        assert_eq!(got(&f).is_empty(), closed);
        let state = if closed { "waiting" } else { "sent" };
        assert_eq!(answer_row(&f)["state"], state);
        f.core.worker_slots.check_wakes_at = 0;
        f.core.tick().unwrap();
        let state = if closed { "closed" } else { "sent" };
        assert_eq!(answer_row(&f)["state"], state);
    }
}

/// Task t1 closed as the oldest of 201, so the same save took it out of the ledger. Its answer still waits.
fn answer_of_a_forgotten_task() -> Flood {
    // The answer waits, because another conversation runs.
    let mut f = answer_seat(false, "second");
    let ledger = crate::ledger::Ledger::open(&f.home);
    let (newer, _) = ledger.make(&f.home, None, "Newer", &[], false, 2).unwrap();
    ledger.close(&newer.id, "done", 3).unwrap();
    let path = f.home.join("ledger.json");
    let mut file: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let tasks = file["tasks"].as_array_mut().unwrap();
    for n in 3..=201 {
        let mut task = tasks[1].clone();
        task["id"] = format!("t{n}").into();
        tasks.push(task);
    }
    file["next"] = 202.into();
    fs::write(&path, file.to_string()).unwrap();
    ledger.close("t1", "done", 4).unwrap();
    let left = ledger.list().unwrap();
    assert_eq!(left.len(), 200);
    assert!(left.iter().all(|t| t.id != "t1"));
    assert_eq!(answer_row(&f)["state"], "waiting");
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.meta.agent_session_id = Some("first".into());
    f
}

#[test]
fn answer_store_sends_nothing_for_a_task_that_left_the_ledger() {
    let mut f = answer_of_a_forgotten_task();
    let (id, line) = (f.id.clone(), ANSWER_LINE.to_string());
    let sent = (f.core).send_inner("answer:t1:ask-a", &id, line, vec![], true, false);
    assert!(sent.is_err(), "the answer went out after its task closed");
    assert!(got(&f).is_empty());
    assert_eq!(answer_row(&f)["state"], "waiting");
}

#[test]
fn answer_store_ends_the_rows_of_a_task_that_left_the_ledger() {
    let mut f = answer_of_a_forgotten_task();
    let (path, ledger) = (f.home.join("task-answers.json"), f.home.join("ledger.json"));
    let whole = fs::read(&ledger).unwrap();
    let mut ends = vec![];
    for state in ["waiting", "not_sure"] {
        let mut file: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        file["rows"][0]["state"] = state.into();
        file["rows"][0]["send_id"] = (state != "waiting").then_some("answer-a").into();
        fs::write(&path, file.to_string()).unwrap();
        // A ledger that nobody can read says nothing about the task.
        fs::write(&ledger, "{").unwrap();
        f.core.worker_slots.check_wakes_at = 0;
        let _ = f.core.tick();
        assert_eq!(answer_row(&f)["state"], state, "unreadable ledger");
        fs::write(&ledger, &whole).unwrap();
        f.core.worker_slots.check_wakes_at = 0;
        f.core.tick().unwrap();
        ends.push(answer_row(&f)["state"].as_str().unwrap().to_string());
    }
    assert_eq!(ends, ["closed", "closed"]);
    assert!(got(&f).is_empty());
}

/// How an answer ends when its ACP agent does `step` after it got the prompt.
fn acp_answer(step: &str) -> String {
    let home = scratch("answer-acp");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, log) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &["answer-gate"]);
    core.entries.get_mut(&id).unwrap().meta.agent_session_id = Some("first".into());
    write_answer(&home, &id);
    // Ticks until the row leaves `state`, for at most `secs`.
    let after = |core: &mut Sessions, state: &str, secs: u64| {
        let start = Instant::now();
        loop {
            core.worker_slots.check_wakes_at = 0;
            core.tick().unwrap();
            let now = answer_in(&home)["state"].as_str().unwrap().to_string();
            if now != state || start.elapsed() > Duration::from_secs(secs) {
                return now;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    assert_eq!(after(&mut core, "waiting", 3), "sent", "{step}");
    // The agent has the prompt and has sent its list of commands: that is no work on it.
    assert_eq!(after(&mut core, "sent", 1), "sent", "{step}");
    if step == "close" {
        let close = crate::api::SessionReq::Close { id: id.clone() };
        core.handle(Request::Session(close)).unwrap();
    } else {
        let file = format!("{}.step", log.display());
        fs::write(format!("{file}.new"), step).unwrap();
        fs::rename(format!("{file}.new"), &file).unwrap();
    }
    let end = after(&mut core, "sent", 10);
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
    end
}

#[test]
fn answer_store_waits_for_a_sign_of_an_acp_agent() {
    for (step, end) in [
        ("work", "delivered"),
        ("end", "delivered"),
        ("error", "not_sure"),
        ("stopped", "not_sure"),
        ("exit", "not_sure"),
        ("close", "not_sure"),
    ] {
        assert_eq!(acp_answer(step), end, "{step}");
    }
}

#[test]
fn answer_store_takes_repeated_words_for_no_sign() {
    // The agent repeats the prompt, and fails some passes later.
    assert_eq!(acp_answer("echo"), "not_sure");
}

#[test]
fn answer_store_is_not_sure_after_a_refusal() {
    assert_eq!(acp_answer("refused"), "not_sure");
}

#[test]
fn answer_store_ends_with_the_session_that_waits_for_the_enter() {
    for way in ["close", "failover"] {
        let mut f = pasted_answer();
        let id = f.id.clone();
        if way == "close" {
            close_session_queues(&mut f.core, &id);
        } else {
            failover::stop_prior_seat_for_test(&mut f.core, &id, true).unwrap();
        }
        assert_eq!(answer_row(&f)["state"], "not_sure", "{way}");
        assert!(f.core.entries[&id].meta.send_queue.is_empty(), "{way}");
    }
}

#[test]
fn answer_store_one_quoted_line_and_only_a_receipt_confirms_it() {
    for receipt in [false, true] {
        let mut f = answer_seat(false, "first");
        let row = answer_row(&f);
        assert_eq!(row["state"], "sent");
        wait_got_cr(&f, 1);
        assert_eq!(got(&f), b"Owner answer t1 ask-a: \"one\\n/two\"\r");
        if receipt {
            let sessions = snapshot_list(&f.core);
            crate::board::nudge::on_hook(
                &f.home,
                &sessions,
                &f.id,
                "UserPromptSubmit",
                Instant::now(),
                &HOOK_SERIAL,
            );
        } else {
            f.core.age_contract(
                row["send_id"].as_str().unwrap(),
                INFLIGHT_IDLE + Duration::from_millis(50),
            );
        }
        f.core.flush_delivery().unwrap();
        f.core.tick().unwrap();
        assert_eq!(
            answer_row(&f)["state"],
            if receipt { "delivered" } else { "not_sure" }
        );
        assert_eq!(cr_count(&f), 1);
    }
}

fn box_bytes(text: &str, paste_mode: bool) -> Vec<u8> {
    let prefix = if paste_mode { "\x1b[?2004h" } else { "" };
    format!("{prefix}\x1b[2J\x1b[H{RULE}\r\n\u{276f} {text}\r\n{RULE}\r\n").into_bytes()
}

fn wait_got_cr(f: &Flood, min_cr: usize) {
    for _ in 0..100 {
        if got(f).iter().filter(|&&b| b == b'\r').count() >= min_cr {
            return;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn cr_count(f: &Flood) -> usize {
    got(f).iter().filter(|&&b| b == b'\r').count()
}

fn word_count(f: &Flood, word: &str) -> usize {
    String::from_utf8_lossy(&got(f)).matches(word).count()
}

fn record_json(home: &Path) -> serde_json::Value {
    let bytes = fs::read(home.join(crate::record::FILE)).unwrap_or_else(|_| b"{}".to_vec());
    serde_json::from_slice(&bytes).unwrap()
}

fn send_record(home: &Path, send_id: &str) -> Option<serde_json::Value> {
    record_json(home)["sends"]
        .as_array()?
        .iter()
        .rev()
        .find(|s| s["send_id"] == send_id)
        .cloned()
}

fn drop_total(home: &Path, reason: &str) -> u64 {
    record_json(home)["detail"].as_object().map_or(0, |days| {
        days.values()
            .filter_map(|d| d["drops"][reason].as_u64())
            .sum()
    })
}

fn snapshot_list(core: &Sessions) -> Vec<Session> {
    match core.snapshot(&crate::queue::view::Device::MAC).unwrap() {
        Reply::Snapshot { sessions, .. } => sessions,
        _ => panic!("expected snapshot"),
    }
}

/// Start a Claude session with an empty input box, send `text`, wait for its initial Enter to land in `got`,
/// and show `text` still sitting in the input box.
fn entered_prompt(name: &str, text: &str, paste_mode: bool) -> (Flood, String) {
    let mut f = unobserved(name, &box_bytes("", paste_mode));
    f.core.observe().unwrap();
    let Ok(Reply::Delivery { send }) =
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentPrompt {
                id: f.id.clone(),
                text: text.into(),
            }))
    else {
        panic!("prompt was not taken");
    };
    if paste_mode {
        assert!(f.core.entries[&f.id].delivery.pending_enter.is_some());
        f.core
            .entries
            .get_mut(&f.id)
            .unwrap()
            .observer
            .screen
            .feed(&box_bytes(text, true));
        let pe = f
            .core
            .entries
            .get_mut(&f.id)
            .unwrap()
            .delivery
            .pending_enter
            .as_mut()
            .unwrap();
        pe.written = Instant::now() - (SETTLE + Duration::from_millis(100));
        pe.quiet = Instant::now() - (SWITCH_SETTLE + Duration::from_millis(100));
        f.core.flush_delivery().unwrap();
        assert!(f.core.entries[&f.id].delivery.pending_enter.is_none());
    } else {
        f.core
            .entries
            .get_mut(&f.id)
            .unwrap()
            .observer
            .screen
            .feed(&box_bytes(text, false));
    }
    wait_got_cr(&f, 1);
    assert_eq!(cr_count(&f), 1, "initial Enter landed");
    assert_eq!(send_row(&f, &send.id).status, "delivered");
    (f, send.id)
}

#[test]
fn a_receipt_ends_the_enter_check_and_marks_the_send_submitted() {
    let (mut f, send) = entered_prompt("contract-receipt", "hi", false);
    let sessions = snapshot_list(&f.core);
    let out = crate::board::nudge::on_hook(
        &f.home,
        &sessions,
        &f.id,
        "UserPromptSubmit",
        Instant::now(),
        &HOOK_SERIAL,
    );
    assert_eq!(out, None);
    f.core.age_submitted_ready(&f.id);
    f.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        cr_count(&f),
        1,
        "a receipt at or after the Enter must stop any second CR"
    );
    assert!(f.core.entries[&f.id].delivery.submitted.is_none());
    let row = send_record(&f.home, &send).expect("record row");
    assert_eq!(row["state"], "submitted", "row: {row}");
    assert!(row.get("reason").is_none(), "row: {row}");

    // Turn-after-Enter (no receipt, e.g. Codex): a turn starting at/after the Enter also ends the check.
    let (mut f2, send2) = entered_prompt("contract-turn-started", "hi", false);
    f2.core
        .queue
        .observe(
            &f2.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            crate::queue::now_ms(),
        )
        .unwrap();
    f2.core.age_submitted_ready(&f2.id);
    f2.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(cr_count(&f2), 1, "a turn after Enter stops any second CR");
    assert!(f2.core.entries[&f2.id].delivery.submitted.is_none());
    let row2 = send_record(&f2.home, &send2).expect("record row");
    assert_eq!(row2["state"], "submitted", "row: {row2}");
    assert!(row2.get("reason").is_none(), "row: {row2}");
}

#[test]
fn no_receipt_never_types_the_words_again_and_ends_uncertain() {
    let (mut f, send) = entered_prompt("contract-no-receipt", "hello-once", true);
    let row0 = send_record(&f.home, &send).expect("record row");
    assert_eq!(
        row0["state"], "retry",
        "initial row must read retry: {row0}"
    );
    for expected_cr in 2..=3 {
        f.core.age_submitted_ready(&f.id);
        f.core.flush_delivery().unwrap();
        wait_got_cr(&f, expected_cr);
        assert_eq!(cr_count(&f), expected_cr);
    }
    // Third check exhausts SUBMIT_TRIES with the words still in the box: no 4th CR, ends uncertain/timeout.
    f.core.age_submitted_ready(&f.id);
    f.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(word_count(&f, "hello-once"), 1, "words typed exactly once");
    assert_eq!(cr_count(&f), 3, "at most 3 CR total (1 + SUBMIT_TRIES)");
    let row = send_record(&f.home, &send).expect("record row");
    assert_eq!(row["state"], "uncertain", "row: {row}");
    assert_eq!(row["reason"], "timeout", "row: {row}");
    assert_eq!(drop_total(&f.home, "uncertain_timeout"), 1);
}

#[test]
fn an_enter_check_never_presses_enter_on_a_dialog_or_picker() {
    // Case 1: Select model picker on screen while the box text still matches.
    let (mut f, _send) = entered_prompt("contract-picker", "hi", false);
    let picker = format!("\x1b[2J\x1b[HSelect model\r\n{RULE}\r\n\u{276f} hi\r\n{RULE}\r\n");
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .screen
        .feed(picker.as_bytes());
    f.core.age_submitted_ready(&f.id);
    f.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        cr_count(&f),
        1,
        "picker must end Enter check with zero further CR"
    );
    assert!(f.core.entries[&f.id].delivery.submitted.is_none());

    // Case 2: dialog_up seen before SUBMIT_CHECK must end the check immediately (never wait and press later).
    let (mut f2, _send2) = entered_prompt("contract-dialog", "hi", false);
    f2.core
        .entries
        .get_mut(&f2.id)
        .unwrap()
        .observer
        .screen
        .feed(&dialog_after(0));
    // First pass before SUBMIT_CHECK elapses: dialog gate must remove the check right away.
    f2.core.flush_delivery().unwrap();
    assert!(f2.core.entries[&f2.id].delivery.submitted.is_none());
    // Even if the box later shows `hi` again past SUBMIT_CHECK, no further CR is written.
    f2.core
        .entries
        .get_mut(&f2.id)
        .unwrap()
        .observer
        .screen
        .feed(&box_bytes("hi", false));
    f2.core.age_submitted_ready(&f2.id);
    f2.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(cr_count(&f2), 1, "dialog must end Enter check permanently");

    // Case 3: pending permission card (`blocked`) ends the check with zero further CR.
    let (mut f3, _send3) = entered_prompt("contract-pending-card", "hi", false);
    f3.core
        .queue
        .observe(
            &f3.id,
            "PermissionRequest",
            &serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
            "hook",
            crate::queue::now_ms(),
        )
        .unwrap();
    f3.core.age_submitted_ready(&f3.id);
    f3.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        cr_count(&f3),
        1,
        "pending card must end Enter check with zero further CR"
    );
    assert!(f3.core.entries[&f3.id].delivery.submitted.is_none());
}

#[test]
fn a_new_agent_process_ends_the_check_and_marks_the_send_uncertain() {
    let (mut f, send) = entered_prompt("contract-incarnation", "hi", false);
    // Spawn a second live PTY (different pid -> different incarnation) and swap it in to simulate a new process.
    let mut other = unobserved("contract-incarnation-new", &box_bytes("hi", false));
    let new_pty = other.core.entries.get_mut(&other.id).unwrap().pty.take();
    let new_end = new_pty.as_ref().unwrap().end();
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.pty = new_pty;
        entry.observer.output_offset = new_end;
        entry.observer.behind = false;
        entry.observer.screen.feed(&box_bytes("hi", false));
    }
    f.core.age_submitted_ready(&f.id);
    f.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        cr_count(&other),
        0,
        "new agent process must receive zero further CR"
    );
    assert!(f.core.entries[&f.id].delivery.submitted.is_none());
    let row = send_record(&f.home, &send).expect("record row");
    assert_eq!(row["state"], "uncertain", "row: {row}");
    assert_eq!(row["reason"], "incarnation", "row: {row}");
    assert_eq!(drop_total(&f.home, "uncertain_incarnation"), 1);
}

#[test]
fn an_owner_key_ends_the_check_and_the_send_still_resolves() {
    let (mut f, send) = entered_prompt("contract-owner-key", "hi", false);
    // Owner key runs `submitted.remove(&id)` at sessions.rs:982.
    f.core
        .handle(Request::Chat(crate::api::ChatReq::SendKeys {
            id: f.id.clone(),
            keys: vec!["left".into()],
            seen: vec![],
            composer: false,
        }))
        .unwrap();
    assert!(f.core.entries[&f.id].delivery.submitted.is_none());
    // Contract must remain and resolve once INFLIGHT_IDLE elapses with no turn.
    f.core
        .age_contract(&send, INFLIGHT_IDLE + Duration::from_secs(1));
    f.core.flush_delivery().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(cr_count(&f), 1, "owner key ended Enter check: no extra CR");
    let row = send_record(&f.home, &send).expect("record row");
    assert_eq!(row["state"], "uncertain", "row: {row}");
    assert_eq!(row["reason"], "timeout", "row: {row}");
    assert_eq!(drop_total(&f.home, "uncertain_timeout"), 1);
}

#[test]
fn an_uncertain_send_is_never_queued_or_written_again() {
    let (mut f, send) = entered_prompt("contract-never-again", "never-twice", false);
    f.core
        .age_contract(&send, INFLIGHT_IDLE + Duration::from_secs(1));
    f.core.flush_delivery().unwrap();
    let row = send_record(&f.home, &send).expect("record row");
    assert_eq!(row["state"], "uncertain", "row: {row}");
    assert_eq!(row["reason"], "timeout", "row: {row}");
    std::thread::sleep(Duration::from_millis(30));
    let before = got(&f);
    for _ in 0..40 {
        f.core.flush_delivery().unwrap();
    }
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        got(&f),
        before,
        "40 passes after uncertain must write zero bytes"
    );
    assert!(
        !f.core.entries[&f.id]
            .meta
            .send_queue
            .iter()
            .any(|s| s.id == send),
        "no queue row carries the uncertain send id"
    );
    assert_eq!(drop_total(&f.home, "uncertain_timeout"), 1);
}

#[test]
fn a_receipt_older_than_the_enter_cancels_nothing() {
    let mut f = unobserved("contract-old-receipt", &box_bytes("", false));
    f.core.observe().unwrap();
    // Receipt from 10 s BEFORE the Enter.
    let sessions = snapshot_list(&f.core);
    let _ = crate::board::nudge::on_hook(
        &f.home,
        &sessions,
        &f.id,
        "UserPromptSubmit",
        Instant::now() - Duration::from_secs(10),
        &HOOK_SERIAL,
    );
    let Ok(Reply::Delivery { .. }) =
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentPrompt {
                id: f.id.clone(),
                text: "hi".into(),
            }))
    else {
        panic!("prompt was not taken");
    };
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .screen
        .feed(&box_bytes("hi", false));
    wait_got_cr(&f, 1);
    f.core.age_submitted_ready(&f.id);
    f.core.flush_delivery().unwrap();
    wait_got_cr(&f, 2);
    assert_eq!(
        cr_count(&f),
        2,
        "an older receipt must not cancel a newer Enter check"
    );
}

#[test]
fn the_owner_constants_are_unchanged() {
    assert_eq!(SWITCH_SETTLE, Duration::from_millis(100));
    assert_eq!(SETTLE, Duration::from_secs(3));
    assert_eq!(TYPING_QUIET, Duration::from_secs(5));
}
