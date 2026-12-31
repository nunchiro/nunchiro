//! Which branch a project's checkout is on, and whether it counts as its default branch.
//!
//! Everything git says here is a session's to write (HEAD, tags, `origin/HEAD`, the repository's config). So git only
//! ever adds a branch that counts as the default one; the default branch the user named (`Place.default_branch`, kept
//! in the core's home) is the one thing that lets another branch be a working branch.

use std::path::Path;

/// One line of git's answer about `project`; `None` when it does not read or is empty. Only the line end goes: a branch
/// name may end in a no-break space, and it is another branch than the one without.
fn git_line(project: &Path, args: &[&str]) -> Option<String> {
    crate::process::git_read(project, args, std::time::Duration::from_secs(10))
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o)
                .trim_end_matches('\n')
                .to_string()
        })
        .filter(|l| !l.is_empty())
}

/// The branch the project's checkout is on; `None` for a detached HEAD or an unreadable checkout.
pub(crate) fn current_branch(project: &Path) -> Option<String> {
    // The full ref, cut here: a short name is `heads/main` beside a tag `main`, and cut inside a character before
    // git 2.40.
    let head = git_line(project, &["symbolic-ref", "--quiet", "HEAD"])?;
    head.strip_prefix("refs/heads/").map(String::from)
}

/// The commit of the local branch `branch`; `None` when there is no such branch.
pub(crate) fn branch_tip(project: &Path, branch: &str) -> Option<String> {
    // `show-ref --verify` takes the one ref of this whole name. `rev-parse` falls back to a tag of that name
    // (`refs/tags/refs/heads/x`) once the branch is gone.
    let full = format!("refs/heads/{branch}");
    let line = git_line(project, &["show-ref", "--verify", &full])?;
    line.split_whitespace().next().map(String::from)
}

/// The branch the checkout is on while that branch's tip is `commit`, a commit the caller already read: one name for
/// the line of commits it checks. `None` for a detached HEAD, or a checkout that moved since `commit` was read.
pub(crate) fn branch_at(project: &Path, commit: &str) -> Option<String> {
    let branch = current_branch(project)?;
    (branch_tip(project, &branch)? == commit).then_some(branch)
}

/// Whether `branch` is a default branch by its name alone: `main`, `master` or origin's.
/// Uses ASCII case-insensitive matching so case-only aliases on macOS (`core.ignorecase=true`, e.g. `Main` or
/// `Master`) still count as the default branch (NT-06).
pub(crate) fn default_by_name(project: &Path, branch: &str) -> bool {
    ["main", "master"]
        .iter()
        .any(|d| d.eq_ignore_ascii_case(branch))
        || crate::auto_pull::origin_default(project).is_ok_and(|d| d.eq_ignore_ascii_case(branch))
}

/// Whether git's `init.defaultBranch`, at any level, names `branch`.
fn configured_default(project: &Path, branch: &str) -> bool {
    git_line(project, &["config", "--get-all", "init.defaultBranch"])
        .is_some_and(|all| all.lines().any(|l| l.eq_ignore_ascii_case(branch)))
}

/// The project checkout's branch, and whether it counts as the default one. It does unless the user named another
/// branch that exists (`named`) and neither its name (`default_by_name`) nor git's config claims this one. With none
/// named, or the named one renamed away, whatever is checked out counts, so "Into main: ask me" decides. None for a
/// detached HEAD or an unreadable checkout.
pub(crate) fn checkout_branch(project: &Path, named: Option<&str>) -> Option<(String, bool)> {
    let branch = current_branch(project)?;
    let working = named
        .is_some_and(|d| !d.eq_ignore_ascii_case(&branch) && branch_tip(project, d).is_some())
        && !default_by_name(project, &branch)
        && !configured_default(project, &branch);
    Some((branch, !working))
}

/// The project checkout's branch a coordinator may merge reviewed task work into: a named branch that is not the
/// default one.
#[cfg(test)]
pub(crate) fn working_branch(project: &Path, named: Option<&str>) -> Option<String> {
    checkout_branch(project, named)
        .filter(|(_, main)| !main)
        .map(|(b, _)| b)
}
