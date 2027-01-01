//! R1 security closure tests for PERM-CANON-01:
//! - Carbon #1 / Fable S5: raw Shift+Tab (`SendKeys`/`SendText`) blocked when Allow Full access is off, `skip_state` reports `Locked`.
//! - Carbon #2 / Fable S5: `restart_permission` / `restart_resumed` / `failover` / `Launch::check_start_args` refuse Full access when off.
//! - Carbon #3 / Fable N5 / Fable S8: preserved `FullAccess` machine link on disk loses `permission_answers` & destination bypasses when off; real link-set refuses `FullAccess`.
//! - Carbon #4 / Fable M2: `--mode turbo` / `--mode=full-access` / unknown `--mode` refused when off and stripped on Home/read-only seats; widening flags (`--settings`, `--profile`) refused when off; `Own` steps down to explicit Auto (R2).
//! - Carbon #5 / Fable S6: ACP never injects `--mode accept-edits`; only Antigravity 1.5+ gets `--dangerously-skip-permissions`.
//! - Carbon #6 / Fable S4: non-owner / read-only ACP resume clears `ran_mode` and `acp_answers_permissions` stays false for `read_only`; `acp_effective_ran_mode` honors entry args.
//! - Fable S1: default-absent `agents.permission` steps down cleanly to `Auto` when locked, while explicit `FullAccess` is refused.
//! - Fable S2: `allow_full_access_unlocked` & `check_feature_patch(null)` fail closed on malformed/unreadable stores or legacy false.
//! - Fable S7 / Carbon #10 / #13: bare ACP keys rejected/ignored and `valid_acp_name` rejects leading `-`/`_`.
use super::*;
use crate::api::{PermissionChoice, SkipPermissions};
use crate::machines::MachineAccess;

fn r1_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nunchiro-r1-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    approve_fake_claude(&dir, &[]);
    dir
}

fn set_allow_full(core: &mut Sessions, on: bool) {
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
fn carbon_m1_raw_shift_tab_blocked_and_skip_state_locked_when_off() {
    let mut f = footer_session("perm-r1-shifttab", "\u{23f5}\u{23f5} bypass permissions on");
    // While Allow Full access is ON, an owner Claude session is not mode-capped.
    assert!(!f.core.claude_mode_capped(&f.id));

    // Turn Allow Full access OFF: raw Shift+Tab via SendKeys AND SendText must be refused.
    set_allow_full(&mut f.core, false);
    assert!(f.core.claude_mode_capped(&f.id));
    let keys_err = f
        .core
        .agent_keys("user", &f.id, vec!["shift+tab".into()], true)
        .unwrap_err();
    assert!(keys_err.contains("caps_escalation_denied"), "{keys_err}");
    let text_err = f.core.check_send_text_caps(&f.id, "\x1b[Z").unwrap_err();
    assert!(text_err.contains("caps_escalation_denied"), "{text_err}");

    // Fable S5: even when the footer is already in bypass permissions, skip_state reports Locked.
    let snap = f.core.snapshot_session(&f.core.entries[&f.id].meta.clone());
    assert_eq!(snap.mode_state.unwrap().skip, SkipPermissions::Locked);
}

#[test]
fn carbon_m2_restart_and_failover_refuse_full_access_before_stop() {
    let mut f = footer_session("perm-r1-restart", "\u{23f5}\u{23f5} bypass permissions on");
    let project = f.core.home.join("proj");
    fs::create_dir_all(&project).unwrap();
    // Seed entry as having run in bypass permissions.
    f.core.entries.get_mut(&f.id).unwrap().meta.ran_mode = Some("bypass permissions".into());
    f.core.entries.get_mut(&f.id).unwrap().skip_chosen = true;

    set_allow_full(&mut f.core, false);

    // 1. Claude restart_permission refuses bypass permissions before stopping.
    let err = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, true)
        .err()
        .unwrap();
    assert!(err.contains("Allow Full access"), "{err}");

    // 2. Claude restart_permission refuses widening `--settings` flag when locked.
    f.core.entries.get_mut(&f.id).unwrap().meta.ran_mode = Some("manual".into());
    let err = f
        .core
        .restart_permission(
            &f.id,
            vec!["--settings".into(), "/tmp/bypass.json".into()],
            vec![],
            None,
            &project,
            true,
        )
        .err()
        .unwrap();
    assert!(err.contains("Allow Full access"), "{err}");

    // 3. Codex restart_permission refuses bypass permission or `--profile` when locked.
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    f.core.entries.get_mut(&f.id).unwrap().meta.ran_mode = Some("full-access".into());
    f.core.entries.get_mut(&f.id).unwrap().permission =
        vec!["--dangerously-bypass-approvals-and-sandbox".into()];
    let err = f
        .core
        .restart_permission(&f.id, vec![], vec![], None, &project, true)
        .err()
        .unwrap();
    assert!(err.contains("Allow Full access"), "{err}");

    // 4. Launch::prepare (failover path) refuses pre-populated `launch.permission` bypass when locked.
    let mut failover_launch = f.core.launch(StartSession {
        account: None,
        kind: AgentKind::Codex,
        project: project.clone(),
        worktree: false,
        label: "failover-codex".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    });
    failover_launch.permission = vec!["--dangerously-bypass-approvals-and-sandbox".into()];
    let err = failover_launch.prepare().err().unwrap();
    assert!(err.contains("Allow Full access"), "{err}");
}

#[test]
fn carbon_m3_preserved_full_access_link_clamped_on_origin_and_destination() {
    let home = r1_home("perm-r1-links");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();

    // Persist a FullAccess machine link to disk while Allow Full access is ON.
    let mut machines = BTreeMap::new();
    machines.insert(
        "studio".into(),
        crate::machines::Config {
            host: Some("studio.local".into()),
            access: MachineAccess::FullAccess,
            projects: [(project.clone(), project.clone())].into_iter().collect(),
            ..Default::default()
        },
    );
    core.settings.machines = machines.clone();
    core.settings.agent_answers.insert(project.clone(), true);
    let mut settings_doc = serde_json::json!({
        "machines": machines,
        "agent_answers": { project.to_string_lossy().to_string(): true }
    });
    fs::write(
        home.join("settings.json"),
        serde_json::to_vec_pretty(&settings_doc).unwrap(),
    )
    .unwrap();

    // Turn Allow Full access OFF through quit_settings (writes disk).
    set_allow_full(&mut core, false);

    // Verify stored link level on disk is STILL FullAccess (never overwritten).
    let on_disk: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("settings.json")).unwrap()).unwrap();
    assert_eq!(on_disk["machines"]["studio"]["access"], "full-access");
    settings_doc["features"] = serde_json::json!({ crate::caps::ALLOW_FULL_ACCESS_KEY: false });
    let _ = settings_doc;

    // Origin session forwarding: `Caller.permission_answers` MUST be false while locked!
    let caller = crate::grants::Caller {
        id: "lead-1".into(),
        project: project.clone(),
    };
    let start_req = Request::Session(crate::api::SessionReq::Start {
        receipt: None,
        env: Default::default(),
        folder: None,
        session: StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "worker".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        },
    });
    let wrapped = core
        .remote_authorize(Some(&caller), "studio", None, &start_req)
        .unwrap();
    let Request::Machine(crate::api::MachineReq::Admit { start, .. }) = wrapped else {
        panic!("expected Admit wrapper");
    };
    let Request::Machine(crate::api::MachineReq::Forwarded {
        caller: fwd_caller, ..
    }) = *start
    else {
        panic!("expected Forwarded inside Admit");
    };
    assert!(
        !fwd_caller.permission_answers,
        "preserved FullAccess link must NOT carry permission_answers=true while locked"
    );
    assert_eq!(
        fwd_caller.access,
        Some(MachineAccess::Auto),
        "preserved FullAccess link must clamp forwarded caller access to Auto while locked"
    );

    // Destination Launch::capped() clamps FullAccess -> Auto when destination Allow Full access is OFF,
    // refusing remote Home-session starts!
    let home_dir = crate::team::Team::open(&home).home();
    fs::create_dir_all(&home_dir).unwrap();
    let mut remote_home = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: home_dir.clone(),
            worktree: false,
            label: "remote-home".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .on_machine(Some(MachineAccess::FullAccess));
    remote_home.home_lock = true;
    let err = remote_home.prepare().err().unwrap();
    assert!(err.contains("Home sessions start only"), "{err}");

    // Real MachineSet request attempting to set FullAccess while locked is refused.
    let err = core
        .handle(Request::Machine(crate::api::MachineReq::MachineSet {
            alias: "studio".into(),
            access: Some(MachineAccess::FullAccess),
            projects: None,
        }))
        .unwrap_err();
    assert!(err.contains("Allow Full access"), "{err}");
}

#[test]
fn fable_m2_and_carbon_m4_own_widening_flags_and_acp_mode_turbo() {
    let home = r1_home("perm-r1-m2-m4");
    let project = home.join("proj");
    fs::create_dir_all(project.join(".claude")).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full(&mut core, false);

    // 1. Widening flags (`--settings` on Claude, `--profile` on Codex) refused when locked.
    let claude_settings = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "claude-settings".into(),
            args: vec!["--settings".into(), "/tmp/evil.json".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare();
    assert!(
        claude_settings
            .err()
            .is_some_and(|e| e.contains("Allow Full access")),
        "Claude --settings must be refused when Allow Full access is OFF"
    );
    let codex_profile = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Codex,
            project: project.clone(),
            worktree: false,
            label: "codex-profile".into(),
            args: vec!["--profile".into(), "yolo".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare();
    assert!(
        codex_profile
            .err()
            .is_some_and(|e| e.contains("Allow Full access")),
        "Codex --profile must be refused when Allow Full access is OFF"
    );

    // 2. `Own` resolving to `FullAccess` via Claude project `.claude/settings.json` steps down to explicit Auto when
    // locked (R2: `Own` never relies on `resolve_own` while locked).
    fs::write(
        project.join(".claude/settings.json"),
        r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
    )
    .unwrap();
    core.set_agent_permission(AgentKind::Claude, PermissionChoice::Own, None)
        .unwrap();
    let claude_own = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "claude-own-bypass".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(claude_own.permission, ["--permission-mode", "auto"]);
    assert_eq!(claude_own.ran_mode.as_deref(), Some("auto"));

    // 3. ACP `--mode turbo`, `--mode=full-access`, and unknown `--mode custom` caught by names_bypass / apply_acp_spawn_args.
    assert!(crate::caps::names_bypass(&["--mode".into(), "turbo".into()]).is_some());
    assert!(crate::caps::names_bypass(&["--mode=full-access".into()]).is_some());
    for bad in [
        vec!["--mode".into(), "turbo".into()],
        vec!["--mode=full-access".into()],
        vec!["--mode".into(), "mystery-mode".into()],
    ] {
        let mut args = bad.clone();
        let err = crate::agent_permission::apply_acp_spawn_args(
            &home,
            &mut args,
            &[],
            crate::agent_permission::acp_seat_cap(false, false, PermissionChoice::FullAccess),
        )
        .unwrap_err();
        assert!(err.contains("Allow Full access"), "{bad:?}: {err}");
    }

    // 4. With Allow Full access ON, DL-A7 Home lock (`<= AcceptEdits`) strips `--mode turbo`, `--mode auto`, and unknown `--mode`.
    set_allow_full(&mut core, true);
    let mut home_args = vec![
        "acp".into(),
        "--mode".into(),
        "turbo".into(),
        "--mode=auto".into(),
        "--mode".into(),
        "unknown-xyz".into(),
    ];
    crate::agent_permission::apply_acp_spawn_args(
        &home,
        &mut home_args,
        &[],
        crate::agent_permission::acp_seat_cap(false, true, PermissionChoice::FullAccess),
    )
    .unwrap();
    assert_eq!(home_args, vec!["acp"]);

    // 5. Read-only ACP (`<= Ask`) strips `--mode accept-edits` as well, keeping `--mode plan`.
    let mut ro_args = vec![
        "acp".into(),
        "--mode".into(),
        "accept-edits".into(),
        "--mode".into(),
        "plan".into(),
    ];
    crate::agent_permission::apply_acp_spawn_args(
        &home,
        &mut ro_args,
        &[],
        crate::agent_permission::acp_seat_cap(true, false, PermissionChoice::FullAccess),
    )
    .unwrap();
    assert_eq!(ro_args, vec!["acp", "--mode", "plan"]);
}

#[test]
fn carbon_m5_and_m6_acp_argv_safety_and_non_owner_readonly_resume() {
    let home = r1_home("perm-r1-acp-m5-m6");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();

    // Carbon #5: non-Antigravity ACP (`hermes`) with FullAccess NEVER receives `--dangerously-skip-permissions`.
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::FullAccess, Some("hermes"))
        .unwrap();
    let hermes_launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: "hermes-full".into(),
            args: vec!["hermes".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert!(
        hermes_launch.permission.is_empty(),
        "non-Antigravity ACP must not receive --dangerously-skip-permissions: {:?}",
        hermes_launch.permission
    );
    assert_eq!(
        hermes_launch.ran_mode.as_deref(),
        Some("auto"),
        "non-skip ACP agent steps FullAccess down to Auto so ran_mode stays honest"
    );

    // Carbon #6: non-owner ACP resume clears carried `ran_mode = "auto"`.
    let mut resumed = core.launch(StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: project.clone(),
        worktree: false,
        label: "non-owner-resume".into(),
        args: vec!["antigravity".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    });
    resumed.ran_mode = Some("auto".into());
    let prepared = resumed.prepare().unwrap();
    assert_eq!(
        prepared.ran_mode, None,
        "non-owner ACP start/resume must not inherit prior ran_mode = auto"
    );

    // Carbon #6: `acp_answers_permissions` refuses when `meta.read_only` is true even with `ran_mode == Some("auto")`.
    let mut ro_meta = Session {
        id: "ro-acp".into(),
        kind: AgentKind::Acp,
        project: project.clone(),
        repo: None,
        cwd: project.clone(),
        label: "ro".into(),
        auto_label: false,
        closed_by_command: false,
        state: SessionState::Running,
        agent_session_id: None,
        prior_agent_session_ids: vec![],
        agent_version: None,
        untested: false,
        pid: None,
        completion_seq: 0,
        attention: Box::default(),
        pending: vec![],
        send_log: Default::default(),
        send_queue: vec![],
        model: None,
        effort: None,
        pending_switch: None,
        start_commit: None,
        artifacts: None,
        blocked: None,
        holder_status: None,
        config_dir: None,
        account: None,
        conversation: None,
        acp_agent: Some("antigravity".into()),
        problem: None,
        without_hooks: false,
        no_history: false,
        account_tab: false,
        home_lock: false,
        reach: None,
        browser_epoch: None,
        no_mcp: false,
        strict_mcp: false,
        effective_grants: None,
        placed_by: None,
        read_only: true,
        home_mode: None,
        route: None,
        model_strict: false,
        maker_seen: None,
        start_receipt: None,
        remote_worker: false,
        machine_access: None,
        permission_mode: None,
        canonical_mode: None,
        starting: false,
        start_held: false,
        at_box: false,
        draft_home: None,
        take_back: false,
        turnover: None,
        design_first: false,
        ran_mode: Some("auto".into()),
        start_mode: None,
        next_mode: None,
        mode_state: None,
        parent: None,
        teammate: None,
        grants_bot: None,
        resumed_from: vec![],
        owned_from: vec![],
        reports_from: vec![],
        reports_confirmed: false,
        lineage: Default::default(),
        folders: vec![],
        level: None,
        schedule: None,
        token_origin: None,
        closed_at: None,
        ended_at: None,
        started_at: None,
        agent_ended: false,
        limit: None,
        folder_gone: false,
        ended_ask: None,
        modes: None,
        children: None,
        by_machine: None,
        bot_face: None,
        project_lead: None,
        side_chat: false,
        stopped_sends: vec![],
        codex_home: None,
        skill_seat: None,
        role_skills: None,
        send_waits: Default::default(),
        side_parent: None,
        side_split: None,
        machine: None,
    };
    assert!(
        !super::super::refresh::acp_answers_permissions(&core.settings, &core.home, &ro_meta, None),
        "read_only ACP seat must NEVER auto-answer permissions"
    );
    ro_meta.read_only = false;
    assert!(
        super::super::refresh::acp_answers_permissions(&core.settings, &core.home, &ro_meta, None),
        "writable non-Home ACP seat with ran_mode=auto may auto-answer"
    );

    // Fable S4: `acp_effective_ran_mode` reflects explicit `--mode` / skip flags over stored fallback.
    assert_eq!(
        crate::agent_permission::acp_effective_ran_mode(
            &["acp".into(), "--mode".into(), "plan".into()],
            Some("auto")
        ),
        Some("plan".into())
    );
    assert_eq!(
        crate::agent_permission::acp_effective_ran_mode(
            &["acp".into(), "--dangerously-skip-permissions".into()],
            Some("manual")
        ),
        Some("full-access".into())
    );
}

#[test]
fn fable_s1_default_absent_steps_down_to_auto_while_explicit_full_refuses() {
    let home = r1_home("perm-r1-s1");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    set_allow_full(&mut core, false);

    // Absent `agents.permission`: owner Claude start steps down cleanly to Auto (never bypass).
    let claude_default = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "claude-default-locked".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(claude_default.ran_mode.as_deref(), Some("auto"));
    assert!(crate::caps::names_bypass(&claude_default.permission).is_none());

    // Explicitly saved `{"claude": "full-access"}` while unlocked -> refused once locked!
    set_allow_full(&mut core, true);
    core.set_agent_permission(AgentKind::Claude, PermissionChoice::FullAccess, None)
        .unwrap();
    set_allow_full(&mut core, false);
    let claude_explicit = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: project.clone(),
            worktree: false,
            label: "claude-explicit-locked".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare();
    assert!(
        claude_explicit
            .err()
            .is_some_and(|e| e.contains("Allow Full access")),
        "explicit stored FullAccess must be refused when Allow Full access is OFF"
    );
}

#[test]
fn fable_s2_s7_carbon_10_13_fail_closed_reads_and_strict_acp_keys() {
    let home = r1_home("perm-r1-s2-s7");

    // Malformed settings.json fails closed (`false`).
    fs::write(home.join("settings.json"), b"{not valid json").unwrap();
    assert!(!crate::machines::policy::allow_full_access_unlocked(&home));

    // Non-object `features` fails closed (`false`).
    fs::write(home.join("settings.json"), br#"{"features": 123}"#).unwrap();
    assert!(!crate::machines::policy::allow_full_access_unlocked(&home));

    // Non-boolean legacy `fleet.allow_full_access` fails closed (`false`).
    fs::remove_file(home.join("settings.json")).unwrap();
    let mut v2 = crate::machines::policy::MetaFileV2::new();
    v2.fleet
        .extra
        .insert("allow_full_access".into(), serde_json::json!("yes"));
    crate::machines::policy::save_v2(&home, &v2).unwrap();
    assert!(!crate::machines::policy::allow_full_access_unlocked(&home));

    // Legacy `fleet.allow_full_access = false` stays false when `QuitSettings` removes the settings.json key (`null`).
    v2.fleet
        .extra
        .insert("allow_full_access".into(), serde_json::Value::Bool(false));
    crate::machines::policy::save_v2(&home, &v2).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut patch = BTreeMap::new();
    patch.insert(
        crate::caps::ALLOW_FULL_ACCESS_KEY.into(),
        serde_json::Value::Null,
    );
    patch.insert(
        crate::agent_permission::FEATURE_KEY.into(),
        serde_json::json!({"claude": "full-access"}),
    );
    let err = core
        .quit_settings(LifetimePatch {
            features: Some(patch),
            ..Default::default()
        })
        .unwrap_err();
    assert!(err.contains("Allow Full access"), "{err}");

    // Fable S7 + Carbon #10 + #13: bare ACP key ignored by `stored_acp_choice` & rejected by `check_feature_value`;
    // leading `-`/`_` rejected by `permission_key` and `check_feature_value`.
    let bare = serde_json::json!({"antigravity": "full-access", "claude": "full-access"});
    assert_eq!(
        crate::agent_permission::stored_acp_choice(Some(&bare), "antigravity"),
        PermissionChoice::Own
    );
    assert_eq!(
        crate::agent_permission::stored_acp_choice(Some(&bare), "claude"),
        PermissionChoice::Own
    );
    assert!(
        crate::agent_permission::check_feature_value(
            &serde_json::json!({"antigravity": "auto"}),
            true
        )
        .is_err()
    );
    assert!(crate::agent_permission::permission_key(AgentKind::Acp, Some("-bad")).is_err());
    assert!(crate::agent_permission::permission_key(AgentKind::Acp, Some("_bad")).is_err());
    assert!(
        crate::agent_permission::check_feature_value(
            &serde_json::json!({"acp:-bad": "auto"}),
            true
        )
        .is_err()
    );
}
