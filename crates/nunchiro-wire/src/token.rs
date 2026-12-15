//! Domain sub-enum for outside-caller tokens (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, take_opt, take_typed};
use nunchiro_vocab::{AccessRow, HUMAN_ONLY, LockKind, OwnerAccess};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;
use std::path::PathBuf;

/// Exact list of valid `op` discriminator values for `TokenReq`.
pub const TOKEN_ALL_OPS: &[&str] = &["token_create", "token_list", "token_revoke"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "TokensScope"))]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// List, get, read, wait, room check and thread read.
    Read,
    /// Read, plus start, prompt/send, room send/ask/reply, and stop of the sessions this token started.
    Supervised,
    /// What a session token may do, except answers, keys and settings (no scope has those); types only into its own.
    Full,
    /// Fires triggers (`nunchiro trigger fire`) and nothing else.
    Trigger,
}

impl std::str::FromStr for Scope {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "read" => Ok(Scope::Read),
            "supervised" => Ok(Scope::Supervised),
            "full" => Ok(Scope::Full),
            "trigger" => Ok(Scope::Trigger),
            _ => Err("scope is read, supervised, full or trigger".into()),
        }
    }
}

/// Request sub-enum for outside-caller token lifecycle (`token_create`, `token_list`, `token_revoke`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum TokenReq {
    TokenCreate {
        scope: Scope,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_in_ms: Option<u64>,
    },
    TokenList,
    TokenRevoke {
        id: String,
    },
}

const OWNER_LOCAL_SOCKET: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_SOCKET_QUIET: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    lock_kind: LockKind::PreLock,
    holds_active: false,
    ..HUMAN_ONLY
};

impl TokenReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::TokenCreate { .. } => "token_create",
            Self::TokenList => "token_list",
            Self::TokenRevoke { .. } => "token_revoke",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::TokenCreate { .. } => "TokenCreate",
            Self::TokenList => "TokenList",
            Self::TokenRevoke { .. } => "TokenRevoke",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::TokenCreate { .. } | Self::TokenRevoke { .. } => OWNER_LOCAL_SOCKET,
            Self::TokenList => OWNER_LOCAL_SOCKET_QUIET,
        }
    }
    /// Decode a `TokenReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "token_create" => Ok(TokenReq::TokenCreate {
                scope: take_typed(fields, "scope")?,
                project: take_opt(fields, "project")?,
                expires_in_ms: take_opt(fields, "expires_in_ms")?,
            }),
            "token_list" => Ok(TokenReq::TokenList),
            "token_revoke" => Ok(TokenReq::TokenRevoke {
                id: take_typed(fields, "id")?,
            }),
            other => Err(de::Error::unknown_variant(other, TOKEN_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for TokenReq {
    fn access(&self) -> AccessRow {
        TokenReq::access(self)
    }
}

impl<'de> Deserialize<'de> for TokenReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TokenReqVisitor;

        impl<'de> Visitor<'de> for TokenReqVisitor {
            type Value = TokenReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a token request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                TokenReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(TokenReqVisitor)
    }
}
