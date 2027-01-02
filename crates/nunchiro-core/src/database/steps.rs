//! Key steps that no request tells: what a worker really runs with, and the real merge of a linked pull request. The core
//! compares what it sees with the last row, so no start, switch or merge can go by without one.
use crate::{machines::health::machine_id, pr_live, sessions::Sessions};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

type Runs = Vec<(String, Value)>;
type Merges = BTreeMap<(String, u32), Value>;
/// What the last look compared. The same again needs no look at the tasks.
static LAST: Mutex<Option<(PathBuf, i64, Runs, Merges)>> = Mutex::new(None);

/// Every few seconds, never under the lock of the registry while it saves.
pub(crate) fn look(registry: &Mutex<Sessions>) {
    let Ok((home, runs)) = registry.lock().map(|s| (s.home().to_path_buf(), s.runs())) else {
        return;
    };
    if let Err(e) = note(&home, runs, pr_live::merges()) {
        eprintln!("history of the tasks: {e}");
    }
}

fn note(home: &Path, runs: Runs, merges: Merges) -> Result<(), String> {
    // A database that cannot be opened is said elsewhere.
    let Ok(Some(db)) = super::of(home) else {
        return Ok(());
    };
    let state = db.read();
    let now = Some((home.to_path_buf(), state.n, runs.clone(), merges.clone()));
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == now {
        return Ok(());
    }
    *last = now;
    drop(last);
    let mac = machine_id(home);
    let mut steps = vec![];
    for (_, record) in state.list("task") {
        let task: Value = serde_json::from_str(&record.body).map_err(|e| e.to_string())?;
        let (Some(id), Some(created)) = (task["id"].as_str(), task["created"].as_u64()) else {
            continue;
        };
        let key = format!("{id}@{created}");
        for link in task["links"].as_array().into_iter().flatten() {
            let (Some(repo), Some(number)) = (link["repo"].as_str(), link["number"].as_u64())
            else {
                continue;
            };
            let of = (repo.to_lowercase(), u32::try_from(number).unwrap_or(0));
            if let Some(merge) = merges.get(&of) {
                steps.push((
                    "merge",
                    key.clone(),
                    format!("{}#{number}", of.0),
                    merge.clone(),
                ));
            }
        }
        let seats = task["seats"].as_array().into_iter().flatten();
        for seat in seats.filter(|_| task["closed"].is_null()) {
            let run = runs
                .iter()
                .find(|(session, _)| seat["session"] == **session);
            let Some((session, run)) = run else {
                continue;
            };
            let mut run = run.clone();
            run["mac"] = json!(mac);
            // The permission is the one at the start of the work; a later one is a choice of the user in the window.
            if let Some(first) = state.last_noted("worker", &key, session)
                && !first["permission"].is_null()
            {
                run["permission"] = first["permission"].clone();
            }
            steps.push(("worker", key.clone(), session.clone(), run));
        }
    }
    steps.retain(|(kind, key, of, facts)| state.last_noted(kind, key, of).as_ref() != Some(facts));
    if steps.is_empty() {
        return Ok(());
    }
    super::save::save(&db, |tx| {
        let mut steps = steps.iter();
        steps.try_for_each(|(kind, key, of, facts)| tx.noted(kind, key, of, facts))
    })
}

#[cfg(test)]
#[path = "steps_tests.rs"]
mod tests;
