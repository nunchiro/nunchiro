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
/// Each authorize path Google's link may have, with the only redirect that goes with it (`{}` the port): the runtime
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

/// One GET of `path_and_query` to this machine's `port`; true only for a 2xx status. A redirect is never followed,
/// and the body is never returned or logged. No curl: its arguments would show the auth code to other processes.
pub(super) fn forward(port: u16, path_and_query: &str, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&address, limit) else {
        return false;
    };
    let request = format!(
        "GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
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
/// (`os.UserConfigDir()` requires `HOME`; tools need `PATH`/`TMPDIR`). Confined sign-in and install probes do not call this.
const SESSION_ENV: &[&str] = &["HOME", "PATH", "TMPDIR", "USER", "SHELL", "LANG"];

/// Safe shell variables for a live managed Antigravity session, skipping any name already passed via `entry.env`.
pub(super) fn session_env(entry: &Entry, command: &Path) -> Vec<(String, String)> {
    if entry.name != NAME || !is_runtime(command) {
        return vec![];
    }
    SESSION_ENV
        .iter()
        .filter(|name| !entry.env.iter().any(|existing| existing == **name))
        .filter_map(|name| std::env::var(name).ok().map(|val| ((*name).into(), val)))
        .collect()
}

/// The closed list of fixed variables an Antigravity run gets beside the entry's allowed names; none for any other
/// entry. `helper` is the sign-in run's helper (`BROWSER` and the only `open` on its `PATH`). The CLI's other runs
/// get nothing new. Confined install/sign-in runs omit HOME and TMPDIR, and PATH outside a sign-in; live sessions get
/// them via `session_env`.
pub(super) fn env(
    home: &Path,
    entry: &Entry,
    command: &Path,
    helper: Option<&Path>,
) -> Result<Vec<(String, String)>, String> {
    if entry.name != NAME {
        return Ok(vec![]);
    }
    if let Some(layout) = runtime::layout(command) {
        return runtime_env(&layout, &profile(home)?, helper);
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

/// The methods this card offers: a key method is never one.
pub(super) fn offered(methods: &mut Vec<AuthMethod>) {
    methods.retain(|m| matches!(m.id.as_str(), OAUTH | "terminal-login"));
}

#[cfg(test)]
#[path = "antigravity_tests.rs"]
mod tests;
