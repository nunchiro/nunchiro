//! Exhaustive shadow access table and authorization corpus (ADR 0002, shadow mode only).
//!
//! Legacy permission gates remain the production authority in Part 1 (`SP2d` hot-swap stays
//! 100% permission-neutral). The shadow table classifies every `Request` variant exhaustively
//! with no `_` wildcard arm, and differential oracle tests prove agreement with every real
//! legacy gate across all caller classes and nested `Box<Request>` envelopes.

#[cfg_attr(not(test), allow(dead_code))]
mod table;
#[cfg_attr(not(test), allow(dead_code))]
mod types;

#[allow(unused_imports)]
pub(crate) use table::{access_row, variant_name};
#[allow(unused_imports)]
pub(crate) use types::{
    AccessRow, AgentAccess, BrowserAccess, HUMAN_ONLY, HomeLockedAccess, LockKind, NestedCheck,
    OwnerAccess, PeerAccess, ResponseFilter, RouteKind, TokenAccess,
};

#[cfg(test)]
mod corpus_tests;
#[cfg(test)]
mod oracle_tests;
#[cfg(test)]
mod transport_tests;
