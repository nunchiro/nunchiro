//! What the model table says for one start: the row of its work, and what comes after the row when none of its models
//! can work. `staffing::choose` stays the one that judges and ranks.
use super::{
    Ask, Facts, Level, ModelFacts, Place, Request, RouteDecision, RouteRefusal, Sessions, Task,
    Value, choose,
};
use crate::staffing::choose::{Table, choose_from};
use crate::staffing::rows::{self, Fallback, Row, WorkDefault};
use std::collections::BTreeMap;

/// None: the table is off, or the task has no kind.
pub(crate) fn row_of(task: &Task, verdict: bool, protected: bool) -> Option<&'static str> {
    let work = task.work.as_ref().filter(|_| rows::table_on())?;
    Some(rows::row_id(&work.row, verdict, protected))
}

/// Only another maker than the builder's may hold this seat. The project's switch does not count for security.
pub(super) fn other_maker(task: &Task, place: &Place, verdict: bool, protected: bool) -> bool {
    verdict && (place.reviewer_family || row_of(task, true, protected) == Some("security_review"))
}

/// Whether the change touches a protected path, where that decides the row. It reads git: never under a lock.
pub(super) fn protected(task: &Task, place: &Place, verdict: bool) -> bool {
    verdict
        && row_of(task, true, false) == Some("review")
        && crate::ledger::work::touches_protected(task, place)
}

/// The level cells for work without a row.
pub(super) fn cells(s: &Sessions, agent: &str) -> Vec<ModelFacts> {
    let features = &s.settings.features;
    let own = rows::table_on()
        .then(|| rows::level_table(features))
        .flatten();
    let table = own.as_ref().or(features.get(crate::team::LEVELS_KEY));
    [Level::Light, Level::Standard, Level::Deep]
        .into_iter()
        .map(|level| {
            let pick = crate::team::level_pick(table, agent, level);
            ModelFacts {
                level: Some(level),
                model: pick.model,
                effort: pick.effort,
            }
        })
        .collect()
}

fn unreadable(why: String) -> RouteRefusal {
    RouteRefusal {
        code: "row_unreadable",
        message: format!(
            "The models for this work cannot be read ({why}). Choose them again in Settings > Staffing."
        ),
        retry_at_ms: None,
        rejected: vec![],
    }
}

/// The row for work without a kind. None: the level cells.
fn default_row(features: &BTreeMap<String, Value>) -> Result<Option<Row>, RouteRefusal> {
    match rows::work_default(features) {
        WorkDefault::Order => rows::row(features, "other").map(Some).map_err(unreadable),
        WorkDefault::Levels | WorkDefault::Own => Ok(None),
    }
}

pub(super) fn route(
    s: &Sessions,
    req: &Request,
    ask: &Ask,
    facts: &Facts,
) -> Result<RouteDecision, RouteRefusal> {
    if !rows::table_on() {
        return choose(ask, facts);
    }
    let features = &s.settings.features;
    let codex: Vec<String> = (crate::agent_models::codex().into_iter())
        .map(|model| model.value)
        .collect();
    let by = |row: Option<&Row>, avoid: &[String], plan_only| {
        let codex = &codex;
        choose_from(
            ask,
            facts,
            &Table {
                row,
                avoid,
                codex,
                plan_only,
            },
        )
    };
    let id = row_of(req.task, ask.role.verdict, req.protected).filter(|id| *id != "other");
    let Some(id) = id else {
        let row = default_row(features)?;
        let avoid = row.as_ref().map_or(&[][..], |row| &row.avoid);
        return by(row.as_ref(), avoid, false);
    };
    let row = rows::row(features, id).map_err(unreadable)?;
    let said = |mut d: RouteDecision, why: String| {
        d.stamp.why = format!("{why} · {}", d.stamp.why);
        d
    };
    let first = match by(Some(&row), &row.avoid, true) {
        Err(refused) if !row.waits() => refused,
        done => return done.map(|d| said(d, format!("Work: {id}"))),
    };
    let next = match row.fallback {
        Fallback::Default => default_row(features)?,
        Fallback::Order | Fallback::Waits => Some(rows::order()),
    };
    let after = match by(next.as_ref(), &row.avoid, false) {
        Ok(d) => {
            let name = match (row.fallback, &d.stamp.model) {
                (Fallback::Order, Some(model)) => model.clone(),
                _ => "Your default".into(),
            };
            let why = format!("{name}, because no model for {id} can work now");
            return Ok(said(d, why));
        }
        Err(refused) => refused,
    };
    // The work can go on when the first of all these models has room again.
    let (mut out, other) = match (first.retry_at_ms, after.retry_at_ms) {
        (Some(at), Some(later)) if at <= later => (first, after),
        (Some(_), None) => (first, after),
        _ => (after, first),
    };
    out.rejected.extend(other.rejected);
    Err(out)
}
