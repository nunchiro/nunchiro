//! Domain sub-enum for native model-router provider management (`provider_openrouter_*`, ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification:
//! - Management ops are strictly owner-local, off-lock (`HUMAN_ONLY`).
//! - `ProviderOpenrouterKey` is strictly local Unix-socket only (`OwnerAccess::SocketOnly`),
//!   allowed for the local owner socket or an explicitly OpenRouter-authorized non-Home-locked
//!   local seat (`AgentAccess::AllowWithCheck`), and refused to the owner window, outside tokens,
//!   paired browsers, Hands helpers, and remote peers.
use crate::flat::{read_unique_map, reject_extra, take_default, take_typed};
use nunchiro_vocab::{AccessRow, AgentAccess, HUMAN_ONLY, LockKind, OwnerAccess};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Exact list of valid `op` discriminator values for `ProviderReq`.
pub const PROVIDER_ALL_OPS: &[&str] = &[
    "provider_openrouter_status",
    "provider_openrouter_connect",
    "provider_openrouter_connect_state",
    "provider_openrouter_connect_cancel",
    "provider_openrouter_disconnect",
    "provider_openrouter_configure",
    "provider_openrouter_key",
];

/// Harness selected for running OpenRouter seats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OpenrouterHarness {
    #[default]
    Claude,
    Codex,
    Hermes,
}

/// Pre-authorized metered overflow spend cap for OpenRouter (defaults to `Off` / `$0`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum OpenrouterOverflowCap {
    #[default]
    Off,
    PerRun {
        micro_usd: u64,
    },
    PerDay {
        micro_usd: u64,
    },
}

/// Lifecycle phase of an in-flight OpenRouter PKCE sign-in attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OpenrouterAuthPhase {
    Waiting,
    Exchanging,
    Connected,
    Cancelled,
    TimedOut,
    Failed,
}

/// Snapshot of OpenRouter connection, verified key/credits metadata (micro-USD), harness, and cap.
/// Never carries the API key itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OpenrouterStatus {
    pub connected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_limit_micro_usd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_limit_remaining_micro_usd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_usage_micro_usd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_usage_daily_micro_usd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_total_micro_usd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_usage_micro_usd: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_remaining_micro_usd: Option<u64>,
    /// True only when verified against OpenRouter within the 60 s cache window for the current key generation.
    pub fresh: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits_error: Option<String>,
    /// What `Auto` may still reserve today: the owner's day limit less what is spent, never more than the verified
    /// credits, less what is reserved. 0 when that is not enough for one run. Absent without a limit or without a
    /// verified balance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow_left_micro_usd: Option<u64>,
    pub harness: OpenrouterHarness,
    pub overflow_cap: OpenrouterOverflowCap,
    pub hermes_installed: bool,
}

/// Domain request sub-enum for native OpenRouter provider management and seat key delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum ProviderReq {
    ProviderOpenrouterStatus {
        refresh: bool,
    },
    ProviderOpenrouterConnect {
        limit_micro_usd: Option<u64>,
    },
    ProviderOpenrouterConnectState {
        attempt_id: String,
    },
    ProviderOpenrouterConnectCancel {
        attempt_id: String,
    },
    ProviderOpenrouterDisconnect,
    ProviderOpenrouterConfigure {
        harness: Option<OpenrouterHarness>,
        overflow_cap: Option<OpenrouterOverflowCap>,
    },
    ProviderOpenrouterKey,
}

/// Tagged wire reply for `ProviderReq`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProviderReply {
    OpenrouterStatus {
        status: OpenrouterStatus,
    },
    OpenrouterConnect {
        attempt_id: String,
        auth_url: String,
    },
    OpenrouterConnectState {
        attempt_id: String,
        phase: OpenrouterAuthPhase,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    OpenrouterKey {
        key: String,
    },
}

impl fmt::Debug for ProviderReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenrouterStatus { status } => f
                .debug_struct("OpenrouterStatus")
                .field("status", status)
                .finish(),
            Self::OpenrouterConnect {
                attempt_id,
                auth_url,
            } => f
                .debug_struct("OpenrouterConnect")
                .field("attempt_id", attempt_id)
                .field("auth_url", auth_url)
                .finish(),
            Self::OpenrouterConnectState {
                attempt_id,
                phase,
                error,
            } => f
                .debug_struct("OpenrouterConnectState")
                .field("attempt_id", attempt_id)
                .field("phase", phase)
                .field("error", error)
                .finish(),
            Self::OpenrouterKey { .. } => f
                .debug_struct("OpenrouterKey")
                .field("key", &"<redacted>")
                .finish(),
        }
    }
}

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const PROVIDER_KEY_SOCKET_ACCESS: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    agent_session: AgentAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

impl ProviderReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::ProviderOpenrouterStatus { .. } => "provider_openrouter_status",
            Self::ProviderOpenrouterConnect { .. } => "provider_openrouter_connect",
            Self::ProviderOpenrouterConnectState { .. } => "provider_openrouter_connect_state",
            Self::ProviderOpenrouterConnectCancel { .. } => "provider_openrouter_connect_cancel",
            Self::ProviderOpenrouterDisconnect => "provider_openrouter_disconnect",
            Self::ProviderOpenrouterConfigure { .. } => "provider_openrouter_configure",
            Self::ProviderOpenrouterKey => "provider_openrouter_key",
        }
    }

    /// Co-located exhaustive static access policy.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::ProviderOpenrouterStatus { .. }
            | Self::ProviderOpenrouterConnect { .. }
            | Self::ProviderOpenrouterConnectState { .. }
            | Self::ProviderOpenrouterConnectCancel { .. }
            | Self::ProviderOpenrouterDisconnect
            | Self::ProviderOpenrouterConfigure { .. } => OWNER_LOCAL_OFFLOCK,
            Self::ProviderOpenrouterKey => PROVIDER_KEY_SOCKET_ACCESS,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for ProviderReq {
    fn access(&self) -> AccessRow {
        ProviderReq::access(self)
    }
}

impl Serialize for ProviderReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::ProviderOpenrouterStatus { refresh } => {
                let len = 1 + usize::from(*refresh);
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "provider_openrouter_status")?;
                if *refresh {
                    map.serialize_entry("refresh", refresh)?;
                }
                map.end()
            }
            Self::ProviderOpenrouterConnect { limit_micro_usd } => {
                let len = 1 + usize::from(limit_micro_usd.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "provider_openrouter_connect")?;
                if let Some(limit) = limit_micro_usd {
                    map.serialize_entry("limit_micro_usd", limit)?;
                }
                map.end()
            }
            Self::ProviderOpenrouterConnectState { attempt_id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "provider_openrouter_connect_state")?;
                map.serialize_entry("attempt_id", attempt_id)?;
                map.end()
            }
            Self::ProviderOpenrouterConnectCancel { attempt_id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "provider_openrouter_connect_cancel")?;
                map.serialize_entry("attempt_id", attempt_id)?;
                map.end()
            }
            Self::ProviderOpenrouterDisconnect => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("op", "provider_openrouter_disconnect")?;
                map.end()
            }
            Self::ProviderOpenrouterConfigure {
                harness,
                overflow_cap,
            } => {
                let len = 1 + usize::from(harness.is_some()) + usize::from(overflow_cap.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "provider_openrouter_configure")?;
                if let Some(h) = harness {
                    map.serialize_entry("harness", h)?;
                }
                if let Some(c) = overflow_cap {
                    map.serialize_entry("overflow_cap", c)?;
                }
                map.end()
            }
            Self::ProviderOpenrouterKey => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("op", "provider_openrouter_key")?;
                map.end()
            }
        }
    }
}

fn take_opt_typed<T: serde::de::DeserializeOwned, E: de::Error>(
    fields: &mut serde_json::Map<String, serde_json::Value>,
    key: &'static str,
) -> Result<Option<T>, E> {
    match fields.remove(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v).map(Some).map_err(E::custom),
    }
}

impl<'de> Deserialize<'de> for ProviderReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ProviderReqVisitor;

        impl<'de> Visitor<'de> for ProviderReqVisitor {
            type Value = ProviderReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a provider request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "provider_openrouter_status" => {
                        let refresh = take_default(&mut fields, "refresh")?;
                        reject_extra(&fields, &["op", "refresh"])?;
                        Ok(ProviderReq::ProviderOpenrouterStatus { refresh })
                    }
                    "provider_openrouter_connect" => {
                        let limit_micro_usd = take_opt_typed(&mut fields, "limit_micro_usd")?;
                        reject_extra(&fields, &["op", "limit_micro_usd"])?;
                        Ok(ProviderReq::ProviderOpenrouterConnect { limit_micro_usd })
                    }
                    "provider_openrouter_connect_state" => {
                        let attempt_id = take_typed(&mut fields, "attempt_id")?;
                        reject_extra(&fields, &["op", "attempt_id"])?;
                        Ok(ProviderReq::ProviderOpenrouterConnectState { attempt_id })
                    }
                    "provider_openrouter_connect_cancel" => {
                        let attempt_id = take_typed(&mut fields, "attempt_id")?;
                        reject_extra(&fields, &["op", "attempt_id"])?;
                        Ok(ProviderReq::ProviderOpenrouterConnectCancel { attempt_id })
                    }
                    "provider_openrouter_disconnect" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(ProviderReq::ProviderOpenrouterDisconnect)
                    }
                    "provider_openrouter_configure" => {
                        let harness = take_opt_typed(&mut fields, "harness")?;
                        let overflow_cap = take_opt_typed(&mut fields, "overflow_cap")?;
                        reject_extra(&fields, &["op", "harness", "overflow_cap"])?;
                        Ok(ProviderReq::ProviderOpenrouterConfigure {
                            harness,
                            overflow_cap,
                        })
                    }
                    "provider_openrouter_key" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(ProviderReq::ProviderOpenrouterKey)
                    }
                    other => Err(de::Error::unknown_variant(other, PROVIDER_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(ProviderReqVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{OpenrouterHarness, OpenrouterOverflowCap, ProviderReq};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use std::borrow::Cow;

    #[derive(JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case")]
    #[allow(dead_code, clippy::enum_variant_names)]
    pub(super) enum ProviderReqMirror {
        ProviderOpenrouterStatus {
            #[serde(default)]
            refresh: bool,
        },
        ProviderOpenrouterConnect {
            #[serde(default)]
            limit_micro_usd: Option<u64>,
        },
        ProviderOpenrouterConnectState {
            attempt_id: String,
        },
        ProviderOpenrouterConnectCancel {
            attempt_id: String,
        },
        ProviderOpenrouterDisconnect,
        ProviderOpenrouterConfigure {
            #[serde(default)]
            harness: Option<OpenrouterHarness>,
            #[serde(default)]
            overflow_cap: Option<OpenrouterOverflowCap>,
        },
        ProviderOpenrouterKey,
    }

    impl JsonSchema for ProviderReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("ProviderReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            ProviderReqMirror::json_schema(generator)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ProviderReply;

    #[test]
    fn provider_reply_debug_redacts_key() {
        let secret = "sk-or-v1-supersecret-debug-leak-test";
        let reply = ProviderReply::OpenrouterKey {
            key: secret.to_string(),
        };
        let dbg = format!("{reply:?}");
        assert!(
            !dbg.contains(secret),
            "ProviderReply Debug must never print raw key: {dbg}"
        );
        assert!(
            dbg.contains("<redacted>"),
            "ProviderReply Debug must print <redacted>: {dbg}"
        );
    }
}
