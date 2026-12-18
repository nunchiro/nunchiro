//! Who steers a session's Mac-app actions: its steering epoch, the owner's stop, and Takeover.
//!
//! Every message or stop from the owner, every schedule run and every new agent process starts a new epoch. A snapshot
//! belongs to the epoch it was asked in, and an acting verb or an open Step card holds only while its `Stamp` is the
//! session's present one. So a turn that the owner already steered away from cannot act with what it saw before.
//!
//! An owner Stop, Esc or Takeover also puts up the stop fence: the session does not act at all until the owner speaks to
//! it again, even with a fresh snapshot. A schedule's run does not count as the owner speaking. The owner's Yes on a
//! lease asked for after the stop opens that one app again and no other, and a lease card from before the stop opens
//! nothing.
//!
//! In memory only. A core restart forgets every snapshot and every open Step, so an old one is refused, never guessed.
//! What has to outlive a restart (Esc in an app, Pause, a stop of everything) is in `latch` too.
use nunchiro_vocab::VerifiedPlace;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Snapshots remembered for one session. The helper keeps fewer.
const SNAPSHOTS_MAX: usize = 64;
/// Lease cards remembered for one session. A forgotten one opens nothing after a stop, so the cap fails closed.
const LEASE_CARDS_MAX: usize = 32;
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
    /// Something else ended what the session knew: a lease was revoked or replaced, another agent process runs, text
    /// was typed and not sent, another agent wrote to it.
    Moved,
}

impl Steer {
    /// `Some(true)` puts the stop fence up, `Some(false)` takes it down, `None` leaves it.
    fn fence(self) -> Option<bool> {
        match self {
            Self::OwnerPrompt | Self::HandBack => Some(false),
            Self::OwnerStop | Self::Takeover => Some(true),
            Self::Schedule | Self::Moved => None,
        }
    }
}

/// Why a verb may not run now: the hand-off `reason` and the words for the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub reason: &'static str,
    pub detail: &'static str,
}

impl Held {
    /// As the refusal of a request.
    pub fn told(self) -> String {
        nunchiro_wire::HandsRefusalCode::Handoff
            .format(&format!("{}: {}", self.reason, self.detail))
    }
}

const IN_CONTROL: Held = Held {
    reason: "owner_in_control",
    detail: "The owner works in this app now. Do not act in it and do not look at it. End your turn; a message comes when the owner hands it back.",
};
/// The owner signed in here by hand (`taint`).
pub const SIGNED_IN: Held = Held {
    reason: "would_show_secret",
    detail: "The owner signed in by hand in this app. Until its sign-in form is gone, the app quits or the owner clears the lock, you get none of its text and no picture, and you cannot act in it. Do not try another way. Go on with other work or tell the owner.",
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
    /// The epoch the last stop started.
    stopped_at: u64,
    /// Apps the owner opened again since that stop.
    freed: Vec<String>,
    /// `(snapshot id, epoch it was asked in)`, oldest first.
    snapshots: VecDeque<(String, u64)>,
    /// Open lease cards, `(card id, epoch it was asked in)`, oldest first.
    lease_cards: VecDeque<(String, u64)>,
}

impl Seat {
    /// Whether the stop holds for this app: the owner did not open it again since.
    fn fenced(&self, bundle_id: &str) -> bool {
        let freed = |app: &String| app.eq_ignore_ascii_case(bundle_id.trim());
        self.stopped && !self.freed.iter().any(freed)
    }

    /// Whether what was asked in `epoch` is from before the stop that holds now.
    fn before_stop(&self, epoch: u64) -> bool {
        self.stopped && epoch < self.stopped_at
    }
}

/// The owner works in an app by hand.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Taken {
    pub session_id: String,
    pub bundle_id: String,
    pub since_ms: u64,
    /// What Nunchiro read when the owner began; another address later is a warning.
    #[serde(skip)]
    pub place: VerifiedPlace,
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
            stopped_at: 0,
            freed: Vec::new(),
            snapshots: VecDeque::new(),
            lease_cards: VecDeque::new(),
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
/// The session's leases stay. A stop also ends the lease cards that still wait. Returns the ids of the cards that
/// ended, for the caller to close.
pub fn advance(home: &Path, session_id: &str, why: Steer) -> Vec<String> {
    let (epoch, lease_cards) = with(home, |b| {
        let seat = seat(b, session_id);
        seat.epoch = next_epoch();
        let mut ended = VecDeque::new();
        if let Some(stopped) = why.fence() {
            seat.stopped = stopped;
            seat.freed.clear();
            if stopped {
                seat.stopped_at = seat.epoch;
                ended = std::mem::take(&mut seat.lease_cards);
            }
        }
        (seat.epoch, ended)
    });
    if why.fence() == Some(false) {
        super::latch::unpause(home, session_id);
    }
    super::broker::for_home(home).abort_queued_for(session_id, epoch);
    let mut cards = super::step::end_session(home, session_id);
    cards.extend(lease_cards.into_iter().map(|(card, _)| card));
    cards
}

/// The owner stopped everything: a new epoch and the stop fence for every session.
pub fn stop_all(home: &Path) {
    let all: Vec<String> = with(home, |b| b.seats.keys().cloned().collect());
    for session_id in all {
        advance(home, &session_id, Steer::OwnerStop);
    }
}

/// The owner's "Resume Hands" takes every stop down. A session whose app the owner works in stays as it is.
pub fn resume_all(home: &Path) {
    with(home, |b| {
        for (session_id, seat) in &mut b.seats {
            if !b.taken.iter().any(|t| t.session_id == *session_id) {
                seat.stopped = false;
                seat.freed.clear();
            }
        }
    });
}

/// Binds a lease card to the moment its session asked: `stamp` is from before the card. `false` when the owner
/// stopped the session meanwhile, so the card has to close again.
pub fn note_lease_card(home: &Path, session_id: &str, card_id: &str, stamp: &Stamp) -> bool {
    with(home, |b| {
        let seat = seat(b, session_id);
        if seat.before_stop(stamp.epoch) {
            return false;
        }
        seat.lease_cards.retain(|(id, _)| id != card_id);
        if seat.lease_cards.len() >= LEASE_CARDS_MAX {
            seat.lease_cards.pop_front();
        }
        seat.lease_cards
            .push_back((card_id.to_string(), stamp.epoch));
        true
    })
}

/// Whether a Yes on this lease card still counts. After a stop only a card asked for since then does.
pub fn lease_card_holds(home: &Path, session_id: &str, card_id: &str) -> bool {
    with(home, |b| {
        let seat = seat(b, session_id);
        let asked = seat.lease_cards.iter().find(|(id, _)| id == card_id);
        !seat.before_stop(asked.map_or(0, |(_, epoch)| *epoch))
    })
}

/// The owner said Yes to a lease asked for after the stop: the session may act in that one app again.
pub fn free_app(home: &Path, session_id: &str, bundle_id: &str) {
    with(home, |b| {
        let seat = seat(b, session_id);
        if seat.stopped {
            seat.freed.push(bundle_id.trim().to_string());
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
        if seat.fenced(bundle_id) {
            return Err(STOPPED);
        }
        seat.snapshots
            .iter()
            .any(|(id, epoch)| id == snapshot_id && *epoch == seat.epoch)
            .then_some(())
            .ok_or(STALE)
    })
}

/// Whether the owner's stop holds for the session in this app.
pub(crate) fn fenced(home: &Path, session_id: &str, bundle_id: &str) -> bool {
    with(home, |b| seat(b, session_id).fenced(bundle_id))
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
pub fn take_over(home: &Path, session_id: &str, place: VerifiedPlace, now_ms: u64) -> Vec<String> {
    with(home, |b| {
        drop_taken(b, session_id, &place.bundle_id);
        b.taken.push(Taken {
            session_id: session_id.to_string(),
            bundle_id: place.bundle_id.clone(),
            since_ms: now_ms,
            place,
        });
    });
    advance(home, session_id, Steer::Takeover)
}

/// The apps the owner works in now.
pub fn taken(home: &Path) -> Vec<Taken> {
    with(home, |b| b.taken.clone())
}

pub fn taken_by(home: &Path, session_id: &str, bundle_id: &str) -> Option<Taken> {
    taken(home)
        .into_iter()
        .find(|t| t.session_id == session_id && t.bundle_id.eq_ignore_ascii_case(bundle_id.trim()))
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
/// stays, since nobody spoke to it. One whose sign-in lock cannot be kept does not end: agents would see the app again.
pub fn expire_takeovers(home: &Path, now_ms: u64) -> Vec<(String, String)> {
    with(home, |b| {
        let mut gone = Vec::new();
        b.taken.retain(|t| {
            let live = now_ms.saturating_sub(t.since_ms) < TAKEOVER_MS || !kept(home, t, now_ms);
            if !live {
                gone.push((t.session_id.clone(), t.bundle_id.clone()));
            }
            live
        });
        gone
    })
}

fn kept(home: &Path, t: &Taken, now_ms: u64) -> bool {
    super::taint::keep(home, &t.bundle_id, now_ms)
        .inspect_err(|e| eprintln!("hands: the owner's time in {} goes on: {e}", t.bundle_id))
        .is_ok()
}

/// The session is closed or another one took its place. The owner can still be typing in an app they took from it: the
/// sign-in lock hides that app from every other session.
pub fn forget(home: &Path, session_id: &str, now_ms: u64) {
    advance(home, session_id, Steer::OwnerStop);
    with(home, |b| {
        b.seats.remove(session_id);
        b.taken
            .retain(|t| t.session_id != session_id || !kept(home, t, now_ms));
    });
}

#[cfg(test)]
#[path = "steer_tests.rs"]
mod tests;
