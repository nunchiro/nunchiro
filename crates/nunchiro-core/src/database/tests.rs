use super::*;
use std::fs;

fn home() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(
        home.join("ledger.json"),
        r#"{"version":1,"next":2,"tasks":[{"id":"t1","place":""}]}"#,
    )
    .unwrap();
    (dir, home)
}

/// A core of a moved home holds its store until the stop, and the stop keeps the last number.
#[test]
fn a_moved_home_has_one_store_from_start_to_stop() {
    let (_dir, home) = home();
    drop(start(&home).unwrap());
    assert!(
        of(&home).unwrap().is_none(),
        "a home of today uses its files"
    );
    let running = lock(&home).unwrap().unwrap();
    assert!(
        move_home(&home, "prepare")
            .unwrap_err()
            .contains("stop it first")
    );
    drop(running);

    let counts = move_home(&home, "prepare").unwrap();
    assert_eq!(counts["records task"], 1);
    assert_eq!(move_home(&home, "finish"), Ok(counts));
    let _running = lock(&home).unwrap().unwrap();
    assert!(
        lock(&home).unwrap().is_err(),
        "the lock counts under both names"
    );
    let started = start(&home).unwrap();
    let store = of(&home).unwrap().unwrap();
    assert!(Arc::ptr_eq(&store, &of(&home.join(".")).unwrap().unwrap()));
    let cause = nunchiro_store::Cause {
        who: "user".into(),
        started: nunchiro_store::Started::Unknown,
        why: None,
        app: "test".into(),
    };
    let (_, n) = store.save(&cause, |t| t.remove("task", "t1")).unwrap();
    drop(store);
    drop(started);
    assert!(
        fs::read_to_string(home.join("store.state"))
            .unwrap()
            .contains(&format!("\"head\":{n},"))
    );
    let _started = start(&home).unwrap();
    assert!(
        of(&home)
            .unwrap()
            .unwrap()
            .read()
            .get("task", "t1")
            .is_none()
    );
}

/// Before the log, the socket or anything else of the home changes.
#[test]
fn a_core_does_not_start_without_the_database_of_its_home() {
    let (_dir, home) = home();
    move_home(&home, "prepare").unwrap();
    move_home(&home, "finish").unwrap();
    fs::remove_file(home.join("nunchiro.db")).unwrap();
    let names = || {
        let all = fs::read_dir(&home).unwrap().map(|e| e.unwrap().file_name());
        all.collect::<std::collections::BTreeSet<_>>()
    };
    let before = names();
    assert!(
        crate::server::serve(&home)
            .unwrap_err()
            .contains("the task database cannot be read")
    );
    assert_eq!(names(), before);
}

/// The refusal names the copy; putting it back is a step of its own, and then the core starts again.
#[test]
fn a_damaged_database_stops_the_start_and_the_named_copy_comes_back() {
    let (_dir, home) = home();
    assert!(restore(&home, 1).is_err(), "the files count");
    move_home(&home, "prepare").unwrap();
    move_home(&home, "finish").unwrap();
    let started = start(&home).unwrap();
    let first = of(&home).unwrap().unwrap();
    let cause = nunchiro_store::Cause {
        who: "user".into(),
        started: nunchiro_store::Started::Unknown,
        why: None,
        app: "test".into(),
    };
    let note = |t: &mut nunchiro_store::Tx<'_>| t.put("board", "note", 0, None, "1".into());
    let (_, n) = first.save(&cause, note).unwrap();
    copy_when_due(&home, &first);
    let state = fs::read_to_string(home.join("store.state")).unwrap();
    assert!(state.contains(&format!("\"head\":{n},")), "{state}");
    let id = first.id().to_string();
    drop(first);
    drop(started);

    // A start that failed for another reason is no reason to lose what came after the copy.
    assert!(offer(&home).unwrap().is_null());
    let refused = restore(&home, 1).unwrap_err();
    assert!(refused.contains("the task database opens"), "{refused}");

    let database = home.join("nunchiro.db");
    fs::write(&database, "damaged").unwrap();
    assert_eq!(offer(&home).unwrap()["number"], 1);
    let (copies, away) = (home.join("nunchiro.db.copies"), home.join("away"));
    fs::rename(&copies, &away).unwrap();
    assert_eq!(offer(&home).unwrap()["none"], "copy");
    fs::rename(&away, &copies).unwrap();
    let newer = state.replace("\"schema\":1", "\"schema\":2");
    assert_ne!(newer, state);
    fs::write(home.join("store.state"), newer).unwrap();
    assert_eq!(offer(&home).unwrap()["none"], "version");
    fs::write(home.join("store.state"), &state).unwrap();
    let why = start(&home).err().unwrap();
    assert!(why.contains("nunchiro store restore 1"), "{why}");
    assert_eq!(fs::read(&database).unwrap(), b"damaged");
    let running = lock(&home).unwrap().unwrap();
    assert!(restore(&home, 1).unwrap_err().contains("stop it first"));
    drop(running);
    assert!(restore(&home, 2).is_err());
    assert!(start(&home).is_err(), "nothing comes back by itself");

    // A lost state file is no reason against the copy.
    fs::remove_file(home.join("store.state")).unwrap();
    assert!(start(&home).err().unwrap().contains("restore 1"));
    let said = restore(&home, 1).unwrap();
    let kept = said.rsplit_once(" in ").unwrap().1;
    assert_eq!(fs::read(kept).unwrap(), b"damaged");
    let _started = start(&home).unwrap();
    let store = of(&home).unwrap().unwrap();
    assert!(store.id() != id && store.read().get("task", "t1").is_some());
}

/// The old files still stand there as they were at the move, and nothing of them goes out.
#[test]
fn an_export_of_a_moved_home_carries_what_the_database_holds_now() {
    let (dir, home) = home();
    for half in ["prepare", "finish"] {
        move_home(&home, half).unwrap();
    }
    let _running = start(&home).unwrap();
    let store = of(&home).unwrap().unwrap();
    let secret = "sk-ant-api03-PLANTEDsecretPLANTEDsecretPLANTEDsecret0123456789";
    let task = |id: &str, title: &str| serde_json::json!({"id": id, "place": "/w", "created": 5, "title": title});
    let now = serde_json::json!({"version": 1, "next": 4, "tasks": [task("t3", secret)]});
    let plan = r#"{"v":1,"stages":[]}"#;
    let edit = |e: &mut save::Edits| {
        e.documents.insert("ledger.json", now);
        e.left.push(task("t2", "closed after the move"));
        e.plans.insert(("/w".into(), false), Some(plan.into()));
    };
    crate::ledger::together(&home, || save::edit(&store, edit)).unwrap();

    let (file, fresh) = (dir.path().join("export"), dir.path().join("fresh"));
    crate::export::export(&home, &file).unwrap();
    let refused = crate::export::import(&home, &file).unwrap_err();
    assert!(refused.contains("has a task database"), "{refused}");
    crate::export::import(&fresh, &file).unwrap();
    let read = |name: &str| fs::read_to_string(fresh.join(name)).unwrap();
    let ledger = read("ledger.json");
    assert!(ledger.contains("t3") && !ledger.contains("t1"), "{ledger}");
    assert!(ledger.contains("[redacted:") && !ledger.contains("PLANTED"));
    let closed = read("task-archive.jsonl");
    assert!(closed.contains("closed after the move"), "{closed}");
    let road = crate::library::scan::sha256_hex(b"/w");
    let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(json(&read(&format!("roads/{road}.json"))), json(plan));

    // The fresh home is a home of files, and the same move brings it into a database.
    let counts = move_home(&fresh, "prepare").unwrap();
    assert_eq!((counts["records task"], counts["records road"]), (1, 1));
    assert_eq!(move_home(&fresh, "finish"), Ok(counts));
}

/// Also one that is not there yet, in other letters, and under a second name.
#[test]
fn every_file_of_the_database_holds_rights() {
    let (_dir, home) = home();
    let home = home.canonicalize().unwrap();
    let find = |path: &Path| crate::rights_files::find(&home, path);
    fs::create_dir(home.join("nunchiro.db.copies")).unwrap();
    for name in [
        "nunchiro.db",
        "nunchiro.db-shm",
        "nunchiro.db.lock",
        "nunchiro.db.new-wal",
        "nunchiro.db.kept-1",
        "nunchiro.db.copies/1-2.db.gz",
        "store.state",
        "store.moving.new",
        "core.v2.lock",
        "core.v2.start.json",
    ] {
        let path = home.join(name);
        assert_eq!(find(&path), Some(path.clone()), "{name} is not there");
        assert!(find(&home.join(name.to_uppercase())).is_some(), "{name}");
        fs::write(&path, "x").unwrap();
        assert_eq!(find(&path), Some(path.clone()), "{name}");
        let second = home.join("second");
        fs::hard_link(&path, &second).unwrap();
        assert_eq!(
            find(&second),
            Some(path.clone()),
            "{name} has a second name"
        );
        fs::remove_file(second).unwrap();
        fs::remove_file(path).unwrap();
    }
    assert_eq!(find(&home.join("pages")), None);
}
