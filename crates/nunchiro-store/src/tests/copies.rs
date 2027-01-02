//! Copies, which of them stay, and the way back from one.
use super::*;
use crate::copies::{due, too_many};
use crate::home::arriving;
use rusqlite::types::Value;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const T: i64 = 20_000 * DAY;
/// The last number of `full`.
const HEAD: i64 = 3;
thread_local! {
    /// The free bytes that the copies see, when a test sets them.
    pub(crate) static LEFT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// The next check of a copy ends with this.
    pub(crate) static CHECK: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
}

/// Every table, row by row, read without the store.
fn dump(path: &Path) -> BTreeMap<String, Vec<String>> {
    let db = Connection::open(path).unwrap();
    let tables = "SELECT name FROM sqlite_schema WHERE type = 'table'";
    let mut tables = db.prepare(tables).unwrap();
    let tables = tables.query_map([], |r| r.get::<_, String>(0)).unwrap();
    let rows = |table: String| {
        let mut rows = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let n = rows.column_count();
        let row = |r: &rusqlite::Row<'_>| {
            let all: Vec<_> = (0..n).map(|i| r.get::<_, Value>(i).unwrap()).collect();
            Ok(format!("{all:?}"))
        };
        let all: Result<Vec<_>, _> = rows.query_map([], row).unwrap().collect();
        (table, all.unwrap())
    };
    tables.map(|t| rows(t.unwrap())).collect()
}
fn names(folder: &Path) -> Vec<String> {
    let all = fs::read_dir(folder).unwrap();
    let mut all: Vec<_> = all
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}
/// A store with something in each table.
fn full(dir: &Path) -> (Store, PathBuf) {
    let (store, path) = fresh(dir);
    drop(store);
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO project VALUES ('p1', 'folder', '/p', '/p');
         INSERT INTO line VALUES ('task-archive.jsonl', 0, 'damaged', 1, 'p1', x'FF00');
         INSERT INTO to_send VALUES ('e1', 0, 'legacy', 's1', 'line', 5, 'waiting', 0);",
    )
    .unwrap();
    drop(db);
    let store = Store::open(&path).unwrap();
    put(&store, "a", "one").unwrap();
    let said = store.save(&cause(), |t| {
        t.put("task", "b", 0, None, "\"two\"".into())?;
        t.words(Words {
            at: 1,
            who: "user".into(),
            session: None,
            whose: Whose::Owner,
            kind: "task".into(),
            key: "a".into(),
            part: "note".into(),
            text: "Grüße".into(),
            heard: true,
            outside: None,
        })
    });
    assert_eq!(said, Ok(((), HEAD)));
    (store, path)
}
/// What a restored store shows: nobody knows what was sent after the copy.
fn held(state: &State) -> State {
    let mut state = state.clone();
    assert!(!state.sends.is_empty());
    Arc::make_mut(&mut state.sends)
        .values_mut()
        .for_each(|send| send.held = true);
    state
}
fn damage(path: &Path) {
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(&[7; 9000]).unwrap();
}

#[test]
fn an_unreadable_database_is_kept_and_the_last_copy_comes_back_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    assert_eq!(copies(&path), Ok(vec![]));
    assert_eq!(store.copy_at(T), Ok(Some(HEAD)));
    assert_eq!(store.copy_at(T + HOUR - 1), Ok(None));
    let saved = store.read();
    let folder = dir.path().join("nunchiro.db.copies");
    let only = format!("00000001-{T}-store-1.db.gz");
    assert_eq!(names(&folder), [only.as_str()]);
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&folder), mode(&folder.join(&only))), (0o700, 0o600));
    let mut want = tables_now(&path, dir.path());

    put(&store, "a", "after the copy").unwrap();
    // As after a stop: the log stays beside the file.
    let (db, log) = (dir.path().join("x.db"), dir.path().join("x.db-wal"));
    fs::copy(&path, &db).unwrap();
    fs::copy(schema::beside(&path, "-wal"), &log).unwrap();
    drop(store);
    fs::rename(&db, &path).unwrap();
    fs::rename(&log, schema::beside(&path, "-wal")).unwrap();
    damage(&path);
    let broken = (
        fs::read(&path).unwrap(),
        fs::read(schema::beside(&path, "-wal")).unwrap(),
    );

    assert!(Store::open(&path).is_err());
    let offer = newest_good(&path, None).unwrap().unwrap();
    assert_eq!((offer.number, offer.at), (1, T));
    assert_eq!(fs::read(&path).unwrap(), broken.0);

    let back = put_back(&path, offer.number, "store-2").unwrap();
    assert_eq!((back.head, back.at), (HEAD, T));
    let kept = back.kept.unwrap();
    let still = (
        fs::read(&kept).unwrap(),
        fs::read(schema::beside(&kept, "-wal")).unwrap(),
    );
    assert!(still == broken, "the unreadable database changed");
    assert_eq!(names(&folder), [only.as_str()]);

    let store = Store::open(&path).unwrap();
    assert_eq!(
        (store.id(), (*store.read()).clone()),
        ("store-2", held(&saved))
    );
    assert_eq!(put(&store, "a", "goes on"), Ok(HEAD + 1));
    assert_eq!(store.copy_at(T + HOUR), Ok(Some(HEAD + 1)));
    drop(store);
    // The first copy again, beside everything, to compare each table.
    let back = put_back(&path, 1, "store-3").unwrap();
    assert!(back.kept.is_some_and(|k| k != kept) && kept.exists());
    let id = want.get_mut("meta").unwrap().iter_mut();
    id.for_each(|row| *row = row.replace("store-1", "store-3"));
    let send = want.get_mut("to_send").unwrap().iter_mut();
    send.for_each(|row| *row = row.replace("waiting", "held"));
    assert_eq!(dump(&path), want);
}
/// The tables as they stand now, read from the files of the running store.
fn tables_now(path: &Path, dir: &Path) -> BTreeMap<String, Vec<String>> {
    let copy = dir.join("seen.db");
    for end in ["", "-wal"] {
        fs::copy(schema::beside(path, end), schema::beside(&copy, end)).unwrap();
    }
    dump(&copy)
}

#[test]
fn a_damaged_copy_is_not_offered_and_does_not_replace_anything() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    store.copy_at(T).unwrap();
    store.copy_at(T + HOUR).unwrap();
    store.copy_at(T + 2 * HOUR).unwrap();
    assert_eq!(
        newest_good(&path, None),
        Err("the task database is open already".into())
    );
    assert!(put_back(&path, 1, "store-2").is_err(), "a core has it");
    let saved = store.read();
    drop(store);
    let all = copies(&path).unwrap();
    // One lost its end, one has a wrong byte in the middle.
    let bytes = fs::read(&all[0].path).unwrap();
    fs::write(&all[0].path, &bytes[..bytes.len() - 9]).unwrap();
    let mut bytes = fs::read(&all[1].path).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(&all[1].path, bytes).unwrap();
    assert_eq!(newest_good(&path, None).unwrap().map(|c| c.number), Some(1));

    let before = names(dir.path());
    for (number, id) in [
        (3, "store-2"),
        (2, "store-2"),
        (9, "store-2"),
        (1, "store-1"),
        (1, ""),
    ] {
        assert!(put_back(&path, number, id).is_err(), "{number} {id:?}");
    }
    assert_eq!(names(dir.path()), before);
    assert_eq!(names(&dir.path().join("nunchiro.db.copies")).len(), 3);
    assert_eq!(Store::open(&path).unwrap().read(), saved);
}

#[test]
fn a_newer_database_is_not_replaced_and_a_lost_one_can_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    store.copy_at(T).unwrap();
    let saved = store.read();
    drop(store);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA user_version = 2; PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    drop(db);
    let newer = fs::read(&path).unwrap();
    let said = put_back(&path, 1, "store-2").unwrap_err();
    assert!(said.contains("another version"), "{said}");
    assert_eq!(fs::read(&path).unwrap(), newer);

    fs::remove_file(&path).unwrap();
    // A log without its file is kept too: beside the new file SQLite would read it.
    fs::write(schema::beside(&path, "-wal"), "old log").unwrap();
    let kept = put_back(&path, 1, "store-2").unwrap().kept.unwrap();
    assert_eq!(fs::read(schema::beside(&kept, "-wal")).unwrap(), b"old log");
    assert_eq!(*Store::open(&path).unwrap().read(), held(&saved));
}

#[test]
fn no_copy_inside_a_save_or_of_a_database_that_another_program_changed() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    let inside = store.save(&cause(), |t| {
        t.put("task", "c", 0, None, "1".into())?;
        assert!(store.copy_at(T).is_err());
        Ok(())
    });
    assert_eq!(inside, Ok(((), HEAD + 1)));
    let db = Connection::open(&path).unwrap();
    db.execute_batch("UPDATE meta SET value = '9' WHERE key = 'head'")
        .unwrap();
    assert!(store.copy_at(T).is_err());
    assert_eq!(copies(&path), Ok(vec![]));
    assert_eq!(names(&dir.path().join("nunchiro.db.copies")).len(), 0);
}

/// Time runs for 60 days with a look each ten minutes.
#[test]
fn copies_come_each_hour_for_two_weeks_then_daily_and_old_ones_go() {
    let mut all: Vec<StoreCopy> = vec![];
    let (mut made, mut number) = (vec![], 0);
    for now in (T..T + 60 * DAY).step_by(600_000) {
        if !due(&all, now) {
            continue;
        }
        number += 1;
        made.push((now - T) / DAY);
        let path = PathBuf::new();
        all.insert(
            0,
            StoreCopy {
                store: "s".into(),
                number,
                at: now,
                path,
            },
        );
        let gone: Vec<u64> = too_many(&all).iter().map(|c| c.number).collect();
        all.retain(|c| !gone.contains(&c.number));
        assert_eq!(all[0].number, number);
        let days: std::collections::BTreeSet<i64> = all.iter().map(|c| (c.at - T) / DAY).collect();
        let want = (now - T) / DAY + 1;
        assert_eq!(days.len() as i64, want.min(30), "days at {want}");
        assert!(all.len() >= (number as usize).min(24) && all.len() <= 54);
    }
    let on = |day| made.iter().filter(|d| **d == day).count();
    assert_eq!((on(0), on(13), on(15), on(20), on(59)), (24, 24, 1, 1, 1));

    // The clock goes back a year: a copy comes at once, and the new ones stay.
    let now = T - 365 * DAY;
    assert!(due(&all, now));
    let path = PathBuf::new();
    all.insert(
        0,
        StoreCopy {
            store: "s".into(),
            number: number + 1,
            at: now,
            path,
        },
    );
    assert!(too_many(&all).iter().all(|c| c.number != number + 1));
    assert!(!due(&all, now + HOUR - 1) && due(&all, now + HOUR));
}

/// Each of these passes the check of SQLite itself. A start refuses it, so it must not count as a copy.
#[test]
fn what_a_start_refuses_is_no_good_copy() {
    let damages = [
        "DROP TABLE line",
        "DROP TABLE to_send",
        "DELETE FROM meta WHERE key = 'complete_from'",
        "PRAGMA foreign_keys = OFF; DELETE FROM project",
        "DELETE FROM change WHERE n = 2",
        "UPDATE words SET n = 1",
        "UPDATE words SET n = 9",
        "UPDATE record SET n = 9 WHERE key = 'a'",
        "UPDATE record SET n = 1 WHERE key = 'b'",
        "DELETE FROM save WHERE id = 1",
    ];
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = full(dir.path());
    let good = dir.path().join("good.db");
    store.copy(&good).unwrap();
    assert_eq!(check_copy(&good), Ok(("store-1".into(), HEAD)));
    for (i, damage) in damages.into_iter().enumerate() {
        let bad = dir.path().join(format!("bad{i}.db"));
        fs::copy(&good, &bad).unwrap();
        Connection::open(&bad)
            .unwrap()
            .execute_batch(damage)
            .unwrap();
        assert!(check_copy(&bad).is_err(), "{damage}");
        assert!(Store::open(&bad).is_err(), "{damage}");
    }
}

/// A full disk is its own answer: an older and smaller copy would lose work for nothing.
#[test]
fn without_space_no_copy_is_called_bad_and_no_older_one_is_offered() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    store.copy_at(T).unwrap();
    for i in 0..40 {
        put(&store, &format!("big{i}"), &"x".repeat(100_000)).unwrap();
    }
    store.copy_at(T + HOUR).unwrap();
    LEFT.set(Some(3 << 20));
    let said = store.copy_at(T + 2 * HOUR).unwrap_err();
    assert!(said.starts_with("not enough space"), "{said}");
    drop(store);
    let before = names(dir.path());
    for said in [
        newest_good(&path, None).map(drop).unwrap_err(),
        put_back(&path, 2, "store-2").map(drop).unwrap_err(),
    ] {
        assert!(
            said.starts_with("not enough space for the copy: it needs 5 MB"),
            "{said}"
        );
    }
    assert_eq!(names(dir.path()), before);
    LEFT.set(None);
    assert_eq!(newest_good(&path, None).unwrap().unwrap().number, 2);
    // A damaged newest one is passed over, also when its end names a huge size.
    let newest = &copies(&path).unwrap()[0].path;
    let bytes = fs::read(newest).unwrap();
    fs::write(newest, &bytes[..bytes.len() / 2]).unwrap();
    LEFT.set(Some(3 << 20));
    assert_eq!(newest_good(&path, None).unwrap().unwrap().number, 1);
    LEFT.set(None);
}

#[test]
fn a_linked_folder_of_copies_is_refused_before_anything_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    store.copy_at(T).unwrap();
    let (folder, other) = (
        dir.path().join("nunchiro.db.copies"),
        dir.path().join("other"),
    );
    fs::rename(&folder, &other).unwrap();
    fs::write(other.join("work.db"), "of somebody else").unwrap();
    std::os::unix::fs::symlink(&other, &folder).unwrap();
    let before = names(&other);
    assert!(store.copy_at(T + DAY).is_err());
    drop(store);
    assert!(newest_good(&path, None).is_err() && put_back(&path, 1, "store-2").is_err());
    assert_eq!(names(&other), before);
}

/// The limits of the history take rows away from below. What they leave is a good store.
#[test]
fn a_history_that_was_cleaned_still_opens() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    drop(store);
    let db = Connection::open(&path).unwrap();
    // Number 1 went, number 2 stays for good below the line.
    db.execute_batch(
        "DELETE FROM change WHERE n = 1; DELETE FROM save WHERE id = 1;
         UPDATE meta SET value = '3' WHERE key = 'complete_from'",
    )
    .unwrap();
    drop(db);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.copy_at(T), Ok(Some(HEAD)));
    assert_eq!(put(&store, "a", "goes on"), Ok(HEAD + 1));
    drop(store);
    assert_eq!(newest_good(&path, None).unwrap().unwrap().number, 1);
    assert!(Store::open(&path).is_ok());
}

/// A disk that gets full during the check, or that cannot be read, says nothing about the copy.
#[test]
fn an_error_of_this_mac_during_the_check_offers_no_older_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (store, path) = full(dir.path());
    store.copy_at(T).unwrap();
    put(&store, "a", "later").unwrap();
    store.copy_at(T + HOUR).unwrap();
    drop(store);
    for code in [ffi::SQLITE_FULL, ffi::SQLITE_IOERR_READ, ffi::SQLITE_NOMEM] {
        let e = schema::plain("the copy cannot be read", &error(code));
        CHECK.set(Some(e.clone()));
        assert_eq!(newest_good(&path, None), Err(e.clone()));
        CHECK.set(Some(e.clone()));
        assert_eq!(put_back(&path, 2, "store-2"), Err(e));
    }
    for code in [ffi::SQLITE_CORRUPT, ffi::SQLITE_NOTADB, ffi::SQLITE_ERROR] {
        CHECK.set(Some(schema::plain("the copy cannot be read", &error(code))));
        assert_eq!(newest_good(&path, None).unwrap().unwrap().number, 1);
    }
    assert_eq!(newest_good(&path, None).unwrap().unwrap().number, 2);
}

/// A packed copy as another Mac sends it, and what that Mac says of it.
fn sent(dir: &Path, at: i64) -> (Vec<u8>, Told) {
    let (store, path) = full(dir);
    store.copy_at(at).unwrap();
    let bytes = fs::read(&copies(&path).unwrap()[0].path).unwrap();
    let told = Told {
        at,
        bytes: bytes.len() as u64,
        store: store.id().into(),
        head: HEAD,
    };
    (bytes, told)
}
fn take(home: &Path, source: &str, bytes: &[u8], told: &Told) -> Result<(), String> {
    let mut coming = arriving(home, source, told.clone())?;
    for piece in bytes.chunks(1000) {
        coming.add(piece)?;
    }
    coming.finish()
}
fn of_mac(home: &Path, source: &str) -> PathBuf {
    home.join("nunchiro.db.from")
        .join(source)
        .join("nunchiro.db")
}

#[test]
fn a_copy_of_another_mac_is_kept_as_an_own_one() {
    let dir = tempfile::tempdir().unwrap();
    let (bytes, told) = sent(dir.path(), T);
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    take(home, "m1", &bytes, &told).unwrap();
    // Its answer was lost, so it comes again.
    take(home, "m1", &bytes, &told).unwrap();
    let db = of_mac(home, "m1");
    let all = copies(&db).unwrap();
    assert_eq!((all.len(), all[0].number, all[0].at), (1, 1, T));
    assert_eq!(fs::read(&all[0].path).unwrap(), bytes);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&all[0].path), 0o600);
    for folder in all[0].path.ancestors().skip(1).take(3) {
        assert_eq!(mode(folder), 0o700, "{folder:?}");
    }
    for day in 1..40 {
        let told = Told {
            at: T + day * DAY,
            ..told.clone()
        };
        take(home, "m1", &bytes, &told).unwrap();
    }
    assert_eq!(newest_good(&db, None).unwrap().unwrap().number, 40);
    assert_eq!(copies(&db).unwrap().len(), 30);
    assert!(!of_mac(home, "m2").exists());
}

/// Nothing of it stays, and what was there stays.
#[test]
fn a_copy_that_is_not_the_announced_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (bytes, told) = sent(dir.path(), T);
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    take(home, "m1", &bytes, &told).unwrap();
    let before = names(&of_mac(home, "m1").with_extension("db.copies"));
    let refused = |bytes: &[u8], told: Told, why: &str| {
        let said = take(home, "m1", bytes, &told).unwrap_err();
        assert!(said.contains(why), "{said}");
        let after = names(&of_mac(home, "m1").with_extension("db.copies"));
        assert_eq!(after, before, "{why}");
    };
    let later = Told {
        at: T + DAY,
        ..told
    };
    let (long, short) = ([&bytes[..], &[0]].concat(), &bytes[..bytes.len() - 1]);
    refused(&long, later.clone(), "longer than announced");
    refused(short, later.clone(), "not complete");
    let mut bad = bytes.clone();
    bad[200] ^= 1;
    refused(&bad, later.clone(), "damaged");
    let head = HEAD + 1;
    refused(
        &bytes,
        Told {
            head,
            ..later.clone()
        },
        "not the one",
    );
    let store = "other".to_string();
    refused(
        &bytes,
        Told {
            store,
            ..later.clone()
        },
        "not the one",
    );
    CHECK.set(Some(
        "the task database has version 2, this build reads 1".into(),
    ));
    refused(&bytes, later.clone(), "has version 2");
    for left in [5 << 30, (5 << 30) + later.bytes] {
        LEFT.set(Some(left));
        refused(&bytes, later.clone(), "not enough space");
    }
    LEFT.set(None);
}

#[test]
fn no_fifth_mac_and_no_link_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let (bytes, told) = sent(dir.path(), T);
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    for source in ["m1", "m2", "m3", "m4"] {
        take(home, source, &bytes, &told).unwrap();
    }
    let said = take(home, "m5", &bytes, &told).unwrap_err();
    assert!(said.contains("4 other Macs"), "{said}");
    take(home, "m4", &bytes, &told).unwrap();
    let (from, away) = (home.join("nunchiro.db.from"), dir.path().join("away"));
    fs::remove_dir_all(from.join("m4")).unwrap();
    fs::create_dir(&away).unwrap();
    std::os::unix::fs::symlink(&away, from.join("m4")).unwrap();
    assert!(take(home, "m4", &bytes, &told).is_err());
    fs::remove_dir_all(&from).unwrap();
    std::os::unix::fs::symlink(&away, &from).unwrap();
    assert!(take(home, "m1", &bytes, &told).is_err());
    assert_eq!(fs::read_dir(&away).unwrap().count(), 0);
}

/// The same time and another store: both stay, and each has its own newest and its own number of copies.
#[test]
fn copies_of_two_stores_never_count_for_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let (bytes, told) = sent(dir.path(), T);
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    take(home, "m1", &bytes, &told).unwrap();
    // The other Mac restored it, so it has a new store now.
    let (first, path) = (told.store.as_str(), dir.path().join("nunchiro.db"));
    put_back(&path, 1, "store-2").unwrap();
    let store = Store::open(&path).unwrap();
    let head = store.read().n;
    assert!(
        store.copy_at(T + 1).unwrap().is_some(),
        "its first one at once"
    );
    drop(store);
    let all = copies(&path).unwrap();
    let good = |store| newest_good(&path, Some(store)).unwrap().map(|c| c.number);
    assert_eq!(
        (good("store-2"), good(first), good("none")),
        (Some(2), Some(1), None)
    );
    let second = fs::read(&all[0].path).unwrap();
    for day in 0..40 {
        let told = Told {
            at: T + day * DAY,
            bytes: second.len() as u64,
            store: "store-2".into(),
            head,
        };
        take(home, "m1", &second, &told).unwrap();
    }
    let all = copies(&of_mac(home, "m1")).unwrap();
    let old: Vec<_> = all.iter().filter(|c| c.store == first).collect();
    assert_eq!((old.len(), all.len()), (1, 31));
    assert_eq!(fs::read(&old[0].path).unwrap(), bytes);
    let bad = Told {
        store: "../x".into(),
        ..told.clone()
    };
    assert!(take(home, "m1", &bytes, &bad).is_err());

    // The same time in one store, but another file: it never takes the name of the first.
    let mut plain = vec![];
    flate2::read::GzDecoder::new(&bytes[..])
        .read_to_end(&mut plain)
        .unwrap();
    let mut other = flate2::write::GzEncoder::new(vec![], flate2::Compression::none());
    other.write_all(&plain).unwrap();
    let other = other.finish().unwrap();
    let told = Told {
        bytes: other.len() as u64,
        ..told
    };
    take(
        home,
        "m2",
        &bytes,
        &Told {
            bytes: bytes.len() as u64,
            ..told.clone()
        },
    )
    .unwrap();
    take(home, "m2", &other, &told).unwrap();
    let all = copies(&of_mac(home, "m2")).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(fs::read(&all[1].path).unwrap(), bytes);
}

/// What a stop left of the last try holds the space that the next one needs.
#[test]
fn a_new_try_takes_the_rest_of_the_last_one_away_first() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (bytes, told) = sent(dir.path(), T);
    take(home.path(), "m1", &bytes, &told).unwrap();
    let rest = of_mac(home.path(), "m1")
        .with_extension("db.copies")
        .join("arriving.gz");
    fs::write(&rest, "rest").unwrap();
    LEFT.set(Some(0));
    assert!(take(home.path(), "m1", &bytes, &told).is_err());
    LEFT.set(None);
    assert!(!rest.exists());
}
