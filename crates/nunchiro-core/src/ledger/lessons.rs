//! The lessons that wait for the user: the list `waiting` of `notes.json`, beside the notes, and nowhere else. A lesson
//! waits if and only if it stands there. `task learn` adds one under a new id; the user's yes or the drop of its task
//! takes it away. Each of the three is one write of that file, under the lock of `Notes::change`.
//!
//! An older core wrote lessons on the task (`Task.learned`). They stay there as long as the ledger keeps the task, and
//! are kept from its merge card (`notes::serve`).
use super::redact::sanitize_line;
use super::{Ledger, Lesson, Task, TaskAsk, View, Who, ops};
use crate::notes::{self, Note, Notes, Scope};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const BYTES_MAX: usize = 1 << 20;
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
}

fn is_dropped(task: &Task) -> bool {
    task.closed.as_ref().is_some_and(|c| c.how == "dropped")
}

/// Under the notes lock, before each change: an entry goes when its task is stored as dropped. A ledger that cannot be
/// read tells nothing, so every entry stays.
pub(crate) fn leave_dropped(home: &Path, waiting: &mut Vec<Entry>) {
    if !waiting.is_empty()
        && let Ok(tasks) = Ledger::open(home).list()
    {
        let gone = |e: &Entry| tasks.iter().any(|t| t.id == e.task && is_dropped(t));
        waiting.retain(|e| !gone(e));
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
        let id = format!("l{}", s.next);
        entry.id = id.clone();
        s.next += 1;
        s.waiting.push(entry);
        let bytes = serde_json::to_vec(&s.waiting).map_err(|e| e.to_string())?;
        if s.waiting.len() > WAITING_MAX || bytes.len() > BYTES_MAX {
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
        outside,
    };
    add(ctx.home, entry)?;
    Ok(task)
}

/// The user's yes to the waiting lesson `id`, with their own words when they rewrote it: in one write it leaves the
/// list and its note is there. The notes as they were just written.
pub(crate) fn accept(
    home: &Path,
    id: &str,
    text: Option<&str>,
    scope: Scope,
    now: u64,
) -> Result<Vec<Note>, String> {
    let mut waits = false;
    let kept = Notes::open(home).change(|s| {
        let at = s.waiting.iter().position(|e| e.id == id);
        let at = at.ok_or("this lesson no longer waits")?;
        waits = true;
        let tasks = Ledger::open(home).list()?;
        let e = s.waiting.remove(at);
        let title = tasks.iter().find(|t| t.id == e.task).map(|t| &t.title);
        let source = match title {
            Some(title) => format!("{}, task {}: {title}", e.lesson.name, e.task),
            None => format!("{}, task {}", e.lesson.name, e.task),
        };
        let scope = match scope {
            // The project may have moved since the card was made.
            Scope::Project { area, .. } => Scope::Project {
                project: e.project,
                area,
            },
            scope => scope,
        };
        let text = text.unwrap_or(&e.lesson.text);
        s.keep(text, scope, &source, e.lesson.cites.as_deref(), now)
    });
    match kept {
        Ok((_, all)) => Ok(all),
        Err(e) if waits && !e.starts_with(notes::UNKNOWN) => {
            Err(format!("not kept, the lesson still waits: {e}"))
        }
        Err(e) => Err(e),
    }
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
        s.waiting
            .retain(|e| !tasks.contains(&e.task) || stands(&e.task));
        Ok(())
    });
    if let Err(e) = left {
        eprintln!("lessons of dropped tasks not removed: {e}");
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
