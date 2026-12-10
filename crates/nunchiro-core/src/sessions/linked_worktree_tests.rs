//! Which project's verified-yes switch a session in a linked git worktree reads.
use super::*;
use crate::api::{AgentKind, Reply, Request, StartSession};
use crate::sessions::Sessions;
use serde_json::Value;
use std::{fs, process::Command};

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
            answers_with(&[&on(&[(&repo, true)])], &nhome, Some(root), wt),
            "{wt:?}"
        );
        assert!(!answers_with(
            &[&on(&[(&repo, false)])],
            &nhome,
            Some(root),
            wt
        ));
        assert!(!answers_with(&[&BTreeMap::new()], &nhome, Some(root), wt));
    }
    // A key that spells the repository's folder through a symlink still names it.
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&repo, &alias).unwrap();
    assert!(answers_with(
        &[&on(&[(&alias, true)])],
        &nhome,
        Some(root),
        &wt
    ));
    // Two spellings that disagree: off wins.
    assert!(!answers_with(
        &[&on(&[(&alias, true), (&repo, false)])],
        &nhome,
        Some(root),
        &wt
    ));
    // The repository itself reads only its own entry, as before.
    assert!(answers_with(
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &repo
    ));
    assert!(!answers_with(
        &[&on(&[(&wt, true)])],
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
        &[&on(&[(&repo, true), (&wt, false)])],
        &nhome,
        Some(root),
        &wt
    ));
    assert!(answers_with(
        &[&on(&[(&repo, false), (&wt, true)])],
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
    assert!(!answers_with(&[&answers], &nhome, Some(root), &plain));
    assert!(!answers_with(&[&answers], &nhome, Some(root), &other));
    // A subfolder of a linked worktree is not the worktree.
    let wt = worktree(&repo, &root.join("wt"));
    fs::create_dir_all(wt.join("sub")).unwrap();
    assert!(!answers_with(
        &[&answers],
        &nhome,
        Some(root),
        &wt.join("sub")
    ));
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
    assert!(!answers_with(&[&answers], &nhome, Some(&nhome), &bare_wt));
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
    assert!(!answers_with(&[&answers], &nhome, Some(root), &spoof));
    // A hand-made admin folder with no back-pointer, or one that names another folder.
    let fake = repo.join(".git/worktrees/fake");
    fs::create_dir_all(&fake).unwrap();
    fs::write(fake.join("commondir"), "../..\n").unwrap();
    fs::write(spoof.join(".git"), format!("gitdir: {}\n", fake.display())).unwrap();
    assert!(!answers_with(&[&answers], &nhome, Some(root), &spoof));
    fs::write(
        fake.join("gitdir"),
        format!("{}\n", wt.join(".git").display()),
    )
    .unwrap();
    assert!(!answers_with(&[&answers], &nhome, Some(root), &spoof));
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
    assert!(!answers_with(&[&answers], &nhome, Some(root), &spoof));
    // The same admin folder with a matching back-pointer and `commondir` is git's own linkage.
    fs::write(fake.join("commondir"), "../..\n").unwrap();
    assert!(answers_with(&[&answers], &nhome, Some(root), &spoof));
    // An oversized `.git` file is not read.
    fs::write(
        spoof.join(".git"),
        format!("gitdir: {}{}\n", fake.display(), "/".repeat(5000)),
    )
    .unwrap();
    assert!(!answers_with(&[&answers], &nhome, Some(root), &spoof));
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
    assert!(!answers_with(&[&answers], &nhome, Some(root), &linked));
    assert!(answers_with(&[&answers], &nhome, Some(root), &wt));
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
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &in_home
    ));
    let home_repo = init_repo(&team_home.join("repo"));
    let out_wt = worktree(&home_repo, &root.join("out-wt"));
    assert!(!answers_with(
        &[&on(&[(&home_repo, true)])],
        &nhome,
        Some(root),
        &out_wt
    ));
    // The user's home folder as the worktree or as the parent; an unknown user home inherits nothing.
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    assert!(answers_with(&[&answers], &nhome, Some(root), &wt));
    assert!(!answers_with(&[&answers], &nhome, Some(&wt), &wt));
    assert!(!answers_with(&[&answers], &nhome, Some(&repo), &wt));
    assert!(!answers_with(&[&answers], &nhome, None, &wt));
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
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &second
    ));
    assert!(!answers_with(
        &[&on(&[(&first, true)])],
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
    assert!(!answers_with(&[&answers], &nhome, Some(root), &chained));
}

/// A core with the fake ACP agent approved and `settings` as its settings.json.
fn acp_core(root: &Path, settings: Value) -> Sessions {
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py");
    let entry = format!(
        "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\n",
        fixture.display().to_string(),
        root.join("agent.log").display().to_string()
    );
    fs::write(home.join("agents.toml"), entry).unwrap();
    fs::write(home.join("settings.json"), settings.to_string()).unwrap();
    let view = crate::approval::agent_status(&home, "fake").unwrap();
    crate::approval::grant_agent(&home, "fake", &view.hash).unwrap();
    Sessions::open(&home).unwrap()
}
/// An ACP seat in `project` that asks permission once its first turn ended; its id and the agent's log.
fn acp_start(core: &mut Sessions, root: &Path, project: &Path) -> (String, PathBuf) {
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
    assert_eq!(seat.project, project, "the seat runs under its own folder");
    prompt(core, &seat.id, "later");
    (seat.id, root.join("agent.log"))
}
fn prompt(core: &mut Sessions, id: &str, text: &str) {
    let prompt = Request::AgentPrompt {
        id: id.into(),
        text: text.into(),
    };
    core.handle(prompt).unwrap();
}
/// An ACP seat of the fake agent in `project`, with the verified-yes switch set on `repo` first, and its log.
fn acp_seat(
    root: &Path,
    repo: &Path,
    project: &Path,
    repo_on: bool,
) -> (Sessions, String, PathBuf) {
    let mut core = acp_core(root, serde_json::json!({}));
    if repo_on {
        let request = Request::PermissionAnswers {
            project: repo.to_path_buf(),
            on: true,
        };
        core.handle(request).unwrap();
    }
    let (id, log) = acp_start(&mut core, root, project);
    (core, id, log)
}
/// Until the agent got an answer to its permission ask (`Some(option)`) or a card waits for the owner (`None`).
fn ask_outcome(core: &mut Sessions, id: &str, log: &Path) -> Option<String> {
    let mut outcome = None;
    crate::sessions::tests::wait_for("the permission ask answered or queued", &mut || {
        let Ok(Reply::Snapshot { sessions, .. }) = core.handle(Request::List) else {
            return false;
        };
        core.flush_delivery().unwrap(); // the prompt waits for the handshake
        let answered = fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .find_map(|line| {
                let v: Value = serde_json::from_str(line).ok()?;
                v["result"]["outcome"]["optionId"]
                    .as_str()
                    .map(str::to_string)
            });
        if answered.is_some() || sessions.iter().any(|s| s.id == id && !s.pending.is_empty()) {
            outcome = Some(answered);
        }
        outcome.is_some()
    });
    outcome.unwrap()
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

/// The seat's first waiting card, once there is one.
fn card(core: &mut Sessions, id: &str) -> String {
    let mut item = None;
    crate::sessions::tests::wait_for("a waiting card", &mut || {
        let Ok(Reply::Snapshot { sessions, .. }) = core.handle(Request::List) else {
            return false;
        };
        core.flush_delivery().unwrap();
        item = sessions
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.pending.first())
            .map(|d| d.id.clone());
        item.is_some()
    });
    item.unwrap()
}
/// What a session caller in `project` gets for allow-once on `item`.
fn agent_allows(core: &Sessions, id: &str, project: &Path, item: String) -> Result<(), String> {
    let caller = crate::grants::Caller {
        id: id.into(),
        project: project.to_path_buf(),
    };
    let answer = Request::Answer {
        item,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: false,
    };
    core.check_agent(&caller, &answer)
}
const DISABLED: &str = "permission_answers_disabled";

#[test]
fn old_permission_answers_setting_loads_as_both_new_meanings() {
    let dir = scratch("old-setting");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let mut core = acp_core(
        root,
        serde_json::json!({"permission_answers": {project.to_str().unwrap(): true}}),
    );
    let (id, log) = acp_start(&mut core, root, &project);
    let auto = ask_outcome(&mut core, &id, &log);
    // An elicitation is never auto-allowed: it waits as a card an agent may answer.
    prompt(&mut core, &id, "elicit");
    let item = card(&mut core, &id);
    let answered = agent_allows(&core, &id, &project, item);
    let _ = core.close(&id, true, true);
    assert_eq!(
        auto.as_deref(),
        Some("once"),
        "the ACP seat's ask is auto-allowed"
    );
    assert_ne!(
        answered,
        Err(DISABLED.into()),
        "an agent may still answer the project's cards"
    );
}

#[test]
fn agent_answers_off_blocks_card_answering_but_not_acp_auto() {
    let dir = scratch("agent-off");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let key = project.to_str().unwrap();
    let settings =
        serde_json::json!({"permission_answers": {key: true}, "agent_answers": {key: false}});
    let mut core = acp_core(root, settings);
    let (id, log) = acp_start(&mut core, root, &project);
    let auto = ask_outcome(&mut core, &id, &log);
    prompt(&mut core, &id, "elicit");
    let item = card(&mut core, &id);
    let answered = agent_allows(&core, &id, &project, item);
    let _ = core.close(&id, true, true);
    assert_eq!(
        auto.as_deref(),
        Some("once"),
        "the ACP auto-allow is its own setting"
    );
    assert_eq!(answered, Err(DISABLED.into()));
}

#[test]
fn acp_auto_off_queues_card_but_agent_may_still_answer() {
    let dir = scratch("acp-off");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let mut core = acp_core(
        root,
        serde_json::json!({"agent_answers": {project.to_str().unwrap(): true}}),
    );
    let (id, log) = acp_start(&mut core, root, &project);
    let auto = ask_outcome(&mut core, &id, &log);
    let item = card(&mut core, &id);
    let answered = agent_allows(&core, &id, &project, item);
    let _ = core.close(&id, true, true);
    assert_eq!(auto, None, "the ask waits as a card");
    assert_ne!(
        answered,
        Err(DISABLED.into()),
        "card answering is its own setting"
    );
}

/// ACP seats cannot start in Home at all, so this checks the refresh pass's own condition.
#[test]
fn acp_auto_never_applies_in_home() {
    let dir = scratch("acp-home");
    let root = &dir.0;
    let team_home = crate::team::Team::open(&root.join("home")).home();
    fs::create_dir_all(&team_home).unwrap();
    let team_home = fs::canonicalize(team_home).unwrap();
    // On for the Home folder itself, and for a repository outside it whose linked worktree lies inside it.
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &team_home.join("wt"));
    let (home_key, repo_key) = (team_home.to_str().unwrap(), repo.to_str().unwrap());
    let core = acp_core(
        root,
        serde_json::json!({"permission_answers": {home_key: true, repo_key: true}}),
    );
    let auto = |folder: &Path| {
        crate::sessions::refresh::acp_auto_allow(&core.settings, &core.home, folder)
    };
    assert!(auto(&repo), "outside Home the switch applies");
    assert!(!auto(&team_home));
    assert!(!auto(&team_home.join("notes")));
    assert!(!auto(&wt));
}

#[test]
fn permission_answers_input_name_still_accepted() {
    let dir = scratch("input-name");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let key = project.to_str().unwrap();
    // The window's toggle and the CLI send the old request name; it sets both meanings, an explicit off included.
    let request: Request = serde_json::from_value(
        serde_json::json!({"op": "permission_answers", "project": key, "on": true}),
    )
    .unwrap();
    let mut core = acp_core(root, serde_json::json!({"agent_answers": {key: false}}));
    core.handle(request).unwrap();
    let file: Value =
        serde_json::from_slice(&fs::read(root.join("home/settings.json")).unwrap()).unwrap();
    assert_eq!(file["permission_answers"][key], true, "{file}");
    assert_eq!(file["agent_answers"][key], true, "{file}");
    // A file that never held the new key keeps the old shape, which an older core can still read.
    let other = init_repo(&root.join("other"));
    let off = Request::PermissionAnswers {
        project: other.clone(),
        on: false,
    };
    let dir2 = scratch("input-name-2");
    let mut core2 = acp_core(&dir2.0, serde_json::json!({}));
    core2.handle(off).unwrap();
    let file: Value =
        serde_json::from_slice(&fs::read(dir2.0.join("home/settings.json")).unwrap()).unwrap();
    assert_eq!(
        file["permission_answers"][other.to_str().unwrap()],
        false,
        "{file}"
    );
    assert!(file.get("agent_answers").is_none(), "{file}");
    // An older peer core's forwarded caller still names the flag `permission_answers`, and this core still sends it so.
    let caller: crate::machines::Caller = serde_json::from_value(
        serde_json::json!({"id": "peer", "project": key, "permission_answers": true}),
    )
    .unwrap();
    assert!(caller.permission_answers);
    assert_eq!(
        serde_json::to_value(&caller).unwrap()["permission_answers"],
        true
    );
}

#[test]
fn remote_caller_answers_use_exact_paths() {
    let dir = scratch("remote-exact");
    let root = &dir.0;
    let nhome = root.join("nhome");
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let mut settings = crate::sessions::Settings::default();
    settings.permission_answers.insert(repo.clone(), true);
    // A local session in the worktree inherits; a remote caller naming that folder does not, even though the folder
    // exists here: a peer's path may name other contents on this disk.
    assert!(settings.agent_answers_on(&nhome, &wt));
    assert!(!settings.agent_answers_exact(&wt));
    // The exact folder's own entries still count, the old key included, and `agent_answers` wins.
    assert!(settings.agent_answers_exact(&repo));
    settings.agent_answers.insert(repo.clone(), false);
    assert!(!settings.agent_answers_exact(&repo));
    settings.agent_answers.insert(wt.clone(), true);
    assert!(settings.agent_answers_exact(&wt));
}
