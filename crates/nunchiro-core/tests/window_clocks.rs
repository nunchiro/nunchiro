//! A window's pushed snapshots: a change of the `last_activity` clocks alone costs a few of them; any other goes at once.
#[path = "fixtures/home.rs"]
mod home;
use nunchiro_core::{api::*, server::call};
use serde_json::{Value, json};
use std::{
    fs,
    net::TcpStream,
    path::Path,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, client::IntoClientRequest, stream::MaybeTlsStream};

const CLOCKS_ALONE_EVERY_S: u64 = 10;
/// Proves that a change came although the clocks changed all the time, and long before their 10 s.
const AT_ONCE: Duration = Duration::from_secs(5);
/// Real changes in the counted time (the output starts and ends); another field that moves with the output costs more.
const OTHER_CHANGES: usize = 5;
const SLOW: Duration = Duration::from_secs(60);

/// A shell that prints every 50 ms until the file `print` is gone.
fn printing_shell(home: &Path) -> String {
    fs::write(home.join("print"), "").unwrap();
    let script = "while [ -e \"$1\" ]; do printf .; sleep 0.05; done; exec cat";
    start(
        home,
        &[
            "/bin/sh",
            "-c",
            script,
            "sh",
            home.join("print").to_str().unwrap(),
        ],
    )
}
fn start(home: &Path, args: &[&str]) -> String {
    let request = json!({"op":"start","session":{"kind":"shell","project":home,"args":args}});
    match call(home, serde_json::from_value(request).unwrap()).unwrap() {
        Reply::Started { session, .. } => session.id,
        _ => panic!("not started"),
    }
}
fn core_clock(home: &Path, id: &str) -> u64 {
    let list = serde_json::from_value(json!({"op":"list"})).unwrap();
    let Reply::Snapshot { sessions, .. } = call(home, list).unwrap() else {
        panic!("not a list");
    };
    let row = sessions.iter().find(|s| s.id == id).unwrap();
    row.attention.last_activity
}
fn clock(snapshot: &Value, id: &str) -> u64 {
    let rows = snapshot["sessions"].as_array().unwrap();
    rows.iter()
        .find(|s| s["id"] == id)
        .and_then(|s| s["attention"]["last_activity"].as_u64())
        .unwrap_or(0)
}
/// The paths of the values that differ, so a failure says which fields cost the sends.
fn differs(a: &Value, b: &Value, at: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
            for k in keys {
                differs(&a[k], &b[k], &format!("{at}.{k}"), out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            x.iter().zip(y).for_each(|(a, b)| differs(a, b, at, out));
        }
        _ if a != b => out.push(at.into()),
        _ => {}
    }
}

struct Window {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    /// Each snapshot and its bytes.
    seen: Vec<(usize, Value)>,
}
impl Window {
    fn open(home: &Path) -> Self {
        let info = serde_json::to_value(call(home, Request::WindowAuth).unwrap()).unwrap();
        let mut req = format!("ws://127.0.0.1:{}/ws", info["port"])
            .into_client_request()
            .unwrap();
        let token = format!(
            "nunchiro.v1, nunchiro.token.{}",
            info["token"].as_str().unwrap()
        );
        req.headers_mut()
            .insert("Origin", "tauri://localhost".parse().unwrap());
        req.headers_mut()
            .insert("Sec-WebSocket-Protocol", token.parse().unwrap());
        let (ws, _) = tungstenite::connect(req).unwrap();
        if let MaybeTlsStream::Plain(s) = ws.get_ref() {
            s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
        }
        Self { ws, seen: vec![] }
    }
    fn until(&mut self, what: &str, within: Duration, done: impl Fn(&Value) -> bool) -> Value {
        home::wait_until(what, within, || {
            while let Ok(message) = self.ws.read() {
                let Message::Text(text) = message else {
                    continue;
                };
                let event: Value = serde_json::from_str(&text).unwrap();
                if event["event"] == "snapshot" {
                    self.seen.push((text.len(), event));
                    let (_, last) = self.seen.last().unwrap();
                    if done(last) {
                        return Ok(last.clone());
                    }
                }
            }
            Err(format!("{} snapshots", self.seen.len()))
        })
    }
}

#[test]
fn the_clocks_alone_cost_a_window_few_snapshots_and_still_arrive() {
    let home = home::short("wclock");
    let _core = home::spawn_serve(&home, &[]);
    let shell = printing_shell(&home);
    let mut window = Window::open(&home);
    window.until("the printing shell", SLOW, |s| clock(s, &shell) > 0);
    let (started, first) = (Instant::now(), window.seen.len() - 1);
    let (mut moves, mut at) = (0, core_clock(&home, &shell));
    home::wait_until("25 moves of the clock", SLOW, || {
        let now = core_clock(&home, &shell);
        moves += u32::from(now != at);
        at = now;
        if moves >= 25 { Ok(()) } else { Err(moves) }
    });
    fs::remove_file(home.join("print")).unwrap();
    // No later change can carry the last clock over.
    window.until("the last clock", SLOW, |s| {
        clock(s, &shell) == core_clock(&home, &shell)
    });
    let took = started.elapsed();
    let mut fields = std::collections::BTreeMap::<Vec<String>, usize>::new();
    let mut alone = 0;
    for pair in window.seen[first..].windows(2) {
        let mut out = vec![];
        differs(&pair[0].1, &pair[1].1, "", &mut out);
        out.sort();
        out.dedup();
        alone += usize::from(out == [".sessions.attention.last_activity"]);
        *fields.entry(out).or_default() += 1;
    }
    let budget = 2 + (took.as_secs() / CLOCKS_ALONE_EVERY_S) as usize;
    let said = format!(
        "{alone} snapshots for the clocks alone in {took:?}, budget {budget}; changed fields: {fields:?}"
    );
    println!("{said}");
    assert!(alone <= budget, "{said}");
    let all: usize = fields.values().sum();
    assert!(all <= budget + OTHER_CHANGES, "{all} in all: {said}");
}

#[test]
fn a_real_change_reaches_a_window_at_once_with_the_present_clocks() {
    let home = home::short("wclock");
    let _core = home::spawn_serve(&home, &[]);
    let shell = printing_shell(&home);
    let mut window = Window::open(&home);
    let mut last = window.until("the printing shell", SLOW, |s| clock(s, &shell) > 0);
    // Each snapshot starts the 10 s again, so a held change would come 10 s after it.
    for _ in 0..2 {
        home::wait_for("the shell's clock to move", SLOW, || {
            core_clock(&home, &shell) > clock(&last, &shell)
        });
        let now = core_clock(&home, &shell);
        let other = start(&home, &["/bin/cat"]);
        last = window.until("the new session", AT_ONCE, |s| {
            s["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["id"] == other.as_str())
        });
        assert!(clock(&last, &shell) >= now, "it came with an old clock");
    }
}
