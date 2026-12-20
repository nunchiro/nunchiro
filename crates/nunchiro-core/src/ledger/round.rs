use super::{BriefDelivery, Ledger, Review, Seat, Task, revision, revision_of};

pub(crate) fn current(task: &Task) -> Option<String> {
    if task.worktrees.is_empty() {
        task.place
            .join(".git")
            .exists()
            .then(|| revision(&task.place))
            .flatten()
    } else {
        revision_of(task)
    }
}

fn latest(task: &Task) -> Option<&Seat> {
    task.seats.iter().rev().find(|s| s.brief_delivery.is_some())
}

pub(crate) fn pending(task: &Task) -> bool {
    latest(task)
        .and_then(|s| s.brief_delivery.as_ref())
        .is_some_and(|d| !d.acked)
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
                    .is_none_or(|(seq, stale)| *seq != task.seq || *stale)
            })
        })
        .unwrap_or_else(|| probe(task))
}

fn probe(task: &Task) -> bool {
    if task.closed.is_some() {
        return false;
    }
    if let Some(r) = &task.review {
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
        let Some(seat) = t.seats.iter_mut().find(|s| s.session == session) else {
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
        let Some(seat) = t.seats.iter_mut().find(|s| s.session == session) else {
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
type Observations = std::collections::BTreeMap<String, (u64, bool)>;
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
            let stale = probe(&t);
            observations.insert(t.id, (t.seq, stale));
        }
    }
    Ok(BoardScope(BOARD.replace(Some(observations))))
}
