//! What an ACP seat's own tool calls and asks read from outside: the core marks the seat (`team::mark_outside`) as
//! they arrive, so its permission answers stop at once (`sessions::refresh::acp_answers_permissions`).
use super::{Acp, CMD_KEYS, extract_raw_commands};
use crate::api::Session;
use serde_json::{Value, json};

impl Acp {
    /// What a tool call's update tells about outside content: a read is marked at once; a call that completes without
    /// ever showing it read nothing from outside (an unknown kind, a cut or unreadable input) marks another tool's results.
    pub(super) fn note_outside(&mut self, session: &str, u: &Value) {
        let id = u["toolCallId"].as_str();
        let truncated = u["truncated"] == true;
        let explicit_kind = u["kind"].as_str();
        if let (Some(id), Some(kind), false) = (id, explicit_kind, truncated) {
            self.tool_kinds.insert(id.into(), kind.into());
        }
        let effective_kind =
            explicit_kind.or_else(|| id.and_then(|id| self.tool_kinds.get(id).map(String::as_str)));
        let (found, local) = call_reads(u, truncated, self.home_lock, effective_kind);
        if let Some(source) = found {
            self.mark(session, source);
        }
        if let (true, Some(id)) = (local, id) {
            self.local.insert(id.into());
        }
        let done = id.is_none_or(|_| matches!(u["status"].as_str(), Some("completed" | "failed")));
        if done {
            if let Some(id) = id {
                self.tool_kinds.remove(id);
            }
            if !id.is_some_and(|id| self.local.remove(id)) && !local {
                self.mark(session, crate::team::Source::Tool);
            }
        }
    }
    pub(super) fn mark(&self, session: &str, source: crate::team::Source) {
        if let Err(error) = crate::team::mark_outside(&self.home, session, source) {
            eprintln!("acp outside mark of {session} failed: {error}");
        }
    }
}

/// A seat and the runs it continues (a resume or an Undo gives a seat a new row): where its outside marks are read.
pub(crate) fn runs_of(meta: &Session) -> Vec<String> {
    std::iter::once(meta.id.clone())
        .chain(meta.resumed_from.iter().cloned())
        .collect()
}

/// What an ACP tool call (a `tool_call` update or an ask's `toolCall`) reads from outside, and whether it shows it
/// reads nothing from outside. A `fetch` reads the web; a name, title or command `team::outside_of_with` knows tells
/// its source; a call is local only by a local kind, or an `execute` call with an explicit command key in an uncut input.
/// ponytail: web tool names or `search`/`other`/unkinded titles with a standalone web word or URL read as web (a web
/// search's `search` kind looks like a file search otherwise); upgrade to a table of each agent's tool names if missed.
pub(super) fn call_reads(
    call: &Value,
    truncated: bool,
    home_lock: bool,
    effective_kind: Option<&str>,
) -> (Option<crate::team::Source>, bool) {
    use crate::team::{Source, outside_of_with};
    let raw = &call["rawInput"];
    let kind = effective_kind.or_else(|| call["kind"].as_str());
    let (cmds, bad_shape) = extract_raw_commands(raw);
    let bash = |c: &str| outside_of_with("Bash", &json!({ "command": c }), home_lock);
    let mut found = (kind == Some("fetch")).then_some(Source::Web);
    let web_title_kind = matches!(kind, Some("search" | "other") | None);
    for (field, name) in ["title", "name", "toolName"]
        .iter()
        .filter_map(|k| call[*k].as_str().map(|v| (*k, v)))
    {
        let lower = name.to_lowercase();
        let has_url = lower.contains("http://") || lower.contains("https://");
        let is_web_word = if field == "title" {
            web_title_kind && has_web_word(name, false)
        } else {
            has_web_word(name, true)
        };
        found = found
            .max(outside_of_with(name, raw, home_lock))
            .max(bash(name))
            .max((has_url || is_web_word).then_some(Source::Web));
    }
    for cmd in &cmds {
        found = found.max(bash(cmd));
    }
    let local = !truncated
        && !bad_shape
        && match kind {
            Some("read" | "edit" | "delete" | "move" | "search" | "think" | "switch_mode") => true,
            Some("execute") => has_explicit_command(raw, 8),
            _ => false,
        };
    (found, local && found.is_none())
}

/// Whole-word match for web tool words, keeping path separators (`/`, `\`, `.`) glued to their token so paths like
/// `web/src/App.tsx` or `webpack.config.js` do not match, while trimming trailing/leading dots (`web.`).
fn has_web_word(s: &str, include_fetch: bool) -> bool {
    s.split(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '\\' | '.'))
        .any(|w| {
            let lower = w.trim_matches('.').to_ascii_lowercase();
            matches!(lower.as_str(), "web" | "webfetch" | "websearch")
                || (include_fetch && lower == "fetch")
        })
}

/// True when `rawInput` carries a non-empty command under an explicit command key (`CMD_KEYS`), never arbitrary nested
/// arrays such as `formats` or `labelIds`.
fn has_explicit_command(v: &Value, depth: usize) -> bool {
    let Some(map) = (depth > 0).then(|| v.as_object()).flatten() else {
        return false;
    };
    CMD_KEYS.iter().any(|k| match map.get(*k) {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Array(arr)) => {
            arr.iter().all(|item| item.is_string())
                && arr
                    .iter()
                    .any(|item| item.as_str().is_some_and(|s| !s.trim().is_empty()))
        }
        _ => false,
    }) || map
        .values()
        .any(|child| child.is_object() && has_explicit_command(child, depth - 1))
}
