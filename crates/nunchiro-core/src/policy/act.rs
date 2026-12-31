//! The six actions. Each goes through the request path a lead's CLI call takes (`ledger::item_ops::serve_item_op`,
//! `advance::in_core`), as `policy:<place>` with the place coordinator's authority (`run::who`, K3). Each act says what
//! it did in the place's room, as the coordinator would hear a lead's own step.
use super::run::{WriterView, who};
use super::*;
use crate::ledger::resume::{self, StopPoint};
use crate::ledger::{By, Task, TaskAsk};
use crate::sessions::{Sessions, launch_plan};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

type Registry = Mutex<Sessions>;

#[cfg(test)]
#[path = "act_tests.rs"]
mod act_tests;

/// How long `replace` waits for its stop's exit proof before it escalates (K8: silence never proves exit).
pub const STOP_PROOF_MS: u64 = 2 * 60_000;

/// What one action did.
enum Did {
    Done(String),
    /// Its precondition does not hold now: nothing was done, and the episode is spent.
    Skipped(String),
}

/// Runs one planned step; what it did, for the row's tally (`record`).
pub(crate) fn run_step(
    registry: &Registry,
    home: &Path,
    task: &Task,
    writer: Option<&WriterView>,
    rev: Option<&str>,
    step: &Step,
) -> Done {
    let (rule, result) = match step {
        Step::Limit { rule, reason, .. } => {
            raise(registry, task, reason);
            (rule, Ok(Did::Done("the owner decides".into())))
        }
        Step::Act { rule, .. } => (rule, act(registry, home, task, writer, rev, rule)),
    };
    let (line, done) = match result {
        Ok(Did::Done(what)) if matches!(step, Step::Act { .. }) => {
            (format!("{what}."), Done::Acted)
        }
        Ok(Did::Done(what)) => (format!("{what}."), Done::Skipped),
        Ok(Did::Skipped(why)) => (format!("skipped: {why}."), Done::Skipped),
        Err(e) => (format!("failed: {e}"), Done::Failed),
    };
    say(
        registry,
        home,
        task,
        &format!(
            "{} on task {}: {} {line}",
            identity(&task.place),
            task.id,
            rule.line()
        ),
    );
    done
}

/// MF-6: a row's action failed `ERR_TRIES` times in a row (a judge's at once): the row stops and the owner decides.
pub(crate) fn raise_failed(registry: &Registry, task: &Task, step: &Step) {
    let (Step::Act { rule, .. } | Step::Limit { rule, .. }) = step;
    raise(
        registry,
        task,
        &format!(
            "policy {} failed and stopped; the owner decides what happens next",
            rule.line()
        ),
    );
}

fn act(
    registry: &Registry,
    home: &Path,
    task: &Task,
    writer: Option<&WriterView>,
    rev: Option<&str>,
    rule: &Rule,
) -> Result<Did, String> {
    match rule.act {
        Action::Review => {
            use crate::ledger::{Ledger, changed, judge_of, review, revision_of};
            let ledger = Ledger::open(home);
            let rules = ledger.try_place(&task.place)?;
            if rules.way == "auto"
                && !task.worktrees.is_empty()
                && let Some(pin) = revision_of(task)
            {
                let diff = changed(task, Some(&pin));
                let judge = judge_of(&rules, &task.place);
                review::remember(&ledger, task, &rules, Some(&pin), &diff, judge.as_deref())?;
                if review::assess(task, &rules, Some(&pin), &diff, judge.as_deref(), || {
                    ledger.list().ok()
                }) == review::Need::Proof
                {
                    return item_op(registry, task, "prove", String::new()).map(Did::Done);
                }
            }
            review(registry, task, rev)
        }
        Action::Forward => forward(registry, task, writer, rev),
        Action::CloseSeat => close_seats(registry, task),
        Action::Replace => replace(registry, home, task, writer),
        Action::Failover => failover(registry, home, task, writer),
        Action::Judge => item_op(registry, task, "prove", String::new()).map(Did::Done),
    }
}

/// A task request as a lead's CLI call would send it, for `task`'s place.
fn ask_for(operation: &str, task: &Task, text: String) -> TaskAsk {
    TaskAsk {
        operation: operation.into(),
        id: Some(task.id.clone()),
        text,
        accept: vec![],
        project: Some(task.place.clone()),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}

fn lead_key(registry: &Registry, task: &Task) -> Option<String> {
    let sessions = registry.lock().ok()?;
    sessions
        .coordinator_key(&task.place)
        .or_else(|| task.lead.clone())
}

/// One item operation as `policy:<place>`.
fn item_op(
    registry: &Registry,
    task: &Task,
    operation: &str,
    text: String,
) -> Result<String, String> {
    let by = By::Policy(Box::new(who(&task.place, lead_key(registry, task))));
    let reply =
        crate::ledger::item_ops::serve_item_op(registry, by, ask_for(operation, task, text))?;
    Ok(match reply {
        crate::api::Reply::Started { session, .. } => format!("started {}", session.id),
        _ => format!("{operation} done"),
    })
}

/// The item reads `needs_you` with `reason`: an open ask, which raises the owner's Decision item. An ask already open
/// (an agent's question, or one raised before) already reads `needs_you` and is never replaced (SF-3).
fn raise(registry: &Registry, task: &Task, reason: &str) {
    let Ok(home) = registry.lock().map(|s| s.home().to_path_buf()) else {
        return;
    };
    let ledger = crate::ledger::Ledger::open(&home);
    let who = who(&task.place, lead_key(registry, task));
    let ask = ask_for("ask", task, reason.to_string());
    let now = crate::queue::now_ms();
    match crate::ledger::item_ops::store_ask(registry, &ledger, &who, &ask, true, now) {
        Ok(asked) => crate::events::tasks(&asked.place),
        Err(e) => eprintln!(
            "policy: task {}: needs_you not raised ({reason}): {e}",
            task.id
        ),
    }
}

/// Refuses each request that waited its place's time (`Sessions::unattended_denies`), and raises the item it held up.
/// Starts no git. One registry lock covers the mode, the look and the answer, so no card is refused twice.
pub(crate) fn refuse_due(registry: &Registry, home: &Path, now: u64) {
    use crate::liveness::shadow::{FEATURE, Mode, mode};
    let denied = {
        let Ok(mut sessions) = registry.lock() else {
            return;
        };
        if mode(sessions.feature::<String>(FEATURE).as_deref()) == Mode::Off {
            // Nothing is refused now, so a hook that waits without a window would wait on for nothing.
            sessions.queue.windowless.clear();
            return;
        }
        sessions.unattended_denies(now)
    };
    for (session, why) in denied {
        needs_you_for_session(registry, home, &session, why);
    }
}

/// U3: the item a denied session works on reads `needs_you`.
fn needs_you_for_session(registry: &Registry, home: &Path, session: &str, reason: &str) {
    if let Some(task) = crate::ledger::Ledger::open(home)
        .of_seat(session)
        .filter(|t| t.closed.is_none() && t.custody.holder != crate::ledger::CustodyHolder::Owner)
    {
        raise(registry, &task, reason);
    }
}

/// One line in the place's room to its coordinator, as a lead's own step would be heard.
fn say(registry: &Registry, home: &Path, task: &Task, line: &str) {
    eprintln!("policy: {line}");
    let Some(lead) = lead_key(registry, task) else {
        return;
    };
    let note = crate::room::advance_note(line, None);
    if let Err(e) = crate::room::Log::open(home, &task.place).team(&lead, line.to_string(), note) {
        eprintln!("policy: room line not written: {e}");
    }
}

/// True when a live verdict-capable reviewer seat has not yet recorded its verdict for a prior round.
/// Keys on recorded `Seat.verdict` (`counts_as_verdict`) so a live read-only Scout never blocks review.
pub(super) fn reviewer_active(task: &Task, live: impl Fn(&str) -> bool) -> bool {
    task.seats.iter().any(|s| {
        !s.writes
            && s.counts_as_verdict()
            && !task.review.as_ref().is_some_and(|r| r.by == s.session)
            && !task.fixers.iter().any(|id| id == &s.session)
            && live(&s.session)
    })
}

/// U5: `task review`, unless a verdict exists at this revision or an un-verdicted reviewer seat still runs.
fn review(registry: &Registry, task: &Task, rev: Option<&str>) -> Result<Did, String> {
    if task.watch.breaker_open {
        return Ok(Did::Skipped("start breaker is open".into()));
    }
    if rev.is_some_and(|r| {
        task.review
            .as_ref()
            .is_some_and(|v| v.revision == r && crate::ledger::round::valid(task, v))
    }) {
        return Ok(Did::Skipped("a verdict exists at this revision".into()));
    }
    let reviewing = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        reviewer_active(task, |id| sessions.seat_facts(id).live)
    };
    if reviewing {
        return Ok(Did::Skipped("a reviewer seat still runs".into()));
    }
    item_op(registry, task, "review", String::new()).map(Did::Done)
}

/// The verdict's note goes to the live writer.
fn forward(
    registry: &Registry,
    task: &Task,
    writer: Option<&WriterView>,
    rev: Option<&str>,
) -> Result<Did, String> {
    let Some(review) = task.review.as_ref().filter(|r| {
        !r.pass && Some(r.revision.as_str()) == rev && crate::ledger::round::valid(task, r)
    }) else {
        return Ok(Did::Skipped("no verdict changes at this revision".into()));
    };
    let Some(w) = writer.filter(|w| w.live) else {
        return Ok(Did::Skipped("the writer does not run".into()));
    };
    let note: String = review.note.chars().take(600).collect();
    let line = format!(
        "{} asked for changes on task {}: {}. Fix them and commit; a clean turn end asks for the next review.",
        review.name,
        task.id,
        fence::sanitize(&note)
    );
    registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .core_line(&w.session, line)?;
    Ok(Did::Done(format!("sent the findings to {}", w.name)))
}

/// T3: only seats that rest (`Settled ∧ Resting`): never a working one, never `--keep-open` (the seat's flag or the
/// session's grant), never a writer whose tree has changes or cannot be read (each live writer's own tree, read with
/// no lock held), never the coordinator, never the task's lead, never a seat whose children still run.
fn close_seats(registry: &Registry, task: &Task) -> Result<Did, String> {
    let writers: Vec<(String, PathBuf)> = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        task.seats
            .iter()
            .filter(|s| s.writes)
            .map(|s| (s.session.clone(), sessions.seat_facts(&s.session)))
            .filter(|(_, f)| f.live)
            .map(|(id, f)| (id, f.cwd))
            .collect()
    };
    let dirty: std::collections::BTreeSet<String> = writers
        .into_iter()
        .filter(|(_, cwd)| tree_dirty(cwd))
        .map(|(id, _)| id)
        .collect();
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let coordinator = sessions
        .coordinator_key(&task.place)
        .and_then(|k| sessions.legacy_role_seat(&k));
    let lead = task
        .lead
        .as_deref()
        .and_then(|l| sessions.legacy_role_seat(l));
    let mut closed = vec![];
    for seat in &task.seats {
        let f = sessions.seat_facts(&seat.session);
        let id = Some(seat.session.as_str());
        let now = SeatNow {
            resting: f.live && !f.working && !f.waits && sessions.seat_idle(&seat.session),
            keep_open: seat.keep_open || sessions.is_keep_open(&seat.session),
            dirty: dirty.contains(&seat.session),
            coordinator: coordinator.as_deref() == id
                || sessions.not_the_coordinator(&seat.session).is_err(),
            lead: lead.as_deref() == id,
            children: sessions.has_live_child(&seat.session),
            // Never auto-close a writer while the item is still open / worktree unmerged (T3 / UO2 / UO4).
            writer_open: seat.writes && task.closed.is_none(),
        };
        if !closable(&now) {
            continue;
        }
        if sessions.close(&seat.session, false, false).is_ok() {
            closed.push(seat.name.clone());
        }
    }
    Ok(match closed.is_empty() {
        true => Did::Skipped("no seat rests".into()),
        false => Did::Done(format!("closed {}", closed.join(", "))),
    })
}

/// What `close_seats` knows of one seat now.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SeatNow {
    pub resting: bool,
    pub keep_open: bool,
    pub dirty: bool,
    pub coordinator: bool,
    pub lead: bool,
    pub children: bool,
    pub writer_open: bool,
}

/// T3, pure: a seat closes only when it rests and nothing keeps it.
pub(crate) fn closable(s: &SeatNow) -> bool {
    s.resting
        && !s.keep_open
        && !s.dirty
        && !s.coordinator
        && !s.lead
        && !s.children
        && !s.writer_open
}

/// A writer's tree has tracked changes, or git did not say (fail closed, T3).
pub(crate) fn tree_dirty(cwd: &Path) -> bool {
    gate::tree_state_bounded(cwd, super::run::GIT_WAIT).is_none_or(|(dirty, _)| dirty)
}

/// Quota (§2.6, §4.2): pick the next permitted account from owner-only `Place.failover` (skipping the writer's
/// current exhausted account) and invoke the core failover path; if none is available, escalate to `needs_you`
/// without retrying in a loop (`Did::Skipped` spends the episode).
fn failover(
    registry: &Registry,
    _home: &Path,
    task: &Task,
    writer: Option<&WriterView>,
) -> Result<Did, String> {
    let Some(w) = writer.filter(|w| w.live) else {
        return Ok(Did::Skipped("the writer does not run".into()));
    };
    let kind = registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .session_of(&w.session)?
        .kind;
    if crate::accounts::agent_of(kind).is_none() {
        raise(
            registry,
            task,
            &format!(
                "{} reached its usage limit; account failover is not supported for this agent",
                w.name
            ),
        );
        return Ok(Did::Skipped(
            "account failover unsupported for this agent; raised for the owner".into(),
        ));
    };
    match crate::sessions::failover::run_policy(registry, &task.place, &w.session, "") {
        Ok(crate::api::Reply::Started { session, .. }) => Ok(Did::Done(format!(
            "failed over {} as {}",
            w.name, session.id
        ))),
        Ok(_) => Ok(Did::Done(format!("failed over {}", w.name))),
        Err(e) => Err(e),
    }
}

/// U6 step 1: `agent stop` of the stalled writer, its identity kept on the item for the proof (`Task.replacing`).
fn replace(
    registry: &Registry,
    home: &Path,
    task: &Task,
    writer: Option<&WriterView>,
) -> Result<Did, String> {
    if task.watch.breaker_open {
        return Ok(Did::Skipped("start breaker is open".into()));
    }
    let Some(w) = writer.filter(|w| w.live) else {
        return Ok(Did::Skipped("the writer does not run".into()));
    };
    let proc_id = {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let id = sessions.proc_id_of(&w.session);
        sessions.close(&w.session, false, false)?;
        id
    };
    let pending = PendingReplace {
        old: w.session.clone(),
        name: w.name.clone(),
        kind: w.kind,
        proc_id,
        at: crate::queue::now_ms(),
    };
    let stored = crate::ledger::Ledger::open(home).change_task_with_wakes(&task.id, |t, _| {
        t.replacing = Some(pending.clone());
        Ok(true)
    });
    if let Err(e) = stored {
        // K8: the writer is stopped and nothing would follow it up: the owner hears it now.
        raise(
            registry,
            task,
            &format!(
                "{} was stopped, but its replacement was not recorded ({e}): no replacement starts",
                w.name
            ),
        );
        return Err(e);
    }
    Ok(Did::Done(format!(
        "stopped {}; a replacement starts once its exit is proved",
        w.name
    )))
}

/// What U6 step 2 does with one pending replacement now.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FollowUp {
    /// Not proved yet, within `STOP_PROOF_MS`: wait.
    Wait,
    Start,
    Escalate(String),
    /// The owner holds the task (`task take`): no replacement starts on top of their work.
    Drop(String),
}

/// U6 step 2, pure: a proved `Destroyed` starts the replacement; no proof by `STOP_PROOF_MS` escalates (K8); an owner
/// who holds the task keeps it.
pub(super) fn follow_up(
    p: &PendingReplace,
    fate: crate::proc_id::Fate,
    owner_holds: bool,
    now: u64,
) -> FollowUp {
    if owner_holds {
        return FollowUp::Drop(format!(
            "the owner holds the task: no replacement of {} starts",
            p.name
        ));
    }
    match after_stop(fate) {
        AfterStop::StartFollows => FollowUp::Start,
        AfterStop::Escalate if now.saturating_sub(p.at) < STOP_PROOF_MS => FollowUp::Wait,
        AfterStop::Escalate => FollowUp::Escalate(format!(
            "{} was stopped but its exit is not proved (stop_unknown): no replacement started",
            p.name
        )),
    }
}

/// The stopped agent's fate: its session ended, its leader is gone (pid and birth), and its process group has no
/// live member (`holder::local::group_live`); anything the core cannot see is `Unknown` (K8).
fn stop_fate(registry: &Registry, p: &PendingReplace) -> crate::proc_id::Fate {
    let ended = registry.lock().is_ok_and(|s| !s.seat_facts(&p.old).live);
    match p.proc_id {
        Some(id) if ended => {
            let group = i32::try_from(id.pgid)
                .ok()
                .and_then(crate::holder::local::group_live);
            crate::proc_id::fate(&id, None, group, crate::proc_id::look(id.pid))
        }
        _ => crate::proc_id::Fate::Unknown,
    }
}

/// U6 step 2, each pass, over every item with a pending replacement (stored, so a restart keeps it).
pub(crate) fn replace_follow_ups(registry: &Registry, home: &Path, now: u64) {
    let ledger = crate::ledger::Ledger::open(home);
    let pending: Vec<Task> = ledger
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.replacing.is_some())
        .collect();
    for task in pending {
        let Some(p) = task.replacing.clone() else {
            continue;
        };
        let owner = task.custody.holder == crate::ledger::CustodyHolder::Owner;
        let step = match task.closed {
            Some(_) => FollowUp::Drop(String::new()),
            None => follow_up(&p, stop_fate(registry, &p), owner, now),
        };
        if matches!(step, FollowUp::Wait) {
            continue;
        }
        // Claimed before the start: a restart in between never starts a second writer (K4); a failure is raised.
        let claimed =
            ledger.change_task_with_wakes(&task.id, |t, _| Ok(t.replacing.take().is_some()));
        if let Err(e) = claimed {
            eprintln!("policy: task {}: replacement not claimed: {e}", task.id);
            continue;
        }
        let line = match step {
            FollowUp::Wait => continue,
            FollowUp::Drop(why) if why.is_empty() => continue,
            FollowUp::Drop(why) => why,
            FollowUp::Start => {
                if task.watch.breaker_open {
                    let why = crate::ledger::breaker::open_refusal(&task.id);
                    raise(registry, &task, &why);
                    why
                } else {
                    match start_follows(registry, home, &task, &p) {
                        Ok(id) => format!("{} replaced {} (follows it)", id, p.name),
                        Err(e) => {
                            if crate::ledger::breaker::is_breaker_launch_failure(&e) {
                                let _ = ledger.record_breaker_failure(&task.id, &p.old, None);
                            }
                            let why = format!("the replacement of {} did not start: {e}", p.name);
                            raise(registry, &task, &why);
                            why
                        }
                    }
                }
            }
            FollowUp::Escalate(why) => {
                raise(registry, &task, &why);
                why
            }
        };
        say(
            registry,
            home,
            &task,
            &format!("{} on task {}: {line}.", identity(&task.place), task.id),
        );
    }
}

/// The seat that leads `task` now: its lead's, else the one of the place's coordinator.
fn lead_of(sessions: &Sessions, task: &Task) -> Option<String> {
    let coordinator = || sessions.coordinator_key(&task.place);
    let lead = task
        .lead
        .as_deref()
        .and_then(|l| sessions.legacy_role_seat(l));
    lead.or_else(|| coordinator().and_then(|key| sessions.legacy_role_seat(&key)))
}

/// The replacement writer. It starts with the lead's or place coordinator's live session (`launch_as`, K3) or,
/// when neither runs, as the core's own seat, enforces plugin/pressure/K4/`one_writer`/`SAFETY_LIMIT`/owner-custody
/// gates right before starting, and records its seat with `follows` atomically (closing the process if the write fails).
fn start_follows(
    registry: &Registry,
    home: &Path,
    task: &Task,
    p: &PendingReplace,
) -> Result<String, String> {
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    let lead = lead_of(&*lock()?, task);
    let prev_seat = task.seats.iter().rfind(|s| s.session == p.old);
    let worktree = prev_seat
        .and_then(|s| s.worktree.clone())
        .or_else(|| task.worktrees.first().cloned());
    let writer_role = replacement_writer_role(home, prev_seat);
    let reply = crate::ledger::staff_plan(
        registry,
        home,
        task,
        &writer_role,
        worktree,
        None,
        None,
        None,
        p.kind.filter(|_| !launch_plan::waits(task)),
        crate::ledger::StaffFor::Request(lead.as_deref()),
    )?;
    let crate::api::Reply::Staff {
        folder,
        session: mut start,
        receipt,
        level,
        ..
    } = reply
    else {
        return Err("no seat to start".into());
    };
    crate::pressure::check_once(
        &start,
        crate::pressure::Who::Session,
        "replacement",
        &task.id,
    )?;
    crate::plugins::check_start(home, crate::plugins::Asker::Agent, &start)?;
    let launch = {
        let mut sessions = lock()?;
        let caller = lead.as_ref().and_then(|id| {
            let project = sessions.session_of(id).ok()?.project;
            Some(crate::grants::Caller {
                id: id.clone(),
                project,
            })
        });
        let reservation = launch_plan::take(
            &mut sessions,
            receipt.as_deref(),
            lead.as_deref(),
            &start,
            folder.as_deref(),
        )?;
        start.account = None;
        launch_plan::settle_staffed(&mut sessions, &mut start, lead.as_deref());
        let launch = sessions
            .launch_as(caller.as_ref(), start, false)?
            .managed(true)
            .with_folder(folder.clone());
        let mut launch = launch_plan::attach(launch, reservation)?;
        launch.follow(&sessions, &p.old);
        launch
    };
    let mut prepared = launch.prepare()?;
    let at = folder.clone();
    launch_plan::kind_counts_later(&mut prepared);
    let ledger = crate::ledger::Ledger::open(home);
    let session = start_follows_locked(
        registry,
        &ledger,
        task,
        FollowsSpec {
            p,
            role: &writer_role,
            lead: lead.as_deref(),
            level,
            folder,
        },
        &mut prepared,
    )?;
    let dir = at.as_ref().unwrap_or(&task.place);
    let read = StopPoint {
        task: task.id.clone(),
        text: resume::read(home, task, dir, resume::LIMIT).full,
        folder: at,
    };
    tell_follows(registry, &p.name, &session.id, &read)?;
    Ok(session.id)
}

/// The line to the replacement `id` of `old`, unless it left the task that the line names.
fn tell_follows(registry: &Registry, old: &str, id: &str, read: &StopPoint) -> Result<(), String> {
    let lock = registry.lock();
    let mut sessions = lock.map_err(|_| "session registry unavailable")?;
    let now = crate::ledger::Ledger::open(sessions.home()).standing(id)?;
    let Some(text) = now.as_ref().and_then(|t| read.text_for(t, id)) else {
        return Ok(());
    };
    let task = &read.task;
    let prompt = format!(
        "You replace {old} on task {task}: it stalled and was stopped. Read the task (`nunchiro task show {task}`) \
         and its worktree, continue the work, and commit when done.\n{text}"
    );
    if let Some(send) = sessions.core_line(id, prompt)? {
        sessions.send_meta.stop_lines.insert(send.id);
    }
    Ok(())
}

struct FollowsSpec<'a> {
    p: &'a PendingReplace,
    role: &'a str,
    lead: Option<&'a str>,
    level: Option<crate::team::Level>,
    folder: Option<PathBuf>,
}

fn start_follows_locked(
    registry: &Registry,
    ledger: &crate::ledger::Ledger,
    task: &Task,
    spec: FollowsSpec<'_>,
    prepared: &mut crate::sessions::Launch,
) -> Result<crate::api::Session, String> {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let all = ledger.list()?;
    let cur = all
        .iter()
        .find(|t| {
            t.id == task.id
                && t.closed.is_none()
                && t.custody.holder != crate::ledger::CustodyHolder::Owner
        })
        .ok_or_else(|| format!("no open task {}", task.id))?;
    if cur.watch.breaker_open {
        return Err(crate::ledger::breaker::open_refusal(&cur.id));
    }
    // The lead may have opened its seat while the replacement was prepared.
    let lead = lead_of(&sessions, cur);
    if lead.is_some() {
        prepared.name(&sessions, lead.as_deref());
    }
    let lead = lead.as_deref().or(spec.lead);
    if let Some(lead) = lead {
        sessions.check_depth(lead)?;
    }
    sessions.check_launch_checkout(
        &all,
        prepared,
        Some(&(cur.clone(), prepared.cwd.clone())),
        None,
        None,
    )?;
    let live = |s: &str| sessions.seat_now(s).live;
    crate::ledger::one_writer(cur, &live)?;
    crate::ledger::under_limit(&all, &cur.place, &live, &|l: &str| {
        sessions.legacy_role_seat(l)
    })?;
    let session = sessions.start_with_parent(prepared, lead.or(Some(spec.p.old.as_str())))?;
    prepared.committed = true;
    let _ = sessions.seated(&session.id, spec.level, None);
    if let Some(parent) = lead {
        sessions.set_core_parent(&session.id, parent);
    }
    let known = sessions.seat_bot(&session.id);
    let seat = follows_seat(&session, known, &spec, crate::queue::now_ms());
    let carried = sessions.seated(&session.id, None, Some(spec.role));
    if let Err(e) = carried.and_then(|()| {
        commit_follows_seat_with_live(ledger, &task.id, seat, &|id| {
            id != session.id && sessions.seat_now(id).live
        })
    }) {
        let _ = sessions.close(&session.id, false, false);
        ledger.retire_unassigned(&task.id, &session.id);
        return Err(e);
    }
    Ok(session)
}

fn replacement_writer_role(home: &Path, prev_seat: Option<&crate::ledger::Seat>) -> String {
    prev_seat
        .and_then(|s| crate::roles::Roles::open(home).get(&s.role))
        .filter(|r| r.writes && !r.coordinates)
        .map_or_else(|| "Builder".to_string(), |r| r.name)
}

fn follows_seat(
    session: &crate::api::Session,
    known: Option<(Option<String>, String)>,
    spec: &FollowsSpec<'_>,
    at: u64,
) -> crate::ledger::Seat {
    crate::ledger::Seat {
        session: session.id.clone(),
        name: session.label.clone(),
        role: spec.role.to_lowercase(),
        writes: true,
        briefed: true,
        worktree: spec.folder.clone(),
        at,
        bot: known.as_ref().and_then(|k| k.0.clone()),
        family: known.map(|k| k.1),
        kind: Some(session.kind),
        follows: Some(spec.p.old.clone()),
        brief_delivery: None,
        briefed_by: Some(crate::ledger::BriefBy::Core),
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    }
}

pub(super) fn commit_follows_seat_with_live(
    ledger: &crate::ledger::Ledger,
    task_id: &str,
    seat: crate::ledger::Seat,
    live: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let now = seat.at;
    ledger
        .change_task_with_wakes(task_id, |t, _| {
            if t.closed.is_some() || t.custody.holder == crate::ledger::CustodyHolder::Owner {
                return Err(format!("no open task {}", t.id));
            }
            crate::ledger::one_writer(t, live)?;
            if t.seats.len() >= crate::ledger::SEATS_KEPT {
                let Some(at) = t.seats.iter().position(|s| !live(&s.session)) else {
                    return Err(format!(
                        "task {} already has {} running seats",
                        t.id,
                        crate::ledger::SEATS_KEPT
                    ));
                };
                t.seats.remove(at);
            }
            t.seats.push(seat.clone());
            t.updated = now;
            Ok(true)
        })
        .map(|_| ())
}
