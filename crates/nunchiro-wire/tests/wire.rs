use nunchiro_wire::{
    AgentKind, CoreRefusalCode, DraftHome, HandsRefusalCode, Lifetime, LifetimePatch,
    OrchestrationSettings, Refusal, RefusalCode, StartSession, UnknownVariant, WireEnvelope,
    WireRefusalCode, WireReply, WireResponse, WorktreeLoss, WsRefusal, decode_tagged_reply,
    decode_wire_response,
    refusal::{
        classify_remote_error, classify_remote_start_error, is_definite_pre_side_effect_refusal,
        is_unknown_variant_error, is_unknown_variant_of, is_unsupported_version_error,
        ws_refusal_frame, ws_reply_frame,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

#[test]
fn round_trip_exact_prefix_for_all_refusal_codes() {
    for code in RefusalCode::ALL {
        let msg = code.format("something happened");
        assert_eq!(RefusalCode::parse(&msg), Some(code));
        // Idempotent formatting
        assert_eq!(code.format(&msg), msg);
    }
    // Prose containing the words without exact prefix does not parse
    assert_eq!(RefusalCode::parse("machine is offline"), None);
    assert_eq!(RefusalCode::parse("capacity_full"), None);
    assert_eq!(RefusalCode::parse("capacity_full:no-space"), None);
    assert_eq!(RefusalCode::parse("unknown_code: msg"), None);
}

#[test]
fn classify_maps_wire_and_transport_errors_to_typed_codes() {
    let v = classify_remote_error("mbp", "unknown variant `admit`, expected one of ...");
    assert_eq!(
        RefusalCode::parse(&v),
        Some(RefusalCode::UnsupportedVersion)
    );

    let o = classify_remote_error("mbp", "connection refused by mbp");
    assert_eq!(RefusalCode::parse(&o), Some(RefusalCode::Offline));
    // Post-send timeout stays untyped (uncertain)
    let t = classify_remote_error("mbp", "ssh transport timed out after 6s");
    assert_eq!(RefusalCode::parse(&t), None);

    let p = classify_remote_error("mbp", "remote project is not mapped for this caller");
    assert_eq!(RefusalCode::parse(&p), Some(RefusalCode::ProjectNotAllowed));

    let c = RefusalCode::CapacityFull.format("worker cap reached");
    assert_eq!(classify_remote_error("mbp", &c), c);

    let start_lost = classify_remote_start_error("mbp", "ssh transport timed out after 6s");
    assert_eq!(
        RefusalCode::parse(&start_lost),
        Some(RefusalCode::StartOutcomeUnknown)
    );
    assert!(!is_definite_pre_side_effect_refusal(&start_lost));
    assert!(is_definite_pre_side_effect_refusal(&c));
    assert!(is_definite_pre_side_effect_refusal(&o));
}

#[test]
fn wire_envelope_response_and_types_round_trip() {
    let env = WireEnvelope {
        token: "tok".into(),
        request: StartSession {
            kind: AgentKind::Claude,
            project: PathBuf::from("/tmp/proj"),
            worktree: false,
            label: "demo".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            account: None,
            permission_mode: None,
        },
    };
    let val = serde_json::to_value(&env).unwrap();
    assert_eq!(val["token"], "tok");
    assert_eq!(val["request"]["kind"], "claude");
    assert!(val["request"].get("account").is_none());

    let ok_resp: WireResponse<DraftHome> = Ok(DraftHome {
        words: "hello".into(),
        at: 42,
    });
    assert_eq!(
        serde_json::to_value(&ok_resp).unwrap(),
        json!({"Ok": {"words": "hello", "at": 42}})
    );

    let err_resp: WireResponse<DraftHome> = Err(RefusalCode::Offline.format("host down"));
    assert_eq!(
        serde_json::to_value(&err_resp).unwrap(),
        json!({"Err": "offline: host down"})
    );

    let patch: LifetimePatch = serde_json::from_value(json!({"lifetime": "end_with_app"})).unwrap();
    assert_eq!(patch.lifetime, Some(Lifetime::EndWithApp));
    assert!(OrchestrationSettings::default().enabled);

    let loss: WorktreeLoss = serde_json::from_value(json!({})).unwrap();
    assert_eq!(loss, WorktreeLoss::default());

    let unknown = UnknownVariant {
        kind: "future_reply".into(),
        raw: json!({"type": "future_reply", "v": 1}),
    };
    let decoded: UnknownVariant =
        serde_json::from_value(serde_json::to_value(&unknown).unwrap()).unwrap();
    assert_eq!(decoded, unknown);
}

#[test]
fn wire_envelope_debug_redacts_caller_token() {
    let secret = "nch_super_secret_caller_token_987654321";
    let env = WireEnvelope {
        token: secret.into(),
        request: "list",
    };
    let dbg = format!("{env:?}");
    assert!(
        !dbg.contains(secret),
        "WireEnvelope Debug output leaked token: {dbg}"
    );
    assert!(
        dbg.contains("<redacted>"),
        "WireEnvelope Debug output missing redaction marker: {dbg}"
    );
    assert!(
        dbg.contains("list"),
        "WireEnvelope Debug output should still include request payload: {dbg}"
    );
}

#[test]
fn core_refusal_codes_round_trip_prefixed_and_legacy_wire_wording() {
    for code in CoreRefusalCode::ALL {
        let formatted = code.format("detail text");
        assert_eq!(CoreRefusalCode::parse(&formatted), Some(code));
        assert_eq!(code.format(&formatted), formatted);
    }
    let legacy_pairs = [
        ("agent_blocked", CoreRefusalCode::AgentBlocked),
        (
            "core is stopping; request not served",
            CoreRefusalCode::CoreStopping,
        ),
        (
            "core is quitting; request not served",
            CoreRefusalCode::CoreQuitting,
        ),
        ("core is busy; not exiting", CoreRefusalCode::CoreBusy),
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
            "worktree operation in progress",
            CoreRefusalCode::WorktreeBusy,
        ),
        (
            "decision is redrawing after a resize; answer again",
            CoreRefusalCode::ScreenRedrawing,
        ),
        (
            "trust this folder in the Nunchiro window",
            CoreRefusalCode::TrustWindowOnly,
        ),
        (
            "a session can start sessions only on its own account",
            CoreRefusalCode::OwnAccountOnly,
        ),
        ("no teammate alice", CoreRefusalCode::NoTeammate),
        ("search canceled", CoreRefusalCode::SearchCanceled),
        (
            "unknown task operation",
            CoreRefusalCode::UnsupportedOperation,
        ),
        (
            "choose a registered project",
            CoreRefusalCode::ProjectNotRegistered,
        ),
    ];
    for (wire, expected) in legacy_pairs {
        assert_eq!(CoreRefusalCode::parse(wire), Some(expected), "{wire}");
    }
    assert_eq!(CoreRefusalCode::parse("plain prose: nothing here"), None);
    assert_eq!(CoreRefusalCode::parse("off: live PR status is off"), None);
}

#[test]
fn ws_reply_frame_emits_optional_refusal_sibling_and_preserves_legacy_err_string() {
    let ok_frame = ws_reply_frame(1, &Ok::<_, String>(json!({"type": "ack"})));
    assert_eq!(ok_frame["id"], 1);
    assert_eq!(ok_frame["response"]["Ok"]["type"], "ack");
    assert!(ok_frame.get("refusal").is_none());

    let coded_err: Result<(), String> = Err(RefusalCode::Offline.format("studio down"));
    let err_frame = ws_reply_frame(2, &coded_err);
    assert_eq!(err_frame["response"]["Err"], "offline: studio down");
    assert_eq!(err_frame["refusal"]["code"], "offline");
    assert_eq!(err_frame["refusal"]["params"], json!({}));

    let hands_err: Result<(), String> =
        Err(HandsRefusalCode::AppDenied.format("app is on hard denylist"));
    let hands_frame = ws_reply_frame(3, &hands_err);
    assert_eq!(
        hands_frame["response"]["Err"],
        "hands_app_denied: app is on hard denylist"
    );
    assert_eq!(hands_frame["refusal"]["code"], "hands_app_denied");

    let legacy_err: Result<(), String> = Err("too many requests in flight; try again".into());
    let legacy_frame = ws_reply_frame(4, &legacy_err);
    assert_eq!(
        legacy_frame["response"]["Err"],
        "too many requests in flight; try again"
    );
    assert_eq!(legacy_frame["refusal"]["code"], "too_many_requests");

    let plain_err: Result<(), String> = Err("untyped prose failure".into());
    let plain_frame = ws_reply_frame(5, &plain_err);
    assert_eq!(plain_frame["response"]["Err"], "untyped prose failure");
    assert!(plain_frame.get("refusal").is_none());

    let structured = Refusal::coded("offline", "studio down").with_param("machine", "studio");
    let structured_frame = ws_refusal_frame(6, &structured);
    assert_eq!(structured_frame["response"]["Err"], "offline: studio down");
    assert_eq!(structured_frame["refusal"]["code"], "offline");
    assert_eq!(structured_frame["refusal"]["params"]["machine"], "studio");
}

#[test]
fn wire_refusal_code_decodes_known_and_unknown_variants_and_rejects_malformed() {
    let known: WireRefusalCode = serde_json::from_value(json!("offline")).unwrap();
    assert_eq!(known, WireRefusalCode::Remote(RefusalCode::Offline));
    assert!(known.is_known());

    let hands: WireRefusalCode = serde_json::from_value(json!("hands_app_denied")).unwrap();
    assert_eq!(hands, WireRefusalCode::Hands(HandsRefusalCode::AppDenied));
    assert!(hands.is_known());

    let core: WireRefusalCode = serde_json::from_value(json!("too_many_requests")).unwrap();
    assert_eq!(
        core,
        WireRefusalCode::Core(CoreRefusalCode::TooManyRequests)
    );
    assert!(core.is_known());

    let future_str: WireRefusalCode = serde_json::from_value(json!("future_refusal_v99")).unwrap();
    assert!(!future_str.is_known());
    assert_eq!(future_str.as_str(), "future_refusal_v99");
    assert_eq!(
        serde_json::to_value(&future_str).unwrap(),
        json!("future_refusal_v99")
    );

    let future_obj: WsRefusal = serde_json::from_value(json!({
        "code": {"kind": "future_obj_code", "v": 2},
        "params": {"retry": false}
    }))
    .unwrap();
    assert!(!future_obj.code.is_known());
    assert_eq!(future_obj.code.as_str(), "future_obj_code");
    assert_eq!(future_obj.params.get("retry"), Some(&json!(false)));

    for bad in ["123", "true", "null", "[]"] {
        assert!(
            serde_json::from_str::<WireRefusalCode>(bad).is_err(),
            "WireRefusalCode must fail closed on `{bad}`"
        );
    }
    assert!(
        serde_json::from_str::<WireRefusalCode>(r#"{"kind":"a","kind":"b"}"#).is_err(),
        "WireRefusalCode must reject duplicate object keys"
    );
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum SampleTaggedReply {
    Ack,
    Data { label: String },
}

#[test]
fn decode_wire_response_handles_unknown_future_replies_and_fails_closed_on_malformed() {
    let known =
        decode_wire_response::<SampleTaggedReply>(r#"{"Ok":{"type":"data","label":"ready"}}"#)
            .unwrap();
    assert_eq!(
        known,
        Ok(WireReply::Known(SampleTaggedReply::Data {
            label: "ready".into()
        }))
    );

    let future_raw = json!({"type": "future_widget_v99", "id": "w1", "extra": true});
    let future_line = serde_json::to_string(&json!({"Ok": future_raw})).unwrap();
    let future = decode_wire_response::<SampleTaggedReply>(&future_line).unwrap();
    assert_eq!(
        future,
        Ok(WireReply::Unknown(UnknownVariant {
            kind: "future_widget_v99".into(),
            raw: future_raw,
        }))
    );

    let err_resp =
        decode_wire_response::<SampleTaggedReply>(r#"{"Err":"offline: studio unreachable"}"#)
            .unwrap();
    assert_eq!(err_resp, Err("offline: studio unreachable".into()));

    // Known variant with missing required field MUST fail closed (never degrade to Unknown).
    assert!(
        decode_wire_response::<SampleTaggedReply>(r#"{"Ok":{"type":"data"}}"#).is_err(),
        "malformed known reply must fail closed"
    );
    // Missing `type` tag or malformed envelope MUST fail closed.
    assert!(decode_tagged_reply::<SampleTaggedReply>(json!({"label": "no-tag"})).is_err());
    assert!(decode_wire_response::<SampleTaggedReply>(r#"{"Other":1}"#).is_err());
    assert!(decode_wire_response::<SampleTaggedReply>(r#"{"Err":{"code":"x"}}"#).is_err());

    assert!(is_unknown_variant_error(
        "unknown variant `exit_if_idle`, expected one of `list`"
    ));
    assert!(
        !is_unknown_variant_error("unsupported_version: remote studio runs an older Nunchiro"),
        "is_unknown_variant_error must match only `unknown variant`, not unrelated unsupported_version errors"
    );
    assert!(is_unknown_variant_of(
        "unknown variant `window_answer`, expected one of `answer`",
        "window_answer"
    ));
    assert!(!is_unknown_variant_of(
        "unknown variant `admit`, expected one of `start`",
        "window_answer"
    ));
    assert!(is_unsupported_version_error(
        "unsupported_version: peer is older"
    ));
    assert!(is_unsupported_version_error("version mismatch"));
    assert!(is_unsupported_version_error("peer runs an older Nunchiro"));
    assert!(
        !is_unsupported_version_error("malformed request"),
        "is_unsupported_version_error must not map malformed request to UpdateNeeded"
    );
    assert!(!is_unsupported_version_error("connection refused"));

    // WireRefusalCode::parse and CoreRefusalCode::parse must agree on kill-switch may_have_run.
    let kill_switch = "hands_handoff: may_have_run: kill-switch stopped Nunchiro Hands";
    assert_eq!(
        CoreRefusalCode::parse(kill_switch),
        Some(CoreRefusalCode::MayHaveRun)
    );
    assert_eq!(
        WireRefusalCode::parse(kill_switch),
        Some(WireRefusalCode::Core(CoreRefusalCode::MayHaveRun))
    );
    assert_eq!(
        WireRefusalCode::parse("hands_handoff: user took over"),
        Some(WireRefusalCode::Hands(HandsRefusalCode::Handoff))
    );
}
