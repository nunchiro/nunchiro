//! Live WebSocket `tree` broadcast tests for `Request::TreeEdit`.
use super::{Message, Ordering, spawn};
use crate::{api::*, sessions::Sessions, tree::TreeEdit};
use std::{
    fs,
    net::TcpStream,
    sync::{Arc, Mutex, atomic::AtomicBool},
    thread,
    time::{Duration, Instant},
};
use tungstenite::client::IntoClientRequest;

fn connect_ws(
    port: u16,
    token: &str,
) -> tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>> {
    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    let (ws, _) = tungstenite::connect(req).unwrap();
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    }
    ws
}

fn read_tree_event(
    ws: &mut tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>,
    timeout: Duration,
    predicate: impl Fn(&serde_json::Value) -> bool,
) -> Option<serde_json::Value> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        match ws.read() {
            Ok(Message::Text(text)) => {
                let msg: serde_json::Value = serde_json::from_str(&text).unwrap();
                if msg["event"] == "tree" && predicate(&msg["tree"]) {
                    return Some(msg);
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
    None
}

#[test]
fn tree_edit_broadcasts_live_tree_event_to_non_feed_windows_only() {
    // Paired-browser connections receive `tree` pushes because `TreeGet` is `Br::Watch`.
    assert_eq!(
        crate::access::access_row(&Request::Tree(TreeReq::TreeGet)).paired_browser,
        crate::access::BrowserAccess::Watch
    );

    let home = std::env::temp_dir().join(format!("nunchiro-tree-ws-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let proj = home.join("demo-proj");
    fs::create_dir_all(&proj).unwrap();
    let proj_canon = fs::canonicalize(&proj).unwrap();
    let proj_str = proj_canon.to_string_lossy().into_owned();

    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = spawn(&home, registry.clone(), stopping.clone()).unwrap();

    let mut win1 = connect_ws(port, &token);
    let mut win2 = connect_ws(port, &token);
    let mut feed_ws = connect_ws(port, &token);

    // Mark feed_ws as a feed socket (`layout_feed: true`) and wait for its ack.
    feed_ws
        .send(Message::Text(
            serde_json::json!({ "id": 1, "layout_feed": true })
                .to_string()
                .into(),
        ))
        .unwrap();
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no layout_feed ack"
        );
        if let Ok(Message::Text(t)) = feed_ws.read() {
            let v: serde_json::Value = serde_json::from_str(&t).unwrap();
            if v["id"] == 1 {
                assert!(v["response"]["Ok"].is_object(), "{v}");
                break;
            }
        }
    }

    // Simulate a CLI/Unix-socket Request::TreeEdit directly on the core registry.
    let add = crate::tree::check_edit(TreeEdit::Add {
        project: proj_str.clone(),
        added: true,
    })
    .unwrap();
    registry
        .lock()
        .unwrap()
        .handle(Request::Tree(TreeReq::TreeEdit { edit: add }))
        .unwrap();

    // Both normal windows receive `{"event":"tree","tree":...}` promptly.
    let ev1 = read_tree_event(&mut win1, Duration::from_secs(3), |t| {
        t["added"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == &proj_str))
    })
    .expect("win1 should receive tree broadcast after add");
    assert_eq!(ev1["event"], "tree");

    let ev2 = read_tree_event(&mut win2, Duration::from_secs(3), |t| {
        t["added"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == &proj_str))
    })
    .expect("win2 should receive tree broadcast after add");
    assert_eq!(ev2["event"], "tree");

    // Now edit via WebSocket on win1 (remove the project) and verify win2 sees the broadcast too.
    win1.send(Message::Text(
        serde_json::json!({
            "id": 2,
            "request": {
                "op": "tree_edit",
                "edit": { "op": "add", "project": proj_str, "added": false }
            }
        })
        .to_string()
        .into(),
    ))
    .unwrap();

    let ev2_rm = read_tree_event(&mut win2, Duration::from_secs(3), |t| {
        t.get("added").is_none() || t["added"].as_array().is_some_and(|a| a.is_empty())
    })
    .expect("win2 should receive tree broadcast after WS remove");
    assert_eq!(ev2_rm["event"], "tree");

    // Feed socket must NOT have received any `tree` event.
    let feed_ev = read_tree_event(&mut feed_ws, Duration::from_millis(300), |_| true);
    assert!(
        feed_ev.is_none(),
        "feed socket must not receive tree events: {feed_ev:?}"
    );

    // Refused TreeEdit must NOT broadcast a tree event.
    assert!(
        registry
            .lock()
            .unwrap()
            .handle(Request::Tree(TreeReq::TreeEdit {
                edit: TreeEdit::GroupDissolve {
                    name: "no-such-group".into(),
                },
            }))
            .is_err()
    );
    let refused_ev = read_tree_event(&mut win2, Duration::from_millis(250), |_| true);
    assert!(
        refused_ev.is_none(),
        "refused TreeEdit must not broadcast: {refused_ev:?}"
    );

    stopping.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(50));
    let _ = fs::remove_dir_all(&home);
}
