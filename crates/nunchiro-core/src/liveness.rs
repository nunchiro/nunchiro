//! ORCH-2 §2.4, §2.5 (O2-05, O2-10 live switch): seat state and the item stall watch, as pure functions.
//!
//! A `SeatState` is derived on every read from what the registry, the queue and the ledger know now. It is never
//! stored and never typed by an agent. The watch judges items, not seats: one first-match table per open item names
//! the next actor and whether a quiet tree earns an alert, and each episode `(item, revision, status)` gets at most
//! three lines (A1 to the next actor, A2 to its parent, A3 one Digest line). A delivery hold is a transport state,
//! never a stall.
//!
//! `orch.kernel` defaults to `"live"` (`live.rs`); `"shadow"` logs shadow decisions via `shadow.rs` only;
//! `"off"` disables the liveness watch.
use serde::Serialize;
use std::path::PathBuf;

pub mod live;
pub mod shadow;

/// Typed outcome of [`crate::sessions::Sessions::core_may`] / [`crate::sessions::Sessions::core_line`]
/// distinguishing benign TOCTOU skips (seat stopped, token revoked, auto-advance off) from real
/// delivery failures so callers never pollute project rooms on a skip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CoreLineErr {
    Skipped(&'static str),
    Failed(String),
}
impl std::fmt::Display for CoreLineErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Skipped(msg) => f.write_str(msg),
            Self::Failed(msg) => f.write_str(msg),
        }
    }
}
impl From<CoreLineErr> for String {
    fn from(err: CoreLineErr) -> Self {
        match err {
            CoreLineErr::Skipped(msg) => msg.into(),
            CoreLineErr::Failed(msg) => msg,
        }
    }
}

/// What the registry knows about one seat's session now (`Sessions::seat_facts`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    pub live: bool,
    pub working: bool,
    /// It waits for someone (a question or permission card, `agent ask --wait`): not stalled.
    pub waits: bool,
    /// Its last activity and its last start or prompt (ms).
    pub last: u64,
    pub since: u64,
    /// Its oldest queued send row: id and time.
    pub queued: Option<(String, u64)>,
    pub cwd: PathBuf,
}

const MIN: u64 = 60_000;
/// A seat marked working with no activity this long is `Quiet`: its liveness is not proven (as `advance.rs`).
pub const QUIET_MS: u64 = 25 * MIN;
/// The item facts unchanged and its tree quiet this long: A1 is due.
pub const STALL_MS: u64 = 20 * MIN;
/// A1 to A2, and A2 to A3.
pub const STEP_MS: u64 = 10 * MIN;

#[cfg(debug_assertions)]
fn debug_threshold_ms(var: &str, default: u64) -> u64 {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|ms| ms.max(1_000))
        .unwrap_or(default)
}

/// Effective quiet threshold for a working seat (`QUIET_MS` in release; overridable via `NUNCHIRO_LIVENESS_QUIET_MS` >= 1000 ms in debug builds).
pub fn quiet_ms() -> u64 {
    #[cfg(debug_assertions)]
    {
        debug_threshold_ms("NUNCHIRO_LIVENESS_QUIET_MS", QUIET_MS)
    }
    #[cfg(not(debug_assertions))]
    {
        QUIET_MS
    }
}

/// Effective stall threshold for A1 (`STALL_MS` in release; overridable via `NUNCHIRO_LIVENESS_STALL_MS` >= 1000 ms in debug builds).
pub fn stall_ms() -> u64 {
    #[cfg(debug_assertions)]
    {
        debug_threshold_ms("NUNCHIRO_LIVENESS_STALL_MS", STALL_MS)
    }
    #[cfg(not(debug_assertions))]
    {
        STALL_MS
    }
}

/// Effective step threshold between A1->A2 and A2->A3 (`STEP_MS` in release; overridable via `NUNCHIRO_LIVENESS_STEP_MS` >= 1000 ms in debug builds).
pub fn step_ms() -> u64 {
    #[cfg(debug_assertions)]
    {
        debug_threshold_ms("NUNCHIRO_LIVENESS_STEP_MS", STEP_MS)
    }
    #[cfg(not(debug_assertions))]
    {
        STEP_MS
    }
}
/// A `Held(Unknown)` row this old writes its one Digest line.
pub const HOLD_DIGEST_MS: u64 = 5 * MIN;
/// The most lines one episode gets.
pub const LINES: u8 = 3;
/// The status of an open item whose live writers all ended their turn, cleanly or not: one line to the coordinator (to
/// the Digest when none can be told here), never to a writer.
const FINISHED: &str = "finished";
/// What a seat whose queued row waits behind the owner's draft shows (§2.5).
pub const DRAFT_NOTE: &str = "held: your draft is in the box";

/// Why a queued message cannot be typed into a seat now (§2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldCause {
    PromptOpen,
    Dialog,
    ComposerDraft,
    Busy,
    Unknown,
}

/// §2.4: a seat's state, derived on every read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatState {
    Starting,
    Working,
    /// Turn ended; a descendant is live or `Unknown` and not `Resting`.
    WaitingForChildren,
    /// Its item has an open `Wait`.
    WaitingExternal,
    /// A pending owner decision: permission, question, plan, dialog, owner ask.
    NeedsYou,
    QuotaHeld,
    Held(HoldCause),
    /// Turn ended, nothing owed to it.
    Resting,
    /// Marked working, no activity for `QUIET_MS`: liveness not proven.
    Quiet,
    /// Exit observed.
    Ended,
    /// Not observable: other machine offline, registry unreadable, core just restarted.
    Unknown,
}

/// What the core observed about one seat, the input of `state`. `Default` is an observed, resting seat.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeatFacts {
    /// True when the core cannot see the seat now (its machine is offline, the registry is unreadable, the core
    /// has just restarted and not yet found it again) and has no record of its exit.
    pub unobserved: bool,
    pub ended: bool,
    pub starting: bool,
    pub working: bool,
    /// Last activity (ms); 0 when it never moved.
    pub last: u64,
    pub needs_owner: bool,
    pub quota: bool,
    pub held: Option<HoldCause>,
    /// A descendant seat is live or `Unknown` and not `Resting`.
    pub children: bool,
    /// Its item has an open `Wait`.
    pub item_wait: bool,
}

/// §2.4: the state of a seat with facts `f` at `now`. First match wins: what the core cannot see is `Unknown`
/// before anything else, an observed exit is `Ended`, and an owner decision outranks every transport or work state.
pub fn state(f: &SeatFacts, now: u64) -> SeatState {
    use SeatState::*;
    if f.unobserved {
        return Unknown;
    }
    if f.ended {
        return Ended;
    }
    if f.needs_owner {
        return NeedsYou;
    }
    if f.quota {
        return QuotaHeld;
    }
    if let Some(cause) = f.held {
        return Held(cause);
    }
    if f.starting {
        return Starting;
    }
    if f.working {
        // A seat that never moved has no quiet to count yet.
        return if f.last != 0 && now.saturating_sub(f.last) >= quiet_ms() {
            Quiet
        } else {
            Working
        };
    }
    if f.item_wait {
        return WaitingExternal;
    }
    if f.children {
        return WaitingForChildren;
    }
    Resting
}

impl SeatState {
    /// T1: `Quiet` and `Unknown` count as live for the writer lock, the close guard and every policy. Only an
    /// observed exit is not live.
    pub fn counts_live(self) -> bool {
        self != SeatState::Ended
    }
    /// The tree condition (§2.5): a seat in one of these states keeps its item's watch silent. `Held(Busy)` is
    /// mid-turn, so it moves too; `Held(PromptOpen | Dialog)` is an owner decision, like `NeedsYou`.
    pub fn moving(self) -> bool {
        use SeatState::*;
        matches!(
            self,
            Working | Starting | WaitingExternal | NeedsYou | Held(HoldCause::Busy)
        ) || self.needs_owner()
    }
    /// The owner already has this seat's decision in front of them: no stall card on top of it.
    pub fn needs_owner(self) -> bool {
        matches!(
            self,
            SeatState::NeedsYou | SeatState::Held(HoldCause::PromptOpen | HoldCause::Dialog)
        )
    }
}

/// T3: auto-close acts only on a settled seat that rests, never with `--keep-open`. (The worktree's own check,
/// dirty or unmerged, is `worktree_clean.rs`'s and comes after this.)
pub fn may_auto_close(settled: bool, state: SeatState, keep_open: bool) -> bool {
    settled && state == SeatState::Resting && !keep_open
}

/// What a delivery hold shows instead of a stall card (§2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldNote {
    /// `PromptOpen` or `Dialog`: the seat is already `NeedsYou`; its card is the only one.
    NoSecondCard,
    /// `ComposerDraft`: `DRAFT_NOTE` on the seat.
    DraftInBox,
    /// `Busy`: it is typed at turn end.
    AtTurnEnd,
    /// `Unknown` held longer than `HOLD_DIGEST_MS`: one Digest line.
    Digest,
}

/// The note of a hold of `cause` whose row was queued at `since`; `None` while an unknown hold is younger than
/// `HOLD_DIGEST_MS`.
pub fn hold_note(cause: HoldCause, since: u64, now: u64) -> Option<HoldNote> {
    Some(match cause {
        HoldCause::PromptOpen | HoldCause::Dialog => HoldNote::NoSecondCard,
        HoldCause::ComposerDraft => HoldNote::DraftInBox,
        HoldCause::Busy => HoldNote::AtTurnEnd,
        HoldCause::Unknown if now.saturating_sub(since) > HOLD_DIGEST_MS => HoldNote::Digest,
        HoldCause::Unknown => return None,
    })
}

/// A verdict recorded at the item's current revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Changes,
}

/// One seat of an item's tree, as the watch reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatView {
    pub id: String,
    /// The seat that started it; `None` for a root.
    pub parent: Option<String>,
    pub state: SeatState,
    /// Last activity (ms).
    pub last: u64,
    /// The seat and the message id it waits on another agent for (`agent ask --wait`), if any.
    pub waits_on: Option<(String, String)>,
    /// A descendant of this seat moves now (T4).
    pub descendants_moving: bool,
}

/// What the watch reads of one open item (§2.5).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ItemFacts {
    pub id: String,
    /// `R`: the item's revision now.
    pub revision: String,
    pub owner_custody: bool,
    pub owner_ask: bool,
    /// An open `Wait` with a live watch.
    pub wait_live: bool,
    /// The live writer that holds the item: one whose turn has not ended, when there is one.
    pub writer: Option<String>,
    /// A `Signal` or a verdict at `R`.
    pub settled: bool,
    /// The live writers whose last turn began on this item and ended, each with that turn's number.
    pub ended: Vec<(String, u64)>,
    /// The line about each of those turns already went.
    pub told: bool,
    pub gate_needs_verdict: bool,
    pub verdict: Option<Verdict>,
    /// The coordinator, outside the item's tree.
    pub coordinator: Option<SeatView>,
    /// The item's tree: its seats and their descendants.
    pub seats: Vec<SeatView>,
}

impl ItemFacts {
    fn has_ended(&self, seat: &str) -> bool {
        self.ended.iter().any(|(w, _)| w == seat)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NextActor {
    Owner,
    External,
    Writer(String),
    Coordinator,
}

/// The first matching row of §2.5's table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Next {
    pub actor: NextActor,
    /// The row's name, part of the episode key.
    pub status: &'static str,
    pub alert: bool,
    /// A deadlock's message ids, in cycle order.
    pub cites: Vec<String>,
}

fn row(actor: NextActor, status: &'static str, alert: bool) -> Next {
    Next {
        actor,
        status,
        alert,
        cites: vec![],
    }
}

/// §2.5's table, first match; `None` when nothing is owed (settled, and the gate needs no verdict). When the
/// coordinator is next but its own owner decision is open, the owner is next: that card is already in front of them.
pub fn next_actor(item: &ItemFacts) -> Option<Next> {
    let next = table(item)?;
    let asking = item
        .coordinator
        .as_ref()
        .is_some_and(|c| c.state.needs_owner());
    if next.actor == NextActor::Coordinator && asking {
        return Some(row(NextActor::Owner, "owner", false));
    }
    Some(next)
}

fn table(item: &ItemFacts) -> Option<Next> {
    if item.owner_custody || item.owner_ask || item.seats.iter().any(|s| s.state.needs_owner()) {
        return Some(row(NextActor::Owner, "owner", false));
    }
    if item.wait_live {
        return Some(row(NextActor::External, "external", false));
    }
    if let Some(cites) = deadlock(&item.seats) {
        return Some(Next {
            cites,
            ..row(NextActor::Coordinator, "deadlock", true)
        });
    }
    if let Some(w) = item.writer.as_ref().filter(|_| !item.settled) {
        if item.has_ended(w) {
            return Some(row(NextActor::Coordinator, FINISHED, !item.told));
        }
        return Some(row(NextActor::Writer(w.clone()), "writing", true));
    }
    match item.verdict {
        Some(Verdict::Changes) => Some(row(NextActor::Coordinator, "changes", true)),
        Some(Verdict::Pass) => Some(row(NextActor::Coordinator, "passed", true)),
        None if item.settled && item.gate_needs_verdict => {
            Some(row(NextActor::Coordinator, "needs_verdict", true))
        }
        None => None,
    }
}

/// §2.5 deadlock: every live seat of the tree waits on another agent, none moves, and the waits close a cycle. The
/// message ids of the first cycle found (walking from each seat in order), in cycle order. An ended seat is history:
/// it neither blocks the check nor joins a cycle. A wait that leaves the tree (on the lead, say) is no cycle.
pub fn deadlock(seats: &[SeatView]) -> Option<Vec<String>> {
    let live: Vec<&SeatView> = seats.iter().filter(|s| s.state.counts_live()).collect();
    let waits: Vec<(&str, &str, &str)> = live
        .iter()
        .filter(|s| !s.state.moving())
        .filter_map(|s| {
            let (on, msg) = s.waits_on.as_ref()?;
            Some((s.id.as_str(), on.as_str(), msg.as_str()))
        })
        .collect();
    if live.is_empty() || waits.len() != live.len() {
        return None;
    }
    let mut done: Vec<&str> = vec![];
    for &(start, _, _) in &waits {
        // A walk that reaches a seat an earlier walk passed finds nothing new.
        let mut path: Vec<(&str, &str)> = vec![];
        let mut at = start;
        while !done.contains(&at) {
            if let Some(i) = path.iter().position(|(seat, _)| *seat == at) {
                return Some(path[i..].iter().map(|(_, m)| m.to_string()).collect());
            }
            let Some(&(_, on, msg)) = waits.iter().find(|w| w.0 == at) else {
                break;
            };
            path.push((at, msg));
            at = on;
        }
        done.extend(path.iter().map(|(seat, _)| *seat));
    }
    None
}

/// One item's episode: its key, when the key began, and the lines it has had.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Episode {
    pub key: String,
    pub since: u64,
    pub lines: u8,
    /// When the last line went.
    pub last: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum To {
    Seat(String),
    Digest,
}

/// A line the watch would send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    pub item: String,
    pub key: String,
    /// 1, 2 or 3 (A1, A2, A3).
    pub line: u8,
    pub to: To,
    pub status: &'static str,
    pub cites: Vec<String>,
}

/// §2.5: one look at `item` at `now`, with its episode from the last look. Returns the episode to keep (`None`:
/// nothing is owed) and the line due now, if any.
pub fn watch(
    item: &ItemFacts,
    was: Option<&Episode>,
    now: u64,
) -> (Option<Episode>, Option<Alert>) {
    let Some(next) = next_actor(item) else {
        return (None, None);
    };
    // An ended turn is told once, whatever the revision does after it.
    let at = if next.status == FINISHED {
        let turns = item.ended.iter().map(|(w, turn)| format!("{w}@{turn}"));
        turns.collect::<Vec<_>>().join("+")
    } else {
        item.revision.clone()
    };
    let key = format!("{}:{at}:{}", item.id, next.status);
    let mut ep = match was {
        Some(e) if e.key == key => e.clone(),
        _ => Episode {
            key,
            since: now,
            ..Episode::default()
        },
    };
    let coordinator = item.coordinator.as_ref();
    // The tree, and the coordinator when the turn is its own: its work, hold or activity counts as the tree's does.
    let relevant: Vec<&SeatView> = item
        .seats
        .iter()
        .chain(coordinator.filter(|_| next.actor == NextActor::Coordinator))
        .collect();
    let most = if next.status == FINISHED { 1 } else { LINES };
    if !next.alert || ep.lines >= most || relevant.iter().any(|s| s.state.moving()) {
        return (Some(ep), None);
    }
    // T4: a coordinator waiting while a descendant moves is not done, and not alerted.
    if next.actor == NextActor::Coordinator
        && coordinator
            .is_some_and(|c| c.state == SeatState::WaitingForChildren && c.descendants_moving)
    {
        return (Some(ep), None);
    }
    // A delivery hold is transport, not a stall; QuotaHeld is a state, not a stall (§2.6).
    if relevant
        .iter()
        .any(|s| matches!(s.state, SeatState::Held(_) | SeatState::QuotaHeld))
    {
        return (Some(ep), None);
    }
    // Quiet counts from the episode's start (A1) or its last line (A2, A3), or from later activity: work after a line
    // that left the facts as they were earns the full wait again.
    let (from, wait) = match ep.lines {
        0 => (ep.since, stall_ms()),
        _ => (ep.last, step_ms()),
    };
    let quiet_since = relevant.iter().map(|s| s.last).fold(from, u64::max);
    if now.saturating_sub(quiet_since) < wait {
        return (Some(ep), None);
    }
    let first = match &next.actor {
        NextActor::Writer(w) => item.seats.iter().find(|s| &s.id == w),
        _ => coordinator,
    };
    let to = match ep.lines {
        // A coordinator that is itself a writer that ended is not told: the line would start it again.
        0 if next.status == FINISHED => Some(
            coordinator
                .filter(|c| !matches!(c.state, SeatState::Unknown | SeatState::Ended))
                .filter(|c| !item.has_ended(&c.id))
                .map_or(To::Digest, |c| To::Seat(c.id.clone())),
        ),
        // Nothing can be typed into a seat the core cannot see: its A1 is counted and not sent, so A2 and A3 still go.
        0 => first
            .filter(|s| s.state != SeatState::Unknown)
            .map(|s| To::Seat(s.id.clone())),
        // A2 goes to the parent seat; a root (or a coordinator seated as writer) has no distinct parent, so its A2 is
        // counted and not sent.
        1 => first
            .and_then(|s| s.parent.as_deref().filter(|p| *p != s.id))
            .map(|p| To::Seat(p.to_string())),
        _ => Some(To::Digest),
    };
    ep.lines += 1;
    ep.last = now;
    let alert = to.map(|to| Alert {
        item: item.id.clone(),
        key: ep.key.clone(),
        line: ep.lines,
        to,
        status: next.status,
        cites: next.cites,
    });
    (Some(ep), alert)
}

#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod tests;
