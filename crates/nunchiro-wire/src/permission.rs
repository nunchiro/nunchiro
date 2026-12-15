//! Domain sub-enum for agent permission settings and canonical permission-mode switching (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, take_opt, take_typed};
use nunchiro_vocab::{
    AccessRow, AgentAccess, AgentKind, HUMAN_ONLY, PeerAccess, PermissionChoice, RouteKind,
};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;
use std::path::PathBuf;

/// Exact list of valid `op` discriminator values for `PermissionReq`.
pub const PERMISSION_ALL_OPS: &[&str] = &[
    "permission_answers",
    "set_mode",
    "agent_permission_get",
    "agent_permission_set",
];

/// Request sub-enum for permission policy and mode-switching operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PermissionReq {
    /// v1a-23: `nunchiro permission-answers on|off`: the verified-yes switch for one project. From inside a session,
    /// `on` waits for the owner (a waiting item); `off` always applies.
    PermissionAnswers { project: PathBuf, on: bool },
    /// CHAT-MODELIST (ticket 285): owner only. Walks Claude's permission-mode cycle to `mode` (a footer name: `manual`,
    /// `accept edits`, `plan`, `auto`, `bypass permissions`), one logged Shift+Tab at a time, until the footer shows it.
    SetMode { id: String, mode: String },
    /// Ticket 362: each agent's permission for the sessions the owner starts. Owner only.
    AgentPermissionGet,
    AgentPermissionSet {
        agent: AgentKind,
        choice: PermissionChoice,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        acp_agent: Option<String>,
    },
}

const OWNER_FWD_LOCKED: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const ASK_OWNER_FWD: AccessRow = AccessRow {
    agent_session: AgentAccess::AskOwner,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_NO_TOK_FWD: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

impl PermissionReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::PermissionAnswers { .. } => "permission_answers",
            Self::SetMode { .. } => "set_mode",
            Self::AgentPermissionGet => "agent_permission_get",
            Self::AgentPermissionSet { .. } => "agent_permission_set",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::PermissionAnswers { .. } => "PermissionAnswers",
            Self::SetMode { .. } => "SetMode",
            Self::AgentPermissionGet => "AgentPermissionGet",
            Self::AgentPermissionSet { .. } => "AgentPermissionSet",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::PermissionAnswers { on: true, .. } => ASK_OWNER_FWD,
            Self::PermissionAnswers { on: false, .. } => AGENT_NO_TOK_FWD,
            Self::SetMode { .. } | Self::AgentPermissionGet | Self::AgentPermissionSet { .. } => {
                OWNER_FWD_LOCKED
            }
        }
    }
    /// Decode a `PermissionReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "permission_answers" => Ok(PermissionReq::PermissionAnswers {
                project: take_typed(fields, "project")?,
                on: take_typed(fields, "on")?,
            }),
            "set_mode" => Ok(PermissionReq::SetMode {
                id: take_typed(fields, "id")?,
                mode: take_typed(fields, "mode")?,
            }),
            "agent_permission_get" => Ok(PermissionReq::AgentPermissionGet),
            "agent_permission_set" => Ok(PermissionReq::AgentPermissionSet {
                agent: take_typed(fields, "agent")?,
                choice: take_typed(fields, "choice")?,
                acp_agent: take_opt(fields, "acp_agent")?,
            }),
            other => Err(de::Error::unknown_variant(other, PERMISSION_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for PermissionReq {
    fn access(&self) -> AccessRow {
        PermissionReq::access(self)
    }
}

impl<'de> Deserialize<'de> for PermissionReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PermissionReqVisitor;

        impl<'de> Visitor<'de> for PermissionReqVisitor {
            type Value = PermissionReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a permission request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                PermissionReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(PermissionReqVisitor)
    }
}
