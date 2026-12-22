//! One question, one way to an answer: what the two reviews of the room log version found.
use super::storage::{newest, refused, room_dir};
use super::*;
use crate::room::faults::{self, Fail};
use std::os::unix::fs::PermissionsExt;

fn task_asks(f: &mut Fix, worker: &str, task: &str) -> Response {
    let mut request = task_request("ask", task, "Which port?");
    if let Request::Task { accept, .. } = &mut request {
        *accept = vec!["8080".into(), "9090".into()];
    }
    serve_task(f, Some(worker), request)
}

fn threads(f: &Fix) -> usize {
    let asked = log(f).into_iter().filter(|m| m.kind == Kind::Ask);
    let ids: std::collections::BTreeSet<String> = asked.map(|m| m.thread).collect();
    ids.len()
}

fn ledger_ask(f: &Fix, worker: &str) -> Option<Ask> {
    Ledger::open(&f.home).of_seat(worker).unwrap().ask
}

fn replace(f: &mut Fix) -> String {
    let next = f.session("lead2", &f.home.join("p"), None);
    turn(f, &next);
    coordinate(f, "p", &next);
    next
}

fn stuck() {
    faults::fail(0, usize::MAX, Fail::Stuck);
}

#[test]
fn an_uncertain_task_ask_makes_no_second_question() {
    for stop in [false, true] {
        let (mut f, lead, worker, task) = led(&format!("lx-unsure-{stop}"));
        stuck();
        for _ in 0..2 {
            let said = task_asks(&mut f, &worker, &task).unwrap_err();
            assert!(said.contains("not certain, check again"), "{said}");
            assert_eq!((ledger_ask(&f, &worker), cards(&f).len()), (None, 0));
        }
        if stop {
            restart(&mut f);
        }
        faults::heal();
        task_asks(&mut f, &worker, &task).unwrap();
        pass(&mut f);
        assert_eq!((threads(&f), cards(&f).len()), (1, 0), "stop: {stop}");
        let ask = newest(&f);
        reply(&mut f, &lead, &ask, "9090").unwrap();
        assert_eq!(answers(&f, &worker).len(), 1);
    }
}

#[test]
fn an_uncertain_tool_question_is_todays_card() {
    let (mut f, _, worker, _) = led("lx-unsure-tool");
    stuck();
    assert_eq!(asks_for(&mut f, &worker, "Which port?"), None);
    faults::heal();
    assert_eq!(questions(&f, &worker), 1);
    pass(&mut f);
    assert_eq!((threads(&f), cards(&f).len()), (0, 0));
}

#[test]
fn a_repeated_ask_before_the_first_check_is_the_same_question() {
    for tool in [false, true] {
        for dead in [false, true] {
            let (mut f, lead, worker, task) = led(&format!("lx-repeat-{tool}-{dead}"));
            let ask = |f: &mut Fix| match tool {
                true => drop(asks_for(f, &worker, "Which port?")),
                false => drop(task_asks(f, &worker, &task).unwrap()),
            };
            ask(&mut f);
            restart(&mut f);
            if dead {
                f.core.entries.get_mut(&lead).unwrap().meta.state = SessionState::Closed;
            }
            ask(&mut f);
            assert_eq!(threads(&f), 1, "tool {tool}, dead {dead}");
            pass(&mut f);
            assert_eq!(threads(&f), 1, "tool {tool}, dead {dead}");
            // A tool question without a Lead is the worker's own card too: accepted.
            assert_eq!(cards(&f).len(), usize::from(dead), "tool {tool}");
            assert_eq!(ledger_ask(&f, &worker), None);
        }
    }
}

#[test]
fn a_repeated_ask_counts_a_question_of_the_old_lead_and_of_the_owner() {
    let (mut f, _, worker, task) = led("lx-repeat-lead");
    task_asks(&mut f, &worker, &task).unwrap();
    let next = replace(&mut f);
    task_asks(&mut f, &worker, &task).unwrap();
    pass(&mut f);
    assert_eq!(threads(&f), 1, "the old Lead's");
    let ask = newest(&f);
    reply(&mut f, &next, &ask, "ask the owner").unwrap();
    task_asks(&mut f, &worker, &task).unwrap();
    pass(&mut f);
    assert_eq!((threads(&f), cards(&f).len()), (1, 1), "the owner's");
}

#[test]
fn a_task_that_changed_while_the_log_was_unreadable_is_seen() {
    for changed in [false, true] {
        let (mut f, lead, worker, a) = led(&format!("lx-late-{changed}"));
        let old = asks(&mut f, &worker);
        let file = room_dir(&f, "p").join("log.jsonl");
        let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        restart_over(&mut f, |_| mode(0));
        pass(&mut f);
        if changed {
            seat(&f, &task(&f, "p", "B"), &worker);
            seat(&f, &a, &worker);
        }
        mode(0o600);
        pass(&mut f);
        assert_eq!(cards(&f).len(), usize::from(changed));
        assert_eq!(newest(&f) == old, changed, "asked again: {}", !changed);
        let ask = newest(&f);
        assert_eq!(refused(&mut f, &lead, &ask), changed);
    }
}
