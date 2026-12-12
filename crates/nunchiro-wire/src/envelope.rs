//! Transport-agnostic wire envelope, response contract, and forward-compatible unknown variant
//! building blocks (ADR 0004).
use serde::{Deserialize, Serialize};
use std::fmt;

/// Authenticated IPC request envelope carrying a caller token and a typed request payload.
///
/// Implements a custom `Debug` that redacts `token` so `{:?}` logs can never leak caller secrets.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WireEnvelope<R> {
    pub token: String,
    pub request: R,
}

impl<R: fmt::Debug> fmt::Debug for WireEnvelope<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WireEnvelope")
            .field("token", &"<redacted>")
            .field("request", &self.request)
            .finish()
    }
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
