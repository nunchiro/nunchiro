//! Task ordering (`after`): blockers, waiters, stage, cycle checks, and wait refusals.
use super::*;

/// The refusal of a seat that writes on a task that waits.
pub(crate) fn not_started(t: &Task, b: &[Blocker]) -> String {
    let (what, have) = match b {
        [one] => (format!("\"{}\"", one.title), "has"),
        many => (
            format!(
                "{} tasks ({})",
                many.len(),
                quoted(many.iter().map(|b| b.title.as_str()))
            ),
            "have",
        ),
    };
    format!(
        "Not started: \"{}\" waits for {what}, which {have} not landed. You are told when it lands. A seat that does \
         not write files may start now. To stop waiting: nunchiro task after {} --none",
        t.title, t.id
    )
}

/// `"a"`, `"a" and "b"`, `"a", "b" and "c"`.
pub(crate) fn quoted<'a>(titles: impl Iterator<Item = &'a str>) -> String {
    let all: Vec<String> = titles.map(|t| format!("\"{t}\"")).collect();
    match all.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// A task waits for at most this many.
pub const AFTER_MAX: usize = 8;

/// A done close only lands if the close guard found no outstanding work.
fn landed(t: &Task) -> bool {
    t.departure.is_none()
        && t.closed
            .as_ref()
            .is_some_and(|c| c.how == "merged" || (c.how == "done" && !c.open_work))
}

/// The board's stage of a task, from its record only (the CLI's word; the board works out its own).
fn stage(t: &Task) -> &str {
    match (&t.closed, &t.review) {
        (Some(c), _) => &c.how,
        (_, Some(r)) if r.pass => "gate",
        (_, Some(_)) => "review",
        _ if t.seats.iter().any(|s| s.writes) => "build",
        _ => "plan",
    }
}

/// A missing record carries no proof of landing. Keep its id until the owner clears the edge.
pub fn blockers(t: &Task, all: &[Task]) -> Vec<Blocker> {
    t.after
        .iter()
        .filter_map(|id| {
            let Some(b) = all.iter().find(|b| b.id == *id && b.place == t.place) else {
                return Some(Blocker {
                    id: id.clone(),
                    title: id.clone(),
                    stage: "missing".into(),
                    dropped: true,
                });
            };
            (!landed(b)).then(|| Blocker {
                id: b.id.clone(),
                title: b.title.clone(),
                stage: stage(b).into(),
                dropped: b.closed.as_ref().is_some_and(|c| c.how != "done"),
            })
        })
        .collect()
}

/// The open tasks that wait for `t` now.
pub fn waiters(t: &Task, all: &[Task]) -> usize {
    all.iter()
        .filter(|w| w.closed.is_none() && w.after.contains(&t.id) && !landed(t))
        .count()
}

/// `after` for task `id` (`None`: a task not made yet) of `place`, checked against every task of the ledger: each id an
/// open task of the place, not the task itself, no cycle (depth first over `after` of every open task, no cap), at most
/// `AFTER_MAX`. The ids once each, in the given order.
pub(super) fn check_after(
    all: &[Task],
    id: Option<&str>,
    place: &Path,
    after: &[String],
) -> Result<Vec<String>, String> {
    let mut ids: Vec<String> = vec![];
    for a in after.iter().map(|a| a.trim()) {
        if !ids.iter().any(|i| i == a) {
            ids.push(a.into());
        }
    }
    if ids.len() > AFTER_MAX {
        return Err(format!(
            "Refused: a task waits for at most {AFTER_MAX} tasks."
        ));
    }
    let title = |id: &str| {
        all.iter()
            .find(|t| t.id == id)
            .map(|t| t.title.clone())
            .unwrap_or_default()
    };
    for b in &ids {
        if Some(b.as_str()) == id {
            return Err("Refused: a task cannot wait for itself.".into());
        }
        match all.iter().find(|t| t.id == *b && t.place == place) {
            Some(t) if t.closed.as_ref().is_some_and(|c| c.how == "dropped") => {
                return Err(format!(
                    "Refused: \"{}\" was dropped; a task cannot wait for it.",
                    t.title
                ));
            }
            Some(t) if t.closed.is_none() => {}
            _ => return Err(format!("Refused: no open task {b} in this project.")),
        }
    }
    let Some(id) = id else { return Ok(ids) };
    // A cycle: `id` is reached from one of its new blockers.
    for b in &ids {
        let mut seen = std::collections::BTreeSet::new();
        let mut stack = vec![b.as_str()];
        while let Some(at) = stack.pop() {
            if at == id {
                return Err(format!(
                    "Refused: \"{}\" would wait for \"{}\", which already waits for it.",
                    title(id),
                    title(b)
                ));
            }
            if !seen.insert(at) {
                continue;
            }
            if let Some(t) = all.iter().find(|t| t.id == at && t.closed.is_none()) {
                stack.extend(t.after.iter().map(String::as_str));
            }
        }
    }
    Ok(ids)
}

/// What a closed task's waiters' lead is told: `blocker` closed; `waiters` are the open tasks that waited for it and
/// whose lead was not told yet; `line` names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub blocker: String,
    pub place: PathBuf,
    pub lead: String,
    pub waiters: Vec<String>,
    pub line: String,
}

/// A done close with open work warrants neither a landing nor a drop notice.
pub(super) fn tells(t: &Task) -> bool {
    t.closed
        .as_ref()
        .is_some_and(|c| c.how != "done" || !c.open_work)
}

/// Each closed task some open task still names in `after` and whose lead was not told (`Task.released`): one line per
/// closed task and lead, however many it frees. Every task is read: no cap on the scan. A task with no lead: nothing.
pub(crate) fn releases(all: &[Task]) -> Vec<Release> {
    let mut out = vec![];
    for a in all.iter().filter(|t| tells(t)) {
        let mut by_lead: std::collections::BTreeMap<&str, Vec<&Task>> =
            std::collections::BTreeMap::new();
        for w in all.iter().filter(|w| {
            w.closed.is_none() && w.after.contains(&a.id) && !w.released.contains(&a.id)
        }) {
            if let Some(lead) = w.lead.as_deref() {
                by_lead.entry(lead).or_default().push(w);
            }
        }
        for (lead, waiters) in by_lead {
            out.push(Release {
                blocker: a.id.clone(),
                place: a.place.clone(),
                lead: lead.into(),
                waiters: waiters.iter().map(|w| w.id.clone()).collect(),
                line: release_line(a, &waiters, all),
            });
        }
    }
    out
}

/// `"a" landed. "b" no longer waits: start it when you are ready. "d" still waits for 1 task.`, or for a task that
/// closed without landing, one sentence per waiter.
fn release_line(a: &Task, waiters: &[&Task], all: &[Task]) -> String {
    if !landed(a) {
        let each: Vec<(&str, &str)> = waiters
            .iter()
            .map(|w| (w.title.as_str(), w.id.as_str()))
            .collect();
        return dropped_line(&a.title, &each);
    }
    let (free, still): (Vec<&&Task>, Vec<&&Task>) =
        waiters.iter().partition(|w| blockers(w, all).is_empty());
    let free: Vec<&str> = free.iter().map(|w| w.title.as_str()).collect();
    let still: Vec<(&str, usize)> = still
        .iter()
        .map(|w| (w.title.as_str(), blockers(w, all).len()))
        .collect();
    landed_line(&a.title, &free, &still)
}

/// The lead's line for a landing: what it freed, and what still waits (with how many it still waits for). One of the
/// automatic line forms the lead's chat folds (`tests/fixtures/automatic-lines.json`).
pub(crate) fn landed_line(a: &str, free: &[&str], still: &[(&str, usize)]) -> String {
    let mut line = format!("\"{a}\" landed.");
    let names = quoted(free.iter().copied());
    match free.len() {
        0 => {}
        1 => line += &format!(" {names} no longer waits: start it when you are ready."),
        _ => line += &format!(" {names} no longer wait: start them when you are ready."),
    }
    for (title, n) in still {
        let tasks = if *n == 1 { "task" } else { "tasks" };
        line += &format!(" \"{title}\" still waits for {n} {tasks}.");
    }
    line
}

/// The lead's line for a task dropped while others waited for it: each waiter (title, id) and what to do.
pub(crate) fn dropped_line(a: &str, waiters: &[(&str, &str)]) -> String {
    let each: Vec<String> = waiters
        .iter()
        .map(|(title, id)| {
            format!(
                "\"{title}\" waited for it: stop waiting (nunchiro task after {id} --none) or drop it."
            )
        })
        .collect();
    format!("\"{a}\" was dropped. {}", each.join(" "))
}

/// Tells each lead what a closed task freed (`releases`), once: the waiters are marked under the registry lock right
/// before the line, so a restart or a second caller sends nothing again. A lead whose seat is not running hears it when
/// it runs (the next pass). The line goes through the delivery queue, behind a running turn, and into the room.
pub(crate) fn release(registry: &std::sync::Mutex<crate::sessions::Sessions>, home: &Path) {
    #[cfg(test)]
    super::tests::RELEASE_SCANS.set(super::tests::RELEASE_SCANS.get() + 1);
    let ledger = Ledger::open(home);
    let Ok(all) = ledger.list() else { return };
    for r in releases(&all) {
        let sent = (|| -> Result<Option<(String, String)>, String> {
            let mut sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            let Some(seat) = sessions.seat_in(&r.lead, &r.place) else {
                return Ok(None);
            };
            // The core types a line into the lead's box only where orchestration watch is on (`core_may`); elsewhere
            // the lead hears it in the room, as it hears the user's choices for its place.
            let typed = sessions.core_may(&seat).is_ok();
            if !typed && !sessions.seat_facts(&seat).live {
                return Ok(None);
            }
            let now = ledger.mark_released(&r.blocker, &r.waiters)?;
            if now.is_empty() {
                return Ok(None);
            }
            // Another caller marked some meanwhile: the line names only the ones marked now.
            let line = if now == r.waiters {
                r.line.clone()
            } else {
                let all = ledger.list()?;
                let a = all.iter().find(|t| t.id == r.blocker).ok_or("task lost")?;
                let ws: Vec<&Task> = all.iter().filter(|t| now.contains(&t.id)).collect();
                release_line(a, &ws, &all)
            };
            if !typed {
                let note = crate::room::TeamNote {
                    what: "after".into(),
                    worktree: None,
                    name: None,
                    branch: None,
                    merged: None,
                    seat: None,
                };
                sessions.team_note(&r.place, &r.lead, None, line, note);
                crate::events::tasks(&r.place);
                return Ok(None);
            }
            sessions.core_line(&seat, line.clone())?;
            Ok(Some((seat, line)))
        })();
        match sent {
            Ok(Some((seat, line))) => {
                let said = format!("core told the lead: {line}");
                if let Err(e) = crate::room::Log::open(home, &r.place).team(
                    &seat,
                    said.clone(),
                    crate::room::advance_note(&said, None),
                ) {
                    crate::digest::faults::record(
                        home,
                        crate::digest::faults::Place::Room,
                        format_args!("task {}: room line not written: {e}", r.blocker),
                    );
                }
                crate::events::tasks(&r.place);
            }
            Ok(None) => {}
            Err(e) => eprintln!("task {}: its lead was not told: {e}", r.blocker),
        }
    }
}
