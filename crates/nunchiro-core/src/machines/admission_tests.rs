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
    path::PathBuf,
    sync::{Arc, Barrier, Mutex},
    time::Instant,
};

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
        .handle(Request::AddMachine {
            alias: "mbp".into(),
            host: "mbp.local".into(),
            user: None,
            port: None,
            replace: false,
        })
        .unwrap();
    sessions
        .handle(Request::MachineSet {
            alias: "mbp".into(),
            access: Some(MachineAccess::ApprovalRequired),
            projects: Some(BTreeMap::from([(local_proj.clone(), remote_proj.clone())])),
        })
        .unwrap();
    sessions
        .handle(Request::MachineMetaSet {
            target: MetaTarget::Alias {
                alias: "mbp".into(),
            },
            role_note: None,
            max_workers: Some(Some(3)),
        })
        .unwrap();

    // 1. Owner start -> wrapped in Admit { cap: Some(3), start: MachineStart { .. } }
    let start_req = Request::Start {
        session: dummy_start(remote_proj.clone(), AgentKind::Claude),
        folder: None,
        env: BTreeMap::new(),
        receipt: Some("rcpt-owner-1".into()),
    };
    let wrapped = sessions
        .remote_authorize(None, "mbp", Some(3), &start_req)
        .unwrap();
    match wrapped {
        Request::Admit { cap, start } => {
            assert_eq!(cap, Some(3));
            assert!(matches!(*start, Request::MachineStart { .. }));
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
            &Request::Start {
                session: bypass,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            },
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
        Request::Admit { cap, start } => {
            assert_eq!(cap, Some(3));
            match *start {
                Request::Forwarded { request, .. } => {
                    assert_eq!(admission::start_receipt_of(&request), Some("rcpt-owner-1"));
                }
                other => panic!("expected Forwarded inside Admit, got {other:?}"),
            }
        }
        other => panic!("expected Admit wrapping Forwarded, got {other:?}"),
    }

    // 5. Direct Admit from caller is refused
    let bad_admit = Request::Admit {
        cap: Some(1),
        start: Box::new(start_req),
    };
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
    let req = Request::Admit {
        cap: Some(2),
        start: Box::new(Request::MachineStart {
            access: MachineAccess::ApprovalRequired,
            start: Box::new(Request::List),
        }),
    };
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
    // Default (no sidecar): uses origin cap
    assert_eq!(
        admission::effective_cap(dir.as_path(), Some(4)).unwrap(),
        Some(4)
    );
    assert_eq!(admission::effective_cap(dir.as_path(), None).unwrap(), None);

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
        task: "t1".into(),
        folder: Some(PathBuf::from("/tmp/p")),
        session: dummy_start(PathBuf::from("/tmp/p"), AgentKind::Claude),
        level: None,
        why: None,
        receipt: None,
    };
    let res = crate::ledger::seat_up(staff_reply, None, &mut |req| match req {
        Request::Start { receipt, .. } => {
            seen_receipt = receipt;
            Ok(Reply::Started {
                session: fake_session.clone(),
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
    let routed = admission::default_remote_start(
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
        Request::Start {
            session,
            folder,
            receipt,
            ..
        } => {
            assert_eq!(session.project, PathBuf::from("/tmp/remote-repo"));
            assert!(session.worktree);
            assert!(folder.is_none());
            assert_eq!(receipt.as_deref(), Some("rcpt-route-1"));
        }
        other => panic!("expected rewritten Start, got {other:?}"),
    }

    // Unmapped project -> fails closed with project_not_allowed (zero silent local fallback).
    let unmapped_start = dummy_start(unmapped_proj, AgentKind::Claude);
    let err =
        admission::default_remote_start(&sessions, &dir, &unmapped_start, None, &env, None, false)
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

    let r1 = ledger.ensure_staff_receipt(&task.id, "Builder").unwrap();
    let r2 = ledger.ensure_staff_receipt(&task.id, "Builder").unwrap();
    assert_eq!(
        r1, r2,
        "retry before assign must reuse the exact persisted staff receipt"
    );
    assert!(r1.starts_with("staff-builder-"));

    // Assigning a seat clears staff_receipt so a later role staffing gets a fresh receipt.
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
    let r3 = ledger.ensure_staff_receipt(&task.id, "Builder").unwrap();
    assert_ne!(
        r3, r1,
        "seat_as must clear staff_receipt so re-staffing the same role gets a fresh receipt"
    );
    assert!(r3.starts_with("staff-builder-"));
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
        admission::default_remote_start(&core, &dir, &start, None, &BTreeMap::new(), None, false)
            .unwrap();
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
            &admission::check_access_ceiling(MachineAccess::ApprovalRequired, &eq_perm)
                .unwrap_err()
        ),
        Some(RefusalCode::ApprovalRequired)
    );

    let mut pair_never = base.clone();
    pair_never.args = vec!["-a".into(), "never".into()];
    assert_eq!(
        RefusalCode::parse(
            &admission::check_access_ceiling(MachineAccess::ApprovalRequired, &pair_never)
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
                &admission::check_access_ceiling(MachineAccess::ApprovalRequired, &s).unwrap_err()
            ),
            Some(RefusalCode::ApprovalRequired)
        );
    }

    let mut prose_never = base;
    prose_never.args = vec!["never".into()];
    assert!(admission::check_access_ceiling(MachineAccess::ApprovalRequired, &prose_never).is_ok());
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
    let routed = admission::default_remote_start(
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
    assert!(admission::project_default_machine(&dir, &canon).is_err());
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
