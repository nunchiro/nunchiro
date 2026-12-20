//! Canonical 5 modes, ACP startup permission storage slice, and synced core
//! `Allow Full access` enforcement across session starts, live picker, startup defaults,
//! Home chief modes, and machine links (preserving existing `full-access` links when locked).
use super::*;
use crate::api::{CanonicalMode, PermissionChoice, SkipPermissions};
use crate::machines::MachineAccess;

fn perm_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nunchiro-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_allow_full_access(core: &mut Sessions, on: bool) {
    let mut features = BTreeMap::new();
    features.insert(
        crate::caps::ALLOW_FULL_ACCESS_KEY.into(),
        serde_json::Value::Bool(on),
    );
    core.quit_settings(LifetimePatch {
        features: Some(features),
        ..Default::default()
    })
    .unwrap();
}

#[test]
fn caps_mode_accepts_request_review_and_turbo_aliases() {
    use PermissionChoice::*;
    assert_eq!(
        crate::caps::check_acp_mode_option(Ask, "request-review"),
        Ok(Ask)
    );
    assert_eq!(
        crate::caps::check_acp_mode_option(Ask, "Request Review"),
        Ok(Ask)
    );
    assert_eq!(
        crate::caps::check_acp_mode_option(FullAccess, "turbo"),
        Ok(FullAccess)
    );
    assert_eq!(
        crate::caps::check_acp_mode_option(FullAccess, "Turbo"),
        Ok(FullAccess)
    );
    assert!(crate::caps::check_acp_mode_option(Auto, "turbo").is_err());
    assert!(crate::caps::check_acp_mode_option(Ask, "turbo").is_err());
    assert_eq!(crate::caps::ran_choice(Some("turbo")), FullAccess);
    assert_eq!(crate::caps::ran_choice(Some("accept-edits")), AcceptEdits);
}

#[test]
fn agents_permission_accepts_acp_and_applies_at_session_start() {
    let home = perm_home("perm-canon-acp-store");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();

    // Generic ACP default stored through `agents.permission`.
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::AcceptEdits, None)
        .unwrap();
    let stored = core
        .settings
        .features
        .get(crate::agent_permission::FEATURE_KEY);
    assert_eq!(
        crate::agent_permission::stored_choice(stored, "acp"),
        PermissionChoice::AcceptEdits
    );

    // Prepare an ACP owner launch and verify startup args + ran_mode reflect stored mode.
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "acp-mode".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert!(launch.permission.is_empty());
    assert_eq!(launch.ran_mode.as_deref(), Some("accept-edits"));

    // Per-ACP-agent override (`acp:antigravity`) takes precedence over generic `acp`.
    core.set_agent_permission(
        AgentKind::Acp,
        PermissionChoice::FullAccess,
        Some("antigravity"),
    )
    .unwrap();
    let full_launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "acp-turbo".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(
        full_launch.permission,
        vec!["--dangerously-skip-permissions"]
    );
    assert_eq!(full_launch.ran_mode.as_deref(), Some("full-access"));

    // Auto mode for ACP uses Nunchiro auto-allow (no bypass flag) and sets ran_mode = "auto".
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("antigravity"))
        .unwrap();
    let auto_launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "acp-auto".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert!(auto_launch.permission.is_empty());
    assert_eq!(auto_launch.ran_mode.as_deref(), Some("auto"));

    // Reply::AgentPermission includes acp, acp_agents, allow_full_access, and canonical 5 table.
    let Reply::AgentPermission {
        acp,
        acp_agents,
        allow_full_access,
        canonical,
        ..
    } = core.agent_permissions()
    else {
        panic!("expected AgentPermission reply");
    };
    assert_eq!(acp, Some(PermissionChoice::AcceptEdits));
    assert_eq!(acp_agents.get("antigravity"), Some(&PermissionChoice::Auto));
    assert!(allow_full_access);
    assert_eq!(canonical.len(), 5);
    assert_eq!(canonical[0].id, CanonicalMode::Manual);
    assert_eq!(canonical[4].id, CanonicalMode::FullAccess);
}

#[test]
fn allow_full_access_off_refuses_every_surface_and_preserves_existing_links() {
    let mut f = footer_session("perm-canon-lock", "\u{23f8} manual mode");
    let project = f.core.home.join("proj");
    fs::create_dir_all(&project).unwrap();

    // Seed an existing paired machine with FullAccess link AND an ACP FullAccess default while unlock is ON.
    f.core.settings.machines.insert(
        "studio".into(),
        crate::machines::Config {
            host: Some("studio.local".into()),
            access: MachineAccess::FullAccess,
            projects: [(project.clone(), project.clone())].into_iter().collect(),
            ..Default::default()
        },
    );
    let mut v2 = crate::machines::policy::load_v2_or_default(&f.core.home);
    v2.machines.entry("studio".into()).or_default();
    crate::machines::policy::save_v2(&f.core.home, &v2).unwrap();
    f.core
        .set_agent_permission(
            AgentKind::Acp,
            PermissionChoice::FullAccess,
            Some("antigravity"),
        )
        .unwrap();

    // Turn Allow Full access OFF.
    set_allow_full_access(&mut f.core, false);

    // 1. Live mode picker refuses Full access (`bypass permissions`) and reports SkipPermissions::Locked.
    let err = f
        .core
        .set_mode("user", &f.id, "bypass permissions")
        .unwrap_err();
    assert!(err.contains("Allow Full access"), "{err}");
    let snap = f.core.snapshot_session(&f.core.entries[&f.id].meta.clone());
    assert_eq!(snap.mode_state.unwrap().skip, SkipPermissions::Locked);

    // 2. Startup permission default refuses Full access for Claude, Codex, and ACP (both API and features patch).
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let err = f
            .core
            .set_agent_permission(kind, PermissionChoice::FullAccess, None)
            .unwrap_err();
        assert!(err.contains("Allow Full access"), "{kind:?}: {err}");
    }
    let mut feat = BTreeMap::new();
    feat.insert(
        crate::agent_permission::FEATURE_KEY.into(),
        serde_json::json!({"claude": "full-access"}),
    );
    let err = f
        .core
        .quit_settings(LifetimePatch {
            features: Some(feat),
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.contains("Allow Full access"), "{err}");

    // 3. Session starts requesting Full access (stored ACP FullAccess OR explicit bypass flag) are refused.
    let acp_start = f
        .core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "acp-locked".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare();
    assert!(
        acp_start
            .err()
            .is_some_and(|e| e.contains("Allow Full access")),
        "stored ACP FullAccess start must be refused while Allow Full access is OFF"
    );
    let explicit_bypass = f
        .core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: project.clone(),
            worktree: false,
            label: "explicit-bypass".into(),
            args: vec!["--dangerously-skip-permissions".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare();
    assert!(
        explicit_bypass
            .err()
            .is_some_and(|e| e.contains("Allow Full access")),
        "explicit bypass start must be refused while Allow Full access is OFF"
    );

    // 4. Home chief modes `full-access` and `full-access-shell` are refused on save.
    for chief in ["full-access", "full-access-shell"] {
        let mut features = BTreeMap::new();
        features.insert(
            crate::home_lock::MODE_KEY.into(),
            serde_json::Value::String(chief.into()),
        );
        let err = f
            .core
            .quit_settings(LifetimePatch {
                features: Some(features),
                ..Default::default()
            })
            .unwrap_err();
        assert!(err.contains("Allow Full access"), "{chief}: {err}");
    }
    // Lower Home chief modes remain allowed.
    for chief in ["ask", "accept-edits"] {
        let mut features = BTreeMap::new();
        features.insert(
            crate::home_lock::MODE_KEY.into(),
            serde_json::Value::String(chief.into()),
        );
        f.core
            .quit_settings(LifetimePatch {
                features: Some(features),
                ..Default::default()
            })
            .unwrap();
    }

    // 5. Creating/setting a new `full-access` machine link is refused.
    let err = crate::machines::policy::check_allow_full_access(&f.core.home).unwrap_err();
    assert!(err.contains("Allow Full access"), "{err}");

    // 6. Existing `full-access` link's stored level is preserved (never silently overwritten),
    //    AND `Full access` start over that existing link is refused!
    assert_eq!(
        f.core.settings.machines["studio"].access,
        MachineAccess::FullAccess,
        "existing full-access link level must be preserved while locked"
    );
    let bypass_start = Request::Session(crate::api::SessionReq::Start {
        receipt: None,
        env: Default::default(),
        folder: None,
        session: StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "remote-bypass".into(),
            args: vec!["--dangerously-skip-permissions".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        },
    });
    assert!(
        f.core
            .remote_authorize(None, "studio", None, &bypass_start)
            .is_err(),
        "Full access start through existing full-access link must be refused when Allow Full access is OFF"
    );

    // 7. Turning Allow Full access back ON allows them again (and existing full-access link works!).
    set_allow_full_access(&mut f.core, true);
    assert!(crate::machines::policy::check_allow_full_access(&f.core.home).is_ok());
    assert!(
        f.core
            .remote_authorize(None, "studio", None, &bypass_start)
            .is_ok(),
        "preserved full-access link works again once Allow Full access is turned back ON"
    );
    f.core
        .set_agent_permission(AgentKind::Claude, PermissionChoice::FullAccess, None)
        .unwrap();
}

#[test]
fn dl_a7_home_lock_keeps_acp_home_seats_at_or_below_accept_edits_when_unlocked() {
    let home = perm_home("perm-canon-home-acp");
    let mut core = Sessions::open(&home).unwrap();
    let home_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(&home_dir).unwrap();

    // Even with Allow Full access ON and ACP stored as FullAccess, a Home ACP seat stays <= AcceptEdits.
    core.set_agent_permission(
        AgentKind::Acp,
        PermissionChoice::FullAccess,
        Some("antigravity"),
    )
    .unwrap();
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: home_dir.clone(),
            worktree: false,
            label: "home-acp".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start();
    launch.home_lock = true;
    launch.apply_acp_permission().unwrap();
    assert!(launch.permission.is_empty());
    assert_eq!(launch.ran_mode.as_deref(), Some("accept-edits"));
    assert!(
        crate::caps::names_bypass(&launch.permission).is_none(),
        "Home lock: ACP Home seat must never receive bypass flags"
    );

    // Pre-existing saved Home chief `full-access` / `full-access-shell` is refused at launch when Allow Full access turns OFF.
    for chief in ["full-access", "full-access-shell"] {
        set_allow_full_access(&mut core, true);
        let mut features = BTreeMap::new();
        features.insert(
            crate::home_lock::MODE_KEY.into(),
            serde_json::Value::String(chief.into()),
        );
        core.quit_settings(LifetimePatch {
            features: Some(features),
            ..Default::default()
        })
        .unwrap();
        set_allow_full_access(&mut core, false);
        let mut chief_launch = core
            .launch(StartSession {
                account: None,
                kind: AgentKind::Claude,
                project: home_dir.clone(),
                worktree: false,
                label: "chief".into(),
                args: vec![],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .owner_start();
        let err = chief_launch.prepare_claude_home_lock().unwrap_err();
        assert!(err.contains("Allow Full access"), "{chief}: {err}");
    }
}
