//! What the core and the window know of a saved sign-in: never the password, never the key that makes its codes.
use serde::{Deserialize, Serialize};

/// Which part of a sign-in goes into a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FillKind {
    Password,
    /// A one-time code, made by the helper at the moment it is used.
    Code,
}

impl FillKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Code => "code",
        }
    }
}

/// One saved sign-in, as the list names it. It belongs to one app and one address, and is good for no other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VaultItem {
    pub id: String,
    /// The owner's own name for it.
    pub label: String,
    pub app_bundle_id: String,
    pub team_id: String,
    /// The address of the page it was saved for. Absent: a screen of the app itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default)]
    pub has_totp: bool,
    /// Held in the helper's memory for one use and never saved.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub once: bool,
    pub created_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_at_ms: Option<u64>,
}
