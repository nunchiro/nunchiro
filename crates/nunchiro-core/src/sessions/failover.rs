//! ORCH-2 §2.6, §3.7 (O2-10): `nunchiro agent failover <seat> [--account <label>] [--model <m>]`
//! and `policy::Action::Failover`.
//!
//! Continues the same conversation on another permitted account (`account_carry::claude` for Claude;
//! account switch in the same checkout for Codex) or switches the model in place (`--model <m>`).
//! Strictly enforces K2/K3 account allowlist (caller's own, place account, or owner-only `Place.failover`),
//! preserves K4 one-writer, checkout key, `no_mcp`, `read_only`, `home_lock`, and `follows` lineage via
//! `Ledger::reseat_failover`, and resets the 3-strike start breaker once per open event on account switch.
use super::*;
use crate::ledger::resume::{self, StopPoint};
use crate::ledger::{CustodyHolder, Ledger, Task};
use crate::staffing::rows;
use std::sync::Mutex;

/// Who invoked failover, determining account authority (K2/K3).
#[derive(Clone)]
pub(super) enum Authority<'a> {
    Owner,
    Session(&'a crate::grants::Caller),
    Policy { place: PathBuf },
}

/// Pure K2/K3 allowlist check (§2.6): a non-owner caller may fail over ONLY to
/// (1) the caller's own account, (2) the place account (`Place.account`), or (3) `Place.failover`.
/// An empty label (`""`, meaning `"Your own"`) is permitted only when `caller_account.is_none()`.
pub(crate) fn account_permitted(
    requested: &str,
    caller_account: Option<&str>,
    place_account: Option<&str>,
    place_failover: &[String],
) -> bool {
    let req = requested.trim();
    if req.is_empty() {
        return caller_account.is_none();
    }
    caller_account == Some(req)
        || place_account == Some(req)
        || place_failover.iter().any(|a| a == req)
}

/// Collects account labels already tried in `seat_id`'s `follows` lineage on `task`.
pub(crate) fn lineage_accounts(sessions: &Sessions, task: &Task, seat_id: &str) -> Vec<String> {
    let root = crate::ledger::breaker::seat_lineage_root(task, seat_id);
    let mut out = vec![];
    for seat in &task.seats {
        if crate::ledger::breaker::seat_lineage_root(task, &seat.session) != root {
            continue;
        }
        if let Some(acct) = sessions
            .entries
            .get(&seat.session)
            .and_then(|e| e.meta.account.as_deref())
            && !out.iter().any(|a| a == acct)
        {
            out.push(acct.to_string());
        }
    }
    out
}

/// Advances cyclically past `current_account`'s index in `Place.failover` (`(pos + 1)..len` then
/// `0..pos`), skipping accounts already tried in the task's `follows` lineage.
pub(crate) fn next_failover_account(
    home: &Path,
    agent: crate::accounts::Agent,
    current_account: Option<&str>,
    place_failover: &[String],
    tried: &[String],
) -> Option<String> {
    let pos = current_account.and_then(|cur| place_failover.iter().position(|l| l.trim() == cur));
    let ordered: Vec<&String> = match pos {
        Some(i) => place_failover[i + 1..]
            .iter()
            .chain(&place_failover[..i])
            .collect(),
        None => place_failover.iter().collect(),
    };
    ordered.into_iter().find_map(|label| {
        let trimmed = label.trim();
        if trimmed.is_empty()
            || current_account == Some(trimmed)
            || tried.iter().any(|t| t == trimmed)
        {
            return None;
        }
        crate::accounts::folder_by_label(home, agent, trimmed)
            .ok()
            .map(|_| trimmed.to_string())
    })
}

/// Socket dispatcher for off-lock `SwitchModel` (owner) and `AgentFailover` requests.
pub(crate) fn dispatch(
    registry: &Mutex<Sessions>,
    caller: Option<&crate::grants::Caller>,
    request: Request,
) -> Response {
    match request {
        Request::Session(crate::api::SessionReq::AgentFailover { id, account, model }) => {
            serve(registry, caller, &id, account, model)
        }
        other => super::switch_hooks::switch_model(registry, other),
    }
}

/// Socket entry point for `Request::AgentFailover`, run with no registry lock held.
pub(crate) fn serve(
    registry: &Mutex<Sessions>,
    caller: Option<&crate::grants::Caller>,
    id: &str,
    account: Option<String>,
    model: Option<String>,
) -> Response {
    let auth = match caller {
        None => Authority::Owner,
        Some(c) => Authority::Session(c),
    };
    run(registry, auth, id, account, model)
}

/// Policy entry point for `policy::Action::Failover` (restricted strictly to `Place.failover`).
pub(crate) fn run_policy(
    registry: &Mutex<Sessions>,
    place: &Path,
    id: &str,
    account: &str,
) -> Response {
    run(
        registry,
        Authority::Policy {
            place: place.to_path_buf(),
        },
        id,
        (!account.is_empty()).then(|| account.to_string()),
        None,
    )
}

struct Plan {
    home: PathBuf,
    old_id: String,
    target_account: String,
    owner_move: bool,
    read_only: bool,
    teammate: Option<String>,
    level: Option<crate::team::Level>,
    start_commit: Option<crate::diff::Base>,
    prior_account: Option<String>,
    prior_project: PathBuf,
    machine_access: Option<crate::machines::MachineAccess>,
    carried_args: Vec<String>,
    launch: Option<Launch>,
    stop_point: Option<StopPoint>,
}

/// `old`: the state of the old run now, if it is known.
fn stop_point(plan: &Plan, old: Option<SessionState>) -> Option<StopPoint> {
    let task = Ledger::open(&plan.home).of_seat(&plan.old_id)?;
    let seat = task
        .seats
        .iter()
        .find(|s| s.session == plan.old_id && s.writes)?;
    let (dir, folder) = (resume::folder(&plan.home, seat)?, seat.worktree.clone());
    let mut text = resume::read(&plan.home, &task, &dir, resume::LIMIT).full;
    if old.is_none_or(|state| state == SessionState::Running) {
        text += "The earlier worker still ran when this was read. Run git status and git log again before you go on.\n";
    }
    Some(StopPoint {
        task: task.id,
        folder,
        text,
    })
}

fn run(
    registry: &Mutex<Sessions>,
    auth: Authority<'_>,
    id: &str,
    account: Option<String>,
    model: Option<String>,
) -> Response {
    match build_plan(registry, &auth, id, account, model)? {
        PlanResult::ModelOnly { id, model } => {
            let (check_id, chosen) = (id.clone(), model.clone());
            let protected = super::launch_plan::protected_seat(registry, &id)?;
            super::switch_hooks::switch_model_checked(
                registry,
                Request::Session(crate::api::SessionReq::SwitchModel {
                    id,
                    model: Some(model),
                    effort: None,
                    fast: None,
                    ultracode: None,
                }),
                |sessions| recheck_model_only(sessions, &auth, &check_id, &chosen, protected),
            )
        }
        PlanResult::Account(mut plan) => {
            let launch = plan.launch.take().ok_or("failover launch missing")?;
            let mut prepared = launch.prepare()?;
            if prepared.start.kind == AgentKind::Codex && prepared.ran_mode.is_none() {
                let stated = [&prepared.permission[..], &prepared.start.args[..]].concat();
                prepared.ran_mode =
                    crate::agent_permission::codex_mode(PermissionChoice::Ask, &stated)
                        .map(String::from);
            }
            let old = registry.lock().ok();
            let old = old.and_then(|s| Some(s.entries.get(id)?.meta.state));
            // Off the lock. Under it, only the text is used.
            plan.stop_point = stop_point(&plan, old);
            commit_failover(registry, &auth, &plan, &mut prepared)
        }
    }
}

fn recheck_model_only(
    sessions: &mut Sessions,
    auth: &Authority<'_>,
    id: &str,
    model: &str,
    protected: bool,
) -> Result<(), String> {
    sessions.refresh()?;
    recheck_caller_live(sessions, auth)?;
    let meta = sessions.entry(id)?.meta.clone();
    let ledger = Ledger::open(&sessions.home);
    let task = ledger.of_seat(id).filter(|t| t.closed.is_none());
    let place_path = task
        .as_ref()
        .map_or_else(|| meta.project.clone(), |t| t.place.clone());
    check_caller(sessions, auth, &meta, task.as_ref(), &place_path)?;
    let seat = (&meta, task.as_ref());
    check_asked_model(sessions, auth, seat, Some(model), protected)
}

fn recheck_caller_live(sessions: &Sessions, auth: &Authority<'_>) -> Result<(), String> {
    if let Authority::Session(caller) = auth {
        if sessions.token_of(caller).is_some()
            || super::start::lineage_vaulted(sessions, &caller.id)
        {
            return Err("operation not granted".into());
        }
        if !sessions
            .entries
            .get(&caller.id)
            .is_some_and(|e| sessions.agent_running(e))
        {
            return Err("caller session is no longer running".into());
        }
    }
    Ok(())
}

enum PlanResult {
    ModelOnly { id: String, model: String },
    Account(Box<Plan>),
}

impl PlanResult {
    fn model_only(id: &str, model: String) -> Self {
        Self::ModelOnly {
            id: id.to_string(),
            model,
        }
    }
}

fn build_plan(
    registry: &Mutex<Sessions>,
    auth: &Authority<'_>,
    id: &str,
    account: Option<String>,
    model: Option<String>,
) -> Result<PlanResult, String> {
    let rows = if account.is_none() && model.is_some() {
        Vec::new()
    } else {
        super::launch_plan::current_rows(registry)?
    };
    let protected = super::launch_plan::protected_seat(registry, id)?;
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    sessions.refresh()?;
    let entry = sessions.entry(id)?;
    let meta = entry.meta.clone();
    let entry_args = entry.args.clone().or_else(|| entry.launch.clone());
    let keep_open = sessions.grants.keep_open.contains(id);
    if meta.machine.is_some() {
        return Err("failover runs on the session's own machine".into());
    }
    let home = sessions.home.clone();
    let ledger = Ledger::open(&home);
    let task = ledger.of_seat(id).filter(|t| t.closed.is_none());
    let place_path = task
        .as_ref()
        .map_or_else(|| meta.project.clone(), |t| t.place.clone());
    check_caller(&sessions, auth, &meta, task.as_ref(), &place_path)?;
    check_strict_model(&meta, model.as_deref())?;
    let seat = (&meta, task.as_ref());
    check_asked_model(&sessions, auth, seat, model.as_deref(), protected)?;
    if account.is_none()
        && let Some(m) = model
    {
        return Ok(PlanResult::model_only(id, m));
    }
    let agent = crate::accounts::agent_of(meta.kind)
        .ok_or("account failover is supported for Claude and Codex sessions")?;
    let owner_move = matches!(auth, Authority::Owner) && account.is_some();
    let (target_account, reservation) = route_target(
        &mut sessions,
        &ledger,
        auth,
        &meta,
        task.as_ref(),
        &ledger.place(&place_path),
        agent,
        account,
        model.as_deref(),
        protected,
        &rows,
    )?;
    if !is_different_account(meta.account.as_deref(), &target_account) {
        if let Some(m) = model {
            return Ok(PlanResult::model_only(id, m));
        }
        return Err("failover_same_account: seat is already on that account".into());
    }
    if !matches!(auth, Authority::Owner)
        && let Some(t) = task
            .as_ref()
            .filter(|t| t.watch.breaker_open && t.watch.breaker_failover_used)
    {
        return Err(crate::ledger::breaker::open_refusal(&t.id));
    }
    let read_only = super::start::lineage_vaulted(&sessions, id)
        || sessions.launched_read_only(id)
        || ledger.seats_read_only(&[id.to_string()]);
    let (launch, carried_args) = build_failover_launch(
        &sessions,
        auth,
        &meta,
        entry_args.as_deref(),
        agent,
        &target_account,
        model,
        read_only,
        keep_open,
    )?;
    let launch = attach_replacement(launch, reservation)?;
    let asker = match auth {
        Authority::Owner => crate::plugins::Asker::Owner,
        Authority::Session(_) | Authority::Policy { .. } => crate::plugins::Asker::Agent,
    };
    crate::plugins::check_start(&home, asker, &launch.start)?;
    Ok(PlanResult::Account(Box::new(Plan {
        home,
        old_id: id.to_string(),
        target_account,
        owner_move,
        read_only,
        teammate: meta.teammate.clone(),
        level: meta.level,
        start_commit: meta.start_commit.clone(),
        prior_account: meta.account.clone(),
        prior_project: meta.project.clone(),
        machine_access: meta.machine_access,
        carried_args,
        launch: Some(launch),
        stop_point: None,
    })))
}

#[allow(clippy::too_many_arguments)]
fn resolve_target_account(
    sessions: &mut Sessions,
    ledger: &Ledger,
    auth: &Authority<'_>,
    meta: &Session,
    task: Option<&Task>,
    place: &crate::ledger::Place,
    agent: crate::accounts::Agent,
    account: Option<String>,
) -> Result<String, String> {
    match account {
        Some(raw) => {
            let trimmed = raw.trim().to_string();
            check_account_authority(sessions, auth, &trimmed, place)?;
            Ok(trimmed)
        }
        None => {
            let tried = task
                .map(|t| lineage_accounts(sessions, t, &meta.id))
                .unwrap_or_default();
            match next_failover_account(
                &sessions.home,
                agent,
                meta.account.as_deref(),
                &place.failover,
                &tried,
            ) {
                Some(next) => Ok(next),
                None => {
                    if let Some(t) = task {
                        raise_no_account(sessions, ledger, t, &meta.label);
                    }
                    no_account()
                }
            }
        }
    }
}

fn is_different_account(current: Option<&str>, requested: &str) -> bool {
    match (current, requested.trim()) {
        (None, "") => false,
        (Some(cur), req) if cur == req => false,
        _ => true,
    }
}

fn check_strict_model(meta: &Session, model: Option<&str>) -> Result<(), String> {
    let pinned = meta.route.as_ref().and_then(|r| r.model.as_deref());
    let running = meta.model.as_deref();
    if meta.model_strict
        && (model.is_some() && model != pinned.or(running) || pinned.is_some() && pinned != running)
    {
        return Err(
            "staffing_model_conflict: the running model does not match the staffed seat".into(),
        );
    }
    Ok(())
}

fn check_asked_model(
    sessions: &Sessions,
    auth: &Authority<'_>,
    (meta, task): (&Session, Option<&Task>),
    model: Option<&str>,
    protected: bool,
) -> Result<(), String> {
    let Some(model) = model else { return Ok(()) };
    validate_model(sessions, meta.kind, model)?;
    if matches!(auth, Authority::Owner) {
        return Ok(());
    }
    super::launch_plan::model_allowed(sessions, task, &meta.id, model, protected)
}

fn validate_model(sessions: &Sessions, kind: AgentKind, model: &str) -> Result<(), String> {
    match kind {
        AgentKind::Acp => Ok(()),
        AgentKind::Codex => sessions.check_stored_model(kind, Some(model), None),
        _ => check_model(kind, Some(model), None),
    }
}

fn check_caller(
    sessions: &Sessions,
    auth: &Authority<'_>,
    meta: &Session,
    task: Option<&Task>,
    place_path: &Path,
) -> Result<(), String> {
    match auth {
        Authority::Owner => Ok(()),
        Authority::Policy { place } => {
            if place != place_path {
                return Err("outside session grants".into());
            }
            if task.is_some_and(|t| t.custody.holder == CustodyHolder::Owner) {
                return Err("owner holds custody of this task".into());
            }
            Ok(())
        }
        Authority::Session(caller) => {
            if sessions.token_of(caller).is_some()
                || super::start::lineage_vaulted(sessions, &caller.id)
            {
                return Err("operation not granted".into());
            }
            if meta.home_lock && !sessions.locked(&caller.id) {
                return Err("operation not granted".into());
            }
            // Never allow non-self failover of the place coordinator.
            if caller.id != meta.id && sessions.not_the_coordinator(&meta.id).is_err() {
                return Err("outside session grants".into());
            }
            let self_or_child = caller.id == meta.id || sessions.started_by(meta, &caller.id);
            let Some(t) = task else {
                // Unseated personal/owner tabs: only Owner, self, or direct starter.
                return self_or_child
                    .then_some(())
                    .ok_or_else(|| "outside session grants".into());
            };
            if t.custody.holder == CustodyHolder::Owner {
                return Err("owner holds custody of this task".into());
            }
            let same_place = sessions
                .session_place(&caller.id)
                .is_ok_and(|p| p == place_path);
            let is_task_lead = same_place
                && (t.lead.is_some()
                    && sessions.entries.get(&caller.id).is_some_and(|e| {
                        e.meta.teammate.is_some()
                            && e.meta.teammate == t.lead
                            && sessions.team_lead_of(&caller.id) == t.lead
                    })
                    || Ledger::open(&sessions.home)
                        .coordinator(place_path)
                        .as_deref()
                        == Some(caller.id.as_str()));
            if !self_or_child && !is_task_lead {
                return Err("outside session grants".into());
            }
            Ok(())
        }
    }
}

fn check_account_authority(
    sessions: &Sessions,
    auth: &Authority<'_>,
    requested: &str,
    place: &crate::ledger::Place,
) -> Result<(), String> {
    match auth {
        Authority::Owner => Ok(()),
        Authority::Policy { .. } => {
            if !requested.is_empty() && place.failover.iter().any(|a| a == requested) {
                Ok(())
            } else {
                Err("failover_account_denied: account is not in place failover list".into())
            }
        }
        Authority::Session(caller) => {
            let remote = sessions.grants.remote.contains(&caller.id);
            if requested.is_empty() {
                let own_unlabeled = !remote
                    && sessions.token_of(caller).is_none()
                    && sessions
                        .entries
                        .get(&caller.id)
                        .is_some_and(|e| e.meta.account.is_none());
                return own_unlabeled.then_some(()).ok_or_else(|| {
                    "failover_account_denied: account is not permitted (allowed: caller's own, place account, or place failover list)"
                        .into()
                });
            }
            let caller_acct = sessions.caller_account(caller, remote);
            let place_acct = (!remote).then(|| place.account.clone()).flatten();
            let failover_list: &[String] = if remote { &[] } else { &place.failover };
            if account_permitted(
                requested,
                caller_acct.as_deref(),
                place_acct.as_deref(),
                failover_list,
            ) {
                Ok(())
            } else {
                Err(
                    "failover_account_denied: account is not permitted (allowed: caller's own, place account, or place failover list)"
                        .into(),
                )
            }
        }
    }
}

/// Drops old `no_mcp_args` flags so `Launch::prepare`'s `settle_no_mcp` recomputes them for the target account.
fn strip_old_no_mcp(kind: AgentKind, perm: &mut Vec<String>) {
    match kind {
        AgentKind::Claude => perm.retain(|a| a != "--strict-mcp-config"),
        AgentKind::Codex => {
            let mut kept = Vec::with_capacity(perm.len());
            let mut i = 0;
            while i < perm.len() {
                if matches!(perm[i].as_str(), "-c" | "--config")
                    && perm.get(i + 1).is_some_and(|v| {
                        v.starts_with("mcp_servers.") && v.ends_with(".enabled=false")
                    })
                {
                    i += 2;
                    continue;
                }
                kept.push(perm[i].clone());
                i += 1;
            }
            *perm = kept;
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
#[cfg_attr(test, allow(dead_code))]
pub(super) fn build_failover_launch(
    sessions: &Sessions,
    auth: &Authority<'_>,
    meta: &Session,
    entry_args: Option<&[String]>,
    agent: crate::accounts::Agent,
    target_account: &str,
    model: Option<String>,
    read_only: bool,
    keep_open: bool,
) -> Result<(Launch, Vec<String>), String> {
    let cwd = if meta.cwd.is_dir() {
        meta.cwd.clone()
    } else {
        meta.project.clone()
    };
    if !cwd.is_dir() {
        return Err("seat folder is gone; cannot fail over".into());
    }
    let resume = if meta.kind == AgentKind::Claude {
        Some(
            meta.agent_session_id
                .clone()
                .ok_or("Claude has not reported its conversation id yet")?,
        )
    } else {
        None
    };
    let carried = match meta.kind {
        AgentKind::Claude => {
            let raw = entry_args
                .ok_or("this session's launch arguments are not on record; cannot fail over")?;
            super::claude_modes::carried_claude_args(raw.to_vec())?
        }
        AgentKind::Codex => super::launch::carried_codex_args(entry_args)?,
        _ => vec![],
    };
    let target_acct = if target_account.is_empty() {
        None
    } else {
        Some(crate::accounts::folder_by_label(
            &sessions.home,
            agent,
            target_account,
        )?)
    };
    let (clean_args, permission, ran_mode, bypass_disabled) = if meta.home_lock {
        // Home seat lock recomputes its locked permission in `Launch::prepare`.
        (carried, vec![], meta.ran_mode.clone(), false)
    } else {
        let rl = restore_failover_permission(
            sessions,
            auth,
            meta,
            carried,
            target_acct.as_ref(),
            &cwd,
            read_only,
        )?;
        (rl.args, rl.permission, rl.ran_mode, rl.bypass_disabled)
    };
    let mut start_args = clean_args.clone();
    if read_only && !start_args.iter().any(|a| a == READ_ONLY_ARG) {
        start_args.push(READ_ONLY_ARG.into());
    }
    if keep_open && !start_args.iter().any(|a| a == KEEP_OPEN_ARG) {
        start_args.push(KEEP_OPEN_ARG.into());
    }
    if meta.no_mcp && !start_args.iter().any(|a| a == NO_MCP_ARG) {
        start_args.push(NO_MCP_ARG.into());
    }
    let start = StartSession {
        kind: meta.kind,
        project: meta.project.clone(),
        worktree: false,
        label: meta.label.clone(),
        args: start_args,
        model: model.or_else(|| meta.model.clone()),
        effort: meta.effort.clone(),
        resume,
        account: Some(target_account.to_string()),
        permission_mode: None,
    };
    let mut launch = sessions.launch(start);
    launch = launch.with_inherited_machine_cap(meta.machine_access);
    launch.no_mcp = meta.no_mcp;
    launch.read_only = read_only;
    launch.keep_open = keep_open;
    launch.hands_requested = false;
    launch.hands_carried |= meta.reach.is_some_and(|r| r.hands);
    launch.home_lock = meta.home_lock;
    launch.without_hooks = meta.without_hooks;
    launch.teammate = meta.teammate.clone();
    super::start::carry_grants_from_meta(sessions, &mut launch, meta);
    launch.origin = meta.token_origin.clone();
    launch.permission = permission;
    launch.ran_mode = ran_mode;
    launch.bypass_disabled = bypass_disabled;
    launch.start_commit = meta.start_commit.clone();
    if meta.kind == AgentKind::Claude {
        launch.resume_config = Some(meta.config_dir.clone());
    }
    launch.resume_cwd = Some(cwd);
    launch.follow(sessions, &meta.id);
    // A session that still runs keeps its mode on the other account.
    let entry = sessions.entries.get(&meta.id);
    if entry.is_some_and(|e| !e.agent_live()) {
        let typed = entry_args.is_some_and(|args| !args.is_empty());
        launch.goes_on_from(sessions, &meta.id, typed);
    }
    Ok((launch, clean_args))
}

fn restore_failover_permission(
    sessions: &Sessions,
    auth: &Authority<'_>,
    meta: &Session,
    carried: Vec<String>,
    target_acct: Option<&(PathBuf, String)>,
    cwd: &Path,
    read_only: bool,
) -> Result<super::claude_modes::RestartLaunch, String> {
    let mut rl = sessions.restart_permission(&meta.id, carried, vec![], target_acct, cwd, false)?;
    strip_old_no_mcp(meta.kind, &mut rl.permission);
    let is_owner = matches!(auth, Authority::Owner);
    if !is_owner {
        crate::caps::strip_bypass(&mut rl.args, PermissionChoice::Ask);
        crate::caps::strip_bypass(&mut rl.permission, PermissionChoice::Ask);
    }
    if let Some(access) = meta.machine_access
        && access < crate::machines::MachineAccess::FullAccess
    {
        let cap = crate::agent_permission::capped_choice(access, PermissionChoice::FullAccess);
        crate::caps::strip_bypass(&mut rl.args, cap);
        crate::caps::strip_bypass(&mut rl.permission, cap);
    }
    if meta.kind == AgentKind::Claude {
        if read_only {
            rl.permission.retain(|a| {
                a != "--permission-mode"
                    && !a.starts_with("--permission-mode=")
                    && a != "acceptEdits"
                    && a != "manual"
                    && a != "plan"
            });
            rl.permission
                .extend(["--permission-mode".into(), "plan".into()]);
            rl.ran_mode = Some("plan".into());
        } else {
            let has_mode = rl
                .permission
                .iter()
                .any(|a| a == "--permission-mode" || a.starts_with("--permission-mode="));
            if !has_mode {
                rl.permission
                    .extend(["--permission-mode".into(), "manual".into()]);
                rl.ran_mode = Some("manual".into());
            }
        }
    } else if meta.kind == AgentKind::Codex {
        if read_only
            && !crate::caps::launched_read_only(AgentKind::Codex, &rl.args)
            && !crate::caps::launched_read_only(AgentKind::Codex, &rl.permission)
        {
            rl.permission
                .extend(["--sandbox".into(), "read-only".into()]);
        }
        let stated = [&rl.permission[..], &rl.args[..]].concat();
        rl.permission
            .extend(crate::agent_permission::internal_codex_mode(&stated));
    }
    Ok(rl)
}

fn precheck_replacement(
    sessions: &Sessions,
    meta: &Session,
    prepared: &Launch,
    plan: &Plan,
    task: Option<&Task>,
) -> Result<(), String> {
    // On work that waits, and for a seat without a model name, the core chose the model. `build_plan` checked a model
    // that somebody asked for.
    let row = (prepared.routing.as_ref()).and_then(|r| r.plan.stamp.row.as_deref());
    let chosen = row.is_some_and(rows::waits) || rows::table_on() && meta.model.is_none();
    let model = prepared.start.model.as_deref().filter(|_| !chosen);
    check_strict_model(meta, model)?;
    sessions.start_checks(prepared)?;
    let reach = sessions.derive_start_reach(prepared, Some(&plan.old_id))?;
    if let Some(r) = &prepared.routing {
        let t = task
            .filter(|t| t.id == r.plan.task)
            .ok_or("operation not granted")?;
        super::launch_plan::checked_stamp(sessions, prepared, reach)?;
        super::launch_plan::kind_still(prepared)?;
        t.bindable_route(&r.receipt)?;
    } else {
        if task.is_some() {
            return Err("operation not granted".into());
        }
        super::launch_plan::standalone_plan(sessions, prepared, plan.owner_move)?;
    }
    Ok(())
}

/// TOCTOU re-check + atomic stop-old / start-new / reseat under `registry.lock()` -> `ledger::CHANGE`.
fn commit_failover(
    registry: &Mutex<Sessions>,
    auth: &Authority<'_>,
    plan: &Plan,
    prepared: &mut Launch,
) -> Response {
    super::launch_plan::path_still(prepared)?;
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    if sessions.stopped() {
        return Err("core is stopping; nothing starts".into());
    }
    sessions.refresh()?;
    recheck_caller_live(&sessions, auth)?;
    let meta = sessions.entry(&plan.old_id)?.meta.clone();
    if meta.account != plan.prior_account || meta.project != plan.prior_project {
        return Err("seat changed before failover could commit; retry".into());
    }
    let ledger = Ledger::open(&plan.home);
    let all = ledger.list()?;
    let task = all
        .iter()
        .find(|t| t.closed.is_none() && t.seats.iter().any(|s| s.session == plan.old_id));
    let place_path = task
        .map(|t| t.place.clone())
        .unwrap_or_else(|| meta.project.clone());
    let place = ledger.place(&place_path);
    check_caller(&sessions, auth, &meta, task, &place_path)?;
    check_account_authority(&sessions, auth, &plan.target_account, &place)?;
    let is_owner = matches!(auth, Authority::Owner);
    if !is_owner
        && let Some(t) = task.filter(|t| t.watch.breaker_open && t.watch.breaker_failover_used)
    {
        return Err(crate::ledger::breaker::open_refusal(&t.id));
    }
    if !plan.read_only {
        let in_task = task.map(|t| (t.clone(), prepared.cwd.clone()));
        sessions.check_launch_checkout(
            &all,
            prepared,
            in_task.as_ref(),
            None,
            Some(&plan.old_id),
        )?;
    }
    if let Some(t) = task {
        let live_other = |s: &str| s != plan.old_id && sessions.seat_now(s).live;
        if !plan.read_only {
            crate::ledger::one_writer(t, &live_other)?;
        }
        crate::ledger::under_limit(&all, &t.place, &live_other, &|l: &str| sessions.seat_of(l))?;
    }
    precheck_replacement(&sessions, &meta, prepared, plan, task)?;
    super::memory::keep_outside(&sessions, &plan.old_id, &prepared.id)?;
    let new = prepared.id.clone();
    let (session, breaker_reset) = super::wake::restarts(&mut sessions, &plan.old_id, &new, |s| {
        replace_seat(s, &meta, plan, prepared, task, is_owner)
    })?;
    if !plan.owner_move
        && let Some(old) = super::launch_plan::session_pool(&meta)
    {
        let retry = sessions
            .quota_until(&meta.id)
            .and_then(|n| u64::try_from(n).ok())
            .map(|n| n.saturating_mul(1000))
            .unwrap_or_else(|| queue::now_ms().saturating_add(60_000));
        sessions.worker_slots.cooldowns.block(old, retry);
    }
    if let Some(t) = task {
        if breaker_reset {
            let _ = sessions.retire_item_ask(&t.id);
        }
        let stop_point = plan.stop_point.as_ref();
        let stop_point = stop_point.and_then(|p| p.text_for(t, &plan.old_id));
        send_continuation_line(&mut sessions, &session, t, &plan.target_account, stop_point);
        crate::events::tasks(&t.place);
    }
    Ok(Reply::Started {
        session,
        placed: None,
    })
}

/// The run in `meta` stops and `prepared` takes its place and its seat. Says whether that reset the breaker of a task.
fn replace_seat(
    sessions: &mut Sessions,
    meta: &Session,
    plan: &Plan,
    prepared: &mut Launch,
    task: Option<&Task>,
    is_owner: bool,
) -> Result<(Session, bool), String> {
    stop_prior_seat(sessions, &plan.old_id, is_owner)?;
    if sessions.seat_now(&plan.old_id).live {
        return Err("session holder did not answer; the agent still runs".into());
    }
    super::wake::unheard(sessions, &plan.old_id);
    let stopped = sessions.entry(&plan.old_id)?.meta.clone();
    prepared.limit.after = Some(plan.old_id.clone());
    let mut session = replace_run(sessions, prepared, &plan.old_id)?;
    prepared.committed = true;
    role_skills::follow(sessions, meta.role_skills.clone(), &session.id);
    restore_failover_meta(sessions, &mut session, plan);
    let ledger = Ledger::open(&plan.home);
    let old = std::slice::from_ref(&plan.old_id);
    let live = |s: &str| s != plan.old_id && sessions.seat_now(s).live;
    let moved = ledger.reseat_failover(old, &session.id, plan.read_only, true, is_owner, &live);
    #[cfg(test)]
    let moved = SEAT_STAYS.take().map_or(moved, |hook| Err(hook()));
    if moved.is_err() {
        undo_replacement(sessions, stopped, &session.id);
        if let Some(t) = task {
            ledger.retire_unassigned(&t.id, &session.id);
        }
    }
    moved.map(|reset| (session, reset))
}

/// The session `new` that replaced `old` could not take its seat: it is closed, and `old` is as it was after its stop.
fn undo_replacement(sessions: &mut Sessions, old: Session, new: &str) {
    let (ledger, id) = (Ledger::open(&sessions.home), old.id.clone());
    // First the old row, on disk too (a Claude start has removed it), then the role, as the close of a Lead takes it away.
    let row = sessions.entries.entry(id.clone());
    row.or_insert_with(|| super::persist::loaded_entry(&sessions.home, old));
    let _ = (sessions.save()).and_then(|()| ledger.lead_back(&id, new, None, |_| None));
    if ledger.leads(new).is_ok_and(|leads| !leads) {
        let _ = sessions.close(new, false, false);
    } else {
        // The role still names `new`: `wake::follow` gives it back, as `new` is closed, or will be when its agent ends.
        let pid = sessions.entries.get(new).and_then(|e| e.meta.pid);
        if sessions.close_unsaved(new, false).is_err() {
            super::exit_proof::record_hold(sessions, new, Vec::from_iter(pid), false, true);
        }
    }
    let unsaved = &sessions.unsaved; // a tick saves what the close could not
    unsaved.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub(super) fn send_continuation_line(
    sessions: &mut Sessions,
    session: &Session,
    task: &Task,
    target_account: &str,
    stop_point: Option<&str>,
) {
    let ledger = Ledger::open(&sessions.home);
    if let Some(moved) = ledger.of_seat(&session.id)
        && let Some(d) = moved
            .seats
            .iter()
            .find(|seat| seat.session == session.id && seat.counts_as_verdict())
            .and_then(|seat| seat.brief_delivery.as_ref())
    {
        let brief = crate::ledger::compose_review_brief(
            &sessions.home,
            &moved,
            d.revision.as_deref(),
            "HEAD",
            None,
            None,
        );
        if let Ok(Some(send)) = review_line(sessions, &session.id, brief) {
            let _ = crate::ledger::round::record(&ledger, &moved.id, &session.id, &send);
        }
        return;
    }
    let acct = if target_account.is_empty() {
        "default"
    } else {
        target_account
    };
    let mut line = if session.kind == AgentKind::Codex {
        format!(
            "Continued on account {acct} for task {}: run `nunchiro task show {}` and continue the work.",
            task.id, task.id
        )
    } else {
        format!(
            "Continued on account {acct} for task {}: resume your work from where you left off.",
            task.id
        )
    };
    if let Some(text) = stop_point {
        line += &format!("\n{text}");
    }
    if let Ok(Some(send)) = sessions.core_line(&session.id, line)
        && stop_point.is_some()
    {
        sessions.send_meta.stop_lines.insert(send.id);
    }
}

#[cfg(test)]
pub(super) fn stop_prior_seat_for_test(
    sessions: &mut Sessions,
    old_id: &str,
    owner: bool,
) -> Result<(), String> {
    stop_prior_seat(sessions, old_id, owner)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn build_failover_launch_for_test(
    sessions: &Sessions,
    is_owner: bool,
    caller: Option<&crate::grants::Caller>,
    meta: &Session,
    entry_args: Option<&[String]>,
    agent: crate::accounts::Agent,
    target_account: &str,
    read_only: bool,
) -> Result<(Launch, Vec<String>), String> {
    let auth = if is_owner {
        Authority::Owner
    } else {
        Authority::Session(caller.expect("non-owner test caller"))
    };
    build_failover_launch(
        sessions,
        &auth,
        meta,
        entry_args,
        agent,
        target_account,
        None,
        read_only,
        false,
    )
}

pub(super) fn stop_prior_seat(
    sessions: &mut Sessions,
    old_id: &str,
    owner: bool,
) -> Result<(), String> {
    let home = sessions.home.clone();
    let entry = sessions.entry(old_id)?;
    if entry.meta.state == SessionState::Running {
        if let Some(stale) = entry.stale.as_ref() {
            if !stop_stale(stale, owner) {
                return Err("session holder did not answer; the agent still runs".into());
            }
            let group_alive = i32::try_from(stale.pid)
                .ok()
                .and_then(crate::holder::local::group_live);
            if group_alive != Some(false) {
                return Err("session holder did not answer; the agent still runs".into());
            }
            entry.stale = None;
        }
        if let Some(pty) = entry.pty.as_mut() {
            let pid = pty.pid();
            let started = pty.agent_started();
            agent_stopped(pty.stop(), pid, started)?;
        }
        if let Some(acp) = entry.acp.as_mut() {
            acp.stop();
        }
        if let Some(token) = entry.token.take() {
            crate::logs::unregister(&token);
        }
        entry.pty = None;
        entry.acp = None;
        entry.token_hash = None;
        entry.meta.pid = None;
        entry.meta.holder_status = None;
        entry.meta.state = resumable(&entry.meta);
        cancel_queue(&home, entry);
        cap_log(&mut entry.meta.send_log);
        sessions.queue.close(old_id, false)?;
        remove_hooks(&sessions.home, old_id)?;
        crate::sandbox::daily::remove_daily_profile(&sessions.home, old_id);
        sessions.save()?;
    }
    super::hands_steer::release(&mut sessions.queue, old_id);
    Ok(())
}

/// Starts the run that replaces `old_id`. Codex starts a new conversation, so the replaced run's row stays: without the
/// mark it no longer proves the right of a Lead on another Mac to a restarted core (`wake::forwarded_link`). Its parent
/// stays, a repeated start finds the row by it. A run with no such Lead keeps the mark: it alone says that the row came
/// from another Mac. The mark goes before the start, so no save holds both the replacement and the old right.
fn replace_run(
    sessions: &mut Sessions,
    prepared: &Launch,
    old_id: &str,
) -> Result<Session, String> {
    let given = sessions.entries.get_mut(old_id).filter(|old| {
        old.meta.remote_worker
            && (old.meta.parent.as_deref())
                .is_some_and(|p| crate::machines::caller_lead_id(p).is_some())
    });
    let unmarked = given.map(|old| old.meta.remote_worker = false).is_some();
    let started = prepared.replace(sessions, old_id);
    if started.is_err()
        && unmarked
        && let Some(old) = sessions.entries.get_mut(old_id)
    {
        // Nothing replaced it. The launch record may have been saved without the mark; a save that fails is retried.
        old.meta.remote_worker = true;
        sessions
            .unsaved
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Err(e) = sessions.save_unsaved() {
            eprintln!("session {old_id}: failed account move not saved yet: {e}");
        }
    }
    started
}

fn restore_failover_meta(sessions: &mut Sessions, session: &mut Session, plan: &Plan) {
    let under = session.lineage.under.as_deref();
    let limit = |line| super::start::limit::limit_of(sessions, line);
    let cap = under.map_or(PermissionChoice::FullAccess, limit);
    if let Some(level) = plan.level {
        let _ = sessions.seated(&session.id, Some(level), None);
        session.level = Some(level);
    }
    if let Some(entry) = sessions.entries.get_mut(&session.id) {
        entry.meta.teammate = plan.teammate.clone();
        if let Some(commit) = &plan.start_commit {
            entry.meta.start_commit = Some(commit.clone());
        }
        if let Some(access) = plan.machine_access {
            entry.meta.machine_access = Some(
                entry
                    .meta
                    .machine_access
                    .map_or(access, |prev| prev.min(access)),
            );
        }
        let mut args = plan.carried_args.clone();
        super::start::limit::strip_above(session.kind, &mut args, cap);
        entry.launch = Some(args.clone());
        entry.args = Some(args);
    }
    session.teammate = plan.teammate.clone();
    session.machine_access = sessions
        .entries
        .get(&session.id)
        .and_then(|e| e.meta.machine_access);
    let _ = sessions.save();
}

pub(super) fn no_account<T>() -> Result<T, String> {
    Err("failover_no_account: no permitted failover account is available; add failover accounts as owner or pass --model <m>".into())
}
pub(super) fn raise_no_account(
    sessions: &mut Sessions,
    ledger: &Ledger,
    task: &Task,
    seat_name: &str,
) {
    if task.ask.is_some() {
        return;
    }
    let now = queue::now_ms();
    let Ok(ask_id) = store::new_id() else {
        return;
    };
    let text = format!(
        "No permitted failover account is available for {seat_name} on task {}. Add failover accounts or switch manually.",
        task.id
    );
    let Ok(ask) = crate::ledger::Ask::new(format!("failover-{ask_id}"), &text, vec![], "core", now)
    else {
        return;
    };
    if let Ok(updated) = ledger.change_task_with_wakes(&task.id, |t, _| {
        if t.ask.is_some() || t.closed.is_some() {
            return Ok(false);
        }
        t.set_ask(ask.clone())?;
        t.updated = now;
        Ok(true)
    }) && let Some(saved) = &updated.ask
    {
        let _ = sessions.ask_item("core", &updated, saved);
        crate::events::tasks(&updated.place);
    }
}

#[allow(clippy::too_many_arguments)]
fn route_target(
    sessions: &mut Sessions,
    ledger: &Ledger,
    auth: &Authority,
    meta: &Session,
    task: Option<&Task>,
    place: &crate::ledger::Place,
    agent: crate::accounts::Agent,
    account: Option<String>,
    model: Option<&str>,
    protected: bool,
    rows: &[crate::usage::Row],
) -> Result<(String, Option<super::launch_plan::Reservation>), String> {
    if let Some(a) = &account
        && !is_different_account(meta.account.as_deref(), a)
    {
        check_account_authority(sessions, auth, a.trim(), place)?;
        return Ok((a.trim().to_owned(), None));
    }
    let (target_account, reservation) = if let Some(t) = task {
        let caller = match auth {
            Authority::Session(c) => Some(c.id.as_str()),
            _ => None,
        };
        if let Some(a) = &account {
            check_account_authority(sessions, auth, a.trim(), place)?;
        }
        let (label, r) = super::launch_plan::replacement(
            sessions,
            t,
            meta,
            place,
            account.as_deref().map(str::trim),
            model,
            caller,
            matches!(auth, Authority::Owner) && account.is_some(),
            protected,
            rows,
        )?;
        check_account_authority(sessions, auth, &label, place)?;
        (label, Some(r))
    } else {
        (
            resolve_target_account(sessions, ledger, auth, meta, task, place, agent, account)?,
            None,
        )
    };
    Ok((target_account, reservation))
}

fn attach_replacement(
    mut launch: Launch,
    mut reservation: Option<super::launch_plan::Reservation>,
) -> Result<Launch, String> {
    if let Some(r) = &mut reservation {
        if rows::table_on() && (r.plan.strict || r.plan.stamp.row.is_some()) {
            launch.start.model.clone_from(&r.plan.stamp.model);
            launch.start.effort.clone_from(&r.plan.stamp.effort);
        }
        if !r.plan.strict {
            r.plan.stamp.model.clone_from(&launch.start.model);
        }
        r.plan.stamp.effort.clone_from(&launch.start.effort);
        r.plan.start = serde_json::to_value(&launch.start).map_err(|e| e.to_string())?;
    }
    super::launch_plan::attach(launch, reservation)
}

#[cfg(test)]
mod tests;
