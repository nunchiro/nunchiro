//! One reading of a Claude or Codex transcript record, shared by every core reader (the turn tracker in
//! `waiting::transcript`, the chat projection, the context breakdown and the import title), so a record is the same
//! kind to each of them. Each reader keeps its own output; only the question "what is this record" lives here.
use crate::api::AgentKind;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The person's words (also a scheduled prompt, which Claude writes as an `isMeta` user record).
    Prompt,
    /// Text the agent adds itself (a system reminder, a task notification, a /context table, Codex's AGENTS.md).
    Injected,
    /// A compaction's summary (`isCompactSummary`): written for the model, never the person's message.
    CompactSummary,
    /// A slash command, also a skill whose record starts with its `<command-message>` line.
    Command,
    /// A local command's answer (`<local-command-stdout>` or `<local-command-stderr>`), user or system record.
    CommandOutput,
    /// A "!" command the person ran in the agent's box, or its output.
    Shell,
    /// The agent's record of an interrupt.
    Interrupt,
    /// The conversation was compacted.
    Boundary,
    /// The turn ended (Claude's `turn_duration`, Codex's `task_complete`).
    TurnEnd,
    /// A tool's result, sent back to the model as a user record.
    ToolResult,
    /// Any other record (the model's own output, bookkeeping).
    Other,
}

pub fn classify(kind: AgentKind, v: &Value) -> Kind {
    match kind {
        AgentKind::Claude => claude(v),
        AgentKind::Codex => codex(v),
        AgentKind::Shell | AgentKind::Acp => Kind::Other,
    }
}

/// The slash command a command record names (`/clear`), in either Claude form.
pub fn command_name(kind: AgentKind, v: &Value) -> Option<String> {
    if classify(kind, v) != Kind::Command {
        return None;
    }
    let text = claude_text(v);
    let (_, rest) = text.split_once("<command-name>")?;
    rest.split_once("</command-name>")
        .map(|(name, _)| name.trim().to_string())
}

/// What a Claude user record says: its string content, or its text blocks joined. A system record's text is its
/// `content`.
pub fn claude_text(v: &Value) -> String {
    if v["type"] == "system" {
        return v["content"].as_str().unwrap_or_default().to_string();
    }
    let content = &v["message"]["content"];
    content.as_str().map(str::to_string).unwrap_or_else(|| {
        content
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    })
}

/// A command or a command's answer, by its first tag; the same text in a user record (Claude 2.1.329) or a system
/// `local_command` record (today's Claude).
fn command_kind(text: &str) -> Option<Kind> {
    let t = text.trim_start();
    if t.starts_with("<command-name>") || t.starts_with("<command-message>") {
        return Some(Kind::Command);
    }
    (t.starts_with("<local-command-stdout>") || t.starts_with("<local-command-stderr>"))
        .then_some(Kind::CommandOutput)
}

fn claude(v: &Value) -> Kind {
    match v["type"].as_str() {
        Some("system") => match v["subtype"].as_str() {
            Some("compact_boundary") => Kind::Boundary,
            Some("turn_duration") => Kind::TurnEnd,
            Some("local_command") => command_kind(&claude_text(v)).unwrap_or(Kind::Other),
            _ => Kind::Other,
        },
        Some("user") => claude_user(v),
        // A `queued_command` attachment (a task's end, or what the person sent while Claude worked) is read by each
        // reader on its own: it never starts or ends a turn.
        _ => Kind::Other,
    }
}

fn claude_user(v: &Value) -> Kind {
    if v["isCompactSummary"] == true {
        return Kind::CompactSummary;
    }
    // Ticket 1059: the /context table is a hidden note of a local command.
    if crate::session_context::context_usage(v).is_some() {
        return Kind::Injected;
    }
    let text = claude_text(v);
    let t = text.trim_start();
    if let Some(kind) = command_kind(t) {
        return kind;
    }
    if ["<bash-input>", "<bash-stdout>", "<bash-stderr>"]
        .iter()
        .any(|m| t.starts_with(m))
    {
        return Kind::Shell;
    }
    // `<local-command-caveat>` is the note Claude writes before a command's records.
    if [
        "<system-reminder>",
        "<task-notification>",
        "<local-command-",
    ]
    .iter()
    .any(|m| t.starts_with(m))
    {
        return Kind::Injected;
    }
    // Look 11-17 N0: Claude's own record of an interrupt ends the turn; it is not a new prompt.
    if t.starts_with("[Request interrupted by user") {
        return Kind::Interrupt;
    }
    let content = v["message"]["content"].as_array();
    if content.is_some_and(|a| a.iter().any(|c| c["type"] == "tool_result")) {
        return Kind::ToolResult;
    }
    Kind::Prompt
}

fn codex(v: &Value) -> Kind {
    let p = &v["payload"];
    match (v["type"].as_str(), p["type"].as_str()) {
        (Some("event_msg"), Some("task_complete")) => Kind::TurnEnd,
        (Some("event_msg"), Some("turn_aborted")) => Kind::Interrupt,
        (Some("event_msg"), Some("context_compacted")) | (Some("compacted"), _) => Kind::Boundary,
        (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
            Kind::ToolResult
        }
        (Some("response_item"), Some("message")) if p["role"] == "developer" => Kind::Injected,
        (Some("response_item"), Some("message")) if p["role"] == "user" => codex_user(p),
        _ => Kind::Other,
    }
}

/// Ticket 383: a Codex user message whose every text block Codex added itself is injected; a "!" command is a shell.
fn codex_user(p: &Value) -> Kind {
    let texts: Vec<(usize, &str)> = p["content"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(i, b)| Some((i, b["text"].as_str()?)))
                .collect()
        })
        .unwrap_or_default();
    if texts
        .iter()
        .any(|(_, t)| t.trim_start().starts_with("<user_shell_command>"))
    {
        return Kind::Shell;
    }
    if !texts.is_empty()
        && texts
            .iter()
            .all(|(i, t)| crate::chat::codex_injected(p, *i, t))
    {
        return Kind::Injected;
    }
    Kind::Prompt
}

#[cfg(test)]
mod tests;
