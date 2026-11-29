//! A lead's fresh conversation, its handover and Undo, a held teammate open, and waking goal runs: apart from
//! team.rs for its size.

use super::*;

/// A lead's held `team open`, kept to go by itself; the sentence it answers. The seat opens as the lead's worker with
/// its brief (the task with it), and the lead gets one line when it opens or does not.
pub(super) fn hold_lead_open(
    sessions: &mut crate::sessions::Sessions,
    caller: &crate::grants::Caller,
    mate: &Teammate,
    asked: Option<Level>,
    kind: AgentKind,
) -> String {
    let lead = sessions
        .session_of(&caller.id)
        .map(|s| s.label)
        .unwrap_or_default();
    let agent = format!("{} ({})", mate.name, crate::pressure::kind_name(kind));
    let project = mate
        .project
        .as_deref()
        .map(crate::pressure::place_name)
        .unwrap_or_else(|| "Home".into());
    let key = format!("lead:{}:{}", caller.id, mate.id);
    let (caller, id, name) = (caller.clone(), mate.id.clone(), mate.name.clone());
    let go: crate::pressure::Go = Box::new(move |registry, _, done| {
        use crate::pressure::Done;
        let result = match done {
            Done::Released | Done::Anyway => {
                open_seat(registry, &id, None, asked, Opener::Lead(&caller)).map(|o| o.session.id)
            }
            Done::Cancelled | Done::Dropped => Err(String::new()),
        };
        let line = crate::pressure::asker_line(&name, done, &result);
        if let Ok(mut sessions) = registry.lock()
            && let Err(e) = sessions.memory_line(&caller.id, line)
        {
            eprintln!("memory pressure: the waiting seat's line was not sent: {e}");
        }
        result
    });
    crate::pressure::hold(
        key,
        agent,
        project,
        crate::pressure::Asker::Session(lead),
        2,
        go,
    );
    crate::pressure::waiting_lead(&mate.name)
}

/// Ticket 1096: how a fresh Lead conversation treats a running old seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fresh {
    /// The old seat gets one handover prompt and is closed once that turn ends (never mid-turn).
    Handover,
    /// The owner's own click after a handover ran out of time: the old seat is closed now, even mid-turn.
    Close,
    /// Ticket 1130 B-L3 (owner 11-25, option A): one press on "New conversation", for any teammate. A running turn
    /// (or a question it waits at) is stopped at once, as `Close`; a Lead between turns hands over first, as
    /// `Handover`. A teammate that leads nothing has no handover: its seat is closed and the new one opens.
    /// Round 6: refused for a seat with no conversation id (its agent could not continue the conversation).
    Now,
}

/// Only a project's lead hands its unfinished work to its next conversation (workers and worktrees live in its
/// head). The Home lead's record is the core's own (task ledger, open loops, Outbox cards, its memory file), so its new
/// conversation starts clean: a handover turn there carried the last task's answers on and asked the owner to allow its
/// file write and room send (bot-task trial).
pub(super) fn hands_over(mate: &Teammate) -> bool {
    mate.lead && mate.project.is_some()
}

/// Ticket 1096: how long a running Lead has for its handover turn. The report is one file write and one room send
/// (well under a minute); five minutes also covers a turn that was already running when the prompt came. Longer would
/// leave the owner with no Lead and no answer.
pub(crate) const HANDOVER_WAIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);
pub(crate) const HANDOVER: &str = "The user is starting a fresh Lead conversation for this project; this conversation \
     is closed when this turn ends. Start no new work. In this turn only: write what is unfinished (open tasks, workers \
     still running, questions waiting for the user, decisions not yet recorded) into .scratch/lead/handoff.md, \
     then send the same summary to the room for the new Lead: `nunchiro agent send --thread lead-handover \"<summary>\"`.";
pub(super) const TAKEOVER: &str = "## You take over\n\
     You are a fresh Lead conversation that takes over from an earlier one. When .scratch/lead/handoff.md exists, \
     read it first and take over from it. The earlier Lead's last report, if it sent one, is in the room: \
     `nunchiro agent thread read lead-handover`.";
/// The leads with a fresh open on its way: a second press while the first waits would send a second handover prompt.
pub(super) static HANDING: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
/// Old seats that took a handover prompt the core could no longer withdraw when the time ran out (it was typed in): a
/// later press sends none again, and closes the seat once that turn ends (review round 1 of ticket 1096).
pub(super) static HANDED_OVER: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
/// The ends of the time-limit line; the window reads which one it got (web/src/lead/LeaderDialog.tsx `LATE`).
pub(crate) const LATE_WITHDRAWN: &str = "the handover message was withdrawn";
pub(crate) const LATE_HANDED: &str =
    "it already has the handover message and stops after its current turn";
/// Takes the lead off `HANDING` however its fresh open ends.
pub(super) struct Handing(pub(super) String);
impl Drop for Handing {
    fn drop(&mut self) {
        if let Ok(mut on) = HANDING.lock() {
            on.remove(&self.0);
        }
    }
}

/// Ticket 1096: a new conversation as the lead's seat. A live old seat hands over first (`Fresh::Handover`): it
/// gets one prompt, and is closed once that turn ends; the wait takes the registry lock only to look. Only then does
/// the new seat open, so there is never a second live seat for the same teammate. Past `wait` the old seat stays
/// open, nothing new starts, and the error says so (the window offers `Fresh::Close`).
pub(crate) fn fresh_lead(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    id: &str,
    how: Fresh,
    wait: std::time::Duration,
) -> Result<Opened, String> {
    if !HANDING
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?
        .insert(id.to_string())
    {
        return Err("a new conversation is already being opened".into());
    }
    let _one = Handing(id.to_string());
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    let home = lock()?.home().to_path_buf();
    let mate = Team::open(&home)
        .list()?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no teammate {id}"))?;
    if !mate.lead && how != Fresh::Now {
        return Err(format!("{} does not lead a place", mate.name));
    }
    let handed = |seat: &str, on: bool| {
        if let Ok(mut set) = HANDED_OVER.lock() {
            let _ = if on {
                set.insert(seat.to_string())
            } else {
                set.remove(seat)
            };
        }
    };
    // The new seat opens at the old one's level (a teammate's seat a task opened at Deep stays Deep; a lead keeps
    // its own, `open_seat`) and keeps the session that started the old one (a worker's Lead).
    let (old, how, level, parent) = {
        let mut sessions = lock()?;
        let old = sessions.seat_of(id);
        let asked = how;
        let how = match how {
            Fresh::Now
                if hands_over(&mate) && old.as_ref().is_some_and(|o| !sessions.seat_busy(o)) =>
            {
                Fresh::Handover
            }
            Fresh::Now => Fresh::Close,
            how => how,
        };
        let (level, parent) = match &old {
            Some(old) => {
                let seat = sessions.session_of(old)?;
                // Round 6: no one-press for a seat whose conversation could not be continued afterwards (an ACP
                // agent without `loadSession` keeps no conversation id, and an ended ACP run's chat is not kept
                // either): the press would lose it, with no Undo. Ticket 1096's own handover and close are as
                // they were.
                if asked == Fresh::Now && seat.agent_session_id.is_none() {
                    return Err("this agent cannot continue an old conversation, so a new one would lose this one".into());
                }
                (seat.level, seat.parent)
            }
            None => (sessions.last_seat_level(id), None),
        };
        // Round 2: the choice and the close in this one lock, and by `end_seat`. In two locks an agent that exited
        // in between was closed as an ended session, and its row left History ten seconds later.
        if how == Fresh::Close
            && let Some(old) = &old
        {
            sessions.end_seat(old)?;
            handed(old, false);
        }
        (old, how, level, parent)
    };
    let old_seat = old.clone();
    if let Some(old) = old {
        match how {
            Fresh::Close | Fresh::Now => {}
            Fresh::Handover => {
                // One handover prompt per old seat: one it already took is not sent again. A Home lead gets none (it
                // hands nothing over), but a busy one is still waited for, never closed mid-turn.
                let prompt = hands_over(&mate);
                if prompt && !HANDED_OVER.lock().is_ok_and(|set| set.contains(&old)) {
                    lock()?.prompt_as_user(&old, HANDOVER.into())?;
                }
                let until = std::time::Instant::now() + wait;
                loop {
                    {
                        let mut sessions = lock()?;
                        // Ended or closed meanwhile (its own exit, the owner's Close): nothing left to close.
                        if sessions.seat_of(id).as_deref() != Some(old.as_str()) {
                            handed(&old, false);
                            break;
                        }
                        if sessions.seat_idle(&old) {
                            sessions.end_seat(&old)?;
                            handed(&old, false);
                            break;
                        }
                    }
                    if std::time::Instant::now() >= until {
                        // A prompt still waiting in the queue is taken back, so a Lead left open is not told it is
                        // closed. One already typed in cannot be: it is remembered, and the line says what follows.
                        let withdrawn = {
                            let mut sessions = lock()?;
                            let queued = sessions
                                .session_of(&old)?
                                .send_queue
                                .iter()
                                .find(|q| q.content == HANDOVER && q.status == "queued")
                                .map(|q| q.id.clone());
                            queued.is_some_and(|send| {
                                sessions
                                    .handle(crate::api::Request::CancelSend {
                                        id: old.clone(),
                                        send,
                                    })
                                    .is_ok()
                            })
                        };
                        let withdrawn = withdrawn || !prompt;
                        handed(&old, !withdrawn);
                        return Err(format!(
                            "{} did not finish its turn within {} minutes, so it is still open and no new conversation started; {}",
                            mate.name,
                            wait.as_secs().div_ceil(60),
                            if withdrawn {
                                LATE_WITHDRAWN
                            } else {
                                LATE_HANDED
                            }
                        ));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
        }
    }
    let opened = open_seat(registry, id, None, level, Opener::Fresh(parent, None))?;
    // The new Lead reads the old one's handoff: it takes over the old seat's outside-read mark.
    if let Some(old) = old_seat
        && let Some(source) = lock()?.read_outside(&old)
        && let Err(e) = crate::team::mark_outside(&home, &opened.session.id, source)
    {
        eprintln!(
            "session {}: outside read not carried over: {e}",
            opened.session.id
        );
    }
    Ok(opened)
}

/// Ticket 1130 B-L3 round 4: the refusals of an Undo. Each one says that nothing was lost.
pub(super) const UNDO_STALE: &str = "this seat changed since the new conversation opened, so nothing was undone; both conversations are in History";
pub(super) fn undo_kept(e: String) -> String {
    format!("{e}; nothing was deleted, and both conversations are in History")
}

/// Ticket 1130 B-L3: Undo of "New conversation" (the window offers it for 10 seconds). `old`, an ended seat of this
/// teammate, is continued as its seat in place of `seat`, the one the new conversation opened.
/// Round 4, after three looks: an Undo never deletes a row and never waits. The new conversation is closed as any
/// seat and stays in History, also when nothing went into it. `open_seat` prepares the resume off the lock and then,
/// in one lock, checks that `seat` is still the teammate's seat, starts the old conversation and ends `seat`. An Undo
/// that cannot start changes nothing. An ACP agent loads the conversation after its start: a load that fails leaves a
/// failed run, with both conversations still in History (`Sessions::acp_loading`). Not while a handover waits.
pub(crate) fn undo_fresh(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    id: &str,
    old: &str,
    seat: &str,
) -> Result<Opened, String> {
    let unavailable = "session registry unavailable";
    if !HANDING.lock().map_err(|_| unavailable)?.insert(id.into()) {
        return Err("a new conversation is already being opened".into());
    }
    let _one = Handing(id.into());
    // Round 5: while this runs, the Closed-row bound leaves the old conversation's row alone (another close could
    // push it out between the steps below); once the resume started, an ACP one is held by `acp_loading`.
    struct Held<'a>(&'a std::sync::Mutex<crate::sessions::Sessions>, &'a str);
    impl Drop for Held<'_> {
        fn drop(&mut self) {
            if let Ok(mut sessions) = self.0.lock() {
                sessions.hold_row(self.1, false);
            }
        }
    }
    let level = {
        let mut sessions = registry.lock().map_err(|_| unavailable)?;
        let level = sessions.session_of(old)?.level;
        sessions.hold_row(old, true);
        level
    };
    let _held = Held(registry, old);
    open_seat(registry, id, None, level, Opener::Undo(old, seat))
}

/// Home view change 4: each goal the user sent reaches its lead: the seat is opened when it is not running (as the
/// window's Open, off the registry lock) and takes the goal as its next prompt. A seat that cannot open keeps the goal
/// in its room only, said in the core's log.
pub(crate) fn wake_goals(registry: &std::sync::Mutex<crate::sessions::Sessions>) {
    let wakes = match registry.lock() {
        Ok(mut sessions) => std::mem::take(&mut sessions.goal_wakes),
        Err(_) => return,
    };
    for (lead, prompt) in wakes {
        let sent = open_seat(registry, &lead, None, None, Opener::Window).and_then(|opened| {
            registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())?
                .prompt_as_user(&opened.session.id, prompt)
        });
        if let Err(e) = sent {
            eprintln!("goal for lead {lead} not delivered: {e}");
        }
    }
}
