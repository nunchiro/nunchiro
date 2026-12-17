//! Closed vocabulary and access-classification types shared across Nunchiro crates (ADR 0003).
//!
//! Pure value definitions with `serde` only (and optional `schemars` behind the off-by-default
//! `schema` feature used only by tests): zero I/O, zero async, zero core/domain dependencies.
#![forbid(unsafe_code)]

pub mod access;
pub mod host;
pub mod refusal;
pub mod types;

pub use access::{
    AccessRow, AgentAccess, BrowserAccess, ClassifiedRequest, HUMAN_ONLY, HandsAccess,
    HomeLockedAccess, LockKind, NestedCheck, OwnerAccess, PeerAccess, ResponseFilter, RouteKind,
    TokenAccess,
};
pub use host::{HOST_MAX, normalize_host};
pub use refusal::Refusal;
pub use types::{
    AgentKind, BlockedReason, CanonicalMode, EffectiveGrants, HandsProfile, HolderStatus, Lifetime,
    NativeMcp, PermissionChoice, RemoveStep, SeatClass, SessionState, SkipPermissions,
};
