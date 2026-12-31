//! Live ACP `session/set_mode` switching, `availableModes` vs launch-only capability metadata,
//! `Allow Full access` core lock, and Home seat (`<= Accept edits`) enforcement.
use super::*;
use crate::api::{CanonicalMode, PermissionChoice, SkipPermissions};

pub(super) fn acp_home(tag: &str) -> (PathBuf, PathBuf) {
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

pub(super) fn approve_fake_acp(home: &Path, name: &str, log: &Path, extra_modes: &[&str]) {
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

pub(super) fn start_acp(core: &mut Sessions, project: &Path, name: &str) -> String {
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

pub(super) fn wait_step(
    core: &mut Sessions,
    mut cond: impl FnMut(&mut Sessions) -> bool,
    what: &str,
) {
    for _ in 0..250 {
        core.refresh().unwrap();
        if cond(core) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

pub(super) fn logged_methods(log: &Path, method: &str) -> Vec<serde_json::Value> {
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
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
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
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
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
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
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
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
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
        &["mode-config:request-review,accept-edits,auto"],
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

    // An advertised mode switches live via `session/set_config_option`; for Auto the agent goes into its asking mode.
    for (pick, mode) in [
        ("accept-edits", CanonicalMode::AcceptEdits),
        ("auto", CanonicalMode::Auto),
    ] {
        core.set_mode("user", &id, pick).unwrap();
        wait_step(
            &mut core,
            |c| {
                let s = c.snapshot_session(&c.entries[&id].meta.clone());
                s.canonical_mode == Some(mode) && c.entries[&id].acp.as_ref().unwrap().ready()
            },
            "configOptions live switch",
        );
    }
    let sent = logged_methods(&log, "session/set_config_option");
    let of_mode = sent.iter().filter(|m| m["params"]["configId"] == "mode");
    let values: Vec<_> = of_mode.map(|m| m["params"]["value"].clone()).collect();
    assert_eq!(values, ["accept-edits", "request-review"]);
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

/// The setting is Auto, and the agent does not offer a mode of that name. It may not work above Auto.
#[test]
fn an_acp_agent_without_auto_does_not_work_above_the_setting() {
    for (n, modes) in [
        "modes:request-review,accept-edits",
        "modes:turbo,request-review,accept-edits",
    ]
    .into_iter()
    .enumerate()
    {
        let (home, project) = acp_home(&format!("setting-not-offered-{n}"));
        let log = home.join("agent.log");
        approve_fake_acp(&home, "opencode", &log, &[modes, "mode-set-late-reply"]);
        let mut core = Sessions::open(&home).unwrap();
        core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("opencode"))
            .unwrap();
        let id = start_acp(&mut core, &project, "opencode");
        let opened = |c: &mut Sessions| {
            let acp = c.entries[&id].acp.as_ref();
            acp.is_some_and(|acp| acp.reported_mode().is_some())
        };
        wait_step(&mut core, opened, "the agent says its mode");
        // Above the choice it takes nothing until it confirms its asking mode, which the core sends.
        assert_eq!(core.entries[&id].acp.as_ref().unwrap().ready(), n == 0);
        core.prompt_as_user(&id, "fix the links".into()).unwrap();
        core.tick().unwrap();
        let prompts = || logged_methods(&log, "session/prompt").len();
        assert!(n == 0 || prompts() == 0);
        if n == 1 {
            fs::write(log.with_extension("log.answer"), "").unwrap();
        }
        wait_step(
            &mut core,
            |c| {
                c.tick().unwrap();
                prompts() == 1 && c.entries[&id].acp.as_ref().unwrap().ready()
            },
            "one delivery in the lower mode",
        );
        assert_eq!(
            core.entries[&id].acp.as_ref().unwrap().reported_mode(),
            Some("request-review")
        );
        assert_eq!(prompts(), 1);
        assert_eq!(logged_methods(&log, "session/set_mode").len(), n);
        core.stop().unwrap();
    }
}

/// `setting_agent`, once the asking mode that the core sent at the start was refused: the chat is held.
fn refused_agent(tag: &str, args: &[&str]) -> (Sessions, String, PathBuf) {
    let args = [args, &["mode-set-fails-once"]].concat();
    let (mut core, id, log) = setting_agent(tag, &args);
    let settled = |c: &mut Sessions| !c.entries[&id].acp.as_ref().unwrap().mode_in_flight();
    wait_step(&mut core, settled, "the refused switch");
    assert_eq!(logged_methods(&log, "session/set_mode").len(), 1);
    (core, id, log)
}

fn setting_agent(tag: &str, args: &[&str]) -> (Sessions, String, PathBuf) {
    let (home, project) = acp_home(tag);
    let log = home.join("agent.log");
    approve_fake_acp(&home, "fake", &log, args);
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full_access(&mut core, true);
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().handshaken(),
        "open",
    );
    (core, id, log)
}

#[test]
fn acp_setting_first_report_and_unrecognised_offers() {
    for (n, modes) in [
        "no-modes",
        "modes:build,code",
        "modes:request-review,accept-edits",
    ]
    .into_iter()
    .enumerate()
    {
        let mut args = vec![modes, "omit-current"];
        if n == 2 {
            args.push("report-on-signal");
        }
        let (mut core, id, log) = setting_agent(&format!("first-report-{n}"), &args);
        core.prompt_as_user(&id, "links".into()).unwrap();
        if n == 2 {
            core.tick().unwrap();
            assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
            assert!(logged_methods(&log, "session/prompt").is_empty());
            fs::write(log.with_extension("log.report"), "").unwrap();
        }
        wait_step(
            &mut core,
            |c| {
                c.tick().unwrap();
                !logged_methods(&log, "session/prompt").is_empty()
            },
            "first delivery",
        );
        assert!(logged_methods(&log, "session/set_mode").is_empty());
        core.stop().unwrap();
    }
}

#[test]
fn acp_setting_build_is_blocked_when_auto_is_offered() {
    let (mut core, id, log) = setting_agent("build-auto", &["modes:build,auto"]);
    let agent = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(agent.reported_mode(), Some("build"));
    assert!(!agent.ready());
    assert!(logged_methods(&log, "session/set_mode").is_empty());
    core.prompt_as_user(&id, "wait".into()).unwrap();
    core.tick().unwrap();
    assert!(logged_methods(&log, "session/prompt").is_empty());
    core.stop().unwrap();
}

#[test]
fn acp_setting_allowed_exit_from_plan_keeps_build_cards_and_writes_for_this_turn() {
    use crate::queue::Answer;
    let (mut core, id, log) = setting_agent(
        "leave-plan-build",
        &["modes:build,plan", "ask-after-switch"],
    );
    core.set_mode("user", &id, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.ready() && a.reported_mode() == Some("plan")
        },
        "Plan",
    );
    core.prompt_as_user(&id, "leave-plan:build".into()).unwrap();
    for (switch, card) in [(true, "leave Plan"), (false, "edit in build")] {
        wait_step(
            &mut core,
            |c| {
                c.tick().unwrap();
                !c.queue.items_of(&id).is_empty()
            },
            card,
        );
        let item = core.queue.items_of(&id)[0].id.clone();
        let a = core.entries[&id].acp.as_ref().unwrap();
        assert_eq!(a.asks_mode(&item), Some(switch));
        if !switch {
            assert_eq!(a.reported_mode(), Some("build"));
            assert!(a.mode_unmet());
            assert!(!a.reader_blocked_for_test());
        }
        core.answer(&item, Answer::AllowOnce, true).unwrap();
    }
    wait_step(
        &mut core,
        |c| !c.entries[&id].acp.as_ref().unwrap().prompting(),
        "end of the approved turn",
    );
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert!(a.reader_blocked_for_test());
    assert!(!a.ready());
    core.prompt_as_user(&id, "next".into()).unwrap();
    core.tick().unwrap();
    assert_eq!(logged_methods(&log, "session/prompt").len(), 1);
    core.stop().unwrap();
}

#[test]
fn acp_setting_build_and_plan_runs_until_a_known_higher_report() {
    let (mut core, id, log) = setting_agent("build-plan", &["modes:build,plan"]);
    let agent = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(agent.reported_mode(), Some("build"));
    assert!(agent.ready());
    core.prompt_as_user(&id, "spoof-mode:turbo".into()).unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let agent = c.entries[&id].acp.as_ref().unwrap();
            agent.reported_mode() == Some("turbo") && !agent.prompting()
        },
        "the agent leaves build for turbo",
    );
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    core.prompt_as_user(&id, "wait for Plan".into()).unwrap();
    core.tick().unwrap();
    assert_eq!(logged_methods(&log, "session/prompt").len(), 1);
    assert!(logged_methods(&log, "session/set_mode").is_empty());
    core.set_mode("user", &id, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            logged_methods(&log, "session/prompt").len() == 2
        },
        "Plan lets the second prompt through",
    );
    core.stop().unwrap();
}

#[test]
fn acp_setting_approved_accept_edits_from_build_overrides_pending_ask() {
    let (home, project) = acp_home("pending-ask-approved");
    approve_fake_acp(
        &home,
        "fake",
        &home.join("agent.log"),
        &["modes:build,plan,accept-edits"],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Ask, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().ready(),
        "unknown opening mode",
    );
    assert_eq!(
        core.entries[&id].acp.as_ref().unwrap().reported_mode(),
        Some("build")
    );
    approve_exit(&mut core, &id, "accept-edits", true);
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.reported_mode() == Some("accept-edits") && !a.prompting()
        },
        "approved Accept edits at turn end",
    );
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert!(a.ready() && !a.reader_blocked_for_test());
    core.stop().unwrap();
}

#[test]
fn acp_setting_a_verified_higher_pick_replaces_pending_ask() {
    for (tag, reply) in [("bare", "mode-set-silent"), ("report", "load")] {
        let (home, project) = acp_home(&format!("pending-ask-{tag}"));
        let log = home.join("agent.log");
        approve_fake_acp(&home, "fake", &log, &["modes:build,accept-edits", reply]);
        let mut core = Sessions::open(&home).unwrap();
        core.set_agent_permission(AgentKind::Acp, PermissionChoice::Ask, Some("fake"))
            .unwrap();
        let id = start_acp(&mut core, &project, "fake");
        wait_step(
            &mut core,
            |c| c.entries[&id].acp.as_ref().unwrap().ready(),
            "build",
        );
        core.set_mode("user", &id, "accept-edits").unwrap();
        wait_step(
            &mut core,
            |c| {
                let agent = c.entries[&id].acp.as_ref().unwrap();
                !agent.mode_in_flight() && agent.reported_mode() == Some("accept-edits")
            },
            "one verified choice",
        );
        assert!(core.entries[&id].acp.as_ref().unwrap().ready(), "{tag}");
        assert_eq!(logged_methods(&log, "session/set_mode").len(), 1);
        core.stop().unwrap();
    }
}

#[test]
fn acp_setting_build_plan_build_keeps_working_even_after_a_late_first_report() {
    for late in [false, true] {
        let mut args = vec!["modes:build,plan"];
        if late {
            args.extend(["omit-current", "report-on-signal"]);
        }
        let (mut core, id, log) = setting_agent(&format!("mixed-{late}"), &args);
        if late {
            assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
            fs::write(log.with_extension("log.report"), "").unwrap();
        }
        wait_step(
            &mut core,
            |c| c.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("build"),
            "first build",
        );
        for mode in ["plan", "build", "turbo"] {
            assert!(
                core.entries[&id].acp.as_ref().unwrap().ready(),
                "before {mode}"
            );
            core.prompt_as_user(&id, format!("spoof-mode:{mode}"))
                .unwrap();
            wait_step(
                &mut core,
                |c| {
                    c.tick().unwrap();
                    let agent = c.entries[&id].acp.as_ref().unwrap();
                    !agent.prompting() && agent.reported_mode() == Some(mode)
                },
                mode,
            );
        }
        assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
        assert_eq!(logged_methods(&log, "session/prompt").len(), 3);
        core.stop().unwrap();
    }
}

#[test]
fn acp_setting_pending_auto_cannot_replace_the_users_plan_pick() {
    let (mut core, id, _) = setting_agent("build-pick-plan", &["modes:build,plan"]);
    core.set_mode("user", &id, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            let agent = c.entries[&id].acp.as_ref().unwrap();
            agent.ready() && agent.reported_mode() == Some("plan")
        },
        "the user's Plan choice",
    );
    core.prompt_as_user(&id, "spoof-mode:accept-edits".into())
        .unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let agent = c.entries[&id].acp.as_ref().unwrap();
            agent.reported_mode() == Some("accept-edits") && !agent.prompting()
        },
        "the agent reports a mode above Plan but below Auto",
    );
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    core.stop().unwrap();
}

#[test]
fn acp_setting_ask_switches_with_no_current_or_an_unknown_current() {
    for (tag, args) in [
        (
            "no-current",
            &["modes:request-review,auto", "omit-current"][..],
        ),
        ("unknown-current", &["modes:build,request-review"][..]),
    ] {
        let (home, project) = acp_home(tag);
        let log = home.join("agent.log");
        approve_fake_acp(&home, "fake", &log, args);
        let mut core = Sessions::open(&home).unwrap();
        core.set_agent_permission(AgentKind::Acp, PermissionChoice::Ask, Some("fake"))
            .unwrap();
        let id = start_acp(&mut core, &project, "fake");
        wait_step(
            &mut core,
            |c| c.entries[&id].acp.as_ref().unwrap().ready(),
            "Ask is in effect",
        );
        let switches = logged_methods(&log, "session/set_mode");
        assert_eq!(switches.len(), 1, "{tag}");
        assert_eq!(switches[0]["params"]["modeId"], "request-review");
        assert_eq!(
            core.entries[&id].acp.as_ref().unwrap().reported_mode(),
            Some("request-review")
        );
        core.stop().unwrap();
    }
}

#[test]
fn acp_setting_an_unreported_startup_switch_needs_a_notice_and_a_pick() {
    for (tag, modes, reply) in [
        (
            "no-mode-refused",
            "modes:request-review,auto",
            "mode-set-fails-once",
        ),
        (
            "no-mode-empty",
            "modes:request-review,auto",
            "mode-set-silent",
        ),
        (
            "no-config-value",
            "mode-config:request-review,auto",
            "set-empty",
        ),
    ] {
        let (home, project) = acp_home(tag);
        let log = home.join("agent.log");
        approve_fake_acp(&home, "fake", &log, &[modes, "omit-current", reply]);
        let mut core = Sessions::open(&home).unwrap();
        core.set_agent_permission(AgentKind::Acp, PermissionChoice::Ask, Some("fake"))
            .unwrap();
        let id = start_acp(&mut core, &project, "fake");
        wait_step(
            &mut core,
            |c| {
                let a = c.entries[&id].acp.as_ref().unwrap();
                a.handshaken() && !a.mode_in_flight()
            },
            tag,
        );
        let a = core.entries[&id].acp.as_ref().unwrap();
        assert_eq!(a.reported_mode(), None, "{tag}");
        assert!(!a.ready(), "{tag}");
        let chat = a.read_tail(200, true);
        assert!(
            chat.contains("permission mode manual is not in effect"),
            "{tag}: {chat}"
        );
        assert!(chat.contains("pick a permission mode"));
        assert!(logged_methods(&log, "session/prompt").is_empty());
        core.stop().unwrap();
    }
}

#[test]
fn acp_setting_holds_through_lower_reports_until_the_user_confirms() {
    for trigger in ["update", "late", "list", "config"] {
        let report = format!("lower:{trigger}");
        let tag = format!("setting-{trigger}");
        let args = ["modes:turbo,request-review", &report];
        let (mut core, id, log) = if trigger == "list" {
            setting_agent(&tag, &args)
        } else {
            refused_agent(&tag, &args)
        };
        wait_step(
            &mut core,
            |c| c.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("request-review"),
            "lower report",
        );
        assert!(
            !core.entries[&id].acp.as_ref().unwrap().ready(),
            "{trigger}"
        );
        core.prompt_as_user(&id, "links".into()).unwrap();
        core.tick().unwrap();
        assert!(logged_methods(&log, "session/prompt").is_empty());
        assert!(core.set_mode("user", &id, "plan").is_err());
        assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
        core.set_mode("user", &id, "manual").unwrap();
        wait_step(
            &mut core,
            |c| {
                c.tick().unwrap();
                logged_methods(&log, "session/prompt").len() == 1
                    && c.entries[&id].acp.as_ref().unwrap().ready()
            },
            "confirmed delivery",
        );
        if trigger == "update" {
            let sent = logged_methods(&log, "session/set_mode").len();
            assert_eq!(sent, 1, "already verified");
        }
        core.stop().unwrap();
    }
}

#[test]
fn acp_setting_an_old_queued_ok_cannot_confirm_a_new_pick() {
    let (mut core, id, log) = refused_agent(
        "setting-queued",
        &["modes:turbo,request-review,accept-edits", "one-queued-ok"],
    );
    core.set_mode("user", &id, "manual").unwrap();
    wait_for("the reader queued the first answer", &mut || {
        fs::read_to_string(&log).unwrap().contains("agent-1")
    });
    let acp = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    acp.backdate_mode_in_flight(std::time::Duration::from_secs(16));
    acp.start_live_mode_switch(CanonicalMode::AcceptEdits, PermissionChoice::Auto)
        .unwrap();
    core.refresh().unwrap();
    let acp = core.entries[&id].acp.as_ref().unwrap();
    assert!(acp.mode_in_flight());
    assert!(!acp.ready());
    core.stop().unwrap();
}

#[test]
fn acp_setting_an_unconfirmed_pick_keeps_the_hold() {
    let (mut core, id, log) = refused_agent(
        "setting-refused",
        &[
            "modes:turbo,request-review,accept-edits",
            "mode-set-clamps:request-review",
        ],
    );
    core.set_mode("user", &id, "accept-edits").unwrap();
    wait_step(
        &mut core,
        |c| {
            let acp = c.entries[&id].acp.as_ref().unwrap();
            !acp.mode_in_flight() && acp.reported_mode() == Some("request-review")
        },
        "agent took another mode",
    );
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    core.set_mode("user", &id, "manual").unwrap();
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().ready(),
        "the owner confirms",
    );
    assert_eq!(logged_methods(&log, "session/set_mode").len(), 2);
    core.stop().unwrap();
}

#[test]
fn acp_setting_cut_report_blocks_the_reader_during_a_switch() {
    for kind in [
        "current_mode_update",
        "available_modes_update",
        "modes_update",
        "config_option_update",
    ] {
        let (mut core, id, _) = setting_agent(
            kind,
            &["modes:request-review,accept-edits", "mode-set-hang"],
        );
        core.set_mode("user", &id, "accept-edits").unwrap();
        let entry = core.entries.get_mut(&id).unwrap();
        let agent = entry.acp.as_mut().unwrap();
        assert!(agent.mode_in_flight());
        agent.cut_update_for_test(&mut entry.meta, "usage_update");
        assert!(!agent.mode_unmet());
        assert!(!agent.reader_blocked_for_test());
        agent.cut_update_for_test(&mut entry.meta, kind);
        assert!(agent.mode_unmet(), "{kind}");
        assert!(agent.reader_blocked_for_test(), "{kind}");
        core.stop().unwrap();
    }
}

fn allow_plan_exit(tag: &str, target: &str, behavior: &str) -> (Sessions, String, PathBuf) {
    let (home, project) = acp_home(tag);
    let log = home.join("agent.log");
    approve_fake_acp(&home, "fake", &log, &["modes:plan,build,turbo", behavior]);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    let agent = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    agent.enforce_strict_mode_ceiling(CanonicalMode::Auto);
    approve_exit(&mut core, &id, target, behavior != "end-before-answer");
    (core, id, log)
}

fn approve_exit(core: &mut Sessions, id: &str, target: &str, running: bool) {
    core.prompt_as_user(id, format!("leave-plan:{target}"))
        .unwrap();
    wait_step(
        core,
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(id).is_empty()
                && c.entries[id].acp.as_ref().unwrap().prompting() == running
        },
        "switch card in the expected turn state",
    );
    let item = core.queue.items_of(id)[0].id.clone();
    let a = core.entries[id].acp.as_ref().unwrap();
    assert_eq!(a.asks_mode(&item), Some(true));
    core.answer(&item, crate::queue::Answer::AllowOnce, true)
        .unwrap();
}

#[test]
fn acp_setting_equal_handoff_ends_a_workers_approved_build() {
    let (home, project) = acp_home("same-limit");
    approve_fake_acp(
        &home,
        "fake",
        &home.join("agent.log"),
        &["modes:plan,build", "ask-after-switch"],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .hold_to_lead(PermissionChoice::AcceptEdits);
    approve_exit(&mut core, &id, "build", true);
    wait_step(
        &mut core,
        |c| !c.queue.items_of(&id).is_empty(),
        "edit in build",
    );
    let a = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    assert_eq!(a.reported_mode(), Some("build"));
    assert!(!a.mode_unmet() && !a.reader_blocked_for_test());
    a.hold_handoff("same".into(), None, None, Some(CanonicalMode::AcceptEdits));
    assert!(a.mode_unmet() && a.reader_blocked_for_test());
    let edit = core.queue.items_of(&id)[0].id.clone();
    assert!(core.answer(&edit, queue::Answer::AllowOnce, true).is_err());
    core.stop().unwrap();
}

#[test]
fn acp_setting_even_a_report_equal_to_the_setting_spends_the_yes() {
    let (mut core, id, _) = setting_agent(
        "spent-auto",
        &["modes:plan,auto,build", "hold-after-reports"],
    );
    approve_exit(&mut core, &id, "auto,build", true);
    blocked_during_turn(&mut core, &id, "build");
}

fn blocked_during_turn(core: &mut Sessions, id: &str, mode: &str) {
    wait_step(
        core,
        |c| c.entries[id].acp.as_ref().unwrap().reported_mode() == Some(mode),
        mode,
    );
    let a = core.entries[id].acp.as_ref().unwrap();
    assert!(a.prompting() && a.mode_unmet() && a.reader_blocked_for_test());
    core.stop().unwrap();
}

#[test]
fn acp_setting_a_higher_or_damaged_report_spends_the_yes() {
    for (tag, reports) in [("spent-turbo", "turbo,build"), ("spent-invalid", " ,build")] {
        let (mut core, id, _) = allow_plan_exit(tag, reports, "hold-after-reports");
        blocked_during_turn(&mut core, &id, "build");
    }
}

#[test]
fn acp_setting_a_second_unknown_name_needs_another_yes() {
    let (mut core, id, _) = allow_plan_exit("spent-build", "build,other", "hold-after-reports");
    blocked_during_turn(&mut core, &id, "other");
}

#[test]
fn acp_setting_config_echo_of_approved_build_keeps_the_edit_card() {
    let (mut core, id, _) = setting_agent(
        "build-echo",
        &[
            "modes:plan,build,auto",
            "mode-config:plan,build,auto",
            "echo-mode-before-edit",
        ],
    );
    approve_exit(&mut core, &id, "build", true);
    wait_step(
        &mut core,
        |c| !c.queue.items_of(&id).is_empty(),
        "edit after config echoed build",
    );
    let edit = core.queue.items_of(&id)[0].id.clone();
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(a.reported_mode(), Some("build"));
    assert_eq!(a.asks_mode(&edit), Some(false));
    assert!(a.mode_unmet() && !a.reader_blocked_for_test());
    core.answer(&edit, queue::Answer::AllowOnce, true).unwrap();
    core.stop().unwrap();
}

#[test]
fn acp_setting_return_to_build_after_plan_needs_another_yes() {
    let (mut core, id, _) =
        allow_plan_exit("build-return", "build,plan,build", "hold-after-reports");
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.reported_mode() == Some("build") && a.reader_blocked_for_test()
        },
        "blocked on return to build",
    );
    assert!(core.entries[&id].acp.as_ref().unwrap().prompting());
    core.stop().unwrap();
}

#[test]
fn acp_setting_new_limit_ends_approved_build_even_when_the_pick_is_busy() {
    let (mut core, id, _) = allow_plan_exit("build-busy", "build", "ask-after-switch");
    wait_step(
        &mut core,
        |c| !c.queue.items_of(&id).is_empty(),
        "edit in build",
    );
    let a = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    for cap in [PermissionChoice::Auto, PermissionChoice::Ask] {
        assert_eq!(
            a.start_live_mode_switch(CanonicalMode::Plan, cap)
                .unwrap_err(),
            "switch when the agent is idle"
        );
        assert_eq!(a.reader_blocked_for_test(), cap == PermissionChoice::Ask);
    }
    core.stop().unwrap();
}

#[test]
fn acp_setting_approved_build_survives_idle_pumps_but_not_an_unlimited_handoff() {
    let (mut core, id, _) = allow_plan_exit("spent-free", "build", "ask-after-switch");
    wait_step(
        &mut core,
        |c| !c.queue.items_of(&id).is_empty(),
        "edit in build",
    );
    core.refresh().unwrap();
    let a = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    assert!(a.prompting() && a.mode_unmet() && !a.reader_blocked_for_test());
    a.hold_handoff("free".into(), None, None, None);
    assert!(a.reader_blocked_for_test());
    core.stop().unwrap();
}

#[test]
fn acp_setting_above_limit_report_and_ask_in_one_batch_cannot_auto_allow() {
    let (mut core, id, log) = allow_plan_exit("switch-batch", "turbo", "ask-in-batch");
    let reply = |rpc: &str| {
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|m| m["id"] == rpc)
    };
    wait_for("both events queued", &mut || reply("agent-3").is_some());
    let entry = core.entries.get_mut(&id).unwrap();
    let a = entry.acp.as_mut().unwrap();
    a.pump(
        &mut entry.meta,
        &mut core.queue,
        true,
        PermissionChoice::Auto,
        false,
    )
    .unwrap()
    .unwrap();
    assert_eq!(a.reported_mode(), Some("turbo"));
    assert!(core.queue.items_of(&id).is_empty());
    wait_for("refusal", &mut || reply("agent-2").is_some());
    assert_eq!(
        reply("agent-2").unwrap()["result"]["outcome"]["outcome"],
        "cancelled"
    );
    core.stop().unwrap();
}

#[test]
fn acp_setting_tighter_handoff_ends_approved_build_immediately() {
    let (mut core, id, _) = allow_plan_exit("switch-handoff", "build", "ask-after-switch");
    wait_step(
        &mut core,
        |c| !c.queue.items_of(&id).is_empty(),
        "edit in build",
    );
    let a = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    assert_eq!(a.reported_mode(), Some("build"));
    assert!(a.prompting() && !a.reader_blocked_for_test());
    a.hold_handoff("lower".into(), None, None, Some(CanonicalMode::Manual));
    assert!(a.reader_blocked_for_test());
    let edit = core.queue.items_of(&id)[0].id.clone();
    assert!(
        core.answer(&edit, crate::queue::Answer::AllowOnce, true)
            .is_err()
    );
    core.answer(&edit, crate::queue::Answer::Deny, true)
        .unwrap();
    core.stop().unwrap();
}

#[test]
fn acp_setting_answer_after_turn_end_cannot_authorize_build() {
    let (mut core, id, _) = allow_plan_exit("switch-ended", "build", "end-before-answer");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("build"),
        "late build",
    );
    let a = core.entries[&id].acp.as_ref().unwrap();
    assert!(!a.prompting() && a.mode_unmet());
    assert!(a.reader_blocked_for_test());
    core.stop().unwrap();
}

#[test]
fn acp_setting_a_tighter_handoff_blocks_the_running_reader_immediately() {
    let (home, project) = acp_home("handoff-reader");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "fake", &log, &["modes:accept-edits,request-review"]);
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full_access(&mut core, true);
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::AcceptEdits, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().handshaken(),
        "open",
    );
    core.prompt_as_user(&id, "hold".into()).unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            c.entries[&id].acp.as_ref().unwrap().prompting()
        },
        "running turn",
    );
    let agent = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    agent.hold_handoff(
        "within".into(),
        None,
        None,
        Some(CanonicalMode::AcceptEdits),
    );
    assert!(!agent.mode_unmet());
    assert!(!agent.reader_blocked_for_test());
    agent.hold_handoff("lower".into(), None, None, Some(CanonicalMode::Manual));
    assert!(agent.prompting());
    assert!(agent.mode_unmet());
    assert!(agent.reader_blocked_for_test());
    core.stop().unwrap();
}

#[test]
fn acp_core_auto_table_for_gemini_and_other_agents() {
    let (home, project) = acp_home("core-auto-table");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "fake",
        &log,
        &["modes:auto,request-review,turbo", "mode-set-hang"],
    );
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full_access(&mut core, true);
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().handshaken(),
        "open",
    );
    let meta = core.entries[&id].meta.clone();
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .check_core_auto_table_for_test(&meta);
    core.stop().unwrap();
}

#[test]
fn gemini_full_access_capped_to_auto_enforces_core_auto() {
    let (home, project) = acp_home("gemini-full-to-auto");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full_access(&mut core, true);
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().ready(),
        "open",
    );
    core.set_mode("user", &id, "full-access").unwrap();
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.reported_mode() == Some("turbo") && a.ready()
        },
        "full access",
    );
    core.entries[&id]
        .acp
        .as_ref()
        .unwrap()
        .check_three_auto_cards(false);
    let agent = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
    agent.hold_handoff("cap".into(), None, None, Some(CanonicalMode::Auto));
    assert!(agent.mode_unmet());
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.reported_mode() == Some("request-review") && a.ready()
        },
        "lowered to asking mode",
    );
    core.entries[&id]
        .acp
        .as_ref()
        .unwrap()
        .check_three_auto_cards(true);
    let modes: Vec<_> = logged_methods(&log, "session/set_mode")
        .into_iter()
        .filter_map(|v| v["params"]["modeId"].as_str().map(String::from))
        .collect();
    assert_eq!(modes, vec!["turbo", "request-review"]);
    let file = fs::canonicalize(&project).unwrap().join("a.txt");
    core.prompt_as_user(&id, format!("edit:{}", file.display()))
        .unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let a = c.entries[&id].acp.as_ref().unwrap();
            (file.exists() && !a.prompting() && a.ready()) || !c.queue.items_of(&id).is_empty()
        },
        "ordinary edit in core Auto",
    );
    assert!(core.queue.items_of(&id).is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "hello\nworld\n");
    assert_eq!(core.entries[&id].meta.ran_mode.as_deref(), Some("auto"));
    core.prompt_as_user(
        &id,
        r#"terminal:1:{"command":"git","args":["push"]}"#.into(),
    )
    .unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(&id).is_empty()
        },
        "git push card in core Auto",
    );
    let items = core.queue.items_of(&id);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].text.contains("git push"), "{}", items[0].text);
    core.stop().unwrap();
}

#[test]
fn acp_pending_mode_switch_never_auto_answers_an_in_between_edit_ask() {
    let (home, project) = acp_home("pending-switch-ask");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "fake",
        &log,
        &[
            "modes:accept-edits,request-review,auto",
            "mode-set-asks-then-fails",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::AcceptEdits, Some("fake"))
        .unwrap();
    core.permission_answers(&project, true).unwrap();
    let id = start_acp(&mut core, &project, "fake");
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.ready() && a.reported_mode() == Some("accept-edits")
        },
        "initial accept-edits",
    );
    core.set_mode("user", &id, "auto").unwrap();
    wait_step(
        &mut core,
        |c| !c.entries[&id].acp.as_ref().unwrap().mode_in_flight(),
        "refused switch",
    );
    let items = core.queue.items_of(&id);
    assert_eq!(
        items.len(),
        1,
        "in-between edit ask must queue a card: {items:?}"
    );
    assert!(items[0].text.contains("Edit a.txt"), "{}", items[0].text);
    let sent = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        !sent.contains(r#""optionId""#),
        "pending switch must never auto-answer: {sent}"
    );
    assert!(
        !sent.contains(r#""cancelled""#),
        "edit ask within allowed AcceptEdits must become a card, not be cancelled: {sent}"
    );
    core.stop().unwrap();
}

#[test]
fn acp_auto_in_plan_still_auto_answers_safe_read_and_cards_three_acts() {
    let (home, project) = acp_home("auto-in-plan");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,plan,auto"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "initial Auto in asking mode",
    );
    core.prompt_as_user(&id, "plan-read-and-push".into())
        .unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(&id).is_empty()
        },
        "git push card after auto-answered read in Plan",
    );
    let items = core.queue.items_of(&id);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(
        items[0].text.contains("git push"),
        "read in Plan must auto-answer and git push must card: {}",
        items[0].text
    );
    let sent = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        sent.contains(r#""optionId":"once""#),
        "safe read in Plan must be auto-answered: {sent}"
    );
    let acp = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(acp.reported_mode(), Some("plan"));
    assert!(acp.mode_unmet());
    assert!(!acp.reader_blocked_for_test());
    let push_item = items[0].id.clone();
    core.answer(&push_item, queue::Answer::Deny, true).unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.ready() && a.reported_mode() == Some("request-review")
        },
        "restored to asking mode after Plan turn",
    );
    core.stop().unwrap();
}

#[test]
fn acp_refused_looser_pick_in_auto_keeps_plan_requests_working() {
    let (home, project) = acp_home("refused-pick-plan");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &[
            "modes:request-review,plan,auto,turbo",
            "mode-set-fails-once",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full_access(&mut core, true);
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "initial Auto in asking mode",
    );
    core.set_mode("user", &id, "full-access").unwrap();
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            !a.mode_in_flight() && a.ready()
        },
        "refused looser pick settles in asking mode",
    );
    core.prompt_as_user(&id, "plan-read-and-push".into())
        .unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(&id).is_empty()
                || fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains(r#""cancelled""#)
        },
        "git push card or cancelled ask in Plan",
    );
    let sent = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        !sent.contains(r#""cancelled""#),
        "refused pick must not cancel Plan asks: {sent}"
    );
    assert!(
        sent.contains(r#""optionId":"once""#),
        "safe read in Plan must still auto-answer: {sent}"
    );
    let items = core.queue.items_of(&id);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].text.contains("git push"), "{}", items[0].text);
    let push_item = items[0].id.clone();
    core.answer(&push_item, queue::Answer::Deny, true).unwrap();
    wait_step(
        &mut core,
        |c| {
            c.tick().unwrap();
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.ready() && a.reported_mode() == Some("request-review")
        },
        "restored to asking mode after Plan turn",
    );
    core.stop().unwrap();
}

#[test]
fn acp_auto_opening_in_plan_refuses_asks_after_failed_switch() {
    let (home, project) = acp_home("plan-refused-start");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &[
            "modes:plan,request-review,auto",
            "mode-set-fails",
            "ask-after-refusal",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    let reply = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find(|m| m["id"] == "agent-1")
    };
    wait_step(
        &mut core,
        |c| {
            let a = c.entries[&id].acp.as_ref().unwrap();
            a.handshaken() && !a.mode_in_flight() && reply().is_some()
        },
        "refused startup switch and refused edit ask",
    );
    let acp = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(acp.reported_mode(), Some("plan"));
    assert!(!acp.ready());
    assert!(acp.mode_unmet());
    assert!(acp.reader_blocked_for_test());
    assert!(
        acp.read_tail(200, true)
            .contains("This chat takes no messages")
    );
    assert_eq!(
        reply().unwrap()["result"]["outcome"]["outcome"],
        "cancelled"
    );
    assert!(!fs::read_to_string(&log).unwrap().contains(r#""optionId""#));
    assert!(core.queue.items_of(&id).is_empty());
    core.stop().unwrap();
}

#[test]
fn acp_setting_reader_and_asks_are_closed_while_held() {
    let (mut core, id, log) =
        setting_agent("reader-held", &["modes:turbo,request-review", "ask-held"]);
    fs::write(log.with_extension("log.report"), "").unwrap();
    let replies = || {
        fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|m| m["id"].is_string())
            .collect::<Vec<_>>()
    };
    wait_step(&mut core, |_| replies().len() == 3, "three refusals");
    for msg in replies() {
        if msg["id"] == "agent-3" {
            assert_eq!(msg["result"]["outcome"]["outcome"], "cancelled");
        } else {
            assert_eq!(msg["error"]["message"], "agent is busy");
        }
    }
    assert!(core.queue.items_of(&id).is_empty());
    core.stop().unwrap();
}

#[test]
fn acp_setting_fixed_arguments_and_plan_still_limit_work() {
    for (n, args) in [
        ["modes:turbo,request-review", "--mode=auto"],
        ["modes:accept-edits,request-review", "--mode=plan"],
        [
            "modes:turbo,request-review",
            "--dangerously-skip-permissions",
        ],
    ]
    .into_iter()
    .enumerate()
    {
        let (mut core, id, _) = setting_agent(&format!("fixed-setting-{n}"), &args);
        let agent = core.entries[&id].acp.as_ref().unwrap();
        assert!(!agent.spawned_with_skip());
        assert!(!agent.ready(), "{args:?}");
        // The limit Auto sends the asking mode by itself; the limit Plan has no mode to send here.
        if !agent.mode_in_flight() {
            core.set_mode("user", &id, "manual").unwrap();
        }
        wait_step(
            &mut core,
            |c| c.entries[&id].acp.as_ref().unwrap().ready(),
            "owner release",
        );
        core.stop().unwrap();
    }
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
fn acp_peer_clamped_mode_set_reply_does_not_store_the_pick() {
    let (home, project) = acp_home("peer-clamps-reply");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &[
            "modes:request-review,accept-edits",
            "mode-set-clamps:request-review",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");

    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken()),
        "handshake",
    );
    core.set_mode("user", &id, "accept-edits").unwrap();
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
        Some("accept-edits"),
        "peer reply returning request-review must NOT set ran_mode = accept-edits"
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
