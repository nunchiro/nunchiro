//! The proof that a folder's work is merged: its commit is in the default branch of the project's GitHub repository as
//! last fetched, or in a pull request merged into that branch. Unsure is not merged.
use super::{github_repo, lines, plain_branch, read, shown};
use crate::api::{MergedWork, Worktree, WorktreeLoss};
use crate::pr::{head_ok, merged};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const MOVED: &str = "the folder or its branch moved since the list; nothing was removed";
const ONLY_HERE: &str = "the folder has a commit that is on no branch; nothing was removed";
/// Only the newest lines of a log are read; a log that has as many is no proof.
const LOG_MAX: usize = 2000;
const NEWEST: &str = "--max-count=2000";

/// Fills in `facts.merged`, and asks GitHub when a folder without uncommitted files stays unproved.
pub(crate) fn prove(worktrees: &mut [Worktree]) {
    let mut projects: BTreeMap<PathBuf, Vec<&mut Worktree>> = BTreeMap::new();
    for w in worktrees {
        projects.entry(w.project.clone()).or_default().push(w);
    }
    for (project, folders) in projects {
        let Some(proof) = Proof::of(&project) else {
            continue;
        };
        let mut open = false;
        for w in folders {
            if let Some(facts) = &mut w.facts {
                facts.merged = proof.holds(&w.path);
                open |= facts.merged.is_none() && facts.uncommitted == 0;
            }
        }
        if open {
            merged::ask(&proof.repo, &proof.base);
        }
    }
}

/// Refuses unless the folder is still on a branch at `tip` and has no commit of its own that a remove would lose.
pub(crate) fn still(path: &Path, tip: &str) -> Result<(), String> {
    let (_, reference) = attached(path).filter(|(now, _)| now == tip).ok_or(MOVED)?;
    let both = logs(path, &reference).ok_or(ONLY_HERE)?;
    let own = both.iter().all(|l| own_commit(l));
    own.then_some(()).ok_or(MOVED.into())
}

/// `loss`; with `own_log` also the commits only the folder's log has, named alone as the branch keeps the others.
pub(crate) fn loss(path: &Path, project: &Path, own_log: bool) -> Result<WorktreeLoss, String> {
    let mut loss = super::loss(path, project)?;
    let log = |name| read(path, &show(name)).unwrap_or_default();
    let branch = attached(path).map_or(String::new(), |(_, reference)| log(&reference));
    let lost = match own_log {
        true => only_here(path, &log("HEAD"), &branch)?,
        false => vec![],
    };
    if !lost.is_empty() {
        loss.unpushed_total = lost.len() as u32;
        (loss.unpushed, loss.kept_on) = (lost, None);
    }
    Ok(loss)
}

/// What a remove would lose, when the core proves the folder's work merged at this moment.
pub(crate) fn proved_loss(path: &Path, project: &Path) -> Option<WorktreeLoss> {
    Proof::of(project)?.holds(path)?;
    super::loss(path, project).ok()
}

struct Proof {
    /// `owner/repo`, and its default branch.
    repo: String,
    base: String,
    heads: merged::Heads,
    /// The local branches the default branch or a merged pull request contains, each with its commit.
    reached: BTreeMap<String, String>,
}
impl Proof {
    fn of(project: &Path) -> Option<Self> {
        let (repo, base, refs) = trunk(project)?;
        let heads = merged::heads(&repo, &base);
        let reached = reached(project, &refs, &heads).unwrap_or_default();
        Some(Self {
            repo,
            base,
            heads,
            reached,
        })
    }
    fn holds(&self, path: &Path) -> Option<MergedWork> {
        let (tip, reference) = attached(path)?;
        let found = reference.strip_prefix("refs/heads/") != Some(self.base.as_str())
            && self.reached.get(&reference) == Some(&tip)
            && logs(path, &reference).is_some_and(|both| both.iter().all(|l| own_commit(l)));
        found.then(|| MergedWork {
            pr: self.heads.get(&tip).copied(),
            tip,
        })
    }
}

/// The one GitHub repository of the project's remotes, its default branch, and where that was last fetched to.
fn trunk(project: &Path) -> Option<(String, String, Vec<String>)> {
    let mut found: Option<(String, String, Vec<String>)> = None;
    let list = read(project, &["remote", "-v"]).ok()?;
    let fetches = list
        .lines()
        .filter_map(|l| l.split_once(" (fetch)")?.0.split_once('\t'));
    for (name, url) in fetches {
        let Some(repo) = github_repo(url) else {
            continue;
        };
        let root = ["refs/remotes/", name, "/"].concat();
        let head = [&root, "HEAD"].concat();
        let full = read(project, &["symbolic-ref", "--quiet", &head]).ok()?;
        let base = full.trim().strip_prefix(&root)?;
        let one = found.get_or_insert_with(|| (repo.clone(), base.into(), vec![]));
        if one.0 != repo || one.1 != base || !plain_branch(base) {
            return None;
        }
        one.2.push(full.trim().into());
    }
    found
}

fn reached(
    project: &Path,
    trunk: &[String],
    heads: &merged::Heads,
) -> Option<BTreeMap<String, String>> {
    let mut known = vec!["rev-list", "--no-walk", "--ignore-missing"];
    known.extend(trunk.iter().chain(heads.keys()).map(String::as_str));
    let known = read(project, &known).ok()?;
    let merged: Vec<String> = known.lines().map(|id| ["--merged=", id].concat()).collect();
    // Without one `--merged` git lists every branch.
    if merged.is_empty() {
        return None;
    }
    let mut list = vec!["for-each-ref", "--format=%(objectname) %(refname)"];
    list.extend(merged.iter().map(String::as_str));
    list.push("refs/heads/");
    let list = read(project, &list).ok()?;
    let rows = list.lines().filter_map(|l| l.split_once(' '));
    Some(rows.map(|(id, name)| (name.into(), id.into())).collect())
}

/// The folder's commit and the branch its HEAD is attached to.
fn attached(path: &Path) -> Option<(String, String)> {
    let out = read(path, &["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"]).ok()?;
    let (tip, reference) = out.trim().split_once('\n')?;
    (head_ok(tip) && reference.starts_with("refs/heads/")).then(|| (tip.into(), reference.into()))
}

/// The folder's own log and its branch's, new to old, each line a commit and git's words. None when one is unreadable,
/// or when the folder's has a commit that no branch, no remote branch and not the branch's log has.
fn logs(path: &Path, reference: &str) -> Option<[String; 2]> {
    let log = |name| read(path, &show(name)).ok();
    let both = [log("HEAD")?, log(reference)?];
    let readable = !both[0].is_empty() && both.iter().all(|l| l.lines().count() < LOG_MAX);
    (readable && only_here(path, &both[0], &both[1]).ok()?.is_empty()).then_some(both)
}

fn show(name: &str) -> [&str; 5] {
    ["reflog", "show", NEWEST, "--format=%H %gs", name]
}

/// The commits (at most 200) of the folder's log that no branch, no remote branch and not the branch's log has.
fn only_here(path: &Path, own: &str, branch: &str) -> Result<Vec<String>, String> {
    let ids = |log| str::lines(log).filter_map(|l| l.split(' ').next());
    let mut args = vec!["log", "-200", "--format=%h %s", "--ignore-missing"];
    args.extend(ids(own));
    args.extend(["--not", "--branches", "--remotes"]);
    args.extend(ids(branch));
    let found = read(path, &args)?;
    Ok(lines(&found).iter().map(|l| shown(l)).collect())
}

/// Whether a commit was made since the branch, or this folder, was put where it is.
fn own_commit(log: &str) -> bool {
    for line in log.lines() {
        let words = line.split_once(' ').map_or("", |(_, words)| words);
        match words.split_once(':').map(|(action, _)| action) {
            Some("commit" | "commit (amend)" | "commit (merge)") => return true,
            Some(rebase) if rebase.ends_with("(pick)") => return true,
            _ if words.contains("(start): ") => return false, // a rebase moved the branch
            None | Some("branch" | "reset" | "checkout") => return false,
            Some(_) => {}
        }
    }
    false
}
