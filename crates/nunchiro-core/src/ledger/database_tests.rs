//! A home with the task database: its tasks are saved there and nowhere else.
use super::*;
use crate::database;
use serde_json::json;
use std::fs;

#[test]
fn a_change_of_the_tasks_goes_into_the_database_and_not_into_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger
        .make(&home, None, "From the file", &[], false, 1)
        .unwrap();
    let accept = ["It works".to_string()];
    ledger.make(&home, None, "Auto", &accept, true, 2).unwrap();
    database::move_home(&home, "prepare").unwrap();
    database::move_home(&home, "finish").unwrap();
    database::start(&home).unwrap();
    let old = fs::read(home.join("ledger.json")).unwrap();
    let store = database::of(&home).unwrap().unwrap();
    let first = store.read();

    ledger.make(&home, None, "New", &[], false, 3).unwrap();
    // It leaves the list in the save that closes it.
    ledger.close("t2", "dropped", 4).unwrap();
    let titles = |ledger: &Ledger| -> Vec<String> {
        let all = ledger.list().unwrap().into_iter();
        all.map(|t| t.title).collect()
    };
    assert_eq!(titles(&ledger), ["From the file", "New"]);
    let left = store.read().old_tasks().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["closed"], json!({"how": "dropped", "at": 4}));
    assert_eq!(
        left[0]["accept"],
        json!(accept),
        "whole, not its words only"
    );

    // A change that the database refuses changes nothing, also in the next read.
    let before = store.read();
    let twice = ledger.change(|s| {
        s.tasks[1].id = s.tasks[0].id.clone();
        Ok(((), true))
    });
    assert!(twice.is_err());
    assert_eq!(store.read(), before);
    assert_eq!(titles(&ledger), ["From the file", "New"]);

    assert!(before.n > first.n);
    assert_eq!(fs::read(home.join("ledger.json")).unwrap(), old);
    assert!(!home.join("task-archive.jsonl").exists());
    drop(store);
    database::stop(&home);
    database::start(&home).unwrap();
    assert_eq!(
        titles(&ledger),
        ["From the file", "New"],
        "after a new start"
    );
    database::stop(&home);
}
