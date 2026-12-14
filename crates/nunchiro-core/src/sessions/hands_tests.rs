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
}

fn owner_caller() -> HandsCaller {
    HandsCaller {
        owner: true,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
    }
}

fn agent_caller(session_id: &str, hands: bool) -> HandsCaller {
    HandsCaller {
        owner: false,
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
    }
}

fn allow_apps(home: &Path) {
    AllowlistStore::with_lock(home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)?;
        s.allow("com.apple.Preview", "APPLE", false, false, 1_000)?;
        Ok(())
    })
    .unwrap();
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
            .handle(Request::Answer {
                item: card_id.clone(),
                answer: Answer::AllowOnce,
                confirmed: false,
            })
            .is_err()
    );
    assert_eq!(
        sessions
            .lock()
            .unwrap()
            .handle(Request::Answer {
                item: card_id.clone(),
                answer: Answer::DenyWith {
                    text: "wait".into(),
                },
                confirmed: false,
            })
            .unwrap_err(),
        STEP_NO_TEXT
    );

    // Owner Yes grants lease; LeaseList scopes agent to own session.
    assert!(matches!(
        sessions
            .lock()
            .unwrap()
            .handle(Request::Answer {
                item: card_id,
                answer: Answer::AllowOnce,
                confirmed: true,
            })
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
    let helper = std::thread::spawn(move || {
        let next_job = || {
            b_helper
                .next(
                    Some("0.1.0".into()),
                    vec!["accessibility".into()],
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
                    "is_default_button": false, "witness_hash": "w-safe-1"
                })),
            )
            .unwrap();
        let j2 = next_job();
        assert!(j2.args.get("precheck").is_none());
        assert_eq!(j2.args["expected_witness_hash"], json!("w-safe-1"));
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
                    "is_default_button": false, "witness_hash": "w-send-1"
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
                    "is_default_button": false, "witness_hash": "w-send-1"
                })),
            )
            .unwrap();
        let j5 = next_job();
        assert!(j5.args.get("precheck").is_none());
        assert_eq!(j5.args["expected_witness_hash"], json!("w-send-1"));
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
                    "is_default_button": false, "witness_hash": "w-send-1"
                })),
            )
            .unwrap();

        // 7: TOCTOU UI drift after Yes -> ref_stale (NO execute)
        let j7 = next_job();
        assert_eq!(j7.args["precheck"], json!(true));
        b_helper
            .done(
                j7.id,
                Ok(json!({
                    "inspect": true, "app_name": "TextEdit", "window_title": "Mail Draft",
                    "role": "AXButton", "title": "Send", "label": "Send",
                    "description": "", "identifier": "send-btn", "frame_hash": "DRIFTED99",
                    "is_default_button": false, "witness_hash": "w-send-drifted"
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
                    "is_default_button": false, "witness_hash": "w-sel-1"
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
                    "is_default_button": false, "witness_hash": "w-menu-1"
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
                    "is_default_button": false, "witness_hash": "w-pay-1"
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
        .handle(Request::Answer {
            item: step_card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        })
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
        .handle(Request::Answer {
            item: drift_card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        })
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

    // 7. Menu commit item -> Step card.
    let menu_res = hands::handle_request(
        &home.0,
        &agent,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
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
            .handle(Request::Answer {
                item: pay_card_id.clone(),
                answer: Answer::AllowOnce,
                confirmed: true,
            })
            .unwrap_err(),
        PAY_NO_YES
    );
    sessions
        .lock()
        .unwrap()
        .handle(Request::Answer {
            item: pay_card_id,
            answer: Answer::Deny,
            confirmed: false,
        })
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
        .handle(Request::Answer {
            item: card_id.clone(),
            answer: Answer::AllowOnce,
            confirmed: true,
        })
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&ks_err),
        Some(HandsRefusalCode::AppDenied)
    );
    lease::for_home(&home.0).set_kill_switch_ready(true);

    // Revoking the app while the Lease card is open refuses granting the lease fail-closed.
    AllowlistStore::with_lock(&home.0, |s| s.revoke("com.apple.TextEdit", 2_000)).unwrap();
    let rev_err = core
        .handle(Request::Answer {
            item: card_id,
            answer: Answer::AllowOnce,
            confirmed: true,
        })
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
}
