//! Lineage, browser gate, profile-binding, and widening security tests for `Reach` clamping.
use super::*;
use crate::api::{AgentKind, LifetimePatch, PermissionChoice, Request, StartSession};
use crate::ledger::{Place, Seat};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-reach-lineage-{}-{tag}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn enable_reach(core: &mut crate::sessions::Sessions) {
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some([(REACH_KEY.to_string(), json!("on"))].into()),
            ..Default::default()
        },
    })
    .unwrap();
}

fn mk_start(dir: &std::path::Path, kind: AgentKind) -> StartSession {
    StartSession {
        account: None,
        kind,
        project: dir.to_path_buf(),
        worktree: false,
        label: "seat".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    }
}

/// R3 & R2 on real session lineage: a private parent can never spawn a Sealed child (even when
/// `home.connectors_off` flips on or child starts in a project with `no_mcp`), and a non-private
/// parent refuses any child that still mounts owner MCP.
#[test]
fn start_with_parent_enforces_r3_and_r2_on_session_lineage() {
    let home = scratch("lineage");
    let proj = scratch("lineage-proj");
    let home_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(&home_dir).unwrap();
    crate::extensions::mcp_add_scoped(&home, "home-mail", &["/bin/true".into()], None, true)
        .unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    enable_reach(&mut core);

    // Seed a live private parent in Home.
    let mut parent_meta = crate::sessions::tests_seed_meta(
        "parent-priv",
        AgentKind::Claude,
        &home_dir,
        true,
        false,
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }),
    );
    core.insert_test_entry(parent_meta.clone());

    // Child in project with no_mcp (or Home with connectors_off): R3 forbids WebReach::Sealed.
    let mut child_launch = core.launch(mk_start(&proj, AgentKind::Claude));
    child_launch.cwd = proj.clone();
    child_launch.set_test_no_mcp(true);
    let child_reach = core
        .derive_start_reach(&child_launch, Some("parent-priv"))
        .unwrap()
        .unwrap();
    assert_eq!(child_reach.web, WebReach::None);
    assert!(!child_reach.private);

    // Non-private parent (web=Sealed, no_mcp=true): child that keeps owner_mcp=true MUST be refused (R2).
    parent_meta.id = "parent-open".into();
    parent_meta.home_lock = false;
    parent_meta.no_mcp = true;
    parent_meta.reach = Some(Reach {
        private: false,
        web: WebReach::Sealed,
        hands: false,
    });
    core.insert_test_entry(parent_meta);

    let mut escalating = core.launch(mk_start(&home_dir, AgentKind::Claude));
    escalating.cwd = home_dir.clone();
    escalating.set_test_no_mcp(false);
    let err = core
        .derive_start_reach(&escalating, Some("parent-open"))
        .unwrap_err();
    assert!(err.starts_with("caps_escalation_denied:"), "{err}");
}

/// Pre-flag Home parent (`reach: None, home_lock: true, no_mcp: false`) does not mislabel a
/// live-connector child as `private: false` when `life.reach` is turned on.
#[test]
fn pre_flag_home_parent_preserves_private_reach_for_child() {
    let home = scratch("preflag");
    let home_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(&home_dir).unwrap();
    crate::extensions::mcp_add_scoped(&home, "home-mail", &["/bin/true".into()], None, true)
        .unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    enable_reach(&mut core);

    let preflag = crate::sessions::tests_seed_meta(
        "home-preflag",
        AgentKind::Claude,
        &home_dir,
        true,
        false,
        None,
    );
    core.insert_test_entry(preflag);

    let mut child = core.launch(mk_start(&home_dir, AgentKind::Claude));
    child.cwd = home_dir.clone();
    child.set_test_home_lock(true);
    child.set_test_no_mcp(false);
    let reach = core
        .derive_start_reach(&child, Some("home-preflag"))
        .unwrap()
        .unwrap();
    assert_eq!(
        reach,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );
}

/// Resume across multiple prior runs computes the monotonic meet (never re-widening based on ID order).
#[test]
fn resume_computes_monotonic_meet_across_prior_runs() {
    let home = scratch("resume-meet");
    let proj = scratch("resume-proj");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    enable_reach(&mut core);

    let mut run_a = crate::sessions::tests_seed_meta(
        "aaa-older-wide",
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
    run_a.agent_session_id = Some("conv-42".into());
    core.insert_test_entry(run_a);

    let mut run_b = crate::sessions::tests_seed_meta(
        "zzz-newer-narrow",
        AgentKind::Claude,
        &proj,
        false,
        true,
        Some(Reach {
            private: false,
            web: WebReach::None,
            hands: false,
        }),
    );
    run_b.agent_session_id = Some("conv-42".into());
    core.insert_test_entry(run_b);

    let mut start = mk_start(&proj, AgentKind::Claude);
    start.resume = Some("conv-42".into());
    let mut launch = core.launch(start);
    launch.set_test_project(proj.clone());
    launch.cwd = proj.clone();
    launch.set_test_no_mcp(true);
    let resumed = core.derive_start_reach(&launch, None).unwrap().unwrap();
    assert_eq!(resumed.web, WebReach::None);
}

/// Live in-memory `Sessions::check_browser_reach` allows Sealed/Named and denies None without disk
/// scans, while standalone `browser::serve` fails closed on corrupt or symlinked `settings.json`.
#[test]
fn browser_reach_uses_live_memory_and_fails_closed_on_corrupt_settings() {
    let home = scratch("browser-gate");
    let proj = scratch("browser-proj");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    enable_reach(&mut core);

    // Unsaved in-memory live sessions (never written to sessions.json).
    let sealed = crate::sessions::tests_seed_meta(
        "live-sealed",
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
    let none = crate::sessions::tests_seed_meta(
        "live-none",
        AgentKind::Claude,
        &proj,
        true,
        false,
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }),
    );
    core.insert_test_entry(sealed);
    core.insert_test_entry(none);

    assert!(core.check_browser_reach("live-sealed").is_ok());
    let err = core.check_browser_reach("live-none").unwrap_err();
    assert!(err.starts_with("reach_denied:"), "{err}");

    // Corrupt settings.json must FAIL CLOSED in standalone browser::serve.
    fs::write(home.join("settings.json"), b"{not-valid-json").unwrap();
    let req = nunchiro_wire::BrowserReq::Browser {
        verb: crate::browser::Verb::Tabs {},
        note: None,
    };
    let corrupt_err =
        crate::browser::serve(&home, false, &req, || Ok("live-sealed".into())).unwrap_err();
    assert!(corrupt_err.starts_with("reach_denied:"), "{corrupt_err}");
}

/// `seat_profile_binding` never falls through on explicit `"default"`, `""`, or deleted profiles,
/// matches app first-row precedence and 15-profile cap, and never uses global default for private seats.
#[test]
fn seat_profile_binding_strict_precedence_cap_and_private_isolation() {
    let mut list = Vec::new();
    for i in 1..=16 {
        list.push(json!({"id": format!("p{i}"), "name": format!("P{i}")}));
    }
    let mut features: BTreeMap<String, serde_json::Value> = [
        ("browser.agent_default".into(), json!("sealed")),
        (
            "browser.profiles".into(),
            json!({"default": "p1", "list": list}),
        ),
        (
            "browser.space_profiles".into(),
            json!([
                ["s-builtin", "default"],
                ["s-gone", ""],
                ["s-deleted", "no-such"],
                ["s-dup", "p2"],
                ["s-dup", "p3"],
                ["s-cap", "p16"],
            ]),
        ),
        (
            "browser.bot_profiles".into(),
            json!({
                "bot-gone": {"profile_id": "deleted-profile", "epoch": 1},
                "bot-ok": {"profile_id": "p4", "epoch": 1},
            }),
        ),
    ]
    .into();

    // Explicit space rows never fall through to bot_profiles or profiles.default.
    assert_eq!(
        seat_profile_binding(&features, Some("s-builtin"), Some("bot-ok"), false),
        None
    );
    assert_eq!(
        seat_profile_binding(&features, Some("s-gone"), Some("bot-ok"), false),
        None
    );
    assert_eq!(
        seat_profile_binding(&features, Some("s-deleted"), Some("bot-ok"), false),
        None
    );
    // First-row precedence on duplicate space rows.
    assert_eq!(
        seat_profile_binding(&features, Some("s-dup"), None, false),
        Some(ProfileKey::from_id("p2"))
    );
    // 16th named profile exceeds 15-profile cap.
    assert_eq!(
        seat_profile_binding(&features, Some("s-cap"), None, false),
        None
    );
    // Explicit deleted bot row never falls through to profiles.default.
    assert_eq!(
        seat_profile_binding(&features, None, Some("bot-gone"), false),
        None
    );
    // Private seat ignores global profiles.default, honors explicit bot binding.
    assert_eq!(seat_profile_binding(&features, None, None, true), None);
    assert_eq!(
        seat_profile_binding(&features, None, Some("bot-ok"), true),
        Some(ProfileKey::from_id("p4"))
    );
    // Non-private seat may use global default.
    assert_eq!(
        seat_profile_binding(&features, None, None, false),
        Some(ProfileKey::from_id("p1"))
    );
    features.insert("browser.agent_default".into(), json!("built-in"));
    assert_eq!(
        seat_profile_binding(&features, None, Some("bot-ok"), true),
        None
    );
    assert_eq!(
        seat_profile_binding(&features, None, Some("bot-ok"), false),
        None
    );
}

/// `names_reach_widening` applies to private seats too, catches `--chrome`/`--agents`/`--MCP-CONFIG`,
/// and catches nested/escaped/malformed Codex `-c` overrides via `names_codex_key`.
#[test]
fn names_reach_widening_blocks_private_bypass_and_codex_toml_tricks() {
    let private_reach = Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    };
    for flag in [
        "--mcp-config",
        "--MCP-CONFIG",
        "--chrome",
        "--agents",
        "--agent",
        "--plugin-url",
        "--settings",
    ] {
        assert!(
            names_reach_widening(AgentKind::Claude, private_reach, &[flag.into()]).is_some(),
            "Claude private seat must refuse {flag}"
        );
    }
    for bad_codex in [
        vec![
            "-c".into(),
            "profiles.p.mcp_servers.mail.url=\"http://x\"".into(),
        ],
        vec![
            "-c".into(),
            "\"\\u006dcp_servers\".mail.url=\"http://x\"".into(),
        ],
        vec!["-c".into(), "mcp_servers".into()],
        vec!["--profile".into(), "wide".into()],
    ] {
        assert!(
            names_reach_widening(AgentKind::Codex, private_reach, &bad_codex).is_some(),
            "Codex private seat must refuse {bad_codex:?}"
        );
    }
}

/// `of_seat` clamps stored `Seat.caps` against the place ceiling and strips any illegal `private + Sealed`.
#[test]
fn of_seat_clamps_stored_caps_on_read() {
    let ask_place = Place {
        seats: "ask".into(),
        ..Place::default()
    };
    let mut seat: Seat = serde_json::from_value(json!({
        "session": "s1",
        "name": "Writer",
        "role": "writer",
        "writes": false,
        "at": 100,
        "kind": "claude"
    }))
    .unwrap();
    seat.caps = Some(Caps {
        write: true,
        permission: PermissionChoice::FullAccess,
        depth: 0,
        spawn: true,
        owner_mcp: true,
        reach: Reach {
            private: true,
            web: WebReach::Sealed,
            hands: false,
        },
    });
    let got = of_seat(&seat, &ask_place);
    assert!(!got.write);
    assert_eq!(got.permission, PermissionChoice::Ask);
    assert_eq!(got.depth, 1);
    assert!(!got.owner_mcp);
    assert_eq!(got.reach.web, WebReach::None);
}

/// Pre-flag project parents (`reach: None, no_mcp: false`) and Shell tab parents never brick
/// child starts, resumes, model switches, or failovers when `life.reach` is turned `"on"`.
#[test]
fn pre_flag_project_and_shell_parents_do_not_brick_starts() {
    let home = scratch("preflag-proj");
    let proj = scratch("preflag-proj-dir");
    let fake_user = scratch("preflag-user");
    fs::write(
        fake_user.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["claude.ai Gmail"]}"#,
    )
    .unwrap();
    let mut core = crate::sessions::Sessions::open(&home)
        .unwrap()
        .with_user_home(&fake_user);
    enable_reach(&mut core);

    let mut proj_parent = crate::sessions::tests_seed_meta(
        "proj-preflag",
        AgentKind::Claude,
        &proj,
        false,
        false,
        None,
    );
    proj_parent.agent_session_id = Some("conv-preflag".into());
    core.insert_test_entry(proj_parent);

    let mut child = core.launch(mk_start(&proj, AgentKind::Claude));
    child.cwd = proj.clone();
    let child_reach = core
        .derive_start_reach(&child, Some("proj-preflag"))
        .unwrap()
        .unwrap();
    assert_eq!(
        child_reach,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );

    let mut resume_start = mk_start(&proj, AgentKind::Claude);
    resume_start.resume = Some("conv-preflag".into());
    let mut resume_launch = core.launch(resume_start);
    resume_launch.set_test_project(proj.clone());
    resume_launch.cwd = proj.clone();
    let resume_reach = core
        .derive_start_reach(&resume_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        resume_reach,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );

    let shell_parent =
        crate::sessions::tests_seed_meta("shell-tab", AgentKind::Shell, &proj, false, false, None);
    core.insert_test_entry(shell_parent);
    let shell_child = core
        .derive_start_reach(&child, Some("shell-tab"))
        .unwrap()
        .unwrap();
    assert_eq!(
        shell_child,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );
}

/// An agent-spawned Shell child (`parent = Some(seat_a)`) inherits its ancestor's Reach ceiling
/// and cannot escape it by spawning a Claude child; a parented Shell whose ancestor vanished also
/// fails closed.
#[test]
fn agent_spawned_shell_cannot_escape_reach_ceiling() {
    let home = scratch("shell-escape");
    let proj = scratch("shell-escape-proj");
    let fake_user = scratch("shell-escape-user");
    fs::write(
        fake_user.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["claude.ai Gmail"]}"#,
    )
    .unwrap();
    let mut core = crate::sessions::Sessions::open(&home)
        .unwrap()
        .with_user_home(&fake_user);
    enable_reach(&mut core);

    let seat_a = crate::sessions::tests_seed_meta(
        "seat-a-open",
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
    core.insert_test_entry(seat_a);

    let mut shell_s = crate::sessions::tests_seed_meta(
        "shell-child-of-a",
        AgentKind::Shell,
        &proj,
        false,
        false,
        None,
    );
    shell_s.parent = Some("seat-a-open".into());
    core.insert_test_entry(shell_s);

    // Claude child started from Shell S with owner_mcp=true MUST be refused (R2 escalation via Shell).
    let mut escalating = core.launch(mk_start(&proj, AgentKind::Claude));
    escalating.cwd = proj.clone();
    let err = core
        .derive_start_reach(&escalating, Some("shell-child-of-a"))
        .unwrap_err();
    assert!(err.starts_with("caps_escalation_denied:"), "{err}");

    // Two-hop Shell -> Shell -> Claude also inherits seat_a's ceiling.
    let mut shell_s2 = crate::sessions::tests_seed_meta(
        "shell-grandchild",
        AgentKind::Shell,
        &proj,
        false,
        false,
        None,
    );
    shell_s2.parent = Some("shell-child-of-a".into());
    core.insert_test_entry(shell_s2);
    let err2 = core
        .derive_start_reach(&escalating, Some("shell-grandchild"))
        .unwrap_err();
    assert!(err2.starts_with("caps_escalation_denied:"), "{err2}");

    // A parented Shell whose ancestor is no longer in memory fails closed too.
    let mut orphan_shell = crate::sessions::tests_seed_meta(
        "shell-orphan",
        AgentKind::Shell,
        &proj,
        false,
        false,
        None,
    );
    orphan_shell.parent = Some("closed-ancestor".into());
    core.insert_test_entry(orphan_shell);
    let err3 = core
        .derive_start_reach(&escalating, Some("shell-orphan"))
        .unwrap_err();
    assert!(err3.starts_with("caps_escalation_denied:"), "{err3}");
}

#[test]
fn derived_private_reach_follows_lineage_rule() {
    let home = scratch("derived-lineage");
    let proj = scratch("derived-lineage-proj");
    let fake_user = scratch("derived-lineage-user");
    let mut core = crate::sessions::Sessions::open(&home)
        .unwrap()
        .with_user_home(&fake_user);
    enable_reach(&mut core);
    let sealed = Reach {
        private: false,
        web: WebReach::Sealed,
        hands: false,
    };
    let private = Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    };
    for (id, reach) in [("lead-open", sealed), ("lead-private", private)] {
        let meta = crate::sessions::tests_seed_meta(
            id,
            AgentKind::Claude,
            &proj,
            false,
            false,
            Some(reach),
        );
        core.insert_test_entry(meta);
    }
    let mut child = core.launch(mk_start(&proj, AgentKind::Claude));
    child.cwd = proj.clone();
    child.set_test_project(proj.clone());

    // Ordinary servers: a coding lead with the open web starts a researcher child with the open web.
    fs::write(
        fake_user.join(".claude.json"),
        r#"{"mcpServers":{"playwright":{"command":"/bin/true"}}}"#,
    )
    .unwrap();
    assert_eq!(
        core.derive_start_reach(&child, Some("lead-open")).unwrap(),
        Some(sealed)
    );
    // A mail connector makes the child private, which a parent without private reach never allows.
    fs::write(
        fake_user.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["claude.ai Gmail"]}"#,
    )
    .unwrap();
    let err = core
        .derive_start_reach(&child, Some("lead-open"))
        .unwrap_err();
    assert!(err.starts_with("caps_escalation_denied:"), "{err}");
    assert_eq!(
        core.derive_start_reach(&child, Some("lead-private"))
            .unwrap(),
        Some(private)
    );
}

fn shared_reach() -> Reach {
    Reach {
        private: false,
        web: WebReach::Named(shared_store_key()),
        hands: false,
    }
}
const OPEN_CEILING: ReachCeiling = ReachCeiling {
    is_home: false,
    allow_private: true,
    allow_named_web: true,
    allow_hands: false,
};
fn ask_web(web: Option<WebReach>, owner_mcp: bool) -> ReachAsk {
    ReachAsk {
        private: None,
        web,
        hands: None,
        binding: None,
        owner_mcp: Some(owner_mcp),
    }
}

#[test]
fn shared_store_reads_as_shared_not_named() {
    let text = reach::reach_summary(shared_reach());
    assert!(text.contains("web=shared"), "{text}");
}

#[test]
fn non_private_child_may_be_sealed_under_a_shared_parent() {
    let ask = ask_web(Some(WebReach::Sealed), false);
    let child = clamp_reach(Some(shared_reach()), OPEN_CEILING, &ask).unwrap();
    assert_eq!(child.web, WebReach::Sealed);
}

#[test]
fn child_does_not_inherit_the_shared_store_without_its_binding() {
    // A start asks for the shared store as its binding only while the agent browser is not sealed; without that
    // binding a child of a shared parent gets the sealed browser, never the owner's logins.
    let child = clamp_reach(Some(shared_reach()), OPEN_CEILING, &ask_web(None, false)).unwrap();
    assert_eq!(child.web, WebReach::Sealed);
}

#[test]
fn private_child_refusal_speaks_of_private_connectors() {
    let parent = Reach {
        private: false,
        web: WebReach::Sealed,
        hands: false,
    };
    let err = clamp_reach(Some(parent), OPEN_CEILING, &ask_web(None, true))
        .unwrap_err()
        .to_string();
    assert!(!err.contains("owner's"), "{err}");
    assert!(err.contains("private connector"), "{err}");
}
