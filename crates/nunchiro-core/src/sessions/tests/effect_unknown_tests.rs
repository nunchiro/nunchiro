//! The card of an outward action whose result is unknown: raised from the effect store, answered by the owner only, and
//! gone once the record is settled, whoever settled it.
use super::*;
use crate::outbox::effect::{EffectState, EffectStore, ReconcileOutcome};
use crate::queue::{Answer, Decision, OwnerAsk};

const TARGET: &str = "calendar:Work";

/// An action sent off (`Executing`) at 1,015 ms, then the core's restart at 9,000 ms.
fn crashed_in_the_middle(home: &Path, id: &str) {
    EffectStore::with_lock(home, |s| {
        let (args, binding) = ("a".to_string(), "b".to_string());
        s.stage(
            id.into(),
            TARGET.into(),
            "calendar_create".into(),
            args,
            binding,
            1,
            1_000,
        )?;
        s.approve(id, 1_001)?;
        s.tick(1_010 + crate::outbox::UNDO_MS)?;
        s.claim_for_dispatch(id, "b", 1, 1_015 + crate::outbox::UNDO_MS)?;
        Ok(())
    })
    .unwrap();
    EffectStore::recover_after_restart(home, 900_000).unwrap();
}
fn cards(core: &Sessions) -> Vec<Decision> {
    core.queue
        .owner_items()
        .into_iter()
        .filter(|i| matches!(i.owner, Some(OwnerAsk::EffectUnknown { .. })))
        .collect()
}
fn state(home: &Path, id: &str) -> EffectState {
    EffectStore::open(home)
        .unwrap()
        .get(id)
        .unwrap()
        .state
        .clone()
}
fn blocked(home: &Path) -> bool {
    EffectStore::open(home).unwrap().resource_blocked(TARGET)
}

#[test]
fn effect_unknown_card_names_the_action_its_target_and_its_time_once() {
    let home = scratch("effunk-card");
    crashed_in_the_middle(&home, "eff-1");
    let mut core = Sessions::open(&home).unwrap();
    core.tick().unwrap();
    core.tick().unwrap();
    let all = cards(&core);
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].owner,
        Some(OwnerAsk::EffectUnknown {
            effect_id: "eff-1".into(),
            op: "calendar_create".into(),
            target: TARGET.into(),
            at: 1_015 + crate::outbox::UNDO_MS, // when it was sent off, not when the core came back
        })
    );
    // Another core start keeps the one card.
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    core.tick().unwrap();
    assert_eq!(cards(&core).len(), 1);
    assert_eq!(cards(&core)[0].id, all[0].id);
}

#[test]
fn effect_unknown_answers_settle_the_record_and_free_the_target() {
    for (answer, applied) in [(Answer::AllowOnce, true), (Answer::Deny, false)] {
        let home = scratch(&format!("effunk-answer-{applied}"));
        crashed_in_the_middle(&home, "eff-1");
        let mut core = Sessions::open(&home).unwrap();
        core.tick().unwrap();
        let id = cards(&core)[0].id.clone();
        assert!(blocked(&home));
        // Both words settle it, so neither counts from a row or a key.
        assert!(core.answer(&id, answer.clone(), false).is_err());
        assert!(core.answer(&id, Answer::Choose { index: 0 }, true).is_err());
        assert!(blocked(&home));
        assert!(matches!(core.answer(&id, answer, true), Ok(Reply::Ack)));
        assert_eq!(
            matches!(state(&home, "eff-1"), EffectState::Applied { .. }),
            applied
        );
        assert_eq!(
            matches!(state(&home, "eff-1"), EffectState::Refused { .. }),
            !applied
        );
        assert!(!blocked(&home));
        assert!(cards(&core).is_empty());
        // A second press finds no card and changes nothing.
        let settled = state(&home, "eff-1");
        let _ = core.answer(&id, Answer::Deny, true);
        let _ = core.answer(&id, Answer::AllowOnce, true);
        core.tick().unwrap();
        assert_eq!(state(&home, "eff-1"), settled);
        assert!(cards(&core).is_empty());
    }
}

#[test]
fn effect_unknown_settled_on_the_command_line_keeps_its_word_and_loses_its_card() {
    let home = scratch("effunk-cli");
    crashed_in_the_middle(&home, "eff-1");
    crashed_in_the_middle_beside(&home, "eff-2");
    let mut core = Sessions::open(&home).unwrap();
    core.tick().unwrap();
    assert_eq!(cards(&core).len(), 2);
    let settle = |id: &str| {
        EffectStore::with_lock(&home, |s| {
            s.reconcile_unknown(id, ReconcileOutcome::Applied, 900_100)
        })
        .unwrap();
    };
    // Pressed before the next tick: the press is harmless, the first word stands, the card goes.
    settle("eff-1");
    let first = cards(&core)
        .into_iter()
        .find(|i| i.text.contains("eff-1"))
        .unwrap();
    assert!(matches!(
        core.answer(&first.id, Answer::Deny, true),
        Ok(Reply::Ack)
    ));
    assert!(matches!(state(&home, "eff-1"), EffectState::Applied { .. }));
    assert_eq!(cards(&core).len(), 1);
    // Not pressed: the next tick takes the card away.
    settle("eff-2");
    core.tick().unwrap();
    assert!(cards(&core).is_empty());
}
/// A second record on another target, its result unknown too.
fn crashed_in_the_middle_beside(home: &Path, id: &str) {
    EffectStore::with_lock(home, |s| {
        let (args, binding) = ("a".to_string(), "b".to_string());
        s.stage(
            id.into(),
            "reminders:Home".into(),
            "reminder_add".into(),
            args,
            binding,
            1,
            900_001,
        )?;
        s.approve(id, 900_002)?;
        s.tick(900_003 + crate::outbox::UNDO_MS)?;
        s.claim_for_dispatch(id, "b", 1, 900_004 + crate::outbox::UNDO_MS)?;
        s.finish_unknown(id, 900_005 + crate::outbox::UNDO_MS, "timeout")
    })
    .unwrap();
}

#[test]
fn effect_unknown_at_run_time_raises_the_card_too_and_a_home_without_a_store_stays_without() {
    let home = scratch("effunk-live");
    let mut core = Sessions::open(&home).unwrap();
    core.tick().unwrap();
    assert!(!home.join(crate::outbox::effect::EFFECTS_FILE).exists());
    crashed_in_the_middle_beside(&home, "eff-2");
    core.tick().unwrap();
    assert_eq!(cards(&core).len(), 1);
}
