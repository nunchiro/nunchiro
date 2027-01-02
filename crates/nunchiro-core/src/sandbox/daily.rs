//! Cross-runtime Daily Lock: macOS Seatbelt write confinement, secret read denial, developer
//! environment stripping, and fail-closed enforcement for Home/Daily seats (Codex, ACP, and
//! shared helpers for Claude).
//!
//! Denies `file-write*` everywhere outside:
//! 1. `<home>/daily-workspace/` (created on demand with `0o700`, omitted when read-only)
//! 2. Owner-granted folders (`folder_grant::Grants::granted`, omitted when read-only)
//! 3. An isolated per-runtime state directory `<home>/daily-agent-state/<runtime>`
//! 4. Narrow core-owned runtime paths (`hook-journal`, per-run `agent-ended-<id>`, `artifacts/<id>`,
//!    and a scoped temp dir under `daily-workspace/.tmp` or `daily-tmp/<id>`)
//! 5. A Codex seat's own `CODEX_HOME` under `codex-seats/<key>` (a copy of the
//!    sign-in and config): Codex opens its SQLite state, `installation_id` and lock folders
//!    read-write at its home root, so it never runs on the shared Codex home, which stays closed
//!
//! `<home>/core.sock` permits Unix-socket connect only (never unlink, create, or bind).
//! `<home>` itself (including `settings.json`, `extensions.json`, `extensions.key`, `grants.json`,
//! `bots.json`, `providers/`, `accounts/`, `folders/`, and `team/`) is NEVER writable, and core
//! secrets, other accounts/providers, and user credential stores are denied for reading.
use crate::api::AgentKind;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "daily_policy.rs"]
mod policy;
pub use policy::daily_lock_policy;
use policy::{reject_symlink_path, validate_path};

/// Subdirectory under `<home>` where Daily/Home seats have a writable workspace.
pub const DAILY_WORKSPACE_DIR: &str = "daily-workspace";

/// Subdirectory under `<home>` where Daily/Home seats keep isolated per-runtime state.
pub const DAILY_AGENT_STATE_DIR: &str = "daily-agent-state";

/// Subdirectory under `<home>` holding each confined Codex seat's own `CODEX_HOME`.
const CODEX_SEATS_DIR: &str = "codex-seats";

/// Subdirectory under `<home>` holding each confined Antigravity seat's own profile folder.
pub const ANTIGRAVITY_SEATS_DIR: &str = "antigravity-seats";

/// What a seat's Codex home takes from the account's (or the owner's) Codex home at each start: the sign-in and the
/// config. Never the SQLite state or sessions, which stay the shared home's.
const SEAT_COPIED_FILES: &[&str] = &["auth.json", "config.toml"];

/// The largest `SEAT_COPIED_FILES` file copied (a sign-in or config is a few KB).
const SEAT_COPY_MAX: u64 = 1024 * 1024;

/// Subdirectory under `<home>` for per-run temp dirs when a Home seat runs read-only.
const DAILY_TMP_DIR: &str = "daily-tmp";

/// Directory under `<home>` where immutable per-session Seatbelt `.sb` profiles are stored.
pub(super) const PROFILES_DIR: &str = "sandbox-profiles";

/// Error returned when Seatbelt confinement is unavailable for a Daily/Home seat (fail-closed).
pub const SEATBELT_UNAVAILABLE_ERR: &str = "Home seats for Codex and ACP require macOS Seatbelt confinement, which is unavailable on this host";

/// Allowlist of host environment variables kept for locked Home/Daily seats (`LC_*` prefix also kept).
pub const SEAT_KEEP: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "LANG",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
];

/// Exact developer credential variable names always stripped from Daily/Home seat environments.
const STRIPPED_DEV_ENV: &[&str] = &["SSH_AUTH_SOCK", "GH_TOKEN", "GITHUB_TOKEN", "NPM_TOKEN"];

/// Protected core files directly under `<home>` explicitly denied for writes in every Daily Lock profile.
pub(super) const PROTECTED_HOME_FILES: &[&str] = &[
    "task-answers.json",
    ".task-answers.lock",
    "settings.json",
    "approvals.json",
    "extensions.json",
    "extensions.key",
    "schedule.key",
    "grants.json",
    "hands-authority.json",
    "hands-apps.json",
    "hands-stop.json",
    "bots.json",
    "sessions.json",
    "schedules.json",
    "core.token",
    "tokens.json",
    "accounts.json",
    "accounts.toml",
    "queue.json",
    "nunchiro.db",
    "nunchiro.db-wal",
    "nunchiro.db.lock",
    "store.state",
    "store.moving",
];

/// Sensitive core files directly under `<home>` explicitly denied for reads in every Daily Lock profile.
pub(super) const SECRET_HOME_FILES: &[&str] = &[
    "task-answers.json",
    "core.token",
    "tokens.json",
    "extensions.key",
    "schedule.key",
    "accounts.json",
    "accounts.toml",
    "queue.json",
    "sessions.json",
    "hands-authority.json",
];

/// User credential directories under `$HOME` denied for reads (mirroring `judge::SECRETS`).
pub(super) const USER_SECRET_DIRS: &[&str] = &[
    ".ssh",
    ".aws",
    ".gnupg",
    ".config/gh",
    ".docker",
    ".kube",
    "Library/Keychains",
];

/// User credential files under `$HOME` denied for reads (mirroring `judge::SECRETS` plus `.npmrc`).
pub(super) const USER_SECRET_FILES: &[&str] = &[
    ".cargo/credentials.toml",
    ".cargo/credentials",
    ".netrc",
    ".git-credentials",
    ".npmrc",
];

/// Returns `<home>/daily-workspace`.
pub fn daily_workspace(home: &Path) -> PathBuf {
    home.join(DAILY_WORKSPACE_DIR)
}

/// Returns the isolated per-runtime state directory under `<home>/daily-agent-state`.
pub fn daily_agent_state_dir(
    home: &Path,
    kind: AgentKind,
    acp_agent: Option<&str>,
) -> Option<PathBuf> {
    let base = home.join(DAILY_AGENT_STATE_DIR);
    match kind {
        AgentKind::Codex => Some(base.join("codex")),
        AgentKind::Claude => Some(base.join("claude")),
        AgentKind::Acp => Some(base.join(format!("acp-{}", sanitize_agent_slug(acp_agent)))),
        AgentKind::Shell => None,
    }
}

fn sanitize_agent_slug(name: Option<&str>) -> String {
    let raw = name.unwrap_or("").trim();
    let slug: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "agent".into()
    } else {
        trimmed.chars().take(64).collect()
    }
}

/// Returns the per-session Seatbelt profile path `<home>/sandbox-profiles/daily-<id>.sb`.
pub fn profile_path(home: &Path, id: &str) -> PathBuf {
    home.join(PROFILES_DIR).join(format!("daily-{id}.sb"))
}

/// Removes a session's Daily Lock profile file and any per-run daily temp directory if present.
pub fn remove_daily_profile(home: &Path, id: &str) {
    let _ = fs::remove_file(profile_path(home, id));
    let tmp = home.join(DAILY_TMP_DIR).join(id);
    if tmp.exists() {
        let _ = fs::remove_dir_all(tmp);
    }
}

/// Removes orphaned `daily-<id>.sb` profiles and `daily-tmp/<id>` directories whose session id
/// is not in `live_ids`. Safe to run at core startup.
pub fn sweep_daily_profiles(home: &Path, live_ids: &BTreeSet<String>) {
    if let Ok(entries) = fs::read_dir(home.join(PROFILES_DIR)) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(s) = name.to_str() else { continue };
            if let Some(id) = s.strip_prefix("daily-").and_then(|r| r.strip_suffix(".sb"))
                && !live_ids.contains(id)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(entries) = fs::read_dir(home.join(DAILY_TMP_DIR)) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(s) = name.to_str() else { continue };
            if !live_ids.contains(s) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Returns true if `key` is a sensitive developer environment variable that must be stripped
/// from Daily/Home seat child environments.
pub fn is_stripped_dev_env(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.starts_with("AWS_") || STRIPPED_DEV_ENV.contains(&upper.as_str())
}

/// Strips sensitive developer environment variables from a `(key, value)` list (used for ACP seats).
pub fn strip_dev_env(env: &mut Vec<(String, String)>) {
    env.retain(|(k, _)| !is_stripped_dev_env(k));
}

/// Strips sensitive developer environment variables from an env map.
pub fn strip_dev_env_map(env: &mut BTreeMap<String, String>) {
    env.retain(|k, _| !is_stripped_dev_env(k));
}

/// Removes sensitive developer environment variables from a `portable_pty::CommandBuilder`.
pub fn strip_dev_env_builder(cmd: &mut portable_pty::CommandBuilder) {
    let keys: Vec<OsString> = cmd
        .iter_full_env_as_str()
        .map(|(k, _)| k)
        .filter(|k| is_stripped_dev_env(k))
        .map(OsString::from)
        .collect();
    for key in keys {
        cmd.env_remove(key);
    }
    for key in STRIPPED_DEV_ENV {
        cmd.env_remove(key);
    }
    for (key, _) in std::env::vars_os() {
        if is_stripped_dev_env(&key.to_string_lossy()) {
            cmd.env_remove(key);
        }
    }
}

#[cfg(test)]
thread_local! {
    static SEATBELT_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test-only RAII guard to override Seatbelt availability on the current thread.
#[cfg(test)]
pub struct SeatbeltOverrideGuard(Option<bool>);

#[cfg(test)]
impl Drop for SeatbeltOverrideGuard {
    fn drop(&mut self) {
        SEATBELT_OVERRIDE.with(|cell| cell.set(self.0));
    }
}

/// Overrides `daily_seatbelt_available()` on the current thread for fail-closed tests.
#[cfg(test)]
pub fn override_seatbelt_available(available: bool) -> SeatbeltOverrideGuard {
    let prev = SEATBELT_OVERRIDE.with(|cell| cell.replace(Some(available)));
    SeatbeltOverrideGuard(prev)
}

/// Returns whether macOS Seatbelt is available for Daily Lock enforcement.
pub fn daily_seatbelt_available() -> bool {
    #[cfg(test)]
    if let Some(v) = SEATBELT_OVERRIDE.with(std::cell::Cell::get) {
        return v;
    }
    super::seatbelt_available()
}

/// Pure fail-closed availability check (directly testable without touching host binaries).
pub fn check_daily_seatbelt(seatbelt_ok: bool) -> Result<(), String> {
    if seatbelt_ok {
        Ok(())
    } else {
        Err("Home seats for Codex and ACP require macOS Seatbelt confinement, which is unavailable on this host".into())
    }
}

/// Verifies Seatbelt is available on this host; returns `Err` fail-closed otherwise.
pub fn require_daily_seatbelt() -> Result<(), String> {
    check_daily_seatbelt(daily_seatbelt_available())
}

/// Configuration for the Daily Lock macOS Seatbelt profile for a Home seat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DailyLock {
    /// Nunchiro home directory (`~/.nunchiro`). Never writable as a whole.
    pub nunchiro_home: PathBuf,
    /// Host user home (`$HOME`), used to deny reads/writes on global credential and config dirs.
    pub user_home: Option<PathBuf>,
    /// Runtime kind running under this lock (controls read-only access to `~/.codex` / `~/.claude`).
    pub agent_kind: AgentKind,
    /// This seat's own account or provider directory under `<home>/accounts` or `<home>/providers`.
    pub account_dir: Option<PathBuf>,
    /// Daily workspace directory (`<home>/daily-workspace`). Writable unless `read_only`.
    pub workspace: PathBuf,
    /// Owner-granted folders for this seat (`folder_grant::Grants::granted`).
    pub granted_folders: Vec<PathBuf>,
    /// Isolated per-runtime agent state directories under `<home>/daily-agent-state/`.
    pub agent_config_dirs: Vec<PathBuf>,
    /// Optional literal config files, never widening to `$HOME` or `<home>`.
    pub agent_config_files: Vec<PathBuf>,
    /// Core Unix socket path (`<home>/core.sock`), allowed for Unix-socket connect only.
    pub core_sock: PathBuf,
    /// Narrow core-owned directories inside `<home>` required by hooks/artifacts (e.g. `hook-journal`).
    pub home_writable_dirs: Vec<PathBuf>,
    /// Narrow core-owned literal files inside `<home>` required by wrapper (e.g. `agent-ended-<id>`).
    pub home_writable_files: Vec<PathBuf>,
    /// Scoped temporary directories allowed for runtime scratch files (never `/tmp` globally).
    pub temp_dirs: Vec<PathBuf>,
    /// When true, omits `workspace`, `granted_folders`, and workspace `temp_dirs` from writable subpaths.
    pub read_only: bool,
    /// A Codex seat's own `CODEX_HOME` under `<home>/codex-seats/`.
    pub codex_home: Option<PathBuf>,
    /// The core's own `CODEX_HOME`, when set: a shared Codex home this seat must never write.
    pub shared_codex_home: Option<PathBuf>,
    /// A confined Antigravity seat's own `profile-*` folder under `<home>/antigravity-seats/`.
    pub antigravity_seat_dir: Option<PathBuf>,
}

impl DailyLock {
    /// Builds a `DailyLock` for a Home seat running `kind` (and optional ACP agent name).
    pub fn for_home(
        home: &Path,
        kind: AgentKind,
        acp_agent: Option<&str>,
        account_dir: Option<&Path>,
        granted_folders: Vec<PathBuf>,
    ) -> Self {
        let workspace = daily_workspace(home);
        let user_home = std::env::var_os("HOME").map(PathBuf::from);
        let agent_config_dirs = daily_agent_state_dir(home, kind, acp_agent)
            .into_iter()
            .collect();
        let temp_dirs = vec![workspace.join(".tmp")];
        Self {
            nunchiro_home: home.to_path_buf(),
            user_home,
            agent_kind: kind,
            account_dir: account_dir.map(Path::to_path_buf),
            workspace,
            granted_folders,
            agent_config_dirs,
            agent_config_files: Vec::new(),
            core_sock: home.join("core.sock"),
            home_writable_dirs: vec![home.join("hook-journal")],
            home_writable_files: Vec::new(),
            temp_dirs,
            read_only: false,
            codex_home: None,
            shared_codex_home: std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
            antigravity_seat_dir: None,
        }
    }

    /// Returns a per-run copy naming this run's ended marker, artifacts folder, and read-only temp dir.
    pub fn for_run(&self, home: &Path, id: &str, artifacts: Option<&Path>) -> Self {
        let mut spec = self.clone();
        let artifacts_root = home.join("artifacts");
        spec.home_writable_dirs
            .retain(|p| !p.starts_with(&artifacts_root));
        spec.home_writable_dirs
            .push(artifacts.map_or_else(|| artifacts_root.join(id), Path::to_path_buf));
        spec.home_writable_files.retain(|p| {
            !p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("agent-ended-"))
        });
        spec.home_writable_files
            .push(home.join(format!("agent-ended-{id}")));
        let tmp_root = home.join(DAILY_TMP_DIR);
        spec.temp_dirs.retain(|p| !p.starts_with(&tmp_root));
        if spec.read_only {
            spec.temp_dirs.push(tmp_root.join(id));
        }
        spec
    }

    /// Returns the writable temp directory that should be exported as `TMPDIR` for this seat.
    pub fn effective_temp_dir(&self) -> Option<&Path> {
        if self.read_only {
            self.temp_dirs
                .iter()
                .find(|p| !p.starts_with(&self.workspace))
                .map(PathBuf::as_path)
        } else {
            self.temp_dirs.first().map(PathBuf::as_path)
        }
    }

    /// Returns `(XDG_STATE_HOME, XDG_CACHE_HOME)` subdirectories under this seat's isolated
    /// `daily-agent-state/<runtime>` directory.
    pub fn effective_state_dirs(&self) -> Option<(PathBuf, PathBuf)> {
        let base = self.agent_config_dirs.first()?;
        Some((base.join("state"), base.join("cache")))
    }

    /// Ensures core-owned writable directories inside `<home>` exist with `0o700` and are not symlinks.
    pub fn ensure_workspace(&self) -> Result<(), String> {
        validate_path(&self.workspace, "daily workspace")?;
        reject_symlink_path(
            &self.workspace,
            Some(&self.nunchiro_home),
            "daily workspace",
        )?;
        crate::store::private_dir(&self.workspace)?;
        for dir in &self.home_writable_dirs {
            if dir.starts_with(&self.nunchiro_home) {
                validate_path(dir, "home writable dir")?;
                reject_symlink_path(dir, Some(&self.nunchiro_home), "home writable dir")?;
                ensure_private_chain(&self.nunchiro_home, dir)?;
            }
        }
        for dir in &self.agent_config_dirs {
            if dir.starts_with(&self.nunchiro_home) {
                validate_path(dir, "agent config dir")?;
                reject_symlink_path(dir, Some(&self.nunchiro_home), "agent config dir")?;
                ensure_private_chain(&self.nunchiro_home, dir)?;
                for sub in ["state", "cache"] {
                    let child = dir.join(sub);
                    reject_symlink_path(&child, Some(&self.nunchiro_home), "agent config dir")?;
                    ensure_private_chain(&self.nunchiro_home, &child)?;
                }
            }
        }
        for tmp in &self.temp_dirs {
            if self.read_only && tmp.starts_with(&self.workspace) {
                continue;
            }
            if tmp.starts_with(&self.nunchiro_home) {
                validate_path(tmp, "daily temp dir")?;
                reject_symlink_path(tmp, Some(&self.nunchiro_home), "daily temp dir")?;
                ensure_private_chain(&self.nunchiro_home, tmp)?;
            }
        }
        Ok(())
    }
}

fn ensure_private_chain(home: &Path, target: &Path) -> Result<(), String> {
    let Ok(rel) = target.strip_prefix(home) else {
        return crate::store::private_dir(target);
    };
    let mut cur = home.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        crate::store::private_dir(&cur)?;
    }
    Ok(())
}

/// `<home>/codex-seats`: closed to every Daily Lock seat but each Codex seat's own folder. Outside every folder a seat
/// may write (`daily-agent-state` is one), so no seat can move it, or a parent of it, to where the rule does not reach.
fn codex_seats_dir(home: &Path) -> PathBuf {
    home.join(CODEX_SEATS_DIR)
}

/// `<home>/antigravity-seats`: closed to every Daily Lock seat but each confined Antigravity seat's own `profile-*`
/// folder. Core-owned and never writable by any seat.
pub fn antigravity_seats_dir(home: &Path) -> PathBuf {
    home.join(ANTIGRAVITY_SEATS_DIR)
}

/// A confined Codex seat's own `CODEX_HOME`. `key` is the run's artifacts key (`Session::artifacts`, else its id),
/// so a resume, restart or reattach of the same conversation finds the sessions Codex wrote there.
pub fn seat_codex_home(home: &Path, key: &str) -> Option<PathBuf> {
    crate::store::valid_id(key).then(|| codex_seats_dir(home).join(key))
}

/// Startup: removes each confined Codex seat home whose session row is gone (`keep` answers for a folder name: a
/// row's id or artifacts key). A closed row keeps its seat home, so a resume finds its conversation there. Nothing
/// under `daily-agent-state` is swept: a seat writes there, and could swap a folder for a link while a sweep runs.
pub fn sweep_seat_codex_homes(home: &Path, keep: impl Fn(&str) -> bool) {
    let dir = codex_seats_dir(home);
    // A link anywhere on the way is never walked: the removal would land outside Nunchiro's home.
    if reject_symlink_path(&dir, Some(home), "codex seat homes").is_err()
        || !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
    {
        return;
    }
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        // A leftover trash folder (`scrub_seat_home`) is never a seat home, whatever `keep` says.
        let trash = name.to_str().is_some_and(|n| n.starts_with(SEAT_TRASH));
        if !trash && name.to_str().is_some_and(&keep) {
            continue;
        }
        if let Err(e) = remove_entry(&entry.path()) {
            eprintln!("Codex seat home {name:?} not removed: {e}");
        }
    }
}

/// The most top-level entries a seat home may hold for its refresh (Codex itself keeps a few dozen there).
const SEAT_HOME_ENTRIES_MAX: usize = 1000;

/// The start of the name of a folder in `codex-seats` that holds what was moved out of a seat home.
const SEAT_TRASH: &str = ".trash-";

/// Deletes what `prepare_seat_codex_home` moved out of seat `key`'s home. Never under the session registry lock: the
/// seat decided how much it planted. No seat writes `codex-seats`, so removing by path reaches only what was moved.
pub fn empty_seat_trash(home: &Path, key: &str) {
    let dir = codex_seats_dir(home);
    if reject_symlink_path(&dir, Some(home), "codex seat homes").is_err() {
        return;
    }
    // Ids hold no dot, so this prefix names only this seat's trash.
    let prefix = format!("{SEAT_TRASH}{key}.");
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(&prefix))
            && let Err(e) = remove_entry(&entry.path())
        {
            eprintln!("Codex seat trash {:?} not removed: {e}", entry.file_name());
        }
    }
}

/// Removes `path` as itself: a link as a link, never followed; a folder with what is in it.
fn remove_entry(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path)?.file_type() {
        t if t.is_dir() => fs::remove_dir_all(path),
        _ => fs::remove_file(path),
    }
}

/// Whether `file` sits in a confined Codex seat's own home (`<home>/codex-seats/<key>/`), which the seat writes.
pub fn is_seat_codex_home(file: &Path) -> bool {
    file.parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|name| name == CODEX_SEATS_DIR)
}

/// A new launch that did not start: its seat home (a copy of a sign-in) goes now, not at the next startup.
pub fn remove_seat_codex_home(home: &Path, key: &str) {
    let Some(dir) = seat_codex_home(home, key) else {
        return;
    };
    if reject_symlink_path(&dir, Some(home), "codex seat home").is_ok() {
        let _ = remove_entry(&dir);
    }
}
/// Creates the seat's Codex home (`0o700`, no symlink on the way) and copies `SEAT_COPIED_FILES` from `source` into it
/// again. Codex may refresh its token into the copy; the account's own file is never written back.
pub fn prepare_seat_codex_home(
    home: &Path,
    key: &str,
    source: Option<&Path>,
) -> Result<PathBuf, String> {
    prepare_seat_codex_home_with_mcp(home, key, source, false)
}

/// Like `prepare_seat_codex_home`, and when `strip_mcp` is true removes all `[mcp_servers]`
/// (including nested `profiles.*.mcp_servers`) from the per-seat copy of `config.toml` so
/// `native_mcp == Off` is enforced without fragile `-c` overrides or editing `~/.codex/config.toml`.
pub fn prepare_seat_codex_home_with_mcp(
    home: &Path,
    key: &str,
    source: Option<&Path>,
    strip_mcp: bool,
) -> Result<PathBuf, String> {
    let dir = seat_codex_home(home, key)
        .ok_or_else(|| format!("daily sandbox Codex seat id {key:?} is not valid"))?;
    reject_symlink_path(&dir, Some(home), "codex seat home")?;
    ensure_private_chain(home, &dir)?;
    scrub_seat_home(home, key, &dir)?;
    let managed_accounts = home.join("accounts");
    let allow_dotfile_symlink = source.is_some_and(|s| !s.starts_with(&managed_accounts));
    for name in SEAT_COPIED_FILES {
        if fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.is_dir()) {
            return Err(format!("daily sandbox Codex seat {name} is a folder"));
        }
        copy_private_file(
            source.map(|s| s.join(name)).as_deref(),
            &dir.join(name),
            allow_dotfile_symlink,
        )?;
    }
    if strip_mcp {
        strip_codex_mcp_servers(&dir.join("config.toml"))?;
    }
    Ok(dir)
}

/// Removes top-level `[mcp_servers]` and any `profiles.<name>.mcp_servers` tables from a per-seat
/// `config.toml` copy. Fails closed on unreadable or malformed TOML.
fn strip_codex_mcp_servers(dst_config: &Path) -> Result<(), String> {
    let raw = match crate::store::read_regular(dst_config) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("per-seat Codex config.toml unreadable: {e}")),
    };
    let text = String::from_utf8(raw)
        .map_err(|_| "per-seat Codex config.toml is not valid UTF-8".to_string())?;
    let mut doc: toml::Table = toml::from_str(&text)
        .map_err(|e| format!("per-seat Codex config.toml invalid (cannot isolate MCP): {e}"))?;
    let mut changed = doc.remove("mcp_servers").is_some();
    if let Some(toml::Value::Table(profiles)) = doc.get_mut("profiles") {
        for (_, profile) in profiles.iter_mut() {
            if let toml::Value::Table(table) = profile
                && table.remove("mcp_servers").is_some()
            {
                changed = true;
            }
        }
    }
    if changed {
        let out = toml::to_string(&doc)
            .map_err(|e| format!("per-seat Codex config.toml serialize failed: {e}"))?;
        crate::store::atomic_write(dst_config, out.as_bytes())?;
    }
    Ok(())
}

/// What a seat may have planted in its own Codex home for its next start: hooks and plugins (Codex would run them), and
/// any link at the top level (Codex opens its state files there read-write). Each is moved as itself (a link as a
/// link) into a new core-only `.trash-<key>.<n>` folder in `codex-seats`, never deleted here: a model switch refreshes
/// under the session registry lock, and the seat decides how much it planted. `empty_seat_trash` deletes it later.
fn scrub_seat_home(home: &Path, key: &str, dir: &Path) -> Result<(), String> {
    let mut trash = None;
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("daily sandbox cannot read {}: {e}", dir.display()))?;
    // Each move is one rename, possibly under the lock: a home the seat filled this wide is refused, nothing moved.
    let entries: Vec<_> = entries.take(SEAT_HOME_ENTRIES_MAX + 1).collect();
    if entries.len() > SEAT_HOME_ENTRIES_MAX {
        return Err(format!(
            "daily sandbox Codex seat home {} holds more than {} entries",
            dir.display(),
            SEAT_HOME_ENTRIES_MAX
        ));
    }
    for entry in entries.into_iter().flatten() {
        let name = entry.file_name();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let planted =
            name == "hooks.json" || name == "plugins" || name == "skills" || kind.is_symlink();
        if !planted {
            continue;
        }
        let into = match &trash {
            Some(into) => into,
            None => trash.insert(new_seat_trash(home, key)?),
        };
        fs::rename(entry.path(), into.join(&name))
            .map_err(|e| format!("daily sandbox cannot read {}: {e}", entry.path().display()))?;
    }
    Ok(())
}

/// A new, empty `.trash-<key>.<n>` folder in `codex-seats` (owner only).
fn new_seat_trash(home: &Path, key: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("{SEAT_TRASH}{key}.{}-{n}", std::process::id());
    let trash = codex_seats_dir(home).join(name);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&trash)
        .map_err(|e| format!("daily sandbox cannot read {}: {e}", trash.display()))?;
    Ok(trash)
}

/// Copies `src` to `dst` as a `0o600` file through a new temporary file and a rename, so a symlink planted at `dst` is
/// replaced, never followed. For managed account directories (`allow_dotfile_symlink == false`), `src` is opened with
/// `O_NOFOLLOW`. For user dotfile directories (`~/.codex/config.toml` / `auth.json`), a symlink is allowed ONLY when
/// its resolved canonical target is a regular file owned by the current UID, not group/world-writable, and at most 1 MiB.
fn copy_private_file(
    src: Option<&Path>,
    dst: &Path,
    allow_dotfile_symlink: bool,
) -> Result<(), String> {
    use std::{
        io::Read,
        os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    };
    let open_src = |path: &Path| -> std::io::Result<(fs::File, bool)> {
        match fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
        {
            Ok(f) => Ok((f, false)),
            Err(e) if allow_dotfile_symlink && e.raw_os_error() == Some(libc::ELOOP) => {
                let canon = fs::canonicalize(path)?;
                let f = fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(&canon)?;
                Ok((f, true))
            }
            Err(e) => Err(e),
        }
    };
    let (file, was_symlink) = match src.map(open_src) {
        Some(Ok(opened)) => opened,
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
            let src = src.unwrap_or(dst).display();
            return Err(format!("daily sandbox cannot copy {src}: {e}"));
        }
        _ => {
            return match fs::remove_file(dst) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
    };
    let src = src.unwrap_or(dst).display();
    let small = |len: u64| len <= SEAT_COPY_MAX;
    let Ok(meta) = file.metadata() else {
        return Err(format!(
            "daily sandbox {src} must be a regular file of at most 1 MiB"
        ));
    };
    if !meta.is_file() || !small(meta.len()) {
        return Err(format!(
            "daily sandbox {src} must be a regular file of at most 1 MiB"
        ));
    }
    if was_symlink {
        let euid = unsafe { libc::geteuid() };
        let mode = meta.permissions().mode();
        if meta.uid() != euid || (mode & 0o022) != 0 {
            return Err(format!(
                "daily sandbox symlinked {src} must target a non-group/world-writable regular file owned by current user"
            ));
        }
    }
    let mut bytes = Vec::new();
    file.take(SEAT_COPY_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if !small(bytes.len() as u64) {
        return Err(format!(
            "daily sandbox {src} must be a regular file of at most 1 MiB"
        ));
    }
    crate::store::atomic_write(dst, &bytes)
}

/// Writes `policy` atomically to `path` with private permissions (`0o700` dir, `0o600` file).
pub fn write_profile_file(path: &Path, policy: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        crate::store::private_dir(parent)?;
    }
    crate::store::atomic_write(path, policy.as_bytes())
}

/// Writes a Daily Lock profile to `<home>/sandbox-profiles/daily-<id>.sb` and returns its path.
pub fn write_daily_profile(home: &Path, id: &str, policy: &str) -> Result<PathBuf, String> {
    let path = profile_path(home, id);
    write_profile_file(&path, policy)?;
    Ok(path)
}

/// Fail-closed wrapper for PTY argv vectors.
pub fn wrap_daily_argv(
    spec: &DailyLock,
    profile_path: &Path,
    argv: &mut Vec<OsString>,
) -> Result<(), String> {
    require_daily_seatbelt()?;
    #[cfg(target_os = "macos")]
    {
        spec.ensure_workspace()?;
        let policy = daily_lock_policy(spec)?;
        write_profile_file(profile_path, &policy)?;
        argv.splice(
            0..0,
            [
                OsString::from(super::readonly::SANDBOX_EXEC),
                OsString::from("-f"),
                profile_path.as_os_str().to_os_string(),
                OsString::from("--"),
            ],
        );
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (spec, profile_path, argv);
        Err(SEATBELT_UNAVAILABLE_ERR.into())
    }
}

/// The words a Codex or ACP Home start is refused with when its Seatbelt check or the seat's own Codex home fails (the
/// words main used for these seats). The reason goes to the core's log.
pub const HOME_REFUSAL: &str =
    "Home seats are Claude in v1 (the chief of staff's lock is for Claude seats)";

/// The Seatbelt policy and profile path a confined Codex seat's start check (`codex app-server`) runs under: the seat's
/// own profile, at `daily-ask-<seat key>.sb`, so the question never runs unconfined on the seat's writable Codex home.
pub fn ask_profile(spec: &DailyLock, home: &Path) -> Result<(String, PathBuf), String> {
    require_daily_seatbelt()?;
    let key = (spec.codex_home.as_deref())
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .ok_or("daily sandbox Codex seat has no own Codex home")?;
    spec.ensure_workspace()?;
    let policy = daily_lock_policy(spec)?;
    Ok((policy, profile_path(home, &format!("ask-{key}"))))
}

/// `program` run under the Seatbelt profile at `profile` (written by the caller).
pub fn sandboxed_command(profile: &Path, program: &str) -> Command {
    let mut cmd = crate::process::command(super::readonly::SANDBOX_EXEC);
    cmd.arg("-f").arg(profile).arg("--").arg(program);
    cmd
}

/// The check a Codex or ACP Home start passes before it may run: Seatbelt is there, this start's profile can be made,
/// and the wrap puts `sandbox-exec` with that profile in front of the agent. Writes the start's profile, as the spawn
/// does again; a start that does not go ahead removes it (`remove_daily_profile`).
pub fn check_daily_start(spec: &DailyLock, home: &Path, id: &str) -> Result<(), String> {
    let profile = profile_path(home, id);
    let mut argv = vec![OsString::from("agent")];
    wrap_daily_argv(spec, &profile, &mut argv)?;
    let wrapped = argv.len() == 5
        && argv[0] == super::readonly::SANDBOX_EXEC
        && argv[2] == profile.as_os_str()
        && profile.is_file();
    if !wrapped {
        return Err("daily sandbox wrap was not applied".into());
    }
    Ok(())
}

/// Fail-closed wrapper for `std::process::Command`.
pub fn wrap_daily_command(
    spec: &DailyLock,
    profile_path: &Path,
    program: &str,
    args: &[String],
) -> Result<Command, String> {
    require_daily_seatbelt()?;
    #[cfg(target_os = "macos")]
    {
        spec.ensure_workspace()?;
        let policy = daily_lock_policy(spec)?;
        write_profile_file(profile_path, &policy)?;
        let mut cmd = crate::process::command(super::readonly::SANDBOX_EXEC);
        cmd.arg("-f")
            .arg(profile_path)
            .arg("--")
            .arg(program)
            .args(args);
        Ok(cmd)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (spec, profile_path, program, args);
        Err(SEATBELT_UNAVAILABLE_ERR.into())
    }
}

#[cfg(test)]
#[path = "daily_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "daily_live_tests.rs"]
mod live_tests;
