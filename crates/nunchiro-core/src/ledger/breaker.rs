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
/// open (an open breaker requires owner reset or `agent failover` to another account).
pub fn record_completed_turn(task: &mut Task, root: &str) -> bool {
    if task.watch.breaker_open {
        return false;
    }
    let removed = task.watch.breaker_roots.remove(root).is_some();
    let max = task
        .watch
        .breaker_roots
        .values()
        .copied()
        .max()
        .unwrap_or(0);
    if removed || task.watch.breaker != max {
        task.watch.breaker = max;
        return true;
    }
    false
}

/// Explicitly resets the breaker (owner action or `agent failover` to another account).
pub fn reset(task: &mut Task) -> bool {
    if task.watch.breaker == 0
        && !task.watch.breaker_open
        && task.watch.breaker_roots.is_empty()
        && task.watch.breaker_seen.is_empty()
    {
        return false;
    }
    task.watch.breaker = 0;
    task.watch.breaker_open = false;
    task.watch.breaker_roots.clear();
    task.watch.breaker_seen.clear();
    task.bump_seq();
    true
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
    pub fn record_breaker_seat_crash(&self, seat_id: &str) -> Result<Option<Task>, String> {
        let Some(task) = self.of_seat(seat_id).filter(|t| t.closed.is_none()) else {
            return Ok(None);
        };
        self.record_breaker_failure(&task.id, seat_id, Some(seat_id))
    }

    /// Resets `seat_id`'s lineage streak after a completed turn (fast-path: zero writes when clean).
    pub fn record_breaker_turn(&self, seat_id: &str) -> Result<bool, String> {
        let Some(task) = self.of_seat(seat_id).filter(|t| t.closed.is_none()) else {
            return Ok(false);
        };
        if task.watch.breaker == 0 || task.watch.breaker_open {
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

    /// Explicitly resets the breaker on open `task_id` (owner action or failover to another account).
    pub fn reset_breaker(&self, task_id: &str) -> Result<bool, String> {
        let mut changed = false;
        let _ = self.change_task_with_wakes(task_id, |t, _| {
            if t.closed.is_some() {
                return Ok(false);
            }
            changed = reset(t);
            Ok(changed)
        })?;
        Ok(changed)
    }
}

#[cfg(test)]
#[path = "breaker_tests.rs"]
mod tests;
