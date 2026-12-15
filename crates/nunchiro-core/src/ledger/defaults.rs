//! A place's defaults (`Place::default`) and the serde helpers its fields name.
use super::*;

/// Suggested choices of `Place.turn_budget` (0: no budget), its allowed range, and its default.
pub const TURN_BUDGETS: [u32; 4] = [100, 150, 300, 0];
pub const TURN_BUDGET_MIN: u32 = 1;
pub const TURN_BUDGET_MAX: u32 = 1000;
const TURN_BUDGET: u32 = 150;
pub(super) fn budget_default() -> u32 {
    TURN_BUDGET
}
pub(super) fn is_budget_default(b: &u32) -> bool {
    *b == TURN_BUDGET
}
pub(super) fn card() -> String {
    "card".into()
}
pub(super) fn is_card(u: &String) -> bool {
    u == "card"
}
pub(super) fn claim() -> String {
    "claim".into()
}
pub(super) fn is_claim(p: &String) -> bool {
    p == "claim"
}
/// The hidden safety limit: the live seats of one place (its tasks' seats and leads) past which no seat opens, the
/// lead's nor the core's. A stop against runaway loops, not a speed setting: no user setting, no agent op. How much
/// runs at once comes from one writer per task (`writer_free`).
pub const SAFETY_LIMIT: usize = 16;
pub(super) fn on() -> bool {
    true
}
pub(super) fn is_on(auto: &bool) -> bool {
    *auto
}
impl Default for Place {
    fn default() -> Self {
        Self {
            way: "team".into(),
            seats: "auto".into(),
            auto: true,
            account: None,
            ask_merge: false,
            ask_main: true,
            default_branch: None,
            default_machine: None,
            runs_on: None,
            needs: vec![],
            coordinator: None,
            coordinator_gone: None,
            judge: None,
            review_paths: vec![],
            unattended: card(),
            small_fixes: true,
            one_heavy: false,
            reviewer_family: true,
            turn_budget: TURN_BUDGET,
            context_handover: crate::team::turnover::CONTEXT_DEFAULT,
            direction: None,
            trusted: None,
            judge_found: None,
            profile: None,
            failover: vec![],
            proof: claim(),
            policy: vec![],
            deny_after_min: None,
        }
    }
}
