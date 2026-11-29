//! Owner cards a place has at most one of.
use super::OwnerAsk;
use std::path::PathBuf;

/// The kinds of owner card a place has at most one of, with that place: the live-seats ask (ticket 1099), the roadmap,
/// a goal run's end and a playbook edit. A newer ask of the kind replaces the one not yet answered.
pub(super) fn once_per_place(ask: &OwnerAsk) -> Option<(&'static str, &PathBuf)> {
    match ask {
        OwnerAsk::Cap { place, .. } => Some(("cap", place)),
        OwnerAsk::Roadmap { place, .. } => Some(("roadmap", place)),
        OwnerAsk::GoalEnd { place, .. } => Some(("goal_end", place)),
        OwnerAsk::Playbook { place, .. } => Some(("playbook", place)),
        _ => None,
    }
}
