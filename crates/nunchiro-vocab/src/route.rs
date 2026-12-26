//! Closed routing vocabulary shared across wire contracts, safety gates, core domains, and the window.
//!
//! Pure value definitions with `serde` only (plus optional `schemars` under the `schema` feature).
use serde::{Deserialize, Serialize};

/// Maximum display length in characters of a compact one-line route summary (`RouteLine`).
pub const ROUTE_LINE_MAX: usize = 160;

/// Core-verified billing classification of a provider pool.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Billing {
    Plan,
    Metered,
    #[default]
    Unknown,
}

/// Freshness state of a provider pool's quota observation window.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    Fresh,
    Stale,
    #[default]
    Unknown,
    Exhausted,
}

/// Whether a role lets the router switch harness/model (`Follow`) or stays pinned (`Pinned`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RouteRule {
    #[default]
    Follow,
    Pinned,
}

impl RouteRule {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Follow)
    }
}

/// Model maker identifier (`"anthropic"`, `"openai"`, `"google"`, `"xai"`, `"other:<vendor>"`, or `"unknown"`).
///
/// `"unknown"` never counts as matching or differing from another maker.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Maker(pub String);

impl Maker {
    pub const UNKNOWN: &'static str = "unknown";

    pub fn unknown() -> Self {
        Self(Self::UNKNOWN.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_unknown(&self) -> bool {
        self.0.is_empty() || self.0 == Self::UNKNOWN
    }

    /// True only when both makers are known and distinct.
    pub fn differs_from(&self, other: &Self) -> bool {
        !self.is_unknown() && !other.is_unknown() && self.0 != other.0
    }

    /// True only when both makers are known and equal.
    pub fn matches(&self, other: &Self) -> bool {
        !self.is_unknown() && !other.is_unknown() && self.0 == other.0
    }
}

/// Quota or billing bucket identifier (e.g. `"claude:own"`, `"codex:<id>"`, `"acp:<name>"`, `"openrouter"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct PoolId(pub String);

impl PoolId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Runtime harness identifier (e.g. `"claude"`, `"codex"`, `"acp:<name>"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Harness(pub String);

impl Harness {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Compact one-line core-composed route explanation (at most `ROUTE_LINE_MAX` chars) shown on board cards.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct RouteLine(pub String);

impl RouteLine {
    pub fn new(text: impl AsRef<str>) -> Self {
        let flat = text
            .as_ref()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        Self(flat.chars().take(ROUTE_LINE_MAX).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Core-recorded routing decision stamped onto a seat and session row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RouteStamp {
    pub harness: Harness,
    pub maker: Maker,
    pub pool: PoolId,
    pub billing: Billing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// `"light"`, `"standard"`, or `"deep"` (matching `Level::word`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// `"local"` or the target machine alias.
    pub machine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_rev: Option<String>,
    /// Closed decision rule code: `"pin"`, `"cross_maker"`, `"same_maker_fresh"`, `"follow"`, `"failover"`, `"overflow"`.
    pub rule: String,
    /// Core-composed one-line explanation (at most `ROUTE_LINE_MAX` chars, never agent text).
    pub why: String,
    pub style: String,
    pub at_ms: u64,
    /// What the model was chosen for: the kind of work of the task and its row of models. None: no model table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    /// For a review: whether the change touched a path that the project protects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protected: Option<bool>,
    /// Observed maker reported by the runtime after start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker_seen: Option<Maker>,
}
