//! Queue-cap and pacing unit tests for `RemoteTab` (Q10 + REMOTE-CHAT-01).
use super::remote_tab::{
    BUSY, CHAT_POLL_TEST, INBOX_TEST, POLL_TEST, advance_chat_cursor, held, test_tab_pair,
};
use crate::{
    api::Request,
    chat::{Event as ChatEvent, Page as ChatPage},
    machines::chat_relay::{MAX_CHAT_PAGE_BYTES, validate_chat_page},
};
use std::{sync::atomic::Ordering, time::Duration};

#[test]
fn a_window_that_falls_behind_holds_the_read() {
    let max = super::UNACKED_MAX;
    assert!(
        !held(max * 4, None),
        "a window that never acks is not paced"
    );
    assert!(!held(max, Some(0)));
    assert!(held(max + 1, Some(0)));
    assert!(!held(max + 1, Some(1)), "an ack lets the read go on");
    assert!(
        !held(10, Some(99)),
        "an ack past what was sent holds nothing"
    );
}

/// Security look 11-17: the queue of requests for a machine had no bound. Over the count or the bytes a request is
/// refused, and a refused one leaves nothing counted.
#[test]
fn requests_over_the_bound_are_refused_not_queued() {
    let h = test_tab_pair();
    for i in 0..INBOX_TEST {
        assert!(h.tab.unwatch(format!("s{i}")).is_ok(), "{i}");
    }
    let counted = h.queued.load(Ordering::SeqCst);
    assert_eq!(h.tab.unwatch("one more".into()).unwrap_err(), BUSY);
    assert_eq!(h.queued.load(Ordering::SeqCst), counted);

    let h = test_tab_pair();
    let text = |n: usize| {
        Request::Chat(crate::api::ChatReq::SendText {
            id: "s".into(),
            text: "x".repeat(n),
            seen: vec![],
            composer: false,
            unheard: false,
        })
    };
    for frame in 0..3 {
        assert!(h.tab.call(frame, "m".into(), text(1 << 20)).is_ok());
    }
    assert_eq!(h.tab.call(3, "m".into(), text(1 << 20)).unwrap_err(), BUSY);
    assert!(
        h.tab.call(4, "m".into(), text(16)).is_ok(),
        "a small one still fits"
    );
}

#[test]
fn remote_chat_requests_respect_inbox_count_and_byte_bounds() {
    let h = test_tab_pair();
    for i in 0..INBOX_TEST {
        assert!(
            h.tab
                .chat(i as u64, format!("s{i}"), "macbook".into(), None, None)
                .is_ok(),
            "chat {i} should fit within INBOX={INBOX_TEST}"
        );
    }
    let counted = h.queued.load(Ordering::SeqCst);
    assert_eq!(
        h.tab
            .chat(999, "overflow".into(), "macbook".into(), None, None)
            .unwrap_err(),
        BUSY
    );
    assert_eq!(
        h.queued.load(Ordering::SeqCst),
        counted,
        "refused chat request must not leak queued byte count"
    );

    let h = test_tab_pair();
    let big = || {
        Request::Chat(crate::api::ChatReq::SendText {
            id: "s".into(),
            text: "x".repeat(1 << 20),
            seen: vec![],
            composer: false,
            unheard: false,
        })
    };
    for frame in 0..3 {
        assert!(h.tab.call(frame, "m".into(), big()).is_ok());
    }
    assert!(
        h.tab.chat(10, "s1".into(), "m".into(), None, None).is_ok(),
        "small chat request fits under 4 MiB byte bound"
    );
}

// Fable S6: INBOX_BYTES weight() must account for actual string field lengths on all forwarded ops.
#[test]
fn weight_enforces_inbox_bytes_on_files_diff_handoff_and_set_mode() {
    let cases: Vec<(&str, Request)> = vec![
        (
            "FilesSearch",
            Request::FilesSearch {
                root: "s1".into(),
                query: "q".repeat(1 << 20),
                path: String::new(),
                names: false,
            },
        ),
        (
            "DiffFile",
            Request::Chat(crate::api::ChatReq::DiffFile {
                session: "s1".into(),
                path: "p".repeat(1 << 20),
                scope: Default::default(),
            }),
        ),
        (
            "HandoffPreview",
            Request::Chat(crate::api::ChatReq::HandoffPreview {
                id: "s1".into(),
                through: Some("t".repeat(1 << 20)),
                last_five: false,
            }),
        ),
        (
            "SetMode",
            Request::Permission(crate::api::PermissionReq::SetMode {
                id: "s1".into(),
                mode: "m".repeat(1 << 20),
            }),
        ),
    ];
    for (name, req) in cases {
        let h = test_tab_pair();
        for frame in 0..3 {
            assert!(
                h.tab.call(frame, "m".into(), req.clone()).is_ok(),
                "{name} #{frame} should fit under 4 MiB"
            );
        }
        assert_eq!(
            h.tab.call(3, "m".into(), req).unwrap_err(),
            BUSY,
            "{name} #3 (4th MiB) must be refused by INBOX_BYTES"
        );
    }
}

// Fable S5 / Carbon S3.2: untrusted ChatPage schema, 2 MiB payload cap, non-machine-prefixed errors, and monotonic cursor.
#[test]
fn chat_page_validation_and_monotonic_cursor_reject_untrusted_pages() {
    let mk_page = |schema_version: u32, events: Vec<ChatEvent>, end: u64, skipped: u64| ChatPage {
        schema_version,
        generation: 1,
        events,
        before: None,
        end,
        banner: None,
        skipped,
        no_transcript: None,
    };
    let mk_ev = |schema_version: u32, cursor: u64, text: &str| ChatEvent {
        schema_version,
        cursor,
        data: serde_json::json!({"kind": "message", "role": "assistant", "text": text}),
    };

    // Valid schema 1 page passes.
    let ok_page = mk_page(1, vec![mk_ev(1, 2, "ok")], 2, 0);
    assert!(validate_chat_page(&ok_page).is_ok());

    // Bad page schema_version rejected WITHOUT "machine " prefix (so watch terminates cleanly).
    let bad_schema = mk_page(2, vec![mk_ev(1, 2, "x")], 2, 0);
    let err = validate_chat_page(&bad_schema).unwrap_err();
    assert!(
        !err.starts_with("machine "),
        "must not mask as transient: {err}"
    );

    // Bad event schema_version rejected.
    let bad_ev = mk_page(1, vec![mk_ev(9, 2, "x")], 2, 0);
    assert!(validate_chat_page(&bad_ev).is_err());

    // Oversized (> 2 MiB) payload rejected.
    let huge = mk_page(
        1,
        vec![mk_ev(1, 2, &"a".repeat(MAX_CHAT_PAGE_BYTES + 1024))],
        2,
        0,
    );
    let huge_err = validate_chat_page(&huge).unwrap_err();
    assert!(!huge_err.starts_with("machine "), "{huge_err}");

    // Monotonic cursor: advancing cursor pushes and updates after.
    let (mut after, mut skipped) = (5, 1);
    let adv = mk_page(1, vec![mk_ev(1, 6, "new"), mk_ev(1, 7, "newer")], 7, 1);
    assert_eq!(
        advance_chat_cursor(&mut after, &mut skipped, &adv),
        Ok(true)
    );
    assert_eq!(after, 7);

    // Non-advancing cursor (cursor <= after) MUST fail to prevent push loops.
    let dup = mk_page(1, vec![mk_ev(1, 7, "replay")], 7, 1);
    let dup_err = advance_chat_cursor(&mut after, &mut skipped, &dup).unwrap_err();
    assert!(!dup_err.starts_with("machine "), "{dup_err}");

    // Out-of-order cursors within one page MUST fail.
    let ooo = mk_page(1, vec![mk_ev(1, 9, "a"), mk_ev(1, 8, "b")], 9, 1);
    assert!(advance_chat_cursor(&mut after, &mut skipped, &ooo).is_err());

    // Oscillating/regressive skipped with empty events MUST NOT push.
    let regressive_skip = mk_page(1, vec![], 7, 0);
    assert_eq!(
        advance_chat_cursor(&mut after, &mut skipped, &regressive_skip),
        Ok(false)
    );
    // Strictly increasing skipped with empty events pushes once and advances skipped.
    let more_skip = mk_page(1, vec![], 7, 2);
    assert_eq!(
        advance_chat_cursor(&mut after, &mut skipped, &more_skip),
        Ok(true)
    );
    assert_eq!(skipped, 2);
}

// Fable S3: remote chat polling cadence is decoupled (>= 1000 ms) from PTY 250 ms polling, and unwatch_chat is bounded.
#[test]
fn chat_poll_cadence_is_decoupled_and_unwatch_chat_is_bounded() {
    assert!(CHAT_POLL_TEST >= Duration::from_secs(1));
    assert!(CHAT_POLL_TEST > POLL_TEST);
    let h = test_tab_pair();
    assert!(h.tab.unwatch_chat("remote-1".into()).is_ok());
}

#[test]
fn chat_frame_forwards_generation_so_stale_before_cursor_resets_cleanly() {
    use super::remote_tab::{TabEnv, try_chat_text_frame};
    use std::{
        collections::{BTreeMap, BTreeSet},
        sync::{Arc, Mutex, atomic::AtomicBool},
    };

    let home = std::env::temp_dir().join(format!("nunchiro-remote-tab-gen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let project = home.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let mut sessions = crate::sessions::Sessions::open(&home).unwrap();
    let mut store = crate::chat::Store::open(&home, "s-gen").unwrap();
    store.stop("t1", "done").unwrap();
    let current_gen = store.generation();
    drop(store);

    let meta: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "s-gen",
        "kind": "claude",
        "project": project,
        "cwd": project,
        "label": "s-gen",
        "state": "closed",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
    }))
    .unwrap();
    sessions.insert_test_entry(meta);

    let registry = Arc::new(Mutex::new(sessions));
    let stopping = Arc::new(AtomicBool::new(false));
    let lease = super::Lease::new(|| {});
    let env = TabEnv {
        owner: true,
        registry: &registry,
        home: &home,
        stopping: &stopping,
        lease: &lease,
    };
    let mut remote = None;
    let mut watches = BTreeMap::new();
    let mut remote_watches = BTreeSet::new();

    // Without generation, a stale out-of-range `before` cursor returns "invalid chat cursor".
    let err_frame = try_chat_text_frame(
        r#"{"id":1,"chat":"s-gen","before":9999}"#,
        &env,
        &mut remote,
        &mut watches,
        &mut remote_watches,
    )
    .flatten()
    .expect("chat frame reply");
    assert_eq!(
        err_frame["response"]["Err"].as_str(),
        Some("invalid chat cursor")
    );

    // With mismatched generation, `handle_chat_frame` forwards `generation` so stale `before` is filtered cleanly.
    let stale_gen = current_gen + 99;
    let ok_frame = try_chat_text_frame(
        &format!(r#"{{"id":2,"chat":"s-gen","before":9999,"generation":{stale_gen}}}"#),
        &env,
        &mut remote,
        &mut watches,
        &mut remote_watches,
    )
    .flatten()
    .expect("chat frame reply with generation");
    assert!(
        ok_frame["response"]["Ok"]["page"].is_object(),
        "stale before with mismatched generation must return a fresh page, got: {ok_frame}"
    );
    assert_eq!(
        ok_frame["response"]["Ok"]["page"]["generation"].as_u64(),
        Some(current_gen)
    );

    // Remote owner-chat-read path (`ChatReq::ChatPage` -> `classify_owner_chat_read` -> `run_owner_chat_read`)
    // also forwards `generation` so stale `before` on remote tabs resets cleanly, while `generation: None`
    // is omitted on the wire for backward compatibility with protocol-2 peers.
    let no_gen_req = Request::Chat(crate::api::ChatReq::ChatPage {
        id: "s-gen".into(),
        before: Some(9999),
        after: None,
        generation: None,
    });
    assert!(
        !serde_json::to_string(&no_gen_req)
            .unwrap()
            .contains("generation"),
        "generation: None must be omitted on the wire for protocol-2 compatibility"
    );
    let read_no_gen = crate::machines::chat_relay::classify_owner_chat_read(&no_gen_req)
        .expect("classify ChatPage");
    let err_remote =
        crate::server::run_owner_chat_read(registry.lock().unwrap(), &home, &registry, read_no_gen);
    assert_eq!(err_remote.unwrap_err(), "invalid chat cursor");

    let with_gen_req = Request::Chat(crate::api::ChatReq::ChatPage {
        id: "s-gen".into(),
        before: Some(9999),
        after: None,
        generation: Some(stale_gen),
    });
    let read_with_gen = crate::machines::chat_relay::classify_owner_chat_read(&with_gen_req)
        .expect("classify ChatPage with generation");
    let ok_remote = crate::server::run_owner_chat_read(
        registry.lock().unwrap(),
        &home,
        &registry,
        read_with_gen,
    )
    .expect("remote read_chat with mismatched generation must reset stale before");
    match ok_remote {
        crate::api::Reply::ChatPage { page, .. } => assert_eq!(page.generation, current_gen),
        other => panic!("expected Reply::ChatPage, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&home);
}
