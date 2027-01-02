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
    start(&home).unwrap();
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
    start(&home).unwrap();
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
    stop(&home);
    assert!(
        fs::read_to_string(home.join("store.state"))
            .unwrap()
            .contains(&format!("\"head\":{n},"))
    );
    start(&home).unwrap();
    assert!(
        of(&home)
            .unwrap()
            .unwrap()
            .read()
            .get("task", "t1")
            .is_none()
    );
    stop(&home);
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
    start(&home).unwrap();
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
    stop(&home);

    let database = home.join("nunchiro.db");
    fs::write(&database, "damaged").unwrap();
    let why = start(&home).unwrap_err();
    assert!(why.contains("nunchiro store restore 1"), "{why}");
    assert_eq!(fs::read(&database).unwrap(), b"damaged");
    let running = lock(&home).unwrap().unwrap();
    assert!(restore(&home, 1).unwrap_err().contains("stop it first"));
    drop(running);
    assert!(restore(&home, 2).is_err());
    assert!(start(&home).is_err(), "nothing comes back by itself");

    // A lost state file is no reason against the copy.
    fs::remove_file(home.join("store.state")).unwrap();
    assert!(start(&home).unwrap_err().contains("restore 1"));
    let said = restore(&home, 1).unwrap();
    let kept = said.rsplit_once(" in ").unwrap().1;
    assert_eq!(fs::read(kept).unwrap(), b"damaged");
    start(&home).unwrap();
    let store = of(&home).unwrap().unwrap();
    assert!(store.id() != id && store.read().get("task", "t1").is_some());
    drop(store);
    stop(&home);
}

/// A copy becomes the database, so an agent must not write one either. Before and after the files are there.
#[test]
fn copies_and_kept_files_have_the_protection_of_the_database() {
    use crate::{
        api::AgentKind,
        rights_files::find,
        sandbox::daily::{DailyLock, daily_lock_policy},
    };
    let (_dir, home) = home();
    let home = home.canonicalize().unwrap();
    let names = [
        "nunchiro.db",
        "nunchiro.db-wal",
        "nunchiro.db-shm",
        "nunchiro.db.lock",
        "nunchiro.db.kept-5",
        "nunchiro.db.kept-5-wal",
        "nunchiro.db.copies/00000001-5.db.gz",
        "nunchiro.db.copies/moving",
    ];
    let unseen = |home: &Path| -> Vec<&str> {
        let all = names.into_iter();
        all.filter(|n| find(home, &home.join(n)).is_none())
            .collect()
    };
    assert!(unseen(&home).is_empty(), "no file yet: {:?}", unseen(&home));
    fs::create_dir(home.join("nunchiro.db.copies")).unwrap();
    assert!(
        unseen(&home).is_empty(),
        "the folder only: {:?}",
        unseen(&home)
    );
    for name in names {
        fs::write(home.join(name), "x").unwrap();
    }
    assert!(unseen(&home).is_empty(), "{:?}", unseen(&home));
    assert!(find(&home, &home.join("notes.txt")).is_none());

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let policy = daily_lock_policy(&spec).unwrap();
    let rule = format!("(prefix \"{}\")", home.join("nunchiro.db").display());
    let denied = |l: &str| l.starts_with("(deny file-write* file-link") && l.contains(&rule);
    assert!(policy.lines().any(denied), "{policy}");
}
