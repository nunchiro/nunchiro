use super::*;
use crate::{database, ledger::Ledger, pr_live};
use std::fs;

/// A home with the database and two tasks. `t1` is closed and links the pull request 7.
fn home(dir: &Path) -> (std::path::PathBuf, database::Running) {
    let home = fs::canonicalize(dir).unwrap();
    let ledger = Ledger::open(&home);
    for (title, at) in [("One", 1), ("Two", 2)] {
        ledger.make(&home, None, title, &[], false, at).unwrap();
    }
    let file = home.join("ledger.json");
    let mut all: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    all["tasks"][0]["links"] = json!([{"kind": "pr", "repo": "O/r", "number": 7}]);
    all["tasks"][0]["closed"] = json!({"how": "done", "at": 3});
    fs::write(&file, all.to_string()).unwrap();
    for half in ["prepare", "finish"] {
        database::move_home(&home, half).unwrap();
    }
    let running = database::start(&home).unwrap();
    (home, running)
}
fn rows(home: &Path, kind: &str, key: &str) -> Vec<Value> {
    open(home).unwrap().steps(kind, key).unwrap()
}
/// Gives the session to the task, or takes it away.
fn seat(home: &Path, session: Option<&str>) {
    let seat = |s| json!({"session": s, "name": "n", "role": "r", "writes": true, "at": 1});
    let seats = json!(session.map(seat).into_iter().collect::<Vec<_>>());
    let change = Ledger::open(home).change_task_with_wakes("t2", |t, _| {
        t.seats = serde_json::from_value(seats).unwrap();
        Ok(true)
    });
    change.unwrap();
}

#[test]
fn a_worker_is_noted_at_its_start_and_at_each_other_model() {
    let dir = tempfile::tempdir().unwrap();
    let (home, _running) = home(dir.path());
    let models = || {
        let all = rows(&home, "worker", "t2@2").into_iter();
        let all = all.filter(|w| w.get("model").is_some());
        let line = |w: Value| {
            format!(
                "{} {} {}",
                w["model"],
                w["permission"],
                w["mac"].is_string()
            )
        };
        all.map(line).collect::<Vec<_>>()
    };
    // It starts before the task has it, and the save that gives it the task says with what.
    started(&home, "s1", json!("ask"), (None, Some("high")));
    assert_eq!(models(), [""; 0]);
    seat(&home, Some("s1"));
    let start = "null \"ask\" true";
    assert_eq!(models(), [start]);

    // Another model in the middle is a row, and the same one again is none.
    for model in ["m1", "m1", "m2"] {
        ran(&home, "s1", model, Some("high"));
    }
    let (m1, m2) = ("\"m1\" null false", "\"m2\" null false");
    assert_eq!(models(), [start, m1, m2]);
    // A restart of the app: only the history knows the last one.
    books().clear();
    ran(&home, "s1", "m2", Some("high"));
    assert_eq!(models(), [start, m1, m2]);

    // A save that fails loses no step: it waits for the next look.
    let db = open(&home).unwrap();
    let failed = database::save::together(&db, (), || {
        ran(&home, "s1", "m3", None);
        Err::<(), _>("full".to_string())
    });
    assert!(failed.is_err());
    assert_eq!(models().len(), 3);
    retry(&home);
    retry(&home);
    assert_eq!(models()[3..], ["\"m3\" null false"]);

    // Its last answer can come after it left: nobody has it, so there is no row, and no error.
    seat(&home, None);
    ran(&home, "s1", "m4", None);
    assert_eq!(models().len(), 4);
}

/// An ACP agent gets its model after the start, in most cases before the task has it.
#[test]
fn what_an_agent_is_asked_for_after_its_start_is_in_its_row() {
    let dir = tempfile::tempdir().unwrap();
    let (home, _running) = home(dir.path());
    started(&home, "s1", json!("auto"), (None, None));
    wants(&home, "s1", (Some("m1"), Some("high")));
    seat(&home, Some("s1"));
    let all = rows(&home, "worker", "t2@2");
    let start = all.iter().filter(|w| w.get("permission").is_some());
    let start: Vec<_> = start
        .map(|w| [&w["model"], &w["effort"], &w["permission"]])
        .collect();
    assert_eq!(start, [[&json!("m1"), &json!("high"), &json!("auto")]]);
}

/// No window asked for a pull request yet: the start of the core alone says where a merge goes.
#[test]
fn a_merge_is_noted_once_for_each_task_that_links_it() {
    let dir = tempfile::tempdir().unwrap();
    let (home, _running) = home(dir.path());
    let merge =
        |repo: &str, number: u64| pr_live::merge_of(repo, number, [Some("main"), None, Some("T")]);
    let want =
        json!({"repo": "o/r", "number": 7, "base": "main", "merge_commit": null, "merged_at": "T"});
    // Closed already. Then the other list says it again, with other letters.
    pr_live::tell_merges(vec![merge("O/r", 7), merge("o/r", 8)]);
    pr_live::tell_merges(vec![merge("o/R", 7)]);
    assert_eq!(rows(&home, "merge", "t1@1"), [want]);
    assert_eq!(rows(&home, "merge", "t2@2"), [Value::Null; 0]);
    books().clear();
    pr_live::tell_merges(vec![merge("o/r", 7), merge("o/r", 8)]);
    assert_eq!(
        rows(&home, "merge", "t1@1").len(),
        1,
        "also after a restart"
    );

    // The link comes after the merge, goes, and comes again.
    for number in [Some(8), None, Some(8)] {
        let links = number.map(|n| json!({"kind": "pr", "repo": "O/r", "number": n}));
        let links = json!(links.into_iter().collect::<Vec<_>>());
        let change = Ledger::open(&home).change_task_with_wakes("t2", |t, _| {
            t.links = serde_json::from_value(links).unwrap();
            Ok(true)
        });
        change.unwrap();
        assert_eq!(rows(&home, "merge", "t2@2").len(), 1);
    }
}
