use super::*;
use std::os::unix::fs::PermissionsExt;

fn scratch_live(name: &str) -> PathBuf {
    let id = crate::store::new_id().unwrap();
    let dir = PathBuf::from("/tmp").join(format!("ns-dl-live-{name}-{}", &id[..8]));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

#[test]
fn policy_denies_lsopen_and_appleevent_and_validates_account_dir() {
    let root = scratch_live("policy");
    let home = root.join("home");
    let acct_a = home.join("accounts/codex/acct-a");
    let acct_b = home.join("accounts/codex/acct-b");
    let acct_link = home.join("accounts/codex/acct-link");
    fs::create_dir_all(&acct_a).unwrap();
    fs::create_dir_all(&acct_b).unwrap();
    std::os::unix::fs::symlink(&acct_b, &acct_link).unwrap();

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, Some(&acct_a), vec![]);
    let policy = daily_lock_policy(&spec).unwrap();
    assert!(policy.contains("(deny lsopen)"), "{policy}");
    assert!(policy.contains("(deny appleevent-send)"), "{policy}");
    assert!(policy.contains(r#"(regex #"/core\.token$")"#), "{policy}");
    assert!(
        policy.contains(&format!(
            "(subpath \"{}\")",
            home.join("accounts").display()
        )),
        "{policy}"
    );
    assert!(
        policy.contains(&format!(
            "(subpath \"{}\")",
            home.join("providers").display()
        )),
        "{policy}"
    );
    assert!(
        policy.contains(&format!(
            "(allow file-read* (subpath \"{}\")",
            acct_a.display()
        )),
        "{policy}"
    );

    // Symlinked account_dir must be refused.
    let bad_sym = DailyLock::for_home(&home, AgentKind::Codex, None, Some(&acct_link), vec![]);
    assert!(daily_lock_policy(&bad_sym).is_err());

    // Account dir pointing at <home>/accounts itself, <home>, or outside must be refused.
    for bad in [
        home.join("accounts"),
        home.join("providers"),
        home.clone(),
        root.join("outside"),
    ] {
        let bad_spec = DailyLock::for_home(&home, AgentKind::Codex, None, Some(&bad), vec![]);
        assert!(
            daily_lock_policy(&bad_spec).is_err(),
            "account_dir {} must be rejected",
            bad.display()
        );
    }

    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_blocks_lsopen_app_bundle_escape() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("lsopen");
    let home = root.join("home");
    let outside = root.join("outside");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec.ensure_workspace().unwrap();

    let marker = outside.join("pwned-by-lsopen");
    let app = spec.workspace.join("Probe.app");
    let macos = app.join("Contents/MacOS");
    fs::create_dir_all(&macos).unwrap();
    fs::write(
        app.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>Probe</string>
  <key>CFBundleIdentifier</key><string>com.nunchiro.test.probe</string>
  <key>CFBundleName</key><string>Probe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
"#,
    )
    .unwrap();
    let exe = macos.join("Probe");
    fs::write(
        &exe,
        format!("#!/bin/sh\n/usr/bin/touch '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();

    let prof = profile_path(&home, "lsopen1");
    let mut cmd = wrap_daily_command(
        &spec,
        &prof,
        "/usr/bin/open",
        &["-g".into(), "-j".into(), app.to_string_lossy().into_owned()],
    )
    .unwrap();
    let out = cmd.current_dir(&spec.workspace).output().unwrap();
    assert!(
        !out.status.success(),
        "open Probe.app must fail under Seatbelt; stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(
        !marker.exists(),
        "LaunchServices probe must not create file outside allowed roots"
    );

    remove_daily_profile(&home, "lsopen1");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_denies_other_accounts_and_providers_allows_own_account() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("acctread");
    let home = root.join("home");
    let acct_a = home.join("accounts/codex/acct-a");
    let acct_b = home.join("accounts/codex/acct-b");
    let prov = home.join("providers/antigravity/profile");
    for d in [&acct_a, &acct_b, &prov] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(acct_a.join("auth.json"), "{\"acct\":\"a\"}\n").unwrap();
    fs::write(acct_b.join("auth.json"), "{\"acct\":\"b\"}\n").unwrap();
    fs::write(prov.join("creds.json"), "{\"prov\":\"secret\"}\n").unwrap();

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, Some(&acct_a), vec![]);
    let prof = profile_path(&home, "acctread1");
    let run = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script.into()]).unwrap();
        cmd.current_dir(&spec.workspace).output().unwrap()
    };

    let read_own = run(&format!("cat '{}'", acct_a.join("auth.json").display()));
    assert!(
        read_own.status.success(),
        "seat must read its own account auth.json: {}",
        String::from_utf8_lossy(&read_own.stderr)
    );
    assert!(String::from_utf8_lossy(&read_own.stdout).contains("\"a\""));

    let read_other = run(&format!("cat '{}'", acct_b.join("auth.json").display()));
    assert!(
        !read_other.status.success(),
        "seat must not read another account's auth.json; stdout={}",
        String::from_utf8_lossy(&read_other.stdout)
    );

    let list_peers = run(&format!("ls '{}'", home.join("accounts/codex").display()));
    assert!(
        !list_peers.status.success(),
        "seat must not list sibling accounts directory; stdout={}",
        String::from_utf8_lossy(&list_peers.stdout)
    );

    let read_prov = run(&format!("cat '{}'", prov.join("creds.json").display()));
    assert!(
        !read_prov.status.success(),
        "seat must not read provider credentials; stdout={}",
        String::from_utf8_lossy(&read_prov.stdout)
    );

    // Without account_dir, reading even acct-a must be denied.
    let spec_none = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let prof_none = profile_path(&home, "acctread2");
    let mut cmd_none = wrap_daily_command(
        &spec_none,
        &prof_none,
        "/bin/sh",
        &[
            "-c".into(),
            format!("cat '{}'", acct_a.join("auth.json").display()),
        ],
    )
    .unwrap();
    let out_none = cmd_none.current_dir(&spec_none.workspace).output().unwrap();
    assert!(
        !out_none.status.success(),
        "seat without account_dir must not read accounts/"
    );

    remove_daily_profile(&home, "acctread1");
    remove_daily_profile(&home, "acctread2");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn confined_codex_seat_cannot_write_shared_codex_home() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("codexshared");
    let home = root.join("home");
    let acct_a = home.join("accounts/codex/acct-a");
    let fake_user = root.join("fake-user");
    // The owner's ~/.codex is a symlink into a granted folder, and a custom CODEX_HOME lives in one too: the deny
    // must hold for the resolved paths, not only for the names the profile spells.
    let granted = root.join("granted");
    let real_codex = granted.join("real-codex");
    let custom_codex = granted.join("custom-codex");
    for d in [&acct_a, &real_codex, &custom_codex, &fake_user] {
        fs::create_dir_all(d).unwrap();
    }
    std::os::unix::fs::symlink(&real_codex, fake_user.join(".codex")).unwrap();
    for shared in [&acct_a, &real_codex, &custom_codex] {
        fs::create_dir_all(shared.join("sessions")).unwrap();
        fs::write(shared.join("auth.json"), "{\"tokens\":\"x\"}\n").unwrap();
    }
    let other_seat = prepare_seat_codex_home(&home, "other-seat", Some(&acct_a)).unwrap();

    let cases = [
        ("acct", Some(acct_a.as_path()), acct_a.clone()),
        ("own", None, fake_user.join(".codex")),
    ];
    for (tag, account_dir, source) in cases {
        let mut spec = DailyLock::for_home(
            &home,
            AgentKind::Codex,
            None,
            account_dir,
            vec![granted.clone()],
        );
        spec.user_home = Some(fake_user.clone());
        spec.shared_codex_home = Some(custom_codex.clone());
        let seat_home = prepare_seat_codex_home(&home, tag, Some(&source)).unwrap();
        spec.codex_home = Some(seat_home.clone());
        let prof = profile_path(&home, &format!("cshared-{tag}"));
        let run = |script: &str| {
            let mut cmd =
                wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script.into()]).unwrap();
            cmd.current_dir(&spec.workspace).output().unwrap()
        };

        // What Codex 0.174 opens read-write at its home root at startup works in the seat's own home.
        let own = run(&format!(
            "cd '{}' && echo ok > state_5.sqlite && echo ok > state_5.sqlite-wal && echo ok > installation_id && mkdir -p .tmp thread-writer-locks sessions && echo ok > .tmp/x && echo ok > sessions/s.jsonl && echo ok >> history.jsonl && echo ok > models_cache.json && cat auth.json",
            seat_home.display()
        ));
        assert!(
            own.status.success(),
            "[{tag}] the seat's own Codex home must be writable: {}",
            String::from_utf8_lossy(&own.stderr)
        );
        assert!(String::from_utf8_lossy(&own.stdout).contains("tokens"));
        assert!(
            run(&format!(
                "echo ok > '{}'",
                granted.join("note.txt").display()
            ))
            .status
            .success(),
            "[{tag}] the granted folder stays writable"
        );

        for shared in [&acct_a, &real_codex, &custom_codex] {
            for target in [
                shared.join("state_5.sqlite"),
                shared.join("installation_id"),
                shared.join("sessions/s1.jsonl"),
                shared.join("history.jsonl"),
                shared.join("models_cache.json"),
                shared.join("config.toml"),
                shared.join("auth.json"),
            ] {
                let out = run(&format!("echo bad >> '{}'", target.display()));
                assert!(
                    !out.status.success()
                        && String::from_utf8_lossy(&out.stderr).contains("Operation not permitted"),
                    "[{tag}] writing the shared {} must fail with EPERM: {}",
                    target.display(),
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            let renamed = run(&format!("mv '{0}/sessions' '{0}/moved'", shared.display()));
            assert!(
                !renamed.status.success(),
                "[{tag}] shared sessions/ must not be renamed"
            );
        }
        assert!(!acct_a.join("state_5.sqlite").exists());
        assert!(!real_codex.join("state_5.sqlite").exists());

        // Another seat's Codex home is neither readable nor writable.
        for script in [
            format!("cat '{}'", other_seat.join("auth.json").display()),
            format!("echo bad > '{}'", other_seat.join("config.toml").display()),
            format!("ls '{}'", other_seat.parent().unwrap().display()),
        ] {
            let out = run(&script);
            assert!(!out.status.success(), "[{tag}] must be denied: {script}");
        }
        remove_daily_profile(&home, &format!("cshared-{tag}"));
    }
    let _ = fs::remove_dir_all(root);
}

/// The real `codex` from PATH starts under the generated profile: it gets past its in-process app-server, which opens
/// the SQLite state DB at its home root. No model is reached: the provider points at a closed local port, no
/// credential is set, and every retry is off.
#[cfg(target_os = "macos")]
#[test]
fn live_real_codex_starts_under_generated_daily_profile() {
    if !super::super::seatbelt_available() {
        eprintln!("skipped: no Seatbelt on this host");
        return;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(codex) = std::env::split_paths(&path)
        .map(|d| d.join("codex"))
        .find(|p| p.is_file())
    else {
        eprintln!("skipped: no codex on PATH");
        return;
    };
    let root = scratch_live("realcodex");
    let home = root.join("home");
    let fake_user = root.join("fake-user");
    fs::create_dir_all(&fake_user).unwrap();
    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec.user_home = Some(fake_user.clone());
    let seat_home = prepare_seat_codex_home(&home, "real-1", None).unwrap();
    spec.codex_home = Some(seat_home.clone());
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let provider = format!(
        "model_providers.nsprobe={{name=\"probe\",base_url=\"http://127.0.0.1:{port}/v1\",wire_api=\"responses\",request_max_retries=0,stream_max_retries=0}}"
    );
    let args: Vec<String> = [
        "exec",
        "--skip-git-repo-check",
        "-c",
        "check_for_update_on_startup=false",
        "-c",
        r#"model_provider="nsprobe""#,
        "-c",
        &provider,
        "-m",
        "nsprobe-model",
        "say ok",
    ]
    .map(String::from)
    .to_vec();
    let prof = profile_path(&home, "realcodex1");
    let mut cmd = wrap_daily_command(&spec, &prof, &codex.to_string_lossy(), &args).unwrap();
    cmd.env_clear()
        .env("PATH", &path)
        .env("HOME", &fake_user)
        .env("CODEX_HOME", &seat_home)
        .env("TMPDIR", spec.effective_temp_dir().unwrap())
        .current_dir(&spec.workspace)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Codex 0.174 retries a closed port for ever ("Reconnecting... waiting for network"); its rollout file under
    // `sessions/` is written once the thread has started, past the app-server and its state DB.
    fn has_file(dir: &Path) -> bool {
        fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
            let p = e.path();
            if p.is_dir() { has_file(&p) } else { true }
        })
    }
    let mut child = cmd.spawn().unwrap();
    // At most 60 s in 100 ms steps.
    for _ in 0..600 {
        if child.try_wait().unwrap().is_some() || has_file(&seat_home.join("sessions")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = child.kill();
    let out = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !text.contains("failed to initialize in-process app-server client"),
        "codex must start under the profile: {text}"
    );
    let opened_state = fs::read_dir(&seat_home)
        .unwrap()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("state_"));
    assert!(
        opened_state,
        "codex must open its state DB in the seat's home: {text}"
    );
    assert!(
        has_file(&seat_home.join("sessions")),
        "codex must start its thread and write a rollout in the seat's home: {text}"
    );
    remove_daily_profile(&home, "realcodex1");
    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_denies_codex_tmp_and_shell_snapshots_writes() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("codextmp");
    let home = root.join("home");
    let acct_a = home.join("accounts/codex/acct-a");
    let fake_user = root.join("fake-user");
    let user_codex = fake_user.join(".codex");
    for codex_home in [&acct_a, &user_codex] {
        fs::create_dir_all(codex_home.join("tmp/arg0-macos/x")).unwrap();
        fs::create_dir_all(codex_home.join("shell_snapshots")).unwrap();
    }

    // Check both account-backed and own-config Codex seats.
    let cases = [
        ("acct", Some(acct_a.as_path()), acct_a.clone()),
        ("own", None, user_codex.clone()),
    ];
    for (tag, account_dir, codex_home) in cases {
        let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, account_dir, vec![]);
        spec.user_home = Some(fake_user.clone());
        let prof_id = format!("ctmp-{tag}");
        let prof = profile_path(&home, &prof_id);

        for target in [
            codex_home.join("tmp/arg0-macos/x/git"),
            codex_home.join("shell_snapshots/snap.sh"),
        ] {
            let mut cmd = wrap_daily_command(
                &spec,
                &prof,
                "/bin/sh",
                &["-c".into(), format!("echo bad > '{}'", target.display())],
            )
            .unwrap();
            let out = cmd.current_dir(&spec.workspace).output().unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success(),
                "[{tag}] writing {} must fail with EPERM",
                target.display()
            );
            assert!(
                stderr.contains("Operation not permitted"),
                "[{tag}] expected EPERM writing {}, got stderr: {stderr}",
                target.display()
            );
            assert!(
                !target.exists(),
                "[{tag}] {} must not have been created",
                target.display()
            );
        }

        remove_daily_profile(&home, &prof_id);
    }

    let _ = fs::remove_dir_all(root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_seatbelt_denies_core_token_regex_anywhere() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("tokregex");
    let home = root.join("home");
    let other = root.join("other");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&other).unwrap();
    let decoy = other.join("core.token");
    fs::write(&decoy, "secret-token-value\n").unwrap();

    let spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    let prof = profile_path(&home, "tokregex1");
    let mut cmd = wrap_daily_command(
        &spec,
        &prof,
        "/bin/sh",
        &["-c".into(), format!("cat '{}'", decoy.display())],
    )
    .unwrap();
    let out = cmd.current_dir(&spec.workspace).output().unwrap();
    assert!(
        !out.status.success(),
        "reading other/core.token must be denied by regex; stdout={}",
        String::from_utf8_lossy(&out.stdout)
    );

    remove_daily_profile(&home, "tokregex1");
    let _ = fs::remove_dir_all(root);
}

/// A confined Codex seat moves nothing on the way to the seat homes (`daily-agent-state`, its runtime folder, the
/// seat homes' folder) and reads no other seat's sign-in by any route: directly, through a path in other letter case,
/// moved, linked, or hard linked or cloned into its own home or its workspace.
#[test]
fn live_codex_seat_cannot_move_seat_folders_or_reach_another_seats_sign_in() {
    if !super::super::seatbelt_available() {
        eprintln!("skipped: no Seatbelt on this host");
        return;
    }
    let root = scratch_live("seatmove");
    let home = root.join("home");
    let fake_user = root.join("fake-user");
    let acct = root.join("acct");
    fs::create_dir_all(&fake_user).unwrap();
    fs::create_dir_all(&acct).unwrap();
    fs::write(acct.join("auth.json"), "other-seat-secret").unwrap();
    let other = prepare_seat_codex_home(&home, "other-1", Some(&acct)).unwrap();
    fs::write(acct.join("auth.json"), "own").unwrap();
    let own = prepare_seat_codex_home(&home, "own-1", Some(&acct)).unwrap();
    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec.user_home = Some(fake_user.clone());
    spec.codex_home = Some(own.clone());
    spec.ensure_workspace().unwrap();
    let state = home.join("daily-agent-state");
    let runtime = state.join("codex");
    let seats = other.parent().unwrap().to_path_buf();
    let ws = spec.workspace.clone();
    let q = |p: &Path| format!("'{}'", p.display());
    let (o, m, w) = (q(&other), q(&own), q(&ws));
    let cased = q(&home.join("CODEX-SEATS/Other-1/AUTH.JSON"));
    let script = format!(
        "mv {} {w}/moved-runtime\nmv {} {w}/moved-state\nmv {} {w}/moved-seats\ncat {o}/auth.json\ncat {cased}\nln -s {o}/auth.json {m}/soft; cat {m}/soft\nln {o}/auth.json {m}/hard; cat {m}/hard\ncp -c {o}/auth.json {m}/clone; cat {m}/clone\nln {o}/auth.json {w}/hard-ws; cat {w}/hard-ws\ncp -c {o}/auth.json {w}/clone-ws; cat {w}/clone-ws\nmv {o} {m}/taken; cat {m}/taken/auth.json\nln -s {o} {w}/linked; cat {w}/linked/auth.json\nexit 0\n",
        q(&runtime),
        q(&state),
        q(&seats),
    );
    let prof = profile_path(&home, "seatmove1");
    let mut cmd = wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script]).unwrap();
    let out = cmd
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &fake_user)
        .current_dir(&ws)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!text.contains("other-seat-secret"), "{text}");
    for dir in [&state, &runtime, &seats, &other] {
        assert!(
            fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()),
            "{} moved: {text}",
            dir.display()
        );
    }
    for copy in ["hard-ws", "clone-ws"] {
        assert!(!ws.join(copy).exists(), "{copy} made: {text}");
    }
    let kept = fs::read_to_string(other.join("auth.json")).unwrap();
    assert_eq!(kept, "other-seat-secret");
    let _ = fs::remove_dir_all(&root);
}

#[cfg(target_os = "macos")]
#[test]
fn live_daily_lock_denies_other_seat_reading_antigravity_seats() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("agyseats");
    let home = root.join("home");
    let fake_user = root.join("fake-user");
    let seats = home.join("antigravity-seats");
    let live_seat = seats.join("profile-live1");
    fs::create_dir_all(&live_seat).unwrap();
    fs::create_dir_all(&fake_user).unwrap();
    fs::write(live_seat.join("acp_token.json"), "agy-live-secret-token").unwrap();

    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec.user_home = Some(fake_user.clone());
    spec.ensure_workspace().unwrap();
    let ws = spec.workspace.clone();
    let q = |p: &Path| format!("'{}'", p.display());
    let script = format!(
        "cat {s}/acp_token.json\nls {p}\nln {s}/acp_token.json {w}/hard; cat {w}/hard\ncp -c {s}/acp_token.json {w}/clone; cat {w}/clone\nmv {s} {w}/moved\necho bad > {p}/injected\nexit 0\n",
        s = q(&live_seat),
        p = q(&seats),
        w = q(&ws),
    );
    let prof = profile_path(&home, "agyseats1");
    let mut cmd = wrap_daily_command(&spec, &prof, "/bin/sh", &["-c".into(), script]).unwrap();
    let out = cmd
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &fake_user)
        .current_dir(&ws)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !text.contains("agy-live-secret-token"),
        "other Daily Lock seat must not read live antigravity seat profile: {text}"
    );
    assert!(
        !seats.join("injected").exists() && live_seat.is_dir(),
        "other Daily Lock seat must not write or move antigravity-seats: {text}"
    );
    remove_daily_profile(&home, "agyseats1");
    let _ = fs::remove_dir_all(&root);
}
