use nunchiro_wire::{
    AgentKind, DraftHome, Lifetime, LifetimePatch, OrchestrationSettings, RefusalCode,
    StartSession, UnknownVariant, WireEnvelope, WireResponse, WorktreeLoss,
    refusal::{
        classify_remote_error, classify_remote_start_error, is_definite_pre_side_effect_refusal,
    },
};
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
