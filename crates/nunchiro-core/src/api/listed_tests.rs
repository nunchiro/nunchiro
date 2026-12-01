//! A session's state as a list shows it.
use super::*;

fn running() -> Session {
    serde_json::from_value(serde_json::json!({
        "id": "s1", "kind": "claude", "project": "/p", "cwd": "/p", "label": "one", "state": "running",
        "agent_session_id": null, "agent_version": null, "untested": false, "pid": null,
        "attention": {"completion_seq": 0, "working": false, "waiting": false, "stale": false,
        "failed": false, "last_activity": 0, "background": 0}, "pending": []
    }))
    .expect("session meta")
}

/// Ticket 1016: a Claude session whose agent exited with code 3 and left its shell reads failed in the list, as in the tree.
#[test]
fn an_agent_that_failed_reads_failed_in_the_list() {
    let mut s = running();
    assert_eq!(s.listed_state(), SessionState::Running);
    s.agent_ended = true;
    assert_eq!(s.listed_state(), SessionState::Exited);
    s.problem = crate::problems::ended(AgentKind::Claude, b"boom\r\n", Some(3), true);
    assert!(
        s.problem
            .as_ref()
            .is_some_and(|p| p.cause.contains("exit code 3"))
    );
    assert_eq!(s.listed_state(), SessionState::Failed);
    let mut closed = running();
    closed.attention.failed = true;
    assert_eq!(closed.listed_state(), SessionState::Failed);
    closed.state = SessionState::Closed;
    assert_eq!(closed.listed_state(), SessionState::Closed);
}
