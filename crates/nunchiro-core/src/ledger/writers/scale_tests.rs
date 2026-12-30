use super::*;

pub(in crate::ledger) fn fixture() -> (tempfile::TempDir, PathBuf, Ledger) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let ledger = Ledger::open(&home);
    (dir, home, ledger)
}

#[test]
fn fanout_validates_dag_atomically_and_preview_starts_nothing() {
    let (_dir, home, ledger) = fixture();
    let who = Who {
        conversation: None,
        place: Some(home),
        lead: None,
        decides: true,
        session: None,
        name: "owner".into(),
    };
    let submit =
        |text: &str, preview: bool| ledger.fanout(&who, text, preview, Default::default(), 1);
    let plan = "[[agent]]\nid='a'\nprompt='Build'\n[[agent]]\nid='b'\nprompt='Test'\nafter=['a']";
    let cycle = plan.replace("prompt='Build'", "prompt='Build'\nafter=['b']");
    assert!(submit(&cycle, false).is_err());
    assert!(ledger.list().unwrap().is_empty());
    submit(plan, true).unwrap();
    assert!(ledger.list().unwrap().is_empty());
    submit(plan, false).unwrap();
    let tasks = ledger.list().unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[1].after, [tasks[0].id.clone()]);
}

#[test]
fn board_claim_prevents_double_claim_and_expires_after_120s() {
    let (_dir, home, ledger) = fixture();
    let (task, _) = ledger.make(&home, None, "pull", &[], false, 1).unwrap();
    let claim =
        |now: u64| ledger.claim_board_item(&task.id, Some(&home), Some("a"), now, &|_| false);
    claim(100).unwrap();
    assert!(claim(120099).is_err());
    claim(120100).unwrap();
}

#[test]
fn place_breaker_latch_survives_task_drop_and_clears_on_owner_reset() {
    let (_dir, home, ledger) = fixture();
    let (task, _) = ledger.make(&home, None, "first", &[], true, 1).unwrap();
    let start = |now| ledger.admit_place_start(&home, true, now);
    for n in 1..=24 {
        start(n).unwrap();
    }
    assert!(start(25).is_err());
    ledger.close(&task.id, "dropped", 26).unwrap();
    assert!(ledger.list().unwrap().is_empty());
    assert!(start(700_000).is_err());
    let (next, _) = ledger
        .make(&home, None, "next", &[], false, 700_001)
        .unwrap();
    assert!(ledger.reset_breaker(&next.id).unwrap());
    for n in 1..=24 {
        start(700_001 + n).unwrap();
    }
    assert!(start(700_030).is_err());
    assert!(ledger.reset_breaker(&next.id).unwrap());
    start(700_031).unwrap();
}

#[test]
fn single_unauthorized_caller_does_not_trip_place_breaker() {
    let (_dir, home, ledger) = fixture();
    ledger.make(&home, None, "first", &[], false, 1).unwrap();
    assert!(ledger.admit_place_start(&home, false, 1).is_err());
    ledger.admit_place_start(&home, true, 2).unwrap();
}

#[test]
fn damaged_start_state_requires_explicit_recovery() {
    let (_dir, home, ledger) = fixture();
    let (task, _) = ledger.make(&home, None, "first", &[], false, 1).unwrap();
    std::fs::write(home.join("place-starts.json"), "{").unwrap();
    let err = ledger.admit_place_start(&home, true, 1).unwrap_err();
    assert!(err.starts_with("start_state_unavailable:"), "{err}");
    assert!(ledger.resume_place_staffing(&home).is_err());
    assert!(ledger.reset_breaker(&task.id).unwrap());
    ledger.admit_place_start(&home, true, 2).unwrap();
}

#[test]
fn board_claim_rejects_read_only_caller_and_blocks_other_assignee() {
    use crate::sessions::{Sessions, tests_seed_meta};
    let (_dir, home, ledger) = fixture();
    let (task, _) = ledger.make(&home, None, "first", &[], false, 1).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    let mut meta = tests_seed_meta(
        "reader",
        crate::api::AgentKind::Claude,
        &home,
        false,
        false,
        None,
    );
    meta.read_only = true;
    sessions.insert_test_entry(meta);
    let registry = std::sync::Mutex::new(sessions);
    let ctx = ops::TaskContext {
        registry: &registry,
        home: &home,
        ledger: &ledger,
    };
    let mut who = Who {
        conversation: None,
        place: Some(home.clone()),
        lead: None,
        decides: true,
        session: Some("reader".into()),
        name: "reader".into(),
    };
    let mut ask = TaskAsk {
        operation: "claim".into(),
        id: Some(task.id.clone()),
        text: String::new(),
        accept: vec![],
        project: Some(home.clone()),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    };
    let now = crate::queue::now_ms();
    assert!(claim(ctx, &who, &ask, now).is_err());
    who.session = Some("builder".into());
    claim(ctx, &who, &ask, now).unwrap();
    who.session = Some("lead".into());
    ask.operation = "assign".into();
    ask.session = Some("other".into());
    let err = ops::serve(&registry, ops::By::Policy(Box::new(who)), ask).unwrap_err();
    assert!(err.contains("already claimed"), "{err}");
}

#[test]
fn fanout_rejects_excessive_max_parallel_and_deduplicates_after() {
    assert!(Ledger::fanout_parallelism(0).is_err());
    assert!(Ledger::fanout_parallelism(33).is_err());
    assert_eq!(Ledger::fanout_parallelism(32).unwrap(), 32);
    let text =
        "[[agent]]\nid='a'\nprompt='Build'\n[[agent]]\nid='b'\nprompt='Test'\nafter=['a','a']";
    let plan = Fanout::parse(text).unwrap();
    assert_eq!(plan.agent[1].after, ["a"]);
}

#[test]
fn no_task_needed_to_trip_or_reset_and_other_places_stay_paused() {
    let (_dir, home, ledger) = fixture();
    let other = home.join("other");
    for place in [&home, &other] {
        for now in 0..24 {
            ledger.admit_place_start(place, true, now).unwrap();
        }
        assert!(ledger.admit_place_start(place, true, 24).is_err());
    }
    assert!(ledger.list().unwrap().is_empty());
    let reopened = Ledger::open(&home);
    assert!(reopened.admit_place_start(&home, true, 700_000).is_err());
    reopened.reset_place_breaker(&home).unwrap();
    reopened.admit_place_start(&home, true, 700_001).unwrap();
    assert!(reopened.admit_place_start(&other, true, 700_002).is_err());
}

#[test]
fn claim_respects_custody_place_pause_history_and_actor() {
    let (_dir, home, ledger) = fixture();
    let (task, _) = ledger.make(&home, None, "pull", &[], false, 1).unwrap();
    let claim = |actor| ledger.claim_board_item(&task.id, Some(&home), actor, 100, &|_| false);
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.custody.holder = CustodyHolder::Owner;
            t.history = vec![
                ItemEvent {
                    at: 1,
                    kind: "note".into(),
                    note: "earlier".into()
                };
                close::HISTORY_MAX
            ];
            Ok(true)
        })
        .unwrap();
    assert!(
        claim(Some("worker"))
            .unwrap_err()
            .contains("only the owner")
    );
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.custody.holder = CustodyHolder::Agent;
            Ok(true)
        })
        .unwrap();
    for n in 0..24 {
        ledger.admit_place_start(&home, true, n).unwrap();
        assert!(!ledger.resume_staffing(&task.id).unwrap());
    }
    assert!(ledger.admit_place_start(&home, true, 25).is_err());
    assert!(
        claim(Some("worker"))
            .unwrap_err()
            .starts_with("start_breaker_open:")
    );
    assert!(ledger.resume_staffing(&task.id).unwrap());
    let claimed = claim(Some("worker")).unwrap();
    assert_eq!(claimed.history.len(), close::HISTORY_MAX);
    claimed.check_claim(None, Some("other"), 101).unwrap();
    claimed
        .check_claim(Some("worker"), Some("other"), 101)
        .unwrap();
    claimed
        .check_claim(Some("lead"), Some("worker"), 101)
        .unwrap();
    assert!(claimed.check_claim(Some("lead"), None, 120099).is_err());
    claimed.check_claim(Some("lead"), None, 120100).unwrap();
}
