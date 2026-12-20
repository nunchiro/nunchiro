//! ORCH-2 §2.3 (K7, O2-10): 3-strike start breaker per lineage (`follows` root).
//!
//! 3 consecutive failed starts or crashes in one lineage with no completed turn between them set
//! `task.watch.breaker_open = true`, putting the item into `needs_you` and blocking automated
//! replacement/restart. A seat's own `task settle --outcome failed` does not count. Any completed
//! turn in that lineage resets its consecutive count while the breaker is closed. Once open, only
//! the owner (explicit reset / owner launch) or one `agent failover` to another account resets it.
use super::Ledger;
use super::item::{Seat, Task};
use super::links::lineage_root;
use std::collections::HashMap;

/// K7 (§2.3): consecutive failed starts or crashes in one lineage that open the start breaker.
pub const BREAKER_STRIKES: u8 = 3;
/// Cap on deduplicated crashed session IDs stored in `Watch.breaker_seen`.
const SEEN_KEPT: usize = 32;

/// Refusal error string when the start breaker is open on a task.
pub fn open_refusal(task_id: &str) -> String {
    format!(
        "start_breaker_open: {BREAKER_STRIKES} consecutive start failures on task {task_id}; \
         reset as owner (`nunchiro task resume {task_id}`) or run `nunchiro agent failover <seat> --account <label>`"
    )
}

/// Resolves the `follows` lineage root for `seat_id` on `task` (falls back to `seat_id` if absent).
pub fn seat_lineage_root(task: &Task, seat_id: &str) -> String {
    let index: HashMap<&str, (usize, &Seat)> = task
        .seats
        .iter()
        .enumerate()
        .map(|(i, s)| (s.session.as_str(), (i, s)))
        .collect();
    lineage_root(seat_id, &index)
}

/// True when a start error reflects an actual launch/process failure rather than an intentional
/// policy or invariant refusal (so forbidden-flag retries cannot DoS the breaker).
pub fn is_breaker_launch_failure(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    !(lower.starts_with("skipped")
        || lower.starts_with("depth_limit:")
        || lower.starts_with("caps_")
        || lower.starts_with("start_breaker_open:")
        || lower.starts_with("checkout_unresolved")
        || lower.starts_with("failover_")
        || lower.contains("one writer per task")
        || lower.contains("safety limit")
        || lower.contains("outside session grants")
        || lower.contains("operation not granted")
        || crate::api::RefusalCode::parse(err).is_some())
}

/// Records one failed start or crash for `root` on `task`. Returns `(changed, just_opened)`.
pub fn record_failure(task: &mut Task, root: &str, seen_id: Option<&str>) -> (bool, bool) {
    if let Some(sid) = seen_id {
        if task.watch.breaker_seen.iter().any(|s| s == sid) {
            return (false, false);
        }
        task.watch.breaker_seen.push(sid.to_string());
        let extra = task.watch.breaker_seen.len().saturating_sub(SEEN_KEPT);
        if extra > 0 {
            task.watch.breaker_seen.drain(..extra);
        }
    }
    let next_count = {
        let count = task
            .watch
            .breaker_roots
            .entry(root.to_string())
            .or_default();
        *count = count.saturating_add(1);
        *count
    };
    let max = task
        .watch
        .breaker_roots
        .values()
        .copied()
        .max()
        .unwrap_or(next_count);
    task.watch.breaker = max;
    let just_opened = max >= BREAKER_STRIKES && !task.watch.breaker_open;
    if max >= BREAKER_STRIKES {
        task.watch.breaker_open = true;
    }
    task.bump_seq();
    (true, just_opened)
}

/// Resets `root`'s consecutive failure streak on a completed turn, unless the breaker is already
/// open (an open breaker requires owner reset or `agent failover` to another account). Only a
/// completed turn in the tripped lineage clears `breaker_failover_used`.
pub fn record_completed_turn(task: &mut Task, root: &str) -> bool {
    if task.watch.breaker_open {
        return false;
    }
    let removed = task.watch.breaker_roots.remove(root).is_some();
    let same_lineage = task
        .watch
        .breaker_failover_root
        .as_deref()
        .is_none_or(|r| r == root);
    let cleared_failover = if same_lineage && task.watch.breaker_failover_used {
        task.watch.breaker_failover_used = false;
        task.watch.breaker_failover_root = None;
        true
    } else {
        false
    };
    let max = task
        .watch
        .breaker_roots
        .values()
        .copied()
        .max()
        .unwrap_or(0);
    if removed || cleared_failover || task.watch.breaker != max {
        task.watch.breaker = max;
        return true;
    }
    false
}

fn reset_inner(task: &mut Task, clear_failover_used: bool) -> bool {
    let has_breaker_ask = task
        .ask
        .as_ref()
        .is_some_and(|a| a.id.starts_with("breaker-"));
    let clears_used = clear_failover_used
        && (task.watch.breaker_failover_used || task.watch.breaker_failover_root.is_some());
    if task.watch.breaker == 0
        && !task.watch.breaker_open
        && !clears_used
        && task.watch.breaker_roots.is_empty()
        && task.watch.breaker_seen.is_empty()
        && !has_breaker_ask
    {
        return false;
    }
    task.watch.breaker = 0;
    task.watch.breaker_open = false;
    if clear_failover_used {
        task.watch.breaker_failover_used = false;
        task.watch.breaker_failover_root = None;
    }
    task.watch.breaker_roots.clear();
    task.watch.breaker_seen.clear();
    if has_breaker_ask {
        task.ask = None;
    }
    task.bump_seq();
    true
}

/// Explicitly resets the breaker (owner action, also clearing any open `breaker-*` ask).
pub fn reset(task: &mut Task) -> bool {
    reset_inner(task, true)
}

/// Resets the breaker on account failover (§2.3: at most ONE non-owner failover reset per open
/// breaker until a completed turn in the tripped lineage or explicit owner reset clears it).
pub fn reset_by_failover(task: &mut Task, root: &str, is_owner: bool) -> Result<bool, String> {
    if is_owner {
        return Ok(reset(task));
    }
    if task.watch.breaker_open {
        if task.watch.breaker_failover_used {
            return Err(open_refusal(&task.id));
        }
        let tripped_root = task
            .watch
            .breaker_roots
            .iter()
            .max_by_key(|(_, c)| *c)
            .map(|(r, _)| r.clone())
            .unwrap_or_else(|| root.to_string());
        let changed = reset_inner(task, false);
        task.watch.breaker_failover_used = true;
        task.watch.breaker_failover_root = Some(tripped_root);
        return Ok(changed);
    }
    // Non-owner failover while the breaker is closed never clears `breaker_failover_used`.
    Ok(reset_inner(task, false))
}

impl Ledger {
    /// Records one failed start on open `task_id` for `seat_or_root`. Returns `Ok(Some(task))`
    /// only when this failure transitioned `breaker_open` from `false` to `true`.
    pub fn record_breaker_failure(
        &self,
        task_id: &str,
        seat_or_root: &str,
        seen_id: Option<&str>,
    ) -> Result<Option<Task>, String> {
        let mut opened = false;
        let task = self.change_task_with_wakes(task_id, |t, _| {
            if t.closed.is_some() {
                return Ok(false);
            }
            let root = seat_lineage_root(t, seat_or_root);
            let (changed, just_opened) = record_failure(t, &root, seen_id);
            opened = just_opened;
            Ok(changed)
        })?;
        Ok(opened.then_some(task))
    }

    /// Records a crash/failed exit (with no completed turn) for `seat_id` on its open task, if any.
    /// Returns `(matched_open_task, just_opened_task)` so callers only mark `seat_id` seen when
    /// it actually matched an open task (preventing fast startup crashes before `assign` from being dropped).
    pub fn record_breaker_seat_crash_matched(
        &self,
        seat_id: &str,
    ) -> Result<(bool, Option<Task>), String> {
        let Some(task) = self.of_seat(seat_id).filter(|t| t.closed.is_none()) else {
            return Ok((false, None));
        };
        let opened = self.record_breaker_failure(&task.id, seat_id, Some(seat_id))?;
        Ok((true, opened))
    }

    /// Records a crash/failed exit (with no completed turn) for `seat_id` on its open task, if any.
    pub fn record_breaker_seat_crash(&self, seat_id: &str) -> Result<Option<Task>, String> {
        Ok(self.record_breaker_seat_crash_matched(seat_id)?.1)
    }

    /// Resets `seat_id`'s lineage streak after a completed turn (fast-path: zero writes when clean).
    pub fn record_breaker_turn(&self, seat_id: &str) -> Result<bool, String> {
        let Some(task) = self.of_seat(seat_id).filter(|t| t.closed.is_none()) else {
            return Ok(false);
        };
        if (task.watch.breaker == 0 && !task.watch.breaker_failover_used) || task.watch.breaker_open
        {
            return Ok(false);
        }
        let mut changed = false;
        let _ = self.change_task_with_wakes(&task.id, |t, _| {
            if t.closed.is_some() {
                return Ok(false);
            }
            let root = seat_lineage_root(t, seat_id);
            changed = record_completed_turn(t, &root);
            Ok(changed)
        })?;
        Ok(changed)
    }

    /// An explicit owner reset also clears the rolling window.
    pub fn reset_breaker(&self, task_id: &str) -> Result<bool, String> {
        self.reset_starts(task_id, true)
    }

    /// An owner assignment resumes a paused place. Ordinary assignments
    /// (including each seat of a plan) must not erase a healthy window.
    pub(crate) fn resume_staffing(&self, task_id: &str) -> Result<bool, String> {
        self.reset_starts(task_id, false)
    }

    fn reset_starts(&self, task_id: &str, explicit: bool) -> Result<bool, String> {
        let mut changed = false;
        let _ = self.change_task_with_wakes(task_id, |t, _| {
            if t.closed.is_some() {
                return Ok(false);
            }
            let cleared = self.clear_place_starts(&t.place, explicit)?;
            let task_changed = reset(t);
            changed = task_changed || cleared;
            Ok(task_changed)
        })?;
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "breaker_tests.rs"]
mod tests;
