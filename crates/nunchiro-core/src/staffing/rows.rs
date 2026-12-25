//! The table of models for each kind of work: the shipped rows, the rows that the user changed, and the default for work
//! without a kind. Pure: settings in, rows out. The words of the rows are the kinds of `ledger::work`.
use crate::team::{LEVELS_KEY, Level};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Off until the page shows the table: a home that is made before must not get other models later.
const TABLE_ON: bool = false;
/// `team.work.<row>`: one key for each row, so one damaged row does not break the others.
pub const ROW_PREFIX: &str = "team.work.";
/// Absent: the cells of `team.levels`. `"order"`: the row `other`. An object: single cells over `team.levels`.
pub const DEFAULT_KEY: &str = "team.work_default";
const MODELS_MAX: usize = 12;

/// What happens when no model of a row can work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fallback {
    Waits,
    /// Opus, Astra, Neon, also when the user's own default is weaker.
    Order,
    /// The default for work without a kind.
    Default,
}

type Named = (&'static str, &'static str);
const OPUS: Named = ("claude", "opus");
const FABLE: Named = ("claude", "fable");
const SONNET: Named = ("claude", "sonnet");
const HAIKU: Named = ("claude", "haiku");
const ASTRA: Named = ("codex", "astra");
const SOL: Named = ("codex", "sol");
const NEON: Named = (ANTIGRAVITY, "neon");
const HELIUM: Named = (ANTIGRAVITY, "helium");
const CARBON: Named = (ANTIGRAVITY, "carbon");
const ANTIGRAVITY: &str = "acp:antigravity";
/// Reviews and security never run on a model outside this list, also when the user changes the row.
const STRONG: [Named; 5] = [OPUS, FABLE, ASTRA, NEON, CARBON];
const STRONG_ROWS: [&str; 3] = ["review", "security", "security_review"];

type Shipped = (&'static str, &'static [Named], [&'static str; 3], Fallback);
/// The row, its models in order, the thinking level at Light, Standard and Deep, and its fallback.
const SHIPPED: [Shipped; 13] = {
    use Fallback::{Default, Order, Waits};
    const RISING: [&str; 3] = ["low", "medium", "high"];
    const STEADY: [&str; 3] = ["medium", "medium", "high"];
    const HIGH: [&str; 3] = ["high"; 3];
    const MEDIUM: [&str; 3] = ["medium"; 3];
    [
        ("code", &[ASTRA, NEON, OPUS], RISING, Order),
        ("small", &[HELIUM, ASTRA, SOL], STEADY, Default),
        ("review", &[NEON, OPUS, ASTRA], STEADY, Waits),
        ("security", &[NEON, ASTRA, FABLE], HIGH, Waits),
        (
            "security_review",
            &[OPUS, ASTRA, FABLE, CARBON],
            HIGH,
            Waits,
        ),
        (
            "screens",
            &[OPUS, FABLE, ASTRA],
            ["medium", "high", "high"],
            Order,
        ),
        (
            "web",
            &[SONNET, OPUS, NEON],
            ["low", "medium", "medium"],
            Order,
        ),
        ("writing", &[SONNET, NEON, FABLE], RISING, Order),
        ("research", &[NEON, OPUS, FABLE], STEADY, Waits),
        ("read", &[HELIUM, HAIKU, NEON], MEDIUM, Default),
        ("stuck", &[OPUS, ASTRA, FABLE], HIGH, Order),
        ("apps", &[OPUS, ASTRA, HELIUM], MEDIUM, Order),
        ("other", &[OPUS, ASTRA, NEON], RISING, Waits),
    ]
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// The agent as `team.levels` names it: `claude`, `codex` or `acp:antigravity`.
    pub agent: String,
    /// A family (`opus`, `astra`) or a full name.
    pub model: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    models: Vec<Model>,
    #[serde(default)]
    prefer: Option<String>,
    #[serde(default)]
    avoid: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: &'static str,
    /// Best first, without the ones to avoid.
    pub models: Vec<Model>,
    /// As `claude/opus`. They hold in the fallback too.
    pub avoid: Vec<String>,
    pub efforts: [&'static str; 3],
    pub fallback: Fallback,
    pub changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkDefault {
    Levels,
    Order,
    Own,
}

type Features = BTreeMap<String, Value>;

#[cfg(test)]
thread_local! {
    pub(crate) static ON_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn table_on() -> bool {
    #[cfg(test)]
    if ON_HERE.get() {
        return true;
    }
    TABLE_ON
}

impl Model {
    pub fn key(&self) -> String {
        format!("{}/{}", self.agent, self.model)
    }
}

impl Row {
    pub fn effort(&self, _model: &str, _level: Level) -> Option<&'static str> {
        None
    }
}

/// The row of a seat. `verdict`: the seat reviews. `protected`: the change touches a path of `review_paths`.
pub fn row_id(_work: &str, _verdict: bool, _protected: bool) -> &'static str {
    "other"
}

/// The row as it counts now. An error names the row: its work waits, and no other row takes its place.
pub fn row(_features: &Features, _id: &str) -> Result<Row, String> {
    Err(String::new())
}

pub fn work_default(_features: &Features) -> WorkDefault {
    WorkDefault::Order
}

/// The level cells for work without a kind: `team.levels` with the user's own cells of `team.work_default` over them.
pub fn level_table(_features: &Features) -> Option<Value> {
    None
}

/// The newest listed Codex model of a family; a full name stands for itself. None: Codex does not list it.
pub fn resolve(_model: &str, _listed: &[String]) -> Option<String> {
    None
}

/// The check before Settings writes a row or the default. The cells of an own default are checked as `team.levels` is.
pub(crate) fn check(_key: &str, _value: &Value) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
