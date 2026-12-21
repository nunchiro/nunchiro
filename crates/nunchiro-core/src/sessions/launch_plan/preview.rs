//! Gather one quota snapshot for routing and read-only staffing previews.
use super::{
    Level, Place, Request, RouteDecision, RouteRefusal, Sessions, Style, Supply, Value, boost,
    decide, facts, in_flight, level_rule, pace,
};

pub(super) fn with_boost(boost: Option<String>, mut preview: Value) -> Value {
    if let Some(line) = boost {
        preview["boost"] = Value::String(line);
    }
    preview
}

pub(super) fn decide_pace(
    s: &Sessions,
    req: &Request,
    place: &Place,
    world: &Supply,
    now: u64,
    owner_move: bool,
    record: bool,
) -> (
    Result<RouteDecision, RouteRefusal>,
    pace::PaceSummary,
    Option<String>,
) {
    let flight = in_flight(s, req.prior);
    let learn = facts::pace_learn(&s.settings.features);
    let (h, list) = crate::usage::history::load_forecasts(
        &s.home,
        &world.pools,
        &flight,
        now,
        learn,
        req.role.coordinates,
        record,
    );
    let res = decide(s, req, place, world, (&flight, &list), now, owner_move);
    let win = res.as_ref().ok().map(|d| &d.stamp.pool);
    let summary = pace::summarize_pace(&h.pools, &list, win, learn);
    let style = facts::style(&s.settings.features);
    let boost = (!record && style == Style::QualityBoost).then(|| {
        let roles = crate::roles::Roles::open(&s.home);
        let level = level_rule(s, req).0;
        // Route each extra role against the same snapshot, including its own pins,
        // authority, review floor and cross-maker restrictions. No reservations.
        let route = |name, writes| {
            let role = roles.preview(name).ok()?;
            if role.coordinates || role.writes != writes || role.verdict == writes {
                return None;
            }
            let extra = Request {
                role: &role,
                level: Some(level.max(role.level.unwrap_or(Level::Light))),
                folder: req.folder.clone(),
                effort: None,
                account: None,
                ..*req
            };
            decide(s, &extra, place, world, (&flight, &list), now, false).ok()
        };
        let primary = res.as_ref().ok();
        let builder = (!req.role.writes && primary.is_some())
            .then(|| route("Builder", true))
            .flatten();
        let builders = if req.role.writes {
            primary
        } else {
            builder.as_ref()
        };
        let reviewer = route("Reviewer", false);
        let task = boost::BoostTask {
            tags: &req.role.tags,
            kind: req.task.kind.as_deref(),
            level,
            stall_rounds: req
                .task
                .stall
                .as_ref()
                .map_or(0, |stall| stall.quiet.max(stall.same)),
        };
        boost::plan_boost(
            style,
            task,
            builders.map_or(&[], |d| d.ranked.as_slice()),
            reviewer.as_ref().map_or(&[], |d| d.ranked.as_slice()),
            &world.pools,
            &list,
        )
        .summary()
    });
    (res, summary, boost)
}
