//! ORCH-2 §2.5, §5.1 Phase 2 (O2-10): live execution of `liveness.rs` when `orch.kernel` is `"live"` (default).
//!
//! Replaces `advance.rs` Part A stall watch, `BEAT_MS` heartbeat, and `Act::Resend`. Runs one pure `liveness::watch`
//! per open item with seats, executes A1 (to next actor), A2 (to parent), A3 (one Digest line), deadlock A1 citing
//! cycle message IDs, and `Held(Unknown)` > 5 min Digest notes, persisting `task.watch.episode` and `task.watch.alerts`
//! atomically so restarts never reset the 3-alert cap.
use super::shadow::{FEATURE, Mode, mode, watched};
use super::*;
use crate::ledger::{CustodyHolder, ItemEvent, Ledger, Task};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Exact registry facts for one seat in live mode (direct observation of hold cause and quota state).
#[derive(Debug, Clone, Default)]
pub(crate) struct LiveSeat {
    pub name: String,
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
            ended: !self.live,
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
}

impl Memory {
    const fn new() -> Self {
        Self {
            episodes: BTreeMap::new(),
            holds: BTreeSet::new(),
        }
    }
}

static MEMORY: Mutex<Memory> = Mutex::new(Memory::new());

/// One live watch pass (called by `advance::spawn` when `orch.kernel == Mode::Live`).
pub(crate) fn pass(registry: &Mutex<crate::sessions::Sessions>, home: &Path, now: u64) {
    let active = registry
        .lock()
        .is_ok_and(|s| mode(s.feature::<String>(FEATURE).as_deref()) == Mode::Live);
    if !active {
        return;
    }
    let ledger = Ledger::open(home);
    let Ok(all) = ledger.list() else {
        return;
    };
    let tasks = watched(all, &|p| ledger.place(p));
    let mut mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    if tasks.is_empty() {
        *mem = Memory::default();
        return;
    }
    let Some((facts, leads)) = read_registry(registry, &tasks) else {
        return;
    };
    // Room and git reads happen strictly off the registry lock.
    let asks = read_open_asks(home, &tasks);
    let items: Vec<(&Task, ItemFacts)> = tasks
        .iter()
        .map(|(t, gate)| {
            let rev = crate::ledger::revision_of(t).unwrap_or_default();
            let place_asks = asks.get(&t.place);
            (
                t,
                live_item_of(t, *gate, &rev, &facts, &leads, place_asks, now),
            )
        })
        .collect();
    let planned = plan_live(&items, &facts, &mut mem, now);
    drop(mem);
    for act in planned {
        execute(registry, home, &ledger, &facts, &leads, act, now);
    }
}

type LiveLeads = BTreeMap<String, (String, LiveSeat)>;

fn read_registry(
    registry: &Mutex<crate::sessions::Sessions>,
    tasks: &[(Task, bool)],
) -> Option<(BTreeMap<String, LiveSeat>, LiveLeads)> {
    let sessions = registry.lock().ok()?;
    let mut facts: BTreeMap<String, LiveSeat> = tasks
        .iter()
        .flat_map(|(t, _)| &t.seats)
        .map(|s| (s.session.clone(), sessions.live_seat_facts(&s.session)))
        .collect();
    let leads: LiveLeads = tasks
        .iter()
        .filter_map(|(t, _)| t.lead.as_ref())
        .filter_map(|l| {
            let seat = sessions.seat_of(l)?;
            let f = sessions.live_seat_facts(&seat);
            facts.entry(seat.clone()).or_insert_with(|| f.clone());
            Some((l.clone(), (seat, f)))
        })
        .collect();
    Some((facts, leads))
}

fn read_open_asks(
    home: &Path,
    tasks: &[(Task, bool)],
) -> BTreeMap<PathBuf, BTreeMap<String, (String, String)>> {
    let mut out = BTreeMap::new();
    for (t, _) in tasks {
        out.entry(t.place.clone()).or_insert_with(|| {
            let all = crate::room::Log::open(home, &t.place)
                .read()
                .unwrap_or_default();
            all.iter()
                .filter(|m| {
                    m.kind == crate::room::Kind::Ask
                        && !m.to.is_empty()
                        && m.to != crate::room::PERSON
                        && crate::sessions::open_ask(&all, m)
                })
                .map(|m| (m.from.clone(), (m.to.clone(), m.id.clone())))
                .collect()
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
            let f = facts.get(&s.session).cloned().unwrap_or_default();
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
        quiet_min: u64,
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
                        quiet_min,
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
        return format!(
            "Task {} ({}) is still quiet {} min after A1 on {}. Check status or step in.",
            task.id, alert.status, quiet_min, actor_name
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
            quiet_min,
        } => execute_alert(
            registry, home, ledger, facts, leads, &task, &alert, &episode, quiet_min, now,
        ),
    }
}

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
    quiet_min: u64,
    now: u64,
) {
    let lead_seat = task
        .lead
        .as_deref()
        .and_then(|l| leads.get(l))
        .map(|(s, _)| s.clone());
    match &alert.to {
        To::Digest => {
            let note = format!(
                "task {} ({}) quiet {} min after A1 and A2 ({})",
                task.id, alert.status, quiet_min, task.title
            );
            let event = ItemEvent {
                at: now,
                kind: "watch_digest".into(),
                note: note.clone(),
            };
            if persist_watch(ledger, &task.id, episode, Some(event)).is_ok()
                && let Some(lead) = lead_seat.as_deref()
            {
                let body = format!("core noted in Digest: {note}");
                write_room_note(home, &task.place, lead, &body, None);
            }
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
                    .find(|s| s.writes)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| target_name.clone())
            } else {
                target_name
            };
            let prompt = alert_prompt(task, alert, &subject_name, quiet_min);
            let sent = deliver_under_lock(registry, ledger, task, target, &was, prompt, now);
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
                }
                Err(e) if e.starts_with("skipped") => {
                    MEMORY
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .episodes
                        .remove(&task.id);
                    eprintln!("liveness: task {}: {e}", task.id);
                }
                Err(e) => {
                    eprintln!("liveness: task {}: {e}", task.id);
                    let room_to = lead_seat.as_deref().unwrap_or(target.as_str());
                    let body = format!("core could not act ({room_base}): {e}");
                    write_room_note(home, &task.place, room_to, &body, Some(target));
                }
            }
        }
    }
}

/// TOCTOU gate under `registry.lock()` -> `ledger::CHANGE` right before typing an alert line.
fn deliver_under_lock(
    registry: &Mutex<crate::sessions::Sessions>,
    ledger: &Ledger,
    task: &Task,
    target: &str,
    was: &LiveSeat,
    prompt: String,
    now: u64,
) -> Result<(), String> {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let all = ledger.list()?;
    let cur = all
        .iter()
        .find(|t| t.id == task.id)
        .ok_or("skipped: the task is gone")?;
    if cur.closed.is_some()
        || cur.custody.holder == CustodyHolder::Owner
        || cur.ask.is_some()
        || cur.watch.breaker_open
        || !ledger.place(&cur.place).auto
    {
        return Err("skipped: item state changed before alert".into());
    }
    let live_now = sessions.live_seat_facts(target);
    let st = state(&live_now.to_seat_facts(false), now);
    if !live_now.live
        || st.moving()
        || matches!(st, SeatState::Held(_) | SeatState::QuotaHeld)
        || live_now.last != was.last
    {
        return Err("skipped: seat moved or held before alert".into());
    }
    sessions.core_line(target, prompt)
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
            if let Some(ev) = event.clone()
                && !t
                    .history
                    .iter()
                    .any(|h| h.kind == ev.kind && h.note == ev.note)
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
        crate::advance::team_note(body, seat),
    ) {
        eprintln!("liveness: room line not written: {e}");
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
