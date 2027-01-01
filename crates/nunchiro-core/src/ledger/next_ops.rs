//! Request-side dispatch for `task release`, `task unrelease`, and `task next` (`board next`).
use super::next::NextHost;
use super::ops::{Ask, By, CloseRegistry};
use super::{Ledger, next, views};

pub(super) fn serve_release(
    registry: &CloseRegistry,
    caller: Option<&crate::grants::Caller>,
    ask: Ask,
    ready: bool,
) -> crate::api::Response {
    let now = crate::queue::now_ms();
    let id = ask
        .id
        .as_deref()
        .ok_or("name the task: its id is in `nunchiro task list`")?;
    let opt_wt = ask
        .path
        .as_deref()
        .map(std::fs::canonicalize)
        .transpose()
        .map_err(|e| e.to_string())?;
    let home = registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .home()
        .to_path_buf();
    let role_probe = if ready {
        Some(next::probe_role_off_lock(&home, &ask.text)?)
    } else {
        None
    };
    let task = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let who = By::Caller(caller).who(&sessions, &ask)?;
        if !who.decides || caller.is_some_and(|c| sessions.is_remote_session(&c.id)) {
            return Err("only the coordinator of a place or the user may release a task".into());
        }
        let ledger = Ledger::open(&home);
        let place = match who.place {
            Some(p) => p,
            None => ledger
                .list()?
                .into_iter()
                .find(|t| t.id == id)
                .map(|t| t.place)
                .ok_or_else(|| format!("no task {id} in this place"))?,
        };
        if let Some(wt) = &opt_wt
            && sessions
                .recorded_worktree(wt)
                .is_none_or(|w| w.project != place || w.missing)
        {
            return Err("not a managed worktree of this task's project".into());
        }
        next::set_ready(
            &ledger,
            &home,
            &place,
            &who.name,
            who.session.as_deref(),
            id,
            role_probe.as_ref(),
            opt_wt.as_deref(),
            now,
        )?
    };
    crate::events::tasks(&task.place);
    Ok(crate::api::Reply::Tasks {
        tasks: views(registry, &home, vec![task], true)?,
        place: None,
    })
}

pub(super) fn serve_next(
    registry: &CloseRegistry,
    caller: Option<&crate::grants::Caller>,
    ask: Ask,
) -> crate::api::Response {
    let now = crate::queue::now_ms();
    let caller = caller.ok_or("task next requires a live local builder session")?;
    let req_n = ask
        .item
        .as_ref()
        .and_then(|p| p.request_id.as_deref())
        .map(str::trim)
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n >= 1)
        .ok_or("task next requires --request <n> (positive integer)")?;
    let (home, initial) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let facts = sessions.next_facts(&caller.id, ask.project.as_deref())?;
        (sessions.home().to_path_buf(), facts)
    };
    let ledger = Ledger::open(&home);
    let hit = next::replay_take(&ledger, &caller.id, req_n)?;
    let prepared = if hit.is_none() {
        let mut tasks = ledger.list()?;
        super::record::close_merged_in(
            registry,
            &home,
            &mut tasks,
            Some(&initial.place),
            None,
            now,
        )?;
        let rows = super::staff::rows_for_staffing(registry, true)?;
        Some((rows, next::probe_off_lock(&home, &ledger, &initial)?))
    } else {
        None
    };
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    sessions.refresh_for_next()?;
    let id = &caller.id;
    let mut facts = sessions.next_facts(id, ask.project.as_deref())?;
    if facts.place != initial.place
        || facts.cwd != initial.cwd
        || facts.features != initial.features
        || facts.kind != initial.kind
        || facts.account != initial.account
        || facts.config_dir != initial.config_dir
        || facts.acp_agent != initial.acp_agent
    {
        return Err("session, roles or account files changed during take; retry with the same --request number".into());
    }
    let outcome = if let Some((rows, probes)) = prepared {
        facts.managed_wt = sessions
            .recorded_worktree(&probes.caller_root)
            .is_some_and(|w| w.project == facts.place && !w.missing);
        let builder = next::Builder {
            id,
            facts: &facts,
            probes: &probes,
            host: &*sessions,
            rows: &rows,
        };
        next::take_next(&ledger, &home, builder, req_n)?
    } else {
        next::replay_take(&ledger, id, req_n)?.ok_or("taken seat missing")?
    };
    if let next::TakeOutcome::Open { state, .. } = &outcome {
        if let Some(source) = state.outside {
            crate::team::mark_outside(&home, id, source)?;
        }
        sessions.install_skills(id, state.skills.clone())?;
    }
    drop(sessions);
    let (reply, fx) = next::deliver(
        &ledger,
        &home,
        id,
        &facts.label,
        outcome,
        crate::queue::now_ms(),
    )?;
    finish_take_effects(registry, &caller.id, fx);
    Ok(reply)
}

fn finish_take_effects(registry: &CloseRegistry, caller_id: &str, fx: next::PendingEffects) {
    if let Some(note) = fx.note
        && let Ok(mut s) = registry.lock()
        && let Some(lead) = s.coordinator_key(&note.place)
    {
        s.team_note(
            &note.place,
            &lead,
            Some(caller_id),
            note.body,
            crate::room::TeamNote {
                what: "take".into(),
                worktree: note.worktree,
                name: Some(note.task_id),
                branch: None,
                merged: None,
                seat: Some(caller_id.to_string()),
            },
        );
    }
    if let Some(place) = fx.event_place {
        crate::events::tasks(&place);
    }
}
