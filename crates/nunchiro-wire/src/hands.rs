//! Domain sub-enum for local desktop hands helper IPC and Layer 1 bridges (ADR 0002, ADR 0004).
//!
//! Per-domain request/reply/refusal enums with co-located exhaustive default-deny `AccessRow`
//! classification, hand-written flat-wire `Deserialize` preserving exact
//! `serde::de::Error::unknown_variant(op, HANDS_ALL_OPS)` wording, and forward-compatible
//! `Unknown` decoding on client-read enums.
mod codec;
mod live_codec;
mod mac_apps;
mod refusal;
mod reply;
mod req;
mod req_codec;
mod vault_codec;
mod verb;

#[cfg(feature = "schema")]
mod schema_impl;

#[cfg(feature = "schema")]
#[cfg(test)]
#[path = "hands_schema_tests.rs"]
mod hands_schema_tests;

/// Protocol version spoken by the hands wire contract.
pub const HANDS_PROTOCOL_VERSION: u32 = 2;

pub use mac_apps::{BotStart, MacAppChange};
pub use refusal::HandsRefusalCode;
pub use reply::HandsReply;
pub use req::{HANDS_ALL_OPS, HandsReq};
pub use verb::{BatchStatus, BatchStep, HandVerb, HighlightCue};

use codec::{reject_extra, take_opt_string, take_opt_typed, take_typed};
