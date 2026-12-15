//! Next-step hints for a session that started a worker (`agent start`, `task staff`).
use nunchiro_core::api::Session;

const NAME_MAX: usize = 200;

/// Caller-supplied text made safe for one line: first line, control and hidden chars dropped, trimmed, <= 200 chars.
fn one_line(text: &str) -> String {
    let line = text.split(['\n', '\r']).next().unwrap_or_default();
    let clean: String = line
        .chars()
        .filter(|c| !c.is_control() && !nunchiro_core::board::rights::hidden(*c))
        .collect();
    clean.trim().chars().take(NAME_MAX).collect()
}

/// What a session that started a worker does now. `None` outside a session. Never promises a wake that the core
/// does not send: a Lead that trusts a false promise waits for ever.
pub(crate) fn next_hint(in_session: bool, child: &Session, prompted: bool) -> Option<String> {
    if !in_session {
        return None;
    }
    let clean_name = one_line(&child.label);
    let name = if clean_name.is_empty() {
        child.id.as_str()
    } else {
        clean_name.as_str()
    };
    let id = child.id.as_str();
    if child.machine.is_some() || child.remote_worker {
        let clean_machine = child.machine.as_deref().map(one_line).unwrap_or_default();
        let machine = if clean_machine.is_empty() {
            "another machine"
        } else {
            clean_machine.as_str()
        };
        return Some(format!(
            "Worker {name} runs on {machine}. This session is not woken when it ends. Tell the user what you started and end your turn. Check it later with: nunchiro agent get {id} --json"
        ));
    }
    child.parent.as_ref()?;
    if prompted {
        Some(format!(
            "Worker {name} is running. Start any other workers now, tell the user in one line what you started, then end your turn. Nunchiro sends one line to this session when {name} ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it. When that line comes, read the result with: nunchiro agent read {id}"
        ))
    } else {
        Some(format!(
            "Worker {name} is ready and has no task yet. Send it with: nunchiro agent prompt {id} \"<task>\". Then end your turn. Nunchiro sends one line to this session when {name} ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it."
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(id: &str, label: &str) -> Session {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "kind": "claude",
            "project": "/p",
            "cwd": "/p",
            "label": label,
            "state": "running",
            "agent_session_id": null,
            "agent_version": null,
            "untested": false,
            "pid": null,
            "attention": {
                "completion_seq": 0,
                "working": false,
                "waiting": false,
                "stale": false,
                "failed": false,
                "last_activity": 0,
                "background": 0
            },
            "pending": []
        }))
        .expect("fixture session")
    }

    #[test]
    fn next_hint_truth_table_and_sanitization() {
        let mut child = fixture("child-1", "w1\nfake\x1b[31m");
        child.parent = Some("lead-1".into());

        // Outside a session -> None even when parent is set.
        assert_eq!(next_hint(false, &child, false), None);
        assert_eq!(next_hint(false, &child, true), None);

        // Local child, no first prompt -> READY with sanitized name.
        let ready = next_hint(true, &child, false).unwrap();
        assert_eq!(
            ready,
            "Worker w1 is ready and has no task yet. Send it with: nunchiro agent prompt child-1 \"<task>\". Then end your turn. Nunchiro sends one line to this session when w1 ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it."
        );

        // Local child, first prompt sent -> PROMPTED.
        let prompted = next_hint(true, &child, true).unwrap();
        assert_eq!(
            prompted,
            "Worker w1 is running. Start any other workers now, tell the user in one line what you started, then end your turn. Nunchiro sends one line to this session when w1 ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it. When that line comes, read the result with: nunchiro agent read child-1"
        );

        // Local child without parent -> None (never promises a wake that will not come).
        let mut orphan = fixture("child-2", "orphan");
        orphan.parent = None;
        assert_eq!(next_hint(true, &orphan, false), None);
        assert_eq!(next_hint(true, &orphan, true), None);

        // Remote child with named machine -> REMOTE (evaluated before parent check).
        let mut remote_named = fixture("child-3", "rem1");
        remote_named.machine = Some("studio".into());
        assert_eq!(
            next_hint(true, &remote_named, true).unwrap(),
            "Worker rem1 runs on studio. This session is not woken when it ends. Tell the user what you started and end your turn. Check it later with: nunchiro agent get child-3 --json"
        );

        // Remote worker flag without machine -> "another machine".
        let mut remote_flag = fixture("child-4", "rem2");
        remote_flag.remote_worker = true;
        assert_eq!(
            next_hint(true, &remote_flag, false).unwrap(),
            "Worker rem2 runs on another machine. This session is not woken when it ends. Tell the user what you started and end your turn. Check it later with: nunchiro agent get child-4 --json"
        );
    }

    #[test]
    fn workers_guide_has_no_agent_wait_in_code() {
        let doc = include_str!("../guides/nunchiro/workers.md");
        let mut in_fence = false;
        let mut saw_outside_mention = false;
        for (idx, line) in doc.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                assert!(
                    !line.contains("agent wait"),
                    "workers.md line {} puts `agent wait` inside a code block: {line}",
                    idx + 1
                );
            } else if line.contains("agent wait") {
                saw_outside_mention = true;
            }
        }
        assert!(
            saw_outside_mention,
            "workers.md should mention `agent wait` outside code blocks for scripts/short checks"
        );
    }
}
