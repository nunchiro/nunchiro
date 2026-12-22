//! Worktree session launch timeout budget and failed-start rollback cleanup.
use super::*;
use std::{cell::RefCell, rc::Rc, time::Duration};

fn init_repo(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    git_ok(dir, &["init", "-q", "-b", "main"]);
    fs::write(dir.join("readme.txt"), "hello\n").unwrap();
    git_ok(dir, &["add", "readme.txt"]);
    git_ok(dir, &["commit", "-q", "-m", "init"]);
    fs::canonicalize(dir).unwrap()
}

fn git_ok(dir: &Path, args: &[&str]) -> String {
    let mut cmd = crate::process::command("git");
    cmd.arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args);
    for key in crate::process::FIXTURE_SCRUB {
        cmd.env_remove(key);
    }
    let out = crate::process::output(cmd, Duration::from_secs(10)).unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn worktree_shell_start(project: &Path) -> StartSession {
    StartSession {
        account: None,
        kind: AgentKind::Shell,
        project: project.to_path_buf(),
        worktree: true,
        label: String::new(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    }
}

#[test]
fn worktree_start_survives_a_slow_checkout() {
    let home = scratch("wt-start-slow");
    let repo = init_repo(&home.join("repo"));
    let observed = Rc::new(RefCell::new(None::<(Vec<String>, Duration)>));
    let seen = Rc::clone(&observed);
    ON_WORKTREE_ADD.set(Some(Box::new(move |_project, args, timeout| {
        *seen.borrow_mut() = Some((args.iter().map(|s| (*s).to_string()).collect(), timeout));
        None
    })));

    let core = Sessions::open(&home)
        .unwrap()
        .with_user_home(&home.join("user"));
    let launch = core
        .launch(worktree_shell_start(&repo))
        .prepare()
        .expect("worktree launch should prepare cleanly");

    let (args, timeout) = observed
        .borrow_mut()
        .take()
        .expect("launch must invoke worktree add");
    assert_eq!(
        timeout, GIT_WORKTREE_ADD,
        "launch worktree add must use GIT_WORKTREE_ADD (30s)"
    );
    assert!(
        timeout > GIT_WORKTREE,
        "launch worktree add timeout ({timeout:?}) must exceed standard GIT_WORKTREE ({GIT_WORKTREE:?}) to survive >10s checkouts"
    );
    assert_eq!(&args[..3], ["worktree", "add", "-b"]);
    assert!(launch.cwd.is_dir(), "worktree folder should exist");

    drop(launch);
    let _ = fs::remove_dir_all(home);
}

#[test]
fn worktree_start_bounds_stay_under_the_start_reply_wait() {
    assert_eq!(
        GIT_WORKTREE,
        Duration::from_secs(10),
        "standard GIT_WORKTREE must remain 10s for reads, remove, and standalone operations"
    );
    assert_eq!(
        GIT_WORKTREE_ADD,
        Duration::from_secs(30),
        "GIT_WORKTREE_ADD must be 30s"
    );

    let start_req = Request::Session(SessionReq::Start {
        session: StartSession {
            kind: AgentKind::Codex,
            ..worktree_shell_start(Path::new("/tmp"))
        },
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    });
    let start_reply_wait = crate::server::wait::reply_wait(&start_req);
    assert_eq!(start_reply_wait, Duration::from_secs(120));

    // Worst-case `--worktree` Codex start — every bounded step counted explicitly:
    // 1. Pre-add git prep reads (shared deadline: origin_default + base-branch discovery + branch pre-check)
    // 2. `git worktree add` (`GIT_WORKTREE_ADD`)
    // 3. Agent `--version` probe (`VERSION_WAIT`)
    // 4. `diff::start` (shared deadline across its 3 read-only git calls: `diff::START_BUDGET`)
    // 5. Codex start hook check (`outward::CODEX_ASK_DEADLINE`)
    // 6. Checkout keys / read-only Seatbelt discovery (shared deadline: `launch::CHECKOUT_KEYS_BUDGET`)
    // 7. Holder hello (`holder::HELLO_WAIT`)
    // 8. Record-only adopt (`git worktree list`: `GIT_WORKTREE`)
    let ssh_limit = Duration::from_secs(115);
    let worst_case = start_worktree::GIT_PREP_BUDGET
        + GIT_WORKTREE_ADD
        + VERSION_WAIT
        + crate::diff::START_BUDGET
        + crate::outward::CODEX_ASK_DEADLINE
        + launch::CHECKOUT_KEYS_BUDGET
        + crate::holder::HELLO_WAIT
        + GIT_WORKTREE;
    assert_eq!(worst_case, Duration::from_secs(103));
    assert!(
        worst_case <= ssh_limit,
        "worst-case worktree start bound ({worst_case:?}) must stay within ssh_limit ({ssh_limit:?})"
    );
    assert!(
        worst_case < start_reply_wait,
        "worst-case worktree start bound ({worst_case:?}) must stay strictly below START_REPLY_WAIT ({start_reply_wait:?})"
    );

    // Verify an exhausted shared prep deadline fails cleanly before running git reads.
    let home = scratch("wt-start-prep-budget");
    let repo = init_repo(&home.join("repo"));
    let err = start_worktree::target(&repo, &home.join("wt"), std::time::Instant::now())
        .expect_err("exhausted prep deadline must return a clean timeout error");
    assert!(err.contains("timed out"), "{err}");
    let _ = fs::remove_dir_all(home);
}

#[test]
fn failed_worktree_start_leaves_no_folder_and_no_branch() {
    let home = scratch("wt-start-rollback");
    let repo = init_repo(&home.join("repo"));
    git_ok(&repo, &["branch", "keep-me"]);
    git_ok(&repo, &["branch", "nunchiro/preexisting"]);

    let core = Sessions::open(&home)
        .unwrap()
        .with_user_home(&home.join("user"));

    // 1. Rollback after `git worktree add` succeeded and a later start step failed (uncommitted drop).
    let launch = core.launch(worktree_shell_start(&repo)).prepare().unwrap();
    let cwd = launch.cwd.clone();
    let created_branch = format!("nunchiro/{}", cwd.file_name().unwrap().to_string_lossy());
    assert!(cwd.is_dir(), "worktree folder should exist before rollback");
    assert!(
        !git_ok(&repo, &["branch", "--list", &created_branch])
            .trim()
            .is_empty(),
        "created branch should exist before rollback"
    );
    drop(launch);

    assert!(!cwd.exists(), "rollback must remove the worktree folder");
    assert!(
        git_ok(&repo, &["branch", "--list", &created_branch])
            .trim()
            .is_empty(),
        "rollback must delete the created branch {created_branch}"
    );

    // 2. Rollback after a partial `git worktree add` failure (branch + unregistered partial folder left on disk).
    let partial_cwd = Rc::new(RefCell::new(PathBuf::new()));
    let partial_branch = Rc::new(RefCell::new(String::new()));
    let pc = Rc::clone(&partial_cwd);
    let pb = Rc::clone(&partial_branch);
    ON_WORKTREE_ADD.set(Some(Box::new(move |project, args, _timeout| {
        let branch = args[3];
        let dir = PathBuf::from(args[5]);
        let base = args[6];
        git_ok(project, &["branch", branch, base]);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("partial.tmp"), "incomplete").unwrap();
        *pc.borrow_mut() = dir;
        *pb.borrow_mut() = branch.to_string();
        Some(Err("command timed out after 30000 ms".into()))
    })));
    let err = core
        .launch(worktree_shell_start(&repo))
        .prepare()
        .err()
        .expect("simulated partial timeout must fail prepare");
    assert!(err.contains("worktree start failed"), "{err}");
    let p_cwd = partial_cwd.borrow().clone();
    let p_branch = partial_branch.borrow().clone();
    assert!(
        !p_cwd.exists(),
        "partial worktree folder {} must be removed on rollback",
        p_cwd.display()
    );
    assert!(
        git_ok(&repo, &["branch", "--list", &p_branch])
            .trim()
            .is_empty(),
        "branch {p_branch} created before partial failure must be deleted on rollback"
    );

    // 3. A pre-existing branch with the same `nunchiro/<id>` name is never deleted by rollback.
    git_ok(&repo, &["branch", "nunchiro/deadbeef"]);
    let mut colliding = core.launch(worktree_shell_start(&repo));
    colliding.project = repo.clone();
    colliding.id = "deadbeef-0000-0000-0000-000000000000".into();
    let err = colliding
        .prepare_worktree()
        .expect_err("colliding pre-existing branch must fail worktree add");
    assert!(err.contains("worktree start failed"), "{err}");
    drop(colliding);

    for preserved in [
        "main",
        "keep-me",
        "nunchiro/preexisting",
        "nunchiro/deadbeef",
    ] {
        assert!(
            !git_ok(&repo, &["branch", "--list", preserved])
                .trim()
                .is_empty(),
            "rollback must preserve pre-existing branch {preserved}"
        );
    }

    let _ = fs::remove_dir_all(home);
}

#[test]
fn rollback_removes_locked_worktree_registration_and_branch() {
    let home = scratch("wt-start-locked-rollback");
    let repo = init_repo(&home.join("repo"));
    let core = Sessions::open(&home)
        .unwrap()
        .with_user_home(&home.join("user"));

    let launch = core.launch(worktree_shell_start(&repo)).prepare().unwrap();
    let cwd = launch.cwd.clone();
    let wt_name = cwd.file_name().unwrap().to_string_lossy().into_owned();
    let created_branch = format!("nunchiro/{wt_name}");
    let admin_dir = repo.join(".git").join("worktrees").join(&wt_name);
    assert!(
        admin_dir.is_dir(),
        "worktree registration {} must exist before rollback",
        admin_dir.display()
    );
    // Simulate an interrupted `git worktree add` that leaves a `locked` file ("initializing").
    fs::write(admin_dir.join("locked"), "initializing\n").unwrap();

    drop(launch);

    assert!(
        !cwd.exists(),
        "rollback must remove locked worktree folder {}",
        cwd.display()
    );
    assert!(
        !admin_dir.exists(),
        "rollback must remove locked worktree registration {}",
        admin_dir.display()
    );
    assert!(
        git_ok(&repo, &["branch", "--list", &created_branch])
            .trim()
            .is_empty(),
        "rollback must delete created branch {created_branch} after clearing locked registration"
    );

    // Also cover a locked registration whose working folder is already absent.
    let launch_missing = core.launch(worktree_shell_start(&repo)).prepare().unwrap();
    let missing_cwd = launch_missing.cwd.clone();
    let missing_name = missing_cwd
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let missing_branch = format!("nunchiro/{missing_name}");
    let missing_admin = repo.join(".git").join("worktrees").join(&missing_name);
    fs::write(missing_admin.join("locked"), "initializing\n").unwrap();
    fs::remove_dir_all(&missing_cwd).unwrap();

    drop(launch_missing);

    assert!(
        !missing_admin.exists(),
        "rollback must clear locked registration {} even when folder is already absent",
        missing_admin.display()
    );
    assert!(
        git_ok(&repo, &["branch", "--list", &missing_branch])
            .trim()
            .is_empty(),
        "rollback must delete created branch {missing_branch} after clearing absent locked registration"
    );

    let _ = fs::remove_dir_all(home);
}

#[test]
fn rollback_preserves_unrelated_absent_worktree_registration() {
    let home = scratch("wt-start-preserve-other");
    let repo = init_repo(&home.join("repo"));
    let other_dir = home.join("other-wt");
    git_ok(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "other-branch",
            &other_dir.to_string_lossy(),
            "HEAD",
        ],
    );
    let other_admin = repo.join(".git").join("worktrees").join("other-wt");
    assert!(
        other_admin.is_dir(),
        "unrelated worktree registration must exist before unmount"
    );
    // Simulate an unmounted or temporarily absent unrelated worktree directory.
    fs::remove_dir_all(&other_dir).unwrap();
    assert!(
        other_admin.is_dir(),
        "unrelated absent worktree registration must exist before rollback"
    );

    // Trigger a failed start rollback for a different session whose partial folder is unregistered
    // (causing the first `git worktree remove` to fail and enter the fallback cleanup path).
    ON_WORKTREE_ADD.set(Some(Box::new(move |project, args, _timeout| {
        let branch = args[3];
        let dir = PathBuf::from(args[5]);
        let base = args[6];
        git_ok(project, &["branch", branch, base]);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("partial.tmp"), "incomplete").unwrap();
        Some(Err("command timed out after 30000 ms".into()))
    })));
    let core = Sessions::open(&home)
        .unwrap()
        .with_user_home(&home.join("user"));
    let err = core
        .launch(worktree_shell_start(&repo))
        .prepare()
        .err()
        .expect("simulated partial timeout must fail prepare");
    assert!(err.contains("worktree start failed"), "{err}");

    assert!(
        other_admin.is_dir(),
        "rollback must not prune unrelated absent worktree registration {}",
        other_admin.display()
    );

    let _ = fs::remove_dir_all(home);
}

#[test]
fn checkout_keys_budget_fails_closed_when_exhausted() {
    let home = scratch("wt-checkout-keys-budget");
    let repo = init_repo(&home.join("repo"));
    let mut wt_paths = Vec::new();
    for i in 1..=3 {
        let wt = home.join(format!("wt-{i}"));
        git_ok(
            &repo,
            &[
                "worktree",
                "add",
                "-b",
                &format!("open-task-{i}"),
                &wt.to_string_lossy(),
                "HEAD",
            ],
        );
        wt_paths.push(fs::canonicalize(&wt).unwrap());
    }
    let missing_wt = home.join("deleted-wt");

    let ledger = crate::ledger::Ledger::open(&home);
    for (idx, wt) in wt_paths.iter().enumerate() {
        let (task, _) = ledger
            .make(
                &repo,
                None,
                &format!("Task {}", idx + 1),
                &[],
                false,
                idx as u64 + 1,
            )
            .unwrap();
        ledger.attach(&task.id, wt, idx as u64 + 10).unwrap();
    }
    let (missing_task, _) = ledger
        .make(&repo, None, "Deleted worktree task", &[], false, 20)
        .unwrap();
    ledger.attach(&missing_task.id, &missing_wt, 21).unwrap();

    let all = ledger.list().unwrap();
    let expired = std::time::Instant::now();

    // 1. Direct helper fails closed when shared budget is exhausted instead of dropping unread keys.
    let err = crate::ledger::open_worktree_keys_within(&all, expired)
        .expect_err("exhausted checkout-keys budget must fail closed on open worktrees");
    assert!(err.contains("timed out"), "{err}");

    let mut core = Sessions::open(&home)
        .unwrap()
        .with_user_home(&home.join("user"));
    let writer_start = StartSession {
        kind: AgentKind::Codex,
        worktree: false,
        ..worktree_shell_start(&repo)
    };

    // 2. Writer `prepare_checkout_keys_within` fails closed on exhausted budget.
    let mut writer = core.launch(writer_start.clone());
    writer.cwd = repo.clone();
    let err = writer
        .prepare_checkout_keys_within(expired)
        .expect_err("writer prepare_checkout_keys_within must fail closed on exhausted budget");
    assert!(err.contains("timed out"), "{err}");
    assert!(
        writer.worktree_keys.is_empty(),
        "failed prepare_checkout_keys_within must not populate partial worktree keys"
    );

    // 3. Read-only Seatbelt path also shares the budget and fails closed on exhaustion.
    core.quit_settings(crate::api::LifetimePatch {
        features: Some(BTreeMap::from([(
            crate::sandbox::SEATBELT_FEATURE.into(),
            serde_json::json!("on"),
        )])),
        ..Default::default()
    })
    .unwrap();
    let mut reader = core.launch(writer_start.clone());
    reader.cwd = repo.clone();
    reader.read_only = true;
    let err = reader
        .prepare_checkout_keys_within(expired)
        .expect_err("read-only prepare_checkout_keys_within must fail closed on exhausted budget");
    assert!(err.contains("timed out"), "{err}");
    assert!(
        reader.readonly_sandbox.is_none(),
        "failed read-only discovery must not attach an incomplete sandbox spec"
    );

    // 4. With a live budget, non-timeout errors (deleted worktree folder) are still skipped while
    //    real open-task worktrees are all resolved.
    let mut live_writer = core.launch(writer_start);
    live_writer.cwd = repo.clone();
    live_writer
        .prepare_checkout_keys()
        .expect("live budget should succeed and skip non-timeout deleted worktree errors");
    assert!(live_writer.checkout_key.as_ref().is_some_and(Result::is_ok));
    for wt in &wt_paths {
        assert!(
            live_writer.worktree_keys.contains_key(wt),
            "live budget must resolve open worktree {}",
            wt.display()
        );
    }
    assert!(
        !live_writer.worktree_keys.contains_key(&missing_wt),
        "deleted worktree folder must be skipped without failing start"
    );

    let _ = fs::remove_dir_all(home);
}

/// A busy Mac can take over 5 s for one git read. The start has `CHECKOUT_KEYS_BUDGET` for all its reads, so one slow
/// read that still fits in it does not refuse the start.
#[test]
fn a_slow_checkout_read_may_use_the_whole_budget() {
    use std::os::unix::fs::OpenOptionsExt;
    let home = scratch("wt-checkout-keys-slow");
    let repo = init_repo(&home.join("repo"));
    // The repository's config includes a pipe: every git here waits until something opens it for writing.
    let pipe = home.join("slow-config");
    let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    git_ok(&repo, &["config", "include.path", pipe.to_str().unwrap()]);

    let mut launch = Sessions::open(&home).unwrap().launch(StartSession {
        kind: AgentKind::Codex,
        worktree: false,
        ..worktree_shell_start(&repo)
    });
    launch.cwd = repo.clone();
    let done = std::sync::atomic::AtomicBool::new(false);
    let prepared = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(5500));
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                // Refused while no git has it open; each opening and closing lets one waiting git go on.
                let _ = fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&pipe);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let prepared = launch.prepare_checkout_keys();
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        prepared
    });
    prepared.expect("a read of 5.5 s fits the 10 s budget");
    assert!(launch.checkout_key.as_ref().is_some_and(Result::is_ok));
    let _ = fs::remove_dir_all(home);
}
