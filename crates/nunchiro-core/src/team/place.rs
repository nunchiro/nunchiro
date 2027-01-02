//! A teammate's project checks and former-seat handling: apart from team.rs for its size.

use super::handover::busy_chat;
use super::{Fresh, Opened, Opener, Team, Teammate};
use crate::api::{AgentKind, CanonicalMode, Session};
use crate::sessions::{Sessions, chat_in, elsewhere, normal_place};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// An open followed by a message can also have a project fixed by a precheck or goal.
pub(crate) enum Opening<'a> {
    Plain(Opener<'a>),
    Message(Opener<'a>, Option<&'a Path>),
    /// The window's own press, for a Lead with its `LeadPress`. Without a place it is as `Plain`.
    Pressed(Opener<'a>, Option<&'a Path>, Option<LeadPress>),
}

/// The user's own press that starts a Lead, with the mode picked for this start. Only the window's `TeamOpen`,
/// `TeamTurnover` and Resume make one: `Opener::Window` is also a message, a page's question or an answered card.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LeadPress(pub(crate) Option<CanonicalMode>);

/// What `fresh_lead` is asked to do. Without a press the new conversation starts in the setting.
pub(crate) struct FreshPress(pub(super) Fresh, pub(super) Option<LeadPress>);

impl From<Fresh> for FreshPress {
    fn from(how: Fresh) -> Self {
        Self(how, None)
    }
}

impl<'a> Opening<'a> {
    /// The window's Open; `anyway` is its "Start anyway".
    pub(super) fn window(anyway: bool, press: Option<LeadPress>) -> Self {
        let opener = match anyway {
            true => Opener::WindowAnyway,
            false => Opener::Window,
        };
        Self::Pressed(opener, None, press)
    }
    /// Who opens, the project that was checked, whether it is the open alone, and the press that starts a Lead.
    pub(super) fn parts(
        self,
        task: Option<&str>,
    ) -> (Opener<'a>, Option<&'a Path>, bool, Option<LeadPress>) {
        match self {
            Self::Plain(who) => (who, None, task.is_none(), None),
            Self::Message(who, place) => (who, place, false, None),
            Self::Pressed(who, place, press) => {
                (who, place, place.is_none() && task.is_none(), press)
            }
        }
    }
}

/// The press of the window's `TeamOpen` for the teammate `id`; None when it does not lead a project.
pub(super) fn lead_press(
    team: &Team,
    id: &str,
    picked: Option<CanonicalMode>,
) -> Result<Option<LeadPress>, String> {
    let all = team.list()?;
    let leads = all
        .iter()
        .any(|t| t.id == id && t.lead && t.project.is_some());
    if picked.is_some() && !leads {
        return Err(
            "permission_mode: only the Lead of a project takes a mode for its start".into(),
        );
    }
    Ok(leads.then_some(LeadPress(picked)))
}

pub(crate) const WINDOW_MESSAGE: Opening<'static> = Opening::Message(Opener::Window, None);

impl<'a> From<Opener<'a>> for Opening<'a> {
    fn from(opener: Opener<'a>) -> Self {
        Self::Plain(opener)
    }
}

pub(crate) const HELD_HERE: &str = "Run held for ";
pub(crate) fn held_here(place: &Path, other: &Path, why: &str) -> String {
    let here = crate::pressure::place_name(place);
    let there = crate::pressure::place_name(other);
    format!("{HELD_HERE}{here} (other folder: {there}). {why}")
}

pub(super) fn same_place(place: &Path, expected: Option<&Path>) -> Result<(), String> {
    if let Some(p) = expected
        && p != place
        && normal_place(p) != normal_place(place)
    {
        let from = crate::pressure::place_name(p);
        let to = crate::pressure::place_name(place);
        return Err(format!("The bot changed projects ({from} -> {to})."));
    }
    Ok(())
}

pub(super) fn check_opened(s: &Sessions, bot: &str, session: &Session) -> Result<(), String> {
    let here = Team::open(s.home()).seat(bot)?.1;
    if !chat_in(s, session, &here) {
        same_place(&here, Some(&session.project))?;
    }
    if s.seat_in(bot, &here).as_ref() != Some(&session.id) {
        return Err("the open chat changed".into());
    }
    Ok(())
}

pub(super) fn former(
    s: &mut Sessions,
    mate: &Teammate,
    opener: &Opener,
    plain: bool,
) -> Result<Option<Opened>, String> {
    let here = works_in(s.home(), mate);
    let Some(other) = elsewhere(s, &mate.id, &here).and_then(|place| s.seat_in(&mate.id, &place))
    else {
        return Ok(None);
    };
    let session = s.session_of(&other)?;
    not_taken(s, opener, &session, mate, s.seat_idle(&other), plain).unwrap_or(Ok(None))
}

pub(super) fn retire(s: &mut Sessions, mate: &Teammate, old: Option<&str>) -> Result<(), String> {
    if let Some(id) = old {
        return s.end_seat(id);
    }
    let here = works_in(s.home(), mate);
    let mut seen = BTreeSet::new();
    while let Some(place) = elsewhere(s, &mate.id, &here)
        && let Some(id) = s.seat_in(&mate.id, &place)
        && s.seat_idle(&id)
        && seen.insert(id.clone())
    {
        s.end_seat(&id)?;
    }
    Ok(())
}

/// Ticket 1002 lane 1 (Fable review R5): a seat the owner left open in "Full access, shell included" takes no work it
/// did not open itself: a brief read with nobody present never runs where the shell asks nothing. The schedule's row
/// shows this line.
fn shell_refuses(opener: &Opener, session: &Session, name: &str) -> Result<(), String> {
    if !matches!(
        opener,
        Opener::Window | Opener::WindowAnyway | Opener::Fresh(..) | Opener::Undo(..)
    ) && session.home_mode.as_deref() == Some("full-access-shell")
    {
        return Err(format!(
            "{} is open in Full access, shell included; the scheduled or lead task did not run (close the seat or pick another mode)",
            name
        ));
    }
    Ok(())
}

/// The folder in which a new seat of this teammate starts now.
fn works_in(home: &Path, mate: &Teammate) -> PathBuf {
    (mate.project.clone()).unwrap_or_else(|| Team::open(home).home())
}

/// What an open seat gives back that takes nothing of this open (`Ok(None)`: it ends once the new one runs, as a level
/// change replaces a seat); `None`: it takes it.
pub(super) fn not_taken(
    s: &Sessions,
    opener: &Opener,
    session: &Session,
    mate: &Teammate,
    idle: bool,
    plain: bool,
) -> Option<Result<Option<Opened>, String>> {
    let home = s.home();
    // Ticket 1002 lane 1 (Codex look, round 3): a Claude Home seat from before the lock (its record has no
    // `home_lock`, a reattached process) is never reused: the open starts a locked seat.
    if session.kind == AgentKind::Claude
        && !session.home_lock
        && crate::home_lock::in_home(home, &session.cwd)
    {
        return Some(Ok(None));
    }
    if let Err(e) = shell_refuses(opener, session, &mate.name) {
        return Some(Err(e));
    }
    // The bot got another project since this seat opened: an idle seat ends, and one at work goes on. The owner's press
    // brings no text, so it still shows that one.
    let here = works_in(home, mate);
    if chat_in(s, session, &here) {
        return None;
    }
    Some(match opener {
        _ if idle => Ok(None),
        Opener::Window | Opener::WindowAnyway if plain => Ok(Some(Opened {
            session: session.clone(),
            started: false,
            why: None,
        })),
        _ => busy_chat(&mate.name, &here, &session.project),
    })
}
