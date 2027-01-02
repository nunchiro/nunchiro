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
        mask,
    }
}
/// Stands for the mask of the app.
fn mask(text: &str) -> String {
    text.replace("swordfish", "*")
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
        fs::copy(schema::beside(path, end), schema::beside(&copy, end)).unwrap();
    }
    let state = Store::open(&copy).unwrap().read();
    // Read without the store: no number is missing or twice, and each record names the last change of its key.
    let wrong = "SELECT abs((SELECT value FROM meta WHERE key = 'head') - (SELECT count(*) FROM change))
        + abs((SELECT value FROM meta WHERE key = 'head') - (SELECT coalesce(max(n), 0) FROM change))
        + abs((SELECT value FROM meta WHERE key = 'save') - (SELECT count(DISTINCT save) FROM change))
        + (SELECT count(*) FROM record r WHERE n IS NOT
            (SELECT max(n) FROM change c WHERE c.kind = r.kind AND c.key = r.key))";
    let db = Connection::open(&copy).unwrap();
    let wrong: f64 = db.query_row(wrong, [], |r| r.get(0)).unwrap();
    assert_eq!(wrong, 0.0);
    drop(db);
    for end in ["", "-wal", "-shm", ".lock"] {
        let _ = fs::remove_file(schema::beside(&copy, end));
    }
    state
}
fn log_of(path: &Path) -> u64 {
    fs::metadata(schema::beside(path, "-wal")).map_or(0, |m| m.len())
}
fn error(code: i32) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(ffi::Error::new(code), None)
}

#[test]
fn a_save_is_whole_and_its_edits_are_seen_inside_only() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    let (_, n) = store
        .save(&cause(), |t| {
            t.put(
                "task",
                "t1",
                1,
                None,
                r#"{"state":"open","new":[1]}"#.into(),
            )?;
            t.put("card", "c1", 0, None, "{}".into())
        })
        .unwrap();
    assert_eq!(n, 2);
    let first = store.read();
    let same = first.get("task", "t1").unwrap().body.to_string();
    let same = store.save(&cause(), |t| t.put("task", "t1", 1, None, same));
    assert_eq!(same, Ok(((), 2)));
    assert_eq!(store.read(), first);
    assert_eq!(after_a_stop(&path, dir.path()), first);

    // A removed record leaves its history and its number.
    let seen = store.save(&cause(), |t| {
        t.put("task", "t1", 1, None, r#"{"state":"done"}"#.into())?;
        let _ = t.remove("card", "c1");
        assert_eq!(body(&store.read(), "t1"), body(&first, "t1"));
        Ok(t.get("card", "c1").is_none() && t.get("task", "t1") != first.get("task", "t1"))
    });
    assert_eq!(seen, Ok((true, 4)));
    let last = store.read();
    assert_eq!((last.list("card").len(), last.saves), (0, 2));
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.read(), last);
    let db = Connection::open(&path).unwrap();
    let mut rows = db
        .prepare("SELECT n || c.kind || save || started || who || (stays IS NULL) FROM change c JOIN save s ON s.id = save ORDER BY n")
        .unwrap();
    let rows: Result<Vec<String>, _> = rows.query_map([], |r| r.get(0)).unwrap().collect();
    let want = [
        "1card1buttonuser0",
        "2task1buttonuser0",
        "3card2buttonuser0",
        "4task2buttonuser0",
    ];
    assert_eq!(rows.unwrap(), want);
    for broken in ["record SET body", "change SET was", "change SET now"] {
        let edit = format!("UPDATE {broken} = '{{'");
        assert!(db.execute(&edit, []).is_err(), "{broken} takes no JSON");
    }

    // A list keeps its own order, not that of the keys.
    let list = store.save(&cause(), |t| {
        t.put("list", "a", 2, None, "1".into())?;
        t.put("list", "b", 1, None, "1".into())
    });
    list.unwrap();
    let keys: Vec<String> = store
        .read()
        .list("list")
        .iter()
        .map(|(k, _)| k.to_string())
        .collect();
    assert_eq!(keys, ["b", "a"]);
}

#[test]
fn an_error_inside_ends_the_whole_save_also_when_it_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    put(&store, "a", "old").unwrap();
    put(&store, "c", "old").unwrap();
    let first = store.read();
    type Inner = fn(&Store, &mut Tx<'_>) -> Result<(), String>;
    let inner: [(&str, Inner); 9] = [
        ("its own error", |_, _| Err("no".into())),
        ("bad JSON", |_, t| {
            let _ = t.put("task", "b", 0, None, "{".into());
            Ok(())
        }),
        ("a step", |_, t| {
            let _ = t.step(|_| Err::<(), _>("inner".into()));
            Ok(())
        }),
        ("a save inside", |s, _| {
            assert_eq!(put(s, "b", "x"), Err(SaveError::Nested));
            Ok(())
        }),
        ("an empty key", |_, t| {
            let _ = t.put("task", "", 0, None, "1".into());
            Ok(())
        }),
        ("a zero byte in a kind", |_, t| {
            let _ = t.put("ta\0sk", "b", 0, None, "1".into());
            Ok(())
        }),
        ("a body that is too long", |_, t| {
            let _ = t.put("task", "b", 0, None, "1".repeat((4 << 20) + 1));
            Ok(())
        }),
        ("another project", |_, t| {
            let _ = t.put("task", "c", 0, Some("p"), "1".into());
            Ok(())
        }),
        ("a key that is too long", |_, t| {
            let _ = t.put("task", &"k".repeat(1025), 0, None, "1".into());
            Ok(())
        }),
    ];
    let mut wrong = vec![];
    for (name, inner) in inner {
        let said = store.save(&cause(), |t| {
            let _ = t.remove("task", "a");
            inner(&store, t)
        });
        let ended = matches!(said, Err(SaveError::Refused(_) | SaveError::Nested));
        if !ended || store.read() != first || after_a_stop(&path, dir.path()) != first {
            wrong.push(name);
            let _ = put(&store, "a", "old");
        }
    }
    assert!(wrong.is_empty(), "half a save: {wrong:?}");
    for who in ["", "a\0b"] {
        let who = who.into();
        let said = store.save(&Cause { who, ..cause() }, |t| {
            t.put("task", "a", 0, None, "1".into())
        });
        assert!(matches!(said, Err(SaveError::Refused(_))), "{said:?}");
    }
    assert_eq!(put(&store, "a", "new"), Ok(3)); // nothing of them is left behind

    let db = Connection::open(&path).unwrap();
    db.execute_batch("INSERT INTO project VALUES ('p', 'folder', '/p', '/p')")
        .unwrap();
    let moved = store.save(&cause(), |t| {
        let _ = t.remove("task", "c");
        t.put("task", "c", 0, Some("p"), "1".into())
    });
    assert_eq!(moved, Ok(((), 4)));
    assert_eq!(
        store.read().get("task", "c").unwrap().project.as_deref(),
        Some("p")
    );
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
        ("full disk", false, FULL, false, "unclear", "old"),
        ("kept on a full disk", true, FULL, false, "unclear", "new"),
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
        // A stop now, before another save: the disk decides.
        let found = after_a_stop(&path, dir.path());
        assert_eq!(body(&found, "a").unwrap(), stands, "{name}");
        // The next change builds on what the disk really holds and never uses its number again.
        let n = put(&store, "b", "x").unwrap();
        assert_eq!(n, if stands == "new" { 3 } else { 2 }, "{name}");
        assert_eq!(body(&store.read(), "a").unwrap(), stands, "{name}");
        assert_eq!(after_a_stop(&path, dir.path()), store.read(), "{name}");
    }
}

#[test]
fn a_store_has_one_owner_from_before_the_first_look() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    assert!(Store::open(&path).is_err());
    put(&store, "a", "x").unwrap();
    // The lock comes before any look: a file that is no database, and none at all, are "open already" too.
    for (name, bytes) in [("bad.db", Some("x")), ("none.db", None)] {
        let at = dir.path().join(name);
        let held = fs::File::create(schema::beside(&at, ".lock")).unwrap();
        held.try_lock().unwrap();
        if let Some(bytes) = bytes {
            fs::write(&at, bytes).unwrap();
        }
        for said in [Store::open(&at).err(), Store::create(&at, "store-2").err()] {
            assert!(said.unwrap().contains("open already"), "{name}");
        }
        assert_eq!(fs::read_to_string(&at).ok().as_deref(), bytes);
    }
    drop(store);
    let second = dir.path().join("second.db");
    fs::hard_link(&path, &second).unwrap();
    assert!(Store::open(&path).is_err() && Store::open(&second).is_err());
    fs::remove_file(&second).unwrap();
    assert_eq!(Store::open(&path).unwrap().read().n, 1);
    for id in ["", "s\0", &"s".repeat(65)] {
        assert!(Store::create(&second, id).is_err() && !second.exists());
    }
}

/// The lock file was replaced by hand, so there are two owners: the other one saves before our failed save is settled.
#[test]
fn a_foreign_save_with_the_same_numbers_is_not_taken_for_ours() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    fs::remove_file(schema::beside(&path, ".lock")).unwrap();
    let other = Store::open(&path).unwrap();
    let mut first = true;
    *store.hook.lock().unwrap() = Some(Box::new(move |t| {
        if !std::mem::take(&mut first) {
            return t.commit();
        }
        t.rollback()?;
        assert_eq!(put(&other, "b", "other"), Ok(1));
        Err(error(ffi::SQLITE_IOERR))
    }));
    for _ in 0..2 {
        let said = put(&store, "a", "ours");
        assert!(format!("{said:?}").starts_with("Err(Closed"), "{said:?}");
        assert_eq!(body(&store.read(), "a"), None);
    }
}

/// A program that does not know the lock, such as the command line of SQLite.
#[test]
fn a_foreign_change_closes_the_store_also_for_a_save_without_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    put(&store, "a", "old").unwrap();
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(matches!(put(&store, "a", "x"), Err(SaveError::NotSaved(_))));
    let change =
        "UPDATE record SET body = '1'; UPDATE meta SET value = '2' WHERE key = 'head'; COMMIT";
    other.execute_batch(change).unwrap();
    for body in ["old", "x"] {
        let said = put(&store, "a", body);
        assert!(
            format!("{said:?}").starts_with("Err(Closed"),
            "{body}: {said:?}"
        );
    }
    assert_eq!(store.read().n, 1);
    // It stays closed, also when the numbers look right again.
    let back = "UPDATE meta SET value = '1' WHERE key = 'head'";
    other.execute_batch(back).unwrap();
    let mut ran = false;
    let said = store.save(&cause(), |_| {
        ran = true;
        Ok(())
    });
    assert!(said.is_err() && !ran, "{said:?}");
}

#[test]
fn the_log_keeps_its_limit() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, path) = fresh(dir.path());
    let hard = 2 << 20;
    store.limits = (1 << 20, hard);
    let text = |i: usize| "x".repeat([10, 5_000, 90_000][i % 3]);
    for i in 0..120 {
        put(&store, &format!("k{}", i % 40), &text(i)).unwrap();
        assert!(log_of(&path) <= hard, "save {i}: {}", log_of(&path));
    }
    // A reader in another program keeps the log from being emptied: saves go on up to the limit, then none is half made.
    let other = Connection::open(&path).unwrap();
    other
        .execute_batch("BEGIN; SELECT count(*) FROM record")
        .unwrap();
    let full = (0..200).find_map(|i| put(&store, "a", &format!("{i}{}", text(2))).err());
    assert!(matches!(full, Some(SaveError::NotSaved(_))), "{full:?}");
    assert!(log_of(&path) <= hard, "{}", log_of(&path));
    assert_eq!(after_a_stop(&path, dir.path()), store.read());
    other.execute_batch("COMMIT").unwrap();
    put(&store, "a", "after").unwrap();
    assert!(log_of(&path) < hard / 2);
    assert_eq!(after_a_stop(&path, dir.path()), store.read());

    // A log that is gone is not an empty one.
    let (log, away) = (schema::beside(&path, "-wal"), dir.path().join("away"));
    fs::rename(&log, &away).unwrap();
    let blind = format!("{:?}", put(&store, "a", "its size cannot be read"));
    fs::rename(&away, &log).unwrap();
    assert!(blind.contains("the size of the log"), "{blind}");

    // Settling that fails again and again writes to the log each time.
    other
        .execute_batch("BEGIN; SELECT count(*) FROM record")
        .unwrap();
    let hard = log_of(&path) + 80 * 4_120;
    store.limits = (0, hard);
    *store.hook.lock().unwrap() = Some(Box::new(|t| t.commit().and(Err(error(ffi::SQLITE_IOERR)))));
    for _ in 0..100 {
        assert!(put(&store, "a", "x").is_err());
    }
    assert!(
        log_of(&path) <= hard,
        "settling: {} over {hard}",
        log_of(&path)
    );
}

/// Each save is made once to see what it really writes. Then a log with one byte less room must refuse it.
#[test]
fn every_stored_byte_is_counted_before_a_save() {
    let long = || Cause {
        why: Some("w".repeat(1 << 20)),
        ..cause()
    };
    let mut wrong = vec![];
    for (name, cause, rows, key, body, again) in [
        ("many small rows", cause(), 300, 4, 1, false),
        ("many small rows changed", cause(), 300, 4, 1, true),
        ("long keys", cause(), 300, 1_000, 1, false),
        ("large bodies", cause(), 4, 4, 400_000, false),
        ("large bodies changed", cause(), 4, 4, 400_000, true),
        ("a reason over its limit", long(), 20, 4, 1, false),
    ] {
        let save = |hard: u64| {
            let dir = tempfile::tempdir().unwrap();
            let (mut store, path) = fresh(dir.path());
            let fill = |store: &Store, digit: &str| {
                let said = store.save(&cause, |t| {
                    for i in 0..rows {
                        t.put("task", &format!("{i:0key$}"), i, None, digit.repeat(body))?;
                    }
                    Ok(())
                });
                said.is_ok()
            };
            if again {
                assert!(fill(&store, "2"));
                drop(store); // the close empties the log
                store = Store::open(&path).unwrap();
            }
            store.limits = (0, hard);
            (fill(&store, "1"), log_of(&path))
        };
        let (saved, wrote) = save(1 << 30);
        println!("{name}: saved {saved}, log {wrote}");
        // Not saved with so much room: an input over its limit, and then it must not have written.
        let counted = match saved {
            true => !save(wrote - 1).0,
            false => wrote < 100_000,
        };
        if !counted {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "not counted: {wrong:?}");

    // With the real limits the longest body can be changed again.
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = fresh(dir.path());
    for digit in ["1", "2", "3"] {
        let said = store.save(&cause(), |t| {
            t.put("task", "k", 0, None, digit.repeat(4 << 20))
        });
        assert!(said.is_ok(), "{said:?}");
    }
}

#[test]
fn no_error_names_a_record() {
    const SECRET: &str = "hunter2";
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = fresh(dir.path());
    let run = |f: fn(&mut Tx<'_>) -> Result<(), String>| store.save(&cause(), f).unwrap_err();
    let mut said = vec![
        run(|t| {
            t.put(
                SECRET,
                SECRET,
                0,
                None,
                format!("{{\"{SECRET}\": {SECRET}}}"),
            )
        }),
        run(|t| t.put("task", &SECRET.repeat(200), 0, None, "1".into())),
        run(|t| t.put(&SECRET.repeat(20), "k", 0, None, "1".into())),
        run(|t| t.put("task", "k", 0, Some(&SECRET.repeat(20)), "1".into())),
        // No such project: the error comes from SQLite.
        run(|t| t.put("task", SECRET, 0, Some(SECRET), format!("\"{SECRET}\""))),
    ];
    let why = Some(SECRET.repeat(200));
    said.push(
        store
            .save(&Cause { why, ..cause() }, |_| Ok(()))
            .unwrap_err(),
    );
    let mut words = format!("{said:?}{:?}", Store::open(&path).err());
    drop(store);
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    for path in [
        path,
        dir.path().join("none.db"),
        dir.path().join(SECRET).join("none.db"),
    ] {
        words += &Store::open(&path).err().unwrap();
    }
    assert!(!words.contains(SECRET), "{words}");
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
    const OTHER: &str = "no task database";
    for (name, bytes, says) in [
        ("newer version", with(63, 2), "version 2"),
        ("another program", with(68, 0), OTHER),
        ("another page size", with(16, 8), OTHER),
        ("no database", b"{\"version\":1}".to_vec(), "cannot be read"),
        ("empty", vec![], "cannot be read"),
        ("cut", good[..good.len() / 2].to_vec(), ""),
    ] {
        let file = dir.path().join("other.db");
        fs::write(&file, &bytes).unwrap();
        let said = Store::open(&file).err().unwrap();
        assert!(said.contains(says), "{name}: {said}");
        assert_eq!(fs::read(&file).unwrap(), bytes, "{name}");
    }
    let link = dir.path().join("link.db");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(Store::open(&link).is_err());
    assert!(Store::open(&dir.path().join("none.db")).is_err());
    assert!(!dir.path().join("none.db").exists());
    // The main file is ours, but the header that counts stands in the log.
    let newer = dir.path().join("newer.db");
    let db = Connection::open(&path).unwrap();
    for (change, says) in [
        ("PRAGMA application_id = 7", OTHER),
        (
            "PRAGMA application_id = 1314213443; PRAGMA user_version = 2",
            "version 2",
        ),
    ] {
        db.execute_batch(change).unwrap();
        for end in ["", "-wal"] {
            fs::copy(schema::beside(&path, end), schema::beside(&newer, end)).unwrap();
        }
        let both = || ["", "-wal"].map(|end| fs::read(schema::beside(&newer, end)).unwrap());
        let before = both();
        let said = Store::open(&newer).err().unwrap_or_default();
        assert!(said.contains(says), "{said}");
        assert_eq!(both(), before);
    }
    drop(db);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

pub(crate) mod copies;
mod documents;
pub(crate) mod home;
mod import;
#[cfg(feature = "measure")]
mod measure;
mod steps;
