//! Antigravity (`agy acp`, or an entry whose command is a recorded managed runtime): the fixed variables its runs get,
//! the gate on its Google sign-in link, and the gate on the redirect URL the owner pastes when the sign-in was
//! finished on another device. Behaviour after T3 Code's Antigravity sign-in. Used only for the entry named
//! `antigravity`. The agent keeps its own login: Nunchiro stores no token and never opens `acp_token.json`.
use super::{
    antigravity_runtime::{self as runtime, Layout},
    config::Entry,
    probe::AuthMethod,
};
use crate::{
    account_signin::{decode, path, split},
    store,
};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

pub(super) const NAME: &str = "antigravity";
pub(super) const OAUTH: &str = "oauth-personal";
/// The 1.4.1 runtime writes its link to stderr after exactly this.
const STDERR_PREFIX: &str = "Open the following link to authenticate the ACP server: ";
pub(super) const FORWARD_LIMIT: Duration = Duration::from_secs(10);
const MAX_URL: usize = 4_096;
/// What follows the sign-in helper's folder in a sign-in run's `PATH`: fixed system folders, never the login `PATH`.
const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
/// Each authorize path Google's link may have, with the redirect prefix and callback path that go with it: the runtime
/// 1.5.28 hands `open` the first, the 1.4.1 runtime and the CLI show the second.
const FORMS: [(&str, &str, &str); 2] = [
    ("/o/oauth2/auth", "http://localhost:", "/auth/callback"),
    ("/o/oauth2/v2/auth", "http://127.0.0.1:", "/"),
];

/// The Google request an attempt showed: a pasted redirect must be for this port and path and carry this state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pending {
    pub(super) link: String,
    pub(super) port: u16,
    pub(super) state: String,
    /// The redirect the link names, without its query: `http://localhost:<port>/auth/callback` or
    /// `http://127.0.0.1:<port>/`.
    redirect: String,
    /// Its path, which the pasted redirect's query is sent back to.
    callback_path: &'static str,
}

impl Pending {
    /// The HTTP `Host` authority of `redirect` (`localhost:<port>` or `127.0.0.1:<port>`).
    pub(super) fn host(&self) -> &str {
        self.redirect
            .strip_prefix("http://")
            .and_then(|s| s.strip_suffix(self.callback_path))
            .unwrap_or("")
    }
}

/// Every value of query key `name`, decoded. Keys compare decoded and a key without `=` has an empty value, as the
/// server reads them (`account_signin::param` cannot tell an absent key from a repeated one). None on a bad escape.
fn values(url: &str, name: &str) -> Option<Vec<String>> {
    let mut found = vec![];
    for pair in url.split_once('?')?.1.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if decode(key)? == name {
            found.push(decode(value)?);
        }
    }
    Some(found)
}

fn one(url: &str, name: &str) -> Option<String> {
    let mut all = values(url, name)?;
    (all.len() == 1).then(|| all.remove(0))
}

/// The one gate for a link this card shows or opens: Google's own authorize page, asking for a code, with the redirect
/// that goes with its path, to an unprivileged port of this machine, and nothing else.
pub(super) fn auth_request(link: &str) -> Option<Pending> {
    let (host, rest) = split(link, "https://")?;
    let (_, base, callback_path) = FORMS.into_iter().find(|(p, ..)| *p == path(rest))?;
    if host != "accounts.google.com" || link.contains('#') {
        return None;
    }
    let state = one(rest, "state").filter(|s| (1..=512).contains(&s.chars().count()))?;
    if one(rest, "response_type")? != "code" {
        return None;
    }
    let redirect = one(rest, "redirect_uri")?;
    let port = redirect.strip_prefix(base)?.strip_suffix(callback_path)?;
    if port.starts_with('0') || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Pending {
        link: link.to_string(),
        port: port.parse().ok().filter(|p| *p >= 1024)?,
        state,
        redirect,
        callback_path,
    })
}

/// The path and query to send to the agent's own listener, when `pasted` is the redirect of `pending` and nothing else.
pub(super) fn callback(pending: &Pending, pasted: &str) -> Option<String> {
    if pasted.len() > MAX_URL
        || !pasted.bytes().all(|b| b.is_ascii_graphic())
        || pasted.contains('#')
    {
        return None;
    }
    let query = pasted.strip_prefix(&format!("{}?", pending.redirect))?;
    if values(pasted, "state")? != [pending.state.as_str()] {
        return None;
    }
    // None: repeated or empty. Some(false): absent.
    let filled = |name| match values(pasted, name)?.as_slice() {
        [] => Some(false),
        [value] if !value.is_empty() => Some(true),
        _ => None,
    };
    let (code, error) = (filled("code")?, filled("error")?);
    let iss = values(pasted, "iss")?;
    (code != error && (iss.is_empty() || iss == ["https://accounts.google.com"]))
        .then(|| format!("{}?{query}", pending.callback_path))
}

/// One GET of `path_and_query` to this machine's `port` with `Host: {host}`; true only for a 2xx status. A redirect is
/// never followed, and the body is never returned or logged. No curl: its arguments would show the auth code to other processes.
pub(super) fn forward(port: u16, host: &str, path_and_query: &str, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&address, limit) else {
        return false;
    };
    let request =
        format!("GET {path_and_query} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    if stream.set_write_timeout(Some(limit)).is_err()
        || stream.write_all(request.as_bytes()).is_err()
    {
        return false;
    }
    let mut head = [0u8; 4096];
    let mut got = 0;
    while got < head.len() && !head[..got].contains(&b'\n') {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return false;
        }
        match stream.read(&mut head[got..]) {
            Ok(n) if n > 0 => got += n,
            _ => return false,
        }
    }
    let head = String::from_utf8_lossy(&head[..got]);
    let mut status = head.lines().next().unwrap_or("").split_ascii_whitespace();
    status.next().is_some_and(|v| v.starts_with("HTTP/1."))
        && status
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .is_some_and(|s| (200..=299).contains(&s))
}

/// Every link the runtime wrote to stderr so far (whole lines only: a chunk cut mid-link waits).
pub(super) fn stderr_links(scan: &str) -> impl Iterator<Item = &str> {
    scan.split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .filter_map(|line| line.strip_prefix(STDERR_PREFIX))
        .map(str::trim_end)
}

/// `BROWSER` as Python's `webbrowser` reads it: split on ":", then shell-split, and `%s` is the link.
pub(super) fn browser(helper: &Path) -> Result<String, String> {
    helper
        .to_str()
        .filter(|p| {
            !p.chars()
                .any(|c| matches!(c, ':' | '\'' | '%') || c.is_control())
        })
        .map(|p| format!("'{p}' %s"))
        .ok_or_else(|| "the agent cannot take the sign-in helper's path".to_string())
}

/// A sign-in run's whole `PATH`: the helper's own folder, where it is the only `open`, then fixed system folders.
/// The runtime runs `open <link>` through `PATH`, so the link reaches the helper and from it only `auth_request`.
fn sign_in_path(helper: &Path) -> Result<String, String> {
    helper
        .parent()
        .and_then(Path::to_str)
        .filter(|p| p.starts_with('/') && !p.chars().any(|c| c == ':' || c.is_control()))
        .map(|p| format!("{p}:{SYSTEM_PATH}"))
        .ok_or_else(|| "the agent cannot take the sign-in helper's path".to_string())
}

/// The runtime's own profile folder (`--gemini-dir` and `GEMINI_HOME`), so it never shares `~/.gemini` with the CLI.
pub(super) fn profile(home: &Path) -> Result<PathBuf, String> {
    let mut folder = home.to_path_buf();
    for part in ["providers", NAME, "profile"] {
        folder.push(part);
        store::private_dir(&folder)?;
    }
    Ok(folder)
}

/// True when `command` is a managed Antigravity runtime: the command of a folder with a known install record.
pub(super) fn is_runtime(command: &Path) -> bool {
    runtime::layout(command).is_some()
}

/// The closed list of fixed variables for a run of the runtime `layout` against `gemini_home`. With `helper` (a sign-in
/// run) the helper also gets the link, and `PATH` is exactly its folder and the fixed system folders.
pub(super) fn runtime_env(
    layout: &Layout,
    gemini_home: &Path,
    helper: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    let gemini_home = ("GEMINI_HOME".into(), gemini_home.display().to_string());
    let mut vars = match layout {
        Layout::Current => vec![
            gemini_home,
            // No self-update, and its sign-in in a file under its profile instead of the login Keychain.
            ("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into()),
            ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "1".into()),
        ],
        Layout::Legacy { harness } => vec![
            (
                "ANTIGRAVITY_HARNESS_PATH".into(),
                harness.display().to_string(),
            ),
            gemini_home,
            ("AGY_ACP_FORCE_FILE_STORAGE".into(), "1".into()),
            ("PYTHONUNBUFFERED".into(), "1".into()),
            // The runtime never opens the owner's browser by itself.
            (
                "BROWSER".into(),
                helper.map_or_else(|| Ok("/usr/bin/true".into()), browser)?,
            ),
        ],
    };
    if let Some(helper) = helper {
        vars.push(("PATH".into(), sign_in_path(helper)?));
    }
    Ok(vars)
}

/// Safe host shell variables an interactive managed Antigravity session needs so `run_command` can start
/// (`os.UserConfigDir()` requires `HOME`; tools need `PATH`/`TMPDIR`). Confined sign-in and install probes do not call
/// this; Seatbelt `(deny lsopen)` applies to home-lock (`DailyLock`) seats.
const SESSION_ENV: &[&str] = &["HOME", "PATH", "TMPDIR", "USER", "SHELL", "LANG"];

/// True when `entry` or `command` targets Antigravity or a managed Antigravity runtime under `home`.
pub(super) fn applies(home: &Path, entry: &Entry, command: &Path) -> bool {
    entry.name == NAME
        || runtime::is_in_runtime(home, &entry.command)
        || command
            .to_str()
            .is_some_and(|c| runtime::is_in_runtime(home, c))
}

/// Canonical usage-ledger provider key: `"antigravity"` when `entry` targets Antigravity or `agy`, else `"acp:<name>"`.
pub(super) fn usage_provider(home: &Path, entry: &Entry, resolved: Option<&Path>) -> String {
    let cmd = resolved.unwrap_or_else(|| Path::new(&entry.command));
    if applies(home, entry, cmd) || cmd.file_name().is_some_and(|n| n == "agy") {
        NAME.to_string()
    } else {
        format!("acp:{}", entry.name)
    }
}

/// True only when `entry` / `resolved` is Antigravity 1.5+ (`agy acp` CLI or managed `Layout::Current`),
/// which supports `--dangerously-skip-permissions`. Legacy Antigravity 1.4.1 (`Layout::Legacy`) and all
/// other ACP server binaries reject that flag at spawn.
pub(super) fn supports_skip_permissions(
    home: &Path,
    entry: &Entry,
    resolved: Option<&Path>,
) -> bool {
    let cmd = resolved.unwrap_or_else(|| Path::new(&entry.command));
    if !applies(home, entry, cmd) {
        return false;
    }
    !matches!(runtime::layout(cmd), Some(Layout::Legacy { .. }))
}

/// Filters `extra` startup permission args so `--dangerously-skip-permissions` only passes to Antigravity 1.5+.
pub(super) fn filter_permission_args(
    home: &Path,
    entry: &Entry,
    resolved: Option<&Path>,
    extra: &[String],
) -> Vec<String> {
    if supports_skip_permissions(home, entry, resolved) {
        return extra.to_vec();
    }
    extra
        .iter()
        .filter(|a| a.as_str() != crate::agent_permission::START_IN_SKIP)
        .cloned()
        .collect()
}

/// Safe shell variables for a live managed Antigravity session, skipping any name already passed via `entry.env`.
pub(super) fn session_env(home: &Path, entry: &Entry, command: &Path) -> Vec<(String, String)> {
    if !applies(home, entry, command) || !is_runtime(command) {
        return vec![];
    }
    SESSION_ENV
        .iter()
        .filter(|name| !entry.env.iter().any(|existing| existing == **name))
        .filter_map(|name| std::env::var(name).ok().map(|val| ((*name).into(), val)))
        .collect()
}

/// Exact base environment for a live ACP worker before per-seat additions (`push_block_env`).
pub(crate) fn worker_env(
    home: &Path,
    entry: &Entry,
    resolved: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    let mut vars = super::client::allowed_env(&entry.env);
    if let Some(path) = resolved {
        vars.extend(session_env(home, entry, path));
        vars.extend(env(home, entry, path, None)?);
    }
    Ok(vars)
}

/// The closed list of fixed variables an Antigravity run gets beside the entry's allowed names; none for any other
/// entry (except a renamed entry pointing at a managed Antigravity runtime). `helper` is the sign-in run's helper
/// (`BROWSER` and the only `open` on its `PATH`). The CLI's other runs get nothing new. Confined install/sign-in runs
/// omit HOME and TMPDIR, and PATH outside a sign-in; live sessions get them via `session_env`.
pub(super) fn env(
    home: &Path,
    entry: &Entry,
    command: &Path,
    helper: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    if !applies(home, entry, command) {
        return Ok(vec![]);
    }
    if let Some(layout) = runtime::layout(command) {
        return runtime_env(&layout, &profile(home)?, helper);
    }
    if entry.name != NAME {
        return Ok(vec![]);
    }
    match helper {
        Some(h) => Ok(vec![
            ("BROWSER".into(), browser(h)?),
            ("PATH".into(), sign_in_path(h)?),
        ]),
        None => Ok(vec![]),
    }
}

/// Before a sign-in run of the runtime: its settings file names the method, since the runtime reads it from there.
/// An `Err` leaves at most this file behind; the next sign-in writes the same bytes again.
pub(super) fn choose_oauth(home: &Path, command: &Path) -> Result<(), String> {
    if !is_runtime(command) {
        return Ok(());
    }
    let folder = profile(home)?.join("antigravity-acp");
    store::private_dir(&folder)?;
    store::atomic_write(
        &folder.join("settings.json"),
        br#"{"auth":{"type":"oauth-personal"}}"#,
    )
}

/// The methods this card offers: a key method is never one, and a managed runtime drops `terminal-login`
/// (its visible shell tab lacks the runtime's fixed isolation env, and the `open` helper plus pasted redirect
/// already covers another device).
pub(super) fn offered(methods: &mut Vec<AuthMethod>, command: &Path) {
    let allow_terminal = !is_runtime(command);
    methods.retain(|m| m.id == OAUTH || (allow_terminal && m.id == "terminal-login"));
}

const SEED_FILE_MAX: u64 = 1024 * 1024;
const SEED_FILES_MAX: usize = 64;
const SEED_ENTRIES_MAX: usize = 128;

static LIVE_SEAT_PROFILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Per-seat Antigravity profile directory removed on drop (after the child exits) without following symlinks.
pub(super) struct SeatProfile(PathBuf);
impl SeatProfile {
    fn track(path: PathBuf) -> Self {
        if let Ok(mut live) = LIVE_SEAT_PROFILES.lock() {
            live.push(path.clone());
        }
        Self(path)
    }
}
/// Opens the folder `name` in `at`, never through a link, and gives its owner the write right back.
fn own_folder(
    at: &impl std::os::fd::AsRawFd,
    name: &std::ffi::CStr,
) -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    unsafe {
        let fd = libc::openat(at.as_raw_fd(), name.as_ptr(), flags);
        (fd >= 0).then(|| {
            libc::fchmod(fd, 0o700);
            std::os::fd::OwnedFd::from_raw_fd(fd)
        })
    }
}
/// Removes an ended seat's folder, its sign-in copy first, so nothing else in the folder can keep that copy. The copy
/// is removed inside the opened folders: a link put in their place never leads to the managed profile's own sign-in.
fn remove_seat_dir(dir: &Path) {
    use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
    restore_own_dirs(dir);
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok();
    let seat = path.and_then(|p| own_folder(&libc::AT_FDCWD, &p));
    if let Some(acp) = seat.and_then(|seat| own_folder(&seat, SIGN_IN_DIR)) {
        for (sub, file) in SIGN_IN_FILES {
            if let Some(folder) = own_folder(&acp, sub) {
                unsafe { libc::unlinkat(folder.as_raw_fd(), file.as_ptr(), 0) };
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}
/// Restores owner write/exec bits only on the seat folder and `antigravity-cli` folder that Nunchiro locked,
/// never on files and never following symlinks, so cleanup leaves any hard-linked file inodes untouched.
fn restore_own_dirs(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for path in [dir.to_path_buf(), dir.join("antigravity-cli")] {
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir()) {
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
        }
    }
}

impl Drop for SeatProfile {
    fn drop(&mut self) {
        if std::fs::symlink_metadata(&self.0).is_ok_and(|m| m.file_type().is_dir()) {
            remove_seat_dir(&self.0);
        } else {
            let _ = std::fs::remove_file(&self.0);
        }
        if let Ok(mut live) = LIVE_SEAT_PROFILES.lock()
            && let Some(i) = live.iter().position(|p| p == &self.0)
        {
            live.swap_remove(i);
        }
    }
}

/// Removes leftover `profile-*` folders under `<home>/antigravity-seats/` at core start, skipping live seats and
/// never following symlinks (neither the parent nor any entry).
pub(super) fn sweep_seat_profiles(home: &Path) {
    let seats = crate::sandbox::daily::antigravity_seats_dir(home);
    if reject_symlinks_under(home, &seats).is_err()
        || !std::fs::symlink_metadata(&seats).is_ok_and(|m| m.file_type().is_dir())
    {
        return;
    }
    let Ok(canon) = std::fs::canonicalize(&seats) else {
        return;
    };
    let Ok(live) = LIVE_SEAT_PROFILES.lock() else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(&canon) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_str().is_some_and(|n| n.starts_with("profile-")) {
            continue;
        }
        let path = canon.join(&name);
        if live.iter().any(|p| p == &path) {
            continue;
        }
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir()) {
            remove_seat_dir(&path);
        }
    }
}

/// Adjusted Seatbelt specs and per-seat profile guard for a confined managed Antigravity session.
#[derive(Default)]
pub(super) struct ConfinedSeat {
    pub(super) skills_mounted: bool,
    pub(super) own_auto_prepared: bool,
    pub(super) daily: Option<crate::sandbox::DailyLock>,
    pub(super) readonly: Option<crate::sandbox::ReadOnlyCheckout>,
    pub(super) guard: Option<SeatProfile>,
}

/// Creates a fresh `profile-<seat_id>` directory under core-owned `<home>/antigravity-seats/` (`0o700`), canonicalizing
/// the core-owned parent ONCE (never `seat_dir`) and verifying the created directory with `O_DIRECTORY | O_NOFOLLOW`.
fn create_seat_dir(home: &Path, seat_id: &str) -> Result<(PathBuf, SeatProfile), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    if !store::valid_id(seat_id) {
        return Err(format!("invalid Antigravity seat id {seat_id:?}"));
    }
    if std::fs::symlink_metadata(home).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{} must not be a symlink", home.display()));
    }
    let seats_parent = crate::sandbox::daily::antigravity_seats_dir(home);
    reject_symlinks_under(home, &seats_parent)?;
    store::private_dir(&seats_parent)?;
    if !std::fs::symlink_metadata(&seats_parent).is_ok_and(|m| m.file_type().is_dir()) {
        return Err("Antigravity seats dir must be a real directory".into());
    }
    let canon_parent =
        std::fs::canonicalize(&seats_parent).map_err(|e| format!("Antigravity seats dir: {e}"))?;
    let seat_dir = canon_parent.join(format!("profile-{seat_id}"));
    if std::fs::symlink_metadata(&seat_dir).is_ok() {
        return Err(format!(
            "Antigravity seat profile {} already exists",
            seat_dir.display()
        ));
    }
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&seat_dir)
        .map_err(|e| format!("could not create Antigravity seat profile: {e}"))?;
    let fd = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(&seat_dir)
        .map_err(|e| format!("Antigravity seat profile is not a real directory: {e}"))?;
    let fd_meta = fd.metadata().map_err(|e| e.to_string())?;
    let link_meta = std::fs::symlink_metadata(&seat_dir).map_err(|e| e.to_string())?;
    let uid = unsafe { libc::geteuid() };
    if !link_meta.file_type().is_dir()
        || fd_meta.dev() != link_meta.dev()
        || fd_meta.ino() != link_meta.ino()
        || fd_meta.uid() != uid
    {
        return Err("Antigravity seat profile failed directory ownership verification".into());
    }
    let guard = SeatProfile::track(seat_dir.clone());
    Ok((seat_dir, guard))
}

/// Builds the worker environment and, when `resolved` is present, prepares any confined or own-Auto Antigravity seat.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_seat(
    home: &Path,
    entry: &Entry,
    resolved: Option<&Path>,
    args: &mut Vec<String>,
    readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>,
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
    seat_opts: (Option<&crate::library::ProjectionPlan>, &Path, bool),
) -> Result<(Vec<(String, String)>, ConfinedSeat), String> {
    let mut env = worker_env(home, entry, resolved)?;
    let confined = match resolved {
        Some(path) => prepare_confined_seat(
            home,
            entry,
            path,
            args,
            &mut env,
            readonly_sandbox,
            daily_sandbox,
            seat_opts,
        )?,
        None => ConfinedSeat::default(),
    };
    Ok((env, confined))
}

/// For a managed Antigravity runtime running under `DailyLock` or `ReadOnlyCheckout`, redirects `--gemini-dir` and
/// `GEMINI_HOME` to a fresh per-seat folder under core-owned `<home>/antigravity-seats/` seeded with auth/config files
/// from `<home>/providers/antigravity/profile` (refusing symlinks), keeping `<home>/providers` strictly non-writable.
#[allow(clippy::too_many_arguments)]
fn prepare_confined_seat(
    home: &Path,
    entry: &Entry,
    command: &Path,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
    readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>,
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
    (plan, root, own_auto): (Option<&crate::library::ProjectionPlan>, &Path, bool),
) -> Result<ConfinedSeat, String> {
    let native = plan.filter(|_| native_skills(home, entry, command));
    if !applies(home, entry, command) || !is_runtime(command) {
        return Ok(ConfinedSeat::default());
    }
    let own_auto = own_auto && plan.is_none_or(|p| p.mounts.is_empty());
    if daily_sandbox.is_none() && readonly_sandbox.is_none() && (own_auto || native.is_none()) {
        return if own_auto {
            prepare_own_auto_seat(home, root, args, env, plan.is_some())
        } else {
            Ok(ConfinedSeat::default())
        };
    }
    let seat_id = store::new_id()?;
    let mut seat = prepare_confined_seat_with_id(
        home,
        command,
        &seat_id,
        args,
        env,
        readonly_sandbox,
        daily_sandbox,
    )?;
    if let (Some(plan), Some(guard)) = (native, &seat.guard) {
        crate::library::project::mount(&guard.0.join("config/skills"), plan)?;
        seat.skills_mounted = true;
    }
    Ok(seat)
}

/// Reads `<profile>/antigravity-acp/settings.json` (written by `choose_oauth`) without following symlinks.
fn read_profile_settings(home: &Path) -> Result<Option<Vec<u8>>, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = home
        .join("providers")
        .join(NAME)
        .join("profile")
        .join("antigravity-acp")
        .join("settings.json");
    reject_symlinks_under(home, &path)?;
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("own-auto profile settings: {e}")),
    };
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > SEED_FILE_MAX {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(SEED_FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok((bytes.len() as u64 <= SEED_FILE_MAX).then_some(bytes))
}

const SIGN_IN_DIR: &std::ffi::CStr = c"antigravity-acp";
/// The two files of the current runtime's sign-in, by their folder inside `SIGN_IN_DIR`.
const SIGN_IN_FILES: [(&std::ffi::CStr, &std::ffi::CStr); 2] = [
    (c".", c"antigravity-oauth-token"),
    (c"cache", c"acp-auth-state.json"),
];

/// Copies the managed profile's own sign-in into `seat` (never `~/.gemini`, never through a link). It goes with the
/// seat folder: when the worker ends, or at the next core start after a crash. None there: the run says "not signed in".
pub(super) fn copy_sign_in(home: &Path, seat: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let profile = home.join("providers").join(NAME).join("profile");
    for (sub, file) in SIGN_IN_FILES {
        let text = |name: &'static std::ffi::CStr| name.to_str().map_err(|e| e.to_string());
        let (folder, file) = (Path::new(text(SIGN_IN_DIR)?).join(text(sub)?), text(file)?);
        let source = profile.join(&folder).join(file);
        reject_symlinks_under(home, &source)?;
        match std::fs::symlink_metadata(&source) {
            // A second name of the same file could be a sign-in from another place.
            Ok(m) if m.nlink() != 1 => {
                return Err("Antigravity sign-in must not be a hard link".into());
            }
            Ok(_) => copy_seed_file(&source, &seat.join(&folder), file)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Antigravity profile: {e}")),
        }
    }
    Ok(())
}

/// Fresh `profile-*` rules folder for an eligible own-Auto worker: requires a rewritten `--gemini-dir`; holds its rules and a copy of the managed sign-in; adds `--sandbox` and the push block env.
fn prepare_own_auto_seat(
    home: &Path,
    root: &Path,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
    scoped: bool,
) -> Result<ConfinedSeat, String> {
    use std::os::unix::fs::PermissionsExt;
    let has_gemini_dir = args.iter().enumerate().any(|(i, a)| {
        (a == "--gemini-dir" && i + 1 < args.len()) || a.starts_with("--gemini-dir=")
    });
    if !has_gemini_dir {
        return Ok(ConfinedSeat::default());
    }
    let (seat_dir, guard) = create_seat_dir(home, &store::new_id()?)?;
    let user = std::env::var_os("HOME").map(PathBuf::from);
    let existing = read_profile_settings(home)?;
    let bytes = super::own_auto::rules_json(home, root, user.as_deref(), existing.as_deref())?;
    for (sub, lock_dir) in [("antigravity-cli", true), ("antigravity-acp", false)] {
        let dir = seat_dir.join(sub);
        store::private_dir(&dir)?;
        let rule = dir.join("settings.json");
        store::atomic_write(&rule, &bytes)?;
        std::fs::set_permissions(&rule, std::fs::Permissions::from_mode(0o444))
            .map_err(|e| format!("own-auto settings permissions: {e}"))?;
        if lock_dir {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555))
                .map_err(|e| format!("own-auto settings dir permissions: {e}"))?;
        }
    }
    copy_sign_in(home, &seat_dir)?;
    if !rewrite_gemini_dir(args, &seat_dir) {
        return Ok(ConfinedSeat::default());
    }
    // An empty inherited scope still needs both profile paths isolated.
    if scoped {
        env.retain(|(k, _)| k != "GEMINI_HOME");
        env.push(("GEMINI_HOME".into(), seat_dir.display().to_string()));
    }
    if !args
        .iter()
        .any(|a| a == "--sandbox" || a.starts_with("--sandbox="))
    {
        args.push("--sandbox".into());
    }
    env.extend(super::own_auto::push_block_env());
    Ok(ConfinedSeat {
        own_auto_prepared: true,
        guard: Some(guard),
        ..Default::default()
    })
}

fn native_skills(home: &Path, entry: &Entry, command: &Path) -> bool {
    applies(home, entry, command)
        && matches!(runtime::layout(command), Some(Layout::Current))
        && !file_token_profile(home)
}

pub(crate) fn file_token_profile(home: &Path) -> bool {
    let profile = home.join("providers").join(NAME).join("profile");
    ["acp_token.json", "antigravity-acp/acp_token.json"]
        .iter()
        .any(|p| profile.join(p).exists())
}

fn prepare_confined_seat_with_id(
    home: &Path,
    command: &Path,
    seat_id: &str,
    args: &mut [String],
    env: &mut Vec<(String, String)>,
    readonly_sandbox: Option<&crate::sandbox::ReadOnlyCheckout>,
    daily_sandbox: Option<&crate::sandbox::DailyLock>,
) -> Result<ConfinedSeat, String> {
    if let Some(spec) = daily_sandbox {
        spec.ensure_workspace()?;
    }
    let (seat_dir, guard) = create_seat_dir(home, seat_id)?;

    let source = home.join("providers").join(NAME).join("profile");
    reject_symlinks_under(home, &source)?;
    seed_profile(&source, &seat_dir)?;

    rewrite_gemini_dir(args, &seat_dir);
    env.retain(|(k, _)| k != "GEMINI_HOME");
    env.push(("GEMINI_HOME".into(), seat_dir.display().to_string()));

    let daily = daily_sandbox.map(|spec| {
        let mut cloned = spec.clone();
        cloned.antigravity_seat_dir = Some(seat_dir.clone());
        if cloned.account_dir.is_none()
            && let Ok(real_cmd) = std::fs::canonicalize(command)
            && let Some(rt_dir) = real_cmd.parent()
            && let Ok(canon_home) = std::fs::canonicalize(home)
        {
            let prov = canon_home.join("providers");
            if rt_dir != prov && rt_dir.starts_with(&prov) {
                cloned.account_dir = Some(rt_dir.to_path_buf());
            }
        }
        cloned
    });
    let readonly = if daily.is_none() {
        readonly_sandbox.map(|spec| {
            let mut cloned = spec.clone();
            cloned.home_writable.push(seat_dir);
            cloned
        })
    } else {
        None
    };
    Ok(ConfinedSeat {
        skills_mounted: false,
        own_auto_prepared: false,
        daily,
        readonly,
        guard: Some(guard),
    })
}

fn rewrite_gemini_dir(args: &mut [String], seat_dir: &Path) -> bool {
    let dir = seat_dir.display().to_string();
    let mut rewrote = false;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--gemini-dir" && i + 1 < args.len() {
            args[i + 1] = dir.clone();
            rewrote = true;
            i += 2;
        } else {
            if args[i].starts_with("--gemini-dir=") {
                args[i] = format!("--gemini-dir={dir}");
                rewrote = true;
            }
            i += 1;
        }
    }
    rewrote
}

fn reject_symlinks_under(home: &Path, target: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{} must not be a symlink", target.display()));
    }
    if let Ok(rel) = target.strip_prefix(home) {
        let mut cur = home.to_path_buf();
        for comp in rel.components() {
            cur.push(comp);
            if std::fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(format!("{} must not be a symlink", cur.display()));
            }
        }
    }
    Ok(())
}

fn is_seed_file(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('.')
        || matches!(name, "argv" | "hold-auth" | "hooks.json")
        || [".log", ".lock", ".tmp", ".pid", ".sock"]
            .iter()
            .any(|ext| name.ends_with(ext))
    {
        return false;
    }
    name == "signed-in"
        || name.ends_with(".json")
        || name.ends_with(".toml")
        || ["token", "auth", "cred", "keyring"]
            .iter()
            .any(|k| name.to_ascii_lowercase().contains(k))
}

fn seed_profile(src_root: &Path, dst_root: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(src_root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Antigravity profile: {e}")),
        Ok(m) if m.file_type().is_symlink() => {
            return Err("Antigravity profile must not be a symlink".into());
        }
        Ok(m) if !m.file_type().is_dir() => {
            return Err("Antigravity profile is not a directory".into());
        }
        Ok(_) => {}
    }
    let mut copied = 0usize;
    for rel in ["", "antigravity-acp", "config"] {
        let src_dir = if rel.is_empty() {
            src_root.to_path_buf()
        } else {
            src_root.join(rel)
        };
        let dst_dir = if rel.is_empty() {
            dst_root.to_path_buf()
        } else {
            dst_root.join(rel)
        };
        seed_profile_dir(&src_dir, &dst_dir, &mut copied)?;
    }
    Ok(())
}

fn seed_profile_dir(src_dir: &Path, dst_dir: &Path, copied: &mut usize) -> Result<(), String> {
    match std::fs::symlink_metadata(src_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("Antigravity profile {}: {e}", src_dir.display())),
        Ok(m) if m.file_type().is_symlink() => {
            return Err(format!(
                "Antigravity profile {} must not be a symlink",
                src_dir.display()
            ));
        }
        Ok(m) if !m.file_type().is_dir() => return Ok(()),
        Ok(_) => {}
    }
    let entries: Vec<_> = std::fs::read_dir(src_dir)
        .map_err(|e| format!("Antigravity profile {}: {e}", src_dir.display()))?
        .take(SEED_ENTRIES_MAX + 1)
        .collect();
    if entries.len() > SEED_ENTRIES_MAX {
        return Err("too many entries in Antigravity profile".into());
    }
    for entry in entries {
        let entry = entry.map_err(|e| format!("Antigravity profile: {e}"))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("Antigravity profile {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Antigravity profile {} must not be a symlink",
                path.display()
            ));
        }
        if !meta.file_type().is_file() || meta.len() > SEED_FILE_MAX {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if !is_seed_file(&name) {
            continue;
        }
        *copied += 1;
        if *copied > SEED_FILES_MAX {
            return Err("too many files in Antigravity profile".into());
        }
        copy_seed_file(&path, dst_dir, &name)?;
    }
    Ok(())
}

fn copy_seed_file(src: &Path, dst_dir: &Path, name: &str) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(src)
        .map_err(|e| format!("cannot seed {}: {e}", src.display()))?;
    let Ok(meta) = file.metadata() else {
        return Ok(());
    };
    if !meta.is_file() || meta.len() > SEED_FILE_MAX {
        return Ok(());
    }
    let mut bytes = Vec::new();
    file.take(SEED_FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > SEED_FILE_MAX {
        return Ok(());
    }
    store::private_dir(dst_dir)?;
    store::atomic_write(&dst_dir.join(name), &bytes)
}

#[cfg(test)]
#[path = "antigravity_tests.rs"]
mod tests;
