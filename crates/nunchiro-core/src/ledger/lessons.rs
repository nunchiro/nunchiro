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
use super::redact::sanitize_line;
use super::{Ledger, Lesson, Task, TaskAsk, View, Who, ops};
use crate::notes::{self, Note, Notes, Scope, Stored};
use crate::queue::{Decision, OwnerAsk};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

const BYTES_MAX: usize = 1 << 20;
const WAITING_MAX: usize = 200;
/// More than one entry takes in the file. The list is full when there is no such room left.
const ENTRY_ROOM: usize = 8 << 10;
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const WEEK_MAX: usize = 5;
const GONE: &str = "this lesson no longer waits";
const ANSWERED: &str = "this lesson was already answered";
const CHANGED: &str = "this lesson was changed since";
/// The merge card shows the newest two of its task.
const CARD_MAX: usize = 2;

/// Whether the seat had read outside content when it proposed. What the core cannot tell is `NotKnown`, never `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "LessonOutside"))]
#[serde(rename_all = "snake_case")]
pub enum Outside {
    None,
    Tool,
    Web,
    Mail,
    #[default]
    #[serde(other)]
    NotKnown,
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
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Item {
    /// Of the lesson.
    pub id: String,
    /// New each time the item is chosen, answered or undone. Every press names it, so a late or a second one does nothing.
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

/// Whether the next proposal is refused for want of room.
pub(super) fn full(waiting: &[Entry]) -> bool {
    let bytes = serde_json::to_vec(waiting).map_or(usize::MAX, |b| b.len());
    waiting.len() >= WAITING_MAX || bytes.saturating_add(ENTRY_ROOM) > BYTES_MAX
}

impl Stored {
    fn item(&mut self, id: &str) -> Option<&mut Item> {
        let mut items = self.weeks.iter_mut().flat_map(|w| &mut w.items);
        items.find(|i| i.id == id)
    }

    /// The note `id` was used again or edited: it is the user's own now, and no undo takes it away.
    pub(crate) fn used(&mut self, id: &str) {
        let answers = self.weeks.iter_mut().flat_map(|w| &mut w.items);
        let kept = answers.filter_map(|i| i.answer.as_mut()?.kept.as_mut());
        kept.filter(|k| k.note == id).for_each(|k| k.own = false);
    }

    /// Takes the lesson `id` from the list to answer it. `no`: what the window showed (a merge card shows none).
    fn take(&mut self, id: &str, no: Option<u32>) -> Result<Entry, String> {
        let item = self.item(id).map(|i| (i.no, i.answer.is_some()));
        if item.is_some_and(|(_, answered)| answered) {
            return Err(ANSWERED.into());
        }
        let at = self.waiting.iter().position(|e| e.id == id).ok_or(GONE)?;
        if no.is_some() && no != item.map(|(no, _)| no) {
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
                    a.dropped |= gone(&a.entry.task);
                    true
                }
                None => waiting.iter().any(|e| e.id == i.id),
            });
        }
    }

    /// A new week for each project where one is due and a lesson waits. Whether anything changed.
    fn new_weeks(&mut self, now: u64) -> bool {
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
            } else if w.items.iter().any(|i| i.answer.is_some()) {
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

/// A new proposal for an open task, and its id. The project is the task's as it is stored now, not as the caller saw it.
pub(super) fn add(home: &Path, mut entry: Entry) -> Result<String, String> {
    entry.lesson.text = sanitize_line(&entry.lesson.text, notes::TEXT_MAX);
    if entry.lesson.text.is_empty() {
        return Err("a lesson is a line or two".into());
    }
    entry.lesson.cites = entry.lesson.cites.as_deref().and_then(notes::inside);
    entry.evidence = entry
        .evidence
        .map(|e| sanitize_line(&e, notes::TEXT_MAX))
        .filter(|e| !e.is_empty());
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
        if s.waiting.iter().any(same) {
            return Err("this lesson already waits".into());
        }
        // An undo would make two of them.
        let mut answers = s.weeks.iter().flat_map(|w| &w.items);
        if answers.any(|i| i.answer.as_ref().is_some_and(|a| same(&a.entry))) {
            return Err("the user answered this lesson this week".into());
        }
        if full(&s.waiting) {
            return Err("the list of waiting lessons is full (200 lessons or 1 MB): this lesson was not stored, and no other was removed".into());
        }
        let id = format!("l{}", s.next);
        entry.id = id.clone();
        s.next += 1;
        s.waiting.push(entry);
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
    let nos: BTreeSet<u32> = nos.iter().copied().collect();
    let done = Notes::open(home).change(|s| {
        let shown = |w: &&mut Week| w.items.iter().map(|i| i.no).collect::<BTreeSet<_>>() == nos;
        let week = s.weeks.iter_mut().filter(|w| !w.items.is_empty());
        let week = week
            .into_iter()
            .find(shown)
            .ok_or("these lessons were changed since")?;
        if week.items.iter().any(|i| i.answer.is_none()) {
            return Err("a lesson still waits for its answer".into());
        }
        week.items.clear();
        week.closed = true;
        Ok(())
    });
    done.map(|(_, all)| all)
}

/// The core's regular pass, off the registry lock. The choice is tried on a copy first, so that the lock and the ledger
/// are used only when a week is due. A write that fails is tried again by the next pass.
pub(crate) fn weekly(home: &Path, now: u64) -> Result<(), String> {
    let notes = Notes::open(home);
    if !notes.read()?.new_weeks(now) {
        return Ok(());
    }
    let made = notes.change(|s| {
        s.new_weeks(now);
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

/// One lesson of a week, as the window shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct WeekLesson {
    pub id: String,
    /// Every press on it names this number.
    pub no: u32,
    pub state: WeekState,
    pub text: String,
    pub task: String,
    /// None: the ledger has the task no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub role: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    pub outside: Outside,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cites: Option<String>,
    /// The cited file is not in the project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    /// An undo takes the note away too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undo_removes_note: bool,
    /// Kept, and a brief can have the note now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_briefs: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum WeekState {
    Waits,
    Kept,
    /// Also when the note of a yes was removed since.
    NotKept,
}

/// Whether the project's folder answers. A disk that hangs costs one bounded wait, not the window's loop.
fn folder_is_there(project: &Path) -> bool {
    (0..5).any(|again| {
        // Another window looks at the same folder at this moment: that reads as offline too, and is over at once.
        std::thread::sleep(std::time::Duration::from_millis(again));
        use crate::tree::{FOLDER_CHECK_BOUND, FolderState, folder_state_within};
        let state = folder_state_within(project, FOLDER_CHECK_BOUND);
        !matches!(state, FolderState::Missing | FolderState::Offline)
    })
}

/// The week of each project that still shows something, from one reading of the file. It looks at the disk for the cited
/// files, so it is never called under the registry lock. A project whose folder is not there has none.
// ponytail: reads notes.json at each look of a window; keep it by mtime if that shows.
pub(crate) fn week_cards(home: &Path) -> Vec<Decision> {
    let Ok(s) = Notes::open(home).read() else {
        return vec![];
    };
    let there = |w: &&Week| !w.items.is_empty() && folder_is_there(&w.project);
    let weeks: Vec<&Week> = s.weeks.iter().filter(there).collect();
    if weeks.is_empty() {
        return vec![];
    }
    let tasks = Ledger::open(home).list().unwrap_or_default();
    let notes = notes::listed(s.notes.clone());
    let full = full(&s.waiting);
    let lesson = |i: &Item| {
        let kept = i.answer.as_ref().and_then(|a| a.kept.as_ref());
        let note = kept.and_then(|k| notes.iter().find(|l| l.note.id == k.note));
        let e = match &i.answer {
            Some(a) => &a.entry,
            None => s.waiting.iter().find(|e| e.id == i.id)?,
        };
        let gone = |file| e.project.join(file).symlink_metadata().is_err();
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
            title: tasks
                .iter()
                .find(|t| t.id == e.task)
                .map(|t| t.title.clone()),
            role: e.lesson.role.clone(),
            at: e.lesson.at,
            evidence: e.evidence.clone(),
            outside: e.outside,
            cites: e.lesson.cites.clone(),
            missing: e.lesson.cites.as_ref().is_some_and(gone),
            undo_removes_note: note.is_some() && kept.is_some_and(|k| k.own),
            in_briefs: note.is_some_and(|l| !l.missing),
        })
    };
    let card = |w: &Week| {
        let ask = OwnerAsk::Lessons {
            lessons: w.items.iter().filter_map(lesson).collect(),
            waiting: s.waiting.iter().filter(|e| e.project == w.project).count(),
            full,
            place: w.project.clone(),
        };
        let id = format!("lessons:{}", w.project.display());
        Decision::owner(id, "core", ask, w.made)
    };
    weeks.into_iter().map(card).collect()
}

/// Puts the weeks into the snapshot of this Mac's own window; a paired device gets none. One counts as waiting only while
/// a lesson in it has no answer.
pub(crate) fn show_weeks(
    home: &Path,
    device: &crate::queue::view::Device,
    snapshot: &mut crate::api::Reply,
) {
    if !device.mac {
        return;
    }
    let crate::api::Reply::Snapshot {
        owner_decisions,
        asks,
        ..
    } = snapshot
    else {
        return;
    };
    for card in week_cards(home) {
        let waits = |l: &WeekLesson| l.state == WeekState::Waits;
        if matches!(&card.owner, Some(OwnerAsk::Lessons { lessons, .. }) if lessons.iter().any(waits))
        {
            asks.push(crate::queue::view::view(&card, device));
        }
        owner_decisions.push(card);
    }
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
