use super::*;
use std::os::unix::fs::PermissionsExt;

struct Home(PathBuf);
impl Home {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-latch-{tag}-{}",
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_stop_is_on_disk_and_scopes_cover_only_their_own() {
    let h = Home::new("scopes");
    assert!(!covers(&h.0, "s1", "com.apple.TextEdit"));
    set(
        &h.0,
        &[
            LatchScope::Session("s1".into()),
            LatchScope::App("com.apple.TextEdit".into()),
        ],
    )
    .unwrap();
    // Nothing is cached: what a restarted core reads is what these calls read.
    assert!(covers(&h.0, "s1", "com.apple.Preview"));
    assert!(covers(&h.0, "s2", "COM.apple.textedit"));
    assert!(!covers(&h.0, "s2", "com.apple.Preview"));
    assert!(!all_stopped(&h.0));
    forget_session(&h.0, "s1");
    assert!(!covers(&h.0, "s1", "com.apple.Preview"));
    set(&h.0, &[LatchScope::All]).unwrap();
    assert!(all_stopped(&h.0) && covers(&h.0, "s9", "any"));
    resume(&h.0).unwrap();
    assert!(!covers(&h.0, "s1", "com.apple.TextEdit"));
}

#[test]
fn an_unreadable_latch_is_stopped_until_resume() {
    let h = Home::new("corrupt");
    let path = h.0.join(LATCH_FILE);
    let private = |bytes: &[u8]| {
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    for bad in [
        &b""[..],
        b"{",
        b"[]",
        br#"{"version":2,"scopes":[]}"#,
        br#"{"version":1}"#,
        br#"{"version":1,"scopes":[{"scope":"later","id":"x"}]}"#,
        br#"{"version":1,"scopes":[],"more":1}"#,
    ] {
        private(bad);
        assert!(all_stopped(&h.0), "{}", String::from_utf8_lossy(bad));
    }
    private(br#"{"version":1,"scopes":[]}"#);
    assert!(!all_stopped(&h.0));
    // Another user could write it: not trusted to say "go".
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(all_stopped(&h.0));
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("/dev/null", &path).unwrap();
    assert!(all_stopped(&h.0));
    // A stop added to an unreadable file keeps "everything", and a resume repairs the file.
    private(b"{");
    set(&h.0, &[LatchScope::Session("s1".into())]).unwrap();
    assert!(all_stopped(&h.0));
    private(b"{");
    resume(&h.0).unwrap();
    assert!(!all_stopped(&h.0));
}

#[test]
fn a_helper_marker_is_a_stop_before_and_after_it_is_taken() {
    let h = Home::new("marker");
    assert_eq!(take_marker(&h.0), None);
    std::fs::write(h.0.join(MARKER_FILE), b"hotkey\n").unwrap();
    assert!(all_stopped(&h.0), "a waiting marker already counts");
    assert_eq!(take_marker(&h.0), Some(Ok(())));
    assert!(!h.0.join(MARKER_FILE).exists());
    assert!(all_stopped(&h.0), "the latch file holds it now");
    assert_eq!(take_marker(&h.0), None);
    resume(&h.0).unwrap();
    assert!(!all_stopped(&h.0));
    // A resume also answers a marker nobody took yet.
    std::fs::write(h.0.join(MARKER_FILE), b"menu_bar\n").unwrap();
    resume(&h.0).unwrap();
    assert!(!all_stopped(&h.0));
}

#[test]
fn a_stop_that_cannot_be_saved_still_holds_and_resume_fails_closed() {
    let h = Home::new("readonly");
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    let told = set(&h.0, &[LatchScope::All]).unwrap_err();
    assert!(told.contains("hands_stopped: not saved"), "{told}");
    assert!(all_stopped(&h.0));
    assert!(resume(&h.0).is_err());
    assert!(all_stopped(&h.0));
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    resume(&h.0).unwrap();
    assert!(!all_stopped(&h.0));
}

#[test]
fn many_single_stops_become_everything() {
    let h = Home::new("many");
    let many: Vec<_> = (0..=SCOPES_MAX)
        .map(|n| LatchScope::Session(format!("s{n}")))
        .collect();
    set(&h.0, &many).unwrap();
    assert_eq!(scopes(&h.0), vec![LatchScope::All]);
}

/// A stop that never reached the disk is forgotten with its chat too.
#[test]
fn a_closed_chats_stop_goes_from_memory_too() {
    let h = Home::new("unsaved-session");
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    set(
        &h.0,
        &[
            LatchScope::Session("s1".into()),
            LatchScope::Session("s2".into()),
        ],
    )
    .unwrap_err();
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(covers(&h.0, "s1", "any") && covers(&h.0, "s2", "any"));
    forget_session(&h.0, "s1");
    assert!(!covers(&h.0, "s1", "any"));
    assert!(covers(&h.0, "s2", "any"), "another chat's stop stays");
}

/// A stop of one chat that is not on disk shuts all of Hands, not only that chat: it would not outlive this core. A
/// save that works later, or the owner's resume, opens the rest again.
#[test]
fn a_stop_that_is_not_saved_shuts_everything_until_it_is_saved() {
    let h = Home::new("shut");
    assert!(matches!(standing(&h.0), Standing::Stops(s) if s.is_empty()));
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    set(&h.0, &[LatchScope::Session("s1".into())]).unwrap_err();
    let Standing::Shut(why) = standing(&h.0) else {
        panic!("an unsaved stop must shut everything");
    };
    assert!(why.contains("hands_stopped: not saved"), "{why}");
    assert!(!all_stopped(&h.0), "it is not a stop of everything");

    // The disk works again: the next look after the wait saves it, and only the chat stays stopped.
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::thread::sleep(RETRY + std::time::Duration::from_millis(50));
    assert!(
        matches!(standing(&h.0), Standing::Stops(s) if s == [LatchScope::Session("s1".into())])
    );
    assert_eq!(read(&h.0), Some(vec![LatchScope::Session("s1".into())]));

    // A marker of the helper that waits shuts everything too.
    std::fs::write(h.0.join(MARKER_FILE), b"hotkey\n").unwrap();
    assert!(matches!(standing(&h.0), Standing::Shut(_)));
    resume(&h.0).unwrap();
    assert!(matches!(standing(&h.0), Standing::Stops(s) if s.is_empty()));
}

/// A Stop arriving while `resume` holds the disk writer must NEVER be discarded when `resume` finishes.
#[test]
fn concurrent_resume_does_not_discard_newer_stop() {
    let h = Home::new("resume-race");
    set(&h.0, &[LatchScope::All]).unwrap();
    let home = h.0.clone();
    let (pub_tx, pub_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    let stopper = std::thread::spawn(move || {
        go_rx.recv().unwrap();
        // Publish pending `All` while `resume` still holds `writer()`, then wait on `writer()` in `set`.
        // Notify right before calling `set` and wait a beat so `pending` is published before `resume` continues.
        let h2 = home.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let _ = pub_tx.send(());
        });
        set(&h2, &[LatchScope::All]).unwrap();
    });
    TEST_AFTER_RESUME_WRITE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            go_tx.send(()).unwrap();
            pub_rx.recv().unwrap();
        }));
    });
    let res = resume(&h.0);
    TEST_AFTER_RESUME_WRITE.with(|hook| *hook.borrow_mut() = None);
    res.unwrap();
    stopper.join().unwrap();
    assert!(
        all_stopped(&h.0),
        "a newer Stop arriving during resume was silently lost"
    );
    assert_eq!(
        read(&h.0),
        Some(vec![LatchScope::All]),
        "the newer Stop must be durably on disk"
    );
}

/// A stop moving from memory (`pending`) to disk (`save`) must NEVER be missed by a concurrent `scopes()` read.
#[test]
fn scopes_snapshot_does_not_miss_stop_moving_from_memory_to_disk() {
    let h = Home::new("torn-snapshot");
    let home = h.0.clone();
    let mut fired = false;
    TEST_AFTER_SCOPES_READ.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            if !fired {
                fired = true;
                // Between `scopes()` reading the empty disk and checking `held()`, a stop is written to disk and
                // cleared from `pending`.
                set(&home, &[LatchScope::All]).unwrap();
            }
        }));
    });
    let got = scopes(&h.0);
    TEST_AFTER_SCOPES_READ.with(|hook| *hook.borrow_mut() = None);
    assert!(
        got.contains(&LatchScope::All),
        "scopes() saw a torn memory-to-disk snapshot and missed the Stop: {got:?}"
    );
}

/// A helper `hands-stop.marker` written or replaced after `resume` takes its snapshot must NOT be
/// unlinked by `resume` and must keep Hands stopped.
#[test]
fn resume_does_not_erase_newer_helper_stop_marker() {
    // 1. Marker appears after `resume` snapshots (no marker existed when `resume` started).
    let h1 = Home::new("resume-new-marker");
    set(&h1.0, &[LatchScope::All]).unwrap();
    let marker1 = h1.0.join(MARKER_FILE);
    let m1 = marker1.clone();
    TEST_BEFORE_RESUME_UNLINK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            std::fs::write(&m1, b"hotkey\n").unwrap();
        }));
    });
    let _ = resume(&h1.0);
    TEST_BEFORE_RESUME_UNLINK.with(|hook| *hook.borrow_mut() = None);
    assert!(
        marker_waits(&h1.0),
        "resume erased a newer helper Stop marker written after its snapshot"
    );
    assert!(
        all_stopped(&h1.0),
        "Hands must remain stopped after a newer helper Stop marker arrives during resume"
    );
    assert!(matches!(standing(&h1.0), Standing::Shut(_)));

    // 2. Pre-existing marker is replaced by a newer marker after `resume` snapshots.
    let h2 = Home::new("resume-replaced-marker");
    set(&h2.0, &[LatchScope::All]).unwrap();
    let marker2 = h2.0.join(MARKER_FILE);
    std::fs::write(&marker2, b"menu_bar\n").unwrap();
    let m2 = marker2.clone();
    TEST_BEFORE_RESUME_UNLINK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            // An older helper stops again and leaves its marker under the one name it knows.
            let _ = std::fs::remove_file(&m2);
            std::fs::write(&m2, b"hotkey\n").unwrap();
        }));
    });
    let _ = resume(&h2.0);
    TEST_BEFORE_RESUME_UNLINK.with(|hook| *hook.borrow_mut() = None);
    assert!(
        marker_waits(&h2.0),
        "resume erased a newer helper Stop marker that replaced a pre-existing marker"
    );
    assert!(
        all_stopped(&h2.0),
        "Hands must remain stopped when a newer helper marker replaced the snapshotted one"
    );
    assert_eq!(std::fs::read(&marker2).unwrap(), b"hotkey\n");
}

/// A stop of the helper that comes while a resume runs has a name of its own. The resume removes the markers it saw
/// when it began, by their names, at the last moment before it is done: the new one stays, and Hands stays stopped.
#[test]
fn resume_never_removes_a_marker_it_did_not_see() {
    let h = Home::new("resume-unique-marker");
    set(&h.0, &[LatchScope::All]).unwrap();
    let old = h.0.join("hands-stop.0a1b.marker");
    let new = h.0.join("hands-stop.2c3d.marker");
    std::fs::write(&old, b"hotkey\n").unwrap();
    assert!(
        marker_waits(&h.0),
        "a marker with a name of its own is a waiting stop"
    );
    let arrives = new.clone();
    TEST_BEFORE_RESUME_UNLINK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            std::fs::write(&arrives, b"menu_bar\n").unwrap();
        }));
    });
    let res = resume(&h.0);
    TEST_BEFORE_RESUME_UNLINK.with(|hook| *hook.borrow_mut() = None);
    assert!(
        res.is_err(),
        "a resume that a newer stop overtook must say so"
    );
    assert!(!old.exists(), "the marker the resume saw is answered");
    assert!(
        new.exists(),
        "resume removed the marker of a stop that came after it began"
    );
    assert!(all_stopped(&h.0));
    assert!(matches!(standing(&h.0), Standing::Shut(_)));
    // The stop it stands for is taken in as any other, and only then is its marker gone.
    assert_eq!(take_marker(&h.0), Some(Ok(())));
    assert!(!new.exists() && all_stopped(&h.0));
    resume(&h.0).unwrap();
    assert!(!all_stopped(&h.0));
}

/// Only a marker's name counts. Even an empty marker is a stop, and a resume that cannot remove it leaves Hands stopped.
#[test]
fn only_marker_names_count_and_one_that_cannot_be_removed_stays_a_stop() {
    let h = Home::new("marker-names");
    for other in [
        ".hands-stop.0a1b.tmp",
        "hands-stop.json.tmp",
        "hands-stop.0a1b.marker.bak",
        "other.marker",
    ] {
        std::fs::write(h.0.join(other), b"hotkey\n").unwrap();
    }
    assert!(!marker_waits(&h.0) && take_marker(&h.0).is_none());
    std::fs::write(h.0.join("hands-stop.2c3d.marker"), b"").unwrap();
    assert_eq!(take_marker(&h.0), Some(Ok(())));
    assert!(all_stopped(&h.0));
    resume(&h.0).unwrap();
    let folder = h.0.join("hands-stop.0a1b.marker");
    std::fs::create_dir(&folder).unwrap();
    assert!(marker_waits(&h.0) && all_stopped(&h.0));
    assert!(resume(&h.0).is_err());
    assert!(folder.exists() && all_stopped(&h.0));
    std::fs::remove_dir(&folder).unwrap();
    resume(&h.0).unwrap();
    assert!(!all_stopped(&h.0));
}

#[test]
fn a_pause_is_on_disk_until_the_owner_speaks_or_says_yes() {
    let h = Home::new("pause");
    let paused = || LatchScope::Paused("s1".into());
    type End = fn(&Path);
    let ends: [End; 4] = [
        |h| unpause(h, "s1"),
        |h| allow_again(h, "s1", "com.apple.TextEdit"),
        |h| forget_session(h, "s1"),
        |h| resume(h).unwrap(),
    ];
    for end in ends {
        set(&h.0, &[paused()]).unwrap();
        assert!(covers(&h.0, "s1", "com.apple.TextEdit"));
        assert!(!covers(&h.0, "s2", "com.apple.TextEdit"));
        assert!(!all_stopped(&h.0));
        end(&h.0);
        assert!(scopes(&h.0).is_empty());
    }
    // Words alone never take back a Stop that asks for a Yes.
    set(&h.0, &[paused(), LatchScope::Session("s1".into())]).unwrap();
    unpause(&h.0, "s1");
    assert_eq!(scopes(&h.0), [LatchScope::Session("s1".into())]);
}
