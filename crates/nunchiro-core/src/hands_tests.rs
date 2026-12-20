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
    fn ask_hands_step(
        &self,
        ask: crate::queue::OwnerAsk,
        _step: step::NewStep,
    ) -> Result<String, String> {
        self.ask_hands_card(ask)
    }
    fn ask_hands_card(&self, _ask: crate::queue::OwnerAsk) -> Result<String, String> {
        Err("unused in verb test".into())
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
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    }
}

fn session_caller(hands: bool) -> HandsCaller {
    HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some("sess-1".into()),
        reach: Some(Reach {
            private: false,
            web: crate::caps::WebReach::None,
            hands,
        }),
        door: if hands {
            HandsDoor::ByReach { private: false }
        } else {
            HandsDoor::Closed
        },
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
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
    let owner = HandsCaller {
        owner_window: true,
        ..owner_caller()
    };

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

    // 6b. An agent session with `reach.hands == true` is refused on ALL mutating verbs
    //     (`Press`, `SetValue`, `Select`, `Menu`, `Scroll`) until interactive leases & kill-switch land.
    for mutating in [
        HandVerb::Press { index: 0 },
        HandVerb::SetValue {
            index: 0,
            text: "hi".into(),
        },
        HandVerb::Select {
            index: 0,
            option: "UTF-8".into(),
        },
        HandVerb::Menu {
            path: vec!["File".into(), "New".into()],
        },
        HandVerb::Scroll { down: true },
    ] {
        let err = handle_request(
            &dir,
            &with_hands,
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: Some("snap-1".into()),
                verb: mutating.clone(),
            },
            &NoopOutbox,
        )
        .unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::AppDenied),
            "mutating verb {mutating:?} must be owner-only for agent session, got: {err}"
        );
    }

    // 6c. Press, SetValue, and Select require a non-empty snapshot_id even for owner.
    for (verb, bad_snap) in [
        (HandVerb::Press { index: 0 }, None),
        (
            HandVerb::SetValue {
                index: 0,
                text: "a".into(),
            },
            Some(String::new()),
        ),
        (
            HandVerb::Select {
                index: 0,
                option: "b".into(),
            },
            Some("   ".into()),
        ),
    ] {
        let err = handle_request(
            &dir,
            &owner,
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: bad_snap,
                verb: verb.clone(),
            },
            &NoopOutbox,
        )
        .unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::UnsupportedOp),
            "missing/empty snapshot_id on {verb:?} must be refused, got: {err}"
        );
    }

    // 7. Broker round-trip: `Apps` post-filters hard-denied / non-allowlisted apps even if helper returns them,
    //    `Windows` / `Snapshot` work for `reach.hands` agent sessions and carry `caller_key`,
    //    and owner `Press` carries verified (expected_bundle_id, expected_team_id, caller_key) and relays `ref_stale`.
    let b = broker::for_home(&dir);
    let b_helper = b.clone();
    let helper_thread = std::thread::spawn(move || {
        // Job 1: Apps (simulate a buggy helper returning both allowed TextEdit and denied Terminal).
        // Job 1: Owner Apps -> returns 1 allowlisted + 1 hard-denied + 1 non-allowlisted; core MUST filter!
        let j1 = b_helper
            .next_with_protocol(
                Some("0.3.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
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
        // Job 2: Windows from `with_hands` agent session -> verifies caller_key propagation & v3 protocol.
        let j2 = b_helper
            .next_with_protocol(
                Some("0.3.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected windows job");
        assert_eq!(j2.args["expected_bundle_id"], json!("com.apple.TextEdit"));
        assert_eq!(j2.args["expected_team_id"], json!("APPLE"));
        assert_eq!(j2.args["caller_key"], json!("sess-1"));
        b_helper
            .done(
                j2.id,
                Ok(json!({"bundle_id": "com.apple.TextEdit", "windows": []})),
            )
            .unwrap();
        // Job 3: Snapshot from `with_hands` agent session -> allowed read-only verb (v3).
        let j3 = b_helper
            .next_with_protocol(
                Some("0.3.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(3),
            )
            .expect("expected snapshot job");
        assert_eq!(j3.args["caller_key"], json!("sess-1"));
        b_helper
            .done(
                j3.id,
                Ok(json!({"snapshot_id": "snap-agent-1", "elements": []})),
            )
            .unwrap();
    });
    assert!(b.wait_until_attached(Duration::from_secs(2)));

    // Unleased session Apps returns empty without hitting helper; owner Apps lists allowlisted apps.
    let unleased_apps = handle_request(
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
    match unleased_apps {
        HandsReply::VerbResult { verb, data } => {
            assert_eq!(verb, "apps");
            assert_eq!(data["apps"], json!([]));
        }
        other => panic!("expected VerbResult, got {other:?}"),
    }

    let apps_reply = handle_request(
        &dir,
        &owner,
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

    lease::for_home(&dir).set_kill_switch_ready(true);
    let lease_now = crate::queue::now_ms();
    lease::for_home(&dir)
        .grant("sess-1", "com.apple.TextEdit", "APPLE", lease_now)
        .unwrap();

    let win_reply = handle_request(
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
    .unwrap();
    assert!(matches!(win_reply, HandsReply::VerbResult { ref verb, .. } if verb == "windows"));

    let snap_reply = handle_request(
        &dir,
        &with_hands,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: HandVerb::Snapshot {
                window: String::new(),
                tree: false,
            },
        },
        &NoopOutbox,
    )
    .unwrap();
    assert!(matches!(snap_reply, HandsReply::VerbResult { ref verb, .. } if verb == "snapshot"));
    // Session reads cost 0 lease ops.
    assert_eq!(
        lease::for_home(&dir).list(Some("sess-1"), crate::queue::now_ms())[0].ops_left,
        lease::LEASE_OPS
    );

    // Sessionless owner mutating Press is refused fail-closed (single pipeline requires session).
    let owner_press_err = handle_request(
        &dir,
        &owner,
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: Some("snap-stale".into()),
            verb: HandVerb::Press { index: 0 },
        },
        &NoopOutbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&owner_press_err),
        Some(HandsRefusalCode::PermissionDenied)
    );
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

#[test]
fn allowlist_store_revokes_all_duplicates_dedups_on_allow_and_enforces_file_hardening() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!(
        "nunchiro-hands-allowlist-hard-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(allowlist::APPS_FILE);

    // 1. Seed a file with two case-differing duplicate entries (`0o600`): revoke() must revoke ALL matches.
    let dup_json = serde_json::json!({
        "version": allowlist::APPS_VERSION,
        "entries": [
            {"bundle_id": "com.apple.TextEdit", "team_id": "APPLE", "electron": false, "allow_browser": false, "added_at_ms": 1, "revoked": false},
            {"bundle_id": "COM.APPLE.TEXTEDIT", "team_id": "APPLE", "electron": false, "allow_browser": false, "added_at_ms": 2, "revoked": false}
        ]
    });
    crate::store::atomic_write(&path, &serde_json::to_vec_pretty(&dup_json).unwrap()).unwrap();
    allowlist::AllowlistStore::with_lock(&dir, |store| {
        assert!(store.revoke("com.apple.textedit", 100)?);
        assert!(store.entries().iter().all(|e| e.revoked));
        assert!(store.lookup_active("com.apple.TextEdit").is_err());
        // allow() collapses all case-insensitive duplicates into a single fresh entry.
        store.allow("com.apple.TextEdit", "APPLE", false, false, 200)?;
        assert_eq!(store.entries().len(), 1);
        assert!(store.lookup_active("com.apple.TextEdit").is_ok());
        Ok(())
    })
    .unwrap();

    // 2. Group/world readable permissions (`0o644`) fail closed on open.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let perm_err = allowlist::AllowlistStore::open(&dir)
        .err()
        .expect("0o644 allowlist must fail closed");
    assert_eq!(
        HandsRefusalCode::parse(&perm_err),
        Some(HandsRefusalCode::EffectBlocked)
    );
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

    // 3. Hardlinked `hands-apps.json` (`nlink > 1`) fails closed on open.
    let hardlink = dir.join("hands-apps-hardlink.json");
    std::fs::hard_link(&path, &hardlink).unwrap();
    let link_err = allowlist::AllowlistStore::open(&dir)
        .err()
        .expect("hardlinked allowlist must fail closed");
    assert_eq!(
        HandsRefusalCode::parse(&link_err),
        Some(HandsRefusalCode::EffectBlocked)
    );
    std::fs::remove_file(&hardlink).unwrap();

    // 4. Symlinked home dir fails closed.
    let sym_home = dir.join("sym-home");
    std::os::unix::fs::symlink(&dir, &sym_home).unwrap();
    let sym_err = allowlist::AllowlistStore::with_lock(&sym_home, |_| Ok(()))
        .expect_err("symlinked home dir must fail closed");
    assert_eq!(
        HandsRefusalCode::parse(&sym_err),
        Some(HandsRefusalCode::EffectBlocked)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn private_reach_refusal_has_recovery_hint_and_explicit_bot_grant_enables_layer1() {
    use crate::caps::WebReach;
    let err = check_private_reach(Some(Reach {
        private: false,
        web: WebReach::None,
        hands: false,
    }))
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::ReachDenied)
    );
    assert!(
        err.contains("Private Reach") && err.contains("Bots"),
        "refusal must include actionable recovery hint: {err}"
    );

    let dir = std::env::temp_dir().join(format!(
        "nunchiro-chief-private-reach-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    let home_dir = dir.join("home");
    std::fs::create_dir_all(&home_dir).unwrap();
    let mut core = crate::sessions::Sessions::open(&dir).unwrap();
    let features: std::collections::BTreeMap<String, serde_json::Value> = [
        (crate::caps::REACH_KEY.into(), json!("on")),
        (crate::home_lock::CONNECTORS_OFF_KEY.into(), json!(true)),
    ]
    .into();
    core.handle(crate::api::Request::QuitSettings {
        patch: crate::api::LifetimePatch {
            features: Some(features),
            ..Default::default()
        },
    })
    .unwrap();

    let mk_chief_launch = |core: &crate::sessions::Sessions, bot_id: &str| {
        let mut launch = core
            .launch(crate::api::StartSession {
                permission_mode: None,
                account: None,
                kind: crate::api::AgentKind::Claude,
                project: home_dir.clone(),
                worktree: false,
                label: "Chief".into(),
                args: vec![],
                model: None,
                effort: None,
                resume: None,
            })
            .for_teammate(bot_id);
        launch.cwd = home_dir.clone();
        launch.set_test_home_lock(true);
        launch
    };

    // 1. Fail-closed default: manually created Chief with no reach.json and connectors off gets private=false.
    let default_reach = core
        .derive_start_reach(&mk_chief_launch(&core, "chief-1"), None)
        .unwrap()
        .unwrap();
    assert!(
        !default_reach.private,
        "default Chief without reach.json must stay fail-closed"
    );
    assert!(check_private_reach(Some(default_reach)).is_err());

    // 2. Explicit owner opt-in via team::reach::save grants private=true (and never Sealed open web).
    crate::team::reach::save(
        &dir,
        "chief-1",
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        },
    )
    .unwrap();
    let granted_reach = core
        .derive_start_reach(&mk_chief_launch(&core, "chief-1"), None)
        .unwrap()
        .unwrap();
    assert!(
        granted_reach.private,
        "explicit private Reach grant must yield private=true even when Home connectors are off: {granted_reach:?}"
    );
    assert_ne!(
        granted_reach.web,
        WebReach::Sealed,
        "private seat must never receive Sealed open web"
    );
    assert!(check_private_reach(Some(granted_reach)).is_ok());

    let _ = std::fs::remove_dir_all(&dir);
}
