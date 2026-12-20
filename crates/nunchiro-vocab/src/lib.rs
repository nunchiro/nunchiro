//! Closed vocabulary and access-classification types shared across Nunchiro crates (ADR 0003).
//!
//! Pure value definitions with `serde` only (and optional `schemars` behind the off-by-default
//! `schema` feature used only by tests): zero I/O, zero async, zero core/domain dependencies.
#![forbid(unsafe_code)]

pub mod access;
pub mod host;
pub mod place;
pub mod refusal;
pub mod route;
pub mod types;
pub mod vault;

pub use access::{
    AccessRow, AgentAccess, BrowserAccess, ClassifiedRequest, HUMAN_ONLY, HandsAccess,
    HomeLockedAccess, LockKind, NestedCheck, OwnerAccess, PeerAccess, ResponseFilter, RouteKind,
    TokenAccess,
};
pub use host::{HOST_MAX, normalize_host};
pub use place::{OriginState, Site, VerifiedPlace, WebPlace};
pub use refusal::Refusal;
pub use route::{
    Billing, Freshness, Harness, Maker, PoolId, ROUTE_LINE_MAX, RouteLine, RouteRule, RouteStamp,
};
pub use types::{
    AgentKind, BlockedReason, CanonicalMode, EffectiveGrants, HandsProfile, HolderStatus, Lifetime,
    NativeMcp, PermissionChoice, RemoveStep, SeatClass, SessionState, SkipPermissions,
};
pub use vault::{FillKind, VaultItem};
