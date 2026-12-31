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
    let (newest, before, before_version) = crate::acp::antigravity_runtime::release_ids();
    let release = match version {
        "1.4.1" => version,
        v if v == before_version => before,
        _ => newest,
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
    let newest = crate::acp::antigravity_runtime::VERSION;
    activate(&home, 'b', "1.5.28", &["antigravity"]);
    let row = runtime_row(&home, 7, None);
    assert_eq!(row.installed.as_deref(), Some("1.5.28"));
    assert!(row.newer);
    let current = activate(&home, 'c', newest, &["antigravity"]);
    let row = runtime_row(&home, 7, None);
    assert_eq!(row.installed.as_deref(), Some(newest));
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
fn idle_auto_update_guards_live_sessions_cask_unsupported_and_busy() {
    let home = temp("idle-guards");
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

    // Install and approve a legacy 1.4.1 managed Antigravity runtime.
    activate(
        &home,
        'a',
        "1.4.1",
        &["agy_acp_server.par", "localharness_external"],
    );
    let view = crate::approval::agent_status(&home, "antigravity").unwrap();
    crate::approval::grant_agent(&home, "antigravity", &view.hash).unwrap();
    let ag_installed = runtime_row(&home, 7, None);
    assert!(ag_installed.newer);

    let mut ag_missing = ag_installed.clone();
    ag_missing.installed = None;
    ag_missing.newer = false;

    let attempted = HashMap::new();

    // 1. Live session of that tool: skips that tool.
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&claude),
            |t| t == Tool::Claude,
            &attempted
        ),
        None
    );

    // 2. Live session of another tool does not block an idle tool.
    assert_eq!(
        pick_idle_auto_update(
            &home,
            &[claude.clone(), codex_npm.clone()],
            |t| t == Tool::Claude,
            &attempted
        ),
        Some((Tool::Codex, "1.1.0".into()))
    );

    // 3. Homebrew Cask, unsupported tools, and uninstalled runtime: always skipped.
    assert_eq!(
        pick_idle_auto_update(
            &home,
            &[codex_cask, aider, ag_missing],
            |_| false,
            &attempted
        ),
        None
    );

    // 4. Busy (e.g. sign-in running): skips via run_idle_auto_update_plan.
    assert_eq!(
        run_idle_auto_update_plan(
            &home,
            std::slice::from_ref(&claude),
            true,
            |_| false,
            |f| f(&mut HashMap::new()),
            |_| Ok(()),
        ),
        None
    );

    // 5. Idle + confirmed official updater: picks Claude or already-approved managed Antigravity runtime.
    assert_eq!(
        pick_idle_auto_update(&home, std::slice::from_ref(&claude), |_| false, &attempted),
        Some((Tool::Claude, "1.1.0".into()))
    );
    assert_eq!(
        pick_idle_auto_update(&home, &[ag_installed], |_| false, &attempted),
        Some((
            Tool::AntigravityRuntime,
            crate::acp::antigravity_runtime::VERSION.into()
        ))
    );

    // 6. Already attempted for the same target version: skips to prevent retry loops.
    let mut done = HashMap::new();
    done.insert(Tool::Claude, "1.1.0".to_string());
    assert_eq!(
        pick_idle_auto_update(&home, &[claude], |_| false, &done),
        None
    );
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn tool_matches_live_session_kinds_and_shared_acp_binaries() {
    use crate::api::AgentKind;
    let home = temp("match-kinds");
    assert!(tool_matches_session(
        &home,
        Tool::Claude,
        AgentKind::Claude,
        None
    ));
    assert!(!tool_matches_session(
        &home,
        Tool::Claude,
        AgentKind::Codex,
        None
    ));
    assert!(tool_matches_session(
        &home,
        Tool::Codex,
        AgentKind::Codex,
        None
    ));
    assert!(tool_matches_session(
        &home,
        Tool::AntigravityRuntime,
        AgentKind::Acp,
        Some("antigravity")
    ));
    assert!(!tool_matches_session(
        &home,
        Tool::AntigravityRuntime,
        AgentKind::Acp,
        Some("hermes")
    ));
    assert!(tool_matches_session(
        &home,
        Tool::Gemini,
        AgentKind::Acp,
        Some("gemini")
    ));
    assert!(!tool_matches_session(
        &home,
        Tool::Claude,
        AgentKind::Shell,
        None
    ));
    // openrouter is bundled; opencode, kimi and glm are removed names a live session may still carry.
    for svc in ["opencode", "kimi", "glm", "openrouter"] {
        assert!(
            tool_matches_session(&home, Tool::Opencode, AgentKind::Acp, Some(svc)),
            "{svc} should match Tool::Opencode"
        );
        assert!(
            !tool_matches_session(&home, Tool::Gemini, AgentKind::Acp, Some(svc)),
            "{svc} must not match Tool::Gemini"
        );
    }
    assert!(tool_matches_session(
        &home,
        Tool::Cursor,
        AgentKind::Acp,
        Some("cursor")
    ));
    // agents.toml lookup: custom ACP agent pointing to /opt/homebrew/bin/opencode or /usr/local/bin/gemini.
    let toml = r#"
[[agent]]
name = "my-custom-oc"
command = "/opt/homebrew/bin/opencode"
args = ["acp"]
env = []

[[agent]]
name = "my-gemini"
command = "/usr/local/bin/gemini"
args = ["--acp"]
env = []
"#;
    fs::write(home.join("agents.toml"), toml).unwrap();
    assert!(tool_matches_session(
        &home,
        Tool::Opencode,
        AgentKind::Acp,
        Some("my-custom-oc")
    ));
    assert!(tool_matches_session(
        &home,
        Tool::Gemini,
        AgentKind::Acp,
        Some("my-gemini")
    ));
    assert!(!tool_matches_session(
        &home,
        Tool::Opencode,
        AgentKind::Acp,
        Some("my-gemini")
    ));
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn idle_auto_update_triggers_launcher_once_and_logs_errors_quietly() {
    let home = temp("plan-launch");
    let rows = vec![sample_row(Tool::Claude)];
    let mut attempted = HashMap::new();
    let mut calls = Vec::new();
    // Busy -> never triggers.
    assert_eq!(
        run_idle_auto_update_plan(
            &home,
            &rows,
            true,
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
            &home,
            &rows,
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

    // Idle -> triggers once; error does not panic and records attempt so it does not loop.
    assert_eq!(
        run_idle_auto_update_plan(
            &home,
            &rows,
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
            &home,
            &rows,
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
            &home,
            &[newer_row],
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
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn kimi_session_blocks_opencode_auto_update() {
    use crate::api::AgentKind;
    let home = temp("kimi-blocks");
    let mut opencode = sample_row(Tool::Opencode);
    opencode.command = Some("npm i -g @opencode/cli@latest".into());
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&opencode),
            |tool| tool_matches_session(&home, tool, AgentKind::Acp, Some("kimi")),
            &HashMap::new()
        ),
        None
    );
}

#[test]
fn openrouter_session_blocks_opencode_auto_update() {
    use crate::api::AgentKind;
    let home = temp("openrouter-blocks");
    assert!(
        tool_matches_session(&home, Tool::Opencode, AgentKind::Acp, Some("openrouter")),
        "openrouter runs through opencode and must block Tool::Opencode updates"
    );
    let mut opencode = sample_row(Tool::Opencode);
    opencode.command = Some("npm i -g @opencode/cli@latest".into());
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&opencode),
            |tool| tool_matches_session(&home, tool, AgentKind::Acp, Some("openrouter")),
            &HashMap::new()
        ),
        None
    );
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn unapproved_or_hand_edited_antigravity_runtime_is_not_auto_updated() {
    // 1. Managed 1.4.1 runtime present in agents.toml, but NEVER approved -> skip!
    let home = temp("ag-unapproved");
    let cmd = activate(
        &home,
        'a',
        "1.4.1",
        &["agy_acp_server.par", "localharness_external"],
    );
    let row = runtime_row(&home, 7, None);
    assert!(row.newer);
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&row),
            |_| false,
            &HashMap::new()
        ),
        None,
        "unapproved managed Antigravity runtime must never be auto-updated"
    );
    assert!(
        start_antigravity_runtime(&home, true).is_err(),
        "auto start must refuse unapproved managed Antigravity runtime"
    );

    // 2. Approved managed 1.4.1 runtime -> eligible!
    let view = crate::approval::agent_status(&home, "antigravity").unwrap();
    crate::approval::grant_agent(&home, "antigravity", &view.hash).unwrap();
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&row),
            |_| false,
            &HashMap::new()
        ),
        Some((
            Tool::AntigravityRuntime,
            crate::acp::antigravity_runtime::VERSION.into()
        ))
    );

    // 3. Hand-edited args on managed runtime (even if re-approved) -> skip!
    crate::acp::add::add(
        &home,
        crate::acp::config::Entry {
            name: "antigravity".into(),
            command: cmd.clone(),
            args: vec!["--custom-flag".into()],
            env: vec![],
            display: None,
        },
    )
    .unwrap();
    // First while Changed (unapproved after edit):
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&row),
            |_| false,
            &HashMap::new()
        ),
        None,
        "changed antigravity entry must never be auto-updated"
    );
    // Even after re-approving the custom args edit:
    let view = crate::approval::agent_status(&home, "antigravity").unwrap();
    crate::approval::grant_agent(&home, "antigravity", &view.hash).unwrap();
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&row),
            |_| false,
            &HashMap::new()
        ),
        None,
        "hand-edited custom args on antigravity entry must never be auto-updated"
    );

    // 4. Hand-edited env on managed runtime (even if approved) -> skip!
    crate::acp::add::add(
        &home,
        crate::acp::config::Entry {
            name: "antigravity".into(),
            command: cmd,
            args: vec![],
            env: vec!["CUSTOM_VAR".into()],
            display: None,
        },
    )
    .unwrap();
    let view = crate::approval::agent_status(&home, "antigravity").unwrap();
    crate::approval::grant_agent(&home, "antigravity", &view.hash).unwrap();
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&row),
            |_| false,
            &HashMap::new()
        ),
        None,
        "hand-edited custom env on antigravity entry must never be auto-updated"
    );

    // 5. Hand-edited custom command outside runtime dir (even if approved) -> skip!
    crate::acp::add::add(
        &home,
        crate::acp::config::Entry {
            name: "antigravity".into(),
            command: "/usr/local/bin/agy".into(),
            args: vec!["acp".into()],
            env: vec![],
            display: None,
        },
    )
    .unwrap();
    let view = crate::approval::agent_status(&home, "antigravity").unwrap();
    crate::approval::grant_agent(&home, "antigravity", &view.hash).unwrap();
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&row),
            |_| false,
            &HashMap::new()
        ),
        None,
        "custom non-runtime antigravity command must never be auto-updated"
    );
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn night_tidy_running_blocks_claude_auto_update() {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            crate::team::tidy_set_running(None);
        }
    }
    let home = temp("tidy-blocks");
    crate::team::tidy_set_running(Some(424242));
    let _reset = Reset;
    let claude = sample_row(Tool::Claude);
    let mut codex = sample_row(Tool::Codex);
    codex.command = Some("npm install -g @openai/codex@latest".into());
    assert_eq!(
        pick_idle_auto_update(
            &home,
            std::slice::from_ref(&claude),
            |_| false,
            &HashMap::new()
        ),
        None,
        "running night tidy headless claude must block Tool::Claude auto-update"
    );
    // Codex is unaffected by Claude night tidy.
    assert_eq!(
        pick_idle_auto_update(&home, &[claude, codex], |_| false, &HashMap::new()),
        Some((Tool::Codex, "1.1.0".into()))
    );
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn tool_is_disabled_respects_agents_off_list() {
    let off = serde_json::json!(["claude", "antigravity"]);
    assert!(tool_is_disabled(Tool::Claude, Some(&off)));
    assert!(tool_is_disabled(Tool::Antigravity, Some(&off)));
    assert!(tool_is_disabled(Tool::AntigravityRuntime, Some(&off)));
    assert!(!tool_is_disabled(Tool::Codex, Some(&off)));
    assert!(!tool_is_disabled(Tool::Opencode, Some(&off)));
    assert!(!tool_is_disabled(Tool::Claude, None));
    assert!(!tool_is_disabled(
        Tool::Claude,
        Some(&serde_json::json!("claude"))
    ));
}

#[test]
fn check_not_updating_blocks_matching_session_starts_only() {
    use crate::api::AgentKind;
    struct Clear(Tool);
    impl Drop for Clear {
        fn drop(&mut self) {
            set_test_running(self.0, false);
        }
    }
    let home = temp("block-start");
    set_test_running(Tool::Opencode, true);
    let _clear = Clear(Tool::Opencode);
    assert!(check_not_updating(&home, AgentKind::Acp, Some("kimi")).is_err());
    assert_eq!(
        check_not_updating(&home, AgentKind::Acp, Some("openrouter")).unwrap_err(),
        "this tool is updating; wait until the update finishes"
    );
    assert_eq!(
        check_not_updating(&home, AgentKind::Acp, Some("opencode")).unwrap_err(),
        "this tool is updating; wait until the update finishes"
    );
    assert!(check_not_updating(&home, AgentKind::Claude, None).is_ok());
    assert!(check_not_updating(&home, AgentKind::Shell, None).is_ok());
    fs::remove_dir_all(&home).unwrap();
}
