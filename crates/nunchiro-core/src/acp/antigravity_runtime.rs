//! Managed Antigravity ACP runtime (1.4.1): pinned download, streamed SHA-256 and size verification,
//! confined `initialize` probe, atomic publish under `<home>/providers/antigravity/runtime/<sha256>/`,
//! pre-run integrity checks, and runtime cleanup on entry removal.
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
    io::{Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Component, Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(crate) const VERSION: &str = "1.4.1";
const RELEASE_ID: &str = "1.4.1";
const AGENT_NAME: &str = "antigravity-acp";
const SERVER_NAME: &str = "agy_acp_server.par";
const HARNESS_NAME: &str = "localharness_external";
const COMPLETE_FILE: &str = ".install-complete.json";
const ORIGIN: &str = "https://dl.google.com/agy-extensions/releases/macos/";
const EXTRA_FREE_BYTES: u64 = 256 * 1024 * 1024;
const UNZIP: &str = "/usr/bin/unzip";
pub(crate) const INSTALL_CAP: Duration = Duration::from_secs(45 * 60);
const VERIFY_CAP: Duration = Duration::from_secs(90);
const UNZIP_LIST_CAP: Duration = Duration::from_secs(60);
const UNZIP_EXTRACT_CAP: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(50);
const LIST_MAX: u64 = 16 * 1024;

/// A pinned runtime release archive. In release builds only the compile-time constants below exist.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Asset {
    pub(crate) origin: String,
    pub(crate) path: String,
    pub(crate) sha256: String,
    pub(crate) archive_bytes: u64,
    pub(crate) server_bytes: u64,
    pub(crate) harness_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CompleteRecord {
    release_id: String,
    version: String,
    files: BTreeMap<String, u64>,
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
        path: "agy-acp-server-1.4.1-darwin-arm64.zip".into(),
        sha256: "f9bdd68291ae78c38d2141e63bc86b84e6cc7b9f60f71652c68435a7943deb17".into(),
        archive_bytes: 112_737_434,
        server_bytes: 280_996_576,
        harness_bytes: 120_246_928,
    })
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
fn pinned_asset() -> Option<Asset> {
    Some(Asset {
        origin: ORIGIN.into(),
        path: "agy-acp-server-1.4.1-darwin-x86_64.zip".into(),
        sha256: "27e31f096874704f14167b07ef9e84cc77134615ee41d024f7b1c957add85307".into(),
        archive_bytes: 118_349_036,
        server_bytes: 285_186_624,
        harness_bytes: 124_910_048,
    })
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

/// The installed managed runtime's `.par` path and version when the pinned release is valid on disk.
pub(crate) fn installed_info(home: &Path) -> Option<(String, String)> {
    installed_info_for(home, current_asset().as_ref())
}

fn installed_info_for(home: &Path, asset: Option<&Asset>) -> Option<(String, String)> {
    let asset = asset?;
    let canon = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let dir = runtime_root(&canon).join(&asset.sha256);
    let record = validate_dir(&dir, Some(asset)).ok()?;
    Some((dir.join(SERVER_NAME).display().to_string(), record.version))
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

/// Before every run of a command inside `providers/antigravity/runtime/`: verifies the exact layout,
/// `.install-complete.json`, and regular-file sizes. Any other command is untouched.
// shortcut: sizes, not a hash, are checked at each start; hash at start if this folder becomes writable by other programs.
pub(crate) fn verify_command(home: &Path, command: &str) -> Result<(), String> {
    let Some((root, rel)) = strip_runtime_root(home, command) else {
        return Ok(());
    };
    let refuse = || "reinstall the Antigravity runtime".to_string();
    let parts: Vec<_> = rel.components().collect();
    let [Component::Normal(hash), Component::Normal(bin)] = parts.as_slice() else {
        return Err(refuse());
    };
    let hash_str = hash.to_str().ok_or_else(refuse)?;
    if !is_hex64(hash_str) || *bin != SERVER_NAME {
        return Err(refuse());
    }
    let root_meta = fs::symlink_metadata(&root).map_err(|_| refuse())?;
    if !root_meta.file_type().is_dir() {
        return Err(refuse());
    }
    validate_dir(&root.join(hash_str), None).map_err(|_| refuse())?;
    Ok(())
}

/// Validates a published runtime directory: real directory, valid `.install-complete.json`, exact two regular
/// executable files matching recorded (and, if given, pinned) sizes.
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
    let expected_names: BTreeSet<&str> = [SERVER_NAME, HARNESS_NAME].into_iter().collect();
    let got_names: BTreeSet<&str> = record.files.keys().map(String::as_str).collect();
    if record.release_id != RELEASE_ID || record.version != VERSION || got_names != expected_names {
        return Err("install record mismatch".into());
    }
    if let Some(asset) = asset
        && (record.files.get(SERVER_NAME) != Some(&asset.server_bytes)
            || record.files.get(HARNESS_NAME) != Some(&asset.harness_bytes))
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

/// Sweeps stale `.install-*` staging directories inside `providers/antigravity/runtime/` without following symlinks.
pub(crate) fn sweep_staging(home: &Path) {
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
        .saturating_add(asset.server_bytes)
        .saturating_add(asset.harness_bytes)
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
    if !is_hex64(&asset.sha256) {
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
    let zip_path = staging_dir.join("download.zip");
    match download(home, &client, &asset, &zip_path, started, timeout, hooks) {
        Outcome::Installed => {}
        other => return other,
    }
    hooks.progress(
        Some(asset.archive_bytes),
        Some(asset.archive_bytes),
        "Verifying download",
    );
    match verify_archive(&zip_path, &asset, hooks) {
        Outcome::Installed => {}
        other => return other,
    }
    hooks.progress(None, None, "Extracting runtime");
    let extract_dir = staging_dir.join("runtime");
    match extract(
        home,
        &zip_path,
        &extract_dir,
        &asset,
        started,
        timeout,
        hooks,
    ) {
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
    zip_path: &Path,
    started: Instant,
    timeout: Duration,
    hooks: &dyn Hooks,
) -> Outcome {
    let Ok(mut child) = client.spawn_download(&asset.path, asset.archive_bytes, zip_path) else {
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
        zip_path,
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
    zip_path: &Path,
    expected: u64,
    started: Instant,
    timeout: Duration,
    hooks: &dyn Hooks,
    erx: &mpsc::Receiver<String>,
) -> Outcome {
    loop {
        let done = fs::symlink_metadata(zip_path).map(|m| m.len()).unwrap_or(0);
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

fn verify_archive(zip_path: &Path, asset: &Asset, hooks: &dyn Hooks) -> Outcome {
    let Ok(meta) = fs::symlink_metadata(zip_path) else {
        return Outcome::Failed("downloaded Antigravity archive is missing".into());
    };
    if !meta.file_type().is_file() || meta.len() != asset.archive_bytes {
        return Outcome::Failed("the Antigravity runtime archive size did not match".into());
    }
    let Ok(mut file) = File::open(zip_path) else {
        return Outcome::Failed("could not read downloaded Antigravity archive".into());
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        if hooks.cancelled() {
            return Outcome::Cancelled;
        }
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => {
                return Outcome::Failed("could not hash downloaded Antigravity archive".into());
            }
        }
    }
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != asset.sha256 {
        return Outcome::Failed("the Antigravity runtime archive checksum did not match".into());
    }
    Outcome::Installed
}

// shortcut: the system unzip reads an archive whose bytes are already pinned; move to a zip reader in-process if another platform is added.
fn extract(
    home: &Path,
    zip_path: &Path,
    extract_dir: &Path,
    asset: &Asset,
    started: Instant,
    timeout: Duration,
    hooks: &dyn Hooks,
) -> Outcome {
    if let Err(e) = check_zip_members(zip_path) {
        return Outcome::Failed(e);
    }
    if let Err(e) = store::private_dir(extract_dir) {
        return Outcome::Failed(e);
    }
    let cap = UNZIP_EXTRACT_CAP.min(timeout.saturating_sub(started.elapsed()));
    let mut cmd = crate::process::command(UNZIP);
    cmd.args(["-j", "-n", "-q"])
        .arg(zip_path)
        .args([SERVER_NAME, HARNESS_NAME])
        .arg("-d")
        .arg(extract_dir)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let Ok(mut child) = cmd.spawn() else {
        return Outcome::Failed("could not run unzip".into());
    };
    let group = child.id() as i32;
    let record = signin::record(home, group);
    hooks.set_group(Some(group));
    let extract_started = Instant::now();
    let extracted = loop {
        if hooks.cancelled() {
            kill_and_reap(&mut child, hooks);
            break Outcome::Cancelled;
        }
        if extract_started.elapsed() >= cap {
            kill_and_reap(&mut child, hooks);
            break Outcome::TimedOut;
        }
        if signin::exited(&child) {
            hooks.set_group(None);
            let ok = child.wait().ok().is_some_and(|s| s.success());
            break if ok {
                Outcome::Installed
            } else {
                Outcome::Failed("could not extract the Antigravity runtime archive".into())
            };
        }
        thread::sleep(POLL);
    };
    hooks.set_group(None);
    if let Some(rec) = record {
        rec.remove();
    }
    if extracted != Outcome::Installed {
        return extracted;
    }
    if let Err(e) = check_extracted_files(extract_dir, asset) {
        return Outcome::Failed(e);
    }
    let _ = fs::remove_file(zip_path);
    Outcome::Installed
}

fn check_zip_members(zip_path: &Path) -> Result<(), String> {
    let mut cmd = crate::process::command(UNZIP);
    cmd.arg("-Z1")
        .arg(zip_path)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|_| "could not inspect the Antigravity runtime archive")?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(LIST_MAX + 1).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let started = Instant::now();
    while !signin::exited(&child) {
        if started.elapsed() >= UNZIP_LIST_CAP {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timed out inspecting the Antigravity runtime archive".into());
        }
        thread::sleep(POLL);
    }
    let status = child
        .wait()
        .map_err(|_| "could not inspect the Antigravity runtime archive")?;
    let bytes = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    if !status.success() || bytes.len() as u64 > LIST_MAX {
        return Err("the Antigravity runtime archive has unexpected contents".into());
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| "the Antigravity runtime archive has unexpected contents")?;
    let lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();
    let set: BTreeSet<&str> = lines.iter().copied().collect();
    let expected: BTreeSet<&str> = [SERVER_NAME, HARNESS_NAME].into_iter().collect();
    if lines.len() != 2 || set != expected {
        return Err("the Antigravity runtime archive has unexpected contents".into());
    }
    Ok(())
}

fn check_extracted_files(dir: &Path, asset: &Asset) -> Result<(), String> {
    let expected = BTreeMap::from([
        (SERVER_NAME, asset.server_bytes),
        (HARNESS_NAME, asset.harness_bytes),
    ]);
    let mut seen = BTreeSet::new();
    for entry in fs::read_dir(dir).map_err(|_| "could not read extracted runtime folder")? {
        let entry = entry.map_err(|_| "could not read extracted runtime folder")?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or("the Antigravity runtime archive has unexpected contents")?;
        let Some(&want_size) = expected.get(name) else {
            return Err("the Antigravity runtime archive has unexpected contents".into());
        };
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|_| "the Antigravity runtime archive has unexpected contents")?;
        if !meta.file_type().is_file() || meta.len() != want_size {
            return Err("the extracted Antigravity runtime files did not match".into());
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .map_err(|_| "could not mark the Antigravity runtime executable")?;
        seen.insert(name.to_string());
    }
    if seen.len() != expected.len() {
        return Err("the extracted Antigravity runtime files did not match".into());
    }
    Ok(())
}

fn verify_runtime(home: &Path, dir: &Path, cap: Duration, hooks: &dyn Hooks) -> Outcome {
    let server = dir.join(SERVER_NAME);
    let harness = dir.join(HARNESS_NAME);
    let Ok(folder) = probe::folder(home) else {
        return Outcome::Failed("could not create verification folder".into());
    };
    let gem = folder.0.join("gemini-home");
    if let Err(e) = store::private_dir(&gem) {
        return Outcome::Failed(e);
    }
    let Ok(env) = antigravity::runtime_env(&harness, &gem, None) else {
        return Outcome::Failed("could not build runtime environment".into());
    };
    let entry = Entry {
        name: antigravity::NAME.into(),
        command: server.display().to_string(),
        args: vec![],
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
        files: BTreeMap::from([
            (SERVER_NAME.into(), asset.server_bytes),
            (HARNESS_NAME.into(), asset.harness_bytes),
        ]),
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
    // `target` is now published and immutable; if `add::add` below fails, the previous `agents.toml`
    // stays untouched (atomic write), and the next install pass validates and reuses `target` without
    // overwriting it before retrying activation.
    let display = config::load(home).ok().and_then(|all| {
        all.into_iter()
            .find(|e| e.name == antigravity::NAME)
            .and_then(|e| e.display)
    });
    let entry = Entry {
        name: antigravity::NAME.into(),
        command: target.join(SERVER_NAME).display().to_string(),
        args: vec![],
        env: vec![],
        display,
    };
    add::add(home, entry)?;
    Ok(())
}

#[cfg(test)]
#[path = "antigravity_runtime_tests.rs"]
mod tests;
