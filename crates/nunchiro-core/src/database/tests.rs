use super::*;
use std::fs;

fn home() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(
        home.join("ledger.json"),
        r#"{"version":2,"next":2,"tasks":[{"id":"t1","place":""}]}"#,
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
    assert_eq!(first.copy_when_due(), Ok(Some(first.read().n)));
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

#[test]
fn a_running_core_makes_its_first_copy_by_itself() {
    let (_dir, home) = home();
    start(&home).unwrap();
    keep_copies(&home); // a home of today: nothing
    assert!(!home.join("nunchiro.db.copies").exists());
    move_home(&home, "prepare").unwrap();
    move_home(&home, "finish").unwrap();
    start(&home).unwrap();
    keep_copies(&home);
    let made = || {
        !nunchiro_store::copies(&home.join("nunchiro.db"))
            .unwrap()
            .is_empty()
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !made() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(made(), "no copy after 30 s");
    stop(&home);
}
