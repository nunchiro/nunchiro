//! Tells the ledger about each ended turn: which model ran it, and how long it worked.
use crate::api::AgentKind;
use crate::ledger::{Ledger, Ran};
use crate::sessions::Sessions;
use nunchiro_vocab::Harness;

/// Runs before a waiting model switch goes on, and before a session loses its row or its seat to the run that continues
/// it: `meta` still names the model that ran the turn, and the seat is still found.
pub(in crate::sessions) fn record(s: &mut Sessions) {
    let _by = crate::database::save::rule("turn ended");
    for (id, ms) in s.queue.take_worked() {
        let Some(entry) = s.entries.get(&id) else {
            continue;
        };
        let meta = &entry.meta;
        let harness = Harness(crate::team::agent_key(meta.kind, meta.acp_agent.as_deref()));
        let effort = meta.effort.as_deref();
        let mut ran = Ran::new(&harness, meta.model.as_deref(), effort);
        // Started without a model, or with a word that names none: the transcript tells which one answered.
        if ran.is_other()
            && let Some((model, at)) = &entry.observer.ran
        {
            ran = Ran::new(&harness, Some(model), effort.or(at.as_deref()));
        }
        // Claude Code and Codex name it in the transcript, where the observer reads it.
        if !matches!(meta.kind, AgentKind::Claude | AgentKind::Codex)
            && let Some(model) = &meta.model
        {
            crate::database::steps::ran(&s.home, &id, model, effort);
        }
        if let Err(e) = Ledger::open(&s.home).turn_ended(&id, &ran, meta.level, ms) {
            crate::digest::faults::record(
                &s.home,
                crate::digest::faults::Place::Tasks,
                format_args!("turn of {id} not recorded: {e}"),
            );
        }
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
