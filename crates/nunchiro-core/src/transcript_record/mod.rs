//! One reading of a Claude or Codex transcript record, shared by every core reader (the turn tracker in
//! `waiting::transcript`, the chat projection, the context breakdown and the import title), so a record is the same
//! kind to each of them. Each reader keeps its own output; only the question "what is this record" lives here.
use crate::api::AgentKind;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The person's words (also a scheduled prompt, which Claude writes as an `isMeta` user record).
    Prompt,
    /// A slash-invoked skill starts a turn, but its instructions are not the person's words.
    SkillPrompt,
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

/// Blocks Codex wraps whole in one tag (the lists T3 Code's and Orca's rollout readers drop; own code).
const CODEX_BLOCKS: [&str; 8] = [
    "environment_context",
    "user_instructions",
    "INSTRUCTIONS",
    "recommended_plugins",
    "in-app-browser-context",
    "codex_internal_context",
    "goal_context",
    "current_datetime",
];
/// Labels of blocks Codex adds itself; any other label is judged by the block's shape.
const CODEX_INJECTED_LABELS: [&str; 2] = ["agents_md.", "environments."];

pub fn classify(kind: AgentKind, v: &Value) -> Kind {
    match kind {
        AgentKind::Claude => claude(v),
        AgentKind::Codex => codex(v),
        AgentKind::Shell | AgentKind::Acp => Kind::Other,
    }
}

/// Claude's own record of a `/context` answer (`isMeta` user text); the chat and turn tracker skip it too.
pub(crate) fn context_usage(v: &Value) -> Option<&str> {
    (v["type"] == "user" && v["isMeta"] == true)
        .then(|| v["message"]["content"].as_str())??
        .strip_prefix("## Context Usage")
}

/// Block `index` of a Codex `user` record is text Codex added (`AGENTS.md`, environment context), not the person's
/// words. 0.162 labels each block; a record without labels is judged by the whole block's shape, so text that only
/// mentions a marker stays visible.
pub(crate) fn codex_injected(payload: &Value, index: usize, text: &str) -> bool {
    match payload["internal_chat_message_metadata_passthrough"]["content_item_kinds"][index]
        .as_str()
    {
        Some(kind) if kind.starts_with("user.") => false,
        Some(kind) if CODEX_INJECTED_LABELS.iter().any(|l| kind.starts_with(l)) => true,
        _ => {
            let t = text.trim();
            (t.starts_with("# AGENTS.md instructions for ")
                && t.contains("\n\n<INSTRUCTIONS>")
                && t.ends_with("</INSTRUCTIONS>"))
                || CODEX_BLOCKS.iter().any(|name| {
                    t.strip_prefix('<')
                        .and_then(|rest| rest.strip_prefix(name))
                        .is_some_and(|rest| rest.starts_with(['>', ' ']))
                        && t.ends_with(&format!("</{name}>"))
                })
        }
    }
}

/// `text` past the context blocks Codex puts before the person's words in the same block.
pub(crate) fn after_codex_context(text: &str) -> &str {
    let mut t = text.trim_start();
    loop {
        let close = if t.starts_with("# AGENTS.md instructions for ") {
            Some("</INSTRUCTIONS>".to_string())
        } else {
            CODEX_BLOCKS.iter().find_map(|name| {
                let rest = t.strip_prefix('<')?.strip_prefix(name)?;
                rest.starts_with(['>', ' ']).then(|| format!("</{name}>"))
            })
        };
        match close.and_then(|c| t.find(&c).map(|i| i + c.len())) {
            Some(end) => t = t[end..].trim_start(),
            None => return t,
        }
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

/// Text blocks of a Claude user record (its string content, or each string / `text` block in its content array).
fn claude_texts(v: &Value) -> Vec<&str> {
    let content = &v["message"]["content"];
    if let Some(s) = content.as_str() {
        return vec![s];
    }
    content
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c.as_str().or_else(|| c["text"].as_str()))
                .collect()
        })
        .unwrap_or_default()
}

/// What a Claude user record says: its string content, or its text blocks joined. A system record's text is its
/// `content`.
pub fn claude_text(v: &Value) -> String {
    if v["type"] == "system" {
        return v["content"].as_str().unwrap_or_default().to_string();
    }
    claude_texts(v).join("\n")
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

/// The kind a single text block declares by its leading marker, or `None` for plain text.
pub fn text_kind(text: &str) -> Option<Kind> {
    let t = text.trim_start();
    if let Some(kind) = command_kind(t) {
        return Some(kind);
    }
    if [
        "<bash-input>",
        "<bash-stdout>",
        "<bash-stderr>",
        "<user_shell_command>",
    ]
    .iter()
    .any(|m| t.starts_with(m))
    {
        return Some(Kind::Shell);
    }
    // `<local-command-caveat>` is the note Claude writes before a command's records.
    if [
        "<system-reminder>",
        "<task-notification>",
        "Another Claude session sent a message:",
        "<agent-message>",
        "<agent-message ",
        "<local-command-",
    ]
    .iter()
    .any(|m| t.starts_with(m))
    {
        return Some(Kind::Injected);
    }
    // Claude's own record of an interrupt ends the turn; it is not a new prompt.
    if t.starts_with("[Request interrupted by user") {
        return Some(Kind::Interrupt);
    }
    None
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
    if context_usage(v).is_some() {
        return Kind::Injected;
    }
    let texts = claude_texts(v);
    // Tool invocations belong to an existing turn. A slash skill's body starts its own.
    if v["isMeta"] == true {
        if v["sourceToolUseID"].is_string() {
            return Kind::Injected;
        }
        if texts
            .first()
            .is_some_and(|t| t.trim_start().starts_with("Base directory for this skill:"))
        {
            return Kind::SkillPrompt;
        }
    }
    let kinds: Vec<Option<Kind>> = texts.iter().map(|t| text_kind(t)).collect();
    if let Some(kind) = kinds.iter().flatten().copied().find(|k| {
        matches!(
            k,
            Kind::Command | Kind::CommandOutput | Kind::Shell | Kind::Interrupt
        )
    }) {
        return kind;
    }
    let content = v["message"]["content"].as_array();
    if content.is_some_and(|a| a.iter().any(|c| c["type"] == "tool_result")) {
        return Kind::ToolResult;
    }
    let has_image = content.is_some_and(|a| a.iter().any(|c| c["type"] == "image"));
    if !has_image && !kinds.is_empty() && kinds.iter().all(|k| *k == Some(Kind::Injected)) {
        return Kind::Injected;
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

/// A Codex user message whose every text block Codex added itself is injected; a "!" command is a shell.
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
    if texts.iter().any(|(_, t)| text_kind(t) == Some(Kind::Shell)) {
        return Kind::Shell;
    }
    if !texts.is_empty() && texts.iter().all(|(i, t)| codex_injected(p, *i, t)) {
        return Kind::Injected;
    }
    Kind::Prompt
}

#[cfg(test)]
mod tests;
