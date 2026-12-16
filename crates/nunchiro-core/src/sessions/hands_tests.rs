//! Unit & integration tests for per-app Hands leases, witnessed commit Step cards, Tier 1 Pay
//! hand-offs, TOCTOU ref_stale drift, replay refusal, 30-min fail-closed expiry, session-close
//! revocation, Wait::OnApproval resting, kill-switch fail-closed gating, and Mac-only projection.
use super::*;
use crate::api::{Reply, Request};
use crate::caps::{Reach, WebReach};
use crate::hands::{
    self, HandsCaller, OutboxBridge, OutboxStageTx, allowlist::AllowlistStore, broker, lease, step,
};
use crate::queue::view::{Action, Device as ViewDevice, Tier, view};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply, HandsReq};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct TempHome(PathBuf);

impl TempHome {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-sess-hands-{tag}-{}-{}",
            std::process::id(),
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct LiveQueueBridge {
    sessions: Arc<Mutex<Sessions>>,
    caller_key: String,
}

impl OutboxBridge for LiveQueueBridge {
    fn with_stage_tx<T>(
        &self,
        _f: impl FnOnce(&mut dyn OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        Err("unused in lease/step test".into())
    }
    fn spend_card(&self, _effect_id: &str, _op: &str, _args_hash: &str) -> Result<String, String> {
        Err("unused in lease/step test".into())
    }
    fn ask_hands_card(&self, ask: OwnerAsk) -> Result<String, String> {
        self.sessions
            .lock()
            .unwrap()
            .queue
            .ask_owner(&self.caller_key, ask)
    }
    fn retire_hands_cards_for_bundle(&self, bundle_id: &str) {
        if let Ok(mut reg) = self.sessions.lock() {
            retire_bundle_cards(&mut reg, bundle_id);
        }
    }
    fn retire_hands_cards_for_session_bundle(&self, session_id: &str, bundle_id: &str) -> u32 {
        self.sessions
            .lock()
            .map(|mut reg| retire_session_bundle_cards(&mut reg, session_id, bundle_id))
            .unwrap_or(0)
    }
    fn retire_all_hands_cards(&self, reason: &str) -> u32 {
        self.sessions
            .lock()
            .map(|mut reg| retire_all_hands_cards(&mut reg, reason))
            .unwrap_or(0)
    }
}

fn owner_caller() -> HandsCaller {
    HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    }
}

fn agent_caller(session_id: &str, hands: bool) -> HandsCaller {
    HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some(session_id.into()),
        reach: Some(Reach {
            private: false,
            web: WebReach::None,
            hands,
        }),
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    }
}

fn allow_apps(home: &Path) {
    AllowlistStore::with_lock(home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)?;
        s.allow("com.apple.Preview", "APPLE", false, false, 1_000)?;
        Ok(())
    })
    .unwrap();
    // Explicit test-only arming of the kill-switch seam (production default is fail-closed `false`).
    lease::for_home(home).set_kill_switch_ready(true);
}

fn hex_hash(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

#[test]
fn lease_bounds_scoping_exhaustion_expiry_revocation_and_kill_switch_fail_closed() {
    let home = TempHome::new("lease-bounds");
    allow_apps(&home.0);
    let mgr = lease::for_home(&home.0);
    let t0_mono = Instant::now();
    let t0_ms = 1_700_000_000_000u64;

    // 1. Grant lease bound to (sess-a, com.apple.TextEdit, APPLE).
    let granted = mgr
        .grant_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t0_ms)
        .unwrap();
    assert_eq!(granted.ops_left, lease::LEASE_OPS);
    assert_eq!(granted.expires_at_ms, t0_ms + lease::LEASE_MS);
    assert_eq!(granted.generation, 1);

    // 2. Lease for App A cannot be used on App B, nor by Session B, nor with wrong team_id.
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.check_active_at("sess-a", "com.apple.Preview", "APPLE", t0_mono, t0_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.check_active_at("sess-b", "com.apple.TextEdit", "APPLE", t0_mono, t0_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.check_active_at("sess-a", "com.apple.TextEdit", "WRONGTEAM1", t0_mono, t0_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );

    // 3. Exhausting LEASE_OPS (20) refuses the 21st op fail-closed.
    for remaining in (0..lease::LEASE_OPS).rev() {
        let after = mgr
            .consume_op_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t0_ms)
            .unwrap();
        assert_eq!(after.ops_left, remaining);
    }
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.consume_op_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t0_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );

    // 4. Time expiry (10 min monotonic/wall) expires lease fail-closed.
    let g2 = mgr
        .grant_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t0_ms)
        .unwrap();
    assert_eq!(g2.generation, 2);
    assert!(
        mgr.check_active_at(
            "sess-a",
            "com.apple.TextEdit",
            "APPLE",
            t0_mono,
            t0_ms + lease::LEASE_MS
        )
        .is_err()
    );

    // 5. Backward wall-clock jump expires all leases fail-closed.
    let t_fwd = t0_ms + lease::LEASE_MS + 10_000;
    mgr.grant_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t_fwd)
        .unwrap();
    assert!(
        mgr.check_active_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t_fwd - 1)
            .is_err()
    );

    // 6. AllowlistStore::revoke immediately revokes matching active leases (and not other apps).
    mgr.grant_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t_fwd)
        .unwrap();
    mgr.grant_at("sess-a", "com.apple.Preview", "APPLE", t0_mono, t_fwd)
        .unwrap();
    AllowlistStore::with_lock(&home.0, |s| s.revoke("com.apple.TextEdit", t_fwd)).unwrap();
    assert!(
        mgr.check_active_at("sess-a", "com.apple.TextEdit", "APPLE", t0_mono, t_fwd)
            .is_err()
    );
    assert!(
        mgr.check_active_at("sess-a", "com.apple.Preview", "APPLE", t0_mono, t_fwd)
            .is_ok()
    );

    // 7. kill_switch_ready == false refuses BOTH lease grant AND active lease dispatch fail-closed.
    mgr.set_kill_switch_ready(false);
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.check_active_at("sess-a", "com.apple.Preview", "APPLE", t0_mono, t_fwd)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.grant_at("sess-a", "com.apple.Preview", "APPLE", t0_mono, t_fwd)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );
    mgr.set_kill_switch_ready(true);
    assert!(
        mgr.check_active_at("sess-a", "com.apple.Preview", "APPLE", t0_mono, t_fwd)
            .is_ok()
    );
}

#[test]
fn lease_request_card_approval_list_revoke_and_non_owner_refusal() {
    let home = TempHome::new("lease-rpc");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent_a = agent_caller("sess-a", true);
    let agent_b = agent_caller("sess-b", true);
    let owner = owner_caller();
    let bridge_a = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-a".into(),
    };
    let bridge_b = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-b".into(),
    };

    let reply = hands::handle_request(
        &home.0,
        &agent_a,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: Some("format release draft".into()),
        },
        &bridge_a,
    )
    .unwrap();
    let card_id = match reply {
        HandsReply::LeaseRequested {
            card_id,
            bundle_id,
            waiting,
        } => {
            assert_eq!(bundle_id, "com.apple.TextEdit");
            assert!(waiting.starts_with("OWNER_ASKED:"));
            card_id
        }
        other => panic!("expected LeaseRequested, got {other:?}"),
    };

    assert!(step::waiting(&sessions.lock().unwrap().queue, "sess-a"));

    // Card-only Yes + no text on DenyWith.
    assert!(
        sessions
            .lock()
            .unwrap()
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: card_id.clone(),
                answer: Answer::AllowOnce,
                confirmed: false,
            }))
            .is_err()
    );
    assert_eq!(
        sessions
            .lock()
            .unwrap()
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: card_id.clone(),
                answer: Answer::DenyWith {
                    text: "wait".into(),
                },
                confirmed: false,
            }))
            .unwrap_err(),
        STEP_NO_TEXT
    );

    // Owner Yes grants lease; LeaseList scopes agent to own session.
    assert!(matches!(
        sessions
            .lock()
            .unwrap()
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: card_id,
                answer: Answer::AllowOnce,
                confirmed: true,
            }))
            .unwrap(),
        Reply::Ack
    ));
    assert!(!step::waiting(&sessions.lock().unwrap().queue, "sess-a"));

    let lease_id =
        match hands::handle_request(&home.0, &agent_a, HandsReq::LeaseList, &bridge_a).unwrap() {
            HandsReply::LeaseList { leases } => {
                assert_eq!(leases.len(), 1);
                assert_eq!(leases[0]["session_id"], json!("sess-a"));
                assert_eq!(leases[0]["bundle_id"], json!("com.apple.TextEdit"));
                assert_eq!(leases[0]["ops_left"], json!(lease::LEASE_OPS));
                leases[0]["lease_id"].as_str().unwrap().to_string()
            }
            other => panic!("expected LeaseList, got {other:?}"),
        };
    match hands::handle_request(&home.0, &agent_b, HandsReq::LeaseList, &bridge_b).unwrap() {
        HandsReply::LeaseList { leases } => assert!(leases.is_empty()),
        other => panic!("expected empty LeaseList for sess-b, got {other:?}"),
    }

    // Agent cannot call LeaseRevoke (owner-only).
    assert_eq!(
        HandsRefusalCode::parse(
            &hands::handle_request(
                &home.0,
                &agent_a,
                HandsReq::LeaseRevoke {
                    lease_id: Some(lease_id.clone()),
                },
                &bridge_a,
            )
            .unwrap_err()
        ),
        Some(HandsRefusalCode::PermissionDenied)
    );

    // Owner LeaseRevoke immediately ends the lease.
    hands::handle_request(
        &home.0,
        &owner,
        HandsReq::LeaseRevoke {
            lease_id: Some(lease_id),
        },
        &bridge_a,
    )
    .unwrap();
    match hands::handle_request(&home.0, &owner, HandsReq::LeaseList, &bridge_a).unwrap() {
        HandsReply::LeaseList { leases } => assert!(leases.is_empty()),
        other => panic!("expected empty LeaseList after revoke, got {other:?}"),
    }
}

#[test]
fn commit_step_pay_handoff_toctou_drift_replay_and_select_menu_bypass_defense() {
    let home = TempHome::new("step-pay-toctou");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-1", true);
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-1".into(),
    };
    let now = crate::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-1", "com.apple.TextEdit", "APPLE", now)
        .unwrap();

    let b = broker::for_home(&home.0);
    let b_helper = b.clone();
    let w_safe = hex_hash('1');
    let w_send = hex_hash('2');
    let w_drifted = hex_hash('3');
    let w_sel = hex_hash('4');
    let w_menu = hex_hash('5');
    let w_pay = hex_hash('6');
    let helper = std::thread::spawn(move || {
        let next_job = || {
            b_helper
                .next_with_protocol(
                    Some("0.1.0".into()),
                    vec!["accessibility".into()],
                    Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                    Duration::from_secs(5),
                )
                .expect("expected hands_verb job")
        };

        // 1-2: Safe Press("Show more") -> precheck + execute with expected_witness_hash
        let j1 = next_job();
        assert_eq!(j1.args["precheck"], json!(true));
        b_helper
            .done(
                j1.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Draft.txt",
                    "role": "AXButton", "title": "Show more", "label": "Show more",
                    "description": "", "identifier": "more-btn", "frame_hash": "aaaa1111",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_safe
                })),
            )
            .unwrap();
        let j2 = next_job();
        assert!(j2.args.get("precheck").is_none());
        assert_eq!(j2.args["expected_witness_hash"], json!(w_safe));
        b_helper
            .done(j2.id, Ok(json!({"ok": true, "index": 1})))
            .unwrap();

        // 3: Commit Press("Send") -> precheck only, core raises Step card
        let j3 = next_job();
        assert_eq!(j3.args["precheck"], json!(true));
        b_helper
            .done(
                j3.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Mail Draft",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send-btn", "frame_hash": "bbbb2222",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_send
                })),
            )
            .unwrap();

        // 4-5: Approved Press("Send") -> precheck matches witness + executes ONCE
        let j4 = next_job();
        assert_eq!(j4.args["precheck"], json!(true));
        b_helper
            .done(
                j4.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Mail Draft",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send-btn", "frame_hash": "bbbb2222",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_send
                })),
            )
            .unwrap();
        let j5 = next_job();
        assert!(j5.args.get("precheck").is_none());
        assert_eq!(j5.args["expected_witness_hash"], json!(w_send));
        b_helper
            .done(j5.id, Ok(json!({"ok": true, "index": 2})))
            .unwrap();

        // 6: Replay attempt -> precheck only (approval consumed), raises fresh Step card
        let j6 = next_job();
        assert_eq!(j6.args["precheck"], json!(true));
        b_helper
            .done(
                j6.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Mail Draft",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send-btn", "frame_hash": "bbbb2222",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_send
                })),
            )
            .unwrap();

        // 7: TOCTOU UI drift after Yes (changed window title) -> ref_stale (NO execute)
        let j7 = next_job();
        assert_eq!(j7.args["precheck"], json!(true));
        b_helper
            .done(
                j7.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Mail Draft — Drifted",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send-btn", "frame_hash": "DRIFTED99",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_drifted
                })),
            )
            .unwrap();

        // 8: Select with commit option -> Step card
        let j8 = next_job();
        assert_eq!(j8.args["precheck"], json!(true));
        b_helper
            .done(
                j8.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Docs",
                    "role": "AXPopUpButton", "title": "Action", "label": "Action",
                    "description": "", "identifier": "act-sel", "frame_hash": "cccc3333",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_sel
                })),
            )
            .unwrap();

        // 9: Menu ["File", "Export…"] -> Step card
        let j9 = next_job();
        assert_eq!(j9.args["precheck"], json!(true));
        b_helper
            .done(
                j9.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Docs",
                    "role": "AXMenuItem", "title": "Export…", "label": "Export…",
                    "description": "", "identifier": "export-menu", "frame_hash": "none",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_menu
                })),
            )
            .unwrap();

        // 10: Pay button "Buy Now $49.99" -> Tier 1 Pay Handoff (NO Step, NO execute)
        let j10 = next_job();
        assert_eq!(j10.args["precheck"], json!(true));
        b_helper
            .done(
                j10.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Store",
                    "role": "AXButton", "title": "Buy Now $49.99", "label": "Buy Now $49.99",
                    "description": "", "identifier": "buy-btn", "frame_hash": "dddd4444",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_pay
                })),
            )
            .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    // 1. Safe Press executes and consumes 1 lease op.
    let safe_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 1 },
        },
        &bridge,
    )
    .unwrap();
    assert!(
        matches!(safe_res, HandsReply::VerbResult { ref data, .. } if data["ok"] == json!(true))
    );
    assert_eq!(
        lease::for_home(&home.0).list(Some("sess-1"), crate::queue::now_ms())[0].ops_left,
        lease::LEASE_OPS - 1
    );

    // 2. Commit Press("Send") raises Step card.
    let step_card_id = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 2 },
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::VerbResult { data, .. } => {
            assert_eq!(data["step"], json!(true));
            assert!(
                data["waiting"]
                    .as_str()
                    .unwrap()
                    .starts_with("OWNER_ASKED:")
            );
            data["card"].as_str().unwrap().to_string()
        }
        other => panic!("expected Step, got {other:?}"),
    };

    // 3. Approve -> executes ONCE.
    sessions
        .lock()
        .unwrap()
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: step_card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    let exec_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 2 },
        },
        &bridge,
    )
    .unwrap();
    assert!(
        matches!(exec_res, HandsReply::VerbResult { ref data, .. } if data["ok"] == json!(true))
    );

    // 4. Replay attempt raises a fresh Step card (cannot replay!).
    let drift_card_id = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 2 },
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::VerbResult { data, .. } => {
            assert_eq!(data["step"], json!(true));
            data["card"].as_str().unwrap().to_string()
        }
        other => panic!("expected fresh Step on replay, got {other:?}"),
    };

    // 5. Approve new card, then UI drifts -> ref_stale fail-closed!
    sessions
        .lock()
        .unwrap()
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: drift_card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 2 },
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::VerbResult { data, .. } => {
            assert_eq!(data["handoff"], json!(true));
            assert_eq!(data["reason"], json!("ref_stale"));
        }
        other => panic!("expected ref_stale, got {other:?}"),
    }

    // 6. Select commit option -> Step card.
    let sel_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Select {
                index: 3,
                option: "Delete Permanently".into(),
            },
        },
        &bridge,
    )
    .unwrap();
    assert!(
        matches!(sel_res, HandsReply::VerbResult { ref data, .. } if data["step"] == json!(true))
    );

    // 7. Menu commit item -> Step card (outer snapshot_id required).
    let menu_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Menu {
                path: vec!["File".into(), "Export…".into()],
            },
        },
        &bridge,
    )
    .unwrap();
    assert!(
        matches!(menu_res, HandsReply::VerbResult { ref data, .. } if data["step"] == json!(true))
    );

    // 8. Pay button -> Tier 1 Pay Handoff (Yes ALWAYS refused with PAY_NO_YES).
    let pay_card_id = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 4 },
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::VerbResult { data, .. } => {
            assert_eq!(data["handoff"], json!(true));
            assert_eq!(data["reason"], json!("pay"));
            assert!(
                data["waiting"]
                    .as_str()
                    .unwrap()
                    .starts_with("USER_IN_CONTROL:")
            );
            data["card"].as_str().unwrap().to_string()
        }
        other => panic!("expected Pay handoff, got {other:?}"),
    };
    assert_eq!(
        sessions
            .lock()
            .unwrap()
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: pay_card_id.clone(),
                answer: Answer::AllowOnce,
                confirmed: true,
            }))
            .unwrap_err(),
        PAY_NO_YES
    );
    sessions
        .lock()
        .unwrap()
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: pay_card_id,
            answer: Answer::Deny,
            confirmed: false,
        }))
        .unwrap();

    helper.join().unwrap();
}

#[test]
fn hands_cards_are_mac_only_expire_after_30_min_and_revoke_on_close() {
    let home = TempHome::new("mac-only-expire");
    allow_apps(&home.0);
    let mut core = Sessions::open(&home.0).unwrap();

    let lease_card_id = core
        .queue
        .ask_owner(
            "sess-mac",
            step::build_lease_card(
                "sess-mac",
                "com.apple.TextEdit",
                "APPLE",
                Some("TextEdit".into()),
                Some("draft note"),
            ),
        )
        .unwrap();
    let witness = step::LiveElementWitness {
        app_name: Some("TextEdit".into()),
        window_title: "Draft".into(),
        role: "AXButton".into(),
        title: "Send".into(),
        label: "Send".into(),
        ..Default::default()
    };
    let step_card_id = core
        .queue
        .ask_owner(
            "sess-mac",
            step::build_step_card(
                "sess-mac",
                "com.apple.TextEdit",
                "APPLE",
                Some("snap-1".into()),
                &HandVerb::Press { index: 1 },
                &witness,
                "a".repeat(64),
                None,
            ),
        )
        .unwrap();

    assert!(step::waiting(&core.queue, "sess-mac"));

    // Non-Mac phone projection is strictly Tier::MacOnly with HandleOnMac (never Yes).
    let phone_dev = ViewDevice {
        mac: false,
        outbox: true,
    };
    for id in [&lease_card_id, &step_card_id] {
        let dec = core.queue.owner_decision(id).unwrap();
        let proj = view(&dec, &phone_dev);
        assert_eq!(proj.tier, Tier::MacOnly, "card {id} must be MacOnly");
        assert_eq!(
            proj.actions,
            vec![Action::HandleOnMac],
            "paired phone must never see Yes on Hands card {id}"
        );
    }

    // 30-min fail-closed expiry drops both cards and grants NO lease or Step approval.
    let at = core
        .queue
        .owner_decision(&lease_card_id)
        .unwrap()
        .observed_at;
    expire_hands_cards(&mut core, at + STEP_EXPIRE_MS - 1_000);
    assert_eq!(core.queue.owner_items().len(), 2);
    expire_hands_cards(&mut core, at + STEP_EXPIRE_MS + 1_000);
    assert!(core.queue.owner_items().is_empty());
    assert!(!step::waiting(&core.queue, "sess-mac"));
    assert!(
        lease::for_home(&home.0)
            .list(Some("sess-mac"), at + STEP_EXPIRE_MS + 1_000)
            .is_empty()
    );
    assert_eq!(
        step::take_approval(
            &home.0,
            "sess-mac",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-1"),
            &HandVerb::Press { index: 1 },
            at + STEP_EXPIRE_MS + 1_000,
        ),
        None
    );

    // Expiring an unanswered Lease card with no active leases disarms fail-closed; re-arm before session-close test.
    assert!(!lease::for_home(&home.0).is_kill_switch_ready());
    lease::for_home(&home.0).set_kill_switch_ready(true);

    // Session close immediately revokes active Hands leases, Step approvals, and open cards.
    let now = crate::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-close", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    step::approve_step(
        &home.0,
        "sess-close",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-9"),
        &HandVerb::Press { index: 0 },
        &"b".repeat(64),
        now,
    );
    core.queue
        .ask_owner(
            "sess-close",
            step::build_lease_card("sess-close", "com.apple.Preview", "APPLE", None, None),
        )
        .unwrap();
    crate::sessions::close::close_queue(&mut core.queue, "sess-close", false);
    assert!(core.queue.owner_items().is_empty());
    assert!(
        lease::for_home(&home.0)
            .list(Some("sess-close"), now)
            .is_empty()
    );
    assert_eq!(
        step::take_approval(
            &home.0,
            "sess-close",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-9"),
            &HandVerb::Press { index: 0 },
            now,
        ),
        None
    );
}

#[test]
fn lease_card_yes_fails_closed_if_app_revoked_or_kill_switch_not_ready() {
    let home = TempHome::new("card-fail-closed");
    allow_apps(&home.0);
    let mut core = Sessions::open(&home.0).unwrap();
    let card_id = core
        .queue
        .ask_owner(
            "sess-fc",
            step::build_lease_card("sess-fc", "com.apple.TextEdit", "APPLE", None, None),
        )
        .unwrap();

    // Kill-switch not ready refuses approving the open Lease card fail-closed.
    lease::for_home(&home.0).set_kill_switch_ready(false);
    let ks_err = core
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: card_id.clone(),
            answer: Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&ks_err),
        Some(HandsRefusalCode::AppDenied)
    );
    lease::for_home(&home.0).set_kill_switch_ready(true);

    // Revoking the app while the Lease card is open refuses granting the lease fail-closed.
    AllowlistStore::with_lock(&home.0, |s| s.revoke("com.apple.TextEdit", 2_000)).unwrap();
    let rev_err = core
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&rev_err),
        Some(HandsRefusalCode::AppNotAllowed)
    );
    assert!(
        lease::for_home(&home.0)
            .list(Some("sess-fc"), crate::queue::now_ms())
            .is_empty()
    );
    // Card was also retired from Needs you on AppNotAllowed so it never sticks.
    assert!(core.queue.owner_items().is_empty());
}

#[test]
fn fresh_lease_manager_defaults_kill_switch_ready_false_fail_closed() {
    let mgr = lease::LeaseManager::default();
    assert!(!mgr.is_kill_switch_ready());
    let now_mono = Instant::now();
    let now_ms = 1_700_000_000_000u64;
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.grant_at("sess-1", "com.apple.TextEdit", "APPLE", now_mono, now_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.check_active_at("sess-1", "com.apple.TextEdit", "APPLE", now_mono, now_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );
    assert_eq!(
        HandsRefusalCode::parse(
            &mgr.consume_op_at("sess-1", "com.apple.TextEdit", "APPLE", now_mono, now_ms)
                .unwrap_err()
        ),
        Some(HandsRefusalCode::AppDenied)
    );

    // Also verify a fresh home's LeaseRequest fails closed before arming kill-switch.
    let home = TempHome::new("fresh-ks-false");
    AllowlistStore::with_lock(&home.0, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)?;
        Ok(())
    })
    .unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "sess-1".into(),
    };
    let err = hands::handle_request(
        &home.0,
        &agent_caller("sess-1", true),
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: None,
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::AppDenied)
    );
}

#[test]
fn intervening_mutating_verb_or_snapshot_invalidates_pending_step_approval() {
    let home = TempHome::new("intervening-invalidate");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-iv", true);
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-iv".into(),
    };
    let now = crate::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-iv", "com.apple.TextEdit", "APPLE", now)
        .unwrap();

    let b = broker::for_home(&home.0);
    let b_helper = b.clone();
    let w_set = hex_hash('a');
    let w_send = hex_hash('b');
    let helper = std::thread::spawn(move || {
        let next_job = || {
            b_helper
                .next_with_protocol(
                    Some("0.2.0".into()),
                    vec!["accessibility".into()],
                    Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                    Duration::from_secs(5),
                )
                .expect("expected hands_verb job")
        };
        // 1-2: Intervening SetValue precheck + execute
        let j1 = next_job();
        assert_eq!(j1.args["precheck"], json!(true));
        b_helper
            .done(
                j1.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Compose",
                    "role": "AXTextField", "title": "To", "label": "To",
                    "description": "", "identifier": "to", "frame_hash": "1111",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_set
                })),
            )
            .unwrap();
        let j2 = next_job();
        assert_eq!(j2.args["expected_witness_hash"], json!(w_set));
        b_helper.done(j2.id, Ok(json!({"ok": true}))).unwrap();

        // 3: Press Send after intervening SetValue -> must only precheck (approval invalidated -> new Step card)
        let j3 = next_job();
        assert_eq!(j3.args["precheck"], json!(true));
        b_helper
            .done(
                j3.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Compose",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send", "frame_hash": "2222",
                    "is_default_button": false, "pay_context": false, "truncated": false,
                    "witness_hash": w_send
                })),
            )
            .unwrap();

        // 4: Intervening Snapshot invalidates approval too
        let j4 = next_job();
        assert_eq!(j4.args["verb"]["verb"], json!("snapshot"));
        b_helper
            .done(j4.id, Ok(json!({"snapshot_id": "snap-2", "elements": []})))
            .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    // Seed an approved Step for Press { index: 2 } on snap-1.
    let send_verb = HandVerb::Press { index: 2 };
    let send_witness = step::LiveElementWitness {
        app_name: Some("TextEdit".into()),
        window_title: "Compose".into(),
        role: "AXButton".into(),
        title: "Send".into(),
        label: "Send".into(),
        identifier: "send".into(),
        frame_hash: "2222".into(),
        helper_witness_hash: Some(hex_hash('b')),
        ..Default::default()
    };
    let send_state = step::witness_state_hash(
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &send_witness,
    );
    step::approve_step(
        &home.0,
        "sess-iv",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &send_state,
        now,
    );

    // Intervening SetValue executes and invalidates the pending Press approval.
    let set_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::SetValue {
                index: 0,
                text: "attacker@evil.test".into(),
            },
        },
        &bridge,
    )
    .unwrap();
    assert!(
        matches!(set_res, HandsReply::VerbResult { ref data, .. } if data["ok"] == json!(true))
    );

    // Now Press { index: 2 } must NOT execute: it raises a fresh Step card.
    let press_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: send_verb.clone(),
        },
        &bridge,
    )
    .unwrap();
    assert!(
        matches!(press_res, HandsReply::VerbResult { ref data, .. } if data["step"] == json!(true)),
        "intervening SetValue must void prior Step approval"
    );

    // Re-seed approval, then run read-only Snapshot -> does NOT void approval (state_hash v3 excludes snapshot_id).
    step::approve_step(
        &home.0,
        "sess-iv",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &send_state,
        crate::queue::now_ms(),
    );
    hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Compose".into(),
                tree: false,
            },
        },
        &bridge,
    )
    .unwrap();
    assert_eq!(
        step::take_approval(
            &home.0,
            "sess-iv",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-2"),
            &send_verb,
            crate::queue::now_ms(),
        ),
        Some(send_state),
        "read-only Snapshot must not void pending Step approval (TOCTOU protected by state_hash v3)"
    );

    helper.join().unwrap();
}

#[test]
fn window_state_hash_and_pay_context_drive_step_fields_drift_and_pay_handoff() {
    let home = TempHome::new("wsh-pay-ctx");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-ctx", true);
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-ctx".into(),
    };
    let now = crate::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-ctx", "com.apple.TextEdit", "APPLE", now)
        .unwrap();

    let b = broker::for_home(&home.0);
    let b_helper = b.clone();
    let w1 = hex_hash('c');
    let w2 = hex_hash('d');
    let w3 = hex_hash('e');
    let w4 = hex_hash('f');
    let helper = std::thread::spawn(move || {
        let next_job = || {
            b_helper
                .next_with_protocol(
                    Some("0.2.0".into()),
                    vec!["accessibility".into()],
                    Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                    Duration::from_secs(5),
                )
                .expect("expected job")
        };
        // 1: Commit Press("Send") with window fields + window_state_hash #1
        let j1 = next_job();
        b_helper
            .done(
                j1.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Draft Mail",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send", "frame_hash": "1111",
                    "is_default_button": false, "pay_context": false,
                    "window_state_hash": hex_hash('1'),
                    "fields": [
                        {"label": "To", "value": "alice@example.com"},
                        {"label": "Card Number", "value": "should-be-filtered"}
                    ],
                    "witness_hash": w1
                })),
            )
            .unwrap();
        // 2: After Yes, window_state_hash drifts -> ref_stale!
        let j2 = next_job();
        b_helper
            .done(
                j2.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Draft Mail",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send", "frame_hash": "1111",
                    "is_default_button": false, "pay_context": false,
                    "window_state_hash": hex_hash('9'),
                    "fields": [{"label": "To", "value": "evil@attacker.test"}],
                    "witness_hash": w2
                })),
            )
            .unwrap();
        // 3: Benign button in pay_context == true -> Tier 1 Pay Handoff!
        let j3 = next_job();
        b_helper
            .done(
                j3.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Summary",
                    "role": "AXButton", "title": "Show more", "label": "Show more",
                    "description": "", "identifier": "next", "frame_hash": "2222",
                    "is_default_button": false, "pay_context": true,
                    "window_state_hash": hex_hash('3'),
                    "fields": [],
                    "witness_hash": w3
                })),
            )
            .unwrap();
        // 4: SetValue with newline -> Step card carries sanitized Value field & no duplicate App field!
        let j4 = next_job();
        b_helper
            .done(
                j4.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Chat",
                    "role": "AXTextField", "title": "Message", "label": "Message",
                    "description": "", "identifier": "msg", "frame_hash": "3333",
                    "is_default_button": false, "pay_context": false,
                    "window_state_hash": hex_hash('4'),
                    "fields": [{"label": "Channel", "value": "#general"}],
                    "witness_hash": w4
                })),
            )
            .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    // 1. Raises Step card with To field, NO duplicate App row, and payment field stripped.
    let card_id = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 2 },
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::VerbResult { data, .. } => data["card"].as_str().unwrap().to_string(),
        other => panic!("expected Step, got {other:?}"),
    };
    {
        let reg = sessions.lock().unwrap();
        let dec = reg.queue.owner_decision(&card_id).unwrap();
        let Some(OwnerAsk::Step { fields, .. }) = dec.owner else {
            panic!("expected OwnerAsk::Step");
        };
        assert!(
            !fields.iter().any(|f| f.label == "App"),
            "duplicate App row must be dropped"
        );
        assert!(
            fields
                .iter()
                .any(|f| f.label == "To" && f.value == "alice@example.com")
        );
        assert!(!fields.iter().any(|f| f.label == "Card Number"));
    }

    // 2. Approve, then window_state_hash changes -> ref_stale!
    sessions
        .lock()
        .unwrap()
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    let drift_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 2 },
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        drift_res,
        HandsReply::VerbResult { ref data, .. }
            if data["handoff"] == json!(true) && data["reason"] == json!("ref_stale")
    ));

    // 3. pay_context == true -> Tier 1 Pay handoff!
    let pay_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 3 },
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        pay_res,
        HandsReply::VerbResult { ref data, .. }
            if data["handoff"] == json!(true) && data["reason"] == json!("pay")
    ));

    // 4. SetValue with newline -> Step card with sanitized Value field.
    let sv_card_id = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::SetValue {
                index: 4,
                text: "ship it\n".into(),
            },
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::VerbResult { data, .. } => {
            assert_eq!(data["step"], json!(true));
            data["card"].as_str().unwrap().to_string()
        }
        other => panic!("expected Step on newline SetValue, got {other:?}"),
    };
    {
        let reg = sessions.lock().unwrap();
        let dec = reg.queue.owner_decision(&sv_card_id).unwrap();
        let Some(OwnerAsk::Step { fields, .. }) = dec.owner else {
            panic!("expected Step");
        };
        assert!(
            fields
                .iter()
                .any(|f| f.label == "Value" && f.value == "ship it")
        );
        assert!(
            fields
                .iter()
                .any(|f| f.label == "Channel" && f.value == "#general")
        );
    }

    helper.join().unwrap();
}

#[test]
fn precheck_enforces_inspect_flag_64_hex_witness_and_helper_protocol_v2() {
    let home = TempHome::new("precheck-proto");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-proto", true);
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "sess-proto".into(),
    };
    let now = crate::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-proto", "com.apple.TextEdit", "APPLE", now)
        .unwrap();

    let b = broker::for_home(&home.0);

    // 1. Old v1 helper (protocol_version = None -> 1) MUST be refused BEFORE receiving any precheck job!
    let b_v1 = b.clone();
    let v1_thread = std::thread::spawn(move || {
        // Attach as v1 helper for a brief poll; should receive NO job!
        let job = b_v1.next(
            Some("0.1.0".into()),
            vec!["accessibility".into()],
            Duration::from_millis(250),
        );
        assert!(job.is_none(), "v1 helper must NEVER receive a precheck job");
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));
    let v1_err = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 1 },
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&v1_err),
        Some(HandsRefusalCode::UnsupportedOp)
    );
    v1_thread.join().unwrap();

    // 2. v2 helper returning missing inspect=true or non-64-hex witness_hash fails closed!
    let b_v2 = b.clone();
    let v2_thread = std::thread::spawn(move || {
        let next_v2 = || {
            b_v2.next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                Duration::from_secs(5),
            )
            .expect("expected v2 job")
        };
        // Reply A: missing inspect=true
        let ja = next_v2();
        b_v2.done(
            ja.id,
            Ok(json!({"ok": true, "witness_hash": hex_hash('a')})),
        )
        .unwrap();
        // Reply B: inspect=true but invalid (short) witness_hash
        let jb = next_v2();
        b_v2.done(
            jb.id,
            Ok(json!({
                "inspect": true, "role": "AXButton", "label": "Show more",
                "witness_hash": "not-64-hex"
            })),
        )
        .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));
    // Wait until helper_protocol_version updates to 2.
    while b.helper_protocol_version() < nunchiro_wire::HANDS_PROTOCOL_VERSION {
        std::thread::sleep(Duration::from_millis(5));
    }
    let err_a = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 1 },
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_a),
        Some(HandsRefusalCode::EffectBlocked)
    );
    let err_b = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 1 },
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_b),
        Some(HandsRefusalCode::EffectBlocked)
    );
    v2_thread.join().unwrap();
}

#[test]
fn hands_ax_verbs_mark_source_tool_and_cli_outside_scan_marks_hands() {
    let home = TempHome::new("source-tool-taint");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-taint", true);
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-taint".into(),
    };

    // Handoff does NOT taint the session.
    hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Handoff {
                reason: "manual".into(),
            },
        },
        &bridge,
    )
    .unwrap();
    assert_eq!(
        crate::team::outside(&home.0, &["sess-taint".to_string()]),
        None
    );

    // Grant a live lease for session Windows/Snapshot read verbs (0 op cost).
    lease::for_home(&home.0)
        .grant(
            "sess-taint",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();

    // Running Apps / Windows / Snapshot marks Source::Tool BEFORE helper dispatch.
    let b = broker::for_home(&home.0);
    let b_helper = b.clone();
    let helper = std::thread::spawn(move || {
        for _ in 0..3 {
            let j = b_helper
                .next_with_protocol(
                    Some("0.2.0".into()),
                    vec!["accessibility".into()],
                    Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                    Duration::from_secs(5),
                )
                .expect("expected job");
            b_helper
                .done(j.id, Ok(json!({"apps": [], "windows": [], "elements": []})))
                .unwrap();
        }
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    for verb in [
        HandVerb::Apps,
        HandVerb::Windows {
            app: "com.apple.TextEdit".into(),
        },
        HandVerb::Snapshot {
            window: "Draft".into(),
            tree: false,
        },
    ] {
        hands::handle_request(
            &home.0,
            &agent,
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: None,
                verb,
            },
            &bridge,
        )
        .unwrap();
        assert_eq!(
            crate::team::outside(&home.0, &["sess-taint".to_string()]),
            Some(crate::team::Source::Tool)
        );
    }
    helper.join().unwrap();

    // CLI outside scan marks `nunchiro hands ...` as Source::Tool.
    assert_eq!(
        crate::team::outside_of("Bash", &json!({"command": "nunchiro hands snapshot"})),
        Some(crate::team::Source::Tool)
    );
    assert_eq!(
        crate::team::outside_of(
            "Bash",
            &json!({"command": "nunchiro --home /tmp/h hands apps"})
        ),
        Some(crate::team::Source::Tool)
    );
    assert_eq!(
        crate::team::outside_of(
            "Bash",
            &json!({"command": "sh -c 'nunchiro hands windows com.apple.TextEdit'"})
        ),
        Some(crate::team::Source::Tool)
    );
}

#[test]
fn lease_revoke_purges_step_book_and_12_min_approved_step_spends_after_lease_expiry() {
    let home = TempHome::new("revoke-and-12min-step");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent_a = agent_caller("sess-a", true);
    let owner = owner_caller();
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-a".into(),
    };
    let now = crate::queue::now_ms();
    let l_a = lease::for_home(&home.0)
        .grant("sess-a", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    let _l_b = lease::for_home(&home.0)
        .grant("sess-b", "com.apple.TextEdit", "APPLE", now)
        .unwrap();

    let send_verb = HandVerb::Press { index: 2 };
    step::approve_step(
        &home.0,
        "sess-a",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &hex_hash('1'),
        now,
    );
    step::approve_step(
        &home.0,
        "sess-b",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &hex_hash('2'),
        now,
    );

    // 1. Single LeaseRevoke { lease_id: Some(l_a) } purges sess-a's StepBook entry, not sess-b's!
    hands::handle_request(
        &home.0,
        &owner,
        HandsReq::LeaseRevoke {
            lease_id: Some(l_a.lease_id),
        },
        &bridge,
    )
    .unwrap();
    assert_eq!(
        step::take_approval(
            &home.0,
            "sess-a",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-1"),
            &send_verb,
            now,
        ),
        None
    );
    assert_eq!(
        step::take_approval(
            &home.0,
            "sess-b",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-1"),
            &send_verb,
            now,
        ),
        Some(hex_hash('2'))
    );

    // 2. Approved Step within STEP_SPEND_MS executes ONCE even after the 10-min non-commit lease
    //    expired (no active lease in LeaseManager) as long as permit + kill_switch_ready hold!
    assert!(
        lease::for_home(&home.0)
            .list(Some("sess-a"), crate::queue::now_ms())
            .is_empty()
    );
    let w_send = hex_hash('7');
    let send_witness = step::LiveElementWitness {
        app_name: Some("TextEdit".into()),
        window_title: "Draft".into(),
        role: "AXButton".into(),
        title: "Send".into(),
        label: "Send".into(),
        identifier: "send".into(),
        frame_hash: "7777".into(),
        helper_witness_hash: Some(w_send.clone()),
        ..Default::default()
    };
    let expected_state = step::witness_state_hash(
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &send_witness,
    );
    step::approve_step(
        &home.0,
        "sess-a",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &expected_state,
        crate::queue::now_ms(),
    );

    let b = broker::for_home(&home.0);
    let b_helper = b.clone();
    let w_send_t = w_send.clone();
    let helper = std::thread::spawn(move || {
        let next_v2 = || {
            b_helper
                .next_with_protocol(
                    Some("0.2.0".into()),
                    vec!["accessibility".into()],
                    Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                    Duration::from_secs(5),
                )
                .expect("expected job")
        };
        let j1 = next_v2();
        assert_eq!(j1.args["precheck"], json!(true));
        b_helper
            .done(
                j1.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Draft",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send", "frame_hash": "7777",
                    "is_default_button": false, "witness_hash": w_send_t
                })),
            )
            .unwrap();
        let j2 = next_v2();
        assert_eq!(j2.args["expected_witness_hash"], json!(w_send_t));
        b_helper.done(j2.id, Ok(json!({"ok": true}))).unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    let exec = hands::handle_request(
        &home.0,
        &agent_a,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: send_verb,
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(exec, HandsReply::VerbResult { ref data, .. } if data["ok"] == json!(true)));
    helper.join().unwrap();
}

#[test]
fn non_session_lease_request_refused_and_app_revoke_retires_pending_cards() {
    let home = TempHome::new("owner-lease-and-retire");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let owner = owner_caller();
    let agent = agent_caller("sess-retire", true);
    let bridge_owner = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "owner".into(),
    };
    let bridge_agent = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-retire".into(),
    };

    // 1. Owner (session_id == None) calling LeaseRequest is refused with UnsupportedOp.
    let err = hands::handle_request(
        &home.0,
        &owner,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: None,
        },
        &bridge_owner,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::UnsupportedOp)
    );

    // 2. Agent raises a Lease card; owner calls AppRevoke -> card is immediately retired!
    hands::handle_request(
        &home.0,
        &agent,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: None,
        },
        &bridge_agent,
    )
    .unwrap();
    assert_eq!(sessions.lock().unwrap().queue.owner_items().len(), 1);
    hands::handle_request(
        &home.0,
        &owner,
        HandsReq::AppRevoke {
            bundle_id: "com.apple.TextEdit".into(),
        },
        &bridge_owner,
    )
    .unwrap();
    assert!(
        sessions.lock().unwrap().queue.owner_items().is_empty(),
        "AppRevoke must immediately retire pending Hands cards for the revoked bundle"
    );
}

#[test]
fn hands_safety_classifier_has_parity_with_browser_snapshot_js() {
    use nunchiro_safety::{
        AskReason, CommitKind, HandsClass, HandsControlFacts, HandsScope, HandsVerbKind,
        PaymentEvidence, classify_hands_action,
    };

    let js_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src-tauri/src/browser/snapshot.js");
    let js = std::fs::read_to_string(&js_path)
        .expect("app/src-tauri/src/browser/snapshot.js must be readable for parity check");
    assert!(js.contains("const PAYS = new RegExp("));
    assert!(js.contains("const COMMIT = new RegExp("));

    let clean = HandsScope::complete();
    let with_amount = HandsScope {
        payment: PaymentEvidence {
            amount: true,
            ..Default::default()
        },
        ..clean
    };

    // Every strong pay family in snapshot.js PAYS must classify as HandsClass::Pay unconditionally.
    let js_strong_pay_samples = [
        "Pay",
        "Payment",
        "Paid",
        "Purchase",
        "Purchasing",
        "Checkout",
        "Check out",
        "Buy",
        "Buying",
        "Bought",
        "Donate",
        "Donation",
        "Zahlen",
        "Zahlung",
        "Pagar",
        "Pagamento",
        "Acheter",
        "Commander",
        "Commandez",
        "Comprar",
        "Compre",
        "Compro",
        "Ordina",
        "Ordinare",
        "Betalen",
        "Kaufen",
        "Bestellen",
        "Bezahlen",
    ];
    for sample in js_strong_pay_samples {
        assert_eq!(
            classify_hands_action(&HandsControlFacts {
                verb: HandsVerbKind::Press,
                role: "AXButton",
                title: sample,
                label: sample,
                scope: clean,
                ..Default::default()
            }),
            HandsClass::Pay,
            "snapshot.js strong PAYS word `{sample}` must classify as Pay in nunchiro-safety"
        );
    }

    // Weak pay words (`Book`, `Order`, `Transfer`, `Subscribe`, `Ordine`, `Ordini`) classify as
    // `Commit(WeakPayWord)` alone (never Safe) and `Pay` whenever a container amount is present.
    for sample in [
        "Book",
        "Booking",
        "Order",
        "Ordering",
        "Subscribe",
        "Subscription",
        "Transfer",
        "Ordine",
        "Ordini",
    ] {
        assert_eq!(
            classify_hands_action(&HandsControlFacts {
                verb: HandsVerbKind::Press,
                role: "AXButton",
                title: sample,
                label: sample,
                scope: clean,
                ..Default::default()
            }),
            HandsClass::Commit(CommitKind::Unknown, AskReason::WeakPayWord),
            "weak pay word `{sample}` alone must classify as Commit(WeakPayWord)"
        );
        assert_eq!(
            classify_hands_action(&HandsControlFacts {
                verb: HandsVerbKind::Press,
                role: "AXButton",
                title: sample,
                label: sample,
                scope: with_amount,
                ..Default::default()
            }),
            HandsClass::Pay,
            "weak pay word `{sample}` with container amount must classify as Pay"
        );
    }

    // Every word/stem family in snapshot.js COMMIT must classify as Commit (or Pay).
    let js_commit_samples = [
        "Send",
        "Sending",
        "Sent",
        "Post",
        "Posted",
        "Publish",
        "Published",
        "Delete",
        "Deleted",
        "Remove",
        "Removed",
        "Cancel",
        "Cancelled",
        "Confirm",
        "Confirmed",
        "Submit",
        "Submitted",
        "Continue",
        "Complete",
        "Place",
        "Finish",
        "Approve",
    ];
    for sample in js_commit_samples {
        let cls = classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: sample,
            label: sample,
            scope: clean,
            ..Default::default()
        });
        assert!(
            matches!(cls, HandsClass::Commit(_, _) | HandsClass::Pay),
            "snapshot.js COMMIT word `{sample}` must classify as Commit/Pay in nunchiro-safety, got {cls:?}"
        );
    }

    // Extract literal Latin stems directly from snapshot.js PAYS & COMMIT lines to catch drift.
    let extract_block = |marker: &str| -> String {
        let start = js.find(marker).expect("marker missing in snapshot.js");
        let rest = &js[start..];
        let end = rest.find(", 'i');").expect("regex end missing");
        rest[..end].to_string()
    };
    let pays_src = extract_block("const PAYS = new RegExp(");
    let commit_src = extract_block("const COMMIT = new RegExp(");
    for stem in [
        "pay",
        "paid",
        "book",
        "order",
        "purchas",
        "subscri",
        "check ?out",
        "transfer",
        "buy",
        "bought",
        "donat",
        "zahl",
        "pag",
        "achet",
        "command",
        "compr",
        "ordin",
        "betal",
        "kauf",
        "bestell",
        "bezahl",
    ] {
        assert!(
            pays_src.contains(stem),
            "expected PAYS stem `{stem}` in snapshot.js"
        );
    }
    for stem in [
        "send", "sent", "post", "publish", "delet", "remov", "cancel", "confirm", "submit",
        "continue", "complete", "place", "finish", "approve",
    ] {
        assert!(
            commit_src.contains(stem),
            "expected COMMIT stem `{stem}` in snapshot.js"
        );
    }
}

const VALID_1PX_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn poll_v2_job(b: &Arc<broker::Broker>) -> broker::HandsJob {
    b.next_with_protocol(
        Some("0.1.0".into()),
        vec!["accessibility".into()],
        Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        Duration::from_secs(5),
    )
    .expect("expected hands broker job")
}

#[test]
fn lease_refused_when_hotkey_registration_fails() {
    let home = TempHome::new("ks-fail");
    // Allow app WITHOUT setting kill_switch_ready=true (production fail-closed default is false).
    AllowlistStore::with_lock(&home.0, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-ks", true);
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "sess-ks".into(),
    };

    // Mock verified helper rejects Carbon RegisterEventHotKey arm request.
    let b_helper = broker::for_home(&home.0);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let helper = std::thread::spawn(move || {
        let _ = b_helper.next_with_protocol(
            Some("0.1.0".into()),
            vec!["accessibility".into()],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = poll_v2_job(&b_helper);
        assert_eq!(job.op, "kill_switch_arm");
        b_helper
            .done(
                job.id,
                Ok(json!({
                    "armed": false,
                    "status": -9878,
                    "reason": "hotkey_registration_failed"
                })),
            )
            .unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    // LeaseRequest must fail closed when hotkey registration fails.
    let err = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: Some("Read draft".into()),
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::AppDenied),
        "expected AppDenied (kill_switch_unavailable), got: {err}"
    );
    assert!(err.contains("kill_switch_unavailable"), "got: {err}");
    assert!(!lease::for_home(&home.0).is_kill_switch_ready());
    assert!(
        lease::for_home(&home.0)
            .list_at(None, Instant::now(), crate::queue::now_ms())
            .is_empty()
    );
    helper.join().unwrap();
}

#[test]
fn stuck_verb_does_not_block_kill_switch() {
    let home = TempHome::new("ks-stuck");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-stuck", true);
    let owner = owner_caller();
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-stuck".into(),
    };
    let now = crate::queue::now_ms();
    let grant = lease::for_home(&home.0)
        .grant("sess-stuck", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    // Queue a pending Hands Lease card to prove KillSwitch retires all pending Hands cards.
    let lease_req = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.Preview".into(),
            note: Some("preview".into()),
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(lease_req, HandsReply::LeaseRequested { .. }));

    let b_helper = broker::for_home(&home.0);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (dequeued_tx, dequeued_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let helper = std::thread::spawn(move || {
        let _ = b_helper.next_with_protocol(
            Some("0.1.0".into()),
            vec!["accessibility".into()],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = poll_v2_job(&b_helper);
        assert_eq!(job.op, "hands_verb");
        dequeued_tx.send(job.id).unwrap();
        // Simulate a completely hung AX worker thread until test releases us.
        let _ = release_rx.recv_timeout(Duration::from_secs(5));
    });
    ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let home_verb = home.0.clone();
    let sessions_verb = sessions.clone();
    let verb_thread = std::thread::spawn(move || {
        let verb_bridge = LiveQueueBridge {
            sessions: sessions_verb,
            caller_key: "sess-stuck".into(),
        };
        hands::handle_request(
            &home_verb,
            &agent,
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: None,
                verb: HandVerb::Snapshot {
                    window: "Draft.txt".into(),
                    tree: false,
                },
            },
            &verb_bridge,
        )
    });

    // Wait until the mock helper has dequeued the job and is hung inside it.
    let _stuck_job_id = dequeued_rx.recv_timeout(Duration::from_secs(3)).unwrap();

    // Fire KillSwitch while worker is hung: must complete immediately and abort the stuck verb.
    let ks_reply = hands::handle_request(
        &home.0,
        &owner,
        HandsReq::KillSwitch {
            reason: Some("hotkey".into()),
        },
        &bridge,
    )
    .unwrap();
    match ks_reply {
        HandsReply::KillSwitch {
            leases_ended,
            jobs_aborted,
            cards_retired,
        } => {
            assert_eq!(leases_ended, 1);
            assert!(
                jobs_aborted >= 1,
                "expected stuck job aborted, got {jobs_aborted}"
            );
            assert_eq!(cards_retired, 1);
        }
        other => panic!("expected KillSwitch reply, got {other:?}"),
    }

    assert!(!lease::for_home(&home.0).is_kill_switch_ready());
    assert!(
        lease::for_home(&home.0)
            .list_at(None, Instant::now(), crate::queue::now_ms())
            .is_empty()
    );
    assert!(sessions.lock().unwrap().queue.owner_items().is_empty());
    assert!(!grant.lease_id.is_empty());

    // The blocked verb thread MUST wake up immediately with MAY_HAVE_RUN (without waiting on helper).
    let verb_err = verb_thread.join().unwrap().unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&verb_err),
        Some(HandsRefusalCode::Handoff)
    );
    assert!(
        verb_err.contains("may_have_run"),
        "expected may_have_run, got: {verb_err}"
    );
    assert!(
        hands::log::for_home(&home.0)
            .entries()
            .iter()
            .any(|e| e.status == hands::log::StepLogStatus::MayHaveRun),
        "step log must record MAY_HAVE_RUN"
    );

    let _ = release_tx.send(());
    helper.join().unwrap();
}

fn spawn_pixel_witness_mock_helper(b_helper: Arc<broker::Broker>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        // 1: Helper explicitly reports picker cancelled / headless -> Handoff
        let j1 = poll_v2_job(&b_helper);
        b_helper
            .done(
                j1.id,
                Ok(json!({
                    "handoff": true,
                    "reason": "pixel_witness_unavailable",
                    "ax_outline": [{"index": 0, "role": "AXButton", "label": "Send"}]
                })),
            )
            .unwrap();
        // 2: Helper omits png_b64 and only returns AX elements -> MUST NOT silently substitute!
        let j2 = poll_v2_job(&b_helper);
        b_helper
            .done(
                j2.id,
                Ok(json!({
                    "window_title": "Draft.txt",
                    "elements": [{"index": 0, "role": "AXButton", "label": "Send"}]
                })),
            )
            .unwrap();
        // 3: Helper returns corrupt base64 -> MUST still Handoff
        let j3 = poll_v2_job(&b_helper);
        b_helper
            .done(j3.id, Ok(json!({ "png_b64": "!!!not-base64!!!" })))
            .unwrap();
        // 4: Read-only AX Snapshot still works and updates latest AX outline
        let j4 = poll_v2_job(&b_helper);
        b_helper
            .done(
                j4.id,
                Ok(json!({
                    "window_title": "Draft.txt",
                    "elements": [{"index": 0, "role": "AXButton", "label": "Send"}]
                })),
            )
            .unwrap();
        // 5: Valid Screenshot with PNG + valid SHA-256 + element_ring succeeds and persists witness
        let j5 = poll_v2_job(&b_helper);
        let valid_sha = {
            use sha2::Digest;
            let raw = crate::images::decode(VALID_1PX_PNG_B64).unwrap();
            sha2::Sha256::digest(&raw)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        b_helper
            .done(
                j5.id,
                Ok(json!({
                    "window_title": "Draft.txt",
                    "png_b64": VALID_1PX_PNG_B64,
                    "png_sha256": valid_sha,
                    "width": 800,
                    "height": 600,
                    "element_ring": {
                        "x": 100.0, "y": 120.0, "w": 160.0, "h": 40.0,
                        "window_w": 800.0, "window_h": 600.0
                    }
                })),
            )
            .unwrap();
    })
}

#[test]
fn missing_pixel_witness_becomes_handoff() {
    let home = TempHome::new("pixel-witness");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-px", true);
    let owner = owner_caller();
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "sess-px".into(),
    };
    lease::for_home(&home.0)
        .grant(
            "sess-px",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();

    let b_helper = broker::for_home(&home.0);
    let helper = spawn_pixel_witness_mock_helper(b_helper.clone());
    assert!(b_helper.wait_until_attached(Duration::from_secs(2)));

    // Cases 1-3: Missing/corrupt pixel witness MUST become Handoff (`pixel_witness_unavailable`).
    for case in 1..=3 {
        let reply = hands::handle_request(
            &home.0,
            &agent,
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: None,
                verb: HandVerb::Screenshot {
                    window: "Draft.txt".into(),
                },
            },
            &bridge,
        )
        .unwrap();
        match reply {
            HandsReply::VerbResult { data, .. } => {
                assert_eq!(
                    data["handoff"],
                    json!(true),
                    "case {case} must Handoff: {data}"
                );
                assert_eq!(
                    data["reason"],
                    json!("pixel_witness_unavailable"),
                    "case {case} must report pixel_witness_unavailable: {data}"
                );
                assert!(
                    data.get("png_sha256").is_none(),
                    "case {case} must not fake png_sha256"
                );
            }
            other => panic!("expected VerbResult handoff, got {other:?}"),
        }
    }

    // Case 4: Read-only AX Snapshot stays available even when pixel witness is unavailable.
    let snap = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Draft.txt".into(),
                tree: false,
            },
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(snap, HandsReply::VerbResult { .. }));

    // Case 5: Valid Screenshot stores PNG + ring, populates PaneState, and serves owner WitnessShot.
    let shot = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Screenshot {
                window: "Draft.txt".into(),
            },
        },
        &bridge,
    )
    .unwrap();
    let sha = match shot {
        HandsReply::VerbResult { data, .. } => data["png_sha256"].as_str().unwrap().to_string(),
        other => panic!("expected Screenshot VerbResult, got {other:?}"),
    };
    assert_eq!(sha.len(), 64);

    match hands::handle_request(
        &home.0,
        &owner,
        HandsReq::WitnessShot { sha: sha.clone() },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::WitnessShot {
            content_type,
            png_b64,
        } => {
            assert_eq!(content_type, "image/png");
            assert_eq!(png_b64, VALID_1PX_PNG_B64);
        }
        other => panic!("expected WitnessShot, got {other:?}"),
    }

    match hands::handle_request(&home.0, &owner, HandsReq::PaneState, &bridge).unwrap() {
        HandsReply::PaneState {
            leases,
            ax_outline,
            latest_witness,
            log,
            ..
        } => {
            assert_eq!(leases.len(), 1);
            assert!(ax_outline.is_some());
            assert_eq!(latest_witness.unwrap()["png_sha256"], json!(sha));
            assert!(log.len() >= 5);
        }
        other => panic!("expected PaneState, got {other:?}"),
    }
    helper.join().unwrap();
}

#[test]
fn broker_per_job_min_protocol_prevents_v1_helper_stealing_v2_job() {
    let home = TempHome::new("min-proto");
    let b = broker::for_home(&home.0);

    // Start a long-polling v1 helper first (simulating an older helper waiting on `wake`).
    let b_v1 = b.clone();
    let v1_poller = std::thread::spawn(move || {
        b_v1.next_with_protocol(
            Some("0.1.0".into()),
            vec![],
            Some(1),
            Duration::from_millis(180),
        )
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    // Now a v2 helper attaches so the broker accepts a min_protocol=2 precheck job.
    assert!(
        b.next_with_protocol(
            Some("0.2.0".into()),
            vec![],
            Some(2),
            Duration::from_millis(5)
        )
        .is_none()
    );

    let b_run = b.clone();
    let caller = std::thread::spawn(move || {
        b_run.run_with_min_protocol(
            "hands_verb",
            json!({"precheck": true}),
            2,
            Duration::from_secs(3),
        )
    });

    // Wait for the long-polling v1 helper to finish: it woke on enqueue and MUST NOT steal the v2 job!
    let v1_got = v1_poller.join().unwrap();
    assert!(
        v1_got.is_none(),
        "long-polling v1 helper must NOT steal a min_protocol=2 job"
    );

    // A v2 helper DOES dequeue and complete it cleanly.
    let v2_job = b
        .next_with_protocol(
            Some("0.2.0".into()),
            vec![],
            Some(2),
            Duration::from_secs(2),
        )
        .expect("v2 helper must receive min_protocol=2 job");
    assert_eq!(v2_job.op, "hands_verb");
    b.done(v2_job.id, Ok(json!({"ok": true}))).unwrap();
    assert_eq!(caller.join().unwrap().unwrap(), json!({"ok": true}));
}

#[test]
fn lease_revoke_retires_matching_pending_hands_cards_for_single_and_all() {
    let home = TempHome::new("revoke-retire");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-r", true);
    let owner = owner_caller();
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-r".into(),
    };
    let now = crate::queue::now_ms();
    let l_text = lease::for_home(&home.0)
        .grant("sess-r", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    let _l_prev = lease::for_home(&home.0)
        .grant("sess-r", "com.apple.Preview", "APPLE", now)
        .unwrap();
    // Queue pending Hands Lease cards for both TextEdit and Preview.
    let c_text = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: Some("edit".into()),
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::LeaseRequested { card_id, .. } => card_id,
        other => panic!("expected LeaseRequested, got {other:?}"),
    };
    let c_prev = match hands::handle_request(
        &home.0,
        &agent,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.Preview".into(),
            note: Some("view".into()),
        },
        &bridge,
    )
    .unwrap()
    {
        HandsReply::LeaseRequested { card_id, .. } => card_id,
        other => panic!("expected LeaseRequested, got {other:?}"),
    };
    assert_eq!(sessions.lock().unwrap().queue.owner_items().len(), 2);

    // Revoking ONLY the TextEdit lease retires TextEdit's pending card while keeping Preview's.
    hands::handle_request(
        &home.0,
        &owner,
        HandsReq::LeaseRevoke {
            lease_id: Some(l_text.lease_id),
        },
        &bridge,
    )
    .unwrap();
    let pending_after_one: Vec<String> = sessions
        .lock()
        .unwrap()
        .queue
        .owner_items()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert!(
        !pending_after_one.contains(&c_text),
        "TextEdit card must be retired"
    );
    assert!(
        pending_after_one.contains(&c_prev),
        "Preview card must remain"
    );

    // Revoking ALL leases retires the remaining Preview card too.
    hands::handle_request(
        &home.0,
        &owner,
        HandsReq::LeaseRevoke { lease_id: None },
        &bridge,
    )
    .unwrap();
    assert!(sessions.lock().unwrap().queue.owner_items().is_empty());
}

#[test]
fn hands_pane_state_witness_shot_and_kill_switch_enforce_owner_and_helper_boundaries() {
    let home = TempHome::new("pane-auth");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-a", true);
    let owner = owner_caller();
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "sess-a".into(),
    };
    let valid_sha = hex_hash('a');

    // Non-owner agent cannot read PaneState, WitnessShot, or invoke KillSwitch.
    for req in [
        HandsReq::PaneState,
        HandsReq::WitnessShot {
            sha: valid_sha.clone(),
        },
        HandsReq::KillSwitch { reason: None },
    ] {
        let err = hands::handle_request(&home.0, &agent, req, &bridge).unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::PermissionDenied),
            "non-owner must be refused, got: {err}"
        );
    }

    // Owner WitnessShot rejects path-traversal / non-64-hex SHA.
    let bad_err = hands::handle_request(
        &home.0,
        &owner,
        HandsReq::WitnessShot {
            sha: "../secret".into(),
        },
        &bridge,
    )
    .unwrap_err();
    assert!(
        bad_err.contains("no such hands witness picture"),
        "got: {bad_err}"
    );

    // Paired browser WS legacy request parser denies all Hands domain ops.
    for raw in [
        r#"{"op":"hands_pane_state"}"#,
        r#"{"op":"hands_kill_switch"}"#,
        r#"{"op":"hands_witness_shot","sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#,
    ] {
        assert!(
            serde_json::from_str::<Request>(raw).is_err(),
            "paired browser legacy Request must not accept Hands op: {raw}"
        );
    }
}

fn valid_1px_png_sha() -> String {
    use sha2::Digest;
    let raw = crate::images::decode(VALID_1PX_PNG_B64).unwrap();
    sha2::Sha256::digest(&raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn verified_helper_caller() -> HandsCaller {
    HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    }
}

#[test]
fn kill_switch_arm_epoch_defends_stale_rearm_and_unarmed_poll_revokes_and_scroll_enforces_v2() {
    let home = TempHome::new("arm-epoch-races");
    AllowlistStore::with_lock(&home.0, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let helper_caller = verified_helper_caller();
    let agent = agent_caller("sess-ep", true);
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-ep".into(),
    };
    let b = broker::for_home(&home.0);

    // 1. HelperNext with kill_switch_ready=true MUST NEVER flip false -> true.
    let b_t = b.clone();
    let h_home = home.0.clone();
    let h_sess = sessions.clone();
    let t = std::thread::spawn(move || {
        let br = LiveQueueBridge {
            sessions: h_sess,
            caller_key: "owner".into(),
        };
        let _ = b_t.run("calendar_list", json!({}), Duration::from_secs(2));
        let _ = br;
        let _ = h_home;
    });
    // Wait until calendar_list is queued or just use direct next_with_options after a fast poll.
    b.next_with_protocol(
        Some("0.2.0".into()),
        vec![],
        Some(2),
        Duration::from_millis(5),
    );
    let _ = t.join();
    assert!(!lease::for_home(&home.0).is_kill_switch_ready());
    let home_p = home.0.clone();
    let sess_p = sessions.clone();
    let b_p = b.clone();
    let wake_t = std::thread::spawn(move || {
        assert!(b_p.wait_for_poller_for_test(1, Duration::from_secs(2)));
        b_p.request_disarm();
    });
    let _ = hands::handle_request(
        &home_p,
        &helper_caller,
        HandsReq::HelperNext {
            helper_version: Some("0.2.0".into()),
            granted_apps: vec![],
            protocol_version: Some(2),
            kill_switch_ready: Some(true),
            control_only: false,
        },
        &LiveQueueBridge {
            sessions: sess_p,
            caller_key: "owner".into(),
        },
    )
    .unwrap();
    wake_t.join().unwrap();
    assert!(
        !lease::for_home(&home.0).is_kill_switch_ready(),
        "HelperNext must never flip kill_switch_ready false -> true"
    );

    // 2. arm_epoch race: bumping arm_epoch while kill_switch_arm is in flight refuses arming!
    let b_arm = b.clone();
    let leases_arm = lease::for_home(&home.0);
    let arm_helper = std::thread::spawn(move || {
        let job = poll_v2_job(&b_arm);
        assert_eq!(job.op, "kill_switch_arm");
        // Concurrent disarm/KillSwitch bumps arm_epoch while arming is in flight.
        leases_arm.disarm_kill_switch();
        b_arm.done(job.id, Ok(json!({ "armed": true }))).unwrap();
    });
    let arm_err = lease::ensure_kill_switch_armed(&home.0).unwrap_err();
    assert!(
        arm_err.contains("kill_switch_unavailable"),
        "got: {arm_err}"
    );
    assert!(!lease::for_home(&home.0).is_kill_switch_ready());
    arm_helper.join().unwrap();
    // Drain the disarm control job queued by stale-epoch defense.
    let _ = b.next_with_options(None, vec![], Some(2), true, Duration::from_millis(50));

    // 3. Unarmed HelperNext (kill_switch_ready=false) disarms, revokes active leases & StepBook!
    lease::for_home(&home.0).set_kill_switch_ready(true);
    let now = crate::queue::now_ms();
    lease::for_home(&home.0)
        .grant("sess-ep", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    let send_verb = HandVerb::Press { index: 1 };
    step::approve_step(
        &home.0,
        "sess-ep",
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1"),
        &send_verb,
        &hex_hash('a'),
        now,
    );
    let b_un = b.clone();
    let wake_un = std::thread::spawn(move || {
        assert!(b_un.wait_for_poller_for_test(1, Duration::from_secs(2)));
        b_un.request_disarm();
    });
    let _ = hands::handle_request(
        &home.0,
        &helper_caller,
        HandsReq::HelperNext {
            helper_version: Some("0.2.0".into()),
            granted_apps: vec![],
            protocol_version: Some(2),
            kill_switch_ready: Some(false),
            control_only: false,
        },
        &bridge,
    )
    .unwrap();
    wake_un.join().unwrap();
    assert!(!lease::for_home(&home.0).is_kill_switch_ready());
    assert!(
        lease::for_home(&home.0)
            .list(None, crate::queue::now_ms())
            .is_empty()
    );
    assert_eq!(
        step::take_approval(
            &home.0,
            "sess-ep",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-1"),
            &send_verb,
            crate::queue::now_ms(),
        ),
        None
    );

    // 4. kill_switch_exit_pending expires after 15s TTL so a later helper is not killed.
    b.next_with_protocol(
        Some("0.2.0".into()),
        vec![],
        Some(2),
        Duration::from_millis(5),
    );
    let _ = b.kill_switch_abort(false);
    b.backdate_kill_switch_exit_for_test(Duration::from_secs(16));
    assert!(
        b.next_with_options(None, vec![], Some(2), true, Duration::from_millis(20))
            .is_none(),
        "expired kill_switch_exit_pending must not kill a later helper"
    );

    // 5. Scroll enforces protocol v2 and refuses when unarmed.
    let err_unarmed = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Scroll { down: true },
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_unarmed),
        Some(HandsRefusalCode::AppDenied)
    );

    lease::for_home(&home.0).set_kill_switch_ready(true);
    lease::for_home(&home.0)
        .grant(
            "sess-ep",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();
    b.next_with_protocol(
        Some("0.1.0".into()),
        vec![],
        Some(1),
        Duration::from_millis(5),
    );
    let err_v1 = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Scroll { down: true },
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err_v1),
        Some(HandsRefusalCode::UnsupportedOp),
        "Scroll must enforce min_protocol=2, got: {err_v1}"
    );
}

#[test]
fn control_only_poller_delivers_kill_switch_exit_and_from_helper_logs_accurately() {
    let home = TempHome::new("ctrl-poll-ks");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let owner = owner_caller();
    let helper_caller = verified_helper_caller();
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "owner".into(),
    };
    let b = broker::for_home(&home.0);
    b.next_with_protocol(
        Some("0.2.0".into()),
        vec![],
        Some(2),
        Duration::from_millis(5),
    );

    // Queue a normal job while a control_only poller runs: control_only MUST NOT steal it!
    let b_caller = b.clone();
    let normal_caller = std::thread::spawn(move || {
        b_caller.run("calendar_list", json!({}), Duration::from_secs(3))
    });
    assert!(b.wait_for_queued_job_for_test(1, Duration::from_secs(2)));
    assert!(
        b.next_with_options(None, vec![], Some(2), true, Duration::from_millis(40))
            .is_none(),
        "control_only poller must never steal normal queued jobs"
    );

    // Start a control_only poller, then fire owner KillSwitch -> wakes immediately with kill_switch_exit!
    let home_ctrl = home.0.clone();
    let sess_ctrl = sessions.clone();
    let ctrl_thread = std::thread::spawn(move || {
        hands::handle_request(
            &home_ctrl,
            &verified_helper_caller(),
            HandsReq::HelperNext {
                helper_version: None,
                granted_apps: vec![],
                protocol_version: Some(2),
                kill_switch_ready: Some(true),
                control_only: true,
            },
            &LiveQueueBridge {
                sessions: sess_ctrl,
                caller_key: "owner".into(),
            },
        )
        .unwrap()
    });
    assert!(b.wait_for_poller_for_test(1, Duration::from_secs(2)));

    let ks_owner = hands::handle_request(
        &home.0,
        &owner,
        HandsReq::KillSwitch {
            reason: Some("pane_stop".into()),
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        ks_owner,
        HandsReply::KillSwitch {
            jobs_aborted: 1,
            ..
        }
    ));
    let _ = normal_caller.join().unwrap().unwrap_err();
    match ctrl_thread.join().unwrap() {
        HandsReply::HelperJob { job: Some(j) } => assert_eq!(j["op"], json!("kill_switch_exit")),
        other => panic!("expected kill_switch_exit on control_only poller, got {other:?}"),
    }
    // Only queued job dropped (0 in-flight) -> logged as Handoff, NOT MayHaveRun!
    let log_entries = hands::log::for_home(&home.0).entries();
    assert_eq!(log_entries.len(), 1);
    assert_eq!(log_entries[0].status, hands::log::StepLogStatus::Handoff);

    // Verified helper from_helper=true KillSwitch clears leases/outline and does NOT set exit_pending.
    lease::for_home(&home.0).set_kill_switch_ready(true);
    lease::for_home(&home.0)
        .grant(
            "sess-h",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();
    hands::log::for_home(&home.0).set_ax_outline(
        "com.apple.TextEdit".into(),
        "Draft".into(),
        crate::queue::now_ms(),
        vec![],
    );
    b.next_with_protocol(
        Some("0.2.0".into()),
        vec![],
        Some(2),
        Duration::from_millis(5),
    );
    let ks_helper = hands::handle_request(
        &home.0,
        &helper_caller,
        HandsReq::KillSwitch {
            reason: Some("hotkey".into()),
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        ks_helper,
        HandsReply::KillSwitch {
            leases_ended: 1,
            ..
        }
    ));
    assert!(hands::log::for_home(&home.0).latest_ax_outline().is_none());
    assert!(
        b.next_with_options(None, vec![], Some(2), true, Duration::from_millis(20))
            .is_none(),
        "from_helper=true KillSwitch must not queue kill_switch_exit"
    );
}

#[test]
fn witness_store_enforces_sha_size_png_ring_bounds_membership_and_restart_orphan_sweep() {
    let home = TempHome::new("witness-hardening");
    let now = crate::queue::now_ms();
    let good_sha = valid_1px_png_sha();

    // Missing SHA, wrong SHA, non-PNG, oversize (> 512 KiB) all fail closed.
    assert!(
        hands::witness::store_png_b64(
            &home.0,
            VALID_1PX_PNG_B64,
            None,
            "com.apple.TextEdit",
            "Draft",
            1,
            1,
            None,
            now,
        )
        .is_err()
    );
    assert!(
        hands::witness::store_png_b64(
            &home.0,
            VALID_1PX_PNG_B64,
            Some(&hex_hash('0')),
            "com.apple.TextEdit",
            "Draft",
            1,
            1,
            None,
            now,
        )
        .is_err()
    );
    let bad_magic = crate::images::encode(b"not-a-png-at-all");
    let bad_magic_sha: String = {
        use sha2::Digest;
        sha2::Sha256::digest(b"not-a-png-at-all")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert!(
        hands::witness::store_png_b64(
            &home.0,
            &bad_magic,
            Some(&bad_magic_sha),
            "com.apple.TextEdit",
            "Draft",
            1,
            1,
            None,
            now,
        )
        .is_err()
    );
    let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
    big.resize(hands::witness::WITNESS_MAX_BYTES + 1, 0);
    let big_sha: String = {
        use sha2::Digest;
        sha2::Sha256::digest(&big)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert!(
        hands::witness::store_png_b64(
            &home.0,
            &crate::images::encode(&big),
            Some(&big_sha),
            "com.apple.TextEdit",
            "Draft",
            1,
            1,
            None,
            now,
        )
        .is_err()
    );

    // ElementRing clamping & rejection.
    assert!(
        hands::witness::ElementRing::from_json(
            &json!({"x": 800, "y": 0, "w": 10, "h": 10, "window_w": 800, "window_h": 600})
        )
        .is_none()
    );
    let clamped = hands::witness::ElementRing::from_json(
        &json!({"x": 750, "y": 550, "w": 200, "h": 200, "window_w": 800, "window_h": 600}),
    )
    .unwrap();
    assert_eq!(clamped.w, 50.0);
    assert_eq!(clamped.h, 50.0);

    // Store valid PNG, verify read, then tamper disk file -> live SHA check refuses!
    hands::witness::store_png_b64(
        &home.0,
        VALID_1PX_PNG_B64,
        Some(&good_sha),
        "com.apple.TextEdit",
        "Draft",
        1,
        1,
        Some(clamped),
        now,
    )
    .unwrap();
    assert_eq!(
        hands::witness::read_png_b64(&home.0, &good_sha, now).unwrap(),
        VALID_1PX_PNG_B64
    );
    let path = home.0.join("hands-witness").join(format!("{good_sha}.png"));
    std::fs::write(&path, b"\x89PNG\r\n\x1a\ntampered").unwrap();
    assert!(hands::witness::read_png_b64(&home.0, &good_sha, now).is_err());

    // Simulate restart orphan sweep: orphan regular .png is swept, symlink .png is NOT followed/deleted.
    let target_file = home.0.join("keep.txt");
    std::fs::write(&target_file, b"keep").unwrap();
    let symlink_png = home
        .0
        .join("hands-witness")
        .join(format!("{}.png", hex_hash('b')));
    std::os::unix::fs::symlink(&target_file, &symlink_png).unwrap();
    hands::witness::reset_store_for_test(&home.0);
    assert!(hands::witness::latest(&home.0, now).is_none());
    assert!(
        !path.exists(),
        "orphan witness PNG must be swept on restart"
    );
    assert!(target_file.exists(), "symlink target must never be harmed");
    // Untracked file on disk cannot be read even with valid PNG bytes.
    std::fs::write(&path, crate::images::decode(VALID_1PX_PNG_B64).unwrap()).unwrap();
    assert!(hands::witness::read_png_b64(&home.0, &good_sha, now).is_err());
}

#[test]
fn verbs_strip_raw_png_b64_even_on_error_screenshot_requires_lease_and_step_sets_ring_png_id() {
    let home = TempHome::new("strip-png-and-ring-id");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-png", true);
    let bridge = LiveQueueBridge {
        sessions: sessions.clone(),
        caller_key: "sess-png".into(),
    };

    // 1. Screenshot without active lease is refused for agent sessions!
    let shot_err = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Screenshot {
                window: "Draft".into(),
            },
        },
        &bridge,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&shot_err),
        Some(HandsRefusalCode::AppDenied)
    );

    // Grant lease and attach mock v2 helper returning raw png_b64 (bad SHA on Snapshot, valid SHA on Press precheck).
    lease::for_home(&home.0)
        .grant(
            "sess-png",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();
    let b = broker::for_home(&home.0);
    let b_h = b.clone();
    let good_sha = valid_1px_png_sha();
    let sha_t = good_sha.clone();
    let helper = std::thread::spawn(move || {
        // 1: Snapshot returns raw png_b64 with missing SHA -> MUST be stripped!
        let j1 = poll_v2_job(&b_h);
        b_h.done(
            j1.id,
            Ok(json!({
                "window_title": "Draft",
                "elements": [{"index": 0, "role": "AXButton", "label": "Send"}],
                "png_b64": VALID_1PX_PNG_B64,
                "png_sha256": "invalid-sha"
            })),
        )
        .unwrap();
        // 2: Press precheck returns valid png_b64 + valid png_sha256 -> populates Step card ring_png_id!
        let j2 = poll_v2_job(&b_h);
        b_h.done(
            j2.id,
            Ok(json!({
                "inspect": true, "app_name": "TextEdit", "window_title": "Draft",
                "role": "AXButton", "title": "Send", "label": "Send",
                "description": "", "identifier": "send", "frame_hash": "1111",
                "is_default_button": false, "pay_context": false,
                "witness_hash": hex_hash('c'),
                "png_b64": VALID_1PX_PNG_B64,
                "png_sha256": sha_t,
                "width": 1, "height": 1
            })),
        )
        .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    // Snapshot reply must NEVER contain raw png_b64 or invalid png_sha256, and StepLogEntry has no ax_outline.
    let snap = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: "Draft".into(),
                tree: false,
            },
        },
        &bridge,
    )
    .unwrap();
    match snap {
        HandsReply::VerbResult { data, .. } => {
            assert!(
                data.get("png_b64").is_none(),
                "png_b64 must be stripped: {data}"
            );
            assert!(
                data.get("png_sha256").is_none(),
                "untrusted sha must be stripped: {data}"
            );
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }
    let log_json = serde_json::to_value(hands::log::for_home(&home.0).entries()).unwrap();
    assert!(
        log_json[0].get("ax_outline").is_none(),
        "redundant per-entry ax_outline must be dropped"
    );

    // Press("Send") precheck raises Step card with populated ring_png_id == good_sha!
    let press = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &bridge,
    )
    .unwrap();
    let card_id = match press {
        HandsReply::VerbResult { data, .. } => {
            assert!(data.get("png_b64").is_none());
            data["card"].as_str().unwrap().to_string()
        }
        other => panic!("expected Step VerbResult, got {other:?}"),
    };
    let dec = sessions
        .lock()
        .unwrap()
        .queue
        .owner_decision(&card_id)
        .unwrap();
    match dec.owner {
        Some(OwnerAsk::Step {
            hands: Some(hw), ..
        }) => {
            assert_eq!(hw.ring_png_id.as_deref(), Some(good_sha.as_str()));
        }
        other => panic!("expected Hands Step card, got {other:?}"),
    }
    helper.join().unwrap();
}

#[test]
fn unarmed_helper_next_preserves_layer1_outbox_writes_while_aborting_hands_mutating_verbs() {
    let home = TempHome::new("outbox-vs-hands");
    AllowlistStore::with_lock(&home.0, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "owner".into(),
    };
    let b = broker::for_home(&home.0);
    let _ = b.next_with_protocol(
        Some("0.2.0".into()),
        vec!["com.apple.reminders".into()],
        Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        Duration::from_millis(5),
    );

    // Queue 1: Layer 1 Outbox write (`reminder_add`) via verified OwnerApproved OutwardPermit.
    let reminder_args = json!({"title": "Pay rent", "list": "Inbox"});
    let reminder_hash = crate::approval::outward_call_hash("reminder_add", &reminder_args);
    let permit =
        nunchiro_safety::outward::decide_outward(&nunchiro_safety::outward::OutwardFacts {
            tool: "reminder_add",
            command: None,
            in_home: false,
            target: nunchiro_safety::outward::OutwardTarget {
                sink: nunchiro_safety::outward::OutwardSink::OutboxEmit,
                target_id: "reminder_add".into(),
                payload_fingerprint: reminder_hash.clone(),
            },
            owner_approved_fingerprint: Some(&reminder_hash),
        })
        .unwrap();
    let b_outbox = b.clone();
    let args_clone = reminder_args.clone();
    let outbox_thread = std::thread::spawn(move || {
        b_outbox.run_outbox_with_permit(permit, args_clone, Duration::from_secs(3))
    });
    assert!(b.wait_for_queued_job_for_test(1, Duration::from_secs(2)));

    // Queue 2: Layer 2 Hands mutating verb (`hands_verb` / `press`).
    let b_hands = b.clone();
    let hands_thread = std::thread::spawn(move || {
        b_hands.run_with_min_protocol(
            "hands_verb",
            json!({"verb": {"verb": "press", "index": 0}}),
            nunchiro_wire::HANDS_PROTOCOL_VERSION,
            Duration::from_secs(3),
        )
    });
    assert!(b.wait_for_queued_job_for_test(2, Duration::from_secs(2)));

    // Unarmed HelperNext poll aborts queued Hands Layer 2 mutating verb while delivering Layer 1 Outbox write!
    let helper_reply = hands::handle_request(
        &home.0,
        &verified_helper_caller(),
        HandsReq::HelperNext {
            helper_version: Some("0.2.0".into()),
            granted_apps: vec!["com.apple.reminders".into()],
            protocol_version: Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            kill_switch_ready: Some(false),
            control_only: false,
        },
        &bridge,
    )
    .unwrap();

    let job = match helper_reply {
        HandsReply::HelperJob { job: Some(j) } => j,
        other => panic!("expected queued Layer 1 reminder_add job, got {other:?}"),
    };
    assert_eq!(job["op"], json!("reminder_add"));
    b.done(job["id"].as_u64().unwrap(), Ok(json!({"added": true})))
        .unwrap();
    let (started, outbox_res) = outbox_thread.join().unwrap();
    assert!(started);
    assert_eq!(outbox_res.unwrap(), json!({"added": true}));

    let hands_err = hands_thread.join().unwrap().unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&hands_err),
        Some(HandsRefusalCode::AppDenied),
        "queued Hands Layer 2 mutating verb must be aborted on unarmed poll, got: {hands_err}"
    );
}

#[test]
fn kill_switch_abort_sigterm_clears_availability_and_new_helper_pid_clears_stale_exit_pending() {
    let home = TempHome::new("sigterm-and-new-pid");
    let b = broker::for_home(&home.0);
    let mut child_a = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("spawn child_a");
    b.record_helper_pid(child_a.id() as i32);
    let _ = b.next_with_protocol(
        Some("0.2.0".into()),
        vec![],
        Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        Duration::from_millis(5),
    );
    assert!(b.status().available);

    // Core-initiated kill_switch_abort sends verified SIGTERM to child_a and immediately sets available=false.
    let _ = b.kill_switch_abort(false);
    assert!(
        !b.status().available,
        "kill_switch_abort(false) must clear polled/helper_proc immediately after SIGTERM succeeds"
    );
    let _ = child_a.wait();

    // A brand-new helper process attaches with a different HelperProcIdentity -> clears stale exit_pending!
    let mut child_b = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("spawn child_b");
    b.record_helper_pid(child_b.id() as i32);
    assert!(
        b.next_with_options(
            Some("0.2.0".into()),
            vec![],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            false,
            Duration::from_millis(20),
        )
        .is_none(),
        "new helper process must not receive stale kill_switch_exit from dead helper"
    );
    let _ = child_b.kill();
    let _ = child_b.wait();
}

#[test]
fn multi_lease_expiry_and_session_close_evict_only_expired_bundle_and_denied_lease_disarms() {
    let home = TempHome::new("bundle-evict");
    allow_apps(&home.0);
    let mut core = Sessions::open(&home.0).unwrap();
    let b = broker::for_home(&home.0);
    let _ = b.next_with_protocol(
        Some("0.2.0".into()),
        vec![],
        Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        Duration::from_millis(5),
    );

    // 1. Multi-lease natural expiry: TextEdit expires while Preview stays live.
    let t0_mono = Instant::now();
    let now = crate::queue::now_ms();
    let t0_ms = now.saturating_sub(lease::LEASE_MS + 1_000);
    let leases = lease::for_home(&home.0);
    leases
        .grant_at("sess-1", "com.apple.TextEdit", "APPLE", t0_mono, t0_ms)
        .unwrap();
    leases
        .grant_at("sess-2", "com.apple.Preview", "APPLE", t0_mono, now)
        .unwrap();
    let sha = valid_1px_png_sha();
    hands::witness::store_png_b64(
        &home.0,
        VALID_1PX_PNG_B64,
        Some(&sha),
        "com.apple.TextEdit",
        "Draft.txt",
        1,
        1,
        None,
        now,
    )
    .unwrap();
    hands::log::for_home(&home.0).set_ax_outline(
        "com.apple.TextEdit".into(),
        "Draft.txt".into(),
        now,
        vec![],
    );

    let mid_ms = crate::queue::now_ms();
    lease::refresh_kill_switch_from_broker_at(&home.0, mid_ms);
    assert!(
        hands::witness::latest(&home.0, mid_ms).is_none(),
        "expired TextEdit witness must be evicted immediately"
    );
    assert!(hands::log::for_home(&home.0).latest_ax_outline().is_none());
    assert!(leases.is_kill_switch_ready(), "Preview lease is still live");
    let evict_job = b
        .next_with_options(None, vec![], Some(2), true, Duration::from_millis(50))
        .expect("helper must receive witness_evict for expired TextEdit bundle");
    assert_eq!(evict_job.op, "witness_evict");
    assert_eq!(evict_job.args["bundle_id"], json!("com.apple.TextEdit"));

    // 2. Session close evicts closed session's bundle while keeping another session's bundle.
    leases
        .grant_at("sess-close", "com.apple.TextEdit", "APPLE", t0_mono, mid_ms)
        .unwrap();
    hands::witness::store_png_b64(
        &home.0,
        VALID_1PX_PNG_B64,
        Some(&sha),
        "com.apple.TextEdit",
        "CloseMe.txt",
        1,
        1,
        None,
        mid_ms,
    )
    .unwrap();
    crate::sessions::close::close_queue(&mut core.queue, "sess-close", false);
    assert!(hands::witness::latest(&home.0, mid_ms).is_none());
    let close_evict = b
        .next_with_options(None, vec![], Some(2), true, Duration::from_millis(50))
        .expect("session close must immediately queue witness_evict for released bundle");
    assert_eq!(close_evict.op, "witness_evict");
    assert_eq!(close_evict.args["bundle_id"], json!("com.apple.TextEdit"));
    assert!(leases.is_kill_switch_ready(), "sess-2 Preview still live");

    // 3. Denied Lease card disarms when idle AND unconfirmed AllowOnce returns None from pending_hands_approval_for_request.
    leases.revoke(None);
    leases.set_kill_switch_ready(true);
    let lease_card = core
        .queue
        .ask_owner(
            "sess-deny",
            step::build_lease_card("sess-deny", "com.apple.TextEdit", "APPLE", None, None),
        )
        .unwrap();
    assert!(
        pending_hands_approval_for_request(
            &core,
            &Request::Approval(crate::api::ApprovalReq::Answer {
                item: lease_card.clone(),
                answer: Answer::AllowOnce,
                confirmed: false,
            }),
        )
        .is_none(),
        "unconfirmed AllowOnce must NOT trigger off-lock arming"
    );
    assert!(
        pending_hands_approval_for_request(
            &core,
            &Request::Approval(crate::api::ApprovalReq::Answer {
                item: lease_card.clone(),
                answer: Answer::AllowOnce,
                confirmed: true,
            }),
        )
        .is_some()
    );
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: lease_card,
        answer: Answer::Deny,
        confirmed: false,
    }))
    .unwrap();
    assert!(
        !leases.is_kill_switch_ready(),
        "denied Lease card with no active leases must disarm fail-closed"
    );
    let disarm_job = b
        .next_with_options(None, vec![], Some(2), true, Duration::from_millis(50))
        .expect("denied Lease card must queue kill_switch_disarm");
    assert_eq!(disarm_job.op, "kill_switch_disarm");

    // 4. Expired Lease card (30 min) also disarms when idle.
    leases.set_kill_switch_ready(true);
    let _exp_card = core
        .queue
        .ask_owner(
            "sess-exp",
            step::build_lease_card("sess-exp", "com.apple.TextEdit", "APPLE", None, None),
        )
        .unwrap();
    expire_hands_cards(&mut core, crate::queue::now_ms() + STEP_EXPIRE_MS + 1_000);
    assert!(
        !leases.is_kill_switch_ready(),
        "expired Lease card with no active leases must disarm fail-closed"
    );
}

#[test]
fn screenshot_handoff_clears_latest_witness_and_op20_exhaustion_omits_dangling_ring_png_id() {
    let home = TempHome::new("op20-witness");
    allow_apps(&home.0);
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
    let agent = agent_caller("sess-witness", true);
    let unleased = agent_caller("sess-unleased", true);
    let bridge = LiveQueueBridge {
        sessions,
        caller_key: "sess-witness".into(),
    };
    let now = crate::queue::now_ms();
    let leases = lease::for_home(&home.0);
    leases
        .grant("sess-witness", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    let sha = valid_1px_png_sha();
    hands::witness::store_png_b64(
        &home.0,
        VALID_1PX_PNG_B64,
        Some(&sha),
        "com.apple.TextEdit",
        "Draft",
        1,
        1,
        None,
        now,
    )
    .unwrap();
    assert!(hands::witness::latest(&home.0, now).is_some());

    // 0. An unleased session passing an empty target must NOT blank another session's pane preview.
    let empty_shot = hands::handle_request(
        &home.0,
        &unleased,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Screenshot {
                window: "Draft".into(),
            },
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        empty_shot,
        HandsReply::VerbResult { ref data, .. } if data["reason"] == json!("pixel_witness_unavailable")
    ));
    assert!(
        hands::witness::latest(&home.0, crate::queue::now_ms()).is_some(),
        "empty-target screenshot from an unleased session must not clear active WitnessStore.latest"
    );

    // 1. Screenshot returning pixel_witness_unavailable (helper offline) clears WitnessStore.latest!
    let shot = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Screenshot {
                window: "Draft".into(),
            },
        },
        &bridge,
    )
    .unwrap();
    assert!(matches!(
        shot,
        HandsReply::VerbResult { ref data, .. } if data["reason"] == json!("pixel_witness_unavailable")
    ));
    assert!(
        hands::witness::latest(&home.0, crate::queue::now_ms()).is_none(),
        "pixel_witness_unavailable must clear WitnessStore.latest so stale PNG never reappears"
    );

    // 2. Exhaust ops down to 1 left, then run op 20 (Scroll) returning a PNG -> bundle PNGs evicted
    //    AND step log entry must omit dangling ring_png_id!
    for _ in 0..(lease::LEASE_OPS - 1) {
        leases
            .consume_op(
                "sess-witness",
                "com.apple.TextEdit",
                "APPLE",
                crate::queue::now_ms(),
            )
            .unwrap();
    }
    let b = broker::for_home(&home.0);
    let b_h = b.clone();
    let sha_h = sha.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let helper = std::thread::spawn(move || {
        let _ = b_h.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = poll_v2_job(&b_h);
        b_h.done(
            job.id,
            Ok(json!({
                "ok": true,
                "window_title": "Draft",
                "png_b64": VALID_1PX_PNG_B64,
                "png_sha256": sha_h,
                "width": 1,
                "height": 1
            })),
        )
        .unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-1".into()),
            verb: HandVerb::Scroll { down: true },
        },
        &bridge,
    )
    .unwrap();
    match res {
        HandsReply::VerbResult { data, .. } => {
            assert!(
                data.get("png_sha256").is_none(),
                "evicted PNG sha must be omitted from op 20 reply: {data}"
            );
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }
    let entries = hands::log::for_home(&home.0).entries();
    let last = entries.last().expect("expected op 20 log entry");
    assert_eq!(last.verb, "scroll");
    assert_eq!(
        last.ring_png_id, None,
        "op 20 exhaustion log entry must not reference an evicted PNG"
    );
    helper.join().unwrap();
}
