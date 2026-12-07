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
