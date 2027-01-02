use super::item_ops_tests::{scratch, start_shell, task_req};
use super::*;
use crate::api::{AgentKind, PermissionChoice, Reply, Request, SessionState};
use crate::grants::Caller;
use crate::process::command;
use crate::sessions::Sessions;
use std::path::Path;
use std::sync::{Arc, Barrier, Mutex};

fn caller(id: &str, proj: &Path) -> Caller {
    Caller {
        id: id.into(),
        project: proj.into(),
    }
}

fn req_next(proj: &Path, key: &str) -> Request {
    task_req(
        "next",
        None,
        "",
        proj,
        Some(ItemParams {
            request_id: Some(key.into()),
            ..Default::default()
        }),
    )
}

fn make_builder(
    reg: &Mutex<Sessions>,
    home: &Path,
    proj: &Path,
    cwd: &Path,
    label: &str,
) -> String {
    let mut s = reg.lock().unwrap();
    let agent = crate::accounts::Agent::Claude;
    let first = !home.join("accounts.toml").exists();
    if first {
        crate::sessions::launch_plan::tests::verified(home, proj, agent);
    }
    let (dir, _) = crate::accounts::folder_by_label(home, agent, "plan").unwrap();
    let pool = format!("claude:{}", dir.file_name().unwrap().to_str().unwrap());
    s.test_set_feature("accounts.auto", serde_json::json!([pool]));
    let now = (crate::queue::now_ms() / 1000) as i64;
    let limits = serde_json::json!({"seven_day":{"used_percentage":1.0,"resets_at": now+3600}});
    if first {
        assert!(crate::usage::observe_status(home, Some(&dir), &limits, now));
    }
    let config = dir.join(".claude.json");
    let mut trust: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
    trust["projects"][cwd.to_str().unwrap()] = serde_json::json!({"hasTrustDialogAccepted":true});
    std::fs::write(config, trust.to_string()).unwrap();
    let id = start_shell(&mut s, home, proj, label);
    s.test_edit_entry(&id, |m, ro, ended| {
        m.kind = AgentKind::Claude;
        m.cwd = cwd.into();
        m.project = proj.into();
        m.start_mode = Some(PermissionChoice::Auto);
        m.account = Some("plan".into());
        m.config_dir = Some(dir);
        m.model = Some("sonnet".into());
        *ro = false;
        *ended = false;
    });
    crate::sessions::seats::test_set_mode(&mut s, &id, Some(PermissionChoice::Auto));
    id
}

fn test_take(
    reg: &Mutex<Sessions>,
    ledger: &Ledger,
    home: &Path,
    id: &str,
    facts: &NextFacts,
    probes: &next::NextProbes,
) -> Result<next::TakeOutcome, String> {
    let rows = staff::rows_for_staffing(reg, false)?;
    let sessions = reg.lock().unwrap();
    next::take_next(
        ledger,
        home,
        next::Builder {
            id,
            facts,
            probes,
            host: &*sessions,
            rows: &rows,
        },
        1,
    )
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = command("git").args(args).current_dir(dir).output().unwrap();
    assert!(
        out.status.success(),
        "{:?}: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn fixture(name: &str) -> (PathBuf, PathBuf, Mutex<Sessions>, Ledger) {
    let home = scratch(name);
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_git_repo(&proj);
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let ledger = Ledger::open(&home);
    (home, proj, reg, ledger)
}

fn take(reg: &Mutex<Sessions>, proj: &Path, id: &str, seq: &str) -> crate::api::Response {
    dispatch(reg, Some(&caller(id, proj)), req_next(proj, seq))
}

fn release(reg: &Mutex<Sessions>, proj: &Path, by: Option<&str>, task: &Task) {
    let from = by.map(|id| caller(id, proj));
    dispatch(
        reg,
        from.as_ref(),
        task_req("release", Some(&task.id), "", proj, None),
    )
    .unwrap();
}

fn row(ledger: &Ledger, task: &Task) -> Task {
    ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap()
}

fn close_task(ledger: &Ledger, task: &Task, open_work: bool) {
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.closed = Some(Closed {
                at: 10,
                how: "done".into(),
                open_work,
            });
            Ok(true)
        })
        .unwrap();
}

fn make_git_repo(dir: &Path) {
    let run = |args: &[&str]| git(dir, args);
    run(&["init", "-b", "main"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    std::fs::write(dir.join("a.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "init"]);
}

fn reply_text(resp: crate::api::Response) -> String {
    match resp.unwrap() {
        Reply::Text { text } => text,
        other => panic!("expected Reply::Text, got {other:?}"),
    }
}

#[test]
fn only_current_lead_below_depth_two_or_owner_can_release_and_hold() {
    let (home, proj, reg, ledger) = fixture("release");
    let worker = |name| make_builder(&reg, &home, &proj, &proj, name);
    let (root, mid, deep) = (worker("root"), worker("mid"), worker("deep"));
    let (t, _) = ledger.make(&proj, None, "Work", &[], false, 1).unwrap();
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&mid, |m, _, _| m.parent = Some(root.clone()));
        s.test_edit_entry(&deep, |m, _, _| m.parent = Some(mid.clone()));
    }
    let change_lead = |id: &str| {
        ledger
            .set_rule(&proj, |p| {
                p.coordinator = Some(id.into());
                Ok(())
            })
            .unwrap()
    };
    change_lead(&root);
    release(&reg, &proj, Some(&root), &t);
    reg.lock().unwrap().test_mark_remote(&root, true);
    let req = task_req("release", Some(&t.id), "", &proj, None);
    assert!(dispatch(&reg, Some(&caller(&root, &proj)), req).is_err());
    reg.lock().unwrap().test_mark_remote(&root, false);
    change_lead(&deep);
    for id in [&root, &mid, &deep] {
        for op in ["release", "unrelease"] {
            let req = task_req(op, Some(&t.id), "", &proj, None);
            assert!(dispatch(&reg, Some(&caller(id, &proj)), req).is_err());
        }
    }
    change_lead(&mid);
    release(&reg, &proj, Some(&mid), &t);
    dispatch(
        &reg,
        None,
        task_req("unrelease", Some(&t.id), "", &proj, None),
    )
    .unwrap();
    assert!(row(&ledger, &t).ready.is_none());
}

#[test]
fn release_refuses_not_now_owner_custody_breaker_and_damaged_road() {
    let home = scratch("next-rel-guards");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let ledger = Ledger::open(&home);
    let (t_own, _) = ledger.make(&proj, None, "Owner", &[], false, 1).unwrap();
    let (t_brk, _) = ledger.make(&proj, None, "Breaker", &[], false, 2).unwrap();
    let (t_def, _) = ledger.make(&proj, None, "Deferred", &[], false, 3).unwrap();
    let (t_ok, _) = ledger.make(&proj, None, "Ok", &[], false, 4).unwrap();
    ledger
        .change_task_with_wakes(&t_own.id, |t, _| {
            t.custody.holder = CustodyHolder::Owner;
            Ok(true)
        })
        .unwrap();
    ledger
        .change_task_with_wakes(&t_brk.id, |t, _| {
            t.watch.breaker_open = true;
            Ok(true)
        })
        .unwrap();
    road::operate(&home, &proj, &proj, &["link", &t_def.id]).unwrap();
    road::operate(&home, &proj, &proj, &["defer", &t_def.id, "later"]).unwrap();
    let refused = |t: &Task| {
        let req = task_req("release", Some(&t.id), "", &proj, None);
        assert!(dispatch(&reg, None, req).is_err());
    };
    for t in [&t_own, &t_brk, &t_def] {
        refused(t);
    }
    let file = format!("{}.json.v1.bad.aside", road::test_stem(&home, &proj));
    std::fs::write(home.join("roads").join(file), "{}").unwrap();
    refused(&t_ok);
}

#[test]
fn older_ledger_without_ready_reads_as_unreleased_and_survives_restart() {
    let home = scratch("next-compat");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let raw = serde_json::json!({
        "version": 1, "next": 2,
        "tasks": [{ "id": "t1", "place": proj, "title": "Legacy", "created": 1, "updated": 1 }]
    });
    std::fs::write(home.join("ledger.json"), serde_json::to_vec(&raw).unwrap()).unwrap();
    let tasks = Ledger::open(&home).list().unwrap();
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0].ready.is_none());
    make_git_repo(&proj);
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&b1, |m, _, _| m.start_mode = Some(PermissionChoice::Ask));
        crate::sessions::seats::test_set_mode(&mut s, &b1, Some(PermissionChoice::Ask));
    }
    assert_eq!(reply_text(take(&reg, &proj, &b1, "1")), "no ready task");
}

#[test]
fn unreleased_task_never_taken_and_two_racing_builders_never_take_same_task() {
    let home = scratch("next-race");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    make_git_repo(&proj);
    let wt1 = home.join("wt1");
    let wt2 = home.join("wt2");
    git(
        &proj,
        &["worktree", "add", "-b", "b1", wt1.to_str().unwrap()],
    );
    git(
        &proj,
        &["worktree", "add", "-b", "b2", wt2.to_str().unwrap()],
    );
    let (wt1, wt2) = (
        std::fs::canonicalize(wt1).unwrap(),
        std::fs::canonicalize(wt2).unwrap(),
    );
    let reg = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let b1 = make_builder(&reg, &home, &proj, &wt1, "b1");
    let b2 = make_builder(&reg, &home, &proj, &wt2, "b2");
    let ledger = Ledger::open(&home);
    let (_t1, _) = ledger
        .make(&proj, None, "Unreleased", &[], false, 1)
        .unwrap();
    let (t2, _) = ledger.make(&proj, None, "Released", &[], false, 2).unwrap();
    release(&reg, &proj, None, &t2);
    let bar = Arc::new(Barrier::new(2));
    let spawn = |bid: String, key: &'static str| {
        let (r, p, b) = (Arc::clone(&reg), proj.clone(), Arc::clone(&bar));
        std::thread::spawn(move || {
            b.wait();
            dispatch(&r, Some(&caller(&bid, &p)), req_next(&p, key))
        })
    };
    let (first, second) = (spawn(b1, "1"), spawn(b2, "1"));
    let r1 = reply_text(first.join().unwrap());
    let r2 = reply_text(second.join().unwrap());
    let took: Vec<_> = [&r1, &r2]
        .into_iter()
        .filter(|t| t.starts_with("Took "))
        .collect();
    let none: Vec<_> = [&r1, &r2]
        .into_iter()
        .filter(|t| t.as_str() == "no ready task")
        .collect();
    assert_eq!((took.len(), none.len()), (1, 1));
    let taken = Ledger::open(&home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == t2.id)
        .unwrap();
    assert!(taken.ready.is_none());
    assert_eq!(taken.seats.len(), 1);
}

#[test]
fn ready_worktree_follows_locate_and_must_exist() {
    let (home, proj, reg, ledger) = fixture("next-locate");
    let (task, _) = ledger.make(&proj, None, "Move", &[], false, 1).unwrap();
    let role = next::probe_role_off_lock(&home, "Builder").unwrap();
    let wt = proj.join("wt");
    next::set_ready(
        &ledger,
        &home,
        &proj,
        "user",
        None,
        &task.id,
        Some(&role),
        Some(&wt),
        1,
    )
    .unwrap();
    assert_eq!(card(&reg, &task)["ready_now"], false);
    let moved = home.join("moved");
    std::fs::create_dir_all(moved.join("wt")).unwrap();
    ledger.locate(&proj, &moved).unwrap();
    let ready = row(&ledger, &task).ready.unwrap();
    assert_eq!(ready.worktree, Some(moved.join("wt")));
    assert_eq!(card(&reg, &task)["ready_now"], true);
    ledger.worktree_gone(&moved.join("wt"), None, 2).unwrap();
    assert!(row(&ledger, &task).ready.is_none());
}

#[test]
fn worker_with_other_open_seat_is_refused() {
    let (home, proj, reg, ledger) = fixture("next-one-seat");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let (t1, _) = ledger.make(&proj, None, "First", &[], false, 1).unwrap();
    let (t2, _) = ledger.make(&proj, None, "Second", &[], false, 2).unwrap();
    release(&reg, &proj, None, &t1);
    release(&reg, &proj, None, &t2);
    road::operate(&home, &proj, &proj, &["link", &t2.id]).unwrap();
    assert!(reply_text(take(&reg, &proj, &b1, "1")).contains(&t2.id));
    assert!(take(&reg, &proj, &b1, "2").is_err());
}

#[test]
fn dropped_or_unmerged_folder_refused_without_positive_landing_proof() {
    let (home, proj, reg, ledger) = fixture("next-land-proof");
    let wt = home.join("wt-unmerged");
    git(
        &proj,
        &["worktree", "add", "-b", "u1", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(wt).unwrap();
    std::fs::write(wt.join("unmerged.txt"), "work\n").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-m", "unmerged"]);
    // Non-git folder fails positive landing proof even though compute_unmerged skips failed probes.
    let plain = home.join("plain-dir");
    std::fs::create_dir_all(&plain).unwrap();
    assert!(!close::folder_landed(&proj, &plain, None));
    assert!(!close::folder_landed(&proj, &wt, None));

    let b1 = make_builder(&reg, &home, &proj, &wt, "b1");
    let (dropped, _) = ledger.make(&proj, None, "Dropped", &[], false, 1).unwrap();
    ledger
        .change_task_with_wakes(&dropped.id, |t, _| {
            t.worktrees.push(wt.clone());
            t.closed = Some(Closed {
                at: 2,
                how: "dropped".into(),
                open_work: false,
            });
            Ok(true)
        })
        .unwrap();
    let (t2, _) = ledger.make(&proj, None, "Next", &[], false, 3).unwrap();
    release(&reg, &proj, None, &t2);
    assert!(take(&reg, &proj, &b1, "1").is_err());
}

#[test]
fn active_claim_by_other_worker_blocks_next_inside_commit_until_lease_expires() {
    let (home, proj, reg, ledger) = fixture("next-claim");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let b2 = make_builder(&reg, &home, &proj, &proj, "b2");
    let (t1, _) = ledger.make(&proj, None, "Claimed", &[], false, 1).unwrap();
    release(&reg, &proj, None, &t1);
    let now = crate::queue::now_ms();
    ledger
        .change_task_with_wakes(&t1.id, |t, _| {
            t.history.push(ItemEvent {
                kind: "claim".into(),
                at: now,
                note: b1.clone(),
            });
            Ok(true)
        })
        .unwrap();
    assert_eq!(card(&reg, &t1)["ready_now"], false);
    assert_eq!(reply_text(take(&reg, &proj, &b2, "1")), "no ready task");
    ledger
        .change_task_with_wakes(&t1.id, |t, _| {
            t.history[0].at = now.saturating_sub(300_000);
            Ok(true)
        })
        .unwrap();
    assert_eq!(card(&reg, &t1)["ready_now"], true);
    let ok = reply_text(take(&reg, &proj, &b2, "1"));
    assert!(ok.contains(&t1.id));
}

#[test]
fn damaged_road_with_aside_files_refuses_take_and_never_leaks_not_now() {
    let (home, proj, reg, ledger) = fixture("next-road-dmg");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let (t1, _) = ledger.make(&proj, None, "Deferred", &[], false, 1).unwrap();
    release(&reg, &proj, None, &t1);
    road::operate(&home, &proj, &proj, &["link", &t1.id]).unwrap();
    road::operate(&home, &proj, &proj, &["defer", &t1.id, "wait"]).unwrap();
    assert_eq!(reply_text(take(&reg, &proj, &b1, "1")), "no ready task");
    let aside = home
        .join("roads")
        .join(format!("{}.json.v1.x.aside", road::test_stem(&home, &proj)));
    std::fs::write(&aside, "{}").unwrap();
    assert!(
        dispatch(
            &reg,
            None,
            task_req("unrelease", Some(&t1.id), "", &proj, None)
        )
        .is_err()
    );
    assert!(take(&reg, &proj, &b1, "1").is_err());
}

#[test]
fn unknown_or_missing_remote_writer_cache_blocks_task_take() {
    let (home, proj, reg, ledger) = fixture("next-remote-writer");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let (t1, _) = ledger.make(&proj, None, "Remote", &[], false, 1).unwrap();
    ledger
        .seat_as(&t1.id, "remote-w1", "rw", None, 1, &|_| false, false, None)
        .unwrap();
    release(&reg, &proj, None, &t1);
    assert_eq!(reply_text(take(&reg, &proj, &b1, "1")), "no ready task");
}

#[test]
fn lowered_place_ceiling_or_ineligible_account_blocks_existing_auto_builder() {
    let (home, proj, reg, ledger) = fixture("next-ceiling-acct");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let (t1, _) = ledger.make(&proj, None, "Gated", &[], false, 1).unwrap();
    release(&reg, &proj, None, &t1);
    let refused = || {
        assert!(take(&reg, &proj, &b1, "1").is_err());
        assert!(row(&ledger, &t1).ready.is_some());
    };
    for gate in ["ceiling", "account", "pin", "deadline"] {
        ledger
            .set_rule(&proj, |p| {
                p.seats = if gate == "ceiling" { "ask" } else { "auto" }.into();
                p.account = (gate == "account").then(|| "work".into());
                p.pins.clear();
                if gate == "pin" {
                    p.pins.insert("builder".into(), AgentKind::Codex);
                }
                if gate == "deadline" {
                    p.direction = Some(
                        serde_json::from_value(serde_json::json!({
                            "goal":"test","by":"user","at":1,"started":1,"stop_at":2
                        }))
                        .unwrap(),
                    );
                }
                Ok(())
            })
            .unwrap();
        refused();
    }
    ledger
        .set_rule(&proj, |p| {
            p.direction = None;
            Ok(())
        })
        .unwrap();
    let (old, _) = ledger.make(&proj, None, "Old", &[], false, 2).unwrap();
    ledger
        .change_task_with_wakes(&old.id, |t, _| {
            t.watch.breaker_open = true;
            t.watch.breaker_roots.insert("place-starts".into(), 1);
            Ok(true)
        })
        .unwrap();
    assert_eq!(card(&reg, &t1)["ready_now"], false);
    refused();
    close_task(&ledger, &old, false);
    let (dir, _) =
        crate::accounts::folder_by_label(&home, crate::accounts::Agent::Claude, "plan").unwrap();
    let pool = format!("claude:{}", dir.file_name().unwrap().to_str().unwrap());
    reg.lock()
        .unwrap()
        .test_set_feature("accounts.metered", serde_json::json!([pool]));
    refused();
    reg.lock()
        .unwrap()
        .test_set_feature("accounts.metered", serde_json::json!([]));
    let now = (crate::queue::now_ms() / 1000) as i64;
    let limits = serde_json::json!({"seven_day":{"used_percentage":100.0,"resets_at":now+3600}});
    assert!(crate::usage::observe_status(
        &home,
        Some(&dir),
        &limits,
        now + 1
    ));
    refused();
}

#[test]
fn role_skill_is_checked_before_assignment_and_kept_for_optional_reads() {
    use crate::library::role_skills as skills;
    let (home, proj, reg, ledger) = fixture("next-skills");
    let id = make_builder(&reg, &home, &proj, &proj, "worker");
    let (task, _) = ledger.make(&proj, None, "Task", &[], false, 1).unwrap();
    let user = home.join("user");
    let dir = user.join(".agents/skills/sample");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: sample\ndescription: About sample.\n---\nbody text\n",
    )
    .unwrap();
    let src = skills::source(&home, &user, &Default::default(), "sample").unwrap();
    let pin = skills::keep(&home, &src).unwrap();
    let path = home
        .join("role-skills")
        .join(&pin.sha256)
        .join("sample/SKILL.md");
    let chosen = skills::RoleSkills {
        always: vec![],
        when_needed: vec![pin],
    };
    crate::roles::Roles::open(&home)
        .set_skills("Builder", chosen, &Default::default())
        .unwrap();
    release(&reg, &proj, None, &task);
    std::fs::write(path, "changed").unwrap();
    assert!(take(&reg, &proj, &id, "1").is_err());
    assert!(row(&ledger, &task).ready.is_some());
    assert_eq!(card(&reg, &task)["ready_now"], false);
    skills::keep(&home, &src).unwrap();
    assert!(reply_text(take(&reg, &proj, &id, "1")).contains("sample"));
    let read = skills::RoleSkillReq::RoleSkillRead {
        name: "sample".into(),
        file: None,
    };
    let reply = crate::sessions::role_skills::dispatch(&reg, Some(&caller(&id, &proj)), read);
    assert!(reply_text(reply).contains("body text"));
}

#[test]
fn read_only_wrong_project_home_locked_and_off_row_builder_refused() {
    let home = scratch("next-elig");
    let proj = home.join("proj");
    let other = home.join("other");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    make_git_repo(&proj);
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let ro = make_builder(&reg, &home, &proj, &proj, "ro");
    let hl = make_builder(&reg, &home, &proj, &proj, "hl");
    let wp = make_builder(&reg, &home, &other, &other, "wp");
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&ro, |m, r, _| {
            m.read_only = true;
            *r = true;
        });
        s.test_edit_entry(&hl, |m, _, _| m.home_lock = true);
    }
    let ledger = Ledger::open(&home);
    let (t1, _) = ledger.make(&proj, None, "Work", &[], false, 1).unwrap();
    release(&reg, &proj, None, &t1);
    assert!(take(&reg, &proj, &ro, "1").is_err());
    assert!(take(&reg, &proj, &hl, "1").is_err());
    assert!(take(&reg, &proj, &wp, "1").is_err());
}

#[test]
fn take_delivers_brief_package_and_lead_room_note_together() {
    let (home, proj, reg, ledger) = fixture("next-brief-room");
    let lead = make_builder(&reg, &home, &proj, &proj, "Lead");
    let b1 = make_builder(&reg, &home, &proj, &proj, "BuilderOne");
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead.clone());
            Ok(())
        })
        .unwrap();
    let (t1, _) = ledger
        .make(
            &proj,
            Some(&lead),
            "Add button",
            &["visible".into()],
            false,
            1,
        )
        .unwrap();
    package::Packages::open(&home)
        .change(&t1.id, |p| {
            package::apply(
                p,
                &home,
                "background",
                "Keep old layout",
                &package::Fill::default(),
                "Lead",
                false,
                1,
            )
        })
        .unwrap();
    release(&reg, &proj, Some(&lead), &t1);
    let text = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(text.contains(&t1.id) && text.contains("visible") && text.contains("Keep old layout"));
    let replay = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(replay.contains("visible") && replay.contains("Keep old layout"));
    let pkg = package::Packages::open(&home).get(&t1.id).unwrap();
    assert_eq!(pkg.briefs.len(), 1);
    let room = crate::room::Log::open(&home, &proj).read().unwrap();
    assert!(
        room.iter()
            .any(|m| m.body.contains("BuilderOne took") && m.body.contains(&t1.id))
    );
}

#[test]
fn worker_exit_after_take_does_not_auto_rerelease_and_counts_breaker() {
    let (home, proj, reg, ledger) = fixture("next-exit-breaker");
    let wt2 = home.join("wt2");
    git(
        &proj,
        &["worktree", "add", "-b", "b2", wt2.to_str().unwrap()],
    );
    let wt2 = std::fs::canonicalize(wt2).unwrap();
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let b2 = make_builder(&reg, &home, &proj, &wt2, "b2");
    let (t1, _) = ledger.make(&proj, None, "Crash", &[], false, 1).unwrap();
    release(&reg, &proj, None, &t1);
    take(&reg, &proj, &b1, "1").unwrap();
    reg.lock().unwrap().test_edit_entry(&b1, |m, _, ended| {
        m.state = SessionState::Closed;
        *ended = true;
    });
    ledger
        .change_task_with_wakes(&t1.id, |t, _| {
            let root = breaker::seat_lineage_root(t, &b1);
            Ok(breaker::record_failure(t, &root, Some(&b1)).0)
        })
        .unwrap();
    let after = row(&ledger, &t1);
    assert!(after.ready.is_none());
    assert_eq!(after.watch.breaker, 1);
    assert_eq!(reply_text(take(&reg, &proj, &b2, "1")), "no ready task");
}

#[test]
fn worker_seat_head_tells_writing_builder_when_to_call_board_next() {
    let home = scratch("next-worker-hint");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let (task, _) = Ledger::open(&home)
        .make(&proj, None, "Hint", &[], false, 1)
        .unwrap();
    let mk_seat = |role: &str, writes: bool| {
        serde_json::from_value(serde_json::json!({
            "session":"s1","name":"w1","role":role,"writes":writes,"at":1,"briefed":false
        }))
        .unwrap()
    };
    let writer = seat_head(&home, &task, &mk_seat("builder", true), 1);
    let reader = seat_head(&home, &task, &mk_seat("reviewer", false), 1);
    assert!(
        writer.contains("nunchiro board next --request 1"),
        "{writer}"
    );
    assert!(!reader.contains("nunchiro board next"), "{reader}");
}

#[test]
fn dirty_or_feature_branch_project_root_preattached_wt_and_pending_done_refused() {
    let (home, proj, reg, ledger) = fixture("next-folder-free");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let b2 = make_builder(&reg, &home, &proj, &proj, "b2");
    let (t1, _) = ledger.make(&proj, None, "Root1", &[], false, 1).unwrap();
    let (t2, _) = ledger.make(&proj, None, "Root2", &[], false, 2).unwrap();
    release(&reg, &proj, None, &t1);
    release(&reg, &proj, None, &t2);
    // Builder 1 takes T1 in project root, leaves dirty edit, exits; Builder 2 in root is refused.
    take(&reg, &proj, &b1, "1").unwrap();
    std::fs::write(proj.join("a.txt"), "dirty\n").unwrap();
    reg.lock().unwrap().test_edit_entry(&b1, |m, _, ended| {
        m.state = SessionState::Closed;
        *ended = true;
    });
    assert!(take(&reg, &proj, &b2, "1").is_err());
    // Clean file, close T1 as pending_done (open_work = true): root is still refused via closed seat.
    std::fs::write(proj.join("a.txt"), "base\n").unwrap();
    close_task(&ledger, &t1, true);
    assert!(take(&reg, &proj, &b2, "1").is_err());
    // Finish T1 cleanly, but switch project root to non-main feature branch: refused.
    close_task(&ledger, &t1, false);
    git(&proj, &["checkout", "-b", "feat"]);
    assert!(!close::folder_landed(&proj, &proj, None));
    assert!(take(&reg, &proj, &b2, "1").is_err());
    git(&proj, &["checkout", "main"]);
    // Pre-attached dirty worktree on T2 itself is refused (no short-circuit).
    let wt = home.join("wt-pre");
    git(
        &proj,
        &["worktree", "add", "-b", "pre", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(wt).unwrap();
    std::fs::write(wt.join("dirty.txt"), "x\n").unwrap();
    ledger
        .change_task_with_wakes(&t2.id, |t, _| {
            t.worktrees.push(wt.clone());
            Ok(true)
        })
        .unwrap();
    let b3 = make_builder(&reg, &home, &proj, &wt, "b3");
    assert!(take(&reg, &proj, &b3, "1").is_err());
}

#[test]
fn lead_mode_place_breaker_account_acp_remote_grant_and_role_enforced() {
    let (home, proj, reg, ledger) = fixture("next-manual-parity");
    let lead = make_builder(&reg, &home, &proj, &proj, "Lead");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let (t1, _) = ledger
        .make(&proj, Some(&lead), "Task", &[], false, 1)
        .unwrap();
    // Invalid, coordinator, and read-only roles refused at release.
    for bad_role in ["nosuch", "Lead", "Reviewer"] {
        assert!(
            dispatch(
                &reg,
                None,
                task_req("release", Some(&t1.id), bad_role, &proj, None)
            )
            .is_err(),
            "{bad_role}"
        );
    }
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead.clone());
            p.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    dispatch(
        &reg,
        Some(&caller(&lead, &proj)),
        task_req("release", Some(&t1.id), "Builder", &proj, None),
    )
    .unwrap();
    assert!(take(&reg, &proj, &lead, "1").is_err());
    reg.lock()
        .unwrap()
        .test_edit_entry(&b1, |m, _, _| m.teammate = Some("bot".into()));
    assert!(take(&reg, &proj, &b1, "1").is_err());
    reg.lock()
        .unwrap()
        .test_edit_entry(&b1, |m, _, _| m.teammate = None);
    // Lead giver running in Ask caps builder even when Place.seats == "auto".
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&lead, |m, _, _| m.start_mode = Some(PermissionChoice::Ask));
        crate::sessions::seats::test_set_mode(&mut s, &lead, Some(PermissionChoice::Ask));
    }
    assert!(take(&reg, &proj, &b1, "1").is_err());
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&lead, |m, _, _| m.start_mode = Some(PermissionChoice::Auto));
        crate::sessions::seats::test_set_mode(&mut s, &lead, Some(PermissionChoice::Auto));
    }
    // Place start breaker blocks next.
    let ps = home.join("place-starts.json");
    let mut map = std::collections::BTreeMap::new();
    map.insert(
        proj.clone(),
        serde_json::json!({"starts": [], "breaker_open": true}),
    );
    std::fs::write(&ps, serde_json::to_vec(&map).unwrap()).unwrap();
    assert!(take(&reg, &proj, &b1, "1").is_err());
    std::fs::remove_file(&ps).unwrap();
    // Remote grant caller refused.
    reg.lock().unwrap().test_mark_remote(&b1, true);
    assert!(take(&reg, &proj, &b1, "1").is_err());
    reg.lock().unwrap().test_mark_remote(&b1, false);
    // Explicitly disabling Auto refuses an otherwise trusted plan.
    reg.lock()
        .unwrap()
        .test_set_feature("accounts.auto", serde_json::json!([]));
    assert!(take(&reg, &proj, &b1, "1").is_err());
    // ACP builder not listed in accounts.auto refused.
    let acp = make_builder(&reg, &home, &proj, &proj, "acp1");
    reg.lock().unwrap().test_edit_entry(&acp, |m, _, _| {
        m.kind = AgentKind::Acp;
        m.acp_agent = Some("gemini".into());
    });
    assert!(take(&reg, &proj, &acp, "1").is_err());
}

#[test]
fn monotonic_take_state_replays_skips_departure_and_clears_on_remove() {
    let (home, proj, reg, ledger) = fixture("next-mono");
    let lead = make_builder(&reg, &home, &proj, &proj, "Lead");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead.clone());
            Ok(())
        })
        .unwrap();
    // Wrong initial number refused with expected 1.
    let bad0 = take(&reg, &proj, &b1, "2").unwrap_err();
    assert!(bad0.contains("expected 1"), "{bad0}");
    // Ready task with stopped move (departure) is skipped so later ready task T2 is taken (Fault D).
    let (t_dep, _) = ledger
        .make(&proj, Some(&lead), "Departed", &[], false, 1)
        .unwrap();
    let (t2, _) = ledger
        .make(&proj, Some(&lead), "Good1", &[], false, 2)
        .unwrap();
    let (t3, _) = ledger
        .make(&proj, Some(&lead), "Good2", &[], false, 3)
        .unwrap();
    ledger
        .change_task_with_wakes(&t_dep.id, |t, _| {
            t.departure = Some(OpenWork::Moved {
                worktree: proj.clone(),
                tip: None,
                more: false,
            });
            Ok(true)
        })
        .unwrap();
    for id in [&t_dep.id, &t2.id, &t3.id] {
        dispatch(&reg, None, task_req("release", Some(id), "", &proj, None)).unwrap();
    }
    let first = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(
        first.contains(&t2.id) && first.contains("--request 2"),
        "{first}"
    );
    assert!(
        row(&ledger, &t2)
            .seats
            .iter()
            .any(|s| s.session == b1 && s.briefed)
    );
    assert!(row(&ledger, &t3).seats.is_empty());
    let room_before = crate::room::Log::open(&home, &proj).read().unwrap().len();
    // Replay n=1 completes nothing twice (no duplicate room note or keep_brief).
    let again = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(again.contains(&t2.id) && again.contains("--request 2"));
    assert_eq!(
        crate::room::Log::open(&home, &proj).read().unwrap().len(),
        room_before
    );
    // Close t2: n=1 replays closed, n=3 refused with expected 2, n=2 takes t3.
    close_task(&ledger, &t2, false);
    assert_eq!(ledger.read().unwrap().version, 2);
    let closed_rep = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(
        closed_rep.contains(&t2.id)
            && closed_rep.contains("closed")
            && closed_rep.contains("--request 2")
    );
    assert!(row(&ledger, &t3).seats.is_empty());
    let bad3 = take(&reg, &proj, &b1, "3").unwrap_err();
    assert!(bad3.contains("expected 2"), "{bad3}");
    let take2 = reply_text(take(&reg, &proj, &b1, "2"));
    assert!(
        take2.contains(&t3.id) && take2.contains("--request 3"),
        "{take2}"
    );
    // Removing session clears its take_state record.
    ledger
        .forget_take_states(&std::collections::BTreeSet::from([b1.clone()]))
        .unwrap();
    assert!(ledger.test_take_state(&b1).is_none());
    assert_eq!(ledger.read().unwrap().version, 1);
}

#[test]
fn roles_change_between_first_look_and_commit_gives_clean_retry() {
    let (home, proj, reg, ledger) = fixture("next-roles-retry");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let (t1, _) = ledger
        .make(&proj, None, "Retryable", &[], false, 1)
        .unwrap();
    release(&reg, &proj, None, &t1);
    let facts = {
        let sessions = reg.lock().unwrap();
        sessions.next_facts(&b1, Some(&proj)).unwrap()
    };
    let probes = super::next::probe_off_lock(&home, &ledger, &facts).unwrap();
    let mut role = crate::roles::Roles::open(&home).get("Builder").unwrap();
    role.job.push_str(" Extra check.");
    crate::roles::Roles::open(&home).save(role).unwrap();
    let err = match test_take(&reg, &ledger, &home, &b1, &facts, &probes) {
        Ok(_) => panic!("expected retry error after roles.json change"),
        Err(e) => e,
    };
    assert!(err.contains("retry") && err.contains("--request"), "{err}");
    let untouched = row(&ledger, &t1);
    assert!(untouched.ready.is_some());
    assert!(untouched.seats.is_empty());
    assert!(ledger.test_take_state(&b1).is_none());
    let took = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(
        took.contains(&t1.id) && took.contains("--request 2"),
        "{took}"
    );
    let taken = row(&ledger, &t1);
    assert!(taken.ready.is_none());
    assert_eq!(taken.seats.len(), 1);
    assert_eq!(ledger.test_take_state(&b1).unwrap().seq, 1);
}

#[test]
fn folder_is_free_and_commit_canonicalize_both_sides_and_refuse_unreadable() {
    use std::os::unix::fs::PermissionsExt;
    let (home, proj, reg, ledger) = fixture("next-canon");
    let wt = home.join("wt-real");
    git(
        &proj,
        &["worktree", "add", "-b", "canon", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(wt).unwrap();
    let wt_link = home.join("wt-link");
    std::os::unix::fs::symlink(&wt, &wt_link).unwrap();
    let b1 = make_builder(&reg, &home, &proj, &wt, "b1");
    let (t_open, _) = ledger.make(&proj, None, "Open", &[], false, 1).unwrap();
    let (t_next, _) = ledger.make(&proj, None, "Next", &[], false, 2).unwrap();
    ledger
        .change_task_with_wakes(&t_open.id, |t, _| {
            t.worktrees.push(wt_link.clone());
            Ok(true)
        })
        .unwrap();
    release(&reg, &proj, None, &t_next);
    // Non-canonical symlink on open task blocks canonical builder folder.
    assert!(take(&reg, &proj, &b1, "1").is_err());

    // Unreadable path on an open task counts as not free.
    let locked = home.join("locked-dir");
    let inside = locked.join("wt");
    std::fs::create_dir_all(&inside).unwrap();
    ledger
        .change_task_with_wakes(&t_open.id, |t, _| {
            t.worktrees = vec![inside.clone()];
            Ok(true)
        })
        .unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let blocked = take(&reg, &proj, &b1, "1");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(blocked.is_err());

    // Once closed cleanly, commit detaches the non-canonical alias from the closed task.
    ledger
        .change_task_with_wakes(&t_open.id, |t, _| {
            t.worktrees = vec![wt_link.clone()];
            t.proof_lines = Some(42);
            t.closed = Some(Closed {
                at: 5,
                how: "done".into(),
                open_work: false,
            });
            Ok(true)
        })
        .unwrap();
    let mut facts = reg.lock().unwrap().next_facts(&b1, Some(&proj)).unwrap();
    facts.managed_wt = true;
    let probes = super::next::probe_off_lock(&home, &ledger, &facts).unwrap();
    test_take(&reg, &ledger, &home, &b1, &facts, &probes).unwrap();
    assert_eq!(row(&ledger, &t_next).proof_lines, Some(42));
    let closed_after = row(&ledger, &t_open);
    assert!(
        closed_after.worktrees.is_empty(),
        "{:?}",
        closed_after.worktrees
    );
}

#[test]
fn take_state_clears_on_close_ended_in_finish_close_and_startup_sweep() {
    let (home, proj, reg, ledger) = fixture("next-remove-state");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let b2 = make_builder(&reg, &home, &proj, &proj, "b2");
    let b3 = make_builder(&reg, &home, &proj, &proj, "b3");
    for (i, b) in [&b1, &b2, &b3].into_iter().enumerate() {
        let (t, _) = ledger
            .make(&proj, None, &format!("T{i}"), &[], false, (i + 1) as u64)
            .unwrap();
        release(&reg, &proj, None, &t);
        dispatch(&reg, Some(&caller(b, &proj)), req_next(&proj, "1")).unwrap();
        assert!(ledger.test_take_state(b).is_some());
        close_task(&ledger, &t, false);
    }
    // 1. close_ended_in on an already-Closed session removes its take_state.
    {
        let mut s = reg.lock().unwrap();
        s.close(&b1, true, false).unwrap();
        s.close_ended_in(&proj, None);
    }
    assert!(ledger.test_take_state(&b1).is_none());
    // 2. close_later + finish_close (close_and_drop) removes its take_state.
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&b2, |m, _, ended| {
            m.state = SessionState::Exited;
            *ended = true;
        });
        s.close(&b2, true, false).unwrap();
        s.finish_close(u64::MAX);
    }
    assert!(ledger.test_take_state(&b2).is_none());
    // 3. Startup sweep removes take_state of a session dropped from sessions.json before a crash.
    reg.lock().unwrap().handle(Request::Stop).unwrap();
    assert!(ledger.test_take_state(&b3).is_some());
    let path = home.join("sessions.json");
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    disk["sessions"]
        .as_array_mut()
        .unwrap()
        .retain(|r| r["id"].as_str() != Some(b3.as_str()));
    std::fs::write(&path, serde_json::to_vec(&disk).unwrap()).unwrap();
    let _reopened = Sessions::open(&home).unwrap();
    assert!(ledger.test_take_state(&b3).is_none());
}

// Stop at the actual work boundary, leaving the files exactly as the request left them.
thread_local! {
    static STOP: std::cell::Cell<Option<(&'static str, &'static str)>> = const { std::cell::Cell::new(None) };
}

pub(super) fn boundary(step: &str, point: &str, home: &Path) -> Result<(), String> {
    let Some((target, when)) = STOP.get() else {
        return Ok(());
    };
    if target != step {
        return Ok(());
    }
    if when == point {
        STOP.set(None);
        return Err(format!("stopped {point} {step}"));
    }
    // Seat writes are atomic. Event push is infallible, so fail its receipt write.
    if when == "error" && matches!((step, point), ("seat", "before") | ("event", "after")) {
        crate::store::FAIL_WRITE.set(Some(home.join("ledger.json")));
        STOP.set(None);
    }
    Ok(())
}

fn full_room(home: &Path, proj: &Path) {
    let log = crate::room::Log::open(home, proj);
    std::fs::create_dir_all(log.dir()).unwrap();
    let mut text = String::new();
    for n in 1..=crate::room::LOG_MAX_MESSAGES {
        text.push_str(&format!("{{\"id\":\"m{n}\",\"kind\":\"message\",\"from\":\"a\",\"to\":\"b\",\"thread\":\"m{n}\",\"body\":\"b\",\"created_by\":\"agent\",\"ts\":{n}}}\n"));
    }
    std::fs::write(log.dir().join("log.jsonl"), text).unwrap();
}

fn change_background(home: &Path, task: &Task) {
    Packages::open(home)
        .change(&task.id, |p| {
            p.background = Some(package::Background {
                text: "Keep the old layout".into(),
                by: "Lead".into(),
                at: 5,
            });
            Ok(())
        })
        .unwrap();
}

fn delivery_case(
    home: &Path,
    proj: &Path,
    reg: &Mutex<Sessions>,
    ledger: &Ledger,
) -> (String, String, Task) {
    let lead = make_builder(reg, home, proj, proj, "Lead");
    let id = make_builder(reg, home, proj, proj, "Builder");
    ledger
        .set_rule(proj, |p| {
            p.coordinator = Some(lead.clone());
            Ok(())
        })
        .unwrap();
    let (task, _) = ledger
        .make(proj, Some(&lead), "Retry", &[], false, 1)
        .unwrap();
    release(reg, proj, Some(&lead), &task);
    (lead, id, task)
}

fn interrupt_take(step: &'static str, point: &'static str, home: &Path, task: &Task) {
    match (step, point) {
        ("brief", "changed") => STOP.set(Some(("brief", "after"))),
        ("brief", "error") => crate::store::FAIL_WRITE.set(Some(
            home.join("packages").join(format!("{}.json", task.id)),
        )),
        ("room", "error") => crate::room::faults::fail(0, 1, crate::room::faults::Fail::Sync),
        _ => STOP.set(Some((step, point))),
    }
}

/// With the task database no brief stands in the package of a seat that is not marked as told.
#[test]
fn a_brief_and_its_mark_are_one_save() {
    let (home, proj, reg, ledger) = fixture("next-one-save");
    let (_, id, task) = delivery_case(&home, &proj, &reg, &ledger);
    let store = super::database_tests::moved_in(&home);
    let told = || {
        let state = ledger.test_take_state(&id).unwrap();
        let briefs = Packages::open(&home).get(&task.id).unwrap().briefs.len();
        (briefs, state.brief_kept, state.briefed)
    };
    interrupt_take("seat", "before", &home, &task);
    assert!(take(&reg, &proj, &id, "1").is_err());
    assert_eq!(told(), (0, false, false));
    take(&reg, &proj, &id, "1").unwrap();
    assert_eq!(told(), (1, true, true));
    drop(store);
    crate::database::stop(&home);
}

#[test]
fn take_retries_each_delivery_gap_once() {
    let mut failures = vec![];
    for step in ["brief", "seat", "room", "event"] {
        let extra = match step {
            "brief" => Some("changed"),
            "room" => Some("full"),
            _ => None,
        };
        for point in ["before", "after", "error"].into_iter().chain(extra) {
            let (home, proj, reg, ledger) = fixture("next-gap");
            let reg = Arc::new(reg);
            let (lead, id, task) = delivery_case(&home, &proj, &reg, &ledger);
            let since = crate::events::read(None, |_| true).1;
            let run = || take(&reg, &proj, &id, "1");
            if point == "full" {
                full_room(&home, &proj);
                for reply in [run(), run()] {
                    if !matches!(reply, Ok(Reply::Text { text }) if text.contains(&format!("Task {}:", task.id)) && text.contains("Warning:") && text.contains("Room"))
                        || ledger.test_take_state(&id).unwrap().note_sent
                    {
                        failures.push("full Room needs a brief, a warning and no receipt".into());
                    }
                }
                continue;
            }
            interrupt_take(step, point, &home, &task);
            let unlocked = std::rc::Rc::new(std::cell::Cell::new(false));
            if (step, point) == ("room", "after") {
                let reg = reg.clone();
                let unlocked = unlocked.clone();
                crate::room::faults::on_write(Some(Box::new(move || {
                    unlocked.set(reg.try_lock().is_ok());
                })));
            }
            let first = run();
            if point == "changed" {
                change_background(&home, &task);
            }
            crate::room::faults::on_write(None);
            if (step, point) == ("room", "after") && !unlocked.get() {
                failures.push("registry unavailable at Room write".into());
            }
            let reported = match (step, point) {
                ("brief", "error") => reply_text(first).contains(
                    "Warning: brief was not saved to task package. Repeat the same request with `--request 1`",
                ),
                _ => first.is_err(),
            };
            let injected = STOP.take().is_none() && crate::store::FAIL_WRITE.take().is_none();
            let state = ledger.test_take_state(&id).unwrap();
            let marked = match step {
                "brief" => state.brief_kept,
                "seat" => state.briefed,
                "room" => state.note_sent,
                _ => state.event_sent,
            };
            let seat = row(&ledger, &task).seats[0].briefed;
            let gate = Barrier::new(2);
            std::thread::scope(|scope| {
                let retry = || {
                    gate.wait();
                    assert!(reply_text(run()).contains(&task.id));
                };
                scope.spawn(retry);
                retry();
            });
            let state = ledger.test_take_state(&id).unwrap();
            let briefs = Packages::open(&home).get(&task.id).unwrap().briefs;
            let lines = crate::room::Log::open(&home, &proj)
                .find(|m| m.to == lead && m.body.contains(&task.id))
                .unwrap();
            let events =
                crate::events::read(Some(since), |e| e.project == proj && e.kind == "tasks").0;
            let note = lines.first().and_then(|m| m.team.as_ref());
            if !injected
                || !reported
                || marked != (step == "seat" && point == "after")
                || (step == "seat" && marked != seat)
                || !(state.brief_kept && state.briefed && state.note_sent && state.event_sent)
                || !row(&ledger, &task).seats[0].briefed
                || briefs.len() != 1
                || briefs[0].session != id
                || (point == "changed" && !briefs[0].text.contains("Keep the old layout"))
                || lines.len() != 1
                || note.is_none_or(|n| {
                    n.what != "take"
                        || n.name.as_ref() != Some(&task.id)
                        || n.seat.as_ref() != Some(&id)
                })
                || events.len() != 1
            {
                failures.push(format!(
                    "{step} {point}: reported {reported}, marked {marked}, briefs {}, lines {}, events {}, note {note:?}",
                    briefs.len(), lines.len(), events.len()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn giver_gone_or_replaced_refuses_with_release_again_and_user_release_uses_user_rule() {
    let (home, proj, reg, ledger) = fixture("next-giver-life");
    let lead1 = make_builder(&reg, &home, &proj, &proj, "lead1");
    let lead2 = make_builder(&reg, &home, &proj, &proj, "lead2");
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let b_full = make_builder(&reg, &home, &proj, &proj, "b-full");
    {
        let mut s = reg.lock().unwrap();
        crate::sessions::seats::test_set_mode(&mut s, &b_full, Some(PermissionChoice::FullAccess));
    }
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead1.clone());
            p.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    let (t1, _) = ledger
        .make(&proj, Some(&lead1), "T1", &[], false, 1)
        .unwrap();
    release(&reg, &proj, Some(&lead1), &t1);
    let stored = ledger.list().unwrap();
    assert_eq!(
        stored[0].ready.as_ref().and_then(|r| r.session.as_deref()),
        Some(lead1.as_str())
    );
    // Giver exits -> refused with plain "release it again" message.
    reg.lock().unwrap().test_edit_entry(&lead1, |m, _, ended| {
        m.state = SessionState::Exited;
        *ended = true;
    });
    assert_eq!(card(&reg, &t1)["ready_now"], false);
    let dead_err = take(&reg, &proj, &b1, "1").unwrap_err();
    assert!(dead_err.contains("release it again"), "{dead_err}");
    // Giver runs again but no longer leads (replaced by lead2) -> still refused.
    reg.lock().unwrap().test_edit_entry(&lead1, |m, _, ended| {
        m.state = SessionState::Running;
        *ended = false;
    });
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead2.clone());
            Ok(())
        })
        .unwrap();
    assert_eq!(card(&reg, &t1)["ready_now"], false);
    let old_lead_err = take(&reg, &proj, &b1, "1").unwrap_err();
    assert!(old_lead_err.contains("release it again"), "{old_lead_err}");
    // lead2 in Ask re-releases t1 -> Auto builder refused by giver mode.
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&lead2, |m, _, _| m.start_mode = Some(PermissionChoice::Ask));
        crate::sessions::seats::test_set_mode(&mut s, &lead2, Some(PermissionChoice::Ask));
    }
    release(&reg, &proj, Some(&lead2), &t1);
    let ask_err = take(&reg, &proj, &b1, "1").unwrap_err();
    assert!(ask_err.contains("caps_escalation_denied"), "{ask_err}");
    // User releases t1 while Ask Lead leads proj (Place.seats == "auto"): FullAccess builder refused, Auto builder takes it.
    release(&reg, &proj, None, &t1);
    assert!(take(&reg, &proj, &b_full, "1").is_err());
    let took = reply_text(take(&reg, &proj, &b1, "1"));
    assert!(took.contains(&t1.id), "{took}");
}

#[test]
fn live_mode_above_giver_and_codex_user_flags_refused_by_real_mode() {
    let (home, proj, reg, ledger) = fixture("next-live-mode");
    let lead = make_builder(&reg, &home, &proj, &proj, "Lead");
    let claude = make_builder(&reg, &home, &proj, &proj, "claude-shift");
    let codex = make_builder(&reg, &home, &proj, &proj, "codex-flag");
    {
        let mut s = reg.lock().unwrap();
        s.test_set_feature(
            "accounts.auto",
            serde_json::json!(["claude:own", "codex:own"]),
        );
        // Claude started in Ask but switched live (footer/observer.mode) to FullAccess.
        s.test_edit_entry(&claude, |m, _, _| {
            m.start_mode = Some(PermissionChoice::Ask)
        });
        crate::sessions::seats::test_set_mode(&mut s, &claude, Some(PermissionChoice::FullAccess));
        // Codex started in Ask with user bypass / profile flag recorded in delivery.user_mode.
        s.test_edit_entry(&codex, |m, _, _| {
            m.kind = AgentKind::Codex;
            m.start_mode = Some(PermissionChoice::Ask);
            m.ran_mode = Some("ask".into());
        });
        crate::sessions::seats::test_set_user_mode(
            &mut s,
            &codex,
            Some(PermissionChoice::FullAccess),
        );
    }
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead.clone());
            p.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    let (t1, _) = ledger
        .make(&proj, Some(&lead), "Mode", &[], false, 1)
        .unwrap();
    release(&reg, &proj, Some(&lead), &t1);
    assert!(take(&reg, &proj, &claude, "1").is_err());
    assert!(take(&reg, &proj, &codex, "1").is_err());
    // Codex with Own (unreadable user profile) also counts as broader and is refused.
    {
        let mut s = reg.lock().unwrap();
        crate::sessions::seats::test_set_user_mode(&mut s, &codex, Some(PermissionChoice::Own));
    }
    assert!(take(&reg, &proj, &codex, "1").is_err());
}

#[test]
fn giver_without_mcp_or_with_fewer_rights_refuses_broader_builder_and_keeps_outside() {
    let (home, proj, reg, ledger) = fixture("next-giver-rights");
    let lead = make_builder(&reg, &home, &proj, &proj, "Lead");
    let broad = make_builder(&reg, &home, &proj, &proj, "broad");
    let narrow = make_builder(&reg, &home, &proj, &proj, "narrow");
    let restricted_reach = crate::caps::Reach {
        private: false,
        web: crate::caps::WebReach::None,
        hands: false,
    };
    {
        let mut s = reg.lock().unwrap();
        s.test_edit_entry(&lead, |m, _, _| {
            m.no_mcp = true;
            m.reach = Some(restricted_reach);
        });
        s.test_edit_entry(&broad, |m, _, _| {
            m.no_mcp = false;
            m.reach = Some(crate::caps::Reach {
                private: true,
                web: crate::caps::WebReach::Sealed,
                hands: true,
            });
        });
        s.test_edit_entry(&narrow, |m, _, _| {
            m.no_mcp = true;
            m.reach = Some(restricted_reach);
        });
    }
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead.clone());
            p.seats = "auto".into();
            Ok(())
        })
        .unwrap();
    let (t1, _) = ledger
        .make(&proj, Some(&lead), "Rights", &[], false, 1)
        .unwrap();
    release(&reg, &proj, Some(&lead), &t1);
    // Builder with MCP / wider reach refused.
    let err = take(&reg, &proj, &broad, "1").unwrap_err();
    assert!(err.contains("caps_escalation_denied"), "{err}");
    // Even with no_mcp matching, wider reach is still refused.
    reg.lock()
        .unwrap()
        .test_edit_entry(&broad, |m, _, _| m.no_mcp = true);
    let reach_err = take(&reg, &proj, &broad, "1").unwrap_err();
    assert!(reach_err.contains("caps_escalation_denied"), "{reach_err}");
    // Matching builder takes t1 and inherits the giver's outside mark.
    crate::team::mark_outside(&home, &lead, crate::team::Source::Web).unwrap();
    let facts = reg.lock().unwrap().next_facts(&narrow, None).unwrap();
    let probes = next::probe_off_lock(&home, &ledger, &facts).unwrap();
    test_take(&reg, &ledger, &home, &narrow, &facts, &probes).unwrap();
    assert_eq!(
        ledger.test_take_state(&narrow).unwrap().outside,
        Some(crate::team::Source::Web)
    );
    ledger.retain_take_states(|_| true).unwrap();
    assert_eq!(
        crate::team::outside(&home, std::slice::from_ref(&narrow)),
        Some(crate::team::Source::Web)
    );
    let took = reply_text(take(&reg, &proj, &narrow, "1"));
    assert!(took.contains(&t1.id), "{took}");
    assert_eq!(
        crate::team::outside(&home, &[narrow]),
        Some(crate::team::Source::Web)
    );
}

#[test]
fn manual_seat_clears_ready_subfolder_checks_top_and_retry_answers_before_folder_check() {
    let (home, proj, reg, ledger) = fixture("next-plain-faults");
    let sub = proj.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let wt2 = home.join("wt2");
    git(
        &proj,
        &["worktree", "add", "-b", "b2", wt2.to_str().unwrap()],
    );
    let wt2 = std::fs::canonicalize(wt2).unwrap();
    let b1 = make_builder(&reg, &home, &proj, &proj, "b1");
    let b2 = make_builder(&reg, &home, &proj, &wt2, "b2");
    let b_sub = make_builder(&reg, &home, &proj, &sub, "b-sub");
    let (t1, _) = ledger.make(&proj, None, "Manual", &[], false, 1).unwrap();
    let (t2, _) = ledger
        .make(&proj, None, "Subfolder", &[], false, 2)
        .unwrap();
    release(&reg, &proj, None, &t1);
    // 1. Manual seat (`task assign`) clears ready so worker exit never lets b2 take t1.
    let mut assign = task_req("assign", Some(&t1.id), "Builder", &proj, None);
    if let Request::Task { session, .. } = &mut assign {
        *session = Some(b1.clone());
    }
    dispatch(&reg, None, assign).unwrap();
    let t1_after = row(&ledger, &t1);
    assert!(t1_after.ready.is_none());
    reg.lock().unwrap().test_edit_entry(&b1, |m, _, ended| {
        m.state = SessionState::Exited;
        *ended = true;
    });
    assert_eq!(reply_text(take(&reg, &proj, &b2, "1")), "no ready task");
    // 2. Builder in a subfolder of an unmerged feature branch is checked at the worktree top and refused.
    release(&reg, &proj, None, &t2);
    git(&proj, &["checkout", "-b", "feat"]);
    assert!(!close::folder_landed(&proj, &sub, Some("main")));
    assert!(take(&reg, &proj, &b_sub, "1").is_err());
    git(&proj, &["checkout", "main"]);
    // Close t1 cleanly so proj is free; b_sub takes t2 and records the worktree top (`proj`).
    close_task(&ledger, &t1, false);
    let took = reply_text(take(&reg, &proj, &b_sub, "1"));
    assert!(took.contains(&t2.id), "{took}");
    let t2_row = row(&ledger, &t2);
    assert_eq!(t2_row.seats[0].worktree.as_deref(), Some(proj.as_path()));
    // 3. Retry of the same --request answers from stored take before any folder check, even when dirty & on a branch.
    git(&proj, &["checkout", "-b", "wip"]);
    std::fs::write(proj.join("a.txt"), "dirty edit\n").unwrap();
    let replay = reply_text(take(&reg, &proj, &b_sub, "1"));
    assert!(
        replay.contains(&t2.id) && replay.contains("--request 2"),
        "{replay}"
    );
}

#[test]
fn untakeable_task_does_not_stop_search_for_later_ready_task() {
    let (home, proj, reg, ledger) = fixture("next-skip-untakeable");
    let wt = home.join("wt-pre");
    git(
        &proj,
        &["worktree", "add", "-b", "pre", wt.to_str().unwrap()],
    );
    let wt = std::fs::canonicalize(wt).unwrap();
    let lead1 = make_builder(&reg, &home, &proj, &proj, "lead1");
    let b_wt = make_builder(&reg, &home, &proj, &wt, "b-wt");
    let b_root = make_builder(&reg, &home, &proj, &proj, "b-root");
    ledger
        .set_rule(&proj, |p| {
            p.coordinator = Some(lead1.clone());
            Ok(())
        })
        .unwrap();
    let (t1, _) = ledger
        .make(&proj, None, "Unattached", &[], false, 1)
        .unwrap();
    let (t2, _) = ledger
        .make(&proj, None, "Preattached", &[], false, 2)
        .unwrap();
    ledger
        .change_task_with_wakes(&t2.id, |t, _| {
            t.worktrees.push(wt.clone());
            Ok(true)
        })
        .unwrap();
    // Case A: t1 (unattached) precedes t2 (pre-attached wt). b_wt skips t1 and takes t2.
    release(&reg, &proj, None, &t2);
    assert_eq!(reply_text(take(&reg, &proj, &b_root, "1")), "no ready task");
    release(&reg, &proj, None, &t1);
    let got_pre = reply_text(take(&reg, &proj, &b_wt, "1"));
    assert!(got_pre.contains(&t2.id), "{got_pre}");
    // Case B: t3 released by lead1 who then exits; t1 (still ready, user-released) is taken after t3 is skipped.
    let (t3, _) = ledger
        .make(&proj, Some(&lead1), "DeadGiver", &[], false, 0)
        .unwrap();
    release(&reg, &proj, Some(&lead1), &t3);
    reg.lock().unwrap().test_edit_entry(&lead1, |m, _, ended| {
        m.state = SessionState::Exited;
        *ended = true;
    });
    let got_after_dead = reply_text(take(&reg, &proj, &b_root, "1"));
    assert!(got_after_dead.contains(&t1.id), "{got_after_dead}");
}

#[test]
fn merged_blocker_closes_on_board_next_and_frees_waiter_for_board() {
    let (home, proj, reg, ledger) = fixture("next-merged-frees");
    let proj = std::fs::canonicalize(&proj).unwrap();
    let make_merged_wt = |name: &str, file: &str| {
        let wt = home.join(name);
        git(
            &proj,
            &["worktree", "add", "-b", name, wt.to_str().unwrap()],
        );
        let wt = std::fs::canonicalize(&wt).unwrap();
        std::fs::write(wt.join(file), "done\n").unwrap();
        git(&wt, &["add", "."]);
        git(&wt, &["commit", "-m", name]);
        let rev = git(&wt, &["rev-parse", "HEAD"]);
        git(&proj, &["merge", "--ff-only", name]);
        (wt, rev)
    };
    let (wt, rev) = make_merged_wt("wt-a", "one");
    let (other, rev2) = make_merged_wt("wt-b", "two");
    let b = make_builder(&reg, &home, &proj, &wt, "b1");
    for (path, revision, watch) in [(wt, rev, false), (other, rev2, true)] {
        let (first, _) = ledger.make(&proj, None, "First", &[], false, 1).unwrap();
        let (next, _) = ledger.make(&proj, None, "Second", &[], false, 2).unwrap();
        ledger
            .set_after(&next.id, std::slice::from_ref(&first.id), "owner", 3)
            .unwrap();
        if !watch {
            ledger
                .seat_as(
                    &first.id,
                    &b,
                    "worker",
                    Some(&path),
                    1,
                    &|_| false,
                    false,
                    None,
                )
                .unwrap();
        }
        ledger
            .change_task_with_wakes(&first.id, |t, _| {
                t.worktrees = vec![path.clone()];
                t.review = Some(Review {
                    revision: revision.clone(),
                    pass: true,
                    note: "ok".into(),
                    by: "user".into(),
                    name: "user".into(),
                    at: 5,
                    lead: false,
                });
                t.merge = Some(MergeOk {
                    revision: revision.clone(),
                    at: 6,
                    into: Some("main".into()),
                    pr: false,
                    reopened: false,
                });
                Ok(true)
            })
            .unwrap();
        release(&reg, &proj, None, &next);
        assert_eq!(card(&reg, &next)["waits_for"], "task");
        assert_eq!(card(&reg, &next)["ready_now"], false);
        if watch {
            crate::liveness::live::watch_once(&reg, &home, 10);
            assert_eq!(card(&reg, &next)["ready_now"], true);
        } else {
            assert!(reply_text(take(&reg, &proj, &b, "1")).contains(&next.id));
        }
        assert_eq!(row(&ledger, &first).closed.unwrap().how, "merged");
        assert_eq!(card(&reg, &first)["item_status"], "done");
        assert_ne!(card(&reg, &next)["waits_for"], "task");
    }
}

fn card(reg: &Mutex<Sessions>, task: &Task) -> serde_json::Value {
    let request = Request::Board(crate::api::BoardReq::BoardSnapshot);
    let Reply::BoardSnapshot { board } = reg.lock().unwrap().handle(request).unwrap() else {
        panic!()
    };
    board
        .cards
        .into_iter()
        .find(|c| c["id"] == task.id)
        .unwrap()
}
