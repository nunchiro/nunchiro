//! What an ACP seat's own tool calls and asks read from outside: the core marks the seat (`team::mark_outside`) as
//! they arrive, so its permission answers stop at once (`sessions::refresh::acp_answers_permissions`).
use super::{Acp, extract_raw_commands};
use crate::api::Session;
use serde_json::{Value, json};

impl Acp {
    /// What a tool call's update tells about outside content: a read is marked at once; a call that completes without
    /// ever showing it read nothing from outside (an unknown kind, a cut or unreadable input) marks another tool's results.
    pub(super) fn note_outside(&mut self, session: &str, u: &Value) {
        let id = u["toolCallId"].as_str();
        let (found, local) = call_reads(u, u["truncated"] == true);
        if let Some(source) = found {
            self.mark(session, source);
        }
        if let (true, Some(id)) = (local, id) {
            self.local.insert(id.into());
        }
        let done = id.is_none_or(|_| matches!(u["status"].as_str(), Some("completed" | "failed")));
        if done && !id.is_some_and(|id| self.local.remove(id)) && !local {
            self.mark(session, crate::team::Source::Tool);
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
/// reads nothing from outside. A `fetch` reads the web; a name, title or command `team::outside_of` knows tells its
/// source; a call is local only by a local kind, or a readable command line, in an input the reader did not cut.
/// ponytail: a name or title that says web or names a URL reads as web (a web search's `search` kind looks like a
/// file search otherwise); upgrade to a table of each agent's tool names if one is missed.
pub(super) fn call_reads(call: &Value, truncated: bool) -> (Option<crate::team::Source>, bool) {
    use crate::team::{Source, outside_of};
    let raw = &call["rawInput"];
    let (cmds, bad_shape) = extract_raw_commands(raw);
    let bash = |c: &str| outside_of("Bash", &json!({ "command": c }));
    let mut found = (call["kind"] == "fetch").then_some(Source::Web);
    for name in ["title", "name", "toolName"]
        .iter()
        .filter_map(|k| call[*k].as_str())
    {
        let lower = name.to_lowercase();
        let web = ["web", "http://", "https://"]
            .iter()
            .any(|w| lower.contains(w));
        found = found
            .max(outside_of(name, raw))
            .max(bash(name))
            .max(web.then_some(Source::Web));
    }
    for cmd in &cmds {
        found = found.max(bash(cmd));
    }
    let local = !truncated
        && !bad_shape
        && match call["kind"].as_str() {
            Some("read" | "edit" | "delete" | "move" | "search" | "think" | "switch_mode") => true,
            Some("execute" | "other") | None => !cmds.is_empty(),
            Some(_) => false,
        };
    (found, local && found.is_none())
}
