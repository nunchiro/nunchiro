//! Mixed-client compatibility, WebSocket refusal sibling, and unknown-variant tests for
//! `nunchiro-core` transports and `Reply`/`OwnerAsk` decoding (ADR 0004).
use super::*;
use crate::api::{CoreRefusalCode, Reply, Request, Response, decode_response};
use crate::queue::OwnerAsk;
use crate::sessions::Sessions;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

fn temp_home(tag: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!(
            "http-refusal-{tag}-{}",
            crate::store::new_id().unwrap()
        ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn ws_reply_frames_emit_structured_refusal_sibling_and_preserve_legacy_err() {
    let home = temp_home("ws-sibling");
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));

    // 1. Owner WS refuses non-owner-window Hands ops with both `response.Err` string and `refusal` sibling.
    let hands_req = json!({ "id": 11, "request": { "op": "hands_next" } }).to_string();
    let reply = super::super::wire_domains::try_handle_window_frame(&hands_req, &registry, &home)
        .expect("hands frame must route");
    assert_eq!(reply["id"], 11);
    let err_str = reply["response"]["Err"]
        .as_str()
        .expect("old clients read response.Err as string");
    assert!(
        err_str.starts_with("hands_permission_denied: "),
        "expected hands_permission_denied prefix, got {err_str}"
    );
    assert_eq!(reply["refusal"]["code"], "hands_permission_denied");
    assert_eq!(reply["refusal"]["params"], json!({}));

    // 2. Legacy-worded core refusals emit structured `refusal.code` while keeping exact legacy string.
    let malformed: Response = Err("malformed request".into());
    let malformed_frame = reply_frame(12, &malformed);
    assert_eq!(malformed_frame["response"]["Err"], "malformed request");
    assert_eq!(malformed_frame["refusal"]["code"], "malformed_request");

    let busy: Response = Err("too many requests in flight; try again".into());
    let busy_frame = reply_frame(13, &busy);
    assert_eq!(
        busy_frame["response"]["Err"],
        "too many requests in flight; try again"
    );
    assert_eq!(busy_frame["refusal"]["code"], "too_many_requests");

    // 3. Raw Value responses (remote_tab relay path) also emit the refusal sibling.
    let relayed_err = json!({ "Err": "offline: remote studio unreachable" });
    let relayed_frame = reply_value_frame(14, &relayed_err);
    assert_eq!(
        relayed_frame["response"]["Err"],
        "offline: remote studio unreachable"
    );
    assert_eq!(relayed_frame["refusal"]["code"], "offline");

    // 4. Ok responses and untyped prose refusals omit the `refusal` sibling.
    let ok_frame = reply_frame(15, &Ok::<Reply, String>(Reply::Ack));
    assert!(ok_frame.get("refusal").is_none());
    let untyped_frame = reply_frame(16, &Err::<Reply, String>("plain prose failure".into()));
    assert!(untyped_frame.get("refusal").is_none());

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn reply_and_owner_ask_decode_unknown_future_variants_and_fail_closed_on_malformed() {
    // 1. Known `Reply::Unknown` (SessionContext unknown) stays `Reply::Unknown`.
    let known_unknown = decode_response(r#"{"Ok":{"type":"unknown"}}"#)
        .unwrap()
        .unwrap();
    assert!(matches!(known_unknown, Reply::Unknown));

    // 2. Newer core emits a future `Reply` variant -> older client decodes `Reply::UnknownVariant`.
    let future_payload = json!({"type": "future_desktop_reply_v99", "id": "item-7", "flag": true});
    let future_line = serde_json::to_string(&json!({"Ok": future_payload})).unwrap();
    let decoded = decode_response(&future_line).unwrap().unwrap();
    match decoded {
        Reply::UnknownVariant(u) => {
            assert_eq!(u.kind, "future_desktop_reply_v99");
            assert_eq!(u.raw, future_payload);
        }
        other => panic!("expected Reply::UnknownVariant, got {other:?}"),
    }

    // 3. Malformed payload for a KNOWN `Reply` variant fails closed (never degrades to UnknownVariant).
    assert!(
        decode_response(r#"{"Ok":{"type":"session_model"}}"#).is_err(),
        "missing required field on known Reply::SessionModel must fail closed"
    );

    // 4. Newer core emits an unknown `OwnerAsk` -> decodes to `OwnerAsk::Unknown` with no approve action.
    let future_ask: OwnerAsk =
        serde_json::from_value(json!({"type": "future_ask_v99", "subject": "demo"})).unwrap();
    assert_eq!(future_ask, OwnerAsk::Unknown);
    assert!(!future_ask.yes_off_card());
}

#[test]
fn unix_socket_client_handles_newer_core_unknown_reply_and_older_core_legacy_refusals() {
    // New-core -> old-client fixture: peer writes a future unknown Reply variant over Unix socket.
    let (client_stream, mut server_stream) = UnixStream::pair().unwrap();
    let peer = std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(&server_stream).read_line(&mut line);
        let reply = json!({
            "Ok": { "type": "future_status_v99", "version": 99, "id": "s-1" }
        });
        let _ = writeln!(server_stream, "{reply}");
    });
    let response = crate::server::call_on_for_test(client_stream, "tok", Request::List);
    peer.join().unwrap();
    match response {
        Ok(Reply::UnknownVariant(u)) => {
            assert_eq!(u.kind, "future_status_v99");
            assert_eq!(u.raw["version"], 99);
        }
        other => panic!("expected Ok(Reply::UnknownVariant), got {other:?}"),
    }

    // Old-core -> new-client fixture: peer writes legacy unprefixed refusals and typed parser classifies them.
    for (wire, expected) in [
        (crate::server::NOT_SERVED, CoreRefusalCode::CoreStopping),
        (crate::server::EXIT_BUSY, CoreRefusalCode::CoreBusy),
        ("session not found", CoreRefusalCode::SessionNotFound),
    ] {
        let (client_stream, mut server_stream) = UnixStream::pair().unwrap();
        let wire_owned = wire.to_string();
        let peer = std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(&server_stream).read_line(&mut line);
            let reply = json!({ "Err": wire_owned });
            let _ = writeln!(server_stream, "{reply}");
        });
        let err = crate::server::call_on_for_test(client_stream, "tok", Request::List)
            .expect_err("expected refusal");
        peer.join().unwrap();
        assert_eq!(err, wire);
        assert_eq!(CoreRefusalCode::parse(&err), Some(expected));
    }
}
