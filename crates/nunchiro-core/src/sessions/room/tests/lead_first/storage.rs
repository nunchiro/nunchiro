//! The room log is the only stored truth: what a stop, a failed write, a changed Lead or an unreadable log leaves.
use super::refusal::draws;
use super::*;
use crate::room::faults::{self, Fail};

/// The newest message that asks: only its id takes an answer.
pub(super) fn newest(f: &Fix) -> String {
    let asked = log(f).into_iter().rfind(|m| m.kind == Kind::Ask);
    asked.expect("no ask").id
}
pub(super) fn outcomes(f: &Fix) -> Vec<QuestionNote> {
    log(f)
        .iter()
        .filter_map(Message::outcome)
        .cloned()
        .collect()
}
pub(super) fn refused(f: &mut Fix, lead: &str, ask: &str) -> bool {
    reply(f, lead, ask, "8080").is_err()
}
pub(super) fn room_dir(f: &Fix, project: &str) -> PathBuf {
    Log::open(&f.home, &f.home.join(project))
        .dir()
        .to_path_buf()
}
/// The Lead's seat belongs to a bot that leads `p`; no session coordinates it.
fn bot(f: &mut Fix, lead: &str) -> crate::team::Teammate {
    let mate = crate::team::Teammate {
        id: String::new(),
        name: "Boss".into(),
        job: "leads".into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: Some(f.home.join("p")),
        lead: true,
        level: None,
        level_max: None,
        next_level: None,
        agent: None,
    };
    let team = crate::team::Team::open(&f.home);
    let mate = team.save(None, mate).unwrap().pop().unwrap();
    f.core.entries.get_mut(lead).unwrap().meta.teammate = Some(mate.id.clone());
    mate
}

#[test]
fn a_lead_that_changed_away_and_back_is_asked_again() {
    for by_bot in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("ls-back-{by_bot}"));
        let boss = by_bot.then(|| bot(&mut f, &lead));
        let old = asks(&mut f, &worker);
        pass(&mut f);
        if let Some(boss) = boss {
            let team = crate::team::Team::open(&f.home);
            for leads in [false, true] {
                let next = crate::team::Teammate {
                    lead: leads,
                    ..boss.clone()
                };
                team.save(Some(boss.id.clone()), next).unwrap();
            }
        } else {
            let other = f.session("lead2", &f.home.join("p"), None);
            coordinate(&f, "p", &other);
            coordinate(&f, "p", &lead);
        }
        assert!(refused(&mut f, &lead, &old), "the old answer");
        pass(&mut f);
        let new = newest(&f);
        assert_ne!(new, old, "asked again");
        assert!(cards(&f).is_empty());
        assert_eq!(lines(&f, &lead).len(), 2, "one new line");
        let why = reply(&mut f, &lead, &old, "8080").unwrap_err();
        assert!(why.contains(&new), "{why}");
        reply(&mut f, &lead, &new, "9090").unwrap();
        assert_eq!(answers(&f, &worker).len(), 1);
    }
}
#[test]
fn a_line_canceled_by_hand_counts_before_the_lead_read_it() {
    let (mut f, lead, worker, _) = led("ls-hand");
    f.core.queue.acp_turn(&lead, true).unwrap();
    let ask = asks(&mut f, &worker);
    let row = f.core.entries[&lead].meta.send_queue[0].id.clone();
    f.core.finish_send(&lead, &row, "canceled").unwrap();
    check(&mut f, &lead);
    assert!(refused(&mut f, &lead, &ask));
    assert_eq!(cards(&f).len(), 1);
}
#[test]
fn a_pass_reads_no_log() {
    let (mut f, lead, worker, _) = led("ls-many");
    for n in 0..64 {
        let ask = asks_for(&mut f, &worker, &format!("Port {n}?")).unwrap();
        reply(&mut f, &lead, &ask, "ask the owner").unwrap();
    }
    let file = room_dir(&f, "p").join("log.jsonl");
    let file = fs::OpenOptions::new().append(true).open(file);
    let filler: String = (log(&f).len() + 1..=9_990)
        .map(|n| {
            format!(
                "{{\"id\":\"m{n}\",\"kind\":\"message\",\"from\":\"a{n}\",\"to\":\"x\",\"thread\":\"m{n}\",\"body\":\"b\",\"created_by\":\"agent\",\"ts\":1}}\n"
            )
        })
        .collect();
    std::io::Write::write_all(&mut file.unwrap(), filler.as_bytes()).unwrap();
    pass(&mut f);
    assert_eq!(cards(&f).len(), 64);
    let last = asks_for(&mut f, &worker, "The last?").unwrap();
    pass(&mut f);
    faults::READS.set(0);
    for _ in 0..3 {
        f.core.room.lead.checked = None;
        lead_first::pass(&mut f.core);
    }
    assert_eq!(faults::READS.get(), 0);
    reply(&mut f, &lead, &last, "8080").unwrap();
}
#[test]
fn a_refusal_that_was_not_written_leaves_one_card_of_today() {
    let (mut f, lead, worker, _) = led("ls-unsent");
    let payload = words(&new_event(), "Which port?");
    let d = hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    told(&mut f, &worker, payload, false);
    pass(&mut f);
    assert_eq!((questions(&f, &worker), cards(&f).len()), (1, 0));
    assert_eq!(outcomes(&f), [QuestionNote::Withdrawn]);
    assert!(refused(&mut f, &lead, &ask_id(&d)));
}
#[test]
fn a_card_that_cannot_be_saved_leaves_the_question_with_the_lead() {
    let (mut f, lead, worker, _) = led("ls-nocard");
    let payload = words(&new_event(), "Which port?");
    let d = hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    f.core.queue.flush().unwrap();
    let (file, away) = (f.home.join("queue.json"), f.home.join("away"));
    fs::rename(&file, &away).unwrap();
    fs::create_dir(&file).unwrap();
    told(&mut f, &worker, payload, false);
    fs::remove_dir(&file).unwrap();
    fs::rename(&away, &file).unwrap();
    pass(&mut f);
    assert_eq!((questions(&f, &worker), outcomes(&f)), (0, vec![]));
    reply(&mut f, &lead, &ask_id(&d), "9090").unwrap();
    assert_eq!(answers(&f, &worker).len(), 1);
}
#[test]
fn a_closed_worker_keeps_its_task_ask_and_not_its_tool_question() {
    for tool in [false, true] {
        let (mut f, _, worker, task) = led(&format!("ls-closed-{tool}"));
        if tool {
            asks(&mut f, &worker);
        } else {
            task_ask(&mut f, &worker, &task);
        }
        f.core.entries.get_mut(&worker).unwrap().meta.state = SessionState::Closed;
        pass(&mut f);
        let want = if tool {
            (0, QuestionNote::Withdrawn)
        } else {
            (1, QuestionNote::Moved)
        };
        assert_eq!((cards(&f).len(), outcomes(&f)), (want.0, vec![want.1]));
    }
}
#[test]
fn the_same_words_on_the_terminal_end_no_question() {
    for moved in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("ls-words-{moved}"));
        let payload = words(&new_event(), "Which port?");
        let d = hook(&mut f, &worker, "PreToolUse", payload).unwrap();
        if moved {
            let _ = reply(&mut f, &lead, &ask_id(&d), "ask the owner");
        }
        draws(&mut f, &worker, "Which port?");
        for _ in 0..3 {
            pass(&mut f);
        }
        assert_eq!(questions(&f, &worker), 1, "the worker's own dialog");
        assert_eq!(cards(&f).len(), usize::from(moved));
        assert_eq!(refused(&mut f, &lead, &ask_id(&d)), moved);
        assert_eq!(answers(&f, &worker).len(), usize::from(!moved));
    }
}
#[test]
fn a_permission_makes_no_thread() {
    let (mut f, _, worker, _) = led("ls-permission");
    for event in ["PreToolUse", "PermissionRequest"] {
        let mut payload = words(&new_event(), "x");
        payload["tool_name"] = "Bash".into();
        payload["tool_input"] = json!({"command": "rm -r build"});
        hook(&mut f, &worker, event, payload);
    }
    pass(&mut f);
    assert!(!log(&f).iter().any(Message::asked_first));
    assert!(cards(&f).is_empty());
}
#[test]
fn no_lead_leaves_between_the_check_and_the_answer() {
    let (mut f, lead, worker, _) = led("ls-order");
    let boss = bot(&mut f, &lead);
    let ask = asks(&mut f, &worker);
    let (done, gone) = std::sync::mpsc::channel();
    let (home, mut writes) = (f.home.clone(), 0);
    faults::on_write(Some(Box::new(move || {
        writes += 1;
        if writes == 1 {
            let (home, id, done) = (home.clone(), boss.id.clone(), done.clone());
            std::thread::spawn(move || {
                let removed = crate::team::Team::open(&home).remove(&id);
                done.send(removed.is_ok()).unwrap();
            });
            let early = gone.recv_timeout(Duration::from_millis(300));
            assert!(early.is_err(), "the bot left before the answer was written");
        }
    })));
    let got = reply(&mut f, &lead, &ask, "9090");
    faults::on_write(None);
    assert!(got.is_ok());
    assert_eq!(answers(&f, &worker).len(), 1);
}
#[test]
fn a_refused_answer_never_comes_back() {
    for how in [Fail::Torn, Fail::Sync] {
        for stop in [false, true] {
            let (mut f, lead, worker, _) = led(&format!("ls-torn-{how:?}-{stop}"));
            let ask = asks(&mut f, &worker);
            faults::fail(0, 1, how);
            let got = reply(&mut f, &lead, &ask, "8080");
            faults::heal();
            assert!(got.is_err(), "{how:?}");
            f.call(&worker, send(Some(&lead), None, "by the way"))
                .unwrap();
            assert!(answers(&f, &worker).is_empty(), "{how:?}, {stop}");
            if stop {
                restart(&mut f);
                pass(&mut f);
            }
            let ask = newest(&f);
            reply(&mut f, &lead, &ask, "9090").unwrap();
            let got = answers(&f, &worker);
            assert!(got.len() == 1 && got[0].ends_with("> 9090"), "{got:?}");
        }
    }
}
#[test]
fn a_log_that_cannot_be_read_at_the_start_is_asked_again_later() {
    use std::os::unix::fs::PermissionsExt;
    let (mut f, lead, worker, _) = led("ls-unread");
    let old = asks(&mut f, &worker);
    pass(&mut f);
    let file = room_dir(&f, "p").join("log.jsonl");
    let mode = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    restart_over(&mut f, |_| mode(0));
    pass(&mut f);
    assert!(refused(&mut f, &lead, &old));
    mode(0o600);
    pass(&mut f);
    let new = newest(&f);
    assert_ne!(new, old);
    reply(&mut f, &lead, &new, "9090").unwrap();
    assert_eq!(answers(&f, &worker).len(), 1);
}
#[test]
fn a_replaced_leads_line_is_taken_back_and_the_restart_waits_for_the_answer() {
    let (mut f, lead, worker, _) = led("ls-replaced");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    let next = f.session("lead2", &f.home.join("p"), None);
    turn(&mut f, &next);
    coordinate(&f, "p", &next);
    pass(&mut f);
    assert_eq!(lines(&f, &lead), ["canceled"]);
    assert_eq!(lines(&f, &next), ["delivered"]);
    assert_eq!(f.core.exit_blockers(0), 1, "the present Lead has it");
    let ask = newest(&f);
    reply(&mut f, &next, &ask, "9090").unwrap();
    f.core.queue.acp_turn(&lead, false).unwrap();
    turn(&mut f, &worker);
    let idle = |f: &mut Fix| {
        pass(f);
        f.core.exit_blockers(0) == 0
    };
    wait_for("no blocker", &mut || idle(&mut f));
}
#[test]
fn a_restart_waits_for_the_lead_and_not_for_the_owner() {
    let (mut f, lead, worker, _) = led("ls-blockers");
    let ask = asks(&mut f, &worker);
    pass(&mut f);
    assert_eq!(lines(&f, &lead), ["delivered"]);
    assert_eq!(f.core.exit_blockers(0), 1);
    reply(&mut f, &lead, &ask, "ask the owner").unwrap();
    assert_eq!((cards(&f).len(), f.core.exit_blockers(0)), (1, 0));
}
#[test]
fn a_missing_copy_does_not_wait_for_another_question() {
    let (mut f, lead, worker, _) = led("ls-copy");
    let other = f.session("w2", &f.home.join("wt3"), None);
    seat(&f, &task(&f, "p", "Host"), &other);
    let long = asks(&mut f, &worker);
    reply(&mut f, &lead, &long, "ask the owner").unwrap();
    let ask = asks(&mut f, &other);
    let own = room_dir(&f, "wt3");
    fs::write(&own, "in the way").unwrap();
    let _ = reply(&mut f, &lead, &ask, "9090");
    restart(&mut f);
    pass(&mut f);
    assert!(answers(&f, &other).is_empty());
    fs::remove_file(&own).unwrap();
    pass(&mut f);
    assert_eq!(answers(&f, &other).len(), 1);
    assert_eq!(cards(&f).len(), 1, "the other question waits");
}
#[test]
fn what_changed_while_no_core_ran() {
    type Act = fn(&mut Fix, &str, &str);
    let acts: [(&str, Act, usize); 4] = [
        ("task", |f, _, w| seat(f, &task(f, "p", "B"), w), 1),
        ("lead", |f, lead, _| drop(f.core.entries.remove(lead)), 1),
        (
            "closed",
            |f, _, w| f.core.entries.get_mut(w).unwrap().meta.state = SessionState::Closed,
            0,
        ),
        (
            "room",
            |f, lead, _| {
                let next = f.session("lead2", &f.home.join("wt9"), None);
                let _ = lead;
                turn(f, &next);
                coordinate(f, "p", &next);
            },
            1,
        ),
    ];
    for (name, act, owners) in acts {
        let (mut f, lead, worker, _) = led(&format!("ls-gone-{name}"));
        let ask = asks(&mut f, &worker);
        pass(&mut f);
        restart(&mut f);
        act(&mut f, &lead, &worker);
        pass(&mut f);
        assert_eq!(cards(&f).len(), owners, "{name}");
        if f.core.entries.contains_key(&lead) {
            assert!(refused(&mut f, &lead, &ask), "{name}");
        }
    }
}
#[test]
fn a_fourth_delivery_is_the_owners() {
    let (mut f, lead, worker, _) = led("ls-four");
    let first = asks(&mut f, &worker);
    let mut seen = vec![first];
    let other = f.session("lead2", &f.home.join("p"), None);
    for n in 2..=4 {
        pass(&mut f);
        coordinate(&f, "p", &other);
        coordinate(&f, "p", &lead);
        pass(&mut f);
        assert_eq!(cards(&f).len(), usize::from(n == 4), "delivery {n}");
        seen.push(newest(&f));
    }
    seen.dedup();
    assert_eq!(seen.len(), 3);
    assert_eq!(outcomes(&f).last(), Some(&QuestionNote::Moved));
}
#[test]
fn a_wall_clock_that_was_set_changes_nothing() {
    for (n, hours) in [-24i64, 24].into_iter().enumerate() {
        let (mut f, lead, worker, _) = led(&format!("ls-wall-{n}"));
        asks(&mut f, &worker);
        pass(&mut f);
        let dir = room_dir(&f, "p");
        restart_over(&mut f, |_| {
            let file = dir.join("log.jsonl");
            let text = fs::read_to_string(&file).unwrap();
            let now = queue::now_ms() as i64 + hours * 3_600_000;
            let mut parts = text.split("\"ts\":");
            let mut out = parts.next().unwrap().to_string();
            for part in parts {
                let end = part.find(|c: char| !c.is_ascii_digit()).unwrap();
                out += &format!("\"ts\":{now}{}", &part[end..]);
            }
            fs::write(&file, out).unwrap();
        });
        pass(&mut f);
        assert!(cards(&f).is_empty(), "{hours} hours");
        let ask = newest(&f);
        reply(&mut f, &lead, &ask, "9090").unwrap();
        assert_eq!(answers(&f, &worker).len(), 1);
    }
}
/// The write of a step fails once, in each way: one way to one answer is left.
fn failing(name: &str, act: impl Fn(&mut Fix, &str, &str), ways: &[&str]) {
    for how in [Fail::Torn, Fail::Sync] {
        for stop in [false, true] {
            let (mut f, lead, worker, _) = led(&format!("ls-each-{name}-{how:?}-{stop}"));
            if name != "ask" {
                asks(&mut f, &worker);
                pass(&mut f);
            }
            if name == "owner" {
                let ask = newest(&f);
                reply(&mut f, &lead, &ask, "ask the owner").unwrap();
            }
            faults::fail(0, 1, how);
            act(&mut f, &lead, &worker);
            faults::heal();
            if stop {
                restart(&mut f);
            }
            let way = crash::one_way(&mut f, &lead, &worker);
            assert!(ways.contains(&way), "{name} {how:?} {stop}: {way}");
        }
    }
}
#[test]
fn a_failed_write_of_the_question_is_todays_path() {
    let act = |f: &mut Fix, _: &str, worker: &str| {
        assert_eq!(asks_for(f, worker, "Which port?"), None);
    };
    failing("ask", act, &["worker"]);
}
#[test]
fn a_failed_write_of_a_question_asked_again_leaves_it_with_the_lead() {
    let act = |f: &mut Fix, lead: &str, _: &str| {
        let other = f.session("lead2", &f.home.join("p"), None);
        coordinate(f, "p", &other);
        coordinate(f, "p", lead);
        pass(f);
    };
    failing("again", act, &["lead"]);
}
#[test]
fn a_failed_write_of_a_move_loses_no_question() {
    let act = |f: &mut Fix, lead: &str, _: &str| {
        let ask = newest(f);
        assert!(reply(f, lead, &ask, "ask the owner").is_err());
    };
    // Only a stop forgets that the Lead gave it away.
    failing("move", act, &["owner", "lead"]);
}
#[test]
fn a_failed_write_of_the_leads_answer_is_no_answer() {
    let act = |f: &mut Fix, lead: &str, _: &str| {
        let ask = newest(f);
        assert!(reply(f, lead, &ask, "8080").is_err());
    };
    failing("lead", act, &["lead"]);
}
#[test]
fn a_failed_write_of_the_owners_answer_keeps_the_card() {
    let act = |f: &mut Fix, _: &str, _: &str| {
        let card = cards(f)[0].0.clone();
        assert!(owner(f, &card, Answer::Choose { index: 1 }).is_err());
    };
    failing("owner", act, &["owner"]);
}
/// The failed line stays in the log and cannot be cut off: nothing happens to its question until it can.
#[test]
fn a_log_that_cannot_be_cut_back_freezes_its_questions() {
    let (mut f, lead, worker, _) = led("ls-stuck");
    let ask = asks(&mut f, &worker);
    pass(&mut f);
    faults::fail(0, usize::MAX, Fail::Stuck);
    for _ in 0..2 {
        let refused = reply(&mut f, &lead, &ask, "8080").unwrap_err();
        assert!(refused.contains("not certain, check again"), "{refused}");
        assert!(f.call(&worker, send(Some(&lead), None, "hi")).is_err());
        pass(&mut f);
        assert_eq!((log(&f).len(), cards(&f).len()), (1, 0));
        assert!(answers(&f, &worker).is_empty());
    }
    faults::heal();
    reply(&mut f, &lead, &ask, "9090").unwrap();
    let got = answers(&f, &worker);
    assert!(got.len() == 1 && got[0].ends_with("> 9090"), "{got:?}");
}
#[test]
fn a_question_follows_its_project_to_another_folder() {
    let (mut f, lead, worker, _) = led("ls-located");
    let ask = asks(&mut f, &worker);
    reply(&mut f, &lead, &ask, "ask the owner").unwrap();
    f.core.entries.get_mut(&lead).unwrap().meta.state = SessionState::Exited;
    let [from, to] = ["p", "p2"].map(|p| f.home.join(p).to_string_lossy().into_owned());
    fs::create_dir_all(&to).unwrap();
    unlocked(&mut f, |core| {
        crate::sessions::locate::serve(core, &from, &to)
    })
    .unwrap();
    pass(&mut f);
    let shown = cards(&f);
    assert_eq!(shown.len(), 1);
    owner(&mut f, &shown[0].0, Answer::Choose { index: 1 }).unwrap();
    let moved = Log::open(&f.home, &f.home.join("p2")).read().unwrap();
    assert!(moved.last().unwrap().body.ends_with("> 9090"));
    assert!(log(&f).is_empty() && answers(&f, &worker).len() == 1);
}
#[test]
fn a_question_asked_before_its_log_was_folded_is_listed_once() {
    let (mut f, _, worker, _) = led("ls-twice");
    asks(&mut f, &worker);
    f.core.room.lead.unread = vec![f.home.join("room")];
    pass(&mut f);
    assert_eq!(f.core.room.lead.list.len(), 1);
}
