//! The owner's durable Stop for Mac-app control.
//!
//! `<home>/hands-stop.json` holds what the owner stopped, so a Stop outlives the helper's exit and a core restart.
//! While it covers a chat or an app, nothing starts the helper's hotkey for that chat ahead of the owner's own Yes on
//! a card. A Yes grants its one lease and leaves the latch set; only "Resume Hands" in the window on this Mac clears
//! it. A latch file that cannot be read counts as "everything is stopped".
//!
//! The helper leaves `<home>/hands-stop.marker` right before it exits on the hotkey or its menu bar Stop, for the case
//! where the core never hears it. `take_marker` turns that file into the latch.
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
    App(String),
}

impl LatchScope {
    fn covers(&self, session_id: &str, bundle_id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Session(id) => id == session_id,
            Self::App(id) => id.eq_ignore_ascii_case(bundle_id.trim()),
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

fn marker_waits(home: &Path) -> bool {
    // Any file there counts, a link or a folder too: a marker that cannot be judged is still a Stop. So is an error
    // other than "not there".
    !matches!(
        std::fs::symlink_metadata(home.join(MARKER_FILE)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

/// The scopes in force now. An unreadable file or a waiting helper marker is `All`.
pub fn scopes(home: &Path) -> Vec<LatchScope> {
    let held = unsaved();
    if marker_waits(home) {
        return vec![LatchScope::All];
    }
    let mut now = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    now.extend(held.get(&key(home)).cloned().unwrap_or_default());
    now
}

/// The owner stopped everything and has not resumed.
pub fn all_stopped(home: &Path) -> bool {
    scopes(home).contains(&LatchScope::All)
}

/// A Stop covers this chat or this app: nothing may start the helper for it before the owner's Yes on a card.
pub fn covers(home: &Path, session_id: &str, bundle_id: &str) -> bool {
    scopes(home).iter().any(|s| s.covers(session_id, bundle_id))
}

/// Adds stops and saves them. A save that fails keeps them in memory, so the Stop holds either way.
pub fn set(home: &Path, add: &[LatchScope]) {
    let mut held = unsaved();
    let mut next = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    for scope in add {
        if !next.contains(scope) {
            next.push(scope.clone());
        }
    }
    if next.contains(&LatchScope::All) || next.len() > SCOPES_MAX {
        next = vec![LatchScope::All];
    }
    if let Err(e) = write(home, &next) {
        eprintln!("hands stop: not saved, held in memory until this core ends: {e}");
        held.entry(key(home)).or_default().extend_from_slice(add);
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
    set(home, &[LatchScope::All]);
    if read(home).is_some_and(|s| s.contains(&LatchScope::All))
        && let Err(e) = remove_marker(home)
    {
        eprintln!("hands stop: the helper's marker stays: {e}");
    }
    true
}

/// A closed chat's own stop has nothing left to cover.
pub fn forget_session(home: &Path, session_id: &str) {
    let _held = unsaved();
    let Some(now) = read(home) else { return };
    let gone = LatchScope::Session(session_id.to_string());
    if now.contains(&gone) {
        let next: Vec<_> = now.into_iter().filter(|s| *s != gone).collect();
        if let Err(e) = write(home, &next) {
            eprintln!("hands stop: a closed chat's stop stays: {e}");
        }
    }
}

#[cfg(test)]
#[path = "latch_tests.rs"]
mod tests;
