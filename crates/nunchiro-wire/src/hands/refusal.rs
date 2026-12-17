//! Domain-scoped refusal codes for hands operations with forward-compatible `Unknown` decoding.
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Domain-scoped refusal codes for hands operations with forward-compatible `Unknown` decoding
/// (ADR 0004).
#[derive(Debug, Clone, PartialEq)]
pub enum HandsRefusalCode {
    HelperOffline,
    LocalOnly,
    PermissionDenied,
    AppNotAllowed,
    UnsupportedOp,
    ReachDenied,
    ShortcutRevoked,
    EffectBlocked,
    PeerUntrusted,
    AppDenied,
    Handoff,
    VaultLocked,
    Unknown { kind: String, raw: Value },
}

impl HandsRefusalCode {
    pub const KNOWN_CODES: &[&str] = &[
        "hands_helper_offline",
        "hands_local_only",
        "hands_permission_denied",
        "hands_app_not_allowed",
        "hands_unsupported_op",
        "hands_reach_denied",
        "hands_shortcut_revoked",
        "hands_effect_blocked",
        "hands_peer_untrusted",
        "hands_app_denied",
        "hands_handoff",
        "hands_vault_locked",
    ];

    pub fn as_str(&self) -> &str {
        match self {
            Self::HelperOffline => "hands_helper_offline",
            Self::LocalOnly => "hands_local_only",
            Self::PermissionDenied => "hands_permission_denied",
            Self::AppNotAllowed => "hands_app_not_allowed",
            Self::UnsupportedOp => "hands_unsupported_op",
            Self::ReachDenied => "hands_reach_denied",
            Self::ShortcutRevoked => "hands_shortcut_revoked",
            Self::EffectBlocked => "hands_effect_blocked",
            Self::PeerUntrusted => "hands_peer_untrusted",
            Self::AppDenied => "hands_app_denied",
            Self::Handoff => "hands_handoff",
            Self::VaultLocked => "hands_vault_locked",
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
            ("hands_reach_denied", Self::ReachDenied),
            ("hands_shortcut_revoked", Self::ShortcutRevoked),
            ("hands_effect_blocked", Self::EffectBlocked),
            ("hands_peer_untrusted", Self::PeerUntrusted),
            ("hands_app_denied", Self::AppDenied),
            ("hands_handoff", Self::Handoff),
            ("hands_vault_locked", Self::VaultLocked),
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
            "hands_reach_denied" => Some(Self::ReachDenied),
            "hands_shortcut_revoked" => Some(Self::ShortcutRevoked),
            "hands_effect_blocked" => Some(Self::EffectBlocked),
            "hands_peer_untrusted" => Some(Self::PeerUntrusted),
            "hands_app_denied" => Some(Self::AppDenied),
            "hands_handoff" => Some(Self::Handoff),
            "hands_vault_locked" => Some(Self::VaultLocked),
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
