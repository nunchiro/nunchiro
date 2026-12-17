//! The durable sign-in lock of an app process.
//!
//! Before the owner types into an app, `<home>/hands-signin-taint.json` names that one process by its id and its start
//! time. While it runs, agents get none of its text and no picture of it, whatever restarts in between: the helper, or
//! this core. The file holds no secret.
//!
//! A lock ends in three ways only: the process is gone, the helper proved that the form is gone (`signin`), or the
//! owner clears it. Time never ends one. A file that cannot be read locks every app until the owner clears it.
use super::broker::process_start_stamp;
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Mutex;

pub const TAINT_FILE: &str = "hands-signin-taint.json";
const TAINT_VERSION: u64 = 1;
/// What an agent reads in place of a hidden text.
pub const HIDDEN: &str = "[hidden after sign-in]";

/// The secure form the helper saw, as a hash of its place in the window, and that window's number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub fingerprint_hash: String,
    pub window: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub bundle_id: String,
    pub team_id: String,
    /// 0: the process the owner worked in ended before the hand-back, so the next one the helper finds is it.
    pub pid: i32,
    pub start_sec: u64,
    pub start_usec: u64,
    pub created_at_ms: u64,
    /// The one form seen while the owner typed. Without it nothing can prove that what they typed is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<Form>,
}

impl Lock {
    pub fn same_process(&self, other: &Self) -> bool {
        (self.pid, self.start_sec, self.start_usec)
            == (other.pid, other.start_sec, other.start_usec)
    }

    fn of(&self, bundle_id: &str) -> bool {
        self.bundle_id.eq_ignore_ascii_case(bundle_id.trim())
    }

    /// The process is proved to be gone: its number is free, or another process has it. A process that cannot be read
    /// is not gone.
    fn over(&self) -> bool {
        if self.pid == 0 {
            return false;
        }
        match process_start_stamp(self.pid) {
            Some(now) => now != (self.start_sec, self.start_usec),
            None => {
                // SAFETY: signal 0 sends nothing; it only asks whether the process is there.
                let there = unsafe { libc::kill(self.pid, 0) } == 0;
                !there && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    version: u64,
    locks: Vec<Lock>,
}

/// One writer at a time: a lock that another write drops would be a lock lost.
static WRITER: Mutex<()> = Mutex::new(());

/// The file as it is; `None` when it is there and cannot be trusted.
fn read(home: &Path) -> Option<Vec<Lock>> {
    let file = match crate::store::open_regular(&home.join(TAINT_FILE)) {
        Ok(file) => file,
        Err(e) => return (e.kind() == std::io::ErrorKind::NotFound).then(Vec::new),
    };
    let meta = file.metadata().ok()?;
    // SAFETY: geteuid has no preconditions.
    let private =
        meta.uid() == unsafe { libc::geteuid() } && meta.nlink() == 1 && meta.mode() & 0o077 == 0;
    let bytes = crate::store::read_capped(file, crate::store::READ_MAX).ok()?;
    let disk: Disk = serde_json::from_slice(&bytes).ok()?;
    let sound = disk.locks.iter().all(|l| l.pid == 0 || l.pid > 1);
    (private && sound && disk.version == TAINT_VERSION).then_some(disk.locks)
}

fn write(home: &Path, locks: Vec<Lock>) -> Result<(), String> {
    let disk = Disk {
        version: TAINT_VERSION,
        locks,
    };
    let bytes = serde_json::to_vec(&disk).map_err(|e| e.to_string())?;
    crate::store::write_capped(&home.join(TAINT_FILE), &bytes, crate::store::READ_MAX)
}

fn unreadable() -> String {
    HandsRefusalCode::EffectBlocked.format(
        "the list of sign-in locks cannot be read, so nothing was changed; clear the sign-in lock in Mac app control first",
    )
}

/// Changes the list under the one writer. Locks of ended processes go with every write.
fn change(home: &Path, f: impl FnOnce(&mut Vec<Lock>)) -> Result<(), String> {
    let _one = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let before = read(home).ok_or_else(unreadable)?;
    let mut locks = before.clone();
    locks.retain(|l| !l.over());
    f(&mut locks);
    if locks == before {
        return Ok(());
    }
    write(home, locks)
}

/// Every lock that holds now; `None` when the file cannot be trusted and so every app is locked.
pub fn locks(home: &Path) -> Option<Vec<Lock>> {
    let mut locks = read(home)?;
    locks.retain(|l| !l.over());
    Some(locks)
}

/// Whether any lock holds.
pub fn any(home: &Path) -> bool {
    locks(home).is_none_or(|l| !l.is_empty())
}

/// Whether agents may read nothing in this app now.
pub fn locked(home: &Path, bundle_id: &str) -> bool {
    locks(home).is_none_or(|all| all.iter().any(|l| l.of(bundle_id)))
}

/// Locks a process. `true`: it was not locked before. An error means that nothing is locked, so the owner must not be
/// told to type. A lock keeps its form only while that is the only one: the proof that one form is gone says nothing
/// about another, nor about what was typed before any form was seen, as in a process that a lock waited for.
pub fn add(home: &Path, lock: Lock) -> Result<bool, String> {
    let mut new = true;
    change(home, |locks| new = put(locks, lock))?;
    Ok(new)
}

/// `add` while the owner has the app. A process that has no lock yet started under their hands, and they can have typed
/// in it before it was seen: its lock names no form.
pub fn add_in_use(home: &Path, mut lock: Lock) -> Result<(), String> {
    change(home, |locks| {
        if !locks.iter().any(|l| l.same_process(&lock)) {
            lock.form = None;
        }
        put(locks, lock);
    })
}

/// `add` for a fill. Without a form of its own, nothing can prove that what it writes is gone again, so a form from
/// before cannot end the lock either.
pub fn add_fill(home: &Path, lock: Lock) -> Result<bool, String> {
    let mut new = true;
    change(home, |locks| {
        if lock.form.is_none() {
            let held = locks.iter_mut().filter(|l| l.same_process(&lock));
            held.for_each(|l| l.form = None);
        }
        new = put(locks, lock);
    })?;
    Ok(new)
}

fn put(locks: &mut Vec<Lock>, mut lock: Lock) -> bool {
    // The process that a lock without one waited for.
    let waited = locks.iter().any(|l| l.pid == 0 && l.of(&lock.bundle_id));
    if waited {
        lock.form = None;
    }
    locks.retain(|l| l.pid != 0 || !l.of(&lock.bundle_id));
    let Some(held) = locks.iter_mut().find(|l| l.same_process(&lock)) else {
        locks.push(lock);
        return !waited;
    };
    if waited || (lock.form.is_some() && lock.form != held.form) {
        held.form = None;
    }
    false
}

/// Ends the lock of this one process: its form is proved gone, or the owner never got to type.
pub fn remove(home: &Path, lock: &Lock) -> Result<(), String> {
    change(home, |locks| locks.retain(|l| !l.same_process(lock)))
}

/// The owner is done in the app. When the process of their lock ended meanwhile, they may have signed in again in the
/// one that came after it, so that one is locked as soon as it is seen.
pub fn keep(home: &Path, bundle_id: &str, now_ms: u64) -> Result<(), String> {
    change(home, |locks| {
        if !locks.iter().any(|l| l.of(bundle_id)) {
            locks.push(Lock {
                bundle_id: bundle_id.trim().to_string(),
                team_id: String::new(),
                pid: 0,
                start_sec: 0,
                start_usec: 0,
                created_at_ms: now_ms,
                form: None,
            });
        }
    })
}

/// The owner says that nothing secret is left in this app. A file that cannot be trusted goes as a whole: nobody can say
/// which apps it named.
pub fn clear(home: &Path, bundle_id: &str) -> Result<(), String> {
    let _one = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut locks = read(home).unwrap_or_default();
    locks.retain(|l| !l.of(bundle_id) && !l.over());
    write(home, locks).map_err(|e| format!("the sign-in lock stays: {e}"))
}

#[cfg(test)]
#[path = "taint_tests.rs"]
mod tests;
