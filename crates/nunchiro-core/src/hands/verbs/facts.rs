//! Pre-check fact extraction, witness PNG ingestion, app filtering, and step-log recording
//! for Layer 2 `HandVerb` execution.
use crate::hands::log::{NewStepLog, StepLogStatus};
use crate::hands::witness::ElementRing;
use crate::hands::{HandsCaller, lease, live, log, step, witness};
use nunchiro_safety::{
    AllowedAppEntry, AppIdentity, HandsControlFacts, HandsVerbKind, decide_target_app,
};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn is_valid_witness_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn filter_apps_reply(data: Value, active: &[AllowedAppEntry]) -> Value {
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

pub(super) fn control_facts<'a>(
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

pub(super) fn ingest_witness_png(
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

pub(super) fn parse_precheck_witness(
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

pub(super) fn update_live_cursor(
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
    live::for_home(home).update_cursor_from_ring(
        bundle_id,
        ring,
        label,
        verb.verb_name(),
        caller.caller_key(),
        now_ms,
    );
}

pub(super) fn record_verb_outcome(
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
