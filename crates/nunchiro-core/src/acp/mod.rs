//! ACP agents (Agent Client Protocol v1 over stdio), declared in `agents.toml` and launched only at the content
//! a human approved. Requests become decision queue items; the chat comes from `session/update`.
pub(crate) mod add;
mod antigravity;

pub(crate) mod antigravity_runtime;
mod client;
#[cfg(test)]
pub(crate) use client::terminal_seal::INJECT_ON_ALL_PIDS;
pub mod config;
mod home_hands;
pub(crate) mod isolation;
mod known;
pub(crate) use known::is_known_service;
#[cfg(test)]
use known::parse_known_toml;
use known::{KnownEntry, known};
pub mod mcp;
pub(crate) mod modes;
mod options;
pub(crate) use modes::supports_skip_permissions_for_name;
pub(crate) use options::reported;
use options::{EFFORTS_FILE, InEffect, MODELS_FILE, ModelOption, remember_options, remembered};
mod outside;
pub mod probe;
pub(crate) use outside::runs_of;
use outside::{call_reads, terminal_reads};
mod steer;
pub(crate) use steer::StopPhase;
mod switch;
pub(crate) mod turn;

use crate::{
    api::{Reply, Response, Session},
    queue::{self, Queue},
};
use client::{Client, Event};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

/// What the add steps show for a listed agent: how to install it, how it signs in, what it costs. From this bundled table
/// only; the window types the install command into a terminal tab and never runs it.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Setup {
    /// The package-manager form, as an argv.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub install: Vec<String>,
    /// The vendor's one-line installer, when it is the only documented way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_script: Option<String>,
    /// The agent's own sign-in command for the terminal fallback.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_in: Vec<String>,
    /// The service named in "With your {account} account".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// free_plan, free_limited, free_models, own_model, paid_plan, paid_key or unknown.
    #[serde(default = "unknown_cost")]
    pub cost: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing_url: Option<String>,
    /// The day the cost line was read on the vendor's page (YYYY-MM-DD).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<String>,
}
fn unknown_cost() -> String {
    "unknown".into()
}
/// Display names by entry name, as the last listing read them.
// ponytail: `label_of`'s callers in sessions.rs hold no home to read agents.toml with, and every window start lists the
// agents first; a start before any listing shows the known label. Pass `home` to `label_of` when sessions.rs is open for it.
static DISPLAY: std::sync::Mutex<BTreeMap<String, String>> = std::sync::Mutex::new(BTreeMap::new());
/// The name the window shows for an agent: its display name, else the known list's label, else the name.
pub(crate) fn label_of(name: &str) -> String {
    match DISPLAY.lock() {
        Ok(names) => label_from(&names, name),
        Err(_) => label_from(&BTreeMap::new(), name),
    }
}
fn label_from(names: &BTreeMap<String, String>, name: &str) -> String {
    names.get(name).cloned().unwrap_or_else(|| {
        known()
            .iter()
            .find(|k| k.name() == name)
            .map_or_else(|| name.to_string(), |k| k.label().to_string())
    })
}
fn display_names(entries: &[config::Entry]) -> BTreeMap<String, String> {
    entries
        .iter()
        .filter_map(|e| Some((e.name.clone(), e.display.clone()?)))
        .collect()
}

/// Ticket 358: one model an agent reported in its Session Config Options; `value` goes back to it exactly as it came.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AcpModel {
    pub value: String,
    pub label: String,
}

/// One row of Settings > Agents' ACP table.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AcpRow {
    pub name: String,
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<String>,
    /// `known` (the bundled list; an `agents.toml` entry of the same name supplies its content), `service` (the same, an
    /// API key service) or `custom`.
    pub source: String,
    /// Per name in `env`: whether the core has a value to pass. Never the value.
    #[serde(default)]
    pub env_set: BTreeMap<String, bool>,
    /// False: a terminal-only CLI (no chat view or waiting detection).
    pub acp: bool,
    pub found_path: Option<String>,
    pub version: Option<String>,
    pub install_url: Option<String>,
    pub state: Option<crate::approval::State>,
    pub hash: Option<String>,
    pub refused: Option<String>,
    /// Ticket 358: the owner's name for this entry, when one is set (`label` already shows it).
    #[serde(default)]
    pub display: Option<String>,
    /// The tool's https pages, from `known.toml` only: never from the agent or `agents.toml`.
    #[serde(default)]
    pub docs_url: Option<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    /// What 진단 복사 copies (`diagnostics`). Never a variable's value.
    #[serde(default)]
    pub diagnostics: String,
    /// Ticket 358: the models this agent last reported; empty: it reported none, or never ran.
    #[serde(default)]
    pub models: Vec<AcpModel>,
    /// Ticket 994: the thinking levels it last reported, lowest first as it listed them; empty: it has none.
    #[serde(default)]
    pub efforts: Vec<AcpModel>,
    /// A listed agent's add steps (none for a custom entry).
    #[serde(default)]
    pub setup: Option<Setup>,
}

/// The first dotted number in a `--version` output: the rest of that output is the program's own text.
fn version_number(text: &str) -> Option<&str> {
    text.split(|c: char| !c.is_ascii_digit() && c != '.')
        .find(|t| t.contains('.') && t.split('.').all(|part| !part.is_empty()))
}

/// The text a failed row copies, built field by field from an allowlist: the entry's name, its state and failure as fixed
/// words, the version number, the found path, and each variable's name with set or unset. `logs::redact` only knows
/// registered tokens, so it is the second layer here; what keeps a value out is that no argument, display name, check
/// error or program output is ever a field.
fn diagnostics(row: &AcpRow) -> String {
    use crate::approval::State;
    let failure = if row.refused.is_some() {
        "refused"
    } else if row.source == "service" && row.command.is_empty() {
        "none"
    } else if row.found_path.is_none() {
        "command not found"
    } else if row.env_set.values().any(|set| !set) {
        "variable missing"
    } else {
        "none"
    };
    let state = match row.state {
        Some(State::Approved) => "approved",
        Some(State::Unapproved) => "unapproved",
        Some(State::Changed) => "changed",
        None => "not added",
    };
    let version = row.version.as_deref().and_then(version_number);
    let head = format!(
        "name: {}\nstate: {state}\nfailure: {failure}\nversion: {}\npath: {}\n",
        row.name,
        version.unwrap_or("unknown"),
        row.found_path.as_deref().unwrap_or("none"),
    );
    let mut text = String::from_utf8_lossy(&crate::logs::redact(head.as_bytes())).into_owned();
    // After `redact`, which masks whatever follows a `SECRET:` or `KEY:`: here that is only the fixed word this text exists
    // to show, after a name `config::validate` holds to letters, digits and `_`.
    for name in &row.env {
        let set = row.env_set.get(name).copied().unwrap_or(false);
        text.push_str(&format!("{name}: {}\n", if set { "set" } else { "unset" }));
    }
    text
}

/// `command` as an executable file: a path as it is, a bare name in the first absolute PATH entry holding it.
pub(crate) fn found(command: &str) -> Option<PathBuf> {
    if command.contains('/') {
        let path = PathBuf::from(command);
        return std::fs::metadata(&path)
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .then_some(path);
    }
    crate::firstrun::on_path(command)
}

/// The known rows (an `agents.toml` entry of the same name takes their command, args and env), then every other
/// `agents.toml` entry as a custom row. Each row's `--version` runs on its own thread (3 s at most).
pub(crate) fn rows(home: &Path) -> Result<Vec<AcpRow>, String> {
    let entries = config::load(home)?;
    if let Ok(mut names) = DISPLAY.lock() {
        *names = display_names(&entries);
    }
    let mut rows: Vec<AcpRow> = known()
        .iter()
        .map(|k| {
            let entry = entries.iter().find(|e| e.name == k.name());
            let display = entry.and_then(|e| e.display.clone());
            let (default_cmd, default_args, default_env, acp) = match k {
                KnownEntry::Agent(a) => (a.command.clone(), a.args.clone(), a.env.clone(), a.acp),
                KnownEntry::Service(_) => (String::new(), vec![], vec![], entry.is_some()),
            };
            AcpRow {
                name: k.name().to_string(),
                label: display.clone().unwrap_or_else(|| k.label().to_string()),
                display,
                docs_url: k.docs_url().map(str::to_string),
                source_url: k.source_url().map(str::to_string),
                diagnostics: String::new(),
                command: entry.map_or(default_cmd, |e| e.command.clone()),
                args: entry.map_or(default_args, |e| e.args.clone()),
                env: entry.map_or(default_env, |e| e.env.clone()),
                source: if k.is_service() { "service" } else { "known" }.into(),
                env_set: BTreeMap::new(),
                acp,
                found_path: None,
                version: None,
                install_url: Some(k.install_url().to_string()),
                state: None,
                hash: None,
                refused: None,
                models: vec![],
                efforts: vec![],
                setup: Some(k.setup().clone()),
            }
        })
        .collect();
    for e in &entries {
        if !rows.iter().any(|r| r.name == e.name) {
            rows.push(AcpRow {
                name: e.name.clone(),
                label: e.display.clone().unwrap_or_else(|| e.name.clone()),
                display: e.display.clone(),
                docs_url: None,
                source_url: None,
                diagnostics: String::new(),
                command: e.command.clone(),
                args: e.args.clone(),
                env: e.env.clone(),
                source: "custom".into(),
                env_set: BTreeMap::new(),
                acp: true,
                found_path: None,
                version: None,
                install_url: None,
                state: None,
                hash: None,
                refused: None,
                models: vec![],
                efforts: vec![],
                setup: None,
            });
        }
    }
    let (mut models, mut efforts) = (
        remembered(home, MODELS_FILE),
        remembered(home, EFFORTS_FILE),
    );
    for row in &mut rows {
        row.models = models.remove(&row.name).unwrap_or_default();
        row.efforts = efforts.remove(&row.name).unwrap_or_default();
    }
    std::thread::scope(|scope| {
        for row in rows.iter_mut() {
            let listed = entries.iter().any(|e| e.name == row.name);
            scope.spawn(move || {
                row.env_set = client::env_set(&row.env);
                let path = (!row.command.is_empty())
                    .then(|| found(&row.command))
                    .flatten();
                if listed && let Ok(view) = crate::approval::agent_status(home, &row.name) {
                    row.state = Some(view.state);
                    row.hash = Some(view.hash);
                    row.refused = view.refused;
                }
                // `--version` runs a binary: only the bundled list's own command on the PATH, or an entry a human
                // approved. A command named by an unapproved or changed `agents.toml` entry is never run for a listing
                // (the sheet's check, which the user starts, shows its version).
                let may_run = (!listed || row.state == Some(crate::approval::State::Approved))
                    && antigravity_runtime::verify_command(home, &row.command).is_ok();
                row.version = path.as_deref().filter(|_| may_run).and_then(|p| {
                    antigravity_runtime::row_version(home, &row.command, p)
                        .unwrap_or_else(|| crate::firstrun::version(p))
                });
                row.found_path = path.map(|p| p.display().to_string());
                row.diagnostics = diagnostics(row);
            });
        }
    });
    Ok(rows)
}

/// The owner's setup requests (Settings > Agents), run off the registry lock; `check_agent` refused every session
/// caller before they get here.
pub(crate) fn setup(
    home: &Path,
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    request: crate::api::Request,
) -> Response {
    use crate::api::Request;
    let listing = || {
        Ok(Reply::AcpAgents {
            terminal: crate::firstrun::detect_all(),
            acp: rows(home)?,
            file: home.join("agents.toml"),
            turns: turn::turns(home),
        })
    };
    match request {
        Request::AcpAgents => listing(),
        // ponytail: an empty command means "remove this name", so removing needs no new op in the owner-only allowlists
        // (api.rs, server.rs, sessions.rs, http); give it its own `Request` when those files are next open for this.
        Request::AcpAgentAdd { entry } if entry.command.is_empty() => {
            add::remove(registry, home, &entry.name)?;
            listing()
        }
        Request::AcpAgentCheck { entry, confirmed } => {
            if entry.command.is_empty() && is_known_service(&entry.name) {
                return Err("cannot launch a service provider directly as an ACP binary".into());
            }
            // An entry that is in agents.toml (which an agent may edit) and not approved as it stands runs only on the
            // owner's explicit click; one the owner typed in the sheet, or a bundled one not in the file, is not that.
            // A file that will not load is not "entry absent": nothing is checked until it is fixed.
            let in_file = config::load(home)
                .map_err(|e| format!("{e}; fix agents.toml, then run the check again"))?
                .iter()
                .any(|e| e.same_content(&entry));
            let approved = crate::approval::agent_status(home, &entry.name)
                .is_ok_and(|v| v.state == crate::approval::State::Approved);
            if in_file && !approved && !confirmed {
                // The request carries no origin, so a typed entry equal to a file entry gets this same refusal.
                return Err(
                    "this entry is identical to one in agents.toml and is not approved: press Run check on its row in Settings > Providers (an entry you typed here that matches the file counts as that entry)".into(),
                );
            }
            let mut check = probe::check(home, &entry)?;
            check.sign_in = add::live(&entry.name);
            Ok(Reply::AcpCheck(check))
        }
        Request::AcpAgentAdd { entry } => add::add(home, entry),
        Request::AcpAgentLogin { name, project } => {
            add::login(registry, stopping, home, &name, &project, vec![])
        }
        Request::AcpAgentSignIn {
            name,
            method,
            project,
        } => add::sign_in(registry, stopping, home, &name, &method, project.as_deref()),
        Request::AcpAgentSignInState { attempt, callback } => {
            add::state(&attempt, callback.as_deref())
        }
        Request::AcpAgentSignInCancel { attempt } => add::cancel(&attempt),
        Request::AcpAgentSignOut { name } => add::sign_out(home, &name),
        Request::AcpAgentTry { name, cancel } => turn::try_turn(home, &name, cancel, stopping),
        _ => Err("not an agent setup request".into()),
    }
}

/// One chat event's JSON at most; a bigger one is cut and marked `truncated`.
const EVENT_MAX: usize = 64 * 1024;
/// One session's chat in memory at most (bytes, events); past either, the oldest events go.
// shortcut: an ACP chat lives in memory only and keeps its newest FEED_BYTES; persist it when ended ACP runs need
// their chat.
const FEED_BYTES: usize = 8 * 1024 * 1024;
const FEED_EVENTS: usize = 50_000;
/// One `agent read` reply at most, as a JSONL transcript read's (`delivery::TranscriptRead`).
const READ_MAX: usize = 1024 * 1024;
/// How long an exited agent's last messages may take to arrive through the reader.
const EXIT_GRACE: std::time::Duration = std::time::Duration::from_millis(200);
/// The most the drain of an exited agent may take: a child it left that keeps writing never makes a pass quiet.
const EXIT_TOTAL: std::time::Duration = std::time::Duration::from_secs(2);

/// The exited agent's drain is over: a quiet pass after EXIT_GRACE, or EXIT_TOTAL since it was first seen exited.
fn drain_over(since: std::time::Instant, quiet: bool) -> bool {
    let elapsed = since.elapsed();
    elapsed >= EXIT_TOTAL || (quiet && elapsed >= EXIT_GRACE)
}

/// An ACP session's chat: the newest events, bounded in bytes. Cursors count every event ever pushed, so a window's
/// `after` stays valid while old events go; `skipped` says how many went.
#[derive(Default)]
struct Feed {
    events: VecDeque<(crate::chat::Event, usize)>,
    bytes: usize,
    dropped: u64,
}
impl Feed {
    fn end(&self) -> u64 {
        self.dropped + self.events.len() as u64
    }
    fn push(&mut self, data: Value) {
        let data = cut(data);
        let size = data.to_string().len();
        let cursor = self.end() + 1;
        self.events.push_back((
            crate::chat::Event {
                schema_version: 1,
                cursor,
                data,
            },
            size,
        ));
        self.bytes += size;
        while self.bytes > FEED_BYTES || self.events.len() > FEED_EVENTS {
            let Some((_, size)) = self.events.pop_front() else {
                break;
            };
            self.bytes -= size;
            self.dropped += 1;
        }
        // An ACP agent's chat is its output: windows keep their fast cadence and send it now.
        crate::pty::notify_output();
    }
    fn page_of(&self, from: u64, to: u64, older: bool) -> crate::chat::Page {
        crate::chat::Page {
            generation: 0,
            schema_version: 1,
            banner: None,
            no_transcript: None,
            skipped: self.dropped,
            events: self
                .events
                .iter()
                .filter(|(e, _)| e.cursor > from && e.cursor <= to)
                .map(|(e, _)| e.clone())
                .collect(),
            before: (older && from > self.dropped).then_some(from + 1),
            end: self.end(),
        }
    }
    /// Events after `after`, at most 200 (from the oldest kept when `after` went already).
    fn since(&self, after: u64) -> Result<crate::chat::Page, String> {
        if after > self.end() {
            return Err("invalid chat cursor".into());
        }
        let from = after.max(self.dropped);
        Ok(self.page_of(from, from + 200, false))
    }
    /// The newest events as JSON lines, oldest first: at most `lines`, and only as many as fit `max_bytes` together.
    fn tail(&self, lines: usize, max_bytes: usize) -> Vec<String> {
        let mut bytes = 0;
        let mut out: Vec<String> = self
            .events
            .iter()
            .rev()
            .take(lines)
            .map(|(e, _)| serde_json::to_string(e).unwrap_or_default())
            .take_while(|line| {
                bytes += line.len() + 1;
                bytes <= max_bytes + 1
            })
            .collect();
        out.reverse();
        out
    }
    /// The 200 events before `before` (default: the newest).
    fn page(&self, before: Option<u64>) -> Result<crate::chat::Page, String> {
        let end = self.end();
        if before.is_some_and(|c| c == 0 || c > end + 1) {
            return Err("invalid chat cursor".into());
        }
        let to = before.map_or(end, |c| c - 1);
        Ok(self.page_of(to.saturating_sub(200).max(self.dropped), to, true))
    }
}

/// An event over EVENT_MAX: its text or payload fields are cut and it is marked `truncated`; one still over is
/// replaced by a `skipped` marker.
fn cut(mut data: Value) -> Value {
    if data.to_string().len() <= EVENT_MAX {
        return data;
    }
    for key in ["text", "input", "output"] {
        let field = &mut data[key];
        if field.is_null() {
            continue;
        }
        let text = match field.as_str() {
            Some(s) => s.to_string(),
            None => field.to_string(),
        };
        let mut end = (EVENT_MAX / 2).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        *field = Value::String(text[..end].to_string());
    }
    data["truncated"] = Value::Bool(true);
    if data.to_string().len() > EVENT_MAX {
        return json!({"kind":"skipped","count":1});
    }
    data
}

/// A request of the agent waiting for its queue item's answer.
struct Ask {
    rpc: Value,
    /// The permission options offered, or `None` for an elicitation.
    options: Option<Vec<Value>>,
    /// Ticket 1149: the `terminal/create` this asks about (an outward command), run only on the owner's allow.
    terminal: Option<Value>,
    /// The agent asks to change its own mode (a tool call of kind `switch_mode`, as to leave a plan).
    switch_mode: bool,
}
/// What the agent reads when the owner did not allow its outward command.
const NOT_ALLOWED: &str = "The user did not allow this command. Do not retry it.";
/// The most a card's text holds; a longer request is cut to it, except a terminal's, which is refused.
const CARD_MAX: usize = 4096;
/// Round 2: what the agent reads when its outward command does not fit a card.
const TOO_LONG: &str = "This command is too long to show the user whole, so the user was not asked and it did not run. Shorten it.";

/// The registry's side of one ACP session.
pub(crate) struct Acp {
    client: Client,
    /// Ticket 358: the core's home and this agent's entry name, where its model list is remembered.
    home: PathBuf,
    agent: String,
    /// Canonical usage-ledger provider key: `"antigravity"` when `antigravity::applies`, else `"acp:<name>"`.
    usage_provider: String,
    /// The model option the agent reports now; only its values are ever sent back.
    models: Option<ModelOption>,
    /// Ticket 994: its thinking level option (`thought_level`), likewise.
    efforts: Option<ModelOption>,
    /// The model and level it last reported in effect (the mode: `modes`): what `release` goes by.
    in_effect: InEffect,
    /// Live ACP session modes (`availableModes` / `configOptions` category `mode`) and switch state.
    modes: modes::ModeTracker,
    /// Last observed `(ceiling, allow_full)` for best-effort timeout reverts.
    last_ceiling: (crate::api::PermissionChoice, bool),
    /// True when `agents.toml` entry `args` hardcodes an explicit `--mode` or skip/bypass flag.
    entry_has_fixed_mode: bool,
    /// True when the spawned ACP subprocess actually received `--dangerously-skip-permissions`.
    spawned_with_skip: bool,
    /// The `session/set_config_option` in flight.
    setting: Option<switch::Setting>,
    /// Ticket 994: the model and thinking level still to set (a seat's level slot, or a pick of both): one request at
    /// a time, each once the agent has listed its options. A prompt waits for it (`ready`).
    want: Option<(Option<String>, Option<String>)>,
    /// True when the active `want`/`setting` came from an owner `switch()` (vs a seat's start-time `want()`).
    owner_switch: bool,
    /// The loosest permission mode the owner allows here (`mode_unmet`): their permission for this agent at
    /// its start, then each mode they pick. `None`: the agent's own.
    allowed: Option<crate::api::CanonicalMode>,
    /// Strict live-mode ceiling carried by clamped hand-offs (`ceiling < FullAccess`): never skipped.
    strict_mode_ceiling: Option<crate::api::CanonicalMode>,
    /// The ceiling is the limit of the lead alone (`hold_to_lead`), no hand-off's.
    lead_ceiling: bool,
    /// The owner allowed the agent's ask to change its mode; the mode it reports next is theirs (`judge`).
    switch_allowed: bool,
    /// What a prompt goes in on (`release`): the pick of each hand-off whose row waits here.
    handoffs: Vec<switch::Handoff>,
    /// The rows of hand-offs whose pick or mode did not apply, for the registry to stop (`take_stopped`).
    stopped: Vec<String>,
    /// Why no mode the owner allows is in effect, once the chat said so.
    mode_blocked: Option<String>,
    /// Last error from an owner `switch()` (or its 15 s timeout), read once by `next_switch::advance`.
    switch_error: Option<String>,
    /// Set once when an owner switch errors or times out so the registry bumps its snapshot revision.
    switch_dirty: bool,
    /// The agent's session id once the handshake finished.
    session: Option<String>,
    /// By queue item id.
    asks: BTreeMap<String, Ask>,
    home_lock: bool,
    /// The stopped commands that went back to the agent in this turn.
    returns: crate::outward::Returns,
    feed: Feed,
    /// V2-CF4: the children the agent announced, folded from the `subagent_update`s; never part of the chat.
    kids: crate::chat::kids::Kids,
    /// Open tool calls by id: whether the kind is `edit`, and the file and line count of a whole-file write its
    /// rawInput gave (OpenCode's write tool sends no diff item, only `{path, content}` before it completes).
    tools: BTreeMap<String, (bool, Option<(String, usize)>)>,
    /// Tool calls by id that showed they read nothing from outside (`call_reads`); one that completes without showing
    /// it marks the seat as having read another tool's results.
    local: std::collections::BTreeSet<String>,
    /// Last non-truncated `kind` announced per `toolCallId`, so bare `tool_call_update`s keep their call kind.
    tool_kinds: BTreeMap<String, String>,
    /// Consecutive chunks of one kind, shown as one chat message once another kind or the turn's end arrives.
    chunk: Option<(&'static str, String, bool)>,
    prompting: bool,
    scope_sent: bool,
    pub(crate) skills_mounted: bool,
    prompt_id: u64,
    steer: Option<steer::Steer>,
    steer_dirty: bool,
    /// When this registry first saw the agent exited.
    exited: Option<std::time::Instant>,
    /// The turn ended while a request of it was still open: done once the last one is answered.
    ended: bool,
    /// Effective argv passed to the spawned ACP subprocess (for deriving accurate `ran_mode`).
    spawned_args: Vec<String>,
    /// Verified cumulative-usage baseline for `session/prompt` responses (never fed by `usage_update`).
    usage_tracker: crate::usage::CumulativeTracker,
    /// Per-seat Antigravity profile directory (removed on drop after `client` exits).
    _seat_profile: Option<antigravity::SeatProfile>,
    /// Last, so a runtime folder stays until the agent above is gone (`antigravity_runtime::sweep_unused`).
    _in_use: antigravity_runtime::InUse,
}

fn check_spawn_entry(
    entry: &config::Entry,
    root: &Path,
    user: Option<&Path>,
) -> Result<(), String> {
    if entry.command.is_empty() {
        return Err("cannot launch a service provider directly as an ACP binary".into());
    }
    if user.is_some_and(|h| std::fs::canonicalize(h).is_ok_and(|h| h == root)) {
        return Err(
            "an ACP agent cannot run in your home folder itself; pick a project folder".into(),
        );
    }
    Ok(())
}

pub(crate) trait Spawned {
    fn spawned(&self);
}
type PaidSeat<'a> = (
    &'a Option<crate::providers::openrouter::HermesOpenrouterSeat>,
    &'a dyn Spawned,
);

fn paid_command<'a>(
    entry: &'a config::Entry,
    path: Option<&Path>,
    paid: Option<PaidSeat<'a>>,
    env: &mut Vec<(String, String)>,
) -> Result<&'a str, String> {
    let mut command = entry.command.as_str();
    if let Some((seat, _)) = paid {
        let seat = seat.as_ref().ok_or("operation not granted")?;
        if entry.name != "hermes" || entry.args != seat.args || path != Some(seat.binary.as_path())
        {
            return Err("operation not granted".into());
        }
        command = seat.binary.to_str().ok_or("operation not granted")?;
        env.push((
            "HERMES_HOME".into(),
            seat.profile_dir.to_string_lossy().into_owned(),
        ));
    }
    Ok(command)
}

impl Acp {
    /// `home` is the core's home: it and the agents' config folders stay out of reach of the agent's file requests.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_with_readonly(
        proof: &crate::approval::AgentProof,
        root: &Path,
        home: &Path,
        resume: Option<String>,
        read_only: bool,
        readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>,
        daily_sandbox: Option<(&crate::sandbox::DailyLock, &Path)>,
        extra_permission_args: &[String],
        mcp_servers: Vec<Value>,
        plan: Option<&crate::library::ProjectionPlan>,
        paid: Option<PaidSeat<'_>>,
        ceiling: crate::api::PermissionChoice,
    ) -> Result<Self, String> {
        let entry = proof.entry();
        let user = std::env::var_os("HOME").map(PathBuf::from);
        check_spawn_entry(entry, root, user.as_deref())?;
        let denied = outside::denied_paths(home, user.as_deref());
        let in_use = antigravity_runtime::in_use(Path::new(&entry.command));
        antigravity_runtime::verify_command(home, &entry.command)?;
        let mut args = entry.args.clone();
        let entry_has_fixed_mode = crate::agent_permission::has_explicit_acp_mode(&entry.args);
        let resolved = found(&entry.command);
        let path = resolved.as_deref();
        let usage_provider = antigravity::usage_provider(home, entry, path);
        let supports_skip = antigravity::supports_skip_permissions(home, entry, path);
        let extra = antigravity::filter_permission_args(home, entry, path, extra_permission_args);
        let daily = daily_sandbox.is_some();
        crate::agent_permission::apply_acp_spawn_args(
            home, &mut args, &extra, read_only, daily, ceiling,
        )?;
        let spawned_with_skip =
            crate::agent_permission::names(&args, crate::agent_permission::START_IN_SKIP);
        let mut env = client::allowed_env(&entry.env);
        if let Some(path) = &resolved {
            env.extend(antigravity::session_env(home, entry, path));
            env.extend(antigravity::env(home, entry, path, None)?);
        }
        let confined = match resolved.as_deref() {
            Some(path) => antigravity::prepare_confined_seat(
                home,
                entry,
                path,
                &mut args,
                &mut env,
                readonly_sandbox,
                daily_sandbox.map(|(s, _)| s),
                plan,
            )?,
            None => Default::default(),
        };
        let command = paid_command(entry, path, paid, &mut env)?;
        let ro_arg = confined.readonly.as_ref().or(readonly_sandbox);
        let daily_arg = daily_sandbox.map(|(s, p)| (confined.daily.as_ref().unwrap_or(s), p));
        Ok(Self {
            client: Client::spawn_with_readonly(
                command,
                &args,
                env,
                root,
                denied,
                resume,
                read_only,
                ro_arg,
                daily_arg,
                mcp_servers,
                paid.map(|(_, mark)| (home, mark)),
            )?,
            home: home.to_path_buf(),
            agent: entry.name.clone(),
            usage_provider,
            models: None,
            efforts: None,
            in_effect: Default::default(),
            modes: modes::ModeTracker::new(supports_skip),
            last_ceiling: (crate::api::PermissionChoice::Ask, false),
            entry_has_fixed_mode,
            spawned_with_skip,
            setting: None,
            want: None,
            owner_switch: false,
            allowed: None,
            strict_mode_ceiling: None,
            lead_ceiling: false,
            switch_allowed: false,
            handoffs: vec![],
            stopped: vec![],
            mode_blocked: None,
            switch_error: None,
            switch_dirty: false,
            session: None,
            asks: BTreeMap::new(),
            home_lock: daily_sandbox.is_some() || crate::home_lock::in_home(home, root),
            returns: Default::default(),
            feed: Default::default(),
            kids: Default::default(),
            tools: BTreeMap::new(),
            local: Default::default(),
            tool_kinds: BTreeMap::new(),
            chunk: None,
            prompting: false,
            scope_sent: false,
            skills_mounted: confined.skills_mounted,
            prompt_id: 0,
            steer: None,
            steer_dirty: false,
            exited: None,
            ended: false,
            spawned_args: args,
            usage_tracker: Default::default(),
            _seat_profile: confined.guard,
            _in_use: in_use,
        })
    }
    /// `ran_mode` for the stored (capped) mode: the spawned argv's explicit mode may lower it, never raise it.
    pub fn effective_ran_mode(&self, stored: Option<&str>) -> Option<String> {
        crate::agent_permission::acp_capped_ran_mode(&self.spawned_args, stored)
    }
    pub fn entry_has_fixed_mode(&self) -> bool {
        self.entry_has_fixed_mode
    }
    pub fn spawned_with_skip(&self) -> bool {
        self.spawned_with_skip
    }
    /// The handshake finished (a session exists): what ends the agent after this is not "no ACP answer".
    pub fn handshaken(&self) -> bool {
        self.session.is_some()
    }
    pub fn pid(&self) -> u32 {
        self.client.pid()
    }
    pub fn terminal_pids(&self) -> Vec<u32> {
        self.client.terminal_pids()
    }
    /// A prompt can go now (`release`).
    pub fn ready(&self) -> bool {
        self.release().is_ok()
    }
    /// V2-CF4: the children this agent announced (`subagent_update`), read-only.
    pub fn kids(&self) -> &crate::chat::kids::Kids {
        &self.kids
    }
    pub fn stop(&mut self) {
        self.client.stop();
    }
    pub fn chat(
        &self,
        before: Option<u64>,
        after: Option<u64>,
    ) -> Result<crate::chat::Page, String> {
        match after {
            Some(after) => self.feed.since(after),
            None => self.feed.page(before),
        }
    }

    /// `agent read` of this chat, newest last, within `READ_MAX` bytes: the newest `lines` events as JSON lines
    /// (`transcript`), or the last `lines` rows of its messages as `role: text`, the turn state last (`screen`).
    pub fn read_tail(&self, lines: usize, screen: bool) -> String {
        if !screen {
            return self.feed.tail(lines, READ_MAX).join("\n");
        }
        let mut rows = vec![format!(
            "turn: {}",
            if self.prompting { "working" } else { "idle" }
        )];
        let mut bytes = rows[0].len();
        let messages = self
            .feed
            .events
            .iter()
            .rev()
            .filter(|(e, _)| e.data["kind"] == "message");
        'rows: for (e, _) in messages {
            let role = e.data["role"].as_str().unwrap_or("assistant");
            let text = format!("{role}: {}", e.data["text"].as_str().unwrap_or_default());
            // A terminal prints this read: no C0 (but tab and the row split), DEL or C1 character reaches it, so an agent
            // cannot send escape sequences (a clipboard write, a cleared screen) to whoever reads its chat.
            let text: String = text
                .chars()
                .map(|c| match c.is_control() && c != '\t' && c != '\n' {
                    true => '\u{fffd}',
                    false => c,
                })
                .collect();
            for row in text.trim_end().lines().rev() {
                bytes += row.len() + 1;
                if rows.len() >= lines || bytes > READ_MAX {
                    break 'rows;
                }
                rows.push(row.into());
            }
        }
        rows.reverse();
        rows.join("\n")
    }

    /// Applies what the agent sent since the last pass. `Err` ends the session as failed; `Ok(false)` as exited.
    /// When `auto_allow` is true (owner enabled `permission_answers` on a non-Home project), non-outward
    /// `session/request_permission` asks are answered with `allow_once`, until the seat reads outside content (its own
    /// tool calls and asks are marked as they arrive, and the mark is read again before each ask it would allow);
    /// outward, terminal, and elicitation asks always remain card-gated.
    pub fn pump(
        &mut self,
        meta: &mut Session,
        queue: &mut Queue,
        auto_allow: bool,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) -> Result<Result<bool, String>, String> {
        let auto_allow = auto_allow && self.strict_allows_auto();
        self.last_ceiling = (ceiling, allow_full);
        self.expire_setting(meta);
        self.expire_mode_timeout();
        let waits =
            |row: &str| (meta.send_queue.iter()).any(|s| s.id == row && s.status == "queued");
        self.handoffs.retain(|h| waits(&h.row));
        self.tick_steer_slow();
        let id = meta.id.clone();
        let runs = runs_of(meta);
        // Read before the events, so what the agent sent before it exited is still applied. Once it exited the whole
        // channel is drained (no per-pass cap: nothing refills it but the rest of its pipe), and the session ends on
        // the first pass that finds nothing more after EXIT_GRACE, so a final burst (its turn's end too) is kept.
        let exited = self.client.exited();
        self.exited = match (exited, self.exited) {
            (false, _) => None,
            (true, None) => Some(std::time::Instant::now()),
            (true, since) => since,
        };
        let events = if exited {
            self.client.all_events()
        } else {
            self.client.events()
        };
        let quiet = events.is_empty();
        for event in events {
            match event {
                Event::Ready {
                    session,
                    load,
                    config,
                    modes,
                } => {
                    // Kept only when the agent can load it again: what makes the session resumable after a restart.
                    meta.agent_session_id =
                        (load && crate::store::valid_id(&session)).then(|| session.clone());
                    self.session = Some(session);
                    // No config options at all is an agent reporting none.
                    let none = Value::Array(vec![]);
                    let cfg = if config.is_null() { &none } else { &config };
                    self.modes.apply_ready(&modes, cfg, ceiling, allow_full);
                    self.config(meta, cfg, ceiling, allow_full);
                    self.flush(); // what `session/load` replayed
                    // The owner's permission mode goes in before any model or level.
                    self.require_startup_mode(meta, ceiling);
                    self.apply_want();
                }
                Event::Failed(reason) => {
                    self.client.stop();
                    return Ok(Err(reason));
                }
                Event::Ask {
                    rpc,
                    method,
                    params,
                } => self.handle_ask(&id, &runs, queue, rpc, method, params, auto_allow),
                Event::Update(update) => {
                    queue.activity(&id, queue::now_ms())?;
                    self.update(meta, &update, ceiling, allow_full);
                }
                Event::LateReply { config, mode_id } => {
                    queue.activity(&id, queue::now_ms())?;
                    self.apply_late_reply(
                        meta,
                        config.as_ref(),
                        mode_id.as_deref(),
                        ceiling,
                        allow_full,
                    );
                }
                Event::ConfigSet(answer) => {
                    self.handle_config_set(meta, answer, ceiling, allow_full);
                }
                Event::ModeSet(answer) => {
                    self.handle_mode_set(meta, answer, ceiling, allow_full);
                    self.apply_want();
                }
                Event::TurnEnd { prompt, end } => {
                    self.handle_turn_end(meta, queue, &id, prompt, end)?;
                }
                // Closed before the handshake finished: the agent does not speak ACP (or exited at once).
                Event::Closed if self.session.is_none() => {
                    self.client.stop();
                    return Ok(Err(
                        "the agent closed its output before answering ACP".into()
                    ));
                }
                Event::Closed => return Ok(Ok(false)),
            }
        }
        self.judge();
        // Its stdout can outlive it in a child it left; the session ends with the agent (`stop` ends the group).
        let over = self.exited.is_some_and(|since| drain_over(since, quiet));
        Ok(Ok(!over))
    }
    fn handle_turn_end(
        &mut self,
        meta: &Session,
        queue: &mut Queue,
        id: &str,
        prompt: u64,
        end: Result<(String, Option<crate::usage::PromptUsage>), String>,
    ) -> Result<(), String> {
        self.flush();
        self.prompting = false;
        self.switch_allowed = false;
        if self.prompt_id == prompt {
            self.prompt_id = 0;
        }
        if self.steer.as_ref().is_some_and(|s| s.prompt == prompt) {
            self.steer = None;
        }
        let state = match &end {
            Ok((reason, _)) if reason == "cancelled" => "interrupted",
            Ok(_) => "completed",
            Err(_) => "interrupted",
        };
        if let Ok((_, usage)) = &end {
            self.record_usage(meta, usage.clone());
        }
        self.push(json!({"kind":"turn","turn_id":null,"state":state}));
        if let Err(error) = end {
            self.push(json!({"kind":"message","role":"assistant","notice":true,"text":format!("Agent error: {error}")}));
        }
        // Done only when nothing the turn asked is still open (not from `end_turn` alone).
        self.ended = !self.asks.is_empty();
        if !self.ended {
            queue.acp_turn(id, false)?;
        }
        Ok(())
    }
    fn record_usage(&mut self, meta: &Session, usage: Option<crate::usage::PromptUsage>) {
        let session = meta
            .agent_session_id
            .as_deref()
            .or(self.session.as_deref())
            .or(Some(meta.id.as_str()));
        let proj = if meta.cwd.as_os_str().is_empty() {
            &meta.project
        } else {
            &meta.cwd
        };
        let tm = crate::usage::TurnMeta {
            provider: &self.usage_provider,
            fallback_model: meta.model.as_deref(),
            project: Some(proj.as_path()),
            session,
        };
        let now = crate::queue::now_ms() as i64 / 1000;
        crate::usage::record_turn(&self.home, tm, &mut self.usage_tracker, usage, now);
    }
    /// The kind an earlier update gave the tool call `call`.
    fn kind_of(&self, call: &Value) -> Option<&str> {
        let kinds = &self.tool_kinds;
        kinds.get(call["toolCallId"].as_str()?).map(String::as_str)
    }
    #[allow(clippy::too_many_arguments)]
    fn handle_ask(
        &mut self,
        id: &str,
        runs: &[String],
        queue: &mut Queue,
        rpc: Value,
        method: String,
        params: Value,
        auto_allow: bool,
    ) {
        // UX-MID-01 §4.3: a turn being stopped for a steer must get no new permission (before auto-allow, no card).
        if self.steer.is_some() {
            let ask = Ask {
                rpc,
                options: (method == "session/request_permission")
                    .then(|| params["options"].as_array().cloned().unwrap_or_default()),
                terminal: (method == "terminal/create").then_some(params),
                switch_mode: false,
            };
            let _ = self.refuse(&ask);
            return;
        }
        // The agent asks to change its own mode (the tool call's kind, given here or in an earlier update).
        let call = &params["toolCall"];
        let kind = call["kind"].as_str().or_else(|| self.kind_of(call));
        let switch_mode = method == "session/request_permission" && kind == Some("switch_mode");
        // An elicitation is answered like a permission (allow once or reject once), under the same rule
        // for session callers (`grants::check_answer`).
        let terminal = (method == "terminal/create").then(|| params.clone());
        let marks = ask_marks_with(&method, &params, self.home_lock);
        let (kind, text, options) = if let Some(params) = &terminal {
            let command = crate::outward::acp_card(params);
            (queue::Kind::Permission, format!("Allow: {command}"), None)
        } else if method == "elicitation/create" {
            let url = params["url"]
                .as_str()
                .map(|u| format!(" ({u})"))
                .unwrap_or_default();
            let message = params["message"]
                .as_str()
                .unwrap_or("The agent asks for input");
            (queue::Kind::Permission, format!("{message}{url}"), None)
        } else {
            let options = params["options"].as_array().cloned().unwrap_or_default();
            (
                queue::Kind::Permission,
                permission_card_text(&params),
                Some(options),
            )
        };
        // What the ask itself would read is marked first, and the mark is read again here, so a read earlier in this
        // same pass (a tool call, an ask) stops the auto-allow at once, not on the next pass. An ask is a request, not
        // a read: one that does not show what it reads is judged when its call completes (`note_outside`).
        let reads = match &terminal {
            Some(params) => terminal_reads(params, self.home_lock),
            None if method == "session/request_permission" => {
                let cut = is_truncated(&params) || is_truncated(call);
                call_reads(call, cut, self.home_lock, self.kind_of(call)).0
            }
            None => None,
        };
        if let Some(source) = reads {
            self.mark(id, source);
        }
        let allowed = options.as_deref().and_then(|opts| {
            if !switch_mode && auto_allow && crate::team::outside(&self.home, runs).is_none() {
                auto_allow_option_with(&method, &params, opts, self.home_lock)
            } else if !switch_mode && self.home_lock {
                home_hands::allow_option(
                    &self.home,
                    id,
                    &method,
                    &params,
                    opts,
                    self.client.env_path(),
                )
            } else {
                None
            }
        });
        if let Some(option_id) = allowed {
            let reply = json!({"outcome": {"outcome": "selected", "optionId": option_id}});
            if let Err(error) = self.client.respond(&rpc, reply) {
                eprintln!("acp auto-allow of {id} failed: {error}");
            }
            return;
        }
        // Never ask the owner to approve a truncated or cut card: any ask that was truncated by
        // `client::fit` or exceeds `CARD_MAX` (including scanned raw commands or elicitation URLs)
        // is refused immediately.
        let cut = is_truncated(&params) || text.chars().count() > CARD_MAX;
        if let Some(why) = self.no_card(cut, terminal.as_ref()) {
            // An agent that does not read its input cannot be told: then the owner's card, unless it cannot show it all.
            if self.client.refuse(&rpc, why).is_ok() || cut {
                return;
            }
        }
        match queue.acp_ask_with(id, kind, text, marks) {
            Ok(item) => {
                self.asks.insert(
                    item,
                    Ask {
                        rpc,
                        options,
                        terminal,
                        switch_mode,
                    },
                );
            }
            // Never left unanswered where nobody sees it: the agent gets a refusal it can show.
            Err(error) => {
                eprintln!("acp request of {id} not queued: {error}");
                let _ = self.refuse(&Ask {
                    rpc,
                    options,
                    terminal,
                    switch_mode,
                });
            }
        }
    }
    fn push(&mut self, data: Value) {
        self.feed.push(data);
    }
    /// An event built from update `u`: marked `truncated` when the reader cut `u`.
    fn push_cut(&mut self, u: &Value, mut data: Value) {
        if u["truncated"] == true {
            data["truncated"] = Value::Bool(true);
        }
        self.push(data);
    }
    fn flush(&mut self) {
        if let Some((kind, text, cut)) = self.chunk.take() {
            let mut data = match kind {
                "thinking" => json!({"kind":"thinking","text":text}),
                role => json!({"kind":"message","role":role,"text":text}),
            };
            if cut {
                data["truncated"] = Value::Bool(true);
            }
            self.push(data);
        }
    }
    fn update(
        &mut self,
        meta: &mut Session,
        u: &Value,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) {
        let text = u["content"]["text"].as_str().unwrap_or_default();
        let chunk = match u["sessionUpdate"].as_str().unwrap_or_default() {
            "user_message_chunk" => Some("user"),
            "agent_message_chunk" => Some("assistant"),
            "agent_thought_chunk" => Some("thinking"),
            _ => None,
        };
        if let Some(kind) = chunk {
            // The reader cut each chunk to its share; past EVENT_MAX the message stops growing, marked cut.
            let cut = u["truncated"] == true;
            match &mut self.chunk {
                Some((k, t, c)) if *k == kind => {
                    if t.len() <= EVENT_MAX {
                        t.push_str(text);
                    } else {
                        *c = true;
                    }
                    *c |= cut;
                }
                _ => {
                    self.flush();
                    self.chunk = Some((kind, text.into(), cut));
                }
            }
            return;
        }
        self.flush();
        if matches!(
            u["sessionUpdate"].as_str(),
            Some("tool_call" | "tool_call_update")
        ) {
            self.note_tool(u);
            self.note_outside(&meta.id, u);
        }
        match u["sessionUpdate"].as_str().unwrap_or_default() {
            // V2-CF4: the association names the child in the body's own `sessionId`; it is kept for the tree, not as a
            // chat row (the child's transcript still arrives on its own sessionId and stays out of this feed).
            "subagent_update" => crate::chat::kids::fold_acp(u, &mut self.kids),
            "tool_call" => self.push_cut(u, json!({"kind":"tool_use","tool_id":u["toolCallId"],
                "name":u["title"].as_str().or(u["kind"].as_str()).unwrap_or("tool"),"input":u["rawInput"]})),
            "tool_call_update" if matches!(u["status"].as_str(), Some("completed" | "failed")) => {
                let tool = self.tools.remove(u["toolCallId"].as_str().unwrap_or_default());
                let mut diffs = 0;
                for c in u["content"].as_array().into_iter().flatten().filter(|c| c["type"] == "diff") {
                    let lines = |v: &Value| v.as_str().map(|s| s.lines().count());
                    self.push(json!({"kind":"edit","tool_id":u["toolCallId"],"path":c["path"],
                        "added":lines(&c["newText"]).unwrap_or(0),"removed":lines(&c["oldText"]),"hunks":[]}));
                    diffs += 1;
                }
                // A completed edit with no diff item: the whole-file write its rawInput named, as a new file.
                if let (0, "completed", Some((true, Some((path, added))))) = (diffs, u["status"].as_str().unwrap_or_default(), tool) {
                    self.push(json!({"kind":"edit","tool_id":u["toolCallId"],"path":path,
                        "added":added,"removed":null,"hunks":[]}));
                }
                self.push_cut(u, json!({"kind":"tool_result","tool_id":u["toolCallId"],
                    "output":if u["rawOutput"].is_null() { u["content"].clone() } else { u["rawOutput"].clone() },
                    "is_error":u["status"] == "failed"}));
            }
            // A cut update holds cut values: the last whole list stands.
            "config_option_update" if !is_truncated(u) => {
                self.config(meta, &u["configOptions"], ceiling, allow_full);
                self.config_reported();
            }
            "usage_update" if u["truncated"] != true => {
                crate::session_context::observe_acp_usage(&meta.id, u);
            }
            _ => {
                if self.modes.apply_update(u, ceiling, allow_full) {
                    self.take_allowed_switch();
                }
            }
        }
    }

    /// What a tool call's updates told so far: its kind (the last one given) and, for a `{path, content}` rawInput, the
    /// file (its first location, absolute, else the rawInput path) and the content's line count. A cut update's
    /// rawInput is not read.
    fn note_tool(&mut self, u: &Value) {
        let Some(id) = u["toolCallId"].as_str() else {
            return;
        };
        let tool = self.tools.entry(id.into()).or_default();
        if let Some(kind) = u["kind"].as_str() {
            tool.0 = kind == "edit";
        }
        let input = &u["rawInput"];
        if let (Some(path), Some(content), false) = (
            input["path"].as_str(),
            input["content"].as_str(),
            u["truncated"] == true,
        ) {
            let path = u["locations"][0]["path"].as_str().unwrap_or(path);
            tool.1 = Some((path.into(), content.lines().count()));
        }
    }

    fn show_in_effect(&self, meta: &mut Session) {
        meta.model.clone_from(&self.in_effect.model);
        if let Some(agent) = meta.acp_agent.as_deref() {
            let harness = nunchiro_vocab::Harness(format!("acp:{agent}"));
            let pool = nunchiro_vocab::PoolId(harness.0.clone());
            let seen = crate::staffing::maker_of(&harness, meta.model.as_deref(), &pool, None);
            meta.maker_seen = Some(seen.clone());
            if let Some(route) = &mut meta.route {
                route.maker_seen = Some(seen);
            }
        }
        meta.effort.clone_from(&self.in_effect.effort);
    }

    /// What the agent runs on now, and the model list, when `options` holds its config options.
    fn config(
        &mut self,
        meta: &mut Session,
        options: &Value,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) {
        self.in_effect.read(options);
        self.show_in_effect(meta);
        if options.is_array() {
            (self.models, self.efforts) = remember_options(&self.home, &self.agent, options);
            if self.modes.apply_config(options, ceiling, allow_full) {
                self.take_allowed_switch();
            }
        }
    }

    /// Applies both parts of a late config/mode reply atomically in one event step.
    pub(super) fn apply_late_reply(
        &mut self,
        meta: &mut Session,
        config: Option<&Value>,
        mode_id: Option<&str>,
        ceiling: crate::api::PermissionChoice,
        allow_full: bool,
    ) {
        if let Some(options) = config {
            self.config(meta, options, ceiling, allow_full);
        }
        if let Some(mode_id) = mode_id {
            let u = json!({"sessionUpdate": "current_mode_update", "currentModeId": mode_id});
            if self.modes.apply_update(&u, ceiling, allow_full) {
                self.take_allowed_switch();
            }
        }
        if config.is_some() {
            self.config_reported();
        }
    }

    /// Sends the user's prompt as one turn.
    pub fn prompt(&mut self, meta: &Session, queue: &mut Queue, text: &str) -> Result<(), String> {
        self.expire_mode_timeout();
        self.release()?;
        let session = self.session.clone().ok_or("agent is starting")?;
        self.switch_allowed = false; // an allowed mode change the agent did not make is over with its turn
        self.flush();
        self.push(json!({"kind":"turn","turn_id":null,"state":"started"}));
        self.push(json!({"kind":"message","role":"user","text":text}));
        let scoped = crate::library::project::acp_prompt(&self.home, meta, text, !self.scope_sent)?;
        let prompt_id = self.client.prompt(&session, &scoped)?;
        self.scope_sent = true;
        self.prompt_id = prompt_id;
        self.prompting = true;
        self.ended = false;
        queue.acp_turn(&meta.id, true)
    }

    /// While the request behind `item` waits: whether it asks to change the agent's mode.
    pub(crate) fn asks_mode(&self, item: &str) -> Option<bool> {
        self.asks.get(item).map(|ask| ask.switch_mode)
    }
    /// Answers the agent's request behind queue item `item`: allow once or reject once only, never an always.
    pub fn answer(
        &mut self,
        meta: &Session,
        queue: &mut Queue,
        item: &queue::Decision,
        answer: &queue::Answer,
    ) -> Response {
        let ask = self
            .asks
            .get(&item.id)
            .ok_or("decision needs live reconciliation")?;
        let result = match (&ask.options, answer) {
            (Some(options), queue::Answer::AllowOnce | queue::Answer::Deny) => {
                let kind = if matches!(answer, queue::Answer::AllowOnce) {
                    "allow_once"
                } else {
                    "reject_once"
                };
                match options
                    .iter()
                    .find(|o| o["kind"] == kind)
                    .and_then(|o| o["optionId"].as_str())
                {
                    Some(option) => json!({"outcome":{"outcome":"selected","optionId":option}}),
                    None if kind == "reject_once" => refusal(true),
                    None => return Err(
                        "the agent offers no allow-once option; reject it or answer in the agent"
                            .into(),
                    ),
                }
            }
            (None, queue::Answer::AllowOnce) => json!({"action":"accept"}),
            (None, queue::Answer::Deny) => json!({"action":"decline"}),
            (
                _,
                queue::Answer::Choose { .. }
                | queue::Answer::ChooseWith { .. }
                | queue::Answer::AllowAlways
                | queue::Answer::DenyWith { .. },
            ) => {
                return Err("an ACP request takes allow_once or deny".into());
            }
        };
        let ask = self.asks.remove(&item.id).expect("checked above");
        queue.remove(&item.id)?;
        // Ticket 1149: an outward `terminal/create` runs on the owner's allow only; a deny is an error to the agent.
        match &ask.terminal {
            Some(params) if !meta.read_only && matches!(answer, queue::Answer::AllowOnce) => self
                .client
                .create_terminal(ask.rpc.clone(), params.clone())?,
            Some(_) => self.refuse(&ask)?,
            None => self.client.respond(&ask.rpc, result)?,
        }
        // The owner let the agent change its own mode: the mode it reports next is theirs (`judge`).
        self.switch_allowed |= ask.switch_mode && matches!(answer, queue::Answer::AllowOnce);
        if self.ended && self.asks.is_empty() {
            self.ended = false;
            queue.acp_turn(&meta.id, false)?;
        }
        Ok(Reply::Ack)
    }
}

/// Fail-closed check: returns true if an ACP `session/request_permission` payload is missing/oversized or looks outward
/// (publishing, releasing, or outward MCP send/post/mail/calendar), so it must always be answered on an owner card.
/// The marks an ACP request's stored item keeps (`queue::Queue::acp_ask_with`), for U3 (K1): an elicitation is a
/// question or a sign-in a person answers, never a tool permission; a request `is_outward_permission` (or a terminal
/// command `outward::kind` names) is outward, with its kind when a name says it (else `post`, the safe side).
#[cfg(test)]
fn ask_marks(method: &str, params: &Value) -> (Option<String>, Option<String>) {
    ask_marks_with(method, params, false)
}

fn ask_marks_with(
    method: &str,
    params: &Value,
    home_lock: bool,
) -> (Option<String>, Option<String>) {
    if method == "elicitation/create" {
        return (Some(queue::ELICITATION.into()), None);
    }
    if method == "terminal/create" {
        // The same reading as the gate that raised the ask (`Client`), so the item is never without its mark.
        let kind = crate::outward::acp_kind(params, home_lock);
        return (None, kind.map(|(k, _)| k.name().to_string()));
    }
    if !is_outward_permission_with(params, home_lock) {
        return (None, None);
    }
    let call = &params["toolCall"];
    let names = ["name", "toolName"]
        .into_iter()
        .filter_map(|k| call[k].as_str());
    let tool = names
        .map(|n| match n.starts_with("mcp__") {
            true => n.to_string(),
            false => format!("mcp__acp__{n}"),
        })
        .find(|t| crate::outward::kind(t, &call["rawInput"]).is_some());
    let kind = tool
        .as_deref()
        .and_then(|t| crate::outward::kind(t, &call["rawInput"]))
        .unwrap_or(crate::outward::Kind::Post);
    (None, Some(kind.name().to_string()))
}

/// Returns true when the reader marked `params` truncated (or carried a non-false `truncated` value).
fn is_truncated(params: &Value) -> bool {
    params
        .get("truncated")
        .is_some_and(|v| v != &Value::Bool(false))
}

fn has_visible_text(s: &str) -> bool {
    s.chars()
        .any(|c| crate::delivery::shown(c) && !c.is_whitespace())
}

fn flatten_card_segment(s: &str) -> String {
    s.replace("\r\n", "; ")
        .replace(['\r', '\n'], "; ")
        .replace('\u{00B7}', "/")
}

fn join_arg_values(arr: &[Value], bad_shape: &mut bool) -> String {
    let mut parts = Vec::with_capacity(arr.len());
    for item in arr {
        match item.as_str() {
            Some(s) => parts.push(s.to_string()),
            None => {
                *bad_shape = true;
                parts.push(item.to_string());
            }
        }
    }
    parts.join(" ")
}

const CMD_KEYS: &[&str] = &[
    "CommandLine",
    "command",
    "cmd",
    "script",
    "argv",
    "program",
    "executable",
];

fn collect_raw_commands(v: &Value, depth: usize, out: &mut Vec<String>, bad_shape: &mut bool) {
    if depth == 0 {
        *bad_shape = true;
        return;
    }
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(arr) => {
            for item in arr {
                collect_raw_commands(item, depth - 1, out, bad_shape);
            }
        }
        Value::Object(map) => {
            let args_joined = match map.get("args") {
                None | Some(Value::Null) => None,
                Some(Value::Array(arr)) => Some(join_arg_values(arr, bad_shape)),
                Some(other) => {
                    *bad_shape = true;
                    Some(other.to_string())
                }
            };
            let mut paired_args = false;
            for key in CMD_KEYS {
                let Some(val) = map.get(*key).filter(|v| !v.is_null()) else {
                    continue;
                };
                let base = match val {
                    Value::String(s) => s.clone(),
                    Value::Array(arr) => join_arg_values(arr, bad_shape),
                    other => {
                        *bad_shape = true;
                        other.to_string()
                    }
                };
                let takes_args = matches!(*key, "command" | "cmd" | "program" | "executable");
                if takes_args && let Some(args) = args_joined.as_deref().filter(|a| !a.is_empty()) {
                    out.push(format!("{base} {args}"));
                    paired_args = true;
                } else {
                    out.push(base);
                }
            }
            if !paired_args && let Some(args) = args_joined.filter(|a| !a.is_empty()) {
                out.push(args);
            }
            for (k, child) in map {
                if k == "args" || CMD_KEYS.contains(&k.as_str()) {
                    continue;
                }
                if child.is_object() || child.is_array() {
                    collect_raw_commands(child, depth - 1, out, bad_shape);
                }
            }
        }
        _ => {}
    }
}

/// Extracts candidate command strings from `rawInput` (including nested wrappers and argv arrays).
/// The boolean is true when a command or `args` field holds an unexpected non-string shape or exceeds
/// nesting depth, so `is_outward_permission` fails closed.
fn extract_raw_commands(raw: &Value) -> (Vec<String>, bool) {
    let mut out = Vec::new();
    let mut bad_shape = false;
    collect_raw_commands(raw, 8, &mut out, &mut bad_shape);
    (out, bad_shape)
}

/// Single-line card text for `session/request_permission`: shows the title plus any distinct scanned
/// raw command (exact trimmed dedup only, never substring), flattened onto one line so docked cards
/// never drop earlier lines.
fn permission_card_text(params: &Value) -> String {
    let call = &params["toolCall"];
    let title = flatten_card_segment(call["title"].as_str().unwrap_or("A tool call"));
    let mut text = format!("Allow: {title}");
    let mut shown = vec![title];
    let (cmds, _) = extract_raw_commands(&call["rawInput"]);
    for raw_cmd in cmds {
        let cmd = flatten_card_segment(&raw_cmd);
        let trimmed = cmd.trim();
        if trimmed.is_empty() || shown.iter().any(|s| s.trim() == trimmed) {
            continue;
        }
        text.push_str(" — ");
        text.push_str(&cmd);
        shown.push(cmd);
    }
    text
}

fn is_outward_permission_with(params: &Value, home_lock: bool) -> bool {
    if is_truncated(params) {
        return true;
    }
    let call = &params["toolCall"];
    let Some(title) = call["title"].as_str().filter(|t| has_visible_text(t)) else {
        return true;
    };
    let bash_outward = |cmd: &str| {
        if cmd.len() > client::QUEUED_MAX {
            return true;
        }
        let input = json!({"command": cmd});
        if home_lock {
            crate::outward::kind_in_home("Bash", &input).is_some()
        } else {
            crate::outward::kind("Bash", &input).is_some()
        }
    };
    if bash_outward(title) || crate::outward::kind(title, &Value::Null).is_some() {
        return true;
    }
    let raw = &call["rawInput"];
    for key in ["name", "toolName"] {
        if let Some(name) = call[key].as_str() {
            let prefixed = if name.starts_with("mcp__") {
                name.to_string()
            } else {
                format!("mcp__acp__{name}")
            };
            if crate::outward::kind(&prefixed, raw).is_some() {
                return true;
            }
        }
    }
    let (cmds, bad_shape) = extract_raw_commands(raw);
    bad_shape || cmds.iter().any(|cmd| bash_outward(cmd))
}

/// Returns the `allow_once` optionId when an ACP ask is eligible for safe non-outward auto-allow.
#[cfg(test)]
fn auto_allow_option<'a>(method: &str, params: &Value, options: &'a [Value]) -> Option<&'a str> {
    auto_allow_option_with(method, params, options, false)
}

fn auto_allow_option_with<'a>(
    method: &str,
    params: &Value,
    options: &'a [Value],
    home_lock: bool,
) -> Option<&'a str> {
    if method != "session/request_permission"
        || params["toolCall"]["kind"] == "switch_mode"
        || is_outward_permission_with(params, home_lock)
    {
        return None;
    }
    options
        .iter()
        .find(|o| o["kind"] == "allow_once")
        .and_then(|o| o["optionId"].as_str())
        .filter(|id| !id.is_empty())
}

/// What an unanswerable or cancelled request gets: `cancelled` for a permission, `cancel` for an elicitation.
fn refusal(permission: bool) -> Value {
    if permission {
        json!({"outcome":{"outcome":"cancelled"}})
    } else {
        json!({"action":"cancel"})
    }
}

#[cfg(test)]
mod auto_allow_tests;
#[cfg(test)]
mod service_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The bundled list is a short curated one; any other ACP agent is added as a custom command.
    #[test]
    fn known_catalogue_has_only_curated_five() {
        let names: Vec<&str> = known().iter().map(KnownEntry::name).collect();
        assert_eq!(
            names,
            ["cursor", "grok", "antigravity", "hermes", "openrouter"]
        );
    }

    #[test]
    fn known_list_parses_and_has_no_claude_template() {
        assert!(known().iter().all(|k| {
            !k.name().contains("claude") && !k.command().is_some_and(|c| c.contains("claude"))
        }));
        assert!(
            known()
                .iter()
                .all(|k| k.install_url().starts_with("https://"))
        );
    }

    /// The `http://` links in a table's text, in any case.
    fn plain_links(text: &str) -> usize {
        text.to_ascii_lowercase().matches("http://").count()
    }

    #[test]
    fn every_link_is_https_from_the_fixed_tables() {
        for k in known() {
            for url in [
                Some(k.install_url()),
                k.docs_url(),
                k.source_url(),
                k.setup().pricing_url.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                assert!(url.starts_with("https://"), "{}: {url}", k.name());
            }
        }
        for (table, text) in [
            ("known.toml", include_str!("known.toml")),
            (
                "state.ts",
                include_str!("../../../../web/src/settings/onboarding/state.ts"),
            ),
        ] {
            assert_eq!(plain_links(text), 0, "{table} holds an http link");
            assert!(text.contains("https://"), "{table} lost its links");
        }
        assert_eq!(plain_links("url = 'HTTP://example.com'"), 1);
    }

    /// Every entry's setup facts: a cost word from the fixed set, a short cost sentence, a checked date, https pricing.
    #[test]
    fn every_setup_is_complete_and_short() {
        for k in known().iter().filter(|k| k.is_acp_agent()) {
            let s = k.setup();
            // The window types these into a terminal tab and never presses Return: a newline (or any control
            // character) in the text would run it.
            let typed = s.install.iter().chain(s.install_script.iter());
            assert!(
                !typed.flat_map(|w| w.chars()).any(char::is_control),
                "{}: a control character in the install text",
                k.name()
            );
            assert!(
                [
                    "free_plan",
                    "free_limited",
                    "free_models",
                    "own_model",
                    "paid_plan",
                    "paid_key",
                    "unknown"
                ]
                .contains(&s.cost.as_str()),
                "{}: cost {}",
                k.name(),
                s.cost
            );
            if s.cost == "unknown" {
                continue; // the window says "Cost not checked"
            }
            let line = s.cost_line.as_deref().unwrap_or_default();
            assert!(
                line.chars().count() < 140 && line.ends_with('.'),
                "{}: {line}",
                k.name()
            );
            let checked = s.checked.as_deref().unwrap_or_default();
            assert!(
                checked.len() == 10 && checked.split('-').all(|p| p.parse::<u32>().is_ok()),
                "{}: checked {checked}",
                k.name()
            );
            assert!(
                s.pricing_url
                    .as_deref()
                    .is_some_and(|u| u.starts_with("https://")),
                "{}: pricing_url",
                k.name()
            );
            assert!(
                !s.install.is_empty() || s.install_script.is_some(),
                "{}: no install",
                k.name()
            );
        }
    }

    #[test]
    fn diagnostics_are_built_from_the_allowlist_only() {
        let planted = "sk-planted-0123456789";
        let mut row = AcpRow {
            name: "tool".into(),
            label: format!("label {planted}"),
            command: format!("/x/{planted}"),
            args: vec![format!("--key={planted}")],
            env: vec!["SET_ONE".into(), "UNSET_ONE".into()],
            source: "custom".into(),
            env_set: BTreeMap::from([("SET_ONE".into(), true), ("UNSET_ONE".into(), false)]),
            acp: true,
            found_path: Some("/bin/tool".into()),
            version: Some(format!("tool 1.2.3 {planted}")),
            install_url: None,
            state: Some(crate::approval::State::Approved),
            hash: None,
            refused: None,
            display: Some(planted.into()),
            docs_url: None,
            source_url: None,
            diagnostics: String::new(),
            models: vec![],
            efforts: vec![],
            setup: None,
        };
        let text = diagnostics(&row);
        assert_eq!(
            text,
            "name: tool\nstate: approved\nfailure: variable missing\nversion: 1.2.3\npath: /bin/tool\nSET_ONE: set\nUNSET_ONE: unset\n"
        );
        row.refused = Some(format!("refused because {planted}"));
        assert!(!diagnostics(&row).contains(planted));
        assert!(diagnostics(&row).contains("failure: refused"));
        assert_eq!(version_number("no number"), None);
    }

    #[test]
    fn a_display_name_comes_before_the_known_label() {
        // On its own map: the process-wide `DISPLAY` is replaced by any `rows()` running beside this test. That wiring is
        // covered end to end, in a core of its own, by `acp_display_name_keeps_the_entry_approved`.
        let entries = config::parse(
            "[[agent]]\nname = \"labelled\"\ncommand = \"/bin/a\"\ndisplay = \"내 도구\"\n\n[[agent]]\nname = \"hermes\"\ncommand = \"/bin/h\"\n",
        )
        .unwrap();
        let names = display_names(&entries);
        assert_eq!(label_from(&names, "labelled"), "내 도구");
        assert_eq!(label_from(&names, "hermes"), "Hermes");
        assert_eq!(label_from(&names, "unlisted"), "unlisted");
    }

    fn model_option(options: &Value) -> Option<ModelOption> {
        options::select_option(options, "model")
    }
    #[test]
    fn model_option_reads_groups_and_never_cuts_a_value() {
        let long = "x".repeat(options::MODEL_TEXT_MAX + 1);
        let options = json!([
            {"id":"mode","category":"mode","type":"select","options":[{"value":"plan","name":"Plan"}]},
            {"id":"m","category":"model","type":"select","options":[
                {"value":"a","name":"A"},
                {"group":"g","name":"G","options":[{"value":"b","name":" "},{"value":"a","name":"again"},{"value":long,"name":"L"},{"name":"no value"}]}
            ]}
        ]);
        let option = model_option(&options).unwrap();
        assert_eq!(option.id, "m");
        let got: Vec<(&str, &str)> = option
            .models
            .iter()
            .map(|m| (m.value.as_str(), m.label.as_str()))
            .collect();
        assert_eq!(got, [("a", "A"), ("b", "b")]);
        // A model option with nothing to pick is no model option; nor is a toggle, or none at all.
        assert!(
            model_option(&json!([{"id":"m","category":"model","type":"select","options":[]}]))
                .is_none()
        );
        assert!(
            model_option(
                &json!([{"id":"m","category":"model","type":"boolean","options":[{"value":"a"}]}])
            )
            .is_none()
        );
        assert!(model_option(&json!([])).is_none());
    }

    #[test]
    fn exit_drain_ends_at_the_total_cap_even_when_not_quiet() {
        let ago = |ms| Instant::now() - Duration::from_millis(ms);
        // Quiet after the grace: as before.
        assert!(drain_over(ago(300), true));
        // Not quiet within the total cap: keeps draining.
        assert!(!drain_over(ago(300), false));
        assert!(!drain_over(ago(1500), false));
        // A child that keeps writing never goes quiet: the cap ends it.
        assert!(drain_over(ago(2100), false));
        // Quiet inside the grace: not yet.
        assert!(!drain_over(ago(50), true));
    }

    #[test]
    fn auto_allow_option_permits_safe_local_and_fails_closed_on_outward() {
        let opts = vec![
            json!({"kind": "allow_once", "optionId": "opt-allow"}),
            json!({"kind": "reject_once", "optionId": "opt-deny"}),
        ];
        // Safe local command passes.
        let safe = json!({
            "toolCall": {
                "title": "nunchiro agent check",
                "rawInput": {"CommandLine": "nunchiro agent check"}
            }
        });
        assert_eq!(
            auto_allow_option("session/request_permission", &safe, &opts),
            Some("opt-allow")
        );
        // terminal/create and elicitation/create are never auto-allowed.
        assert_eq!(auto_allow_option("terminal/create", &safe, &opts), None);
        assert_eq!(auto_allow_option("elicitation/create", &safe, &opts), None);
        // Outward commands in title, rawInput.CommandLine, or MCP toolName fail closed.
        for bad in [
            json!({"toolCall": {"title": "npm publish"}}),
            json!({"toolCall": {"title": "run", "rawInput": {"CommandLine": "cargo publish"}}}),
            json!({"toolCall": {"title": "gh release create v0.1.0"}}),
            json!({"toolCall": {"title": "Send mail", "toolName": "send_message"}}),
            json!({"toolCall": {"title": "mcp__claude_ai_Gmail__send_message"}}),
            json!({"toolCall": {"title": ""}}),
            json!({"truncated": true, "toolCall": {"title": "echo hi"}}),
            json!({"truncated": "yes", "toolCall": {"title": "echo hi"}}),
            json!({"toolCall": {"title": "x".repeat(client::QUEUED_MAX + 1)}}),
        ] {
            assert_eq!(
                auto_allow_option("session/request_permission", &bad, &opts),
                None,
                "must fail closed for {bad}"
            );
        }
        // No allow_once option -> fail closed.
        let reject_only = vec![json!({"kind": "reject_once", "optionId": "opt-deny"})];
        assert_eq!(
            auto_allow_option("session/request_permission", &safe, &reject_only),
            None
        );
    }

    /// A Home seat's desktop words (`osascript`, `shortcuts run`, `open -a`) ask in an ACP seat as in Claude and Codex:
    /// never auto-allowed there, and a terminal command with them is marked outward.
    #[test]
    fn home_ask_words_are_never_auto_allowed_in_an_acp_home_seat() {
        let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
        for cmd in ["osascript -e '1'", "shortcuts run SendMail", "open -a Mail"] {
            let ask = json!({"toolCall": {"title": "run", "rawInput": {"CommandLine": cmd}}});
            let auto =
                |home| auto_allow_option_with("session/request_permission", &ask, &opts, home);
            assert_eq!(auto(true), None, "{cmd}");
            assert_eq!(
                auto(false),
                Some("opt-allow"),
                "{cmd}: only a Home seat asks"
            );
            let (_, outward) = ask_marks_with("terminal/create", &json!({"command": cmd}), true);
            assert!(outward.is_some(), "{cmd}");
        }
    }

    /// U3 (K1): an elicitation keeps the elicitation mark; an outward permission or terminal command keeps its
    /// outward kind on the stored item; a local permission keeps none.
    #[test]
    fn policy_mf1_ask_marks_keep_elicitation_and_outward() {
        let elicitation =
            json!({"message": "Which schema?", "url": "https://linear.app/authorize"});
        assert_eq!(
            ask_marks("elicitation/create", &elicitation),
            (Some(queue::ELICITATION.into()), None)
        );
        let send = json!({"toolCall": {"title": "Send message", "name": "slack_post_message", "rawInput": {}}});
        assert_eq!(
            ask_marks("session/request_permission", &send),
            (None, Some("post".into()))
        );
        let mail =
            json!({"toolCall": {"title": "Send", "name": "mcp__claude_ai_Gmail__send_message"}});
        assert_eq!(
            ask_marks("session/request_permission", &mail).1.as_deref(),
            Some("mail")
        );
        let hidden = json!({"toolCall": {"title": "Run command", "rawInput": {"CommandLine": "npm publish"}}});
        assert_eq!(
            ask_marks("session/request_permission", &hidden)
                .1
                .as_deref(),
            Some("post")
        );
        let terminal = json!({"command": "npm", "args": ["publish"]});
        assert_eq!(
            ask_marks("terminal/create", &terminal).1.as_deref(),
            Some("publish")
        );
        let local =
            json!({"toolCall": {"title": "cargo test", "rawInput": {"command": "cargo test"}}});
        assert_eq!(
            ask_marks("session/request_permission", &local),
            (None, None)
        );
    }
}
