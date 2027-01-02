use crate::{schema, *};
use rusqlite::{Connection, Transaction, ffi};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};

/// Takes the place of COMMIT.
pub(crate) type Hook = Box<dyn FnMut(Transaction<'_>) -> rusqlite::Result<()> + Send>;

fn cause() -> Cause {
    Cause {
        who: "user".into(),
        started: Started::Button,
        why: None,
        app: "test".into(),
    }
}
fn fresh(dir: &Path) -> (Store, PathBuf) {
    let path = dir.join("nunchiro.db");
    (Store::create(&path, "store-1").unwrap(), path)
}
fn put(store: &Store, key: &str, body: &str) -> Result<i64, SaveError> {
    let saved = store.save(&cause(), |t| {
        t.put("task", key, 0, None, format!("{body:?}"))
    });
    saved.map(|(_, n)| n)
}
fn body(state: &State, key: &str) -> Option<String> {
    state
        .get("task", key)
        .map(|r| r.body.trim_matches('"').into())
}
/// What a restart after a stop finds: the files as they are now, without the end of this process.
fn after_a_stop(path: &Path, dir: &Path) -> Arc<State> {
    let copy = dir.join("stopped.db");
    for end in ["", "-wal"] {
        let _ = fs::copy(schema::beside(path, end), schema::beside(&copy, end));
    }
    let state = Store::open(&copy).unwrap().read();
    for end in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(schema::beside(&copy, end));
    }
    state
}
fn error(code: i32) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(ffi::Error::new(code), None)
}

#[test]
fn a_save_is_whole_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    let (_, n) = store
        .save(&cause(), |t| {
            t.put(
                "task",
                "t1",
                1,
                None,
                r#"{"title":"two words","state":"open","new":[1]}"#.into(),
            )?;
            t.put("card", "c1", 0, None, "{}".into())?;
            Ok(())
        })
        .unwrap();
    assert_eq!(n, 2);
    let first = store.read();

    // None of these changes anything, in memory or on the disk.
    let refused = |r: Result<((), i64), SaveError>| r.unwrap_err();
    let own = store.save(&cause(), |t| {
        t.remove("task", "t1");
        Err("no".into())
    });
    assert_eq!(refused(own), SaveError::Refused("no".into()));
    let ignored = store.save(&cause(), |t| {
        t.remove("card", "c1");
        let _ = t.step(|_| Err::<(), _>("inner".into()));
        Ok(())
    });
    assert_eq!(refused(ignored), SaveError::Refused("inner".into()));
    let nested = store.save(&cause(), |_| {
        assert_eq!(put(&store, "t9", "x"), Err(SaveError::Nested));
        Ok(())
    });
    assert_eq!(nested, Ok(((), 2)));
    let no_json = store.save(&cause(), |t| t.put("task", "t1", 0, None, "{".into()));
    assert!(matches!(refused(no_json), SaveError::Refused(_)));
    let same = first.get("task", "t1").unwrap().body.to_string();
    let same = store.save(&cause(), |t| t.put("task", "t1", 1, None, same));
    assert_eq!(same, Ok(((), 2)));
    assert_eq!(
        (&store.read(), &after_a_stop(&path, dir.path())),
        (&first, &first)
    );

    // The edits of a save are seen inside it only; a removed record leaves its history and its number.
    let seen = store.save(&cause(), |t| {
        t.put(
            "task",
            "t1",
            1,
            None,
            r#"{"title":"two words","state":"done"}"#.into(),
        )?;
        t.remove("card", "c1");
        assert_eq!(body(&store.read(), "t1"), body(&first, "t1"));
        Ok(t.get("card", "c1").is_none() && t.get("task", "t1") != first.get("task", "t1"))
    });
    assert_eq!(seen, Ok((true, 4)));
    let last = store.read();
    assert_eq!((last.list("card").len(), last.saves), (0, 2));
    drop(store);
    assert_eq!(Store::open(&path).unwrap().read(), last);
    let db = Connection::open(&path).unwrap();
    let mut rows = db
        .prepare("SELECT n || kind || save || started FROM change")
        .unwrap();
    let rows: Result<Vec<String>, _> = rows.query_map([], |r| r.get(0)).unwrap().collect();
    let want = [
        "1card1button",
        "2task1button",
        "3card2button",
        "4task2button",
    ];
    assert_eq!(rows.unwrap(), want);
}

#[test]
fn a_reader_never_waits_and_sees_a_save_only_after_commit() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = fresh(dir.path());
    put(&store, "a", "old").unwrap();
    let ((at, here), (go, wait)) = (mpsc::channel(), mpsc::channel::<()>());
    *store.hook.lock().unwrap() = Some(Box::new(move |t| {
        at.send(()).unwrap();
        let _ = wait.recv();
        t.commit()
    }));
    std::thread::scope(|s| {
        let save = s.spawn(|| put(&store, "a", "new"));
        here.recv().unwrap(); // every row is written, COMMIT waits
        let (said, heard) = mpsc::channel();
        let store = &store;
        s.spawn(move || said.send(body(&store.read(), "a")));
        let heard = heard.recv_timeout(Duration::from_secs(10));
        drop(go); // before the checks, else a failed one waits for the save for good
        assert_eq!(heard, Ok(Some("old".into())));
        assert_eq!(save.join().unwrap(), Ok(2));
    });
    assert_eq!(body(&store.read(), "a"), Some("new".into()));
}

/// An error of COMMIT says nothing about the disk. Each row: what COMMIT did, what the settling save does, the answer, and
/// what stands after the next save.
#[test]
fn an_error_of_commit_is_settled_before_anything_else() {
    const IO: i32 = ffi::SQLITE_IOERR;
    const FULL: i32 = ffi::SQLITE_FULL;
    for (name, kept, code, settles, answer, stands) in [
        ("lost", false, IO, true, "not saved", "old"),
        ("kept", true, IO, true, "saved", "new"),
        ("lost, then unclear", false, IO, false, "unclear", "old"),
        ("kept, then unclear", true, IO, false, "unclear", "new"),
        ("full disk", false, FULL, false, "not saved", "old"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (store, path) = fresh(dir.path());
        put(&store, "a", "old").unwrap();
        let mut call = 0;
        *store.hook.lock().unwrap() = Some(Box::new(move |t| {
            call += 1;
            match call {
                1 if kept => t.commit().and(Err(error(code))),
                2 if settles => t.commit(),
                1 | 2 => t.rollback().and(Err(error(code))),
                _ => t.commit(),
            }
        }));
        let said = match put(&store, "a", "new") {
            Ok(2) => "saved",
            Err(SaveError::NotSaved(_)) => "not saved",
            Err(SaveError::Unclear(_)) => "unclear",
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(said, answer, "{name}");
        let shown = if answer == "saved" { "new" } else { "old" };
        assert_eq!(body(&store.read(), "a").unwrap(), shown, "{name}");
        // The next change builds on what the disk really holds and never uses its number again.
        let n = put(&store, "b", "x").unwrap();
        assert_eq!(n, if stands == "new" { 3 } else { 2 }, "{name}");
        assert_eq!(body(&store.read(), "a").unwrap(), stands, "{name}");
        assert_eq!(after_a_stop(&path, dir.path()), store.read(), "{name}");
    }
}

#[test]
fn another_program_in_the_file_stops_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(matches!(put(&store, "a", "x"), Err(SaveError::NotSaved(_))));
    other
        .execute_batch("UPDATE meta SET value = '9' WHERE key = 'head'; COMMIT")
        .unwrap();
    for _ in 0..2 {
        assert!(matches!(put(&store, "a", "x"), Err(SaveError::Closed(_))));
    }
    assert_eq!(store.read().n, 0);
}

#[test]
fn the_log_keeps_its_limit_and_the_space_is_counted_before() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, path) = fresh(dir.path());
    let log = || fs::metadata(schema::beside(&path, "-wal")).map_or(0, |m| m.len());
    let hard = 2 << 20;
    store.limits = (1 << 20, hard);
    let text = |i: usize| "x".repeat([10, 5_000, 90_000][i % 3]);
    for i in 0..120 {
        put(&store, &format!("k{}", i % 40), &text(i)).unwrap();
        assert!(log() <= hard, "save {i}: {}", log());
    }
    assert!(matches!(
        put(&store, "big", &"x".repeat(3 << 20)),
        Err(SaveError::NotSaved(_))
    ));

    // A reader in another program keeps the log from being emptied: saves go on up to the limit, then none is half made.
    let other = Connection::open(&path).unwrap();
    other
        .execute_batch("BEGIN; SELECT count(*) FROM record")
        .unwrap();
    let full = (0..200).find_map(|i| put(&store, "a", &format!("{i}{}", text(2))).err());
    assert!(matches!(full, Some(SaveError::NotSaved(_))), "{full:?}");
    assert!(log() <= hard, "{}", log());
    assert_eq!(after_a_stop(&path, dir.path()), store.read());
    other.execute_batch("COMMIT").unwrap();
    put(&store, "a", "after").unwrap();
    assert!(log() < hard / 2);

    store.tidy().unwrap();
    assert_eq!(after_a_stop(&path, dir.path()), store.read());
}

#[test]
fn a_foreign_file_is_refused_and_stays_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    drop(store);
    assert!(Store::create(&path, "store-2").is_err());
    let good = fs::read(&path).unwrap();
    let with = |at: usize, byte: u8| {
        let mut bytes = good.clone();
        bytes[at] = byte;
        bytes
    };
    for (name, bytes) in [
        ("newer version", with(63, 2)),
        ("another program", with(68, 0)),
        ("no database", b"{\"version\":1}".to_vec()),
        ("empty", vec![]),
        ("cut", good[..good.len() / 2].to_vec()),
    ] {
        let file = dir.path().join("other.db");
        fs::write(&file, &bytes).unwrap();
        assert!(Store::open(&file).is_err(), "{name}");
        assert_eq!(fs::read(&file).unwrap(), bytes, "{name}");
    }
    let link = dir.path().join("link.db");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(Store::open(&link).is_err());
    assert!(Store::open(&dir.path().join("none.db")).is_err());
    assert!(!dir.path().join("none.db").exists());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[cfg(feature = "measure")]
mod measure;
