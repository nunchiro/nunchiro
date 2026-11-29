//! VC1 part A: the agent canary's own turn on a new version, through the fake agents: one start in its throwaway
//! folder at the lightest level, closed after its limit, the folder gone and one line in the Home room.
use super::*;

#[test]
fn a_new_version_gets_one_turn_on_a_fake_agent_then_none() {
    fake_agents();
    let home = scratch("agent-turn");
    crate::agent_canary::opt_in(Some(&home));
    crate::agent_canary::version_seen(&home, AgentKind::Claude, "2.1.310 (Claude Code)");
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
    let saved = fs::read_to_string(home.join("agent-canary.json")).unwrap();
    assert!(saved.contains("\"turn_run\": true"), "{saved}");
    crate::agent_canary::opt_in(None);
    let _ = reg.lock().unwrap().handle(Request::Stop);
    drop(reg);
    let _ = fs::remove_dir_all(home);
}
