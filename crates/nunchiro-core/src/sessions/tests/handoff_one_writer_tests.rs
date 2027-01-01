//! Stop-first one-writer invariant for owner hand-off of a live Work Item writer seat.
use super::*;
mod task_hand;
/// Starts a fake agent session running `/bin/cat` in `cwd`, tagged as `kind` with a valid checkout key.
fn live_writer_in(core: &mut Sessions, project: &Path, cwd: &Path, kind: AgentKind) -> String {
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: project.to_path_buf(),
            worktree: false,
            label: "Builder".into(),
            args: vec!["/bin/cat".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start();
    launch.resume_cwd = Some(cwd.to_path_buf());
    let mut launch = launch.prepare().unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    core.entries.get_mut(&id).unwrap().meta.kind = kind;
    id
}

/// Registers an approved fake Claude/Codex command script and returns the registry, home, repo, worktree, item, and live writer id.
fn item_writer_fixture(
    name: &str,
    from_kind: AgentKind,
) -> (
    std::sync::Mutex<Sessions>,
    ScratchDir,
    PathBuf,
    crate::ledger::Task,
    String,
) {
    fake_agents();
    let home = scratch(name);
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let from = live_writer_in(&mut core, &repo, &repo, from_kind);
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&repo, None, "Ship fix", &[], false, 1).unwrap();
    let task = ledger.attach(&task.id, &repo, 2).unwrap();
    ledger
        .seat_with_write(
            &task.id,
            &from,
            "Builder",
            Some(&repo),
            3,
            &|_| false,
            true,
            None,
        )
        .unwrap();
    let task = ledger.of_seat(&from).expect("seated on open item");
    (std::sync::Mutex::new(core), home, repo, task, from)
}

/// Writes and approves the fake ACP agent `fake` in `home/agents.toml`, returning its request log path.
fn approve_fake_acp(home: &Path, modes: &[&str]) -> PathBuf {
    let log = home.join("acp-agent.log");
    let mut args = vec![
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/acp/fake_agent.py")
            .display()
            .to_string(),
        log.display().to_string(),
    ];
    args.extend(modes.iter().map(ToString::to_string));
    let toml = format!(
        "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = {args:?}\nenv = []\n"
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(home, "fake").unwrap();
    crate::approval::grant_agent(home, "fake", &view.hash).unwrap();
    log
}

#[test]
fn handoff_from_a_live_writer_leaves_one_writer() {
    let (registry, home, repo, task, from) =
        item_writer_fixture("handoff-one-writer", AgentKind::Claude);
    let old_pid = registry.lock().unwrap().entries[&from].meta.pid.unwrap();
    let old_started = registry.lock().unwrap().entries[&from]
        .pty
        .as_ref()
        .and_then(Pty::agent_started);

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "continue the fix",
        (None, None),
    );
    let Ok(Reply::Switched {
        session: target, ..
    }) = reply
    else {
        panic!("expected Switched, got {reply:?}");
    };
    assert_ne!(target.id, from);
    assert_eq!(target.kind, AgentKind::Codex);
    assert_eq!(target.cwd, repo);

    let core = registry.lock().unwrap();
    assert!(
        !core.seat_now(&from).live,
        "prior writer must be stopped before target runs"
    );
    assert_ne!(core.entries[&from].meta.state, SessionState::Running);
    assert!(core.entries[&from].pty.is_none());
    assert!(
        !crate::peer::running_since(old_pid, old_started),
        "prior writer OS process must have exited"
    );
    assert!(
        core.seat_now(&target.id).live,
        "new target writer must be live"
    );

    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let live_writers: Vec<&str> = updated
        .seats
        .iter()
        .filter(|s| s.writes && core.seat_now(&s.session).live)
        .map(|s| s.session.as_str())
        .collect();
    assert_eq!(
        live_writers,
        vec![target.id.as_str()],
        "exactly one live writer must remain on the item"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_moves_the_item_seat_with_follows() {
    let (registry, home, repo, task, from) =
        item_writer_fixture("handoff-follows", AgentKind::Claude);
    {
        let mut core = registry.lock().unwrap();
        core.entries.get_mut(&from).unwrap().meta.agent_session_id = Some("conv-prior-1".into());
    }

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "take over the item",
        (None, None),
    );
    let Ok(Reply::Switched {
        session: target, ..
    }) = reply
    else {
        panic!("expected Switched, got {reply:?}");
    };

    let core = registry.lock().unwrap();
    assert_eq!(
        core.entries[&from].meta.state,
        SessionState::Resumable,
        "prior seat history must remain resumable"
    );
    assert!(repo.is_dir(), "worktree must not be deleted");
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let moved = updated
        .seats
        .iter()
        .find(|s| s.session == target.id)
        .expect("item must be reseated to target");
    assert!(moved.writes, "new seat must be a writer");
    assert_eq!(
        moved.follows.as_deref(),
        Some(from.as_str()),
        "reseated writer must record follows lineage to prior seat"
    );
    assert_eq!(moved.worktree.as_deref(), Some(repo.as_path()));
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_refused_mid_turn_changes_nothing() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-mid-turn", AgentKind::Claude);
    let (before_pid, before_entries, before_seats) = {
        let mut core = registry.lock().unwrap();
        core.queue.acp_turn(&from, true).unwrap();
        let pid = core.entries[&from].meta.pid;
        let ids: Vec<String> = core.entries.keys().cloned().collect();
        let seats = crate::ledger::Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap()
            .seats;
        (pid, ids, seats)
    };

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "mid-turn attempt",
        (None, None),
    );
    let err = reply.expect_err("mid-turn hand-off must be refused");
    assert!(
        err.to_ascii_lowercase().contains("working"),
        "expected working refusal, got: {err}"
    );

    let core = registry.lock().unwrap();
    assert!(core.seat_now(&from).live, "prior writer must stay live");
    assert_eq!(core.entries[&from].meta.pid, before_pid);
    let after_entries: Vec<String> = core.entries.keys().cloned().collect();
    assert_eq!(after_entries, before_entries, "no target session started");
    let after_seats = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap()
        .seats;
    assert_eq!(after_seats, before_seats, "item seats must stay untouched");
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_outside_an_item_is_unchanged() {
    fake_agents();
    let home = scratch("handoff-outside-item");
    let mut core = Sessions::open(&home).unwrap();
    let from = cat_as(&mut core, &home, AgentKind::Claude);
    let registry = std::sync::Mutex::new(core);

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "outside item handoff",
        (None, None),
    );
    let Ok(Reply::Switched {
        session: target, ..
    }) = reply
    else {
        panic!("expected Switched, got {reply:?}");
    };

    let core = registry.lock().unwrap();
    assert!(
        core.seat_now(&from).live,
        "hand-off outside an item must leave source running"
    );
    assert!(
        core.seat_now(&target.id).live,
        "hand-off target must be running"
    );
    assert_eq!(
        core.entries[&from].meta.conversation,
        core.entries[&target.id].meta.conversation
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_from_a_live_writer_leaves_one_writer() {
    let (registry, home, repo, task, from) =
        item_writer_fixture("handoff-acp-one-writer", AgentKind::Codex);
    let _log = approve_fake_acp(&home, &[]);
    let old_pid = registry.lock().unwrap().entries[&from].meta.pid.unwrap();
    let old_started = registry.lock().unwrap().entries[&from]
        .pty
        .as_ref()
        .and_then(Pty::agent_started);

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "take over on acp",
        (None, None),
    );
    let Ok(Reply::Switched {
        session: acp_target,
        ..
    }) = reply
    else {
        panic!("expected Switched to ACP, got {reply:?}");
    };
    assert_eq!(acp_target.kind, AgentKind::Acp);
    assert_eq!(acp_target.acp_agent.as_deref(), Some("fake"));
    assert_eq!(acp_target.cwd, repo);

    {
        let core = registry.lock().unwrap();
        assert!(
            !core.seat_now(&from).live,
            "prior Codex writer must be stopped"
        );
        assert!(
            !crate::peer::running_since(old_pid, old_started),
            "prior Codex OS process must have exited"
        );
        assert!(
            core.seat_now(&acp_target.id).live,
            "new ACP writer must be live"
        );
        let updated = crate::ledger::Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        let live_writers: Vec<&str> = updated
            .seats
            .iter()
            .filter(|s| s.writes && core.seat_now(&s.session).live)
            .map(|s| s.session.as_str())
            .collect();
        assert_eq!(live_writers, vec![acp_target.id.as_str()]);
        let seat = updated
            .seats
            .iter()
            .find(|s| s.session == acp_target.id)
            .unwrap();
        assert_eq!(seat.follows.as_deref(), Some(from.as_str()));
    }

    // Simulate the queued hand-off prompt having been delivered so the ACP writer is idle before leg 2.
    {
        let mut core = registry.lock().unwrap();
        core.entries
            .get_mut(&acp_target.id)
            .unwrap()
            .meta
            .send_queue
            .clear();
    }

    // Now hand off FROM the live ACP writer BACK to Claude and verify ACP stop-first too!
    let acp_pid = registry.lock().unwrap().entries[&acp_target.id]
        .meta
        .pid
        .unwrap();
    let reply2 = handoff_send(
        &registry,
        None,
        &acp_target.id,
        AgentKind::Claude,
        None,
        "hand back to claude",
        (None, None),
    );
    let Ok(Reply::Switched {
        session: claude_target,
        ..
    }) = reply2
    else {
        panic!("expected Switched from ACP to Claude, got {reply2:?}");
    };
    let core = registry.lock().unwrap();
    assert!(
        !core.seat_now(&acp_target.id).live,
        "prior ACP writer must be stopped"
    );
    assert!(core.entries[&acp_target.id].acp.is_none());
    assert_eq!(
        crate::holder::local::group_live(acp_pid as i32),
        Some(false),
        "prior ACP process group must be conclusively exited"
    );
    assert!(core.seat_now(&claude_target.id).live);
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let live_writers: Vec<&str> = updated
        .seats
        .iter()
        .filter(|s| s.writes && core.seat_now(&s.session).live)
        .map(|s| s.session.as_str())
        .collect();
    assert_eq!(live_writers, vec![claude_target.id.as_str()]);
    let seat = updated
        .seats
        .iter()
        .find(|s| s.session == claude_target.id)
        .unwrap();
    assert_eq!(seat.follows.as_deref(), Some(acp_target.id.as_str()));
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_precheck_refusal_leaves_live_writer_and_item_untouched() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-precheck-refusal", AgentKind::Codex);
    // Write an unapproved ACP agent entry.
    let toml = "[[agent]]\nname = \"unapproved\"\ncommand = \"/bin/cat\"\nargs = []\nenv = []\n";
    fs::write(home.join("agents.toml"), toml).unwrap();

    let (before_pid, before_entries, before_seats) = {
        let core = registry.lock().unwrap();
        let pid = core.entries[&from].meta.pid;
        let ids: Vec<String> = core.entries.keys().cloned().collect();
        let seats = crate::ledger::Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap()
            .seats;
        (pid, ids, seats)
    };

    // 1) Unapproved ACP agent must fail pre-check before stopping source.
    let err1 = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("unapproved"),
        "go on",
        (None, None),
    )
    .expect_err("unapproved ACP target must refuse before stopping source");
    assert!(
        err1.contains("not approved") || err1.contains("approve"),
        "unexpected error: {err1}"
    );

    // 2) Unknown model pick must fail pre-check before stopping source.
    let err2 = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Claude,
        None,
        "go on",
        (Some("nonexistent-model"), None),
    )
    .expect_err("unknown model pick must refuse before stopping source");
    assert!(err2.contains("unknown model"), "unexpected error: {err2}");

    let core = registry.lock().unwrap();
    assert!(core.seat_now(&from).live, "prior writer must stay live");
    assert_eq!(core.entries[&from].meta.pid, before_pid);
    let after_entries: Vec<String> = core.entries.keys().cloned().collect();
    assert_eq!(after_entries, before_entries);
    let after_seats = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap()
        .seats;
    assert_eq!(after_seats, before_seats);
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_toctou_race_after_source_exit_refuses_second_writer() {
    let (registry, home, repo, task, from) =
        item_writer_fixture("handoff-toctou-race", AgentKind::Claude);
    let home_for_hook = home.to_path_buf();
    let repo_for_hook = repo.clone();
    let task_id = task.id.clone();
    let raced_id = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let raced_slot = raced_id.clone();
    let unlocked_during_stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let unlocked_flag = unlocked_during_stop.clone();
    let from_for_during = from.clone();
    let from_for_after = from.clone();

    // Runs OFF-LOCK *inside* `stop_taken_source`'s stop wait to prove the registry lock is not held.
    DURING_HANDOFF_STOP.set(Some(Box::new(move |reg| {
        let core = reg
            .try_lock()
            .expect("registry lock must not be held during off-lock source stop wait");
        assert!(
            core.close_hold.handoff_stopping.contains(&from_for_during),
            "handoff_stopping must be set inside off-lock stop wait"
        );
        assert!(
            core.seat_now(&from_for_during).live,
            "source row must remain reserved/live inside stop wait for K4 exclusion"
        );
        unlocked_flag.store(true, std::sync::atomic::Ordering::SeqCst);
    })));

    // Runs OFF-LOCK after `from` is proved exited and before `commit_item_handoff` re-locks.
    AFTER_HANDOFF_STOP.set(Some(Box::new(move |reg| {
        let mut core = reg
            .try_lock()
            .expect("registry lock must not be held after source exit before commit re-lock");
        let racer = live_writer_in(&mut core, &repo_for_hook, &repo_for_hook, AgentKind::Claude);
        let live_other = |s: &str| s != from_for_after && core.seat_now(s).live;
        crate::ledger::Ledger::open(&home_for_hook)
            .seat_with_write(
                &task_id,
                &racer,
                "Racer",
                Some(&repo_for_hook),
                10,
                &live_other,
                true,
                None,
            )
            .unwrap();
        *raced_slot.lock().unwrap() = Some(racer);
    })));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "continue after race",
        (None, None),
    )
    .expect_err("TOCTOU re-check must refuse when a racing writer claimed the item");
    assert!(
        err.contains("already has a writer") || err.contains("One writer per task"),
        "unexpected TOCTOU error: {err}"
    );

    assert!(
        unlocked_during_stop.load(std::sync::atomic::Ordering::SeqCst),
        "DURING_HANDOFF_STOP must have proved registry lock is released during stop wait"
    );
    let racer = raced_id
        .lock()
        .unwrap()
        .clone()
        .expect("AFTER_HANDOFF_STOP hook must have run");
    let core = registry.lock().unwrap();
    assert!(!core.seat_now(&from).live, "prior writer stays stopped");
    assert!(core.seat_now(&racer).live, "racing writer stays intact");
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let live_writers: Vec<&str> = updated
        .seats
        .iter()
        .filter(|s| s.writes && core.seat_now(&s.session).live)
        .map(|s| s.session.as_str())
        .collect();
    assert_eq!(live_writers, vec![racer.as_str()]);
    assert!(
        updated.history.iter().any(|e| e.kind == "handoff_failed"),
        "failed hand-off reason must be recorded on the item"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_reseat_failure_closes_target_and_records_reason() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-reseat-rollback", AgentKind::Claude);
    FORCE_HANDOFF_RESEAT_ERR.set(Some("ledger unavailable".into()));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "rollback on reseat failure",
        (None, None),
    )
    .expect_err("forced reseat failure must fail closed");
    assert!(
        err.contains("ledger unavailable"),
        "unexpected error: {err}"
    );

    let core = registry.lock().unwrap();
    assert!(
        !core.seat_now(&from).live,
        "prior writer must NOT be auto-restarted behind the owner's back"
    );
    let any_live = core
        .entries
        .values()
        .any(|e| core.seat_now(&e.meta.id).live);
    assert!(
        !any_live,
        "partially started target must be closed, leaving zero live writers"
    );
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let live_writers: Vec<&str> = updated
        .seats
        .iter()
        .filter(|s| s.writes && core.seat_now(&s.session).live)
        .map(|s| s.session.as_str())
        .collect();
    assert!(
        live_writers.is_empty(),
        "item must have no live writer after fail-closed rollback: {live_writers:?}"
    );
    let failure = updated
        .history
        .iter()
        .find(|e| e.kind == "handoff_failed")
        .expect("clear failure reason must be recorded in item history");
    assert!(
        failure.note.contains("ledger unavailable"),
        "unexpected note: {}",
        failure.note
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_item_writer_clamps_grants_and_preserves_model_effort() {
    let (registry, home, repo, task, from) =
        item_writer_fixture("handoff-item-grants-pick", AgentKind::Codex);
    {
        let mut core = registry.lock().unwrap();
        core.settings.features.insert(
            "agents.custom_models".into(),
            serde_json::json!({ "claude": [{ "id": "model-a" }] }),
        );
        let meta = &mut core.entries.get_mut(&from).unwrap().meta;
        meta.no_mcp = true;
        meta.level = Some(crate::team::Level::Light);
        meta.ran_mode = Some("ask".into());
        meta.machine_access = Some(crate::machines::MachineAccess::AutoAcceptEdits);
        meta.effective_grants = Some(crate::api::EffectiveGrants {
            mcp_servers: vec![],
            skills: vec![],
            native_mcp: crate::api::NativeMcp::Off,
            home_connectors: false,
        });
    }

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Claude,
        None,
        "continue with model-a high",
        (Some("model-a"), Some("high")),
    );
    let Ok(Reply::Switched {
        session: target, ..
    }) = reply
    else {
        panic!("expected Switched, got {reply:?}");
    };
    assert_eq!(target.cwd, repo);
    assert_eq!(target.model.as_deref(), Some("model-a"));
    assert_eq!(target.effort.as_deref(), Some("high"));
    assert!(target.no_mcp, "no_mcp must clamp monotonically");
    assert_eq!(
        target.level,
        Some(crate::team::Level::Light),
        "source level must be carried onto hand-off target"
    );
    assert!(
        target
            .machine_access
            .is_some_and(|a| a <= crate::machines::MachineAccess::AutoAcceptEdits),
        "machine_access must clamp <= prior seat: {:?}",
        target.machine_access
    );
    {
        let core = registry.lock().unwrap();
        let perms = &core.entries[&target.id].permission;
        assert!(
            !perms
                .iter()
                .any(|a| a == crate::agent_permission::START_IN_SKIP
                    || a == crate::agent_permission::ALLOW_SKIP),
            "clamped Ask source must never receive skip permissions: {perms:?}"
        );
    }
    let grants = target
        .effective_grants
        .as_ref()
        .expect("effective_grants must be carried");
    assert!(grants.mcp_servers.is_empty());
    assert!(grants.skills.is_empty());
    assert_eq!(grants.native_mcp, crate::api::NativeMcp::Off);
    assert!(!grants.home_connectors);

    let core = registry.lock().unwrap();
    assert!(!core.seat_now(&from).live);
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let seat = updated
        .seats
        .iter()
        .find(|s| s.session == target.id)
        .unwrap();
    assert_eq!(seat.follows.as_deref(), Some(from.as_str()));
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_item_writer_round_trip_resume_keeps_one_writer() {
    let (registry, home, repo, task, s1) =
        item_writer_fixture("handoff-round-trip", AgentKind::Claude);
    {
        let mut core = registry.lock().unwrap();
        core.entries.get_mut(&s1).unwrap().meta.agent_session_id = Some("claude-conv-1".into());
        core.queue.acp_turn(&s1, true).unwrap();
        core.queue.acp_turn(&s1, false).unwrap();
    }

    // Leg 1: Claude (s1) -> Codex (s2).
    let Ok(Reply::Switched { session: s2, .. }) = handoff_send(
        &registry,
        None,
        &s1,
        AgentKind::Codex,
        None,
        "leg 1 to codex",
        (None, None),
    ) else {
        panic!("leg 1 failed");
    };
    {
        let mut core = registry.lock().unwrap();
        assert!(!core.seat_now(&s1).live);
        assert!(core.seat_now(&s2.id).live);
        // Simulate s2 finishing delivery of leg 1's queued hand-off prompt before leg 2.
        core.entries
            .get_mut(&s2.id)
            .unwrap()
            .meta
            .send_queue
            .clear();
    }

    // Leg 2: Codex (s2) -> Claude (resumes s1 as s3 in the same worktree).
    let Ok(Reply::Switched { session: s3, .. }) = handoff_send(
        &registry,
        None,
        &s2.id,
        AgentKind::Claude,
        None,
        "leg 2 back to claude",
        (None, None),
    ) else {
        panic!("leg 2 failed");
    };
    let core = registry.lock().unwrap();
    assert_eq!(s3.cwd, repo);
    assert!(!core.seat_now(&s2.id).live, "s2 must stop before s3 starts");
    assert!(core.seat_now(&s3.id).live, "resumed s3 must be live");
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let live_writers: Vec<&str> = updated
        .seats
        .iter()
        .filter(|s| s.writes && core.seat_now(&s.session).live)
        .map(|s| s.session.as_str())
        .collect();
    assert_eq!(
        live_writers,
        vec![s3.id.as_str()],
        "round-trip resume hand-off must leave exactly one live writer"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_concurrent_close_during_stop_is_refused() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-concurrent-close", AgentKind::Claude);
    let from_for_hook = from.clone();
    let close_err = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<Reply, String>>));
    let close_slot = close_err.clone();

    DURING_HANDOFF_STOP.set(Some(Box::new(move |reg| {
        let mut core = reg
            .try_lock()
            .expect("registry lock must not be held during off-lock stop wait");
        assert!(
            core.close_hold.handoff_stopping.contains(&from_for_hook),
            "handoff_stopping must protect source during off-lock wait"
        );
        let res = core.close(&from_for_hook, true, false);
        *close_slot.lock().unwrap() = Some(res);
    })));

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "continue after concurrent close attempt",
        (None, None),
    );
    let close_res = close_err
        .lock()
        .unwrap()
        .take()
        .expect("AFTER_HANDOFF_STOP must have run");
    assert!(
        close_res.is_err(),
        "concurrent close(from) during handoff_stopping must be refused, got: {close_res:?}"
    );
    let Ok(Reply::Switched {
        session: target, ..
    }) = reply
    else {
        panic!("expected Switched after refused concurrent close, got {reply:?}");
    };
    let core = registry.lock().unwrap();
    assert!(!core.close_hold.handoff_stopping.contains(&from));
    assert_ne!(
        core.entries[&from].meta.state,
        SessionState::Closed,
        "source must remain resumable/exited, not Closed"
    );
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert!(
        updated
            .seats
            .iter()
            .any(|s| s.session == target.id && s.writes)
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_refuses_queued_prompt_and_owner_ask_intact() {
    let (registry, home, _repo, _task, from) =
        item_writer_fixture("handoff-queued-and-owner-ask", AgentKind::Claude);
    // 1) Queued ("queued") send must refuse before stopping source, leaving queued prompt intact.
    let queued_id = {
        let mut core = registry.lock().unwrap();
        let send = core
            .begin_send(
                "user",
                &from,
                "queued owner instruction".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        send.id
    };
    let err_queued = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "should refuse while queued prompt waits",
        (None, None),
    )
    .expect_err("queued prompt must refuse hand-off before stopping source");
    assert!(
        err_queued.contains("submitted") || err_queued.contains("idle"),
        "unexpected queued refusal: {err_queued}"
    );
    {
        let mut core = registry.lock().unwrap();
        assert!(core.seat_now(&from).live, "source must remain live");
        assert!(
            core.entries[&from]
                .meta
                .send_queue
                .iter()
                .any(|s| s.id == queued_id && s.status == "queued"),
            "accepted queued prompt must remain intact"
        );
        core.entries.get_mut(&from).unwrap().meta.send_queue.clear();
    }

    // 1b) Submitting ("attempting") send must refuse before stopping source.
    {
        let mut core = registry.lock().unwrap();
        core.begin_send(
            "user",
            &from,
            "submitting owner instruction".into(),
            vec![],
            true,
            "attempting",
        )
        .unwrap();
    }
    let err_submitting = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "should refuse while submitting",
        (None, None),
    )
    .expect_err("submitting prompt must refuse hand-off before stopping source");
    assert!(
        err_submitting.contains("submitted") || err_submitting.contains("idle"),
        "unexpected submitting refusal: {err_submitting}"
    );
    {
        let mut core = registry.lock().unwrap();
        assert!(core.seat_now(&from).live);
        assert!(!core.entries[&from].meta.send_queue.is_empty());
        core.entries.get_mut(&from).unwrap().meta.send_queue.clear();
    }

    // 1c) Waiting session permission decision must refuse before stopping source.
    {
        let mut core = registry.lock().unwrap();
        core.queue
            .acp_ask(&from, crate::queue::Kind::Permission, "Allow edit?".into())
            .unwrap();
    }
    let err_decision = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "should refuse while waiting decision",
        (None, None),
    )
    .expect_err("waiting decision must refuse hand-off before stopping source");
    assert!(
        err_decision.contains("decision"),
        "unexpected waiting-decision refusal: {err_decision}"
    );
    {
        let mut core = registry.lock().unwrap();
        assert!(core.seat_now(&from).live);
        core.queue.close(&from, false).unwrap();
    }

    // 2) Pending Kind::Owner ask on `from` must refuse before stopping source.
    {
        let mut core = registry.lock().unwrap();
        core.queue
            .ask_owner(&from, crate::queue::OwnerAsk::LeadAccounts)
            .unwrap();
    }
    let err_owner = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "should refuse while owner ask waits",
        (None, None),
    )
    .expect_err("pending Kind::Owner ask must refuse hand-off before stopping source");
    assert!(
        err_owner.contains("decision"),
        "unexpected owner-ask refusal: {err_owner}"
    );
    assert!(
        registry.lock().unwrap().seat_now(&from).live,
        "source must remain live after owner-ask refusal"
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_existing_target_refuses_readonly_reviewer_and_authority_widening() {
    let (registry, home, repo, task, from) =
        item_writer_fixture("handoff-existing-precheck", AgentKind::Claude);
    // Create an existing live Codex session in the same conversation & folder, seated as read-only reviewer.
    let reviewer = {
        let mut core = registry.lock().unwrap();
        let conv = "shared-conv-existing".to_string();
        core.entries.get_mut(&from).unwrap().meta.conversation = Some(conv.clone());
        let rev = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
        core.entries.get_mut(&rev).unwrap().meta.conversation = Some(conv);
        core.entries.get_mut(&rev).unwrap().read_only = true;
        core.entries.get_mut(&rev).unwrap().meta.read_only = true;
        core.grants.read_only.insert(rev.clone());
        crate::ledger::Ledger::open(&home)
            .seat_with_write(
                &task.id,
                &rev,
                "Reviewer",
                Some(&repo),
                4,
                &|_| false,
                false,
                None,
            )
            .unwrap();
        rev
    };

    let err_ro = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "cannot hand off writer to reviewer",
        (None, None),
    )
    .expect_err("hand-off to read-only/reviewer Existing target must be refused");
    assert!(
        err_ro.starts_with("caps_escalation_denied:"),
        "expected caps_escalation_denied, got: {err_ro}"
    );
    assert!(
        registry.lock().unwrap().seat_now(&from).live,
        "source writer must stay live on precheck refusal"
    );

    // Now make an existing writable Codex target with broader permissions than `from`.
    {
        let mut core = registry.lock().unwrap();
        let e = core.entries.get_mut(&reviewer).unwrap();
        e.read_only = false;
        e.meta.read_only = false;
        e.meta.machine_access = Some(crate::machines::MachineAccess::FullAccess);
        core.grants.read_only.remove(&reviewer);
        core.entries.get_mut(&from).unwrap().meta.machine_access =
            Some(crate::machines::MachineAccess::ApprovalRequired);
        crate::ledger::Ledger::open(&home)
            .change_task_with_wakes(&task.id, |t, _| {
                t.seats.retain(|s| s.session != reviewer);
                Ok(true)
            })
            .unwrap();
    }
    let err_widen = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "cannot widen authority onto existing target",
        (None, None),
    )
    .expect_err("hand-off to broader-authority Existing target must be refused");
    assert!(
        err_widen.starts_with("caps_escalation_denied:"),
        "expected caps_escalation_denied, got: {err_widen}"
    );
    assert!(registry.lock().unwrap().seat_now(&from).live);

    // With equal rights the target takes the item: who names the source is held to the target too.
    {
        let mut core = registry.lock().unwrap();
        let target = core.entries.get_mut(&reviewer).unwrap();
        target.meta.machine_access = Some(crate::machines::MachineAccess::ApprovalRequired);
        target.meta.ran_mode = Some("ask".into());
        target.meta.start_mode = Some(crate::api::PermissionChoice::Ask);
    }
    let line = |id: &str| {
        let core = registry.lock().unwrap();
        core.entries[id].meta.lineage.line.clone()
    };
    assert_ne!(line(&reviewer), line(&from));
    let kind = AgentKind::Codex;
    handoff_send(&registry, None, &from, kind, None, "take it", (None, None)).unwrap();
    assert_eq!(line(&reviewer), line(&from));
    end_handoff(registry, home);
}

#[test]
fn handoff_pty_preserves_open_item_breaker() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-preserve-breaker", AgentKind::Claude);
    crate::ledger::Ledger::open(&home)
        .change_task_with_wakes(&task.id, |t, _| {
            t.watch.breaker = 3;
            t.watch.breaker_open = true;
            t.watch.breaker_failover_used = true;
            Ok(true)
        })
        .unwrap();

    let Ok(Reply::Switched {
        session: target, ..
    }) = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "hand off must preserve breaker",
        (None, None),
    )
    else {
        panic!("expected Switched");
    };
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert!(
        updated.watch.breaker_open,
        "PTY hand-off must preserve open item breaker"
    );
    assert_eq!(updated.watch.breaker, 3);
    assert!(updated.watch.breaker_failover_used);
    assert!(
        updated
            .seats
            .iter()
            .any(|s| s.session == target.id && s.writes)
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_round_trip_preserves_predecessor_lineage_and_k5_rejects_verdict() {
    let (registry, home, _repo, task, s1) =
        item_writer_fixture("handoff-round-trip-k5", AgentKind::Claude);
    // Both native makers wrote during this round trip. Isolate the lineage check.
    crate::ledger::Ledger::open(&home)
        .set_rule(&task.place, |p| {
            p.reviewer_family = false;
            Ok(())
        })
        .unwrap();
    {
        let mut core = registry.lock().unwrap();
        core.entries.get_mut(&s1).unwrap().meta.agent_session_id = Some("claude-conv-k5".into());
        core.queue.acp_turn(&s1, true).unwrap();
        core.queue.acp_turn(&s1, false).unwrap();
    }

    let Ok(Reply::Switched { session: s2, .. }) = handoff_send(
        &registry,
        None,
        &s1,
        AgentKind::Codex,
        None,
        "leg 1",
        (None, None),
    ) else {
        panic!("leg 1 failed");
    };
    {
        let mut core = registry.lock().unwrap();
        core.entries
            .get_mut(&s2.id)
            .unwrap()
            .meta
            .send_queue
            .clear();
    }
    let Ok(Reply::Switched { session: s3, .. }) = handoff_send(
        &registry,
        None,
        &s2.id,
        AgentKind::Claude,
        None,
        "leg 2",
        (None, None),
    ) else {
        panic!("leg 2 failed");
    };

    let core = registry.lock().unwrap();
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let seat_s3 = updated
        .seats
        .iter()
        .find(|s| s.session == s3.id)
        .expect("s3 must be seated");
    assert_eq!(
        seat_s3.follows.as_deref(),
        Some(s2.id.as_str()),
        "round-trip resumed seat A' must record B as predecessor"
    );
    assert!(seat_s3.writes);
    let collapsed = crate::ledger::workers(&updated, |id| {
        if core.seat_now(id).live {
            crate::ledger::WorkerState::Working
        } else {
            crate::ledger::WorkerState::Stopped
        }
    });
    assert_eq!(collapsed.len(), 1, "lineage must collapse to one worker");
    assert_eq!(collapsed[0].current, s3.id);
    // K5: s3 (writer) may not record a verdict, AND a fresh read-only seat (`writes == false` in ledger)
    // that `follows` the handed-off writer must be rejected via predecessor lineage, while an independent
    // clean read-only reviewer seat on the same item is allowed.
    assert!(
        crate::ledger::may_verdict(&updated, seat_s3, &core, false).is_err(),
        "resumed writer s3 must not be allowed to record a verdict"
    );
    drop(core);
    let (ro_follower, ro_independent) = {
        let mut core = registry.lock().unwrap();
        let make_ro = |core: &mut Sessions| {
            let id = live_writer_in(core, &updated.place, &updated.place, AgentKind::Claude);
            core.entries.get_mut(&id).unwrap().read_only = true;
            core.entries.get_mut(&id).unwrap().meta.read_only = true;
            core.grants.read_only.insert(id.clone());
            id
        };
        let follower = make_ro(&mut core);
        let independent = make_ro(&mut core);
        crate::ledger::Ledger::open(&home)
            .change_task_with_wakes(&task.id, |t, _| {
                t.seats.push(crate::ledger::Seat {
                    session: follower.clone(),
                    name: "FollowerReviewer".into(),
                    role: "reviewer".into(),
                    writes: false,
                    briefed: true,
                    worktree: None,
                    at: 20,
                    bot: None,
                    family: None,
                    kind: Some(AgentKind::Claude),
                    follows: Some(s3.id.clone()),
                    brief_delivery: None,
                    briefed_by: Some(crate::ledger::BriefBy::Core),
                    keep_open: false,
                    caps: None,
                    route: None,
                    verdict: None,
                });
                t.seats.push(crate::ledger::Seat {
                    session: independent.clone(),
                    name: "CleanReviewer".into(),
                    role: "reviewer".into(),
                    writes: false,
                    briefed: true,
                    worktree: None,
                    at: 21,
                    bot: None,
                    family: None,
                    kind: Some(AgentKind::Claude),
                    follows: None,
                    brief_delivery: None,
                    briefed_by: Some(crate::ledger::BriefBy::Core),
                    keep_open: false,
                    caps: None,
                    route: None,
                    verdict: None,
                });
                Ok(true)
            })
            .unwrap();
        (follower, independent)
    };
    let core = registry.lock().unwrap();
    let updated_ro = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let follower_seat = updated_ro
        .seats
        .iter()
        .find(|s| s.session == ro_follower)
        .expect("follower read-only seat must be recorded in ledger");
    assert!(
        !follower_seat.writes,
        "follower seat must have writes == false in ledger"
    );
    assert_eq!(follower_seat.follows.as_deref(), Some(s3.id.as_str()));
    let k5_err = crate::ledger::may_verdict(&updated_ro, follower_seat, &core, false)
        .expect_err("K5 must reject verdict from fresh read-only seat whose follows lineage held write capability");
    assert!(
        k5_err.contains("lineage held write capability"),
        "expected predecessor-lineage K5 refusal, got: {k5_err}"
    );
    let clean_seat = updated_ro
        .seats
        .iter()
        .find(|s| s.session == ro_independent)
        .expect("independent read-only seat must be recorded in ledger");
    assert!(
        crate::ledger::may_verdict(&updated_ro, clean_seat, &core, false).is_ok(),
        "independent clean read-only seat must be allowed to record a verdict"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_refuses_native_mcp_off_widening() {
    let (registry, home, _repo, _task, from) =
        item_writer_fixture("handoff-acp-native-mcp-off", AgentKind::Codex);
    let _log = approve_fake_acp(&home, &[]);
    {
        let mut core = registry.lock().unwrap();
        let meta = &mut core.entries.get_mut(&from).unwrap().meta;
        meta.no_mcp = true;
        meta.effective_grants = Some(crate::api::EffectiveGrants {
            mcp_servers: vec![],
            skills: vec![],
            native_mcp: crate::api::NativeMcp::Off,
            home_connectors: false,
        });
    }

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "must not widen NativeMcp::Off to Inherit",
        (None, None),
    )
    .expect_err("unproved ACP target must refuse hand-off from NativeMcp::Off source");
    assert!(
        err.contains("caps_escalation_denied") || err.contains("acp_isolation_unproved"),
        "unexpected error: {err}"
    );
    assert!(
        registry.lock().unwrap().seat_now(&from).live,
        "source writer must stay live when ACP isolation precheck fails"
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_fail_closed_on_corrupt_ledger_stopped_writer_readonly_and_item_worktree() {
    // 1) Corrupt ledger.json must fail closed (never silently fall back to non-item hand-off).
    {
        let (registry, home, _repo, _task, from) =
            item_writer_fixture("handoff-corrupt-ledger", AgentKind::Claude);
        fs::write(home.join("ledger.json"), "{not-valid-json").unwrap();
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "corrupt ledger",
            (None, None),
        )
        .expect_err("corrupt ledger.json must fail closed");
        assert!(!err.is_empty());
        assert!(registry.lock().unwrap().seat_now(&from).live);
        end_handoff(registry, home);
    }

    // 2) Stopped writer on an open item that already has another live writer must be refused.
    {
        let (registry, home, repo, task, from) =
            item_writer_fixture("handoff-stopped-writer", AgentKind::Claude);
        let live_other = {
            let mut core = registry.lock().unwrap();
            let pty = core.entries.get_mut(&from).unwrap().pty.take();
            if let Some(mut p) = pty {
                let _ = p.stop();
            }
            core.entries.get_mut(&from).unwrap().meta.state = SessionState::Resumable;
            core.entries.get_mut(&from).unwrap().meta.pid = None;
            let other = live_writer_in(&mut core, &repo, &repo, AgentKind::Claude);
            crate::ledger::Ledger::open(&home)
                .seat_with_write(
                    &task.id,
                    &other,
                    "Writer2",
                    Some(&repo),
                    5,
                    &|s| s != from && core.seat_now(s).live,
                    true,
                    None,
                )
                .unwrap();
            other
        };
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "stopped writer must not launch second live writer",
            (None, None),
        )
        .expect_err("stopped writer hand-off must refuse when another writer is live");
        assert!(
            err.contains("already has a writer") || err.contains("One writer per task"),
            "unexpected error: {err}"
        );
        assert!(registry.lock().unwrap().seat_now(&live_other).live);
        end_handoff(registry, home);
    }

    // 3) Read-only reviewer seat on an open item must never widen into a writable target.
    {
        let (registry, home, repo, task, _writer) =
            item_writer_fixture("handoff-readonly-reviewer", AgentKind::Claude);
        let reviewer = {
            let mut core = registry.lock().unwrap();
            let rev = live_writer_in(&mut core, &repo, &repo, AgentKind::Claude);
            core.entries.get_mut(&rev).unwrap().read_only = true;
            core.entries.get_mut(&rev).unwrap().meta.read_only = true;
            core.grants.read_only.insert(rev.clone());
            crate::ledger::Ledger::open(&home)
                .seat_with_write(
                    &task.id,
                    &rev,
                    "Reviewer",
                    Some(&repo),
                    6,
                    &|_| false,
                    false,
                    None,
                )
                .unwrap();
            rev
        };
        let reply = handoff_send(
            &registry,
            None,
            &reviewer,
            AgentKind::Codex,
            None,
            "reviewer hand-off stays read-only",
            (None, None),
        );
        if let Ok(Reply::Switched {
            session: target, ..
        }) = reply
        {
            let core = registry.lock().unwrap();
            assert!(
                target.read_only && core.launched_read_only(&target.id),
                "read-only reviewer hand-off MUST NOT widen target to writable"
            );
        }
        end_handoff(registry, home);
    }

    // 4) Non-item session targeting an open item's worktree must not bypass K4 one-writer.
    {
        let (registry, home, repo, _task, _writer) =
            item_writer_fixture("handoff-non-item-worktree", AgentKind::Claude);
        let unseated = {
            let mut core = registry.lock().unwrap();
            live_writer_in(&mut core, &repo, &repo, AgentKind::Claude)
        };
        let err = handoff_send(
            &registry,
            None,
            &unseated,
            AgentKind::Codex,
            None,
            "unseated handoff in item worktree",
            (None, None),
        )
        .expect_err("non-item hand-off targeting an open item's worktree must refuse under K4");
        assert!(
            err.contains("already has a") || err.contains("One writer per task"),
            "unexpected K4 error: {err}"
        );
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_forced_stop_failure_restores_source_and_clears_stopping() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-stop-failure", AgentKind::Claude);
    let before_entries: Vec<String> = registry.lock().unwrap().entries.keys().cloned().collect();
    let before_pid = registry.lock().unwrap().entries[&from].meta.pid;
    FORCE_HANDOFF_STOP_ERR.set(Some(
        "session holder did not answer; the agent still runs".into(),
    ));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "forced stop timeout",
        (None, None),
    )
    .expect_err("forced stop failure must fail hand-off");
    assert!(err.contains("still runs"), "unexpected error: {err}");

    let core = registry.lock().unwrap();
    assert!(
        !core.close_hold.handoff_stopping.contains(&from),
        "handoff_stopping must be cleared after stop failure"
    );
    assert!(
        core.seat_now(&from).live && core.entries[&from].pty.is_some(),
        "source handles must be restored onto running row"
    );
    assert_eq!(core.entries[&from].meta.pid, before_pid);
    let after_entries: Vec<String> = core.entries.keys().cloned().collect();
    assert_eq!(
        after_entries, before_entries,
        "zero target session may be started when stop fails"
    );
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert!(
        updated.seats.iter().any(|s| s.session == from && s.writes),
        "original writer seat must remain untouched"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_post_stop_start_and_finish_failures_fail_closed() {
    // 1) Target start failure after source stop (unapproved ACP change during off-lock stop):
    {
        let (registry, home, _repo, task, from) =
            item_writer_fixture("handoff-post-stop-start-fail", AgentKind::Codex);
        let _log = approve_fake_acp(&home, &[]);
        {
            let mut core = registry.lock().unwrap();
            core.entries.get_mut(&from).unwrap().meta.agent_session_id =
                Some("codex-conv-start-fail".into());
        }
        let home_for_hook = home.to_path_buf();
        AFTER_HANDOFF_STOP.set(Some(Box::new(move |_| {
            // Mutate agents.toml after stop so target ACP start fails approval check.
            fs::write(
                home_for_hook.join("agents.toml"),
                "[[agent]]\nname = \"fake\"\ncommand = \"/bin/cat\"\nargs = [\"tampered\"]\nenv = []\n",
            )
            .unwrap();
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "start fails after stop",
            (None, None),
        )
        .expect_err("tampered ACP target must fail after stop");
        assert!(!err.is_empty());
        let core = registry.lock().unwrap();
        assert!(
            !core.seat_now(&from).live,
            "prior writer must not auto-restart"
        );
        assert_eq!(core.entries[&from].meta.state, SessionState::Resumable);
        assert!(
            !core
                .entries
                .values()
                .any(|e| core.seat_now(&e.meta.id).live),
            "zero live sessions may remain"
        );
        let updated = crate::ledger::Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        assert!(
            updated.history.iter().any(|e| e.kind == "handoff_failed"),
            "handoff_failed event must be recorded on post-stop start failure"
        );
        drop(core);
        end_handoff(registry, home);
    }

    // 2) `handoff_finish` failure after `reseat_failover`: target closed off-lock + `handoff_failed` recorded.
    {
        let (registry, home, _repo, task, from) =
            item_writer_fixture("handoff-post-stop-finish-fail", AgentKind::Claude);
        {
            let mut core = registry.lock().unwrap();
            core.entries.get_mut(&from).unwrap().meta.agent_session_id =
                Some("claude-conv-finish-fail".into());
        }
        FORCE_HANDOFF_FINISH_ERR.set(Some("handoff not sent".into()));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "finish fails after reseat",
            (None, None),
        )
        .expect_err("forced handoff_finish failure must fail closed");
        assert!(err.contains("handoff not sent"), "unexpected error: {err}");
        let core = registry.lock().unwrap();
        assert!(
            !core.seat_now(&from).live,
            "prior writer must not auto-restart"
        );
        assert_eq!(core.entries[&from].meta.state, SessionState::Resumable);
        assert!(
            !core
                .entries
                .values()
                .any(|e| core.seat_now(&e.meta.id).live),
            "target started before handoff_finish failure must be closed"
        );
        let updated = crate::ledger::Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        assert!(
            updated
                .history
                .iter()
                .any(|e| e.kind == "handoff_failed" && e.note.contains("handoff not sent")),
            "handoff_failed event must record finish failure reason"
        );
        drop(core);
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_second_concurrent_handoff_during_stop_is_refused() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-concurrent-second", AgentKind::Claude);
    let from_for_hook = from.clone();
    let second_res = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<Reply, String>>));
    let second_slot = second_res.clone();

    DURING_HANDOFF_STOP.set(Some(Box::new(move |reg| {
        let res = handoff_send(
            reg,
            None,
            &from_for_hook,
            AgentKind::Codex,
            None,
            "concurrent second hand-off",
            (None, None),
        );
        *second_slot.lock().unwrap() = Some(res);
    })));

    let first = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "first hand-off",
        (None, None),
    );
    let second = second_res
        .lock()
        .unwrap()
        .take()
        .expect("DURING_HANDOFF_STOP must have run");
    let second_err =
        second.expect_err("second concurrent handoff_send during stop must be refused");
    assert!(
        second_err.contains("handoff target changed"),
        "unexpected concurrent hand-off error: {second_err}"
    );
    let Ok(Reply::Switched {
        session: target, ..
    }) = first
    else {
        panic!("first hand-off must succeed, got: {first:?}");
    };
    let core = registry.lock().unwrap();
    assert!(!core.close_hold.handoff_stopping.contains(&from));
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    let live_writers: Vec<&str> = updated
        .seats
        .iter()
        .filter(|s| s.writes && core.seat_now(&s.session).live)
        .map(|s| s.session.as_str())
        .collect();
    assert_eq!(live_writers, vec![target.id.as_str()]);
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_to_acp_and_deferred_reseat_no_duplicate() {
    let (registry, home, repo, task, from_codex) =
        item_writer_fixture("handoff-acp-to-acp", AgentKind::Codex);
    let log1 = home.join("acp-1.log");
    let log2 = home.join("acp-2.log");
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/acp/fake_agent.py")
        .display()
        .to_string();
    let toml = format!(
        "[[agent]]\nname = \"fake1\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\nenv = []\n\n\
         [[agent]]\nname = \"fake2\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\nenv = []\n",
        script,
        log1.display().to_string(),
        script,
        log2.display().to_string()
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    for name in ["fake1", "fake2"] {
        let view = crate::approval::agent_status(&home, name).unwrap();
        crate::approval::grant_agent(&home, name, &view.hash).unwrap();
    }

    // Leg 1: Codex -> ACP(fake1)
    let Ok(Reply::Switched { session: acp1, .. }) = handoff_send(
        &registry,
        None,
        &from_codex,
        AgentKind::Acp,
        Some("fake1"),
        "move to acp1",
        (None, None),
    ) else {
        panic!("Codex -> ACP(fake1) failed");
    };
    let acp1_pid = {
        let mut core = registry.lock().unwrap();
        core.entries
            .get_mut(&acp1.id)
            .unwrap()
            .meta
            .send_queue
            .clear();
        core.entries[&acp1.id].meta.pid.unwrap()
    };

    // Leg 2: ACP(fake1) -> ACP(fake2)
    let Ok(Reply::Switched { session: acp2, .. }) = handoff_send(
        &registry,
        None,
        &acp1.id,
        AgentKind::Acp,
        Some("fake2"),
        "move from acp1 to acp2",
        (None, None),
    ) else {
        panic!("ACP(fake1) -> ACP(fake2) failed");
    };
    assert_eq!(acp2.kind, AgentKind::Acp);
    assert_eq!(acp2.acp_agent.as_deref(), Some("fake2"));
    assert_eq!(acp2.cwd, repo);
    {
        let mut core = registry.lock().unwrap();
        assert!(!core.seat_now(&acp1.id).live, "acp1 must be stopped");
        assert!(core.seat_now(&acp2.id).live, "acp2 must be live");
        assert_eq!(
            crate::holder::local::group_live(acp1_pid as i32),
            Some(false),
            "acp1 process group must be conclusively exited"
        );
        // Simulate deferred ACP load settlement (`settle_acp_loads`) for an already-reseated seat:
        // must NOT create a duplicate seat entry on `task`.
        core.close_hold
            .acp_loading
            .insert(acp2.id.clone(), vec![acp1.id.clone()]);
        assert!(core.settle_acp_loads(vec![(acp2.id.clone(), true)]));
        let updated = crate::ledger::Ledger::open(&home)
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        let acp2_seats: Vec<_> = updated
            .seats
            .iter()
            .filter(|s| s.session == acp2.id)
            .collect();
        assert_eq!(
            acp2_seats.len(),
            1,
            "deferred settle_acp_loads must not duplicate an already-reseated ACP seat: {:?}",
            updated.seats
        );
        assert_eq!(acp2_seats[0].follows.as_deref(), Some(acp1.id.as_str()));
        let live_writers: Vec<&str> = updated
            .seats
            .iter()
            .filter(|s| s.writes && core.seat_now(&s.session).live)
            .map(|s| s.session.as_str())
            .collect();
        assert_eq!(live_writers, vec![acp2.id.as_str()]);
    }
    end_handoff(registry, home);
}

#[test]
fn handoff_concurrent_send_during_stop_is_refused() {
    let (registry, home, _repo, _task, from) =
        item_writer_fixture("handoff-concurrent-send", AgentKind::Claude);
    let from_for_hook = from.clone();
    let send_res = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<Reply, String>>));
    let send_slot = send_res.clone();
    let line_res = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<Reply, String>>));
    let line_slot = line_res.clone();

    DURING_HANDOFF_STOP.set(Some(Box::new(move |reg| {
        let mut core = reg
            .try_lock()
            .expect("registry lock must not be held during off-lock stop wait");
        assert!(core.close_hold.handoff_stopping.contains(&from_for_hook));
        let r1 = core.send("user", &from_for_hook, "late prompt".into(), vec![], true);
        let r2 = core.send_line("core", &from_for_hook, "late wake".into());
        assert!(
            core.entries[&from_for_hook].meta.send_queue.is_empty(),
            "refused send during handoff_stopping must not queue any prompt"
        );
        *send_slot.lock().unwrap() = Some(r1);
        *line_slot.lock().unwrap() = Some(r2);
    })));

    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "continue after refused concurrent send",
        (None, None),
    );
    assert!(
        matches!(reply, Ok(Reply::Switched { .. })),
        "handoff must still succeed: {reply:?}"
    );
    let r1 = send_res
        .lock()
        .unwrap()
        .take()
        .expect("DURING_HANDOFF_STOP must have run");
    assert!(
        r1.is_err(),
        "concurrent send() during handoff_stopping must be refused, got: {r1:?}"
    );
    let r2 = line_res
        .lock()
        .unwrap()
        .take()
        .expect("DURING_HANDOFF_STOP must have run");
    assert!(
        r2.is_err(),
        "concurrent send_line() during handoff_stopping must be refused, got: {r2:?}"
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_own_mode_clamps_and_refuses_broader_fixed_mode() {
    let (registry, home, _repo, _task, from) =
        item_writer_fixture("handoff-acp-own-ceiling", AgentKind::Codex);
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/acp/fake_agent.py")
        .display()
        .to_string();
    let log1 = home.join("acp-plain.log");
    let log2 = home.join("acp-auto.log");
    let log3 = home.join("acp-skip.log");
    let toml = format!(
        "[[agent]]\nname = \"plain\"\ncommand = \"/usr/bin/python3\"\nargs = [{script:?}, {:?}]\nenv = []\n\n\
         [[agent]]\nname = \"fixed_auto\"\ncommand = \"/usr/bin/python3\"\nargs = [{script:?}, {:?}, \"--mode\", \"auto\"]\nenv = []\n\n\
         [[agent]]\nname = \"fixed_skip\"\ncommand = \"/usr/bin/python3\"\nargs = [{script:?}, {:?}, \"--dangerously-skip-permissions\"]\nenv = []\n",
        log1.display().to_string(),
        log2.display().to_string(),
        log3.display().to_string(),
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    for name in ["plain", "fixed_auto", "fixed_skip"] {
        let view = crate::approval::agent_status(&home, name).unwrap();
        crate::approval::grant_agent(&home, name, &view.hash).unwrap();
    }
    {
        let mut core = registry.lock().unwrap();
        // Source runs in Ask ceiling; agents.permission has no ACP entry (defaults to Own).
        core.entries.get_mut(&from).unwrap().meta.ran_mode = Some("ask".into());
    }

    // 1) Fixed broader `--mode auto` entry must be refused BEFORE stopping `from`.
    let err_auto = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fixed_auto"),
        "must refuse broader fixed mode",
        (None, None),
    )
    .expect_err("ACP entry with fixed --mode auto must refuse Ask source");
    assert!(
        err_auto.starts_with("caps_escalation_denied:"),
        "expected caps_escalation_denied, got: {err_auto}"
    );
    // No session of that agent runs, so the text names the agent and not a session to close.
    assert!(err_auto.contains("fixed permission mode"), "{err_auto}");
    assert!(
        registry.lock().unwrap().seat_now(&from).live,
        "source must remain live when ACP fixed mode exceeds ceiling"
    );

    // 2) Fixed `--dangerously-skip-permissions` entry must be refused BEFORE stopping `from`.
    let err_skip = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fixed_skip"),
        "must refuse fixed skip permissions",
        (None, None),
    )
    .expect_err("ACP entry with --dangerously-skip-permissions must refuse Ask source");
    assert!(
        err_skip.starts_with("caps_escalation_denied:"),
        "expected caps_escalation_denied, got: {err_skip}"
    );
    assert!(err_skip.contains("fixed permission mode"), "{err_skip}");
    assert!(
        registry.lock().unwrap().seat_now(&from).live,
        "source must remain live when ACP skip flag exceeds ceiling"
    );

    // 3) Plain ACP entry (Own default) must clamp target `ran_mode` to `ask` (not leave None).
    let Ok(Reply::Switched {
        session: target, ..
    }) = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("plain"),
        "clamped own acp handoff",
        (None, None),
    )
    else {
        panic!("expected Switched to plain ACP");
    };
    assert_eq!(
        target.ran_mode.as_deref(),
        Some("manual"),
        "ACP target under Own default must clamp ran_mode to source Ask (manual) ceiling"
    );
    assert_eq!(
        crate::caps::ran_choice(target.ran_mode.as_deref()),
        PermissionChoice::Ask,
        "clamped ACP target ran_mode must map to Ask ceiling"
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_same_start_rejects_authority_tightening_between_prepare_and_spawn() {
    let writer = |name| {
        let fixture = item_writer_fixture(name, AgentKind::Claude);
        let (registry, _, _, _, from) = &fixture;
        let mut core = registry.lock().unwrap();
        core.entries.get_mut(from).unwrap().observer.mode = Some(PermissionChoice::Auto);
        drop(core);
        fixture
    };
    // 1) Tightening permission ceiling between prepare and stop must refuse before stopping source.
    {
        let (registry, home, _repo, _task, from) = writer("handoff-same-start-perm");
        let from_hook = from.clone();
        BEFORE_DECIDE.set(Some(Box::new(move |reg| {
            let mut core = reg.lock().unwrap();
            core.entries.get_mut(&from_hook).unwrap().meta.ran_mode = Some("ask".into());
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "tightened perm ceiling",
            (None, None),
        )
        .expect_err("tightening permission ceiling between prepare and stop must be rejected");
        assert!(
            err.contains("handoff target changed"),
            "unexpected error: {err}"
        );
        assert!(
            registry.lock().unwrap().seat_now(&from).live,
            "source must stay live when pre-stop authority check rejects"
        );
        end_handoff(registry, home);
    }

    // 2) Tightening machine_access between prepare and stop must refuse before stopping source.
    {
        let (registry, home, _repo, _task, from) = writer("handoff-same-start-mach");
        let from_hook = from.clone();
        BEFORE_DECIDE.set(Some(Box::new(move |reg| {
            let mut core = reg.lock().unwrap();
            core.entries
                .get_mut(&from_hook)
                .unwrap()
                .meta
                .machine_access = Some(crate::machines::MachineAccess::ApprovalRequired);
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "tightened machine cap",
            (None, None),
        )
        .expect_err("tightening machine cap between prepare and stop must be rejected");
        assert!(
            err.contains("handoff target changed"),
            "unexpected error: {err}"
        );
        assert!(registry.lock().unwrap().seat_now(&from).live);
        end_handoff(registry, home);
    }

    // 3) Tightening effective_grants between prepare and stop must refuse before stopping source.
    {
        let (registry, home, _repo, _task, from) = writer("handoff-same-start-grants");
        let from_hook = from.clone();
        BEFORE_DECIDE.set(Some(Box::new(move |reg| {
            let mut core = reg.lock().unwrap();
            core.entries
                .get_mut(&from_hook)
                .unwrap()
                .meta
                .effective_grants = Some(crate::api::EffectiveGrants {
                mcp_servers: vec![],
                skills: vec![],
                native_mcp: crate::api::NativeMcp::Off,
                home_connectors: false,
            });
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "tightened grants",
            (None, None),
        )
        .expect_err("tightening effective_grants between prepare and stop must be rejected");
        assert!(
            err.contains("handoff target changed"),
            "unexpected error: {err}"
        );
        assert!(registry.lock().unwrap().seat_now(&from).live);
        end_handoff(registry, home);
    }

    // 4) A mode that goes down between stop and spawn (`AFTER_HANDOFF_STOP`) lowers the target: the item keeps a writer.
    {
        let (registry, home, _repo, _task, from) = writer("handoff-same-start-after-stop");
        let from_hook = from.clone();
        AFTER_HANDOFF_STOP.set(Some(Box::new(move |reg| {
            let mut core = reg.lock().unwrap();
            core.entries.get_mut(&from_hook).unwrap().meta.ran_mode = Some("ask".into());
        })));
        let reply = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "tightened after stop",
            (None, None),
        );
        let Ok(Reply::Switched { session, .. }) = reply else {
            panic!("the item lost its writer: {reply:?}")
        };
        let core = registry.lock().unwrap();
        assert!(core.seat_now(&session.id).live);
        let started = core.entries[&session.id].meta.start_mode;
        assert_eq!(started, Some(crate::api::PermissionChoice::Ask));
        drop(core);
        end_handoff(registry, home);

        // Another right that goes away in that moment still refuses the start.
        let (registry, home, _repo, _task, from) = writer("handoff-same-start-machine");
        let hook = from.clone();
        AFTER_HANDOFF_STOP.set(Some(Box::new(move |reg| {
            let mut core = reg.lock().unwrap();
            core.entries.get_mut(&hook).unwrap().meta.machine_access =
                Some(crate::machines::MachineAccess::ApprovalRequired);
        })));
        let to = AgentKind::Codex;
        let err = handoff_send(&registry, None, &from, to, None, "go on", (None, None))
            .expect_err("a changed machine access refuses the start");
        assert!(err.contains("handoff target changed"), "{err}");
        let core = registry.lock().unwrap();
        let mut ids = core.entries.keys();
        assert!(ids.all(|id| !core.seat_now(id).live), "a target started");
        drop(core);
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_pty_teammate_clamps_skills_monotonically() {
    let (registry, home, _repo, _task, from) =
        item_writer_fixture("handoff-pty-skill-clamp", AgentKind::Claude);
    let team = crate::team::Team::open(&home);
    let bots = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "SkillBot".into(),
                job: "Builder".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let bot = bots.into_iter().find(|t| t.name == "SkillBot").unwrap();
    crate::team::bot_skills::write_skill(
        &home,
        &bot.id,
        "skill-a",
        "---\nname: skill-a\ndescription: Initial skill\n---\nbody a\n",
    )
    .unwrap();
    {
        let mut core = registry.lock().unwrap();
        let meta = &mut core.entries.get_mut(&from).unwrap().meta;
        meta.teammate = Some(bot.id.clone());
        meta.grants_bot = Some(bot.id.clone());
        meta.effective_grants = Some(crate::api::EffectiveGrants {
            mcp_servers: vec![],
            skills: vec!["skill-a".into()],
            native_mcp: crate::api::NativeMcp::Inherit,
            home_connectors: false,
        });
    }
    // Add a new skill AFTER source launch: PTY hand-off must NOT widen beyond `["skill-a"]`.
    crate::team::bot_skills::write_skill(
        &home,
        &bot.id,
        "skill-b",
        "---\nname: skill-b\ndescription: Added after launch\n---\nbody b\n",
    )
    .unwrap();

    let response = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "handoff teammate to codex",
        (None, None),
    )
    .unwrap_or_else(|e| panic!("handoff failed: {e}"));
    let Reply::Switched {
        session: target, ..
    } = response
    else {
        panic!("expected Switched for teammate PTY hand-off");
    };
    let grants = target
        .effective_grants
        .as_ref()
        .expect("target must carry effective_grants");
    assert_eq!(
        grants.skills,
        vec!["skill-a".to_string()],
        "PTY teammate hand-off must clamp skills <= source skills, never widening to newly added skill-b: {grants:?}"
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_failed_event_preserved_when_item_closed_during_stop() {
    let (registry, home, _repo, task, from) =
        item_writer_fixture("handoff-closed-during-stop", AgentKind::Claude);
    let home_hook = home.to_path_buf();
    let task_id = task.id.clone();

    AFTER_HANDOFF_STOP.set(Some(Box::new(move |_| {
        crate::ledger::Ledger::open(&home_hook)
            .change_task_with_wakes(&task_id, |t, _| {
                t.closed = Some(crate::ledger::Closed {
                    at: 999,
                    how: "done".into(),
                    open_work: false,
                });
                Ok(true)
            })
            .unwrap();
    })));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "item closed during off-lock stop",
        (None, None),
    )
    .expect_err("hand-off must refuse when item closed concurrently during stop");
    assert!(
        err.contains("handoff target changed"),
        "unexpected error: {err}"
    );
    let updated = crate::ledger::Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .expect("closed item must remain in ledger");
    assert!(updated.closed.is_some());
    assert!(
        updated.history.iter().any(|e| e.kind == "handoff_failed"),
        "handoff_failed event must be preserved on concurrently closed item: {:?}",
        updated.history
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_resume_rollback_clears_acp_loading() {
    let (registry, home, repo, _task, from) =
        item_writer_fixture("handoff-acp-rollback-loading", AgentKind::Codex);
    let _log = approve_fake_acp(&home, &[]);
    {
        let mut core = registry.lock().unwrap();
        let conv = "conv-acp-resume-rollback".to_string();
        core.entries.get_mut(&from).unwrap().meta.conversation = Some(conv.clone());
        // Seed an earlier resumable ACP row in the same conversation & folder so hand-off resumes it
        // (populating `close_hold.acp_loading`).
        let prior_acp = live_writer_in(&mut core, &repo, &repo, AgentKind::Acp);
        let pty = core.entries.get_mut(&prior_acp).unwrap().pty.take();
        if let Some(mut p) = pty {
            let _ = p.stop();
        }
        let e = core.entries.get_mut(&prior_acp).unwrap();
        e.meta.state = SessionState::Resumable;
        e.meta.pid = None;
        e.meta.conversation = Some(conv);
        e.meta.acp_agent = Some("fake".into());
        e.meta.agent_session_id = Some("acp-conv-rollback-1".into());
    }
    let saw_rollback_k4 = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_flag = saw_rollback_k4.clone();
    let repo_hook = repo.clone();
    super::super::handoff_acp::DURING_ROLLBACK_STOP.set(Some(Box::new(move |reg| {
        let core = reg
            .try_lock()
            .expect("registry lock must not be held during off-lock rollback stop");
        let target_id = core
            .close_hold
            .handoff_stopping
            .iter()
            .next()
            .cloned()
            .expect("target_id must be reserved in handoff_stopping during rollback stop");
        assert_eq!(
            core.entries[&target_id].meta.state,
            SessionState::Running,
            "target row must stay Running until exit proof completes"
        );
        assert!(
            core.seat_now(&target_id).live,
            "seat_now(target_id).live must stay true during rollback stop to maintain K4 exclusion"
        );
        let live_keys = core.live_writer_keys(&[]);
        assert!(
            live_keys.contains_key(&target_id)
                && live_keys[&target_id].0 == repo_hook,
            "K4 live_writer_keys must still reserve target checkout during rollback stop: {live_keys:?}"
        );
        saw_flag.store(true, std::sync::atomic::Ordering::SeqCst);
    })));
    FORCE_HANDOFF_RESEAT_ERR.set(Some("ledger unavailable".into()));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "resumed acp rollback must clean acp_loading",
        (None, None),
    )
    .expect_err("forced reseat failure must fail closed");
    assert!(
        err.contains("ledger unavailable"),
        "unexpected error: {err}"
    );
    assert!(
        saw_rollback_k4.load(std::sync::atomic::Ordering::SeqCst),
        "DURING_ROLLBACK_STOP must have verified K4 reservation during off-lock rollback"
    );

    let core = registry.lock().unwrap();
    assert!(
        core.close_hold.handoff_stopping.is_empty(),
        "handoff_stopping must be cleared once rollback exit proof completes"
    );
    assert!(
        core.close_hold.acp_loading.is_empty(),
        "rollback of failed resumed ACP target must clear acp_loading: {:?}",
        core.close_hold.acp_loading
    );
    assert!(
        !core
            .entries
            .values()
            .any(|e| core.seat_now(&e.meta.id).live),
        "target must be closed after exit proof completes"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_rollback_exit_proof_failure_retains_k4_reservation() {
    let (registry, home, repo, _task, from) =
        item_writer_fixture("handoff-rollback-exit-fail", AgentKind::Claude);
    FORCE_HANDOFF_RESEAT_ERR.set(Some("ledger unavailable".into()));
    super::super::handoff_acp::FORCE_ROLLBACK_STOP_ERR.set(Some(
        "session holder did not answer; the agent still runs".into(),
    ));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "rollback exit proof failure must retain K4",
        (None, None),
    )
    .expect_err("forced reseat failure must fail closed");
    assert!(
        err.contains("ledger unavailable"),
        "unexpected error: {err}"
    );

    let target_id = {
        let core = registry.lock().unwrap();
        assert!(
            core.close_hold.handoff_stopping.is_empty(),
            "failed rollback exit proof must clear handoff_stopping once live handles are restored: {:?}",
            core.close_hold.handoff_stopping
        );
        let target_id = core
            .entries
            .values()
            .find(|e| e.meta.id != from && e.meta.kind == AgentKind::Codex)
            .map(|e| e.meta.id.clone())
            .expect("restored Codex rollback target row must remain present");
        assert_eq!(
            core.entries[&target_id].meta.state,
            SessionState::Running,
            "failed rollback exit proof must keep target row Running (never prematurely Closed)"
        );
        assert!(
            core.entries[&target_id].pty.is_some(),
            "unstopped PTY handle must be restored onto the Running row"
        );
        assert!(
            core.seat_now(&target_id).live,
            "seat_now(target_id).live must remain true while restored process still runs"
        );
        let live_keys = core.live_writer_keys(&[]);
        assert!(
            live_keys.contains_key(&target_id) && live_keys[&target_id].0 == repo,
            "K4 live_writer_keys must still block competing writers on the checkout"
        );
        target_id
    };

    // Owner close must NOT be trapped forever by `handoff_stopping` (`busy: not closed`)
    // and must release the K4 reservation cleanly.
    super::super::close_off_lock(registry.lock().unwrap(), &home, &target_id, false, || {
        registry.lock().ok()
    })
    .expect("owner close must cleanly stop and release restored rollback target");
    {
        let core = registry.lock().unwrap();
        assert!(
            !core.seat_now(&target_id).live,
            "owner close must mark restored rollback target no longer live"
        );
        assert!(
            !core.live_writer_keys(&[]).contains_key(&target_id),
            "owner close must release K4 writer exclusion"
        );
    }
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_save_failure_rolls_back_off_lock_and_clears_acp_loading() {
    let (registry, home, repo, _task, from) =
        item_writer_fixture("handoff-acp-save-fail", AgentKind::Codex);
    let _log = approve_fake_acp(&home, &[]);
    let prior_id = {
        let mut core = registry.lock().unwrap();
        let conv = "conv-acp-save-fail".to_string();
        // Stop `from` so hand-off uses the stopped-writer path and the first `save()` is inside `spawn_acp`.
        if let Some(mut p) = core.entries.get_mut(&from).unwrap().pty.take() {
            let _ = p.stop();
        }
        {
            let fe = core.entries.get_mut(&from).unwrap();
            fe.meta.state = SessionState::Resumable;
            fe.meta.pid = None;
            fe.meta.conversation = Some(conv.clone());
        }
        let prior = live_writer_in(&mut core, &repo, &repo, AgentKind::Acp);
        if let Some(mut p) = core.entries.get_mut(&prior).unwrap().pty.take() {
            let _ = p.stop();
        }
        let e = core.entries.get_mut(&prior).unwrap();
        e.meta.state = SessionState::Resumable;
        e.meta.pid = None;
        e.meta.conversation = Some(conv);
        e.meta.acp_agent = Some("fake".into());
        e.meta.agent_session_id = Some("acp-save-fail-1".into());
        prior
    };

    // Replace `sessions.json` with a non-empty directory right before `spawn_acp` runs so `Sessions::save()` fails.
    let sessions_file = home.join("sessions.json");
    let sf_hook = sessions_file.clone();
    BEFORE_DECIDE.set(Some(Box::new(move |_| {
        let _ = fs::remove_file(&sf_hook);
        fs::create_dir_all(sf_hook.join("blocker")).unwrap();
    })));

    let saw_rollback_k4 = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_flag = saw_rollback_k4.clone();
    let seen_target = std::sync::Arc::new(std::sync::Mutex::new(None::<(String, Option<u32>)>));
    let seen_target_hook = seen_target.clone();
    let repo_hook = repo.clone();
    super::super::handoff_acp::DURING_ROLLBACK_STOP.set(Some(Box::new(move |reg| {
        let core = reg
            .try_lock()
            .expect("registry lock must not be held during ACP save-failure rollback stop");
        let target_id = core
            .close_hold
            .handoff_stopping
            .iter()
            .next()
            .cloned()
            .expect("target_id must stay in handoff_stopping during ACP save-failure rollback");
        assert_eq!(
            core.entries[&target_id].meta.state,
            SessionState::Running,
            "unsaved ACP target must remain Running until exit proof completes"
        );
        assert!(
            core.seat_now(&target_id).live,
            "seat_now(target_id).live must stay true during ACP save-failure stop for K4 exclusion"
        );
        let live_keys = core.live_writer_keys(&[]);
        assert!(
            live_keys.contains_key(&target_id) && live_keys[&target_id].0 == repo_hook,
            "K4 live_writer_keys must hold checkout during ACP save-failure stop: {live_keys:?}"
        );
        assert!(
            core.close_hold.acp_loading.contains_key(&target_id),
            "acp_loading must stay reserved until ACP exit proof completes"
        );
        *seen_target_hook.lock().unwrap() =
            Some((target_id.clone(), core.entries[&target_id].meta.pid));
        saw_flag.store(true, std::sync::atomic::Ordering::SeqCst);
    })));

    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "save failure must retain K4 until exit proof",
        (None, None),
    )
    .expect_err("handoff_send must fail when sessions.json cannot be saved inside spawn_acp");
    assert!(!err.is_empty());

    // Restore sessions.json path so fixture teardown can save cleanly.
    let _ = fs::remove_dir_all(&sessions_file);

    assert!(
        saw_rollback_k4.load(std::sync::atomic::Ordering::SeqCst),
        "ACP save-failure rollback must route through off-lock finish_off_lock_stop while retaining K4"
    );
    let (target_id, target_pid) = seen_target
        .lock()
        .unwrap()
        .clone()
        .expect("target_id must have been observed during rollback stop");
    if let Some(pid) = target_pid {
        assert_eq!(
            crate::holder::local::group_live(pid as i32),
            Some(false),
            "ACP process group must be proved dead before rollback releases K4"
        );
    }

    let core = registry.lock().unwrap();
    assert!(
        !core.entries.contains_key(&target_id),
        "failed ACP save rollback must remove the unsaved row after exit proof"
    );
    assert!(
        core.close_hold.handoff_stopping.is_empty(),
        "handoff_stopping must be cleared after exit proof"
    );
    assert!(
        core.close_hold.acp_loading.is_empty(),
        "failed ACP save rollback must clear acp_loading after exit proof: {:?}",
        core.close_hold.acp_loading
    );
    assert!(
        core.entries.contains_key(&prior_id),
        "prior resumable row must remain intact"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_acp_teammate_own_enforces_verified_live_mode_ceiling() {
    let acp_prompt_count = |log: &Path| -> usize {
        fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("\"session/prompt\""))
            .count()
    };

    // Subcase A: Teammate Ask source handed off to Own ACP agent reporting NO modes (unverified)
    // must fail closed: never release or deliver `session/prompt`.
    {
        let (registry, home, _repo, _task, from) =
            item_writer_fixture("handoff-acp-teammate-unverified", AgentKind::Codex);
        let log = approve_fake_acp(&home, &[]);
        {
            let mut core = registry.lock().unwrap();
            let meta = &mut core.entries.get_mut(&from).unwrap().meta;
            meta.ran_mode = Some("ask".into());
            meta.teammate = Some("bot-spec".into());
            meta.grants_bot = Some("bot-spec".into());
        }
        let Ok(Reply::Switched {
            session: target, ..
        }) = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "must not send without verified mode",
            (None, None),
        )
        else {
            panic!("expected Switched for ACP hand-off");
        };
        for _ in 0..200 {
            let mut core = registry.lock().unwrap();
            core.flush_delivery().unwrap();
            let done = core.entries[&target.id]
                .acp
                .as_ref()
                .is_some_and(crate::acp::Acp::handshaken);
            drop(core);
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // Pump extra delivery passes to ensure queued delivery would have fired if unblocked.
        for _ in 0..10 {
            registry.lock().unwrap().flush_delivery().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let core = registry.lock().unwrap();
        let acp = core.entries[&target.id].acp.as_ref().unwrap();
        assert!(acp.handshaken(), "ACP handshake must have completed");
        assert!(
            acp.mode_unmet(),
            "teammate Ask hand-off to unverified ACP agent must mark mode_unmet"
        );
        assert!(
            !acp.ready(),
            "unverified ACP hand-off target must refuse release()"
        );
        assert_eq!(
            acp_prompt_count(&log),
            0,
            "hand-off prompt must NOT be delivered when live mode cannot be verified"
        );
        drop(core);
        end_handoff(registry, home);
    }

    // Subcase B: Teammate Ask source handed off to Own ACP agent reporting broader live mode `auto`
    // (with no manual mode available) must block and never deliver `session/prompt`.
    {
        let (registry, home, _repo, _task, from) =
            item_writer_fixture("handoff-acp-teammate-broader", AgentKind::Codex);
        let log = approve_fake_acp(&home, &["modes:auto"]);
        {
            let mut core = registry.lock().unwrap();
            let meta = &mut core.entries.get_mut(&from).unwrap().meta;
            meta.ran_mode = Some("ask".into());
            meta.teammate = Some("bot-spec".into());
            meta.grants_bot = Some("bot-spec".into());
        }
        let Ok(Reply::Switched {
            session: target, ..
        }) = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "must not send under broader auto mode",
            (None, None),
        )
        else {
            panic!("expected Switched for ACP hand-off");
        };
        for _ in 0..200 {
            let mut core = registry.lock().unwrap();
            core.flush_delivery().unwrap();
            let done = core.entries[&target.id]
                .acp
                .as_ref()
                .is_some_and(crate::acp::Acp::handshaken);
            drop(core);
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for _ in 0..10 {
            registry.lock().unwrap().flush_delivery().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let core = registry.lock().unwrap();
        let acp = core.entries[&target.id].acp.as_ref().unwrap();
        assert!(acp.handshaken(), "ACP handshake must have completed");
        assert!(
            acp.mode_unmet(),
            "teammate Ask hand-off to ACP reporting broader `auto` must mark mode_unmet"
        );
        assert!(
            !acp.ready(),
            "ACP target running in broader `auto` must refuse release()"
        );
        assert_eq!(
            acp_prompt_count(&log),
            0,
            "hand-off prompt must NOT be delivered under broader live mode `auto`"
        );
        drop(core);
        end_handoff(registry, home);
    }

    // Subcase C: Teammate Ask source handed off to Own ACP agent advertising `modes:auto,request-review`
    // switches down to `request-review` (`manual`) and then delivers the hand-off prompt safely.
    {
        let (registry, home, _repo, _task, from) =
            item_writer_fixture("handoff-acp-teammate-switch-down", AgentKind::Codex);
        let log = approve_fake_acp(&home, &["modes:auto,request-review"]);
        {
            let mut core = registry.lock().unwrap();
            let meta = &mut core.entries.get_mut(&from).unwrap().meta;
            meta.ran_mode = Some("ask".into());
            meta.teammate = Some("bot-spec".into());
            meta.grants_bot = Some("bot-spec".into());
        }
        let Ok(Reply::Switched {
            session: target, ..
        }) = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "deliver once switched down to manual",
            (None, None),
        )
        else {
            panic!("expected Switched for ACP hand-off");
        };
        for _ in 0..200 {
            registry.lock().unwrap().flush_delivery().unwrap();
            if acp_prompt_count(&log) == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let core = registry.lock().unwrap();
        let acp = core.entries[&target.id].acp.as_ref().unwrap();
        assert_eq!(
            acp.current_mode(),
            Some("request-review"),
            "teammate Ask hand-off must switch ACP target down to manual mode before delivery"
        );
        assert!(!acp.mode_unmet());
        assert_eq!(acp_prompt_count(&log), 1);
        drop(core);
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_same_start_rejects_target_bot_grant_revocation_between_prepare_and_spawn() {
    let setup = |tag: &str| {
        let (registry, home, repo, task, from) = item_writer_fixture(tag, AgentKind::Claude);
        crate::extensions::mcp_add_scoped(
            &home,
            "srv-a",
            &["/usr/bin/true".into()],
            Some(&repo),
            false,
        )
        .unwrap();
        let team = crate::team::Team::open(&home);
        let bots = team
            .save(
                None,
                crate::team::Teammate {
                    id: String::new(),
                    name: "GrantRevokeBot".into(),
                    job: "Builder".into(),
                    kind: AgentKind::Claude,
                    model: None,
                    effort: None,
                    project: Some(repo.clone()),
                    lead: false,
                    level: None,
                    level_max: None,
                    next_level: None,
                    agent: None,
                },
            )
            .unwrap();
        let bot_id = bots
            .into_iter()
            .find(|t| t.name == "GrantRevokeBot")
            .unwrap()
            .id;
        crate::team::grants::save(
            &home,
            &bot_id,
            &crate::team::grants::BotGrants {
                mcp: vec!["srv-a".into()],
                home_connectors: false,
                native_mcp: Some(crate::api::NativeMcp::Inherit),
            },
        )
        .unwrap();
        crate::team::bot_skills::write_skill(
            &home,
            &bot_id,
            "skill-a",
            "---\nname: skill-a\ndescription: Initial skill\n---\nbody a\n",
        )
        .unwrap();
        {
            let mut core = registry.lock().unwrap();
            let meta = &mut core.entries.get_mut(&from).unwrap().meta;
            meta.teammate = Some(bot_id.clone());
            meta.grants_bot = Some(bot_id.clone());
            meta.effective_grants = Some(crate::api::EffectiveGrants {
                mcp_servers: vec!["srv-a".into()],
                skills: vec!["skill-a".into()],
                native_mcp: crate::api::NativeMcp::Inherit,
                home_connectors: false,
            });
        }
        (registry, home, repo, task, from, bot_id)
    };

    // 1) Revoking target bot MCP grant between prepare and stop must reject BEFORE stopping source.
    {
        let (registry, home, _repo, _task, from, bot_id) = setup("handoff-revoke-before-stop");
        let home_hook = home.to_path_buf();
        let bot_hook = bot_id.clone();
        BEFORE_DECIDE.set(Some(Box::new(move |_| {
            crate::team::grants::save(
                &home_hook,
                &bot_hook,
                &crate::team::grants::BotGrants {
                    mcp: vec![],
                    home_connectors: false,
                    native_mcp: Some(crate::api::NativeMcp::Off),
                },
            )
            .unwrap();
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "stale grant before stop",
            (None, None),
        )
        .expect_err("revoking target bot grant between prepare and stop must reject hand-off");
        assert!(
            err.contains("handoff target changed") || err.contains("caps_escalation_denied"),
            "unexpected error: {err}"
        );
        assert!(
            registry.lock().unwrap().seat_now(&from).live,
            "source must stay live when target grant revocation is caught before stop"
        );
        end_handoff(registry, home);
    }

    // 2) Revoking target bot skill between stop and spawn must reject BEFORE spawning target.
    {
        let (registry, home, _repo, _task, from, bot_id) = setup("handoff-revoke-before-spawn");
        let home_hook = home.to_path_buf();
        let bot_hook = bot_id.clone();
        AFTER_HANDOFF_STOP.set(Some(Box::new(move |_| {
            crate::team::bot_skills::remove_bot_skill(
                &home_hook, &home_hook, &bot_hook, "skill-a", false,
            )
            .unwrap();
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "stale skill before spawn",
            (None, None),
        )
        .expect_err("revoking target bot skill between stop and spawn must reject hand-off");
        assert!(
            err.contains("handoff target changed") || err.contains("caps_escalation_denied"),
            "unexpected error: {err}"
        );
        assert!(
            !registry
                .lock()
                .unwrap()
                .entries
                .values()
                .any(|e| e.meta.kind == AgentKind::Codex),
            "revoked target skill must prevent spawning stale Codex target"
        );
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_existing_acp_target_refuses_delivery_if_mode_widens_or_unverified() {
    let acp_prompt_count = |log: &Path| -> usize {
        fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("\"session/prompt\""))
            .count()
    };

    for (tag, next_mode) in [
        ("handoff-existing-acp-widens", "auto"),
        ("handoff-existing-acp-unverified", "unrecognized-custom"),
    ] {
        let home = scratch(tag);
        let repo = home.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repo = fs::canonicalize(&repo).unwrap();
        let log = approve_fake_acp(&home, &["modes:request-review,auto"]);
        let mut core = Sessions::open(&home).unwrap();
        let conv = format!("conv-{tag}");

        // Existing live teammate ACP target started in manual (`request-review`) with `ask`
        // `ran_mode` (so `check_existing_authority` admits it), without a hand-off strict ceiling.
        let launch = core
            .launch(StartSession {
                account: None,
                kind: AgentKind::Acp,
                project: repo.clone(),
                worktree: false,
                label: "ExistingAcp".into(),
                args: vec!["fake".into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .with_teammate("bot-existing");
        let mut launch = launch.prepare().unwrap();
        let target_id = core.start(&launch).unwrap().id;
        launch.committed = true;
        {
            let te = core.entries.get_mut(&target_id).unwrap();
            te.meta.conversation = Some(conv.clone());
            te.meta.ran_mode = Some("ask".into());
        }

        // Wait for ACP handshake and verified manual (`request-review`) mode.
        for _ in 0..200 {
            core.flush_delivery().unwrap();
            let ready = core.entries[&target_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken() && a.current_mode() == Some("request-review"));
            if ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            core.entries[&target_id]
                .acp
                .as_ref()
                .unwrap()
                .current_mode(),
            Some("request-review")
        );

        // Put existing target in a held turn that will emit a mode update right before ending.
        let gate = home.join("widen.gate");
        core.send(
            "user",
            &target_id,
            format!("hold-widen:{}:{next_mode}", gate.display()),
            vec![],
            true,
        )
        .unwrap();
        for _ in 0..200 {
            core.flush_delivery().unwrap();
            if acp_prompt_count(&log) == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(acp_prompt_count(&log), 1);

        // Source session with Ask ceiling in the same conversation hands off to the existing ACP target.
        let from = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
        {
            let fe = core.entries.get_mut(&from).unwrap();
            fe.meta.conversation = Some(conv);
            fe.meta.ran_mode = Some("ask".into());
        }
        let registry = std::sync::Mutex::new(core);
        let reply = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "must not deliver after mode widens or becomes unverified",
            (None, None),
        );
        let Ok(Reply::Switched { session: sw, .. }) = reply else {
            panic!("expected Switched to existing ACP target for {tag}, got {reply:?}");
        };
        assert_eq!(sw.id, target_id, "must reuse existing ACP target");

        // Trigger the mode change (`auto` or unrecognized) between admission and prompt delivery.
        fs::write(&gate, "go").unwrap();
        for _ in 0..80 {
            registry.lock().unwrap().flush_delivery().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let core = registry.lock().unwrap();
        let acp = core.entries[&target_id].acp.as_ref().unwrap();
        assert!(
            acp.mode_unmet(),
            "{tag}: existing ACP target must mark mode_unmet after reporting `{next_mode}`"
        );
        assert!(
            !acp.ready(),
            "{tag}: existing ACP target must refuse release() after reporting `{next_mode}`"
        );
        assert_eq!(
            acp_prompt_count(&log),
            1,
            "{tag}: hand-off prompt must NOT be delivered after mode became `{next_mode}`"
        );
        drop(core);
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_ask_clamped_writable_acp_never_gains_core_auto_approval_or_effective_auto() {
    let (registry, home, repo, _task, from) =
        item_writer_fixture("handoff-ask-acp-no-auto", AgentKind::Codex);
    let _log = approve_fake_acp(&home, &["modes:request-review"]);
    {
        let mut core = registry.lock().unwrap();
        // Enable project ACP auto-approval (`permission_answers`).
        core.permission_answers(&repo, true).unwrap();
        let meta = &mut core.entries.get_mut(&from).unwrap().meta;
        meta.ran_mode = Some("ask".into());
    }

    let edit_path = repo.join("must-not-auto-write.txt");
    let Ok(Reply::Switched {
        session: target, ..
    }) = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        &format!("edit:{}", edit_path.display()),
        (None, None),
    )
    else {
        panic!("expected Switched for Ask-clamped writable ACP hand-off");
    };

    // Wait for handshake, delivery, and the fake agent's non-outward permission request.
    let mut saw_permission_card = false;
    for _ in 0..250 {
        let mut core = registry.lock().unwrap();
        core.flush_delivery().unwrap();
        core.refresh().unwrap();
        if core
            .queue
            .items_of(&target.id)
            .iter()
            .any(|i| i.kind == crate::queue::Kind::Permission)
        {
            saw_permission_card = true;
            break;
        }
        drop(core);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let core = registry.lock().unwrap();
    let snap = core.snapshot_session(&core.entries[&target.id].meta);
    assert_ne!(
        snap.canonical_mode,
        Some(crate::api::CanonicalMode::Auto),
        "Ask-clamped writable ACP hand-off must NEVER report effective Auto when project auto-approval is on: {snap:?}"
    );
    assert!(
        saw_permission_card,
        "Ask-clamped writable ACP hand-off must card-gate permission asks instead of core auto-approving"
    );
    assert!(
        !edit_path.exists(),
        "Ask-clamped writable ACP hand-off must NOT have auto-approved file write"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_native_mcp_revocation_for_unproved_non_home_acp_is_not_flattened() {
    let setup = |tag: &str, initial_native_mcp: Option<crate::api::NativeMcp>| {
        let (registry, home, repo, _task, from) = item_writer_fixture(tag, AgentKind::Claude);
        let _log = approve_fake_acp(&home, &["modes:request-review"]);
        let team = crate::team::Team::open(&home);
        let bots = team
            .save(
                None,
                crate::team::Teammate {
                    id: String::new(),
                    name: "AcpRevokeBot".into(),
                    job: "Builder".into(),
                    kind: AgentKind::Claude,
                    model: None,
                    effort: None,
                    project: Some(repo.clone()),
                    lead: false,
                    level: None,
                    level_max: None,
                    next_level: None,
                    agent: None,
                },
            )
            .unwrap();
        let bot_id = bots
            .into_iter()
            .find(|t| t.name == "AcpRevokeBot")
            .unwrap()
            .id;
        crate::team::grants::save(
            &home,
            &bot_id,
            &crate::team::grants::BotGrants {
                mcp: vec![],
                home_connectors: false,
                native_mcp: initial_native_mcp,
            },
        )
        .unwrap();
        {
            let mut core = registry.lock().unwrap();
            let meta = &mut core.entries.get_mut(&from).unwrap().meta;
            meta.teammate = Some(bot_id.clone());
            meta.grants_bot = Some(bot_id.clone());
            meta.effective_grants = Some(crate::api::EffectiveGrants {
                mcp_servers: vec![],
                skills: vec![],
                native_mcp: crate::api::NativeMcp::Inherit,
                home_connectors: false,
            });
        }
        (registry, home, from, bot_id)
    };

    // Subcase A: Revoking `native_mcp: Off` on disk between prepare and stop for an unproved
    // non-Home ACP runtime must NOT flatten to equal `Inherit`; revalidation must reject before stop.
    {
        let (registry, home, from, bot_id) = setup(
            "handoff-acp-native-mcp-revoke-mid",
            Some(crate::api::NativeMcp::Inherit),
        );
        let home_hook = home.to_path_buf();
        let bot_hook = bot_id.clone();
        BEFORE_DECIDE.set(Some(Box::new(move |_| {
            crate::team::grants::save(
                &home_hook,
                &bot_hook,
                &crate::team::grants::BotGrants {
                    mcp: vec![],
                    home_connectors: false,
                    native_mcp: Some(crate::api::NativeMcp::Off),
                },
            )
            .unwrap();
        })));
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "native_mcp revoked mid-flight",
            (None, None),
        )
        .expect_err("revoking native_mcp: Off on disk for unproved non-Home ACP must reject");
        assert!(
            err.contains("handoff target changed") || err.contains("caps_escalation_denied"),
            "unexpected error: {err}"
        );
        assert!(
            registry.lock().unwrap().seat_now(&from).live,
            "source must stay live when mid-flight native_mcp revocation is caught before stop"
        );
        end_handoff(registry, home);
    }

    // Subcase B: Pre-existing `native_mcp: Off` on disk for an unproved non-Home ACP runtime
    // must fail closed rather than silently flattening to `Inherit`.
    {
        let (registry, home, from, _bot_id) = setup(
            "handoff-acp-native-mcp-revoke-pre",
            Some(crate::api::NativeMcp::Off),
        );
        let err = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "native_mcp already off on disk",
            (None, None),
        )
        .expect_err("pre-existing native_mcp: Off on disk for unproved non-Home ACP must reject");
        assert!(
            err.contains("caps_escalation_denied"),
            "unexpected error: {err}"
        );
        assert!(
            registry.lock().unwrap().seat_now(&from).live,
            "source must remain untouched when unproved ACP cannot enforce native_mcp: Off"
        );
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_failed_acp_exit_proof_with_live_terminal_retains_k4_across_refresh_and_close() {
    use std::os::unix::process::CommandExt;

    fake_agents();
    let home = scratch("handoff-acp-live-term-k4");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let _log = approve_fake_acp(&home, &["modes:request-review"]);
    let mut core = Sessions::open(&home).unwrap();

    // Start a live ACP item writer seat.
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: repo.clone(),
            worktree: false,
            label: "AcpWriter".into(),
            args: vec!["fake".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start();
    let mut launch = launch.prepare().unwrap();
    let from = core.start(&launch).unwrap().id;
    launch.committed = true;
    for _ in 0..200 {
        core.flush_delivery().unwrap();
        if core.entries[&from]
            .acp
            .as_ref()
            .is_some_and(crate::acp::Acp::handshaken)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&repo, None, "Ship fix", &[], false, 1).unwrap();
    let task = ledger.attach(&task.id, &repo, 2).unwrap();
    ledger
        .seat_with_write(
            &task.id,
            &from,
            "Builder",
            Some(&repo),
            3,
            &|_| false,
            true,
            None,
        )
        .unwrap();

    // Spawn an isolated process group representing a still-live ACP terminal child group.
    struct KillGroup(Option<std::process::Child>);
    impl Drop for KillGroup {
        fn drop(&mut self) {
            if let Some(mut c) = self.0.take() {
                unsafe {
                    libc::kill(-(c.id() as i32), libc::SIGKILL);
                }
                let _ = c.wait();
            }
        }
    }
    let term_child = KillGroup(Some(unsafe {
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .pre_exec(|| {
                libc::setpgid(0, 0);
                Ok(())
            })
            .spawn()
            .unwrap()
    }));
    let live_term_pgid = term_child.0.as_ref().unwrap().id();
    crate::acp::INJECT_ON_ALL_PIDS.set(Some(live_term_pgid));
    let injected = core.entries[&from].acp.as_ref().unwrap().terminal_pids();
    assert!(injected.contains(&live_term_pgid));
    let acp_leader_pid = core.entries[&from].acp.as_ref().unwrap().pid();

    let registry = std::sync::Mutex::new(core);
    // Hand-off stops ACP leader (which exits), but exit proof fails because `live_term_pgid` still lives.
    let err = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "stop fails on live terminal group",
        (None, None),
    )
    .expect_err("hand-off must fail closed while ACP terminal process group remains live");
    assert!(err.contains("still runs"), "unexpected error: {err}");
    assert_eq!(
        crate::holder::local::group_live(acp_leader_pid as i32),
        Some(false),
        "ACP leader must have exited while terminal group stays live"
    );

    // 1) Even after refresh() past EXIT_GRACE, K4 reservation MUST stay held while terminal group lives.
    std::thread::sleep(std::time::Duration::from_millis(260));
    for _ in 0..3 {
        registry.lock().unwrap().refresh().unwrap();
    }
    {
        let core = registry.lock().unwrap();
        assert_eq!(
            core.entries[&from].meta.state,
            SessionState::Running,
            "refresh() must NOT mark row Exited/Resumable while terminal group still lives"
        );
        assert!(
            core.seat_now(&from).live,
            "seat_now must stay live across refresh() while terminal group still lives"
        );
        assert!(
            core.live_writer_keys(&[]).contains_key(&from),
            "K4 live_writer_keys must block competing writers across refresh()"
        );
    }

    // 2) Owner close() MUST also refuse to release K4 while terminal group still lives.
    let close_err = registry
        .lock()
        .unwrap()
        .close(&from, true, false)
        .expect_err("owner close() must NOT release K4 while terminal process group still lives");
    assert!(
        close_err.contains("still runs") || close_err.contains("busy"),
        "unexpected close error: {close_err}"
    );
    {
        let core = registry.lock().unwrap();
        assert_eq!(
            core.entries[&from].meta.state,
            SessionState::Running,
            "failed owner close() must keep row Running while terminal group still lives"
        );
        assert!(
            core.seat_now(&from).live && core.live_writer_keys(&[]).contains_key(&from),
            "K4 live_writer_keys must stay held after failed owner close()"
        );
    }

    // 3) Once the terminal process group exits, off-lock retry / close releases K4 cleanly.
    drop(term_child);
    assert_eq!(
        crate::holder::local::group_live(live_term_pgid as i32),
        Some(false)
    );
    super::super::handoff_acp::flush_off_lock_stops(|| registry.lock().ok());
    {
        let mut core = registry.lock().unwrap();
        core.refresh().unwrap();
        assert!(
            !core.seat_now(&from).live,
            "seat_now must release cleanly once terminal group has exited"
        );
        assert!(
            !core.live_writer_keys(&[]).contains_key(&from),
            "K4 live_writer_keys must release cleanly once terminal group has exited"
        );
    }
    end_handoff(registry, home);
}

#[test]
fn handoff_malformed_or_truncated_current_mode_update_fails_closed_at_release() {
    let acp_prompt_count = |log: &Path| -> usize {
        fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("\"session/prompt\""))
            .count()
    };

    for (tag, kind) in [
        ("handoff-acp-malformed-mode", "malformed"),
        ("handoff-acp-empty-mode", "empty"),
        ("handoff-acp-truncated-mode", "truncated"),
        ("handoff-acp-config-missing-mode", "config-missing"),
        ("handoff-acp-config-null-mode", "config-null"),
    ] {
        let home = scratch(tag);
        let repo = home.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let repo = fs::canonicalize(&repo).unwrap();
        let log = approve_fake_acp(&home, &["modes:request-review,auto"]);
        let mut core = Sessions::open(&home).unwrap();
        let conv = format!("conv-{tag}");

        let launch = core
            .launch(StartSession {
                account: None,
                kind: AgentKind::Acp,
                project: repo.clone(),
                worktree: false,
                label: "ExistingAcp".into(),
                args: vec!["fake".into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .with_teammate("bot-existing");
        let mut launch = launch.prepare().unwrap();
        let target_id = core.start(&launch).unwrap().id;
        launch.committed = true;
        {
            let te = core.entries.get_mut(&target_id).unwrap();
            te.meta.conversation = Some(conv.clone());
            te.meta.ran_mode = Some("ask".into());
        }

        for _ in 0..200 {
            core.flush_delivery().unwrap();
            let ready = core.entries[&target_id]
                .acp
                .as_ref()
                .is_some_and(|a| a.handshaken() && a.current_mode() == Some("request-review"));
            if ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let gate = home.join("bad-mode.gate");
        core.send(
            "user",
            &target_id,
            format!("hold-bad-mode:{}:{kind}", gate.display()),
            vec![],
            true,
        )
        .unwrap();
        for _ in 0..200 {
            core.flush_delivery().unwrap();
            if acp_prompt_count(&log) == 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(acp_prompt_count(&log), 1);

        let from = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
        {
            let fe = core.entries.get_mut(&from).unwrap();
            fe.meta.conversation = Some(conv);
            fe.meta.ran_mode = Some("ask".into());
        }
        let registry = std::sync::Mutex::new(core);
        let reply = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "must fail closed after malformed or truncated mode update",
            (None, None),
        );
        let Ok(Reply::Switched { session: sw, .. }) = reply else {
            panic!("expected Switched to existing ACP target for {tag}, got {reply:?}");
        };
        assert_eq!(sw.id, target_id);

        fs::write(&gate, "go").unwrap();
        for _ in 0..80 {
            registry.lock().unwrap().flush_delivery().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let core = registry.lock().unwrap();
        let acp = core.entries[&target_id].acp.as_ref().unwrap();
        assert_eq!(
            acp.reported_mode(),
            None,
            "{tag}: malformed/truncated current_mode_update must invalidate reported mode"
        );
        assert_eq!(
            acp.current_mode(),
            None,
            "{tag}: malformed/truncated or missing/null mode update must clear current_mode()"
        );
        assert!(
            acp.mode_unmet(),
            "{tag}: mode_unmet must be true after malformed/truncated current_mode_update"
        );
        assert!(
            !acp.ready(),
            "{tag}: release() must fail closed after malformed/truncated current_mode_update"
        );
        assert_eq!(
            acp_prompt_count(&log),
            1,
            "{tag}: queued strict-ceiling hand-off prompt must NOT be delivered"
        );
        drop(core);
        end_handoff(registry, home);
    }
}

#[test]
fn handoff_owner_close_on_remove_unsaved_hold_removes_row_never_persists_closed() {
    let home = scratch("handoff-close-remove-unsaved");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let id = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
    // Stop its PTY cleanly and simulate a failed-launch rollback reservation (`remove_unsaved: true`).
    if let Some(mut pty) = core.entries.get_mut(&id).unwrap().pty.take() {
        let _ = pty.stop();
    }
    super::super::exit_proof::record_hold(&mut core, &id, vec![1_000_000_001], true, true);
    let registry = std::sync::Mutex::new(core);

    let reply = super::super::close_off_lock(registry.lock().unwrap(), &home, &id, false, || {
        registry.lock().ok()
    });
    assert!(
        reply.is_ok(),
        "owner close on exited remove_unsaved hold must succeed: {reply:?}"
    );
    {
        let core = registry.lock().unwrap();
        assert!(
            !core.entries.contains_key(&id),
            "owner close on remove_unsaved hold must remove row via finish_remove_unsaved, not keep it Closed: {:?}",
            core.entries.get(&id).map(|e| &e.meta.state)
        );
        assert!(
            !core.close_hold.exit_proof_holds.contains_key(&id),
            "exit_proof_holds must be cleared after remove_unsaved removal"
        );
    }
    let reopened = Sessions::open(&home).unwrap();
    assert!(
        !reopened.entries.contains_key(&id),
        "failed launch row must NEVER persist on disk as a Closed row after owner close"
    );

    // Also verify direct `Sessions::close` on a `remove_unsaved` hold removes the row without persisting Closed.
    let id2 = {
        let mut core = registry.lock().unwrap();
        let id2 = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
        if let Some(mut pty) = core.entries.get_mut(&id2).unwrap().pty.take() {
            let _ = pty.stop();
        }
        super::super::exit_proof::record_hold(&mut core, &id2, vec![1_000_000_002], true, true);
        core.close(&id2, true, false)
            .expect("direct owner close on exited remove_unsaved hold must succeed");
        assert!(
            !core.entries.contains_key(&id2),
            "direct owner close on remove_unsaved hold must remove row via finish_remove_unsaved"
        );
        id2
    };
    let reopened2 = Sessions::open(&home).unwrap();
    assert!(
        !reopened2.entries.contains_key(&id2),
        "direct owner close on remove_unsaved hold must NEVER persist a Closed row"
    );
    end_handoff(registry, home);
}

#[test]
fn handoff_owner_close_exit_proof_does_not_hold_registry_mutex() {
    use std::os::unix::process::CommandExt;

    let home = scratch("handoff-close-offlock-probe");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let id = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
    if let Some(mut pty) = core.entries.get_mut(&id).unwrap().pty.take() {
        let _ = pty.stop();
    }

    struct KillGroup(Option<std::process::Child>);
    impl Drop for KillGroup {
        fn drop(&mut self) {
            if let Some(mut c) = self.0.take() {
                unsafe {
                    libc::kill(-(c.id() as i32), libc::SIGKILL);
                }
                let _ = c.wait();
            }
        }
    }
    let live_child = KillGroup(Some(unsafe {
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .pre_exec(|| {
                libc::setpgid(0, 0);
                Ok(())
            })
            .spawn()
            .unwrap()
    }));
    let live_pgid = live_child.0.as_ref().unwrap().id();
    super::super::exit_proof::record_hold(&mut core, &id, vec![live_pgid], false, true);
    let registry = std::sync::Arc::new(std::sync::Mutex::new(core));

    let reg_close = registry.clone();
    let home_close = home.to_path_buf();
    let id_close = id.clone();
    let (probing_tx, probing_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel();
    let closer = std::thread::spawn(move || {
        super::super::exit_proof::DURING_CLOSE_EXIT_PROOF.set(Some(Box::new(move || {
            let _ = probing_tx.send(());
            let _ = resume_rx.recv();
        })));
        let guard = reg_close.lock().unwrap();
        super::super::close_off_lock(guard, &home_close, &id_close, false, || {
            reg_close.lock().ok()
        })
    });

    // Wait deterministically until `close_off_lock` is actively inside its off-lock exit-proof probe.
    probing_rx.recv().unwrap();
    {
        let core = registry.try_lock().expect(
            "registry mutex must NOT be held during owner close exit-proof probing/waiting",
        );
        assert!(
            core.seat_now(&id).live,
            "K4 seat_now must remain live while exit-proof probes off-lock"
        );
        assert!(
            core.live_writer_keys(&[]).contains_key(&id),
            "K4 live_writer_keys must remain held while exit-proof probes off-lock"
        );
    }
    resume_tx.send(()).unwrap();

    let close_res = closer.join().unwrap();
    assert!(
        close_res.is_err(),
        "owner close must fail closed while live_pgid still runs: {close_res:?}"
    );
    drop(live_child);
    let reg = std::sync::Arc::try_unwrap(registry).ok().unwrap();
    end_handoff(reg, home);
}

#[test]
fn handoff_exit_proof_fails_closed_when_ps_output_saturates() {
    let home = scratch("handoff-exit-proof-ps-sat");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let id = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
    if let Some(mut pty) = core.entries.get_mut(&id).unwrap().pty.take() {
        let _ = pty.stop();
    }
    // Use our own live process group so the fast ESRCH check falls through to `/bin/ps`.
    let live_pgid = unsafe { libc::getpgrp() } as u32;
    super::super::exit_proof::record_hold(&mut core, &id, vec![live_pgid], false, true);
    let registry = std::sync::Mutex::new(core);

    crate::holder::local::PS_CAP_OVERRIDE.set(Some(32));
    super::super::handoff_acp::flush_off_lock_stops(|| registry.lock().ok());
    crate::holder::local::PS_CAP_OVERRIDE.set(None);

    let core = registry.lock().unwrap();
    assert!(
        core.close_hold.exit_proof_holds.contains_key(&id),
        "saturated /bin/ps output must retain exit_proof_holds (never release K4)"
    );
    assert!(
        core.seat_now(&id).live && core.live_writer_keys(&[]).contains_key(&id),
        "K4 writer exclusion must stay held when /bin/ps saturates its stdout cap"
    );
    drop(core);
    end_handoff(registry, home);
}

#[test]
fn handoff_owner_close_live_acp_without_hold_does_not_hold_registry_mutex() {
    let home = scratch("handoff-close-live-acp-no-hold");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let log = approve_fake_acp(&home, &["ignore-sigterm"]);
    let sigterm_marker = PathBuf::from(format!("{}.sigterm", log.display()));

    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: repo.clone(),
            worktree: false,
            label: "LiveAcpClose".into(),
            args: vec!["fake".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;

    // Wait until the fake ACP agent has handshaken and installed its SIGTERM handler.
    for _ in 0..200 {
        core.flush_delivery().unwrap();
        if core.entries[&id]
            .acp
            .as_ref()
            .is_some_and(|a| a.handshaken())
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        core.entries[&id]
            .acp
            .as_ref()
            .is_some_and(|a| a.handshaken()),
        "fake ACP agent must finish handshake before owner close"
    );
    assert!(
        core.close_hold.exit_proof_holds.is_empty(),
        "test requires NO pre-existing exit_proof_holds entry"
    );

    let registry = std::sync::Arc::new(std::sync::Mutex::new(core));
    let reg_close = registry.clone();
    let home_close = home.to_path_buf();
    let id_close = id.clone();
    let (stopping_tx, stopping_rx) = std::sync::mpsc::channel();
    let (resume_stop_tx, resume_stop_rx) = std::sync::mpsc::channel();
    let (probing_tx, probing_rx) = std::sync::mpsc::channel();
    let (resume_probe_tx, resume_probe_rx) = std::sync::mpsc::channel();
    let closer = std::thread::spawn(move || {
        super::super::exit_proof::DURING_CLOSE_HANDLE_STOP.set(Some(Box::new(move || {
            let _ = stopping_tx.send(());
            let _ = resume_stop_rx.recv();
        })));
        super::super::exit_proof::DURING_CLOSE_EXIT_PROOF.set(Some(Box::new(move || {
            let _ = probing_tx.send(());
            let _ = resume_probe_rx.recv();
        })));
        let guard = reg_close.lock().unwrap();
        super::super::close_off_lock(guard, &home_close, &id_close, false, || {
            reg_close.lock().ok()
        })
    });

    // Checkpoint 1: deterministically synchronized right after lock drop and before `acp.stop()`.
    stopping_rx
        .recv()
        .expect("owner close on live ACP row must drop registry mutex before stopping handles");
    {
        let core = registry
            .try_lock()
            .expect("registry mutex must NOT be held when entering owner close ACP handle stop");
        assert!(
            core.seat_now(&id).live,
            "K4 seat_now must remain live while live ACP handle stops off-lock"
        );
        assert!(
            core.live_writer_keys(&[]).contains_key(&id),
            "K4 live_writer_keys must remain held while live ACP handle stops off-lock"
        );
        assert!(
            !sigterm_marker.exists(),
            "ACP child must not receive SIGTERM until after registry mutex is released"
        );
    }
    resume_stop_tx.send(()).unwrap();

    // Checkpoint 2: deterministically synchronized after `acp.stop()` finished and before re-locking.
    probing_rx
        .recv()
        .expect("owner close on live ACP row must stay off registry mutex through exit-proof");
    assert!(
        sigterm_marker.exists(),
        "ACP child must receive SIGTERM during off-lock owner close"
    );
    {
        let core = registry.try_lock().expect(
            "registry mutex must NOT be held during owner close ACP exit-proof / bounded wait",
        );
        assert!(
            core.seat_now(&id).live,
            "K4 seat_now must remain live while live ACP exit-proof runs off-lock"
        );
        assert!(
            core.live_writer_keys(&[]).contains_key(&id),
            "K4 live_writer_keys must remain held while live ACP exit-proof runs off-lock"
        );
    }
    resume_probe_tx.send(()).unwrap();

    let close_res = closer.join().unwrap();
    assert!(
        close_res.is_ok(),
        "owner close on live ACP row without pre-existing hold must succeed: {close_res:?}"
    );
    {
        let core = registry.lock().unwrap();
        assert_eq!(core.entries[&id].meta.state, SessionState::Closed);
        assert!(core.close_hold.handoff_stopping.is_empty());
        assert!(core.close_hold.exit_proof_holds.is_empty());
        assert!(!core.seat_now(&id).live);
        assert!(!core.live_writer_keys(&[]).contains_key(&id));
    }
    let reg = std::sync::Arc::try_unwrap(registry).ok().unwrap();
    end_handoff(reg, home);
}

struct KillPgidGuard(Option<i32>);

impl Drop for KillPgidGuard {
    fn drop(&mut self) {
        if let Some(pgid) = self.0.take() {
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
            for _ in 0..200 {
                if super::super::handoff::group_esrch(pgid) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }
}

fn assert_ok_stop_retains_hold_until_group_exits(
    registry: &std::sync::Mutex<Sessions>,
    home: &Path,
    id: &str,
    pgid: u32,
    guard: KillPgidGuard,
    label: &str,
) {
    let close_res = super::super::close_off_lock(registry.lock().unwrap(), home, id, false, || {
        registry.lock().ok()
    });
    assert!(
        close_res.is_err(),
        "{label}: owner close must fail closed while child in process group {pgid} survives: {close_res:?}"
    );
    {
        let core = registry.lock().unwrap();
        assert_eq!(
            core.entries[id].meta.state,
            SessionState::Running,
            "{label}: must NOT transition to Closed while process group {pgid} survives"
        );
        let hold = core
            .close_hold
            .exit_proof_holds
            .get(id)
            .expect("must record retryable exit_proof_holds entry");
        assert!(hold.close_on_proof, "{label}: hold must set close_on_proof");
        assert!(
            hold.pgids.contains(&pgid),
            "{label}: hold must track surviving pgid {pgid}, got {:?}",
            hold.pgids
        );
        assert!(
            core.seat_now(id).live && core.live_writer_keys(&[]).contains_key(id),
            "{label}: K4 writer exclusion must remain held until process group exits"
        );
    }

    drop(guard);
    super::super::handoff_acp::flush_off_lock_stops(|| registry.lock().ok());

    let core = registry.lock().unwrap();
    assert_eq!(
        core.entries[id].meta.state,
        SessionState::Closed,
        "{label}: row must close once process group {pgid} actually exits"
    );
    assert!(
        !core.close_hold.exit_proof_holds.contains_key(id),
        "{label}: exit_proof_holds must clear once group exits"
    );
    assert!(
        !core.seat_now(id).live && !core.live_writer_keys(&[]).contains_key(id),
        "{label}: K4 writer exclusion must release once group exits"
    );
}

fn spawn_surviving_pgid() -> (u32, KillPgidGuard) {
    use std::os::unix::process::CommandExt;

    let mut leader = unsafe {
        std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "/bin/sleep 30 </dev/null >/dev/null 2>&1 & echo $!; exit 0",
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .pre_exec(|| {
                libc::setpgid(0, 0);
                Ok(())
            })
            .spawn()
            .unwrap()
    };
    let pgid = leader.id();
    let guard = KillPgidGuard(Some(pgid as i32));
    let _ = leader.wait();
    assert!(
        !super::super::handoff::group_esrch(pgid as i32),
        "surviving background child must keep process group {pgid} alive"
    );
    (pgid, guard)
}

/// Attaches a real `Pty` to a local test holder socket whose `STOP` replies `OK`
/// without killing `pgid`, simulating a holder whose `stop()` returns `Ok(())`
/// while a child in the PTY's process group still survives.
fn attach_ok_stop_pty(socket: PathBuf, pgid: u32) -> crate::pty::Pty {
    use crate::holder::frame;
    use std::io::{Read, Write};

    let _ = fs::remove_file(&socket);
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let _ = stream.write_all(&frame::hello());
        let mut theirs = [0; 12];
        if stream.read_exact(&mut theirs).is_err() || frame::read_frame(&mut stream).is_err() {
            return;
        }
        let mut ok = pgid.to_be_bytes().to_vec();
        ok.extend(1u64.to_be_bytes());
        ok.extend([0, 0]);
        ok.extend(0u64.to_be_bytes());
        if frame::write_frame(&mut stream, frame::OK, &ok).is_err() {
            return;
        }
        while let Ok((op, _)) = frame::read_frame(&mut stream) {
            match op {
                frame::ALIVE => {
                    if frame::write_frame(&mut stream, frame::OK, &[1]).is_err() {
                        break;
                    }
                }
                frame::STOP => {
                    let _ = frame::write_frame(&mut stream, frame::OK, &[]);
                    break;
                }
                _ => {
                    let _ = frame::write_frame(&mut stream, frame::OK, &[]);
                }
            }
        }
    });
    let me = std::process::id();
    let record = crate::holder::Record {
        socket,
        protocol: frame::PROTOCOL,
        pid: me,
        started: crate::peer::started(me).unwrap(),
    };
    match crate::pty::Pty::attach(&record, std::time::Duration::from_secs(2)) {
        crate::pty::Attach::Attached(pty) => *pty,
        crate::pty::Attach::Gone(why) => panic!("expected Attached test PTY: {why}"),
        _ => panic!("expected Attached test PTY"),
    }
}

#[test]
fn handoff_owner_close_pty_and_stale_ok_stop_still_proves_group_exit() {
    let home = scratch("handoff-close-pty-stale-ok-stop");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(&repo).unwrap();
    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);

    // Case 1: Live PTY row without pre-existing hold whose `pty.stop()` returns `Ok(())`
    // while a child in its process group still survives.
    let (pty_pgid, pty_guard) = spawn_surviving_pgid();
    let pty_sock =
        std::env::temp_dir().join(format!("ns-ok-stop-{}-{pty_pgid}.sock", std::process::id()));
    let ok_stop_pty = attach_ok_stop_pty(pty_sock.clone(), pty_pgid);
    let pty_id = {
        let mut core = registry.lock().unwrap();
        let id = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
        let entry = core.entries.get_mut(&id).unwrap();
        if let Some(mut old) = entry.pty.take() {
            let _ = old.stop();
        }
        entry.meta.state = SessionState::Running;
        entry.meta.pid = Some(pty_pgid);
        entry.pty = Some(ok_stop_pty);
        assert!(core.close_hold.exit_proof_holds.is_empty());
        id
    };
    assert_ok_stop_retains_hold_until_group_exits(
        &registry, &home, &pty_id, pty_pgid, pty_guard, "live-pty",
    );
    let _ = fs::remove_file(&pty_sock);

    // Case 2: Live Stale row without pre-existing hold whose `stop_stale()` returns `true`
    // (leader already exited) while a child in its process group still survives.
    let (stale_pgid, stale_guard) = spawn_surviving_pgid();
    let stale_id = {
        let mut core = registry.lock().unwrap();
        let id = live_writer_in(&mut core, &repo, &repo, AgentKind::Codex);
        let entry = core.entries.get_mut(&id).unwrap();
        if let Some(mut pty) = entry.pty.take() {
            let _ = pty.stop();
        }
        entry.meta.state = SessionState::Running;
        entry.meta.pid = Some(stale_pgid);
        entry.stale = Some(super::super::Stale {
            record: crate::holder::Record {
                protocol: 1,
                pid: u32::MAX,
                started: 0,
                socket: std::env::temp_dir().join(format!(
                    "ns-missing-stale-{}-{stale_pgid}.sock",
                    std::process::id()
                )),
            },
            pid: stale_pgid,
            started: None,
            run_start: 0,
            retry: std::time::Instant::now(),
            busy: 0,
        });
        assert!(core.close_hold.exit_proof_holds.is_empty());
        id
    };
    assert_ok_stop_retains_hold_until_group_exits(
        &registry,
        &home,
        &stale_id,
        stale_pgid,
        stale_guard,
        "live-stale",
    );
    end_handoff(registry, home);
}
