use super::{BriefDelivery, Ledger, Review, Seat, Task, revision, revision_of};

pub(crate) fn in_checkout(path: &std::path::Path) -> bool {
    path.is_dir() && path.ancestors().any(|dir| dir.join(".git").exists())
}
pub(crate) fn current(task: &Task) -> Option<String> {
    if task.worktrees.is_empty() {
        in_checkout(&task.place)
            .then(|| revision(&task.place))
            .flatten()
    } else {
        revision_of(task)
    }
}

pub(crate) fn latest(task: &Task) -> Option<&Seat> {
    task.seats.iter().rev().find(|s| s.brief_delivery.is_some())
}

pub(crate) fn pending(task: &Task) -> bool {
    if task
        .review
        .as_ref()
        .is_some_and(|r| r.pass && r.by == "user" && valid(task, r))
    {
        return false;
    }
    latest(task)
        .filter(|s| s.verdict != Some(false))
        .and_then(|s| s.brief_delivery.as_ref())
        .is_some_and(|d| !d.acked)
}
/// The reviewer whose brief has no verdict yet. The stored verdict decides, not what the session does now.
pub(crate) fn open(task: &Task) -> Option<&Seat> {
    latest(task)
        .filter(|s| s.verdict == Some(true))
        .filter(|_| !task.review.as_ref().is_some_and(|r| valid(task, r)))
}
pub(crate) fn matches_brief(task: &Task, id: &str, send: &str) -> bool {
    pending(task)
        && latest(task).is_some_and(|s| {
            s.session == id
                && !s.writes
                && s.brief_delivery
                    .as_ref()
                    .is_some_and(|d| d.send.as_deref().unwrap_or_default() == send)
        })
}
pub(crate) fn failed(ledger: &Ledger, session: &str, send: &str) {
    let Some(task) = ledger
        .of_seat(session)
        .filter(|t| matches_brief(t, session, send))
    else {
        return;
    };
    let _by = crate::database::save::rule("brief not delivered");
    let _ = ledger.change_task_with_wakes(&task.id, |t, _| {
        if !matches_brief(t, session, send) {
            return Ok(false);
        }
        if let Some(seat) = t
            .seats
            .iter_mut()
            .rev()
            .find(|s| s.brief_delivery.is_some())
        {
            seat.verdict = Some(false);
        }
        Ok(true)
    });
}

pub(crate) fn valid(task: &Task, verdict: &Review) -> bool {
    if verdict.by == "user" {
        return latest(task).is_none_or(|s| s.at <= verdict.at);
    }
    latest(task).is_some_and(|seat| {
        seat.session == verdict.by
            && !seat.writes
            && seat.verdict == Some(true)
            && seat
                .brief_delivery
                .as_ref()
                .is_some_and(|d| d.acked && d.revision.as_ref() == Some(&verdict.revision))
    })
}

pub(crate) fn stale(task: &Task) -> bool {
    if task.closed.is_some() || (task.review.is_none() && latest(task).is_none()) {
        return false;
    }
    BOARD
        .with_borrow(|b| {
            b.as_ref().map(|observations| {
                observations
                    .get(&task.id)
                    .is_none_or(|(key, stale)| *key != inputs(task) || *stale)
            })
        })
        .unwrap_or_else(|| probe(task))
}

fn probe(task: &Task) -> bool {
    if task.closed.is_some() {
        return false;
    }
    // The verdict of an earlier review says nothing about an open one.
    if let Some(r) = task.review.as_ref().filter(|_| open(task).is_none()) {
        return !valid(task, r) || current(task).as_ref() != Some(&r.revision);
    }
    latest(task)
        .and_then(|s| s.brief_delivery.as_ref())
        .is_some_and(|d| d.revision.is_none() || d.revision != current(task))
}

pub(crate) fn delivered(ledger: &Ledger, session: &str, send: &str) {
    let Some(task) = ledger.of_seat(session) else {
        return;
    };
    let matches = |d: &BriefDelivery| d.send.as_deref() == Some(send) && !d.acked;
    if !latest(&task)
        .and_then(|s| s.brief_delivery.as_ref())
        .is_some_and(matches)
    {
        return;
    }
    let _ = ledger.change_task_with_wakes(&task.id, |t, _| {
        if !matches_brief(t, session, send) {
            return Ok(false);
        }
        let Some(seat) = t
            .seats
            .iter_mut()
            .rev()
            .find(|s| s.brief_delivery.is_some())
        else {
            return Ok(false);
        };
        let Some(d) = seat.brief_delivery.as_mut().filter(|d| matches(d)) else {
            return Ok(false);
        };
        d.acked = true;
        seat.briefed = true;
        Ok(true)
    });
}

pub(crate) fn record(
    ledger: &Ledger,
    id: &str,
    session: &str,
    send: &crate::delivery::Send,
) -> Result<(), String> {
    ledger.change_task_with_wakes(id, |t, _| {
        if !matches_brief(t, session, "") {
            return Ok(false);
        }
        let Some(seat) = t
            .seats
            .iter_mut()
            .rev()
            .find(|s| s.brief_delivery.is_some())
        else {
            return Ok(false);
        };
        let Some(d) = seat.brief_delivery.as_mut() else {
            return Ok(false);
        };
        d.send = Some(send.id.clone());
        d.acked = send.status == "delivered";
        seat.briefed = d.acked;
        Ok(true)
    })?;
    Ok(())
}

/// A follow-on cannot inherit proof that the previous session saw a brief.
pub(super) fn reset_route(seat: &mut Seat) {
    seat.route = None;
    if let Some(d) = &mut seat.brief_delivery {
        seat.briefed = false;
        d.send = None;
        d.acked = false;
    }
}

#[cfg(test)]
impl Ledger {
    pub(crate) fn fixture_review(&self, id: &str, review: Review) -> Result<Task, String> {
        let task = self.change_task_with_wakes(id, |t, _| {
            let mut seat = if let Some(i) = t.seats.iter().position(|s| s.session == review.by) {
                t.seats.remove(i)
            } else {
                serde_json::from_value(serde_json::json!({
                    "session":review.by,"name":review.name,"role":"reviewer","writes":false,"at":review.at
                })).unwrap()
            };
            seat.verdict = Some(true);
            seat.briefed = true;
            seat.brief_delivery = Some(BriefDelivery {
                revision: Some(review.revision.clone()),
                send: Some("sent".into()),
                acked: true,
            });
            t.seats.push(seat);
            Ok(true)
        })?;
        let kind = super::changed(&task, Some(&review.revision)).kind();
        self.record_verdict(id, review, kind, task.seq)
    }
}

// Board requests project the ledger while holding the session registry. Probe Git before
// reacquiring that lock, and reject an observation if its item changed meanwhile.
// Board edits bump seq even when every input to the review check stays identical.
type Inputs = (
    std::path::PathBuf,
    Vec<std::path::PathBuf>,
    Option<Review>,
    Option<Seat>,
);
fn inputs(task: &Task) -> Inputs {
    (
        task.place.clone(),
        task.worktrees.clone(),
        task.review.clone(),
        latest(task).cloned(),
    )
}
type Observations = std::collections::BTreeMap<String, (Inputs, bool)>;
thread_local! {
    static BOARD: std::cell::RefCell<Option<Observations>> = const {std::cell::RefCell::new(None)};
}
pub(crate) struct BoardScope(Option<Observations>);
impl Drop for BoardScope {
    fn drop(&mut self) {
        BOARD.replace(self.0.take());
    }
}
pub(crate) fn observe_board(home: &std::path::Path) -> Result<BoardScope, String> {
    let mut observations = Observations::new();
    for t in Ledger::open(home).list()? {
        if t.closed.is_none() && (t.review.is_some() || latest(&t).is_some()) {
            let stale = board_probe(&t);
            observations.insert(t.id.clone(), (inputs(&t), stale));
        }
    }
    Ok(BoardScope(BOARD.replace(Some(observations))))
}

// Only presentation can reuse a recent probe. Verdict and close gates always read Git.
fn board_probe(task: &Task) -> bool {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    struct Entry {
        key: Inputs,
        heads: Vec<String>,
        at: Instant,
        stale: bool,
    }
    static CACHE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
    let paths = if task.worktrees.is_empty() {
        std::slice::from_ref(&task.place)
    } else {
        &task.worktrees
    };
    let Some(heads) = paths
        .iter()
        .map(|p| super::head_of(p))
        .collect::<Option<Vec<_>>>()
    else {
        return probe(task);
    };
    let key = inputs(task);
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|e| e.at.elapsed() < Duration::from_secs(3));
        if let Some(e) = cache.iter().find(|e| e.key == key && e.heads == heads) {
            return e.stale;
        }
    }
    let stale = probe(task);
    if let Ok(mut cache) = CACHE.lock()
        && cache.len() < 256
    {
        cache.push(Entry {
            key,
            heads,
            at: Instant::now(),
            stale,
        });
    }
    stale
}
