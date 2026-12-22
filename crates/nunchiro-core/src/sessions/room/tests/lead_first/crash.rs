//! A crash after each write: over the files of that moment, one way to an answer is left.
use super::lead_first::faults;
use super::*;
use std::{cell::Cell, rc::Rc};

const STATE: [&str; 5] = [
    "room",
    "queue.json",
    "ledger.json",
    "sessions.json",
    "hook-journal",
];

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else if from.exists() {
        fs::copy(from, to).unwrap();
    }
}
pub(super) fn keep(home: &Path, to: &Path) {
    let _ = fs::remove_dir_all(to);
    fs::create_dir_all(to).unwrap();
    for name in STATE {
        copy(&home.join(name), &to.join(name));
    }
}
/// Moved, not deleted: a new file with a reused inode would hit the room's cache.
pub(super) fn put_back(home: &Path, from: &Path) {
    let gone = home.join(format!("gone-{}", new_event()));
    fs::create_dir_all(&gone).unwrap();
    for name in STATE {
        let _ = fs::rename(home.join(name), gone.join(name));
        copy(&from.join(name), &home.join(name));
    }
}
fn stops(f: &mut Fix, act: impl FnOnce(&mut Fix)) -> Vec<PathBuf> {
    f.core.save().unwrap();
    let (home, count) = (f.home.clone(), Rc::new(Cell::new(0)));
    let (from, seen) = (home.clone(), count.clone());
    faults::on_write(Some(Box::new(move || {
        keep(&from, &from.join(format!("stop-{}", seen.get())));
        seen.set(seen.get() + 1);
    })));
    act(f);
    faults::on_write(None);
    assert!(count.get() > 1, "no write was seen");
    (0..count.get())
        .map(|n| home.join(format!("stop-{n}")))
        .collect()
}

pub(super) fn one_way(f: &mut Fix, lead: &str, worker: &str) -> &'static str {
    for _ in 0..3 {
        pass(f);
    }
    let own = questions(f, worker);
    let (shown, answered) = (cards(f), answers(f, worker).len());
    let ask = Log::open(&f.home, &f.home.join("p")).read().unwrap();
    let ask = ask.into_iter().find(|m| m.kind == Kind::Ask);
    let by_lead = ask.is_some_and(|m| reply(f, lead, &m.id, "9090").is_ok());
    let ways = (by_lead, shown.len(), own, answered);
    match ways {
        (true, 0, 0, 0) => {
            assert_eq!(answers(f, worker).len(), 1, "{ways:?}");
            "lead"
        }
        (false, 1, 0, 0) => {
            owner(f, &shown[0].0, Answer::Choose { index: 1 }).unwrap();
            pass(f);
            assert!(cards(f).is_empty(), "{ways:?}");
            assert_eq!(answers(f, worker).len(), 1, "{ways:?}");
            "owner"
        }
        (false, 0, 1, 0) => "worker",
        (false, 0, 0, 0) => "nobody",
        (false, 0, 0, 1) => "answered",
        _ => panic!("(Lead, cards, the worker's own, answers) = {ways:?}"),
    }
}

fn two(name: &str, apart: bool) -> (Fix, String, String) {
    let (mut f, lead, worker, _) = led(name);
    if !apart {
        return (f, lead, worker);
    }
    let other = f.session("w2", &f.home.join("wt3"), None);
    seat(&f, &task(&f, "p", "Host"), &other);
    (f, lead, other)
}
fn each_stop(
    (mut f, lead, worker): (Fix, String, String),
    act: impl FnOnce(&mut Fix),
    ways: &[&str],
) {
    for (n, stop) in stops(&mut f, act).iter().enumerate() {
        restart_over(&mut f, |home| put_back(home, stop));
        let way = one_way(&mut f, &lead, &worker);
        assert!(ways.contains(&way), "stop {n}: {way}");
    }
}
fn journal(f: &Fix, worker: &str, payload: &Value) {
    let event = queue::journal::Event {
        version: 1,
        event_id: payload["nunchiro_event_id"].as_str().unwrap().into(),
        session_id: worker.into(),
        event: "PreToolUse".into(),
        payload: payload.clone(),
        created: payload["nunchiro_created"].as_u64().unwrap(),
    };
    queue::journal::write(&f.home, &event).unwrap();
}

#[test]
fn a_crash_while_a_question_goes_to_the_lead() {
    for left in [false, true] {
        let (f, lead, worker) = two(&format!("lf-c-ask-{left}"), false);
        let payload = words(&new_event(), "Which port?");
        if left {
            journal(&f, &worker, &payload);
        }
        let by = worker.clone();
        each_stop(
            (f, lead, worker),
            |f| {
                hook(f, &by, "PreToolUse", payload).expect("to the Lead");
            },
            // Without the event the agent shows its own dialog.
            &["owner", if left { "worker" } else { "nobody" }],
        );
    }
}
#[test]
fn a_crash_after_the_refusal_was_written_keeps_the_leads_question() {
    let (mut f, lead, worker, _) = led("lf-c-told");
    let payload = words(&new_event(), "Which port?");
    journal(&f, &worker, &payload);
    hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    told(&mut f, &worker, payload, true);
    restart(&mut f);
    assert_eq!(one_way(&mut f, &lead, &worker), "lead");
    let left = fs::read_dir(f.home.join("hook-journal")).unwrap();
    let left = left.filter(|e| e.as_ref().unwrap().path().extension() == Some("json".as_ref()));
    assert_eq!(left.count(), 0, "the leftover event is dropped");
}
#[test]
fn a_crash_while_task_ask_goes_to_the_lead() {
    let (f, lead, worker, task) = led("lf-c-task");
    let by = worker.clone();
    each_stop(
        (f, lead, worker),
        |f| task_ask(f, &by, &task),
        &["lead", "nobody"],
    );
}
#[test]
fn a_crash_while_a_question_is_withdrawn() {
    let (mut f, lead, worker) = loose("lf-c-withdraw");
    asks(&mut f, &worker);
    let id = worker.clone();
    let close = Request::Session(crate::api::SessionReq::Close { id });
    f.core.handle(close).unwrap();
    each_stop((f, lead, worker), pass, &["nobody"]);
}
#[test]
fn a_crash_while_the_lead_answers() {
    for apart in [false, true] {
        let (mut f, lead, worker) = two(&format!("lf-c-lead-{apart}"), apart);
        let ask = asks(&mut f, &worker);
        let by = lead.clone();
        each_stop(
            (f, lead, worker),
            |f| {
                reply(f, &by, &ask, "9090").unwrap();
            },
            &["answered"],
        );
    }
}
#[test]
fn a_crash_while_the_question_moves() {
    for apart in [false, true] {
        let (mut f, lead, worker) = two(&format!("lf-c-move-{apart}"), apart);
        let ask = asks(&mut f, &worker);
        let by = lead.clone();
        each_stop(
            (f, lead, worker),
            |f| {
                reply(f, &by, &ask, "ask the owner").unwrap();
            },
            &["owner"],
        );
    }
}
#[test]
fn a_crash_while_the_owner_answers() {
    for apart in [false, true] {
        let name = format!("lf-c-owner-{apart}");
        let (mut f, lead, worker) = match apart {
            true => two(&name, true),
            false => loose(&name),
        };
        let ask = asks(&mut f, &worker);
        reply(&mut f, &lead, &ask, "ask the owner").unwrap();
        let card = cards(&f)[0].0.clone();
        each_stop(
            (f, lead, worker),
            |f| {
                owner(f, &card, Answer::Choose { index: 1 }).unwrap();
            },
            &["answered"],
        );
    }
}

#[test]
fn an_older_questions_file_gives_nobody_a_second_answer() {
    for owner_too in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lf-older-{owner_too}"));
        asks_for(&mut f, &worker, "Which host?").unwrap();
        let ask = asks(&mut f, &worker);
        let old = fs::read(questions_file(&f.home)).unwrap();
        reply(&mut f, &lead, &ask, "ask the owner").unwrap();
        if owner_too {
            let card = cards(&f)[0].0.clone();
            owner(&mut f, &card, Answer::Choose { index: 1 }).unwrap();
        }
        restart_over(&mut f, |home| {
            fs::write(questions_file(home), &old).unwrap()
        });
        pass(&mut f);
        assert!(reply(&mut f, &lead, &ask, "8080").is_err());
        assert_eq!(cards(&f).len(), usize::from(!owner_too));
        assert_eq!(answers(&f, &worker).len(), usize::from(owner_too));
    }
    let (mut f, lead, worker, _) = led("lf-older-lead");
    let ask = asks(&mut f, &worker);
    let old = fs::read(questions_file(&f.home)).unwrap();
    reply(&mut f, &lead, &ask, "9090").unwrap();
    restart_over(&mut f, |home| {
        fs::write(questions_file(home), &old).unwrap()
    });
    assert_eq!(one_way(&mut f, &lead, &worker), "answered");
}

#[test]
fn a_lost_or_corrupt_questions_file_gives_the_question_to_the_owner() {
    for corrupt in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lf-lost-{corrupt}"));
        asks(&mut f, &worker);
        restart_over(&mut f, |home| match corrupt {
            true => fs::write(questions_file(home), "[{\"ask\"").unwrap(),
            false => fs::remove_file(questions_file(home)).unwrap(),
        });
        pass(&mut f);
        let shown = cards(&f);
        assert_eq!(shown.len(), 1);
        let item = f.core.queue.owner_decision(&shown[0].0).unwrap();
        let Some(OwnerAsk::ItemAsk { options, .. }) = item.owner else {
            panic!("no question")
        };
        assert_eq!(options, ["8080: the default", "9090"]);
        assert_eq!(one_way(&mut f, &lead, &worker), "owner");
        let kept = fs::read_dir(f.home.join("room")).unwrap();
        let kept = kept.filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            let name = name.to_string_lossy().into_owned();
            name.starts_with("questions.json.") && name.ends_with(".aside")
        });
        assert_eq!(
            kept.count(),
            usize::from(corrupt),
            "kept under another name"
        );
    }
}
#[test]
fn an_answer_reaches_the_workers_own_room_without_a_record() {
    let (mut f, lead, worker) = two("lf-copy", true);
    let ask = asks(&mut f, &worker);
    let by = lead.clone();
    let stops = stops(&mut f, |f| {
        reply(f, &by, &ask, "9090").unwrap();
    });
    for stop in stops {
        restart_over(&mut f, |home| {
            put_back(home, &stop);
            fs::write(questions_file(home), "broken").unwrap();
        });
        let way = one_way(&mut f, &lead, &worker);
        assert!(["answered", "owner"].contains(&way), "{way}");
    }
}
#[test]
fn a_full_card_queue_keeps_the_question_until_there_is_room() {
    let (mut f, lead, worker, _) = led("lf-64");
    let ask = asks(&mut f, &worker);
    let other = |n: usize| OwnerAsk::ItemAsk {
        task: format!("t{n}"),
        title: "other".into(),
        place: f.home.join("p"),
        ask_id: format!("ask-{n}"),
        text: "?".into(),
        options: vec![],
        by: lead.clone(),
    };
    for n in 0..64 {
        let card = other(1000 + n);
        f.core.queue.ask_owner(&lead, card).unwrap();
    }
    let _ = reply(&mut f, &lead, &ask, "ask the owner");
    restart(&mut f);
    pass(&mut f);
    assert!(reply(&mut f, &lead, &ask, "8080").is_err());
    let full = |i: &queue::Decision| matches!(&i.owner, Some(OwnerAsk::ItemAsk { ask_id, .. }) if ask_id.starts_with("ask-"));
    f.core.queue.answer_owner(full).unwrap();
    assert_eq!(one_way(&mut f, &lead, &worker), "owner");
}
