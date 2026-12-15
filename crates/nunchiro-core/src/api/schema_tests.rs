//! The socket's wire as one JSON Schema (2020-12): `docs/api/nunchiro-api.schema.json`, written from these Rust
//! types by `api_schema_is_current`, so the release links no schema crate. `NUNCHIRO_UPDATE_API_SCHEMA=1` rewrites it.
use super::*;
use schemars::JsonSchema;
use serde_json::{Value, json};
use std::collections::HashMap;

fn collect_one_of(schema: schemars::Schema, out: &mut HashMap<String, Value>) {
    let value = serde_json::to_value(schema).expect("serialize sub-enum schema");
    let variants = value["oneOf"]
        .as_array()
        .expect("domain sub-enum schema must have oneOf");
    for variant in variants {
        let op = variant["properties"]["op"]["const"]
            .as_str()
            .expect("variant schema must have const op")
            .to_string();
        let prev = out.insert(op.clone(), variant.clone());
        assert!(
            prev.is_none(),
            "duplicate op `{op}` across Request sub-enums"
        );
    }
}

/// Populate `generator`'s `Request` definition by combining the 6 domain sub-enums and the
/// remaining legacy variants derived directly on `Request` (in exact `ALL_OPS` order).
///
/// Inserting a placeholder `"Request"` entry first prevents recursive `Box<Request>` fields
/// inside `MachineReq`/`SessionReq` from re-entering `Request::json_schema` ahead of the
/// sub-enums, preserving deterministic `$defs` naming order.
fn populate_request_schema(generator: &mut schemars::SchemaGenerator) {
    generator
        .definitions_mut()
        .insert("Request".into(), json!({}));
    let mut by_op = HashMap::new();
    collect_one_of(MachineReq::json_schema(generator), &mut by_op);
    collect_one_of(TokenReq::json_schema(generator), &mut by_op);
    collect_one_of(PermissionReq::json_schema(generator), &mut by_op);
    collect_one_of(ApprovalReq::json_schema(generator), &mut by_op);
    collect_one_of(SessionReq::json_schema(generator), &mut by_op);
    collect_one_of(ChatReq::json_schema(generator), &mut by_op);
    collect_one_of(BoardReq::json_schema(generator), &mut by_op);
    collect_one_of(TreeReq::json_schema(generator), &mut by_op);
    collect_one_of(ScheduleReq::json_schema(generator), &mut by_op);
    collect_one_of(WidgetReq::json_schema(generator), &mut by_op);
    collect_one_of(Request::json_schema(generator), &mut by_op);
    let ordered: Vec<Value> = ALL_OPS
        .iter()
        .map(|op| {
            by_op
                .remove(*op)
                .unwrap_or_else(|| panic!("missing schema variant for op `{op}`"))
        })
        .collect();
    assert!(
        by_op.is_empty(),
        "extra schema variants not in ALL_OPS: {:?}",
        by_op.keys().collect::<Vec<_>>()
    );
    generator
        .definitions_mut()
        .insert("Request".into(), json!({ "oneOf": ordered }));
}

/// The operations an outside token may call (the `read` and `supervised` scopes, `docs/cli.md` "Outside callers"):
/// `x-stability: stable`, kept compatible. Every other operation is `window`: the window's own, free to change.
/// `tests/api_schema.rs` checks this list against what a supervised token is really allowed.
pub(crate) const STABLE: &[&str] = &[
    "list",
    "snapshot",
    "events",
    "agent_list",
    "agent_get",
    "agent_read",
    "read",
    "room_check",
    "room_thread",
    "room_answer",
    "worktree",
    "start",
    "agent_prompt",
    "agent_send",
    "send_text",
    "cancel_send",
    "room_send",
    "room_reply",
    "close",
];

const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/api/nunchiro-api.schema.json"
);

/// Each request variant's `op`, in declaration order.
fn ops(request: &Value) -> Vec<String> {
    request["oneOf"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["properties"]["op"]["const"].as_str().map(String::from))
        .collect()
}

/// The definitions as the core writes them (the serialize contract): they also hold the `skip_deserializing` fields,
/// which schemars marks `readOnly` and leaves out of the default (deserialize) contract.
fn serialized_defs() -> Value {
    let mut settings = schemars::generate::SchemaSettings::draft2020_12();
    settings.contract = schemars::generate::Contract::Serialize;
    let mut generator = settings.into_generator();
    populate_request_schema(&mut generator);
    generator.subschema_for::<Envelope>();
    generator.subschema_for::<Response>();
    generator.subschema_for::<crate::events::Event>();
    serde_json::to_value(generator.definitions()).unwrap()
}

/// A definition without what the two contracts may differ in (`required` lists, read-only properties), so a merge by
/// name is checked to join the same type: names follow the order types are met in.
fn shape(v: &Value) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, v)| !(*k == "required" && v.is_array()) && v["readOnly"] != true)
                .map(|(k, v)| (k.clone(), shape(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(shape).collect()),
        other => other.clone(),
    }
}

/// Adds what only the core sends (read-only properties, and definitions only they use) from `ser` into `de`, walking
/// both in step. The rest of `de` stays as callers write it, so `required` keeps the deserialize contract's list.
fn add_output_only(de: &mut Value, ser: &Value) {
    match (de, ser) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, sv) in s {
                match d.get_mut(k) {
                    Some(dv) => add_output_only(dv, sv),
                    // A key of a `properties` map, or a definition name: what only the serialize contract has.
                    None if sv.is_object() => {
                        d.insert(k.clone(), sv.clone());
                    }
                    None => {}
                }
            }
        }
        (Value::Array(d), Value::Array(s)) if d.len() == s.len() => {
            for (dv, sv) in d.iter_mut().zip(s) {
                add_output_only(dv, sv);
            }
        }
        _ => {}
    }
}

pub(crate) fn generate() -> Value {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    populate_request_schema(&mut generator);
    let envelope = generator.subschema_for::<Envelope>();
    let response_ref = generator.subschema_for::<Response>();
    let event = generator.subschema_for::<crate::events::Event>();
    let mut defs = serde_json::to_value(generator.definitions()).unwrap();
    let sent = serialized_defs();
    for (name, def) in sent.as_object().unwrap() {
        if let Some(own) = defs.get(name) {
            assert_eq!(shape(own), shape(def), "`{name}` names two types");
        }
    }
    add_output_only(&mut defs, &sent);
    // `Response` is an alias of `Result<Reply, String>`; give it its own name in the schema.
    if let Some(map) = defs.as_object_mut()
        && let Some(result) = map.remove("Result_of_Reply_or_string")
    {
        map.insert("Response".into(), result);
    }
    let response = json!({"$ref": "#/$defs/Response"});
    assert_eq!(
        serde_json::to_value(response_ref).unwrap()["$ref"],
        "#/$defs/Result_of_Reply_or_string"
    );
    for variant in defs["Request"]["oneOf"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let op = variant["properties"]["op"]["const"]
            .as_str()
            .unwrap_or_default();
        let stability = if STABLE.contains(&op) {
            "stable"
        } else {
            "window"
        };
        variant["x-stability"] = json!(stability);
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://raw.githubusercontent.com/nunchiro/nunchiro/main/docs/api/nunchiro-api.schema.json",
        "title": "Nunchiro local API",
        "description": "Every line on the wire. A caller writes one envelope as a JSON line to $NUNCHIRO_HOME/core.sock and reads one response line back; `nunchiro events` prints event lines. A request variant's x-stability is stable (an outside token may call it; kept compatible) or window (the window's own; may change). See docs/api.md.",
        "anyOf": [
            {"title": "envelope", "allOf": [envelope]},
            {"title": "response", "allOf": [response]},
            {"title": "event", "allOf": [event]},
        ],
        "$defs": defs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every property name under `path` in `ser` is also under the same path in `published`.
    fn missing(ser: &Value, published: &Value, path: &str, out: &mut Vec<String>) {
        match ser {
            Value::Object(map) => {
                for (k, v) in map {
                    let here = format!("{path}/{k}");
                    match published.get(k) {
                        Some(p) => missing(v, p, &here, out),
                        None if path.ends_with("/properties") => out.push(here),
                        None => {}
                    }
                }
            }
            Value::Array(items) => {
                for (i, v) in items.iter().enumerate() {
                    if let Some(p) = published.get(i) {
                        missing(v, p, &format!("{path}/{i}"), out);
                    }
                }
            }
            _ => {}
        }
    }

    #[test]
    fn every_field_the_core_sends_is_in_the_schema() {
        let mut ser = serialized_defs();
        let map = ser.as_object_mut().unwrap();
        let result = map.remove("Result_of_Reply_or_string").unwrap();
        map.insert("Response".into(), result);
        let schema = generate();
        let defs = &schema["$defs"];
        let mut out = Vec::new();
        for (name, def) in ser.as_object().unwrap() {
            match defs.get(name) {
                Some(p) => missing(def, p, name, &mut out),
                None => out.push(name.clone()),
            }
        }
        assert!(out.is_empty(), "sent but not in the schema: {out:?}");

        // A real session line with its snapshot-only fields set: every key it carries is a Session property.
        let mut session: Session = serde_json::from_value(json!({
            "id": "s", "kind": "claude", "project": "/p", "cwd": "/p", "label": "", "state": "running",
            "agent_session_id": null, "agent_version": null, "untested": false, "pid": null,
        }))
        .unwrap();
        session.at_box = true;
        session.take_back = true;
        session.design_first = true;
        session.stopped_sends = vec!["x".into()];
        session.send_waits.insert("x".into(), "turn".into());
        session.draft_home = Some(DraftHome {
            words: "hi".into(),
            at: 1,
        });
        let props = defs["Session"]["properties"].as_object().unwrap();
        for key in serde_json::to_value(&session)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
        {
            assert!(
                props.contains_key(key),
                "Session.{key} is sent but not in the schema"
            );
        }
        assert_eq!(props["at_box"]["readOnly"], true);
    }

    #[test]
    fn api_schema_is_current() {
        let text = serde_json::to_string_pretty(&generate()).unwrap() + "\n";
        if std::env::var_os("NUNCHIRO_UPDATE_API_SCHEMA").is_some() {
            std::fs::create_dir_all(std::path::Path::new(FILE).parent().unwrap()).unwrap();
            std::fs::write(FILE, &text).unwrap();
        }
        let committed = std::fs::read_to_string(FILE).unwrap_or_default();
        assert!(
            committed == text,
            "docs/api/nunchiro-api.schema.json is not the wire the code has; run NUNCHIRO_UPDATE_API_SCHEMA=1 cargo test -p nunchiro-core api_schema_is_current"
        );
    }

    #[test]
    fn every_request_is_in_the_schema_once_with_a_stability() {
        let schema = generate();
        let request = &schema["$defs"]["Request"];
        let names = ops(request);
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(names.len(), unique.len(), "an op is listed twice");
        // Every sub-enum's ops plus remaining legacy ops must partition ALL_OPS with no drops or duplicates.
        let sub_total = MACHINE_ALL_OPS.len()
            + TOKEN_ALL_OPS.len()
            + PERMISSION_ALL_OPS.len()
            + APPROVAL_ALL_OPS.len()
            + SESSION_ALL_OPS.len()
            + CHAT_ALL_OPS.len()
            + BOARD_ALL_OPS.len()
            + TREE_ALL_OPS.len()
            + SCHEDULE_ALL_OPS.len()
            + WIDGET_ALL_OPS.len()
            + legacy_codec::LEGACY_ALL_OPS.len();
        assert_eq!(sub_total, ALL_OPS.len());
        let expected: Vec<String> = ALL_OPS.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(names, expected);
        for variant in request["oneOf"].as_array().unwrap() {
            let s = variant["x-stability"].as_str().unwrap();
            assert!(s == "stable" || s == "window");
        }
        for op in STABLE {
            assert!(names.iter().any(|n| n == op), "{op} is not a request");
        }
    }

    #[test]
    fn the_docs_list_the_stable_operations() {
        let docs = include_str!("../../../../docs/api.md");
        let start = docs
            .find("Stable operations:")
            .expect("docs/api.md lists the stable operations");
        let para = &docs[start..start + docs[start..].find("\n\n").unwrap()];
        let listed: Vec<&str> = para.split('`').skip(1).step_by(2).collect();
        assert_eq!(
            listed, STABLE,
            "docs/api.md and api::schema_tests::STABLE differ"
        );
    }
}
