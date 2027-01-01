//! Retryable exit-proof reservations for failed stop/rollback operations so K4 writer
//! exclusion stays held across `refresh()` and owner `close()` until every tracked process
//! group (including ACP terminal groups after the ACP leader exits) is proved exited.
use super::handoff::group_esrch;
use super::handoff_acp::{TakenHandoffSource, finish_off_lock_stop};
use super::{Entry, Sessions, end_group, stop_stale};

#[derive(Debug, Clone)]
pub(super) struct ExitProofHold {
    /// Process groups (or sentinel `0` for an undrained in-flight terminal create) still
    /// requiring exit proof before K4 writer reservation can be released.
    pub(super) pgids: Vec<u32>,
    /// True for an unsaved rollback target whose row must be removed (and persisted) on proof.
    pub(super) remove_unsaved: bool,
    /// True when the row must be closed/removed once exit proof succeeds (rollback targets or
    /// seats where owner `close()` was already requested).
    pub(super) close_on_proof: bool,
}

fn push_unique_pid(out: &mut Vec<u32>, pid: u32) {
    if !out.contains(&pid) {
        out.push(pid);
    }
}

/// Stops orphaned handles strictly off the registry lock.
pub(super) fn stop_handles_off_lock(mut taken: TakenHandoffSource) {
    if let Some(stale) = taken.stale.take()
        && !stop_stale(&stale, true)
    {
        eprintln!(
            "handoff off-lock cleanup: stale pid {} did not stop",
            stale.pid
        );
    }
    if let Some(mut pty) = taken.pty.take()
        && let Err(e) = pty.stop()
    {
        let (pid, started, record) = (pty.pid(), pty.agent_started(), pty.holder().clone());
        if !end_group(pid, started, &record) {
            eprintln!("handoff off-lock cleanup: PTY pid {pid} stop failed: {e}");
        }
    }
    if let Some(mut acp) = taken.acp.take() {
        acp.stop();
    }
}

/// Collects live process/terminal group IDs from detached handles (used when a test hook or
/// stop error bypasses per-group exit checking).
pub(super) fn unproved_pgids_of(taken: &TakenHandoffSource) -> Vec<u32> {
    let mut out = Vec::new();
    if let Some(stale) = &taken.stale {
        push_unique_pid(&mut out, stale.pid);
    }
    if let Some(pty) = &taken.pty {
        push_unique_pid(&mut out, pty.pid());
    }
    if let Some(acp) = &taken.acp {
        push_unique_pid(&mut out, acp.pid());
        for pid in acp.terminal_pids() {
            push_unique_pid(&mut out, pid);
        }
    }
    out
}

/// Records or merges a retryable exit-proof reservation for `id`.
pub(super) fn record_hold(
    sessions: &mut Sessions,
    id: &str,
    pgids: Vec<u32>,
    remove_unsaved: bool,
    close_on_proof: bool,
) {
    if pgids.is_empty() {
        return;
    }
    let entry = sessions
        .close_hold
        .exit_proof_holds
        .entry(id.to_string())
        .or_insert_with(|| ExitProofHold {
            pgids: Vec::new(),
            remove_unsaved: false,
            close_on_proof: false,
        });
    for pid in pgids {
        push_unique_pid(&mut entry.pgids, pid);
    }
    entry.remove_unsaved |= remove_unsaved;
    entry.close_on_proof |= close_on_proof;
}

/// Returns the subset of `pgids` NOT proved exited. Fast `ESRCH` check runs first; when
/// `probe_ps` is true, at most one bounded `/bin/ps` snapshot checks any remaining groups.
fn unproved_pgids(pgids: &[u32], probe_ps: bool) -> Vec<u32> {
    let mut remaining = Vec::new();
    for &pid in pgids {
        if pid == 0 {
            push_unique_pid(&mut remaining, 0);
            continue;
        }
        let Ok(pgid) = i32::try_from(pid) else {
            push_unique_pid(&mut remaining, pid);
            continue;
        };
        if pgid <= 0 || !group_esrch(pgid) {
            push_unique_pid(&mut remaining, pid);
        }
    }
    if !probe_ps || remaining.iter().all(|&p| p == 0) {
        return remaining;
    }
    let Some(live) = crate::holder::local::live_groups() else {
        return remaining;
    };
    remaining
        .into_iter()
        .filter(|&pid| {
            pid == 0 || i32::try_from(pid).map_or(true, |pgid| pgid <= 0 || live.contains(&pgid))
        })
        .collect()
}

/// Persists removal of an unsaved rollback row (also marking `unsaved` so a transient save
/// failure is retried once disk is writable and no stale `Running` row remains on disk).
pub(super) fn finish_remove_unsaved(sessions: &mut Sessions, id: &str) {
    crate::sandbox::daily::remove_daily_profile(&sessions.home, id);
    if let Some(token) = sessions
        .entries
        .get_mut(id)
        .and_then(|entry| entry.token.take())
    {
        crate::logs::unregister(&token);
    }
    let _ = sessions.queue.close(id, false);
    super::close::remove_entries(
        sessions,
        &std::collections::BTreeSet::from([id.to_string()]),
    );
    sessions
        .unsaved
        .store(true, std::sync::atomic::Ordering::SeqCst);
    if let Err(e) = sessions.save() {
        crate::digest::faults::record(
            &sessions.home,
            crate::digest::faults::Place::Sessions,
            format_args!("handoff rollback remove {id}: record not saved: {e}"),
        );
    }
}

fn hold_pgids_with_entry(hold: &ExitProofHold, entry: Option<&Entry>) -> Vec<u32> {
    let acp = entry.and_then(|e| e.acp.as_ref());
    let mut pgids: Vec<u32> = hold
        .pgids
        .iter()
        .copied()
        .filter(|&p| p != 0 || acp.is_none())
        .collect();
    if let Some(acp) = acp {
        for pid in acp.terminal_pids() {
            push_unique_pid(&mut pgids, pid);
        }
    }
    pgids
}

/// Stops any live handles (`stale`, `pty`, `acp`) on `id` and, when `id` holds a failed exit-proof
/// reservation, performs a fast non-blocking `ESRCH`-only check under the registry lock (never
/// spawning `/bin/ps` or sleeping under lock). Returns `Ok(true)` when a `remove_unsaved`
/// reservation was finalized via `finish_remove_unsaved` (so caller must NOT persist a `Closed` row).
pub(super) fn stop_acp_and_verify_exit_proof(
    sessions: &mut Sessions,
    id: &str,
    owner: bool,
) -> Result<bool, String> {
    let entry = sessions.entry(id)?;
    if let Some(stale) = entry.stale.as_ref() {
        if !stop_stale(stale, owner) {
            return Err("session holder did not answer; the agent still runs".into());
        }
        entry.stale = None;
    }
    if let Some(pty) = entry.pty.as_mut()
        && let Err(e) = pty.stop()
    {
        let (pid, started, record) = (pty.pid(), pty.agent_started(), pty.holder().clone());
        if !(owner && pty.agent_running() && end_group(pid, started, &record)) {
            return Err(e);
        }
    }
    if let Some(acp) = entry.acp.as_mut() {
        acp.stop();
    }
    let Some(hold) = sessions.close_hold.exit_proof_holds.get(id).cloned() else {
        if let Some(entry) = sessions.entries.get_mut(id) {
            let _ = entry.acp.take();
        }
        return Ok(false);
    };
    let pgids = hold_pgids_with_entry(&hold, sessions.entries.get(id));
    let still_live = unproved_pgids(&pgids, false);
    if !still_live.is_empty() {
        if let Some(stored) = sessions.close_hold.exit_proof_holds.get_mut(id) {
            stored.pgids = still_live;
            stored.close_on_proof = true;
        }
        return Err("session holder did not answer; the agent still runs".into());
    }
    let removed = sessions.close_hold.exit_proof_holds.remove(id);
    sessions.close_hold.handoff_stopping.remove(id);
    sessions.close_hold.acp_loading.remove(id);
    if let Some(entry) = sessions.entries.get_mut(id) {
        let _ = entry.acp.take();
    }
    if removed.is_some_and(|h| h.remove_unsaved) {
        finish_remove_unsaved(sessions, id);
        return Ok(true);
    }
    Ok(false)
}

fn empty_taken() -> TakenHandoffSource {
    TakenHandoffSource {
        stale: None,
        pty: None,
        acp: None,
        scrollback: None,
    }
}

fn restore_close_handles(
    sessions: &mut Sessions,
    id: &str,
    taken: TakenHandoffSource,
) -> Option<TakenHandoffSource> {
    let Some(entry) = sessions.entries.get_mut(id) else {
        return Some(taken);
    };
    if entry.meta.state != crate::api::SessionState::Running || entry.agent_ended {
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

#[cfg(test)]
thread_local! {
    pub(crate) static DURING_CLOSE_HANDLE_STOP: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
    pub(crate) static DURING_CLOSE_EXIT_PROOF: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

pub(super) enum CloseHoldOutcome<'a> {
    NoHold(std::sync::MutexGuard<'a, Sessions>),
    Resolved(std::sync::MutexGuard<'a, Sessions>, TakenHandoffSource),
    RemovedUnsaved(crate::api::Response),
    Failed(crate::api::Response),
}

fn probe_pgids_off_lock(pgids: &[u32], owner_wait: bool) -> Vec<u32> {
    #[cfg(test)]
    if let Some(hook) = DURING_CLOSE_EXIT_PROOF.take() {
        hook();
    }
    let mut still_live = unproved_pgids(pgids, true);
    if !still_live.is_empty() && owner_wait {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(200);
        while !still_live.is_empty() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
            still_live = unproved_pgids(&still_live, false);
        }
        if !still_live.is_empty() {
            still_live = unproved_pgids(&still_live, true);
        }
    }
    still_live
}

fn stop_taken_for_close_off_lock(
    mut taken: TakenHandoffSource,
    pgids: &mut Vec<u32>,
) -> (Result<(), String>, TakenHandoffSource, TakenHandoffSource) {
    let mut unstopped = empty_taken();
    let mut stopped = empty_taken();
    let mut err: Option<String> = None;
    if let Some(stale) = taken.stale.take() {
        if stale.pid > 0 {
            push_unique_pid(pgids, stale.pid);
        }
        if !stop_stale(&stale, true) {
            unstopped.stale = Some(stale);
            err.get_or_insert_with(|| "session holder did not answer; the agent still runs".into());
        } else {
            stopped.stale = Some(stale);
        }
    }
    if let Some(mut pty) = taken.pty.take() {
        let (pid, started, record) = (pty.pid(), pty.agent_started(), pty.holder().clone());
        if pid > 0 {
            push_unique_pid(pgids, pid);
        }
        let stop_res = pty.stop();
        if let Err(e) = stop_res {
            if !(pty.agent_running() && end_group(pid, started, &record)) {
                unstopped.pty = Some(pty);
                err.get_or_insert(e);
            } else {
                stopped.pty = Some(pty);
            }
        } else {
            stopped.pty = Some(pty);
        }
    }
    if let Some(mut acp) = taken.acp.take() {
        acp.stop();
        if acp.pid() > 0 {
            push_unique_pid(pgids, acp.pid());
        }
        for pid in acp.terminal_pids() {
            push_unique_pid(pgids, pid);
        }
        stopped.acp = Some(acp);
    }
    (err.map_or(Ok(()), Err), unstopped, stopped)
}

fn detach_for_close_off_lock(
    sessions: &mut Sessions,
    id: &str,
) -> Option<(Vec<u32>, TakenHandoffSource, bool)> {
    let hold = sessions.close_hold.exit_proof_holds.get(id).cloned();
    let entry = sessions.entries.get_mut(id)?;
    let has_live_handles = (entry.meta.state == crate::api::SessionState::Running
        || entry.meta.side_chat)
        && (entry.stale.is_some() || entry.pty.is_some() || entry.acp.is_some());
    if hold.is_none() && !has_live_handles {
        return None;
    }
    let is_shell = entry.meta.kind == crate::api::AgentKind::Shell;
    let scrollback = is_shell
        .then(|| entry.pty.as_ref().map(crate::pty::Pty::snapshot))
        .flatten();
    let pgids = hold
        .as_ref()
        .map(|h| hold_pgids_with_entry(h, Some(entry)))
        .unwrap_or_default();
    let taken = TakenHandoffSource {
        stale: entry.stale.take(),
        pty: entry.pty.take(),
        acp: entry.acp.take(),
        scrollback,
    };
    sessions.close_hold.handoff_stopping.insert(id.to_string());
    Some((pgids, taken, is_shell))
}

/// Stops live handles and resolves any exit-proof reservation for owner `close()` strictly off the
/// registry mutex: keeps K4 held via `handoff_stopping` (+ `exit_proof_holds` on retry) while
/// stopping handles and running `/bin/ps` + bounded waits off-lock, then re-acquires the lock to
/// finalize (preserving Shell replay views and calling `finish_remove_unsaved` for `remove_unsaved`
/// reservations so failed launches never persist Closed). After a failed stop the row closes once the agent has ended, but
/// only when it `closes`: a restart keeps it.
pub(super) fn resolve_close_hold_off_lock<'a>(
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    id: &str,
    closes: bool,
    relock: &impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
) -> CloseHoldOutcome<'a> {
    if sessions.close_hold.handoff_stopping.contains(id) {
        drop(sessions);
        return CloseHoldOutcome::Failed(Err(format!("{id} is busy: not closed")));
    }
    let Some((mut pgids, mut taken, is_shell)) = detach_for_close_off_lock(&mut sessions, id)
    else {
        return CloseHoldOutcome::NoHold(sessions);
    };
    drop(sessions);

    #[cfg(test)]
    if let Some(hook) = DURING_CLOSE_HANDLE_STOP.take() {
        hook();
    }

    let pre_scrollback = taken.scrollback.take();
    let (stop_res, mut unstopped, mut stopped) = stop_taken_for_close_off_lock(taken, &mut pgids);
    let shell_view = is_shell
        .then(|| {
            stopped
                .pty
                .as_ref()
                .map(crate::pty::Pty::snapshot)
                .or(pre_scrollback)
        })
        .flatten();
    let still_live = probe_pgids_off_lock(&pgids, stop_res.is_ok());

    let Some(mut sessions) = relock() else {
        drop(unstopped);
        drop(stopped);
        return CloseHoldOutcome::Failed(Err("session registry unavailable".into()));
    };
    sessions.close_hold.handoff_stopping.remove(id);
    if stop_res.is_err() || !still_live.is_empty() {
        if unstopped.acp.is_none() {
            unstopped.acp = stopped.acp.take();
        }
        let orphan = restore_close_handles(&mut sessions, id, unstopped);
        if let Some(stored) = sessions.close_hold.exit_proof_holds.get_mut(id) {
            if !still_live.is_empty() {
                stored.pgids = still_live;
            }
            stored.close_on_proof |= closes;
        } else if !still_live.is_empty() {
            record_hold(&mut sessions, id, still_live, false, closes);
        }
        if let Some(bytes) = shell_view
            && let Some(entry) = sessions.entries.get_mut(id)
            && entry.meta.kind == crate::api::AgentKind::Shell
            && entry.pty.is_none()
        {
            entry.saved = Some(crate::pty::Saved::new(bytes)).into();
        }
        drop(sessions);
        drop(orphan);
        drop(stopped);
        let msg = stop_res
            .err()
            .unwrap_or_else(|| "session holder did not answer; the agent still runs".into());
        return CloseHoldOutcome::Failed(Err(msg));
    }
    let removed = sessions.close_hold.exit_proof_holds.remove(id);
    sessions.close_hold.acp_loading.remove(id);
    if removed.is_some_and(|h| h.remove_unsaved) {
        sessions.forget_home(id);
        finish_remove_unsaved(&mut sessions, id);
        sessions.coordinator_left(id);
        drop(sessions);
        drop(unstopped);
        drop(stopped);
        return CloseHoldOutcome::RemovedUnsaved(Ok(crate::api::Reply::Ack));
    }
    if let Some(bytes) = shell_view
        && let Some(entry) = sessions.entries.get_mut(id)
        && entry.meta.kind == crate::api::AgentKind::Shell
    {
        entry.saved = Some(crate::pty::Saved::new(bytes)).into();
    }
    drop(unstopped);
    CloseHoldOutcome::Resolved(sessions, stopped)
}

/// Fast, non-blocking `ESRCH`-only sweep during `refresh_unsaved`: releases holds whose
/// tracked groups have already disappeared without spawning any subprocess under lock.
pub(super) fn try_release_esrch_exit_proofs(sessions: &mut Sessions) -> bool {
    if sessions.close_hold.exit_proof_holds.is_empty() {
        return false;
    }
    let mut ready = Vec::new();
    for (id, hold) in &sessions.close_hold.exit_proof_holds {
        if sessions.close_hold.handoff_stopping.contains(id) {
            continue;
        }
        let pgids = hold_pgids_with_entry(hold, sessions.entries.get(id));
        if unproved_pgids(&pgids, false).is_empty() {
            ready.push((id.clone(), hold.remove_unsaved, hold.close_on_proof));
        }
    }
    if ready.is_empty() {
        return false;
    }
    for (id, remove_unsaved, close_on_proof) in ready {
        sessions.close_hold.exit_proof_holds.remove(&id);
        sessions.close_hold.handoff_stopping.remove(&id);
        sessions.close_hold.acp_loading.remove(&id);
        if close_on_proof {
            if remove_unsaved {
                finish_remove_unsaved(sessions, &id);
            } else if let Err(e) = sessions.close_now(&id, true) {
                eprintln!("exit-proof release close {id} failed: {e}");
            }
        }
    }
    true
}

/// Drains pending off-lock stops and retries any held exit-proof reservations strictly off
/// the registry lock so K4 releases cleanly once every tracked process group exits.
pub(crate) fn flush_off_lock_stops<'a>(
    relock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
) {
    let stops = match relock() {
        Some(mut sessions) => std::mem::take(&mut sessions.close_hold.pending_off_lock_stops),
        None => return,
    };
    for stop in stops {
        finish_off_lock_stop(
            &relock,
            stop,
            #[cfg(test)]
            || {},
        );
    }
    let holds: Vec<(String, Vec<u32>)> = match relock() {
        Some(sessions) => sessions
            .close_hold
            .exit_proof_holds
            .iter()
            .filter(|(id, _)| !sessions.close_hold.handoff_stopping.contains(*id))
            .map(|(id, hold)| {
                (
                    id.clone(),
                    hold_pgids_with_entry(hold, sessions.entries.get(id)),
                )
            })
            .collect(),
        None => return,
    };
    if holds.is_empty() {
        return;
    }
    let checked: Vec<(String, Vec<u32>)> = holds
        .into_iter()
        .map(|(id, pgids)| (id, unproved_pgids(&pgids, true)))
        .collect();
    let mut drop_off_lock = Vec::new();
    if let Some(mut sessions) = relock() {
        for (id, still_live) in checked {
            if sessions.close_hold.handoff_stopping.contains(&id) {
                continue;
            }
            if !still_live.is_empty() {
                if let Some(hold) = sessions.close_hold.exit_proof_holds.get_mut(&id) {
                    hold.pgids = still_live;
                }
                continue;
            }
            let fresh_live = sessions
                .entries
                .get(&id)
                .and_then(|e| e.acp.as_ref())
                .map(|acp| unproved_pgids(&acp.terminal_pids(), false))
                .unwrap_or_default();
            if !fresh_live.is_empty() {
                if let Some(hold) = sessions.close_hold.exit_proof_holds.get_mut(&id) {
                    hold.pgids = fresh_live;
                }
                continue;
            }
            let Some(hold) = sessions.close_hold.exit_proof_holds.remove(&id) else {
                continue;
            };
            sessions.close_hold.handoff_stopping.remove(&id);
            sessions.close_hold.acp_loading.remove(&id);
            if hold.close_on_proof {
                if let Some(entry) = sessions.entries.get_mut(&id)
                    && let Some(acp) = entry.acp.take()
                {
                    drop_off_lock.push(acp);
                }
                if hold.remove_unsaved {
                    finish_remove_unsaved(&mut sessions, &id);
                } else if let Err(e) = sessions.close_now(&id, true) {
                    eprintln!("exit-proof retry close {id} failed: {e}");
                }
            }
        }
    }
    drop(drop_off_lock);
}
