//! Closed Layer 2 `HandVerb` validation, per-app lease enforcement, commit/`Pay` classification,
//! and dispatch through the `Nunchiro Hands.app` job broker.
//!
//! Enforces:
//! - Caller authorization: local owner (not under a holder) or a session holding live `hands`
//!   Reach (never an outside token or a relayed peer).
//! - Defense-in-depth hard denylist + `(bundle_id, team_id)` allowlist permit minting
//!   (`HandsAppPermit`) BEFORE queuing any job to `Nunchiro Hands.app` (mirrored and re-verified
//!   against live `SecCode` inside the Swift helper).
//! - For agent sessions executing mutating verbs (`Press`, `SetValue`, `Select`, `Menu`, `Scroll`):
//!   - Active, non-expired, non-revoked per-app lease bound to `(session_id, bundle_id, team_id)`
//!     with kill-switch ready (`HandsRefusalCode::AppDenied` otherwise).
//!   - Mandatory non-empty `snapshot_id` for `Press`, `SetValue`, and `Select`.
//!   - Read-only helper pre-check BEFORE executing `Press`, `SetValue`, `Select`, or `Menu`,
//!     classified through `nunchiro_safety::step::decide_hands_step`:
//!     - `Pay` -> Tier 1 `OwnerAsk::Handoff { reason: pay }` (never executes, never offers Yes).
//!     - `Commit` -> witnessed `OwnerAsk::Step` card that holds 1 op. The owner's Yes runs it once from the core
//!       (`run_approved`), bound to the witness hash; UI drift ends it as `ref_stale` fail-closed.
//!     - `Safe` -> reserves 1 op from the active lease and dispatches with `expected_witness_hash`; the op goes back
//!       when nothing ran.
//! - Streamless on-demand PNG witness capture (`HandVerb::Screenshot` and per-verb element ring):
//!   when a required pixel witness is unavailable, returns structured Handoff
//!   (`pixel_witness_unavailable`) and never silently substitutes an AX outline.
mod facts;
pub(super) mod run;

use super::allowlist::{AllowlistStore, format_policy_refusal};
use super::gate::Authority;
use super::{HandsCaller, HandsDoor, OutboxBridge, broker, lease};
use facts::{filter_apps_reply, record_verb_outcome};
use nunchiro_safety::{
    APPLE_PLATFORM_TEAM_ID, AppIdentity, HandsAppPermit, HandsPolicyRefusal, HandsVerbKind,
    check_hard_denylist, decide_target_app,
};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
pub(super) use run::ensure_kill_switch_for_session_action;
pub(crate) use run::run_approved;
use run::{Deadline, dispatch_for_caller, dispatch_targeted_verb, handle_screenshot};
use serde_json::{Value, json};
use std::path::Path;

/// The one place that says whether a verb acts in an app, and as what. Dispatch, classification and the cancelling of
/// queued jobs all ask it, and it names every verb: a new one does not build until it is decided here.
pub(crate) fn verb_act(verb: &HandVerb) -> Option<HandsVerbKind> {
    match verb {
        HandVerb::Highlight {
            cue: nunchiro_wire::HighlightCue::TypeHere,
            ..
        }
        | HandVerb::SetValue { .. } => Some(HandsVerbKind::SetValue),
        HandVerb::Highlight { .. } | HandVerb::Press { .. } => Some(HandsVerbKind::Press),
        HandVerb::Select { .. } => Some(HandsVerbKind::Select),
        HandVerb::Menu { .. } => Some(HandsVerbKind::Menu),
        HandVerb::Scroll { .. } => Some(HandsVerbKind::Scroll),
        HandVerb::Apps
        | HandVerb::Windows { .. }
        | HandVerb::Snapshot { .. }
        | HandVerb::Screenshot { .. }
        | HandVerb::Handoff { .. } => None,
    }
}

/// Fail-closed caller check for Layer 2 closed AX verbs and Hands lease requests.
pub fn check_hands_caller(caller: &HandsCaller) -> Result<(), String> {
    if caller.outside_token {
        return Err(HandsRefusalCode::PermissionDenied
            .format("outside tokens cannot invoke Hands AX verbs"));
    }
    if caller.owner && caller.session_id.is_none() {
        if caller.under_holder {
            return Err(HandsRefusalCode::PermissionDenied
                .format("agent shell under another Nunchiro core cannot invoke Hands AX verbs"));
        }
        return Ok(());
    }
    if caller.session_id.is_none() {
        return Err(HandsRefusalCode::PermissionDenied.format("unauthorized caller"));
    }
    if caller.door == HandsDoor::Closed {
        return Err(HandsRefusalCode::ReachDenied
            .format("Hands AX verbs require `hands` Reach (fail-closed)"));
    }
    Ok(())
}

/// Backward-compatible wrapper preserving `check_hands_verb_caller` signature.
pub fn check_hands_verb_caller(caller: &HandsCaller, _verb: &HandVerb) -> Result<(), String> {
    check_hands_caller(caller)
}

/// Evaluates hard denylist + active `(bundle_id, team_id)` allowlist and mints a consuming permit.
pub(crate) fn mint_target_permit(
    home: &Path,
    bundle_id: &str,
) -> Result<(HandsAppPermit, bool), String> {
    let probe = AppIdentity {
        bundle_id: Some(bundle_id.trim()),
        ..AppIdentity::default()
    };
    if let Some(cat) = check_hard_denylist(&probe) {
        return Err(format_policy_refusal(HandsPolicyRefusal::HardDenied(cat)));
    }
    let (entry, active) = AllowlistStore::with_lock(home, |store| {
        let entry = store.lookup_active(bundle_id)?;
        Ok((entry, store.active_safety_entries()))
    })?;
    let is_apple = entry.team_id == APPLE_PLATFORM_TEAM_ID;
    let id = AppIdentity {
        bundle_id: Some(&entry.bundle_id),
        team_id: if is_apple {
            None
        } else {
            Some(entry.team_id.as_str())
        },
        app_name: None,
        executable_name: None,
        is_apple_platform: is_apple,
    };
    let permit = decide_target_app(&id, &active).map_err(format_policy_refusal)?;
    Ok((permit, entry.allow_browser))
}

/// `mint_target_permit` for a caller, with what its door keeps shut.
pub(crate) fn permit_for(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
) -> Result<(HandsAppPermit, bool), String> {
    let (permit, allow_browser) = mint_target_permit(home, bundle_id)?;
    caller.door.check_app(permit.bundle_id(), allow_browser)?;
    Ok((permit, allow_browser))
}

/// A hand-off names no app to check, so a plain chat needs some app the owner gave it.
fn check_handoff(home: &Path, caller: &HandsCaller) -> Result<(), String> {
    if caller.door == HandsDoor::ByOwnerCard
        && lease::for_home(home)
            .list(caller.session_id.as_deref(), crate::queue::now_ms())
            .is_empty()
    {
        return Err(HandsRefusalCode::AppDenied
            .format("this chat has no Hands lease; request one with hands_lease_request"));
    }
    Ok(())
}

fn require_target(target: Option<&str>) -> Result<&str, String> {
    target.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
        HandsRefusalCode::AppNotAllowed.format("target bundle_id is required for this Hands verb")
    })
}

fn require_snapshot_id(snapshot_id: Option<&str>) -> Result<(), String> {
    if snapshot_id.is_none_or(|s| s.trim().is_empty()) {
        return Err(HandsRefusalCode::UnsupportedOp
            .format("snapshot_id is required for press, set_value, select, menu, and scroll"));
    }
    Ok(())
}

fn dispatch_apps_verb(
    home: &Path,
    caller: &HandsCaller,
    deadline: Deadline,
) -> Result<HandsReply, String> {
    let mut active = AllowlistStore::with_lock(home, |s| Ok(s.active_safety_entries()))?;
    // A chat hears of the apps it has a lease for at that moment, and of no other.
    let leased = |active: &mut Vec<nunchiro_safety::AllowedAppEntry>, sid: &str| {
        let session_leases = lease::for_home(home).list(Some(sid), crate::queue::now_ms());
        active.retain(|entry| {
            session_leases.iter().any(|l| {
                l.bundle_id.eq_ignore_ascii_case(&entry.bundle_id) && l.team_id == entry.team_id
            })
        });
    };
    let mut under = Authority::Owner;
    if let Some(sid) = caller.session_id.as_deref() {
        lease::refresh_kill_switch_from_broker(home);
        leased(&mut active, sid);
        if active.is_empty() {
            return Ok(HandsReply::VerbResult {
                verb: "apps".to_string(),
                data: json!({ "apps": [] }),
            });
        }
        under = Authority::AnyLease {
            session_id: sid.to_string(),
        };
    }
    let allowlist_json: Vec<Value> = active
        .iter()
        .map(|e| {
            json!({
                "bundle_id": e.bundle_id,
                "team_id": e.team_id,
                "electron": e.electron,
                "allow_browser": e.allow_browser,
            })
        })
        .collect();
    let payload = json!({
        "verb": { "verb": "apps" },
        "allowlist": allowlist_json,
    });
    let raw = broker::for_home(home).run("hands_verb", payload, &under, deadline.left())?;
    // Read again now that the helper answered: a lease that ended meanwhile names its app no more.
    if let Some(sid) = caller.session_id.as_deref() {
        leased(&mut active, sid);
    }
    let mut filtered = filter_apps_reply(raw, &active);
    facts::redact_json_reply(&mut filtered);
    Ok(HandsReply::VerbResult {
        verb: "apps".to_string(),
        data: filtered,
    })
}

/// Validates and dispatches one closed `HandVerb` request.
pub fn handle_verb(
    home: &Path,
    caller: &HandsCaller,
    target: Option<String>,
    snapshot_id: Option<String>,
    verb: HandVerb,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let deadline = Deadline::start();
    check_hands_caller(caller)?;
    if !matches!(verb, HandVerb::Handoff { .. })
        && let Some(sid) = caller.session_id.as_deref()
    {
        crate::team::mark_outside(home, sid, crate::team::Source::Tool).map_err(|e| {
            HandsRefusalCode::EffectBlocked.format(&format!(
                "the seat's Hands read was not marked, so nothing ran: {e}"
            ))
        })?;
    }
    let log_bundle = target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(match &verb {
            HandVerb::Windows { app } => Some(app.as_str()),
            _ => None,
        })
        .unwrap_or("")
        .to_string();
    // Read before the verb: its last action can end the lease.
    let read_text = facts::may_read_text(home, caller, &log_bundle);
    let mut res = match &verb {
        HandVerb::Handoff { reason } => {
            check_handoff(home, caller).map(|()| HandsReply::VerbResult {
                verb: verb.verb_name().to_string(),
                data: json!({
                    "handoff": true,
                    "reason": reason,
                }),
            })
        }
        HandVerb::Screenshot { window } => {
            handle_screenshot(home, caller, target.as_deref(), window, deadline)
        }
        HandVerb::Apps => dispatch_apps_verb(home, caller, deadline),
        HandVerb::Windows { app } => {
            if let Some(t) = target.as_deref()
                && !t.eq_ignore_ascii_case(app)
            {
                return Err(HandsRefusalCode::AppNotAllowed
                    .format("target bundle_id does not match windows verb app"));
            }
            dispatch_targeted_verb(home, caller, app, snapshot_id, &verb, deadline)
        }
        HandVerb::Menu { path } => {
            if path.is_empty() || path.iter().any(|p| p.trim().is_empty()) {
                return Err(HandsRefusalCode::UnsupportedOp
                    .format("menu verb requires a non-empty menu path"));
            }
            require_snapshot_id(snapshot_id.as_deref())?;
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(
                home,
                caller,
                bundle_id,
                snapshot_id,
                &verb,
                deadline,
                outbox,
            )
        }
        HandVerb::Highlight { .. }
        | HandVerb::Press { .. }
        | HandVerb::SetValue { .. }
        | HandVerb::Select { .. }
        | HandVerb::Scroll { .. } => {
            require_snapshot_id(snapshot_id.as_deref())?;
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(
                home,
                caller,
                bundle_id,
                snapshot_id,
                &verb,
                deadline,
                outbox,
            )
        }
        HandVerb::Snapshot { .. } => {
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(
                home,
                caller,
                bundle_id,
                snapshot_id,
                &verb,
                deadline,
                outbox,
            )
        }
    };
    record_verb_outcome(home, caller, &log_bundle, &verb, &res, None);
    // The owner can have begun to sign in since.
    let read_text = read_text && !super::taint::locked(home, &log_bundle);
    facts::show_session(caller, &mut res, read_text);
    res
}
