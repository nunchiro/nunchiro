use super::*;
use std::os::unix::net::UnixListener;

fn scratch(name: &str) -> PathBuf {
    // Short `/tmp` path so `<home>/core.sock` stays under macOS `SUN_LEN` (104 bytes).
    let id = crate::store::new_id().unwrap();
    let dir = PathBuf::from("/tmp").join(format!("ns-dl-{name}-{}", &id[..8]));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

#[test]
fn sbpl_generation_allows_expected_paths_and_rejects_traversal_or_injection() {
    let root = scratch("sbpl");
    let home = root.join("home");
    let granted = root.join("granted-docs");
    let cfg = root.join("codex-cfg");
    for d in [&home, &granted, &cfg] {
        fs::create_dir_all(d).unwrap();
    }
    let spec = DailyLock {
        nunchiro_home: home.clone(),
        user_home: None,
        agent_kind: AgentKind::Codex,
        account_dir: None,
        workspace: daily_workspace(&home),
        granted_folders: vec![granted.clone()],
        agent_config_dirs: vec![cfg.clone()],
        agent_config_files: vec![],
        core_sock: home.join("core.sock"),
        home_writable_dirs: vec![home.join("hook-journal")],
        home_writable_files: vec![],
        temp_dirs: vec![daily_workspace(&home).join(".tmp")],
        read_only: false,
        codex_home: None,
        shared_codex_home: None,
        antigravity_seat_dir: None,
    };
    let policy = daily_lock_policy(&spec).unwrap();
    assert!(policy.contains("(deny file-write*)"), "{policy}");
    assert!(
        policy.contains(&format!(
            "(subpath \"{}\")",
            daily_workspace(&home).display()
        )),
        "{policy}"
    );
    assert!(
        policy.contains(&format!("(subpath \"{}\")", granted.display())),
        "{policy}"
    );
    assert!(
        policy.contains(&format!("(subpath \"{}\")", cfg.display())),
        "{policy}"
    );
    assert!(
        !policy.contains(&format!(
            "(allow file-write* (literal \"{}\"))",
            home.join("core.sock").display()
        )),
        "core.sock must not grant file-write*: {policy}"
    );
    assert!(
        policy.contains(&format!(
            "(deny file-write-unlink (literal \"{}\"))",
            home.join("core.sock").display()
        )),
        "{policy}"
    );
    assert!(
        policy.contains(&format!(
            "(allow network-outbound (local unix-socket (path-literal \"{}\")))",
            home.join("core.sock").display()
        )),
        "{policy}"
    );
    // Must NEVER allow nunchiro_home itself as a subpath!
    assert!(
        !policy.contains(&format!("(subpath \"{}\")", home.display())),
        "nunchiro_home root must never be writable: {policy}"
    );
    // Must NEVER globally allow /tmp or /private/tmp!
    assert!(
        !policy.contains("(subpath \"/tmp\")") && !policy.contains("(subpath \"/private/tmp\")"),
        "daily policy must not globally allow /tmp: {policy}"
    );

    // Rejects `..` traversal in workspace, granted folders, and config dirs.
    let mut bad = spec.clone();
    bad.granted_folders = vec![granted.join("../escape")];
    assert!(daily_lock_policy(&bad).is_err());

    let mut bad_ws = spec.clone();
    bad_ws.workspace = home.join("daily-workspace/../team");
    assert!(daily_lock_policy(&bad_ws).is_err());

    // Rejects quotes, backslashes, and control characters (SBPL injection).
    for evil in [
        "/tmp/bad\"quote",
        "/tmp/bad\\slash",
        "/tmp/bad\nline",
        "/tmp/bad\0nul",
    ] {
        let mut inj = spec.clone();
        inj.granted_folders = vec![PathBuf::from(evil)];
        assert!(
            daily_lock_policy(&inj).is_err(),
            "expected injection path to fail: {evil:?}"
        );
    }

    // Rejects granted folder equal to nunchiro_home, parent of nunchiro_home, inside nunchiro_home, or `/`.
    for bad_dir in [
        home.clone(),
        root.clone(),
        home.join("team"),
        PathBuf::from("/"),
    ] {
        let mut wide = spec.clone();
        wide.granted_folders = vec![bad_dir.clone()];
        assert!(
            daily_lock_policy(&wide).is_err(),
            "must refuse wide/home granted folder: {}",
            bad_dir.display()
        );
    }

    // Spaces and parentheses in folder names are safely quoted as SBPL literals.
    let spaced = root.join("My Folder (2026)");
    fs::create_dir_all(&spaced).unwrap();
    let mut with_spaces = spec.clone();
    with_spaces.granted_folders = vec![spaced.clone()];
    let p_spaces = daily_lock_policy(&with_spaces).unwrap();
    assert!(
        p_spaces.contains(&format!("(subpath \"{}\")", spaced.display())),
        "{p_spaces}"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn fail_closed_when_seatbelt_unavailable() {
    assert!(check_daily_seatbelt(false).is_err());
    assert!(check_daily_seatbelt(true).is_ok());

    let _guard = override_seatbelt_available(false);
    assert!(!daily_seatbelt_available());
    let root = scratch("failclosed");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let prof = profile_path(&home, "s1");

    let mut argv = vec![OsString::from("/bin/echo"), OsString::from("hi")];
    let err = wrap_daily_argv(&spec, &prof, &mut argv).unwrap_err();
    assert!(err.contains("Seatbelt"), "{err}");
    assert_eq!(argv[0], OsString::from("/bin/echo"));
    assert!(!prof.exists());

    let err_cmd = wrap_daily_command(&spec, &prof, "/bin/echo", &["hi".into()]).unwrap_err();
    assert!(err_cmd.contains("Seatbelt"), "{err_cmd}");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn strip_dev_env_removes_credentials_and_preserves_runtime_vars() {
    let mut env = vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("HOME".into(), "/Users/tester".into()),
        ("NUNCHIRO_HOME".into(), "/tmp/nunchiro".into()),
        ("NUNCHIRO_SOCKET".into(), "/tmp/nunchiro/core.sock".into()),
        ("NUNCHIRO_SESSION".into(), "sess-1".into()),
        ("GEMINI_API_KEY".into(), "keep-provider-key".into()),
        ("SSH_AUTH_SOCK".into(), "/tmp/ssh-agent.sock".into()),
        ("GH_TOKEN".into(), "ghp_secret".into()),
        ("GITHUB_TOKEN".into(), "ghs_secret".into()),
        ("AWS_ACCESS_KEY_ID".into(), "AKIA_TEST".into()),
        ("AWS_SECRET_ACCESS_KEY".into(), "aws_secret".into()),
        ("AWS_SESSION_TOKEN".into(), "aws_sess".into()),
        ("AWS_PROFILE".into(), "prod".into()),
        ("NPM_TOKEN".into(), "npm_secret".into()),
        ("aws_region".into(), "us-east-1".into()),
    ];
    strip_dev_env(&mut env);
    let keys: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
    for kept in [
        "PATH",
        "HOME",
        "NUNCHIRO_HOME",
        "NUNCHIRO_SOCKET",
        "NUNCHIRO_SESSION",
        "GEMINI_API_KEY",
    ] {
        assert!(keys.contains(&kept), "expected {kept} kept: {keys:?}");
    }
    for stripped in [
        "SSH_AUTH_SOCK",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
        "AWS_PROFILE",
        "NPM_TOKEN",
        "aws_region",
    ] {
        assert!(
            !keys.contains(&stripped),
            "expected {stripped} stripped: {keys:?}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_allows_workspace_granted_config_sock_and_denies_home_and_ungranted() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch("live");
    let home = root.join("home");
    let granted = root.join("granted");
    let ungranted = root.join("ungranted-project");
    for d in [&home, &granted, &ungranted] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(home.join("settings.json"), "{\"ok\":true}\n").unwrap();
    fs::write(home.join("bots.json"), "[]\n").unwrap();
    fs::write(ungranted.join("code.rs"), "fn main() {}\n").unwrap();

    let sock_path = home.join("core.sock");
    let _listener = UnixListener::bind(&sock_path).unwrap();

    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![granted.clone()]);
    let agent_cfg = spec.agent_config_dirs[0].clone();
    spec.core_sock = sock_path.clone();
    let prof = profile_path(&home, "live1");

    let run = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script.into()]).unwrap();
        cmd.current_dir(&spec.workspace).output().unwrap()
    };

    // 1) Allowed: write inside daily-workspace, granted folder, and agent config dir.
    let ws_file = spec.workspace.join("note.txt");
    let granted_file = granted.join("report.md");
    let cfg_file = agent_cfg.join("state.json");
    let out = run(&format!(
        "echo ws > '{}' && echo gr > '{}' && echo cfg > '{}'",
        ws_file.display(),
        granted_file.display(),
        cfg_file.display()
    ));
    assert!(
        out.status.success(),
        "allowed writes must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(ws_file.exists() && granted_file.exists() && cfg_file.exists());

    // 2) Allowed: connecting to core.sock.
    let py = format!(
        "import socket; s=socket.socket(socket.AF_UNIX); s.connect('{}'); s.close()",
        sock_path.display()
    );
    let out = run(&format!("python3 -c \"{py}\""));
    assert!(
        out.status.success(),
        "core.sock connect must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 3) Denied: writing to <home>/settings.json, <home>/bots.json, <home>/outside.txt,
    //    ungranted sibling directory, and the profile file itself!
    for (label, target) in [
        ("settings.json", home.join("settings.json")),
        ("bots.json", home.join("bots.json")),
        ("outside.txt", home.join("outside.txt")),
        ("ungranted file", ungranted.join("pwned.rs")),
        ("ungranted existing", ungranted.join("code.rs")),
        ("profile tamper", prof.clone()),
    ] {
        let out = run(&format!("echo hacked > '{}'", target.display()));
        assert!(
            !out.status.success(),
            "write to {label} ({}) must be denied",
            target.display()
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("Operation not permitted") || stderr.contains("Permission denied"),
            "expected EPERM/EACCES for {label}, got: {stderr}"
        );
    }
    assert_eq!(
        fs::read_to_string(home.join("settings.json")).unwrap(),
        "{\"ok\":true}\n"
    );
    assert!(!home.join("outside.txt").exists());
    assert!(!ungranted.join("pwned.rs").exists());
    assert_eq!(
        fs::read_to_string(ungranted.join("code.rs")).unwrap(),
        "fn main() {}\n"
    );

    // 4) Denied: symlink inside daily-workspace pointing out to <home>/settings.json.
    let link = spec.workspace.join("escape-settings");
    std::os::unix::fs::symlink(home.join("settings.json"), &link).unwrap();
    let out = run(&format!("echo hacked > '{}'", link.display()));
    assert!(
        !out.status.success(),
        "write via symlink to settings.json must fail"
    );
    assert_eq!(
        fs::read_to_string(home.join("settings.json")).unwrap(),
        "{\"ok\":true}\n"
    );

    remove_daily_profile(&home, "live1");
    assert!(!prof.exists());
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn core_sock_cannot_be_unlinked_or_rebound_but_connect_works() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch("sock");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let sock = home.join("core.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4];
            let _ = stream.read_exact(&mut buf);
            let _ = stream.write_all(b"pong");
        }
    });

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let prof = profile_path(&home, "sock1");
    let run = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script.into()]).unwrap();
        cmd.current_dir(&spec.workspace).output().unwrap()
    };

    let rm = run(&format!("rm '{}'", sock.display()));
    assert!(!rm.status.success(), "rm core.sock must be denied");
    assert!(sock.exists(), "core.sock must remain present");

    let mv = run(&format!(
        "mv '{}' '{}'",
        sock.display(),
        spec.workspace.join("moved.sock").display()
    ));
    assert!(!mv.status.success(), "mv core.sock must be denied");

    let py_conn = format!(
        "import socket; s=socket.socket(socket.AF_UNIX); s.connect('{}'); s.sendall(b'ping'); assert s.recv(4)==b'pong'; s.close()",
        sock.display()
    );
    let conn = run(&format!("python3 -c \"{py_conn}\""));
    assert!(
        conn.status.success(),
        "connect + send/recv on core.sock must succeed: {}",
        String::from_utf8_lossy(&conn.stderr)
    );
    let _ = server.join();

    // Even if socket file is absent, seat must not bind a fake core.sock.
    let _ = fs::remove_file(&sock);
    let py_bind = format!(
        "import socket; s=socket.socket(socket.AF_UNIX); s.bind('{}'); s.close()",
        sock.display()
    );
    let bind = run(&format!("python3 -c \"{py_bind}\""));
    assert!(!bind.status.success(), "bind on core.sock must be denied");

    remove_daily_profile(&home, "sock1");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_denies_reads_of_home_secrets() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch("secread");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    for name in [
        "core.token",
        "tokens.json",
        "extensions.key",
        "schedule.key",
        "accounts.json",
        "approvals.json",
    ] {
        fs::write(home.join(name), "top-secret\n").unwrap();
    }
    let fake_user = root.join("fake-user");
    for d in [".ssh", ".aws", ".claude", ".codex"] {
        fs::create_dir_all(fake_user.join(d)).unwrap();
    }
    fs::write(fake_user.join(".ssh/id_test"), "ssh-priv\n").unwrap();
    fs::write(fake_user.join(".aws/credentials"), "aws-priv\n").unwrap();
    fs::write(fake_user.join(".npmrc"), "//registry/:_authToken=secret\n").unwrap();
    fs::write(fake_user.join(".netrc"), "machine ex password secret\n").unwrap();
    fs::write(fake_user.join(".git-credentials"), "https://u:p@ex\n").unwrap();
    fs::write(fake_user.join(".claude/settings.json"), "{}\n").unwrap();
    fs::write(fake_user.join(".codex/auth.json"), "{\"ok\":true}\n").unwrap();
    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec.user_home = Some(fake_user.clone());
    let prof = profile_path(&home, "secread1");
    let run = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script.into()]).unwrap();
        cmd.current_dir(&spec.workspace).output().unwrap()
    };
    for name in [
        "core.token",
        "CORE.TOKEN",
        "tokens.json",
        "extensions.key",
        "schedule.key",
        "accounts.json",
        "approvals.json",
    ] {
        let p = home.join(name);
        let out = run(&format!("cat '{}'", p.display()));
        assert!(
            !out.status.success(),
            "reading {name} must be denied; stdout={}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    for rel in [
        ".ssh/id_test",
        ".aws/credentials",
        ".npmrc",
        ".netrc",
        ".git-credentials",
        ".claude/settings.json",
    ] {
        let p = fake_user.join(rel);
        let out = run(&format!("cat '{}'", p.display()));
        assert!(!out.status.success(), "reading {rel} must be denied");
    }
    // Codex seat can read ~/.codex/auth.json (read-only) but cannot write ~/.codex/config.toml.
    let read_codex = run(&format!(
        "cat '{}'",
        fake_user.join(".codex/auth.json").display()
    ));
    assert!(read_codex.status.success(), "Codex must read auth.json");
    let write_codex = run(&format!(
        "echo bad > '{}'",
        fake_user.join(".codex/config.toml").display()
    ));
    assert!(
        !write_codex.status.success(),
        "Codex must not write ~/.codex/config.toml"
    );
    remove_daily_profile(&home, "secread1");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn symlink_roots_rejected_and_cannot_be_moved_under_seatbelt() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch("symroot");
    let home = root.join("home");
    let folders = home.join("folders");
    fs::create_dir_all(&folders).unwrap();
    let hj = home.join("hook-journal");
    std::os::unix::fs::symlink(&folders, &hj).unwrap();

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    assert!(
        daily_lock_policy(&spec).is_err(),
        "symlinked hook-journal must be rejected"
    );

    // Replace with real dir and verify live Seatbelt prevents moving/unlinking root dirs.
    fs::remove_file(&hj).unwrap();
    fs::create_dir_all(&hj).unwrap();
    let prof = profile_path(&home, "symroot1");
    let run = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script.into()]).unwrap();
        cmd.current_dir(&spec.workspace).output().unwrap()
    };
    let mv_hj = run(&format!(
        "mv '{}' '{}'",
        hj.display(),
        spec.workspace.join("moved-hj").display()
    ));
    assert!(!mv_hj.status.success(), "mv hook-journal must be denied");
    assert!(hj.is_dir(), "hook-journal must remain in place");

    let mv_ws = run(&format!(
        "mv '{}' '{}'",
        spec.workspace.display(),
        home.join("moved-ws").display()
    ));
    assert!(!mv_ws.status.success(), "mv daily-workspace must be denied");

    // Writing inside hook-journal and daily-workspace must still succeed.
    let inside = run(&format!(
        "echo ok > '{}' && echo ok > '{}'",
        hj.join("ev.json").display(),
        spec.workspace.join("ok.txt").display()
    ));
    assert!(
        inside.status.success(),
        "writes inside roots must succeed: {}",
        String::from_utf8_lossy(&inside.stderr)
    );
    remove_daily_profile(&home, "symroot1");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn agent_config_is_isolated_under_daily_agent_state_never_global_or_other() {
    let root = scratch("agentiso");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let codex = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    assert_eq!(
        codex.agent_config_dirs,
        vec![home.join("daily-agent-state").join("codex")]
    );
    assert!(codex.agent_config_files.is_empty());

    let ag = DailyLock::for_home(&home, AgentKind::Acp, Some("antigravity"), None, vec![]);
    assert_eq!(
        ag.agent_config_dirs,
        vec![home.join("daily-agent-state").join("acp-antigravity")]
    );

    let ssh_acp = DailyLock::for_home(&home, AgentKind::Acp, Some("ssh"), None, vec![]);
    assert_eq!(
        ssh_acp.agent_config_dirs,
        vec![home.join("daily-agent-state").join("acp-ssh")]
    );
    let policy = daily_lock_policy(&ssh_acp).unwrap();
    assert!(
        !ssh_acp
            .agent_config_dirs
            .iter()
            .any(|d| d.to_string_lossy().contains("/.ssh")),
        "{:?}",
        ssh_acp.agent_config_dirs
    );
    assert!(!policy.contains("/.config/ssh"), "{policy}");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_allows_hook_journal_write_without_chmod_on_home() {
    if !super::super::seatbelt_available() {
        return;
    }
    if std::env::var_os("NUNCHIRO_TEST_JOURNAL_IN_SEATBELT").is_some() {
        let home = PathBuf::from(std::env::var_os("NUNCHIRO_TEST_JOURNAL_HOME").unwrap());
        let ev = crate::queue::journal::Event::new(
            "s1".into(),
            "PreToolUse".into(),
            serde_json::json!({"tool": "Bash"}),
        )
        .unwrap();
        crate::queue::journal::write(&home, &ev).unwrap();
        return;
    }
    let root = scratch("journal");
    let home = root.join("home");
    crate::store::private_dir(&home).unwrap();
    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let prof = profile_path(&home, "journal1");
    let exe = std::env::current_exe().unwrap();
    let mut cmd = wrap_daily_command(
        &spec,
        &prof,
        exe.to_str().unwrap(),
        &[
            "--exact".into(),
            "sandbox::daily::tests::live_seatbelt_allows_hook_journal_write_without_chmod_on_home"
                .into(),
            "--nocapture".into(),
        ],
    )
    .unwrap();
    cmd.env("NUNCHIRO_TEST_JOURNAL_IN_SEATBELT", "1")
        .env("NUNCHIRO_TEST_JOURNAL_HOME", &home);
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "journal::write inside Seatbelt must succeed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    remove_daily_profile(&home, "journal1");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_tmpdir_works_for_writable_and_readonly_home_seats() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch("tmpdir");
    let home = root.join("home");
    crate::store::private_dir(&home).unwrap();
    for ro in [false, true] {
        let mut base = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
        base.read_only = ro;
        let id = if ro { "ro1" } else { "rw1" };
        let spec = base.for_run(&home, id, None);
        let tmp = spec
            .effective_temp_dir()
            .expect("effective temp dir")
            .to_path_buf();
        if ro {
            assert!(
                !tmp.starts_with(&spec.workspace),
                "ro temp dir must be outside workspace"
            );
        }
        let prof = profile_path(&home, id);
        let mut cmd = wrap_daily_command(
            &spec,
            &prof,
            "/bin/sh",
            &["-c".into(), "mktemp \"$TMPDIR/t.XXXXXX\" >/dev/null".into()],
        )
        .unwrap();
        cmd.env("TMPDIR", &tmp);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "mktemp under TMPDIR (ro={ro}) must succeed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        remove_daily_profile(&home, id);
        if ro {
            assert!(
                !tmp.exists(),
                "remove_daily_profile must clean daily-tmp/{id}"
            );
        }
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn per_seat_codex_home_copies_auth_json_0600_without_following_symlinks() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = scratch("seatcodex");
    let home = root.join("home");
    let acct = home.join("accounts/codex/acct-a");
    fs::create_dir_all(acct.join("sessions")).unwrap();
    fs::write(acct.join("auth.json"), "{\"tokens\":\"a\"}\n").unwrap();
    fs::set_permissions(acct.join("auth.json"), fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(acct.join("config.toml"), "model = \"o3\"\n").unwrap();
    fs::write(acct.join("state_5.sqlite"), "db").unwrap();

    let dir = prepare_seat_codex_home(&home, "seat-1", Some(&acct)).unwrap();
    assert_eq!(dir, home.join("codex-seats/seat-1"));
    let auth = dir.join("auth.json");
    assert_eq!(fs::read_to_string(&auth).unwrap(), "{\"tokens\":\"a\"}\n");
    let mode = fs::symlink_metadata(&auth).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "per-seat auth.json must be 0600, got {mode:o}");
    assert_eq!(
        fs::read_to_string(dir.join("config.toml")).unwrap(),
        "model = \"o3\"\n"
    );
    assert!(
        !dir.join("state_5.sqlite").exists(),
        "state DB is never copied"
    );
    assert!(!dir.join("sessions").exists(), "sessions are never copied");
    let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);

    // Each start copies the account's current auth.json again.
    fs::write(acct.join("auth.json"), "{\"tokens\":\"b\"}\n").unwrap();
    prepare_seat_codex_home(&home, "seat-1", Some(&acct)).unwrap();
    assert_eq!(fs::read_to_string(&auth).unwrap(), "{\"tokens\":\"b\"}\n");

    // A symlink planted at the destination is replaced, never written through.
    let victim = root.join("victim.txt");
    fs::write(&victim, "keep").unwrap();
    fs::remove_file(&auth).unwrap();
    symlink(&victim, &auth).unwrap();
    prepare_seat_codex_home(&home, "seat-1", Some(&acct)).unwrap();
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
    assert!(fs::symlink_metadata(&auth).unwrap().file_type().is_file());

    // A symlinked source is refused, and nothing is copied.
    let secret = root.join("secret.json");
    fs::write(&secret, "{\"secret\":1}").unwrap();
    let acct_link = home.join("accounts/codex/acct-link");
    fs::create_dir_all(&acct_link).unwrap();
    symlink(&secret, acct_link.join("auth.json")).unwrap();
    assert!(prepare_seat_codex_home(&home, "seat-2", Some(&acct_link)).is_err());
    assert!(!home.join("codex-seats/seat-2/auth.json").exists());

    // A source that is not a regular file, or is too large, is refused.
    let acct_dir = home.join("accounts/codex/acct-dir");
    fs::create_dir_all(acct_dir.join("auth.json")).unwrap();
    assert!(prepare_seat_codex_home(&home, "seat-3", Some(&acct_dir)).is_err());
    let acct_big = home.join("accounts/codex/acct-big");
    fs::create_dir_all(&acct_big).unwrap();
    fs::write(acct_big.join("auth.json"), vec![b'x'; 2 * 1024 * 1024]).unwrap();
    assert!(prepare_seat_codex_home(&home, "seat-4", Some(&acct_big)).is_err());

    // A symlinked per-seat folder is refused, and so is a key that is not a plain id.
    let seats = home.join("codex-seats");
    let elsewhere = root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    symlink(&elsewhere, seats.join("seat-5")).unwrap();
    assert!(prepare_seat_codex_home(&home, "seat-5", Some(&acct)).is_err());
    assert!(!elsewhere.join("auth.json").exists());
    for bad in ["", "..", "a/b", "seat 1"] {
        assert!(
            prepare_seat_codex_home(&home, bad, Some(&acct)).is_err(),
            "{bad:?}"
        );
    }

    // A source without auth.json leaves no stale copy behind; no source at all copies nothing.
    fs::remove_file(acct.join("auth.json")).unwrap();
    prepare_seat_codex_home(&home, "seat-1", Some(&acct)).unwrap();
    assert!(!auth.exists());
    let bare = prepare_seat_codex_home(&home, "seat-6", None).unwrap();
    assert!(bare.is_dir() && fs::read_dir(&bare).unwrap().next().is_none());

    // User dotfile symlinks (outside managed accounts/) are allowed when targeting an owned,
    // non-world-writable regular file, and rejected when world-writable or targeting a directory.
    let dotfiles = root.join("dotfiles");
    let user_codex = root.join("user-codex");
    fs::create_dir_all(&dotfiles).unwrap();
    fs::create_dir_all(&user_codex).unwrap();
    let cfg_target = dotfiles.join("config.toml");
    fs::write(&cfg_target, "model = \"gpt-5\"\n").unwrap();
    fs::set_permissions(&cfg_target, fs::Permissions::from_mode(0o644)).unwrap();
    symlink(&cfg_target, user_codex.join("config.toml")).unwrap();
    let dot_dir = prepare_seat_codex_home(&home, "seat-dot", Some(&user_codex)).unwrap();
    assert_eq!(
        fs::read_to_string(dot_dir.join("config.toml")).unwrap(),
        "model = \"gpt-5\"\n"
    );
    // Group-writable and world-writable symlink targets are refused.
    fs::set_permissions(&cfg_target, fs::Permissions::from_mode(0o664)).unwrap();
    assert!(prepare_seat_codex_home(&home, "seat-dot-gw", Some(&user_codex)).is_err());
    fs::set_permissions(&cfg_target, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(prepare_seat_codex_home(&home, "seat-dot-ww", Some(&user_codex)).is_err());

    let _ = fs::remove_dir_all(root);
}

#[test]
fn codex_seat_reads_no_shared_codex_home() {
    let base =
        std::env::temp_dir().join(format!("ns-seat-reads-{}", crate::store::new_id().unwrap()));
    let home = base.join("nunchiro");
    let user = base.join("user");
    let acct = home.join("accounts/codex/acct-1");
    let core_codex = base.join("core-codex");
    for dir in [&acct, &user.join(".codex"), &core_codex] {
        fs::create_dir_all(dir).unwrap();
    }
    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, Some(&acct), vec![]);
    spec.user_home = Some(user.clone());
    spec.shared_codex_home = Some(core_codex.clone());
    spec.codex_home = Some(prepare_seat_codex_home(&home, "seat-1", Some(&acct)).unwrap());
    let policy = daily_lock_policy(&spec).unwrap();
    let lines: Vec<&str> = policy.lines().collect();
    let last = |needle: &str, rule: &str| {
        lines
            .iter()
            .rposition(|l| l.starts_with(rule) && l.contains(needle))
    };
    let acct_text = acct.display().to_string();
    let allowed = last(&acct_text, "(allow file-read*").unwrap_or(0);
    for shared in [user.join(".codex"), core_codex, acct] {
        let shared = shared.display().to_string();
        let denied = last(&shared, "(deny file-read*");
        assert!(
            denied.is_some_and(|d| d > allowed),
            "{shared} stays readable:\n{policy}"
        );
    }
    let _ = fs::remove_dir_all(&base);
}

/// The startup sweep removes only seat homes under `codex-seats` whose row is gone. It never touches
/// `daily-agent-state/codex/seats` (a folder a seat writes: a real one or a link to an outside folder), and walks no
/// seat-homes folder reached through a link.
#[test]
fn startup_sweep_leaves_daily_agent_state_alone_and_walks_no_link() {
    let root =
        std::env::temp_dir().join(format!("ns-seat-sweep-{}", crate::store::new_id().unwrap()));
    let home = root.join("home");
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "kept").unwrap();
    let planted = home.join("daily-agent-state/codex/seats");
    fs::create_dir_all(planted.join("old-1")).unwrap();
    fs::write(planted.join("old-1/auth.json"), "{}").unwrap();
    let kept = prepare_seat_codex_home(&home, "live-1", None).unwrap();
    let gone = prepare_seat_codex_home(&home, "gone-1", None).unwrap();
    sweep_seat_codex_homes(&home, |name| name == "live-1");
    assert!(
        planted.join("old-1/auth.json").is_file(),
        "the sweep removed a folder a seat writes"
    );
    assert!(kept.is_dir() && !gone.exists());
    // The same folder as a link to an outside folder: the link and what it points at both stay.
    fs::remove_dir_all(&planted).unwrap();
    std::os::unix::fs::symlink(&outside, &planted).unwrap();
    sweep_seat_codex_homes(&home, |_| false);
    assert!(fs::symlink_metadata(&planted).is_ok_and(|m| m.file_type().is_symlink()));
    assert_eq!(
        fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "kept"
    );
    // A link in place of the seat homes' folder is never walked.
    let seats = kept.parent().unwrap().to_path_buf();
    fs::remove_dir_all(&seats).unwrap();
    std::os::unix::fs::symlink(&outside, &seats).unwrap();
    sweep_seat_codex_homes(&home, |_| false);
    assert_eq!(
        fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "kept"
    );
    let _ = fs::remove_dir_all(&root);
}

/// A seat home with more than 1000 top-level entries is refused before anything is moved: each move is one rename,
/// and a model switch refreshes under the session registry lock.
#[test]
fn seat_home_refresh_refuses_a_home_with_too_many_entries() {
    let root = scratch("seatmany");
    let home = root.join("home");
    let dir = prepare_seat_codex_home(&home, "seat-1", None).unwrap();
    for n in 0..1001 {
        std::os::unix::fs::symlink("/nonexistent", dir.join(format!("l{n}"))).unwrap();
    }
    let err = prepare_seat_codex_home(&home, "seat-1", None).unwrap_err();
    assert!(err.contains("more than 1000"), "{err}");
    assert!(
        fs::symlink_metadata(dir.join("l0")).is_ok(),
        "an entry was moved"
    );
    let seats = fs::read_dir(home.join("codex-seats")).unwrap().flatten();
    assert!(
        !seats
            .into_iter()
            .any(|e| e.file_name().to_string_lossy().starts_with(".trash-")),
        "a trash folder was made"
    );
    let _ = fs::remove_dir_all(&root);
}

/// A seat home's refresh may run under the session registry lock (a model switch), and the seat decides how much it
/// planted: the refresh only moves it into a core-only folder in `codex-seats`, deleted later off the lock or by the
/// next startup sweep, which never takes that folder for a seat home.
#[test]
fn seat_home_refresh_moves_planted_files_aside_and_deletes_nothing() {
    let root = scratch("seattrash");
    let home = root.join("home");
    let dir = prepare_seat_codex_home(&home, "seat-1", None).unwrap();
    fs::create_dir_all(dir.join("plugins/deep")).unwrap();
    fs::write(dir.join("plugins/deep/x"), "planted").unwrap();
    fs::write(dir.join("hooks.json"), "{}").unwrap();
    prepare_seat_codex_home(&home, "seat-1", None).unwrap();
    assert!(!dir.join("plugins").exists() && !dir.join("hooks.json").exists());
    let trash = |home: &Path| -> Vec<PathBuf> {
        let seats = home.join("codex-seats");
        let names = fs::read_dir(seats).unwrap().flatten();
        let names = names.filter(|e| e.file_name().to_string_lossy().starts_with(".trash-"));
        names.map(|e| e.path()).collect()
    };
    let moved = trash(&home);
    assert_eq!(moved.len(), 1, "the planted files were deleted in place");
    assert_eq!(
        fs::read_to_string(moved[0].join("plugins/deep/x")).unwrap(),
        "planted"
    );
    assert!(moved[0].join("hooks.json").is_file());
    sweep_seat_codex_homes(&home, |_| true);
    assert!(trash(&home).is_empty(), "a leftover trash folder stayed");
    assert!(dir.is_dir(), "the sweep removed a kept seat home");
    // Off the lock, the seat's own trash is deleted; another seat's stays.
    let other = prepare_seat_codex_home(&home, "seat-10", None).unwrap();
    fs::write(dir.join("hooks.json"), "{}").unwrap();
    fs::write(other.join("hooks.json"), "{}").unwrap();
    prepare_seat_codex_home(&home, "seat-1", None).unwrap();
    prepare_seat_codex_home(&home, "seat-10", None).unwrap();
    assert_eq!(trash(&home).len(), 2);
    empty_seat_trash(&home, "seat-1");
    let left = trash(&home);
    assert_eq!(left.len(), 1);
    assert!(left[0].join("hooks.json").is_file() && left[0].to_string_lossy().contains("seat-10."));
    let _ = fs::remove_dir_all(&root);
}

/// A damaged answer file is kept under a longer name: that one holds the user's words too.
#[test]
fn answer_store_kept_file_is_no_seats_to_read() {
    let root = scratch("kept-answers");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let policy = daily_lock_policy(&spec).unwrap();
    let name = format!("(prefix \"{}\")", home.join("task-answers.json").display());
    let denied = |l: &str| l.starts_with("(deny file-read* ") && l.contains(&name);
    assert!(policy.lines().any(denied), "{policy}");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_locked_session_does_not_write_the_skill_library() {
    let root = scratch("library");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let policy = daily_lock_policy(&spec).unwrap();
    let name = format!("(subpath \"{}\")", home.join("library").display());
    let denied = |l: &str| l.starts_with("(deny file-write* ") && l.contains(&name);
    assert!(policy.lines().any(denied), "{policy}");
    let _ = fs::remove_dir_all(&root);
}

/// The rules name the operations themselves, so that they hold whatever a macOS version counts as a read or a write.
#[test]
fn secret_and_trusted_files_are_denied_links_and_clones_by_name() {
    let root = scratch("linkops");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let policy = daily_lock_policy(&spec).unwrap();
    let denied = |file: &str, what: &str| {
        let rule = format!("(deny {what} file-link file-clone ");
        let name = format!("(literal \"{}\")", home.join(file).display());
        policy
            .lines()
            .any(|l| l.starts_with(&rule) && l.contains(&name))
    };
    for file in SECRET_HOME_FILES {
        assert!(denied(file, "file-read*"), "{file}:\n{policy}");
    }
    for file in PROTECTED_HOME_FILES
        .iter()
        .chain(&["hands-apps.json", "hands-stop.json"])
    {
        assert!(denied(file, "file-write*"), "{file}:\n{policy}");
    }
    let begins = |start: &str, what: &str| {
        let name = format!("(prefix \"{}\")", home.join(start).display());
        let rule = format!("(deny {what} file-link file-clone ");
        let mut lines = policy.lines();
        lines.any(|l| l.starts_with(&rule) && l.contains(&name))
    };
    for start in crate::rights_files::DATABASE {
        assert!(begins(start, "file-write*"), "{start}:\n{policy}");
    }
    assert!(begins("nunchiro.db", "file-read*"), "{policy}");
    let _ = fs::remove_dir_all(&root);
}
