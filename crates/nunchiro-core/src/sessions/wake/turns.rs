//! Tells the ledger about each ended turn: which model ran it, and how long it worked.
use crate::ledger::{Ledger, Ran};
use crate::sessions::Sessions;
use nunchiro_vocab::Harness;

/// Runs before a waiting model switch goes on, and before a session loses its row or its seat to the run that continues
/// it: `meta` still names the model that ran the turn, and the seat is still found.
pub(in crate::sessions) fn record(s: &mut Sessions) {
    for (id, ms) in s.queue.take_worked() {
        let Some(meta) = s.entries.get(&id).map(|e| &e.meta) else {
            continue;
        };
        let harness = Harness(crate::team::agent_key(meta.kind, meta.acp_agent.as_deref()));
        let ran = Ran::new(&harness, meta.model.as_deref(), meta.effort.as_deref());
        if let Err(e) = Ledger::open(&s.home).turn_ended(&id, &ran, meta.level, ms) {
            eprintln!("turn of {id} not recorded: {e}");
        }
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
