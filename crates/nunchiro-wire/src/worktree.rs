//! The worktree list's reply-only types: what a list counts, what a remove would lose, a branch the dialog offers, and
//! one auto-clean removal.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// V2-8a: a snapshot at list time. With no upstream, `unpushed` counts the commits not on the project's HEAD.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WorktreeFacts {
    pub uncommitted: u32,
    pub unpushed: u32,
    pub upstream: bool,
    /// Exact human-readable reason why auto-clean deferred removing this merged worktree, if blocked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_clean_blocked: Option<String>,
    /// The core's proof that the folder's work is merged; absent when it is not, or when that is unsure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<MergedWork>,
    /// Commits that neither the default branch as last fetched nor the project's checkout has, or that only this
    /// folder's log has. Absent when they were not counted (git below 2.41, or a repository that takes too long).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead: Option<u32>,
    /// When the folder was made (epoch ms); absent where the file system does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_at: Option<u64>,
}

/// Merged work: the proved commit, and the pull request whose last commit it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MergedWork {
    pub tip: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<u64>,
}

/// V2-8a: what a remove would lose: `git status --porcelain` lines and unpushed commits (`<sha> <subject>`), each
/// list cut at 200 with its full count; `kept_on` is the branch HEAD is on (`None`: detached, the commits go too).
/// `ignored`: git-ignored files a remove deletes too (`.env`, local config), less the build output `worktree_clean`
/// names (`target/`, `node_modules/`, ...), which can be rebuilt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BranchRef {
    pub name: String,
    pub branch: String,
    pub remote: bool,
    pub in_worktree: bool,
}

/// V2-8a: one auto-clean removal; the branch is kept, so `restore` with these fields is its Undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WorktreeCleaned {
    pub id: u64,
    pub project: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub label: String,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Worktree {
    pub project: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub label: String,
    #[serde(default)]
    pub missing: bool,
    /// v1a-16: session id of the token caller that created it; owner-created records have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    /// Ticket 990: the lead (team.rs teammate id) whose team this worktree is in: set when the lead's seat or one of
    /// its workers creates it, or when the owner hands it over; absent for an independent worktree. A teammate id,
    /// not a session id, so the team outlives the lead's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    /// V2-8a: counted at list time for the reply only (never stored); absent for a missing folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<WorktreeFacts>,
    /// v25f: the worktree root the folder was made under (the setting may change since). A record from before has none
    /// and is stamped with that time's root on the next run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<PathBuf>,
    /// Ticket 374: on the worktree a create just made from origin's default branch when the fetch failed: that branch,
    /// as last fetched, was used (the window's toast). The reply only, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_base: Option<String>,
    /// Ticket 253: on the worktree a create just made, the shared paths (and the sparse preset) that failed, each as
    /// `<path>: <reason>` (the window's create line). The reply only, never stored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_failed: Vec<String>,
    /// Ticket 991 (Q7 point 1): the branch has the name Nunchiro generated (`wt-xxxx`: a create with no name typed),
    /// so the first title of a session in the folder may name it, once (`WorktreePlan::apply_titles`). Stored;
    /// cleared at that title whatever comes of it, and omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_branch: bool,
}
