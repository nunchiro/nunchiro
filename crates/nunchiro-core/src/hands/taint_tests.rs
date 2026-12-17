use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command};

const APP: &str = "com.example.notes";

struct Home(PathBuf);
impl Home {
    fn new(tag: &str) -> Self {
        let id = crate::store::new_id().unwrap();
        let dir = std::env::temp_dir().join(format!("nunchiro-taint-{tag}-{id}"));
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

/// A process that stands for the app.
struct App(Child);
impl App {
    fn start() -> Self {
        Self(Command::new("/bin/sleep").arg("600").spawn().unwrap())
    }
    fn quit(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
    fn lock(&self) -> Lock {
        let pid = self.0.id() as i32;
        let (start_sec, start_usec) = process_start_stamp(pid).unwrap();
        Lock {
            bundle_id: APP.into(),
            team_id: "ABCDE12345".into(),
            pid,
            start_sec,
            start_usec,
            created_at_ms: 1,
            form: None,
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {
        self.quit();
    }
}

fn form(window: u32) -> Option<Form> {
    Some(Form {
        fingerprint_hash: "a".repeat(64),
        window,
    })
}

/// Nothing is cached: what a restarted core reads is what these calls read.
#[test]
fn a_lock_holds_while_its_process_lives_and_ends_with_it() {
    let h = Home::new("life");
    assert!(!locked(&h.0, APP) && !any(&h.0));
    let mut app = App::start();
    assert_eq!(add(&h.0, app.lock()), Ok(true));
    assert_eq!(add(&h.0, app.lock()), Ok(false), "one lock for one process");
    assert!(locked(&h.0, "COM.example.NOTES") && any(&h.0));
    assert!(!locked(&h.0, "com.example.other"));
    app.quit();
    assert!(!locked(&h.0, APP) && !any(&h.0));
}

/// Another process got the number of the one that ended: the old lock is over, and it never covers the new process.
#[test]
fn a_reused_process_number_is_another_process() {
    let h = Home::new("reuse");
    let app = App::start();
    let old = Lock {
        start_usec: app.lock().start_usec ^ 1,
        ..app.lock()
    };
    add(&h.0, old).unwrap();
    assert!(!locked(&h.0, APP), "the process of the lock is gone");
    add(&h.0, app.lock()).unwrap();
    assert!(locked(&h.0, APP));
    assert_eq!(
        locks(&h.0).unwrap().len(),
        1,
        "the ended one went with the write"
    );
}

/// The process of another user cannot be read by its start time. That proves nothing, so the lock stays.
#[test]
fn a_process_that_cannot_be_read_is_not_gone() {
    let h = Home::new("unread");
    let app = App::start();
    let before = process_start_stamp(1);
    assert_eq!(before, None, "the stamp of process 1 is never read");
    let root = (2..2000).find(|pid| {
        // SAFETY: signal 0 sends nothing.
        process_start_stamp(*pid).is_none()
            && unsafe { libc::kill(*pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    });
    let Some(pid) = root else { return };
    add(&h.0, Lock { pid, ..app.lock() }).unwrap();
    assert!(locked(&h.0, APP));
}

#[test]
fn a_file_that_cannot_be_trusted_locks_every_app_until_the_owner_clears_it() {
    let h = Home::new("corrupt");
    let path = h.0.join(TAINT_FILE);
    for bad in [
        &b""[..],
        b"{",
        br#"{"version":2,"locks":[]}"#,
        br#"{"version":1}"#,
        br#"{"version":1,"locks":[],"more":1}"#,
        br#"{"version":1,"locks":[{"bundle_id":"a","team_id":"b","pid":1,"start_sec":0,"start_usec":0,"created_at_ms":0}]}"#,
    ] {
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, bad).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(locked(&h.0, APP) && any(&h.0), "{bad:?}");
        assert!(add(&h.0, App::start().lock()).is_err(), "nothing is written over it");
        clear(&h.0, APP).unwrap();
        assert!(!any(&h.0));
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(locked(&h.0, APP), "a file others may read is not trusted");
}

#[test]
fn a_lock_that_cannot_be_saved_is_an_error() {
    let h = Home::new("full");
    std::fs::set_permissions(&h.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    assert!(add(&h.0, App::start().lock()).is_err());
}

#[test]
fn the_file_holds_only_names_numbers_and_a_hash() {
    let h = Home::new("bytes");
    let app = App::start();
    let mut lock = app.lock();
    lock.form = form(7);
    add(&h.0, lock).unwrap();
    let path = h.0.join(TAINT_FILE);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let disk: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut keys: Vec<&String> = disk["locks"][0].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "bundle_id",
            "created_at_ms",
            "form",
            "pid",
            "start_sec",
            "start_usec",
            "team_id"
        ]
    );
}

/// The proof of one form says nothing about another: a lock names a form only when it is the only one ever seen.
#[test]
fn a_lock_names_a_form_only_when_it_is_the_only_one() {
    let h = Home::new("form");
    let app = App::start();
    let with = |form: Option<Form>| Lock { form, ..app.lock() };
    add(&h.0, with(form(7))).unwrap();
    add(&h.0, with(None)).unwrap();
    assert_eq!(
        locks(&h.0).unwrap(),
        [with(form(7))],
        "one that is not seen again is not forgotten"
    );
    add(&h.0, with(form(8))).unwrap();
    assert_eq!(locks(&h.0).unwrap(), [with(None)], "a second form");
    add(&h.0, with(form(8))).unwrap();
    assert_eq!(
        locks(&h.0).unwrap(),
        [with(None)],
        "what was typed before this form came up has no proof"
    );
    remove(&h.0, &app.lock()).unwrap();
    assert!(!any(&h.0));
}

/// The owner signed in, the app started itself again, and they signed in once more before the hand-back.
#[test]
fn an_app_that_restarted_under_the_owner_stays_locked() {
    let h = Home::new("restart");
    let mut app = App::start();
    add(&h.0, app.lock()).unwrap();
    app.quit();
    keep(&h.0, APP, 5).unwrap();
    assert!(
        locked(&h.0, APP),
        "also before anybody sees the new process"
    );
    let mut next = App::start();
    add(&h.0, next.lock()).unwrap();
    assert_eq!(locks(&h.0).unwrap(), [next.lock()]);
    keep(&h.0, APP, 6).unwrap();
    assert_eq!(
        locks(&h.0).unwrap(),
        [next.lock()],
        "a lock that holds needs no other"
    );
    next.quit();
    assert!(!any(&h.0));
}

/// What the owner typed before the new process was seen has no proof, so the form that it shows first must not end the
/// lock. A start that fails after that must not take the lock away either.
#[test]
fn a_lock_that_waited_for_its_process_never_gets_a_form() {
    let h = Home::new("pending");
    let app = App::start();
    let with = |form: Option<Form>| Lock { form, ..app.lock() };
    keep(&h.0, APP, 5).unwrap();
    assert_eq!(
        add(&h.0, with(form(8))),
        Ok(false),
        "the app was locked before"
    );
    assert_eq!(locks(&h.0).unwrap(), [with(None)]);
    add(&h.0, with(form(8))).unwrap();
    assert_eq!(locks(&h.0).unwrap(), [with(None)], "nor later");
}
