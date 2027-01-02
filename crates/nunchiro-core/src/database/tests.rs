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
    let said = offer(&home).unwrap();
    assert_eq!(
        (&said["number"], &said["kept"], &said["begun"]),
        (&1.into(), &true.into(), &false.into())
    );
    // Without a file nothing is kept. After a restore that did not end something was changed.
    fs::remove_file(&database).unwrap();
    assert_eq!(offer(&home).unwrap()["kept"], false);
    let mark = home.join("nunchiro.db.copies/moving");
    fs::write(&mark, "5").unwrap();
    fs::write(home.join("nunchiro.db.kept-5"), "damaged").unwrap();
    let said = offer(&home).unwrap();
    assert_eq!(
        (&said["kept"], &said["begun"]),
        (&true.into(), &true.into())
    );
    fs::remove_file(mark).unwrap();
    fs::rename(home.join("nunchiro.db.kept-5"), &database).unwrap();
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

/// They would carry the files as they were at the move, and say that it worked.
#[test]
fn a_moved_home_gives_no_export_and_takes_no_import() {
    let (dir, home) = home();
    let (before, after) = (dir.path().join("before"), dir.path().join("after"));
    crate::export::export(&home, &before).unwrap();
    for half in ["prepare", "finish"] {
        move_home(&home, half).unwrap();
    }
    let refused = crate::export::export(&home, &after).unwrap_err();
    assert!(refused.contains("are in its database") && !after.exists());
    for old in ["ledger.json", "task-archive.jsonl"] {
        let _ = fs::remove_file(home.join(old));
    }
    let refused = crate::export::import(&home, &before).unwrap_err();
    assert!(refused.contains("has a task database"), "{refused}");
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
