//! Key steps that no request tells: with what a worker starts and runs, and the real merge of a linked pull request. Each
//! one is told here where the app sees it, and it waits here until a save has it. In a home with the old files nothing
//! of it runs.
use crate::machines::health::machine_id;
use nunchiro_store::Store;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

/// Kind, key and what is known.
pub(crate) type Step = (String, String, Value);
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
    super::of(home).ok().flatten()
}

/// An agent starts, also again after a stop. `asked`: the model and the effort of the start, if it named one.
pub(crate) fn started(
    home: &Path,
    session: &str,
    permission: Value,
    (model, effort): (Option<&str>, Option<&str>),
) {
    let Some(db) = open(home) else {
        return;
    };
    let run = json!({"session": session, "mac": machine_id(home), "permission": permission, "model": model, "effort": effort});
    let mut books = books();
    let book = books.entry(db.id().into()).or_default();
    let start = Some(run.clone());
    book.runs.insert(session.into(), Run { start, now: None });
    let tasks = seated(&db, session).into_iter();
    let steps = tasks.map(|key| ("worker".into(), key, run.clone()));
    book.waiting.extend(steps);
    save(&db, book);
}
/// The agent named the model that answers, each time that it does.
pub(crate) fn ran(home: &Path, session: &str, model: &str, effort: Option<&str>) {
    let Some(db) = open(home) else {
        return;
    };
    let run = json!({"session": session, "model": model, "effort": effort});
    let mut books = books();
    let book = books.entry(db.id().into()).or_default();
    let known = &mut book.runs.entry(session.into()).or_default().now;
    if known.as_ref() == Some(&run) {
        return;
    }
    let first = known.replace(run.clone()).is_none();
    for key in seated(&db, session) {
        // After a restart of the app only the history knows the last one.
        let all = db.steps("worker", &key).unwrap_or_default();
        let last = all.iter().rev();
        let mut last = last.filter(|s| s["session"] == session && s.get("model").is_some());
        let same = |s: &Value| s["model"] == run["model"] && s["effort"] == run["effort"];
        if !(first && last.next().is_some_and(same)) {
            book.waiting.push(("worker".into(), key, run.clone()));
        }
    }
    save(&db, book);
}
/// GitHub says that these pull requests are merged: `repo`, `number`, `base`, `merge_commit` and `merged_at`.
pub(crate) fn merged(home: &Path, merges: Vec<Value>) {
    if merges.is_empty() {
        return;
    }
    let Some(db) = open(home) else {
        return;
    };
    let mut books = books();
    let book = books.entry(db.id().into()).or_default();
    let mut new = BTreeMap::new();
    for mut merge in merges {
        let Some(of) = pull(&merge) else {
            continue;
        };
        if !book.merges.contains_key(&of) {
            merge["repo"] = json!(of.0);
            new.insert(of, merge);
        }
    }
    if new.is_empty() {
        return;
    }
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
            let Some(merge) = new.get(&of).filter(|_| !stands(&db, &key, &of)) else {
                continue;
            };
            let step = ("merge".into(), key.clone(), merge.clone());
            if !book.waiting.contains(&step) {
                book.waiting.push(step);
            }
        }
    }
    book.merges.extend(new);
    save(&db, book);
}
/// What did not reach the disk goes again.
pub(crate) fn retry(home: &Path) {
    let Some(db) = open(home) else {
        return;
    };
    if let Some(book) = books().get_mut(db.id()) {
        save(&db, book);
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

fn save(db: &Store, book: &mut Book) {
    if book.waiting.is_empty() || super::save::is_open(db) {
        return; // the next look saves it
    }
    let _by = super::save::rule("seen");
    match super::save::edit(db, |e| e.steps.extend(book.waiting.clone())) {
        Ok(()) => book.waiting.clear(),
        Err(e) => eprintln!("history of the tasks: {e}"),
    }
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
