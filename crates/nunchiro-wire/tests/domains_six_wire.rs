//! Differential flat-wire codec, unknown-variant wording, duplicate-tag, malformed-input,
//! and access-row tests for the four pure wire domain sub-enums:
//! `TokenReq`, `PermissionReq`, `ApprovalReq`, and `ChatReq`.
use nunchiro_vocab::{AgentKind, BrowserAccess, ClassifiedRequest, PermissionChoice};
use nunchiro_wire::{
    APPROVAL_ALL_OPS, Answer, ApprovalLevel, ApprovalReq, CHAT_ALL_OPS, ChatReq, DiffScope,
    PERMISSION_ALL_OPS, PermissionReq, TOKEN_ALL_OPS, TokenReq, TokenScope,
    is_unknown_variant_error, is_unknown_variant_of,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn token_corpus() -> Vec<TokenReq> {
    vec![
        TokenReq::TokenCreate {
            scope: TokenScope::Supervised,
            project: Some(PathBuf::from("/tmp/proj")),
            expires_in_ms: Some(60_000),
        },
        TokenReq::TokenList,
        TokenReq::TokenRevoke { id: "tok-1".into() },
    ]
}

fn permission_corpus() -> Vec<PermissionReq> {
    vec![
        PermissionReq::PermissionAnswers {
            project: PathBuf::from("/tmp/proj"),
            on: false,
        },
        PermissionReq::SetMode {
            id: "s1".into(),
            mode: "plan".into(),
        },
        PermissionReq::AgentPermissionGet,
        PermissionReq::AgentPermissionSet {
            agent: AgentKind::Acp,
            choice: PermissionChoice::Auto,
            acp_agent: Some("custom".into()),
        },
    ]
}

fn approval_corpus() -> Vec<ApprovalReq> {
    vec![
        ApprovalReq::Library {
            action: nunchiro_wire::staffing::LibraryReq::List { project: None },
        },
        ApprovalReq::ConfigPropose {
            proposal: nunchiro_wire::staffing::ConfigProposal::Style {
                value: nunchiro_wire::staffing::Style::OnePlan,
                why: "Stay on one plan".into(),
            },
        },
        ApprovalReq::QueueConnect,
        ApprovalReq::Answer {
            item: "d1".into(),
            answer: Answer::AllowOnce,
            confirmed: false,
        },
        ApprovalReq::WindowAnswer {
            item: "d2".into(),
            answer: Answer::ChooseWith {
                index: 2,
                text: "proceed".into(),
            },
            confirmed: true,
        },
        ApprovalReq::ApprovalStatus { name: "w1".into() },
        ApprovalReq::ApprovalGrant {
            name: "w1".into(),
            level: ApprovalLevel::Act,
            hash: "abc123".into(),
        },
        ApprovalReq::SetupStatus {
            path: PathBuf::from("/tmp/wt"),
        },
        ApprovalReq::SetupGrant {
            path: PathBuf::from("/tmp/wt"),
            hash: "def456".into(),
        },
        ApprovalReq::AgentCommandStatus {
            agent: AgentKind::Claude,
        },
        ApprovalReq::AgentCommandCheck {
            agent: AgentKind::Codex,
            path: "/usr/local/bin/codex".into(),
            args: vec!["--flag".into()],
            env: vec!["FOO".into()],
        },
        ApprovalReq::AgentCommandGrant {
            agent: AgentKind::Claude,
            hash: "hash-cmd".into(),
        },
        ApprovalReq::AgentCommandReset {
            agent: AgentKind::Codex,
            draft_only: true,
        },
        ApprovalReq::OutboxStage {
            tool: "gmail_send".into(),
            args: json!({"to": "a@example.com"}),
            source: Some("draft".into()),
        },
        ApprovalReq::OutboxSpend {
            tool: "gmail_send".into(),
            args_hash: "sha256-xyz".into(),
        },
    ]
}

fn chat_corpus() -> Vec<ChatReq> {
    vec![
        ChatReq::ChatPage {
            id: "s1".into(),
            before: Some(10),
            after: Some(2),
            generation: None,
        },
        ChatReq::HandoffPreview {
            id: "s1".into(),
            through: Some("m5".into()),
            last_five: true,
        },
        ChatReq::HandoffSend {
            from: "s1".into(),
            to: AgentKind::Codex,
            text: "continue".into(),
            acp_agent: None,
            model: None,
            effort: None,
        },
        ChatReq::Subagents {
            id: "s1".into(),
            open: Some("kid-1".into()),
        },
        ChatReq::SessionContext {
            id: "s1".into(),
            refresh: false,
        },
        ChatReq::SteerNow {
            id: "s1".into(),
            text: "pivot".into(),
            seen: vec!["item-1".into()],
        },
        ChatReq::CancelSend {
            id: "s1".into(),
            send: "send-1".into(),
        },
        ChatReq::SendText {
            id: "s1".into(),
            text: "hello".into(),
            seen: vec![],
            composer: true,
            unheard: true,
        },
        ChatReq::SendKeys {
            id: "s1".into(),
            keys: vec!["Enter".into()],
            seen: vec!["item-2".into()],
            composer: false,
        },
        ChatReq::DiffList {
            session: "s1".into(),
            scope: DiffScope::Branch,
            git: true,
            fresh: true,
        },
        ChatReq::DiffFile {
            session: "s1".into(),
            path: "src/lib.rs".into(),
            scope: DiffScope::Session,
        },
        ChatReq::ImagePut {
            session: "s1".into(),
            upload: "u1".into(),
            offset: 0,
            chunk_b64: "AAAA".into(),
            last: true,
            sha256: "0000".into(),
        },
        ChatReq::Typing { id: "s1".into() },
        ChatReq::SendNow {
            id: "s1".into(),
            send: "send-1".into(),
        },
        ChatReq::SendLater {
            id: "s1".into(),
            send: "send-1".into(),
        },
        ChatReq::SendAttach {
            id: "s1".into(),
            send: "send-1".into(),
        },
        ChatReq::SendDetach {
            id: "s1".into(),
            send: "send-1".into(),
        },
        ChatReq::DraftTaken {
            id: "s1".into(),
            at: 42,
        },
        ChatReq::DraftPutBack {
            id: "s1".into(),
            words: "draft".into(),
        },
        ChatReq::TakeBack { id: "s1".into() },
        ChatReq::Direct {
            id: "s1".into(),
            on: true,
        },
    ]
}

#[test]
fn all_four_wire_domains_round_trip_every_variant_exhaustively() {
    let mut seen_tok = BTreeSet::new();
    for req in token_corpus() {
        let val = serde_json::to_value(&req).unwrap();
        assert_eq!(val["op"], req.op_name());
        let back: TokenReq = serde_json::from_value(val).unwrap();
        assert_eq!(back, req);
        assert!(seen_tok.insert(req.op_name()));
    }
    assert_eq!(seen_tok.len(), TOKEN_ALL_OPS.len());

    let mut seen_perm = BTreeSet::new();
    for req in permission_corpus() {
        let val = serde_json::to_value(&req).unwrap();
        assert_eq!(val["op"], req.op_name());
        let back: PermissionReq = serde_json::from_value(val).unwrap();
        assert_eq!(back, req);
        assert!(seen_perm.insert(req.op_name()));
    }
    assert_eq!(seen_perm.len(), PERMISSION_ALL_OPS.len());

    let mut seen_app = BTreeSet::new();
    for req in approval_corpus() {
        let val = serde_json::to_value(&req).unwrap();
        assert_eq!(val["op"], req.op_name());
        let back: ApprovalReq = serde_json::from_value(val).unwrap();
        assert_eq!(back, req);
        assert!(seen_app.insert(req.op_name()));
    }
    assert_eq!(
        serde_json::to_value(nunchiro_wire::staffing::LibraryReq::ForgetPace).unwrap(),
        json!({"do": "forget_pace"})
    );
    assert_eq!(
        serde_json::from_value::<nunchiro_wire::staffing::LibraryReq>(json!({"do": "forget_pace"}))
            .unwrap(),
        nunchiro_wire::staffing::LibraryReq::ForgetPace
    );
    for (req, expected_json) in [
        (
            nunchiro_wire::staffing::LibraryReq::ModelIntel,
            json!({"do": "model_intel"}),
        ),
        (
            nunchiro_wire::staffing::LibraryReq::ModelScout {
                model: "acme/model-x".into(),
                refresh: true,
            },
            json!({"do": "model_scout", "model": "acme/model-x", "refresh": true}),
        ),
        (
            nunchiro_wire::staffing::LibraryReq::ModelIgnore {
                model: "acme/model-x".into(),
            },
            json!({"do": "model_ignore", "model": "acme/model-x"}),
        ),
        (
            nunchiro_wire::staffing::LibraryReq::ModelOutcome {
                model: "acme/model-x".into(),
                cohort: "writing".into(),
                level: "standard".into(),
                outcome: "kept_after_edits".into(),
                kept_pct: Some(85),
            },
            json!({"do": "model_outcome", "model": "acme/model-x", "cohort": "writing", "level": "standard", "outcome": "kept_after_edits", "kept_pct": 85}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&req).unwrap(), expected_json);
        assert_eq!(
            serde_json::from_value::<nunchiro_wire::staffing::LibraryReq>(expected_json).unwrap(),
            req
        );
    }
    let adopt = nunchiro_wire::staffing::ConfigProposal::ModelAdopt {
        role: "Builder".into(),
        harness: "openrouter".into(),
        model: "acme/model-x".into(),
        why: "Adopt improved model".into(),
    };
    let adopt_json = json!({
        "key": "roles.model",
        "role": "Builder",
        "harness": "openrouter",
        "model": "acme/model-x",
        "why": "Adopt improved model"
    });
    assert_eq!(serde_json::to_value(&adopt).unwrap(), adopt_json);
    assert_eq!(
        serde_json::from_value::<nunchiro_wire::staffing::ConfigProposal>(adopt_json).unwrap(),
        adopt
    );
    assert_eq!(
        serde_json::from_value::<nunchiro_wire::staffing::Style>(json!("save")).unwrap(),
        nunchiro_wire::staffing::Style::Save
    );
    assert_eq!(nunchiro_wire::staffing::Style::Save.word(), "save");
    assert_eq!(seen_app.len(), APPROVAL_ALL_OPS.len());

    let mut seen_chat = BTreeSet::new();
    for req in chat_corpus() {
        let val = serde_json::to_value(&req).unwrap();
        assert_eq!(val["op"], req.op_name());
        let back: ChatReq = serde_json::from_value(val).unwrap();
        assert_eq!(back, req);
        assert!(seen_chat.insert(req.op_name()));
    }
    assert_eq!(seen_chat.len(), CHAT_ALL_OPS.len());
}

#[test]
fn wire_domains_preserve_exact_unknown_variant_and_reject_duplicate_and_malformed() {
    let err_tok = serde_json::from_str::<TokenReq>(r#"{"op":"future_tok"}"#)
        .unwrap_err()
        .to_string();
    assert!(is_unknown_variant_error(&err_tok), "{err_tok}");
    assert!(is_unknown_variant_of(&err_tok, "future_tok"), "{err_tok}");

    let err_perm = serde_json::from_str::<PermissionReq>(r#"{"op":"future_perm"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        is_unknown_variant_of(&err_perm, "future_perm"),
        "{err_perm}"
    );

    let err_app = serde_json::from_str::<ApprovalReq>(r#"{"op":"future_app"}"#)
        .unwrap_err()
        .to_string();
    assert!(is_unknown_variant_of(&err_app, "future_app"), "{err_app}");

    let err_chat = serde_json::from_str::<ChatReq>(r#"{"op":"future_chat"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        is_unknown_variant_of(&err_chat, "future_chat"),
        "{err_chat}"
    );

    // Duplicate `op` tag must fail closed on every sub-enum.
    assert!(serde_json::from_str::<TokenReq>(r#"{"op":"token_list","op":"token_list"}"#).is_err());
    assert!(
        serde_json::from_str::<PermissionReq>(
            r#"{"op":"agent_permission_get","op":"agent_permission_get"}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<ApprovalReq>(r#"{"op":"queue_connect","op":"queue_connect"}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<ChatReq>(r#"{"op":"typing","id":"s1","op":"typing"}"#).is_err());

    // Malformed known ops (missing required fields, wrong types, null for non-Option bool).
    assert!(serde_json::from_str::<TokenReq>(r#"{"op":"token_revoke"}"#).is_err());
    assert!(serde_json::from_str::<PermissionReq>(r#"{"op":"set_mode","id":"s1"}"#).is_err());
    assert!(
        serde_json::from_str::<ApprovalReq>(
            r#"{"op":"answer","item":"d1","answer":{"type":"allow_once"},"confirmed":null}"#
        )
        .is_err()
    );
    assert!(
        serde_json::from_str::<ChatReq>(
            r#"{"op":"send_text","id":"s1","text":"hi","composer":"yes"}"#
        )
        .is_err()
    );

    // Missing optional defaults decode cleanly.
    let parsed: ChatReq = serde_json::from_str(r#"{"op":"diff_list","session":"s1"}"#).unwrap();
    assert_eq!(
        parsed,
        ChatReq::DiffList {
            session: "s1".into(),
            scope: DiffScope::Session,
            git: false,
            fresh: false,
        }
    );
    let parsed_tok: TokenReq =
        serde_json::from_str(r#"{"op":"token_create","scope":"read"}"#).unwrap();
    assert_eq!(
        parsed_tok,
        TokenReq::TokenCreate {
            scope: TokenScope::Read,
            project: None,
            expires_in_ms: None,
        }
    );
}

#[test]
fn wire_domain_access_rows_keep_reserved_browser_scopes_unused() {
    let check_not_reserved = |row: nunchiro_vocab::AccessRow| {
        assert_ne!(row.paired_browser, BrowserAccess::Outbox);
        assert_ne!(row.paired_browser, BrowserAccess::Ask);
    };
    for req in token_corpus() {
        check_not_reserved(ClassifiedRequest::access(&req));
    }
    for req in permission_corpus() {
        check_not_reserved(ClassifiedRequest::access(&req));
    }
    for req in approval_corpus() {
        check_not_reserved(ClassifiedRequest::access(&req));
    }
    for req in chat_corpus() {
        check_not_reserved(ClassifiedRequest::access(&req));
    }

    // Dynamic SendText browser rule: lone Esc stays Reply; Shift+Tab Esc sequence is Deny.
    let lone_esc = ChatReq::SendText {
        id: "s1".into(),
        text: "\x1b".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    };
    let shift_tab = ChatReq::SendText {
        id: "s1".into(),
        text: "\x1b[Z".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    };
    assert_eq!(lone_esc.access().paired_browser, BrowserAccess::Reply);
    assert_eq!(shift_tab.access().paired_browser, BrowserAccess::Deny);

    // Dynamic SessionContext refresh rule: refresh=false is Watch/ReadOnly, refresh=true is Deny/LocalOnly.
    let ctx_read = ChatReq::SessionContext {
        id: "s1".into(),
        refresh: false,
    };
    let ctx_refresh = ChatReq::SessionContext {
        id: "s1".into(),
        refresh: true,
    };
    assert_eq!(ctx_read.access().paired_browser, BrowserAccess::Watch);
    assert_eq!(ctx_refresh.access().paired_browser, BrowserAccess::Deny);
}

#[cfg(feature = "schema")]
#[test]
fn wire_domain_schemas_cover_all_ops_once() {
    fn check_ops<T: schemars::JsonSchema>(expected: &[&str]) {
        let schema = schemars::schema_for!(T);
        let val: Value = serde_json::to_value(schema).unwrap();
        let ops: Vec<&str> = val["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["properties"]["op"]["const"].as_str().unwrap())
            .collect();
        assert_eq!(ops, expected);
    }
    check_ops::<TokenReq>(TOKEN_ALL_OPS);
    check_ops::<PermissionReq>(PERMISSION_ALL_OPS);
    check_ops::<ApprovalReq>(APPROVAL_ALL_OPS);
    check_ops::<ChatReq>(CHAT_ALL_OPS);
}

#[test]
fn minimal_payload_deserialization_omitting_optional_and_default_fields() {
    assert_eq!(
        serde_json::from_str::<TokenReq>(r#"{"op":"token_create","scope":"read"}"#).unwrap(),
        TokenReq::TokenCreate {
            scope: TokenScope::Read,
            project: None,
            expires_in_ms: None,
        }
    );
    assert_eq!(
        serde_json::from_str::<PermissionReq>(
            r#"{"op":"agent_permission_set","agent":"claude","choice":"ask"}"#
        )
        .unwrap(),
        PermissionReq::AgentPermissionSet {
            agent: AgentKind::Claude,
            choice: PermissionChoice::Ask,
            acp_agent: None,
        }
    );
    assert_eq!(
        serde_json::from_str::<ApprovalReq>(
            r#"{"op":"answer","item":"d1","answer":{"type":"allow_once"}}"#
        )
        .unwrap(),
        ApprovalReq::Answer {
            item: "d1".into(),
            answer: Answer::AllowOnce,
            confirmed: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ApprovalReq>(
            r#"{"op":"window_answer","item":"d1","answer":{"type":"deny"}}"#
        )
        .unwrap(),
        ApprovalReq::WindowAnswer {
            item: "d1".into(),
            answer: Answer::Deny,
            confirmed: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ApprovalReq>(
            r#"{"op":"agent_command_check","agent":"codex","path":"/bin/codex"}"#
        )
        .unwrap(),
        ApprovalReq::AgentCommandCheck {
            agent: AgentKind::Codex,
            path: "/bin/codex".into(),
            args: vec![],
            env: vec![],
        }
    );
    assert_eq!(
        serde_json::from_str::<ApprovalReq>(r#"{"op":"agent_command_reset","agent":"claude"}"#)
            .unwrap(),
        ApprovalReq::AgentCommandReset {
            agent: AgentKind::Claude,
            draft_only: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ApprovalReq>(
            r#"{"op":"outbox_stage","tool":"gmail_send","args":{}}"#
        )
        .unwrap(),
        ApprovalReq::OutboxStage {
            tool: "gmail_send".into(),
            args: json!({}),
            source: None,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"chat_page","id":"s1"}"#).unwrap(),
        ChatReq::ChatPage {
            id: "s1".into(),
            before: None,
            after: None,
            generation: None,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"handoff_preview","id":"s1"}"#).unwrap(),
        ChatReq::HandoffPreview {
            id: "s1".into(),
            through: None,
            last_five: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(
            r#"{"op":"handoff_send","from":"s1","to":"codex","text":"hi"}"#
        )
        .unwrap(),
        ChatReq::HandoffSend {
            from: "s1".into(),
            to: AgentKind::Codex,
            text: "hi".into(),
            acp_agent: None,
            model: None,
            effort: None,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"subagents","id":"s1"}"#).unwrap(),
        ChatReq::Subagents {
            id: "s1".into(),
            open: None,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"session_context","id":"s1"}"#).unwrap(),
        ChatReq::SessionContext {
            id: "s1".into(),
            refresh: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"steer_now","id":"s1","text":"go"}"#).unwrap(),
        ChatReq::SteerNow {
            id: "s1".into(),
            text: "go".into(),
            seen: vec![],
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"send_text","id":"s1","text":"hi"}"#).unwrap(),
        ChatReq::SendText {
            id: "s1".into(),
            text: "hi".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"send_keys","id":"s1","keys":["Enter"]}"#)
            .unwrap(),
        ChatReq::SendKeys {
            id: "s1".into(),
            keys: vec!["Enter".into()],
            seen: vec![],
            composer: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"diff_list","session":"s1"}"#).unwrap(),
        ChatReq::DiffList {
            session: "s1".into(),
            scope: DiffScope::Session,
            git: false,
            fresh: false,
        }
    );
    assert_eq!(
        serde_json::from_str::<ChatReq>(r#"{"op":"diff_file","session":"s1","path":"a.rs"}"#)
            .unwrap(),
        ChatReq::DiffFile {
            session: "s1".into(),
            path: "a.rs".into(),
            scope: DiffScope::Session,
        }
    );
}

#[test]
fn from_value_enforces_max_json_depth_on_2mib_stack() {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut nested = json!(1);
            for _ in 0..140 {
                let mut map = serde_json::Map::new();
                map.insert("a".into(), nested);
                nested = Value::Object(map);
            }
            let payload = json!({
                "op": "outbox_stage",
                "tool": "gmail_send",
                "args": nested,
            });
            let err = serde_json::from_value::<ApprovalReq>(payload)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("recursion limit exceeded"),
                "expected recursion limit error, got: {err}"
            );
        })
        .expect("spawn 2 MiB test thread");
    handle
        .join()
        .expect("2 MiB thread completed without stack overflow");
}

/// OD28-01i: a hand-off's model and effort round-trip; an old client's request without them reads as before and a new
/// one without them writes no key.
#[test]
fn handoff_send_model_and_effort_round_trip() {
    let old = r#"{"op":"handoff_send","from":"s1","to":"claude","text":"hi"}"#;
    let read: ChatReq = serde_json::from_str(old).unwrap();
    assert!(matches!(
        &read,
        ChatReq::HandoffSend {
            model: None,
            effort: None,
            ..
        }
    ));
    assert_eq!(
        serde_json::to_value(&read).unwrap(),
        serde_json::from_str::<Value>(old).unwrap(),
        "no model or effort key is written"
    );
    let picked = json!({"op":"handoff_send","from":"s1","to":"codex","text":"hi","model":"gpt-5.5","effort":"high"});
    let read: ChatReq = serde_json::from_value(picked.clone()).unwrap();
    assert_eq!(
        read,
        ChatReq::HandoffSend {
            from: "s1".into(),
            to: AgentKind::Codex,
            text: "hi".into(),
            acp_agent: None,
            model: Some("gpt-5.5".into()),
            effort: Some("high".into()),
        }
    );
    assert_eq!(serde_json::to_value(&read).unwrap(), picked);
    assert!(
        serde_json::from_value::<ChatReq>(
            json!({"op":"handoff_send","from":"s1","to":"codex","text":"hi","model":5})
        )
        .is_err()
    );
}
