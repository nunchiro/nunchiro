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
            permission_mode: None,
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

#[test]
fn remote_origin_authorize_enforces_allow_full_and_link_ceiling_on_set_mode() {
    let (home, _project) = acp_home("remote-origin");
    let mut core = Sessions::open(&home).unwrap();
    let set = |mode: &str| {
        Request::Permission(crate::api::PermissionReq::SetMode {
            id: "s1".into(),
            mode: mode.into(),
        })
    };
    let set_access = |c: &mut Sessions, access: crate::machines::MachineAccess| {
        c.settings.machines.insert(
            "peer".into(),
            crate::machines::Config {
                access,
                ..Default::default()
            },
        );
    };

    // Origin Allow Full access == false refuses ACP and Claude full-access aliases.
    set_access(&mut core, crate::machines::MachineAccess::FullAccess);
    set_allow_full_access(&mut core, false);
    for alias in ["full-access", "turbo", "yolo", "bypass permissions"] {
        let err = core
            .remote_authorize(None, "peer", None, &set(alias))
            .unwrap_err();
        assert_eq!(err, crate::caps::ALLOW_FULL_ACCESS_REFUSAL, "{alias}");
    }

    // Origin Allow Full access == true, LinkAccess capped below FullAccess refuses escalations and unknown modes.
    set_allow_full_access(&mut core, true);
    set_access(&mut core, crate::machines::MachineAccess::ApprovalRequired);
    for mode in [
        "accept-edits",
        "accept edits",
        "auto",
        "full-access",
        "turbo",
        "mystery",
    ] {
        let err = core
            .remote_authorize(None, "peer", None, &set(mode))
            .unwrap_err();
        assert!(
            err.contains("caps_escalation_denied"),
            "ApprovalRequired must refuse {mode}: {err}"
        );
    }
    assert!(
        core.remote_authorize(None, "peer", None, &set("manual"))
            .is_ok()
    );

    set_access(&mut core, crate::machines::MachineAccess::AutoAcceptEdits);
    for mode in [
        "auto",
        "full-access",
        "turbo",
        "bypass permissions",
        "mystery",
    ] {
        let err = core
            .remote_authorize(None, "peer", None, &set(mode))
            .unwrap_err();
        assert!(
            err.contains("caps_escalation_denied"),
            "AutoAcceptEdits must refuse {mode}: {err}"
        );
    }
    assert!(
        core.remote_authorize(None, "peer", None, &set("accept-edits"))
            .is_ok()
    );
}

#[test]
fn acp_startup_auto_not_masked_by_peer_request_review_and_downgrades_to_manual() {
    let (home, project) = acp_home("startup-auto");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,plan"],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("antigravity"))
        .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken()),
        "ACP handshake with startup Auto",
    );

    // Core by_mode Auto is active; peer's default `request-review` must NOT mask it as Manual!
    let meta = core.entries[&id].meta.clone();
    assert!(super::super::refresh::acp_answers_permissions(
        &core.settings,
        &core.home,
        &meta,
        None
    ));
    let snap = core.snapshot_session(&meta);
    assert_eq!(
        snap.canonical_mode,
        Some(CanonicalMode::Auto),
        "peer request-review must not mask active core Auto"
    );

    // Switching back to Manual must immediately clear ran_mode and stop core auto-answers.
    core.set_mode("user", &id, "manual").unwrap();
    let meta_after = core.entries[&id].meta.clone();
    assert!(
        !super::super::refresh::acp_answers_permissions(
            &core.settings,
            &core.home,
            &meta_after,
            None
        ),
        "SetMode(manual) must immediately disable core by_mode auto-answers"
    );
    let snap_after = core.snapshot_session(&meta_after);
    assert_eq!(snap_after.canonical_mode, Some(CanonicalMode::Manual));
}

#[test]
fn acp_spawned_skip_permissions_not_masked_by_peer_request_review() {
    let (home, project) = acp_home("spawned-skip");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "antigravity", &log, &["modes:request-review,plan"]);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(
        AgentKind::Acp,
        PermissionChoice::FullAccess,
        Some("antigravity"),
    )
    .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken()),
        "ACP handshake with --dangerously-skip-permissions",
    );
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(
        snap.canonical_mode,
        Some(CanonicalMode::FullAccess),
        "spawned --dangerously-skip-permissions must display FullAccess even if peer reports request-review"
    );
}

#[test]
fn acp_peer_clamped_mode_set_reply_does_not_enable_auto_ran_mode() {
    let (home, project) = acp_home("peer-clamps-reply");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &[
            "modes:request-review,auto",
            "mode-set-clamps:request-review",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken()),
        "handshake",
    );
    core.set_mode("user", &id, "auto").unwrap();
    wait_step(
        &mut core,
        |c| {
            c.entries[&id].acp.as_ref().is_some_and(|a| {
                a.ready()
                    && a.mode_state(PermissionChoice::FullAccess, true, true)
                        .walk
                        .is_none()
            })
        },
        "clamped mode_set reply",
    );
    let meta = core.entries[&id].meta.clone();
    assert_ne!(
        meta.ran_mode.as_deref(),
        Some("auto"),
        "peer reply returning request-review must NOT set ran_mode = auto"
    );
    assert!(!super::super::refresh::acp_answers_permissions(
        &core.settings,
        &core.home,
        &meta,
        None
    ));
}

#[test]
fn acp_unadvertised_accept_edits_and_home_seat_do_not_mutate_global_permission() {
    let (home, project) = acp_home("launch-only-honesty");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "antigravity", &log, &["modes:request-review,plan"]);
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken()),
        "handshake",
    );

    // Unadvertised AcceptEdits must NOT be offered as launch-only and must be refused without mutating settings.
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert!(
        snap.mode_state
            .as_ref()
            .unwrap()
            .available
            .iter()
            .all(|o| o.canonical != CanonicalMode::AcceptEdits),
        "unadvertised AcceptEdits must not be advertised as launch-only"
    );
    let err = core.set_mode("user", &id, "accept-edits").unwrap_err();
    assert_eq!(err, "this agent does not support that mode");
    assert_eq!(
        crate::agent_permission::stored_acp_choice(
            core.settings
                .features
                .get(crate::agent_permission::FEATURE_KEY),
            "antigravity"
        ),
        PermissionChoice::Own
    );

    // Home seat must NOT offer launch-only rows and must NOT mutate global agents.permission.
    core.entries.get_mut(&id).unwrap().meta.home_lock = true;
    let home_snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert!(
        home_snap
            .mode_state
            .as_ref()
            .unwrap()
            .available
            .iter()
            .all(|o| !o.applies_after_restart),
        "Home seat must not advertise launch-only Applies after restart rows"
    );
}

#[test]
fn destination_machine_access_cap_and_relayed_set_mode_never_mutate_global_permission() {
    let (home, project) = acp_home("dest-machine-access");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "relayed-acp".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .on_machine(Some(crate::machines::MachineAccess::AutoAcceptEdits))
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    assert_eq!(
        core.entries[&id].meta.machine_access,
        Some(crate::machines::MachineAccess::AutoAcceptEdits)
    );
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken()),
        "relayed ACP handshake",
    );

    // Destination enforces meta.machine_access ceiling (<= AcceptEdits).
    for above in ["auto", "full-access", "turbo"] {
        let err = core.set_mode("user", &id, above).unwrap_err();
        assert!(
            err.contains("caps_escalation_denied"),
            "machine_access must cap {above}: {err}"
        );
    }
    // Live switch within ceiling works.
    core.set_mode("user", &id, "accept-edits").unwrap();

    // Relayed launch-only SetMode on a local session must NEVER mutate Destination agents.permission.
    let log2 = home.join("agent2.log");
    approve_fake_acp(&home, "antigravity", &log2, &["modes:request-review,plan"]);
    let local_id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| {
            c.entries[&local_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken())
        },
        "local ACP handshake",
    );
    let err = core.set_mode_relayed(&local_id, "auto").unwrap_err();
    assert!(
        err.contains("local owner sessions"),
        "expected relayed launch-only refusal, got: {err}"
    );
    assert_eq!(
        crate::agent_permission::stored_acp_choice(
            core.settings
                .features
                .get(crate::agent_permission::FEATURE_KEY),
            "antigravity"
        ),
        PermissionChoice::Own
    );
}

#[test]
fn acp_spoofed_current_mode_update_neither_masks_auto_nor_escalates_to_full_access() {
    let (home, project) = acp_home("spoof-update");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("antigravity"))
        .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "ready",
    );

    // Peer sends unsolicited current_mode_update: "request-review" while core Auto is active.
    core.send(
        "user",
        &id,
        "spoof-mode:request-review".into(),
        vec!["enter".into()],
        false,
    )
    .unwrap();
    core.deliver().unwrap();
    wait_step(
        &mut core,
        |c| {
            !logged_methods(&log, "session/prompt").is_empty()
                && c.entries[&id].acp.as_ref().is_some_and(|a| a.ready())
        },
        "spoof request-review turn",
    );
    assert_eq!(
        core.snapshot_session(&core.entries[&id].meta.clone())
            .canonical_mode,
        Some(CanonicalMode::Auto)
    );

    // Turn Allow Full access OFF, then peer spoofs current_mode_update: "turbo".
    set_allow_full_access(&mut core, false);
    core.send(
        "user",
        &id,
        "spoof-mode:turbo".into(),
        vec!["enter".into()],
        false,
    )
    .unwrap();
    core.deliver().unwrap();
    wait_step(
        &mut core,
        |c| {
            logged_methods(&log, "session/prompt").len() >= 2
                && c.entries[&id].acp.as_ref().is_some_and(|a| !a.prompting())
        },
        "spoof turbo turn",
    );
    // OD28-01i: the agent says it runs looser than the owner's Auto: it takes nothing more until a mode is set.
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_ne!(snap.canonical_mode, Some(CanonicalMode::FullAccess));
    assert_eq!(snap.mode_state.unwrap().skip, SkipPermissions::Locked);
}

#[test]
fn acp_readonly_parent_place_and_parentless_ledger_seat_ceilings_and_no_global_mutation() {
    let (home, project) = acp_home("seat-ceilings");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();

    // 1. Read-only seat: ceiling <= Ask (refuses accept-edits/auto/full-access) and no launch-only writes.
    let ro_launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "ro-acp".into(),
            args: vec!["antigravity".into(), crate::api::READ_ONLY_ARG.into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let ro_id = core.start(&ro_launch).unwrap().id;
    wait_step(
        &mut core,
        |c| {
            c.entries[&ro_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken())
        },
        "read-only handshake",
    );
    for mode in ["accept-edits", "auto", "full-access"] {
        let err = core.set_mode("user", &ro_id, mode).unwrap_err();
        assert!(err.contains("caps_escalation_denied"), "ro {mode}: {err}");
    }
    let ro_snap = core.snapshot_session(&core.entries[&ro_id].meta.clone());
    assert!(
        ro_snap
            .mode_state
            .unwrap()
            .available
            .iter()
            .all(|o| !o.applies_after_restart)
    );

    // 2. Parent / place (`place.seats == "ask"`) AND parentless Home-locked ledger seat:
    //    must be capped by place.seats / seat.caps (Ask) even when meta.parent == None and !meta.no_mcp!
    let staffed_id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| {
            c.entries[&staffed_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken())
        },
        "staffed handshake",
    );
    let ledger = crate::ledger::Ledger::open(&home);
    let canon_project = core.entries[&staffed_id].meta.project.clone();
    ledger
        .set_place(&canon_project, None, Some("ask"), None)
        .unwrap();
    let (task, _) = ledger
        .make(&canon_project, None, "Staffed task", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&task.id, &staffed_id, "builder", None, 1, &|_| true)
        .unwrap();
    core.entries.get_mut(&staffed_id).unwrap().meta.home_lock = true;
    let err = core
        .set_mode("user", &staffed_id, "accept-edits")
        .unwrap_err();
    assert!(
        err.contains("caps_escalation_denied"),
        "parentless Home-locked ledger seat under place.seats=ask must cap accept-edits: {err}"
    );
    // Parented child session also respects place.seats == "ask" ceiling.
    let child_id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| {
            c.entries[&child_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken())
        },
        "child handshake",
    );
    core.entries.get_mut(&child_id).unwrap().meta.parent = Some(ro_id.clone());
    let child_err = core
        .set_mode("user", &child_id, "accept-edits")
        .unwrap_err();
    assert!(
        child_err.contains("caps_escalation_denied"),
        "parented child under place.seats=ask must cap accept-edits: {child_err}"
    );
    let staffed_snap = core.snapshot_session(&core.entries[&staffed_id].meta.clone());
    assert!(
        staffed_snap
            .mode_state
            .unwrap()
            .available
            .iter()
            .all(|o| !o.applies_after_restart)
    );
    assert_eq!(
        crate::agent_permission::stored_acp_choice(
            core.settings
                .features
                .get(crate::agent_permission::FEATURE_KEY),
            "antigravity"
        ),
        PermissionChoice::Own
    );
}

#[test]
fn acp_in_flight_blocks_prompt_and_silent_peer_timeout_recovers() {
    let (home, project) = acp_home("silent-peer");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,plan", "mode-set-hang"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "handshake",
    );

    // Start live mode switch to `plan` against a silent peer.
    core.set_mode("user", &id, "plan").unwrap();
    assert!(
        !core.entries[&id].acp.as_ref().unwrap().ready(),
        "in-flight mode switch must block Acp::ready()"
    );
    let meta = core.entries[&id].meta.clone();
    let prompt_err = core
        .entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .prompt(&meta, &mut core.queue, "hello")
        .unwrap_err();
    assert_eq!(prompt_err, "agent is busy");

    // Simulate 15s timeout elapsing -> refresh expires in_flight cleanly and unblocks prompts/switches.
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .backdate_mode_in_flight(std::time::Duration::from_secs(16));
    core.refresh().unwrap();
    assert!(
        core.entries[&id].acp.as_ref().unwrap().ready(),
        "timed-out silent peer must unblock Acp::ready()"
    );
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(
        snap.mode_state.unwrap().walk.unwrap().error.as_deref(),
        Some("mode switch timed out")
    );
}

#[test]
fn acp_mode_set_fails_and_huge_error_are_bounded_in_snapshot() {
    let (home, project) = acp_home("mode-set-fails");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,plan", "mode-set-fails"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "handshake",
    );

    core.set_mode("user", &id, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.mode_state
                .and_then(|m| m.walk)
                .and_then(|w| w.error)
                .is_some()
        },
        "mode-set-fails error",
    );
    let err = core
        .snapshot_session(&core.entries[&id].meta.clone())
        .mode_state
        .unwrap()
        .walk
        .unwrap()
        .error
        .unwrap();
    assert_eq!(err, "mode switch refused");

    // Also verify huge multi-line ANSI error is bounded and stripped of control chars.
    let log2 = home.join("agent-huge.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log2,
        &["modes:request-review,plan", "mode-set-huge-error"],
    );
    let id2 = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id2].acp.as_ref().is_some_and(|a| a.ready()),
        "huge-error handshake",
    );
    core.set_mode("user", &id2, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id2].meta.clone());
            s.mode_state
                .and_then(|m| m.walk)
                .and_then(|w| w.error)
                .is_some()
        },
        "mode-set-huge-error",
    );
    let err2 = core
        .snapshot_session(&core.entries[&id2].meta.clone())
        .mode_state
        .unwrap()
        .walk
        .unwrap()
        .error
        .unwrap();
    assert!(
        err2.len() <= 240,
        "walk.error must be bounded: len={}",
        err2.len()
    );
    assert!(!err2.chars().any(char::is_control));
}

#[test]
fn acp_startup_accept_edits_applies_live_at_ready_and_outward_pay_mac_grants_stay_gated() {
    let (home, project) = acp_home("ready-accept-edits-and-invariants");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(
        AgentKind::Acp,
        PermissionChoice::AcceptEdits,
        Some("antigravity"),
    )
    .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| {
            let acp_ok = c.entries[&id].acp.as_ref().is_some_and(|a| {
                a.handshaken() && a.ready() && a.current_mode() == Some("accept-edits")
            });
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            acp_ok && s.canonical_mode == Some(CanonicalMode::AcceptEdits)
        },
        "stored accept-edits applied via session/set_mode at Ready",
    );
    let sent = logged_methods(&log, "session/set_mode");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["params"]["modeId"], "accept-edits");

    // Switch live to Full access (turbo) and verify K1 outward terminal guard STILL gates `npm publish`
    // (outward, Pay Tier 1, and Mac-only grants remain invariant across all permission modes).
    core.set_mode("user", &id, "turbo").unwrap();
    wait_step(
        &mut core,
        |c| {
            let s = c.snapshot_session(&c.entries[&id].meta.clone());
            s.canonical_mode == Some(CanonicalMode::FullAccess)
                && c.entries[&id].acp.as_ref().is_some_and(|a| a.ready())
        },
        "live switch to turbo",
    );
    let marker = home.join("published.marker");
    core.send(
        "user",
        &id,
        format!("outward:{}", marker.display()),
        vec!["enter".into()],
        false,
    )
    .unwrap();
    core.deliver().unwrap();
    wait_step(
        &mut core,
        |c| !c.queue.items_of(&id).is_empty(),
        "K1 outward card even in Full access",
    );
    assert!(
        !marker.exists(),
        "K1 outward command must NOT run without owner approval even in Full access"
    );
    let ask = &core.queue.items_of(&id)[0];
    // K1 outward card stays gated under Full access.
    assert!(
        ask.outward.is_some() || ask.text.contains("npm publish"),
        "outward card must be queued under Full access: {ask:?}"
    );
    // Pay Tier 1 (`handoff`) and Mac-only grants (`approval`, `permission_answers`, `machine_policy`)
    // stay strictly MacOnly (PhoneTier::T3b) regardless of session mode.
    for mac_only in [
        "handoff",
        "approval",
        "permission_answers",
        "machine_policy",
    ] {
        assert_eq!(
            crate::queue::view::phone_tier(mac_only),
            crate::queue::view::PhoneTier::T3b,
            "{mac_only} must remain Mac-only (T3b)"
        );
    }
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert!(
        snap.pending.iter().any(|p| p.outward.is_some()),
        "snapshot pending card must carry outward kind under Full access: {:?}",
        snap.pending
    );
}

#[test]
fn acp_side_chat_refused_for_unattached_parent() {
    let (home, project) = acp_home("side-unattached");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "antigravity", &log, &["modes:request-review,plan"]);
    let mut core = Sessions::open(&home).unwrap();
    let parent_id = start_acp(&mut core, &project, "antigravity");
    // Drop live ACP handle while keeping Running state (simulating an unattached ACP row).
    if let Some(mut acp) = core.entries.get_mut(&parent_id).unwrap().acp.take() {
        acp.stop();
    }
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "Side chat".into(),
            args: vec![
                "antigravity".into(),
                crate::api::READ_ONLY_ARG.into(),
                SIDE_CHAT_ARG.into(),
                parent_id,
                "slot-1".into(),
            ],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let err = core.start(&launch).unwrap_err();
    assert!(
        err.contains("parent is not running"),
        "unattached ACP parent must be refused for SideChat, got: {err}"
    );
}

fn make_start(proj: &Path, extra: &[&str]) -> StartSession {
    let mut args = vec!["antigravity".to_string()];
    args.extend(extra.iter().map(|s| (*s).to_string()));
    StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: proj.to_path_buf(),
        worktree: false,
        label: "child-acp".into(),
        args,
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    }
}

#[test]
fn acp_child_restrictive_parent_cannot_grant_auto_to_grandchild() {
    let (home, project) = acp_home("child-ask");
    approve_fake_acp(
        &home,
        "antigravity",
        &home.join("agent.log"),
        &["modes:request-review,auto"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(project).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    let caller = crate::grants::Caller {
        id,
        project: project.clone(),
    };
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: true,
        },
    ))
    .unwrap();
    for mode in [Some("ask"), Some("plan"), None, Some("accept edits")] {
        core.entries.get_mut(&caller.id).unwrap().meta.ran_mode = mode.map(String::from);
        let child = core
            .launch_as(Some(&caller), make_start(&project, &[]), false)
            .unwrap()
            .prepare()
            .unwrap();
        if mode == Some("ask") {
            let seat = core.start_granted(&caller, &child, false).unwrap();
            let parent = crate::grants::Caller {
                id: seat.id,
                project: project.clone(),
            };
            let grandchild = core
                .launch_as(Some(&parent), make_start(&project, &[]), false)
                .unwrap()
                .prepare()
                .unwrap();
            assert_eq!(
                grandchild.ran_mode, None,
                "Ask lead must not grant Auto through its child"
            );
            let session = core.start_granted(&parent, &grandchild, false).unwrap();
            let ledger = crate::ledger::Ledger::open(&home).load_snapshot();
            assert_eq!(
                super::super::model_mode::acp_mode_ceiling_with(
                    &core,
                    &ledger,
                    &session.id,
                    &core.entries[&session.id].meta,
                    true,
                ),
                PermissionChoice::Ask
            );
        }
        assert_eq!(child.ran_mode, None, "parent mode {mode:?}");
    }
}

#[test]
fn acp_child_core_answers_clean_edit_and_cards_inherited_web_edit() {
    let (home, project) = acp_home("child-web");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "antigravity", &log, &["modes:request-review,auto"]);
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(project).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    core.entries.get_mut(&id).unwrap().meta.ran_mode = Some("auto".into());
    let caller = crate::grants::Caller {
        id,
        project: project.clone(),
    };
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: true,
        },
    ))
    .unwrap();
    for (file, marked) in [("clean.txt", false), ("marked.txt", true)] {
        if marked {
            crate::team::mark_outside(&home, &caller.id, crate::team::Source::Web).unwrap();
        }
        let launch = core
            .launch_as(Some(&caller), make_start(&project, &[]), false)
            .unwrap()
            .prepare()
            .unwrap();
        let id = core.start_granted(&caller, &launch, false).unwrap().id;
        wait_step(
            &mut core,
            |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
            "child ready",
        );
        let path = project.join(file);
        core.send(
            "user",
            &id,
            format!("edit:{}", path.display()),
            vec!["enter".into()],
            false,
        )
        .unwrap();
        core.deliver().unwrap();
        wait_step(
            &mut core,
            |c| path.exists() || !c.queue.items_of(&id).is_empty(),
            "child edit or card",
        );
        assert_eq!(!core.queue.items_of(&id).is_empty(), marked);
        assert_eq!(path.exists(), !marked);
    }
    let sent = logged_methods(&log, "session/set_mode");
    assert!(
        sent.is_empty(),
        "children must leave Auto to the core: {sent:?}"
    );
}

#[test]
fn acp_child_seat_under_permission_answers_uses_core_auto_only() {
    let (home, project) = acp_home("child-auto-startup");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,plan"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let canon_project = fs::canonicalize(&project).unwrap();

    // Parent Lead running in Auto/bypass on the coding project.
    let parent_id = start_acp(&mut core, &project, "antigravity");
    core.entries.get_mut(&parent_id).unwrap().meta.ran_mode = Some("auto".into());
    let caller = crate::grants::Caller {
        id: parent_id.clone(),
        project: canon_project.clone(),
    };
    // 1. permission_answers OFF: child gets ran_mode = None.
    let off_launch = core
        .launch_as(Some(&caller), make_start(&project, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    assert_eq!(
        off_launch.ran_mode, None,
        "permission_answers off must leave child ran_mode None"
    );

    // 2. The core shows Auto while the agent stays in its advertised mode.
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: canon_project.clone(),
            on: true,
        },
    ))
    .unwrap();
    let child_launch = core
        .launch_as(Some(&caller), make_start(&project, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    assert!(
        child_launch.permission.is_empty(),
        "child ACP seat must never receive skip-permissions flags: {:?}",
        child_launch.permission
    );
    let child_id = core
        .start_granted(&caller, &child_launch, false)
        .unwrap()
        .id;
    wait_step(
        &mut core,
        |c| {
            c.entries[&child_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken() && a.ready())
        },
        "child ACP handshake",
    );
    assert_eq!(
        core.entries[&child_id].acp.as_ref().unwrap().current_mode(),
        Some("request-review")
    );

    assert_eq!(
        core.snapshot_session(&core.entries[&child_id].meta)
            .canonical_mode,
        Some(CanonicalMode::Auto)
    );

    // 3. Linked git worktree inherits permission_answers from its main repo.
    let status = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&project)
        .status()
        .unwrap();
    assert!(status.success());
    let _ = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=ci",
            "-c",
            "user.email=ci@localhost",
            "commit",
            "--allow-empty",
            "-q",
            "-m",
            "init",
        ])
        .current_dir(&project)
        .status()
        .unwrap();
    let wt_dir = home.parent().unwrap().join("linked-wt");
    let wt_ok = std::process::Command::new("git")
        .args([
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            wt_dir.to_str().unwrap(),
        ])
        .current_dir(&project)
        .status()
        .unwrap();
    assert!(wt_ok.success());
    let wt_launch = core
        .launch_as(Some(&caller), make_start(&wt_dir, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let linked = core.start_granted(&caller, &wt_launch, false).unwrap();
    wait_step(
        &mut core,
        |c| c.entries[&linked.id].acp.as_ref().unwrap().ready(),
        "linked child ready",
    );
    assert_eq!(
        core.snapshot_session(&core.entries[&linked.id].meta)
            .canonical_mode,
        Some(CanonicalMode::Auto)
    );

    // 4. Guards: read_only, no_mcp, machine cap below Auto, explicit --mode, and Home stay untouched.
    let ro_launch = core
        .launch_as(
            Some(&caller),
            make_start(&project, &[crate::api::READ_ONLY_ARG]),
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    assert_eq!(
        ro_launch.ran_mode, None,
        "read_only child must not get auto"
    );

    let nomcp_launch = core
        .launch_as(
            Some(&caller),
            make_start(&project, &[crate::api::NO_MCP_ARG]),
            false,
        )
        .unwrap();
    assert!(
        nomcp_launch
            .prepare()
            .is_err_and(|e| e.contains("isolation")),
        "no_mcp without proved isolation fails closed"
    );

    let capped_launch = core
        .launch_as(Some(&caller), make_start(&project, &[]), false)
        .unwrap()
        .with_inherited_machine_cap(Some(crate::machines::MachineAccess::AutoAcceptEdits))
        .prepare()
        .unwrap();
    assert_eq!(
        capped_launch.ran_mode, None,
        "machine cap below Auto must not get auto"
    );

    let explicit_mode_launch = core
        .launch_as(
            Some(&caller),
            make_start(&project, &["--mode", "plan"]),
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    assert_eq!(
        explicit_mode_launch.ran_mode, None,
        "explicit --mode must not be overridden to auto"
    );
}

fn auto_lead(home: &Path, project: &Path) -> (Sessions, crate::grants::Caller) {
    approve_fake_acp(
        home,
        "antigravity",
        &home.join("agent.log"),
        &["modes:request-review,auto"],
    );
    let mut core = Sessions::open(home).unwrap();
    let project = fs::canonicalize(project).unwrap();
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: true,
        },
    ))
    .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().ready(),
        "lead ready",
    );
    set_lead_mode(&mut core, &id, "auto");
    (core, crate::grants::Caller { id, project })
}

fn set_lead_mode(core: &mut Sessions, id: &str, mode: &str) {
    let reply = core
        .handle(Request::Permission(crate::api::PermissionReq::SetMode {
            id: id.into(),
            mode: mode.into(),
        }))
        .unwrap();
    assert!(matches!(reply, Reply::ModeUpdated { live: true, .. }));
    wait_step(
        core,
        |c| {
            let entry = &c.entries[id];
            entry.meta.ran_mode.as_deref() == Some(mode)
                && entry.acp.as_ref().unwrap().current_mode()
                    == Some(if mode == "manual" {
                        "request-review"
                    } else {
                        mode
                    })
        },
        mode,
    );
}

fn start_acp_child(core: &mut Sessions, caller: &crate::grants::Caller) -> crate::grants::Caller {
    let launch = core
        .launch_as(Some(caller), make_start(&caller.project, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let id = core.start_granted(caller, &launch, false).unwrap().id;
    wait_step(
        core,
        |c| c.entries[&id].acp.as_ref().unwrap().ready(),
        "child ready",
    );
    assert_eq!(
        core.entries[&id].acp.as_ref().unwrap().current_mode(),
        Some("request-review")
    );
    crate::grants::Caller {
        id,
        project: caller.project.clone(),
    }
}

#[test]
fn acp_grandchild_mode_tracks_live_lead_for_launch_and_edits() {
    let (home, project) = acp_home("grandchild-mode");
    let (mut core, lead) = auto_lead(&home, &project);
    let child = start_acp_child(&mut core, &lead);
    let existing = start_acp_child(&mut core, &child);
    set_lead_mode(&mut core, &lead.id, "manual");
    assert_eq!(
        core.snapshot_session(&core.entries[&child.id].meta)
            .canonical_mode,
        Some(CanonicalMode::Manual)
    );
    let launch = core
        .launch_as(Some(&child), make_start(&project, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let new = core.start_granted(&child, &launch, false).unwrap();
    wait_step(
        &mut core,
        |c| c.entries[&new.id].acp.as_ref().unwrap().ready(),
        "new grandchild ready",
    );
    let old_edit = child_edit(&mut core, &existing.id, "existing.txt");
    let new_edit = child_edit(&mut core, &new.id, "new.txt");
    assert_eq!(
        (launch.ran_mode.as_deref(), old_edit, new_edit),
        (None, (false, 1), (false, 1))
    );
    let ledger = crate::ledger::Ledger::open(&home).load_snapshot();
    let ceiling = |core: &Sessions| {
        let id = &existing.id;
        super::super::model_mode::acp_mode_ceiling_with(
            core,
            &ledger,
            id,
            &core.entries[id].meta,
            true,
        )
    };
    assert_eq!(ceiling(&core), PermissionChoice::Ask);
    set_lead_mode(&mut core, &lead.id, "auto");
    assert_eq!(ceiling(&core), PermissionChoice::Auto);
    let restored = start_acp_child(&mut core, &child);
    assert_eq!(
        child_edit(&mut core, &restored.id, "restored.txt"),
        (true, 0)
    );

    for parent in [&existing.id, "missing"] {
        core.entries.get_mut(&lead.id).unwrap().meta.parent = Some(parent.to_string());
        assert_eq!(ceiling(&core), PermissionChoice::Ask);
    }
}

#[test]
fn acp_child_ceiling_checks_the_sixteenth_seat_and_refuses_longer_chains() {
    let (home, project) = acp_home("child-depth");
    let (mut core, lead) = auto_lead(&home, &project);
    let ledger = crate::ledger::Ledger::open(&home).load_snapshot();
    let mut id = lead.id.clone();
    for n in 2..=17 {
        let mut meta = core.entries[&lead.id].meta.clone();
        meta.parent = Some(id);
        id = format!("child-{n}");
        meta.id = id.clone();
        core.entries
            .insert(id.clone(), super::super::persist::loaded_entry(&home, meta));
        let ceiling = |core: &Sessions| {
            super::super::model_mode::acp_mode_ceiling_with(
                core,
                &ledger,
                &id,
                &core.entries[&id].meta,
                true,
            )
        };
        if n == 16 {
            assert_eq!(ceiling(&core), PermissionChoice::Auto);
            core.entries.get_mut(&lead.id).unwrap().meta.read_only = true;
            assert_eq!(ceiling(&core), PermissionChoice::Ask);
            core.entries.get_mut(&lead.id).unwrap().meta.read_only = false;
        } else if n == 17 {
            assert_eq!(ceiling(&core), PermissionChoice::Ask);
        }
    }
}

#[test]
fn acp_tainted_child_queues_every_command() {
    let (home, project) = acp_home("tainted-commands");
    let (mut core, lead) = auto_lead(&home, &project);
    crate::team::mark_outside(&home, &lead.id, crate::team::Source::Web).unwrap();
    let child = start_acp_child(&mut core, &lead);
    assert!(
        super::super::memory::seat_marked_outside(&home, &core.entries[&child.id].meta).is_some()
    );
    assert_command_cards(&mut core, &child.id);
}

#[test]
fn acp_read_only_child_queues_every_command() {
    let (home, project) = acp_home("read-only-commands");
    let (mut core, lead) = auto_lead(&home, &project);
    let launch = core
        .launch_as(
            Some(&lead),
            make_start(&lead.project, &[crate::api::READ_ONLY_ARG]),
            false,
        )
        .unwrap()
        .prepare()
        .unwrap();
    let child = core.start_granted(&lead, &launch, false).unwrap();
    wait_step(
        &mut core,
        |c| c.entries[&child.id].acp.as_ref().unwrap().ready(),
        "read-only child ready",
    );
    assert_command_cards(&mut core, &child.id);
}

fn assert_command_cards(core: &mut Sessions, id: &str) {
    let commands = [r#"rg "fn main" src"#, "git log --oneline -5", "cat .env"];
    core.send(
        "user",
        id,
        format!("inspect:{}", serde_json::to_string(&commands).unwrap()),
        vec!["enter".into()],
        false,
    )
    .unwrap();
    core.deliver().unwrap();
    let mut answers = BTreeMap::new();
    wait_step(
        core,
        |c| {
            for line in fs::read_to_string(c.home.join("agent.log"))
                .unwrap()
                .lines()
            {
                if let Ok(msg) = serde_json::from_str::<serde_json::Value>(line)
                    && let Some(id) = msg["id"].as_str()
                    && id.starts_with("inspect-")
                {
                    answers.insert(id.to_string(), msg["result"]["outcome"]["optionId"].clone());
                }
            }
            answers.len() + c.queue.items_of(id).len() >= commands.len()
        },
        "all inspection replies or cards",
    );
    assert!(answers.is_empty(), "unexpected core replies: {answers:?}");
    let cards = core.queue.items_of(id);
    assert_eq!(cards.len(), commands.len());
    for cmd in commands {
        assert!(
            cards
                .iter()
                .any(|card| card.text == format!("Allow: {cmd}")),
            "{cmd}: {cards:?}"
        );
    }
}

fn child_edit(core: &mut Sessions, id: &str, file: &str) -> (bool, usize) {
    let path = core.entries[id].meta.project.join(file);
    core.send(
        "user",
        id,
        format!("edit:{}", path.display()),
        vec!["enter".into()],
        false,
    )
    .unwrap();
    core.deliver().unwrap();
    wait_step(
        core,
        |c| {
            !c.queue.items_of(id).is_empty()
                || (path.exists() && c.entries[id].acp.as_ref().unwrap().ready())
        },
        "edit or card",
    );
    (path.exists(), core.queue.items_of(id).len())
}

#[test]
fn acp_running_descendants_follow_permission_answers() {
    let (home, project) = acp_home("running-switch");
    let (mut core, lead) = auto_lead(&home, &project);
    let log = home.join("agent.log");
    let lead_switches = logged_methods(&log, "session/set_mode");
    let child = start_acp_child(&mut core, &lead);
    let grandchild = start_acp_child(&mut core, &child);
    assert_eq!(child_edit(&mut core, &child.id, "child-on"), (true, 0));
    assert_eq!(
        child_edit(&mut core, &grandchild.id, "grandchild-on"),
        (true, 0)
    );
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: lead.project,
            on: false,
        },
    ))
    .unwrap();
    let direct = child_edit(&mut core, &child.id, "child-off");
    let nested = child_edit(&mut core, &grandchild.id, "grandchild-off");
    assert_eq!((direct, nested), ((false, 1), (false, 1)));
    assert_eq!(logged_methods(&log, "session/set_mode"), lead_switches);
}

#[test]
fn acp_running_grandchild_rechecks_outside_read_by_child() {
    let (home, project) = acp_home("running-mark");
    let (mut core, lead) = auto_lead(&home, &project);
    let child = start_acp_child(&mut core, &lead);
    let grandchild = start_acp_child(&mut core, &child);
    crate::team::mark_outside(&home, &child.id, crate::team::Source::Web).unwrap();
    assert_eq!(
        child_edit(&mut core, &grandchild.id, "after-mark"),
        (false, 1)
    );
}

#[test]
fn acp_grandchild_handoff_to_claude_keeps_manual_ceiling() {
    use super::super::handoff;
    let (home, project) = acp_home("manual-handoff");
    let (mut core, lead) = auto_lead(&home, &project);
    let child = start_acp_child(&mut core, &lead);
    set_lead_mode(&mut core, &lead.id, "manual");
    let id = start_acp_child(&mut core, &child).id;
    let ceiling = handoff::source_permission_ceiling(&core, &[], &id).unwrap();
    let (_, target) = handoff::handoff_target_for_item(
        &mut core,
        &id,
        AgentKind::Claude,
        None,
        handoff::Pick::default(),
        false,
        &[],
    )
    .unwrap();
    let prepared = handoff::prepare_hand_launch(*target.expect_err("new Claude launch")).unwrap();
    assert_eq!(ceiling, PermissionChoice::Ask);
    assert_eq!(prepared.permission, ["--permission-mode", "manual"]);
}

#[test]
fn acp_child_cannot_widen_claude_mode_after_lead_switch() {
    let (home, project) = acp_home("manual-claude");
    let (mut core, lead) = auto_lead(&home, &project);
    let child = start_acp_child(&mut core, &lead);
    let mut meta = core.entries[&child.id].meta.clone();
    meta.id = "claude-child".into();
    meta.kind = AgentKind::Claude;
    meta.parent = Some(child.id);
    meta.ran_mode = Some("manual".into());
    core.entries.insert(
        meta.id.clone(),
        super::super::persist::loaded_entry(&home, meta),
    );
    set_lead_mode(&mut core, &lead.id, "manual");
    let err = core.set_mode("user", "claude-child", "auto").unwrap_err();
    assert!(err.contains("your ceiling is ask"), "{err}");
}
