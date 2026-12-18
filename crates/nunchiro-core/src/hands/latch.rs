//! The owner's durable Stop for Mac-app control.
//!
//! `<home>/hands-stop.json` holds what the owner stopped, so a Stop outlives the helper's exit and a core restart.
//! While it covers a chat or an app, nothing starts the helper's hotkey for that chat ahead of the owner's own Yes on
//! a card. A Yes grants its one lease and clears the single stops of that chat and that app. Esc, and Pause in the menu
//! bar, also end with the owner's next words to the chat. A stop of everything stays
//! until "Resume Hands" in the window on this Mac, and blocks the Calendar, Notes, Reminders and Shortcuts bridges too.
//! A latch file that cannot be read counts as "everything is stopped".
//!
//! The helper leaves `<home>/hands-stop.marker` right before it exits on the hotkey or its menu bar Stop, for the case
//! where the core never hears it. `take_marker` turns that file into the latch.
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const LATCH_FILE: &str = "hands-stop.json";
/// Written by the helper (`StopMarker.swift`); its name and place are shared with it.
pub const MARKER_FILE: &str = "hands-stop.marker";
const LATCH_VERSION: u64 = 1;
/// Past this many single stops the file means "everything": it never grows without bound and never drops a stop.
const SCOPES_MAX: usize = 256;

/// What one Stop covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", content = "id", rename_all = "snake_case")]
pub enum LatchScope {
    All,
    Session(String),
    /// Esc or Pause for this chat. A build that does not know it reads the file as `All`, so it fails closed there.
    Paused(String),
    App(String),
}

impl LatchScope {
    fn covers(&self, session_id: &str, bundle_id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Session(id) | Self::Paused(id) => id == session_id,
            Self::App(id) => id.eq_ignore_ascii_case(bundle_id.trim()),
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::App(a), Self::App(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
            _ => self == other,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    version: u64,
    scopes: Vec<LatchScope>,
}

/// Stops that did not reach the disk (full, read-only), per home: they hold until this core ends.
fn unsaved() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Vec<LatchScope>>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Vec<LatchScope>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn key(home: &Path) -> PathBuf {
    home.canonicalize().unwrap_or_else(|_| home.to_path_buf())
}

/// The scopes on disk; `None` when the file is there and cannot be trusted.
fn read(home: &Path) -> Option<Vec<LatchScope>> {
    let file = match crate::store::open_regular(&home.join(LATCH_FILE)) {
        Ok(file) => file,
        Err(e) => return (e.kind() == std::io::ErrorKind::NotFound).then(Vec::new),
    };
    let meta = file.metadata().ok()?;
    // SAFETY: geteuid has no preconditions.
    let private =
        meta.uid() == unsafe { libc::geteuid() } && meta.nlink() == 1 && meta.mode() & 0o077 == 0;
    let bytes = crate::store::read_capped(file, crate::store::READ_MAX).ok()?;
    let disk: Disk = serde_json::from_slice(&bytes).ok()?;
    (private && disk.version == LATCH_VERSION).then_some(disk.scopes)
}

fn write(home: &Path, scopes: &[LatchScope]) -> Result<(), String> {
    let disk = Disk {
        version: LATCH_VERSION,
        scopes: scopes.to_vec(),
    };
    let bytes = serde_json::to_vec(&disk).map_err(|e| e.to_string())?;
    crate::store::write_capped(&home.join(LATCH_FILE), &bytes, crate::store::READ_MAX)
}

pub(crate) fn marker_waits(home: &Path) -> bool {
    // Any file there counts, a link or a folder too: a marker that cannot be judged is still a Stop. So is an error
    // other than "not there".
    !matches!(
        std::fs::symlink_metadata(home.join(MARKER_FILE)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

/// The scopes in force now. An unreadable file or a waiting helper marker is `All`, and so is a stop that is not on
/// disk yet: a restart would lose it, so nothing runs until a save of it works (tried here) or the owner resumes.
pub fn scopes(home: &Path) -> Vec<LatchScope> {
    let mut held = unsaved();
    if marker_waits(home) {
        return vec![LatchScope::All];
    }
    let now = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    let Some(waiting) = held.get(&key(home)).filter(|w| !w.is_empty()) else {
        return now;
    };
    let next = merged(now, waiting);
    if write(home, &next).is_err() {
        return vec![LatchScope::All];
    }
    held.remove(&key(home));
    next
}

/// `now` with `add`, each once; past `SCOPES_MAX`, or with `All`, it is `All` alone.
fn merged(mut now: Vec<LatchScope>, add: &[LatchScope]) -> Vec<LatchScope> {
    for scope in add {
        if !now.contains(scope) {
            now.push(scope.clone());
        }
    }
    if now.contains(&LatchScope::All) || now.len() > SCOPES_MAX {
        return vec![LatchScope::All];
    }
    now
}

/// The owner stopped everything and has not resumed.
pub fn all_stopped(home: &Path) -> bool {
    scopes(home).contains(&LatchScope::All)
}

/// Refuses what would start the helper while everything is stopped. Asked before any launch.
pub(crate) fn refuse_all_stopped(home: &Path) -> Result<(), String> {
    if all_stopped(home) {
        return Err(stopped());
    }
    Ok(())
}

pub(crate) fn stopped() -> String {
    HandsRefusalCode::AppDenied.format(
        "hands_stopped: the owner stopped Nunchiro Hands, so nothing ran; only Resume Hands in the window on this Mac starts it again",
    )
}

/// A Stop covers this chat or this app: nothing may start the helper for it before the owner's Yes on a card.
pub fn covers(home: &Path, session_id: &str, bundle_id: &str) -> bool {
    scopes(home).iter().any(|s| s.covers(session_id, bundle_id))
}

/// Adds stops and saves them, with any that an earlier save did not get to disk. A save that fails keeps them in
/// memory, so the Stop holds either way, and everything stays stopped until a save works (`scopes`). `Err`: not saved,
/// which the owner must hear.
pub fn set(home: &Path, add: &[LatchScope]) -> Result<(), String> {
    let mut held = unsaved();
    let now = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    let waiting = held.get(&key(home)).cloned().unwrap_or_default();
    let next = merged(merged(now, &waiting), add);
    match write(home, &next) {
        Ok(()) => {
            held.remove(&key(home));
            Ok(())
        }
        Err(e) => {
            let mine = held.entry(key(home)).or_default();
            for scope in add {
                if !mine.contains(scope) {
                    mine.push(scope.clone());
                }
            }
            Err(format!(
                "the stop holds now, but it was not saved ({e}), so Hands stays stopped for every chat until it is saved or you resume"
            ))
        }
    }
}

/// The owner's "Resume Hands": clears every stop. On an error the Stop stays.
pub fn resume(home: &Path) -> Result<(), String> {
    let mut held = unsaved();
    let failed = |e: String| format!("Hands stays stopped: {e}");
    write(home, &[]).map_err(failed)?;
    remove_marker(home).map_err(failed)?;
    held.remove(&key(home));
    Ok(())
}

fn remove_marker(home: &Path) -> Result<(), String> {
    match std::fs::remove_file(home.join(MARKER_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Turns a waiting helper marker into the latch. `true` when there was one: the caller then ends every lease too.
/// The marker goes only once the latch is on disk, so a crash between the two loses nothing.
pub fn take_marker(home: &Path) -> bool {
    if !marker_waits(home) {
        return false;
    }
    if let Err(e) = set(home, &[LatchScope::All]) {
        eprintln!("hands stop: {e}");
    }
    if read(home).is_some_and(|s| s.contains(&LatchScope::All))
        && let Err(e) = remove_marker(home)
    {
        eprintln!("hands stop: the helper's marker stays: {e}");
    }
    true
}

/// The owner spoke to the chat they had paused.
pub(super) fn unpause(home: &Path, session_id: &str) {
    clear(home, &[LatchScope::Paused(session_id.to_string())]);
}

/// A closed chat's own stops have nothing left to cover.
pub fn forget_session(home: &Path, session_id: &str) {
    let id = session_id.to_string();
    clear(
        home,
        &[LatchScope::Session(id.clone()), LatchScope::Paused(id)],
    );
}

/// The owner's Yes on a new lease: the single stops of that chat and that app are over.
pub fn allow_again(home: &Path, session_id: &str, bundle_id: &str) {
    clear(
        home,
        &[
            LatchScope::Session(session_id.to_string()),
            LatchScope::Paused(session_id.to_string()),
            LatchScope::App(bundle_id.to_string()),
        ],
    );
}

/// The app is off the owner's list, so its own stop has nothing left to cover.
pub fn forget_app(home: &Path, bundle_id: &str) {
    clear(home, &[LatchScope::App(bundle_id.to_string())]);
}

/// Clears single stops, on disk and in memory. A stop of everything stays.
fn clear(home: &Path, gone: &[LatchScope]) {
    let mut held = unsaved();
    let stays = |s: &LatchScope| !gone.iter().any(|g| g.same(s));
    if let Some(scopes) = held.get_mut(&key(home)) {
        scopes.retain(stays);
    }
    let Some(now) = read(home) else { return };
    if now.iter().all(stays) {
        return;
    }
    let next: Vec<_> = now.into_iter().filter(stays).collect();
    if let Err(e) = write(home, &next) {
        eprintln!("hands stop: a single stop stays: {e}");
    }
}

#[cfg(test)]
#[path = "latch_tests.rs"]
mod tests;
