//! ORCH-2 §5.1 Phase 0b: the watch beside `advance.rs`, logging only. Each pass of the auto-advance thread reads the
//! open items and their seats as `advance.rs` does, runs `watch`, and journals each line it would send as one
//! `would_alert` event. It types nothing into a session, raises no card, writes no ledger field, and changes nothing
//! `advance.rs` does. `orch.kernel = "off"` turns it off; absent or any other value reads as `"shadow"`.
//!
//! The shadow reads only what `advance::Facts` carries, so two inputs are approximate until Phase 2 reads them
//! directly: a queued row's hold cause (asking reads `PromptOpen`, working reads `Busy`, anything else `Unknown`;
//! `ComposerDraft` is not told apart), and the gate (`way` team or strict, or any review path, needs a verdict).
use super::*;
use crate::advance::Facts;
use crate::ledger::{CustodyHolder, Ledger, Task};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Mutex;

/// The `settings.json` feature key: `"off"` stops the shadow.
pub const FEATURE: &str = "orch.kernel";

/// The episodes of the last pass by item, and the unknown holds already journalled (memory only: after a restart
/// an episode may be journalled once more).
struct Memory {
    episodes: BTreeMap<String, Episode>,
    holds: BTreeSet<(String, u64)>,
}
static MEMORY: Mutex<Memory> = Mutex::new(Memory {
    episodes: BTreeMap::new(),
    holds: BTreeSet::new(),
});

/// The shadow runs unless the owner set `orch.kernel` to `"off"`.
pub fn on(value: Option<&str>) -> bool {
    value != Some("off")
}

/// A seat's registry facts as `SeatFacts`. A seat the registry does not run reads `Ended`.
fn seat_facts(f: &Facts, children: bool) -> SeatFacts {
    let held = f.queued.as_ref().map(|_| match (f.waits, f.working) {
        (true, _) => HoldCause::PromptOpen,
        (false, true) => HoldCause::Busy,
        (false, false) => HoldCause::Unknown,
    });
    SeatFacts {
        ended: !f.live,
        working: f.working,
        last: f.last,
        needs_owner: f.waits,
        held,
        children,
        ..SeatFacts::default()
    }
}

/// The lead's seat and its facts, by the task's `lead` key.
type Leads = BTreeMap<String, (String, Facts)>;

/// The watch's view of `task` at revision `rev`.
fn item_of(
    task: &Task,
    gate: bool,
    rev: &str,
    facts: &BTreeMap<String, Facts>,
    leads: &Leads,
    now: u64,
) -> ItemFacts {
    let lead = task.lead.as_ref().and_then(|l| leads.get(l));
    let seats: Vec<SeatView> = task
        .seats
        .iter()
        .map(|s| {
            let f = facts.get(&s.session).cloned().unwrap_or_default();
            SeatView {
                id: s.session.clone(),
                parent: lead.map(|(seat, _)| seat.clone()),
                state: state(&seat_facts(&f, false), now),
                last: f.last,
                waits_on: None,
                descendants_moving: false,
            }
        })
        .collect();
    let at_rev = |r: &str| r == rev;
    let verdict = task
        .review
        .as_ref()
        .filter(|r| at_rev(&r.revision))
        .map(|r| {
            if r.pass {
                Verdict::Pass
            } else {
                Verdict::Changes
            }
        });
    let signalled = task
        .signal
        .as_ref()
        .is_some_and(|s| s.revision.as_deref().is_none_or(at_rev));
    let children = seats
        .iter()
        .any(|s| s.state.counts_live() && s.state != SeatState::Resting);
    let moving = seats.iter().any(|s| s.state.moving());
    ItemFacts {
        id: task.id.clone(),
        revision: rev.into(),
        owner_custody: task.custody.holder == CustodyHolder::Owner,
        owner_ask: task.ask.is_some(),
        wait_live: task.wait.is_some(),
        writer: task
            .seats
            .iter()
            .zip(&seats)
            .rev()
            .find(|(s, v)| s.writes && v.state != SeatState::Ended)
            .map(|(s, _)| s.session.clone()),
        settled: signalled || verdict.is_some(),
        gate_needs_verdict: gate,
        verdict,
        coordinator: lead.map(|(seat, f)| SeatView {
            id: seat.clone(),
            parent: None,
            state: state(&seat_facts(f, children), now),
            last: f.last,
            waits_on: None,
            descendants_moving: moving,
        }),
        seats,
    }
}

fn journal(task: &Task, to: Option<String>, data: serde_json::Value) {
    crate::events::push(crate::events::Event {
        kind: "would_alert".into(),
        project: task.place.clone(),
        session: to,
        data: Some(data),
        ..crate::events::Event::default()
    });
}

/// One shadow pass (the auto-advance thread, after `advance::pass`).
pub(crate) fn pass(registry: &Mutex<crate::sessions::Sessions>, home: &Path, now: u64) {
    let ledger = Ledger::open(home);
    let Ok(all) = ledger.list() else {
        return;
    };
    let tasks: Vec<Task> = all
        .into_iter()
        .filter(|t| t.closed.is_none() && !t.seats.is_empty())
        .collect();
    let (facts, leads) = {
        let Ok(sessions) = registry.lock() else {
            return;
        };
        if !on(sessions.feature::<String>(FEATURE).as_deref()) {
            return;
        }
        let facts: BTreeMap<String, Facts> = tasks
            .iter()
            .flat_map(|t| &t.seats)
            .map(|s| (s.session.clone(), sessions.seat_facts(&s.session)))
            .collect();
        let leads: Leads = tasks
            .iter()
            .filter_map(|t| t.lead.as_ref())
            .filter_map(|l| {
                let seat = sessions.seat_of(l)?;
                let f = sessions.seat_facts(&seat);
                Some((l.clone(), (seat, f)))
            })
            .collect();
        (facts, leads)
    };
    // Git reads with no lock held.
    let items: Vec<(&Task, ItemFacts)> = tasks
        .iter()
        .map(|t| {
            let place = ledger.place(&t.place);
            let gate =
                matches!(place.way.as_str(), "team" | "strict") || !place.review_paths.is_empty();
            let rev = crate::ledger::revision_of(t).unwrap_or_default();
            (t, item_of(t, gate, &rev, &facts, &leads, now))
        })
        .collect();
    let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    let mut held_now = BTreeSet::new();
    for (task, item) in &items {
        let (kept, alert) = watch(item, memory.episodes.get(&item.id), now);
        match kept {
            Some(ep) => memory.episodes.insert(item.id.clone(), ep),
            None => memory.episodes.remove(&item.id),
        };
        if let Some(a) = alert {
            let to = match &a.to {
                To::Seat(s) => Some(s.clone()),
                To::Digest => None,
            };
            journal(task, to, serde_json::json!(a));
        }
        for s in &task.seats {
            let Some(f) = facts.get(&s.session) else {
                continue;
            };
            let Some((_, since)) = f.queued else {
                continue;
            };
            held_now.insert((s.session.clone(), since));
            let cause = seat_facts(f, false).held.unwrap_or(HoldCause::Unknown);
            if hold_note(cause, since, now) == Some(HoldNote::Digest)
                && memory.holds.insert((s.session.clone(), since))
            {
                let data = serde_json::json!({"item": task.id, "line": "hold", "to": "digest"});
                journal(task, Some(s.session.clone()), data);
            }
        }
    }
    let open: BTreeSet<&String> = items.iter().map(|(_, i)| &i.id).collect();
    memory.episodes.retain(|id, _| open.contains(id));
    memory.holds.retain(|h| held_now.contains(h));
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u64 = 60_000;

    fn task(review: Option<(&str, bool)>) -> Task {
        let mut t: Task = serde_json::from_value(serde_json::json!({
            "id": "t195", "place": "/p", "title": "fix", "lead": "lead",
            "seats": [
                {"session": "w", "name": "Builder", "role": "builder", "writes": true, "at": 1},
                {"session": "r", "name": "Reviewer", "role": "reviewer", "writes": false, "at": 2}
            ],
            "created": 1, "updated": 1
        }))
        .unwrap();
        t.review = review.map(|(rev, pass)| {
            serde_json::from_value(serde_json::json!({
                "revision": rev, "pass": pass, "by": "r", "name": "Reviewer", "at": 3
            }))
            .unwrap()
        });
        t
    }

    fn resting(last: u64) -> Facts {
        Facts {
            live: true,
            last,
            ..Facts::default()
        }
    }

    fn seen(t: &Task, rev: &str, now: u64) -> ItemFacts {
        let facts = BTreeMap::from([("w".to_string(), resting(0)), ("r".to_string(), resting(0))]);
        let leads = Leads::from([("lead".to_string(), ("L".to_string(), resting(0)))]);
        item_of(t, true, rev, &facts, &leads, now)
    }

    #[test]
    fn liveness_shadow_is_on_unless_the_owner_turns_it_off() {
        assert!(on(None));
        assert!(on(Some("shadow")));
        assert!(!on(Some("off")));
    }

    #[test]
    fn liveness_shadow_reads_a_pass_at_the_revision_as_the_coordinator_s_turn() {
        let t = task(Some(("ec76cd406", true)));
        let item = seen(&t, "ec76cd406", 100 * M);
        assert_eq!(item.writer.as_deref(), Some("w"));
        assert!(item.settled);
        let next = next_actor(&item).unwrap();
        assert_eq!(
            (next.actor, next.status),
            (NextActor::Coordinator, "passed")
        );
        // A verdict at an older revision is not this revision's: the writer is next again.
        let moved = seen(&t, "f00", 100 * M);
        assert_eq!(moved.verdict, None);
        assert_eq!(
            next_actor(&moved).unwrap().actor,
            NextActor::Writer("w".into())
        );
    }

    #[test]
    fn liveness_shadow_maps_queued_rows_to_hold_causes() {
        let q = Some(("row".to_string(), 5));
        let held = |waits, working| {
            seat_facts(
                &Facts {
                    live: true,
                    waits,
                    working,
                    queued: q.clone(),
                    ..Facts::default()
                },
                false,
            )
            .held
        };
        assert_eq!(held(true, false), Some(HoldCause::PromptOpen));
        assert_eq!(held(false, true), Some(HoldCause::Busy));
        assert_eq!(held(false, false), Some(HoldCause::Unknown));
        assert!(seat_facts(&Facts::default(), false).ended, "not run: ended");
    }

    #[test]
    fn liveness_shadow_alert_journals_as_one_event_shape() {
        let alert = Alert {
            item: "t1".into(),
            key: "t1:r:writing".into(),
            line: 1,
            to: To::Seat("w".into()),
            status: "writing",
            cites: vec![],
        };
        assert_eq!(
            serde_json::json!(alert),
            serde_json::json!({"item": "t1", "key": "t1:r:writing", "line": 1, "to": {"seat": "w"},
                "status": "writing", "cites": []})
        );
    }
}
