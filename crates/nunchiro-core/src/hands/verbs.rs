//! Closed Layer 2 `HandVerb` validation and dispatch through the `Nunchiro Hands.app` job broker.
//!
//! Enforces:
//! - Caller authorization: local owner (not under a holder) or a session holding live `hands`
//!   Reach (never an outside token or a relayed peer).
//! - Defense-in-depth hard denylist + `(bundle_id, team_id)` allowlist lookup BEFORE queuing
//!   any job to `Nunchiro Hands.app` (mirrored and re-verified against live `SecCode` inside
//!   the Swift helper).
//! - Honest `pixel_witness_unavailable` handoff stub for `HandVerb::Screenshot` until streamless
//!   `SCContentSharingPicker` lands.
use super::allowlist::{AllowlistStore, format_policy_refusal};
use super::{HandsCaller, broker, stage};
use nunchiro_safety::{AppIdentity, HandsPolicyRefusal, check_hard_denylist, decide_target_app};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
use serde_json::{Value, json};
use std::path::Path;

/// Fail-closed caller check for Layer 2 closed AX verbs.
pub fn check_hands_verb_caller(caller: &HandsCaller) -> Result<(), String> {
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

fn filter_apps_reply(data: Value, active: &[nunchiro_safety::AllowedAppEntry]) -> Value {
    let Some(mut obj) = data.as_object().cloned() else {
        return data;
    };
    let Some(apps) = obj.get("apps").and_then(Value::as_array) else {
        return Value::Object(obj);
    };
    let filtered: Vec<Value> = apps
        .iter()
        .filter(|entry| {
            let bundle_id = entry.get("bundle_id").and_then(Value::as_str);
            let team_id = entry.get("team_id").and_then(Value::as_str);
            let app_name = entry.get("name").and_then(Value::as_str);
            let exe_name = entry.get("executable").and_then(Value::as_str);
            let is_apple_platform = entry
                .get("is_apple_platform")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let id = AppIdentity {
                bundle_id,
                team_id: team_id.filter(|t| !t.is_empty()),
                app_name,
                executable_name: exe_name,
                is_apple_platform,
            };
            decide_target_app(&id, active).is_ok()
        })
        .cloned()
        .collect();
    obj.insert("apps".into(), Value::Array(filtered));
    Value::Object(obj)
}

fn resolve_target_entry(
    home: &Path,
    bundle_id: &str,
) -> Result<nunchiro_safety::AllowedAppEntry, String> {
    let probe = AppIdentity {
        bundle_id: Some(bundle_id.trim()),
        ..AppIdentity::default()
    };
    if let Some(cat) = check_hard_denylist(&probe) {
        return Err(format_policy_refusal(HandsPolicyRefusal::HardDenied(cat)));
    }
    AllowlistStore::with_lock(home, |store| store.lookup_active(bundle_id))
}

fn dispatch_targeted_verb(
    home: &Path,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
) -> Result<HandsReply, String> {
    let entry = resolve_target_entry(home, bundle_id)?;
    let verb_json = serde_json::to_value(verb).map_err(|e| e.to_string())?;
    let payload = json!({
        "expected_bundle_id": entry.bundle_id,
        "expected_team_id": entry.team_id,
        "electron": entry.electron,
        "allow_browser": entry.allow_browser,
        "snapshot_id": snapshot_id,
        "verb": verb_json,
    });
    stage::ensure_helper_running(home);
    let data = broker::for_home(home).run("hands_verb", payload, broker::BRIDGE_WAIT)?;
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
}

/// Validates and dispatches one closed `HandVerb` request.
pub fn handle_verb(
    home: &Path,
    caller: &HandsCaller,
    target: Option<String>,
    snapshot_id: Option<String>,
    verb: HandVerb,
) -> Result<HandsReply, String> {
    check_hands_verb_caller(caller)?;
    match &verb {
        HandVerb::Handoff { reason } => Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data: json!({
                "handoff": true,
                "reason": reason,
            }),
        }),
        HandVerb::Screenshot { window } => {
            if let Some(t) = target.as_deref() {
                let _ = resolve_target_entry(home, t)?;
            }
            Ok(HandsReply::VerbResult {
                verb: verb.verb_name().to_string(),
                data: json!({
                    "handoff": true,
                    "reason": "pixel_witness_unavailable",
                    "window": window,
                    "detail": "Streamless screenshot witness is not enabled yet; hand off to owner.",
                }),
            })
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
            dispatch_targeted_verb(home, app, snapshot_id, &verb)
        }
        HandVerb::Menu { path } => {
            if path.is_empty() || path.iter().any(|p| p.trim().is_empty()) {
                return Err(HandsRefusalCode::UnsupportedOp
                    .format("menu verb requires a non-empty menu path"));
            }
            let Some(bundle_id) = target.as_deref().filter(|s| !s.trim().is_empty()) else {
                return Err(HandsRefusalCode::AppNotAllowed
                    .format("target bundle_id is required for this Hands verb"));
            };
            dispatch_targeted_verb(home, bundle_id, snapshot_id, &verb)
        }
        HandVerb::Snapshot { .. }
        | HandVerb::Press { .. }
        | HandVerb::SetValue { .. }
        | HandVerb::Select { .. }
        | HandVerb::Scroll { .. } => {
            let Some(bundle_id) = target.as_deref().filter(|s| !s.trim().is_empty()) else {
                return Err(HandsRefusalCode::AppNotAllowed
                    .format("target bundle_id is required for this Hands verb"));
            };
            dispatch_targeted_verb(home, bundle_id, snapshot_id, &verb)
        }
    }
}
