//! The proof that a folder's work is merged: its commit is in the default branch of the project's GitHub repository as
//! last fetched, or in a pull request merged into that branch. Unsure is not merged.
mod ahead;

use super::{GIT, LIST_MAX, github_repo, plain_branch, read, shown};
use crate::api::{MergedWork, Worktree, WorktreeLoss};
use crate::pr::{head_ok, merged};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

/// Fills in `facts.merged`, and asks GitHub when a folder without uncommitted files stays unproved; with `idle` (the
/// folders on no branch, and the folders a session runs in) also `facts.ahead` and `facts.made_at`.
pub(crate) fn prove(worktrees: &mut [Worktree], idle: Option<(&[PathBuf], &[PathBuf])>) {
    let mut projects: BTreeMap<PathBuf, Vec<&mut Worktree>> = BTreeMap::new();
    for w in worktrees.iter_mut() {
        projects.entry(w.project.clone()).or_default().push(w);
    }
    for (project, folders) in projects {
        let Some(proof) = Proof::of(&project) else {
            continue;
        };
        let mut open = false;
        for w in folders {
            // A folder that is gone has no `facts`. One that is there gives its project a sidebar row (`withListed` in
            // tree.ts), also behind the window's machine filter.
            if let Some(facts) = &mut w.facts {
                let (merged, lost) = proof.looks(&w.path);
                (facts.merged, facts.ahead) = (merged, lost);
                open |= facts.merged.is_none() && facts.uncommitted == 0;
            }
        }
        if open {
            merged::ask(&proof.repo);
        }
    }
    if let Some((detached, busy)) = idle {
        ahead::count(worktrees, detached, busy);
    }
}

/// Refuses unless the folder is still on a branch at `tip` and has no commit of its own that a remove would lose.
pub(crate) fn still(path: &Path, tip: &str) -> Result<(), String> {
    let now = attached(path).filter(|(now, _)| now == tip);
    let own = now.map(|(_, reference)| own_work(path, &reference));
    let own = own.transpose()?.filter(|own| *own).map(drop);
    own.ok_or("the folder or its branch moved since the list; nothing was removed".into())
}

/// Refuses while a merge or rebase with `--autostash` is open: the changes that git took out of the files are then only
/// in the folder's own git data, no status names them, and they would go with the folder.
fn set_aside(path: &Path) -> Result<(), String> {
    let kept = [
        "MERGE_AUTOSTASH",
        "rebase-merge/autostash",
        "rebase-apply/autostash",
    ];
    for name in kept {
        let at = read(path, &["rev-parse", "--git-path", name])?;
        if path.join(at.trim_end_matches('\n')).exists() {
            return Err("git set changes aside in this folder for a merge or rebase that is not finished; finish or abort it there; nothing was removed".into());
        }
    }
    Ok(())
}

/// `loss`; with `own_log` also the commits only the folder's log has, named alone as the branch keeps the others.
pub(crate) fn loss(path: &Path, project: &Path, own_log: bool) -> Result<WorktreeLoss, String> {
    set_aside(path)?;
    let mut loss = super::loss(path, project)?;
    if own_log {
        let own = log(path, "HEAD", true)?;
        // Without the branch's log the question names more, never less.
        let branch = attached(path).and_then(|(_, reference)| log(path, &reference, true).ok());
        let lost = only_here(path, &own, &branch.unwrap_or_default())?;
        if !lost.is_empty() {
            loss.unpushed_total = lost.len() as u32;
            (loss.unpushed, loss.kept_on) = (lost, None);
        }
    }
    Ok(loss)
}

/// What a remove would lose, when the core proves the folder's work at `tip` merged at this moment.
pub(crate) fn proved_loss(path: &Path, project: &Path, tip: &str) -> Option<WorktreeLoss> {
    let work = Proof::of(project)?.holds(path);
    work.filter(|work| work.tip == tip)?;
    super::loss(path, project).ok()
}

struct Proof {
    /// `owner/repo`, and its default branch.
    repo: String,
    base: String,
    heads: merged::Heads,
    /// The branches of folders that the default branch or a merged pull request contains, each with its commit.
    reached: BTreeMap<String, String>,
}
impl Proof {
    fn of(project: &Path) -> Option<Self> {
        let (repo, base, refs) = trunk(project, None)?;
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
        self.looks(path).0
    }
    /// The merged work, and how many commits of a merged branch's folder are on no branch.
    fn looks(&self, path: &Path) -> (Option<MergedWork>, Option<u32>) {
        let Some((tip, reference)) = attached(path) else {
            return (None, None);
        };
        if reference.strip_prefix("refs/heads/") == Some(self.base.as_str())
            || self.reached.get(&reference) != Some(&tip)
        {
            return (None, None);
        }
        match own_or_lost(path, &reference) {
            Ok((true, 0)) => {
                let pr = self.heads.get(&tip).copied();
                (Some(MergedWork { pr, tip }), None)
            }
            Ok((_, lost)) => (None, Some(lost as u32)),
            Err(_) => (None, None),
        }
    }
}

/// A read that ends at `until`, or without one after the time that every read here has.
fn read_by(dir: &Path, args: &[&str], until: Option<Instant>) -> Option<String> {
    let left = until.map_or(Some(GIT), |at| at.checked_duration_since(Instant::now()))?;
    let out = crate::process::git_read(dir, args, left).ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// The one GitHub repository of the project's remotes, its default branch, and where that was last fetched to.
/// `until`: `read_by`.
fn trunk(project: &Path, until: Option<Instant>) -> Option<(String, String, Vec<String>)> {
    let mut found: Option<(String, String, Vec<String>)> = None;
    let list = read_by(project, &["remote", "-v"], until)?;
    let fetches = list
        .lines()
        .filter_map(|l| l.split_once(" (fetch)")?.0.split_once('\t'));
    for (name, url) in fetches {
        let Some(repo) = github_repo(url) else {
            continue;
        };
        let root = ["refs/remotes/", name, "/"].concat();
        let head = [&root, "HEAD"].concat();
        let full = read_by(project, &["symbolic-ref", "--quiet", &head], until)?;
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
    // A branch without a folder is an empty line: a project keeps thousands of them, and a long answer is refused.
    let format = "--format=%(if)%(worktreepath)%(then)%(objectname) %(refname)%(end)";
    let mut list = vec!["for-each-ref", format];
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

/// Whether the folder and its branch each have a commit of their own. An error when a log cannot be read, or when the
/// folder's has a commit that no branch, no remote branch and not the branch's log has.
fn own_work(path: &Path, reference: &str) -> Result<bool, String> {
    let (own, lost) = own_or_lost(path, reference)?;
    shows_all(lost)?;
    if lost > 0 {
        return Err("the folder has a commit that is on no branch; nothing was removed".into());
    }
    Ok(own)
}

/// Whether both have a commit of their own, and how many of the folder's log are on no branch.
fn own_or_lost(path: &Path, reference: &str) -> Result<(bool, usize), String> {
    let (own, branch) = (log(path, "HEAD", false)?, log(path, reference, false)?);
    let lost = on_no_branch(path, &own, &branch)?.lines().count();
    Ok((own_commit(&own) && own_commit(&branch), lost))
}

/// A log, new to old, each line a commit and git's words. Without its file only a question may `ask_git`, never a proof.
fn log(path: &Path, name: &str, ask_git: bool) -> Result<String, String> {
    let all = whole_log(path, name, ask_git);
    all.ok_or("the folder's log cannot be read whole; nothing was removed".into())
}

/// Reads the file itself: git leaves out what it cannot read, and shows the branch's log when the folder's is empty.
fn whole_log(path: &Path, name: &str, ask_git: bool) -> Option<String> {
    let file = ["logs/", name].concat();
    let file = read(path, &["rev-parse", "--git-path", &file]).ok()?;
    let text = crate::store::read_regular(&path.join(file.trim_end_matches('\n')));
    if ask_git && matches!(&text, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return stored_log(path, name);
    }
    let id = |id: &&str| id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit());
    let entry = |line: &str| {
        let (ids, words) = line.split_once('\t').unwrap_or((line, ""));
        Some([ids.split(' ').nth(1).filter(id)?, words].join(" "))
    };
    let text = String::from_utf8_lossy(&text.ok()?).into_owned();
    let all: Option<Vec<_>> = text.lines().rev().map(entry).collect();
    Some(all?.join("\n"))
}

/// A log without a file: git's newer store (reftable) has it, or there is none and `show` would give the branch's.
fn stored_log(path: &Path, name: &str) -> Option<String> {
    let exists = || {
        let mut ask = crate::process::git_in(path);
        ask.args(["reflog", "exists", name]);
        crate::process::output(ask, GIT).ok()?.status.code()
    };
    // Asked before and after the read, as a log can come or go. Only exit code 1 says that there is none.
    let show = ["reflog", "show", "--format=%H %gs", name];
    match (exists()?, read(path, &show), exists()?) {
        (0, log, 0) => log.ok(),
        (1, _, 1) => Some(String::new()),
        _ => None,
    }
}

/// The commits of the folder's log that no branch, no remote branch and not the branch's log has. An error when there are
/// more than a question shows: nobody can agree to lose what they did not see.
fn only_here(path: &Path, own: &str, branch: &str) -> Result<Vec<String>, String> {
    let all = on_no_branch(path, own, branch)?;
    shows_all(all.lines().count())?;
    Ok(all.lines().map(shown).collect())
}
fn shows_all(lost: usize) -> Result<(), String> {
    if lost > LIST_MAX {
        return Err(
            "over 200 commits are on no branch, too many to show; make a branch for them first; nothing was removed".into(),
        );
    }
    Ok(())
}
fn on_no_branch(path: &Path, own: &str, branch: &str) -> Result<String, String> {
    let ids = |log| str::lines(log).filter_map(|l| l.split(' ').next());
    let mut ask = vec!["log", "--format=%h %s", "--ignore-missing"];
    ask.extend(ids(own));
    ask.extend(["--not", "--branches", "--remotes"]);
    ask.extend(ids(branch));
    let all = read(path, &ask).ok();
    all.ok_or("the folder's log cannot be read whole; nothing was removed".into())
}

/// Whether a commit was made since the branch, or this folder, was put where it is.
fn own_commit(log: &str) -> bool {
    for line in log.lines() {
        let words = line.split_once(' ').map_or("", |(_, words)| words);
        let forward = words.contains(": Fast-forward");
        match words.split_once(':').map(|(action, _)| action) {
            Some("commit" | "commit (amend)" | "commit (merge)" | "rebase (pick)") => return true,
            // A pull's action has the names it was given, and one may end like this.
            Some(a) if a.starts_with("pull ") && a.ends_with(" (pick)") && !forward => return true,
            _ if words.contains("(start): ") => return false, // a rebase moved the branch
            None | Some("branch" | "reset" | "checkout") => return false,
            Some(_) => {}
        }
    }
    false
}
