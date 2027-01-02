//! Coordinator turnover (team/turnover.rs): counting turns, the handoff check, the card's answers, the fresh session.
use super::*;
use crate::team::turnover::{self, How, Turnover};

/// The id of the one open task in `proj`.
pub(super) fn task_id(home: &Path, proj: &Path) -> String {
    let all = crate::ledger::Ledger::open(home).list().unwrap();
    let open: Vec<_> = all
        .iter()
        .filter(|t| t.place == proj && t.closed.is_none())
        .collect();
    assert_eq!(open.len(), 1);
    open[0].id.clone()
}
pub(super) fn task(home: &Path, proj: &Path, lead: &str, title: &str) -> crate::ledger::Task {
    crate::ledger::Ledger::open(home)
        .make(proj, Some(lead), title, &[], false, 1)
        .unwrap()
        .0
}

#[test]
fn the_check_needs_a_fresh_note_naming_every_open_task() {
    let (home, proj) = (home(), self::home());
    let open = [
        task(&home, &proj, "lead", "Japanese and Korean"),
        task(&home, &proj, "lead", "the 100 ms check"),
    ];
    let note = proj.join("handoff.md");
    // No note yet: not written, and every task is missing.
    let c = turnover::check(&note, 0, &open);
    assert!(!c.passed() && c.written.is_none() && c.missing.len() == 2);
    // One task by its id, the other by its title in another case.
    fs::write(
        &note,
        format!("- {}: in review\n- THE 100 MS CHECK waits\n", open[0].id),
    )
    .unwrap();
    let c = turnover::check(&note, 0, &open);
    assert!(c.passed(), "{c:?}");
    // A note older than the ask is not written, whatever it holds.
    let later = crate::queue::now_ms() + 60_000;
    let c = turnover::check(&note, later, &open);
    assert!(!c.passed() && c.written.is_none() && c.missing.len() == 2);
    // One task left out.
    fs::write(&note, "Japanese and Korean: with Search index\n").unwrap();
    let c = turnover::check(&note, 0, &open);
    assert!(!c.passed() && c.written.is_some());
    assert_eq!(
        c.missing
            .iter()
            .map(|t| t.title.as_str())
            .collect::<Vec<_>>(),
        ["the 100 ms check"]
    );
    // No open task: a fresh note passes on its own.
    assert!(turnover::check(&note, 0, &[]).passed());
    // An id counts as a whole word only: t12 is not t1; punctuation and line ends bound it.
    let mut t1 = open[0].clone();
    t1.id = "t1".into();
    t1.title = "first".into();
    fs::write(&note, "t12 and xt1 and t1x and t1-b\n").unwrap();
    assert!(!turnover::check(&note, 0, std::slice::from_ref(&t1)).passed());
    fs::write(&note, "done: (t1).\n").unwrap();
    assert!(turnover::check(&note, 0, std::slice::from_ref(&t1)).passed());
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// `until`, and on a timeout the sessions and what the fake agents received last, so a slow pass under load says
/// where it stood.
fn until_logged(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    log: &Path,
    what: &str,
    done: impl Fn() -> bool,
) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !done() {
        if std::time::Instant::now() >= end {
            let logged = fs::read_to_string(log).unwrap_or_default();
            let tail: String = logged
                .chars()
                .rev()
                .take(3000)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let sessions = match reg.lock().map(|mut s| s.handle(crate::api::Request::Session(crate::api::SessionReq::List))) {
                Ok(Ok(crate::api::Reply::Snapshot { sessions, .. })) => sessions
                    .iter()
                    .map(|s| {
                        let a = &s.attention;
                        let queued: Vec<String> = s
                            .send_queue
                            .iter()
                            .map(|q| format!("{} ({:.40})", q.status, q.content))
                            .collect();
                        format!(
                            "{} {} {:?} working={} waiting={} turns={} queued={queued:?} waits={:?}",
                            s.id, s.label, s.state, a.working, a.waiting, a.completion_seq, s.send_waits
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            panic!("{what}\n-- sessions --\n{sessions}\n-- agent log (tail) --\n{tail}");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Runs `how` on its own thread, writes `note` once the old session got its ask (`asked` in its log), lets that turn
/// end, and returns what the turnover did.
pub(super) fn turn_over(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    log: &Path,
    how: How,
    asked: &str,
    note: &str,
    proj: &Path,
) -> Result<Option<Opened>, String> {
    std::thread::scope(|s| {
        let run = s.spawn(|| turnover::run(reg, proj, how, std::time::Duration::from_secs(30)));
        until_logged(reg, log, "the old session got the ask", || {
            fs::read_to_string(log).unwrap_or_default().contains(asked)
        });
        let file = proj.join(turnover::NOTE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, note).unwrap();
        fs::write(log.with_extension("log.go"), "").unwrap();
        run.join().unwrap()
    })
}

#[test]
fn a_passed_check_hands_the_seat_to_a_fresh_session_with_the_note() {
    use crate::api::SessionState;
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (id, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &id, "Japanese and Korean");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = open_seat(&reg, &id, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            reg.lock().unwrap().seat_idle(&old)
        });
        let note = format!("Open: {} is with Search index.\n", open.id);
        let fresh = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj)
            .unwrap()
            .expect("the check passed");
        assert_ne!(fresh.session.id, old);
        assert_eq!(
            reg.lock().unwrap().seat_of(&id),
            Some(fresh.session.id.clone()),
            "same seat, new session"
        );
        let state = reg.lock().unwrap().session_of(&old).unwrap().state;
        assert_ne!(state, SessionState::Running, "the old session stopped");
        assert!(turnover::shown(&home, &old).is_none());
        assert!(matches!(
            turnover::shown(&home, &fresh.session.id),
            Some(Turnover::TookOver { turn: 1, anyway: false, note: n, .. }) if n.contains(&open.id)
        ));
        // The fresh session's first prompt carries the checked note.
        until("the fresh session got the note", || {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            logged.contains("You take over")
                && logged.contains(&format!("Open: {} is with Search index.", open.id))
        });
        let row = reg.lock().unwrap().session_of(&fresh.session.id).unwrap();
        assert_eq!(
            row.turnover,
            turnover::shown(&home, &fresh.session.id),
            "the window's row shows it"
        );
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

#[test]
fn a_failed_check_waits_and_finish_the_note_checks_again() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (id, log) = fake_lead(&home, &proj, ", \"held\"");
    let named = task(&home, &proj, &id, "Japanese and Korean");
    let left = task(&home, &proj, &id, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = open_seat(&reg, &id, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            reg.lock().unwrap().seat_idle(&old)
        });
        // Start anyway and Finish answer only a failed check.
        assert!(
            turnover::run(&reg, &proj, How::Finish, std::time::Duration::from_secs(1)).is_err()
        );
        let first = format!("{}: Japanese and Korean\n", named.id);
        let out = turn_over(&reg, &log, How::Now, "starting a new Lead", &first, &proj).unwrap();
        assert!(out.is_none(), "the check failed");
        assert_eq!(
            reg.lock().unwrap().seat_of(&id),
            Some(old.clone()),
            "the old session still waits"
        );
        let Some(Turnover::Failed {
            missing,
            written,
            note,
            ..
        }) = turnover::shown(&home, &old)
        else {
            panic!("a failed card: {:?}", turnover::shown(&home, &old));
        };
        assert_eq!(missing, ["the 100 ms check"]);
        assert!(written.is_some() && note.contains("Japanese and Korean"));
        // Ask it to finish the note: the missing task goes to the old session by id and title, then the check again.
        let both = format!("{first}{}: the 100 ms check\n", left.id);
        let asked = format!("not named in it: {} (the 100 ms check)", left.id);
        let fresh = turn_over(&reg, &log, How::Finish, &asked, &both, &proj)
            .unwrap()
            .expect("passed after finishing");
        assert_eq!(reg.lock().unwrap().seat_of(&id), Some(fresh.session.id));
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

#[test]
fn start_anyway_takes_over_past_a_failed_check() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (id, log) = fake_lead(&home, &proj, ", \"held\"");
    task(&home, &proj, &id, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = open_seat(&reg, &id, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            reg.lock().unwrap().seat_idle(&old)
        });
        let out = turn_over(
            &reg,
            &log,
            How::Now,
            "starting a new Lead",
            "nothing\n",
            &proj,
        )
        .unwrap();
        assert!(out.is_none());
        let fresh = turnover::run(&reg, &proj, How::Anyway, std::time::Duration::from_secs(1))
            .unwrap()
            .expect("started anyway");
        // Told what failed, never that the note was checked.
        let missing = task_id(&home, &proj);
        until("the fresh session was told what failed", || {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            logged.contains(&format!(
                "these tasks were not in the note: {missing} (the 100 ms check)"
            )) && !logged.contains("as Nunchiro checked it")
        });
        assert_eq!(
            reg.lock().unwrap().seat_of(&id),
            Some(fresh.session.id.clone())
        );
        assert!(matches!(
            turnover::shown(&home, &fresh.session.id),
            Some(Turnover::TookOver { anyway: true, .. })
        ));
        assert!(turnover::shown(&home, &old).is_none());
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// A plain ACP session in `proj` on the fake agent (no bot), past its first turn.
pub(super) fn plain_session(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    proj: &Path,
    label: &str,
) -> String {
    let start = crate::api::StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: proj.to_path_buf(),
        worktree: false,
        label: label.into(),
        args: vec!["fake".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = reg
        .lock()
        .unwrap()
        .launch_as(None, start, false)
        .unwrap()
        .owner_start();
    let mut launch = launch.prepare().unwrap();
    let id = reg.lock().unwrap().start(&launch).unwrap().id;
    launch.committed = true;
    reg.lock()
        .unwrap()
        .prompt_as_user(&id, "say:hello".into())
        .unwrap();
    // The fake agents of this home share one log (`fake_lead`).
    let log = reg.lock().unwrap().home().join("agent.log");
    until_logged(reg, &log, &format!("{label}: its first turn ended"), || {
        reg.lock().unwrap().seat_idle(&id)
    });
    id
}
/// `plain_session`, made the place's coordinator by the user.
pub(super) fn plain_coordinator(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    proj: &Path,
) -> String {
    let id = plain_session(reg, proj, "Settings search");
    name_coordinator(home, proj, &id);
    id
}
/// Links a `plain_session` worker (whose first turn already ended) to `parent` and drains the resulting
/// `wake_parents` turn so the background `ticking` loop cannot make `parent` busy mid-assertion.
fn attach_settled_worker(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    worker: &str,
    parent: &str,
) {
    let before = {
        let mut s = reg.lock().unwrap();
        let seq = s.queue.attention(parent).completion_seq;
        s.seat_parent(worker, parent).unwrap();
        let _ = s.tick();
        seq
    };
    until("the worker's initial wake settled on its parent", || {
        let s = reg.lock().unwrap();
        s.queue.attention(parent).completion_seq > before && s.seat_idle(parent)
    });
}
pub(super) fn name_coordinator(home: &Path, proj: &Path, id: &str) {
    let ledger = crate::ledger::Ledger::open(home);
    ledger
        .lead_change(proj, None, Some(id), |p| {
            p.coordinator = Some(id.to_string());
            Ok(())
        })
        .unwrap();
}
/// The place's open task's lead, the session that lead key opens, and the coordinator record.
pub(super) fn work_of(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    proj: &Path,
) -> (String, Option<String>, Option<String>, Option<String>) {
    let lead = crate::ledger::Ledger::open(home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.place == proj && t.closed.is_none())
        .and_then(|t| t.lead)
        .unwrap();
    let seat = reg.lock().unwrap().seat_of(&lead);
    let place = crate::ledger::Ledger::open(home).place(proj);
    (lead, seat, place.coordinator, place.coordinator_gone)
}
pub(super) fn cleanup(
    reg: std::sync::Mutex<crate::sessions::Sessions>,
    home: PathBuf,
    proj: PathBuf,
) {
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    turnover::forget(&home);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// A seat's model and thinking level asked after its agent's handshake already ended (a fast agent answers before
/// the start asks, as under load): applied at once, so its next prompt still goes instead of waiting for good.
#[test]
fn seat_wants_after_the_handshake_hold_no_prompt() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, log) = fake_lead(&home, &proj, "");
    fs::write(home.join("ledger.json"), r#"{"version":1,"tasks":[]}"#).unwrap();
    for half in ["prepare", "finish"] {
        crate::database::move_home(&home, half).unwrap();
    }
    let running = crate::database::start(&home).unwrap();
    let store = crate::database::of(&home).unwrap().unwrap();
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let id = plain_session(&reg, &proj, "Fast agent");
        let (model, effort, turns) = {
            let mut sessions = reg.lock().unwrap();
            let s = sessions.session_of(&id).unwrap();
            (s.model, s.effort, s.attention.completion_seq)
        };
        assert!(model.is_some(), "the fake agent lists a model");
        reg.lock()
            .unwrap()
            .seat_wants(&id, model.clone(), effort.clone());
        // The history knows what the start asked for: its task gets this row.
        let start = crate::ledger::steps::known_run(&store, &id).remove(0);
        assert_eq!(start["model"], serde_json::json!(model));
        assert_eq!(start["effort"], serde_json::json!(effort));
        reg.lock()
            .unwrap()
            .prompt_as_user(&id, "say:again".into())
            .unwrap();
        until_logged(&reg, &log, "the prompt after the wants went", || {
            reg.lock()
                .unwrap()
                .session_of(&id)
                .is_ok_and(|s| s.attention.completion_seq > turns)
        });
    });
    let _ = reg.lock().unwrap().stop();
    drop((reg, store, running));
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// The coordinator the user named (a session, no bot): a passed check starts a new session of the same agent with the
/// note; the role, its tasks and its workers move to it; the old one stops, leaving no "coordinator gone".
#[test]
fn a_named_coordinator_session_hands_its_role_tasks_and_workers_over() {
    use crate::api::SessionState;
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        let worker = plain_session(&reg, &proj, "Builder · check");
        attach_settled_worker(&reg, &worker, &old);
        assert_eq!(work_of(&reg, &home, &proj).0, old);
        let note = format!("{}: the 100 ms check is next\n", open.id);
        let fresh = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj)
            .unwrap()
            .expect("the check passed");
        let new = fresh.session.id.clone();
        assert_ne!(new, old);
        assert_eq!(
            fresh.session.acp_agent.as_deref(),
            Some("fake"),
            "the same agent"
        );
        // The task's lead is the new session, and its lead key opens it (advance's nudges and wakes go there).
        assert_eq!(
            work_of(&reg, &home, &proj),
            (new.clone(), Some(new.clone()), Some(new.clone()), None)
        );
        until("the worker's wake lines reach the new session", || {
            let row = reg.lock().unwrap().session_of(&worker).unwrap();
            row.parent.as_deref() == Some(new.as_str())
        });
        let state = reg.lock().unwrap().session_of(&old).unwrap().state;
        assert_eq!(state, SessionState::Running, "the user closes it");
        until_logged(&reg, &log, "the new session got the note", || {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            logged.contains("takes over as the coordinator")
                && logged.contains(&format!("{}: the 100 ms check is next", open.id))
                && !logged.contains("turn budget")
        });
    });
    cleanup(reg, home, proj);
}

/// A bot that does not lead its place, named as the coordinator: its new seat coordinates on, with the tasks, and its
/// old seat's close leaves no "coordinator gone".
#[test]
fn a_named_bot_seat_coordinates_on_through_its_new_seat() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let bot = Teammate {
        kind: AgentKind::Acp,
        agent: Some("fake".into()),
        lead: false,
        ..mate("Helper", Some(proj.clone()))
    };
    let bot = Team::open(&home)
        .save(None, bot)
        .unwrap()
        .into_iter()
        .find(|t| t.name == "Helper")
        .unwrap()
        .id;
    let open = task(&home, &proj, "x", "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = open_seat(&reg, &bot, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            reg.lock().unwrap().seat_idle(&old)
        });
        name_coordinator(&home, &proj, &old);
        let note = format!("{}\n", open.id);
        let fresh = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj)
            .unwrap()
            .expect("the check passed");
        let new = fresh.session.id;
        assert_eq!(
            reg.lock().unwrap().seat_of(&bot),
            Some(new.clone()),
            "the same bot"
        );
        assert_eq!(
            work_of(&reg, &home, &proj),
            (new.clone(), Some(new.clone()), Some(new), None)
        );
    });
    cleanup(reg, home, proj);
}

/// A failed card is kept on disk: after a core restart the window's row shows it again, not asked anew.
#[test]
fn a_failed_card_comes_back_after_a_restart() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (id, log) = fake_lead(&home, &proj, ", \"held\"");
    task(&home, &proj, &id, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let old = ticking(&reg, || {
        let old = open_seat(&reg, &id, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            reg.lock().unwrap().seat_idle(&old)
        });
        let out = turn_over(
            &reg,
            &log,
            How::Now,
            "starting a new Lead",
            "nothing\n",
            &proj,
        )
        .unwrap();
        assert!(out.is_none());
        old
    });
    let card = turnover::shown(&home, &old);
    assert!(matches!(card, Some(Turnover::Failed { .. })));
    reg.lock().unwrap().stop().unwrap();
    drop(reg);
    turnover::forget(&home);
    let mut reg = Sessions::open(&home).unwrap();
    assert_eq!(
        reg.session_of(&old).unwrap().turnover,
        card,
        "the window's row, read back from the core's home"
    );
    drop(reg);
    turnover::forget(&home);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// The coordinator's brief names no turn budget and no context share, whatever an older version stored.
#[test]
fn the_brief_names_no_limit_of_the_lead() {
    let (home, proj) = (home(), self::home());
    let (id, _log) = fake_lead(&home, &proj, "");
    let brief = || {
        Team::open(&home)
            .brief_seat(&id, None, crate::home_lock::Mode::Ask)
            .unwrap()
            .2
    };
    let clean =
        |brief: String| !brief.contains("turn budget") && !brief.contains("% of your context");
    assert!(clean(brief()));
    crate::ledger::Ledger::open(&home)
        .set_rule(&proj, |p| {
            (p.turn_budget, p.context_handover) = (300, 60);
            Ok(())
        })
        .unwrap();
    assert!(clean(brief()));
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// No Lead is replaced without a press: a coordinator past an old turn budget, with an old context share stored too,
/// goes on turn after turn; the loop shows no card, asks for no note and starts nothing, and the values stay stored.
#[test]
fn old_stored_limits_never_replace_a_lead() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        let ledger = crate::ledger::Ledger::open(&home);
        ledger
            .set_rule(&proj, |p| {
                p.turn_budget = 1;
                p.context_handover = 50;
                Ok(())
            })
            .unwrap();
        for n in 2..=4 {
            turnover::look_now(&home);
            turnover::watch(&reg);
            assert_eq!(turnover::shown(&home, &old), None, "before turn {n}");
            reg.lock()
                .unwrap()
                .prompt_as_user(&old, format!("say:turn {n}"))
                .unwrap();
            until("the turn ended", || {
                let s = reg.lock().unwrap();
                s.queue.attention(&old).completion_seq == n && s.seat_idle(&old)
            });
        }
        assert!(
            !fs::read_to_string(&log)
                .unwrap()
                .contains(".scratch/lead/handoff.md"),
            "no note was asked for"
        );
        let place = ledger.place(&proj);
        assert_eq!(place.coordinator.as_deref(), Some(old.as_str()));
        assert_eq!((place.turn_budget, place.context_handover), (1, 50));
    });
    let reg = std::sync::Arc::try_unwrap(reg).ok().unwrap();
    cleanup(reg, home, proj);
}

/// A state file of an older version: its past-budget card is dropped, its raised budgets and context times stay in the
/// file as they are (an older version reads them again), also when Keep answers a failed start.
#[test]
fn an_older_state_file_loses_only_its_past_budget_card() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, _log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        turnover::forget(&home);
        let file = home.join("turnover.json");
        fs::write(
            &file,
            serde_json::json!({
                "shown": {
                    "gone": { "state": "past", "turn": 3, "budget": 2 },
                    old.as_str(): { "state": "start_failed", "turn": 3, "asked": 1, "at": 2, "reason": "x", "anyway": false },
                },
                "kept": { old.as_str(): 7 },
                "context_at": { "/some/place": 9 },
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(turnover::shown(&home, "gone"), None);
        assert!(matches!(
            turnover::shown(&home, &old),
            Some(Turnover::StartFailed { .. })
        ));
        turnover::window(&reg, &old, How::Keep).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "shown": {},
                "kept": { old.as_str(): 7 },
                "context_at": { "/some/place": 9 },
            })
        );
    });
    cleanup(reg, home, proj);
}

/// The window's ask comes only from the session that coordinates its place.
#[test]
fn the_window_asks_a_turnover_only_of_the_coordinator() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, _log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let _coordinator = plain_coordinator(&reg, &home, &proj);
        let other = plain_session(&reg, &proj, "Search index");
        let refused = turnover::window(&reg, &other, How::Now).err().unwrap();
        assert_eq!(refused, "that session does not coordinate its project");
        assert!(turnover::shown(&home, &other).is_none());
    });
    cleanup(reg, home, proj);
}

/// A fresh start that fails is asked nothing again: its card offers Retry and Keep, the loop leaves it up, nothing is
/// left behind, and Retry takes over once the start works. A closed session's card goes.
#[test]
fn a_failed_start_waits_for_the_user() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let asks = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .matches("starting a new Lead")
            .count()
    };
    let pass = || {
        turnover::look_now(&home); // the loop looks every 2 s per core: a pass here is the next look, at once
        turnover::watch(&reg);
    };
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        // The agent can no longer start (its entry changed, so it is not approved): the fresh start fails.
        let agents = fs::read_to_string(home.join("agents.toml")).unwrap();
        fs::write(
            home.join("agents.toml"),
            agents.replace("\"held\"]", "\"held\", \"x\"]"),
        )
        .unwrap();
        let note = format!("{}\n", open.id);
        let out = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj).unwrap();
        assert!(out.is_none());
        assert!(matches!(
            turnover::shown(&home, &old),
            Some(Turnover::StartFailed { .. })
        ));
        for _ in 0..2 {
            pass();
        }
        assert_eq!(asks(), 1, "a failed start asks nothing again");
        let rows = |reg: &std::sync::Mutex<Sessions>| match reg
            .lock()
            .unwrap()
            .snapshot(&crate::queue::view::Device::MAC)
            .unwrap()
        {
            Reply::Snapshot { sessions, .. } => sessions
                .into_iter()
                .filter(|s| s.project == proj && s.state != crate::api::SessionState::Closed)
                .map(|s| s.id)
                .collect::<Vec<_>>(),
            _ => vec![],
        };
        assert_eq!(rows(&reg), vec![old.clone()], "nothing left behind");
        assert_eq!(
            crate::ledger::Ledger::open(&home).coordinator(&proj),
            Some(old.clone())
        );
        // Retry once the agent starts again: the fresh session takes over.
        fs::write(home.join("agents.toml"), agents).unwrap();
        let fresh = turnover::window(&reg, &old, How::Retry).unwrap();
        let Reply::TeamOpened { session, .. } = fresh else {
            panic!("no takeover: {:?}", turnover::shown(&home, &old));
        };
        assert_eq!(
            crate::ledger::Ledger::open(&home).coordinator(&proj),
            Some(session.id.clone())
        );
        assert_eq!(asks(), 1);
        // A card of a session that closed goes at the next pass.
        let closed = plain_session(&reg, &proj, "Gone");
        name_coordinator(&home, &proj, &closed);
        let card = turn_over(
            &reg,
            &log,
            How::Now,
            "starting a new Lead",
            "nothing\n",
            &proj,
        )
        .unwrap();
        assert!(
            card.is_none()
                && matches!(
                    turnover::shown(&home, &closed),
                    Some(Turnover::Failed { .. })
                )
        );
        reg.lock().unwrap().close(&closed, true, false).unwrap();
        pass();
        assert_eq!(turnover::shown(&home, &closed), None);
    });
    let reg = std::sync::Arc::try_unwrap(reg).ok().unwrap();
    cleanup(reg, home, proj);
}

/// The agent of the fresh session is missing: the card of the old one names it.
#[test]
fn a_fresh_start_that_finds_no_agent_says_which_one() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        let list = home.join("agents.toml");
        let agents = fs::read_to_string(&list).unwrap();
        fs::write(
            &list,
            agents.replace("/usr/bin/python3", "/nonexistent/agent"),
        )
        .unwrap();
        let hash = crate::approval::agent_status(&home, "fake").unwrap().hash;
        crate::approval::grant_agent(&home, "fake", &hash).unwrap();
        let note = format!("{}\n", open.id);
        let out = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj).unwrap();
        assert!(out.is_none());
        let Some(Turnover::StartFailed { reason, .. }) = turnover::shown(&home, &old) else {
            panic!("a failed start: {:?}", turnover::shown(&home, &old));
        };
        let missing = "the fresh session did not start: fake is not installed.";
        assert_eq!(reason, missing);
    });
    cleanup(reg, home, proj);
}

/// The fresh session starts through the window's own Start (`http::start_like_window`), so a memory-pressure hold
/// applies: it is shown on the old session ("held") and never passed, the old session keeps coordinating, and once
/// the hold ends the fresh session takes over. The pressure is faked by env (a file), so the check runs in a child of
/// this test binary (no other test reads it).
#[test]
fn a_held_fresh_start_is_shown_and_waited_out() {
    let level =
        std::env::temp_dir().join(format!("nunchiro-pressure-{}", store::new_id().unwrap()));
    fs::write(&level, "4").unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "team::tests::turnover::held_start_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NUNCHIRO_TEST_MEMORY_PRESSURE", &level)
        .env("NUNCHIRO_TURNOVER_HELD_CHILD", "1")
        .output()
        .unwrap();
    let _ = fs::remove_file(&level);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("held, then took over"), "{text}");
}
#[test]
fn held_start_child() {
    let Some(level) = std::env::var_os("NUNCHIRO_TEST_MEMORY_PRESSURE")
        .filter(|_| std::env::var_os("NUNCHIRO_TURNOVER_HELD_CHILD").is_some())
    else {
        return; // only the child of `a_held_fresh_start_is_shown_and_waited_out` runs it
    };
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        let fresh = std::thread::scope(|s| {
            let run = s
                .spawn(|| turnover::run(&reg, &proj, How::Now, std::time::Duration::from_secs(30)));
            until("the old session got the ask", || {
                fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains("starting a new Lead")
            });
            let file = proj.join(turnover::NOTE);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, format!("{}\n", open.id)).unwrap();
            fs::write(log.with_extension("log.go"), "").unwrap();
            until("the hold is shown", || {
                matches!(
                    turnover::shown(&home, &old),
                    Some(Turnover::Held { turn: 1, .. })
                )
            });
            assert_eq!(
                crate::ledger::Ledger::open(&home).coordinator(&proj),
                Some(old.clone())
            );
            assert_eq!(
                reg.lock().unwrap().session_of(&old).unwrap().state,
                crate::api::SessionState::Running,
                "the old session still coordinates"
            );
            assert!(
                !fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains("takes over as the coordinator")
            );
            // The hold ends: the fresh session takes over at the next try.
            fs::write(&level, "1").unwrap();
            run.join()
                .unwrap()
                .unwrap()
                .expect("took over after the hold")
        });
        assert_eq!(
            crate::ledger::Ledger::open(&home).coordinator(&proj),
            Some(fresh.session.id)
        );
        assert!(turnover::shown(&home, &old).is_none());
        println!("held, then took over");
    });
    cleanup(reg, home, proj);
}

/// An approved, switched-on plugin whose check refuses every new session (`session.start.before`, refuse on error).
fn refusing_gate(home: &Path) {
    let dir = home.join("plugins/gatekeep");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("plugin.toml"),
        "id = \"gatekeep\"\nname = \"Gatekeep\"\nversion = \"1.0.0\"\nabout = \"Refuses new sessions.\"\n\n[[gate]]\nname = \"start\"\non = \"session.start.before\"\ncommand = [\"/bin/sh\", \"gate.sh\"]\non_error = \"refuse\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("gate.sh"),
        "printf '{\"allow\": false, \"reason\": \"no new sessions today\"}\\n'\n",
    )
    .unwrap();
    let view = crate::approval::status(home, "plugin:gatekeep").unwrap();
    crate::approval::grant(
        home,
        "plugin:gatekeep",
        crate::approval::Level::Read,
        &view.hash,
    )
    .unwrap();
    fs::write(home.join("plugins.json"), "{\"on\":[\"gatekeep\"]}").unwrap();
    let settings = home.join("settings.json");
    let mut v: serde_json::Value = fs::read(&settings)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    v["script_widgets"] = true.into();
    fs::write(&settings, v.to_string()).unwrap();
}

/// A plugin's check that refuses the fresh start is a failed start like any other: one ask, then the card with the
/// plugin's reason, and the old session keeps coordinating; the loop asks nothing again.
#[test]
fn a_refusing_start_check_shows_the_failed_start_card_after_one_ask() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let asks = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .matches("starting a new Lead")
            .count()
    };
    let pass = || {
        turnover::look_now(&home);
        turnover::watch(&reg);
    };
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        refusing_gate(&home);
        let note = format!("{}\n", open.id);
        let out = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj).unwrap();
        assert!(out.is_none());
        let Some(Turnover::StartFailed { reason, .. }) = turnover::shown(&home, &old) else {
            unreachable!()
        };
        assert!(reason.contains("Gatekeep"), "the plugin's reason: {reason}");
        for _ in 0..3 {
            pass();
        }
        assert_eq!(asks(), 1, "asked once");
        assert!(matches!(
            turnover::shown(&home, &old),
            Some(Turnover::StartFailed { .. })
        ));
        assert_eq!(
            crate::ledger::Ledger::open(&home).coordinator(&proj),
            Some(old.clone())
        );
    });
    let reg = std::sync::Arc::try_unwrap(reg).ok().unwrap();
    cleanup(reg, home, proj);
}

/// The session that takes over from `old`, which the user named as coordinator; `None` when it did not start.
fn taken_over(s: &ClaudeSeats, old: &crate::api::Session) -> Option<Opened> {
    name_coordinator(&s.home, &s.proj, &old.id);
    std::thread::scope(|scope| {
        let run = scope
            .spawn(|| turnover::run(&s.reg, &s.proj, How::Now, std::time::Duration::from_secs(2)));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let note = s.proj.join(turnover::NOTE);
        fs::create_dir_all(note.parent().unwrap()).unwrap();
        fs::write(&note, "nothing open\n").unwrap();
        run.join().unwrap()
    })
    .unwrap()
}

/// What the session starts with that takes over from `old`.
fn shown_after_turnover(s: &ClaudeSeats, old: &crate::api::Session) -> String {
    let fresh = taken_over(s, old).expect("took over");
    turnover::forget(&s.home);
    assert_ne!(fresh.session.id, old.id);
    s.shown(&fresh.session)
}

/// A session the user named as coordinator is a Lead: the one that takes over starts Claude without suggestions.
#[test]
fn a_named_coordinators_turnover_starts_without_suggestions() {
    let s = ClaudeSeats::new();
    let start = crate::api::StartSession::empty(AgentKind::Claude, s.proj.clone());
    let launch = s.reg.lock().unwrap().launch_as(None, start, false);
    let mut launch = launch.unwrap().owner_start().prepare().unwrap();
    let old = s.reg.lock().unwrap().start(&launch).unwrap();
    launch.committed = true;
    assert_eq!(s.shown(&old), "unset", "the owner's own session");
    assert_eq!(shown_after_turnover(&s, &old), "false");
}

/// The same when the named session is the seat of an ordinary teammate, which takes over through its own new seat.
#[test]
fn a_named_teammates_turnover_starts_without_suggestions() {
    let s = ClaudeSeats::new();
    let helper = s.mate("Helper", false, Some(s.proj.clone()));
    let old = s.open(&helper, Opener::Window);
    assert_eq!(s.shown(&old), "unset", "no coordinator yet");
    assert_eq!(shown_after_turnover(&s, &old), "false");
}

/// Runs one case of `chosen_scope_child` with a HOME of its own: a start with chosen skills reads the personal skill
/// folders.
fn chosen_scope_case(case: &str) {
    let user = tempfile::tempdir().unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "team::tests::turnover::chosen_scope_child",
            "--nocapture",
        ])
        .env("HOME", user.path())
        .env_remove("CLAUDE_CONFIG_DIR")
        .env("TEST_CHOSEN_SCOPE", case)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && log.contains("checked scope"),
        "{log}"
    );
}

#[test]
fn a_named_coordinators_turnover_keeps_its_chosen_skills() {
    chosen_scope_case("skill");
}

#[test]
fn a_named_coordinators_turnover_keeps_its_chosen_servers() {
    chosen_scope_case("server");
}

#[test]
fn a_named_coordinators_turnover_keeps_the_bot_it_works_as() {
    chosen_scope_case("hat");
}

/// Without the chosen skill nothing takes over: the old session goes on, and its card names the skill.
#[test]
fn a_turnover_without_the_chosen_skill_leaves_the_old_session() {
    chosen_scope_case("gone");
}

/// Somebody changed the text of the chosen skill. A resume refuses it, and so does a turnover.
#[test]
fn a_turnover_with_a_changed_skill_leaves_the_old_session() {
    chosen_scope_case("changed");
}

/// The old session worked as a bot without skills. What the bot got since then is no choice of the user for this session.
#[test]
fn a_named_coordinators_turnover_keeps_an_empty_choice() {
    chosen_scope_case("empty");
}

#[test]
fn chosen_scope_child() {
    let Ok(case) = std::env::var("TEST_CHOSEN_SCOPE") else {
        return;
    };
    let s = ClaudeSeats::new();
    let skill = s.home.join("library/skills/inspect");
    let mut bot = String::new();
    let arg = match case.as_str() {
        "server" => {
            let list = br#"{"docs":{"command":"/bin/true","read_only":true}}"#;
            crate::library::mcp::Catalog::save(&s.home, list).unwrap();
            "--nunchiro-mcp=docs".to_string()
        }
        "hat" | "empty" => {
            bot = s.mate("Editor", false, Some(s.proj.clone()));
            let soul = Team::open(&s.home).soul(&bot);
            let hash = crate::library::scan::sha256_hex(&fs::read(&soul).unwrap());
            let ack = serde_json::json!({
                "enabled": true, "project": s.proj, "install": s.home, "soul_ack": hash,
            });
            fs::write(soul.with_file_name("delegation.json"), ack.to_string()).unwrap();
            format!("--nunchiro-hat={bot}")
        }
        _ => {
            fs::create_dir_all(&skill).unwrap();
            fs::write(skill.join("SKILL.md"), "# Inspect").unwrap();
            "--nunchiro-skill=inspect".to_string()
        }
    };
    let start = crate::api::StartSession {
        args: vec![arg],
        ..crate::api::StartSession::empty(AgentKind::Claude, s.proj.clone())
    };
    let launch = s.reg.lock().unwrap().launch_as(None, start, false);
    let mut launch = launch.unwrap().owner_start().prepare().unwrap();
    let old = s.reg.lock().unwrap().start(&launch).unwrap();
    launch.committed = true;
    let scope = |of: &crate::api::Session| {
        let seat = of.skill_seat.clone();
        seat.map(|seat| (seat.pins, seat.servers, seat.hat))
    };
    let chosen = scope(&old).expect("the old session has a scope");
    let text = "---\nname: later\ndescription: Later.\n---\nLater.\n";
    match case.as_str() {
        "gone" => fs::remove_dir_all(&skill).unwrap(),
        "changed" => fs::write(skill.join("SKILL.md"), "# Changed").unwrap(),
        "empty" => {
            drop(crate::team::bot_skills::write_skill(&s.home, &bot, "later", text).unwrap())
        }
        _ => {}
    }
    if ["gone", "changed"].contains(&case.as_str()) {
        assert!(taken_over(&s, &old).is_none(), "nothing took over");
        let Some(Turnover::StartFailed { reason, .. }) = turnover::shown(&s.home, &old.id) else {
            panic!("no card: {:?}", turnover::shown(&s.home, &old.id));
        };
        assert!(reason.contains("inspect"), "{reason}");
        let row = s.reg.lock().unwrap().session_of(&old.id).unwrap();
        assert_eq!(row.state, crate::api::SessionState::Running);
    } else {
        let fresh = taken_over(&s, &old).expect("took over").session;
        assert_ne!(fresh.id, old.id);
        assert_eq!(scope(&fresh), Some(chosen));
    }
    turnover::forget(&s.home);
    eprintln!("checked scope");
}

/// The old session is gone when its successor starts. Nothing says what the user chose, so nothing starts.
#[test]
fn a_turnover_without_the_row_of_the_old_session_starts_nothing() {
    let s = ClaudeSeats::new();
    let start = crate::api::StartSession::empty(AgentKind::Claude, s.proj.clone());
    let (gone, tab) = ("gone", crate::sessions::Admission::Tab);
    let said = crate::http::start_like_window(&s.reg, &s.home, &start, None, gone, tab);
    assert!(said.is_err(), "it started");
    let list = crate::api::Request::Session(crate::api::SessionReq::List);
    let list = s.reg.lock().unwrap().handle(list).unwrap();
    let Reply::Snapshot { sessions, .. } = list else {
        panic!("no list")
    };
    assert!(sessions.is_empty(), "{sessions:?}");
}
