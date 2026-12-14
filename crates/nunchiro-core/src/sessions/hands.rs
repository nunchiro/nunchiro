//! Owner card answers and 30-minute fail-closed expiry for Mac-app Hands `Lease`, `Step`, and
//! `Pay` `Handoff` cards.
use super::Sessions;
use crate::api::Reply;
use crate::browser::step::{PAY_NO_YES, STEP_EXPIRE_MS, STEP_NO_TEXT};
use crate::queue::{Answer, OwnerAsk};
use std::path::Path;

fn apply_hands_answer(
    home: &Path,
    ask: &OwnerAsk,
    yes: bool,
    now: u64,
) -> Result<Option<(String, String)>, String> {
    match (ask, yes) {
        (
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            },
            true,
        ) => {
            let (permit, _) = crate::hands::verbs::mint_target_permit(home, &target.bundle_id)?;
            if permit.team_id() != target.team_id {
                return Err(nunchiro_wire::HandsRefusalCode::AppNotAllowed.format(
                    "app team_id changed while Lease card was open; lease refused fail-closed",
                ));
            }
            drop(permit);
            let lease = crate::hands::lease::for_home(home).grant(
                space,
                &target.bundle_id,
                &target.team_id,
                now,
            )?;
            let sentence = crate::hands::lease::lease_sentence(target);
            Ok(Some((
                space.clone(),
                format!(
                    "The owner gave you a Hands lease ({}) for {}: {sentence}.",
                    lease.lease_id,
                    target.display_name()
                ),
            )))
        }
        (
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            },
            false,
        ) => Ok(Some((
            space.clone(),
            format!(
                "The owner said no to your Hands lease for {}. Do not act in that app.",
                target.display_name()
            ),
        ))),
        (
            OwnerAsk::Step {
                space,
                state,
                hands: Some(witness),
                ..
            },
            true,
        ) => {
            let (permit, _) = crate::hands::verbs::mint_target_permit(home, &witness.bundle_id)?;
            if permit.team_id() != witness.team_id {
                return Err(nunchiro_wire::HandsRefusalCode::AppNotAllowed.format(
                    "app team_id changed while Step card was open; step approval refused fail-closed",
                ));
            }
            drop(permit);
            crate::hands::lease::for_home(home).check_kill_switch_ready()?;
            crate::hands::step::approve_step(
                home,
                space,
                &witness.bundle_id,
                &witness.team_id,
                witness.snapshot_id.as_deref(),
                &witness.verb,
                state,
                now,
            );
            Ok(Some((
                space.clone(),
                format!(
                    "The owner said yes to your Hands Step ({}) in {}. Run that same verb again once now while the UI is unchanged (else ref_stale; take a fresh snapshot and ask again).",
                    witness.verb_summary,
                    witness.display_app()
                ),
            )))
        }
        (
            OwnerAsk::Step {
                space,
                hands: Some(witness),
                ..
            },
            false,
        ) => Ok(Some((
            space.clone(),
            format!(
                "The owner said no to your Hands Step ({}) in {}. Do not trigger it another way.",
                witness.verb_summary,
                witness.display_app()
            ),
        ))),
        (
            OwnerAsk::Handoff {
                space,
                hands: Some(target),
                ..
            },
            false,
        ) => Ok(Some((
            space.clone(),
            format!(
                "The owner closed the payment hand-off for {}. Take a fresh snapshot before continuing; do not pay another way.",
                target.display_name()
            ),
        ))),
        _ => Ok(None),
    }
}

/// Applies the owner's Mac-only answer to a Hands `Lease`, `Step`, or `Pay` `Handoff` card,
/// waking the waiting seat with the outcome. Returns `Ok(None)` for non-Hands cards.
pub(crate) fn answer_hands_card(
    sessions: &mut Sessions,
    id: &str,
    answer: &Answer,
    now: u64,
) -> Result<Option<Reply>, String> {
    let Some(item) = sessions.queue.owner_decision(id) else {
        return Ok(None);
    };
    let Some(ask) = item
        .owner
        .as_ref()
        .filter(|a| crate::hands::step::is_hands_card(a))
    else {
        return Ok(None);
    };
    let yes = match answer {
        Answer::AllowOnce => true,
        Answer::DenyWith { text } if !text.trim().is_empty() => return Err(STEP_NO_TEXT.into()),
        Answer::Deny | Answer::DenyWith { .. } => false,
        _ => return Err("this card takes allow_once or deny".into()),
    };
    if yes && matches!(ask, OwnerAsk::Handoff { .. }) {
        return Err(PAY_NO_YES.into());
    }
    let home = sessions.home().to_path_buf();
    let Some((space, said)) = apply_hands_answer(&home, ask, yes, now)? else {
        return Ok(None);
    };
    sessions.queue.answer_owner(|i| i.id == id)?;
    if let Err(e) = sessions.memory_line(&space, said) {
        eprintln!("hands step: the seat did not hear the answer: {e}");
    }
    Ok(Some(Reply::Ack))
}

/// Runs all periodic owner-card expiry sweeps (skills, browser Steps/Leases, and Hands cards).
pub(super) fn expire_cards(sessions: &mut Sessions, now: u64) {
    crate::team::skills::expire_cards(sessions, now);
    crate::browser::step::expire_cards(sessions, now);
    expire_hands_cards(sessions, now);
}

/// Hands `Lease`, `Step`, and `Pay` `Handoff` cards unanswered for `STEP_EXPIRE_MS` (30 min)
/// expire fail-closed as No and wake each resting seat.
pub(crate) fn expire_hands_cards(sessions: &mut Sessions, now: u64) {
    let gone = match sessions.queue.expire_owner(now, STEP_EXPIRE_MS, |i| {
        i.owner
            .as_ref()
            .is_some_and(crate::hands::step::is_hands_card)
    }) {
        Ok(gone) => gone,
        Err(e) => return eprintln!("hands step: expired cards not dropped: {e}"),
    };
    for item in gone {
        let Some(ask) = item.owner.as_ref() else {
            continue;
        };
        let (space, said) = match ask {
            OwnerAsk::Step {
                space,
                hands: Some(w),
                ..
            } => (
                space.as_str(),
                format!(
                    "The owner did not answer your Hands Step ({}) in {} within 30 minutes: it counts as No. Do not trigger it another way.",
                    w.verb_summary,
                    w.display_app()
                ),
            ),
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            } => (
                space.as_str(),
                format!(
                    "The owner did not answer your Hands lease for {} within 30 minutes: it counts as No.",
                    target.display_name()
                ),
            ),
            _ => continue,
        };
        let _ = sessions.memory_line(space, said);
    }
}

#[cfg(test)]
#[path = "hands_tests.rs"]
mod tests;
