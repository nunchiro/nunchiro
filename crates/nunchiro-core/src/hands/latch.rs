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
//!
//! A stop is in force in memory before it is written, so no job passes between the two. A stop that could not be
//! written is told as not saved and shuts all of Hands (`Standing::Shut`) until a save works or the owner resumes: it
//! would not outlive this core, so nothing may go on as if it were safe. `gate::refusal` is the one reader of
//! `standing` for a job.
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

/// What this core holds of a home's stops in memory.
#[derive(Default)]
struct Held {
    /// Stops that are in force and not known to be on disk: one that is being saved, or one whose save failed.
    pending: Vec<LatchScope>,
    /// Why the last save failed. While it is set, nothing of Hands runs.
    unsaved: Option<String>,
    /// When a save of `pending` was last tried from a look at the stops.
    tried: Option<std::time::Instant>,
}

fn held() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Held>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Held>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// One writer of the file at a time. Taken before `held`, never under it.
fn writer() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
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

/// The scopes in force now. An unreadable file or a waiting helper marker is `All`.
pub fn scopes(home: &Path) -> Vec<LatchScope> {
    if marker_waits(home) {
        return vec![LatchScope::All];
    }
    let mut now = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    if let Some(held) = held().get(&key(home)) {
        now.extend(held.pending.iter().cloned());
    }
    now
}

/// What the stops say to a job that is about to reach the helper.
pub(crate) enum Standing {
    /// Nothing of Hands runs, whoever asks: a stop is not on disk, or the helper's marker waits to be taken in.
    Shut(String),
    /// The stops in force. A lease the owner gave after them still works.
    Stops(Vec<LatchScope>),
}

/// How often a look at the stops tries to save one that is not on disk.
pub(crate) const RETRY: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) fn standing(home: &Path) -> Standing {
    if marker_waits(home) {
        return Standing::Shut(stopped());
    }
    let due = held().get_mut(&key(home)).is_some_and(|h| {
        let due = h.unsaved.is_some() && h.tried.is_none_or(|at| at.elapsed() >= RETRY);
        if due {
            h.tried = Some(std::time::Instant::now());
        }
        due
    });
    if due {
        let _ = save(home);
    }
    if let Some(e) = held().get(&key(home)).and_then(|h| h.unsaved.clone()) {
        return Standing::Shut(not_saved(&e));
    }
    Standing::Stops(scopes(home))
}

/// The owner stopped everything and has not resumed.
pub fn all_stopped(home: &Path) -> bool {
    scopes(home).contains(&LatchScope::All)
}

pub(crate) fn stopped() -> String {
    HandsRefusalCode::AppDenied.format(
        "hands_stopped: the owner stopped Nunchiro Hands, so nothing ran; only Resume Hands in the window on this Mac starts it again",
    )
}

/// What the owner and a chat hear while a stop is in force that could not be written to disk.
pub(crate) fn not_saved(e: &str) -> String {
    HandsRefusalCode::AppDenied.format(&format!(
        "hands_stopped: not saved: the stop holds only until this core ends ({e}), so nothing of Nunchiro Hands runs until it is saved or you press Resume Hands in the window on this Mac"
    ))
}

/// A Stop covers this chat or this app: nothing may start the helper for it before the owner's Yes on a card.
pub fn covers(home: &Path, session_id: &str, bundle_id: &str) -> bool {
    scopes(home).iter().any(|s| s.covers(session_id, bundle_id))
}

/// Adds stops. They are in force from the first line, in memory, and then saved. `Err`: they are in force and not on
/// disk, so they would not outlive this core; until a save works or the owner resumes, nothing of Hands runs.
pub fn set(home: &Path, add: &[LatchScope]) -> Result<(), String> {
    {
        let mut all = held();
        let pending = &mut all.entry(key(home)).or_default().pending;
        for scope in add {
            if !pending.contains(scope) {
                pending.push(scope.clone());
            }
        }
    }
    save(home)
}

/// Writes the stops on disk with everything that still waits in memory. What reached the disk leaves memory.
fn save(home: &Path) -> Result<(), String> {
    let _one = writer();
    let waiting = held()
        .get(&key(home))
        .map(|h| h.pending.clone())
        .unwrap_or_default();
    let mut next = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    for scope in &waiting {
        if !next.contains(scope) {
            next.push(scope.clone());
        }
    }
    if next.contains(&LatchScope::All) || next.len() > SCOPES_MAX {
        next = vec![LatchScope::All];
    }
    let saved = write(home, &next);
    let mut all = held();
    let held = all.entry(key(home)).or_default();
    match &saved {
        Ok(()) => {
            held.pending.retain(|p| !waiting.contains(p));
            held.unsaved = None;
        }
        Err(e) => {
            eprintln!("hands stop: not saved, held in memory until this core ends: {e}");
            held.unsaved = Some(e.clone());
        }
    }
    saved.map_err(|e| not_saved(&e))
}

/// The owner's "Resume Hands": clears every stop. On an error the Stop stays.
pub fn resume(home: &Path) -> Result<(), String> {
    let _one = writer();
    let failed = |e: String| format!("Hands stays stopped: {e}");
    write(home, &[]).map_err(failed)?;
    remove_marker(home).map_err(failed)?;
    held().remove(&key(home));
    Ok(())
}

fn remove_marker(home: &Path) -> Result<(), String> {
    match std::fs::remove_file(home.join(MARKER_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Turns a waiting helper marker into the latch. `Some` when there was one: the caller then ends every lease too.
/// The marker goes only once the latch is on disk, so a crash between the two loses nothing. `Some(Err)`: the stop is
/// in force and not saved, and the marker stays.
pub fn take_marker(home: &Path) -> Option<Result<(), String>> {
    if !marker_waits(home) {
        return None;
    }
    let saved = set(home, &[LatchScope::All]);
    if saved.is_ok()
        && let Err(e) = remove_marker(home)
    {
        eprintln!("hands stop: the helper's marker stays: {e}");
    }
    Some(saved)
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
    let _one = writer();
    let stays = |s: &LatchScope| !gone.iter().any(|g| g.same(s));
    if let Some(held) = held().get_mut(&key(home)) {
        held.pending.retain(stays);
        if held.pending.is_empty() {
            held.unsaved = None;
        }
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
