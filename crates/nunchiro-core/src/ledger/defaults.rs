//! A place's defaults (`Place::default`) and the serde helpers its fields name.
use super::*;

/// What an older version reads for a missing `Place.turn_budget` and `Place.context_handover`: a stored value that
/// differs (its 0 is "none") must stay written, or that version would hand over by itself again.
const TURN_BUDGET: u32 = 150;
const CONTEXT_HANDOVER: u32 = 80;
pub(super) fn budget_default() -> u32 {
    TURN_BUDGET
}
pub(super) fn is_budget_default(b: &u32) -> bool {
    *b == TURN_BUDGET
}
pub(super) fn context_default() -> u32 {
    CONTEXT_HANDOVER
}
pub(super) fn is_context_default(at: &u32) -> bool {
    *at == CONTEXT_HANDOVER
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
pub(super) const RATE_LIMIT_STARTS: usize = 24;
pub(super) const RATE_LIMIT_WINDOW_MS: u64 = 600_000;
/// Compatibility export for callers of the old constant. This now describes
/// starts in a window, never the number of concurrent seats.
pub const SAFETY_LIMIT: usize = RATE_LIMIT_STARTS;
pub(super) fn on() -> bool {
    true
}
pub(super) fn is_on(auto: &bool) -> bool {
    *auto
}
pub(super) fn auto_way() -> String {
    "auto".into()
}
impl Place {
    /// The rules while the ledger cannot be read. The defaults are the widest ones, and no user chose them here.
    pub(super) fn unread() -> Self {
        Self {
            seats: "ask".into(),
            auto: false,
            ask_merge: true,
            ..Self::default()
        }
    }
}
impl Default for Place {
    fn default() -> Self {
        Self {
            way: auto_way(),
            pins: Default::default(),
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
            handed: None,
            judge: None,
            review_paths: vec![],
            unattended: card(),
            small_fixes: true,
            one_heavy: false,
            reviewer_family: true,
            turn_budget: TURN_BUDGET,
            context_handover: CONTEXT_HANDOVER,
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

#[cfg(test)]
mod tests {
    use super::super::writers::scale_tests::fixture;
    use super::*;
    #[test]
    fn the_seventeenth_seat_is_not_refused_by_old_hard_cap() {
        let (_dir, place, ledger) = fixture();
        let (task, _) = ledger.make(&place, None, "many", &[], false, 1).unwrap();
        for n in 0..16 {
            ledger
                .seat_as(
                    &task.id,
                    &format!("r{n}"),
                    "Reviewer · many",
                    None,
                    2,
                    &|_| true,
                    true,
                    None,
                )
                .unwrap();
        }
        under_limit(&ledger.list().unwrap(), &place, &|_| true, &|_| None).unwrap();
    }

    #[test]
    fn twenty_five_non_owner_starts_in_ten_minutes_open_the_breaker() {
        let (_dir, place, ledger) = fixture();
        ledger.make(&place, None, "many", &[], false, 1).unwrap();
        let start = |now: u64| ledger.admit_place_start(&place, true, now);
        for now in 0..24 {
            start(now).unwrap();
        }
        assert!(start(599999).is_err());
        let task = &ledger.list().unwrap()[0];
        assert!(!task.watch.breaker_open);
        assert!(ledger.check_place_start(&place).is_err());
        ledger.reset_breaker(&task.id).unwrap();
        start(600_000).unwrap();
        assert!(ledger.admit_place_start(&place, false, 600_001).is_err());
        ledger.check_place_start(&place).unwrap();
    }
}
