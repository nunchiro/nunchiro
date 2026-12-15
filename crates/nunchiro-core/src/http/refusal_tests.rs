//! Mixed-client compatibility, WebSocket refusal sibling, and unknown-variant tests for
//! `nunchiro-core` transports and `Reply`/`OwnerAsk` decoding (ADR 0004).
use super::*;
use crate::api::{CoreRefusalCode, Reply, Request, Response, WireRefusalCode, decode_response};
use crate::queue::{Decision, Kind, OwnerAsk};
use crate::sessions::Sessions;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::ops::Deref;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// RAII scratch home guard so test temp directories are cleaned up even on panic.
struct TempHome(PathBuf);

impl TempHome {
    fn new(tag: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!(
                "http-refusal-{tag}-{}",
                crate::store::new_id().unwrap()
            ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Deref for TempHome {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn ws_reply_frames_emit_structured_refusal_sibling_and_preserve_legacy_err() {
    let home = TempHome::new("ws-sibling");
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

    // 3. Raw Value responses (remote_tab relay path) emit remote refusal siblings,
    //    but NEVER stamp local `malformed_request` from an untrusted remote peer.
    let relayed_err = json!({ "Err": "offline: remote studio unreachable" });
    let relayed_frame = reply_value_frame(14, &relayed_err);
    assert_eq!(
        relayed_frame["response"]["Err"],
        "offline: remote studio unreachable"
    );
    assert_eq!(relayed_frame["refusal"]["code"], "offline");

    let remote_malformed = json!({ "Err": "malformed request" });
    let remote_malformed_frame = reply_value_frame(17, &remote_malformed);
    assert!(
        remote_malformed_frame.get("refusal").is_none(),
        "remote peer malformed request must never be stamped with local malformed_request code: {remote_malformed_frame}"
    );
    let remote_malformed_prefixed = json!({ "Err": "malformed_request: peer error" });
    assert!(
        reply_value_frame(18, &remote_malformed_prefixed)
            .get("refusal")
            .is_none()
    );

    // 4. Ok responses and untyped prose refusals omit the `refusal` sibling.
    let ok_frame = reply_frame(15, &Ok::<Reply, String>(Reply::Ack));
    assert!(ok_frame.get("refusal").is_none());
    let untyped_frame = reply_frame(16, &Err::<Reply, String>("plain prose failure".into()));
    assert!(untyped_frame.get("refusal").is_none());
}

#[test]
fn reply_and_owner_ask_decode_unknown_future_variants_and_fail_closed_on_malformed() {
    // 1. Known `Reply::Unknown` (SessionContext unknown) stays `Reply::Unknown`.
    let known_unknown = decode_response(r#"{"Ok":{"type":"unknown"}}"#)
        .unwrap()
        .unwrap();
    assert!(matches!(known_unknown, Reply::Unknown));

    // 2. Newer core emits a future `Reply` variant -> older client decodes `Reply::UnknownVariant`
    //    and serializing it back via serde_json round-trips `raw` without panicking or failing.
    let future_payload = json!({"type": "future_desktop_reply_v99", "id": "item-7", "flag": true});
    let future_line = serde_json::to_string(&json!({"Ok": future_payload})).unwrap();
    let decoded = decode_response(&future_line).unwrap().unwrap();
    match &decoded {
        Reply::UnknownVariant(u) => {
            assert_eq!(u.kind, "future_desktop_reply_v99");
            assert_eq!(u.raw, future_payload);
        }
        other => panic!("expected Reply::UnknownVariant, got {other:?}"),
    }
    let reserialized_val = serde_json::to_value(&decoded).expect("UnknownVariant must serialize");
    assert_eq!(reserialized_val, future_payload);
    let reserialized_str = serde_json::to_string(&decoded).expect("UnknownVariant must to_string");
    assert_eq!(
        serde_json::from_str::<Value>(&reserialized_str).unwrap(),
        future_payload
    );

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

    // 5. Newer core emits an unknown `queue::Kind` -> decodes to `Kind::Unknown` with zero actions.
    let future_kind: Kind = serde_json::from_value(json!("future_kind_v99")).unwrap();
    assert_eq!(future_kind, Kind::Unknown);
    let future_decision = Decision {
        id: "dec-future".into(),
        session_id: "s-1".into(),
        kind: future_kind,
        scope: "main".into(),
        text: "future prompt".into(),
        choices: vec![],
        sources: Default::default(),
        observed_at: 0,
        actionable: true,
        reconciled: true,
        hook_event_id: None,
        screen_text: None,
        owner: None,
        risky: true,
        deny_note: false,
        allow_always: None,
        allow_scope: None,
        terminal_only: false,
        tool: None,
        after_reading: None,
        outward: None,
    };
    let view = crate::queue::view::view(&future_decision, &crate::queue::view::Device::MAC);
    assert!(
        view.actions.is_empty(),
        "unknown queue::Kind must offer zero actions: {view:?}"
    );
}

#[test]
fn core_refusal_constants_and_adversarial_prefix_forgery_guards() {
    // Core constant parity: every canonical core refusal constant maps to its exact CoreRefusalCode.
    let profile_revoked = format!("{} revoked test", crate::browser::PROFILE_REVOKED_PREFIX);
    for (wire, expected) in [
        (
            crate::sessions::worktrees::WORKTREE_BUSY,
            CoreRefusalCode::WorktreeBusy,
        ),
        (
            crate::sessions::answer::SCREEN_REDRAWING,
            CoreRefusalCode::ScreenRedrawing,
        ),
        (
            crate::hands::broker::MAY_HAVE_RUN,
            CoreRefusalCode::MayHaveRun,
        ),
        (
            crate::hands::broker::KILL_SWITCH_MAY_HAVE_RUN,
            CoreRefusalCode::MayHaveRun,
        ),
        (
            crate::server::TRUST_WINDOW_ONLY,
            CoreRefusalCode::TrustWindowOnly,
        ),
        (profile_revoked.as_str(), CoreRefusalCode::ProfileRevoked),
        (crate::server::EXIT_BUSY, CoreRefusalCode::CoreBusy),
        (crate::server::NOT_SERVED, CoreRefusalCode::CoreStopping),
        (
            crate::server::NOT_SERVED_QUIT,
            CoreRefusalCode::CoreQuitting,
        ),
        ("agent_blocked", CoreRefusalCode::AgentBlocked),
        (
            "agent_blocked: answer waiting decision first",
            CoreRefusalCode::AgentBlocked,
        ),
        (
            "too many requests in flight; try again",
            CoreRefusalCode::TooManyRequests,
        ),
        ("malformed request", CoreRefusalCode::MalformedRequest),
        ("session not found", CoreRefusalCode::SessionNotFound),
        (
            "screen not current, try again",
            CoreRefusalCode::ScreenNotCurrent,
        ),
        (
            "a session can start sessions only on its own account",
            CoreRefusalCode::OwnAccountOnly,
        ),
        ("search canceled", CoreRefusalCode::SearchCanceled),
        ("no teammate builder", CoreRefusalCode::NoTeammate),
    ] {
        assert_eq!(
            CoreRefusalCode::parse(wire),
            Some(expected),
            "CoreRefusalCode::parse mismatch for {wire:?}"
        );
        assert_eq!(
            WireRefusalCode::parse(wire),
            Some(WireRefusalCode::Core(expected)),
            "WireRefusalCode::parse mismatch for {wire:?}"
        );
    }

    // Adversarial plugin-name forgery: plugin named "too_many_requests:" or "no teammate evil"
    // must NOT forge a refusal code on owner start-stopped messages.
    let forged_plugin = crate::plugins::format_owner_stop("too_many_requests:", "quiet hours");
    assert_eq!(WireRefusalCode::parse(&forged_plugin), None);
    assert!(forged_plugin.contains(crate::plugins::STOPPED_START));
    let forged_teammate = crate::plugins::format_owner_stop("no teammate evil", "blocked");
    assert_eq!(WireRefusalCode::parse(&forged_teammate), None);
    let normal_plugin = crate::plugins::format_owner_stop("Guard", "Quiet hours until 07:00.");
    assert_eq!(
        normal_plugin,
        "Guard stopped this start: Quiet hours until 07:00."
    );

    // Adversarial command/flag-word forgery in send_command must NOT forge a refusal code.
    let forged_cmd_err = crate::send_command::call("agent_blocked", None, &[])
        .expect_err("non-executable word must fail");
    assert_eq!(
        WireRefusalCode::parse(&forged_cmd_err),
        None,
        "command word must not forge refusal code: {forged_cmd_err}"
    );
    let forged_flag_err = crate::send_command::call("/bin/echo -agent_blocked", None, &[])
        .expect_err("short flag with attached value must fail");
    assert_eq!(
        WireRefusalCode::parse(&forged_flag_err),
        None,
        "flag word must not forge refusal code: {forged_flag_err}"
    );
    let forged_list_err = crate::send_command::call("/bin/echo --to=a,b", None, &[])
        .expect_err("flag list must fail");
    assert_eq!(WireRefusalCode::parse(&forged_list_err), None);

    // Adversarial worktree-path forgery must NOT forge a refusal code.
    for path in [
        "too_many_requests: /../../escape",
        "offline: /../escape",
        "~/../escape",
        "/tmp/../escape",
        "no teammate/../../escape",
    ] {
        let err = crate::sessions::worktrees::check_worktrees_dir(Path::new(path))
            .expect_err("invalid worktree path must fail");
        assert_eq!(
            WireRefusalCode::parse(&err),
            None,
            "worktree path {path:?} must not forge refusal code: {err}"
        );
    }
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
    let response = crate::server::call_on_for_test(
        client_stream,
        "tok",
        Request::Session(crate::api::SessionReq::List),
    );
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
        let err = crate::server::call_on_for_test(
            client_stream,
            "tok",
            Request::Session(crate::api::SessionReq::List),
        )
        .expect_err("expected refusal");
        peer.join().unwrap();
        assert_eq!(err, wire);
        assert_eq!(CoreRefusalCode::parse(&err), Some(expected));
    }
}
