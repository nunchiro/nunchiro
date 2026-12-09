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
fn live_seatbelt_codex_state_writes_allowed_config_and_hooks_denied() {
    if !super::super::seatbelt_available() {
        return;
    }
    let root = scratch_live("codexstate");
    let home = root.join("home");
    let acct_a = home.join("accounts/codex/acct-a");
    let acct_b = home.join("accounts/codex/acct-b");
    let fake_user = root.join("fake-user");
    let user_codex = fake_user.join(".codex");
    for d in [&acct_a, &acct_b, &user_codex] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(acct_a.join("config.toml"), "model = \"o3\"\n").unwrap();
    fs::write(acct_a.join("hooks.json"), "{}\n").unwrap();
    fs::write(user_codex.join("config.toml"), "model = \"o3\"\n").unwrap();
    fs::write(user_codex.join("hooks.json"), "{}\n").unwrap();

    // 1. Account-backed Codex seat: state writes in acct-a succeed, config/hooks and acct-b fail.
    let mut spec_acct = DailyLock::for_home(&home, AgentKind::Codex, None, Some(&acct_a), vec![]);
    spec_acct.user_home = Some(fake_user.clone());
    let (xdg_state, xdg_cache) = spec_acct.effective_state_dirs().unwrap();
    let prof1 = profile_path(&home, "cstate1");
    let run1 = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec_acct, &prof1, "/bin/sh", &["-c".into(), script.into()])
                .unwrap();
        cmd.env("XDG_STATE_HOME", &xdg_state)
            .env("XDG_CACHE_HOME", &xdg_cache)
            .current_dir(&spec_acct.workspace)
            .output()
            .unwrap()
    };

    let state_ok = run1(&format!(
        "mkdir -p '{0}/sessions' '{0}/log' && echo ok > '{0}/sessions/s1.jsonl' && echo ok > '{0}/log/codex.log' && echo ok >> '{0}/history.jsonl' && echo ok > \"$XDG_STATE_HOME/run.log\" && echo ok > \"$XDG_CACHE_HOME/cache.dat\"",
        acct_a.display()
    ));
    assert!(
        state_ok.status.success(),
        "Codex account state writes must succeed: {}",
        String::from_utf8_lossy(&state_ok.stderr)
    );

    for denied in [
        acct_a.join("config.toml"),
        acct_a.join("hooks.json"),
        acct_a.join("auth.json"),
        acct_b.join("sessions/s1.jsonl"),
        user_codex.join("config.toml"),
    ] {
        let out = run1(&format!("echo bad > '{}'", denied.display()));
        assert!(
            !out.status.success(),
            "writing {} must be denied",
            denied.display()
        );
    }

    // 2. Own-config Codex seat (no account_dir): state writes in ~/.codex succeed, config/hooks fail.
    let mut spec_own = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec_own.user_home = Some(fake_user.clone());
    let prof2 = profile_path(&home, "cstate2");
    let run2 = |script: &str| {
        let mut cmd =
            wrap_daily_command(&spec_own, &prof2, "/bin/sh", &["-c".into(), script.into()])
                .unwrap();
        cmd.current_dir(&spec_own.workspace).output().unwrap()
    };

    let own_ok = run2(&format!(
        "mkdir -p '{0}/sessions' '{0}/log' && echo ok > '{0}/sessions/s1.jsonl' && echo ok > '{0}/log/codex.log' && echo ok >> '{0}/history.jsonl'",
        user_codex.display()
    ));
    assert!(
        own_ok.status.success(),
        "own-config Codex state writes must succeed: {}",
        String::from_utf8_lossy(&own_ok.stderr)
    );

    for denied in [
        user_codex.join("config.toml"),
        user_codex.join("hooks.json"),
        user_codex.join("auth.json"),
    ] {
        let out = run2(&format!("echo bad > '{}'", denied.display()));
        assert!(
            !out.status.success(),
            "writing {} must be denied",
            denied.display()
        );
    }

    remove_daily_profile(&home, "cstate1");
    remove_daily_profile(&home, "cstate2");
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
