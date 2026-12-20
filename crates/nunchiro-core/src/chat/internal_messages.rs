use super::{AgentKind, Record, Value, json, project_record, record};

fn hidden_record(value: Value, kind: Record) {
    assert!(project_record(AgentKind::Claude, &value).is_empty());
    assert_eq!(record::classify(AgentKind::Claude, &value), kind);
}

#[test]
fn skill_instructions_stay_hidden() {
    let text = "Base directory for this skill: example";
    hidden_record(
        json!({"type":"user","isMeta":true,"message":{"content":[{"type":"text","text":text}]}}),
        Record::SkillPrompt,
    );
    hidden_record(
        json!({"type":"user","isMeta":true,"sourceToolUseID":"call","message":{"content":"instructions"}}),
        Record::Injected,
    );
    assert_eq!(
        project_record(
            AgentKind::Claude,
            &json!({"type":"user","message":{"content":text}})
        )[0]["role"],
        "user"
    );
}

#[test]
fn agent_handbacks_stay_hidden() {
    for prefix in ["Another Claude session sent a message: ", ""] {
        let text = format!(
            "{prefix}<agent-message from=\"worker\">[Subagent hand-back] done</agent-message>"
        );
        hidden_record(
            json!({"type":"user","message":{"content":text}}),
            Record::Injected,
        );
    }
}
