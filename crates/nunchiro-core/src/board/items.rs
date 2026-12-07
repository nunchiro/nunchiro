//! ORCH-2 O2-07: Work Item (`Source::Item`) board projection, §3.3 derived status priority table,
//! code-item `Pin` vs manual-item stored `column`, manual-card migration (§5.3), and item history/undo.
use super::{
    Change, ChangeKind, Column, HISTORY, Receipt, State, is_done, persistence, session_state,
    state_column,
};
use crate::api::{Session, SessionState};
use crate::ledger::{
    Closed, CustodyHolder, ItemReceipt, Ledger, Link, ManualItemSync, Pin, PrSeen, ReceiptBy,
    SignalOutcome, Task, WaitOn, blockers, items_enabled, workers,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Refusal returned when an agent attempts to move a code item (§3.3).
pub const CODE_ITEM_MOVE_REFUSED: &str = "cannot move a code item: its column is derived from live state; use task settle, task wait, or task done";

/// Derived status and board placement metadata for a Work Item (§3.3).
#[derive(Debug, Clone)]
pub(super) struct Derived {
    pub status: &'static str,
    pub phase: State,
    pub board_state: State,
    pub why: String,
    pub next_actor: &'static str,
    pub wait_note: Option<String>,
    pub stale: bool,
}

/// Derives a code item's status in exact §3.3 priority order:
/// `done`/`dropped` -> `needs_you` -> `waiting` -> `working` -> `review` -> `planned`.
pub(super) fn derive_code(
    task: &Task,
    all: &[Task],
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
    merging: &[String],
) -> Derived {
    if let Some(c) = &task.closed {
        let status = if c.how == "dropped" {
            "dropped"
        } else {
            "done"
        };
        return Derived {
            status,
            phase: State::Done,
            board_state: State::Done,
            why: format!("closed ({})", c.how),
            next_actor: "none",
            wait_note: None,
            stale: false,
        };
    }
    let owner_held = task.custody.holder == CustodyHolder::Owner;
    let live_of = |sid: &str| {
        sessions
            .iter()
            .find(|s| s.id == sid && !s.agent_ended && matches!(s.state, SessionState::Running))
    };
    let stale = task
        .seats
        .iter()
        .any(|seat| live_of(&seat.session).is_some_and(|s| s.attention.stale));
    let blks = blockers(task, all);
    let dropped_blocker = blks.iter().find(|b| b.dropped);
    let seat_needs_you = task.seats.iter().any(|seat| {
        sessions.iter().any(|s| {
            s.id == seat.session
                && !s.agent_ended
                && (s.state == SessionState::Failed
                    || (s.state == SessionState::Running
                        && (s.attention.failed || s.attention.waiting)))
        })
    });
    if task.ask.is_some()
        || task.watch.breaker_open
        || seat_needs_you
        || merging.iter().any(|m| m == &task.id)
        || dropped_blocker.is_some()
    {
        let why = if task.ask.is_some() {
            "open owner ask".into()
        } else if task.watch.breaker_open {
            "start breaker open".into()
        } else if merging.iter().any(|m| m == &task.id) {
            "merge approval pending".into()
        } else if let Some(b) = dropped_blocker {
            format!("blocker {} was dropped", b.id)
        } else {
            "seat needs decision".into()
        };
        return Derived {
            status: "needs_you",
            phase: State::NeedsDecision,
            board_state: State::NeedsDecision,
            why,
            next_actor: "owner",
            wait_note: None,
            stale,
        };
    }
    let (phase, any_working, writer_unsettled) = derive_phase(task, sessions, seen);
    if let Some((wait_why, wait_note)) = derive_wait(task, &blks) {
        return Derived {
            status: "waiting",
            phase,
            board_state: State::Waiting,
            why: wait_why,
            next_actor: if owner_held { "owner" } else { "external" },
            wait_note: Some(wait_note),
            stale,
        };
    }
    if any_working || writer_unsettled {
        let why = if owner_held {
            "owner custody"
        } else if any_working {
            "writer working"
        } else {
            "writer resting, unsettled"
        };
        return Derived {
            status: "working",
            phase: State::Working,
            board_state: State::Working,
            why: why.into(),
            next_actor: if owner_held { "owner" } else { "writer" },
            wait_note: None,
            stale,
        };
    }
    if phase == State::Review {
        let why = review_why(task);
        return Derived {
            status: "review",
            phase: State::Review,
            board_state: State::Review,
            why,
            next_actor: if owner_held { "owner" } else { "coordinator" },
            wait_note: None,
            stale,
        };
    }
    Derived {
        status: "planned",
        phase: State::Idle,
        board_state: State::Idle,
        why: if owner_held {
            "owner custody".into()
        } else {
            "no seat worked yet".into()
        },
        next_actor: if owner_held { "owner" } else { "coordinator" },
        wait_note: None,
        stale,
    }
}

fn derive_phase(
    task: &Task,
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
) -> (State, bool, bool) {
    let mut any_working = false;
    let mut writer_live = false;
    let mut any_seat_worked = false;
    for seat in &task.seats {
        if let Some(s) = sessions.iter().find(|s| s.id == seat.session) {
            let st = session_state(s, seen.get(&s.id).copied().unwrap_or(0));
            let live = !s.agent_ended && s.state == SessionState::Running;
            if live && (s.attention.working || s.attention.background > 0) {
                any_working = true;
            }
            if live && seat.writes {
                writer_live = true;
            }
            if s.completion_seq > 0 || st != State::Idle {
                any_seat_worked = true;
            }
        } else {
            // Historical seat no longer in the live registry counts as having worked.
            any_seat_worked = true;
        }
    }
    let settled = task.signal.is_some() || task.review.is_some();
    let writer_unsettled = writer_live && !settled;
    if any_working || writer_unsettled {
        (State::Working, any_working, writer_unsettled)
    } else if settled || any_seat_worked {
        (State::Review, false, false)
    } else {
        (State::Idle, false, false)
    }
}

fn derive_wait(task: &Task, blks: &[crate::ledger::Blocker]) -> Option<(String, String)> {
    if let Some(w) = &task.wait {
        return Some((format!("waiting: {}", w.note), w.note.clone()));
    }
    let open: Vec<&str> = blks
        .iter()
        .filter(|b| !b.dropped)
        .map(|b| b.id.as_str())
        .collect();
    if !open.is_empty() {
        let ids = open.join(", ");
        return Some((format!("blocked by {ids}"), format!("after {ids}")));
    }
    if task.review.as_ref().is_some_and(|r| r.pass)
        && let Some(num) = task.links.iter().find_map(|l| match l {
            Link::Pr {
                number,
                seen: PrSeen::Open | PrSeen::Draft,
                ..
            } => Some(*number),
            _ => None,
        })
    {
        return Some((
            format!("PR #{num} checks pending"),
            format!("PR #{num} checks"),
        ));
    }
    None
}

fn review_why(task: &Task) -> String {
    if let Some(r) = &task.review {
        if r.pass {
            return if task.merge.is_some() {
                "merge approved".into()
            } else {
                "approved, awaiting merge".into()
            };
        }
        return "changes requested".into();
    }
    if let Some(sig) = &task.signal {
        let word = match sig.outcome {
            SignalOutcome::Done => "done",
            SignalOutcome::Failed => "failed",
            SignalOutcome::Blocked => "blocked",
        };
        return format!("settled as {word}");
    }
    "ready for review".into()
}

/// Column placement for a derived status (§3.3). `waiting` NEVER enters `Needs decision`: it uses
/// a custom `State::Waiting` column if configured, otherwise its phase column.
pub(super) fn derived_column<'a>(columns: &'a [Column], derived: &Derived) -> &'a Column {
    match derived.status {
        "done" => columns
            .iter()
            .find(|c| is_done(c))
            .or_else(|| columns.last())
            .unwrap_or(&columns[0]),
        "needs_you" => columns
            .iter()
            .find(|c| c.needs_decision || c.states.contains(&State::NeedsDecision))
            .unwrap_or(&columns[0]),
        "waiting" => columns
            .iter()
            .find(|c| c.states.contains(&State::Waiting))
            .unwrap_or_else(|| {
                let target = state_column(columns, &derived.phase);
                if target.needs_decision || target.states.contains(&State::NeedsDecision) {
                    columns
                        .iter()
                        .find(|c| !c.needs_decision && !c.states.contains(&State::NeedsDecision))
                        .unwrap_or(&columns[0])
                } else {
                    target
                }
            }),
        _ => state_column(columns, &derived.board_state),
    }
}

/// Resolves an item's effective column and whether its `pin` is stale and should be auto-cleared.
pub(super) fn resolve_column<'a>(
    task: &Task,
    columns: &'a [Column],
    derived: &Derived,
) -> (&'a Column, bool) {
    if task.is_code_item() {
        if let Some(pin) = &task.pin {
            if pin.over == derived.status
                && let Some(col) = columns.iter().find(|c| c.id == pin.column)
            {
                return (col, false);
            }
            return (derived_column(columns, derived), true);
        }
        return (derived_column(columns, derived), false);
    }
    if let Some(col_id) = task.column.as_deref()
        && let Some(col) = columns.iter().find(|c| c.id == col_id)
    {
        return (col, false);
    }
    if task.closed.is_some() {
        let done = columns
            .iter()
            .find(|c| is_done(c))
            .or_else(|| columns.last())
            .unwrap_or(&columns[0]);
        return (done, false);
    }
    (&columns[0], false)
}

/// Legacy manual card attachment link to a ledger task (pre-O2-07 lead cards, `park_task`).
fn legacy_linked_task<'a>(card: &persistence::Manual, tasks: &'a [Task]) -> Option<&'a Task> {
    tasks
        .iter()
        .filter(|t| {
            t.seats
                .iter()
                .any(|s| card.attachments.iter().any(|a| a.session_id == s.session))
        })
        .max_by_key(|t| (t.closed.is_none(), t.updated))
}

/// True when a `board.json` manual card has been promoted (became a code item or gained M2 fields)
/// and should render as a `Source::Item` card instead of `Source::Manual`.
fn promoted_to_item(task: &Task) -> bool {
    task.is_code_item()
        || task.ask.is_some()
        || task.wait.is_some()
        || task.signal.is_some()
        || task.custody.holder == CustodyHolder::Owner
}

/// Migrates/syncs `board.json` manual cards into `ledger.json` manual items with the same `id`
/// (§3.3, §5.3). Returns `true` if any ledger task was added or updated.
pub(super) fn sync_manual_to_ledger(
    home: &Path,
    disk: &persistence::Disk,
    sessions: &[Session],
    tasks: &[Task],
) -> bool {
    if disk.manual.is_empty() {
        return false;
    }
    let ledger = Ledger::open(home);
    let mut changed = false;
    for card in &disk.manual {
        let same_id = tasks.iter().find(|t| t.id == card.id);
        if same_id.is_none() && legacy_linked_task(card, tasks).is_some() {
            continue;
        }
        if same_id.is_some_and(Task::is_code_item) {
            continue;
        }
        let col = super::manual_column(card, &disk.columns);
        let closed = disk
            .columns
            .iter()
            .find(|c| c.id == col)
            .filter(|c| is_done(c))
            .map(|_| Closed {
                at: card.last_moved_at.max(card.updated_at),
                how: "done".into(),
            });
        let spec = ManualItemSync {
            id: card.id.clone(),
            place: manual_place(home, card, sessions),
            title: card.title.clone(),
            column: col.to_string(),
            after: card.waits_on.clone(),
            reference: card.reference.clone(),
            receipt: card.receipt.as_ref().map(|r| ItemReceipt {
                sha: r.sha.clone(),
                command: r.command.clone(),
                result: r.result.clone(),
                by: ReceiptBy::Seat,
            }),
            created: card.history.first().map_or(card.updated_at, |h| h.at),
            updated: card.updated_at,
            closed,
        };
        if ledger.sync_manual_item(&spec).unwrap_or(false) {
            changed = true;
        }
    }
    changed
}

fn manual_place(home: &Path, card: &persistence::Manual, sessions: &[Session]) -> PathBuf {
    let live = |id: &str| sessions.iter().find(|s| s.id == id);
    card.session_id
        .as_deref()
        .and_then(live)
        .or_else(|| card.attachments.iter().find_map(|a| live(&a.session_id)))
        .map(|s| s.project.clone())
        .unwrap_or_else(|| home.to_path_buf())
}

/// Output of projecting Work Items onto the board snapshot.
pub(super) struct ItemProjection {
    /// Manual card ids promoted to `Source::Item` (suppressed from `Source::Manual` emission).
    pub promoted_manual: BTreeSet<String>,
    /// Session ids linked to any emitted Work Item (suppressed from `Source::Session` emission).
    pub linked_sessions: BTreeSet<String>,
    /// Emitted `Source::Item` cards.
    pub cards: Vec<Value>,
}

/// Projects `tasks` into `Source::Item` cards, auto-clearing stale code-item pins and computing
/// session deduplication. Returns empty when `orch.items = "off"`.
pub(super) fn project(
    home: &Path,
    disk: &persistence::Disk,
    sessions: &[Session],
    tasks: &mut Vec<Task>,
    merging: &[String],
) -> ItemProjection {
    if !items_enabled(home) {
        return ItemProjection {
            promoted_manual: BTreeSet::new(),
            linked_sessions: BTreeSet::new(),
            cards: vec![],
        };
    }
    if sync_manual_to_ledger(home, disk, sessions, tasks) {
        *tasks = Ledger::open(home).list().unwrap_or_default();
    }
    let mut legacy_tasks: BTreeSet<String> = BTreeSet::new();
    let mut unpromoted_manual: BTreeSet<String> = BTreeSet::new();
    let mut promoted_manual: BTreeSet<String> = BTreeSet::new();
    for card in &disk.manual {
        if let Some(t) = tasks.iter().find(|t| t.id == card.id) {
            if promoted_to_item(t) {
                promoted_manual.insert(card.id.clone());
            } else {
                unpromoted_manual.insert(card.id.clone());
            }
        } else if let Some(t) = legacy_linked_task(card, tasks) {
            legacy_tasks.insert(t.id.clone());
        }
    }
    let mut stale_pins = Vec::new();
    let mut linked_sessions = BTreeSet::new();
    let mut cards = Vec::new();
    for task in tasks.iter() {
        if legacy_tasks.contains(&task.id) || unpromoted_manual.contains(&task.id) {
            continue;
        }
        let derived = derive_code(task, tasks, sessions, &disk.seen, merging);
        if derived.status == "dropped" {
            continue;
        }
        for seat in &task.seats {
            linked_sessions.insert(seat.session.clone());
        }
        let (col, pin_stale) = resolve_column(task, &disk.columns, &derived);
        if pin_stale {
            stale_pins.push(task.id.clone());
        }
        let legacy_manual = disk.manual.iter().find(|m| m.id == task.id);
        let meta = disk.item_meta.get(&task.id);
        cards.push(build_item_card(
            task,
            tasks,
            sessions,
            &disk.seen,
            col,
            &derived,
            pin_stale,
            legacy_manual,
            meta,
        ));
    }
    if !stale_pins.is_empty() {
        let _ = Ledger::open(home).clear_stale_pins(&stale_pins, crate::queue::now_ms());
    }
    ItemProjection {
        promoted_manual,
        linked_sessions,
        cards,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_item_card(
    task: &Task,
    all: &[Task],
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
    col: &Column,
    derived: &Derived,
    pin_stale: bool,
    legacy_manual: Option<&persistence::Manual>,
    meta: Option<&persistence::ItemBoardMeta>,
) -> Value {
    let is_code = task.is_code_item();
    let collapsed = workers(task, |sid| worker_state_of(sessions, sid));
    let workers_json: Vec<Value> = collapsed
        .iter()
        .map(|w| {
            let live = sessions.iter().find(|s| s.id == w.current);
            let seat = task.seats.iter().rfind(|s| s.session == w.current);
            let label = live
                .map(|s| s.label.clone())
                .or_else(|| seat.map(|s| s.name.clone()));
            let role = seat.map(|s| s.role.clone()).unwrap_or_default();
            json!({
                "root": w.root, "current": w.current, "label": label,
                "role": role, "attempts": w.attempts, "state": w.state,
            })
        })
        .collect();
    let attachments: Vec<Value> = collapsed
        .iter()
        .map(|w| {
            let live = sessions.iter().find(|s| s.id == w.current);
            let role = task
                .seats
                .iter()
                .rfind(|s| s.session == w.current)
                .map(|s| s.role.as_str())
                .unwrap_or("");
            json!({
                "session_id": w.current,
                "role": role,
                "label": live.map(|s| &s.label),
                "state": live.map(|s| session_state(s, seen.get(&s.id).copied().unwrap_or(0))),
            })
        })
        .collect();
    let first_session = collapsed.first().map(|w| w.current.clone());
    let note = meta
        .map(|m| m.note.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| legacy_manual.map(|m| m.note.as_str()))
        .unwrap_or("");
    let group = meta
        .map(|m| m.group.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            legacy_manual
                .map(|m| m.group.as_str())
                .filter(|s| !s.is_empty())
        })
        .or(task.parent.as_deref())
        .unwrap_or("");
    let reference = meta
        .map(|m| m.reference.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            legacy_manual
                .map(|m| m.reference.as_str())
                .filter(|s| !s.is_empty())
        })
        .map(String::from)
        .or_else(|| first_ref_link(&task.links))
        .unwrap_or_default();
    let receipt = task.receipt.as_ref().map(|r| Receipt {
        sha: r.sha.clone(),
        command: r.command.clone(),
        result: r.result.clone(),
    });
    let receipt_by = task.receipt.as_ref().map(|r| r.by);
    let mut history: Vec<Change> = legacy_manual.map(|m| m.history.clone()).unwrap_or_default();
    if let Some(m) = meta {
        history.extend(m.history.iter().cloned());
    }
    let last_moved_at = meta
        .map(|m| m.last_moved_at)
        .filter(|&t| t > 0)
        .or_else(|| legacy_manual.map(|m| m.last_moved_at))
        .unwrap_or(task.updated);
    let active_pin = (!pin_stale && is_code).then(|| task.pin.clone()).flatten();
    let text = if !note.trim().is_empty() {
        note
    } else {
        task.title.as_str()
    };
    let item_status = if is_code {
        derived.status
    } else if task.closed.is_some() {
        "done"
    } else if task.ask.is_some() {
        "needs_you"
    } else if task.wait.is_some() {
        "waiting"
    } else {
        "planned"
    };
    let state = if is_code {
        Some(derived.board_state.clone())
    } else {
        None
    };
    json!({
        "id": task.id, "source": "item", "title": task.title, "note": note, "text": text,
        "task": task.id, "session_id": first_session, "project": task.place, "column": col.id,
        "state": state, "stale": derived.stale, "updated_at": task.updated,
        "group": group, "ref": reference, "receipt": receipt, "waits_on": task.after,
        "attachments": attachments, "last_moved_at": last_moved_at, "history": history,
        "can_undo": meta.is_some_and(|m| m.undo.is_some()),
        "item_status": item_status, "is_code_item": is_code, "links": task.links,
        "custody": task.custody, "next_actor": derived.next_actor, "why": derived.why,
        "workers": workers_json, "wait_note": derived.wait_note, "pin": active_pin,
        "receipt_by": receipt_by, "item_events": item_events(task),
        "open_work": open_work_summary(task, all, &collapsed),
    })
}

fn worker_state_of(sessions: &[Session], sid: &str) -> crate::ledger::WorkerState {
    use crate::ledger::WorkerState;
    match sessions.iter().find(|s| s.id == sid) {
        Some(s) if !s.agent_ended && s.state == SessionState::Running => WorkerState::Working,
        Some(s) if s.state == SessionState::Failed => WorkerState::Failed,
        Some(s) if s.agent_ended || s.state == SessionState::Exited => WorkerState::Completed,
        Some(s) if matches!(s.state, SessionState::Closed | SessionState::Resumable) => {
            WorkerState::Stopped
        }
        None => WorkerState::Missing,
        _ => WorkerState::Unknown,
    }
}

fn first_ref_link(links: &[Link]) -> Option<String> {
    links.iter().find_map(|l| match l {
        Link::File { path } => Some(path.display().to_string()),
        Link::Url { url } => Some(url.clone()),
        Link::Pr { .. } => None,
    })
}

fn item_events(task: &Task) -> Vec<Value> {
    let mut events = Vec::new();
    if let Some(sig) = &task.signal {
        let word = match sig.outcome {
            SignalOutcome::Done => "done",
            SignalOutcome::Failed => "failed",
            SignalOutcome::Blocked => "blocked",
        };
        let text = if sig.note.is_empty() {
            format!("settled as {word}")
        } else {
            format!("settled as {word}: {}", sig.note)
        };
        events.push(json!({"at": sig.at, "kind": "signal", "actor": sig.by, "text": text}));
    }
    if let Some(rev) = &task.review {
        let verdict = if rev.pass {
            "passed"
        } else {
            "changes requested"
        };
        let text = if rev.note.is_empty() {
            format!("verdict: {verdict}")
        } else {
            format!("verdict: {verdict} — {}", rev.note)
        };
        events.push(json!({"at": rev.at, "kind": "verdict", "actor": rev.name, "text": text}));
    }
    if let Some(w) = &task.wait {
        let target = match &w.on {
            WaitOn::Pr(n) => format!("PR #{n}"),
            WaitOn::Item(id) => format!("#{id}"),
            WaitOn::Until(ms) => format!("until {ms}"),
            WaitOn::Other => "external".into(),
        };
        events.push(json!({
            "at": w.since, "kind": "wait", "actor": w.by,
            "text": format!("waiting on {target}: {}", w.note),
        }));
    }
    if let Some(ask) = &task.ask {
        events.push(json!({"at": ask.at, "kind": "ask", "actor": ask.by, "text": ask.text}));
    }
    if task.custody.since > 0 {
        let holder = match task.custody.holder {
            CustodyHolder::Owner => "owner",
            CustodyHolder::Agent => "agent",
        };
        events.push(json!({
            "at": task.custody.since, "kind": "custody", "actor": task.custody.by,
            "text": format!("custody -> {holder}"),
        }));
    }
    for stalled in &task.advance.stalled {
        events.push(json!({
            "at": stalled.at, "kind": "alert", "actor": stalled.name, "text": stalled.why,
        }));
    }
    if task.watch.breaker_open {
        events.push(json!({
            "at": task.updated, "kind": "alert", "actor": "nunchiro",
            "text": "start breaker open after consecutive failures",
        }));
    }
    events.sort_by_key(|e| e["at"].as_u64().unwrap_or(0));
    events
}

fn open_work_summary(
    task: &Task,
    all: &[Task],
    collapsed: &[crate::ledger::Worker],
) -> Vec<String> {
    if task.closed.is_some() {
        return vec![];
    }
    let mut out = Vec::new();
    for w in collapsed {
        if w.state.is_live() {
            let state = match w.state {
                crate::ledger::WorkerState::Working => "working",
                _ => "unknown",
            };
            out.push(format!("worker {} ({state})", w.current));
        }
    }
    for l in &task.links {
        if let Link::Pr { number, seen, .. } = l
            && matches!(seen, PrSeen::Open | PrSeen::Draft | PrSeen::Unknown)
        {
            let word = match seen {
                PrSeen::Open => "open",
                PrSeen::Draft => "draft",
                _ => "unknown",
            };
            out.push(format!("PR #{number} ({word})"));
        }
    }
    if let Some(w) = &task.wait {
        out.push(format!("wait: {}", w.note));
    }
    if task.ask.is_some() {
        out.push("open owner ask".into());
    }
    if task.watch.breaker_open {
        out.push("breaker open".into());
    }
    for child in all
        .iter()
        .filter(|c| c.closed.is_none() && c.parent.as_deref() == Some(task.id.as_str()))
    {
        out.push(format!("child {}", child.id));
    }
    out
}

/// Moves a Work Item (`Source::Item`) or updates its code-item `Pin` / owner close (§3.3).
pub(super) fn move_item(
    home: &Path,
    disk: &mut persistence::Disk,
    sessions: &[Session],
    id: &str,
    to_column: &str,
    actor: &str,
    merging: &[String],
) -> Result<(), String> {
    super::require_column(&disk.columns, to_column)?;
    let ledger = Ledger::open(home);
    let tasks = ledger.list()?;
    let task = tasks
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("board item not found: {id}"))?;
    let derived = derive_code(task, &tasks, sessions, &disk.seen, merging);
    let (from_col, _) = resolve_column(task, &disk.columns, &derived);
    let from_id = from_col.id.clone();
    let target = disk
        .columns
        .iter()
        .find(|c| c.id == to_column)
        .ok_or("board column not found")?;
    let target_done = is_done(target);
    let now = crate::queue::now_ms();

    if task.is_code_item() && actor != "owner" {
        record_item_change(
            disk,
            id,
            actor,
            ChangeKind::Refused,
            Some(from_id),
            to_column,
            Some(CODE_ITEM_MOVE_REFUSED),
            now,
        );
        let _ = disk.save(home);
        return Err(
            "cannot move a code item: its column is derived from live state; use task settle, task wait, or task done"
                .into(),
        );
    }

    let prev_moved = disk
        .item_meta
        .get(id)
        .map_or(task.updated, |m| m.last_moved_at);
    let undo = persistence::ItemUndo {
        column: task.column.clone(),
        pin: task.pin.clone(),
        closed: task.closed.clone(),
        last_moved_at: prev_moved,
    };
    let is_code = task.is_code_item();
    ledger.change_task_with_wakes(id, |t, _| {
        if is_code {
            if target_done {
                t.closed = Some(Closed {
                    at: now,
                    how: "done".into(),
                });
                t.pin = None;
            } else {
                let mut d = derived.clone();
                if t.closed.is_some() {
                    t.closed = None;
                    d = derive_code(t, &tasks, sessions, &disk.seen, merging);
                }
                let natural = derived_column(&disk.columns, &d).id.clone();
                t.pin = (to_column != natural).then(|| Pin {
                    column: to_column.to_string(),
                    over: d.status.to_string(),
                });
            }
        } else {
            t.column = Some(to_column.to_string());
            t.closed = target_done.then(|| Closed {
                at: now,
                how: "done".into(),
            });
        }
        t.updated = now.max(t.updated);
        Ok(true)
    })?;
    if !is_code && let Some(manual) = disk.manual.iter_mut().find(|m| m.id == id) {
        let before = manual.clone();
        manual.column = to_column.to_string();
        super::commit(manual, before, actor)?;
    }
    let meta = disk.item_meta.entry(id.to_string()).or_default();
    meta.undo = Some(undo);
    meta.last_moved_at = now;
    record_item_change(
        disk,
        id,
        actor,
        ChangeKind::Move,
        Some(from_id),
        to_column,
        None,
        now,
    );
    Ok(())
}

/// Closes a Work Item via `board_done`, optionally storing a receipt; owner close is never refused
/// and keeps one-step Undo.
pub(super) fn done_item(
    home: &Path,
    disk: &mut persistence::Disk,
    sessions: &[Session],
    id: &str,
    receipt: Option<Receipt>,
    actor: &str,
    merging: &[String],
) -> Result<(), String> {
    let done_col = disk
        .columns
        .iter()
        .find(|c| c.proof)
        .or_else(|| {
            disk.columns
                .iter()
                .find(|c| c.states.contains(&State::Done))
        })
        .ok_or("the board has no Done column")?
        .id
        .clone();
    let ledger = Ledger::open(home);
    let tasks = ledger.list()?;
    let task = tasks
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("board item not found: {id}"))?;
    let derived = derive_code(task, &tasks, sessions, &disk.seen, merging);
    let from_id = resolve_column(task, &disk.columns, &derived).0.id.clone();
    let now = crate::queue::now_ms();
    let prev_moved = disk
        .item_meta
        .get(id)
        .map_or(task.updated, |m| m.last_moved_at);
    let undo = persistence::ItemUndo {
        column: task.column.clone(),
        pin: task.pin.clone(),
        closed: task.closed.clone(),
        last_moved_at: prev_moved,
    };
    let is_code = task.is_code_item();
    ledger.change_task_with_wakes(id, |t, _| {
        if let Some(r) = &receipt {
            t.receipt = Some(ItemReceipt::new(
                r.sha.clone(),
                &r.command,
                &r.result,
                ReceiptBy::Seat,
            ));
        }
        t.closed = Some(Closed {
            at: now,
            how: "done".into(),
        });
        if is_code {
            t.pin = None;
        } else {
            t.column = Some(done_col.clone());
        }
        t.updated = now.max(t.updated);
        Ok(true)
    })?;
    if !is_code && let Some(manual) = disk.manual.iter_mut().find(|m| m.id == id) {
        let before = manual.clone();
        if let Some(r) = receipt {
            manual.receipt = Some(r);
        }
        manual.column = done_col.clone();
        super::commit(manual, before, actor)?;
    }
    let meta = disk.item_meta.entry(id.to_string()).or_default();
    meta.undo = Some(undo);
    meta.last_moved_at = now;
    record_item_change(
        disk,
        id,
        actor,
        ChangeKind::Move,
        Some(from_id),
        &done_col,
        None,
        now,
    );
    Ok(())
}

/// Undoes the last board move/close/pin on a `Source::Item` card.
pub(super) fn undo_item(
    home: &Path,
    disk: &mut persistence::Disk,
    sessions: &[Session],
    id: &str,
    actor: &str,
    merging: &[String],
) -> Result<(), String> {
    let undo = disk
        .item_meta
        .get(id)
        .and_then(|m| m.undo.clone())
        .ok_or("nothing to undo on this card")?;
    let ledger = Ledger::open(home);
    let tasks = ledger.list()?;
    let task = tasks
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("board item not found: {id}"))?;
    let from_id = {
        let d = derive_code(task, &tasks, sessions, &disk.seen, merging);
        resolve_column(task, &disk.columns, &d).0.id.clone()
    };
    let now = crate::queue::now_ms();
    let restored = ledger.change_task_with_wakes(id, |t, _| {
        t.column = undo.column.clone();
        t.pin = undo.pin.clone();
        t.closed = undo.closed.clone();
        t.updated = now.max(t.updated);
        Ok(true)
    })?;
    let to_id = {
        let d = derive_code(&restored, &tasks, sessions, &disk.seen, merging);
        resolve_column(&restored, &disk.columns, &d).0.id.clone()
    };
    if !restored.is_code_item()
        && let Some(manual) = disk.manual.iter_mut().find(|m| m.id == id)
    {
        manual.column = to_id.clone();
        manual.last_moved_at = undo.last_moved_at;
    }
    let meta = disk.item_meta.entry(id.to_string()).or_default();
    meta.undo = None;
    meta.last_moved_at = undo.last_moved_at;
    record_item_change(
        disk,
        id,
        actor,
        ChangeKind::Undo,
        Some(from_id),
        &to_id,
        None,
        now,
    );
    Ok(())
}

/// Records an agent refusal in a `Source::Item` card's history without modifying the item.
pub(super) fn record_item_refusal(
    home: &Path,
    id: &str,
    actor: &str,
    from: &str,
    to: &str,
    reason: &str,
) -> Result<(), String> {
    let mut disk = persistence::Disk::load(home)?;
    record_item_change(
        &mut disk,
        id,
        actor,
        ChangeKind::Refused,
        Some(from.into()),
        to,
        Some(reason),
        crate::queue::now_ms(),
    );
    disk.save(home)
}

#[allow(clippy::too_many_arguments)]
fn record_item_change(
    disk: &mut persistence::Disk,
    id: &str,
    actor: &str,
    kind: ChangeKind,
    from: Option<String>,
    to: &str,
    reason: Option<&str>,
    at: u64,
) {
    let meta = disk.item_meta.entry(id.to_string()).or_default();
    meta.history.push(Change {
        at,
        actor: actor.into(),
        kind,
        from,
        to: to.into(),
        reason: reason.map(Into::into),
    });
    let over = meta.history.len().saturating_sub(HISTORY);
    meta.history.drain(..over);
}
