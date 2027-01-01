//! What an open card says: its state, who acts next in one of six words, the claimed result and the newest fact.
use super::items_tests::{make_session, temp_home};
use super::rights::{Writer, serve};
use crate::api::{BoardReq, Reply, Request, Session};
use crate::ledger::{
    BriefDelivery, Closed, Ledger, Review, Seat, Signal, SignalOutcome, Task, Wait, WaitOn,
};
use serde_json::{Value, json};
use std::path::Path;

fn seat(session: &str, writes: bool, at: u64) -> Seat {
    serde_json::from_value(json!({
        "session": session, "name": session, "role": if writes { "builder" } else { "reviewer" },
        "writes": writes, "at": at,
    }))
    .unwrap()
}

/// The reviewer `r1` with the brief of the files as they are now.
fn reviewer(task: &Task) -> Seat {
    let mut seat = seat("r1", false, 20);
    seat.verdict = Some(true);
    seat.brief_delivery = Some(BriefDelivery {
        revision: crate::ledger::revision(&task.place),
        send: None,
        acked: true,
    });
    seat
}

fn session(id: &str, working: bool) -> Session {
    let mut s = make_session(id, id, Path::new("/proj"), working, false);
    s.completion_seq = 1;
    s
}

fn ended(id: &str) -> Session {
    let mut s = session(id, false);
    s.agent_ended = true;
    s
}

fn card(tag: &str, sessions: &[Session], edit: impl FnOnce(&mut Task)) -> Value {
    let home = temp_home(tag);
    let place = home.join("proj");
    std::fs::create_dir_all(&place).unwrap();
    crate::ledger::policy_git(&place, &["init", "-q"]);
    crate::ledger::policy_git(&place, &["commit", "-qm", "initial", "--allow-empty"]);
    let ledger = Ledger::open(&home);
    let (item, _) = ledger.make(&place, None, "Item", &[], false, 1).unwrap();
    ledger
        .change_task_with_wakes(&item.id, |t, _| {
            t.seats.push(seat("w1", true, 2));
            edit(t);
            Ok(true)
        })
        .unwrap();
    let ask = Request::Board(BoardReq::BoardSnapshot);
    let Reply::BoardSnapshot { board } = serve(&home, sessions, Writer::Owner, ask).unwrap() else {
        panic!("no board");
    };
    let card = board.cards.iter().find(|c| c["id"] == item.id.as_str());
    let card = card.unwrap().clone();
    let _ = std::fs::remove_dir_all(&home);
    card
}

fn settle(t: &mut Task, by: &str, outcome: SignalOutcome, note: &str, at: u64) {
    t.set_signal(Signal::new(by, outcome, None, note, at));
}

fn says(card: &Value, status: &str, waits_for: &str, why: &str) {
    assert_eq!(card["item_status"], status, "{card}");
    assert_eq!(card["waits_for"], waits_for, "{card}");
    assert_eq!(card["why"], why, "{card}");
}

#[test]
fn an_open_review_is_review_and_waits_for_the_reviewer() {
    let reviewed = |tag: &str, sessions: &[Session]| {
        card(tag, sessions, |t| {
            settle(t, "w1", SignalOutcome::Done, "", 10);
            t.seats.push(reviewer(t));
        })
    };
    let works = reviewed("rv-works", &[session("w1", false), session("r1", true)]);
    says(
        &works,
        "review",
        "reviewer",
        "reviewer working, no verdict yet",
    );
    let rests = reviewed("rv-rests", &[session("w1", false), session("r1", false)]);
    says(
        &rests,
        "review",
        "reviewer",
        "reviewer resting, no verdict yet",
    );
    let gone = reviewed("rv-gone", &[session("w1", false), ended("r1")]);
    says(&gone, "review", "lead", "reviewer stopped with no verdict");
    // The writer at work comes first.
    let both = reviewed("rv-both", &[session("w1", true), session("r1", true)]);
    says(&both, "working", "writer", "writer working");
}

/// The stored verdict of the present commit counts, not that its reviewer still rests.
#[test]
fn a_reviewer_that_rests_after_its_verdict_shows_the_verdict() {
    let verdict = |tag: &str, pass: bool| {
        card(tag, &[session("w1", false), session("r1", false)], |t| {
            settle(t, "w1", SignalOutcome::Done, "", 10);
            t.seats.push(reviewer(t));
            t.review = Some(Review {
                revision: crate::ledger::revision(&t.place).unwrap(),
                pass,
                note: String::new(),
                by: "r1".into(),
                name: "Reviewer".into(),
                at: 30,
                lead: false,
            });
        })
    };
    says(
        &verdict("vd-pass", true),
        "review",
        "lead",
        "approved, awaiting merge",
    );
    // Asked changes are a normal step of a writer that is there.
    says(
        &verdict("vd-changes", false),
        "planned",
        "writer",
        "changes requested",
    );
}

#[test]
fn resting_and_stopped_are_two_words() {
    let scout = |tag: &str, sessions: &[Session]| {
        card(tag, sessions, |t| t.seats.push(seat("s1", false, 3)))
    };
    let rests = scout("rest", &[ended("w1"), session("s1", false)]);
    says(&rests, "planned", "lead", "resting, no result yet");
    let stopped = scout("stop", &[ended("w1"), ended("s1")]);
    says(&stopped, "planned", "lead", "stopped with no result");
    let writer = card("rest-w", &[session("w1", false)], |_| {});
    says(&writer, "working", "writer", "writer resting, unsettled");
}

#[test]
fn a_wait_names_a_task_or_an_outside_event() {
    let waits = |tag: &str, on: WaitOn| {
        card(tag, &[session("w1", false)], |t| {
            t.set_wait(Wait::new(on, "note", "w1", 5).unwrap()).unwrap();
        })["waits_for"]
            .clone()
    };
    assert_eq!(waits("w-item", WaitOn::Item("t9".into())), "task");
    assert_eq!(waits("w-pr", WaitOn::Pr(3)), "event");
    assert_eq!(waits("w-until", WaitOn::Until(9)), "event");
    let ask = card("w-ask", &[], |t| {
        t.set_ask(crate::ledger::Ask::new("a1", "Which?", vec![], "w1", 5).unwrap())
            .unwrap();
    });
    assert_eq!(ask["waits_for"], "owner");
    assert_eq!(ask["newest_fact"]["text"], "Which?");
}

/// The result stays the worker's claim, also after the close with a receipt.
#[test]
fn a_result_is_a_claim_and_the_newest_fact_has_its_time() {
    let claimed = |tag: &str, closed: bool| {
        card(tag, &[session("w1", false)], |t| {
            settle(t, "w1", SignalOutcome::Done, "It works", 10);
            t.receipt = Some(
                serde_json::from_value(
                    json!({"sha": "abc", "command": "test", "result": "ok", "by": "seat"}),
                )
                .unwrap(),
            );
            t.closed = closed.then(|| Closed {
                at: 50,
                how: "done".into(),
                open_work: false,
            });
        })
    };
    let open = claimed("cl-open", false);
    assert_eq!(open["result"]["outcome"], "done");
    assert_eq!(open["result"]["note"], "It works");
    assert_eq!(open["result"]["claimed"], true);
    assert_eq!(open["result"]["name"], "w1");
    assert_eq!(open["newest_fact"]["at"], 10);
    // The plan of a project names a task by its number and this time.
    assert!(open["created"].as_u64().is_some(), "{open}");
    let closed = claimed("cl-closed", true);
    assert_eq!(closed["result"], open["result"]);
    assert_eq!(closed["receipt"]["sha"], "abc");
    assert_eq!(closed["newest_fact"]["at"], 50);
    assert_eq!(closed["newest_fact"]["text"], "closed (done)");
    assert_eq!(closed["waits_for"], "none");
}

/// The verdict of an earlier review says nothing about the open one.
#[test]
fn a_second_review_waits_for_its_own_reviewer() {
    let again = card(
        "card-second-review",
        &[session("w1", false), session("r1", false)],
        |t| {
            t.review = Some(Review {
                revision: "earlier".into(),
                pass: false,
                note: "Fix it".into(),
                by: "r0".into(),
                name: "r0".into(),
                at: 10,
                lead: false,
            });
            settle(t, "w1", SignalOutcome::Done, "fixed", 15);
            t.seats.push(reviewer(t));
        },
    );
    says(
        &again,
        "review",
        "reviewer",
        "reviewer resting, no verdict yet",
    );
}

/// Also when the earlier review passed and its pull request is open: its checks are not what the card waits for.
#[test]
fn a_second_review_after_a_pass_does_not_wait_for_pull_request_checks() {
    let sessions = [session("w1", false), session("r1", false)];
    let again = card("card-second-pass", &sessions, |t| {
        t.links = serde_json::from_value(
            json!([{"kind": "pr", "repo": "a/b", "number": 7, "seen": "open"}]),
        )
        .unwrap();
        t.review = Some(Review {
            revision: "earlier".into(),
            pass: true,
            note: String::new(),
            by: "r0".into(),
            name: "r0".into(),
            at: 10,
            lead: false,
        });
        t.seats.push(reviewer(t));
    });
    says(
        &again,
        "review",
        "reviewer",
        "reviewer resting, no verdict yet",
    );
}

#[test]
fn card_emits_accept_and_omits_raw_session_ids_in_open_work_and_newest_fact() {
    let raw_live = "s-8f3a1c2d9b";
    let mut named_seat = seat(raw_live, true, 2);
    named_seat.name = "Builder".into();
    let c = card("c1-accept-open", &[session(raw_live, true)], |t| {
        t.accept = vec!["Tests pass".into(), "No regressions".into()];
        t.seats = vec![named_seat];
    });
    assert_eq!(c["accept"], json!(["Tests pass", "No regressions"]));
    let open = &c["open_work"];
    let names = open.as_array().unwrap();
    assert!(names.contains(&json!("Builder (working)")));
    assert!(!open.to_string().contains(raw_live), "{open}");

    let gone = "s-deadbeef99";
    let c_gone = card("c1-no-raw-actor", &[], |t| {
        t.seats.clear();
        settle(t, gone, SignalOutcome::Done, "All good", 15);
    });
    assert!(c_gone["newest_fact"]["name"].is_null(), "{c_gone}");
    assert!(c_gone["result"]["name"].is_null(), "{c_gone}");

    let c_verdict = card("c1-verdict-name", &[], |t| {
        t.review = Some(Review {
            revision: "abc".into(),
            pass: true,
            note: "clean".into(),
            by: "s-rev999".into(),
            name: "Reviewer".into(),
            at: 20,
            lead: false,
        });
    });
    assert_eq!(c_verdict["newest_fact"]["name"], "Reviewer");
}
