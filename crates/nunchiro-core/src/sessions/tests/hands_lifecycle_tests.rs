//! Lifecycle tests for local Hands seats: claude_modes restart, failover, handoff,
//! problem-fix restart, non-owner resume refusal, and least-privilege bot children.
use super::*;

#[test]
fn hands_local_restart_failover_handoff_non_owner_resume_and_bot_children() {
    let dir = std::env::temp_dir().join(format!(
        "ns-hands-lifecycle-{}-{}",
        std::process::id(),
        store::new_id().unwrap()
    ));
    let proj = dir.join("work");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();

    let hands_reach = crate::caps::Reach {
        private: false,
        web: crate::caps::WebReach::None,
        hands: true,
    };
    let mut owner_hands: Session = serde_json::from_value(serde_json::json!({
        "id": "owner-hands-1",
        "kind": "claude",
        "project": proj,
        "cwd": proj,
        "label": "owner-hands",
        "state": "exited",
        "agent_session_id": "conv-hands-1",
        "agent_version": null,
        "untested": false,
        "pid": null,
        "ran_mode": "manual",
        "reach": hands_reach,
        "problem": { "case": "unexpected", "cause": "stopped" },
    }))
    .unwrap();
    owner_hands.no_mcp = true;

    let other_seat: Session = serde_json::from_value(serde_json::json!({
        "id": "other-seat-1",
        "kind": "claude",
        "project": proj,
        "cwd": proj,
        "label": "other",
        "state": "exited",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "reach": { "private": false, "web": "None", "hands": false },
    }))
    .unwrap();

    let mut bot_seat_with_hands: Session = serde_json::from_value(serde_json::json!({
        "id": "bot-hands-1",
        "kind": "claude",
        "project": proj,
        "cwd": proj,
        "label": "desk-bot",
        "state": "exited",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "teammate": "desk-bot",
        "reach": hands_reach,
    }))
    .unwrap();
    bot_seat_with_hands.no_mcp = true;

    let mut bot_seat_pre_hands: Session = serde_json::from_value(serde_json::json!({
        "id": "bot-old-1",
        "kind": "claude",
        "project": proj,
        "cwd": proj,
        "label": "desk-bot-old",
        "state": "exited",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "teammate": "desk-bot",
        "reach": { "private": false, "web": "None", "hands": false },
    }))
    .unwrap();
    bot_seat_pre_hands.no_mcp = true;

    crate::team::reach::save(&dir, "desk-bot", hands_reach).unwrap();
    store::save(
        &dir,
        vec![
            owner_hands.clone(),
            other_seat,
            bot_seat_with_hands,
            bot_seat_pre_hands,
        ],
        BTreeMap::new(),
    )
    .unwrap();

    let mut core = Sessions::open(&dir).unwrap();
    core.handle(Request::QuitSettings {
        patch: crate::api::LifetimePatch {
            features: Some([("life.reach".into(), serde_json::json!("on"))].into()),
            ..Default::default()
        },
    })
    .unwrap();

    // 1. Local owner-started Hands seat restart (`claude_modes` carries `hands_carried = true`
    //    with `owner = false, owner_terminal = false`) succeeds and preserves `reach.hands == true`.
    let mut restart_launch = core.launch(StartSession {
        kind: AgentKind::Claude,
        project: proj.clone(),
        worktree: false,
        label: "owner-hands".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("conv-hands-1".into()),
        account: None,
        permission_mode: None,
    });
    restart_launch.hands_requested = false;
    restart_launch.hands_carried = true;
    restart_launch.project = proj.clone();
    restart_launch.cwd = proj.clone();
    let restart_reach = core
        .derive_start_reach(&restart_launch, Some("owner-hands-1"))
        .expect("local carried Hands restart must succeed")
        .expect("must derive Reach");
    assert!(
        restart_reach.hands,
        "claude_modes restart must preserve reach.hands"
    );

    // 2. Failover (`failover::build_failover_launch`) succeeds and preserves `reach.hands == true`.
    let (mut failover_launch, _) = super::super::failover::build_failover_launch(
        &core,
        &super::super::failover::Authority::Owner,
        &owner_hands,
        Some(&[]),
        crate::accounts::Agent::Claude,
        "",
        None,
        false,
        false,
    )
    .expect("build_failover_launch must succeed");
    failover_launch.project = proj.clone();
    failover_launch.cwd = proj.clone();
    assert!(failover_launch.hands_carried);
    assert!(!failover_launch.hands_requested);
    let failover_reach = core
        .derive_start_reach(&failover_launch, Some("owner-hands-1"))
        .expect("failover of local Hands seat must succeed")
        .expect("must derive Reach");
    assert!(failover_reach.hands, "failover must preserve reach.hands");

    // 3. Handoff (`handoff_target`, Claude -> Codex) succeeds and preserves `reach.hands == true`.
    let (_, handoff_res) = core
        .handoff_target("owner-hands-1", AgentKind::Codex, None, (None, None))
        .expect("handoff_target must succeed");
    let mut handoff_launch = match handoff_res {
        Err(launch) => *launch,
        Ok(id) => panic!("expected new handoff launch, got reused {id}"),
    };
    handoff_launch.project = proj.clone();
    handoff_launch.cwd = proj.clone();
    assert!(handoff_launch.hands_carried);
    let handoff_reach = core
        .derive_start_reach(&handoff_launch, Some("owner-hands-1"))
        .expect("handoff of local Hands seat must succeed")
        .expect("must derive Reach");
    assert!(handoff_reach.hands, "handoff must preserve reach.hands");

    // 4. Problem-fix restart (`handoff_acp::restart_launch`) succeeds and preserves `reach.hands == true`.
    let mut fix_launch = core
        .restart_launch("owner-hands-1", crate::problems::Fix::Restart)
        .expect("restart_launch must succeed");
    fix_launch.project = proj.clone();
    fix_launch.cwd = proj.clone();
    assert!(fix_launch.hands_carried);
    let fix_reach = core
        .derive_start_reach(&fix_launch, Some("owner-hands-1"))
        .expect("problem-fix restart of local Hands seat must succeed")
        .expect("must derive Reach");
    assert!(
        fix_reach.hands,
        "problem-fix restart must preserve reach.hands"
    );

    // 5. Non-owner resume of another seat's Hands session is STILL refused.
    let resume_other = StartSession {
        kind: AgentKind::Claude,
        project: proj.clone(),
        worktree: false,
        label: "hijack".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("conv-hands-1".into()),
        account: None,
        permission_mode: None,
    };
    let other_caller = crate::grants::Caller {
        id: "other-seat-1".into(),
        project: proj.clone(),
    };
    assert!(
        core.launch_as(Some(&other_caller), resume_other.clone(), false)
            .is_err(),
        "non-owner launch_as resume of Hands session must be refused"
    );
    let mut direct_non_owner = core.launch(resume_other);
    direct_non_owner.project = proj.clone();
    direct_non_owner.cwd = proj.clone();
    assert!(
        core.derive_start_reach(&direct_non_owner, None).is_err(),
        "non-owner direct resume of Hands session must be refused"
    );

    // 6. Bot's own seat derives `hands == true`; bot's children derive `hands == false`
    //    (least-privilege) even when the parent started before the bot was granted `hands`!
    let child_start = StartSession {
        kind: AgentKind::Claude,
        project: proj.clone(),
        worktree: false,
        label: "child-worker".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    };
    let mut own_bot_launch = core.launch(child_start.clone()).for_teammate("desk-bot");
    own_bot_launch.project = proj.clone();
    own_bot_launch.cwd = proj.clone();
    let own_bot_reach = core
        .derive_start_reach(&own_bot_launch, None)
        .expect("bot own seat must derive Reach")
        .expect("must return Reach");
    assert!(
        own_bot_reach.hands,
        "bot's own seat must receive reach.hands"
    );

    let mut bot_child_launch = core.launch(child_start.clone());
    bot_child_launch.project = proj.clone();
    bot_child_launch.cwd = proj.clone();
    let bot_child_reach = core
        .derive_start_reach(&bot_child_launch, Some("bot-hands-1"))
        .expect("bot child must succeed")
        .expect("must return Reach");
    assert!(
        !bot_child_reach.hands,
        "bot child must NOT inherit hands unasked (least-privilege)"
    );

    let pre_hands_child_reach = core
        .derive_start_reach(&bot_child_launch, Some("bot-old-1"))
        .expect("child of pre-hands bot seat must NOT fail with Escalation")
        .expect("must return Reach");
    assert!(
        !pre_hands_child_reach.hands,
        "child of pre-hands bot seat must derive hands == false"
    );

    // 7. Shell with `life.reach` off and HANDS_ARG returns `Ok(None)` (never gets hands).
    core.handle(Request::QuitSettings {
        patch: crate::api::LifetimePatch {
            features: Some([("life.reach".into(), serde_json::json!("off"))].into()),
            ..Default::default()
        },
    })
    .unwrap();
    let mut shell_launch = core
        .launch(StartSession {
            kind: AgentKind::Shell,
            project: proj.clone(),
            worktree: false,
            label: "sh".into(),
            args: vec![crate::api::HANDS_ARG.into()],
            model: None,
            effort: None,
            resume: None,
            account: None,
            permission_mode: None,
        })
        .owner_terminal();
    shell_launch.take_no_mcp_arg();
    shell_launch.project = proj.clone();
    shell_launch.cwd = proj.clone();
    assert_eq!(
        core.derive_start_reach(&shell_launch, None).unwrap(),
        None,
        "Shell with reach off must return None even when HANDS_ARG was given"
    );

    drop(core);
    let _ = fs::remove_dir_all(&dir);
}
