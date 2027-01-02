//! A home with the task database: its tasks are saved there and nowhere else.
use super::*;
use crate::database;
use serde_json::json;
use std::fs;

#[test]
fn the_words_of_the_user_and_of_a_review_are_kept_whole() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    database::move_home(&home, "prepare").unwrap();
    database::move_home(&home, "finish").unwrap();
    database::start(&home).unwrap();
    let store = database::of(&home).unwrap().unwrap();
    let long = format!("first\nsecond {}", "word ".repeat(300));
    let said = |change: &dyn Fn(&mut Task)| {
        let (before, mut said) = (store.read().n, vec![]);
        let done = ledger.change_task_with_wakes("t1", |t, _| {
            change(t);
            t.updated += 1;
            said.clone_from(&t.said);
            Ok(true)
        });
        assert!(done.unwrap().said.is_empty());
        // One row for the task and one for each text, in the same save.
        assert_eq!(store.read().n, before + 1 + said.len() as i64);
        let row = |w: &nunchiro_store::Words| {
            assert_eq!((w.text.as_str(), w.key.as_str()), (long.trim(), "t1@1"));
            format!("{} {} {}", w.part, w.who, w.heard)
        };
        said.iter().map(row).collect::<Vec<_>>()
    };
    let ask: Ask =
        serde_json::from_value(json!({"id": "ask-1", "text": long, "by": "s1", "at": 1})).unwrap();
    let review = |by: &str| Review {
        revision: "r".into(),
        pass: false,
        note: long.clone(),
        by: by.into(),
        name: "n".into(),
        at: 2,
        lead: false,
    };
    assert_eq!(
        said(&|t| card::save_answer(t, &ask, &long, 2, None)),
        ["question s1 false", "answer user true"]
    );
    assert_eq!(said(&|t| t.reviewed(&review("s2"))), ["changes s2 true"]);
    assert_eq!(said(&|t| t.user_told(3, "s1", &long)), ["told user true"]);
    assert_eq!(said(&|t| t.user_wrote(3, "note", " ")), [""; 0]);
    // A secret is masked, also when it stands on the line below its name.
    for raw in [
        "key sk-ant-api03-aaaaaaaaaaaaaaaaaaaaaaaa",
        "password:\nhunter2hunter2",
    ] {
        let mut task = ledger.list().unwrap().remove(0);
        task.user_wrote(1, "note", raw);
        let text = &task.said[0].text;
        assert!(
            !text.contains("aaaaaaaa") && !text.contains("hunter2"),
            "{text}"
        );
    }
    database::stop(&home);
}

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
