//! Pre-check fact extraction, witness PNG ingestion, app filtering, and step-log recording
//! for Layer 2 `HandVerb` execution.
use crate::hands::broker::AppTicket;
use crate::hands::lease::OpEnd;
use crate::hands::log::{NewStepLog, StepLogStatus};
use crate::hands::witness::ElementRing;
use crate::hands::{HandsCaller, broker, lease, live, log, step, taint, witness};
use nunchiro_safety::{
    AllowedAppEntry, AppIdentity, CommitKind, HandsControlFacts, HandsScope, HandsVerbKind,
    LinkFacts, ShortcutFacts, classify_hands_action, decide_target_app,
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

pub(super) fn redact_snapshot_reply(data: &mut Value) {
    fn redact_str_field(obj: &mut serde_json::Map<String, Value>, key: &str) {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            let clean = crate::ledger::redact::redact_secrets(s);
            obj.insert(key.to_string(), Value::String(clean));
        }
    }
    fn redact_tree_node(node: &mut Value) {
        if let Some(obj) = node.as_object_mut() {
            redact_str_field(obj, "title");
            redact_str_field(obj, "text");
            redact_str_field(obj, "identifier");
            if let Some(children) = obj.get_mut("children").and_then(Value::as_array_mut) {
                for child in children {
                    redact_tree_node(child);
                }
            }
        }
    }
    let Some(obj) = data.as_object_mut() else {
        return;
    };
    redact_str_field(obj, "window");
    redact_str_field(obj, "window_title");
    if let Some(elements) = obj.get_mut("elements").and_then(Value::as_array_mut) {
        for el in elements {
            if let Some(eo) = el.as_object_mut() {
                for key in [
                    "title",
                    "label",
                    "label_from",
                    "description",
                    "identifier",
                    "placeholder",
                    "text",
                    "value",
                    "window_title",
                ] {
                    redact_str_field(eo, key);
                }
            }
        }
    }
    if let Some(texts) = obj.get_mut("texts").and_then(Value::as_array_mut) {
        for row in texts {
            if let Some(ro) = row.as_object_mut() {
                redact_str_field(ro, "text");
            }
        }
    }
    if let Some(tree) = obj.get_mut("tree") {
        redact_tree_node(tree);
    }
}

/// Recursively redacts secrets from all non-identifier/hash strings in a helper JSON reply
/// (used for `Windows` replies and raw `inspect` handoffs).
pub(super) fn redact_json_reply(value: &mut Value) {
    fn walk(val: &mut Value, key: Option<&str>) {
        match val {
            Value::String(s) => {
                let skip = matches!(
                    key,
                    Some(
                        "snapshot_id"
                            | "witness_hash"
                            | "expected_witness_hash"
                            | "actual_witness_hash"
                            | "window_state_hash"
                            | "frame_hash"
                            | "png_sha256"
                            | "value_sha256"
                            | "values_sha256"
                            | "container_values_sha256"
                            | "window_inputs_sha256"
                            | "selected_rows_sha256"
                            | "text_sha256"
                            | "state"
                            | "bundle_id"
                            | "team_id"
                            | "pid_start_stamp"
                            | "reason"
                    )
                );
                if !skip {
                    *s = crate::ledger::redact::redact_secrets(s);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    walk(item, None);
                }
            }
            Value::Object(map) => {
                for (k, v) in map.iter_mut() {
                    walk(v, Some(k.as_str()));
                }
            }
            _ => {}
        }
    }
    walk(value, None);
}

/// Whether the caller may see the window text of `bundle_id` now: the owner, and a session whose lease says so. Nobody
/// while the app is locked after a sign-in.
pub(super) fn may_read_text(home: &Path, caller: &HandsCaller, bundle_id: &str) -> bool {
    if taint::locked(home, bundle_id) {
        return false;
    }
    caller.session_id.as_deref().is_none_or(|sid| {
        lease::for_home(home)
            .list(Some(sid), crate::queue::now_ms())
            .iter()
            .any(|l| l.bundle_id.eq_ignore_ascii_case(bundle_id) && l.read_text)
    })
}

/// Cuts the reply of a session's verb down to what the session may see. The owner's log has the whole reply already.
pub(super) fn show_session(
    caller: &HandsCaller,
    reply: &mut Result<HandsReply, String>,
    read_text: bool,
) {
    if caller.session_id.is_some()
        && let Ok(HandsReply::VerbResult { data, .. }) = reply
    {
        session_view(data, read_text);
    }
}

/// A picture's hash names a frame that only the
/// owner's window may open. Without "Read window text" the window titles go too, since a title is window text (a mail's
/// subject, a file's name), and so do the hashes that would confirm a guessed one.
fn session_view(data: &mut Value, read_text: bool) {
    let numbered = |t: &str| {
        t.strip_prefix("Window ")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    match data {
        Value::Object(map) => {
            map.remove("png_b64");
            map.remove("png_sha256");
            map.remove("sha256");
            if !read_text {
                map.retain(|k, _| !k.ends_with("witness_hash"));
            }
            for (k, v) in map.iter_mut() {
                let title = k == "window" || k.ends_with("window_title");
                match v {
                    Value::String(s) if title && !read_text && !numbered(s) => s.clear(),
                    Value::Array(rows) if k == "windows" && !read_text => {
                        for (i, row) in rows.iter_mut().enumerate() {
                            if let Some(obj) = row.as_object_mut() {
                                let n = obj.get("index").and_then(Value::as_u64);
                                let n = n.unwrap_or(i as u64);
                                obj.insert("title".into(), json!(format!("Window {n}")));
                            }
                            session_view(row, read_text);
                        }
                    }
                    _ => session_view(v, read_text),
                }
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(|v| session_view(v, read_text)),
        _ => {}
    }
}

fn default_button_commit_flags(default_button: &str) -> (bool, bool) {
    if default_button.is_empty() {
        return (false, false);
    }
    let def_cls = classify_hands_action(&HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: default_button,
        label: default_button,
        scope: HandsScope::complete(),
        ..Default::default()
    });
    (
        matches!(def_cls.commit_kind(), Some(CommitKind::Outward)),
        matches!(def_cls.commit_kind(), Some(CommitKind::Destructive)),
    )
}

pub(super) fn control_facts<'a>(
    kind: HandsVerbKind,
    verb: &'a HandVerb,
    witness: &'a step::LiveElementWitness,
    menu_refs: &'a [&'a str],
) -> HandsControlFacts<'a> {
    let value_text = match verb {
        HandVerb::SetValue { text, .. } => Some(text.as_str()),
        _ => None,
    };
    let option = match verb {
        HandVerb::Select { option, .. } => Some(option.as_str()),
        _ => None,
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
    let mut payment = witness.container_payment;
    if option_pay {
        payment.card_number = true;
    }
    let shortcut = (!witness.shortcut_char.is_empty())
        .then_some(witness.shortcut_mods)
        .flatten()
        .map(|modifiers| ShortcutFacts {
            key: witness.shortcut_char.as_str(),
            modifiers,
        });
    let link = witness.link_url.as_deref().map(|url| LinkFacts {
        same_origin: witness.link_same_origin.unwrap_or(false),
        has_query: witness.link_has_query.unwrap_or(true),
        url,
        is_fragment_only: witness.link_is_fragment_only.unwrap_or(false),
        page_url: witness.link_page_url.as_deref().unwrap_or(""),
    });
    let (has_outward_default, has_destructive_default) =
        default_button_commit_flags(&witness.container_default_button);
    HandsControlFacts {
        verb: kind,
        role: &witness.role,
        subrole: &witness.subrole,
        title: &witness.title,
        label: &witness.label,
        linked_label: &witness.linked_label,
        description,
        identifier: &witness.identifier,
        action_id: &witness.action_id,
        shortcut,
        window_title: &witness.window_title,
        is_default_button: witness.is_default_button,
        is_cancel_button: witness.is_cancel_button,
        is_close_button: witness.is_close_button,
        target_is_payment_field: false,
        target_value_luhn: witness.target_value_luhn
            || value_text.is_some_and(nunchiro_safety::step::contains_luhn_card_number)
            || option.is_some_and(nunchiro_safety::step::contains_luhn_card_number),
        parent_role: &witness.parent_role,
        parent_subrole: &witness.parent_subrole,
        link,
        scope: HandsScope {
            role: &witness.container_role,
            subrole: &witness.container_subrole,
            title: &witness.container_title,
            read: witness.container_read,
            payment,
            rest_payment: witness.rest_payment,
            rest_read: witness.rest_read,
            edited: witness.window_edited,
            in_web_content: witness.in_web_content,
            has_outward_default,
            has_destructive_default,
            secure_field: witness.secure_field,
            container_identified: witness.container_path.iter().any(|(_, id)| !id.is_empty()),
        },
        value_text,
        option,
        menu_path: menu_refs,
    }
}

/// Keeps a picture only while the ticket it was read with holds.
pub(super) fn ingest_witness_png(
    home: &Path,
    ticket: &AppTicket,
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
    let bundle_id = ticket.bundle_id();
    if taint::locked(home, bundle_id) {
        return None;
    }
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
    let keep = || {
        witness::store_png_b64(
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
    };
    let stored = broker::for_home(home).if_open(ticket, keep)?.ok()?;
    // The owner can have begun to sign in while it was stored.
    if taint::locked(home, bundle_id) {
        witness::clear_bundle(home, bundle_id);
        return None;
    }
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
    ticket: &AppTicket,
    mut inspect: Value,
) -> Result<step::LiveElementWitness, String> {
    if inspect.get("inspect").and_then(Value::as_bool) != Some(true) {
        let _ = ingest_witness_png(home, ticket, &mut inspect, None, crate::queue::now_ms());
        return Err(HandsRefusalCode::EffectBlocked
            .format("helper precheck reply did not confirm inspect=true; refused fail-closed"));
    }
    let mut witness = step::LiveElementWitness::from_helper_json(&inspect);
    if let Some((sha, _)) = ingest_witness_png(
        home,
        ticket,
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
                let status = match OpEnd::of_data(data) {
                    OpEnd::MayHaveRun => StepLogStatus::MayHaveRun,
                    OpEnd::Ran | OpEnd::NotStarted => StepLogStatus::Handoff,
                };
                (status, format!("handoff: {reason}"), png_id, ring)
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
