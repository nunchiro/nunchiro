//! Sessions-level tests for idle auto-update guards (M1, S1, S3, S4, agents.off) and main tick integration.
use super::*;
use crate::agent_update::Tool;

#[test]
fn sessions_live_entries_and_tidy_block_matching_tools_including_openrouter() {
    let mut f = unobserved("agent-upd-live", b"$ ");
    // Initial running Claude session blocks Tool::Claude and not other tools.
    assert!(settings::has_live_session_for_tool(&f.core, Tool::Claude));
    assert!(!settings::has_live_session_for_tool(
        &f.core,
        Tool::Opencode
    ));

    // Shell session blocks no agent tool.
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Shell;
    assert!(!settings::has_live_session_for_tool(&f.core, Tool::Claude));
    assert!(!settings::has_live_session_for_tool(
        &f.core,
        Tool::Opencode
    ));

    // Running `openrouter` ACP session (resolved via known.toml -> opencode) blocks Tool::Opencode, not Claude/Codex.
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.kind = AgentKind::Acp;
        entry.meta.acp_agent = Some("openrouter".into());
        entry.meta.state = SessionState::Running;
    }
    assert!(settings::has_live_session_for_tool(&f.core, Tool::Opencode));
    assert!(!settings::has_live_session_for_tool(&f.core, Tool::Claude));
    assert!(!settings::has_live_session_for_tool(&f.core, Tool::Codex));
    assert!(!settings::has_live_session_for_tool(&f.core, Tool::Gemini));

    // Custom ACP agent in agents.toml running `/opt/homebrew/bin/opencode` also blocks Tool::Opencode.
    fs::write(
        f.home.join("agents.toml"),
        "[[agent]]\nname = \"custom-oc\"\ncommand = \"/opt/homebrew/bin/opencode\"\nargs = [\"acp\"]\nenv = []\n",
    )
    .unwrap();
    f.core.entries.get_mut(&f.id).unwrap().meta.acp_agent = Some("custom-oc".into());
    assert!(settings::has_live_session_for_tool(&f.core, Tool::Opencode));
    assert!(!settings::has_live_session_for_tool(&f.core, Tool::Gemini));

    // Once exited, it no longer blocks Tool::Opencode.
    f.core.entries.get_mut(&f.id).unwrap().meta.state = SessionState::Exited;
    assert!(!settings::has_live_session_for_tool(
        &f.core,
        Tool::Opencode
    ));

    // Night tidy running blocks Tool::Claude while leaving Tool::Codex unblocked.
    struct ClearTidy;
    impl Drop for ClearTidy {
        fn drop(&mut self) {
            crate::team::tidy_set_running(None);
        }
    }
    crate::team::tidy_set_running(Some(515151));
    let _clear = ClearTidy;
    assert!(settings::has_live_session_for_tool(&f.core, Tool::Claude));
    assert!(!settings::has_live_session_for_tool(&f.core, Tool::Codex));
}

#[test]
fn sessions_tick_and_agents_off_respect_idle_auto_update_guards() {
    let mut f = unobserved("agent-upd-tick", b"$ ");
    // Enable providers.auto_update_idle and mark claude disabled in agents.off.
    let mut features = BTreeMap::new();
    features.insert(
        crate::agent_update::AUTO_UPDATE_IDLE_KEY.into(),
        serde_json::json!(true),
    );
    features.insert(
        crate::agent_update::AGENTS_OFF_KEY.into(),
        serde_json::json!(["claude"]),
    );
    f.core
        .handle(Request::QuitSettings {
            patch: LifetimePatch {
                features: Some(features),
                ..Default::default()
            },
        })
        .unwrap();

    // Put a live `openrouter` session in entries.
    {
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.meta.kind = AgentKind::Acp;
        entry.meta.acp_agent = Some("openrouter".into());
        entry.meta.state = SessionState::Running;
    }

    assert!(settings::is_tool_blocked_for_auto_update(
        &f.core,
        Tool::Claude
    ));
    assert!(settings::is_tool_blocked_for_auto_update(
        &f.core,
        Tool::Opencode
    ));
    assert!(!settings::is_tool_blocked_for_auto_update(
        &f.core,
        Tool::Codex
    ));

    // Running main tick invokes the idle auto-update hook cleanly without disturbing the live openrouter session.
    f.core.tick().unwrap();
    assert!(!crate::agent_update::is_running(Tool::Opencode));
    assert!(!crate::agent_update::is_running(Tool::Claude));
}

#[test]
fn sessions_launch_and_start_refuse_tool_while_updating() {
    struct ClearRun(Tool);
    impl Drop for ClearRun {
        fn drop(&mut self) {
            crate::agent_update::set_test_running(self.0, false);
        }
    }
    let home = scratch("agent-upd-launch-gate");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();

    // While Tool::Claude is updating, preparing a Claude launch is refused; Shell is allowed.
    crate::agent_update::set_test_running(Tool::Claude, true);
    let _clear_claude = ClearRun(Tool::Claude);
    let claude_err = core
        .launch(StartSession {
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
        })
        .prepare()
        .err()
        .expect("Claude launch must fail while Tool::Claude is updating");
    assert_eq!(
        claude_err,
        "this tool is updating; wait until the update finishes"
    );

    let shell_launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: project.clone(),
            worktree: false,
            label: "sh".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .expect("Shell launch must still succeed while Claude updates");
    drop(shell_launch);
    drop(_clear_claude);

    // While Tool::Opencode is updating, preparing a `openrouter` ACP launch is refused.
    crate::agent_update::set_test_running(Tool::Opencode, true);
    let _clear_oc = ClearRun(Tool::Opencode);
    let openrouter_err = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: String::new(),
            args: vec!["openrouter".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .err()
        .expect("openrouter launch must fail while Tool::Opencode is updating");
    assert_eq!(
        openrouter_err,
        "this tool is updating; wait until the update finishes"
    );
    drop(_clear_oc);

    // Even if `prepare` ran before the update began, `start` re-checks under the lock and refuses.
    let prepared_openrouter = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: project.clone(),
            worktree: false,
            label: String::new(),
            args: vec!["openrouter".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .expect("openrouter prepare succeeds when opencode is idle");
    crate::agent_update::set_test_running(Tool::Opencode, true);
    let _clear_oc2 = ClearRun(Tool::Opencode);
    let start_err = core
        .start(&prepared_openrouter)
        .expect_err("openrouter start must fail if Tool::Opencode began updating after prepare");
    assert_eq!(
        start_err,
        "this tool is updating; wait until the update finishes"
    );
    drop(_clear_oc2);
    let _ = fs::remove_dir_all(&home);
}
