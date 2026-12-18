//! The owner's durable Stop for Mac-app control.
//!
//! `<home>/hands-stop.json` holds what the owner stopped, so a Stop outlives the helper's exit and a core restart.
//! While it covers a chat or an app, nothing starts the helper's hotkey for that chat ahead of the owner's own Yes on
//! a card. A Yes grants its one lease and clears the single stops of that chat and that app. A stop of everything stays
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
use std::sync::atomic::{AtomicU64, Ordering};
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
    pub(crate) fn covers(&self, session_id: &str, bundle_id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Session(id) => id == session_id,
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

/// Monotonic generation shared across every state mutation in `held`, preventing torn
/// memory-to-disk reads and ensuring a concurrent `resume`/`clear` never discards a newer Stop.
fn next_gen() -> u64 {
    static NEXT_GEN: AtomicU64 = AtomicU64::new(1);
    NEXT_GEN.fetch_add(1, Ordering::Relaxed)
}

/// What this core holds of a home's stops in memory.
#[derive(Default)]
struct Held {
    /// Generation of the last in-memory mutation for this home.
    epoch: u64,
    /// Stops in force and not yet confirmed on disk, each tagged with the generation it was added at.
    pending: Vec<(LatchScope, u64)>,
    /// Number of in-flight global `stop_all` calls revoking leases/ops/steps before persisting.
    draining: usize,
    /// Why the last save failed. While it is set, nothing of Hands runs.
    unsaved: Option<String>,
    /// When a save of `pending` was last tried from a look at the stops.
    tried: Option<std::time::Instant>,
}

/// Holds `Standing::Shut` in memory while `stop_all` revokes pre-stop authority and writes disk.
pub(crate) struct StopGuard {
    home: PathBuf,
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        let mut all = held();
        if let Some(h) = all.get_mut(&self.home) {
            h.draining = h.draining.saturating_sub(1);
            h.epoch = next_gen();
        }
    }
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

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct MarkerId {
    dev: u64,
    ino: u64,
    mode: u32,
    len: u64,
    mtime: i64,
    mtime_nsec: i64,
    ctime: i64,
    ctime_nsec: i64,
    bytes: Option<Vec<u8>>,
}

enum MarkerSnapshot {
    Absent,
    Present(MarkerId),
    Unreadable(String),
}

fn marker_snapshot(home: &Path) -> MarkerSnapshot {
    let path = home.join(MARKER_FILE);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return MarkerSnapshot::Absent,
        Err(e) => return MarkerSnapshot::Unreadable(e.to_string()),
    };
    let bytes = crate::store::open_regular(&path)
        .ok()
        .and_then(|f| crate::store::read_capped(f, 256).ok());
    MarkerSnapshot::Present(MarkerId {
        dev: meta.dev(),
        ino: meta.ino(),
        mode: meta.mode(),
        len: meta.len(),
        mtime: meta.mtime(),
        mtime_nsec: meta.mtime_nsec(),
        ctime: meta.ctime(),
        ctime_nsec: meta.ctime_nsec(),
        bytes,
    })
}

/// Returns `None` when no marker waits, `Some(Some(id))` when a marker's identity was captured,
/// or `Some(None)` when the marker exists/errored in an unreadable way.
pub(crate) fn snapshot_marker_if_waiting(home: &Path) -> Option<Option<MarkerId>> {
    match marker_snapshot(home) {
        MarkerSnapshot::Absent => None,
        MarkerSnapshot::Present(id) => Some(Some(id)),
        MarkerSnapshot::Unreadable(_) => Some(None),
    }
}

pub(crate) fn marker_waits(home: &Path) -> bool {
    // Any file there counts, a link or a folder too: a marker that cannot be judged is still a Stop. So is an error
    // other than "not there".
    !matches!(
        std::fs::symlink_metadata(home.join(MARKER_FILE)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound
    )
}

#[cfg(test)]
std::thread_local! {
    static TEST_AFTER_SCOPES_READ: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
    static TEST_BEFORE_RESUME_UNLINK: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
    static TEST_AFTER_RESUME_WRITE: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Coherent memory + disk snapshot: reads memory generation before disk and retries if a save,
/// stop, resume, or clear mutated memory while disk was read.
fn coherent_read(home: &Path) -> (bool, Option<String>, Vec<LatchScope>) {
    let k = key(home);
    loop {
        let (g1, draining, unsaved, pending) = {
            let all = held();
            match all.get(&k) {
                Some(h) => (
                    h.epoch,
                    h.draining > 0,
                    h.unsaved.clone(),
                    h.pending.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>(),
                ),
                None => (0, false, None, Vec::new()),
            }
        };
        let disk = read(home).unwrap_or_else(|| vec![LatchScope::All]);
        #[cfg(test)]
        TEST_AFTER_SCOPES_READ.with(|hook| {
            if let Some(f) = hook.borrow_mut().as_mut() {
                f();
            }
        });
        let g2 = held().get(&k).map_or(0, |h| h.epoch);
        if g1 == g2 {
            let mut combined = disk;
            for scope in pending {
                if !combined.iter().any(|s| s.same(&scope)) {
                    combined.push(scope);
                }
            }
            return (draining, unsaved, combined);
        }
    }
}

/// The scopes in force now. An unreadable file or a waiting helper marker is `All`.
pub fn scopes(home: &Path) -> Vec<LatchScope> {
    if marker_waits(home) {
        return vec![LatchScope::All];
    }
    coherent_read(home).2
}

/// What the stops say to a job that is about to reach the helper.
pub(crate) enum Standing {
    /// Nothing of Hands runs, whoever asks: a stop is not on disk, or the helper's marker waits to be taken in.
    Shut(String),
    /// The stops in force. A lease the owner gave after them still works.
    Stops(Vec<LatchScope>),
}

/// How often a look at the stops tries to save one that is not on disk.
const RETRY: std::time::Duration = std::time::Duration::from_secs(1);

pub(crate) fn standing(home: &Path) -> Standing {
    if marker_waits(home) {
        return Standing::Shut(stopped());
    }
    let (draining_now, due) = {
        let mut all = held();
        match all.get_mut(&key(home)) {
            Some(h) => {
                let draining = h.draining > 0;
                let due = !draining
                    && h.unsaved.is_some()
                    && h.tried.is_none_or(|at| at.elapsed() >= RETRY);
                if due {
                    h.tried = Some(std::time::Instant::now());
                }
                (draining, due)
            }
            None => (false, false),
        }
    };
    if draining_now {
        return Standing::Shut(stopped());
    }
    if due {
        let _ = save(home);
    }
    let (draining, unsaved, scopes) = coherent_read(home);
    if draining {
        return Standing::Shut(stopped());
    }
    if let Some(e) = unsaved {
        return Standing::Shut(not_saved(&e));
    }
    Standing::Stops(scopes)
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

fn publish_pending(home: &Path, add: &[LatchScope], drain: bool) -> PathBuf {
    let k = key(home);
    let mut all = held();
    let h = all.entry(k.clone()).or_default();
    let g = next_gen();
    h.epoch = g;
    if drain {
        h.draining += 1;
    }
    for scope in add {
        if let Some(existing) = h.pending.iter_mut().find(|(s, _)| s.same(scope)) {
            existing.1 = g;
        } else {
            h.pending.push((scope.clone(), g));
        }
    }
    k
}

/// Publishes a global stop in memory and holds `Standing::Shut` while `stop_all` revokes pre-stop
/// leases/ops/steps and persists to disk.
pub(crate) fn begin_stop(home: &Path, add: &[LatchScope]) -> StopGuard {
    let k = publish_pending(home, add, true);
    StopGuard { home: k }
}

/// Persists pending stops published by `begin_stop`.
pub(crate) fn persist(home: &Path) -> Result<(), String> {
    save(home)
}

/// Adds stops. They are in force from the first line, in memory, and then saved. `Err`: they are in force and not on
/// disk, so they would not outlive this core; until a save works or the owner resumes, nothing of Hands runs.
pub fn set(home: &Path, add: &[LatchScope]) -> Result<(), String> {
    publish_pending(home, add, false);
    save(home)
}

/// Writes the stops on disk with everything that still waits in memory. What reached the disk leaves memory.
fn save(home: &Path) -> Result<(), String> {
    let _one = writer();
    save_locked(home)
}

/// Caller must hold `writer()`.
fn save_locked(home: &Path) -> Result<(), String> {
    let k = key(home);
    let (snap_gen, waiting): (u64, Vec<LatchScope>) = {
        let all = held();
        match all.get(&k) {
            Some(h) => (h.epoch, h.pending.iter().map(|(s, _)| s.clone()).collect()),
            None => (0, Vec::new()),
        }
    };
    let mut next = read(home).unwrap_or_else(|| vec![LatchScope::All]);
    for scope in &waiting {
        if !next.iter().any(|s| s.same(scope)) {
            next.push(scope.clone());
        }
    }
    if next.contains(&LatchScope::All) || next.len() > SCOPES_MAX {
        next = vec![LatchScope::All];
    }
    let saved = write(home, &next);
    let mut all = held();
    let h = all.entry(k).or_default();
    h.epoch = next_gen();
    match &saved {
        Ok(()) => {
            // Only remove pending entries snapshotted before `write`; newer concurrent stops stay.
            h.pending.retain(|(_, g)| *g > snap_gen);
            if h.pending.is_empty() {
                h.unsaved = None;
            }
        }
        Err(e) => {
            eprintln!("hands stop: not saved, held in memory until this core ends: {e}");
            h.unsaved = Some(e.clone());
        }
    }
    saved.map_err(|e| not_saved(&e))
}

/// The owner's "Resume Hands": clears every stop. On an error the Stop stays.
pub fn resume(home: &Path) -> Result<(), String> {
    let _one = writer();
    let k = key(home);
    let failed = |e: String| format!("Hands stays stopped: {e}");
    let snap_marker = marker_snapshot(home);
    if let MarkerSnapshot::Unreadable(e) = snap_marker {
        return Err(failed(e));
    }
    let snap_gen = held().get(&k).map_or(0, |h| h.epoch);
    write(home, &[]).map_err(failed)?;
    #[cfg(test)]
    TEST_BEFORE_RESUME_UNLINK.with(|hook| {
        if let Some(f) = hook.borrow_mut().as_mut() {
            f();
        }
    });
    let newer_marker = match &snap_marker {
        MarkerSnapshot::Absent => marker_waits(home),
        MarkerSnapshot::Present(expected) => match marker_snapshot(home) {
            MarkerSnapshot::Absent => false,
            MarkerSnapshot::Present(ref cur) if cur == expected => {
                remove_marker(home).map_err(failed)?;
                false
            }
            MarkerSnapshot::Present(_) | MarkerSnapshot::Unreadable(_) => true,
        },
        MarkerSnapshot::Unreadable(_) => unreachable!(),
    };
    #[cfg(test)]
    TEST_AFTER_RESUME_WRITE.with(|hook| {
        if let Some(f) = hook.borrow_mut().as_mut() {
            f();
        }
    });
    let newer_stop = {
        let mut all = held();
        if let Some(h) = all.get_mut(&k) {
            h.epoch = next_gen();
            // Never discard stops that arrived after this resume snapshotted `snap_gen`.
            h.pending.retain(|(_, g)| *g > snap_gen);
            if h.pending.is_empty() && h.draining == 0 {
                h.unsaved = None;
                h.tried = None;
                false
            } else {
                true
            }
        } else {
            false
        }
    };
    if newer_marker {
        // Never unlink a helper marker that appeared or changed after snapshot; keep Hands stopped.
        let _ = write(home, &[LatchScope::All]);
        return Err(failed("a newer Stop arrived".into()));
    }
    if newer_stop {
        // Re-persist the newer stop immediately while holding `writer()` so disk never stays empty.
        let _ = save_locked(home);
    }
    Ok(())
}

fn remove_marker(home: &Path) -> Result<(), String> {
    match std::fs::remove_file(home.join(MARKER_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn remove_marker_if_unchanged_best_effort(home: &Path, expected: Option<&MarkerId>) {
    let Some(expected) = expected else { return };
    let _one = writer();
    if let MarkerSnapshot::Present(ref cur) = marker_snapshot(home)
        && cur == expected
        && let Err(e) = remove_marker(home)
    {
        eprintln!("hands stop: the helper's marker stays: {e}");
    }
}

/// Turns a waiting helper marker into the latch. `Some` when there was one: the caller then ends every lease too.
/// The marker goes only once the latch is on disk, so a crash between the two loses nothing. `Some(Err)`: the stop is
/// in force and not saved, and the marker stays.
pub fn take_marker(home: &Path) -> Option<Result<(), String>> {
    let expected = snapshot_marker_if_waiting(home)?;
    let saved = set(home, &[LatchScope::All]);
    if saved.is_ok() {
        remove_marker_if_unchanged_best_effort(home, expected.as_ref());
    }
    Some(saved)
}

/// A closed chat's own stop has nothing left to cover.
pub fn forget_session(home: &Path, session_id: &str) {
    clear(home, &[LatchScope::Session(session_id.to_string())]);
}

/// The owner's Yes on a new lease: the single stops of that chat and that app are over.
pub fn allow_again(home: &Path, session_id: &str, bundle_id: &str) {
    clear(
        home,
        &[
            LatchScope::Session(session_id.to_string()),
            LatchScope::App(bundle_id.to_string()),
        ],
    );
}

/// The app is off the owner's list, so its own stop has nothing left to cover.
pub fn forget_app(home: &Path, bundle_id: &str) {
    clear(home, &[LatchScope::App(bundle_id.to_string())]);
}

/// Clears single stops, on disk and in memory. A stop of everything stays. Never clears `unsaved`
/// (`Standing::Shut`) unless the resulting state actually persists to disk.
fn clear(home: &Path, gone: &[LatchScope]) {
    let _one = writer();
    let k = key(home);
    let stays = |s: &LatchScope| !gone.iter().any(|g| g.same(s));
    let (snap_gen, pending, had_unsaved) = {
        let all = held();
        match all.get(&k) {
            Some(h) => (
                h.epoch,
                h.pending.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>(),
                h.unsaved.is_some(),
            ),
            None => (0, Vec::new(), false),
        }
    };
    let Some(disk) = read(home) else { return };
    let mut next: Vec<LatchScope> = disk.iter().filter(|s| stays(s)).cloned().collect();
    for scope in &pending {
        if stays(scope) && !next.iter().any(|s| s.same(scope)) {
            next.push(scope.clone());
        }
    }
    if next.contains(&LatchScope::All) || next.len() > SCOPES_MAX {
        next = vec![LatchScope::All];
    }
    let disk_unchanged =
        disk.len() == next.len() && disk.iter().all(|s| next.iter().any(|x| x.same(s)));
    let pending_has_gone = pending.iter().any(|s| !stays(s));
    if !had_unsaved && disk_unchanged && !pending_has_gone {
        return;
    }
    if let Err(e) = write(home, &next) {
        eprintln!("hands stop: a single stop stays: {e}");
        return;
    }
    let mut all = held();
    if let Some(h) = all.get_mut(&k) {
        h.epoch = next_gen();
        // Only clear pending entries <= snap_gen; any stop arriving during `write` stays intact.
        h.pending.retain(|(_, g)| *g > snap_gen);
        if h.pending.is_empty() {
            h.unsaved = None;
        }
    }
}

#[cfg(test)]
#[path = "latch_tests.rs"]
mod tests;
