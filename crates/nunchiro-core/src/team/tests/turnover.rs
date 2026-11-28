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
    let mates = Team::open(&home).list().unwrap();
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
        let due = |budget: Option<u64>| turnover::due(&reg.lock().unwrap(), &mates, |_| budget);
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
        assert_eq!(due(Some(3)), vec![(id.clone(), seat.clone(), 3)]);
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
    id: &str,
    log: &Path,
    how: How,
    asked: &str,
    note: &str,
    proj: &Path,
) -> Result<Option<Opened>, String> {
    std::thread::scope(|s| {
        let run = s.spawn(|| turnover::run(reg, id, how, std::time::Duration::from_secs(30)));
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
            &id,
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
        assert!(turnover::shown(&old).is_none());
        assert!(matches!(
            turnover::shown(&fresh.session.id),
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
            turnover::shown(&fresh.session.id),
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
        assert!(turnover::run(&reg, &id, How::Finish, std::time::Duration::from_secs(1)).is_err());
        let first = format!("{}: Japanese and Korean\n", named.id);
        let out = turn_over(
            &reg,
            &id,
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
        }) = turnover::shown(&old)
        else {
            panic!("a failed card: {:?}", turnover::shown(&old));
        };
        assert_eq!(missing, ["the 100 ms check"]);
        assert!(written.is_some() && note.contains("Japanese and Korean"));
        // Nothing new starts on its own: the old session is not due again while its card waits.
        let mates = Team::open(&home).list().unwrap();
        assert!(turnover::due(&reg.lock().unwrap(), &mates, |_| Some(1)).is_empty());
        // Ask it to finish the note: the missing task goes to the old session by id and title, then the check again.
        let both = format!("{first}{}: the 100 ms check\n", left.id);
        let asked = format!("not named in it: {} (the 100 ms check)", left.id);
        let fresh = turn_over(&reg, &id, &log, How::Finish, &asked, &both, &proj)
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
            &id,
            &log,
            How::Now,
            "turn budget as coordinator",
            "nothing\n",
            &proj,
        )
        .unwrap();
        assert!(out.is_none());
        let fresh = turnover::run(&reg, &id, How::Anyway, std::time::Duration::from_secs(1))
            .unwrap()
            .expect("started anyway");
        assert_eq!(
            reg.lock().unwrap().seat_of(&id),
            Some(fresh.session.id.clone())
        );
        assert!(matches!(
            turnover::shown(&fresh.session.id),
            Some(Turnover::TookOver { anyway: true, .. })
        ));
        assert!(turnover::shown(&old).is_none());
    });
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(proj);
}
