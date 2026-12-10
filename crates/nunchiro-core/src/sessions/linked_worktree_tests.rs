//! Which project's verified-yes switch a session in a linked git worktree reads.
use super::*;
use crate::api::{AgentKind, Reply, Request, StartSession};
use crate::sessions::Sessions;
use serde_json::Value;
use std::{fs, process::Command, time::Duration, time::Instant};

/// A scratch folder removed when the test ends.
struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn scratch(name: &str) -> Dir {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("linked-wt-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    Dir(fs::canonicalize(dir).unwrap())
}
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
/// A repository with one commit at `dir`.
fn init_repo(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "init"]);
    fs::canonicalize(dir).unwrap()
}
/// A linked worktree of `repo` at `at`, made by git itself.
fn worktree(repo: &Path, at: &Path) -> PathBuf {
    git(
        repo,
        &["worktree", "add", "-q", "--detach", at.to_str().unwrap()],
    );
    fs::canonicalize(at).unwrap()
}
fn on(pairs: &[(&Path, bool)]) -> BTreeMap<PathBuf, bool> {
    pairs.iter().map(|(p, v)| (p.to_path_buf(), *v)).collect()
}

#[test]
fn linked_worktree_inherits_parent_permission_answers() {
    let dir = scratch("inherit");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    // Inside the repository's own folder too, as a scratch worktree often is.
    let inner = worktree(&repo, &repo.join("scratch/wt"));
    for wt in [&wt, &inner] {
        assert!(
            answers_with(&on(&[(&repo, true)]), &nhome, Some(root), wt),
            "{wt:?}"
        );
        assert!(!answers_with(
            &on(&[(&repo, false)]),
            &nhome,
            Some(root),
            wt
        ));
        assert!(!answers_with(&BTreeMap::new(), &nhome, Some(root), wt));
    }
    // A key that spells the repository's folder through a symlink still names it.
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&repo, &alias).unwrap();
    assert!(answers_with(
        &on(&[(&alias, true)]),
        &nhome,
        Some(root),
        &wt
    ));
    // Two spellings that disagree: off wins.
    assert!(!answers_with(
        &on(&[(&alias, true), (&repo, false)]),
        &nhome,
        Some(root),
        &wt
    ));
    // The repository itself reads only its own entry, as before.
    assert!(answers_with(
        &on(&[(&repo, true)]),
        &nhome,
        Some(root),
        &repo
    ));
    assert!(!answers_with(
        &on(&[(&wt, true)]),
        &nhome,
        Some(root),
        &repo
    ));
}

#[test]
fn exact_project_entry_wins_over_parent_answers() {
    let dir = scratch("exact");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    assert!(!answers_with(
        &on(&[(&repo, true), (&wt, false)]),
        &nhome,
        Some(root),
        &wt
    ));
    assert!(answers_with(
        &on(&[(&repo, false), (&wt, true)]),
        &nhome,
        Some(root),
        &wt
    ));
}

#[test]
fn unrelated_folder_does_not_inherit_answers() {
    let dir = scratch("unrelated");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let plain = root.join("plain");
    fs::create_dir_all(&plain).unwrap();
    let other = init_repo(&root.join("other"));
    let answers = on(&[(&repo, true), (root, true)]);
    assert!(!answers_with(&answers, &nhome, Some(root), &plain));
    assert!(!answers_with(&answers, &nhome, Some(root), &other));
    // A subfolder of a linked worktree is not the worktree.
    let wt = worktree(&repo, &root.join("wt"));
    fs::create_dir_all(wt.join("sub")).unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &wt.join("sub")));
    // A bare repository's worktree: its common folder is not a `.git` folder, so there is no checkout to read.
    let bare = root.join("bare.git");
    fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare"]);
    git(
        &repo,
        &["push", "-q", bare.to_str().unwrap(), "HEAD:refs/heads/main"],
    );
    let bare_wt = worktree(&bare, &root.join("bare-wt"));
    let answers = on(&[(&bare, true), (root, true)]);
    assert!(!answers_with(&answers, &nhome, Some(&nhome), &bare_wt));
}

#[test]
fn spoofed_gitfile_without_back_pointer_does_not_inherit() {
    let dir = scratch("spoof");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    let admin = fs::read_to_string(wt.join(".git")).unwrap();
    // A folder whose `.git` file copies a real worktree's: the admin folder's back-pointer names that worktree.
    let spoof = root.join("spoof");
    fs::create_dir_all(&spoof).unwrap();
    fs::write(spoof.join(".git"), &admin).unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &spoof));
    // A hand-made admin folder with no back-pointer, or one that names another folder.
    let fake = repo.join(".git/worktrees/fake");
    fs::create_dir_all(&fake).unwrap();
    fs::write(fake.join("commondir"), "../..\n").unwrap();
    fs::write(spoof.join(".git"), format!("gitdir: {}\n", fake.display())).unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &spoof));
    fs::write(
        fake.join("gitdir"),
        format!("{}\n", wt.join(".git").display()),
    )
    .unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &spoof));
    // A `commondir` that leads elsewhere.
    let other = init_repo(&root.join("other"));
    fs::write(
        fake.join("gitdir"),
        format!("{}\n", spoof.join(".git").display()),
    )
    .unwrap();
    fs::write(
        fake.join("commondir"),
        format!("{}\n", other.join(".git").display()),
    )
    .unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &spoof));
    // The same admin folder with a matching back-pointer and `commondir` is git's own linkage.
    fs::write(fake.join("commondir"), "../..\n").unwrap();
    assert!(answers_with(&answers, &nhome, Some(root), &spoof));
    // An oversized `.git` file is not read.
    fs::write(
        spoof.join(".git"),
        format!("gitdir: {}{}\n", fake.display(), "/".repeat(5000)),
    )
    .unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &spoof));
}

#[test]
fn symlinked_gitfile_does_not_inherit() {
    let dir = scratch("symlink");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    // Its `.git` is a symlink to a real worktree's `.git` file: every back-pointer check would match.
    let linked = root.join("linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(wt.join(".git"), linked.join(".git")).unwrap();
    assert!(!answers_with(&answers, &nhome, Some(root), &linked));
    assert!(answers_with(&answers, &nhome, Some(root), &wt));
}

#[test]
fn home_worktree_or_home_parent_does_not_inherit() {
    let dir = scratch("home");
    let root = &dir.0;
    let nhome = root.join("nhome");
    // The Nunchiro home's own folder (Home seats run there and below).
    let team_home = crate::team::Team::open(&nhome).home();
    fs::create_dir_all(&team_home).unwrap();
    let repo = init_repo(&root.join("repo"));
    let in_home = worktree(&repo, &team_home.join("wt"));
    assert!(!answers_with(
        &on(&[(&repo, true)]),
        &nhome,
        Some(root),
        &in_home
    ));
    let home_repo = init_repo(&team_home.join("repo"));
    let out_wt = worktree(&home_repo, &root.join("out-wt"));
    assert!(!answers_with(
        &on(&[(&home_repo, true)]),
        &nhome,
        Some(root),
        &out_wt
    ));
    // The user's home folder as the worktree or as the parent; an unknown user home inherits nothing.
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    assert!(answers_with(&answers, &nhome, Some(root), &wt));
    assert!(!answers_with(&answers, &nhome, Some(&wt), &wt));
    assert!(!answers_with(&answers, &nhome, Some(&repo), &wt));
    assert!(!answers_with(&answers, &nhome, None, &wt));
}

#[test]
fn worktree_of_worktree_does_not_chain() {
    let dir = scratch("chain");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let first = worktree(&repo, &root.join("first"));
    // A worktree added from inside a linked worktree belongs to the main checkout (git records it there), never to the
    // worktree it was added from.
    let second = worktree(&first, &root.join("second"));
    assert!(answers_with(
        &on(&[(&repo, true)]),
        &nhome,
        Some(root),
        &second
    ));
    assert!(!answers_with(
        &on(&[(&first, true)]),
        &nhome,
        Some(root),
        &second
    ));
    // A hand-made worktree that names a linked worktree as its repository: no second hop to the main checkout.
    let admin = first.join(".git/worktrees/chained");
    let chained = root.join("chained");
    fs::create_dir_all(&chained).unwrap();
    fs::write(
        chained.join(".git"),
        format!("gitdir: {}\n", admin.display()),
    )
    .unwrap();
    let answers = on(&[(&repo, true)]);
    assert!(!answers_with(&answers, &nhome, Some(root), &chained));
}

/// An ACP seat of the fake agent in `project`, with the verified-yes switch set on `repo` first, and its log.
fn acp_seat(
    root: &Path,
    repo: &Path,
    project: &Path,
    repo_on: bool,
) -> (Sessions, String, PathBuf) {
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let log = root.join("agent.log");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py");
    let entry = format!(
        "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\n",
        fixture.display().to_string(),
        log.display().to_string()
    );
    fs::write(home.join("agents.toml"), entry).unwrap();
    let view = crate::approval::agent_status(&home, "fake").unwrap();
    crate::approval::grant_agent(&home, "fake", &view.hash).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    if repo_on {
        let request = Request::PermissionAnswers {
            project: repo.to_path_buf(),
            on: true,
        };
        core.handle(request).unwrap();
    }
    let start = StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: project.to_path_buf(),
        worktree: false,
        label: String::new(),
        args: vec!["fake".into()],
        model: None,
        effort: None,
        resume: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let seat = core.start(&launch).unwrap();
    assert_eq!(
        seat.project, project,
        "the seat runs under the worktree's own path"
    );
    let prompt = Request::AgentPrompt {
        id: seat.id.clone(),
        text: "later".into(),
    };
    core.handle(prompt).unwrap();
    (core, seat.id, log)
}

/// Until the agent got an answer to its permission ask (`Some(option)`) or a card waits for the owner (`None`).
fn ask_outcome(core: &mut Sessions, id: &str, log: &Path) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let Ok(Reply::Snapshot { sessions, .. }) = core.handle(Request::List) else {
            panic!("no snapshot")
        };
        core.flush_delivery().unwrap(); // the prompt waits for the handshake
        assert!(
            Instant::now() < deadline,
            "the permission ask was neither answered nor queued: {:?} {}",
            sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| (&s.state, &s.problem)),
            fs::read_to_string(log).unwrap_or_default()
        );
        let answered = fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .find_map(|line| {
                let v: Value = serde_json::from_str(line).ok()?;
                v["result"]["outcome"]["optionId"]
                    .as_str()
                    .map(str::to_string)
            });
        if answered.is_some() {
            return answered;
        }
        if sessions.iter().any(|s| s.id == id && !s.pending.is_empty()) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn acp_auto_allow_in_linked_worktree_uses_parent_answers() {
    let dir = scratch("acp-auto");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let (mut core, id, log) = acp_seat(root, &repo, &wt, true);
    let outcome = ask_outcome(&mut core, &id, &log);
    let _ = core.close(&id, true, true);
    assert_eq!(
        outcome.as_deref(),
        Some("once"),
        "the repository's switch answers the worktree seat's ask"
    );
}

#[test]
fn answers_on_in_linked_worktree_uses_parent_answers() {
    let dir = scratch("answers-on");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    // Off while the ask arrives, so it waits as a card.
    let (mut core, id, log) = acp_seat(root, &repo, &wt, false);
    assert_eq!(ask_outcome(&mut core, &id, &log), None);
    let Ok(Reply::Snapshot { sessions, .. }) = core.handle(Request::List) else {
        panic!("no snapshot")
    };
    let item = sessions.iter().find(|s| s.id == id).unwrap().pending[0]
        .id
        .clone();
    let caller = crate::grants::Caller {
        id: id.clone(),
        project: wt.clone(),
    };
    let answer = Request::Answer {
        item,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: false,
    };
    let before = core.check_agent(&caller, &answer);
    core.handle(Request::PermissionAnswers {
        project: repo.clone(),
        on: true,
    })
    .unwrap();
    let after = core.check_agent(&caller, &answer);
    let _ = core.close(&id, true, true);
    assert_eq!(before.unwrap_err(), "permission_answers_disabled");
    assert_ne!(
        after,
        Err("permission_answers_disabled".into()),
        "the repository's switch is the worktree's"
    );
}
