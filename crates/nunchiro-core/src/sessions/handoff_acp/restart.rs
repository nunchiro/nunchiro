//! The restarts that the user asks for on a session's card.
use crate::api::{AgentKind, PermissionChoice, Reply, Response, Session};
use crate::problems::{Fix, IN_WINDOW};
use crate::sessions::{
    Admission, Launch, Sessions, claude_modes, exit_proof, failover, next_switch, role_skills,
    start, wake,
};
use exit_proof::CloseHoldOutcome::{Failed, NoHold, RemovedUnsaved, Resolved};
use std::sync::Mutex;

/// V2-5b: a problem card's fix. The ended session starts again as it ran (its conversation resumed when there is one),
/// or once without Nunchiro hooks; a fresh start closes the old row once the new one runs (a resume replaces it).
/// Owner and window only; a running session is refused, so no screen text can restart a working one. Only
/// `RestartRunning` stops an agent, that of a Lead: what can refuse it by a rule comes before the stop. When the new agent
/// does not start then, the session has ended, is still the Lead, and the user can resume it.
pub(crate) fn problem_fix(
    registry: &Mutex<Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    id: &str,
    fix: Fix,
) -> Response {
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    if fix == Fix::TrustVersion {
        let home = lock()?.home().to_path_buf();
        crate::agent_canary::trust(&home);
        return Ok(Reply::Ack);
    }
    let running = fix == Fix::RestartRunning;
    let checked = || {
        let mut sessions = lock()?;
        if running {
            sessions.refresh()?;
            sessions.observe()?;
        }
        let launch = sessions.restart_launch(id, fix)?;
        Ok::<_, String>((sessions, launch))
    };
    let goes_on = |l: &Launch| {
        let start = &l.start;
        (
            start.resume.clone(),
            start.model.clone(),
            start.effort.clone(),
        )
    };
    let mut launch = checked()?.1;
    let asked = goes_on(&launch);
    launch.without_hooks = fix == Fix::StartWithoutHooks;
    let mut launch = launch.prepare()?;
    let mut _stopped = None; // the old agent's handles: dropped after the lock below, as in `close_off_lock`
    // Checked again under the lock that starts: the row may have been closed or restarted meanwhile.
    let (mut sessions, now) = checked()?;
    // After `/clear` the prepared start would go on with the conversation before it.
    if running && goes_on(&now) != asked {
        return Err("the session changed before the restart; try again".into());
    }
    let core_runs = || match stopping {
        Some(s) if s.load(std::sync::atomic::Ordering::SeqCst) => Err("core is stopping"),
        _ => Ok(()),
    };
    core_runs()?;
    if running {
        start::may_replace(&mut sessions, &launch, id)?;
        // The stop can take seconds, so it is outside the lock. Until it ends nothing takes the place of the Lead.
        let relock = || registry.lock().ok();
        sessions = match exit_proof::resolve_close_hold_off_lock(sessions, id, false, &relock) {
            NoHold(sessions) => sessions,
            Resolved(sessions, handles) => {
                _stopped = Some(handles);
                sessions
            }
            RemovedUnsaved(reply) | Failed(reply) => return reply,
        };
    }
    let prior = &sessions.entry(id)?.meta;
    let prior_placed_by = prior.placed_by.clone();
    let seat = prior.role_skills.clone();
    let worker = crate::machines::admission::is_worker_entry(prior, true);
    let mut session = match running {
        true => replaced(&mut sessions, id, &mut launch, core_runs()),
        false => wake::restarts(&mut sessions, id, &launch.id, |s| match worker {
            true => s.start_with_parent(&launch, Some(id)),
            false => launch.start_as(s, Some(id), Admission::Tab),
        }),
    }?;
    role_skills::follow(&mut sessions, seat, &session.id);
    if session.placed_by.is_none()
        && let Some(pb) = prior_placed_by
        && let Some(entry) = sessions.entries.get_mut(&session.id)
    {
        entry.meta.placed_by = Some(pb.clone());
        session.placed_by = Some(pb);
        if let Err(e) = sessions.save() {
            crate::digest::faults::record(
                &sessions.home,
                crate::digest::faults::Place::Sessions,
                format_args!("problem fix: placed_by not saved yet: {e}"),
            );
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

/// The Lead `id`, whose agent has stopped, goes on as `launch`, with what waited for it. When the core stops now
/// (`core_runs`), nothing starts.
fn replaced(
    sessions: &mut Sessions,
    id: &str,
    launch: &mut Launch,
    core_runs: Result<(), &str>,
) -> Result<Session, String> {
    // The start was prepared with the settings before a change. The user can have lowered the mode in it.
    if sessions.settings.features != launch.settings.features {
        launch.limit.cap = PermissionChoice::Ask;
    }
    let (launch, carried) = (&*launch, next_switch::take(sessions, id));
    let started = failover::stop_prior_seat(sessions, id, true).and_then(|()| {
        core_runs?;
        wake::restarts(sessions, id, &launch.id, |s| {
            claude_modes::refresh_seat_home(launch).and_then(|()| launch.replace(s, id))
        })
    });
    match &started {
        Ok(new) => next_switch::carry_over(sessions, id, &new.id, carried),
        Err(_) => next_switch::restore_canceled(sessions, id, carried),
    }
    if let Err(e) = sessions.save() {
        crate::digest::faults::record(
            &sessions.home,
            crate::digest::faults::Place::Sessions,
            format_args!("restart of {id}: what waited for it is not saved yet: {e}"),
        );
    }
    started
}

/// Refuses the restart of `id` while its agent runs, before anything is touched. It is for a Lead that goes on in a known
/// conversation, in a terminal of its own. The window closes and starts every other session. So it does for a bot, and for
/// a Codex in the Home folder: each preparation makes the Codex home of that one again.
pub(super) fn in_place(sessions: &Sessions, id: &str) -> Result<(), String> {
    let Some(entry) = sessions.entries.get(id) else {
        return Err(IN_WINDOW.into());
    };
    let (meta, a) = (&entry.meta, sessions.queue.attention(id));
    let talks = match meta.kind {
        AgentKind::Claude => a.completion_seq > 0,
        AgentKind::Codex => !meta.home_lock,
        _ => false,
    };
    let known = talks && meta.agent_session_id.is_some() && !meta.side_chat;
    let ledger = crate::ledger::Ledger::open(&sessions.home);
    if !known || meta.teammate.is_some() || meta.remote_worker || !ledger.leads(id)? {
        return Err(IN_WINDOW.into());
    }
    let stops = sessions.close_hold.handoff_stopping.contains(id);
    if !stops && !entry.agent_live() {
        return Err("agent is not running".into());
    }
    // A card that says that the session needs a restart does not wait for the end of the turn.
    let busy = a.working || a.waiting || !meta.send_queue.is_empty();
    if stops || (busy && crate::problems::kept(meta).is_none()) {
        return Err(format!("{id} is busy: not closed"));
    }
    Ok(())
}
