//! The refusal of what waited too long, and the `needs_you` it leaves on the item, asked as `policy:<place>` with the
//! place coordinator's authority (`run::who`, K3).
use super::run::who;
use crate::ledger::{Ask, CustodyHolder, Ledger, Task, TaskAsk};
use crate::sessions::Sessions;
use std::path::Path;
use std::sync::Mutex;

type Registry = Mutex<Sessions>;

/// How long an older version waited for the proof that the writer it stopped had ended.
const STOP_PROOF_MS: u64 = 2 * 60_000;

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

/// The item reads `needs_you` with `reason`: an open ask, which raises the owner's Decision item. An ask already open
/// (an agent's question, or one raised before) already reads `needs_you` and is never replaced (SF-3).
fn raise(registry: &Registry, task: &Task, reason: &str) {
    let Ok(home) = registry.lock().map(|s| s.home().to_path_buf()) else {
        return;
    };
    let ledger = Ledger::open(&home);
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

/// An older version stopped a writer and did not come to its replacement (`Task.replacing`). Once its wait is over the
/// mark goes and the item reads `needs_you`, as that version did without a proof of the end. Nothing starts.
pub(crate) fn give_up(registry: &Registry, home: &Path, now: u64) {
    let ledger = Ledger::open(home);
    for task in ledger.list().unwrap_or_default() {
        if over(&task, now)
            && let Err(e) = give_up_on(registry, &ledger, &task, now)
        {
            eprintln!("policy: task {}: its old replacement: {e}", task.id);
        }
    }
}
fn over(task: &Task, now: u64) -> bool {
    let old = task.replacing.as_ref();
    old.is_some_and(|old| now.saturating_sub(old.at) >= STOP_PROOF_MS)
}
/// The mark goes and the question comes in one write, so a core that stops then loses neither. `listed` can be older than
/// the stored task, which the user can have taken or closed since.
pub(crate) fn give_up_on(
    registry: &Registry,
    ledger: &Ledger,
    listed: &Task,
    now: u64,
) -> Result<(), String> {
    let (id, by) = (crate::store::new_id()?, super::identity(&listed.place));
    let mut asked = false;
    let task = ledger.change_task_with_wakes(&listed.id, |t, _| {
        if !over(t, now) {
            return Ok(false);
        }
        let old = t.replacing.take().ok_or("no replacement")?;
        let replaced = t.seats.iter().any(|s| {
            s.writes
                && s.session != old.old
                && (s.at >= old.at || s.follows.as_deref() == Some(old.old.as_str()))
        });
        asked = !replaced
            && t.closed.is_none()
            && t.custody.holder != CustodyHolder::Owner
            && t.ask.is_none();
        if asked {
            let name = old.name;
            let why = format!(
                "{name} was stopped but its exit is not proved (stop_unknown): no replacement started"
            );
            let at = crate::queue::now_ms();
            t.set_ask(Ask::new(format!("ask-{id}"), &why, vec![], &by, at)?)?;
            t.updated = t.updated.max(at);
        }
        Ok(true)
    })?;
    if let Some(ask) = task.ask.as_ref().filter(|_| asked) {
        crate::events::tasks(&task.place);
        let mut sessions = registry.lock().map_err(|e| e.to_string())?;
        // Read again under this lock, as `store_ask` does: the user may have answered it already.
        let open = |t: &Task| t.ask.as_ref().is_some_and(|open| open.id == ask.id);
        if ledger.list().map_or(true, |all| all.iter().any(open)) {
            sessions.ask_item(&by, &task, ask)?;
        }
    }
    Ok(())
}

/// U3: the item a denied session works on reads `needs_you`.
fn needs_you_for_session(registry: &Registry, home: &Path, session: &str, reason: &str) {
    if let Some(task) = Ledger::open(home)
        .of_seat(session)
        .filter(|t| t.closed.is_none() && t.custody.holder != CustodyHolder::Owner)
    {
        raise(registry, &task, reason);
    }
}

#[cfg(test)]
#[path = "act_tests.rs"]
mod act_tests;
