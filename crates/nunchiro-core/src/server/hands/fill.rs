//! The owner's Yes on a fill card, with the sign-in they picked, and the names they pick from.
use super::super::Registry;
use super::{RegistryOutbox, claim_armed};
use crate::hands::fill::Click;
use crate::hands::{latch, lease, step, vault};
use crate::queue::OwnerAsk;
use crate::sessions::hands as cards;
use nunchiro_wire::{HandsRefusalCode, HandsReply, WireResponse};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// A core that an agent started is not the owner's window, whatever its own window says.
fn refuse_under_holder() -> Result<(), String> {
    if crate::peer::self_under_holder().unwrap_or(true) {
        return Err(HandsRefusalCode::PermissionDenied
            .format("a core started by an agent cannot use the saved sign-ins"));
    }
    Ok(())
}

/// The owner picked `item` on a fill card in the window on this Mac. Nothing here holds the registry while the helper
/// works or waits for Touch ID; a refusal leaves the card open.
pub(crate) fn allow_fill(
    registry: &Registry,
    stopping: &AtomicBool,
    card_id: &str,
    item: &str,
) -> WireResponse<HandsReply> {
    // The click is now, however long Touch ID and the helper take.
    let at_ms = crate::queue::now_ms();
    if stopping.load(Ordering::SeqCst) {
        return Err("core is stopping".into());
    }
    refuse_under_holder()?;
    let (target, place) = cards::pending_fill(
        &*registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?,
        card_id,
    )?;
    crate::hands::absorb_helper_stop(
        &target.home,
        &RegistryOutbox {
            sessions: registry,
            caller_key: "owner".into(),
        },
    );
    if step::is_open(&target.home, card_id) {
        if let latch::Standing::Shut(why) = latch::standing(&target.home) {
            return Err(why);
        }
        let saved = vault::for_place(&target.home, &place, &target.session_id)?;
        let Some(picked) = saved.into_iter().find(|i| i.id == item) else {
            return Err(HandsRefusalCode::VaultLocked
                .format("no_such_item: this sign-in is gone or is for another app or address"));
        };
        vault::unlock(&target.home, item)?;
        if let latch::Standing::Shut(why) = latch::standing(&target.home) {
            return Err(why);
        }
        if let Err(e) = cards::arm_hands_approval_off_lock(&target) {
            if let Ok(mut reg) = registry.lock() {
                cards::retire_refused_card(&mut reg, card_id, &e);
            }
            return Err(e);
        }
        let click = Click {
            item: picked,
            at_ms,
        };
        let done = claim_armed(registry, &target, false, |reg, now_ms| {
            cards::claim_fill(reg, card_id, click, now_ms)
        });
        crate::team::wake_goals(registry);
        if done.is_err() {
            lease::disarm_if_idle(&target.home);
        }
        return done.map(|_| HandsReply::Ack);
    }
    if let Ok(mut reg) = registry.lock() {
        crate::sessions::hands_steer::close_cards(&mut reg, &[card_id.to_string()], true);
    }
    Err(step::superseded())
}

/// The saved sign-ins that are good for an open fill or sign-in card.
pub(crate) fn list_for_card(
    registry: &Registry,
    home: &Path,
    card_id: &str,
) -> WireResponse<HandsReply> {
    refuse_under_holder()?;
    crate::hands::absorb_helper_stop(
        home,
        &RegistryOutbox {
            sessions: registry,
            caller_key: "owner".into(),
        },
    );
    let card = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?
        .queue
        .owner_decision(card_id);
    let Some(Some(
        OwnerAsk::HandsFill { space, place, .. } | OwnerAsk::HandsHandoff { space, place, .. },
    )) = card.map(|c| c.owner)
    else {
        return Err(
            HandsRefusalCode::UnsupportedOp.format("this card does not ask for a saved sign-in")
        );
    };
    if latch::covers(home, &space, &place.bundle_id) {
        return Err(latch::stopped());
    }
    let items = vault::for_place(home, &place, &space)?;
    Ok(HandsReply::VaultList { items })
}
