//! Transport-agnostic wire envelope, response contract, and forward-compatible unknown variant
//! building blocks (ADR 0004).
use serde::{Deserialize, Serialize};

/// Authenticated IPC request envelope carrying a caller token and a typed request payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WireEnvelope<R> {
    pub token: String,
    pub request: R,
}

/// Wire response contract across every transport (ADR 0004): `Result<R, String>` where error
/// strings carry exact `<code>: <message>` prefixes for typed refusals.
pub type WireResponse<R> = Result<R, String>;

/// Forward-compatible fallback payload for unrecognized enum variants read by older clients
/// (ADR 0004): preserves identity (`kind`) and the raw wire payload without enabling mutations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UnknownVariant {
    pub kind: String,
    pub raw: serde_json::Value,
}
