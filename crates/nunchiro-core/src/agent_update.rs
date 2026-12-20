//! Ticket 358: a tool's update and its new-version mark. `TABLE` is the only place an update command or a latest-version
//! source exists: Rust, one entry per tool, each confirmed in that tool's own docs, selected by the `Tool` enum alone. A
//! command is an argument array run without a shell, and nothing from the network, the window or a settings file reaches
//! it. An entry runs only when the installed binary's real path proves the install kind the command updates; a Homebrew
//! or npm Claude would otherwise run the wrong updater.
//!
//! Behaviour taken from T3 Code (no code): apps/server/src/provider/providerMaintenanceRunner.ts (5-minute cap, capped
//! output, sampled text, unchanged versus succeeded) and packages/provider-core/src/server/ProviderLatestVersions.ts
//! (1 h for a found version, 1 min for a missing one). T3 has no cancel; that part is ours. Update groups share the
//! sign-in records folder, so `account_signin::sweep` ends what a crashed core left.
use crate::{
    account_signin as signin,
    api::{Reply, Request, Response},
    firstrun,
    themes_online::Client,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Claude,
    Codex,
    Gemini,
    Opencode,
    Goose,
    Aider,
    Cursor,
    Grok,
    Antigravity,
    AntigravityRuntime,
}

/// The install an update command belongs to, proved from the binary's real path.
enum Install {
    /// The real path is at or under this folder of the user's home; the tool updates itself.
    Under(&'static str),
    /// The real path is inside `<prefix>/lib/node_modules/<package>/`; `<prefix>/bin/npm` runs the arguments.
    NpmGlobal(&'static str),
}

struct Update {
    args: &'static [&'static str],
    install: Install,
}

struct Entry {
    tool: Tool,
    binary: &'static str,
    /// One command per install kind it is confirmed for in the tool's own docs; the first whose install the binary's
    /// real path proves runs. Empty: no confirmed command, so no update.
    update: &'static [Update],
    /// The npm package whose `latest` the tool's docs name; `None`: no confirmed source, so no mark.
    latest: Option<&'static str>,
}

const TABLE: &[Entry] = &[
    // code.claude.com/docs/en/cli-reference and /setup: `claude update`; the launcher links into this folder.
    Entry {
        tool: Tool::Claude,
        binary: "claude",
        update: &[Update {
            args: &["update"],
            install: Install::Under(".local/share/claude"),
        }],
        latest: Some("@anthropic-ai/claude-code"),
    },
    // developers.openai.com/codex/cli/reference: `codex update` for the standalone installer's tree; the README's
    // `npm install -g @openai/codex` for an npm global install. A Homebrew Cask install is never updated here.
    Entry {
        tool: Tool::Codex,
        binary: "codex",
        update: &[
            Update {
                args: &["update"],
                install: Install::Under(".codex/packages/standalone"),
            },
            Update {
                args: &["install", "-g", "@openai/codex@latest"],
                install: Install::NpmGlobal("@openai/codex"),
            },
        ],
        latest: Some("@openai/codex"),
    },
    // github.com/google-gemini/gemini-cli README.
    Entry {
        tool: Tool::Gemini,
        binary: "gemini",
        update: &[Update {
            args: &["install", "-g", "@google/gemini-cli@latest"],
            install: Install::NpmGlobal("@google/gemini-cli"),
        }],
        latest: Some("@google/gemini-cli"),
    },
    // github.com/anomalyco/opencode README.
    Entry {
        tool: Tool::Opencode,
        binary: "opencode",
        update: &[Update {
            args: &["i", "-g", "@opencode/cli@latest"],
            install: Install::NpmGlobal("@opencode/cli"),
        }],
        latest: Some("@opencode/cli"),
    },
    // goose-docs.ai/docs/guides/goose-cli-commands: `goose update`; download_cli.sh installs this file.
    Entry {
        tool: Tool::Goose,
        binary: "goose",
        update: &[Update {
            args: &["update"],
            install: Install::Under(".local/bin/goose"),
        }],
        latest: None,
    },
    // cursor.com/docs/cli/installation: `agent update`; cursor.com/install links the launcher into this folder.
    Entry {
        tool: Tool::Cursor,
        binary: "agent",
        update: &[Update {
            args: &["update"],
            install: Install::Under(".local/share/cursor-agent/versions"),
        }],
        latest: None,
    },
    Entry {
        tool: Tool::Aider,
        binary: "aider",
        update: &[],
        latest: None,
    },
    Entry {
        tool: Tool::Grok,
        binary: "grok",
        update: &[],
        latest: None,
    },
    Entry {
        tool: Tool::Antigravity,
        binary: "agy",
        update: &[],
        latest: None,
    },
];
/// The most other installs one row lists.
const ALSO_MAX: usize = 3;

/// What the window shows for one tool found on the PATH.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "AgentUpdateRow"))]
pub struct Row {
    pub tool: Tool,
    pub path: String,
    pub installed: Option<String>,
    pub latest: Option<String>,
    /// `latest` is strictly above `installed`.
    pub newer: bool,
    pub can_update: bool,
    /// Display text for 명령 복사, only when `can_update`. The runner never reads it; `start` takes the tool alone.
    pub command: Option<String>,
    /// Tools naming the same installer must not update at once (`start` refuses the second); `None`: the tool updates itself.
    pub installer: Option<String>,
    /// Pinned download size in bytes for a managed runtime row; absent for CLI rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Other programs of this name on the core's PATH (distinct real files, at most 3), which the row does not use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Also>,
    /// The Homebrew Cask that installed the row's binary: the window shows the cask's own update command as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cask: Option<String>,
    pub run: Option<View>,
}

/// One more program of the row's name on the PATH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "AgentUpdateAlso"))]
pub struct Also {
    pub path: String,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "AgentUpdateView"))]
pub struct View {
    pub phase: Phase,
    /// The last line the updater printed, sampled; installers report no percent.
    pub text: String,
    pub reason: Option<Reason>,
    pub code: Option<i32>,
    /// Bytes downloaded so far (managed runtime install only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_bytes: Option<u64>,
    /// Expected total bytes (managed runtime install only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
}

/// A finished update that worked or was cancelled has no run: the row is back on its version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "AgentUpdatePhase"))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Running,
    Failed,
    /// The command exited 0 but the version did not change.
    Unchanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "AgentUpdateReason"))]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Exited,
    TimedOut,
    StartFailed,
}

struct Run {
    view: View,
    /// The updater's process group while its leader is not yet reaped (so the id cannot have been reused).
    group: Option<i32>,
    cancel: bool,
    /// A failed or unchanged run stays until the next start or a core restart.
    ended: bool,
    npm: bool,
    /// Started automatically while idle; failures log quietly and clear the run row.
    auto: bool,
}

struct Info {
    path: String,
    installed: Option<String>,
    latest: Option<String>,
    can_update: bool,
    command: Option<String>,
    installer: Option<String>,
    also: Vec<Also>,
    cask: Option<String>,
}

#[derive(Default)]
struct Store {
    runs: HashMap<Tool, Run>,
    info: HashMap<Tool, Info>,
    latest: HashMap<Tool, (Option<String>, Instant)>,
    auto_attempted: HashMap<Tool, String>,
    auto_checked_at: Option<Instant>,
    reading: bool,
    read_at: Option<Instant>,
    /// An update ended during a read, so that read's versions may be old.
    stale: bool,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

const TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(100);
const SAMPLE: Duration = Duration::from_secs(1);
const MAX_TEXT: usize = 200;
const READ_EVERY: Duration = Duration::from_secs(30);
const AUTO_CHECK_EVERY: Duration = Duration::from_secs(5);
const FOUND_FOR: Duration = Duration::from_secs(3600);

/// Settings > Providers: opt-in automatic updates for supported tools when idle (off by default).
pub(crate) const AUTO_UPDATE_IDLE_KEY: &str = "providers.auto_update_idle";
/// Settings > Providers: list of disabled provider ids (e.g. `["claude", "codex"]`).
pub(crate) const AGENTS_OFF_KEY: &str = "agents.off";

/// Fail-closed read for `providers.auto_update_idle`: only explicit JSON `true` enables it.
pub(crate) fn auto_update_idle_enabled(value: Option<&serde_json::Value>) -> bool {
    matches!(value, Some(serde_json::Value::Bool(true)))
}

/// Validates a `QuitSettings` write to `providers.auto_update_idle` (null clears to default off).
pub(crate) fn check_auto_update_idle(value: &serde_json::Value) -> Result<(), String> {
    match value {
        serde_json::Value::Null | serde_json::Value::Bool(_) => Ok(()),
        _ => Err(format!("{AUTO_UPDATE_IDLE_KEY}: expected true or false")),
    }
}

/// Whether `tool` is disabled via the `agents.off` feature list.
pub(crate) fn tool_is_disabled(tool: Tool, value: Option<&serde_json::Value>) -> bool {
    let Some(list) = value.and_then(serde_json::Value::as_array) else {
        return false;
    };
    let id = match tool {
        Tool::Claude => "claude",
        Tool::Codex => "codex",
        Tool::Gemini => "gemini",
        Tool::Opencode => "opencode",
        Tool::Goose => "goose",
        Tool::Aider => "aider",
        Tool::Cursor => "cursor",
        Tool::Grok => "grok",
        Tool::Antigravity | Tool::AntigravityRuntime => "antigravity",
    };
    list.iter().any(|item| item.as_str() == Some(id))
}

fn acp_command(home: &Path, name: &str) -> Option<String> {
    if let Ok(entries) = crate::acp::config::load(home)
        && let Some(entry) = entries.into_iter().find(|e| e.name == name)
    {
        return Some(entry.command);
    }
    crate::acp::config::known_command(name)
        .or_else(|| legacy_known_command(name))
        .map(str::to_string)
}

/// Names that left `known.toml`. A live session can still carry one with no `agents.toml`, and its tool must not be
/// updated under it.
fn legacy_known_command(name: &str) -> Option<&'static str> {
    match name {
        "gemini" => Some("gemini"),
        "goose" => Some("goose"),
        "aider" => Some("aider"),
        "opencode" | "kimi" | "glm" | "openrouter" => Some("opencode"),
        _ => None,
    }
}

fn command_basename(command: &str) -> Option<&str> {
    Path::new(command).file_name().and_then(|s| s.to_str())
}

fn tool_matches_session_with_cmd(
    home: &Path,
    tool: Tool,
    kind: crate::api::AgentKind,
    acp_agent: Option<&str>,
    acp_cmd: Option<&str>,
) -> bool {
    use crate::api::AgentKind;
    match kind {
        AgentKind::Claude => tool == Tool::Claude,
        AgentKind::Codex => tool == Tool::Codex,
        AgentKind::Shell => false,
        AgentKind::Acp => match tool {
            Tool::AntigravityRuntime => {
                acp_agent == Some("antigravity")
                    || acp_cmd.is_some_and(|cmd| {
                        crate::acp::antigravity_runtime::is_in_runtime(home, cmd)
                    })
            }
            _ => acp_cmd.and_then(command_basename) == Some(entry(tool).binary),
        },
    }
}

/// Whether a session of `(kind, acp_agent)` runs `tool` (so updating `tool` must wait until idle).
/// Looks up live ACP agents in `agents.toml` (falling back to `known.toml`) and compares command
/// basenames against `entry(tool).binary`, so `openrouter` or custom agents running
/// a shared binary block updates of that tool.
pub(crate) fn tool_matches_session(
    home: &Path,
    tool: Tool,
    kind: crate::api::AgentKind,
    acp_agent: Option<&str>,
) -> bool {
    let acp_cmd = (kind == crate::api::AgentKind::Acp)
        .then(|| acp_agent.and_then(|name| acp_command(home, name)))
        .flatten();
    tool_matches_session_with_cmd(home, tool, kind, acp_agent, acp_cmd.as_deref())
}

/// Refuses starting a new session of a tool while its update or managed runtime install is running.
pub(crate) fn check_not_updating_start(
    home: &Path,
    start: &crate::api::StartSession,
) -> Result<(), String> {
    let acp_agent = (start.kind == crate::api::AgentKind::Acp)
        .then(|| start.args.first().map(String::as_str))
        .flatten();
    check_not_updating(home, start.kind, acp_agent)
}

/// Refuses starting a new session of a tool while its update or managed runtime install is running.
pub(crate) fn check_not_updating(
    home: &Path,
    kind: crate::api::AgentKind,
    acp_agent: Option<&str>,
) -> Result<(), String> {
    let running_tools: Vec<Tool> = with(|s| {
        s.runs
            .iter()
            .filter(|(_, r)| !r.ended)
            .map(|(t, _)| *t)
            .collect()
    })
    .unwrap_or_default();
    if running_tools.is_empty() {
        return Ok(());
    }
    let acp_cmd = (kind == crate::api::AgentKind::Acp)
        .then(|| acp_agent.and_then(|name| acp_command(home, name)))
        .flatten();
    if running_tools
        .into_iter()
        .any(|tool| tool_matches_session_with_cmd(home, tool, kind, acp_agent, acp_cmd.as_deref()))
    {
        return Err("this tool is updating; wait until the update finishes".into());
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn set_test_running(tool: Tool, running: bool) {
    let _ = with(|s| {
        if running {
            s.runs.insert(
                tool,
                Run {
                    view: View {
                        phase: Phase::Running,
                        text: String::new(),
                        reason: None,
                        code: None,
                        done_bytes: None,
                        total_bytes: None,
                    },
                    group: None,
                    cancel: false,
                    ended: false,
                    npm: false,
                    auto: false,
                },
            );
        } else {
            s.runs.remove(&tool);
        }
    });
}
const MISSING_FOR: Duration = Duration::from_secs(60);
const LOOKUP_TOTAL: Duration = Duration::from_secs(8);
/// The largest `latest` answer read; a package's manifest is a few KB.
const LATEST_CAP: usize = 256 * 1024;

fn with<T>(f: impl FnOnce(&mut Store) -> T) -> Result<T, String> {
    let mut guard = STORE.lock().map_err(|_| "update list unavailable")?;
    Ok(f(guard.get_or_insert_with(Store::default)))
}

fn entry(tool: Tool) -> &'static Entry {
    TABLE
        .iter()
        .find(|e| e.tool == tool)
        .expect("every tool has a table entry")
}

/// Updates that have not ended; an unreadable list counts as one, so a core swap waits rather than cuts one.
pub(crate) fn running() -> usize {
    with(|s| s.runs.values().filter(|r| !r.ended).count()).unwrap_or(1)
}

/// Whether `tool` has an update or runtime install currently running.
pub(crate) fn is_running(tool: Tool) -> bool {
    with(|s| s.runs.get(&tool).is_some_and(|r| !r.ended)).unwrap_or(true)
}

/// The core is stopping: every update's group goes now, and live jobs finish cleaning up.
pub(crate) fn stop_all() {
    let _ = with(|s| {
        for run in s.runs.values_mut() {
            run.cancel = true;
            if let Some(group) = run.group.take() {
                unsafe { libc::killpg(group, libc::SIGKILL) };
            }
        }
    });
    let until = Instant::now() + POLL * 20;
    while running() > 0 && Instant::now() < until {
        thread::sleep(POLL);
    }
}

/// Owner and window only: `check_agent`, the remote list and the browser role refuse these before this runs.
pub(crate) fn handle(
    home: &Path,
    request: Request,
    auto_update_idle: bool,
    has_live_session: impl Fn(Tool) -> bool,
) -> Response {
    match request {
        Request::AgentUpdateStart { tool } => start(home, tool),
        Request::AgentUpdateCancel { tool } => with(|s| {
            let run = s
                .runs
                .get_mut(&tool)
                .filter(|r| !r.ended)
                .ok_or("no update is running")?;
            run.cancel = true;
            Ok(Reply::Ack)
        })?,
        Request::AgentUpdateState => state(home, auto_update_idle, has_live_session),
        _ => Err("not an update request".into()),
    }
}

/// Periodic tick hook: when opt-in idle auto-update is on, check at most every `AUTO_CHECK_EVERY` and start one idle update.
pub(crate) fn maybe_auto_update(home: &Path, tool_blocked: impl Fn(Tool) -> bool) {
    if signin::running() > 0 {
        return;
    }
    let due = with(|s| {
        if s.auto_checked_at
            .is_some_and(|t| t.elapsed() < AUTO_CHECK_EVERY)
        {
            return false;
        }
        s.auto_checked_at = Some(Instant::now());
        true
    })
    .unwrap_or(false);
    if due {
        let _ = state(home, true, tool_blocked);
    }
}

/// Picks at most one tool eligible for idle auto-update (confirmed official updater, no cask, not blocked/busy).
fn pick_idle_auto_update(
    home: &Path,
    rows: &[Row],
    tool_blocked: impl Fn(Tool) -> bool,
    attempted: &HashMap<Tool, String>,
) -> Option<(Tool, String)> {
    for row in rows {
        let confirmed_updater = match row.tool {
            Tool::AntigravityRuntime => {
                row.installed.is_some()
                    && crate::acp::antigravity_runtime::is_approved_managed_entry(home)
            }
            _ => row.command.is_some(),
        };
        let tidy_busy = row.tool == Tool::Claude && crate::team::tidy_is_running();
        if !row.newer
            || !row.can_update
            || row.cask.is_some()
            || row.run.is_some()
            || !confirmed_updater
            || tidy_busy
            || tool_blocked(row.tool)
        {
            continue;
        }
        let Some(latest) = row.latest.as_deref() else {
            continue;
        };
        if attempted.get(&row.tool).map(String::as_str) == Some(latest) {
            continue;
        }
        return Some((row.tool, latest.to_string()));
    }
    None
}

fn run_idle_auto_update_plan(
    home: &Path,
    rows: &[Row],
    busy: bool,
    tool_blocked: impl Fn(Tool) -> bool,
    claim: impl FnOnce(Box<dyn FnOnce(&mut HashMap<Tool, String>) -> Option<Tool> + '_>) -> Option<Tool>,
    launch: impl FnOnce(Tool) -> Result<(), String>,
) -> Option<Tool> {
    if busy {
        return None;
    }
    let tool = claim(Box::new(|attempted| {
        let (tool, latest) = pick_idle_auto_update(home, rows, &tool_blocked, attempted)?;
        attempted.insert(tool, latest);
        Some(tool)
    }))?;
    match launch(tool) {
        Ok(()) => Some(tool),
        Err(err) => {
            eprintln!("agent auto-update {tool:?}: {err}");
            None
        }
    }
}

fn trigger_idle_auto_update(home: &Path, rows: &mut [Row], tool_blocked: impl Fn(Tool) -> bool) {
    let started = run_idle_auto_update_plan(
        home,
        rows,
        signin::running() > 0,
        tool_blocked,
        |f| with(|s| f(&mut s.auto_attempted)).ok().flatten(),
        |tool| start_with_mode(home, tool, true).map(|_| ()),
    );
    if let Some(tool) = started {
        let run = with(|s| s.runs.get(&tool).map(|r| r.view.clone()))
            .ok()
            .flatten();
        if let Some(row) = rows.iter_mut().find(|r| r.tool == tool) {
            row.run = run;
        }
    }
}

/// The managed runtime's row: `installed` is the active record's version, marked when the pin is newer.
fn runtime_row(home: &Path, archive_bytes: u64, run: Option<View>) -> Row {
    let installed = crate::acp::antigravity_runtime::installed_info(home);
    let latest = crate::acp::antigravity_runtime::VERSION;
    Row {
        tool: Tool::AntigravityRuntime,
        newer: newer(Some(latest), installed.as_ref().map(|(_, v)| v.as_str())),
        path: installed
            .as_ref()
            .map(|(p, _)| p.clone())
            .unwrap_or_default(),
        installed: installed.map(|(_, v)| v),
        latest: Some(latest.into()),
        can_update: true,
        command: None,
        installer: None,
        size_bytes: Some(archive_bytes),
        also: vec![],
        cask: None,
        run,
    }
}

fn state(home: &Path, auto_update_idle: bool, has_live_session: impl Fn(Tool) -> bool) -> Response {
    let runtime_asset = crate::acp::antigravity_runtime::current_asset();
    // Read before the lock: `agents.toml` and the runtime folder, never the update list.
    let runtime = runtime_asset.map(|asset| runtime_row(home, asset.archive_bytes, None));
    let (mut rows, checked) = with(|s| {
        if !s.reading && s.read_at.is_none_or(|t| t.elapsed() >= READ_EVERY) {
            s.reading = true;
            s.stale = false;
            thread::spawn(read_all);
        }
        let mut rows: Vec<Row> = TABLE
            .iter()
            .filter_map(|e| {
                let info = s.info.get(&e.tool)?;
                Some(Row {
                    tool: e.tool,
                    path: info.path.clone(),
                    installed: info.installed.clone(),
                    latest: info.latest.clone(),
                    newer: newer(info.latest.as_deref(), info.installed.as_deref()),
                    can_update: info.can_update,
                    command: info.command.clone(),
                    installer: info.installer.clone(),
                    size_bytes: None,
                    also: info.also.clone(),
                    cask: info.cask.clone(),
                    run: s.runs.get(&e.tool).map(|r| r.view.clone()),
                })
            })
            .collect();
        if let Some(mut row) = runtime {
            row.run = s
                .runs
                .get(&Tool::AntigravityRuntime)
                .map(|r| r.view.clone());
            rows.push(row);
        }
        (rows, s.read_at.is_some() || s.stale)
    })?;
    if auto_update_idle {
        trigger_idle_auto_update(home, &mut rows, has_live_session);
    }
    Ok(Reply::AgentUpdates { rows, checked })
}

/// Off the frame loop: each found tool's `--version` (only the table's own name on the PATH, as the Accounts listing
/// runs) and its latest version. A tool that is not installed is never looked up.
fn read_all() {
    let found: Vec<(Tool, Info)> = thread::scope(|scope| {
        let reads: Vec<_> = TABLE
            .iter()
            .map(|e| scope.spawn(move || Some((e.tool, read(e)?))))
            .collect();
        reads
            .into_iter()
            .filter_map(|r| r.join().ok().flatten())
            .collect()
    });
    let _ = with(|s| {
        s.info = found.into_iter().collect();
        s.reading = false;
        s.read_at = (!s.stale).then(Instant::now);
    });
}

fn read(e: &Entry) -> Option<Info> {
    let path = firstrun::on_path(e.binary)?;
    let proven = program(e, &path).map(|(_, update)| update);
    Some(Info {
        installed: installed(&path),
        latest: e.latest.and_then(|package| latest(e.tool, package)),
        can_update: proven.is_some(),
        command: proven.map(|update| command(e, update)),
        installer: proven.and_then(installer),
        also: std::env::var_os("PATH")
            .map(|paths| also_on_path(&paths, e.binary, &path))
            .unwrap_or_default(),
        cask: proven.is_none().then(|| cask(&path)).flatten(),
        path: path.display().to_string(),
    })
}

/// The table's command as words to read or paste.
fn command(e: &Entry, update: &Update) -> String {
    let program = installer(update).unwrap_or_else(|| e.binary.to_string());
    format!("{program} {}", update.args.join(" "))
}

fn installer(update: &Update) -> Option<String> {
    match update.install {
        Install::NpmGlobal(_) => Some("npm".into()),
        Install::Under(_) => None,
    }
}

/// The Homebrew Cask a binary's real path is inside (`<prefix>/Caskroom/<token>/`), when the token is plain words.
/// Nunchiro never runs brew: the window only shows the cask's own command.
fn cask(found: &Path) -> Option<String> {
    let real = fs::canonicalize(found).ok()?;
    let mut parts = real.components().map(|c| c.as_os_str().to_str());
    parts.by_ref().find(|p| *p == Some("Caskroom"))?;
    let token = parts.next()??;
    token
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        .then(|| token.to_string())
}

/// Up to `ALSO_MAX` other executables called `binary` on `paths`, one per real file and none that is `used`'s, each
/// with its `--version` (absolute folders only, as `firstrun::in_paths`).
fn also_on_path(paths: &std::ffi::OsStr, binary: &str, used: &Path) -> Vec<Also> {
    use std::os::unix::fs::PermissionsExt;
    let mut seen: Vec<PathBuf> = fs::canonicalize(used).into_iter().collect();
    let mut out = vec![];
    for dir in std::env::split_paths(paths).filter(|d| d.is_absolute()) {
        let found = dir.join(binary);
        let Ok(real) = fs::canonicalize(&found) else {
            continue;
        };
        let runnable =
            fs::metadata(&real).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        if !runnable || seen.contains(&real) {
            continue;
        }
        seen.push(real);
        out.push(Also {
            version: installed(&found),
            path: found.display().to_string(),
        });
        if out.len() == ALSO_MAX {
            break;
        }
    }
    out
}

fn installed(path: &Path) -> Option<String> {
    let text = firstrun::version(path)?;
    text.split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| parts(t).is_some())
        .map(str::to_string)
}

/// A strict dotted version: 2 to 4 numeric parts and nothing else. All that is ever taken from a lookup's answer.
fn parts(version: &str) -> Option<[u64; 4]> {
    let mut out = [0; 4];
    let mut count = 0;
    for part in version.split('.') {
        if count == 4
            || part.is_empty()
            || part.len() > 9
            || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        out[count] = part.parse().ok()?;
        count += 1;
    }
    (count >= 2).then_some(out)
}

fn newer(latest: Option<&str>, installed: Option<&str>) -> bool {
    match (latest.and_then(parts), installed.and_then(parts)) {
        (Some(latest), Some(installed)) => latest > installed,
        _ => false,
    }
}

fn latest(tool: Tool, package: &str) -> Option<String> {
    let cached = with(|s| s.latest.get(&tool).cloned()).ok().flatten();
    if let Some((value, at)) = cached {
        let keep = if value.is_some() {
            FOUND_FOR
        } else {
            MISSING_FOR
        };
        if at.elapsed() < keep {
            return value;
        }
    }
    let value = fetch_latest(package);
    let _ = with(|s| s.latest.insert(tool, (value.clone(), Instant::now())));
    value
}

/// HTTPS only, no redirects, a byte cap and a deadline (`Client::get`).
fn fetch_latest(package: &str) -> Option<String> {
    let client = Client::new(&registry(), LOOKUP_TOTAL).ok()?;
    let body = client.get(&format!("{package}/latest"), LATEST_CAP).ok()?;
    let answer: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let version = answer.get("version")?.as_str()?;
    parts(version).map(|_| version.to_string())
}

/// The npm registry. A debug build's tests may name a fake; `Client` still takes only https or debug-build loopback.
fn registry() -> String {
    if cfg!(debug_assertions)
        && let Ok(origin) = std::env::var("NUNCHIRO_UPDATE_REGISTRY")
    {
        return origin;
    }
    "https://registry.npmjs.org/".into()
}

/// The program that updates this install and the command it runs: the entry's first command whose install kind the
/// binary's real path proves.
fn program(e: &Entry, found: &Path) -> Option<(PathBuf, &'static Update)> {
    let real = fs::canonicalize(found).ok()?;
    e.update
        .iter()
        .find_map(|update| Some((proves(update, &real, found)?, update)))
}

fn proves(update: &Update, real: &Path, found: &Path) -> Option<PathBuf> {
    match update.install {
        Install::Under(folder) => {
            let home = PathBuf::from(std::env::var_os("HOME")?);
            // A link here would make its target (a Homebrew binary, say) count as this install.
            if fs::symlink_metadata(home.join(folder)).ok()?.is_symlink() {
                return None;
            }
            let root = fs::canonicalize(home.join(folder)).ok()?;
            real.starts_with(root).then(|| found.to_path_buf())
        }
        Install::NpmGlobal(package) => {
            let (prefix, _) = real
                .to_str()?
                .split_once(&format!("/lib/node_modules/{package}/"))?;
            firstrun::in_paths(Path::new(prefix).join("bin").as_os_str(), "npm")
        }
    }
}

fn start(home: &Path, tool: Tool) -> Response {
    start_with_mode(home, tool, false)
}

fn start_with_mode(home: &Path, tool: Tool, auto: bool) -> Response {
    if tool == Tool::AntigravityRuntime {
        return start_antigravity_runtime(home, auto);
    }
    let e = entry(tool);
    if e.update.is_empty() {
        return Err("no confirmed update command for this tool".into());
    }
    let found = firstrun::on_path(e.binary).ok_or("this tool is not installed")?;
    let (program, update) =
        program(e, &found).ok_or("this install is not one its update command is for")?;
    let npm = matches!(update.install, Install::NpmGlobal(_));
    // Before the run is recorded: a failure after it would leave a run that never ends (Q9 ja-J16-1).
    let home = fs::canonicalize(home).map_err(|e| e.to_string())?;
    with(|s| {
        if s.runs.get(&tool).is_some_and(|r| !r.ended) {
            return Err("this tool is already updating".to_string());
        }
        // Two `npm -g` writing one prefix can leave either package broken.
        if npm && s.runs.values().any(|r| !r.ended && r.npm) {
            return Err("another npm update is running".to_string());
        }
        s.runs.insert(
            tool,
            Run {
                view: View {
                    phase: Phase::Running,
                    text: String::new(),
                    reason: None,
                    code: None,
                    done_bytes: None,
                    total_bytes: None,
                },
                group: None,
                cancel: false,
                ended: false,
                npm,
                auto,
            },
        );
        Ok(())
    })??;
    let args = update.args;
    thread::spawn(move || run(&home, tool, &found, &program, args));
    Ok(Reply::Ack)
}

fn start_antigravity_runtime(home: &Path, auto: bool) -> Response {
    if auto && !crate::acp::antigravity_runtime::is_approved_managed_entry(home) {
        return Err("not a managed Antigravity runtime entry".into());
    }
    let asset = crate::acp::antigravity_runtime::precheck(home)?;
    let home = fs::canonicalize(home).map_err(|e| e.to_string())?;
    with(|s| {
        if s.runs
            .get(&Tool::AntigravityRuntime)
            .is_some_and(|r| !r.ended)
        {
            return Err("Antigravity runtime install is already running".to_string());
        }
        s.runs.insert(
            Tool::AntigravityRuntime,
            Run {
                view: View {
                    phase: Phase::Running,
                    text: "Downloading Antigravity runtime".into(),
                    reason: None,
                    code: None,
                    done_bytes: Some(0),
                    total_bytes: Some(asset.archive_bytes),
                },
                group: None,
                cancel: false,
                ended: false,
                npm: false,
                auto,
            },
        );
        Ok(())
    })??;
    thread::spawn(move || run_antigravity_runtime(&home));
    Ok(Reply::Ack)
}

struct RuntimeHooks;
impl crate::acp::antigravity_runtime::Hooks for RuntimeHooks {
    fn cancelled(&self) -> bool {
        with(|s| {
            s.runs
                .get(&Tool::AntigravityRuntime)
                .is_none_or(|r| r.cancel)
        })
        .unwrap_or(true)
    }
    fn set_group(&self, group: Option<i32>) {
        let _ = with(|s| {
            if let Some(run) = s.runs.get_mut(&Tool::AntigravityRuntime) {
                run.group = group;
                if let Some(pgid) = group
                    && run.cancel
                {
                    unsafe { libc::killpg(pgid, libc::SIGKILL) };
                }
            }
        });
    }
    fn progress(&self, done: Option<u64>, total: Option<u64>, text: &str) {
        let text: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_TEXT)
            .collect();
        let _ = with(|s| {
            if let Some(run) = s.runs.get_mut(&Tool::AntigravityRuntime) {
                run.view.done_bytes = done;
                run.view.total_bytes = total;
                run.view.text = text;
            }
        });
    }
}

struct FinishRuntime(crate::acp::antigravity_runtime::Outcome);
impl Drop for FinishRuntime {
    fn drop(&mut self) {
        use crate::acp::antigravity_runtime::Outcome;
        let _ = with(|s| {
            s.stale = true;
            s.read_at = None;
            let (reason, text) = match &self.0 {
                Outcome::Installed | Outcome::Cancelled => {
                    s.runs.remove(&Tool::AntigravityRuntime);
                    return;
                }
                Outcome::TimedOut => (
                    Some(Reason::TimedOut),
                    "Antigravity runtime install timed out".to_string(),
                ),
                Outcome::Failed(msg) => (Some(Reason::StartFailed), msg.clone()),
            };
            if s.runs
                .get(&Tool::AntigravityRuntime)
                .is_some_and(|run| run.auto)
            {
                eprintln!("agent auto-update AntigravityRuntime: {text}");
                s.runs.remove(&Tool::AntigravityRuntime);
                return;
            }
            if let Some(run) = s.runs.get_mut(&Tool::AntigravityRuntime) {
                run.group = None;
                run.view = View {
                    phase: Phase::Failed,
                    text,
                    reason,
                    code: None,
                    done_bytes: None,
                    total_bytes: None,
                };
                run.ended = true;
            }
        });
    }
}

fn run_antigravity_runtime(home: &Path) {
    let mut finish = FinishRuntime(crate::acp::antigravity_runtime::Outcome::Failed(
        "Antigravity runtime install failed".into(),
    ));
    finish.0 = crate::acp::antigravity_runtime::install(home, &RuntimeHooks);
}

enum End {
    Exited(Option<i32>),
    Cancelled,
    TimedOut,
    StartFailed,
}

fn run(home: &Path, tool: Tool, found: &Path, program: &Path, args: &[&str]) {
    let before = installed(found);
    let (end, text) = update(home, tool, program, args);
    let after = matches!(end, End::Exited(Some(0)))
        .then(|| installed(found))
        .flatten();
    let changed = after.is_some() && after != before;
    let _ = with(|s| {
        s.stale = true;
        s.read_at = None;
        if let (Some(version), Some(info)) = (&after, s.info.get_mut(&tool)) {
            info.installed = Some(version.clone());
        }
        let (phase, reason, code) = match end {
            End::Exited(Some(0)) if changed => {
                s.runs.remove(&tool);
                return;
            }
            End::Cancelled => {
                s.runs.remove(&tool);
                return;
            }
            End::Exited(Some(0)) => (Phase::Unchanged, None, None),
            End::Exited(code) => (Phase::Failed, Some(Reason::Exited), code),
            End::TimedOut => (Phase::Failed, Some(Reason::TimedOut), None),
            End::StartFailed => (Phase::Failed, Some(Reason::StartFailed), None),
        };
        if s.runs.get(&tool).is_some_and(|run| run.auto) {
            eprintln!("agent auto-update {tool:?} ({phase:?}): {text}");
            s.runs.remove(&tool);
            return;
        }
        if let Some(run) = s.runs.get_mut(&tool) {
            run.view = View {
                phase,
                text,
                reason,
                code,
                done_bytes: None,
                total_bytes: None,
            };
            run.ended = true;
        }
    });
}

fn update(home: &Path, tool: Tool, program: &Path, args: &[&str]) -> (End, String) {
    let mut command = crate::process::command(program);
    command.args(args);
    // The env a login gets: the core's, minus the launching session's identity and every account override and key.
    for (k, _) in std::env::vars_os().filter(|(k, _)| crate::sessions::is_parent_session_env(k)) {
        command.env_remove(k);
    }
    for k in crate::sessions::ACCOUNT_ENV
        .iter()
        .chain(&["NUNCHIRO_TOKEN", "NUNCHIRO_SESSION"])
    {
        command.env_remove(k);
    }
    if let Some(user) = std::env::var_os("HOME") {
        command.current_dir(user);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let Ok(child) = command.spawn() else {
        return (End::StartFailed, String::new());
    };
    let record = signin::record(home, child.id() as i32);
    let ended = watch(tool, child);
    if let Some(record) = record {
        record.remove();
    }
    ended
}

/// Runs the updater until it exits, is cancelled or times out. A cancel or timeout ends its whole group.
fn watch(tool: Tool, mut child: Child) -> (End, String) {
    let scan = Arc::new(Mutex::new(String::new()));
    let drains: Vec<_> = [
        child
            .stdout
            .take()
            .map(|o| Box::new(o) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|o| Box::new(o) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|out| {
        let scan = scan.clone();
        thread::spawn(move || signin::drain(out, &scan))
    })
    .collect();
    let group = child.id() as i32;
    let _ = with(|s| {
        if let Some(run) = s.runs.get_mut(&tool) {
            run.group = Some(group);
            // A stop that ran before the group was known could not end it: do it here.
            if run.cancel {
                unsafe { libc::killpg(group, libc::SIGKILL) };
            }
        }
    });
    let started = Instant::now();
    let timeout = signin::wait("NUNCHIRO_UPDATE_TIMEOUT_MS", TIMEOUT);
    let mut sampled = started - SAMPLE;
    let end = loop {
        if signin::exited(&child) {
            break End::Exited(reap(tool, &mut child));
        }
        if with(|s| s.runs.get(&tool).is_none_or(|r| r.cancel)).unwrap_or(true) {
            break stop(tool, &mut child, End::Cancelled);
        }
        if started.elapsed() >= timeout {
            break stop(tool, &mut child, End::TimedOut);
        }
        if sampled.elapsed() >= SAMPLE {
            sampled = Instant::now();
            let text = last_line(&scan);
            let _ = with(|s| {
                if let Some(run) = s.runs.get_mut(&tool) {
                    run.view.text = text;
                }
            });
        }
        thread::sleep(POLL);
    };
    // A child the updater left may hold the pipes open, so the last output gets a moment, not a join.
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until && !drains.iter().all(|d| d.is_finished()) {
        thread::sleep(Duration::from_millis(10));
    }
    (end, last_line(&scan))
}

fn stop(tool: Tool, child: &mut Child, end: End) -> End {
    unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
    reap(tool, child);
    end
}

/// Forgets the group under the lock, then reaps the leader: `stop_all` never signals a reaped (reusable) id.
fn reap(tool: Tool, child: &mut Child) -> Option<i32> {
    let _ = with(|s| s.runs.get_mut(&tool).map(|r| r.group = None));
    child.wait().ok().and_then(|s| s.code())
}

/// The last non-empty output line, without escape sequences or control characters, at most `MAX_TEXT` characters.
fn last_line(scan: &Mutex<String>) -> String {
    let Ok(text) = scan.lock().map(|s| signin::strip_ansi(&s)) else {
        return String::new();
    };
    text.rsplit(['\n', '\r'])
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect()
}

#[cfg(test)]
mod tests;
