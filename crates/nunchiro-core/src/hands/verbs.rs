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
//!     - `Commit` -> witnessed `OwnerAsk::Step` card (single-use approval bound to witness hash;
//!       UI drift returns `ref_stale` fail-closed).
//!     - `Safe` -> consumes 1 op from the active lease and dispatches with `expected_witness_hash`.
//! - Streamless on-demand PNG witness capture (`HandVerb::Screenshot` and per-verb element ring):
//!   when a required pixel witness is unavailable, returns structured Handoff
//!   (`pixel_witness_unavailable`) and never silently substitutes an AX outline.
mod facts;
mod run;

use super::allowlist::{AllowlistStore, format_policy_refusal};
use super::{HandsCaller, OutboxBridge, broker, stage, step};
use facts::{filter_apps_reply, record_verb_outcome};
use nunchiro_safety::{
    APPLE_PLATFORM_TEAM_ID, AppIdentity, HandsAppPermit, HandsPolicyRefusal, check_hard_denylist,
    decide_target_app,
};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
use run::{dispatch_for_caller, dispatch_targeted_verb, handle_screenshot};
use serde_json::{Value, json};
use std::path::Path;

fn is_mutating_verb(verb: &HandVerb) -> bool {
    matches!(
        verb,
        HandVerb::Press { .. }
            | HandVerb::SetValue { .. }
            | HandVerb::Select { .. }
            | HandVerb::Menu { .. }
            | HandVerb::Scroll { .. }
    )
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
    match caller.reach {
        Some(r) if r.hands => Ok(()),
        _ => Err(HandsRefusalCode::ReachDenied
            .format("Hands AX verbs require `hands` Reach (fail-closed)")),
    }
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

fn require_target(target: Option<&str>) -> Result<&str, String> {
    target.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
        HandsRefusalCode::AppNotAllowed.format("target bundle_id is required for this Hands verb")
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
    let res = match &verb {
        HandVerb::Handoff { reason } => Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data: json!({
                "handoff": true,
                "reason": reason,
            }),
        }),
        HandVerb::Screenshot { window } => {
            handle_screenshot(home, caller, target.as_deref(), window)
        }
        HandVerb::Apps => {
            let active = AllowlistStore::with_lock(home, |s| Ok(s.active_safety_entries()))?;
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
            stage::ensure_helper_running(home);
            let raw = broker::for_home(home).run("hands_verb", payload, broker::BRIDGE_WAIT)?;
            Ok(HandsReply::VerbResult {
                verb: verb.verb_name().to_string(),
                data: filter_apps_reply(raw, &active),
            })
        }
        HandVerb::Windows { app } => {
            if let Some(t) = target.as_deref()
                && !t.eq_ignore_ascii_case(app)
            {
                return Err(HandsRefusalCode::AppNotAllowed
                    .format("target bundle_id does not match windows verb app"));
            }
            dispatch_targeted_verb(home, caller, app, snapshot_id, &verb)
        }
        HandVerb::Menu { path } => {
            if path.is_empty() || path.iter().any(|p| p.trim().is_empty()) {
                return Err(HandsRefusalCode::UnsupportedOp
                    .format("menu verb requires a non-empty menu path"));
            }
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(home, caller, bundle_id, snapshot_id, &verb, outbox)
        }
        HandVerb::Press { .. } | HandVerb::SetValue { .. } | HandVerb::Select { .. } => {
            if snapshot_id.as_deref().is_none_or(|s| s.trim().is_empty()) {
                return Err(HandsRefusalCode::UnsupportedOp
                    .format("snapshot_id is required for press, set_value, and select"));
            }
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(home, caller, bundle_id, snapshot_id, &verb, outbox)
        }
        HandVerb::Snapshot { .. } => {
            let bundle_id = require_target(target.as_deref())?;
            if let Some(sid) = caller.session_id.as_deref() {
                step::invalidate_for(home, sid, bundle_id);
            }
            dispatch_for_caller(home, caller, bundle_id, snapshot_id, &verb, outbox)
        }
        HandVerb::Scroll { .. } => {
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(home, caller, bundle_id, snapshot_id, &verb, outbox)
        }
    };
    record_verb_outcome(home, caller, &log_bundle, &verb, &res, None);
    res
}
