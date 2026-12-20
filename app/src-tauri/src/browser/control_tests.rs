use super::*;

fn give(space: &str, reason: Option<&str>) {
    let mut k = owner();
    k.retain(|(s, _)| s != space);
    k.push((space.into(), reason.map(Into::into)));
}

#[test]
fn handoff_only_release_keeps_manual_owner_hold_and_unheld_space() {
    let manual = "t-manual-hold";
    let unheld = "t-unheld-lease";
    let handoff = "t-pay-handoff";

    // 1. Manual owner takeover (`reason: None`) must NOT be released by handoff-only release.
    give(manual, None);
    assert!(!held_for_handoff(manual));
    assert!(!should_hand_back(manual, true));
    assert!(should_hand_back(manual, false));
    assert!(!release_owner(manual, true));
    assert!(held(manual), "manual owner hold must remain active");
    let turn = Turn {
        space: manual.into(),
        queued: now_micros(),
    };
    assert_eq!(gate(&turn).unwrap_err(), REFUSED);
    owner().retain(|(s, _)| s != manual);

    // 2. Unheld space (e.g. separate browser lease) must NOT be ended or marked handed back.
    owner().retain(|(s, _)| s != unheld);
    back().retain(|(s, _)| s != unheld);
    let active_turn = Turn {
        space: unheld.into(),
        queued: now_micros(),
    };
    assert!(!held_for_handoff(unheld));
    assert!(!should_hand_back(unheld, true));
    assert!(!release_owner(unheld, true));
    assert!(
        gate(&active_turn).is_ok(),
        "unheld space must not get a synthetic hand-back timestamp"
    );

    // 3. Hand-off hold (`reason: Some(_)`) IS released without ending any lease, and drops pre-release queued jobs.
    assert!(!should_end_lease(true));
    assert!(should_end_lease(false));
    let stale = Turn {
        space: handoff.into(),
        queued: now_micros().saturating_sub(1),
    };
    give(handoff, Some("pay by hand"));
    assert!(held_for_handoff(handoff));
    assert!(should_hand_back(handoff, true));
    assert!(release_owner(handoff, true));
    assert!(!held(handoff), "hand-off hold must be released");
    assert_eq!(
        gate(&stale).unwrap_err(),
        REFUSED,
        "job queued during hand-off is still dropped"
    );
    let fresh = Turn {
        space: handoff.into(),
        queued: now_micros() + 1,
    };
    assert!(gate(&fresh).is_ok());
    owner().retain(|(s, _)| s != handoff);
    back().retain(|(s, _)| s != handoff);
}
