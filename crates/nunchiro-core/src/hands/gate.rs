//! The one rule of Mac-app control: a job reaches the helper only while no stop of the owner covers it, what it was
//! made under still stands, the run it belongs to is not over, and the helper is new enough for it.
//!
//! Every job names its `Authority` when it is made. The broker asks `refusal` with it at three moments and nowhere
//! else decides: before anything starts the helper for the job, at the moment the helper takes it, and, for a read,
//! again when its answer is back. A check at the request is only a faster no. `class` says for every job whether it
//! writes and which helper may have it; a job it does not name is refused, so a new one cannot be sent before it is
//! decided here.
use super::{latch, lease, signin, vault, verbs};
use nunchiro_wire::{HandVerb, HandsRefusalCode};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

/// Who a job is for and what must still stand when the helper takes it. There is no default: whoever makes a job says
/// which of these it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Authority {
    /// The owner, in the window or at the command line on this Mac. Only a stop of everything holds it back.
    Owner,
    /// Calendar, Reminders, Notes and Shortcuts for a caller whose Reach opens them. No lease is behind it, so only a
    /// stop of everything holds it back.
    Reach,
    /// The owner looks at an app that a chat has (a picked window, the live picture): some chat must still have it.
    AppView { bundle_id: String },
    /// A chat, under the one lease it had for the app when it asked.
    Lease {
        session_id: String,
        lease_id: String,
    },
    /// A chat, under any lease it has: the list of its apps.
    AnyLease { session_id: String },
    /// A chat's action, under the op that was set aside for it. `needs_lease`: nobody said Yes to exactly this, so
    /// the lease behind it must be live too. After the owner's Yes the held op alone counts (ADR 0007, decision 3).
    Op {
        hold: u64,
        needs_lease: bool,
        revision: Option<u64>,
    },
    /// A chat that asks for an app it has no lease for yet: who made the app, and the hotkey ahead of the card. A stop
    /// of that chat or that app starts no helper for it.
    Asks {
        session_id: String,
        bundle_id: String,
    },
    /// The owner's Yes on a card of this chat for this app. It also counts after a stop of everything, which a Yes
    /// opens again for that one app.
    Yes {
        session_id: String,
        bundle_id: String,
    },
}

/// The helper whose every write asks one gate right before the write, a gate that a stop closes first (v7), and that
/// ends at once at Pause and Esc (v8). The core gives no write, no hotkey and no look into an app's windows to an older
/// one: a stop would not hold in it.
pub const HANDS_ACT_PROTOCOL: u32 = 8;
pub(super) const GUIDE_PROTOCOL: u32 = 9;

/// What a job is to the gate.
#[derive(Debug, Clone, Copy)]
pub(super) struct Class {
    /// It changes nothing: an answer that comes back after its authority ended is dropped.
    pub(super) reads: bool,
    /// The oldest helper that may have it.
    pub(super) floor: u32,
}

/// Every job the core sends to the helper. `None`: no such job.
pub(super) fn class(home: &Path, op: &str, args: &Value) -> Option<Class> {
    let picture = || signin::picture_protocol(home, HANDS_ACT_PROTOCOL);
    let (writes, floor) = match op {
        // `verbs::verb_act` says which verb acts, the same match that dispatches it. A verb this build cannot read
        // acts. The check ahead of an action reads only.
        "guide_preview" => (true, GUIDE_PROTOCOL),
        "hands_verb"
            if args.get("batch_until_ms").is_some() || args["verb"]["verb"] == "highlight" =>
        {
            (
                args["precheck"] != true && args["verb"]["verb"] != "snapshot",
                GUIDE_PROTOCOL,
            )
        }
        "hands_verb" => match args.get("verb").map(HandVerb::deserialize) {
            Some(Ok(HandVerb::Screenshot { .. })) => (false, picture()),
            Some(Ok(verb)) if verbs::verb_act(&verb).is_none() => (false, HANDS_ACT_PROTOCOL),
            _ => (args["precheck"] != Value::Bool(true), HANDS_ACT_PROTOCOL),
        },
        "kill_switch_arm" | "app_identify" | "app_icon" | "apps_running" => {
            (false, HANDS_ACT_PROTOCOL)
        }
        "witness_pick" | "live_stream_start" => (false, picture()),
        "sign_in_place" | "sign_in_drain" | "sign_in_form" => {
            (false, signin::SIGN_IN_PROTOCOL.max(HANDS_ACT_PROTOCOL))
        }
        "fill_look" | "vault_list" | "vault_unlock" | "secret_sheet" | "secret_sheet_state"
        | "code_panel" => (false, vault::VAULT_PROTOCOL.max(HANDS_ACT_PROTOCOL)),
        "fill_secret" | "vault_remove" | "vault_wipe" => {
            (true, vault::VAULT_PROTOCOL.max(HANDS_ACT_PROTOCOL))
        }
        "calendar_list" | "calendar_get" | "reminders_list" | "notes_search" | "notes_read"
        | "shortcut_list" => (false, 0),
        op if crate::outbox::is_helper_op(op) => (true, HANDS_ACT_PROTOCOL),
        _ => return None,
    };
    Some(Class {
        reads: !writes,
        floor: if writes {
            floor.max(HANDS_ACT_PROTOCOL)
        } else {
            floor
        },
    })
}

/// Why nothing may go to the helper under `under` at this moment; `None` when it may.
pub(crate) fn refusal(home: &Path, under: &Authority) -> Option<String> {
    let scopes = match latch::standing(home) {
        latch::Standing::Shut(why) => return Some(why),
        latch::Standing::Stops(scopes) => scopes,
    };
    let all = scopes.contains(&latch::LatchScope::All);
    let leases = lease::for_home(home);
    let now_ms = crate::queue::now_ms();
    let ended = |what: &str| Some(HandsRefusalCode::AppDenied.format(what));
    // A run nobody watches that is over takes every job of its chat with it, whatever lease the chat still has. The
    // owner's Yes is not held back: it is the owner who goes on. (A held op asks the same in `op_stands`.)
    if let Authority::Lease { session_id, .. }
    | Authority::AnyLease { session_id }
    | Authority::Asks { session_id, .. } = under
        && let Err(over) = leases.check_run(session_id)
    {
        return Some(over);
    }
    match under {
        Authority::Owner | Authority::Reach => all.then(latch::stopped),
        Authority::AppView { bundle_id } => {
            if all {
                return Some(latch::stopped());
            }
            if leases.has_any_lease_for_bundle(bundle_id, now_ms) {
                return None;
            }
            ended("no chat has a Hands lease for this app any more; nothing was shown")
        }
        // A lease or a held op that is still there under a stop of everything was given after it: that stop ended
        // every lease and op before.
        Authority::Lease {
            session_id,
            lease_id,
        } => match leases.lease_stands(session_id, lease_id, now_ms) {
            true => None,
            false => ended("the Hands lease behind this ended; nothing ran"),
        },
        Authority::AnyLease { session_id } => {
            match leases.list(Some(session_id), now_ms).is_empty() {
                true => ended("this chat has no Hands lease any more; nothing ran"),
                false => None,
            }
        }
        Authority::Op {
            hold, needs_lease, ..
        } => leases
            .op_stands(*hold, *needs_lease, now_ms)
            .err()
            .map(|e| e.told()),
        Authority::Asks {
            session_id,
            bundle_id,
        } => scopes
            .iter()
            .any(|s| s.covers(session_id, bundle_id))
            .then(latch::stopped),
        Authority::Yes { .. } => None,
    }
}

/// The helper takes a job that writes. An action under a held op is marked as sent there, in the same step that looks
/// whether the op is still held: what the Digest counts as "may have reached the app" is exactly what left here.
pub(super) fn sent(home: &Path, under: &Authority) -> Result<(), String> {
    let Authority::Op {
        hold,
        needs_lease,
        revision,
    } = under
    else {
        return Ok(());
    };
    let send = || {
        lease::for_home(home).send_op(*hold, *needs_lease, || {
            if let latch::Standing::Shut(why) = latch::standing(home) {
                return Err(why);
            }
            if revision.is_some_and(|expected| super::authority::revision(home) != expected) {
                return Err(lease::StartRefused::Revoked.told());
            }
            Ok(())
        })
    };
    if revision.is_some() {
        super::authority::with_sealed(home, send)
            .ok_or_else(|| lease::StartRefused::Revoked.told())?
    } else {
        send()
    }
}

/// Why no helper may be started for a job under `under`. Enforces the same rule as `refusal` before launching.
pub(super) fn no_start(home: &Path, under: &Authority) -> Option<String> {
    refusal(home, under)
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
