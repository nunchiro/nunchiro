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
fn the_words_of_the_user_and_of_a_review_are_kept_whole() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    let (store, _running) = moved_in(&home);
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
        let (words, steps) = said::ready(said).unwrap();
        // One row for the task and one for each text and step, in the same save.
        let n = before + 1 + (words.len() + steps.len()) as i64;
        assert_eq!(store.read().n, n);
        let row = |w: &nunchiro_store::Words| {
            assert_eq!(store.has_words(w), Ok(true));
            let text = if w.text == long.trim() {
                "long"
            } else {
                &w.text
            };
            format!("{} {} {} {} {text}", w.part, w.who, w.heard, w.at)
        };
        words.iter().map(row).collect::<Vec<_>>()
    };
    let ask = json!({"id": "ask-1", "text": long, "by": "s1", "at": 1, "options": ["A", "B"]});
    let ask: Ask = serde_json::from_value(ask).unwrap();
    let review = Review {
        revision: "r".into(),
        pass: false,
        note: long.clone(),
        by: "s2".into(),
        name: "n".into(),
        at: 2,
        lead: false,
    };
    let answer = |reply| said(&|t| card::save_answer(t, &ask, reply, 2, None));
    let question = "question s1 false 1 long";
    assert_eq!(answer((&long, None)), [question, "answer user true 2 long"]);
    // The text of an option is of the agent. Of the user is only the choice.
    let option = ["option s1 false 1 B", "choice user true 2 chose option 2"];
    assert_eq!(
        answer(("B", Some("chose option 2"))),
        [question, option[0], option[1]]
    );
    let no = answer(("declined", Some("declined")));
    assert_eq!(no, [question, "choice user true 2 declined"]);
    let steps = store.steps("answer", "t1@1").unwrap();
    let want =
        json!({"ask": "ask-1", "by": "s1", "asked_at": 1, "at": 2, "answer": "chose option 2"});
    assert_eq!((steps.len(), &steps[1]), (3, &want));

    assert_eq!(said(&|t| t.reviewed(&review)), ["changes s2 true 2 long"]);
    assert_eq!(
        said(&|t| t.user_told(3, "s1", &long)),
        ["told user true 3 long"]
    );
    assert_eq!(said(&|t| t.user_wrote(3, "note", " ")), [""; 0]);

    // No merge was allowed before, so no field of the task shows the refusal.
    let no = crate::queue::Answer::DenyWith { text: long.clone() };
    ledger.merge_refused("t1", "abc", &no, 4).unwrap();
    let no = store.steps("merge refused", "t1@1").unwrap();
    assert_eq!((no.len(), &no[0]["revision"]), (1, &json!("abc")));

    // Too long is refused with a sentence, and nothing is saved.
    let n = store.read().n;
    let much = "a ".repeat(1 << 20);
    let refused = ledger.change_task_with_wakes("t1", |t, _| {
        t.user_wrote(5, "note", &much);
        Ok(true)
    });
    assert!(refused.unwrap_err().contains("put it into a file"));
    assert_eq!(store.read().n, n);
}

/// The name in a package can be anybody's. Only the request itself tells that the user wrote it.
#[test]
fn a_request_of_the_user_says_so_in_its_save() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    let (store, _running) = moved_in(&home);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let ask = json!({"op": "task", "operation": "package-background", "id": "t1", "text": "because", "project": home});
    ops::dispatch(&registry, None, serde_json::from_value(ask).unwrap()).unwrap();
    let words = nunchiro_store::Words {
        at: 0,
        who: "user".into(),
        session: None,
        whose: nunchiro_store::Whose::Owner,
        kind: "task".into(),
        key: "t1@1".into(),
        part: "background".into(),
        text: "because".into(),
        heard: true,
        outside: None,
    };
    assert_eq!(store.has_words(&words), Ok(true));
}

/// The card shortens both to the same text.
#[test]
fn two_long_texts_with_the_same_start_are_two() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    let seats = json!([{"session": "s1", "name": "n", "role": "r", "writes": true, "at": 1}]);
    let seated = ledger.change_task_with_wakes("t1", |t, _| {
        t.seats = serde_json::from_value(seats).unwrap();
        Ok(true)
    });
    seated.unwrap();
    let (_store, _running) = moved_in(&home);
    let start = "word ".repeat(100);
    let told = |end: &str, at| {
        let text = format!("{start}\n{end}");
        ledger.told("s1", &home, "n", &text, at).unwrap();
        ledger.list().unwrap()[0].told.len()
    };
    // The same words in the same moment are one correction.
    assert_eq!(
        [told("one", 10), told("one", 11), told("two", 12)],
        [1, 1, 2]
    );
}

/// The old files and the cards of the Board can hold a password. The mask of the app stands before each row of the history.
#[test]
fn a_password_in_an_old_file_or_on_a_card_reaches_no_history() {
    for raw in [
        "https://me:swordfish@h.example/x",
        "postgres://me:swordfish@h/db",
        "https://h.example/x?token=swordfish",
        "https://h.example/x?a=1&password=swordfish#top",
        "https://h.example/#access_token=swordfish",
        "password: swordfish",
    ] {
        let clean = masked(raw);
        assert!(!clean.contains("swordfish"), "{clean}");
        assert_eq!(masked(&clean), clean, "the second time changes nothing");
    }
    let raw = "see https://me:swordfish@h.example/x";
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    let file = home.join("ledger.json");
    let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    old["tasks"][0]["review"] =
        json!({"revision": "r", "pass": false, "note": raw, "by": "s1", "name": raw, "at": 2});
    fs::write(&file, old.to_string()).unwrap();
    let (store, _running) = moved_in(&home);
    let review = store.steps("review", "t1@1").unwrap().remove(0);
    assert_eq!(review["note"], json!(masked(raw)));
    assert_eq!(review["name"], json!(masked(raw)));

    let _by = database::save::asked(None);
    put_card(&home, raw);
    assert!(titled(&store, &card_of(&store, "see"), &masked(raw)));
}
fn on_board(home: &Path, request: crate::api::BoardReq) {
    use crate::board::rights::{Writer, serve};
    let request = crate::api::Request::Board(request);
    serve(home, &[], Writer::Owner, request).unwrap();
}
fn put_card(home: &Path, title: &str) {
    let put = crate::api::BoardReq::BoardPut {
        id: None,
        title: title.into(),
        note: String::new(),
        session_id: None,
        column: None,
        work: None,
    };
    on_board(home, put);
}
/// The id of the card whose title starts so.
fn card_of(store: &nunchiro_store::Store, title: &str) -> String {
    let board = store.read().document("board.json").unwrap().unwrap();
    let cards = board["manual"].as_array().unwrap();
    let starts = |c: &&serde_json::Value| c["title"].as_str().unwrap().starts_with(title);
    cards.iter().find(starts).unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
}
/// Whether the history says that the user wrote this title.
fn titled(store: &nunchiro_store::Store, id: &str, title: &str) -> bool {
    let words = nunchiro_store::Words {
        at: 0,
        who: "user".into(),
        session: None,
        whose: nunchiro_store::Whose::Owner,
        kind: "card".into(),
        key: id.into(),
        part: "title".into(),
        text: title.into(),
        heard: true,
        outside: None,
    };
    store.has_words(&words).unwrap()
}

#[test]
fn a_card_of_an_agent_that_the_user_brings_back_stays_the_agents() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    Ledger::open(&home)
        .make(&home, None, "One", &[], false, 1)
        .unwrap();
    let (store, _running) = moved_in(&home);
    let by = database::save::asked(Some("s1"));
    put_card(&home, "Of an agent");
    drop(by);
    let _by = database::save::asked(None);
    let id = card_of(&store, "Of an agent");
    on_board(&home, crate::api::BoardReq::BoardDelete { id: id.clone() });
    on_board(&home, crate::api::BoardReq::BoardUndo { id: id.clone() });
    assert_eq!(card_of(&store, "Of an agent"), id);
    assert!(!titled(&store, &id, "Of an agent"));
}

/// A password that no pattern knows, in an address: the record, its change and the words come from one masked text.
#[test]
fn a_password_in_an_address_reaches_no_table() {
    let dir = tempfile::tempdir().unwrap();
    let home = fs::canonicalize(dir.path()).unwrap();
    let ledger = Ledger::open(&home);
    ledger.make(&home, None, "One", &[], false, 1).unwrap();
    let (store, running) = moved_in(&home);
    let raw = "see https://me:swordfish@example.com/x and\npassword:\nhunter2hunter2";
    let task = ledger.list().unwrap().remove(0);
    let review = Review {
        revision: "r".into(),
        pass: false,
        note: raw.into(),
        by: "user".into(),
        name: "n".into(),
        at: 2,
        lead: false,
    };
    // Past the check of the code: this folder has no Git.
    let verdict = ledger.record_verdict(&task.id, review, None, task.seq);
    verdict.unwrap();
    ledger
        .make(&home, None, raw, &[raw.to_string()], false, 3)
        .unwrap();
    let quote = package::Fill {
        who: Some("K".into()),
        when: Some("now".into()),
        ..Default::default()
    };
    let packages = Packages::open(&home);
    let quoted = packages.change("t1", |p| {
        package::apply(p, &home, "quote", raw, &quote, "s1", false, 4)?;
        package::keep_brief(p, "s1", "n", raw, 5)
    });
    quoted.unwrap();
    assert_eq!(store.steps("review", "t1@1").unwrap().len(), 1);
    assert_eq!(store.steps("brief", "t1@1").unwrap().len(), 1);
    drop((store, running));
    for file in fs::read_dir(&home).unwrap() {
        let file = file.unwrap().path();
        if file.is_file() {
            let bytes = fs::read(&file).unwrap();
            for secret in ["swordfish", "hunter2"] {
                let found = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
                assert!(!found, "{secret} in {}", file.display());
            }
        }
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
