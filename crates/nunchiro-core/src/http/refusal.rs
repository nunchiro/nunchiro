//! WebSocket reply envelope helpers emitting the optional `refusal: { code, params }` sibling
//! alongside `response: { "Err": "<code>: <message>" }` (ADR 0004).
use serde::Serialize;
use serde_json::Value;

/// Build a WebSocket reply frame `{"id": id, "response": response}` and attach
/// `"refusal": { "code", "params" }` whenever `response` is an `Err` carrying a structured code.
pub(super) fn reply_frame<T: Serialize>(id: u64, response: &Result<T, String>) -> Value {
    nunchiro_wire::ws_reply_frame(id, response)
}

/// Build a WebSocket reply frame from a pre-encoded `{"Ok"|"Err": ...}` response value, attaching
/// `"refusal": { "code", "params" }` whenever `response["Err"]` carries a structured code.
pub(super) fn reply_value_frame(id: u64, response: &Value) -> Value {
    if let Some(err) = response.get("Err").and_then(Value::as_str)
        && let Some(refusal) = nunchiro_wire::WsRefusal::parse(err)
    {
        return serde_json::json!({ "id": id, "response": response, "refusal": refusal });
    }
    serde_json::json!({ "id": id, "response": response })
}

#[cfg(test)]
#[path = "refusal_tests.rs"]
mod tests;
