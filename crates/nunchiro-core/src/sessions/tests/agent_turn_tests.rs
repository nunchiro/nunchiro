//! VC1 part A: the agent canary's own turn on a new version, through the fake agents: one start in its throwaway
//! folder at the lightest level, closed after its limit, the folder gone and one line in the Home room.
use super::*;

#[test]
fn agent_canary_turn_requires_opt_in_and_runs_once() {
    fake_agents();
    let home = scratch("agent-turn");
    crate::agent_canary::opt_in(Some(&home));
    crate::agent_canary::version_seen(&home, AgentKind::Claude, "2.1.310 (Claude Code)");
    // The test harness enables delivery checks. Only the owner's setting may enable a turn.
    let reg = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    crate::agent_canary::turn_watch(&reg);
    // The watcher records a claim synchronously, before spawning the agent.
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("agent-canary.json")).unwrap()).unwrap();
    assert!(
        saved["claude"]["turned"] == serde_json::json!([]),
        "without an explicit opt-in the watcher must skip the turn"
    );
    drop(reg);
    fs::write(
        home.join("settings.json"),
        r#"{"features":{"agents.version_check_turn":true}}"#,
    )
    .unwrap();
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let limit = std::time::Duration::from_secs(1);
    assert!(
        crate::agent_canary::turn_now(&reg, &home, limit),
        "the turn ran"
    );
    {
        let core = reg.lock().unwrap();
        let turns: Vec<_> = core
            .entries
            .values()
            .filter(|e| e.meta.label == "Claude Code 2.1.310 check")
            .collect();
        assert_eq!(turns.len(), 1, "one start");
        let meta = &turns[0].meta;
        assert_eq!(meta.kind, AgentKind::Claude);
        assert_eq!(meta.model.as_deref(), Some("haiku"));
        // No MCP server or connector of the owner's, an explicit Ask mode, and never Skip permissions.
        let args = turns[0].args.clone().unwrap_or_default();
        let has = |w: &[&str]| args.windows(w.len()).any(|a| a == w);
        assert!(
            has(&["--strict-mcp-config"]) && !has(&["--mcp-config"]),
            "{args:?}"
        );
        assert!(has(&["--permission-mode", "manual"]), "{args:?}");
        assert!(
            !args
                .iter()
                .chain(&turns[0].permission)
                .any(|a| a == crate::agent_permission::START_IN_SKIP),
            "{args:?} {:?}",
            turns[0].permission
        );
        assert!(meta.project.starts_with(home.join("canary")));
        assert_ne!(meta.state, SessionState::Running, "closed after its limit");
        assert!(!meta.project.exists(), "the folder is gone");
    }
    let lines = crate::agent_canary::turn_room(&home);
    assert_eq!(
        lines,
        [
            "Checked Claude Code 2.1.310: no answer in 0 minutes; seats on it wait for a session's first message"
        ]
    );
    // The same version again, also after a restart of the core's memory: no second turn.
    assert!(!crate::agent_canary::turn_now(&reg, &home, limit));
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("agent-canary.json")).unwrap()).unwrap();
    assert_eq!(
        saved["claude"]["turned"],
        serde_json::json!(["2.1.310 (Claude Code)"])
    );
    crate::agent_canary::opt_in(None);
    let _ = reg.lock().unwrap().handle(Request::Stop);
    drop(reg);
    let _ = fs::remove_dir_all(home);
}
