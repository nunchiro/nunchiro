//! The two per-project switches a session's project reads: `agent_answers` (a lead or agent may answer the project's
//! cards) and `permission_answers` (the core auto-allows an ACP agent's permission asks). Settings written before the
//! split hold only `permission_answers`, so a project with no `agent_answers` entry reads it for both meanings.
//!
//! A session started in a linked git worktree (`git worktree add`, anywhere on disk) runs under the worktree's own
//! path; with no entry of its own it reads its repository's. Nunchiro's own worktrees already run under their
//! repository's project, so their lookup is unchanged.
//!
//! The linkage is checked the way git records it, from files only: this runs on every refresh pass for every ACP seat,
//! so no git subprocess and no cache (a handful of small reads, and only for a project with no entry of its own). The
//! worktree's `.git` file names an admin folder `<common>/worktrees/<name>`, that folder's `gitdir` file names the
//! worktree's `.git` back, and `<common>` is a `.git` folder whose parent is the main checkout. Anything else, or any
//! read error, inherits nothing.
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

/// The longest `.git`, `gitdir` or `commondir` file read; git writes one path and a newline.
const LINK_MAX: u64 = 4096;

/// Maps read in order: the first that holds an entry for a folder decides it.
type Layers<'a> = [&'a BTreeMap<PathBuf, bool>];

impl crate::sessions::Settings {
    /// A lead or agent may answer this project's cards (allow once, keys to its seats).
    pub(in crate::sessions) fn agent_answers_on(&self, home: &Path, project: &Path) -> bool {
        project_answers(
            &[&self.agent_answers, &self.permission_answers],
            home,
            project,
        )
    }
    /// `agent_answers_on` for a remote caller's project: both maps, that exact folder only, no linked-worktree parent.
    /// A peer's path may also exist on this disk with other contents, so nothing is resolved here for it.
    pub(in crate::sessions) fn agent_answers_exact(&self, project: &Path) -> bool {
        let layers: &Layers = &[&self.agent_answers, &self.permission_answers];
        layers.iter().find_map(|answers| answers.get(project)) == Some(&true)
    }
    /// The core auto-allows an ACP agent's permission asks in this project. Its caller adds the Home check.
    pub(in crate::sessions) fn acp_auto_on(&self, home: &Path, project: &Path) -> bool {
        project_answers(&[&self.permission_answers], home, project)
    }
}

/// The switch for a session in `project`: its own entry when it has one (an explicit off included), else its verified
/// parent repository's, else off.
fn project_answers(layers: &Layers, home: &Path, project: &Path) -> bool {
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    answers_with(layers, home, user_home.as_deref(), project)
}

/// `project_answers` with the user's home folder given (tests pass their own).
pub(super) fn answers_with(
    layers: &Layers,
    home: &Path,
    user_home: Option<&Path>,
    project: &Path,
) -> bool {
    if let Some(on) = layers.iter().find_map(|answers| answers.get(project)) {
        return *on;
    }
    // An unknown user home cannot be told apart from the worktree or its parent.
    let Some(user_home) = user_home.and_then(|h| fs::canonicalize(h).ok()) else {
        return false;
    };
    let Some((worktree, parent)) = linked_parent(project) else {
        return false;
    };
    if worktree == user_home
        || parent == user_home
        || crate::home_lock::in_home(home, &worktree)
        || crate::home_lock::in_home(home, &parent)
    {
        return false;
    }
    if let Some(on) = layers.iter().find_map(|answers| answers.get(&parent)) {
        return *on;
    }
    // A key that spells the same folder another way (through a symlink) names it too; spellings that disagree are off.
    layers.iter().find_map(|answers| {
        let mut same = answers
            .iter()
            .filter(|(key, _)| fs::canonicalize(key).is_ok_and(|k| k == parent))
            .map(|(_, on)| *on);
        same.next().map(|first| first && same.all(|on| on))
    }) == Some(true)
}

/// The canonical worktree and the canonical main checkout it is linked from, when `project` is a linked worktree whose
/// linkage checks out both ways. One hop only: the parent is the folder that holds the common `.git` folder itself,
/// so it is never a linked worktree and is never resolved again.
fn linked_parent(project: &Path) -> Option<(PathBuf, PathBuf)> {
    let worktree = fs::canonicalize(project).ok()?;
    let dot_git = worktree.join(".git");
    // `link` refuses a symlinked `.git`: one could borrow another checkout's linkage, back-pointer and all.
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
/// file, is over `LINK_MAX`, or does not hold one such line.
fn link(file: &Path, prefix: &str) -> Option<PathBuf> {
    if !fs::symlink_metadata(file).ok()?.file_type().is_file() {
        return None;
    }
    let mut text = String::new();
    fs::File::open(file)
        .ok()?
        .take(LINK_MAX + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > LINK_MAX {
        return None;
    }
    let path = text.strip_prefix(prefix)?.trim_end_matches(['\n', '\r']);
    if path.is_empty() || path.contains(['\n', '\r']) {
        return None;
    }
    Some(file.parent()?.join(path))
}

#[cfg(test)]
#[path = "linked_worktree_tests.rs"]
mod tests;
