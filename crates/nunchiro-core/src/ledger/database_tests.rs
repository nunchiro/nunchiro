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
    road(&["idea", "convert", "i1"]);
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

#[test]
fn the_words_of_the_user_and_of_a_review_are_kept_whole() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    database::move_home(&home, "prepare").unwrap();
    database::move_home(&home, "finish").unwrap();
    let _running = database::start(&home).unwrap();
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
    drop((store, running));
    let _running = database::start(&home).unwrap();
    assert_eq!(
        titles(&ledger),
        ["From the file", "New"],
        "after a new start"
    );
}
