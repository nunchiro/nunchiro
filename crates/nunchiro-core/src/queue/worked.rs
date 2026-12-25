//! How long a session worked: the time of a turn without the time that the turn waited for a person or another agent.
use super::{Queue, State, waits};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Worked {
    /// When the open turn began by its own record (ms); 0: `Attention.working_since` says it. A transcript can be read
    /// long after the turn, and `working_since` is the time of that reading.
    from: u64,
    /// When the wait that is open now began (ms); 0: none is open.
    wait_from: u64,
    /// What the turn waited in its ended waits (ms).
    waited: u64,
    /// The work of the ended turns that nobody took yet (ms).
    ended: Option<u64>,
}

impl Worked {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `last`: when the session last stopped. A transcript found late tells a turn again that a hook has ended.
    pub(super) fn begin(&mut self, asked: u64, last: u64) {
        self.from = asked.max(last);
    }

    fn wait(&mut self, open: bool, at: u64) {
        match (open, self.wait_from) {
            (true, 0) => self.wait_from = at,
            (false, from) if from > 0 => {
                self.waited = self.waited.saturating_add(at.saturating_sub(from));
                self.wait_from = 0;
            }
            _ => {}
        }
    }

    pub(super) fn end(&mut self, since: u64, at: u64) {
        self.wait(false, at);
        let since = match std::mem::take(&mut self.from) {
            0 => since,
            from => from,
        };
        let waited = std::mem::take(&mut self.waited);
        if since > 0 {
            let turn = at.saturating_sub(since).saturating_sub(waited);
            self.ended = Some(self.ended.unwrap_or(0).saturating_add(turn));
        }
    }
}

/// The session ended in the middle of a turn. Its work stopped at its last sign of life (`seen`: its output), not at this
/// call: that can come hours later, when the core starts again.
pub(super) fn cut(s: &mut State, seen: u64) {
    if s.attention.working {
        let at = match s.stop_pending {
            true => s.stop_at,
            false => s.attention.last_activity.max(seen),
        };
        s.worked.end(s.attention.working_since, at);
    }
}

/// The one place that sets `Attention.waiting` from the open items, so no wait is missed.
pub(super) fn set_waiting(s: &mut State, at: u64) {
    s.attention.waiting = waits(&s.items);
    s.worked
        .wait(s.attention.waiting && s.attention.working, at);
}

impl Queue {
    /// The session blocked `ms` longer in `agent ask --wait`: a command of its own turn, so no item shows the wait.
    // shortcut: not saved by itself (this runs at each poll); the next change of the queue saves it.
    pub(crate) fn asked(&mut self, id: &str, ms: u64) {
        let state = self.disk.sessions.get_mut(id);
        if let Some(s) = state.filter(|s| s.attention.working) {
            s.worked.waited = s.worked.waited.saturating_add(ms);
        }
    }

    /// The sessions with turns that ended since the last call, and how long these turns worked (ms).
    // shortcut: not saved by itself; a core that ends before the next change of the queue tells these turns again.
    pub(crate) fn take_worked(&mut self) -> Vec<(String, u64)> {
        let sessions = self.disk.sessions.iter_mut();
        sessions
            .filter_map(|(id, s)| Some((id.clone(), s.worked.ended.take()?)))
            .collect()
    }
}

#[cfg(test)]
#[path = "worked_tests.rs"]
mod tests;
