//! Shared exit proof and recovery for writer replacement.

use super::{HandoffStopGuard, OffLockStop, Sessions, StopHandlesResult, stop_taken_source};
use crate::ledger::{Ledger, Task};
use std::sync::Mutex;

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
    let mut sessions = lock()?;
    sessions.close_hold.handoff_stopping.remove(from);
    guard.disarm();
    if let Err(failure) = finish_stop(&mut sessions, from, result) {
        let (err, orphan) = *failure;
        drop(sessions);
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
