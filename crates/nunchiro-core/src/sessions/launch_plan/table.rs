//! What the model table says for one start: the row of its work, and what comes after the row when none of its models
//! can work. `staffing::choose` stays the one that judges and ranks.
use super::{
    Ask, Facts, Launch, Ledger, Level, ModelFacts, Place, Registry, Request, RouteDecision,
    RouteRefusal, Sessions, Task, Value, choose,
};
use crate::api::{AgentKind, Session};
use crate::ledger::Seat;
use crate::roles::Role;
use crate::staffing::choose::{Table, choose_from};
use crate::staffing::rows::{self, Fallback, Row, WorkDefault};
use nunchiro_vocab::{RouteRule, RouteStamp};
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

/// The bot of the seat that a replacement continues. The choice prefers a seat without a bot, and the conversation would
/// lose its bot without a word. Only a replacement has the seat that it follows as its key.
fn worn(s: &Sessions, req: &Request) -> Option<String> {
    let old = req.prior.filter(|old| *old == req.key)?;
    s.entries.get(old)?.meta.skill_seat.as_ref()?.hat.clone()
}

/// Chooses for a new seat, or for the one that goes on with the bot of the seat before it.
pub(super) fn route(
    s: &Sessions,
    req: &Request,
    ask: &Ask,
    facts: &Facts,
) -> Result<RouteDecision, RouteRefusal> {
    let Some(bot) = worn(s, req) else {
        return route_as(s, req, ask, facts);
    };
    let named = |mut refused: RouteRefusal| {
        refused.message = format!(
            "{} This session works as the bot {} and does not go on without it.",
            refused.message,
            bot_name(&s.home, &bot)
        );
        refused
    };
    bot_fits(s, req, ask, facts, &bot).map_err(named)?;
    let mut asked = ask.asked.clone();
    asked.pin.bot = Some(bot.clone());
    let ask = Ask {
        asked: &asked,
        ..*ask
    };
    route_as(s, req, &ask, facts).map_err(named)
}

/// A kept bot is who the seat is, and nobody asked for its model: on work that waits, this model must be in the row too.
/// Only a model that the user named for this seat can be another one.
fn bot_fits(
    s: &Sessions,
    req: &Request,
    ask: &Ask,
    facts: &Facts,
    bot: &str,
) -> Result<(), RouteRefusal> {
    let row = row_of(req.task, ask.role.verdict, req.protected).filter(|id| rows::waits(id));
    let bot = facts.bots.iter().find(|mate| mate.id == bot);
    let (Some(id), Some(bot)) = (row, bot) else {
        return Ok(());
    };
    let Some((model, _)) = &bot.pinned else {
        return Ok(());
    };
    let row = rows::row(&s.settings.features, id).map_err(unreadable)?;
    if row.has(bot.harness.as_str(), model) || ask.role.model.as_ref() == Some(model) {
        return Ok(());
    }
    Err(RouteRefusal {
        code: "no_candidate",
        message: format!("The models for {id} do not include {model}, the model of this bot."),
        retry_at_ms: None,
        rejected: vec![],
    })
}

fn bot_name(home: &std::path::Path, bot: &str) -> String {
    let team = crate::team::Team::open(home).list().unwrap_or_default();
    (team.into_iter().find(|mate| mate.id == bot)).map_or(bot.into(), |mate| mate.name)
}

/// The rights, the notes or the skills of the bot can change after a launch was prepared. The start reads them again,
/// but at that time the seat that it replaces has stopped already.
pub(in crate::sessions) fn bot_still(launch: &Launch) -> Result<(), String> {
    let Some(hat) = &launch.hat else {
        return Ok(());
    };
    super::verify_scope(launch).map_err(|why| {
        let name = bot_name(&launch.home, &hat.bot);
        format!("{why}: the bot {name} changed after it was chosen. Nothing was stopped.")
    })
}

/// Chooses, and notes in the stamp what the choice was made for: `same_work` and `path_still` compare it later.
fn route_as(
    s: &Sessions,
    req: &Request,
    ask: &Ask,
    facts: &Facts,
) -> Result<RouteDecision, RouteRefusal> {
    if !rows::table_on() {
        return choose(ask, facts);
    }
    let row = row_of(req.task, ask.role.verdict, req.protected);
    let mut d = by_row(s, row, ask, facts)?;
    d.stamp.work = req.task.work.as_ref().map(|work| work.row.clone());
    // Without a kind the order of `other` can decide too. A replacement takes the model only from a named row.
    let order = rows::work_default(&s.settings.features) == WorkDefault::Order;
    d.stamp.row = row.or(order.then_some("other")).map(String::from);
    d.stamp.protected = row.filter(|_| ask.role.verdict).map(|_| req.protected);
    Ok(d)
}

fn by_row(
    s: &Sessions,
    row: Option<&'static str>,
    ask: &Ask,
    facts: &Facts,
) -> Result<RouteDecision, RouteRefusal> {
    let features = &s.settings.features;
    let codex: Vec<String> = (crate::agent_models::codex().into_iter())
        .map(|model| model.value)
        .collect();
    let antigravity: Vec<String> = (crate::acp::reported(&s.home, "antigravity").0.into_iter())
        .map(|model| model.value)
        .collect();
    let by = |row: Option<&Row>, avoid: &[String], plan_only| {
        let (codex, antigravity) = (&codex, &antigravity);
        choose_from(
            ask,
            facts,
            &Table {
                row,
                avoid,
                codex,
                antigravity,
                plan_only,
            },
        )
    };
    let Some(id) = row.filter(|id| *id != "other") else {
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

/// The agent that a start names for `model`, when one offers it by this name.
pub fn agent_of_model(model: &str) -> Option<&'static str> {
    let offers = |kind| super::super::check_model(kind, Some(model), None).is_ok();
    let agents = [("claude", AgentKind::Claude), ("codex", AgentKind::Codex)];
    agents.into_iter().find(|a| offers(a.1)).map(|a| a.0)
}

/// Writes the caller's own name and worktree into the start that `plan` reserved: `take` accepts only that exact start.
pub(crate) fn own_seat(
    registry: &Registry,
    staffed: crate::api::Reply,
    own: &crate::ledger::OwnSeat,
) -> crate::api::Response {
    let crate::api::Reply::Staff {
        receipt: Some(receipt),
        ..
    } = &staffed
    else {
        return Ok(staffed);
    };
    let mut s = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let pending = (s.worker_slots.pending.get_mut(receipt)).ok_or("operation not granted")?;
    let mut start: crate::api::StartSession =
        serde_json::from_value(pending.start.clone()).map_err(|e| e.to_string())?;
    start.label.clone_from(&own.name);
    start.worktree = own.worktree;
    pending.start = serde_json::to_value(start).map_err(|e| e.to_string())?;
    super::reply(pending, receipt)
}

const CHANGED: &str = "work_changed: the kind of work, or whether it touches a protected path, changed after the model was chosen. Start it again.";

/// The model was chosen for the kind that the task has now. Another kind with the same row counts as a change too.
pub(super) fn same_work(stamp: &RouteStamp, task: &Task) -> bool {
    !rows::table_on() || stamp.work.as_ref() == task.work.as_ref().map(|work| &work.row)
}

/// The model and the thinking level that a seat keeps on another account. Nobody asks for them again, so on work that
/// waits the row decides, except for the model that the user wrote into the role.
pub(super) fn carry_on(
    task: &Task,
    seat: &Seat,
    meta: &Session,
    asked: Option<&str>,
    protected: bool,
    role: &mut Role,
) {
    let row = row_of(task, seat.counts_as_verdict(), protected);
    let of_role = meta.model.is_some() && role.kind == meta.kind && role.model == meta.model;
    let kept = of_role || !row.is_some_and(rows::waits);
    role.model = (asked.map(String::from)).or_else(|| meta.model.clone().filter(|_| kept));
    role.effort = (meta.effort.clone()).filter(|_| kept || asked.is_some());
    // The conversation goes on with this model or not at all: a bot with another one must not win.
    if rows::table_on() && role.model.is_some() {
        role.route = RouteRule::Pinned;
    }
}

/// The task of a routed launch as it is stored now. None: the table is off, or nobody routed this launch.
fn stored(launch: &Launch) -> Result<Option<(&RouteStamp, Ledger, Task)>, String> {
    let Some(r) = launch.routing.as_ref().filter(|_| rows::table_on()) else {
        return Ok(None);
    };
    let ledger = Ledger::open(&launch.home);
    let task = ledger.list()?.into_iter().find(|t| t.id == r.plan.task);
    let task = task.ok_or("operation not granted")?;
    Ok(Some((&r.plan.stamp, ledger, task)))
}

/// Before a seat starts, and before a replacement stops the running one. Never after that stop: the task would lose
/// its seat, so a kind that changes in that moment counts for the next seat.
pub(in crate::sessions) fn kind_still(launch: &Launch) -> Result<(), String> {
    let Some((stamp, ledger, task)) = stored(launch)? else {
        return Ok(());
    };
    // Under a lock, so from the record alone: `path_still` reads git before it.
    let seen = stamp.protected == Some(false)
        && row_of(&task, true, false) == Some("review")
        && seen_protected(&task)
        && !ledger.try_place(&task.place)?.review_paths.is_empty();
    if seen || !same_work(stamp, &task) {
        return Err(CHANGED.into());
    }
    Ok(())
}

/// The same for the path result of a review. It reads git, so it runs outside every lock: where a launch is prepared,
/// and again before a replacement takes the lock that stops the running seat.
pub(super) fn path_still(launch: &Launch) -> Result<(), String> {
    let Some((stamp, ledger, task)) = stored(launch)? else {
        return Ok(());
    };
    match stamp.protected {
        Some(was) if protected(&task, &ledger.try_place(&task.place)?, true) != was => {
            Err(CHANGED.into())
        }
        _ => Ok(()),
    }
}

/// The registry lock, with a path result that is at most a second old. Git runs only outside the lock, so after a long
/// wait the path is read again. When the lock stays this busy, nothing is stopped.
pub(in crate::sessions) fn lock_with_path<'a>(
    registry: &'a Registry,
    launch: &Launch,
) -> Result<std::sync::MutexGuard<'a, Sessions>, String> {
    let checked = rows::table_on()
        && (launch.routing.as_ref()).is_some_and(|r| r.plan.stamp.protected.is_some());
    for _ in 0..3 {
        path_still(launch)?;
        let read = std::time::Instant::now();
        #[cfg(test)]
        crate::sessions::test_hooks::PATH_READ.with_borrow_mut(|hook| {
            if let Some(hook) = hook {
                hook();
            }
        });
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        if !checked || read.elapsed() < std::time::Duration::from_secs(1) {
            return Ok(sessions);
        }
    }
    Err("seat changed before failover could commit; retry".into())
}

/// The path result for the running seat `id`. It reads git: ask before the registry lock.
pub(in crate::sessions) fn protected_seat(registry: &Registry, id: &str) -> Result<bool, String> {
    if !rows::table_on() {
        return Ok(false);
    }
    let home = (registry
        .lock()
        .map_err(|_| "session registry unavailable")?)
    .home
    .clone();
    let ledger = Ledger::open(&home);
    let Some(task) = ledger.of_seat(id).filter(|t| t.closed.is_none()) else {
        return Ok(false);
    };
    let verdict = (task.seats.iter()).any(|s| s.session == id && s.counts_as_verdict());
    Ok(protected(&task, &ledger.try_place(&task.place)?, verdict))
}

/// The row of this seat, when its work waits for the models of the row and `model` is none of them, or not known.
fn outside(
    s: &Sessions,
    task: &Task,
    seat: &Seat,
    model: Option<&str>,
    protected: bool,
) -> Result<Option<&'static str>, String> {
    let (Some(id), Some(entry)) = (
        row_of(task, seat.counts_as_verdict(), protected),
        s.entries.get(&seat.session),
    ) else {
        return Ok(None);
    };
    let row = rows::row(&s.settings.features, id).map_err(|why| unreadable(why).message)?;
    let agent = crate::team::agent_key(entry.meta.kind, entry.meta.acp_agent.as_deref());
    let inside = model.is_some_and(|model| row.has(&agent, model));
    Ok((row.waits() && !inside).then_some(id))
}

/// Work that waits for its own models does not go on with another one, except when the user chooses it.
pub(in crate::sessions) fn model_allowed(
    s: &Sessions,
    task: Option<&Task>,
    id: &str,
    model: &str,
    protected: bool,
) -> Result<(), String> {
    let seat = task.and_then(|t| Some((t, t.seats.iter().find(|seat| seat.session == id)?)));
    let Some((task, seat)) = seat else {
        return Ok(());
    };
    match outside(s, task, seat, Some(model), protected)? {
        Some(row) => Err(format!(
            "model_outside_row: {model} is not one of the models for {row} work. Only the user can choose it."
        )),
        None => Ok(()),
    }
}

fn seen_protected(task: &Task) -> bool {
    (task.protected_seen.as_ref()).is_some_and(|seen| !seen.files.is_empty())
}

/// The path result that is on record, without git.
pub(super) fn path_on_record(task: &Task, seat: &Seat) -> bool {
    seen_protected(task) || (seat.route.as_ref()).is_some_and(|route| route.protected == Some(true))
}

/// One line for the task. A Lead that starts a seat itself, or gives the task a running one, goes around the row.
pub(crate) fn off_row(s: &Sessions, task: &Task) -> Option<String> {
    task.seats.iter().find_map(|seat| {
        let meta = &s.entries.get(&seat.session)?.meta;
        if !s.seat_now(&seat.session).live {
            return None;
        }
        let model = meta.model.as_deref();
        let row = outside(s, task, seat, model, path_on_record(task, seat)).ok()??;
        let (name, model) = (&seat.name, model.unwrap_or("a model that is not known"));
        Some(format!(
            "{name} runs {model}, which is not one of the models for {row} work"
        ))
    })
}
