//! V2-13b: `nunchiro diagnose` writes one local bundle under `$NUNCHIRO_HOME/diagnose/<UTC timestamp>/` from a fixed
//! allow-list (`tests/diagnose_allowlist.json`). It reads files only, never starts the core, opens no socket and
//! writes nothing outside `diagnose/`. Every text it keeps passes the V2-13a redactor again at write.
use nunchiro_core::logs;
use serde_json::{Map, Value, json};
use std::{
    ffi::CString,
    fs::{self, File},
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CLI_TIMEOUT: Duration = Duration::from_secs(2);
/// A state file or settings read stops here; the core's own files are far smaller.
const READ_MAX: u64 = 16 * 1024 * 1024;
const VERSION_MAX: usize = 200;
const SUMMARY_VERSION_MAX: usize = 32;
const USAGE: &str = "usage: nunchiro diagnose [--summary]";

pub fn dispatch(home: &Path, args: &[String]) -> Result<(), String> {
    match args {
        [] => run(home),
        [flag] if flag == "--summary" => summary(home),
        _ => Err(USAGE.into()),
    }
}

pub fn run(home: &Path) -> Result<(), String> {
    let sessions = read_json(&home.join("sessions.json"));
    let bundle = [
        ("versions.json", versions()),
        ("settings.json", settings(home)),
        ("snapshot.json", snapshot(sessions.as_ref())),
        ("status.json", status(home, sessions.as_ref())),
    ];
    for warning in bundle[1].1["warnings"].as_array().into_iter().flatten() {
        eprintln!("warning: {}", warning.as_str().unwrap_or(""));
    }
    let root = home.join("diagnose");
    let diag_fd = open_diagnose_root(home)?;
    let (dir, dir_fd) = create_bundle_dir(&diag_fd, &root)?;
    for (name, value) in bundle {
        let text = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        write_at(&dir_fd, &dir, name, &text)?;
    }
    write_at(&dir_fd, &dir, "core.log.tail", &mask_hex(&logs::tail(home)))?;
    println!("{}", dir.display());
    Ok(())
}

#[derive(Default)]
struct LogSummary {
    lines: usize,
    epipe: usize,
    no_space: usize,
    permission_denied: usize,
    connection_reset: usize,
    timeout: usize,
    other: usize,
}

impl LogSummary {
    fn error_lines(&self) -> usize {
        self.epipe
            + self.no_space
            + self.permission_denied
            + self.connection_reset
            + self.timeout
            + self.other
    }
}

/// Passive closed-schema classification of `core.log` tail: emits counts only, never raw log text.
fn summarize_logs(home: &Path) -> LogSummary {
    let raw = logs::tail(home);
    let text = String::from_utf8_lossy(&raw);
    let mut out = LogSummary::default();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        out.lines += 1;
        let lower = line.to_ascii_lowercase();
        if lower.contains("epipe") || lower.contains("broken pipe") {
            out.epipe += 1;
        } else if lower.contains("enospc") || lower.contains("no space left") {
            out.no_space += 1;
        } else if lower.contains("eacces")
            || lower.contains("eperm")
            || lower.contains("permission denied")
        {
            out.permission_denied += 1;
        } else if lower.contains("econnreset")
            || lower.contains("connection reset")
            || lower.contains("econnrefused")
            || lower.contains("connection refused")
        {
            out.connection_reset += 1;
        } else if lower.contains("timed out")
            || lower.contains("timeout")
            || lower.contains("etimedout")
        {
            out.timeout += 1;
        } else if lower.contains("error")
            || lower.contains("panic")
            || lower.contains("failed")
            || lower.contains("fatal")
            || lower.contains("warn")
        {
            out.other += 1;
        }
    }
    out
}

/// Counts configured machines directly from raw `settings.json` validated against the core's
/// `machines::Config` schema (valid alias + typed config fields, `deny_unknown_fields`).
fn count_configured_machines(raw_settings: Option<&Value>) -> usize {
    raw_settings
        .and_then(|s| s["machines"].as_object())
        .map_or(0, |m| {
            m.iter()
                .filter(|(k, v)| {
                    nunchiro_core::machines::valid_alias(k).is_ok()
                        && nunchiro_core::machines::valid_config(v)
                })
                .count()
        })
}

fn is_numeric_release(s: &str) -> bool {
    let mut parts = s.split('.');
    let Some(major) = parts.next() else {
        return false;
    };
    let Some(minor) = parts.next() else {
        return false;
    };
    let patch = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let valid_part =
        |p: &str| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_digit());
    valid_part(major) && valid_part(minor) && patch.is_none_or(valid_part)
}

fn extract_semver_token(tok: &str) -> Option<&str> {
    let s = tok.strip_prefix('v').unwrap_or(tok);
    if s.is_empty() || s.len() > SUMMARY_VERSION_MAX {
        return None;
    }
    let (core, suffix) = match s.find(['-', '+']) {
        Some(idx) => (&s[..idx], Some(&s[idx + 1..])),
        None => (s, None),
    };
    if !is_numeric_release(core) {
        return None;
    }
    if let Some(suf) = suffix {
        if suf.is_empty()
            || suf.len() > 16
            || !suf.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
            || suf.split('.').any(str::is_empty)
        {
            return None;
        }
        // Reject hex-like suffixes of >= 16 hex chars (e.g. a commit or token digest).
        let hex_run = suf
            .split('.')
            .any(|seg| seg.len() >= 16 && seg.bytes().all(|b| b.is_ascii_hexdigit()));
        let all_hex = suf.bytes().filter(u8::is_ascii_hexdigit).count() >= 16;
        if hex_run || all_hex {
            return None;
        }
    }
    Some(s)
}

/// Strict closed SemVer grammar for tool versions (`nunchiro`, `claude`, `codex`): extracts only
/// the first `^\d+\.\d+(?:\.\d+)?(?:[-+][A-Za-z0-9.]{1,16})?$` token (optional leading `v`,
/// rejecting hex-like suffixes >= 16 hex chars, max 32 chars); drops every other word/token.
fn sanitize_tool_version(raw: &str) -> String {
    let stripped = strip_ansi_and_controls(raw);
    stripped
        .split_whitespace()
        .find_map(extract_semver_token)
        .map(str::to_string)
        .unwrap_or_else(|| "unavailable".into())
}

/// Strict closed OS release grammar: accepts only `^(Darwin|Linux) \d+\.\d+(?:\.\d+)?$` from the
/// first two whitespace tokens; otherwise returns `"unavailable"`.
fn sanitize_os_version(raw: &str) -> String {
    let stripped = strip_ansi_and_controls(raw);
    let mut toks = stripped.split_whitespace();
    match (toks.next(), toks.next()) {
        (Some(os @ ("Darwin" | "Linux")), Some(ver)) if is_numeric_release(ver) => {
            format!("{os} {ver}")
        }
        _ => "unavailable".into(),
    }
}

fn strip_ansi_and_controls(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            i += 1;
            if i < bytes.len() && bytes[i] == b'[' {
                i += 1;
                while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            } else if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        if (0x20..=0x7e).contains(&bytes[i]) {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// Read-only compact closed-schema summary printed to stdout: writes nothing to disk, never starts
/// the core, opens no socket, and emits only sanitized versions, allow-listed counts/booleans, and
/// closed-enum log statistics (zero free-form log text or file paths).
pub fn summary(home: &Path) -> Result<(), String> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let vers = versions();
    let sessions_val = read_json(&home.join("sessions.json"));
    let raw_settings = read_json(&home.join("settings.json"));
    let snap = snapshot(sessions_val.as_ref());
    let stat = status(home, sessions_val.as_ref());

    let core_socket = if fs::symlink_metadata(home.join("core.sock")).is_ok() {
        "present"
    } else {
        "absent"
    };
    let panic_log = if fs::symlink_metadata(home.join("logs/panic.log")).is_ok_and(|m| m.is_file())
    {
        "present"
    } else {
        "absent"
    };
    let session_rows = snap["sessions"].as_array();
    let sessions_total = session_rows.map_or(0, Vec::len);
    let sessions_running = session_rows.map_or(0, |rows| {
        rows.iter().filter(|s| s["state"] == "running").count()
    });
    let sessions_pending: u64 = session_rows.map_or(0, |rows| {
        rows.iter()
            .map(|s| s["pending_count"].as_u64().unwrap_or(0))
            .sum()
    });
    let holder_rows = stat["holders"].as_array();
    let holders_total = holder_rows.map_or(0, Vec::len);
    let holders_alive =
        holder_rows.map_or(0, |rows| rows.iter().filter(|h| h["alive"] == true).count());
    let state_files = stat["state_files"].as_array().map_or(0, Vec::len);
    let configured_machines = count_configured_machines(raw_settings.as_ref());
    let log_stats = summarize_logs(home);

    let mut out = String::new();
    out.push_str(&format!(
        "Nunchiro diagnostics summary ({})\n",
        utc_iso(secs)
    ));
    out.push_str("Versions:\n");
    for key in ["nunchiro", "claude", "codex"] {
        let val = sanitize_tool_version(vers[key].as_str().unwrap_or(""));
        out.push_str(&format!("  {key}: {val}\n"));
    }
    let os_val = sanitize_os_version(vers["os"].as_str().unwrap_or(""));
    out.push_str(&format!("  os: {os_val}\n"));
    out.push_str("State:\n");
    out.push_str(&format!("  core_socket: {core_socket}\n"));
    out.push_str(&format!(
        "  sessions: {sessions_total} (running: {sessions_running}, pending: {sessions_pending})\n"
    ));
    out.push_str(&format!(
        "  holders: {holders_total} (alive: {holders_alive})\n"
    ));
    out.push_str(&format!("  state_files: {state_files}\n"));
    out.push_str(&format!("  configured_machines: {configured_machines}\n"));
    out.push_str("Logs:\n");
    out.push_str(&format!("  core_log_lines: {}\n", log_stats.lines));
    out.push_str(&format!(
        "  core_log_error_lines: {}\n",
        log_stats.error_lines()
    ));
    out.push_str(&format!("  panic_log: {panic_log}\n"));
    out.push_str(&format!(
        "  core_log_categories: epipe={}, no_space={}, permission_denied={}, connection_reset={}, timeout={}, other={}\n",
        log_stats.epipe,
        log_stats.no_space,
        log_stats.permission_denied,
        log_stats.connection_reset,
        log_stats.timeout,
        log_stats.other
    ));
    print!("{out}");
    Ok(())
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

fn fstat_dir(fd: &OwnedFd) -> Result<libc::stat, String> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: `fd` is a valid open descriptor and `st` is valid writable memory.
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
        return Err("expected a directory".into());
    }
    Ok(st)
}

fn check_owned_dir(fd: &OwnedFd, label: &str) -> Result<libc::stat, String> {
    let st = fstat_dir(fd)?;
    // SAFETY: `geteuid` has no preconditions.
    if st.st_uid != unsafe { libc::geteuid() } {
        return Err(format!("{label} is not owned by the current user"));
    }
    Ok(st)
}

fn openat_dir_nofollow(parent: &OwnedFd, name: &CString) -> Result<OwnedFd, std::io::Error> {
    // SAFETY: `parent` and `name` are valid; O_NOFOLLOW rejects any symlink component atomically.
    let raw = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if raw < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        // SAFETY: `raw` is a newly opened valid file descriptor.
        Ok(unsafe { OwnedFd::from_raw_fd(raw) })
    }
}

/// Anchors `home` component-by-component from `/` with `O_NOFOLLOW`, creating missing trailing
/// components only inside an owner-owned (or sticky world-writable temp) parent, verifies
/// ownership on `home`, and opens/creates `$NUNCHIRO_HOME/diagnose` at mode `0o700`.
fn open_diagnose_root(home: &Path) -> Result<OwnedFd, String> {
    if !home.is_absolute()
        || home
            .to_string_lossy()
            .split('/')
            .any(|s| s == "." || s == "..")
    {
        return Err("NUNCHIRO_HOME must be a normalized absolute path".into());
    }
    let normalized = normalize_system_prefix(home);
    // SAFETY: static NUL-terminated `"/"`; fd checked >= 0 before wrapping in OwnedFd.
    let root_raw = unsafe {
        libc::open(
            c"/".as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
        )
    };
    if root_raw < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: `root_raw` is a newly opened valid file descriptor.
    let mut cur = unsafe { OwnedFd::from_raw_fd(root_raw) };
    // SAFETY: `geteuid` has no preconditions.
    let euid = unsafe { libc::geteuid() };

    for comp in normalized.components() {
        let std::path::Component::Normal(part) = comp else {
            continue;
        };
        let c_part = CString::new(part.as_bytes()).map_err(|_| "path contains interior NUL")?;
        cur = match openat_dir_nofollow(&cur, &c_part) {
            Ok(next) => next,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let parent_st = fstat_dir(&cur)?;
                let sticky_tmp =
                    (parent_st.st_mode & libc::S_ISVTX) != 0 && (parent_st.st_mode & 0o002) != 0;
                if parent_st.st_uid != euid && !sticky_tmp {
                    return Err(format!(
                        "refusing to create {} inside directory not owned by current user",
                        home.display()
                    ));
                }
                // SAFETY: `cur` and `c_part` are valid; mkdirat creates only in the opened parent.
                if unsafe { libc::mkdirat(cur.as_raw_fd(), c_part.as_ptr(), 0o700) } != 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() != std::io::ErrorKind::AlreadyExists {
                        return Err(format!("{}: {err}", home.display()));
                    }
                }
                let next = openat_dir_nofollow(&cur, &c_part).map_err(|err| {
                    if err.raw_os_error() == Some(libc::ELOOP) {
                        "diagnose home path must not traverse a symlink".into()
                    } else {
                        format!("{}: {err}", home.display())
                    }
                })?;
                let _ = check_owned_dir(&next, "NUNCHIRO_HOME")?;
                next
            }
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
                return Err("diagnose home path must not traverse a symlink".into());
            }
            Err(e) => return Err(format!("{}: {e}", home.display())),
        };
    }
    let _ = check_owned_dir(&cur, "NUNCHIRO_HOME")?;

    // SAFETY: `cur` is valid; `"diagnose"` is a valid NUL-terminated static string.
    if unsafe { libc::mkdirat(cur.as_raw_fd(), c"diagnose".as_ptr(), 0o700) } != 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(err.to_string());
        }
    }
    let diag_c = CString::new("diagnose").map_err(|e| e.to_string())?;
    let diag_fd = openat_dir_nofollow(&cur, &diag_c).map_err(|err| {
        if err.raw_os_error() == Some(libc::ELOOP) {
            "diagnose folder must not be a symlink".into()
        } else {
            err.to_string()
        }
    })?;
    let _ = check_owned_dir(&diag_fd, "diagnose folder")?;
    // SAFETY: `diag_fd` is a valid open directory descriptor owned by the current user.
    if unsafe { libc::fchmod(diag_fd.as_raw_fd(), 0o700) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(diag_fd)
}

/// Creates a fresh 0700 `<timestamp>[-N]` folder directly under `diag_fd` via `mkdirat` + `openat(O_NOFOLLOW)`.
fn create_bundle_dir(diag_fd: &OwnedFd, root: &Path) -> Result<(PathBuf, OwnedFd), String> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let stamp = utc_stamp(secs);
    for n in 0..1000 {
        let name = if n == 0 {
            stamp.clone()
        } else {
            format!("{stamp}-{n}")
        };
        let c_name = CString::new(name.as_str()).map_err(|e| e.to_string())?;
        // SAFETY: `diag_fd` and `c_name` are valid; `mkdirat` never follows a planted symlink.
        if unsafe { libc::mkdirat(diag_fd.as_raw_fd(), c_name.as_ptr(), 0o700) } != 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(format!("{}: {err}", root.join(&name).display()));
        }
        // SAFETY: `diag_fd` and `c_name` are valid; O_NOFOLLOW verifies the created entry is a real dir.
        let dir_fd = unsafe {
            libc::openat(
                diag_fd.as_raw_fd(),
                c_name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if dir_fd < 0 {
            return Err(format!(
                "{}: {}",
                root.join(&name).display(),
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: `dir_fd` is a newly opened valid file descriptor.
        let dir_fd = unsafe { OwnedFd::from_raw_fd(dir_fd) };
        // SAFETY: `dir_fd` is valid; enforce exact 0700 permissions on the descriptor.
        if unsafe { libc::fchmod(dir_fd.as_raw_fd(), 0o700) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        return Ok((root.join(name), dir_fd));
    }
    Err("no free diagnose folder name".into())
}

fn write_at(dir_fd: &OwnedFd, dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let c_name = CString::new(name).map_err(|e| e.to_string())?;
    let path = dir.join(name);
    // SAFETY: `dir_fd` and `c_name` are valid; O_CREAT | O_EXCL | O_NOFOLLOW never overwrites or follows links.
    let fd = unsafe {
        libc::openat(
            dir_fd.as_raw_fd(),
            c_name.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            0o600 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(format!(
            "{}: {}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: `fd` is a newly opened valid file descriptor.
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(bytes)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn utc_parts(secs: u64) -> (i64, i64, i64, u64, u64, u64) {
    // Civil date from days since the epoch (Hinnant's algorithm).
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, rem / 3600, rem % 3600 / 60, rem % 60)
}
fn utc_stamp(secs: u64) -> String {
    let (y, m, d, h, min, s) = utc_parts(secs);
    format!("{y:04}{m:02}{d:02}T{h:02}{min:02}{s:02}Z")
}
fn utc_iso(secs: u64) -> String {
    let (y, m, d, h, min, s) = utc_parts(secs);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}Z")
}
/// A regular file's JSON; a link, a non-file or anything unreadable reads as absent.
fn read_json(path: &Path) -> Option<Value> {
    // shortcut: check then open, a link swapped in between is followed; the bytes still only feed allow-listed fields.
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = vec![];
    fs::File::open(path)
        .ok()?
        .take(READ_MAX)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}
/// Redacted text of a JSON string field; anything else reads empty.
fn text(v: &Value, key: &str) -> String {
    logs::excerpt(v[key].as_str().unwrap_or(""))
}

fn versions() -> Value {
    json!({
        "nunchiro": env!("CARGO_PKG_VERSION"),
        "claude": cli("claude", &["--version"]),
        "codex": cli("codex", &["--version"]),
        "os": cli("/usr/bin/uname", &["-sr"]),
    })
}
/// First stdout line of `program args`, redacted and cut; "unavailable" when it is missing, fails or is not done
/// within 2 s (one deadline for output and exit; the child is killed at it). The child sees PATH only; output past
/// the first 4 KiB is read and dropped so the child never blocks on a full pipe.
fn cli(program: &str, args: &[&str]) -> String {
    const UNAVAILABLE: &str = "unavailable";
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let Ok(mut child) = Command::new(nunchiro_core::process::resolve_program(
        program,
        Some(&path),
    ))
    .arg0(program) // argv[0] stays the bare name
    .args(args)
    .env_clear()
    .env("PATH", path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn() else {
        return UNAVAILABLE.into();
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return UNAVAILABLE.into();
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut kept = vec![];
        let _ = (&mut stdout).take(4096).read_to_end(&mut kept);
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        let _ = tx.send(kept);
    });
    let deadline = Instant::now() + CLI_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => break None,
        }
    };
    let out = match status {
        Some(status) if status.success() => rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok(),
        _ => None,
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let Some(out) = out else {
        return UNAVAILABLE.into();
    };
    let out = String::from_utf8_lossy(&out);
    let line = logs::excerpt(out.lines().next().unwrap_or("").trim());
    match line.char_indices().nth(VERSION_MAX) {
        Some((i, _)) => line[..i].into(),
        None if line.is_empty() => UNAVAILABLE.into(),
        None => line,
    }
}

/// Whether `value` has the shape the core's `Settings` field `key` parses (the fields are in
/// crates/nunchiro-core/src/sessions.rs; `diagnose_settings_keys_match_core` fails when they drift from this match); a nested or mistyped value is dropped
/// whole, so a secret under an allowed key cannot ride along.
fn shaped(key: &str, value: &Value) -> bool {
    let bool_map = |v: &Value| {
        v.as_object()
            .is_some_and(|m| m.values().all(Value::is_boolean))
    };
    match key {
        "disable_hook_injection"
        | "start_at_login"
        | "script_widgets"
        | "web_widgets"
        | "mask_history"
        | "live_pr_status" // v2-8c
        | "live_pr_offered"
        | "auto_clean_worktrees" // V2-8a
        | "keep_awake" => value.is_boolean(), // V2-CF5
        // v2-8c: only exact GitHub pull links (the core's own check), so no other text rides along.
        "pr_watch" => value.as_array().is_some_and(|a| {
            a.iter()
                .all(|u| u.as_str().is_some_and(nunchiro_core::pr_live::valid_url))
        }),
        "keep_history" => value.is_null() || value.is_boolean(),
        "stale_after_ms" | "triggers_port" | "triggers_poll_secs" => value.is_null() || value.is_u64(),
        "worktrees_dir" => value.is_null() || value.is_string(),
        // Ticket 211: folders the owner allowed Usage to read through a link; strings only here; `settings` then keeps
        // the entries that pass `clean` (an ordinary personal path such as /Users/a/proj stays on purpose).
        "usage_link_roots" => value
            .as_array()
            .is_some_and(|a| a.iter().all(Value::is_string)),
        "session_lifetime" => matches!(value.as_str(), Some("keep_running" | "end_with_app")),
        "permission_answers" | "agent_answers" => bool_map(value),
        // V2.5-31: only the known keys, each a bool, a known enum or an optional integer; no text rides along.
        "orchestration" => value.as_object().is_some_and(|m| {
            m.iter().all(|(k, v)| match k.as_str() {
                "enabled" | "auto_close_finished" => v.is_boolean(),
                "level" => matches!(v.as_str(), Some("solo" | "team" | "strict")),
                "merge" => matches!(v.as_str(), Some("ask" | "auto")),
                "max_workers" | "max_depth" => v.is_null() || v.is_u64(),
                _ => false,
            })
        }),
        // V2-13b: a map; its entries are filtered one by one in `settings` (`known_machines`).
        "machines" => value.is_object(),
        // Ticket 250: a map; its entries are filtered one by one in `settings` (`known_features`).
        "features" => value.is_object(),
        _ => false,
    }
}
/// Ticket 250 r3: the `features` entries a bundle may carry: a known feature id (never a path or a sentence, whatever
/// the file holds) with a flag or null (never text, and never a number: the redactor masks shapes, not a port, PID or
/// account id; a feature that needs its number here adds it with its reader and its own review). Returns them and
/// how many were left out.
fn known_features(map: Map<String, Value>, known: &[&str]) -> (Map<String, Value>, usize) {
    let total = map.len();
    let kept: Map<String, Value> = map
        .into_iter()
        .filter(|(k, v)| known.contains(&k.as_str()) && (v.is_boolean() || v.is_null()))
        .collect();
    let gone = total - kept.len();
    (kept, gone)
}
/// SET-PARITY-01: takes the four security settings out of `features` and shows each as a value from its closed list.
/// Anything else reads `unknown` and is warned about: the stored value (it may be a secret) is never shown, and a bad
/// value never passes for the default. In `agents.permission` an ACP agent's name is the one free word, so it passes
/// the machine names' rule, and its pair the redactor, or the entry is left out and counted: a name such as
/// `acp:token` masks its value, and the whole-`features` redact check would then drop every setting.
fn security_flags(
    features: &mut Map<String, Value>,
    warnings: &mut Vec<String>,
    dropped: &mut Vec<String>,
) -> Map<String, Value> {
    let mut shown = Map::new();
    for key in nunchiro_core::caps::SECURITY_FLAGS {
        let Some(mut value) = features.remove(key) else {
            continue;
        };
        if !nunchiro_core::caps::security_value_known(key, &value) {
            warnings.push(format!("{key} has an unknown value"));
            value = json!("unknown");
        } else if let Value::Object(agents) = &mut value {
            let total = agents.len();
            agents.retain(|name, v| {
                plain_name(name) && !secret_segment(name) && unmasked(&json!({ name.as_str(): v }))
            });
            if agents.len() < total {
                dropped.push(format!("{key} ({} entries)", total - agents.len()));
            }
        }
        shown.insert(key.into(), value);
    }
    shown
}
/// V2-13b follow-up (ticket 26): a well-formed project path is absolute, at most 4096 bytes, and every character is one
/// a person sees: the core's own `shown` rule, so there is one list of hidden characters.
fn path(s: &str) -> bool {
    s.starts_with('/') && s.len() <= 4096 && s.chars().all(nunchiro_core::delivery::shown)
}
/// V2-13b: `s` holds a secret-looking word: all hex of length 32, 40 or 64 (any case: a token digest, a git commit id)
/// or 32 or more characters mixing letters and digits (a base64url or base64 token). A word is a run of
/// `[A-Za-z0-9_-]` (so a suffix such as `.git` does not hide one) and also a run of `[A-Za-z0-9_.+=~:@%-]` with the
/// joiners `. + = ~ : @ %` taken out (so a sha cut by `.` or a base64 token cut by `+` is judged whole); `/` always separates.
/// `mask_hex` keeps its narrower rule: the log tail pins that upper-case and 40-hex words stay.
fn secret_segment(s: &str) -> bool {
    let secret = |w: &str| {
        let hex = matches!(w.len(), 32 | 40 | 64) && w.bytes().all(|b| b.is_ascii_hexdigit());
        let has = |f: fn(&u8) -> bool| w.as_bytes().iter().any(f);
        hex || (w.len() >= 32 && has(u8::is_ascii_alphabetic) && has(u8::is_ascii_digit))
    };
    const JOINERS: [char; 7] = ['.', '+', '=', '~', ':', '@', '%'];
    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || JOINERS.contains(&c)))
        .any(|w| w.split(JOINERS).any(secret) || secret(&w.replace(JOINERS, "")))
}
/// An IPv4 address anywhere in `s`: split on every char that is neither a digit nor `.`, and a run with four or more
/// dot-separated all-digit parts is one (so `:22`, `user@` or `nas-` around it does not hide it, and `1.2.3.4a` counts).
fn ip(s: &str) -> bool {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|run| {
            let parts: Vec<&str> = run.trim_matches('.').split('.').collect();
            parts.len() >= 4 && parts.iter().all(|p| !p.is_empty())
        })
}
/// A path-valued setting a bundle may carry: it passes `path`, holds no `secret_segment`, no part of it is an IP
/// address and the redactor leaves it unchanged.
fn clean(s: &str) -> bool {
    path(s) && !secret_segment(s) && !ip(s) && logs::redact(s.as_bytes()) == s.as_bytes()
}
/// A machine name a bundle may show: not an IP address and unchanged by the redactor and the hex mask, so one odd
/// name drops only its own entry.
fn plain_name(name: &str) -> bool {
    !ip(name)
        && logs::redact(name.as_bytes()) == name.as_bytes()
        && mask_hex(name.as_bytes()) == name.as_bytes()
}
/// The redactor leaves `v` unchanged as serialized, so a `"api-token":"x"` pair is judged as the file shows it.
fn unmasked(v: &Value) -> bool {
    let flat = v.to_string();
    logs::redact(flat.as_bytes()) == flat.as_bytes()
}
/// V2-13b: the `machines` entries a bundle may carry. A machine stays when its name passes the core's alias rule and
/// holds no `secret_segment`, and its value is exactly `{"projects": {..}}`; inside it a path pair stays when both
/// sides are `clean`. Whatever fails is counted, never named, so one odd entry no longer hides the others.
fn known_machines(map: Map<String, Value>) -> (Map<String, Value>, usize) {
    let (mut kept, mut gone) = (Map::new(), 0);
    for (name, config) in map {
        let projects = config
            .as_object()
            .filter(|c| c.len() == 1)
            .and_then(|c| c.get("projects"))
            .and_then(Value::as_object);
        let (true, Some(projects)) = (
            nunchiro_core::machines::valid_alias(&name).is_ok()
                && plain_name(&name)
                && !secret_segment(&name),
            projects,
        ) else {
            gone += 1;
            continue;
        };
        let total = projects.len();
        let pairs: Map<String, Value> = projects
            .iter()
            .filter(|(k, v)| {
                clean(k) && v.as_str().is_some_and(clean) && unmasked(&json!({ k.as_str(): v }))
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        gone += total - pairs.len();
        let machine = json!({ name.as_str(): { "projects": pairs } });
        if !unmasked(&machine) {
            gone += 1;
            continue;
        }
        let entry = machine[name.as_str()].clone();
        kept.insert(name, entry);
    }
    (kept, gone)
}
/// Known keys of the right shape whose serialized value the redactor leaves unchanged; the rest are named in
/// `dropped`, never shown.
fn settings(home: &Path) -> Value {
    let mut kept = Map::new();
    let mut dropped = vec![];
    let mut warnings = vec![];
    match read_json(&home.join("settings.json")) {
        Some(Value::Object(map)) => {
            for (key, value) in map {
                let flat = value.to_string();
                let (value, flat) = match (key.as_str(), value) {
                    // Ticket 250 r3: only known feature ids with a flag or null survive; the rest are counted, never named.
                    ("features", Value::Object(mut m)) => {
                        let flags = security_flags(&mut m, &mut warnings, &mut dropped);
                        let (mut map, gone) = known_features(m, nunchiro_core::api::KNOWN_FEATURES);
                        if gone > 0 {
                            dropped.push(format!("features ({gone} entries)"));
                        }
                        map.extend(flags);
                        let v = Value::Object(map);
                        let f = v.to_string();
                        (v, f)
                    }
                    ("machines", Value::Object(m)) => {
                        let (map, gone) = known_machines(m);
                        if gone > 0 {
                            dropped.push(format!("machines ({gone} entries)"));
                        }
                        // Every entry passed `unmasked` already, and entries are never joined across the `},"` boundary, so the whole-map
                        // redact below would only let one odd entry drop the lot; it is skipped.
                        kept.insert(key, Value::Object(map));
                        continue;
                    }
                    // V2-13b: path-valued settings pass the same `clean` rule as machine project paths.
                    ("worktrees_dir", Value::String(s)) if !clean(&s) => {
                        dropped.push(key.clone());
                        continue;
                    }
                    // A list with a non-string entry falls through, so `shaped` drops the whole key as before.
                    ("usage_link_roots", Value::Array(a)) if a.iter().all(Value::is_string) => {
                        let total = a.len();
                        let a: Vec<Value> = a
                            .into_iter()
                            .filter(|v| v.as_str().is_some_and(clean))
                            .collect();
                        if a.len() < total {
                            dropped.push(format!("usage_link_roots ({} entries)", total - a.len()));
                        }
                        let v = Value::Array(a);
                        let f = v.to_string();
                        (v, f)
                    }
                    (_, v) => (v, flat),
                };
                if shaped(&key, &value) && logs::redact(flat.as_bytes()) == flat.as_bytes() {
                    // v2-8c: watched PR links name (maybe private) repositories; a bundle gets their count only.
                    let value = match key.as_str() {
                        "pr_watch" => json!(value.as_array().map_or(0, Vec::len)),
                        _ => value,
                    };
                    kept.insert(key, value);
                } else {
                    dropped.push(logs::excerpt(&key));
                }
            }
        }
        Some(_) => dropped.push("settings.json".into()),
        None => {}
    }
    dropped.sort();
    kept.insert("dropped".into(), json!(dropped));
    if !warnings.is_empty() {
        kept.insert("warnings".into(), json!(warnings));
    }
    Value::Object(kept)
}

/// From `sessions.json` as a file, so a stopped core is fine and nothing is set aside or rewritten.
fn snapshot(store: Option<&Value>) -> Value {
    let rows = store
        .and_then(|s| s["sessions"].as_array())
        .filter(|_| store.is_some_and(readable))
        .map_or(vec![], |rows| {
            rows.iter()
                .map(|s| {
                    json!({
                        "id": text(s, "id"), "kind": text(s, "kind"), "state": text(s, "state"),
                        "project": text(s, "project"), "cwd": text(s, "cwd"), "label": text(s, "label"),
                        "pending_count": s["pending"].as_array().map_or(0, Vec::len),
                    })
                })
                .collect()
        });
    json!({ "sessions": rows })
}
/// A store version this build reads (1, 2, or 3 when it holds token records, ticket 752).
fn readable(store: &Value) -> bool {
    use nunchiro_core::{STORE_TOKEN_VERSION, STORE_VERSION};
    matches!(store["version"].as_u64(), Some(v) if v == 1 || v == STORE_VERSION || v == STORE_TOKEN_VERSION)
}

fn status(home: &Path, store: Option<&Value>) -> Value {
    let mut files = vec![];
    for entry in fs::read_dir(home).into_iter().flatten().flatten() {
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if !name.starts_with("sessions.json")
            || !fs::symlink_metadata(entry.path()).is_ok_and(|m| m.is_file())
        {
            continue;
        }
        let tag = name
            .strip_prefix("sessions.json.v")
            .map(|rest| rest.split('.').next().and_then(|n| n.parse::<u64>().ok()));
        let shown = logs::excerpt(&name);
        let file = match (name.as_str(), tag) {
            ("sessions.json", _) => match store {
                Some(s) if readable(s) => {
                    json!({"name": shown, "kind": "store", "version": s["version"]})
                }
                Some(s) if s["version"].is_u64() => {
                    json!({"name": shown, "kind": "other-version", "version": s["version"]})
                }
                _ => json!({"name": shown, "kind": "store"}),
            },
            (_, Some(version)) if name.ends_with(".aside") => {
                json!({"name": shown, "kind": "aside", "version": version})
            }
            (_, Some(version)) => {
                json!({"name": shown, "kind": "other-version", "version": version})
            }
            _ => continue,
        };
        files.push(file);
    }
    files.sort_by_key(|f| f["name"].as_str().unwrap_or("").to_string());
    let holders: Vec<Value> = store
        .and_then(|s| s["live"].as_object())
        .into_iter()
        .flatten()
        .filter_map(|(id, live)| {
            let pid = live["holder"]["pid"].as_u64()?;
            Some(json!({"session": logs::excerpt(id), "alive": alive(pid)}))
        })
        .collect();
    json!({ "state_files": files, "holders": holders })
}
/// shortcut: `kill -0` cannot tell a reused pid from the holder (the record's `started` is not compared), and a
/// process of another user reads as gone; upgrade when a status line must be exact.
fn alive(pid: u64) -> bool {
    pid > 1
        && pid <= i32::MAX as u64
        && Command::new("/bin/sh")
            .args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", &pid.to_string()])
            .env_clear()
            .status()
            .is_ok_and(|s| s.success())
}

/// Words of exactly 32 or 64 lowercase hex characters (a session token or its SHA-256) become `[hex-redacted]`:
/// the core is stopped, so no token is registered for the redactor to match.
fn mask_hex(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if !text[i].is_ascii_alphanumeric() {
            out.push(text[i]);
            i += 1;
            continue;
        }
        let end = i + text[i..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        let word = &text[i..end];
        if matches!(word.len(), 32 | 64)
            && word.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            out.extend_from_slice(b"[hex-redacted]");
        } else {
            out.extend_from_slice(word);
        }
        i = end;
    }
    out
}

#[cfg(test)]
mod segment_tests {
    use super::secret_segment;

    // V2-13b: the length floors, the exact hex lengths, case, and a word inside a longer path or file name.
    #[test]
    fn secret_segment_boundaries() {
        let mixed = |n: usize| "a1".repeat(n).chars().take(n).collect::<String>();
        assert!(
            !secret_segment(&format!("/w/{}", mixed(31))),
            "31 mixed stays"
        );
        assert!(
            secret_segment(&format!("/w/{}", mixed(32))),
            "32 mixed goes"
        );
        for (n, secret) in [
            (31, false),
            (32, true),
            (39, false),
            (40, true),
            (41, false),
            (64, true),
            (65, false),
        ] {
            for hex in ["1".repeat(n), "a".repeat(n), "A".repeat(n)] {
                assert_eq!(
                    secret_segment(&format!("/srv/{hex}/repo")),
                    secret,
                    "{n} hex {hex}"
                );
            }
        }
        assert!(
            secret_segment(&format!("/srv/{}/", "0123456789ABCDEF".repeat(4))),
            "upper-case 64-hex, trailing /"
        );
        assert!(
            secret_segment(&format!("/srv/build-{}", "1".repeat(40))),
            "hex inside a longer word"
        );
        assert!(
            secret_segment(&format!("/srv/{}.git", "9f".repeat(20))),
            "hex before a suffix"
        );
        // Joined across `.`, `+`, `=`: 32 goes, 31 stays; `/` still separates, so short directories pass.
        assert!(secret_segment(&format!("/w/{}.{}", mixed(16), mixed(16))));
        assert!(secret_segment(&format!("/w/{}+{}==", mixed(16), mixed(16))));
        assert!(!secret_segment(&format!("/w/{}.{}", mixed(15), mixed(16))));
        assert!(!secret_segment(&format!(
            "/w/{}/{}",
            "1".repeat(20),
            "2".repeat(20)
        )));
        for word in [
            "/w/project",
            "/w/my-long-project-name-without-digits",
            "/w/a1b2",
            "/w/deadbeef",
            "/",
        ] {
            assert!(!secret_segment(word), "{word} stays");
        }
    }
}

#[cfg(test)]
mod features_tests {
    use super::known_features;
    use serde_json::json;

    // V2.5-77: with a known id, a flag and null are kept; a number (a port, PID or account id the redactor cannot
    // see), a text value, an object and an unknown key are left out and counted.
    #[test]
    fn known_features_keep_only_known_ids_with_flags() {
        let map = json!({"terminal.scrollback_lines": 5000, "pr.strip_agent_credits": false, "x.unset": null,
            "/Users/me/clients/acme-private-deal": true, "git.branch_prefix": "acme/", "a.obj": {"p": "acme"}});
        let known = [
            "terminal.scrollback_lines",
            "pr.strip_agent_credits",
            "x.unset",
            "git.branch_prefix",
            "a.obj",
        ];
        let (kept, gone) = known_features(map.as_object().unwrap().clone(), &known);
        assert_eq!(
            serde_json::Value::Object(kept),
            json!({"pr.strip_agent_credits": false, "x.unset": null})
        );
        assert_eq!(gone, 4);
    }
}
