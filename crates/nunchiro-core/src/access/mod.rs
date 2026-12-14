//! Exhaustive default-deny request access table and authorization corpus (ADR 0002).
//!
//! `access_row(&Request)` is the single live authorization authority across session-agent,
//! outside-token, Home-lock, paired-browser, peer-machine, cadence, and idle-read gates.
//! Every `Request` variant is classified exhaustively with no `_` wildcard arm; adding a new
//! variant fails to compile until explicitly mapped (default-deny scaffold: `HUMAN_ONLY`).

mod table;
mod types;

#[allow(unused_imports)]
pub(crate) use nunchiro_safety::authorize::{
    AuthRefusal, Authorized, BrowserRole, CallerClass, TokenScope, authorize, check_access,
};
pub(crate) use table::access_row;

impl nunchiro_vocab::ClassifiedRequest for crate::api::Request {
    fn access(&self) -> AccessRow {
        access_row(self)
    }
}
#[cfg(test)]
pub(crate) use table::variant_name;
#[allow(unused_imports)]
pub(crate) use types::{
    AccessRow, AgentAccess, BrowserAccess, HUMAN_ONLY, HandsAccess, HomeLockedAccess, LockKind,
    NestedCheck, OwnerAccess, PeerAccess, ResponseFilter, RouteKind, TokenAccess,
};

#[cfg(test)]
mod corpus_tests;
#[cfg(test)]
mod oracle_tests;
#[cfg(test)]
mod transport_tests;
