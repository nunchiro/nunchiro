//! ORCH-2 O2-10 R1 regression tests covering U-MF-1 through U-MF-11.
use super::*;
use std::sync::Mutex;

fn short_home(tag: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/ns-o210r1-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn idle_script(home: &Path) -> PathBuf {
    let script = home.join("idle.sh");
    // Write once per test home: truncating idle.sh while a previous start_shell's PTY child is exec'ing it
    // causes that earlier child to read an empty script and exit immediately under CI load.
    if !script.exists() {
        fs::write(
            &script,
            "#!/bin/sh\nstty raw -echo\ni=0; while [ ! -f stop ] && [ $i -lt 2400 ]; do sleep 0.05; i=$((i+1)); done\n",
        )
        .unwrap();
        fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    }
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

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?} failed in {}", dir.display());
}

fn make_git_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    fs::write(dir.join("README.md"), "init\n").unwrap();
    git(dir, &["add", "README.md"]);
    git(dir, &["commit", "-qm", "init"]);
}

fn mk_seat(id: &str, writes: bool, wt: Option<PathBuf>, at: u64) -> crate::ledger::Seat {
    crate::ledger::Seat {
        session: id.into(),
        name: if writes { "Builder" } else { "Reviewer" }.into(),
        role: if writes { "builder" } else { "reviewer" }.into(),
        writes,
        briefed: true,
        worktree: wt,
        at,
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
    }
}

fn empty_task_ask(op: &str, id: &str, proj: &Path) -> crate::ledger::TaskAsk {
    crate::ledger::TaskAsk {
        operation: op.into(),
        id: Some(id.into()),
        text: String::new(),
        accept: vec![],
        project: Some(proj.into()),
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
    }
}

/// U-MF-1: A1 queued via `core_line` must NOT turn `live_seat_facts` into `Held`, so A2 & A3 fire.
#[test]
fn o2_10_u_mf_1_core_line_alert_does_not_self_hold_and_allows_a2_a3() {
    let home = short_home("umf1");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let lead = start_shell(&mut core, &home, &proj, "Lead");
    let seat = start_shell(&mut core, &home, &proj, "Builder");
    core.entries.get_mut(&lead).unwrap().meta.kind = AgentKind::Claude;
    core.entries.get_mut(&seat).unwrap().meta.kind = AgentKind::Claude;

    let ledger = crate::ledger::Ledger::open(&home);
    let _ = ledger.set_rule(&proj, |p| {
        p.coordinator = Some(lead.clone());
        p.auto = true;
        Ok(())
    });
    let (mut task, _) = ledger
        .make(&proj, Some(&lead), "Self-hold check", &[], false, 1)
        .unwrap();
    task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(mk_seat(&seat, true, None, 10));
            Ok(true)
        })
        .unwrap();

    // Mark Builder as working so `core_line` queues into `send_queue` + `core_rows`.
    core.queue.acp_turn(&seat, true).unwrap();
    core.core_line(&seat, "Task quiet A1 alert".into()).unwrap();
    assert!(
        core.entries[&seat]
            .meta
            .send_queue
            .iter()
            .any(|r| r.status == "queued" && core.core_rows.contains(&r.id)),
        "A1 must be queued in core_rows while seat is working"
    );
    // `live_seat_facts` must ignore `core_rows` so the seat is NOT Held!
    let live_f = core.live_seat_facts(&seat);
    assert!(
        live_f.queued.is_none() && live_f.hold_cause().is_none(),
        "core_line alert must NOT self-hold the seat: {live_f:?}"
    );

    // Feed live facts into `liveness::watch`: A1 -> A2 (parent lead) -> A3 (Digest) all fire!
    let m = 60_000u64;
    let lead_f = core.live_seat_facts(&lead);
    let mut facts = BTreeMap::from([
        (
            seat.clone(),
            crate::liveness::live::LiveSeat { last: 1, ..live_f },
        ),
        (
            lead.clone(),
            crate::liveness::live::LiveSeat {
                last: 1,
                ..lead_f.clone()
            },
        ),
    ]);
    let leads = BTreeMap::from([(
        lead.clone(),
        (
            lead.clone(),
            crate::liveness::live::LiveSeat { last: 1, ..lead_f },
        ),
    )]);
    let mut ep = None;
    let mut fired = vec![];
    for min in 0..=90 {
        let now = min * m;
        let item =
            crate::liveness::live::live_item_of(&task, true, "r1", &facts, &leads, None, now);
        let (next_ep, alert) = crate::liveness::watch(&item, ep.as_ref(), now);
        ep = next_ep;
        if let Some(a) = alert {
            fired.push((a.line, a.to));
        }
    }
    assert_eq!(
        fired,
        vec![
            (1, crate::liveness::To::Seat(seat.clone())),
            (2, crate::liveness::To::Seat(lead.clone())),
            (3, crate::liveness::To::Digest),
        ],
        "A1, A2, and A3 must all fire without self-hold"
    );

    // Conversely, a genuine non-core queued row DOES create `Held`!
    let _ = core.send_line("user", &seat, "hello".into()).unwrap();
    let with_user = core.live_seat_facts(&seat);
    assert!(with_user.hold_cause().is_some(), "non-core row must hold");
    let _ = &mut facts;

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-2: Codex account failover (`resume == None`) excludes `plan.old_id` from K4 checkout check
/// while still refusing a *different* concurrent live writer in the same checkout.
#[test]
fn o2_10_u_mf_2_codex_failover_excludes_old_writer_but_blocks_other_concurrent_writer() {
    let home = short_home("umf2");
    let repo = home.join("repo");
    make_git_repo(&repo);
    let mut core = Sessions::open(&home).unwrap();

    let old_id = start_shell(&mut core, &home, &repo, "CodexBuilder");
    core.entries.get_mut(&old_id).unwrap().meta.kind = AgentKind::Codex;
    let key = crate::ledger::checkout_key(&repo).unwrap();
    core.entries.get_mut(&old_id).unwrap().checkout_key = Some(key.clone());

    let ledger = crate::ledger::Ledger::open(&home);
    let (mut task, _) = ledger
        .make(&repo, None, "Codex failover K4", &[], false, 1)
        .unwrap();
    task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            let mut s = mk_seat(&old_id, true, Some(repo.clone()), 10);
            s.kind = Some(AgentKind::Codex);
            t.seats.push(s);
            t.worktrees.push(repo.clone());
            Ok(true)
        })
        .unwrap();

    let mut launch = core.launch(StartSession {
        kind: AgentKind::Codex,
        project: repo.clone(),
        worktree: false,
        label: "CodexBuilder".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    });
    launch.project = repo.clone();
    launch.cwd = repo.clone();
    launch.checkout_key = Some(Ok(key.clone()));

    let all = ledger.list().unwrap();
    launch.worktree_keys = crate::ledger::open_worktree_keys(&all);
    // Without `replacing`, K4 refuses because `old_id` is live in the same checkout.
    assert!(
        core.check_launch_checkout(
            &all,
            &launch,
            Some(&(task.clone(), repo.clone())),
            None,
            None
        )
        .is_err()
    );
    // With `replacing = Some(&old_id)`, Codex failover succeeds!
    assert!(
        core.check_launch_checkout(
            &all,
            &launch,
            Some(&(task.clone(), repo.clone())),
            None,
            Some(&old_id),
        )
        .is_ok()
    );

    // Add a DIFFERENT concurrent live writer in the same checkout -> K4 STILL refuses!
    let other_id = start_shell(&mut core, &home, &repo, "OtherWriter");
    core.entries.get_mut(&other_id).unwrap().meta.kind = AgentKind::Claude;
    core.entries.get_mut(&other_id).unwrap().checkout_key = Some(key);
    assert!(
        core.check_launch_checkout(&all, &launch, Some(&(task, repo)), None, Some(&old_id),)
            .is_err(),
        "a different concurrent writer in the same checkout must still be refused"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-3: Failover restores explicit permissions for both `no_mcp == false` and `no_mcp == true`,
/// recomputes Codex `no_mcp` against the target account, rejects positional prompt replay,
/// and preserves `entry.args` for a 2nd failover.
#[test]
fn o2_10_u_mf_3_failover_preserves_permissions_no_mcp_args_and_rejects_prompt_replay() {
    let home = short_home("umf3");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    // Register target accounts for Claude and Codex (Codex target has an MCP server in config.toml).
    let claude_a = home.join("accounts/claude/ca");
    let claude_b = home.join("accounts/claude/cb");
    let codex_a = home.join("accounts/codex/xa");
    let codex_b = home.join("accounts/codex/xb");
    for d in [&claude_a, &claude_b, &codex_a, &codex_b] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(
        codex_b.join("config.toml"),
        "[mcp_servers.target_srv]\ncommand = \"echo\"\n",
    )
    .unwrap();
    fs::write(
        home.join("accounts.toml"),
        "version = 1\n\
         [[accounts]]\nagent = \"claude\"\nid = \"ca\"\nlabel = \"c-one\"\n\
         [[accounts]]\nagent = \"claude\"\nid = \"cb\"\nlabel = \"c-two\"\n\
         [[accounts]]\nagent = \"codex\"\nid = \"xa\"\nlabel = \"x-one\"\n\
         [[accounts]]\nagent = \"codex\"\nid = \"xb\"\nlabel = \"x-two\"\n",
    )
    .unwrap();

    let mut core = Sessions::open(&home).unwrap();
    let c_id = start_shell(&mut core, &home, &proj, "ClaudeSeat");
    {
        let e = core.entries.get_mut(&c_id).unwrap();
        e.meta.kind = AgentKind::Claude;
        e.meta.account = Some("c-one".into());
        e.meta.config_dir = Some(claude_a.clone());
        e.meta.agent_session_id = Some("11111111-2222-4333-8444-555555555555".into());
        e.meta.ran_mode = Some("accept edits".into());
        e.meta.no_mcp = false;
        e.args = Some(vec!["--add-dir".into(), "/tmp/extra".into()]);
    }
    let meta = core.entries[&c_id].meta.clone();
    let args = core.entries[&c_id].args.clone();
    let caller = crate::grants::Caller {
        id: c_id.clone(),
        project: proj.clone(),
    };
    let (launch, carried) = failover::build_failover_launch_for_test(
        &core,
        false,
        Some(&caller),
        &meta,
        args.as_deref(),
        crate::accounts::Agent::Claude,
        "c-two",
        false,
    )
    .unwrap();
    assert!(
        launch
            .permission
            .windows(2)
            .any(|w| w == ["--permission-mode", "acceptEdits"]),
        "non-no_mcp Claude failover must preserve explicit --permission-mode: {:?}",
        launch.permission
    );
    assert_eq!(carried, vec!["--add-dir", "/tmp/extra"]);

    // Positional prompt in entry.args MUST be rejected (no prompt replay!).
    let prompt_err = failover::build_failover_launch_for_test(
        &core,
        false,
        Some(&caller),
        &meta,
        Some(&["do not replay this prompt".into()]),
        crate::accounts::Agent::Claude,
        "c-two",
        false,
    )
    .err()
    .expect("positional prompt must be rejected");
    assert!(prompt_err.contains("prompt"), "{prompt_err}");

    // Codex `no_mcp == true`: strips stale old account MCP disable and keeps explicit -a/-s.
    let x_id = start_shell(&mut core, &home, &proj, "CodexSeat");
    {
        let e = core.entries.get_mut(&x_id).unwrap();
        e.meta.kind = AgentKind::Codex;
        e.meta.account = Some("x-one".into());
        e.meta.config_dir = Some(codex_a.clone());
        e.meta.no_mcp = true;
        e.permission = vec![
            "-c".into(),
            "mcp_servers.old_srv.enabled=false".into(),
            "-a".into(),
            "on-request".into(),
            "-s".into(),
            "workspace-write".into(),
        ];
        e.args = Some(vec!["--add-dir".into(), "/tmp/extra".into()]);
    }
    let x_meta = core.entries[&x_id].meta.clone();
    let x_args = core.entries[&x_id].args.clone();
    let x_caller = crate::grants::Caller {
        id: x_id.clone(),
        project: proj.clone(),
    };
    let (x_launch, x_carried) = failover::build_failover_launch_for_test(
        &core,
        false,
        Some(&x_caller),
        &x_meta,
        x_args.as_deref(),
        crate::accounts::Agent::Codex,
        "x-two",
        false,
    )
    .unwrap();
    assert!(
        !x_launch.permission.iter().any(|a| a.contains("old_srv")),
        "stale old-account no_mcp flag must be stripped: {:?}",
        x_launch.permission
    );
    assert!(
        x_launch
            .permission
            .windows(2)
            .any(|w| w == ["-a", "on-request"])
            && x_launch
                .permission
                .windows(2)
                .any(|w| w == ["-s", "workspace-write"]),
        "Codex failover must keep explicit -a/-s: {:?}",
        x_launch.permission
    );
    assert_eq!(x_carried, vec!["--add-dir", "/tmp/extra"]);
    // Verify target account `no_mcp_args` disables `target_srv`:
    let target_off = crate::agent_permission::no_mcp_args(AgentKind::Codex, Some(&codex_b));
    assert!(
        target_off
            .iter()
            .any(|a| a == "mcp_servers.target_srv.enabled=false"),
        "{target_off:?}"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-4: `wake_lead_on_pass` fires ONLY in `Mode::Live` (never in `Mode::Shadow`), and `Mode::Live`
/// clears stale legacy `advance.stalled` markers.
#[test]
fn o2_10_u_mf_4_wake_lead_on_pass_only_in_live_and_clears_legacy_stalled() {
    let home = short_home("umf4");
    let repo = home.join("repo");
    make_git_repo(&repo);
    let mut core = Sessions::open(&home).unwrap();
    let lead = start_shell(&mut core, &home, &repo, "Lead");
    let reviewer = start_shell(&mut core, &home, &repo, "Reviewer");
    core.entries.get_mut(&lead).unwrap().meta.kind = AgentKind::Claude;
    core.entries.get_mut(&reviewer).unwrap().meta.kind = AgentKind::Claude;

    let ledger = crate::ledger::Ledger::open(&home);
    let _ = ledger.set_rule(&repo, |p| {
        p.coordinator = Some(lead.clone());
        p.auto = true;
        Ok(())
    });
    let (task1, _) = ledger
        .make(&repo, Some(&lead), "Shadow pass", &[], false, 1)
        .unwrap();
    let (task2, _) = ledger
        .make(&repo, Some(&lead), "Live pass", &[], false, 2)
        .unwrap();
    let revision = crate::ledger::revision(&repo).unwrap();
    for t in [&task1, &task2] {
        ledger
            .change_task_with_wakes(&t.id, |item, _| {
                item.worktrees.push(repo.clone());
                let mut seat = mk_seat(&reviewer, false, Some(repo.clone()), 10);
                seat.verdict = Some(true);
                seat.brief_delivery = Some(crate::ledger::BriefDelivery {
                    revision: Some(revision.clone()),
                    send: Some("sent".into()),
                    acked: true,
                });
                item.seats.push(seat);
                item.advance.stalled.push(crate::ledger::Stalled {
                    session: reviewer.clone(),
                    name: "Reviewer".into(),
                    why: "stale legacy".into(),
                    n: 1,
                    at: 1,
                    told: None,
                    card: false,
                });
                Ok(true)
            })
            .unwrap();
    }
    // Keep Lead working so `core_line` queues deterministically into `send_queue` for inspection.
    core.queue.acp_turn(&lead, true).unwrap();
    // 1. In `Mode::Shadow`, `task pass` MUST NOT call `wake_lead_on_pass`.
    core.settings.features.insert(
        crate::liveness::shadow::FEATURE.into(),
        serde_json::json!("shadow"),
    );
    let registry = Mutex::new(core);
    let rev_caller = crate::grants::Caller {
        id: reviewer.clone(),
        project: repo.clone(),
    };
    let mut pass1 = empty_task_ask("pass", &task1.id, &repo);
    pass1.text = "LGTM".into();
    crate::ledger::serve(
        &registry,
        crate::ledger::By::Caller(Some(&rev_caller)),
        pass1,
    )
    .unwrap();
    {
        let s = registry.lock().unwrap();
        assert!(
            s.entries[&lead].meta.send_queue.is_empty(),
            "shadow mode must NOT double-fire wake_lead_on_pass: {:?}",
            s.entries[&lead].meta.send_queue
        );
    }

    // 2. Switch to `Mode::Live` -> `task pass` sends `Team:` wake to lead!
    registry.lock().unwrap().settings.features.insert(
        crate::liveness::shadow::FEATURE.into(),
        serde_json::json!("live"),
    );
    let mut pass2 = empty_task_ask("pass", &task2.id, &repo);
    pass2.text = "LGTM live".into();
    crate::ledger::serve(
        &registry,
        crate::ledger::By::Caller(Some(&rev_caller)),
        pass2,
    )
    .unwrap();
    {
        let s = registry.lock().unwrap();
        assert!(
            s.entries[&lead].meta.send_queue.iter().any(
                |r| r.content.starts_with("Team: task ") && r.content.contains("passed review")
            ),
            "live mode must wake lead on pass: {:?}",
            s.entries[&lead].meta.send_queue
        );
    }

    // 3. `liveness::live::pass_in_mode` clears stale legacy `advance.stalled`.
    crate::liveness::live::pass_in_mode(
        &registry,
        &home,
        crate::liveness::shadow::Mode::Live,
        10_000,
    );
    let after = ledger.list().unwrap();
    assert!(
        after.iter().all(|t| t.advance.stalled.is_empty()),
        "Mode::Live must clear legacy advance.stalled"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-5 & U-MF-6: Caller isolation (unseated owner tab, cross-lead task, coordinator) +
/// outside `Scope::Full` token refusal + empty `""` account escalation refusal.
#[test]
fn o2_10_u_mf_5_and_6_caller_isolation_token_refusal_and_empty_account_denied() {
    let home = short_home("umf56");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();

    // Create two lead bots in the same project.
    let team = crate::team::Team::open(&home);
    let lead_a_bot = team
        .make(
            crate::team::Teammate {
                id: String::new(),
                name: "LeadA".into(),
                job: "Lead".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
            None,
            None,
        )
        .unwrap();
    let lead_b_bot = team
        .make(
            crate::team::Teammate {
                id: String::new(),
                name: "LeadB".into(),
                job: "Lead".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
            None,
            None,
        )
        .unwrap();

    let owner_tab = start_shell(&mut core, &home, &proj, "OwnerTab");
    let lead_a = start_shell(&mut core, &home, &proj, "LeadA");
    let lead_b = start_shell(&mut core, &home, &proj, "LeadB");
    let coord = start_shell(&mut core, &home, &proj, "Coordinator");
    let worker_a = start_shell(&mut core, &home, &proj, "WorkerA");
    for id in [&owner_tab, &lead_a, &lead_b, &coord, &worker_a] {
        let e = core.entries.get_mut(id).unwrap();
        e.meta.kind = AgentKind::Claude;
        e.meta.account = Some("official".into());
        e.meta.agent_session_id = Some("11111111-2222-4333-8444-555555555555".into());
    }
    let lead_a_id = lead_a_bot.teammate().unwrap().id.clone();
    let lead_b_id = lead_b_bot.teammate().unwrap().id.clone();
    core.entries.get_mut(&owner_tab).unwrap().meta.account = None;
    core.entries.get_mut(&lead_a).unwrap().meta.teammate = Some(lead_a_id.clone());
    core.entries.get_mut(&lead_b).unwrap().meta.teammate = Some(lead_b_id);

    let ledger = crate::ledger::Ledger::open(&home);
    let _ = ledger.set_rule(&proj, |p| {
        p.coordinator = Some(coord.clone());
        Ok(())
    });
    let (task_a, _) = ledger
        .make(&proj, Some(&lead_a_id), "LeadA task", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task_a.id, |t, _| {
            t.seats.push(mk_seat(&worker_a, true, None, 10));
            Ok(true)
        })
        .unwrap();

    // U-MF-6: Outside `Scope::Full` token is refused by `check_token` and `request_target` returns `Some(id)`.
    let (created, _secret) =
        crate::tokens::create(&home, crate::tokens::Scope::Full, None, None).unwrap();
    let tok_caller = crate::grants::Caller {
        id: format!("{}{}", crate::tokens::CALLER, created.id),
        project: proj.clone(),
    };
    let req = Request::Session(crate::api::SessionReq::AgentFailover {
        id: worker_a.clone(),
        account: Some(String::new()),
        model: None,
    });
    assert_eq!(crate::grants::request_target(&req), Some(worker_a.as_str()));
    assert!(
        core.check_token(&tok_caller, &req).is_err(),
        "Scope::Full token must be refused AgentFailover"
    );

    let registry = Mutex::new(core);
    let lead_a_caller = crate::grants::Caller {
        id: lead_a.clone(),
        project: proj.clone(),
    };
    let lead_b_caller = crate::grants::Caller {
        id: lead_b.clone(),
        project: proj.clone(),
    };

    // U-MF-5 (1): Lead bot attempting failover on unseated personal owner tab -> REFUSED.
    let err_owner = failover::serve(
        &registry,
        Some(&lead_a_caller),
        &owner_tab,
        Some("official".into()),
        None,
    )
    .unwrap_err();
    assert_eq!(err_owner, "outside session grants");

    // U-MF-5 (2): Lead B attempting failover on Lead A's task seat -> REFUSED.
    let err_lead_b = failover::serve(
        &registry,
        Some(&lead_b_caller),
        &worker_a,
        Some("official".into()),
        None,
    )
    .unwrap_err();
    assert_eq!(err_lead_b, "outside session grants");

    // U-MF-5 (3): Non-self failover of place coordinator -> REFUSED.
    let err_coord = failover::serve(
        &registry,
        Some(&lead_a_caller),
        &coord,
        Some("official".into()),
        None,
    )
    .unwrap_err();
    assert_eq!(err_coord, "outside session grants");

    // U-MF-6 (2): Outside token caller directly invoking failover::serve -> REFUSED.
    let err_tok = failover::serve(
        &registry,
        Some(&tok_caller),
        &worker_a,
        Some(String::new()),
        None,
    )
    .unwrap_err();
    assert_eq!(err_tok, "operation not granted");

    // U-MF-6 (3): Named-account session requesting `--account ""` ("Your own") -> REFUSED!
    let worker_caller = crate::grants::Caller {
        id: worker_a.clone(),
        project: proj.clone(),
    };
    let err_empty = failover::serve(
        &registry,
        Some(&worker_caller),
        &worker_a,
        Some(String::new()),
        None,
    )
    .unwrap_err();
    assert!(
        err_empty.starts_with("failover_account_denied:"),
        "{err_empty}"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-7: `stop_prior_seat` fails closed on a live unattached `entry.stale` holder (K8/K4).
#[test]
fn o2_10_u_mf_7_stop_prior_seat_fails_closed_on_live_stale_holder() {
    let home = short_home("umf7");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let sid = start_shell(&mut core, &home, &proj, "StaleSeat");

    // Spawn a real live child process in its own session/group so `running_since` + `group_live` report live.
    use std::os::unix::process::CommandExt;
    let mut child = unsafe {
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .pre_exec(|| {
                libc::setsid();
                Ok(())
            })
            .spawn()
            .unwrap()
    };
    let pid = child.id();
    let started = crate::peer::started(pid).ok();

    // Replace the session's PTY with an unattached `Stale` pointing to a non-answering socket.
    {
        let e = core.entries.get_mut(&sid).unwrap();
        if let Some(mut pty) = e.pty.take() {
            let _ = pty.stop();
        }
        e.meta.state = SessionState::Running;
        e.meta.pid = Some(pid);
        e.stale = Some(super::Stale {
            record: crate::holder::Record {
                protocol: 1,
                pid: u32::MAX,
                started: 0,
                socket: home.join("no-such-holder.sock"),
            },
            pid,
            started,
            run_start: 0,
            retry: std::time::Instant::now(),
            busy: 0,
        });
    }

    let err = failover::stop_prior_seat_for_test(&mut core, &sid, false).unwrap_err();
    assert!(
        err.contains("still runs"),
        "must fail closed when unattached stale holder is still alive: {err}"
    );
    assert_eq!(core.entries[&sid].meta.state, SessionState::Running);
    assert!(core.entries[&sid].stale.is_some());

    // Clean up child process.
    let _ = child.kill();
    let _ = child.wait();
    core.entries.get_mut(&sid).unwrap().stale = None;
    core.entries.get_mut(&sid).unwrap().meta.state = SessionState::Exited;
    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-8: `--resume` enforces `orch.depth` + `breaker_open`, read-only review seats cannot spawn children,
/// and a depth-3 writer CAN still request `task review <id>`.
#[test]
fn o2_10_u_mf_8_resume_enforces_depth_and_breaker_and_depth_3_writer_may_review() {
    let home = short_home("umf8");
    let repo = home.join("repo");
    make_git_repo(&repo);
    let mut core = Sessions::open(&home).unwrap();

    let root = start_shell(&mut core, &home, &repo, "root");
    let d1 = start_shell(&mut core, &home, &repo, "d1");
    let d2 = start_shell(&mut core, &home, &repo, "d2");
    let d3 = start_shell(&mut core, &home, &repo, "d3");
    let rev_seat = start_shell(&mut core, &home, &repo, "Reviewer");
    core.entries.get_mut(&d1).unwrap().meta.parent = Some(root.clone());
    core.entries.get_mut(&d2).unwrap().meta.parent = Some(d1.clone());
    core.entries.get_mut(&d3).unwrap().meta.parent = Some(d2.clone());
    core.entries.get_mut(&rev_seat).unwrap().meta.parent = Some(root.clone());
    core.grants.read_only.insert(rev_seat.clone());
    core.entries.get_mut(&rev_seat).unwrap().read_only = true;
    core.entries.get_mut(&rev_seat).unwrap().meta.read_only = true;

    // 1. Depth-3 caller passing `--resume <uuid>` is REFUSED by `launch_as`!
    let d3_caller = crate::grants::Caller {
        id: d3.clone(),
        project: repo.clone(),
    };
    let resume_err = core
        .launch_as(
            Some(&d3_caller),
            StartSession {
                account: None,
                kind: AgentKind::Claude,
                project: repo.clone(),
                worktree: false,
                label: "resumed".into(),
                args: vec![],
                model: None,
                effort: None,
                resume: Some("11111111-2222-4333-8444-555555555555".into()),
                permission_mode: None,
            },
            false,
        )
        .err()
        .expect("depth-3 resume must be refused");
    assert!(resume_err.starts_with("depth_limit:"), "{resume_err}");

    // 2. Depth-3 writer calling `launch_as_review` (as `task review` does) SUCCEEDS!
    assert!(
        core.launch_as_review(
            Some(&d3_caller),
            StartSession {
                account: None,
                kind: AgentKind::Claude,
                project: repo.clone(),
                worktree: false,
                label: "Reviewer".into(),
                args: vec![READ_ONLY_ARG.into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
            false,
        )
        .is_ok(),
        "depth-3 writer must be allowed to launch_as_review"
    );

    // 3. Core-briefed read-only review seat CANNOT spawn child agents even though parent is root (depth 0)!
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger
        .make(&repo, Some(&root), "Depth & breaker", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.worktrees.push(repo.clone());
            let mut r = mk_seat(&rev_seat, false, Some(repo.clone()), 10);
            r.briefed_by = Some(crate::ledger::BriefBy::Core);
            t.seats.push(r);
            t.watch.breaker_open = true;
            t.watch.breaker = 3;
            Ok(true)
        })
        .unwrap();
    let rev_err = core.check_depth(&rev_seat).unwrap_err();
    assert!(rev_err.starts_with("depth_limit:"), "{rev_err}");

    // 4. Depth-0 caller attempting `--resume` into a breaker-open task worktree -> REFUSED!
    let root_caller = crate::grants::Caller {
        id: root.clone(),
        project: repo.clone(),
    };
    let mut resume_launch = core.launch(StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: repo.clone(),
        worktree: false,
        label: "resumed".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("11111111-2222-4333-8444-555555555555".into()),
        permission_mode: None,
    });
    resume_launch.project = repo.clone();
    resume_launch.cwd = repo.clone();
    let brk_err = core
        .start_granted(&root_caller, &resume_launch, false)
        .unwrap_err();
    assert!(brk_err.starts_with("start_breaker_open:"), "{brk_err}");

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-9: Breaker gates (`assign`/`attach`/`staff`), card sync (`task resume` clears ask+card;
/// answering `breaker-*` card resets breaker), and unseated fast crash not prematurely marked seen.
#[test]
fn o2_10_u_mf_9_breaker_gates_card_sync_and_unseated_crash_retry() {
    let home = short_home("umf9");
    let repo = home.join("repo");
    make_git_repo(&repo);
    let mut core = Sessions::open(&home).unwrap();
    let lead = start_shell(&mut core, &home, &repo, "Lead");
    let worker = start_shell(&mut core, &home, &repo, "Worker");
    let fast_crash = start_shell(&mut core, &home, &repo, "FastCrash");

    let ledger = crate::ledger::Ledger::open(&home);
    let _ = ledger.set_rule(&repo, |p| {
        p.coordinator = Some(lead.clone());
        Ok(())
    });
    let (task, _) = ledger
        .make(&repo, Some(&lead), "Breaker sync", &[], false, 1)
        .unwrap();

    // Fast startup crash BEFORE seat is assigned to a task must NOT permanently mark `breaker_crash_seen`!
    core.entries.get_mut(&fast_crash).unwrap().meta.state = SessionState::Failed;
    core.sync_breaker();
    assert!(
        !core.breaker.crash_seen.contains(&fast_crash),
        "unseated crash must not be permanently dropped from breaker_crash_seen"
    );
    // Once seated, next `sync_breaker` counts it!
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(mk_seat(&fast_crash, true, None, 10));
            Ok(true)
        })
        .unwrap();
    core.sync_breaker();
    assert!(core.breaker.crash_seen.contains(&fast_crash));
    assert_eq!(ledger.list().unwrap()[0].watch.breaker, 1);

    // Open breaker and raise breaker-* ask + queue card.
    for _ in 0..2 {
        let _ = ledger
            .record_breaker_failure(&task.id, &fast_crash, None)
            .unwrap();
    }
    let ask =
        crate::ledger::Ask::new("breaker-test-1", "Breaker open", vec![], "core", 100).unwrap();
    let updated = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_ask(ask.clone())?;
            Ok(true)
        })
        .unwrap();
    core.ask_item("core", &updated, updated.ask.as_ref().unwrap())
        .unwrap();
    assert!(!core.queue.owner_items().is_empty());

    let registry = Mutex::new(core);
    let lead_caller = crate::grants::Caller {
        id: lead.clone(),
        project: repo.clone(),
    };
    // Non-owner assign, attach, and staff are all refused while breaker_open == true.
    let mut assign = empty_task_ask("assign", &task.id, &repo);
    assign.session = Some(worker.clone());
    assert!(
        crate::ledger::serve(
            &registry,
            crate::ledger::By::Caller(Some(&lead_caller)),
            assign
        )
        .unwrap_err()
        .starts_with("start_breaker_open:")
    );
    let mut attach = empty_task_ask("attach", &task.id, &repo);
    attach.path = Some(repo.clone());
    assert!(
        crate::ledger::serve(
            &registry,
            crate::ledger::By::Caller(Some(&lead_caller)),
            attach
        )
        .unwrap_err()
        .starts_with("start_breaker_open:")
    );
    let mut staff = empty_task_ask("staff", &task.id, &repo);
    staff.text = "Builder".into();
    assert!(
        crate::ledger::serve(
            &registry,
            crate::ledger::By::Caller(Some(&lead_caller)),
            staff
        )
        .unwrap_err()
        .starts_with("start_breaker_open:")
    );

    // Answering the `breaker-*` ask card resets the breaker!
    let mut ans = empty_task_ask("answer", &task.id, &repo);
    ans.text = "try again".into();
    ans.item = Some(Box::new(crate::ledger::ItemParams {
        ask_id: Some("breaker-test-1".into()),
        ..Default::default()
    }));
    crate::ledger::item_ops::serve_item_op(&registry, crate::ledger::By::Caller(None), ans)
        .unwrap();
    let after_ans = ledger.list().unwrap().remove(0);
    assert!(!after_ans.watch.breaker_open);
    assert!(after_ans.ask.is_none());
    assert!(registry.lock().unwrap().queue.owner_items().is_empty());

    // Re-open breaker + card, then verify owner `task resume` clears BOTH `task.ask` AND queue card!
    for _ in 0..3 {
        let _ = ledger
            .record_breaker_failure(&task.id, &fast_crash, None)
            .unwrap();
    }
    let ask2 =
        crate::ledger::Ask::new("breaker-test-2", "Breaker open 2", vec![], "core", 200).unwrap();
    let upd2 = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_ask(ask2.clone())?;
            Ok(true)
        })
        .unwrap();
    registry
        .lock()
        .unwrap()
        .ask_item("core", &upd2, upd2.ask.as_ref().unwrap())
        .unwrap();
    let resume = empty_task_ask("resume", &task.id, &repo);
    crate::ledger::item_ops::serve_item_op(&registry, crate::ledger::By::Caller(None), resume)
        .unwrap();
    let after_resume = ledger.list().unwrap().remove(0);
    assert!(!after_resume.watch.breaker_open);
    assert!(
        after_resume.ask.is_none(),
        "task resume must clear breaker-* ask"
    );
    assert!(
        registry.lock().unwrap().queue.owner_items().is_empty(),
        "task resume must retire breaker queue card"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-10 (updated for Phase 3, O2-11): Fresh default place (`profile: None`) defaults to `interactive`
/// (`live_rules` empty) in `Mode::Live`, while explicit `classic` drives the `classic` bundle;
/// `CloseSeat` keeps resting `Builder` alive on open task; `Mode::Off` skips policy pass.
#[test]
fn o2_10_u_mf_10_phase2_classic_default_keeps_open_builder_and_honors_mode_off() {
    let default_place = crate::ledger::Place::default();
    assert_eq!(default_place.profile, None);
    assert_eq!(default_place.seats, "auto");
    assert!(default_place.auto);
    assert_eq!(default_place.way, "auto");
    assert!(
        crate::policy::live_rules(&default_place).is_empty(),
        "fresh Phase 3 default place must default to interactive in Mode::Live"
    );
    let classic_place = crate::ledger::Place {
        profile: Some("classic".into()),
        ..default_place
    };
    assert_eq!(
        crate::policy::live_rules(&classic_place),
        crate::policy::bundle(crate::policy::Profile::Classic),
        "explicit classic place must still drive classic in Mode::Live"
    );

    // CloseSeat closes resting Reviewer (`writer_open: false`) but keeps resting Builder on open task (`writer_open: true`).
    let reviewer_now = crate::policy::SeatNow {
        resting: true,
        writer_open: false,
        ..Default::default()
    };
    let builder_now = crate::policy::SeatNow {
        resting: true,
        writer_open: true,
        ..Default::default()
    };
    assert!(crate::policy::closable(&reviewer_now));
    assert!(!crate::policy::closable(&builder_now));

    // `Mode::Off` skips `policy::run::pass_in_mode` without recording any policy tally!
    let home = short_home("umf10");
    let repo = home.join("repo");
    make_git_repo(&repo);
    let core = Sessions::open(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger
        .make(&repo, None, "Off check", &[], false, 1)
        .unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_signal(crate::ledger::Signal::new(
                "w1",
                crate::ledger::SignalOutcome::Done,
                None,
                "done",
                10,
            ));
            Ok(true)
        })
        .unwrap();
    let registry = Mutex::new(core);
    crate::policy::run::pass_in_mode(&registry, &home, crate::liveness::shadow::Mode::Off, 20);
    let after = ledger.list().unwrap().remove(0);
    assert!(
        after.policy.is_empty(),
        "Mode::Off must skip policy::run::pass_in_mode"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// U-MF-11: 3-account `Place.failover` advances cyclically `0 -> 1 -> 2` without ping-pong,
/// and `QuotaHeld` actually delivers ONE wake line to the parent via `wake_parents`.
#[test]
fn o2_10_u_mf_11_three_account_cycling_and_real_quota_held_single_wake() {
    let home = short_home("umf11");
    for id in ["a1", "a2", "a3"] {
        fs::create_dir_all(home.join(format!("accounts/claude/{id}"))).unwrap();
    }
    fs::write(
        home.join("accounts.toml"),
        "version = 1\n\
         [[accounts]]\nagent = \"claude\"\nid = \"a1\"\nlabel = \"official\"\n\
         [[accounts]]\nagent = \"claude\"\nid = \"a2\"\nlabel = \"second\"\n\
         [[accounts]]\nagent = \"claude\"\nid = \"a3\"\nlabel = \"third\"\n",
    )
    .unwrap();
    let list = vec!["official".into(), "second".into(), "third".into()];
    // Cyclic progression: official -> second -> third (never ping-pongs back to official!).
    assert_eq!(
        failover::next_failover_account(
            &home,
            crate::accounts::Agent::Claude,
            Some("official"),
            &list,
            &[]
        ),
        Some("second".into())
    );
    assert_eq!(
        failover::next_failover_account(
            &home,
            crate::accounts::Agent::Claude,
            Some("second"),
            &list,
            &[]
        ),
        Some("third".into())
    );
    // With lineage tried = ["official", "second", "third"] -> exhausted (`None`).
    assert_eq!(
        failover::next_failover_account(
            &home,
            crate::accounts::Agent::Claude,
            Some("third"),
            &list,
            &list
        ),
        None
    );

    // Real `QuotaHeld` wake via `wake_parents`: parent receives ONE wake line, never duplicated!
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let parent = start_shell(&mut core, &home, &proj, "Lead");
    let child = start_shell(&mut core, &home, &proj, "Builder");
    core.entries.get_mut(&parent).unwrap().meta.kind = AgentKind::Claude;
    core.entries.get_mut(&child).unwrap().meta.kind = AgentKind::Claude;
    core.grants.parents.insert(child.clone(), parent.clone());
    // Keep parent working so wake line queues into `send_queue` deterministically.
    core.queue.acp_turn(&parent, true).unwrap();
    // Trigger live quota limit on child via `usage::observe_limit`.
    let now_s = queue::now_ms() as i64 / 1000;
    let limit_line = future_utc_claude_limit_line(now_s);
    crate::usage::observe_limit(
        &home,
        &child,
        AgentKind::Claude,
        None,
        &limit_line,
        now_s,
        &|_| 0,
    );
    assert!(
        core.quota_until(&child).is_some(),
        "child must have active quota limit"
    );
    core.wake_parents();
    core.wake_parents();
    let quota_rows: Vec<_> = core.entries[&parent]
        .meta
        .send_queue
        .iter()
        .filter(|r| r.content.contains("quota held"))
        .collect();
    assert_eq!(
        quota_rows.len(),
        1,
        "QuotaHeld must deliver exactly ONE wake to parent: {quota_rows:?}"
    );

    let _ = fs::write(home.join("stop"), "");
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

/// Format a guaranteed-future Claude UTC reset line two hours ahead of `now_s`
/// (`12am`, `1am`, ..., `11pm (UTC)`), so `usage::observe_limit(..., now_s, &|_| 0)`
/// always resolves `until > now_s` regardless of which UTC hour the test runs in.
fn future_utc_claude_limit_line(now_s: i64) -> String {
    let hour = (now_s.div_euclid(3600).rem_euclid(24) + 2) % 24;
    let (hour12, suffix) = match hour {
        0 => (12, "am"),
        1..=11 => (hour, "am"),
        12 => (12, "pm"),
        _ => (hour - 12, "pm"),
    };
    format!("You've hit your 5-hour limit \u{b7} resets {hour12}{suffix} (UTC)")
}

#[test]
fn o2_10_quota_limit_helper_is_future_across_all_24_utc_hours() {
    let home = short_home("utc-24h");
    let core = Sessions::open(&home).unwrap();
    let day_start = crate::usage::days_from_civil(2026, 12, 12) * 86_400;

    // Prove why hardcoded "resets 11pm (UTC)" flaked during 23:00..23:59 UTC:
    // at 23:30 UTC, 11pm UTC is 30 minutes in the past (within the 1h rollover grace), so
    // `observe_limit` rejects it and `session_limit` / `quota_until` returns `None`.
    let ts_2330 = day_start + 23 * 3600 + 30 * 60;
    crate::usage::observe_limit(
        &home,
        "stale-2330",
        AgentKind::Claude,
        None,
        "You've hit your 5-hour limit \u{b7} resets 11pm (UTC)",
        ts_2330,
        &|_| 0,
    );
    assert!(
        core.session_limit("stale-2330", true, ts_2330).is_none(),
        "hardcoded 11pm (UTC) must parse into the past at 23:30 UTC"
    );

    // With the helper, every UTC hour 0..=23 (across start, middle, and end of the hour)
    // yields an active quota limit strictly ahead of `now_s`.
    for hour in 0..24 {
        for minute in [0, 30, 59] {
            let now_s = day_start + hour * 3600 + minute * 60;
            let sid = format!("utc-{hour:02}-{minute:02}");
            let line = future_utc_claude_limit_line(now_s);
            crate::usage::observe_limit(&home, &sid, AgentKind::Claude, None, &line, now_s, &|_| 0);
            let limit = core.session_limit(&sid, true, now_s);
            assert!(
                matches!(limit, Some(ref l) if l.until > now_s),
                "expected active future quota limit at {hour:02}:{minute:02} UTC for `{line}`, got {limit:?}"
            );
        }
    }

    let _ = fs::remove_dir_all(&home);
}
