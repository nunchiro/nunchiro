//! Live ACP `session/set_mode` switching, `availableModes` vs launch-only capability metadata,
//! `Allow Full access` core lock, and Home seat (`<= Accept edits`) enforcement.
use super::*;
use crate::api::{CanonicalMode, PermissionChoice, SkipPermissions};

fn acp_home(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("nunchiro-acp-mode-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let project = base.join("proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    (home, project)
}

fn fake_agent_py() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py")
}

fn approve_fake_acp(home: &Path, name: &str, log: &Path, extra_modes: &[&str]) {
    let mut args = vec![
        fake_agent_py().display().to_string(),
        log.display().to_string(),
    ];
    args.extend(extra_modes.iter().map(|s| (*s).to_string()));
    let toml = format!(
        "[[agent]]\nname = {name:?}\ncommand = \"/usr/bin/python3\"\nargs = {args:?}\nenv = []\n"
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(home, name).unwrap();
    crate::approval::grant_agent(home, name, &view.hash).unwrap();
}

fn start_acp(core: &mut Sessions, project: &Path, name: &str) -> String {
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.to_path_buf(),
            worktree: false,
            label: format!("acp-{name}"),
            args: vec![name.into()],
            model: None,
            effort: None,
            resume: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    core.spawn_acp(&launch).unwrap().id
}

fn wait_step(core: &mut Sessions, mut cond: impl FnMut(&mut Sessions) -> bool, what: &str) {
    for _ in 0..250 {
        core.refresh().unwrap();
        if cond(core) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

fn logged_methods(log: &Path, method: &str) -> Vec<serde_json::Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["method"] == method)
        .collect()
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
fn acp_live_set_mode_switches_advertised_mode() {
    let (home, project) = acp_home("live-switch");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,plan"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.permission_mode.as_deref() == Some("request-review")
                && s.canonical_mode == Some(CanonicalMode::Manual)
        },
        "initial ACP mode request-review",
    );

    // Live switch to advertised `plan` sends `session/set_mode` RPC and updates snapshot.
    core.set_mode("user", &id, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.permission_mode.as_deref() == Some("plan")
                && s.canonical_mode == Some(CanonicalMode::Plan)
        },
        "live switch to plan",
    );

    let sent = logged_methods(&log, "session/set_mode");
    assert_eq!(sent.len(), 1, "expected 1 session/set_mode RPC: {sent:?}");
    assert_eq!(sent[0]["params"]["modeId"], "plan");

    // Verify mcpServers stayed untouched as empty array on session/new.
    let opened = logged_methods(&log, "session/new");
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0]["params"]["mcpServers"], serde_json::json!([]));
}

#[test]
fn acp_launch_only_mode_updates_startup_and_marks_restart() {
    let (home, project) = acp_home("launch-only");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "antigravity", &log, &["modes:request-review,plan"]);
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::Manual)
        },
        "initial ACP handshake",
    );

    // `full-access` is NOT in availableModes (launch-only for Antigravity 1.5+): updates startup
    // permission only, sends NO session/set_mode RPC, and marks Applies after restart.
    let reply = core.set_mode("user", &id, "full-access").unwrap();
    let reply_json = serde_json::to_value(&reply).unwrap();
    assert_eq!(reply_json["applies_after_restart"], true, "{reply_json}");
    assert_eq!(reply_json["live"], false, "{reply_json}");

    let stored = core
        .settings
        .features
        .get(crate::agent_permission::FEATURE_KEY);
    assert_eq!(
        crate::agent_permission::stored_acp_choice(stored, "antigravity"),
        PermissionChoice::FullAccess
    );
    assert!(
        logged_methods(&log, "session/set_mode").is_empty(),
        "launch-only mode must never send session/set_mode"
    );

    // Live session still shows Manual (does not lie), and snapshot exposes pending_restart_mode.
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(snap.canonical_mode, Some(CanonicalMode::Manual));
    let snap_json = serde_json::to_value(&snap).unwrap();
    assert_eq!(
        snap_json["mode_state"]["pending_restart_mode"],
        "full-access"
    );
}

#[test]
fn acp_live_set_mode_refuses_full_access_when_allow_full_access_off() {
    let (home, project) = acp_home("allow-full-off");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::Manual)
        },
        "initial ACP handshake",
    );

    set_allow_full_access(&mut core, false);

    for target in ["full-access", "turbo", "bypass permissions"] {
        let err = core.set_mode("user", &id, target).unwrap_err();
        assert_eq!(err, crate::caps::ALLOW_FULL_ACCESS_REFUSAL, "{target}");
    }
    assert!(logged_methods(&log, "session/set_mode").is_empty());

    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(snap.mode_state.unwrap().skip, SkipPermissions::Locked);
}

#[test]
fn acp_home_seat_refuses_above_accept_edits_live_switch() {
    let (home, project) = acp_home("home-lock");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    // Mark as Home-locked seat (DL-A7: ACP Home seats <= Accept edits).
    core.entries.get_mut(&id).unwrap().meta.home_lock = true;

    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::Manual)
        },
        "initial ACP handshake",
    );

    for above in ["auto", "full-access", "turbo"] {
        let err = core.set_mode("user", &id, above).unwrap_err();
        assert!(
            err.contains("caps_escalation_denied"),
            "expected ceiling refusal for {above}, got: {err}"
        );
    }
    assert!(logged_methods(&log, "session/set_mode").is_empty());

    // Switching within ceiling (`accept-edits`) is allowed.
    core.set_mode("user", &id, "accept-edits").unwrap();
    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::AcceptEdits)
        },
        "Home seat switch to accept-edits",
    );
    let sent = logged_methods(&log, "session/set_mode");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["params"]["modeId"], "accept-edits");
}

#[test]
fn acp_config_options_mode_switches_live_and_unadvertised_plan_is_refused() {
    let (home, project) = acp_home("cfg-and-plan");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "opencode",
        &log,
        &["mode-config:request-review,auto"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "opencode");

    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::Manual)
        },
        "configOptions initial mode",
    );

    // Unadvertised Plan is refused (no launch flag for Plan).
    let plan_err = core.set_mode("user", &id, "plan").unwrap_err();
    assert_eq!(plan_err, "this agent does not support that mode");

    // Non-Antigravity agent without `turbo` in availableModes refuses launch-only full-access.
    let full_err = core.set_mode("user", &id, "full-access").unwrap_err();
    assert_eq!(full_err, "this agent does not support that mode");

    // Advertised `auto` via `configOptions` switches live via `session/set_config_option`.
    core.set_mode("user", &id, "auto").unwrap();
    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::Auto)
        },
        "configOptions live switch to auto",
    );
    let sent = logged_methods(&log, "session/set_config_option");
    assert!(
        sent.iter()
            .any(|m| m["params"]["configId"] == "mode" && m["params"]["value"] == "auto"),
        "expected mode set_config_option: {sent:?}"
    );
}
