//! Staffing: which harness, model, pool, machine and (maybe) bot a role's seat runs on. `choose` is the one pure
//! router; `facts` holds what it reads and the settings it follows; `makers` holds its closed model tables.
//!
//! Facts come down, a decision goes up: this module never imports `ledger` or `sessions`. The caller reads the task,
//! the place and the live seats, and passes them as plain facts.
pub mod boost;
pub mod choose;
pub mod facts;
pub mod makers;
pub mod pace;
pub mod rows;
pub mod taxonomy;

pub use choose::{Cand, CandKey, Rejected, RouteDecision, RouteRefusal, choose};
pub(crate) use facts::check_feature;
pub use facts::{
    Ask, Asked, BotFacts, Cooldown, Delegation, Facts, HarnessFacts, HatRefusal, InFlight,
    ModelFacts, OVERFLOW_KEY, Overflow, OverflowFacts, PACE_LEARN_KEY, Pin, PlaceFacts, PoolFacts,
    RoleFacts, STYLE_KEY, Style, TaskFacts, Writer, pace_learn,
};
pub use makers::{maker_of, reserve_pct};

pub(crate) mod cooldown;
#[cfg(test)]
mod tests;

/// Held across the two requests of a CLI start. Never deserialized from a caller.
#[derive(Debug)]
pub(crate) struct Pending {
    pub task: String,
    pub caller: Option<String>,
    pub start: serde_json::Value,
    pub folder: Option<std::path::PathBuf>,
    pub pool: PoolFacts,
    pub stamp: nunchiro_vocab::RouteStamp,
    pub authority: nunchiro_safety::authority::Authority,
    pub strict: bool,
    /// Only the owner explicitly selected this replacement account.
    pub owner_move: bool,
    pub expires: std::time::Instant,
    pub spend: Option<crate::providers::openrouter::meter::SpendLease>,
    pub _lease: crate::machines::admission::PoolLease,
}
