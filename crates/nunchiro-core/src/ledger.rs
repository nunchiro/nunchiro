//! Ticket 990 slice g: the job ledger (concept approved by the owner on 2026-11-16 night,
//! docs/design/leader-room/concept-report-1116.html). A task is an outcome with acceptance conditions that uses zero
//! or more worktrees. A lead (an agent) only decides; this record is the core's, so a lead's new conversation and a
//! core restart read the same tasks, seats, direct corrections and review.
//!
//! One file, `<home>/ledger.json`, for every place (a project root, or the Home folder). What can be read from
//! somewhere else is not stored here: whether a seat lives (the registry), an open question (the room's log), and
//! whether a review still holds (the worktree's revision now, compared at each read).
use crate::store;
pub mod package;
use package::Packages;
use std::path::{Path, PathBuf};
// Ticket 1162: the request side and the staffing moved out; each child says its own in one `//!` line.
pub(crate) mod after;
mod archive;
pub mod breaker;
mod card; // the words on a card: goal, now, next and the notes
mod checkout; // which branch a project's checkout is on, and whether it is the default one
pub mod close;
mod coordinate;
mod routing;
pub use routing::{StaffingReceipt, WriterFact};
mod defaults;
pub mod goal;
mod item;
pub mod item_ops;
pub(crate) mod lessons; // the lessons that wait for the user, in `notes.json`
pub mod links;
mod next;
mod next_ops;
pub(crate) use next::{NextFacts, NextHost, seat_head, task_can_ready, task_takeable_now};
pub mod observe;
mod ops;
pub(crate) mod record;
pub mod redact;
mod remotes; // what a project's git remotes mean for the no-card route into main
mod results;
pub(crate) mod resume;
pub mod review;
pub(crate) mod road;
pub(crate) mod round;
mod staff; // a place's defaults and their serde helpers
pub use defaults::SAFETY_LIMIT;
mod view;
pub(crate) mod work;
mod writers; // one writer per task and the hidden safety limit
pub(crate) use ops::Ask as TaskAsk; // an unanswered-request refusal builds its ask as a lead's CLI call
pub(crate) use ops::*;
use staff::known_account;
use writers::inherit_worktree_evidence;
pub use writers::{CheckoutKey, checkout_conflicts, checkout_key};
pub(crate) use writers::{
    check_checkout_conflict, checkout_key_within, is_checkout_timeout, one_writer,
    open_worktree_keys, open_worktree_keys_within, refusal_due, under_limit, writer_refusal,
};
mod lines;
use after::check_after;
pub(crate) use after::not_started;
pub use after::{AFTER_MAX, blockers, waiters};
pub use card::{CardLines, CardText};
pub use close::{
    Facts as CloseFacts, OpenWork, UnmergedWorktree, blocker_summary, format_owner_confirm,
    format_refusal, next_command, note_prs_reopened, open_work,
};
pub use item::{
    Advance, Ask, AutoRisk, Blocker, BriefBy, BriefDelivery, Closed, Custody, CustodyHolder,
    Handed, ItemEvent, ItemReceipt, Lesson, Link, MergeOk, Ordered, OwedWake, Pin, Place, PrSeen,
    ProtectedSeen, Ready, ReceiptBy, Review, SIGNAL_NOTE_MAX, STALL_QUIET, STALL_SAME, Seat,
    Signal, SignalOutcome, Stall, Stalled, Task, Told, View, WAIT_NOTE_MAX, Wait, WaitOn, Watch,
};
use item::{Stored, TakeState};
pub(crate) use item_ops::{
    DeriveFacts, LEAD_WAIT, Reviewer, answer_item_ask, derive_item_status, enrich_views,
    item_answer,
};
pub use item_ops::{
    ItemParams, may_verdict, parse_link, parse_outcome, parse_ref_link, parse_wait_on,
};
pub use lines::lines;
pub use links::{LINKS_MAX, MAX_FOLLOWS_HOPS, Worker, WorkerState, workers};
use observe::open_non_manual_count;
pub use observe::{ITEMS_FEATURE, ManualItemSync, ObservedSession, items_enabled};
pub use redact::{REDACTED, redact_secrets};
pub(crate) use results::Ran;
pub use review::{
    BUILTIN_REVIEW_MD, compose_review_brief, load_review_instructions, review_level_floor,
};
use staff::reviewer_kind_prefer_other;
pub use staff::seat_up;
pub(crate) use staff::{StaffFor, project_pin, seat_args, staff_args, staff_plan};
pub use view::{DigestRow, FailedRun, SeatNow, view};
pub(crate) use view::{digest, lead_key, live_project_leader, views, working_now};

const FILE_MAX: u64 = 4 << 20;
const OPEN_MAX: usize = 200;
/// Closed tasks kept, newest first out.
const CLOSED_KEPT: usize = 200;
const TITLE_MAX: usize = 200;
const ACCEPT_MAX: usize = 8;
const LINE_MAX: usize = 300;
/// A reviewer's note says what to change; it keeps its lines.
const NOTE_MAX: usize = 4000;
/// What the user told a task's seats directly: the newest are kept.
const TOLD_KEPT: usize = 50;
pub(crate) const SEATS_KEPT: usize = 40;
/// Maximum pending durable owed wakes kept in `ledger.json` (oldest dropped on overflow).
pub const OWED_MAX: usize = 256;
/// The same words to the same seat inside this window are one correction (the prompt paths can each report a send).
const TOLD_TWICE_MS: u64 = 5_000;

/// A change reads, edits and writes the whole file: one at a time, in this process (one core per home).
static CHANGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Numbers {
    count: u64,
    all: u64,
    of: std::collections::BTreeMap<(PathBuf, String), u64>,
}
static NUMBERS: std::sync::Mutex<Numbers> = std::sync::Mutex::new(Numbers {
    count: 0,
    all: 0,
    of: std::collections::BTreeMap::new(),
});

pub struct Ledger {
    file: PathBuf,
}

/// In-memory snapshot of `ledger.json` parsed once per snapshot or refresh pass.
#[derive(Default)]
pub struct LedgerSnapshot {
    tasks: Vec<Task>,
    places: std::collections::BTreeMap<PathBuf, Place>,
}

impl LedgerSnapshot {
    pub fn of_seat(&self, session: &str) -> Option<&Task> {
        self.tasks
            .iter()
            .find(|t| t.closed.is_none() && t.seats.iter().any(|s| s.session == session))
    }

    pub fn seats_read_only(&self, prior: &[String]) -> bool {
        let held: Vec<&Seat> = self
            .tasks
            .iter()
            .flat_map(|t| &t.seats)
            .filter(|s| prior.contains(&s.session))
            .collect();
        !held.is_empty() && held.iter().all(|s| !s.writes)
    }

    pub fn place(&self, place: &Path) -> Place {
        self.places.get(place).cloned().unwrap_or_default()
    }
}

fn trimmed_opt(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

fn normalized_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // The ledger is read by every session of the place: a secret typed into a title or a review note is masked, as in notes.
    String::from_utf8_lossy(&crate::logs::mask(flat.as_bytes())).into_owned()
}

fn task_text(title: &str, accept: &[String]) -> Result<(String, Vec<String>), String> {
    let title = normalized_line(title);
    if title.chars().count() > TITLE_MAX {
        return Err(format!("a task title takes at most {TITLE_MAX} characters"));
    }
    if accept.len() > ACCEPT_MAX {
        return Err(format!(
            "a task takes at most {ACCEPT_MAX} acceptance conditions"
        ));
    }
    let accept: Vec<String> = accept
        .iter()
        .map(|a| normalized_line(a))
        .filter(|a| !a.is_empty())
        .collect();
    if accept.iter().any(|a| a.chars().count() > LINE_MAX) {
        return Err(format!(
            "each acceptance condition takes at most {LINE_MAX} characters"
        ));
    }
    Ok((title, accept))
}

fn line(text: &str, max: usize) -> String {
    normalized_line(text).chars().take(max).collect()
}

/// A review note: masked as `line`, its lines kept (each trimmed at the end), at most `NOTE_MAX` chars.
fn note(text: &str) -> String {
    let mask = |s: &str| String::from_utf8_lossy(&crate::logs::mask(s.as_bytes())).into_owned();
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let lines: Vec<&str> = text.trim().lines().map(str::trim_end).collect();
    let kept = mask(&lines.join("\n"));
    // Trap: mask reads a value on its key's line only, so "password:\n<secret>" passes it with the break kept. The
    // one-line copy is masked as before; when it masks more, it is stored and the breaks go.
    let joined = mask(&flat(text));
    let note = if flat(&kept) == joined { kept } else { joined };
    note.chars().take(NOTE_MAX).collect()
}

impl Ledger {
    pub fn open(home: &Path) -> Self {
        Self {
            file: home.join("ledger.json"),
        }
    }

    pub fn load_snapshot(&self) -> LedgerSnapshot {
        match self.read() {
            Ok(stored) => LedgerSnapshot {
                tasks: stored.tasks,
                places: stored.places,
            },
            Err(_) => LedgerSnapshot::default(),
        }
    }

    fn read(&self) -> Result<Stored, String> {
        let bytes = match store::open_regular(&self.file)
            .and_then(|file| store::read_capped(file, FILE_MAX))
        {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Stored {
                    pruned: None,
                    version: 1,
                    next: 1,
                    tasks: vec![],
                    pending_heads: Default::default(),
                    places: Default::default(),
                    hosted: Default::default(),
                    owed: vec![],
                    take_state: Default::default(),
                    classic_migrated: true,
                    defaults_v3_migrated: true,
                });
            }
            Err(e) => return Err(format!("ledger.json: {e}")),
        };
        let mut stored: Stored =
            serde_json::from_slice(&bytes).map_err(|e| format!("ledger.json: {e}"))?;
        if stored.version != 1 && !(stored.version == 2 && !stored.take_state.is_empty()) {
            return Err(format!(
                "ledger.json has version {}, this build reads 1 or 2 with assignment receipts",
                stored.version
            ));
        }
        Self::migrate_departures(&mut stored);
        if !stored.classic_migrated || !stored.defaults_v3_migrated {
            // SF-5 / Phase 3 (O2-11): before the Phase 3 default flip, a place was stored only once
            // the owner changed one of its rules; a place with default rules lived only in its tasks and hosted
            // marks. Each is seeded with `way: "team"` and `seats: "ask"` once, and the next write keeps it.
            let seen = stored.tasks.iter().map(|t| &t.place).chain(&stored.hosted);
            for place in seen.cloned().collect::<Vec<_>>() {
                stored.places.entry(place).or_insert_with(|| Place {
                    way: "team".into(),
                    seats: "ask".into(),
                    ..Place::default()
                });
            }
            stored.classic_migrated = true;
            stored.defaults_v3_migrated = true;
        }
        Ok(stored)
    }

    fn migrate_departures(stored: &mut Stored) {
        for task in &mut stored.tasks {
            if task.closed.as_ref().is_some_and(|c| c.how == "dropped") {
                task.departure = None;
            } else if let Some(heads) = stored.pending_heads.remove(&task.id) {
                for (path, tip) in heads {
                    close::mark(task, &path, Some(tip));
                }
            }
        }
    }

    /// Q6 upgrade migration: removes retired budget cap fields (`run_budget`, `day_budget`, `day`, `direction.budget`)
    /// and clears `direction.stopped` when a running goal was halted solely by a budget cap (not past its stop time).
    /// Returns the number of cap-stopped goals cleared; never resumes sessions or re-runs schedules.
    pub fn retire_budget_caps(&self, now_ms: u64) -> Result<usize, String> {
        let _one = CHANGE
            .lock()
            .map_err(|_| "ledger unavailable".to_string())?;
        let bytes = match store::open_regular(&self.file)
            .and_then(|file| store::read_capped(file, FILE_MAX))
        {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(format!("ledger.json: {e}")),
        };
        let mut raw: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("ledger.json: {e}"))?;
        if raw.get("version").and_then(|v| v.as_u64()) != Some(1) {
            return Ok(0);
        }
        let (mut changed, mut cleared) = (false, 0usize);
        if let Some(places) = raw.get_mut("places").and_then(|v| v.as_object_mut()) {
            for place in places.values_mut().filter_map(|v| v.as_object_mut()) {
                for key in ["run_budget", "day_budget", "day"] {
                    changed |= place.remove(key).is_some();
                }
                let Some(dir) = place.get_mut("direction").and_then(|v| v.as_object_mut()) else {
                    continue;
                };
                let Some(budget) = dir.remove("budget") else {
                    continue;
                };
                changed = true;
                let halted = budget.get("halted").and_then(|v| v.as_bool()) == Some(true);
                let running = dir.get("started").and_then(|v| v.as_u64()).is_some()
                    && dir.get("ended").is_none_or(|v| v.is_null());
                let past_stop = dir
                    .get("stop_at")
                    .and_then(|v| v.as_u64())
                    .is_some_and(|t| now_ms >= t);
                if halted && running && !past_stop && dir.remove("stopped").is_some() {
                    cleared += 1;
                }
            }
        }
        if changed {
            self.ensure_pre_m2_backup()?;
            let mut stored: Stored =
                serde_json::from_value(raw).map_err(|e| format!("ledger.json: {e}"))?;
            Self::migrate_departures(&mut stored);
            let out = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
            store::write_capped(&self.file, &out, FILE_MAX)?;
        }
        Ok(cleared)
    }

    /// Ticket 1040 (Locate): the place moved; its tasks, its place record and the worktrees under it follow.
    pub(crate) fn locate(&self, from: &Path, to: &Path) -> Result<(), String> {
        self.change(|stored| {
            let mut changed = false;
            let mut go = |p: &mut PathBuf| {
                if let Some(next) = crate::tree::moved_path(p, from, to) {
                    (*p, changed) = (next, true);
                }
            };
            for task in &mut stored.tasks {
                go(&mut task.place);
                task.worktrees.iter_mut().for_each(&mut go);
                if let Some(path) = task.ready.as_mut().and_then(|r| r.worktree.as_mut()) {
                    go(path);
                }
                let seats = task.seats.iter_mut();
                seats.filter_map(|s| s.worktree.as_mut()).for_each(&mut go);
            }
            if let Some(place) = stored.places.remove(from) {
                stored.places.insert(to.into(), place);
                changed = true;
            }
            Ok(((), changed))
        })
    }

    /// One-time atomic copy of an existing `ledger.json` to `ledger.json.pre-m2` before the first
    /// write, so a rollback can recover the pre-M2 file intact (§5.3). Never overwrites an existing
    /// `.pre-m2` backup.
    fn ensure_pre_m2_backup(&self) -> Result<(), String> {
        let backup = pre_m2_backup_path(&self.file);
        if backup.symlink_metadata().is_ok() {
            return Ok(());
        }
        let existing = match store::open_regular(&self.file)
            .and_then(|file| store::read_capped(file, FILE_MAX))
        {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("ledger.json backup read: {e}")),
        };
        store::write_capped(&backup, &existing, FILE_MAX)
    }

    /// Runs `mutate` under an already-held `CHANGE` lock, persists when `changed` is true, and
    /// appends any dropped lesson task ids into `dropped` for post-unlock cleanup.
    fn persist_locked<M, T>(
        &self,
        dropped: &mut Vec<String>,
        mutate: impl FnOnce(&mut Stored) -> Result<(M, bool), String>,
        project: impl FnOnce(&Stored, M) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut stored = self.read()?;
        let mut written = Ok(());
        let home = self.file.parent().unwrap_or(Path::new(""));
        let before: std::collections::HashMap<String, Task> = stored
            .tasks
            .iter()
            .map(|t| (t.id.clone(), t.clone()))
            .collect();
        let stood = standings(&stored);
        let (meta, changed) = mutate(&mut stored)?;
        if changed {
            dropped.extend(lessons::dropped(&before, &stored.tasks));
            // A request that named its Lead before the change still brings its task to the present one.
            for t in stored.tasks.iter_mut() {
                if let Some(handed) = stored.places.get(&t.place).and_then(|p| p.handed.as_ref())
                    && before.get(&t.id).is_none_or(|b| b.lead != t.lead)
                    && t.lead.as_ref().is_some_and(|l| handed.from.contains(l))
                    && handed.to.is_some()
                {
                    t.lead.clone_from(&handed.to);
                }
            }
            finalize_tasks(&before, &mut stored.tasks);
            let counted = results::mark(&before, &mut stored.tasks);
            cap_owed(&mut stored.owed);
            // The oldest closed tasks go first; an open task is never dropped.
            // Non-code board manual items are excluded so they never evict closed code-task history.
            let closed = stored
                .tasks
                .iter()
                .filter(|t| t.closed.is_some() && !t.is_board_manual())
                .count();
            let mut over = closed.saturating_sub(CLOSED_KEPT);
            let reopened = |t: &Task| {
                t.closed.is_none() && before.get(&t.id).is_some_and(|b| b.closed.is_some())
            };
            let mut untrimmed =
                (over > 0 || stored.pruned.is_some() || stored.tasks.iter().any(reopened))
                    .then(|| stored.tasks.clone());
            let dependencies: std::collections::HashSet<_> = stored
                .tasks
                .iter()
                .filter(|t| t.closed.is_none())
                .flat_map(|t| t.after.iter().cloned())
                .collect();
            stored.tasks.retain(|t| {
                let drop = over > 0
                    && t.departure.is_none()
                    && t.closed.is_some()
                    && !t.is_board_manual()
                    && !dependencies.contains(&t.id);
                over -= drop as usize;
                !drop
            });
            // ORCH-2 Phase 2 / Phase 3: the markers go with the first place, task or hosted mark (SF-5: a task's
            // place is a place too), so an empty file stays as it was written and no file this build wrote is
            // migrated again.
            let has_places =
                !stored.places.is_empty() || !stored.tasks.is_empty() || !stored.hosted.is_empty();
            stored.classic_migrated = has_places;
            stored.defaults_v3_migrated = has_places;
            // A v1 writer drops unknown fields. While any session can replay a take,
            // make that writer refuse the file before it can forget the request.
            stored.version = if stored.take_state.is_empty() { 1 } else { 2 };
            // Never a file its own reader refuses: closed tasks go, oldest first (board-manual first), until it fits.
            let mut bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
            while bytes.len() as u64 > FILE_MAX {
                untrimmed.get_or_insert_with(|| stored.tasks.clone());
                if card::make_room(&mut stored.tasks) {
                    bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
                    continue;
                }
                // Never one that an open task waits for, or whose mark says that its work left the folder.
                let gone = |t: &Task| {
                    t.departure.is_none() && t.closed.is_some() && !dependencies.contains(&t.id)
                };
                let Some(at) = stored
                    .tasks
                    .iter()
                    .position(|t| gone(t) && t.is_board_manual())
                    .or_else(|| stored.tasks.iter().position(gone))
                else {
                    return Err("the ledger is full: close or drop tasks first".into());
                };
                stored.tasks.remove(at);
                bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
            }
            self.ensure_pre_m2_backup()?;
            if let Some(mut tasks) = untrimmed
                && let Err(why) = archive::save(home, &mut tasks, &mut stored, reopened)
            {
                stored.tasks = tasks;
                bytes = archive::untrimmed(&stored, why)?;
            }
            written = store::write_capped(&self.file, &bytes, FILE_MAX);
            crate::machines::roads::touch(); // also after an error: it can come after the rename
            if written.is_ok() {
                results::add(home, counted);
            }
            let now = standings(&stored);
            let moved = |of: &&String| stood.get(*of) != now.get(*of);
            self.raise(stood.keys().chain(now.keys()).filter(moved).cloned());
        }
        written.and_then(|()| project(&stored, meta))
    }

    pub(crate) fn checkout_base(&self, place: &Path) -> Option<String> {
        round::in_checkout(place).then(|| head_of(place)).flatten()
    }

    /// Holds `CHANGE` across a compound operation (such as converting a road idea into a task)
    /// and cleans up dropped lessons only after releasing `CHANGE`.
    pub(crate) fn hold_locked<T>(
        &self,
        f: impl FnOnce(&mut LedgerLock<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let guard = CHANGE
            .lock()
            .map_err(|_| "ledger unavailable".to_string())?;
        let mut lock = LedgerLock {
            ledger: self,
            _guard: guard,
            dropped: vec![],
        };
        let out = f(&mut lock);
        let dropped = std::mem::take(&mut lock.dropped);
        drop(lock); // the notes lock is never taken under this one
        let home = self.file.parent().unwrap_or(Path::new(""));
        // Also after an error: it can come after the rename, and this reads what the file really holds.
        lessons::drop_tasks(home, &dropped);
        out
    }

    /// Reads, runs `mutate`, finalizes modified/added tasks (pre-write secret redaction, monotonic
    /// `seq` bump, `OWED_MAX` cap) and persists atomically when `changed` is true, then computes
    /// the return value via `project` against the finalized `Stored` state so callers never
    /// observe stale `seq` or unredacted text.
    fn change_then<M, T>(
        &self,
        mutate: impl FnOnce(&mut Stored) -> Result<(M, bool), String>,
        project: impl FnOnce(&Stored, M) -> Result<T, String>,
    ) -> Result<T, String> {
        self.hold_locked(|lock| lock.commit(mutate, project))
    }
}

pub(crate) struct LedgerLock<'a> {
    ledger: &'a Ledger,
    _guard: std::sync::MutexGuard<'static, ()>,
    dropped: Vec<String>,
}

impl LedgerLock<'_> {
    pub(in crate::ledger) fn read(&self) -> Result<Stored, String> {
        self.ledger.read()
    }

    fn commit<M, T>(
        &mut self,
        mutate: impl FnOnce(&mut Stored) -> Result<(M, bool), String>,
        project: impl FnOnce(&Stored, M) -> Result<T, String>,
    ) -> Result<T, String> {
        self.ledger
            .persist_locked(&mut self.dropped, mutate, project)
    }
}

impl Ledger {
    /// Reads, runs `f`, and writes when `f` says something changed.
    /// Do not clone a mutated `Task` into the return value inside `f` (redaction and `seq`
    /// bumping run after `f`); use `change_then` when returning a `Task`.
    fn change<T>(
        &self,
        f: impl FnOnce(&mut Stored) -> Result<(T, bool), String>,
    ) -> Result<T, String> {
        self.change_then(f, |_, out| Ok(out))
    }

    /// Applies item mutations and owed wakes in one atomic `ledger.json` write (K10).
    /// `project` runs after pre-write secret redaction, monotonic `seq` bumping, `OWED_MAX`
    /// capping, and persistence so callers never observe stale `seq` or unredacted text.
    pub fn change_with_wakes<T>(
        &self,
        mutate: impl FnOnce(&mut Vec<Task>, &mut Vec<OwedWake>) -> Result<bool, String>,
        project: impl FnOnce(&[Task], &[OwedWake]) -> T,
    ) -> Result<T, String> {
        self.change_then(
            |stored| {
                let before_owed = stored.owed.clone();
                let changed = mutate(&mut stored.tasks, &mut stored.owed)?;
                Ok(((), changed || stored.owed != before_owed))
            },
            |stored, ()| Ok(project(&stored.tasks, &stored.owed)),
        )
    }

    /// Atomically mutates task `id` alongside optional owed wakes (K10) and returns the
    /// finalized persisted `Task` (with secrets redacted and `seq` bumped).
    pub fn change_task_with_wakes(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut Task, &mut Vec<OwedWake>) -> Result<bool, String>,
    ) -> Result<Task, String> {
        self.change_then(
            |stored| {
                let before_owed = stored.owed.clone();
                let task = stored
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == id)
                    .ok_or_else(|| format!("no task {id}"))?;
                let changed = mutate(task, &mut stored.owed)?;
                Ok(((), changed || stored.owed != before_owed))
            },
            |stored, ()| task_by_id(stored, id),
        )
    }

    /// Step 1 of the K9 close guard (§3.5): captures `seq`, PR links, and place `proof` rule under the ledger lock.
    pub(crate) fn read_close_snapshot(&self, id: &str) -> Result<close::CloseSnapshot, String> {
        let _one = CHANGE
            .lock()
            .map_err(|_| "ledger unavailable".to_string())?;
        let stored = self.read()?;
        let task = stored
            .tasks
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| format!("no task {id}"))?;
        let (place_proof, place_judge) = close::place_rules(&stored, &task.place);
        Ok(close::CloseSnapshot {
            seq: task.seq,
            settled: false,
            pr_links: close::pr_targets(&task.links),
            rules: stored.places.get(&task.place).cloned().unwrap_or_default(),
            task,
            place_proof,
            place_judge,
        })
    }

    /// Step 3 of the K9 close guard (§3.5): re-validates `seq`/PR links, runs `open_work` and proof
    /// check, and commits the close + owed wakes atomically under the ledger lock.
    pub(crate) fn commit_close_guarded(
        &self,
        snap: &close::CloseSnapshot,
        req: &close::CloseRequest<'_>,
        facts: close::CloseStep2Facts,
    ) -> Result<(Task, Vec<OpenWork>), String> {
        self.change(|stored| {
            let (closed, blockers, changed) =
                close::apply_close_step3(stored, &self.file, snap, req, &facts)?;
            // An otherwise unused automatic task can be pruned on drop. Retain the
            // closed row while it holds review evidence for a future attachment.
            if changed
                && req.how == "dropped"
                && closed.auto
                && has_review_evidence(&closed)
                && !stored.tasks.iter().any(|t| t.id == closed.id)
            {
                stored.pruned = None;
                stored.tasks.push(closed.clone());
            }
            Ok(((closed, blockers), changed))
        })
    }

    /// Reads currently pending durable owed wakes without draining them.
    pub fn owed_wakes(&self) -> Result<Vec<OwedWake>, String> {
        Ok(self.read()?.owed)
    }

    /// Atomically enqueues one durable owed wake (idempotent by `wake.id`), dropping the oldest
    /// wake if pending wakes exceed `OWED_MAX`.
    pub fn enqueue_owed(&self, wake: OwedWake) -> Result<bool, String> {
        self.change(|stored| {
            if stored.owed.iter().any(|w| w.id == wake.id) {
                return Ok((false, false));
            }
            stored.owed.push(wake);
            cap_owed(&mut stored.owed);
            Ok((true, true))
        })
    }

    /// Atomically drains and returns all pending durable owed wakes in FIFO order.
    pub fn drain_owed(&self) -> Result<Vec<OwedWake>, String> {
        self.change(|stored| {
            if stored.owed.is_empty() {
                return Ok((vec![], false));
            }
            let drained = std::mem::take(&mut stored.owed);
            Ok((drained, true))
        })
    }

    /// Atomically removes only the owed wakes matching `ids` (leaving undelivered wakes durable).
    pub fn drain_owed_by_ids(&self, ids: &[String]) -> Result<Vec<OwedWake>, String> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        self.change(|stored| {
            let (drained, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut stored.owed)
                .into_iter()
                .partition(|w| ids.iter().any(|id| id == &w.id));
            stored.owed = kept;
            let changed = !drained.is_empty();
            Ok((drained, changed))
        })
    }

    pub fn list(&self) -> Result<Vec<Task>, String> {
        Ok(self.read()?.tasks)
    }

    /// What this place decided; the defaults until the user changes one.
    pub fn place(&self, place: &Path) -> Place {
        self.try_place(place).unwrap_or_default()
    }
    /// Fail-closed place lookup (returns Err if ledger.json is unreadable/corrupt).
    pub fn try_place(&self, place: &Path) -> Result<Place, String> {
        Ok(self.read()?.places.get(place).cloned().unwrap_or_default())
    }

    /// The user's choice for a place: its way of working and/or what its seats may do without asking.
    pub fn set_place(
        &self,
        place: &Path,
        way: Option<&str>,
        seats: Option<&str>,
        auto: Option<bool>,
    ) -> Result<Place, String> {
        let way = way.map(review::stored_way).transpose()?;
        // ORCH-2 decision 1 (Phase 3): `auto` is the default for new places; existing places keep their stored value.
        if seats.is_some_and(|s| !["ask", "edits", "auto"].contains(&s)) {
            return Err(
                "seats ask before each edit (ask), edit without asking (edits) or run in auto mode (auto)".into(),
            );
        }
        self.set_rule(place, |p| {
            if let Some(way) = way {
                p.way = way.into();
            }
            if let Some(seats) = seats {
                p.seats = seats.into();
            }
            if let Some(auto) = auto {
                p.auto = auto;
            }
            Ok(())
        })
    }

    /// The user's "Ask me before merging task work" for a place.
    pub fn set_ask_merge(&self, place: &Path, on: bool) -> Result<Place, String> {
        self.set_rule(place, |p| {
            p.ask_merge = on;
            Ok(())
        })
    }

    /// Ticket 1120: the account the seats of a place start on; `None` is the lead's own. The caller checks the label.
    pub fn set_account(&self, place: &Path, account: Option<String>) -> Result<Place, String> {
        self.change(|s| {
            let p = s.places.entry(place.to_path_buf()).or_default();
            p.account = account;
            Ok((p.clone(), true))
        })
    }

    /// Returns the task and whether this call created it. Worktree discovery matches by title.
    pub fn make(
        &self,
        place: &Path,
        lead: Option<&str>,
        title: &str,
        accept: &[String],
        auto: bool,
        now: u64,
    ) -> Result<(Task, bool), String> {
        self.make_item(place, lead, title, accept, auto, None, now)
    }

    /// Atomically checks `request_id` (idempotent per place), validates `parent` and `after`, creates
    /// the task (or reuses the matching open title), and stamps additive M2 fields in ONE ledger write.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make_item(
        &self,
        place: &Path,
        lead: Option<&str>,
        title: &str,
        accept: &[String],
        auto: bool,
        item: Option<NewItem<'_>>,
        now: u64,
    ) -> Result<(Task, bool), String> {
        let checkout_base = round::in_checkout(place).then(|| head_of(place)).flatten();
        let item = item.unwrap_or_default();
        let req_id = trimmed_opt(item.request_id);
        let parent = trimmed_opt(item.parent);
        let ref_link = item.ref_link;
        let after = item.after;
        let (title, accept) = task_text(title, accept)?;
        let pen = item.words.map_or(Ok(None), card::Said::hold)?;
        self.change_then(
            |s| {
                if let Some(rid) = req_id
                    && let Some(existing) = s
                        .tasks
                        .iter()
                        .find(|t| t.place == place && t.request_id.as_deref() == Some(rid))
                {
                    card::check_replay(&pen, existing)?;
                    return Ok(((existing.id.clone(), false), false));
                }
                if title.is_empty() {
                    return Err("a task needs its outcome in one line".into());
                }
                if let Some(pid) = parent
                    && !s
                        .tasks
                        .iter()
                        .any(|t| t.id == pid && t.place == place && t.closed.is_none())
                {
                    return Err(format!("no open parent task {pid} in this place"));
                }
                let after_ids = if after.is_empty() {
                    vec![]
                } else {
                    check_after(&s.tasks, None, place, after)?
                };
                let lower = title.to_lowercase();
                if req_id.is_none()
                    && let Some(index) = s.tasks.iter().position(|t| {
                        t.closed.is_none()
                            && t.place == place
                            && t.title.to_lowercase() == lower
                            && (auto
                                || (t.request_id.is_none()
                                    && (t.after == after_ids
                                        || t.auto && (after_ids.is_empty() || t.after.is_empty()))
                                    && (t.accept == accept || t.auto && t.accept.is_empty())
                                    && t.parent.as_deref() == parent
                                    && ref_link.as_ref().is_none_or(|link| t.links.contains(link))))
                    })
                {
                    let promote = s.tasks[index].auto && !auto;
                    if promote && !after_ids.is_empty() {
                        check_after(&s.tasks, Some(&s.tasks[index].id), place, &after_ids)?;
                    }
                    let above = work::of(&s.tasks, s.tasks[index].parent.as_deref());
                    let t = &mut s.tasks[index];
                    let changed = item.work.again(t, above.as_ref())? || promote;
                    if promote {
                        t.auto = false;
                        t.accept = accept;
                        if t.after.is_empty() && !after_ids.is_empty() {
                            t.after = after_ids;
                            t.ordered = Some(Ordered::new(item.orderer, now));
                        }
                        t.updated = now;
                        card::write_lines(&pen, t)?;
                    }
                    return Ok(((t.id.clone(), false), changed));
                }
                if open_non_manual_count(&s.tasks) >= OPEN_MAX {
                    return Err(format!("the ledger holds at most {OPEN_MAX} open tasks"));
                }
                let id = format!("t{}", s.next);
                let mut task = build_new_task(
                    id.clone(),
                    place,
                    lead,
                    title,
                    accept,
                    auto,
                    parent,
                    req_id,
                    ref_link,
                    after_ids,
                    item.orderer,
                    now,
                )?;
                task.work = item.work.for_new(work::of(&s.tasks, parent).as_ref())?;
                task.checkout_base = checkout_base;
                self.stamp_skills(&mut task);
                card::write_lines(&pen, &mut task)?;
                s.next += 1;
                s.tasks.push(task);
                Ok(((id, true), true))
            },
            |s, (id, created)| Ok((task_by_id(s, &id)?, created)),
        )
    }

    fn stamp_skills(&self, task: &mut Task) {
        if task.skills.is_empty()
            && let Some(home) = self.file.parent()
        {
            task.skills = crate::team::skills::active_stamps(home);
        }
    }

    /// Sets what open task `id` waits for (`check_after`); `by` is who, kept on the task. Empty clears it.
    pub fn set_after(
        &self,
        id: &str,
        after: &[String],
        by: &str,
        now: u64,
    ) -> Result<Task, String> {
        self.change_then(
            |s| {
                let t = s
                    .tasks
                    .iter()
                    .find(|t| t.id == id && t.closed.is_none())
                    .ok_or_else(|| format!("no open task {id}"))?;
                let ids = check_after(&s.tasks, Some(id), &t.place, after)?;
                let t = s.tasks.iter_mut().find(|t| t.id == id).ok_or("task lost")?;
                if t.after == ids {
                    return Ok(((), false));
                }
                t.after = ids;
                t.ordered = Some(Ordered::new(by, now));
                t.updated = now;
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
    }

    /// Marks, on each open task of `waiters`, that its lead was told `blocker` closed. The ones marked now.
    pub(crate) fn mark_released(
        &self,
        blocker: &str,
        waiters: &[String],
    ) -> Result<Vec<String>, String> {
        self.change(|s| {
            let mut now = vec![];
            // An Undo may have opened it again since the caller read it.
            if !s.tasks.iter().any(|t| t.id == blocker && after::tells(t)) {
                return Ok((now, false));
            }
            for t in s.tasks.iter_mut().filter(|t| {
                t.closed.is_none()
                    && waiters.contains(&t.id)
                    && !t.released.iter().any(|r| r == blocker)
            }) {
                t.released.push(blocker.into());
                // Only the ids it still names matter: the rest go, so the list stays as short as `after`.
                t.released.retain(|r| t.after.contains(r));
                now.push(t.id.clone());
            }
            let changed = !now.is_empty();
            Ok((now, changed))
        })
    }

    /// The open task that uses the worktree at `path`.
    pub fn of_worktree(&self, path: &Path) -> Option<Task> {
        let tasks = self.list().ok()?;
        tasks
            .into_iter()
            .find(|t| t.closed.is_none() && t.worktrees.iter().any(|w| w == path))
    }

    /// The open task this session is a seat of.
    pub fn of_seat(&self, session: &str) -> Option<Task> {
        self.standing(session).ok()?
    }
    pub(crate) fn standing(&self, session: &str) -> Result<Option<Task>, String> {
        let on = |t: &Task| t.closed.is_none() && t.seats.iter().any(|s| s.session == session);
        Ok(self.read()?.tasks.into_iter().find(on))
    }
    /// Whether `id` exists in the ledger of `project` (open or closed).
    pub(crate) fn has_in_project(&self, id: &str, project: &Path) -> Result<bool, String> {
        let tasks = self.list()?;
        Ok(tasks.iter().any(|t| t.id == id && t.place == project))
    }
    /// The open task of `project` this session sits on, only when it sits on exactly one.
    pub(crate) fn only_open_seat(
        &self,
        session: &str,
        project: &Path,
    ) -> Result<Option<String>, String> {
        let mut open = self
            .read()?
            .tasks
            .into_iter()
            .filter(|t| {
                t.closed.is_none()
                    && t.place == project
                    && t.seats.iter().any(|s| s.session == session)
            })
            .map(|t| t.id);
        let first = open.next();
        Ok(if open.next().is_some() { None } else { first })
    }

    pub(crate) fn hold_still<T>(&self, f: impl FnOnce() -> T) -> Result<T, String> {
        let _one = CHANGE
            .lock()
            .map_err(|_| "ledger unavailable".to_string())?;
        Ok(f())
    }

    /// Rises after a change of a session's task or a place's Lead: read it before them.
    pub(crate) fn number(&self, of: &str) -> u64 {
        let numbers = NUMBERS.lock().unwrap_or_else(|e| e.into_inner());
        let mine = numbers.of.get(&(self.file.clone(), of.into()));
        numbers.all.max(mine.copied().unwrap_or(0))
    }
    /// No `number` is higher before the next change.
    pub(crate) fn newest_number() -> u64 {
        NUMBERS.lock().unwrap_or_else(|e| e.into_inner()).count
    }
    pub(crate) fn raise(&self, moved: impl IntoIterator<Item = String>) {
        let mut numbers = NUMBERS.lock().unwrap_or_else(|e| e.into_inner());
        for of in moved {
            numbers.count += 1;
            let next = numbers.count;
            numbers.of.insert((self.file.clone(), of), next);
        }
    }
    pub(crate) fn raise_all() {
        let mut numbers = NUMBERS.lock().unwrap_or_else(|e| e.into_inner());
        numbers.count += 1;
        numbers.all = numbers.count;
    }

    /// A lead's worktree joined its team: it goes to the open task of the same name, or to a task made for it.
    pub fn worktree_made(
        &self,
        place: &Path,
        lead: &str,
        path: &Path,
        name: &str,
        now: u64,
    ) -> Result<Task, String> {
        if let Some(task) = self.of_worktree(path) {
            return Ok(task);
        }
        let (task, _) = self.make(place, Some(lead), name, &[], true, now)?;
        self.attach(&task.id, path, now)
    }

    /// Moves the worktree to this task, with the seats that sit in it. An unnamed task left with nothing is deleted.
    pub fn attach(&self, id: &str, path: &Path, now: u64) -> Result<Task, String> {
        let proof = close::departure(self, path, None);
        self.change_then(
            |s| {
                let to = s
                    .tasks
                    .iter()
                    .position(|t| t.id == id && t.closed.is_none())
                    .ok_or_else(|| format!("no open task {id}"))?;
                if s.tasks[to].worktrees.iter().any(|w| w == path) {
                    return Ok(((), false));
                }
                let mut target = s.tasks[to].clone();
                inherit_worktree_evidence(&mut target, &s.tasks, path, now);
                for t in s.tasks.iter_mut().filter(|t| close::mergeable(t)) {
                    if t.worktrees.iter().any(|w| w == path) {
                        t.worktrees.retain(|w| w != path);
                        close::depart(t, path, proof.as_ref());
                        if t.closed.is_some() {
                            continue;
                        }
                        let (moved, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut t.seats)
                            .into_iter()
                            .partition(|s| s.worktree.as_deref() == Some(path));
                        t.seats = kept;
                        let sessions: Vec<&str> =
                            moved.iter().map(|s| s.session.as_str()).collect();
                        let (went, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut t.told)
                            .into_iter()
                            .partition(|n| sessions.contains(&n.session.as_str()));
                        t.told = stay;
                        target.told.extend(went);
                        target.seats.extend(moved);
                        t.review = None; // it was bound to the worktree that left
                        t.updated = now;
                    }
                }
                target.worktrees.push(path.into());
                target.review = None; // a review never covers a worktree it did not see
                target.updated = now;
                s.tasks[to] = target;
                drop_unused(&mut s.tasks, Some(id), now);
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
    }

    /// The worktree's folder went. `merged`: nothing of it is left outside the project. The task closes with its
    /// last worktree when all its work is in the project.
    /// Returns the task's id when this closed it.
    pub fn worktree_gone(
        &self,
        path: &Path,
        merged: Option<bool>,
        now: u64,
    ) -> Result<Option<String>, String> {
        self.worktree_gone_with_seats(path, merged, None, now, |_| false)
            .map(|mut ids| ids.pop())
    }

    pub(crate) fn worktree_gone_with_seats(
        &self,
        path: &Path,
        merged: Option<bool>,
        proof: Option<&close::Departure>,
        now: u64,
        ended: impl Fn(&str) -> bool,
    ) -> Result<Vec<String>, String> {
        self.change(|s| {
            // Look 1117 v14 N14-S3-2: a task closed before its folder went (merged, closed by `task list`) lists it no more.
            let mut changed = false;
            let mut landed = Vec::new();
            let parents: std::collections::HashSet<_> = s
                .tasks
                .iter()
                .filter(|t| t.closed.is_none())
                .filter_map(|t| t.parent.clone())
                .collect();
            for t in &mut s.tasks {
                changed |= t.hold_removed_worktree(path, now);
                let before = t.worktrees.len();
                t.worktrees.retain(|w| w != path);
                if t.worktrees.len() == before {
                    continue;
                }
                changed = true;
                if !close::mergeable(t) {
                    continue;
                }
                if proof.is_some() || merged != Some(true) {
                    close::depart(t, path, proof);
                }
                if t.closed.is_none() {
                    t.updated = now;
                }
                if !t.worktrees.is_empty() || t.departure.is_some() {
                    continue;
                }
                if t.closed.is_none() {
                    t.closed = Some(Closed {
                        at: now,
                        how: "merged".into(),
                        open_work: false,
                    });
                    self.stamp_skills(t);
                    landed.push(t.id.clone());
                } else if t.seats.iter().all(|seat| ended(&seat.session))
                    && !parents.contains(&t.id)
                    && close::open_work(t, &close::Facts::default()).is_empty()
                    && let Some(closed) = &mut t.closed
                {
                    closed.open_work = false;
                    t.updated = now;
                    landed.push(t.id.clone());
                }
            }
            Ok((landed, changed))
        })
    }

    /// The user took the worktree back from the lead: it is no task's any more.
    pub fn worktree_taken(&self, path: &Path, now: u64) -> Result<(), String> {
        let proof = close::departure(self, path, None);
        self.change(|s| {
            let mut changed = false;
            for t in s.tasks.iter_mut().filter(|t| close::mergeable(t)) {
                changed |= t.hold_removed_worktree(path, now);
                if t.worktrees.iter().any(|w| w == path) {
                    close::depart(t, path, proof.as_ref());
                    t.worktrees.retain(|w| w != path);
                    if t.closed.is_none() {
                        t.seats.retain(|s| s.worktree.as_deref() != Some(path));
                        t.review = None;
                    }
                    t.updated = now;
                    changed = true;
                }
            }
            drop_unused(&mut s.tasks, None, now);
            Ok(((), changed))
        })
    }

    /// One writer per task, in any of its worktrees: refused while a seat that writes lives on this worktree's task.
    pub fn writer_free(&self, path: &Path, live: impl Fn(&str) -> bool) -> Result<(), String> {
        let Some(task) = self.of_worktree(path) else {
            return Ok(());
        };
        let waits = blockers(&task, &self.list()?);
        if !waits.is_empty() {
            return Err(not_started(&task, &waits));
        }
        one_writer(&task, &live)
    }

    /// Records a seat on the task of its worktree. Nothing happens for a folder no task uses.
    pub fn seat(
        &self,
        path: &Path,
        session: &str,
        name: &str,
        now: u64,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<Option<Task>, String> {
        let Some(task) = self.of_worktree(path) else {
            return Ok(None);
        };
        self.seat_on(&task.id, session, name, Some(path), now, live)
            .map(Some)
    }

    /// Records a seat that writes on a named task (`worktree` absent: a task that uses none): a start with no launch to
    /// read is a writer, whatever its name (`t97`). A read-only seat is recorded by `seat_as`.
    pub fn seat_on(
        &self,
        id: &str,
        session: &str,
        name: &str,
        worktree: Option<&Path>,
        now: u64,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<Task, String> {
        self.seat_as(id, session, name, worktree, now, live, false, None)
    }

    /// Records a seat on a named task. Only its launch decides whether it writes (`read_only`,
    /// `caps::launched_read_only`): a name never makes a seat read-only nor dodges one writer per task (`t97`). The name
    /// gives its role's display name when it is a role of the user's that does as the launch does. `known`: the bot and
    /// model family the core knows the session as (`Sessions::seat_bot`).
    #[allow(clippy::too_many_arguments)]
    pub fn seat_as(
        &self,
        id: &str,
        session: &str,
        name: &str,
        worktree: Option<&Path>,
        now: u64,
        live: &dyn Fn(&str) -> bool,
        read_only: bool,
        known: Option<(Option<String>, String)>,
    ) -> Result<Task, String> {
        self.seat_with_write(id, session, name, worktree, now, live, !read_only, known)
    }

    /// Records a seat on a named task using the core-verified `writes` capability directly (never
    /// overridden by the seat's display name; §2.1).
    #[allow(clippy::too_many_arguments)]
    pub fn seat_with_write(
        &self,
        id: &str,
        session: &str,
        name: &str,
        worktree: Option<&Path>,
        now: u64,
        live: &dyn Fn(&str) -> bool,
        writes: bool,
        known: Option<(Option<String>, String)>,
    ) -> Result<Task, String> {
        let matched = crate::roles::role_of(self.file.parent().unwrap_or(Path::new("")), name)
            .filter(|r| r.writes == writes);
        let (role, verdict) = match matched {
            Some(r) => (
                r.name.to_lowercase(),
                if writes { None } else { Some(r.verdict) },
            ),
            None => (
                if writes { "builder" } else { "reader" }.into(),
                if writes { None } else { Some(false) },
            ),
        };
        self.seat_with_role_verdict(
            id, session, name, role, writes, verdict, worktree, now, live, known,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn seat_with_role(
        &self,
        id: &str,
        session: &str,
        name: &str,
        role: String,
        writes: bool,
        worktree: Option<&Path>,
        now: u64,
        live: &dyn Fn(&str) -> bool,
        known: Option<(Option<String>, String)>,
    ) -> Result<Task, String> {
        self.seat_with_role_verdict(
            id, session, name, role, writes, None, worktree, now, live, known,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn seat_with_role_verdict(
        &self,
        id: &str,
        session: &str,
        name: &str,
        role: String,
        writes: bool,
        verdict: Option<bool>,
        worktree: Option<&Path>,
        now: u64,
        live: &dyn Fn(&str) -> bool,
        known: Option<(Option<String>, String)>,
    ) -> Result<Task, String> {
        self.change_then(
            |s| {
                // A session sits on one open task; a closed task keeps its seats (its record: `team::track`).
                for t in s
                    .tasks
                    .iter_mut()
                    .filter(|t| t.closed.is_none() && t.id != id)
                {
                    t.seats.retain(|s| s.session != session);
                }
                let t = s
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == id && t.closed.is_none())
                    .ok_or_else(|| format!("no open task {id}"))?;
                if t.seats.iter().any(|s| s.session == session) {
                    return Ok(((), false));
                }
                if writes {
                    one_writer(t, live)?;
                }
                // Full: the oldest ended seat makes room. A running seat is never forgotten (its record is what keeps a
                // second writer out).
                if t.seats.len() >= SEATS_KEPT {
                    let Some(at) = t.seats.iter().position(|s| !live(&s.session)) else {
                        return Err(format!("task {id} already has {SEATS_KEPT} running seats"));
                    };
                    t.seats.remove(at);
                }
                t.seats.push(Seat {
                    session: session.into(),
                    name: name.into(),
                    role: role.clone(),
                    writes,
                    briefed: false,
                    worktree: worktree.map(Into::into),
                    at: now,
                    bot: known.as_ref().and_then(|k| k.0.clone()),
                    family: known.map(|k| k.1),
                    kind: None,
                    follows: None,
                    brief_delivery: None,
                    briefed_by: None,
                    keep_open: false,
                    caps: None,
                    route: None,
                    verdict: if writes { None } else { verdict },
                });
                t.ready = None;
                self.stamp_skills(t);
                if let Some(old) = t.staff_receipt.take()
                    && let Some(r) = t.staffing.iter_mut().find(|r| r.receipt == old)
                {
                    r.assigned = true;
                    r.session = Some(session.into());
                }
                t.updated = now;
                Ok(((), true))
            },
            |s, ()| task_by_id(s, id),
        )
    }

    /// The seat got its notes.
    pub fn briefed(&self, session: &str) -> Result<(), String> {
        self.change(|s| {
            let mut changed = false;
            for seat in s.tasks.iter_mut().flat_map(|t| t.seats.iter_mut()) {
                if seat.session == session && !seat.briefed {
                    seat.briefed = true;
                    changed = true;
                }
            }
            Ok(((), changed))
        })
    }

    /// A resumed run has a new session id: the seat follows it in place (recording `follows` on the seat).
    /// The resumed run `next` takes the seats of `prior`; a resume not launched read-only makes its seat a writer.
    pub fn reseat(&self, prior: &[String], next: &str, read_only: bool) -> Result<(), String> {
        if prior.is_empty()
            || self
                .list()?
                .iter()
                .all(|t| t.seats.iter().all(|s| !prior.contains(&s.session)))
        {
            return Ok(());
        }
        self.change(|s| {
            for t in s.tasks.iter_mut() {
                // The stopped writer goes on as `next`: an old replacement of it is over.
                let on = |s: &Seat| prior.contains(&s.session) && (s.writes || !read_only);
                if t.seats.iter().any(on) {
                    t.replacing.take_if(|old| prior.contains(&old.old));
                }
            }
            for seat in s.tasks.iter_mut().flat_map(|t| t.seats.iter_mut()) {
                if prior.contains(&seat.session) {
                    let old = std::mem::replace(&mut seat.session, next.into());
                    if old != next {
                        round::reset_route(seat);
                        seat.follows.get_or_insert(old);
                    }
                    seat.writes |= !read_only;
                    if seat.writes {
                        seat.verdict = None;
                    }
                }
            }
            for told in s.tasks.iter_mut().flat_map(|t| t.told.iter_mut()) {
                if prior.contains(&told.session) {
                    told.session = next.into();
                }
            }
            Ok(((), true))
        })
    }

    /// Atomically moves the failover seat lineage from `prior` to `next` (recording `follows: Some(old_seat_id)` so
    /// `links::workers` keeps one collapsed worker lineage), and when `reset_breaker` is true (failover to another
    /// account, §2.3), resets `task.watch.breaker` and `breaker_open`.
    pub fn reseat_failover(
        &self,
        prior: &[String],
        next: &str,
        read_only: bool,
        reset_breaker: bool,
        is_owner: bool,
        live: &dyn Fn(&str) -> bool,
    ) -> Result<bool, String> {
        if prior.is_empty()
            || self.list()?.iter().all(|t| {
                t.seats
                    .iter()
                    .all(|s| !prior.contains(&s.session) && s.session != next)
            })
        {
            return Ok(false);
        }
        let now = crate::queue::now_ms();
        self.change(|s| {
            let mut changed = false;
            let mut breaker_reset = false;
            for task in &mut s.tasks {
                let matched_next = task.seats.iter().any(|seat| seat.session == next);
                let prev = task
                    .seats
                    .iter()
                    .rev()
                    .find(|seat| prior.contains(&seat.session))
                    .cloned();
                if !matched_next && prev.is_none() {
                    continue;
                }
                if let Some(existing) = task.seats.iter_mut().find(|seat| seat.session == next) {
                    let mut seat_changed = false;
                    if let Some(p) = prev.as_ref().filter(|p| p.session != next) {
                        if existing.follows.as_deref() != Some(p.session.as_str()) {
                            existing.follows = Some(p.session.clone());
                            seat_changed = true;
                        }
                        let next_at = now.max(p.at.saturating_add(1));
                        if existing.at < next_at {
                            existing.at = next_at;
                            seat_changed = true;
                        }
                    }
                    if !read_only && !existing.writes {
                        existing.writes = true;
                        existing.verdict = None;
                        seat_changed = true;
                    }
                    if seat_changed {
                        task.updated = now;
                        task.bump_seq();
                        changed = true;
                    }
                } else if let Some(prev) = prev {
                    let mut moved = prev.clone();
                    moved.session = next.into();
                    round::reset_route(&mut moved);
                    moved.writes |= !read_only;
                    if moved.writes {
                        moved.verdict = None;
                    }
                    moved.follows = Some(prev.session.clone());
                    moved.at = now.max(prev.at.saturating_add(1));
                    if task.seats.len() >= SEATS_KEPT {
                        let Some(evict) = task
                            .seats
                            .iter()
                            .position(|seat| {
                                !live(&seat.session)
                                    && !prior.contains(&seat.session)
                                    && seat.session != next
                            })
                            .or_else(|| {
                                task.seats
                                    .iter()
                                    .position(|seat| !live(&seat.session) && seat.session != next)
                            })
                        else {
                            return Err(format!(
                                "task {} already has {} running seats",
                                task.id, SEATS_KEPT
                            ));
                        };
                        task.seats.remove(evict);
                    }
                    task.seats.push(moved);
                    task.updated = now;
                    task.bump_seq();
                    changed = true;
                }
                for told in &mut task.told {
                    if prior.contains(&told.session) {
                        told.session = next.into();
                        changed = true;
                    }
                }
                let root = breaker::seat_lineage_root(task, next);
                if reset_breaker && breaker::reset_by_failover(task, &root, is_owner)? {
                    changed = true;
                    breaker_reset = true;
                }
            }
            Ok((breaker_reset, changed))
        })
    }

    /// What the user said to a seat directly. The task is the seat's, or the one of the folder it works in. True when
    /// a task took it.
    pub fn told(
        &self,
        session: &str,
        cwd: &Path,
        name: &str,
        text: &str,
        now: u64,
    ) -> Result<bool, String> {
        let text = line(text, LINE_MAX);
        if text.is_empty() {
            return Ok(false);
        }
        let Some(task) = self.of_seat(session).or_else(|| self.of_worktree(cwd)) else {
            return Ok(false);
        };
        self.change(|s| {
            let Some(t) = s.tasks.iter_mut().find(|t| t.id == task.id) else {
                return Ok((false, false));
            };
            if t.told.iter().rev().any(|n| {
                n.session == session && n.text == text && now.saturating_sub(n.at) < TOLD_TWICE_MS
            }) {
                return Ok((true, false));
            }
            t.told.push(Told {
                at: now,
                session: session.into(),
                name: name.into(),
                text,
            });
            if t.told.len() > TOLD_KEPT {
                t.told.remove(0);
            }
            t.updated = now;
            Ok((true, true))
        })
    }

    /// Ticket 1095: keeps `text` as the brief of seat `session` of open task `id`. What the seat is sent: the package's
    /// block (in full) or the line that it is empty, then `text`, so `text` cannot pass for a package.
    pub fn brief(&self, id: &str, session: &str, text: &str, now: u64) -> Result<String, String> {
        let task = self
            .list()?
            .into_iter()
            .find(|t| t.id == id && t.closed.is_none())
            .ok_or_else(|| format!("no open task {id}"))?;
        let name = task
            .seats
            .iter()
            .find(|s| s.session == session)
            .map(|s| s.name.clone())
            .ok_or_else(|| format!("{session} is no seat of task {id}"))?;
        let home = self.file.parent().unwrap_or(Path::new(""));
        let ((), p) = Packages::open(home)
            .change(id, |p| package::keep_brief(p, session, &name, text, now))?;
        Ok(package::prompt(&p, text))
    }

    /// One-time cleanup of stale legacy `advance.stalled` markers left in pre-M2 ledgers.
    pub(crate) fn clear_legacy_stalled(&self, id: &str) -> Result<(), String> {
        self.change(|s| {
            match s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.closed.is_none() && !t.advance.stalled.is_empty())
            {
                Some(t) => {
                    t.advance.stalled.clear();
                    Ok(((), true))
                }
                None => Ok(((), false)),
            }
        })
    }
}

/// Stored facts required before asking git whether `t`'s approved work landed in its project.
pub(super) fn merge_revision(t: &Task) -> Option<&str> {
    let yes = t.merge.as_ref()?;
    if t.closed.is_some()
        || t.departure.is_some()
        || yes.reopened
        || t.worktrees.is_empty()
        || !t.review.as_ref().is_some_and(|r| r.pass)
        || yes.revision.contains('+')
    {
        return None;
    }
    Some(yes.revision.as_str())
}

/// The task's work is in its place: the user said yes to exactly these committed files, and the branch that the place
/// is on holds every worktree's commit. That is the branch of the yes; without one stored, only a default branch
/// by its name counts, because any session can make another branch at that commit.
/// Reads git; call it with no lock held.
fn in_project(t: &Task) -> bool {
    let Some(revision) = merge_revision(t) else {
        return false;
    };
    if revision_of(t).as_deref() != Some(revision) {
        return false;
    }
    // The commit is the tip of the named branch, not HEAD: a checkout in between cannot mix two branches.
    let Some(branch) = checkout::current_branch(&t.place) else {
        return false;
    };
    let Some(tip) = checkout::branch_tip(&t.place, &branch) else {
        return false;
    };
    let counts = match t.merge.as_ref().and_then(|m| m.into.as_deref()) {
        Some(into) => branch == into,
        None => checkout::default_by_name(&t.place, &branch),
    };
    let wait = std::time::Duration::from_secs(10);
    counts
        && revision.split(' ').all(|commit| {
            crate::process::git_read(&t.place, &["merge-base", commit, &tip], wait)
                .ok()
                .and_then(|out| String::from_utf8(out).ok())
                .is_some_and(|base| base.trim() == commit)
        })
}

/// An automatic task left with nothing (no worktree, seat, word or review) goes, but `keep`; one an open task waits for
/// closes as dropped instead, so its waiters ask rather than start as if it had landed.
fn drop_unused(tasks: &mut Vec<Task>, keep: Option<&str>, now: u64) {
    let unused = |t: &Task| {
        Some(t.id.as_str()) != keep
            && t.departure.is_none()
            && t.auto
            && t.closed.is_none()
            && !has_review_evidence(t)
            && empty(t)
    };
    let waited: Vec<String> = tasks
        .iter()
        .filter(|t| {
            unused(t)
                && tasks
                    .iter()
                    .any(|w| w.closed.is_none() && w.after.contains(&t.id))
        })
        .map(|t| t.id.clone())
        .collect();
    for t in tasks.iter_mut().filter(|t| waited.contains(&t.id)) {
        t.closed = Some(Closed {
            at: now,
            how: "dropped".into(),
            open_work: false,
        });
        t.updated = now;
    }
    tasks.retain(|t| !unused(t));
}

fn has_review_evidence(t: &Task) -> bool {
    t.protected_seen.is_some() || t.proof_lines.is_some() || !t.auto_risk.is_empty()
}

fn empty(t: &Task) -> bool {
    t.worktrees.is_empty()
        && t.seats.is_empty()
        && t.told.is_empty()
        && t.review.is_none()
        && card::blank(t)
}

/// The most a folder's uncommitted files may hold for a review to bind to them.
const DIRTY_MAX: u64 = 256 << 20;

/// What a folder holds now, as one word: its commit, and a digest of every uncommitted change to a tracked file (the
/// file's whole content). Untracked files are left out (seen with real agents: a lane's BRIEF.md, REPORT.md and a
/// test run's `__pycache__` made every review stale and every merge ask refused): they are in no merge, and one
/// that is committed later moves the commit. Two reads are equal only when no tracked file changed between them. `None`: not readable (the folder is gone or
/// not git, the listing was cut, a file cannot be read, or the uncommitted files are over `DIRTY_MAX`): then no
/// review binds and none holds.
pub fn revision(dir: &Path) -> Option<String> {
    use sha2::Digest;
    use std::os::unix::ffi::OsStrExt;
    let wait = std::time::Duration::from_secs(10);
    let head = crate::process::git_read(dir, &["rev-parse", "HEAD"], wait).ok()?;
    let head = String::from_utf8(head).ok()?.trim().to_string();
    // `git_read` refuses a listing that reached its cap, so a cut one is never hashed as if whole.
    let status = crate::process::git_read(
        dir,
        // No rename detection: every entry is then "XY path", with no second, bare name that could read as an entry.
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=no",
            "--no-renames",
        ],
        wait,
    )
    .ok()?;
    if status.is_empty() {
        return Some(head);
    }
    // Porcelain paths start at the repository root even for a place in a subdirectory.
    let root = crate::process::git_read(dir, &["rev-parse", "--show-toplevel"], wait).ok()?;
    let root = Path::new(std::ffi::OsStr::from_bytes(root.strip_suffix(b"\n")?));
    if !root.is_absolute() {
        return None;
    }
    let mut h = sha2::Sha256::new();
    h.update(&status);
    let mut left = DIRTY_MAX;
    for entry in status.split(|b| *b == 0) {
        let Some(path) = entry.get(3..).filter(|_| entry.get(2) == Some(&b' ')) else {
            continue;
        };
        // Git lists paths inside the folder; one that is not (absolute, or with `..`) is not read: no revision.
        let inside = Path::new(std::ffi::OsStr::from_bytes(path));
        if !inside
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return None;
        }
        let path = root.join(inside);
        let Ok(meta) = path.symlink_metadata() else {
            continue; // deleted: the listing says so
        };
        if meta.file_type().is_symlink() {
            h.update(std::fs::read_link(&path).ok()?.as_os_str().as_bytes());
        } else if meta.is_file() {
            // Judged on the open file (a link or a device put there after the listing is refused), and counted as it
            // is read: a file that grows meanwhile ends the read at the cap instead of running on.
            let mut file = store::open_regular(&path).ok()?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                match std::io::Read::read(&mut file, &mut buf).ok()? {
                    0 => break,
                    n => {
                        left = left.checked_sub(n as u64)?;
                        h.update(&buf[..n]);
                    }
                }
            }
        }
        h.update([0]);
    }
    let digest = h.finalize();
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    Some(format!("{head}+{hex}"))
}

/// The revision of a whole task: each worktree's, in order. Empty for a task that uses none. `None` when one cannot be
/// read.
pub fn revision_of(task: &Task) -> Option<String> {
    task.worktrees
        .iter()
        .map(|w| revision(w))
        .collect::<Option<Vec<_>>>()
        .map(|all| all.join(" "))
}

/// Additive M2 fields for atomic task creation (`task new --parent --ref --request --after`).
#[derive(Default)]
pub(crate) struct NewItem<'a> {
    pub parent: Option<&'a str>,
    pub ref_link: Option<Link>,
    pub request_id: Option<&'a str>,
    pub after: &'a [String],
    pub orderer: &'a str,
    pub work: work::Named<'a>,
    pub words: Option<card::Said<'a>>,
}

#[allow(clippy::too_many_arguments)]
fn build_new_task(
    id: String,
    place: &Path,
    lead: Option<&str>,
    title: String,
    accept: Vec<String>,
    auto: bool,
    parent: Option<&str>,
    req_id: Option<&str>,
    ref_link: Option<Link>,
    after: Vec<String>,
    orderer: &str,
    now: u64,
) -> Result<Task, String> {
    let ordered = (!after.is_empty()).then(|| Ordered::new(orderer, now));
    let mut task = Task {
        id,
        place: place.into(),
        title,
        accept,
        lead: lead.map(Into::into),
        auto,
        worktrees: vec![],
        seats: vec![],
        told: vec![],
        review: None,
        departure: None,
        checkout_base: None,
        protected_seen: None,
        proof_lines: None,
        auto_risk: AutoRisk::default(),
        learned: vec![],
        merge: None,
        granted: vec![],
        granted_into: vec![],
        writer_facts: vec![],
        staffing: vec![],
        staff_receipt: None,
        closed: None,
        stall: None,
        advance: Advance::default(),
        after,
        ordered,
        released: vec![],
        created: now,
        updated: now,
        fixes: 0,
        fixers: vec![],
        kind: None,
        parent: parent.map(Into::into),
        links: vec![],
        signal: None,
        wait: None,
        ask: None,
        custody: Custody::default(),
        receipt: None,
        watch: Watch::default(),
        column: None,
        pin: None,
        seq: 0,
        idea_sync_seq: None,
        request_id: req_id.map(Into::into),
        history: vec![],
        ever_code: false,
        policy: vec![],
        replacing: None,
        skills: vec![],
        work: None,
        result: None,
        lines: CardLines::default(),
        notes: vec![],
        ready: None,
    };
    if let Some(link) = ref_link {
        let _ = task.add_link(link)?;
        task.seq = 0;
    }
    Ok(task)
}

fn finalize_tasks(before: &std::collections::HashMap<String, Task>, tasks: &mut [Task]) {
    for task in tasks {
        if task.closed.is_some() {
            task.ready = None;
        }
        match before.get(&task.id) {
            None => task.redact_text(),
            // A reservation alone changes no work item state. Keep the hand-off snapshot valid.
            Some(prev) if task != prev && routing::only_receipts(task, prev) => {}
            Some(prev) if task != prev => {
                routing::remember(task, prev);
                if task.review != prev.review
                    && !task.worktrees.is_empty()
                    && task.review.as_ref().is_some_and(|r| r.pass && !r.lead)
                {
                    task.protected_seen = None;
                    task.proof_lines = None;
                    task.auto_risk = AutoRisk::default();
                }
                if prev.is_code_item() && !task.is_code_item() {
                    task.ever_code = true;
                }
                task.redact_text();
                if task.seq == prev.seq {
                    task.bump_seq();
                }
            }
            Some(_) => {}
        }
    }
}

fn standings(
    stored: &Stored,
) -> std::collections::BTreeMap<String, (String, Option<CustodyHolder>)> {
    let leads = stored.places.iter().filter_map(|(place, rule)| {
        let lead = rule.coordinator.clone()?;
        Some((place.to_string_lossy().into_owned(), (lead, None)))
    });
    let mut all: std::collections::BTreeMap<_, _> = leads.collect();
    for task in stored.tasks.iter().filter(|t| t.closed.is_none()) {
        for seat in &task.seats {
            let on = || (task.id.clone(), Some(task.custody.holder));
            all.entry(seat.session.clone()).or_insert_with(on);
        }
    }
    all
}

fn cap_owed(owed: &mut Vec<OwedWake>) {
    if owed.len() > OWED_MAX {
        let excess = owed.len() - OWED_MAX;
        owed.drain(..excess);
    }
}

fn task_by_id(stored: &Stored, id: &str) -> Result<Task, String> {
    stored
        .tasks
        .iter()
        .find(|t| t.id == id)
        .cloned()
        .ok_or_else(|| "task lost".to_string())
}

fn pre_m2_backup_path(file: &Path) -> PathBuf {
    let mut os = file.as_os_str().to_os_string();
    os.push(".pre-m2");
    PathBuf::from(os)
}

#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod item_ops_tests;
#[cfg(test)]
mod item_reply_tests;
#[cfg(test)]
mod lessons_tests;
#[cfg(test)]
mod m2_tests;
#[cfg(test)]
mod next_tests;
#[cfg(test)]
mod no_mode_tests;
#[cfg(test)]
mod o2_08_r2_tests;
#[cfg(test)]
mod o2_08_tests;
#[cfg(test)]
mod observe_tests;
#[cfg(test)]
mod old_mode_tests;
#[cfg(test)]
mod package_tests;
#[cfg(test)]
mod results_tests;
#[cfg(test)]
mod resume_tests;
#[cfg(test)]
mod standing_tests;
#[cfg(test)]
mod task_archive_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod work_tests;
