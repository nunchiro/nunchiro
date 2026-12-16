//! Who steers a session's Mac-app actions: its steering epoch, the owner's stop, and Takeover.
//!
//! Every message or stop from the owner, every schedule run and every new agent process starts a new epoch. A snapshot
//! belongs to the epoch it was asked in, and an acting verb or an open Step card holds only while its `Stamp` is the
//! session's present one. So a turn that the owner already steered away from cannot act with what it saw before.
//!
//! An owner Stop, Esc or Takeover also puts up the stop fence: the session does not act at all until the owner or a
//! schedule speaks to it again, even with a fresh snapshot.
//!
//! In memory only. A core restart forgets every snapshot and every open Step, so an old one is refused, never guessed.
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Snapshots remembered for one session. The helper keeps fewer.
const SNAPSHOTS_MAX: usize = 64;
/// A Takeover the owner forgot ends by itself after this.
pub const TAKEOVER_MS: u64 = 30 * 60 * 1000;

/// The moment of a session's life an action was decided in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub epoch: u64,
    /// The agent process (`pid:started`, or `acp:started:pid`); empty while none is known.
    pub incarnation: String,
    /// This core's run.
    pub boot: String,
}

/// What moved the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Steer {
    OwnerPrompt,
    Schedule,
    HandBack,
    OwnerStop,
    Takeover,
    /// Something else ended what the session knew: a lease was revoked, another agent process runs, text was typed
    /// and not sent.
    Moved,
}

impl Steer {
    /// `Some(true)` puts the stop fence up, `Some(false)` takes it down, `None` leaves it.
    fn fence(self) -> Option<bool> {
        match self {
            Self::OwnerPrompt | Self::Schedule | Self::HandBack => Some(false),
            Self::OwnerStop | Self::Takeover => Some(true),
            Self::Moved => None,
        }
    }
}

/// Why a verb may not run now: the hand-off `reason` and the words for the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub reason: &'static str,
    pub detail: &'static str,
}

const IN_CONTROL: Held = Held {
    reason: "owner_in_control",
    detail: "The owner works in this app now. Do not act in it and do not look at it. End your turn; a message comes when the owner hands it back.",
};
const STOPPED: Held = Held {
    reason: "owner_stopped",
    detail: "The owner stopped your Mac-app actions. Do not act again before the owner's next message. End your turn.",
};
pub const STALE: Held = Held {
    reason: "ref_stale",
    detail: "This snapshot is from before the last message or is unknown. Take a fresh snapshot and decide again.",
};

struct Seat {
    epoch: u64,
    incarnation: String,
    stopped: bool,
    /// `(snapshot id, epoch it was asked in)`, oldest first.
    snapshots: VecDeque<(String, u64)>,
}

struct Taken {
    session_id: String,
    bundle_id: String,
    since_ms: u64,
}

#[derive(Default)]
struct Book {
    seats: HashMap<String, Seat>,
    taken: Vec<Taken>,
}

fn book(home: &Path) -> Arc<Mutex<Book>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<Book>>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

fn with<T>(home: &Path, f: impl FnOnce(&mut Book) -> T) -> T {
    let arc = book(home);
    let mut book = arc.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut book)
}

/// Epochs are drawn from one counter for the whole core, so a session that is closed and opened again under the same id
/// never gets an old number back.
fn next_epoch() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

fn seat<'a>(b: &'a mut Book, session_id: &str) -> &'a mut Seat {
    b.seats
        .entry(session_id.to_string())
        .or_insert_with(|| Seat {
            epoch: next_epoch(),
            incarnation: String::new(),
            stopped: false,
            snapshots: VecDeque::new(),
        })
}

fn boot() -> &'static str {
    static BOOT: OnceLock<String> = OnceLock::new();
    BOOT.get_or_init(|| crate::store::new_id().unwrap_or_else(|_| "no-boot-id".into()))
}

pub fn stamp(home: &Path, session_id: &str) -> Stamp {
    with(home, |b| {
        let seat = seat(b, session_id);
        Stamp {
            epoch: seat.epoch,
            incarnation: seat.incarnation.clone(),
            boot: boot().to_string(),
        }
    })
}

/// `stamp` is still the session's present one.
pub fn current(home: &Path, session_id: &str, stamp: &Stamp) -> bool {
    self::stamp(home, session_id) == *stamp
}

/// Reports the agent process that runs the session now. Another process than before starts a new epoch. Returns what
/// `advance` does.
pub fn seen(home: &Path, session_id: &str, incarnation: &str) -> Vec<String> {
    let changed = with(home, |b| {
        let seat = seat(b, session_id);
        let before = std::mem::replace(&mut seat.incarnation, incarnation.to_string());
        !before.is_empty() && before != incarnation
    });
    if changed {
        return advance(home, session_id, Steer::Moved);
    }
    Vec::new()
}

/// Starts a new epoch. The epoch moves first, so nothing new starts under the old one; then the session's open Steps
/// end, its queued acting jobs end as "nothing ran", and the helper is told to stop a running one before its write.
/// The session's leases stay. Returns the ids of the cards whose Step ended, for the caller to close.
pub fn advance(home: &Path, session_id: &str, why: Steer) -> Vec<String> {
    let epoch = with(home, |b| {
        let seat = seat(b, session_id);
        seat.epoch = next_epoch();
        if let Some(stopped) = why.fence() {
            seat.stopped = stopped;
        }
        seat.epoch
    });
    super::broker::for_home(home).abort_queued_for(session_id, epoch);
    super::step::end_session(home, session_id)
}

/// The owner stopped everything: a new epoch and the stop fence for every session.
pub fn stop_all(home: &Path) {
    let all: Vec<String> = with(home, |b| b.seats.keys().cloned().collect());
    for session_id in all {
        advance(home, &session_id, Steer::OwnerStop);
    }
}

/// The owner's Yes on a lease asked for after a stop is the owner speaking to the session again.
pub fn lift_fence(home: &Path, session_id: &str) {
    with(home, |b| {
        if let Some(seat) = b.seats.get_mut(session_id) {
            seat.stopped = false;
        }
    });
}

/// Binds a snapshot to the epoch it was asked in: `stamp` is from before the helper read the app.
pub fn note_snapshot(home: &Path, session_id: &str, snapshot_id: &str, stamp: &Stamp) {
    with(home, |b| {
        let seat = seat(b, session_id);
        seat.snapshots.retain(|(id, _)| id != snapshot_id);
        if seat.snapshots.len() >= SNAPSHOTS_MAX {
            seat.snapshots.pop_front();
        }
        seat.snapshots
            .push_back((snapshot_id.to_string(), stamp.epoch));
    });
}

/// Whether the session may act in the app with this snapshot now.
pub fn check_act(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    snapshot_id: &str,
) -> Result<(), Held> {
    check_read(home, bundle_id)?;
    with(home, |b| {
        let seat = seat(b, session_id);
        if seat.stopped {
            return Err(STOPPED);
        }
        seat.snapshots
            .iter()
            .any(|(id, epoch)| id == snapshot_id && *epoch == seat.epoch)
            .then_some(())
            .ok_or(STALE)
    })
}

/// Whether any session may look at the app now: not while the owner works in it.
pub fn check_read(home: &Path, bundle_id: &str) -> Result<(), Held> {
    let taken = with(home, |b| {
        b.taken
            .iter()
            .any(|t| t.bundle_id.eq_ignore_ascii_case(bundle_id.trim()))
    });
    if taken { Err(IN_CONTROL) } else { Ok(()) }
}

/// The owner works in the app now. Asked again, it starts its 30 minutes again.
pub fn take_over(home: &Path, session_id: &str, bundle_id: &str, now_ms: u64) -> Vec<String> {
    with(home, |b| {
        drop_taken(b, session_id, bundle_id);
        b.taken.push(Taken {
            session_id: session_id.to_string(),
            bundle_id: bundle_id.trim().to_string(),
            since_ms: now_ms,
        });
    });
    advance(home, session_id, Steer::Takeover)
}

/// Ends a Takeover. `false` when there was none.
pub fn hand_back(home: &Path, session_id: &str, bundle_id: &str) -> bool {
    if !with(home, |b| drop_taken(b, session_id, bundle_id)) {
        return false;
    }
    advance(home, session_id, Steer::HandBack);
    true
}

fn drop_taken(b: &mut Book, session_id: &str, bundle_id: &str) -> bool {
    let before = b.taken.len();
    b.taken.retain(|t| {
        !(t.session_id == session_id && t.bundle_id.eq_ignore_ascii_case(bundle_id.trim()))
    });
    b.taken.len() != before
}

/// Takeovers older than 30 minutes end. Returns their `(session, app)` for a line to the session; its stop fence
/// stays, since nobody spoke to it.
pub fn expire_takeovers(home: &Path, now_ms: u64) -> Vec<(String, String)> {
    with(home, |b| {
        let mut gone = Vec::new();
        b.taken.retain(|t| {
            let live = now_ms.saturating_sub(t.since_ms) < TAKEOVER_MS;
            if !live {
                gone.push((t.session_id.clone(), t.bundle_id.clone()));
            }
            live
        });
        gone
    })
}

/// The session is closed or another one took its place.
pub fn forget(home: &Path, session_id: &str) {
    advance(home, session_id, Steer::OwnerStop);
    with(home, |b| {
        b.seats.remove(session_id);
        b.taken.retain(|t| t.session_id != session_id);
    });
}

#[cfg(test)]
#[path = "steer_tests.rs"]
mod tests;
