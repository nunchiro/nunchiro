//! ORCH-2 O2-10 integration tests: live liveness switch, 3-strike breaker + depth fence,
//! `agent failover` allowlist & `Place.failover` policy wiring, and `QuotaHeld` parent wake.
use super::*;
use std::sync::Mutex;

fn short_home(tag: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/ns-o210-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn idle_script(home: &Path) -> PathBuf {
    let script = home.join("idle.sh");
    // Written once: a second write empties the file for a moment, and the first shell, just starting, reads it and ends.
    if script.exists() {
        return script;
    }
    fs::write(
        &script,
        "#!/bin/sh\nstty raw -echo\ni=0; while [ ! -f stop ] && [ $i -lt 2400 ]; do sleep 0.05; i=$((i+1)); done\n",
    )
    .unwrap();
    fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    script
}

fn start_shell(core: &mut Sessions, home: &Path, project: &Path, label: &str) -> String {
    let script = idle_script(home);
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: project.into(),
            worktree: false,
            label: label.into(),
            args: vec![script.to_str().unwrap().into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    id
}

#[test]
fn o2_10_depth_fence_enforces_global_orch_depth_default_and_owner_override() {
    let home = short_home("depth");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();

    // Build a chain: root (depth 0) -> d1 (depth 1) -> d2 (depth 2) -> d3 (depth 3).
    let root = start_shell(&mut core, &home, &proj, "root");
    let d1 = start_shell(&mut core, &home, &proj, "d1");
    let d2 = start_shell(&mut core, &home, &proj, "d2");
    let d3 = start_shell(&mut core, &home, &proj, "d3");
    core.entries.get_mut(&d1).unwrap().meta.parent = Some(root.clone());
    core.entries.get_mut(&d2).unwrap().meta.parent = Some(d1.clone());
    core.entries.get_mut(&d3).unwrap().meta.parent = Some(d2.clone());

    assert_eq!(core.session_depth(&root), 0);
    assert_eq!(core.session_depth(&d1), 1);
    assert_eq!(core.session_depth(&d2), 2);
    assert_eq!(core.session_depth(&d3), 3);

    // Default orch.depth = 3: depth 2 passes, depth 3 is refused with `depth_limit`.
    assert!(core.check_depth(&d2).is_ok());
    let err = core.check_depth(&d3).unwrap_err();
    assert!(
        err.starts_with("depth_limit: depth 3 reached (owner limit)"),
        "{err}"
    );
    // `launch_as` refuses a depth-3 caller starting a Claude child.
    let caller = crate::grants::Caller {
        id: d3.clone(),
        project: proj.clone(),
    };
    let res = core.launch_as(
        Some(&caller),
        StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: proj.clone(),
            worktree: false,
            label: "too-deep".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        },
        false,
    );
    let err = res.err().expect("depth 3 must refuse");
    assert!(err.starts_with("depth_limit:"), "{err}");

    // Owner lowers orch.depth to 1: depth 1 is now refused, depth 0 still passes.
    core.settings
        .features
        .insert(crate::caps::DEPTH_KEY.into(), serde_json::json!(1));
    assert!(core.check_depth(&root).is_ok());
    let err1 = core.check_depth(&d1).unwrap_err();
    assert!(err1.starts_with("depth_limit: depth 1 reached"), "{err1}");

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn o2_10_failover_account_allowlist_and_next_account_selection() {
    let home = short_home("allow");
    // Strict allowlist: ONLY caller's own, place account, or Place.failover.
    let failover = vec!["backup-1".to_string(), "backup-2".to_string()];
    assert!(failover::account_permitted(
        "own-acct",
        Some("own-acct"),
        Some("place-acct"),
        &failover
    ));
    assert!(failover::account_permitted(
        "place-acct",
        Some("own-acct"),
        Some("place-acct"),
        &failover
    ));
    assert!(failover::account_permitted(
        "backup-2",
        Some("own-acct"),
        Some("place-acct"),
        &failover
    ));
    // Any other account is strictly refused!
    assert!(!failover::account_permitted(
        "secret-owner-acct",
        Some("own-acct"),
        Some("place-acct"),
        &failover
    ));
    // Empty label ("Your own") is refused when caller itself is on a labeled account.
    assert!(!failover::account_permitted(
        "",
        Some("own-acct"),
        Some("place-acct"),
        &failover
    ));
    // Empty label is allowed when caller itself runs on "Your own" (None).
    assert!(failover::account_permitted(
        "",
        None,
        Some("place-acct"),
        &failover
    ));

    // Register two Claude accounts so `next_failover_account` skips current exhausted account in order.
    let acct1 = home.join("accounts/claude/acct1");
    let acct2 = home.join("accounts/claude/acct2");
    fs::create_dir_all(&acct1).unwrap();
    fs::create_dir_all(&acct2).unwrap();
    fs::write(
        home.join("accounts.toml"),
        "version = 1\n\
         [[accounts]]\nagent = \"claude\"\nid = \"acct1\"\nlabel = \"official\"\n\
         [[accounts]]\nagent = \"claude\"\nid = \"acct2\"\nlabel = \"second\"\n",
    )
    .unwrap();
    let list = vec!["official".into(), "second".into()];
    assert_eq!(
        failover::next_failover_account(
            &home,
            crate::accounts::Agent::Claude,
            Some("official"),
            &list,
            &[],
        ),
        Some("second".into())
    );
    assert_eq!(
        failover::next_failover_account(
            &home,
            crate::accounts::Agent::Claude,
            Some("second"),
            &list,
            &[],
        ),
        Some("official".into())
    );
    // When only one account exists and it's the current exhausted one -> None.
    assert_eq!(
        failover::next_failover_account(
            &home,
            crate::accounts::Agent::Claude,
            Some("official"),
            &["official".into()],
            &[],
        ),
        None
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn o2_10_failover_serve_refuses_unauthorized_account_and_raises_needs_you_when_none_available() {
    let home = short_home("serve");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let seat_id = start_shell(&mut core, &home, &proj, "Builder");
    core.entries.get_mut(&seat_id).unwrap().meta.kind = AgentKind::Claude;
    core.entries.get_mut(&seat_id).unwrap().meta.account = Some("official".into());
    core.entries
        .get_mut(&seat_id)
        .unwrap()
        .meta
        .agent_session_id = Some("11111111-2222-4333-8444-555555555555".into());

    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger
        .make(&proj, None, "Quota item", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(crate::ledger::Seat {
                session: seat_id.clone(),
                name: "Builder".into(),
                role: "builder".into(),
                writes: true,
                briefed: true,
                worktree: None,
                at: 10,
                bot: None,
                family: None,
                kind: Some(AgentKind::Claude),
                follows: None,
                brief_delivery: None,
                briefed_by: None,
                keep_open: false,
                caps: None,
                route: None,
                verdict: None,
            });
            Ok(true)
        })
        .unwrap();

    let registry = Mutex::new(core);
    let caller = crate::grants::Caller {
        id: seat_id.clone(),
        project: proj.clone(),
    };

    // 1. Unauthorized account explicitly requested -> refused with failover_account_denied.
    let err = failover::serve(
        &registry,
        Some(&caller),
        &seat_id,
        Some("unauthorized-acct".into()),
        None,
    )
    .unwrap_err();
    assert!(err.starts_with("failover_account_denied:"), "{err}");

    // 2. No permitted failover account configured -> raises owner ask (needs_you) and returns failover_no_account.
    let err2 = failover::serve(&registry, Some(&caller), &seat_id, None, None).unwrap_err();
    assert!(err2.starts_with("failover_no_account:"), "{err2}");
    let updated = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert!(
        updated.ask.is_some(),
        "item must have an open owner ask (needs_you) when no failover account is available"
    );

    // 3. A sibling worker in the same place cannot fail over another worker (K2/K3 caller isolation).
    let sibling = {
        let mut core = registry.lock().unwrap();
        start_shell(&mut core, &home, &proj, "Sibling")
    };
    let sib_caller = crate::grants::Caller {
        id: sibling,
        project: proj.clone(),
    };
    let sib_err = failover::serve(
        &registry,
        Some(&sib_caller),
        &seat_id,
        Some("official".into()),
        None,
    )
    .unwrap_err();
    assert_eq!(sib_err, "outside session grants");

    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn o2_10_quota_held_sends_one_fact_wake_to_parent() {
    let home = short_home("quota");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let parent = start_shell(&mut core, &home, &proj, "Lead");
    let child = start_shell(&mut core, &home, &proj, "Builder");
    core.entries.get_mut(&parent).unwrap().meta.kind = AgentKind::Claude;
    core.entries.get_mut(&child).unwrap().meta.kind = AgentKind::Claude;
    core.grants.parents.insert(child.clone(), parent.clone());

    // Simulate a session at its usage limit (`Session.limit = Some(...)`).
    let mut snap = core.snapshot_session(&core.entries[&child].meta);
    snap.limit = Some(SessionLimit {
        resets: "10:00".into(),
        until: (queue::now_ms() as i64 / 1000) + 3600,
        armed: false,
    });
    assert_eq!(wake::reached(&snap), Some(wake::Reached::QuotaHeld));
    let text = wake::line("Builder", &child, wake::Reached::QuotaHeld, None);
    assert!(text.contains("quota held"), "{text}");

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn o2_10_breaker_crash_sync_opens_card_and_owner_resume_resets_it() {
    let home = short_home("crash");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let s1 = start_shell(&mut core, &home, &proj, "w1");
    let s2 = start_shell(&mut core, &home, &proj, "w2");
    let s3 = start_shell(&mut core, &home, &proj, "w3");

    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger
        .make(&proj, None, "Crash lineage", &[], false, 1)
        .unwrap();
    let mk = |sid: &str, follows: Option<&str>, at: u64| crate::ledger::Seat {
        session: sid.into(),
        name: sid.into(),
        role: "builder".into(),
        writes: true,
        briefed: true,
        worktree: None,
        at,
        bot: None,
        family: None,
        kind: Some(AgentKind::Claude),
        follows: follows.map(String::from),
        brief_delivery: None,
        briefed_by: None,
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    };
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(mk(&s1, None, 10));
            t.seats.push(mk(&s2, Some(&s1), 20));
            t.seats.push(mk(&s3, Some(&s2), 30));
            Ok(true)
        })
        .unwrap();

    // Mark all 3 seats Failed with 0 completed turns and run `sync_breaker`.
    for sid in [&s1, &s2, &s3] {
        core.entries.get_mut(sid).unwrap().meta.state = SessionState::Failed;
    }
    core.sync_breaker();

    let after = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert_eq!(after.watch.breaker, 3);
    assert!(after.watch.breaker_open);
    assert!(
        after.ask.is_some(),
        "opening the 3-strike breaker must raise an owner ask (needs_you)"
    );

    // Owner `task resume` resets the open breaker.
    let registry = Mutex::new(core);
    let ask = crate::ledger::TaskAsk {
        operation: "resume".into(),
        id: Some(task.id.clone()),
        text: String::new(),
        accept: vec![],
        project: Some(proj.clone()),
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
    let _ = crate::ledger::item_ops::serve_item_op(&registry, crate::ledger::By::Caller(None), ask)
        .unwrap();
    let cleared = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert_eq!(cleared.watch.breaker, 0);
    assert!(!cleared.watch.breaker_open);

    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}
