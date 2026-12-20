use super::*;
use std::{net::TcpListener, os::unix::fs::PermissionsExt};

const LINK: &str = "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=c.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2F&scope=openid%20email&state=st4te&code_challenge=abc&code_challenge_method=S256";

/// The link the 1.5.28 runtime hands to `open`, as measured.
const OPEN_LINK: &str = "https://accounts.google.com/o/oauth2/auth?client_id=c.apps.googleusercontent.com&code_challenge=abc&code_challenge_method=S256&prompt=consent&redirect_uri=http%3A%2F%2Flocalhost%3A5000%2Fauth%2Fcallback&response_type=code&scope=openid%20email&state=st4te";

fn with_redirect(redirect: &str) -> String {
    LINK.replace("http%3A%2F%2F127.0.0.1%3A5000%2F", redirect)
}

/// A folder as the installer leaves it: each `(name, text)` an executable beside the install record of `version`.
fn installed(dir: &Path, version: &str, files: &[(&str, &str)]) -> Vec<PathBuf> {
    std::fs::create_dir_all(dir).unwrap();
    let mut sizes = serde_json::Map::new();
    let paths = files
        .iter()
        .map(|(name, text)| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            sizes.insert(name.to_string(), text.len().into());
            path
        })
        .collect();
    let release = if version == "1.4.1" {
        version
    } else {
        "1.5.28-5974023193100288"
    };
    let record = serde_json::json!({"release_id": release, "version": version, "files": sizes});
    std::fs::write(dir.join(".install-complete.json"), record.to_string()).unwrap();
    paths
}

#[test]
fn auth_link_gate_takes_the_link_the_runtime_hands_to_open() {
    let pending = auth_request(OPEN_LINK).expect("the measured 1.5.28 shape");
    assert_eq!((pending.port, pending.state.as_str()), (5000, "st4te"));
    let open_redirect =
        |r: &str| OPEN_LINK.replace("http%3A%2F%2Flocalhost%3A5000%2Fauth%2Fcallback", r);
    assert!(auth_request(&open_redirect("http://localhost:65535/auth/callback")).is_some());
    for bad in [
        OPEN_LINK.replace("accounts.google.com", "accounts.google.com.evil.example"),
        OPEN_LINK.replace("accounts.google.com", "evil.example"),
        OPEN_LINK.replace("https://", "http://"),
        OPEN_LINK.replace("https://", "https://user@"),
        OPEN_LINK.replace("https://", "https://user:pw@"),
        open_redirect("http://127.0.0.1:5000/auth/callback"),
        open_redirect("http://localhost.evil.example:5000/auth/callback"),
        open_redirect("http://user@localhost:5000/auth/callback"),
        open_redirect("https://localhost:5000/auth/callback"),
        open_redirect("http://localhost:50a0/auth/callback"),
        open_redirect("http://localhost:+5000/auth/callback"),
        open_redirect("http://localhost:05000/auth/callback"),
        open_redirect("http://localhost:1023/auth/callback"),
        open_redirect("http://localhost/auth/callback"),
        open_redirect("http://localhost:5000/auth/callback/x"),
        open_redirect("http://localhost:5000/auth/callbackx"),
        open_redirect("http://localhost:5000/x/auth/callback"),
        open_redirect("http://localhost:5000/auth/callback?x"),
        open_redirect("http://localhost:5000/"),
        // Each path goes with its own redirect only.
        OPEN_LINK.replace("/o/oauth2/auth", "/o/oauth2/v2/auth"),
        with_redirect("http://localhost:5000/auth/callback"),
    ] {
        assert!(auth_request(&bad).is_none(), "{bad}");
    }
    // The pasted redirect of this form goes back to the same path on the agent's listener, and only that.
    let base = "http://localhost:5000/auth/callback?state=st4te";
    assert_eq!(
        callback(&pending, &format!("{base}&code=4/0abc")).as_deref(),
        Some("/auth/callback?state=st4te&code=4/0abc")
    );
    for bad in [
        format!("{base}&code=c").replace("localhost", "127.0.0.1"),
        format!("{base}&code=c").replace("/auth/callback", "/"),
        format!("{base}&code=c").replace(":5000", ":5001"),
        format!("{base}&code=c").replace("/auth/callback?", "/auth/callback/x?"),
        "http://127.0.0.1:5000/?state=st4te&code=c".to_string(),
    ] {
        assert!(callback(&pending, &bad).is_none(), "{bad}");
    }
}

#[test]
fn sign_in_path_is_the_helper_folder_then_fixed_system_folders() {
    let root = std::env::temp_dir().join(format!("nunchiro-agy-path-{}", std::process::id()));
    let home = root.join("home");
    let cli = installed(&root.join("cli"), "0", &[("agy", "#!/bin/sh\n")]).remove(0);
    std::fs::remove_file(root.join("cli/.install-complete.json")).unwrap();
    let runtime = installed(
        &root.join("rt"),
        "1.5.28",
        &[("antigravity", "#!/bin/sh\n")],
    )
    .remove(0);
    let agy = Entry {
        name: NAME.into(),
        command: String::new(),
        args: vec![],
        env: vec!["PATH".into()],
        display: None,
    };
    let helper = Path::new("/h/acp-check/ab 12/bin/open");
    let want = "/h/acp-check/ab 12/bin:/usr/bin:/bin:/usr/sbin:/sbin";
    for command in [&cli, &runtime] {
        let vars = env(&home, &agy, command, Some(helper)).unwrap();
        let paths: Vec<_> = vars.iter().filter(|(k, _)| k == "PATH").collect();
        assert_eq!(paths.len(), 1, "{vars:?}");
        assert_eq!(paths[0].1, want, "{}", command.display());
        assert!(env(&home, &agy, command, Some(Path::new("/h/a:b/open"))).is_err());
        assert!(
            !env(&home, &agy, command, None)
                .unwrap()
                .iter()
                .any(|(k, _)| k == "PATH")
        );
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn managed_runtime_env_disables_self_update() {
    let root = std::env::temp_dir().join(format!("nunchiro-agy-self-{}", std::process::id()));
    let home = root.join("home");
    let runtime = installed(
        &root.join("rt"),
        "1.5.28",
        &[("antigravity", "#!/bin/sh\n")],
    )
    .remove(0);
    let agy = Entry {
        name: NAME.into(),
        command: String::new(),
        args: vec![],
        env: vec![],
        display: None,
    };
    let profile = home.join("providers/antigravity/profile");
    let want = [
        ("GEMINI_HOME", profile.display().to_string()),
        ("AGY_CLI_DISABLE_AUTO_UPDATE", "true".to_string()),
        ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1".to_string()),
    ]
    .map(|(k, v)| (k.to_string(), v));
    assert_eq!(env(&home, &agy, &runtime, None).unwrap(), want);
    let sign_in = env(&home, &agy, &runtime, Some(Path::new("/h/bin/open"))).unwrap();
    for gone in [
        "ANTIGRAVITY_HARNESS_PATH",
        "AGY_ACP_FORCE_FILE_STORAGE",
        "BROWSER",
    ] {
        assert!(
            !sign_in.iter().any(|(k, _)| k == gone),
            "{gone}: {sign_in:?}"
        );
    }
    assert!(is_runtime(&runtime));
    // The same file without its install record is not the runtime.
    std::fs::remove_file(root.join("rt/.install-complete.json")).unwrap();
    assert!(!is_runtime(&runtime));
    assert!(env(&home, &agy, &runtime, None).unwrap().is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn auth_link_gate() {
    let pending = auth_request(LINK).expect("the measured shape");
    assert_eq!((pending.port, pending.state.as_str()), (5000, "st4te"));
    assert_eq!(pending.link, LINK);
    assert!(auth_request(&LINK.replace("st4te", &"s".repeat(512))).is_some());
    assert!(auth_request(&with_redirect("http://127.0.0.1:1024/")).is_some());
    assert!(auth_request(&with_redirect("http://127.0.0.1:65535/")).is_some());
    let mut bad = vec![
        LINK.replace("accounts.google.com", "accounts.google.com.evil.example"),
        LINK.replace("https://", "http://"),
        LINK.replace("/o/oauth2/v2/auth", "/o/oauth2/auth"),
        LINK.replace("https://", "https://user@"),
        LINK.replace("google.com/", "google.com:443/"),
        format!("{LINK}#x"),
        format!("{LINK}&state=st4te"),
        LINK.replace("state=st4te", "state="),
        LINK.replace("st4te", &"s".repeat(513)),
        LINK.replace("response_type=code", "response_type=token"),
        format!("{LINK}&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2F"),
        format!("{LINK}&redirect%5Furi=http%3A%2F%2F127.0.0.1%3A5000%2F"),
        LINK.replace("openid%20email", "openid email"),
        LINK.replace("openid%20email", "openid\temail"),
        format!("{LINK}&pad={}", "x".repeat(4097 - 5 - LINK.len())),
    ];
    for redirect in [
        "http://localhost:5000/",
        "http://127.0.0.1/",
        "http://127.0.0.1:0/",
        "http://127.0.0.1:80/",
        "http://127.0.0.1:1023/",
        "http://127.0.0.1:65536/",
        "http://127.0.0.1:01024/",
        "http://127.0.0.1:5000/cb",
        "https://127.0.0.1:5000/",
        "http://127.0.0.1:5000/?x",
    ] {
        bad.push(with_redirect(redirect));
    }
    assert_eq!(bad[14].len(), 4097);
    assert!(auth_request(&bad[14][..4096]).is_some(), "4,096 chars pass");
    for link in bad {
        assert!(auth_request(&link).is_none(), "{link}");
    }
}

#[test]
fn callback_gate() {
    let pending = auth_request(LINK).unwrap();
    let base = "http://127.0.0.1:5000/?state=st4te";
    for (good, sent) in [
        (format!("{base}&code=4/0abc"), "/?state=st4te&code=4/0abc"),
        (
            format!("{base}&error=access_denied"),
            "/?state=st4te&error=access_denied",
        ),
        (
            format!("{base}&code=c&iss=https%3A%2F%2Faccounts.google.com"),
            "/?state=st4te&code=c&iss=https%3A%2F%2Faccounts.google.com",
        ),
    ] {
        assert_eq!(callback(&pending, &good).as_deref(), Some(sent), "{good}");
    }
    let code = format!("{base}&code=c");
    for bad in [
        code.replace(":5000", ":5001"),
        code.replace("127.0.0.1", "localhost"),
        code.replace(":5000/", ":5000@evil.example/"),
        code.replace(":5000/?", ":5000/cb?"),
        format!("{code}#x"),
        code.replace("st4te", "other"),
        "http://127.0.0.1:5000/?code=c".to_string(),
        format!("{code}&state=st4te"),
        format!("{code}&error=access_denied"),
        base.to_string(),
        format!("{base}&code="),
        format!("{code}&code=d"),
        format!("{code}&iss=https%3A%2F%2Fevil.example"),
        format!(
            "{code}&iss=https%3A%2F%2Faccounts.google.com&iss=https%3A%2F%2Faccounts.google.com"
        ),
        code.replace("http://", "https://"),
        format!("{code}&pad={}", "x".repeat(4097)),
        format!("{code}&x=a b"),
    ] {
        assert!(callback(&pending, &bad).is_none(), "{bad}");
    }
}

/// A listener on a free port of this machine. `serve` answers its one connection with `reply` and gives back the
/// request's first line.
fn listener() -> (u16, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    (listener.local_addr().unwrap().port(), listener)
}
fn serve(listener: TcpListener, reply: String) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let n = stream.read(&mut request).unwrap();
        stream.write_all(reply.as_bytes()).unwrap();
        String::from_utf8_lossy(&request[..n]).to_string()
    })
}

#[test]
fn forward_reaches_only_the_recorded_port_and_follows_nothing() {
    let limit = Duration::from_secs(5);
    let (ok, listening) = listener();
    let served = serve(
        listening,
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".into(),
    );
    let pending_open = auth_request(&OPEN_LINK.replace("5000", &ok.to_string())).unwrap();
    assert_eq!(pending_open.host(), format!("localhost:{ok}"));
    assert!(forward(
        ok,
        pending_open.host(),
        "/auth/callback?state=s&code=c",
        limit
    ));
    let req = served.join().unwrap();
    assert_eq!(
        req.lines().next(),
        Some("GET /auth/callback?state=s&code=c HTTP/1.1")
    );
    assert!(
        req.lines().any(|l| l == format!("Host: localhost:{ok}")),
        "expected Host: localhost:{ok} in {req:?}"
    );
    let (ok_ip, listening) = listener();
    let served = serve(
        listening,
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".into(),
    );
    let pending_ip = auth_request(&LINK.replace("5000", &ok_ip.to_string())).unwrap();
    assert_eq!(pending_ip.host(), format!("127.0.0.1:{ok_ip}"));
    assert!(forward(ok_ip, pending_ip.host(), "/?state=s&code=c", limit));
    let req = served.join().unwrap();
    assert_eq!(req.lines().next(), Some("GET /?state=s&code=c HTTP/1.1"));
    assert!(
        req.lines().any(|l| l == format!("Host: 127.0.0.1:{ok_ip}")),
        "expected Host: 127.0.0.1:{ok_ip} in {req:?}"
    );
    // A redirect to a second listener: the forward fails and the second sees no connection.
    let (second, unseen) = listener();
    let (first, listening) = listener();
    let moved = format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{second}/\r\n\r\n");
    let served = serve(listening, moved);
    assert!(!forward(
        first,
        &format!("127.0.0.1:{first}"),
        "/?state=s&code=c",
        limit
    ));
    served.join().unwrap();
    unseen.set_nonblocking(true).unwrap();
    assert!(unseen.accept().is_err(), "the redirect was followed");
    // A listener that never answers fails within the limit.
    let (silent, listening) = listener();
    let began = Instant::now();
    assert!(!forward(
        silent,
        &format!("127.0.0.1:{silent}"),
        "/?state=s&code=c",
        Duration::from_millis(300)
    ));
    assert!(began.elapsed() < Duration::from_secs(3));
    // Nothing listens: failed, not a panic.
    drop(listening);
    assert!(!forward(
        silent,
        &format!("127.0.0.1:{silent}"),
        "/",
        Duration::from_millis(300)
    ));
}

#[test]
fn browser_value_refuses_unsafe_helper_paths() {
    assert_eq!(
        browser(Path::new("/h/acp-check/ab 12/helper")).unwrap(),
        "'/h/acp-check/ab 12/helper' %s"
    );
    for bad in [
        "/h/a:b/helper",
        "/h/a'b/helper",
        "/h/a%sb/helper",
        "/h/a\nb/helper",
    ] {
        assert!(browser(Path::new(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn stderr_links_are_whole_lines_after_the_exact_prefix() {
    let scan = format!(
        "noise\n{STDERR_PREFIX}https://a.example/1\nnot {STDERR_PREFIX}https://a.example/2\n{STDERR_PREFIX}https://a.example/cut"
    );
    assert_eq!(
        stderr_links(&scan).collect::<Vec<_>>(),
        ["https://a.example/1"]
    );
}

#[test]
fn only_the_recorded_legacy_runtime_gets_the_legacy_variables() {
    let root = std::env::temp_dir().join(format!("nunchiro-agy-{}", std::process::id()));
    let home = root.join("home");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let executable = |name: &str| {
        let path = root.join("bin").join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let record = || {
        let pair = [
            ("agy_acp_server.par", "#!/bin/sh\n"),
            ("localharness_external", "#!/bin/sh\n"),
        ];
        installed(&root.join("bin"), "1.4.1", &pair);
    };
    let entry = |name: &str| Entry {
        name: name.into(),
        command: String::new(),
        args: vec![],
        env: vec![],
        display: None,
    };
    let names = |vars: Vec<(String, String)>| vars.into_iter().map(|(k, _)| k).collect::<Vec<_>>();
    let (par, cli) = (executable("agy_acp_server.par"), executable("agy"));
    let agy = entry(NAME);
    // No harness beside it yet, then no install record: nothing, and no profile folder.
    assert!(env(&home, &agy, &par, None).unwrap().is_empty());
    let harness = executable("localharness_external");
    assert!(env(&home, &agy, &par, None).unwrap().is_empty());
    choose_oauth(&home, &par).unwrap();
    assert!(!home.exists());
    record();
    assert!(env(&home, &agy, &cli, None).unwrap().is_empty());
    assert_eq!(
        names(env(&home, &agy, &cli, Some(Path::new("/h/helper"))).unwrap()),
        ["BROWSER", "PATH"]
    );
    assert!(
        env(&home, &entry("other"), &par, Some(Path::new("/h/helper")))
            .unwrap()
            .is_empty()
    );
    let run = env(&home, &agy, &par, None).unwrap();
    let profile = home.join("providers/antigravity/profile");
    assert_eq!(
        run,
        [
            (
                "ANTIGRAVITY_HARNESS_PATH",
                std::fs::canonicalize(&harness)
                    .unwrap()
                    .display()
                    .to_string()
            ),
            ("GEMINI_HOME", profile.display().to_string()),
            ("AGY_ACP_FORCE_FILE_STORAGE", "1".to_string()),
            ("PYTHONUNBUFFERED", "1".to_string()),
            ("BROWSER", "/usr/bin/true".to_string()),
        ]
        .map(|(k, v)| (k.to_string(), v))
    );
    assert_eq!(
        profile.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    let sign_in = env(&home, &agy, &par, Some(Path::new("/h/helper"))).unwrap();
    let browser: Vec<_> = sign_in.iter().filter(|(k, _)| k == "BROWSER").collect();
    assert_eq!(browser.len(), 1, "{sign_in:?}");
    assert_eq!(browser[0].1, "'/h/helper' %s");
    assert!(env(&home, &agy, &par, Some(Path::new("/h/a:b"))).is_err());
    choose_oauth(&home, &par).unwrap();
    let settings = profile.join("antigravity-acp/settings.json");
    assert_eq!(
        std::fs::read_to_string(&settings).unwrap(),
        r#"{"auth":{"type":"oauth-personal"}}"#
    );
    assert_eq!(
        settings.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    // The second write fails (the settings folder is a file): an error, and the next sign-in writes again.
    std::fs::remove_dir_all(profile.join("antigravity-acp")).unwrap();
    std::fs::write(profile.join("antigravity-acp"), "").unwrap();
    assert!(choose_oauth(&home, &par).is_err());
    std::fs::remove_file(profile.join("antigravity-acp")).unwrap();
    choose_oauth(&home, &par).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn offered_keeps_the_google_and_terminal_methods_only() {
    let id = crate::store::new_id().unwrap();
    let root = std::env::temp_dir().join(format!("nunchiro-agy-off-{}", &id[..8]));
    let runtime = installed(
        &root.join("rt"),
        "1.5.28",
        &[("antigravity", "#!/bin/sh\n")],
    )
    .remove(0);
    let cli = root.join("agy");
    std::fs::write(&cli, "#!/bin/sh\n").unwrap();
    let raw = serde_json::json!([
        {"id":"oauth-personal","name":"Google"}, {"id":"oauth-business","name":"Work"},
        {"id":"gemini-api-key","name":"Key"}, {"id":"agent-platform","name":"Platform"},
        {"id":"terminal-login","name":"Terminal","type":"terminal","args":["--login"]},
    ]);
    let mut cli_methods = super::super::probe::auth_methods(&raw);
    offered(&mut cli_methods, &cli);
    let cli_ids: Vec<_> = cli_methods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(cli_ids, ["oauth-personal", "terminal-login"]);

    let mut rt_methods = super::super::probe::auth_methods(&raw);
    offered(&mut rt_methods, &runtime);
    let rt_ids: Vec<_> = rt_methods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(rt_ids, ["oauth-personal"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn session_env_passes_safe_shell_vars_for_managed_runtime_without_duplicates() {
    let root = std::env::temp_dir().join(format!("nunchiro-agy-senv-{}", std::process::id()));
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let executable = |name: &str| {
        let path = root.join("bin").join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    let par = executable("agy_acp_server.par");
    let _harness = executable("localharness_external");
    let pair = [
        ("agy_acp_server.par", "#!/bin/sh\n"),
        ("localharness_external", "#!/bin/sh\n"),
    ];
    installed(&root.join("bin"), "1.4.1", &pair);
    let cli = executable("agy");
    let entry = |name: &str, env: Vec<&str>| Entry {
        name: name.into(),
        command: String::new(),
        args: vec![],
        env: env.into_iter().map(String::from).collect(),
        display: None,
    };
    // Non-antigravity and non-runtime CLI entries get nothing.
    let home = root.join("home");
    assert!(session_env(&home, &entry("other", vec![]), &par).is_empty());
    assert!(session_env(&home, &entry(NAME, vec![]), &cli).is_empty());
    // Managed Antigravity runtime gets HOME/PATH when present, skipping names already in entry.env.
    let all = session_env(&home, &entry(NAME, vec![]), &par);
    let keys: Vec<&str> = all.iter().map(|(k, _)| k.as_str()).collect();
    if std::env::var("HOME").is_ok() {
        assert!(keys.contains(&"HOME"), "HOME missing from {keys:?}");
    }
    if std::env::var("PATH").is_ok() {
        assert!(keys.contains(&"PATH"), "PATH missing from {keys:?}");
    }
    for k in &keys {
        assert!(SESSION_ENV.contains(k), "unexpected var {k}");
    }
    let dedup = session_env(&home, &entry(NAME, vec!["HOME", "PATH"]), &par);
    assert!(!dedup.iter().any(|(k, _)| k == "HOME" || k == "PATH"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn managed_runtime_check_drops_terminal_login_and_isolates_version() {
    let id = crate::store::new_id().unwrap();
    let root = std::env::temp_dir().join(format!("nunchiro-agy-mf1-{}", &id[..8]));
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let script = concat!(
        "#!/usr/bin/python3\n",
        "import json, os, sys\n",
        "if '--version' in sys.argv[1:]:\n",
        "    if (os.environ.get('AGY_CLI_FORCE_FILE_TOKEN_STORAGE') != '1'\n",
        "            or os.environ.get('AGY_CLI_DISABLE_AUTO_UPDATE') != 'true'\n",
        "            or not os.environ.get('GEMINI_HOME')):\n",
        "        sys.exit(2)\n",
        "    print('antigravity 1.5.28')\n",
        "    sys.exit(0)\n",
        "for line in sys.stdin:\n",
        "    msg = json.loads(line)\n",
        "    m, rid = msg.get('method'), msg.get('id')\n",
        "    if m == 'initialize':\n",
        "        sys.stdout.write(json.dumps({'jsonrpc':'2.0','id':rid,'result':{\n",
        "            'protocolVersion':1,\n",
        "            'agentInfo':{'name':'Antigravity ACP Server','version':'1.5.28'},\n",
        "            'agentCapabilities':{'auth':{'logout':{}}},\n",
        "            'authMethods':[\n",
        "                {'id':'oauth-personal','name':'Log in with Google'},\n",
        "                {'id':'terminal-login','name':'Terminal','type':'terminal','args':['--login']},\n",
        "                {'id':'gemini-api-key','name':'Key'},\n",
        "            ],\n",
        "        }}) + '\\n')\n",
        "        sys.stdout.flush()\n",
        "    elif m == 'session/new':\n",
        "        sys.stdout.write(json.dumps({'jsonrpc':'2.0','id':rid,'error':{'code':-32000,'message':'auth_required'}}) + '\\n')\n",
        "        sys.stdout.flush()\n",
    );
    let runtime = installed(&root.join("rt"), "1.5.28", &[("antigravity", script)]).remove(0);
    let entry = Entry {
        name: NAME.into(),
        command: runtime.display().to_string(),
        args: vec![],
        env: vec![],
        display: None,
    };
    let check = super::super::probe::check(&home, &entry).unwrap();
    assert_eq!(
        check.version.as_deref(),
        Some("antigravity 1.5.28"),
        "probe::version must pass managed runtime isolation env"
    );
    let ids: Vec<&str> = check.auth_methods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        ["oauth-personal"],
        "managed runtime must drop terminal-login"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn renamed_entry_pointing_at_managed_runtime_gets_isolation_env() {
    let id = crate::store::new_id().unwrap();
    let root = std::env::temp_dir().join(format!("nunchiro-agy-rename-{}", &id[..8]));
    let home = root.join("home");
    let rt_dir = home
        .join("providers/antigravity/runtime")
        .join("b".repeat(64));
    let exe = installed(&rt_dir, "1.5.28", &[("antigravity", "#!/bin/sh\n")]).remove(0);
    let renamed = Entry {
        name: "custom-agy".into(),
        command: exe.display().to_string(),
        args: vec![],
        env: vec![],
        display: None,
    };
    let vars = env(&home, &renamed, &exe, None).unwrap();
    assert!(
        vars.iter()
            .any(|(k, v)| k == "AGY_CLI_FORCE_FILE_TOKEN_STORAGE" && v == "1"),
        "renamed managed runtime entry must get AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1: {vars:?}"
    );
    assert!(
        vars.iter()
            .any(|(k, v)| k == "AGY_CLI_DISABLE_AUTO_UPDATE" && v == "true"),
        "renamed managed runtime entry must get AGY_CLI_DISABLE_AUTO_UPDATE=true: {vars:?}"
    );
    assert!(
        vars.iter().any(|(k, _)| k == "GEMINI_HOME"),
        "renamed managed runtime entry must get GEMINI_HOME: {vars:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn seed_profile_guards_skip_fifo_and_oversized_and_enforce_caps() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let id = crate::store::new_id().unwrap();
    let root = std::env::temp_dir().join(format!("nunchiro-agy-guards-{}", &id[..8]));

    // 1. FIFO is skipped cleanly without hanging; sibling valid seed file is copied.
    let fifo_src = root.join("fifo-src");
    let fifo_dst = root.join("fifo-dst");
    std::fs::create_dir_all(&fifo_src).unwrap();
    std::fs::create_dir_all(&fifo_dst).unwrap();
    let fifo_path = fifo_src.join("token.json");
    let c_fifo = CString::new(fifo_path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
    std::fs::write(fifo_src.join("signed-in"), "ok").unwrap();
    seed_profile(&fifo_src, &fifo_dst).expect("FIFO must be skipped cleanly");
    assert!(!fifo_dst.join("token.json").exists());
    assert!(fifo_dst.join("signed-in").is_file());

    // 2. > 1 MiB file is skipped cleanly; sibling valid seed file is copied.
    let big_src = root.join("big-src");
    let big_dst = root.join("big-dst");
    std::fs::create_dir_all(&big_src).unwrap();
    std::fs::create_dir_all(&big_dst).unwrap();
    std::fs::write(
        big_src.join("oversized.json"),
        vec![b'a'; (SEED_FILE_MAX + 1) as usize],
    )
    .unwrap();
    std::fs::write(big_src.join("signed-in"), "ok").unwrap();
    seed_profile(&big_src, &big_dst).expect("> 1 MiB file must be skipped cleanly");
    assert!(
        !big_dst.join("oversized.json").exists(),
        "> 1 MiB file must not be copied"
    );
    assert!(big_dst.join("signed-in").is_file());

    // 3. > 64 seed files hits SEED_FILES_MAX cleanly.
    let many_files_src = root.join("many-files-src");
    let many_files_dst = root.join("many-files-dst");
    std::fs::create_dir_all(&many_files_src).unwrap();
    std::fs::create_dir_all(&many_files_dst).unwrap();
    for i in 0..=SEED_FILES_MAX {
        std::fs::write(many_files_src.join(format!("f{i:03}.json")), "{}").unwrap();
    }
    let err = seed_profile(&many_files_src, &many_files_dst)
        .expect_err("> 64 seed files must hit SEED_FILES_MAX");
    assert!(err.contains("too many files"), "{err}");

    // 4. > 128 entries hits SEED_ENTRIES_MAX cleanly.
    let many_entries_src = root.join("many-entries-src");
    let many_entries_dst = root.join("many-entries-dst");
    std::fs::create_dir_all(&many_entries_src).unwrap();
    std::fs::create_dir_all(&many_entries_dst).unwrap();
    for i in 0..=SEED_ENTRIES_MAX {
        std::fs::write(many_entries_src.join(format!("e{i:03}.txt")), "x").unwrap();
    }
    let err = seed_profile(&many_entries_src, &many_entries_dst)
        .expect_err("> 128 entries must hit SEED_ENTRIES_MAX");
    assert!(err.contains("too many entries"), "{err}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn readonly_checkout_policy_refuses_symlink_in_antigravity_seats() {
    let id = crate::store::new_id().unwrap();
    let root = std::env::temp_dir().join(format!("nunchiro-agy-rosym-{}", &id[..8]));
    let repo = root.join("repo");
    let home = root.join("home");
    let rt_dir = home
        .join("providers/antigravity/runtime")
        .join("a".repeat(64));
    let seats = home.join("antigravity-seats");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&rt_dir).unwrap();
    std::fs::create_dir_all(&seats).unwrap();
    let sym_seat = seats.join("profile-race");
    std::os::unix::fs::symlink(&rt_dir, &sym_seat).unwrap();

    let mut ro = crate::sandbox::ReadOnlyCheckout::discover(&repo, &home, None);
    ro.home_writable.push(sym_seat);
    let res = crate::sandbox::readonly_checkout_policy(&ro);
    assert!(
        res.is_err(),
        "ReadOnlyCheckout must refuse a symlink under nunchiro home instead of widening writes to runtime: {res:?}"
    );
    // Parent <home>/antigravity-seats itself must also be refused by ReadOnlyCheckout and DailyLock.
    let mut ro_parent = crate::sandbox::ReadOnlyCheckout::discover(&repo, &home, None);
    ro_parent.home_writable.push(seats.clone());
    assert!(
        crate::sandbox::readonly_checkout_policy(&ro_parent).is_err(),
        "ReadOnlyCheckout must refuse <home>/antigravity-seats parent as writable"
    );
    let mut daily_parent = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("antigravity"),
        None,
        vec![],
    );
    daily_parent.antigravity_seat_dir = Some(seats.clone());
    assert!(
        crate::sandbox::daily_lock_policy(&daily_parent).is_err(),
        "DailyLock must refuse <home>/antigravity-seats parent as antigravity_seat_dir"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prepare_confined_seat_fails_closed_when_leaf_seat_path_is_symlink() {
    let id = crate::store::new_id().unwrap();
    let root = std::env::temp_dir().join(format!("nunchiro-agy-leafsym-{}", &id[..8]));
    let home = root.join("home");
    let repo = root.join("repo");
    let rt_dir = home
        .join("providers/antigravity/runtime")
        .join("c".repeat(64));
    let exe = installed(&rt_dir, "1.5.28", &[("antigravity", "#!/bin/sh\n")]).remove(0);
    let seats = home.join("antigravity-seats");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&seats).unwrap();
    let planted = seats.join("profile-fixed1");
    std::os::unix::fs::symlink(&rt_dir, &planted).unwrap();

    let ro = crate::sandbox::ReadOnlyCheckout::discover(&repo, &home, None);
    let orig_ro_len = ro.home_writable.len();
    let mut args = runtime::acp_args(&home.join("providers/antigravity/profile"));
    let mut env_vars = vec![];
    let ro_res = prepare_confined_seat_with_id(
        &home,
        &exe,
        "fixed1",
        &mut args,
        &mut env_vars,
        Some(&ro),
        None,
    );
    assert!(
        ro_res.is_err(),
        "symlink planted at expected seat path must fail closed under ReadOnlyCheckout"
    );
    assert_eq!(ro.home_writable.len(), orig_ro_len);

    let daily = crate::sandbox::DailyLock::for_home(
        &home,
        crate::api::AgentKind::Acp,
        Some("antigravity"),
        None,
        vec![],
    );
    let daily_res = prepare_confined_seat_with_id(
        &home,
        &exe,
        "fixed1",
        &mut args,
        &mut env_vars,
        None,
        Some(&daily),
    );
    assert!(
        daily_res.is_err(),
        "symlink planted at expected seat path must fail closed under DailyLock"
    );
    assert!(daily.antigravity_seat_dir.is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn scoped_worker_fallback() {
    let (home, _, _) = crate::sessions::launch_plan::tests::fixture("agy-scope");
    let pair = installed(
        &home.join("bin"),
        "1.4.1",
        &[
            ("agy_acp_server.par", "legacy"),
            ("localharness_external", "helper"),
        ],
    );
    assert!(matches!(
        runtime::layout(&pair[0]),
        Some(Layout::Legacy { .. })
    ));
    let entry = Entry {
        name: NAME.into(),
        command: "agy".into(),
        args: vec![],
        env: vec![],
        display: None,
    };
    assert_eq!(
        [&pair[0], &home.join("agy")].map(|path| native_skills(&home, &entry, path)),
        [false, false]
    );

    let current = installed(
        &home.join("current"),
        "1.5.28",
        &[("antigravity", "runtime")],
    )
    .remove(0);
    assert!(native_skills(&home, &entry, &current));
    let profile = profile(&home).unwrap();
    std::fs::write(profile.join("acp_token.json"), "{}").unwrap();
    assert!(!native_skills(&home, &entry, &current));
}
