//! Ticket 262 (needs 197 G19 part a): the About page's app commands. `about_info` reports the app, core and macOS
//! versions; `cli_status` and `cli_install` manage one symlink, `~/.local/bin/nunchiro` -> the `nunchiro` inside
//! `Nunchiro.app/Contents/MacOS/` (the binary docs/first-run.md copies there). Install writes that link (and
//! `~/.local/bin` when missing) and nothing else: no skill, no agent config, no shell rc file (widget check G19 fix;
//! acceptance card: nothing under the agents' own config folders). It replaces only a link into a Nunchiro.app; a
//! file, a folder or a link elsewhere stays as it is. Only an app named exactly `Nunchiro.app` installs: the RC
//! ("Nunchiro RC.app") keeps its own home (V2.5-34), and its CLI on PATH would reach the owner's `~/.nunchiro`.
//! A linked `~/.local` or `~/.local/bin` is refused (it could lead into `~/.codex` or `~/.claude`), and only the main
//! window may call `cli_status` and `cli_install` (round 2 of the lane's reviews).
//!
//! The installed / stale / conflict states and the path hint are adapted from Orca
//! `src/main/cli/cli-command-inspection.ts` (`inspectSymlink`) and `src/shared/cli-install-types.ts`
//! (`CliInstallStatus`), reduced to one macOS symlink; Orca's wrapper scripts, privileged repair, WSL and Windows
//! paths are not lifted.
//!
//! Orca licence (applies to the adapted states):
//!
//! MIT License. Copyright (c) 2026 Lovecast Inc. Permission is hereby granted, free of charge, to any person
//! obtaining a copy of this software and associated documentation files (the "Software"), to deal in the
//! Software without restriction, including without limitation the rights to use, copy, modify, merge,
//! publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
//! Software is furnished to do so, subject to the following conditions: The above copyright notice and
//! this permission notice shall be included in all copies or substantial portions of the Software.
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT
//! LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
//! NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
//! WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
//! SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
use crate::update_claims::{
    CliBinCheck, CliBinState, inspect_cli_bin, install_cli_bin, sync_cli_bin,
};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The line the page shows when `~/.local/bin` is not on the login PATH.
const PATH_LINE: &str = r#"export PATH="$HOME/.local/bin:$PATH""#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    NotInstalled,
    /// The link points at this app's binary.
    Installed,
    /// A link into some other (or a removed) Nunchiro.app: Install moves it here.
    Stale,
    /// A regular file that is a Nunchiro binary (an old copy): Install moves it to `nunchiro.old`, then links.
    OldCopy,
    /// Anything else at the link's place: Install refuses and writes nothing.
    Conflict,
}

impl From<CliBinState> for State {
    fn from(s: CliBinState) -> Self {
        match s {
            CliBinState::NotInstalled => Self::NotInstalled,
            CliBinState::Installed => Self::Installed,
            CliBinState::Stale => Self::Stale,
            CliBinState::OldCopy => Self::OldCopy,
            CliBinState::Conflict => Self::Conflict,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub state: State,
    pub link: PathBuf,
    /// This app's binary, or `None` when this app is not a Nunchiro.app (nothing to install from).
    pub target: Option<PathBuf>,
    /// Where the link points now (resolved against its folder), when it is a link.
    pub current: Option<PathBuf>,
    pub path_hint: Option<String>,
    /// The (device, inode) of the old copy `status` classified; `put` moves only that file.
    #[serde(skip)]
    #[cfg_attr(not(test), allow(dead_code))]
    old: Option<(u64, u64)>,
}

fn on_path(login_path: &str, dir: &Path) -> bool {
    login_path
        .split(':')
        .any(|e| !e.is_empty() && Path::new(e.trim_end_matches('/')) == dir)
}

fn status_from_check(home: &Path, check: CliBinCheck, login_path: Option<&str>) -> Status {
    let bin = home.join(".local/bin");
    Status {
        state: check.state.into(),
        link: check.link,
        target: check.target,
        current: check.current,
        old: check.old,
        path_hint: (!login_path.is_some_and(|p| on_path(p, &bin))).then(|| PATH_LINE.into()),
    }
}

/// What sits at `~/.local/bin/nunchiro` against `target` (this app's binary, `None` outside a bundle).
pub fn status(home: &Path, target: Option<&Path>, login_path: Option<&str>) -> Status {
    status_from_check(home, inspect_cli_bin(home, target), login_path)
}

/// Links `~/.local/bin/nunchiro` to `target` unless something not ours is there; returns the status after.
pub fn install(
    home: &Path,
    target: Option<&Path>,
    login_path: Option<&str>,
) -> Result<Status, String> {
    let after = install_cli_bin(home, target)?;
    Ok(status_from_check(home, after, login_path))
}

/// Refreshes `~/.local/bin/nunchiro` when an existing stale Nunchiro symlink or old copied Nunchiro
/// binary is present. Leaves `NotInstalled`, `Installed`, and `Conflict` untouched.
pub fn sync_existing(home: &Path, target: Option<&Path>) -> Result<Status, String> {
    let after = sync_cli_bin(home, target)?;
    Ok(status_from_check(home, after, None))
}

/// Best-effort launch sync for an installed owner `Nunchiro.app`: keeps an already-installed
/// `~/.local/bin/nunchiro` pointed at this bundle without touching fresh homes or foreign files.
#[cfg(not(test))]
pub fn sync_on_launch(target: Option<&Path>) {
    let Ok(home) = user_home() else {
        return;
    };
    if let Err(e) = sync_existing(&home, target) {
        crate::rc_update::log_line(&format!("cli-sync: {e}"));
    }
}

/// This app's own `Contents/MacOS/nunchiro` (the binary next to the app's executable).
pub(crate) fn bundle_binary() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("nunchiro"))
}

fn user_home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or_else(crate::passwd::passwd_home)
        .ok_or_else(|| "no home folder".into())
}

/// The login shell's PATH (interactive, so `~/.zshrc` counts, as VS Code's shell-environment read does with `-ilc`),
/// or `None` when it does not answer within 3 s or 64 KiB. The output is only matched, never run.
// shortcut: one shell start per About open and per Install; cache it if that ever shows.
fn login_path() -> Option<String> {
    const MARK: &str = "__NUNCHIRO_PATH__";
    let shell = std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/zsh".into());
    let mut cmd = Command::new(shell);
    cmd.args(["-ilc", &format!(r#"printf '\n{MARK}%s\n' "$PATH""#)]);
    marked_line(cmd, MARK, Duration::from_secs(3), 64 << 10)
}

/// Runs `cmd` and returns the rest of the first line that holds `mark`, or `None` after `limit` or `cap` bytes; the child
/// is killed either way. A reader thread does the reading, since an rc background job can hold the pipe open after the
/// shell exits; that thread ends when the pipe closes (known limit: it outlives the call while such a job runs).
fn marked_line(mut cmd: Command, mark: &str, limit: Duration, cap: usize) -> Option<String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take();
    let mark = mark.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        let line = loop {
            match out.as_mut().map(|o| o.read(&mut chunk)) {
                Some(Ok(n)) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                _ => break None,
            }
            let text = String::from_utf8_lossy(&buf);
            if let Some((line, _)) = text
                .split_once(&mark)
                .and_then(|(_, rest)| rest.split_once('\n'))
            {
                break Some(line.to_string());
            }
            if buf.len() >= cap {
                break None;
            }
        };
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(limit).ok().flatten();
    let _ = child.kill();
    let _ = child.wait();
    line
}

/// The `ProductVersion` of /System/Library/CoreServices/SystemVersion.plist (an XML plist).
fn macos_version() -> Option<String> {
    let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    let rest = plist.split_once("<key>ProductVersion</key>")?.1;
    let v = rest
        .split_once("<string>")?
        .1
        .split_once("</string>")?
        .0
        .trim();
    (!v.is_empty() && v.len() < 32).then(|| v.to_string())
}

#[derive(Serialize)]
pub struct Info {
    app: String,
    core: Option<String>,
    macos: Option<String>,
    /// The bundle's Resources folder, which holds THIRD_PARTY_NOTICES.md and the two package licence lists.
    resources: Option<PathBuf>,
}

/// The app's version, the core's (`nunchiro --version` of the CLI this app starts the core with) and macOS's.
#[tauri::command(async)]
pub fn about_info<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    webview: tauri::Webview<R>,
) -> Result<Info, String> {
    use tauri::Manager as _;
    main_only(&webview)?;
    let core = Command::new(crate::cli())
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.trim().strip_prefix("nunchiro ").map(str::to_string));
    Ok(Info {
        app: app.package_info().version.to_string(),
        core,
        macos: macos_version(),
        resources: app.path().resource_dir().ok(),
    })
}

/// Only the owner's main window may read or install (house pattern, save.rs `save_text`).
pub(crate) fn main_only<R: tauri::Runtime>(webview: &tauri::Webview<R>) -> Result<(), String> {
    (webview.label() == "main")
        .then_some(())
        .ok_or_else(|| "not allowed".into())
}

#[tauri::command(async)]
pub fn cli_status<R: tauri::Runtime>(webview: tauri::Webview<R>) -> Result<Status, String> {
    main_only(&webview)?;
    Ok(status(
        &user_home()?,
        bundle_binary().as_deref(),
        login_path().as_deref(),
    ))
}

#[tauri::command(async)]
pub fn cli_install<R: tauri::Runtime>(webview: tauri::Webview<R>) -> Result<Status, String> {
    main_only(&webview)?;
    install(
        &user_home()?,
        bundle_binary().as_deref(),
        login_path().as_deref(),
    )
}

const DIAG_SUMMARY_TIMEOUT: Duration = Duration::from_secs(5);
const DIAG_BUNDLE_TIMEOUT: Duration = Duration::from_secs(10);
const DIAG_STDOUT_CAP: usize = 64 * 1024;

/// Resolves the `PATH` for `nunchiro diagnose`: prefers the user's login shell PATH so
/// Finder/LaunchServices-launched apps find Homebrew and user-local CLIs (`claude`, `codex`),
/// falling back to the inherited `PATH` and then `/usr/bin:/bin`.
pub(crate) fn diagnose_path(
    login: Option<&str>,
    env_path: Option<std::ffi::OsString>,
) -> std::ffi::OsString {
    login
        .filter(|p| !p.is_empty())
        .map(std::ffi::OsString::from)
        .or_else(|| env_path.filter(|p| !p.is_empty()))
        .unwrap_or_else(|| "/usr/bin:/bin".into())
}

/// Builds a minimally-privileged `nunchiro` CLI invocation with a cleared environment carrying
/// only `PATH` (from `login_path()` when available), `HOME` (when set), and `NUNCHIRO_HOME` (when provided).
fn diagnose_cli_cmd(data_home: Option<&Path>) -> Command {
    let path = diagnose_path(login_path().as_deref(), std::env::var_os("PATH"));
    let mut cmd = Command::new(crate::cli());
    cmd.env_clear().env("PATH", path);
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        cmd.env("HOME", home);
    }
    if let Some(home) = data_home {
        cmd.env("NUNCHIRO_HOME", home);
    }
    cmd
}

fn set_nonblocking(fd: libc::c_int) -> Result<(), String> {
    // SAFETY: `fd` is an open stdout pipe owned by this function.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        return Err(format!(
            "cannot inspect CLI stdout flags: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `fd` is valid; setting O_NONBLOCK has no memory safety hazards.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(format!(
            "cannot set CLI stdout non-blocking: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

pub(crate) fn drain_nonblocking<R: Read>(
    stdout: &mut R,
    kept: &mut Vec<u8>,
    cap: usize,
    deadline: std::time::Instant,
) -> Result<bool, String> {
    let mut chunk = [0u8; 4096];
    loop {
        if std::time::Instant::now() >= deadline {
            return Ok(false);
        }
        match stdout.read(&mut chunk) {
            Ok(0) => return Ok(true),
            Ok(n) => {
                let space = cap.saturating_sub(kept.len());
                if space > 0 {
                    kept.extend_from_slice(&chunk[..n.min(space)]);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("reading nunchiro diagnose stdout failed: {e}")),
        }
    }
}

fn kill_process_group(child: &mut std::process::Child, pid: u32, reaped: bool) {
    if let Ok(pgid) = libc::pid_t::try_from(pid)
        && pgid > 0
    {
        // SAFETY: `child` was placed in process group `pid` via `process_group(0)`.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
    if !reaped {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Runs `cmd` in its own process group with null stdin/stderr, bounded stdout (`cap` bytes), and
/// bounded wall-clock timeout using non-blocking `libc::poll` (no background reader thread, so
/// even a `setsid()` grandchild holding stdout open cannot defeat the timeout deadline).
pub(crate) fn run_bounded(
    mut cmd: Command,
    timeout: Duration,
    cap: usize,
) -> Result<String, String> {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    cmd.process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot run nunchiro CLI: {e}"))?;
    let pid = child.id();
    let Some(mut stdout) = child.stdout.take() else {
        kill_process_group(&mut child, pid, false);
        return Err("nunchiro CLI stdout unavailable".into());
    };
    if let Err(e) = set_nonblocking(stdout.as_raw_fd()) {
        kill_process_group(&mut child, pid, false);
        return Err(e);
    }

    let deadline = std::time::Instant::now() + timeout;
    let mut kept = Vec::new();
    let mut eof = false;
    let mut exit_status: Option<std::process::ExitStatus> = None;

    loop {
        if exit_status.is_none() {
            match child.try_wait() {
                Ok(Some(st)) => {
                    if !st.success() {
                        kill_process_group(&mut child, pid, true);
                        return Err(format!("nunchiro diagnose exited with {st}"));
                    }
                    exit_status = Some(st);
                }
                Ok(None) => {}
                Err(e) => {
                    kill_process_group(&mut child, pid, false);
                    return Err(format!("waiting for nunchiro diagnose failed: {e}"));
                }
            }
        }
        if eof && exit_status.is_some() {
            return Ok(String::from_utf8_lossy(&kept).into_owned());
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            kill_process_group(&mut child, pid, exit_status.is_some());
            return Err("nunchiro diagnose timed out".into());
        }
        if !eof {
            let slice_ms = remaining
                .min(Duration::from_millis(20))
                .as_millis()
                .clamp(1, i32::MAX as u128) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd: stdout.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` points to one valid `pollfd` struct with an open descriptor.
            let rc = unsafe { libc::poll(&mut pfd, 1, slice_ms) };
            if rc > 0 {
                match drain_nonblocking(&mut stdout, &mut kept, cap, deadline) {
                    Ok(done) => eof = done,
                    Err(e) => {
                        kill_process_group(&mut child, pid, exit_status.is_some());
                        return Err(e);
                    }
                }
            } else if rc < 0
                && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
            {
                kill_process_group(&mut child, pid, exit_status.is_some());
                return Err(format!(
                    "polling nunchiro diagnose stdout failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
        } else {
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }
}

fn is_path_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '/' | '"' | '\'' | ':' | ',' | ';' | ')' | ']' | '}' | '>' | '\\'
        )
}

fn replace_path_prefix(text: &str, prefix: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + prefix.len()..];
        let at_boundary = after.chars().next().is_none_or(is_path_delimiter);
        if at_boundary {
            out.push_str(replacement);
        } else {
            out.push_str(prefix);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Case-insensitive scrubber for `/users/<seg>`, `/home/<seg>`, `\/users\/<seg>`, and `\/home\/<seg>`.
fn scrub_home_segment_ci(text: &str, marker_lower: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.to_ascii_lowercase().find(marker_lower) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + marker_lower.len()..];
        if let Some(tail) = after.strip_prefix("<redacted>") {
            out.push_str(replacement);
            rest = tail;
            continue;
        }
        let seg_len = after.find(is_path_delimiter).unwrap_or(after.len());
        if seg_len > 0 {
            out.push_str(replacement);
            rest = &after[seg_len..];
        } else {
            out.push_str(&rest[idx..idx + marker_lower.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Replaces `$NUNCHIRO_HOME`, `$HOME`, and any `/Users/<segment>`, `/home/<segment>` (including
/// case variants and JSON-escaped `\/Users\/` / `\/home\/`) so personal paths never leak.
pub(crate) fn scrub_home_paths(
    text: &str,
    nunchiro_home: Option<&Path>,
    user_home: Option<&Path>,
) -> String {
    let mut out = text.to_string();
    let mut prefixes: Vec<(String, &'static str)> = Vec::new();
    let mut push_path = |p: &Path, replacement: &'static str| {
        for cand in [Some(p.to_path_buf()), p.canonicalize().ok()]
            .into_iter()
            .flatten()
        {
            let s = cand.to_string_lossy();
            let trimmed = s.trim_end_matches('/');
            if trimmed.len() > 1 && !prefixes.iter().any(|(existing, _)| existing == trimmed) {
                prefixes.push((trimmed.to_string(), replacement));
            }
        }
    };
    if let Some(h) = nunchiro_home {
        push_path(h, "$NUNCHIRO_HOME");
    }
    if let Some(h) = user_home {
        push_path(h, "~");
    }
    prefixes.sort_by_key(|b| std::cmp::Reverse(b.0.len()));
    for (prefix, replacement) in prefixes {
        out = replace_path_prefix(&out, &prefix, replacement);
    }
    for (marker_lower, replacement) in [
        ("\\/users\\/", "\\/Users\\/<redacted>"),
        ("\\/home\\/", "\\/home\\/<redacted>"),
        ("/users/", "/Users/<redacted>"),
        ("/home/", "/home/<redacted>"),
    ] {
        out = scrub_home_segment_ci(&out, marker_lower, replacement);
    }
    out
}

fn normalize_system_prefix(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        for (alias, real) in [
            ("/var", "/private/var"),
            ("/tmp", "/private/tmp"),
            ("/etc", "/private/etc"),
        ] {
            if let Ok(rest) = path.strip_prefix(alias) {
                return Path::new(real).join(rest);
            }
        }
    }
    path.to_path_buf()
}

pub(crate) fn check_owned_dir_stat(
    st_mode: libc::mode_t,
    st_uid: libc::uid_t,
    expected_uid: libc::uid_t,
    label: &str,
) -> Result<(), String> {
    if (st_mode & libc::S_IFMT) != libc::S_IFDIR {
        return Err(format!("{label} must be a regular directory"));
    }
    if st_uid != expected_uid {
        return Err(format!("{label} is not owned by the current user"));
    }
    Ok(())
}

fn fstat_owned_dir(fd: &std::os::fd::OwnedFd, label: &str) -> Result<libc::stat, String> {
    use std::os::fd::AsRawFd;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `fd` is a valid open descriptor and `st` is valid writable memory.
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Err(format!(
            "cannot inspect {label}: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `geteuid` has no preconditions.
    check_owned_dir_stat(st.st_mode, st.st_uid, unsafe { libc::geteuid() }, label)?;
    Ok(st)
}

fn open_dir_nofollow_walk(dir: &Path) -> Result<std::os::fd::OwnedFd, String> {
    use std::os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    };
    if !dir.is_absolute()
        || dir
            .to_string_lossy()
            .split('/')
            .any(|s| s == "." || s == "..")
    {
        return Err("diagnostics home must be a normalized absolute path".into());
    }
    let normalized = normalize_system_prefix(dir);
    // SAFETY: static NUL-terminated `"/"`; fd checked >= 0 before wrapping in OwnedFd.
    let root_raw = unsafe {
        libc::open(
            c"/".as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if root_raw < 0 {
        return Err("cannot open root directory".into());
    }
    // SAFETY: `root_raw` is a newly opened valid file descriptor.
    let mut cur = unsafe { OwnedFd::from_raw_fd(root_raw) };
    for comp in normalized.components() {
        let std::path::Component::Normal(part) = comp else {
            continue;
        };
        let c_part = std::ffi::CString::new(part.as_bytes())
            .map_err(|_| "invalid diagnostics home path".to_string())?;
        // SAFETY: `cur` and `c_part` are valid; O_NOFOLLOW rejects every intermediate or leaf symlink.
        let next = unsafe {
            libc::openat(
                cur.as_raw_fd(),
                c_part.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if next < 0 {
            return Err("diagnostics home must be a regular directory with no symlinks".into());
        }
        // SAFETY: `next` is a newly opened valid file descriptor.
        cur = unsafe { OwnedFd::from_raw_fd(next) };
    }
    Ok(cur)
}

fn extract_bundle_child<'a>(home: &Path, raw: &'a str) -> Result<&'a str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\n', '\r', '\0'])
        || trimmed.split('/').any(|s| s == "." || s == "..")
    {
        return Err("invalid diagnostics bundle path".into());
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err("invalid diagnostics bundle path".into());
    }
    let norm_home = normalize_system_prefix(home);
    let rel = path
        .strip_prefix(home.join("diagnose"))
        .or_else(|_| path.strip_prefix(norm_home.join("diagnose")))
        .map_err(|_| "diagnostics bundle path is outside $NUNCHIRO_HOME/diagnose".to_string())?;
    let mut comps = rel.components();
    let Some(std::path::Component::Normal(child)) = comps.next() else {
        return Err("invalid diagnostics bundle path".into());
    };
    if comps.next().is_some() {
        return Err(
            "diagnostics bundle path must be directly under $NUNCHIRO_HOME/diagnose".into(),
        );
    }
    let child = child
        .to_str()
        .filter(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
        .ok_or_else(|| "invalid diagnostics bundle name".to_string())?;
    Ok(child)
}

/// Validates via component-by-component POSIX `O_NOFOLLOW` descriptor walks (`open` → `openat` →
/// `fstat`) that the path printed by `nunchiro diagnose` is an owned non-symlink directory directly
/// inside an owned non-symlink `$NUNCHIRO_HOME/diagnose/` directory.
pub(crate) fn validate_bundle_path(home: &Path, raw: &str) -> Result<PathBuf, String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let child = extract_bundle_child(home, raw)?;
    let home_fd = open_dir_nofollow_walk(home)?;
    let _ = fstat_owned_dir(&home_fd, "diagnostics home")?;

    // SAFETY: `home_fd` is valid; O_NOFOLLOW atomically refuses a symlink at `diagnose`.
    let diag_raw = unsafe {
        libc::openat(
            home_fd.as_raw_fd(),
            c"diagnose".as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if diag_raw < 0 {
        return Err("diagnostics folder must be an existing non-symlink directory".into());
    }
    // SAFETY: `diag_raw` is a newly opened valid file descriptor.
    let diag_fd = unsafe { OwnedFd::from_raw_fd(diag_raw) };
    let diag_st = fstat_owned_dir(&diag_fd, "diagnostics folder")?;

    let child_c = std::ffi::CString::new(child).map_err(|_| "invalid bundle name".to_string())?;
    // SAFETY: `diag_fd` and `child_c` are valid; `child` has no slashes or dot components.
    let child_raw = unsafe {
        libc::openat(
            diag_fd.as_raw_fd(),
            child_c.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if child_raw < 0 {
        return Err("diagnostics bundle must be an existing non-symlink directory".into());
    }
    // SAFETY: `child_raw` is a newly opened valid file descriptor.
    let child_fd = unsafe { OwnedFd::from_raw_fd(child_raw) };
    let child_st = fstat_owned_dir(&child_fd, "diagnostics bundle")?;
    if (child_st.st_dev, child_st.st_ino) == (diag_st.st_dev, diag_st.st_ino) {
        return Err("diagnostics bundle must not be the diagnostics root".into());
    }
    Ok(home.join("diagnose").join(child))
}

fn media_word(m: crate::permissions::Media) -> &'static str {
    use crate::permissions::Media;
    match m {
        Media::Granted => "granted",
        Media::NotGranted => "not_granted",
        Media::NotAsked => "not_asked",
        Media::Unknown => "unknown",
    }
}

pub(crate) fn full_disk_word(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "granted",
        Some(false) => "not_granted",
        None => "unknown",
    }
}

pub(crate) fn passive_permissions_line_with(full_disk: Option<bool>) -> String {
    let notifications = crate::permission();
    let media = crate::permissions::media_snapshot();
    format!(
        "Permissions (passive): full_disk={}, notifications={notifications}, camera={}, microphone={}",
        full_disk_word(full_disk),
        media_word(media.camera),
        media_word(media.microphone),
    )
}

/// Strictly passive macOS permission snapshot: uses only non-prompting authorization queries and
/// the passive `~/Library/Safari` Full Disk Access probe (never probes removable volumes or prompts TCC).
pub(crate) fn passive_permissions_line() -> String {
    passive_permissions_line_with(crate::permissions::full_disk_passive())
}

fn strip_summary_controls(text: &str) -> String {
    text.bytes()
        .filter(|&b| b == b'\n' || (0x20..=0x7e).contains(&b))
        .map(char::from)
        .collect()
}

/// Read-only redacted diagnostics summary for the main window (never starts the core, never prompts TCC).
#[tauri::command(async)]
pub fn diagnose_summary<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    webview: tauri::Webview<R>,
) -> Result<String, String> {
    main_only(&webview)?;
    let data_home = crate::home().ok();
    let mut cmd = diagnose_cli_cmd(data_home.as_deref());
    cmd.args(["diagnose", "--summary"]);
    let cli_out = run_bounded(cmd, DIAG_SUMMARY_TIMEOUT, DIAG_STDOUT_CAP)?;

    let app_ver = app.package_info().version.to_string();
    let macos = macos_version().unwrap_or_else(|| "unknown".into());
    let combined = format!(
        "App: {app_ver} (macOS {macos})\n{}\n{}",
        passive_permissions_line(),
        cli_out.trim_end_matches('\n')
    );
    let env_home = user_home().ok();
    let pw_home = crate::passwd::passwd_home();
    let scrubbed = scrub_home_paths(&combined, data_home.as_deref(), env_home.as_deref());
    let scrubbed = scrub_home_paths(&scrubbed, data_home.as_deref(), pw_home.as_deref());
    Ok(strip_summary_controls(&scrubbed))
}

/// Writes a local redacted diagnostics bundle under `$NUNCHIRO_HOME/diagnose/` and returns its verified path.
#[tauri::command(async)]
pub fn diagnose_bundle<R: tauri::Runtime>(webview: tauri::Webview<R>) -> Result<String, String> {
    main_only(&webview)?;
    let data_home = crate::home()?;
    let mut cmd = diagnose_cli_cmd(Some(&data_home));
    cmd.arg("diagnose");
    let raw = run_bounded(cmd, DIAG_BUNDLE_TIMEOUT, DIAG_STDOUT_CAP)?;
    let validated = validate_bundle_path(&data_home, &raw)?;
    Ok(validated.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_claims::{open_local_bin as local_bin, put_cli_bin as put, temp_link_name};
    use std::collections::BTreeMap;
    use std::ffi::CString;
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    /// A fresh folder under the repo's `.scratch`, removed by `Drop` when a test passes.
    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Dir {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.scratch/cli-install-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir.canonicalize().unwrap())
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    /// `<root>/<apps>/Nunchiro.app/Contents/MacOS/nunchiro`, a plain file.
    fn bundle(root: &Path, apps: &str, app: &str) -> PathBuf {
        let bin = root.join(apps).join(app).join("Contents/MacOS/nunchiro");
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
        bin
    }

    const ON_PATH: &str = "/usr/bin:/bin";

    fn on_path(home: &Path) -> String {
        format!("/usr/bin:{}/.local/bin:/bin", home.display())
    }

    #[test]
    fn cli_install_links_bundle_binary_into_local_bin() {
        let d = Dir::new();
        let home = d.0.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let link = home.join(".local/bin/nunchiro");
        let path = on_path(&home);
        assert_eq!(
            status(&home, Some(&bin), Some(&path)).state,
            State::NotInstalled
        );
        // ~/.local/bin is made when missing; the link points at the bundle's binary itself.
        let s = install(&home, Some(&bin), Some(&path)).unwrap();
        assert_eq!(s.state, State::Installed);
        assert_eq!(s.link, link);
        assert_eq!(std::fs::read_link(&link).unwrap(), bin);
        assert_eq!(s.current.as_deref(), Some(bin.as_path()));
        // Again: nothing changes.
        assert_eq!(
            install(&home, Some(&bin), Some(&path)).unwrap().state,
            State::Installed
        );
        // A link into another Nunchiro.app (an older copy) is stale and moves to this one.
        let old = bundle(&d.0, "Old", "Nunchiro.app");
        std::fs::remove_file(&link).unwrap();
        symlink(&old, &link).unwrap();
        assert_eq!(status(&home, Some(&bin), Some(&path)).state, State::Stale);
        assert_eq!(
            install(&home, Some(&bin), Some(&path)).unwrap().state,
            State::Installed
        );
        assert_eq!(std::fs::read_link(&link).unwrap(), bin);
        // A dangling link into a Nunchiro.app that is gone is stale too.
        std::fs::remove_file(&link).unwrap();
        symlink(d.0.join("Gone/Nunchiro.app/Contents/MacOS/nunchiro"), &link).unwrap();
        assert_eq!(status(&home, Some(&bin), Some(&path)).state, State::Stale);
        // Only Nunchiro.app installs: the RC ("Nunchiro RC.app") or a dev build outside a bundle writes nothing.
        let rc = bundle(&d.0, "rc", "Nunchiro RC.app");
        std::fs::remove_file(&link).unwrap();
        for target in [
            Some(rc.as_path()),
            Some(d.0.join("target/debug/nunchiro").as_path()),
            None,
        ] {
            let s = install(&home, target, Some(&path)).unwrap();
            assert_eq!(s.target, None, "{target:?}");
            assert_eq!(s.state, State::NotInstalled);
            assert!(std::fs::symlink_metadata(&link).is_err());
        }
    }

    #[test]
    fn cli_install_refuses_foreign_file() {
        let d = Dir::new();
        let home = d.0.join("home");
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let link = home.join(".local/bin/nunchiro");
        let path = on_path(&home);
        // A regular file (the `cargo install` copy of docs/first-run.md), a link elsewhere, a folder: each stays as it was.
        std::fs::write(&link, b"cargo-installed").unwrap();
        let s = install(&home, Some(&bin), Some(&path)).unwrap();
        assert_eq!(s.state, State::Conflict);
        assert_eq!(std::fs::read(&link).unwrap(), b"cargo-installed");
        std::fs::remove_file(&link).unwrap();
        symlink("/usr/bin/true", &link).unwrap();
        let s = install(&home, Some(&bin), Some(&path)).unwrap();
        assert_eq!(s.state, State::Conflict);
        assert_eq!(s.current.as_deref(), Some(Path::new("/usr/bin/true")));
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            Path::new("/usr/bin/true")
        );
        std::fs::remove_file(&link).unwrap();
        std::fs::create_dir(&link).unwrap();
        assert_eq!(
            install(&home, Some(&bin), Some(&path)).unwrap().state,
            State::Conflict
        );
        assert!(link.is_dir());
        // No temporary link is left beside it.
        let names: Vec<_> = std::fs::read_dir(home.join(".local/bin"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["nunchiro"]);
    }

    #[test]
    fn cli_install_moves_an_old_nunchiro_copy_aside_then_links() {
        let d = Dir::new();
        let home = d.0.join("home");
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let link = home.join(".local/bin/nunchiro");
        let path = on_path(&home);
        std::fs::write(&link, b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME build").unwrap();
        assert_eq!(status(&home, Some(&bin), Some(&path)).state, State::OldCopy);
        // An earlier non-Nunchiro nunchiro.old is never replaced: nothing changes.
        let old = home.join(".local/bin/nunchiro.old");
        std::fs::write(&old, b"earlier").unwrap();
        assert!(install(&home, Some(&bin), Some(&path)).is_err());
        assert!(link.is_file() && std::fs::read(&old).unwrap() == b"earlier");
        std::fs::remove_file(&old).unwrap();
        let s = install(&home, Some(&bin), Some(&path)).unwrap();
        assert_eq!(s.state, State::Installed);
        assert_eq!(
            std::fs::read(&old).unwrap(),
            b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME build"
        );
        assert_eq!(std::fs::read_link(&link).unwrap(), bin);
    }

    #[test]
    fn cli_install_old_copy_check_is_bounded_and_identity_checked() {
        let d = Dir::new();
        let home = d.0.join("home");
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let link = home.join(".local/bin/nunchiro");
        let path = on_path(&home);
        // Valid Mach-O with the marker past the 256 MiB scan cap reads as a Conflict.
        let mut f = std::fs::File::create(&link).unwrap();
        std::io::Write::write_all(&mut f, &0xcffa_edfeu32.to_be_bytes()).unwrap();
        std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(256 << 20)).unwrap();
        std::io::Write::write_all(&mut f, b"NUNCHIRO_HOME").unwrap();
        assert_eq!(status(&home, Some(&bin), None).state, State::Conflict);
        // A FIFO there is a Conflict at once, never a hang.
        std::fs::remove_file(&link).unwrap();
        let fifo = CString::new(link.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(
            status(&home, Some(&bin), Some(&path)).state,
            State::Conflict
        );
        std::fs::remove_file(&link).unwrap();
        // Another file put there after `status` is moved back and nothing is linked.
        std::fs::write(&link, b"\xcf\xfa\xed\xfe NUNCHIRO_HOME one").unwrap();
        let seen = status(&home, Some(&bin), Some(&path));
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, b"someone else's").unwrap();
        let dir = local_bin(&home).unwrap();
        assert!(put(&dir, &bin, CliBinState::OldCopy, seen.old).is_err());
        assert_eq!(std::fs::read(&link).unwrap(), b"someone else's");
        assert!(!home.join(".local/bin/nunchiro.old").exists());
    }

    /// Every path under `root` with its kind and content (a link's target, a file's bytes).
    fn tree(root: &Path) -> BTreeMap<PathBuf, String> {
        let mut out = BTreeMap::new();
        let mut todo = vec![root.to_path_buf()];
        while let Some(dir) = todo.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let p = e.unwrap().path();
                let m = std::fs::symlink_metadata(&p).unwrap();
                let v = if m.file_type().is_symlink() {
                    format!("link {}", std::fs::read_link(&p).unwrap().display())
                } else if m.is_dir() {
                    todo.push(p.clone());
                    "dir".into()
                } else {
                    format!("file {:?}", std::fs::read(&p).unwrap())
                };
                out.insert(p.strip_prefix(root).unwrap().to_path_buf(), v);
            }
        }
        out
    }

    #[test]
    fn cli_install_writes_nothing_under_claude_or_codex() {
        let d = Dir::new();
        let home = d.0.join("home");
        for (f, body) in [
            (".claude/settings.json", "{}"),
            (".claude/skills/x/SKILL.md", "x"),
            (".codex/config.toml", "model = \"x\""),
            (".zshrc", "# mine"),
        ] {
            std::fs::create_dir_all(home.join(f).parent().unwrap()).unwrap();
            std::fs::write(home.join(f), body).unwrap();
        }
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let before = tree(&home);
        install(&home, Some(&bin), Some(ON_PATH)).unwrap();
        let after = tree(&home);
        // Exactly the link and the folders that hold it are new; nothing else changed (no skill, no agent config, no rc file).
        let mut added: Vec<_> = after
            .keys()
            .filter(|k| !before.contains_key(*k))
            .cloned()
            .collect();
        added.sort();
        assert_eq!(
            added,
            [".local", ".local/bin", ".local/bin/nunchiro"].map(PathBuf::from)
        );
        for (k, v) in &before {
            assert_eq!(after.get(k), Some(v), "{k:?} changed");
        }
    }

    #[test]
    fn cli_install_refuses_linked_local_bin() {
        // ~/.local/bin (or ~/.local) linked into an agent home or out of the home: refused, nothing written there.
        let d = Dir::new();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        for (n, (linked, into)) in [
            (".local/bin", ".codex/bin"),
            (".local/bin", ".claude/bin"),
            (".local", ".codex/local"),
            (".local/bin", "../elsewhere/bin"),
        ]
        .into_iter()
        .enumerate()
        {
            let home = d.0.join(format!("home-{n}"));
            let to = home.join(into);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::create_dir_all(home.join(linked).parent().unwrap()).unwrap();
            symlink(&to, home.join(linked)).unwrap();
            let before = tree(&to);
            let err = install(&home, Some(&bin), Some(ON_PATH)).unwrap_err();
            assert!(err.contains("is a link"), "{linked} -> {into}: {err}");
            assert_eq!(
                tree(&to),
                before,
                "{linked} -> {into}: wrote into the link's target"
            );
        }
    }

    #[test]
    fn cli_install_new_link_never_replaces_what_appeared() {
        let d = Dir::new();
        let home = d.0.join("home");
        let dir = home.join(".local/bin");
        std::fs::create_dir_all(&dir).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let link = dir.join("nunchiro");
        // Nothing was there when status looked; a file appeared before the link is made: plain symlink() refuses.
        std::fs::write(&link, b"appeared").unwrap();
        assert!(
            put(
                &local_bin(&home).unwrap(),
                &bin,
                CliBinState::NotInstalled,
                None
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&link).unwrap(), b"appeared");
        std::fs::remove_file(&link).unwrap();
        // A stale link is replaced through a temp link whose name is not the pid; a file planted at the old fixed
        // name is neither removed nor used.
        let planted = dir.join(format!(".nunchiro-link-{}", std::process::id()));
        std::fs::write(&planted, b"planted").unwrap();
        symlink(d.0.join("Old/Nunchiro.app/Contents/MacOS/nunchiro"), &link).unwrap();
        put(&local_bin(&home).unwrap(), &bin, CliBinState::Stale, None).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), bin);
        assert_eq!(std::fs::read(&planted).unwrap(), b"planted");
        let mut names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let planted_name = planted.file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(names, [planted_name, "nunchiro".to_string()]);
        assert_ne!(temp_link_name(), temp_link_name());
    }

    #[test]
    fn cli_install_stale_replace_keeps_a_file_that_appeared() {
        let d = Dir::new();
        let home = d.0.join("home");
        let dir = home.join(".local/bin");
        std::fs::create_dir_all(&dir).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        let link = dir.join("nunchiro");
        // A stale Nunchiro link when status looks; another installer puts a regular file there before the link is
        // written: the file survives byte for byte and the error names it.
        symlink(d.0.join("Old/Nunchiro.app/Contents/MacOS/nunchiro"), &link).unwrap();
        assert_eq!(status(&home, Some(&bin), None).state, State::Stale);
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, b"brew-installed\x00\xff").unwrap();
        let err = put(&local_bin(&home).unwrap(), &bin, CliBinState::Stale, None).unwrap_err();
        assert_eq!(std::fs::read(&link).unwrap(), b"brew-installed\x00\xff");
        assert!(
            !std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            err.to_string().contains("something else appeared at"),
            "{err}"
        );
        // No temp link is left beside it.
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["nunchiro"]);
    }

    #[test]
    fn cli_install_writes_into_the_folder_it_checked() {
        let d = Dir::new();
        let home = d.0.join("home");
        let dir = home.join(".local/bin");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(home.join(".codex/bin")).unwrap();
        let bin = bundle(&d.0, "Applications", "Nunchiro.app");
        // ~/.local/bin is checked and opened, then moved away and replaced by a link into an agent home before the
        // write: the link lands in the folder that was checked, nothing in the agent home.
        let fd = local_bin(&home).unwrap();
        std::fs::rename(&dir, home.join("moved")).unwrap();
        symlink(home.join(".codex/bin"), &dir).unwrap();
        put(&fd, &bin, CliBinState::NotInstalled, None).unwrap();
        assert_eq!(
            std::fs::read_link(home.join("moved/nunchiro")).unwrap(),
            bin
        );
        assert_eq!(
            std::fs::read_dir(home.join(".codex/bin")).unwrap().count(),
            0
        );
    }

    #[test]
    fn login_path_read_is_bounded() {
        let sh = |script: &str| {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", script]);
            c
        };
        let quick = Duration::from_secs(2);
        // A background job keeps the pipe open after the shell printed PATH: the line still comes back at once.
        let started = Instant::now();
        let got = marked_line(
            sh(r"printf '\n__M__/a:/b\n'; sleep 4 &"),
            "__M__",
            Duration::from_secs(3),
            1 << 16,
        );
        assert_eq!(got.as_deref(), Some("/a:/b"));
        assert!(started.elapsed() < quick, "{:?}", started.elapsed());
        // Endless output without the mark stops at the byte cap; silence stops at the time limit.
        let started = Instant::now();
        assert_eq!(
            marked_line(sh("yes"), "__M__", Duration::from_secs(3), 1 << 16),
            None
        );
        assert!(started.elapsed() < quick, "{:?}", started.elapsed());
        let started = Instant::now();
        assert_eq!(
            marked_line(sh("sleep 4"), "__M__", Duration::from_millis(300), 1 << 16),
            None
        );
        assert!(started.elapsed() < quick, "{:?}", started.elapsed());
    }

    #[test]
    fn cli_commands_answer_only_the_main_window() {
        use tauri::ipc::InvokeResponse;
        use tauri::test::{INVOKE_KEY, mock_builder, mock_context, noop_assets};
        use tauri::webview::InvokeRequest;
        let app = mock_builder()
            .invoke_handler(tauri::generate_handler![cli_status, cli_install])
            .build(mock_context(noop_assets()))
            .unwrap();
        // A webview that is not the owner's main window (a browser view, a later second window).
        let other = tauri::WebviewWindowBuilder::new(&app, "browser-1", Default::default())
            .build()
            .unwrap();
        for cmd in ["cli_status", "cli_install"] {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            AsRef::<tauri::Webview<_>>::as_ref(&other)
                .clone()
                .on_message(
                    InvokeRequest {
                        cmd: cmd.into(),
                        callback: tauri::ipc::CallbackFn(0),
                        error: tauri::ipc::CallbackFn(1),
                        url: "tauri://localhost".parse().unwrap(),
                        body: serde_json::json!({}).into(),
                        headers: Default::default(),
                        invoke_key: INVOKE_KEY.into(),
                    },
                    Box::new(move |_, _, response, _, _| {
                        let _ = tx.send(match response {
                            InvokeResponse::Err(e) => Some(e.0),
                            InvokeResponse::Ok(_) => None,
                        });
                    }),
                );
            assert_eq!(
                rx.recv().unwrap(),
                Some(serde_json::json!("not allowed")),
                "{cmd}"
            );
        }
    }
}
