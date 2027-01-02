//! SET-2 PR 2B integration tests: SlotGuard panic/commit/cancel, Admit wire downgrade,
//! remote_authorize wrapping & typed refusals, durable receipt dedupe across restart, and wait bounds.
use crate::{
    api::{AgentKind, RefusalCode, Reply, Request, StartSession},
    grants::Caller,
    machines::{
        MachineAccess,
        admission::{self, SlotGuard},
        meta::{self, MetaTarget},
    },
    sessions::Sessions,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Barrier, Mutex},
    time::Instant,
};

fn project_default_machine(home: &Path, project: &Path) -> Result<Option<String>, String> {
    let canonical = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    Ok(crate::ledger::Ledger::open(home)
        .try_place(&canonical)?
        .default_machine)
}

fn default_remote_start(
    sessions: &Sessions,
    home: &Path,
    session: &StartSession,
    folder: Option<&PathBuf>,
    start_env: &BTreeMap<String, String>,
    receipt: Option<&str>,
    anyway: bool,
) -> Result<Option<(String, Request)>, String> {
    if folder.is_some() {
        return Ok(None);
    }
    let Some(alias) = project_default_machine(home, &session.project)? else {
        return Ok(None);
    };
    let aliases = sessions.remote_aliases(crate::machines::known(home)?);
    if !aliases.iter().any(|a| a == &alias) {
        return Err(RefusalCode::Offline
            .format(&format!("project default machine {alias:?} is not paired")));
    }
    let canonical =
        std::fs::canonicalize(&session.project).unwrap_or_else(|_| session.project.clone());
    let cfg = sessions.machine_config(&alias);
    let mapped = cfg
        .projects
        .get(&canonical)
        .or_else(|| cfg.projects.get(&session.project))
        .ok_or_else(|| {
            RefusalCode::ProjectNotAllowed.format(&format!(
                "project default machine {alias:?} has no folder mapping for this project"
            ))
        })?;
    let mut remote_session = session.clone();
    remote_session.project = mapped.clone();
    let start = Request::Session(crate::api::SessionReq::Start {
        session: remote_session,
        folder: None,
        env: start_env.clone(),
        receipt: receipt.map(str::to_string),
    });
    let routed = if anyway {
        Request::Session(crate::api::SessionReq::StartAnyway {
            start: Box::new(start),
        })
    } else {
        start
    };
    Ok(Some((alias, routed)))
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-adm-{tag}-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn dummy_start(project: PathBuf, kind: AgentKind) -> StartSession {
    StartSession {
        kind,
        project,
        label: "worker".into(),
        args: vec![],
        worktree: false,
        resume: None,
        model: None,
        effort: None,
        account: None,
        permission_mode: None,
    }
}

#[test]
fn slot_guard_commit_and_cancel_never_deadlock_and_offlock_panic_releases_slot() {
    let dir = temp_dir("t");
    let registry = Arc::new(Mutex::new(Sessions::open(dir.as_path()).unwrap()));

    // 1. Reserve under lock, then cancel under lock -> disarms so Drop does NOT re-lock (no deadlock)
    {
        let mut s = registry.lock().unwrap();
        let tok = s.reserve_worker_slot(Some(1)).unwrap();
        let mut guard = SlotGuard::new(&registry, tok);
        guard.cancel(&mut s);
        drop(guard); // must not deadlock while `s` still holds Mutex<Sessions>
        assert_eq!(s.worker_slots.live_count(Instant::now()), 0);
    }

    // 2. Reserve under lock, commit under lock -> disarms cleanly
    {
        let mut s = registry.lock().unwrap();
        let tok = s.reserve_worker_slot(Some(1)).unwrap();
        let mut guard = SlotGuard::new(&registry, tok);
        guard.commit(&mut s, Some(1)).unwrap();
        drop(guard); // must not deadlock
        assert_eq!(s.worker_slots.live_count(Instant::now()), 0);
    }

    // 3. Reserve under lock, release lock, panic off-lock -> Drop releases slot cleanly (zero ghost slot)
    let reg_clone = Arc::clone(&registry);
    let res = std::thread::spawn(move || {
        let tok = {
            let mut s = reg_clone.lock().unwrap();
            s.reserve_worker_slot(Some(1)).unwrap()
        };
        let _guard = SlotGuard::new(&reg_clone, tok);
        panic!("simulated off-lock spawn failure");
    })
    .join();
    assert!(res.is_err());

    let mut s = registry.lock().unwrap();
    assert_eq!(
        s.worker_slots.live_count(Instant::now()),
        0,
        "panic off-lock must release reserved slot with zero ghost slots"
    );
    // Next reservation for cap=1 immediately succeeds
    let tok = s.reserve_worker_slot(Some(1)).unwrap();
    s.release_worker_slot(tok);
}

#[test]
fn registry_barrier_race_admits_one_and_refuses_others_with_capacity_full() {
    let dir = temp_dir("t");
    let registry = Arc::new(Mutex::new(Sessions::open(dir.as_path()).unwrap()));
    let barrier = Arc::new(Barrier::new(3));
    let mut handles = Vec::new();
    for _ in 0..3 {
        let reg = Arc::clone(&registry);
        let bar = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            bar.wait();
            let tok = {
                let mut s = reg.lock().unwrap();
                s.reserve_worker_slot(Some(1))
            };
            match tok {
                Ok(t) => {
                    let _g = SlotGuard::new(&reg, t);
                    // Simulate off-lock work while others try to reserve
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    Ok(())
                }
                Err(e) => Err(e),
            }
        }));
    }
    let mut admitted = 0;
    let mut refused = 0;
    for h in handles {
        match h.join().unwrap() {
            Ok(()) => admitted += 1,
            Err(e) => {
                assert_eq!(RefusalCode::parse(&e), Some(RefusalCode::CapacityFull));
                refused += 1;
            }
        }
    }
    assert_eq!(admitted, 1);
    assert_eq!(refused, 2);
    assert_eq!(
        registry
            .lock()
            .unwrap()
            .worker_slots
            .live_count(Instant::now()),
        0
    );
}

#[test]
fn remote_authorize_wraps_starts_in_admit_with_origin_cap_and_checks_mapping_and_access() {
    let dir = temp_dir("t");
    let local_proj = dir.as_path().join("local-repo");
    let remote_proj = dir.as_path().join("remote-repo");
    std::fs::create_dir_all(&local_proj).unwrap();
    std::fs::create_dir_all(&remote_proj).unwrap();
    let local_proj = std::fs::canonicalize(&local_proj).unwrap();
    let remote_proj = std::fs::canonicalize(&remote_proj).unwrap();

    let mut sessions = Sessions::open(dir.as_path()).unwrap();
    sessions
        .handle(Request::Machine(crate::api::MachineReq::AddMachine {
            alias: "mbp".into(),
            host: "mbp.local".into(),
            user: None,
            port: None,
            replace: false,
        }))
        .unwrap();
    sessions
        .handle(Request::Machine(crate::api::MachineReq::MachineSet {
            alias: "mbp".into(),
            access: Some(MachineAccess::ApprovalRequired),
            projects: Some(BTreeMap::from([(local_proj.clone(), remote_proj.clone())])),
        }))
        .unwrap();
    sessions
        .handle(Request::Machine(crate::api::MachineReq::MachineMetaSet {
            target: MetaTarget::Alias {
                alias: "mbp".into(),
            },
            role_note: None,
            max_workers: Some(Some(3)),
            display_name: None,
        }))
        .unwrap();

    // 1. Owner start -> wrapped in Admit { cap: Some(3), start: MachineStart { .. } }
    let mut picked = dummy_start(remote_proj.clone(), AgentKind::Claude);
    let mode = crate::api::CanonicalMode::Manual;
    picked.permission_mode = Some(crate::api::StartMode::Picked { picked: mode });
    let start_req = Request::Session(crate::api::SessionReq::Start {
        session: picked,
        folder: None,
        env: BTreeMap::new(),
        receipt: Some("rcpt-owner-1".into()),
    });
    let wrapped = sessions
        .remote_authorize(None, "mbp", Some(3), &start_req)
        .unwrap();
    // A core from before the mark of a pick reads only the bare name.
    let sent = serde_json::to_string(&wrapped).unwrap();
    assert!(sent.contains(r#""permission_mode":"manual""#), "{sent}");
    match wrapped {
        Request::Machine(crate::api::MachineReq::Admit { cap, start }) => {
            assert_eq!(cap, Some(3));
            assert!(matches!(
                *start,
                Request::Machine(crate::api::MachineReq::MachineStart { .. })
            ));
        }
        other => panic!("expected Admit wrapping MachineStart, got {other:?}"),
    }

    // 2. Owner start asking for bypass flags below FullAccess -> approval_required:
    let mut bypass = dummy_start(remote_proj.clone(), AgentKind::Claude);
    bypass.args = vec!["--dangerously-skip-permissions".into()];
    let err = sessions
        .remote_authorize(
            None,
            "mbp",
            Some(3),
            &Request::Session(crate::api::SessionReq::Start {
                session: bypass,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            }),
        )
        .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&err),
        Some(RefusalCode::ApprovalRequired)
    );

    // 3. Session caller with unmapped project -> project_not_allowed:
    let unmapped_caller = Caller {
        id: "lead-1".into(),
        project: dir.as_path().to_path_buf(),
    };
    let err = sessions
        .remote_authorize(Some(&unmapped_caller), "mbp", Some(3), &start_req)
        .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&err),
        Some(RefusalCode::ProjectNotAllowed)
    );

    // 4. Session caller with mapped project -> wrapped in Admit { cap: Some(3), start: Forwarded { .. } }
    let mapped_caller = Caller {
        id: "lead-1".into(),
        project: local_proj.clone(),
    };
    let wrapped_session = sessions
        .remote_authorize(Some(&mapped_caller), "mbp", Some(3), &start_req)
        .unwrap();
    match wrapped_session {
        Request::Machine(crate::api::MachineReq::Admit { cap, start }) => {
            assert_eq!(cap, Some(3));
            match *start {
                Request::Machine(crate::api::MachineReq::Forwarded { request, .. }) => {
                    assert_eq!(admission::start_receipt_of(&request), Some("rcpt-owner-1"));
                }
                other => panic!("expected Forwarded inside Admit, got {other:?}"),
            }
        }
        other => panic!("expected Admit wrapping Forwarded, got {other:?}"),
    }

    // 5. Direct Admit from caller is refused
    let bad_admit = Request::Machine(crate::api::MachineReq::Admit {
        cap: Some(1),
        start: Box::new(start_req),
    });
    assert!(
        sessions
            .remote_authorize(None, "mbp", Some(3), &bad_admit)
            .is_err()
    );
}

#[test]
fn admit_wire_downgrade_fails_closed_as_unsupported_version() {
    #[derive(serde::Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    enum LegacyRequest {
        List,
        Start {},
        MachineStart {},
    }
    let req = Request::Machine(crate::api::MachineReq::Admit {
        cap: Some(2),
        start: Box::new(Request::Machine(crate::api::MachineReq::MachineStart {
            access: MachineAccess::ApprovalRequired,
            start: Box::new(Request::Session(crate::api::SessionReq::List)),
        })),
    });
    let wire = serde_json::to_string(&req).unwrap();
    let err = serde_json::from_str::<LegacyRequest>(&wire)
        .err()
        .expect("older core must fail closed on Request::Admit")
        .to_string();
    let classified = crate::api::refusal::classify_remote_error("mbp", &err);
    assert_eq!(
        RefusalCode::parse(&classified),
        Some(RefusalCode::UnsupportedVersion),
        "older core parse failure must become unsupported_version, got: {classified}"
    );
}

#[test]
fn effective_cap_takes_minimum_of_origin_and_destination_and_fails_closed_on_corrupt_meta() {
    let dir = temp_dir("t");
    // Without a destination override the machine budget still applies.
    let limit = crate::machines::health::collect_counts(&dir, 0, 0)
        .capacity
        .limit;
    assert_eq!(
        admission::effective_cap(dir.as_path(), Some(4)).unwrap(),
        Some(4.min(limit))
    );
    assert_eq!(
        admission::effective_cap(dir.as_path(), None).unwrap(),
        Some(limit)
    );

    // Destination this_mac.max_workers = 2 -> min(4, 2) = 2; min(1, 2) = 1; min(None, 2) = 2
    let mut f = meta::load(dir.as_path()).unwrap();
    f.this_mac.max_workers = Some(2);
    meta::save(dir.as_path(), &f).unwrap();
    assert_eq!(
        admission::effective_cap(dir.as_path(), Some(4)).unwrap(),
        Some(2)
    );
    assert_eq!(
        admission::effective_cap(dir.as_path(), Some(1)).unwrap(),
        Some(1)
    );
    assert_eq!(
        admission::effective_cap(dir.as_path(), None).unwrap(),
        Some(2)
    );

    // Corrupt sidecar fails closed instead of dropping cap
    std::fs::write(meta::path(dir.as_path()), b"{not valid json").unwrap();
    assert!(admission::effective_cap(dir.as_path(), Some(4)).is_err());
}

#[test]
fn staff_seat_up_emits_non_empty_core_receipt_on_start() {
    let mut seen_receipt: Option<String> = None;
    let fake_session: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "seat-1",
        "kind": "claude",
        "project": "/tmp/p",
        "cwd": "/tmp/p",
        "label": "Builder",
        "state": "running",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
    }))
    .unwrap();
    let staff_reply = Reply::Staff {
        route: None,
        task: "t1".into(),
        folder: Some(PathBuf::from("/tmp/p")),
        session: dummy_start(PathBuf::from("/tmp/p"), AgentKind::Claude),
        level: None,
        why: None,
        receipt: None,
    };
    let res = crate::ledger::seat_up(staff_reply, None, &mut |req| match req {
        Request::Session(crate::api::SessionReq::Start { receipt, .. }) => {
            seen_receipt = receipt;
            Ok(Reply::Started {
                session: fake_session.clone(),
                placed: None,
            })
        }
        _ => Ok(Reply::Ack),
    });
    assert!(res.is_ok());
    let rcpt = seen_receipt.expect("ledger::staff::seat_up must generate a core receipt");
    assert!(rcpt.starts_with("staff-"));
    assert!(admission::check_receipt(&rcpt).is_ok());
}

#[test]
fn durable_start_receipt_survives_sessions_save_and_reopen() {
    let dir = temp_dir("persist");
    let proj = dir.join("repo");
    std::fs::create_dir_all(&proj).unwrap();
    let session_json = serde_json::json!({
        "version": 1,
        "sessions": [{
            "id": "persisted-worker-1",
            "kind": "claude",
            "project": proj,
            "cwd": proj,
            "label": "Worker",
            "state": "closed",
            "agent_session_id": null,
            "agent_version": null,
            "untested": false,
            "pid": null,
            "parent": "epoch-lead-1",
            "start_receipt": "rcpt-restart-dedupe-1",
            "remote_worker": true
        }]
    });
    std::fs::write(
        dir.join("sessions.json"),
        serde_json::to_vec_pretty(&session_json).unwrap(),
    )
    .unwrap();

    // Reopen fresh Sessions (simulates destination core restart) and verify receipt lookup hits.
    let reopened = Sessions::open(&dir).unwrap();
    let hit = reopened
        .find_session_by_receipt(Some("epoch-lead-1"), "rcpt-restart-dedupe-1")
        .expect("persisted start_receipt must survive destination core restart");
    assert_eq!(hit.id, "persisted-worker-1");
    assert!(hit.remote_worker);
    assert_eq!(hit.start_receipt.as_deref(), Some("rcpt-restart-dedupe-1"));
    // Different caller scope must NOT collide on the same receipt string.
    assert!(
        reopened
            .find_session_by_receipt(Some("other-lead"), "rcpt-restart-dedupe-1")
            .is_none()
    );
    assert!(
        reopened
            .find_session_by_receipt(None, "rcpt-restart-dedupe-1")
            .is_none()
    );
}

#[test]
fn stale_cross_epoch_receipt_fails_closed_until_closed_or_failed_and_never_collides_across_leads() {
    let epoch1 = "11111111-1111-4111-8111-111111111111";
    let epoch2 = "22222222-2222-4222-8222-222222222222";
    let lead_a = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let lead_b = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

    let e1_a = crate::machines::forwarded_caller_id(epoch1, lead_a);
    let e2_a = crate::machines::forwarded_caller_id(epoch2, lead_a);
    let e2_b = crate::machines::forwarded_caller_id(epoch2, lead_b);
    assert_eq!(crate::machines::caller_lead_id(&e1_a), Some(lead_a));
    assert_eq!(crate::machines::caller_lead_id(&e2_a), Some(lead_a));
    assert_eq!(crate::machines::caller_lead_id(&e2_b), Some(lead_b));
    assert_eq!(crate::machines::caller_lead_id("not-a-uuid-lead"), None);
    assert_eq!(crate::machines::caller_lead_id(&format!("{epoch1}-")), None);
    assert_eq!(crate::machines::caller_lead_id(epoch1), None);

    let dir = temp_dir("stale-rcpt");
    let proj = dir.join("repo");
    std::fs::create_dir_all(&proj).unwrap();
    let session_json = serde_json::json!({
        "version": 1,
        "sessions": [{
            "id": "old-epoch-worker",
            "kind": "claude",
            "project": proj,
            "cwd": proj,
            "label": "Worker",
            "state": "resumable",
            "agent_session_id": "conv-1",
            "agent_version": null,
            "untested": false,
            "pid": null,
            "parent": e1_a,
            "start_receipt": "rcpt-cross-epoch-1",
            "remote_worker": true
        }]
    });
    std::fs::write(
        dir.join("sessions.json"),
        serde_json::to_vec_pretty(&session_json).unwrap(),
    )
    .unwrap();

    let mut sessions = Sessions::open(&dir).unwrap();

    // Resumable session under an old epoch is detected as stale for the same lead under a new epoch.
    assert_eq!(
        sessions
            .find_stale_receipt_session(&e2_a, "rcpt-cross-epoch-1")
            .as_deref(),
        Some("old-epoch-worker")
    );
    // Same epoch is NOT stale (same-epoch receipt dedupe handles it).
    assert_eq!(
        sessions.find_stale_receipt_session(&e1_a, "rcpt-cross-epoch-1"),
        None
    );
    // A different lead using the same receipt must NOT collide.
    assert_eq!(
        sessions.find_stale_receipt_session(&e2_b, "rcpt-cross-epoch-1"),
        None
    );
    // Active (Running) and Exited (unclosed) sessions under an old epoch also fail closed.
    sessions.set_state_for_test("old-epoch-worker", crate::api::SessionState::Running);
    assert_eq!(
        sessions
            .find_stale_receipt_session(&e2_a, "rcpt-cross-epoch-1")
            .as_deref(),
        Some("old-epoch-worker")
    );
    sessions.set_state_for_test("old-epoch-worker", crate::api::SessionState::Exited);
    assert_eq!(
        sessions
            .find_stale_receipt_session(&e2_a, "rcpt-cross-epoch-1")
            .as_deref(),
        Some("old-epoch-worker")
    );
    // Closed or Failed sessions under an old epoch allow a fresh start with the same receipt.
    sessions.set_state_for_test("old-epoch-worker", crate::api::SessionState::Closed);
    assert_eq!(
        sessions.find_stale_receipt_session(&e2_a, "rcpt-cross-epoch-1"),
        None
    );
    sessions.set_state_for_test("old-epoch-worker", crate::api::SessionState::Failed);
    assert_eq!(
        sessions.find_stale_receipt_session(&e2_a, "rcpt-cross-epoch-1"),
        None
    );
}

#[test]
fn inflight_cross_epoch_receipt_claim_fails_closed_without_blocking_other_leads() {
    let epoch1 = "11111111-1111-4111-8111-111111111111";
    let epoch2 = "22222222-2222-4222-8222-222222222222";
    let lead_a = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let lead_b = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

    let e1_a = crate::machines::forwarded_caller_id(epoch1, lead_a);
    let e2_a = crate::machines::forwarded_caller_id(epoch2, lead_a);
    let e2_b = crate::machines::forwarded_caller_id(epoch2, lead_b);
    let rcpt = format!("r-inflight-{}", crate::store::new_id().unwrap());

    let dir = temp_dir("inflight-stale");
    let registry = Mutex::new(Sessions::open(&dir).unwrap());

    // Simulate an in-flight slow worktree start from before origin restart: claimed in RECEIPTS,
    // not yet committed to `sessions.entries`.
    let mut old_claim = admission::ReceiptClaim::empty();
    {
        let sessions = registry.lock().unwrap();
        let (_s, hit) = admission::claim_or_wait_receipt(
            &registry,
            sessions,
            Some(e1_a.clone()),
            rcpt.clone(),
            &mut old_claim,
        )
        .unwrap();
        assert!(hit.is_none());
    }

    // New-epoch retry for the SAME lead must fail closed with `start_receipt_stale:`.
    let mut stale_claim = admission::ReceiptClaim::empty();
    {
        let sessions = registry.lock().unwrap();
        let err = admission::claim_or_wait_receipt(
            &registry,
            sessions,
            Some(e2_a.clone()),
            rcpt.clone(),
            &mut stale_claim,
        )
        .map(|(_, hit)| hit)
        .expect_err("in-flight cross-epoch retry for the same lead must fail closed");
        assert!(
            err.contains("start_receipt_stale:"),
            "expected start_receipt_stale:, got: {err}"
        );
    }

    // A different lead using the same receipt string must NOT be blocked.
    let mut other_lead_claim = admission::ReceiptClaim::empty();
    {
        let sessions = registry.lock().unwrap();
        let (_s, hit) = admission::claim_or_wait_receipt(
            &registry,
            sessions,
            Some(e2_b),
            rcpt.clone(),
            &mut other_lead_claim,
        )
        .expect("different lead must not be blocked by lead_a's in-flight claim");
        assert!(hit.is_none());
    }

    // Once the old in-flight claim is released (e.g. prepare failed), lead_a can start fresh.
    drop(old_claim);
    let mut fresh_claim = admission::ReceiptClaim::empty();
    {
        let sessions = registry.lock().unwrap();
        let (_s, hit) = admission::claim_or_wait_receipt(
            &registry,
            sessions,
            Some(e2_a),
            rcpt,
            &mut fresh_claim,
        )
        .expect("after old in-flight claim drops, new-epoch retry should be allowed");
        assert!(hit.is_none());
    }
}

#[test]
fn same_epoch_receipt_match_takes_precedence_over_cross_epoch_stale_check() {
    let epoch1 = "11111111-1111-4111-8111-111111111111";
    let epoch2 = "22222222-2222-4222-8222-222222222222";
    let lead_a = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    let e1_a = crate::machines::forwarded_caller_id(epoch1, lead_a);
    let e2_a = crate::machines::forwarded_caller_id(epoch2, lead_a);

    let dir = temp_dir("same-epoch-first");
    let proj = dir.join("repo");
    std::fs::create_dir_all(&proj).unwrap();
    let session_json = serde_json::json!({
        "version": 1,
        "sessions": [
            {
                "id": "old-epoch-worker",
                "kind": "claude",
                "project": proj,
                "cwd": proj,
                "label": "Old",
                "state": "resumable",
                "agent_session_id": "conv-old",
                "agent_version": null,
                "untested": false,
                "pid": null,
                "parent": e1_a,
                "start_receipt": "rcpt-same-epoch-wins",
                "remote_worker": true
            },
            {
                "id": "current-epoch-worker",
                "kind": "claude",
                "project": proj,
                "cwd": proj,
                "label": "Current",
                "state": "resumable",
                "agent_session_id": "conv-cur",
                "agent_version": null,
                "untested": false,
                "pid": null,
                "parent": e2_a,
                "start_receipt": "rcpt-same-epoch-wins",
                "remote_worker": true
            }
        ]
    });
    std::fs::write(
        dir.join("sessions.json"),
        serde_json::to_vec_pretty(&session_json).unwrap(),
    )
    .unwrap();

    let registry = Mutex::new(Sessions::open(&dir).unwrap());
    let mut claim = admission::ReceiptClaim::empty();
    let sessions = registry.lock().unwrap();
    let (_s, hit) = admission::claim_or_wait_receipt(
        &registry,
        sessions,
        Some(e2_a),
        "rcpt-same-epoch-wins".into(),
        &mut claim,
    )
    .expect("same-epoch match must return the current-epoch session cleanly");
    match hit {
        Some(Reply::Started { session, .. }) => assert_eq!(session.id, "current-epoch-worker"),
        other => panic!("expected Started for current-epoch-worker, got: {other:?}"),
    }
}

#[test]
fn default_remote_start_routes_mapped_project_and_refuses_unmapped_without_fallback() {
    let dir = temp_dir("route");
    let local_proj = dir.join("local-repo");
    let unmapped_proj = dir.join("unmapped-repo");
    std::fs::create_dir_all(&local_proj).unwrap();
    std::fs::create_dir_all(&unmapped_proj).unwrap();
    let canon_local = std::fs::canonicalize(&local_proj).unwrap();
    let canon_unmapped = std::fs::canonicalize(&unmapped_proj).unwrap();

    std::fs::write(
        dir.join("settings.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "machines": {
                "mbp": {
                    "host": "mbp.local",
                    "projects": {
                        canon_local.to_str().unwrap(): "/tmp/remote-repo"
                    }
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let ledger = crate::ledger::Ledger::open(&dir);
    ledger
        .set_rule(&canon_local, |p| {
            p.default_machine = Some("mbp".into());
            Ok(())
        })
        .unwrap();
    ledger
        .set_rule(&canon_unmapped, |p| {
            p.default_machine = Some("mbp".into());
            Ok(())
        })
        .unwrap();

    let sessions = Sessions::open(&dir).unwrap();
    let env = BTreeMap::new();

    // Mapped project -> rewritten to remote project path with receipt preserved.
    let mut start = dummy_start(local_proj.clone(), AgentKind::Claude);
    start.worktree = true;
    let routed = default_remote_start(
        &sessions,
        &dir,
        &start,
        None,
        &env,
        Some("rcpt-route-1"),
        false,
    )
    .unwrap()
    .expect("mapped project with default_machine must route to mbp");
    assert_eq!(routed.0, "mbp");
    match routed.1 {
        Request::Session(crate::api::SessionReq::Start {
            session,
            folder,
            receipt,
            ..
        }) => {
            assert_eq!(session.project, PathBuf::from("/tmp/remote-repo"));
            assert!(session.worktree);
            assert!(folder.is_none());
            assert_eq!(receipt.as_deref(), Some("rcpt-route-1"));
        }
        other => panic!("expected rewritten Start, got {other:?}"),
    }

    // Unmapped project -> fails closed with project_not_allowed (zero silent local fallback).
    let unmapped_start = dummy_start(unmapped_proj, AgentKind::Claude);
    let err = default_remote_start(&sessions, &dir, &unmapped_start, None, &env, None, false)
        .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&err),
        Some(RefusalCode::ProjectNotAllowed)
    );
}

#[test]
fn durable_staff_receipt_reused_across_retries_and_cleared_on_assign() {
    let dir = temp_dir("durable-staff-receipt");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();

    let ledger = crate::ledger::Ledger::open(&dir);
    let (task, _) = ledger
        .make(&canon, None, "Ship feature", &[], false, 1000)
        .unwrap();

    let r1 = ledger
        .staffing_key(&task.id, "builder", "", |_| false)
        .unwrap();
    let r2 = ledger
        .staffing_key(&task.id, "builder", "", |_| false)
        .unwrap();
    assert_eq!(
        r1, r2,
        "retry before assign must reuse the exact persisted staff receipt"
    );
    assert!(!r1.contains("builder"));

    // Bind exactly as a routed start does before assignment.
    use crate::sessions::launch_plan;
    launch_plan::tests::verified(&dir, &canon, crate::accounts::Agent::Codex);
    let core = std::sync::Mutex::new(crate::sessions::Sessions::open(&dir).unwrap());
    let route = launch_plan::explain(&core, &dir, &task, "Builder", None).unwrap();
    let stamp = serde_json::from_value(route["winner"].clone()).unwrap();
    ledger
        .bind_route(&task.id, &r1, "s-builder", &stamp, None, false)
        .unwrap();
    ledger
        .seat_as(
            &task.id,
            "s-builder",
            "Builder · Ship feature",
            None,
            2000,
            &|_| true,
            false,
            None,
        )
        .unwrap();
    // Re-staffing the SAME role ("Builder") after seat_as must produce a brand-new receipt.
    let r3 = ledger
        .staffing_key(&task.id, "builder", "", |_| false)
        .unwrap();
    assert_ne!(
        r3, r1,
        "seat_as must finish the attempt so the same role gets a fresh receipt"
    );
    assert!(!r3.contains("builder"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_remote_start_ignores_corrupt_machines_json_when_project_has_no_default() {
    let dir = temp_dir("corrupt-machines-no-default");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();

    // Corrupt machines.json must NOT block projects without Place.default_machine.
    std::fs::write(dir.join("machines.json"), b"{corrupt").unwrap();
    let core = Sessions::open(&dir).unwrap();
    let start = dummy_start(canon, AgentKind::Claude);
    let routed =
        default_remote_start(&core, &dir, &start, None, &BTreeMap::new(), None, false).unwrap();
    assert!(routed.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn access_ceiling_catches_equals_and_flag_pair_forms_without_false_positive() {
    let base = dummy_start(PathBuf::from("/tmp/p"), AgentKind::Codex);

    let mut eq_perm = base.clone();
    eq_perm.args = vec!["--permission-mode=bypassPermissions".into()];
    assert_eq!(
        RefusalCode::parse(
            &admission::check_access_ceiling(MachineAccess::ApprovalRequired, true, &eq_perm)
                .unwrap_err()
        ),
        Some(RefusalCode::ApprovalRequired)
    );

    let mut pair_never = base.clone();
    pair_never.args = vec!["-a".into(), "never".into()];
    assert_eq!(
        RefusalCode::parse(
            &admission::check_access_ceiling(MachineAccess::ApprovalRequired, true, &pair_never)
                .unwrap_err()
        ),
        Some(RefusalCode::ApprovalRequired)
    );

    for extra in [
        vec!["-anever"],
        vec!["--sandbox", "danger-full-access"],
        vec!["-s", "danger-full-access"],
        vec!["-c", "approval_policy=never"],
    ] {
        let mut s = base.clone();
        s.args = extra.into_iter().map(str::to_string).collect();
        assert_eq!(
            RefusalCode::parse(
                &admission::check_access_ceiling(MachineAccess::ApprovalRequired, true, &s)
                    .unwrap_err()
            ),
            Some(RefusalCode::ApprovalRequired)
        );
    }

    let mut prose_never = base;
    prose_never.args = vec!["never".into()];
    assert!(
        admission::check_access_ceiling(MachineAccess::ApprovalRequired, true, &prose_never)
            .is_ok()
    );
}

#[test]
fn default_remote_start_preserves_local_worktree_and_fails_closed_on_corrupt_ledger() {
    let dir = temp_dir("local-worktree-and-corrupt-ledger");
    let proj = dir.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();

    // Set Place.default_machine = "mbp"
    let ledger = crate::ledger::Ledger::open(&dir);
    ledger
        .set_rule(&canon, |p| {
            p.default_machine = Some("mbp".into());
            Ok(())
        })
        .unwrap();

    let core = Sessions::open(&dir).unwrap();
    let start = dummy_start(canon.clone(), AgentKind::Claude);
    // When an explicit local worktree folder is provided, stay on This Mac (never drop folder).
    let wt_dir = dir.join("wt-1");
    let routed = default_remote_start(
        &core,
        &dir,
        &start,
        Some(&wt_dir),
        &BTreeMap::new(),
        None,
        false,
    )
    .unwrap();
    assert!(
        routed.is_none(),
        "local worktree folder must not be dropped to route remotely"
    );

    // Corrupt ledger.json must fail closed (Err), never silently fall back to local.
    std::fs::write(dir.join("ledger.json"), b"{corrupt").unwrap();
    assert!(project_default_machine(&dir, &canon).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn slot_guard_recovers_and_releases_slot_even_after_mutex_poison() {
    let dir = temp_dir("slot-guard-poison");
    let registry = Arc::new(Mutex::new(Sessions::open(&dir).unwrap()));
    let tok = registry
        .lock()
        .unwrap()
        .reserve_worker_slot(Some(1))
        .unwrap();

    let reg2 = registry.clone();
    let _ = std::thread::spawn(move || {
        let _g = reg2.lock().unwrap();
        panic!("deliberate poison");
    })
    .join();

    {
        let _guard = SlotGuard::new(&registry, tok);
    }
    let mut sessions = registry.lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        sessions.reserve_worker_slot(Some(1)).is_ok(),
        "slot must have been released despite poisoned mutex"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_active_workers_excludes_ended_agent_with_lingering_shell() {
    let dir = temp_dir("remote-active-workers");
    let mut sessions = Sessions::open(&dir).unwrap();
    let ended: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "remote-ended-1",
        "kind": "claude",
        "project": "/tmp/p",
        "cwd": "/tmp/p",
        "label": "Worker",
        "state": "running",
        "agent_ended": true,
        "remote_worker": true,
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
    }))
    .unwrap();
    sessions.remote.cache.insert("other".into(), vec![ended]);
    assert_eq!(
        sessions.remote_active_workers("other"),
        Some(0),
        "ended remote agent with lingering shell must not count as active worker"
    );

    let live: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "remote-live-1",
        "kind": "claude",
        "project": "/tmp/p",
        "cwd": "/tmp/p",
        "label": "Worker",
        "state": "running",
        "agent_ended": false,
        "remote_worker": true,
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
    }))
    .unwrap();
    sessions.remote.cache.insert("other".into(), vec![live]);
    assert_eq!(
        sessions.remote_active_workers("other"),
        Some(1),
        "live remote worker must count as active worker"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A peer's permission card answered from here: what the peer's session read (`after_reading` on its card) and what the
/// local caller read both keep the yes the owner's; the deny still goes through.
#[test]
fn a_peer_card_yes_is_the_owner_s_after_outside_content() {
    let dir = temp_dir("peer-taint");
    let local_proj = dir.join("local");
    std::fs::create_dir_all(&local_proj).unwrap();
    let local_proj = local_proj.canonicalize().unwrap();
    let remote_proj = PathBuf::from("/srv/proj");
    let mut sessions = Sessions::open(dir.as_path()).unwrap();
    for request in [
        Request::Machine(crate::api::MachineReq::AddMachine {
            alias: "mbp".into(),
            host: "mbp.local".into(),
            user: None,
            port: None,
            replace: false,
        }),
        Request::Machine(crate::api::MachineReq::MachineSet {
            alias: "mbp".into(),
            access: Some(MachineAccess::FullAccess),
            projects: Some(BTreeMap::from([(local_proj.clone(), remote_proj.clone())])),
        }),
        Request::Permission(crate::api::PermissionReq::PermissionAnswers {
            project: local_proj.clone(),
            on: true,
        }),
    ] {
        sessions.handle(request).unwrap();
    }
    let worker = |after_reading: Option<&str>| -> crate::api::Session {
        serde_json::from_value(serde_json::json!({
            "id": "w1", "kind": "claude", "project": remote_proj, "cwd": remote_proj, "label": "Worker",
            "state": "running", "agent_session_id": null, "agent_version": null, "untested": false, "pid": null,
            "pending": [{"id": "d1", "session_id": "w1", "scope": "s", "kind": "permission", "text": "ls",
                "choices": [], "sources": ["hook"], "observed_at": 1, "actionable": true, "reconciled": true,
                "hook_event_id": null, "risky": false, "after_reading": after_reading}],
        }))
        .unwrap()
    };
    let answer = |answer| {
        Request::Approval(crate::api::ApprovalReq::Answer {
            item: "d1".into(),
            answer,
            confirmed: true,
        })
    };
    let caller = Caller {
        id: "lead-1".into(),
        project: local_proj.clone(),
    };
    let refused = Err(crate::grants::AFTER_READING.to_string());
    // The peer's session read mail.
    sessions
        .remote
        .cache
        .insert("mbp".into(), vec![worker(Some("mail"))]);
    let yes = sessions.remote_authorize(
        Some(&caller),
        "mbp",
        None,
        &answer(crate::queue::Answer::AllowOnce),
    );
    assert_eq!(yes.map(|_| ()), refused);
    let no = sessions.remote_authorize(
        Some(&caller),
        "mbp",
        None,
        &answer(crate::queue::Answer::Deny),
    );
    // Past the answer check (this caller started no worker, so the session grants refuse it next).
    assert_ne!(no.map(|_| ()), refused);
    // The peer's session read nothing, but the caller is no session the core sees.
    sessions
        .remote
        .cache
        .insert("mbp".into(), vec![worker(None)]);
    let yes = sessions.remote_authorize(
        Some(&caller),
        "mbp",
        None,
        &answer(crate::queue::Answer::AllowOnce),
    );
    assert_eq!(yes.map(|_| ()), refused);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A peer that sends no `after_reading` (an older core) is read as one whose caller read another tool's results; an
/// explicit `null` is a caller that read none.
#[test]
fn a_caller_without_after_reading_fails_closed() {
    let read = |extra: &str| -> crate::machines::Caller {
        serde_json::from_str(&format!(r#"{{"id": "c1", "project": "/srv/p"{extra}}}"#)).unwrap()
    };
    use crate::team::Source;
    assert_eq!(read("").after_reading, Some(Source::Tool));
    assert_eq!(read(r#", "after_reading": null"#).after_reading, None);
    assert_eq!(
        read(r#", "after_reading": "web""#).after_reading,
        Some(Source::Web)
    );
    let clean = read(r#", "after_reading": null"#);
    let sent = serde_json::to_value(&clean).unwrap();
    assert!(sent["after_reading"].is_null() && sent.get("after_reading").is_some());
}

/// A local caller that read outside content forwards no yes to a peer: its answer, its keys and its agent keys all go
/// with `permission_answers` off and its mark, so an older peer that reads only the switch keeps the yes the owner's.
#[test]
fn a_caller_that_read_outside_content_forwards_no_yes_to_a_peer() {
    let dir = temp_dir("peer-taint-keys");
    let local_proj = dir.join("local");
    std::fs::create_dir_all(&local_proj).unwrap();
    let local_proj = local_proj.canonicalize().unwrap();
    let remote_proj = PathBuf::from("/srv/proj");
    let mut sessions = Sessions::open(dir.as_path()).unwrap();
    for request in [
        Request::Machine(crate::api::MachineReq::AddMachine {
            alias: "mbp".into(),
            host: "mbp.local".into(),
            user: None,
            port: None,
            replace: false,
        }),
        Request::Machine(crate::api::MachineReq::MachineSet {
            alias: "mbp".into(),
            access: Some(MachineAccess::FullAccess),
            projects: Some(BTreeMap::from([(local_proj.clone(), remote_proj.clone())])),
        }),
        Request::Permission(crate::api::PermissionReq::PermissionAnswers {
            project: local_proj.clone(),
            on: true,
        }),
    ] {
        sessions.handle(request).unwrap();
    }
    let worker: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "w1", "kind": "claude", "project": remote_proj, "cwd": remote_proj, "label": "Worker",
        "state": "running", "agent_session_id": null, "agent_version": null, "untested": false, "pid": null,
        "pending": [{"id": "d1", "session_id": "w1", "scope": "s", "kind": "permission", "text": "ls",
            "choices": [], "sources": ["hook"], "observed_at": 1, "actionable": true, "reconciled": true,
            "hook_event_id": null, "risky": false}],
    }))
    .unwrap();
    sessions.remote.cache.insert("mbp".into(), vec![worker]);
    let caller = Caller {
        id: "lead-2".into(),
        project: local_proj.clone(),
    };
    // A caller the core knows read nothing: here a peer's own caller, whose core said so.
    sessions.remote.callers.insert(
        caller.id.clone(),
        crate::machines::Caller {
            id: caller.id.clone(),
            project: local_proj.clone(),
            permission_answers: true,
            after_reading: None,
            access: None,
        },
    );
    sessions.remote.children.insert(
        ("mbp".into(), "w1".into()),
        crate::machines::Child {
            parent: caller.id.clone(),
            project: remote_proj.clone(),
        },
    );
    let answer = |answer| {
        Request::Approval(crate::api::ApprovalReq::Answer {
            item: "d1".into(),
            answer,
            confirmed: true,
        })
    };
    let keys = [
        Request::Chat(crate::api::ChatReq::SendKeys {
            id: "w1".into(),
            keys: vec!["1".into()],
            seen: vec![],
            composer: false,
        }),
        Request::Session(crate::api::SessionReq::AgentKeys {
            id: "w1".into(),
            keys: vec!["1".into()],
        }),
    ];
    let sent = |sessions: &mut Sessions, request: &Request| match sessions.remote_authorize(
        Some(&caller),
        "mbp",
        None,
        request,
    ) {
        Ok(Request::Machine(crate::api::MachineReq::Forwarded { caller, .. })) => {
            (caller.permission_answers, caller.after_reading)
        }
        other => panic!("{other:?}"),
    };
    use crate::team::Source;
    for request in keys
        .iter()
        .chain([&answer(crate::queue::Answer::AllowOnce)])
    {
        assert_eq!(sent(&mut sessions, request), (true, None), "{request:?}");
    }
    crate::team::mark_outside(&dir, &caller.id, Source::Web).unwrap();
    for request in keys.iter().chain([&answer(crate::queue::Answer::Deny)]) {
        assert_eq!(
            sent(&mut sessions, request),
            (false, Some(Source::Web)),
            "{request:?}"
        );
    }
    let yes = sessions.remote_authorize(
        Some(&caller),
        "mbp",
        None,
        &answer(crate::queue::Answer::AllowOnce),
    );
    assert_eq!(
        yes.map(|_| ()),
        Err(crate::grants::AFTER_READING.to_string())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn admission_mode_from_start_and_ceiling_honor_typed_permission_mode() {
    use crate::api::CanonicalMode;
    use crate::machines::place::PermissionMode;

    let mk = |mode: Option<CanonicalMode>, args: &[&str]| StartSession {
        args: args.iter().map(|s| (*s).to_string()).collect(),
        permission_mode: mode.map(Into::into),
        ..dummy_start(PathBuf::from("/tmp/proj"), AgentKind::Codex)
    };

    assert_eq!(
        admission::mode_from_start(&mk(Some(CanonicalMode::FullAccess), &[])),
        PermissionMode::FullAccess
    );
    assert_eq!(
        admission::mode_from_start(&mk(Some(CanonicalMode::Auto), &[])),
        PermissionMode::Auto
    );
    assert_eq!(
        admission::mode_from_start(&mk(Some(CanonicalMode::AcceptEdits), &[])),
        PermissionMode::AcceptEdits
    );
    assert_eq!(
        admission::mode_from_start(&mk(Some(CanonicalMode::Manual), &[])),
        PermissionMode::Manual
    );
    assert_eq!(
        admission::mode_from_start(&mk(Some(CanonicalMode::Plan), &[])),
        PermissionMode::Manual
    );
    // Takes the higher required link access across raw args and typed permission_mode.
    assert_eq!(
        admission::mode_from_start(&mk(
            Some(CanonicalMode::Manual),
            &["--dangerously-bypass-approvals-and-sandbox"]
        )),
        PermissionMode::FullAccess
    );
    assert_eq!(
        admission::mode_from_start(&mk(
            Some(CanonicalMode::Auto),
            &["--model", "example-model"]
        )),
        PermissionMode::Auto
    );
    let claude_raw_accept = StartSession {
        args: vec!["--permission-mode".into(), "acceptEdits".into()],
        permission_mode: Some(CanonicalMode::Manual.into()),
        ..dummy_start(PathBuf::from("/tmp/proj"), AgentKind::Claude)
    };
    assert_eq!(
        admission::mode_from_start(&claude_raw_accept),
        PermissionMode::AcceptEdits
    );

    // Ceiling enforcement: FullAccess requires FullAccess + Allow Full access ON.
    assert!(
        admission::check_access_ceiling(
            MachineAccess::FullAccess,
            true,
            &mk(Some(CanonicalMode::FullAccess), &[])
        )
        .is_ok()
    );
    let clamped_err = admission::check_access_ceiling(
        MachineAccess::FullAccess,
        false,
        &mk(Some(CanonicalMode::FullAccess), &[]),
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&clamped_err),
        Some(RefusalCode::ApprovalRequired)
    );
    let ask_cap_err = admission::check_access_ceiling(
        MachineAccess::ApprovalRequired,
        true,
        &mk(Some(CanonicalMode::Auto), &[]),
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&ask_cap_err),
        Some(RefusalCode::ApprovalRequired)
    );
    assert!(
        admission::check_access_ceiling(
            MachineAccess::ApprovalRequired,
            true,
            &mk(Some(CanonicalMode::Plan), &[])
        )
        .is_ok()
    );
}

#[test]
fn forwarded_start_worktree_busy_retry_commits_and_charges_once() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let project = home.join("project");
    std::fs::create_dir(&project).unwrap();
    let registry = Mutex::new(Sessions::open(&home).unwrap());
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/acp/fake_agent.py"
    );
    let log = home.join("agent.log");
    std::fs::write(
        home.join("agents.toml"),
        format!(
            r#"[[agent]]
name = "fake"
command = "/usr/bin/python3"
args = [{fake:?}, {log:?}]
env = []
"#
        ),
    )
    .unwrap();
    let hash = crate::approval::agent_status(&home, "fake").unwrap().hash;
    crate::approval::grant_agent(&home, "fake", &hash).unwrap();
    let mut worker = dummy_start(project.clone(), AgentKind::Acp);
    worker.args.push("fake".into());
    let lock = std::fs::File::create(home.join("worktrees.lock")).unwrap();
    lock.lock().unwrap();
    let start = |caller_project| {
        let caller = Caller {
            project: caller_project,
            id: "lead".into(),
        };
        super::forwarded_start(
            &registry,
            registry.lock().unwrap(),
            &home,
            &caller,
            None,
            worker.clone(),
            None,
            BTreeMap::new(),
            None,
            &std::sync::atomic::AtomicBool::new(false),
            Some(1),
        )
    };
    let busy = start(home.clone()).unwrap_err();
    drop(lock);
    let file = home.join("place-starts.json");
    assert_eq!(busy, "worktree operation in progress");
    assert!(!file.exists(), "busy retries must not charge the place");
    // Once the worktree check is no longer needed, the reservation can commit.
    start(project.clone()).unwrap();
    registry.lock().unwrap().stop().unwrap();
    let windows: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(
        windows[project.to_str().unwrap()]["starts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
