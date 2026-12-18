//! Integration tests for Hands read lease gating, tri-state risk facts, v3 state hashing,
//! downgrade-safe outer `snapshot_id` enforcement, and protocol v3 broker routing.
use nunchiro_core::caps::Reach;
use nunchiro_core::hands::allowlist::AllowlistStore;
use nunchiro_core::hands::{
    self, HandsCaller, HandsDoor, OutboxBridge, OutboxStageTx, broker, lease, steer, step,
};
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

    fn ask_hands_step(
        &self,
        ask: OwnerAsk,
        _step: nunchiro_core::hands::step::NewStep,
    ) -> Result<String, String> {
        self.ask_hands_card(ask)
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
        door: HandsDoor::ByReach { private: false },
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
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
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

/// The floor of a job comes from the job table, not from its caller: a helper below it never gets the job, and one at
/// it does.
#[test]
fn the_job_table_floor_blocks_an_older_helper_and_routes_to_a_current_one() {
    use nunchiro_core::hands::gate::{Authority, HANDS_ACT_PROTOCOL};
    assert_eq!(
        HANDS_PROTOCOL_VERSION, 2,
        "HANDS_PROTOCOL_VERSION floor must remain 2"
    );
    let home = TestHome::new("proto-floor");
    let b = broker::for_home(&home.0);
    let check = || json!({"verb": {"verb": "press", "index": 0}, "precheck": true});

    let b_old = Arc::clone(&b);
    let old_poller = std::thread::spawn(move || {
        b_old.next_with_protocol(
            Some("0.2.0".into()),
            vec![],
            Some(HANDS_ACT_PROTOCOL - 1),
            Duration::from_millis(200),
        )
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));
    let err = b
        .run(
            "hands_verb",
            check(),
            &Authority::Owner,
            Duration::from_secs(1),
        )
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::UnsupportedOp)
    );
    assert!(
        old_poller.join().unwrap().is_none(),
        "an older helper must never get the job"
    );

    assert!(
        b.next_with_protocol(
            Some("0.3.0".into()),
            vec![],
            Some(HANDS_ACT_PROTOCOL),
            Duration::from_millis(5)
        )
        .is_none()
    );
    let b_run = Arc::clone(&b);
    let caller = std::thread::spawn(move || {
        b_run.run(
            "hands_verb",
            check(),
            &Authority::Owner,
            Duration::from_secs(3),
        )
    });
    let job = b
        .next_with_protocol(
            Some("0.3.0".into()),
            vec![],
            Some(HANDS_ACT_PROTOCOL),
            Duration::from_secs(2),
        )
        .expect("a current helper must get the job");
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

#[test]
fn fix1_apps_verb_is_lease_scoped_for_sessions_and_skips_helper_when_unleased() {
    let home = TestHome::new("apps-scoped");
    allow_textedit(&home.0);
    let sess_a = agent_caller("sess-a");
    let sess_b = agent_caller("sess-b");
    let outbox = CaptureOutbox::default();

    lease::for_home(&home.0).set_kill_switch_ready(true);
    lease::for_home(&home.0)
        .grant(
            "sess-a",
            "com.apple.TextEdit",
            "APPLE",
            nunchiro_core::queue::now_ms(),
        )
        .unwrap();

    // Session B has ZERO leases -> must immediately return {"apps": []} without hitting broker/helper!
    let reply_b = hands::handle_request(
        &home.0,
        &sess_b,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Apps,
        },
        &outbox,
    )
    .expect("unleased session Apps must return empty list without spawning helper");
    match reply_b {
        nunchiro_wire::HandsReply::VerbResult { verb, data } => {
            assert_eq!(verb, "apps");
            assert_eq!(data["apps"], json!([]));
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }

    // Session A holds a live TextEdit lease -> broker only receives TextEdit in allowlist.
    let b = broker::for_home(&home.0);
    let b_h = b.clone();
    let helper = std::thread::spawn(move || {
        let job = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected apps job for leased session A");
        let allowlist = job.args["allowlist"].as_array().unwrap();
        assert_eq!(allowlist.len(), 1);
        assert_eq!(allowlist[0]["bundle_id"], json!("com.apple.TextEdit"));
        b_h.done(
            job.id,
            Ok(json!({
                "apps": [
                    {"bundle_id": "com.apple.TextEdit", "team_id": "APPLE", "is_apple_platform": true, "name": "TextEdit"}
                ]
            })),
        )
        .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));
    let reply_a = hands::handle_request(
        &home.0,
        &sess_a,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Apps,
        },
        &outbox,
    )
    .unwrap();
    helper.join().unwrap();
    match reply_a {
        nunchiro_wire::HandsReply::VerbResult { data, .. } => {
            assert_eq!(data["apps"].as_array().unwrap().len(), 1);
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }
}

#[test]
fn fix1_unconditional_min_protocol_3_blocks_v2_helper_on_snapshot_and_precheck() {
    let home = TestHome::new("uncond-v3");
    allow_textedit(&home.0);
    let caller = agent_caller("sess-v3");
    let outbox = CaptureOutbox::default();
    lease::for_home(&home.0).set_kill_switch_ready(true);
    lease::for_home(&home.0)
        .grant(
            "sess-v3",
            "com.apple.TextEdit",
            "APPLE",
            nunchiro_core::queue::now_ms(),
        )
        .unwrap();
    steer::note_snapshot(
        &home.0,
        "sess-v3",
        "snap-1",
        &steer::stamp(&home.0, "sess-v3"),
    );

    // Attach a v2 helper ONLY; handle_request for Snapshot and Press MUST refuse with UnsupportedOp!
    let b = broker::for_home(&home.0);
    let b_v2 = Arc::clone(&b);
    let v2_poller = std::thread::spawn(move || {
        b_v2.next_with_protocol(
            Some("0.2.0".into()),
            vec![],
            Some(2),
            Duration::from_millis(400),
        )
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    let snap_err = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Doc".into(),
                tree: false,
            },
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&snap_err),
        Some(HandsRefusalCode::UnsupportedOp),
        "Snapshot must unconditionally require min_protocol=3 against v2 helper: {snap_err}"
    );

    let press_err = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&press_err),
        Some(HandsRefusalCode::UnsupportedOp),
        "Press precheck must unconditionally require min_protocol=3 against v2 helper: {press_err}"
    );
    assert!(
        v2_poller.join().unwrap().is_none(),
        "v2 helper must never receive a v3 job"
    );
}

#[test]
fn fix1_missing_texts_buttons_booleans_and_shortcut_mods_fail_closed() {
    // 1. Missing `texts` or `buttons` in v3 container degrades container_read to Unread.
    let missing_texts = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "is_default_button": false,
        "window_edited": false,
        "in_web_content": false,
        "target_value_luhn": false,
        "container": { "role": "AXGroup", "read": "complete", "field_hints": [], "buttons": [] },
        "rest": { "read": "complete", "field_hints": [] },
        "witness_hash": hex64('a')
    });
    let wt = step::LiveElementWitness::from_helper_json(&missing_texts);
    assert_eq!(wt.container_read, ScopeRead::Unread);

    let missing_buttons = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "is_default_button": false,
        "window_edited": false,
        "in_web_content": false,
        "target_value_luhn": false,
        "container": { "role": "AXGroup", "read": "complete", "field_hints": [], "texts": [] },
        "rest": { "read": "complete", "field_hints": [] },
        "witness_hash": hex64('b')
    });
    let wb = step::LiveElementWitness::from_helper_json(&missing_buttons);
    assert_eq!(wb.container_read, ScopeRead::Unread);

    // 2. Missing boolean facts in v3 degrade to Partial and fail-closed `window_edited = true`.
    let missing_bools = json!({
        "inspect": true,
        "role": "AXButton",
        "subrole": "AXCloseButton",
        "title": "Close",
        "label": "Close",
        "is_close_button": true,
        "container": { "role": "AXGroup", "read": "complete", "field_hints": [], "texts": [], "buttons": [] },
        "rest": { "read": "complete", "field_hints": [] },
        "witness_hash": hex64('c')
    });
    let wbool = step::LiveElementWitness::from_helper_json(&missing_bools);
    assert!(
        wbool.window_edited,
        "missing window_edited must fail closed to true"
    );
    assert_ne!(wbool.container_read, ScopeRead::Complete);

    // 3. Rolling-update compat: v3 payload with legacy `pay_context: true, truncated: true`
    //    AND complete `container`/`rest` MUST use v3 scopes (Complete, no fake card_number).
    let rolling_v3 = json!({
        "inspect": true,
        "pay_context": true,
        "truncated": true,
        "role": "AXButton",
        "title": "Show more",
        "label": "Show more",
        "is_default_button": false,
        "window_edited": false,
        "in_web_content": false,
        "target_value_luhn": false,
        "container": { "role": "AXGroup", "read": "complete", "field_hints": [], "texts": [], "buttons": ["Show more"] },
        "rest": { "read": "complete", "field_hints": [] },
        "witness_hash": hex64('d')
    });
    let wr = step::LiveElementWitness::from_helper_json(&rolling_v3);
    assert_eq!(wr.container_read, ScopeRead::Complete);
    assert_eq!(wr.rest_read, ScopeRead::Complete);
    assert!(!wr.container_payment.card_number);

    // 4. Shortcut with missing `mods` must NOT default to 0 (Command-only ⌘F Safe).
    let missing_mods = json!({
        "inspect": true,
        "role": "AXMenuItem",
        "title": "Find & Replace",
        "label": "Find & Replace",
        "shortcut": { "char": "F" },
        "is_default_button": false,
        "window_edited": false,
        "in_web_content": false,
        "target_value_luhn": false,
        "container": { "role": "AXWindow", "read": "complete", "field_hints": [], "texts": [], "buttons": [] },
        "rest": { "read": "complete", "field_hints": [] },
        "witness_hash": hex64('e')
    });
    let wm = step::LiveElementWitness::from_helper_json(&missing_mods);
    assert_eq!(wm.shortcut_mods, None);
}

#[test]
fn fix1_windows_identifier_handoff_redaction_and_cvv_scrubbing() {
    let home = TestHome::new("redact-all");
    allow_textedit(&home.0);
    let caller = agent_caller("sess-red");
    let outbox = CaptureOutbox::default();
    lease::for_home(&home.0).set_kill_switch_ready(true);
    lease::for_home(&home.0)
        .grant(
            "sess-red",
            "com.apple.TextEdit",
            "APPLE",
            nunchiro_core::queue::now_ms(),
        )
        .unwrap();

    let tok = format!("sk-proj-{}", "c3d4".repeat(8));
    let leak_prefix = format!("sk-proj-{}", "c3d4".repeat(4));
    let b = broker::for_home(&home.0);
    let b_h = b.clone();
    let tok_h = tok.clone();
    let helper = std::thread::spawn(move || {
        // 1. Windows reply carrying secret token in title
        let j1 = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected windows job");
        b_h.done(
            j1.id,
            Ok(json!({
                "bundle_id": "com.apple.TextEdit",
                "windows": [{"index": 0, "title": format!("Secret Bearer {tok_h}")}]
            })),
        )
        .unwrap();
        // 2. Snapshot reply carrying secret token in `identifier`
        let j2 = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected snapshot job");
        b_h.done(
            j2.id,
            Ok(json!({
                "snapshot_id": "snap-id-red",
                "window_title": "Clean",
                "elements": [{"index": 0, "role": "AXButton", "title": "OK", "identifier": format!("api_key={tok_h}")}]
            })),
        )
        .unwrap();
        // 3. Precheck handoff carrying secret token in window_title
        let j3 = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected precheck job");
        b_h.done(
            j3.id,
            Ok(json!({
                "handoff": true,
                "reason": "ref_stale",
                "actual_window_title": format!("Draft {tok_h}")
            })),
        )
        .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    let win_reply = hands::handle_request(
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
    .unwrap();
    assert!(
        !serde_json::to_string(&win_reply)
            .unwrap()
            .contains(&leak_prefix)
    );

    let snap_reply = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Clean".into(),
                tree: false,
            },
        },
        &outbox,
    )
    .unwrap();
    assert!(
        !serde_json::to_string(&snap_reply)
            .unwrap()
            .contains(&leak_prefix)
    );

    let handoff_reply = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-id-red".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &outbox,
    )
    .unwrap();
    assert!(
        !serde_json::to_string(&handoff_reply)
            .unwrap()
            .contains(&leak_prefix)
    );
    helper.join().unwrap();

    // 4. Plaintext CVV with id="cvc" and empty label must NOT reach OwnerAsk::Step.fields.
    let cvv_json = json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Submit",
        "label": "Submit",
        "fields": [{"label": "", "id": "cvc", "value": "123"}],
        "window_inputs": [{"role": "AXTextField", "label": "", "id": "cvc", "value": "123"}],
        "witness_hash": hex64('f')
    });
    let w_cvv = step::LiveElementWitness::from_helper_json(&cvv_json);
    let card = step::build_step_card(
        "sess-red",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1".into()),
        &HandVerb::Press { index: 0 },
        &w_cvv,
        hex64('1'),
        None,
    );
    let card_str = serde_json::to_string(&card).unwrap();
    assert!(
        !card_str.contains("\"123\""),
        "plaintext CVV leaked onto card: {card_str}"
    );
}

#[test]
fn fix1_row_shift_tail_tamper_uncapped_inputs_and_card_priority() {
    let verb = HandVerb::Press { index: 12 };
    let outward = Some(HandsClass::Commit(CommitKind::Outward, AskReason::Outward));
    let destructive = Some(HandsClass::Commit(
        CommitKind::Destructive,
        AskReason::Destructive,
    ));

    let make_w = |row_text: &str, val_sha: &str, all_inputs_sha: &str, rest_read: &str| {
        let mut checkbox_fields = Vec::new();
        for i in 0..25 {
            checkbox_fields.push(json!({"label": format!("Flag {i}"), "value": "off"}));
        }
        step::LiveElementWitness::from_helper_json(&json!({
            "inspect": true,
            "pid_start_stamp": "1700000000.1",
            "window_title": "Mail",
            "role": "AXButton",
            "title": "Delete",
            "label": "Delete",
            "identifier": "del-btn",
            "is_default_button": false,
            "window_edited": false,
            "in_web_content": false,
            "target_value_luhn": false,
            "container": {
                "role": "AXWindow",
                "read": "complete",
                "buttons": ["Delete"],
                "field_hints": [],
                "texts": [],
                "editable_values": [
                    {"role": "AXTextArea", "label": "Body", "id": "body", "value": "same-200-prefix", "value_sha256": val_sha}
                ]
            },
            "rest": { "read": rest_read, "field_hints": [] },
            "target_ancestors": [{"role": "AXRow", "identifier": "r1", "text": row_text}],
            "fields": checkbox_fields,
            "window_inputs": [
                {"role": "AXTextField", "label": "To", "id": "to", "value": "alice@example.com", "value_sha256": val_sha}
            ],
            "window_inputs_sha256": all_inputs_sha,
            "window_inputs_complete": rest_read == "complete",
            "selected_rows": ["TaxReturn.pdf"],
            "witness_hash": hex64('a')
        }))
    };

    let w_base = make_w("Draft.txt", &hex64('1'), &hex64('2'), "complete");
    let w_row_shift = make_w("TaxReturn.pdf", &hex64('1'), &hex64('2'), "complete");
    let w_tail_tamper = make_w("Draft.txt", &hex64('9'), &hex64('2'), "complete");
    let w_41st_input = make_w("Draft.txt", &hex64('1'), &hex64('8'), "complete");
    let w_partial_rest = make_w("Draft.txt", &hex64('1'), &hex64('2'), "partial");

    let h_base =
        step::witness_state_hash_for_class("com.apple.mail", "APPLE", &verb, &w_base, destructive);
    let h_shift = step::witness_state_hash_for_class(
        "com.apple.mail",
        "APPLE",
        &verb,
        &w_row_shift,
        destructive,
    );
    let h_tail = step::witness_state_hash_for_class(
        "com.apple.mail",
        "APPLE",
        &verb,
        &w_tail_tamper,
        outward,
    );
    let h_base_out =
        step::witness_state_hash_for_class("com.apple.mail", "APPLE", &verb, &w_base, outward);
    let h_41 = step::witness_state_hash_for_class(
        "com.apple.mail",
        "APPLE",
        &verb,
        &w_41st_input,
        outward,
    );
    let h_part = step::witness_state_hash_for_class(
        "com.apple.mail",
        "APPLE",
        &verb,
        &w_partial_rest,
        outward,
    );

    assert_ne!(
        h_base, h_shift,
        "row shift must change Destructive witness hash"
    );
    assert_ne!(
        h_base_out, h_tail,
        "tail tamper past char 200 (value_sha256) must change hash"
    );
    assert_ne!(
        h_base_out, h_41,
        "41st input change (window_inputs_sha256) must change hash"
    );
    assert_ne!(
        h_base_out, h_part,
        "rest_read completeness must be bound in hash"
    );

    // Card must prioritize Row, Selected, and To ahead of 25 container checkbox fields!
    let card = step::build_step_card(
        "sess-w",
        "com.apple.mail",
        "APPLE",
        Some("snap-1".into()),
        &verb,
        &w_base,
        h_base,
        None,
    );
    let OwnerAsk::Step { fields, .. } = card else {
        panic!("expected Step card");
    };
    assert!(
        fields
            .iter()
            .any(|f| f.label == "Row" && f.value == "Draft.txt"),
        "missing Row: {fields:?}"
    );
    assert!(
        fields
            .iter()
            .any(|f| f.label == "Selected" && f.value == "TaxReturn.pdf"),
        "missing Selected: {fields:?}"
    );
    assert!(
        fields
            .iter()
            .any(|f| f.label == "To" && f.value == "alice@example.com"),
        "missing To: {fields:?}"
    );
}

#[test]
fn fix1_sessionless_owner_mutating_verb_is_refused() {
    let home = TestHome::new("owner-no-mut");
    allow_textedit(&home.0);
    let owner = HandsCaller {
        owner: true,
        owner_window: true,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 0,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    let outbox = CaptureOutbox::default();
    let err = hands::handle_request(
        &home.0,
        &owner,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::PermissionDenied),
        "sessionless owner mutating verb must be refused: {err}"
    );
}

#[test]
fn fix2_witness_binds_uncapped_container_values_selected_rows_and_raw_row_digest() {
    let verb = HandVerb::Press { index: 7 };
    let local_cls = Some(HandsClass::Commit(CommitKind::Local, AskReason::Local));
    let unknown_cls = Some(HandsClass::Commit(
        CommitKind::Unknown,
        AskReason::UnknownControl,
    ));
    let destructive_cls = Some(HandsClass::Commit(
        CommitKind::Destructive,
        AskReason::Destructive,
    ));

    let make_w = |container_vals_sha: &str,
                  vals_complete: bool,
                  row_sha: &str,
                  sel_rows_sha: &str,
                  sel_count: usize| {
        let sel_40: Vec<String> = (1..=40).map(|i| format!("File-{i}.txt")).collect();
        step::LiveElementWitness::from_helper_json(&json!({
            "inspect": true,
            "pid_start_stamp": "1700000000.9",
            "window_title": "Workspace",
            "role": "AXButton",
            "title": "Save",
            "label": "Save",
            "identifier": "save-btn",
            "is_default_button": false,
            "window_edited": false,
            "in_web_content": false,
            "target_value_luhn": false,
            "container": {
                "role": "AXToolbar",
                "read": "complete",
                "buttons": ["Save"],
                "field_hints": [],
                "texts": [],
                "editable_values": [],
                "values_sha256": container_vals_sha,
                "values_count": 70,
                "values_complete": vals_complete
            },
            "rest": { "read": "complete", "field_hints": [] },
            "target_ancestors": [
                {
                    "role": "AXRow",
                    "identifier": "msg-row",
                    "text": "Card [card number]",
                    "text_sha256": row_sha
                }
            ],
            "window_inputs": [],
            "window_inputs_sha256": hex64('3'),
            "window_inputs_complete": vals_complete,
            "selected_rows": sel_40,
            "selected_rows_count": sel_count,
            "selected_rows_sha256": sel_rows_sha,
            "witness_hash": hex64('a')
        }))
    };

    let w_base = make_w(&hex64('1'), true, &hex64('2'), &hex64('4'), 45);
    let w_field65 = make_w(&hex64('9'), true, &hex64('2'), &hex64('4'), 45);
    let w_row_raw = make_w(&hex64('1'), true, &hex64('8'), &hex64('4'), 45);
    let w_sel41 = make_w(&hex64('1'), true, &hex64('2'), &hex64('7'), 45);
    let w_trunc = make_w(&hex64('1'), false, &hex64('2'), &hex64('4'), 45);

    // 1. Container field #65 (values_sha256) and raw row digest (text_sha256) are bound even for Local & Unknown!
    for cls in [local_cls, unknown_cls] {
        let h_base = step::witness_state_hash_for_class(
            "com.example.app",
            "3HTF267XHK",
            &verb,
            &w_base,
            cls,
        );
        let h_f65 = step::witness_state_hash_for_class(
            "com.example.app",
            "3HTF267XHK",
            &verb,
            &w_field65,
            cls,
        );
        let h_row = step::witness_state_hash_for_class(
            "com.example.app",
            "3HTF267XHK",
            &verb,
            &w_row_raw,
            cls,
        );
        assert_ne!(
            h_base, h_f65,
            "container values_sha256 (field #65) must change hash for {cls:?}"
        );
        assert_ne!(
            h_base, h_row,
            "raw row text_sha256 must change hash even when display preview matches for {cls:?}"
        );
    }

    // 2. Selected row #41 (selected_rows_sha256) changes Destructive hash.
    let h_dest_base = step::witness_state_hash_for_class(
        "com.example.app",
        "3HTF267XHK",
        &verb,
        &w_base,
        destructive_cls,
    );
    let h_dest_41 = step::witness_state_hash_for_class(
        "com.example.app",
        "3HTF267XHK",
        &verb,
        &w_sel41,
        destructive_cls,
    );
    assert_ne!(
        h_dest_base, h_dest_41,
        "selected row #41 change (selected_rows_sha256) must change Destructive hash"
    );

    // 3. Step card counts every selected row that it does not name (45 selected, 40 sent, 15 named).
    let card = step::build_step_card(
        "sess-sel",
        "com.example.app",
        "3HTF267XHK",
        Some("snap-1".into()),
        &verb,
        &w_base,
        h_dest_base,
        None,
    );
    let OwnerAsk::Step { fields, .. } = card else {
        panic!("expected Step card");
    };
    let sel_field = fields
        .iter()
        .find(|f| f.label == "Selected")
        .expect("missing Selected field");
    assert!(
        sel_field.value.ends_with(", File-15.txt (+30 more)"),
        "Selected field must count the 30 rows that it does not name, got: {}",
        sel_field.value
    );

    // 4. values_complete=false degrades container_read to Partial.
    assert_eq!(w_trunc.container_read, ScopeRead::Partial);

    // 5. UTF-8 multi-byte unread title must not panic.
    assert_eq!(
        step::strip_unread_count("받은편지함 — 2 unread"),
        "받은편지함"
    );
    assert_eq!(step::strip_unread_count("메일2 unread"), "메일");
}

#[test]
fn fix2_execution_and_scroll_replies_redact_secrets_in_window_title() {
    let home = TestHome::new("exec-scroll-redact");
    allow_textedit(&home.0);
    let caller = agent_caller("sess-esr");
    let outbox = CaptureOutbox::default();
    lease::for_home(&home.0).set_kill_switch_ready(true);
    lease::for_home(&home.0)
        .grant(
            "sess-esr",
            "com.apple.TextEdit",
            "APPLE",
            nunchiro_core::queue::now_ms(),
        )
        .unwrap();
    steer::note_snapshot(
        &home.0,
        "sess-esr",
        "snap-1",
        &steer::stamp(&home.0, "sess-esr"),
    );

    let tok = format!("sk-proj-{}", "e5f6".repeat(8));
    let leak_prefix = format!("sk-proj-{}", "e5f6".repeat(4));
    let b = broker::for_home(&home.0);
    let b_h = b.clone();
    let tok_h = tok.clone();
    let helper = std::thread::spawn(move || {
        // 1. Precheck for Safe Press ("Show more")
        let j1 = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected precheck job");
        b_h.done(
            j1.id,
            Ok(json!({
                "inspect": true,
                "bundle_id": "com.apple.TextEdit",
                "team_id": "APPLE",
                "window_title": "Clean",
                "role": "AXButton",
                "title": "Show more",
                "label": "Show more",
                "is_default_button": false,
                "window_edited": false,
                "in_web_content": false,
                "target_value_luhn": false,
                "container": {
                    "role": "AXWindow",
                    "read": "complete",
                    "buttons": ["Show more"],
                    "field_hints": [],
                    "texts": []
                },
                "rest": { "read": "complete", "field_hints": [] },
                "witness_hash": hex64('a')
            })),
        )
        .unwrap();
        // 2. Execution reply for Press carrying a secret in window_title
        let j2 = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected press execute job");
        b_h.done(
            j2.id,
            Ok(json!({
                "ok": true,
                "index": 0,
                "action": "AXPress",
                "bundle_id": "com.apple.TextEdit",
                "window_title": format!("Notes Bearer {tok_h}")
            })),
        )
        .unwrap();
        // 3. Scroll reply carrying a secret in window_title
        let j3 = b_h
            .next_with_protocol(
                Some("0.3.0".into()),
                vec![],
                Some(nunchiro_core::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected scroll job");
        b_h.done(
            j3.id,
            Ok(json!({
                "ok": true,
                "down": true,
                "bundle_id": "com.apple.TextEdit",
                "window_title": format!("Notes api_key={tok_h}")
            })),
        )
        .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    let press_reply = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &outbox,
    )
    .unwrap();
    let press_json = serde_json::to_string(&press_reply).unwrap();
    assert!(
        !press_json.contains(&leak_prefix),
        "Press execution reply leaked secret token: {press_json}"
    );

    let scroll_reply = hands::handle_request(
        &home.0,
        &caller,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Scroll { down: true },
        },
        &outbox,
    )
    .unwrap();
    let scroll_json = serde_json::to_string(&scroll_reply).unwrap();
    assert!(
        !scroll_json.contains(&leak_prefix),
        "Scroll reply leaked secret token: {scroll_json}"
    );
    helper.join().unwrap();
}

/// The `Selected` line of a Step card for `rows` sent out of `total` selected.
fn selected_line(rows: &[String], total: usize) -> String {
    let witness = step::LiveElementWitness::from_helper_json(&json!({
        "inspect": true,
        "role": "AXButton",
        "title": "Delete",
        "label": "Delete",
        "selected_rows": rows,
        "selected_rows_count": total,
        "witness_hash": hex64('a')
    }));
    let card = step::build_step_card(
        "sess-count",
        "com.example.app",
        "3HTF267XHK",
        Some("snap-1".into()),
        &HandVerb::Press { index: 1 },
        &witness,
        hex64('b'),
        None,
    );
    let OwnerAsk::Step { fields, .. } = card else {
        panic!("expected Step card");
    };
    fields
        .into_iter()
        .find(|f| f.label == "Selected")
        .expect("missing Selected field")
        .value
}

#[test]
fn selected_line_counts_every_row_that_it_does_not_name() {
    let names = |count: usize, tail: &str| -> Vec<String> {
        (1..=count).map(|i| format!("Row-{i:02}-{tail}")).collect()
    };
    // (rows sent, rows selected): 45 selected with the helper's cap of 40, and 30 long names.
    for (rows, total) in [
        (names(40, "invoice-2026"), 45),
        (names(30, &"long-name-".repeat(5)), 30),
        (names(12, "invoice-2026"), 12),
    ] {
        let line = selected_line(&rows, total);
        assert!(line.chars().count() <= 200, "over budget: {line}");
        let (shown, more) = line.rsplit_once(" (+").expect("missing `(+N more)`");
        let more: usize = more.strip_suffix(" more)").unwrap().parse().unwrap();
        let shown: Vec<&str> = shown.split(", ").collect();
        assert_eq!(
            shown,
            rows[..shown.len()],
            "only whole names may be shown: {line}"
        );
        assert_eq!(
            more,
            total - shown.len(),
            "wrong count of hidden rows: {line}"
        );
    }

    // Every name fits: no suffix.
    assert_eq!(
        selected_line(&names(3, "a"), 3),
        "Row-01-a, Row-02-a, Row-03-a"
    );
    // One name longer than the line is cut, and the other rows are still counted.
    let long = vec!["x".repeat(195), "second".to_string()];
    let line = selected_line(&long, 30);
    assert_eq!(line, format!("{} (+29 more)", "x".repeat(189)));
    // Names that the helper could not send are counted too.
    assert_eq!(selected_line(&[], 7), "7 selected");
}

#[test]
fn delete_in_a_deep_web_row_with_a_price_is_destructive_not_pay() {
    // The facts that the helper self-test proves for a web row 12 wrappers deep.
    let classify = |read: &str| {
        let w = step::LiveElementWitness::from_helper_json(&json!({
            "inspect": true,
            "role": "AXButton",
            "title": "Delete",
            "label": "Delete",
            "is_default_button": false,
            "window_edited": false,
            "in_web_content": true,
            "target_value_luhn": false,
            "container": {
                "role": "AXWebArea",
                "read": read,
                "buttons": ["Delete"],
                "field_hints": [],
                "texts": ["$50"]
            },
            "rest": { "read": "complete", "field_hints": [] },
            "target_ancestors": [
                { "role": "AXRow", "identifier": "", "text": "$50", "text_sha256": hex64('c') }
            ],
            "witness_hash": hex64('a')
        }));
        classify_hands_action(&HandsControlFacts {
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
                in_web_content: true,
                ..HandsScope::complete()
            },
            ..Default::default()
        })
    };
    assert_eq!(
        classify("complete"),
        HandsClass::Commit(CommitKind::Destructive, AskReason::Destructive)
    );
    // A partial read of the same page is Pay, so the helper must not report partial for depth alone.
    assert_eq!(classify("partial"), HandsClass::Pay);
}
