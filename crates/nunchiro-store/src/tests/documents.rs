use super::{import::*, *};
use serde_json::{Value, json};

fn moved_in(dir: &Path) -> (Store, PathBuf) {
    let db = dir.join("nunchiro.db");
    home(dir).import(&db, "store-1").unwrap();
    (Store::open(&db).unwrap(), db)
}
fn document(state: &State, file: &str) -> Value {
    state.document(file).unwrap().unwrap()
}

#[test]
fn only_what_differs_in_a_document_becomes_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = moved_in(dir.path());
    let first = store.read();
    let (mut ledger, board) = (
        document(&first, "ledger.json"),
        document(&first, "board.json"),
    );
    assert_eq!(ledger, super::import::ledger());
    assert_eq!(board["manual"], super::import::board()["manual"]);
    let same = store.save(&cause(), |t| {
        t.set_document("ledger.json", &ledger)?;
        t.set_plan("/w/app", false, Some(format!(" {PLAN}")))?;
        t.set_document("board.json", &board)
    });
    assert_eq!(same.unwrap().1, first.n + 1, "only the text of the plan");

    // The first task closes and leaves the list, one changes, one is new in a new project.
    let mut gone = ledger["tasks"].as_array_mut().unwrap().remove(0);
    gone["closed"] = json!({"how": "done"});
    ledger["tasks"][0]["title"] = "new".into();
    let new = json!({"id": "t4", "created": 9, "place": "/w/new", "worktrees": ["/w/new/a"]});
    ledger["tasks"].as_array_mut().unwrap().push(new);
    ledger["owed"] = json!([]);
    let saved = store.save(&cause(), |t| {
        t.keep_task(&gone)?;
        t.set_document("ledger.json", &ledger)?;
        assert_eq!(t.document("ledger.json")?.unwrap(), ledger);
        t.set_package("t2", None)
    });
    assert_eq!(
        saved.unwrap().1,
        first.n + 6,
        "t1, t2, t4, the kept task and the package"
    );
    let last = store.read();
    assert_eq!(document(&last, "ledger.json"), ledger);
    assert_eq!(last.old_tasks().unwrap(), [gone]);
    assert_eq!(last.get("task", "t3"), first.get("task", "t3"));
    assert_eq!(
        (last.package("t2"), last.plan("/w/gone", false)),
        (Ok(None), Ok(None))
    );
    assert_eq!(&*last.plan("/w/plan", false).unwrap().unwrap(), PLAN);
    assert_eq!(last.lines("task-archive.jsonl").len(), 5);
    drop(store);
    assert_eq!(Store::open(&path).unwrap().read(), last);
}

#[test]
fn a_damaged_file_is_no_empty_one_and_waiting_lines_keep_their_order() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = moved_in(dir.path());
    assert!(store.read().package("t1").is_err() && store.read().package("t7") == Ok(None));
    let mut ledger = document(&store.read(), "ledger.json");
    let owed = ledger["owed"].as_array_mut().unwrap();
    owed.remove(0);
    owed.push(json!({"id": "a", "to": "s1", "line": "later", "at": 1}));
    let text = Some("{}".to_string());
    let saved = store.save(&cause(), |t| {
        t.set_document("ledger.json", &ledger)?;
        t.set_package("t1", text)
    });
    saved.unwrap();
    assert_eq!(
        document(&store.read(), "ledger.json")["owed"],
        ledger["owed"]
    );
    assert_eq!(store.read().package("t1").unwrap().as_deref(), Some("{}"));
}

#[test]
fn a_document_that_cannot_be_kept_ends_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = moved_in(dir.path());
    let first = store.read();
    let good = document(&first, "ledger.json");
    let refused = |edit: fn(&mut Value)| {
        let mut ledger = good.clone();
        edit(&mut ledger);
        let said = store.save(&cause(), |t| {
            let _ = t.set_document("ledger.json", &ledger);
            Ok(())
        });
        assert!(matches!(said, Err(SaveError::Refused(_))), "{said:?}");
        assert_eq!(store.read(), first);
    };
    refused(|l| l["tasks"][0]["id"] = Value::Null);
    refused(|l| l["tasks"][0]["id"] = "t1".into());
    refused(|l| *l = json!([]));
    let plan = store.save(&cause(), |t| t.set_plan("/w/app", false, Some("[".into())));
    assert!(matches!(plan, Err(SaveError::Refused(_))));
    assert!(
        store
            .save(&cause(), |t| t.set_document("other.json", &json!({})))
            .is_err()
    );
}

#[test]
fn a_moved_project_takes_its_records_along_without_a_change_of_them() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = moved_in(dir.path());
    let first = store.read();
    let to = |to: &str| {
        store
            .save(&cause(), |t| t.move_project("/w/app", to))
            .unwrap()
    };
    assert_eq!(to("/w/rule"), (false, first.n), "there are records already");
    assert_eq!(to("/n/app"), (true, first.n));
    let (old, new) = (
        document(&first, "ledger.json"),
        document(&store.read(), "ledger.json"),
    );
    let wanted = old
        .to_string()
        .replace("/w/app/", "/n/app/")
        .replace("/w/app\"", "/n/app\"");
    assert_eq!(new, serde_json::from_str::<Value>(&wanted).unwrap());
    assert!(
        store.read().plan("/n/app", true).unwrap().is_some()
            && store.read().plan("/w/app", true).unwrap().is_none()
    );
    let last = store.read();
    drop(store);
    assert_eq!(Store::open(&path).unwrap().read(), last);
}

#[test]
fn words_and_steps_are_saved_with_their_change_or_not_at_all() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, path) = fresh(dir.path());
    let words = |text: &str| Words {
        at: 7,
        who: "user".into(),
        session: None,
        whose: Whose::Owner,
        kind: "task".into(),
        key: "t1@1".into(),
        part: "note".into(),
        text: text.into(),
        heard: true,
        outside: None,
    };
    let say = |store: &Store, text: &str, fails: bool| {
        store.save(&cause(), |t| {
            t.words(words(text))?;
            t.event("worker", "t1@1", &json!({"model": "m"}))?;
            t.put("task", "t1", 0, None, "{}".into())?;
            if fails { Err("no".into()) } else { Ok(()) }
        })
    };
    assert!(say(&store, "one", true).is_err() && say(&store, "", false).is_err());
    assert_eq!(say(&store, "two", false), Ok(((), 3)));
    // Nothing but words is a save too, and its bytes are counted.
    assert_eq!(
        store.save(&cause(), |t| t.words(words("three"))),
        Ok(((), 4))
    );
    store.limits = (1 << 20, 1 << 20);
    let large = store.save(&cause(), |t| t.words(words(&"x".repeat(1 << 20))));
    assert!(matches!(large, Err(SaveError::NotSaved(_))), "{large:?}");
    let db = Connection::open(&path).unwrap();
    let all = "SELECT group_concat(row, ' ') FROM (SELECT n || ':' || save || text AS row FROM words
        UNION ALL SELECT n || ':' || save || kind || coalesce(stays, '') || coalesce(now, '') FROM change ORDER BY 1)";
    let all: String = db.query_row(all, [], |r| r.get(0)).unwrap();
    assert_eq!(all, r#"1:1task 2:1two 3:1worker1{"model":"m"} 4:2three"#);
}

#[test]
fn a_copy_is_complete_and_a_restored_store_sends_only_the_line_of_the_quota() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = moved_in(dir.path());
    // This save stands only in the log.
    let n = put(&store, "t9", "x").unwrap();
    let copy = dir.path().join("copy.db");
    assert_eq!(store.copy(&copy), Ok(n));
    assert!(store.copy(&copy).is_err(), "never over another copy");
    let inside = store.save(&cause(), |_| store.copy(&dir.path().join("no.db")));
    assert!(inside.is_err() && !dir.path().join("no.db").exists());
    assert_eq!(
        fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let bytes = fs::read(&copy).unwrap();
    assert_eq!(check_copy(&copy), Ok(("store-1".into(), n)));
    assert_eq!(put(&store, "t9", "later"), Ok(n + 1));

    let back = dir.path().join("back.db");
    assert!(restore(&copy, &back, "store-1").is_err() && !back.exists());
    assert_eq!(restore(&copy, &back, "store-2"), Ok(n));
    assert!(
        restore(&copy, &back, "store-3").is_err(),
        "never over a store"
    );
    assert_eq!(fs::read(&copy).unwrap(), bytes, "a copy is only read");
    let new = Store::open(&back).unwrap();
    assert_eq!(
        (new.id(), body(&new.read(), "t9")),
        ("store-2", Some("x".into()))
    );
    let (old, now) = (
        document(&store.read(), "ledger.json"),
        document(&new.read(), "ledger.json"),
    );
    assert_eq!(
        (old["owed"].as_array().unwrap().len(), &now["owed"]),
        // Without it the task would wait for ever. The other line may have been sent already.
        (2, &json!([old["owed"][0]]))
    );
    assert_eq!(old["owed"][0]["id"], "quota-t2");
    assert_eq!(old["places"], now["places"]);
    // Somebody can know a task by a number that was given after the copy.
    let next = |ledger: &Value| ledger["next"].as_u64().unwrap();
    assert_eq!(next(&now), next(&old) + 1000);
    let db = Connection::open(&back).unwrap();
    let held = "SELECT count(*) FROM to_send WHERE state = 'held'";
    assert_eq!(db.query_row(held, [], |r| r.get::<_, i64>(0)).unwrap(), 1);

    let mut broken = bytes;
    broken.truncate(3 * 4096);
    fs::write(&copy, broken).unwrap();
    let third = dir.path().join("third.db");
    assert!(check_copy(&copy).is_err() && restore(&copy, &third, "store-4").is_err());
    assert!(!third.exists());
}
