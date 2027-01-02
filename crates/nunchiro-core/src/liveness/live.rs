//! ORCH-2 §2.5, §5.1 Phase 2 (O2-10): live execution of `liveness.rs` when `orch.kernel` is `"live"` (default).
//!
//! Replaces `advance.rs` Part A stall watch, `BEAT_MS` heartbeat, and `Act::Resend`. Runs one pure `liveness::watch`
//! per open item with seats, executes A1 (to next actor), A2 (to parent), A3 (one Digest line), deadlock A1 citing
//! cycle message IDs, and `Held(Unknown)` > 5 min Digest notes, persisting `task.watch.episode` and `task.watch.alerts`
//! atomically so restarts never reset the 3-alert cap.
use super::shadow::{Mode, watched};
use super::*;
use crate::ledger::{CustodyHolder, ItemEvent, Ledger, Task};
use crate::sessions::{Sessions, chat_in};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const EVERY_MS: u64 = 30_000;
/// Passes further apart than this had time nobody watched between them (the Mac slept, the core was paused).
pub(crate) const GAP_MS: u64 = 3 * EVERY_MS;

/// Effective poll interval of `liveness::live::spawn` (`EVERY_MS` in release; overridable via
/// `NUNCHIRO_ADVANCE_EVERY_MS` >= 500 ms in debug builds).
fn every_ms() -> u64 {
    #[cfg(debug_assertions)]
    {
        std::env::var("NUNCHIRO_ADVANCE_EVERY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(|ms| ms.max(500))
            .unwrap_or(EVERY_MS)
    }
    #[cfg(not(debug_assertions))]
    {
        EVERY_MS
    }
}

/// Runs `pass` every `every_ms`, for the first time at once, until the core stops.
fn each_pass(stopping: &AtomicBool, mut pass: impl FnMut(u64)) {
    let mut last = 0;
    let every = every_ms();
    let sleep_ms = every.min(1_000);
    while !stopping.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
        let now = crate::queue::now_ms();
        if now.saturating_sub(last) < every {
            continue;
        }
        last = now;
        pass(now);
    }
}

/// The core's background orchestration watch loop: runs `liveness` (`live` or `shadow`) and
/// `ledger::after::release`, and starts the bots' night tidy thread beside it. The refusal of what waited too long has
/// a thread of its own: the git reads of the watch can take minutes. All end with the core.
pub(crate) fn spawn(
    registry: Arc<Mutex<Sessions>>,
    home: PathBuf,
    stopping: Arc<AtomicBool>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    crate::team::tidy_spawn(registry.clone(), home.clone(), stopping.clone())?;
    let (sessions, at, stop) = (registry.clone(), home.clone(), stopping.clone());
    std::thread::Builder::new()
        .name("orch-refuse".into())
        .spawn(move || each_pass(&stop, |now| crate::policy::refuse_due(&sessions, &at, now)))?;
    std::thread::Builder::new()
        .name("orch-watch".into())
        .spawn(move || each_pass(&stopping, |now| watch_once(&registry, &home, now)))
}

/// One pass of the watch loop.
pub(crate) fn watch_once(registry: &Mutex<Sessions>, home: &Path, now: u64) {
    let kernel = registry
        .lock()
        .ok()
        .map(|s| {
            crate::liveness::shadow::mode(
                s.feature::<String>(crate::liveness::shadow::FEATURE)
                    .as_deref(),
            )
        })
        .unwrap_or(Mode::Live);
    match kernel {
        Mode::Live => {
            pass_in_mode(registry, home, kernel, now);
        }
        Mode::Shadow => {
            crate::liveness::shadow::pass_in_mode(registry, home, kernel, now);
        }
        Mode::Off => {}
    }
    if kernel != Mode::Off {
        crate::policy::give_up(registry, home, now);
    }
    crate::ledger::record::close_merged_pass(registry, home, now);
    crate::ledger::record::judges_pass(home);
}

/// Exact registry facts for one seat in live mode (direct observation of hold cause and quota state).
#[derive(Debug, Clone, Default)]
pub(crate) struct LiveSeat {
    pub name: String,
    /// The core has neither the session nor a record of its exit.
    pub unobserved: bool,
    pub live: bool,
    pub working: bool,
    pub waits: bool,
    pub dialog: bool,
    pub composer_draft: bool,
    pub quota: bool,
    pub last: u64,
    pub queued: Option<(String, u64)>,
}

impl LiveSeat {
    /// A seat the core knows nothing of: `Unknown`, never `Ended`.
    pub(crate) fn unseen() -> Self {
        Self {
            unobserved: true,
            ..Self::default()
        }
    }

    pub(crate) fn hold_cause(&self) -> Option<HoldCause> {
        self.queued.as_ref()?;
        Some(if self.dialog {
            HoldCause::Dialog
        } else if self.waits {
            HoldCause::PromptOpen
        } else if self.composer_draft {
            HoldCause::ComposerDraft
        } else if self.working {
            HoldCause::Busy
        } else {
            HoldCause::Unknown
        })
    }

    pub(crate) fn to_seat_facts(&self, children: bool) -> SeatFacts {
        SeatFacts {
            unobserved: self.unobserved,
            ended: !self.live && !self.unobserved,
            working: self.working,
            last: self.last,
            needs_owner: self.waits || self.dialog,
            quota: self.quota,
            held: self.hold_cause(),
            children,
            ..SeatFacts::default()
        }
    }
}

/// Live episodes and already-noted unknown holds in memory; persisted `task.watch` seeds across restarts.
#[derive(Default)]
struct Memory {
    episodes: BTreeMap<String, Episode>,
    holds: BTreeSet<(String, u64)>,
    /// When the last pass looked; 0 before the first one.
    last_pass: u64,
    /// Seats the registry no longer holds, each with whether the event journal records its end (read once per seat).
    absent: BTreeMap<String, bool>,
    /// The ended turn of each writer that the lead or the Digest was last told of.
    told: BTreeMap<String, u64>,
}

impl Memory {
    const fn new() -> Self {
        Self {
            episodes: BTreeMap::new(),
            holds: BTreeSet::new(),
            last_pass: 0,
            absent: BTreeMap::new(),
            told: BTreeMap::new(),
        }
    }

    /// Opens a pass at `now`. False on the first one and after a gap: that pass sends nothing. The time nobody watched
    /// is not quiet time, so each episode's clock, and the seat activity it counts from, moves forward by the gap.
    fn watched_since_last(&mut self, items: &[(&Task, ItemFacts)], now: u64) -> bool {
        let last_pass = std::mem::replace(&mut self.last_pass, now);
        let gap = now.saturating_sub(last_pass);
        if last_pass != 0 && gap <= GAP_MS {
            return true;
        }
        if last_pass != 0 {
            for (_, item) in items {
                let Some(ep) = self.episodes.get_mut(&item.id) else {
                    continue;
                };
                let active = item
                    .seats
                    .iter()
                    .chain(&item.coordinator)
                    .map(|s| s.last)
                    .fold(0, u64::max);
                ep.since = ep.since.max(active).saturating_add(gap).min(now);
                ep.last = ep.last.max(active).saturating_add(gap).min(now);
            }
        }
        false
    }
}

static MEMORY: Mutex<Memory> = Mutex::new(Memory::new());

/// One live watch pass (called by `advance::spawn` with the single mode read for this tick).
pub(crate) fn pass_in_mode(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    kernel: Mode,
    now: u64,
) {
    if kernel != Mode::Live {
        return;
    }
    let ledger = Ledger::open(home);
    let Ok(all) = ledger.list() else {
        return;
    };
    clear_legacy_stalled(&ledger, &all);
    let reads = crate::ledger::review::Reads::default();
    let tasks = watched(all, &|p| ledger.place(p), &reads);
    let mut mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    if tasks.is_empty() {
        *mem = Memory::default();
        return;
    }
    let Some((mut facts, leads, turns)) = read_registry(registry, &tasks) else {
        return;
    };
    settle_absent(home, &mut facts, &mut mem.absent);
    // Room and git reads happen strictly off the registry lock.
    let asks = read_open_asks(home, &tasks);
    let items: Vec<(&Task, ItemFacts)> = tasks
        .iter()
        .map(|(t, gate)| {
            let rev = reads.revision(t).unwrap_or_default();
            let place_asks = asks.get(&t.place);
            let mut item = live_item_of(t, *gate, &rev, &facts, &leads, place_asks, now);
            read_ended(t, &mut item, &turns, &mem.told);
            (t, item)
        })
        .collect();
    let planned = plan_live(&items, &facts, &mut mem, now);
    drop(mem);
    for act in planned {
        execute(registry, home, &ledger, &facts, &leads, act, now);
    }
}

/// Clears stale legacy `advance.stalled` markers left from pre-M2 runs.
fn clear_legacy_stalled(ledger: &Ledger, all: &[Task]) {
    for t in all
        .iter()
        .filter(|t| t.closed.is_none() && !t.advance.stalled.is_empty())
    {
        let _ = ledger.clear_legacy_stalled(&t.id);
    }
}

type LiveLeads = BTreeMap<String, (String, LiveSeat)>;
/// The last turn of each live writer that ended it: its number and when it began (ms).
type EndedTurns = BTreeMap<String, (u64, u64)>;

fn read_registry(
    registry: &Mutex<crate::sessions::Sessions>,
    tasks: &[(Task, bool)],
) -> Option<(BTreeMap<String, LiveSeat>, LiveLeads, EndedTurns)> {
    let sessions = registry.lock().ok()?;
    let mut facts: BTreeMap<String, LiveSeat> = tasks
        .iter()
        .flat_map(|(t, _)| &t.seats)
        .map(|s| (s.session.clone(), sessions.live_seat_facts(&s.session)))
        .collect();
    let turns = tasks
        .iter()
        .flat_map(|(t, _)| &t.seats)
        .filter(|s| s.writes && facts.get(&s.session).is_some_and(|f| f.live))
        .filter_map(|s| {
            let turn = sessions.queue.attention(&s.session);
            let run = sessions.session_meta(&s.session).ok()?;
            Some((s.session.clone(), ended_turn(&turn, run.started_at)?))
        })
        .collect();
    let mut leads = LiveLeads::new();
    for (task, _) in tasks {
        if let Some(key) = &task.lead
            && !leads.contains_key(key)
            && let Some(seat) = sessions.legacy_role_seat(key)
        {
            let f = facts
                .entry(seat.clone())
                .or_insert_with(|| sessions.live_seat_facts(&seat));
            leads.insert(key.clone(), (seat, f.clone()));
        }
    }
    Some((facts, leads, turns))
}

/// The number and the start of a session's last turn, once it ended: cleanly, interrupted or failed, the queue does not
/// tell which. Only a turn of the run that began at `started`: a resumed run keeps the count of the one before it, which
/// may have stopped in the middle.
fn ended_turn(turn: &crate::queue::Attention, started: Option<u64>) -> Option<(u64, u64)> {
    (!turn.working && turn.completion_seq > 0 && turn.working_since >= started.unwrap_or(0))
        .then_some((turn.completion_seq, turn.working_since))
}

/// Notes on `item` which live writers of `task` ended a turn that began after they were seated on it. One that did not
/// is the item's writer: it still owes the work.
fn read_ended(task: &Task, item: &mut ItemFacts, turns: &EndedTurns, told: &BTreeMap<String, u64>) {
    for (seat, view) in task.seats.iter().zip(&item.seats) {
        if !seat.writes || !view.state.counts_live() {
            continue;
        }
        match turns.get(&seat.session) {
            Some((turn, began)) if *began >= seat.at => {
                item.ended.push((seat.session.clone(), *turn));
            }
            _ => item.writer = Some(seat.session.clone()),
        }
    }
    item.told = (item.ended.iter()).all(|(w, turn)| told.get(w) == Some(turn));
}

/// A closed session's row leaves the registry, so a seat it does not hold is `Ended` when the event journal says so,
/// and stays unobserved otherwise. Reads files: call it off the registry lock.
fn settle_absent(
    home: &Path,
    facts: &mut BTreeMap<String, LiveSeat>,
    absent: &mut BTreeMap<String, bool>,
) {
    absent.retain(|id, _| facts.get(id).is_some_and(|f| f.unobserved));
    let new: BTreeSet<String> = facts
        .iter()
        .filter(|(id, f)| f.unobserved && !absent.contains_key(*id))
        .map(|(id, _)| id.clone())
        .collect();
    if !new.is_empty() {
        absent.extend(new.into_iter().map(|id| (id, false)));
        // Oldest first: a session's last line wins, so one that ran again after its exit is not ended.
        for event in crate::events::history(home, crate::events::JOURNAL_DAYS) {
            if let Some(ended) = event["session"].as_str().and_then(|id| absent.get_mut(id)) {
                match event["type"].as_str() {
                    Some("session_ended") => *ended = true,
                    Some("session_started" | "state") => {
                        *ended = event["state"].as_str().is_some_and(ended_word);
                    }
                    _ => {}
                }
            }
        }
    }
    for (id, _) in absent.iter().filter(|(_, ended)| **ended) {
        if let Some(f) = facts.get_mut(id) {
            f.unobserved = false;
        }
    }
}

/// A session state word (`events::state`) of an agent that no longer runs.
pub(crate) fn ended_word(state: &str) -> bool {
    matches!(state, "exited" | "failed" | "lost")
}

fn read_open_asks(
    home: &Path,
    tasks: &[(Task, bool)],
) -> BTreeMap<PathBuf, BTreeMap<String, (String, String)>> {
    let mut out = BTreeMap::new();
    for (t, _) in tasks {
        out.entry(t.place.clone()).or_insert_with(|| {
            let to_agent =
                |m: &crate::room::Message| !m.to.is_empty() && m.to != crate::room::PERSON;
            crate::room::Log::open(home, &t.place)
                .scan(|all| {
                    crate::sessions::open_asks(all, to_agent)
                        .into_iter()
                        .map(|m| (m.from.clone(), (m.to.clone(), m.id.clone())))
                        .collect()
                })
                .unwrap_or_default()
        });
    }
    out
}

pub(crate) fn live_item_of(
    task: &Task,
    gate: bool,
    rev: &str,
    facts: &BTreeMap<String, LiveSeat>,
    leads: &LiveLeads,
    asks: Option<&BTreeMap<String, (String, String)>>,
    now: u64,
) -> ItemFacts {
    let lead = task.lead.as_ref().and_then(|l| leads.get(l));
    let seats: Vec<SeatView> = task
        .seats
        .iter()
        .map(|s| {
            let f = facts
                .get(&s.session)
                .cloned()
                .unwrap_or_else(LiveSeat::unseen);
            SeatView {
                id: s.session.clone(),
                // Carbon O2-05 note (b): never alert a coordinator as its own parent when seated as writer.
                parent: lead
                    .map(|(seat, _)| seat.clone())
                    .filter(|seat| seat != &s.session),
                state: state(&f.to_seat_facts(false), now),
                last: f.last,
                waits_on: asks.and_then(|m| m.get(&s.session).cloned()),
                descendants_moving: false,
            }
        })
        .collect();
    let at_rev = |r: &str| r == rev;
    let verdict = task
        .review
        .as_ref()
        .filter(|r| at_rev(&r.revision))
        .map(|r| {
            if r.pass {
                Verdict::Pass
            } else {
                Verdict::Changes
            }
        });
    let signalled = task
        .signal
        .as_ref()
        .is_some_and(|s| s.revision.as_deref().is_none_or(at_rev));
    let children = seats
        .iter()
        .any(|s| s.state.counts_live() && s.state != SeatState::Resting);
    let moving = seats.iter().any(|s| s.state.moving());
    ItemFacts {
        id: task.id.clone(),
        revision: rev.into(),
        owner_custody: task.custody.holder == CustodyHolder::Owner,
        owner_ask: task.ask.is_some() || task.watch.breaker_open,
        wait_live: task.wait.is_some(),
        writer: task
            .seats
            .iter()
            .zip(&seats)
            .rev()
            .find(|(s, v)| s.writes && v.state != SeatState::Ended)
            .map(|(s, _)| s.session.clone()),
        settled: signalled || verdict.is_some(),
        ended: vec![],
        told: false,
        gate_needs_verdict: gate,
        verdict,
        coordinator: lead.map(|(seat, f)| SeatView {
            id: seat.clone(),
            parent: None,
            state: state(&f.to_seat_facts(children), now),
            last: f.last,
            waits_on: asks.and_then(|m| m.get(seat).cloned()),
            descendants_moving: moving,
        }),
        seats,
    }
}

#[derive(Debug, Clone)]
enum LiveAction {
    Alert {
        task: Task,
        alert: Alert,
        episode: Episode,
        prev_episode: Option<Episode>,
        quiet_min: u64,
        /// `ItemFacts::ended`.
        ended: Vec<(String, u64)>,
    },
    /// A2 had no parent seat (root): persist the incremented alert counter so restarts respect the 3-line cap.
    PersistEpisode { task_id: String, episode: Episode },
    HoldDigest {
        task: Task,
        seat_id: String,
        seat_name: String,
        since: u64,
    },
}

/// Seeds an item's in-memory episode from `task.watch` on the first pass after a restart so the 3-alert cap holds.
fn seed_episode(task: &Task, mem: Option<&Episode>, now: u64) -> Option<Episode> {
    match mem {
        Some(ep) => {
            let mut merged = ep.clone();
            if task.watch.episode == merged.key && task.watch.alerts > merged.lines {
                merged.lines = task.watch.alerts;
            }
            Some(merged)
        }
        None if !task.watch.episode.is_empty() && task.watch.alerts > 0 => Some(Episode {
            key: task.watch.episode.clone(),
            since: now,
            lines: task.watch.alerts,
            last: now,
        }),
        None => None,
    }
}

fn plan_live(
    items: &[(&Task, ItemFacts)],
    facts: &BTreeMap<String, LiveSeat>,
    memory: &mut Memory,
    now: u64,
) -> Vec<LiveAction> {
    if !memory.watched_since_last(items, now) {
        return vec![];
    }
    let mut out = vec![];
    let mut held_now = BTreeSet::new();
    for (task, item) in items {
        let was = seed_episode(task, memory.episodes.get(&item.id), now);
        let prev_lines = was.as_ref().map_or(0, |e| e.lines);
        let prev_key = was.as_ref().map(|e| e.key.as_str());
        let (kept, alert) = watch(item, was.as_ref(), now);
        match kept {
            Some(ref ep) => {
                memory.episodes.insert(item.id.clone(), ep.clone());
                let advanced =
                    ep.lines > prev_lines || (prev_key != Some(ep.key.as_str()) && ep.lines > 0);
                if let Some(a) = alert {
                    let quiet_min = quiet_minutes(item, was.as_ref(), now);
                    out.push(LiveAction::Alert {
                        task: (*task).clone(),
                        alert: a,
                        episode: ep.clone(),
                        prev_episode: was.clone(),
                        quiet_min,
                        ended: item.ended.clone(),
                    });
                } else if advanced {
                    out.push(LiveAction::PersistEpisode {
                        task_id: task.id.clone(),
                        episode: ep.clone(),
                    });
                }
            }
            None => {
                memory.episodes.remove(&item.id);
            }
        }
        collect_hold_digests(task, item, facts, memory, &mut held_now, &mut out, now);
    }
    let open: BTreeSet<&String> = items.iter().map(|(_, i)| &i.id).collect();
    memory.episodes.retain(|id, _| open.contains(id));
    memory.holds.retain(|h| held_now.contains(h));
    let seats = || items.iter().flat_map(|(t, _)| &t.seats);
    (memory.told).retain(|w, _| seats().any(|s| &s.session == w));
    out
}

fn collect_hold_digests(
    task: &Task,
    item: &ItemFacts,
    facts: &BTreeMap<String, LiveSeat>,
    memory: &mut Memory,
    held_now: &mut BTreeSet<(String, u64)>,
    out: &mut Vec<LiveAction>,
    now: u64,
) {
    // Carbon O2-05 note (a): check coordinator as well as task seats for Held(Unknown) > 5 min.
    let coord = item
        .coordinator
        .as_ref()
        .and_then(|c| facts.get(&c.id).map(|f| (&c.id, f)));
    let all_seats = task
        .seats
        .iter()
        .filter_map(|s| facts.get(&s.session).map(|f| (&s.session, f)))
        .chain(coord);
    for (sid, f) in all_seats {
        let Some((_, since)) = f.queued else {
            continue;
        };
        held_now.insert((sid.clone(), since));
        let cause = f.hold_cause().unwrap_or(HoldCause::Unknown);
        if hold_note(cause, since, now) == Some(HoldNote::Digest)
            && memory.holds.insert((sid.clone(), since))
        {
            let seat_name = if f.name.is_empty() {
                sid.clone()
            } else {
                f.name.clone()
            };
            out.push(LiveAction::HoldDigest {
                task: task.clone(),
                seat_id: sid.clone(),
                seat_name,
                since,
            });
        }
    }
}

fn quiet_minutes(item: &ItemFacts, was: Option<&Episode>, now: u64) -> u64 {
    let from = was.map_or(now, |e| if e.lines == 0 { e.since } else { e.last });
    let last = item
        .seats
        .iter()
        .chain(&item.coordinator)
        .map(|s| s.last)
        .fold(from, u64::max);
    now.saturating_sub(last) / 60_000
}

fn alert_prompt(task: &Task, alert: &Alert, actor_name: &str, quiet_min: u64) -> String {
    let rev: String = alert
        .key
        .split(':')
        .nth(1)
        .unwrap_or("")
        .chars()
        .take(9)
        .collect();
    if alert.line == 2 {
        let clean_actor: String = actor_name
            .split(['\n', '\r'])
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control() && !crate::board::rights::hidden(*c))
            .collect::<String>()
            .trim()
            .chars()
            .take(120)
            .collect();
        let clean_actor = if clean_actor.is_empty() {
            "the seat"
        } else {
            &clean_actor
        };
        return format!(
            "Task {} ({}) is still quiet {} min after A1 on {}. Check status or step in.",
            task.id, alert.status, quiet_min, clean_actor
        );
    }
    match alert.status {
        "deadlock" => format!(
            "Deadlock on task {}: every live seat waits on another (cycle messages: {}). Break the cycle or settle.",
            task.id,
            alert.cites.join(", ")
        ),
        "needs_verdict" => format!(
            "Task {} is settled at {} and awaits a verdict (quiet {} min). Run `nunchiro task review {}`.",
            task.id, rev, quiet_min, task.id
        ),
        "changes" => format!(
            "Task {} has requested changes at {} (quiet {} min). Forward findings or continue.",
            task.id, rev, quiet_min
        ),
        "passed" => format!(
            "Task {} passed review at {} (quiet {} min) and awaits merge.",
            task.id, rev, quiet_min
        ),
        FINISHED => format!(
            "Task {}: its worker ended its turn and the task is still open (quiet {} min). Check its work, send it the next step, or close the task.",
            task.id, quiet_min
        ),
        _ => format!(
            "Task {} has been quiet for {} min with no signal or clean turn end. Continue, commit, or run `nunchiro task settle {} --outcome blocked`.",
            task.id, quiet_min, task.id
        ),
    }
}

fn execute(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    facts: &BTreeMap<String, LiveSeat>,
    leads: &LiveLeads,
    action: LiveAction,
    now: u64,
) {
    match action {
        LiveAction::PersistEpisode { task_id, episode } => {
            let _ = persist_watch(ledger, &task_id, &episode, None);
        }
        LiveAction::HoldDigest {
            task,
            seat_id,
            seat_name,
            since,
        } => {
            let note = format!(
                "delivery to {seat_name} ({seat_id}) held (unknown) for over 5 min (queued at {since})"
            );
            let event = ItemEvent {
                at: now,
                kind: "hold_digest".into(),
                note,
            };
            let _ = ledger.change_task_with_wakes(&task.id, |t, _| {
                if t.closed.is_some()
                    || t.history
                        .iter()
                        .any(|h| h.kind == "hold_digest" && h.note == event.note)
                {
                    return Ok(false);
                }
                t.history.push(event.clone());
                Ok(true)
            });
        }
        LiveAction::Alert {
            task,
            alert,
            episode,
            prev_episode,
            quiet_min,
            ended,
        } => {
            let prev = prev_episode.as_ref();
            let sent = execute_alert(
                registry, home, ledger, facts, leads, &task, &alert, &episode, prev, quiet_min,
                &ended, now,
            );
            if sent && alert.status == FINISHED {
                let mut mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
                mem.told.extend(ended);
            }
        }
    }
}

/// True when the line went.
#[allow(clippy::too_many_arguments)]
fn execute_alert(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    facts: &BTreeMap<String, LiveSeat>,
    leads: &LiveLeads,
    task: &Task,
    alert: &Alert,
    episode: &Episode,
    prev_episode: Option<&Episode>,
    quiet_min: u64,
    ended: &[(String, u64)],
    now: u64,
) -> bool {
    let lead_seat = task
        .lead
        .as_deref()
        .and_then(|l| leads.get(l))
        .map(|(s, _)| s.clone());
    match &alert.to {
        To::Digest => {
            let note = if alert.status == FINISHED {
                format!(
                    "task {}: its worker ended its turn and the task is still open (quiet {} min, {})",
                    task.id, quiet_min, task.title
                )
            } else {
                format!(
                    "task {} ({}) quiet {} min after A1 and A2 ({})",
                    task.id, alert.status, quiet_min, task.title
                )
            };
            let event = ItemEvent {
                at: now,
                kind: "watch_digest".into(),
                note: note.clone(),
            };
            if let Err(e) = persist_watch(ledger, &task.id, episode, Some(event)) {
                rollback_episode(&task.id, prev_episode);
                eprintln!("liveness: task {}: {e}", task.id);
                return false;
            }
            if let Some(lead) = lead_seat.as_deref() {
                let body = format!("core noted in Digest: {note}");
                write_room_note(home, &task.place, lead, &body, None);
            }
            true
        }
        To::Seat(target) => {
            let was = facts.get(target).cloned().unwrap_or_default();
            let target_name = if was.name.is_empty() {
                target.clone()
            } else {
                was.name.clone()
            };
            let subject_name = if alert.line == 2 {
                task.seats
                    .iter()
                    .rev()
                    .find(|s| s.writes && !ended.iter().any(|(w, _)| w == &s.session))
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| target_name.clone())
            } else {
                target_name
            };
            let prompt = alert_prompt(task, alert, &subject_name, quiet_min);
            let sent = deliver_under_lock(registry, ledger, task, target, facts, prompt, now);
            let room_base = if alert.line == 1 {
                format!("core nudged {subject_name} (quiet {quiet_min} min)")
            } else {
                format!(
                    "core told the lead about {subject_name} (quiet {quiet_min} min, still after A1)"
                )
            };
            match sent {
                Ok(()) => {
                    let _ = persist_watch(ledger, &task.id, episode, None);
                    let room_to = lead_seat.as_deref().unwrap_or(target.as_str());
                    write_room_note(home, &task.place, room_to, &room_base, Some(target));
                    true
                }
                Err(DeliverErr::Skipped(e)) => {
                    rollback_episode(&task.id, prev_episode);
                    eprintln!("liveness: task {}: {e}", task.id);
                    false
                }
                Err(DeliverErr::Failed(e)) => {
                    rollback_episode(&task.id, prev_episode);
                    eprintln!("liveness: task {}: {e}", task.id);
                    let room_to = lead_seat.as_deref().unwrap_or(target.as_str());
                    let body = format!("core could not act ({room_base}): {e}");
                    write_room_note(home, &task.place, room_to, &body, Some(target));
                    false
                }
            }
        }
    }
}

fn rollback_episode(task_id: &str, prev: Option<&Episode>) {
    let mut mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    match prev {
        Some(ep) => {
            mem.episodes.insert(task_id.to_string(), ep.clone());
        }
        None => {
            mem.episodes.remove(task_id);
        }
    }
}

#[derive(Debug)]
enum DeliverErr {
    Skipped(&'static str),
    Failed(String),
}

/// TOCTOU gate under `registry.lock()` -> `ledger::CHANGE` right before typing an alert line.
fn deliver_under_lock(
    registry: &Mutex<Sessions>,
    ledger: &Ledger,
    task: &Task,
    target: &str,
    facts: &BTreeMap<String, LiveSeat>,
    prompt: String,
    now: u64,
) -> Result<(), DeliverErr> {
    let mut sessions = registry
        .lock()
        .map_err(|_| DeliverErr::Failed("session registry unavailable".to_string()))?;
    let all = ledger.list().map_err(DeliverErr::Failed)?;
    let cur = all
        .iter()
        .find(|t| t.id == task.id)
        .ok_or(DeliverErr::Skipped("skipped: the task is gone"))?;
    if cur.closed.is_some()
        || cur.custody.holder == CustodyHolder::Owner
        || cur.ask.is_some()
        || cur.wait.is_some()
        || cur.watch.breaker_open
        || cur.seq != task.seq
        || !ledger.place(&cur.place).auto
    {
        return Err(DeliverErr::Skipped(
            "skipped: item state changed before alert",
        ));
    }
    // Keep the S-row boundary beside R32: never deliver a project's alert into a seat of another project.
    if !cur.seats.iter().any(|s| s.session == target)
        && sessions
            .session_meta(target)
            .ok()
            .is_some_and(|m| !chat_in(&sessions, &m, &cur.place))
    {
        return Err(DeliverErr::Skipped(
            "skipped: seat is not in this task's place",
        ));
    }
    let was = facts.get(target).cloned().unwrap_or_default();
    let live_now = sessions.live_seat_facts(target);
    let st = state(&live_now.to_seat_facts(false), now);
    if !live_now.live
        || st.moving()
        || matches!(st, SeatState::Held(_) | SeatState::QuotaHeld)
        || live_now.last != was.last
    {
        return Err(DeliverErr::Skipped(
            "skipped: seat moved or held before alert",
        ));
    }
    // Recheck sibling seats: if any seat on the item started moving since off-lock planning, skip.
    for seat in &cur.seats {
        if seat.session == target {
            continue;
        }
        let sib_now = sessions.live_seat_facts(&seat.session);
        let sib_st = state(&sib_now.to_seat_facts(false), now);
        let sib_was_last = facts.get(&seat.session).map(|f| f.last);
        if sib_st.moving() || sib_was_last.is_some_and(|prev| sib_now.last != prev) {
            return Err(DeliverErr::Skipped(
                "skipped: seat moved or held before alert",
            ));
        }
    }
    sessions
        .core_line(target, prompt)
        .map(|_| ())
        .map_err(|e| match e {
            super::CoreLineErr::Skipped(msg) => DeliverErr::Skipped(msg),
            super::CoreLineErr::Failed(msg) => DeliverErr::Failed(msg),
        })
}

fn persist_watch(
    ledger: &Ledger,
    task_id: &str,
    episode: &Episode,
    event: Option<ItemEvent>,
) -> Result<(), String> {
    ledger
        .change_task_with_wakes(task_id, |t, _| {
            if t.closed.is_some() {
                return Ok(false);
            }
            let mut changed = false;
            if t.watch.episode != episode.key || t.watch.alerts != episode.lines {
                t.watch.episode = episode.key.clone();
                t.watch.alerts = episode.lines;
                changed = true;
            }
            // A new episode may read as an earlier one did: only a repeat of the same one is dropped.
            if let Some(ev) = event.clone()
                && (changed || !(t.history.iter()).any(|h| h.kind == ev.kind && h.note == ev.note))
            {
                t.history.push(ev);
                changed = true;
            }
            Ok(changed)
        })
        .map(|_| ())
}

fn write_room_note(home: &Path, place: &Path, to: &str, body: &str, seat: Option<&str>) {
    if let Err(e) = crate::room::Log::open(home, place).team(
        to,
        body.to_string(),
        crate::room::advance_note(body, seat),
    ) {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Room,
            format_args!("liveness: room line not written: {e}"),
        );
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
