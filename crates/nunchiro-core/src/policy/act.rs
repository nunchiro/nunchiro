//! The six actions. Each goes through the request path a lead's CLI call takes (`ledger::item_ops::serve_item_op`,
//! `advance::in_core`), as `policy:<place>` with the place coordinator's authority (`run::who`, K3). Each act says what
//! it did in the place's room, as the coordinator would hear a lead's own step.
use super::run::{WriterView, who};
use super::*;
use crate::ledger::{By, Task, TaskAsk};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

type Registry = Mutex<crate::sessions::Sessions>;

/// How long `replace` waits for its stop's exit proof before it escalates (K8: silence never proves exit).
pub const STOP_PROOF_MS: u64 = 2 * 60_000;

/// What one action did.
enum Did {
    Done(String),
    /// Its precondition does not hold now: nothing was done, and the episode is spent.
    Skipped(String),
}

/// Runs one planned step; true when the action ran (the row's count moves).
pub(crate) fn run_step(
    registry: &Registry,
    home: &Path,
    task: &Task,
    writer: Option<&WriterView>,
    rev: Option<&str>,
    step: &Step,
) -> bool {
    let (rule, result) = match step {
        Step::Limit { rule, reason, .. } => {
            raise(registry, task, reason);
            (rule, Ok(Did::Done("the owner decides".into())))
        }
        Step::Act { rule, .. } => (rule, act(registry, home, task, writer, rev, rule)),
    };
    let (line, acted) = match result {
        Ok(Did::Done(what)) => (format!("{what}."), true),
        Ok(Did::Skipped(why)) => (format!("skipped: {why}."), false),
        Err(e) => (format!("failed: {e}"), false),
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
    acted && matches!(step, Step::Act { .. })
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
        Action::Review => review(registry, task, rev),
        Action::Forward => forward(registry, task, writer, rev),
        Action::CloseSeat => close_seats(registry, task, writer),
        Action::Replace => replace(registry, home, task, writer),
        Action::Failover => Ok(failover(registry, task, writer)),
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
        crate::api::Reply::Started { session } => format!("started {}", session.id),
        _ => format!("{operation} done"),
    })
}

/// The item reads `needs_you` with `reason`: an open ask, which raises the owner's Decision item.
fn raise(registry: &Registry, task: &Task, reason: &str) {
    if let Err(e) = item_op(registry, task, "ask", reason.to_string()) {
        eprintln!("policy: task {}: needs_you not raised: {e}", task.id);
    }
}

/// U3: the item a denied session works on reads `needs_you`.
pub(crate) fn needs_you_for_session(registry: &Registry, home: &Path, session: &str, reason: &str) {
    if let Some(task) = crate::ledger::Ledger::open(home)
        .of_seat(session)
        .filter(|t| t.closed.is_none())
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
    let note = crate::advance::team_note(line, None);
    if let Err(e) = crate::room::Log::open(home, &task.place).team(&lead, line.to_string(), note) {
        eprintln!("policy: room line not written: {e}");
    }
}

/// U5: `task review`, unless a verdict exists at this revision or a reviewer seat still runs.
fn review(registry: &Registry, task: &Task, rev: Option<&str>) -> Result<Did, String> {
    if rev.is_some_and(|r| task.review.as_ref().is_some_and(|v| v.revision == r)) {
        return Ok(Did::Skipped("a verdict exists at this revision".into()));
    }
    let reviewing = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        task.seats
            .iter()
            .any(|s| !s.writes && sessions.seat_facts(&s.session).live)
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
    let Some(review) = task
        .review
        .as_ref()
        .filter(|r| !r.pass && Some(r.revision.as_str()) == rev)
    else {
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
        fence::neutralize(&note)
    );
    registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .core_line(&w.session, line)?;
    Ok(Did::Done(format!("sent the findings to {}", w.name)))
}

/// T3: only seats that rest (`Settled ∧ Resting`): never a working one, never `--keep-open`, never a writer whose
/// tree still has changes, never the coordinator.
fn close_seats(
    registry: &Registry,
    task: &Task,
    writer: Option<&WriterView>,
) -> Result<Did, String> {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    let coordinator = sessions
        .coordinator_key(&task.place)
        .and_then(|k| sessions.seat_of(&k));
    let dirty = writer.is_some_and(|w| w.dirty);
    let mut closed = vec![];
    for seat in &task.seats {
        let f = sessions.seat_facts(&seat.session);
        let resting = f.live && !f.working && !f.waits && sessions.seat_idle(&seat.session);
        if !resting
            || seat.keep_open
            || (seat.writes && dirty)
            || coordinator.as_deref() == Some(seat.session.as_str())
        {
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

/// Quota: `agent failover` comes with the switch; until then the owner decides, with the reason.
fn failover(registry: &Registry, task: &Task, writer: Option<&WriterView>) -> Did {
    let name = writer.map_or("the writer", |w| w.name.as_str());
    raise(
        registry,
        task,
        &format!(
            "{name} reached its usage limit; move it to another account or wait for the reset"
        ),
    );
    Did::Done("the owner decides the failover".into())
}

/// A stopped writer waiting for its exit proof (U6).
struct Pending {
    old: String,
    name: String,
    kind: Option<crate::api::AgentKind>,
    proc_id: Option<crate::proc_id::ProcId>,
    at: u64,
    task: String,
}
static PENDING: Mutex<BTreeMap<(PathBuf, String), Pending>> = Mutex::new(BTreeMap::new());

/// U6 step 1: `agent stop` of the stalled writer, its identity kept for the proof.
fn replace(
    registry: &Registry,
    home: &Path,
    task: &Task,
    writer: Option<&WriterView>,
) -> Result<Did, String> {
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
    let pending = Pending {
        old: w.session.clone(),
        name: w.name.clone(),
        kind: w.kind,
        proc_id,
        at: crate::queue::now_ms(),
        task: task.id.clone(),
    };
    PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((home.to_path_buf(), task.id.clone()), pending);
    Ok(Did::Done(format!(
        "stopped {}; a replacement starts once its exit is proved",
        w.name
    )))
}

/// U6 step 2, each pass: a stop whose exit is proved (`Destroyed`) starts the replacement with `--follows`; one with
/// no proof by `STOP_PROOF_MS` escalates (K8) and starts nothing.
pub(crate) fn replace_follow_ups(registry: &Registry, home: &Path, now: u64) {
    let mine: Vec<(PathBuf, String)> = PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .filter(|(h, _)| h == home)
        .cloned()
        .collect();
    for key in mine {
        let Some(p) = PENDING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key)
        else {
            continue;
        };
        let ended = registry.lock().is_ok_and(|s| !s.seat_facts(&p.old).live);
        let fate = match p.proc_id {
            Some(id) if ended => {
                crate::proc_id::fate(&id, None, Some(false), crate::proc_id::look(id.pid))
            }
            _ => crate::proc_id::Fate::Unknown,
        };
        let Some(task) = crate::ledger::Ledger::open(home)
            .list()
            .ok()
            .and_then(|all| {
                all.into_iter()
                    .find(|t| t.id == p.task && t.closed.is_none())
            })
        else {
            continue;
        };
        let line = match after_stop(fate) {
            AfterStop::StartFollows => match start_follows(registry, home, &task, &p) {
                Ok(id) => format!("{} replaced {} (follows it)", id, p.name),
                Err(e) => format!("the replacement of {} did not start: {e}", p.name),
            },
            AfterStop::Escalate if now.saturating_sub(p.at) < STOP_PROOF_MS => {
                PENDING
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key, p);
                continue;
            }
            AfterStop::Escalate => {
                let why = format!(
                    "{} was stopped but its exit is not proved (stop_unknown): no replacement started",
                    p.name
                );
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

/// The replacement writer, started as the lead's own `task staff` start (`advance::in_core`: the lead's account,
/// its recheck, the place's limits), then marked as following the stopped seat.
fn start_follows(
    registry: &Registry,
    home: &Path,
    task: &Task,
    p: &Pending,
) -> Result<String, String> {
    let lead = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        task.lead
            .as_deref()
            .and_then(|l| sessions.seat_of(l))
            .ok_or("the task's lead does not run")?
    };
    let rev = crate::ledger::revision_of(task).ok_or("the task's files cannot be read")?;
    let plan = crate::ledger::staff_plan(
        registry,
        home,
        task,
        "Builder",
        None,
        None,
        None,
        None,
        p.kind,
        Some(&lead),
    )?;
    let prompt = format!(
        "You replace {} on task {}: it stalled and was stopped. Read the task (`nunchiro task show {}`) and its \
         worktree, continue the work, and commit when done.",
        p.name, task.id, task.id
    );
    let (_, session, _) = crate::ledger::seat_up(plan, Some(prompt), &mut |r| {
        crate::advance::in_core(registry, task, &lead, &rev, r)
    })?;
    let old = p.old.clone();
    crate::ledger::Ledger::open(home).change_task_with_wakes(&task.id, |t, _| {
        let Some(seat) = t.seats.iter_mut().find(|s| s.session == session.id) else {
            return Ok(false);
        };
        seat.follows = Some(old);
        Ok(true)
    })?;
    Ok(session.id)
}
