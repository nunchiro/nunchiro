use super::*;
use crate::outbox::effect::EffectState;

#[test]
fn ambiguous_shortcut_stderr_with_hash_mismatch_stays_unknown_without_revoking_pin() {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-hands-unit-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sha = "e".repeat(64);
    shortcuts::ShortcutStore::with_lock(&dir, |s| s.allow("Deploy", &sha, 1_000)).unwrap();
    let args = json!({"name": "Deploy", "content_sha256": sha});
    let staged = stage_effect_only(&dir, "shortcut_run", &args, 2_000).unwrap();
    approve_and_ready_effect_for_test(&dir, &staged.effect_id, 2_100).unwrap();
    let claim_at = 2_100 + crate::outbox::UNDO_MS + 10;
    EffectStore::with_lock(&dir, |s| {
        s.claim_for_dispatch(&staged.effect_id, &staged.binding_hash, 1, claim_at)
            .map(|_| ())
    })
    .unwrap();
    let err = finish_effect_outcome(
        &dir,
        &staged.effect_id,
        "shortcut_run",
        &args,
        true,
        Err("shortcut_run_ambiguous: failed after start (exit 1): shortcut_hash_mismatch".into()),
        Some(claim_at + 10),
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::EffectBlocked)
    );
    assert!(matches!(
        EffectStore::open(&dir)
            .unwrap()
            .get(&staged.effect_id)
            .map(|r| &r.state),
        Some(EffectState::Unknown { .. })
    ));
    assert!(
        shortcuts::ShortcutStore::with_lock(&dir, |s| s.verify_pinned("Deploy", &sha)).is_ok(),
        "post-start shortcut stderr must not revoke the owner pin"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

struct NoopOutbox;

impl OutboxBridge for NoopOutbox {
    fn with_stage_tx<T>(
        &self,
        _f: impl FnOnce(&mut dyn OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        Err("unused in verb test".into())
    }
    fn spend_card(&self, _effect_id: &str, _op: &str, _args_hash: &str) -> Result<String, String> {
        Err("unused in verb test".into())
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

fn session_caller(hands: bool) -> HandsCaller {
    HandsCaller {
        owner: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some("sess-1".into()),
        reach: Some(Reach {
            private: false,
            web: crate::caps::WebReach::None,
            hands,
        }),
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
    }
}

#[test]
fn app_allowlist_and_closed_verbs_enforce_denylist_team_id_reach_and_broker_roundtrip() {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-hands-verbs-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let owner = owner_caller();

    // 1. Hard-denied apps cannot be allowlisted or targeted.
    for denied in [
        ("dev.nunchiro.app", "3HTF267XHK"),
        ("dev.nunchiro.app.hands", "3HTF267XHK"),
        ("com.apple.Terminal", "APPLE"),
        ("com.apple.Passwords", "APPLE"),
        ("com.1password.1password", "2BUA8C4S2C"),
        ("com.apple.keychainaccess", "APPLE"),
        ("com.apple.systempreferences", "APPLE"),
        ("com.apple.SecurityAgent", "APPLE"),
        ("io.tailscale.ipn.macsys", "W5364U7YZB"),
    ] {
        let err = handle_request(
            &dir,
            &owner,
            HandsReq::AppAllow {
                bundle_id: denied.0.into(),
                team_id: denied.1.into(),
                electron: false,
                allow_browser: true,
            },
            &NoopOutbox,
        )
        .unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::AppDenied),
            "expected AppDenied for {}, got: {err}",
            denied.0
        );
    }

    // 2. Empty or wildcard team_id is refused.
    for bad_team in ["", "*", "abc", "123456789*"] {
        let err = handle_request(
            &dir,
            &owner,
            HandsReq::AppAllow {
                bundle_id: "com.apple.TextEdit".into(),
                team_id: bad_team.into(),
                electron: false,
                allow_browser: false,
            },
            &NoopOutbox,
        )
        .unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::AppNotAllowed),
            "bad team `{bad_team}` must be refused, got: {err}"
        );
    }

    // 3. Personal browser fails closed without allow_browser=true.
    let browser_err = handle_request(
        &dir,
        &owner,
        HandsReq::AppAllow {
            bundle_id: "com.apple.Safari".into(),
            team_id: "APPLE".into(),
            electron: false,
            allow_browser: false,
        },
        &NoopOutbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&browser_err),
        Some(HandsRefusalCode::AppNotAllowed)
    );

    // 4. Valid (bundle_id, team_id) allowlist add, list, capabilities, and revoke.
    handle_request(
        &dir,
        &owner,
        HandsReq::AppAllow {
            bundle_id: "com.apple.TextEdit".into(),
            team_id: "APPLE".into(),
            electron: false,
            allow_browser: false,
        },
        &NoopOutbox,
    )
    .unwrap();
    let list_reply = handle_request(&dir, &owner, HandsReq::AppAllowlist, &NoopOutbox).unwrap();
    match list_reply {
        HandsReply::AppAllowlist { entries } => assert_eq!(entries.len(), 1),
        other => panic!("expected AppAllowlist, got {other:?}"),
    }

    // 5. Screenshot verb returns honest pixel_witness_unavailable handoff stub.
    let shot = handle_request(
        &dir,
        &owner,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Screenshot {
                window: "Untitled".into(),
            },
        },
        &NoopOutbox,
    )
    .unwrap();
    match shot {
        HandsReply::VerbResult { verb, data } => {
            assert_eq!(verb, "screenshot");
            assert_eq!(data["handoff"], json!(true));
            assert_eq!(data["reason"], json!("pixel_witness_unavailable"));
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }

    // 6. Session caller without `reach.hands == true` is refused; with `reach.hands == true` allowed.
    let no_hands = session_caller(false);
    let reach_err = handle_request(
        &dir,
        &no_hands,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Handoff {
                reason: "done".into(),
            },
        },
        &NoopOutbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&reach_err),
        Some(HandsRefusalCode::ReachDenied)
    );
    let with_hands = session_caller(true);
    let handoff_ok = handle_request(
        &dir,
        &with_hands,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Handoff {
                reason: "done".into(),
            },
        },
        &NoopOutbox,
    )
    .unwrap();
    assert!(matches!(handoff_ok, HandsReply::VerbResult { .. }));

    // 7. Broker round-trip: `Apps` post-filters hard-denied / non-allowlisted apps even if helper returns them,
    //    and `Press` carries verified (expected_bundle_id, expected_team_id) and relays `ref_stale`.
    let b = broker::for_home(&dir);
    let b_helper = b.clone();
    let helper_thread = std::thread::spawn(move || {
        // Job 1: Apps (simulate a buggy helper returning both allowed TextEdit and denied Terminal).
        let j1 = b_helper
            .next(
                Some("0.1.0".into()),
                vec!["accessibility".into()],
                Duration::from_secs(3),
            )
            .expect("expected apps job");
        assert_eq!(j1.op, "hands_verb");
        b_helper
            .done(
                j1.id,
                Ok(json!({
                    "apps": [
                        {"bundle_id": "com.apple.TextEdit", "is_apple_platform": true, "name": "TextEdit"},
                        {"bundle_id": "com.apple.Terminal", "is_apple_platform": true, "name": "Terminal"},
                        {"bundle_id": "com.unknown.App", "team_id": "1234567890", "name": "Unknown"}
                    ]
                })),
            )
            .unwrap();
        // Job 2: Press -> returns ref_stale handoff.
        let j2 = b_helper
            .next(
                Some("0.1.0".into()),
                vec!["accessibility".into()],
                Duration::from_secs(3),
            )
            .expect("expected press job");
        assert_eq!(j2.args["expected_bundle_id"], json!("com.apple.TextEdit"));
        assert_eq!(j2.args["expected_team_id"], json!("APPLE"));
        b_helper
            .done(
                j2.id,
                Ok(json!({"handoff": true, "reason": "ref_stale", "index": 0})),
            )
            .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    let apps_reply = handle_request(
        &dir,
        &with_hands,
        HandsReq::Verb {
            target: None,
            snapshot_id: None,
            verb: HandVerb::Apps,
        },
        &NoopOutbox,
    )
    .unwrap();
    match apps_reply {
        HandsReply::VerbResult { verb, data } => {
            assert_eq!(verb, "apps");
            let list = data["apps"].as_array().unwrap();
            assert_eq!(
                list.len(),
                1,
                "only allowlisted TextEdit may survive post-filter: {list:?}"
            );
            assert_eq!(list[0]["bundle_id"], json!("com.apple.TextEdit"));
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }

    let press_reply = handle_request(
        &dir,
        &with_hands,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-stale".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &NoopOutbox,
    )
    .unwrap();
    match press_reply {
        HandsReply::VerbResult { verb, data } => {
            assert_eq!(verb, "press");
            assert_eq!(data["reason"], json!("ref_stale"));
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }
    helper_thread.join().unwrap();

    // 8. Revoking TextEdit immediately refuses subsequent verbs.
    handle_request(
        &dir,
        &owner,
        HandsReq::AppRevoke {
            bundle_id: "com.apple.TextEdit".into(),
        },
        &NoopOutbox,
    )
    .unwrap();
    let revoked_err = handle_request(
        &dir,
        &with_hands,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Windows {
                app: "com.apple.TextEdit".into(),
            },
        },
        &NoopOutbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&revoked_err),
        Some(HandsRefusalCode::AppNotAllowed)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
