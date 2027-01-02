use super::{import::home as old_home, put};
use crate::{OldFiles, Store, home::*};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::Command,
};

const STEPS: [&str; 9] = [
    "marked", "imported", "checked", "named", "lock", "link", "record", "folder", "moved",
];
/// Ends this process with signal 9 when the stop test asked for it here.
pub(crate) fn step(name: &str) {
    if std::env::var("STORE_STOP").is_ok_and(|at| at == name) {
        unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
        // The signal can come a moment later.
        loop {
            std::thread::park();
        }
    }
}
/// A home as an app from before the database leaves it.
fn home(dir: &Path) -> OldFiles {
    let from = old_home(dir);
    fs::write(from.home.join("core.lock"), "").unwrap();
    fs::write(from.home.join("core.start.json"), "{}").unwrap();
    from
}
/// The names and a digest of each file, so that a failure names only what changed.
fn files(home: &Path) -> BTreeMap<PathBuf, u64> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let folders = [home.into(), home.join("roads"), home.join("packages")];
    let all = folders.iter().flat_map(|f| fs::read_dir(f).unwrap());
    let all = all.map(|e| e.unwrap().path()).filter(|p| p.is_file());
    all.map(|p| {
        let mut digest = DefaultHasher::new();
        fs::read(&p).unwrap().hash(&mut digest);
        (p, digest.finish())
    })
    .collect()
}
/// What an older app does first: its lock without a link, then its start record. True: it would go on.
fn an_older_app_starts(home: &Path) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    let mut lock = fs::OpenOptions::new();
    let lock = lock.create(true).truncate(false).write(true);
    let lock = lock
        .custom_flags(libc::O_NOFOLLOW)
        .open(home.join("core.lock"));
    let side = home.join("record.tmp");
    fs::write(&side, "{}").unwrap();
    let record = fs::rename(&side, home.join("core.start.json"));
    let _ = fs::remove_file(side);
    lock.is_ok() && record.is_ok()
}
fn moved(dir: &Path) -> OldFiles {
    let from = home(dir);
    assert_eq!(prepare(&from, "store-1"), finish(&from));
    from
}

#[test]
fn a_moved_home_opens_its_database_and_keeps_an_older_app_out() {
    let dir = tempfile::tempdir().unwrap();
    let from = home(dir.path());
    let (home, before) = (&from.home, files(&from.home));
    assert!(start(home).unwrap().is_none());
    assert_eq!(files(home), before, "a home of today is not touched");
    assert!(finish(&from).is_err(), "nothing is prepared");

    let counts = prepare(&from, "store-1").unwrap();
    assert_eq!(counts["records task"], 3);
    assert_eq!(finish(&from), Ok(counts));
    let (mut left, mut after) = (before.clone(), files(home));
    left.remove(&home.join("core.start.json"));
    after.retain(|path, _| left.contains_key(path));
    assert_eq!(after, left, "the old files stay");
    assert!(!an_older_app_starts(home));
    // A copy that follows links makes a plain lock of it.
    let plain = dir.path().join("plain");
    let copied = Command::new("cp").arg("-RL").args([home, &plain]).status();
    assert!(copied.unwrap().success() && !an_older_app_starts(&plain));
    for home in [home, &plain] {
        let store = start(home).unwrap().unwrap();
        assert!(
            fs::symlink_metadata(home.join("core.lock"))
                .unwrap()
                .is_symlink()
        );
        put(&store, "t9", "new").unwrap();
    }
    assert!(prepare(&from, "store-2").is_err(), "a second move");
    assert!(
        start(home)
            .unwrap()
            .unwrap()
            .read()
            .get("task", "t9")
            .is_some()
    );
    assert_eq!(record_path(home), home.join("core.v2.start.json"));
}

/// Each wrong state stops the start, and every file stays as it is.
#[test]
fn a_start_refuses_what_it_does_not_know() {
    type Break = fn(&Path);
    let cases: [(&str, Break); 8] = [
        ("store.state is missing", |h| {
            fs::remove_file(h.join("store.state")).unwrap()
        }),
        ("store.state is missing", |h| {
            for name in ["store.state", "nunchiro.db"] {
                fs::remove_file(h.join(name)).unwrap();
            }
        }),
        ("store.state cannot be read", |h| {
            fs::write(h.join("store.state"), "{").unwrap()
        }),
        ("another version", |h| {
            edit(h, "\"schema\":1", "\"schema\":2")
        }),
        ("not the one that was used last", |h| {
            edit(h, "store-1", "store-2")
        }),
        ("was saved already", |h| {
            let n = start(h).unwrap().unwrap().read().n;
            known_head(h, n + 1).unwrap()
        }),
        ("no task database", |h| {
            fs::write(h.join("nunchiro.db"), [7; 9000]).unwrap()
        }),
        ("cannot be read", |h| {
            fs::remove_file(h.join("nunchiro.db")).unwrap()
        }),
    ];
    for (i, (says, broken)) in cases.into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let home = moved(dir.path()).home;
        let store = start(&home).unwrap().unwrap();
        put(&store, "t9", "new").unwrap();
        drop(store);
        broken(&home);
        let before = files(&home);
        assert!(open(&home).is_err(), "case {i}");
        let e = start(&home).err().unwrap();
        assert!(e.contains(says), "case {i}: {e}");
        assert_eq!(files(&home), before, "case {i}");
        assert!(!an_older_app_starts(&home), "case {i}");
    }
}
fn edit(home: &Path, from: &str, to: &str) {
    let path = home.join("store.state");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from));
    fs::write(path, text.replace(from, to)).unwrap();
}

/// Its log would stay under the side name, and the database would lose what stands there.
#[test]
fn a_database_that_another_program_reads_is_not_moved() {
    let dir = tempfile::tempdir().unwrap();
    let from = home(dir.path());
    let counts = prepare(&from, "store-1").unwrap();
    let side = from.home.join("nunchiro.db.new");
    let reader = rusqlite::Connection::open(&side).unwrap();
    let writes = "BEGIN; UPDATE meta SET value = value + 1 WHERE key = 'settled'; COMMIT; BEGIN; SELECT count(*) FROM meta;";
    reader.execute_batch(writes).unwrap();
    assert!(
        finish(&from)
            .unwrap_err()
            .contains("has the new database open")
    );
    drop(reader);
    assert_eq!(finish(&from), Ok(counts));
}

#[test]
fn the_known_number_only_rises() {
    let dir = tempfile::tempdir().unwrap();
    let home = moved(dir.path()).home;
    let store = start(&home).unwrap().unwrap();
    for key in ["a", "b", "c"] {
        put(&store, key, "x").unwrap();
    }
    let last = store.read().n;
    drop(store);
    for n in [last, 1] {
        known_head(&home, n).unwrap();
        assert!(
            fs::read_to_string(home.join("store.state"))
                .unwrap()
                .contains(&format!("\"head\":{last},"))
        );
    }
    assert!(start(&home).unwrap().is_some());
}

/// Without a state that can be read, too.
#[test]
fn a_copy_that_was_put_back_counts_from_then_on() {
    let dir = tempfile::tempdir().unwrap();
    let home = moved(dir.path()).home;
    let copy = dir.path().join("copy.db");
    let store = start(&home).unwrap().unwrap();
    let head = store.copy(&copy).unwrap();
    put(&store, "t9", "new").unwrap();
    known_head(&home, head + 1).unwrap();
    drop(store);
    fs::write(home.join("store.state"), "{").unwrap();
    for end in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(home.join(format!("nunchiro.db{end}")));
    }
    let head = crate::restore(&copy, &home.join("nunchiro.db"), "store-2").unwrap();
    assert!(start(&home).is_err(), "the state is not written yet");
    restored(&home, "store-2", head).unwrap();
    assert_eq!(start(&home).unwrap().unwrap().id(), "store-2");
}

/// A stop at each place of the move, three times: the next start uses either the files as they were or the whole database.
#[test]
fn a_stop_leaves_the_files_or_the_whole_database() {
    for at in STEPS.iter().cycle().take(STEPS.len() * 3) {
        let dir = tempfile::tempdir().unwrap();
        let from = home(dir.path());
        let before = files(&from.home);
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::home::the_process_that_is_stopped"])
            .env("STORE_STOP", at)
            .env("STORE_DIR", dir.path())
            .output()
            .unwrap();
        assert_eq!(
            child.status.signal(),
            Some(libc::SIGKILL),
            "{at}: {child:?}"
        );
        let lock = lock_path(&from.home);
        assert!(lock.is_file(), "{at}");
        let store = start(&from.home).unwrap();
        assert_eq!(store.is_some(), *at == "moved", "{at}");
        if let Some(store) = store {
            assert_eq!(store.read().get("task", "t1").unwrap().n, 0);
            put(&store, "t9", "new").unwrap();
            assert!(!an_older_app_starts(&from.home), "{at}");
        } else {
            assert_eq!(files(&from.home), before, "{at}");
            assert!(an_older_app_starts(&from.home), "{at}");
            assert_eq!(
                prepare(&from, "store-1"),
                finish(&from),
                "{at}: a second try"
            );
        }
        assert!(!from.home.join("store.moving").exists(), "{at}");
    }
}
/// Only the stop test gives it a folder, in a process of its own.
#[test]
fn the_process_that_is_stopped() {
    let Some(dir) = std::env::var_os("STORE_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    // The files stand there already; writing them again gives the same bytes.
    let from = home(&dir);
    prepare(&from, "store-1").unwrap();
    finish(&from).unwrap();
}

/// A stop after each rename of a restore: the next start refuses, the next try ends it, and what was kept opens with the
/// saves that stood only in its log.
#[test]
fn a_stop_in_a_restore_keeps_the_file_and_its_log_together() {
    for at in ["aside", "aside-wal", "aside-shm", "back"] {
        let dir = tempfile::tempdir().unwrap();
        let home = moved(dir.path()).home;
        let store = start(&home).unwrap().unwrap();
        store.copy_when_due().unwrap();
        put(&store, "late", "only in the log").unwrap();
        // As after a forced quit: the log stays beside the file.
        let database = home.join("nunchiro.db");
        let log = home.join("nunchiro.db-wal");
        let (a, b) = (fs::read(&database).unwrap(), fs::read(&log).unwrap());
        drop(store);
        fs::write(&database, a).unwrap();
        fs::write(&log, b).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::home::the_restore_that_is_stopped"])
            .env("STORE_STOP", at)
            .env("STORE_DIR", &home)
            .output()
            .unwrap();
        assert_eq!(
            child.status.signal(),
            Some(libc::SIGKILL),
            "{at}: {child:?}"
        );
        assert!(start(&home).is_err(), "{at}");
        let copy = offer(&home).unwrap().unwrap();
        let back = put_back(&home, copy.number, "store-3").unwrap();
        assert!(
            start(&home)
                .unwrap()
                .unwrap()
                .read()
                .get("task", "late")
                .is_none()
        );
        // After "back" the database of the first try was kept too.
        let kept = fs::read_dir(&home).unwrap().map(|e| e.unwrap().path());
        let kept: Vec<PathBuf> = kept
            .filter(|p| {
                p.to_str().unwrap().contains(".kept-")
                    && p.to_str().unwrap().ends_with(|c: char| c.is_ascii_digit())
            })
            .collect();
        assert_eq!(
            kept.len(),
            if at == "back" { 2 } else { 1 },
            "{at}: {kept:?}"
        );
        assert!(
            kept.iter()
                .any(|k| k.file_name() == back.kept.as_ref().unwrap().file_name()),
            "{at}"
        );
        let late = |p: &PathBuf| Store::open(p).unwrap().read().get("task", "late").is_some();
        assert_eq!(kept.iter().filter(|p| late(p)).count(), 1, "{at}");
        assert!(!home.join("nunchiro.db.copies/moving").exists(), "{at}");
    }
}
/// Only the stop test of the restore gives it a folder, in a process of its own.
#[test]
fn the_restore_that_is_stopped() {
    let Some(home) = std::env::var_os("STORE_DIR") else {
        return;
    };
    let _ = put_back(Path::new(&home), 1, "store-2");
}

/// The disk of the old Mac is lost: its copy comes from another Mac, and the new home has nothing yet.
#[test]
fn a_copy_from_a_file_makes_a_new_home() {
    let dir = tempfile::tempdir().unwrap();
    let old = moved(dir.path()).home;
    let store = start(&old).unwrap().unwrap();
    let head = store.copy_when_due().unwrap().unwrap();
    drop(store);
    let all = crate::copies(&old.join("nunchiro.db")).unwrap();
    let file = dir.path().join("from-the-other-mac.gz");
    fs::copy(&all[0].path, &file).unwrap();
    let home = dir.path().join("new");
    fs::create_dir(&home).unwrap();
    fs::write(home.join("core.lock"), "").unwrap();

    let bytes = fs::read(&file).unwrap();
    fs::write(&file, &bytes[..bytes.len() - 9]).unwrap();
    let said = put_back_file(&home, &file, "store-2").unwrap_err();
    assert!(said.contains("damaged"), "{said}");
    assert!(start(&home).unwrap().is_none(), "the home still starts");
    fs::write(&file, &bytes).unwrap();

    fs::write(home.join("ledger.json"), "{}").unwrap();
    let said = put_back_file(&home, &file, "store-2").unwrap_err();
    assert!(said.contains("has tasks already (ledger.json)"), "{said}");
    fs::remove_file(home.join("ledger.json")).unwrap();

    let back = put_back_file(&home, &file, "store-2").unwrap();
    assert_eq!((back.head, back.kept), (head, None));
    assert!(back.at > 0);
    let store = start(&home).unwrap().unwrap();
    assert_eq!((store.id(), store.read().n), ("store-2", head));
    assert!(!an_older_app_starts(&home));
    drop(store);

    // A home that uses its database takes a file too, and keeps the one of before.
    fs::write(home.join("nunchiro.db"), "damaged").unwrap();
    let back = put_back_file(&home, &all[0].path, "store-3").unwrap();
    assert_eq!(back.at, all[0].at);
    assert_eq!(fs::read_to_string(back.kept.unwrap()).unwrap(), "damaged");
    assert_eq!(start(&home).unwrap().unwrap().id(), "store-3");
}

/// The first try stopped between the two halves of keeping older apps out.
#[test]
fn a_second_try_from_a_file_still_keeps_an_older_app_out() {
    let dir = tempfile::tempdir().unwrap();
    let old = moved(dir.path()).home;
    start(&old).unwrap().unwrap().copy_when_due().unwrap();
    let copy = &crate::copies(&old.join("nunchiro.db")).unwrap()[0].path;
    let home = dir.path().join("new");
    fs::create_dir(&home).unwrap();
    fs::write(home.join("core.lock"), "").unwrap();
    fs::hard_link(home.join("core.lock"), home.join("core.v2.lock")).unwrap();
    put_back_file(&home, copy, "store-2").unwrap();
    assert!(!an_older_app_starts(&home));
    assert_eq!(start(&home).unwrap().unwrap().id(), "store-2");
}

#[test]
fn a_state_file_that_cannot_be_read_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let home = moved(dir.path()).home;
    start(&home).unwrap().unwrap().copy_when_due().unwrap();
    for (id, from_file) in [("store-2", false), ("store-3", true)] {
        fs::write(home.join("store.state"), format!("{{ {id}")).unwrap();
        let back = match from_file {
            false => put_back(&home, 1, id),
            true => {
                let copy = crate::copies(&home.join("nunchiro.db")).unwrap();
                put_back_file(&home, &copy[0].path, id)
            }
        };
        let kept = crate::schema::beside(&back.unwrap().kept.unwrap(), ".state");
        assert_eq!(fs::read_to_string(kept).unwrap(), format!("{{ {id}"));
        assert_eq!(start(&home).unwrap().unwrap().id(), id);
    }
}
