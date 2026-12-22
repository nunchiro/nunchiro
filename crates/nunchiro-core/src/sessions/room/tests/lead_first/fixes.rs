//! One question, one way to an answer: what the two reviews of the room log version found.
use super::storage::{newest, outcomes, refused, room_dir};
use super::*;
use crate::room::faults::{self, Fail};
use std::os::unix::fs::PermissionsExt;

fn threads(f: &Fix) -> usize {
    let asked = log(f).into_iter().filter(|m| m.kind == Kind::Ask);
    let ids: std::collections::BTreeSet<String> = asked.map(|m| m.thread).collect();
    ids.len()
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
/// A line of a seat that no question knows leaves the log of `p` uncut.
fn freeze(f: &mut Fix, worker: &str, lead: &str) {
    stuck();
    assert!(f.call(worker, send(Some(lead), None, "hi")).is_err());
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
    for dead in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-repeat-{dead}"));
        asks(&mut f, &worker);
        restart(&mut f);
        if dead {
            f.core.entries.get_mut(&lead).unwrap().meta.state = SessionState::Closed;
        }
        asks_for(&mut f, &worker, "Which port?");
        assert_eq!(threads(&f), 1, "dead {dead}");
        pass(&mut f);
        assert_eq!(threads(&f), 1, "dead {dead}");
        // Without a Lead it is the worker's own card too: accepted.
        assert_eq!(cards(&f).len(), usize::from(dead));
    }
}
#[test]
fn a_repeated_ask_counts_a_question_of_the_old_lead_and_of_the_owner() {
    let (mut f, _, worker, _) = led("lx-repeat-lead");
    asks(&mut f, &worker);
    let next = replace(&mut f);
    asks(&mut f, &worker);
    pass(&mut f);
    assert_eq!(threads(&f), 1, "the old Lead's");
    let ask = newest(&f);
    reply(&mut f, &next, &ask, "ask the owner").unwrap();
    asks(&mut f, &worker);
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

#[test]
fn the_three_minutes_start_when_the_send_says_delivered() {
    let (mut f, lead, worker, _) = led("lx-at-once");
    let ask = asks(&mut f, &worker);
    assert_eq!(lines(&f, &lead), ["delivered"]);
    // The Mac sleeps before the next check.
    older(&mut f, 4 * MINUTE);
    let late = reply(&mut f, &lead, &ask, "8080").unwrap_err();
    assert!(late.contains("no answer in 3 minutes"), "{late}");
    assert_eq!(cards(&f).len(), 1);
}
#[test]
fn a_queued_line_counts_from_the_tick_that_delivers_it() {
    let (mut f, lead, worker, _) = led("lx-tick");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    pass(&mut f);
    assert_eq!(right(&mut f).delivered, None);
    f.core.queue.acp_turn(&lead, false).unwrap();
    // The full check runs once a second: these ticks do not reach it.
    wait_for("the line", &mut || {
        f.core.room.lead.checked = Some(Instant::now());
        f.core.tick().unwrap();
        lines(&f, &lead) == ["delivered"]
    });
    assert!(right(&mut f).delivered.is_some());
}

#[test]
fn a_replaced_lead_gets_no_queued_line() {
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        for by_task in [false, true] {
            let (mut f, lead, worker, _) = led(&format!("lx-queued-{kind:?}-{by_task}"));
            f.core.entries.get_mut(&lead).unwrap().meta.kind = kind;
            f.core.queue.acp_turn(&lead, true).unwrap();
            asks(&mut f, &worker);
            f.call(&worker, send(Some(&lead), None, "by the way"))
                .unwrap();
            assert_eq!(lines(&f, &lead), ["queued"]);
            if by_task {
                seat(&f, &task(&f, "p", "B"), &worker);
            } else {
                replace(&mut f);
            }
            f.core.queue.acp_turn(&lead, false).unwrap();
            // Delivery runs before the check of the questions.
            f.core.deliver().unwrap();
            assert_eq!(lines(&f, &lead), ["canceled"], "{kind:?} {by_task}");
            for _ in 0..3 {
                pass(&mut f);
            }
            assert!(!shown(&mut f, &lead).contains(LINE));
            let other = |f: &Fix| {
                sends(f, &lead)
                    .iter()
                    .any(|(t, s)| t != LINE && s == "delivered")
            };
            wait_for("the ordinary notice", &mut || {
                pass(&mut f);
                other(&f)
            });
            assert_eq!(cards(&f).len(), usize::from(by_task));
        }
    }
}
#[test]
fn a_replaced_lead_gets_no_enter_for_its_pasted_line() {
    let (mut f, lead, _) = pasted("lx-pasted");
    replace(&mut f);
    let long = Instant::now() - Duration::from_secs(60);
    let entry = f.core.entries.get_mut(&lead).unwrap();
    entry.delivery.pending_enter.as_mut().unwrap().written = long;
    f.core.deliver().unwrap();
    assert_eq!(lines(&f, &lead), ["canceled"]);
    assert!(f.core.entries[&lead].delivery.pending_enter.is_none());
}
#[test]
fn a_replaced_lead_gets_no_line_in_its_turn_or_from_a_stuck_log() {
    for steers in [false, true] {
        for stuck in [false, true] {
            let (mut f, lead, worker, _) = led(&format!("lx-steer-{steers}-{stuck}"));
            f.core.queue.acp_turn(&lead, true).unwrap();
            asks(&mut f, &worker);
            if stuck {
                freeze(&mut f, &worker, &lead);
            }
            replace(&mut f);
            if steers {
                let pty = f.core.live(&lead).unwrap();
                let rule = "\u{2500}".repeat(60);
                let shown = format!("\x1b[2J\x1b[H{rule}\r\n\u{276f} \r\n{rule}\r\n");
                crate::pty::write_seat_text(pty, &lead, shown.as_bytes()).unwrap();
                wait_for("the box", &mut || {
                    f.core.observe().unwrap();
                    f.core.steer_ready(&lead).unwrap()
                });
            } else {
                f.core.queue.acp_turn(&lead, false).unwrap();
            }
            assert_eq!(lines(&f, &lead), ["queued"]);
            f.core.deliver().unwrap();
            assert_eq!(lines(&f, &lead), ["canceled"], "{steers} {stuck}");
            faults::heal();
            pass(&mut f);
            assert_eq!((threads(&f), cards(&f).len()), (1, 0), "asked again");
        }
    }
}
#[test]
fn a_lead_that_stays_gets_its_queued_line() {
    let (mut f, lead, worker, _) = led("lx-stays");
    f.core.queue.acp_turn(&lead, true).unwrap();
    let ask = asks(&mut f, &worker);
    f.core.queue.acp_turn(&lead, false).unwrap();
    wait_for("the line", &mut || {
        f.core.deliver().unwrap();
        lines(&f, &lead) == ["delivered"]
    });
    reply(&mut f, &lead, &ask, "8080").unwrap();
}

#[test]
fn the_owner_hears_that_the_worker_is_closed() {
    for undo in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-closed-{undo}"));
        let ask = asks(&mut f, &worker);
        reply(&mut f, &lead, &ask, "ask the owner").unwrap();
        let card = cards(&f)[0].0.clone();
        let entry = f.core.entries.get_mut(&worker).unwrap();
        if undo {
            // The close can still be undone: the card waits, and nobody takes an answer as given.
            entry.meta.state = SessionState::Exited;
            let id = worker.clone();
            let close = Request::Session(crate::api::SessionReq::Close { id });
            f.core.handle(close).unwrap();
            assert!(f.core.close_hold.closing.is_some());
        } else {
            entry.meta.state = SessionState::Closed;
        }
        let said = owner(&mut f, &card, Answer::Choose { index: 1 }).unwrap_err();
        assert!(said.contains("worker") && said.contains("closed"), "{said}");
        let end = if undo {
            QuestionNote::Moved
        } else {
            QuestionNote::Withdrawn
        };
        assert_eq!(outcomes(&f).last(), Some(&end), "undo {undo}");
        assert_eq!(cards(&f).len(), usize::from(undo));
    }
}

#[test]
fn a_notice_whose_log_cannot_be_read_comes_later() {
    let (mut f, lead, worker, _) = led("lx-notice");
    let ask = asks(&mut f, &worker);
    reply(&mut f, &lead, &ask, "9090").unwrap();
    let file = room_dir(&f, "p").join("log.jsonl");
    let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    mode(0);
    pass(&mut f);
    assert!(f.rows(&worker).is_empty());
    mode(0o600);
    pass(&mut f);
    assert_eq!(f.rows(&worker), ["1 new message: run nunchiro agent check"]);
}

#[test]
fn an_ordinary_thread_with_the_same_start_works_as_before() {
    let ordinary = |f: &mut Fix, by: &str, to: &str| {
        let mut request = send(Some(to), Some("lf-review"), "Which port?");
        if let Request::RoomSend { ask, .. } = &mut request {
            *ask = true;
        }
        f.call(by, request).unwrap().pop().unwrap().id
    };
    let (mut f, lead, worker, _) = led("lx-old-reply");
    let ask = ordinary(&mut f, &worker, &lead);
    restart(&mut f);
    pass(&mut f);
    assert!(f.core.room.lead.list.is_empty());
    reply(&mut f, &lead, &ask, "8080").unwrap();
    f.call(&worker, send(Some(&lead), Some("lf-review"), "thanks"))
        .unwrap();
    assert_eq!(check(&mut f, &worker)[0].body, "8080");

    let kinds = |f: &Fix| log(f).iter().map(|m| m.kind).collect::<Vec<_>>();
    let (mut f, lead, worker, _) = led("lx-old-late");
    ordinary(&mut f, &worker, &lead);
    f.core.room.ttl_ms = Some(0);
    f.core.room_timeouts();
    assert_eq!(kinds(&f), [Kind::Ask, Kind::Timeout]);

    let (mut f, lead, worker, _) = led("lx-old-lost");
    ordinary(&mut f, &worker, &lead);
    f.core.entries.get_mut(&lead).unwrap().meta.state = SessionState::Failed;
    f.core.room_lost();
    assert_eq!(kinds(&f), [Kind::Ask, Kind::Lost]);

    let (mut f, lead, worker, _) = led("lx-old-up");
    let ask = ordinary(&mut f, &worker, &lead);
    let give_up = Request::RoomAnswer {
        ask,
        give_up: true,
        project: None,
    };
    f.call(&worker, give_up).unwrap();
    assert_eq!(kinds(&f), [Kind::Ask, Kind::Timeout]);
}

#[test]
fn a_healed_log_is_cut_back_while_the_lead_has_the_question() {
    let (mut f, lead, worker, _) = led("lx-mend");
    let ask = asks(&mut f, &worker);
    pass(&mut f);
    stuck();
    assert!(refused(&mut f, &lead, &ask));
    let file = room_dir(&f, "p").join("log.jsonl");
    let size = || fs::metadata(&file).unwrap().len();
    let left = size();
    pass(&mut f);
    assert_eq!(size(), left);
    faults::heal();
    pass(&mut f);
    assert!(size() < left, "the refused answer is gone from the file");
    restart(&mut f);
    pass(&mut f);
    assert!(answers(&f, &worker).is_empty());
}
/// The line to the Lead, its right and the question stay as they are until the log can be cut back.
#[test]
fn nothing_happens_to_a_question_while_its_log_is_stuck() {
    type Act = fn(&mut Fix, &str, &str);
    let acts: [(&str, Act, usize); 5] = [
        ("lead", |f, _, _| drop(replace(f)), 0),
        ("text", |f, lead, _| key(f, lead, "x"), 1),
        ("task", |f, _, w| seat(f, &task(f, "p", "B"), w), 1),
        ("check", |f, lead, _| drop(check(f, lead)), 0),
        (
            "give",
            |f, lead, _| {
                let ask = newest(f);
                let said = reply(f, lead, &ask, "ask the owner").unwrap_err();
                assert!(said.contains("not certain"), "{said}");
            },
            0,
        ),
    ];
    for (name, act, owners) in acts {
        let (mut f, lead, worker, _) = led(&format!("lx-stuck-{name}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        asks(&mut f, &worker);
        freeze(&mut f, &worker, &lead);
        let before = log(&f).len();
        act(&mut f, &lead, &worker);
        for _ in 0..2 {
            pass(&mut f);
        }
        assert_eq!(lines(&f, &lead), ["queued"], "{name}");
        assert!(matches!(first(&f).at, At::Lead(_)), "{name}");
        assert_eq!((log(&f).len(), cards(&f).len()), (before, 0), "{name}");
        faults::heal();
        pass(&mut f);
        assert_eq!(cards(&f).len(), owners, "{name}");
        let left = if name == "give" { "queued" } else { "canceled" };
        assert_eq!(lines(&f, &lead)[0], left, "{name}");
    }
}
#[test]
fn a_question_that_waits_to_be_asked_again_stays_while_its_log_is_stuck() {
    let (mut f, lead, worker, _) = led("lx-stuck-open");
    asks(&mut f, &worker);
    restart(&mut f);
    freeze(&mut f, &worker, &lead);
    pass(&mut f);
    assert!(matches!(first(&f).at, At::Open { end: None, .. }));
    assert_eq!(f.core.exit_blockers(0), 1);
    faults::heal();
    pass(&mut f);
    let ask = newest(&f);
    reply(&mut f, &lead, &ask, "9090").unwrap();
}
#[test]
fn a_refusal_that_was_not_written_is_kept_until_the_log_is_cut_back() {
    let (mut f, lead, worker, _) = led("lx-stuck-own");
    f.core.queue.acp_turn(&lead, true).unwrap();
    let payload = words(&new_event(), "Which port?");
    let d = hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    freeze(&mut f, &worker, &lead);
    told(&mut f, &worker, payload, false);
    pass(&mut f);
    assert_eq!(
        (lines(&f, &lead), outcomes(&f)),
        (vec!["queued".into()], vec![])
    );
    faults::heal();
    assert!(refused(&mut f, &lead, &ask_id(&d)));
    assert_eq!(outcomes(&f), [QuestionNote::Withdrawn]);
    assert_eq!((questions(&f, &worker), cards(&f).len()), (1, 0));
}
#[test]
fn a_stuck_log_notes_the_delivery_and_nothing_else() {
    for by_check in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-stuck-time-{by_check}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        let ask = asks(&mut f, &worker);
        freeze(&mut f, &worker, &lead);
        if by_check {
            check(&mut f, &lead);
        } else {
            f.core.queue.acp_turn(&lead, false).unwrap();
            wait_for("the line", &mut || {
                pass(&mut f);
                lines(&f, &lead) == ["delivered"]
            });
        }
        assert!(right(&mut f).delivered.is_some(), "{by_check}");
        older(&mut f, 3 * MINUTE);
        pass(&mut f);
        assert!(cards(&f).is_empty());
        faults::heal();
        assert!(refused(&mut f, &lead, &ask), "three minutes, not more");
        assert_eq!(cards(&f).len(), 1);
        assert!(!lines(&f, &lead).contains(&"queued".into()));
    }
}
#[test]
fn a_stuck_log_holds_a_restart_for_ten_minutes() {
    let (mut f, lead, worker, _) = led("lx-stuck-restart");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    freeze(&mut f, &worker, &lead);
    pass(&mut f);
    assert_eq!(lines(&f, &lead), ["queued"]);
    assert!(f.core.exit_blockers(0) > 0);
    older(&mut f, 10 * MINUTE);
    pass(&mut f);
    assert_eq!(lines(&f, &lead), ["canceled"], "a queued line blocks too");
    assert_eq!(f.core.exit_blockers(0), 0);
    assert!(cards(&f).is_empty());
    faults::heal();
    pass(&mut f);
    assert_eq!(cards(&f).len(), 1);
}

#[test]
fn a_replaced_lead_gets_no_line_that_it_read_from_a_stuck_log() {
    for by_task in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-read-{by_task}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        asks(&mut f, &worker);
        freeze(&mut f, &worker, &lead);
        check(&mut f, &lead);
        assert!(right(&mut f).delivered.is_some());
        assert_eq!(lines(&f, &lead), ["queued"]);
        if by_task {
            seat(&f, &task(&f, "p", "B"), &worker);
        } else {
            replace(&mut f);
        }
        f.core.queue.acp_turn(&lead, false).unwrap();
        f.core.deliver().unwrap();
        assert_eq!(lines(&f, &lead), ["canceled"], "by task: {by_task}");
        faults::heal();
        pass(&mut f);
        assert!(!shown(&mut f, &lead).contains(LINE));
        let owners = usize::from(by_task);
        assert_eq!((threads(&f), cards(&f).len()), (1, owners));
    }
}

#[test]
fn an_ask_of_another_room_starts_no_time() {
    let (mut f, lead, worker, _) = led("lx-rooms");
    f.core.queue.acp_turn(&lead, true).unwrap();
    let ask = asks(&mut f, &worker);
    let other = f.session("other", &f.home.join("q"), None);
    let asker = f.session("asker", &f.home.join("wt9"), Some(&other));
    let mut request = send(Some(&other), Some(&log(&f)[0].thread), "Which port?");
    if let Request::RoomSend { ask, .. } = &mut request {
        *ask = true;
    }
    let same = f.call(&asker, request).unwrap().pop().unwrap();
    assert_eq!((&same.id, &same.thread), (&ask, &log(&f)[0].thread));
    assert_eq!(check(&mut f, &other).len(), 1);
    assert_eq!(right(&mut f).delivered, None, "the Lead read nothing");
    assert_eq!(lines(&f, &lead), ["queued"]);
    check(&mut f, &lead);
    assert!(right(&mut f).delivered.is_some());
    reply(&mut f, &lead, &ask, "8080").unwrap();
}

#[test]
fn a_failed_save_gives_the_lead_no_new_three_minutes() {
    for at_once in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-save-{at_once}"));
        f.core.save().unwrap();
        // The save of "attempting" works, the one of "delivered" does not.
        let ask = if at_once {
            faults::fail_save(1);
            asks(&mut f, &worker)
        } else {
            f.core.queue.acp_turn(&lead, true).unwrap();
            let ask = asks(&mut f, &worker);
            f.core.queue.acp_turn(&lead, false).unwrap();
            faults::fail_save(1);
            assert!(f.core.deliver().is_err());
            ask
        };
        assert_eq!(lines(&f, &lead), ["delivered"], "at once: {at_once}");
        // The Mac sleeps before the next check.
        older(&mut f, 4 * MINUTE);
        let late = reply(&mut f, &lead, &ask, "8080").unwrap_err();
        assert!(late.contains("no answer in 3 minutes"), "{late}");
        pass(&mut f);
        assert_eq!(cards(&f).len(), 1);
        assert_eq!(lines(&f, &lead), ["delivered"], "no second line");
    }
}

fn ledger_mode(f: &Fix, mode: u32) {
    let file = f.home.join("ledger.json");
    fs::set_permissions(file, fs::Permissions::from_mode(mode)).unwrap();
}
#[test]
fn a_task_file_that_cannot_be_read_moves_no_question() {
    for restarted in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-tasks-{restarted}"));
        asks(&mut f, &worker);
        if restarted {
            restart(&mut f);
        }
        ledger_mode(&f, 0);
        for _ in 0..2 {
            pass(&mut f);
        }
        assert!(cards(&f).is_empty(), "restarted: {restarted}");
        let ask = newest(&f);
        let said = reply(&mut f, &lead, &ask, "8080").unwrap_err();
        assert!(said.contains("try again"), "{said}");
        ledger_mode(&f, 0o600);
        pass(&mut f);
        assert_eq!((threads(&f), cards(&f).len()), (1, 0));
        let ask = newest(&f);
        reply(&mut f, &lead, &ask, "8080").unwrap();
    }
    // The time of the Lead goes on meanwhile.
    let (mut f, lead, worker, _) = led("lx-tasks-time");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    ledger_mode(&f, 0);
    check(&mut f, &lead);
    assert!(right(&mut f).delivered.is_some());
    older(&mut f, 3 * MINUTE);
    pass(&mut f);
    ledger_mode(&f, 0o600);
    assert_eq!(cards(&f).len(), 1);
}
#[test]
fn a_task_file_that_cannot_be_read_takes_back_only_a_replaced_leads_line() {
    for replaced in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lx-tasks-line-{replaced}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        let ask = asks(&mut f, &worker);
        freeze(&mut f, &worker, &lead);
        if replaced {
            replace(&mut f);
        }
        f.core.queue.acp_turn(&lead, false).unwrap();
        ledger_mode(&f, 0);
        lead_first::before_delivery(&mut f.core);
        let left = if replaced { "canceled" } else { "queued" };
        assert_eq!(lines(&f, &lead), [left]);
        faults::heal();
        pass(&mut f);
        assert!(cards(&f).is_empty(), "replaced: {replaced}");
        ledger_mode(&f, 0o600);
        pass(&mut f);
        assert_eq!((threads(&f), cards(&f).len()), (1, 0));
        assert_eq!(newest(&f) == ask, !replaced);
    }
}
