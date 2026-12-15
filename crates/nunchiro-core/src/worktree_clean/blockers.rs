//! Exact human-readable blocker reasons when auto-clean defers removing a merged worktree.
use crate::api::{Worktree, WorktreeLoss};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use super::{Candidate, loss, merged};

const BLOCKERS_FILE: &str = "worktree-clean-blockers.json";
const SAMPLE_MAX: usize = 3;

/// Formats the exact human-readable reason why `loss` prevents auto-clean from removing a merged
/// worktree on `branch`, or `None` when the worktree is clean and on `branch`.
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
        push_category(&mut parts, "dirty working tree", &dirty, 0);
        push_category(
            &mut parts,
            "untracked files",
            &untracked,
            overflow(loss.uncommitted_total, loss.uncommitted.len()),
        );
        push_category(&mut parts, ".scratch/ leftovers", &scratch, 0);
        push_category(
            &mut parts,
            "ignored files",
            &ignored,
            overflow(loss.ignored_total, loss.ignored.len()),
        );
    }
    if loss.kept_on.as_deref() != Some(branch) {
        match loss.kept_on.as_deref() {
            None => parts.push(format!("detached HEAD (expected branch {branch})")),
            Some(other) => parts.push(format!("checked out on branch {other} (expected {branch})")),
        }
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Formats a reservation failure into a concise human-readable blocker reason.
pub(super) fn describe_reserve_blocker(err: &str) -> String {
    if err.contains("live") {
        "active session running in worktree".into()
    } else {
        format!("worktree busy: {err}")
    }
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

/// Reads the persisted auto-clean blocker map for `home` (fail-closed: missing, link, or corrupt -> empty).
fn load_map(home: &Path) -> BTreeMap<PathBuf, String> {
    let path = home.join(BLOCKERS_FILE);
    let Ok(bytes) = crate::store::read_regular(&path) else {
        return BTreeMap::new();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// Persists `map` to `<home>/worktree-clean-blockers.json`, or removes the file when empty.
fn write_map(home: &Path, map: &BTreeMap<PathBuf, String>) {
    let path = home.join(BLOCKERS_FILE);
    if map.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(map) {
        let _ = crate::store::atomic_write(&path, &bytes);
    }
}

/// Returns the latest recorded auto-clean blocker reason for `path` in `home`, if any.
pub fn blocker_reason_for(home: &Path, path: &Path) -> Option<String> {
    load_map(home).remove(path)
}

/// Syncs `deferred` into `<home>/worktree-clean-blockers.json`, dropping any `listed` path that is
/// no longer blocked and preserving entries for paths outside this list.
pub(super) fn sync_blockers(home: &Path, listed: &[PathBuf], deferred: &BTreeMap<PathBuf, String>) {
    let mut map = load_map(home);
    let before = map.clone();
    for path in listed {
        map.remove(path);
    }
    for (path, reason) in deferred {
        map.insert(path.clone(), reason.clone());
    }
    if map != before {
        write_map(home, &map);
    }
}

/// Clears previously recorded blocker entries for `paths` when auto-clean is disabled.
pub(super) fn clear_blockers(home: &Path, paths: &BTreeMap<PathBuf, String>) {
    if paths.is_empty() {
        return;
    }
    let mut map = load_map(home);
    let before = map.len();
    for path in paths.keys() {
        map.remove(path);
    }
    if map.len() != before {
        write_map(home, &map);
    }
}

/// Logs any newly deferred or changed blocker reason once so operators see why auto-clean skipped a worktree.
pub(super) fn finalize_pass(
    home: &Path,
    list: &[Worktree],
    prev: &BTreeMap<PathBuf, String>,
    next: &BTreeMap<PathBuf, String>,
) {
    let listed: Vec<PathBuf> = list.iter().map(|w| w.path.clone()).collect();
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
    sync_blockers(home, &listed, next);
}

/// Evaluates a single due worktree right before removal, returning `Ok(excuse)` when clean or `Err(reason)`.
pub(super) fn check_due_loss(
    path: &Path,
    project: &Path,
    branch: &str,
) -> Result<WorktreeLoss, String> {
    let l = loss(path, project).map_err(|e| format!("could not inspect worktree changes: {e}"))?;
    if let Some(reason) = describe_loss_blocker(&l, branch) {
        return Err(reason);
    }
    Ok(l)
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
        let is_merged = !stop() && merged(&w.project, &w.branch);
        let blocker = if !is_merged {
            None
        } else if is_running {
            Some("active session running in worktree".to_string())
        } else if w.facts.is_none() {
            Some("could not inspect worktree git status".to_string())
        } else {
            match loss(&w.path, &w.project) {
                Ok(l) => describe_loss_blocker(&l, &w.branch),
                Err(e) => Some(format!("could not inspect worktree changes: {e}")),
            }
        };
        if let Some(reason) = blocker {
            deferred.insert(w.path.clone(), reason);
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: false,
                uncommitted,
                running: is_running,
            });
        } else {
            candidates.push(Candidate {
                path: w.path.clone(),
                merged: is_merged,
                uncommitted,
                running: is_running,
            });
        }
    }
    (candidates, deferred)
}
