//! Core-owned routing. Only an exact local start can take the reservation prepared for it.
use super::{Launch, Sessions, account_use::AccountPermit, role_skills::carry};
use crate::{
    accounts::{self, Agent, SignedIn, billing},
    api::{AgentKind, Reply, Session, StartSession},
    ledger::{Ledger, Place, Task},
    machines::{
        admission::SLOT_LEASE,
        place::{Candidate, MachineRef},
    },
    staffing::*,
    team::{Level, bot_skills::with_moved_names},
    usage::pools,
};
use nunchiro_safety::authority::{Authority, Need};
use nunchiro_vocab::{Billing, Harness, Maker, PoolId};
use nunchiro_wire::LocalSkillSource;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};
pub(super) mod metered;
mod preview;
pub(super) use preview::admit_existing;
mod table;
use crate::providers::openrouter::meter;
pub(crate) use preview::simulate;
pub use table::agent_of_model;
pub(super) use table::{bot_still, kind_still, lock_with_path, model_allowed, protected_seat};
pub(crate) use table::{off_row, own_seat};
use {preview::decide_pace, table::other_maker, table::path_on_record};
#[cfg(test)]
pub(crate) mod tests;

fn observe(
    h: &Harness,
    p: &PoolId,
    expected: Option<&str>,
    actual: Option<&str>,
    strict: bool,
) -> Result<Maker, String> {
    let maker = maker_of(h, actual, p, None);
    if strict && (maker.is_unknown() || expected.is_some() && expected != actual) {
        return Err(
            "staffing_model_conflict: the running model does not match the staffed seat".into(),
        );
    }
    Ok(maker)
}

pub(super) fn wait_quota(ledger: &Ledger, task: &Task, to: &str, retry: u64) -> Result<(), String> {
    use crate::ledger::{OwedWake, Wait, WaitOn};
    ledger.change_task_with_wakes(&task.id, |t, owed| {
        let id = format!("quota-{}", t.id);
        if t.closed.is_some() || t.wait.as_ref().is_some_and(|w| w.by != "quota") {
            return Ok(false);
        }
        if t.wait
            .as_ref()
            .is_some_and(|w| w.on == WaitOn::Until(retry))
            && owed
                .iter()
                .any(|w| w.id == id && w.at == retry && w.to == to)
        {
            return Ok(false);
        }
        t.set_wait(Wait::new(
            WaitOn::Until(retry),
            "Waiting for quota",
            "quota",
            crate::queue::now_ms(),
        )?)?;
        owed.retain(|w| w.id != id);
        owed.push(OwedWake {
            id,
            to: to.into(),
            line: format!("Task {} can retry staffing after the quota window.", t.id),
            at: retry,
        });
        Ok(true)
    })?;
    Ok(())
}

fn kind(agent: Agent) -> AgentKind {
    match agent {
        Agent::Claude => AgentKind::Claude,
        Agent::Codex => AgentKind::Codex,
    }
}
fn identity(agent: Agent, config: Option<&Path>) -> PoolId {
    billing::pool_id(
        agent,
        config
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or(accounts::OWN),
    )
}
pub(super) fn session_pool(meta: &Session) -> Option<PoolId> {
    if let Some(route) = meta
        .route
        .as_ref()
        .filter(|r| r.pool.as_str() == meter::POOL)
    {
        return Some(route.pool.clone());
    }
    Some(identity(
        accounts::agent_of(meta.kind)?,
        meta.config_dir.as_deref(),
    ))
}
fn fingerprint(pool: &PoolId) -> Option<String> {
    let (h, id) = pool.as_str().split_once(':')?;
    accounts::fingerprint(
        match h {
            "claude" => Agent::Claude,
            "codex" => Agent::Codex,
            _ => return None,
        },
        id,
    )
}
fn load_rows(home: &Path) -> Result<Vec<crate::usage::Row>, String> {
    let Reply::AccountUsage { rows, .. } = crate::usage::reply(home, true, false, true)? else {
        return Err("operation not granted".into());
    };
    Ok(rows)
}
// Snapshot just the live account paths. Reading rollout files must not hold the registry lock.
pub(super) fn current_rows(registry: &Registry) -> Result<Vec<crate::usage::Row>, String> {
    rows_for_staffing(registry, false)
}

pub(crate) fn rows_for_staffing(
    registry: &Registry,
    refresh: bool,
) -> Result<Vec<crate::usage::Row>, String> {
    let (home, folders, overflow) = {
        let s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let live = s
            .entries
            .values()
            .filter(|e| e.agent_live())
            .filter_map(|e| pools::SeatRow::of(&e.meta))
            .collect::<Vec<_>>();
        (
            s.home.clone(),
            pools::seat_folders(&s.home, &live),
            refresh && facts::overflow(&s.settings.features).is_some(),
        )
    };
    // Keep the provider request outside the registry lock and previews read-only.
    if overflow {
        crate::providers::openrouter::refresh_credits_single_flight(&home, false);
    }
    let mut rows = load_rows(&home)?;
    // A core that just started has no sign-in answer yet. Ask before the chooser reads them, with no lock held.
    let unanswered: Vec<_> = rows.iter().map(|r| (r.agent, r.id.clone())).collect();
    accounts::check_unknown(&home, &unanswered);
    let limits = pools::seat_limits(&folders, (crate::queue::now_ms() / 1000) as i64);
    pools::with_seat_limits(&mut rows, &limits);
    Ok(rows)
}
struct Supply {
    overflow: Option<OverflowFacts>,
    pools: Vec<PoolFacts>,
    harnesses: Vec<HarnessFacts>,
    labels: std::collections::BTreeMap<PoolId, Option<String>>,
}
// ACP reports models, not a verified subscription. Show the candidate and its actual level
// even when the billing proof needed by automatic staffing is missing.
fn include_acp(s: &Sessions, req: &Request, world: &mut Supply) {
    if req.role.kind != AgentKind::Acp {
        return;
    }
    let h = RoleFacts::of(req.role).harness;
    let models = table::cells(s, h.as_str());
    if let Some(existing) = world.harnesses.iter_mut().find(|x| x.harness == h) {
        existing.models = models;
    } else {
        world.harnesses.push(HarnessFacts {
            harness: h.clone(),
            models,
            folder_trusted: true,
            isolation_proved: false,
            declared_maker: None,
        });
    }
    let id = PoolId(h.0.clone());
    world.pools.push(PoolFacts {
        folder_trusted: true,
        id,
        harnesses: vec![h],
        billing: Billing::Unknown,
        signed_in: SignedIn::Unknown,
        windows: vec![],
        fingerprint: None,
        auto: false,
        overage: billing::Overage::Unknown,
    });
}
fn supply(s: &Sessions, folder: &Path, rows: &[crate::usage::Row], now: u64) -> Supply {
    let features = &s.settings.features;
    let mut out = Supply {
        overflow: facts::overflow(features)
            .map(|config| s.worker_slots.overflow.facts(&s.home, config)),
        pools: vec![],
        harnesses: vec![],
        labels: Default::default(),
    };
    for agent in [Agent::Claude, Agent::Codex] {
        let name = accounts::agent_name(agent);
        let harness = Harness(name.into());
        let models = table::cells(s, name);
        out.harnesses.push(HarnessFacts {
            harness: harness.clone(),
            models,
            folder_trusted: true,
            isolation_proved: false,
            declared_maker: None,
        });
        for row in rows.iter().filter(|r| r.agent == agent) {
            let id = billing::pool_id(agent, &row.id);
            let (config, label) = if row.id == accounts::OWN {
                (accounts::config_home(kind(agent), None), None)
            } else {
                let Ok((dir, label)) = accounts::by_id(&s.home, agent, &row.id) else {
                    continue;
                };
                (Some(dir), Some(label))
            };
            let bill = billing::of(features, agent, &row.id, config.as_deref(), Some(folder));
            let signed_in = match billing::sign_in_of(agent, &row.id) {
                billing::SignIn::Subscription | billing::SignIn::ApiKey => SignedIn::Yes,
                billing::SignIn::Unknown => SignedIn::Unknown,
            };
            let auto = billing::auto_pools(features, &|_| {
                bill == Billing::Plan && signed_in == SignedIn::Yes
            })
            .contains(&id);
            let windows = pools::row_windows(
                row,
                pools::Seen {
                    now: (now / 1000) as i64,
                    last_start: None,
                },
            );
            // "Your own" is no folder here: Claude then reads `.claude.json` in the user's home, not in `.claude`.
            let named = config.as_deref().filter(|_| row.id != accounts::OWN);
            let trusted = crate::folder_trust::trusts(agent, folder, named);
            out.labels.insert(id.clone(), label);
            out.pools.push(PoolFacts {
                fingerprint: fingerprint(&id),
                id,
                harnesses: vec![harness.clone()],
                billing: bill,
                signed_in,
                auto,
                windows,
                overage: billing::Overage::Unknown,
                folder_trusted: trusted,
            });
        }
    }
    metered::include(&mut out, &s.home);
    out
}
fn in_flight(s: &Sessions, replacing: Option<&str>) -> InFlight {
    let live: Vec<_> = s
        .entries
        .values()
        .filter(|e| replacing != Some(&e.meta.id) && s.agent_running(e))
        .filter_map(|e| session_pool(&e.meta))
        .map(|p| {
            let fp = fingerprint(&p);
            (p, fp)
        })
        .collect();
    let mut counts = InFlight::from_seats(live.iter().map(|(p, f)| (p, f.as_deref())));
    counts.include(s.worker_slots.pools.snapshot());
    counts
}
fn task_facts(s: &Sessions, t: &Task) -> TaskFacts {
    let mut writers: Vec<_> = t
        .writer_facts
        .iter()
        .map(|w| Writer {
            session: w.session.clone(),
            bot: w.bot.clone(),
            maker: w.maker.clone(),
            level: w.level.or_else(|| s.entries.get(&w.session)?.meta.level),
        })
        .collect();
    for seat in t.seats.iter().filter(|seat| seat.writes) {
        if writers.iter().any(|w| w.session == seat.session) {
            continue;
        }
        let m = s.entries.get(&seat.session).map(|e| &e.meta);
        let maker = match seat.kind.or_else(|| m.map(|m| m.kind)) {
            Some(AgentKind::Claude) => Maker("anthropic".into()),
            Some(AgentKind::Codex) => Maker("openai".into()),
            _ => Maker::unknown(),
        };
        writers.push(Writer {
            session: seat.session.clone(),
            bot: seat.bot.clone(),
            maker,
            level: m.and_then(|m| m.level),
        });
    }
    TaskFacts { writers }
}

pub(crate) struct Request<'a> {
    pub role: &'a crate::roles::Role,
    pub task: &'a Task,
    pub folder: Option<PathBuf>,
    pub caller: Option<&'a str>,
    pub prior: Option<&'a str>,
    pub level: Option<Level>,
    pub effort: Option<String>,
    pub account: Option<String>,
    pub pin: bool,
    /// The change touches a path that the project protects. `plan` and `explain` read it, a caller says false.
    pub protected: bool,
    pub key: &'a str,
}
fn machines(place: &Place) -> [Candidate; 1] {
    // The account permit cannot cross a core boundary. A pinned peer must never fall back locally.
    let local = place.default_machine.is_none() || place.runs_on.as_deref() == Some("this");
    [Candidate {
        machine: MachineRef::Local,
        eligible: local,
        blocked_by: if local {
            vec![]
        } else {
            vec!["local_only".into()]
        },
        tier: 0,
        demoted_by: vec![],
        applied_conditions: vec![],
        free_share: 1.,
        active: None,
        starting: None,
        owner_max: None,
        suggested: None,
        missing_needs: vec![],
    }]
}
fn ceiling(s: &Sessions, task: &Task, place: &Place, id: Option<&str>) -> Authority {
    let Some(id) = id else {
        return Authority::top();
    };
    let mut cap = task
        .seats
        .iter()
        .find(|seat| seat.session == id)
        .map(|seat| {
            let mut cap = facts::authority_of(&crate::caps::of_seat(seat, place));
            if seat.caps.is_none() {
                cap.reach = nunchiro_safety::authority::Reach::TOP;
            }
            cap
        })
        .unwrap_or_else(Authority::top);
    if let Some(e) = s.entries.get(id) {
        cap.write &= !s.launched_read_only(id);
        cap.machine = e.meta.machine_access.map(facts::machine_of);
        cap.reach = cap
            .reach
            .meet(facts::reach_of(e.meta.reach.unwrap_or_default()));
        if let Some(g) = &e.meta.effective_grants {
            cap.native_mcp = g.native_mcp;
            cap.mcp = cap.mcp.meet(&nunchiro_safety::authority::Allow::only(
                g.mcp_servers.clone(),
            ));
            cap.skills = nunchiro_safety::authority::Allow::only(g.skills.clone());
        }
    }
    cap
}
/// The level Settings > Team gives the seat, and the line that says why an asked level was not used.
fn level_rule(s: &Sessions, req: &Request) -> (Level, Option<String>) {
    let workers = s
        .feature::<crate::team::Workers>(crate::team::WORKERS_KEY)
        .unwrap_or_default();
    let role = RoleFacts::of(req.role);
    crate::team::rule_level(
        &role.name,
        workers.level,
        workers.level_max,
        req.level.or(role.level),
    )
}
/// Everything is off, asked before any wait for a quota. A local agent that the role names uses no account of the list,
/// and an owner's move does not ask it.
fn auto_on(s: &Sessions, req: &Request, world: &Supply, moved: bool) -> Result<(), RouteRefusal> {
    if req.role.kind == AgentKind::Acp
        || moved
        || world.overflow.is_some()
        || !accounts::auto::nothing_on(&s.home, &s.settings.features)
    {
        return Ok(());
    }
    Err(RouteRefusal {
        code: "auto_off",
        message: accounts::auto::NOTHING_ON.into(),
        retry_at_ms: None,
        rejected: vec![],
    })
}
fn decide(
    s: &Sessions,
    req: &Request,
    place: &Place,
    world: &Supply,
    live: (&InFlight, &[(PoolId, pace::PaceForecast)]),
    now: u64,
    owner_move: bool,
) -> Result<RouteDecision, RouteRefusal> {
    auto_on(s, req, world, owner_move)?;
    let role = RoleFacts::of(req.role);
    let (level, _) = level_rule(s, req);
    let task = task_facts(s, req.task);
    let cross = other_maker(req.task, place, role.verdict, req.protected);
    let mut asked = Asked {
        owner_move,
        level: Some(level),
        effort: req.effort.clone(),
        prior_pool: prior_pool(s, req, &role),
        ..Default::default()
    };
    if req.pin || role.model.is_some() || req.role.kind == AgentKind::Acp {
        asked.pin.harness = Some(role.harness.clone());
    }
    if req.role.kind == AgentKind::Acp {
        asked.pin.pool = Some(PoolId(role.harness.0.clone()));
    } else if let Some(label) = req.account.as_ref().or(place.account.as_ref()) {
        let prefix = format!("{}:", role.harness.as_str());
        asked.pin.pool = world
            .labels
            .iter()
            .find(|(p, l)| {
                p.as_str().starts_with(&prefix) && l.as_deref().unwrap_or_default() == label
            })
            .filter(|(pool, _)| {
                if req.account.is_some() {
                    return true;
                }
                let maker = maker_of(&role.harness, role.model.as_deref(), pool, None);
                asked.pin.harness.is_some()
                    && (!cross || task.writers.iter().all(|w| maker.differs_from(&w.maker)))
            })
            .map(|(p, _)| p.clone())
            .or_else(|| req.account.as_ref().map(|_| PoolId(String::new())));
    }
    asked.follows.extend(req.prior.map(String::from));
    let place_facts = PlaceFacts {
        cross_maker: cross,
        different_maker: cross,
        pin: Pin::default(),
        lead_pool: req
            .task
            .lead
            .as_deref()
            .and_then(|id| s.legacy_role_seat(id))
            .and_then(|id| session_pool(&s.entries.get(&id)?.meta)),
    };
    let catalog = mcp::Catalog::load(&s.home).unwrap_or_default();
    let mut slot = facts::slot_authority(&role, catalog.readers());
    if role.verdict {
        slot.mcp = Allow::only(catalog.readers());
        slot.native_mcp = crate::api::NativeMcp::Off;
    }
    let mut limits = facts::authority_of(&crate::caps::staffed(req.role.kind, role.writes, place));
    // staffed() has no reach request. The launch derives actual reach from the place and lineage.
    limits.reach = nunchiro_safety::authority::Reach::TOP;
    let parent = ceiling(s, req.task, place, req.caller);
    let prior = req.prior.map(|id| ceiling(s, req.task, place, Some(id)));
    let ask = Ask {
        role: &role,
        task: &task,
        place: &place_facts,
        asked: &asked,
        style: facts::style(&s.settings.features),
        slot: &slot,
        place_authority: &limits,
        parent: &parent,
        prior: prior.as_ref(),
        need: &Need {
            write: role.writes,
            ..Default::default()
        },
        now_ms: now,
    };
    table::route(
        s,
        req,
        &ask,
        &Facts {
            pools: &world.pools,
            harnesses: &world.harnesses,
            bots: &hat::candidates(
                &s.home,
                &req.task.place,
                &role.name,
                role.verdict && !role.writes,
            ),
            machines: &machines(place),
            ads: &[],
            in_flight: live.0,
            cooldowns: &s.worker_slots.cooldowns.active(now),
            overflow: world.overflow.as_ref(),
            pace: live.1,
        },
    )
}

fn prior_pool(s: &Sessions, req: &Request, role: &RoleFacts) -> Option<PoolId> {
    if let Some(pool) = req
        .prior
        .and_then(|id| s.entries.get(id))
        .and_then(|e| session_pool(&e.meta))
    {
        return Some(pool);
    }
    req.task
        .seats
        .iter()
        .rev()
        .filter(|seat| seat.role.eq_ignore_ascii_case(&role.name))
        .find_map(|seat| {
            seat.route.as_ref().map(|r| r.pool.clone()).or_else(|| {
                s.entries
                    .get(&seat.session)
                    .and_then(|e| session_pool(&e.meta))
            })
        })
}

fn rejected(rows: &[Rejected]) -> Vec<Value> {
    rows.iter()
        .map(|r| {
            json!({
                "harness": r.cand.harness, "pool": r.cand.pool, "model": r.cand.model,
                "machine": r.cand.machine, "effort": r.effort, "codes": r.codes
            })
        })
        .collect()
}
pub(super) type Registry = Mutex<Sessions>;
pub(crate) fn explain(
    registry: &Registry,
    home: &Path,
    task: &Task,
    role: &str,
    caller: Option<&str>,
) -> Result<Value, String> {
    let mut role = crate::roles::Roles::open(home).preview(role)?;
    if role.coordinates {
        return Err(format!(
            "{} coordinates a place; open it with `nunchiro team open`",
            role.name
        ));
    }
    let place = Ledger::open(home).try_place(&task.place)?;
    let pin = crate::ledger::project_pin(&place, &mut role);
    let req = Request {
        task,
        role: &role,
        folder: task.worktrees.first().cloned(),
        caller,
        prior: None,
        level: None,
        effort: None,
        account: None,
        pin,
        protected: table::protected(task, &place, role.verdict),
        key: "",
    };
    let rows = current_rows(registry)?;
    let s = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let now = crate::queue::now_ms();
    let mut world = supply(&s, req.folder.as_ref().unwrap_or(&task.place), &rows, now);
    include_acp(&s, &req, &mut world);
    let (res, pace, boost) = decide_pace(&s, &req, &place, &world, now, false, false);
    let mut preview = match res {
        Ok(d) => {
            let ranked = d
                .ranked
                .iter()
                .map(|c| {
                    json!({
                        "pool": c.key.pool, "harness": c.key.harness, "model": c.key.model,
                        "effort": c.effort, "machine": c.key.machine, "demoted_by": c.demoted_by
                    })
                })
                .collect::<Vec<_>>();
            json!({"winner":d.stamp, "line":d.stamp.why, "pace":pace.line, "rejected":rejected(&d.rejected), "ranked":ranked})
        }
        Err(e) => {
            json!({"winner":null,"code":e.code,"line":e.message,"pace":pace.line,"retry_at_ms":e.retry_at_ms,"rejected":rejected(&e.rejected)})
        }
    };
    if let Some(line) = off_row(&s, task) {
        preview["off_row"] = line.into();
    }
    Ok(preview::with_boost(boost, preview))
}

pub(crate) fn recover(
    registry: &Mutex<Sessions>,
    task: &Task,
    role: &crate::roles::Role,
    key: &str,
) -> Result<Option<Reply>, String> {
    let role_id = role.id.as_deref().unwrap_or(&role.name);
    let Some(receipt) = task
        .staffing
        .iter()
        .find(|r| r.key == key && r.role == role_id && (!key.is_empty() || !r.assigned))
    else {
        return Ok(None);
    };
    let Some(id) = &receipt.session else {
        return Ok(None);
    };
    let mut s = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    if !s.seat_now(id).live {
        if key.is_empty() && !receipt.assigned {
            Ledger::open(&s.home).retire_unassigned(&task.id, id);
            return Ok(None);
        }
        return Err(format!(
            "start_receipt_stale: session {id} is no longer live"
        ));
    }
    let mut session = s.session_of(id).map_err(|_| {
        format!("start_receipt_stale: this receipt already started session {id} before the origin core restarted; close that session or use a new receipt")
    })?;
    session.route.clone_from(&receipt.route);
    if !receipt.assigned && role.verdict {
        // Never promote an interrupted launch to a core-briefed reviewer.
        return Err("operation not granted".into());
    }
    if !receipt.assigned {
        let ledger = Ledger::open(&s.home);
        let folder = task.worktrees.iter().find(|p| **p == session.cwd);
        ledger.seat_as(
            &task.id,
            id,
            &session.label,
            folder.map(PathBuf::as_path),
            crate::queue::now_ms(),
            &|other| s.seat_now(other).live,
            s.launched_read_only(id),
            s.seat_bot(id),
        )?;
        (ledger.seat_kind(id, session.kind)).and_then(|()| carry(&mut s, id, &role.name))?;
    }
    Ok(Some(Reply::Started {
        session,
        placed: None,
    }))
}
pub(crate) fn plan(
    registry: &Mutex<Sessions>,
    home: &Path,
    mut req: Request,
) -> crate::api::Response {
    let ledger = Ledger::open(home);
    let task = req.task;
    let place = ledger.try_place(&task.place)?;
    req.protected = table::protected(task, &place, req.role.verdict);
    let rows = rows_for_staffing(registry, true)?;
    let mut s = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let now = crate::queue::now_ms();
    if req.role.kind == AgentKind::Acp && req.account.is_some() {
        return Err("an account is only for claude or codex seats".into());
    }
    let role_id = req.role.id.as_deref().unwrap_or(&req.role.name);
    if !req.key.is_empty() {
        crate::machines::admission::check_receipt(req.key)?;
    }
    let receipt = ledger.staffing_key(&task.id, role_id, req.key, |id| {
        req.key.is_empty() && !s.seat_now(id).live
    })?;
    s.worker_slots
        .pending
        .retain(|_, p| p.expires > Instant::now());
    if let Some(p) = s.worker_slots.pending.get(&receipt) {
        if p.caller.as_deref() != req.caller || p.folder != req.folder {
            return Err("operation not granted".into());
        }
        let same = table::same_work(&p.stamp, task)
            && p.stamp.protected.is_none_or(|was| was == req.protected);
        if !req.key.is_empty() && same {
            return reply(p, &receipt);
        }
        // Only a keyed request is a retry. An ask without a key is a new one: its level, effort, account or the
        // owner's settings may differ, so the plan made before is not its answer, and that plan's lease goes.
        s.worker_slots.pending.remove(&receipt);
    }
    let mut world = supply(&s, req.folder.as_ref().unwrap_or(&task.place), &rows, now);
    include_acp(&s, &req, &mut world);
    let d = match decide_pace(&s, &req, &place, &world, now, false, true).0 {
        Ok(d) => d,
        Err(e) => {
            if let Some(retry) = e.retry_at_ms {
                wait_quota(
                    &ledger,
                    task,
                    req.caller.or(task.lead.as_deref()).unwrap_or("owner"),
                    retry,
                )?;
            }
            return Err(e.message);
        }
    };
    let mut stamp = d.stamp;
    // A pin or a limit that set the asked level aside is said before the route's own line.
    if req.role.model.is_none()
        && let (_, Some(note)) = level_rule(&s, &req)
    {
        stamp.why = format!("{note} · {}", stamp.why);
    }
    let role = routed_role(req.role, &stamp)?;
    let account = world.labels.get(&stamp.pool).cloned().flatten();
    let mut start = StartSession {
        label: crate::roles::seat_name(&role.name, &task.title),
        ..StartSession::empty(role.kind, task.place.clone())
    };

    start.model = stamp.model.clone();
    start.effort = stamp.effort.clone();
    start.account = account;
    start.args = super::writer::staffed_args(&s, &ledger, task, &role, req.caller);
    if stamp.pool.as_str() == meter::POOL {
        metered::model(&start)?;
    } else if req.effort.is_some() && role.kind != AgentKind::Acp {
        super::check_model(role.kind, start.model.as_deref(), start.effort.as_deref())?;
    }
    let pool = world
        .pools
        .into_iter()
        .find(|p| p.id == stamp.pool && (p.auto || role.kind == AgentKind::Acp))
        .ok_or("operation not granted")?;
    let lease = reserve(&s, &pool)?;
    let strict = role.model.is_some() || other_maker(task, &place, role.verdict, req.protected);
    let pending = Pending {
        spend: metered::reserve(&s, &pool)?,
        task: task.id.clone(),
        caller: req.caller.map(String::from),
        folder: req.folder,
        start: serde_json::to_value(start).map_err(|e| e.to_string())?,
        pool,
        stamp,
        authority: d.authority,
        strict,
        owner_move: false,
        expires: Instant::now() + SLOT_LEASE,
        _lease: lease,
    };
    let out = reply(&pending, &receipt)?;
    s.worker_slots.pending.insert(receipt, pending);
    Ok(out)
}
fn reserve(
    s: &Sessions,
    pool: &PoolFacts,
) -> Result<crate::machines::admission::PoolLease, String> {
    // Selection and reservation share the registry lock. The chooser already subtracted every prior lease.
    let key = InFlight::key(&pool.id, pool.fingerprint.as_deref());
    let limit = s
        .worker_slots
        .pools
        .snapshot()
        .get(&key)
        .copied()
        .unwrap_or_default()
        + 1;
    s.worker_slots
        .pools
        .reserve(&pool.id, pool.fingerprint.as_deref(), limit)
        .ok_or_else(|| "operation not granted".into())
}
fn reply(p: &Pending, receipt: &str) -> crate::api::Response {
    Ok(Reply::Staff {
        task: p.task.clone(),
        folder: p.folder.clone(),
        session: serde_json::from_value(p.start.clone()).map_err(|e| e.to_string())?,
        level: p.stamp.level.as_deref().and_then(Level::parse),
        why: Some(p.stamp.why.clone()),
        route: Some(p.stamp.clone()),
        receipt: Some(receipt.into()),
    })
}

pub(crate) struct Reservation {
    pub(super) plan: Pending,
    pub(super) receipt: String,
}
pub(crate) fn take(
    s: &mut Sessions,
    receipt: Option<&str>,
    caller: Option<&str>,
    start: &StartSession,
    folder: Option<&Path>,
) -> Result<Option<Reservation>, String> {
    #[cfg(test)]
    if let Some(hook) = crate::sessions::BEFORE_STAFFED_START.take() {
        hook(s);
    }
    let Some(r) = receipt.filter(|r| r.starts_with("route-")) else {
        return Ok(None);
    };
    let pending = s
        .worker_slots
        .pending
        .get(r)
        .ok_or("operation not granted")?;
    if pending.caller.as_deref() != caller
        || pending.expires <= Instant::now()
        || pending.folder.as_deref() != folder
        || pending.start != serde_json::to_value(start).map_err(|e| e.to_string())?
    {
        return Err("operation not granted".into());
    }
    let plan = s
        .worker_slots
        .pending
        .remove(r)
        .ok_or("operation not granted")?;
    Ok(Some(Reservation {
        plan,
        receipt: r.into(),
    }))
}
pub(crate) fn attach(
    mut launch: Launch,
    reservation: Option<Reservation>,
) -> Result<Launch, String> {
    if let Some(mut r) = reservation {
        let spend = r.plan.spend.take();
        let p = &r.plan;
        if p.pool.id.as_str() == meter::POOL {
            metered::attach(&mut launch, &r, spend.ok_or("operation not granted")?)?;
        } else if launch.start.kind == AgentKind::Acp {
            check_acp(p, &launch)?;
        } else {
            let mut permit = AccountPermit::mint(&p.task, &r.receipt, &p.pool, p.owner_move)
                .ok_or("operation not granted")?;
            let agent = accounts::agent_of(launch.start.kind).ok_or("operation not granted")?;
            let start: StartSession =
                serde_json::from_value(p.start.clone()).map_err(|e| e.to_string())?;
            let config = start
                .account
                .as_deref()
                .filter(|a| !a.is_empty())
                .map(|l| accounts::folder_by_label(&launch.home, agent, l))
                .transpose()?;
            let id = identity(agent, config.as_ref().map(|(d, _)| d.as_path()));
            if !permit.consume(&p.task, &r.receipt, &id) {
                return Err("operation not granted".into());
            }
            launch.start.account = start.account;
        }
        launch.read_only |= !p.authority.write;
        let cap = match p.authority.permission {
            crate::api::PermissionChoice::Ask => {
                Some(crate::machines::MachineAccess::ApprovalRequired)
            }
            crate::api::PermissionChoice::AcceptEdits => {
                Some(crate::machines::MachineAccess::AutoAcceptEdits)
            }
            crate::api::PermissionChoice::Auto => Some(crate::machines::MachineAccess::Auto),
            _ => None,
        };
        let machine = p.authority.machine.map(|access| {
            use crate::machines::MachineAccess;
            use nunchiro_safety::authority::MachineAccess as Bound;
            match access {
                Bound::ApprovalRequired => MachineAccess::ApprovalRequired,
                Bound::AutoAcceptEdits => MachineAccess::AutoAcceptEdits,
                Bound::Auto => MachineAccess::Auto,
                Bound::FullAccess => MachineAccess::FullAccess,
            }
        });
        launch = launch
            .with_inherited_machine_cap(machine)
            .with_inherited_machine_cap(cap);
        launch.runtime.bot = p.stamp.bot.clone();
        launch.routing = Some(r);
    }
    Ok(launch)
}
/// Recheck automatic eligibility before stopping the old process. An explicit owner
/// move can use paid capacity but still respects cooldowns.
pub(super) fn standalone_plan(
    s: &Sessions,
    launch: &Launch,
    owner_move: bool,
) -> Result<(), String> {
    let agent = accounts::agent_of(launch.start.kind).ok_or("operation not granted")?;
    let config = launch.config.as_ref().map(|(_, p)| p.as_path());
    let pool = identity(agent, config);
    let (_, id) = pool
        .as_str()
        .split_once(':')
        .ok_or("operation not granted")?;
    let folder = accounts::config_home(launch.start.kind, config);
    if !owner_move
        && (!billing::auto_pools(&s.settings.features, &|_| true).contains(&pool)
            || billing::of(
                &s.settings.features,
                agent,
                id,
                folder.as_deref(),
                Some(&launch.cwd),
            ) != Billing::Plan)
        || s.worker_slots
            .cooldowns
            .active(crate::queue::now_ms())
            .iter()
            .any(|c| c.pool == pool)
    {
        return Err("operation not granted".into());
    }
    Ok(())
}

fn check_acp(p: &Pending, launch: &Launch) -> Result<(), String> {
    let agent = p
        .stamp
        .harness
        .as_str()
        .strip_prefix("acp:")
        .filter(|a| !a.is_empty());
    if agent.is_none()
        || launch.start.args.first().map(String::as_str) != agent
        || p.pool.id.as_str() != p.stamp.harness.as_str()
        || launch.start.account.is_some()
        || launch.config.is_some()
        || p.expires <= Instant::now()
    {
        return Err("operation not granted".into());
    }
    Ok(())
}

pub(super) fn validate(s: &Sessions, launch: &Launch) -> Result<(), String> {
    let Some(r) = &launch.routing else {
        return Ok(());
    };
    let p = &r.plan;
    if p.pool.id.as_str() == meter::POOL {
        return metered::validate(s, launch, p);
    }
    if launch.start.kind == AgentKind::Acp {
        return check_acp(p, launch);
    }
    let agent = accounts::agent_of(launch.start.kind).ok_or("operation not granted")?;
    let config = launch.config.as_ref().map(|(_, p)| p.as_path());
    let id = identity(agent, config);
    if id != p.pool.id || p.expires <= Instant::now() || fingerprint(&id) != p.pool.fingerprint {
        return Err("operation not granted".into());
    }
    standalone_plan(s, launch, p.owner_move)
}
pub(super) fn checked_stamp(
    s: &Sessions,
    launch: &Launch,
    reach: Option<crate::caps::Reach>,
) -> Result<Option<nunchiro_vocab::RouteStamp>, String> {
    validate(s, launch)?;
    if let Some(r) = &launch.routing
        && !facts::reach_of(reach.unwrap_or_default()).le(r.plan.authority.reach)
    {
        return Err("operation not granted".into());
    }

    if let Some(r) = &launch.routing {
        let p = &r.plan;
        let mut stamp = p.stamp.clone();
        if launch.start.kind != AgentKind::Acp {
            let seen = observe(
                &stamp.harness,
                &stamp.pool,
                stamp.model.as_deref(),
                launch.start.model.as_deref(),
                p.strict,
            )?;
            if p.strict && !stamp.maker.matches(&seen) {
                return Err("operation not granted".into());
            }
            stamp.maker_seen = Some(seen);
        }
        return Ok(Some(stamp));
    }
    Ok(None)
}

pub(super) fn bind(
    s: &Sessions,
    launch: &Launch,
    reach: Option<crate::caps::Reach>,
) -> Result<(), String> {
    if let (Some(r), Some(stamp)) = (&launch.routing, checked_stamp(s, launch, reach)?) {
        let p = &r.plan;
        Ledger::open(&launch.home).bind_route(
            &p.task,
            &r.receipt,
            &launch.id,
            &stamp,
            p.pool.fingerprint.clone(),
            p.strict,
        )?;
    }
    Ok(())
}
pub(super) fn stamp(s: &mut Sessions, session: &mut Session, launch: &Launch) {
    let Some(r) = &launch.routing else { return };
    let mut stamp = r.plan.stamp.clone();
    stamp.maker_seen = Some(
        observe(
            &stamp.harness,
            &stamp.pool,
            stamp.model.as_deref(),
            session.model.as_deref(),
            r.plan.strict,
        )
        .unwrap_or_else(|_| Maker::unknown()),
    );
    session.model_strict = r.plan.strict;
    session.maker_seen.clone_from(&stamp.maker_seen);
    session.route = Some(stamp);
    session.start_receipt = Some(r.receipt.clone());
    if let Some(e) = s.entries.get_mut(&session.id) {
        e.meta.model_strict = session.model_strict;
        e.meta.maker_seen.clone_from(&session.maker_seen);
        e.meta.route.clone_from(&session.route);
        e.meta.start_receipt.clone_from(&session.start_receipt);
    }
}

/// Continue only on the same harness, preserving the conversation and every prior capability ceiling.
#[allow(clippy::too_many_arguments)]
pub(super) fn replacement(
    s: &mut Sessions,
    task: &Task,
    meta: &Session,
    place: &Place,
    account: Option<&str>,
    model: Option<&str>,
    caller: Option<&str>,
    owner_move: bool,
    protected: bool,
    rows: &[crate::usage::Row],
) -> Result<(String, Reservation), String> {
    let now = crate::queue::now_ms();
    let ledger = Ledger::open(&s.home);
    let old = session_pool(meta).ok_or("operation not granted")?;
    let seat = task
        .seats
        .iter()
        .find(|seat| seat.session == meta.id)
        .ok_or("operation not granted")?;
    let mut role = crate::roles::Roles::open(&s.home).preview(&seat.role)?;
    table::carry_on(task, seat, meta, model, protected, &mut role);
    role.kind = meta.kind;
    role.writes = seat.writes;
    role.verdict = seat.counts_as_verdict();
    let req = Request {
        role: &role,
        task,
        caller,
        prior: Some(&meta.id),
        folder: Some(meta.cwd.clone()),
        level: meta.level,
        effort: role.effort.clone(),
        account: account.map(String::from),
        pin: true,
        protected,
        key: &meta.id,
    };
    let mut world = supply(s, &meta.cwd, rows, now);
    let tried = super::failover::lineage_accounts(s, task, &meta.id);
    world.pools.retain(|p| {
        let label = world
            .labels
            .get(&p.id)
            .and_then(|a| a.as_deref())
            .unwrap_or("");
        p.id.as_str() != meter::POOL
            && p.id != old
            && account.map_or_else(
                || place.failover.iter().any(|a| a == label) && !tried.iter().any(|a| a == label),
                |a| a == label,
            )
    });
    if account.is_none()
        && !world
            .pools
            .iter()
            .any(|p| p.auto && p.billing == Billing::Plan)
    {
        super::failover::raise_no_account(s, &ledger, task, &meta.label);
        return super::failover::no_account();
    }
    let mut limits = place.clone();
    limits.account = None;
    let d = decide_pace(s, &req, &limits, &world, now, owner_move, true)
        .0
        .map_err(|e| {
            if let Some(at) = e.retry_at_ms {
                let to = caller
                    .or(meta.parent.as_deref())
                    .or(task.lead.as_deref())
                    .unwrap_or("owner");
                if let Err(err) = wait_quota(&ledger, task, to, at) {
                    return err;
                }
            }
            e.message
        })?;
    let pool = world
        .pools
        .into_iter()
        .find(|p| p.id == d.stamp.pool && (p.auto || owner_move))
        .ok_or("operation not granted")?;
    let label = world.labels.remove(&pool.id).flatten().unwrap_or_default();
    let lease = reserve(s, &pool)?;
    let receipt = ledger.staffing_key(
        &task.id,
        &seat.role,
        &format!("replace-{}", meta.id),
        |id| !s.seat_now(id).live,
    )?;
    let plan = Pending {
        spend: None,
        task: task.id.clone(),
        caller: caller.map(String::from),
        folder: req.folder,
        start: Value::Null,
        pool,
        stamp: d.stamp,
        authority: d.authority,
        strict: meta.model_strict || other_maker(task, place, role.verdict, req.protected),
        owner_move,
        expires: Instant::now() + SLOT_LEASE,
        _lease: lease,
    };
    Ok((label, Reservation { plan, receipt }))
}

pub(crate) fn verify_reviewer(
    s: &Sessions,
    task: &Task,
    seat: &crate::ledger::Seat,
    place: &Place,
) -> Result<(), String> {
    let route = runtime_route(s, &seat.session);
    if let Some(r) = task
        .staffing
        .iter()
        .find(|r| r.session.as_ref() == Some(&seat.session) && r.strict)
    {
        let expected = r.route.as_ref().ok_or("operation not granted")?;
        let actual = route.ok_or("operation not granted")?;
        let meta = &s
            .entries
            .get(&seat.session)
            .ok_or("operation not granted")?
            .meta;
        if expected.harness != actual.harness
            || expected.pool != actual.pool
            || expected.model != actual.model
            || expected.model.is_some() && expected.model != meta.model
            || !actual
                .maker_seen
                .as_ref()
                .is_some_and(|seen| expected.maker.matches(seen))
        {
            return Err("operation not granted".into());
        }
    }
    if other_maker(task, place, true, path_on_record(task, seat)) {
        let maker = seat_maker(s, seat);
        if task
            .writer_facts
            .iter()
            .any(|w| !w.maker.differs_from(&maker))
            || task
                .seats
                .iter()
                .filter(|w| w.writes)
                .any(|w| !seat_maker(s, w).differs_from(&maker))
        {
            return Err("operation not granted".into());
        }
    }
    Ok(())
}

fn seat_maker(s: &Sessions, seat: &crate::ledger::Seat) -> Maker {
    let meta = s.entries.get(&seat.session).map(|e| &e.meta);
    if let Some(m) = meta
        && m.route.is_some()
    {
        return runtime_route(s, &seat.session)
            .and_then(|r| r.maker_seen.clone())
            .unwrap_or_else(Maker::unknown);
    }
    if let Some(r) = &seat.route {
        return r.maker_seen.clone().unwrap_or_else(Maker::unknown);
    }
    match meta.map(|m| m.kind).or(seat.kind) {
        Some(AgentKind::Claude) => Maker("anthropic".into()),
        Some(AgentKind::Codex) => Maker("openai".into()),
        _ => Maker::unknown(),
    }
}

pub(crate) fn runtime_route<'a>(
    s: &'a Sessions,
    id: &str,
) -> Option<&'a nunchiro_vocab::RouteStamp> {
    let meta = &s.entries.get(id)?.meta;
    if conflicting(meta) {
        return None;
    }
    meta.route.as_ref()
}

pub(super) fn permission(
    launch: &Launch,
    choice: crate::api::PermissionChoice,
) -> crate::api::PermissionChoice {
    let choice = if launch.runtime.vaulted {
        nunchiro_safety::caps::meet(choice, facts::vault_ceiling().permission)
    } else {
        choice
    };
    launch.routing.as_ref().map_or(choice, |r| {
        nunchiro_safety::caps::meet(choice, r.plan.authority.permission)
    })
}

pub(super) fn conflicting(meta: &Session) -> bool {
    if !meta.model_strict {
        return false;
    }
    let Some(route) = &meta.route else {
        return true;
    };
    observe(
        &route.harness,
        &route.pool,
        route.model.as_deref(),
        meta.model.as_deref(),
        true,
    )
    .is_err()
        || !meta
            .maker_seen
            .as_ref()
            .is_some_and(|m| route.maker.matches(m))
}

/// Deliver only due quota wakes. A busy recipient keeps its wake and is tried on a later tick.
pub(super) fn tick(s: &mut Sessions, now: u64) {
    s.worker_slots
        .pending
        .retain(|_, p| p.expires > Instant::now());
    if now < s.worker_slots.check_wakes_at {
        return;
    }
    s.worker_slots.check_wakes_at = now.saturating_add(5000);
    super::task_answers::tick(s);
    let ledger = Ledger::open(&s.home);
    let Ok(wakes) = ledger.owed_wakes() else {
        return;
    };
    for wake in wakes.into_iter().filter(|w| w.at <= now) {
        let Some(id) = wake.id.strip_prefix("quota-") else {
            continue;
        };
        let Ok(all) = ledger.list() else { return };
        let Some(t) = all.iter().find(|t| t.id == id) else {
            continue;
        };
        if t.closed.is_none()
            && t.wait.as_ref().is_some_and(|w| w.by == "quota")
            && let Some(target) = s.seat_in(&wake.to, &t.place).or_else(|| {
                let worker = s.entries.get(&wake.to)?;
                (worker.agent_live() && worker.message_project() == t.place)
                    .then(|| wake.to.clone())
            })
            && target != "owner"
            && s.seat_now(&target).live
            && s.core_line(&target, wake.line.clone()).is_err()
        {
            continue;
        }
        let _ =
            ledger.change_task_with_wakes(id, |task, owed| {
                if !owed.contains(&wake) {
                    return Ok(false);
                }
                owed.retain(|w| w != &wake);
                if task.wait.as_ref().is_some_and(|w| {
                    w.by == "quota" && w.on == crate::ledger::WaitOn::Until(wake.at)
                }) {
                    task.wait = None;
                }
                Ok(true)
            });
        crate::events::tasks(&t.place);
    }
}

pub(super) fn observe_quota(
    store: &mut cooldown::Cooldowns,
    home: &Path,
    meta: &Session,
    text: &str,
    now: u64,
) {
    crate::usage::observe_limit(
        home,
        &meta.id,
        meta.kind,
        meta.config_dir.as_deref(),
        text,
        (now / 1000) as i64,
        &crate::usage::local_offset,
    );
    let Some(pool) = session_pool(meta) else {
        return;
    };
    let reset = crate::usage::session_mark(home, &meta.id)
        .filter(|(_, _, shown)| *shown)
        .and_then(|(_, until, _)| u64::try_from(until).ok())
        .map(|at| at.saturating_mul(1000));
    if let Some(at) = cooldown::retry_at_ms(text, reset, now) {
        store.block(pool, at);
    }
}

use crate::library::plan::{self, refuse};
use crate::library::{ProjectionPlan, SkillIndex, SkillRoots, mcp, plan::REFUSED, project};
use crate::team::hat;
use nunchiro_safety::authority::Allow;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Runtime {
    pub(super) vaulted: bool,
    pub(super) paid: Option<metered::Seat>,
    pub(super) defer_codex: bool,
    pub(super) row: Option<crate::api::SkillSeat>,
    pub(super) plan: Option<ProjectionPlan>,
    pub(super) plugin: Option<PathBuf>,
    pub(super) mcp_file: Option<PathBuf>,
    pub(super) soul: Option<PathBuf>,
    /// A Lead or a delegated worker: its Claude starts with prompt suggestions off (`wrap_agent_marker`).
    pub(super) managed: bool,
    /// The user asked for this start in the window or in a terminal, or made the schedule of it (`Launch::pressed`).
    pub(super) pressed: bool,
    /// Nobody could read whether the run that this start continues only reads: it is refused, never kept read-only.
    pub(super) unread: Option<String>,
    wanted: Vec<String>,
    bot: Option<String>,
    catalog: mcp::Catalog,
}
impl Runtime {
    /// A start with a skill scope has the skills that it was given and no more.
    pub(super) fn codex_args(&self) -> &[&str] {
        let scoped = self.plan.is_some();
        if scoped {
            &crate::outward::OWN_SKILLS_OFF
        } else {
            &[]
        }
    }
    pub(super) fn claude_vault_dir(&self, home: &Path) -> Result<PathBuf, String> {
        let key = &self.row.as_ref().ok_or(plan::NO_SESSION)?.key;
        if !crate::store::valid_id(key) {
            return Err("skill_scope_invalid: invalid session identifier".into());
        }
        Ok(home.join("vault-seats").join(key))
    }
}

pub(super) fn runtime_from_row(row: Option<crate::api::SkillSeat>) -> Runtime {
    let mut runtime = Runtime::default();
    if let Some(r) = &row {
        runtime.vaulted = r.reason == "vault";
        runtime.wanted.extend(r.pins.keys().cloned());
        runtime.bot = r.hat.clone();
    }
    runtime.row = row;
    runtime
}

pub(super) fn take_scope(launch: &mut Launch) -> Result<(), String> {
    table::path_still(launch)?;
    let runtime = &mut launch.runtime;
    for arg in std::mem::take(&mut launch.start.args) {
        if let Some(name) = arg.strip_prefix("--nunchiro-skill=") {
            if !crate::library::is_valid_skill_name(name) {
                return Err("skill_scope_invalid: invalid skill name".into());
            }
            runtime.wanted.push(name.into());
        } else if let Some(name) = arg.strip_prefix("--nunchiro-hat=") {
            if runtime.bot.is_some() || launch.start.resume.is_some() {
                return Err("delegation_binding".into());
            }
            runtime.bot = Some(name.into());
        } else if let Some(name) = arg.strip_prefix("--nunchiro-mcp=") {
            if !crate::team::grants::valid_mcp_name(name) {
                return Err(mcp::INVALID.into());
            }
            launch.session_preset_mcp.push(name.into());
        } else {
            launch.start.args.push(arg)
        }
    }
    runtime.vaulted |= runtime
        .wanted
        .iter()
        .any(|n| crate::library::vault::restricted(&launch.home, n));
    if runtime.vaulted {
        launch.inherited_folders.clear();
        launch.grant_source_ids.clear();
        if !launch.session_preset_mcp.is_empty()
            || matches!(launch.start.kind, AgentKind::Acp | AgentKind::Shell)
            || launch
                .routing
                .as_ref()
                .is_some_and(|r| r.plan.authority.write)
        {
            return Err(REFUSED.into());
        }
        launch.read_only = true;
        launch.no_mcp = true;
    }
    Ok(())
}

pub(super) fn prepare_scope(launch: &mut Launch) -> Result<(), String> {
    let runtime = &mut launch.runtime;
    if runtime.vaulted
        && (launch.home_lock
            || launch.daily_sandbox.is_some()
            || launch.hands_requested
            || launch.hands_carried
            || launch.machine.is_some())
    {
        return Err(REFUSED.into());
    }
    if let Some(row) = &runtime.row {
        if launch.start.resume.is_none() {
            launch.codex_seat_key = None;
        }
        launch.session_preset_mcp.extend(row.servers.clone());
        if launch.start.resume.is_some() {
            launch.codex_seat_key = Some(row.key.clone());
        }
    }
    if let Some(bot) = &runtime.bot {
        if launch.home_lock
            || launch.teammate.is_some()
            || launch.hands_requested
            || launch.hands_carried
            || launch.start.kind == AgentKind::Shell
        {
            return Err("delegation_binding".into());
        }
        let h = hat::load(&launch.home, &launch.project, bot)?;
        if h.reviews_only
            && launch
                .routing
                .as_ref()
                .is_none_or(|r| r.plan.authority.write || r.plan.stamp.bot.as_ref() != Some(bot))
        {
            return Err("delegation_binding".into());
        }
        if launch.grants_bot.as_ref().is_some_and(|id| id != bot) {
            return Err("delegation_binding".into());
        }
        if let Some(r) = &launch.routing
            && r.plan.stamp.bot_rev.as_deref() != Some(&hat::revision(&h))
        {
            return Err("soul_changed".into());
        }
        hat::snapshot(&launch.home, &launch.id, &h)?;
        runtime.soul = Some(hat::path(&launch.home, &launch.id).join("SOUL.md"));
        launch.hat = Some(h);
    }
    if !launch.session_preset_mcp.is_empty() {
        launch.session_preset_mcp.sort();
        launch.session_preset_mcp.dedup();
        if launch.home_lock || launch.start.kind != AgentKind::Claude || launch.no_mcp {
            return Err(mcp::DENIED.into());
        }
        runtime.catalog = mcp::Catalog::load(&launch.home)?;
    }
    if launch.start.kind == AgentKind::Shell && !runtime.wanted.is_empty() {
        return Err("skill_scope_invalid: shell sessions cannot use skills".into());
    }
    Ok(())
}

pub(super) fn scope_inputs(
    launch: &Launch,
    mut skills: Vec<String>,
    sealed: &mut Vec<String>,
) -> Result<Vec<String>, String> {
    for name in &launch.session_preset_mcp {
        if sealed.contains(name) || launch.runtime.catalog.read_only(name).is_none() {
            return Err(mcp::DENIED.into());
        }
        sealed.push(name.clone());
    }
    if let Some(h) = &launch.hat {
        skills = h.skills.iter().map(|(n, _)| n.clone()).collect()
    }
    if !launch.runtime.wanted.is_empty() || launch.runtime.row.is_some() {
        if (launch.hat.is_some() || launch.effective_grants_bot().is_some())
            && launch.runtime.wanted.iter().any(|n| !skills.contains(n))
        {
            return Err("skill_scope_invalid: skill not approved for this bot".into());
        }
        skills = launch.runtime.wanted.clone();
    }
    Ok(skills)
}

pub(super) fn limit_scope(
    launch: &Launch,
    grants: &mut crate::api::EffectiveGrants,
) -> Result<(), String> {
    let mut seat = launch
        .routing
        .as_ref()
        .map_or_else(Authority::top, |r| r.plan.authority.clone());
    seat.write &= !launch.read_only
        && !crate::caps::launched_read_only(launch.start.kind, &launch.start.args);
    if launch.runtime.vaulted {
        seat = nunchiro_safety::authority::meet(
            &seat,
            &Authority::top(),
            &Authority::top(),
            None,
            None,
            &[facts::vault_ceiling()],
            &Need::default(),
        )
        .map_err(|_| REFUSED)?;
        seat.folders = Allow::none();
        grants.home_connectors = false;
        grants.mcp_servers.clear();
        grants.native_mcp = crate::api::NativeMcp::Off;
    }
    let bot = launch.hat.as_ref().map(|h| &h.ceiling);
    let native = grants.native_mcp;
    let a = nunchiro_safety::grants::meet_servers(
        &seat,
        bot,
        &launch.session_preset_mcp,
        launch.runtime.catalog.readers(),
    )
    .map_err(|_| mcp::DENIED)?;
    grants.mcp_servers.retain(|n| a.mcp.allows(n));
    grants.skills.retain(|n| a.skills.allows(n));
    if launch
        .session_preset_mcp
        .iter()
        .any(|n| !grants.mcp_servers.contains(n))
    {
        return Err(mcp::DENIED.into());
    }
    if a.native_mcp == crate::api::NativeMcp::Off {
        if launch.start.kind == AgentKind::Acp && native != a.native_mcp && bot.is_some() {
            return Err(mcp::DENIED.into());
        }
        grants.native_mcp = a.native_mcp;
    }
    Ok(())
}

fn vault_dir(home: &std::path::Path) -> Result<PathBuf, String> {
    let library = home.join("library");
    let vault = library.join("vault");
    if library.is_symlink() || vault.is_symlink() {
        return Err("skill_scope_invalid: vault folder is a link".into());
    }
    std::fs::canonicalize(vault).map_err(|_| "skill_scope_invalid: cannot locate the vault".into())
}

fn projection(launch: &Launch, names: &[String]) -> Result<ProjectionPlan, String> {
    let user = std::env::var_os("HOME").map(PathBuf::from);
    let index = if launch.hat.is_some() {
        project::index(&hat::path(&launch.home, &launch.id).join("skills"))
    } else if let Some(bot) = launch.effective_grants_bot() {
        project::index(&launch.home.join("team").join(bot).join("skills"))
    } else {
        SkillIndex::scan(&SkillRoots::for_paths(
            &launch.home,
            user.as_deref(),
            Some(&launch.cwd),
        ))
    };
    let mut mounts = vec![];
    for name in names {
        let Some(entry) = index.get(name) else {
            let why = "it was not found among the skills that can be used here";
            return refuse(name, why);
        };
        if crate::library::vault::restricted(&launch.home, name)
            && (!launch.runtime.vaulted
                || !launch.read_only
                || !launch.no_mcp
                || entry.root_dir != vault_dir(&launch.home)?.join(name)
                || !crate::library::vault::valid(&launch.home.join("library"), entry))
        {
            return refuse(name, "it belongs to the vault; this start may not use it");
        }
        if entry.root_dir.file_name() != Some(std::ffi::OsStr::new(name)) {
            return refuse(name, "its folder has another name than the skill");
        }
        if let Some(old) = &launch.runtime.row
            && old.pins.get(name) != Some(&entry.sha256)
        {
            let new = "it was not part of this session when it first started";
            let changed = |_| "it changed after this session first started";
            return refuse(name, old.pins.get(name).map_or(new, changed));
        }
        mounts.push(entry.clone());
    }
    let mut suppressed = BTreeMap::new();
    let mut plugins = vec![];
    if launch.start.kind == AgentKind::Claude {
        let dir = accounts::config_home(
            AgentKind::Claude,
            launch.config.as_ref().map(|(_, p)| p.as_path()),
        )
        .ok_or("skill_scope_invalid: cannot locate Claude settings")?;
        let root = dir.join("skills");
        // A skill that comes back while this start runs is turned off too.
        suppressed = with_moved_names(&launch.home, LocalSkillSource::Claude, |names| {
            let mut all = project::global_skills(&root)?;
            all.extend(names.into_iter().map(|name| {
                let file = root.join(&name).join("SKILL.md");
                (name, file)
            }));
            Ok(all)
        })?;
        plugins = project::plugins(&dir, dir.starts_with(launch.home.join("accounts")))?;
    }
    ProjectionPlan::new(mounts, suppressed, plugins)
}

pub(super) fn apply_scope(launch: &mut Launch) -> Result<(), String> {
    let grants = launch.effective_grants.as_ref().ok_or(plan::NO_GRANTS)?;
    if !launch.runtime.vaulted
        && launch.runtime.row.is_none()
        && launch.hat.is_none()
        && launch.effective_grants_bot().is_none()
        && launch.runtime.wanted.is_empty()
        && launch.session_preset_mcp.is_empty()
        && !launch
            .routing
            .as_ref()
            .is_some_and(|r| matches!(r.plan.authority.skills, Allow::Only(_)))
    {
        return Ok(());
    }
    if launch
        .runtime
        .wanted
        .iter()
        .any(|n| !grants.skills.contains(n))
    {
        return Err("skill_scope_invalid: skill not approved for this session".into());
    }
    let mut plan = projection(launch, &grants.skills)?;
    if launch.start.kind == AgentKind::Codex
        && (!grants.skills.is_empty() || launch.runtime.vaulted)
    {
        let user = std::env::var_os("HOME").map(PathBuf::from);
        let root = user.ok_or(plan::NO_HOME)?.join(".agents/skills");
        plan.codex_paths = with_moved_names(&launch.home, LocalSkillSource::Agents, |names| {
            let mut all = project::codex_skills(&root)?;
            all.extend(names.iter().map(|name| root.join(name).join("SKILL.md")));
            Ok(all)
        })?;
    }
    // Revalidation uses exactly the post-attenuation names, including on a first handoff.
    launch.runtime.wanted.clone_from(&grants.skills);
    if launch.runtime.vaulted && launch.start.kind == AgentKind::Codex {
        launch.strip_codex_stated_args();
        launch.ran_mode = Some("ask".into());
        launch.permission.extend(
            [
                "-a",
                "on-request",
                "-s",
                "read-only",
                "-c",
                r#"sandbox_mode="read-only""#,
                "-c",
                r#"web_search="disabled""#,
            ]
            .map(String::from),
        );
    }
    if launch.runtime.vaulted && launch.start.kind == AgentKind::Claude {
        clamp_vault_claude(launch)?;
    }
    let plugin = project::stage(&launch.home, &launch.id, &plan)?;
    if launch.start.kind == AgentKind::Codex && !launch.runtime.defer_codex {
        launch.prepare_isolated_codex_home()?;
        project::codex(launch.effective_codex_home().ok_or(plan::NO_CODEX)?, &plan)?;
    }
    if !launch.session_preset_mcp.is_empty() {
        launch.runtime.mcp_file = Some(launch.runtime.catalog.materialize(
            &launch.home,
            &launch.id,
            &launch.session_preset_mcp,
        )?);
    }
    launch.runtime.row = Some(crate::api::SkillSeat {
        key: launch
            .codex_seat_key
            .clone()
            .unwrap_or_else(|| launch.id.clone()),
        reason: if launch.runtime.vaulted {
            "vault".into()
        } else if launch.start.kind == AgentKind::Acp {
            "Scoped: partly".into()
        } else {
            "skills".into()
        },
        hat: launch.hat.as_ref().map(|h| h.bot.clone()),
        pins: plan
            .mounts
            .iter()
            .map(|e| (e.name.clone(), e.sha256.clone()))
            .collect(),
        servers: launch.session_preset_mcp.clone(),
    });
    launch.runtime.plugin = Some(plugin);
    launch.runtime.plan = Some(plan);
    Ok(())
}

pub(super) fn verify_scope(launch: &Launch) -> Result<(), String> {
    if let Some(plan) = &launch.runtime.plan {
        if launch.runtime.vaulted
            && (!launch.read_only
                || !launch.no_mcp
                || !launch
                    .readonly_sandbox
                    .as_ref()
                    .is_some_and(|spec| spec.no_outbound))
        {
            return Err(REFUSED.into());
        }
        if scope_override(
            launch.start.kind,
            &launch.start.args,
            launch.hat.is_some(),
            launch.runtime.vaulted,
        ) || scope_override(
            launch.start.kind,
            &launch.approved_args,
            launch.hat.is_some(),
            launch.runtime.vaulted,
        ) {
            return Err("skill_scope_invalid: launch options override skill limits".into());
        }
        if let Some(h) = &launch.hat {
            let live = hat::load(&launch.home, &launch.project, &h.bot)?;
            if live.reviews_only != h.reviews_only
                || live.soul != h.soul
                || live.skills != h.skills
                || live.ceiling != h.ceiling
            {
                return Err("soul_changed".into());
            }
        }
        let grants = launch.effective_grants.as_ref().ok_or(plan::NO_GRANTS)?;
        if !plan.mounts.iter().map(|e| &e.name).eq(grants.skills.iter())
            || launch
                .session_preset_mcp
                .iter()
                .any(|n| !grants.mcp_servers.contains(n))
        {
            return Err("skill_scope_invalid: approved skills or servers changed".into());
        }
        let dir = launch.runtime.plugin.as_ref().ok_or(plan::PRIVATE)?;
        let vault = launch
            .runtime
            .vaulted
            .then(|| vault_dir(&launch.home))
            .transpose()?;
        for entry in &plan.mounts {
            if (vault
                .as_ref()
                .is_some_and(|dir| entry.root_dir.starts_with(dir))
                || crate::library::vault::restricted(&launch.home, &entry.name))
                && (vault
                    .as_ref()
                    .is_none_or(|dir| entry.root_dir != dir.join(&entry.name))
                    || !crate::library::vault::valid(&launch.home.join("library"), entry))
            {
                return Err("skill_scope_invalid: cannot verify vault skill".into());
            }
            project::verify(entry.root_dir.parent().ok_or(plan::SOURCE)?, entry)?
        }
        if !launch.session_preset_mcp.is_empty() {
            let current = mcp::Catalog::load(&launch.home)?;
            if current != launch.runtime.catalog {
                return Err(mcp::DENIED.into());
            }
        }
        project::verify_mounts(&dir.join("skills"), plan)?;
        if let Some(home) = launch.effective_codex_home() {
            project::verify_mounts(&home.join("skills"), plan)?
        }
    }
    Ok(())
}

pub(super) fn cleanup(home: &Path, id: &str) {
    if crate::store::valid_id(id) {
        // A vaulted Claude transcript belongs to the conversation, not this run.
        metered::cleanup(home, id);
        mcp::cleanup(home, id);
        hat::remove(home, id);
        if !home.join("seat-skills").is_symlink() {
            let _ = std::fs::remove_dir_all(project::seat(home, id));
        }
    }
}

pub(super) fn refresh_source(
    launch: &Launch,
    grants: &crate::api::EffectiveGrants,
) -> Result<(), String> {
    if launch.start.kind == AgentKind::Codex
        && (launch.home_lock
            || launch.no_mcp
            || launch.routing.is_some()
            || launch.hat.is_some()
            || launch.runtime.row.is_some()
            || launch.effective_grants_bot().is_some()
            || !launch.runtime.wanted.is_empty()
            || grants.native_mcp == crate::api::NativeMcp::Off)
    {
        let source = launch.codex_source_home(launch.config.as_ref().map(|(_, d)| d.as_path()));
        crate::codex_reset::refresh_before_copy(source.as_deref(), launch.config.is_some())?;
    }
    Ok(())
}

pub(super) fn clamp_vault_claude(launch: &mut Launch) -> Result<(), String> {
    let mut mode = "manual";
    for args in [&launch.start.args, &launch.approved_args] {
        if scope_override(AgentKind::Claude, args, launch.hat.is_some(), true) {
            return Err("skill_scope_invalid: launch options override skill limits".into());
        }
        if crate::caps::launched_read_only(AgentKind::Claude, args) {
            mode = "plan";
        }
    }
    // Preserve strict MCP isolation and discard permission switches carried by a restart.
    launch.permission = super::claude_modes::without_permission_flags(&launch.permission);
    if ![&launch.start.args, &launch.approved_args]
        .iter()
        .any(|a| crate::agent_permission::names(a, "--permission-mode"))
    {
        launch
            .permission
            .extend(["--permission-mode".into(), mode.into()]);
    }
    launch.ran_mode = Some(mode.into());
    Ok(())
}

fn scope_override(kind: AgentKind, args: &[String], hat: bool, vaulted: bool) -> bool {
    use crate::caps::bypass::{unquote, value};
    let keys: &[&str] = if hat {
        &["skills", "developer_instructions"]
    } else {
        &["skills"]
    };
    args.iter().enumerate().any(|(i, arg)| {
        let arg = unquote(arg);
        let flag = arg
            .split('=')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if vaulted && kind == AgentKind::Claude && flag == "--permission-mode" {
            let mode = arg
                .split_once('=')
                .map(|(_, v)| v)
                .or_else(|| args.get(i + 1).map(String::as_str));
            return !matches!(mode.map(unquote), Some("manual" | "plan"));
        }
        (vaulted
            && matches!(
                flag.as_str(),
                "--add-dir"
                    | "--search"
                    | "--enable"
                    | "--disable"
                    | "--tools"
                    | "--allowedtools"
                    | "--allowed-tools"
            ))
            || matches!(
                flag.as_str(),
                "--setting-sources"
                    | "--settings"
                    | "--plugin-dir"
                    | "--plugin-url"
                    | "--mcp-config"
            )
            || (hat
                && (flag.starts_with("--system-prompt")
                    || flag.starts_with("--append-system-prompt")))
            || kind == AgentKind::Codex
                && value(
                    arg,
                    args.get(i + 1).map(String::as_str),
                    "--config",
                    arg.starts_with("-c").then_some("-c"),
                )
                .is_some_and(|(v, _)| {
                    let key = unquote(v).to_ascii_lowercase();
                    crate::agent_permission::names_codex_key(&key, keys)
                        || (vaulted
                            && crate::agent_permission::names_codex_key(
                                &key,
                                &[
                                    "web_search",
                                    "features",
                                    "mcp_servers",
                                    "sandbox_workspace_write",
                                    "permissions",
                                ],
                            ))
                })
    })
}

pub(super) fn acp_scope(
    mut seat: Option<crate::api::SkillSeat>,
    mounted: bool,
) -> Option<crate::api::SkillSeat> {
    if let Some(row) = &mut seat {
        row.reason = if mounted { "skills" } else { "Scoped: partly" }.into();
    }
    seat
}

fn routed_role(
    role: &crate::roles::Role,
    stamp: &nunchiro_vocab::RouteStamp,
) -> Result<crate::roles::Role, String> {
    let mut role = role.clone();
    role.kind = match stamp.harness.as_str() {
        "claude" => AgentKind::Claude,
        "codex" => AgentKind::Codex,
        "acp:hermes" if stamp.pool.as_str() == meter::POOL => {
            role.agent = Some("hermes".into());
            AgentKind::Acp
        }
        h if role.kind == AgentKind::Acp && h == RoleFacts::of(&role).harness.as_str() => {
            AgentKind::Acp
        }
        _ => return Err("operation not granted".into()),
    };
    Ok(role)
}
