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

/// `linked_parent` of the row's project, for `Entry.linked`; the row's `repo` (display only) follows it. A `repo` the row
/// already has stays when the check finds nothing (the repository was deleted, its disk is away), so the session keeps
/// its block in the tree; it goes only when the project holds a real `.git` folder, so is a checkout of its own.
pub(in crate::sessions) fn link(home: &Path, meta: &mut crate::api::Session) -> Option<PathBuf> {
    let found = look(home, &meta.project)?;
    meta.repo = found.clone();
    found
}
/// The repository `project` belongs to (`Some(None)`: it is a checkout of its own); `None`: the check finds nothing.
fn look(home: &Path, project: &Path) -> Option<Option<PathBuf>> {
    let linked = linked_parent(home, project);
    let own = || fs::symlink_metadata(project.join(".git")).is_ok_and(|m| m.is_dir());
    (linked.is_some() || own()).then_some(linked)
}

/// The same at a core start for the rows that no holder brought back (`kept` has the others): their folder can have
/// become another checkout since. Only `repo` follows; `Entry.linked` stays empty until the session starts again.
/// Each folder is looked at once, and a disk that does not answer (the folder's, or the one its `.git` file names)
/// does not hold the start: the saved `repo` stays.
pub(in crate::sessions) fn relink_stopped(
    home: &Path,
    entries: &mut BTreeMap<String, crate::sessions::Entry>,
    kept: &std::collections::BTreeSet<String>,
) {
    let mut seen = BTreeMap::new();
    for (_, entry) in entries.iter_mut().filter(|(id, _)| !kept.contains(*id)) {
        let found = seen
            .entry(entry.meta.project.clone())
            .or_insert_with_key(|p| {
                let home = home.to_path_buf();
                crate::tree::link_within(p, move |p| look(&home, p))
            });
        if let Some(repo) = found {
            entry.meta.repo = repo.clone();
        }
    }
}

/// `linked_parent` with the user's home folder given (tests pass their own).
pub(super) fn resolve(home: &Path, user_home: Option<&Path>, project: &Path) -> Option<PathBuf> {
    // An unknown user home or Nunchiro home cannot be told apart from the worktree or its parent.
    let user_home = fs::canonicalize(user_home?).ok()?;
    let nunchiro_home = fs::canonicalize(home).ok()?;
    let (worktree, parent) = crate::worktree_clean::linked_git_worktree(project)?;
    let refused = [&worktree, &parent].into_iter().any(|folder| {
        *folder == user_home
            || folder.starts_with(&nunchiro_home)
            || crate::home_lock::in_home(home, folder)
    });
    (!refused).then_some(parent)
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
