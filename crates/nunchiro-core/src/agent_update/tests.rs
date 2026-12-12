use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-upd-{tag}-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn executable(path: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    path.to_path_buf()
}

#[test]
fn versions_compare_by_number_and_only_strict_ones_count() {
    assert!(newer(Some("2.1.1000"), Some("2.1.319")));
    assert!(newer(Some("1.2.1"), Some("1.2")));
    assert!(!newer(Some("2.1.319"), Some("2.1.319")));
    assert!(!newer(Some("1.2"), Some("1.2.0")));
    assert!(!newer(Some("0.9.0"), Some("0.10.0")));
    for bad in [
        "9.9.9; touch x",
        "$(touch x)",
        "9",
        "9.",
        ".9",
        "9.9.9-beta",
        "1.2.3.4.5",
        "1.2.3456789012",
        "latest",
        "",
    ] {
        assert!(!newer(Some(bad), Some("1.0.0")), "{bad}");
    }
}

#[test]
fn codex_npm_global_updates_and_cask_does_not() {
    let root = temp("codex");
    let codex = entry(Tool::Codex);
    // An npm global install: `<prefix>/bin/codex` links into `<prefix>/lib/node_modules/@openai/codex/`.
    let npm = executable(&root.join("npm/bin/npm"), "#!/bin/sh\n");
    let js = executable(
        &root.join("npm/lib/node_modules/@openai/codex/bin/codex.js"),
        "#!/bin/sh\n",
    );
    symlink(&js, root.join("npm/bin/codex")).unwrap();
    let (runs, update) = program(codex, &root.join("npm/bin/codex")).expect("npm global codex");
    assert_eq!(runs, npm);
    assert_eq!(update.args, ["install", "-g", "@openai/codex@latest"]);
    assert!(matches!(
        update.install,
        Install::NpmGlobal("@openai/codex")
    ));
    assert_eq!(installer(update).as_deref(), Some("npm"));
    assert_eq!(
        command(codex, update),
        "npm install -g @openai/codex@latest"
    );
    assert_eq!(cask(&root.join("npm/bin/codex")), None);
    // A Homebrew Cask install: never updated here, only the hint names its own command.
    let brewed = executable(
        &root.join("homebrew/Caskroom/codex/0.50.0/codex-aarch64-apple-darwin"),
        "#!/bin/sh\n",
    );
    fs::create_dir_all(root.join("homebrew/bin")).unwrap();
    symlink(&brewed, root.join("homebrew/bin/codex")).unwrap();
    assert!(program(codex, &root.join("homebrew/bin/codex")).is_none());
    assert_eq!(
        cask(&root.join("homebrew/bin/codex")).as_deref(),
        Some("codex")
    );
    // A cask token is only ever plain words: anything else gives no hint.
    let odd = executable(&root.join("brew2/Caskroom/co dex;x/1/codex"), "#!/bin/sh\n");
    assert_eq!(cask(&odd), None);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn path_hint_dedupes_canonical_duplicates() {
    let root = temp("also");
    let version = |n: u32| format!("#!/bin/sh\necho \"codex-cli 0.1.{n}\"\n");
    let used = executable(&root.join("a/codex"), &version(1));
    fs::create_dir_all(root.join("b")).unwrap();
    symlink(&used, root.join("b/codex")).unwrap(); // the used one again: not listed
    let third = executable(&root.join("c/codex"), &version(3));
    fs::create_dir_all(root.join("d")).unwrap();
    symlink(&third, root.join("d/codex")).unwrap(); // a second name for c: listed once
    for (dir, n) in [("e", 5), ("f", 6), ("g", 7)] {
        executable(&root.join(dir).join("codex"), &version(n));
    }
    fs::create_dir_all(root.join("h/codex")).unwrap(); // a folder, not a program
    let dirs = ["a", "b", "c", "c", "d", "h", "e", "f", "g"].map(|d| root.join(d));
    let paths = std::env::join_paths(dirs.iter().chain([&PathBuf::from("rel")])).unwrap();
    let also = also_on_path(&paths, "codex", &root.join("b/codex"));
    let listed: Vec<_> = also.iter().map(|a| a.path.as_str()).collect();
    let want = ["c", "e", "f"].map(|d| root.join(d).join("codex").display().to_string());
    assert_eq!(listed, want);
    assert_eq!(also[0].version.as_deref(), Some("0.1.3"));
    assert_eq!(also[2].version.as_deref(), Some("0.1.6"));
    assert!(also_on_path(&paths, "nothing-here", &used).is_empty());
    fs::remove_dir_all(&root).unwrap();
}

/// A runtime folder as the installer leaves it, `files` beside its install record, named in `agents.toml`.
fn activate(home: &Path, hash: char, version: &str, files: &[&str]) -> String {
    let dir = crate::acp::antigravity_runtime::runtime_root(home).join(hash.to_string().repeat(64));
    let mut sizes = serde_json::Map::new();
    for name in files {
        executable(&dir.join(name), "#!/bin/sh\n");
        sizes.insert(name.to_string(), 10.into());
    }
    let release = if version == "1.4.1" {
        version
    } else {
        "1.5.28-5974023193100288"
    };
    let record = serde_json::json!({"release_id": release, "version": version, "files": sizes});
    fs::write(dir.join(".install-complete.json"), record.to_string()).unwrap();
    let command = dir.join(files[0]).display().to_string();
    let entry = crate::acp::config::Entry {
        name: "antigravity".into(),
        command: command.clone(),
        args: vec![],
        env: vec![],
        display: None,
    };
    crate::acp::add::add(home, entry).unwrap();
    command
}

#[test]
fn runtime_row_marks_newer_when_active_record_is_older() {
    let home = temp("rt-row");
    let none = runtime_row(&home, 7, None);
    assert_eq!((none.installed, none.newer), (None, false));
    assert_eq!(
        none.latest.as_deref(),
        Some(crate::acp::antigravity_runtime::VERSION)
    );
    let legacy = activate(
        &home,
        'a',
        "1.4.1",
        &["agy_acp_server.par", "localharness_external"],
    );
    let row = runtime_row(&home, 7, None);
    assert_eq!(row.installed.as_deref(), Some("1.4.1"));
    assert!(row.newer, "1.4.1 is older than {:?}", row.latest);
    assert_eq!(
        (row.path.as_str(), row.size_bytes),
        (legacy.as_str(), Some(7))
    );
    let current = activate(&home, 'b', "1.5.28", &["antigravity"]);
    let row = runtime_row(&home, 7, None);
    assert_eq!(row.installed.as_deref(), Some("1.5.28"));
    assert!(!row.newer);
    assert_eq!(row.path, current);
    fs::remove_dir_all(&home).unwrap();
}

fn sample_row(tool: Tool) -> Row {
    Row {
        tool,
        path: "/tmp/bin/tool".into(),
        installed: Some("1.0.0".into()),
        latest: Some("1.1.0".into()),
        newer: true,
        can_update: true,
        command: Some("claude update".into()),
        installer: None,
        size_bytes: None,
        also: vec![],
        cask: None,
        run: None,
    }
}

#[test]
fn auto_update_idle_setting_defaults_off_and_fails_closed() {
    assert!(!auto_update_idle_enabled(None));
    assert!(!auto_update_idle_enabled(Some(&serde_json::json!(false))));
    assert!(auto_update_idle_enabled(Some(&serde_json::json!(true))));
    for bad in [
        serde_json::json!(null),
        serde_json::json!("true"),
        serde_json::json!(1),
        serde_json::json!({}),
        serde_json::json!([]),
    ] {
        assert!(!auto_update_idle_enabled(Some(&bad)), "malformed {bad}");
    }
    assert!(check_auto_update_idle(&serde_json::json!(null)).is_ok());
    assert!(check_auto_update_idle(&serde_json::json!(false)).is_ok());
    assert!(check_auto_update_idle(&serde_json::json!(true)).is_ok());
    for bad in [
        serde_json::json!("true"),
        serde_json::json!(1),
        serde_json::json!({}),
    ] {
        assert!(
            check_auto_update_idle(&bad).is_err(),
            "expected error for {bad}"
        );
    }
}

#[test]
fn idle_auto_update_guards_off_live_sessions_cask_unsupported_and_busy() {
    let claude = sample_row(Tool::Claude);
    let mut codex_cask = sample_row(Tool::Codex);
    codex_cask.can_update = false;
    codex_cask.command = None;
    codex_cask.cask = Some("codex".into());

    let mut codex_npm = sample_row(Tool::Codex);
    codex_npm.command = Some("npm install -g @openai/codex@latest".into());
    codex_npm.installer = Some("npm".into());

    let mut aider = sample_row(Tool::Aider);
    aider.can_update = false;
    aider.command = None;

    let mut ag_installed = sample_row(Tool::AntigravityRuntime);
    ag_installed.command = None;
    ag_installed.installed = Some("1.4.1".into());
    ag_installed.latest = Some("1.5.28".into());

    let mut ag_missing = ag_installed.clone();
    ag_missing.installed = None;
    ag_missing.newer = false;

    let attempted = HashMap::new();

    // 1. Toggle OFF (default): always skips.
    assert_eq!(
        pick_idle_auto_update(
            std::slice::from_ref(&claude),
            false,
            false,
            |_| false,
            &attempted
        ),
        None
    );

    // 2. Toggle ON, >= 1 live session of that tool: skips that tool.
    assert_eq!(
        pick_idle_auto_update(
            std::slice::from_ref(&claude),
            true,
            false,
            |t| t == Tool::Claude,
            &attempted
        ),
        None
    );

    // 3. Live session of another tool does not block an idle tool.
    assert_eq!(
        pick_idle_auto_update(
            &[claude.clone(), codex_npm.clone()],
            true,
            false,
            |t| t == Tool::Claude,
            &attempted
        ),
        Some((Tool::Codex, "1.1.0".into()))
    );

    // 4. Homebrew Cask, unsupported tools, and uninstalled runtime: always skipped.
    assert_eq!(
        pick_idle_auto_update(
            &[codex_cask, aider, ag_missing],
            true,
            false,
            |_| false,
            &attempted
        ),
        None
    );

    // 5. Already running an update or sign-in: skips.
    assert_eq!(
        pick_idle_auto_update(
            std::slice::from_ref(&claude),
            true,
            true,
            |_| false,
            &attempted
        ),
        None
    );

    // 6. Toggle ON + 0 live sessions + confirmed official updater: picks Claude or installed Antigravity runtime.
    assert_eq!(
        pick_idle_auto_update(
            std::slice::from_ref(&claude),
            true,
            false,
            |_| false,
            &attempted
        ),
        Some((Tool::Claude, "1.1.0".into()))
    );
    assert_eq!(
        pick_idle_auto_update(&[ag_installed], true, false, |_| false, &attempted),
        Some((Tool::AntigravityRuntime, "1.5.28".into()))
    );

    // 7. Already attempted for the same target version: skips to prevent retry loops.
    let mut done = HashMap::new();
    done.insert(Tool::Claude, "1.1.0".to_string());
    assert_eq!(
        pick_idle_auto_update(&[claude], true, false, |_| false, &done),
        None
    );
}

#[test]
fn tool_matches_live_session_kinds() {
    use crate::api::AgentKind;
    assert!(tool_matches_session(Tool::Claude, AgentKind::Claude, None));
    assert!(!tool_matches_session(Tool::Claude, AgentKind::Codex, None));
    assert!(tool_matches_session(Tool::Codex, AgentKind::Codex, None));
    assert!(tool_matches_session(
        Tool::AntigravityRuntime,
        AgentKind::Acp,
        Some("antigravity")
    ));
    assert!(!tool_matches_session(
        Tool::AntigravityRuntime,
        AgentKind::Acp,
        Some("gemini")
    ));
    assert!(tool_matches_session(
        Tool::Gemini,
        AgentKind::Acp,
        Some("gemini")
    ));
    assert!(!tool_matches_session(Tool::Claude, AgentKind::Shell, None));
}

#[test]
fn idle_auto_update_triggers_launcher_once_and_logs_errors_quietly() {
    let rows = vec![sample_row(Tool::Claude)];
    let mut attempted = HashMap::new();
    let mut calls = Vec::new();
    // Off -> never triggers.
    assert_eq!(
        run_idle_auto_update_plan(
            &rows,
            false,
            false,
            |_| false,
            |f| f(&mut attempted),
            |tool| {
                calls.push(tool);
                Ok(())
            }
        ),
        None
    );
    assert!(calls.is_empty());

    // Live session -> never triggers.
    assert_eq!(
        run_idle_auto_update_plan(
            &rows,
            true,
            false,
            |t| t == Tool::Claude,
            |f| f(&mut attempted),
            |tool| {
                calls.push(tool);
                Ok(())
            }
        ),
        None
    );
    assert!(calls.is_empty());

    // On + idle -> triggers once; error does not panic and records attempt so it does not loop.
    assert_eq!(
        run_idle_auto_update_plan(
            &rows,
            true,
            false,
            |_| false,
            |f| f(&mut attempted),
            |tool| {
                calls.push(tool);
                Err("simulated start failure".into())
            }
        ),
        None
    );
    assert_eq!(calls, vec![Tool::Claude]);
    assert_eq!(
        attempted.get(&Tool::Claude).map(String::as_str),
        Some("1.1.0")
    );

    // Second pass for same version -> skipped.
    assert_eq!(
        run_idle_auto_update_plan(
            &rows,
            true,
            false,
            |_| false,
            |f| f(&mut attempted),
            |tool| {
                calls.push(tool);
                Ok(())
            }
        ),
        None
    );
    assert_eq!(calls, vec![Tool::Claude]);

    // Newer version -> triggers and returns Some(tool) on success.
    let mut newer_row = sample_row(Tool::Claude);
    newer_row.latest = Some("1.2.0".into());
    assert_eq!(
        run_idle_auto_update_plan(
            &[newer_row],
            true,
            false,
            |_| false,
            |f| f(&mut attempted),
            |tool| {
                calls.push(tool);
                Ok(())
            }
        ),
        Some(Tool::Claude)
    );
    assert_eq!(calls, vec![Tool::Claude, Tool::Claude]);
}
