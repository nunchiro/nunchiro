//! The verified-yes switch (`permission_answers`) a session reads. A session started in a linked git worktree
//! (`git worktree add`, anywhere on disk) runs under the worktree's own path; with no entry of its own it reads its
//! repository's. Nunchiro's own worktrees already run under their repository's project, so their lookup is unchanged.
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

/// The switch for a session in `project`: its own entry when it has one (an explicit off included), else its verified
/// parent repository's, else off.
pub(super) fn project_answers(
    answers: &BTreeMap<PathBuf, bool>,
    home: &Path,
    project: &Path,
) -> bool {
    let user_home = std::env::var_os("HOME").map(PathBuf::from);
    answers_with(answers, home, user_home.as_deref(), project)
}

/// `project_answers` with the user's home folder given (tests pass their own).
pub(super) fn answers_with(
    answers: &BTreeMap<PathBuf, bool>,
    home: &Path,
    user_home: Option<&Path>,
    project: &Path,
) -> bool {
    if let Some(on) = answers.get(project) {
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
    if let Some(on) = answers.get(&parent) {
        return *on;
    }
    // A key that spells the same folder another way (through a symlink) names it too; spellings that disagree are off.
    let mut same = answers
        .iter()
        .filter(|(key, _)| fs::canonicalize(key).is_ok_and(|k| k == parent))
        .map(|(_, on)| *on);
    same.next().is_some_and(|first| first && same.all(|on| on))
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
