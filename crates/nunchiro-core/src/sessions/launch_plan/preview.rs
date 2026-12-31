//! Gather one quota snapshot for routing and read-only staffing previews.
use super::{
    AgentKind, Ledger, Level, Path, Place, Rejected, Request, RouteDecision, RouteRefusal,
    Sessions, Style, Supply, Task, Value, boost, decide, facts, in_flight, json, level_rule,
    load_rows, pace, pools, supply,
};

pub(super) fn with_boost(boost: Option<String>, mut preview: Value) -> Value {
    if let Some(line) = boost {
        preview["boost"] = Value::String(line);
    }
    preview
}

/// The project can name an account that is off for Auto. No start takes it, so a preview refuses it with the same words.
/// A start checks this itself, after the thinking level.
fn startable(
    req: &Request,
    world: &Supply,
    mut d: RouteDecision,
) -> Result<RouteDecision, RouteRefusal> {
    let auto = (world.pools.iter()).any(|pool| pool.id == d.stamp.pool && pool.auto);
    if auto || req.role.kind == AgentKind::Acp {
        return Ok(d);
    }
    d.rejected.extend(d.ranked.into_iter().map(|c| Rejected {
        effort: c.effort,
        cand: c.key,
        codes: vec!["not_auto".into()],
    }));
    Err(RouteRefusal {
        code: "not_auto",
        message: "operation not granted".into(),
        retry_at_ms: None,
        rejected: d.rejected,
    })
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
    let mut res = decide(s, req, place, world, (&flight, &list), now, owner_move);
    if !record {
        res = res.and_then(|d| startable(req, world, d));
    }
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

/// A preview uses the ordinary chooser without taking a slot or reserving a spend lease.
pub(crate) fn simulate(s: &Sessions, project: &Path) -> Result<Value, String> {
    let team = crate::team::Team::open(&s.home);
    let home = team.home();
    let project = if project.as_os_str().is_empty() {
        home.as_path()
    } else {
        project
    };
    let lead = if project == home {
        team.lead_of(None).map(|mate| mate.id)
    } else {
        crate::ledger::live_project_leader(s, &team, project)
    };
    let caller = lead.as_deref().and_then(|id| s.legacy_role_seat(id));
    let now = crate::queue::now_ms();
    let task: Task = serde_json::from_value(json!({
        "id": "preview", "title": "Preview", "place": project, "lead": lead,
        "created": now, "updated": now,
    }))
    .map_err(|_| "operation not granted")?;
    let mut role = crate::roles::Roles::open(&s.home).preview("Builder")?;
    let place = Ledger::open(&s.home).try_place(project)?;
    let pin = crate::ledger::project_pin(&place, &mut role);
    let req = Request {
        task: &task,
        role: &role,
        folder: None,
        caller: caller.as_deref(),
        prior: None,
        level: None,
        effort: None,
        account: None,
        pin,
        protected: false,
        key: "",
    };
    let world = supply(s, project, &load_rows(&s.home)?, now);
    let flight = in_flight(s, None);
    let pools = world
        .pools
        .iter()
        .map(|pool| {
            json!({
                "pool": pool.id,
                "freshness": pools::headroom(&pool.windows).freshness,
                "running": flight.count(&pool.id, pool.fingerprint.as_deref()),
            })
        })
        .collect::<Vec<_>>();
    let (res, pace, boost) = decide_pace(s, &req, &place, &world, now, false, false);
    let preview = match res {
        Ok(choice) => json!({"winner":choice.stamp,"pools":pools,"pace":pace}),
        Err(e) => json!({"winner":null,"code":e.code,"pools":pools,"pace":pace}),
    };
    Ok(with_boost(boost, preview))
}
