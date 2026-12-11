//! Daily Lock tests for ACP client filesystem confinement, terminal cwd, TMPDIR, and env stripping.
use super::*;

fn wait_terminal_exit(terms: &Terminals, rx: &mpsc::Receiver<Value>, tid: &str) {
    if terms
        .wait(&json!({"terminalId": tid}), &json!(1))
        .unwrap()
        .is_none()
    {
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("terminal exited in time");
    }
}

#[test]
fn daily_home_root_allows_sibling_workspace_and_grants_for_read_write_and_terminal_cwd() {
    let base = tests::scratch("daily-roots");
    let home = base.join("nunchiro");
    let root = home.join("team/home");
    let workspace = home.join("daily-workspace");
    let granted = base.join("granted");
    let ungranted = base.join("ungranted");
    for d in [&root, &workspace, &granted, &ungranted] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(root.join("home-note.txt"), "home").unwrap();
    std::fs::write(workspace.join("ws-note.txt"), "ws").unwrap();
    std::fs::write(granted.join("grant-note.txt"), "grant").unwrap();
    std::fs::write(ungranted.join("secret.txt"), "secret").unwrap();
    let spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("opencode"),
        None,
        vec![granted.clone()],
    );
    let profile = crate::sandbox::daily::profile_path(&home, "daily-roots");
    let (read_allow, write_allow) = daily_allow_roots(&root, Some((&spec, &profile)));
    let denied = vec![home.clone()];

    // Reads succeed in root (<home>/team/home), sibling workspace, and granted folder.
    assert_eq!(
        read(
            &root,
            &denied,
            &read_allow,
            &json!({"path": root.join("home-note.txt")})
        )
        .unwrap()["content"],
        "home"
    );
    assert_eq!(
        read(
            &root,
            &denied,
            &read_allow,
            &json!({"path": workspace.join("ws-note.txt")})
        )
        .unwrap()["content"],
        "ws"
    );
    assert_eq!(
        read(
            &root,
            &denied,
            &read_allow,
            &json!({"path": granted.join("grant-note.txt")})
        )
        .unwrap()["content"],
        "grant"
    );
    assert!(
        read(
            &root,
            &denied,
            &read_allow,
            &json!({"path": ungranted.join("secret.txt")})
        )
        .is_err()
    );

    // Writes succeed in sibling workspace and granted folder, fail in <home>/team/home and ungranted.
    assert!(
        write(
            &root,
            &denied,
            write_allow.as_deref(),
            &json!({"path": workspace.join("new.txt"), "content": "ok-ws"})
        )
        .is_ok()
    );
    assert!(
        write(
            &root,
            &denied,
            write_allow.as_deref(),
            &json!({"path": granted.join("new.txt"), "content": "ok-grant"})
        )
        .is_ok()
    );
    assert!(
        write(
            &root,
            &denied,
            write_allow.as_deref(),
            &json!({"path": root.join("nope.txt"), "content": "bad"})
        )
        .is_err()
    );
    assert!(
        write(
            &root,
            &denied,
            write_allow.as_deref(),
            &json!({"path": ungranted.join("nope.txt"), "content": "bad"})
        )
        .is_err()
    );
    assert!(
        write(
            &root,
            &denied,
            write_allow.as_deref(),
            &json!({"path": granted.join(".git/config"), "content": "bad"})
        )
        .is_err()
    );

    // Terminal cwd succeeds in workspace and granted folder, fails in <home>/team/home and ungranted.
    if crate::sandbox::seatbelt_available() {
        spec.ensure_workspace().unwrap();
        let policy = crate::sandbox::daily::daily_lock_policy(&spec).unwrap();
        let (out, _rx) = mpsc::sync_channel(8);
        let terms = Terminals {
            root: root.clone(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            out,
            list: Mutex::new(BTreeMap::new()),
            readonly_policy: Some(policy),
            home_lock: true,
            daily_write_allow: write_allow.clone(),
            daily_tmpdir: spec.effective_temp_dir().map(Path::to_path_buf),
        };
        let ok_ws = terms.create(&json!({"command": "/usr/bin/true", "cwd": workspace}));
        assert!(ok_ws.is_ok(), "workspace cwd failed: {ok_ws:?}");
        let ok_grant = terms.create(&json!({"command": "/usr/bin/true", "cwd": granted}));
        assert!(ok_grant.is_ok(), "granted cwd failed: {ok_grant:?}");
        let bad_home = terms.create(&json!({"command": "/usr/bin/true", "cwd": root}));
        assert!(bad_home.is_err(), "team/home cwd should fail: {bad_home:?}");
        let bad_ungranted = terms.create(&json!({"command": "/usr/bin/true", "cwd": ungranted}));
        assert!(
            bad_ungranted.is_err(),
            "ungranted cwd should fail: {bad_ungranted:?}"
        );
        terms.release_all();
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn acp_daily_tmpdir_redirects_env_and_terminal_for_writable_and_readonly() {
    let base = tests::scratch("daily-acp-tmpdir");
    let home = base.join("nunchiro");
    let root = home.join("team/home");
    std::fs::create_dir_all(&root).unwrap();

    let rw = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("opencode"),
        None,
        Vec::new(),
    )
    .for_run(&home, "acp-rw", None);
    let mut env = vec![
        ("TMPDIR".into(), "/tmp".into()),
        ("PATH".into(), "/usr/bin:/bin".into()),
    ];
    set_daily_tmpdir(&mut env, &rw);
    assert_eq!(
        env.iter()
            .find(|(k, _)| k == "TMPDIR")
            .map(|(_, v)| v.as_str()),
        Some(home.join("daily-workspace/.tmp").to_str().unwrap())
    );

    let mut ro = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("opencode"),
        None,
        Vec::new(),
    );
    ro.read_only = true;
    let ro = ro.for_run(&home, "acp-ro", None);
    let mut ro_env = vec![("TMPDIR".into(), "/tmp".into())];
    set_daily_tmpdir(&mut ro_env, &ro);
    assert_eq!(
        ro_env
            .iter()
            .find(|(k, _)| k == "TMPDIR")
            .map(|(_, v)| v.as_str()),
        Some(home.join("daily-tmp/acp-ro").to_str().unwrap())
    );

    if crate::sandbox::seatbelt_available() {
        rw.ensure_workspace().unwrap();
        let policy = crate::sandbox::daily::daily_lock_policy(&rw).unwrap();
        let profile = crate::sandbox::daily::profile_path(&home, "acp-rw");
        let (_, write_allow) = daily_allow_roots(&root, Some((&rw, &profile)));
        let (out, rx) = mpsc::sync_channel(8);
        let terms = Terminals {
            root: root.clone(),
            env,
            out,
            list: Mutex::new(BTreeMap::new()),
            readonly_policy: Some(policy),
            home_lock: true,
            daily_write_allow: write_allow,
            daily_tmpdir: rw.effective_temp_dir().map(Path::to_path_buf),
        };
        let marker = home.join("daily-workspace/.tmp/probe.txt");
        let created = terms
            .create(&json!({
                "command": "/bin/sh",
                "args": ["-c", r#"printf '%s' "$TMPDIR" > "$TMPDIR/probe.txt""#],
                "cwd": rw.workspace,
            }))
            .unwrap();
        let tid = created["terminalId"].as_str().unwrap().to_string();
        wait_terminal_exit(&terms, &rx, &tid);
        let _ = terms.kill(&json!({"terminalId": tid}), true);
        let got = std::fs::read_to_string(&marker).unwrap_or_default();
        assert_eq!(got, home.join("daily-workspace/.tmp").to_string_lossy());
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn acp_daily_terminal_strips_dangerous_env_overrides() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let base = tests::scratch("daily-term-env");
    let home = base.join("nunchiro");
    let root = home.join("team/home");
    std::fs::create_dir_all(&root).unwrap();
    let spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("opencode"),
        None,
        Vec::new(),
    )
    .for_run(&home, "acp-env", None);
    spec.ensure_workspace().unwrap();
    let policy = crate::sandbox::daily::daily_lock_policy(&spec).unwrap();
    let profile = crate::sandbox::daily::profile_path(&home, "acp-env");
    let (_, write_allow) = daily_allow_roots(&root, Some((&spec, &profile)));
    let (out, rx) = mpsc::sync_channel(8);
    let orig_home = base.join("safe-home");
    let terms = Terminals {
        root: root.clone(),
        env: vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("HOME".into(), orig_home.to_string_lossy().into_owned()),
        ],
        out,
        list: Mutex::new(BTreeMap::new()),
        readonly_policy: Some(policy),
        home_lock: true,
        daily_write_allow: write_allow,
        daily_tmpdir: spec.effective_temp_dir().map(Path::to_path_buf),
    };
    let created = terms
        .create(&json!({
            "command": "/usr/bin/env",
            "args": [],
            "cwd": spec.workspace,
            "env": [
                {"name": "DYLD_INSERT_LIBRARIES", "value": "/tmp/evil.dylib"},
                {"name": "LD_PRELOAD", "value": "/tmp/evil.so"},
                {"name": "BASH_ENV", "value": "/tmp/evil.sh"},
                {"name": "ENV", "value": "/tmp/evil.sh"},
                {"name": "ZDOTDIR", "value": "/tmp/evil-zdot"},
                {"name": "NUNCHIRO_TOKEN", "value": "forged"},
                {"name": "CLAUDE_CONFIG_DIR", "value": "/tmp/evil-claude"},
                {"name": "CODEX_HOME", "value": "/tmp/evil-codex"},
                {"name": "PATH", "value": "/tmp/evil-bin"},
                {"name": "TMPDIR", "value": "/tmp"},
                {"name": "HOME", "value": "/tmp/evil-home"},
                {"name": "GH_TOKEN", "value": "ghp_secret"},
                {"name": "AWS_SECRET_ACCESS_KEY", "value": "aws_secret"},
                {"name": "SAFE_TAG", "value": "allowed-ok"}
            ]
        }))
        .unwrap();
    let tid = created["terminalId"].as_str().unwrap().to_string();
    wait_terminal_exit(&terms, &rx, &tid);
    let out = terms.output(&json!({"terminalId": tid})).unwrap();
    let dumped = out["output"].as_str().unwrap_or("").to_string();
    let _ = terms.kill(&json!({"terminalId": tid}), true);
    assert!(
        dumped.contains("SAFE_TAG=allowed-ok"),
        "safe var missing: {dumped}"
    );
    for forbidden in [
        "DYLD_INSERT_LIBRARIES=",
        "LD_PRELOAD=",
        "BASH_ENV=",
        "ENV=/tmp/evil.sh",
        "ZDOTDIR=",
        "NUNCHIRO_TOKEN=",
        "CLAUDE_CONFIG_DIR=",
        "CODEX_HOME=",
        "PATH=/tmp/evil-bin",
        "HOME=/tmp/evil-home",
        "GH_TOKEN=",
        "AWS_SECRET_ACCESS_KEY=",
    ] {
        assert!(
            !dumped.contains(forbidden),
            "forbidden env leaked into daily ACP terminal ({forbidden}): {dumped}"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn acp_daily_state_env_sets_xdg_state_and_cache_under_agent_state() {
    let base = tests::scratch("daily-acp-state-env");
    let home = base.join("nunchiro");
    let spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("opencode"),
        None,
        Vec::new(),
    );
    let mut env = vec![
        ("XDG_STATE_HOME".into(), "/tmp/stale-state".into()),
        ("XDG_CACHE_HOME".into(), "/tmp/stale-cache".into()),
        ("PATH".into(), "/usr/bin:/bin".into()),
    ];
    set_daily_state_env(&mut env, &spec);
    let expected_state = home.join("daily-agent-state/acp-opencode/state");
    let expected_cache = home.join("daily-agent-state/acp-opencode/cache");
    assert_eq!(
        env.iter()
            .find(|(k, _)| k == "XDG_STATE_HOME")
            .map(|(_, v)| v.as_str()),
        Some(expected_state.to_str().unwrap())
    );
    assert_eq!(
        env.iter()
            .find(|(k, _)| k == "XDG_CACHE_HOME")
            .map(|(_, v)| v.as_str()),
        Some(expected_cache.to_str().unwrap())
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn acp_home_seat_stays_seatbelt_confined() {
    if !crate::sandbox::seatbelt_available() {
        eprintln!("skipped: no Seatbelt on this host");
        return;
    }
    let id = crate::store::new_id().unwrap();
    let base = std::fs::canonicalize("/tmp")
        .unwrap()
        .join(format!("ns-acp-home-{}", &id[..8]));
    let home = base.join("nunchiro");
    let user = base.join("fake-user");
    std::fs::create_dir_all(user.join(".codex")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(user.join(".codex/auth.json"), "{\"tokens\":2}").unwrap();
    let mut spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("opencode"),
        None,
        vec![],
    );
    spec.user_home = Some(user.clone());
    let codex_seat =
        crate::sandbox::daily::prepare_seat_codex_home(&home, "codex-seat", None).unwrap();
    std::fs::write(codex_seat.join("auth.json"), "{\"tokens\":1}").unwrap();
    let profile = crate::sandbox::daily::profile_path(&home, "acp-home-1");
    let run = |script: String| {
        let mut env = vec![
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("SSH_AUTH_SOCK".to_string(), "/tmp/agent.sock".to_string()),
        ];
        let (mut cmd, policy) = prepare_spawn_command(
            "/bin/sh",
            &["-c".into(), script],
            &mut env,
            None,
            Some((&spec, &profile)),
        )
        .unwrap();
        assert!(policy.is_some_and(|p| p.contains("(deny file-write*)")));
        assert_eq!(cmd.get_program(), "/usr/bin/sandbox-exec");
        assert!(!env.iter().any(|(k, _)| k == "SSH_AUTH_SOCK"));
        cmd.env_clear()
            .envs(env)
            .current_dir(&spec.workspace)
            .output()
            .unwrap()
    };
    let ok = run(format!(
        "echo ok > '{}'",
        spec.workspace.join("note.txt").display()
    ));
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    for script in [
        format!("echo bad > '{}'", home.join("settings.json").display()),
        format!("echo bad > '{}'", user.join(".codex/config.toml").display()),
        format!("echo bad > '{}'", base.join("outside.txt").display()),
        format!("cat '{}'", codex_seat.join("auth.json").display()),
        format!("cat '{}'", user.join(".codex/auth.json").display()),
    ] {
        let out = run(script.clone());
        assert!(
            !out.status.success(),
            "an ACP Home seat must be refused: {script}"
        );
    }
    assert!(!home.join("settings.json").exists() && !base.join("outside.txt").exists());
    let _ = std::fs::remove_dir_all(&base);
}
