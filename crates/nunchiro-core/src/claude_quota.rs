//! OD28-01h: Claude usage quota (ADR 0001, "Approved opt-in outbound paths" item 4). With `settings.json` `features`
//! `usage.claude_quota` on (off by default), the owner's Refresh press asks Anthropic once for one Claude account's
//! limits: the core reads that account's OAuth access token from the login Keychain into memory (`/usr/bin/security`,
//! the item Claude Code itself writes), and the system curl (`themes_online::Client`: cleared environment, HTTPS only,
//! no redirects, a byte cap and a deadline) sends one GET to exactly `ORIGIN` + `PATH` (api.anthropic.com) with
//! the `Authorization` header on its stdin, never in its argv or environment. Only the parsed percentages and reset
//! times are kept, in `claude-limits.json` as a status line's are (`usage::observe_status`); the token and the raw
//! answer are wiped or dropped, never stored or logged. There is no timer and no retry: one press, one GET.
//!
//! Claude Code names its Keychain item `Claude Code-credentials`, and for a non-default config folder
//! `Claude Code-credentials-<first 8 hex of sha256(folder)>` (the folder its `CLAUDE_SECURESTORAGE_CONFIG_DIR`, else its
//! `CLAUDE_CONFIG_DIR`, names), with the user's login name as the item's account. The answer's shape follows T3 Code's
//! reader: top-level `five_hour` and `seven_day` (`utilization`, `resets_at`) and `limits[]` items of kind
//! `weekly_scoped` with `scope.model.display_name`, `percent` and `resets_at`.
use crate::{
    accounts::{self, Agent},
    api::{Reply, Response},
    themes_online::Client,
};
use serde::Deserialize;
use serde_json::{Map, Value, json, value::RawValue};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const KEY: &str = "usage.claude_quota";
const ORIGIN: &str = "https://api.anthropic.com/";
const PATH: &str = "api/oauth/usage";
const BODY_CAP: usize = 64 * 1024;
const TOTAL: Duration = Duration::from_secs(15);
const SECURITY: &str = "/usr/bin/security";
/// Long enough for the owner to answer a Keychain prompt, should macOS show one.
const SECURITY_WAIT: Duration = Duration::from_secs(30);
const SECRET_CAP: u64 = 16 * 1024;
const SERVICE: &str = "Claude Code-credentials";
const MODELS_MAX: usize = 6;
/// One refresh at a time in this core: a second press while one runs is refused, never queued or retried.
static ONE: Mutex<()> = Mutex::new(());

pub const OFF: &str = "Claude usage from Anthropic is off (Settings > Usage)";
const BUSY: &str = "a Claude usage refresh is already running";
const NOT_SIGNED_IN: &str = "Claude is not signed in for this account on this Mac";
const DENIED: &str = "the Keychain did not allow reading Claude's sign-in";
const SLOW_KEYCHAIN: &str = "the Keychain did not answer in time";
const UNREADABLE: &str = "Claude's stored sign-in could not be read";
const EXPIRED: &str = "Claude's sign-in has expired; use Claude in this account once, then refresh";
const REFUSED: &str =
    "Anthropic refused Claude's sign-in; use Claude in this account once, then refresh";
const BAD_ANSWER: &str = "Anthropic's answer could not be read";
const NO_LOGIN: &str =
    "this Mac's login name could not be read, so Claude's sign-in was not looked up";
const NOT_KEPT: &str = "Claude usage could not be saved on this Mac";

#[cfg(test)]
thread_local! {
    /// A test's stand-ins for `security` and curl, for the thread that runs the request only.
    static FAKE: std::cell::RefCell<Option<(PathBuf, PathBuf)>> = const { std::cell::RefCell::new(None) };
    /// A test's failed login-name lookup.
    static LOGIN_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
fn security_program() -> PathBuf {
    #[cfg(test)]
    if let Some((s, _)) = FAKE.with(|f| f.borrow().clone()) {
        return s;
    }
    SECURITY.into()
}
fn client() -> Client {
    let c = Client::new(ORIGIN, TOTAL).expect("fixed https origin");
    #[cfg(test)]
    if let Some((_, curl)) = FAKE.with(|f| f.borrow().clone()) {
        return c.with_program(curl);
    }
    c
}

/// Bytes that held a secret, zeroed before they are freed.
struct Secret(Vec<u8>);
impl Drop for Secret {
    fn drop(&mut self) {
        zero(&mut self.0);
    }
}
fn zero(bytes: &mut [u8]) {
    for b in bytes.iter_mut() {
        // Volatile, so the compiler keeps the writes to memory about to be freed.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}
/// The fields `names` of one JSON object, the Keychain item or its `claudeAiOauth`, each as its raw JSON read in place:
/// quotes and escapes as written, so the token stays a slice of the item's own bytes (a `Secret`), never a copy the
/// parser makes and frees unzeroed, also when the item turns out bad. Other fields (the refresh token too) are skipped
/// unread. Anything but an object (an array has no field names), a field twice or an escaped field name is refused.
struct Fields<const N: usize>([&'static str; N]);
impl<'de, const N: usize> serde::de::Visitor<'de> for Fields<N> {
    type Value = [Option<&'de RawValue>; N];
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("an object")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut out = [None; N];
        while let Some(key) = map.next_key::<&'de str>()? {
            match self.0.iter().position(|n| *n == key) {
                Some(i) if out[i].is_some() => {
                    return Err(serde::de::Error::duplicate_field(self.0[i]));
                }
                Some(i) => out[i] = Some(map.next_value()?),
                None => {
                    map.next_value::<serde::de::IgnoredAny>()?;
                }
            }
        }
        Ok(out)
    }
}
fn fields<'a, const N: usize>(
    json: &'a [u8],
    names: [&'static str; N],
) -> Option<[Option<&'a RawValue>; N]> {
    use serde::Deserializer as _;
    let mut d = serde_json::Deserializer::from_slice(json);
    let out = d.deserialize_map(Fields(names)).ok()?;
    d.end().ok()?;
    Some(out)
}

/// A window op, sent as `{"id":n,"request":{"op":"claude_usage_read","account":"own"}}`. It is not an `api::Request`
/// (as `themes_online::Op`): the owner socket, the CLI, a session, a paired browser and another machine cannot send it.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Op {
    ClaudeUsageRead { account: String },
}
pub fn window(home: &Path, op: Op) -> Response {
    match op {
        Op::ClaudeUsageRead { account } => owner_read(home, &account),
    }
}

fn on(home: &Path) -> bool {
    crate::store::read_settings(&home.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["features"][KEY].as_bool())
        .unwrap_or(false)
}
fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The owner's Refresh for Claude account `id` (`own` = "Your own"): one Keychain read, one GET, the numbers kept.
pub(crate) fn owner_read(home: &Path, id: &str) -> Response {
    if !on(home) {
        return Err(OFF.into());
    }
    let Ok(_one) = ONE.try_lock() else {
        return Err(BUSY.into());
    };
    let folder = if id == accounts::OWN {
        None
    } else {
        Some(accounts::by_id(home, Agent::Claude, id)?.0)
    };
    let core = |k: &str| std::env::var_os(k);
    let token = read_token(&service(folder.as_deref(), core), core)?;
    let body = fetch(&token)?;
    drop(token);
    let limits = parse(&body).ok_or(BAD_ANSWER)?;
    crate::usage::keep_status(home, folder.as_deref(), &limits, now_secs(), true)
        .ok_or(NOT_KEPT)?;
    Ok(Reply::Ack)
}

/// The Keychain item Claude Code keeps this account's sign-in in. An added account's folder is the `CLAUDE_CONFIG_DIR`
/// its sessions get; "Your own" is the core's own `CLAUDE_SECURESTORAGE_CONFIG_DIR` or `CLAUDE_CONFIG_DIR`, if set.
fn service(folder: Option<&Path>, core: impl Fn(&str) -> Option<OsString>) -> String {
    let dir = match folder {
        Some(f) => Some(f.as_os_str().to_owned()),
        None => core("CLAUDE_SECURESTORAGE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .or_else(|| core("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty())),
    };
    match dir {
        None => SERVICE.into(),
        Some(d) => {
            use std::os::unix::ffi::OsStrExt;
            let hash = Sha256::digest(d.as_bytes());
            let hex: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
            format!("{SERVICE}-{hex}")
        }
    }
}

/// The access token from the Keychain item `service`, read by `security` (cleared environment but HOME, where it
/// finds the keychain list), bounded in time and size. The item's account is the login name of this process's uid:
/// without one nothing is asked, as a search without `-a` could match another account's item.
fn read_token(service: &str, core: impl Fn(&str) -> Option<OsString>) -> Result<Secret, String> {
    let account = login_name().ok_or(NO_LOGIN)?;
    let mut cmd = crate::process::command(security_program());
    cmd.env_clear()
        .arg("find-generic-password")
        .arg("-a")
        .arg(account);
    if let Some(h) = core("HOME") {
        cmd.env("HOME", h);
    }
    let mut child = cmd
        .args(["-s", service, "-w"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| UNREADABLE.to_string())?;
    let mut out = child.stdout.take().ok_or(UNREADABLE)?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Secret(Vec::with_capacity(SECRET_CAP as usize + 1));
        let ok = (&mut out)
            .take(SECRET_CAP + 1)
            .read_to_end(&mut buf.0)
            .is_ok();
        let _ = tx.send(ok.then_some(buf));
    });
    let until = Instant::now() + SECURITY_WAIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill(); // our own child, by its handle
                let _ = child.wait();
                return Err(SLOW_KEYCHAIN.into());
            }
        }
    };
    let raw = rx
        .recv_timeout(Duration::from_secs(2))
        .ok()
        .flatten()
        .ok_or(UNREADABLE)?;
    match status.code() {
        Some(0) => {}
        // errSecItemNotFound.
        Some(44) => return Err(NOT_SIGNED_IN.into()),
        _ => return Err(DENIED.into()),
    }
    if raw.0.len() as u64 > SECRET_CAP {
        return Err(UNREADABLE.into());
    }
    token_of(&raw.0, now_secs())
}

/// The largest buffer the user database lookup gets; an entry that needs more is not read (fail closed).
const PW_BUF_MAX: usize = 1 << 20;

/// The login name of the uid this process runs as, from the user database: `USER` is the environment's word and can be
/// missing, empty or another name. None when the lookup fails or the name is empty.
fn login_name() -> Option<OsString> {
    #[cfg(test)]
    if LOGIN_FAILS.with(|c| c.get()) {
        return None;
    }
    // SAFETY: sysconf only reads a limit; -1 (no limit known) and 0 fall back to 4096.
    let hint = unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) };
    let first = usize::try_from(hint)
        .ok()
        .filter(|&n| n > 0)
        .unwrap_or(4096);
    growing_buffer(first, &mut uid_name)
}

/// A user database lookup's answer: the name (None for no entry or an empty name), or its error code.
type PwAnswer = Result<Option<OsString>, libc::c_int>;

/// `lookup` with a buffer of `first` bytes, twice as large after each ERANGE up to `PW_BUF_MAX`. ERANGE at the cap, or
/// any other error code, ends the lookup with None.
fn growing_buffer(
    first: usize,
    lookup: &mut dyn FnMut(&mut [libc::c_char]) -> PwAnswer,
) -> Option<OsString> {
    let mut size = first.clamp(1, PW_BUF_MAX);
    loop {
        let mut buf = vec![0 as libc::c_char; size];
        match lookup(&mut buf) {
            Ok(name) => return name,
            Err(libc::ERANGE) if size < PW_BUF_MAX => size = (size * 2).min(PW_BUF_MAX),
            Err(_) => return None,
        }
    }
}

/// This uid's entry through `getpwuid_r` with `buf`: its error code, or the name (None for no entry or an empty name).
fn uid_name(buf: &mut [libc::c_char]) -> PwAnswer {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: an all-zero passwd is valid (null pointers, zero ids); getpwuid_r fills it with pointers into `buf`, which
    // outlives every read of them; `found` is the null pointer or `&pw`.
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwuid_r(
            libc::getuid(),
            &mut pw,
            buf.as_mut_ptr(),
            buf.len(),
            &mut found,
        );
        if rc != 0 {
            return Err(rc);
        }
        if found.is_null() || pw.pw_name.is_null() {
            return Ok(None);
        }
        let name = std::ffi::CStr::from_ptr(pw.pw_name).to_bytes();
        Ok((!name.is_empty()).then(|| std::ffi::OsStr::from_bytes(name).to_owned()))
    }
}

/// `{"claudeAiOauth":{"accessToken":"…","expiresAt":<ms>}}`, as text or as the hex `security -w` prints for data it
/// does not see as text. A token that could break out of its header line is refused.
fn token_of(raw: &[u8], now: i64) -> Result<Secret, String> {
    let text = raw.trim_ascii();
    let decoded;
    let json = if !text.is_empty()
        && text.len().is_multiple_of(2)
        && text.iter().all(|b| b.is_ascii_hexdigit())
    {
        decoded = Secret(
            text.chunks(2)
                .map(|p| {
                    u8::from_str_radix(std::str::from_utf8(p).unwrap_or("00"), 16).unwrap_or(0)
                })
                .collect(),
        );
        &decoded.0[..]
    } else {
        text
    };
    let [oauth] = fields(json, ["claudeAiOauth"]).ok_or(UNREADABLE)?;
    let oauth = oauth.ok_or(NOT_SIGNED_IN)?;
    let [token, expires_at] =
        fields(oauth.get().as_bytes(), ["accessToken", "expiresAt"]).ok_or(UNREADABLE)?;
    let token = token
        .and_then(|raw| raw.get().strip_prefix('"')?.strip_suffix('"'))
        .ok_or(NOT_SIGNED_IN)?;
    if token.is_empty()
        || token.len() > 4096
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
    {
        return Err(UNREADABLE.into());
    }
    // Milliseconds since the epoch as a JSON integer only (its raw text, read in place): a string, a fraction or no
    // value at all is not a time this reader can trust, so the token is not sent.
    match expires_at.and_then(|raw| raw.get().parse::<i64>().ok()) {
        Some(ms) if ms / 1000 > now => {}
        _ => return Err(EXPIRED.into()),
    }
    Ok(Secret(token.as_bytes().to_vec()))
}

/// The one GET; its headers go to curl's stdin.
fn fetch(token: &Secret) -> Result<Vec<u8>, String> {
    let mut headers = Secret(Vec::with_capacity(token.0.len() + 64));
    headers.0.extend_from_slice(b"Authorization: Bearer ");
    headers.0.extend_from_slice(&token.0);
    headers
        .0
        .extend_from_slice(b"\nanthropic-beta: oauth-2025-04-20\n");
    client()
        .get_with_headers(PATH, BODY_CAP, &headers.0)
        .map_err(|e| {
            match e
                .strip_prefix("theme server answered HTTP ")
                .and_then(|c| c.parse::<u16>().ok())
            {
                Some(401 | 403) => REFUSED.into(),
                Some(code) => format!("Anthropic answered HTTP {code}"),
                None if e == crate::themes_online::TIMED_OUT => {
                    "Anthropic did not answer in time".into()
                }
                None if e == crate::themes_online::TOO_LARGE => BAD_ANSWER.into(),
                None => "Anthropic could not be reached".into(),
            }
        })
}

/// The answer as a status line's `rate_limits` (`usage::observe_status`): `five_hour`, `seven_day` and one
/// `seven_day_<model>` per `weekly_scoped` model item, each `{used_percentage, resets_at}`. Unknown kinds and items
/// without a number or a reset are left out; `None` when the answer is not JSON or has nothing to keep.
fn parse(body: &[u8]) -> Option<Value> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let mut out = Map::new();
    // A window whose reset the store cannot read (`usage::told_window`) is left out here, so what is kept is exactly
    // what is answered.
    let window = |used: &Value, resets: &Value| -> Option<Value> {
        let used = used.as_f64().filter(|u| u.is_finite())?;
        let w = json!({"used_percentage": used, "resets_at": resets});
        crate::usage::told_window(&w).map(|_| w)
    };
    for key in ["five_hour", "seven_day"] {
        if let Some(w) = window(&v[key]["utilization"], &v[key]["resets_at"]) {
            out.insert(key.into(), w);
        }
    }
    let mut models = 0;
    for item in v["limits"].as_array().into_iter().flatten() {
        if models >= MODELS_MAX || item["kind"] != "weekly_scoped" {
            continue;
        }
        let (Some(name), Some(w)) = (
            item["scope"]["model"]["display_name"]
                .as_str()
                .and_then(model_key),
            window(&item["percent"], &item["resets_at"]),
        ) else {
            continue;
        };
        if out.insert(format!("seven_day_{name}"), w).is_none() {
            models += 1;
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}
/// "Fable" → `fable`, "Opus 5.5" → `opus_5.5`: the web shows it back as "Fable", "Opus 5.5" (chrome/usageWindows.ts).
fn model_key(name: &str) -> Option<String> {
    let key: String = name
        .trim()
        .chars()
        .filter_map(|c| match c {
            c if c.is_ascii_alphanumeric() || c == '.' => Some(c.to_ascii_lowercase()),
            ' ' | '_' | '-' => Some('_'),
            _ => None,
        })
        .take(32)
        .collect();
    let key = key.trim_matches('_').to_string();
    (!key.is_empty()).then_some(key)
}

#[cfg(test)]
mod tests;
