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

/// Forward-compatible client-side view of any `"type"`-tagged reply enum (ADR 0004).
///
/// Known variants decode into [`WireReply::Known`]; unrecognized future `"type"` tags decode into
/// [`WireReply::Unknown`] while structurally invalid JSON or malformed payloads for a known tag
/// still fail closed.
#[derive(Debug, Clone, PartialEq)]
pub enum WireReply<T> {
    Known(T),
    Unknown(UnknownVariant),
}

/// Decode a `"type"`-tagged reply value with forward-compatible unknown-variant fallback.
///
/// Fails closed if `value` is not a JSON object with a string `"type"` field, or if `"type"` names
/// a known variant of `T` whose fields are invalid.
pub fn decode_tagged_reply<T: serde::de::DeserializeOwned>(
    value: serde_json::Value,
) -> Result<WireReply<T>, String> {
    let kind = value
        .as_object()
        .and_then(|map| map.get("type"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "reply object missing string `type` tag".to_string())?
        .to_string();
    match serde_json::from_value::<T>(value.clone()) {
        Ok(known) => Ok(WireReply::Known(known)),
        Err(err) => {
            let probe = serde_json::json!({ "type": &kind });
            let expected_unknown = format!("unknown variant `{kind}`");
            match serde_json::from_value::<T>(probe) {
                Err(probe_err) if probe_err.to_string().contains(&expected_unknown) => {
                    Ok(WireReply::Unknown(UnknownVariant { kind, raw: value }))
                }
                _ => Err(err.to_string()),
            }
        }
    }
}

/// Decode a `Result<T, String>` JSON line with forward-compatible unknown-variant handling for
/// `Ok` replies while preserving `Err(String)` verbatim and failing closed on malformed envelopes.
pub fn decode_wire_response<T: serde::de::DeserializeOwned>(
    line: &str,
) -> Result<WireResponse<WireReply<T>>, String> {
    let value: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let obj = value
        .as_object()
        .ok_or_else(|| "wire response must be a JSON object".to_string())?;
    if obj.len() != 1 {
        return Err("wire response must contain exactly one `Ok` or `Err` field".to_string());
    }
    if let Some(ok) = obj.get("Ok") {
        decode_tagged_reply::<T>(ok.clone()).map(Ok)
    } else if let Some(err) = obj.get("Err") {
        let msg = err
            .as_str()
            .ok_or_else(|| "wire response `Err` payload must be a string".to_string())?;
        Ok(Err(msg.to_string()))
    } else {
        Err("wire response missing `Ok` or `Err` field".to_string())
    }
}
