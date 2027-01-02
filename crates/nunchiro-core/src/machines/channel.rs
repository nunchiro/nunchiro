//! V2-12m-a: one Nunchiro-owned OpenSSH ControlMaster per machine alias. Its session runs
//! `nunchiro machine relay --stream`, which pushes the remote core's rows whenever they change; one-shot
//! requests ride the same master through `ControlPath`. Every relay line is untrusted data: it can only
//! replace the cached rows of its own alias, never answer or approve anything here.
use super::rows::{Check, Held, Line, What};
use crate::{
    api::{Request, Session},
    sessions::Sessions,
    store,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::{Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The relay wire version. 1 was the v1a one-shot relay (exact package version). Bump it whenever the relay wire
/// changes; a newer local core then still accepts a remote one step behind.
pub const PROTOCOL: u32 = 3;
/// Minimum remote relay protocol that enforces typed `StartSession.permission_mode`.
pub const START_PERMISSION_MODE_PROTOCOL: u32 = 3;
pub fn accepts(remote: u32) -> bool {
    remote == PROTOCOL || remote == PROTOCOL - 1
}
/// The relay's side of the same window: the newer local core decides, so a relay takes its own protocol and the next.
/// What sshd sets for every login and its children.
const SSH_LOGIN_ENV: [&str; 3] = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"];
/// This process runs inside an SSH login.
pub fn ssh_login() -> bool {
    SSH_LOGIN_ENV.iter().any(|k| std::env::var_os(k).is_some())
}
/// Whether the session a core is born in matters for `home`: on macOS, where it decides if the login keychain can be
/// read. A run told which keychain to use (`NUNCHIRO_KEYCHAIN`: every test and scenario, through cargo's and the
/// scenarios' environment) is left out, and so is a home under the temp folder (a test binary started by hand), as
/// neither gets a login keychain item (`start_secrets`): a test run inside an SSH login starts its cores as everywhere
/// else. A fixture that names its `launchctl` opts in.
pub fn login_session_matters(home: &Path) -> bool {
    cfg!(target_os = "macos")
        && (std::env::var_os("NUNCHIRO_LAUNCHCTL").is_some()
            || std::env::var_os("NUNCHIRO_KEYCHAIN").is_none()
                && !crate::start_secrets::temp_home(home))
}
/// The core of `home` was started inside an SSH login (its start record keeps its environment): it lives in that
/// login's security session, where the login keychain cannot be read, and so does every agent it starts.
pub fn core_in_ssh_login(home: &Path) -> bool {
    login_session_matters(home)
        && crate::start_secrets::read_record(&crate::database::record_path(home))
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|v| SSH_LOGIN_ENV.iter().any(|k| v["env"][k].is_string()))
}
/// What the driving machine says for a remote core that `core_in_ssh_login`.
fn ssh_login_note(alias: &str) -> String {
    format!(
        "{alias}: agents there may not be signed in. Nunchiro on that Mac was started inside an SSH login, where the \
         login keychain cannot be read. Log in at that Mac's screen, then run `nunchiro --machine {alias} serve \
         restart` and start its sessions again."
    )
}
pub fn relay_accepts(local: u32) -> bool {
    local == PROTOCOL || local == PROTOCOL + 1
}

#[derive(Deserialize)]
struct RelayEnvelope {
    #[serde(default)]
    protocol: Option<serde_json::Value>,
    #[serde(default)]
    version: Option<serde_json::Value>,
    #[serde(default)]
    request: Option<Box<serde_json::value::RawValue>>,
}

/// Parse an incoming SSH relay stdin envelope without pre-normalizing `request` through
/// `serde_json::Value`, preserving duplicate-key rejection and nesting depth bounds on
/// the inner `Request` payload.
pub fn parse_relay_envelope(
    bytes: &[u8],
    pkg_version: &str,
) -> Result<crate::api::Request, String> {
    let env: RelayEnvelope = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    let window = env
        .protocol
        .as_ref()
        .and_then(|v| v.as_u64())
        .and_then(|p| u32::try_from(p).ok())
        .is_some_and(relay_accepts);
    if !window && env.version.as_ref().and_then(|v| v.as_str()) != Some(pkg_version) {
        return Err(format!("version mismatch: remote nunchiro {pkg_version}"));
    }
    let raw = env
        .request
        .ok_or_else(|| "missing field `request`".to_string())?;
    serde_json::from_str::<crate::api::Request>(raw.get()).map_err(|e| e.to_string())
}
/// V2-12m-a r3: an answered item stays hidden while its answer is on the way, and through one push after it landed
/// (built before the remote applied it). A second push that still lists it shows it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Sending,
    Sent,
    Seen,
}
// The v1a relay's reply to `relay --stream`: it has no channel, so it says no hello.
const V1A_RELAY: &str = "use nunchiro machine status";
// Like the one-shot reply cap.
const LINE_MAX: usize = super::projects::PEER_LIMIT;
// ConnectTimeout plus the remote login shell.
const HELLO_WAIT: Duration = Duration::from_secs(10);
const FIRST_LIST_WAIT: Duration = Duration::from_secs(60);
/// One round of the relay may hold two calls to its core of 15 s each and the wait for a stopping core.
const SILENCE_MAX: Duration = Duration::from_secs(90);
const PASS_MAX: Duration = Duration::from_secs(1);
const BACKOFF_SECS: [u64; 6] = [1, 2, 4, 8, 16, 30];
/// An idle channel's longest wait between stop, retry and hello checks; relay output ends it at once.
const IDLE_WAIT: Duration = Duration::from_millis(250);
/// Idle TTL for an unpinned owner-dispatch ControlMaster started by `--machine` CLI calls when no window is open.
const DISPATCH_IDLE_TTL_MS: u64 = 60_000;
// The waits of `stream` on this thread that ran their whole `IDLE_WAIT`: a test counts them where it once bounded
// the time (`stream_reads_a_large_push_without_sleeping_per_buffer`).
#[cfg(test)]
thread_local!(static TIMED_WAITS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChannelState {
    Connecting,
    Up,
    Reconnecting,
    Down,
    VersionMismatch,
}
/// What V2-12m-b's Machines page reads: the connection state and since when, and the remote's protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Channel {
    pub state: ChannelState,
    pub since_ms: u64,
    /// Why the channel is not up; while it is up, what the owner must do on that machine (`ssh_login_note`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub local_protocol: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_protocol: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_version: Option<String>,
    /// Milliseconds from starting ssh to the relay hello: the one-shot status time of the last connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    /// Informational only, scoped to this live stream. Never used to route or authorize requests.
    #[serde(skip)]
    pub(crate) peer: Option<(String, Option<PeerLink>)>,
    // The control socket's name in `mux/`.
    #[serde(skip)]
    pub slot: usize,
    /// Fable S1: typed hello capability (`"remote_chat"`) advertised by peers that support remote chat/context relay.
    #[serde(skip)]
    pub(crate) remote_chat: bool,
    /// `link_key` when this connection was opened.
    #[serde(skip)]
    pub(crate) link: String,
    /// The address was edited after this connection was opened: the Mac on it may not show its data under this alias.
    /// Not read from `link`, which also differs when only the access of the link was narrowed.
    #[serde(skip)]
    pub(crate) old_address: bool,
}
/// The address an alias has now: its link generation and what is saved for it.
pub(crate) fn link_key(s: &Sessions, alias: &str) -> String {
    let generation = s.remote.routes.generations.get(alias).unwrap_or(&0);
    format!("{generation} {}", address(&s.machine_config(alias)))
}
pub(super) fn address(c: &super::Config) -> String {
    format!("{:?} {:?} {:?}", c.host, c.user, c.port)
}
/// The connection that a portrait may ride: one that is up, to a Mac in the list.
pub(super) fn ride(s: &Sessions, home: &Path, alias: &str) -> Result<Option<usize>, String> {
    super::check_alias_transition(s, alias, false)?;
    let listed = super::is_listed_on_disk(home, alias)
        || (s.remote_aliases(Vec::new()).iter()).any(|listed| listed == alias);
    let channel = s.remote.channels.get(alias).filter(|_| listed);
    let up = channel.filter(|c| c.state == ChannelState::Up);
    Ok(up.map(|c| c.slot))
}
/// `channel_master` for a Lead's request. An edited address is read at the next connection, so until then the open
/// channel may still reach the Mac of the old one: it is not used, and its state says nothing about the new one.
pub(crate) fn lead_master(
    s: &Sessions,
    alias: &str,
    request: &Request,
) -> Result<Option<usize>, String> {
    let channel = s.remote.channels.get(alias);
    if channel.is_some_and(|c| c.link != link_key(s, alias)) {
        return Ok(None);
    }
    super::channel_master(s, alias, request)
}
impl Channel {
    pub(super) fn new(slot: usize) -> Self {
        Self {
            slot,
            peer: None,
            remote_chat: false,
            link: String::new(),
            old_address: false,
            state: ChannelState::Connecting,
            since_ms: crate::queue::now_ms(),
            error: None,
            local_protocol: PROTOCOL,
            remote_protocol: None,
            remote_version: None,
            latency_ms: None,
        }
    }
}

/// The folder must be a real folder of this user with mode 0700; anything else is refused, never repaired, so no
/// other local user can reach a master through it.
pub fn private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let shown = dir.display();
    if let Err(e) = fs::symlink_metadata(dir) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(format!("ssh control folder {shown}: {e}"));
        }
        fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .or_else(|e| {
                (e.kind() == std::io::ErrorKind::AlreadyExists)
                    .then_some(())
                    .ok_or(e)
            })
            .map_err(|e| format!("ssh control folder {shown}: {e}"))?;
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| format!("ssh control folder {shown}: {e}"))?;
    if !meta.file_type().is_dir() {
        return Err(format!(
            "ssh control folder {shown} is not a plain folder; refused"
        ));
    }
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(format!(
            "ssh control folder {shown} is owned by another user; refused"
        ));
    }
    if meta.mode() & 0o777 != 0o700 {
        return Err(format!(
            "ssh control folder {shown} has mode {:o}, not 0700; refused",
            meta.mode() & 0o777
        ));
    }
    Ok(())
}
/// `<NUNCHIRO_HOME>/mux/<slot>`. Slots count this core's channels: unlike a short hash, two aliases never share a
/// socket, and the path fits macOS `sun_path` even under a long test home.
pub fn control_path(home: &Path, slot: usize) -> Result<PathBuf, String> {
    let dir = home.join("mux");
    private_dir(&dir)?;
    let path = dir.join(slot.to_string());
    // OpenSSH binds `<path>.<16 random characters>` first, then renames it.
    if path.as_os_str().len() + 17 > crate::server::SOCKET_PATH_MAX {
        return Err(format!("ssh control path {} is too long", path.display()));
    }
    Ok(path)
}
/// What every ssh vector holds; options only through `-o`, never a config edit. The one `-F` is a rider's `-F none`.
pub(crate) fn ssh_args(master: Option<(&Path, bool)>) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=3",
        "-o",
        "StrictHostKeyChecking=yes",
    ]
    .map(OsString::from)
    .into();
    if let Some((path, own)) = master {
        let mut control = OsString::from("ControlPath=");
        control.push(path);
        let options: &[&str] = if own {
            &[
                "ControlMaster=yes",
                "ControlPersist=no",
                "ServerAliveInterval=15",
                "ServerAliveCountMax=2",
            ]
        } else {
            &["ControlMaster=no"]
        };
        for option in options {
            args.extend(["-o".into(), (*option).into()]);
        }
        args.extend(["-o".into(), control]);
    }
    args
}

/// The relay runs in the remote user's login shell (a Linux host may have no zsh), so its PATH is the one they set up.
/// `sh -c` comes first because the shell that reads this line may be fish or csh, which do not know `${SHELL:-…}`.
/// Both are constants: nothing the user typed is ever in the remote command.
pub(crate) fn remote_command(stream: bool) -> &'static str {
    if stream {
        r#"exec sh -c 'exec "${SHELL:-/bin/sh}" -lc "exec nunchiro machine relay --stream"'"#
    } else {
        r#"exec sh -c 'exec "${SHELL:-/bin/sh}" -lc "exec nunchiro machine relay"'"#
    }
}
/// The whole ssh vector. `master`: `(path, true)` starts the ControlMaster and its streaming relay; `(path, false)`
/// rides it; `None` is a one-shot connection. The alias and the saved host, user and port are checked here and go
/// as their own arguments before `--` or as the destination, never into the remote command.
pub(crate) fn remote_argv(
    home: &Path,
    alias: &str,
    master: Option<(&Path, bool)>,
) -> Result<Vec<OsString>, String> {
    super::valid_alias(alias)?;
    let to = super::discovery::options(home, alias, None)?;
    remote_argv_with_user(alias, None, &to, master)
}

/// Variant of `remote_argv` that accepts an optional ad-hoc SSH `user` override (used by read-only
/// pre-link probes for unlisted Tailscale peers; never weakens `StrictHostKeyChecking=yes` or `BatchMode=yes`).
/// `to`: the saved address, from `discovery::options`.
pub(crate) fn remote_argv_with_user(
    alias: &str,
    user: Option<&str>,
    to: &[OsString],
    master: Option<(&Path, bool)>,
) -> Result<Vec<OsString>, String> {
    use std::os::unix::fs::FileTypeExt;
    super::valid_alias(alias)?;
    let stream = matches!(master, Some((_, true)));
    let mut args = Vec::new();
    // The master alone reads the user's ssh settings (a slow `Match exec` ran for every key). Without them a rider must
    // never connect by itself, so its fallback fails (`transport::request` may send it again). With no socket it
    // connects as a one-shot does, settings and all.
    if let Some((path, false)) = master
        && fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket())
    {
        args.extend(["-F", "none", "-o", "ProxyCommand=/usr/bin/false"].map(OsString::from));
        // A request may start the other core, which keeps its locale. The master passes on those its settings name.
        args.extend(["-o", "SendEnv=LANG", "-o", "SendEnv=LC_*"].map(OsString::from));
    }
    if let Some(u) = user {
        super::discovery::validate(alias, Some(u), None)?;
        args.extend(["-o".into(), format!("User={u}").into()]);
    }
    args.extend_from_slice(to);
    args.extend(ssh_args(master));
    args.extend(["--".into(), alias.into(), remote_command(stream).into()]);
    Ok(args)
}

/// Starts the alias' pinned channel once (owner snapshots / windows). Promotes an existing idle-reaped dispatch
/// channel to pinned so it stays up and reconnects for the core's lifetime.
pub(crate) fn ensure(
    sessions: &mut Sessions,
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    alias: &str,
    stopping: &Arc<AtomicBool>,
) {
    ensure_mode(sessions, registry, home, alias, stopping, true);
}

/// Starts or refreshes an idle-reaped ControlMaster for owner `--machine` CLI dispatches when no window is open.
/// Reaped after `DISPATCH_IDLE_TTL_MS` of inactivity and never enters retry backoff when unpinned.
pub(crate) fn ensure_for_dispatch(
    sessions: &mut Sessions,
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    alias: &str,
    stopping: &Arc<AtomicBool>,
) {
    ensure_mode(sessions, registry, home, alias, stopping, false);
}

fn ensure_mode(
    sessions: &mut Sessions,
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    alias: &str,
    stopping: &Arc<AtomicBool>,
    pin: bool,
) {
    if super::valid_alias(alias).is_err()
        || stopping.load(Ordering::SeqCst)
        || sessions.remote.forgetting.contains(alias)
    {
        return;
    }
    if sessions.remote.refreshing.contains(alias) {
        if let Some(last) = sessions.remote.last_used.get(alias) {
            last.store(crate::queue::now_ms(), Ordering::Relaxed);
        }
        if pin && let Some(p) = sessions.remote.pinned.get(alias) {
            p.store(true, Ordering::SeqCst);
        }
        return;
    }
    let slot = sessions.remote.next_slot;
    sessions.remote.next_slot += 1;
    let cancel = Arc::new(AtomicBool::new(false));
    let retry = Arc::new(AtomicBool::new(false));
    let pinned = Arc::new(AtomicBool::new(pin));
    let last_used = Arc::new(AtomicU64::new(crate::queue::now_ms()));
    sessions.remote.retry.insert(alias.into(), retry.clone());
    sessions.remote.cancel.insert(alias.into(), cancel.clone());
    sessions.remote.pinned.insert(alias.into(), pinned.clone());
    sessions
        .remote
        .last_used
        .insert(alias.into(), last_used.clone());
    sessions
        .remote
        .channels
        .insert(alias.into(), Channel::new(slot));
    sessions.remote.refreshing.insert(alias.into());
    let (registry, home, alias, stopping) = (
        registry.clone(),
        home.to_path_buf(),
        alias.to_string(),
        stopping.clone(),
    );
    thread::spawn(move || {
        // Even after a panic, a stopping core must not wait on this alias forever.
        struct Done<'a>(&'a Mutex<Sessions>, &'a str);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
                s.remote.refreshing.remove(self.1);
                s.remote.cancel.remove(self.1);
                s.remote.retry.remove(self.1);
                s.remote.pinned.remove(self.1);
                s.remote.last_used.remove(self.1);
            }
        }
        let _done = Done(&registry, &alias);
        run(
            &registry,
            &home,
            &alias,
            slot,
            &Stop {
                core: stopping,
                machine: cancel,
                retry,
                pinned,
                last_used,
            },
        );
    });
}

struct Stop {
    core: Arc<AtomicBool>,
    machine: Arc<AtomicBool>,
    retry: Arc<AtomicBool>,
    pinned: Arc<AtomicBool>,
    last_used: Arc<AtomicU64>,
}
impl Stop {
    fn stopped(&self) -> bool {
        self.core.load(Ordering::SeqCst) || self.machine.load(Ordering::SeqCst)
    }
    fn idle_expired(&self) -> bool {
        !self.pinned.load(Ordering::SeqCst)
            && crate::queue::now_ms().saturating_sub(self.last_used.load(Ordering::Relaxed))
                >= DISPATCH_IDLE_TTL_MS
    }
}
enum End {
    Lost(String),
    // The master ended on its own; its exit status is added once it is reaped.
    Closed(String),
    Mismatch(String),
    Idle,
    Stopped,
}
fn run(registry: &Mutex<Sessions>, home: &Path, alias: &str, slot: usize, stopping: &Stop) {
    let mut step = 0;
    let mut was_up = false;
    while !stopping.stopped() {
        let (state, error) = match attempt(
            registry,
            home,
            alias,
            slot,
            stopping,
            &mut step,
            &mut was_up,
        ) {
            End::Stopped => return,
            End::Idle => {
                if let Ok(mut s) = registry.lock()
                    && !stopping.pinned.load(Ordering::SeqCst)
                {
                    s.remote.channels.remove(alias);
                }
                return;
            }
            End::Mismatch(error) => {
                step = BACKOFF_SECS.len() - 1;
                (ChannelState::VersionMismatch, error)
            }
            End::Lost(error) | End::Closed(error) => {
                if !stopping.pinned.load(Ordering::SeqCst) {
                    if let Ok(mut s) = registry.lock()
                        && !stopping.pinned.load(Ordering::SeqCst)
                    {
                        s.remote.channels.remove(alias);
                    }
                    return;
                }
                let state = if was_up && step < BACKOFF_SECS.len() - 1 {
                    ChannelState::Reconnecting
                } else {
                    ChannelState::Down
                };
                (state, error)
            }
        };
        let Ok(mut s) = registry.lock() else { return };
        // V2-5b: the last rows stay, each with the card saying why they are not current.
        // shortcut: a first connection that never came up has no cached rows, so it shows only in machine status (no
        // row card); upgrade when V2-12m-b's machine row carries the card.
        let problem = crate::problems::machine(alias, &error);
        for row in s.remote.cache.get_mut(alias).into_iter().flatten() {
            row.problem = Some(problem.clone());
        }
        set(&mut s, alias, state, Some(error));
        drop(s);
        if state == ChannelState::VersionMismatch && !stopping.pinned.load(Ordering::SeqCst) {
            return;
        }
        let until = Instant::now() + Duration::from_secs(BACKOFF_SECS[step]);
        step = (step + 1).min(BACKOFF_SECS.len() - 1);
        while Instant::now() < until {
            if stopping.retry.swap(false, Ordering::SeqCst) {
                break;
            }
            if stopping.stopped() {
                return;
            }
            thread::sleep(IDLE_WAIT.min(until.saturating_duration_since(Instant::now())));
        }
    }
}
fn set(s: &mut Sessions, alias: &str, state: ChannelState, error: Option<String>) {
    s.changed(); // the window's machine rows
    let Some(channel) = s.remote.channels.get_mut(alias) else {
        return;
    };
    if channel.state == ChannelState::Up && state != ChannelState::Up {
        channel.peer = None;
        channel.latency_ms = None;
    }
    if channel.state != state {
        channel.since_ms = crate::queue::now_ms();
        if s.remote.trees.contains_key(alias) {
            super::projects::changed();
        }
    }
    channel.state = state;
    channel.error = error;
}
fn attempt(
    registry: &Mutex<Sessions>,
    home: &Path,
    alias: &str,
    slot: usize,
    stopping: &Stop,
    step: &mut usize,
    was_up: &mut bool,
) -> End {
    let path = match control_path(home, slot) {
        Ok(path) => path,
        Err(e) => return End::Lost(e),
    };
    // Only this core's channel uses this name in its private folder; a leftover is an earlier master's.
    let _ = fs::remove_file(&path);
    // Before the address is read from disk: an edit in between leaves the old key, never the new one.
    if let Ok(mut s) = registry.lock() {
        let link = link_key(&s, alias);
        if let Some(channel) = s.remote.channels.get_mut(alias) {
            channel.link = link;
            channel.old_address = false;
        }
    }
    let mut command =
        crate::process::command(std::env::var_os("NUNCHIRO_SSH").unwrap_or_else(|| "ssh".into()));
    let args = match remote_argv(home, alias, Some((&path, true))) {
        Ok(a) => a,
        Err(e) => return End::Lost(e),
    };
    command
        .args(args)
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_MACHINE")
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return End::Lost(format!("machine {alias}: SSH {e}")),
    };
    // Older relays drain stdin. Keep it open as the master's lifetime signal.
    if let Some(input) = child.stdin.as_mut() {
        let id = super::health::machine_id(home);
        let _ = writeln!(input, "{id}\n{}", super::rows::ASK);
    }
    let end = stream(&mut child, registry, alias, stopping, step, was_up);
    // The master's group ends here, before wait() frees its PID (and with the core: its stdin closes on exit).
    unsafe {
        libc::killpg(child.id() as i32, libc::SIGKILL);
    }
    let status = child
        .wait()
        .map(|s| s.to_string())
        .unwrap_or_else(|e| e.to_string());
    let _ = fs::remove_file(&path);
    match end {
        End::Closed(stderr) if stderr.contains(V1A_RELAY) => End::Mismatch(format!(
            "version mismatch: remote relay has no channel (protocol 1, v1a), local protocol {PROTOCOL} (nunchiro {})",
            env!("CARGO_PKG_VERSION")
        )),
        End::Closed(stderr) => End::Lost(format!("machine {alias}: SSH {status}: {stderr}")),
        end => end,
    }
}
fn mismatch(channel: Option<&mut Channel>, protocol: u32, version: String) -> End {
    if let Some(channel) = channel {
        channel.remote_protocol = Some(protocol);
        channel.remote_version = Some(version.clone());
        channel.remote_chat = false;
    }
    End::Mismatch(format!(
        "version mismatch: remote protocol {protocol} (nunchiro {version}), local protocol \
         {PROTOCOL} (nunchiro {})",
        env!("CARGO_PKG_VERSION")
    ))
}
#[derive(Default)]
struct Waits {
    passed: Option<Instant>,
    up: Duration,
    silent: Duration,
}
impl Waits {
    /// `Instant` stands still while a Mac sleeps. After any other long stop, the bytes that wait are read first.
    fn pass(&mut self, now: Instant, heard: bool, held: &Held) -> Result<(), String> {
        let passed = self.passed.replace(now).unwrap_or(now);
        let took = now.saturating_duration_since(passed).min(PASS_MAX);
        self.up += took;
        self.silent = match heard {
            true => Duration::ZERO,
            false => self.silent + took,
        };
        if !held.listed && self.up > FIRST_LIST_WAIT {
            return Err(format!(
                "no session list that can be read within {} s",
                FIRST_LIST_WAIT.as_secs()
            ));
        }
        // An older relay may have nothing to say for hours.
        if held.seq > 0 && self.silent > SILENCE_MAX {
            return Err(format!("nothing heard for {} s", SILENCE_MAX.as_secs()));
        }
        Ok(())
    }
}
fn stream(
    child: &mut std::process::Child,
    registry: &Mutex<Sessions>,
    alias: &str,
    stopping: &Stop,
    step: &mut usize,
    was_up: &mut bool,
) -> End {
    let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else {
        return End::Lost("ssh pipes unavailable".into());
    };
    for fd in [out.as_raw_fd(), err.as_raw_fd()] {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1
        {
            return End::Lost(std::io::Error::last_os_error().to_string());
        }
    }
    let started = Instant::now();
    let mut hello = false;
    let (mut held, mut waits) = (Held::default(), Waits::default());
    let mut line = Vec::new();
    let mut stderr = Vec::new();
    let mut buf = vec![0; 64 * 1024];
    let mut err_open = true;
    loop {
        if stopping.stopped() {
            return End::Stopped;
        }
        if hello && stopping.idle_expired() {
            return End::Idle;
        }
        let (mut progress, mut heard) = (false, false);
        match err.read(&mut buf) {
            // A closed stderr stays readable (EOF) and would make the poll below spin.
            Ok(0) => err_open = false,
            Ok(n) => {
                progress = true;
                // Keep only the tail for the error text.
                stderr.extend_from_slice(&buf[..n]);
                let cut = stderr.len().saturating_sub(4096);
                stderr.drain(..cut);
            }
            _ => {}
        }
        match out.read(&mut buf) {
            Ok(0) => {
                while let Ok(n @ 1..) = err.read(&mut buf) {
                    stderr.extend_from_slice(&buf[..n]);
                }
                let cut = stderr.len().saturating_sub(4096);
                stderr.drain(..cut);
                return End::Closed(clean_text(&stderr));
            }
            Ok(n) => {
                (progress, heard) = (true, true);
                for &byte in &buf[..n] {
                    if byte != b'\n' {
                        line.push(byte);
                        if line.len() > LINE_MAX {
                            return End::Lost(format!("machine {alias}: relay line over 8 MiB"));
                        }
                        continue;
                    }
                    let text = std::mem::take(&mut line);
                    if hello {
                        // Q9 pin-J9-1: not at the hello, so a relay that greets and then exits (its core cannot start),
                        // or whose list always fails, backs off instead of reopening SSH every second.
                        match accept(registry, alias, stopping, &mut held, &text) {
                            Ok(()) if held.steady => *step = 0,
                            Ok(()) => {}
                            Err(e) => return End::Lost(format!("machine {alias}: {e}")),
                        }
                        continue;
                    }
                    match greet(&text) {
                        Ok((protocol, version, remote_chat)) if accepts(protocol) => {
                            hello = true;
                            *was_up = true;
                            let Ok(mut s) = registry.lock() else {
                                return End::Stopped;
                            };
                            record_hello(&mut s, alias, protocol, version, remote_chat, started);
                        }
                        Ok((protocol, version, _)) => {
                            let mut s = registry.lock().ok();
                            let channel = s.as_mut().and_then(|s| s.remote.channels.get_mut(alias));
                            return mismatch(channel, protocol, version);
                        }
                        Err(e) => return End::Lost(format!("machine {alias}: {e}")),
                    }
                }
            }
            Err(e)
                if [
                    std::io::ErrorKind::WouldBlock,
                    std::io::ErrorKind::Interrupted,
                ]
                .contains(&e.kind()) => {}
            Err(e) => return End::Lost(e.to_string()),
        }
        if hello && let Err(e) = waits.pass(Instant::now(), heard, &held) {
            return End::Lost(format!("machine {alias}: {e}"));
        }
        if !hello && started.elapsed() > HELLO_WAIT {
            return End::Lost(format!(
                "machine {alias}: no relay hello within {} s: {}",
                HELLO_WAIT.as_secs(),
                clean_text(&stderr)
            ));
        }
        if !progress {
            // Wait on readiness, not on time: a sleep here capped the stream at one pipe buffer per tick (V2.5-41).
            // The timeout only bounds how late the stop and hello checks above run (it was 20 ms: 50 wakes a second
            // for an idle machine).
            let err_fd = if err_open { err.as_raw_fd() } else { -1 };
            wait_readable([out.as_raw_fd(), err_fd]);
        }
    }
}
/// Returns when one of `fds` is readable (a negative one is skipped), or after `IDLE_WAIT`.
fn wait_readable(fds: [std::os::fd::RawFd; 2]) {
    let mut fds = fds.map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let _ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, IDLE_WAIT.as_millis() as i32) };
    #[cfg(test)]
    if _ready == 0 {
        TIMED_WAITS.set(TIMED_WAITS.get() + 1);
    }
}
#[derive(Debug, Clone)]
pub(crate) struct PeerLink {
    pub to: String,
    pub access: super::policy::LinkAccess,
    pub transport: String,
    pub state: String,
}

impl PeerLink {
    fn bounded(id: &str, link: super::policy::LinkView) -> Option<Self> {
        if !link.editable
            || link.from != id
            || !super::health::valid_peer_id(&link.to)
            || !matches!(
                link.transport.as_str(),
                "ssh" | "tailscale" | "ssh+tailscale"
            )
            || !matches!(
                link.state.as_str(),
                "standby" | "in_use" | "offline" | "update_needed" | "updating_access"
            )
        {
            return None;
        }
        Some(Self {
            to: link.to,
            access: link.access,
            transport: link.transport,
            state: link.state,
        })
    }
}

// Called under the registry lock, like other metadata edits. Never create a link for a probe.
pub(crate) fn learn_peer(s: &Sessions, alias: &str, id: &str) -> bool {
    let home = s.home();
    if !super::health::valid_peer_id(id) || id == super::health::machine_id(home) {
        return false;
    }
    let (Ok(known), Ok(file)) = (super::known(home), super::policy::load_v2(home)) else {
        return false;
    };
    let aliases = s.remote_aliases(known);
    let is_ro_alias = file
        .machines
        .get(alias)
        .is_some_and(|e| e.read_only.is_some());
    if (!aliases.iter().any(|a| a == alias) && !is_ro_alias)
        || aliases
            .iter()
            .chain(file.machines.keys())
            .any(|a| a.eq_ignore_ascii_case(id))
    {
        return false;
    }
    super::meta::save_peer(home, file, alias, id);
    true
}

/// What the other Mac lets this window draw. An older core leaves parts out.
struct Shown {
    tree: Option<Vec<super::projects::TreeProject>>,
    decisions: Option<super::projects::PeerDecisions>,
    roads: Option<super::roads::Roads>,
}

fn accept_peer(
    s: &mut Sessions,
    alias: &str,
    stopping: &Stop,
    id: String,
    link: Option<PeerLink>,
    shown: Shown,
) {
    let Shown {
        tree,
        decisions,
        roads,
    } = shown;
    if stopping.stopped()
        || s.remote
            .channels
            .get(alias)
            .is_none_or(|c| c.state != ChannelState::Up || c.old_address)
    {
        return;
    }
    let allowed = s
        .remote
        .health
        .get(alias)
        .is_none_or(|h| h.machine.id == id)
        && learn_peer(s, alias, &id);
    // Stages of another Mac that was behind this alias go, also when this one may not show its own yet.
    let held = s.remote.roads.get(alias);
    let last = held.filter(|(machine, _)| *machine == id);
    let next = if allowed {
        super::roads::merge(last.map(|(_, r)| r.as_ref()), roads).map(|r| (id.clone(), Arc::new(r)))
    } else {
        last.cloned()
    };
    if held != next.as_ref() {
        match next {
            Some(next) => s.remote.roads.insert(alias.into(), next),
            None => s.remote.roads.remove(alias),
        };
        super::projects::changed();
    }
    if let Some(channel) = s.remote.channels.get_mut(alias) {
        channel.peer = allowed.then_some((id, link));
    }
    if allowed && s.remote.decisions.get(alias).map(Arc::as_ref) != decisions.as_ref() {
        if let Some(decisions) = decisions {
            s.remote.decisions.insert(alias.into(), Arc::new(decisions));
        } else {
            s.remote.decisions.remove(alias);
        }
        s.changed();
    }
    if allowed && s.remote.trees.get(alias) != tree.as_ref() {
        if let Some(tree) = tree {
            s.remote.trees.insert(alias.into(), tree);
        } else {
            s.remote.trees.remove(alias);
        }
        super::projects::changed();
    }
}

fn record_hello(
    s: &mut Sessions,
    alias: &str,
    protocol: u32,
    version: String,
    remote_chat: bool,
    started: Instant,
) {
    set(s, alias, ChannelState::Up, None);
    if let Some(channel) = s.remote.channels.get_mut(alias) {
        channel.remote_protocol = Some(protocol);
        channel.remote_version = Some(version);
        channel.remote_chat = remote_chat;
        channel.latency_ms = Some(started.elapsed().as_millis() as u64);
    }
}
fn greet(line: &[u8]) -> Result<(u32, String, bool), String> {
    match serde_json::from_slice::<Line>(line).map(|line| line.what) {
        Ok(What::Hello {
            protocol,
            version,
            capabilities,
        }) if !version.is_empty()
            && version.len() <= 64
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-+.".contains(&b)) =>
        {
            let remote_chat = capabilities.iter().take(64).any(|c| c == "remote_chat");
            Ok((protocol, version, remote_chat))
        }
        _ => Err("the relay did not start with a valid hello".into()),
    }
}
fn apply_pushed_rows(
    s: &mut Sessions,
    alias: &str,
    mut rows: Vec<Session>,
    ssh_login: bool,
    moves_marks: bool,
) -> (bool, Option<(PathBuf, super::routes::RouteStore)>) {
    let pushed: BTreeSet<String> = rows
        .iter()
        .flat_map(|r| r.pending.iter().map(|d| d.id.clone()))
        .collect();
    let mut unseen_pending = BTreeSet::new();
    if let Some(unseen) = s.remote.unseen_starts.get_mut(alias) {
        for row in &rows {
            unseen.remove(&row.id);
        }
        unseen_pending.extend(
            unseen
                .values()
                .flat_map(|r| r.pending.iter().map(|d| d.id.clone())),
        );
        rows.extend(unseen.values().cloned());
    }
    let answered = s.remote.answered.entry(alias.into()).or_default();
    answered.retain(|id, mark| {
        if !moves_marks || unseen_pending.contains(id) && !pushed.contains(id) {
            return true;
        }
        let keep = pushed.contains(id) && *mark != Mark::Seen;
        if *mark == Mark::Sent {
            *mark = Mark::Seen;
        }
        keep
    });
    for row in &mut rows {
        row.pending.retain(|d| !answered.contains_key(&d.id));
    }
    let now_ms = crate::queue::now_ms();
    // Carbon S1.1: drop any pushed row whose id is already actively owned by another peer.
    rows.retain(|row| {
        !s.remote
            .routes
            .machine_for(&row.id)
            .is_some_and(|owner| owner != alias)
            && !s
                .remote
                .cache
                .iter()
                .any(|(other, list)| other != alias && list.iter().any(|r| r.id == row.id))
    });
    let mut routes_changed = false;
    for row in &rows {
        if !s.is_local(&row.id)
            && s.remote
                .routes
                .record(&row.id, alias, None, Some(row.project.clone()), now_ms)
        {
            routes_changed = true;
        }
    }
    let routes_to_save = routes_changed.then(|| (s.remote_home(), s.remote.routes.clone()));
    let rows_changed = match s.remote.cache.get(alias) {
        Some(prev) => serde_json::to_vec(prev).ok() != serde_json::to_vec(&rows).ok(),
        None => true,
    };
    // A newly started session can turn an opaque key into a known session folder.
    if rows_changed
        && s.remote.trees.contains_key(alias)
        && let Some(prev) = s.remote.cache.get(alias)
        && prev
            .iter()
            .map(|r| (&r.project, &r.repo))
            .ne(rows.iter().map(|r| (&r.project, &r.repo)))
    {
        super::projects::changed();
    }
    s.remote.cache.insert(alias.into(), rows);
    let mut error_changed = false;
    if let Some(channel) = s.remote.channels.get_mut(alias)
        && channel.state == ChannelState::Up
    {
        let next_error = ssh_login.then(|| ssh_login_note(alias));
        error_changed = channel.error != next_error;
        channel.error = next_error;
    }
    let wake = rows_changed || error_changed;
    if wake {
        s.changed();
    }
    (wake, routes_to_save)
}

// A malformed, unknown or repeated-hello line is dropped; a lost change shows at the next number.
fn accept(
    registry: &Mutex<Sessions>,
    alias: &str,
    stopping: &Stop,
    held: &mut Held,
    line: &[u8],
) -> Result<(), String> {
    let Ok(line) = serde_json::from_slice::<Line>(line) else {
        return Ok(());
    };
    let moves_marks = match line.what {
        What::Hello { .. } => return Ok(()),
        What::Peer {
            machine_id,
            link,
            mut tree,
            decisions,
            roads,
        } => {
            if super::health::valid_peer_id(&machine_id) {
                if let Some(rows) = &mut tree {
                    super::projects::validate(rows);
                }
                let link = link.and_then(|l| PeerLink::bounded(&machine_id, l));
                let decisions = decisions.and_then(super::projects::PeerDecisions::read);
                let roads = roads.map(super::roads::Roads::read);
                if let Ok(mut s) = registry.lock() {
                    let shown = Shown {
                        tree,
                        decisions,
                        roads,
                    };
                    accept_peer(&mut s, alias, stopping, machine_id, link, shown);
                }
            }
            return Ok(());
        }
        _ => match held.apply(alias, line)? {
            Check::Open => return Ok(()),
            check => check == Check::Rows,
        },
    };
    let home = {
        let Ok(s) = registry.lock() else {
            return Ok(());
        };
        if stopping.stopped() {
            return Ok(());
        }
        s.remote_home()
    };
    let listed_on_disk = super::is_listed_on_disk(&home, alias);
    let mut wake = false;
    let mut routes_to_save = None;
    if let Ok(mut s) = registry.lock()
        && !stopping.stopped()
    {
        // Only listed/linked machines may own pushed session rows or sticky routes.
        if !listed_on_disk && !s.remote_aliases(Vec::new()).iter().any(|a| a == alias) {
            return Ok(());
        }
        (wake, routes_to_save) = apply_pushed_rows(
            &mut s,
            alias,
            held.rows.clone(),
            held.ssh_login,
            moves_marks,
        );
    }
    if let Some((home, store)) = routes_to_save
        && let Err(e) = store.save(&home)
    {
        eprintln!("remote routes not saved yet: {e}");
    }
    if wake {
        crate::pty::wake_windows();
    }
    Ok(())
}
/// Rows keep only well-formed, unique ids, and only the decisions of their own session.
pub(crate) fn clean(alias: &str, rows: Vec<Session>) -> Vec<Session> {
    let mut ids = BTreeSet::new();
    rows.into_iter()
        .filter(|row| store::valid_id(&row.id) && ids.insert(row.id.clone()))
        .map(|mut row| {
            let mut items = BTreeSet::new();
            row.pending.retain(|d| {
                d.session_id == row.id && store::valid_id(&d.id) && items.insert(d.id.clone())
            });
            row.attention.activity = row
                .attention
                .activity
                .as_deref()
                .and_then(crate::queue::activity::sanitize_and_truncate);
            row.bot_face = (row.bot_face).filter(|sha| crate::team::face::is_hex(sha, 64));
            row.machine = Some(alias.into());
            row
        })
        .collect()
}
// Remote stderr reaches only the status text: control characters out, bounded.
fn clean_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(512)
        .collect()
}
#[cfg(test)]
#[path = "channel_tests.rs"]
mod channel_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    fn argv_home(name: &str, settings: &str) -> PathBuf {
        let home = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("argv-{name}-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join("settings.json"), settings).unwrap();
        home
    }
    // The remote command no longer names /bin/zsh; the whole vector is pinned, strict host-key options included.
    #[test]
    fn remote_argv_is_pinned() {
        let home = argv_home(
            "pin",
            r#"{"machines":{"box":{"host":"box.lan","user":"me","port":2222}}}"#,
        );
        let text = |master| -> Vec<String> {
            remote_argv(&home, "box", master)
                .unwrap()
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect()
        };
        let head = "-o HostName=box.lan -o User=me -o Port=2222 -o BatchMode=yes -o ConnectTimeout=3 -o StrictHostKeyChecking=yes";
        assert_eq!(
            text(None).join(" "),
            format!(
                r#"{head} -- box exec sh -c 'exec "${{SHELL:-/bin/sh}}" -lc "exec nunchiro machine relay"'"#
            )
        );
        assert_eq!(
            text(Some((Path::new("/m/0"), true))).join(" "),
            format!(
                r#"{head} -o ControlMaster=yes -o ControlPersist=no -o ServerAliveInterval=15 -o ServerAliveCountMax=2 -o ControlPath=/m/0 -- box exec sh -c 'exec "${{SHELL:-/bin/sh}}" -lc "exec nunchiro machine relay --stream"'"#
            )
        );
        // The command is one argument, the last one, and the alias is the only thing after `--` before it.
        let args = text(Some((Path::new("/m/0"), false)));
        assert_eq!(args[args.len() - 3..], ["--", "box", remote_command(false)]);
        let _ = fs::remove_dir_all(home);
    }
    // Shell and option characters in any user-supplied field stop the vector from being built at all.
    #[test]
    fn remote_argv_refuses_hostile_fields() {
        let hostile = [
            "x;touch /tmp/p",
            "$(id)",
            "`id`",
            "a b",
            "a'b",
            "a\"b",
            "a\nb",
            "a|b",
            "a&b",
            "-oProxyCommand=id",
        ];
        let home = argv_home("alias", "{}");
        for alias in hostile {
            assert!(remote_argv(&home, alias, None).is_err(), "alias {alias:?}");
        }
        let _ = fs::remove_dir_all(home);
        for field in ["host", "user"] {
            for value in hostile {
                let mut config = serde_json::json!({"host":"box.lan","user":"me","port":22});
                config[field] = value.into();
                let home = argv_home(
                    "field",
                    &serde_json::json!({"machines":{"box":config}}).to_string(),
                );
                assert!(
                    remote_argv(&home, "box", None).is_err(),
                    "{field} {value:?}"
                );
                let _ = fs::remove_dir_all(home);
            }
        }
        for port in ["0", "65536", "\"22;id\"", "-1"] {
            let home = argv_home(
                "port",
                &format!(r#"{{"machines":{{"box":{{"host":"box.lan","port":{port}}}}}}}"#),
            );
            assert!(remote_argv(&home, "box", None).is_err(), "port {port}");
            let _ = fs::remove_dir_all(home);
        }
        for command in [remote_command(false), remote_command(true)] {
            assert!(!command.contains("zsh") && !command.contains("box"));
        }
    }

    // V2.5-23 r3: the latency belongs to the connection that said hello; leaving Up drops it, staying Up keeps it.
    #[test]
    fn latency_cleared_when_state_leaves_up() {
        let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("latency-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let mut s = Sessions::open(&home).unwrap();
        let mut channel = Channel::new(0);
        channel.state = ChannelState::Up;
        channel.latency_ms = Some(42);
        s.remote.channels.insert("box".into(), channel);
        set(&mut s, "box", ChannelState::Up, None);
        assert_eq!(s.remote.channels["box"].latency_ms, Some(42));
        set(
            &mut s,
            "box",
            ChannelState::Reconnecting,
            Some("lost".into()),
        );
        assert_eq!(s.remote.channels["box"].latency_ms, None);
        let _ = fs::remove_dir_all(&home);
    }

    // V2.5-41: a pipe that refills after each drain used to cost a 20 ms sleep per pipe buffer (16 KiB on macOS),
    // so a large push took ~10 s and a 9 MB line ~14 s. The stream now waits on readiness, not on time.
    #[test]
    fn stream_reads_a_large_push_without_sleeping_per_buffer() {
        let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("stream-rate-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let registry = Mutex::new(Sessions::open(&home).unwrap());
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "printf '{\"type\":\"hello\",\"protocol\":2,\"version\":\"0\"}\\n'; head -c 9000000 /dev/zero | tr '\\0' a; sleep 30",
            ])
            .process_group(0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stop = Stop {
            core: Arc::default(),
            machine: Arc::default(),
            retry: Arc::default(),
            pinned: Arc::new(AtomicBool::new(true)),
            last_used: Arc::default(),
        };
        let started = Instant::now();
        TIMED_WAITS.set(0);
        let end = stream(&mut child, &registry, "box", &stop, &mut 0, &mut false);
        let (took, timed) = (started.elapsed(), TIMED_WAITS.get());
        unsafe {
            libc::killpg(child.id() as i32, libc::SIGKILL);
        }
        let _ = child.wait();
        let _ = fs::remove_dir_all(&home);
        assert!(
            matches!(&end, End::Lost(e) if e.contains("over 8 MiB")),
            "the oversize line drops the master"
        );
        // Counted, not timed (on a busy machine the same read took 4.2 s of a 4 s bound): a wait that ran its whole
        // time, although the relay had more to send, is what a sleep per buffer is. 8 MiB needs at least 128 reads of
        // the 64 KiB buffer, so a sleep per buffer gives 128 timed waits or more; waiting on readiness gives one only
        // when the relay itself was silent for the whole `IDLE_WAIT` (its start on a busy machine).
        eprintln!("8 MiB took {took:?} with {timed} timed waits");
        assert!(
            timed < 32,
            "{timed} waits ran their whole time while 8 MiB arrived"
        );
    }

    // L6-3: a remote session push with a new pending card wakes an idle local window immediately
    // rather than waiting for IDLE_EVERY or NUNCHIRO_WINDOW_TICK_MS.
    #[test]
    fn ssh_relay_accept_wakes_idle_window_immediately() {
        let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("ssh-wake-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        crate::machines::remember(&home, "box").unwrap();
        crate::http::output_counts(&home)
            .tick_ms
            .store(5000, Ordering::SeqCst);
        let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
        let stopping = Arc::new(AtomicBool::new(false));
        let (port, token) = crate::http::spawn(&home, registry.clone(), stopping.clone()).unwrap();
        let mut ws = crate::http::tests::connect(port, &token);
        if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
            s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        }
        // Drain initial layout + empty snapshot frames, then let the window park past SNAPSHOT_EVERY.
        let warmup = Instant::now() + Duration::from_millis(250);
        while Instant::now() < warmup {
            let _ = ws.read();
        }
        let now = crate::queue::now_ms();
        let payload = serde_json::json!({
            "type": "sessions",
            "sessions": [{
                "id": "remote-sess-1",
                "kind": "claude",
                "project": "/tmp/remote-proj",
                "cwd": "/tmp/remote-proj",
                "label": "Remote Seat",
                "state": "running",
                "agent_session_id": null,
                "agent_version": null,
                "untested": false,
                "pid": null,
                "pending": [{
                    "id": "remote-card-1",
                    "session_id": "remote-sess-1",
                    "scope": "session",
                    "kind": "permission",
                    "text": "Allow Bash?",
                    "choices": [{"label": "Allow", "keys": ["1"], "changes_settings": false}],
                    "sources": ["hook"],
                    "observed_at": now,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null
                }]
            }],
            "ssh_login": false
        })
        .to_string();
        let stop = Stop {
            core: stopping.clone(),
            machine: Arc::default(),
            retry: Arc::default(),
            pinned: Arc::new(AtomicBool::new(true)),
            last_used: Arc::default(),
        };
        let (sent, held) = (Instant::now(), &mut Held::default());
        let _ = accept(&registry, "box", &stop, held, payload.as_bytes());
        let deadline = sent + Duration::from_millis(500);
        let mut received_at = None;
        while Instant::now() < deadline {
            if let Ok(tungstenite::Message::Text(text)) = ws.read()
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
                && v["event"] == "snapshot"
                && v["sessions"].as_array().is_some_and(|rows| {
                    rows.iter().any(|r| {
                        r["id"] == "remote-sess-1"
                            && r["pending"]
                                .as_array()
                                .is_some_and(|p| p.iter().any(|c| c["id"] == "remote-card-1"))
                    })
                })
            {
                received_at = Some(sent.elapsed());
                break;
            }
        }
        stopping.store(true, Ordering::SeqCst);
        let _ = fs::remove_dir_all(&home);
        let elapsed = received_at.expect("window never received remote pending card within 500ms");
        assert!(
            elapsed < Duration::from_millis(200),
            "remote pending card arrived in {elapsed:?}, expected < 200ms"
        );
    }

    #[test]
    fn unpinned_dispatch_channel_expires_after_idle_ttl_while_pinned_never_does() {
        let now = crate::queue::now_ms();
        let stop = Stop {
            core: Arc::default(),
            machine: Arc::default(),
            retry: Arc::default(),
            pinned: Arc::new(AtomicBool::new(false)),
            last_used: Arc::new(AtomicU64::new(now)),
        };
        assert!(
            !stop.idle_expired(),
            "fresh unpinned channel must stay alive"
        );
        stop.last_used
            .store(now.saturating_sub(DISPATCH_IDLE_TTL_MS), Ordering::Relaxed);
        assert!(
            stop.idle_expired(),
            "unpinned channel past DISPATCH_IDLE_TTL_MS must expire"
        );
        stop.pinned.store(true, Ordering::SeqCst);
        assert!(
            !stop.idle_expired(),
            "channel promoted to pinned by a window must never idle-expire"
        );
    }
}
