//! Shared exit proof and recovery for writer replacement.

use super::super::handoff;
use super::super::start::lead_mode;
use super::{AgentKind, Launch, StartSession};
use super::{HandoffStopGuard, OffLockStop, Sessions, StopHandlesResult, stop_taken_source};
use crate::api::PermissionChoice;
use crate::ledger::{Ledger, Task};
use std::sync::Mutex;

pub(crate) use handoff::{prepare_hand_launch, record_handoff_failure};

#[cfg(test)]
pub(crate) fn after_writer_stop(hook: impl FnOnce(&Sessions) + 'static) {
    super::AFTER_HANDOFF_STOP.set(Some(Box::new(move |registry| {
        hook(&registry.lock().unwrap())
    })));
}

pub(crate) fn hand_writer(sessions: &Sessions, task: &Task) -> Result<Option<String>, String> {
    let from = task
        .seats
        .iter()
        .find(|seat| seat.writes && sessions.seat_now(&seat.session).live);
    if let Some(seat) = from {
        handoff::check_handoff_source_idle(sessions, &seat.session)?;
    }
    Ok(from.map(|s| s.session.clone()))
}

pub(crate) fn hand_launch(
    sessions: &Sessions,
    mut start: StartSession,
    from: Option<&str>,
    lead: Option<&str>,
) -> Result<Launch, String> {
    let lead = lead_mode(sessions, lead);
    let cli = matches!(start.kind, AgentKind::Claude | AgentKind::Codex);
    let starter = lead.clone().map(|(id, _)| id);
    let Some(from) = from else {
        let mut launch = sessions.launch(start).managed(true);
        launch.name(sessions, starter.as_deref());
        launch.hold(sessions);
        return Ok(launch);
    };
    let meta = &sessions.entries.get(from).ok_or("writer disappeared")?.meta;
    let all = Ledger::open(sessions.home()).list()?;
    // Staffing generated these mode flags for the place. Let the hand-off clamp
    // choose one mode, keeping the role's explicit isolation requirements.
    if cli {
        start
            .args
            .retain(|arg| arg == crate::api::NO_MCP_ARG || arg == crate::api::READ_ONLY_ARG);
    }
    let mut launch = handoff::handoff_launch_from_meta(sessions, start, meta, false, &all, false)?;
    // The clamp read the old writer alone: a lead that runs lower decides.
    let ceiling = handoff::source_permission_ceiling(sessions, &all, from)?;
    if let Some((_, mode)) = lead
        && crate::caps::rank(mode) < crate::caps::rank(ceiling)
    {
        let read_only = handoff::source_is_read_only(sessions, &all, from);
        handoff::apply_handoff_clamped_permission(sessions, &mut launch, read_only, mode);
    }
    launch.limit.lead(sessions, starter.as_deref());
    launch.hold(sessions);
    launch.owner = false;
    launch.teammate = None;
    launch.home_lock |= meta.home_lock;
    Ok(launch.managed(true))
}

/// The arguments of a seat that the core staffs: at most the mode of the session that asks (`by`) and of the task's
/// lead, and at most what the stopped writer that it replaces was held to, while that row is here.
pub(crate) fn staffed_args(
    sessions: &Sessions,
    ledger: &Ledger,
    task: &Task,
    role: &crate::roles::Role,
    by: Option<&str>,
) -> Vec<String> {
    let leads =
        [by, task.lead.as_deref()].map(|key| lead_mode(sessions, key).map(|(_, mode)| mode));
    let old = task.replacing.as_ref().map(|p| p.old.as_str());
    let old = old
        .filter(|id| sessions.entries.contains_key(*id))
        .map(|id| {
            let held = handoff::source_permission_ceiling(sessions, std::slice::from_ref(task), id);
            let unnamed = super::super::start::limit::unnamed(sessions, id, false);
            crate::caps::meet(held.unwrap_or(PermissionChoice::Ask), unnamed)
        });
    let limits = leads.into_iter().flatten().chain(old);
    let limit = limits.fold(PermissionChoice::FullAccess, crate::caps::meet);
    crate::ledger::staff_args(sessions.home(), ledger, task, role, limit)
}

pub(crate) fn check_hand_launch(
    sessions: &mut Sessions,
    task: &Task,
    from: Option<&str>,
    seats: &str,
    launch: &mut Launch,
    replacing: bool,
) -> Result<(), String> {
    let ledger = Ledger::open(sessions.home());
    let all = ledger.list()?;
    let current = all
        .iter()
        .find(|t| t.id == task.id && t.closed.is_none())
        .ok_or("task closed during hand-off")?;
    if current.seq != task.seq || current.seats != task.seats || current.worktrees != task.worktrees
    {
        return Err("task changed during hand-off; try again".into());
    }
    let place = ledger.try_place(&current.place)?;
    let mode = crate::caps::rank(crate::caps::ran_choice(launch.ran_mode.as_deref()));
    let lead = lead_mode(sessions, current.lead.as_deref()).filter(|_| replacing);
    if crate::caps::rank(crate::caps::ceiling(&place.seats))
        < crate::caps::rank(crate::caps::ceiling(seats))
        || lead.is_some_and(|(_, lead)| mode > crate::caps::rank(lead))
    {
        return Err("seat permissions tightened during hand-off; try again".into());
    }
    let Some(from) = from else {
        sessions.check_launch_checkout(
            &all,
            launch,
            Some(&(current.clone(), launch.cwd.clone())),
            None,
            None,
        )?;
        let live = |id: &str| sessions.seat_now(id).live;
        crate::ledger::one_writer(current, &live)?;
        return crate::ledger::under_limit(&all, &current.place, &live, &|l| {
            sessions.legacy_role_seat(l)
        });
    };
    let source = sessions.entries.get(from).ok_or("writer disappeared")?;
    if source.readonly_sandbox.is_some() && source.meta.cwd != launch.cwd {
        return Err("a sandboxed writer must stay in its checkout".into());
    }
    super::carry_source_readonly_sandbox(sessions, from, launch);
    let ceiling = handoff::source_permission_ceiling(sessions, &all, from)?;
    if !replacing {
        // The old writer has stopped: the start is lowered and not refused, or the task has no writer.
        launch.limit.cap = crate::caps::meet(launch.limit.cap, ceiling);
    }
    if (replacing && mode > crate::caps::rank(ceiling))
        || (handoff::source_is_read_only(sessions, &all, from) && !launch.read_only)
    {
        return Err("the replacement exceeds the writer's permissions".into());
    }
    // Recheck checkout, one writer and the seat limit without an exemption after stop.
    handoff::precheck_handoff_launch(
        sessions,
        from,
        current,
        &all,
        launch,
        replacing.then_some(from),
    )
}

/// A start that could not be seated must not leave an untracked writer.
pub(crate) fn rollback<'a>(
    lock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
    id: &str,
) {
    let Some(mut sessions) = lock() else { return };
    let stop = sessions.take_for_rollback(id, false);
    drop(sessions);
    super::finish_off_lock_stop(
        lock,
        stop,
        #[cfg(test)]
        || {},
    );
}

pub(super) fn finish_stop(
    sessions: &mut Sessions,
    from: &str,
    result: StopHandlesResult,
) -> Result<(), Box<(String, Option<OffLockStop>)>> {
    match result {
        Ok(bytes) => sessions
            .finalize_stopped_source(from, bytes)
            .map_err(|e| Box::new((e, None))),
        Err(failed) => {
            let (err, unstopped, unproved) = *failed;
            let orphan = sessions.restore_handoff_source(from, unstopped);
            if orphan.is_none() {
                super::super::exit_proof::record_hold(sessions, from, unproved, false, false);
            }
            Err(Box::new((err, orphan.map(OffLockStop::Orphan))))
        }
    }
}

/// The replacement has been prepared but must not start until the old writer has exited.
pub(crate) fn stop_hand_writer(
    registry: &Mutex<Sessions>,
    task: &Task,
    from: &str,
) -> Result<(), String> {
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    let taken = {
        let mut sessions = lock()?;
        if sessions.stopped()
            || sessions.close_hold.handoff_stopping.contains(from)
            || !sessions
                .entries
                .get(from)
                .is_some_and(|e| e.agent_live() && (e.pty.is_some() || e.acp.is_some()))
            || Ledger::open(sessions.home())
                .of_seat(from)
                .is_none_or(|current| {
                    current.id != task.id
                        || current.seq != task.seq
                        || current.seats != task.seats
                        || current.worktrees != task.worktrees
                })
        {
            return Err("the task or writer changed; try again".into());
        }
        super::super::handoff::check_handoff_source_idle(&sessions, from)?;
        sessions.take_handoff_source(from)?
    };
    let mut guard = HandoffStopGuard::new(|| {
        registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .close_hold
            .handoff_stopping
            .remove(from);
    });
    let result = stop_taken_source(
        taken,
        #[cfg(test)]
        || {},
    );
    #[cfg(test)]
    if let Some(hook) = super::AFTER_HANDOFF_STOP.take() {
        hook(registry);
    }
    let mut sessions = lock()?;
    sessions.close_hold.handoff_stopping.remove(from);
    guard.disarm();
    let exited = result.is_ok();
    if let Err(failure) = finish_stop(&mut sessions, from, result) {
        let (err, orphan) = *failure;
        let ledger = Ledger::open(sessions.home());
        drop(sessions);
        if exited {
            handoff::record_handoff_failure(&ledger, &task.id, &task.place, from, &err);
        }
        if let Some(stop) = orphan {
            super::finish_off_lock_stop(
                || registry.lock().ok(),
                stop,
                #[cfg(test)]
                || {},
            );
        }
        return Err(err);
    }
    Ok(())
}

pub(super) fn carry_source_level_after_start(sessions: &mut Sessions, from: &str, target_id: &str) {
    let source_level = sessions.entries.get(from).and_then(|e| e.meta.level);
    let target_level = sessions.entries.get(target_id).and_then(|e| e.meta.level);
    let clamped = handoff::clamped_level(source_level, target_level);
    if clamped != target_level
        && let Some(entry) = sessions.entries.get_mut(target_id)
    {
        entry.meta.level = clamped;
        if let Err(e) = sessions.save() {
            crate::digest::faults::record(
                &sessions.home,
                crate::digest::faults::Place::Sessions,
                format_args!("handoff {target_id}: level not saved: {e}"),
            );
        }
    }
}
