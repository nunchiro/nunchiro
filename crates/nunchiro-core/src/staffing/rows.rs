//! The table of models for each kind of work: the shipped rows, the rows that the user changed, and the default for work
//! without a kind. Pure: settings in, rows out. The words of the rows are the kinds of `ledger::work`.
use super::makers::orchestrator;
use crate::team::{LEVELS_KEY, Level, readable_levels};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
pub(super) const ANTIGRAVITY: &str = "acp:antigravity";
/// Reviews and security never run on a model outside this list, also when the user changes the row. It names what is
/// allowed, so a new model is refused until somebody adds it here by hand, also a strong one.
const STRONG: [Named; 5] = [OPUS, FABLE, ASTRA, NEON, CARBON];
const STRONG_ROWS: [&str; 3] = ["review", "security", "security_review"];

type Shipped = (&'static str, &'static [Named], [&'static str; 3], Fallback);
/// The row, its models in order, the thinking level at Light, Standard and Deep, and its fallback.
static SHIPPED: [Shipped; 13] = {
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
    /// Haiku has no thinking level.
    pub fn effort(&self, model: &str, level: Level) -> Option<&'static str> {
        (!of_family(model, "haiku")).then_some(self.efforts[level as usize])
    }

    /// The level of the row, or the one that the start asked for. A review and security never think less than the row.
    pub(super) fn thinking(
        &self,
        model: &str,
        level: Level,
        asked: Option<&str>,
    ) -> Option<String> {
        const RISING: [&str; 7] = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
        let own = self.effort(model, level)?;
        let at = |word: &str| RISING.iter().position(|w| *w == word);
        let kept = asked.filter(|word| !STRONG_ROWS.contains(&self.id) || at(word) >= at(own));
        Some(kept.unwrap_or(own).into())
    }

    /// The place in the order. None: the row does not have this model.
    pub(super) fn place(&self, agent: &str, model: &str) -> Option<usize> {
        (self.models.iter()).position(|m| m.agent == agent && named(&m.model, model))
    }

    pub(crate) fn has(&self, agent: &str, model: &str) -> bool {
        self.place(agent, model).is_some()
    }

    pub fn waits(&self) -> bool {
        waits(self.id)
    }
}

/// This work never goes to a model outside its row. `other` has no row behind it, but it is ordinary work.
pub(crate) fn waits(id: &str) -> bool {
    let row = shipped(id);
    row.3 == Fallback::Waits && row.0 != "other"
}

/// `model` is the one that a row or an `avoid` names: by its family or by its full name.
pub(super) fn named(word: &str, model: &str) -> bool {
    word == model || of_family(model, word)
}

/// The user does not want this model. No name: the agent picks, and it can pick the one to avoid.
pub(super) fn avoids(avoid: &[String], agent: &str, model: Option<&str>) -> bool {
    (avoid.iter().filter_map(|key| key.split_once('/')))
        .any(|(by, word)| by == agent && model.is_none_or(|model| named(word, model)))
}

/// A model without a name is not known, so it is not strong.
pub(super) fn strong(agent: &str, model: Option<&str>) -> bool {
    model.is_some_and(|name| STRONG.iter().any(|s| s.0 == agent && of_family(name, s.1)))
}

/// The family is the last word before the version: `gpt-6-astra`, `claude-opus-5-6[1m]`. A word after the family names
/// another model: `gpt-6-astra-mini`.
fn of_family(model: &str, family: &str) -> bool {
    let (name, tag) = model.split_once('[').unwrap_or((model, "]"));
    // Only a closed tag at the end is no part of the name.
    if tag.split_once(']').is_none_or(|(_, rest)| !rest.is_empty()) || orchestrator(name) {
        return false;
    }
    let version =
        |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit() || c == '.');
    name.rsplit('-').find(|part| !version(part)) == Some(family)
}

/// A word that this build does not know is routed as `other`.
fn shipped(id: &str) -> &'static Shipped {
    SHIPPED
        .iter()
        .find(|row| row.0 == id)
        .unwrap_or(&SHIPPED[SHIPPED.len() - 1])
}

fn read(id: &str, value: &Value) -> Result<Stored, String> {
    read_after(id, value, &[])
}

/// `before`: models that the row had already. They are not judged again.
fn read_after(id: &str, value: &Value, before: &[Model]) -> Result<Stored, String> {
    let bad = |why: String| format!("{ROW_PREFIX}{id}: {why}");
    // Serde would also read a plain list.
    if !value.is_object() {
        return Err(bad("expected models, prefer and avoid".into()));
    }
    let mut row = Stored::deserialize(value).map_err(|e| bad(e.to_string()))?;
    if row.models.len() > MODELS_MAX {
        return Err(bad(format!("at most {MODELS_MAX} models")));
    }
    for (at, model) in row.models.iter().enumerate() {
        let name = &model.model;
        if !["claude", "codex", ANTIGRAVITY].contains(&model.agent.as_str())
            || !(1..=100).contains(&name.len())
            || name.chars().any(char::is_control)
        {
            return Err(bad("unknown agent or model".into()));
        }
        if row.models[..at].contains(model) {
            return Err(bad(format!("{} is there twice", model.key())));
        }
        let judged = STRONG_ROWS.contains(&id) && !before.contains(model);
        if judged && !strong(&model.agent, Some(name)) {
            return Err(bad(format!("{name} is not strong enough for this work")));
        }
    }
    row.models.retain(|model| !row.avoid.contains(&model.key()));
    if row.models.is_empty() {
        return Err(bad("no model is left".into()));
    }
    if let Some(first) = &row.prefer {
        let at = (row.models.iter())
            .position(|model| model.key() == *first)
            .ok_or_else(|| bad(format!("{first} is not one of its models")))?;
        row.models[..=at].rotate_right(1);
    }
    Ok(row)
}

/// The row of a seat. `verdict`: the seat reviews. `protected`: the change touches a path of `review_paths`. The kind
/// `other` was named, so its review has a row; only the review of a task without a kind goes on without one.
pub fn row_id(work: &str, verdict: bool, protected: bool) -> &'static str {
    match verdict {
        true if protected || work.starts_with("security") => "security_review",
        true => "review",
        false => shipped(work).0,
    }
}

/// The row as it counts now. An error names the row: its work waits, and no other row takes its place.
pub fn row(features: &Features, id: &str) -> Result<Row, String> {
    let id = shipped(id).0;
    let changed = features
        .get(&format!("{ROW_PREFIX}{id}"))
        .filter(|value| !value.is_null());
    let mut row = as_shipped(id);
    if let Some(value) = changed {
        let stored = read(id, value)?;
        (row.models, row.avoid, row.changed) = (stored.models, stored.avoid, true);
    }
    Ok(row)
}

fn as_shipped(id: &str) -> Row {
    let (id, models, efforts, fallback) = *shipped(id);
    let model = |(agent, model): &Named| Model {
        agent: (*agent).into(),
        model: (*model).into(),
    };
    Row {
        id,
        models: models.iter().map(model).collect(),
        avoid: vec![],
        efforts,
        fallback,
        changed: false,
    }
}

/// What ordinary work falls back to. Always as shipped: a weaker default of the user must not take its place.
pub(crate) fn order() -> Row {
    as_shipped("other")
}

/// A value that cannot be read counts as absent: it never gives other models than the levels.
pub fn work_default(features: &Features) -> WorkDefault {
    match features.get(DEFAULT_KEY) {
        Some(Value::String(word)) if word == "order" => WorkDefault::Order,
        Some(own) if own.is_object() && readable_levels(own) => WorkDefault::Own,
        _ => WorkDefault::Levels,
    }
}

/// The level cells for work without a kind: `team.levels` with the user's own cells of `team.work_default` over them.
pub fn level_table(features: &Features) -> Option<Value> {
    let levels = features.get(LEVELS_KEY).cloned();
    if work_default(features) != WorkDefault::Own {
        return levels;
    }
    let mut all = levels.filter(readable_levels).unwrap_or_else(|| json!({}));
    for (agent, cells) in features.get(DEFAULT_KEY)?.as_object()? {
        for (level, cell) in cells.as_object()? {
            all[agent.as_str()][level.as_str()] = cell.clone();
        }
    }
    Some(all)
}

/// The newest listed model of a family; a full name stands for itself. None: the agent does not list it.
pub fn resolve(model: &str, listed: &[String]) -> Option<String> {
    let version = |slug: &str| -> Vec<u32> {
        let parts = slug.split(['-', '.']);
        parts.filter_map(|part| part.parse().ok()).collect()
    };
    listed
        .iter()
        .filter(|slug| named(model, slug))
        .max_by_key(|slug| version(slug))
        .cloned()
}

/// The check of a save over what is `stored` now. A rule can become stricter after a row was stored, and one old row must
/// not block all other settings. The use of a row judges every model of it.
pub(crate) fn check_save(key: &str, value: &Value, stored: Option<&Value>) -> Result<(), String> {
    let id = key.strip_prefix(ROW_PREFIX);
    if id.is_some() && stored == Some(value) {
        return Ok(());
    }
    let known = id.filter(|id| SHIPPED.iter().any(|row| row.0 == *id));
    let (Some(id), Some(stored), false) = (known, stored, value.is_null()) else {
        return super::check_feature(key, value);
    };
    let before = Stored::deserialize(stored).map_or(vec![], |row| row.models);
    read_after(id, value, &before).map(drop)
}

/// The check before Settings writes a row or the default. The cells of an own default are checked as `team.levels` is.
pub(crate) fn check(key: &str, value: &Value) -> Result<(), String> {
    if key == DEFAULT_KEY && *value != "order" && !(value.is_object() && readable_levels(value)) {
        return Err(format!("{DEFAULT_KEY}: expected \"order\" or level cells"));
    }
    let Some(id) = key.strip_prefix(ROW_PREFIX) else {
        return Ok(());
    };
    if !SHIPPED.iter().any(|row| row.0 == id) {
        return Err(format!("no kind of work {id:?} in the model table"));
    }
    read(id, value).map(drop)
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::{OnHere, on_here};
