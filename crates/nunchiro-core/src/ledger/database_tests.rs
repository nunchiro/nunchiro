//! A home with the task database: its tasks are saved there and nowhere else.
use super::*;
use crate::database;
use serde_json::json;
use std::fs;

fn moved_in(home: &Path) -> std::sync::Arc<nunchiro_store::Store> {
    database::move_home(home, "prepare").unwrap();
    database::move_home(home, "finish").unwrap();
    database::start(home).unwrap();
    database::of(home).unwrap().unwrap()
}

/// The plan names a task that was made for its idea: with one of them alone the card points nowhere.
#[test]
fn an_idea_becomes_a_task_in_one_save_and_a_moved_project_keeps_both() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let road = |words: &[&str]| road::operate_in_test(&home, &home, words);
    road(&["stage", "add", "From the file"]);
    let files = || {
        let all = fs::read_dir(home.join("roads")).unwrap();
        let all = all.map(|f| fs::read(f.unwrap().path()).unwrap());
        all.collect::<std::collections::BTreeSet<_>>()
    };
    let old = files();
    let store = moved_in(&home);
    let plan = |place: &Path, previous| {
        let text = store.read().plan(place.to_str().unwrap(), previous);
        text.unwrap().map(|text| text.to_string())
    };
    let before = plan(&home, false).unwrap();
    road(&["idea", "add", "Build it"]);
    assert_eq!(plan(&home, true).unwrap(), before);

    let saves = store.read().saves;
    road(&["idea", "convert", "i1"]);
    assert_eq!(store.read().saves, saves + 1, "one save for both");
    let ledger = Ledger::open(&home);
    let task = ledger.list().unwrap().remove(0);
    assert_eq!(task.title, "Build it");
    let now = plan(&home, false).unwrap();
    assert!(now.contains(&road::card_key(&task)), "{now}");

    let packages = Packages::open(&home);
    packages
        .change(&task.id, |p| {
            package::keep_brief(p, "s1", "Worker", "Do it", 5)
        })
        .unwrap();
    assert_eq!(packages.get(&task.id).unwrap().briefs.len(), 1);
    assert!(!home.join("packages").exists());

    let new = home.join("moved");
    assert!(ledger.locate(&home, &new).unwrap());
    assert_eq!(ledger.list().unwrap()[0].place, new);
    assert_eq!((plan(&new, false), plan(&home, false)), (Some(now), None));
    assert!(ledger.locate(&new, &home).unwrap(), "and back");
    assert_eq!(ledger.list().unwrap()[0].place, home);
    assert_eq!(files(), old);
    drop(store);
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
    let store = moved_in(&home);
    let old = fs::read(home.join("ledger.json")).unwrap();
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

    let wanted = ["t2@2"].into();
    let (rows, bad) = archive::lookup(archive::snapshot(&home).unwrap(), &wanted).unwrap();
    assert_eq!((rows["t2@2"].title.as_str(), bad), ("Auto", 0));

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
