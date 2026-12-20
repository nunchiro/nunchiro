//! Integration tests for `nunchiro tree list|remove|prune` against a live temp-home core.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;

use nunchiro_core::{
    api::{AgentKind, Reply, Request, SessionReq, SessionState, StartSession, TreeReq},
    server,
    tree::TreeEdit,
};
use serde_json::Value;
use std::{fs, path::Path, process::Output, time::Duration};

fn cli(home: &Path, args: &[&str]) -> Output {
    home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(args)
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_TOKEN")
        .output()
        .unwrap()
}

fn tree_edit(home: &Path, edit: TreeEdit) {
    server::call(home, Request::Tree(TreeReq::TreeEdit { edit })).unwrap();
}

fn tree_get(home: &Path) -> nunchiro_core::tree::Tree {
    match server::call(home, Request::Tree(TreeReq::TreeGet)).unwrap() {
        Reply::Tree { tree } => tree,
        other => panic!("expected tree reply, got {other:?}"),
    }
}

fn start_shell(home: &Path, project: &Path, cmd: &str) -> String {
    let reply = server::call(
        home,
        Request::Session(SessionReq::Start {
            session: StartSession {
                account: None,
                kind: AgentKind::Shell,
                project: project.to_path_buf(),
                worktree: false,
                label: "sh".into(),
                args: vec!["/bin/sh".into(), "-c".into(), cmd.into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
            folder: None,
            env: Default::default(),
            receipt: None,
        }),
    )
    .unwrap();
    match reply {
        Reply::Started { session, .. } => session.id,
        other => panic!("expected started session, got {other:?}"),
    }
}

fn wait_exited(home: &Path, id: &str) {
    home::wait_for("shell session to exit", Duration::from_secs(10), || {
        let Ok(Reply::Snapshot { sessions, .. }) =
            server::call(home, Request::Session(SessionReq::List))
        else {
            return false;
        };
        sessions
            .iter()
            .any(|s| s.id == id && s.state == SessionState::Exited)
    });
}

#[test]
fn help_lists_tree_subcommands() {
    let home = home::short("thlp");
    let top = cli(&home, &["--help"]);
    assert!(top.status.success());
    let top_out = String::from_utf8_lossy(&top.stdout);
    assert!(top_out.contains("nunchiro tree list"), "{top_out}");
    assert!(top_out.contains("nunchiro tree remove"), "{top_out}");
    assert!(top_out.contains("nunchiro tree prune"), "{top_out}");

    let sub = cli(&home, &["tree", "--help"]);
    assert!(sub.status.success());
    let sub_out = String::from_utf8_lossy(&sub.stdout);
    assert!(sub_out.contains("nunchiro tree list [--json]"), "{sub_out}");
    assert!(
        sub_out.contains("nunchiro tree remove <PATH> [--close-sessions]"),
        "{sub_out}"
    );
    assert!(
        sub_out.contains("nunchiro tree prune [--close-sessions] [--dry-run]"),
        "{sub_out}"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn tree_list_and_remove_handle_existing_and_missing_paths() {
    let home = home::short("tlist");
    let _core = home::spawn_serve(&home, &[]);
    let live_dir = home.join("proj-live");
    let gone_dir = home.join("proj-gone");
    fs::create_dir_all(&live_dir).unwrap();
    fs::create_dir_all(&gone_dir).unwrap();
    let live = fs::canonicalize(&live_dir).unwrap();
    let gone = fs::canonicalize(&gone_dir).unwrap();
    let live_s = live.to_string_lossy().into_owned();
    let gone_s = gone.to_string_lossy().into_owned();

    // Populate tree via core RPC: added, pinned, grouped, and named.
    tree_edit(
        &home,
        TreeEdit::Add {
            project: live_s.clone(),
            added: true,
        },
    );
    tree_edit(
        &home,
        TreeEdit::Add {
            project: gone_s.clone(),
            added: true,
        },
    );
    tree_edit(
        &home,
        TreeEdit::Pin {
            project: gone_s.clone(),
            pinned: true,
        },
    );
    tree_edit(
        &home,
        TreeEdit::GroupCreate {
            name: "work".into(),
            project: gone_s.clone(),
        },
    );
    tree_edit(
        &home,
        TreeEdit::ProjectName {
            project: gone_s.clone(),
            name: "Old Project".into(),
        },
    );

    // Delete `gone_dir` on disk to simulate a removed folder.
    fs::remove_dir_all(&gone).unwrap();

    // `nunchiro tree list --json` reports both with accurate folder `state` and metadata.
    let list = cli(&home, &["tree", "list", "--json"]);
    assert!(
        list.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list.stderr)
    );
    let body: Value = serde_json::from_slice(&list.stdout).unwrap();
    let rows = body["projects"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{body}");
    let row_live = rows.iter().find(|r| r["path"] == live_s).unwrap();
    assert_eq!(row_live["state"], "ok");
    assert_eq!(row_live["added"], true);
    assert_eq!(row_live["pinned"], false);
    let row_gone = rows.iter().find(|r| r["path"] == gone_s).unwrap();
    assert_eq!(row_gone["state"], "missing");
    assert_eq!(row_gone["pinned"], true);
    assert_eq!(row_gone["group"], "work");
    assert_eq!(row_gone["name"], "Old Project");

    // Plain `nunchiro tree list` displays both with ok/missing status.
    let plain = cli(&home, &["tree", "list"]);
    assert!(plain.status.success());
    let plain_out = String::from_utf8_lossy(&plain.stdout);
    assert!(
        plain_out.contains(&live_s) && plain_out.contains("[ok]"),
        "{plain_out}"
    );
    assert!(
        plain_out.contains(&gone_s) && plain_out.contains("[missing]"),
        "{plain_out}"
    );

    // `nunchiro tree remove` on the deleted path (even with lexical `.`/`..` and trailing slashes)
    // removes pin, group, added, and custom name.
    let messy_gone = format!("{gone_s}/./sub/..///");
    let rm = cli(&home, &["tree", "remove", &messy_gone]);
    assert!(
        rm.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&rm.stderr)
    );
    let after = tree_get(&home);
    assert!(!after.added.contains(&gone_s), "{after:?}");
    assert!(!after.pins.contains(&gone_s), "{after:?}");
    assert!(after.groups.is_empty(), "{after:?}");
    assert!(!after.names.contains_key(&gone_s), "{after:?}");
    assert!(after.added.contains(&live_s), "{after:?}");
}

#[test]
fn tree_remove_enforces_running_and_non_running_session_guards() {
    let home = home::short("tguard");
    let _core = home::spawn_serve(&home, &[]);
    let run_dir = home.join("proj-run");
    let exit_dir = home.join("proj-exit");
    fs::create_dir_all(&run_dir).unwrap();
    fs::create_dir_all(&exit_dir).unwrap();
    let run_p = fs::canonicalize(&run_dir).unwrap();
    let exit_p = fs::canonicalize(&exit_dir).unwrap();
    let run_s = run_p.to_string_lossy().into_owned();
    let exit_s = exit_p.to_string_lossy().into_owned();

    let run_id = start_shell(&home, &run_p, "exec sleep 60");
    let exit_id = start_shell(&home, &exit_p, "exit 0");
    wait_exited(&home, &exit_id);

    // Refuses removing a project with a running session (even with --close-sessions).
    let rm_run = cli(&home, &["tree", "remove", &run_s, "--close-sessions"]);
    assert!(!rm_run.status.success());
    let err_run = String::from_utf8_lossy(&rm_run.stderr);
    assert!(
        err_run.contains("project has running sessions; stop them first"),
        "{err_run}"
    );

    // Refuses removing a project with an exited session unless --close-sessions is passed.
    let rm_exit_no_flag = cli(&home, &["tree", "remove", &exit_s]);
    assert!(!rm_exit_no_flag.status.success());
    let err_exit = String::from_utf8_lossy(&rm_exit_no_flag.stderr);
    assert!(err_exit.contains("--close-sessions"), "{err_exit}");

    // Succeeds with --close-sessions: closes the exited session and removes from tree.toml.
    let rm_exit_ok = cli(&home, &["tree", "remove", &exit_s, "--close-sessions"]);
    assert!(
        rm_exit_ok.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&rm_exit_ok.stderr)
    );
    let after_tree = tree_get(&home);
    assert!(!after_tree.added.contains(&exit_s), "{after_tree:?}");
    let Reply::Snapshot { sessions, .. } =
        server::call(&home, Request::Session(SessionReq::List)).unwrap()
    else {
        panic!("expected snapshot");
    };
    assert!(
        !sessions.iter().any(|s| s.id == exit_id),
        "exited session should be closed: {sessions:?}"
    );

    // Clean up running session before guard drops.
    let _ = server::call(&home, Request::Session(SessionReq::Close { id: run_id }));
}

#[test]
fn tree_prune_supports_dry_run_skips_running_and_honors_close_sessions() {
    let home = home::short("tprune");
    let _core = home::spawn_serve(&home, &[]);
    let keep_dir = home.join("keep");
    let bare_gone = home.join("bare-gone");
    let exited_gone = home.join("exited-gone");
    let running_gone = home.join("running-gone");
    for d in [&keep_dir, &bare_gone, &exited_gone, &running_gone] {
        fs::create_dir_all(d).unwrap();
    }
    let keep = fs::canonicalize(&keep_dir).unwrap();
    let bare = fs::canonicalize(&bare_gone).unwrap();
    let exited = fs::canonicalize(&exited_gone).unwrap();
    let running = fs::canonicalize(&running_gone).unwrap();
    let keep_s = keep.to_string_lossy().into_owned();
    let bare_s = bare.to_string_lossy().into_owned();
    let exited_s = exited.to_string_lossy().into_owned();
    let running_s = running.to_string_lossy().into_owned();

    tree_edit(
        &home,
        TreeEdit::Add {
            project: keep_s.clone(),
            added: true,
        },
    );
    tree_edit(
        &home,
        TreeEdit::Add {
            project: bare_s.clone(),
            added: true,
        },
    );
    let exited_id = start_shell(&home, &exited, "exit 0");
    wait_exited(&home, &exited_id);
    let running_id = start_shell(&home, &running, "exec sleep 60");

    // Remove the three folders from disk.
    fs::remove_dir_all(&bare).unwrap();
    fs::remove_dir_all(&exited).unwrap();
    fs::remove_dir_all(&running).unwrap();

    // --dry-run reports actions without mutating tree.toml or closing sessions.
    let dry = cli(&home, &["tree", "prune", "--dry-run", "--close-sessions"]);
    assert!(
        dry.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let dry_out = String::from_utf8_lossy(&dry.stdout);
    assert!(
        dry_out.contains(&format!("would remove {bare_s}")),
        "{dry_out}"
    );
    assert!(
        dry_out.contains(&format!("would remove {exited_s}")),
        "{dry_out}"
    );
    assert!(
        dry_out.contains(&format!("skipped {running_s}")),
        "{dry_out}"
    );
    assert!(tree_get(&home).added.contains(&bare_s));

    // Prune without --close-sessions removes bare missing project, skips exited and running.
    let p1 = cli(&home, &["tree", "prune"]);
    assert!(
        p1.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&p1.stderr)
    );
    let p1_out = String::from_utf8_lossy(&p1.stdout);
    assert!(p1_out.contains(&format!("removed {bare_s}")), "{p1_out}");
    assert!(p1_out.contains(&format!("skipped {exited_s}")), "{p1_out}");
    assert!(p1_out.contains(&format!("skipped {running_s}")), "{p1_out}");
    let t1 = tree_get(&home);
    assert!(!t1.added.contains(&bare_s), "{t1:?}");
    assert!(t1.added.contains(&keep_s), "{t1:?}");

    // Prune with --close-sessions closes exited missing project's session and removes it, still skipping running.
    let p2 = cli(&home, &["tree", "prune", "--close-sessions"]);
    assert!(
        p2.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&p2.stderr)
    );
    let p2_out = String::from_utf8_lossy(&p2.stdout);
    assert!(p2_out.contains(&format!("removed {exited_s}")), "{p2_out}");
    assert!(p2_out.contains(&format!("skipped {running_s}")), "{p2_out}");
    let t2 = tree_get(&home);
    assert!(!t2.added.contains(&exited_s), "{t2:?}");
    assert!(t2.added.contains(&keep_s), "{t2:?}");
    let Reply::Snapshot { sessions, .. } =
        server::call(&home, Request::Session(SessionReq::List)).unwrap()
    else {
        panic!("expected snapshot");
    };
    assert!(!sessions.iter().any(|s| s.id == exited_id));
    assert!(sessions.iter().any(|s| s.id == running_id));

    let _ = server::call(
        &home,
        Request::Session(SessionReq::Close { id: running_id }),
    );
}

#[test]
fn tree_remove_over_unix_socket_broadcasts_live_tree_event_to_ws() {
    use tungstenite::client::IntoClientRequest;

    let home = home::short("tbcast");
    let _core = home::spawn_serve(&home, &[]);
    let proj_dir = home.join("proj-live");
    fs::create_dir_all(&proj_dir).unwrap();
    let proj = fs::canonicalize(&proj_dir).unwrap();
    let proj_s = proj.to_string_lossy().into_owned();

    tree_edit(
        &home,
        TreeEdit::Add {
            project: proj_s.clone(),
            added: true,
        },
    );

    // Connect a WebSocket window using WindowAuth from the running core.
    let Reply::WindowAuth { port, token } = server::call(&home, Request::WindowAuth).unwrap()
    else {
        panic!("expected WindowAuth");
    };
    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    let (mut ws, _) = tungstenite::connect(req).unwrap();
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    }

    // Drain initial frames (layout/snapshot) briefly before triggering CLI edit.
    let settle = std::time::Instant::now();
    while settle.elapsed() < Duration::from_millis(200) {
        let _ = ws.read();
    }

    // Run `nunchiro tree remove` via the CLI over the Unix socket.
    let rm = cli(&home, &["tree", "remove", &proj_s]);
    assert!(
        rm.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&rm.stderr)
    );

    // The already-connected WebSocket must receive `{"event":"tree","tree":...}` promptly.
    let start = std::time::Instant::now();
    let mut saw_tree = None;
    while start.elapsed() < Duration::from_secs(5) {
        match ws.read() {
            Ok(tungstenite::Message::Text(text)) => {
                let v: Value = serde_json::from_str(&text).unwrap();
                if v["event"] == "tree" {
                    let added_empty = v["tree"].get("added").is_none()
                        || v["tree"]["added"].as_array().is_some_and(|a| a.is_empty());
                    if added_empty {
                        saw_tree = Some(v);
                        break;
                    }
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => panic!("ws read failed: {e}"),
        }
    }
    assert!(
        saw_tree.is_some(),
        "expected live WebSocket tree broadcast after CLI `nunchiro tree remove`"
    );
}

#[test]
fn tree_list_and_prune_never_prune_offline_or_no_access_folders() {
    use std::os::unix::fs::PermissionsExt;

    let home = home::short("toff");
    let offline_s = format!(
        "/Volumes/nunchiro-offline-test-{}/proj", // personal-data-ok: synthetic unmounted volume fixture
        std::process::id()
    );
    fs::write(
        home.join("tree.toml"),
        format!("version = 1\nadded = [\"{offline_s}\"]\n"),
    )
    .unwrap();
    let _core = home::spawn_serve(&home, &[]);

    let noaccess_dir = home.join("proj-noaccess");
    let missing_dir = home.join("proj-missing");
    fs::create_dir_all(&noaccess_dir).unwrap();
    fs::create_dir_all(&missing_dir).unwrap();
    let noaccess = fs::canonicalize(&noaccess_dir).unwrap();
    let missing = fs::canonicalize(&missing_dir).unwrap();
    let noaccess_s = noaccess.to_string_lossy().into_owned();
    let missing_s = missing.to_string_lossy().into_owned();

    tree_edit(
        &home,
        TreeEdit::Add {
            project: noaccess_s.clone(),
            added: true,
        },
    );
    tree_edit(
        &home,
        TreeEdit::Add {
            project: missing_s.clone(),
            added: true,
        },
    );

    // Make `noaccess` unreadable (`EACCES` -> `FolderState::NoAccess`) and delete `missing`.
    fs::set_permissions(&noaccess, fs::Permissions::from_mode(0o000)).unwrap();
    fs::remove_dir_all(&missing).unwrap();

    // `nunchiro tree list --json` distinguishes offline, no_access, and missing.
    let list_json = cli(&home, &["tree", "list", "--json"]);
    assert!(
        list_json.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list_json.stderr)
    );
    let body: Value = serde_json::from_slice(&list_json.stdout).unwrap();
    let rows = body["projects"].as_array().unwrap();
    assert_eq!(
        rows.iter().find(|r| r["path"] == offline_s).unwrap()["state"],
        "offline"
    );
    assert_eq!(
        rows.iter().find(|r| r["path"] == noaccess_s).unwrap()["state"],
        "no_access"
    );
    assert_eq!(
        rows.iter().find(|r| r["path"] == missing_s).unwrap()["state"],
        "missing"
    );

    // Plain `nunchiro tree list` displays human-readable tags.
    let list_plain = cli(&home, &["tree", "list"]);
    assert!(list_plain.status.success());
    let plain_out = String::from_utf8_lossy(&list_plain.stdout);
    assert!(plain_out.contains("[offline]"), "{plain_out}");
    assert!(plain_out.contains("[no access]"), "{plain_out}");
    assert!(plain_out.contains("[missing]"), "{plain_out}");

    // `nunchiro tree prune` removes ONLY `missing` and leaves `offline` and `no_access` untouched.
    let prune = cli(&home, &["tree", "prune"]);
    assert!(
        prune.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&prune.stderr)
    );
    let prune_out = String::from_utf8_lossy(&prune.stdout);
    assert!(
        prune_out.contains(&format!("removed {missing_s}")),
        "{prune_out}"
    );
    assert!(
        prune_out.contains(&format!("skipped {offline_s}")),
        "{prune_out}"
    );
    assert!(
        prune_out.contains(&format!("skipped {noaccess_s}")),
        "{prune_out}"
    );
    let after = tree_get(&home);
    assert!(!after.added.contains(&missing_s), "{after:?}");
    assert!(after.added.contains(&offline_s), "{after:?}");
    assert!(after.added.contains(&noaccess_s), "{after:?}");

    // Restore permissions so temp-home cleanup succeeds.
    fs::set_permissions(&noaccess, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn tree_remove_and_prune_refuse_listed_worktrees_and_elsewhere_sessions() {
    let home = home::short("twt");
    let _core = home::spawn_serve(&home, &[]);
    let repo_dir = home.join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    let repo = fs::canonicalize(&repo_dir).unwrap();
    let repo_s = repo.to_string_lossy().into_owned();

    // Initialize a real git repository with one commit so worktrees can be created.
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
    ] {
        let st = home::git_env::scrubbed("git")
            .args(args)
            .current_dir(&repo)
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?} failed");
    }
    fs::write(repo.join("README.md"), "hi\n").unwrap();
    for args in [&["add", "README.md"][..], &["commit", "-q", "-m", "init"]] {
        let st = home::git_env::scrubbed("git")
            .args(args)
            .current_dir(&repo)
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?} failed");
    }

    tree_edit(
        &home,
        TreeEdit::Add {
            project: repo_s.clone(),
            added: true,
        },
    );

    // Create a managed worktree via core RPC.
    let Reply::Worktrees { worktrees, .. } = server::call(
        &home,
        Request::Worktree {
            operation: "create".into(),
            project: Some(repo.clone()),
            path: None,
            branch: Some("feat-wt".into()),
            base: "HEAD".into(),
            label: "wt-1".into(),
            from: None,
            confirm: None,
        },
    )
    .unwrap() else {
        panic!("expected Worktrees reply");
    };
    let wt_path = worktrees
        .iter()
        .find(|w| w.project == repo)
        .expect("created worktree")
        .path
        .clone();

    // Start an exited shell session inside the worktree (project = repo, cwd = wt_path).
    let wt_sess_id = match server::call(
        &home,
        Request::Session(SessionReq::Start {
            session: StartSession {
                account: None,
                kind: AgentKind::Shell,
                project: repo.clone(),
                worktree: false,
                label: "wt-sh".into(),
                args: vec!["/bin/sh".into(), "-c".into(), "exit 0".into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
            folder: Some(wt_path.clone()),
            env: Default::default(),
            receipt: None,
        }),
    )
    .unwrap()
    {
        Reply::Started { session, .. } => session.id,
        other => panic!("expected started session, got {other:?}"),
    };
    wait_exited(&home, &wt_sess_id);

    // 1. Refuses removal while a listed worktree exists (even with --close-sessions).
    let rm_wt = cli(&home, &["tree", "remove", &repo_s, "--close-sessions"]);
    assert!(!rm_wt.status.success());
    let err_wt = String::from_utf8_lossy(&rm_wt.stderr);
    assert!(err_wt.contains("listed worktree"), "{err_wt}");

    // 2. Delete the worktree folder on disk and forget the worktree so the exited session
    //    becomes an "elsewhere" session (cwd outside project directory and outside any listed worktree).
    fs::remove_dir_all(&wt_path).unwrap();
    server::call(
        &home,
        Request::Worktree {
            operation: "forget".into(),
            project: Some(repo.clone()),
            path: Some(wt_path),
            branch: None,
            base: String::new(),
            label: String::new(),
            from: None,
            confirm: None,
        },
    )
    .unwrap();

    let rm_elsewhere = cli(&home, &["tree", "remove", &repo_s, "--close-sessions"]);
    assert!(!rm_elsewhere.status.success());
    let err_elsewhere = String::from_utf8_lossy(&rm_elsewhere.stderr);
    assert!(err_elsewhere.contains("another folder"), "{err_elsewhere}");

    // 3. Delete the repo on disk and verify `tree prune --close-sessions` also skips it.
    fs::remove_dir_all(&repo).unwrap();
    let prune = cli(&home, &["tree", "prune", "--close-sessions"]);
    assert!(
        prune.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&prune.stderr)
    );
    let prune_out = String::from_utf8_lossy(&prune.stdout);
    assert!(
        prune_out.contains(&format!("skipped {repo_s}")) && prune_out.contains("another folder"),
        "{prune_out}"
    );
    assert!(tree_get(&home).added.contains(&repo_s));

    // 4. Closing the elsewhere session lifts the block and allows removal.
    server::call(
        &home,
        Request::Session(SessionReq::Close { id: wt_sess_id }),
    )
    .unwrap();
    let rm_ok = cli(&home, &["tree", "remove", &repo_s]);
    assert!(
        rm_ok.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&rm_ok.stderr)
    );
    assert!(!tree_get(&home).added.contains(&repo_s));
}
