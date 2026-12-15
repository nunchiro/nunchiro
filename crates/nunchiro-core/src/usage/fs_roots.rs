//! Safe filesystem traversal and top-level user-owned symlink root verification for usage transcripts.
use super::{Budget, Link, LinkStatus, MAX_DEPTH};
use std::{
    fs,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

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
    // The checks run on an opened handle (O_DIRECTORY | O_NOFOLLOW), so they judge the folder this open reached, not a
    // path that can change between the check and the open.
    // Note: on external volumes mounted with `noowners`, `m.uid()` reports the current user so the ownership check is
    // weak there; `scan_linked` still bounds the walk with `link_cap`, `MAX_DEPTH`, and `O_NOFOLLOW` per file.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(target)
        .and_then(|d| d.metadata())
        .is_ok_and(|m| m.is_dir() && m.uid() == mine && m.mode() & 0o022 == 0)
}

fn resolve_verified_dir(path: &Path) -> Result<PathBuf, Link> {
    // shortcut: the walk below re-opens the target by path (std has no openat/fdopendir), so a swap of the target or a
    // parent between this check and the walk is not caught; reads only, no nested links, capped. On `noowners` external
    // volumes ownership is also weak, so `scan_linked` enforces `link_cap`. Upgrade with a handle-based walk
    // (rustix/nix openat) if linked roots ever include a folder others can write above.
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

fn walk_jsonl<F: FnMut(fs::DirEntry, PathBuf)>(
    dir: &Path,
    depth: u8,
    budget: &mut Budget,
    visit: &mut F,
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
            walk_jsonl(&path, depth + 1, budget, visit);
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            visit(entry, path);
        }
    }
}

/// Regular `.jsonl` files below `dir` with mtime pruning, never through a link.
pub(super) fn walk_candidates(
    dir: &Path,
    depth: u8,
    oldest: i64,
    out: &mut Vec<(Option<SystemTime>, PathBuf)>,
    budget: &mut Budget,
) {
    walk_jsonl(dir, depth, budget, &mut |entry, path| {
        let mtime = entry.metadata().ok().and_then(|m| m.modified().ok());
        let stale = mtime
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .is_some_and(|t| (t.as_secs() as i64) < oldest);
        if !stale {
            out.push((mtime, path));
        }
    });
}

/// Regular `.jsonl` files below `dir`, never through a link.
pub(crate) fn walk(dir: &Path, depth: u8, out: &mut Vec<PathBuf>, budget: &mut Budget) {
    walk_jsonl(dir, depth, budget, &mut |_, path| out.push(path));
}
