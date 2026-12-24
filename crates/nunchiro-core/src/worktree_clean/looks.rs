//! When the auto-clean task asks git about the worktrees.
use super::Cleaner;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// How often the auto-clean looks: a look asks git about every worktree. So a folder goes 10 to 15 minutes after its merge.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How often it reads what needs no git: the setting, the running sessions, the setup asks of folders that are gone.
pub(super) const TICK: Duration = Duration::from_secs(30);

impl Cleaner {
    /// Whether the tick at `at` looks. Between two looks a folder where a session runs still starts its delay again.
    /// Off always looks (`pass` then only forgets, with no git), so turning it on looks at the next tick.
    pub(super) fn looks(&mut self, on: bool, at: Instant, running: &[PathBuf]) -> bool {
        if on && self.next_look.is_some_and(|next| at < next) {
            self.seen
                .retain(|p, _| !running.iter().any(|r| r.starts_with(p)));
            return false;
        }
        self.next_look = on.then(|| at + LOOK_EVERY);
        true
    }
}

#[cfg(test)]
#[path = "looks_tests.rs"]
mod tests;
