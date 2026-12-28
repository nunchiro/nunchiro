//! The end of sessions.rs, moved out whole on 2026-11-20 (the publish scan's 1 MiB limit): `handoff_send`,
//! `problem_fix`, restarts and the ACP sessions' launch and sends.
pub(crate) use super::exit_proof::flush_off_lock_stops;
use super::handoff::{
    PlannedLaunch, handoff_authority, parse_handoff_req, prepare_planned_handoff,
    record_handoff_failure, same_start, wait_group_exited, wait_pid_exited,
};
use super::launch_plan::acp_scope;
use super::*;
pub(crate) mod writer;

/// Bounded wait for proving a stopped writer's process or group has exited off the registry lock.
const HANDOFF_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

#[cfg(test)]
thread_local! {
    /// Test seam: runs off-lock during target rollback stop before exit proof completes.
    pub(super) static DURING_ROLLBACK_STOP: std::cell::Cell<Option<BeforeDecide>> =
        const { std::cell::Cell::new(None) };
    /// Test seam: forces rollback exit proof failure to verify K4 reservation retention.
    pub(super) static FORCE_ROLLBACK_STOP_ERR: std::cell::Cell<Option<String>> =
        const { std::cell::Cell::new(None) };
}

enum PreparedHandoff {
    Existing(String),
    New(Box<PlannedLaunch>),
}

pub(super) struct TakenHandoffSource {
    pub(super) pty: Option<Pty>,
    pub(super) acp: Option<crate::acp::Acp>,
    pub(super) stale: Option<Stale>,
    pub(super) scrollback: Option<Vec<u8>>,
}

type StopHandlesResult = Result<Option<Vec<u8>>, Box<(String, TakenHandoffSource, Vec<u32>)>>;

pub(super) enum OffLockStop {
    /// Orphaned handles whose row is already gone or non-running.
    Orphan(TakenHandoffSource),
    /// Newly started target being rolled back: `id` stays in `handoff_stopping` and `Running`
    /// so `seat_now(id).live == true` retains K4 exclusion until exit is proved.
    RollbackTarget {
        id: String,
        taken: TakenHandoffSource,
        remove_unsaved: bool,
    },
}

/// Generic RAII guard that runs its cleanup closure on panic, early return, or poisoned-lock unwind.
struct HandoffStopGuard<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> HandoffStopGuard<F> {
    fn new(cleanup: F) -> Self {
        Self(Some(cleanup))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl<F: FnOnce()> Drop for HandoffStopGuard<F> {
    fn drop(&mut self) {
        if let Some(cleanup) = self.0.take() {
            cleanup();
        }
    }
}

/// v2-3b: `handoff_send` for the window and the owner socket. Nothing is written to any PTY unless the text passes;
/// a new or resumed target is prepared off the registry lock, like `start`.
/// When `from` is a writer seat of an open ledger Work Item, enforces stop-first one-writer reseat.
pub(crate) fn handoff_send(
    registry: &std::sync::Mutex<Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    request: &ChatReq,
) -> Response {
    let (from, to, acp_agent, pick, text) = parse_handoff_req(request)?;
    // Ticket 39: before any lookup or prepare, and again under the lock that starts and sends.
    let stopped = || stopping.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst));
    if stopped() {
        return Err("core is stopping".into());
    }
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    // Bound first: a guard taken in a `match` scrutinee would live through `prepare` (version probe, worktree).
    let target = {
        let mut sessions = lock()?;
        plan_handoff_target(&mut sessions, from, to, acp_agent, pick)?
    };
    let prepared = prepare_planned_handoff(target)?;
    #[cfg(test)]
    if let Some(hook) = BEFORE_DECIDE.take() {
        hook(registry);
    }
    let mut sessions = lock()?;
    if stopped() {
        return Err("core is stopping".into());
    }
    if sessions.close_hold.handoff_stopping.contains(from) {
        return Err("handoff target changed; try again".into());
    }
    let all = load_ledger_for_handoff(&mut sessions)?;
    if let Some(task) = super::handoff::item_writer_task(&all, from) {
        #[cfg(test)]
        let on_rollback_wait = || {
            if let Some(hook) = DURING_ROLLBACK_STOP.take() {
                hook(registry);
            }
        };
        if source_has_live_process(&sessions, from) {
            let (home, prepared_handoff, taken) = begin_item_handoff(
                &mut sessions,
                &task,
                &all,
                from,
                to,
                acp_agent,
                pick,
                prepared,
            )?;
            drop(sessions);
            return run_live_item_handoff(
                lock,
                || registry.lock().unwrap_or_else(|p| p.into_inner()),
                #[cfg(test)]
                || {
                    if let Some(hook) = DURING_HANDOFF_STOP.take() {
                        hook(registry);
                    }
                },
                #[cfg(test)]
                || {
                    if let Some(hook) = AFTER_HANDOFF_STOP.take() {
                        hook(registry);
                    }
                },
                #[cfg(test)]
                on_rollback_wait,
                stopping,
                &home,
                &task,
                from,
                to,
                acp_agent,
                pick,
                text,
                prepared_handoff,
                taken,
            );
        }
        return run_stopped_item_handoff(
            sessions,
            || registry.lock().ok(),
            #[cfg(test)]
            on_rollback_wait,
            stopping,
            &task,
            &all,
            from,
            to,
            acp_agent,
            pick,
            text,
            prepared,
        );
    }
    run_non_item_handoff(
        || registry.lock().ok(),
        sessions,
        &all,
        from,
        to,
        acp_agent,
        pick,
        text,
        prepared,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_non_item_handoff<'a>(
    relock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    all: &[crate::ledger::Task],
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    text: String,
    prepared: Option<PlannedLaunch>,
) -> Response {
    let reply = finish_non_item_handoff(
        &mut sessions,
        all,
        from,
        to,
        acp_agent,
        pick,
        text,
        prepared,
    );
    let has_stops = !sessions.close_hold.pending_off_lock_stops.is_empty();
    drop(sessions);
    if has_stops {
        flush_off_lock_stops(relock);
    }
    reply
}

#[allow(clippy::too_many_arguments)]
fn run_live_item_handoff<'a>(
    lock: impl Fn() -> Result<std::sync::MutexGuard<'a, Sessions>, &'static str>,
    lock_recover: impl FnOnce() -> std::sync::MutexGuard<'a, Sessions>,
    #[cfg(test)] on_stop_wait: impl FnMut(),
    #[cfg(test)] on_after_stop: impl FnOnce(),
    #[cfg(test)] on_rollback_wait: impl FnMut(),
    stopping: Option<&std::sync::atomic::AtomicBool>,
    home: &Path,
    task: &crate::ledger::Task,
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    text: String,
    prepared_handoff: PreparedHandoff,
    taken: TakenHandoffSource,
) -> Response {
    let from_owned = from.to_string();
    let mut stop_guard = HandoffStopGuard::new(move || {
        let mut s = lock_recover();
        s.close_hold.handoff_stopping.remove(&from_owned);
    });
    let stop_res = stop_taken_source(
        taken,
        #[cfg(test)]
        on_stop_wait,
    );
    #[cfg(test)]
    if stop_res.is_ok() {
        on_after_stop();
    }
    let (reply, off_lock_kills) = match lock() {
        Ok(mut sessions) => {
            sessions.close_hold.handoff_stopping.remove(from);
            stop_guard.disarm();
            let (reply, kill) = finish_item_handoff(
                &mut sessions,
                stopping,
                home,
                task,
                from,
                to,
                acp_agent,
                pick,
                text,
                prepared_handoff,
                stop_res,
            );
            (reply, sessions.collect_off_lock_stops(kill))
        }
        Err(e) => return fail_poisoned_handoff(home, task, from, stop_res.is_ok(), e),
    };
    #[cfg(test)]
    let mut on_rollback_wait = on_rollback_wait;
    for kill in off_lock_kills {
        finish_off_lock_stop(
            || lock().ok(),
            kill,
            #[cfg(test)]
            &mut on_rollback_wait,
        );
    }
    reply
}

fn fail_poisoned_handoff(
    home: &Path,
    task: &crate::ledger::Task,
    from: &str,
    source_stopped: bool,
    err: &str,
) -> Response {
    if source_stopped {
        record_handoff_failure(
            &crate::ledger::Ledger::open(home),
            &task.id,
            &task.place,
            from,
            err,
        );
    }
    Err(err.into())
}

#[allow(clippy::too_many_arguments)]
fn run_stopped_item_handoff<'a>(
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    relock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
    #[cfg(test)] mut on_rollback_wait: impl FnMut(),
    stopping: Option<&std::sync::atomic::AtomicBool>,
    task: &crate::ledger::Task,
    all: &[crate::ledger::Task],
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    text: String,
    prepared: Option<PlannedLaunch>,
) -> Response {
    let home = sessions.home.clone();
    let prepared_handoff = prepare_item_handoff_target(
        &mut sessions,
        task,
        all,
        from,
        to,
        acp_agent,
        pick,
        prepared,
        None,
    )?;
    let (reply, off_lock_kill) = commit_item_handoff(
        &mut sessions,
        stopping,
        &home,
        task,
        from,
        to,
        acp_agent,
        pick,
        text,
        prepared_handoff,
        false,
    );
    let kills = sessions.collect_off_lock_stops(off_lock_kill);
    drop(sessions);
    for kill in kills {
        finish_off_lock_stop(
            &relock,
            kill,
            #[cfg(test)]
            &mut on_rollback_wait,
        );
    }
    reply
}

fn load_ledger_for_handoff(sessions: &mut Sessions) -> Result<Vec<crate::ledger::Task>, String> {
    let all = crate::ledger::Ledger::open(&sessions.home).list()?;
    if all.iter().any(|t| t.closed.is_none()) {
        sessions.refresh()?;
    }
    Ok(all)
}

fn source_has_live_process(sessions: &Sessions, from: &str) -> bool {
    sessions.seat_now(from).live
        || sessions
            .entries
            .get(from)
            .is_some_and(|e| e.pty.is_some() || e.acp.is_some() || e.stale.is_some())
}

fn plan_handoff_target(
    sessions: &mut Sessions,
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
) -> Result<Result<String, Box<PlannedLaunch>>, String> {
    let all = load_ledger_for_handoff(sessions)?;
    if sessions.close_hold.handoff_stopping.contains(from) {
        return Err("handoff target changed; try again".into());
    }
    let writer_task = super::handoff::item_writer_task(&all, from);
    let from_live = source_has_live_process(sessions, from);
    if let Some(task) = &writer_task {
        if from_live {
            super::handoff::check_handoff_source_idle(sessions, from)?;
        } else {
            let live = |s: &str| sessions.seat_now(s).live;
            crate::ledger::one_writer(task, &live)?;
        }
    }
    let target = super::handoff::handoff_target_for_item(
        sessions,
        from,
        to,
        acp_agent,
        pick,
        writer_task.is_some(),
        &all,
    )?
    .1;
    match target {
        Ok(existing_id) => {
            super::handoff::check_existing_authority(sessions, &all, from, &existing_id)?;
            if let Some(task) = &writer_task {
                let replacing = from_live.then_some(from);
                super::handoff::precheck_handoff_existing(
                    sessions,
                    from,
                    task,
                    &all,
                    &existing_id,
                    replacing,
                )?;
            }
            Ok(Ok(existing_id))
        }
        Err(launch) => {
            if launch.start.kind == AgentKind::Acp {
                let name = acp_launch_agent(&launch)?;
                if writer_task.is_some() {
                    crate::approval::check_agent(&sessions.home, name)?;
                }
                super::handoff::check_acp_handoff_permission_ceiling(
                    sessions, &all, from, &launch,
                )?;
                check_acp_handoff_isolation(sessions, from, &launch)?;
            }
            let authority = handoff_authority(sessions, &all, from, &launch)?;
            Ok(Err(Box::new(PlannedLaunch {
                launch: *launch,
                authority,
            })))
        }
    }
}

fn carry_source_readonly_sandbox(sessions: &Sessions, from: &str, launch: &mut Launch) {
    if let Some(entry) = sessions.entries.get(from)
        && entry.readonly_sandbox.is_some()
        && launch.readonly_sandbox.is_none()
        && launch.cwd == entry.meta.cwd
    {
        launch.readonly_sandbox = entry.readonly_sandbox.clone();
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_non_item_handoff(
    sessions: &mut Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    text: String,
    prepared: Option<PlannedLaunch>,
) -> Response {
    // Decided again under the lock that starts and sends: a handoff that ran meanwhile may have started or resumed
    // the target (then the prepared launch is dropped and rolled back), or given `from` its conversation.
    let (conversation, target) =
        super::handoff::handoff_target_for_item(sessions, from, to, acp_agent, pick, false, all)?;
    let target = match (target, prepared) {
        (Ok(id), _) => {
            super::handoff::check_existing_authority(sessions, all, from, &id)?;
            id
        }
        // The prepared launch must match both the start shape and the source's full authority snapshot.
        (Err(now), Some(mut planned)) => {
            let now_auth = handoff_authority(sessions, all, from, &now)?;
            if !same_start(
                &now.start,
                &now_auth,
                &planned.launch.start,
                &planned.authority,
            ) {
                return Err("handoff target changed; try again".into());
            }
            let launch = &mut planned.launch;
            launch.limit.beside = true;
            launch.follow(sessions, from);
            carry_source_readonly_sandbox(sessions, from, launch);
            super::handoff::check_handoff_launch_grants(sessions, from, launch)?;
            if launch.start.kind == AgentKind::Acp {
                super::handoff::check_acp_handoff_permission_ceiling(sessions, all, from, launch)?;
                check_acp_handoff_isolation(sessions, from, launch)?;
            }
            let target_read_only = launch.read_only
                || crate::caps::launched_read_only(launch.start.kind, &launch.start.args);
            if !target_read_only {
                let in_task = all
                    .iter()
                    .find(|t| t.closed.is_none() && t.worktrees.iter().any(|w| w == &launch.cwd))
                    .map(|t| (t.clone(), launch.cwd.clone()));
                if all.iter().any(|t| t.closed.is_none()) {
                    sessions.check_launch_checkout(all, launch, in_task.as_ref(), None, None)?;
                }
                if let Some((ref task, _)) = in_task {
                    let live = |s: &str| sessions.seat_now(s).live;
                    crate::ledger::one_writer(task, &live)?;
                    crate::ledger::under_limit(all, &task.place, &live, &|l| sessions.seat_of(l))?;
                }
            }
            super::memory::keep_outside(sessions, from, &launch.id)?; // also for a resume, before it starts
            let session = match launch.replace(sessions, from) {
                Ok(session) => session,
                // V2-4b: an ACP agent that cannot start leaves a failed row with its card (none for an entry that
                // is not approved or changed: the window opens the setup sheet).
                Err(e) if launch.start.kind == AgentKind::Acp => {
                    return sessions.start_failed(&launch.start, e);
                }
                Err(e) => return Err(e),
            };
            launch.committed = true;
            writer::carry_source_level_after_start(sessions, from, &session.id);
            session.id
        }
        // Anything else is dropped here, which rolls the prepared launch back.
        (Err(_), _) => return Err("handoff target changed; try again".into()),
    };
    let strict = super::handoff::source_strict_acp_ceiling(sessions, all, from)?;
    sessions.handoff_finish(from, &target, &conversation, text, pick, strict)
}

#[allow(clippy::too_many_arguments)]
fn prepare_item_handoff_target(
    sessions: &mut Sessions,
    task: &crate::ledger::Task,
    all: &[crate::ledger::Task],
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    prepared: Option<PlannedLaunch>,
    replacing: Option<&str>,
) -> Result<PreparedHandoff, String> {
    let (_, target) =
        super::handoff::handoff_target_for_item(sessions, from, to, acp_agent, pick, true, all)?;
    match (target, prepared) {
        (Ok(id), _) => {
            super::handoff::precheck_handoff_existing(sessions, from, task, all, &id, replacing)?;
            Ok(PreparedHandoff::Existing(id))
        }
        (Err(now), Some(mut planned)) => {
            let now_auth = handoff_authority(sessions, all, from, &now)?;
            if !same_start(
                &now.start,
                &now_auth,
                &planned.launch.start,
                &planned.authority,
            ) {
                return Err("handoff target changed; try again".into());
            }
            carry_source_readonly_sandbox(sessions, from, &mut planned.launch);
            super::handoff::precheck_handoff_launch(
                sessions,
                from,
                task,
                all,
                &planned.launch,
                replacing,
            )?;
            Ok(PreparedHandoff::New(Box::new(planned)))
        }
        (Err(_), _) => Err("handoff target changed; try again".into()),
    }
}

#[allow(clippy::too_many_arguments)]
fn begin_item_handoff(
    sessions: &mut Sessions,
    task: &crate::ledger::Task,
    all: &[crate::ledger::Task],
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    prepared: Option<PlannedLaunch>,
) -> Result<(PathBuf, PreparedHandoff, TakenHandoffSource), String> {
    if sessions.stopped() {
        return Err("core is stopping".into());
    }
    if sessions.close_hold.handoff_stopping.contains(from) {
        return Err("handoff target changed; try again".into());
    }
    super::handoff::check_handoff_source_idle(sessions, from)?;
    let prepared_handoff = prepare_item_handoff_target(
        sessions,
        task,
        all,
        from,
        to,
        acp_agent,
        pick,
        prepared,
        Some(from),
    )?;
    let home = sessions.home.clone();
    let taken = sessions.take_handoff_source(from)?;
    Ok((home, prepared_handoff, taken))
}

#[allow(clippy::too_many_arguments)]
fn finish_item_handoff(
    sessions: &mut Sessions,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    home: &Path,
    task: &crate::ledger::Task,
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    text: String,
    prepared_handoff: PreparedHandoff,
    stop_res: StopHandlesResult,
) -> (Response, Option<OffLockStop>) {
    let stopped = stop_res.is_ok();
    if let Err(failure) = writer::finish_stop(sessions, from, stop_res) {
        let (err, orphan) = *failure;
        if stopped {
            record_handoff_failure(
                &crate::ledger::Ledger::open(home),
                &task.id,
                &task.place,
                from,
                &err,
            );
        }
        return (Err(err), orphan);
    }
    commit_item_handoff(
        sessions,
        stopping,
        home,
        task,
        from,
        to,
        acp_agent,
        pick,
        text,
        prepared_handoff,
        true,
    )
}

/// Validates and starts (or re-validates an existing) item hand-off target right before reseating.
/// Returns `Ok((target_id, started_new))` or `Err((reason, always_record_failure))`.
#[allow(clippy::too_many_arguments)]
fn resolve_commit_target(
    sessions: &mut Sessions,
    task_now: &crate::ledger::Task,
    all: &[crate::ledger::Task],
    from: &str,
    now_target: Result<String, Box<Launch>>,
    prepared: PreparedHandoff,
) -> Result<(String, bool), (String, bool)> {
    match (now_target, prepared) {
        (Err(now), PreparedHandoff::New(mut planned)) => {
            let mut now_auth =
                handoff_authority(sessions, all, from, &now).map_err(|e| (e, false))?;
            // The source has stopped: a mode that went down meanwhile lowers the start and does not refuse it.
            let (then, ceiling) = (planned.authority.clone(), now_auth.permission_ceiling);
            now_auth.permission_ceiling = then.permission_ceiling;
            now_auth.clamped_permission = then.clamped_permission;
            now_auth.clamped_ran_mode = then.clamped_ran_mode;
            now_auth.strict_acp_mode_ceiling = then.strict_acp_mode_ceiling;
            if !same_start(
                &now.start,
                &now_auth,
                &planned.launch.start,
                &planned.authority,
            ) {
                return Err(("handoff target changed; try again".into(), false));
            }
            let launch = &mut planned.launch;
            launch.limit.cap = crate::caps::meet(launch.limit.cap, ceiling);
            carry_source_readonly_sandbox(sessions, from, launch);
            super::handoff::precheck_handoff_launch(sessions, from, task_now, all, launch, None)
                .map_err(|e| (e, false))?;
            let session = launch.replace(sessions, from).map_err(|e| (e, true))?;
            launch.committed = true;
            writer::carry_source_level_after_start(sessions, from, &session.id);
            Ok((session.id, true))
        }
        (Ok(id), PreparedHandoff::Existing(prev)) if id == prev => {
            super::handoff::precheck_handoff_existing(sessions, from, task_now, all, &id, None)
                .map_err(|e| (e, false))?;
            Ok((id, false))
        }
        _ => Err(("handoff target changed; try again".into(), false)),
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_item_handoff(
    sessions: &mut Sessions,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    home: &Path,
    task: &crate::ledger::Task,
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: super::handoff::Pick,
    text: String,
    prepared: PreparedHandoff,
    source_was_stopped: bool,
) -> (Response, Option<OffLockStop>) {
    let ledger = crate::ledger::Ledger::open(home);
    let fail = |reason: String,
                record: bool,
                kill: Option<OffLockStop>|
     -> (Response, Option<OffLockStop>) {
        if record {
            record_handoff_failure(&ledger, &task.id, &task.place, from, &reason);
        }
        (Err(reason), kill)
    };
    if stopping.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst)) || sessions.stopped() {
        return fail("core is stopping".into(), source_was_stopped, None);
    }
    let all = match ledger.list() {
        Ok(all) => all,
        Err(e) => return fail(e, source_was_stopped, None),
    };
    let Some(task_now) = all
        .iter()
        .find(|t| {
            t.id == task.id
                && t.closed.is_none()
                && t.seats.iter().any(|s| s.session == from && s.writes)
        })
        .cloned()
    else {
        return fail(
            "handoff target changed; try again".into(),
            source_was_stopped,
            None,
        );
    };
    let (conversation, now_target) = match super::handoff::handoff_target_for_item(
        sessions, from, to, acp_agent, pick, true, &all,
    ) {
        Ok(v) => v,
        Err(e) => return fail(e, source_was_stopped, None),
    };
    let (target_id, started_new) =
        match resolve_commit_target(sessions, &task_now, &all, from, now_target, prepared) {
            Ok(pair) => pair,
            Err((e, always_record)) => return fail(e, source_was_stopped || always_record, None),
        };
    if let Err(e) = reseat_and_verify_item_handoff(
        sessions,
        &ledger,
        &task_now.id,
        from,
        &target_id,
        started_new,
    ) {
        let kill = started_new.then(|| sessions.take_for_rollback(&target_id, false));
        return fail(e, true, kill);
    }
    crate::events::tasks(&task_now.place);
    let strict = match super::handoff::source_strict_acp_ceiling(sessions, &all, from) {
        Ok(s) => s,
        Err(e) => {
            let kill = started_new.then(|| sessions.take_for_rollback(&target_id, false));
            return fail(e, true, kill);
        }
    };
    match finish_handoff_send(
        sessions,
        from,
        &target_id,
        &conversation,
        text,
        pick,
        strict,
    ) {
        Ok(reply) => {
            if !started_new {
                super::start::limit::take_line(sessions, &target_id, from);
            }
            (Ok(reply), None)
        }
        Err(e) => {
            let kill = started_new.then(|| sessions.take_for_rollback(&target_id, false));
            fail(e, true, kill)
        }
    }
}

fn finish_handoff_send(
    sessions: &mut Sessions,
    from: &str,
    target_id: &str,
    conversation: &str,
    text: String,
    pick: super::handoff::Pick,
    strict: Option<crate::api::CanonicalMode>,
) -> Response {
    #[cfg(test)]
    if let Some(err) = FORCE_HANDOFF_FINISH_ERR.take() {
        return Err(err);
    }
    sessions.handoff_finish(from, target_id, conversation, text, pick, strict)
}

fn reseat_and_verify_item_handoff(
    sessions: &Sessions,
    ledger: &crate::ledger::Ledger,
    task_id: &str,
    from: &str,
    target_id: &str,
    started_new: bool,
) -> Result<(), String> {
    let prior = [from.to_string()];
    let read_only = sessions.launched_read_only(target_id);
    #[cfg(test)]
    if let Some(err) = FORCE_HANDOFF_RESEAT_ERR.take() {
        return Err(err);
    }
    ledger.reseat_failover(&prior, target_id, read_only, false, true, &|s| {
        s != from && (started_new || s != target_id) && sessions.seat_now(s).live
    })?;
    let seated = ledger.list()?.into_iter().any(|t| {
        t.id == task_id
            && t.closed.is_none()
            && t.seats
                .iter()
                .any(|s| s.session == target_id && s.writes == !read_only)
    });
    if seated {
        Ok(())
    } else {
        Err("handoff target changed; try again".into())
    }
}

fn check_acp_handoff_isolation(
    sessions: &Sessions,
    from: &str,
    launch: &Launch,
) -> Result<(), String> {
    let name = acp_launch_agent(launch)?;
    let from_meta = &sessions.entries.get(from).ok_or("session not found")?.meta;
    let raw_bot_off = super::handoff::raw_target_bot_native_mcp(&sessions.home, launch)?
        == Some(crate::api::NativeMcp::Off);
    let requires_off = from_meta.no_mcp
        || from_meta
            .effective_grants
            .as_ref()
            .is_some_and(|g| g.native_mcp == crate::api::NativeMcp::Off)
        || launch.no_mcp
        || raw_bot_off
        || launch
            .parent_grants
            .as_ref()
            .is_some_and(|g| g.native_mcp == crate::api::NativeMcp::Off)
        || launch
            .effective_grants
            .as_ref()
            .is_some_and(|g| g.native_mcp == crate::api::NativeMcp::Off);
    if requires_off {
        let variant = crate::acp::isolation::identify_variant(&sessions.home, name);
        if !crate::acp::isolation::is_isolation_proved(&sessions.home, &variant.key) {
            return Err(format!(
                "caps_escalation_denied: native MCP isolation is not proved for ACP runtime {}",
                variant.label
            ));
        }
        if let Some(eff) = &launch.effective_grants
            && eff.native_mcp != crate::api::NativeMcp::Off
        {
            return Err(
                "caps_escalation_denied: ACP target cannot enforce native MCP isolation".into(),
            );
        }
    }
    if let (Some(fg), Some(tg)) = (&from_meta.effective_grants, &launch.effective_grants)
        && ((tg.home_connectors && !fg.home_connectors)
            || (fg.native_mcp == crate::api::NativeMcp::Off
                && tg.native_mcp != crate::api::NativeMcp::Off)
            || tg.mcp_servers.iter().any(|s| !fg.mcp_servers.contains(s))
            || tg.skills.iter().any(|s| !fg.skills.contains(s)))
    {
        return Err("caps_escalation_denied: target session grants exceed source grants".into());
    }
    Ok(())
}

pub(super) fn precheck_acp_handoff(
    sessions: &Sessions,
    from: &str,
    launch: &Launch,
) -> Result<(), String> {
    let name = acp_launch_agent(launch)?;
    if launch.start.account.is_some() || launch.account.is_some() || launch.config.is_some() {
        return Err("an ACP agent has no account; it signs in on its own".into());
    }
    crate::approval::check_agent(&sessions.home, name)?;
    sessions.acp_prior(launch, name)?;
    if launch.home_lock && launch.daily_sandbox.is_none() {
        return Err("the Home seat lock is missing from this start".into());
    }
    verify_acp_home_isolation(&sessions.home, name, launch)?;
    check_acp_handoff_isolation(sessions, from, launch)
}

fn stop_taken_handles(
    mut taken: TakenHandoffSource,
    force_group_kill: bool,
    #[cfg(test)] on_wait: &mut dyn FnMut(),
) -> StopHandlesResult {
    if let Some(stale) = taken.stale.take() {
        let stopped = stop_stale(&stale, true);
        let pid_gone = wait_pid_exited(
            stale.pid,
            stale.started,
            HANDOFF_STOP_WAIT,
            #[cfg(test)]
            on_wait,
        );
        let group_gone = pid_gone
            && wait_group_exited(
                stale.pid,
                HANDOFF_STOP_WAIT,
                #[cfg(test)]
                on_wait,
            );
        if !stopped || !group_gone {
            let pid = stale.pid;
            taken.stale = Some(stale);
            return Err(Box::new((
                "session holder did not answer; the agent still runs".into(),
                taken,
                vec![pid],
            )));
        }
    }
    if let Some(mut pty) = taken.pty.take() {
        let (pid, started, record) = (pty.pid(), pty.agent_started(), pty.holder().clone());
        let res = pty.stop();
        if force_group_kill && res.is_err() {
            let _ = end_group(pid, started, &record);
        }
        let pid_gone = wait_pid_exited(
            pid,
            started,
            HANDOFF_STOP_WAIT,
            #[cfg(test)]
            on_wait,
        );
        let group_gone = pid_gone
            && wait_group_exited(
                pid,
                HANDOFF_STOP_WAIT,
                #[cfg(test)]
                on_wait,
            );
        if !group_gone {
            taken.pty = Some(pty);
            let err = match res {
                Err(e) if e.ends_with("; the agent still runs") => e,
                Err(e) => format!("{e}; the agent still runs"),
                Ok(()) => "session holder did not answer; the agent still runs".into(),
            };
            return Err(Box::new((err, taken, vec![pid])));
        }
    }
    if let Some(mut acp) = taken.acp.take() {
        let pid = acp.pid();
        // Seal terminal admission and drain any in-flight creates inside `stop()` BEFORE
        // snapshotting terminal PIDs so exit proof covers every tracked + in-flight child.
        acp.stop();
        let term_pids = acp.terminal_pids();
        let mut unproved = Vec::new();
        if !wait_group_exited(
            pid,
            HANDOFF_STOP_WAIT,
            #[cfg(test)]
            on_wait,
        ) {
            unproved.push(pid);
        }
        for tpid in term_pids {
            if !wait_group_exited(
                tpid,
                HANDOFF_STOP_WAIT,
                #[cfg(test)]
                on_wait,
            ) && !unproved.contains(&tpid)
            {
                unproved.push(tpid);
            }
        }
        if !unproved.is_empty() {
            taken.acp = Some(acp);
            return Err(Box::new((
                "session holder did not answer; the agent still runs".into(),
                taken,
                unproved,
            )));
        }
    }
    #[cfg(test)]
    on_wait();
    Ok(taken.scrollback)
}

fn stop_taken_source(
    taken: TakenHandoffSource,
    #[cfg(test)] mut on_wait: impl FnMut(),
) -> StopHandlesResult {
    #[cfg(test)]
    if let Some(err) = FORCE_HANDOFF_STOP_ERR.take() {
        let pgids = super::exit_proof::unproved_pgids_of(&taken);
        return Err(Box::new((err, taken, pgids)));
    }
    stop_taken_handles(
        taken,
        false,
        #[cfg(test)]
        &mut on_wait,
    )
}

/// Completes off-lock stop cleanup: orphaned handles are stopped directly, while rolled-back
/// hand-off targets retain their K4 reservation (`handoff_stopping` + `Running` row) until
/// full exit is proved, and only then clear `handoff_stopping`, `acp_loading`, and close the row.
pub(super) fn finish_off_lock_stop<'a>(
    relock: impl FnOnce() -> Option<std::sync::MutexGuard<'a, Sessions>>,
    stop: OffLockStop,
    #[cfg(test)] mut on_wait: impl FnMut(),
) {
    match stop {
        OffLockStop::Orphan(taken) => super::exit_proof::stop_handles_off_lock(taken),
        OffLockStop::RollbackTarget {
            id,
            taken,
            remove_unsaved,
        } => {
            let id_guard = id.clone();
            let mut guard = HandoffStopGuard::new(move || {
                eprintln!(
                    "handoff rollback {id_guard}: unwound before exit proof; retaining live K4 reservation"
                );
            });
            #[cfg(test)]
            let forced = FORCE_ROLLBACK_STOP_ERR.take();
            #[cfg(not(test))]
            let forced: Option<String> = None;
            let stop_res = match forced {
                Some(err) => {
                    #[cfg(test)]
                    on_wait();
                    let pgids = super::exit_proof::unproved_pgids_of(&taken);
                    Err(Box::new((err, taken, pgids)))
                }
                None => stop_taken_handles(
                    taken,
                    true,
                    #[cfg(test)]
                    &mut on_wait,
                )
                .map(|_| ()),
            };
            match stop_res {
                Ok(()) => match relock() {
                    Some(mut sessions) => {
                        guard.disarm();
                        sessions.close_hold.handoff_stopping.remove(&id);
                        sessions.close_hold.acp_loading.remove(&id);
                        if remove_unsaved {
                            super::exit_proof::finish_remove_unsaved(&mut sessions, &id);
                        } else if let Err(e) = sessions.close_now(&id, true) {
                            eprintln!("handoff rollback close {id} failed: {e}");
                        }
                    }
                    None => {
                        guard.disarm();
                        eprintln!(
                            "handoff rollback {id}: registry poisoned after exit proof; reservation retained"
                        );
                    }
                },
                Err(failed) => {
                    let (err, unstopped, unproved) = *failed;
                    eprintln!(
                        "handoff rollback {id}: exit proof failed ({err}); retaining retryable K4 hold"
                    );
                    let orphan = match relock() {
                        Some(mut sessions) => {
                            let orphan = sessions.restore_handoff_source(&id, unstopped);
                            if orphan.is_none() {
                                sessions.close_hold.handoff_stopping.remove(&id);
                                super::exit_proof::record_hold(
                                    &mut sessions,
                                    &id,
                                    unproved,
                                    remove_unsaved,
                                    true,
                                );
                            }
                            orphan
                        }
                        None => Some(unstopped),
                    };
                    drop(orphan);
                    guard.disarm();
                }
            }
        }
    }
}

impl Sessions {
    fn take_handoff_source(&mut self, from: &str) -> Result<TakenHandoffSource, String> {
        let entry = self.entry(from)?;
        let scrollback = entry.pty.as_ref().map(Pty::snapshot);
        let taken = TakenHandoffSource {
            pty: entry.pty.take(),
            acp: entry.acp.take(),
            stale: entry.stale.take(),
            scrollback,
        };
        self.close_hold.handoff_stopping.insert(from.to_string());
        Ok(taken)
    }
    fn restore_handoff_source(
        &mut self,
        from: &str,
        taken: TakenHandoffSource,
    ) -> Option<TakenHandoffSource> {
        let Some(entry) = self.entries.get_mut(from) else {
            return Some(taken);
        };
        if entry.meta.state != SessionState::Running || entry.agent_ended {
            return Some(taken);
        }
        if let Some(pty) = taken.pty {
            entry.pty = Some(pty);
        }
        if let Some(acp) = taken.acp {
            entry.acp = Some(acp);
        }
        if let Some(stale) = taken.stale {
            entry.stale = Some(stale);
        }
        None
    }
    /// Detaches live process handles from a newly started rollback target while keeping its row
    /// `Running` and reserved in `handoff_stopping` so `seat_now(id).live == true` maintains K4
    /// writer exclusion until off-lock exit proof completes.
    fn take_for_rollback(&mut self, id: &str, remove_unsaved: bool) -> OffLockStop {
        let taken = match self.entries.get_mut(id) {
            Some(entry) => TakenHandoffSource {
                pty: entry.pty.take(),
                acp: entry.acp.take(),
                stale: entry.stale.take(),
                scrollback: None,
            },
            None => TakenHandoffSource {
                pty: None,
                acp: None,
                stale: None,
                scrollback: None,
            },
        };
        self.close_hold.handoff_stopping.insert(id.to_string());
        OffLockStop::RollbackTarget {
            id: id.to_string(),
            taken,
            remove_unsaved,
        }
    }
    fn collect_off_lock_stops(&mut self, extra: Option<OffLockStop>) -> Vec<OffLockStop> {
        let mut stops = std::mem::take(&mut self.close_hold.pending_off_lock_stops);
        if let Some(stop) = extra {
            stops.push(stop);
        }
        stops
    }
    fn finalize_stopped_source(
        &mut self,
        from: &str,
        scrollback: Option<Vec<u8>>,
    ) -> Result<(), String> {
        if let Some(bytes) = scrollback {
            self.queue_save(from.to_string(), bytes);
        }
        let mut canceled_sends = Vec::new();
        if let Some(entry) = self.entries.get_mut(from) {
            if let Some(token) = entry.token.take() {
                crate::logs::unregister(&token);
            }
            entry.pty = None;
            entry.acp = None;
            entry.stale = None;
            entry.token_hash = None;
            entry.meta.pid = None;
            entry.meta.holder_status = None;
            if entry.meta.state == SessionState::Running {
                entry.meta.state = resumable(&entry.meta);
            }
            entry.meta.ended_at.get_or_insert(queue::now_ms());
            canceled_sends = entry.meta.send_queue.iter().map(|s| s.id.clone()).collect();
            cancel_queue(entry);
            cap_log(&mut entry.meta.send_log);
        }
        for send_id in canceled_sends {
            self.send_meta.widget_hashes.remove(&send_id);
        }
        self.queue.close(from, false)?;
        super::wake::turns::record(self);
        remove_hooks(&self.home, from)?;
        crate::sandbox::daily::remove_daily_profile(&self.home, from);
        super::hands_steer::release(&mut self.queue, from);
        self.save()
    }
}

/// V2-5b: a problem card's fix. The ended session starts again as it ran (its conversation resumed when there is one),
/// or once without Nunchiro hooks; a fresh start closes the old row once the new one runs (a resume replaces it).
/// Owner and window only; a running session is refused, so no screen text can restart a working one.
pub(crate) fn problem_fix(
    registry: &std::sync::Mutex<Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    id: &str,
    fix: crate::problems::Fix,
) -> Response {
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    if fix == crate::problems::Fix::TrustVersion {
        let home = lock()?.home().to_path_buf();
        crate::agent_canary::trust(&home);
        return Ok(Reply::Ack);
    }
    let mut launch = lock()?.restart_launch(id, fix)?;
    launch.without_hooks = fix == crate::problems::Fix::StartWithoutHooks;
    let mut launch = launch.prepare()?;
    let mut sessions = lock()?;
    // Checked again under the lock that starts: the row may have been closed or restarted meanwhile.
    sessions.restart_launch(id, fix)?;
    if stopping.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst)) {
        return Err("core is stopping".into());
    }
    let prior = &sessions.entries[id].meta;
    let prior_placed_by = prior.placed_by.clone();
    let seat = prior.role_skills.clone();
    let worker = crate::machines::admission::is_worker_entry(prior, true);
    let mut session = super::wake::restarts(&mut sessions, id, &launch.id, |s| match worker {
        true => s.start_with_parent(&launch, Some(id)),
        false => launch.start_as(s, Some(id), Admission::Tab),
    })?;
    role_skills::follow(&mut sessions, seat, &session.id);
    if session.placed_by.is_none()
        && let Some(pb) = prior_placed_by
        && let Some(entry) = sessions.entries.get_mut(&session.id)
    {
        entry.meta.placed_by = Some(pb.clone());
        session.placed_by = Some(pb);
        if let Err(e) = sessions.save() {
            eprintln!("problem fix: placed_by not saved yet: {e}");
        }
    }
    launch.committed = true;
    // The new session runs either way: a failed close of the old row is logged, not returned. V2-6d: the core's own
    // close of a replaced row, so it closes at once (no Undo, and the user's pending close keeps its window).
    if sessions.entries.contains_key(id)
        && let Err(e) = sessions.close_now(id, true)
    {
        eprintln!("problem fix: closing {id} failed: {e}");
    }
    Ok(Reply::Started {
        session,
        placed: None,
    })
}

impl Sessions {
    /// V2-5b: the launch that starts an ended session again, as the window's v1a-33 restart does.
    pub(crate) fn restart_launch(
        &self,
        id: &str,
        fix: crate::problems::Fix,
    ) -> Result<Launch, String> {
        let entry = self.entries.get(id).ok_or("unknown session")?;
        let meta = &entry.meta;
        if meta.side_chat {
            return Err("Side chat is temporary; open a new side chat".into());
        }
        // Ticket 286: a session whose agent ended (its shell still Running) restarts like an exited one.
        if meta.state == SessionState::Closed || entry.agent_live() {
            return Err("only an ended session can be restarted".into());
        }
        // A shell keeps no record of a login tab's account folder: started again it could sign in elsewhere.
        if meta.kind == AgentKind::Shell {
            return Err("start this shell again by hand".into());
        }
        // Only the fix the session's own card offers.
        let offered = match fix {
            crate::problems::Fix::Restart => crate::problems::Case::Unexpected,
            crate::problems::Fix::StartWithoutHooks => crate::problems::Case::HookTrust,
            crate::problems::Fix::TrustVersion => crate::problems::Case::AgentChanged, // answered before this
        };
        if meta.problem.as_ref().map(|p| p.case) != Some(offered) {
            return Err("this card offers another fix".into());
        }
        let resume = meta.agent_session_id.clone().filter(|_| {
            meta.kind == AgentKind::Codex || self.queue.attention(id).completion_seq > 0
        });
        let args = match (&resume, &entry.args) {
            (None, Some(args)) => args.clone(),
            _ => vec![],
        };
        if resume.is_none() && meta.cwd != meta.project {
            return Err("this session ran in a worktree; start it again there by hand".into());
        }
        let mut launch = self
            .launch(StartSession {
                kind: meta.kind,
                project: meta.project.clone(),
                worktree: false,
                label: meta.label.clone(),
                args,
                model: meta.model.clone(),
                effort: meta.effort.clone(),
                account: meta.account.clone().filter(|_| resume.is_none()),
                resume,
                permission_mode: None,
            })
            .owner_start()
            .with_inherited_machine_cap(meta.machine_access);
        launch.teammate = meta.teammate.clone();
        super::start::carry_grants_from_meta(self, &mut launch, meta);
        launch.home_lock |= meta.home_lock;
        launch.no_mcp |= meta.no_mcp;
        launch.follow(self, id).again(self, id, true);
        launch.hands_requested = false;
        launch.hands_carried |= meta.reach.is_some_and(|r| r.hands);
        if meta.home_lock {
            if !launch.grant_source_ids.iter().any(|s| s == id) {
                launch.grant_source_ids.push(id.to_string());
            }
            for folder in &meta.folders {
                if !launch.inherited_folders.contains(folder) {
                    launch.inherited_folders.push(folder.clone());
                }
            }
        }
        Ok(launch)
    }
    /// V2-5b: an owner's Start whose agent is missing still gets a tab: a failed session showing its card. Any other
    /// error is returned as it was.
    pub(crate) fn start_failed(&mut self, start: &StartSession, error: String) -> Response {
        self.start_failed_at(start, None, error)
    }
    pub(crate) fn start_failed_at(
        &mut self,
        start: &StartSession,
        folder: Option<&Path>,
        error: String,
    ) -> Response {
        let (acp_agent, problem) = failed_card(start, &error);
        let (Some(problem), Ok(project)) = (problem, fs::canonicalize(&start.project)) else {
            return Err(error);
        };
        let cwd = folder
            .map(|p| managed_start_folder(&self.home, &self.settings, &project, p))
            .transpose()?
            .unwrap_or_else(|| project.clone());
        let id = store::new_id()?;
        self.queue.register(&id, start.kind, queue::now_ms())?;
        let meta = failed_session_meta(id.clone(), start, project, cwd, acp_agent, problem);
        let read_only = crate::caps::launched_read_only(start.kind, &start.args);
        self.entries.insert(
            id.clone(),
            failed_entry(meta.clone(), start.args.clone(), read_only),
        );
        self.queue.close(&id, true)?;
        if let Err(e) = self.save() {
            self.entries.remove(&id);
            return Err(e);
        }
        // V2-4b: a Claude entry refused for lack of an API key keeps its V2-4a reply (the refusal as an error) beside
        // the failed row that carries its one-line card.
        if meta.problem.as_ref().map(|p| p.case) == Some(crate::problems::Case::AcpRefused) {
            return Err(error);
        }
        Ok(Reply::Started {
            session: self.snapshot_session(&meta),
            placed: None,
        })
    }
}

/// V2-4b: a failed start's card and, for an ACP agent, the agent it names (`start.args[0]`); an entry not approved or
/// changed is no card.
fn failed_card(
    start: &StartSession,
    error: &str,
) -> (Option<String>, Option<crate::problems::Problem>) {
    let acp_agent = (start.kind == AgentKind::Acp)
        .then(|| start.args.first().cloned())
        .flatten();
    let problem = match &acp_agent {
        Some(name) => crate::problems::acp_failed(&crate::acp::label_of(name), error),
        None => crate::problems::start_failed(start.kind, error),
    };
    (acp_agent, problem)
}

fn verify_acp_home_isolation(home: &Path, acp_agent: &str, launch: &Launch) -> Result<(), String> {
    let parent_off = launch
        .parent_grants
        .as_ref()
        .is_some_and(|g| g.native_mcp == crate::api::NativeMcp::Off);
    let needs_off = launch
        .effective_grants
        .as_ref()
        .is_some_and(|g| g.native_mcp == crate::api::NativeMcp::Off)
        || parent_off;
    if !needs_off || (!launch.home_lock && !parent_off) {
        return Ok(());
    }
    let variant = crate::acp::isolation::identify_variant(home, acp_agent);
    if !crate::acp::isolation::is_isolation_proved(home, &variant.key) {
        if launch.home_lock {
            return Err(
                nunchiro_safety::grants::GrantsRefusal::AcpIsolationUnproved {
                    variant: variant.label,
                }
                .to_string(),
            );
        }
        return Err(format!(
            "caps_escalation_denied: native MCP isolation is not proved for ACP runtime {}",
            variant.label
        ));
    }
    Ok(())
}

fn launch_granted_folders(launch: &Launch) -> Vec<PathBuf> {
    launch
        .daily_sandbox
        .as_ref()
        .map_or_else(Vec::new, |s| s.granted_folders.clone())
}

fn prior_conversation(entries: &BTreeMap<String, Entry>, prior: &[String]) -> Option<String> {
    prior
        .iter()
        .find_map(|id| entries[id].meta.conversation.clone())
}

fn acp_machine_access(
    entries: &BTreeMap<String, Entry>,
    launch: &Launch,
    prior: &[String],
) -> Option<crate::machines::MachineAccess> {
    launch
        .capped()
        .or_else(|| launch.effective_machine_access())
        .into_iter()
        .chain(super::start::prior_machine_access(entries, prior))
        .min()
}

fn acp_entry(meta: Session, token: String, launch: &Launch, acp: crate::acp::Acp) -> Entry {
    Entry {
        meta,
        pty: None,
        pty_size: None,
        token_hash: Some(store::token_sha256(&token)),
        token: Some(token),
        stale: None,
        observer: waiting::Observer::default(),
        delivery: EntryDelivery::default(),
        switch: None,
        walk: None,
        walk_error: None,
        skip_chosen: false,
        skip_hold: None,
        args: None,
        read_only: launch.read_only,
        checkout_key: launch
            .checkout_key
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned(),
        readonly_sandbox: launch.readonly_sandbox.clone(),
        daily_sandbox: launch.daily_sandbox.clone(),
        permission: vec![],
        bypass_disabled: false,
        saved: Default::default(),
        probe: None,
        version_probe: None,
        acp: Some(acp),
        agent_ended: false,
        card_due: None,
        launch: None,
        remote: Default::default(),
        linked: None, // `spawn_acp` sets it
    }
}

fn acp_launch_agent(launch: &Launch) -> Result<&str, String> {
    let start = &launch.start;
    match start.args.as_slice() {
        [name] => Ok(name.as_str()),
        [name, flag, ..]
            if flag == SIDE_CHAT_ARG
                && matches!(start.args.len(), 2..=4)
                && launch.read_only
                && start.resume.is_none()
                && !name.is_empty()
                && !name.starts_with('-') =>
        {
            launch.check_acp_side_chat_sandbox()?;
            Ok(name.as_str())
        }
        args if args.iter().any(|a| a == SIDE_CHAT_ARG) => {
            Err("invalid temporary Side chat launch".into())
        }
        _ => Err("an ACP session takes its agent name only (acp:<name>)".into()),
    }
}

// V2-4a: ACP sessions. The agent is a stdio child of the core (no PTY, no holder); it launches only at the
// `agents.toml` content a human approved, checked again right here under the lock that spawns it.
impl Sessions {
    /// The rows an ACP resume continues. Resumed only through `session/load` of a conversation this core recorded for
    /// the same agent.
    /// The bot an ACP start runs as: its own, else the one the sessions it resumes ran as, so the seat keeps it.
    fn acp_teammate(&self, launch: &Launch, prior: &[String]) -> Option<String> {
        launch.teammate.clone().or_else(|| {
            prior
                .iter()
                .find_map(|id| self.entries[id].meta.teammate.clone())
        })
    }
    fn acp_prior(&self, launch: &Launch, name: &str) -> Result<Vec<String>, String> {
        let start = &launch.start;
        Ok(match &start.resume {
            None => vec![],
            Some(resume) => {
                let prior: Vec<String> = self
                    .entries
                    .values()
                    .filter(|e| {
                        e.meta.kind == AgentKind::Acp
                            && e.meta.acp_agent.as_deref() == Some(name)
                            && e.meta.project == launch.project
                            && e.meta.agent_session_id.as_ref() == Some(resume)
                    })
                    .map(|e| e.meta.id.clone())
                    .collect();
                if prior.is_empty() {
                    return Err("no resumable session of this agent".into());
                }
                // Also while an earlier resume of it still loads (its prior rows stay until then, below).
                if prior
                    .iter()
                    .any(|id| self.entries[id].meta.state == SessionState::Running)
                    || self
                        .close_hold
                        .acp_loading
                        .values()
                        .any(|rows| rows.iter().any(|row| prior.contains(row)))
                {
                    return Err("conversation is already running".into());
                }
                prior
            }
        })
    }
    pub(super) fn spawn_acp(&mut self, launch: &Launch) -> Result<Session, String> {
        if launch.origin.is_some() {
            return Err("a token session runs only Claude".into()); // ticket 573
        }
        let start = &launch.start;
        let name = acp_launch_agent(launch)?;
        if start.account.is_some() || launch.account.is_some() || launch.config.is_some() {
            return Err("an ACP agent has no account; it signs in on its own".into());
        }
        let proof = crate::approval::check_agent(&self.home, name)?;
        let prior = self.acp_prior(launch, name)?;
        super::memory::keep_marks(self, &prior, &launch.id)?;
        let daily_run = self.prepare_daily_run(launch);
        if launch.home_lock && daily_run.is_none() {
            return Err("the Home seat lock is missing from this start".into());
        }
        verify_acp_home_isolation(&self.home, name, launch)?;
        let resolved_mcp =
            crate::acp::mcp::resolve_for_launch(&self.home, launch.effective_grants.as_ref());
        // A hand-off's ceiling and the limit of its lead.
        let (words, cap, links) = launch.settled(self, &start.args);
        let strict = (launch.strict_acp_mode_ceiling).map(crate::caps::canonical::to_choice);
        let start_cap = strict.map_or(cap, |to| crate::caps::meet(to, cap));
        let mut acp = crate::acp::Acp::spawn_with_readonly(
            &proof,
            &launch.cwd,
            &self.home,
            start.resume.clone(),
            launch.read_only,
            launch.readonly_sandbox.as_ref(),
            daily_run.as_ref().map(|(s, p)| (s, p.as_path())),
            (&words.permission, start_cap),
            resolved_mcp.wire,
            launch.runtime.plan.as_ref(),
            launch
                .runtime
                .paid
                .as_ref()
                .map(|seat| (&seat.hermes, seat as &dyn crate::acp::Spawned)),
        )?;
        if let Some(ceiling) = launch.strict_acp_mode_ceiling {
            acp.enforce_strict_mode_ceiling(ceiling);
        }
        acp.hold_to_lead(cap);
        let id = launch.id.clone();
        match prior.first() {
            Some(old) => self.queue.prepare_resume(old, &id)?,
            None => self.queue.register(&id, AgentKind::Acp, queue::now_ms())?,
        }
        // In memory only: the agent never sees it (its env is the allowed names); an inside peer's owner token is
        // swapped for it, so the agent CLI run from the agent acts as this session.
        let token = super::spawn::session_token()?;
        let mut meta = self.acp_session_meta(launch, name, &prior, &acp, &resolved_mcp.sent_names);
        (meta.parent, meta.lineage) = links;
        meta.ran_mode = acp.effective_ran_mode(words.ran_mode.as_deref());
        // Ticket 1130 B-L3 round 3: the rows this run continues stay until `session/load` has succeeded (`refresh`
        // drops them then): the agent loads after this start, and a load that fails must leave the conversation, with
        // its id, in History.
        if !prior.is_empty() {
            self.close_hold.acp_loading.insert(id.clone(), prior);
        }
        super::launch::persist_daily_grants(&self.home, &id, &meta.folders);
        let linked = super::settings::linked_worktree::link(&self.home, &mut meta);
        let mut entry = acp_entry(meta.clone(), token, launch, acp);
        entry.linked = linked;
        self.entries.insert(id.clone(), entry);
        if let Err(e) = self.save() {
            let stop = self.take_for_rollback(&id, true);
            self.close_hold.pending_off_lock_stops.push(stop);
            return Err(e);
        }
        // shortcut: the agent's own list decides at apply time (`Acp::want` says an unlisted value in the chat and
        // leaves the agent's own), for the owner's start and an agent caller's alike.
        if start.model.is_some() || start.effort.is_some() {
            self.seat_wants(&id, start.model.clone(), start.effort.clone());
        }
        Ok(self.snapshot_session(&meta))
    }
    /// A queued send may go now: an ACP agent takes a prompt between turns, other agents by `delivery::ready`.
    pub(super) fn send_ready(&mut self, id: &str, snapshot: &Session) -> Result<bool, String> {
        // Ticket 1191: nothing goes into a stopped agent: it would read as delivered and wait unseen in its input. The
        // rows stay queued (the snapshot says "stuck") and go once it runs again, or the owner cancels them.
        if self.seat_stuck(id) {
            return Ok(false);
        }
        let entry = self.entry(id)?;
        Ok(match &entry.acp {
            Some(acp) => acp.ready() && !crate::delivery::blocked(&snapshot.pending),
            None => {
                let screen = entry.observer.screen.text();
                // Over once: a later question (a turn's permission prompt) restarts the quiet time, and no hold.
                entry.observer.unlisted = entry.observer.start_holds();
                // After a resume too the first message waits for the input box: a start question may still come.
                let mut attention = snapshot.attention.clone();
                attention.completion_seq =
                    (attention.completion_seq).saturating_sub(entry.observer.start_seq);
                !entry.observer.unlisted
                    && crate::delivery::ready(snapshot.kind, &attention, &snapshot.pending, &screen)
                    && !dialog_up(&screen, snapshot.kind)
                    && !shown_settling(entry)
            }
        })
    }
    /// Whether an answer to an async question can go in while the turn runs: the screen is current and shows the input
    /// box (so no dialog), and no request waits (a permission's hook is known before its dialog draws).
    pub(super) fn steer_ready(&mut self, id: &str) -> Result<bool, String> {
        // Ticket 1191: a stopped agent takes nothing, as in `send_ready`.
        let blocked = crate::delivery::blocked(&self.queue.items_of(id)) || self.seat_stuck(id);
        let entry = self.entry(id)?;
        Ok(entry.acp.is_none()
            && !blocked
            && !entry.observer.behind
            && !shown_settling(entry)
            && composer(&entry.observer.screen.text(), entry.meta.kind).is_some())
    }
    /// An ACP send: Esc or Ctrl+C cancels the turn; text is one prompt. No other key reaches the agent.
    pub(super) fn acp_send(
        &mut self,
        id: &str,
        send: &crate::delivery::Send,
    ) -> Result<(), String> {
        let entry = self.entries.get_mut(id).ok_or("session not found")?;
        let acp = entry.acp.as_mut().ok_or("session is not running")?;
        let keys: Vec<String> = send.keys.iter().map(|k| k.to_ascii_lowercase()).collect();
        if keys.len() == 1
            && matches!(keys[0].as_str(), "esc" | "escape" | "ctrl+c")
            && send.content.is_empty()
        {
            return acp.cancel(&mut self.queue);
        }
        if !keys.iter().all(|k| k == "enter") || send.content.trim().is_empty() {
            return Err("an ACP agent takes a text prompt or Esc".into());
        }
        acp.prompt(&entry.meta, &mut self.queue, &send.content)
    }
    /// An ACP session's chat, from its `session/update`s; `None` for other sessions (their chat is the transcript).
    pub(crate) fn acp_chat(
        &self,
        id: &str,
        before: Option<u64>,
        after: Option<u64>,
    ) -> Option<Result<crate::chat::Page, String>> {
        let entry = self.entries.get(id)?;
        (entry.meta.kind == AgentKind::Acp).then(|| match &entry.acp {
            Some(acp) => acp.chat(before, after),
            // shortcut: the chat of an ended ACP run is kept in memory only; a restored or ended row shows none until
            // a resume replays it through `session/load`. Persist the feed if V2-4b needs ended chats.
            None => crate::chat::Feed::default().page(None),
        })
    }
    /// V2-CF4: what the tree needs to show a session's sub-agents, read-only: the children an ACP agent announced
    /// (`subagent_update`, in memory), else the metadata and transcript path the caller folds outside this lock.
    pub(crate) fn kids_source(
        &mut self,
        id: &str,
    ) -> Result<(crate::chat::kids::Kids, Option<KidsFold>), String> {
        let entry = self.entry(id)?;
        if entry.meta.kind == AgentKind::Acp {
            let kids = entry
                .acp
                .as_ref()
                .map_or_else(Default::default, |a| a.kids().clone());
            return Ok((kids, None));
        }
        let meta = entry.meta.clone();
        // The chat reads the same file: its own path when one was found. Look 11-17 v4 B S1-1: the confined locate
        // (a walk of the agent's sessions folder, which can be on a volume macOS holds behind a dialog) runs in the
        // caller, after this lock is released; under it every request waited on the walk.
        let path = entry.observer.transcript.clone();
        Ok((Default::default(), Some((meta, path))))
    }
}

impl Sessions {
    fn acp_session_meta(
        &self,
        launch: &Launch,
        name: &str,
        prior: &[String],
        acp: &crate::acp::Acp,
        sent_mcp_servers: &[String],
    ) -> Session {
        let start = &launch.start;
        Session {
            side_chat: start.args.iter().any(|arg| arg == SIDE_CHAT_ARG),
            stopped_sends: Vec::new(),
            codex_home: None,
            skill_seat: acp_scope(launch.runtime.row.clone(), acp.skills_mounted),
            role_skills: (prior.iter()).find_map(|id| self.entries[id].meta.role_skills.clone()),
            send_waits: Default::default(),
            side_parent: side_parent(start),
            side_split: side_split(start),
            machine: None,
            id: launch.id.clone(),
            kind: AgentKind::Acp,
            project: launch.project.clone(),
            repo: super::spawn::prior_repo(&self.entries, prior, &launch.project),
            cwd: launch.cwd.clone(),
            label: start.label.clone(),
            auto_label: false,
            closed_by_command: false,
            state: SessionState::Running,
            agent_session_id: None,
            prior_agent_session_ids: vec![],
            agent_version: None,
            untested: false,
            pid: Some(acp.pid()),
            completion_seq: 0,
            attention: Box::default(),
            pending: vec![],
            send_log: Default::default(),
            send_queue: vec![],
            model: None,
            effort: None,
            pending_switch: None,
            start_commit: launch.start_commit.clone(),
            artifacts: None,
            blocked: None,
            holder_status: None,
            config_dir: None,
            account: None,
            conversation: prior_conversation(&self.entries, prior),
            acp_agent: Some(name.to_string()),
            problem: None,
            without_hooks: false,
            no_history: false,
            account_tab: false,
            home_lock: launch.home_lock,
            reach: None,
            effective_grants: launch.effective_grants.as_ref().map(|g| {
                crate::api::EffectiveGrants {
                    mcp_servers: sent_mcp_servers.to_vec(),
                    ..g.clone()
                }
            }),
            placed_by: (prior.iter()).find_map(|id| self.entries[id].meta.placed_by.clone()),
            browser_epoch: None,
            no_mcp: launch.no_mcp,
            strict_mcp: false,
            read_only: launch.read_only,
            home_mode: None,
            route: None,
            model_strict: false,
            maker_seen: None,
            start_receipt: None,
            remote_worker: false,
            machine_access: acp_machine_access(&self.entries, launch, prior),
            permission_mode: None,
            canonical_mode: None,
            starting: false,
            start_held: false,
            at_box: false,
            draft_home: None,
            take_back: false,
            turnover: None,
            design_first: false,
            ran_mode: None,
            start_mode: Some(PermissionChoice::Ask), // until it reports its mode (`pump_acp_entry`)
            mode_state: None,
            parent: None,
            lineage: Default::default(),
            teammate: self.acp_teammate(launch, prior),
            grants_bot: launch.effective_grants_bot(),
            resumed_from: vec![],
            owned_from: vec![],
            folders: launch_granted_folders(launch),
            level: None,
            schedule: None,
            token_origin: None,
            closed_at: None,
            ended_at: None,
            started_at: Some(queue::now_ms()),
            agent_ended: false,
            limit: None,
            folder_gone: false,
            ended_ask: None,
            modes: None,
            children: None,
            by_machine: None,
        }
    }
    fn prepare_daily_run(
        &self,
        launch: &Launch,
    ) -> Option<(crate::sandbox::DailyLock, std::path::PathBuf)> {
        launch.daily_sandbox.as_ref().map(|spec| {
            (
                spec.for_run(&self.home, &launch.id, None),
                crate::sandbox::daily::profile_path(&self.home, &launch.id),
            )
        })
    }
}

fn failed_session_meta(
    id: String,
    start: &StartSession,
    project: PathBuf,
    cwd: PathBuf,
    acp_agent: Option<String>,
    problem: crate::problems::Problem,
) -> Session {
    Session {
        side_chat: start.args.iter().any(|arg| arg == SIDE_CHAT_ARG),
        stopped_sends: Vec::new(),
        codex_home: None,
        skill_seat: None,
        role_skills: None,
        send_waits: Default::default(),
        side_parent: side_parent(start),
        side_split: side_split(start),
        machine: None,
        id,
        kind: start.kind,
        cwd,
        project,
        repo: None,
        label: start.label.clone(),
        auto_label: false,
        closed_by_command: false,
        state: SessionState::Failed,
        agent_session_id: None,
        prior_agent_session_ids: vec![],
        agent_version: None,
        untested: false,
        pid: None,
        completion_seq: 0,
        attention: Box::default(),
        pending: vec![],
        send_log: Default::default(),
        send_queue: vec![],
        model: start.model.clone(),
        effort: start.effort.clone(),
        pending_switch: None,
        start_commit: None,
        artifacts: None,
        blocked: None,
        holder_status: None,
        config_dir: None,
        account: None,
        conversation: None,
        problem: Some(problem),
        without_hooks: false,
        no_history: false,
        account_tab: false,
        home_lock: false, // a failed start runs nothing
        reach: None,
        effective_grants: None,
        placed_by: None,
        browser_epoch: None,
        no_mcp: false,
        strict_mcp: false,
        read_only: false, // a failed start runs nothing
        home_mode: None,
        route: None,
        model_strict: false,
        maker_seen: None,
        start_receipt: None,
        remote_worker: false,
        machine_access: None,
        permission_mode: None, // CHAT-PERMCHIP
        canonical_mode: None,
        starting: false,
        start_held: false,
        at_box: false,
        draft_home: None,
        take_back: false,
        turnover: None,
        design_first: false,
        ran_mode: None,
        start_mode: None,
        mode_state: None, // CHAT-MODELIST
        parent: None,     // V2.5-30
        lineage: Default::default(),
        teammate: None,
        grants_bot: None,
        resumed_from: vec![],
        owned_from: vec![],
        folders: vec![],
        level: None,
        schedule: None,
        token_origin: None, // ticket 573: an ACP agent or a failed start; `spawn_acp` refuses a token's
        closed_at: None,
        ended_at: None,
        started_at: Some(queue::now_ms()),
        agent_ended: false, // ticket 286
        limit: None,        // ticket 372: set per snapshot
        folder_gone: false, // look 1117 v13: set per snapshot
        ended_ask: None,    // look 1117 v10 N10-S3-3: set per snapshot
        modes: None,
        children: None,
        by_machine: None,
        acp_agent, // V2-4b: the sheet and the install page need the name
    }
}

fn failed_entry(meta: Session, args: Vec<String>, read_only: bool) -> Entry {
    Entry {
        meta,
        pty: None,
        pty_size: None,
        token: None,
        token_hash: None,
        stale: None,
        observer: Default::default(),
        delivery: Default::default(),
        switch: None,
        walk: None,
        walk_error: None,
        skip_chosen: false,
        skip_hold: None,
        args: Some(args),
        read_only,
        checkout_key: None,
        readonly_sandbox: None,
        daily_sandbox: None,
        permission: vec![],
        bypass_disabled: false,
        saved: Default::default(),
        probe: None,
        version_probe: None,
        acp: None, // V2-4a
        agent_ended: false,
        card_due: None,
        launch: None,
        remote: Default::default(),
        linked: None,
    }
}
