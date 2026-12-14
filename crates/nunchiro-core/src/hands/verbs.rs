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
//! - Honest `pixel_witness_unavailable` handoff stub for `HandVerb::Screenshot` until streamless
//!   `SCContentSharingPicker` lands.
use super::allowlist::{AllowlistStore, format_policy_refusal};
use super::{HandsCaller, OutboxBridge, broker, lease, stage, step};
use nunchiro_safety::{
    APPLE_PLATFORM_TEAM_ID, AppIdentity, HandsAppPermit, HandsControlFacts, HandsPolicyRefusal,
    HandsVerbKind, StepDecision, check_hard_denylist, decide_hands_step, decide_target_app,
};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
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

#[derive(Default)]
struct HelperVerbOpts<'a> {
    snapshot_id: Option<&'a str>,
    precheck: bool,
    expected_witness_hash: Option<&'a str>,
}

fn run_helper_verb(
    home: &Path,
    caller: &HandsCaller,
    permit: HandsAppPermit,
    allow_browser: bool,
    verb: &HandVerb,
    opts: HelperVerbOpts<'_>,
) -> Result<Value, String> {
    let verb_json = serde_json::to_value(verb).map_err(|e| e.to_string())?;
    let mut payload = json!({
        "expected_bundle_id": permit.bundle_id(),
        "expected_team_id": permit.team_id(),
        "electron": permit.electron(),
        "allow_browser": allow_browser,
        "caller_key": caller.caller_key(),
        "snapshot_id": opts.snapshot_id,
        "verb": verb_json,
    });
    if opts.precheck {
        payload["precheck"] = json!(true);
    }
    if let Some(wh) = opts.expected_witness_hash {
        payload["expected_witness_hash"] = json!(wh);
    }
    drop(permit);
    stage::ensure_helper_running(home);
    broker::for_home(home).run("hands_verb", payload, broker::BRIDGE_WAIT)
}

fn dispatch_targeted_verb(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
) -> Result<HandsReply, String> {
    let (permit, allow_browser) = mint_target_permit(home, bundle_id)?;
    let data = run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id: snapshot_id.as_deref(),
            ..Default::default()
        },
    )?;
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
}

fn control_facts<'a>(
    verb: &'a HandVerb,
    witness: &'a step::LiveElementWitness,
    menu_refs: &'a [&'a str],
) -> HandsControlFacts<'a> {
    let (kind, option) = match verb {
        HandVerb::Press { .. } => (HandsVerbKind::Press, None),
        HandVerb::SetValue { .. } => (HandsVerbKind::SetValue, None),
        HandVerb::Select { option, .. } => (HandsVerbKind::Select, Some(option.as_str())),
        HandVerb::Menu { .. } => (HandsVerbKind::Menu, None),
        HandVerb::Scroll { .. } => (HandsVerbKind::Scroll, None),
        _ => (HandsVerbKind::Press, None),
    };
    HandsControlFacts {
        verb: kind,
        role: &witness.role,
        title: &witness.title,
        label: &witness.label,
        description: &witness.description,
        identifier: &witness.identifier,
        window_title: &witness.window_title,
        is_default_button: witness.is_default_button,
        option,
        menu_path: menu_refs,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_step_decision(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    verified_bundle: &str,
    verified_team: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    witness: &step::LiveElementWitness,
    decision: StepDecision,
    approved: bool,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    match decision {
        StepDecision::Pay => {
            let fallback = match verb {
                HandVerb::Menu { path } => path.join(" ▸ "),
                HandVerb::Select { option, .. } => option.clone(),
                _ => verb.verb_name().to_string(),
            };
            let card = step::build_pay_handoff_card(
                session_id,
                verified_bundle,
                verified_team,
                witness,
                &fallback,
            );
            let card_id = outbox.ask_hands_card(card)?;
            let app = witness.app_name.as_deref().unwrap_or(verified_bundle);
            Ok(HandsReply::VerbResult {
                verb: verb.verb_name().to_string(),
                data: json!({
                    "handoff": true,
                    "reason": "pay",
                    "card": card_id,
                    "waiting": step::told_pay(app),
                }),
            })
        }
        StepDecision::Step(state) => {
            let card = step::build_step_card(
                session_id,
                verified_bundle,
                verified_team,
                snapshot_id,
                verb,
                witness,
                state.clone(),
                None,
            );
            let summary = match &card {
                crate::queue::OwnerAsk::Step { hands: Some(h), .. } => h.verb_summary.clone(),
                _ => verb.verb_name().to_string(),
            };
            let card_id = outbox.ask_hands_card(card)?;
            Ok(HandsReply::VerbResult {
                verb: verb.verb_name().to_string(),
                data: json!({
                    "waiting": step::told_step(&summary, verified_bundle, &card_id),
                    "card": card_id,
                    "step": true,
                    "state": state,
                }),
            })
        }
        StepDecision::Refuse(detail) => Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data: json!({
                "handoff": true,
                "reason": "ref_stale",
                "detail": detail,
            }),
        }),
        StepDecision::Press(_) => {
            let exec_now = crate::queue::now_ms();
            let leases = lease::for_home(home);
            let (exec_permit, exec_allow_browser) = mint_target_permit(home, verified_bundle)?;
            if !approved {
                leases.consume_op(session_id, verified_bundle, verified_team, exec_now)?;
            } else {
                leases.check_active(session_id, verified_bundle, verified_team, exec_now)?;
            }
            let data = run_helper_verb(
                home,
                caller,
                exec_permit,
                exec_allow_browser,
                verb,
                HelperVerbOpts {
                    snapshot_id: snapshot_id.as_deref(),
                    precheck: false,
                    expected_witness_hash: witness.helper_witness_hash.as_deref(),
                },
            )?;
            Ok(HandsReply::VerbResult {
                verb: verb.verb_name().to_string(),
                data,
            })
        }
    }
}

fn dispatch_agent_mutating_verb(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let now_ms = crate::queue::now_ms();
    let (permit, allow_browser) = mint_target_permit(home, bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    let leases = lease::for_home(home);
    leases.check_active(session_id, &verified_bundle, &verified_team, now_ms)?;

    if matches!(verb, HandVerb::Scroll { .. }) {
        leases.consume_op(session_id, &verified_bundle, &verified_team, now_ms)?;
        let data = run_helper_verb(
            home,
            caller,
            permit,
            allow_browser,
            verb,
            HelperVerbOpts {
                snapshot_id: snapshot_id.as_deref(),
                ..Default::default()
            },
        )?;
        return Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data,
        });
    }

    // Phase 1: read-only helper pre-check BEFORE any mutating verb runs (never execute first).
    let inspect = run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id: snapshot_id.as_deref(),
            precheck: true,
            expected_witness_hash: None,
        },
    )?;
    if inspect.get("handoff").and_then(Value::as_bool) == Some(true) {
        return Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data: inspect,
        });
    }

    let witness = step::LiveElementWitness::from_helper_json(&inspect);
    let state_hash = step::witness_state_hash(
        &verified_bundle,
        &verified_team,
        snapshot_id.as_deref(),
        verb,
        &witness,
    );
    let menu_refs: Vec<&str> = match verb {
        HandVerb::Menu { path } => path.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let facts = control_facts(verb, &witness, &menu_refs);
    let approved_state = step::take_approval(
        home,
        session_id,
        &verified_bundle,
        &verified_team,
        snapshot_id.as_deref(),
        verb,
        crate::queue::now_ms(),
    );
    let decision = decide_hands_step(&facts, &state_hash, approved_state.as_deref());
    apply_step_decision(
        home,
        caller,
        session_id,
        &verified_bundle,
        &verified_team,
        snapshot_id,
        verb,
        &witness,
        decision,
        approved_state.is_some(),
        outbox,
    )
}

fn dispatch_for_caller(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    if is_mutating_verb(verb)
        && let Some(sid) = caller.session_id.as_deref()
    {
        return dispatch_agent_mutating_verb(
            home,
            caller,
            sid,
            bundle_id,
            snapshot_id,
            verb,
            outbox,
        );
    }
    dispatch_targeted_verb(home, caller, bundle_id, snapshot_id, verb)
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
                let (permit, _) = mint_target_permit(home, t)?;
                drop(permit);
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
        HandVerb::Snapshot { .. } | HandVerb::Scroll { .. } => {
            let bundle_id = require_target(target.as_deref())?;
            dispatch_for_caller(home, caller, bundle_id, snapshot_id, &verb, outbox)
        }
    }
}
