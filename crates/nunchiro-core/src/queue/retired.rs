//! Q6 upgrade (NT-08): persisted retired-budget notice helpers on `Queue`.
use super::*;

impl Queue {
    /// Records `retired_budget` newly retired pending budget cap cards on load, merging with any prior persisted
    /// count so a restart before the user reads their Digest preserves the notice.
    pub(super) fn record_retired_budget(&mut self, retired_budget: usize) {
        if retired_budget == 0 {
            return;
        }
        let count = self
            .disk
            .retired_budget
            .map_or(0, |(_, prev)| prev)
            .saturating_add(retired_budget);
        self.disk.retired_budget = Some((now_ms(), count));
    }

    /// Q6 upgrade (NT-08): `(at_ms, count)` of pending budget cap cards retired on load, persisted across
    /// core restarts until the Digest watermark passes `at_ms`.
    pub(crate) fn retired_budget(&self) -> Option<(u64, usize)> {
        self.disk.retired_budget
    }

    /// Q6 upgrade (NT-08): clears the persisted retired-budget notice once the Digest's `since` watermark has
    /// advanced past its timestamp (`since > at_ms`).
    pub(crate) fn clear_retired_budget_before(&mut self, since: u64) -> Result<(), String> {
        if self.disk.retired_budget.is_some_and(|(at, _)| since > at) {
            self.disk.retired_budget = None;
            self.save()?;
        }
        Ok(())
    }
}
