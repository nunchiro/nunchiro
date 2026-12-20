use super::*;
use crate::ledger::{Signal, SignalOutcome, WorkerState, workers};
use std::fs;
use std::path::PathBuf;

fn scratch(tag: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/ns-o210-b-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn seat(id: &str, follows: Option<&str>, at: u64) -> Seat {
    Seat {
        session: id.into(),
        name: id.into(),
        role: "builder".into(),
        writes: true,
        briefed: true,
        worktree: None,
        at,
        bot: None,
        family: None,
        kind: None,
        follows: follows.map(String::from),
        brief_delivery: None,
        briefed_by: None,
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    }
}

#[test]
fn breaker_three_consecutive_failures_in_lineage_open_and_ignore_settle_failed() {
    let home = scratch("three");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(&proj, None, "Breaker task", &[], false, 1)
        .unwrap();
    // Seed a lineage w1 -> w2 -> w3.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(seat("w1", None, 10));
            t.seats.push(seat("w2", Some("w1"), 20));
            t.seats.push(seat("w3", Some("w2"), 30));
            Ok(true)
        })
        .unwrap();

    // A seat's own `task settle --outcome failed` MUST NOT increment the breaker.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_signal(Signal::new(
                "w1",
                SignalOutcome::Failed,
                None,
                "tests red",
                15,
            ));
            Ok(true)
        })
        .unwrap();
    let after_settle = ledger.list().unwrap().remove(0);
    assert_eq!(after_settle.watch.breaker, 0);
    assert!(!after_settle.watch.breaker_open);

    // Strike 1 (w1 crash) + idempotent repeat of w1 -> still 1.
    assert!(ledger.record_breaker_seat_crash("w1").unwrap().is_none());
    assert!(ledger.record_breaker_seat_crash("w1").unwrap().is_none());
    let t1 = ledger.list().unwrap().remove(0);
    assert_eq!(t1.watch.breaker, 1);
    assert!(!t1.watch.breaker_open);

    // Strike 2 (w2 crash in same lineage root w1).
    assert!(ledger.record_breaker_seat_crash("w2").unwrap().is_none());
    let t2 = ledger.list().unwrap().remove(0);
    assert_eq!(t2.watch.breaker, 2);
    assert!(!t2.watch.breaker_open);

    // Strike 3 (w3 crash in same lineage root w1) -> opens breaker!
    let opened = ledger.record_breaker_seat_crash("w3").unwrap();
    assert!(opened.is_some(), "3rd consecutive strike must open breaker");
    let t3 = opened.unwrap();
    assert_eq!(t3.watch.breaker, 3);
    assert!(t3.watch.breaker_open);

    // Once open, a completed turn does NOT reset breaker_open (§2.3).
    assert!(!ledger.record_breaker_turn("w3").unwrap());
    let still_open = ledger.list().unwrap().remove(0);
    assert!(still_open.watch.breaker_open);

    // Owner reset clears breaker and breaker_open.
    assert!(ledger.reset_breaker(&task.id).unwrap());
    let cleared = ledger.list().unwrap().remove(0);
    assert_eq!(cleared.watch.breaker, 0);
    assert!(!cleared.watch.breaker_open);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn breaker_completed_turn_resets_closed_streak_and_failover_resets_open_breaker() {
    let home = scratch("reset");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(&proj, None, "Breaker reset", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(seat("a1", None, 10));
            t.seats.push(seat("a2", Some("a1"), 20));
            t.seats.push(seat("a3", Some("a2"), 30));
            Ok(true)
        })
        .unwrap();
    // 2 crashes, then a completed turn in the lineage -> resets to 0!
    assert!(ledger.record_breaker_seat_crash("a1").unwrap().is_none());
    assert!(ledger.record_breaker_seat_crash("a2").unwrap().is_none());
    assert_eq!(ledger.list().unwrap()[0].watch.breaker, 2);
    assert!(ledger.record_breaker_turn("a2").unwrap());
    assert_eq!(ledger.list().unwrap()[0].watch.breaker, 0);
    assert!(!ledger.list().unwrap()[0].watch.breaker_open);

    // Now trip the breaker with 3 launch failures, then test reseat_failover:
    for _ in 0..3 {
        let _ = ledger.record_breaker_failure(&task.id, "a3", None).unwrap();
    }
    assert!(ledger.list().unwrap()[0].watch.breaker_open);

    // Same-account reseat (reset_breaker = false) keeps breaker_open = true!
    ledger
        .reseat_failover(&["a3".into()], "a4", false, false, false, &|_| false)
        .unwrap();
    let after_same = ledger.list().unwrap().remove(0);
    assert!(after_same.watch.breaker_open);
    // Lineage stays ONE collapsed worker with follows chain.
    let collapsed = workers(&after_same, |id| {
        if id == "a4" {
            WorkerState::Working
        } else {
            WorkerState::Stopped
        }
    });
    assert_eq!(collapsed.len(), 1);
    assert_eq!(collapsed[0].root, "a1");
    assert_eq!(collapsed[0].current, "a4");
    assert_eq!(collapsed[0].attempts, 4);

    // Different-account failover reseat (reset_breaker = true) resets breaker = 0, breaker_open = false!
    assert!(
        ledger
            .reseat_failover(&["a4".into()], "a5", false, true, false, &|_| false)
            .unwrap()
    );
    let after_acct = ledger.list().unwrap().remove(0);
    assert_eq!(after_acct.watch.breaker, 0);
    assert!(!after_acct.watch.breaker_open);
    let collapsed2 = workers(&after_acct, |id| {
        if id == "a5" {
            WorkerState::Working
        } else {
            WorkerState::Stopped
        }
    });
    assert_eq!(collapsed2.len(), 1);
    assert_eq!(collapsed2[0].root, "a1");
    assert_eq!(collapsed2[0].current, "a5");
    assert_eq!(collapsed2[0].attempts, 5);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn breaker_ignores_policy_and_invariant_refusals() {
    assert!(!is_breaker_launch_failure("skipped: memory pressure"));
    assert!(!is_breaker_launch_failure(
        "depth_limit: depth 3 reached (owner limit). Finish this work in this session."
    ));
    assert!(!is_breaker_launch_failure(
        "caps_escalation_denied: your ceiling is ask"
    ));
    assert!(!is_breaker_launch_failure(&open_refusal("t1")));
    assert!(!is_breaker_launch_failure(
        "One writer per task: w1 already writes"
    ));
    assert!(!is_breaker_launch_failure("outside session grants"));
    assert!(is_breaker_launch_failure("spawn failed: binary exited 1"));
    assert!(is_breaker_launch_failure("PTY startup failed"));
}

#[test]
fn breaker_u_mf_9_single_failover_cap_and_seats_kept_never_evicts_live_seat() {
    let home = scratch("umf9");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(&proj, None, "Single failover cap", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(seat("b1", None, 10));
            Ok(true)
        })
        .unwrap();

    // Trip breaker -> open.
    for _ in 0..3 {
        let _ = ledger.record_breaker_failure(&task.id, "b1", None).unwrap();
    }
    assert!(ledger.list().unwrap()[0].watch.breaker_open);

    // 1st non-owner account failover resets breaker and marks breaker_failover_used = true.
    assert!(
        ledger
            .reseat_failover(&["b1".into()], "b2", false, true, false, &|_| false)
            .unwrap()
    );
    let t1 = ledger.list().unwrap().remove(0);
    assert!(!t1.watch.breaker_open);
    assert!(t1.watch.breaker_failover_used);
    assert_eq!(t1.watch.breaker_failover_root.as_deref(), Some("b1"));

    // Route 1 (Fable R2 M1): a closed-breaker non-owner failover MUST NOT clear breaker_failover_used.
    assert!(
        !ledger
            .reseat_failover(&["b2".into()], "b2b", false, true, false, &|_| false)
            .unwrap()
    );
    let t1b = ledger.list().unwrap().remove(0);
    assert!(t1b.watch.breaker_failover_used);
    assert_eq!(t1b.watch.breaker_failover_root.as_deref(), Some("b1"));

    // Route 2 (Fable R2 M1): a different lineage (e.g. a reviewer seat) completing a turn MUST NOT clear it.
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            let mut rev = seat("rev1", None, 15);
            rev.writes = false;
            rev.role = "reviewer".into();
            t.seats.push(rev);
            Ok(true)
        })
        .unwrap();
    assert!(!ledger.record_breaker_turn("rev1").unwrap());
    assert!(ledger.list().unwrap()[0].watch.breaker_failover_used);

    // Trip breaker a 2nd time with NO completed turn in lineage b1 -> 2nd non-owner failover is REFUSED!
    for _ in 0..3 {
        let _ = ledger
            .record_breaker_failure(&task.id, "b2b", None)
            .unwrap();
    }
    let err = ledger
        .reseat_failover(&["b2b".into()], "b3", false, true, false, &|_| false)
        .unwrap_err();
    assert!(err.starts_with("start_breaker_open:"), "{err}");

    // Owner reset clears breaker_failover_used and breaker_failover_root too.
    assert!(ledger.reset_breaker(&task.id).unwrap());
    let t2 = ledger.list().unwrap().remove(0);
    assert!(!t2.watch.breaker_open);
    assert!(!t2.watch.breaker_failover_used);
    assert_eq!(t2.watch.breaker_failover_root, None);

    // Confirm a real completed turn in the tripped lineage DOES clear breaker_failover_used once closed.
    for _ in 0..3 {
        let _ = ledger
            .record_breaker_failure(&task.id, "b2b", None)
            .unwrap();
    }
    assert!(
        ledger
            .reseat_failover(&["b2b".into()], "b4", false, true, false, &|_| false)
            .unwrap()
    );
    assert!(ledger.list().unwrap()[0].watch.breaker_failover_used);
    assert!(ledger.record_breaker_turn("b4").unwrap());
    let t3 = ledger.list().unwrap().remove(0);
    assert!(!t3.watch.breaker_failover_used);
    assert_eq!(t3.watch.breaker_failover_root, None);

    // Fill SEATS_KEPT with all live seats -> reseat_failover refuses rather than evicting a live seat!
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.clear();
            for i in 0..crate::ledger::SEATS_KEPT {
                t.seats
                    .push(seat(&format!("live-{i}"), None, (i + 1) as u64));
            }
            Ok(true)
        })
        .unwrap();
    let cap_err = ledger
        .reseat_failover(&["live-0".into()], "live-new", false, false, true, &|_| {
            true
        })
        .unwrap_err();
    assert!(cap_err.contains("already has"), "{cap_err}");
    let _ = fs::remove_dir_all(&home);
}
