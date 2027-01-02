//! A `ledger.json` that cannot be read gives no right and starts nothing, and no save replaces it.
use super::*;
use crate::ledger::Ledger;

type Ask<'a> = &'a dyn Fn() -> Result<(), String>;

#[test]
fn an_unreadable_ledger_widens_no_right_and_starts_nothing() {
    let home = scratch("unread-ledger");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let core = Sessions::open(&home).unwrap();
    let ledger = Ledger::open(&home);
    ledger.set_place(&proj, None, Some("edits"), None).unwrap();
    let file = home.join("ledger.json");
    let good = fs::read(&file).unwrap();
    let start = StartSession::empty(AgentKind::Shell, proj.clone());
    let reads = || {
        core.scheduled_launch(Some(&proj), &start).map(drop)?;
        core.not_the_coordinator("s-any")
    };
    reads().unwrap();
    for bad in ["{ not json", r#"{"version":99,"next":1,"tasks":[]}"#] {
        fs::write(&file, bad).unwrap();
        let why = core.scheduled_launch(Some(&proj), &start).map(drop);
        assert!(why.unwrap_err().contains("ledger.json"), "{bad}");
        let why = core.not_the_coordinator("s-any").unwrap_err();
        assert!(why.contains("ledger.json"), "{bad}: {why}");
        let seen = ledger.load_snapshot();
        assert!(seen.seats_read_only(&["s-any".into()]), "{bad}");
        assert_eq!(seen.place(&proj).seats, "ask", "{bad}");
        let rules = ledger.place(&proj);
        assert_eq!((rules.seats.as_str(), rules.auto), ("ask", false), "{bad}");
        let brief = crate::project_notes::lead_rules(&home, &proj);
        assert!(brief.contains("cannot be read"), "{bad}: {brief}");
        let marked = || serde_json::json!(crate::store::unread::list(&home));
        assert_eq!(marked()[0]["file"], "ledger.json");
        ledger.set_ask_merge(&proj, true).unwrap_err();
        ledger.retire_budget_caps(3).unwrap_err();
        assert_eq!(fs::read(&file).unwrap(), bad.as_bytes(), "left as it was");
        // One bad read leaves nothing behind.
        fs::write(&file, &good).unwrap();
        reads().unwrap();
        assert_eq!(ledger.place(&proj).seats, "edits");
        assert_eq!(marked(), serde_json::json!([]));
    }
}

/// A file that is being replaced is read once more, and the good read leaves no mark.
#[test]
fn a_failed_read_is_tried_once_more() {
    let home = scratch("unread-again");
    let ledger = Ledger::open(&home);
    ledger.set_ask_merge(&home, true).unwrap();
    crate::store::FAIL_READ.set(Some((home.join("ledger.json"), 0, 1)));
    ledger.list().unwrap();
    assert!(crate::store::read_failed());
    assert_eq!(crate::store::unread::list(&home), []);
}

/// Whichever single read of a start fails, the start does not go on as if the folder had no task or the caller no seat.
#[test]
fn one_failed_read_opens_no_gate() {
    let home = scratch("unread-once");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(repo).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let root = cat_as(&mut core, &repo, AgentKind::Shell);
    let reviewer = cat_as(&mut core, &repo, AgentKind::Claude);
    core.entries.get_mut(&reviewer).unwrap().read_only = true;
    core.entries.get_mut(&reviewer).unwrap().meta.read_only = true;
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(&repo, Some(&root), "One", &[], false, 1)
        .unwrap();
    ledger.attach(&task.id, &repo, 2).unwrap();
    ledger
        .seat_with_write(
            &task.id,
            &reviewer,
            "Reviewer",
            None,
            3,
            &|_| false,
            false,
            None,
        )
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats[0].briefed_by = Some(crate::ledger::BriefBy::Core);
            t.watch.breaker_open = true;
            Ok(true)
        })
        .unwrap();
    let file = home.join("ledger.json");
    let fail = |good, tries| crate::store::FAIL_READ.set(Some((file.clone(), good, tries)));

    let caller = crate::grants::Caller {
        id: root,
        project: repo.clone(),
    };
    for resume in [
        None,
        Some("11111111-2222-4333-8444-555555555555".to_string()),
    ] {
        let mut start = StartSession::empty(AgentKind::Claude, repo.clone());
        start.args = vec![READ_ONLY_ARG.into()];
        start.resume = resume.clone();
        let mut launch = core.launch(start);
        launch.project = repo.clone();
        launch.cwd = repo.clone();
        launch.read_only = true; // as `prepare` reads the argument
        for good in 0..20 {
            fail(good, 2);
            let why = core.start_granted(&caller, &launch, false).unwrap_err();
            let failed = crate::store::read_failed();
            assert!(
                why.starts_with("start_breaker_open:") || failed && why.contains("ledger.json"),
                "{resume:?}, read {good}: {why}"
            );
            if !failed {
                break;
            }
        }
    }
    let wt = repo.as_path();
    let asks: [(&str, Ask); 7] = [
        ("depth", &|| core.check_depth(&reviewer)),
        ("writer", &|| ledger.writer_free(wt, |_| false)),
        ("made", &|| {
            ledger.worktree_made(wt, "l", wt, "n", 4).map(drop)
        }),
        ("seat", &|| {
            ledger.seat(wt, "s", "n", 4, &|_| false).map(drop)
        }),
        ("told", &|| ledger.told("s", wt, "n", "words", 4).map(drop)),
        ("crash", &|| {
            ledger.record_breaker_seat_crash(&reviewer).map(drop)
        }),
        ("turn", &|| ledger.record_breaker_turn(&reviewer).map(drop)),
    ];
    let mut passed = vec![];
    for (name, ask) in asks {
        fail(0, 2);
        let why = ask().err().unwrap_or_default();
        assert!(crate::store::read_failed(), "{name}");
        if !why.contains("ledger.json") {
            passed.push((name, why));
        }
    }
    assert!(passed.is_empty(), "{passed:?}");
    let _ = core.handle(Request::Stop);
}

/// A loaded ACP run whose seat could not be moved keeps the old row and its restrictions until a later pass moves it.
#[test]
fn an_acp_resume_moves_its_seat_before_the_old_row_goes() {
    let home = scratch("unread-acp");
    let repo = home.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let repo = fs::canonicalize(repo).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (old, next) = (
        cat_as(&mut core, &repo, AgentKind::Acp),
        cat_as(&mut core, &repo, AgentKind::Acp),
    );
    let ledger = Ledger::open(&home);
    let (task, _) = ledger.make(&repo, None, "Acp", &[], false, 1).unwrap();
    ledger
        .seat_with_write(&task.id, &old, "Builder", None, 2, &|_| false, true, None)
        .unwrap();
    core.entries.get_mut(&old).unwrap().meta.state = SessionState::Exited;
    core.close_hold
        .acp_loading
        .insert(next.clone(), vec![old.clone()]);
    let mut failures = 0;
    for good in 0..20 {
        crate::store::FAIL_READ.set(Some((home.join("ledger.json"), good, 2)));
        let left = core.settle_acp_loads(vec![(next.clone(), true)]);
        let failed = crate::store::read_failed();
        let moved = ledger.standing(&next).unwrap().is_some();
        assert_eq!((left, moved), (!failed, !failed), "read {good}");
        assert_eq!(core.entries.contains_key(&old), failed, "read {good}");
        assert_eq!(core.seat_now(&old).live, failed, "read {good}");
        if !failed {
            break;
        }
        failures += 1;
    }
    assert!(failures > 0);
    let _ = core.handle(Request::Stop);
}

/// The window gets the rules of a place as they are stored, or an error: never the rules of a ledger nobody read.
#[test]
fn a_task_list_never_shows_invented_rules() {
    let home = scratch("unread-rules");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let ledger = Ledger::open(&home);
    ledger.set_place(&proj, None, Some("edits"), None).unwrap();
    let (task, _) = ledger.make(&proj, None, "Shown", &[], false, 1).unwrap();
    for op in ["list", "show"] {
        for good in 0..40 {
            let ask =
                serde_json::json!({"op": "task", "operation": op, "id": task.id, "project": proj});
            let ask = serde_json::from_value(ask).unwrap();
            crate::store::FAIL_READ.set(Some((home.join("ledger.json"), good, 2)));
            let shown = crate::ledger::dispatch(&registry, None, ask);
            let failed = crate::store::read_failed();
            match shown {
                Ok(Reply::Tasks { place, .. }) => {
                    assert_eq!(place.unwrap().seats, "edits", "{op}, read {good}");
                }
                other => assert!(failed && other.is_err(), "{op}, read {good}"),
            }
            if !failed {
                break;
            }
        }
    }
}

/// One failed read never makes a writer read-only for good: the start is refused, and the next one is a writer again.
#[test]
fn one_failed_read_never_makes_a_writer_read_only() {
    let home = scratch("unread-writer");
    let mut core = Sessions::open(&home).unwrap();
    let proj = fs::canonicalize(&*home).unwrap();
    let old = cat_as(&mut core, &proj, AgentKind::Codex);
    let meta = &mut core.entries.get_mut(&old).unwrap().meta;
    meta.agent_session_id = Some("11111111-2222-4333-8444-555555555555".into());
    meta.state = SessionState::Exited;
    let ledger = Ledger::open(&home);
    let (task, _) = ledger.make(&proj, None, "Kept", &[], false, 1).unwrap();
    ledger
        .seat_with_write(&task.id, &old, "Builder", None, 2, &|_| false, true, None)
        .unwrap();
    for again in [false, true] {
        for good in 0..20 {
            let mut start = StartSession::empty(AgentKind::Codex, proj.clone());
            start.resume = Some("11111111-2222-4333-8444-555555555555".into());
            crate::store::FAIL_READ.set(Some((home.join("ledger.json"), good, 2)));
            let mut launch = core.launch(start);
            launch.project = proj.clone();
            launch.cwd = proj.clone();
            if again {
                launch.again(&core, &old, true);
            }
            let failed = crate::store::read_failed();
            if launch.read_only {
                let why = core.start(&launch).unwrap_err();
                assert!(why.contains("ledger.json"), "{again}, read {good}: {why}");
            }
            if !failed {
                assert!(!launch.read_only, "{again}");
                break;
            }
        }
    }
    let _ = core.handle(Request::Stop);
}

/// A plain shell needs no rule of the task records: with it the user can repair the file. An agent is refused.
#[test]
fn a_shell_starts_while_the_ledger_cannot_be_read() {
    let home = scratch("unread-shell");
    let mut core = Sessions::open(&home).unwrap();
    let reach = ("life.reach".to_string(), serde_json::json!("on"));
    core.settings.features.extend([reach]);
    // Not a file: no byte of it can be read, and the start of the core marks that too.
    fs::create_dir(home.join("ledger.json")).unwrap();
    Ledger::open(&home).retire_budget_caps(3).unwrap_err();
    let marked = serde_json::json!(crate::store::unread::list(&home));
    let starts = [AgentKind::Shell, AgentKind::Claude].map(|kind| {
        let mut launch = core
            .launch(StartSession::empty(kind, home.to_path_buf()))
            .owner_terminal();
        launch.project = home.to_path_buf();
        launch.cwd = home.to_path_buf();
        core.derive_start_reach(&launch, None).is_ok()
    });
    let named = marked[0]["file"] == "ledger.json";
    assert_eq!((named, starts), (true, [true, false]));
}
