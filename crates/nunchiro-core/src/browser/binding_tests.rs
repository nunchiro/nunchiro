//! Tests for Named Bot Profile bindings, normalized host allowlists, monotonic epochs,
//! revocation queue-drop/wake, and `life.reach` default-on with `"off"` rollback.
use super::*;
use crate::api::{AgentKind, LifetimePatch, Request, StartSession};
use crate::caps::{ProfileKey, REACH_KEY, Reach, WebReach, reach_enabled};
use crate::sessions::Sessions;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

fn scratch(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-bot-profile-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn save_features(core: &mut Sessions, features: Vec<(&str, Value)>) -> Result<(), String> {
    let map: BTreeMap<String, Value> = features
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some(map),
            ..Default::default()
        },
    })
    .map(|_| ())
}

fn seed_sealed_with_profiles(core: &mut Sessions) {
    save_features(
        core,
        vec![
            (AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED)),
            (
                PROFILES_KEY,
                json!({
                    "default": "default",
                    "list": [
                        {"id": "default", "name": "Built-in"},
                        {"id": "errand", "name": "Errand", "hosts": ["Example.COM.", "api.service.test"]},
                        {"id": "work", "name": "Work", "hosts": ["github.com"]}
                    ]
                }),
            ),
        ],
    )
    .unwrap();
}

#[test]
fn life_reach_is_off_by_default_and_turns_on_explicitly() {
    let home = scratch("reach-default");
    let proj = scratch("reach-proj");
    let mut core = Sessions::open(&home).unwrap();

    // Absent key defaults to "off"; the owner turns reach on explicitly.
    assert!(!core.reach_enabled());
    assert!(!reach_enabled(&BTreeMap::new()));
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some([(REACH_KEY.to_string(), json!("on"))].into()),
            ..Default::default()
        },
    })
    .unwrap();
    assert!(core.reach_enabled());

    let mut launch = core.launch(StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: proj.clone(),
        worktree: false,
        label: "default-on".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    });
    launch.cwd = proj.clone();
    launch.set_test_no_mcp(true);
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    // Explicit `"off"` rolls back Reach cleanly.
    save_features(&mut core, vec![(REACH_KEY, json!("off"))]).unwrap();
    assert!(!core.reach_enabled());
    assert_eq!(core.derive_start_reach(&launch, None).unwrap(), None);

    // Clearing to null restores the default (`"off"`).
    save_features(&mut core, vec![(REACH_KEY, Value::Null)]).unwrap();
    assert!(!core.reach_enabled());
    assert_eq!(core.derive_start_reach(&launch, None).unwrap(), None);
}

#[test]
fn session_cannot_write_bot_profiles() {
    let home = scratch("session-write");
    let mut core = Sessions::open(&home).unwrap();
    seed_sealed_with_profiles(&mut core);

    let caller = crate::grants::Caller {
        id: "s-agent-1".into(),
        project: home.clone(),
    };

    for (key, val) in [
        (BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "errand"}})),
        (BOT_PROFILE_EPOCH_KEY, json!(99)),
        (
            PROFILES_KEY,
            json!({"default": "default", "list": [{"id": "errand", "name": "Errand", "hosts": ["evil.test"]}]}),
        ),
    ] {
        let patch = LifetimePatch {
            features: Some([(key.to_string(), val)].into()),
            ..Default::default()
        };
        let req = Request::QuitSettings {
            patch: patch.clone(),
        };
        assert_eq!(
            core.check_agent(&caller, &req),
            Err("operation not granted".into()),
            "session caller must not write {key}"
        );
        assert!(
            crate::machines::settings::check_quit_patch(&patch).is_err(),
            "remote machine caller must not write {key}"
        );
    }

    // Even the owner window cannot directly write the core-managed epoch counter.
    let err = save_features(&mut core, vec![(BOT_PROFILE_EPOCH_KEY, json!(42))]).unwrap_err();
    assert!(err.contains(BOT_PROFILE_EPOCH_KEY), "{err}");
}

#[test]
fn bot_profile_binding_refused_while_agent_default_built_in() {
    let home = scratch("builtin-refusal");
    let mut core = Sessions::open(&home).unwrap();

    // Seed profiles while browser.agent_default is explicitly "built-in".
    save_features(
        &mut core,
        vec![
            (AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN)),
            (
                PROFILES_KEY,
                json!({
                    "default": "default",
                    "list": [
                        {"id": "default", "name": "Built-in"},
                        {"id": "errand", "name": "Errand", "hosts": ["example.com"]}
                    ]
                }),
            ),
        ],
    )
    .unwrap();

    let err = save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-a": {"profile_id": "errand"}}))],
    )
    .unwrap_err();
    assert!(
        err.contains("built-in"),
        "binding must be refused while agent_default is built-in: {err}"
    );

    // Also refused when agent_default is sealed but profile targets built-in or owner store.
    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED))],
    )
    .unwrap();
    for forbidden in ["default", "you", "missing-profile"] {
        let e = save_features(
            &mut core,
            vec![(
                BOT_PROFILES_KEY,
                json!({"bot-a": {"profile_id": forbidden}}),
            )],
        )
        .unwrap_err();
        assert!(
            e.contains("built-in") || e.contains("owner") || e.contains("unknown"),
            "{forbidden}: {e}"
        );
    }
}

#[test]
fn host_allowlist_normalization_and_validation() {
    assert_eq!(normalize_host("Example.COM.").unwrap(), "example.com");
    assert_eq!(
        normalize_host("sub.example.co.uk").unwrap(),
        "sub.example.co.uk"
    );
    assert_eq!(normalize_host("localhost").unwrap(), "localhost");
    assert_eq!(normalize_host("127.0.0.1").unwrap(), "127.0.0.1");
    assert_eq!(normalize_host("::1").unwrap(), "[::1]");
    assert_eq!(
        normalize_host("[2001:db8:0:0::1]").unwrap(),
        "[2001:db8::1]"
    );
    assert_eq!(
        normalize_host("xn--bcher-kva.example").unwrap(),
        "xn--bcher-kva.example"
    );

    for bad in [
        "",
        "*.example.com",
        "https://example.com",
        "example.com/path",
        "example.com:443",
        "user@example.com",
        "example.com?x=1",
        "example.com#frag",
        "bücher.example",
        "com",
        ".example.com",
        "example..com",
        "-bad.example.com",
        "bad-.example.com",
        "127.1",
        "127.0.0.1.",
        "example.com ",
        "1.2.3.4.5",
    ] {
        assert!(
            normalize_host(bad).is_err(),
            "expected rejection for {bad:?}"
        );
    }
}

#[test]
fn epoch_monotonic_across_rebind_unbind_restart_and_rollback() {
    let home = scratch("epoch-mono");
    let mut core = Sessions::open(&home).unwrap();
    seed_sealed_with_profiles(&mut core);

    // Bind bot-1 -> errand: epoch becomes 1.
    save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "errand"}}))],
    )
    .unwrap();
    let r1 = active_bot_profile_ref(&core.settings_features_for_test(), "bot-1").unwrap();
    assert_eq!(r1.id, "errand");
    assert_eq!(r1.epoch, 1);
    assert_eq!(r1.hosts, vec!["example.com", "api.service.test"]);

    // Removing a profile while a bot is still bound to it is refused fail-closed.
    let del_err = save_features(
        &mut core,
        vec![(
            PROFILES_KEY,
            json!({"default": "default", "list": [{"id": "default", "name": "Built-in"}, {"id": "work", "name": "Work"}]}),
        )],
    )
    .unwrap_err();
    assert!(del_err.contains("bound to bot"), "{del_err}");

    // Rebind bot-1 -> work: epoch becomes 2.
    save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "work"}}))],
    )
    .unwrap();
    let r2 = active_bot_profile_ref(&core.settings_features_for_test(), "bot-1").unwrap();
    assert_eq!(r2.id, "work");
    assert_eq!(r2.epoch, 2);

    // Unbind bot-1: epoch counter advances to 3 and persists across restart.
    save_features(&mut core, vec![(BOT_PROFILES_KEY, json!({}))]).unwrap();
    assert!(active_bot_profile_ref(&core.settings_features_for_test(), "bot-1").is_none());
    assert_eq!(current_epoch(&core.settings_features_for_test()), 3);

    // Reopen core from disk and rebind bot-1 -> errand: epoch becomes 4 (never reuses 1..3).
    drop(core);
    let mut core2 = Sessions::open(&home).unwrap();
    save_features(
        &mut core2,
        vec![(BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "errand"}}))],
    )
    .unwrap();
    let r4 = active_bot_profile_ref(&core2.settings_features_for_test(), "bot-1").unwrap();
    assert_eq!(r4.epoch, 4);

    // Roll back agent_default -> built-in: binding immediately inactive, epoch counter -> 5.
    save_features(
        &mut core2,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    )
    .unwrap();
    assert!(active_bot_profile_ref(&core2.settings_features_for_test(), "bot-1").is_none());
    assert_eq!(current_epoch(&core2.settings_features_for_test()), 5);

    // Re-sealing advances surviving binding to fresh epoch 6 (pre-rollback epoch 4 never revives).
    save_features(
        &mut core2,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED))],
    )
    .unwrap();
    let r6 = active_bot_profile_ref(&core2.settings_features_for_test(), "bot-1").unwrap();
    assert_eq!(r6.epoch, 6);
}

#[test]
fn revoking_binding_increments_epoch_closes_views_and_drops_queued_verbs() {
    let home = scratch("revoke-queue");
    let home_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(&home_dir).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    seed_sealed_with_profiles(&mut core);

    save_features(
        &mut core,
        vec![(
            BOT_PROFILES_KEY,
            json!({"bot-errand": {"profile_id": "errand"}}),
        )],
    )
    .unwrap();
    let active = active_bot_profile_ref(&core.settings_features_for_test(), "bot-errand").unwrap();
    assert_eq!(active.epoch, 1);

    // Seed a live Home bot session started under epoch 1.
    let mut meta = crate::sessions::tests_seed_meta(
        "seat-errand-1",
        AgentKind::Claude,
        &home_dir,
        true,
        false,
        Some(Reach {
            private: true,
            web: WebReach::Named(ProfileKey::from_id("errand")),
            hands: false,
        }),
    );
    meta.teammate = Some("bot-errand".into());
    meta.browser_epoch = Some(1);
    core.insert_test_entry(meta);

    // Dispatch resolves the active ProfileRef while binding matches epoch 1.
    let resolved = core
        .resolve_browser_dispatch("seat-errand-1")
        .unwrap()
        .unwrap();
    assert_eq!(resolved, active);

    // Attach fake app and queue a browser verb for seat-errand-1 (hold it in queue by not polling yet).
    assert!(next(&home, Duration::ZERO).is_none());
    let home_bg = home.clone();
    let prof_bg = resolved.clone();
    let waiter = thread::spawn(move || {
        run_with_profile(
            &home_bg,
            "seat-errand-1",
            Verb::Goto {
                url: "https://example.com".into(),
            },
            Some(prof_bg),
            Duration::from_secs(5),
        )
    });
    // Wait until the job sits in the broker queue.
    let started = Instant::now();
    while broker(&home).state.lock().unwrap().queue.is_empty() {
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "timed out waiting for queued browser job"
        );
        thread::sleep(Duration::from_millis(5));
    }

    // Start a long-poll `next` in the background; revoking must wake it immediately to sync/close views.
    let poll_home = home.clone();
    let poll_start = Instant::now();
    // Wait for `next` to take the job? No — test a queued verb dropped before `next` runs,
    // AND verify `binding_gen` wakes a subsequent `next` immediately!
    // Revoke the binding via QuitSettings.
    save_features(&mut core, vec![(BOT_PROFILES_KEY, json!({}))]).unwrap();

    // Epoch incremented monotonically.
    assert_eq!(current_epoch(&core.settings_features_for_test()), 2);

    // Queued verb was dropped immediately with `profile_revoked:`.
    let dropped_err = waiter.join().unwrap().unwrap_err();
    assert!(
        dropped_err.starts_with(PROFILE_REVOKED_PREFIX),
        "queued verb must fail with profile_revoked:, got {dropped_err}"
    );

    // `next` wakes immediately with None (signalling app to close revoked views).
    let polled = next(&poll_home, Duration::from_secs(3));
    assert!(polled.is_none());
    assert!(
        poll_start.elapsed() < Duration::from_secs(1),
        "browser_next must wake promptly on binding revocation"
    );

    // Running session with old browser_epoch=1 is refused on subsequent dispatch.
    let err = core.resolve_browser_dispatch("seat-errand-1").unwrap_err();
    assert!(err.starts_with(PROFILE_REVOKED_PREFIX), "{err}");
}

#[test]
fn bound_home_bot_derives_named_reach_and_unbound_stays_none() {
    let home = scratch("home-bot-reach");
    let home_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(&home_dir).unwrap();
    crate::extensions::mcp_add_scoped(&home, "home-mail", &["/bin/true".into()], None, true)
        .unwrap();
    let mut core = Sessions::open(&home).unwrap();
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some([(REACH_KEY.to_string(), json!("on"))].into()),
            ..Default::default()
        },
    })
    .unwrap();
    seed_sealed_with_profiles(&mut core);
    save_features(
        &mut core,
        vec![(
            BOT_PROFILES_KEY,
            json!({"bot-bound": {"profile_id": "errand"}}),
        )],
    )
    .unwrap();

    let mk = |bot_id: &str| {
        let mut launch = core
            .launch(StartSession {
                account: None,
                kind: AgentKind::Claude,
                project: home_dir.clone(),
                worktree: false,
                label: bot_id.into(),
                args: vec![],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .for_teammate(bot_id);
        launch.cwd = home_dir.clone();
        launch.set_test_home_lock(true);
        launch
    };

    let bound_launch = mk("bot-bound");
    let bound_reach = core
        .derive_start_reach(&bound_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        bound_reach,
        Reach {
            private: true,
            web: WebReach::Named(ProfileKey::from_id("errand")),
            hands: false,
        }
    );

    let unbound_launch = mk("bot-unbound");
    let unbound_reach = core
        .derive_start_reach(&unbound_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        unbound_reach,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );
}
