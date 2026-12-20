//! One record, one kind, in every core reader: the turn tracker, the chat, the context breakdown and the import title.
use super::*;
use crate::accounts::Agent;
use serde_json::json;

fn user(content: Value) -> Value {
    json!({"type":"user","uuid":"u1","timestamp":"2026-12-01T00:00:00.000Z","message":{"role":"user","content":content}})
}
fn system(subtype: &str, content: &str) -> Value {
    json!({"type":"system","subtype":subtype,"uuid":"s1","timestamp":"2026-12-01T00:00:00.000Z","content":content})
}
fn codex(kind: &str, payload: Value) -> Value {
    json!({"type":kind,"timestamp":"2026-12-01T00:00:00.000Z","payload":payload})
}
fn codex_user(text: &str) -> Value {
    codex(
        "response_item",
        json!({"type":"message","role":"user","content":[{"type":"input_text","text":text}]}),
    )
}

fn table() -> Vec<(AgentKind, Value, Kind)> {
    use AgentKind::{Claude, Codex};
    let mut summary = user(json!("This session is being continued. Summary: x"));
    summary["isCompactSummary"] = true.into();
    let mut skill = user(
        json!([{"type":"text","text":"Base directory for this skill: example"}, {"type":"text","text":"Instructions"}]),
    );
    skill["isMeta"] = true.into();
    let mut tool = skill.clone();
    tool["sourceToolUseID"] = "call".into();
    vec![
        (Claude, user(json!("hello")), Kind::Prompt),
        (
            Claude,
            user(json!([{"type":"text","text":"hello"}])),
            Kind::Prompt,
        ),
        (
            Claude,
            user(json!([
                {"type":"text","text":"<system-reminder>x</system-reminder>"},
                {"type":"text","text":"my prompt"}
            ])),
            Kind::Prompt,
        ),
        (
            Claude,
            user(json!([
                {"type":"text","text":"<system-reminder>x</system-reminder>"},
                {"type":"text","text":"<local-command-caveat>y</local-command-caveat>"}
            ])),
            Kind::Injected,
        ),
        (
            Claude,
            user(json!("<system-reminder>x</system-reminder>")),
            Kind::Injected,
        ),
        (
            Claude,
            user(json!("<task-notification>x</task-notification>")),
            Kind::Injected,
        ),
        (
            Claude,
            user(json!("<local-command-caveat>x</local-command-caveat>")),
            Kind::Injected,
        ),
        (
            Claude,
            crate::session_context::context_record(),
            Kind::Injected,
        ),
        (Claude, tool, Kind::Injected),
        (Claude, skill, Kind::SkillPrompt),
        (
            Claude,
            user(json!("Another Claude session sent a message: done")),
            Kind::Injected,
        ),
        (
            Claude,
            user(json!(
                r#"<agent-message from="worker">done</agent-message>"#
            )),
            Kind::Injected,
        ),
        (Claude, summary, Kind::CompactSummary),
        (
            Claude,
            system("local_command", "<command-name>/clear</command-name>"),
            Kind::Command,
        ),
        (
            Claude,
            system("local_command", "<command-name>/compact</command-name>"),
            Kind::Command,
        ),
        (
            Claude,
            system("local_command", "<command-name>/goal</command-name>"),
            Kind::Command,
        ),
        (
            Claude,
            user(json!("<command-name>/new</command-name>")),
            Kind::Command,
        ),
        (
            Claude,
            user(json!(
                "<command-message>x is running…</command-message>\n<command-name>/x</command-name>"
            )),
            Kind::Command,
        ),
        (
            Claude,
            system(
                "local_command",
                "<local-command-stdout>x</local-command-stdout>",
            ),
            Kind::CommandOutput,
        ),
        (
            Claude,
            system(
                "local_command",
                "<local-command-stderr>x</local-command-stderr>",
            ),
            Kind::CommandOutput,
        ),
        (
            Claude,
            user(json!("<local-command-stdout>x</local-command-stdout>")),
            Kind::CommandOutput,
        ),
        (
            Claude,
            user(json!("<bash-input>ls</bash-input>")),
            Kind::Shell,
        ),
        (
            Claude,
            user(json!(
                "<bash-stdout>x</bash-stdout><bash-stderr></bash-stderr>"
            )),
            Kind::Shell,
        ),
        (
            Claude,
            user(json!("<bash-stderr>err</bash-stderr>")),
            Kind::Shell,
        ),
        (
            Claude,
            user(json!("[Request interrupted by user]")),
            Kind::Interrupt,
        ),
        (
            Claude,
            system("compact_boundary", "Conversation compacted"),
            Kind::Boundary,
        ),
        (Claude, system("turn_duration", ""), Kind::TurnEnd),
        (
            Claude,
            user(json!([{"type":"tool_result","tool_use_id":"t1","content":"x"}])),
            Kind::ToolResult,
        ),
        (
            Claude,
            user(json!([
                {"type":"text","text":"<system-reminder>x</system-reminder>"},
                {"type":"tool_result","tool_use_id":"t1","content":"x"}
            ])),
            Kind::ToolResult,
        ),
        (Codex, codex_user("hello"), Kind::Prompt),
        (
            Codex,
            codex_user("<environment_context>\n<cwd>/w</cwd>\n</environment_context>"),
            Kind::Injected,
        ),
        (
            Codex,
            codex_user(
                "<user_shell_command>\n<command>ls</command>\n<result>x</result>\n</user_shell_command>",
            ),
            Kind::Shell,
        ),
        (
            Codex,
            codex("event_msg", json!({"type":"task_complete","turn_id":"t"})),
            Kind::TurnEnd,
        ),
        (
            Codex,
            codex("event_msg", json!({"type":"turn_aborted","turn_id":"t"})),
            Kind::Interrupt,
        ),
        (
            Codex,
            codex("compacted", json!({"message":""})),
            Kind::Boundary,
        ),
    ]
}

/// The turn tracker's events for a kind: a prompt starts a turn, a command starts a command state, its answer or a
/// compaction ends one, and nothing else starts anything.
fn tracker(agent: AgentKind, kind: Kind) -> Vec<&'static str> {
    match (agent, kind) {
        (AgentKind::Codex, Kind::Prompt) => vec!["Answered"],
        (_, Kind::Prompt | Kind::SkillPrompt) => vec!["UserPromptSubmit"],
        (_, Kind::Command) => vec!["CommandSubmit"],
        (_, Kind::CommandOutput | Kind::Boundary) => vec!["CommandDone"],
        (_, Kind::Interrupt) => vec!["Interrupted"],
        (_, Kind::TurnEnd) => vec!["Stop"],
        (_, Kind::ToolResult) => vec!["ToolResult"],
        _ => vec![],
    }
}

/// Whether the chat reads the record as its kind: only a prompt is the person's message; a command shows only as the
/// command record the window draws as a command row.
fn chat_agrees(kind: Kind, events: &[Value]) -> bool {
    let users: Vec<&str> = events
        .iter()
        .filter(|e| e["kind"] == "message" && e["role"] == "user")
        .filter_map(|e| e["text"].as_str())
        .collect();
    let has = |k: &str, state: Option<&str>| {
        events
            .iter()
            .any(|e| e["kind"] == k && state.is_none_or(|s| e["state"] == s))
    };
    match kind {
        Kind::Prompt => !users.is_empty(),
        Kind::Command => users
            .iter()
            .all(|t| t.trim_start().starts_with("<command-")),
        Kind::Shell => users.is_empty() && has("shell", None),
        Kind::Interrupt => users.is_empty() && has("turn", Some("interrupted")),
        Kind::TurnEnd => users.is_empty() && has("turn", Some("completed")),
        Kind::ToolResult => users.is_empty() && has("tool_result", None),
        _ => users.is_empty(),
    }
}

/// The import title: only a prompt names the conversation; the next record does otherwise.
fn import_title(agent: AgentKind, record: &Value, n: usize) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../.scratch/record-kinds-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.jsonl");
    let next = match agent {
        AgentKind::Codex => codex_user("next"),
        _ => user(json!("next")),
    };
    std::fs::write(&path, format!("{record}\n{next}\n")).unwrap();
    let agent = match agent {
        AgentKind::Codex => Agent::Codex,
        _ => Agent::Claude,
    };
    let title = crate::import::head(agent, &path).unwrap().1;
    std::fs::remove_dir_all(&dir).unwrap();
    title
}

#[test]
fn every_reader_gives_a_record_the_same_kind() {
    for (n, (agent, record, kind)) in table().into_iter().enumerate() {
        assert_eq!(classify(agent, &record), kind, "{record}");
        let events: Vec<String> = crate::waiting::transcript::events(agent, &record)
            .into_iter()
            .map(|(e, _)| e)
            .collect();
        assert_eq!(events, tracker(agent, kind), "turn tracker: {record}");
        let chat = crate::chat::project(agent, &record);
        assert!(chat_agrees(kind, &chat), "chat: {record} -> {chat:?}");
        let title = import_title(agent, &record, n);
        assert_eq!(
            title != "next",
            kind == Kind::Prompt,
            "import title {title:?}: {record}"
        );
        let resets = agent == AgentKind::Claude
            && (kind == Kind::Boundary
                || command_name(agent, &record)
                    .is_some_and(|c| ["/clear", "/new", "/compact"].contains(&c.as_str())));
        assert_eq!(
            crate::session_context::resets_breakdown(&record),
            resets,
            "context breakdown: {record}"
        );
    }
}
