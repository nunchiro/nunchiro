//! The limit of the workers around New Lead: they stand under the session that took over.
use super::*;
use crate::team::turnover::{How, run};

impl Tree {
    /// The user presses New Lead and starts it past the check of the note, which nobody wrote.
    fn new_lead(&self, old: &str) -> String {
        self.coordinates(old);
        let now = std::time::Duration::ZERO;
        let checked = run(&self.core, &self.project, How::Now, now);
        assert!(checked.unwrap().is_none());
        let new = run(&self.core, &self.project, How::Anyway, now).unwrap();
        new.expect("a new Lead").session.id
    }
    fn auto_lead(&self) -> String {
        let id = self.lead("auto");
        self.shows(&id, Some("auto"));
        id
    }
    /// The user chooses `id` as the Lead in the window.
    fn chooses(&self, id: &str) {
        let request = crate::api::Request::Task {
            operation: "coordinator".into(),
            id: None,
            text: id.into(),
            accept: vec![],
            project: Some(self.project.clone()),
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
        };
        crate::ledger::dispatch(&self.core, None, request).unwrap();
    }
    fn parent(&self, id: &str) -> Option<String> {
        self.core().entries[id].meta.parent.clone()
    }
}

/// The user chooses another Lead directly after New Lead: the worker stays under the one that took over, also for what
/// it starts itself.
#[test]
fn a_worker_stays_under_the_lead_that_took_over_when_another_is_chosen() {
    let t = Tree::new();
    let [old, other] = [(); 2].map(|()| t.auto_lead());
    let worker = t.worker(&old, "auto");
    t.shows(&worker, Some("auto"));
    let new = t.new_lead(&old);
    t.chooses(&other);
    t.core().wake_parents();
    assert_eq!(t.parent(&worker), Some(new.clone()));
    t.shows(&new, Some("manual"));
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
}

/// The user closes the old Lead and the new one directly after New Lead, and the project's bot leads: the worker stays
/// under the one that took over.
#[test]
fn a_worker_stays_under_the_lead_that_took_over_when_a_bot_leads() {
    let t = Tree::new();
    t.claude_runs_in_auto();
    let chief = serde_json::json!({
        "id": "", "name": "Chief", "job": "Leads.", "kind": "claude", "project": t.project, "lead": true,
    });
    let chief = serde_json::from_value(chief).unwrap();
    let all = Team::open(&t.home).save(None, chief).unwrap();
    let bot = all.into_iter().find(|m| m.name == "Chief").unwrap().id;
    let seat = t.fresh(&bot, None);
    t.shows(&seat, Some("auto"));
    let old = t.auto_lead();
    let worker = t.worker(&old, "auto");
    let new = t.new_lead(&old);
    t.shows(&new, Some("manual"));
    for id in [&old, &new] {
        t.core().close(id, true, true).unwrap();
    }
    t.core().wake_parents();
    assert_eq!(t.core().coordinator_key(&t.project), Some(bot));
    assert_eq!(t.parent(&worker), Some(new));
    t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
}

/// The core stops directly after the write of the role: the next one finishes the takeover, and the lower of the two
/// Leads limits a worker as without the stop, also a worker that had ended before.
#[test]
fn a_start_after_a_stop_gives_the_same_limit() {
    for (runs, old_goes_down) in [(true, true), (true, false), (false, true), (false, false)] {
        let t = Tree::new();
        let [old, new] = [(); 2].map(|()| t.auto_lead());
        let worker = t.worker(&old, "auto");
        if !runs {
            t.end(&worker);
        }
        t.coordinates(&old);
        t.reopen(|home| {
            let workers = if runs { vec![worker.clone()] } else { vec![] };
            let ledger = crate::ledger::Ledger::open(home);
            let from = Some((old.as_str(), workers));
            ledger.name_lead(&t.project, from, &new).unwrap();
        });
        t.core().wake_parents();
        t.shows(if old_goes_down { &old } else { &new }, Some("manual"));
        t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
    }
}

/// The user named the seat of a bot as the Lead. Its workers, also ended ones, are under the bot's next seat and under
/// the lead above the bot.
#[test]
fn a_worker_is_under_the_next_seat_of_a_named_bot() {
    for (runs, led) in [(false, false), (true, false), (false, true), (true, true)] {
        let t = Tree::new();
        t.claude_runs_in_auto();
        let mate = t.mate("Helper");
        let top = t.auto_lead();
        let old = if led {
            t.opens(&top, &mate).id
        } else {
            t.fresh(&mate, None)
        };
        t.shows(&old, Some("auto"));
        let worker = t.worker(&old, "auto");
        if !runs {
            t.end(&worker);
        }
        let new = t.new_lead(&old);
        assert_eq!(t.core().seat_of(&mate), Some(new.clone()));
        t.exactly(&new, Auto);
        t.shows(if led { &top } else { &new }, Some("manual"));
        t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
    }
}
