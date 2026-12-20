//! Shown-only live working activity (`attention.activity`) and in-memory subagent tracking.
use crate::api::AgentKind;
use crate::chat::kids::{KidState, Kids, fold};
use crate::queue::{Queue, child_counts::running_subagents};
use serde_json::Value;
use std::sync::atomic::Ordering;

pub(super) const ACTIVITY_MAX_CHARS: usize = 80;
pub(super) const ACTIVITY_THROTTLE_MS: u64 = 1_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LiveActivity {
    pub(super) text: String,
    pub(super) updated_at: u64,
}

const SECRET_PREFIXES: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "akia",
    "aiza",
];

const SECRET_KEYS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "authorization",
    "bearer",
    "cookie",
    "credential",
    "private_key",
];

fn strip_ansi_and_controls(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for esc in chars.by_ref() {
                    if ('@'..='~').contains(&esc) {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_control() {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

fn is_secret_key(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase().replace('-', "_");
    SECRET_KEYS.iter().any(|s| normalized.contains(s))
}

fn is_home_or_volume_path(path: &str) -> bool {
    path.starts_with("/Users/") || path.starts_with("/home/") || path.starts_with("/Volumes/")
}

fn compact_path(path: &str) -> String {
    let trimmed = path.trim();
    let parts: Vec<&str> = trimmed.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 2 && (parts[0] == "Users" || parts[0] == "home") {
        let rest = &parts[2..];
        return match rest.len() {
            0 => "~".to_string(),
            1 => format!("~/{}", rest[0]),
            n => format!("{}/{}", rest[n - 2], rest[n - 1]),
        };
    }
    if parts.len() >= 2 {
        format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else if let Some(last) = parts.last() {
        (*last).to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_url(raw: &str) -> String {
    let cleaned = raw.trim();
    let without_query = cleaned.split(['?', '#']).next().unwrap_or(cleaned);
    if let Some((scheme, rest)) = without_query.split_once("://") {
        let host_path = match rest.find('@') {
            Some(at) if rest[..at].find('/').is_none() => &rest[at + 1..],
            _ => rest,
        };
        format!("{scheme}://{host_path}")
    } else {
        without_query.to_string()
    }
}

fn strip_quotes(word: &str) -> &str {
    word.trim_matches(|c| matches!(c, '\'' | '"' | '`' | ',' | ';'))
}

fn redact_token(word: &str) -> String {
    let bare = strip_quotes(word);
    let lower = bare.to_ascii_lowercase();
    if bare.contains("://") && (bare.contains('?') || bare.contains('@')) {
        return sanitize_url(bare);
    }
    if SECRET_PREFIXES.iter().any(|p| lower.starts_with(p)) && bare.len() >= 8 {
        return "[redacted]".into();
    }
    if let Some((k, v)) = bare.split_once('=') {
        if is_secret_key(k) {
            return format!("{k}=[redacted]");
        }
        let vb = strip_quotes(v);
        let vl = vb.to_ascii_lowercase();
        if SECRET_PREFIXES.iter().any(|p| vl.starts_with(p)) && vb.len() >= 8 {
            return format!("{k}=[redacted]");
        }
        if vb.contains("://") && (vb.contains('?') || vb.contains('@')) {
            return format!("{k}={}", sanitize_url(vb));
        }
        if is_home_or_volume_path(vb) {
            return format!("{k}={}", compact_path(vb));
        }
    }
    if !bare.contains("://")
        && let Some((k, v)) = bare.split_once(':')
        && !v.is_empty()
        && is_secret_key(k)
    {
        return format!("{k}:[redacted]");
    }
    if is_home_or_volume_path(bare) {
        return compact_path(bare);
    }
    word.to_string()
}

/// Sanitizes and redacts raw text into a single-line plain string safe for snapshot display.
pub(crate) fn sanitize_text(raw: &str) -> String {
    let cleaned = strip_ansi_and_controls(raw);
    let mut out = Vec::new();
    let mut redact_next = false;
    for word in cleaned.split_whitespace() {
        let bare = strip_quotes(word);
        let lower = bare.to_ascii_lowercase();
        if redact_next {
            if lower == "bearer" || lower == "basic" {
                out.push(word.to_string());
                continue;
            }
            out.push("[redacted]".to_string());
            redact_next = false;
            continue;
        }
        if lower == "bearer" || lower == "basic" || lower == "authorization:" {
            out.push(word.to_string());
            redact_next = true;
            continue;
        }
        if let Some(k) = bare.strip_suffix(':')
            && is_secret_key(k)
        {
            out.push(word.to_string());
            redact_next = true;
            continue;
        }
        if bare.starts_with('-')
            && !bare.contains('=')
            && is_secret_key(bare.trim_start_matches('-'))
        {
            out.push(word.to_string());
            redact_next = true;
            continue;
        }
        out.push(redact_token(word));
    }
    out.join(" ")
}

/// Sanitizes, redacts, and truncates an activity string to `ACTIVITY_MAX_CHARS`.
pub(crate) fn sanitize_and_truncate(raw: &str) -> Option<String> {
    let clean = sanitize_text(raw);
    if clean.is_empty() {
        None
    } else {
        Some(truncate_chars(&clean, ACTIVITY_MAX_CHARS))
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    while out.ends_with(' ') {
        out.pop();
    }
    out.push('…');
    out
}

fn first_line(s: &str) -> &str {
    s.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

fn extract_detail(tool: &str, input: &Value) -> String {
    if let Some(cmd) = input["command"].as_str() {
        return sanitize_text(first_line(cmd));
    }
    if let Some(path) = input["file_path"]
        .as_str()
        .or_else(|| input["path"].as_str())
    {
        return sanitize_text(&compact_path(path));
    }
    if let Some(url) = input["url"].as_str() {
        return sanitize_text(&sanitize_url(url));
    }
    for key in ["pattern", "query", "description", "name"] {
        if let Some(v) = input[key].as_str() {
            let line = sanitize_text(first_line(v));
            if !line.is_empty() {
                return line;
            }
        }
    }
    if tool.starts_with("mcp__")
        && let Some(arg) = input["target"].as_str()
    {
        return sanitize_text(first_line(arg));
    }
    String::new()
}

/// Formats a `PreToolUse` payload into `Tool: concise summary`, bounded to `ACTIVITY_MAX_CHARS`.
pub(crate) fn format_tool_activity(payload: &Value) -> Option<String> {
    let raw_tool = payload["tool_name"].as_str()?.trim();
    let tool = sanitize_text(raw_tool);
    if tool.is_empty() {
        return None;
    }
    let input = payload
        .get("tool_input")
        .or_else(|| payload.get("input"))
        .unwrap_or(&Value::Null);
    let detail = extract_detail(&tool, input);
    let combined = if detail.is_empty() {
        tool
    } else {
        format!("{tool}: {detail}")
    };
    Some(truncate_chars(&combined, ACTIVITY_MAX_CHARS))
}

impl Queue {
    /// Updates shown-only `attention.activity` from main-session tool/turn hooks (throttled to 1/s).
    pub(super) fn note_live_activity(&mut self, id: &str, event: &str, p: &Value, now: u64) {
        if !p.get("agent_id").is_none_or(|v| v.is_null() || v == "") {
            return;
        }
        match event {
            "PreToolUse" => {
                let Some(text) = format_tool_activity(p) else {
                    return;
                };
                if let Some(prev) = self.live_activity.get(id)
                    && now.saturating_sub(prev.updated_at) < ACTIVITY_THROTTLE_MS
                {
                    return;
                }
                let changed = self
                    .live_activity
                    .get(id)
                    .is_none_or(|prev| prev.text != text);
                self.live_activity.insert(
                    id.into(),
                    LiveActivity {
                        text,
                        updated_at: now,
                    },
                );
                if changed {
                    self.revision.fetch_add(1, Ordering::SeqCst);
                }
            }
            "PostToolUse" | "PostToolUseFailure" | "ToolResult" | "Stop" | "Interrupted"
            | "SessionEnd" | "UserPromptSubmit" | "CommandDone"
                if self.live_activity.remove(id).is_some() =>
            {
                self.revision.fetch_add(1, Ordering::SeqCst);
            }
            _ => {}
        }
    }

    /// Tracks active subagent hook IDs in memory without disk I/O.
    pub(super) fn note_hook_subagent(&mut self, id: &str, event: &str, p: &Value, source: &str) {
        if source != "hook" {
            return;
        }
        let agent = p["agent_id"].as_str().unwrap_or("");
        match event {
            "SubagentStart" if !agent.is_empty() => {
                if self
                    .hook_subagents
                    .entry(id.into())
                    .or_default()
                    .insert(agent.into())
                {
                    self.revision.fetch_add(1, Ordering::SeqCst);
                }
            }
            "SubagentStop" if !agent.is_empty() => {
                if self
                    .hook_subagents
                    .get_mut(id)
                    .is_some_and(|set| set.remove(agent))
                {
                    self.revision.fetch_add(1, Ordering::SeqCst);
                }
            }
            "Stop" if agent.is_empty() => {
                let had_hooks = self
                    .hook_subagents
                    .remove(id)
                    .is_some_and(|s| !s.is_empty());
                // A background agent can outlive its parent's turn.
                let had_kids = self.subagents.get_mut(id).is_some_and(|k| {
                    let before = running_subagents(k);
                    k.kids.retain(|child| child.state == KidState::Working);
                    k.launches
                        .retain(|_, launch| k.kids.iter().any(|child| &child.id == launch));
                    before != running_subagents(k)
                });
                if had_hooks || had_kids {
                    self.revision.fetch_add(1, Ordering::SeqCst);
                }
            }
            "SessionEnd" | "Interrupted" => {
                let had_hooks = self
                    .hook_subagents
                    .remove(id)
                    .is_some_and(|s| !s.is_empty());
                let had_kids = self
                    .subagents
                    .remove(id)
                    .is_some_and(|k| running_subagents(&k) > 0);
                if had_hooks || had_kids {
                    self.revision.fetch_add(1, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }

    /// Incrementally folds observed transcript records for in-memory provider-native subagent counts.
    pub(super) fn note_transcript_subagents(
        &mut self,
        id: &str,
        kind: AgentKind,
        records: &[Value],
    ) {
        let entry = self.subagents.entry(id.into()).or_default();
        let before = running_subagents(entry);
        for record in records {
            fold(kind, record, entry);
        }
        if running_subagents(entry) != before {
            self.revision.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Only unresolved launches need a child transcript check. Copy no finished history.
    pub(crate) fn pending_children(&self, id: &str) -> Option<Kids> {
        let known = self.subagents.get(id)?;
        let mut pending = Kids::default();
        pending.kids.extend(
            known
                .kids
                .iter()
                .filter(|k| matches!(k.state, KidState::Working | KidState::Unknown))
                .cloned(),
        );
        (!pending.kids.is_empty()).then_some(pending)
    }

    pub(crate) fn apply_child_ends(&mut self, id: &str, checked: Kids) {
        let Some(known) = self.subagents.get_mut(id) else {
            return;
        };
        let before = running_subagents(known);
        for child in checked.kids {
            if matches!(child.state, KidState::Done | KidState::Failed)
                && let Some(kid) = known
                    .kids
                    .iter_mut()
                    .find(|k| k.id == child.id && k.started_at == child.started_at)
                && matches!(kid.state, KidState::Working | KidState::Unknown)
            {
                kid.state = child.state;
            }
        }
        if running_subagents(known) != before {
            self.revision.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Running provider-native subagents known in memory for `id` (hooks + observed transcripts).
    pub(crate) fn running_subagents(&self, id: &str) -> u32 {
        let hooks = self.hook_subagents.get(id).map_or(0, |s| s.len() as u32);
        let folded = self.subagents.get(id).map_or(0, running_subagents);
        hooks.max(folded)
    }
}

#[cfg(test)]
#[path = "live_activity_tests.rs"]
mod tests;
