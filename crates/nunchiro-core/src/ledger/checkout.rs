//! Which branch a project's checkout is on, and whether that is its default branch.

use std::path::Path;

/// One line of git's answer about `project`; `None` when it does not read or is empty.
fn git_line(project: &Path, args: &[&str]) -> Option<String> {
    crate::process::git_read(project, args, std::time::Duration::from_secs(10))
        .ok()
        .map(|o| String::from_utf8_lossy(&o).trim().to_string())
        .filter(|l| !l.is_empty())
}

/// The branch the project's checkout is on; `None` for a detached HEAD or an unreadable checkout.
pub(crate) fn current_branch(project: &Path) -> Option<String> {
    // The full ref, cut here: a short name is `heads/main` beside a tag `main`, and cut inside a character before git 2.40.
    let head = git_line(project, &["symbolic-ref", "--quiet", "HEAD"])?;
    head.strip_prefix("refs/heads/").map(String::from)
}

/// The branch the checkout is on while that branch's tip is `commit`, a commit the caller already read: one name for
/// the line of commits it checks. `None` for a detached HEAD, or a checkout that moved since `commit` was read.
pub(crate) fn branch_at(project: &Path, commit: &str) -> Option<String> {
    let branch = current_branch(project)?;
    let tip = format!("refs/heads/{branch}^{{commit}}");
    (git_line(project, &["rev-parse", "--verify", "--quiet", &tip])? == commit).then_some(branch)
}

/// Whether `branch` is a default branch by its name alone: `main`, `master` or origin's.
pub(crate) fn default_by_name(project: &Path, branch: &str) -> bool {
    ["main", "master"].contains(&branch)
        || crate::auto_pull::origin_default(project).is_ok_and(|d| d == branch)
}

/// The project checkout's branch, and whether it is the default one: `main` or `master`, the one `default_branch`
/// names, or, when that is in doubt, whatever is checked out (so the card stays). None for a detached HEAD or an
/// unreadable checkout. `remembered`: `Ledger::home_branch`.
pub(crate) fn checkout_branch(project: &Path, remembered: Option<&str>) -> Option<(String, bool)> {
    let branch = current_branch(project)?;
    let main = ["main", "master"].contains(&branch.as_str())
        || default_branch(project, remembered).is_none_or(|d| d == branch);
    Some((branch, main))
}

/// The project's default branch by name: origin's (`origin/HEAD`) when there is one; else the branch the checkout was
/// on at the user's first rule for the place (`remembered`, kept in the core's home); else git's `init.defaultBranch`.
/// A remembered or configured name counts only while a local branch of that name exists: a default branch that was
/// renamed leaves none. `None` is doubt, and a caller in doubt takes the checked-out branch for the default one.
fn default_branch(project: &Path, remembered: Option<&str>) -> Option<String> {
    if let Ok(origin) = crate::auto_pull::origin_default(project) {
        return Some(origin);
    }
    let named = match remembered {
        Some(branch) => branch.to_string(),
        None => git_line(project, &["config", "--get", "init.defaultBranch"])?,
    };
    let local = format!("refs/heads/{named}");
    git_line(project, &["rev-parse", "--verify", "--quiet", &local]).map(|_| named)
}

/// The project checkout's branch a coordinator may merge reviewed task work into: a named branch that is not the
/// default one.
#[cfg(test)]
pub(crate) fn working_branch(project: &Path, remembered: Option<&str>) -> Option<String> {
    checkout_branch(project, remembered)
        .filter(|(_, main)| !main)
        .map(|(b, _)| b)
}
