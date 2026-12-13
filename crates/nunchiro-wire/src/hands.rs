//! Pilot domain sub-enum for local desktop hands helper IPC (ADR 0002, ADR 0004).
//!
//! Demonstrates per-domain request/reply/refusal enums with co-located exhaustive default-deny
//! `AccessRow` classification, hand-written flat-wire `Deserialize` preserving exact
//! `serde::de::Error::unknown_variant(op, HANDS_ALL_OPS)` wording, and forward-compatible
//! `Unknown` decoding on client-read enums.
use crate::envelope::UnknownVariant;
use nunchiro_vocab::{AccessRow, HUMAN_ONLY, LockKind};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Protocol version spoken by the pilot hands wire contract.
pub const HANDS_PROTOCOL_VERSION: u32 = 1;

/// Exact list of valid `op` discriminator values for `HandsReq`.
pub const HANDS_ALL_OPS: &[&str] = &["hands_ping", "hands_status", "hands_capabilities"];

/// Exact list of known `type` discriminator values for `HandsReply`.
const HANDS_REPLY_TYPES: &[&str] = &["hands_pong", "hands_status", "hands_capabilities"];

/// Read-only, local-only pilot request sub-enum for the hands domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandsReq {
    /// Lightweight liveness probe for the local hands helper.
    Ping,
    /// Query helper availability, version, and granted desktop apps.
    Status,
    /// Query supported pilot operations, optionally scoped to one target app bundle id.
    Capabilities { target: Option<String> },
}

impl HandsReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::Ping => "hands_ping",
            Self::Status => "hands_status",
            Self::Capabilities { .. } => "hands_capabilities",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    ///
    /// No `_` wildcard arm: adding a new `HandsReq` variant forces an explicit classification at
    /// compile time. Every pilot operation stays default-deny `HUMAN_ONLY` (owner-only, local-only,
    /// `TokenAccess::Never`, agents/browsers/peers refused) while running off-lock as an idle read.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::Ping => AccessRow {
                lock_kind: LockKind::OffLock,
                idle_read: true,
                holds_active: false,
                ..HUMAN_ONLY
            },
            Self::Status => AccessRow {
                lock_kind: LockKind::OffLock,
                idle_read: true,
                holds_active: false,
                ..HUMAN_ONLY
            },
            Self::Capabilities { .. } => AccessRow {
                lock_kind: LockKind::OffLock,
                idle_read: true,
                holds_active: false,
                ..HUMAN_ONLY
            },
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for HandsReq {
    fn access(&self) -> AccessRow {
        HandsReq::access(self)
    }
}

impl Serialize for HandsReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Ping => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("op", "hands_ping")?;
                map.end()
            }
            Self::Status => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("op", "hands_status")?;
                map.end()
            }
            Self::Capabilities { target } => {
                let len = 1 + usize::from(target.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "hands_capabilities")?;
                if let Some(t) = target {
                    map.serialize_entry("target", t)?;
                }
                map.end()
            }
        }
    }
}

fn read_unique_map<'de, A: MapAccess<'de>>(
    mut map: A,
    tag_key: &'static str,
) -> Result<(String, JsonMap<String, Value>), A::Error> {
    let mut tag: Option<String> = None;
    let mut fields = JsonMap::new();
    while let Some(key) = map.next_key::<String>()? {
        if key == tag_key {
            if tag.is_some() {
                return Err(de::Error::duplicate_field(tag_key));
            }
            tag = Some(map.next_value::<String>()?);
        } else {
            if fields.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate field `{key}`")));
            }
            let val = map.next_value::<Value>()?;
            fields.insert(key, val);
        }
    }
    let tag = tag.ok_or_else(|| de::Error::missing_field(tag_key))?;
    Ok((tag, fields))
}

impl<'de> Deserialize<'de> for HandsReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsReqVisitor;

        impl<'de> Visitor<'de> for HandsReqVisitor {
            type Value = HandsReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "hands_ping" => {
                        if let Some(extra) = fields.keys().next() {
                            return Err(de::Error::unknown_field(extra, &["op"]));
                        }
                        Ok(HandsReq::Ping)
                    }
                    "hands_status" => {
                        if let Some(extra) = fields.keys().next() {
                            return Err(de::Error::unknown_field(extra, &["op"]));
                        }
                        Ok(HandsReq::Status)
                    }
                    "hands_capabilities" => {
                        let target = match fields.remove("target") {
                            None | Some(Value::Null) => None,
                            Some(Value::String(s)) => Some(s),
                            Some(_) => {
                                return Err(de::Error::custom(
                                    "invalid type for field `target`: expected string or null",
                                ));
                            }
                        };
                        if let Some(extra) = fields.keys().next() {
                            return Err(de::Error::unknown_field(extra, &["op", "target"]));
                        }
                        Ok(HandsReq::Capabilities { target })
                    }
                    other => Err(de::Error::unknown_variant(other, HANDS_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(HandsReqVisitor)
    }
}

/// Reply enum for the hands domain with forward-compatible `Unknown` fallback (ADR 0004).
#[derive(Debug, Clone, PartialEq)]
pub enum HandsReply {
    Pong {
        protocol_version: u32,
    },
    Status {
        available: bool,
        helper_version: Option<String>,
        granted_apps: Vec<String>,
    },
    Capabilities {
        protocol_version: u32,
        ops: Vec<String>,
        target: Option<String>,
        supported: bool,
    },
    Unknown(UnknownVariant),
}

impl Serialize for HandsReply {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Pong { protocol_version } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("type", "hands_pong")?;
                map.serialize_entry("protocol_version", protocol_version)?;
                map.end()
            }
            Self::Status {
                available,
                helper_version,
                granted_apps,
            } => {
                let len = 3 + usize::from(helper_version.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("type", "hands_status")?;
                map.serialize_entry("available", available)?;
                if let Some(v) = helper_version {
                    map.serialize_entry("helper_version", v)?;
                }
                map.serialize_entry("granted_apps", granted_apps)?;
                map.end()
            }
            Self::Capabilities {
                protocol_version,
                ops,
                target,
                supported,
            } => {
                let len = 4 + usize::from(target.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("type", "hands_capabilities")?;
                map.serialize_entry("protocol_version", protocol_version)?;
                map.serialize_entry("ops", ops)?;
                if let Some(t) = target {
                    map.serialize_entry("target", t)?;
                }
                map.serialize_entry("supported", supported)?;
                map.end()
            }
            Self::Unknown(u) => {
                if HANDS_REPLY_TYPES.contains(&u.kind.as_str()) {
                    return Err(serde::ser::Error::custom(format!(
                        "HandsReply::Unknown cannot serialize known reply type `{}`",
                        u.kind
                    )));
                }
                if let Value::Object(obj) = &u.raw {
                    let len = obj.len() + usize::from(!obj.contains_key("type"));
                    let mut map = serializer.serialize_map(Some(len))?;
                    map.serialize_entry("type", &u.kind)?;
                    for (k, v) in obj {
                        if k != "type" {
                            map.serialize_entry(k, v)?;
                        }
                    }
                    map.end()
                } else {
                    let mut map = serializer.serialize_map(Some(2))?;
                    map.serialize_entry("type", &u.kind)?;
                    map.serialize_entry("raw", &u.raw)?;
                    map.end()
                }
            }
        }
    }
}

fn take_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<T, E> {
    let val = fields
        .remove(key)
        .ok_or_else(|| de::Error::missing_field(key))?;
    serde_json::from_value(val).map_err(|e| de::Error::custom(format!("field `{key}`: {e}")))
}

fn take_opt_string<E: de::Error>(
    fields: &mut JsonMap<String, Value>,
    key: &'static str,
) -> Result<Option<String>, E> {
    match fields.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(de::Error::custom(format!(
            "invalid type for field `{key}`: expected string or null"
        ))),
    }
}

impl<'de> Deserialize<'de> for HandsReply {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsReplyVisitor;

        impl<'de> Visitor<'de> for HandsReplyVisitor {
            type Value = HandsReply;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands reply JSON object with a `type` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (kind, mut fields) = read_unique_map(map, "type")?;
                match kind.as_str() {
                    "hands_pong" => {
                        let protocol_version = take_typed(&mut fields, "protocol_version")?;
                        Ok(HandsReply::Pong { protocol_version })
                    }
                    "hands_status" => {
                        let available = take_typed(&mut fields, "available")?;
                        let helper_version = take_opt_string(&mut fields, "helper_version")?;
                        let granted_apps = take_typed(&mut fields, "granted_apps")?;
                        Ok(HandsReply::Status {
                            available,
                            helper_version,
                            granted_apps,
                        })
                    }
                    "hands_capabilities" => {
                        let protocol_version = take_typed(&mut fields, "protocol_version")?;
                        let ops = take_typed(&mut fields, "ops")?;
                        let target = take_opt_string(&mut fields, "target")?;
                        let supported = take_typed(&mut fields, "supported")?;
                        Ok(HandsReply::Capabilities {
                            protocol_version,
                            ops,
                            target,
                            supported,
                        })
                    }
                    _ => {
                        let mut raw_obj = JsonMap::with_capacity(fields.len() + 1);
                        raw_obj.insert("type".into(), Value::String(kind.clone()));
                        raw_obj.extend(fields);
                        Ok(HandsReply::Unknown(UnknownVariant {
                            kind,
                            raw: Value::Object(raw_obj),
                        }))
                    }
                }
            }
        }

        deserializer.deserialize_map(HandsReplyVisitor)
    }
}

/// Domain-scoped refusal codes for hands operations with forward-compatible `Unknown` decoding
/// (ADR 0004).
#[derive(Debug, Clone, PartialEq)]
pub enum HandsRefusalCode {
    HelperOffline,
    LocalOnly,
    PermissionDenied,
    AppNotAllowed,
    UnsupportedOp,
    Unknown { kind: String, raw: Value },
}

impl HandsRefusalCode {
    pub const KNOWN_CODES: &[&str] = &[
        "hands_helper_offline",
        "hands_local_only",
        "hands_permission_denied",
        "hands_app_not_allowed",
        "hands_unsupported_op",
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Self::HelperOffline => "hands_helper_offline",
            Self::LocalOnly => "hands_local_only",
            Self::PermissionDenied => "hands_permission_denied",
            Self::AppNotAllowed => "hands_app_not_allowed",
            Self::UnsupportedOp => "hands_unsupported_op",
            Self::Unknown { kind, .. } => kind.as_str(),
        }
    }

    /// Format a refusal message with an exact `<code>: ` prefix (idempotent if already prefixed).
    pub fn format(&self, message: &str) -> String {
        let prefix = format!("{}: ", self.as_str());
        if message.starts_with(&prefix) {
            message.to_string()
        } else {
            format!("{prefix}{message}")
        }
    }

    /// Parse an exact leading known `<code>: ` prefix. Never scrapes English prose.
    pub fn parse(err: &str) -> Option<Self> {
        let candidates = [
            ("hands_helper_offline", Self::HelperOffline),
            ("hands_local_only", Self::LocalOnly),
            ("hands_permission_denied", Self::PermissionDenied),
            ("hands_app_not_allowed", Self::AppNotAllowed),
            ("hands_unsupported_op", Self::UnsupportedOp),
        ];
        for (prefix, code) in candidates {
            if err.starts_with(prefix) && err[prefix.len()..].starts_with(": ") {
                return Some(code);
            }
        }
        None
    }

    fn from_known_str(s: &str) -> Option<Self> {
        match s {
            "hands_helper_offline" => Some(Self::HelperOffline),
            "hands_local_only" => Some(Self::LocalOnly),
            "hands_permission_denied" => Some(Self::PermissionDenied),
            "hands_app_not_allowed" => Some(Self::AppNotAllowed),
            "hands_unsupported_op" => Some(Self::UnsupportedOp),
            _ => None,
        }
    }
}

impl Serialize for HandsRefusalCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unknown { raw, .. } => raw.serialize(serializer),
            known => serializer.serialize_str(known.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for HandsRefusalCode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct HandsRefusalCodeVisitor;

        impl<'de> Visitor<'de> for HandsRefusalCodeVisitor {
            type Value = HandsRefusalCode;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a hands refusal code string or JSON object")
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<Self::Value, E> {
                if let Some(known) = HandsRefusalCode::from_known_str(s) {
                    return Ok(known);
                }
                Ok(HandsRefusalCode::Unknown {
                    kind: s.to_string(),
                    raw: Value::String(s.to_string()),
                })
            }

            fn visit_string<E: de::Error>(self, s: String) -> Result<Self::Value, E> {
                if let Some(known) = HandsRefusalCode::from_known_str(&s) {
                    return Ok(known);
                }
                Ok(HandsRefusalCode::Unknown {
                    kind: s.clone(),
                    raw: Value::String(s),
                })
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = JsonMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if fields.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate field `{key}`")));
                    }
                    let val = map.next_value::<Value>()?;
                    fields.insert(key, val);
                }
                let kind = fields
                    .get("kind")
                    .or_else(|| fields.get("code"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                Ok(HandsRefusalCode::Unknown {
                    kind,
                    raw: Value::Object(fields),
                })
            }
        }

        deserializer.deserialize_any(HandsRefusalCodeVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{HandsRefusalCode, HandsReply, HandsReq};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", deny_unknown_fields)]
    #[allow(dead_code)]
    pub(super) enum HandsReqMirror {
        #[serde(rename = "hands_ping")]
        Ping,
        #[serde(rename = "hands_status")]
        Status,
        #[serde(rename = "hands_capabilities")]
        Capabilities {
            #[serde(skip_serializing_if = "Option::is_none")]
            target: Option<String>,
        },
    }

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "type")]
    #[allow(dead_code)]
    pub(super) enum HandsReplyMirror {
        #[serde(rename = "hands_pong")]
        Pong { protocol_version: u32 },
        #[serde(rename = "hands_status")]
        Status {
            available: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            helper_version: Option<String>,
            granted_apps: Vec<String>,
        },
        #[serde(rename = "hands_capabilities")]
        Capabilities {
            protocol_version: u32,
            ops: Vec<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            target: Option<String>,
            supported: bool,
        },
    }

    #[derive(Serialize, JsonSchema)]
    #[allow(dead_code)]
    pub(super) enum HandsRefusalCodeMirror {
        #[serde(rename = "hands_helper_offline")]
        HelperOffline,
        #[serde(rename = "hands_local_only")]
        LocalOnly,
        #[serde(rename = "hands_permission_denied")]
        PermissionDenied,
        #[serde(rename = "hands_app_not_allowed")]
        AppNotAllowed,
        #[serde(rename = "hands_unsupported_op")]
        UnsupportedOp,
    }

    impl JsonSchema for HandsReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("HandsReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            HandsReqMirror::json_schema(generator)
        }
    }

    impl JsonSchema for HandsReply {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("HandsReply")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            HandsReplyMirror::json_schema(generator)
        }
    }

    impl JsonSchema for HandsRefusalCode {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("HandsRefusalCode")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            HandsRefusalCodeMirror::json_schema(generator)
        }
    }
}

#[cfg(feature = "schema")]
#[cfg(test)]
#[path = "hands_schema_tests.rs"]
mod hands_schema_tests;
