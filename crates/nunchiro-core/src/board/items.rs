//! ORCH-2 O2-07: Work Item (`Source::Item`) board projection, §3.3 derived status priority table,
//! code-item `Pin` vs manual-item stored `column`, manual-card migration (§5.3), and item history/undo.
use super::{
    Attachment, Change, ChangeKind, Column, HISTORY, Receipt, State, is_done, persistence,
    session_state, state_column,
};
use crate::api::{Session, SessionState};
use crate::ledger::{
    Closed, CustodyHolder, DeriveFacts, ItemReceipt, Ledger, Link, ManualItemSync, Pin, ReceiptBy,
    Reviewer, SignalOutcome, Task, WaitOn, blockers, derive_item_status, items_enabled,
    parse_ref_link, workers,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Refusal returned when an agent attempts to move or close a code item (§3.3).
pub const CODE_ITEM_MOVE_REFUSED: &str = "cannot move a code item: its column is derived from live state; use task settle, task wait, or task done";

/// Derived status and board placement metadata for a Work Item (§3.3).
#[derive(Debug, Clone)]
pub(super) struct Derived {
    pub status: &'static str,
    pub phase: State,
    pub board_state: State,
    pub why: String,
    pub next_actor: &'static str,
    pub waits_for: &'static str,
    pub wait_note: Option<String>,
    pub lead_wait: bool,
    pub stale: bool,
    pub review_stale: bool,
}

/// Derives a code item's status via the shared §3.3 ledger derivation function:
/// `done`/`dropped` -> `needs_you` -> `waiting` -> `working` -> `review` -> `planned`.
pub(super) fn derive_code(
    task: &Task,
    all: &[Task],
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
    merging: &[String],
) -> Derived {
    let blks = blockers(task, all);
    let stale = seat_is_stale(task, sessions);
    let seat_needs_you = seat_needs_decision(task, sessions);
    let review_stale = crate::ledger::round::stale(task);
    let now = seats_now(task, sessions, review_stale);
    let phase = derive_phase(task, &now);
    let any_working = now.any_working;
    let core = derive_item_status(
        task,
        &DeriveFacts {
            blockers: &blks,
            seat_needs_you,
            merging: merging.iter().any(|m| m == &task.id),
            any_working,
            writer_working: now.writer_working,
            writer_live: now.writer_live,
            writer_unsettled: now.writer_unsettled,
            reviewer: now.reviewer,
            in_review: phase == State::Review,
            review_stale,
            lead_wait: !any_working
                && task.seats.iter().any(|seat| {
                    let mut s = sessions.iter();
                    s.any(|s| s.id == seat.session && waits_for_lead(s))
                }),
        },
    );
    let board_state = status_board_state(core.status);
    let phase = match core.status {
        "done" | "dropped" => State::Done,
        "needs_you" => State::NeedsDecision,
        _ => phase,
    };
    let why = if review_stale && matches!(core.status, "review" | "planned") {
        "review out of date".into()
    } else {
        // An open review says itself where it stands.
        let own = now
            .reviewer
            .is_none()
            .then(|| derive_reason(task, sessions, seen, core.status));
        own.flatten().map_or(core.why, String::from)
    };
    Derived {
        status: core.status,
        phase,
        board_state,
        why,
        next_actor: core.next_actor,
        waits_for: core.waits_for,
        wait_note: core.wait_note,
        lead_wait: core.lead_wait,
        review_stale,
        stale: task.closed.is_none() && stale,
    }
}

pub(super) fn waits_for_lead(s: &Session) -> bool {
    s.attention.asking && !s.attention.working
}

fn seat_is_stale(task: &Task, sessions: &[Session]) -> bool {
    task.seats.iter().any(|seat| {
        sessions.iter().any(|s| {
            s.id == seat.session
                && !s.agent_ended
                && s.state == SessionState::Running
                && s.attention.stale
        })
    })
}

fn seat_needs_decision(task: &Task, sessions: &[Session]) -> bool {
    task.seats.iter().any(|seat| {
        sessions.iter().any(|s| {
            s.id == seat.session
                && !s.agent_ended
                && (s.state == SessionState::Failed
                    || (s.state == SessionState::Running
                        && (s.attention.failed || s.attention.waiting)))
        })
    })
}

fn status_board_state(status: &str) -> State {
    match status {
        "done" | "dropped" => State::Done,
        "needs_you" => State::NeedsDecision,
        "waiting" => State::Waiting,
        "working" => State::Working,
        "review" => State::Review,
        _ => State::Idle,
    }
}

/// The newer of the writer's signal and the review verdict: whether it leaves the item ready for review or approved,
/// and the words for it. `None` when neither is recorded.
fn last_result(task: &Task) -> Option<(bool, &'static str)> {
    let signal = task.signal.as_ref().map(|s| match s.outcome {
        SignalOutcome::Done => (true, "settled as done"),
        SignalOutcome::Failed => (false, "settled as failed"),
        SignalOutcome::Blocked => (false, "settled as blocked"),
    });
    match (&task.signal, &task.review) {
        (Some(s), Some(r)) if s.at > r.at => signal,
        (_, Some(r)) if r.pass => Some((true, "approved")),
        (_, Some(_)) => Some((false, "changes requested")),
        _ => signal,
    }
}

/// Words of the board's own where the shared derivation's do not fit: an open item whose work stopped short of review,
/// and one settled again after changes were requested.
fn derive_reason(
    task: &Task,
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
    status: &str,
) -> Option<&'static str> {
    let result = last_result(task);
    match status {
        "review" if task.review.as_ref().is_some_and(|r| !r.pass) => result.map(|(_, why)| why),
        "planned" if task.custody.holder != CustodyHolder::Owner => match result {
            Some((_, why)) => Some(why),
            // A seat between turns has not stopped.
            None if task
                .seats
                .iter()
                .any(|s| sessions.iter().any(|now| now.id == s.session && lives(now))) =>
            {
                Some("resting, no result yet")
            }
            None => any_seat_worked(task, sessions, seen).then_some("stopped with no result"),
        },
        _ => None,
    }
}

/// A seat no longer in the live registry counts as having worked.
fn any_seat_worked(task: &Task, sessions: &[Session], seen: &BTreeMap<String, u64>) -> bool {
    task.seats.iter().any(|seat| {
        sessions
            .iter()
            .find(|s| s.id == seat.session)
            .is_none_or(|s| {
                let st = session_state(s, seen.get(&s.id).copied().unwrap_or(0));
                s.completion_seq > 0 || st != State::Idle
            })
    })
}

fn lives(s: &Session) -> bool {
    !s.agent_ended && s.state == SessionState::Running
}

/// What the seats of an item do now.
struct SeatsNow {
    any_working: bool,
    writer_working: bool,
    writer_live: bool,
    writer_unsettled: bool,
    reviewer: Option<Reviewer>,
}

fn seats_now(task: &Task, sessions: &[Session], review_stale: bool) -> SeatsNow {
    let live = |id: &str| sessions.iter().find(|s| s.id == id).filter(|s| lives(s));
    let works =
        |id: &str| live(id).is_some_and(|s| s.attention.working || s.attention.background > 0);
    let any = |f: &dyn Fn(&crate::ledger::Seat) -> bool| task.seats.iter().any(f);
    let writer_live = any(&|s| s.writes && live(&s.session).is_some());
    SeatsNow {
        any_working: any(&|s| works(&s.session)),
        writer_working: any(&|s| s.writes && works(&s.session)),
        writer_live,
        writer_unsettled: writer_live && last_result(task).is_none(),
        reviewer: crate::ledger::round::open(task)
            .filter(|_| task.closed.is_none() && !review_stale)
            .map(|s| match live(&s.session) {
                Some(_) if works(&s.session) => Reviewer::Working,
                Some(_) => Reviewer::Resting,
                None => Reviewer::Stopped,
            }),
    }
}

/// The item's phase from its seats and its last result. A seat that stopped is no result: only an open review, a
/// `done` signal or a passed review puts an item in Review.
fn derive_phase(task: &Task, now: &SeatsNow) -> State {
    if now.writer_working {
        State::Working
    } else if now.reviewer.is_some() {
        State::Review
    } else if now.any_working || now.writer_unsettled {
        State::Working
    } else if last_result(task).is_some_and(|(ready, _)| ready) {
        State::Review
    } else {
        State::Idle
    }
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
        || task.ready.is_some()
        || task.custody.holder == CustodyHolder::Owner
}

/// One-way batched migration of unmigrated open `board.json` manual cards into `ledger.json`
/// (§3.3, §5.3). Closed/Done manual cards stay in `board.json` until Phase 4 and are NEVER copied.
/// Returns `true` only when at least one new item was written to `ledger.json`.
fn sync_manual_to_ledger(
    home: &Path,
    disk: &mut persistence::Disk,
    sessions: &[Session],
    tasks: &[Task],
) -> Result<bool, String> {
    if disk.manual.is_empty() {
        return Ok(false);
    }
    let mut pending = Vec::new();
    for card in &disk.manual {
        if disk.item_meta.get(&card.id).is_some_and(|m| m.migrated) {
            continue;
        }
        if tasks.iter().any(|t| t.id == card.id) {
            continue;
        }
        if legacy_linked_task(card, tasks).is_some() {
            continue;
        }
        let col = super::manual_column(card, &disk.columns);
        let in_done = disk
            .columns
            .iter()
            .find(|c| c.id == col)
            .is_some_and(is_done);
        if in_done {
            continue;
        }
        pending.push(ManualItemSync {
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
            closed: None,
            work: card.work.clone(),
            words: card.words.as_deref().cloned().unwrap_or_default(),
        });
    }
    if pending.is_empty() {
        return Ok(false);
    }
    crate::ledger::together(home, || {
        let migrated = Ledger::open(home).migrate_manual_items(&pending)?;
        if migrated.is_empty() {
            return Ok(false);
        }
        for id in &migrated {
            disk.item_meta.entry(id.clone()).or_default().migrated = true;
        }
        let saved = disk.save(home);
        // With the files the tasks stand already, and the next look marks the cards.
        if crate::database::of(home)?.is_some() {
            saved?;
        }
        Ok(true)
    })
}

/// With the task database a card without a task gets one in the save of the request that read the Board.
pub(super) fn with_tasks(
    home: &Path,
    disk: &mut persistence::Disk,
    sessions: &[Session],
) -> Result<(), String> {
    if crate::database::of(home)?.is_none() || !items_enabled(home) {
        return Ok(());
    }
    let tasks = Ledger::open(home).list()?;
    sync_manual_to_ledger(home, disk, sessions, &tasks).map(drop)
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

/// Syncs an explicit `BoardPut` edit on a manual card into its ledger manual item (if present).
pub(super) fn sync_manual_put(
    home: &Path,
    columns: &[Column],
    card: &persistence::Manual,
) -> Result<(), String> {
    if !items_enabled(home) {
        return Ok(());
    }
    let (column, updated_at) = (card.column.as_str(), card.updated_at);
    let in_done = columns.iter().find(|c| c.id == column).is_some_and(is_done);
    Ledger::open(home).sync_manual_edit(&card.id, |t| {
        let trimmed = card.title.trim();
        if !trimmed.is_empty() {
            t.title = trimmed.to_string();
        }
        t.column = Some(column.to_string());
        if in_done && t.closed.is_none() {
            t.closed = Some(Closed {
                at: updated_at,
                how: "done".into(),
                open_work: crate::ledger::close::unverified_done(t, &Ledger::open(home), |_| {
                    crate::ledger::WorkerState::Unknown
                }),
            });
        } else if !in_done {
            t.closed = None;
        }
        t.updated = updated_at.max(t.updated);
    })?;
    Ok(())
}

/// Syncs an explicit `BoardMove` on a manual card into its ledger manual item (if present).
pub(super) fn sync_manual_move(
    home: &Path,
    columns: &[Column],
    id: &str,
    column: &str,
    updated_at: u64,
) -> Result<(), String> {
    if !items_enabled(home) {
        return Ok(());
    }
    let in_done = columns.iter().find(|c| c.id == column).is_some_and(is_done);
    Ledger::open(home).sync_manual_edit(id, |t| {
        t.column = Some(column.to_string());
        t.closed = in_done.then(|| Closed {
            at: updated_at,
            how: "done".into(),
            open_work: crate::ledger::close::unverified_done(t, &Ledger::open(home), |_| {
                crate::ledger::WorkerState::Unknown
            }),
        });
        t.updated = updated_at.max(t.updated);
    })?;
    Ok(())
}

/// Syncs explicit `BoardTaskPut` fields on a manual card into its ledger manual item (if present).
pub(super) fn sync_manual_task_put(
    home: &Path,
    id: &str,
    reference: Option<String>,
    waits_on: Option<Vec<String>>,
    receipt: Option<Option<Receipt>>,
    updated_at: u64,
) -> Result<(), String> {
    if !items_enabled(home) {
        return Ok(());
    }
    Ledger::open(home).sync_manual_edit(id, |t| {
        apply_manual_meta_fields(t, &reference, &waits_on, &receipt, updated_at);
    })?;
    Ok(())
}

fn apply_manual_meta_fields(
    t: &mut Task,
    reference: &Option<String>,
    waits_on: &Option<Vec<String>>,
    receipt: &Option<Option<Receipt>>,
    updated_at: u64,
) -> bool {
    let before = t.clone();
    if let Some(after) = waits_on {
        t.after = after.clone();
    }
    if let Some(r) = receipt {
        t.receipt = r.as_ref().map(|r| ItemReceipt {
            sha: r.sha.clone(),
            command: r.command.clone(),
            result: r.result.clone(),
            by: ReceiptBy::Seat,
        });
    }
    if let Some(ref_str) = reference
        && !ref_str.trim().is_empty()
        && let Ok(link) = parse_ref_link(ref_str)
    {
        let _ = t.add_link(link);
    }
    if *t != before {
        t.updated = updated_at.max(t.updated);
        t.bump_seq();
        return true;
    }
    false
}

/// Applies an owner `BoardTaskPut` onto a pure ledger manual item (created via `task new`, with no `disk.manual` row).
/// Enforces `one_writer`, one open task per session, and `SEATS_KEPT` through `Ledger::seat_with_role`.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_manual_item_task_put(
    home: &Path,
    sessions: &[Session],
    id: &str,
    reference: Option<String>,
    waits_on: Option<Vec<String>>,
    receipt: Option<Option<Receipt>>,
    attachments: Option<Vec<Attachment>>,
    updated_at: u64,
) -> Result<(), String> {
    if !items_enabled(home) {
        return Err("manual card not found".into());
    }
    let ledger = Ledger::open(home);
    let existing = ledger
        .list()?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| "manual card not found".to_string())?;
    if existing.is_code_item() {
        return Err("cannot edit a code item with board task put".into());
    }
    if let Some(atts) = &attachments
        && atts.len() > 1
    {
        return Err("a manual item accepts at most one writer attachment".into());
    }
    let _ = ledger.sync_manual_edit(id, |t| {
        apply_manual_meta_fields(t, &reference, &waits_on, &receipt, updated_at);
    })?;
    if let Some(att) = attachments.and_then(|mut v| v.pop()) {
        let live_sess = sessions.iter().find(|s| s.id == att.session_id);
        let name = live_sess
            .map(|s| s.label.clone())
            .filter(|l| !l.trim().is_empty())
            .unwrap_or_else(|| att.session_id.clone());
        let role = if att.role.trim().is_empty() {
            "worker".to_string()
        } else {
            att.role
        };
        let is_live = |sid: &str| worker_state_of(sessions, sid).is_live();
        ledger.seat_with_role(
            id,
            &att.session_id,
            &name,
            role,
            true,
            live_sess.map(|s| s.project.as_path()),
            updated_at,
            &is_live,
            None,
        )?;
        ledger.change_task_with_wakes(id, |t, _| {
            if let Some(seat) = t.seats.iter_mut().rfind(|s| s.session == att.session_id) {
                seat.kind = live_sess.map(|s| s.kind);
                seat.briefed_by = Some(crate::ledger::BriefBy::Owner);
            }
            t.ever_code = true;
            t.bump_seq();
            Ok(true)
        })?;
    }
    Ok(())
}

/// Syncs an explicit `BoardUndo` on a manual card back into its ledger manual item (if present).
pub(super) fn sync_manual_undo(
    home: &Path,
    columns: &[Column],
    card: &persistence::Manual,
) -> Result<(), String> {
    if !items_enabled(home) {
        return Ok(());
    }
    let col = super::manual_column(card, columns);
    let in_done = columns.iter().find(|c| c.id == col).is_some_and(is_done);
    Ledger::open(home).sync_manual_edit(&card.id, |t| {
        if !card.title.trim().is_empty() {
            t.title = card.title.clone();
        }
        t.column = Some(col.to_string());
        t.after = card.waits_on.clone();
        t.receipt = card.receipt.as_ref().map(|r| ItemReceipt {
            sha: r.sha.clone(),
            command: r.command.clone(),
            result: r.result.clone(),
            by: ReceiptBy::Seat,
        });
        t.closed = in_done.then(|| Closed {
            at: card.updated_at,
            how: "done".into(),
            open_work: crate::ledger::close::unverified_done(t, &Ledger::open(home), |_| {
                crate::ledger::WorkerState::Unknown
            }),
        });
        t.updated = card.updated_at.max(t.updated);
    })?;
    Ok(())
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

/// Projects `tasks` into `Source::Item` cards, migrating unmigrated open manual cards once in a
/// batch and clearing stale code-item pins when `merging` is complete.
pub(super) fn project(
    home: &Path,
    disk: &mut persistence::Disk,
    sessions: &[Session],
    tasks: &mut Vec<Task>,
    merging: Option<&[String]>,
) -> Result<ItemProjection, String> {
    if !items_enabled(home) {
        return Ok(empty_projection());
    }
    // With the task database `with_tasks` did it, in the save that read the Board. Here the Board can be an old one.
    if crate::database::of(home)?.is_none()
        && sync_manual_to_ledger(home, disk, sessions, tasks).unwrap_or(false)
    {
        *tasks = Ledger::open(home).list()?;
    }
    let (proj, stale_pins) = project_cards(home, disk, sessions, tasks, merging.unwrap_or(&[]));
    let to_clear: Vec<String> = stale_pins
        .into_iter()
        .filter(|(_, over)| merging.is_some() || over != "needs_you")
        .map(|(id, _)| id)
        .collect();
    if !to_clear.is_empty() {
        let _ = Ledger::open(home).clear_stale_pins(&to_clear, crate::queue::now_ms());
    }
    Ok(proj)
}

/// Pure read-only Work Item projection for background decision reads (`decisions.rs`).
/// Never writes to `ledger.json` or `board.json`, and never clears `Task.pin`.
pub(super) fn project_readonly(
    home: &Path,
    disk: &persistence::Disk,
    sessions: &[Session],
    tasks: &[Task],
    merging: &[String],
) -> ItemProjection {
    if !items_enabled(home) {
        return empty_projection();
    }
    project_cards(home, disk, sessions, tasks, merging).0
}

fn empty_projection() -> ItemProjection {
    ItemProjection {
        promoted_manual: BTreeSet::new(),
        linked_sessions: BTreeSet::new(),
        cards: vec![],
    }
}

fn project_cards(
    home: &Path,
    disk: &persistence::Disk,
    sessions: &[Session],
    tasks: &[Task],
    merging: &[String],
) -> (ItemProjection, Vec<(String, String)>) {
    let places = Ledger::open(home).load_snapshot();
    let mut road_not_now: BTreeMap<&Path, Option<BTreeSet<String>>> = BTreeMap::new();
    for task in tasks.iter().filter(|t| t.closed.is_none()) {
        road_not_now
            .entry(task.place.as_path())
            .or_insert_with(|| crate::ledger::road::not_now_keys(home, &task.place).ok());
    }
    let mut legacy_tasks = BTreeSet::new();
    let mut unpromoted_manual = BTreeSet::new();
    let mut promoted_manual = BTreeSet::new();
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
    for task in tasks {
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
        if pin_stale && let Some(pin) = &task.pin {
            stale_pins.push((task.id.clone(), pin.over.clone()));
        }
        let legacy_manual = disk.manual.iter().find(|m| m.id == task.id);
        let meta = disk.item_meta.get(&task.id);
        let road_state = road_not_now
            .get(task.place.as_path())
            .and_then(|s| s.as_ref());
        let rule = places.place(&task.place);
        cards.push(build_item_card(
            home,
            task,
            tasks,
            sessions,
            &disk.seen,
            col,
            &derived,
            pin_stale,
            legacy_manual,
            meta,
            road_state,
            &rule,
        ));
    }
    (
        ItemProjection {
            promoted_manual,
            linked_sessions,
            cards,
        },
        stale_pins,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_item_card(
    home: &Path,
    task: &Task,
    all: &[Task],
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
    col: &Column,
    derived: &Derived,
    pin_stale: bool,
    legacy_manual: Option<&persistence::Manual>,
    meta: Option<&persistence::ItemBoardMeta>,
    road_state: Option<&BTreeSet<String>>,
    rule: &crate::ledger::Place,
) -> Value {
    let is_code = task.is_code_item();
    let collapsed = workers(task, |sid| worker_state_of(sessions, sid));
    let (workers_json, attachments) =
        item_workers_and_attachments(task, sessions, seen, &collapsed);
    let display = item_display_fields(task, legacy_manual, meta);
    let receipt = task.receipt.as_ref().map(|r| Receipt {
        sha: r.sha.clone(),
        command: r.command.clone(),
        result: r.result.clone(),
    });
    let active_pin = (!pin_stale && is_code).then(|| task.pin.clone()).flatten();
    let item_status = if is_code {
        derived.status
    } else {
        manual_item_status(task, derived)
    };
    let state = is_code.then(|| derived.board_state.clone());
    let mut card = json!({
        "id": task.id, "source": "item", "title": task.title, "note": display.note,
        "text": display.text, "task": task.id,
        "session_id": collapsed.first().map(|w| w.current.clone()),
        "parent":task.parent, "route_line":super::brief::route(task,sessions), "review_stale":derived.review_stale,
        "review_pending":crate::ledger::round::pending(task),
        "route_session":task.seats.last().map(|s|&s.session),
        "project": task.place, "column": col.id, "state": state, "stale": derived.stale,
        "updated_at": task.updated, "group": display.group, "ref": display.reference,
        "receipt": receipt, "waits_on": task.after, "attachments": attachments,
        "last_moved_at": display.last_moved_at, "history": display.history,
        "can_undo": meta.is_some_and(|m| m.undo.is_some()),
        "item_status": item_status, "is_code_item": is_code, "links": links_now(task),
        "custody": task.custody, "next_actor": derived.next_actor, "why": derived.why,
        "workers": workers_json, "wait_note": derived.wait_note, "lead_wait": derived.lead_wait, "pin": active_pin,
        "receipt_by": task.receipt.as_ref().map(|r| r.by),
        "item_events": item_events(task),
        "open_work": open_work_summary(task, all, sessions, &collapsed),
    });
    // Beside the macro: it takes no more fields.
    card["waits_for"] = json!(derived.waits_for);
    card["lines"] = json!(task.lines);
    card["notes"] = json!(task.notes);
    card["accept"] = json!(task.accept);
    // Task numbers are used again: the plan of a project names a task by its number and this time.
    card["created"] = json!(task.created);
    card["result"] = json!(claimed_result(task, sessions));
    let not_now_opt = road_state.map(|set| set.contains(&crate::ledger::road::card_key(task)));
    let live = |sid: &str| {
        !matches!(
            worker_state_of(sessions, sid),
            crate::ledger::WorkerState::Completed
                | crate::ledger::WorkerState::Stopped
                | crate::ledger::WorkerState::Failed
        )
    };
    let can_ready = crate::ledger::task_can_ready(task, rule, not_now_opt, &live);
    let lead = |from: Option<&str>| {
        let Some(from) = from else { return Ok(()) };
        let key = crate::ledger::lead_key(home, &task.place, rule.coordinator.clone());
        if sessions.iter().any(|s| {
            s.id == from
                && !s.remote_worker
                && s.machine.is_none()
                && !s.agent_ended
                && s.state == SessionState::Running
                && (key.as_deref() == Some(from) || key.is_some() && key == s.teammate)
        }) {
            Ok(())
        } else {
            Err("the coordinator changed".into())
        }
    };
    let ready_now =
        crate::ledger::task_takeable_now(home, task, all, rule, not_now_opt, &live, &lead)
            .is_ok_and(|role| role.is_some());
    card["newest_fact"] = json!(newest_fact(task, sessions));
    card["ready"] = json!(task.ready);
    card["ready_now"] = json!(ready_now);
    card["not_now"] = json!(not_now_opt == Some(true));
    card["can_ready"] = json!(can_ready);
    card
}

fn item_workers_and_attachments(
    task: &Task,
    sessions: &[Session],
    seen: &BTreeMap<String, u64>,
    collapsed: &[crate::ledger::Worker],
) -> (Vec<Value>, Vec<Value>) {
    let workers_json = collapsed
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
    let attachments = collapsed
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
    (workers_json, attachments)
}

struct ItemDisplay<'a> {
    note: &'a str,
    text: &'a str,
    group: &'a str,
    reference: String,
    history: Vec<Change>,
    last_moved_at: u64,
}

fn item_display_fields<'a>(
    task: &'a Task,
    legacy_manual: Option<&'a persistence::Manual>,
    meta: Option<&'a persistence::ItemBoardMeta>,
) -> ItemDisplay<'a> {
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
    let mut history: Vec<Change> = legacy_manual.map(|m| m.history.clone()).unwrap_or_default();
    if let Some(m) = meta {
        history.extend(m.history.iter().cloned());
    }
    let last_moved_at = meta
        .map(|m| m.last_moved_at)
        .filter(|&t| t > 0)
        .or_else(|| legacy_manual.map(|m| m.last_moved_at))
        .unwrap_or(task.updated);
    let text = if !note.trim().is_empty() {
        note
    } else {
        task.title.as_str()
    };
    ItemDisplay {
        note,
        text,
        group,
        reference,
        history,
        last_moved_at,
    }
}

fn manual_item_status(task: &Task, derived: &Derived) -> &'static str {
    if task.closed.is_some() {
        "done"
    } else if task.ask.is_some() || derived.status == "needs_you" {
        "needs_you"
    } else if task.wait.is_some() || derived.status == "waiting" {
        "waiting"
    } else {
        "planned"
    }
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

/// The links as the ledger keeps them. It learns the state of a pull request when the link is made and at the close, so
/// one of an open task also gets `now`: what the live look saw last, absent when it does not know.
fn links_now(task: &Task) -> Value {
    let mut links = json!(task.links);
    for (link, wire) in task
        .links
        .iter()
        .zip(links.as_array_mut().into_iter().flatten())
    {
        if let Link::Pr { repo, number, .. } = link
            && task.closed.is_none()
            && let Some(now) = crate::pr_live::pull_now(repo, *number)
        {
            wire["now"] = json!(now);
        }
    }
    links
}

fn first_ref_link(links: &[Link]) -> Option<String> {
    links.iter().find_map(|l| match l {
        Link::File { path } => Some(path.display().to_string()),
        Link::Url { url } => Some(url.clone()),
        Link::Pr { .. } => None,
    })
}

/// Resolves a stored session or actor id to a readable name (seat name, live session label, seat role,
/// or fixed actor). Returns `None` for an unknown raw session id so cards never print raw ids.
fn actor_name(task: &Task, sessions: &[Session], id: &str) -> Option<String> {
    if let Some(seat) = task.seats.iter().rfind(|s| s.session == id) {
        if !seat.name.is_empty() {
            return Some(seat.name.clone());
        }
        if let Some(live) = sessions.iter().find(|s| s.id == id && !s.label.is_empty()) {
            return Some(live.label.clone());
        }
        if !seat.role.is_empty() {
            return Some(seat.role.clone());
        }
    }
    if let Some(live) = sessions.iter().find(|s| s.id == id && !s.label.is_empty()) {
        return Some(live.label.clone());
    }
    match id {
        "user" | "owner" => Some("user".into()),
        "core" | "nunchiro" => Some("Nunchiro".into()),
        _ if id.starts_with("policy:") => Some("policy".into()),
        _ => None,
    }
}

/// What the worker says it reached. It stays a claim, also after the close; a receipt stands beside it.
fn claimed_result(task: &Task, sessions: &[Session]) -> Option<Value> {
    let s = task.signal.as_ref()?;
    Some(json!({
        "claimed": true, "outcome": s.outcome, "note": s.note, "at": s.at,
        "name": actor_name(task, sessions, &s.by),
    }))
}

/// The latest report, verdict, question, wait or close. A receipt has no time in the ledger.
fn newest_fact(task: &Task, sessions: &[Session]) -> Option<Value> {
    if let Some(c) = &task.closed {
        return Some(
            json!({"at": c.at, "kind": "closed", "name": null, "text": format!("closed ({})", c.how)}),
        );
    }
    let counts = |e: &Value| {
        let kind = e["kind"].as_str();
        matches!(kind, Some("signal" | "verdict" | "ask" | "wait"))
    };
    let e = item_events(task).into_iter().rfind(counts)?;
    let name = if e["kind"] == "verdict" {
        e["actor"]
            .as_str()
            .filter(|n| !n.is_empty())
            .map(String::from)
    } else {
        e["actor"]
            .as_str()
            .and_then(|by| actor_name(task, sessions, by))
    };
    Some(json!({"at": e["at"], "kind": e["kind"], "name": name, "text": e["text"]}))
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
    for ev in &task.history {
        events.push(json!({
            "at": ev.at, "kind": ev.kind, "actor": "nunchiro", "text": ev.note,
        }));
    }
    events.sort_by_key(|e| e["at"].as_u64().unwrap_or(0));
    events
}

fn worker_state_label(state: crate::ledger::WorkerState) -> &'static str {
    use crate::ledger::WorkerState::*;
    match state {
        Working => "working",
        Completed => "completed",
        Failed => "failed",
        Stopped => "stopped",
        Unknown => "unknown",
        Missing => "missing",
    }
}

fn open_work_summary(
    task: &Task,
    all: &[Task],
    sessions: &[Session],
    collapsed: &[crate::ledger::Worker],
) -> Vec<String> {
    if task.closed.is_some() {
        return vec![];
    }
    let open_children = all
        .iter()
        .filter(|c| c.closed.is_none() && c.parent.as_deref() == Some(task.id.as_str()))
        .map(|c| c.id.clone())
        .collect();
    let facts = crate::ledger::close::Facts {
        workers: collapsed.to_vec(),
        open_children,
        ignore_unmerged: true,
        ..Default::default()
    };
    crate::ledger::close::open_work(task, &facts)
        .iter()
        .map(|item| match item {
            crate::ledger::OpenWork::Worker { root, state } => {
                let who = actor_name(task, sessions, root).unwrap_or_else(|| "worker".into());
                format!("{who} ({})", worker_state_label(*state))
            }
            other => crate::ledger::close::blocker_summary(other),
        })
        .collect()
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
    let from_id = resolve_column(task, &disk.columns, &derived).0.id.clone();
    let target_done = disk
        .columns
        .iter()
        .find(|c| c.id == to_column)
        .map(is_done)
        .ok_or("board column not found")?;
    let now = crate::queue::now_ms();

    let is_code = task.is_code_item();
    if is_code && actor != "owner" {
        return refuse_code_item_move(home, disk, id, actor, from_id, to_column, now);
    }

    let undo = item_undo_snapshot(disk, task);
    apply_move_to_ledger(
        &ledger,
        disk,
        &tasks,
        sessions,
        merging,
        id,
        to_column,
        is_code,
        target_done,
        &derived,
        now,
    )?;
    if !is_code && let Some(manual) = disk.manual.iter_mut().find(|m| m.id == id) {
        let before = manual.clone();
        manual.column = to_column.to_string();
        super::commit(manual, before, actor)?;
    }
    finish_item_move(disk, id, actor, from_id, to_column, undo, now);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_move_to_ledger(
    ledger: &Ledger,
    disk: &persistence::Disk,
    tasks: &[Task],
    sessions: &[Session],
    merging: &[String],
    id: &str,
    to_column: &str,
    is_code: bool,
    target_done: bool,
    derived: &Derived,
    now: u64,
) -> Result<(), String> {
    ledger.change_task_with_wakes(id, |t, _| {
        if is_code {
            if target_done {
                t.closed = Some(Closed {
                    at: now,
                    how: "done".into(),
                    open_work: crate::ledger::close::unverified_done(t, ledger, |sid| {
                        worker_state_of(sessions, sid)
                    }),
                });
                t.pin = None;
            } else {
                let mut d = derived.clone();
                if t.closed.is_some() {
                    t.closed = None;
                    if let Some(m) = &mut t.merge {
                        m.reopened = true;
                    }
                    d = derive_code(t, tasks, sessions, &disk.seen, merging);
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
                open_work: crate::ledger::close::unverified_done(t, ledger, |sid| {
                    worker_state_of(sessions, sid)
                }),
            });
        }
        t.updated = now.max(t.updated);
        Ok(true)
    })?;
    Ok(())
}

/// Closes a Work Item via `board_done`, optionally storing a receipt; agents cannot close code
/// items (refused with `CODE_ITEM_MOVE_REFUSED`), while owner close always succeeds with Undo.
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
    let is_code = task.is_code_item();
    if is_code && actor != "owner" {
        return refuse_code_item_move(home, disk, id, actor, from_id, &done_col, now);
    }

    let undo = item_undo_snapshot(disk, task);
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
            open_work: crate::ledger::close::unverified_done(t, &ledger, |sid| {
                worker_state_of(sessions, sid)
            }),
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
    finish_item_move(disk, id, actor, from_id, &done_col, undo, now);
    Ok(())
}

fn item_undo_snapshot(disk: &persistence::Disk, task: &Task) -> persistence::ItemUndo {
    let prev_moved = disk
        .item_meta
        .get(&task.id)
        .map_or(task.updated, |m| m.last_moved_at);
    persistence::ItemUndo {
        column: task.column.clone(),
        pin: task.pin.clone(),
        closed: task.closed.clone(),
        last_moved_at: prev_moved,
    }
}

fn finish_item_move(
    disk: &mut persistence::Disk,
    id: &str,
    actor: &str,
    from_id: String,
    to_column: &str,
    undo: persistence::ItemUndo,
    now: u64,
) {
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
}

fn refuse_code_item_move(
    home: &Path,
    disk: &mut persistence::Disk,
    id: &str,
    actor: &str,
    from_id: String,
    to_column: &str,
    now: u64,
) -> Result<(), String> {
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
    let _ = disk.save_refusal(home);
    Err(
        "cannot move a code item: its column is derived from live state; use task settle, task wait, or task done"
            .into(),
    )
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
        let reopened = t.closed.is_some() && undo.closed.is_none();
        t.column = undo.column.clone();
        t.pin = undo.pin.clone();
        t.closed = undo.closed.clone();
        if reopened && let Some(m) = &mut t.merge {
            m.reopened = true;
        }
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
    crate::ledger::together(home, || {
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
    })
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
