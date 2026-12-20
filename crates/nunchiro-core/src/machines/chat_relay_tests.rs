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

fn sample_start_request() -> Request {
    Request::Session(crate::api::SessionReq::Start {
        session: crate::api::StartSession {
            kind: crate::api::AgentKind::Claude,
            project: std::path::PathBuf::from("/tmp/proj"),
            label: "worker".into(),
            args: vec![],
            worktree: false,
            resume: None,
            model: None,
            effort: None,
            account: None,
            permission_mode: None,
        },
        folder: None,
        env: Default::default(),
        receipt: None,
    })
}

#[test]
fn decode_remote_reply_distinguishes_newer_peer_unknown_reply_from_older_peer_error() {
    let newer = br#"{"Ok":{"type":"future_remote_reply_v99","count":3}}"#;
    match decode_remote_reply(
        "studio",
        &Request::Session(crate::api::SessionReq::List),
        newer,
    ) {
        Ok(Reply::UnknownVariant(u)) => {
            assert_eq!(u.kind, "future_remote_reply_v99");
            assert_eq!(u.raw["count"], 3);
        }
        other => panic!("expected Ok(Reply::UnknownVariant), got {other:?}"),
    }

    let older = br#"{"Err":"unknown variant `machine_start`, expected one of `list`"}"#;
    match decode_remote_reply(
        "studio",
        &Request::Session(crate::api::SessionReq::List),
        older,
    ) {
        Err(super::super::SendError::Remote(msg)) => {
            assert!(msg.contains("unknown variant `machine_start`"));
        }
        other => panic!("expected Err(SendError::Remote), got {other:?}"),
    }

    let malformed_known = br#"{"Ok":{"type":"session_model"}}"#;
    match decode_remote_reply(
        "studio",
        &Request::Session(crate::api::SessionReq::List),
        malformed_known,
    ) {
        Err(super::super::SendError::Transport(msg)) => {
            assert!(msg.contains("invalid or oversized remote reply"));
        }
        other => panic!("expected Err(SendError::Transport), got {other:?}"),
    }
}

#[test]
fn remote_mutating_start_unknown_ok_reply_maps_to_start_outcome_unknown() {
    let newer_start = br#"{"Ok":{"type":"started_v2","session_id":"s-99"}}"#;
    let adversarial = br#"{"Ok":{"type":"ssh: connect to host"}}"#;
    let start_requests = [
        ("start", sample_start_request(), false),
        (
            "start_anyway",
            Request::Session(crate::api::SessionReq::StartAnyway {
                start: Box::new(sample_start_request()),
            }),
            false,
        ),
        (
            "machine_start",
            Request::Machine(crate::api::MachineReq::MachineStart {
                access: super::super::MachineAccess::Auto,
                start: Box::new(sample_start_request()),
            }),
            true,
        ),
        (
            "admit",
            Request::Machine(crate::api::MachineReq::Admit {
                cap: Some(4),
                start: Box::new(sample_start_request()),
            }),
            true,
        ),
        (
            "forwarded_start",
            Request::Machine(crate::api::MachineReq::Forwarded {
                caller: super::super::Caller {
                    id: "lead-1".into(),
                    project: std::path::PathBuf::from("/tmp/proj"),
                    permission_answers: false,
                    after_reading: None,
                    access: None,
                },
                request: Box::new(sample_start_request()),
            }),
            false,
        ),
    ];

    for (name, req, wrapped) in &start_requests {
        for payload in [newer_start.as_slice(), adversarial.as_slice()] {
            let err = match decode_remote_reply("studio", req, payload) {
                Err(super::super::SendError::Transport(msg)) => msg,
                other => panic!("{name}: expected Transport(start_outcome_unknown), got {other:?}"),
            };
            assert_eq!(
                RefusalCode::parse(&err),
                Some(RefusalCode::StartOutcomeUnknown),
                "{name}: {err}"
            );
            assert!(
                !crate::api::refusal::is_definite_pre_side_effect_refusal(&err),
                "{name}: start_outcome_unknown must never be treated as pre-side-effect retryable"
            );
            let mapped = map_remote_send_error("studio", *wrapped, false, true, err.clone());
            assert_eq!(
                mapped, err,
                "{name}: map_remote_send_error must preserve start_outcome_unknown"
            );
        }
    }

    // `finish_dispatch` also refuses `Ok(Reply::UnknownVariant(_))` for mutating starts so it
    // never silently returns `Ok` without recording started state.
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-remote-start-unknown-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(dir.as_path()).unwrap());
    let unknown_reply = Reply::UnknownVariant(nunchiro_wire::UnknownVariant {
        kind: "started_v2".into(),
        raw: serde_json::json!({"type": "started_v2"}),
    });
    let err = super::super::finish_dispatch(
        &registry,
        None,
        None,
        "studio",
        &sample_start_request(),
        None,
        Ok(unknown_reply),
        true,
    )
    .expect_err("finish_dispatch must reject UnknownVariant for mutating Start");
    assert_eq!(
        RefusalCode::parse(&err),
        Some(RefusalCode::StartOutcomeUnknown)
    );
    let _ = std::fs::remove_dir_all(&dir);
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
