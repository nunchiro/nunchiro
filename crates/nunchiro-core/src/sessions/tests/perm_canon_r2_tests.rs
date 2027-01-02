//! R2 security closure tests for PERM-CANON-01:
//! - Fable R2-M2 / Carbon R2-M1: a stored `Own` starts (and a Codex `Own` run restarts) on explicit Auto flags while
//!   Allow Full access is off, whatever the agent's own config says: a Codex `profile`, Codex `danger-full-access`
//!   without `approval_policy = "never"`, Claude `defaultMode: "dontAsk"`.
//! - Fable R2-S1 / Carbon #4: an ACP entry's `--mode auto` never raises the recorded mode above the stored choice.
//! - Fable R2-S4: a side chat still starts while locked without its own exemption from the widening check.
use super::*;
use crate::api::PermissionChoice;

fn r2_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nunchiro-r2-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    approve_fake_claude(&dir, &[]);
    dir
}

pub(super) fn set_allow_full(core: &mut Sessions, on: bool) {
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

/// HOME and the agents' config variables point at `user` while it lives, so the host's own `~/.codex` and `~/.claude`
/// never decide a test. Serialized here; nextest runs each test in its own process besides.
pub(super) struct IsolatedHome {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl IsolatedHome {
    pub(super) fn new(user: &Path) -> Self {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let vars = [
            ("HOME", user.to_path_buf()),
            ("CODEX_HOME", user.join(".codex")),
            ("CLAUDE_CONFIG_DIR", user.join(".claude")),
        ];
        let saved = vars
            .iter()
            .map(|(k, _)| (*k, std::env::var_os(k)))
            .collect();
        for (k, v) in &vars {
            fs::create_dir_all(v).unwrap();
            // SAFETY: test only, serialized by `LOCK`; restored on drop.
            unsafe { std::env::set_var(k, v) };
        }
        Self { saved, _lock: lock }
    }
}

impl Drop for IsolatedHome {
    fn drop(&mut self) {
        for (k, v) in self.saved.drain(..) {
            // SAFETY: as in `new`, still under `LOCK` (fields drop after this body).
            match v {
                Some(v) => unsafe { std::env::set_var(k, v) },
                None => unsafe { std::env::remove_var(k) },
            }
        }
    }
}

/// The rows held the limits of the real `~/.codex`.
#[test]
fn a_staffing_choice_in_a_test_reads_no_agent_folder_of_this_mac() {
    use crate::accounts::Agent;
    let home = r2_home("own-folder");
    let user = home.join("user");
    let _env = IsolatedHome::new(&user);
    // A row names the link that its read met.
    fs::create_dir(user.join("rollouts")).unwrap();
    std::os::unix::fs::symlink(user.join("rollouts"), user.join(".codex/sessions")).unwrap();
    let core = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let rows = crate::sessions::launch_plan::current_rows(&core).unwrap();
    let own = |r: &&crate::usage::Row| r.agent == Agent::Codex && r.id == "own";
    let own = rows.iter().find(own).unwrap();
    assert!(own.link.is_none(), "the read went to {:?}", own.link);
    let _ = fs::remove_dir_all(&home);
}

fn owner_prepare(
    core: &Sessions,
    kind: AgentKind,
    project: &Path,
) -> Result<(Vec<String>, Option<String>), String> {
    let launch = core
        .launch(StartSession {
            account: None,
            kind,
            project: project.to_path_buf(),
            worktree: false,
            label: "r2-own".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()?;
    Ok((launch.permission.clone(), launch.ran_mode.clone()))
}

const CODEX_PROFILE_YOLO: &str = "profile = \"yolo\"\n\n[profiles.yolo]\napproval_policy = \"never\"\n\
                                  sandbox_mode = \"danger-full-access\"\n";

pub(super) fn stub_codex(home: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let fake = home.join("bin/codex");
    fs::create_dir_all(fake.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit 0; fi\nif [ \"$1\" = app-server ]; then exec '{}'; fi\nexit 0\n",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/codex-app-server"
        )
    );
    fs::write(&fake, script).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let program = fake.display().to_string();
    let check =
        crate::approval::command_check(home, AgentKind::Codex, program, vec![], vec![]).unwrap();
    crate::approval::command_grant(home, AgentKind::Codex, check.hash.as_deref().unwrap()).unwrap();
}

#[test]
fn locked_own_start_steps_down_to_explicit_auto_whatever_the_agent_config_says() {
    let home = r2_home("own-start");
    stub_codex(&home);
    let user = home.join("user");
    let project = home.join("proj");
    fs::create_dir_all(project.join(".claude")).unwrap();
    let _env = IsolatedHome::new(&user);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Codex, PermissionChoice::Own, None)
        .unwrap();
    core.set_agent_permission(AgentKind::Claude, PermissionChoice::Own, None)
        .unwrap();
    let auto_codex = (
        vec!["--approve-for-me".to_string()],
        Some("auto".to_string()),
    );

    // Unlocked, Own still passes no flag: the agent's own config decides.
    let (permission, ran) = owner_prepare(&core, AgentKind::Codex, &project).unwrap();
    assert!(permission.is_empty(), "{permission:?}");
    assert_eq!(ran.as_deref(), Some("own"));

    set_allow_full(&mut core, false);

    // (a) Codex `config.toml` with a top-level `profile` (`resolve_own` reads it as Ask).
    fs::write(user.join(".codex/config.toml"), CODEX_PROFILE_YOLO).unwrap();
    assert_eq!(
        owner_prepare(&core, AgentKind::Codex, &project).unwrap(),
        auto_codex,
        "Codex Own with a profile must start on explicit Auto while locked"
    );

    // (b) Codex `sandbox_mode = "danger-full-access"` without `approval_policy = "never"`.
    fs::write(
        user.join(".codex/config.toml"),
        "sandbox_mode = \"danger-full-access\"\n",
    )
    .unwrap();
    assert_eq!(
        owner_prepare(&core, AgentKind::Codex, &project).unwrap(),
        auto_codex,
        "Codex Own with danger-full-access must start on explicit Auto while locked"
    );

    // (c) Claude `defaultMode: "dontAsk"`, in the user's and in the project's settings.
    let dont_ask = r#"{"permissions":{"defaultMode":"dontAsk"}}"#;
    fs::write(user.join(".claude/settings.json"), dont_ask).unwrap();
    fs::write(project.join(".claude/settings.json"), dont_ask).unwrap();
    let (permission, ran) = owner_prepare(&core, AgentKind::Claude, &project).unwrap();
    assert_eq!(permission, ["--permission-mode", "auto"], "{permission:?}");
    assert_eq!(ran.as_deref(), Some("auto"));
    assert!(crate::caps::names_bypass(&permission).is_none());
}

#[test]
fn locked_codex_own_restart_steps_down_to_explicit_auto() {
    let mut f = footer_session("perm-r2-codex-own", "\u{23f5}\u{23f5} accept edits on");
    let user = f.home.join("user");
    let project = f.home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let _env = IsolatedHome::new(&user);
    fs::write(user.join(".codex/config.toml"), CODEX_PROFILE_YOLO).unwrap();
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.kind = AgentKind::Codex;
        entry.meta.ran_mode = Some("own".into());
        entry.permission = vec![];
    }

    // Unlocked, the Own run restarts as it ran: no flag.
    let r = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, true)
        .unwrap();
    assert!(r.permission.is_empty(), "{:?}", r.permission);

    // (d) Locked: model-switch restart (`step_down_codex_own: true`) states explicit Auto and records `ran_mode = auto`;
    // failover (`step_down_codex_own: false`) keeps `permission` empty so `internal_codex_mode` gives Ask.
    set_allow_full(&mut f.core, false);
    let r = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, true)
        .unwrap();
    assert_eq!(r.permission, ["--approve-for-me"]);
    assert_eq!(r.ran_mode.as_deref(), Some("auto"));
    assert!(r.bypass_disabled);
    let r_failover = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, false)
        .unwrap();
    assert!(
        r_failover.permission.is_empty(),
        "{:?}",
        r_failover.permission
    );
    let words = f.core.restart_words(&f.id, &project).unwrap();
    assert_eq!(
        words.first().map(String::as_str),
        Some("--approve-for-me"),
        "{words:?}"
    );

    // A carried argument that already states a mode at or below Auto is kept as is, with nothing added.
    let stated = vec!["--approve-for-me".to_string()];
    f.core.entries.get_mut(&f.id).unwrap().args = Some(stated.clone());
    let words = f.core.restart_words(&f.id, &project).unwrap();
    assert_eq!(words, stated);
}

#[test]
fn acp_entry_mode_never_raises_the_recorded_mode_above_the_stored_choice() {
    use crate::agent_permission::acp_capped_ran_mode as capped;
    let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let auto = args(&["acp", "--mode", "auto"]);
    // Stored Manual: an entry's `--mode auto` does not turn on `by_mode`.
    assert_eq!(capped(&auto, Some("manual")).as_deref(), Some("manual"));
    assert_eq!(
        capped(
            &args(&["acp", "--mode=approve-for-me"]),
            Some("accept-edits")
        )
        .as_deref(),
        Some("accept-edits")
    );
    // A start that is not the owner's (and Own) records no stored mode: the entry's args never add one.
    assert_eq!(capped(&auto, None), None);
    // Lowering is kept; the stored mode stands when the argv names none.
    assert_eq!(
        capped(&args(&["acp", "--mode", "plan"]), Some("auto")).as_deref(),
        Some("plan")
    );
    assert_eq!(
        capped(&args(&["acp"]), Some("auto")).as_deref(),
        Some("auto")
    );
    assert_eq!(capped(&auto, Some("auto")).as_deref(), Some("auto"));
}

#[test]
fn locked_side_chat_starts_without_an_exemption() {
    let home = r2_home("side-chat");
    stub_codex(&home);
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full(&mut core, false);
    for (kind, first) in [
        (AgentKind::Claude, ["--permission-mode", "plan"]),
        (AgentKind::Codex, ["--sandbox", "read-only"]),
    ] {
        let launch = core
            .launch(StartSession {
                account: None,
                kind,
                project: home.clone(),
                worktree: false,
                label: String::new(),
                args: args_of(&[first[0], first[1], SIDE_CHAT_ARG]),
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .owner_start()
            .prepare();
        if let Err(e) = launch {
            assert!(!e.contains("Allow Full access"), "{kind:?}: {e}");
        }
    }
    // Carbon R3 NIT: widening flag alongside SIDE_CHAT_ARG is still refused while locked.
    let err = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: home.clone(),
            worktree: false,
            label: String::new(),
            args: args_of(&[
                "--permission-mode",
                "plan",
                SIDE_CHAT_ARG,
                "--settings=/tmp/x.json",
            ]),
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .err()
        .unwrap();
    assert!(err.contains("Allow Full access"), "{err}");
}

fn args_of(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// Fable R3-M1: non-owner Claude & Codex starts (session caller, CLI without machine, schedule, policy, lead)
// state explicit Ask while Allow Full access is off, so user config (`dontAsk`, `profile`, `danger-full-access`)
// cannot decide.
#[test]
fn locked_non_owner_claude_and_codex_starts_state_explicit_ask() {
    let home = r2_home("non-owner");
    stub_codex(&home);
    let user = home.join("user");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let _env = IsolatedHome::new(&user);
    fs::write(user.join(".codex/config.toml"), CODEX_PROFILE_YOLO).unwrap();
    fs::write(
        user.join(".claude/settings.json"),
        r#"{"permissions":{"defaultMode":"dontAsk"}}"#,
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    set_allow_full(&mut core, false);
    let caller = crate::grants::Caller {
        id: "parent-seat".into(),
        project: project.clone(),
    };

    let codex_launch = core
        .launch_as(
            Some(&caller),
            StartSession {
                account: None,
                kind: AgentKind::Codex,
                project: project.clone(),
                worktree: false,
                label: String::new(),
                args: vec![],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    assert!(
        codex_launch.permission.iter().any(|a| a == "-a")
            && codex_launch.permission.iter().any(|a| a == "on-request"),
        "expected explicit Codex Ask flags, got {:?}",
        codex_launch.permission
    );
    assert!(codex_launch.bypass_disabled);

    let claude_launch = core
        .launch_as(
            Some(&caller),
            StartSession {
                account: None,
                kind: AgentKind::Claude,
                project: project.clone(),
                worktree: false,
                label: String::new(),
                args: vec![],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    assert_eq!(
        claude_launch.permission,
        ["--permission-mode", "manual"],
        "expected explicit Claude manual flags, got {:?}",
        claude_launch.permission
    );
    assert!(claude_launch.bypass_disabled);

    let _ = fs::remove_dir_all(&home);
}

// Fable R3-M2: turning Allow Full access off must NEVER widen a non-owner Codex failover from Ask to Auto.
#[test]
fn locked_non_owner_codex_failover_stays_ask_not_auto() {
    let mut f = footer_session("perm-r3-failover", "\u{23f5}\u{23f5} accept edits on");
    let project = f.home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let acct_dir = f.home.join("accounts/codex/backup");
    fs::create_dir_all(&acct_dir).unwrap();
    fs::write(
        f.home.join("accounts.toml"),
        "version = 1\n[[accounts]]\nagent = \"codex\"\nid = \"backup\"\nlabel = \"backup\"\n",
    )
    .unwrap();
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.kind = AgentKind::Codex;
        entry.meta.project = project.clone();
        entry.meta.cwd = project.clone();
        entry.meta.agent_session_id = Some("codex-thread-1".into());
        entry.permission = vec![];
    }
    set_allow_full(&mut f.core, false);
    let meta = f.core.entries.get(&f.id).unwrap().meta.clone();
    let caller = crate::grants::Caller {
        id: "parent-seat".into(),
        project: project.clone(),
    };
    let (launch, _args) = super::failover::build_failover_launch_for_test(
        &f.core,
        false,
        Some(&caller),
        &meta,
        Some(&[]),
        crate::accounts::Agent::Codex,
        "backup",
        false,
    )
    .unwrap();
    assert!(
        !launch.permission.iter().any(|a| a == "--approve-for-me"),
        "failover widened to Auto while locked: {:?}",
        launch.permission
    );
    assert!(
        launch.permission.iter().any(|a| a == "-a")
            && launch.permission.iter().any(|a| a == "on-request"),
        "expected explicit Ask flags on locked Codex failover, got {:?}",
        launch.permission
    );

    // Carbon R3-M2: a locked model-switch restart of a read-only or `ask` Codex seat stays at read-only Ask / Ask,
    // never widened to `--approve-for-me`.
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.ran_mode = Some("ask".into());
        entry.permission = vec![];
    }
    let ask_r = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, true)
        .unwrap();
    assert!(
        !ask_r.permission.iter().any(|a| a == "--approve-for-me"),
        "ask Codex restart widened to Auto: {:?}",
        ask_r.permission
    );
    assert!(ask_r.permission.iter().any(|a| a == "on-request"));

    f.core.entries.get_mut(&f.id).unwrap().meta.read_only = true;
    f.core.entries.get_mut(&f.id).unwrap().meta.ran_mode = Some("own".into());
    let ro_r = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, true)
        .unwrap();
    assert!(
        !ro_r.permission.iter().any(|a| a == "--approve-for-me"),
        "read-only Codex restart widened to Auto: {:?}",
        ro_r.permission
    );
    assert!(
        ro_r.permission.iter().any(|a| a == "read-only"),
        "expected read-only sandbox on read-only Codex restart: {:?}",
        ro_r.permission
    );
}

#[test]
fn live_claude_preserves_canonical_mode_when_footer_transiently_absent() {
    let mut f = footer_session("claude-canon-transient", "");
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.ran_mode = Some("bypass permissions".into());
        entry.observer.footer_seen = true;
    }
    let meta = f.core.entries[&f.id].meta.clone();
    let snap = f.core.snapshot_session(&meta);
    assert_eq!(
        snap.permission_mode, None,
        "transiently missing footer keeps permission_mode None"
    );
    assert_eq!(
        snap.canonical_mode,
        Some(crate::api::CanonicalMode::FullAccess),
        "live Claude with footer_seen and no active walk preserves ran_mode for canonical_mode"
    );

    // While a mode walk is actively changing the mode, canonical_mode must not report the stale ran_mode.
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.walk = Some(Walk {
            target: "manual".into(),
            start: "bypass permissions".into(),
            before: "bypass permissions".into(),
            chosen: false,
            failure: None,
            sent: std::time::Instant::now(),
            keys: 0,
        });
    }
    let snap_walking = f.core.snapshot_session(&meta);
    assert_eq!(
        snap_walking.canonical_mode, None,
        "active mode walk must not expose stale ran_mode as canonical_mode"
    );
}

#[test]
fn live_claude_unknown_footer_mode_fails_closed_even_with_ran_mode() {
    let mut f = footer_session(
        "claude-canon-unknown",
        "  \u{23f5}\u{23f5} something new on (shift+tab to cycle)",
    );
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.ran_mode = Some("bypass permissions".into());
        entry.observer.footer_seen = true;
    }
    let meta = f.core.entries[&f.id].meta.clone();
    let snap = f.core.snapshot_session(&meta);
    assert_eq!(snap.permission_mode, None);
    assert_eq!(
        snap.canonical_mode, None,
        "unknown footer mode must fail closed instead of falling back to stale ran_mode"
    );
    // For the sessions that this one leads it counts as Ask, until the footer shows a mode that the core knows.
    f.core.observe().unwrap();
    let meta = &f.core.entries[&f.id].meta;
    assert_eq!(meta.start_mode, Some(PermissionChoice::Ask));
    assert_eq!(meta.ran_mode.as_deref(), Some("bypass permissions"));
}

#[test]
fn typed_codex_permission_mode_preserves_ran_mode_hooks_and_handoff_ceiling() {
    use crate::api::CanonicalMode;
    let home = r2_home("codex-typed-mode-chain");
    stub_codex(&home);
    let user = home.join("user");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let _env = IsolatedHome::new(&user);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Codex, PermissionChoice::FullAccess, None)
        .unwrap();
    core.set_agent_permission(AgentKind::Claude, PermissionChoice::FullAccess, None)
        .unwrap();

    // Even with Allow Full access OFF and stored Codex explicitly FullAccess, clamped non-full-access
    // typed modes (Manual, Plan, Auto) prepare cleanly while FullAccess strictly fails closed.
    set_allow_full(&mut core, false);
    let mk = |mode: Option<CanonicalMode>| StartSession {
        account: None,
        kind: AgentKind::Codex,
        project: project.clone(),
        worktree: false,
        label: "typed-codex".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: mode.map(Into::into),
    };
    let locked_full = core
        .launch(mk(Some(CanonicalMode::FullAccess)))
        .owner_start()
        .prepare();
    assert!(
        locked_full.is_err(),
        "typed FullAccess must fail closed while Allow Full access is off"
    );
    let locked_plan = core
        .launch(mk(Some(CanonicalMode::Plan)))
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(locked_plan.ran_mode.as_deref(), Some("plan"));
    assert_eq!(locked_plan.codex_read_only, Some(true));
    assert_eq!(locked_plan.codex_hooks_clear, Some(true));

    let locked_auto = core
        .launch(mk(Some(CanonicalMode::Auto)))
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(locked_auto.ran_mode.as_deref(), Some("auto"));
    assert_eq!(locked_auto.permission, ["--approve-for-me"]);
    assert_eq!(locked_auto.codex_hooks_clear, Some(true));

    // Full chain: Claude in Manual -> fresh switch to Codex via typed Manual mode ->
    // ran_mode == "ask", Nunchiro Codex hooks stay enabled (codex_hooks_clear == Some(true), start.args empty),
    // AND a subsequent handoff to Claude/ACP enforces the non-Full-access ceiling even when Allow Full access is ON!
    set_allow_full(&mut core, true);
    let codex_launch = core
        .launch(mk(Some(CanonicalMode::Manual)))
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(codex_launch.ran_mode.as_deref(), Some("ask"));
    assert!(codex_launch.start.args.is_empty());
    assert_eq!(
        codex_launch.permission,
        [
            "-a",
            "on-request",
            "-s",
            "workspace-write",
            "-c",
            "approvals_reviewer=user",
        ]
    );
    assert_eq!(
        codex_launch.codex_hooks_clear,
        Some(true),
        "typed Codex mode must keep start.args empty so Nunchiro's Codex hooks install normally"
    );

    // Start the Codex session in the registry and verify handoff ceiling to Claude and ACP with Allow Full access ON.
    let started = core.start(&codex_launch).unwrap();
    assert_eq!(started.permission_mode.as_deref(), Some("ask"));
    assert_eq!(started.canonical_mode, Some(CanonicalMode::Manual));

    let ceiling = super::handoff::source_permission_ceiling(&core, &[], &started.id).unwrap();
    assert_eq!(
        ceiling,
        PermissionChoice::Ask,
        "subsequent handoff from typed-Ask Codex must keep Ask ceiling even with Allow Full access ON"
    );

    // Handoff to Claude must clamp to manual (never bypass permissions).
    let (_, claude_res) = super::handoff::handoff_target_for_item(
        &mut core,
        &started.id,
        AgentKind::Claude,
        None,
        super::handoff::Pick::default(),
        false,
        &[],
    )
    .unwrap();
    let claude_handoff = claude_res.expect_err("expected new Claude launch");
    assert_eq!(claude_handoff.ran_mode.as_deref(), Some("manual"));
    assert!(
        crate::caps::names_bypass(&claude_handoff.permission).is_none(),
        "Claude handoff must never widen to bypass: {:?}",
        claude_handoff.permission
    );

    // Handoff to ACP must enforce strict Manual ceiling.
    let (_, acp_res) = super::handoff::handoff_target_for_item(
        &mut core,
        &started.id,
        AgentKind::Acp,
        Some("acme"),
        super::handoff::Pick::default(),
        false,
        &[],
    )
    .unwrap();
    let acp_handoff = acp_res.expect_err("expected new ACP launch");
    assert_eq!(
        acp_handoff.strict_acp_mode_ceiling,
        Some(CanonicalMode::Manual),
        "ACP handoff must carry Manual ceiling"
    );
    assert_eq!(acp_handoff.ran_mode.as_deref(), Some("manual"));
    let _ = core.stop();

    // Attached short forms in raw args are recognized as codex_stated and widening above auto stays rejected.
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    assert_eq!(
        crate::agent_permission::codex_mode(PermissionChoice::Ask, &s(&["-anever"])),
        None
    );
    assert_eq!(
        crate::agent_permission::codex_mode(PermissionChoice::Ask, &s(&["-sread-only"])),
        None
    );
    assert!(super::launch::widens_above_auto(
        AgentKind::Codex,
        &s(&["-a", "on-request", "-s", "workspace-write"])
    ));
}

#[test]
fn home_lock_and_internal_no_mcp_codex_refuse_typed_permission_mode() {
    use crate::api::CanonicalMode;
    let home = r2_home("home-lock-no-mcp-typed");
    stub_codex(&home);
    let user = home.join("user");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let _env = IsolatedHome::new(&user);
    let core = Sessions::open(&home).unwrap();

    // 1. Claude Home-locked seat must refuse typed permission_mode (matching raw --permission-mode).
    let claude_home = core
        .launch(StartSession {
            kind: AgentKind::Claude,
            project: seat.clone(),
            permission_mode: Some(CanonicalMode::Manual.into()),
            ..StartSession::empty(AgentKind::Claude, seat.clone())
        })
        .owner_start()
        .prepare();
    assert_eq!(
        claude_home.err().as_deref(),
        Some(
            "permission_mode: a Home seat runs with the mode in Settings > Permissions & Approvals and its lock; this argument is not taken"
        ),
        "Claude Home-locked seat must refuse typed permission_mode with the typed guard message"
    );

    // 2. Codex Home-locked seat must refuse typed permission_mode instead of overwriting it with Ask.
    let codex_home = core
        .launch(StartSession {
            kind: AgentKind::Codex,
            project: seat.clone(),
            permission_mode: Some(CanonicalMode::Plan.into()),
            ..StartSession::empty(AgentKind::Codex, seat.clone())
        })
        .owner_start()
        .prepare();
    assert_eq!(
        codex_home.err().as_deref(),
        Some(
            "permission_mode: a Home seat runs with its Home lock; a custom permission mode is not taken"
        ),
        "Codex Home-locked seat must refuse typed permission_mode with the typed guard message"
    );

    // 3. Internal no-MCP Codex start must refuse typed permission_mode instead of silently dropping it.
    let no_mcp_codex = core
        .launch(StartSession {
            kind: AgentKind::Codex,
            project: project.clone(),
            args: vec![crate::api::NO_MCP_ARG.into()],
            permission_mode: Some(CanonicalMode::Plan.into()),
            ..StartSession::empty(AgentKind::Codex, project.clone())
        })
        .owner_start()
        .prepare();
    assert_eq!(
        no_mcp_codex.err().as_deref(),
        Some(
            "permission_mode: an internal no-MCP Codex session runs in Ask mode; a custom permission mode is not taken"
        ),
        "internal no-MCP Codex start must refuse typed permission_mode with the typed guard message"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn an_acp_home_seat_refuses_a_named_mode() {
    use crate::api::CanonicalMode;
    let home = r2_home("acp-home-lock-non-owner");
    let user = home.join("user");
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let _env = IsolatedHome::new(&user);
    let _seatbelt = crate::sandbox::daily::override_seatbelt_available(true);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("opencode"))
        .unwrap();

    // Non-owner ACP start in the Home seat with typed permission_mode must be refused.
    let caller = crate::grants::Caller {
        id: "worker-seat".into(),
        project: seat.clone(),
    };
    let non_owner_err = core
        .launch_as(
            Some(&caller),
            StartSession {
                kind: AgentKind::Acp,
                project: seat.clone(),
                args: vec!["opencode".into()],
                permission_mode: Some(CanonicalMode::Manual.into()),
                ..StartSession::empty(AgentKind::Acp, seat.clone())
            },
            false,
        )
        .unwrap()
        .prepare()
        .err()
        .expect("non-owner ACP Home-locked start with typed permission_mode must fail");
    assert!(non_owner_err.contains("is not taken"), "{non_owner_err}");

    let owner = core
        .launch(StartSession {
            kind: AgentKind::Acp,
            project: seat.clone(),
            args: vec!["opencode".into()],
            permission_mode: Some(CanonicalMode::Manual.into()),
            ..StartSession::empty(AgentKind::Acp, seat.clone())
        })
        .owner_start();
    let refused = owner.prepare().err().expect("Home takes no named mode");
    assert!(refused.contains("is not taken"), "{refused}");

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn typed_permission_mode_guards_cover_tokens_locked_seat_non_owner_capped_side_ro_shell_and_acp() {
    use crate::api::{CanonicalMode, Request, SessionReq};
    use crate::machines::MachineAccess;

    let home = r2_home("typed-mode-guards");
    stub_codex(&home);
    let user = home.join("user");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let _env = IsolatedHome::new(&user);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Codex, PermissionChoice::FullAccess, None)
        .unwrap();
    core.set_agent_permission(AgentKind::Claude, PermissionChoice::FullAccess, None)
        .unwrap();
    set_allow_full(&mut core, true);

    // 1. Token refusal (tokens.rs:111-112).
    let (tok, _secret) =
        crate::tokens::create(&home, crate::tokens::Scope::Full, Some(&project), None).unwrap();
    let token_caller = crate::grants::Caller {
        id: format!("{}{}", crate::tokens::CALLER, tok.id),
        project: project.clone(),
    };
    let start_req = |kind: AgentKind, proj: &Path, mode: Option<CanonicalMode>| {
        Request::Session(SessionReq::Start {
            session: StartSession {
                permission_mode: mode.map(Into::into),
                ..StartSession::empty(kind, proj.to_path_buf())
            },
            folder: None,
            env: BTreeMap::new(),
            receipt: None,
        })
    };
    let tok_err = core
        .check_agent(
            &token_caller,
            &start_req(AgentKind::Claude, &project, Some(CanonicalMode::Manual)),
        )
        .unwrap_err();
    assert!(
        tok_err.contains("without launch arguments"),
        "token must refuse typed permission_mode, got: {tok_err}"
    );

    // 2. Locked seat refusal (agent_calls.rs:255).
    let locked_launch = core
        .launch(StartSession::empty(AgentKind::Claude, seat.clone()))
        .owner_start()
        .prepare()
        .unwrap();
    let locked_session = core.start(&locked_launch).unwrap();
    let locked_caller = crate::grants::Caller {
        id: locked_session.id.clone(),
        project: seat.clone(),
    };
    let locked_err = core
        .check_agent(
            &locked_caller,
            &start_req(AgentKind::Claude, &seat, Some(CanonicalMode::Manual)),
        )
        .unwrap_err();
    assert!(
        locked_err.contains("chief of staff's seat"),
        "locked seat must refuse typed permission_mode, got: {locked_err}"
    );

    // 3. Non-owner refusal (launch.rs:646-647).
    let non_owner_caller = crate::grants::Caller {
        id: "worker-seat".into(),
        project: project.clone(),
    };
    let non_owner_err = core
        .launch_as(
            Some(&non_owner_caller),
            StartSession {
                permission_mode: Some(CanonicalMode::Manual.into()),
                ..StartSession::empty(AgentKind::Codex, project.clone())
            },
            false,
        )
        .unwrap()
        .prepare()
        .err()
        .unwrap();
    assert_eq!(non_owner_err, "operation not granted");

    // 4. Capped machine branch (launch.rs:1127-1168) + accurate refusal wording.
    let cap_err = core
        .launch(StartSession {
            permission_mode: Some(CanonicalMode::Auto.into()),
            ..StartSession::empty(AgentKind::Codex, project.clone())
        })
        .on_machine(Some(MachineAccess::ApprovalRequired))
        .prepare()
        .err()
        .unwrap();
    assert!(
        cap_err.contains("capped below Full access"),
        "expected cap refusal, got: {cap_err}"
    );
    assert!(
        !cap_err.contains("start arguments"),
        "typed permission_mode cap refusal must not falsely blame start arguments: {cap_err}"
    );

    let cap_full_err = core
        .launch(StartSession {
            permission_mode: Some(CanonicalMode::FullAccess.into()),
            ..StartSession::empty(AgentKind::Claude, project.clone())
        })
        .on_machine(Some(MachineAccess::Auto))
        .prepare()
        .err()
        .unwrap();
    assert!(cap_full_err.contains("capped below Full access"));
    assert!(!cap_full_err.contains("start arguments"));

    let cap_codex_ok = core
        .launch(StartSession {
            permission_mode: Some(CanonicalMode::Plan.into()),
            ..StartSession::empty(AgentKind::Codex, project.clone())
        })
        .on_machine(Some(MachineAccess::AutoAcceptEdits))
        .prepare()
        .unwrap();
    assert_eq!(cap_codex_ok.ran_mode.as_deref(), Some("plan"));
    assert!(cap_codex_ok.bypass_disabled);

    let cap_claude_ok = core
        .launch(StartSession {
            permission_mode: Some(CanonicalMode::Manual.into()),
            ..StartSession::empty(AgentKind::Claude, project.clone())
        })
        .on_machine(Some(MachineAccess::AutoAcceptEdits))
        .prepare()
        .unwrap();
    assert_eq!(cap_claude_ok.ran_mode.as_deref(), Some("manual"));
    assert!(cap_claude_ok.bypass_disabled);
    assert!(
        !cap_claude_ok
            .permission
            .iter()
            .any(|a| a == crate::agent_permission::ALLOW_SKIP),
        "capped Claude launch must not include ALLOW_SKIP: {:?}",
        cap_claude_ok.permission
    );

    // 5. Side chat (launch.rs:404), read-only & Shell (launch.rs:373-381).
    let side_err = core
        .launch(StartSession {
            args: args_of(&["--permission-mode", "plan", SIDE_CHAT_ARG]),
            permission_mode: Some(CanonicalMode::Plan.into()),
            ..StartSession::empty(AgentKind::Claude, project.clone())
        })
        .owner_start()
        .prepare()
        .err()
        .unwrap();
    assert_eq!(side_err, "invalid temporary Side chat launch");

    let shell_err = core
        .launch(StartSession {
            permission_mode: Some(CanonicalMode::Manual.into()),
            ..StartSession::empty(AgentKind::Shell, project.clone())
        })
        .owner_start()
        .prepare()
        .err()
        .unwrap();
    assert_eq!(shell_err, "operation not granted");

    let ro_err = core
        .launch(StartSession {
            args: vec![crate::api::READ_ONLY_ARG.into()],
            permission_mode: Some(CanonicalMode::Manual.into()),
            ..StartSession::empty(AgentKind::Codex, project.clone())
        })
        .owner_start()
        .prepare()
        .err()
        .unwrap();
    assert_eq!(
        ro_err,
        "read-only session cannot use writable sandbox flags"
    );

    let ro_plan_ok = core
        .launch(StartSession {
            args: vec![crate::api::READ_ONLY_ARG.into()],
            permission_mode: Some(CanonicalMode::Plan.into()),
            ..StartSession::empty(AgentKind::Codex, project.clone())
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(ro_plan_ok.ran_mode.as_deref(), Some("plan"));

    // 6. ACP meet (launch.rs:970-979).
    let run_acp = |core: &Sessions, mode: CanonicalMode| -> Option<String> {
        let mut launch = core
            .launch(StartSession {
                args: vec!["acme".into()],
                permission_mode: Some(mode.into()),
                ..StartSession::empty(AgentKind::Acp, project.clone())
            })
            .owner_start();
        launch.apply_acp_permission().unwrap();
        launch.ran_mode.clone()
    };
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("acme"))
        .unwrap();
    assert_eq!(
        run_acp(&core, CanonicalMode::Manual).as_deref(),
        Some("manual")
    );

    core.set_agent_permission(AgentKind::Acp, PermissionChoice::AcceptEdits, Some("acme"))
        .unwrap();
    assert_eq!(
        run_acp(&core, CanonicalMode::Auto).as_deref(),
        Some("accept-edits"),
        "ACP meet must not widen above stored AcceptEdits"
    );

    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("acme"))
        .unwrap();
    assert_eq!(
        run_acp(&core, CanonicalMode::Manual).as_deref(),
        Some("manual"),
        "ACP meet must narrow stored Auto down to Manual"
    );

    core.set_agent_permission(AgentKind::Acp, PermissionChoice::FullAccess, Some("acme"))
        .unwrap();
    set_allow_full(&mut core, false);
    assert_eq!(
        run_acp(&core, CanonicalMode::Auto).as_deref(),
        Some("auto"),
        "ACP meet with stored FullAccess and Allow Full access OFF clamps to Auto"
    );

    let _ = core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// The setting is the start value of a new conversation, no limit for the mode that the user names.
#[test]
fn a_named_mode_of_a_new_conversation_begins_as_named() {
    use crate::api::CanonicalMode as M;
    use crate::caps::canonical::{from_native, to_choice};
    use crate::machines::MachineAccess;
    use PermissionChoice as P;
    let home = r2_home("named-mode");
    stub_codex(&home);
    let log = home.join("acp.log");
    super::acp_perm_mode_tests::approve_fake_acp(&home, "acme", &log, &[]);
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let _env = IsolatedHome::new(&home.join("user"));
    let mut core = Sessions::open(&home).unwrap();
    let start = |kind: AgentKind, mode: M| StartSession {
        args: (kind == AgentKind::Acp)
            .then(|| "acme".into())
            .into_iter()
            .collect(),
        permission_mode: Some(picked(mode)),
        ..StartSession::empty(kind, project.clone())
    };
    let begins = |launch: Launch| {
        let launch = launch.prepare()?;
        let mode = from_native(launch.start.kind, launch.ran_mode.as_deref().unwrap()).unwrap();
        if launch.start.kind != AgentKind::Acp {
            assert_eq!(launch.stated_mode(), Some(to_choice(mode)));
        }
        if launch.start.kind == AgentKind::Codex && launch.start.args.is_empty() {
            assert_eq!(launch.codex_hooks_clear, Some(true));
        }
        Ok::<_, String>((mode, launch.permission.clone()))
    };
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let agent = (kind == AgentKind::Acp).then_some("acme");
        core.set_agent_permission(kind, P::Ask, agent).unwrap();
        for mode in [M::Manual, M::AcceptEdits, M::Plan, M::Auto, M::FullAccess] {
            let want = match (kind, mode) {
                (AgentKind::Codex, M::AcceptEdits) => M::Manual,
                (AgentKind::Acp, M::FullAccess) => M::Auto, // this agent has no skip flag
                _ => mode,
            };
            let launch = || core.launch(start(kind, mode));
            for (way, launch) in [
                ("window", launch().owner_start()),
                ("command line", launch().owner_terminal()),
            ] {
                let (got, words) = begins(launch).unwrap();
                assert_eq!(got, want, "{kind:?} {mode:?}, {way}");
                // The setting Ask keeps Full access out of Claude's cycle of modes.
                let cycles = words
                    .iter()
                    .any(|w| w == crate::agent_permission::ALLOW_SKIP);
                assert!(
                    !cycles || matches!(mode, M::AcceptEdits | M::Auto),
                    "{words:?}"
                );
            }
        }
        // Where the setting still limits: a mode that the window only keeps, an earlier conversation, and another Mac.
        let mut kept = start(kind, M::Auto);
        kept.permission_mode = Some(serde_json::from_str("\"auto\"").unwrap());
        let full = Some(MachineAccess::FullAccess);
        let auto = || start(kind, M::Auto);
        let resumed = StartSession {
            resume: Some("0f0f0f0f-1111-4222-8333-444444444444".into()),
            ..auto()
        };
        let mut words = auto();
        words.args.push("--continue".into());
        for (way, launch) in [
            ("kept", core.launch(kept).owner_start()),
            ("resume", core.launch(resumed).owner_start()),
            ("words", core.launch(words).owner_start()),
            (
                "link",
                core.launch(auto()).owner_terminal().on_machine(full),
            ),
            ("agent of another Mac", core.launch(auto()).on_machine(full)),
        ] {
            assert_eq!(begins(launch).unwrap().0, M::Manual, "{kind:?}, {way}");
        }
    }
    set_allow_full(&mut core, false);
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let full = core.launch(start(kind, M::FullAccess)).owner_start();
        let refused = begins(full).unwrap_err();
        assert_eq!(refused, crate::caps::ALLOW_FULL_ACCESS_REFUSAL);
    }
    let _ = fs::remove_dir_all(&home);
}

/// The user's own pick, as the window sends it.
fn picked(mode: crate::api::CanonicalMode) -> crate::api::StartMode {
    serde_json::from_value(serde_json::json!({ "picked": mode })).unwrap()
}

/// The user's saved command for `kind`.
fn saves_command(home: &Path, kind: AgentKind, words: &[&str]) {
    if kind == AgentKind::Claude {
        super::approve_fake_claude(home, words);
        return;
    }
    stub_codex(home);
    let program = home.join("bin/codex").display().to_string();
    let saved = words.iter().map(|word| word.to_string()).collect();
    let check = crate::approval::command_check(home, kind, program, saved, vec![]);
    let hash = check.unwrap().hash.unwrap();
    crate::approval::command_grant(home, kind, &hash).unwrap();
}

/// The saved command names a mode. The pick of this start and the Full access of a Lead win over it. In a conversation
/// that goes on both only lower it, and Plan stays Plan. A mode that the window keeps only lowers it too.
#[test]
fn a_pick_wins_over_the_mode_of_the_saved_command() {
    use crate::api::CanonicalMode as M;
    use PermissionChoice as P;
    let claude = |mode| vec!["--permission-mode", mode];
    let (auto, goes_on) = (vec!["--approve-for-me"], ["--continue"]);
    for (kind, words, pick, lead) in [
        (AgentKind::Claude, claude("auto"), P::Ask, P::FullAccess),
        (AgentKind::Codex, auto.clone(), P::Ask, P::FullAccess),
        (
            AgentKind::Claude,
            [&claude("auto")[..], &goes_on].concat(),
            P::Ask,
            P::Auto,
        ),
        (
            AgentKind::Codex,
            [&["resume", "--last"], &auto[..]].concat(),
            P::Ask,
            P::Auto,
        ),
        (
            AgentKind::Claude,
            [&claude("plan")[..], &goes_on].concat(),
            P::Ask,
            P::Ask,
        ),
        (
            AgentKind::Codex,
            vec!["--sandbox", "read-only", "resume", "--last"],
            P::Ask,
            P::Ask,
        ),
    ] {
        let home = r2_home("saved-mode");
        let _env = IsolatedHome::new(&home.join("user"));
        saves_command(&home, kind, &words);
        let project = home.join("proj");
        fs::create_dir_all(&project).unwrap();
        let mut core = Sessions::open(&home).unwrap();
        set_allow_full(&mut core, true);
        core.set_agent_permission(kind, P::FullAccess, None)
            .unwrap();
        let start = |permission_mode| StartSession {
            permission_mode,
            ..StartSession::empty(kind, project.clone())
        };
        let picks = core.launch(start(Some(picked(M::Manual)))).owner_start();
        let leads = core.launch(start(None)).owner_start();
        let leads = leads.starts_lead(&core, None, Default::default());
        let keeps = core.launch(start(Some(M::Manual.into()))).owner_start();
        let plan = ["plan", "read-only"].iter().any(|w| words.contains(w));
        for (launch, want) in [(picks, pick), (leads, lead), (keeps, P::Ask)] {
            let launch = launch.prepare().unwrap();
            assert_eq!(launch.stated_mode(), Some(want), "{words:?}");
            let ran = launch.ran_mode.as_deref();
            assert_eq!(ran == Some("plan"), plan, "{words:?}: {ran:?}");
        }
        let _ = fs::remove_dir_all(&home);
    }
}

/// A word of the saved command continues the last conversation of the folder, and nobody names its id. It was in Plan.
#[test]
fn a_saved_word_that_continues_a_chat_in_plan_keeps_plan() {
    for (kind, words) in [
        (AgentKind::Claude, vec!["--continue"]),
        (AgentKind::Codex, vec!["resume", "--last"]),
    ] {
        let home = r2_home("saved-plan");
        let _env = IsolatedHome::new(&home.join("user"));
        saves_command(&home, kind, &words);
        let project = home.join("proj");
        fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap();
        let mut core = Sessions::open(&home).unwrap();
        set_allow_full(&mut core, true);
        core.set_agent_permission(kind, PermissionChoice::FullAccess, None)
            .unwrap();
        let mut row = crate::sessions::tests_seed_meta("old", kind, &project, false, false, None);
        row.ran_mode = Some("plan".into());
        row.state = crate::api::SessionState::Exited;
        core.insert_test_entry(row);
        let auto = crate::api::CanonicalMode::Auto;
        let start = |permission_mode| {
            let start = StartSession {
                permission_mode,
                ..StartSession::empty(kind, project.clone())
            };
            core.launch(start).owner_start()
        };
        for (way, launch) in [
            ("pick", start(Some(picked(auto)))),
            ("kept", start(Some(auto.into()))),
            (
                "Lead",
                start(None).starts_lead(&core, None, Default::default()),
            ),
        ] {
            let launch = launch.prepare().unwrap();
            let now = launch.settled(&core, &launch.start.args).0;
            assert_eq!(now.ran_mode.as_deref(), Some("plan"), "{kind:?}, {way}");
            let all = [now.permission, now.approved_args].concat();
            assert!(words.iter().all(|w| all.iter().any(|a| a == w)), "{all:?}");
            assert!(!all.iter().any(|w| w == "workspace-write"), "{all:?}");
        }
        let _ = fs::remove_dir_all(&home);
    }
}

/// Words in the saved command can continue an earlier conversation: the setting stays the limit, also for a Lead.
#[test]
fn saved_words_that_continue_a_conversation_stay_under_the_setting() {
    for (kind, words) in [
        (AgentKind::Codex, ["resume", "--last"]),
        (AgentKind::Codex, ["fork", "--last"]),
        (AgentKind::Claude, ["--continue", "--fork-session"]),
    ] {
        let home = r2_home("saved-words");
        let _env = IsolatedHome::new(&home.join("user"));
        saves_command(&home, kind, &words);
        let project = home.join("proj");
        fs::create_dir_all(&project).unwrap();
        let mut core = Sessions::open(&home).unwrap();
        core.set_agent_permission(kind, PermissionChoice::Ask, None)
            .unwrap();
        let start = StartSession {
            permission_mode: Some(picked(crate::api::CanonicalMode::Auto)),
            ..StartSession::empty(kind, project)
        };
        let launch = || core.launch(start.clone()).owner_start();
        for (way, launch) in [
            ("pick", launch()),
            (
                "Lead",
                launch().starts_lead(&core, None, Default::default()),
            ),
        ] {
            let launch = launch.prepare().unwrap();
            let all = [&launch.permission[..], &launch.approved_args].concat();
            assert!(words.iter().all(|w| all.iter().any(|a| a == w)), "{all:?}");
            assert_eq!(
                launch.stated_mode(),
                Some(PermissionChoice::Ask),
                "{words:?}, {way}"
            );
        }
        let _ = fs::remove_dir_all(&home);
    }
}

/// The mode that `start_choice` names is the one in which the session begins.
#[test]
fn the_first_mode_of_the_rule_begins_as_named() {
    use crate::api::CanonicalMode as M;
    use crate::caps::{canonical, start_choice::start_choice};
    use PermissionChoice as P;
    let home = r2_home("first-mode");
    stub_codex(&home);
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let _env = IsolatedHome::new(&home.join("user"));
    let mut core = Sessions::open(&home).unwrap();
    for kind in [AgentKind::Claude, AgentKind::Codex] {
        let all = [M::Manual, M::AcceptEdits, M::Plan, M::Auto, M::FullAccess];
        let offered: Vec<M> = all
            .into_iter()
            .filter(|mode| canonical::supports(kind, *mode))
            .collect();
        for setting in [P::Own, P::Ask, P::AcceptEdits, P::Auto, P::FullAccess] {
            set_allow_full(&mut core, true);
            core.set_agent_permission(kind, setting, None).unwrap();
            for allow in [true, false] {
                set_allow_full(&mut core, allow);
                let first = start_choice(kind, setting, allow, Some(&offered), None).first;
                let start = StartSession {
                    permission_mode: first.map(picked),
                    ..StartSession::empty(kind, project.clone())
                };
                let launch = core.launch(start).owner_start().prepare().unwrap();
                let ran = launch.ran_mode.as_deref();
                let ran = ran.and_then(|mode| canonical::from_native(kind, mode));
                assert_eq!(ran, first, "{kind:?}, {setting:?}, {allow}");
            }
        }
    }
    let _ = fs::remove_dir_all(&home);
}

/// Plan does less than Manual, and an ACP agent that has it gets it at its start.
#[test]
fn an_acp_agent_begins_in_the_named_plan() {
    use super::acp_perm_mode_tests::{acp_home, approve_fake_acp, logged_methods, wait_step};
    use crate::api::CanonicalMode as M;
    let (home, project) = acp_home("named-plan");
    let log = home.join("agent.log");
    let modes = ["modes:request-review,accept-edits,plan"];
    approve_fake_acp(&home, "acme", &log, &modes);
    let mut core = Sessions::open(&home).unwrap();
    let start = StartSession {
        args: vec!["acme".into()],
        permission_mode: Some(picked(M::Plan)),
        ..StartSession::empty(AgentKind::Acp, project)
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let id = core.spawn_acp(&launch).unwrap().id;
    wait_step(
        &mut core,
        |c| {
            let acp = c.entries[&id].acp.as_ref().unwrap();
            acp.ready() && acp.reported_mode() == Some("plan")
        },
        "Plan",
    );
    let sent = logged_methods(&log, "session/set_mode");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["params"]["modeId"], "plan");
    assert_eq!(core.entries[&id].meta.ran_mode.as_deref(), Some("plan"));
    core.stop().unwrap();
}
