//! v1a-06: SSH is user authority; the local core authorizes each session caller first.
pub mod admission; // SET-2
#[cfg(test)]
mod admission_tests;
pub(crate) mod aliases; // v25f
mod channel; // V2-12m-a
pub(crate) mod chat_relay; // REMOTE-CHAT-01
pub mod discovery;
pub mod folder_probe;
pub mod health;
pub mod meta; // SET-2
#[cfg(test)]
mod meta_integration_tests;
pub mod place;
pub mod policy;
pub mod read_only;
#[cfg(test)]
pub(crate) mod refresh_tests;
pub mod routes;
pub(crate) mod settings; // SET-2
pub mod share; // ticket 1050
mod transport;
use crate::{api::*, grants, sessions::Sessions, store};
pub use channel::{
    Channel, ChannelState, PROTOCOL, accepts, control_path, core_in_ssh_login,
    login_session_matters, private_dir, relay_accepts, ssh_login,
};
pub use policy::LinkAccess;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

/// The highest permission a session this Mac starts on a paired machine may run with (T3 Code's access words). A
/// ceiling: below `FullAccess` the core caps that Mac's own stored choice and never passes a skip or bypass flag.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum MachineAccess {
    #[default]
    ApprovalRequired,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}
impl MachineAccess {
    pub(crate) fn is_default(&self) -> bool {
        matches!(self, Self::ApprovalRequired)
    }
}
/// A stored access this build cannot read is the default: a damaged file never widens a machine.
fn access_or_default<'de, D: serde::Deserializer<'de>>(d: D) -> Result<MachineAccess, D::Error> {
    Ok(MachineAccess::deserialize(serde_json::Value::deserialize(d)?).unwrap_or_default())
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    #[serde(default)]
    pub projects: BTreeMap<PathBuf, PathBuf>,
    pub host: Option<String>,
    pub user: Option<String>,
    pub port: Option<u32>,
    // Written only above the default, so an older core still reads a machine that was never raised.
    #[serde(
        default,
        deserialize_with = "access_or_default",
        skip_serializing_if = "MachineAccess::is_default"
    )]
    pub access: MachineAccess,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Caller {
    pub id: String,
    pub project: PathBuf,
    #[serde(default)]
    pub permission_answers: bool,
    /// What outside content the calling session read (`Sessions::read_outside` on its own core): `null` when it read
    /// none. A peer that sends no such field (an older core) is read as one whose caller read another tool's results.
    #[serde(default = "unknown_reads")]
    pub after_reading: Option<crate::team::Source>,
    /// Effective link access cap below `FullAccess` on forwarded starts so peer-local agent configs cannot widen past it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<MachineAccess>,
}
/// `Caller::after_reading` from a peer that does not send it: fails closed.
fn unknown_reads() -> Option<crate::team::Source> {
    Some(crate::team::Source::Tool)
}
fn is_uuid_epoch(bytes: &[u8]) -> bool {
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}
/// DF-01: wire `Caller.id` for a forwarded session caller (`"{epoch}-{lead_id}"`).
pub(crate) fn forwarded_caller_id(epoch: &str, lead_id: &str) -> String {
    format!("{epoch}-{lead_id}")
}
/// DF-01: extract the lead id suffix from a forwarded `Caller.id` (`"{uuid_epoch}-{lead_id}"`).
pub(crate) fn caller_lead_id(forwarded_id: &str) -> Option<&str> {
    let bytes = forwarded_id.as_bytes();
    if bytes.len() <= 37 || bytes[36] != b'-' || !is_uuid_epoch(&bytes[..36]) {
        return None;
    }
    Some(&forwarded_id[37..])
}
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "MachinesStatus"))]
pub struct Status {
    pub machine: String,
    pub status: String,
    pub error: Option<String>,
    // V2-12m-a: the alias' persistent channel, once an owner snapshot started it. Omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<Channel>,
    #[serde(default)]
    pub access: LinkAccess,
    #[serde(default)]
    pub projects: BTreeMap<PathBuf, PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<health::Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<policy::MachinePolicy>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<PathBuf, policy::FolderNote>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub updating_access: bool,
}
#[derive(Clone)]
pub(crate) struct Child {
    pub parent: String,
    pub project: PathBuf,
}
#[derive(Default)]
pub(crate) struct State {
    channels_checked_at: Option<Instant>,
    channels_checked_aliases: Vec<String>,
    channels_checked_store: Option<(u64, SystemTime)>,
    channels_checked_v2: Option<(u64, SystemTime)>,
    channels_checked_error: Option<String>,
    pub callers: BTreeMap<String, Caller>,
    pub children: BTreeMap<(String, String), Child>,
    pub cache: BTreeMap<String, Vec<Session>>,
    // V2-12m-a: aliases whose channel thread runs; a stopping core waits until it is empty.
    pub refreshing: BTreeSet<String>,
    pub cancel: BTreeMap<String, Arc<AtomicBool>>,
    pub next_slot: usize,
    pub forgetting: BTreeSet<String>,
    pub updating_access: BTreeSet<String>,
    pub in_flight_mutations: BTreeMap<String, usize>,
    pub starting: BTreeMap<String, usize>,
    pub unseen_starts: BTreeMap<String, BTreeMap<String, Session>>,
    pub retry: BTreeMap<String, Arc<AtomicBool>>,
    pub pinned: BTreeMap<String, Arc<AtomicBool>>,
    pub last_used: BTreeMap<String, Arc<AtomicU64>>,
    pub channels: BTreeMap<String, Channel>,
    // V2-12m-a: answers sent per alias, until a push no longer holds them (r3: or a second push still does).
    pub answered: BTreeMap<String, BTreeMap<String, channel::Mark>>,
    pub routes: routes::RouteStore,
    pub health: BTreeMap<String, health::Snapshot>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    version: u32,
    machines: Vec<String>,
}
/// V2-12m-a: the relay's reply to a second answer for one item id.
pub const ALREADY_ANSWERED: &str = "already answered";
pub fn valid_alias(alias: &str) -> Result<(), String> {
    if alias.is_empty()
        || alias.len() > 128
        || alias.starts_with('-')
        // "." or ".." would name a folder, not a file, as known_hosts.d/<alias> (ticket 1050).
        || alias.bytes().all(|b| b == b'.')
        || !alias
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return Err("invalid machine alias".into());
    }
    Ok(())
}
pub(crate) fn known(home: &Path) -> Result<Vec<String>, String> {
    #[cfg(test)]
    refresh_tests::record(home, false);
    let bytes = match crate::store::read_regular(&home.join("machines.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let data: Known =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid machines store: {e}"))?;
    if data.version != 1 {
        return Err("unsupported machines store version".into());
    }
    let mut seen = BTreeSet::new();
    for alias in &data.machines {
        valid_alias(alias)?;
        if !seen.insert(alias) {
            return Err("duplicate machine alias".into());
        }
    }
    Ok(data.machines)
}
fn remember(home: &Path, alias: &str) -> Result<(), String> {
    if policy::is_read_only(home, alias)? {
        return Ok(());
    }
    let mut machines = known(home)?;
    if !machines.iter().any(|m| m.eq_ignore_ascii_case(alias)) {
        machines.push(alias.into());
        store::write_capped(
            &home.join("machines.json"),
            &serde_json::to_vec(&Known {
                version: 1,
                machines,
            })
            .map_err(|e| e.to_string())?,
            store::READ_MAX,
        )?;
    }
    Ok(())
}

pub fn transport(home: &Path, alias: &str, request: Request) -> Response {
    send(home, alias, request, None)
}
/// The bound on one SSH request. A start, model switch, or restart on the other Mac has product bounds far past 6 s
/// (`server::wait::reply_wait`: `--version`, the Codex start check and the holder's hello for a start; the old core's
/// wind-down and the next one's startup for a restart). Killing the transport mid-way leaves that work done there while
/// this Mac reports a failure, and a second try makes a second seat. Those requests get their own bound, less the time
/// this core needs to answer its own caller, who waits the same `reply_wait`. Every other request keeps 6 s, so a dead
/// link never holds a snapshot, a status or a read.
fn ssh_limit(request: &Request) -> Duration {
    const QUICK: Duration = Duration::from_secs(6);
    const ANSWER: Duration = Duration::from_secs(5);
    match request {
        Request::MachineStart { start, .. }
        | Request::Admit { start, .. }
        | Request::StartAnyway { start } => ssh_limit(start),
        Request::Forwarded { request, .. } => ssh_limit(request),
        Request::Start { .. }
        | Request::SwitchModel { .. }
        | Request::RemoteService { restart: true } => crate::server::wait::reply_wait(request)
            .saturating_sub(ANSWER)
            .max(QUICK),
        _ => QUICK,
    }
}

enum SendError {
    Local(String),
    Transport(String),
    Remote(String),
}

impl SendError {
    fn into_string(self) -> String {
        match self {
            Self::Local(e) | Self::Transport(e) | Self::Remote(e) => e,
        }
    }
}

// V2-12m-a: with `master`, the request rides that alias' ControlMaster instead of opening its own connection.
fn send(home: &Path, alias: &str, request: Request, master: Option<&Path>) -> Response {
    send_raw(home, alias, request, master).map_err(SendError::into_string)
}

fn run_ssh_transport(
    alias: &str,
    command: std::process::Command,
    limit: Duration,
) -> Result<Vec<u8>, String> {
    let output =
        transport::output(command, limit).map_err(|e| format!("machine {alias}: SSH {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "machine {alias}: SSH {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

fn send_raw(
    home: &Path,
    alias: &str,
    request: Request,
    master: Option<&Path>,
) -> Result<Reply, SendError> {
    valid_alias(alias).map_err(SendError::Local)?;
    read_only::check_read_only_send(home, alias, &request).map_err(SendError::Local)?;
    let limit = ssh_limit(&request);
    let path = home.join(format!(
        "remote-{}.tmp",
        store::new_id().map_err(SendError::Local)?
    ));
    // A private stdin file avoids putting prompts or delegation metadata in SSH's argv.
    let result = (|| {
        let bytes = serde_json::to_vec(
            &serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"protocol":PROTOCOL,"request":request}),
        )
        .map_err(|e| SendError::Local(e.to_string()))?;
        let file = request_file(&path, &bytes).map_err(|e| SendError::Local(e.to_string()))?;
        #[cfg(test)]
        if let Some(swap) = compatibility_tests::AFTER_REQUEST.take() {
            swap(&path);
        }
        let mut command = crate::process::command(
            std::env::var_os("NUNCHIRO_SSH").unwrap_or_else(|| "ssh".into()),
        );
        command
            .args(
                channel::remote_argv(home, alias, master.map(|path| (path, false)))
                    .map_err(SendError::Local)?,
            )
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdin(Stdio::from(file));
        let stdout = run_ssh_transport(alias, command, limit).map_err(SendError::Transport)?;
        let reply: Response = serde_json::from_slice(&stdout)
            .map_err(|e| {
                format!("machine {alias}: invalid or oversized remote reply (8 MiB limit): {e}")
            })
            .map_err(SendError::Transport)?;
        reply.map_err(SendError::Remote)
    })();
    let _ = fs::remove_file(path);
    result
}
/// Ticket 437: the request written and rewound on the handle that created it, which becomes SSH's stdin. No reopen by
/// path: a file swapped for a FIFO there is never opened, so nothing waits before the transport timeout starts.
fn request_file(path: &Path, bytes: &[u8]) -> std::io::Result<fs::File> {
    use std::io::{Seek, Write};
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.rewind()?;
    Ok(file)
}
fn label(reply: &mut Reply, alias: &str) {
    match reply {
        Reply::Snapshot { sessions, .. } => {
            for s in sessions {
                s.machine = Some(alias.into());
            }
        }
        Reply::Started { session, .. } | Reply::Agent { session } => {
            session.machine = Some(alias.into())
        }
        _ => {}
    }
}
/// The other Mac's side of a start this Mac wrapped with its machine access (`remote_authorize`): the owner's alone (the
/// relay), carrying one `Start` or `StartAnyway`, never another wrapper.
pub(crate) fn unwrap_machine_start(
    request: Request,
    owner: bool,
) -> Result<(Request, Option<MachineAccess>), String> {
    let Request::MachineStart { access, start } = request else {
        return Ok((request, None));
    };
    if !owner {
        return Err("operation not granted".into());
    }
    if !matches!(*start, Request::Start { .. } | Request::StartAnyway { .. }) {
        return Err("machine_start carries a start only".into());
    }
    Ok((*start, Some(access)))
}
/// `send`, where an older core that cannot read a wrapped start is refused fail-closed (`unsupported_version`): never retried unwrapped.
/// Distinguishes SSH transport failures from decoded remote-core JSON `Response::Err` so post-side-effect remote
/// errors (such as `worktree start failed: ... Permission denied`) are NEVER rewritten into retryable `offline:`.
fn send_start(home: &Path, alias: &str, request: Request, master: Option<&Path>) -> Response {
    let wrapped = matches!(
        request,
        Request::MachineStart { .. } | Request::Admit { .. }
    );
    let window_answer = matches!(request, Request::WindowAnswer { .. });
    send_raw(home, alias, request, master).map_err(|err| match err {
        SendError::Local(e) => e,
        SendError::Remote(e) => {
            chat_relay::map_remote_send_error(alias, wrapped, window_answer, false, e)
        }
        SendError::Transport(e) => {
            chat_relay::map_remote_send_error(alias, wrapped, window_answer, true, e)
        }
    })
}
fn channel_master(
    sessions: &Sessions,
    alias: &str,
    request: &Request,
) -> Result<Option<usize>, String> {
    match sessions.remote.channels.get(alias) {
        Some(c) if c.state == ChannelState::VersionMismatch => {
            let msg = c.error.clone().unwrap_or_else(|| "version mismatch".into());
            if chat_relay::is_version_mismatch_typed(request) {
                Err(RefusalCode::UnsupportedVersion.format(&msg))
            } else {
                Err(msg)
            }
        }
        Some(c) if c.state == ChannelState::Up => {
            if chat_relay::requires_remote_chat(request) && !c.remote_chat {
                return Err(RefusalCode::UnsupportedVersion.format(&format!(
                    "{alias} runs an older Nunchiro without remote chat support"
                )));
            }
            Ok(Some(c.slot))
        }
        _ => Ok(None),
    }
}
pub(crate) fn dispatch(
    registry: &Mutex<Sessions>,
    home: &Path,
    owner: bool,
    token: &str,
    alias: String,
    request: Request,
    stopping: &AtomicBool,
) -> Response {
    let caller = if owner {
        None
    } else {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        Some(sessions.agent_caller(token)?)
    };
    dispatch_resolved(
        registry,
        home,
        caller,
        (!owner).then_some(token),
        alias,
        request,
        stopping,
        false,
        None,
    )
}
/// Owner `--machine` / remote dispatch: lazily warms an idle-reaped ControlMaster so repeated CLI calls ride one
/// multiplexed SSH channel instead of paying a cold handshake per RPC. Never reachable by session tokens.
pub(crate) fn dispatch_owner(
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    token: &str,
    alias: String,
    request: Request,
    stopping: &Arc<AtomicBool>,
) -> Response {
    let _ = token;
    dispatch_resolved(
        registry,
        home,
        None,
        None,
        alias,
        request,
        stopping,
        false,
        Some((registry, stopping)),
    )
}
/// DF-02: forwards an owner-window `Request::WindowAnswer` to a remote machine. Reachable only from the owner
/// window's `RemoteTab` (`role.is_none()`); socket callers and `Remote` go through `dispatch` which refuses it.
pub(crate) fn dispatch_window_answer(
    registry: &Mutex<Sessions>,
    home: &Path,
    alias: String,
    request: Request,
    stopping: &AtomicBool,
) -> Response {
    if !matches!(request, Request::WindowAnswer { .. }) {
        return Err("remote transport operation not permitted".into());
    }
    dispatch_resolved(
        registry, home, None, None, alias, request, stopping, true, None,
    )
}
/// A start can create a remote session before its first push; removal and access transitions must wait too.
struct DispatchGuard<'a>(&'a Mutex<Sessions>, &'a str, bool, bool);
impl Drop for DispatchGuard<'_> {
    fn drop(&mut self) {
        if (self.2 || self.3)
            && let Ok(mut s) = self.0.lock()
        {
            if self.2
                && let Some(count) = s.remote.starting.get_mut(self.1)
            {
                *count -= 1;
                if *count == 0 {
                    s.remote.starting.remove(self.1);
                }
            }
            if self.3
                && let Some(count) = s.remote.in_flight_mutations.get_mut(self.1)
            {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    s.remote.in_flight_mutations.remove(self.1);
                }
            }
        }
    }
}

fn check_alias_transition(
    sessions: &Sessions,
    alias: &str,
    is_mutation: bool,
) -> Result<(), String> {
    if sessions
        .remote
        .forgetting
        .iter()
        .any(|a| a.eq_ignore_ascii_case(alias))
    {
        return Err("machine is being forgotten".into());
    }
    if is_mutation
        && sessions
            .remote
            .updating_access
            .iter()
            .any(|a| a.eq_ignore_ascii_case(alias))
    {
        return Err(read_only::updating_access_refusal(alias));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn dispatch_resolved(
    registry: &Mutex<Sessions>,
    home: &Path,
    caller: Option<crate::grants::Caller>,
    token: Option<&str>,
    alias: String,
    request: Request,
    stopping: &AtomicBool,
    allow_window_answer: bool,
    channel_ctx: Option<(&Arc<Mutex<Sessions>>, &Arc<AtomicBool>)>,
) -> Response {
    valid_alias(&alias)?;
    if is_local_only_machine_request(&request)
        || matches!(
            request,
            Request::Remote { .. }
                | Request::Forwarded { .. }
                | Request::MachineStatus { .. }
                | Request::Hook { .. }
        )
        || (matches!(request, Request::WindowAnswer { .. }) && !allow_window_answer)
    {
        return Err("remote transport operation not permitted".into());
    }
    read_only::check_read_only_send(home, &alias, &request)?;
    let is_mutation = read_only::blocks_during_access_update(&request);
    // Load origin alias cap from v2 off-lock before acquiring Mutex<Sessions> (fail-closed; preserves caps > 64).
    let alias_cap = if matches!(request, Request::Start { .. } | Request::StartAnyway { .. }) {
        policy::load_v2(home)?
            .machines
            .get(&alias)
            .and_then(|e| e.policy.max_workers)
    } else {
        None
    };
    let (caller, forwarded, master, taken) = {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        check_alias_transition(&sessions, &alias, is_mutation)?;
        let delegated = sessions.remote_authorize(caller.as_ref(), &alias, alias_cap, &request)?;
        // Every fallible step before an answer's item is taken (r2): an error must not hide a pending item.
        // The Link dialog's check runs before `Link`: saving the alias here would make the link skip its folder map.
        if !matches!(request, Request::Health | Request::FolderProbe { .. }) {
            remember(home, &alias)?;
        }
        // V2-12m-a: a mismatched machine gets no request; one that is up gets it over its master.
        let master = channel_master(&sessions, &alias, &request)?;
        // V2-12m-a: an answer leaves once: its item must be pending in the pushed rows and is taken out as it is sent.
        // A failed send puts it back; the relay pushes again only when the remote rows change. While the channel is not
        // up the answer still goes, over its own connection: the cached row may be stale, but the relay takes one answer
        // per item id and the remote queue re-checks that the item is still pending, so a stale row cannot be answered
        // twice or after the remote is done with it.
        let taken = match &request {
            Request::Answer { item, .. } | Request::WindowAnswer { item, .. } => Some(
                sessions
                    .remote
                    .cache
                    .get_mut(&alias)
                    .into_iter()
                    .flatten()
                    .find_map(|row| {
                        let at = row.pending.iter().position(|d| &d.id == item)?;
                        Some(row.pending.remove(at))
                    })
                    .ok_or("remote decision not found")?,
            ),
            _ => None,
        };
        if let Some(item) = &taken {
            sessions
                .remote
                .answered
                .entry(alias.clone())
                .or_default()
                .insert(item.id.clone(), channel::Mark::Sending);
        }
        if matches!(request, Request::Start { .. } | Request::StartAnyway { .. }) {
            *sessions.remote.starting.entry(alias.clone()).or_default() += 1;
        }
        if is_mutation {
            *sessions
                .remote
                .in_flight_mutations
                .entry(alias.clone())
                .or_default() += 1;
        }
        if caller.is_none()
            && let Some((arc_reg, arc_stop)) = channel_ctx
        {
            channel::ensure_for_dispatch(&mut sessions, arc_reg, home, &alias, arc_stop);
        }
        (caller, delegated, master, taken)
    };
    let starts = matches!(request, Request::Start { .. } | Request::StartAnyway { .. });
    let _starting = DispatchGuard(registry, &alias, starts, is_mutation);
    // Outside the registry lock: the folder check touches the disk.
    let master = master.and_then(|slot| control_path(home, slot).ok());
    let sent = if stopping.load(Ordering::SeqCst) {
        Err("core is stopping".into())
    } else {
        send_start(home, &alias, forwarded, master.as_deref())
    };
    finish_dispatch(
        registry,
        caller.as_ref(),
        token,
        &alias,
        &request,
        taken,
        sent,
    )
}
fn finish_dispatch(
    registry: &Mutex<Sessions>,
    caller: Option<&crate::grants::Caller>,
    token: Option<&str>,
    alias: &str,
    request: &Request,
    taken: Option<crate::queue::Decision>,
    sent: Response,
) -> Response {
    // An earlier send was applied and only its reply got lost: done. The remote no longer holds the item: its row goes.
    let sent = match sent {
        Err(e) if taken.is_some() && e.contains(ALREADY_ANSWERED) => Ok(Reply::Ack),
        sent => sent,
    };
    let gone = matches!(&sent, Err(e) if e.contains("decision not found"));
    if let (Err(_), Some(item)) = (&sent, taken)
        && !gone
        && let Ok(mut sessions) = registry.lock()
        && sessions
            .remote
            .answered
            .get_mut(alias)
            .is_some_and(|ids| ids.remove(&item.id).is_some())
        && let Some(row) = sessions
            .remote
            .cache
            .get_mut(alias)
            .into_iter()
            .flatten()
            .find(|row| row.id == item.session_id)
        && !row.pending.iter().any(|d| d.id == item.id)
    {
        row.pending.push(item);
    }
    if let (Ok(_), Request::Answer { item, .. } | Request::WindowAnswer { item, .. }) =
        (&sent, request)
        && let Ok(mut sessions) = registry.lock()
        && let Some(mark) = sessions
            .remote
            .answered
            .get_mut(alias)
            .and_then(|ids| ids.get_mut(item))
    {
        *mark = channel::Mark::Sent;
    }
    let mut reply = sent?;
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    label(&mut reply, alias);
    let wake = matches!(reply, Reply::Started { .. }) || matches!(request, Request::Close { .. });
    if wake {
        sessions.changed(); // the window's machine rows, before the machine's next push
    }
    let mut routes_to_save = None;
    if let Reply::Health { health } = &reply {
        sessions
            .remote
            .health
            .insert(alias.to_string(), health.clone());
    }
    if let Reply::Started { session, .. } = &reply {
        routes_to_save = record_started_row(&mut sessions, alias, caller, session)?;
    }
    if let Request::Close { id } = request {
        if let Some(unseen) = sessions.remote.unseen_starts.get_mut(alias) {
            unseen.remove(id);
        }
        if let Some(rows) = sessions.remote.cache.get_mut(alias) {
            rows.retain(|s| &s.id != id);
        }
    }
    if let Some(caller) = caller {
        if let Some(token) = token {
            sessions.agent_caller(token)?;
        } else {
            sessions.session_of(&caller.id)?;
        }
        if let Reply::Started { session, .. } = &reply {
            sessions.remote_child(alias, caller, session);
        }
    }
    drop(sessions);
    if let Some((home, store)) = routes_to_save
        && let Err(e) = store.save(&home)
    {
        eprintln!("remote routes not saved yet: {e}");
    }
    if wake {
        crate::pty::wake_windows();
    }
    Ok(reply)
}

fn record_started_row(
    sessions: &mut Sessions,
    alias: &str,
    caller: Option<&crate::grants::Caller>,
    session: &Session,
) -> Result<Option<(PathBuf, routes::RouteStore)>, String> {
    let Some(row) = channel::clean(alias, vec![session.clone()]).pop() else {
        return Err("invalid remote session id".into());
    };
    let _ = sessions.remote.routes.record(
        &row.id,
        alias,
        caller.map(|c| c.id.clone()),
        Some(row.project.clone()),
        crate::queue::now_ms(),
    );
    // Always flush before Reply::Started returns so durability never races a concurrent channel push.
    let save = Some((sessions.remote_home(), sessions.remote.routes.clone()));
    // A successful start precedes its first push; keep it visible through older empty pushes.
    let cached = sessions.remote.cache.entry(alias.to_string()).or_default();
    if !cached.iter().any(|r| r.id == row.id) {
        cached.push(row.clone());
        if row.state == SessionState::Running {
            sessions
                .remote
                .unseen_starts
                .entry(alias.to_string())
                .or_default()
                .insert(row.id.clone(), row);
        }
    }
    Ok(save)
}
pub(crate) fn forwarded(
    registry: &Mutex<Sessions>,
    home: &Path,
    caller: Caller,
    request: Request,
    stopping: &AtomicBool,
    admit_cap: Option<u32>,
) -> Response {
    if !store::valid_id(&caller.id) || !caller.project.is_absolute() {
        return Err("invalid remote caller".into());
    }
    let delegated = caller.clone();
    let caller = grants::Caller {
        id: caller.id,
        project: fs::canonicalize(caller.project).map_err(|e| e.to_string())?,
    };
    // v1a-22
    let (mut sessions, ()) = Sessions::past_busy_worktree(registry, |sessions| {
        if stopping.load(Ordering::SeqCst) {
            return Err("core is stopping".into());
        }
        sessions.remote.callers.insert(
            caller.id.clone(),
            Caller {
                project: caller.project.clone(),
                ..delegated.clone()
            },
        );
        sessions.check_remote_agent(&caller, &request)
    })?;
    if let Request::AgentRead { id, source, lines } = &request
        && source == "transcript"
        && !sessions.is_acp(id)
    {
        let plan = sessions.transcript_read(id, *lines)?;
        drop(sessions);
        let reply = plan.read();
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        if stopping.load(Ordering::SeqCst) {
            return Err("core is stopping".into());
        }
        sessions.check_remote_agent(&caller, &request)?;
        if !sessions.transcript_read_current(&plan) {
            return Err("transcript identity changed during read".into());
        }
        return reply;
    }

    if let Request::Start {
        session,
        folder,
        env,
        receipt,
    } = request
    {
        return forwarded_start(
            registry,
            sessions,
            home,
            &caller,
            delegated.access,
            session,
            folder,
            env,
            receipt,
            stopping,
            admit_cap,
        );
    }
    sessions.handle_remote_agent(&caller, request)
}
#[allow(clippy::too_many_arguments)]
fn forwarded_start<'a>(
    registry: &'a Mutex<Sessions>,
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    caller: &grants::Caller,
    caller_access: Option<MachineAccess>,
    session: StartSession,
    folder: Option<PathBuf>,
    env: BTreeMap<String, String>,
    receipt: Option<String>,
    stopping: &AtomicBool,
    admit_cap: Option<u32>,
) -> Response {
    let allow_full = policy::allow_full_access_unlocked(home);
    if caller_access.is_some() || !allow_full {
        admission::check_access_ceiling(
            caller_access.unwrap_or(MachineAccess::FullAccess),
            allow_full,
            &session,
        )?;
    }
    let mut claim = admission::ReceiptClaim::empty();
    if let Some(ref r) = receipt {
        let (s, hit) = admission::claim_or_wait_receipt(
            registry,
            sessions,
            Some(caller.id.clone()),
            r.clone(),
            &mut claim,
        )?;
        sessions = s;
        if let Some(reply) = hit {
            return Ok(reply);
        }
    }
    let who = crate::pressure::Who::Session;
    crate::pressure::check_start(&session, who, false, "forwarded start")?;
    let is_worker = admission::is_worker_start(&session, Some(caller), true);
    drop(sessions);
    let cap = if is_worker {
        admission::effective_cap(home, admit_cap)?
    } else {
        None
    };
    let worktree = session.worktree;
    let capped_access = match caller_access {
        Some(MachineAccess::FullAccess) | None if !allow_full => Some(MachineAccess::Auto),
        Some(a) if a != MachineAccess::FullAccess => Some(a),
        _ => None,
    };
    let (launch, slot_token) = {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let launch = sessions
            .launch_as(Some(caller), session, true)?
            .on_machine(capped_access)
            .with_folder(folder)
            .with_env(env)?;
        let slot_token = if is_worker {
            Some(sessions.reserve_worker_slot(cap)?)
        } else {
            None
        };
        (launch, slot_token)
    };
    let mut slot_guard = slot_token.map(|t| admission::SlotGuard::new(registry, t));
    let mut launch = launch.prepare()?;
    let (_sessions, mut session) = Sessions::past_busy_worktree(registry, |sessions| {
        if stopping.load(Ordering::SeqCst) {
            return Err("core is stopping".into());
        }
        if let Some(guard) = slot_guard.as_mut() {
            guard.commit(sessions, cap)?;
        }
        let started = sessions.start_granted(caller, &launch, true)?;
        sessions.mark_started_receipt(&started.id, receipt.clone(), true);
        Ok(started)
    })?; // v1a-22
    if let Some(ref r) = receipt {
        session.start_receipt = Some(r.clone());
    }
    session.remote_worker = true;
    launch.committed = true;
    claim.started(&session.id);
    drop(_sessions);
    crate::server::record_started_worktree(registry, worktree, &session);
    Ok(Reply::Started {
        session,
        placed: None,
    })
}
fn retry_machine_channel<'a>(
    lock: impl Fn() -> Result<std::sync::MutexGuard<'a, Sessions>, String>,
    home: &Path,
    alias: &str,
) -> Result<(), String> {
    valid_alias(alias)?;
    let mut s = lock()?;
    if !s.remote_aliases(known(home)?).iter().any(|a| a == alias)
        && !policy::load_v2_or_default(home).is_read_only(alias)
    {
        return Err("machine alias is not listed".into());
    }
    if s.remote
        .channels
        .get(alias)
        .is_some_and(|c| !matches!(c.state, ChannelState::Up | ChannelState::Connecting))
        && let Some(wake) = s.remote.retry.get(alias)
    {
        wake.store(true, Ordering::SeqCst);
        if let Some(c) = s.remote.channels.get_mut(alias) {
            c.state = ChannelState::Connecting;
            c.since_ms = crate::queue::now_ms();
        }
        drop(s);
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < until {
            if lock()?
                .remote
                .channels
                .get(alias)
                .is_none_or(|c| c.state != ChannelState::Connecting)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    Ok(())
}

pub(crate) fn status(
    registry: &Mutex<Sessions>,
    home: &Path,
    label: Option<String>,
    retry: bool,
) -> Response {
    if retry {
        let alias = label.as_ref().ok_or("retry needs a listed machine alias")?;
        retry_machine_channel(
            || {
                registry
                    .lock()
                    .map_err(|_| "session registry unavailable".into())
            },
            home,
            alias,
        )?;
    }
    let unfiltered = label.is_none();
    let v2 = policy::load_v2_or_default(home);
    let meta_file = v2.to_v1_shadow();
    let (local, local_counts, alias_data) = {
        let s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let aliases: Vec<String> = if let Some(alias) = label {
            valid_alias(&alias)?;
            vec![alias]
        } else {
            let mut set: BTreeSet<String> = s.remote_aliases(known(home)?).into_iter().collect();
            set.extend(v2.read_only_aliases());
            set.into_iter().collect()
        };
        let mut local = unfiltered.then(|| s.local_machine(&meta_file));
        if let Some(l) = &mut local {
            l.max_workers = v2.this_machine.max_workers;
        }
        let counts = (
            s.local_active_workers(),
            s.worker_slots.live_count_now(Instant::now()) as u32,
        );
        let data: Vec<_> = aliases
            .iter()
            .map(|m| {
                (
                    m.clone(),
                    s.remote.channels.get(m).cloned(),
                    s.machine_config(m),
                    s.remote_active_workers(m),
                    s.remote.health.get(m).cloned(),
                    s.remote.updating_access.contains(m),
                )
            })
            .collect();
        (local, counts, data)
    };
    let machines: Vec<Status> = alias_data
        .into_iter()
        .map(
            |(machine, channel, config, active_workers, health, updating_access)| {
                status_for_alias(
                    home,
                    &meta_file,
                    &v2,
                    machine,
                    channel,
                    config,
                    active_workers,
                    health,
                    updating_access,
                )
            },
        )
        .collect::<Result<Vec<_>, String>>()?;
    let local_health =
        unfiltered.then(|| health::collect_counts(home, local_counts.0, local_counts.1));
    let totals = unfiltered
        .then(|| policy::compute_fleet_totals(local.as_ref(), local_health.as_ref(), &machines));
    Ok(Reply::Machines {
        machines,
        local,
        health: local_health,
        fleet: unfiltered.then_some(v2.fleet),
        totals,
    })
}

#[allow(clippy::too_many_arguments)]
fn status_for_alias(
    home: &Path,
    meta_file: &meta::MetaFile,
    v2: &policy::MetaFileV2,
    machine: String,
    channel: Option<Channel>,
    config: Config,
    active_workers: Option<u32>,
    health: Option<health::Snapshot>,
    updating_access: bool,
) -> Result<Status, String> {
    // V2-12m-a: a running channel answers without another SSH request.
    let error = match &channel {
        Some(c) if c.state == ChannelState::Up => None,
        Some(c) => Some(c.error.clone().unwrap_or_else(|| "connecting".into())),
        None => transport(home, &machine, Request::List).err(),
    };
    let status = match (&channel, &error) {
        (_, None) => "reachable",
        (Some(c), _) if c.state == ChannelState::VersionMismatch => "version_mismatch",
        (None, Some(e)) if e.contains("version mismatch") => "version_mismatch",
        _ => "unreachable",
    };
    let m = meta_file.for_alias(&machine);
    let entry = v2.machines.get(&machine);
    let is_ro = entry.is_some_and(|e| e.read_only.is_some());
    let access = if is_ro {
        LinkAccess::ReadOnly
    } else {
        LinkAccess::from(config.access)
    };
    Ok(Status {
        machine,
        status: status.into(),
        error,
        channel,
        access,
        projects: if is_ro {
            BTreeMap::new()
        } else {
            config.projects
        },
        role_note: entry
            .and_then(|e| e.policy.role_note.clone())
            .or(m.role_note),
        max_workers: if is_ro {
            None
        } else {
            entry.and_then(|e| e.policy.max_workers).or(m.max_workers)
        },
        active_workers,
        health,
        policy: entry.map(|e| e.policy.clone()),
        folders: entry.map(|e| e.folders.clone()).unwrap_or_default(),
        updating_access,
    })
}

pub(crate) fn folder_probe(repos: Vec<String>, hints: Vec<String>) -> Response {
    let Some(home_dir) = folder_probe::destination_home() else {
        return Ok(Reply::FolderProbe {
            probe: folder_probe::ProbeResult {
                matches: BTreeMap::new(),
                dirs_scanned: 0,
                truncated: false,
            },
        });
    };
    let probe = folder_probe::probe(
        &home_dir,
        &repos,
        &hints,
        folder_probe::ProbeLimits::default(),
    );
    Ok(Reply::FolderProbe { probe })
}

/// Check an explicit `--machine <machine>` target against durable routes; a mismatch answers
/// `session <id> is on <routed>` instead of forwarding to the wrong peer.
pub(crate) fn check_route_mismatch(
    s: &Sessions,
    machine: &str,
    request: &Request,
) -> Result<(), String> {
    if let Some(id) = chat_relay::route_session_target(request) {
        if let Some(routed) = holder(s, id)
            && routed != machine
        {
            return Err(format!("session {id} is on {routed}"));
        }
        if s.is_local(id) {
            return Err(format!("session {id} is on local"));
        }
    }
    if let Request::Answer { item, .. } | Request::WindowAnswer { item, .. } = request {
        if let Ok(d) = s.queue.decision(item) {
            return Err(format!("session {} is on local", d.session_id));
        }
        if let Some((routed, sid)) = item_holder_session(s, item)
            && routed != machine
        {
            return Err(format!("session {sid} is on {routed}"));
        }
    }
    Ok(())
}

/// Carbon S2 / Fable S1: guard any auto-resolved remote alias against unlisted ghost aliases before dispatching.
fn listed_target(s: &Sessions, target: Option<String>) -> Option<String> {
    let target = target?;
    let home = s.remote_home();
    let v2 = policy::load_v2_or_default(&home);
    if v2.is_read_only(&target) {
        return Some(target);
    }
    let listed = s.remote_aliases(known(&home).unwrap_or_default());
    listed
        .iter()
        .any(|a| a.eq_ignore_ascii_case(&target))
        .then_some(target)
}

/// Resolve durable sticky route for follow-up commands without an explicit `--machine`.
/// Never routes to an unlisted alias left stranded by a crash between narrowing writes (Fable S1).
pub(crate) fn sticky_route_target(s: &Sessions, request: &Request) -> Option<String> {
    let target = if let Some(id) = crate::grants::request_target(request) {
        holder(s, id)
    } else if let Request::Answer { item, .. } = request {
        item_holder(s, item)
    } else {
        None
    };
    listed_target(s, target)
}

pub(crate) enum PreLockRoute {
    LocalHealth,
    Links,
    MachinePolicy {
        action: policy::Action,
    },
    PlaceExplain(Box<place::ExplainArgs>),
    MachineList,
    FolderProbe {
        repos: Vec<String>,
        hints: Vec<String>,
    },
    OwnerRemote {
        machine: String,
        request: Request,
        check_mismatch: bool,
    },
    MachineStatus {
        label: Option<String>,
        retry: bool,
    },
    Forwarded {
        caller: Caller,
        request: Request,
    },
    Unhandled(Request),
}

pub fn is_local_only_machine_request(request: &Request) -> bool {
    matches!(
        request,
        Request::AddMachine { .. }
            | Request::ForgetMachine { .. }
            | Request::MachineSet { .. }
            | Request::MachineMetaSet { .. }
            | Request::MachinePolicy { .. }
            | Request::PlaceExplain { .. }
            | Request::PlaceStart { .. }
            | Request::MachineSettings { .. }
            | Request::MachineList
            | Request::MachineDetails { .. }
            | Request::MachineAliases
            | Request::MachineProbe { .. }
            | Request::MachineShare
            | Request::MachineTrust { .. }
    )
}

pub(crate) fn classify_pre_lock(
    owner: bool,
    request: Request,
    sticky: impl FnOnce(&Request) -> Option<String>,
) -> PreLockRoute {
    match request {
        Request::Health => PreLockRoute::LocalHealth,
        Request::Links => PreLockRoute::Links,
        Request::MachinePolicy { action } => PreLockRoute::MachinePolicy { action },
        Request::PlaceExplain {
            project,
            machine,
            needs,
            mode,
            kind,
            continues,
            class,
        } => PreLockRoute::PlaceExplain(Box::new(place::ExplainArgs {
            project,
            machine,
            needs,
            mode,
            kind,
            continues,
            class,
        })),
        Request::MachineList => PreLockRoute::MachineList,
        Request::FolderProbe { repos, hints } => PreLockRoute::FolderProbe { repos, hints },
        Request::Remote { machine, request } if owner => PreLockRoute::OwnerRemote {
            machine,
            request: *request,
            check_mismatch: true,
        },
        Request::MachineStatus { label, retry } if owner => {
            PreLockRoute::MachineStatus { label, retry }
        }
        Request::Forwarded { caller, request } if owner => PreLockRoute::Forwarded {
            caller,
            request: *request,
        },
        other => {
            if owner && let Some(machine) = sticky(&other) {
                return PreLockRoute::OwnerRemote {
                    machine,
                    request: other,
                    check_mismatch: false,
                };
            }
            PreLockRoute::Unhandled(other)
        }
    }
}

pub(crate) fn check_links_caller(s: &Sessions, token: &str) -> Result<(), String> {
    let caller = s.agent_caller(token)?;
    s.check_agent(&caller, &Request::Links)?;
    if s.is_remote_session(&caller.id) {
        return Err("links list is local to this Mac".into());
    }
    Ok(())
}

pub(crate) fn check_read_only_caller(
    s: &Sessions,
    token: &str,
    folder_probe: Option<(&[String], &[String])>,
) -> Result<(), String> {
    let caller = s.agent_caller(token)?;
    let req = match folder_probe {
        Some((repos, hints)) => Request::FolderProbe {
            repos: repos.to_vec(),
            hints: hints.to_vec(),
        },
        None => Request::Health,
    };
    s.check_agent(&caller, &req)
}

pub(crate) fn check_machine_list_caller(s: &Sessions, token: &str) -> Result<PathBuf, String> {
    let caller = s.agent_caller(token)?;
    s.check_agent(&caller, &Request::MachineList)?;
    if s.is_remote_session(&caller.id) {
        return Err("machine list is local to this Mac".into());
    }
    Ok(caller.project)
}

pub(crate) fn check_place_explain_caller(
    s: &Sessions,
    token: &str,
) -> Result<grants::Caller, String> {
    let caller = s.agent_caller(token)?;
    s.check_agent(
        &caller,
        &Request::PlaceExplain {
            project: caller.project.clone(),
            machine: None,
            needs: Vec::new(),
            mode: None,
            kind: None,
            continues: None,
            class: None,
        },
    )?;
    if s.is_remote_session(&caller.id) {
        return Err("placement explain is local to this Mac".into());
    }
    Ok(caller)
}

pub(crate) fn split_session_remote(
    s: &Sessions,
    request: Request,
) -> std::ops::ControlFlow<(String, Request, bool), Request> {
    use std::ops::ControlFlow;
    match request {
        Request::Remote { machine, request } => ControlFlow::Break((machine, *request, true)),
        other => match sticky_route_target(s, &other) {
            Some(machine) => ControlFlow::Break((machine, other, false)),
            None => ControlFlow::Continue(other),
        },
    }
}

/// Cached machine list data extracted under `&Sessions` so `health::collect_counts` runs off-lock.
pub(crate) struct CachedMachineList {
    home: PathBuf,
    machines: Vec<Status>,
    local: Option<meta::LocalMachine>,
    fleet: policy::Fleet,
    active: u32,
    starting: u32,
}

/// Extract cached machine statuses and local worker counts under `&Sessions` (no hardware/disk probes).
pub(crate) fn list_cached_snapshot(
    sessions: &Sessions,
    meta_file: &meta::MetaFile,
    caller_project: Option<&Path>,
) -> Result<CachedMachineList, String> {
    let home = sessions.remote_home();
    let v2 = policy::load_v2_or_default(&home);
    let mut local = Some(sessions.local_machine(meta_file));
    if let Some(l) = &mut local {
        l.max_workers = v2.this_machine.max_workers;
    }
    let mut aliases: BTreeSet<String> =
        sessions.remote_aliases(known(&home)?).into_iter().collect();
    for ro in v2.read_only_aliases() {
        aliases.insert(ro);
    }
    let canon_caller =
        caller_project.map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
    let machines = aliases
        .into_iter()
        .map(|machine| {
            let channel = sessions.remote.channels.get(&machine).cloned();
            let (status, error) = match &channel {
                Some(c) if c.state == ChannelState::Up => ("reachable", None),
                Some(c) if c.state == ChannelState::VersionMismatch => (
                    "version_mismatch",
                    c.error.clone().or_else(|| Some("version mismatch".into())),
                ),
                Some(c) => (
                    "unreachable",
                    Some(c.error.clone().unwrap_or_else(|| "connecting".into())),
                ),
                None => ("unknown", None),
            };
            let entry = v2.machines.get(&machine);
            let is_ro = entry.is_some_and(|e| e.read_only.is_some());
            let config = sessions.machine_config(&machine);
            let projects = if is_ro {
                BTreeMap::new()
            } else {
                match &canon_caller {
                    Some(project) => config
                        .projects
                        .into_iter()
                        .filter(|(local_dir, _)| {
                            fs::canonicalize(local_dir).unwrap_or_else(|_| local_dir.clone())
                                == *project
                        })
                        .collect(),
                    None => config.projects,
                }
            };
            let m = meta_file.for_alias(&machine);
            let pol = entry.map(|e| e.policy.clone());
            Status {
                machine: machine.clone(),
                status: status.into(),
                error,
                channel,
                access: if is_ro {
                    LinkAccess::ReadOnly
                } else {
                    LinkAccess::from(config.access)
                },
                projects,
                role_note: pol
                    .as_ref()
                    .and_then(|p| p.role_note.clone())
                    .or(m.role_note),
                max_workers: if is_ro {
                    None
                } else {
                    pol.as_ref().and_then(|p| p.max_workers).or(m.max_workers)
                },
                active_workers: sessions.remote_active_workers(&machine),
                health: sessions.remote.health.get(&machine).cloned(),
                policy: pol,
                folders: match &canon_caller {
                    Some(project) => entry
                        .map(|e| {
                            e.folders
                                .iter()
                                .filter(|(local_dir, _)| {
                                    policy::canonical_local_path(local_dir) == *project
                                })
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect()
                        })
                        .unwrap_or_default(),
                    None => entry.map(|e| e.folders.clone()).unwrap_or_default(),
                },
                updating_access: sessions.remote.updating_access.contains(&machine),
            }
        })
        .collect();
    Ok(CachedMachineList {
        home,
        machines,
        local,
        fleet: v2.fleet,
        active: sessions.local_active_workers(),
        starting: sessions.worker_slots.live_count_now(Instant::now()) as u32,
    })
}

/// Complete a cached machine list off the `Sessions` registry lock by collecting local health.
pub(crate) fn finish_list_cached(snap: CachedMachineList) -> Reply {
    let local_health = Some(health::collect_counts(
        &snap.home,
        snap.active,
        snap.starting,
    ));
    let totals = Some(policy::compute_fleet_totals(
        snap.local.as_ref(),
        local_health.as_ref(),
        &snap.machines,
    ));
    Reply::Machines {
        machines: snap.machines,
        local: snap.local,
        health: local_health,
        fleet: Some(snap.fleet),
        totals,
    }
}

/// Direct `&Sessions` convenience wrapper used by in-process unit tests.
pub(crate) fn list_cached(sessions: &Sessions, caller_project: Option<&Path>) -> Response {
    let meta_file = meta::load_or_default(&sessions.remote_home());
    let snap = list_cached_snapshot(sessions, &meta_file, caller_project)?;
    Ok(finish_list_cached(snap))
}
/// Owner snapshots share a one-second refresh budget; changed stores or configured aliases refresh immediately.
pub(crate) fn ensure_channels(
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    stopping: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    if stopping.load(Ordering::SeqCst) {
        return Ok(());
    }
    let stored_file = match fs::metadata(home.join("machines.json")) {
        Ok(metadata) => Some((
            metadata.len(),
            metadata.modified().map_err(|e| e.to_string())?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let stored_v2 = match fs::metadata(policy::path_v2(home)) {
        Ok(metadata) => Some((
            metadata.len(),
            metadata.modified().map_err(|e| e.to_string())?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let configured = sessions.remote_aliases(vec![]);
    if stored_file == sessions.remote.channels_checked_store
        && stored_v2 == sessions.remote.channels_checked_v2
        && configured == sessions.remote.channels_checked_aliases
        && sessions
            .remote
            .channels_checked_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
    {
        return sessions
            .remote
            .channels_checked_error
            .clone()
            .map_or(Ok(()), Err);
    }
    let stored = known(home);
    let ro_aliases = policy::load_v2_or_default(home).read_only_aliases();
    // Share the refresh budget and its error across owner windows and socket snapshots.
    sessions.remote.channels_checked_at = Some(Instant::now());
    sessions.remote.channels_checked_aliases = configured;
    sessions.remote.channels_checked_store = stored_file;
    sessions.remote.channels_checked_v2 = stored_v2;
    sessions.remote.channels_checked_error = stored.as_ref().err().cloned();
    let mut all_aliases: BTreeSet<String> = sessions.remote_aliases(stored?).into_iter().collect();
    all_aliases.extend(ro_aliases);
    for alias in all_aliases {
        channel::ensure(&mut sessions, registry, home, &alias, stopping);
    }
    Ok(())
}
// Snapshots use pushed rows plus starts awaiting their first push; a dead SSH transport never delays local reads.
// `owner` is the owner's device (its window or its socket) the reply is built for; `None` is a session token.
pub(crate) fn snapshot(
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    token: &str,
    owner: Option<&crate::queue::view::Device>,
    reply: &mut Reply,
    stopping: &Arc<AtomicBool>,
) -> Result<(), String> {
    let Reply::Snapshot {
        sessions: rows,
        asks,
        ..
    } = reply
    else {
        return Ok(());
    };
    let sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let caller = if owner.is_some() {
        None
    } else {
        Some(sessions.agent_caller(token)?)
    };
    // Q10: a relay row never shares an id with a row shown before it (this core's, or an earlier machine's), so every
    // id in a snapshot names one session and the window's requests on it go to one place (`holder`).
    let mut ids: BTreeSet<String> = rows.iter().map(|r| r.id.clone()).collect();
    let local = rows.len();
    for (alias, remote) in &sessions.remote.cache {
        rows.extend(
            remote
                .iter()
                .filter(|row| {
                    caller
                        .as_ref()
                        .is_none_or(|c| sessions.remote_owned(c, alias, &row.id))
                        && !sessions.is_local(&row.id)
                        && ids.insert(row.id.clone())
                })
                .cloned(),
        );
    }
    // The owner (the Mac: its window or its socket) reads the other machines' prompts in its projection too.
    if let Some(dev) = owner {
        asks.extend(crate::queue::view::all(&rows[local..], &[], dev));
    }
    if stopping.load(Ordering::SeqCst) {
        return Ok(());
    }
    // V2-12m-a: rows arrive pushed over each alias' channel; only the owner starts one, a session token never does.
    drop(sessions);
    if owner.is_some() {
        // Q9 ko-J8-1: a bad machines.json must not fail local snapshots; MachineDetails reports the store error.
        let _ = ensure_channels(registry, home, stopping);
    }
    Ok(())
}

/// Reverse-lookup a remote project path in `Config.projects` to the Home path key (keeping `cwd` remote).
pub(crate) fn home_project_for(
    sessions: &Sessions,
    alias: &str,
    remote_project: &Path,
) -> Option<PathBuf> {
    let cfg = sessions.machine_config(alias);
    cfg.projects.iter().find_map(|(home_path, remote_path)| {
        (remote_path == remote_project).then(|| home_path.clone())
    })
}

/// Q10: the machine whose durable routes or pushed rows hold session `id`: never for an id of this core,
/// with active durable route ownership taking precedence over cache order (Carbon S1.1).
pub(crate) fn holder(sessions: &Sessions, id: &str) -> Option<String> {
    if sessions.is_local(id) {
        return None;
    }
    if let Some(alias) = sessions.remote.routes.machine_for(id) {
        return Some(alias.to_string());
    }
    sessions
        .remote
        .cache
        .iter()
        .find(|(_, rows)| rows.iter().any(|r| r.id == id))
        .map(|(alias, _)| alias.clone())
}
/// Listed-alias-guarded session holder lookup for owner-window dispatch (`remote_tab`, `remote_route`, Carbon S2).
pub(crate) fn listed_holder(sessions: &Sessions, id: &str) -> Option<String> {
    listed_target(sessions, holder(sessions, id))
}
/// Q10: likewise for a pushed decision: an item this core's queue holds is always answered here.
pub(crate) fn item_holder(sessions: &Sessions, item: &str) -> Option<String> {
    item_holder_session(sessions, item).map(|(alias, _)| alias)
}
pub(crate) fn item_holder_session(sessions: &Sessions, item: &str) -> Option<(String, String)> {
    if sessions.queue.decision(item).is_ok() {
        return None;
    }
    sessions.remote.cache.iter().find_map(|(alias, rows)| {
        rows.iter().find_map(|r| {
            (r.pending.iter().any(|d| d.id == item)
                && holder(sessions, &r.id).as_ref() == Some(alias))
            .then(|| (alias.clone(), r.id.clone()))
        })
    })
}
/// Q10: a remote session's output after `after`, over the alias' master only: a machine that is not up is never dialled
/// per poll. The reply is untrusted: at most one replay's bytes, and its cursors must follow `after`.
pub(crate) fn read_output(
    registry: &Mutex<Sessions>,
    home: &Path,
    alias: &str,
    id: &str,
    after: u64,
) -> Result<(Vec<u8>, u64, u64, bool), String> {
    let slot = match registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .remote
        .channels
        .get(alias)
    {
        Some(c) if c.state == ChannelState::Up => c.slot,
        _ => return Err(format!("machine {alias}: not connected")),
    };
    let master = control_path(home, slot)?;
    let request = Request::Read {
        id: id.into(),
        after,
    };
    match send(home, alias, request, Some(&master))? {
        Reply::Output {
            data,
            start,
            end,
            truncated,
        } if data.len() <= crate::pty::REPLAY_BYTES
            && start >= after
            && start.checked_add(data.len() as u64) == Some(end) =>
        {
            Ok((data, start, end, truncated))
        }
        _ => Err(format!("machine {alias}: invalid remote output")),
    }
}

/// Owner-window request routing for a pushed remote session (guarded against unlisted aliases, Carbon S2).
pub(crate) fn route_owner_request(sessions: &Sessions, request: &Request) -> Option<String> {
    let raw = match chat_relay::owner_route_target(request) {
        chat_relay::OwnerRouteTarget::Session(id) => holder(sessions, id),
        chat_relay::OwnerRouteTarget::Item(item) => item_holder(sessions, item),
        chat_relay::OwnerRouteTarget::None => None,
    };
    listed_target(sessions, raw)
}

/// Live ControlMaster slot for remote chat polling; refuses older peers without `"remote_chat"` capability.
pub(crate) fn up_slot(sessions: &Sessions, alias: &str) -> Result<usize, String> {
    match sessions.remote.channels.get(alias) {
        Some(c) if c.state == ChannelState::VersionMismatch => {
            let msg = c.error.clone().unwrap_or_else(|| "version mismatch".into());
            Err(RefusalCode::UnsupportedVersion.format(&msg))
        }
        Some(c) if c.state == ChannelState::Up && !c.remote_chat => {
            Err(RefusalCode::UnsupportedVersion.format(&format!(
                "{alias} runs an older Nunchiro without remote chat support"
            )))
        }
        Some(c) if c.state == ChannelState::Up => Ok(c.slot),
        _ => Err(format!("machine {alias}: not connected")),
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;

    std::thread_local! {
        /// Run once by the next `send` on this thread, right after it wrote its request file.
        pub(super) static AFTER_REQUEST: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    }
    fn swap_for_fifo(path: &Path) {
        fs::remove_file(path).unwrap();
        let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    }
    /// Ticket 437: `send` hands SSH the handle that wrote the request. Its file swapped for a FIFO before SSH starts is
    /// never opened (a reopen by path would wait there for a writer), and SSH still reads the whole request.
    #[test]
    fn send_with_its_request_file_swapped_for_a_fifo_does_not_block() {
        let dir = std::env::temp_dir().join(format!("ns-request-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ssh = dir.join("ssh");
        fs::write(
            &ssh,
            "#!/bin/sh\ncat > \"$(dirname \"$0\")/stdin\"\nprintf '{\"Err\":\"stub reply\"}'\n",
        )
        .unwrap();
        fs::set_permissions(&ssh, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        // Only `send` here and channel/probe paths no unit test reaches spawn `NUNCHIRO_SSH`.
        unsafe { std::env::set_var("NUNCHIRO_SSH", &ssh) };
        let (tx, rx) = std::sync::mpsc::channel();
        let home = dir.clone();
        std::thread::spawn(move || {
            AFTER_REQUEST.set(Some(swap_for_fifo));
            let _ = tx.send(send(&home, "mini", Request::List, None));
        });
        let reply = rx.recv_timeout(Duration::from_secs(10));
        let stdin = fs::read_to_string(dir.join("stdin"));
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("remote-"))
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(reply.expect("send blocked").unwrap_err(), "stub reply");
        let sent: serde_json::Value = serde_json::from_str(&stdin.unwrap()).unwrap();
        assert_eq!(sent["request"], serde_json::json!({"op":"list"}));
        assert!(left.is_empty(), "{left:?}");
    }
    /// Ticket 437: the request file swapped for a FIFO after it was written; SSH's stdin still reads the request at
    /// once from the kept handle.
    #[test]
    fn request_file_swapped_for_a_fifo_does_not_block() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("ns-request-file-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("remote-x.tmp");
        let mut file = request_file(&path, b"{\"request\":1}").unwrap();
        swap_for_fifo(&path);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut read = String::new();
            let _ = tx.send(file.read_to_string(&mut read).map(|_| read));
        });
        let read = rx.recv_timeout(Duration::from_secs(2));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(read.unwrap().unwrap(), "{\"request\":1}");
    }

    mod old_reader {
        use super::*;

        // Verbatim Config from 5d02b8dfa2bbee70d2570fa76e767fd1d42256b8, before ticket 41.
        #[derive(Clone, Default, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(crate) struct Config {
            pub projects: BTreeMap<PathBuf, PathBuf>,
        }
    }

    #[test]
    fn machine_config_old_reader_compatibility() {
        let legacy = serde_json::json!({"projects":{"/local":"/remote"}});
        let old: old_reader::Config = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(old.projects[Path::new("/local")], Path::new("/remote"));
        let current: Config = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(current.projects, old.projects);
        for (field, value) in [
            ("host", serde_json::json!("macbook.local")),
            ("user", serde_json::json!("me")),
            ("port", serde_json::json!(22)),
        ] {
            let mut fixture = legacy.clone();
            fixture[field] = value;
            assert!(serde_json::from_value::<Config>(fixture.clone()).is_ok());
            let error = serde_json::from_value::<old_reader::Config>(fixture)
                .err()
                .expect("the pre-change reader must reject the new field");
            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{field}`")),
                "{error}"
            );
        }
        let settings = serde_json::json!({"machines":{"macbook":Config {
            projects: current.projects,
            host: Some("macbook.local".into()), user: Some("me".into()), port: Some(22),
            access: MachineAccess::default(),
        }}});
        let current: BTreeMap<String, Config> =
            serde_json::from_value(settings["machines"].clone()).unwrap();
        assert_eq!(current["macbook"].port, Some(22));
        assert!(
            serde_json::from_value::<BTreeMap<String, old_reader::Config>>(
                settings["machines"].clone()
            )
            .is_err()
        );
    }

    #[test]
    fn ssh_limit_extends_only_starts_switches_and_restarts() {
        let start: Request = serde_json::from_value(serde_json::json!({
            "op": "start",
            "session": { "kind": "codex", "project": "/tmp/p" }
        }))
        .unwrap();
        let wrapped_owner = Request::Admit {
            cap: None,
            start: Box::new(Request::MachineStart {
                access: MachineAccess::ApprovalRequired,
                start: Box::new(start.clone()),
            }),
        };
        let wrapped_start_anyway = Request::Admit {
            cap: Some(2),
            start: Box::new(Request::MachineStart {
                access: MachineAccess::FullAccess,
                start: Box::new(Request::StartAnyway {
                    start: Box::new(start.clone()),
                }),
            }),
        };
        let test_caller = Caller {
            id: "c1".into(),
            project: PathBuf::from("/tmp/p"),
            permission_answers: false,
            after_reading: None,
            access: None,
        };
        let wrapped_agent = Request::Admit {
            cap: None,
            start: Box::new(Request::Forwarded {
                caller: test_caller.clone(),
                request: Box::new(start.clone()),
            }),
        };
        let switch = Request::SwitchModel {
            id: "s1".into(),
            model: Some("sonnet".into()),
            effort: None,
            ultracode: None,
            fast: None,
        };
        assert_eq!(ssh_limit(&start), Duration::from_secs(115));
        assert_eq!(ssh_limit(&wrapped_owner), Duration::from_secs(115));
        assert_eq!(ssh_limit(&wrapped_start_anyway), Duration::from_secs(115));
        assert_eq!(ssh_limit(&wrapped_agent), Duration::from_secs(115));
        assert_eq!(ssh_limit(&switch), Duration::from_secs(115));
        assert_eq!(
            ssh_limit(&Request::RemoteService { restart: true }),
            Duration::from_secs(55)
        );
        // Every non-start, non-switch, non-restart request stays at 6 s.
        let quick = Duration::from_secs(6);
        for req in [
            Request::List,
            Request::Snapshot,
            Request::RemoteService { restart: false },
            Request::MachineStatus {
                label: None,
                retry: false,
            },
            Request::Close { id: "s1".into() },
            Request::Read {
                id: "s1".into(),
                after: 0,
            },
            Request::AgentGet { id: "s1".into() },
            Request::TeamOpen {
                name: "w1".into(),
                level: None,
            },
            Request::Forwarded {
                caller: test_caller,
                request: Box::new(Request::List),
            },
            Request::Admit {
                cap: None,
                start: Box::new(Request::List),
            },
            Request::Remote {
                machine: "other".into(),
                request: Box::new(start.clone()),
            },
            Request::MachineSettings {
                machine: String::new(),
                inner: Box::new(start),
            },
        ] {
            assert_eq!(ssh_limit(&req), quick, "{req:?}");
        }
    }
}
