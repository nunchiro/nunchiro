//! Fail-closed, file-only detection of linked git worktrees (`git worktree add`).
//!
//! Resolves a linked worktree to its canonical main checkout using regular files only (no subprocesses):
//! `<worktree>/.git` names `<common>/worktrees/<name>`, that admin directory's `gitdir` file points back
//! to `<worktree>/.git`, `commondir` (when present) resolves to `<common>`, and `<common>` is a `.git`
//! directory whose parent is the main checkout. Symlinks, FIFOs, oversized files, bare repositories,
//! spoofed `.git` files, and worktrees enclosing their own parent are all refused.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The longest `.git`, `gitdir` or `commondir` file read; git writes one path and a newline.
const LINK_MAX: u64 = 4096;

/// Returns `(canonical_worktree, canonical_main_checkout)` when `project` is a canonical linked git
/// worktree whose bidirectional git linkage checks out on disk. One hop only: the returned parent holds
/// the common `.git` folder itself, so it is never a linked worktree.
pub fn linked_git_worktree(project: &Path) -> Option<(PathBuf, PathBuf)> {
    // A path through a symlink would borrow the linkage of the folder it points at.
    let worktree = fs::canonicalize(project).ok().filter(|w| w == project)?;
    let dot_git = worktree.join(".git");
    // `link` refuses a symlinked `.git`: one could borrow another checkout's linkage.
    let admin = link(&dot_git, "gitdir: ")?;
    #[cfg(test)]
    crate::tree::stall(&admin);
    let admin = fs::canonicalize(admin).ok()?;
    let worktrees = admin.parent()?;
    let common = worktrees.parent()?;
    // A bare repository's common folder is not named `.git`: it has no checkout to group under.
    if worktrees.file_name()? != "worktrees" || common.file_name()? != ".git" || !admin.is_dir() {
        return None;
    }
    // Git writes `commondir` (`../..`); when present it must lead to the same common folder.
    match fs::symlink_metadata(admin.join("commondir")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
        Ok(_) => {
            let named = fs::canonicalize(link(&admin.join("commondir"), "")?).ok()?;
            if named != common {
                return None;
            }
        }
    }
    // The back-pointer: a `.git` file copied from a real worktree names an admin folder that names another folder.
    let back = fs::canonicalize(link(&admin.join("gitdir"), "")?).ok()?;
    if back != dot_git {
        return None;
    }
    let parent = common.parent()?.to_path_buf();
    // Git never makes a worktree that holds its own main checkout: one that does was planted by hand.
    if parent.starts_with(&worktree) {
        return None;
    }
    Some((worktree, parent))
}

/// The path a git link file holds after `prefix`, resolved from the file's folder. `None` for a file
/// that is not a regular file (judged on the opened handle; a symlink or FIFO is refused at once),
/// exceeds `LINK_MAX`, or does not hold one single-line entry with `prefix`.
fn link(file: &Path, prefix: &str) -> Option<PathBuf> {
    let bytes = crate::store::read_capped(crate::store::open_regular(file).ok()?, LINK_MAX).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let path = text.strip_prefix(prefix)?.trim_end_matches(['\n', '\r']);
    if path.is_empty() || path.contains(['\n', '\r']) {
        return None;
    }
    Some(file.parent()?.join(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_submodule_is_not_classified_as_linked_worktree() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("linked-submodule-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let repo = dir.join("super");
        let module_admin = repo.join(".git/modules/sub");
        let submodule = repo.join("sub");
        fs::create_dir_all(&module_admin).unwrap();
        fs::create_dir_all(&submodule).unwrap();
        let sub_canon = fs::canonicalize(&submodule).unwrap();
        let admin_canon = fs::canonicalize(&module_admin).unwrap();
        fs::write(
            sub_canon.join(".git"),
            format!("gitdir: {}\n", admin_canon.display()),
        )
        .unwrap();
        fs::write(
            admin_canon.join("gitdir"),
            format!("{}\n", sub_canon.join(".git").display()),
        )
        .unwrap();
        assert_eq!(linked_git_worktree(&sub_canon), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
