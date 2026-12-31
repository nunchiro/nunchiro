//! Managed Antigravity ACP runtime (1.6.7, one executable `antigravity`): pinned download, SHA-256 and size
//! verification, a one-member check of the `.tar.gz`, extraction by `/usr/bin/tar` from the verified file handle,
//! confined `initialize` probe, atomic publish under `<home>/providers/antigravity/runtime/<sha256>/`, pre-run
//! integrity checks, and cleanup of folders no entry or live run uses. Existing 1.5.28 and 1.4.1 layouts still start.
//! Behaviour follows T3 Code's managed Antigravity install (behaviour only, no code copied).
use super::{
    add, antigravity,
    config::{self, Entry},
    probe,
};
use crate::{account_signin as signin, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Component, Path, PathBuf},
    process::{Child, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

pub(crate) const VERSION: &str = "1.6.7";
const RELEASE_ID: &str = "1.6.7-6098544143237120";
const PREV_VERSION: &str = "1.5.28";
const PREV_RELEASE_ID: &str = "1.5.28-5974023193100288";
const AGENT_NAME: &str = "Antigravity ACP Server";
/// The archive's one member and the runtime's one file.
const EXECUTABLE: &str = "antigravity";
const LEGACY_VERSION: &str = "1.4.1";
#[cfg(target_arch = "aarch64")]
const ARM64_PATH: &str = "1.6.7-6098544143237120/darwin-arm/cli_mac_arm64.tar.gz";
#[cfg(target_arch = "aarch64")]
const ARM64_SHA256: &str = "b73ec87ea168deea833c903494dfb0db6b5cbf8c0611f9525ccaabd604d801b8";
#[cfg(target_arch = "aarch64")]
const ARM64_ARCHIVE_BYTES: u64 = 114_588_436;
#[cfg(target_arch = "aarch64")]
const ARM64_EXECUTABLE_BYTES: u64 = 316_366_000;
#[cfg(target_arch = "aarch64")]
const ARM64_EXECUTABLE_SHA256: &str =
    "dc6d00ab3927a299eb2acaab8495966a5546b2b03301f11f4ef174e44ce16aa5";
#[cfg(target_arch = "x86_64")]
const X64_PATH: &str = "1.6.7-6098544143237120/darwin-x64/cli_mac_x64.tar.gz";
#[cfg(target_arch = "x86_64")]
const X64_SHA256: &str = "b3849ce9db530a0191da8c5ff6c4a4c58e2a31bb1fe3631dba3af107ac4c8dd5";
#[cfg(target_arch = "x86_64")]
const X64_ARCHIVE_BYTES: u64 = 123_151_297;
#[cfg(target_arch = "x86_64")]
const X64_EXECUTABLE_BYTES: u64 = 332_243_744;
#[cfg(target_arch = "x86_64")]
const X64_EXECUTABLE_SHA256: &str =
    "ce05fac3aac5496ba249470c9097387719a241365171770526b6e0a0de4b0d00";
const LEGACY_SERVER: &str = "agy_acp_server.par";
const LEGACY_HARNESS: &str = "localharness_external";
const COMPLETE_FILE: &str = ".install-complete.json";
const ORIGIN: &str = "https://storage.googleapis.com/antigravity-public/antigravity-cli/";
const EXTRA_FREE_BYTES: u64 = 256 * 1024 * 1024;
/// By its fixed path, never through `PATH`.
const TAR: &str = "/usr/bin/tar";
pub(crate) const INSTALL_CAP: Duration = Duration::from_secs(45 * 60);
const VERIFY_CAP: Duration = Duration::from_secs(90);
const TAR_LIST_CAP: Duration = Duration::from_secs(60);
const TAR_EXTRACT_CAP: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(50);
const LIST_MAX: u64 = 16 * 1024;

/// A pinned runtime release archive. In release builds only the compile-time constants below exist.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Asset {
    pub(crate) origin: String,
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) archive_bytes: u64,
    pub(crate) executable_bytes: u64,
    pub(crate) executable_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CompleteRecord {
    release_id: String,
    version: String,
    files: BTreeMap<String, u64>,
}

/// Which of the two known records a runtime folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Layout {
    /// The pinned single executable.
    Current,
    /// 1.4.1: `agy_acp_server.par`, started with its harness beside it.
    Legacy { harness: PathBuf },
}

impl CompleteRecord {
    /// The file a command names in this folder, when the record is one of the two known ones.
    fn command_name(&self) -> Option<&'static str> {
        let names: BTreeSet<&str> = self.files.keys().map(String::as_str).collect();
        let current = BTreeSet::from([EXECUTABLE]);
        let legacy = BTreeSet::from([LEGACY_SERVER, LEGACY_HARNESS]);
        match (self.release_id.as_str(), self.version.as_str()) {
            (RELEASE_ID, VERSION) if names == current => Some(EXECUTABLE),
            (PREV_RELEASE_ID, PREV_VERSION) if names == current => Some(EXECUTABLE),
            (LEGACY_VERSION, LEGACY_VERSION) if names == legacy => Some(LEGACY_SERVER),
            _ => None,
        }
    }
}

/// Optional test-only overrides (debug builds only via `NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST` or unit tests).
#[derive(Debug, Clone, Default)]
pub(crate) struct Options {
    pub(crate) free_bytes: Option<u64>,
    pub(crate) timeout: Option<Duration>,
    pub(crate) verify_timeout: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Installed,
    Cancelled,
    TimedOut,
    Failed(String),
}

pub(crate) trait Hooks: Send + Sync {
    fn cancelled(&self) -> bool;
    fn set_group(&self, group: Option<i32>);
    fn progress(&self, done: Option<u64>, total: Option<u64>, text: &str);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn pinned_asset() -> Option<Asset> {
    Some(Asset {
        origin: ORIGIN.into(),
        path: ARM64_PATH.into(),
        sha256: ARM64_SHA256.into(),
        archive_bytes: ARM64_ARCHIVE_BYTES,
        executable_bytes: ARM64_EXECUTABLE_BYTES,
        executable_sha256: ARM64_EXECUTABLE_SHA256.into(),
    })
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
fn pinned_asset() -> Option<Asset> {
    Some(Asset {
        origin: ORIGIN.into(),
        path: X64_PATH.into(),
        sha256: X64_SHA256.into(),
        archive_bytes: X64_ARCHIVE_BYTES,
        executable_bytes: X64_EXECUTABLE_BYTES,
        executable_sha256: X64_EXECUTABLE_SHA256.into(),
    })
}

pub(crate) fn asset_ready(asset: &Asset) -> bool {
    !asset.path.is_empty()
        && asset.archive_bytes > 0
        && asset.executable_bytes > 0
        && is_hex64(&asset.sha256)
        && is_hex64(&asset.executable_sha256)
}

fn version_supports_rules(version: &str) -> bool {
    let mut parts = version.split('.');
    let (Some(maj), Some(min), Some(pat)) = (
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
    ) else {
        return false;
    };
    (maj, min, pat) >= (1, 5, 30)
}

/// True only for a managed Antigravity runtime whose recorded version supports `--gemini-dir` rules (>= 1.5.30).
pub(crate) fn supports_own_auto(home: &Path, command: &str, path: &Path) -> bool {
    matches!(row_version(home, command, path), Some(Some(v)) if version_supports_rules(&v))
}

#[cfg(test)]
pub(crate) fn release_ids() -> (&'static str, &'static str, &'static str) {
    (RELEASE_ID, PREV_RELEASE_ID, PREV_VERSION)
}

#[cfg(not(all(
    target_os = "macos",
    any(target_arch = "aarch64", target_arch = "x86_64")
)))]
fn pinned_asset() -> Option<Asset> {
    None
}

#[cfg(debug_assertions)]
#[derive(Deserialize)]
struct TestConfig {
    #[serde(default)]
    unsupported: bool,
    asset: Option<Asset>,
    free_bytes: Option<u64>,
    timeout_ms: Option<u64>,
    verify_timeout_ms: Option<u64>,
}

/// Debug-build test seam: reads `NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST` JSON if set. Release builds always use `pinned_asset`.
fn configured() -> (Option<Asset>, Options) {
    #[cfg(debug_assertions)]
    if let Ok(raw) = std::env::var("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST")
        && let Ok(cfg) = serde_json::from_str::<TestConfig>(&raw)
    {
        let opts = Options {
            free_bytes: cfg.free_bytes,
            timeout: cfg.timeout_ms.map(Duration::from_millis),
            verify_timeout: cfg.verify_timeout_ms.map(Duration::from_millis),
        };
        if cfg.unsupported {
            return (None, opts);
        }
        return (cfg.asset.or_else(pinned_asset), opts);
    }
    (pinned_asset(), Options::default())
}

pub(crate) fn current_asset() -> Option<Asset> {
    configured().0
}

pub(crate) fn runtime_root(home: &Path) -> PathBuf {
    home.join("providers")
        .join(antigravity::NAME)
        .join("runtime")
}

/// The active runtime: the `antigravity` entry's command and its record's version, when that command is a valid
/// runtime folder's own command. `agents.toml` is the one pointer; nothing else marks a folder active.
pub(crate) fn installed_info(home: &Path) -> Option<(String, String)> {
    let entry = config::load(home)
        .ok()?
        .into_iter()
        .find(|e| e.name == antigravity::NAME)?;
    let (root, rel) = strip_runtime_root(home, &entry.command)?;
    let record = recorded_command(&root, &rel).ok()?;
    Some((entry.command, record.version))
}

/// The layout of `command` when its real file is the command of a folder with a known install record.
pub(crate) fn layout(command: &Path) -> Option<Layout> {
    let real = fs::canonicalize(command).ok()?;
    let dir = real.parent()?;
    let record = validate_dir(dir, None).ok()?;
    match record.command_name()? {
        name if real.file_name()? != name => None,
        EXECUTABLE => Some(Layout::Current),
        _ => Some(Layout::Legacy {
            harness: dir.join(LEGACY_HARNESS),
        }),
    }
}

/// The arguments the runtime starts with: its ACP server, keeping all its files under `gemini_dir`.
pub(crate) fn acp_args(gemini_dir: &Path) -> Vec<String> {
    vec![
        "acp".into(),
        "--gemini-dir".into(),
        gemini_dir.display().to_string(),
        "--app-data-dir".into(),
        "antigravity-acp".into(),
    ]
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Strips `<home>/providers/antigravity/runtime` from `command`, handling macOS `/var` -> `/private/var` aliasing.
fn strip_runtime_root(home: &Path, command: &str) -> Option<(PathBuf, PathBuf)> {
    let cmd = Path::new(command);
    let raw_root = runtime_root(home);
    if let Ok(rel) = cmd.strip_prefix(&raw_root) {
        return Some((raw_root, rel.to_path_buf()));
    }
    let canon_home = fs::canonicalize(home).ok()?;
    let canon_root = runtime_root(&canon_home);
    if let Ok(rel) = cmd.strip_prefix(&canon_root) {
        return Some((canon_root, rel.to_path_buf()));
    }
    if let Ok(canon_cmd) = fs::canonicalize(cmd)
        && let Ok(rel) = canon_cmd.strip_prefix(&canon_root)
    {
        return Some((canon_root, rel.to_path_buf()));
    }
    None
}

pub(crate) fn is_in_runtime(home: &Path, command: &str) -> bool {
    strip_runtime_root(home, command).is_some()
}

/// True when `entry` itself is Nunchiro's managed `antigravity` entry with canonical args and no custom env.
pub(crate) fn is_managed_entry(home: &Path, entry: &Entry) -> bool {
    if entry.name != antigravity::NAME
        || !entry.env.is_empty()
        || !is_in_runtime(home, &entry.command)
        || verify_command(home, &entry.command).is_err()
    {
        return false;
    }
    match layout(Path::new(&entry.command)) {
        Some(Layout::Legacy { .. }) => entry.args.is_empty(),
        Some(Layout::Current) => {
            let Ok(canon) = fs::canonicalize(home) else {
                return false;
            };
            let profile = canon
                .join("providers")
                .join(antigravity::NAME)
                .join("profile");
            entry.args == acp_args(&profile)
        }
        None => false,
    }
}

/// True when the active `antigravity` entry in `agents.toml` is Nunchiro's managed entry AND approved.
pub(crate) fn is_approved_managed_entry(home: &Path) -> bool {
    let Ok(view) = crate::approval::agent_status(home, antigravity::NAME) else {
        return false;
    };
    view.state == crate::approval::State::Approved
        && view.refused.is_none()
        && is_managed_entry(home, &view.entry)
}

/// Returns the recorded version when `command` (or its resolved `path`) is a managed Antigravity runtime, without
/// executing the binary (`Some(None)` if under runtime root but invalid; `None` for any other command).
pub(crate) fn row_version(home: &Path, command: &str, path: &Path) -> Option<Option<String>> {
    if let Some((root, rel)) = strip_runtime_root(home, command) {
        return Some(recorded_command(&root, &rel).ok().map(|r| r.version));
    }
    if let Ok(real) = fs::canonicalize(path)
        && let Some(dir) = real.parent()
        && let Ok(rec) = validate_dir(dir, None)
        && rec
            .command_name()
            .is_some_and(|n| real.file_name() == Some(n.as_ref()))
    {
        return Some(Some(rec.version));
    }
    None
}

/// Before every run of a command inside `providers/antigravity/runtime/`: verifies the exact layout,
/// `.install-complete.json` (one of the two known records), and regular-file sizes. Any other command is untouched.
// shortcut: sizes, not a hash, are checked at each start; hash at start if this folder becomes writable by other programs.
pub(crate) fn verify_command(home: &Path, command: &str) -> Result<(), String> {
    let Some((root, rel)) = strip_runtime_root(home, command) else {
        return Ok(());
    };
    recorded_command(&root, &rel)
        .map(drop)
        .map_err(|_| "reinstall the Antigravity runtime".to_string())
}

/// `rel` is `<hex64>/<name>` under the real folder `root`, the folder is valid and `name` is its record's command.
fn recorded_command(root: &Path, rel: &Path) -> Result<CompleteRecord, String> {
    let parts: Vec<_> = rel.components().collect();
    let [Component::Normal(hash), Component::Normal(bin)] = parts.as_slice() else {
        return Err("not a runtime command".into());
    };
    let hash = hash
        .to_str()
        .filter(|h| is_hex64(h))
        .ok_or("not a runtime folder")?;
    if !fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_dir()) {
        return Err("runtime root is not a folder".into());
    }
    let record = validate_dir(&root.join(hash), None)?;
    if record.command_name() != bin.to_str() {
        return Err("not the runtime's command".into());
    }
    Ok(record)
}

/// Validates a published runtime directory: real directory, one of the two known `.install-complete.json` records,
/// its regular executable files at their recorded sizes (and, with `asset`, the current pin at the pinned size).
fn validate_dir(dir: &Path, asset: Option<&Asset>) -> Result<CompleteRecord, String> {
    let dir_meta = fs::symlink_metadata(dir).map_err(|_| "missing runtime directory")?;
    if !dir_meta.file_type().is_dir() {
        return Err("runtime path is not a directory".into());
    }
    let rec_path = dir.join(COMPLETE_FILE);
    let rec_meta = fs::symlink_metadata(&rec_path).map_err(|_| "missing install record")?;
    if !rec_meta.file_type().is_file() || rec_meta.len() > 4096 {
        return Err("invalid install record".into());
    }
    let bytes = fs::read(&rec_path).map_err(|_| "unreadable install record")?;
    let record: CompleteRecord =
        serde_json::from_slice(&bytes).map_err(|_| "corrupt install record")?;
    if record.command_name().is_none() {
        return Err("install record mismatch".into());
    }
    if let Some(asset) = asset
        && (record.version != VERSION
            || record.files.get(EXECUTABLE) != Some(&asset.executable_bytes))
    {
        return Err("install record sizes mismatch".into());
    }
    for (name, &expected_len) in &record.files {
        let meta = fs::symlink_metadata(dir.join(name)).map_err(|_| "missing runtime file")?;
        if !meta.file_type().is_file()
            || meta.len() != expected_len
            || meta.permissions().mode() & 0o111 == 0
        {
            return Err("runtime file size or mode mismatch".into());
        }
    }
    Ok(record)
}

/// At core start, before any run is live: the staging a stopped install left, every runtime folder the entry
/// does not name, and any leftover per-seat profile folders under `<home>/antigravity-seats/`.
pub(crate) fn sweep_at_start(home: &Path) {
    sweep_staging(home);
    sweep_unused(home);
    antigravity::sweep_seat_profiles(home);
}

/// Sweeps stale `.install-*` staging directories inside `providers/antigravity/runtime/` without following symlinks.
fn sweep_staging(home: &Path) {
    let root = runtime_root(home);
    let Ok(meta) = fs::symlink_metadata(&root) else {
        return;
    };
    if !meta.file_type().is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(".install-") {
            continue;
        }
        let path = entry.path();
        let Ok(m) = fs::symlink_metadata(&path) else {
            continue;
        };
        if m.file_type().is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

/// The real commands of runs that are live now (a session, a check, a sign-in), one item per run.
static IN_USE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Held for as long as one run of `command` lives: `sweep_unused` keeps the folder it is in.
pub(crate) struct InUse(Option<PathBuf>);
impl InUse {
    /// True when this process runs Nunchiro's managed Antigravity runtime binary.
    pub(crate) fn is_managed(&self, home: &Path) -> bool {
        self.0
            .as_deref()
            .and_then(Path::to_str)
            .is_some_and(|cmd| is_in_runtime(home, cmd))
    }
}
impl Drop for InUse {
    fn drop(&mut self) {
        let Some(path) = self.0.take() else { return };
        if let Ok(mut all) = IN_USE.lock()
            && let Some(i) = all.iter().position(|p| *p == path)
        {
            all.swap_remove(i);
        }
    }
}

/// Marks a run of `command` live; a command that does not resolve marks nothing (nothing of it can be swept).
pub(crate) fn in_use(command: &Path) -> InUse {
    let real = fs::canonicalize(command).ok();
    if let (Some(path), Ok(mut all)) = (&real, IN_USE.lock()) {
        all.push(path.clone());
        return InUse(real);
    }
    InUse(None)
}

/// Removes each `runtime/<hex64>` folder that no `agents.toml` entry references and that holds no live run's command.
/// Fails closed when `agents.toml` cannot be loaded. Runs after an activation and at core start. A link is never
/// followed nor removed. `agents.toml` cannot change and no run can be marked live while it runs, so what it read
/// stays true until each removal.
fn sweep_unused(home: &Path) {
    let Ok(root) = fs::canonicalize(runtime_root(home)) else {
        return;
    };
    let (Ok(_write), Ok(live)) = (add::WRITE.lock(), IN_USE.lock()) else {
        return;
    };
    let Ok(all) = config::load(home) else {
        return;
    };
    let active: BTreeSet<std::ffi::OsString> = all
        .iter()
        .filter_map(|e| strip_runtime_root(home, &e.command))
        .filter_map(|(_, rel)| rel.components().next().map(|c| c.as_os_str().to_owned()))
        .collect();
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let path = root.join(&name);
        let unused = name.to_str().is_some_and(is_hex64)
            && !active.contains(name.as_os_str())
            && !live.iter().any(|p| p.starts_with(&path))
            && fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_dir());
        if unused && let Err(e) = fs::remove_dir_all(&path) {
            eprintln!("antigravity runtime cleanup: {e}");
        }
    }
}

/// Deletes `providers/antigravity/runtime/` while leaving `providers/antigravity/profile/` intact.
pub(crate) fn remove_runtime(home: &Path) -> Result<(), String> {
    let root = runtime_root(home);
    match fs::symlink_metadata(&root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not read Antigravity runtime folder: {e}")),
        Ok(meta) if meta.file_type().is_dir() => fs::remove_dir_all(&root)
            .map_err(|e| format!("could not remove Antigravity runtime: {e}")),
        Ok(_) => {
            fs::remove_file(&root).map_err(|e| format!("could not remove Antigravity runtime: {e}"))
        }
    }
}

fn free_bytes(path: &Path) -> Result<u64, String> {
    let mut target = path;
    while !target.exists() {
        target = target
            .parent()
            .ok_or_else(|| "cannot check free disk space".to_string())?;
    }
    let c = CString::new(target.as_os_str().as_bytes()).map_err(|_| "invalid home path")?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return Err("cannot check free disk space".into());
    }
    Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

fn required_free_bytes(asset: &Asset) -> u64 {
    asset
        .archive_bytes
        .saturating_add(asset.executable_bytes)
        .saturating_add(EXTRA_FREE_BYTES)
}

fn check_space(home: &Path, asset: &Asset, free_override: Option<u64>) -> Result<(), String> {
    let avail = match free_override {
        Some(v) => v,
        None => free_bytes(&runtime_root(home))?,
    };
    let need = required_free_bytes(asset);
    if avail < need {
        return Err("not enough free disk space to install the Antigravity runtime".into());
    }
    Ok(())
}

/// Pre-checks run synchronously before recording/spawning an install job: platform support and free space.
pub(crate) fn precheck(home: &Path) -> Result<Asset, String> {
    let (asset, opts) = configured();
    let asset = asset.ok_or("Antigravity runtime is not available for this platform")?;
    check_space(home, &asset, opts.free_bytes)?;
    Ok(asset)
}

/// Staging directory removed on every way out (success, error, cancel, timeout, panic).
struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ensure_runtime_dirs(home: &Path) -> Result<PathBuf, String> {
    let mut dir = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    for part in ["providers", antigravity::NAME, "runtime"] {
        dir.push(part);
        store::private_dir(&dir)?;
    }
    Ok(dir)
}

pub(crate) fn install(home: &Path, hooks: &dyn Hooks) -> Outcome {
    let (asset, opts) = configured();
    install_with(home, asset, opts, hooks)
}

pub(crate) fn install_with(
    home: &Path,
    asset: Option<Asset>,
    opts: Options,
    hooks: &dyn Hooks,
) -> Outcome {
    let Some(asset) = asset else {
        return Outcome::Failed("Antigravity runtime is not available for this platform".into());
    };
    if let Err(e) = check_space(home, &asset, opts.free_bytes) {
        return Outcome::Failed(e);
    }
    let timeout = opts
        .timeout
        .unwrap_or_else(|| signin::wait("NUNCHIRO_ANTIGRAVITY_INSTALL_TIMEOUT_MS", INSTALL_CAP));
    let Ok(client) = crate::themes_online::Client::new(&asset.origin, timeout) else {
        return Outcome::Failed("invalid Antigravity runtime source".into());
    };
    if !asset_ready(&asset) {
        return Outcome::Failed("invalid Antigravity runtime source".into());
    }
    let root = match ensure_runtime_dirs(home) {
        Ok(r) => r,
        Err(e) => return Outcome::Failed(e),
    };
    sweep_staging(home);
    let id = match store::new_id() {
        Ok(id) => id,
        Err(e) => return Outcome::Failed(e),
    };
    let staging_dir = root.join(format!(".install-{id}"));
    if let Err(e) = store::private_dir(&staging_dir) {
        return Outcome::Failed(e);
    }
    let _staging = Staging(staging_dir.clone());
    let started = Instant::now();
    let archive_path = staging_dir.join("download.tar.gz");
    match download(
        home,
        &client,
        &asset,
        &archive_path,
        started,
        timeout,
        hooks,
    ) {
        Outcome::Installed => {}
        other => return other,
    }
    hooks.progress(
        Some(asset.archive_bytes),
        Some(asset.archive_bytes),
        "Verifying download",
    );
    // One handle from here on: the bytes listed and extracted are the bytes whose size and hash were checked.
    let archive = match open_verified(&archive_path, &asset, hooks) {
        Ok(file) => file,
        Err(other) => return other,
    };
    let _ = fs::remove_file(&archive_path);
    hooks.progress(None, None, "Extracting runtime");
    let extract_dir = staging_dir.join("runtime");
    let deadline = (started, timeout);
    match extract(home, &archive, &extract_dir, &asset, deadline, hooks) {
        Outcome::Installed => {}
        other => return other,
    }
    hooks.progress(None, None, "Verifying runtime");
    let verify_cap = opts
        .verify_timeout
        .unwrap_or(VERIFY_CAP)
        .min(timeout.saturating_sub(started.elapsed()));
    match verify_runtime(home, &extract_dir, verify_cap, hooks) {
        Outcome::Installed => {}
        other => return other,
    }
    match publish_and_activate(home, &root, &staging_dir, &extract_dir, &asset) {
        Ok(()) => Outcome::Installed,
        Err(e) => Outcome::Failed(e),
    }
}

fn download(
    home: &Path,
    client: &crate::themes_online::Client,
    asset: &Asset,
    archive_path: &Path,
    started: Instant,
    timeout: Duration,
    hooks: &dyn Hooks,
) -> Outcome {
    let Ok(mut child) = client.spawn_download(&asset.path, asset.archive_bytes, archive_path)
    else {
        return Outcome::Failed("could not run curl".into());
    };
    let mut stderr = child.stderr.take().expect("piped stderr");
    let (etx, erx) = mpsc::channel();
    thread::spawn(move || {
        let mut s = String::new();
        let _ = (&mut stderr).take(4096).read_to_string(&mut s);
        let _ = etx.send(s);
    });
    let group = child.id() as i32;
    let record = signin::record(home, group);
    hooks.set_group(Some(group));
    hooks.progress(
        Some(0),
        Some(asset.archive_bytes),
        "Downloading Antigravity runtime",
    );
    let outcome = watch_download(
        &mut child,
        archive_path,
        asset.archive_bytes,
        started,
        timeout,
        hooks,
        &erx,
    );
    hooks.set_group(None);
    if let Some(rec) = record {
        rec.remove();
    }
    outcome
}

fn kill_and_reap(child: &mut Child, hooks: &dyn Hooks) {
    unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
    hooks.set_group(None);
    let _ = child.wait();
}

fn watch_download(
    child: &mut Child,
    archive_path: &Path,
    expected: u64,
    started: Instant,
    timeout: Duration,
    hooks: &dyn Hooks,
    erx: &mpsc::Receiver<String>,
) -> Outcome {
    loop {
        let done = fs::symlink_metadata(archive_path)
            .map(|m| m.len())
            .unwrap_or(0);
        if done > expected {
            kill_and_reap(child, hooks);
            return Outcome::Failed(
                "the Antigravity runtime download exceeded the expected size".into(),
            );
        }
        hooks.progress(
            Some(done),
            Some(expected),
            "Downloading Antigravity runtime",
        );
        if hooks.cancelled() {
            kill_and_reap(child, hooks);
            return Outcome::Cancelled;
        }
        if started.elapsed() >= timeout {
            kill_and_reap(child, hooks);
            return Outcome::TimedOut;
        }
        if signin::exited(child) {
            hooks.set_group(None);
            let exit = child.wait().ok().and_then(|s| s.code());
            let stderr = erx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
            let status = stderr
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("status="))
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(0);
            return match exit {
                Some(0) if status == 200 => Outcome::Installed,
                Some(28) => Outcome::TimedOut,
                Some(63) => Outcome::Failed(
                    "the Antigravity runtime download exceeded the expected size".into(),
                ),
                _ if (300..=399).contains(&status) => {
                    Outcome::Failed("the Antigravity runtime server returned a redirect".into())
                }
                _ => Outcome::Failed("could not download the Antigravity runtime".into()),
            };
        }
        thread::sleep(POLL);
    }
}

/// Hex SHA-256 of all `file` holds, read from its start through this handle.
fn sha256_of(file: &mut File, hooks: &dyn Hooks) -> Result<String, Outcome> {
    let unreadable = || Outcome::Failed("could not read the Antigravity runtime download".into());
    file.rewind().map_err(|_| unreadable())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if hooks.cancelled() {
            return Err(Outcome::Cancelled);
        }
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return Err(unreadable()),
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Opens the download without following a link, then checks its size and SHA-256 through that one handle.
fn open_verified(path: &Path, asset: &Asset, hooks: &dyn Hooks) -> Result<File, Outcome> {
    let failed = |m: &str| Outcome::Failed(m.into());
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| failed("could not read the downloaded Antigravity archive"))?;
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == asset.archive_bytes)
    {
        return Err(failed("the Antigravity runtime archive size did not match"));
    }
    if sha256_of(&mut file, hooks)? != asset.sha256 {
        return Err(failed(
            "the Antigravity runtime archive checksum did not match",
        ));
    }
    Ok(file)
}

/// One run of `/usr/bin/tar` that reads the verified archive on its stdin. Its stdout when it exits 0 (more than
/// `LIST_MAX` bytes is an error); a cancel or `cap` ends its group.
fn tar(
    home: &Path,
    archive: &File,
    args: &[&std::ffi::OsStr],
    cap: Duration,
    hooks: &dyn Hooks,
) -> Result<Vec<u8>, Outcome> {
    let failed = || Outcome::Failed("could not read the Antigravity runtime archive".into());
    let mut input = archive.try_clone().map_err(|_| failed())?;
    input.rewind().map_err(|_| failed())?;
    let mut cmd = crate::process::command(TAR);
    cmd.args(args)
        .env_clear()
        .stdin(Stdio::from(input))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = cmd.spawn().map_err(|_| failed())?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(LIST_MAX + 1).read_to_end(&mut buf);
        let _ = std::io::copy(&mut stdout, &mut std::io::sink()); // never let tar block on a full pipe
        let _ = tx.send(buf);
    });
    let group = child.id() as i32;
    let record = signin::record(home, group);
    hooks.set_group(Some(group));
    let began = Instant::now();
    let ended = loop {
        if hooks.cancelled() {
            kill_and_reap(&mut child, hooks);
            break Err(Outcome::Cancelled);
        }
        if began.elapsed() >= cap {
            kill_and_reap(&mut child, hooks);
            break Err(Outcome::TimedOut);
        }
        if signin::exited(&child) {
            hooks.set_group(None);
            let ok = child.wait().ok().is_some_and(|s| s.success());
            break if ok { Ok(()) } else { Err(failed()) };
        }
        thread::sleep(POLL);
    };
    hooks.set_group(None);
    if let Some(rec) = record {
        rec.remove();
    }
    ended?;
    let out = rx
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| failed())?;
    if out.len() as u64 > LIST_MAX {
        return Err(failed());
    }
    Ok(out)
}

/// bsdtar's verbose listing names exactly one member: a regular file `antigravity` of `size` bytes. A link (`l`, `h`),
/// a folder, a path with `/` or `..`, a name with a space, or a second line is refused.
fn one_member(listing: &str, size: u64) -> Result<(), String> {
    let unexpected = || "the Antigravity runtime archive has unexpected contents".to_string();
    let mut lines = listing.lines().filter(|l| !l.is_empty());
    let (Some(line), None) = (lines.next(), lines.next()) else {
        return Err(unexpected());
    };
    // mode, links, owner, group, size, month, day, time or year, name
    let fields: Vec<&str> = line.split_whitespace().collect();
    match fields.as_slice() {
        [mode, _, _, _, bytes, _, _, _, name]
            if mode.starts_with('-')
                && *name == EXECUTABLE
                && line.ends_with(&format!(" {EXECUTABLE}"))
                && bytes.parse::<u64>() == Ok(size) =>
        {
            Ok(())
        }
        _ => Err(unexpected()),
    }
}

// shortcut: the system tar reads an archive whose bytes are already pinned; move to an in-process reader if another platform is added.
/// Lists the verified archive, needs exactly its one member, extracts only that member into the empty `extract_dir`,
/// then checks the file it left: the one regular file of the pinned size and SHA-256.
fn extract(
    home: &Path,
    archive: &File,
    extract_dir: &Path,
    asset: &Asset,
    (started, timeout): (Instant, Duration),
    hooks: &dyn Hooks,
) -> Outcome {
    let left = || timeout.saturating_sub(started.elapsed());
    let os = std::ffi::OsStr::new;
    let listing = match tar(
        home,
        archive,
        &[os("-tvzf"), os("-")],
        TAR_LIST_CAP.min(left()),
        hooks,
    ) {
        Ok(out) => String::from_utf8(out).unwrap_or_default(),
        Err(outcome) => return outcome,
    };
    if let Err(e) = one_member(&listing, asset.executable_bytes) {
        return Outcome::Failed(e);
    }
    if let Err(e) = store::private_dir(extract_dir) {
        return Outcome::Failed(e);
    }
    let args = [
        os("-xzf"),
        os("-"),
        os("-C"),
        extract_dir.as_os_str(),
        os("-k"),
        os("--no-same-owner"),
        os("--no-same-permissions"),
        os("--no-xattrs"),
        os("--no-acls"),
        os("--no-fflags"),
        os(EXECUTABLE),
    ];
    if let Err(outcome) = tar(home, archive, &args, TAR_EXTRACT_CAP.min(left()), hooks) {
        return outcome;
    }
    check_extracted(extract_dir, asset, hooks)
}

/// The extracted folder holds only the executable: a regular file (never followed) of the pinned size and SHA-256.
fn check_extracted(dir: &Path, asset: &Asset, hooks: &dyn Hooks) -> Outcome {
    let unexpected = || Outcome::Failed("the extracted Antigravity runtime did not match".into());
    let names: Vec<_> = match fs::read_dir(dir) {
        Ok(entries) => entries.flatten().map(|e| e.file_name()).collect(),
        Err(_) => return unexpected(),
    };
    if names != [EXECUTABLE] {
        return unexpected();
    }
    let Ok(mut file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(EXECUTABLE))
    else {
        return unexpected();
    };
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() == asset.executable_bytes)
    {
        return unexpected();
    }
    match sha256_of(&mut file, hooks) {
        Ok(digest) if digest == asset.executable_sha256 => {}
        Ok(_) => return unexpected(),
        Err(outcome) => return outcome,
    }
    if file
        .set_permissions(fs::Permissions::from_mode(0o755))
        .is_err()
    {
        return Outcome::Failed("could not mark the Antigravity runtime executable".into());
    }
    Outcome::Installed
}

fn verify_runtime(home: &Path, dir: &Path, cap: Duration, hooks: &dyn Hooks) -> Outcome {
    let server = dir.join(EXECUTABLE);
    let Ok(folder) = probe::folder(home) else {
        return Outcome::Failed("could not create verification folder".into());
    };
    let gem = folder.0.join("gemini-home");
    if let Err(e) = store::private_dir(&gem) {
        return Outcome::Failed(e);
    }
    let Ok(env) = antigravity::runtime_env(&Layout::Current, &gem, None) else {
        return Outcome::Failed("could not build runtime environment".into());
    };
    let entry = Entry {
        name: antigravity::NAME.into(),
        command: server.display().to_string(),
        args: acp_args(&gem),
        env: vec![],
        display: None,
    };
    let Ok(mut run) = probe::run_with(&entry, &server, &folder, env, None) else {
        return Outcome::Failed("the downloaded Antigravity runtime could not start".into());
    };
    let record = signin::record(home, run.pid());
    hooks.set_group(Some(run.pid()));
    let result = verify_handshake(&mut run, cap, hooks);
    hooks.set_group(None);
    drop(run);
    if let Some(rec) = record {
        rec.remove();
    }
    result
}

fn verify_handshake(run: &mut probe::Run, cap: Duration, hooks: &dyn Hooks) -> Outcome {
    if run.send(probe::initialize(json!({}))).is_err() {
        return Outcome::Failed("the downloaded Antigravity runtime failed verification".into());
    }
    let started = Instant::now();
    loop {
        if hooks.cancelled() {
            return Outcome::Cancelled;
        }
        let Some(left) = cap.checked_sub(started.elapsed()) else {
            return Outcome::TimedOut;
        };
        let msg = match run.messages.recv_timeout(left.min(POLL)) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Outcome::Failed("the downloaded Antigravity runtime exited early".into());
            }
        };
        if msg.get("method").is_some() || msg["id"].as_u64() != Some(0) {
            continue;
        }
        return if valid_init_reply(&msg) {
            Outcome::Installed
        } else {
            Outcome::Failed("the downloaded Antigravity runtime failed verification".into())
        };
    }
}

fn valid_init_reply(msg: &Value) -> bool {
    if msg.get("error").is_some_and(|e| !e.is_null()) {
        return false;
    }
    let res = &msg["result"];
    res["protocolVersion"].as_u64() == Some(super::client::PROTOCOL)
        && res["agentInfo"]["name"].as_str() == Some(AGENT_NAME)
        && res["agentInfo"]["version"].as_str() == Some(VERSION)
        && probe::can_logout(&res["agentCapabilities"])
        && probe::auth_methods(&res["authMethods"])
            .iter()
            .any(|m| m.id == antigravity::OAUTH)
}

fn publish_dir(
    staging_dir: &Path,
    extract_dir: &Path,
    target: &Path,
    asset: &Asset,
) -> Result<(), String> {
    if fs::symlink_metadata(target).is_ok() {
        if validate_dir(target, Some(asset)).is_ok() {
            return Ok(());
        }
        // Damaged existing folder: park it inside staging_dir so `Staging::drop` removes it, then
        // publish the verified folder. If the second rename fails, `target` is absent and the next
        // install pass publishes cleanly from scratch.
        let displaced = staging_dir.join("replaced-damaged");
        fs::rename(target, &displaced)
            .map_err(|e| format!("could not publish Antigravity runtime: {e}"))?;
        return fs::rename(extract_dir, target)
            .map_err(|e| format!("could not publish Antigravity runtime: {e}"));
    }
    if let Err(e) = fs::rename(extract_dir, target) {
        if validate_dir(target, Some(asset)).is_ok() {
            return Ok(());
        }
        return Err(format!("could not publish Antigravity runtime: {e}"));
    }
    Ok(())
}

fn publish_and_activate(
    home: &Path,
    root: &Path,
    staging_dir: &Path,
    extract_dir: &Path,
    asset: &Asset,
) -> Result<(), String> {
    let record = CompleteRecord {
        release_id: RELEASE_ID.into(),
        version: VERSION.into(),
        files: BTreeMap::from([(EXECUTABLE.into(), asset.executable_bytes)]),
    };
    let bytes = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
    let rec_path = extract_dir.join(COMPLETE_FILE);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&rec_path)
        .map_err(|e| format!("could not write Antigravity install record: {e}"))?;
    f.write_all(&bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("could not write Antigravity install record: {e}"))?;
    drop(f);

    let target = root.join(&asset.sha256);
    publish_dir(staging_dir, extract_dir, &target, asset)?;
    // `target` is now published and immutable; if `add::activate_managed` below fails, the previous `agents.toml`
    // stays untouched (atomic write), and the next install pass validates and reuses `target` without
    // overwriting it before retrying activation.
    let display = config::load(home).ok().and_then(|all| {
        all.into_iter()
            .find(|e| e.name == antigravity::NAME)
            .and_then(|e| e.display)
    });
    let canon = fs::canonicalize(home).map_err(|e| e.to_string())?;
    let entry = Entry {
        name: antigravity::NAME.into(),
        command: target.join(EXECUTABLE).display().to_string(),
        args: acp_args(&antigravity::profile(&canon)?),
        env: vec![],
        display,
    };
    // The one atomic flip: `agents.toml` now names the new folder, approved because the owner asked for this install
    // and its bytes matched the pin. The folder it named before goes next.
    add::activate_managed(home, entry)?;
    sweep_unused(home);
    Ok(())
}

#[cfg(test)]
#[path = "antigravity_runtime_tests.rs"]
mod tests;
