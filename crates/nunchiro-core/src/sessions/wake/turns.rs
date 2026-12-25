//! Tells the ledger about each ended turn: which model ran it, and how long it worked.
use crate::ledger::{Ledger, Ran};
use crate::sessions::Sessions;
use nunchiro_vocab::Harness;

impl Sessions {
    /// Runs before a waiting model switch goes on: `meta` still names the model that ran the turn.
    pub(super) fn record_turns(&mut self) {
        for (id, ms) in self.queue.take_worked() {
            let Some(meta) = self.entries.get(&id).map(|e| &e.meta) else {
                continue;
            };
            let harness = Harness(crate::team::agent_key(meta.kind, meta.acp_agent.as_deref()));
            let ran = Ran::new(&harness, meta.model.as_deref(), meta.effort.as_deref());
            if let Err(e) = Ledger::open(&self.home).turn_ended(&id, &ran, meta.level, ms) {
                eprintln!("turn of {id} not recorded: {e}");
            }
        }
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
