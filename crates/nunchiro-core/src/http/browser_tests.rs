//! V2.5-15: the browser listener over real sockets (docs/design/v25-web-access.md section 7, threat model section B).
use super::*;
#[path = "browser_template_tests.rs"]
mod template_tests;
use std::path::PathBuf;
use tungstenite::client::IntoClientRequest;

struct Core {
    home: PathBuf,
    stopping: Arc<AtomicBool>,
    window_port: u16,
    window_token: String,
    browser: Arc<Browser>,
    registry: Arc<Mutex<Sessions>>,
}
impl Drop for Core {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(50));
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn core(tag: &str) -> Core {
    core_with(tag, |_| {})
}

fn core_with(tag: &str, seed: impl FnOnce(&Path)) -> Core {
    let home = std::env::temp_dir().join(format!("ns-browser-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    std::fs::write(home.join("machines.json"), r#"{"version":1,"machines":[]}"#).unwrap();
    seed(&home);
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    // No real interfaces: a test never binds this Mac's Tailscale address.
    set_scan(&home, Vec::new);
    let (window_port, window_token) =
        crate::http::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    Core {
        registry,
        browser: of(&home),
        home,
        stopping,
        window_port,
        window_token,
    }
}

impl Core {
    /// Turns access on with an ephemeral port; returns the loopback address it bound.
    fn enable(&self) -> SocketAddr {
        let status = self.set(true);
        assert_eq!(status.problem, None);
        status.addresses[0].parse().unwrap()
    }
    fn set(&self, enabled: bool) -> Status {
        match self.browser.window_op(Op::Set {
            enabled,
            port: Some(0),
        }) {
            Ok(crate::api::Reply::BrowserAccess { status }) => status,
            other => panic!("{other:?}"),
        }
    }
    /// The whole approval: the browser asks, the Mac window allows, the browser polls its token.
    fn pair(&self, addr: SocketAddr, name: &str) -> String {
        let (status, _, body) = post_pair(addr, &format!("{addr}"), name);
        assert!(status.contains("200"), "{status} {body}");
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        self.browser
            .window_op(Op::Answer {
                id: id.clone(),
                allow: true,
            })
            .unwrap();
        let (_, _, body) = get(addr, &format!("{addr}"), &format!("/pair/{id}"), &[]);
        let v: serde_json::Value = serde_json::from_str(&body).expect(&body);
        assert_eq!(v["state"], "allowed");
        v["token"].as_str().unwrap().to_string()
    }
    fn window_ws(&self, token: &str) -> Result<Ws, tungstenite::Error> {
        let addr: SocketAddr = format!("127.0.0.1:{}", self.window_port).parse().unwrap();
        ws(
            addr,
            &format!("127.0.0.1:{}", self.window_port),
            Some("tauri://localhost"),
            token,
        )
    }
}

type Ws = tungstenite::WebSocket<TcpStream>;

fn raw(addr: SocketAddr, request: &str) -> (String, String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut out = vec![];
    let _ = s.read_to_end(&mut out);
    let text = String::from_utf8_lossy(&out).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let (status, headers) = head.split_once("\r\n").unwrap_or((head, ""));
    (
        status.to_string(),
        headers.to_ascii_lowercase(),
        body.to_string(),
    )
}

fn get(addr: SocketAddr, host: &str, path: &str, extra: &[&str]) -> (String, String, String) {
    let extra: String = extra.iter().map(|h| format!("{h}\r\n")).collect();
    raw(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n"),
    )
}

fn post_pair(addr: SocketAddr, host: &str, name: &str) -> (String, String, String) {
    post(
        addr,
        host,
        &format!("http://{host}"),
        "application/json",
        name,
    )
}

fn post(
    addr: SocketAddr,
    host: &str,
    origin: &str,
    ctype: &str,
    name: &str,
) -> (String, String, String) {
    let body = serde_json::json!({ "name": name }).to_string();
    raw(
        addr,
        &format!(
            "POST /pair HTTP/1.1\r\nHost: {host}\r\nOrigin: {origin}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn ws(
    addr: SocketAddr,
    host: &str,
    origin: Option<&str>,
    token: &str,
) -> Result<Ws, tungstenite::Error> {
    let mut request = format!("ws://{host}/ws").into_client_request().unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("Origin", origin.parse().unwrap());
    }
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    let socket = TcpStream::connect(addr).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    tungstenite::client(request, socket)
        .map(|(ws, _)| ws)
        .map_err(|e| match e {
            tungstenite::HandshakeError::Failure(e) => e,
            tungstenite::HandshakeError::Interrupted(_) => panic!("interrupted"),
        })
}

fn browser_ws(addr: SocketAddr, token: &str) -> Result<Ws, tungstenite::Error> {
    ws(
        addr,
        &addr.to_string(),
        Some(&format!("http://{addr}")),
        token,
    )
}

fn status_of(e: tungstenite::Error) -> u16 {
    match e {
        tungstenite::Error::Http(r) => r.status().as_u16(),
        other => panic!("not an HTTP refusal: {other}"),
    }
}

/// The reply to frame `id`, skipping pushed events.
fn reply(ws: &mut Ws, id: u64) -> serde_json::Value {
    loop {
        if let tungstenite::Message::Text(t) = ws.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["id"] == id {
                return v["response"].clone();
            }
        }
    }
}

#[test]
fn browser_starts_off_even_when_saved_enabled() {
    // Reserve a free port, then release it so an enabled listener would succeed in binding it.
    let saved_port = {
        let probe = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        probe.local_addr().unwrap().port()
    };
    let saved_devices = serde_json::to_string_pretty(&vec![BrowserDevice {
        id: "dev-1".into(),
        name: "Phone".into(),
        token_sha256: crate::store::token_sha256("kept-device-token"),
        created_ms: 1_700_000_000_000,
        last_used_ms: crate::queue::now_ms(),
        peer: "127.0.0.1".into(),
    }])
    .unwrap();

    let c = core_with("startoff", |home| {
        std::fs::write(
            home.join("browser-access.json"),
            serde_json::json!({ "enabled": true, "port": saved_port }).to_string(),
        )
        .unwrap();
        std::fs::write(home.join("browser-devices.json"), &saved_devices).unwrap();
    });
    let devices_path = c.home.join("browser-devices.json");

    for _ in 0..200 {
        if c.browser.wakes.load(Ordering::SeqCst) > 0 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(50));

    let status = c.browser.status();
    assert!(!status.enabled, "must always start with web access off");
    assert_eq!(status.port, saved_port, "saved port must be preserved");
    assert!(
        status.addresses.is_empty(),
        "zero bound listeners on startup: {:?}",
        status.addresses
    );
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, saved_port)).is_err(),
        "saved port must not be listening on startup"
    );
    assert_eq!(status.devices.len(), 1);
    assert_eq!(status.devices[0].id, "dev-1");
    assert_eq!(status.devices[0].name, "Phone");
    assert_eq!(
        std::fs::read_to_string(&devices_path).unwrap(),
        saved_devices,
        "browser-devices.json must stay intact"
    );

    // Runtime window Op::Set still turns web access on using the preserved port.
    let reply = c
        .browser
        .window_op(Op::Set {
            enabled: true,
            port: None,
        })
        .unwrap();
    let crate::api::Reply::BrowserAccess { status } = reply else {
        panic!("expected BrowserAccess reply");
    };
    assert!(status.enabled);
    assert_eq!(status.port, saved_port);
    assert_eq!(status.addresses, vec![format!("127.0.0.1:{saved_port}")]);
    let addr: SocketAddr = status.addresses[0].parse().unwrap();
    assert!(
        browser_ws(addr, "kept-device-token").is_ok(),
        "preserved device remains paired once re-enabled at runtime"
    );
}

#[test]
fn browser_off_by_default_binds_nothing() {
    let c = core("off");
    thread::sleep(Duration::from_millis(100));
    let s = c.browser.status();
    assert!(!s.enabled);
    assert_eq!(s.port, DEFAULT_PORT);
    assert!(s.addresses.is_empty(), "{:?}", s.addresses);
    assert!(!c.home.join("browser-access.json").exists());
    // Turned on and off again: nothing stays bound and the address refuses connections.
    let addr = c.enable();
    assert!(c.set(false).addresses.is_empty());
    assert!(TcpStream::connect(addr).is_err());
}

#[test]
fn browser_binds_loopback_and_tailscale_only() {
    let found: Vec<(String, IpAddr)> = vec![
        ("lo0".into(), "127.0.0.1".parse().unwrap()),
        ("en0".into(), "192.168.1.5".parse().unwrap()),
        // Wildcards from bytes: tests/http_auth.rs scans this folder for wildcard literals.
        ("en0".into(), IpAddr::from([0u8; 4])),
        ("en0".into(), IpAddr::from([0u16; 8])),
        ("en0".into(), "100.70.0.1".parse().unwrap()), // CGNAT, but not on utun
        ("utun2".into(), "10.8.0.2".parse().unwrap()), // another VPN
        ("utun3".into(), "100.101.102.103".parse().unwrap()),
        ("utun3".into(), "fd7a:115c:a1e0::1234".parse().unwrap()),
        ("utun4".into(), "fd7a:115c:a1e1::1".parse().unwrap()),
    ];
    let want: Vec<IpAddr> = vec![
        "127.0.0.1".parse().unwrap(),
        "100.101.102.103".parse().unwrap(),
        "fd7a:115c:a1e0::1234".parse().unwrap(),
    ];
    assert_eq!(candidates(&found), want);
    // Real sockets: with a LAN and a fake Tailscale address reported, only loopback binds (the fake one is not this
    // Mac's, so its bind fails and is skipped without a problem).
    let c = core("binds");
    set_scan(&c.home, || {
        vec![
            ("en0".into(), "192.168.1.5".parse().unwrap()),
            ("utun9".into(), "100.127.255.254".parse().unwrap()),
        ]
    });
    let s = c.set(true);
    assert_eq!(s.addresses.len(), 1, "{:?}", s.addresses);
    assert!(s.addresses[0].starts_with("127.0.0.1:"));
    assert!(
        s.tailscale,
        "a utun address in range counts as Tailscale found"
    );
    assert_eq!(s.problem, None);
}

#[test]
fn browser_refuses_peer_outside_ranges() {
    for ok in [
        "127.0.0.1",
        "127.0.0.9",
        "::1",
        "100.64.0.1",
        "100.127.255.255",
        "fd7a:115c:a1e0::1",
        "::ffff:100.100.1.1",
    ] {
        assert!(peer_allowed(ok.parse().unwrap()), "{ok}");
    }
    for no in [
        "192.168.1.5",
        "10.0.0.1",
        "100.63.255.255",
        "100.128.0.1",
        "8.8.8.8",
        "fd7a:115c:a1e1::1",
        "fe80::1",
        "::ffff:192.168.0.1",
    ] {
        assert!(!peer_allowed(no.parse().unwrap()), "{no}");
    }
    assert!(!peer_allowed(IpAddr::from([0u8; 4])), "the v4 wildcard");
}

#[test]
fn browser_refuses_wrong_host() {
    let c = core("host");
    let addr = c.enable();
    let port = addr.port();
    for host in [
        format!("evil.example:{port}"),
        format!("127.0.0.1:{}", port + 1),
        format!("127.0.0.2:{port}"),
        "127.0.0.1".to_string(),
        format!("100.100.1.1:{port}"),
    ] {
        let (status, _, _) = get(addr, &host, "/", &[]);
        assert!(status.contains("403"), "{host}: {status}");
        let refused = ws(addr, &host, Some(&format!("http://{host}")), "x").unwrap_err();
        assert_eq!(status_of(refused), 403, "{host}");
    }
    let (status, _, _) = raw(addr, "GET / HTTP/1.1\r\n\r\n");
    assert!(status.contains("403"), "no Host: {status}");
    let twice = format!("GET / HTTP/1.1\r\nHost: {addr}\r\nHost: {addr}\r\n\r\n");
    assert!(raw(addr, &twice).0.contains("403"), "a repeated Host");
    let (status, _, _) = get(addr, &format!("localhost:{port}"), "/nope", &[]);
    assert!(
        status.contains("404"),
        "localhost on loopback passes the Host gate: {status}"
    );
}

#[test]
fn browser_refuses_tsnet_host_on_loopback() {
    let c = core("tsnet");
    let addr = c.enable();
    let port = addr.port();
    for host in [
        format!("mac.tail1234.ts.net:{port}"),
        "mac.tail1234.ts.net".to_string(),
        format!("mac:{port}"),
    ] {
        let (status, _, _) = get(addr, &host, "/", &[]);
        assert!(status.contains("403"), "{host}: {status}");
        let (status, _, _) = post(
            addr,
            &host,
            &format!("https://{host}"),
            "application/json",
            "x",
        );
        assert!(status.contains("403"), "{host}: {status}");
    }
}

#[test]
fn browser_refuses_foreign_origin() {
    let c = core("origin");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let host = addr.to_string();
    let other_port = format!("http://127.0.0.1:{}", addr.port() + 1);
    for origin in [
        Some("http://evil.example"),
        Some("null"),
        None,
        Some("tauri://localhost"),
        Some("http://tauri.localhost"),
        Some(other_port.as_str()),
        Some(&*format!("https://{host}")),
    ] {
        let refused = ws(addr, &host, origin, &token).unwrap_err();
        assert_eq!(status_of(refused), 403, "{origin:?}");
        if let Some(origin) = origin {
            let (status, _, _) = post(addr, &host, origin, "application/json", "x");
            assert!(status.contains("403"), "{origin}: {status}");
        }
    }
    // A cross-site form cannot send JSON.
    for ctype in [
        "text/plain",
        "application/x-www-form-urlencoded",
        "multipart/form-data",
    ] {
        let (status, _, _) = post(addr, &host, &format!("http://{host}"), ctype, "x");
        assert!(status.contains("403"), "{ctype}: {status}");
    }
    assert!(browser_ws(addr, &token).is_ok(), "the exact origin passes");
    assert!(
        c.browser.status().devices.len() == 1,
        "no refused post paired anything"
    );
}

#[test]
fn browser_refuses_window_token() {
    let c = core("wintoken");
    let addr = c.enable();
    let refused = browser_ws(addr, &c.window_token).unwrap_err();
    assert_eq!(status_of(refused), 401);
}

#[test]
fn window_gates_unchanged() {
    let c = core("window");
    let addr = c.enable();
    let device = c.pair(addr, "Phone");
    // The window listener knows its own token only; a device token is not a window token.
    assert_eq!(status_of(c.window_ws(&device).unwrap_err()), 401);
    assert!(c.window_ws(&c.window_token).is_ok());
    // The window origin and host rules stand: the browser origin is not a window origin.
    let window: SocketAddr = format!("127.0.0.1:{}", c.window_port).parse().unwrap();
    let refused = ws(
        window,
        &window.to_string(),
        Some(&format!("http://{window}")),
        &c.window_token,
    );
    assert_eq!(status_of(refused.unwrap_err()), 403);
}

#[test]
fn browser_refuses_unpaired_and_revoked_token() {
    let c = core("revoked");
    let addr = c.enable();
    assert_eq!(
        status_of(browser_ws(addr, "0123456789abcdef0123456789abcdef").unwrap_err()),
        401
    );
    assert_eq!(status_of(browser_ws(addr, "").unwrap_err()), 401);
    let token = c.pair(addr, "Phone");
    assert!(browser_ws(addr, &token).is_ok());
    let id = c.browser.status().devices[0].id.clone();
    c.browser
        .window_op(Op::Revoke { device: Some(id) })
        .unwrap();
    assert_eq!(status_of(browser_ws(addr, &token).unwrap_err()), 401);
}

#[test]
fn revoke_closes_live_connection() {
    let c = core("revokelive");
    let addr = c.enable();
    let a = c.pair(addr, "Phone");
    let b = c.pair(addr, "Laptop");
    let mut phone = browser_ws(addr, &a).unwrap();
    let mut laptop = browser_ws(addr, &b).unwrap();
    phone
        .send(tungstenite::Message::Text(
            r#"{"id":1,"request":{"op":"list"}}"#.into(),
        ))
        .unwrap();
    assert!(reply(&mut phone, 1).get("Ok").is_some());
    let id = c
        .browser
        .status()
        .devices
        .iter()
        .find(|d| d.name == "Phone")
        .unwrap()
        .id
        .clone();
    let started = Instant::now();
    c.browser
        .window_op(Op::Revoke { device: Some(id) })
        .unwrap();
    let closed = loop {
        match phone.read() {
            Ok(_) => continue,
            Err(_) => break started.elapsed(),
        }
    };
    assert!(closed < Duration::from_secs(2), "{closed:?}");
    laptop
        .send(tungstenite::Message::Text(
            r#"{"id":2,"request":{"op":"list"}}"#.into(),
        ))
        .unwrap();
    assert!(
        reply(&mut laptop, 2).get("Ok").is_some(),
        "another device stays connected"
    );
    // Revoke all, and turning access off, close the rest.
    c.browser.window_op(Op::Revoke { device: None }).unwrap();
    assert!(laptop.read().is_err() || laptop.read().is_err());
    assert!(c.browser.status().devices.is_empty());
}

#[test]
fn browser_role_allowlist_table() {
    let ok = |frame: &str| allowed(frame).is_ok();
    let allowed_frames = [
        r#"{"ack":"s","bytes":1}"#,
        r#"{"id":1,"chat":"s","before":null}"#,
        r#"{"id":1,"watch":"s","after":0}"#,
        r#"{"id":1,"unwatch":"s"}"#,
        r#"{"id":1,"request":{"op":"list"}}"#,
        r#"{"id":1,"request":{"op":"snapshot"}}"#,
        r#"{"id":1,"request":{"op":"answer","item":"i","answer":{"type":"allow_once"}}}"#,
        r#"{"id":1,"request":{"op":"send_text","id":"s","text":"hi"}}"#,
        r#"{"id":1,"request":{"op":"chat_page","id":"s"}}"#,
    ];
    for f in allowed_frames {
        assert!(ok(f), "{f}");
    }
    let refused_frames = [
        "not json",
        r#"{"id":1,"request":{"op":"no_such_op"}}"#,
        r#"{"id":1,"request":{"op":"start","session":{"id":"s","kind":"shell","cwd":"/tmp"}}}"#,
        r#"{"id":1,"request":{"op":"stop"}}"#,
        r#"{"id":1,"request":{"op":"exit"}}"#,
        r#"{"id":1,"request":{"op":"exit_if_idle","holder_floor":1}}"#,
        r#"{"id":1,"request":{"op":"window_auth"}}"#,
        r#"{"id":1,"request":{"op":"browser","verb":{"verb":"tabs"}}}"#,
        r#"{"id":1,"request":{"op":"browser_next"}}"#,
        r#"{"id":1,"request":{"op":"browser_done","id":1,"result":{"Ok":1}}}"#,
        r#"{"id":1,"request":{"op":"send_keys","id":"s","keys":["Enter"]}}"#,
        r#"{"id":1,"request":{"op":"close","id":"s"}}"#,
        r#"{"id":1,"request":{"op":"files_list","id":"s","path":""}}"#,
        r#"{"id":1,"request":{"op":"widget_list"}}"#,
        // Ticket 276: the agent extensions ops are the owner window's alone.
        r#"{"id":1,"request":{"op":"extensions_list"}}"#,
        r#"{"id":1,"request":{"op":"extensions_mcp_add","name":"x","command":["x"]}}"#,
        r#"{"id":1,"request":{"op":"extensions_mcp_remove","name":"x"}}"#,
        // Ticket 452
        r#"{"id":1,"request":{"op":"extensions_item_files","id":"nunchiro"}}"#,
        r#"{"id":1,"request":{"op":"extensions_item_read","id":"nunchiro","path":"x"}}"#,
        r#"{"id":1,"request":{"op":"extensions_item_save","id":"custom:x","path":"x","text":"x"}}"#,
        r#"{"id":1,"request":{"op":"extensions_skill_new","name":"x","description":"x"}}"#,
        r#"{"id":1,"layout_save":{}}"#,
        r#"{"id":1,"layout_done":1}"#,
        r#"{"id":1,"layout_focus":true}"#,
        r#"{"id":1,"watch":"s","request":{"op":"first_run"}}"#,
        r#"{"id":1,"watch":"s","request":{"op":"list"}}"#,
        r#"{"id":1,"request":{"op":"theme_index"}}"#,
        r#"{"id":1,"request":{"op":"claude_usage_read","account":"own"}}"#, // OD28-01h
        r#"{"id":1,"request":{"op":"pr_view","url":"https://github.com/o/r/pull/1"}}"#,
        r#"{"id":1,"request":{"op":"pr_list"}}"#,
        r#"{"id":1,"request":{"op":"pr_branch","path":"/tmp"}}"#, // ticket 373
        // V2.5-38: board settings stay the Mac window's, like board_columns_put.
        r#"{"id":1,"request":{"op":"board_settings_put","revision":"","stale_minutes":1440,"turn_end_nudge":false}}"#,
        r#"{"id":1,"request":{"op":"pr_merge","url":"https://github.com/o/r/pull/1","method":"squash","head":"0123456789abcdef0123456789abcdef01234567"}}"#,
        r#"{"id":1,"request":{"op":"git_push","session":"s","head":"0123456789abcdef0123456789abcdef01234567"}}"#,
        r#"{"id":1,"request":{"op":"pr_draft","session":"s"}}"#,
        r#"{"id":1,"request":{"op":"pr_write","session":"s"}}"#,
        r#"{"id":1,"request":{"op":"pr_write","session":"s","commit":true}}"#,
        r#"{"id":1,"request":{"op":"git_commit","session":"s","message":"m"}}"#,
        r#"{"id":1,"request":{"op":"commit_draft","session":"s"}}"#,
        r#"{"id":1,"request":{"op":"pr_create","session":"s","head":"0123456789abcdef0123456789abcdef01234567","title":"t","body":"b","base":"main"}}"#,
        // Ticket 264: the profile ops are the Mac window's alone, and no core request carries them.
        r#"{"id":1,"request":{"op":"browser_profiles"}}"#,
        r#"{"id":1,"request":{"op":"browser_profile_clear","profile":"default"}}"#,
        r#"{"id":1,"request":{"op":"browser_profile_remove","profile":"default"}}"#,
        r#"{"id":1,"request":{"op":"quit_settings","patch":{"features":{"browser.profiles":{}}}}}"#,
        r#"{"id":1,"browser":{"op":"status"}}"#,
        r#"{"id":1,"browser":{"op":"answer","id":"x","allow":true}}"#,
    ];
    for f in refused_frames {
        assert_eq!(
            allowed(f),
            Err("not allowed from the browser".into()),
            "{f}"
        );
    }
    // Every request variant by name: the exhaustive live `access::access_row` table makes a new
    // variant a compile error until classified, and `docs/api/access/requests.snap` pins each row.
    let watch_and_answer = [
        "List",
        "Snapshot",
        "Read",
        "TreeGet",
        "Subagents",
        "SessionContext",
        "PrChip",
        "BoardSnapshot",
        "DiffList",
        "DiffFile",
        "UserCommands",
        "AgentModels", // ticket 1100: the model list the window sees, read-only
        "ChatPage",
        "Answer",
        "SendText",
        "BotFaceGet",
    ];
    let snaps = [
        include_str!("../../../../docs/api/access/requests.snap"),
        include_str!("../../../../docs/api/access/browser.snap"),
        include_str!("../../../../docs/api/access/step.snap"),
        include_str!("../../../../docs/api/access/page.snap"),
        include_str!("../../../../docs/api/access/hands.snap"),
    ];
    let mut yes = Vec::new();
    let mut no = Vec::new();
    for snap in snaps {
        let canonical = snap
            .split("# Dynamic")
            .next()
            .expect("canonical section in access snapshot");
        for line in canonical.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (variant, cols) = line.split_once(" | ").expect("valid snapshot row");
            if cols.contains("browser=deny") {
                no.push(variant.to_string());
            } else {
                yes.push(variant.to_string());
            }
        }
    }
    let mut want: Vec<String> = watch_and_answer.iter().map(|s| s.to_string()).collect();
    want.sort();
    yes.sort();
    assert_eq!(yes, want);
    for refused in [
        "Start",
        "Close",
        "CloseUndo",
        "Exit",
        "Stop",
        "Hook",
        "SendKeys",
        "Resize",
        "SwitchModel",
        "HandoffSend",
        "AcpAgentSignIn", // ticket 358
        "AcpAgentSignInState",
        "AcpAgentSignInCancel",
        "AcpAgentSignOut",
        "AcpAgentTry",
        "AgentUpdateStart", // ticket 358
        "AgentUpdateCancel",
        "AgentUpdateState",
        "AgentSend",
        "AgentPrompt",
        "AgentKeys",
        "AccountAdd",
        "AccountRename", // ticket 358
        "AddMachine",
        "MachineSet",
        "MachineMetaSet",
        "MachinePolicy",
        "PlaceExplain",
        "PlaceStart",
        "Links",
        "MachineSettings",
        "RoleSkillsSeen",
        "StorageReport",
        "MachineList",
        "MachineStart",
        "Admit",
        "Remote",
        "Forwarded",
        "WidgetRun",
        "WidgetAct",
        "WidgetPageData",
        "ApprovalGrant",
        "AgentCommandStatus", // ticket 358
        "AgentCommandCheck",
        "AgentCommandGrant",
        "AgentCommandReset",
        "AcpAgentGrant",
        "ExtensionsList", // ticket 276
        "ExtensionsMcpAdd",
        "ExtensionsMcpRemove",
        "ExtensionsItemFiles",
        "ExtensionsItemRead",
        "ExtensionsItemSave",
        "ExtensionsSkillNew",
        "ExtensionsItemRemove",
        "BoardSourceGrant",
        "PermissionAnswers",
        "AgentPermissionGet",
        "AgentPermissionSet",
        "FileRead",
        "FileWrite", // ticket 820
        "FilesList",
        "Worktree",
        "ProblemFix",
        "QuitSettings",
        "GitProviders",
        "Layout",
        "BoardPut",
        "TreeEdit",
        "ImagePut",
        "BotFaceSet",
        "BotFaceClear",
        "BotFaceUpload",
        "BotFacePropose",
        "BotTemplates",
        "BotTemplateInstall",
        "PageList",
        "PageGet",
        "PagePut",
        "PageAsk",
        "BotExport",
        "WindowAuth",
        "FirstRun",
        "PrLive",
        "PrView",
        "PrList",
        "PrMerge",
        "PrBranch", // ticket 373
        "GitPush",
        "PrDraft",
        "PrCreate",
        "PrWrite",
        "PrWriteCancel",
        "GitCommit",
        "CommitDraft",
    ] {
        assert!(no.iter().any(|n| n == refused), "{refused} is refused");
    }
}

/// The window names beside a start the session whose place it takes. A paired browser starts nothing, so it names none.
#[test]
fn browser_role_refuses_each_start_that_takes_the_place_of_a_session() {
    let start = serde_json::json!({ "op": "start", "session": {
        "kind": "claude", "project": "/tmp", "args": [], "model": null, "effort": null, "resume": null,
    } });
    let held = |op: &str| serde_json::json!({ "op": op, "start": start });
    for request in [start.clone(), held("start_anyway"), held("start_or_wait")] {
        let frame = serde_json::json!({ "id": 1, "request": request, "replaces": ["s", true] });
        let frame = frame.to_string();
        // The window would run this frame.
        let read: Frame = serde_json::from_str(&frame).unwrap();
        assert!(read.request.is_some() && read.replaces.is_some());
        let refused = Err("not allowed from the browser".into());
        assert_eq!(allowed(&frame), refused, "{frame}");
    }
}

#[test]
fn browser_role_refuses_over_the_socket() {
    let c = core("role");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    let start =
        r#"{"id":7,"request":{"op":"start","session":{"id":"x","kind":"shell","cwd":"/tmp"}}}"#;
    b.send(tungstenite::Message::Text(start.into())).unwrap();
    assert_eq!(reply(&mut b, 7)["Err"], "not allowed from the browser");
    b.send(tungstenite::Message::Text(
        r#"{"id":8,"request":{"op":"snapshot"}}"#.into(),
    ))
    .unwrap();
    assert!(reply(&mut b, 8).get("Ok").is_some());
}

/// Ticket 358: a paired browser never signs an ACP agent in or out.
#[test]
fn browser_role_refuses_acp_sign_in_ops() {
    let c = core("acpsignin");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    for (id, request) in [
        r#"{"op":"acp_agent_sign_in","name":"a","method":"m"}"#,
        r#"{"op":"acp_agent_sign_in_state","attempt":"x"}"#,
        r#"{"op":"acp_agent_sign_in_cancel","attempt":"x"}"#,
        r#"{"op":"acp_agent_sign_out","name":"a"}"#,
    ]
    .into_iter()
    .enumerate()
    {
        let frame = format!(r#"{{"id":{id},"request":{request}}}"#);
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        assert_eq!(
            reply(&mut b, id as u64)["Err"],
            "not allowed from the browser",
            "{request}"
        );
    }
}

/// Ticket 358: a paired browser never reads, checks, approves or resets Claude's or Codex's command.
#[test]
fn browser_role_refuses_agent_command_ops() {
    let c = core("agentcmd");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    for (id, request) in [
        r#"{"op":"agent_command_status","agent":"claude"}"#,
        r#"{"op":"agent_command_check","agent":"claude","path":"/bin/echo"}"#,
        r#"{"op":"agent_command_grant","agent":"claude","hash":"00"}"#,
        r#"{"op":"agent_command_reset","agent":"claude"}"#,
    ]
    .into_iter()
    .enumerate()
    {
        let frame = format!(r#"{{"id":{id},"request":{request}}}"#);
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        assert_eq!(
            reply(&mut b, id as u64)["Err"],
            "not allowed from the browser",
            "{request}"
        );
    }
}

/// V2.5-9 (security review SHOULD): a paired browser can never merge, even with a well-formed request.
#[test]
fn browser_role_refuses_pr_merge() {
    let c = core("prmerge");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    let merge = r#"{"id":9,"request":{"op":"pr_merge","url":"https://github.com/o/r/pull/1","method":"squash","head":"0123456789abcdef0123456789abcdef01234567"}}"#;
    b.send(tungstenite::Message::Text(merge.into())).unwrap();
    assert_eq!(reply(&mut b, 9)["Err"], "not allowed from the browser");
}

/// A paired browser can never push, even with a well-formed request: the confirm strip is the Mac window's.
#[test]
fn browser_role_refuses_git_push() {
    let c = core("gitpush");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    let push = r#"{"id":9,"request":{"op":"git_push","session":"s","head":"0123456789abcdef0123456789abcdef01234567"}}"#;
    b.send(tungstenite::Message::Text(push.into())).unwrap();
    assert_eq!(reply(&mut b, 9)["Err"], "not allowed from the browser");
}

#[test]
fn pair_answer_window_only() {
    let c = core("windowonly");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let (_, _, body) = post_pair(addr, &addr.to_string(), "Second");
    let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // The browser path has no frame that approves anything.
    let mut b = browser_ws(addr, &token).unwrap();
    let answer = serde_json::json!({"id":3,"browser":{"op":"answer","id":id,"allow":true}});
    b.send(tungstenite::Message::Text(answer.to_string().into()))
        .unwrap();
    assert_eq!(reply(&mut b, 3)["Err"], "not allowed from the browser");
    // Nor does the owner socket: it reads only `api::Request`, which has no browser op.
    for op in [
        "browser",
        "browser_access",
        "pair_answer",
        "browser_pair_answer",
    ] {
        let r = serde_json::json!({"op":op,"id":id,"allow":true});
        assert!(
            serde_json::from_value::<crate::api::Request>(r).is_err(),
            "{op}"
        );
    }
    assert_eq!(c.browser.status().devices.len(), 1);
    // The Mac window can, and its `browser` event carries the pending sheet.
    let mut w = c.window_ws(&c.window_token).unwrap();
    let pending = loop {
        if let tungstenite::Message::Text(t) = w.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["event"] == "browser" {
                break v["pending"].clone();
            }
        }
    };
    assert_eq!(pending[0]["id"], id.as_str());
    assert_eq!(pending[0]["name"], "Second");
    assert_eq!(pending[0]["loopback"], true);
    w.send(tungstenite::Message::Text(answer.to_string().into()))
        .unwrap();
    assert!(
        reply(&mut w, 3)["Ok"]["status"]["devices"]
            .as_array()
            .unwrap()
            .len()
            == 2
    );
}

#[test]
fn browser_answer_noticed_on_mac() {
    let c = core("notice");
    let addr = c.enable();
    let token = c.pair(addr, "the owner's phone");
    let mut w = c.window_ws(&c.window_token).unwrap();
    let mut b = browser_ws(addr, &token).unwrap();
    let send = r#"{"id":4,"request":{"op":"send_text","id":"nope","text":"yes"}}"#;
    b.send(tungstenite::Message::Text(send.into())).unwrap();
    reply(&mut b, 4);
    let answer =
        r#"{"id":5,"request":{"op":"answer","item":"nope","answer":{"type":"allow_once"}}}"#;
    b.send(tungstenite::Message::Text(answer.into())).unwrap();
    reply(&mut b, 5);
    let until = Instant::now() + Duration::from_secs(3);
    let notices = loop {
        assert!(Instant::now() < until, "no notice reached the window");
        if let tungstenite::Message::Text(t) = w.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["event"] == "browser" && v["notices"].as_array().is_some_and(|n| n.len() == 2) {
                break v["notices"].clone();
            }
        }
    };
    assert_eq!(notices[0]["name"], "the owner's phone");
    assert_eq!(notices[0]["action"], "reply");
    assert_eq!(notices[1]["action"], "answer");
    // A watch is not a change: no notice for it.
    b.send(tungstenite::Message::Text(
        r#"{"id":6,"request":{"op":"list"}}"#.into(),
    ))
    .unwrap();
    reply(&mut b, 6);
    assert_eq!(c.browser.event()["notices"].as_array().unwrap().len(), 2);
}

#[test]
fn browser_responses_carry_csp() {
    let c = core("csp");
    let addr = c.enable();
    let host = addr.to_string();
    let csp = format!("content-security-policy: {}", CSP.to_ascii_lowercase());
    let responses = [
        get(addr, &host, "/", &[]),
        get(addr, &host, "/nope", &[]),
        get(addr, &host, "/pair/abc", &[]),
        get(addr, "evil.example", "/", &[]),
        post_pair(addr, &host, "x"),
        get(addr, &host, "/ws", &["Origin: http://evil.example"]),
    ];
    for (status, headers, _) in &responses {
        assert!(headers.contains(&csp), "{status}: {headers}");
        assert!(headers.contains("x-frame-options: deny"), "{status}");
        assert!(headers.contains("referrer-policy: no-referrer"), "{status}");
        assert!(CSP.contains("frame-ancestors 'none'") && CSP.contains("script-src 'self'"));
    }
    assert!(responses[2].1.contains("cache-control: no-store"));
    assert!(responses[4].1.contains("cache-control: no-store"));
    // The token refusal from the WebSocket handshake too.
    let refused = browser_ws(addr, "wrong").unwrap_err();
    match refused {
        tungstenite::Error::Http(r) => {
            assert_eq!(r.headers()["content-security-policy"], CSP);
        }
        other => panic!("{other}"),
    }
}

#[test]
fn browser_pairs_without_serving_web_ui() {
    let c = core("no-ui");
    let addr = c.enable();
    assert_eq!(status_of(browser_ws(addr, "wrong").unwrap_err()), 401);
    let token = c.pair(addr, "Phone");
    assert!(browser_ws(addr, &token).is_ok());

    for path in ["/", "/index.html", "/?query", "/assets/index.js"] {
        let (status, headers, body) = get(addr, &addr.to_string(), path, &[]);
        assert_eq!(status, "HTTP/1.1 404 Not Found", "GET {path}");
        assert!(headers.contains("content-type: text/plain"));
        assert_eq!(body, "not found");
    }
}

#[test]
fn browser_serves_no_local_files() {
    let c = core("assets");
    let addr = c.enable();
    let host = addr.to_string();
    std::fs::write(c.home.join("secret.txt"), "secret").unwrap();
    for path in [
        "/../Cargo.toml",
        "/%2e%2e/%2e%2e/etc/passwd",
        "/..%2f..%2fetc%2fpasswd",
        "/assets/",
        "/assets",
        "/secret.txt",
        "/browser-devices.json",
        "/window.json",
        "//etc/passwd",
        "/src/main.tsx",
    ] {
        let (status, _, body) = get(addr, &host, path, &[]);
        assert!(status.contains("404"), "{path}: {status}");
        assert!(
            !body.contains("secret") && !body.contains("root:"),
            "{path}"
        );
    }
    let (status, _, _) = raw(addr, &format!("DELETE / HTTP/1.1\r\nHost: {host}\r\n\r\n"));
    assert!(status.contains("404"));
}

#[test]
fn browser_origin_serves_no_artifacts() {
    // W1, C3: artifacts and web widgets stay on `nunchiro-artifact` in the app; this origin serves none.
    let c = core("artifacts");
    let addr = c.enable();
    for path in [
        "/artifact/x/index.html",
        "/artifacts/x",
        "/nunchiro-artifact/x",
        "/widgets/x/index.html",
    ] {
        let (status, _, _) = get(addr, &addr.to_string(), path, &[]);
        assert!(status.contains("404"), "{path}: {status}");
    }
}

#[test]
fn browser_cap_does_not_starve_window() {
    let c = core("cap");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let held: Vec<Ws> = (0..MAX_BROWSERS)
        .map(|_| browser_ws(addr, &token).unwrap())
        .collect();
    assert_eq!(status_of(browser_ws(addr, &token).unwrap_err()), 503);
    assert!(
        c.window_ws(&c.window_token).is_ok(),
        "the Mac window still connects"
    );
    drop(held);
}

#[test]
fn browser_port_taken_shows_problem() {
    let c = core("taken");
    let taken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let reply = c
        .browser
        .window_op(Op::Set {
            enabled: true,
            port: Some(port),
        })
        .unwrap();
    let crate::api::Reply::BrowserAccess { status } = reply else {
        panic!()
    };
    assert!(
        status.addresses.is_empty(),
        "never falls back to another port"
    );
    assert_eq!(
        status.problem.as_deref(),
        Some(&*format!("port {port} is in use by another program"))
    );
    assert!(
        c.browser
            .window_op(Op::Set {
                enabled: true,
                port: Some(80)
            })
            .is_err()
    );
    // The chosen port is written to disk; startup always resets enabled to false.
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(c.home.join("browser-access.json")).unwrap())
            .unwrap();
    assert_eq!(saved["enabled"], true);
    assert_eq!(saved["port"], port);
}

/// Ticket 1190 (needs 230): Yes to a folder-trust question is the owner's click in the Mac window only; a paired browser
/// gets the refusal and the card stays.
#[test]
fn browser_cannot_trust_a_folder() {
    let c = core("trust");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let choice = |label: &str, changes_settings| crate::queue::Choice {
        label: label.into(),
        keys: vec![],
        changes_settings,
    };
    let id = {
        let mut sessions = c.registry.lock().unwrap();
        let now = crate::queue::now_ms();
        (sessions.queue)
            .register("some-session", crate::api::AgentKind::Claude, now)
            .unwrap();
        sessions
            .queue
            .screen(
                "some-session",
                crate::queue::Kind::Dialog,
                " Accessing workspace:\n /tmp/p\n Quick safety check".into(),
                vec![
                    choice("No, exit", false),
                    choice("Yes, I trust this folder", true),
                ],
                crate::queue::now_ms(),
            )
            .unwrap();
        sessions.queue.items_of("some-session")[0].id.clone()
    };
    let mut b = browser_ws(addr, &token).unwrap();
    let frame = serde_json::json!({"id":9,"request":{"op":"answer","item":id,"answer":{"type":"choose","index":1}}});
    b.send(tungstenite::Message::Text(frame.to_string().into()))
        .unwrap();
    assert_eq!(
        reply(&mut b, 9)["Err"],
        "trust this folder in the Nunchiro window"
    );
    assert!(
        c.registry.lock().unwrap().queue.decision(&id).is_ok(),
        "left for the Mac"
    );
}

#[test]
fn browser_cannot_trust_a_remote_folder_or_send_window_answer() {
    let c = core("remotetrust");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let choice = |label: &str, changes_settings: bool| crate::queue::Choice {
        label: label.into(),
        keys: vec![],
        changes_settings,
    };
    let id = "remote-trust-1".to_string();
    {
        let mut sessions = c.registry.lock().unwrap();
        let now = crate::queue::now_ms();
        let mut row: crate::api::Session = serde_json::from_value(serde_json::json!({
            "machine": "mbp",
            "id": "remote-session",
            "kind": "claude",
            "project": "/tmp/p",
            "cwd": "/tmp/p",
            "label": "worker",
            "state": "running",
            "agent_session_id": null,
            "agent_version": null,
            "untested": false,
            "pid": null
        }))
        .unwrap();
        row.pending = vec![
            serde_json::from_value(serde_json::json!({
                "id": id,
                "session_id": "remote-session",
                "scope": "session",
                "kind": "dialog",
                "text": " Accessing workspace:\n /tmp/p\n Quick safety check",
                "choices": [
                    choice("No, exit", false),
                    choice(crate::queue::TRUST_YES, true),
                ],
                "sources": ["screen"],
                "observed_at": now,
                "actionable": true,
                "reconciled": false,
                "hook_event_id": null
            }))
            .unwrap(),
        ];
        sessions.remote.cache.insert("mbp".into(), vec![row]);
    }
    let mut b = browser_ws(addr, &token).unwrap();
    let frame = serde_json::json!({"id":9,"request":{"op":"answer","item":id,"answer":{"type":"choose","index":1}}});
    b.send(tungstenite::Message::Text(frame.to_string().into()))
        .unwrap();
    assert_eq!(
        reply(&mut b, 9)["Err"],
        "trust this folder in the Nunchiro window"
    );
    let win_frame = serde_json::json!({"id":10,"request":{"op":"window_answer","item":id,"answer":{"type":"choose","index":1}}});
    b.send(tungstenite::Message::Text(win_frame.to_string().into()))
        .unwrap();
    assert_eq!(reply(&mut b, 10)["Err"], "not allowed from the browser");
}

#[test]
fn browser_cannot_answer_owner_items() {
    let c = core("owner");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let id = c
        .registry
        .lock()
        .unwrap()
        .queue
        .ask_owner(
            "some-session",
            crate::queue::OwnerAsk::PermissionAnswers {
                project: "/tmp/project".into(),
            },
        )
        .unwrap();
    let mut b = browser_ws(addr, &token).unwrap();
    for answer in ["allow_once", "deny"] {
        let frame = serde_json::json!({"id":9,"request":{"op":"answer","item":id,"answer":{"type":answer}}});
        b.send(tungstenite::Message::Text(frame.to_string().into()))
            .unwrap();
        assert_eq!(
            reply(&mut b, 9)["Err"],
            "answer this on the Mac",
            "{answer}"
        );
    }
    assert!(
        c.registry
            .lock()
            .unwrap()
            .queue
            .owner_decision(&id)
            .is_some(),
        "left for the Mac"
    );
    assert!(c.browser.event()["notices"].as_array().unwrap().is_empty());
}

#[test]
fn revoke_race_closes_socket() {
    let c = core("race");
    let addr = c.enable();
    let _token = c.pair(addr, "Phone");
    let id = c.browser.status().devices[0].id.clone();
    // The token passed, then a revoke lands before the connection is registered.
    c.browser
        .window_op(Op::Revoke {
            device: Some(id.clone()),
        })
        .unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    let local = server.local_addr().unwrap();
    assert!(
        !c.browser.track(1, &id, local, server),
        "registration re-checks the device"
    );
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert_eq!(
        client.read(&mut [0u8; 1]).unwrap(),
        0,
        "the socket is closed"
    );
    assert!(lock(&c.browser.live).is_empty());
}

#[test]
fn idle_expiry_closes_live() {
    let c = core("idlelive");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut phone = browser_ws(addr, &token).unwrap();
    phone
        .send(tungstenite::Message::Text(
            r#"{"id":1,"request":{"op":"list"}}"#.into(),
        ))
        .unwrap();
    assert!(reply(&mut phone, 1).get("Ok").is_some());
    let used = c.browser.status().devices[0].last_used_ms;
    c.browser
        .close_expired(used + super::super::pair::IDLE_EXPIRY_MS);
    assert!(
        !lock(&c.browser.live).is_empty(),
        "day 30 still counts as used"
    );
    let started = Instant::now();
    c.browser
        .close_expired(used + super::super::pair::IDLE_EXPIRY_MS + 1);
    // Closed, not a read timeout: the socket ends well before its 5 s timeout.
    let error = loop {
        match phone.read() {
            Ok(_) => continue,
            Err(e) => break e,
        }
    };
    assert!(started.elapsed() < Duration::from_secs(2), "{error}");
    assert!(
        !matches!(&error, tungstenite::Error::Io(e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "{error}"
    );
}

// Ticket 362: a paired device cannot press Shift+Tab, in any encoding; Stop (a lone Esc), Ctrl-C and text still pass.
#[test]
fn browser_cannot_send_mode_keys() {
    let frame = |text: &str| {
        format!(r#"{{"id":1,"request":{{"op":"send_text","id":"s","text":"{text}"}}}}"#)
    };
    for text in [
        r"\u001b[Z",
        r"\u001b[1;2Z",
        r"\u001b[9;2u",
        r"\u009bZ",
        r"hi\u001b[Z",
    ] {
        assert!(allowed(&frame(text)).is_err(), "{text}");
    }
    for text in [r"\u001b", r"\u0003", r"yes\r"] {
        assert_eq!(allowed(&frame(text)), Ok(Some("reply")), "{text}");
    }
}

// Ticket 1059: a paired device reads the context but cannot type /context through the widget's refresh.
#[test]
fn browser_cannot_refresh_context() {
    assert_eq!(
        allowed(r#"{"id":1,"request":{"op":"session_context","id":"s"}}"#),
        Ok(None)
    );
    assert!(
        allowed(r#"{"id":1,"request":{"op":"session_context","id":"s","refresh":true}}"#).is_err()
    );
}

#[test]
fn threat_note_sendtext() {
    let doc = include_str!("../../../../docs/design/v25-threat-model.md");
    let w9 = doc.lines().find(|l| l.starts_with("| W9 |")).unwrap();
    assert!(w9.contains("`SendText` passes control bytes"), "{w9}");
    assert!(
        w9.contains("the same as the window's") && w9.contains("noticed on the Mac"),
        "{w9}"
    );
}

/// Ticket 358, whole bundle: every op the eight lanes added is owner-only across every non-owner
/// dimension in the live access table (session caller, outside token, Home lock, remote peer,
/// paired browser). The agent half runs over the socket too: `bundle_358_ops_are_refused_to_a_session` in tests/acp.rs.
#[test]
fn bundle_358_ops_are_in_every_owner_only_list() {
    let snap = include_str!("../../../../docs/api/access/requests.snap");
    let rows: std::collections::BTreeMap<&str, &str> = snap
        .split("# Dynamic")
        .next()
        .expect("canonical section in requests.snap")
        .lines()
        .filter_map(|line| line.trim().split_once(" | "))
        .collect();
    for op in [
        "AccountRename",
        "AgentUpdateStart",
        "AgentUpdateCancel",
        "AgentUpdateState",
        "AcpAgentSignIn",
        "AcpAgentSignInState",
        "AcpAgentSignInCancel",
        "AcpAgentSignOut",
        "AcpAgentTry",
        "AgentCommandStatus",
        "AgentCommandCheck",
        "AgentCommandGrant",
        "AgentCommandReset",
    ] {
        let cols = rows
            .get(op)
            .unwrap_or_else(|| panic!("{op} missing from requests.snap"));
        assert!(cols.contains("agent=deny"), "{op}: session access ({cols})");
        assert!(cols.contains("token=never"), "{op}: token access ({cols})");
        assert!(
            cols.contains("home_lock=deny"),
            "{op}: home_lock access ({cols})"
        );
        assert!(
            cols.contains("peer=local_only"),
            "{op}: remote access ({cols})"
        );
        assert!(
            cols.contains("browser=deny"),
            "{op}: browser access ({cols})"
        );
    }
}

/// Ticket 358, whole bundle: the ops the other browser tests do not send, refused over a paired browser's socket.
#[test]
fn browser_role_refuses_bundle_358_ops() {
    let c = core("bundle358");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    for (id, request) in [
        r#"{"op":"switch_model","id":"x","model":"fast","effort":null}"#,
        r#"{"op":"account_rename","agent":"claude","id":"a","label":"b"}"#,
        r#"{"op":"agent_update_start","tool":"claude"}"#,
        r#"{"op":"agent_update_cancel","tool":"claude"}"#,
        r#"{"op":"agent_update_state"}"#,
    ]
    .into_iter()
    .enumerate()
    {
        let frame = format!(r#"{{"id":{id},"request":{request}}}"#);
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        assert_eq!(
            reply(&mut b, id as u64)["Err"],
            "not allowed from the browser",
            "{request}"
        );
    }
}

/// Ticket 373: a paired browser never runs the by-branch PR lookup (the user's own gh in a worktree folder).
#[test]
fn browser_role_refuses_pr_branch() {
    let c = core("prbranch");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    let ask = r#"{"id":11,"request":{"op":"pr_branch","path":"/tmp"}}"#;
    b.send(tungstenite::Message::Text(ask.into())).unwrap();
    assert_eq!(reply(&mut b, 11)["Err"], "not allowed from the browser");
}

/// Ticket 372 threat 2: a paired browser cannot arm or cancel a resume at reset; it is denied by `access_row`.
#[test]
fn browser_role_refuses_limit_resume() {
    assert_eq!(
        crate::access::access_row(&crate::api::Request::Session(
            crate::api::SessionReq::LimitResume {
                id: "x".into(),
                on: true,
            }
        ))
        .paired_browser,
        crate::access::BrowserAccess::Deny
    );
    let c = core("limit372");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    for (id, on) in [(1u64, true), (2, false)] {
        let frame =
            format!(r#"{{"id":{id},"request":{{"op":"limit_resume","id":"x","on":{on}}}}}"#);
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        assert_eq!(
            reply(&mut b, id)["Err"],
            "not allowed from the browser",
            "{on}"
        );
    }
}

/// Ticket 259: a paired browser neither reads nor grants a worktree setup script (a grant runs it on this Mac).
#[test]
fn browser_role_refuses_setup_ops() {
    let c = core("setup259");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    for (id, request) in [
        r#"{"op":"setup_status","path":"/tmp"}"#,
        r#"{"op":"setup_grant","path":"/tmp","hash":"00"}"#,
    ]
    .into_iter()
    .enumerate()
    {
        let frame = format!(r#"{{"id":{id},"request":{request}}}"#);
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        assert_eq!(
            reply(&mut b, id as u64)["Err"],
            "not allowed from the browser",
            "{request}"
        );
    }
}

#[test]
fn browser_face_uses_authenticated_ws_and_refuses_http_route() {
    use crate::team::{Team, Teammate, face};

    let c = core("face-auth");
    let bot_id = Team::open(&c.home)
        .save(
            None,
            Teammate {
                id: String::new(),
                name: "Portrait".into(),
                job: "Tests remote portrait auth.".into(),
                kind: crate::api::AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()[0]
        .id
        .clone();

    // Minimal valid 1x1 RGB PNG.
    let min_png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let (png, sha) = face::sanitize_bytes(&c.home, min_png).unwrap();
    face::set_image(&c.home, &bot_id, &png, &sha, face::FaceSource::Upload, 1).unwrap();
    let stage = face::stage_image(&c.home, &png, &sha).unwrap();
    let sha16 = &sha[..16];

    let addr = c.enable();
    let host = addr.to_string();
    let token = c.pair(addr, "Phone");
    let bot_path = format!("/face/{bot_id}-{sha16}.png");
    let offer_path = format!("/face/offer-{stage}-{sha16}.png");
    let bearer = format!("Authorization: Bearer {token}");

    // Plain HTTP GET /face/... is no longer served on the browser listener (404 with or without auth).
    for (path, extra) in [
        (bot_path.as_str(), &[][..]),
        (bot_path.as_str(), &[bearer.as_str()][..]),
        (offer_path.as_str(), &[][..]),
        (offer_path.as_str(), &[bearer.as_str()][..]),
    ] {
        let (st, _, _) = get(addr, &host, path, extra);
        assert!(
            st.contains("404"),
            "/face/ must be 404 on browser HTTP: {path} -> {st}"
        );
    }

    // Nor is GET /face/... served on the window listener.
    let win_addr: SocketAddr = format!("127.0.0.1:{}", c.window_port).parse().unwrap();
    let win_host = win_addr.to_string();
    for path in [&bot_path, &offer_path] {
        let (st, _, body) = get(win_addr, &win_host, path, &[]);
        assert!(
            !st.contains("200"),
            "/face/ must not be served on window HTTP: {path} -> {st}"
        );
        assert!(!body.contains("IHDR"));
    }

    // Over paired browser WebSocket: BotFaceGet for bot portrait is allowed,
    // BotFaceGet for staged offer is refused, and BotFaceUpload is refused.
    let mut b = browser_ws(addr, &token).unwrap();
    let ok_get = serde_json::json!({
        "id": 10,
        "request": { "op": "bot_face_get", "id": bot_id, "sha16": sha16 }
    });
    b.send(tungstenite::Message::Text(ok_get.to_string().into()))
        .unwrap();
    let ok_resp = reply(&mut b, 10);
    let b64 = ok_resp["Ok"]["png_b64"].as_str().expect("bot_face_get Ok");
    assert_eq!(crate::images::decode(b64).unwrap(), png);

    let bad_offer = serde_json::json!({
        "id": 11,
        "request": { "op": "bot_face_get", "stage": stage, "sha16": sha16 }
    });
    b.send(tungstenite::Message::Text(bad_offer.to_string().into()))
        .unwrap();
    assert_eq!(reply(&mut b, 11)["Err"], "not allowed from the browser");

    let bad_upload = serde_json::json!({
        "id": 12,
        "request": {
            "op": "bot_face_upload",
            "id": bot_id,
            "upload": "upload-12345678",
            "offset": 0,
            "chunk_b64": "",
            "last": true,
            "sha256": sha
        }
    });
    b.send(tungstenite::Message::Text(bad_upload.to_string().into()))
        .unwrap();
    assert_eq!(reply(&mut b, 12)["Err"], "not allowed from the browser");
}

#[test]
fn a_paired_browser_reads_only_its_own_projection() {
    let c = core("asks");
    let addr = c.enable();
    let token = c.pair(addr, "the owner's phone");
    c.registry
        .lock()
        .unwrap()
        .queue
        .ask_owner(
            "s1",
            crate::queue::OwnerAsk::Outward {
                tool: "mcp__mail__send".into(),
                args: serde_json::json!({"to": ["a@example.com"]}),
                source: None,
                new_domains: vec![],
                from: "Chief".into(),
                hash: "h-exact".into(),
                yes_at: None,
                lines: vec![],
                effect: None,
                effect_id: None,
            },
        )
        .unwrap();
    let mut b = browser_ws(addr, &token).unwrap();
    b.send(tungstenite::Message::Text(
        r#"{"id":1,"request":{"op":"snapshot"}}"#.into(),
    ))
    .unwrap();
    // Both the reply to its own request and the pushed event: never a raw owner item, never the exact call.
    let (mut replied, mut pushed) = (None, None);
    // Each read waits at most the socket's 5 s read timeout (`ws`).
    while replied.is_none() || pushed.is_none() {
        if let tungstenite::Message::Text(t) = b.read().unwrap() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["id"] == 1 {
                replied = Some(v["response"]["Ok"].clone());
            } else if v["event"] == "snapshot" && v["asks"].is_array() {
                pushed = Some(v);
            }
        }
    }
    for snapshot in [replied.unwrap(), pushed.unwrap()] {
        let wire = snapshot.to_string();
        assert!(
            snapshot["owner_decisions"]
                .as_array()
                .is_none_or(|o| o.is_empty()),
            "{wire}"
        );
        assert_eq!(
            snapshot["asks"][0]["actions"],
            serde_json::json!([{"type": "handle_on_mac"}])
        );
        for exact in ["h-exact", "mcp__mail__send", "\"args\""] {
            assert!(!wire.contains(exact), "{exact}: {wire}");
        }
    }
}

#[test]
fn a_paired_browser_gets_no_week_of_lessons_and_answers_none() {
    let c = core("lessons");
    let place = c.home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    let notes = serde_json::json!({"version": 1, "next": 3, "notes": [],
        "waiting": [{"id": "l1", "project": place, "task": "t1", "text": "only for the Mac", "name": "Builder", "role": "builder", "at": 1, "shown": 2}],
        "weeks": [{"project": place, "made": 1, "items": [{"id": "l1", "no": 2}]}]});
    std::fs::write(c.home.join("notes.json"), notes.to_string()).unwrap();
    crate::ledger::lessons::look(&c.home);
    fn pushed<S: std::io::Read + std::io::Write>(ws: &mut tungstenite::WebSocket<S>) -> String {
        loop {
            if let tungstenite::Message::Text(t) = ws.read().unwrap()
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&t)
                && v["event"] == "snapshot"
            {
                return t.to_string();
            }
        }
    }
    let addr = c.enable();
    let token = c.pair(addr, "the owner's phone");
    let mut phone = browser_ws(addr, &token).unwrap();
    let theirs = pushed(&mut phone);
    let mut own = crate::http::tests::connect(c.window_port, &c.window_token);
    assert!(pushed(&mut own).contains("only for the Mac"));
    let asked = r#"{"id":1,"request":{"op":"snapshot"}}"#;
    phone
        .send(tungstenite::Message::Text(asked.into()))
        .unwrap();
    for wire in [theirs, reply(&mut phone, 1).to_string()] {
        assert!(!wire.contains("lesson"), "{wire}");
    }
    for (id, ask) in [(2, r#""not_keep","id":"l1""#), (3, r#""hide""#)] {
        let nay = format!(r#"{{"id":{id},"request":{{"op":"note","operation":{ask},"nos":[2]}}}}"#);
        phone.send(tungstenite::Message::Text(nay.into())).unwrap();
        assert_eq!(reply(&mut phone, id)["Err"], "not allowed from the browser");
    }
}

/// Whether the hook of a permission that comes now may wait for an answer: a window is there to give it.
fn hook_may_wait(c: &Core, event: &str) -> bool {
    let now = crate::queue::now_ms();
    c.registry.lock().unwrap().queue.begin_hook(event, now)
}

/// Whether no window counts any more within the 4 s that a closed link has (its 3 s, and one for a slow Mac).
fn ends_after_the_close(c: &Core) -> bool {
    let closed = Instant::now();
    while closed.elapsed() < Duration::from_secs(4) {
        if !hook_may_wait(c, "after-the-close") {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// This Mac's own window, read up to its first list of sessions. It sends nothing.
fn window_with_its_list(c: &Core) -> Ws {
    let mut ws = c.window_ws(&c.window_token).unwrap();
    loop {
        if let tungstenite::Message::Text(t) = ws.read().unwrap()
            && serde_json::from_str::<serde_json::Value>(&t).unwrap()["event"] == "snapshot"
        {
            return ws;
        }
    }
}

#[test]
fn an_open_window_counts_from_its_first_list_of_sessions() {
    let c = core("window-counts");
    assert!(!hook_may_wait(&c, "before"), "no window is open");
    let mut ws = window_with_its_list(&c);
    assert!(
        hook_may_wait(&c, "listed"),
        "a window that shows the sessions must count, also before its first message"
    );
    let _ = ws.close(None);
    drop(ws);
    assert!(ends_after_the_close(&c), "a closed window counts no longer");
}

#[test]
fn of_two_open_windows_the_other_counts_after_one_closes() {
    let c = core("two-windows");
    let (mut one, mut two) = (window_with_its_list(&c), window_with_its_list(&c));
    let _ = one.close(None);
    drop(one);
    // Past the 3 s that the closed window leaves behind: only the open one can count now.
    thread::sleep(Duration::from_millis(3600));
    assert!(hook_may_wait(&c, "other"), "the open window still counts");
    let _ = two.close(None);
    drop(two);
    assert!(ends_after_the_close(&c), "no window is open");
}

#[test]
fn an_open_window_lets_a_hook_wait_and_answers_nothing() {
    let c = core("window-answers-nothing");
    let now = crate::queue::now_ms();
    let ask = serde_json::json!({
        "tool_name": "Bash",
        "tool_input": {"command": "touch note.txt"},
        "nunchiro_event_id": "asked"
    });
    {
        let mut sessions = c.registry.lock().unwrap();
        let queue = &mut sessions.queue;
        queue
            .register("s", crate::api::AgentKind::Claude, now)
            .unwrap();
        queue
            .observe("s", "PermissionRequest", &ask, "hook", now)
            .unwrap();
    }
    let _ws = window_with_its_list(&c);
    assert!(hook_may_wait(&c, "asked"), "the window lets the hook wait");
    thread::sleep(Duration::from_millis(500));
    let mut sessions = c.registry.lock().unwrap();
    let queue = &mut sessions.queue;
    assert_eq!(queue.hook_response("asked"), None, "nobody answered");
    let items = queue.items_of("s");
    assert_eq!(items.len(), 1, "the request still waits: {items:?}");
    assert_eq!(items[0].screen_text, None, "and nothing proved it");
}

/// A paired browser, another token, a page of an artifact, a program without an origin, and what `core.sock` hands on
/// for a linked Mac: none of them is this Mac's own window.
#[test]
fn a_link_that_is_not_this_macs_window_does_not_count() {
    let c = core("not-the-window");
    let addr = c.enable();
    let device = c.pair(addr, "Phone");
    let mut phone = browser_ws(addr, &device).unwrap();
    let list = r#"{"id":1,"request":{"op":"snapshot"}}"#;
    phone.send(tungstenite::Message::Text(list.into())).unwrap();
    assert!(reply(&mut phone, 1).get("Ok").is_some());
    assert!(!hook_may_wait(&c, "phone"), "a paired browser");

    let port: SocketAddr = format!("127.0.0.1:{}", c.window_port).parse().unwrap();
    let own = Some("tauri://localhost");
    for (who, origin, token, status) in [
        ("an agent's token", own, "agent-token", 401),
        (
            "an artifact's page",
            Some("nunchiro-artifact://localhost"),
            c.window_token.as_str(),
            403,
        ),
        ("no origin", None, c.window_token.as_str(), 403),
    ] {
        let refused = ws(port, &port.to_string(), origin, token);
        assert_eq!(status_of(refused.unwrap_err()), status, "{who}");
        assert!(!hook_may_wait(&c, who), "{who}");
    }

    let snapshot = crate::api::Request::Session(crate::api::SessionReq::Snapshot);
    c.registry.lock().unwrap().handle(snapshot).unwrap();
    assert!(!hook_may_wait(&c, "socket"), "a read over core.sock");
}
