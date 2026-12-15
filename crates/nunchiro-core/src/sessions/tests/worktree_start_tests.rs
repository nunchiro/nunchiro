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

    // Worst-case `--worktree` Codex start:
    // origin_default (10s) + 3 base-branch reads (start_worktree::READ) + branch pre-check (GIT_WORKTREE)
    // + git worktree add (GIT_WORKTREE_ADD) + --version (VERSION_WAIT) + Codex hook ask (CODEX_ASK_DEADLINE)
    // + holder hello (10s) + adopt worktree list (GIT_WORKTREE).
    let holder_hello = Duration::from_secs(10);
    let origin_default = Duration::from_secs(10);
    let worst_case = origin_default
        + start_worktree::READ * 3
        + GIT_WORKTREE
        + GIT_WORKTREE_ADD
        + VERSION_WAIT
        + crate::outward::CODEX_ASK_DEADLINE
        + holder_hello
        + GIT_WORKTREE;
    assert!(
        worst_case < start_reply_wait,
        "worst-case worktree start bound ({worst_case:?}) must stay strictly below START_REPLY_WAIT ({start_reply_wait:?})"
    );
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
