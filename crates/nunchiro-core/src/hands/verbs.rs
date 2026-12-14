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
use super::allowlist::{AllowlistStore, format_policy_refusal};
use super::log::{NewStepLog, StepLogStatus};
use super::witness::ElementRing;
use super::{HandsCaller, OutboxBridge, broker, lease, log, stage, step, witness};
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
    obj.remove("png_b64");
    obj.remove("png_sha256");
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
    min_protocol: u32,
    allow_picker: Option<bool>,
}

fn is_valid_witness_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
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
    if let Some(ap) = opts.allow_picker {
        payload["allow_picker"] = json!(ap);
    }
    drop(permit);
    stage::ensure_helper_running(home);
    broker::for_home(home).run_with_min_protocol(
        "hands_verb",
        payload,
        opts.min_protocol,
        broker::BRIDGE_WAIT,
    )
}

fn dispatch_targeted_verb(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
) -> Result<HandsReply, String> {
    let (permit, allow_browser) = mint_target_permit(home, bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let mut data = run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id: snapshot_id.as_deref(),
            min_protocol: if is_mutating_verb(verb) {
                nunchiro_wire::HANDS_PROTOCOL_VERSION
            } else {
                0
            },
            ..Default::default()
        },
    )?;
    // Strip any raw `png_b64` unconditionally so pixel payloads never leak to agent/caller replies.
    let _ = ingest_witness_png(
        home,
        &verified_bundle,
        &mut data,
        None,
        crate::queue::now_ms(),
    );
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
    let (kind, value_text, option) = match verb {
        HandVerb::Press { .. } => (HandsVerbKind::Press, None, None),
        HandVerb::SetValue { text, .. } => (HandsVerbKind::SetValue, Some(text.as_str()), None),
        HandVerb::Select { option, .. } => (HandsVerbKind::Select, None, Some(option.as_str())),
        HandVerb::Menu { .. } => (HandsVerbKind::Menu, None, None),
        HandVerb::Scroll { .. } => (HandsVerbKind::Scroll, None, None),
        _ => (HandsVerbKind::Press, None, None),
    };
    let option_attrs = [
        witness.option_title.as_str(),
        witness.option_label.as_str(),
        witness.option_description.as_str(),
        witness.option_identifier.as_str(),
    ];
    let option_pay = option_attrs
        .into_iter()
        .any(nunchiro_safety::step::has_pay_signal);
    let description = if nunchiro_safety::step::has_commit_signal(&witness.description) {
        witness.description.as_str()
    } else {
        option_attrs
            .into_iter()
            .find(|s| nunchiro_safety::step::has_commit_signal(s))
            .unwrap_or(witness.description.as_str())
    };
    HandsControlFacts {
        verb: kind,
        role: &witness.role,
        title: &witness.title,
        label: &witness.label,
        description,
        identifier: &witness.identifier,
        window_title: &witness.window_title,
        is_default_button: witness.is_default_button,
        pay_context: witness.pay_context || option_pay,
        truncated: witness.truncated,
        value_text,
        option,
        menu_path: menu_refs,
    }
}

fn ingest_witness_png(
    home: &Path,
    bundle_id: &str,
    data: &mut Value,
    fallback_ring: Option<&ElementRing>,
    now_ms: u64,
) -> Option<(String, Option<ElementRing>)> {
    // Strip raw pixel payload and untrusted sha256 UP FRONT before any early `?` return so raw
    // `png_b64` can NEVER reach an agent session even when validation or storage fails.
    let (b64_opt, claimed_sha) = if let Some(obj) = data.as_object_mut() {
        let b64 = obj
            .remove("png_b64")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.is_empty());
        let sha = obj
            .remove("png_sha256")
            .and_then(|v| v.as_str().map(String::from))
            .or_else(|| obj.get("sha256").and_then(Value::as_str).map(String::from));
        (b64, sha)
    } else {
        (None, None)
    };
    let b64 = b64_opt?;
    let win_title = data
        .get("window_title")
        .or_else(|| data.get("window"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let width = data.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
    let height = data.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
    let ring = data
        .get("element_ring")
        .and_then(ElementRing::from_json)
        .or_else(|| fallback_ring.cloned());
    let stored = witness::store_png_b64(
        home,
        &b64,
        claimed_sha.as_deref(),
        bundle_id,
        &win_title,
        width,
        height,
        ring,
        now_ms,
    )
    .ok()?;
    if let Some(obj) = data.as_object_mut() {
        obj.insert("png_sha256".into(), json!(stored.png_sha256));
        if stored.width > 0 {
            obj.insert("width".into(), json!(stored.width));
        }
        if stored.height > 0 {
            obj.insert("height".into(), json!(stored.height));
        }
    }
    Some((stored.png_sha256, stored.ring))
}

fn record_verb_outcome(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    verb: &HandVerb,
    reply: &Result<HandsReply, String>,
    ring_hint: Option<&ElementRing>,
) {
    let now_ms = crate::queue::now_ms();
    let (status, summary, ring_png_id, ring) = match reply {
        Ok(HandsReply::VerbResult { data, .. }) => {
            let png_id = data
                .get("png_sha256")
                .and_then(Value::as_str)
                .map(String::from);
            let ring = data
                .get("element_ring")
                .and_then(ElementRing::from_json)
                .or_else(|| ring_hint.cloned());
            if data.get("handoff").and_then(Value::as_bool) == Some(true) {
                let reason = data
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("handoff");
                (
                    StepLogStatus::Handoff,
                    format!("handoff: {reason}"),
                    png_id,
                    ring,
                )
            } else if data.get("step").and_then(Value::as_bool) == Some(true) {
                (
                    StepLogStatus::Handoff,
                    "witnessed commit step awaiting owner".to_string(),
                    png_id,
                    ring,
                )
            } else {
                if matches!(verb, HandVerb::Snapshot { .. }) {
                    let nodes = log::parse_ax_outline(data);
                    let win = data
                        .get("window_title")
                        .or_else(|| data.get("window"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    log::for_home(home).set_ax_outline(bundle_id.to_string(), win, now_ms, nodes);
                }
                let sum = match verb {
                    HandVerb::Snapshot { window, .. } => format!("snapshot {window}"),
                    HandVerb::Screenshot { window } => format!("screenshot {window}"),
                    other => other.verb_name().to_string(),
                };
                (StepLogStatus::Ok, sum, png_id, ring)
            }
        }
        Ok(_) => (
            StepLogStatus::Ok,
            verb.verb_name().to_string(),
            None,
            ring_hint.cloned(),
        ),
        Err(err) => {
            let st = if nunchiro_wire::CoreRefusalCode::parse(err)
                == Some(nunchiro_wire::CoreRefusalCode::MayHaveRun)
            {
                StepLogStatus::MayHaveRun
            } else {
                StepLogStatus::Refused
            };
            (st, err.clone(), None, ring_hint.cloned())
        }
    };
    if let Some(ref el_ring) = ring
        && matches!(status, StepLogStatus::Ok | StepLogStatus::Handoff)
    {
        update_live_cursor(home, caller, bundle_id, el_ring, None, verb, now_ms);
    }
    log::for_home(home).record(NewStepLog {
        ts_ms: now_ms,
        session_id: caller.session_id.clone(),
        bundle_id: bundle_id.to_string(),
        verb: verb.verb_name().to_string(),
        status,
        summary,
        ring_png_id,
        ring,
    });
}

fn update_live_cursor(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    ring: &ElementRing,
    label_hint: Option<&str>,
    verb: &HandVerb,
    now_ms: u64,
) {
    if bundle_id.is_empty() {
        return;
    }
    let has_lease = caller.session_id.is_none()
        || lease::for_home(home).has_any_lease_for_bundle(bundle_id, now_ms);
    if !has_lease {
        return;
    }
    let label = label_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(caller.session_id.as_deref())
        .unwrap_or("Hands");
    super::live::for_home(home).update_cursor_from_ring(
        bundle_id,
        ring,
        label,
        verb.verb_name(),
        caller.caller_key(),
        now_ms,
    );
}

fn screenshot_handoff(window: &str, detail: &str) -> HandsReply {
    HandsReply::VerbResult {
        verb: "screenshot".to_string(),
        data: json!({
            "handoff": true,
            "reason": "pixel_witness_unavailable",
            "window": window,
            "detail": detail,
        }),
    }
}

/// Evicts witness PNGs/outline/helper filter when the exhausted op was the last lease for
/// `verified_bundle` (or disarms if idle). Returns `true` when `verified_bundle`'s PNGs were evicted.
fn cleanup_after_lease_exhaustion(home: &Path, verified_bundle: &str) -> bool {
    let now_ms = crate::queue::now_ms();
    let evicted = !lease::for_home(home).has_any_lease_for_bundle(verified_bundle, now_ms);
    if evicted {
        witness::clear_bundle(home, verified_bundle);
        let had_live = super::live::for_home(home).clear_bundle(verified_bundle);
        log::for_home(home).clear_outline_for_bundle(verified_bundle);
        let broker = broker::for_home(home);
        broker.request_witness_evict(verified_bundle);
        if had_live {
            broker.request_live_stream_stop(Some(verified_bundle));
        }
    }
    lease::disarm_if_idle(home);
    evicted
}

fn handle_screenshot(
    home: &Path,
    caller: &HandsCaller,
    target: Option<&str>,
    window: &str,
) -> Result<HandsReply, String> {
    let Some(t) = target.filter(|s| !s.trim().is_empty()) else {
        return Ok(screenshot_handoff(
            window,
            "target bundle_id required for pixel witness screenshot",
        ));
    };
    let (permit, allow_browser) = mint_target_permit(home, t)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    if let Some(sid) = caller.session_id.as_deref() {
        lease::refresh_kill_switch_from_broker(home);
        let now_ms = crate::queue::now_ms();
        let leases = lease::for_home(home);
        if !leases.is_kill_switch_ready()
            && leases.has_live_lease(sid, &verified_bundle, &verified_team, now_ms)
        {
            stage::ensure_helper_running(home);
            lease::ensure_kill_switch_armed(home)?;
        }
        leases.check_active(
            sid,
            &verified_bundle,
            &verified_team,
            crate::queue::now_ms(),
        )?;
    }
    if !broker::for_home(home).status().available {
        drop(permit);
        witness::clear_latest(home);
        return Ok(screenshot_handoff(
            window,
            "Nunchiro Hands helper is offline; pixel witness unavailable",
        ));
    }
    let verb = HandVerb::Screenshot {
        window: window.to_string(),
    };
    let mut data = match run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        &verb,
        HelperVerbOpts {
            snapshot_id: None,
            precheck: false,
            expected_witness_hash: None,
            min_protocol: nunchiro_wire::HANDS_PROTOCOL_VERSION,
            allow_picker: Some(false),
        },
    ) {
        Ok(d) => d,
        Err(e)
            if nunchiro_wire::CoreRefusalCode::parse(&e)
                == Some(nunchiro_wire::CoreRefusalCode::MayHaveRun) =>
        {
            return Err(e);
        }
        Err(e) => {
            witness::clear_latest(home);
            return Ok(screenshot_handoff(window, &e));
        }
    };
    // Witness integrity rule: missing/cancelled/expired pixel witness MUST become Handoff,
    // never silently substituted with an AX outline.
    if data.get("handoff").and_then(Value::as_bool) == Some(true) {
        witness::clear_latest(home);
        if let Some(obj) = data.as_object_mut() {
            obj.remove("png_b64");
            obj.remove("png_sha256");
            obj.remove("elements");
            obj.remove("tree");
            obj.entry("reason".to_string())
                .or_insert_with(|| json!("pixel_witness_unavailable"));
        }
        return Ok(HandsReply::VerbResult {
            verb: "screenshot".to_string(),
            data,
        });
    }
    let now_ms = crate::queue::now_ms();
    let Some((sha, _)) = ingest_witness_png(home, &verified_bundle, &mut data, None, now_ms) else {
        witness::clear_latest(home);
        return Ok(screenshot_handoff(
            window,
            "required pixel witness PNG was missing or invalid; AX outline never substitutes for pixel witness",
        ));
    };
    if let Some(obj) = data.as_object_mut() {
        obj.insert("ok".into(), json!(true));
        obj.insert("png_sha256".into(), json!(sha));
    }
    Ok(HandsReply::VerbResult {
        verb: "screenshot".to_string(),
        data,
    })
}

#[allow(clippy::too_many_arguments)]
fn execute_witnessed_verb(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    verified_bundle: &str,
    verified_team: &str,
    snapshot_id: Option<&str>,
    verb: &HandVerb,
    witness: &step::LiveElementWitness,
    approved: bool,
) -> Result<HandsReply, String> {
    let expected_hash = witness
        .helper_witness_hash
        .as_deref()
        .filter(|h| is_valid_witness_hash(h))
        .ok_or_else(|| {
            HandsRefusalCode::EffectBlocked.format(
                "helper precheck witness_hash missing or invalid; mutating verb refused fail-closed",
            )
        })?;
    lease::refresh_kill_switch_from_broker(home);
    let exec_now = crate::queue::now_ms();
    let leases = lease::for_home(home);
    let (exec_permit, exec_allow_browser) = mint_target_permit(home, verified_bundle)?;
    if exec_permit.team_id() != verified_team {
        return Err(HandsRefusalCode::AppNotAllowed
            .format("app team_id changed between precheck and execution; refused fail-closed"));
    }
    let exhausted = if !approved {
        leases
            .consume_op(session_id, verified_bundle, verified_team, exec_now)?
            .ops_left
            == 0
    } else {
        // Approved single-use Step within STEP_SPEND_MS executes with live permit +
        // kill-switch ready even if the 10-min non-commit lease or 20-op budget elapsed
        // while waiting on the owner's Yes.
        leases.check_kill_switch_ready()?;
        false
    };
    if let Some(ref el_ring) = witness.element_ring {
        update_live_cursor(
            home,
            caller,
            verified_bundle,
            el_ring,
            Some(witness.label.as_str()),
            verb,
            exec_now,
        );
    }
    let res = run_helper_verb(
        home,
        caller,
        exec_permit,
        exec_allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id,
            precheck: false,
            expected_witness_hash: Some(expected_hash),
            min_protocol: nunchiro_wire::HANDS_PROTOCOL_VERSION,
            allow_picker: None,
        },
    );
    let mut data = match res {
        Ok(d) => d,
        Err(e) => {
            if exhausted {
                cleanup_after_lease_exhaustion(home, verified_bundle);
            }
            return Err(e);
        }
    };
    // Do NOT attach the stale pre-action `witness.element_ring` onto a post-action PNG.
    let _ = ingest_witness_png(
        home,
        verified_bundle,
        &mut data,
        None,
        crate::queue::now_ms(),
    );
    if exhausted
        && cleanup_after_lease_exhaustion(home, verified_bundle)
        && let Some(obj) = data.as_object_mut()
    {
        obj.remove("png_sha256");
    }
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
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
        StepDecision::Press(_) => execute_witnessed_verb(
            home,
            caller,
            session_id,
            verified_bundle,
            verified_team,
            snapshot_id.as_deref(),
            verb,
            witness,
            approved,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_scroll_verb(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    permit: HandsAppPermit,
    allow_browser: bool,
    snapshot_id: Option<&str>,
    verb: &HandVerb,
    now_ms: u64,
) -> Result<HandsReply, String> {
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    step::invalidate_for(home, session_id, &verified_bundle);
    let exhausted = lease::for_home(home)
        .consume_op(session_id, &verified_bundle, &verified_team, now_ms)?
        .ops_left
        == 0;
    let res = run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id,
            min_protocol: nunchiro_wire::HANDS_PROTOCOL_VERSION,
            ..Default::default()
        },
    );
    let mut data = match res {
        Ok(d) => d,
        Err(e) => {
            if exhausted {
                cleanup_after_lease_exhaustion(home, &verified_bundle);
            }
            return Err(e);
        }
    };
    let _ = ingest_witness_png(
        home,
        &verified_bundle,
        &mut data,
        None,
        crate::queue::now_ms(),
    );
    if exhausted
        && cleanup_after_lease_exhaustion(home, &verified_bundle)
        && let Some(obj) = data.as_object_mut()
    {
        obj.remove("png_sha256");
    }
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
}

fn parse_precheck_witness(
    home: &Path,
    verified_bundle: &str,
    mut inspect: Value,
) -> Result<step::LiveElementWitness, String> {
    if inspect.get("inspect").and_then(Value::as_bool) != Some(true) {
        let _ = ingest_witness_png(
            home,
            verified_bundle,
            &mut inspect,
            None,
            crate::queue::now_ms(),
        );
        return Err(HandsRefusalCode::EffectBlocked
            .format("helper precheck reply did not confirm inspect=true; refused fail-closed"));
    }
    let mut witness = step::LiveElementWitness::from_helper_json(&inspect);
    if let Some((sha, _)) = ingest_witness_png(
        home,
        verified_bundle,
        &mut inspect,
        witness.element_ring.as_ref(),
        crate::queue::now_ms(),
    ) {
        witness.ring_png_id = Some(sha);
    }
    if !witness
        .helper_witness_hash
        .as_deref()
        .is_some_and(is_valid_witness_hash)
    {
        return Err(HandsRefusalCode::EffectBlocked.format(
            "helper precheck reply missing valid 64-hex witness_hash; refused fail-closed",
        ));
    }
    Ok(witness)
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
    let (permit, allow_browser) = mint_target_permit(home, bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    lease::refresh_kill_switch_from_broker(home);
    let now_ms = crate::queue::now_ms();
    let leases = lease::for_home(home);
    if !leases.is_kill_switch_ready() {
        let has_live_lease =
            leases.has_live_lease(session_id, &verified_bundle, &verified_team, now_ms);
        let has_step =
            step::has_live_approval(home, session_id, &verified_bundle, &verified_team, now_ms);
        if has_live_lease || has_step {
            stage::ensure_helper_running(home);
            lease::ensure_kill_switch_armed(home)?;
        }
    }
    leases.check_kill_switch_ready()?;
    let now_ms = crate::queue::now_ms();

    if matches!(verb, HandVerb::Scroll { .. }) {
        return dispatch_scroll_verb(
            home,
            caller,
            session_id,
            permit,
            allow_browser,
            snapshot_id.as_deref(),
            verb,
            now_ms,
        );
    }

    // Consume any matching single-use Step approval AND invalidate all other unspent approvals for
    // (session_id, verified_bundle) on any intervening mutating verb.
    let approved_state = step::take_approval(
        home,
        session_id,
        &verified_bundle,
        &verified_team,
        snapshot_id.as_deref(),
        verb,
        now_ms,
    );
    if approved_state.is_none() {
        leases.check_active(session_id, &verified_bundle, &verified_team, now_ms)?;
    }

    // Phase 1: read-only helper pre-check BEFORE any mutating verb runs (never execute first),
    // requiring helper protocol >= HANDS_PROTOCOL_VERSION so older helpers never receive precheck.
    let mut inspect = run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id: snapshot_id.as_deref(),
            precheck: true,
            expected_witness_hash: None,
            min_protocol: nunchiro_wire::HANDS_PROTOCOL_VERSION,
            allow_picker: None,
        },
    )?;
    if inspect.get("handoff").and_then(Value::as_bool) == Some(true) {
        let _ = ingest_witness_png(
            home,
            &verified_bundle,
            &mut inspect,
            None,
            crate::queue::now_ms(),
        );
        return Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data: inspect,
        });
    }
    let witness = parse_precheck_witness(home, &verified_bundle, inspect)?;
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
