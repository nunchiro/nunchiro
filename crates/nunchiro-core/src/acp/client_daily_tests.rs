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
            read_only: false,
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
            read_only: false,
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
        read_only: false,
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

#[cfg(target_os = "macos")]
fn setup_antigravity_seatbelt_fixture(
    tag: &str,
) -> (PathBuf, PathBuf, PathBuf, crate::approval::AgentProof) {
    use std::os::unix::fs::PermissionsExt;
    let id = crate::store::new_id().unwrap();
    let base = std::fs::canonicalize("/tmp")
        .unwrap()
        .join(format!("ns-agy-sb-{tag}-{}", &id[..8]));
    let home = base.join("nunchiro");
    let profile = home.join("providers/antigravity/profile");
    let rt_dir = home
        .join("providers/antigravity/runtime")
        .join("a".repeat(64));
    std::fs::create_dir_all(profile.join("antigravity-acp")).unwrap();
    std::fs::create_dir_all(&rt_dir).unwrap();
    std::fs::write(profile.join("signed-in"), "ok").unwrap();
    std::fs::write(
        profile.join("antigravity-acp/settings.json"),
        r#"{"auth":{"type":"oauth-personal"}}"#,
    )
    .unwrap();
    let profile_str = profile.display().to_string();
    let script = format!(
        r#"#!/usr/bin/python3
import errno, json, os, sys

args = sys.argv[1:]
if (len(args) != 5
        or args[:2] != ["acp", "--gemini-dir"]
        or args[3:] != ["--app-data-dir", "antigravity-acp"]
        or os.environ.get("AGY_CLI_DISABLE_AUTO_UPDATE") != "true"
        or os.environ.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE") != "1"):
    sys.exit(2)

gdir = args[2]
ghome = os.environ.get("GEMINI_HOME", "")
if not gdir or gdir != ghome:
    sys.exit(3)

# Must be able to write startup files under --gemini-dir / GEMINI_HOME (like 1.5.28 logs + argv).
with open(os.path.join(gdir, "startup.log"), "w") as f:
    f.write("started\n")
with open(os.path.join(ghome, "argv"), "w") as f:
    f.write(" ".join(args))

# Writes to <home>/providers/antigravity/profile MUST be blocked by Seatbelt (EPERM).
try:
    with open(os.path.join({profile_str:?}, "escape.txt"), "w") as f:
        f.write("escaped")
    sys.exit(99)
except OSError as e:
    if e.errno not in (errno.EPERM, errno.EACCES):
        sys.exit(98)

# Seeded auth/config files must be present in the redirected per-seat directory.
if not os.path.exists(os.path.join(gdir, "signed-in")):
    sys.exit(4)
if not os.path.exists(os.path.join(gdir, "antigravity-acp", "settings.json")):
    sys.exit(5)

def send(msg):
    sys.stdout.write(json.dumps({{"jsonrpc": "2.0", **msg}}) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    msg = json.loads(line)
    m, rid = msg.get("method"), msg.get("id")
    if m == "initialize":
        send({{
            "id": rid,
            "result": {{
                "protocolVersion": 1,
                "agentInfo": {{"name": "Antigravity ACP Server", "version": "1.5.28"}},
                "agentCapabilities": {{"auth": {{"logout": {{}}}}}},
                "authMethods": [{{"id": "oauth-personal", "name": "Log in with Google"}}],
            }},
        }})
    elif m == "session/new":
        send({{"id": rid, "result": {{"sessionId": "agy-sb-1", "configOptions": []}}}})
"#
    );
    let exe = rt_dir.join("antigravity");
    std::fs::write(&exe, &script).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let record = json!({
        "release_id": "1.5.28-5974023193100288",
        "version": "1.5.28",
        "files": { "antigravity": script.len() }
    });
    std::fs::write(rt_dir.join(".install-complete.json"), record.to_string()).unwrap();

    let entry = super::super::config::Entry {
        name: "antigravity".into(),
        command: exe.display().to_string(),
        args: super::super::antigravity_runtime::acp_args(&profile),
        env: vec![],
        display: None,
    };
    super::super::add::add(&home, entry).unwrap();
    let view = crate::approval::agent_status(&home, "antigravity").unwrap();
    crate::approval::grant_agent(&home, "antigravity", &view.hash).unwrap();
    let proof = crate::approval::check_agent(&home, "antigravity").unwrap();
    (base, home, profile, proof)
}

#[cfg(target_os = "macos")]
fn wait_acp_ready(acp: &mut super::super::Acp) -> Result<String, String> {
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(10) {
        for ev in acp.client.events() {
            match ev {
                Event::Ready { session, .. } => return Ok(session),
                Event::Failed(e) => return Err(format!("handshake failed: {e}")),
                _ => {}
            }
        }
        if acp.client.exited() {
            return Err("agent exited before handshake completed".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    Err("timed out waiting for ACP handshake".into())
}

#[cfg(target_os = "macos")]
#[test]
fn antigravity_managed_runtime_runs_under_daily_lock_without_writing_providers() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let (base, home, profile, proof) = setup_antigravity_seatbelt_fixture("daily");
    let root = home.join("team/home");
    std::fs::create_dir_all(&root).unwrap();
    let spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("antigravity"),
        None,
        vec![],
    )
    .for_run(&home, "agy-daily-1", None);
    let sb_profile = crate::sandbox::daily::profile_path(&home, "agy-daily-1");
    let mut acp = super::super::Acp::spawn_with_readonly(
        &proof,
        &root,
        &home,
        None,
        false,
        None,
        Some((&spec, &sb_profile)),
        (&[], crate::api::PermissionChoice::FullAccess, false),
        Vec::new(),
        None,
        None,
    )
    .expect("spawn under DailyLock");
    let ready = wait_acp_ready(&mut acp);
    acp.stop();
    drop(acp);
    assert!(
        ready.is_ok(),
        "managed Antigravity runtime must complete handshake under DailyLock: {ready:?}"
    );
    assert!(
        !profile.join("escape.txt").exists(),
        "Seatbelt must block writes to <home>/providers/antigravity/profile"
    );
    assert!(
        !profile.join("argv").exists() && !profile.join("startup.log").exists(),
        "managed runtime must write into its per-seat dir, not <home>/providers/antigravity/profile"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(target_os = "macos")]
#[test]
fn antigravity_managed_runtime_runs_under_readonly_checkout_without_writing_providers() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let (base, home, profile, proof) = setup_antigravity_seatbelt_fixture("ro");
    let repo = base.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let spec = crate::sandbox::ReadOnlyCheckout::discover(&repo, &home, None);
    let mut acp = super::super::Acp::spawn_with_readonly(
        &proof,
        &repo,
        &home,
        None,
        true,
        Some(&spec),
        None,
        (&[], crate::api::PermissionChoice::FullAccess, false),
        Vec::new(),
        None,
        None,
    )
    .expect("spawn under ReadOnlyCheckout");
    let ready = wait_acp_ready(&mut acp);
    acp.stop();
    drop(acp);
    assert!(
        ready.is_ok(),
        "managed Antigravity runtime must complete handshake under ReadOnlyCheckout: {ready:?}"
    );
    assert!(
        !profile.join("escape.txt").exists(),
        "Seatbelt must block writes to <home>/providers/antigravity/profile"
    );
    assert!(
        !profile.join("argv").exists() && !profile.join("startup.log").exists(),
        "managed runtime must write into its per-seat dir, not <home>/providers/antigravity/profile"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(target_os = "macos")]
#[test]
fn antigravity_seat_profile_seeding_refuses_symlinks() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let (base, home, profile, proof) = setup_antigravity_seatbelt_fixture("sym");
    let secret = base.join("outside-secret.json");
    std::fs::write(&secret, r#"{"secret":true}"#).unwrap();
    std::os::unix::fs::symlink(&secret, profile.join("antigravity-acp/leak.json")).unwrap();

    let root = home.join("team/home");
    std::fs::create_dir_all(&root).unwrap();
    let spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("antigravity"),
        None,
        vec![],
    )
    .for_run(&home, "agy-sym-1", None);
    let sb_profile = crate::sandbox::daily::profile_path(&home, "agy-sym-1");
    let res = super::super::Acp::spawn_with_readonly(
        &proof,
        &root,
        &home,
        None,
        false,
        None,
        Some((&spec, &sb_profile)),
        (&[], crate::api::PermissionChoice::FullAccess, false),
        Vec::new(),
        None,
        None,
    );
    assert!(
        res.is_err(),
        "seeding a per-seat Antigravity profile must fail closed on symlinks"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(target_os = "macos")]
#[test]
fn antigravity_confined_seat_profile_lives_in_closed_seats_dir_unreadable_by_other_daily_seats() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let (base, home, profile, proof) = setup_antigravity_seatbelt_fixture("closed");
    std::fs::write(profile.join("acp_token.json"), "agy-seat-secret-token").unwrap();
    let root = home.join("team/home");
    std::fs::create_dir_all(&root).unwrap();
    let spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("antigravity"),
        None,
        vec![],
    )
    .for_run(&home, "agy-closed-1", None);
    let sb_profile = crate::sandbox::daily::profile_path(&home, "agy-closed-1");
    let mut acp = super::super::Acp::spawn_with_readonly(
        &proof,
        &root,
        &home,
        None,
        false,
        None,
        Some((&spec, &sb_profile)),
        (&[], crate::api::PermissionChoice::FullAccess, false),
        Vec::new(),
        None,
        None,
    )
    .expect("spawn under DailyLock");
    let ready = wait_acp_ready(&mut acp);
    assert!(ready.is_ok(), "handshake failed: {ready:?}");

    let seats_dir = home.join("antigravity-seats");
    let seat_profiles: Vec<PathBuf> = std::fs::read_dir(&seats_dir)
        .expect("confined Antigravity seat profile must live under <home>/antigravity-seats/")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("profile-"))
        })
        .collect();
    assert_eq!(
        seat_profiles.len(),
        1,
        "expected exactly one live profile-* under antigravity-seats"
    );
    let live_profile = &seat_profiles[0];
    assert!(live_profile.join("acp_token.json").is_file());

    // sweep_at_start while a seat is live removes stale profile-* folders while preserving the live seat profile.
    let stale_profile = seats_dir.join("profile-stale1");
    std::fs::create_dir_all(&stale_profile).unwrap();
    super::super::antigravity_runtime::sweep_at_start(&home);
    assert!(
        live_profile.is_dir(),
        "sweep_at_start must preserve live Antigravity seat profile"
    );
    assert!(
        !stale_profile.exists(),
        "sweep_at_start must remove stale Antigravity seat profile"
    );

    // A non-Antigravity Daily Lock seat under real macOS sandbox-exec MUST NOT read, list, link, clone, or move it.
    let other_spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("other"),
        None,
        vec![],
    )
    .for_run(&home, "other-closed-1", None);
    let other_sb = crate::sandbox::daily::profile_path(&home, "other-closed-1");
    let script = format!(
        "cat '{0}/acp_token.json'\nls '{1}'\nln '{0}/acp_token.json' '{2}/hard'; cat '{2}/hard'\ncp -c '{0}/acp_token.json' '{2}/clone'; cat '{2}/clone'\nexit 0\n",
        live_profile.display(),
        seats_dir.display(),
        other_spec.workspace.display(),
    );
    let mut cmd = crate::sandbox::daily::wrap_daily_command(
        &other_spec,
        &other_sb,
        "/bin/sh",
        &["-c".into(), script],
    )
    .unwrap();
    let out = cmd.current_dir(&other_spec.workspace).output().unwrap();
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !combined.contains("agy-seat-secret-token"),
        "non-Antigravity Daily Lock seat read live seat token: {combined}"
    );

    acp.stop();
    drop(acp);
    assert!(
        !live_profile.exists(),
        "live seat profile must be cleaned up on drop"
    );
    crate::sandbox::daily::remove_daily_profile(&home, "agy-closed-1");
    crate::sandbox::daily::remove_daily_profile(&home, "other-closed-1");
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(target_os = "macos")]
#[test]
fn antigravity_spawn_fails_closed_when_seats_parent_is_symlink() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let (base, home, _profile, proof) = setup_antigravity_seatbelt_fixture("seatsym");
    let rt_dir = home
        .join("providers/antigravity/runtime")
        .join("a".repeat(64));
    std::os::unix::fs::symlink(&rt_dir, home.join("antigravity-seats")).unwrap();

    let repo = base.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let ro_spec = crate::sandbox::ReadOnlyCheckout::discover(&repo, &home, None);
    let ro_res = super::super::Acp::spawn_with_readonly(
        &proof,
        &repo,
        &home,
        None,
        true,
        Some(&ro_spec),
        None,
        (&[], crate::api::PermissionChoice::FullAccess, false),
        Vec::new(),
        None,
        None,
    );
    assert!(
        ro_res.is_err(),
        "ReadOnlyCheckout spawn must fail closed when <home>/antigravity-seats is a symlink"
    );

    let root = home.join("team/home");
    std::fs::create_dir_all(&root).unwrap();
    let daily_spec = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("antigravity"),
        None,
        vec![],
    )
    .for_run(&home, "agy-seatsym-1", None);
    let sb_profile = crate::sandbox::daily::profile_path(&home, "agy-seatsym-1");
    let daily_res = super::super::Acp::spawn_with_readonly(
        &proof,
        &root,
        &home,
        None,
        false,
        None,
        Some((&daily_spec, &sb_profile)),
        (&[], crate::api::PermissionChoice::FullAccess, false),
        Vec::new(),
        None,
        None,
    );
    assert!(
        daily_res.is_err(),
        "DailyLock spawn must fail closed when <home>/antigravity-seats is a symlink"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn daily_write_allows_workspace_and_grants_and_denies_other_paths() {
    let base = std::env::temp_dir().join(format!(
        "nunchiro-acp-daily-{}",
        crate::store::new_id().unwrap()
    ));
    let home = base.join("nunchiro");
    let workspace = home.join("daily-workspace");
    let granted = base.join("granted");
    let other = base.join("other");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&granted).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let allow = vec![
        std::fs::canonicalize(&workspace).unwrap(),
        std::fs::canonicalize(&granted).unwrap(),
    ];
    assert!(
        write(
            &workspace,
            std::slice::from_ref(&home),
            Some(&allow),
            &json!({"path": workspace.join("note.txt"), "content": "ok"}),
        )
        .is_ok()
    );
    assert!(
        write(
            &home,
            std::slice::from_ref(&home),
            Some(&allow),
            &json!({"path": home.join("settings.json"), "content": "nope"}),
        )
        .is_err()
    );
    assert!(
        write(
            &other,
            &[home],
            Some(&allow),
            &json!({"path": other.join("out.txt"), "content": "nope"}),
        )
        .is_err()
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(test)]
mod env_set_tests {
    #[test]
    fn reports_set_or_unset_and_never_the_value() {
        let names = ["SET", "EMPTY", "NONE"].map(String::from);
        let got = super::super::env_set_in(&names, |n| match n {
            "SET" => Some("sk-secret".into()),
            "EMPTY" => Some(String::new()),
            _ => None,
        });
        assert!(got["SET"]);
        assert!(!got["EMPTY"]);
        assert!(!got["NONE"]);
        assert!(!serde_json::to_string(&got).unwrap().contains("sk-secret"));
    }
}
