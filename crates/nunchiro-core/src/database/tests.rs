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
