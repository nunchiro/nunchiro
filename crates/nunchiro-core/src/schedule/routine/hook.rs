//! Integration hooks between `schedule::fire` / `Schedules` and alongside routines.

use super::sidecar::check_state_dir;
use super::{
    AlongsideStore, CoreFetcher, CoreSnapshot, RoutineMode, RoutineState, TickDecision, commit_run,
    evaluate_tick,
};
use crate::schedule::{Entry, Last, Outcome, lock};
use crate::sessions::Sessions;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Prepared entry ready for launch after alongside Stage-1 / Stage-2 evaluation.
pub(crate) struct PrepRun {
    pub home: PathBuf,
    pub entry: Entry,
    pub pending_state: Option<RoutineState>,
}

/// Evaluates an entry's alongside routine before launching an agent seat.
///
/// - No sidecar or non-alongside entry -> returns `Ok(Some(PrepRun))` unchanged (legacy path).
/// - Tampered/unreadable sidecar or state -> fails closed, records `Outcome::Failed` + card, returns `Err`.
/// - Stage-1 / Stage-2 skip -> records `Outcome::Skipped` (0 tokens, zero wake), returns `Ok(None)`.
/// - Stage-2 wake -> appends compact structured diff + stale notice to `entry.run.task` and
///   returns `pending_state` to be committed only after `start()` succeeds.
pub(crate) fn eval_before_start(
    registry: &Mutex<Sessions>,
    entry: &Entry,
    now_ms: u64,
    who: crate::pressure::Who,
) -> Result<Option<PrepRun>, String> {
    let snap = {
        let sessions = lock(registry)?;
        CoreSnapshot {
            home: sessions.home().to_path_buf(),
            now_ms,
            owner_decisions: sessions.queue.owner_items().to_vec(),
            schedules: sessions.schedules.list().unwrap_or_default(),
        }
    };
    let home = snap.home.clone();
    let store = match AlongsideStore::load(&home) {
        Ok(store) => store,
        Err(why) => {
            let reason = format!("alongside routine integrity check failed: {why}");
            record_integrity_failure(registry, entry, now_ms, &reason);
            return Err(reason);
        }
    };
    let Some(cfg) = store.get(&entry.id) else {
        return Ok(Some(PrepRun {
            home,
            entry: entry.clone(),
            pending_state: None,
        }));
    };
    if cfg.mode != RoutineMode::Alongside {
        return Ok(Some(PrepRun {
            home,
            entry: entry.clone(),
            pending_state: None,
        }));
    }
    let force = who == crate::pressure::Who::Window;
    let fetcher = CoreFetcher::new(snap);
    let decision = match evaluate_tick(&home, cfg, &fetcher, now_ms, force) {
        Ok(decision) => decision,
        Err(why) => {
            record_integrity_failure(registry, entry, now_ms, &why);
            return Err(why);
        }
    };
    match decision {
        TickDecision::Skip { reason, .. } => {
            record_zero_token_skip(registry, entry, now_ms, &reason);
            Ok(None)
        }
        TickDecision::Wake {
            prompt_appendix,
            pending_state,
            ..
        } => {
            let mut enriched = entry.clone();
            enriched.run.task = Some(match &entry.run.task {
                Some(task) => format!("{task}\n\n{prompt_appendix}"),
                None => prompt_appendix,
            });
            Ok(Some(PrepRun {
                home,
                entry: enriched,
                pending_state: Some(*pending_state),
            }))
        }
    }
}

/// Commits the routine's updated snapshot and timestamp once `start()` succeeded.
pub(crate) fn commit_after_start(prep: &PrepRun) {
    if let Some(state) = &prep.pending_state
        && let Err(e) = commit_run(&prep.home, state)
    {
        crate::digest::faults::record(
            &prep.home,
            crate::digest::faults::Place::Schedules,
            format_args!("alongside routine state not saved: {e}"),
        );
    }
}

fn record_zero_token_skip(registry: &Mutex<Sessions>, entry: &Entry, now_ms: u64, reason: &str) {
    if let Ok(mut sessions) = lock(registry) {
        let last = Last {
            session: None,
            at: now_ms,
            result: Some(Outcome::Skipped),
            reason: Some(reason.chars().take(200).collect()),
        };
        sessions.schedules.record(entry, last);
        sessions.schedules_changed();
    }
}

fn record_integrity_failure(registry: &Mutex<Sessions>, entry: &Entry, now_ms: u64, reason: &str) {
    eprintln!("schedule {}: {reason}", entry.id);
    if let Ok(mut sessions) = lock(registry) {
        let short: String = reason.chars().take(200).collect();
        let last = Last {
            session: None,
            at: now_ms,
            result: Some(Outcome::Failed),
            reason: Some(short.clone()),
        };
        sessions.schedules.record(entry, last);
        sessions.failed_run_card(&entry.id, &short);
        sessions.schedules_changed();
    }
}

/// Validates sidecar integrity and state directory safety before mutating `schedules.json`.
pub(crate) fn preflight_schedule_change(home: &Path) -> Result<(), String> {
    AlongsideStore::load(home)?;
    check_state_dir(home)
}

/// Cleans up sidecar config and state after its parent schedule entry is removed.
/// Post-commit errors are logged without failing the already-committed schedule removal.
pub(crate) fn on_schedule_remove(home: &Path, id: &str) {
    let mut store = match AlongsideStore::load(home) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("schedule {id}: alongside routine cleanup failed: {e}");
            return;
        }
    };
    if let Err(e) = store.remove(id) {
        eprintln!("schedule {id}: alongside routine cleanup failed: {e}");
    }
}

/// Migrates sidecar config and state after a schedule entry is edited in place (`replace`).
/// Post-commit errors are logged without failing the already-committed schedule edit.
pub(crate) fn on_schedule_replace(home: &Path, old_id: &str, new_id: &str) {
    let mut store = match AlongsideStore::load(home) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("schedule {old_id}->{new_id}: alongside routine rebind failed: {e}");
            return;
        }
    };
    if let Err(e) = store.rebind(old_id, new_id) {
        eprintln!("schedule {old_id}->{new_id}: alongside routine rebind failed: {e}");
    }
}
