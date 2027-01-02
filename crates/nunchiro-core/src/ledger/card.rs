//! The words on a card: the goal, now and next that the Lead or the user writes, and the notes with the reasons of
//! choices. They take part in no decision of the core.
use super::item::Task;
use super::ops::{Ask as TaskAsk, TaskContext, Who};
use super::{ItemParams, View, item_ops, redact, review};
use crate::sessions::{Sessions, memory};
use crate::team::Source;
use serde::{Deserialize, Serialize};
use std::sync::MutexGuard;

/// The bytes of one line as the ledger's JSON holds it, about 200 Korean letters.
pub(super) const LINE_BYTES: usize = 640;
/// Ten ordinary notes and four user answers share the same per-entry text limit.
pub(super) const NOTE_BYTES: usize = 400;
pub(super) const NOTES_MAX: usize = 10;
const ANSWERS_MAX: usize = 4;

pub const ELSEWHERE: &str =
    "--goal, --now and --next go with task new and task wait (also settle, ask, assign and review)";

/// One text with who wrote it and when. The name and the role stay as they were then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct CardText {
    pub text: String,
    /// A session, or `user`.
    pub by: String,
    pub name: String,
    pub role: String,
    pub at: u64,
    /// What its writer had read from outside; a reader takes this mark over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<Source>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct CardLines {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<CardText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<CardText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<CardText>,
}

impl CardLines {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl CardText {
    pub(super) fn is_answer(&self) -> bool {
        self.by == "user" && self.role == "answer"
    }
}

pub(super) fn json_bytes(text: &str) -> usize {
    text.len() + text.matches(['"', '\\']).count()
}

/// Hidden characters go first, so that none of them splits a secret; then the mask; then the cut.
pub(super) fn clean(raw: &str, max: usize) -> String {
    let text = redact::sanitize_line(&review::masked(&redact::shown(raw)), max);
    fit(text, max)
}

fn fit(text: String, max: usize) -> String {
    if json_bytes(&text) <= max {
        return text;
    }
    let size = |c: char| c.len_utf8() + usize::from(matches!(c, '"' | '\\'));
    let mut left = max - '…'.len_utf8();
    let fits = |c: &char| {
        let fits = size(*c) <= left;
        left = left.saturating_sub(size(*c));
        fits
    };
    text.chars().take_while(fits).chain(['…']).collect()
}

/// The caller has matched the open question inside the same write that clears it and queues the wake.
pub(super) fn save_answer(
    task: &mut Task,
    ask: &super::Ask,
    (reply, choice): (&str, Option<&str>),
    at: u64,
    outside: Option<Source>,
) {
    task.user_answered(ask, (reply, choice), at, outside);
    if !ask.id.starts_with("ask-") || ask.by == "core" || ask.by.starts_with("policy:") {
        return;
    }
    const SEP: &str = " → ";
    // The question uses the remaining bytes and can never shorten the reply.
    const ROOM: usize = NOTE_BYTES - SEP.len();
    const ANSWER_BYTES: usize = ROOM - 40;
    let answer = fit(clean(reply, ANSWER_BYTES + 1), ANSWER_BYTES);
    if answer.is_empty() {
        return;
    }
    let question = fit(clean(&ask.text, ROOM + 1), ROOM - json_bytes(&answer));
    let notes = &mut task.notes;
    if notes.iter().filter(|n| n.is_answer()).count() >= ANSWERS_MAX
        && let Some(oldest) = notes.iter().position(CardText::is_answer)
    {
        notes.remove(oldest);
    }
    notes.push(CardText {
        text: format!("{question}{SEP}{answer}"),
        by: "user".into(),
        name: "user".into(),
        role: "answer".into(),
        at,
        outside: outside.filter(|s| *s != Source::Conversation),
    });
}

/// The lines that a request brings.
#[derive(Clone, Copy)]
pub(crate) struct Said<'a> {
    pub ctx: TaskContext<'a>,
    pub who: &'a Who,
    pub item: Option<&'a ItemParams>,
}

impl<'a> Said<'a> {
    /// Right before the ledger write. `None`: the request has no line.
    pub(super) fn hold(self) -> Result<Option<Pen<'a>>, String> {
        let lines = self.item.is_some_and(|i| i.has_lines());
        lines.then(|| self.pen()).transpose()
    }
    fn pen(self) -> Result<Pen<'a>, String> {
        let sessions = (self.ctx.registry.lock()).map_err(|_| "session registry unavailable")?;
        Ok(Pen {
            sessions,
            who: self.who,
            item: self.item,
        })
    }
}

/// Locks the registry before a ledger write when `item` carries any `--goal`/`--now`/`--next` line.
pub(super) fn hold_lines<'a>(
    lock: impl FnOnce() -> Result<MutexGuard<'a, Sessions>, String>,
    who: &'a Who,
    item: Option<&'a ItemParams>,
) -> Result<Option<Pen<'a>>, String> {
    #[cfg(test)]
    if let Some(change) = super::card_tests::BEFORE_PEN.take() {
        change();
    }
    let has = item.is_some_and(ItemParams::has_lines);
    if !has {
        return Ok(None);
    }
    Ok(Some(Pen {
        sessions: lock()?,
        who,
        item,
    }))
}

/// The registry stays locked from the check of the writer to the end of the write: no other session takes over the
/// lead in between. The order is the registry, then the ledger.
pub(super) struct Pen<'a> {
    sessions: MutexGuard<'a, Sessions>,
    who: &'a Who,
    item: Option<&'a ItemParams>,
}

impl Pen<'_> {
    fn may_write(&self, t: &Task, note: bool) -> Result<CardText, String> {
        may_write_locked(&self.sessions, self.who, t, note)
    }
}

/// The one rule for who writes on a card: the user, or the live session that leads the project now. A name is not
/// enough: a bot keeps its name when a new session takes over. A policy and a session of another Mac are neither.
/// Whoever has a seat on the task may add a note as well.
fn may_write_locked(
    sessions: &Sessions,
    who: &Who,
    t: &Task,
    note: bool,
) -> Result<CardText, String> {
    let mark = |by: &str, role: &str, at: u64| CardText {
        text: String::new(),
        by: by.into(),
        name: clean(&who.name, NOTE_BYTES),
        role: role.into(),
        at,
        outside: memory::passes_on(sessions, by).filter(|_| by != "user"),
    };
    let now = crate::queue::now_ms();
    let Some(id) = who.session.as_deref() else {
        return Ok(mark("user", "owner", now));
    };
    let here = !sessions.grants.remote.contains(id);
    let key = sessions.coordinator_key(&t.place);
    let lead = key.and_then(|key| sessions.legacy_role_seat(&key));
    if here && lead.as_deref() == Some(id) {
        return Ok(mark(id, "lead", now));
    }
    match t.seats.iter().find(|s| note && here && s.session == id) {
        Some(seat) => Ok(mark(id, &seat.role, now)),
        None if note => Err(format!(
            "only the user, the Lead of the project or a seat of task {} adds a note",
            t.id
        )),
        None => Err(
            "only the user or the Lead of the project now writes --goal, --now and --next".into(),
        ),
    }
}

/// Checks card-line write authority under a held registry lock.
pub(super) fn check_lines_writer(sessions: &Sessions, who: &Who, t: &Task) -> Result<(), String> {
    may_write_locked(sessions, who, t, false).map(|_| ())
}

/// A replay keeps the original lines but still requires permission to supply them.
pub(super) fn check_replay(pen: &Option<Pen<'_>>, t: &Task) -> Result<(), String> {
    if let Some(pen) = pen {
        check_lines_writer(&pen.sessions, pen.who, t)?;
    }
    Ok(())
}

/// Writes any `--goal`/`--now`/`--next` lines using an already-held registry lock; returns whether any line changed.
pub(super) fn write_lines_locked(
    sessions: &Sessions,
    who: &Who,
    item: Option<&ItemParams>,
    t: &mut Task,
) -> Result<bool, String> {
    let Some(item) = item.filter(|p| p.has_lines()) else {
        return Ok(false);
    };
    let mark = may_write_locked(sessions, who, t, false)?;
    let (mut changed, mut wrote) = (false, vec![]);
    let (ledger, key) = (super::Ledger::open(sessions.home()), t.history_key());
    for (part, line, said) in [
        ("goal", &mut t.lines.goal, &item.goal),
        ("now", &mut t.lines.now, &item.now),
        ("next", &mut t.lines.next, &item.next),
    ] {
        let Some(text) = said.as_deref().map(|s| clean(s, LINE_BYTES)) else {
            continue;
        };
        // The same words of the same writer keep their time.
        let same = line.as_ref().filter(|l| l.text == text && l.by == mark.by);
        let raw = said.as_deref().unwrap_or_default();
        let double = match same {
            Some(l) if mark.by == "user" => {
                ledger.said_before(&key, (part, None), (raw, &text), l.at)?
            }
            same => same.is_some(),
        };
        if !double {
            *line = (!text.is_empty()).then(|| CardText {
                text,
                ..mark.clone()
            });
            changed = true;
            wrote.push((part, raw));
        }
    }
    if mark.by == "user" {
        for (part, raw) in wrote {
            t.user_wrote(mark.at, part, raw);
        }
    }
    Ok(changed)
}

/// Writes the lines of the request into `t`, if it has any; the caller stores them with its own change, or neither.
pub(super) fn write_lines(pen: &Option<Pen<'_>>, t: &mut Task) -> Result<(), String> {
    let Some(pen) = pen.as_ref() else {
        return Ok(());
    };
    write_lines_locked(&pen.sessions, pen.who, pen.item, t).map(|_| ())
}

/// Nobody wrote on the card.
pub(super) fn blank(t: &Task) -> bool {
    t.lines.is_empty() && t.notes.is_empty()
}

/// The words of a reply mark the session that reads them, as a message does. A list prints no words, so it brings none;
/// words whose mark cannot be written do not go out either.
pub(super) fn read_by(home: &std::path::Path, reader: &str, list: bool, tasks: &mut [View]) {
    for t in tasks.iter_mut().map(|v| &mut v.task) {
        let lines = [&t.lines.goal, &t.lines.now, &t.lines.next];
        let texts = lines.into_iter().flatten().chain(&t.notes);
        let marked = match texts.filter_map(|w| w.outside).max() {
            Some(source) if !list => crate::team::mark_outside(home, reader, source)
                .inspect_err(|e| eprintln!("session {reader}: card read not marked: {e}"))
                .is_ok(),
            _ => !list,
        };
        if !marked {
            (t.lines, t.notes) = Default::default();
        }
    }
}

/// `task note`: one more reason on the card. No note changes or removes another.
pub(super) fn op_note(ctx: TaskContext<'_>, who: &Who, ask: &TaskAsk) -> crate::api::Response {
    let task = item_ops::resolve_item(ctx.ledger, who, &ask.id, true)?;
    let text = clean(&ask.text, NOTE_BYTES);
    if text.is_empty() {
        return Err(
            "a note needs its text: nunchiro task note <id> \"<what was chosen, and why>\"".into(),
        );
    }
    let pen = Said {
        ctx,
        who,
        item: None,
    }
    .pen()?;
    let updated = ctx.ledger.change_task_with_wakes(&task.id, |t, _| {
        if t.closed.is_some() {
            return Err(format!("task {} is closed", t.id));
        }
        let mark = pen.may_write(t, true)?;
        let ordinary = t.notes.iter().filter(|n| !n.is_answer());
        let same = ordinary.clone().find(|n| n.text == text && n.by == mark.by);
        if let Some(n) = same {
            let (key, raw) = (t.history_key(), (ask.text.as_str(), text.as_str()));
            let ledger = ctx.ledger;
            if mark.by != "user" || ledger.said_before(&key, ("note", None), raw, n.at)? {
                return Ok(false);
            }
        }
        if ordinary.count() >= NOTES_MAX {
            return Err(format!(
                "task {} has {NOTES_MAX} notes, which is the most, and a new note replaces none",
                t.id
            ));
        }
        t.updated = mark.at;
        t.bump_seq();
        if mark.by == "user" {
            t.user_wrote(mark.at, "note", &ask.text);
        }
        t.notes.push(CardText { text, ..mark });
        Ok(true)
    })?;
    drop(pen);
    item_ops::reply_task(ctx.registry, ctx.home, updated)
}

/// The ledger is too long: the words of the oldest closed task that has some go. False when none has.
pub(super) fn make_room(tasks: &mut [Task]) -> bool {
    let mut closed = tasks.iter_mut().filter(|t| t.closed.is_some());
    let Some(t) = closed.find(|t| !blank(t)) else {
        return false;
    };
    (t.lines, t.notes) = Default::default();
    true
}
