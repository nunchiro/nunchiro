//! When the failed mark (`Attention::failed`) of a session that runs goes again.
use super::{Queue, State};

/// The main agent's Stop. A turn that began after the mark and ended well says that the session works.
pub(super) fn stopped(s: &mut State, background: u64) {
    s.stop_pending = background > 0;
    if s.attention.working {
        s.attention.failed = false;
    }
}

impl Queue {
    /// The caller proved that the session runs (`Sessions`: `clear_false_failed`).
    pub(crate) fn clear_failed(&mut self, id: &str) -> Result<(), String> {
        self.change(|q| {
            if let Some(s) = q.disk.sessions.get_mut(id) {
                s.attention.failed = false;
            }
            Ok(())
        })
    }
}
