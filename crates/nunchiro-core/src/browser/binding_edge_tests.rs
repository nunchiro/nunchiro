//! Security and usability regression tests for truthful MCP reach derivation, combined reseal patches,
//! fail-closed Named dispatch, handoff/restart preservation, dedicated profile isolation, and host normalization.
use super::*;
use crate::api::{AgentKind, LifetimePatch, Request, StartSession};
use crate::caps::{ProfileKey, Reach, WebReach};
use crate::sessions::Sessions;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-bot-edge-{tag}-{}-{n}",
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
                        {"id": "errand", "name": "Errand", "hosts": ["example.com"]},
                        {"id": "work", "name": "Work", "hosts": ["github.com"]}
                    ]
                }),
            ),
        ],
    )
    .unwrap();
}

fn mk_start(dir: &std::path::Path, kind: AgentKind) -> StartSession {
    StartSession {
        account: None,
        kind,
        project: dir.to_path_buf(),
        worktree: false,
        label: "test".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
    }
}

#[test]
fn ordinary_project_session_without_mcp_gets_sealed_browser() {
    let home = scratch("ordinary-no-mcp");
    let proj = scratch("ordinary-proj");
    let fake_user = scratch("ordinary-user");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    // home_only MCPs never mount in project seats.
    crate::extensions::mcp_add_scoped(&home, "home-mail", &["/bin/true".into()], None, true)
        .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );
}

#[test]
fn project_session_with_mounted_mcp_gets_private_and_web_none() {
    let home = scratch("proj-mcp");
    let proj = scratch("proj-mcp-dir");
    let fake_user = scratch("proj-mcp-user");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    crate::extensions::mcp_add(&home, "proj-srv", &["/bin/true".into()], Some(&proj)).unwrap();
    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // --no-mcp drops owner MCP and yields Sealed open web.
    launch.set_test_no_mcp(true);
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    // User-level ~/.claude.json server marks Claude private, not Codex.
    crate::extensions::mcp_remove(&home, "proj-srv").unwrap();
    fs::write(
        fake_user.join(".claude.json"),
        r#"{"mcpServers":{"personal":{"command":"/bin/true"}}}"#,
    )
    .unwrap();
    let mut claude = core.launch(mk_start(&proj, AgentKind::Claude));
    claude.cwd = proj.clone();
    claude.set_test_project(proj.clone());
    assert_eq!(
        core.derive_start_reach(&claude, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );
    let mut codex = core.launch(mk_start(&proj, AgentKind::Codex));
    codex.cwd = proj.clone();
    codex.set_test_project(proj.clone());
    assert_eq!(
        core.derive_start_reach(&codex, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );
}

#[test]
fn existing_named_default_profile_kept_for_non_private_project_seat() {
    let home = scratch("named-default");
    let proj = scratch("named-default-dir");
    let fake_user = scratch("named-default-user");
    let mut core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    save_features(
        &mut core,
        vec![
            (AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED)),
            (
                PROFILES_KEY,
                json!({
                    "default": "work",
                    "list": [
                        {"id": "default", "name": "Built-in"},
                        {"id": "work", "name": "Work", "hosts": ["github.com"]}
                    ]
                }),
            ),
        ],
    )
    .unwrap();

    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.set_test_id("seat-named-def");
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    let reach = core.derive_start_reach(&launch, None).unwrap().unwrap();
    assert_eq!(
        reach,
        Reach {
            private: false,
            web: WebReach::Named(ProfileKey::from_id("work")),
            hands: false,
        }
    );

    let meta = crate::sessions::tests_seed_meta(
        "seat-named-def",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(reach),
    );
    core.insert_test_entry(meta);
    assert_eq!(
        core.resolve_browser_dispatch("seat-named-def").unwrap(),
        None
    );

    // Private project seat does NOT inherit global named default.
    crate::extensions::mcp_add(&home, "priv-srv", &["/bin/true".into()], Some(&proj)).unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap().unwrap(),
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );
}

#[test]
fn combined_reseal_and_bot_profiles_patch_never_revives_pre_rollback_epoch() {
    let home = scratch("combined-reseal");
    let mut core = Sessions::open(&home).unwrap();
    seed_sealed_with_profiles(&mut core);

    save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-a": {"profile_id": "errand"}}))],
    )
    .unwrap();
    assert_eq!(
        active_bot_profile_ref(&core.settings_features_for_test(), "bot-a")
            .unwrap()
            .epoch,
        1
    );

    save_features(
        &mut core,
        vec![(AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_BUILT_IN))],
    )
    .unwrap();
    assert_eq!(current_epoch(&core.settings_features_for_test()), 2);

    save_features(
        &mut core,
        vec![
            (AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED)),
            (
                BOT_PROFILES_KEY,
                json!({
                    "bot-a": {"profile_id": "errand"},
                    "bot-b": {"profile_id": "work"}
                }),
            ),
        ],
    )
    .unwrap();
    let after_a = active_bot_profile_ref(&core.settings_features_for_test(), "bot-a").unwrap();
    let after_b = active_bot_profile_ref(&core.settings_features_for_test(), "bot-b").unwrap();
    assert!(after_a.epoch > 2, "got {}", after_a.epoch);
    assert!(after_b.epoch > 2 && after_b.epoch != after_a.epoch);
}

#[test]
fn resolve_browser_dispatch_fails_closed_for_named_without_teammate_or_epoch() {
    let home = scratch("named-fail-closed");
    let proj = scratch("named-fail-closed-proj");
    let mut core = Sessions::open(&home).unwrap();
    seed_sealed_with_profiles(&mut core);
    save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-a": {"profile_id": "errand"}}))],
    )
    .unwrap();

    let no_bot = crate::sessions::tests_seed_meta(
        "seat-no-bot",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(Reach {
            private: true,
            web: WebReach::Named(ProfileKey::from_id("errand")),
            hands: false,
        }),
    );
    core.insert_test_entry(no_bot);
    let err1 = core.resolve_browser_dispatch("seat-no-bot").unwrap_err();
    assert!(
        err1.starts_with(PROFILE_REVOKED_PREFIX) || err1.starts_with("reach_denied:"),
        "{err1}"
    );

    let mut unpinned = crate::sessions::tests_seed_meta(
        "seat-unpinned",
        AgentKind::Claude,
        &proj,
        false,
        false,
        Some(Reach {
            private: true,
            web: WebReach::Named(ProfileKey::from_id("errand")),
            hands: false,
        }),
    );
    unpinned.teammate = Some("bot-a".into());
    unpinned.browser_epoch = None;
    core.insert_test_entry(unpinned);
    let err2 = core.resolve_browser_dispatch("seat-unpinned").unwrap_err();
    assert!(err2.starts_with(PROFILE_REVOKED_PREFIX), "{err2}");
}

#[test]
fn handoff_and_restart_preserve_teammate_home_lock_and_no_mcp() {
    let home = scratch("handoff-restart");
    let proj = scratch("handoff-restart-proj");
    let mut core = Sessions::open(&home).unwrap();

    let mut from = crate::sessions::tests_seed_meta(
        "seat-from",
        AgentKind::Claude,
        &proj,
        false,
        true,
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        }),
    );
    from.teammate = Some("bot-worker".into());
    core.insert_test_entry(from);

    let (_, target) = core
        .handoff_target("seat-from", AgentKind::Codex, None)
        .unwrap();
    let launch = match target {
        Err(l) => l,
        Ok(id) => panic!("expected new launch, got {id}"),
    };
    assert_eq!(launch.teammate.as_deref(), Some("bot-worker"));
    assert!(launch.test_no_mcp());

    let mut ended = crate::sessions::tests_seed_meta(
        "seat-ended",
        AgentKind::Claude,
        &proj,
        true,
        true,
        Some(Reach {
            private: false,
            web: WebReach::None,
            hands: false,
        }),
    );
    ended.state = crate::api::SessionState::Exited;
    ended.teammate = Some("bot-home".into());
    ended.problem = Some(crate::problems::Problem {
        case: crate::problems::Case::Unexpected,
        cause: "ended".into(),
        reset: None,
        details: String::new(),
    });
    core.insert_test_entry(ended);

    let restarted = core
        .restart_launch("seat-ended", crate::problems::Fix::Restart)
        .unwrap();
    assert_eq!(restarted.teammate.as_deref(), Some("bot-home"));
    assert!(restarted.test_home_lock());
    assert!(restarted.test_no_mcp());
}

#[test]
fn dedicated_fresh_profile_enforced_against_default_and_space_profiles() {
    let home = scratch("dedicated-fresh");
    let mut core = Sessions::open(&home).unwrap();

    save_features(
        &mut core,
        vec![
            (AGENT_DEFAULT_KEY, json!(AGENT_DEFAULT_SEALED)),
            (
                PROFILES_KEY,
                json!({
                    "default": "work",
                    "list": [
                        {"id": "default", "name": "Built-in"},
                        {"id": "work", "name": "Work", "hosts": ["github.com"]},
                        {"id": "errand", "name": "Errand", "hosts": ["example.com"]},
                        {"id": "picked", "name": "Picked", "hosts": ["docs.rs"]}
                    ]
                }),
            ),
            ("browser.space_profiles", json!([["s-owner-1", "picked"]])),
        ],
    )
    .unwrap();

    assert!(
        save_features(
            &mut core,
            vec![(BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "work"}}))]
        )
        .is_err()
    );
    assert!(
        save_features(
            &mut core,
            vec![(BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "picked"}}))]
        )
        .is_err()
    );
    save_features(
        &mut core,
        vec![(BOT_PROFILES_KEY, json!({"bot-1": {"profile_id": "errand"}}))],
    )
    .unwrap();

    assert!(
        save_features(
            &mut core,
            vec![(
                PROFILES_KEY,
                json!({
                    "default": "errand",
                    "list": [
                        {"id": "default", "name": "Built-in"},
                        {"id": "work", "name": "Work", "hosts": ["github.com"]},
                        {"id": "errand", "name": "Errand", "hosts": ["example.com"]},
                        {"id": "picked", "name": "Picked", "hosts": ["docs.rs"]}
                    ]
                })
            )]
        )
        .is_err()
    );
    assert!(
        save_features(
            &mut core,
            vec![("browser.space_profiles", json!([["s-owner-2", "errand"]]))]
        )
        .is_err()
    );
}

#[test]
fn public_suffixes_rejected_and_ipv4_mapped_ipv6_canonicalized() {
    for suffix in [
        "co.uk",
        "com.au",
        "org.uk",
        "ac.uk",
        "gov.uk",
        "github.io",
        "pages.dev",
        "netlify.app",
        "vercel.app",
        "herokuapp.com",
        "appspot.com",
        "cloudfront.net",
        "amazonaws.com",
        "web.app",
        "firebaseapp.com",
        "blogspot.com",
        "workers.dev",
        "azurewebsites.net",
        "s3.amazonaws.com",
        "fly.dev",
        "onrender.com",
        "railway.app",
        "supabase.co",
        "glitch.me",
        "replit.dev",
    ] {
        assert!(
            normalize_host(suffix).is_err(),
            "bare public suffix {suffix:?} must be rejected"
        );
    }
    assert_eq!(
        normalize_host("myorg.github.io").unwrap(),
        "myorg.github.io"
    );
    assert_eq!(normalize_host("shop.co.uk").unwrap(), "shop.co.uk");
    assert_eq!(normalize_host("myapp.web.app").unwrap(), "myapp.web.app");
    assert_eq!(
        normalize_host("::ffff:127.0.0.1").unwrap(),
        "[::ffff:7f00:1]"
    );
    assert_eq!(
        normalize_host("[::ffff:127.0.0.1]").unwrap(),
        "[::ffff:7f00:1]"
    );
    assert_eq!(
        normalize_host("[::ffff:7f00:1]").unwrap(),
        "[::ffff:7f00:1]"
    );
}

#[test]
fn profiles_host_edit_wakes_browser_next_even_without_bot_bindings() {
    let home = scratch("profiles-wake");
    let mut core = Sessions::open(&home).unwrap();
    seed_sealed_with_profiles(&mut core);
    assert!(next(&home, Duration::ZERO).is_none());

    save_features(
        &mut core,
        vec![(
            PROFILES_KEY,
            json!({
                "default": "default",
                "list": [
                    {"id": "default", "name": "Built-in"},
                    {"id": "errand", "name": "Errand", "hosts": ["narrowed.example.com"]}
                ]
            }),
        )],
    )
    .unwrap();

    let started = Instant::now();
    assert!(next(&home, Duration::from_secs(2)).is_none());
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn claude_local_scope_projects_mcp_marks_seat_private() {
    let home = scratch("local-scope-home");
    let proj = scratch("local-scope-proj");
    let other_proj = scratch("local-scope-other");
    let fake_user = scratch("local-scope-user");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    let canon_proj = fs::canonicalize(&proj).unwrap();

    // Server scoped to a different project does not mark this project private.
    fs::write(
        fake_user.join(".claude.json"),
        json!({
            "projects": {
                other_proj.to_string_lossy().as_ref(): {
                    "mcpServers": { "other": { "command": "/bin/true" } }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    // Local-scope MCP under projects["<canonical proj>"].mcpServers marks seat private.
    fs::write(
        fake_user.join(".claude.json"),
        json!({
            "projects": {
                canon_proj.to_string_lossy().as_ref(): {
                    "mcpServers": { "gmail": { "command": "/bin/true" } }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // Malformed ~/.claude.json fails closed.
    fs::write(fake_user.join(".claude.json"), "{not-json").unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );
}

#[test]
fn project_dot_mcp_json_marks_seat_private() {
    let home = scratch("dot-mcp-home");
    let proj = scratch("dot-mcp-proj");
    let fake_user = scratch("dot-mcp-user");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());

    // Empty mcpServers stays non-private.
    fs::write(proj.join(".mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    // Non-empty .mcp.json marks seat private.
    fs::write(
        proj.join(".mcp.json"),
        r#"{"mcpServers":{"repo-srv":{"command":"/bin/true"}}}"#,
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // Symlinked .mcp.json fails closed.
    let real_empty = scratch("dot-mcp-real").join("empty.json");
    fs::write(&real_empty, r#"{"mcpServers":{}}"#).unwrap();
    fs::remove_file(proj.join(".mcp.json")).unwrap();
    std::os::unix::fs::symlink(&real_empty, proj.join(".mcp.json")).unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );
}

#[test]
fn enabled_plugin_with_mcp_marks_seat_private() {
    let home = scratch("plugin-mcp-home");
    let proj = scratch("plugin-mcp-proj");
    let fake_user = scratch("plugin-mcp-user");
    let mut core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    let plugin_dir = home.join("extensions/my-plugin");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(
        plugin_dir.join(".mcp.json"),
        r#"{"mcpServers":{"plug":{"command":"/bin/true"}}}"#,
    )
    .unwrap();

    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());

    // Disabled custom plugin is not mounted -> stays Sealed.
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    // Enabling the custom plugin marks Claude seat private.
    let mut features = BTreeMap::new();
    features.insert(
        crate::extensions::ENABLED_KEY.to_string(),
        json!(["nunchiro", "custom:my-plugin"]),
    );
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some(features),
            extensions_confirmed: Some(vec!["custom:my-plugin".into()]),
            ..Default::default()
        },
    })
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );
}

#[test]
fn managed_mcp_json_marks_seat_private() {
    let home = scratch("managed-mcp-home");
    let proj = scratch("managed-mcp-proj");
    let fake_user = scratch("managed-mcp-user");
    let managed = scratch("managed-mcp-file").join("managed-mcp.json");
    fs::write(
        &managed,
        r#"{"mcpServers":{"corp":{"command":"/bin/true"}}}"#,
    )
    .unwrap();
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());

    crate::extensions::mcp_detect::with_test_managed_mcp(Some(&managed), || {
        assert_eq!(
            core.derive_start_reach(&launch, None).unwrap(),
            Some(Reach {
                private: true,
                web: WebReach::None,
                hands: false,
            })
        );
        launch.set_test_no_mcp(true);
        assert_eq!(
            core.derive_start_reach(&launch, None).unwrap(),
            Some(Reach {
                private: false,
                web: WebReach::Sealed,
                hands: false,
            })
        );
    });
}

#[test]
fn acp_seat_without_no_mcp_marks_seat_private() {
    let home = scratch("acp-mcp-home");
    let proj = scratch("acp-mcp-proj");
    let fake_user = scratch("acp-mcp-user");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    let mut launch = core.launch(mk_start(&proj, AgentKind::Acp));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    launch.set_test_no_mcp(true);
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );
}

#[test]
fn spawn_preserves_launch_teammate_without_prior_runs() {
    let home = scratch("spawn-teammate-home");
    let proj = scratch("spawn-teammate-proj");
    let mut core = Sessions::open(&home).unwrap();
    let mut start = mk_start(&proj, AgentKind::Shell);
    start.args = vec!["/bin/cat".into()];
    let mut launch = core
        .launch(start)
        .for_teammate("bot-handoff")
        .prepare()
        .unwrap();
    let session = core.start(&launch).unwrap();
    launch.committed = true;
    assert_eq!(session.teammate.as_deref(), Some("bot-handoff"));
    let _ = core.handle(Request::Close { id: session.id });
}

#[test]
fn hand_edited_zero_and_duplicate_bot_epochs_repaired_monotonically() {
    let mut current = BTreeMap::new();
    current.insert(AGENT_DEFAULT_KEY.to_string(), json!(AGENT_DEFAULT_SEALED));
    current.insert(
        PROFILES_KEY.to_string(),
        json!({
            "default": "default",
            "list": [
                {"id": "default", "name": "Built-in"},
                {"id": "errand", "name": "Errand", "hosts": ["example.com"]},
                {"id": "work", "name": "Work", "hosts": ["github.com"]}
            ]
        }),
    );
    current.insert(
        BOT_PROFILES_KEY.to_string(),
        json!({
            "bot-a": {"profile_id": "errand", "epoch": 0},
            "bot-b": {"profile_id": "work", "epoch": 2},
            "bot-c": {"profile_id": "work", "epoch": 2}
        }),
    );
    current.insert(BOT_PROFILE_EPOCH_KEY.to_string(), json!(2));

    let mut patch = BTreeMap::new();
    patch.insert(
        BOT_PROFILES_KEY.to_string(),
        json!({
            "bot-a": {"profile_id": "errand"},
            "bot-b": {"profile_id": "work"},
            "bot-c": {"profile_id": "work"}
        }),
    );
    let (rewritten, changed) = prepare_browser_feature_patch(&current, &patch).unwrap();
    assert!(changed);
    let bots = rewritten[BOT_PROFILES_KEY].as_object().unwrap();
    let ea = bots["bot-a"]["epoch"].as_u64().unwrap();
    let eb = bots["bot-b"]["epoch"].as_u64().unwrap();
    let ec = bots["bot-c"]["epoch"].as_u64().unwrap();
    assert!(ea > 0 && eb > 0 && ec > 0);
    assert_ne!(ea, eb);
    assert_ne!(ea, ec);
    assert_ne!(eb, ec);
    let counter = rewritten[BOT_PROFILE_EPOCH_KEY].as_u64().unwrap();
    assert!(counter >= ea.max(eb).max(ec));
}

#[test]
fn claude_account_config_folder_mcp_marks_seat_private() {
    let home = scratch("acct-claude-home");
    let proj = scratch("acct-claude-proj");
    let fake_user = scratch("acct-claude-user");
    let acct = scratch("acct-claude-cfg");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    let canon_proj = fs::canonicalize(&proj).unwrap();

    fs::write(
        acct.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["gmail"]}"#,
    )
    .unwrap();
    let mut launch = core.launch(mk_start(&proj, AgentKind::Claude));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    launch.set_test_config_dir(acct.clone());
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // Project-scoped MCP with a trailing slash in the account folder also counts.
    let trailing = format!("{}/", canon_proj.to_string_lossy());
    fs::write(
        acct.join(".claude.json"),
        json!({
            "projects": {
                trailing: {
                    "mcpServers": { "docs": { "command": "/bin/true" } }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // Account settings.json enabledPlugins count even when .claude.json is clean.
    fs::write(acct.join(".claude.json"), r#"{"mcpServers":{}}"#).unwrap();
    fs::write(
        acct.join("settings.json"),
        r#"{"enabledPlugins":["connector@example"]}"#,
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // Symlinked settings.local.json in the account folder fails closed.
    fs::remove_file(acct.join("settings.json")).unwrap();
    let real_empty = scratch("acct-claude-real").join("empty.json");
    fs::write(&real_empty, "{}").unwrap();
    std::os::unix::fs::symlink(&real_empty, acct.join("settings.local.json")).unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );
}

#[test]
fn codex_account_config_folder_mcp_marks_seat_private() {
    let home = scratch("acct-codex-home");
    let proj = scratch("acct-codex-proj");
    let fake_user = scratch("acct-codex-user");
    let acct = scratch("acct-codex-cfg");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    fs::write(
        acct.join("config.toml"),
        "[mcp_servers.x]\ncommand = \"/bin/true\"\n",
    )
    .unwrap();
    let mut launch = core.launch(mk_start(&proj, AgentKind::Codex));
    launch.cwd = proj.clone();
    launch.set_test_project(proj.clone());
    launch.set_test_config_dir(acct.clone());
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );

    // Malformed config.toml in the account folder fails closed.
    fs::write(acct.join("config.toml"), "[mcp_servers\n").unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        })
    );
}

#[test]
fn clean_account_config_folder_and_clean_home_gets_sealed_browser() {
    let home = scratch("acct-clean-home");
    let proj = scratch("acct-clean-proj");
    let fake_user = scratch("acct-clean-user");
    let claude_acct = scratch("acct-clean-claude");
    let codex_acct = scratch("acct-clean-codex");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);

    fs::write(
        claude_acct.join(".claude.json"),
        r#"{"mcpServers":{},"claudeAiMcpEverConnected":[]}"#,
    )
    .unwrap();
    fs::write(claude_acct.join("settings.json"), "{}").unwrap();
    let mut claude = core.launch(mk_start(&proj, AgentKind::Claude));
    claude.cwd = proj.clone();
    claude.set_test_project(proj.clone());
    claude.set_test_config_dir(claude_acct.clone());
    assert_eq!(
        core.derive_start_reach(&claude, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );

    fs::write(codex_acct.join("config.toml"), "model = \"o3\"\n").unwrap();
    let mut codex = core.launch(mk_start(&proj, AgentKind::Codex));
    codex.cwd = proj.clone();
    codex.set_test_project(proj.clone());
    codex.set_test_config_dir(codex_acct.clone());
    assert_eq!(
        core.derive_start_reach(&codex, None).unwrap(),
        Some(Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        })
    );
}

// The login shell's environment is held process-wide, once; nextest runs each test in a process of its own.
fn hold_shell_var(name: &str, dir: &std::path::Path) {
    crate::user_env::hold(Ok(vec![(name.into(), dir.as_os_str().to_os_string())]));
}

fn own_seat(core: &Sessions, proj: &std::path::Path, kind: AgentKind) -> crate::sessions::Launch {
    let mut launch = core.launch(mk_start(proj, kind));
    launch.cwd = proj.to_path_buf();
    launch.set_test_project(proj.to_path_buf());
    launch
}

const PRIVATE: Reach = Reach {
    private: true,
    web: WebReach::None,
    hands: false,
};
const SEALED: Reach = Reach {
    private: false,
    web: WebReach::Sealed,
    hands: false,
};

#[test]
fn own_seat_reads_login_shell_claude_config_dir_for_mcp() {
    let home = scratch("shell-claude-home");
    let proj = scratch("shell-claude-proj");
    let fake_user = scratch("shell-claude-user");
    let shell_cfg = scratch("shell-claude-cfg");
    fs::write(
        shell_cfg.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["gmail"]}"#,
    )
    .unwrap();
    hold_shell_var("CLAUDE_CONFIG_DIR", &shell_cfg);
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    let launch = own_seat(&core, &proj, AgentKind::Claude);
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(PRIVATE)
    );
}

#[test]
fn own_seat_reads_login_shell_codex_home_for_mcp() {
    let home = scratch("shell-codex-home");
    let proj = scratch("shell-codex-proj");
    let fake_user = scratch("shell-codex-user");
    let shell_cfg = scratch("shell-codex-cfg");
    fs::write(
        shell_cfg.join("config.toml"),
        "[mcp_servers.x]\ncommand = \"/bin/true\"\n",
    )
    .unwrap();
    hold_shell_var("CODEX_HOME", &shell_cfg);
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    let launch = own_seat(&core, &proj, AgentKind::Codex);
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(PRIVATE)
    );
}

#[test]
fn own_seat_ignores_shell_config_dir_when_inherit_is_off() {
    let home = scratch("shell-off-home");
    let proj = scratch("shell-off-proj");
    let fake_user = scratch("shell-off-user");
    let shell_cfg = scratch("shell-off-cfg");
    fs::write(
        shell_cfg.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["gmail"]}"#,
    )
    .unwrap();
    hold_shell_var("CLAUDE_CONFIG_DIR", &shell_cfg);
    let mut core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    save_features(
        &mut core,
        vec![(crate::user_env::INHERIT_KEY, json!(false))],
    )
    .unwrap();
    let launch = own_seat(&core, &proj, AgentKind::Claude);
    // Off, the seat does not get the shell's value, so its folder is not the seat's.
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(SEALED)
    );
    // A listed name passes even when inheritance is off, so the folder is read again.
    save_features(
        &mut core,
        vec![(crate::user_env::NAMES_KEY, json!(["CLAUDE_CONFIG_DIR"]))],
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(PRIVATE)
    );
}

#[test]
fn own_seat_none_path_uses_production_lookup() {
    let home = scratch("own-none-home");
    let proj = scratch("own-none-proj");
    let fake_user = scratch("own-none-user");
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    let launch = own_seat(&core, &proj, AgentKind::Claude);
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(SEALED)
    );
    // No account and no shell value: the default folder under the user's home is the seat's folder.
    fs::create_dir_all(fake_user.join(".claude")).unwrap();
    fs::write(
        fake_user.join(".claude/.claude.json"),
        r#"{"claudeAiMcpEverConnected":["gmail"]}"#,
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&launch, None).unwrap(),
        Some(PRIVATE)
    );
    let own = crate::sessions::own_config_folders;
    let user = std::path::Path::new("/u");
    let shell: Vec<(std::ffi::OsString, std::ffi::OsString)> =
        vec![("CLAUDE_CONFIG_DIR".into(), "/shell/cfg".into())];
    let off: &[String] = &[];
    // Every candidate an unlocked seat may run with, in the order the core, the shell and the default give them.
    assert_eq!(
        own(
            AgentKind::Claude,
            Some(std::ffi::OsStr::new("/core/cfg")),
            Some((&shell, true, off)),
            user
        ),
        Some(vec![
            PathBuf::from("/core/cfg"),
            PathBuf::from("/shell/cfg"),
            PathBuf::from("/u/.claude")
        ])
    );
    // A locked seat keeps the one folder it runs with.
    assert_eq!(
        own(
            AgentKind::Claude,
            Some(std::ffi::OsStr::new("/core/cfg")),
            None,
            user
        ),
        Some(vec![PathBuf::from("/core/cfg")])
    );
    // An empty value is dropped; a relative one cannot be placed, so the caller counts MCP.
    let empty = vec![("CLAUDE_CONFIG_DIR".into(), "".into())];
    assert_eq!(
        own(AgentKind::Claude, None, Some((&empty, true, off)), user),
        Some(vec![PathBuf::from("/u/.claude")])
    );
    let relative = vec![("CODEX_HOME".into(), "codex-cfg".into())];
    assert_eq!(
        own(AgentKind::Codex, None, Some((&relative, true, off)), user),
        None
    );
}

#[test]
fn locked_seat_does_not_read_login_shell_config_dir() {
    let home = scratch("shell-locked-home");
    let proj = scratch("shell-locked-proj");
    let fake_user = scratch("shell-locked-user");
    let shell_cfg = scratch("shell-locked-cfg");
    fs::write(
        shell_cfg.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["gmail"]}"#,
    )
    .unwrap();
    hold_shell_var("CLAUDE_CONFIG_DIR", &shell_cfg);
    let core = Sessions::open(&home).unwrap().with_user_home(&fake_user);
    // A Home-locked seat starts from a cleared environment, so the shell's folder is never its folder.
    let mut locked = own_seat(&core, &proj, AgentKind::Claude);
    locked.set_test_home_mode(crate::home_lock::Mode::Ask);
    assert_eq!(
        core.derive_start_reach(&locked, None).unwrap(),
        Some(SEALED)
    );
    // The same seat without the lock gets the shell's value, and its MCP counts.
    let open = own_seat(&core, &proj, AgentKind::Claude);
    assert_eq!(core.derive_start_reach(&open, None).unwrap(), Some(PRIVATE));
}
