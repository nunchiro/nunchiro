//! Helper verb dispatch, precheck/classify/execute pipeline, screenshot handling, and lease cleanup.
use super::facts::{
    control_facts, ingest_witness_png, is_valid_witness_hash, parse_precheck_witness,
    redact_json_reply, redact_snapshot_reply, update_live_cursor,
};
use super::{is_mutating_verb, mint_target_permit};
use crate::hands::{HandsCaller, OutboxBridge, broker, lease, live, log, stage, step, witness};
use nunchiro_safety::{HandsAppPermit, StepDecision, classify_hands_action, decide_hands_step};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
use serde_json::{Value, json};
use std::path::Path;

/// Protocol version required unconditionally for all Layer 2 AX verbs (`Snapshot`, `Windows`,
/// `precheck`, `Press`, `SetValue`, `Select`, `Menu`, `Scroll`). Floor `HANDS_PROTOCOL_VERSION = 2`
/// remains for KillSwitch and Layer 1 bridges only.
pub const HANDS_FACTS_V3_PROTOCOL: u32 = 3;

#[derive(Default)]
struct HelperVerbOpts<'a> {
    snapshot_id: Option<&'a str>,
    precheck: bool,
    expected_witness_hash: Option<&'a str>,
    min_protocol: u32,
    allow_picker: Option<bool>,
    read_text: Option<bool>,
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
    if let Some(rt) = opts.read_text {
        payload["read_text"] = json!(rt);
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

pub(super) fn dispatch_targeted_verb(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
) -> Result<HandsReply, String> {
    let (permit, allow_browser) = mint_target_permit(home, bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    let is_session_read = caller.session_id.is_some()
        && matches!(verb, HandVerb::Snapshot { .. } | HandVerb::Windows { .. });
    if is_session_read && let Some(sid) = caller.session_id.as_deref() {
        lease::refresh_kill_switch_from_broker(home);
        let now_ms = crate::queue::now_ms();
        let leases = lease::for_home(home);
        if !leases.is_kill_switch_ready()
            && leases.has_live_lease(sid, &verified_bundle, &verified_team, now_ms)
        {
            stage::ensure_helper_running(home);
            lease::ensure_kill_switch_armed(home)?;
        }
        // Read lease gate: session Snapshot and Windows require a live lease (0 op cost).
        leases.check_active(
            sid,
            &verified_bundle,
            &verified_team,
            crate::queue::now_ms(),
        )?;
    }
    let read_text = if matches!(verb, HandVerb::Snapshot { .. }) {
        // Force read_text = false for all session callers until lease-scoped consent lands.
        caller.session_id.is_some().then_some(false)
    } else {
        None
    };
    let min_protocol = HANDS_FACTS_V3_PROTOCOL;
    let mut data = run_helper_verb(
        home,
        caller,
        permit,
        allow_browser,
        verb,
        HelperVerbOpts {
            snapshot_id: snapshot_id.as_deref(),
            min_protocol,
            read_text,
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
    if matches!(verb, HandVerb::Snapshot { .. }) {
        redact_snapshot_reply(&mut data);
    } else {
        redact_json_reply(&mut data);
    }
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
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
        let had_live = live::for_home(home).clear_bundle(verified_bundle);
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

pub(super) fn handle_screenshot(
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
            read_text: None,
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
        redact_json_reply(&mut data);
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
    redact_json_reply(&mut data);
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
            min_protocol: HANDS_FACTS_V3_PROTOCOL,
            allow_picker: None,
            read_text: None,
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
    redact_json_reply(&mut data);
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
            min_protocol: HANDS_FACTS_V3_PROTOCOL,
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
    redact_json_reply(&mut data);
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
}

fn ensure_kill_switch_for_session_action(
    home: &Path,
    session_id: &str,
    verified_bundle: &str,
    verified_team: &str,
) -> Result<u64, String> {
    lease::refresh_kill_switch_from_broker(home);
    let now_ms = crate::queue::now_ms();
    let leases = lease::for_home(home);
    if !leases.is_kill_switch_ready() {
        let has_live_lease =
            leases.has_live_lease(session_id, verified_bundle, verified_team, now_ms);
        let has_step =
            step::has_live_approval(home, session_id, verified_bundle, verified_team, now_ms);
        if has_live_lease || has_step {
            stage::ensure_helper_running(home);
            lease::ensure_kill_switch_armed(home)?;
        }
    }
    leases.check_kill_switch_ready()?;
    Ok(crate::queue::now_ms())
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
    let now_ms =
        ensure_kill_switch_for_session_action(home, session_id, &verified_bundle, &verified_team)?;
    let leases = lease::for_home(home);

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
    // requiring protocol v3 unconditionally so v2 helpers cannot bypass scoped facts or LRU.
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
            min_protocol: HANDS_FACTS_V3_PROTOCOL,
            allow_picker: None,
            read_text: None,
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
        redact_json_reply(&mut inspect);
        return Ok(HandsReply::VerbResult {
            verb: verb.verb_name().to_string(),
            data: inspect,
        });
    }
    let witness = parse_precheck_witness(home, &verified_bundle, inspect)?;
    let menu_refs: Vec<&str> = match verb {
        HandVerb::Menu { path } => path.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let facts = control_facts(verb, &witness, &menu_refs);
    let class = classify_hands_action(&facts);
    let state_hash = step::witness_state_hash_for_class(
        &verified_bundle,
        &verified_team,
        verb,
        &witness,
        Some(class),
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

pub(super) fn dispatch_for_caller(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    if is_mutating_verb(verb) {
        let Some(sid) = caller.session_id.as_deref() else {
            return Err(HandsRefusalCode::PermissionDenied.format(
                "mutating Hands verbs require a session caller so precheck and safety classification always run",
            ));
        };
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
