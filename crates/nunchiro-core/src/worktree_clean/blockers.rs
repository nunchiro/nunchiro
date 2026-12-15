//! Exact human-readable blocker reasons when auto-clean defers removing a merged worktree.
use crate::api::{Worktree, WorktreeLoss};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use super::{Candidate, loss, merged};

const SAMPLE_MAX: usize = 3;

/// Refusal returned by `Sessions::reserve_path` when a live session runs in the worktree.
pub(crate) const RESERVE_LIVE: &str = "close live worktree sessions first";

/// In-memory per-home auto-clean blocker reasons, replaced wholesale at the end of each pass and
/// cleared when auto-clean is turned off or a worktree is manually removed/forgotten.
static BLOCKERS: Mutex<BTreeMap<PathBuf, BTreeMap<PathBuf, String>>> = Mutex::new(BTreeMap::new());

/// Typed classification of a worktree reservation refusal during an auto-clean pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReserveFailure {
    Stopping,
    LiveSession,
    Busy(String),
}

impl ReserveFailure {
    pub(super) fn classify(err: &str, stopping: bool) -> Self {
        if stopping || err == "core is stopping" {
            Self::Stopping
        } else if err == RESERVE_LIVE {
            Self::LiveSession
        } else {
            Self::Busy(err.to_string())
        }
    }

    pub(super) fn blocker_reason(self) -> Option<String> {
        match self {
            Self::Stopping => None,
            Self::LiveSession => Some("active session running in worktree".into()),
            Self::Busy(err) => Some(format!("worktree busy: {err}")),
        }
    }
}

/// Formats the exact human-readable reason why `loss` prevents auto-clean from removing a merged
/// worktree on `branch`, or `None` when auto-clean would not refuse it.
pub fn describe_loss_blocker(loss: &WorktreeLoss, branch: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if loss.too_large {
        parts.push(format!(
            "dirty working tree (at least {} modified/untracked entries, output truncated)",
            loss.uncommitted_total
        ));
    } else {
        let mut dirty = Vec::new();
        let mut untracked = Vec::new();
        let mut scratch = Vec::new();
        for line in &loss.uncommitted {
            if let Some(rel) = line.strip_prefix("?? ") {
                if is_scratch_rel(rel) {
                    scratch.push(rel.to_string());
                } else {
                    untracked.push(rel.to_string());
                }
            } else {
                let rel = line.get(3..).unwrap_or(line).trim();
                dirty.push(rel.to_string());
            }
        }
        let mut ignored = Vec::new();
        for line in &loss.ignored {
            let rel = line.strip_prefix("!! ").unwrap_or(line);
            if is_scratch_rel(rel) {
                scratch.push(rel.to_string());
            } else {
                ignored.push(rel.to_string());
            }
        }
        let had_uncommitted = !dirty.is_empty() || !untracked.is_empty() || !scratch.is_empty();
        push_category(&mut parts, "dirty working tree", &dirty, 0);
        push_category(&mut parts, "untracked files", &untracked, 0);
        let extra_uncommitted = overflow(loss.uncommitted_total, loss.uncommitted.len());
        if extra_uncommitted > 0 {
            if had_uncommitted {
                parts.push(format!("+{extra_uncommitted} more uncommitted changes"));
            } else {
                parts.push(format!("{extra_uncommitted} uncommitted changes"));
            }
        }
        push_category(&mut parts, ".scratch/ leftovers", &scratch, 0);
        let extra_ignored = overflow(loss.ignored_total, loss.ignored.len());
        if !ignored.is_empty() {
            push_category(&mut parts, "ignored files", &ignored, extra_ignored);
        } else if extra_ignored > 0 {
            parts.push(format!("+{extra_ignored} more ignored files"));
        }
    }
    // A detached HEAD or another branch only blocks auto-clean when there are unpushed commits that
    // the kept branch ref cannot protect; a clean detached HEAD with 0 unpushed commits is removable.
    if loss.unpushed_total > 0 && loss.kept_on.as_deref() != Some(branch) {
        let n = loss.unpushed_total;
        let commits = if n == 1 { "commit" } else { "commits" };
        match loss.kept_on.as_deref() {
            None => parts.push(format!(
                "detached HEAD with {n} unpushed {commits} (expected branch {branch})"
            )),
            Some(other) => parts.push(format!(
                "checked out on branch {other} with {n} unpushed {commits} (expected {branch})"
            )),
        }
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Formats a reservation failure into a concise human-readable blocker reason, or `None` when stopping.
pub(super) fn describe_reserve_blocker(err: &str, stopping: bool) -> Option<String> {
    ReserveFailure::classify(err, stopping).blocker_reason()
}

fn is_scratch_rel(rel: &str) -> bool {
    rel.trim_end_matches('/')
        .split('/')
        .any(|part| part == ".scratch")
}

fn overflow(total: u32, listed: usize) -> usize {
    (total as usize).saturating_sub(listed)
}

fn push_category(out: &mut Vec<String>, label: &str, items: &[String], extra_unlisted: usize) {
    if items.is_empty() {
        return;
    }
    let shown: Vec<&str> = items.iter().take(SAMPLE_MAX).map(String::as_str).collect();
    let more = items.len().saturating_sub(SAMPLE_MAX) + extra_unlisted;
    if more > 0 {
        out.push(format!("{label}: {} (+{more} more)", shown.join(", ")));
    } else {
        out.push(format!("{label}: {}", shown.join(", ")));
    }
}

/// Returns the latest recorded in-memory auto-clean blocker reason for `path` in `home`, if any.
pub fn blocker_reason_for(home: &Path, path: &Path) -> Option<String> {
    BLOCKERS
        .lock()
        .ok()?
        .get(home)
        .and_then(|by_path| by_path.get(path))
        .cloned()
}

/// Replaces the in-memory blocker map for `home` wholesale with `deferred`.
pub(super) fn replace_blockers(home: &Path, deferred: &BTreeMap<PathBuf, String>) {
    let Ok(mut map) = BLOCKERS.lock() else {
        return;
    };
    if deferred.is_empty() {
        map.remove(home);
    } else {
        map.insert(home.to_path_buf(), deferred.clone());
    }
}

/// Clears all in-memory auto-clean blocker entries for `home` (e.g. when auto-clean is turned off).
pub fn clear_home_blockers(home: &Path) {
    if let Ok(mut map) = BLOCKERS.lock() {
        map.remove(home);
    }
}

/// Clears any in-memory auto-clean blocker entry for a manually removed or forgotten worktree `path`.
pub fn clear_blocker_for(home: &Path, path: &Path) {
    let Ok(mut map) = BLOCKERS.lock() else {
        return;
    };
    if let Some(by_path) = map.get_mut(home) {
        by_path.remove(path);
        if by_path.is_empty() {
            map.remove(home);
        }
    }
}

/// Logs any newly deferred or changed blocker reason once and updates the in-memory map for `home`.
pub(super) fn finalize_pass(
    home: &Path,
    list: &[Worktree],
    prev: &BTreeMap<PathBuf, String>,
    next: &BTreeMap<PathBuf, String>,
) {
    for (path, reason) in next {
        if prev.get(path) != Some(reason) {
            let branch = list
                .iter()
                .find(|w| &w.path == path)
                .map(|w| w.branch.as_str())
                .unwrap_or("?");
            eprintln!(
                "worktree auto-clean deferred {} ({branch}): {reason}",
                path.display()
            );
        }
    }
    replace_blockers(home, next);
}

/// Evaluates every non-missing worktree in `list`, returning auto-clean candidates plus exact blocker
/// reasons for merged worktrees that cannot currently be auto-cleaned.
pub(super) fn evaluate_candidates(
    list: &[Worktree],
    running: &[PathBuf],
    stop: &dyn Fn() -> bool,
) -> (Vec<Candidate>, BTreeMap<PathBuf, String>) {
    let mut candidates = Vec::new();
    let mut deferred = BTreeMap::new();
    for w in list.iter().filter(|w| !w.missing) {
        let uncommitted = w.facts.as_ref().map_or(1, |f| f.uncommitted);
        let is_running = running.iter().any(|r| r.starts_with(&w.path));
        if stop() {
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: false,
                uncommitted,
                running: is_running,
            });
            continue;
        }
        // Check cheap conditions first so active-session or unreadable worktrees never run `loss()`.
        if is_running {
            if merged(&w.project, &w.branch) {
                deferred.insert(w.path.clone(), "active session running in worktree".into());
            }
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: false,
                uncommitted,
                running: true,
            });
            continue;
        }
        if w.facts.is_none() {
            if merged(&w.project, &w.branch) {
                deferred.insert(
                    w.path.clone(),
                    "could not inspect worktree git status".into(),
                );
            }
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: false,
                uncommitted,
                running: false,
            });
            continue;
        }
        if !merged(&w.project, &w.branch) {
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: false,
                uncommitted,
                running: false,
            });
            continue;
        }
        let blocker = match loss(&w.path, &w.project) {
            Ok(l) => describe_loss_blocker(&l, &w.branch),
            Err(e) => Some(format!("could not inspect worktree changes: {e}")),
        };
        if let Some(reason) = blocker {
            deferred.insert(w.path.clone(), reason);
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: false,
                uncommitted,
                running: false,
            });
        } else {
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: true,
                uncommitted,
                running: false,
            });
        }
    }
    (candidates, deferred)
}

#[cfg(test)]
#[path = "blockers_tests.rs"]
mod tests;
