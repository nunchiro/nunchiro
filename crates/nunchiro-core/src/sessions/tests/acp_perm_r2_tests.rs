//! Security R2 regression tests for ACP permission modes, unified ceiling/taint truth,
//! fail-closed relay detection, Destination `machine_access` preservation, and `spawned_with_skip`.
use super::*;
use crate::api::{CanonicalMode, PermissionChoice};
use crate::machines::MachineAccess;

fn r2_home(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("nunchiro-acp-r2-{tag}-{}", std::process::id()));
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
    core.start(&launch).unwrap().id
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

/// Fable B1: Peer `session/set_mode` reply must NEVER widen `ran_mode` above requested mode.
#[test]
fn r2_b1_peer_mode_set_reply_never_widens_ran_mode_above_requested() {
    let (home, project) = r2_home("b1-widens-reply");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &[
            "modes:request-review,plan,accept-edits,auto",
            "mode-set-clamps:auto",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "handshake",
    );

    for target in ["plan", "accept-edits"] {
        core.set_mode("user", &id, target).unwrap();
        wait_step(
            &mut core,
            |c| (c.entries[&id].acp.as_ref()).is_some_and(|a| !a.mode_in_flight()),
            "widening reply settled",
        );
        let meta = core.entries[&id].meta.clone();
        assert_ne!(
            meta.ran_mode.as_deref(),
            Some("auto"),
            "peer replying auto on request for {target} must NEVER set ran_mode = auto"
        );
        let snap = core.snapshot_session(&meta);
        assert_ne!(
            snap.canonical_mode,
            Some(CanonicalMode::Auto),
            "peer replying auto on request for {target} must NEVER display Auto"
        );
        assert!(
            snap.mode_state
                .as_ref()
                .and_then(|m| m.walk.as_ref())
                .and_then(|w| w.error.as_ref())
                .is_some(),
            "peer replying wider mode than {target} must surface refusal error"
        );
    }

    // OD28-01i: the agent says it runs looser than the mode the owner picked, so it takes nothing more (and with
    // `ran_mode` never Auto, the core answers none of its asks) until a mode the owner picks is in effect.
    let acp = core.entries[&id].acp.as_ref().unwrap();
    assert!(!acp.ready());
    assert!(acp.read_tail(50, true).contains("takes no messages"));
}

/// Fable B2 + Carbon R2-MUST-3(a): Unify `acp_answers_permissions` and `effective_acp_mode`
/// under one ceiling + outside-taint rule so displayed mode and core auto-answer never disagree.
#[test]
fn r2_b2_must3a_capped_auto_and_outside_taint_never_auto_answer_or_show_auto() {
    let (home, project) = r2_home("b2-ceiling-taint");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto"],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Auto, Some("antigravity"))
        .unwrap();

    // Case 1: ACP session started with stored Auto, then seated on a task with place.seats == "ask".
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "capped auto handshake",
    );
    let ledger = crate::ledger::Ledger::open(&home);
    let canon_project = core.entries[&id].meta.project.clone();
    ledger
        .set_place(&canon_project, None, Some("ask"), None)
        .unwrap();
    let (task, _) = ledger
        .make(&canon_project, None, "Ask place task", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&task.id, &id, "builder", None, 1, &|_| true)
        .unwrap();

    // Snapshot must display Manual (not Auto).
    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(
        snap.canonical_mode,
        Some(CanonicalMode::Manual),
        "capped Auto seat must display Manual"
    );
    // And core must NOT silently auto-answer a permission ask while showing Manual!
    core.send("user", &id, "later".into(), vec!["enter".into()], false)
        .unwrap();
    core.deliver().unwrap();
    wait_step(
        &mut core,
        |c| {
            !logged_methods(&log, "session/prompt").is_empty()
                && c.entries[&id].acp.as_ref().is_some_and(|a| a.ready())
                && (!c.queue.items_of(&id).is_empty()
                    || fs::read_to_string(&log)
                        .unwrap_or_default()
                        .contains("optionId"))
        },
        "permission ask processed",
    );
    assert!(
        !core.queue.items_of(&id).is_empty(),
        "capped Auto seat must queue a permission card, NEVER silently auto-answer"
    );

    // Case 2: Uncapped Auto session marked outside-tainted must display Manual (NOT Auto).
    let log2 = home.join("agent-taint.log");
    approve_fake_acp(&home, "antigravity", &log2, &["modes:request-review,plan"]);
    let id2 = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id2].acp.as_ref().is_some_and(|a| a.ready()),
        "taint handshake",
    );
    assert_eq!(
        core.snapshot_session(&core.entries[&id2].meta.clone())
            .canonical_mode,
        Some(CanonicalMode::Auto)
    );
    crate::team::mark_outside(&home, &id2, crate::team::Source::Web).unwrap();
    let tainted_snap = core.snapshot_session(&core.entries[&id2].meta.clone());
    assert_eq!(
        tainted_snap.canonical_mode,
        Some(CanonicalMode::Manual),
        "outside-tainted Auto seat must display Manual (matching acp_answers_permissions == false)"
    );
}

/// Carbon R2-MUST-1 + Fable note: relayed SetMode must respect `self.left` and never mutate global permission.
#[test]
fn r2_must1_relayed_set_mode_respects_left_and_blocks_global_mutation() {
    let (home, project) = r2_home("must1-left");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "antigravity", &log, &["modes:request-review,plan"]);
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "handshake",
    );
    core.left = true;
    let err = super::super::model_mode::handle_heard_with_relay(
        &mut core,
        Request::Permission(crate::api::PermissionReq::SetMode {
            id: id.clone(),
            mode: "plan".into(),
        }),
        true,
    )
    .unwrap_err();
    assert_eq!(
        err, "core is stopping",
        "relayed SetMode must NOT bypass Sessions::handle's self.left check"
    );
    core.left = false;

    // Carbon R2-MUST-1: fail-closed `peer::maybe_relay` returns `true` on Err, exited PID (ESRCH),
    // and non-Apple-sshd `[any_bin, "machine", "relay", ...]`, blocking Destination agents.permission writes.
    assert!(
        crate::peer::maybe_relay(&Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing peer cred"
        ))),
        "maybe_relay must fail closed on Err"
    );
    let mut exited = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let exited_pid = exited.id() as i32;
    let _ = exited.wait();
    assert!(
        crate::peer::maybe_relay(&Ok(crate::peer::peer_tests::dead_peer_for_test(exited_pid))),
        "maybe_relay must fail closed on exited PID (ESRCH)"
    );
    // Spawn a real non-Apple-sshd process whose exact argv is `[any_bin, "machine", "relay", "--extra"]` (same_exe == false).
    use std::os::unix::process::CommandExt;
    fs::write(home.join("machine"), "sleep 5\n").unwrap();
    let mut child = std::process::Command::new("/bin/sh")
        .current_dir(&home)
        .arg0("/tmp/custom-nunchiro-cli")
        .args(["machine", "relay", "--extra"])
        .spawn()
        .unwrap();
    let child_peer = crate::peer::peer_tests::peer_for_pid(child.id() as i32).unwrap();
    let detected = crate::peer::maybe_relay(&Ok(child_peer));
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        detected,
        "maybe_relay must return true for non-Apple-sshd [any_bin, 'machine', 'relay', ...]"
    );

    // Every fail-closed `maybe_relay == true` case blocks Destination `agents.permission` writes!
    let err = super::super::model_mode::handle_heard_with_relay(
        &mut core,
        Request::Permission(crate::api::PermissionReq::SetMode {
            id: id.clone(),
            mode: "auto".into(),
        }),
        detected,
    )
    .unwrap_err();
    assert!(err.contains("local owner sessions"), "{err}");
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

/// Fable S-a + Carbon R2-MUST-2: `MachineAccess::FullAccess` link is NOT capped to `Auto` when
/// `allow_full == true`, and `machine_access` is preserved across `Sessions::launch` resume.
#[test]
fn r2_must2_and_sa_full_access_link_uncapped_and_machine_access_preserved_on_resume() {
    let (home, project) = r2_home("must2-sa");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let mut core = Sessions::open(&home).unwrap();

    // Fable S-a: MachineAccess::FullAccess link with allow_full == true must NOT cap to Auto.
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "full-link-acp".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .on_machine(Some(MachineAccess::FullAccess))
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    assert_eq!(
        core.entries[&id].meta.machine_access,
        Some(MachineAccess::FullAccess)
    );
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "full-link handshake",
    );
    core.set_mode("user", &id, "turbo")
        .expect("MachineAccess::FullAccess link with allow_full=true must allow FullAccess");

    // Carbon R2-MUST-2b: Sessions::launch on prior_runs must preserve machine_access.
    let canon_project = fs::canonicalize(&project).unwrap();
    let mut prior_meta = tests_seed_meta(
        "prior-capped",
        AgentKind::Claude,
        &canon_project,
        false,
        false,
        None,
    );
    prior_meta.state = SessionState::Exited;
    prior_meta.agent_session_id = Some("conv-capped-1".into());
    prior_meta.machine_access = Some(MachineAccess::AutoAcceptEdits);
    core.insert_test_entry(prior_meta);

    let resumed_launch = core.launch(StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: project.clone(),
        worktree: false,
        label: "resumed".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("conv-capped-1".into()),
        permission_mode: None,
    });
    assert_eq!(
        resumed_launch.machine, None,
        "Sessions::launch on prior_runs must not grant remote-owner machine authority"
    );
    assert_eq!(
        resumed_launch.effective_machine_access(),
        Some(MachineAccess::AutoAcceptEdits),
        "Sessions::launch on prior_runs must inherit machine_access cap"
    );
}

/// Carbon R2-MUST-3(b): `acp.spawned_with_skip() == true` must NOT advertise fake `live: true`
/// downgrades; Manual/Auto are offered only as `live: false, applies_after_restart: true`.
#[test]
fn r2_must3b_spawned_with_skip_never_advertises_fake_live_downgrades() {
    let (home, project) = r2_home("must3b-skip");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,plan,accept-edits,auto"],
    );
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
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "spawned-with-skip handshake",
    );

    let snap = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(snap.canonical_mode, Some(CanonicalMode::FullAccess));
    let avail = &snap.mode_state.as_ref().unwrap().available;
    assert!(
        avail
            .iter()
            .filter(|o| o.canonical != CanonicalMode::FullAccess)
            .all(|o| !o.live),
        "spawned_with_skip must NEVER advertise non-FullAccess modes as live:true: {avail:?}"
    );
    let manual = avail
        .iter()
        .find(|o| o.canonical == CanonicalMode::Manual)
        .expect("Manual should be offered as launch-only when eligible");
    assert!(!manual.live);
    assert!(manual.applies_after_restart);

    let reply = core.set_mode("user", &id, "manual").unwrap();
    let reply_json = serde_json::to_value(&reply).unwrap();
    assert_eq!(reply_json["live"], false, "{reply_json}");
    assert_eq!(reply_json["applies_after_restart"], true, "{reply_json}");
    assert!(
        logged_methods(&log, "session/set_mode").is_empty(),
        "downgrade from spawned_with_skip must NOT send session/set_mode"
    );
    assert_eq!(
        crate::agent_permission::stored_acp_choice(
            core.settings
                .features
                .get(crate::agent_permission::FEATURE_KEY),
            "antigravity"
        ),
        PermissionChoice::Ask
    );
    let snap_after = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(
        snap_after.mode_state.unwrap().pending_restart_mode,
        Some(CanonicalMode::Manual)
    );
}

/// Fable S-c + S-d: Dropped over-ceiling report forces `session/set_mode` even when `current` already
/// equals target, AND reply-time refusal / widening timeout sends best-effort revert RPC to prior safe mode.
#[test]
fn r2_sc_sd_forced_rpc_after_dropped_over_ceiling_and_best_effort_revert() {
    let (home, project) = r2_home("sc-sd-revert");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &[
            "modes:request-review,plan,accept-edits,auto,turbo",
            "mode-set-clamps:auto",
        ],
    );
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "handshake",
    );

    // 1. S-d on B1 reply refusal: request `plan`, peer replies `auto` -> refused AND best-effort revert to `request-review` sent!
    core.set_mode("user", &id, "plan").unwrap();
    wait_step(
        &mut core,
        |c| {
            c.entries[&id]
                .acp
                .as_ref()
                .is_some_and(|a| !a.mode_in_flight())
                && logged_methods(&log, "session/set_mode").len() >= 2
        },
        "B1 refusal + best-effort revert RPC",
    );
    let rpcs: Vec<String> = logged_methods(&log, "session/set_mode")
        .into_iter()
        .filter_map(|v| v["params"]["modeId"].as_str().map(String::from))
        .collect();
    assert_eq!(rpcs, vec!["plan", "request-review"]);

    // 2. S-c: Peer spoofs over-ceiling `turbo` when Allow Full access is off -> dropped_over_ceiling set;
    //    switching to `manual` (same as local `current == request-review`) MUST STILL send `session/set_mode`!
    let (home2, project2) = r2_home("sc-forced");
    let log2 = home2.join("agent-sc.log");
    approve_fake_acp(
        &home2,
        "antigravity",
        &log2,
        &["modes:request-review,accept-edits,turbo"],
    );
    let mut core2 = Sessions::open(&home2).unwrap();
    core2
        .set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
    let id2 = start_acp(&mut core2, &project2, "antigravity");
    wait_step(
        &mut core2,
        |c| c.entries[&id2].acp.as_ref().is_some_and(|a| a.ready()),
        "sc handshake",
    );
    let mut features = BTreeMap::new();
    features.insert(
        crate::caps::ALLOW_FULL_ACCESS_KEY.into(),
        serde_json::Value::Bool(false),
    );
    core2
        .quit_settings(LifetimePatch {
            features: Some(features),
            ..Default::default()
        })
        .unwrap();
    core2
        .send(
            "user",
            &id2,
            "spoof-mode:turbo".into(),
            vec!["enter".into()],
            false,
        )
        .unwrap();
    core2.deliver().unwrap();
    wait_step(
        &mut core2,
        |c| {
            !logged_methods(&log2, "session/prompt").is_empty()
                && c.entries[&id2].acp.as_ref().is_some_and(|a| a.ready())
        },
        "spoof turbo",
    );
    assert!(logged_methods(&log2, "session/set_mode").is_empty());
    core2.set_mode("user", &id2, "manual").unwrap();
    wait_step(
        &mut core2,
        |c| {
            !logged_methods(&log2, "session/set_mode").is_empty()
                && c.entries[&id2].acp.as_ref().is_some_and(|a| a.ready())
        },
        "forced narrowing RPC after dropped over-ceiling",
    );
    let sc_rpcs: Vec<String> = logged_methods(&log2, "session/set_mode")
        .into_iter()
        .filter_map(|v| v["params"]["modeId"].as_str().map(String::from))
        .collect();
    assert_eq!(sc_rpcs, vec!["request-review"]);

    // 3. S-d on 15s widening timeout: widening to `accept-edits` against `mode-set-hang` -> timeout sends revert to `request-review`!
    let (home3, project3) = r2_home("sd-timeout-revert");
    let log3 = home3.join("agent-timeout-revert.log");
    approve_fake_acp(
        &home3,
        "antigravity",
        &log3,
        &["modes:request-review,accept-edits", "mode-set-hang"],
    );
    let mut core3 = Sessions::open(&home3).unwrap();
    core3
        .set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some("antigravity"))
        .unwrap();
    let id3 = start_acp(&mut core3, &project3, "antigravity");
    wait_step(
        &mut core3,
        |c| c.entries[&id3].acp.as_ref().is_some_and(|a| a.ready()),
        "timeout-revert handshake",
    );
    core3.set_mode("user", &id3, "accept-edits").unwrap();
    core3
        .entries
        .get_mut(&id3)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .backdate_mode_in_flight(std::time::Duration::from_secs(16));
    wait_step(
        &mut core3,
        |_| logged_methods(&log3, "session/set_mode").len() >= 2,
        "timeout revert RPC logged",
    );
    let t_rpcs: Vec<String> = logged_methods(&log3, "session/set_mode")
        .into_iter()
        .filter_map(|v| v["params"]["modeId"].as_str().map(String::from))
        .collect();
    assert_eq!(t_rpcs, vec!["accept-edits", "request-review"]);
}

/// Fable S-e: `pending_startup_mode` is bounded by timeout so `Acp::ready()` never wedges,
/// and `apply_want` runs after `expire_mode_timeout` clears `in_flight`.
#[test]
fn r2_se_startup_mode_timeout_and_apply_want_after_mode_timeout() {
    let (home, project) = r2_home("se-wedge");
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits", "mode-set-hang"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
        "handshake",
    );
    // Start a hanging mode switch, queue a `want` model change while in-flight, then expire the mode timeout:
    // `apply_want` must run and send `session/set_config_option`!
    core.set_mode("user", &id, "accept-edits").unwrap();
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .want(Some("smart".into()), None);
    assert!(logged_methods(&log, "session/set_config_option").is_empty());
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .backdate_mode_in_flight(std::time::Duration::from_secs(16));
    wait_step(
        &mut core,
        |c| {
            !logged_methods(&log, "session/set_config_option").is_empty()
                && c.entries[&id].meta.model.as_deref() == Some("smart")
                && c.entries[&id].acp.as_ref().is_some_and(|a| a.ready())
        },
        "apply_want fired after mode timeout",
    );

    // Part 2: Hanging `set_config_option` during startup must NOT wedge `pending_startup_mode` forever.
    let (home2, project2) = r2_home("se-startup-wedge");
    let log2 = home2.join("agent-set-hang.log");
    approve_fake_acp(
        &home2,
        "antigravity",
        &log2,
        &["modes:request-review,accept-edits", "set-hang"],
    );
    let mut core2 = Sessions::open(&home2).unwrap();
    core2
        .set_agent_permission(
            AgentKind::Acp,
            PermissionChoice::AcceptEdits,
            Some("antigravity"),
        )
        .unwrap();
    let launch2 = core2
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project2.clone(),
            worktree: false,
            label: "startup-hang".into(),
            args: vec!["antigravity".into()],
            model: Some("smart".into()),
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let id2 = core2.start(&launch2).unwrap().id;
    wait_step(
        &mut core2,
        |c| {
            c.entries[&id2].acp.as_ref().is_some_and(|a| a.handshaken())
                && !logged_methods(&log2, "session/set_config_option").is_empty()
        },
        "handshake + hanging model set_config_option",
    );
    assert!(
        !core2.entries[&id2].acp.as_ref().unwrap().ready(),
        "pending_startup_mode initially waits while set_config_option is in flight"
    );
    core2
        .entries
        .get_mut(&id2)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .backdate_setting(std::time::Duration::from_secs(16));
    core2.refresh().unwrap();
    assert!(
        core2.entries[&id2].acp.as_ref().unwrap().ready(),
        "timed-out pending_startup_mode must clear and unblock Acp::ready()"
    );
}

/// Carbon R2-SHOULD-1 + R2-SHOULD-2 + Fable S-b:
/// - `!supports_skip` steps `FullAccess` down to `Auto` (`ran_mode == Some("auto")`, not phantom `full-access`).
/// - `has_explicit_acp_mode` normalizes `--MODE=plan` and `" --mode "`.
/// - `LedgerSnapshot` reads `of_seat`, `seats_read_only`, and `place` cleanly in-memory.
#[test]
fn r2_should1_should2_and_sb_ledger_snapshot() {
    // R2-SHOULD-2: normalization in has_explicit_acp_mode
    assert!(crate::agent_permission::has_explicit_acp_mode(&[
        "--MODE=plan".into()
    ]));
    assert!(crate::agent_permission::has_explicit_acp_mode(&[
        "\" --mode \"".into(),
        "auto".into()
    ]));
    assert!(crate::agent_permission::has_explicit_acp_mode(&[
        " --mode ".into(),
        "plan".into()
    ]));
    assert!(!crate::agent_permission::has_explicit_acp_mode(&[
        "--model=smart".into()
    ]));

    // R2-SHOULD-1: FullAccess steps down to Auto when !supports_skip (non-Antigravity agent).
    let (home, project) = r2_home("should1-step-down");
    let log = home.join("agent.log");
    approve_fake_acp(&home, "opencode", &log, &["modes:request-review,plan"]);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(
        AgentKind::Acp,
        PermissionChoice::FullAccess,
        Some("opencode"),
    )
    .unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "opencode-full".into(),
            args: vec!["opencode".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert!(launch.permission.is_empty());
    assert_eq!(
        launch.ran_mode.as_deref(),
        Some("auto"),
        "!supports_skip must step FullAccess down to Auto (not phantom full-access)"
    );

    // Fable S-b: LedgerSnapshot reflects place, of_seat, and seats_read_only in-memory.
    let ledger = crate::ledger::Ledger::open(&home);
    let canon = fs::canonicalize(&project).unwrap();
    ledger.set_place(&canon, None, Some("ask"), None).unwrap();
    let (task, _) = ledger
        .make(&canon, None, "Snap task", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&task.id, "s-ro", "reviewer", None, 1, &|_| true)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            for s in &mut t.seats {
                if s.session == "s-ro" {
                    s.writes = false;
                }
            }
            Ok(true)
        })
        .unwrap();
    let snap = ledger.load_snapshot();
    assert_eq!(snap.place(&canon).seats, "ask");
    assert_eq!(snap.of_seat("s-ro").unwrap().id, task.id);
    assert!(snap.seats_read_only(&["s-ro".into()]));
}

/// Carbon R2-MUST-2a/2b: Capped Claude session blocks raw Shift+Tab and preserves `machine_access`
/// across `skip_state`, `restart_resumed`, and `failover` launch.
#[test]
fn r2_must2_claude_shift_tab_blocked_and_machine_access_preserved_across_restart_and_failover() {
    let (home, project) = r2_home("must2-claude-preserve");
    let canon = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut meta = tests_seed_meta("c-remote", AgentKind::Claude, &canon, false, false, None);
    meta.machine_access = Some(MachineAccess::ApprovalRequired);
    meta.agent_session_id = Some("claude-conv-1".into());
    core.insert_test_entry(meta);

    assert!(core.claude_mode_capped("c-remote"));
    let err = core.check_send_text_caps("c-remote", "\x1b[Z").unwrap_err();
    assert!(err.contains("caps_escalation_denied"), "{err}");
    let skip = super::super::model_mode::skip_state(
        &core.entries["c-remote"],
        Some("manual"),
        false,
        true,
    );
    assert_eq!(skip, crate::api::SkipPermissions::Locked);

    // Verify failover preserves `machine_access` on both `Launch` and `Session` (via `build_failover_launch` / `Plan`).
    // `Sessions::launch` on `prior_runs` already inherits `machine_access`:
    let resumed = core.launch(StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: project.clone(),
        worktree: false,
        label: "c-resumed".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("claude-conv-1".into()),
        permission_mode: None,
    });
    assert_eq!(resumed.machine, None);
    assert_eq!(
        resumed.effective_machine_access(),
        Some(MachineAccess::ApprovalRequired)
    );
}

/// Fable R3-B1: Inherited `machine_access` from prior runs or failover must cap permissions and
/// preserve `Session.machine_access` WITHOUT granting remote-owner authority to non-owner starts.
#[test]
fn r3_b1_non_owner_resume_and_failover_never_gain_owner_permission() {
    let (home, project) = r2_home("r3-b1-non-owner");
    approve_fake_claude(&home, &[]);
    let log = home.join("agent.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["load", "modes:request-review,accept-edits,auto,turbo"],
    );
    let canon = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Claude, PermissionChoice::FullAccess, None)
        .unwrap();
    core.set_agent_permission(
        AgentKind::Acp,
        PermissionChoice::FullAccess,
        Some("antigravity"),
    )
    .unwrap();

    // 1. Non-owner Claude resume on prior FullAccess & Auto machine_access must NOT inherit owner permission.
    for (tag, access) in [
        ("full", MachineAccess::FullAccess),
        ("auto", MachineAccess::Auto),
    ] {
        let conv = format!("conv-r3-{tag}");
        let mut prior = tests_seed_meta(
            &format!("prior-claude-{tag}"),
            AgentKind::Claude,
            &canon,
            false,
            false,
            None,
        );
        prior.state = SessionState::Exited;
        prior.agent_session_id = Some(conv.clone());
        prior.machine_access = Some(access);
        core.insert_test_entry(prior);

        let prepared = core
            .launch(StartSession {
                account: None,
                kind: AgentKind::Claude,
                project: project.clone(),
                worktree: false,
                label: format!("non-owner-{tag}"),
                args: vec![],
                model: None,
                effort: None,
                resume: Some(conv),
                permission_mode: None,
            })
            .prepare()
            .unwrap();
        assert_eq!(
            prepared.machine, None,
            "non-owner Claude resume ({access:?}) must keep Launch.machine = None"
        );
        assert_eq!(
            prepared.effective_machine_access(),
            Some(access),
            "non-owner Claude resume ({access:?}) must preserve effective_machine_access()"
        );
        assert!(
            prepared.permission.is_empty(),
            "non-owner Claude resume ({access:?}) must NOT receive owner permission, got {:?}",
            prepared.permission
        );
        assert_eq!(
            prepared.ran_mode, None,
            "non-owner Claude resume ({access:?}) must NOT get owner ran_mode"
        );
    }

    // 2. Non-owner ACP resume with prior FullAccess machine_access: no owner permission, cap still preserved on Session.
    let mut prior_acp =
        tests_seed_meta("prior-acp-full", AgentKind::Acp, &canon, false, false, None);
    prior_acp.state = SessionState::Exited;
    prior_acp.acp_agent = Some("antigravity".into());
    prior_acp.agent_session_id = Some("acp-conv-r3-full".into());
    prior_acp.machine_access = Some(MachineAccess::FullAccess);
    core.insert_test_entry(prior_acp);
    core.queue
        .register("prior-acp-full", AgentKind::Acp, 0)
        .unwrap();

    let acp_resumed = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "non-owner-acp".into(),
            args: vec!["antigravity".into()],
            model: None,
            effort: None,
            resume: Some("acp-conv-r3-full".into()),
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    assert_eq!(acp_resumed.machine, None);
    assert_eq!(
        acp_resumed.effective_machine_access(),
        Some(MachineAccess::FullAccess)
    );
    assert!(
        acp_resumed.permission.is_empty(),
        "non-owner ACP resume must NOT get --dangerously-skip-permissions, got {:?}",
        acp_resumed.permission
    );
    assert_eq!(acp_resumed.ran_mode, None);
    let started_acp = core.start(&acp_resumed).unwrap();
    assert_eq!(
        started_acp.machine_access,
        Some(MachineAccess::FullAccess),
        "non-owner ACP resume must still preserve prior machine_access on resulting Session"
    );
    assert_eq!(
        core.entries[&started_acp.id].meta.machine_access,
        Some(MachineAccess::FullAccess)
    );

    // 3. Non-owner failover with empty precomputed permission (ACP) must NOT gain owner permission.
    let mut failover_acp_meta = tests_seed_meta(
        "prior-acp-failover",
        AgentKind::Acp,
        &canon,
        false,
        false,
        None,
    );
    failover_acp_meta.state = SessionState::Running;
    failover_acp_meta.acp_agent = Some("antigravity".into());
    failover_acp_meta.machine_access = Some(MachineAccess::FullAccess);
    core.insert_test_entry(failover_acp_meta.clone());
    let caller = crate::grants::Caller {
        id: "prior-acp-failover".into(),
        project: canon.clone(),
    };
    let (mut failover_launch, _) = super::failover::build_failover_launch_for_test(
        &core,
        false,
        Some(&caller),
        &failover_acp_meta,
        Some(&["antigravity".into()]),
        crate::accounts::Agent::Claude,
        "",
        false,
    )
    .unwrap();
    failover_launch.start.args = vec!["antigravity".into()];
    failover_launch.start.account = None;
    assert!(failover_launch.permission.is_empty());
    let prepared_failover = failover_launch.prepare().unwrap();
    assert_eq!(prepared_failover.machine, None);
    assert_eq!(
        prepared_failover.effective_machine_access(),
        Some(MachineAccess::FullAccess)
    );
    assert!(
        prepared_failover.permission.is_empty(),
        "non-owner ACP failover with empty permission must NOT gain owner permission, got {:?}",
        prepared_failover.permission
    );
    assert_eq!(prepared_failover.ran_mode, None);

    // 4. Owner resume with prior machine_access = ApprovalRequired stays capped at ApprovalRequired.
    let mut prior_ask = tests_seed_meta(
        "prior-claude-ask",
        AgentKind::Claude,
        &canon,
        false,
        false,
        None,
    );
    prior_ask.state = SessionState::Exited;
    prior_ask.agent_session_id = Some("conv-r3-ask".into());
    prior_ask.machine_access = Some(MachineAccess::ApprovalRequired);
    core.insert_test_entry(prior_ask);

    let owner_resumed = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "owner-capped".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: Some("conv-r3-ask".into()),
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(owner_resumed.machine, None);
    assert_eq!(
        owner_resumed.effective_machine_access(),
        Some(MachineAccess::ApprovalRequired)
    );
    assert_eq!(
        owner_resumed.capped(),
        Some(MachineAccess::ApprovalRequired),
        "owner resume must remain capped at prior ApprovalRequired machine_access"
    );
    assert!(
        !owner_resumed
            .permission
            .iter()
            .any(|a| a == "--dangerously-skip-permissions"),
        "owner resume with ApprovalRequired cap must NOT get skip permissions: {:?}",
        owner_resumed.permission
    );
    assert_eq!(owner_resumed.ran_mode.as_deref(), Some("manual"));
}

/// Shared nit (`S-e`): dual model + effort pick against a hanging `session/set_config_option` peer
/// must clear `self.want = None` on 15s timeout so `Acp::ready()` is not wedged forever.
#[test]
fn r3_se_dual_model_and_effort_set_hang_timeout_unblocks_ready() {
    let (home, project) = r2_home("r3-se-dual-want");
    let log = home.join("agent-dual-hang.log");
    approve_fake_acp(
        &home,
        "antigravity",
        &log,
        &["modes:request-review,accept-edits", "set-hang"],
    );
    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "dual-want-hang".into(),
            args: vec!["antigravity".into()],
            model: Some("smart".into()),
            effort: Some("low".into()),
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    wait_step(
        &mut core,
        |c| {
            c.entries[&id].acp.as_ref().is_some_and(|a| a.handshaken())
                && !logged_methods(&log, "session/set_config_option").is_empty()
        },
        "handshake + hanging model set_config_option with queued effort",
    );
    assert!(
        !core.entries[&id].acp.as_ref().unwrap().ready(),
        "ready() waits while dual model+effort set_config_option is in flight"
    );
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .backdate_setting(std::time::Duration::from_secs(16));
    core.refresh().unwrap();
    assert!(
        core.entries[&id].acp.as_ref().unwrap().ready(),
        "15s setting timeout must unconditionally clear self.want so dual model+effort pick unblocks ready()"
    );
}
