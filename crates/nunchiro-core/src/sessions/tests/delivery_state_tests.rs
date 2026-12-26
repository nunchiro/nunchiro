//! Characterization tests for session delivery state, queueing, in-flight correlation,
//! interrupt/cancel lifecycles, and pending-Enter outcomes.
use super::*;
use std::time::{Duration, Instant};

fn composer_bytes(text: &str, paste_mode: bool) -> Vec<u8> {
    let prefix = if paste_mode { "\x1b[?2004h" } else { "" };
    format!("{prefix}\x1b[2J\x1b[H{RULE}\r\n\u{276f} {text}\r\n{RULE}\r\n").into_bytes()
}

fn wait_for_bytes(f: &Flood, needle: &[u8]) {
    wait_for("expected bytes in PTY input", &mut || {
        fs::read(f.home.join("got"))
            .unwrap_or_default()
            .windows(needle.len())
            .any(|w| w == needle)
    });
}

fn record_json(home: &Path) -> serde_json::Value {
    let bytes = fs::read(home.join(crate::record::FILE)).unwrap_or_else(|_| b"{}".to_vec());
    serde_json::from_slice(&bytes).unwrap()
}

fn record_send_row(home: &Path, send_id: &str) -> Option<serde_json::Value> {
    record_json(home)["sends"]
        .as_array()?
        .iter()
        .rev()
        .find(|s| s["send_id"] == send_id)
        .cloned()
}

#[test]
fn normal_send_persists_send_log_and_records_incarnation() {
    let mut f = unobserved("char-normal-send", &composer_bytes("", false));
    f.core.observe().unwrap();
    let expected_incarnation = f.core.entries[&f.id]
        .pty
        .as_ref()
        .map(|pty| format!("{}:{}", pty.pid(), pty.agent_started().unwrap_or(0)));

    let Reply::Delivery { send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "hello delivery".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };

    assert_eq!(send.status, "delivered");
    assert_eq!(send.sender, "user");
    assert!(send.submit);
    assert!(crate::store::valid_id(&send.id));
    wait_for_bytes(&f, b"hello delivery\r");

    let meta = &f.core.entries[&f.id].meta;
    assert!(meta.send_queue.is_empty());
    assert_eq!(meta.send_log.len(), 1);
    assert_eq!(meta.send_log[0].id, send.id);
    assert_eq!(meta.send_log[0].status, "delivered");
    crate::delivery::validate(&meta.send_log).unwrap();
    crate::delivery::validate_queue(&meta.send_queue, &meta.send_log).unwrap();

    // Delivery record correlates send_id and incarnation.
    let rec = record_send_row(&f.home, &send.id).expect("delivery record row");
    assert_eq!(rec["outcome"], "delivered");
    assert_eq!(
        rec["incarnation"].as_str(),
        expected_incarnation.as_deref(),
        "record row: {rec}"
    );

    // Persisted sessions.json keeps the send_log row intact.
    let stored = crate::store::load(&f.home).unwrap();
    let saved_session = stored.iter().find(|s| s.id == f.id).unwrap();
    assert_eq!(saved_session.send_log.len(), 1);
    assert_eq!(saved_session.send_log[0].id, send.id);
    assert_eq!(saved_session.send_log[0].status, "delivered");
}

#[test]
fn queued_send_while_busy_and_blocked_flushes_when_prompt_returns() {
    let mut f = unobserved("char-busy-blocked", &composer_bytes("", false));
    f.core.observe().unwrap();

    // Busy turn queues the send instead of writing it.
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    let Reply::Delivery { send: busy_send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "after busy".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    assert_eq!(busy_send.status, "queued");
    assert_eq!(f.core.entries[&f.id].meta.send_queue.len(), 1);
    assert!(f.core.entries[&f.id].meta.send_log.is_empty());

    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &busy_send.id).status, "queued");

    // Prompt returns (Stop hook finishes turn) -> flush delivers it.
    f.core
        .queue
        .observe(
            &f.id,
            "Stop",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    f.core.flush_delivery().unwrap();
    wait_for_bytes(&f, b"after busy\r");
    assert_eq!(send_row(&f, &busy_send.id).status, "delivered");
    assert!(f.core.entries[&f.id].meta.send_queue.is_empty());

    // Blocked by a Dialog: non-owner send is refused, owner prompt queues and flushes once cleared.
    let mut f2 = unobserved("char-dialog-queue", &composer_bytes("", false));
    f2.core.observe().unwrap();
    f2.core
        .queue
        .screen(
            &f2.id,
            queue::Kind::Dialog,
            "Trust folder?".into(),
            vec![],
            queue::now_ms(),
        )
        .unwrap();
    let err = f2
        .core
        .send("other-session", &f2.id, "from agent".into(), vec![], true)
        .unwrap_err();
    assert_eq!(err, "agent_blocked");

    let Reply::Delivery { send: owner_send } = f2
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f2.id.clone(),
            text: "after dialog".into(),
        }))
        .unwrap()
    else {
        panic!("expected queued delivery reply");
    };
    assert_eq!(owner_send.status, "queued");
    f2.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f2, &owner_send.id).status, "queued");

    // Clear the dialog item and flush again.
    let item_id = f2.core.queue.items_of(&f2.id)[0].id.clone();
    f2.core.queue.remove(&item_id).unwrap();
    f2.core.flush_delivery().unwrap();
    wait_for_bytes(&f2, b"after dialog\r");
    assert_eq!(send_row(&f2, &owner_send.id).status, "delivered");
}

#[test]
fn inflight_delivery_prevents_back_to_back_sends_until_turn_or_idle() {
    let mut f = unobserved("char-inflight", &composer_bytes("", false));
    f.core.observe().unwrap();

    // First send delivers immediately and puts the session in flight at current completion_seq.
    let Reply::Delivery { send: first } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "first msg".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    assert_eq!(first.status, "delivered");
    wait_for_bytes(&f, b"first msg\r");

    // Second send before completion_seq advances must queue (no duplicate/back-to-back write).
    let Reply::Delivery { send: second } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "second msg".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    assert_eq!(second.status, "queued");
    assert_ne!(first.id, second.id);
    f.core.flush_delivery().unwrap();
    assert_eq!(
        send_row(&f, &second.id).status,
        "queued",
        "in-flight mark must hold back-to-back send"
    );

    // Advancing completion_seq via a completed turn opens delivery and flushes the second send once.
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    f.core
        .queue
        .observe(
            &f.id,
            "Stop",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    f.core.flush_delivery().unwrap();
    wait_for_bytes(&f, b"second msg\r");
    assert_eq!(send_row(&f, &second.id).status, "delivered");
    let raw = String::from_utf8_lossy(&got(&f)).into_owned();
    assert_eq!(raw.matches("first msg").count(), 1);
    assert_eq!(raw.matches("second msg").count(), 1);

    // A third send while in-flight is also released once INFLIGHT_IDLE elapses on an idle composer.
    let Reply::Delivery { send: third } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "third msg".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    assert_eq!(third.status, "queued");
    // Inflight state on Entry correlates the second send's ID and agent incarnation.
    let inflight = f
        .core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .delivery
        .inflight
        .as_mut()
        .expect("entry should track in-flight delivery");
    assert_eq!(inflight.send_id.as_deref(), Some(second.id.as_str()));
    assert!(inflight.incarnation.is_some());
    inflight.at = Instant::now() - (INFLIGHT_IDLE + Duration::from_secs(1));
    f.core.flush_delivery().unwrap();
    wait_for_bytes(&f, b"third msg\r");
    assert_eq!(send_row(&f, &third.id).status, "delivered");
}

#[test]
fn steer_now_interrupts_working_codex_cancels_pending_enter_and_flushes_followup() {
    let mut f = unobserved("char-steer-codex", &composer_bytes("", true));
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    f.core.observe().unwrap();

    // Queue a paste whose Enter is still pending.
    let Reply::Delivery { send: pending } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "initial paste".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    assert_eq!(pending.status, "attempting");
    assert!(f.core.entries[&f.id].delivery.pending_enter.is_some());

    // Mark session working so SteerNow sends Escape and queues follow-up text.
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    let Reply::Delivery { send: followup } = f
        .core
        .handle(Request::Chat(ChatReq::SteerNow {
            id: f.id.clone(),
            text: "followup task".into(),
            seen: vec![],
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };

    assert!(f.core.entries[&f.id].delivery.pending_enter.is_none());
    assert_eq!(send_row(&f, &pending.id).status, "canceled");
    assert_eq!(followup.status, "queued");
    wait_for_bytes(&f, b"\x1b");

    // Once the interrupted turn ends, flush pastes the follow-up.
    f.core
        .queue
        .observe(
            &f.id,
            "Stop",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    f.core.flush_delivery().unwrap();
    assert_eq!(
        f.core.entries[&f.id]
            .delivery
            .pending_enter
            .as_ref()
            .map(|p| p.send.as_str()),
        Some(followup.id.as_str())
    );
    wait_for_bytes(&f, b"followup task");
}

#[test]
fn cancel_send_ended_agent_and_restart_cancel_queued_rows() {
    let mut f = unobserved("char-cancel-ended", &composer_bytes("", false));
    f.core.observe().unwrap();
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();

    let Reply::Delivery { send: s1 } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "cancel me".into(),
        }))
        .unwrap()
    else {
        panic!("expected queued send");
    };
    let Reply::Delivery { send: s2 } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "drop on end".into(),
        }))
        .unwrap()
    else {
        panic!("expected queued send");
    };

    // Explicit CancelSend retires s1 and refuses a second cancel.
    f.core
        .handle(Request::Chat(ChatReq::CancelSend {
            id: f.id.clone(),
            send: s1.id.clone(),
        }))
        .unwrap();
    assert_eq!(send_row(&f, &s1.id).status, "canceled");
    assert_eq!(
        f.core
            .handle(Request::Chat(ChatReq::CancelSend {
                id: f.id.clone(),
                send: s1.id.clone(),
            }))
            .unwrap_err(),
        "send not found"
    );

    // Agent exit cancels remaining queued sends in FIFO order without writing to the shell.
    f.core.entries.get_mut(&f.id).unwrap().agent_ended = true;
    f.core.flush_delivery().unwrap();
    assert!(f.core.entries[&f.id].meta.send_queue.is_empty());
    assert_eq!(send_row(&f, &s2.id).status, "canceled");
    assert_eq!(got(&f), b"");

    // Restarting (`Sessions::open`) with interrupted queued/attempting rows on disk cancels them
    // instead of replaying, and constructs fresh untouched `EntryDelivery` state.
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .meta
        .send_queue
        .push(crate::delivery::Send {
            id: crate::store::new_id().unwrap(),
            sender: "user".into(),
            at: queue::now_ms(),
            completion_seq: 0,
            last_activity: 0,
            content: "never replay".into(),
            keys: vec![],
            submit: true,
            status: "attempting".into(),
            settle: None,
            remote: None,
            replaced: None,
        });
    f.core.save().unwrap();
    let reopened = Sessions::open(&f.home).unwrap();
    let entry = &reopened.entries[&f.id];
    assert!(entry.meta.send_queue.is_empty());
    assert_eq!(entry.meta.send_log.last().unwrap().status, "canceled");
    assert_eq!(entry.meta.send_log.last().unwrap().content, "never replay");
    assert!(entry.delivery.is_untouched());
}

#[test]
fn pending_enter_drop_retry_and_settle_timeout_outcomes() {
    // Part A: blocking permission drops a user pending Enter and re-queues with settle mark.
    let mut f = unobserved("char-pe-drop", &composer_bytes("", true));
    f.core.observe().unwrap();
    let Reply::Delivery { send: user_send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "blocked paste".into(),
        }))
        .unwrap()
    else {
        panic!("expected attempting send");
    };
    assert!(f.core.entries[&f.id].delivery.pending_enter.is_some());
    f.core
        .queue
        .observe(
            &f.id,
            "PermissionRequest",
            &serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();
    f.core.flush_enters().unwrap();
    assert!(f.core.entries[&f.id].delivery.pending_enter.is_none());
    let row = send_row(&f, &user_send.id);
    assert_eq!(row.status, "queued");
    assert_eq!(row.settle.as_deref(), Some("enter_dropped_blocked"));
    assert!(f.core.entries[&f.id].delivery.left_typed);
    assert_eq!(f.core.send_meta.drops.get(&user_send.id).copied(), Some(1));

    // Part B: un-echoed paste past settle deadline writes Enter and marks settle_timeout.
    let mut f2 = unobserved("char-pe-timeout", &composer_bytes("", true));
    f2.core.observe().unwrap();
    let Reply::Delivery { send: timeout_send } = f2
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f2.id.clone(),
            text: "silent paste".into(),
        }))
        .unwrap()
    else {
        panic!("expected attempting send");
    };
    assert!(f2.core.entries[&f2.id].delivery.pending_enter.is_some());
    f2.core
        .entries
        .get_mut(&f2.id)
        .unwrap()
        .delivery
        .pending_enter
        .as_mut()
        .unwrap()
        .written = Instant::now() - (SETTLE + Duration::from_millis(100));
    f2.core.flush_enters().unwrap();
    assert!(f2.core.entries[&f2.id].delivery.pending_enter.is_none());
    wait_for_bytes(&f2, b"\r");
    let row2 = send_row(&f2, &timeout_send.id);
    assert_eq!(row2.status, "delivered");
    assert_eq!(row2.settle.as_deref(), Some("settle_timeout"));
}

#[test]
fn owner_prompt_jumps_ahead_of_queued_wake_rows() {
    let mut f = unobserved("char-wake-order", &composer_bytes("", false));
    f.core.observe().unwrap();
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();

    let wake_send = f
        .core
        .begin_send(
            CORE,
            &f.id,
            "worker finished".into(),
            vec![],
            true,
            "queued",
        )
        .unwrap();
    f.core.wake_rows.insert(wake_send.id.clone());
    f.core.core_rows.insert(wake_send.id.clone());

    let Reply::Delivery { send: user_send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "owner priority".into(),
        }))
        .unwrap()
    else {
        panic!("expected queued send");
    };

    let queue_rows = &f.core.entries[&f.id].meta.send_queue;
    assert_eq!(queue_rows.len(), 2);
    assert_eq!(queue_rows[0].id, user_send.id);
    assert_eq!(queue_rows[1].id, wake_send.id);
    crate::delivery::validate_queue(queue_rows, &f.core.entries[&f.id].meta.send_log).unwrap();
}

#[test]
fn close_and_incarnation_change_do_not_leak_inflight_state() {
    let mut f = unobserved("char-entry-cleanup", &composer_bytes("", false));
    f.core.observe().unwrap();

    // Deliver a prompt so EntryDelivery records in-flight correlation with send_id & incarnation.
    let Reply::Delivery { send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "first incarnation".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    let inflight = f.core.entries[&f.id]
        .delivery
        .inflight
        .clone()
        .expect("in-flight set on entry");
    assert_eq!(inflight.send_id.as_deref(), Some(send.id.as_str()));
    assert!(inflight.incarnation.is_some());

    // A stale incarnation on an entry must not block delivery for a new incarnation.
    let snapshot = f.core.snapshot_session(&f.core.entries[&f.id].meta);
    assert!(
        !f.core.entries[&f.id].delivery.delivery_open(
            &snapshot,
            inflight.incarnation.as_deref(),
            true,
            INFLIGHT_IDLE
        ),
        "same incarnation stays held while completion_seq has not advanced"
    );
    assert!(
        f.core.entries[&f.id].delivery.delivery_open(
            &snapshot,
            Some("999999:999999"),
            true,
            INFLIGHT_IDLE
        ),
        "different incarnation must not be blocked by stale in-flight mark"
    );

    // Closing the session clears all transient delivery state on the Entry.
    f.core
        .handle(Request::Session(SessionReq::Close { id: f.id.clone() }))
        .unwrap();
    let entry = &f.core.entries[&f.id];
    assert!(entry.delivery.inflight.is_none());
    assert!(entry.delivery.pending_enter.is_none());
    assert!(entry.delivery.submitted.is_none());
    assert!(entry.delivery.is_untouched());
}

#[test]
fn close_during_pending_enter_cancels_attempting_row_and_clears_exit_blockers() {
    let mut f = unobserved("char-close-pending-enter", &composer_bytes("", true));
    f.core.observe().unwrap();

    // Paste-mode prompt yields an `attempting` row with `pending_enter` set.
    let Reply::Delivery { send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "in-flight paste before close".into(),
        }))
        .unwrap()
    else {
        panic!("expected delivery reply");
    };
    assert_eq!(send.status, "attempting");
    assert!(f.core.entries[&f.id].delivery.pending_enter.is_some());
    assert_eq!(f.core.exit_blockers(0), 1);

    // Closing the session while Enter is pending must not strand the `attempting` row.
    f.core
        .handle(Request::Session(SessionReq::Close { id: f.id.clone() }))
        .unwrap();
    f.core.flush_delivery().unwrap();

    let entry = &f.core.entries[&f.id];
    assert!(entry.delivery.pending_enter.is_none());
    assert!(entry.meta.send_queue.is_empty());
    let logged = entry
        .meta
        .send_log
        .iter()
        .find(|s| s.id == send.id)
        .expect("canceled row must be recorded in send_log");
    assert_eq!(logged.status, "canceled");
    assert_eq!(f.core.exit_blockers(0), 0);
}

#[test]
fn close_cancels_queued_sends_synchronously_without_flush() {
    let mut f = unobserved("char-close-sync-cancel", &composer_bytes("", false));
    f.core.observe().unwrap();
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            queue::now_ms(),
        )
        .unwrap();

    let Reply::Delivery { send } = f
        .core
        .handle(Request::Session(SessionReq::AgentPrompt {
            id: f.id.clone(),
            text: "queued before close".into(),
        }))
        .unwrap()
    else {
        panic!("expected queued delivery reply");
    };
    assert_eq!(send.status, "queued");
    f.core
        .send_meta
        .widget_hashes
        .insert(send.id.clone(), "hash-1".into());

    // Close must cancel queued sends synchronously before returning Ack (no tick / flush_delivery needed).
    f.core
        .handle(Request::Session(SessionReq::Close { id: f.id.clone() }))
        .unwrap();

    let entry = &f.core.entries[&f.id];
    assert!(
        entry.meta.send_queue.is_empty(),
        "close must drain send_queue synchronously"
    );
    let logged = entry
        .meta
        .send_log
        .iter()
        .find(|s| s.id == send.id)
        .expect("canceled row must be in send_log immediately after close");
    assert_eq!(logged.status, "canceled");
    assert!(
        !f.core.send_meta.widget_hashes.contains_key(&send.id),
        "widget hash must be pruned on close"
    );
}

#[test]
fn failed_automatic_clear_waits_for_an_empty_box_before_owner_send() {
    let mut f = unobserved("failed-auto-clear", &composer_bytes("room notice", false));
    catch_up(&mut f);
    let id = f.id.clone();
    hook(&mut f, "UserPromptSubmit");
    hook(&mut f, "Stop");
    let row = f
        .core
        .begin_send(&id, &id, "room notice".into(), vec![], true, "queued")
        .unwrap();
    f.core.send_meta.retried.insert(row.id.clone());
    f.core.entries.get_mut(&id).unwrap().delivery.left_typed = true;
    f.core.tick().unwrap();
    wait_for_bytes(&f, &[0x15]);
    let now = Instant::now();
    f.core.send_meta.clean_wait.insert(
        row.id.clone(),
        (now - CLEAN_WAIT - Duration::from_secs(1), now),
    );
    f.core.tick().unwrap();
    assert_eq!(send_row(&f, &row.id).status, "failed");
    assert!(f.core.entries[&id].delivery.left_typed);
    assert!(!f.core.owner_text(&id));
    f.core.handle(text_request(&f, "fresh", true, &[])).unwrap();
    composer_keys(&mut f, &["enter"], &[]).unwrap();
    f.core.tick().unwrap();
    assert!(!got(&f).windows(5).any(|w| w == b"fresh"));
    f.core
        .entries
        .get_mut(&id)
        .unwrap()
        .observer
        .screen
        .feed(&composer_bytes("", false));
    w14_tick_until(&mut f, 20, "owner send never landed", |f| {
        got(f).windows(5).any(|w| w == b"fresh")
    });
    assert!(!f.core.entries[&id].delivery.left_typed);
}

#[test]
fn composer_waits_for_a_stalled_or_changed_owner_copy() {
    for (name, shown) in [("stalled-owner", "hi"), ("changed-owner", "hi there")] {
        let mut f = unobserved(name, &composer_bytes(shown, false));
        catch_up(&mut f);
        let id = f.id.clone();
        let row = f
            .core
            .begin_send("user", &id, "hi".into(), vec![], true, "queued")
            .unwrap();
        let delivery = &mut f.core.entries.get_mut(&id).unwrap().delivery;
        delivery.left_typed = true;
        delivery.set_dropped_copy(row.id.clone());
        if shown == "hi" {
            let now = Instant::now();
            f.core.send_meta.clean_wait.insert(row.id, (now, now));
        }
        f.core.handle(text_request(&f, "fresh", true, &[])).unwrap();
        composer_keys(&mut f, &["enter"], &[]).unwrap();
        assert!(got(&f).is_empty(), "{name}");
        assert!(
            rows(&f)
                .iter()
                .any(|s| s.content == "fresh" && s.status == "queued")
        );
    }
}

/// The screen of a task's next writer. The first one is gone, and the folder is a repository without a commit.
fn next_writer(name: &str) -> (Flood, crate::ledger::Ledger) {
    let mut f = unobserved(name, &composer_bytes("", false));
    f.core.observe().unwrap();
    // The home lies in this checkout, so git needs a repository of its own to stop at.
    let place = f.home.join("project");
    let made = std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&place)
        .status();
    assert!(made.unwrap().success());
    let ledger = crate::ledger::Ledger::open(&f.home);
    let (task, _) = ledger.make(&place, None, "Tax", &[], false, 1).unwrap();
    let seat = |id: &str| {
        serde_json::from_value(serde_json::json!({
            "session": id, "name": "Builder", "role": "builder", "writes": true, "at": 1, "worktree": place,
        }))
        .unwrap()
    };
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats = vec![seat("gone"), seat(&f.id)];
            Ok(true)
        })
        .unwrap();
    (f, ledger)
}
const STOP_POINT: &str = "Nunchiro could not read git here";

type ReadPoint = Option<crate::ledger::resume::StopPoint>;

/// The part of a lead's prompt that runs off the lock.
fn read_first(f: &Flood, text: &str) -> ReadPoint {
    let mut request = Request::Session(SessionReq::AgentPrompt {
        id: f.id.clone(),
        text: text.into(),
    });
    let asker = crate::plugins::Asker::Agent;
    first_message(&f.home, asker, "lead", &mut request).unwrap()
}
/// The part under the lock: what the seat gets, and its state.
fn prompt(f: &mut Flood, text: &str, read: ReadPoint) -> Result<(String, String), String> {
    let id = f.id.clone();
    match seats::agent_prompt(&mut f.core, "lead", &id, text.into(), read)? {
        Reply::Delivery { send } => Ok((send.content, send.status)),
        _ => panic!("expected delivery reply"),
    }
}

/// Nothing arrived, so the next message still has the role, the task and the place where the last writer stopped.
#[test]
fn a_refused_first_message_leaves_the_seat_due() {
    let (mut f, _) = next_writer("first-refused");
    let now = queue::now_ms();
    f.core
        .queue
        .screen(
            &f.id,
            queue::Kind::Dialog,
            "Trust folder?".into(),
            vec![],
            now,
        )
        .unwrap();
    let read = read_first(&f, "go on");
    assert_eq!(prompt(&mut f, "go on", read).unwrap_err(), "agent_blocked");
    let item = f.core.queue.items_of(&f.id)[0].id.clone();
    f.core.queue.remove(&item).unwrap();
    // In a turn the message only waits. It is accepted all the same.
    f.core
        .queue
        .observe(
            &f.id,
            "UserPromptSubmit",
            &serde_json::json!({}),
            "hook",
            now,
        )
        .unwrap();
    let read = read_first(&f, "go on");
    let (sent, status) = prompt(&mut f, "go on", read).unwrap();
    assert_eq!(status, "queued");
    for part in [": Tax\n", STOP_POINT, "\ngo on"] {
        assert!(sent.contains(part), "no {part:?}: {sent}");
    }
    let read = read_first(&f, "and then");
    assert_eq!(prompt(&mut f, "and then", read).unwrap().0, "and then");
}

#[test]
fn only_one_of_two_first_messages_has_the_stop_point() {
    let (mut f, _) = next_writer("first-twice");
    let reads = ["go on", "and then"].map(|text| (text, read_first(&f, text)));
    let sent = reads.map(|(text, read)| prompt(&mut f, text, read).unwrap().0);
    assert!(sent[0].contains(STOP_POINT), "{sent:?}");
    assert_eq!(sent[1], "and then");
}

#[test]
fn a_seat_that_moved_during_the_read_gets_no_old_stop_point() {
    for (what, title) in [("task", ": Fees\n"), ("folder", ": Tax\n")] {
        let (mut f, ledger) = next_writer(&format!("first-moved-{what}"));
        let read = read_first(&f, "go on");
        assert!(read.is_some(), "{what}");
        if what == "task" {
            let place = f.home.join("project");
            let (other, _) = ledger.make(&place, None, "Fees", &[], false, 2).unwrap();
            ledger
                .seat_with_write(&other.id, &f.id, "Builder", None, 3, &|_| false, true, None)
                .unwrap();
        } else {
            let task = ledger.of_seat(&f.id).unwrap().id;
            ledger
                .change_task_with_wakes(&task, |t, _| {
                    t.seats[1].worktree = Some(f.home.join("elsewhere"));
                    Ok(true)
                })
                .unwrap();
        }
        let sent = prompt(&mut f, "go on", read).unwrap().0;
        assert!(sent.contains(title) && sent.ends_with("\ngo on"), "{sent}");
        assert!(!sent.contains(STOP_POINT), "{what}: {sent}");
    }
}
