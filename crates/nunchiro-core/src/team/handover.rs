//! A lead's fresh conversation, its handover and Undo, a held teammate open, and waking goal runs: apart from
//! team.rs for its size.

use super::place::{check_opened, same_place};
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
    let why = crate::pressure::Why::of(kind);
    let check = crate::agent_canary::seat_waits(kind).then_some(kind);
    let (caller, id, name) = (caller.clone(), mate.id.clone(), mate.name.clone());
    let go: crate::pressure::Go = Box::new(move |registry, _, done| {
        use crate::pressure::Done;
        let result = match done {
            Done::Released | Done::Anyway => {
                open_seat(registry, &id, None, asked, Opener::Lead(&caller)).map(|o| o.session.id)
            }
            Done::Cancelled | Done::Dropped => Err(String::new()),
        };
        let line = crate::pressure::asker_line(&name, done, &result, why);
        if let Ok(mut sessions) = registry.lock()
            && let Err(e) = sessions.memory_line(&caller.id, line)
        {
            eprintln!("memory pressure: the waiting seat's line was not sent: {e}");
        }
        result
    });
    crate::pressure::hold_check(
        key,
        agent,
        project,
        crate::pressure::Asker::Session(lead),
        2,
        check,
        go,
    );
    crate::pressure::waiting_lead(&mate.name, why)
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
/// Ticket 1191: the start of the late line for a Lead whose agent is stuck (`Sessions::seat_stuck`); the window reads it
/// as the time-limit line (lead/LeaderDialog.tsx `LATE`).
pub(crate) const STUCK: &str = "is stuck (its agent process makes no progress)";
/// The ends of the time-limit line; the window reads which one it got (lead/LeaderDialog.tsx `LATE`).
pub(crate) const LATE_WITHDRAWN: &str = "the handover message was withdrawn";
pub(crate) const LATE_HANDED: &str =
    "it already has the handover message and stops after its current turn";
/// The line a handover that ends without the new conversation returns: past `wait`, or at once for a `stuck` Lead.
pub(super) fn late_line(
    name: &str,
    wait: std::time::Duration,
    stuck: bool,
    withdrawn: bool,
) -> String {
    let why = if stuck {
        STUCK.to_string()
    } else {
        format!(
            "did not finish its turn within {} minutes",
            wait.as_secs().div_ceil(60)
        )
    };
    let end = if withdrawn {
        LATE_WITHDRAWN
    } else {
        LATE_HANDED
    };
    format!("{name} {why}, so it is still open and no new conversation started; {end}")
}
/// Takes the lead off `HANDING` however its fresh open ends.
pub(super) struct Handing(pub(super) String);
impl Drop for Handing {
    fn drop(&mut self) {
        if let Ok(mut on) = HANDING.lock() {
            on.remove(&self.0);
        }
    }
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

pub(super) fn handed(seat: &str, on: bool) {
    if let Ok(mut set) = HANDED_OVER.lock() {
        if on {
            set.insert(seat.to_string());
        } else {
            set.remove(seat);
        }
    }
}

pub(super) fn busy_chat<T>(name: &str, here: &Path, other: &Path) -> Result<T, String> {
    let refusal = Err(format!(
        "{} is still at work in another project; nothing started here (try again when that turn is over, or close that chat)",
        name
    ));
    refusal.map_err(|why| held_here(here, other, &why))
}

/// Checks that `project` still matches `checked`, treating a repository and its recorded worktrees as one place.
pub(super) fn check_checked_place(
    registry: &Registry,
    project: &Path,
    checked: Option<&Path>,
) -> Result<(), String> {
    if let Some(p) = checked {
        let s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        if base_place(&s, p) != base_place(&s, project) {
            same_place(project, checked)?;
        }
    }
    Ok(())
}

/// A turn or question blocks the prompt. Before ending a chat require the same
/// proof of idle as the open that follows, even for a newly attached terminal.
pub(crate) fn check_change(
    s: &Sessions,
    bot: &str,
    place: &Path,
    ending: bool,
) -> Result<(), String> {
    if let Some(other) = elsewhere(s, bot, place)
        && let Some(id) = s.seat_in(bot, &other)
        && (s.seat_busy(&id) || ending && !s.seat_idle(&id))
    {
        let (mate, _) = Team::open(s.home()).seat(bot)?;
        return busy_chat(&mate.name, place, &other);
    }
    Ok(())
}

pub(crate) fn send_to_bot(registry: &Registry, id: &str, text: String) -> Result<Opened, String> {
    let opened = open_seat(registry, id, None, None, WINDOW_MESSAGE)?;
    let mut s = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    check_opened(&s, id, &opened.session)?;
    s.prompt_and_steer(&opened.session.id, text, Steer::OwnerPrompt)?;
    Ok(opened)
}

pub(crate) struct Goal(pub Option<PathBuf>, pub String);

impl<T: Into<String>> From<T> for Goal {
    fn from(text: T) -> Self {
        Self(None, text.into())
    }
}
impl std::ops::Deref for Goal {
    type Target = str;
    fn deref(&self) -> &str {
        &self.1
    }
}

/// Home view change 4: each goal the user sent reaches its lead: the seat is opened when it is not running (as the
/// window's Open, off the registry lock) and takes the goal as its next prompt. A seat that cannot open keeps the goal
/// in its room only, said in the core's log.
pub(crate) fn wake_goals(registry: &std::sync::Mutex<crate::sessions::Sessions>) {
    let wakes = match registry.lock() {
        Ok(mut sessions) => std::mem::take(&mut sessions.goal_wakes),
        Err(_) => return,
    };
    for (lead, Goal(place, prompt)) in wakes {
        let sent = (|| -> Result<(), String> {
            let lock = || {
                registry
                    .lock()
                    .map_err(|_| "session registry unavailable".to_string())
            };
            let place = {
                let mut s = lock()?;
                match place {
                    Some(p) if s.seat_in(&lead, &p).as_ref() == Some(&lead) => {
                        return s.prompt_as_user(&lead, prompt).map(drop);
                    }
                    Some(p) => p,
                    None => Team::open(s.home()).seat(&lead)?.1,
                }
            };
            let message = Opening::Message(Opener::Window, Some(&place));
            let opened = open_seat(registry, &lead, None, None, message)?;
            let mut s = lock()?;
            check_opened(&s, &lead, &opened.session)?;
            s.prompt_as_user(&opened.session.id, prompt).map(drop)
        })();
        if let Err(e) = sent {
            eprintln!("goal for lead {lead} not delivered: {e}");
        }
    }
}
