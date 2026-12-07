//! O2-08 round 2 (Carbon audit MF-2, MF-4): one writer per physical checkout counts every live writer, an unreadable
//! checkout refuses a writer, and a read-only seat stays read-only when staffed as Codex or resumed.
use super::*;
use crate::ledger::Task;

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

fn repo_in(home: &Path) -> PathBuf {
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("f.txt"), "f\n").unwrap();
    git(&repo, &["add", "f.txt"]);
    git(&repo, &["commit", "-qm", "init"]);
    fs::canonicalize(repo).unwrap()
}

/// A live Claude-kind agent in `cwd`, with the checkout key its start would have read.
fn writer_in(core: &mut Sessions, project: &Path, cwd: &Path) -> String {
    let id = cat_as(core, project, AgentKind::Claude);
    let e = core.entries.get_mut(&id).unwrap();
    e.meta.cwd = cwd.to_path_buf();
    e.checkout_key = crate::ledger::checkout_key(cwd).ok();
    id
}

fn plan(
    registry: &std::sync::Mutex<Sessions>,
    home: &Path,
    task: &Task,
    role: &str,
    kind: Option<AgentKind>,
) -> Response {
    crate::ledger::staff_plan(
        registry, home, task, role, None, None, None, None, kind, None,
    )
}

/// MF-2: a live writer seated with no worktree (in the place) blocks a second writer staffed there for another task
/// (`task hand --to new`, `task staff`) and a second writer assigned there; an unseated live writer reached through
/// another path to the same `.git` blocks one in the task's worktree.
#[test]
fn mf2_every_live_writer_holds_its_checkout() {
    let home = scratch("mf2-k4");
    let repo = repo_in(&home);
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let ledger = crate::ledger::Ledger::open(&home);
    let (t1, _) = ledger.make(&repo, None, "First", &[], false, 1).unwrap();
    let (t2, _) = ledger.make(&repo, None, "Second", &[], false, 2).unwrap();
    let (w1, w2) = {
        let mut core = registry.lock().unwrap();
        (
            writer_in(&mut core, &repo, &repo),
            writer_in(&mut core, &repo, &repo),
        )
    };
    ledger
        .seat_with_write(&t1.id, &w1, "Builder", None, 3, &|_| false, true, None)
        .unwrap();

    let staffed = plan(&registry, &home, &t2, "Builder", None);
    assert!(
        staffed
            .as_ref()
            .is_err_and(|e| e.contains("already has a writer")),
        "MF-2: a second writer was staffed into a checkout with a live writer: {staffed:?}"
    );
    let mut assign = advance_start_tests_task("assign", &repo);
    if let Request::Task { id, session, .. } = &mut assign {
        *id = Some(t2.id.clone());
        *session = Some(w2.clone());
    }
    let assigned = crate::ledger::dispatch(&registry, None, assign);
    assert!(
        assigned
            .as_ref()
            .is_err_and(|e| e.contains("already has a writer")),
        "MF-2: a second writer was assigned into a checkout with a live writer: {assigned:?}"
    );

    // Another path to the task worktree's `.git`: the unseated writer there holds it.
    let wt = home.join("wt1");
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "b1", wt.to_str().unwrap()],
    );
    let wt = fs::canonicalize(wt).unwrap();
    let t3 = ledger
        .worktree_made(&repo, "lead", &wt, "third", 4)
        .unwrap();
    let wt_key = crate::ledger::checkout_key(&wt).unwrap();
    let alt = home.join("alt");
    fs::create_dir_all(&alt).unwrap();
    fs::write(
        alt.join(".git"),
        format!("gitdir: {}\n", wt_key.1.display()),
    )
    .unwrap();
    let w3 = writer_in(
        &mut registry.lock().unwrap(),
        &repo,
        &fs::canonicalize(&alt).unwrap(),
    );
    let core = registry.lock().unwrap();
    let all = ledger.list().unwrap();
    let live = |s: &str| core.entries.get(s).is_some_and(|e| e.agent_live());
    let unseated = crate::ledger::check_checkout_conflict(
        &all,
        &wt_key,
        &live,
        &crate::ledger::open_worktree_keys(&all),
        &core.live_writer_keys(&[]),
    );
    assert!(
        unseated.as_ref().is_err_and(|e| e.contains(&w3)),
        "MF-2: an unseated live writer of task {} was not counted: {unseated:?}",
        t3.id
    );
    drop(core);
    end_writes(registry, home);
}

fn advance_start_tests_task(operation: &str, project: &Path) -> Request {
    Request::Task {
        operation: operation.into(),
        id: None,
        text: String::new(),
        accept: vec![],
        project: Some(project.to_path_buf()),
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
        account: None,
        after: vec![],
        item: None,
    }
}

/// MF-2: a writer seat is never planned in a folder whose `.git` cannot be read (it could share a git dir with a
/// live writer). A plain folder outside any repository is keyed by its path: a second writer there is refused.
#[test]
fn mf2_unreadable_checkout_refuses_a_writer() {
    let home = scratch("mf2-unresolved");
    let broken = home.join("broken");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join(".git"), "gitdir: /nowhere/at/all\n").unwrap();
    let broken = fs::canonicalize(broken).unwrap();
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&broken, None, "Broken", &[], false, 1).unwrap();
    let staffed = plan(&registry, &home, &task, "Builder", None);
    assert!(
        staffed
            .as_ref()
            .is_err_and(|e| e.starts_with("checkout_unresolved:")),
        "MF-2: a writer was planned in an unreadable checkout: {staffed:?}"
    );

    let plain =
        std::env::temp_dir().join(format!("ns-mf2-plain-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&plain).unwrap();
    let plain = fs::canonicalize(plain).unwrap();
    let (t1, _) = ledger
        .make(&plain, None, "Plain one", &[], false, 2)
        .unwrap();
    let (t2, _) = ledger
        .make(&plain, None, "Plain two", &[], false, 3)
        .unwrap();
    let w1 = writer_in(&mut registry.lock().unwrap(), &plain, &plain);
    ledger
        .seat_with_write(&t1.id, &w1, "Builder", None, 4, &|_| false, true, None)
        .unwrap();
    let second = plan(&registry, &home, &t2, "Builder", None);
    assert!(
        second
            .as_ref()
            .is_err_and(|e| e.contains("already has a writer")),
        "MF-2: a second writer was planned in a plain folder with a live writer: {second:?}"
    );
    let _ = fs::remove_dir_all(&plain);
    end_writes(registry, home);
}

/// MF-4: a Codex role that does not write is planned with `READ_ONLY_ARG`, and a resumed read-only conversation
/// launches read-only again.
#[test]
fn mf4_staffed_codex_reader_and_resumed_reader_stay_read_only() {
    let home = scratch("mf4-ro");
    let repo = repo_in(&home);
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let (task, _) = crate::ledger::Ledger::open(&home)
        .make(&repo, None, "Read", &[], false, 1)
        .unwrap();
    let Ok(Reply::Staff { session, .. }) =
        plan(&registry, &home, &task, "Reviewer", Some(AgentKind::Codex))
    else {
        panic!("no plan");
    };
    assert!(
        session.args.iter().any(|a| a == crate::api::READ_ONLY_ARG),
        "MF-4: a staffed Codex reader starts without READ_ONLY_ARG: {:?}",
        session.args
    );

    let mut core = registry.lock().unwrap();
    let id = cat_as(&mut core, &repo, AgentKind::Codex);
    core.grants.read_only.insert(id.clone());
    core.entries.get_mut(&id).unwrap().meta.agent_session_id = Some("conv-ro".into());
    let _ = core.close(&id, true, false);
    let launch = core.launch(StartSession {
        account: None,
        kind: AgentKind::Codex,
        project: repo.clone(),
        worktree: false,
        label: String::new(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("conv-ro".into()),
    });
    assert!(
        launch.read_only,
        "MF-4: a resumed read-only conversation launched as a writer"
    );
    drop(launch);
    drop(core);
    end_writes(registry, home);
}

/// A home short enough for holder sockets (`sun_path`), for a test that restarts the core.
fn short_home(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("ns-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    fs::canonicalize(home).unwrap()
}

/// R2-MF-2: a read-only run keeps its flag on its row. After a core restart it is reattached read-only: it holds no
/// checkout as a writer (K4), a model switch or fast restart reads it as read-only (`sandbox_kept`), and a resume of it
/// launches read-only.
#[test]
fn r2_mf2_read_only_survives_a_core_restart() {
    let home = short_home("r2mf2");
    let mut core = Sessions::open(&home).unwrap();
    let id = cat_as(&mut core, &home, AgentKind::Claude);
    let start = |resume: Option<&str>| StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: home.clone(),
        worktree: false,
        label: String::new(),
        args: vec![],
        model: None,
        effort: None,
        resume: resume.map(String::from),
    };
    let mut launch = core.launch(start(None));
    launch.read_only = true; // as `--read-only` leaves it (`take_no_mcp_arg`)
    core.record_launch_flags(&id, &launch);
    drop(launch);
    {
        let e = core.entries.get_mut(&id).unwrap();
        e.meta.agent_version = Some("test".into()); // no `--version` probe at the reopen
        e.meta.agent_session_id = Some("conv-r2mf2".into());
    }
    core.save().unwrap();
    core.leave().unwrap();
    drop(core);

    let mut core = Sessions::open(&home).unwrap();
    assert!(core.entries[&id].agent_live(), "the run was not reattached");
    assert!(
        core.launched_read_only(&id),
        "R2-MF-2: a reattached read-only run reads as a writer"
    );
    assert!(
        !core.live_writer_keys(&[]).contains_key(&id),
        "R2-MF-2: a reattached read-only run holds its checkout as a writer"
    );
    let _ = core.close(&id, true, false);
    let launch = core.launch(start(Some("conv-r2mf2")));
    assert!(
        launch.read_only,
        "R2-MF-2: a resume after a core restart launched a read-only run as a writer"
    );
    drop(launch);
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// R2-MF-2: a live session seated only as a reader holds no checkout as a writer, even when the registry does not know
/// it as read-only (a row from before the flag was kept).
#[test]
fn r2_mf2_a_seated_reader_is_no_unseated_writer() {
    let home = scratch("r2mf2-seat");
    let repo = repo_in(&home);
    let ledger = crate::ledger::Ledger::open(&home);
    let (mut task, _) = ledger.make(&repo, None, "Read", &[], false, 1).unwrap();
    let key = crate::ledger::checkout_key(&repo).unwrap();
    task.worktrees = vec![repo.clone()];
    task.seats.push(crate::ledger::Seat {
        session: "reader".into(),
        name: "Reviewer".into(),
        role: "Reviewer".into(),
        writes: false,
        briefed: false,
        worktree: Some(repo.clone()),
        at: 1,
        bot: None,
        family: None,
        kind: None,
        follows: None,
        briefed_by: None,
        keep_open: false,
    });
    let all = vec![task];
    let worktrees = BTreeMap::from([(repo.clone(), key.clone())]);
    let seat_keys = BTreeMap::from([("reader".to_string(), key.clone())]);
    let got = crate::ledger::check_checkout_conflict(&all, &key, &|_| true, &worktrees, &seat_keys);
    assert!(
        got.is_ok(),
        "R2-MF-2: a seated reader blocked a writer: {got:?}"
    );
    let _ = fs::remove_dir_all(home);
}

/// R2-SF-1: a run started from an earlier run's Seatbelt spec (a model switch, fast restart or resume) writes its own
/// ended marker and the artifact folder it really uses, and no longer the earlier run's.
#[test]
fn r2_sf1_a_restarted_run_writes_its_own_marker_and_folder() {
    let home = scratch("r2sf1");
    let marker = |id: &str| crate::sessions::refresh::ended_marker(&home, id);
    let folder = |id: &str| home.join("artifacts").join(id);
    let mut spec = crate::sandbox::ReadOnlyCheckout::discover(&home, &home, None);
    spec.home_writable.extend([marker("old"), folder("old")]);
    let kept = fs::canonicalize(&home)
        .unwrap()
        .join("artifacts")
        .join("first");
    let got = crate::sessions::spawn::run_sandbox(&spec, &home, "new", Some(&kept));
    for want in [marker("new"), kept.clone(), home.join("hook-journal")] {
        assert!(
            got.home_writable.contains(&want),
            "R2-SF-1: {want:?} not writable: {:?}",
            got.home_writable
        );
    }
    for gone in [marker("old"), folder("old")] {
        assert!(
            !got.home_writable.contains(&gone),
            "R2-SF-1: the earlier run's {gone:?} stays writable"
        );
    }
    let fresh = crate::sessions::spawn::run_sandbox(&spec, &home, "new", None);
    assert!(fresh.home_writable.contains(&folder("new")));
    let _ = fs::remove_dir_all(home);
}

/// R2-MF-3: a seat whose run is resumed over ACP reads as the loading run while it loads, and the run takes the seat
/// once its load succeeds, so K4 and K9 follow it; a failed load leaves the seat where it was.
#[test]
fn r2_mf3_acp_resume_takes_the_seats() {
    let home = scratch("r2mf3");
    let repo = repo_in(&home);
    let mut core = Sessions::open(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&repo, None, "Acp", &[], false, 1).unwrap();
    let seats = |ledger: &crate::ledger::Ledger| -> Vec<(String, bool)> {
        let t = ledger
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task.id)
            .unwrap();
        t.seats
            .iter()
            .map(|s| (s.session.clone(), s.writes))
            .collect()
    };
    let old = cat_as(&mut core, &repo, AgentKind::Acp);
    ledger
        .seat_with_write(&task.id, &old, "Builder", None, 2, &|_| false, true, None)
        .unwrap();
    core.entries.get_mut(&old).unwrap().meta.state = SessionState::Exited;
    let failed = cat_as(&mut core, &repo, AgentKind::Acp);
    let next = cat_as(&mut core, &repo, AgentKind::Acp);
    core.acp_loading.insert(next.clone(), vec![old.clone()]);
    assert!(
        core.seat_now(&old).live,
        "R2-MF-3: a seat whose run is loading over ACP reads as stopped"
    );

    core.acp_loading.insert(failed.clone(), vec![old.clone()]);
    core.settle_acp_loads(vec![(failed, false)]);
    assert_eq!(
        seats(&ledger),
        vec![(old.clone(), true)],
        "a failed load moved the seat"
    );

    assert!(core.settle_acp_loads(vec![(next.clone(), true)]));
    assert_eq!(
        seats(&ledger),
        vec![(next.clone(), true)],
        "R2-MF-3: the loaded ACP run did not take the seat of the run it continues"
    );
    assert!(!core.entries.contains_key(&old));
    assert!(core.seat_now(&next).live);
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// R3-MF-1: resuming an unseated read-only Claude session without `--read-only` restores
/// `--disallowedTools`, and resuming a read-only Codex session with writable sandbox flags is
/// refused (never spawning a writable process marked `read_only = true`).
#[test]
fn r3_mf1_unseated_readonly_resume_restores_claude_and_refuses_writable_codex() {
    let home = scratch("r3mf1");
    let repo = repo_in(&home);
    let mut core = Sessions::open(&home).unwrap();
    let claude_id = cat_as(&mut core, &repo, AgentKind::Claude);
    {
        let e = core.entries.get_mut(&claude_id).unwrap();
        e.read_only = true;
        e.meta.read_only = true;
        e.meta.agent_session_id = Some("conv-r3-claude".into());
        e.meta.state = SessionState::Exited;
    }
    let start_claude = StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: repo.clone(),
        worktree: false,
        label: String::new(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("conv-r3-claude".into()),
    };
    let mut launch = core.launch(start_claude.clone());
    assert!(launch.read_only);
    launch.take_no_mcp_arg();
    assert!(
        crate::caps::launched_read_only(AgentKind::Claude, &launch.start.args),
        "R3-MF-1: inherited read_only Claude resume dropped --disallowedTools: {:?}",
        launch.start.args
    );
    let restored = core.resume_gate(&start_claude, &repo).unwrap();
    let effective = restored.as_ref().unwrap_or(&start_claude);
    assert!(
        crate::caps::launched_read_only(AgentKind::Claude, &effective.args),
        "R3-MF-1: resume_gate did not restore --disallowedTools for unseated read-only Claude: {:?}",
        effective.args
    );

    let codex_id = cat_as(&mut core, &repo, AgentKind::Codex);
    {
        let e = core.entries.get_mut(&codex_id).unwrap();
        e.read_only = true;
        e.meta.read_only = true;
        e.meta.agent_session_id = Some("conv-r3-codex".into());
        e.meta.state = SessionState::Exited;
    }
    for bad in [
        vec!["--sandbox".into(), "workspace-write".into()],
        vec!["--full-auto".into()],
    ] {
        let start_codex = StartSession {
            account: None,
            kind: AgentKind::Codex,
            project: repo.clone(),
            worktree: false,
            label: String::new(),
            args: bad.clone(),
            model: None,
            effort: None,
            resume: Some("conv-r3-codex".into()),
        };
        let err = core
            .resume_gate(&start_codex, &repo)
            .expect_err(&format!("R3-MF-1: writable Codex resume {bad:?} allowed"));
        assert!(
            err.contains("writable sandbox"),
            "unexpected Codex refusal: {err}"
        );
    }
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// R3-MF-2: `seat_read_only` consumes the `STAFFED` note even when the planned reader is already
/// `launched_read_only`, so a later hand-started writable Codex with the same label cannot steal it.
#[test]
fn r3_mf2_seat_read_only_consumes_staffed_note_before_short_circuit() {
    let home = scratch("r3mf2");
    let repo = repo_in(&home);
    let mut core = Sessions::open(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&repo, None, "Review", &[], false, 1).unwrap();
    let lead = cat_as(&mut core, &repo, AgentKind::Claude);
    let now = queue::now_ms();
    let label = "Codex reviewer · Review";
    crate::ledger::staffed(&task.id, label, vec![], now, Some(&lead));

    let r1 = cat_as(&mut core, &repo, AgentKind::Codex);
    {
        let e = core.entries.get_mut(&r1).unwrap();
        e.read_only = true;
        e.meta.read_only = true;
        e.args = Some(vec![]);
    }
    assert!(core.seat_read_only(&task, &r1, label, now, Some(&lead)));

    let w2 = cat_as(&mut core, &repo, AgentKind::Codex);
    core.entries.get_mut(&w2).unwrap().args = Some(vec![]);
    assert!(
        !core.seat_read_only(&task, &w2, label, now, Some(&lead)),
        "R3-MF-2: leftover STAFFED note turned writable Codex w2 read-only"
    );
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// R3-SF-1: writer-gate `live` closures treat a prior seat as live while its ACP resume is loading.
#[test]
fn r3_sf1_writer_gates_treat_acp_loading_prior_as_live() {
    let home = scratch("r3sf1");
    let repo = repo_in(&home);
    let wt1 = home.join("wt1");
    let wt2 = home.join("wt2");
    fs::create_dir_all(&wt1).unwrap();
    fs::create_dir_all(&wt2).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let old = cat_as(&mut core, &wt1, AgentKind::Acp);
    let task = ledger.worktree_made(&repo, &old, &wt1, "Multi", 1).unwrap();
    let _ = ledger.worktree_made(&repo, &old, &wt2, "Multi", 1).unwrap();
    ledger
        .seat_with_write(
            &task.id,
            &old,
            "Builder",
            Some(&wt1),
            2,
            &|_| false,
            true,
            None,
        )
        .unwrap();
    core.entries.get_mut(&old).unwrap().meta.state = SessionState::Exited;
    let loading = cat_as(&mut core, &wt1, AgentKind::Acp);
    core.acp_loading.insert(loading, vec![old]);

    let child = cat_as(&mut core, &wt2, AgentKind::Claude);
    let child_session = core.entries[&child].meta.clone();
    let res = core
        .seat_child(&ledger, &wt2, &child_session, false)
        .expect("wt2 is in task");
    assert!(
        res.is_err(),
        "R3-SF-1: seat_child allowed a second writer while ACP resume was loading"
    );
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// R3-NIT-1: `close_write` rejects `BoardPut` with a nonexistent `session_id` before the guard can
/// close the linked ledger item.
#[test]
fn r3_nit1_close_write_rejects_missing_board_put_session_id() {
    let home = scratch("r3nit1");
    let repo = repo_in(&home);
    let mut core = Sessions::open(&home).unwrap();
    let lead = cat_as(&mut core, &repo, AgentKind::Claude);
    let snap = core.snapshot_sessions();
    let put_create = Request::BoardPut {
        id: None,
        title: "Card".into(),
        note: String::new(),
        session_id: Some(lead.clone()),
        column: None,
    };
    let Ok(Reply::BoardSnapshot { board }) = crate::board::rights::serve(
        &home,
        &snap,
        crate::board::rights::Writer::Owner,
        put_create,
    ) else {
        panic!("expected BoardSnapshot response");
    };
    let card_id = board
        .cards
        .iter()
        .find(|c| c["source"] == "manual")
        .and_then(|c| c["id"].as_str())
        .unwrap()
        .to_string();
    let bad_done = Request::BoardPut {
        id: Some(card_id.clone()),
        title: "Card".into(),
        note: String::new(),
        session_id: Some("nonexistent-session".into()),
        column: Some("done".into()),
    };
    let err = match crate::board::rights::close_write(&home, &snap, &lead, &bad_done) {
        Err(e) => e,
        Ok(_) => panic!("R3-NIT-1: close_write accepted nonexistent session_id on BoardPut"),
    };
    assert!(
        err.contains("linked board session not found"),
        "unexpected error: {err}"
    );
    // R4-MF-1 (Ticket 621): keeping a card's already-linked pruned/resumed creator session_id
    // must remain allowed on BoardPut edits/moves.
    let kept_pruned = Request::BoardPut {
        id: Some(card_id),
        title: "Card".into(),
        note: "Updated note".into(),
        session_id: Some(lead.clone()),
        column: Some("working".into()),
    };
    assert!(
        crate::board::rights::close_write(&home, &[], &lead, &kept_pruned).is_ok(),
        "R4-MF-1: close_write rejected a card keeping its own pruned creator session_id"
    );
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}
