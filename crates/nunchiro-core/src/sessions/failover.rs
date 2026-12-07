//! ORCH-2 §2.6, §3.7 (O2-10): `nunchiro agent failover <seat> [--account <label>] [--model <m>]`
//! and `policy::Action::Failover`.
//!
//! Continues the same conversation on another permitted account (`account_carry::claude` for Claude;
//! account switch in the same checkout for Codex) or switches the model in place (`--model <m>`).
//! Strictly enforces K2/K3 account allowlist (caller's own, place account, or owner-only `Place.failover`),
//! preserves K4 one-writer, checkout key, `no_mcp`, `read_only`, `home_lock`, and `follows` lineage via
//! `Ledger::reseat_failover`, and resets the 3-strike start breaker when switching to another account.
use super::*;
use crate::ledger::{CustodyHolder, Ledger, Task};
use std::sync::Mutex;

/// Who invoked failover, determining account authority (K2/K3).
#[derive(Clone)]
enum Authority<'a> {
    Owner,
    Session(&'a crate::grants::Caller),
    Policy { place: PathBuf },
}

/// Pure K2/K3 allowlist check (§2.6): a non-owner caller may fail over ONLY to
/// (1) the caller's own account, (2) the place account (`Place.account`), or (3) `Place.failover`.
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

/// Picks the first registered account from `Place.failover` that differs from `current_account`.
pub(crate) fn next_failover_account(
    home: &Path,
    agent: crate::accounts::Agent,
    current_account: Option<&str>,
    place_failover: &[String],
) -> Option<String> {
    place_failover.iter().find_map(|label| {
        let trimmed = label.trim();
        if trimmed.is_empty() || current_account == Some(trimmed) {
            return None;
        }
        crate::accounts::folder_by_label(home, agent, trimmed)
            .ok()
            .map(|_| trimmed.to_string())
    })
}

/// Socket/HTTP dispatcher for off-lock `SwitchModel` (owner) and `AgentFailover` requests.
pub(crate) fn dispatch(
    registry: &Mutex<Sessions>,
    caller: Option<&crate::grants::Caller>,
    request: Request,
) -> Response {
    match request {
        Request::AgentFailover { id, account, model } => {
            serve(registry, caller, &id, account, model)
        }
        other => super::switch_hooks::switch_model(registry, other),
    }
}

/// Socket/HTTP entry point for `Request::AgentFailover`, run with no registry lock held.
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
        Some(account.to_string()),
        None,
    )
}

struct Plan {
    home: PathBuf,
    old_id: String,
    target_account: String,
    switched_account: bool,
    read_only: bool,
    parent: Option<String>,
    teammate: Option<String>,
    level: Option<crate::team::Level>,
    start_commit: Option<crate::diff::Base>,
    prior_account: Option<String>,
    prior_project: PathBuf,
    launch: Option<Launch>,
}

fn run(
    registry: &Mutex<Sessions>,
    auth: Authority<'_>,
    id: &str,
    account: Option<String>,
    model: Option<String>,
) -> Response {
    match build_plan(registry, &auth, id, account, model)? {
        PlanResult::ModelOnly { id, model } => super::switch_hooks::switch_model(
            registry,
            Request::SwitchModel {
                id,
                model: Some(model),
                effort: None,
                fast: None,
                ultracode: None,
            },
        ),
        PlanResult::Account(mut plan) => {
            let launch = plan.launch.take().ok_or("failover launch missing")?;
            let mut prepared = launch.prepare()?;
            commit_failover(registry, &auth, &plan, &mut prepared)
        }
    }
}

enum PlanResult {
    ModelOnly { id: String, model: String },
    Account(Box<Plan>),
}

fn build_plan(
    registry: &Mutex<Sessions>,
    auth: &Authority<'_>,
    id: &str,
    account: Option<String>,
    model: Option<String>,
) -> Result<PlanResult, String> {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    sessions.refresh()?;
    let entry = sessions.entry(id)?;
    let meta = entry.meta.clone();
    let entry_args = entry.args.clone();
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
    let place = ledger.place(&place_path);
    check_caller(&sessions, auth, &meta, task.as_ref(), &place_path)?;
    if let Some(m) = &model {
        validate_model(&sessions, meta.kind, m)?;
    }
    // Model-only in-place failover: no account requested, model requested.
    if account.is_none()
        && let Some(m) = model
    {
        return Ok(PlanResult::ModelOnly {
            id: id.to_string(),
            model: m,
        });
    }
    let agent = crate::accounts::agent_of(meta.kind)
        .ok_or("account failover is supported for Claude and Codex sessions")?;
    let target_account = match account {
        Some(raw) => {
            let trimmed = raw.trim().to_string();
            check_account_authority(&sessions, auth, &trimmed, &place)?;
            trimmed
        }
        None => match next_failover_account(&home, agent, meta.account.as_deref(), &place.failover)
        {
            Some(next) => next,
            None => {
                if let Some(t) = task.as_ref() {
                    raise_no_account(&mut sessions, &ledger, t, &meta.label);
                }
                return Err(
                    "failover_no_account: no permitted failover account is available; add failover accounts as owner or pass --model <m>"
                        .into(),
                );
            }
        },
    };
    let switched = is_different_account(meta.account.as_deref(), &target_account);
    if !switched {
        if let Some(m) = model {
            return Ok(PlanResult::ModelOnly {
                id: id.to_string(),
                model: m,
            });
        }
        return Err("failover_same_account: seat is already on that account".into());
    }
    let read_only = sessions.launched_read_only(id) || ledger.seats_read_only(&[id.to_string()]);
    let launch = build_failover_launch(
        &sessions,
        &meta,
        entry_args.as_deref(),
        &target_account,
        model,
        read_only,
        keep_open,
    )?;
    let asker = match auth {
        Authority::Owner => crate::plugins::Asker::Owner,
        Authority::Session(_) | Authority::Policy { .. } => crate::plugins::Asker::Agent,
    };
    crate::plugins::check_start(&home, asker, &launch.start)?;
    Ok(PlanResult::Account(Box::new(Plan {
        home,
        old_id: id.to_string(),
        target_account,
        switched_account: switched,
        read_only,
        parent: meta.parent.clone(),
        teammate: meta.teammate.clone(),
        level: meta.level,
        start_commit: meta.start_commit.clone(),
        prior_account: meta.account.clone(),
        prior_project: meta.project.clone(),
        launch: Some(launch),
    })))
}

fn is_different_account(current: Option<&str>, requested: &str) -> bool {
    match (current, requested.trim()) {
        (None, "") => false,
        (Some(cur), req) if cur == req => false,
        _ => true,
    }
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
            if meta.home_lock && !sessions.locked(&caller.id) {
                return Err("operation not granted".into());
            }
            let is_lead_self = sessions
                .session_place(&caller.id)
                .is_ok_and(|p| p == place_path)
                && (sessions.entries.get(&caller.id).is_some_and(|e| {
                    e.meta.teammate.is_some()
                        && sessions.team_lead_of(&caller.id) == e.meta.teammate
                }) || Ledger::open(&sessions.home)
                    .coordinator(place_path)
                    .as_deref()
                    == Some(caller.id.as_str()));
            if caller.id != meta.id && !sessions.started_by(meta, &caller.id) && !is_lead_self {
                return Err("outside session grants".into());
            }
            if task.is_some_and(|t| t.custody.holder == CustodyHolder::Owner) {
                return Err("owner holds custody of this task".into());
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

fn build_failover_launch(
    sessions: &Sessions,
    meta: &Session,
    entry_args: Option<&[String]>,
    target_account: &str,
    model: Option<String>,
    read_only: bool,
    keep_open: bool,
) -> Result<Launch, String> {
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
    let mut args = entry_args.map(|a| a.to_vec()).unwrap_or_default();
    crate::caps::strip_bypass(&mut args, PermissionChoice::Ask);
    if read_only && !args.iter().any(|a| a == READ_ONLY_ARG) {
        args.push(READ_ONLY_ARG.into());
    }
    if keep_open && !args.iter().any(|a| a == KEEP_OPEN_ARG) {
        args.push(KEEP_OPEN_ARG.into());
    }
    if meta.no_mcp && !args.iter().any(|a| a == NO_MCP_ARG) {
        args.push(NO_MCP_ARG.into());
    }
    let start = StartSession {
        kind: meta.kind,
        project: meta.project.clone(),
        worktree: false,
        label: meta.label.clone(),
        args,
        model: model.or_else(|| meta.model.clone()),
        effort: meta.effort.clone(),
        resume,
        account: Some(target_account.to_string()),
    };
    let mut launch = sessions.launch(start);
    launch.no_mcp = meta.no_mcp;
    launch.read_only = read_only;
    launch.keep_open = keep_open;
    launch.home_lock = meta.home_lock;
    launch.without_hooks = meta.without_hooks;
    launch.origin = meta.token_origin.clone();
    launch.ran_mode = meta.ran_mode.clone();
    launch.start_commit = meta.start_commit.clone();
    if meta.kind == AgentKind::Claude {
        launch.resume_config = Some(meta.config_dir.clone());
    }
    launch.resume_cwd = Some(cwd);
    Ok(launch)
}

/// TOCTOU re-check + atomic stop-old / start-new / reseat under `registry.lock()` -> `ledger::CHANGE`.
fn commit_failover(
    registry: &Mutex<Sessions>,
    auth: &Authority<'_>,
    plan: &Plan,
    prepared: &mut Launch,
) -> Response {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    if sessions.stopped() {
        return Err("core is stopping; nothing starts".into());
    }
    sessions.refresh()?;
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
    if !plan.read_only {
        let in_task = task.map(|t| (t.clone(), prepared.cwd.clone()));
        sessions.check_launch_checkout(&all, prepared, in_task.as_ref(), Some(&plan.old_id))?;
    }
    if let Some(t) = task {
        let live_other = |s: &str| s != plan.old_id && sessions.seat_now(s).live;
        if !plan.read_only {
            crate::ledger::one_writer(t, &live_other)?;
        }
        crate::ledger::under_limit(&all, &t.place, &live_other, &|l: &str| sessions.seat_of(l))?;
    }
    // Check everything `start` validates before stopping the running seat.
    sessions.start_checks(prepared)?;
    stop_prior_seat(&mut sessions, &plan.old_id)?;
    let mut session = sessions.start(prepared)?;
    prepared.committed = true;
    restore_failover_meta(&mut sessions, &mut session, plan);
    if let Err(e) = ledger.reseat_failover(
        std::slice::from_ref(&plan.old_id),
        &session.id,
        plan.read_only,
        plan.switched_account,
    ) {
        let _ = sessions.close(&session.id, false, false);
        return Err(e);
    }
    if let Some(t) = task {
        crate::events::tasks(&t.place);
    }
    Ok(Reply::Started { session })
}

fn stop_prior_seat(sessions: &mut Sessions, old_id: &str) -> Result<(), String> {
    let entry = sessions.entry(old_id)?;
    if entry.meta.state == SessionState::Running {
        if let Some(pty) = entry.pty.as_mut() {
            let pid = pty.pid();
            let started = pty.agent_started();
            agent_stopped(pty.stop(), pid, started)?;
        }
        if let Some(acp) = entry.acp.as_mut() {
            acp.stop();
        }
        entry.pty = None;
        entry.acp = None;
        entry.meta.pid = None;
        entry.meta.state = SessionState::Exited;
        sessions.queue.close(old_id, false)?;
        sessions.save()?;
    }
    Ok(())
}

fn restore_failover_meta(sessions: &mut Sessions, session: &mut Session, plan: &Plan) {
    if let Some(parent) = &plan.parent {
        sessions
            .grants
            .parents
            .insert(session.id.clone(), parent.clone());
        session.parent = Some(parent.clone());
    }
    if let Some(level) = plan.level {
        let _ = sessions.seated(&session.id, Some(level));
        session.level = Some(level);
    }
    if let Some(entry) = sessions.entries.get_mut(&session.id) {
        entry.meta.parent = plan.parent.clone();
        entry.meta.teammate = plan.teammate.clone();
        if let Some(commit) = &plan.start_commit {
            entry.meta.start_commit = Some(commit.clone());
        }
    }
    session.teammate = plan.teammate.clone();
    let _ = sessions.save();
}

fn raise_no_account(sessions: &mut Sessions, ledger: &Ledger, task: &Task, seat_name: &str) {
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
