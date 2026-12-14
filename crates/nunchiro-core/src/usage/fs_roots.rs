//! Safe filesystem traversal and top-level user-owned symlink root verification for usage transcripts.
use super::{Budget, Link, LinkStatus, MAX_DEPTH};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// The folders a link may point into: the user's home, the folders the owner named in Usage (settings.json
/// `usage_link_roots`, written by `quit_settings`), and, as a hidden extra for scripts, the canonical paths in
/// `NUNCHIRO_USAGE_LINK_ROOTS` (colon-separated). Each is canonicalized again here.
pub(super) fn link_roots(home: &Path) -> Vec<PathBuf> {
    let named = std::env::var("NUNCHIRO_USAGE_LINK_ROOTS").unwrap_or_default();
    let saved = crate::store::read_settings(&home.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["usage_link_roots"].as_array().cloned())
        .unwrap_or_default();
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .into_iter()
        .chain(
            named
                .split(':')
                .filter(|p| !p.is_empty())
                .map(PathBuf::from),
        )
        .chain(saved.iter().filter_map(|v| v.as_str().map(PathBuf::from)))
        .filter_map(|p| fs::canonicalize(p).ok())
        .collect()
}

/// The owner's "Allow this folder": `path` as one canonical, existing folder, or why not.
pub fn allow_root(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("the folder to allow must be an absolute path".into());
    }
    let root = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if root.is_dir() {
        Ok(root)
    } else {
        Err(format!("{} is not a folder", root.display()))
    }
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn verify_owned_dir(target: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no arguments and cannot fail.
    let mine = unsafe { libc::geteuid() };
    // Opened with O_DIRECTORY | O_NOFOLLOW so ownership and permissions are judged on the reached directory handle.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(target)
        .and_then(|d| d.metadata())
        .is_ok_and(|m| m.is_dir() && m.uid() == mine && m.mode() & 0o022 == 0)
}

fn resolve_verified_dir(path: &Path) -> Result<PathBuf, Link> {
    let Ok(target) = fs::canonicalize(path) else {
        let shown = fs::read_link(path).unwrap_or_default();
        return Err(Link {
            target: shown.to_string_lossy().into(),
            status: LinkStatus::Unsafe,
        });
    };
    if verify_owned_dir(&target) {
        Ok(target)
    } else {
        Err(Link {
            target: target.to_string_lossy().into(),
            status: LinkStatus::Unsafe,
        })
    }
}

/// Top-level default agent folder (`~/.claude`, `~/.codex`) or its transcript subfolder (`projects`, `sessions`)
/// when either is a symlink: canonicalizes the top-level link and verifies the target directory is owned by the
/// current user and not writable by group or world. Symlinks inside subdirectories remain refused by `walk_candidates`
/// and `open_regular`.
pub(super) fn resolve_link(folder: &Path, sub: &str) -> Option<Result<PathBuf, Link>> {
    let dir = folder.join(sub);
    if is_symlink(folder) {
        let base = match resolve_verified_dir(folder) {
            Ok(b) => b,
            Err(e) => return Some(Err(e)),
        };
        let sub_dir = base.join(sub);
        if !is_symlink(&sub_dir) && !sub_dir.exists() {
            return None;
        }
        return Some(resolve_verified_dir(&sub_dir));
    }
    is_symlink(&dir).then(|| resolve_verified_dir(&dir))
}

/// The file and its metadata when `path` is a regular file now: never through a link, and non-blocking so a FIFO
/// swapped in after the listing cannot hold the open.
pub fn open_regular(path: &Path) -> Option<(fs::File, fs::Metadata)> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    meta.is_file().then_some((file, meta))
}

/// Regular `.jsonl` files below `dir` with mtime pruning, never through a link.
pub(super) fn walk_candidates(
    dir: &Path,
    depth: u8,
    oldest: i64,
    out: &mut Vec<(Option<SystemTime>, PathBuf)>,
    budget: &mut Budget,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if budget.entries == 0 {
            budget.partial = true;
            return;
        }
        budget.entries -= 1;
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk_candidates(&path, depth + 1, oldest, out, budget);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
            let stale = mtime
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .is_some_and(|t| (t.as_secs() as i64) < oldest);
            if !stale {
                out.push((mtime, path));
            }
        }
    }
}

/// Regular `.jsonl` files below `dir`, never through a link.
pub(crate) fn walk(dir: &Path, depth: u8, out: &mut Vec<PathBuf>, budget: &mut Budget) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if budget.entries == 0 {
            budget.partial = true;
            return;
        }
        budget.entries -= 1;
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, depth + 1, out, budget);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}
