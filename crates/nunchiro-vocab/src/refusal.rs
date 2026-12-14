//! Canonical typed refusal value shared across vocabulary, wire, and core layers (ADR 0003, ADR 0004).
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Structured refusal carrying an optional machine-readable `code`, human-readable `message`,
/// and optional string `params`.
///
/// Formats as `"<code>: <message>"` when coded (idempotent if `message` already starts with
/// `"<code>: "`) and as raw `message` when uncoded. Accepts `From<String>` and `From<&str>`
/// for incremental adoption inside `nunchiro-core` (ADR 0004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Refusal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl Refusal {
    /// Construct a coded refusal with an empty `params` map.
    pub fn coded(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: Some(code.into()),
            message: message.into(),
            params: BTreeMap::new(),
        }
    }

    /// Construct an uncoded refusal for legacy or prose-only error paths.
    pub fn untyped(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
            params: BTreeMap::new(),
        }
    }

    /// Attach a structured parameter to this refusal.
    pub fn with_param(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }

    /// Machine-readable refusal code, if present.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Format this refusal for the `Result<Reply, String>` wire contract.
    pub fn to_wire_string(&self) -> String {
        match &self.code {
            Some(code) if !code.is_empty() => {
                let prefix = format!("{code}: ");
                if self.message.starts_with(&prefix) {
                    self.message.clone()
                } else {
                    format!("{prefix}{}", self.message)
                }
            }
            _ => self.message.clone(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_wire_string())
    }
}

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self::untyped(message)
    }
}

impl From<&str> for Refusal {
    fn from(message: &str) -> Self {
        Self::untyped(message)
    }
}

impl From<Refusal> for String {
    fn from(refusal: Refusal) -> Self {
        refusal.to_wire_string()
    }
}
