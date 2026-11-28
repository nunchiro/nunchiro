//! Coordinator turnover (team/turnover.rs): counting turns, the handoff check, the card's answers, the fresh session.
use super::*;
use crate::team::turnover::{self, How, Turnover};

fn task(home: &Path, proj: &Path, lead: &str, title: &str) -> crate::ledger::Task {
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
        let due = |budget: Option<u32>| {
            turnover::due(&reg.lock().unwrap(), std::slice::from_ref(&proj), |_| {
                budget
            })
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
        assert_eq!(due(Some(3)), vec![(proj.clone(), seat.clone(), 3)]);
        assert!(due(Some(4)).is_empty());
        assert!(due(None).is_empty(), "no budget, no turnover");
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// Runs `how` on its own thread, writes `note` once the old session got its ask (`asked` in its log), lets that turn
/// end, and returns what the turnover did.
fn turn_over(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    log: &Path,
    how: How,
    asked: &str,
    note: &str,
    proj: &Path,
) -> Result<Option<Opened>, String> {
    std::thread::scope(|s| {
        let run = s.spawn(|| turnover::run(reg, proj, how, std::time::Duration::from_secs(30)));
        until("the old session got the ask", || {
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
            Some(Turnover::TookOver { turn: 1, anyway: false, note: n }) if n.contains(&open.id)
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
        assert!(
            turnover::due(&reg.lock().unwrap(), std::slice::from_ref(&proj), |_| Some(
                1
            ))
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

/// A plain ACP session in `proj` on the fake agent, made the place's coordinator by the user, past its first turn.
fn plain_coordinator(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    proj: &Path,
) -> String {
    let start = crate::api::StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: proj.to_path_buf(),
        worktree: false,
        label: "Settings search".into(),
        args: vec!["fake".into()],
        model: None,
        effort: None,
        resume: None,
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
    crate::ledger::Ledger::open(home)
        .set_rule(proj, |p| {
            p.coordinator = Some(id.clone());
            Ok(())
        })
        .unwrap();
    reg.lock()
        .unwrap()
        .prompt_as_user(&id, "say:hello".into())
        .unwrap();
    until("its first turn ended", || {
        reg.lock().unwrap().seat_idle(&id)
    });
    id
}

/// The coordinator the user named (a session, no bot): a passed check starts a new session of the same agent with the
/// note, the role moves to it, and the old one stops.
#[test]
fn a_named_coordinator_session_hands_over_to_a_new_session_that_coordinates() {
    use crate::api::SessionState;
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        assert_eq!(
            reg.lock().unwrap().coordinator_key(&proj),
            Some(old.clone())
        );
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
        assert_ne!(fresh.session.id, old);
        assert_eq!(
            fresh.session.acp_agent.as_deref(),
            Some("fake"),
            "the same agent"
        );
        assert_eq!(
            crate::ledger::Ledger::open(&home).coordinator(&proj),
            Some(fresh.session.id.clone()),
            "the role moved to the new session"
        );
        let state = reg.lock().unwrap().session_of(&old).unwrap().state;
        assert_ne!(state, SessionState::Running, "the old session stopped");
        until("the new session got the note", || {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            logged.contains("takes over as the coordinator")
                && logged.contains(&format!("{}: the 100 ms check is next", open.id))
        });
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// A failed card is kept on disk: after a core restart it is shown again, not asked anew.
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
    let reg = Sessions::open(&home).unwrap();
    assert_eq!(
        turnover::shown(&home, &old),
        card,
        "read back from the core's home"
    );
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}

/// The coordinator's brief says its turn budget once (the turnover enforces it), and nothing without a budget.
#[test]
fn the_brief_says_the_turn_budget_and_nothing_without_one() {
    let (home, proj) = (home(), self::home());
    let (id, _log) = fake_lead(&home, &proj, "");
    let brief = || Team::open(&home).brief_seat(&id, None).unwrap().2;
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

/// The fresh session starts through the owner's Start path (`server::start_as_owner`), so a memory-pressure hold
/// applies: it is shown on the old session ("held") and never passed, and the old session keeps coordinating. The
/// pressure is faked by env, so the check runs in a child of this test binary (no other test reads it).
#[test]
fn a_held_fresh_start_is_shown_and_waited_out() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "team::tests::turnover::held_start_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NUNCHIRO_TEST_MEMORY_PRESSURE", "4")
        .env("NUNCHIRO_TURNOVER_HELD_CHILD", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("held start shown"), "{text}");
}
#[test]
fn held_start_child() {
    if std::env::var_os("NUNCHIRO_TURNOVER_HELD_CHILD").is_none() {
        return; // only the child of `a_held_fresh_start_is_shown_and_waited_out` runs it
    }
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        std::thread::scope(|s| {
            // Runs until the hold ends: this process exits while it still waits.
            s.spawn(|| turnover::run(&reg, &proj, How::Now, std::time::Duration::from_secs(30)));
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
            std::thread::sleep(std::time::Duration::from_secs(6)); // past one retry
            assert!(matches!(
                turnover::shown(&home, &old),
                Some(Turnover::Held { .. })
            ));
            assert_eq!(
                crate::ledger::Ledger::open(&home).coordinator(&proj),
                Some(old.clone()),
                "the old session still coordinates"
            );
            assert_eq!(
                reg.lock().unwrap().session_of(&old).unwrap().state,
                crate::api::SessionState::Running
            );
            assert!(
                !fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains("takes over as the coordinator")
            );
            println!("held start shown");
            std::process::exit(0);
        })
    });
}
