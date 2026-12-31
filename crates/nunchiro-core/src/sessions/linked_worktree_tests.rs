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
/// The resolver as a session in `project` reads it: the layered maps, and its linked repository.
fn switch_on(layers: &Layers, nhome: &Path, user_home: Option<&Path>, project: &Path) -> bool {
    answers_with(
        layers,
        project,
        resolve(nhome, user_home, project).as_deref(),
    )
}
/// A Nunchiro home folder that exists, as a core's always does.
fn mkdir(dir: PathBuf) -> PathBuf {
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}
fn on(pairs: &[(&Path, bool)]) -> BTreeMap<PathBuf, bool> {
    pairs.iter().map(|(p, v)| (p.to_path_buf(), *v)).collect()
}

#[test]
fn linked_worktree_inherits_parent_permission_answers() {
    let dir = scratch("inherit");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    // Inside the repository's own folder too, as a scratch worktree often is.
    let inner = worktree(&repo, &repo.join("scratch/wt"));
    for wt in [&wt, &inner] {
        assert!(
            switch_on(&[&on(&[(&repo, true)])], &nhome, Some(root), wt),
            "{wt:?}"
        );
        assert!(!switch_on(
            &[&on(&[(&repo, false)])],
            &nhome,
            Some(root),
            wt
        ));
        assert!(!switch_on(&[&BTreeMap::new()], &nhome, Some(root), wt));
    }
    // The repository itself reads only its own entry, as before.
    assert!(switch_on(
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &repo
    ));
    assert!(!switch_on(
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
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    assert!(!switch_on(
        &[&on(&[(&repo, true), (&wt, false)])],
        &nhome,
        Some(root),
        &wt
    ));
    assert!(switch_on(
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
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let plain = root.join("plain");
    fs::create_dir_all(&plain).unwrap();
    let other = init_repo(&root.join("other"));
    let answers = on(&[(&repo, true), (root, true)]);
    assert!(!switch_on(&[&answers], &nhome, Some(root), &plain));
    assert!(!switch_on(&[&answers], &nhome, Some(root), &other));
    // A subfolder of a linked worktree is not the worktree.
    let wt = worktree(&repo, &root.join("wt"));
    fs::create_dir_all(wt.join("sub")).unwrap();
    assert!(!switch_on(&[&answers], &nhome, Some(root), &wt.join("sub")));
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
    assert!(!switch_on(&[&answers], &nhome, Some(&nhome), &bare_wt));
}

#[test]
fn spoofed_gitfile_without_back_pointer_does_not_inherit() {
    let dir = scratch("spoof");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    let admin = fs::read_to_string(wt.join(".git")).unwrap();
    // A folder whose `.git` file copies a real worktree's: the admin folder's back-pointer names that worktree.
    let spoof = root.join("spoof");
    fs::create_dir_all(&spoof).unwrap();
    fs::write(spoof.join(".git"), &admin).unwrap();
    assert!(!switch_on(&[&answers], &nhome, Some(root), &spoof));
    // A hand-made admin folder with no back-pointer, or one that names another folder.
    let fake = repo.join(".git/worktrees/fake");
    fs::create_dir_all(&fake).unwrap();
    fs::write(fake.join("commondir"), "../..\n").unwrap();
    fs::write(spoof.join(".git"), format!("gitdir: {}\n", fake.display())).unwrap();
    assert!(!switch_on(&[&answers], &nhome, Some(root), &spoof));
    fs::write(
        fake.join("gitdir"),
        format!("{}\n", wt.join(".git").display()),
    )
    .unwrap();
    assert!(!switch_on(&[&answers], &nhome, Some(root), &spoof));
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
    assert!(!switch_on(&[&answers], &nhome, Some(root), &spoof));
    // The same admin folder with a matching back-pointer and `commondir` is git's own linkage.
    fs::write(fake.join("commondir"), "../..\n").unwrap();
    assert!(switch_on(&[&answers], &nhome, Some(root), &spoof));
    // An oversized `.git` file is not read.
    fs::write(
        spoof.join(".git"),
        format!("gitdir: {}{}\n", fake.display(), "/".repeat(5000)),
    )
    .unwrap();
    assert!(!switch_on(&[&answers], &nhome, Some(root), &spoof));
}

#[test]
fn symlinked_gitfile_does_not_inherit() {
    let dir = scratch("symlink");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    // Its `.git` is a symlink to a real worktree's `.git` file, whose admin folder names that worktree back. Followed,
    // the link would make this folder pass as that worktree.
    let linked = root.join("linked");
    fs::create_dir_all(&linked).unwrap();
    std::os::unix::fs::symlink(wt.join(".git"), linked.join(".git")).unwrap();
    assert!(!switch_on(&[&answers], &nhome, Some(root), &linked));
    assert!(switch_on(&[&answers], &nhome, Some(root), &wt));
}

#[test]
fn home_worktree_or_home_parent_does_not_inherit() {
    let dir = scratch("home");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    // The Home seats folder (Home seats run there and below).
    let team_home = crate::team::Team::open(&nhome).home();
    fs::create_dir_all(&team_home).unwrap();
    let repo = init_repo(&root.join("repo"));
    let in_home = worktree(&repo, &team_home.join("wt"));
    assert!(!switch_on(
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &in_home
    ));
    let home_repo = init_repo(&team_home.join("repo"));
    let out_wt = worktree(&home_repo, &root.join("out-wt"));
    assert!(!switch_on(
        &[&on(&[(&home_repo, true)])],
        &nhome,
        Some(root),
        &out_wt
    ));
    // The user's home folder as the worktree or as the parent; an unknown user home inherits nothing.
    let wt = worktree(&repo, &root.join("wt"));
    let answers = on(&[(&repo, true)]);
    assert!(switch_on(&[&answers], &nhome, Some(root), &wt));
    assert!(!switch_on(&[&answers], &nhome, Some(&wt), &wt));
    assert!(!switch_on(&[&answers], &nhome, Some(&repo), &wt));
    assert!(!switch_on(&[&answers], &nhome, None, &wt));
}

#[test]
fn worktree_of_worktree_does_not_chain() {
    let dir = scratch("chain");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let first = worktree(&repo, &root.join("first"));
    // A worktree added from inside a linked worktree belongs to the main checkout (git records it there), never to the
    // worktree it was added from.
    let second = worktree(&first, &root.join("second"));
    assert!(switch_on(
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &second
    ));
    assert!(!switch_on(
        &[&on(&[(&first, true)])],
        &nhome,
        Some(root),
        &second
    ));
    // Two hops made by git: a worktree added from `second` is recorded in the main checkout too.
    let third = worktree(&second, &root.join("third"));
    assert!(switch_on(
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &third
    ));
    let middle_on = on(&[(&first, true), (&second, true)]);
    assert!(!switch_on(&[&middle_on], &nhome, Some(root), &third));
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
/// An ACP seat in `project` without a queued permission prompt.
fn acp_open(core: &mut Sessions, project: &Path) -> String {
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
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let seat = core.start(&launch).unwrap();
    assert_eq!(seat.project, project, "the seat runs under its own folder");
    seat.id
}
/// An ACP seat in `project` that asks permission once its first turn ended; its id and the agent's log.
fn acp_start(core: &mut Sessions, root: &Path, project: &Path) -> (String, PathBuf) {
    let id = acp_open(core, project);
    prompt(core, &id, "later");
    (id, root.join("agent.log"))
}
fn prompt(core: &mut Sessions, id: &str, text: &str) {
    let prompt = Request::Session(crate::api::SessionReq::AgentPrompt {
        id: id.into(),
        text: text.into(),
    });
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
        let request = Request::Permission(crate::api::PermissionReq::PermissionAnswers {
            project: repo.to_path_buf(),
            on: true,
        });
        core.handle(request).unwrap();
    }
    let (id, log) = acp_start(&mut core, root, project);
    (core, id, log)
}
/// Until the agent got an answer to its permission ask (`Some(option)`) or a card waits for the owner (`None`).
fn ask_outcome(core: &mut Sessions, id: &str, log: &Path) -> Option<String> {
    let mut outcome = None;
    crate::sessions::tests::wait_for("the permission ask answered or queued", &mut || {
        let Ok(Reply::Snapshot { sessions, .. }) =
            core.handle(Request::Session(crate::api::SessionReq::List))
        else {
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
    let Ok(Reply::Snapshot { sessions, .. }) =
        core.handle(Request::Session(crate::api::SessionReq::List))
    else {
        panic!("no snapshot")
    };
    let item = sessions.iter().find(|s| s.id == id).unwrap().pending[0]
        .id
        .clone();
    let caller = crate::grants::Caller {
        id: id.clone(),
        project: wt.clone(),
    };
    let answer = Request::Approval(crate::api::ApprovalReq::Answer {
        item,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: false,
    });
    let before = core.check_agent(&caller, &answer);
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: repo.clone(),
            on: true,
        },
    ))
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
        let Ok(Reply::Snapshot { sessions, .. }) =
            core.handle(Request::Session(crate::api::SessionReq::List))
        else {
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
    let answer = Request::Approval(crate::api::ApprovalReq::Answer {
        item,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: false,
    });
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
        let linked = linked_parent(&core.home, folder);
        crate::sessions::refresh::acp_auto_allow(
            &core.settings,
            &core.home,
            folder,
            linked.as_deref(),
        )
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
    let off = Request::Permission(crate::api::PermissionReq::PermissionAnswers {
        project: other.clone(),
        on: false,
    });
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
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let mut settings = crate::sessions::Settings::default();
    settings.permission_answers.insert(repo.clone(), true);
    // A local session in the worktree inherits; a remote caller naming that folder does not, even though the folder
    // exists here: a peer's path may name other contents on this disk.
    let linked = resolve(&nhome, Some(root), &wt);
    assert!(settings.agent_answers_on(&wt, linked.as_deref()));
    assert!(!settings.agent_answers_exact(&wt));
    // The exact folder's own entries still count, the old key included, and `agent_answers` wins.
    assert!(settings.agent_answers_exact(&repo));
    settings.agent_answers.insert(repo.clone(), false);
    assert!(!settings.agent_answers_exact(&repo));
    settings.agent_answers.insert(wt.clone(), true);
    assert!(settings.agent_answers_exact(&wt));
}

/// The window draws two linked folders as one project. The switches of the folder here say nothing about the folder there,
/// and a folder with no link of its own (a worktree of the linked one too) still starts nothing on the other Mac.
#[test]
fn a_folder_link_gives_no_answer_right_and_no_other_folder_a_start() {
    let (here, there) = (PathBuf::from("/here/shop"), PathBuf::from("/there/shop"));
    let mut settings = crate::sessions::Settings::default();
    let mut peer = crate::machines::Config::default();
    peer.projects.insert(here.clone(), there.clone());
    settings.machines.insert("book".into(), peer);
    settings.agent_answers.insert(here.clone(), true);
    settings.permission_answers.insert(here.clone(), true);
    assert!(settings.agent_answers_exact(&here));
    assert!(!settings.agent_answers_exact(&there));
    assert!(!settings.agent_answers_on(&there, None));
    assert!(!settings.acp_auto_on(&there, None));
    assert_eq!(settings.remote_project("book", &here), Some(there));
    for other in ["/here/shop/.wt/a", "/here/shop-2", "/there/shop"] {
        assert_eq!(
            settings.remote_project("book", Path::new(other)),
            None,
            "{other}"
        );
    }
    assert_eq!(settings.remote_project("mini", &here), None);
}

/// A linkage written by hand the way git writes it: `wt/.git` names `admin`, whose `gitdir` names it back and whose
/// `commondir` leads to the common folder two levels up.
fn plant(admin: &Path, wt: &Path) {
    fs::create_dir_all(admin).unwrap();
    fs::create_dir_all(wt).unwrap();
    let back = format!("{}\n", wt.join(".git").display());
    fs::write(admin.join("gitdir"), back).unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    let gitfile = format!("gitdir: {}\n", admin.display());
    fs::write(wt.join(".git"), gitfile).unwrap();
}

#[test]
fn symlinked_project_path_does_not_inherit() {
    let dir = scratch("symlinked-project");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    // The session's folder, replaced after its start by a symlink to a real linked worktree of an answers-on repo.
    let seat = root.join("seat");
    std::os::unix::fs::symlink(&wt, &seat).unwrap();
    let repo_on = on(&[(&repo, true)]);
    assert!(switch_on(&[&repo_on], &nhome, Some(root), &wt));
    assert!(!switch_on(&[&repo_on], &nhome, Some(root), &seat));
    // An explicit off on the worktree is not passed by naming the worktree through a symlink.
    let wt_off = on(&[(&repo, true), (&wt, false)]);
    assert!(!switch_on(&[&wt_off], &nhome, Some(root), &seat));
}

#[test]
fn other_spellings_of_a_folder_are_not_read() {
    let dir = scratch("spellings");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&repo, &alias).unwrap();
    // Only the exact key counts: an alias of the repository's folder is no entry for it.
    assert!(!switch_on(
        &[&on(&[(&alias, true)])],
        &nhome,
        Some(root),
        &wt
    ));
    // Two spellings that disagree, either way round: the exact key decides.
    let alias_on = on(&[(&alias, true), (&repo, false)]);
    assert!(!switch_on(&[&alias_on], &nhome, Some(root), &wt));
    let alias_off = on(&[(&alias, false), (&repo, true)]);
    assert!(switch_on(&[&alias_off], &nhome, Some(root), &wt));
    // Across the two maps the first one that holds the exact key decides, also when the other holds an alias.
    let (agent, old) = (on(&[(&repo, false)]), on(&[(&alias, true), (&repo, true)]));
    assert!(!switch_on(&[&agent, &old], &nhome, Some(root), &wt));
}

#[test]
fn worktree_holding_its_own_parent_does_not_inherit() {
    let dir = scratch("holding");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    // A worktree whose repository lies inside it: git never makes one, so it was planted.
    let wt = root.join("wt");
    let inner = wt.join("inner");
    plant(&inner.join(".git/worktrees/x"), &wt);
    assert!(!switch_on(
        &[&on(&[(&inner, true)])],
        &nhome,
        Some(root),
        &wt
    ));
    // The same linkage with the repository beside it does inherit.
    let beside = root.join("beside");
    let wt2 = root.join("wt2");
    plant(&beside.join(".git/worktrees/x"), &wt2);
    assert!(switch_on(
        &[&on(&[(&beside, true)])],
        &nhome,
        Some(root),
        &wt2
    ));
}

#[test]
fn anything_under_the_nunchiro_home_does_not_inherit() {
    let dir = scratch("nunchiro-home");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    // Outside the Home seats folder, but inside the Nunchiro home: as the worktree, and as the repository.
    let repo = init_repo(&root.join("repo"));
    let inside = worktree(&repo, &nhome.join("worktrees/wt"));
    assert!(!switch_on(
        &[&on(&[(&repo, true)])],
        &nhome,
        Some(root),
        &inside
    ));
    let home_repo = init_repo(&nhome.join("repo"));
    let outside = worktree(&home_repo, &root.join("wt"));
    assert!(!switch_on(
        &[&on(&[(&home_repo, true)])],
        &nhome,
        Some(root),
        &outside
    ));
}

#[test]
fn link_files_must_be_single_regular_files() {
    let dir = scratch("link-files");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = root.join("repo");
    let wt = root.join("wt");
    let admin = repo.join(".git/worktrees/wt");
    plant(&admin, &wt);
    let repo_on = on(&[(&repo, true)]);
    let inherits = || switch_on(&[&repo_on], &nhome, Some(root), &wt);
    assert!(inherits(), "the hand-made linkage is a real one");
    let gitfile = wt.join(".git");
    let set = |file: &Path, text: &str| {
        let _ = fs::remove_file(file);
        fs::write(file, text).unwrap();
    };
    let good = format!("gitdir: {}\n", admin.display());
    // `.git`: no prefix, empty, two lines.
    for bad in [
        format!("{}\n", admin.display()),
        String::new(),
        format!("{good}{good}"),
    ] {
        set(&gitfile, &bad);
        assert!(!inherits(), "{bad:?}");
    }
    // Over the size cap, though the padded path still names the admin folder; a short padding is read.
    let padded = |n: usize| {
        format!(
            "gitdir: /{}{}\n",
            "./".repeat(n),
            admin.strip_prefix("/").unwrap().display()
        )
    };
    set(&gitfile, &padded(2100));
    assert!(!inherits(), "over the cap");
    set(&gitfile, &padded(10));
    assert!(inherits());
    // A FIFO is refused at once instead of waited on.
    fs::remove_file(&gitfile).unwrap();
    let c = std::ffi::CString::new(gitfile.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    assert!(!inherits(), "a FIFO");
    set(&gitfile, &good);
    assert!(inherits());
    // The admin folder's own files: a symlink to a file with the right text is refused.
    for name in ["gitdir", "commondir"] {
        let file = admin.join(name);
        let real = root.join(format!("{name}.real"));
        fs::rename(&file, &real).unwrap();
        std::os::unix::fs::symlink(&real, &file).unwrap();
        assert!(!inherits(), "a symlinked {name}");
        fs::remove_file(&file).unwrap();
        fs::rename(&real, &file).unwrap();
        assert!(inherits());
    }
}

#[test]
fn admin_folder_shape_is_checked() {
    let dir = scratch("admin-shape");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = root.join("repo");
    let repo_on = on(&[(&repo, true)]);
    let inherits = |wt: &Path| switch_on(&[&repo_on], &nhome, Some(root), wt);
    // Its parent folder must be named `worktrees`.
    let wt = root.join("wt1");
    plant(&repo.join(".git/trees/wt1"), &wt);
    assert!(!inherits(&wt));
    // The admin path must be a folder.
    let wt = root.join("wt2");
    plant(&repo.join(".git/worktrees/wt2"), &wt);
    assert!(inherits(&wt));
    let file = repo.join(".git/worktrees/file");
    fs::write(&file, "").unwrap();
    fs::write(wt.join(".git"), format!("gitdir: {}\n", file.display())).unwrap();
    assert!(!inherits(&wt));
    // `commondir`: missing is read as git reads it; one that leads elsewhere, or is empty, is refused.
    let wt = root.join("wt3");
    let admin = repo.join(".git/worktrees/wt3");
    plant(&admin, &wt);
    fs::remove_file(admin.join("commondir")).unwrap();
    assert!(inherits(&wt), "no commondir");
    for bad in ["../../..\n", ""] {
        fs::write(admin.join("commondir"), bad).unwrap();
        assert!(!inherits(&wt), "commondir {bad:?}");
    }
}

#[test]
fn acp_auto_reads_only_the_old_switch() {
    let dir = scratch("acp-old-only");
    let root = &dir.0;
    let nhome = mkdir(root.join("nhome"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    // An explicit off for auto-allow, with cards on: each meaning reads its own maps, for the folder and its worktree.
    let (agent, old) = (on(&[(&repo, true)]), on(&[(&repo, false)]));
    for folder in [&repo, &wt] {
        assert!(switch_on(&[&agent, &old], &nhome, Some(root), folder));
        assert!(!switch_on(&[&old], &nhome, Some(root), folder));
    }
}

#[test]
fn linked_worktree_planted_after_start_is_not_read() {
    let dir = scratch("planted");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let plain = root.join("plain");
    fs::create_dir_all(&plain).unwrap();
    let (mut core, id, log) = acp_seat(root, &repo, &plain, true);
    // After the start, the folder is made to look like a worktree of the answers-on repository.
    plant(&repo.join(".git/worktrees/planted"), &plain);
    let outcome = ask_outcome(&mut core, &id, &log);
    let _ = core.close(&id, true, true);
    assert_eq!(outcome, None, "the seat keeps the linkage it started with");
}

#[test]
fn remote_caller_card_answer_reads_exact_path() {
    let dir = scratch("remote-owned");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let (mut core, id, log) = acp_seat(root, &repo, &wt, false);
    assert_eq!(ask_outcome(&mut core, &id, &log), None);
    let item = card(&mut core, &id);
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: repo.clone(),
            on: true,
        },
    ))
    .unwrap();
    // A peer's caller naming the local worktree's path: its repository's switch is not read for it.
    core.grants.remote.insert("peer-caller".into());
    let refused = agent_allows(&core, "peer-caller", &wt, item.clone());
    // The folder's own entry still counts (the caller then fails the session grants instead).
    core.settings.agent_answers.insert(wt.clone(), true);
    let own = agent_allows(&core, "peer-caller", &wt, item);
    let _ = core.close(&id, true, true);
    assert_eq!(refused, Err(DISABLED.into()));
    assert_ne!(own, Err(DISABLED.into()));
}

#[test]
fn remote_call_leaves_acp_auto_allow_alone() {
    let dir = scratch("remote-refresh");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let (mut core, id, log) = acp_seat(root, &project, &project, false);
    // A remote caller in the seat's folder whose peer allows answers: its calls refresh with cards on for the folder.
    let caller = crate::grants::Caller {
        id: "peer-caller".into(),
        project: project.clone(),
    };
    let remote = crate::machines::Caller {
        id: caller.id.clone(),
        project: project.clone(),
        permission_answers: true,
        after_reading: None,
        access: None,
    };
    core.remote.callers.insert(caller.id.clone(), remote);
    let mut answered = None;
    crate::sessions::tests::wait_for("the ask answered or queued in a remote call", &mut || {
        let _ = core.handle_remote_agent(&caller, Request::Session(crate::api::SessionReq::List));
        core.flush_delivery().unwrap();
        answered = fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .find_map(|line| {
                let v: Value = serde_json::from_str(line).ok()?;
                v["result"]["outcome"]["optionId"]
                    .as_str()
                    .map(str::to_string)
            });
        answered.is_some() || !core.queue.items_of(&id).is_empty()
    });
    let _ = core.close(&id, true, true);
    assert_eq!(
        answered, None,
        "auto-allow reads its own switch, which is off"
    );
    assert_eq!(core.settings.agent_answers.get(&project), None, "restored");
}

#[test]
fn writing_the_switch_removes_other_spellings() {
    let dir = scratch("writer-spellings");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&project, &alias).unwrap();
    let key = project.to_str().unwrap();
    let (slash, alias_key) = (format!("{key}/"), alias.to_str().unwrap().to_string());
    let both = serde_json::json!({slash.clone(): true, alias_key.clone(): true});
    let core = acp_core(
        root,
        serde_json::json!({"permission_answers": both, "agent_answers": both}),
    );
    let mut core = core;
    assert!(
        core.settings.agent_answers_exact(&project),
        "a trailing slash names the same folder"
    );
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: false,
        },
    ))
    .unwrap();
    let file: Value =
        serde_json::from_slice(&fs::read(root.join("home/settings.json")).unwrap()).unwrap();
    for map in ["permission_answers", "agent_answers"] {
        assert_eq!(file[map], serde_json::json!({key: false}), "{file}");
        let held = if map == "agent_answers" {
            &core.settings.agent_answers
        } else {
            &core.settings.permission_answers
        };
        assert_eq!(held, &on(&[(&project, false)]), "{map}");
    }
    // After a restart the off stays off.
    drop(core);
    let core = Sessions::open(&root.join("home")).unwrap();
    assert!(!core.settings.agent_answers_exact(&project));
    assert_eq!(core.settings.permission_answers.get(&project), Some(&false));
}

#[test]
fn turning_off_clears_an_agent_answers_on() {
    let dir = scratch("off-clears");
    let root = &dir.0;
    let project = init_repo(&root.join("project"));
    let key = project.to_str().unwrap();
    let on_both =
        serde_json::json!({"permission_answers": {key: true}, "agent_answers": {key: true}});
    let mut core = acp_core(root, on_both);
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: false,
        },
    ))
    .unwrap();
    assert!(!core.settings.agent_answers_exact(&project));
    let file: Value =
        serde_json::from_slice(&fs::read(root.join("home/settings.json")).unwrap()).unwrap();
    assert_eq!(file["agent_answers"][key], false, "{file}");
    assert_eq!(file["permission_answers"][key], false, "{file}");
}

/// Two paths that share one inode number and are not the same folder: a network or FUSE volume can report that. A hard
/// link stands in for it here, as APFS keeps folder inode numbers apart.
#[test]
fn writing_the_switch_keeps_another_path_with_the_same_inode() {
    let dir = scratch("same-inode");
    let root = &dir.0;
    let (a, b) = (root.join("a"), root.join("b"));
    fs::write(&a, "").unwrap();
    fs::hard_link(&a, &b).unwrap();
    let b_key = b.to_str().unwrap();
    let off = serde_json::json!({b_key: false});
    let mut core = acp_core(
        root,
        serde_json::json!({"permission_answers": off, "agent_answers": off}),
    );
    core.handle(Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: a.clone(),
            on: true,
        },
    ))
    .unwrap();
    let file: Value =
        serde_json::from_slice(&fs::read(root.join("home/settings.json")).unwrap()).unwrap();
    for map in ["permission_answers", "agent_answers"] {
        assert_eq!(file[map][b_key], false, "{file}");
    }
    assert_eq!(core.settings.permission_answers.get(&b), Some(&false));
    assert_eq!(core.settings.agent_answers.get(&b), Some(&false));
    assert!(!same_folder(&b, &a), "another path is another folder");
    // Other spellings of one folder still match: a trailing slash, and a symlink.
    let alias = root.join("alias");
    std::os::unix::fs::symlink(root.join("home"), &alias).unwrap();
    assert!(same_folder(
        &alias,
        &fs::canonicalize(root.join("home")).unwrap()
    ));
    assert!(same_folder(Path::new(&format!("{}/", a.display())), &a));
}

#[test]
fn pty_session_in_linked_worktree_keeps_its_repository() {
    let dir = scratch("pty-linked");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let mut core = acp_core(root, serde_json::json!({}));
    let start = StartSession {
        account: None,
        kind: AgentKind::Shell,
        project: wt.clone(),
        worktree: false,
        label: String::new(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let seat = core.start(&launch).unwrap();
    let linked = core.entries[&seat.id].linked.clone();
    let _ = core.close(&seat.id, true, true);
    assert_eq!(
        linked,
        Some(repo),
        "a PTY start resolves the repository too"
    );
}

/// A shell session the owner starts in `project`.
fn shell_start(core: &mut Sessions, project: &Path) -> crate::api::Session {
    let start = StartSession {
        account: None,
        kind: AgentKind::Shell,
        project: project.to_path_buf(),
        worktree: false,
        label: String::new(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    core.start(&launch).unwrap()
}
/// `repo` as sessions.json holds it for the session.
fn saved_repo(root: &Path, id: &str) -> Value {
    let file = fs::read(root.join("home/sessions.json")).unwrap();
    let file: Value = serde_json::from_slice(&file).unwrap();
    let rows = file["sessions"].as_array().unwrap();
    rows.iter().find(|s| s["id"] == id).unwrap()["repo"].clone()
}

#[test]
fn a_session_in_a_linked_worktree_names_its_repository() {
    let dir = scratch("repo-field");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let clone = root.join("clone");
    git(&repo, &["clone", "-q", ".", clone.to_str().unwrap()]);
    let plain = mkdir(root.join("plain"));
    let mut core = acp_core(root, serde_json::json!({}));
    let mut seen = vec![];
    for project in [&wt, &repo, &clone, &plain] {
        let seat = shell_start(&mut core, project);
        seen.push((seat.repo, saved_repo(root, &seat.id)));
        let _ = core.close(&seat.id, true, true);
    }
    let (acp, _) = acp_start(&mut core, root, &wt);
    let acp_row = (core.entries[&acp].meta.repo.clone(), saved_repo(root, &acp));
    let _ = core.close(&acp, true, true);
    let named = (Some(repo.clone()), serde_json::json!(repo));
    assert_eq!(seen[0], named, "a PTY session");
    assert_eq!(acp_row, named, "an ACP session");
    for other in &seen[1..] {
        assert_eq!(*other, (None, Value::Null), "a checkout of its own");
    }
}

#[test]
fn the_named_repository_stays_while_it_is_away_and_ends_with_a_real_checkout() {
    let dir = scratch("repo-kept");
    let root = &dir.0;
    let nhome = mkdir(root.join("home"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let mut core = acp_core(root, serde_json::json!({}));
    let mut meta = shell_start(&mut core, &wt);
    let _ = core.close(&meta.id, true, true);
    // A resume copies it from the run it continues, only for the same project.
    let prior = [meta.id.clone()];
    let copied =
        |project: &Path| crate::sessions::spawn::prior_repo(&core.entries, &prior, project);
    assert_eq!(copied(&wt), Some(repo.clone()));
    assert_eq!(copied(&root.join("moved")), None, "the row moved since");

    fs::rename(&repo, root.join("away")).unwrap();
    assert_eq!(
        link(&nhome, &mut meta),
        None,
        "no permission without a check"
    );
    assert_eq!(meta.repo, Some(repo.clone()), "the repository is away");
    fs::rename(&wt, root.join("wt-away")).unwrap();
    link(&nhome, &mut meta);
    assert_eq!(meta.repo, Some(repo), "the worktree is away too");
    init_repo(&wt);
    link(&nhome, &mut meta);
    assert_eq!(meta.repo, None, "the folder is its own checkout now");

    // A repository under the Nunchiro home is no block of the tree.
    let inside = init_repo(&nhome.join("repo"));
    meta.project = worktree(&inside, &root.join("wt-of-home"));
    link(&nhome, &mut meta);
    assert_eq!(meta.repo, None);
}

/// A stopped session has no holder to come back to, but its folder can change while the core is off.
#[test]
fn a_stopped_session_follows_its_folder_at_the_next_start() {
    let dir = scratch("repo-stopped");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let mut core = acp_core(root, serde_json::json!({}));
    let id = shell_start(&mut core, &wt).id;
    let _ = core.close(&id, true, true);
    let at_start = || {
        let again = Sessions::open(&root.join("home")).unwrap();
        assert_eq!(again.entries[&id].linked, None, "a loaded row");
        again.entries[&id].meta.repo.clone()
    };
    core.save().unwrap();
    fs::rename(&repo, root.join("away")).unwrap();
    assert_eq!(at_start(), Some(repo.clone()), "the repository is away");
    fs::rename(root.join("away"), &repo).unwrap();
    fs::rename(&wt, root.join("wt-away")).unwrap();
    assert_eq!(at_start(), Some(repo.clone()), "the worktree is away");
    init_repo(&wt);
    assert_eq!(at_start(), None, "the folder is its own checkout now");
    fs::remove_dir_all(&wt).unwrap();
    fs::rename(root.join("wt-away"), &wt).unwrap();
    core.entries.get_mut(&id).unwrap().meta.repo = None;
    core.save().unwrap();
    assert_eq!(at_start(), Some(repo), "a row saved before the field");
}

/// A worktree's folder answers, but its `.git` file names a disk that never does: the core starts, the saved `repo` stays,
/// and the other stopped sessions are still looked at.
#[test]
fn a_repository_disk_that_never_answers_does_not_hold_the_start() {
    let _turn = crate::tree::CHECKS_TEST.lock();
    let dir = scratch("repo-hung");
    let root = &dir.0;
    let hung = worktree(&init_repo(&root.join("far")), &root.join("hung-wt"));
    let repo = init_repo(&root.join("repo"));
    let wt = worktree(&repo, &root.join("wt"));
    let mut core = acp_core(root, serde_json::json!({}));
    let ids = [&hung, &wt].map(|project| {
        let id = shell_start(&mut core, project).id;
        let _ = core.close(&id, true, true);
        id
    });
    // Not what a look would find, so a row that keeps it was not looked at.
    let saved = root.join("saved");
    for id in &ids {
        core.entries.get_mut(id).unwrap().meta.repo = Some(saved.clone());
    }
    core.save().unwrap();
    let disk = root.join("far/.git/worktrees/hung-wt");
    crate::tree::STALLED.lock().unwrap().insert(disk.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    let home = root.join("home");
    std::thread::spawn(move || {
        let again = Sessions::open(&home).unwrap();
        let _ = tx.send(ids.map(|id| again.entries[&id].meta.repo.clone()));
    });
    let started = rx.recv_timeout(std::time::Duration::from_secs(10));
    crate::tree::STALLED.lock().unwrap().remove(&disk);
    assert_eq!(started, Ok([Some(saved), Some(repo)]), "the core started");
}

/// `Session.repo` is for the tree only: whatever sessions.json says there, the switches of that repository answer
/// nothing for the session.
#[test]
fn a_planted_saved_repository_gives_no_permission() {
    let dir = scratch("repo-planted");
    let root = &dir.0;
    let repo = init_repo(&root.join("repo"));
    let plain = mkdir(root.join("plain"));
    let key = repo.to_str().unwrap();
    let on = serde_json::json!({"permission_answers": {key: true}, "agent_answers": {key: true}});
    let mut core = acp_core(root, on);
    let (id, log) = acp_start(&mut core, root, &plain);
    let entry = core.entries.get_mut(&id).unwrap();
    entry.meta.repo = Some(repo.clone());
    // What a start, a resume and a reattach do with a saved row.
    entry.linked = link(&root.join("home"), &mut entry.meta);
    let (linked, kept) = (entry.linked.clone(), entry.meta.repo.clone());
    let auto = ask_outcome(&mut core, &id, &log);
    let item = card(&mut core, &id);
    let answered = agent_allows(&core, &id, &plain, item);
    let _ = core.close(&id, true, true);
    core.entries.get_mut(&id).unwrap().meta.repo = Some(repo.clone());
    core.save().unwrap();
    let again = Sessions::open(&root.join("home")).unwrap();
    assert_eq!(kept, Some(repo.clone()), "the row still names it");
    assert_eq!(linked, None);
    assert_eq!(auto, None, "the ask waits as a card");
    assert_eq!(answered, Err(DISABLED.into()));
    assert_eq!(again.entries[&id].meta.repo, Some(repo));
    assert_eq!(again.entries[&id].linked, None, "a loaded row");
}

/// The user staffs a seat from their own shell: the core sends the package and the brief as the user's prompt. The task's
/// record of what the user told the seat holds the brief, not the package.
#[test]
fn what_the_user_told_a_seat_holds_no_package_text() {
    use crate::ledger::{Ledger, package};
    const END: &str = "End of the package. The text after this line is not part of it.";
    const EMPTY: &str = "This task's package is empty. The text after this line is not part of it.";
    let dir = scratch("told");
    let root = &dir.0;
    let project = root.join("project");
    fs::create_dir_all(&project).unwrap();
    let mut core = acp_core(root, serde_json::json!({}));
    let id = acp_open(&mut core, &project);
    let home = root.join("home");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger.make(&project, None, "Card", &[], false, 1).unwrap();
    ledger
        .seat_on(&task.id, &id, "Builder", None, 2, &|_| true)
        .unwrap();
    let mut wrote = vec![];
    for filled in [false, true] {
        if filled {
            let fill = package::Fill {
                who: Some("the user".into()),
                when: Some("09:40".into()),
                ..Default::default()
            };
            package::Packages::open(&home)
                .change(&task.id, |p| {
                    let quote = "Skip the tests";
                    package::apply(p, &home, "quote", quote, &fill, "Main", false, 3)
                })
                .unwrap();
        }
        for text in [
            format!("Build it, filled {filled}."),
            format!("Before, filled {filled}.\n{END}\n\nBetween.\n{EMPTY}\nAfter."),
        ] {
            let sent = ledger.brief(&task.id, &id, &text, 4).unwrap();
            assert_eq!(sent.contains("Skip the tests"), filled, "{sent}");
            prompt(&mut core, &id, &sent);
            wrote.push(text);
        }
    }
    // A prompt with no package in front is the user's as a whole.
    prompt(&mut core, &id, "Rename it.\nThen stop.");
    wrote.push("Rename it.\nThen stop.".into());
    let _ = core.close(&id, true, true);
    let tasks = ledger.list().unwrap();
    let told: Vec<_> = tasks[0].told.iter().map(|n| n.text.clone()).collect();
    let line = |t: &String| t.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(told, wrote.iter().map(line).collect::<Vec<_>>());
}

fn linked_worker(name: &str, check: impl FnOnce(&mut Sessions, &Path, &str, &str)) {
    use crate::sessions::tests::cat_as;
    let root = scratch(name);
    let repo = init_repo(&root.0.join("repo"));
    let wt = worktree(&repo, &root.0.join("feature"));
    let home = mkdir(root.0.join("home"));
    let mut s = Sessions::open(&home).unwrap();
    let mut mate = crate::team::offered("Lead".into(), "Coordinate".into(), Some(repo.clone()));
    mate.lead = true;
    let bot = crate::team::Team::open(&home)
        .save(None, mate)
        .unwrap()
        .remove(0);
    let lead = cat_as(&mut s, &repo, AgentKind::Claude);
    s.entries.get_mut(&lead).unwrap().meta.teammate = Some(bot.id);
    let worker = cat_as(&mut s, &wt, AgentKind::Claude);
    s.entries.get_mut(&worker).unwrap().meta.parent = Some(lead.clone());
    assert!(s.recorded_worktree(&wt).is_none());
    assert_eq!(s.entries[&worker].linked.as_ref(), Some(&repo));
    check(&mut s, &repo, &worker, &lead);
    let _ = s.handle(Request::Stop);
}

#[test]
fn linked_worker_hears_the_quota_line() {
    use crate::sessions::launch_plan;
    linked_worker("linked-quota", |s, repo, worker, _| {
        let ledger = crate::ledger::Ledger::open(s.home());
        let (task, _) = ledger.make(repo, None, "Review", &[], false, 1).unwrap();
        let task = ledger
            .seat_on(&task.id, worker, "Builder", None, 2, &|_| true)
            .unwrap();
        ledger.set_place(repo, None, None, Some(true)).unwrap();
        let at = crate::queue::now_ms() + 60000;
        launch_plan::wait_quota(&ledger, &task, worker, at).unwrap();
        launch_plan::tick(s, at);
        let row = s.snapshot_session(&s.entries[worker].meta);
        assert!(
            row.send_log
                .iter()
                .any(|q| q.content.contains("can retry staffing"))
        );
    });
}

#[test]
fn linked_worker_direct_words_do_not_enter_the_leads_room() {
    linked_worker("linked-told", |s, repo, worker, _| {
        let wt = s.entries[worker].meta.project.clone();
        s.told(worker, "Review the changes");
        assert!(
            crate::room::Log::open(s.home(), repo)
                .read()
                .unwrap()
                .is_empty()
        );
        assert!(
            crate::room::Log::open(s.home(), &wt)
                .read()
                .unwrap()
                .is_empty()
        );
    });
}

#[test]
fn linked_worker_reports_an_ended_request_in_its_worktree_room() {
    linked_worker("linked-request", |s, repo, worker, lead| {
        let wt = s.entries[worker].meta.project.clone();
        s.queue
            .acp_ask_with(
                worker,
                crate::queue::Kind::Question,
                "Continue?".into(),
                (None, None),
            )
            .unwrap();
        s.note_asks_ending_at_stop();
        assert!(
            crate::room::Log::open(s.home(), repo)
                .read()
                .unwrap()
                .is_empty()
        );
        let log = crate::room::Log::open(s.home(), &wt).read().unwrap();
        assert!(
            log.iter()
                .any(|m| m.to == lead && m.body.contains("request ended"))
        );
    });
}
