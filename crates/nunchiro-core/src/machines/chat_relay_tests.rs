//! Tests for `machines/chat_relay.rs` and `machines/settings.rs` error mapping and remote reply decoding.
use super::*;

#[test]
fn map_remote_send_error_preserves_wrapped_malformed_guidance_and_scopes_unwrapped() {
    let wrapped_embedded = map_remote_send_error(
        "studio",
        true,
        false,
        false,
        "studio rejected envelope: malformed request".into(),
    );
    assert_eq!(
        RefusalCode::parse(&wrapped_embedded),
        Some(RefusalCode::UnsupportedVersion)
    );
    assert!(wrapped_embedded.contains("Update Nunchiro there"));

    let wrapped_prefixed = map_remote_send_error(
        "studio",
        true,
        false,
        false,
        "malformed_request: unknown op".into(),
    );
    assert_eq!(
        RefusalCode::parse(&wrapped_prefixed),
        Some(RefusalCode::UnsupportedVersion)
    );

    let unwrapped =
        map_remote_send_error("studio", false, false, false, "malformed request".into());
    assert_ne!(unwrapped, "malformed request");
    assert_eq!(nunchiro_wire::CoreRefusalCode::parse(&unwrapped), None);
    assert!(unwrapped.starts_with("machine studio: "));
}

#[test]
fn decode_remote_reply_distinguishes_newer_peer_unknown_reply_from_older_peer_error() {
    let newer = br#"{"Ok":{"type":"future_remote_reply_v99","count":3}}"#;
    match decode_remote_reply("studio", newer) {
        Ok(Reply::UnknownVariant(u)) => {
            assert_eq!(u.kind, "future_remote_reply_v99");
            assert_eq!(u.raw["count"], 3);
        }
        other => panic!("expected Ok(Reply::UnknownVariant), got {other:?}"),
    }

    let older = br#"{"Err":"unknown variant `machine_start`, expected one of `list`"}"#;
    match decode_remote_reply("studio", older) {
        Err(super::super::SendError::Remote(msg)) => {
            assert!(msg.contains("unknown variant `machine_start`"));
        }
        other => panic!("expected Err(SendError::Remote), got {other:?}"),
    }

    let malformed_known = br#"{"Ok":{"type":"session_model"}}"#;
    match decode_remote_reply("studio", malformed_known) {
        Err(super::super::SendError::Transport(msg)) => {
            assert!(msg.contains("invalid or oversized remote reply"));
        }
        other => panic!("expected Err(SendError::Transport), got {other:?}"),
    }
}

#[test]
fn map_settings_dispatch_error_keeps_exact_predicate_without_widening() {
    let by_op = super::super::settings::map_dispatch_error(
        "studio",
        "error reading machine_settings".into(),
    );
    assert_eq!(
        RefusalCode::parse(&by_op),
        Some(RefusalCode::UnsupportedVersion)
    );
    assert!(by_op.contains("does not support remote settings"));

    let by_unknown =
        super::super::settings::map_dispatch_error("studio", "unknown variant `foo`".into());
    assert!(by_unknown.contains("does not support remote settings"));

    let by_ver =
        super::super::settings::map_dispatch_error("studio", "protocol version mismatch".into());
    assert!(by_ver.contains("does not support remote settings"));

    // `malformed request` and `older nunchiro` fall through to `classify_remote_error`
    // rather than triggering the machine_settings-specific message.
    let malformed =
        super::super::settings::map_dispatch_error("studio", "malformed request".into());
    assert!(!malformed.contains("does not support remote settings"));
    assert!(malformed.contains("cannot enforce this request"));
}
