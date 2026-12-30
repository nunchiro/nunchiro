//! ORCH-2 §4.2 U2 (settle gate) and U3 (no silent hang, tool permission prompts only).
//!
//! U2: when a writer's turn ends with changed tracked files under an active `turn_end_clean` row, the turn-end hook
//! (Claude `Stop`) blocks once with `SETTLE_LINE`, at most `SETTLE_PER_REVISION` times per revision. An agent with
//! no blocking hook gets the same line as one queued message (`run.rs`).
//!
//! U3 (K1): only a tool permission prompt, the request class `grants::check_answer` governs, that waited the place's
//! `deny_after_min` is denied with `DENY_TEXT`. An outward request is refused after the same wait with its own text,
//! once the Room has its line (`outward_permission`). Never an Outbox card, a plan, a question, a dialog, folder
//! trust, a sign-in or a merge card: those wait for the owner with no time limit.
use super::{Rule, Trigger};
use crate::queue::{self, Answer, Decision, Kind};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

/// U2's one line.
pub const SETTLE_LINE: &str = "Commit or revert your changes, then end the turn.";
/// U2: the hook blocks a turn end at most this many times per revision.
pub const SETTLE_PER_REVISION: u8 = 2;
/// U3's deny message.
pub const DENY_TEXT: &str =
    "No one is here to approve this. Use another way, or settle as blocked.";
/// The programs a Room line may name. Any other first word can be the agent's own text, so it is left out.
const PROGRAMS: &[&str] = &["bun", "cargo", "gh", "npm", "pnpm", "twine", "uv", "yarn"];

/// What the agent reads when an outward request got no answer in `minutes`.
pub fn outward_refusal(minutes: u64) -> String {
    let s = if minutes == 1 { "" } else { "s" };
    format!(
        "This outward action was refused because nobody answered within {minutes} minute{s}. It is still not \
         allowed. Do not try it another way. Go on with other work; the owner can allow it when you ask again later."
    )
}

/// The Room's line for that refusal: the kind, the program and the task's number. The Room is stored: no arguments,
/// and no session name, which can be the agent's own text.
pub fn outward_line(item: &Decision, task: Option<String>) -> String {
    let kind = match item.outward.as_deref() {
        Some("publish") => "Publish",
        Some("mail") => "Send mail",
        Some("calendar") => "Create a calendar event",
        Some("post") => "Send or post",
        Some(crate::rights_files::MARK) => "Change a file that holds rights",
        _ => "an outward action",
    };
    let program = program(item).map_or(String::new(), |p| format!(", {p}"));
    let task = task.map_or(String::new(), |t| format!(" Task {t}."));
    format!("Timed out without approval: {kind}{program}.{task}")
}

/// The MCP server of the call, or the listed program that publishes.
fn program(item: &Decision) -> Option<String> {
    if let Some(tool) = item.tool.as_deref() {
        return tool.split("__").nth(1).map(str::to_string);
    }
    let input = serde_json::from_str::<serde_json::Value>(&item.text).unwrap_or_default();
    let command = input["command"].as_str().unwrap_or(&item.text);
    let (statements, _) = crate::outward::tokenize_statements(command)?;
    let calls = statements.into_iter().flatten();
    calls
        .filter(|words| crate::outward::publishes(&words.join(" ")))
        .filter_map(|words| words.into_iter().next())
        .find(|word| PROGRAMS.contains(&word.as_str()))
}

/// U2, pure: the gate holds a writer's turn end when its place runs `turn_end_clean`, a tracked file changed, and
/// this revision has not used up its blocks.
pub fn settle_gate(writes: bool, rules: &[Rule], dirty: bool, used: u8) -> bool {
    writes
        && dirty
        && used < SETTLE_PER_REVISION
        && rules.iter().any(|r| r.on == Trigger::TurnEndClean)
}

/// U2's blocks so far, per (session, revision). Memory only: a core restart gives a revision its blocks again, at
/// most twice more.
static BLOCKS: Mutex<BTreeMap<(String, String), u8>> = Mutex::new(BTreeMap::new());

/// Takes one of the (session, revision)'s `cap` uses; false when none is left.
pub(crate) fn take_use(session: &str, revision: &str, cap: u8) -> bool {
    let mut all = BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    // Bounded: past 4,096 (session, revision) pairs the whole map is cleared at once, so a long-lived core may give a
    // revision its blocks again, as a restart does.
    if all.len() > 4096 {
        all.clear();
    }
    let used = all
        .entry((session.to_string(), revision.to_string()))
        .or_default();
    if *used >= cap {
        return false;
    }
    *used += 1;
    true
}

fn used(session: &str, revision: &str) -> u8 {
    BLOCKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(session.to_string(), revision.to_string()))
        .copied()
        .unwrap_or(0)
}

/// The tracked changes of `dir` (untracked files do not count) and its `HEAD`, read with a short bound so a hook
/// still answers in time. `None` when git does not answer: the gate then lets the turn end.
pub(crate) fn tree_state(dir: &Path) -> Option<(bool, String)> {
    tree_state_bounded(dir, std::time::Duration::from_millis(600))
}

/// `tree_state` with its own bound per git command. The policy pass reads off the lock and can wait longer; its
/// callers read `None` as dirty (fail closed).
pub(crate) fn tree_state_bounded(dir: &Path, wait: std::time::Duration) -> Option<(bool, String)> {
    let head = crate::process::git_read(dir, &["rev-parse", "HEAD"], wait).ok()?;
    let head = String::from_utf8_lossy(&head).trim().to_string();
    let status = crate::process::git_read(
        dir,
        &["status", "--porcelain=v1", "--untracked-files=no"],
        wait,
    )
    .ok()?;
    Some((!status.is_empty(), head))
}

/// U2 on a session's own `Stop` hook: the block decision, or `None` to let the turn end. The registry is locked only
/// to read the seat's folder; git runs with no lock held.
pub(crate) fn on_stop(
    home: &Path,
    registry: &Mutex<crate::sessions::Sessions>,
    me: &str,
    event: &str,
) -> Option<serde_json::Value> {
    if event != "Stop" {
        return None;
    }
    let ledger = crate::ledger::Ledger::open(home);
    let task = ledger.of_seat(me).filter(|t| {
        t.closed.is_none() && t.custody.holder != crate::ledger::CustodyHolder::Owner
    })?;
    let writes = task.seats.iter().any(|s| s.session == me && s.writes);
    let place = ledger.place(&task.place);
    // SF-1: a `classic` place with its bundle uses REPORT.md, not U2's dirty-tree Stop block.
    if !super::drives_in_shadow(&place) {
        return None;
    }
    let rules = super::rules(&place);
    if !settle_gate(writes, &rules, true, 0) {
        return None;
    }
    let cwd = registry.lock().ok()?.seat_facts(me).cwd;
    let (dirty, head) = tree_state(&cwd)?;
    if !settle_gate(writes, &rules, dirty, used(me, &head))
        || !take_use(me, &head, SETTLE_PER_REVISION)
    {
        return None;
    }
    Some(serde_json::json!({"decision": "block", "reason": SETTLE_LINE}))
}

/// Defense-in-depth check for folder-trust or sign-in/authentication prompts even when screen-only.
fn is_trust_or_signin(item: &Decision) -> bool {
    if queue::trusts_folder(item, &Answer::AllowOnce) {
        return true;
    }
    let lower = item.text.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "trust this folder",
        "accessing workspace:",
        "do you trust the files in this folder",
        "sign in",
        "sign-in",
        "log in",
        "login",
        "authenticate",
        "oauth",
        "device code",
        "api key",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

/// Defense-in-depth outward check even if a screen-only permission prompt lacked hook tool metadata.
fn is_outward_permission(item: &Decision) -> bool {
    if item.outward.is_some() {
        return true;
    }
    if let Some(tool) = item.tool.as_deref() {
        let input = serde_json::from_str::<serde_json::Value>(&item.text).unwrap_or_default();
        if crate::outward::kind(tool, &input).is_some() {
            return true;
        }
    }
    if crate::outward::kind("Bash", &serde_json::json!({ "command": item.text })).is_some() {
        return true;
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&item.text)
        && crate::outward::kind("Bash", &v).is_some()
    {
        return true;
    }
    [Some(&item.text), item.screen_text.as_ref()]
        .into_iter()
        .flatten()
        .any(|t| names_outward_mcp(t))
}

/// A text (a card's or the screen's) that names an outward MCP call: an `mcp__<server>__<tool>` token
/// `outward::kind` reads as outward, or a screen's MCP tool header (`claude_ai_Gmail - send_message (MCP)`) whose
/// words hold an outward verb (`send`, `post`, `publish`, `reply`, `forward`, or `create` with `event`). A screen
/// prompt and a prompt that outlived a restart carry no hook tool, so their text is all the gate has (K1).
fn names_outward_mcp(text: &str) -> bool {
    let collapsed: String = text
        .replace('\u{2502}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if collapsed.contains("before every outward action") {
        return true;
    }
    let token = |c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let named = text
        .split(token)
        .filter(|w| w.starts_with("mcp__"))
        .any(|w| crate::outward::kind(w, &serde_json::Value::Null).is_some());
    if named {
        return true;
    }
    let is_outward = |cand: &str| {
        !cand.is_empty()
            && crate::outward::kind(&format!("mcp__screen__{cand}"), &serde_json::Value::Null)
                .is_some()
    };
    fn ident_tail(s: &str) -> &str {
        let start = s
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '_' || *c == '-'))
            .map_or(0, |(i, c)| i + c.len_utf8());
        &s[start..]
    }
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{2502}')
        .collect();
    let parts: Vec<&str> = compact.split("(MCP)").collect();
    parts[..parts.len().saturating_sub(1)].iter().any(|seg| {
        is_outward(ident_tail(seg))
            || seg.match_indices('(').any(|(idx, _)| {
                let before = ident_tail(&seg[..idx]);
                before.contains('-') && is_outward(before)
            })
    })
}

/// U3, pure: `item` (as `Queue::annotate` marked it) is a tool permission prompt the core may deny: `permission`,
/// and not an outward call.
pub fn tool_permission(item: &Decision) -> bool {
    permission(item) && !is_outward_permission(item)
}

/// Pure: `item` is an outward request the core may refuse after the same wait: `permission`, and an outward call.
pub fn outward_permission(item: &Decision) -> bool {
    permission(item) && is_outward_permission(item)
}

/// An actionable permission request of an agent, not an ACP elicitation, not an owner card, not a plan, not folder
/// trust or sign-in, and one `grants::check_answer` lets a deny answer.
fn permission(item: &Decision) -> bool {
    item.kind == Kind::Permission
        && item.tool.as_deref() != Some(queue::ELICITATION)
        && item.owner.is_none()
        && item.actionable
        && !item.reconciled
        && !queue::is_plan(item)
        && !is_trust_or_signin(item)
        && crate::grants::check_answer(item, &Answer::Deny, true).is_ok()
}

/// U3, pure: `item` waited `deny_after_ms` (the place's; `None`: the place never denies) and is denied now.
pub fn u3_denies(item: &Decision, deny_after_ms: Option<u64>, now: u64) -> bool {
    deny_after_ms
        .is_some_and(|after| tool_permission(item) && now.saturating_sub(item.observed_at) >= after)
}
