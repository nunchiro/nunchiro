//! REMOTE-CHAT-01: Security-core remote chat relay, ContextRing, Diff/Files, PermChip,
//! SideChat, ReadOnly link enforcement, paired-browser isolation, and older-protocol fallback.
#[path = "fixtures/home.rs"]
mod home;

use nunchiro_core::{
    api::{RefusalCode, Request},
    machines::{self, policy, read_only},
    server,
    team::{face::strip_png_metadata, face_presets::bundled_png},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::{Path, PathBuf},
    time::Duration,
};
use tungstenite::{
    Message,
    client::IntoClientRequest,
    http::{HeaderValue, Request as HttpRequest},
};

const REMOTE_SESSION: &str = "remote-chat-1";

struct Harness {
    guard: home::ServeGuard,
    root: PathBuf,
}

impl Harness {
    fn new(tag: &str, relay_script: &str) -> Self {
        Self::with_hello(
            tag,
            r#"{"type":"hello","protocol":2,"version":"0.9.9-fake","capabilities":["remote_chat"]}"#,
            relay_script,
        )
    }

    fn with_hello(tag: &str, hello_line: &str, relay_script: &str) -> Self {
        let root = home::short(tag);
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("fake")).unwrap();
        fs::write(
            root.join("settings.json"),
            json!({
                "machines": {
                    "macbook": {
                        "projects": { "/local/app": "/srv/app" }
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("machines.json"),
            json!({ "version": 1, "machines": ["macbook"] }).to_string(),
        )
        .unwrap();
        let row = json!({
            "type": "sessions",
            "sessions": [{
                "id": REMOTE_SESSION,
                "kind": "claude",
                "project": "/srv/app",
                "cwd": "/srv/app",
                "label": "remote claude",
                "state": "running",
                "agent_session_id": "11111111-1111-1111-1111-111111111111",
                "agent_version": "2.1.341",
                "untested": false,
                "permission_mode": "accept edits"
            }]
        });
        fs::write(root.join("fake/state"), format!("{row}\n")).unwrap();
        let ssh_script = format!(
            r#"#!/bin/sh
set -eu
fake="$NUNCHIRO_HOME/fake"
for command; do :; done
case "$command" in
*"machine relay --stream"*)
    [ ! -e "$fake/down" ] || exit 255
    exec 3<&0
    {{ cat <&3; kill $$; }} >/dev/null 2>&1 &
    printf '%s\n' '{hello_line}'
    sent=
    i=0
    while [ $i -lt 2400 ] && [ -d "$fake" ] && [ ! -e "$fake/down" ]; do
        state=$(cat "$fake/state" 2>/dev/null || true)
        if [ -n "$state" ] && [ "$state" != "$sent" ]; then printf '%s\n' "$state"; sent=$state; fi
        sleep 0.05
        i=$((i + 1))
    done
    ;;
*"machine relay"*)
    body=$(cat)
    printf '%s\n' "$body" >> "$fake/requests"
{relay_script}
    ;;
*)
    echo 'unexpected remote command' >&2
    exit 2
    ;;
esac
"#
        );
        let ssh = root.join("bin/ssh");
        fs::write(&ssh, ssh_script).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
        let guard = home::spawn_serve(&root, &[("NUNCHIRO_SSH", ssh.to_str().unwrap())]);
        Self { guard, root }
    }

    fn owner_ws(&self) -> tungstenite::WebSocket<TcpStream> {
        let info =
            serde_json::to_value(server::call(&self.guard.home, Request::WindowAuth).unwrap())
                .unwrap();
        let port = info["port"].as_u64().unwrap() as u16;
        let token = info["token"].as_str().unwrap();
        let mut req = format!("ws://127.0.0.1:{port}/ws")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("Origin", HeaderValue::from_static("tauri://localhost"));
        req.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(&format!("nunchiro.v1, nunchiro.token.{token}")).unwrap(),
        );
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        tungstenite::client(req, stream).unwrap().0
    }

    /// The socket of the connection to the linked Mac, which the stand-in for ssh does not make.
    fn mux(&self) -> UnixListener {
        UnixListener::bind(self.root.join("mux/0")).unwrap()
    }
    /// The one-shot requests that went to the linked Mac.
    fn sent(&self) -> String {
        fs::read_to_string(self.root.join("fake/requests")).unwrap_or_default()
    }

    fn wait_for_remote_row(&self, ws: &mut tungstenite::WebSocket<TcpStream>) {
        home::wait_until(
            "remote session pushed to owner WS",
            Duration::from_secs(6),
            || match ws.read() {
                Ok(Message::Text(t)) => {
                    let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                    if v["event"] == "snapshot"
                        && v["sessions"]
                            .as_array()
                            .is_some_and(|s| s.iter().any(|r| r["id"] == REMOTE_SESSION))
                    {
                        Ok(())
                    } else {
                        Err(format!("event={}", v["event"]))
                    }
                }
                Ok(_) => Err("non-text".into()),
                Err(e) => Err(e.to_string()),
            },
        );
    }
}

fn ws_reply(ws: &mut tungstenite::WebSocket<TcpStream>, id: u64) -> Value {
    home::wait_until(
        &format!("reply id={id}"),
        Duration::from_secs(6),
        || match ws.read() {
            Ok(Message::Text(t)) => {
                let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                if v["id"] == id {
                    Ok(v["response"].clone())
                } else {
                    Err(format!("other frame: {v}"))
                }
            }
            Ok(_) => Err("non-text".into()),
            Err(e) => Err(e.to_string()),
        },
    )
}

fn ws_event(ws: &mut tungstenite::WebSocket<TcpStream>, event: &str) -> Value {
    home::wait_until(
        &format!("event={event}"),
        Duration::from_secs(6),
        || match ws.read() {
            Ok(Message::Text(t)) => {
                let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                if v["event"] == event {
                    Ok(v)
                } else {
                    Err(format!("other frame: {v}"))
                }
            }
            Ok(_) => Err("non-text".into()),
            Err(e) => Err(e.to_string()),
        },
    )
}

fn send_frame(ws: &mut tungstenite::WebSocket<TcpStream>, frame: Value) {
    ws.send(Message::Text(frame.to_string().into())).unwrap();
}

const STRUCTURED_RELAY: &str = r#"
    case "$body" in
    *'"op":"chat_page"'*)
        if [ -e "$fake/chat-live" ] && printf '%s' "$body" | grep -q '"after":1'; then
            printf '%s\n' '{"Ok":{"type":"chat_page","session":"remote-chat-1","page":{"schema_version":1,"generation":1,"events":[{"schema_version":1,"cursor":2,"data":{"kind":"message","role":"assistant","text":"live remote reply"}}],"before":null,"end":2,"banner":null,"skipped":0}}}'
        elif printf '%s' "$body" | grep -q '"after":1'; then
            printf '%s\n' '{"Ok":{"type":"chat_page","session":"remote-chat-1","page":{"schema_version":1,"generation":1,"events":[],"before":null,"end":1,"banner":null,"skipped":0}}}'
        else
            printf '%s\n' '{"Ok":{"type":"chat_page","session":"remote-chat-1","page":{"schema_version":1,"generation":1,"events":[{"schema_version":1,"cursor":1,"data":{"kind":"message","role":"user","text":"hello remote"}}],"before":null,"end":1,"banner":null,"skipped":0}}}'
        fi
        ;;
    *'"op":"session_context"'*)
        printf '%s\n' '{"Ok":{"type":"session_context","used":80000,"window":200000,"used_percentage":40.0,"model":"claude-sonnet-4-20250514"}}'
        ;;
    *'"op":"diff_list"'*)
        printf '%s\n' '{"Ok":{"type":"diff","base":{"kind":"commit","sha":"abc1234"},"files":[{"path":"src/lib.rs","status":"M","old_path":null,"additions":4,"deletions":1,"binary":false}],"truncated":false}}'
        ;;
    *'"op":"diff_file"'*)
        printf '%s\n' '{"Ok":{"type":"diff_file","path":"src/lib.rs","status":"M","old_path":null,"binary":false,"too_large":false,"patch":"@@ -1,1 +1,2 @@\n+pub fn remote() {}\n"}}'
        ;;
    *'"op":"handoff_preview"'*)
        printf '%s\n' '{"Ok":{"type":"handoff","text":"Summary of remote session","bytes":25,"prompts":1,"files":1}}'
        ;;
    *'"op":"pr_chip"'*)
        printf '%s\n' '{"Ok":{"type":"pr_chip","chip":{"url":"https://github.com/org/repo/pull/42","state":"open"}}}'
        ;;
    *'"op":"set_mode"'*)
        printf '%s\n' '{"Ok":{"type":"ack"}}'
        ;;
    *)
        printf '%s\n' '{"Ok":{"type":"ack"}}'
        ;;
    esac
"#;

#[test]
fn remote_chat_page_context_diff_and_set_mode_relay_over_owner_ws() {
    let h = Harness::new("rc-live", STRUCTURED_RELAY);
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);

    // 1. Structured ChatFrame initial page + live push update over bounded RemoteTab.
    let mut feed_ws = h.owner_ws();
    send_frame(&mut feed_ws, json!({"id": 1, "layout_feed": true}));
    assert_eq!(ws_reply(&mut feed_ws, 1)["Ok"]["type"], "ack");

    send_frame(&mut feed_ws, json!({"id": 2, "chat": REMOTE_SESSION}));
    let page = ws_reply(&mut feed_ws, 2);
    assert_eq!(page["Ok"]["type"], "chat_page", "ChatFrame reply: {page}");
    assert_eq!(
        page["Ok"]["page"]["events"][0]["data"]["text"],
        "hello remote"
    );

    // Trigger a live chat update on the remote machine and confirm it pushes as `event: "chat"`.
    fs::write(h.root.join("fake/chat-live"), "1").unwrap();
    let pushed = ws_event(&mut feed_ws, "chat");
    assert_eq!(pushed["session"], REMOTE_SESSION);
    assert_eq!(
        pushed["page"]["events"][0]["data"]["text"],
        "live remote reply"
    );

    // 2. SessionContext (read-only refresh=false) relays to remote core; refresh=true stays local-only.
    send_frame(
        &mut ws,
        json!({"id": 10, "request": {"op": "session_context", "id": REMOTE_SESSION, "refresh": false}}),
    );
    let ctx = ws_reply(&mut ws, 10);
    assert_eq!(ctx["Ok"]["type"], "session_context", "ctx reply: {ctx}");
    assert_eq!(ctx["Ok"]["used"], 80000);
    assert_eq!(ctx["Ok"]["window"], 200000);

    let refresh_err = server::call(
        &h.guard.home,
        Request::Machine(nunchiro_core::api::MachineReq::Remote {
            machine: "macbook".into(),
            user: None,
            request: Box::new(Request::Chat(nunchiro_core::api::ChatReq::SessionContext {
                id: REMOTE_SESSION.into(),
                refresh: true,
            })),
        }),
    )
    .unwrap_err();
    assert_eq!(
        refresh_err,
        "operation is local owner-only; remote forwarding is not permitted"
    );

    // 3. DiffList, DiffFile, SetMode, HandoffPreview, and PrChip relay cleanly.
    send_frame(
        &mut ws,
        json!({"id": 11, "request": {"op": "diff_list", "session": REMOTE_SESSION}}),
    );
    let diff = ws_reply(&mut ws, 11);
    assert_eq!(diff["Ok"]["type"], "diff", "diff_list reply: {diff}");
    assert_eq!(diff["Ok"]["files"][0]["path"], "src/lib.rs");

    send_frame(
        &mut ws,
        json!({"id": 12, "request": {"op": "diff_file", "session": REMOTE_SESSION, "path": "src/lib.rs"}}),
    );
    let patch = ws_reply(&mut ws, 12);
    assert_eq!(patch["Ok"]["type"], "diff_file", "diff_file reply: {patch}");

    send_frame(
        &mut ws,
        json!({"id": 13, "request": {"op": "set_mode", "id": REMOTE_SESSION, "mode": "plan"}}),
    );
    assert_eq!(ws_reply(&mut ws, 13)["Ok"]["type"], "ack");

    send_frame(
        &mut ws,
        json!({"id": 14, "request": {"op": "handoff_preview", "id": REMOTE_SESSION, "last_five": true}}),
    );
    let hp = ws_reply(&mut ws, 14);
    assert_eq!(hp["Ok"]["type"], "handoff", "handoff_preview reply: {hp}");

    send_frame(
        &mut feed_ws,
        json!({"id": 15, "request": {"op": "pr_chip", "id": REMOTE_SESSION}}),
    );
    let pr = ws_reply(&mut feed_ws, 15);
    assert_eq!(pr["Ok"]["type"], "pr_chip", "pr_chip reply: {pr}");
    assert_eq!(
        pr["Ok"]["chip"]["url"],
        "https://github.com/org/repo/pull/42"
    );

    // 4. Carbon S1.2: explicit Request::Remote over owner WS (`spawn_machine_frame`) enforces check_route_mismatch!
    send_frame(
        &mut ws,
        json!({"id": 16, "request": {"op": "remote", "machine": "wrong-peer", "request": {"op": "diff_list", "session": REMOTE_SESSION}}}),
    );
    let mismatch = ws_reply(&mut ws, 16);
    assert_eq!(
        mismatch["Err"],
        format!("session {REMOTE_SESSION} is on macbook"),
        "spawn_machine_frame must enforce check_route_mismatch: {mismatch}"
    );
}

fn portrait_of(id: Option<&str>, stage: Option<&str>) -> Request {
    Request::BotFaceGet {
        id: id.map(String::from),
        stage: stage.map(String::from),
        sha16: "0123456789abcdef".into(),
    }
}

/// Answers each request for a portrait with `fake/answer`.
const FACE_RELAY: &str = r#"
    case "$body" in
    *'"op":"bot_face_get"'*) cat "$fake/answer" ;;
    *) printf '%s\n' '{"Ok":{"type":"ack"}}' ;;
    esac
"#;
fn answer(h: &Harness, png_b64: &str) {
    let said = json!({"Ok": {"type": "bot_face_png", "png_b64": png_b64}});
    fs::write(h.root.join("fake/answer"), format!("{said}\n")).unwrap();
}
/// A portrait as a core keeps it: 256 x 256, without extra data.
fn picture() -> Vec<u8> {
    strip_png_metadata(bundled_png("triage").unwrap()).unwrap()
}
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in bytes.chunks(3) {
        let n = part.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - part.len()));
        for i in 0..4 {
            let six = (n >> (18 - 6 * i)) & 63;
            out.push(if i <= part.len() {
                ABC[six as usize] as char
            } else {
                '='
            });
        }
    }
    out
}
/// Asks for the portrait of a bot on `machine`, as the window does.
fn ask_portrait(ws: &mut tungstenite::WebSocket<TcpStream>, id: u64, machine: &str) -> Value {
    let inner = json!({"op": "bot_face_get", "id": "bot-1", "sha16": "0123456789abcdef"});
    send_frame(
        ws,
        json!({"id": id, "request": {"op": "remote", "machine": machine, "request": inner}}),
    );
    ws_reply(ws, id)
}

/// What another Mac sends is a portrait only when it is one as this core writes it; anything else is no picture.
#[test]
fn a_portrait_of_a_linked_mac_is_checked_before_it_is_shown() {
    let h = Harness::new("rc-facebad", FACE_RELAY);
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);
    let _mux = h.mux();
    let good = picture();
    let mut giant = good.clone();
    giant[16..24].copy_from_slice(&[0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff]);
    let mut text = good.clone();
    let end = text.len() - 12; // the last chunk
    text.splice(end..end, *b"\0\0\0\x03tEXta\0b\0\0\0\0");
    let mut large = good.clone();
    large.resize(256 * 1024 + 1, 0);
    for (n, (what, sent)) in [
        (
            "no PNG",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        ),
        ("a giant size", giant),
        ("a text chunk", text),
        ("a cut one", good[..good.len() - 20].to_vec()),
        ("too many bytes", large),
    ]
    .into_iter()
    .enumerate()
    {
        answer(&h, &base64(&sent));
        let said = ask_portrait(&mut ws, 30 + n as u64, "macbook");
        assert_eq!(said, json!({"Err": "portrait not found"}), "{what}");
    }
    answer(&h, "no base64");
    let said = ask_portrait(&mut ws, 40, "macbook");
    assert_eq!(said, json!({"Err": "portrait not found"}));
    answer(&h, &base64(&good));
    let said = ask_portrait(&mut ws, 41, "macbook");
    assert_eq!(said["Ok"]["png_b64"], json!(base64(&good)));
}

/// A portrait is no reason to connect: it goes over a connection that is up, to a Mac that is in the list.
#[test]
fn a_portrait_opens_no_connection_and_adds_no_mac() {
    let h = Harness::new("rc-faceaway", FACE_RELAY);
    answer(&h, &base64(&picture()));
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);
    let list = || fs::read_to_string(h.root.join("machines.json")).unwrap();
    let before = list();
    let refused = |said: Value, machine: &str| {
        assert_eq!(
            said,
            json!({"Err": format!("machine {machine}: not connected")})
        );
        assert!(!h.sent().contains("bot_face_get"), "{}", h.sent());
    };
    // A Mac that was forgotten; a connection whose socket is gone.
    refused(ask_portrait(&mut ws, 50, "studio"), "studio");
    assert_eq!(list(), before, "the forgotten Mac is in the list again");
    refused(ask_portrait(&mut ws, 51, "macbook"), "macbook");
    // The connection dropped, and the window did not read that yet.
    let _mux = h.mux();
    fs::write(h.root.join("fake/down"), "").unwrap();
    let mut id = 60;
    home::wait_for("the connection stayed up", Duration::from_secs(10), || {
        id += 1;
        send_frame(
            &mut ws,
            json!({"id": id, "request": {"op": "machine_status"}}),
        );
        ws_reply(&mut ws, id)["Ok"]["machines"][0]["channel"]["state"] != "up"
    });
    refused(ask_portrait(&mut ws, 59, "macbook"), "macbook");
    assert_eq!(list(), before);
}

/// The row of a bot's seat on a linked Mac names its portrait, and the window reads that picture over the link; an offer
/// that waits on the other Mac is never read. A row with a wrong name of a portrait has none.
#[test]
fn a_linked_mac_sends_the_portrait_of_its_bots() {
    let h = Harness::new("rc-face", FACE_RELAY);
    let picture = base64(&picture());
    answer(&h, &picture);
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);
    let sha = "ab".repeat(32);
    let row = |id: &str, face: &str| {
        json!({
            "id": id, "kind": "claude", "project": "/srv/app", "cwd": "/srv/app", "label": id,
            "state": "running", "agent_session_id": null, "agent_version": null, "untested": false,
            "teammate": "bot-1", "bot_face": face
        })
    };
    let rows = json!({"type": "sessions", "sessions": [
        row("remote-seat-1", &sha), row("remote-seat-2", "../../etc"), row("remote-seat-3", &"AB".repeat(32))
    ]});
    fs::write(h.root.join("fake/state"), format!("{rows}\n")).unwrap();
    let faces = home::wait_until(
        "the rows of the linked Mac",
        Duration::from_secs(6),
        || match ws.read() {
            Ok(Message::Text(t)) => {
                let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                let all = v["sessions"].as_array().cloned().unwrap_or_default();
                let face = |id: &str| {
                    all.iter()
                        .find(|r| r["id"] == id)
                        .map(|r| r["bot_face"].clone())
                };
                match (
                    face("remote-seat-1"),
                    face("remote-seat-2"),
                    face("remote-seat-3"),
                ) {
                    (Some(a), Some(b), Some(c)) => Ok([a, b, c]),
                    _ => Err(format!("event={}", v["event"])),
                }
            }
            Ok(_) => Err("non-text".into()),
            Err(e) => Err(e.to_string()),
        },
    );
    assert_eq!(faces, [json!(sha), Value::Null, Value::Null]);

    let _mux = h.mux();
    let ask = |id: u64, inner: Value| json!({"id": id, "request": {"op": "remote", "machine": "macbook", "request": inner}});
    send_frame(
        &mut ws,
        ask(
            20,
            json!({"op": "bot_face_get", "id": "bot-1", "sha16": &sha[..16]}),
        ),
    );
    let said = ws_reply(&mut ws, 20);
    assert_eq!(said["Ok"]["png_b64"], json!(picture), "{said}");
    send_frame(
        &mut ws,
        ask(
            21,
            json!({"op": "bot_face_get", "stage": "offer-1", "sha16": &sha[..16]}),
        ),
    );
    let said = ws_reply(&mut ws, 21);
    assert_eq!(
        said["Err"], "operation is local owner-only; remote forwarding is not permitted",
        "{said}"
    );
}

#[test]
fn read_only_link_enforces_remote_chat_read_only_boundary() {
    let dir = home::short("rc01-ro");
    let mut file = policy::load_v2(&dir).unwrap();
    file.machines.entry("vps".into()).or_default().read_only = Some(policy::ReadOnlyLink {
        host: Some("vps.local".into()),
        ..Default::default()
    });
    policy::save_v2(&dir, &file).unwrap();

    // Pure session reads allowed on ReadOnly links (`PrChip` is WritableOnly because `read_pr_chip`
    // spawns `gh pr view` and writes Work Items via `Ledger::observe_pr_open`).
    for req in [
        Request::Chat(nunchiro_core::api::ChatReq::ChatPage {
            id: "s1".into(),
            before: None,
            after: None,
            generation: None,
        }),
        Request::Chat(nunchiro_core::api::ChatReq::SessionContext {
            id: "s1".into(),
            refresh: false,
        }),
        portrait_of(Some("bot-1"), None),
    ] {
        assert!(read_only::is_read(&req), "expected ReadOnly read: {req:?}");
        assert!(
            read_only::check_read_only_send(&dir, "vps", &req).is_ok(),
            "ReadOnly link should allow {req:?}"
        );
    }

    // Mutations, repo/diff/file reads, PrChip, HandoffPreview, SetMode, and refresh=true MUST be refused.
    for req in [
        portrait_of(None, Some("offer-1")),
        portrait_of(Some("bot-1"), Some("offer-1")),
        Request::PrChip { id: "s1".into() },
        Request::Chat(nunchiro_core::api::ChatReq::SessionContext {
            id: "s1".into(),
            refresh: true,
        }),
        Request::Chat(nunchiro_core::api::ChatReq::HandoffPreview {
            id: "s1".into(),
            through: None,
            last_five: true,
        }),
        Request::Chat(nunchiro_core::api::ChatReq::DiffList {
            session: "s1".into(),
            scope: Default::default(),
            git: false,
            fresh: false,
        }),
        Request::Chat(nunchiro_core::api::ChatReq::DiffFile {
            session: "s1".into(),
            path: "a.rs".into(),
            scope: Default::default(),
        }),
        Request::Permission(nunchiro_core::api::PermissionReq::SetMode {
            id: "s1".into(),
            mode: "plan".into(),
        }),
        Request::Chat(nunchiro_core::api::ChatReq::SendText {
            id: "s1".into(),
            text: "hi".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
        Request::Session(nunchiro_core::api::SessionReq::Close { id: "s1".into() }),
    ] {
        assert!(!read_only::is_read(&req), "must NOT be ReadOnly: {req:?}");
        let err = read_only::check_read_only_send(&dir, "vps", &req).unwrap_err();
        assert_eq!(
            RefusalCode::parse(&err),
            Some(RefusalCode::ReadOnlyLink),
            "wrong refusal for {req:?}: {err}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

fn enable_and_pair_browser(owner_ws: &mut tungstenite::WebSocket<TcpStream>) -> (String, String) {
    send_frame(
        owner_ws,
        json!({"id": 50, "browser": {"op": "set", "enabled": true, "port": 0}}),
    );
    let reply = ws_reply(owner_ws, 50);
    let addr = reply["Ok"]["status"]["addresses"][0]
        .as_str()
        .expect("browser address")
        .to_string();

    // Start pairing over HTTP POST /pair, approve from owner WS, poll GET /pair/<id> for token.
    let http = |req: String| -> Value {
        let mut s = TcpStream::connect(&addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let (_, json_body) = resp.split_once("\r\n\r\n").unwrap();
        serde_json::from_str(json_body).unwrap()
    };
    let body = r#"{"name":"Phone"}"#;
    let start = http(format!(
        "POST /pair HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    let pair_id = start["id"].as_str().unwrap().to_string();
    send_frame(
        owner_ws,
        json!({"id": 51, "browser": {"op": "answer", "id": pair_id, "allow": true}}),
    );
    assert!(ws_reply(owner_ws, 51)["Ok"].is_object());
    let done = http(format!(
        "GET /pair/{pair_id} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nConnection: close\r\n\r\n"
    ));
    let token = done["token"].as_str().unwrap().to_string();
    (addr, token)
}

fn connect_browser_ws(addr: &str, token: &str) -> tungstenite::WebSocket<TcpStream> {
    let req = HttpRequest::builder()
        .uri(format!("ws://{addr}/ws"))
        .header("Host", addr)
        .header("Origin", format!("http://{addr}"))
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .header(
            "Sec-WebSocket-Protocol",
            format!("nunchiro.v1, nunchiro.token.{token}"),
        )
        .body(())
        .unwrap();
    let stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    tungstenite::client(req, stream).unwrap().0
}

#[test]
fn paired_browser_never_forwards_remote_chat_context_or_diff() {
    let h = Harness::new("rc01-br", STRUCTURED_RELAY);
    let mut owner_ws = h.owner_ws();
    h.wait_for_remote_row(&mut owner_ws);

    let (addr, token) = enable_and_pair_browser(&mut owner_ws);
    let mut browser_ws = connect_browser_ws(&addr, &token);

    // Clear any prior requests log so we prove zero SSH invocations come from the browser.
    let req_log = h.root.join("fake/requests");
    let _ = fs::remove_file(&req_log);

    // 1. ChatFrame on remote session: must stay local-only (session not found), NEVER invoke SSH.
    send_frame(&mut browser_ws, json!({"id": 1, "chat": REMOTE_SESSION}));
    let r1 = ws_reply(&mut browser_ws, 1);
    assert!(r1["Err"].is_string(), "browser ChatFrame must fail: {r1}");

    // 2. Request::ChatPage on remote session: must fail locally.
    send_frame(
        &mut browser_ws,
        json!({"id": 2, "request": {"op": "chat_page", "id": REMOTE_SESSION}}),
    );
    let r2 = ws_reply(&mut browser_ws, 2);
    assert!(r2["Err"].is_string(), "browser ChatPage must fail: {r2}");

    // 3. Request::SessionContext on remote session: must stay local-only (Unknown), NEVER invoke SSH.
    send_frame(
        &mut browser_ws,
        json!({"id": 3, "request": {"op": "session_context", "id": REMOTE_SESSION, "refresh": false}}),
    );
    let r3 = ws_reply(&mut browser_ws, 3);
    assert_eq!(
        r3["Ok"]["type"], "unknown",
        "browser SessionContext must not reach remote: {r3}"
    );

    // 4. Request::DiffList on remote session: must fail locally (session not found).
    send_frame(
        &mut browser_ws,
        json!({"id": 4, "request": {"op": "diff_list", "session": REMOTE_SESSION}}),
    );
    let r4 = ws_reply(&mut browser_ws, 4);
    assert!(r4["Err"].is_string(), "browser DiffList must fail: {r4}");

    // 5. Request::SetMode, Request::HandoffPreview, and Request::Remote: refused by browser gate.
    for (id, req) in [
        (
            5,
            json!({"op": "set_mode", "id": REMOTE_SESSION, "mode": "plan"}),
        ),
        (
            6,
            json!({"op": "handoff_preview", "id": REMOTE_SESSION, "last_five": true}),
        ),
        (
            7,
            json!({"op": "remote", "machine": "macbook", "request": {"op": "chat_page", "id": REMOTE_SESSION}}),
        ),
    ] {
        send_frame(&mut browser_ws, json!({"id": id, "request": req}));
        assert_eq!(
            ws_reply(&mut browser_ws, id)["Err"],
            "not allowed from the browser"
        );
    }

    assert!(
        !req_log.exists(),
        "paired browser must NEVER trigger SSH relay; log: {:?}",
        fs::read_to_string(&req_log)
    );
}

const OLDER_PROTOCOL_RELAY: &str = r#"
    printf '%s\n' '{"Err":"legacy relay should not be probed via wording"}'
"#;

#[test]
fn older_protocol_remote_chat_returns_typed_unsupported_version() {
    // Fable S1: older peer omits `"capabilities":["remote_chat"]` in hello handshake.
    // Core must refuse with typed UnsupportedVersion purely from the handshake (zero refusal-wording matching,
    // zero one-shot SSH calls for chat_page / session_context).
    let h = Harness::with_hello(
        "rc01-old",
        r#"{"type":"hello","protocol":2,"version":"0.9.8-old"}"#,
        OLDER_PROTOCOL_RELAY,
    );
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);

    let mut feed_ws = h.owner_ws();
    send_frame(&mut feed_ws, json!({"id": 1, "layout_feed": true}));
    assert_eq!(ws_reply(&mut feed_ws, 1)["Ok"]["type"], "ack");

    send_frame(&mut feed_ws, json!({"id": 2, "chat": REMOTE_SESSION}));
    let chat_err = ws_reply(&mut feed_ws, 2)["Err"]
        .as_str()
        .expect("expected Err for older remote chat_page")
        .to_string();
    assert_eq!(
        RefusalCode::parse(&chat_err),
        Some(RefusalCode::UnsupportedVersion),
        "older remote chat_page must return typed unsupported_version, got: {chat_err}"
    );

    send_frame(
        &mut ws,
        json!({"id": 3, "request": {"op": "session_context", "id": REMOTE_SESSION, "refresh": false}}),
    );
    let ctx_err = ws_reply(&mut ws, 3)["Err"]
        .as_str()
        .expect("expected Err for older remote session_context")
        .to_string();
    assert_eq!(
        RefusalCode::parse(&ctx_err),
        Some(RefusalCode::UnsupportedVersion),
        "older remote session_context must return typed unsupported_version, got: {ctx_err}"
    );

    assert!(
        !h.root.join("fake/requests").exists(),
        "older peer without remote_chat capability must be refused from typed hello handshake without spawning one-shot SSH"
    );

    // Fable S4 / Carbon S3.1: 65 distinct failing remote sessions must emit ChatEnded and NEVER leak
    // the 64 MAX_WATCHES slots (65th distinct id must still return unsupported_version, NOT "too many watched chat sessions").
    let many_rows: Vec<Value> = (0..65)
        .map(|i| {
            json!({
                "id": format!("remote-leak-{i}"),
                "kind": "claude",
                "project": "/srv/app",
                "cwd": "/srv/app",
                "label": format!("leak {i}"),
                "state": "running",
                "agent_session_id": null,
                "agent_version": "2.1.341",
                "untested": false,
            })
        })
        .collect();
    fs::write(
        h.root.join("fake/state"),
        format!("{}\n", json!({"type": "sessions", "sessions": many_rows})),
    )
    .unwrap();
    home::wait_until(
        "65 remote rows pushed",
        Duration::from_secs(6),
        || match ws.read() {
            Ok(Message::Text(t)) => {
                let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                if v["event"] == "snapshot"
                    && v["sessions"]
                        .as_array()
                        .is_some_and(|s| s.iter().any(|r| r["id"] == "remote-leak-64"))
                {
                    Ok(())
                } else {
                    Err(format!("event={}", v["event"]))
                }
            }
            Ok(_) => Err("non-text".into()),
            Err(e) => Err(e.to_string()),
        },
    );
    for i in 0..65u64 {
        let fid = 100 + i;
        let sid = format!("remote-leak-{i}");
        send_frame(&mut feed_ws, json!({"id": fid, "chat": sid}));
        let err = ws_reply(&mut feed_ws, fid)["Err"]
            .as_str()
            .expect("expected Err on failed remote chat")
            .to_string();
        assert_eq!(
            RefusalCode::parse(&err),
            Some(RefusalCode::UnsupportedVersion),
            "iteration {i}: watch slot leaked (got {err})"
        );
    }

    // Silence unused import warning for `machines` when only policy/read_only are used directly.
    let _ = Path::new(".");
    let _ = machines::PROTOCOL;
}

const INVALID_POLL_SCHEMA_RELAY: &str = r#"
    case "$body" in
    *'"op":"chat_page"'*)
        if printf '%s' "$body" | grep -q '"after":1'; then
            printf '%s\n' '{"Ok":{"type":"chat_page","session":"remote-chat-1","page":{"schema_version":99,"generation":1,"events":[],"before":null,"end":1,"banner":null,"skipped":0}}}'
        else
            printf '%s\n' '{"Ok":{"type":"chat_page","session":"remote-chat-1","page":{"schema_version":1,"generation":1,"events":[{"schema_version":1,"cursor":1,"data":{"kind":"message","role":"user","text":"ok"}}],"before":null,"end":1,"banner":null,"skipped":0}}}'
        fi
        ;;
    *)
        printf '%s\n' '{"Ok":{"type":"ack"}}'
        ;;
    esac
"#;

#[test]
fn invalid_live_chat_page_ends_watch_cleanly_and_unwatch_chat_is_acked() {
    let h = Harness::new("rc-bad", INVALID_POLL_SCHEMA_RELAY);
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);

    let mut feed_ws = h.owner_ws();
    send_frame(&mut feed_ws, json!({"id": 1, "layout_feed": true}));
    assert_eq!(ws_reply(&mut feed_ws, 1)["Ok"]["type"], "ack");

    // Initial schema_version=1 page succeeds, then live poll returns schema_version=99 -> must emit chat_error (end watch).
    send_frame(&mut feed_ws, json!({"id": 2, "chat": REMOTE_SESSION}));
    assert_eq!(ws_reply(&mut feed_ws, 2)["Ok"]["type"], "chat_page");

    let err_ev = ws_event(&mut feed_ws, "chat_error");
    assert_eq!(err_ev["session"], REMOTE_SESSION);
    assert_eq!(err_ev["error"], "invalid remote chat page");

    // Fable S3: unwatch_chat frame is accepted cleanly.
    send_frame(
        &mut feed_ws,
        json!({"id": 3, "unwatch_chat": REMOTE_SESSION}),
    );
    assert_eq!(ws_reply(&mut feed_ws, 3)["Ok"]["type"], "ack");
}

#[test]
fn stopping_remote_chat_resubscribes_on_same_window_socket() {
    // Each one-shot SSH relay reads current state, even while the stream/master stays up.
    // The first core refuses live reads; the replacement serves a new page and live updates.
    let relay = format!(
        r#"
    if [ -e "$fake/chat-opened" ] && [ ! -e "$fake/replaced" ]; then
        printf '%s\n' '{{"Err":"core is stopping; request not served"}}'
        exit 0
    fi
    touch "$fake/chat-opened"
{STRUCTURED_RELAY}
"#
    );
    let h = Harness::new("rc-stop", &relay);
    let mut ws = h.owner_ws();
    h.wait_for_remote_row(&mut ws);
    send_frame(&mut ws, json!({"id": 1, "chat": REMOTE_SESSION}));
    assert_eq!(ws_reply(&mut ws, 1)["Ok"]["type"], "chat_page");
    let error = ws_event(&mut ws, "chat_error");
    assert_eq!(error["session"], REMOTE_SESSION);
    assert_eq!(error["error"], "core is stopping; request not served");

    // Retrying while still stopping refuses the subscription without breaking the socket.
    send_frame(&mut ws, json!({"id": 2, "chat": REMOTE_SESSION}));
    assert_eq!(
        ws_reply(&mut ws, 2)["Err"],
        "core is stopping; request not served"
    );
    fs::write(h.root.join("fake/replaced"), "yes").unwrap();
    send_frame(&mut ws, json!({"id": 3, "chat": REMOTE_SESSION}));
    assert_eq!(ws_reply(&mut ws, 3)["Ok"]["type"], "chat_page");
    fs::write(h.root.join("fake/chat-live"), "yes").unwrap();
    let live = ws_event(&mut ws, "chat");
    assert_eq!(live["session"], REMOTE_SESSION);
    assert_eq!(live["page"]["events"][0]["cursor"], 2);
    assert_eq!(
        live["page"]["events"][0]["data"]["text"],
        "live remote reply"
    );
}
