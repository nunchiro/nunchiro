//! L6-2 delivery safety contract tests: receipt veto, Enter-again gates, incarnation and uncertain resolution.
use super::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static HOOK_SERIAL: Mutex<()> = Mutex::new(());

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
