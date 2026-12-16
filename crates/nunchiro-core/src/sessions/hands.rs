//! Owner card answers and 30-minute fail-closed expiry for Mac-app Hands `Lease`, `Step`, and
//! `Pay` `Handoff` cards.
use super::Sessions;
use crate::api::Reply;
use crate::browser::step::{PAY_NO_YES, STEP_EXPIRE_MS, STEP_NO_TEXT};
use crate::queue::{Answer, OwnerAsk};
use std::path::{Path, PathBuf};

/// Refusal for a Hands Yes that did not come from the window on this Mac.
pub(crate) const WINDOW_ONLY: &str =
    "hands_permission_denied: a Hands card is approved in the Nunchiro window on this Mac only";

/// Which door an owner answer came through. Only a transport names it, from its own connection, never from a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnswerOrigin {
    /// The Nunchiro window on this Mac.
    LocalWindow,
    /// The owner socket, an SSH relay or a paired browser.
    Other,
}

/// The card and the app a Hands Yes is for, read before the helper is armed off the registry lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingYes {
    pub(crate) item: String,
    pub(crate) home: PathBuf,
    pub(crate) bundle_id: String,
    pub(crate) team_id: String,
}

/// The `PendingYes` when `request` is an `AllowOnce` answer targeting a
/// waiting Hands `Lease` or `Step` card so transports can launch and arm the helper kill-switch
/// strictly OFF `Mutex<Sessions>`.
pub(crate) fn pending_hands_approval_for_request(
    sessions: &Sessions,
    request: &crate::api::Request,
) -> Option<PendingYes> {
    let crate::api::Request::Approval(crate::api::ApprovalReq::Answer {
        item,
        answer: Answer::AllowOnce,
        confirmed: true,
    }) = request
    else {
        return None;
    };
    let decision = sessions.queue.owner_decision(item)?;
    let yes = |bundle_id: &str, team_id: &str| PendingYes {
        item: item.clone(),
        home: sessions.home().to_path_buf(),
        bundle_id: bundle_id.into(),
        team_id: team_id.into(),
    };
    match decision.owner.as_ref() {
        Some(OwnerAsk::Lease {
            hands: Some(target),
            ..
        }) => Some(yes(&target.bundle_id, &target.team_id)),
        Some(OwnerAsk::Step {
            hands: Some(witness),
            ..
        }) => Some(yes(&witness.bundle_id, &witness.team_id)),
        _ => None,
    }
}

/// Launches the helper if needed and arms the global kill-switch strictly OFF `Mutex<Sessions>`
/// for a pending Hands `Lease` or `Step` approval.
pub(crate) fn arm_hands_approval_off_lock(
    home: &Path,
    bundle_id: &str,
    team_id: &str,
) -> Result<(), String> {
    // If the app was revoked or team_id changed while the card was open, let locked
    // `answer_hands_card` observe `AppNotAllowed` and retire the card cleanly.
    let Ok((permit, _)) = crate::hands::verbs::mint_target_permit(home, bundle_id) else {
        return Ok(());
    };
    let team_matches = permit.team_id() == team_id;
    drop(permit);
    if !team_matches {
        return Ok(());
    }
    crate::hands::stage::ensure_helper_running(home);
    crate::hands::lease::ensure_kill_switch_armed(home)
}

fn approve_hands_lease(
    home: &Path,
    space: &str,
    target: &crate::hands::step::HandsLeaseTarget,
    now: u64,
) -> Result<(String, String), String> {
    let (permit, _) = crate::hands::verbs::mint_target_permit(home, &target.bundle_id)?;
    if permit.team_id() != target.team_id {
        return Err(nunchiro_wire::HandsRefusalCode::AppNotAllowed
            .format("app team_id changed while Lease card was open; lease refused fail-closed"));
    }
    drop(permit);
    // Instant in-memory check only under `Mutex<Sessions>` (off-lock arming runs before lock).
    crate::hands::lease::refresh_kill_switch_from_broker_at(home, now);
    crate::hands::lease::for_home(home).check_kill_switch_ready()?;
    let lease = crate::hands::lease::for_home(home).grant(
        space,
        &target.bundle_id,
        &target.team_id,
        now,
    )?;
    let sentence = crate::hands::lease::lease_sentence(target);
    Ok((
        space.to_string(),
        format!(
            "The owner gave you a Hands lease ({}) for {}: {sentence}.",
            lease.lease_id,
            target.display_name()
        ),
    ))
}

fn approve_hands_step(
    home: &Path,
    space: &str,
    state: &str,
    witness: &crate::hands::step::HandsStepWitness,
    now: u64,
) -> Result<(String, String), String> {
    let (permit, _) = crate::hands::verbs::mint_target_permit(home, &witness.bundle_id)?;
    if permit.team_id() != witness.team_id {
        return Err(nunchiro_wire::HandsRefusalCode::AppNotAllowed.format(
            "app team_id changed while Step card was open; step approval refused fail-closed",
        ));
    }
    drop(permit);
    crate::hands::lease::refresh_kill_switch_from_broker_at(home, now);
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
    Ok((
        space.to_string(),
        format!(
            "The owner said yes to your Hands Step ({}) in {}. Run that same verb again once now while the UI is unchanged (else ref_stale; take a fresh snapshot and ask again).",
            witness.verb_summary,
            witness.display_app()
        ),
    ))
}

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
        ) => approve_hands_lease(home, space, target, now).map(Some),
        (
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            },
            false,
        ) => {
            crate::hands::lease::disarm_if_idle(home);
            Ok(Some((
                space.clone(),
                format!(
                    "The owner said no to your Hands lease for {}. Do not act in that app.",
                    target.display_name()
                ),
            )))
        }
        (
            OwnerAsk::Step {
                space,
                state,
                hands: Some(witness),
                ..
            },
            true,
        ) => approve_hands_step(home, space, state, witness, now).map(Some),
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

fn hands_card_target(ask: &OwnerAsk) -> Option<(&str, &str, String)> {
    match ask {
        OwnerAsk::Lease {
            space,
            hands: Some(t),
            ..
        }
        | OwnerAsk::Handoff {
            space,
            hands: Some(t),
            ..
        } => Some((space.as_str(), t.bundle_id.as_str(), t.display_name())),
        OwnerAsk::Step {
            space,
            hands: Some(w),
            ..
        } => Some((space.as_str(), w.bundle_id.as_str(), w.display_app())),
        _ => None,
    }
}

/// Immediately retires all pending Hands cards targeting `bundle_id` (e.g., on `AppRevoke`)
/// and wakes each waiting seat so revoked cards never stay stuck in `Needs you`.
pub(crate) fn retire_bundle_cards(sessions: &mut Sessions, bundle_id: &str) {
    let needle = bundle_id.trim();
    if needle.is_empty() {
        return;
    }
    let matching: Vec<(String, String, String)> = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|item| {
            let ask = item.owner.as_ref()?;
            let (space, bid, app) = hands_card_target(ask)?;
            bid.eq_ignore_ascii_case(needle)
                .then(|| (item.id, space.to_string(), app))
        })
        .collect();
    for (card_id, space, app) in matching {
        if sessions.queue.answer_owner(|i| i.id == card_id).is_ok() {
            let _ = sessions.memory_line(
                &space,
                format!("Access to {app} was revoked, so your pending Hands request was closed."),
            );
        }
    }
}

/// Immediately retires pending Hands Lease/Step/Handoff cards for `(session_id, bundle_id)`
/// (called on targeted `LeaseRevoke`) and wakes the waiting seat.
pub(crate) fn retire_session_bundle_cards(
    sessions: &mut Sessions,
    session_id: &str,
    bundle_id: &str,
) -> u32 {
    let needle = bundle_id.trim();
    if session_id.is_empty() || needle.is_empty() {
        return 0;
    }
    let matching: Vec<(String, String, String)> = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|item| {
            let ask = item.owner.as_ref()?;
            let (space, bid, app) = hands_card_target(ask)?;
            (space == session_id && bid.eq_ignore_ascii_case(needle))
                .then(|| (item.id, space.to_string(), app))
        })
        .collect();
    let mut retired = 0u32;
    for (card_id, space, app) in matching {
        if sessions.queue.answer_owner(|i| i.id == card_id).is_ok() {
            retired = retired.saturating_add(1);
            let _ = sessions.memory_line(
                &space,
                format!("Your Hands lease for {app} was revoked, so your pending Hands request was closed."),
            );
        }
    }
    retired
}

/// Immediately retires all pending Hands cards across every session (called on global
/// `LeaseRevoke` or Kill-Switch) and wakes each waiting seat.
pub(crate) fn retire_all_hands_cards(sessions: &mut Sessions, reason: &str) -> u32 {
    let matching: Vec<(String, String, String)> = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|item| {
            let ask = item.owner.as_ref()?;
            let (space, _, app) = hands_card_target(ask)?;
            Some((item.id, space.to_string(), app))
        })
        .collect();
    let mut retired = 0u32;
    let msg = if reason == "kill_switch" {
        "Nunchiro Hands was stopped by the kill-switch, so your pending Hands request was closed."
    } else {
        "All Hands leases were revoked, so your pending Hands request was closed."
    };
    for (card_id, space, app) in matching {
        if sessions.queue.answer_owner(|i| i.id == card_id).is_ok() {
            retired = retired.saturating_add(1);
            let _ = sessions.memory_line(&space, format!("{msg} ({app})"));
        }
    }
    retired
}

/// `core.sock` and a verified relay give a Hands card a No only: its Yes lets an agent act in a Mac app, so it is the
/// click in the window on this Mac.
pub(crate) fn refuse_yes_off_window(
    sessions: &Sessions,
    request: &crate::api::Request,
) -> Result<(), String> {
    let crate::api::Request::Approval(
        crate::api::ApprovalReq::Answer { item, answer, .. }
        | crate::api::ApprovalReq::WindowAnswer { item, answer, .. },
    ) = request
    else {
        return Ok(());
    };
    let no = matches!(answer, Answer::Deny | Answer::DenyWith { .. });
    let hands = || {
        sessions
            .queue
            .owner_decision(item)
            .and_then(|d| d.owner)
            .is_some_and(|ask| crate::hands::step::is_hands_card(&ask))
    };
    if !no && hands() {
        return Err(WINDOW_ONLY.into());
    }
    Ok(())
}

/// The owner's Yes on a Hands card. The origin is checked again here, under the lock that spends the card.
pub(crate) fn claim_hands_yes(
    sessions: &mut Sessions,
    id: &str,
    origin: AnswerOrigin,
    now: u64,
) -> Result<Reply, String> {
    if origin != AnswerOrigin::LocalWindow {
        return Err(WINDOW_ONLY.into());
    }
    sessions.changed();
    match settle_hands_card(sessions, id, &Answer::AllowOnce, now)? {
        Some(reply) => Ok(reply),
        // Closed or answered since the request was read: the queue says so in its own words.
        None => Err(sessions
            .queue
            .decision(id)
            .err()
            .unwrap_or_else(|| WINDOW_ONLY.into())),
    }
}

/// An answer that reached the registry without an origin: a Hands card takes a No this way, never a Yes
/// (`claim_hands_yes`). Returns `Ok(None)` for non-Hands cards.
pub(crate) fn answer_hands_card(
    sessions: &mut Sessions,
    id: &str,
    answer: &Answer,
    now: u64,
) -> Result<Option<Reply>, String> {
    if *answer == Answer::AllowOnce
        && sessions
            .queue
            .owner_decision(id)
            .and_then(|i| i.owner)
            .is_some_and(|a| {
                crate::hands::step::is_hands_card(&a) && !matches!(a, OwnerAsk::Handoff { .. })
            })
    {
        return Err(WINDOW_ONLY.into());
    }
    settle_hands_card(sessions, id, answer, now)
}

/// Applies the owner's answer to a Hands `Lease`, `Step`, or `Pay` `Handoff` card, waking the waiting seat with the
/// outcome. Returns `Ok(None)` for non-Hands cards.
fn settle_hands_card(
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
    let outcome = match apply_hands_answer(&home, ask, yes, now) {
        Ok(Some(v)) => v,
        Ok(None) => return Ok(None),
        Err(err) => {
            // If the app was revoked or its team_id changed while the card was open, retire the
            // card immediately so it never stays stuck in Needs you.
            if nunchiro_wire::HandsRefusalCode::parse(&err)
                == Some(nunchiro_wire::HandsRefusalCode::AppNotAllowed)
                && let Some((space, _, app)) = hands_card_target(ask)
            {
                let space = space.to_string();
                let is_lease = matches!(ask, OwnerAsk::Lease { hands: Some(_), .. });
                let _ = sessions.queue.answer_owner(|i| i.id == id);
                let _ = sessions.memory_line(
                    &space,
                    format!(
                        "Access to {app} is no longer allowed, so your pending Hands request was closed."
                    ),
                );
                if is_lease {
                    crate::hands::lease::disarm_if_idle(&home);
                }
            }
            return Err(err);
        }
    };
    let (space, said) = outcome;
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
    let mut expired_lease = false;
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
            } => {
                expired_lease = true;
                (
                    space.as_str(),
                    format!(
                        "The owner did not answer your Hands lease for {} within 30 minutes: it counts as No.",
                        target.display_name()
                    ),
                )
            }
            _ => continue,
        };
        let _ = sessions.memory_line(space, said);
    }
    if expired_lease {
        crate::hands::lease::disarm_if_idle(sessions.home());
    }
}

#[cfg(test)]
#[path = "hands_tests.rs"]
mod tests;
