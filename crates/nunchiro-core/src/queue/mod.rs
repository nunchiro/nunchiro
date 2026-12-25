//! Persistent decision queue. Answers are transient and never replayed.
// State precedence and 20-minute heartbeat ported from Synara kanban.ts, commit 29b11e1.
// MIT License
//
// Copyright (c) 2026 T3 Tools Inc.
// Copyright (c) 2026 Emanuele Di Pietro
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.
use crate::{api::AgentKind, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub(crate) mod activity;
pub(crate) mod child_counts;
mod child_waits;
mod commands;
mod hooks;
pub mod journal;
pub(crate) mod library;
mod once;
mod owner;
pub mod receipt;
#[cfg(test)]
mod receipt_tests;
mod retired;
pub mod risk; // V2-8e
mod screen;
mod seen;
mod session_scope; // ticket 1030
pub mod view;
mod worked;
pub use hooks::{
    ELICITATION, HOLD_HOOK_TIMEOUT_SECS, HOLD_MS, HOOK_BOUND_MS, LEGACY_HOLD_MS, SESSION_ALLOW,
};
pub use nunchiro_wire::approval::Answer;
use once::once_per_place;
use owner::OWNER_KINDS;
pub(crate) use owner::{Asked, AskedHow, card_fits};
pub use owner::{ModelAdoptAsk, OwnerAsk, UNKNOWN_ASK};
use screen::{
    another_request, asked_on_screen, other_prompt, own_frame, own_request, redrawn, unprovable,
};
use seen::{SeenIds, SeenKey};
/// V2-8e: the longest deny instruction, in characters.
pub const DENY_NOTE_MAX: usize = 500;
/// V2-8e: a deny instruction as one line: control and hidden characters (newlines, `board::rights::hidden`: line and
/// paragraph separators, zero-width, bidi and tag marks) become spaces, then it is trimmed and cut to `DENY_NOTE_MAX` characters.
pub fn deny_note(text: &str) -> String {
    let hidden = |c: char| c.is_control() || crate::board::rights::hidden(c);
    let line: String = text
        .chars()
        .map(|c| if hidden(c) { ' ' } else { c })
        .collect();
    line.trim()
        .chars()
        .take(DENY_NOTE_MAX)
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub const DEFAULT_STALE_MS: u64 = 20 * 60 * 1000;
/// How old queue.json's activity time of a session with output may get. Within a core run `attention` reads the exact
/// time from memory; only the next core start reads this checkpoint, so it sits well under the shortest idle rule
/// that reads it (`IDLE_SETTLE_MS`, 30 s). Each checkpoint rewrites the whole store with two full syncs while the
/// registry is locked, and at once a second per streaming session the keys typed into a terminal waited behind it.
const ACTIVITY_CHECKPOINT_MS: u64 = 10_000;
const MAX_STORE: u64 = 8 * 1024 * 1024;
pub(crate) const OWNER_ITEMS: usize = 64; // v1a-23
const OWNER_TEXT: usize = 4096;
/// v1a-71: how long after a resize of its session a screen item waits for the agent's redraw (one redraw only).
pub const RESIZE_GRACE_MS: u64 = 1500;

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "QueueKind"))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Permission,
    Question,
    Dialog,
    Background,
    Stale,
    /// v1a-23: a human action a session asked for (widget approval, verified yes); answered by the owner only.
    Owner,
    /// Forward-compatible fallback for a future `Kind` from a newer core (ADR 0004). Never offers actions.
    #[serde(other)]
    #[cfg_attr(test, schemars(skip))]
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Choice {
    pub label: String,
    pub keys: Vec<String>,
    pub changes_settings: bool,
}
/// Ticket 1190: the Yes row of Claude's folder-trust question.
pub const TRUST_YES: &str = "Yes, I trust this folder";
/// Ticket 1190 (needs 230): the Yes to Claude's folder-trust question, the one dialog choice the core takes. Only the
/// owner's window sends it: `grants::check_answer` refuses it from agents, the socket (`server`) and a paired browser
/// (`http::browser::Role::check`) refuse it from every caller.
pub fn trusts_folder(item: &Decision, answer: &Answer) -> bool {
    item.kind == Kind::Dialog
        && matches!(answer, Answer::Choose { index } if item.choices.get(*index).is_some_and(|c| c.label == TRUST_YES))
}
// v1b-12: the one allow-once rule (the window's `cardPlan` mirrors it; both are tested against
// tests/fixtures/allow-once-labels.json).
impl Choice {
    /// Home look S2-7: Claude's question dialog's free-text row; picking it opens a text field in the dialog.
    pub fn takes_text(&self) -> bool {
        let label = self.label.trim().trim_end_matches('.').to_lowercase();
        // Look 1117 v10 N10-S2-5: the plan approval's feedback row is a text field too.
        label == "type something" || label == "tell claude what to change"
    }
    /// A choice that allows once: it changes no settings and says "yes…" or "…this time".
    pub fn allows_once(&self) -> bool {
        let label = self.label.to_lowercase();
        !self.changes_settings && (label.starts_with("yes") || label.contains("this time"))
    }
    /// V2-8e: a "don't ask again" option the agent keeps for this session only ("…during this session"), so nothing is
    /// written to its settings (acceptance card: the user's agent config stays unchanged). A label that says nothing
    /// about the session, or mentions trust, is not one.
    pub fn session_only(&self) -> bool {
        let label = self.label.to_lowercase();
        label.starts_with("yes")
            && (label.contains("during this session") || label.contains("for this session"))
            && !label.contains("trust")
    }
    /// Ticket 1030: Claude's option 2, the "Yes, and …" that keeps allowing (not a mode switch, never a trust).
    pub fn option_two(&self) -> bool {
        let label = self.label.to_lowercase();
        self.keys.first().is_some_and(|k| k == "2")
            && label.starts_with("yes")
            && !label.contains("mode")
            && !label.contains("trust")
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "QueueDecision"))]
pub struct Decision {
    pub id: String,
    pub session_id: String,
    pub scope: String,
    pub kind: Kind,
    pub text: String,
    pub choices: Vec<Choice>,
    pub sources: BTreeSet<String>,
    /// When this item (this id) was first seen. Seeing the same prompt again keeps it, so the window's oldest-first
    /// order and "asked N ago" do not move when a resize redraws a prompt; a new id takes the new time.
    pub observed_at: u64,
    pub actionable: bool,
    pub reconciled: bool,
    pub hook_event_id: Option<String>,
    #[serde(default)]
    pub screen_text: Option<String>,
    // v1a-23: set on kind `owner` items only, which live in the owner list, not a session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<OwnerAsk>,
    // V2-8e: set on the snapshot's copy only (`Queue::annotate`), never on stored items, so the queue file is unchanged.
    // `risky` is serialized only when false: a missing field means risky (fail-closed on both sides).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub risky: bool,
    /// The deny may carry an instruction for the agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deny_note: bool,
    /// The label of the agent's session-only "don't ask again" option, when the prompt offers one and it is not risky.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_always: Option<String>,
    /// Ticket 1030: what "Allow for this session" adds through the hook ("touch:*", a folder), for the card to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_scope: Option<String>,
    /// Look v31 a S2-1: the hook's tool name, when it is an MCP tool (`mcp__<server>__<tool>`): the card names the
    /// server and the tool. A built-in's request already says what it is ("Edit app.py").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Ticket 1130 S1: the kind of an outward call (`outward::Kind::name`: mail, calendar, post, publish), set on the
    /// snapshot's copy only; the card names it ("Send mail").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outward: Option<String>,
    /// What outside content the asking session read before this owner card (`Sessions::read_outside`), set on the
    /// snapshot's copy only: every card says "after reading: <source>".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_reading: Option<crate::team::Source>,
    /// A permission no card can answer: its hook no longer waits and the screen never proved it, so only the terminal
    /// can (`Queue::annotate`). Set on the snapshot's copy only; left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal_only: bool,
}
fn yes() -> bool {
    true
}
fn is_yes(b: &bool) -> bool {
    *b
}
fn is_zero(n: &u64) -> bool {
    *n == 0
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Attention {
    #[serde(default)]
    pub observer_error: Option<String>,
    pub completion_seq: u64,
    #[serde(default)]
    pub skipped_transcript_lines: u64,
    pub working: bool,
    pub waiting: bool,
    pub stale: bool,
    pub failed: bool,
    pub last_activity: u64,
    pub background: u64,
    /// Q7 item 12: when the current turn began (ms); the tree row shows how long it has been working. Left out while 0,
    /// so a session that never worked keeps the legacy wire byte for byte (tests/board_transport.rs).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub working_since: u64,
    /// Look 1117 v12 B N11-S2-3: the turn works, but it blocks in `agent ask --wait` on its open ask
    /// (`Sessions::asks_waiting`). Set per snapshot, never stored; left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asking: bool,
    /// At rest while a descendant works or waits for a person (`child_waits.rs`). Made per snapshot,
    /// never stored. How many: `Session::children`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_for_children: bool,
    /// v19-Q9-cx: the agent does not read its terminal: the last write was refused (`Pty::input_blocked`). Set per
    /// snapshot, never stored; left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub input_blocked: bool,
    /// Ticket 1191: the agent process makes no progress (it is stopped), so the seat reads stuck, not idle. Set per
    /// snapshot from `Sessions::seat_stuck`, never stored; left out while false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stuck: bool,
    /// Its `Bash` call waits for the Mac (`crate::governor`): its place in line, 1 next. Set per snapshot, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_wait: Option<u32>,
    /// Compaction is in progress (`PreCompact` until `PostCompact` / `SessionStart` compact). Shown only, never stored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compacting: bool,
    /// Concise live working activity (`Tool: summary`, <= 80 chars), populated from `PreToolUse`,
    /// cleared on `PostToolUse`/`Stop`, throttled 1/s. Shown only, never stored; omitted when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    last_event_at: u64,
    #[serde(default)]
    tasks: BTreeSet<String>,
    kind: AgentKind,
    attention: Attention,
    items: Vec<Decision>,
    #[serde(default)]
    transcript_key: String,
    #[serde(default)]
    transcript_offset: u64,
    #[serde(default)]
    transcript_discarding: bool,
    #[serde(default)]
    turn: Option<String>,
    #[serde(default)]
    finished: BTreeSet<String>,
    #[serde(default)]
    stop_pending: bool,
    /// Ticket 1094: when the Stop that `stop_pending` holds arrived (core clock, ms); `tick` settles it after
    /// `HELD_STOP_MS`, so a background task's end that never reaches the core cannot hold the session for ever.
    #[serde(default, skip_serializing_if = "is_zero")]
    stop_at: u64,
    /// Ticket 991: when the session was registered (ms): the snapshot lists sessions in this order, so sessions a
    /// window first sees together open their tabs in the order they were started. 0 on a store from before this.
    #[serde(default)]
    registered: u64,
    /// W35 look v23 S2-1: the turn working now is a local slash command (`/effort ...`): Claude answers it on its screen
    /// and in its transcript (`<local-command-stdout>`) with no model turn and no Stop, which then ends it.
    #[serde(default)]
    local_command: bool,
    #[serde(default, skip_serializing_if = "worked::Worked::is_empty")]
    worked: worked::Worked,
    /// The first words of the last turn, for the wake line. Memory only.
    #[serde(skip)]
    said: hooks::Said,
}
/// A setup ask whose worktree is gone: only a gone folder whose parent is there counts, so a worktree on an unmounted
/// volume keeps its ask; a lookup that fails (permission, I/O) proves nothing either.
fn gone_setup(i: &Decision) -> bool {
    let Some(OwnerAsk::Setup { path, .. }) = &i.owner else {
        return false;
    };
    let gone = matches!(path.try_exists(), Ok(false))
        && path
            .parent()
            .is_some_and(|p| matches!(p.try_exists(), Ok(true)));
    if gone {
        eprintln!(
            "queue: setup ask {} dropped: worktree {} is gone",
            i.id,
            path.display()
        );
    }
    gone
}
/// Ticket 1133: `Disk` equality without `seen`. Destructured so a new field must be named here.
fn same_except_seen(a: &Disk, b: &Disk) -> bool {
    let Disk {
        version,
        sessions,
        seen: _,
        owner,
        outbox_domains,
        retired_budget,
    } = a;
    *version == b.version
        && *sessions == b.sessions
        && *owner == b.owner
        && *outbox_domains == b.outbox_domains
        && *retired_budget == b.retired_budget
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Disk {
    version: u32,
    sessions: BTreeMap<String, State>,
    seen: SeenIds,
    // v1a-23: owner items outlive sessions, the window and core restarts; omitted when empty (old bytes unchanged).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    owner: Vec<Decision>,
    /// Ticket 1002 lane 2: the recipient domains the user said yes to on Outbox cards, oldest first (at most
    /// `outbox::DOMAINS_MAX`); a card to any other domain says "New recipient".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    outbox_domains: Vec<String>,
    /// Q6 upgrade (NT-08): `(at_ms, count)` of pending budget cap cards retired on load, persisted across restarts
    /// until the user's Digest watermark advances past `at_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retired_budget: Option<(u64, usize)>,
}
/// Ticket 1002 lane 2: an approved Outbox card, in this core's memory only: its exact call (`tool`, `hash`), the
/// session that staged it (the only one that may spend it), until when, and the recipient domains a spend keeps.
#[derive(Debug, Clone, PartialEq)]
pub struct Approved {
    pub id: String,
    pub tool: String,
    pub hash: String,
    pub session: String,
    pub until: u64,
    pub domains: Vec<String>,
    /// Ticket 1003: a mail's recipients and subject, for the waiting-for row its spend makes.
    pub mail: Option<(String, String)>,
    /// Linked Effect State Machine record ID for Layer 1 helper outward cards.
    pub effect_id: Option<String>,
}
struct Evidence<'a> {
    source: &'a str,
    at: u64,
    hook: Option<String>,
}
/// Look 11-17 N18: the hook's message for a deny with no instruction (the window's chat reads "The user denied this").
pub const DENY_PLAIN: &str = "The user denied this. Do not retry it.";
pub struct Queue {
    home: PathBuf,
    disk: Disk,
    activity: BTreeMap<String, u64>,
    pub(crate) client_until: u64,
    pub(crate) hook_until: BTreeMap<String, u64>,
    /// Ticket 991 B3: the events whose hook has a long waiter (`hold_hook`).
    long: BTreeSet<String>,
    /// The events whose hook waits without a window too (`Sessions::refuse_outward`).
    pub(crate) windowless: BTreeSet<String>,
    pub(crate) responses: BTreeMap<String, Value>,
    // v1b-30: hook permission items that replaced another still-pending hook permission of their scope (memory only:
    // a restart resets every item anyway).
    stacked: BTreeSet<String>,
    // v1b-32 r2: the tool of each hook item (memory only, like `stacked`): the tool, not its input fields, decides
    // which question its prompt asks.
    tools: BTreeMap<String, String>,
    /// One request, one card: until when a Claude session's permission frame waits for its held PermissionRequest
    /// hook, set by the PreToolUse hook before it (memory only). Claude draws its dialog before that hook runs.
    hook_expected: BTreeMap<String, u64>,
    /// When the wait first hid a permission frame of the session: the wait ends `HOOK_EXPECTED_MS` after it, however
    /// many PreToolUse hooks (a subagent's, a sibling call's) come meanwhile. Cleared once a card or hook item shows
    /// or the screen clears.
    hook_hidden: BTreeMap<String, u64>,
    // Ticket 1030 (look v33 R1): a hook item's tool, its input and Claude's own `permission_suggestions`, from which
    // "Allow for this session" forwards only those no broader than the request (`session_scope`; memory only).
    session_rules: BTreeMap<String, (String, Value, Vec<Value>)>,
    // v1a-71: when each session's terminal was last resized, and whether a frame without a prompt came in its grace
    // (memory only, like `stacked`).
    resized: BTreeMap<String, (u64, bool)>,
    // v1a-77: ids of screen items whose one grace is spent (memory only, pruned to the ids that still exist).
    graced: BTreeSet<String>,
    /// Ticket 1002 lane 2 (check M7f): the user's yes on an Outbox card (card id, when) and the approved cards. Memory
    /// only, never on disk: nothing written to the store can approve or spend a card, and a restart drops both.
    outbox_yes: BTreeMap<String, u64>,
    /// The effect store's file as `sync_unknown_effects` last read it (inode, mtime, length).
    effects_seen: Option<(u64, i64, i64, u64)>,
    outbox_approved: Vec<Approved>,
    /// Round 2: owner items of a kind this core does not know (a newer core's), shown nowhere and written back as read.
    foreign_owner: Vec<Value>,
    /// Memory only: what the last look at the journal folder found (`forget_ended`).
    looked: seen::Looked,
    /// Counts saves: a window loop builds no snapshot while this and the registry's own count stand still.
    revision: std::sync::atomic::AtomicU64,
    /// Shown-only compaction state (`(compacting, event_ms)`), memory only; never persisted.
    compacting: BTreeMap<String, (bool, u64)>,
    /// Shown-only live working activity (`attention.activity`), memory only; never persisted.
    live_activity: BTreeMap<String, activity::LiveActivity>,
    /// In-memory provider-native subagent state folded from observed transcripts.
    subagents: BTreeMap<String, crate::chat::kids::Kids>,
    /// In-memory active subagent hook ids (`SubagentStart`..`SubagentStop`).
    hook_subagents: BTreeMap<String, BTreeSet<String>>,
    /// HOLD-CAP-01: per-session hook hold cap (ms), memory only; restored from `store::Live.hook_hold_ms` on open.
    hold_caps: BTreeMap<String, u64>,
    /// Bounded ring of internal Receipts with 24h Undo, persisted in `<home>/receipts.json`.
    receipts: receipt::ReceiptRing,
}
/// v1b-40 r2: the integer `version` of an over-cap queue file, streamed without keeping the rest; `None` unless the
/// file is one JSON object (as the in-cap path requires).
fn over_cap_version(file: &fs::File) -> Option<u64> {
    use std::io::{BufRead, Read};
    #[derive(Deserialize)]
    struct Head {
        version: u64,
    }
    let mut reader = std::io::BufReader::new(file);
    loop {
        let first = *reader.fill_buf().ok()?.first()?;
        if !first.is_ascii_whitespace() {
            if first != b'{' {
                return None;
            }
            break;
        }
        reader.consume(1);
    }
    serde_json::from_reader::<_, Head>(reader.by_ref())
        .ok()
        .map(|h| h.version)
}
/// Look 1117 v10 N10-S2-5: Claude's plan approval (`ExitPlanMode`) is its own dialog ("Ready to code?") whose options are
/// typed like a question's; a hook allow does not end it (Claude still asked after the card's Allow).
const QUESTION_TOOLS: [&str; 4] = [
    "AskUserQuestion",
    "request_user_input",
    "request_user_input_async",
    "ExitPlanMode",
];
/// Ticket 691: Codex 0.161's `request_user_input_async` returns `{"accepted":true}` at once and the answer comes later as
/// a user message, maybe mid-turn. Its question gets a scope of its own (per call id), so neither the tool result nor
/// the turn's end drops it; a prompt or a Codex user message (`Answered`) does, and so does a transcript tool result
/// that says the call was not accepted (`open: false`, a hook deny such as the room's redirect to a lead).
const ASYNC_SCOPE: &str = "async-question";
fn async_scope(call: &Value) -> String {
    // An id past the queue's scope limit would fail the whole batch, so it shares the plain scope.
    match call.as_str().filter(|call| call.len() <= 128) {
        Some(call) => format!("{ASYNC_SCOPE}:{call}"),
        None => ASYNC_SCOPE.into(),
    }
}
/// Look 11-17 N20: an async question is answered by a user message, never on a screen, so its card's choices come from
/// its tool input (`options` are plain strings, or `{label}` as Claude's).
fn async_choices(p: &Value) -> Vec<Choice> {
    if p["tool_name"] != "request_user_input_async" {
        return vec![];
    }
    p["tool_input"]["questions"][0]["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o["label"].as_str().or(o.as_str()))
        .filter(|l| !l.trim().is_empty())
        .take(9)
        .map(|label| Choice {
            label: label.into(),
            keys: vec![],
            changes_settings: false,
        })
        .collect()
}
/// Whether `item` is Claude's plan approval (`ExitPlanMode`): its hook text carries the plan, its screen text is the
/// "Ready to code?" dialog. It is a question card for the owner, but approving it starts work, so an agent's answer is
/// held to a permission's rule (`grants::check_answer`; Codex look of wave 17, MUST).
pub fn is_plan(item: &Decision) -> bool {
    item.kind == Kind::Question
        && (serde_json::from_str::<Value>(&item.text).is_ok_and(|v| v["plan"].is_string())
            || crate::waiting::screen::plan_dialog(
                &item
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase(),
            ))
}
/// Whether `item` is an async question (answered by a user message).
pub fn answered_by_message(item: &Decision) -> bool {
    item.kind == Kind::Question && item.scope.starts_with(ASYNC_SCOPE)
}
fn question_scope<'a>(p: &Value, scope: &'a str) -> std::borrow::Cow<'a, str> {
    if p["tool_name"] == "request_user_input_async" {
        async_scope(&p["tool_use_id"]).into()
    } else {
        scope.into()
    }
}
/// V2.5-41 (audit B14): hooks are stamped at hook-process start and race each other to the core. A kind that
/// changes no turn or item state in `apply` neither moves the per-session hook clock nor is dropped by it; every
/// other kind (a new arm too) keeps the order, so a stale Stop can never finish a newer turn.
fn carries_no_turn_state(event: &str, p: &Value) -> bool {
    match event {
        // A kind listed here that gains turn or item handling in `apply` must leave this list (B14 review).
        "SessionStart" | "Notification" | "SubagentStart" | "SessionEnd" | "PreCompact"
        | "PostCompact" => true,
        "PreToolUse" => !QUESTION_TOOLS.contains(&p["tool_name"].as_str().unwrap_or("")),
        _ => false,
    }
}
/// The most replayed hook ids `queue.json` keeps (`validate`); `replay` drops the oldest quarter when full.
const SEEN_MAX: usize = 32768;
/// Ticket 1094: how long a Stop held for background work waits before `tick` ends its turn (ms).
pub const HELD_STOP_MS: u64 = 60_000;
/// Ticket 1094: a journaled prompt this old (ms) is not replayed as a turn start.
const REPLAY_PROMPT_STALE_MS: u64 = 5 * 60_000;
/// The most session states `queue.json` keeps (`validate`).
const MAX_SESSIONS: usize = 4096;
/// A night tidy card's line (team/memory/tidy.rs): `n` bots wait for the owner's look.
fn night_tidy_text(n: usize) -> String {
    format!(
        "Night tidy for {n} bot{} is ready for a look.",
        if n == 1 { "" } else { "s" }
    )
}
/// Ticket 1002 lane 2 + Q6 upgrade: strips retired budget cards (counted for the Digest) and sets aside unknown newer
/// owner kinds into `foreign_owner` so they are written back untouched.
fn partition_owner_cards(value: &mut Value, foreign_owner: &mut Vec<Value>) -> usize {
    partition_kinds(value, foreign_owner, OWNER_KINDS)
}
fn partition_kinds(value: &mut Value, foreign_owner: &mut Vec<Value>, kinds: &[&str]) -> usize {
    let mut retired = 0usize;
    if let Some(owner) = value.get_mut("owner").and_then(Value::as_array_mut) {
        owner.retain(|i| {
            if i["owner"]["type"].as_str() == Some("budget") {
                retired += 1;
                return false;
            }
            let known = i["owner"]["type"]
                .as_str()
                .is_none_or(|t| kinds.contains(&t));
            if !known {
                foreign_owner.push(i.clone());
            }
            known
        });
    }
    retired
}
impl Queue {
    pub fn open(home: &Path) -> Result<Self, String> {
        Self::open_owned(home, |_| true)
    }
    /// Ticket 750: `open`, but a file over MAX_SESSIONS first loses the states `owned` refuses (sessions with no row),
    /// so a store an older core filled still opens. Under the limit nothing is dropped here: a journal event replayed
    /// at `Sessions::open` still finds its state, and `Sessions::open` drops the rowless ones after the replay.
    pub fn open_owned(home: &Path, owned: impl Fn(&str) -> bool) -> Result<Self, String> {
        store::private_dir(home)?;
        let path = home.join("queue.json");
        let empty = || Disk {
            version: store::VERSION as u32,
            sessions: BTreeMap::new(),
            seen: SeenIds::default(),
            owner: vec![],
            outbox_domains: vec![],
            retired_budget: None,
        };
        // v1b-40 r2: one handle, never through a link, so the bytes judged and the metadata a set-aside checks are the
        // same file's (O_NONBLOCK: a FIFO in its place cannot hang the start).
        let file = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
        {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
                return Err("invalid queue file".into());
            }
            Err(e) => return Err(e.to_string()),
            Ok(file) => Some(file),
        };
        // Round 2 (Codex note): a newer core's owner cards, kept untouched and written back on every save.
        let mut foreign_owner: Vec<Value> = vec![];
        let mut retired_budget = 0usize;
        let disk = match file {
            None => empty(),
            Some(mut file) => {
                let meta = file.metadata().map_err(|e| e.to_string())?;
                if !meta.is_file() {
                    return Err("invalid queue file".into());
                }
                // v1b-40 r2: of an over-cap file only `version` is kept; it is parsed streamed, so a newer core's
                // larger queue is set aside too.
                if meta.len() > MAX_STORE {
                    match over_cap_version(&file) {
                        Some(version) if !(1..=store::VERSION).contains(&version) => {
                            store::set_aside(&path, &meta, version)?;
                            empty()
                        }
                        _ => return Err("invalid queue file".into()),
                    }
                } else {
                    // A file that grew since `metadata` is read only to the cap, then refused as over it.
                    let mut bytes = vec![];
                    (&mut file)
                        .take(MAX_STORE + 1)
                        .read_to_end(&mut bytes)
                        .map_err(|e| e.to_string())?;
                    if bytes.len() as u64 > MAX_STORE {
                        return Err("invalid queue file".into());
                    }
                    let mut value: Value = serde_json::from_slice(&bytes)
                        .map_err(|e| format!("invalid queue: {e}"))?;
                    retired_budget = partition_owner_cards(&mut value, &mut foreign_owner);
                    if !value.is_object() {
                        return Err("invalid queue: expected an object".into());
                    }
                    // v1b-40: another version's items are kept on disk only; none is loaded, so none is answerable.
                    match store::other_version(&value) {
                        Some(version) => {
                            store::set_aside(&path, &meta, version)?;
                            empty()
                        }
                        None => {
                            let mut disk: Disk = serde_json::from_value(value)
                                .map_err(|e| format!("invalid queue: {e}"))?;
                            if disk.sessions.len() > MAX_SESSIONS {
                                disk.sessions.retain(|id, _| owned(id));
                            }
                            Self::validate(&disk)?;
                            // Ticket 1002 lane 2: a yes is never read from the store.
                            for i in &mut disk.owner {
                                if let Some(OwnerAsk::Outward { yes_at, .. }) = &mut i.owner {
                                    *yes_at = None;
                                }
                            }
                            // V2-1a: version 2 adds nothing the queue keeps; a v1 file is copied once, then
                            // written as 2.
                            if disk.version == 1 {
                                store::keep_v1(&path, &bytes)?;
                                disk.version = store::VERSION as u32;
                            }
                            disk
                        }
                    }
                }
            }
        };
        let mut queue = Self::from_disk(home.into(), disk, foreign_owner);
        queue.record_retired_budget(retired_budget);
        // Old evidence remains visible but cannot authorize input to a new process.
        for state in queue.disk.sessions.values_mut() {
            for item in &mut state.items {
                item.actionable = false;
                item.reconciled = true;
                item.hook_event_id = None;
            }
        }
        // Ticket 1109: a setup ask for a worktree removed while it waited opened the start-up sheet at every start.
        queue.disk.owner.retain(|i| !gone_setup(i));
        let purged_effects = queue.purge_dead_effect_cards().unwrap_or(0);
        if retired_budget > 0 && purged_effects == 0 {
            queue.save()?;
        }
        Ok(queue)
    }

    /// The same drop while the core runs (its auto-clean task calls this every 30 s): a worktree removed by the
    /// auto-clean, `git worktree remove` or `rm` takes its ask with it. A sweep that drops nothing writes nothing.
    pub fn drop_gone_setups(&mut self) -> Result<(), String> {
        self.answer_owner(gone_setup)
    }
    fn validate(disk: &Disk) -> Result<(), String> {
        // `version` is 1 or 2 here: `open` sets any other integer aside and the typed parse refuses the rest.
        if disk.sessions.len() > MAX_SESSIONS || disk.seen.len() > SEEN_MAX {
            return Err("queue limit exceeded".into());
        }
        let mut ids = BTreeSet::new();
        for (id, state) in &disk.sessions {
            if !store::valid_id(id) || state.items.len() > 64 {
                return Err("invalid queue session".into());
            }
            for item in &state.items {
                if item.session_id != *id
                    || !store::valid_id(&item.id)
                    || !ids.insert(&item.id)
                    || item.text.len() > 65536
                    || item.choices.len() > 100
                    || item.scope.len() > 256
                    || item.sources.is_empty()
                    || item.sources.iter().any(|s| {
                        !["hook", "screen", "transcript", "clock", "acp"].contains(&s.as_str())
                    })
                    || item.observed_at > state.attention.last_activity && item.kind != Kind::Stale
                    || item
                        .choices
                        .iter()
                        .any(|c| c.label.len() > 4096 || c.keys.len() > 32)
                {
                    return Err("invalid queue relationship".into());
                }
            }
        }
        if !disk.seen.all_valid() {
            return Err("invalid event identity".into());
        }
        if disk.outbox_domains.len() > crate::outbox::DOMAINS_MAX
            || disk.outbox_domains.iter().any(|d| d.len() > 253)
        {
            return Err("invalid outbox domains".into());
        }
        // v1a-23
        if disk.owner.len() > OWNER_ITEMS
            || disk.owner.iter().any(|i| {
                i.kind != Kind::Owner
                    || i.owner.is_none()
                    || !store::valid_id(&i.id)
                    || !store::valid_id(&i.session_id)
                    || !ids.insert(&i.id)
                    || i.text.len() > OWNER_TEXT
                    || !i.choices.is_empty()
            })
        {
            return Err("invalid owner item".into());
        }
        Ok(())
    }
    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn save(&self) -> Result<(), String> {
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self::validate(&self.disk)?;
        let path = self.home.join("queue.json");
        // The text goes to the file as it is made, not built whole in memory first: the replayed ids alone are up to
        // `SEEN_MAX` rows, written with every real change. Over the limit, or on a failed write, queue.json stays as
        // the last save left it and the caller (`change`) puts the store back.
        let written = if self.foreign_owner.is_empty() {
            store::atomic_write_with(&path, MAX_STORE, |file| {
                serde_json::to_writer(file, &self.disk).map_err(std::io::Error::from)
            })?
        } else {
            let mut value = serde_json::to_value(&self.disk).map_err(|e| e.to_string())?;
            let owner = value
                .as_object_mut()
                .ok_or("queue store is not an object")?
                .entry("owner")
                .or_insert_with(|| Value::Array(vec![]));
            if let Some(owner) = owner.as_array_mut() {
                owner.extend(self.foreign_owner.iter().cloned());
            }
            store::atomic_write_with(&path, MAX_STORE, |file| {
                serde_json::to_writer(file, &value).map_err(std::io::Error::from)
            })?
        };
        written.map_err(|_| "queue store exceeds limit".to_string())
    }
    /// Ticket 1133: writes the replayed ids `change` kept in memory (once, after the startup replay).
    pub fn flush(&self) -> Result<(), String> {
        self.save()
    }
    fn change(&mut self, f: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
        // The copy a refusal goes back to is made without the replayed ids: there are up to `SEEN_MAX` of them, and
        // this runs on every hook event. Only `replay` changes the ids, and it undoes its own change to them when
        // this returns an error.
        let seen = std::mem::take(&mut self.disk.seen);
        let old = self.disk.clone();
        self.disk.seen = seen;
        if let Err(e) = f(self).and_then(|()| {
            // Ticket 1133: a change of the replayed ids alone is not saved. Most hooks (every tool call) change
            // nothing else, and a full rewrite of a 1.6 MB queue.json per hook wrote 137 GB in 2.4 h on 11-23.
            // Safe: the hook keeps a journal file only for an event the core did not answer (one written while a slow
            // answer was waited for is deleted at the ack), startup deletes each file it replayed, and the next real
            // save (or `flush` after startup replay) writes the ids too.
            if !same_except_seen(&self.disk, &old) {
                self.save()
            } else {
                Ok(())
            }
        }) {
            let seen = std::mem::take(&mut self.disk.seen);
            self.disk = old;
            self.disk.seen = seen;
            return Err(e);
        }
        let disk = &self.disk;
        self.graced.retain(|g| {
            disk.sessions
                .values()
                .any(|s| s.items.iter().any(|i| &i.id == g))
        }); // v1a-77
        self.end_orphaned_hooks(&old);
        Ok(())
    }
    /// Ticket 750: forgets the state of every session `keep` refuses (a row that left the registry for good), so the
    /// store stays under its session limit (`validate`).
    pub fn retain_sessions(&mut self, keep: impl Fn(&str) -> bool) -> Result<(), String> {
        self.activity.retain(|id, _| keep(id));
        self.resized.retain(|id, _| keep(id));
        self.compacting.retain(|id, _| keep(id));
        self.live_activity.retain(|id, _| keep(id));
        self.subagents.retain(|id, _| keep(id));
        self.hook_subagents.retain(|id, _| keep(id));
        self.change(|q| {
            q.disk.sessions.retain(|id, _| keep(id));
            Ok(())
        })
    }
    pub fn register(&mut self, id: &str, kind: AgentKind, now: u64) -> Result<(), String> {
        if !store::valid_id(id) {
            return Err("invalid session id".into());
        }
        self.hold_caps.insert(id.into(), HOLD_MS);
        if self.disk.sessions.contains_key(id) {
            return Ok(());
        }
        self.change(|q| {
            q.disk.sessions.insert(
                id.into(),
                State {
                    last_event_at: 0,
                    tasks: BTreeSet::new(),
                    kind,
                    attention: Attention {
                        last_activity: now,
                        ..Attention::default()
                    },
                    items: vec![],
                    transcript_key: String::new(),
                    transcript_offset: 0,
                    transcript_discarding: false,
                    turn: None,
                    finished: BTreeSet::new(),
                    stop_pending: false,
                    stop_at: 0,
                    registered: now,
                    local_command: false,
                    worked: Default::default(),
                    said: Default::default(),
                },
            );
            Ok(())
        })
    }
    /// When `id` was registered (a resumed run keeps the time of the run it continues); 0 when unknown.
    pub fn registered(&self, id: &str) -> u64 {
        self.disk.sessions.get(id).map_or(0, |s| s.registered)
    }
    pub fn prepare_resume(&mut self, old: &str, new: &str) -> Result<(), String> {
        if !store::valid_id(new) || self.disk.sessions.contains_key(new) {
            return Err("invalid resume queue identity".into());
        }
        let mut state = self
            .disk
            .sessions
            .get(old)
            .cloned()
            .ok_or("prior queue session missing")?;
        // A card belongs to the screen or a hook of one process, and a resume starts a new one: a copy could not be
        // answered and would refuse every prompt. The owner's cards are not here (`Disk::owner`).
        state.items.clear();
        state.attention.failed = false;
        state.attention.observer_error = None;
        state.attention.working = false;
        state.attention.waiting = false;
        state.worked = Default::default();
        state.attention.stale = false;
        state.attention.background = 0;
        state.attention.last_activity = now_ms();
        state.last_event_at = 0;
        state.tasks.clear();
        state.stop_pending = false;
        state.said = Default::default();
        state.said.stopped = state.attention.last_activity;
        // shortcut: old mappings count toward store limits; prune them with a coordinated metadata/queue retention operation.
        self.change(|q| {
            q.disk.sessions.insert(new.into(), state);
            q.hold_caps.insert(new.into(), HOLD_MS);
            Ok(())
        })
    }
    pub fn items(&self) -> Vec<Decision> {
        self.disk
            .sessions
            .values()
            .flat_map(|s| s.items.clone())
            .collect()
    }
    /// S9: `items` of one session, without cloning the others'.
    pub fn items_of(&self, id: &str) -> Vec<Decision> {
        self.disk
            .sessions
            .values()
            .flat_map(|s| s.items.iter().filter(|i| i.session_id == id).cloned())
            .collect()
    }
    pub fn attention(&self, id: &str) -> Attention {
        self.disk
            .sessions
            .get(id)
            .map(|s| {
                let mut attention = s.attention.clone();
                attention.last_activity = self
                    .activity
                    .get(id)
                    .copied()
                    .unwrap_or(0)
                    .max(attention.last_activity);
                attention.compacting = self.compacting.get(id).is_some_and(|&(on, _)| on);
                attention.activity = attention
                    .working
                    .then(|| self.live_activity.get(id).map(|a| a.text.clone()))
                    .flatten();
                attention
            })
            .unwrap_or_default()
    }
    pub fn observer_error(&mut self, id: &str, error: Option<String>) -> Result<(), String> {
        if self
            .disk
            .sessions
            .get(id)
            .ok_or("queue session missing")?
            .attention
            .observer_error
            == error
        {
            return Ok(());
        }
        self.change(|q| {
            q.disk
                .sessions
                .get_mut(id)
                .ok_or("queue session missing")?
                .attention
                .observer_error = error;
            Ok(())
        })
    }
    /// Whether the wait that hid the session's permission frame is over (`hook_hidden`). The tick then reads the
    /// screen again at once: the next read would otherwise wait for a second with no event, and the hooks of another
    /// agent's tool calls keep that second from coming.
    pub fn hide_over(&self, id: &str, now: u64) -> bool {
        self.hook_hidden
            .get(id)
            .is_some_and(|since| now.saturating_sub(*since) >= HOOK_EXPECTED_MS)
    }
    /// Earliest future wait among sessions whose permission frame is hidden for an expected hook (`hook_hidden`).
    /// Past-due entries are skipped so a hidden frame on a blocked session never pins the core at `TICK`.
    pub(crate) fn next_hide_deadline(&self, now: u64) -> Option<std::time::Duration> {
        self.hook_hidden
            .values()
            .filter_map(|since| {
                let end = since.saturating_add(HOOK_EXPECTED_MS);
                (end > now).then(|| std::time::Duration::from_millis(end - now))
            })
            .min()
    }
    /// Number of sessions currently holding a hidden permission frame (`hook_hidden`).
    pub(crate) fn hidden_len(&self) -> usize {
        self.hook_hidden.len()
    }
    pub fn activity(&mut self, id: &str, now: u64) -> Result<(), String> {
        let state = self.disk.sessions.get(id).ok_or("queue session missing")?;
        self.activity
            .entry(id.into())
            .and_modify(|at| *at = (*at).max(now))
            .or_insert(now);
        // Keep exact live activity; checkpoint timestamps at most every ACTIVITY_CHECKPOINT_MS.
        if !state.attention.stale
            && now.saturating_sub(state.attention.last_activity) < ACTIVITY_CHECKPOINT_MS
        {
            return Ok(());
        }
        self.change(|q| {
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            s.attention.last_activity = s.attention.last_activity.max(now);
            s.attention.stale = false;
            s.items.retain(|i| i.kind != Kind::Stale);
            Ok(())
        })
    }
    /// Saves each session's exact in-memory activity time over its older checkpoint (a clean exit or restart), so
    /// the next core, which starts with no in-memory times, reads where each session really was.
    pub fn flush_activity(&mut self) -> Result<(), String> {
        let behind: Vec<(String, u64)> = self
            .activity
            .iter()
            .filter(|(id, at)| {
                self.disk
                    .sessions
                    .get(*id)
                    .is_some_and(|s| s.attention.last_activity < **at)
            })
            .map(|(id, at)| (id.clone(), *at))
            .collect();
        if behind.is_empty() {
            return Ok(());
        }
        self.change(|q| {
            for (id, at) in &behind {
                if let Some(s) = q.disk.sessions.get_mut(id) {
                    s.attention.last_activity = *at;
                }
            }
            Ok(())
        })
    }
    /// V2-1b: a reattached session's items (restored, or replayed from the hook journal) are shown and counted but
    /// answerable only after fresh proof, which gives them a new id; an old hook is never answered through.
    pub fn checking(&mut self, id: &str) -> Result<(), String> {
        self.change(|q| {
            if let Some(s) = q.disk.sessions.get_mut(id) {
                for i in &mut s.items {
                    i.actionable = false;
                    i.reconciled = true;
                    i.hook_event_id = None;
                }
            }
            Ok(())
        })
    }
    pub fn close(&mut self, id: &str, failed: bool) -> Result<(), String> {
        self.resized.remove(id);
        self.hook_expected.remove(id);
        self.hook_hidden.remove(id);
        self.compacting.remove(id);
        self.change(|q| {
            if let Some(s) = q.disk.sessions.get_mut(id) {
                worked::cut(s, q.activity.get(id).copied().unwrap_or(0));
                s.attention.failed = failed;
                s.attention.working = false;
                s.attention.waiting = false;
                s.attention.stale = false;
                for i in &mut s.items {
                    i.actionable = false;
                    i.reconciled = true;
                    i.hook_event_id = None;
                }
            }
            Ok(())
        })
    }
    /// The caller proved that the session runs (`sessions/persist.rs`: `clear_false_failed`).
    pub(crate) fn clear_failed(&mut self, id: &str) -> Result<(), String> {
        self.change(|q| {
            if let Some(s) = q.disk.sessions.get_mut(id) {
                s.attention.failed = false;
            }
            Ok(())
        })
    }
    pub fn tick(
        &mut self,
        now: u64,
        threshold: u64,
        live: &BTreeSet<String>,
    ) -> Result<(), String> {
        self.expire_compacting(now);
        self.end_graces(now)?; // v1a-71
        self.end_commands(now, live)?;
        // Ticket 1094: a turn that ended with background work still counted settles once its Stop is HELD_STOP_MS old.
        // The agent is at its prompt by then; a task whose end was lost (or that runs on) no longer holds every send.
        let held: Vec<_> = self
            .disk
            .sessions
            .iter()
            .filter(|(id, s)| {
                live.contains(*id)
                    && s.attention.working
                    && s.stop_pending
                    && now.saturating_sub(s.stop_at) >= HELD_STOP_MS
                    // Review r1 point 3: a turn Claude starts by itself (a task's end with another still running)
                    // sends no prompt; its records and output are activity, and a turn that shows any is not settled.
                    && now.saturating_sub(
                        self.activity
                            .get(*id)
                            .copied()
                            .unwrap_or(0)
                            .max(s.attention.last_activity),
                    ) >= HELD_STOP_MS
                    && !waits(&s.items)
            })
            .map(|(id, _)| id.clone())
            .collect();
        if !held.is_empty() {
            self.change(|q| {
                for id in &held {
                    if let Some(s) = q.disk.sessions.get_mut(id) {
                        Self::finish(s, s.stop_at);
                        worked::set_waiting(s, now);
                    }
                }
                Ok(())
            })?;
        }
        let due: Vec<_> = self
            .disk
            .sessions
            .iter()
            .filter(|(id, s)| {
                // B14 (ticket 991): only a turn in progress can go stale; a shell or an agent at its prompt is idle.
                live.contains(*id)
                    && s.attention.working
                    // A background note keeps the turn from going stale, as before it stopped counting as waiting.
                    && !s.items.iter().any(|i| i.kind != Kind::Stale)
                    && !s.attention.stale
                    && now.saturating_sub(
                        self.activity
                            .get(*id)
                            .copied()
                            .unwrap_or(0)
                            .max(s.attention.last_activity),
                    ) >= threshold
            })
            .map(|(id, _)| id.clone())
            .collect();
        if due.is_empty() {
            return Ok(());
        }
        self.change(|q| {
            for id in due {
                q.upsert(
                    &id,
                    "main",
                    Kind::Stale,
                    "No output or state change".into(),
                    vec![],
                    Evidence {
                        source: "clock",
                        at: now,
                        hook: None,
                    },
                )?;
                q.disk
                    .sessions
                    .get_mut(&id)
                    .ok_or("queue session missing")?
                    .attention
                    .stale = true;
            }
            Ok(())
        })
    }
    pub fn observe(
        &mut self,
        id: &str,
        event: &str,
        payload: &Value,
        source: &str,
        now: u64,
    ) -> Result<(), String> {
        self.change(|q| q.apply(id, event, payload, source, now))?;
        self.note_compacting(id, event, payload, source, now);
        self.note_live_activity(id, event, payload, now);
        self.note_hook_subagent(id, event, payload, source);
        Ok(())
    }
    pub(crate) fn apply(
        &mut self,
        id: &str,
        event: &str,
        p: &Value,
        source: &str,
        now: u64,
    ) -> Result<(), String> {
        let s = self
            .disk
            .sessions
            .get_mut(id)
            .ok_or("queue session missing")?;
        // Seventh look (B S2-1): a transcript record is read some time after it was written (`at`). What was asked
        // after that is not ended by it: of two tool calls in one message, the first's result was read after the
        // second's permission request arrived and took its card, while Claude waited at the prompt for minutes.
        if source == "transcript"
            && matches!(
                event,
                "UserPromptSubmit" | "ToolResult" | "Stop" | "Interrupted"
            )
            && let Some(at) = p["at"].as_u64()
            && s.items.iter().any(|i| asked_after(i, at))
        {
            let (later, earlier) = std::mem::take(&mut s.items)
                .into_iter()
                .partition(|i| asked_after(i, at));
            s.items = earlier;
            let mut undated = p.clone();
            undated["at"] = Value::Null;
            let result = self.apply(id, event, &undated, source, now);
            let s = self
                .disk
                .sessions
                .get_mut(id)
                .ok_or("queue session missing")?;
            s.items.extend(later);
            worked::set_waiting(s, now);
            return result;
        }
        if source == "hook" && !carries_no_turn_state(event, p) {
            if now < s.last_event_at {
                return Ok(());
            }
            s.last_event_at = now;
        }
        s.attention.last_activity = s.attention.last_activity.max(now);
        s.attention.stale = false;
        s.items.retain(|i| i.kind != Kind::Stale);
        let scope = p["agent_id"].as_str().unwrap_or("main");
        // An item a transcript record makes was asked when the record was written, not when it was read: its own
        // result, read in the same batch, is later than it.
        let asked = p["at"]
            .as_u64()
            .filter(|_| source == "transcript")
            .map_or(now, |at| at.min(now));
        match event {
            "UserPromptSubmit" => {
                let turn = p["prompt_id"].as_str().or_else(|| p["turn_id"].as_str());
                if turn.is_some_and(|t| s.finished.contains(t)) {
                    return Ok(());
                }
                // Ticket 1094: a Stop held for background work, then a new prompt: Claude took the prompt at its input
                // box, so the held turn ended. Kept working, the turn never ended for the queue: every later Stop was
                // held again behind a task whose end was never seen.
                if s.stop_pending {
                    Self::finish(s, s.stop_at);
                }
                if let Some(turn) = turn {
                    s.turn = Some(turn.into());
                }
                commands::prompted(s, p, now, asked);
                s.items
                    .retain(|i| i.scope != "main" && !i.scope.starts_with(ASYNC_SCOPE));
            }
            "CommandSubmit" => commands::submitted(s, asked),
            "Assistant" => commands::replied(s, p),
            // Its local answer ends the command's turn as a Stop does (a finished turn: a send that waited for one goes
            // in); a command that went on to a model turn ends at that turn's Stop.
            "CommandDone" if s.local_command => Self::finish(s, asked),
            "Answered" => s.items.retain(|i| !i.scope.starts_with(ASYNC_SCOPE)),
            // Ticket 1054: a Stop from inside a subagent (it carries the subagent's agent_id) ends that subagent, not
            // the session's turn; it is handled as SubagentStop below.
            "Stop" if p["agent_id"].as_str().is_none_or(str::is_empty) => {
                if let Some(turn) = p["turn_id"].as_str().or_else(|| p["prompt_id"].as_str())
                    && (s.finished.contains(turn)
                        || s.turn.as_deref().is_some_and(|active| active != turn))
                {
                    return Ok(());
                }
                let background = if source == "transcript" {
                    s.attention.background
                } else {
                    p["background_tasks"]
                        .as_array()
                        .map(|a| a.iter().filter(|t| t["status"] == "running").count() as u64)
                        .unwrap_or(0)
                };
                if source == "hook"
                    && let Some(tasks) = p["background_tasks"].as_array()
                {
                    s.tasks = tasks
                        .iter()
                        .filter(|t| t["status"] == "running")
                        .filter_map(|t| {
                            t["id"]
                                .as_str()
                                .or_else(|| t["task_id"].as_str())
                                .or_else(|| t["agent_id"].as_str())
                        })
                        .map(str::to_string)
                        .collect();
                }
                s.attention.background = background;
                s.stop_pending = background > 0;
                if background > 0 {
                    s.stop_at = now;
                    self.upsert(
                        id,
                        "background",
                        Kind::Background,
                        "Background task still running".into(),
                        vec![],
                        Evidence {
                            source,
                            at: now,
                            hook: None,
                        },
                    )?;
                } else {
                    Self::finish_said(s, p, source, asked);
                }
            }
            "BackgroundStarted" => {
                if let Some(task) = p["task_id"].as_str() {
                    s.tasks.insert(task.into());
                    s.attention.background = s.tasks.len() as u64;
                }
            }
            "Stop" | "SubagentStop" | "TaskCompleted" => {
                let task = p["task_id"].as_str().unwrap_or(scope);
                s.items.retain(|i| i.scope != task);
                if s.tasks.is_empty() || s.tasks.remove(task) {
                    s.attention.background = s.attention.background.saturating_sub(1);
                }
                if s.stop_pending && s.attention.background == 0 {
                    Self::finish(s, asked);
                }
            }
            "PostToolUse" | "ToolResult" => {
                s.local_command = false; // a tool ran: a command went on to a model turn, which ends at its Stop
                let refused = (p["open"] == false && p["tool_use_id"].is_string())
                    .then(|| async_scope(&p["tool_use_id"]));
                s.items.retain(|i| {
                    (i.scope != scope || i.kind == Kind::Background)
                        && refused.as_deref() != Some(i.scope.as_str())
                });
            }
            "Interrupted" => {
                if let Some(turn) = p["turn_id"].as_str()
                    && (s.finished.contains(turn)
                        || s.turn.as_deref().is_some_and(|active| active != turn))
                {
                    return Ok(());
                }
                Self::finish(s, asked);
            }
            "PermissionRequest" | "Question" => {
                self.hook_hidden.remove(id); // its hook item is the card now
                let question = event == "Question"
                    || QUESTION_TOOLS.contains(&p["tool_name"].as_str().unwrap_or(""));
                let text = p
                    .get("tool_input")
                    .or_else(|| p.get("input"))
                    .unwrap_or(p)
                    .to_string();
                self.upsert(
                    id,
                    &question_scope(p, scope),
                    if question {
                        Kind::Question
                    } else {
                        Kind::Permission
                    },
                    text,
                    async_choices(p),
                    Evidence {
                        source,
                        at: asked,
                        hook: p["nunchiro_event_id"].as_str().map(str::to_string),
                    },
                )?;
                // v1b-32 r2
                if let Some(event) = p["nunchiro_event_id"].as_str() {
                    let sessions = &self.disk.sessions;
                    self.tools.retain(|item, _| {
                        sessions
                            .values()
                            .any(|s| s.items.iter().any(|i| i.id == *item))
                    });
                    self.session_rules
                        .retain(|item, _| self.tools.contains_key(item));
                    if let Some(item) = sessions[id]
                        .items
                        .iter()
                        .find(|i| i.hook_event_id.as_deref() == Some(event))
                    {
                        match p["permission_suggestions"].as_array() {
                            Some(all) if !all.is_empty() => {
                                let tool = p["tool_name"].as_str().unwrap_or("").to_string();
                                let input = p.get("tool_input").cloned().unwrap_or(Value::Null);
                                self.session_rules
                                    .insert(item.id.clone(), (tool, input, all.clone()));
                            }
                            _ => {
                                self.session_rules.remove(&item.id);
                            }
                        }
                    }
                }
                self.stamp_tool(id, p);
            }
            "PreToolUse" if QUESTION_TOOLS.contains(&p["tool_name"].as_str().unwrap_or("")) => {
                self.upsert(
                    id,
                    &question_scope(p, scope),
                    Kind::Question,
                    p["tool_input"].to_string(),
                    async_choices(p),
                    Evidence {
                        source,
                        at: asked,
                        hook: None,
                    },
                )?;
            }
            "PreToolUse" if source == "hook" && s.kind == AgentKind::Claude => {
                self.hook_expected.insert(id.into(), now + HOOK_EXPECTED_MS);
            }
            _ => {}
        }
        let s = self
            .disk
            .sessions
            .get_mut(id)
            .ok_or("queue session missing")?;
        end_view_only(&mut s.items, &self.stacked); // v1b-32 r6
        worked::set_waiting(s, now);
        Ok(())
    }
    /// `at`: when the turn ended, by the event's own time.
    fn finish(s: &mut State, at: u64) {
        s.said.stopped = s.said.stopped.max(at);
        // Stop with background work is not a finished turn; duplicate finish signals are inert.
        if s.attention.working {
            s.attention.completion_seq += 1;
            s.worked.end(s.attention.working_since, at);
        }
        if let Some(turn) = s.turn.take() {
            s.finished.insert(turn);
        }
        s.stop_pending = false;
        s.stop_at = 0;
        s.local_command = false;
        s.tasks.clear();
        s.attention.working = false;
        s.attention.background = 0;
        s.items
            .retain(|i| i.scope != "main" && i.kind != Kind::Background);
    }
    fn upsert(
        &mut self,
        id: &str,
        scope: &str,
        kind: Kind,
        text: String,
        choices: Vec<Choice>,
        evidence: Evidence<'_>,
    ) -> Result<(), String> {
        let (source, now, hook) = (evidence.source, evidence.at, evidence.hook);
        // v1b-12: hook events still waiting for an answer (a window holds the lease; at most 1.4 s each).
        let live: BTreeSet<String> = self
            .hook_until
            .iter()
            .filter(|(_, until)| **until > now)
            .map(|(event, _)| event.clone())
            .collect();
        // v1b-32 r4: marks are pruned against the items of every session; another session's event never clears one.
        let sessions = &self.disk.sessions;
        self.stacked.retain(|i| {
            sessions
                .values()
                .any(|s| s.items.iter().any(|item| item.id == *i))
        });
        let s = self
            .disk
            .sessions
            .get_mut(id)
            .ok_or("queue session missing")?;
        let stacked = &mut self.stacked;
        let tools = &self.tools; // v1b-32 r2
        if text.len() > 65536 || scope.len() > 256 {
            return Err("decision exceeds limit".into());
        }
        // v1b-32: while the screen cannot prove which request a frame shows (a contended session, or an unprovable
        // hook item), the held items keep their cards untouched and a frame gets its own screen card (view-only or
        // Esc-only, r5) only when it provably shows none of their requests (`other_prompt`); any other frame ends
        // that card.
        if source == "screen" && holds(&s.items, stacked) {
            if kind == Kind::Background {
                return Ok(());
            }
            let held: Vec<(Option<&str>, &str)> = s
                .items
                .iter()
                .filter(|i| !i.reconciled && i.sources.contains("hook"))
                .map(|i| (tools.get(&i.id).map(String::as_str), i.text.as_str()))
                .collect();
            // v1b-32 r5 (scope cut after security reviews r1-r4): the queue cannot know every request still pending
            // (a stacked, answered or scope-cleared item loses its request), so `other_prompt` only decides whether
            // the frame shows as a card, never what it may answer: a dialog card answers only with Esc, any other
            // is view-only (not actionable: nothing to send, its answer writes nothing).
            let proven = other_prompt(s.kind, &kind, &text, &held);
            let esc = kind == Kind::Dialog;
            let choices = if esc { choices } else { vec![] };
            let shown = esc.then(|| text.clone());
            let card = s.items.iter().position(|i| {
                !i.sources.contains("hook")
                    && i.sources.contains("screen")
                    && !matches!(i.kind, Kind::Stale | Kind::Background)
            });
            match (proven, card) {
                (false, Some(at)) => {
                    s.items.remove(at);
                }
                (false, None) => {}
                (true, Some(at)) => {
                    let item = &mut s.items[at];
                    if item.kind != kind || item.text != text || item.actionable != esc {
                        item.id = store::new_id()?;
                        item.kind = kind;
                        item.text = text;
                        item.screen_text = shown;
                        item.observed_at = now;
                    }
                    item.choices = choices;
                    item.actionable = esc;
                    item.reconciled = false;
                }
                (true, None) => {
                    if s.items.len() >= 64 {
                        return Err("too many pending decisions".into());
                    }
                    s.items.push(Decision {
                        id: store::new_id()?,
                        session_id: id.into(),
                        scope: scope.into(),
                        kind,
                        text,
                        choices,
                        sources: BTreeSet::from([source.into()]),
                        observed_at: now,
                        actionable: esc,
                        reconciled: false,
                        hook_event_id: None,
                        screen_text: shown,
                        owner: None,
                        risky: true,
                        deny_note: false,
                        allow_always: None,
                        allow_scope: None,
                        tool: None,
                        outward: None,
                        after_reading: None,
                        terminal_only: false,
                    });
                }
            }
            worked::set_waiting(s, now);
            return Ok(());
        }
        // v1b-32 r6: a view-only card is never continued, upgraded or re-keyed: past the hold it goes.
        s.items.retain(|i| !view_only(i));
        let screen_text = (source == "screen").then(|| text.clone());
        let agent = s.kind; // v1b-27
        if let Some(item) = s
            .items
            .iter_mut()
            .find(|i| i.scope == scope && i.kind != Kind::Stale)
        {
            // v1b-12 (security-reviewed): an agent draws its prompt in several frames, some reading as another kind
            // mid-draw. A hook-backed item keeps its id, kind and text (the hook's request) only for frames that show
            // that request in the prompt region (`own_request`); those become what a late answer is checked against.
            // While its hook still waits, other frames are ignored (the hook answers for its own request); after
            // that, any other frame ends the item as before, so a replaced prompt can never inherit this card.
            // Question card id: a question's hook item had no such rule, so the first frame of its own dialog gave the
            // card a second id a moment after the hook's. `own_frame` pairs a Claude question with the frames of its
            // dialog (`question_redrawn`); a permission is matched by `own_request` as before.
            let mut other = false;
            if source == "screen" && !item.reconciled && item.sources.contains("hook") {
                if own_frame(agent, &kind, &text, &choices, item) {
                    item.sources.insert(source.into());
                    item.choices = choices;
                    item.screen_text = screen_text;
                    worked::set_waiting(s, now);
                    return Ok(());
                }
                if item
                    .hook_event_id
                    .as_ref()
                    .is_some_and(|e| live.contains(e))
                {
                    return Ok(());
                }
                // Look C N5, Home look S2-8 (11-17): while the hook's tool call waits (no tool result, no answer),
                // a permission frame the screen cannot match is its prompt redrawn (a narrower terminal wraps it),
                // not a new request: the hook's card stays and makes no screen card. Its screen answer stays the last
                // matched frame, which the answer checks against what is on screen now.
                if kind == Kind::Permission
                    && item.kind == Kind::Permission
                    && redrawn(&text, &item.text)
                {
                    return Ok(());
                }
                other = true;
            }
            // v1b-12: a permission hook landing on a screen-only item that shows some other prompt starts a new
            // item: it never inherits that prompt's screen (what a late answer would type into).
            let foreign = source != "screen"
                && kind == Kind::Permission
                && item.hook_event_id.is_none()
                && item
                    .screen_text
                    .as_ref()
                    .is_some_and(|t| !own_request(agent, t, &text));
            let stacks = kind == Kind::Permission
                && item.kind == Kind::Permission
                && hook.is_some()
                && item.hook_event_id.is_some()
                && hook != item.hook_event_id;
            if item.reconciled
                || other
                || foreign
                || another_request(source, &kind, &text, item) // Question card id
                || (source == "screen" && item.screen_text.as_ref().is_some_and(|old| *old != text))
                || (source == "screen" && item.kind != kind)
                || (hook.is_some() && item.hook_event_id.is_some() && hook != item.hook_event_id)
            {
                hooks::reset_replaced_item(item, agent, source, &kind, &text, now)?;
                if stacks {
                    stacked.insert(item.id.clone()); // v1b-30
                }
            }
            item.sources.insert(source.into());
            item.actionable = true;
            item.reconciled = false;
            if source != "screen" || item.text.is_empty() {
                item.text = text;
                item.kind = kind;
            }
            if !choices.is_empty() {
                item.choices = choices;
            }
            if hook.is_some() {
                item.hook_event_id = hook;
            }
        } else {
            if s.items.len() >= 64 {
                return Err("too many pending decisions".into());
            }
            s.items.push(Decision {
                id: store::new_id()?,
                session_id: id.into(),
                scope: scope.into(),
                kind,
                text,
                choices,
                sources: BTreeSet::from([source.into()]),
                observed_at: now,
                actionable: true,
                reconciled: false,
                hook_event_id: hook,
                screen_text: None,
                owner: None,
                risky: true,
                deny_note: false,
                allow_always: None,
                allow_scope: None,
                tool: None,
                outward: None,
                after_reading: None,
                terminal_only: false,
            });
        }
        if let Some(text) = screen_text
            && let Some(item) = s
                .items
                .iter_mut()
                .find(|i| i.scope == scope && i.kind != Kind::Stale)
        {
            item.screen_text = Some(text);
        }
        // v1b-30: a second pending hook permission takes the screen from every hook item of the session.
        if contended(&s.items, stacked) {
            for item in s
                .items
                .iter_mut()
                .filter(|i| i.kind == Kind::Permission && i.hook_event_id.is_some())
            {
                item.screen_text = None;
            }
        }
        worked::set_waiting(s, now);
        Ok(())
    }
    pub fn replay(&mut self, event: &journal::Event) -> Result<(), String> {
        if self.disk.seen.contains_key(&event.event_id) {
            return Ok(());
        }
        // Ticket 1094 (review r1 point 2): a prompt journaled long ago (a hook no core took, replayed at the next
        // start) says nothing about now; its Stop may never have been journaled, and replayed it set an idle seat
        // working for hours. Only the session's own evidence (its transcript, read from the saved cursor) starts a turn.
        let stale = matches!(event.event.as_str(), "UserPromptSubmit" | "PreCompact")
            && now_ms().saturating_sub(event.created) >= REPLAY_PROMPT_STALE_MS;
        // `change` keeps no copy of the ids to go back to, so the ids this pass drops are kept here until it has held.
        let mut dropped: Vec<(SeenKey, u64)> = vec![];
        let result = self.change(|q| {
            q.forget_ended(&mut dropped);
            q.disk.seen.drop_where(
                |at| event.created.saturating_sub(at) > journal::MAX_AGE_MS,
                &mut dropped,
            );
            // Ticket 1094: a full set refused every hook from then on (a day of tool calls from a few busy seats fills
            // 32768 ids), and no Stop reached the queue. The oldest quarter goes instead: an id is needed only while its
            // journal file may still be replayed, and the journal holds at most `journal::MAX_EVENTS` files.
            if q.disk.seen.len() >= SEEN_MAX {
                let mut ages: Vec<u64> = q.disk.seen.values().copied().collect();
                ages.sort_unstable();
                let cut = ages[SEEN_MAX / 4];
                q.disk.seen.drop_where(|at| at <= cut, &mut dropped);
            }
            if !stale {
                q.apply(
                    &event.session_id,
                    &event.event,
                    &event.payload,
                    "hook",
                    event.created,
                )?;
            }
            q.disk.seen.insert(&event.event_id, event.created);
            Ok(())
        });
        if result.is_err() {
            // Refused, or its save failed: `change` put the store back, and the ids go back to what they were too.
            // The hook is not acknowledged, so its journal file stays and the next replay of it (the hook's retry, or
            // the next start) finds its id unseen and applies it then.
            self.disk.seen.remove(&event.event_id);
            self.disk.seen.extend(dropped);
        } else if !stale {
            self.note_compacting(
                &event.session_id,
                &event.event,
                &event.payload,
                "hook",
                event.created,
            );
        }
        result
    }
    pub fn transcript_cursor(&self, id: &str) -> (String, u64) {
        self.disk
            .sessions
            .get(id)
            .map(|s| (s.transcript_key.clone(), s.transcript_offset))
            .unwrap_or_default()
    }
    pub fn transcript_discarding(&self, id: &str) -> bool {
        self.disk
            .sessions
            .get(id)
            .is_some_and(|s| s.transcript_discarding)
    }
    pub fn transcript(
        &mut self,
        id: &str,
        key: String,
        end: u64,
        records: &[Value],
        now: u64,
    ) -> Result<(), String> {
        self.transcript_batch(
            id,
            crate::waiting::transcript::Batch {
                key,
                end,
                records: records.to_vec(),
                skipped: 0,
                discarding: false,
            },
            now,
        )
    }
    pub fn transcript_batch(
        &mut self,
        id: &str,
        batch: crate::waiting::transcript::Batch,
        now: u64,
    ) -> Result<(), String> {
        self.apply_transcript_batch(id, batch, now)
    }
    /// V2-4a: a request an ACP agent made of a person (`session/request_permission`, an elicitation), one item each,
    /// whether or not a prompt is in flight; its id is the answer's key. Scope `acp`, so a turn's end never drops it.
    /// The request's own marks (`tool`, `outward`) stay on the stored item, so a restart keeps them (U3, K1).
    pub fn acp_ask_with(
        &mut self,
        id: &str,
        kind: Kind,
        text: String,
        (tool, outward): (Option<String>, Option<String>),
    ) -> Result<String, String> {
        let item = store::new_id()?;
        let now = now_ms();
        let key = item.clone();
        self.change(|q| {
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            if s.items.len() >= 64 {
                return Err("too many waiting items".into());
            }
            s.attention.last_activity = s.attention.last_activity.max(now);
            s.attention.stale = false;
            s.items.retain(|i| i.kind != Kind::Stale);
            s.items.push(Decision {
                id: key,
                session_id: id.into(),
                scope: "acp".into(),
                kind,
                text,
                choices: vec![],
                sources: BTreeSet::from(["acp".into()]),
                observed_at: now,
                actionable: true,
                reconciled: false,
                hook_event_id: None,
                screen_text: None,
                owner: None,
                risky: true,
                deny_note: false,
                allow_always: None,
                allow_scope: None,
                tool,
                outward,
                after_reading: None,
                terminal_only: false,
            });
            worked::set_waiting(s, now);
            Ok(())
        })?;
        Ok(item)
    }
    /// V2-4a: an ACP turn started (`working`) or is done (the prompt answered and none of its requests open).
    pub fn acp_turn(&mut self, id: &str, working: bool) -> Result<(), String> {
        let now = now_ms();
        self.change(|q| {
            let s = q.disk.sessions.get_mut(id).ok_or("queue session missing")?;
            s.attention.last_activity = s.attention.last_activity.max(now);
            s.attention.stale = false;
            s.items.retain(|i| i.kind != Kind::Stale);
            if working {
                if !s.attention.working {
                    s.attention.working_since = now;
                }
                s.attention.working = true;
            } else {
                Self::finish(s, now);
            }
            worked::set_waiting(s, now);
            Ok(())
        })
    }
    pub fn decision(&self, id: &str) -> Result<Decision, String> {
        self.items()
            .into_iter()
            .find(|i| i.id == id)
            .ok_or_else(|| "decision not found".into())
    }
    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.change(|q| {
            for s in q.disk.sessions.values_mut() {
                s.items.retain(|i| i.id != id);
                end_view_only(&mut s.items, &q.stacked); // v1b-32 r6
                worked::set_waiting(s, now_ms());
            }
            Ok(())
        })
    }
}
/// How long after Claude's PreToolUse hook its PermissionRequest hook is expected (`hook_expected`), and the most a
/// permission frame stays hidden from its first hidden read (`hook_hidden`).
// shortcut: a fixed wait, measured on the trial agent only. Long enough for a hook a busy Mac starts 3.5 s late; with
// the tick's re-read when it ends (`hide_over`), short enough that a dialog with no hook is a card within the 5 s the
// accuracy trial allows. A hook later than this still makes a second card when the screen cannot prove the request.
const HOOK_EXPECTED_MS: u64 = 4000;

/// v1b-30: more than one hook permission pending in this session: the screen shows one prompt while the card may
/// show another request (each hook still answers for its own request).
/// Look 1117 v12 N12-S2-4: only an ask makes a session wait; a stale flag or a background note is a row state (a lead
/// running its own `sleep` in the background read "waiting" and "needs you" with Decisions empty).
/// Look v33 S3-3: an item `close` (or a restart) set aside is evidence only: a failed session whose next queue change
/// counted its old dialog read "waiting" (orange) under "Session ended unexpectedly".
fn waits(items: &[Decision]) -> bool {
    items
        .iter()
        .any(|i| !i.reconciled && !matches!(i.kind, Kind::Stale | Kind::Background))
}
fn contended(items: &[Decision], stacked: &BTreeSet<String>) -> bool {
    let hooked: Vec<&Decision> = items
        .iter()
        .filter(|i| i.kind == Kind::Permission && i.hook_event_id.is_some())
        .collect();
    hooked.len() > 1 || hooked.iter().any(|i| stacked.contains(&i.id))
}

/// Whether `item` was asked after a transcript record written at `at` (epoch ms).
fn asked_after(item: &Decision, at: u64) -> bool {
    item.kind != Kind::Stale && item.observed_at > at
}

/// v1b-32: whether the session holds a hook item the screen cannot prove frames against (contended, or unprovable).
fn holds(items: &[Decision], stacked: &BTreeSet<String>) -> bool {
    contended(items, stacked)
        || items
            .iter()
            .any(|i| !i.reconciled && i.sources.contains("hook") && unprovable(&i.text))
}

/// v1a-71: a screen-only item that can keep its id through a resize redraw: actionable, unreconciled and never
/// hook-backed (a hook item keeps its id through `own_request`).
/// Question card id: a question stays one after its hook item took its dialog's frame (`question_redrawn`, which
/// proves no frame of another width), as it was while that frame re-filed it as a screen-only item.
fn redrawable(i: &Decision) -> bool {
    matches!(i.kind, Kind::Permission | Kind::Question | Kind::Dialog)
        && i.actionable
        && !i.reconciled
        && i.sources.contains("screen")
        && (i.kind == Kind::Question || !i.sources.contains("hook") && i.hook_event_id.is_none())
        && i.screen_text.is_some()
}

fn in_grace(at: u64, now: u64) -> bool {
    now.checked_sub(at).is_some_and(|d| d <= RESIZE_GRACE_MS) // a mark from the future (clock moved back) is over
}

/// v1a-71: two screen texts of one prompt at different widths. Only layout may differ: where lines break, and the
/// whitespace and box-drawing glyphs (U+2500-257F) at line ends (rules, box sides, indents). Inside a line every
/// character counts, spaces included (security review r1: `./build/` vs `./build /`); case is kept.
fn same_prompt(old: &str, new: &str) -> bool {
    let words = |t: &str| {
        t.lines()
            .map(|l| {
                l.trim_matches(|c: char| {
                    c.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&c)
                })
            })
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    words(old) == words(new)
}

/// v1b-32 r5: a screen card made beside a held item that can send nothing (a restored item is reconciled instead).
fn view_only(i: &Decision) -> bool {
    !i.actionable && !i.reconciled && i.hook_event_id.is_none() && !i.sources.contains("hook")
}

/// v1b-32 r6: view-only cards exist only while the session holds; once it does not, they go.
fn end_view_only(items: &mut Vec<Decision>, stacked: &BTreeSet<String>) {
    if !holds(items, stacked) {
        items.retain(|i| !view_only(i));
    }
}

// v1a-23: owner items in the store.
#[cfg(test)]
mod owner_tests;
#[cfg(test)]
mod turn_ends;
#[cfg(test)]
mod view_tests;

#[cfg(test)]
mod order_tests;
#[cfg(test)]
mod question_id_tests;
#[cfg(test)]
mod resize_tests;

#[cfg(test)]
mod type_something_tests;

#[cfg(test)]
mod activity_tests;

#[cfg(test)]
mod retired_tests;
