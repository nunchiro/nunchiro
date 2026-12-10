//! The two per-project switches a session's project reads: `agent_answers` (a lead or agent may answer the project's
//! cards) and `permission_answers` (the core auto-allows an ACP agent's permission asks). Settings written before the
//! split hold only `permission_answers`, so a project with no `agent_answers` entry reads it for both meanings. Only
//! exact keys are read; the writer removes a project's other spellings of the same folder (`same_folder`).
//!
//! A session started in a linked git worktree (`git worktree add`, anywhere on disk) runs under the worktree's own
//! path; with no entry of its own it reads its repository's. Nunchiro's own worktrees already run under their
//! repository's project, so their lookup is unchanged.
//!
//! The repository is resolved once, when a session starts, resumes or is reattached (`linked_parent`), and kept on
//! its entry: a folder that was not a verified linked worktree then never becomes one while the session runs. The
//! linkage is checked the way git records it, from files only: the worktree's `.git` file names an admin folder
//! `<common>/worktrees/<name>`, that folder's `gitdir` file names the worktree's `.git` back, and `<common>` is a
//! `.git` folder whose parent is the main checkout. Anything else, or any read error, inherits nothing.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// The longest `.git`, `gitdir` or `commondir` file read; git writes one path and a newline.
const LINK_MAX: u64 = 4096;

/// Maps read in order: the first that holds an entry for a folder decides it.
type Layers<'a> = [&'a BTreeMap<PathBuf, bool>];

impl crate::sessions::Settings {
    /// A lead or agent may answer the cards of a session in `project`, whose linked repository (`linked_parent`) was
    /// resolved when it started.
    pub(in crate::sessions) fn agent_answers_on(
        &self,
        project: &Path,
        linked: Option<&Path>,
    ) -> bool {
        answers_with(
            &[&self.agent_answers, &self.permission_answers],
            project,
            linked,
        )
    }
    /// `agent_answers_on` for that exact folder only, never its linked repository: the checks on a remote caller's
    /// project, and the flag a local caller sends to a peer. A peer's path may name other contents on this disk.
    pub(in crate::sessions) fn agent_answers_exact(&self, project: &Path) -> bool {
        answers_with(
            &[&self.agent_answers, &self.permission_answers],
            project,
            None,
        )
    }
    /// The core auto-allows an ACP agent's permission asks in `project`. Its caller adds the Home check.
    pub(in crate::sessions) fn acp_auto_on(&self, project: &Path, linked: Option<&Path>) -> bool {
        answers_with(&[&self.permission_answers], project, linked)
    }
}

/// The switch for `project`: its own exact entry when it has one (an explicit off included), else its linked
/// repository's, else off.
pub(super) fn answers_with(layers: &Layers, project: &Path, linked: Option<&Path>) -> bool {
    let entry = |folder: &Path| {
        layers
            .iter()
            .find_map(|answers| answers.get(folder))
            .copied()
    };
    entry(project).or_else(|| linked.and_then(entry)) == Some(true)
}

/// The verified main checkout `project` is a linked git worktree of, read once at a session's start, resume or
/// reattach. `home` is the Nunchiro home.
pub(in crate::sessions) fn linked_parent(home: &Path, project: &Path) -> Option<PathBuf> {
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    resolve(home, user_home.as_deref(), project)
}

/// `linked_parent` with the user's home folder given (tests pass their own).
pub(super) fn resolve(home: &Path, user_home: Option<&Path>, project: &Path) -> Option<PathBuf> {
    // An unknown user home or Nunchiro home cannot be told apart from the worktree or its parent.
    let user_home = fs::canonicalize(user_home?).ok()?;
    let nunchiro_home = fs::canonicalize(home).ok()?;
    let (worktree, parent) = git_linkage(project)?;
    let refused = [&worktree, &parent].into_iter().any(|folder| {
        *folder == user_home
            || folder.starts_with(&nunchiro_home)
            || crate::home_lock::in_home(home, folder)
    })
        // Git never makes a worktree that holds its own main checkout: one that does was made by hand.
        || parent.starts_with(&worktree);
    (!refused).then_some(parent)
}

/// The worktree and the canonical main checkout it is linked from, when `project` is a canonical linked worktree
/// whose linkage checks out both ways. One hop only: the parent is the folder that holds the common `.git` folder
/// itself, so it is never a linked worktree and is never resolved again.
fn git_linkage(project: &Path) -> Option<(PathBuf, PathBuf)> {
    // A path through a symlink would borrow the linkage (and miss the exact entry) of the folder it points at.
    let worktree = fs::canonicalize(project).ok().filter(|w| w == project)?;
    let dot_git = worktree.join(".git");
    // `link` refuses a symlinked `.git`: one could borrow another checkout's linkage.
    let admin = fs::canonicalize(link(&dot_git, "gitdir: ")?).ok()?;
    let worktrees = admin.parent()?;
    let common = worktrees.parent()?;
    // A bare repository's common folder is not named `.git`: it has no checkout to read.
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
    Some((worktree, common.parent()?.to_path_buf()))
}

/// The path a git link file holds after `prefix`, resolved from the file's folder. None for a file that is not a regular
/// file (judged on the opened handle; a link or a FIFO is refused at once), is over `LINK_MAX`, or does not hold one
/// such line.
fn link(file: &Path, prefix: &str) -> Option<PathBuf> {
    let bytes = crate::store::read_capped(crate::store::open_regular(file).ok()?, LINK_MAX).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let path = text.strip_prefix(prefix)?.trim_end_matches(['\n', '\r']);
    if path.is_empty() || path.contains(['\n', '\r']) {
        return None;
    }
    Some(file.parent()?.join(path))
}

/// `key` is the canonical `folder` in another spelling: equal by components (a trailing slash), or resolving to it on
/// disk (a symlink alias, another letter case). Not by device and inode: a network or FUSE volume can give two folders
/// one inode number, and an explicit off of the other folder would go.
pub(in crate::sessions) fn same_folder(key: &Path, folder: &Path) -> bool {
    key == folder || fs::canonicalize(key).is_ok_and(|real| real == folder)
}

#[cfg(test)]
#[path = "linked_worktree_tests.rs"]
mod tests;
