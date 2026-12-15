//! ACP turn cancellation and mid-turn steer state.
use super::{Acp, Ask, NOT_ALLOWED, refusal};
use crate::queue::Queue;

impl Acp {
    /// Cancels the turn: every open permission answers `cancelled` (an elicitation `cancel`), then `session/cancel`.
    /// Requests the agent makes after this reach the queue like any other.
    pub fn cancel(&mut self, queue: &mut Queue) -> Result<(), String> {
        let session = self.session.clone().ok_or("agent is starting")?;
        for (item, ask) in std::mem::take(&mut self.asks) {
            // Removed durably before answering: a crash can lose an answer, never replay one.
            queue.remove(&item)?;
            self.refuse(&ask)?;
        }
        self.client.cancel(&session)
    }
    /// What an unanswerable, cancelled or denied request gets: `refusal`, or (ticket 1149) an error for a terminal.
    pub(super) fn refuse(&self, ask: &Ask) -> Result<(), String> {
        match ask.terminal {
            Some(_) => self.client.refuse(&ask.rpc, NOT_ALLOWED),
            None => self
                .client
                .respond(&ask.rpc, refusal(ask.options.is_some())),
        }
    }
}
