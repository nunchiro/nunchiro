use super::*;
fn worker_request(project: &Path) -> StartSession {
    StartSession {
        kind: AgentKind::Claude,
        project: project.into(),
        worktree: false,
        label: "test".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    }
}

#[test]
fn replacement_and_owner_tabs_are_not_refused_at_worker_cap() {
    let home = tempfile::tempdir().unwrap();
    let mut sessions = Sessions::open(home.path()).unwrap();
    let cap = crate::machines::admission::effective_cap(home.path(), None).unwrap();
    for _ in 0..cap.unwrap() {
        sessions.reserve_worker_slot(cap).unwrap();
    }
    let launch = sessions.launch(worker_request(home.path()));
    assert!(
        !sessions
            .admit_delegation(&launch, None, Admission::Tab)
            .unwrap()
    );
    assert!(
        sessions
            .admit_delegation(&launch, None, Admission::Worker)
            .is_err()
    );
    assert!(
        !sessions
            .admit_delegation(&launch, None, Admission::Reserved)
            .unwrap()
    );
    let mut prior = tests_seed_meta(
        "replaced",
        AgentKind::Claude,
        home.path(),
        false,
        false,
        None,
    );
    sessions.insert_test_entry(prior.clone());
    assert!(
        !sessions
            .admit_delegation(
                &launch,
                Some("replaced"),
                Admission::Replacement("replaced")
            )
            .unwrap()
    );
    prior.parent = Some("lead".into());
    sessions.insert_test_entry(prior);
    assert!(
        sessions
            .admit_delegation(
                &launch,
                Some("replaced"),
                Admission::Replacement("replaced")
            )
            .unwrap()
    );
    assert!(!home.path().join("place-starts.json").exists());
}

#[test]
fn plain_children_keep_global_depth_while_staffing_requires_a_shallow_coordinator() {
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().canonicalize().unwrap();
    let mut sessions = Sessions::open(&place).unwrap();
    for (id, parent) in [
        ("root", None),
        ("a", Some("root")),
        ("b", Some("a")),
        ("c", Some("b")),
    ] {
        let mut meta = tests_seed_meta(id, AgentKind::Claude, &place, false, false, None);
        meta.parent = parent.map(String::from);
        sessions.insert_test_entry(meta);
    }
    let caller = |id: &str| crate::grants::Caller {
        id: id.into(),
        project: place.clone(),
    };
    let request = |id: &str| sessions.launch_as(Some(&caller(id)), worker_request(&place), false);
    let staff = |id: &str| {
        sessions
            .task_caller(Some(&caller(id)), None)?
            .check_staffing(sessions.session_depth(id))
    };
    assert!(request("a").is_ok());
    assert!(staff("a").is_err());
    let ledger = crate::ledger::Ledger::open(&place);
    for id in ["a", "b"] {
        ledger
            .set_rule(&place, |rule| {
                rule.coordinator = Some(id.into());
                Ok(())
            })
            .unwrap();
        assert!(
            sessions
                .task_caller(Some(&caller(id)), None)
                .unwrap()
                .decides
        );
        assert_eq!(staff(id).is_ok(), id == "a");
    }
    assert!(request("b").is_ok());
    assert!(request("root").is_ok());
    assert!(!place.join("place-starts.json").exists());
    let launch = request("b").unwrap();
    for now in 0..24 {
        ledger
            .admit_place_start(&place, true, queue::now_ms() - 24 + now)
            .unwrap();
    }
    let err = sessions
        .admit_delegation(&launch, Some("b"), Admission::PlainChild)
        .unwrap_err();
    assert!(err.contains("start_breaker_open"), "{err}");
    assert!(
        sessions
            .launch_as(Some(&caller("c")), worker_request(&place), false)
            .err()
            .unwrap()
            .starts_with("depth_limit:")
    );
}

#[test]
fn committed_slot_charges_once_and_preserves_other_reservations() {
    use crate::machines::admission::SlotGuard;
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().canonicalize().unwrap();
    let registry = std::sync::Mutex::new(Sessions::open(&place).unwrap());
    let mut sessions = registry.lock().unwrap();
    let mut launch = sessions.launch(worker_request(&place));
    launch.project = place.clone();
    let cap = Some(1);
    let token = sessions.reserve_worker_slot(cap).unwrap();
    let mut guard = SlotGuard::new(&registry, token);
    launch
        .commit_slot(&mut sessions, &mut guard, cap, None)
        .unwrap();
    let other = sessions.reserve_worker_slot(cap).unwrap();
    sessions
        .admit_delegation(&launch, None, Admission::Reserved)
        .unwrap();
    assert!(sessions.reserve_worker_slot(cap).is_err());
    sessions.release_worker_slot(other);
    let file = std::fs::read(place.join("place-starts.json")).unwrap();
    let state: serde_json::Value = serde_json::from_slice(&file).unwrap();
    assert_eq!(
        state[place.to_str().unwrap()]["starts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
