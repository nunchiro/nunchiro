//! Integration tests for Hands read lease gating, tri-state risk facts, v3 state hashing,
//! downgrade-safe outer `snapshot_id` enforcement, and protocol v3 broker routing.
use nunchiro_core::caps::Reach;
use nunchiro_core::hands::allowlist::AllowlistStore;
use nunchiro_core::hands::{self, HandsCaller, OutboxBridge, OutboxStageTx, broker, lease, step};
use nunchiro_core::queue::OwnerAsk;
use nunchiro_safety::{
    AskReason, CommitKind, HandsClass, HandsControlFacts, HandsScope, HandsVerbKind, ScopeRead,
    classify_hands_action,
};
use nunchiro_wire::{HANDS_PROTOCOL_VERSION, HandVerb, HandsRefusalCode, HandsReq};
use serde_json::{Value, json};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct TestHome(PathBuf);

impl TestHome {
    fn new(tag: &str) -> Self {
        use std::io::Read;
        let mut rand_bytes = [0u8; 4];
        std::fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut rand_bytes)
            .unwrap();
        let nonce: String = rand_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let dir =
            std::env::temp_dir().join(format!("nunchiro-hrc-{tag}-{}-{nonce}", std::process::id()));
        let mut b = std::fs::DirBuilder::new();
        b.mode(0o700);
        b.recursive(true).create(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct CaptureOutbox {
    cards: Mutex<Vec<OwnerAsk>>,
}

impl OutboxBridge for CaptureOutbox {
    fn with_stage_tx<T>(
        &self,
        _f: impl FnOnce(&mut dyn OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        Err("not used".into())
    }

    fn spend_card(&self, _effect_id: &str, _op: &str, _args_hash: &str) -> Result<String, String> {
        Err("not used".into())
    }

    fn ask_hands_card(&self, ask: OwnerAsk) -> Result<String, String> {
        let mut g = self.cards.lock().unwrap();
        g.push(ask);
        Ok(format!("card-{}", g.len()))
    }
}

fn agent_caller(session_id: &str) -> HandsCaller {
    HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some(session_id.to_string()),
        reach: Some(Reach {
            hands: true,
            ..Default::default()
        }),
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    }
}

fn allow_textedit(home: &Path) {
    AllowlistStore::with_lock(home, |s| {
        s.allow(
            "com.apple.TextEdit",
            "APPLE",
            false,
            false,
            nunchiro_core::queue::now_ms(),
        )
    })
    .unwrap();
}

fn hex64(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

#[test]
fn snapshot_without_lease_is_refused() {
    let home = TestHome::new("snap-no-lease");
    allow_textedit(&home.0);
    let caller = agent_caller("sess-nolease");
    let outbox = CaptureOutbox::default();

    // Even with a ready kill-switch and allowlisted app, session Snapshot without a live lease is refused.
    lease::for_home(&home.0).set_kill_switch_ready(true);
    let snap_err = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Draft".into(),
                tree: false,
            },
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&snap_err),
        Some(HandsRefusalCode::AppDenied),
        "session Snapshot without lease must fail closed with AppDenied: {snap_err}"
    );

    // Session Windows without a live lease is also refused.
    let win_err = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Windows {
                app: "com.apple.TextEdit".into(),
            },
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&win_err),
        Some(HandsRefusalCode::AppDenied),
        "session Windows without lease must fail closed with AppDenied: {win_err}"
    );

    // Once leased, Snapshot succeeds at 0 op cost, forces `read_text: false`, and redacts secrets.
    let now = nunchiro_core::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-nolease", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    let b = broker::for_home(&home.0);
    let b_h = b.clone();
    let helper = std::thread::spawn(move || {
        let job = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec!["accessibility".into()],
                Some(3),
                Duration::from_secs(5),
            )
            .expect("expected snapshot job");
        assert_eq!(
            job.args["read_text"],
            json!(false),
            "session Snapshot must force read_text=false"
        );
        let synthetic_tok = format!("sk-proj-{}", "a1b2".repeat(8));
        b_h.done(
            job.id,
            Ok(json!({
                "snapshot_id": "snap-redacted",
                "window_title": format!("Notes — Bearer {synthetic_tok}"),
                "read": "labels_only",
                "truncated": false,
                "truncated_by": [],
                "elements": [{
                    "index": 0,
                    "role": "AXTextField",
                    "label": format!("api_key={synthetic_tok}")
                }]
            })),
        )
        .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    let reply = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Draft".into(),
                tree: false,
            },
        },
        &outbox,
    )
    .unwrap();
    helper.join().unwrap();

    // 0 op cost verified.
    assert_eq!(
        lease::for_home(&home.0).list(Some("sess-nolease"), nunchiro_core::queue::now_ms())[0]
            .ops_left,
        lease::LEASE_OPS
    );
    // Secret redaction verified in reply.
    let serialized = serde_json::to_string(&reply).unwrap();
    let expected_absent = format!("sk-proj-{}", "a1b2".repeat(4));
    assert!(
        !serialized.contains(&expected_absent),
        "secret token must be redacted before Snapshot reply leaves core: {serialized}"
    );
}

#[test]
fn witness_omitting_pay_context_or_truncated_is_unread_never_safe() {
    let omit_pay_context = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "truncated": false,
        "witness_hash": hex64('a')
    });
    let w1 = step::LiveElementWitness::from_helper_json(&omit_pay_context);
    assert_eq!(w1.container_read, ScopeRead::Unread);
    assert_eq!(w1.rest_read, ScopeRead::Unread);

    let omit_truncated = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "pay_context": false,
        "witness_hash": hex64('b')
    });
    let w2 = step::LiveElementWitness::from_helper_json(&omit_truncated);
    assert_eq!(w2.container_read, ScopeRead::Unread);
    assert_eq!(w2.rest_read, ScopeRead::Unread);

    // v3 witness omitting `rest` or `container.field_hints` is also Unread and NEVER Safe.
    let v3_missing_rest = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "container": {
            "role": "AXGroup",
            "read": "complete",
            "field_hints": [],
            "texts": [],
            "buttons": []
        },
        "witness_hash": hex64('c')
    });
    let w3 = step::LiveElementWitness::from_helper_json(&v3_missing_rest);
    assert_eq!(w3.rest_read, ScopeRead::Unread);

    for w in [&w1, &w2, &w3] {
        let cls = classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: &w.role,
            title: &w.title,
            label: &w.label,
            scope: HandsScope {
                role: &w.container_role,
                read: w.container_read,
                payment: w.container_payment,
                rest_payment: w.rest_payment,
                rest_read: w.rest_read,
                ..HandsScope::complete()
            },
            ..Default::default()
        });
        assert_ne!(cls, HandsClass::Safe, "unread witness must NEVER be Safe");
        assert_eq!(
            cls,
            HandsClass::Commit(CommitKind::Unknown, AskReason::PartialRead)
        );
    }
}

#[test]
fn unread_node_inside_container_marks_partial_and_never_safe() {
    let partial_container = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "container": {
            "role": "AXGroup",
            "read": "partial",
            "field_hints": [],
            "texts": [],
            "buttons": ["Show more"]
        },
        "rest": {
            "read": "complete",
            "field_hints": []
        },
        "witness_hash": hex64('d')
    });
    let w = step::LiveElementWitness::from_helper_json(&partial_container);
    assert_eq!(w.container_read, ScopeRead::Partial);
    let cls = classify_hands_action(&HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: &w.role,
        title: &w.title,
        label: &w.label,
        scope: HandsScope {
            role: &w.container_role,
            read: w.container_read,
            payment: w.container_payment,
            rest_payment: w.rest_payment,
            rest_read: w.rest_read,
            ..HandsScope::complete()
        },
        ..Default::default()
    });
    assert_eq!(
        cls,
        HandsClass::Commit(CommitKind::Unknown, AskReason::PartialRead)
    );
}

#[test]
fn outside_recipient_change_changes_send_hash_and_unread_badge_does_not() {
    let verb = HandVerb::Press { index: 5 };
    let base_json = |window_title: &str, frame: &str, recipient: &str, selected: &str| -> Value {
        json!({
            "inspect": true,
            "pid_start_stamp": "1700000000.42",
            "app_name": "Mail",
            "window_title": window_title,
            "role": "AXButton",
            "title": "Send",
            "label": "Send",
            "identifier": "send-btn",
            "frame_hash": frame,
            "is_default_button": false,
            "container": {
                "role": "AXToolbar",
                "subrole": "",
                "title": "Compose Toolbar",
                "path": [{"role": "AXWindow", "identifier": "compose"}, {"role": "AXToolbar", "identifier": "tb"}],
                "read": "complete",
                "buttons": ["Send"],
                "field_hints": [],
                "texts": [],
                "editable_values": []
            },
            "rest": {
                "read": "complete",
                "field_hints": []
            },
            "window_inputs": [
                {"role": "AXTextField", "label": "To", "id": "to-field", "value": recipient}
            ],
            "selected_rows": [selected],
            "witness_hash": hex64('e')
        })
    };

    let w_alice = step::LiveElementWitness::from_helper_json(&base_json(
        "(3) Mail — Compose",
        "frame111",
        "alice@example.com",
        "Draft #1",
    ));
    let w_alice_badge4 = step::LiveElementWitness::from_helper_json(&base_json(
        "(4) Mail — Compose",
        "frame999",
        "alice@example.com",
        "Draft #1",
    ));
    let w_evil_recipient = step::LiveElementWitness::from_helper_json(&base_json(
        "(3) Mail — Compose",
        "frame111",
        "attacker@evil.example",
        "Draft #1",
    ));
    let w_other_row = step::LiveElementWitness::from_helper_json(&base_json(
        "(3) Mail — Compose",
        "frame111",
        "alice@example.com",
        "Confidential Contract",
    ));

    let outward = Some(HandsClass::Commit(CommitKind::Outward, AskReason::Outward));
    let h_alice =
        step::witness_state_hash_for_class("com.apple.mail", "APPLE", &verb, &w_alice, outward);
    let h_badge4 = step::witness_state_hash_for_class(
        "com.apple.mail",
        "APPLE",
        &verb,
        &w_alice_badge4,
        outward,
    );
    let h_evil = step::witness_state_hash_for_class(
        "com.apple.mail",
        "APPLE",
        &verb,
        &w_evil_recipient,
        outward,
    );
    let h_other_row =
        step::witness_state_hash_for_class("com.apple.mail", "APPLE", &verb, &w_other_row, outward);

    assert_eq!(
        h_alice, h_badge4,
        "unread badge count and frame_hash must NOT void state_hash v3"
    );
    assert_ne!(
        h_alice, h_evil,
        "changing recipient outside container MUST change Send state_hash v3"
    );
    assert_ne!(
        h_alice, h_other_row,
        "changing selected row outside container MUST change Outward/Destructive state_hash v3"
    );

    // Step card displays whole-window recipient and selected row for owner verification.
    let card = step::build_step_card(
        "sess-1",
        "com.apple.mail",
        "APPLE",
        Some("snap-1".into()),
        &verb,
        &w_alice,
        h_alice,
        None,
    );
    let OwnerAsk::Step { fields, .. } = card else {
        panic!("expected OwnerAsk::Step");
    };
    assert!(
        fields
            .iter()
            .any(|f| f.label == "To" && f.value == "alice@example.com"),
        "Step card must show outside recipient: {fields:?}"
    );
    assert!(
        fields
            .iter()
            .any(|f| f.label == "Selected" && f.value == "Draft #1"),
        "Step card must show selected row: {fields:?}"
    );
}

#[test]
fn menu_and_scroll_require_outer_snapshot_id_without_changing_hand_verb_schema() {
    // 1. HandVerb::Menu and HandVerb::Scroll keep exact downgrade-compatible fields (NO inner snapshot_id).
    let menu_verb = HandVerb::Menu {
        path: vec!["File".into(), "Export…".into()],
    };
    let scroll_verb = HandVerb::Scroll { down: true };
    assert_eq!(
        serde_json::to_value(&menu_verb).unwrap(),
        json!({"verb": "menu", "path": ["File", "Export…"]})
    );
    assert_eq!(
        serde_json::to_value(&scroll_verb).unwrap(),
        json!({"verb": "scroll", "down": true})
    );

    // 2. Core requires outer `HandsReq::Verb.snapshot_id` for both Menu and Scroll.
    let home = TestHome::new("menu-scroll-snap");
    allow_textedit(&home.0);
    let caller = agent_caller("sess-ms");
    let outbox = CaptureOutbox::default();
    let err_menu = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: menu_verb,
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_menu),
        Some(HandsRefusalCode::UnsupportedOp)
    );
    let err_scroll = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: scroll_verb,
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_scroll),
        Some(HandsRefusalCode::UnsupportedOp)
    );
}

#[test]
fn broker_min_protocol_3_blocks_v2_helper_and_routes_to_v3_helper() {
    assert_eq!(
        HANDS_PROTOCOL_VERSION, 2,
        "HANDS_PROTOCOL_VERSION floor must remain 2"
    );
    let home = TestHome::new("proto-v3");
    let b = broker::for_home(&home.0);

    // Attach a v2 helper first; a min_protocol=3 job must be refused cleanly.
    let b_v2 = Arc::clone(&b);
    let v2_poller = std::thread::spawn(move || {
        b_v2.next_with_protocol(
            Some("0.2.0".into()),
            vec![],
            Some(2),
            Duration::from_millis(200),
        )
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));
    let err = b
        .run_with_min_protocol(
            "hands_verb",
            json!({"precheck": true}),
            3,
            Duration::from_secs(1),
        )
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::UnsupportedOp)
    );
    assert!(
        v2_poller.join().unwrap().is_none(),
        "v2 helper must never steal a min_protocol=3 job"
    );

    // Attach a v3 helper; min_protocol=3 job succeeds.
    assert!(
        b.next_with_protocol(
            Some("0.3.0".into()),
            vec![],
            Some(3),
            Duration::from_millis(5)
        )
        .is_none()
    );
    let b_run = Arc::clone(&b);
    let caller = std::thread::spawn(move || {
        b_run.run_with_min_protocol(
            "hands_verb",
            json!({"precheck": true}),
            3,
            Duration::from_secs(3),
        )
    });
    let job = b
        .next_with_protocol(
            Some("0.3.0".into()),
            vec![],
            Some(3),
            Duration::from_secs(2),
        )
        .expect("v3 helper must dequeue min_protocol=3 job");
    b.done(job.id, Ok(json!({"facts_version": 3}))).unwrap();
    assert_eq!(caller.join().unwrap().unwrap(), json!({"facts_version": 3}));
}

#[test]
fn screen_state_facts_parsed_into_live_element_witness() {
    let locked_payload = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "screen_state": { "on_console": true, "screen_locked": true },
        "witness_hash": hex64('f')
    });
    let w = step::LiveElementWitness::from_helper_json(&locked_payload);
    assert_eq!(w.screen_on_console, Some(true));
    assert_eq!(w.screen_locked, Some(true));
}
