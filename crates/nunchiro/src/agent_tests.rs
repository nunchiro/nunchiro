use super::*;

#[test]
fn parse_start_m2_accepts_auto_and_needs() {
    let parsed = parse_start_m2(&[
        "--kind",
        "shell",
        "--project",
        "/tmp",
        "--machine",
        "auto",
        "--needs",
        "os:macos,label:gpu",
        "--",
        "/bin/cat",
    ])
    .unwrap();
    assert_eq!(parsed.machine.as_deref(), Some("auto"));
    assert_eq!(parsed.needs, vec!["os:macos", "label:gpu"]);
}

fn sample_session(label: &str) -> Session {
    serde_json::from_value(serde_json::json!({
        "id": "s1",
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
    .expect("session meta")
}

#[test]
fn start_prompt_refusal_preserves_codes_and_formats_empty_label() {
    let s = sample_session("one");

    let bare = format_start_prompt_refusal(&s, "agent_blocked");
    assert_eq!(
        bare,
        "agent_blocked: started session s1 (one), but its prompt was refused: agent_blocked"
    );
    assert_eq!(
        CoreRefusalCode::parse(&bare),
        Some(CoreRefusalCode::AgentBlocked)
    );
    assert_eq!(
        WireRefusalCode::parse(&bare).map(|c| c.as_str().to_string()),
        Some("agent_blocked".into())
    );

    let prefixed = format_start_prompt_refusal(
        &s,
        "agent_blocked: a question is on the screen; answer it first",
    );
    assert_eq!(
        prefixed,
        "agent_blocked: started session s1 (one), but its prompt was refused: a question is on the screen; answer it first"
    );
    assert_eq!(
        CoreRefusalCode::parse(&prefixed),
        Some(CoreRefusalCode::AgentBlocked)
    );

    let legacy = format_start_prompt_refusal(&s, "screen not current, try again");
    assert_eq!(
        legacy,
        "screen_not_current: started session s1 (one), but its prompt was refused: screen not current, try again"
    );
    assert_eq!(
        CoreRefusalCode::parse(&legacy),
        Some(CoreRefusalCode::ScreenNotCurrent)
    );

    let remote = format_start_prompt_refusal(&s, "offline: peer unreachable");
    assert_eq!(
        remote,
        "offline: started session s1 (one), but its prompt was refused: peer unreachable"
    );
    assert_eq!(
        WireRefusalCode::parse(&remote).map(|c| c.as_str().to_string()),
        Some("offline".into())
    );

    let uncoded = format_start_prompt_refusal(&s, "invalid send text");
    assert_eq!(
        uncoded,
        "started session s1 (one), but its prompt was refused: invalid send text"
    );
    assert_eq!(WireRefusalCode::parse(&uncoded), None);

    let blank = sample_session("   ");
    assert_eq!(
        format_start_prompt_refusal(&blank, "invalid send text"),
        "started session s1, but its prompt was refused: invalid send text"
    );
    assert_eq!(
        format_start_prompt_refusal(&blank, "agent_blocked: dialog open"),
        "agent_blocked: started session s1, but its prompt was refused: dialog open"
    );
}
