//! The lessons that wait for the user: the list `waiting` of `notes.json`, beside the notes, and nowhere else. A lesson
//! waits if and only if it stands there. `task learn` adds one under a new id; the user's yes or the drop of its task
//! takes it away. Each of the three is one write of that file, under the lock of `Notes::change`.
//!
//! Each week the core chooses up to five of a project (`weeks` in the same file), and the user answers them one by one in
//! the window. Until the week is closed or a new one is made, each answer can be undone. An item that has no answer is
//! only a pointer to its waiting lesson; one that has an answer holds the whole lesson.
//!
//! An older core wrote lessons on the task (`Task.learned`). They stay there as long as the ledger keeps the task, and
//! are kept from its merge card (`notes::serve`).
use super::redact::{REDACTED, redact_url, sanitize_line};
use super::{Ledger, Lesson, Task, TaskAsk, View, Who, ops};
use crate::notes::{self, Note, Notes, Scope, Stored};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const BYTES_MAX: usize = 1 << 20;
const WAITING_MAX: usize = 200;
/// More than one entry takes in the file. The list is full when there is no such room left.
const ENTRY_ROOM: usize = 8 << 10;
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const WEEK_MAX: usize = 5;
const PART_MAX: usize = 160;
const GONE: &str = "this lesson no longer waits";
const ANSWERED: &str = "this lesson was already answered";
const CHANGED: &str = "this lesson was changed since";
/// The merge card shows the newest two of its task.
const CARD_MAX: usize = 2;

/// Whether the seat had read outside content when it proposed. What the core cannot tell is `NotKnown`, never `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outside {
    None,
    Tool,
    Web,
    Mail,
    #[default]
    #[serde(other)]
    NotKnown,
}

/// The lesson for a user who does not know the code: words of the agent, plain text only. They come whole or not at all,
/// and go to no brief and no note.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Explain {
    /// `--happened`.
    pub happened: String,
    /// `--if-kept`.
    pub keep: String,
    /// `--if-not`.
    pub leave: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub id: String,
    pub project: PathBuf,
    pub task: String,
    /// The text, the seat's name and role, the cited file and the time.
    #[serde(flatten)]
    pub lesson: Lesson,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    /// None: the agent wrote none, and nobody makes one from the evidence.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "whole"
    )]
    pub explain: Option<Explain>,
    /// The session that proposed it: two of them can have the same name. It goes to no card and no list.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "or_none"
    )]
    pub session: Option<String>,
    #[serde(default)]
    pub outside: Outside,
    /// The number of its last choice for a week, higher for a later one. None: never shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Week {
    pub project: PathBuf,
    /// When it was chosen: the next one is due seven days later.
    pub made: u64,
    /// It has no items any more, and nothing of it can be undone.
    #[serde(default)]
    pub closed: bool,
    /// "Not now": no window shows it until the next one is chosen. Nothing in it is answered or cleared by that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Item {
    /// Of the lesson.
    pub id: String,
    /// New after every change of the item. Every press names it, so a late or a second one does nothing.
    pub no: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Answer {
    /// The lesson as it waited.
    pub entry: Entry,
    /// Its task was dropped since: an undo does not bring it back.
    #[serde(default)]
    pub dropped: bool,
    /// None: the user did not keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Kept>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub note: String,
    /// This yes made the note and nobody used it since: only then an undo takes it away.
    pub own: bool,
}

/// The number in an id (`l12`): the order in which the lessons came.
fn number(id: &str) -> u32 {
    id.get(1..).and_then(|n| n.parse().ok()).unwrap_or(u32::MAX)
}

fn bytes(waiting: &[Entry]) -> usize {
    serde_json::to_vec(waiting).map_or(usize::MAX, |b| b.len())
}

/// Whether the next proposal is refused for want of room.
pub(super) fn full(waiting: &[Entry]) -> bool {
    waiting.len() >= WAITING_MAX || bytes(waiting).saturating_add(ENTRY_ROOM) > BYTES_MAX
}

impl Stored {
    fn item(&mut self, id: &str) -> Option<&mut Item> {
        let mut items = self.weeks.iter_mut().flat_map(|w| &mut w.items);
        items.find(|i| i.id == id)
    }

    /// The week whose items have exactly these numbers, so a press on one that changed since finds none.
    fn shown_week(&mut self, nos: &[u32]) -> Result<&mut Week, String> {
        let nos: BTreeSet<u32> = nos.iter().copied().collect();
        let shown = |w: &&mut Week| w.items.iter().map(|i| i.no).collect::<BTreeSet<_>>() == nos;
        let mut weeks = self.weeks.iter_mut().filter(|w| !w.items.is_empty());
        weeks
            .find(shown)
            .ok_or_else(|| "these lessons were changed since".into())
    }

    /// The lesson of an item: as it was at the answer, or as it waits.
    fn lesson<'a>(&'a self, i: &'a Item) -> Option<&'a Entry> {
        match &i.answer {
            Some(a) => Some(&a.entry),
            None => self.waiting.iter().find(|e| e.id == i.id),
        }
    }

    /// The note `id` was used again or edited: it is the user's own now, and no undo takes it away.
    pub(crate) fn used(&mut self, id: &str) {
        for item in self.weeks.iter_mut().flat_map(|w| &mut w.items) {
            let kept = item.answer.as_mut().and_then(|a| a.kept.as_mut());
            if let Some(kept) = kept.filter(|k| k.own && k.note == id) {
                kept.own = false;
                item.no = self.next;
                self.next += 1;
            }
        }
    }

    /// Takes the lesson `id` from the list to answer it. `no`: what the window showed. A merge card shows none: its yes
    /// counts only while the item is as the week chose it, so while nobody answered it since.
    fn take(&mut self, id: &str, no: Option<u32>) -> Result<Entry, String> {
        let item = self.item(id).map(|i| (i.no, i.answer.is_some()));
        if item.is_some_and(|(_, answered)| answered) {
            return Err(ANSWERED.into());
        }
        let at = self.waiting.iter().position(|e| e.id == id).ok_or(GONE)?;
        let shown = match item {
            Some(_) => no.or(self.waiting[at].shown),
            None => no,
        };
        if shown != item.map(|(no, _)| no) {
            return Err(CHANGED.into());
        }
        Ok(self.waiting.remove(at))
    }

    /// Writes the answer into the week that shows the lesson, if one does.
    fn answer(&mut self, entry: Entry, kept: Option<Kept>) {
        let no = self.next;
        if let Some(item) = self.item(&entry.id) {
            item.no = no;
            item.answer = Some(Answer {
                entry,
                dropped: false,
                kept,
            });
            self.next += 1;
        }
    }

    /// The lessons of dropped tasks go. What the user answered stays, with a mark.
    fn take_dropped(&mut self, gone: impl Fn(&str) -> bool) {
        self.waiting.retain(|e| !gone(&e.task));
        let waiting = &self.waiting;
        for week in &mut self.weeks {
            week.items.retain_mut(|i| match &mut i.answer {
                Some(a) => {
                    if !a.dropped && gone(&a.entry.task) {
                        a.dropped = true;
                        i.no = self.next;
                        self.next += 1;
                    }
                    true
                }
                None => waiting.iter().any(|e| e.id == i.id),
            });
        }
    }

    /// A new week for each project where one is due, a lesson waits and the folder is `there`: answers of a project that
    /// is away can still be undone when it comes back. Whether anything changed.
    fn new_weeks(&mut self, now: u64, mut there: impl FnMut(&Path) -> bool) -> bool {
        let projects: BTreeSet<PathBuf> = self.waiting.iter().map(|e| e.project.clone()).collect();
        let mut changed = false;
        for project in projects {
            match self.weeks.iter_mut().find(|w| w.project == project) {
                // The clock was wrong.
                Some(w) if w.made > now => {
                    (w.made, changed) = (now, true);
                    continue;
                }
                Some(w) if now - w.made < WEEK_MS => continue,
                _ => {}
            }
            if !there(&project) {
                continue;
            }
            let here = self.waiting.iter_mut().filter(|e| e.project == project);
            let mut next: Vec<&mut Entry> = here.collect();
            next.sort_by_key(|e| (e.shown, number(&e.id))); // None, never shown, is the lowest
            let mut items = vec![];
            for e in next.into_iter().take(WEEK_MAX) {
                e.shown = Some(self.next);
                items.push(Item {
                    id: e.id.clone(),
                    no: self.next,
                    answer: None,
                });
                self.next += 1;
            }
            self.weeks.retain(|w| w.project != project);
            self.weeks.push(Week {
                project,
                made: now,
                closed: false,
                hidden: false,
                items,
            });
            changed = true;
        }
        changed
    }

    /// The weeks of a project that moves. Where the new folder has one already, the later one stays.
    pub(crate) fn move_weeks(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        let mut moved = false;
        for w in &mut self.weeks {
            let answers = w.items.iter_mut().filter_map(|i| i.answer.as_mut());
            for p in answers
                .map(|a| &mut a.entry.project)
                .chain([&mut w.project])
            {
                if let Some(next) = crate::tree::moved_path(p, from, to) {
                    (*p, moved) = (next, true);
                }
            }
        }
        if !moved {
            return Ok(());
        }
        let last = |w: &Week| (w.made, w.items.iter().map(|i| i.no).max());
        self.weeks.sort_by_key(|w| std::cmp::Reverse(last(w)));
        for w in std::mem::take(&mut self.weeks) {
            if self.weeks.iter().all(|k| k.project != w.project) {
                self.weeks.push(w);
            } else if !w.hidden && w.items.iter().any(|i| i.answer.is_some()) {
                // A hidden one gives way: no window shows it, so nobody could undo in it or close it.
                return Err("both folders have lessons of a week, and the older ones have answers that can still be undone: close them first".into());
            }
        }
        Ok(())
    }
}

fn is_dropped(task: &Task) -> bool {
    task.closed.as_ref().is_some_and(|c| c.how == "dropped")
}

/// Under the notes lock, before each change: an entry goes when its task is stored as dropped. A ledger that cannot be
/// read tells nothing, so every entry stays.
pub(crate) fn leave_dropped(home: &Path, s: &mut Stored) {
    if (!s.waiting.is_empty() || !s.weeks.is_empty())
        && let Ok(tasks) = Ledger::open(home).list()
    {
        s.take_dropped(|task| tasks.iter().any(|t| t.id == task && is_dropped(t)));
    }
}

/// At the start: what a crash or a refused write left of a drop.
pub(crate) fn sweep(home: &Path) -> Result<(), String> {
    Notes::open(home).change(|_| Ok(())).map(drop)
}

/// Whether a reader sees anything of it.
fn visible(said: &str) -> bool {
    said.chars()
        .any(|c| !c.is_whitespace() && crate::delivery::shown(c))
}

/// None for what is no `T`: one broken field in the file makes no other lesson unreadable.
fn or_none<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(
    stored: D,
) -> Result<Option<T>, D::Error> {
    let stored = serde_json::Value::deserialize(stored)?;
    Ok(serde_json::from_value(stored).ok())
}

/// Three parts that say something, or none.
fn whole<'de, D: serde::Deserializer<'de>>(stored: D) -> Result<Option<Explain>, D::Error> {
    let read: Option<Explain> = or_none(stored)?;
    Ok(read.filter(|e| [&e.happened, &e.keep, &e.leave].iter().all(|p| visible(p))))
}

/// `sanitize_line`, and no password in an address (`https://user:password@host`). Cut last: half a password would stay.
fn cleaned(said: &str, max: usize) -> String {
    let line = sanitize_line(said, usize::MAX);
    let word = |w: &str| match w.matches("://").count() {
        0 => w.to_string(),
        // Nobody can tell where a password ends between two addresses, so nothing of the word stays.
        n if n > 1 && w.contains('@') => REDACTED.to_string(),
        _ => redact_url(w),
    };
    let words: Vec<String> = line.split(' ').map(word).collect();
    words.join(" ").chars().take(max).collect()
}

/// The parts as they are stored. One that is too long is refused, not cut: half a sentence can say the opposite. The
/// limit counts what the agent wrote, so a masked secret makes no part too long.
fn explained(mut e: Explain, evidence: bool) -> Result<Explain, String> {
    let mut missing = if evidence { vec![] } else { vec!["--evidence"] };
    let parts = [&mut e.happened, &mut e.keep, &mut e.leave];
    let options = ["--happened", "--if-kept", "--if-not"];
    for (option, said) in options.into_iter().zip(parts) {
        ops::shown_as_stored([Some(&*said), None, None])?;
        if said.chars().count() > PART_MAX {
            return Err(format!("{option} is longer than {PART_MAX} characters"));
        }
        *said = cleaned(said, usize::MAX);
        if !visible(said) {
            missing.push(option);
        }
    }
    if missing.is_empty() {
        return Ok(e);
    }
    let missing = missing.join(", ");
    Err(format!("not stored: the explanation needs {missing} too"))
}

/// A new proposal for an open task, and its id. The project is the task's as it is stored now, not as the caller saw it.
/// The same words again, now with the parts, give them to the entry that waits: only from the session that proposed it,
/// once, and until the user has answered: an answered lesson waits no more. In a week it keeps its number, so a press on
/// the card as it was before still counts.
pub(super) fn add(home: &Path, mut entry: Entry) -> Result<String, String> {
    entry.lesson.text = sanitize_line(&entry.lesson.text, notes::TEXT_MAX);
    if entry.lesson.text.is_empty() {
        return Err("a lesson is a line or two".into());
    }
    entry.lesson.cites = entry.lesson.cites.as_deref().and_then(notes::inside);
    entry.evidence = entry
        .evidence
        .map(|e| cleaned(&e, notes::TEXT_MAX))
        .filter(|e| visible(e));
    if let Some(e) = entry.explain.take() {
        entry.explain = Some(explained(e, entry.evidence.is_some())?);
    }
    let notes = Notes::open(home);
    notes.waiting()?; // unreadable: refused with that reason, as nothing was written yet
    let added = notes.change(|s| {
        let tasks = Ledger::open(home).list()?;
        let task = tasks
            .into_iter()
            .find(|t| t.id == entry.task && t.closed.is_none())
            .ok_or_else(|| format!("no open task {}", entry.task))?;
        entry.project = task.place;
        let same = |e: &Entry| e.task == entry.task && e.lesson.text == entry.lesson.text;
        if let Some(old) = s.waiting.iter_mut().find(|e| same(e)) {
            let own = entry.session.is_some() && old.session == entry.session;
            if !own || old.explain.is_some() || entry.explain.is_none() {
                return Err("this lesson already waits".into());
            }
            old.explain = entry.explain;
            old.evidence = old.evidence.take().or(entry.evidence);
            // The seat may have read outside content since: the mark goes up, never down.
            if old.outside == Outside::None {
                old.outside = entry.outside;
            }
            return Ok(old.id.clone());
        }
        // An undo would make two of them.
        let mut answers = s.weeks.iter().flat_map(|w| &w.items);
        if answers.any(|i| i.answer.as_ref().is_some_and(|a| same(&a.entry))) {
            return Err("the user answered this lesson this week".into());
        }
        let is_full = full(&s.waiting);
        let id = format!("l{}", s.next);
        entry.id = id.clone();
        s.next += 1;
        s.waiting.push(entry);
        // The second look: not every field has a limit of its own.
        if is_full || bytes(&s.waiting) > BYTES_MAX {
            return Err("the list of waiting lessons is full (200 lessons or 1 MB): this lesson was not stored, and no other was removed".into());
        }
        Ok(id)
    });
    added.map(|(id, _)| id)
}

/// `task learn`: a lesson is proposed by who learned it, a seat of the task or its lead.
pub(super) fn propose(
    ctx: ops::TaskContext<'_>,
    who: &Who,
    task: Task,
    ask: &TaskAsk,
    now: u64,
) -> Result<Task, String> {
    // The merge card shows the lesson and its yes keeps it: no hidden characters.
    ops::shown_as_stored([Some(&ask.text), ask.cites.as_ref(), ask.why.as_ref()])?;
    let seat = who
        .session
        .as_ref()
        .and_then(|s| task.seats.iter().find(|x| x.session == *s));
    let (name, role) = match seat {
        // A seat started by `task staff` is already named by its role ("Builder · tax").
        Some(s) if s.name.to_lowercase().starts_with(&format!("{} ·", s.role)) => {
            (s.name.clone(), s.role.clone())
        }
        Some(s) => (
            format!("{} · {}", ops::cap(&s.role), s.name),
            s.role.clone(),
        ),
        None if who.decides && who.session.is_some() => {
            (format!("Lead · {}", who.name), "lead".to_string())
        }
        None if who.decides => ("the user".to_string(), "lead".to_string()),
        None => return Err("only a seat of the task or its lead proposes a lesson".into()),
    };
    let (family, outside) = match &who.session {
        Some(id) => {
            let sessions = ctx
                .registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())?;
            (
                sessions.seat_bot(id).map(|(_, family)| family),
                match crate::sessions::memory::outside_mark(&sessions, id) {
                    // A new Lead starts from the old one's handoff, and not every way to do that leaves a trace.
                    Outside::None if who.decides => Outside::NotKnown,
                    mark => mark,
                },
            )
        }
        None => (None, Outside::NotKnown),
    };
    let entry = Entry {
        id: String::new(),
        project: PathBuf::new(),
        task: task.id.clone(),
        lesson: Lesson {
            id: None,
            text: ask.text.clone(),
            name,
            role,
            cites: ask.cites.clone(),
            at: now,
        },
        family: family.or_else(|| seat.and_then(|s| s.family.clone())),
        evidence: ask.why.clone(),
        explain: ask.explain.as_deref().cloned(),
        session: who.session.clone(),
        outside,
        shown: None,
    };
    add(ctx.home, entry)?;
    Ok(task)
}

/// The user's yes to the waiting lesson `id`, with their own words when they rewrote it: in one write it leaves the
/// list and its note is there, and the week that shows it has the answer. `no`: its number there, None from a merge card.
/// The notes as they were just written.
pub(crate) fn accept(
    home: &Path,
    id: &str,
    no: Option<u32>,
    text: Option<&str>,
    scope: Scope,
    now: u64,
) -> Result<Vec<Note>, String> {
    let mut waits = false;
    let kept = Notes::open(home).change(|s| {
        waits = s.waiting.iter().any(|e| e.id == id);
        let e = s.take(id, no)?;
        let tasks = Ledger::open(home).list()?;
        let title = tasks.iter().find(|t| t.id == e.task).map(|t| &t.title);
        let source = match title {
            Some(title) => format!("{}, task {}: {title}", e.lesson.name, e.task),
            None => format!("{}, task {}", e.lesson.name, e.task),
        };
        let scope = match scope {
            // The project may have moved since the card was made.
            Scope::Project { area, .. } => Scope::Project {
                project: e.project.clone(),
                area,
            },
            scope => scope,
        };
        let text = text.unwrap_or(&e.lesson.text);
        let before = s.notes.len();
        let note = s.keep(text, scope, &source, e.lesson.cites.as_deref(), now)?;
        let own = s.notes.len() > before;
        s.answer(e, Some(Kept { note: note.id, own }));
        Ok(())
    });
    match kept {
        Ok((_, all)) => Ok(all),
        Err(e) if waits && !e.starts_with(notes::UNKNOWN) => {
            Err(format!("not kept, the lesson still waits: {e}"))
        }
        Err(e) => Err(e),
    }
}

/// The user's no to the lesson `id` of this week: it leaves the list, and no note is made.
pub(crate) fn decline(home: &Path, id: &str, no: u32) -> Result<Vec<Note>, String> {
    let done = Notes::open(home).change(|s| {
        let entry = s.take(id, Some(no))?;
        s.answer(entry, None);
        Ok(())
    });
    done.map(|(_, all)| all)
}

/// Takes the answer `no` back: the lesson waits again under its own id, also when the list is full. The note goes too
/// when this answer made it and nobody used it since.
pub(crate) fn undo(home: &Path, id: &str, no: u32) -> Result<Vec<Note>, String> {
    let done = Notes::open(home).change(|s| {
        let next = s.next;
        let item = s.item(id).filter(|i| i.no == no).ok_or(CHANGED)?;
        let answer = item.answer.take().ok_or(CHANGED)?;
        item.no = next;
        s.next += 1;
        if let Some(kept) = answer.kept.filter(|k| k.own) {
            s.notes.retain(|n| n.id != kept.note);
        }
        if answer.dropped {
            s.weeks
                .iter_mut()
                .for_each(|w| w.items.retain(|i| i.id != id));
            return Ok(());
        }
        // In its old place: the list is oldest first.
        let after = |e: &Entry| number(&e.id) > number(id);
        let at = s.waiting.iter().position(after);
        s.waiting
            .insert(at.unwrap_or(s.waiting.len()), answer.entry);
        Ok(())
    });
    done.map(|(_, all)| all)
}

/// Closes the week whose items have exactly these numbers, when each has its answer. No answer of it can be undone now.
pub(crate) fn close_week(home: &Path, nos: &[u32]) -> Result<Vec<Note>, String> {
    let done = Notes::open(home).change(|s| {
        let week = s.shown_week(nos)?;
        if week.items.iter().any(|i| i.answer.is_none()) {
            return Err("a lesson still waits for its answer".into());
        }
        week.items.clear();
        week.closed = true;
        Ok(())
    });
    done.map(|(_, all)| all)
}

/// "Not now" to the week whose items have exactly these numbers.
pub(crate) fn hide_week(home: &Path, nos: &[u32]) -> Result<Vec<Note>, String> {
    let done = Notes::open(home).change(|s| {
        s.shown_week(nos)?.hidden = true;
        Ok(())
    });
    done.map(|(_, all)| all)
}

/// The core's regular pass, off the registry lock. The choice is tried on a copy first, so that the lock and the ledger
/// are used only when a week is due, and `look` asks the disk about a folder that is due before any lock. A write that
/// fails is tried again by the next pass.
pub(crate) fn weekly(home: &Path, now: u64, look: impl Fn(&Path) -> bool) -> Result<(), String> {
    let notes = Notes::open(home);
    let mut there = BTreeSet::new();
    if !notes
        .read()?
        .new_weeks(now, |p| look(p) && there.insert(p.to_path_buf()))
    {
        return Ok(());
    }
    let made = notes.change(|s| {
        s.new_weeks(now, |p| there.contains(p));
        Ok(())
    });
    made.map(drop)
}

/// The open tasks that a ledger change dropped or took away unused. Asked before old closed tasks are cut, so one that
/// was merged and cut in the same change is not among them.
pub(super) fn dropped(before: &HashMap<String, Task>, after: &[Task]) -> Vec<String> {
    let stay: HashSet<&str> = after
        .iter()
        .filter(|t| !is_dropped(t))
        .map(|t| t.id.as_str())
        .collect();
    before
        .values()
        .filter(|t| t.closed.is_none() && !stay.contains(t.id.as_str()))
        .map(|t| t.id.clone())
        .collect()
}

/// A dropped task's lessons go with it, after the ledger's write. The drop stands when this fails; the next change of
/// the notes does it again while the task stands in the ledger as dropped. Known limit: when the notes cannot be
/// written, or the core stops, between the drop of a task that leaves the ledger and the write of notes.json, its
/// lesson stays waiting. A missing task tells nothing: one that was merged and cut keeps its lessons.
pub(super) fn drop_tasks(home: &Path, tasks: &[String]) {
    if tasks.is_empty() {
        return;
    }
    let left = Notes::open(home).change(|s| {
        // A drop can fail, or a failed move undo it: a task that stands there as anything but dropped keeps its lessons.
        let now = Ledger::open(home).list()?;
        let stands = |id: &str| now.iter().any(|t| t.id == id && !is_dropped(t));
        s.take_dropped(|task| tasks.iter().any(|t| t == task) && !stands(task));
        Ok(())
    });
    if let Err(e) = left {
        eprintln!("lessons of dropped tasks not removed: {e}");
    }
}

/// The week of one project, as this Mac's window shows it. It goes to the window beside its owner items and not as one of
/// them: an older window counts every owner item as waiting, also one that it cannot show, and leaves out a field that it
/// does not know.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct WeekCard {
    pub project: PathBuf,
    pub made: u64,
    pub lessons: Vec<WeekLesson>,
    /// How many wait in this project, those of the week too.
    pub waiting: usize,
    /// The list of all projects takes no proposal now.
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct WeekLesson {
    pub id: String,
    /// Every press on it names this number.
    pub no: u32,
    pub state: WeekState,
    pub text: String,
    pub task: String,
    /// None: the ledger has the task no more.
    pub title: Option<String>,
    pub role: String,
    /// The kind of agent that proposed it: `claude`, `codex`, `antigravity` or `other`. None: not known, or no agent.
    pub agent: Option<&'static str>,
    pub at: u64,
    pub evidence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explain: Option<Explain>,
    pub outside: Outside,
    pub cites: Option<String>,
    /// The cited file was not there at the last look, so no brief has the lesson.
    pub missing: bool,
    /// Kept, and an undo leaves the note: it was there before, or somebody used or edited it since.
    pub note_stays: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WeekState {
    Waits,
    Kept,
    /// Also when the note of a yes was removed since.
    NotKept,
}

/// What the last `look` said of each project: its cited files that are gone, or None when its folder is not there.
static SEEN: Mutex<BTreeMap<PathBuf, Option<BTreeSet<String>>>> = Mutex::new(BTreeMap::new());

fn seen() -> MutexGuard<'static, BTreeMap<PathBuf, Option<BTreeSet<String>>>> {
    SEEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks the disk about each project of a week and the files that its lessons cite. Only the core's regular pass calls it,
/// off every lock: a disk that hangs costs that pass one bounded wait.
pub(crate) fn look(home: &Path) {
    let Ok(s) = Notes::open(home).read() else {
        return;
    };
    for w in s.weeks.iter().filter(|w| !w.items.is_empty()) {
        let cited = w
            .items
            .iter()
            .filter_map(|i| s.lesson(i)?.lesson.cites.clone());
        let now = crate::tree::gone_within(&w.project, cited.collect());
        if seen().insert(w.project.clone(), now.clone()) != Some(now) {
            notes::moved(home);
        }
    }
}

/// The stored model family (`team::track::family`) in the few words that the window knows.
fn agent(family: Option<&str>) -> Option<&'static str> {
    match family? {
        "claude" => Some("claude"),
        "codex" => Some("codex"),
        "antigravity" => Some("antigravity"),
        "shell" => None,
        _ => Some("other"),
    }
}

/// The week of each project that still shows something, from one reading of the file and the last `look`.
pub(crate) fn week_cards(home: &Path) -> Vec<WeekCard> {
    let Ok(s) = Notes::open(home).read() else {
        return vec![];
    };
    if s.weeks.iter().all(|w| w.items.is_empty()) {
        return vec![];
    }
    let tasks = Ledger::open(home).list().unwrap_or_default();
    let (seen, full) = (seen(), full(&s.waiting));
    let shown = |i: &Item, gone: &BTreeSet<String>| {
        let e = s.lesson(i)?;
        let kept = i.answer.as_ref().and_then(|a| a.kept.as_ref());
        let note = kept.and_then(|k| s.notes.iter().find(|n| n.id == k.note));
        // Only a note of the project is left out of the briefs with its file.
        let here = note.is_none_or(|n| matches!(n.scope, Scope::Project { .. }));
        let title = tasks.iter().find(|t| t.id == e.task);
        Some(WeekLesson {
            id: i.id.clone(),
            no: i.no,
            state: match (&i.answer, note) {
                (None, _) => WeekState::Waits,
                (_, Some(_)) => WeekState::Kept,
                _ => WeekState::NotKept,
            },
            text: e.lesson.text.clone(),
            task: e.task.clone(),
            title: title.map(|t| t.title.clone()),
            role: e.lesson.role.clone(),
            agent: agent(e.family.as_deref()),
            at: e.lesson.at,
            evidence: e.evidence.clone(),
            explain: e.explain.clone(),
            outside: e.outside,
            cites: e.lesson.cites.clone(),
            missing: here && e.lesson.cites.as_ref().is_some_and(|f| gone.contains(f)),
            note_stays: note.is_some() && kept.is_some_and(|k| !k.own),
        })
    };
    let card = |w: &Week| {
        let gone = seen.get(&w.project)?.as_ref()?;
        let lessons: Vec<_> = w.items.iter().filter_map(|i| shown(i, gone)).collect();
        (!lessons.is_empty()).then(|| WeekCard {
            project: w.project.clone(),
            made: w.made,
            lessons,
            waiting: s.waiting.iter().filter(|e| e.project == w.project).count(),
            full,
        })
    };
    s.weeks
        .iter()
        .filter(|w| !w.hidden)
        .filter_map(card)
        .collect()
}

/// `week_cards` for the window's loop, which asks many times a second: read again when the notes moved, and every two
/// seconds for the titles in the ledger.
pub(crate) fn for_window(home: &Path) -> Vec<WeekCard> {
    latest(home, || week_cards(home))
}

/// Reads off the lock, so a slow disk holds only the window that asks. Two may read at once: the reading that began later
/// stays.
pub(super) fn latest(home: &Path, read: impl FnOnce() -> Vec<WeekCard>) -> Vec<WeekCard> {
    type Last = (PathBuf, (u64, Instant), Instant, Vec<WeekCard>);
    static LAST: Mutex<Option<Last>> = Mutex::new(None);
    let last = || LAST.lock().unwrap_or_else(|e| e.into_inner());
    let began = (notes::revision(home), Instant::now()); // a write during the reading is read again
    if let Some((of, at, when, cards)) = &*last()
        && (of.as_path(), at.0) == (home, began.0)
        && when.elapsed() < Duration::from_secs(2)
    {
        return cards.clone();
    }
    let cards = read();
    let mut last = last();
    if let Some((of, at, _, newer)) = &*last
        && of == home
        && *at > began
    {
        return newer.clone();
    }
    *last = Some((home.into(), began, Instant::now(), cards.clone()));
    cards
}

/// The waiting lessons of `task`, oldest first, each with the id that answers it.
fn of_task(waiting: &[Entry], task: &str) -> Vec<Lesson> {
    let own = waiting.iter().filter(|e| e.task == task);
    own.map(|e| Lesson {
        id: Some(e.id.clone()),
        ..e.lesson.clone()
    })
    .collect()
}

/// What the merge card of `task` shows of them now: none when the file cannot be read, so a merge never waits for it.
pub(crate) fn for_card(home: &Path, task: &str) -> Vec<Lesson> {
    let waiting = Notes::open(home).waiting().unwrap_or_default();
    let mut own = of_task(&waiting, task);
    own.split_off(own.len().saturating_sub(CARD_MAX))
}

/// Puts each task's waiting lessons where its readers look (`Task.learned`), after those that stand on the task.
pub(super) fn show(home: &Path, views: &mut [View]) {
    let waiting = Notes::open(home).waiting().unwrap_or_default();
    for v in views {
        v.task.learned.extend(of_task(&waiting, &v.task.id));
    }
}

/// `task lessons`: every waiting lesson of `place` (`None`: of every place), oldest first, then the ones that an older
/// core left on a task, one line per task.
pub(super) fn list(home: &Path, place: Option<&Path>) -> Result<String, String> {
    let _ = sweep(home);
    let here = |p: &Path| place.is_none_or(|place| place == p);
    let mut out = String::new();
    for e in Notes::open(home).waiting()? {
        if !here(&e.project) {
            continue;
        }
        let l = &e.lesson;
        let outside = serde_json::json!(e.outside);
        let outside = outside.as_str().unwrap_or_default().replace('_', " ");
        out += &format!(
            "{} [task {}, {}] {}\n  by {} · model family: {} · outside content: {outside}\n",
            e.id,
            e.task,
            crate::loops::today(l.at),
            l.text,
            l.name,
            e.family.as_deref().unwrap_or("not known"),
        );
        for (label, said) in [("evidence", &e.evidence), ("file", &l.cites)] {
            if let Some(said) = said {
                out += &format!("  {label}: {said}\n");
            }
        }
        if let Some(x) = &e.explain {
            out += &format!(
                "  what happened: {}\n  if kept: {}\n  if not kept: {}\n",
                x.happened, x.keep, x.leave
            );
        }
        if place.is_none() {
            out += &format!("  project: {}\n", e.project.display());
        }
    }
    for t in Ledger::open(home).list()? {
        if !t.learned.is_empty() && !is_dropped(&t) && here(&t.place) {
            let said: Vec<&str> = t.learned.iter().map(|l| l.text.as_str()).collect();
            out += &format!("[task {}, on the task] {}\n", t.id, said.join(" · "));
        }
    }
    if out.is_empty() {
        out = "No lessons wait.".into();
    }
    Ok(out.trim_end().to_string())
}
