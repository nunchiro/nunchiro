//! Staffing: which harness, model, pool, machine and (maybe) bot a role's seat runs on. `choose` is the one pure
//! router; `facts` holds what it reads and the settings it follows; `makers` holds its closed model tables.
//!
//! Facts come down, a decision goes up: this module never imports `ledger` or `sessions`. The caller reads the task,
//! the place and the live seats, and passes them as plain facts.
pub mod choose;
pub mod facts;
pub mod makers;

pub use choose::{Cand, CandKey, Rejected, RouteDecision, RouteRefusal, choose};
pub(crate) use facts::check_feature;
pub use facts::{
    Ask, Asked, BotFacts, Cooldown, Delegation, Facts, HarnessFacts, HatRefusal, InFlight,
    ModelFacts, OVERFLOW_KEY, Overflow, OverflowFacts, Pin, PlaceFacts, PoolFacts, RoleFacts,
    STYLE_KEY, Style, TaskFacts, Writer,
};
pub use makers::{maker_of, reserve_pct};

#[cfg(test)]
mod tests;
