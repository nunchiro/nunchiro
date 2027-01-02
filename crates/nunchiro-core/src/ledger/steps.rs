//! Key steps that no request tells: with what a worker starts and runs, and the real merge of a linked pull request. Each
//! one is told here where the app sees it, and it waits here until a save has it. In a home with the old files nothing
//! of it runs.
use crate::{
    database::{
        self,
        save::{Step, edit, is_open, rule},
    },
    machines::health::machine_id,
};
use nunchiro_store::Store;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Default)]
struct Run {
    start: Option<Value>,
    /// The exact model and the effort, as the agent itself named them last.
    now: Option<Value>,
}
#[derive(Default)]
struct Book {
    /// By session, for a task that takes the session later.
    runs: BTreeMap<String, Run>,
    /// By repository in lower case and number, for a link that comes later.
    merges: BTreeMap<(String, u64), Value>,
    waiting: Vec<Step>,
}
/// By the id of the store.
static BOOKS: Mutex<BTreeMap<String, Book>> = Mutex::new(BTreeMap::new());
fn books() -> MutexGuard<'static, BTreeMap<String, Book>> {
    BOOKS.lock().unwrap_or_else(|e| e.into_inner())
}
/// A database that cannot be opened is said elsewhere.
fn open(home: &Path) -> Option<Arc<Store>> {
    database::of(home).ok().flatten()
}
/// `look` adds what it sees to the steps that wait, and a save takes them all. The lock of the tasks is held from the look
/// to the save, so that no task gets or loses an agent or a link between them.
fn tell(home: &Path, look: impl FnOnce(&Store, &mut Book)) {
    static ONE: Mutex<()> = Mutex::new(());
    let Some(db) = open(home) else {
        return;
    };
    let see = || {
        let mut books = books();
        let book = books.entry(db.id().into()).or_default();
        look(&db, book);
        book.waiting.clone()
    };
    if is_open(&db) {
        drop(see()); // the next look saves it
        return;
    }
    // Until the saved ones are taken out, no second look may save them again.
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (_by, mut n) = (rule("seen"), 0);
    let saved = super::together(home, || {
        let steps = see();
        n = steps.len();
        edit(&db, |e| e.steps.extend(steps))
    });
    match saved {
        Ok(()) => {
            let mut books = books();
            let book = books.entry(db.id().into()).or_default();
            book.waiting.drain(..n);
        }
        Err(e) => eprintln!("history of the tasks: {e}"),
    }
}

/// An agent starts, also again after a stop. `asked`: the model and the effort of the start, if it named one.
pub(crate) fn started(
    home: &Path,
    session: &str,
    permission: Value,
    (model, effort): (Option<&str>, Option<&str>),
) {
    tell(home, |db, book| {
        let run = json!({"session": session, "mac": machine_id(home), "permission": permission, "model": model, "effort": effort});
        let start = Some(run.clone());
        book.runs.insert(session.into(), Run { start, now: None });
        let tasks = seated(db, session).into_iter();
        let steps = tasks.map(|key| ("worker".into(), key, run.clone()));
        book.waiting.extend(steps);
    });
}
/// What the start of an ACP agent asks for comes after its start.
pub(crate) fn wants(home: &Path, session: &str, (model, effort): (Option<&str>, Option<&str>)) {
    if model.is_none() && effort.is_none() {
        return;
    }
    tell(home, |db, book| {
        let run = book
            .runs
            .get_mut(session)
            .and_then(|run| run.start.as_mut());
        let Some(run) = run else {
            return;
        };
        (run["model"], run["effort"]) = (json!(model), json!(effort));
        let run = run.clone();
        let tasks = seated(db, session).into_iter();
        let steps = tasks.map(|key| ("worker".into(), key, run.clone()));
        book.waiting.extend(steps);
    });
}
/// The agent named the model that answers, each time that it does.
pub(crate) fn ran(home: &Path, session: &str, model: &str, effort: Option<&str>) {
    let run = json!({"session": session, "model": model, "effort": effort});
    let known = |db: Arc<Store>| {
        let books = books();
        let known = books.get(db.id()).and_then(|book| book.runs.get(session));
        known.is_some_and(|known| known.now.as_ref() == Some(&run))
    };
    if open(home).is_none_or(known) {
        return;
    }
    tell(home, |db, book| {
        let known = &mut book.runs.entry(session.into()).or_default().now;
        let first = known.replace(run.clone()).is_none();
        for key in seated(db, session) {
            // After a restart of the app only the history knows the last one.
            let all = db.steps("worker", &key).unwrap_or_default();
            let last = all.iter().rev();
            let mut last = last.filter(|s| s["session"] == session && s.get("model").is_some());
            let same = |s: &Value| s["model"] == run["model"] && s["effort"] == run["effort"];
            if !(first && last.next().is_some_and(same)) {
                book.waiting.push(("worker".into(), key, run.clone()));
            }
        }
    });
}
/// GitHub says that these pull requests are merged: `repo`, `number`, `base`, `merge_commit` and `merged_at`.
pub(crate) fn merged(home: &Path, merges: Vec<Value>) {
    let Some(db) = open(home) else {
        return;
    };
    let mut new = BTreeMap::new();
    for mut merge in merges {
        let Some(of) = pull(&merge) else {
            continue;
        };
        let known = books()
            .get(db.id())
            .is_some_and(|book| book.merges.contains_key(&of));
        if !known {
            merge["repo"] = json!(of.0);
            new.insert(of, merge);
        }
    }
    if new.is_empty() {
        return;
    }
    tell(home, |db, book| {
        let state = db.read();
        for (_, record) in [state.list("task"), state.list("old_task")].concat() {
            let Some((key, task)) = task(&record.body) else {
                continue;
            };
            for of in task["links"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(pull)
            {
                let Some(merge) = new.get(&of).filter(|_| !stands(db, &key, &of)) else {
                    continue;
                };
                let step = ("merge".into(), key.clone(), merge.clone());
                if !book.waiting.contains(&step) {
                    book.waiting.push(step);
                }
            }
        }
        book.merges.extend(new);
    });
}
/// What did not reach the disk goes again.
pub(crate) fn retry(home: &Path) {
    let waits = |db: Arc<Store>| {
        books()
            .get(db.id())
            .is_some_and(|book| !book.waiting.is_empty())
    };
    if open(home).is_some_and(waits) {
        tell(home, |_, _| {});
    }
}
/// What is known of an agent that gets a task now. Part of the save that gives it.
pub(crate) fn known_run(db: &Store, session: &str) -> Vec<Value> {
    let books = books();
    let run = books.get(db.id()).and_then(|book| book.runs.get(session));
    let all = run.map(|run| [run.start.clone(), run.now.clone()]);
    all.into_iter().flatten().flatten().collect()
}
/// The merge of a pull request that is linked to the task `key` now.
pub(crate) fn known_merge(db: &Store, key: &str, repo: &str, number: u64) -> Option<Value> {
    let of = (repo.to_lowercase(), number);
    let merge = books().get(db.id())?.merges.get(&of)?.clone();
    (!stands(db, key, &of)).then_some(merge)
}

fn task(body: &str) -> Option<(String, Value)> {
    let task: Value = serde_json::from_str(body).ok()?;
    let key = format!("{}@{}", task["id"].as_str()?, task["created"].as_u64()?);
    Some((key, task))
}
/// The open tasks of a session, or the last closed one: its last words can come after the close.
fn seated(db: &Store, session: &str) -> Vec<String> {
    let state = db.read();
    let all = state.list("task").into_iter();
    let all = all.filter(|(_, r)| r.body.contains(session));
    let all = all.filter_map(|(_, r)| task(&r.body)).filter(|(_, t)| {
        let mut seats = t["seats"].as_array().into_iter().flatten();
        seats.any(|seat| seat["session"] == session)
    });
    let (open, closed): (Vec<_>, Vec<_>) = all.partition(|(_, t)| t["closed"].is_null());
    let last = closed.into_iter().next_back().filter(|_| open.is_empty());
    open.into_iter().chain(last).map(|(key, _)| key).collect()
}
fn pull(of: &Value) -> Option<(String, u64)> {
    Some((of["repo"].as_str()?.to_lowercase(), of["number"].as_u64()?))
}
fn stands(db: &Store, key: &str, of: &(String, u64)) -> bool {
    let all = db.steps("merge", key).unwrap_or_default();
    all.iter().any(|merge| pull(merge).as_ref() == Some(of))
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
