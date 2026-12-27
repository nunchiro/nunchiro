//! Item links (`<= 64` deduped) and retry/failover seat lineage (`workers`, spec §3.1).
use super::item::{Link, Seat, Signal, Task};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Maximum number of deduplicated links stored on a single Work Item (§3.1).
pub const LINKS_MAX: usize = 64;

/// Maximum `follows` chain traversal depth when resolving a seat's lineage root (§3.1).
pub const MAX_FOLLOWS_HOPS: usize = 100;

/// Derived state of a collapsed worker lineage (§3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    Working,
    Completed,
    Failed,
    Stopped,
    Unknown,
    Missing,
}

impl WorkerState {
    /// Under K8 and §3.1, both `working` and `unknown` count as live.
    pub fn is_live(self) -> bool {
        matches!(self, Self::Working | Self::Unknown)
    }
}

/// One collapsed retry/failover chain on a Work Item (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Worker {
    /// Session id of the root seat in this lineage.
    pub root: String,
    /// Session id of the latest seat in this lineage.
    pub current: String,
    /// Number of seat attempts belonging to this lineage (>= 1).
    pub attempts: u32,
    /// Derived state of the `current` seat.
    pub state: WorkerState,
}

/// Adds or updates `link` in `links`, deduplicating by target and enforcing `<= LINKS_MAX`.
/// Returns `Ok(true)` if `links` changed, `Ok(false)` if an identical link was already present.
pub fn add_link(links: &mut Vec<Link>, link: Link) -> Result<bool, String> {
    if let Some(existing) = links.iter_mut().find(|l| l.same_target(&link)) {
        if *existing == link {
            return Ok(false);
        }
        *existing = link;
        return Ok(true);
    }
    if links.len() >= LINKS_MAX {
        return Err(format!("an item holds at most {LINKS_MAX} links"));
    }
    links.push(link);
    Ok(true)
}

/// Deduplicates `links` in place (keeping the latest metadata for each target) and caps at `LINKS_MAX`.
pub fn dedup_links(links: &mut Vec<Link>) {
    let mut out: Vec<Link> = Vec::with_capacity(links.len().min(LINKS_MAX));
    for link in std::mem::take(links) {
        if let Some(existing) = out.iter_mut().find(|l| l.same_target(&link)) {
            *existing = link;
        } else if out.len() < LINKS_MAX {
            out.push(link);
        }
    }
    *links = out;
}

/// Groups `task.seats` by the root of their `follows` chain (`<= MAX_FOLLOWS_HOPS` hops; cycles
/// resolve deterministically to their own canonical root without infinite looping) and produces one
/// collapsed `Worker` per chain in first-seen root order (§3.1).
pub fn workers(task: &Task, state_of: impl Fn(&str) -> WorkerState) -> Vec<Worker> {
    collapse(task, state_of, false)
}

/// Close warnings must point to a seat that can still be stopped. Other views
/// retain the latest attempt, including a stopped follower.
pub(super) fn blocking_workers(task: &Task, state_of: impl Fn(&str) -> WorkerState) -> Vec<Worker> {
    collapse(task, state_of, true)
}

fn collapse(task: &Task, state_of: impl Fn(&str) -> WorkerState, prefer_live: bool) -> Vec<Worker> {
    let index: HashMap<&str, (usize, &Seat)> = task
        .seats
        .iter()
        .enumerate()
        .map(|(i, s)| (s.session.as_str(), (i, s)))
        .collect();

    let mut order: Vec<String> = Vec::new();
    // root -> (current_session, current_at, attempts, live state of any seat in the lineage)
    let mut groups: HashMap<String, (&str, u64, u32, Option<WorkerState>)> = HashMap::new();
    // MF-3: a lineage is live while any of its seats is, not only its latest: a newer stopped seat that `follows` a
    // working one must not hide it. Working outranks Unknown.
    let live = |state: WorkerState, held: Option<WorkerState>| match (state, held) {
        (WorkerState::Working, _) | (_, Some(WorkerState::Working)) => Some(WorkerState::Working),
        (WorkerState::Unknown, _) => Some(WorkerState::Unknown),
        (_, held) => held,
    };

    for seat in &task.seats {
        let root = lineage_root(seat.session.as_str(), &index);
        let state = state_of(seat.session.as_str());
        if let Some(entry) = groups.get_mut(&root) {
            entry.2 = entry.2.saturating_add(1);
            let priority = |s| match s {
                Some(WorkerState::Working) => 2,
                Some(WorkerState::Unknown) => 1,
                _ => 0,
            };
            let newer = seat.at >= entry.1;
            let choose = if prefer_live {
                (priority(Some(state)), seat.at) >= (priority(entry.3), entry.1)
            } else {
                newer
            };
            entry.3 = live(state, entry.3);
            if choose {
                entry.0 = seat.session.as_str();
                entry.1 = seat.at;
            }
        } else {
            order.push(root.clone());
            groups.insert(root, (seat.session.as_str(), seat.at, 1, live(state, None)));
        }
    }

    order
        .into_iter()
        .map(|root| {
            let (current, _, attempts, held) = groups[&root];
            Worker {
                root,
                current: current.to_string(),
                attempts,
                state: held.unwrap_or_else(|| state_of(current)),
            }
        })
        .collect()
}

/// The present writer: the one that started or was resumed last. Every other writing seat is history, also while its
/// session is still open. A resumed run takes the seat of its earlier run in place (`Ledger::reseat`).
pub(crate) fn writer(task: &Task) -> Option<&Seat> {
    task.seats.iter().filter(|s| s.writes).max_by_key(|s| s.at)
}

/// The seats that say where the task stands: all but the replaced writers.
pub(crate) fn present(task: &Task) -> impl Iterator<Item = &Seat> {
    let writer = writer(task).map(|w| &w.session);
    (task.seats.iter()).filter(move |s| !s.writes || Some(&s.session) == writer)
}

/// The present writer, when `session` is one that it replaced.
pub(crate) fn replaced_by<'a>(task: &'a Task, session: &str) -> Option<&'a Seat> {
    let mut seats = task.seats.iter();
    let wrote = seats.any(|s| s.writes && s.session == session);
    writer(task).filter(|new| wrote && new.session != session)
}

/// The last report, unless a replaced writer gave it: then it is history. An old seat that made room is known only by
/// the seat that follows it.
pub(crate) fn current_signal(task: &Task) -> Option<&Signal> {
    let signal = task.signal.as_ref()?;
    let new = |s: &Seat| s.writes && s.at > signal.at && s.follows.as_ref() == Some(&signal.by);
    let old = replaced_by(task, &signal.by).is_some() || task.seats.iter().any(new);
    (!old).then_some(signal)
}

/// Resolves the root session id of `start` along `follows` edges, capped at `MAX_FOLLOWS_HOPS`.
/// - Missing `follows` target: that target id is the root (handles evicted ancestor seats).
/// - Cycle detected: resolves cleanly to the earliest seat in `task.seats` participating in the cycle.
/// - Exceeding `MAX_FOLLOWS_HOPS`: stops at the 100th hop without looping.
pub fn lineage_root(start: &str, index: &HashMap<&str, (usize, &Seat)>) -> String {
    let mut path: Vec<&str> = Vec::new();
    let mut cur = start;

    for _ in 0..MAX_FOLLOWS_HOPS {
        path.push(cur);
        let Some(&(_, seat)) = index.get(cur) else {
            return cur.to_string();
        };
        let Some(next) = seat
            .follows
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return cur.to_string();
        };
        if let Some(cycle_start) = path.iter().position(|&id| id == next) {
            let cycle = &path[cycle_start..];
            let canonical = cycle
                .iter()
                .copied()
                .min_by_key(|id| index.get(id).map_or(usize::MAX, |&(i, _)| i))
                .unwrap_or(start);
            return canonical.to_string();
        }
        cur = next;
    }

    cur.to_string()
}
