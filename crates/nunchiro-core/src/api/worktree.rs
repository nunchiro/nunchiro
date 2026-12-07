//! The worktree list's reply-only types: what a list counts, what a remove would lose, a branch the dialog offers, and
//! one auto-clean removal.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// V2-8a: a snapshot at list time. With no upstream, `unpushed` counts the commits not on the project's HEAD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct WorktreeFacts {
    pub uncommitted: u32,
    pub unpushed: u32,
    pub upstream: bool,
}

/// V2-8a: what a remove would lose: `git status --porcelain` lines and unpushed commits (`<sha> <subject>`), each
/// list cut at 200 with its full count; `kept_on` is the branch HEAD is on (`None`: detached, the commits go too).
/// `ignored`: git-ignored files a remove deletes too (`.env`, local config), less the build output `worktree_clean`
/// names (`target/`, `node_modules/`, ...), which can be rebuilt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct WorktreeLoss {
    pub uncommitted: Vec<String>,
    pub unpushed: Vec<String>,
    pub uncommitted_total: u32,
    pub unpushed_total: u32,
    pub kept_on: Option<String>,
    pub ignored: Vec<String>,
    pub ignored_total: u32,
    /// Coordinator 11-11 (v37-git-env R2): the status was past the read cap, so nothing is listed; `uncommitted_total`
    /// is then the entries seen, a lower bound, and the confirm still removes (with `--force`).
    pub too_large: bool,
    /// Ticket 253: the shared paths that are links to the project's own file (`worktree_shared`): listed, not lost, so
    /// they count in no total.
    pub linked: Vec<String>,
}

/// V2.5-61 B8: one branch the New worktree dialog may offer. `name` is the short name (`origin/x` for a remote ref);
/// `branch` the branch name create takes (a remote ref's name after its remote, `team/up/x` is `x`); `in_worktree`: a
/// worktree (the main checkout too) has it checked out. No path is ever carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BranchRef {
    pub name: String,
    pub branch: String,
    pub remote: bool,
    pub in_worktree: bool,
}

/// V2-8a: one auto-clean removal; the branch is kept, so `restore` with these fields is its Undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct WorktreeCleaned {
    pub id: u64,
    pub project: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub label: String,
    pub at_ms: u64,
}
