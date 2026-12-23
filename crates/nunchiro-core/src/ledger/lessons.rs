//! The lessons that wait for the user, in `<home>/lessons-waiting.json` and nowhere else. `task learn` adds one; it
//! leaves when the user keeps it on the merge card or its task is dropped, never because the list is full.
//!
//! An older core wrote lessons on the task (`Task.learned`). `take_over` copies those here and never changes the
//! ledger, so an older core still reads them. The copy and its mark in `taken` are one write of one file, and the mark
//! outlives the entry, so a lesson that was kept or dropped does not come back.
use super::redact::sanitize_line;
use super::{Ledger, Lesson, Task, TaskAsk, View, Who, ops};
use crate::notes::{self, Note, Notes, Scope};
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) const FILE: &str = "lessons-waiting.json";
const FILE_MAX: u64 = 1 << 20;
const WAITING_MAX: usize = 200;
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
    /// The user said yes and the note may not be written yet. Such an entry no longer waits; `take_over` finishes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeping: Option<Keeping>,
    /// Fields of a later build, written back as they were read.
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

/// The note that the user's yes makes, with their own words when they rewrote the lesson.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Keeping {
    pub text: String,
    pub scope: Scope,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cites: Option<String>,
    pub at: u64,
}

impl Keeping {
    /// The same words in the same scope are one note, so doing this twice is safe.
    pub(super) fn note(&self, home: &Path) -> Result<(), String> {
        let cites = self.cites.as_deref();
        Notes::open(home)
            .keep(&self.text, self.scope.clone(), &self.source, cites, self.at)
            .map(drop)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Stored {
    version: u32,
    next: u64,
    entries: Vec<Entry>,
    /// `mark` of each lesson on a task that was dealt with.
    // ponytail: never pruned. Only an older core adds lessons to tasks, so it holds a few hundred at most.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    taken: BTreeSet<String>,
    /// As `Entry::more`, for what must outlive an entry.
    #[serde(flatten)]
    more: serde_json::Map<String, serde_json::Value>,
}

static CHANGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Stored {
    fn holds(&self, task: &str, text: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.task == task && e.lesson.text == text)
    }

    /// Adds `entry` under the next id, with its mark; `false` and nothing changed when the list is full.
    fn push(&mut self, mut entry: Entry, mark: Option<String>) -> bool {
        let before = self.clone();
        entry.id = format!("l{}", self.next);
        self.next += 1;
        self.entries.push(entry);
        self.taken.extend(mark);
        let fits = self.entries.len() <= WAITING_MAX
            && serde_json::to_vec_pretty(self).is_ok_and(|b| b.len() as u64 <= FILE_MAX);
        if !fits {
            *self = before;
        }
        fits
    }
}

fn mark(task: &str, text: &str) -> String {
    format!("{task}:{}", store::token_sha256(text))
}

fn is_dropped(task: &Task) -> bool {
    task.closed.as_ref().is_some_and(|c| c.how == "dropped")
}

/// Whether an older core kept this lesson of its own from this task's card: `notes::serve` names the seat and the task.
/// Never asked about an entry: the words of a note do not tell which proposal the user answered.
fn noted(notes: &[Note], task: &str, lesson: &Lesson) -> bool {
    let source = notes::line(&format!("{}, task {task}:", lesson.name));
    let text = notes::line(&lesson.text);
    notes
        .iter()
        .any(|n| n.text == text && n.source.starts_with(&source))
}

fn read(home: &Path) -> Result<Stored, String> {
    let left = |e: String| {
        format!("the list of waiting lessons cannot be read and is left as it is ({FILE}: {e})")
    };
    let bytes = match store::open_regular(&home.join(FILE))
        .and_then(|file| store::read_capped(file, FILE_MAX))
    {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Stored {
                version: 1,
                next: 1,
                entries: vec![],
                taken: BTreeSet::new(),
                more: Default::default(),
            });
        }
        Err(e) => return Err(left(e.to_string())),
    };
    // The version first: a newer file may have another shape.
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| left(e.to_string()))?;
    if value["version"] != 1 {
        return Err(left(format!(
            "version {}, this build reads 1",
            value["version"]
        )));
    }
    serde_json::from_value(value).map_err(|e| left(e.to_string()))
}

fn change<T>(home: &Path, f: impl FnOnce(&mut Stored) -> Result<T, String>) -> Result<T, String> {
    let _one = CHANGE
        .lock()
        .map_err(|_| "waiting lessons unavailable".to_string())?;
    let mut stored = read(home)?;
    let before = stored.clone();
    let out = f(&mut stored)?;
    if stored != before {
        let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        store::write_capped(&home.join(FILE), &bytes, FILE_MAX)?;
    }
    Ok(out)
}

/// Takes over what an older core left on tasks, and finishes a keep or a drop that a crash cut short.
pub(crate) fn take_over(home: &Path) -> Result<(), String> {
    // On its own and first: a notes.json that cannot be read must not leave a lesson neither kept nor waiting.
    change(home, |s| {
        s.entries.retain_mut(|e| match e.keeping.take() {
            Some(keeping) => keeping.note(home).is_err(),
            None => true,
        });
        Ok(())
    })?;
    change(home, |s| {
        let tasks = Ledger::open(home).list()?;
        let notes = Notes::open(home).all()?;
        let gone: HashSet<&str> = tasks
            .iter()
            .filter(|t| is_dropped(t))
            .map(|t| t.id.as_str())
            .collect();
        s.entries.retain(|e| !gone.contains(e.task.as_str()));
        for (task, old) in tasks
            .iter()
            .flat_map(|t| t.learned.iter().map(move |l| (t, l)))
        {
            let mark = mark(&task.id, &old.text);
            if s.taken.contains(&mark) {
                continue;
            }
            let text = sanitize_line(&old.text, notes::TEXT_MAX);
            if text.is_empty()
                || is_dropped(task)
                || noted(&notes, &task.id, old)
                || s.holds(&task.id, &text)
            {
                s.taken.insert(mark);
                continue;
            }
            let entry = Entry {
                id: String::new(),
                project: task.place.clone(),
                task: task.id.clone(),
                lesson: Lesson {
                    text,
                    ..old.clone()
                },
                family: None,
                evidence: None,
                outside: Outside::NotKnown,
                keeping: None,
                more: Default::default(),
            };
            if !s.push(entry, Some(mark)) {
                break; // the rest wait on their tasks until there is room
            }
        }
        Ok(())
    })
}

/// A new proposal for an open task. The same words for the same task are one lesson.
pub(super) fn add(home: &Path, mut entry: Entry) -> Result<(), String> {
    entry.lesson.text = sanitize_line(&entry.lesson.text, notes::TEXT_MAX);
    if entry.lesson.text.is_empty() {
        return Err("a lesson is a line or two".into());
    }
    entry.lesson.cites = entry.lesson.cites.as_deref().and_then(notes::inside);
    entry.evidence = entry
        .evidence
        .map(|e| sanitize_line(&e, notes::TEXT_MAX))
        .filter(|e| !e.is_empty());
    // An unreadable list is said by `change` below; an unreadable notes.json does not stop a proposal.
    let _ = take_over(home);
    change(home, |s| {
        let tasks = Ledger::open(home).list()?;
        if !tasks
            .iter()
            .any(|t| t.id == entry.task && t.closed.is_none())
        {
            return Err(format!("no open task {}", entry.task));
        }
        if s.holds(&entry.task, &entry.lesson.text) || s.push(entry, None) {
            return Ok(());
        }
        Err("the list of waiting lessons is full (200 lessons or 1 MB): this lesson was not stored, and no other was removed".into())
    })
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
        project: task.place.clone(),
        task: task.id.clone(),
        lesson: Lesson {
            text: ask.text.clone(),
            name,
            role,
            cites: ask.cites.clone(),
            at: now,
        },
        family: family.or_else(|| seat.and_then(|s| s.family.clone())),
        evidence: ask.why.clone(),
        outside,
        keeping: None,
        more: Default::default(),
    };
    add(ctx.home, entry)?;
    Ok(task)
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

/// A dropped task's lessons go with it. The drop stands when this fails; the next `take_over` does it again.
pub(super) fn drop_tasks(home: &Path, tasks: &[String]) {
    if tasks.is_empty() {
        return;
    }
    let left = change(home, |s| {
        s.entries.retain(|e| !tasks.contains(&e.task));
        Ok(())
    });
    if let Err(e) = left {
        eprintln!("lessons of dropped tasks not removed: {e}");
    }
}

/// Writes the user's yes on the entry, or takes it away again.
pub(super) fn set_keeping(home: &Path, id: &str, keeping: Option<Keeping>) -> Result<(), String> {
    change(home, |s| {
        if let Some(e) = s.entries.iter_mut().find(|e| e.id == id) {
            e.keeping = keeping;
        }
        Ok(())
    })
}

/// The entry that a card's lesson came from: the same proposal, its time and seat too, not only the same words.
fn id_of(home: &Path, task: &str, lesson: &Lesson) -> Result<Option<String>, String> {
    let entries = read(home)?.entries;
    let one = entries
        .into_iter()
        .find(|e| e.task == task && e.lesson == *lesson);
    Ok(one.map(|e| e.id))
}

/// The note is written: the entry it answers goes.
fn finish(home: &Path, task: &Task, text: &str, id: Option<String>) -> Result<(), String> {
    change(home, |s| {
        s.entries.retain(|e| Some(&e.id) != id.as_ref());
        if task.learned.iter().any(|l| l.text == text) {
            s.taken.insert(mark(&task.id, text));
        }
        Ok(())
    })
}

/// The user's yes to `lesson`, as the merge card of `task` showed it: written on the entry, then the note, then the
/// entry goes. A refused write does not stop the ones after it; the error says what is true then.
pub(crate) fn keep(
    home: &Path,
    task: &Task,
    lesson: &Lesson,
    keeping: Keeping,
) -> Result<(), String> {
    answer(home, task, lesson, keeping, |k| k.note(home))
}

/// `keep` with its middle step open, so a test can come between.
pub(super) fn answer(
    home: &Path,
    task: &Task,
    lesson: &Lesson,
    keeping: Keeping,
    note: impl FnOnce(&Keeping) -> Result<(), String>,
) -> Result<(), String> {
    // Cleaned as the note will be: this file holds no secret either.
    let keeping = Keeping {
        text: notes::line(&keeping.text),
        source: notes::line(&keeping.source),
        cites: keeping.cites.as_deref().and_then(notes::inside),
        ..keeping
    };
    let set = |id: &Option<String>, k| id.as_ref().map_or(Ok(()), |id| set_keeping(home, id, k));
    let id = id_of(home, &task.id, lesson);
    let marked = id
        .as_ref()
        .is_ok_and(|id| set(id, Some(keeping.clone())).is_ok());
    if let Err(why) = note(&keeping) {
        return match id {
            Ok(None) => Err(format!(
                "the note was not kept, and the lesson is no longer in the list: {why}"
            )),
            Ok(id) if marked && set(&id, None).is_err() => Err(format!(
                "the note was not kept yet and is tried again later; until then the lesson does not wait: {why}"
            )),
            _ => Err(format!(
                "the note was not kept and the lesson still waits: {why}"
            )),
        };
    }
    let done = id
        .or_else(|_| id_of(home, &task.id, lesson))
        .and_then(|id| finish(home, task, &lesson.text, id));
    match done {
        Err(e) if marked => Err(format!(
            "the note was kept and the lesson no longer waits, but its list was not written: {e}"
        )),
        Err(e) => Err(format!(
            "the note was kept, but the lesson still waits: {e}"
        )),
        Ok(()) => Ok(()),
    }
}

fn of_task(entries: &[Entry], task: &str) -> Vec<Lesson> {
    let own = entries
        .iter()
        .filter(|e| e.task == task && e.keeping.is_none());
    let mut own: Vec<Lesson> = own.map(|e| e.lesson.clone()).collect();
    own.sort_by_key(|l| l.at);
    own
}

/// What the merge card of `task` shows: none when the list cannot be read, so a merge never waits for this file.
pub(crate) fn for_card(home: &Path, task: &str) -> Vec<Lesson> {
    let mut own = read(home).map_or(vec![], |s| of_task(&s.entries, task));
    own.split_off(own.len().saturating_sub(CARD_MAX))
}

/// Puts each task's waiting lessons where its readers look (`Task.learned`), in place of what an older core left there.
pub(super) fn show(home: &Path, views: &mut [View]) {
    let entries = read(home).map_or(vec![], |s| s.entries);
    for v in views {
        v.task.learned = of_task(&entries, &v.task.id);
    }
}

/// `task lessons`: every waiting lesson of `place` (`None`: of every place), oldest first.
pub(super) fn list(home: &Path, place: Option<&Path>) -> Result<String, String> {
    let _ = take_over(home);
    let mut out = String::new();
    for e in read(home)?.entries {
        if e.keeping.is_some() || place.is_some_and(|p| p != e.project) {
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
    if out.is_empty() {
        out = "No lessons wait.".into();
    }
    Ok(out.trim_end().to_string())
}

/// Ticket 1040 (Locate): a moved project's lessons follow it.
pub(crate) fn locate(home: &Path, from: &Path, to: &Path) -> Result<(), String> {
    change(home, |s| {
        for e in &mut s.entries {
            if let Some(next) = crate::tree::moved_path(&e.project, from, to) {
                e.project = next;
            }
            if let Some(Scope::Project { project, .. }) = e.keeping.as_mut().map(|k| &mut k.scope)
                && let Some(next) = crate::tree::moved_path(project, from, to)
            {
                *project = next;
            }
        }
        Ok(())
    })
}
