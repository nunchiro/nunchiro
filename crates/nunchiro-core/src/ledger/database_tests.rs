//! A home with the task database: its tasks are saved there and nowhere else.
use super::*;
use crate::database;
use serde_json::json;
use std::fs;

pub(super) fn moved_in(home: &Path) -> (std::sync::Arc<nunchiro_store::Store>, database::Running) {
    for half in ["prepare", "finish"] {
        database::move_home(home, half).unwrap();
    }
    let running = database::start(home).unwrap();
    (database::of(home).unwrap().unwrap(), running)
}

/// The plan names a task that was made for its idea: with one of them alone the card points nowhere.
#[test]
fn an_idea_becomes_a_task_in_one_save_and_a_moved_project_keeps_both() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let road = |words: &[&str]| road::operate_in_test(&home, &home, words);
    let ledger = Ledger::open(&home);
    // A plan file says only the hash of its project: the move knows the project by its task.
    ledger.make(&home, None, "Old", &[], false, 1).unwrap();
    road(&["stage", "add", "From the file"]);
    let files = || {
        let all = fs::read_dir(home.join("roads")).unwrap();
        let all = all.map(|f| fs::read(f.unwrap().path()).unwrap());
        all.collect::<std::collections::BTreeSet<_>>()
    };
    let old = files();
    let (store, _running) = moved_in(&home);
    let plan = |place: &Path, previous| {
        let text = store.read().plan(place.to_str().unwrap(), previous);
        text.unwrap().map(|text| text.to_string())
    };
    let before = plan(&home, false).unwrap();
    road(&["idea", "add", "Build it"]);
    assert_eq!(plan(&home, true).unwrap(), before);

    let saves = store.read().saves;
    let text = plan(&home, false).unwrap();
    let idea = text
        .split('"')
        .find(|id| id.starts_with('i') && id.len() > 9);
    road(&["idea", "convert", idea.unwrap()]);
    assert_eq!(store.read().saves, saves + 1, "one save for both");
    let task = ledger.list().unwrap().remove(1);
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

    // Only the plan before is there: no task is taken by a plan that is not known, and a look puts it back.
    let lost = |tx: &mut nunchiro_store::Tx<'_>| tx.set_plan(home.to_str().unwrap(), false, None);
    database::save::save(&store, lost).unwrap();
    assert!(road::not_now_keys(&home, &home).is_err());
    road(&["show"]);
    assert!(road::not_now_keys(&home, &home).is_ok());
    let now = plan(&home, false).unwrap();

    let new = home.join("moved");
    let back = ledger.locate(&home, &new).unwrap().unwrap();
    assert_eq!(ledger.list().unwrap()[0].place, new);
    assert_eq!((plan(&new, false), plan(&home, false)), (Some(now), None));
    back().unwrap();
    assert_eq!(ledger.list().unwrap()[0].place, home);
    assert_eq!(files(), old);
}

/// Somebody worked in the new folder before the project moved there.
#[test]
fn a_project_joins_the_records_of_its_new_folder_and_can_go_back() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let (old, new) = (home.join("old"), home.join("new"));
    let ledger = Ledger::open(&home);
    for (place, title) in [(&old, "Old"), (&new, "New")] {
        fs::create_dir(place).unwrap();
        ledger.make(place, None, title, &[], false, 1).unwrap();
    }
    let (store, _running) = moved_in(&home);
    let plan = |place: &Path| {
        let text = store.read().plan(place.to_str().unwrap(), false).unwrap();
        text.map(|text| text.to_string())
    };
    for (place, stage) in [(&old, "Of the old"), (&new, "Of the new")] {
        road::operate_in_test(&home, place, &["stage", "add", stage]);
    }
    let all = || {
        let tasks = ledger.list().unwrap().into_iter();
        let tasks: Vec<_> = tasks.map(|t| (t.title, t.place)).collect();
        (tasks, plan(&old), plan(&new))
    };
    let before = all();

    let saves = store.read().saves;
    let back = ledger.locate(&old, &new).unwrap().unwrap();
    assert_eq!(store.read().saves, saves + 1);
    let tasks = [
        ("Old".to_string(), new.clone()),
        ("New".into(), new.clone()),
    ];
    assert_eq!(all(), (tasks.into(), None, before.1.clone()));
    let kept = fs::read_dir(home.join("roads")).unwrap();
    let kept = kept.map(|f| fs::read_to_string(f.unwrap().path()).unwrap());
    assert!(kept.into_iter().any(|text| text.contains("Of the new")));
    back().unwrap();
    assert_eq!(all(), before);

    // A change after the move is not taken back.
    let back = ledger.locate(&old, &new).unwrap().unwrap();
    ledger.make(&new, None, "Later", &[], false, 2).unwrap();
    assert!(back().is_err());
    assert_eq!(all().0.len(), 3);
}

/// A finished task takes its card along in its own save, also when 200 newer closed tasks push it out of the list. One
/// whose work is still open keeps both.
#[test]
fn a_finished_task_takes_its_card_along() {
    let kept = CLOSED_KEPT as u64;
    for (newer, waits) in [(0, true), (kept, true), (kept, false)] {
        let dir = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        let ledger = Ledger::open(&home);
        ledger.make(&home, None, "Oldest", &[], false, 1).unwrap();
        let seat =
            json!({"session": "seat", "name": "W", "role": "builder", "writes": true, "at": 1});
        let fill = |s: &mut Stored| {
            s.tasks[0].seats = vec![serde_json::from_value(seat).unwrap()];
            for n in 2..newer + 2 {
                let mut task = s.tasks[0].clone();
                (task.id, task.created, task.seats) = (format!("t{n}"), n, vec![]);
                task.closed =
                    Some(serde_json::from_value(json!({"how": "done", "at": n})).unwrap());
                s.tasks.push(task);
            }
            s.next = newer as u32 + 2;
            Ok(((), true))
        };
        ledger.change(fill).unwrap();
        let card = crate::api::BoardReq::BoardPut {
            id: None,
            title: "Its card".into(),
            note: String::new(),
            session_id: None,
            column: None,
            work: None,
        };
        crate::board::handle(&home, &[], crate::api::Request::Board(card)).unwrap();
        let file = home.join("board.json");
        let mut board: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        board["manual"][0]["session_id"] = json!("seat");
        fs::write(&file, board.to_string()).unwrap();
        let (store, _running) = moved_in(&home);

        let close = |open_work: bool| {
            let saves = store.read().saves;
            let closed = json!({"how": "done", "at": 999, "open_work": open_work});
            let close = |s: &mut Stored| {
                let task = s.tasks.iter_mut().find(|t| t.id == "t1").unwrap();
                task.closed = Some(serde_json::from_value(closed).unwrap());
                Ok(((), true))
            };
            ledger.change(close).unwrap();
            assert_eq!(store.read().saves, saves + 1, "one save for both");
            let board = store.read().document("board.json").unwrap().unwrap();
            let mut columns = board["columns"].as_array().unwrap().iter();
            let done = columns.find(|c| c["states"].as_array().unwrap().contains(&json!("done")));
            let listed = ledger.list().unwrap().iter().any(|t| t.id == "t1");
            (listed, board["manual"][0]["column"] == done.unwrap()["id"])
        };
        if waits {
            assert_eq!(
                close(true),
                (true, false),
                "{newer}: it waits for its check"
            );
        }
        // While it waited, an older finished one left in its place.
        let listed = newer == 0 || waits;
        assert_eq!(close(false), (listed, true), "{newer} {waits}");
    }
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
    let (store, running) = moved_in(&home);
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

    assert_eq!(ledger.closed("t2").unwrap().unwrap().accept, accept);

    let wanted = ["t2@2"].into();
    let (rows, bad) = archive::lookup(archive::snapshot(&home).unwrap(), &wanted).unwrap();
    assert_eq!((rows["t2@2"].title.as_str(), bad), ("Auto", 0));

    // Another save counts since the tasks were read: these edits would take its changes back.
    let late = together(&home, || {
        ledger.make(&home, None, "Late", &[], false, 5)?;
        database::save::save(&store, |tx| {
            tx.keep_task(&json!({"id": "t9", "created": 9}))
        })
    });
    assert!(late.unwrap_err().contains("changed meanwhile"));
    assert_eq!(titles(&ledger), ["From the file", "New"]);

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
    drop((store, running));
    let _running = database::start(&home).unwrap();
    assert_eq!(
        titles(&ledger),
        ["From the file", "New"],
        "after a new start"
    );
}
