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

/// It landed: closed as merged or done. A task waiting for it waits no more.
fn landed(t: &Task) -> bool {
    t.closed
        .as_ref()
        .is_some_and(|c| c.how == "merged" || c.how == "done")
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

/// What `t` still waits for among `all`: each id of `after` whose task has not landed. An id the ledger no longer
/// holds waits for nothing.
/// shortcut: a dropped blocker pruned with the oldest closed tasks (`CLOSED_KEPT`) stops holding its waiter; a
/// tombstone when a place closes that many tasks while one waits.
pub fn blockers(t: &Task, all: &[Task]) -> Vec<Blocker> {
    t.after
        .iter()
        .filter_map(|id| all.iter().find(|b| b.id == *id))
        .filter(|b| !landed(b))
        .map(|b| Blocker {
            id: b.id.clone(),
            title: b.title.clone(),
            stage: stage(b).into(),
            dropped: b.closed.is_some(),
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
