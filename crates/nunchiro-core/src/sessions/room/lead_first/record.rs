//! The stored questions: saved before every effect, and compared with the rooms and the cards at a start.
use super::super::room_file;
use super::{answer, card_ids, line, moves, say, step, write, wrote};
use crate::api::{Request, SessionReq};
use crate::ledger::Ask;
use crate::queue::journal::Event;
use crate::queue::{self};
use crate::room::{Kind, Log, Message, Outcome};
use crate::sessions::Sessions;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const KEPT: usize = 256;
const FILE_MAX: usize = 900 * 1024;
/// Kept free by new questions, for the texts of answers.
const ANSWERS: usize = 128 * 1024;
const NOT_NOW: &str =
    "the questions for the Lead cannot be read or saved now: try again in a moment";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::sessions::room) enum Who {
    Lead,
    Owner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::sessions::room) enum At {
    New,
    Lead,
    Answering { who: Who, text: String },
    Moving { why: String },
    Owner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::sessions::room) struct Call {
    pub(super) id: String,
    pub(super) refused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::sessions::room) struct Assigned {
    /// `ask.id` is also the room thread's and the card's.
    pub(in crate::sessions::room) ask: Ask,
    pub(super) tool: bool,
    pub(super) calls: Vec<Call>,
    pub(super) hash: String,
    pub(in crate::sessions::room) lead: String,
    pub(in crate::sessions::room) task: Option<String>,
    pub(super) title: String,
    pub(super) parent: Option<String>,
    /// Sees a move away and back, which the task's id does not show.
    pub(super) moves: Option<u64>,
    pub(super) place: PathBuf,
    pub(super) room: PathBuf,
    pub(in crate::sessions::room) message: String,
    pub(in crate::sessions::room) delivered: Option<u64>,
    pub(in crate::sessions::room) at: At,
}

impl Assigned {
    pub(super) fn refused(&self) -> bool {
        self.calls.iter().all(|c| c.refused)
    }
    pub(super) fn events(&self) -> Vec<String> {
        self.calls.iter().map(|c| c.id.clone()).collect()
    }
}

pub(super) struct Held {
    pub(super) hook: Request,
    pub(super) file: Option<PathBuf>,
}

pub(in crate::sessions::room) type Events = Vec<(PathBuf, Event)>;

#[derive(Default)]
pub(in crate::sessions::room) struct State {
    pub(in crate::sessions::room) list: Vec<Assigned>,
    /// False: the file and the rooms were not compared, and nobody may answer.
    ready: bool,
    more: bool,
    pub(in crate::sessions::room) checked: Option<Instant>,
    pub(in crate::sessions::room) lines: BTreeMap<String, line::Line>,
    pub(super) written: BTreeSet<String>,
    pub(super) held: BTreeMap<String, Held>,
}

impl State {
    /// Keeps the events of known questions from the queue: `recover` decides them.
    pub(in crate::sessions::room) fn open(home: &Path, events: Events) -> (Self, Events) {
        let mut state = Self::default();
        let asks = |e: &Event| {
            let tool = e.payload["tool_name"].as_str().unwrap_or_default();
            e.event == "PreToolUse" && queue::QUESTION_TOOLS.contains(&tool)
        };
        if !events.iter().any(|(_, e)| asks(e)) {
            return (state, events);
        }
        let mut known = crate::room::asked_first_events(home);
        let stored = read(home).unwrap_or_default();
        known.extend(stored.iter().flat_map(Assigned::events));
        let mut rest = vec![];
        for (file, event) in events {
            if !asks(&event) || !known.contains(&event.event_id) {
                rest.push((file, event));
                continue;
            }
            let hook = Request::Session(SessionReq::Hook {
                id: event.session_id,
                event: event.event,
                payload: event.payload,
            });
            let file = Some(file);
            state.held.insert(event.event_id, Held { hook, file });
        }
        (state, rest)
    }
    pub(super) fn get(&self, id: &str) -> Option<&Assigned> {
        self.list.iter().find(|a| a.ask.id == id)
    }
    pub(super) fn idle(&self) -> bool {
        self.ready && !self.more && self.list.is_empty() && self.held.is_empty()
    }
    pub(super) fn reread(&mut self) {
        self.ready = false;
    }
}

enum Unread {
    Corrupt,
    Not(String),
}
impl From<Unread> for Vec<Assigned> {
    fn from(_: Unread) -> Self {
        vec![]
    }
}

fn read(home: &Path) -> Result<Vec<Assigned>, Unread> {
    use std::io::ErrorKind;
    match crate::store::read_regular(&room_file(home)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| Unread::Corrupt),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(e) if e.kind() == ErrorKind::InvalidData => Err(Unread::Corrupt),
        Err(e) => Err(Unread::Not(e.to_string())),
    }
}

/// After an error the file itself says which list counts.
pub(super) fn commit(
    s: &mut Sessions,
    edit: impl FnOnce(&mut Vec<Assigned>),
) -> Result<(), String> {
    commit_under(s, FILE_MAX, edit)
}
pub(super) fn add(s: &mut Sessions, a: Assigned) -> Result<(), String> {
    commit_under(s, FILE_MAX - ANSWERS, |list| list.push(a))
}
fn commit_under(
    s: &mut Sessions,
    max: usize,
    edit: impl FnOnce(&mut Vec<Assigned>),
) -> Result<(), String> {
    if !s.room.lead.ready {
        return Err(NOT_NOW.into());
    }
    let mut next = s.room.lead.list.clone();
    edit(&mut next);
    let bytes = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
    if next.len() > KEPT || bytes.len() > max {
        return Err("too many questions wait for an answer".into());
    }
    let path = room_file(&s.home);
    let saved = crate::store::private_dir(path.parent().unwrap_or(&s.home))
        .and_then(|()| write(&path, &bytes));
    if let Err(e) = saved {
        say(format!(
            "questions for the Lead: a save reported an error: {e}"
        ));
        match read(&s.home) {
            Ok(held) if held == next => {}
            Ok(held) if held == s.room.lead.list => return Err(NOT_NOW.into()),
            _ => {
                s.room.lead.ready = false;
                return Err(NOT_NOW.into());
            }
        }
    }
    let lead = &mut s.room.lead;
    lead.list = next;
    let State { list, lines, .. } = lead;
    lines.retain(|id, _| list.iter().any(|a| a.ask.id == *id));
    s.unsaved.store(true, std::sync::atomic::Ordering::SeqCst);
    wrote();
    Ok(())
}
pub(super) fn put(s: &mut Sessions, id: &str, at: At) -> Result<(), String> {
    commit(s, |list| {
        if let Some(a) = list.iter_mut().find(|a| a.ask.id == id) {
            a.at = at;
        }
    })
}

#[derive(Default)]
struct Found {
    ask: Option<(PathBuf, Message)>,
    moved: bool,
    withdrawn: bool,
    answered: Vec<(PathBuf, Message)>,
}
impl Found {
    fn ended(&self) -> bool {
        self.withdrawn || !self.answered.is_empty()
    }
}

pub(super) fn ready(s: &mut Sessions) -> bool {
    if s.room.lead.ready {
        return true;
    }
    let done = recover(s);
    s.room.lead.ready &= done.is_ok();
    if let Err(e) = done {
        say(format!(
            "questions for the Lead: nobody can answer them until they can be read: {e}"
        ));
    }
    s.room.lead.ready
}
pub(super) fn take_more(s: &mut Sessions) {
    if s.room.lead.more && s.room.lead.list.is_empty() {
        s.room.lead.ready = false;
    }
}

pub(super) fn rooms(s: &Sessions) -> BTreeSet<PathBuf> {
    let ids = s.entries.keys();
    ids.filter_map(|id| s.room_project(id)).collect()
}

fn recover(s: &mut Sessions) -> Result<(), String> {
    let stored = match read(&s.home) {
        Ok(list) => list,
        Err(Unread::Not(e)) => return Err(e),
        Err(Unread::Corrupt) => {
            let path = room_file(&s.home);
            let judged = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            crate::store::set_aside(&path, &judged, 1)?;
            vec![]
        }
    };
    let found = look(s, &stored)?;
    let cards = card_ids(s);
    let mut list = stored.clone();
    list.retain(|a| {
        let ended = found.get(&a.ask.id).is_some_and(Found::ended);
        !ended || matches!(a.at, At::Answering { .. })
    });
    for a in &mut list {
        let moved = found.get(&a.ask.id).is_some_and(|f| f.moved) || cards.contains(&a.ask.id);
        // The owner's own answer follows the move.
        let by_owner = matches!(
            &a.at,
            At::Answering {
                who: Who::Owner,
                ..
            }
        );
        if moved && !by_owner {
            a.at = At::Owner;
        }
    }
    let lost = found
        .iter()
        .filter(|(id, f)| !f.ended() && !list.iter().any(|a| a.ask.id == **id));
    let mut lost: Vec<_> = lost
        .filter_map(|(_, f)| f.ask.as_ref())
        .map(|(room, ask)| moves::orphan(s, room, ask))
        .collect();
    let free = KEPT.saturating_sub(list.len());
    s.room.lead.more = lost.len() > free;
    lost.truncate(free);
    list.extend(lost);
    s.room.lead.list = stored.clone();
    s.room.lead.ready = true;
    if list != stored {
        commit(s, |now| *now = list)?;
    }
    finish_ended(s, &found);
    decide_held(s, &found);
    let ids: Vec<String> = s.room.lead.list.iter().map(|a| a.ask.id.clone()).collect();
    for id in ids {
        line::restore(s, &id);
        step(s, &id);
    }
    Ok(())
}

fn look(s: &Sessions, stored: &[Assigned]) -> Result<BTreeMap<String, Found>, String> {
    let mine: BTreeSet<PathBuf> = stored.iter().map(|a| a.room.clone()).collect();
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    for room in rooms(s).union(&mine) {
        let messages = match Log::open(&s.home, room).find(Message::asked_first) {
            Ok(messages) => messages,
            Err(e) if mine.contains(room) => return Err(e),
            Err(e) => {
                say(format!("a room was not read for open questions: {e}"));
                continue;
            }
        };
        for m in messages {
            let f = found.entry(m.thread.clone()).or_default();
            match m.outcome() {
                Some(Outcome::Answered) => f.answered.push((room.clone(), m)),
                Some(Outcome::Moved) => f.moved = true,
                Some(Outcome::Withdrawn) => f.withdrawn = true,
                None if m.kind == Kind::Ask => f.ask = Some((room.clone(), m)),
                None => {}
            }
        }
    }
    Ok(found)
}

fn finish_ended(s: &mut Sessions, found: &BTreeMap<String, Found>) {
    for (id, f) in found.iter().filter(|(_, f)| f.ended()) {
        for (_, answered) in &f.answered {
            if let Err(e) = answer::hand_over(s, answered) {
                say(format!("an answer did not reach its worker's room: {e}"));
                s.room.lead.more = true;
            }
        }
        if s.room.lead.get(id).is_none() {
            moves::drop_card(s, id);
        }
    }
}

fn decide_held(s: &mut Sessions, found: &BTreeMap<String, Found>) {
    let events: Vec<String> = s.room.lead.held.keys().cloned().collect();
    for event in events {
        let mine = |a: &&Assigned| a.calls.iter().any(|c| c.id == event);
        match s.room.lead.list.iter().find(mine) {
            Some(a) if a.refused() => moves::release(s, &event, false),
            Some(_) => {}
            None => {
                let knows = |m: &Message| {
                    let note = m.question.as_ref();
                    note.is_some_and(|q| q.hooks.contains(&event))
                };
                let answered = found.values().flat_map(|f| &f.answered);
                let answered = answered.into_iter().any(|(_, m)| knows(m));
                moves::release(s, &event, !answered);
            }
        }
    }
}
