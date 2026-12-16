//! Staged non-nested sibling bundle staging and LaunchServices launch for `Nunchiro Hands.app`.
//!
//! On macOS 27+, launching a helper `.app` in-place inside `Nunchiro.app/Contents/Helpers/`
//! causes `tccd` to walk up the enclosing `.app` path and attribute TCC to the outer app.
//! Atomically staging the inside-out-signed helper outside the enclosing `.app` (into
//! `~/Library/Application Support/Nunchiro/Nunchiro Hands.app`) and launching via LaunchServices
//! (`/usr/bin/open -g -j -a <staged>`) keeps TCC grants strictly isolated to `Nunchiro Hands.app`.
use super::Channel;
use super::peer_sig::{self, HelperIdentityPolicy};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const BUNDLE_MAX_ENTRIES: u64 = 4096;
const BUNDLE_MAX_BYTES: u64 = 256 << 20;
const ATTACH_WAIT: Duration = Duration::from_secs(5);

/// Returns the non-nested sibling staging path outside `Nunchiro.app` for `channel`.
pub fn staged_path(user_home: &Path, channel: Channel) -> PathBuf {
    let dir_name = match channel {
        Channel::Dev | Channel::Release => "Nunchiro",
        Channel::Rc => "Nunchiro RC",
    };
    user_home
        .join("Library")
        .join("Application Support")
        .join(dir_name)
        .join("Nunchiro Hands.app")
}

/// Fixed-argv LaunchServices headless launch command (`/usr/bin/open -g -j -a <staged>`).
///
/// Passes NO `--home` argument: `Nunchiro Hands.app` derives its channel-pinned home strictly
/// from `Bundle.main.bundleIdentifier`. Never uses `posix_spawn`, `responsibility_spawnattrs_setdisclaim`,
/// or `SMAppService`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub program: String,
    pub args: Vec<String>,
}

pub fn build_headless_launch_command(staged_bundle: &Path) -> LaunchCommand {
    LaunchCommand {
        program: "/usr/bin/open".into(),
        args: vec![
            "-g".into(),
            "-j".into(),
            "-a".into(),
            staged_bundle.to_string_lossy().into_owned(),
        ],
    }
}

pub type CopyBundleFn = Box<dyn Fn(&Path, &Path) -> Result<(), String>>;
pub type VerifyBundleFn = Box<dyn Fn(&Path) -> Result<(), String>>;

/// Injectable copy + codesign verification hooks for deterministic testing.
pub struct StageOps {
    pub copy: CopyBundleFn,
    pub verify: VerifyBundleFn,
}

impl StageOps {
    pub fn system_for_policy(policy: &HelperIdentityPolicy) -> Result<Self, String> {
        let req = peer_sig::designated_requirement_for(policy)?;
        Ok(Self {
            copy: Box::new(ditto_copy),
            verify: Box::new(move |bundle| codesign_verify_strict(bundle, &req)),
        })
    }

    pub fn system() -> Result<Self, String> {
        let policy = peer_sig::default_policy_for_current_core();
        Self::system_for_policy(&policy)
    }
}

fn ditto_copy(src: &Path, dst: &Path) -> Result<(), String> {
    let out = crate::process::command("/usr/bin/ditto")
        .arg(src)
        .arg(dst)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .map_err(|e| format!("ditto launch failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ditto failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn codesign_verify_strict(bundle: &Path, pinned_requirement: &str) -> Result<(), String> {
    let req_arg = format!("={pinned_requirement}");
    let out = crate::process::command("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "-R", &req_arg])
        .arg(bundle)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .output()
        .map_err(|e| format!("codesign verify launch failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "codesign --verify --deep --strict failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn reject_symlink(path: &Path) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(format!("refused: {} is a symlink", path.display()));
    }
    Ok(())
}

fn reject_ancestor_symlinks(path: &Path) -> Result<(), String> {
    let mut cur = PathBuf::new();
    for comp in path.components() {
        cur.push(comp);
        if cur.as_os_str() == "/" {
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return Err(format!("refused: {} is a symlink", cur.display()));
        }
    }
    Ok(())
}

fn ensure_private_parent(parent: &Path) -> Result<(), String> {
    reject_ancestor_symlinks(parent)?;
    fs::create_dir_all(parent).map_err(|e| format!("create staging parent: {e}"))?;
    reject_ancestor_symlinks(parent)?;
    let meta = fs::symlink_metadata(parent).map_err(|e| format!("create staging parent: {e}"))?;
    if !meta.file_type().is_dir() {
        return Err(format!("refused: {} is a symlink", parent.display()));
    }
    let my_uid = unsafe { libc::geteuid() };
    if meta.uid() != my_uid {
        return Err(format!(
            "create staging parent: {} is not owned by current user",
            parent.display()
        ));
    }
    fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("create staging parent: {e}"))?;
    Ok(())
}

/// Walks a bundle tree ensuring directories and regular files ONLY (zero symlinks or special
/// nodes), bounded by entry count and byte size (matching `update.rs::walk`).
fn walk_bundle_no_links(root: &Path) -> Result<(), String> {
    let (mut entries, mut bytes) = (0u64, 0u64);
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            entries += 1;
            if entries > BUNDLE_MAX_ENTRIES {
                return Err(format!("refused: {} exceeds entry limit", root.display()));
            }
            let path = entry.map_err(|e| e.to_string())?.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            let kind = meta.file_type();
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() {
                bytes = bytes.saturating_add(meta.len());
                if bytes > BUNDLE_MAX_BYTES {
                    return Err(format!("refused: {} exceeds size limit", root.display()));
                }
            } else {
                return Err(format!("refused: {} is a symlink", path.display()));
            }
        }
    }
    Ok(())
}

/// Safely removes `path` whether it is a directory, regular file, or symlink (never fails ENOTDIR).
fn remove_path_safely(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_dir() {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }
}

/// Atomically stages `src_bundle` into `dest_bundle` using a sibling temp directory + verification.
pub fn stage_bundle_with(
    src_bundle: &Path,
    dest_bundle: &Path,
    ops: &StageOps,
) -> Result<(), String> {
    if !src_bundle.join("Contents/Info.plist").is_file() {
        return Err(format!(
            "source helper bundle missing Info.plist: {}",
            src_bundle.display()
        ));
    }
    reject_symlink(src_bundle)?;
    reject_symlink(dest_bundle)?;
    let parent = dest_bundle
        .parent()
        .ok_or_else(|| "staged destination has no parent directory".to_string())?;
    ensure_private_parent(parent)?;
    walk_bundle_no_links(src_bundle)?;

    (ops.verify)(src_bundle)?;

    let nonce = crate::store::new_id()?;
    let tmp = parent.join(format!(
        ".Nunchiro-Hands.staging.{}.{nonce}",
        std::process::id()
    ));
    let backup = parent.join(format!(
        ".Nunchiro-Hands.backup.{}.{nonce}",
        std::process::id()
    ));
    remove_path_safely(&tmp);
    remove_path_safely(&backup);

    if let Err(e) = (ops.copy)(src_bundle, &tmp) {
        remove_path_safely(&tmp);
        return Err(e);
    }
    if let Err(e) = walk_bundle_no_links(&tmp) {
        remove_path_safely(&tmp);
        return Err(e);
    }
    if let Err(e) = (ops.verify)(&tmp) {
        remove_path_safely(&tmp);
        return Err(e);
    }

    let had_existing = fs::symlink_metadata(dest_bundle).is_ok();
    if had_existing && let Err(e) = fs::rename(dest_bundle, &backup) {
        remove_path_safely(&tmp);
        return Err(format!("move previous staged helper aside: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, dest_bundle) {
        if had_existing {
            let _ = fs::rename(&backup, dest_bundle);
        }
        remove_path_safely(&tmp);
        return Err(format!("atomic swap of staged helper failed: {e}"));
    }
    if had_existing {
        remove_path_safely(&backup);
    }
    (ops.verify)(dest_bundle)
}

/// Stages the bundled helper to its non-nested Application Support sibling and launches it
/// headless via `/usr/bin/open -g -j -a <staged>`.
pub fn stage_and_launch_headless(
    src_bundle: &Path,
    user_home: &Path,
    channel: Channel,
) -> Result<PathBuf, String> {
    let dest = staged_path(user_home, channel);
    let policy = HelperIdentityPolicy::from_bundled_helper(channel, src_bundle.to_path_buf());
    let ops = StageOps::system_for_policy(&policy)?;
    stage_bundle_with(src_bundle, &dest, &ops)?;
    let cmd = build_headless_launch_command(&dest);
    let out = crate::process::command(&cmd.program)
        .args(&cmd.args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", user_home)
        .output()
        .map_err(|e| format!("launch staged helper failed: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "LaunchServices open failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(dest)
}

fn stage_lock_for_home(home: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut map = LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(home.to_path_buf()).or_default().clone()
}

/// Ensures the helper is attached for `home` using `launch` when offline, guarded by a per-home
/// mutex so concurrent requests never race and an already-attached helper is never swapped out.
pub fn ensure_helper_running_with<F>(
    home: &Path,
    attach_wait: Duration,
    launch: F,
) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    let broker = super::broker::for_home(home);
    if broker.status().available {
        return Ok(());
    }
    let lock = stage_lock_for_home(home);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if broker.status().available {
        return Ok(());
    }
    launch()?;
    let _ = broker.wait_until_attached(attach_wait);
    Ok(())
}

/// Production on-demand staging & LaunchServices launch when the helper is offline and the
/// running core lives inside an app bundle containing `Contents/Helpers/Nunchiro Hands.app`.
pub fn ensure_helper_running(home: &Path) {
    let Some((channel, src_bundle)) = peer_sig::bundled_helper_for_current_core() else {
        return;
    };
    let Some(user_home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    // Armed means that a lease or a run depends on this helper.
    if !super::lease::for_home(home).is_kill_switch_ready() {
        super::broker::for_home(home).end_outdated_helper(super::verbs::HANDS_ACT_PROTOCOL);
    }
    let _ = ensure_helper_running_with(home, ATTACH_WAIT, || {
        stage_and_launch_headless(&src_bundle, &user_home, channel).map(|_| ())
    });
}
