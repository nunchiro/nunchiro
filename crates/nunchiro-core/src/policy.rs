//! What is left of the work modes (ORCH-2 §4): two limits that an older version stored with the mode `unattended` still
//! hold until the owner clears it, and the refusal of a request that nobody answers in time (U3), which any place can
//! have. No mode and no stored row starts anything: `Place.policy` and `Task.policy` are kept as they are, unread.
use crate::ledger::Place;
use serde::{Deserialize, Serialize};
use std::path::Path;

mod act; // the refusal of what waited too long, the end of an old replacement, and their `needs_you`
#[cfg(test)]
pub(crate) use act::give_up_on;
pub(crate) use act::{give_up, refuse_due};
pub mod fence; // U7: outside text enters a prompt fenced, as information
pub mod gate; // U3: which waiting requests the core may refuse
pub mod run; // the identity of a refusal, the startup step, the words of `task profile` and `task policy`

/// U3: the wait in a place of the old mode with no value of its own.
pub const DENY_AFTER_MIN: u64 = 10;

/// The stored word of the old mode `unattended`, the only one that still holds two limits.
fn unattended(place: &Place) -> bool {
    place.profile.as_deref().map(str::trim) == Some("unattended")
}

/// An agent's close needs the core's receipt: the owner's `proof = core`, or the old mode's default.
pub fn core_proof(place: &Place) -> bool {
    place.proof == "core" || unattended(place)
}

/// U3: how long an unanswered permission or outward request waits for its refusal; `None`: never. The owner's value
/// starts this alone.
pub fn deny_after_ms(place: &Place) -> Option<u64> {
    let mins = place
        .deny_after_min
        .map(u64::from)
        .filter(|&m| m > 0)
        .or(unattended(place).then_some(DENY_AFTER_MIN))?;
    place.auto.then(|| mins.saturating_mul(60_000))
}

/// Who asks the owner after a refusal by time.
pub fn identity(place: &Path) -> String {
    format!("policy:{}", place.display())
}

/// A writer that an older version stopped and did not replace yet (`Task.replacing`). Never set any more. It
/// goes once its wait is over (`act::give_up`); until then it holds a staffed seat (`writer::staffed_args`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PendingReplace {
    /// The stopped seat's session.
    pub old: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::api::AgentKind>,
    /// Its agent's identity at the stop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc_id: Option<crate::proc_id::ProcId>,
    /// When it was stopped (ms).
    pub at: u64,
}

#[cfg(test)]
mod tests;
