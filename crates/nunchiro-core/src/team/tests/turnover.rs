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

/// A turn is one finished agent reply; a coordinator is due once its seat's finished turns reach the budget, and never
/// with no budget.
#[test]
fn a_coordinator_is_due_at_its_turn_budget_and_never_without_one() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (id, _log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let seat = open_seat(&reg, &id, None, None, Opener::Window)
            .unwrap()
            .session
            .id;
        until("the brief's turn ended", || {
            reg.lock().unwrap().seat_idle(&seat)
        });
        let turns = || reg.lock().unwrap().queue.attention(&seat).completion_seq;
        assert_eq!(turns(), 1, "the brief is the first turn");
        let mut seen = std::collections::BTreeMap::new();
        let mut due = |budget: Option<u32>| {
            turnover::due(
                &reg.lock().unwrap(),
                std::slice::from_ref(&proj),
                |_| budget,
                &mut seen,
            )
        };
        assert!(due(Some(3)).is_empty());
        for n in 2..=3 {
            reg.lock()
                .unwrap()
                .prompt_as_user(&seat, format!("say:turn {n}"))
                .unwrap();
            until("the turn ended", || {
                turns() == n && reg.lock().unwrap().seat_idle(&seat)
            });
        }
        assert_eq!(
            due(Some(3)),
            vec![turnover::Due::Ask(proj.clone(), seat.clone(), 3)]
        );
        assert!(due(Some(4)).is_empty());
        assert!(due(None).is_empty(), "no budget, no turnover");
        // First seen past its budget (just named, or a restart): said, not asked.
        let mut fresh_eyes = std::collections::BTreeMap::new();
        assert_eq!(
            turnover::due(
                &reg.lock().unwrap(),
                std::slice::from_ref(&proj),
                |_| Some(3),
                &mut fresh_eyes
            ),
            vec![turnover::Due::Past(seat.clone(), 3, 3)]
        );
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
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
        let fresh = turn_over(
            &reg,
            &log,
            How::Now,
            "turn budget as coordinator",
            &note,
            &proj,
        )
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
        let out = turn_over(
            &reg,
            &log,
            How::Now,
            "turn budget as coordinator",
            &first,
            &proj,
        )
        .unwrap();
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
        // Nothing new starts on its own: the old session is not due again while its card waits.
        let mut seen = std::collections::BTreeMap::from([(old.clone(), 0)]);
        assert!(
            turnover::due(
                &reg.lock().unwrap(),
                std::slice::from_ref(&proj),
                |_| Some(1),
                &mut seen
            )
            .is_empty()
        );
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
            "turn budget as coordinator",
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
        .set_rule(proj, |p| {
            p.coordinator = Some(id.to_string());
            Ok(())
        })
        .unwrap();
    ledger.rekey(proj, id).unwrap();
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

/// The context rule: at or past the place's share of the window, never when off or without a window, and at most
/// once in four hours per place.
#[test]
fn the_context_handover_rule() {
    use crate::session_context::Fill;
    let fill = |used, window| Fill {
        used,
        window,
        used_percentage: None,
    };
    let hour = 60 * 60 * 1000;
    let now = 100 * hour;
    assert_eq!(
        turnover::context_ready(fill(160_000, 200_000), 80, None, now),
        Some(80)
    );
    assert_eq!(
        turnover::context_ready(fill(150_000, 200_000), 80, None, now),
        None,
        "75%"
    );
    assert_eq!(
        turnover::context_ready(
            Fill {
                used: 320_000,
                window: 1_000_000,
                used_percentage: Some(80.0),
            },
            80,
            None,
            now
        ),
        Some(80),
        "used_percentage drives handover even when used / window is 32%"
    );
    assert_eq!(
        turnover::context_ready(
            Fill {
                used: 320_000,
                window: 1_000_000,
                used_percentage: Some(79.9),
            },
            80,
            None,
            now
        ),
        None,
        "below threshold"
    );
    assert_eq!(
        turnover::context_ready(fill(190_000, 200_000), 0, None, now),
        None,
        "off"
    );
    assert_eq!(
        turnover::context_ready(fill(10, 0), 80, None, now),
        None,
        "no window"
    );
    assert_eq!(
        turnover::context_ready(fill(190_000, 200_000), 90, Some(now - 3 * hour), now),
        None,
        "3 h since"
    );
    assert_eq!(
        turnover::context_ready(fill(190_000, 200_000), 90, Some(now - 4 * hour), now),
        Some(95)
    );
    assert_eq!(turnover::context_choice("75"), Ok(75));
    assert_eq!(turnover::context_choice("85"), Ok(85));
    assert_eq!(turnover::context_choice("50"), Ok(50));
    assert_eq!(turnover::context_choice("95"), Ok(95));
    assert!(turnover::context_choice("49").is_err());
    assert!(turnover::context_choice("96").is_err());
    assert_eq!(turnover::context_choice("none"), Ok(0));
    assert_eq!(turnover::context_choice("0"), Ok(0));
}

/// A context handover that ended before a card of its own appeared clears the place's time (so a later pass tries
/// again) and its placeholder ask, and says so in the room; one that already shows its own card keeps both.
#[test]
fn a_context_handover_that_did_not_happen_can_try_again() {
    let (home, proj) = (home(), self::home());
    let seat = "coordinator-seat";
    let stamp = |at: Option<u64>| turnover::test_context_at(&home, &proj, at);
    stamp(Some(7));
    turnover::test_show(
        &home,
        seat,
        Some(turnover::Turnover::Asking { turn: 3, asked: 7 }),
    );
    turnover::context_not_done(
        &home,
        &proj,
        seat,
        "the old session ended",
        turnover::Reached::Nothing,
    );
    assert_eq!(stamp(None), None, "the time is cleared");
    assert_eq!(turnover::shown(&home, seat), None, "the placeholder went");
    let room = crate::room::Log::open(&home, &proj).read().unwrap();
    assert!(
        room.iter()
            .any(|m| m.body.contains("did not happen (the old session ended)")),
        "the room says so"
    );
    // A failed check's card is the handover's own: nothing is undone.
    stamp(Some(9));
    let failed = turnover::Turnover::Failed {
        turn: 3,
        asked: 9,
        at: 10,
        written: None,
        missing: vec![],
        note: String::new(),
    };
    turnover::test_show(&home, seat, Some(failed.clone()));
    turnover::context_not_done(&home, &proj, seat, "x", turnover::Reached::Nothing);
    assert_eq!(stamp(None), Some(9));
    assert_eq!(turnover::shown(&home, seat), Some(failed));
    turnover::forget(&home);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// The context handover's own thread: stopped before anything happened (no coordinator), the place's time is cleared;
/// stopped after its ask went out (the old session closed while it wrote its note), the time only backs off, so the
/// next pass does not ask again, and the room does not say it did not happen.
#[test]
fn a_context_handover_that_stopped_after_its_ask_backs_off() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let stamp = |at: Option<u64>| turnover::test_context_at(&home, &proj, at);
    let room = || {
        crate::room::Log::open(&home, &proj)
            .read()
            .unwrap()
            .into_iter()
            .map(|m| m.body)
            .collect::<Vec<_>>()
    };
    let wait = std::time::Duration::from_secs(30);
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    stamp(Some(7));
    turnover::context_turnover(&reg, &home, &proj, "no-seat", wait);
    assert_eq!(stamp(None), None, "nothing happened: the time is cleared");
    assert!(room().iter().any(|b| b.contains("did not happen")));
    drop(reg);
    let (_lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        stamp(Some(7));
        let lines = room().len();
        std::thread::scope(|s| {
            let run = s.spawn(|| turnover::context_turnover(&reg, &home, &proj, &old, wait));
            until_logged(&reg, &log, "the old session got the ask", || {
                fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains("context as coordinator is nearly full")
            });
            reg.lock().unwrap().close(&old, true, false).unwrap();
            run.join().unwrap();
        });
        let now = crate::queue::now_ms();
        let ready = |at: u64| {
            turnover::context_ready(
                crate::session_context::Fill {
                    used: 190_000,
                    window: 200_000,
                    used_percentage: None,
                },
                90,
                stamp(None),
                at,
            )
        };
        assert_eq!(ready(now), None, "not again on the next pass");
        assert_eq!(ready(now + 11 * 60 * 1000), Some(95), "again in 10 minutes");
        let said = room()[lines..].join("\n");
        assert!(
            said.contains("stopped after the coordinator was asked"),
            "{said}"
        );
        assert!(!said.contains("did not happen"), "{said}");
        assert_eq!(turnover::shown(&home, &old), None, "the placeholder went");
    });
    cleanup(reg, home, proj);
}

/// A coordinator whose context is past its place's share is chosen between turns only, never with a merge card waiting;
/// its context handover asks for the note in context words, and the tasks and workers move to the fresh session with
/// the note, as at the turn budget.
#[test]
fn a_full_context_hands_the_coordinator_over_with_its_work() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        let worker = plain_session(&reg, &proj, "Builder · check");
        attach_settled_worker(&reg, &worker, &old);
        let places = [proj.clone()];
        let pick = |fill: (u64, u64)| {
            turnover::context_due(
                &reg.lock().unwrap(),
                &places,
                |_| 80,
                |_| {
                    Some(crate::session_context::Fill {
                        used: fill.0,
                        window: fill.1,
                        used_percentage: None,
                    })
                },
                |_| None,
                1,
            )
        };
        // Read for nothing while the rule is off, nor while the coordinator is at work (a held turn).
        let candidates =
            |at: u32| turnover::context_candidates(&reg.lock().unwrap(), &places, |_| at);
        assert!(candidates(0).is_empty(), "off");
        assert_eq!(candidates(80), vec![(proj.clone(), old.clone())]);
        reg.lock()
            .unwrap()
            .prompt_as_user(&old, "keep notes in .scratch/lead/handoff.md".into())
            .unwrap();
        until("the held turn runs", || {
            !reg.lock().unwrap().seat_idle(&old)
        });
        assert!(candidates(80).is_empty(), "at work");
        fs::write(log.with_extension("log.go"), "").unwrap();
        until("the held turn ended", || {
            reg.lock().unwrap().seat_idle(&old)
        });
        assert_eq!(candidates(80).len(), 1);
        assert!(pick((100_000, 200_000)).is_empty(), "50% is not due");
        assert_eq!(
            pick((170_000, 200_000)),
            vec![(proj.clone(), old.clone(), 85)]
        );
        // A merge card waiting in the place holds it.
        let card = reg
            .lock()
            .unwrap()
            .queue
            .ask_owner(
                &old,
                crate::queue::OwnerAsk::Merge {
                    task: open.id.clone(),
                    title: open.title.clone(),
                    place: proj.clone(),
                    revision: "0".repeat(40),
                    learned: vec![],
                    reason: None,
                },
            )
            .unwrap();
        assert!(pick((170_000, 200_000)).is_empty(), "a merge waits");
        reg.lock()
            .unwrap()
            .queue
            .answer_owner(|i| i.id == card)
            .unwrap();
        assert_eq!(pick((170_000, 200_000)).len(), 1);
        let note = format!("{}: the 100 ms check is next\n", open.id);
        let fresh = turn_over(
            &reg,
            &log,
            How::Context,
            "context as coordinator is nearly full",
            &note,
            &proj,
        )
        .unwrap()
        .expect("the check passed");
        let new = fresh.session.id.clone();
        assert_ne!(new, old);
        assert_eq!(
            work_of(&reg, &home, &proj),
            (new.clone(), Some(new.clone()), Some(new.clone()), None),
            "the task and the role moved"
        );
        assert_eq!(
            reg.lock()
                .unwrap()
                .session_of(&worker)
                .unwrap()
                .parent
                .as_deref(),
            Some(new.as_str()),
            "the worker moved"
        );
        until_logged(&reg, &log, "the fresh session got the note", || {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            logged.contains("takes over as the coordinator")
                && logged.contains(&format!("{}: the 100 ms check is next", open.id))
        });
    });
    cleanup(reg, home, proj);
}

/// A seat's model and thinking level asked after its agent's handshake already ended (a fast agent answers before
/// the start asks, as under load): applied at once, so its next prompt still goes instead of waiting for good.
#[test]
fn seat_wants_after_the_handshake_hold_no_prompt() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let id = plain_session(&reg, &proj, "Fast agent");
        let (model, effort, turns) = {
            let mut sessions = reg.lock().unwrap();
            let s = sessions.session_of(&id).unwrap();
            (s.model, s.effort, s.attention.completion_seq)
        };
        assert!(model.is_some(), "the fake agent lists a model");
        reg.lock().unwrap().seat_wants(&id, model, effort);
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
    drop(reg);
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
        let fresh = turn_over(
            &reg,
            &log,
            How::Now,
            "turn budget as coordinator",
            &note,
            &proj,
        )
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
        assert_eq!(
            reg.lock()
                .unwrap()
                .session_of(&worker)
                .unwrap()
                .parent
                .as_deref(),
            Some(new.as_str()),
            "the worker's wake lines reach the new session"
        );
        let state = reg.lock().unwrap().session_of(&old).unwrap().state;
        assert_ne!(state, SessionState::Running, "the old session stopped");
        until_logged(&reg, &log, "the new session got the note", || {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            logged.contains("takes over as the coordinator")
                && logged.contains(&format!("{}: the 100 ms check is next", open.id))
                && logged.contains("Your turn budget is 150 turns")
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
        let fresh = turn_over(
            &reg,
            &log,
            How::Now,
            "turn budget as coordinator",
            &note,
            &proj,
        )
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
            "turn budget as coordinator",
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

/// The coordinator's brief says its turn budget once (the turnover enforces it), and nothing without a budget.
#[test]
fn the_brief_says_the_turn_budget_and_nothing_without_one() {
    let (home, proj) = (home(), self::home());
    let (id, _log) = fake_lead(&home, &proj, "");
    let brief = || {
        Team::open(&home)
            .brief_seat(&id, None, crate::home_lock::Mode::Ask)
            .unwrap()
            .2
    };
    assert_eq!(
        brief()
            .matches("Your turn budget is 150 turns; then a fresh session takes over with a checked handoff.")
            .count(),
        1
    );
    crate::ledger::Ledger::open(&home)
        .set_rule(&proj, |p| {
            p.turn_budget = 0;
            Ok(())
        })
        .unwrap();
    assert!(!brief().contains("Your turn budget is"));
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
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

/// The loop: a coordinator first seen past its budget is told so (Keep raises its budget once); one that reaches it is
/// asked once. A fresh start that fails is asked nothing again: its card offers Retry and Keep, nothing is left behind,
/// and Retry takes over once the start works. A closed session's card goes.
#[test]
fn the_loop_asks_once_and_a_failed_start_waits_for_the_user() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let asks = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .matches("turn budget as coordinator")
            .count()
    };
    let pass = || {
        turnover::look_now(&home); // the loop looks every 2 s per core: a pass here is the next look, at once
        turnover::watch(&reg);
    };
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        crate::ledger::Ledger::open(&home)
            .set_rule(&proj, |p| {
                p.turn_budget = 1; // the test's own budget, past the choices Settings offers
                Ok(())
            })
            .unwrap();
        // Named past its budget: said, not asked; Keep raises it once (to 2) and the line goes.
        pass();
        assert_eq!(
            turnover::shown(&home, &old),
            Some(Turnover::Past { turn: 1, budget: 1 })
        );
        assert_eq!(asks(), 0);
        turnover::window(&reg, &old, How::Keep).unwrap();
        assert_eq!(turnover::shown(&home, &old), None);
        pass();
        assert_eq!(turnover::shown(&home, &old), None, "kept");
        // Its next turn reaches the raised budget: asked once.
        reg.lock()
            .unwrap()
            .prompt_as_user(&old, "say:more".into())
            .unwrap();
        until("the turn ended", || {
            let s = reg.lock().unwrap();
            s.queue.attention(&old).completion_seq == 2 && s.seat_idle(&old)
        });
        pass();
        until("asked for its note", || asks() == 1);
        // The agent can no longer start (its entry changed, so it is not approved): the fresh start fails.
        let agents = fs::read_to_string(home.join("agents.toml")).unwrap();
        fs::write(
            home.join("agents.toml"),
            agents.replace("\"held\"]", "\"held\", \"x\"]"),
        )
        .unwrap();
        let file = proj.join(turnover::NOTE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("{}\n", open.id)).unwrap();
        fs::write(log.with_extension("log.go"), "").unwrap();
        until("the start failed", || {
            matches!(
                turnover::shown(&home, &old),
                Some(Turnover::StartFailed { .. })
            )
        });
        // The failed start's hand-off ends just after its card shows (the passes slept 2 s each before `look_now`).
        until("the failed start's hand-off ended", || {
            !crate::team::handover::HANDING
                .lock()
                .unwrap()
                .contains(old.as_str())
        });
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
        crate::ledger::Ledger::open(&home)
            .set_rule(&proj, |p| {
                p.turn_budget = 0;
                Ok(())
            })
            .unwrap();
        let card = turn_over(
            &reg,
            &log,
            How::Now,
            "turn budget as coordinator",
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
                    .contains("turn budget as coordinator")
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
            .matches("turn budget as coordinator")
            .count()
    };
    let pass = || {
        std::thread::sleep(std::time::Duration::from_millis(2100));
        turnover::watch(&reg);
    };
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        crate::ledger::Ledger::open(&home)
            .set_rule(&proj, |p| {
                p.turn_budget = 2;
                Ok(())
            })
            .unwrap();
        pass(); // seen below its budget
        refusing_gate(&home);
        reg.lock()
            .unwrap()
            .prompt_as_user(&old, "say:more".into())
            .unwrap();
        until("the turn ended", || {
            let s = reg.lock().unwrap();
            s.queue.attention(&old).completion_seq == 2 && s.seat_idle(&old)
        });
        pass();
        until("asked for its note", || asks() == 1);
        let file = proj.join(turnover::NOTE);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("{}\n", open.id)).unwrap();
        fs::write(log.with_extension("log.go"), "").unwrap();
        until("the start failed", || {
            matches!(
                turnover::shown(&home, &old),
                Some(Turnover::StartFailed { .. })
            )
        });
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

/// Keep on a session far past its budget raises its limit to its turns plus one budget: one press clears it.
#[test]
fn one_keep_clears_a_session_far_past_its_budget() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, _log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let pass = || {
        std::thread::sleep(std::time::Duration::from_millis(2100));
        turnover::watch(&reg);
    };
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        for n in 2..=5 {
            reg.lock()
                .unwrap()
                .prompt_as_user(&old, format!("say:turn {n}"))
                .unwrap();
            until("the turn ended", || {
                let s = reg.lock().unwrap();
                s.queue.attention(&old).completion_seq == n && s.seat_idle(&old)
            });
        }
        crate::ledger::Ledger::open(&home)
            .set_rule(&proj, |p| {
                p.turn_budget = 2;
                Ok(())
            })
            .unwrap();
        pass();
        assert_eq!(
            turnover::shown(&home, &old),
            Some(Turnover::Past { turn: 5, budget: 2 })
        );
        turnover::window(&reg, &old, How::Keep).unwrap();
        pass();
        assert_eq!(turnover::shown(&home, &old), None, "one Keep is enough");
    });
    let reg = std::sync::Arc::try_unwrap(reg).ok().unwrap();
    cleanup(reg, home, proj);
}

#[test]
fn automatic_bot_turnover_keeps_place_breaker_open() {
    automatic_turnover(How::Budget, true);
}

#[test]
fn automatic_named_turnover_keeps_place_breaker_open_until_owner_start() {
    automatic_turnover(How::Context, false);
}

fn automatic_turnover(how: How, bot: bool) {
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let (old, ask) = if bot {
            let old = open_seat(&reg, &lead, None, None, Opener::Window)
                .unwrap()
                .session
                .id;
            until("the brief's turn ended", || {
                reg.lock().unwrap().seat_idle(&old)
            });
            (old, "turn budget as coordinator")
        } else {
            (
                plain_coordinator(&reg, &home, &proj),
                "context as coordinator is nearly full",
            )
        };
        let ledger = crate::ledger::Ledger::open(&home);
        for _ in 0..crate::ledger::SAFETY_LIMIT {
            ledger.admit_place_start(&proj, true, 1).unwrap();
        }
        assert!(
            ledger
                .admit_place_start(&proj, true, 1)
                .unwrap_err()
                .contains("start_breaker_open")
        );
        let file = home.join("place-starts.json");
        let paused = fs::read(&file).unwrap();
        let fresh = turn_over(&reg, &log, how, ask, "No open tasks.\n", &proj)
            .unwrap()
            .unwrap();
        assert_ne!(fresh.session.id, old);
        assert_eq!(fs::read(&file).unwrap(), paused);
        if !bot {
            assert!(
                open_seat(&reg, &lead, None, None, Opener::Window)
                    .unwrap()
                    .started
            );
            ledger.admit_place_start(&proj, true, 1).unwrap();
        }
    });
    cleanup(reg, home, proj);
}

/// What the session starts with that takes over from `old`, which the user named as coordinator.
fn shown_after_turnover(s: &ClaudeSeats, old: &crate::api::Session) -> String {
    name_coordinator(&s.home, &s.proj, &old.id);
    let fresh = std::thread::scope(|scope| {
        let run = scope
            .spawn(|| turnover::run(&s.reg, &s.proj, How::Now, std::time::Duration::from_secs(2)));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let note = s.proj.join(turnover::NOTE);
        fs::create_dir_all(note.parent().unwrap()).unwrap();
        fs::write(&note, "nothing open\n").unwrap();
        run.join().unwrap()
    })
    .unwrap()
    .expect("took over");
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
