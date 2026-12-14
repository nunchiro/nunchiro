//! Closed authority vocabulary for the exhaustive shadow access table (ADR 0002).
//!
//! Moved into `nunchiro-vocab` (ADR 0003) and re-exported here so all `access/` modules and
//! tests compile unchanged.

#[allow(unused_imports)]
pub(crate) use nunchiro_vocab::access::{
    AccessRow, AgentAccess, BrowserAccess, HUMAN_ONLY, HandsAccess, HomeLockedAccess, LockKind,
    NestedCheck, OwnerAccess, PeerAccess, ResponseFilter, RouteKind, TokenAccess,
};
