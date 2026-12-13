//! Staged non-nested sibling bundle staging and LaunchServices launch for `Nunchiro Hands.app`.
//!
//! On macOS 27+, launching a helper `.app` in-place inside `Nunchiro.app/Contents/Helpers/`
//! causes `tccd` to walk up the enclosing `.app` path and attribute TCC to the outer app.
//! Atomically staging the inside-out-signed helper outside the enclosing `.app` (into
//! `~/Library/Application Support/Nunchiro/Nunchiro Hands.app`) and launching via LaunchServices
//! (`NSWorkspace.shared.openApplication` or `/usr/bin/open -g -j -a <staged>`) keeps TCC grants
//! strictly isolated to `Nunchiro Hands.app`.
use super::Channel;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
/// Never uses `posix_spawn` on the helper binary, never uses `responsibility_spawnattrs_setdisclaim`,
/// and never registers an `SMAppService` login item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub program: String,
    pub args: Vec<String>,
}

pub fn build_headless_launch_command(staged_bundle: &Path, home: &Path) -> LaunchCommand {
    LaunchCommand {
        program: "/usr/bin/open".into(),
        args: vec![
            "-g".into(),
            "-j".into(),
            "-a".into(),
            staged_bundle.to_string_lossy().into_owned(),
            "--args".into(),
            "--home".into(),
            home.to_string_lossy().into_owned(),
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
    pub fn system() -> Self {
        Self {
            copy: Box::new(ditto_copy),
            verify: Box::new(codesign_verify_strict),
        }
    }
}

fn ditto_copy(src: &Path, dst: &Path) -> Result<(), String> {
    let out = Command::new("/usr/bin/ditto")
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

fn codesign_verify_strict(bundle: &Path) -> Result<(), String> {
    let out = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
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
    reject_symlink(parent)?;
    fs::create_dir_all(parent).map_err(|e| format!("create staging parent: {e}"))?;
    reject_symlink(parent)?;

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
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::remove_dir_all(&backup);

    if let Err(e) = (ops.copy)(src_bundle, &tmp) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }
    if let Err(e) = (ops.verify)(&tmp) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(e);
    }

    let had_existing = fs::symlink_metadata(dest_bundle).is_ok();
    if had_existing && let Err(e) = fs::rename(dest_bundle, &backup) {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("move previous staged helper aside: {e}"));
    }
    if let Err(e) = fs::rename(&tmp, dest_bundle) {
        if had_existing {
            let _ = fs::rename(&backup, dest_bundle);
        }
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!("atomic swap of staged helper failed: {e}"));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup);
    }
    (ops.verify)(dest_bundle)
}

/// Stages the bundled helper to its non-nested Application Support sibling and launches it
/// headless via `/usr/bin/open -g -j -a <staged> --args --home <home>`.
pub fn stage_and_launch_headless(
    src_bundle: &Path,
    user_home: &Path,
    nunchiro_home: &Path,
    channel: Channel,
) -> Result<PathBuf, String> {
    let dest = staged_path(user_home, channel);
    stage_bundle_with(src_bundle, &dest, &StageOps::system())?;
    let cmd = build_headless_launch_command(&dest, nunchiro_home);
    let out = Command::new(&cmd.program)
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
