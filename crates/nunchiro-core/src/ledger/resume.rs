//! Where the last writer of a task stopped, read from its folder now. Nothing is stored and nothing in the folder changes.
use super::*;
use std::time::Duration;

/// The longest that a start waits for git.
pub(crate) const LIMIT: Duration = Duration::from_secs(5);

/// The text for the next writer, and the same without its two lists.
pub(crate) struct Block {
    pub full: String,
    pub short: String,
}

pub(crate) fn of(home: &Path, task: &Task, seat: &Seat) -> Option<Block> {
    let _ = (home, task, seat);
    None
}

/// The folder that a writer works in.
pub(crate) fn folder<'a>(task: &'a Task, seat: &'a Seat) -> &'a Path {
    let own = seat.worktree.as_ref().or(task.worktrees.first());
    own.unwrap_or(&task.place)
}

pub(crate) fn read(home: &Path, task: &Task, dir: &Path, limit: Duration) -> Block {
    let _ = (home, task, dir, limit);
    Block {
        full: String::new(),
        short: String::new(),
    }
}

impl View {
    /// What only `task show` reads.
    pub(super) fn show(&mut self, home: &Path, package: package::Package) {
        let _ = home;
        self.package = Some(package);
    }
}
