//! Differential wire corpus, nested-envelope, three-state patch, unknown-variant wording, and
//! access-table parity tests for the six migrated `Request` sub-enums (`Machine`, `Token`,
//! `Permission`, `Approval`, `Session`, `Chat`).
use super::*;
use crate::access::{BrowserAccess, access_row, variant_name};
use nunchiro_wire::{is_unknown_variant_error, is_unknown_variant_of};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

fn sample_start() -> Request {
    Request::Session(SessionReq::Start {
        session: StartSession {
            kind: AgentKind::Codex,
            project: PathBuf::from("/tmp/proj"),
            label: "work".into(),
            args: vec![],
            resume: None,
            model: None,
            effort: None,
            account: None,
            worktree: false,
        },
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    })
}

fn sample_caller() -> crate::machines::Caller {
    crate::machines::Caller {
        id: "c1".into(),
        project: PathBuf::from("/tmp/proj"),
        permission_answers: false,
        after_reading: None,
        access: None,
    }
}

fn all_93_migrated_requests() -> Vec<(&'static str, Request)> {
    use crate::machines::MachineAccess;
    use crate::machines::meta::MetaTarget;
    use crate::machines::place::{PermissionMode, SeatClass};
    use crate::machines::policy::Action as PolicyAction;
    let start = sample_start();
    let list = Request::Session(SessionReq::List);
    vec![
        // Machine (23)
        (
            "remote_service",
            MachineReq::RemoteService { restart: true }.into(),
        ),
        (
            "remote",
            MachineReq::Remote {
                machine: "m1".into(),
                request: Box::new(list.clone()),
            }
            .into(),
        ),
        (
            "add_machine",
            MachineReq::AddMachine {
                alias: "m1".into(),
                host: "m1.local".into(),
                user: Some("u".into()),
                port: Some(22),
                replace: true,
            }
            .into(),
        ),
        (
            "forget_machine",
            MachineReq::ForgetMachine { alias: "m1".into() }.into(),
        ),
        (
            "machine_set",
            MachineReq::MachineSet {
                alias: "m1".into(),
                access: Some(MachineAccess::Auto),
                projects: Some(BTreeMap::new()),
            }
            .into(),
        ),
        ("machine_list", MachineReq::MachineList.into()),
        (
            "machine_meta_set",
            MachineReq::MachineMetaSet {
                target: MetaTarget::ThisMac,
                role_note: Some(Some("build".into())),
                max_workers: Some(None),
                display_name: None,
            }
            .into(),
        ),
        (
            "machine_start",
            MachineReq::MachineStart {
                access: MachineAccess::Auto,
                start: Box::new(start.clone()),
            }
            .into(),
        ),
        (
            "machine_settings",
            MachineReq::MachineSettings {
                machine: "m1".into(),
                inner: Box::new(PermissionReq::AgentPermissionGet.into()),
            }
            .into(),
        ),
        (
            "admit",
            MachineReq::Admit {
                cap: Some(4),
                start: Box::new(start.clone()),
            }
            .into(),
        ),
        (
            "machine_details",
            MachineReq::MachineDetails {
                alias: Some("m1".into()),
            }
            .into(),
        ),
        ("machine_aliases", MachineReq::MachineAliases.into()),
        (
            "machine_probe",
            MachineReq::MachineProbe {
                host: "m1.local".into(),
                user: None,
                port: None,
            }
            .into(),
        ),
        ("machine_share", MachineReq::MachineShare.into()),
        (
            "machine_trust",
            MachineReq::MachineTrust {
                alias: "m1".into(),
                link: "ssh://m1".into(),
            }
            .into(),
        ),
        (
            "machine_status",
            MachineReq::MachineStatus {
                label: Some("m1".into()),
                retry: true,
            }
            .into(),
        ),
        ("health", MachineReq::Health.into()),
        ("links", MachineReq::Links.into()),
        (
            "machine_policy",
            MachineReq::MachinePolicy {
                action: PolicyAction::Unlink {
                    from: Some("m0".into()),
                    to: "m1".into(),
                },
            }
            .into(),
        ),
        (
            "place_explain",
            MachineReq::PlaceExplain {
                project: PathBuf::from("/tmp/proj"),
                machine: Some("auto".into()),
                needs: vec!["gpu".into()],
                mode: Some(PermissionMode::Auto),
                kind: Some(AgentKind::Claude),
                continues: None,
                class: Some(SeatClass::Worker),
            }
            .into(),
        ),
        (
            "place_start",
            MachineReq::PlaceStart {
                machine: Some("auto".into()),
                needs: vec![],
                start: Box::new(start.clone()),
            }
            .into(),
        ),
        (
            "folder_probe",
            MachineReq::FolderProbe {
                repos: vec!["github.com/org/repo".into()],
                hints: vec!["/tmp".into()],
            }
            .into(),
        ),
        (
            "forwarded",
            MachineReq::Forwarded {
                caller: sample_caller(),
                request: Box::new(list.clone()),
            }
            .into(),
        ),
        // Token (3)
        (
            "token_create",
            TokenReq::TokenCreate {
                scope: crate::tokens::Scope::Read,
                project: None,
                expires_in_ms: Some(1000),
            }
            .into(),
        ),
        ("token_list", TokenReq::TokenList.into()),
        (
            "token_revoke",
            TokenReq::TokenRevoke { id: "t1".into() }.into(),
        ),
        // Permission (4)
        (
            "permission_answers",
            PermissionReq::PermissionAnswers {
                project: PathBuf::from("/tmp/proj"),
                on: true,
            }
            .into(),
        ),
        (
            "set_mode",
            PermissionReq::SetMode {
                id: "s1".into(),
                mode: "auto".into(),
            }
            .into(),
        ),
        (
            "agent_permission_get",
            PermissionReq::AgentPermissionGet.into(),
        ),
        (
            "agent_permission_set",
            PermissionReq::AgentPermissionSet {
                agent: AgentKind::Claude,
                choice: PermissionChoice::Ask,
                acp_agent: None,
            }
            .into(),
        ),
        // Approval (13)
        ("queue_connect", ApprovalReq::QueueConnect.into()),
        (
            "answer",
            ApprovalReq::Answer {
                item: "d1".into(),
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            }
            .into(),
        ),
        (
            "window_answer",
            ApprovalReq::WindowAnswer {
                item: "d1".into(),
                answer: crate::queue::Answer::Deny,
                confirmed: false,
            }
            .into(),
        ),
        (
            "approval_status",
            ApprovalReq::ApprovalStatus { name: "w1".into() }.into(),
        ),
        (
            "approval_grant",
            ApprovalReq::ApprovalGrant {
                name: "w1".into(),
                level: crate::approval::Level::Read,
                hash: "h1".into(),
            }
            .into(),
        ),
        (
            "setup_status",
            ApprovalReq::SetupStatus {
                path: PathBuf::from("/tmp/wt"),
            }
            .into(),
        ),
        (
            "setup_grant",
            ApprovalReq::SetupGrant {
                path: PathBuf::from("/tmp/wt"),
                hash: "h2".into(),
            }
            .into(),
        ),
        (
            "agent_command_status",
            ApprovalReq::AgentCommandStatus {
                agent: AgentKind::Claude,
            }
            .into(),
        ),
        (
            "agent_command_check",
            ApprovalReq::AgentCommandCheck {
                agent: AgentKind::Codex,
                path: "/bin/echo".into(),
                args: vec![],
                env: vec![],
            }
            .into(),
        ),
        (
            "agent_command_grant",
            ApprovalReq::AgentCommandGrant {
                agent: AgentKind::Claude,
                hash: "h3".into(),
            }
            .into(),
        ),
        (
            "agent_command_reset",
            ApprovalReq::AgentCommandReset {
                agent: AgentKind::Codex,
                draft_only: false,
            }
            .into(),
        ),
        (
            "outbox_stage",
            ApprovalReq::OutboxStage {
                tool: "gmail_send".into(),
                args: json!({}),
                source: None,
            }
            .into(),
        ),
        (
            "outbox_spend",
            ApprovalReq::OutboxSpend {
                tool: "gmail_send".into(),
                args_hash: "h4".into(),
            }
            .into(),
        ),
        // Session (29)
        (
            "agent_send",
            SessionReq::AgentSend {
                id: "s1".into(),
                text: "hi".into(),
            }
            .into(),
        ),
        (
            "agent_prompt",
            SessionReq::AgentPrompt {
                id: "s1".into(),
                text: "go".into(),
            }
            .into(),
        ),
        (
            "folder_offer",
            SessionReq::FolderOffer {
                id: "s1".into(),
                text: "/tmp".into(),
            }
            .into(),
        ),
        (
            "folder_remove",
            SessionReq::FolderRemove {
                id: "s1".into(),
                folder: PathBuf::from("/tmp"),
            }
            .into(),
        ),
        (
            "agent_keys",
            SessionReq::AgentKeys {
                id: "s1".into(),
                keys: vec!["Enter".into()],
            }
            .into(),
        ),
        (
            "agent_read",
            SessionReq::AgentRead {
                id: "s1".into(),
                source: "screen".into(),
                lines: 20,
            }
            .into(),
        ),
        ("agent_get", SessionReq::AgentGet { id: "s1".into() }.into()),
        (
            "agent_failover",
            SessionReq::AgentFailover {
                id: "s1".into(),
                account: Some("alt".into()),
                model: Some("sonnet".into()),
            }
            .into(),
        ),
        (
            "events",
            SessionReq::Events {
                project: None,
                since: Some(5),
            }
            .into(),
        ),
        ("start", start.clone()),
        (
            "start_anyway",
            SessionReq::StartAnyway {
                start: Box::new(start.clone()),
            }
            .into(),
        ),
        (
            "start_or_wait",
            SessionReq::StartOrWait {
                start: Box::new(start),
            }
            .into(),
        ),
        ("memory_wait_list", SessionReq::MemoryWaitList.into()),
        (
            "memory_wait_go",
            SessionReq::MemoryWaitGo { id: "mw1".into() }.into(),
        ),
        (
            "memory_wait_cancel",
            SessionReq::MemoryWaitCancel { id: "mw1".into() }.into(),
        ),
        (
            "mac_run_now",
            SessionReq::MacRunNow { id: "s1".into() }.into(),
        ),
        ("list", list),
        ("snapshot", SessionReq::Snapshot.into()),
        (
            "read",
            SessionReq::Read {
                id: "s1".into(),
                after: 12,
            }
            .into(),
        ),
        (
            "resize",
            SessionReq::Resize {
                id: "s1".into(),
                cols: 120,
                rows: 40,
            }
            .into(),
        ),
        ("close", SessionReq::Close { id: "s1".into() }.into()),
        (
            "close_idle",
            SessionReq::CloseIdle { id: "s1".into() }.into(),
        ),
        (
            "session_tidy",
            SessionReq::SessionTidy {
                id: "s1".into(),
                why: "done".into(),
            }
            .into(),
        ),
        (
            "close_undo",
            SessionReq::CloseUndo { id: "s1".into() }.into(),
        ),
        (
            "label",
            SessionReq::Label {
                id: "s1".into(),
                label: "renamed".into(),
            }
            .into(),
        ),
        (
            "hook",
            SessionReq::Hook {
                id: "s1".into(),
                event: "Stop".into(),
                payload: json!({}),
            }
            .into(),
        ),
        (
            "switch_model",
            SessionReq::SwitchModel {
                id: "s1".into(),
                model: Some("sonnet".into()),
                effort: None,
                fast: Some(true),
                ultracode: None,
            }
            .into(),
        ),
        ("agent_list", SessionReq::AgentList { mine: true }.into()),
        (
            "limit_resume",
            SessionReq::LimitResume {
                id: "s1".into(),
                on: true,
            }
            .into(),
        ),
        // Chat (21)
        (
            "chat_page",
            ChatReq::ChatPage {
                id: "s1".into(),
                before: None,
                after: Some(1),
            }
            .into(),
        ),
        (
            "handoff_preview",
            ChatReq::HandoffPreview {
                id: "s1".into(),
                through: None,
                last_five: false,
            }
            .into(),
        ),
        (
            "handoff_send",
            ChatReq::HandoffSend {
                from: "s1".into(),
                to: AgentKind::Claude,
                text: "hi".into(),
                acp_agent: None,
            }
            .into(),
        ),
        (
            "subagents",
            ChatReq::Subagents {
                id: "s1".into(),
                open: None,
            }
            .into(),
        ),
        (
            "session_context",
            ChatReq::SessionContext {
                id: "s1".into(),
                refresh: false,
            }
            .into(),
        ),
        (
            "steer_now",
            ChatReq::SteerNow {
                id: "s1".into(),
                text: "now".into(),
                seen: vec![],
            }
            .into(),
        ),
        (
            "cancel_send",
            ChatReq::CancelSend {
                id: "s1".into(),
                send: "send-1".into(),
            }
            .into(),
        ),
        (
            "send_text",
            ChatReq::SendText {
                id: "s1".into(),
                text: "hi".into(),
                seen: vec![],
                composer: false,
                unheard: false,
            }
            .into(),
        ),
        (
            "send_keys",
            ChatReq::SendKeys {
                id: "s1".into(),
                keys: vec!["Enter".into()],
                seen: vec![],
                composer: false,
            }
            .into(),
        ),
        (
            "diff_list",
            ChatReq::DiffList {
                session: "s1".into(),
                scope: crate::diff::Scope::Session,
                git: false,
                fresh: false,
            }
            .into(),
        ),
        (
            "diff_file",
            ChatReq::DiffFile {
                session: "s1".into(),
                path: "a.rs".into(),
                scope: crate::diff::Scope::Branch,
            }
            .into(),
        ),
        (
            "image_put",
            ChatReq::ImagePut {
                session: "s1".into(),
                upload: "u1".into(),
                offset: 0,
                chunk_b64: "AA==".into(),
                last: true,
                sha256: "00".into(),
            }
            .into(),
        ),
        ("typing", ChatReq::Typing { id: "s1".into() }.into()),
        (
            "send_now",
            ChatReq::SendNow {
                id: "s1".into(),
                send: "send-1".into(),
            }
            .into(),
        ),
        (
            "send_later",
            ChatReq::SendLater {
                id: "s1".into(),
                send: "send-1".into(),
            }
            .into(),
        ),
        (
            "send_attach",
            ChatReq::SendAttach {
                id: "s1".into(),
                send: "send-1".into(),
            }
            .into(),
        ),
        (
            "send_detach",
            ChatReq::SendDetach {
                id: "s1".into(),
                send: "send-1".into(),
            }
            .into(),
        ),
        (
            "draft_taken",
            ChatReq::DraftTaken {
                id: "s1".into(),
                at: 9,
            }
            .into(),
        ),
        (
            "draft_put_back",
            ChatReq::DraftPutBack {
                id: "s1".into(),
                words: "w".into(),
            }
            .into(),
        ),
        ("take_back", ChatReq::TakeBack { id: "s1".into() }.into()),
        (
            "direct",
            ChatReq::Direct {
                id: "s1".into(),
                on: false,
            }
            .into(),
        ),
    ]
}

#[test]
fn differential_corpus_round_trips_all_93_migrated_variants_flat_wire() {
    let items = all_93_migrated_requests();
    assert_eq!(items.len(), 93);
    let mut ops = BTreeSet::new();
    for (expected_op, req) in items {
        assert!(ops.insert(expected_op), "duplicate op {expected_op}");
        let val = serde_json::to_value(&req).unwrap();
        assert_eq!(val["op"], expected_op, "flat wire op mismatch: {val}");
        // Verify no sub-enum wrapper key leaked into the JSON object.
        assert!(
            val.get("machine").is_none()
                || matches!(
                    expected_op,
                    "remote" | "machine_settings" | "place_explain" | "place_start"
                )
        );
        assert!(val.get("token").is_none());
        assert!(val.get("permission").is_none());
        assert!(val.get("approval").is_none());
        assert!(val.get("chat").is_none());

        let back: Request = serde_json::from_value(val.clone()).unwrap();
        assert_eq!(variant_name(&back), variant_name(&req));
        let val2 = serde_json::to_value(&back).unwrap();
        assert_eq!(val, val2, "re-serialization drifted for {expected_op}");
    }
    let expected_total = MACHINE_ALL_OPS.len()
        + TOKEN_ALL_OPS.len()
        + PERMISSION_ALL_OPS.len()
        + APPROVAL_ALL_OPS.len()
        + SESSION_ALL_OPS.len()
        + CHAT_ALL_OPS.len();
    assert_eq!(ops.len(), expected_total);
}

#[test]
fn nested_envelopes_round_trip_and_preserve_inner_unknown_variant_wording() {
    let deep = Request::Machine(MachineReq::Admit {
        cap: Some(3),
        start: Box::new(Request::Machine(MachineReq::MachineStart {
            access: crate::machines::MachineAccess::AutoAcceptEdits,
            start: Box::new(Request::Session(SessionReq::StartAnyway {
                start: Box::new(sample_start()),
            })),
        })),
    });
    let val = serde_json::to_value(&deep).unwrap();
    assert_eq!(val["op"], "admit");
    assert_eq!(val["start"]["op"], "machine_start");
    assert_eq!(val["start"]["start"]["op"], "start_anyway");
    assert_eq!(val["start"]["start"]["start"]["op"], "start");
    let back: Request = serde_json::from_value(val.clone()).unwrap();
    assert_eq!(serde_json::to_value(&back).unwrap(), val);

    let fwd = Request::Machine(MachineReq::Admit {
        cap: None,
        start: Box::new(Request::Machine(MachineReq::Forwarded {
            caller: sample_caller(),
            request: Box::new(sample_start()),
        })),
    });
    let fwd_val = serde_json::to_value(&fwd).unwrap();
    let fwd_back: Request = serde_json::from_value(fwd_val.clone()).unwrap();
    assert_eq!(serde_json::to_value(&fwd_back).unwrap(), fwd_val);

    // Unknown inner op inside nested `Remote` / `Forwarded` / `Admit` preserves exact serde wording.
    for payload in [
        r#"{"op":"remote","machine":"m1","request":{"op":"future_inner_op"}}"#,
        r#"{"op":"admit","start":{"op":"future_inner_op"}}"#,
        r#"{"op":"machine_start","access":"auto","start":{"op":"future_inner_op"}}"#,
        r#"{"op":"forwarded","caller":{"id":"c1","project":"/tmp/p"},"request":{"op":"future_inner_op"}}"#,
    ] {
        let err = serde_json::from_str::<Request>(payload)
            .unwrap_err()
            .to_string();
        assert!(is_unknown_variant_error(&err), "{payload} -> {err}");
        assert!(
            is_unknown_variant_of(&err, "future_inner_op"),
            "{payload} -> {err}"
        );
    }
}

#[test]
fn three_state_patch_fields_distinguish_missing_null_and_value() {
    // Missing -> None
    let missing: Request =
        serde_json::from_str(r#"{"op":"machine_meta_set","target":{"kind":"this_mac"}}"#).unwrap();
    match missing {
        Request::Machine(MachineReq::MachineMetaSet {
            role_note,
            max_workers,
            display_name,
            ..
        }) => {
            assert_eq!(role_note, None);
            assert_eq!(max_workers, None);
            assert_eq!(display_name, None);
        }
        other => panic!("unexpected variant: {other:?}"),
    }

    // Explicit null -> Some(None)
    let cleared: Request = serde_json::from_str(
        r#"{"op":"machine_meta_set","target":{"kind":"this_mac"},"role_note":null,"max_workers":null,"display_name":null}"#,
    )
    .unwrap();
    match cleared {
        Request::Machine(MachineReq::MachineMetaSet {
            role_note,
            max_workers,
            display_name,
            ..
        }) => {
            assert_eq!(role_note, Some(None));
            assert_eq!(max_workers, Some(None));
            assert_eq!(display_name, Some(None));
        }
        other => panic!("unexpected variant: {other:?}"),
    }

    // Explicit values -> Some(Some(v))
    let set: Request = serde_json::from_str(
        r#"{"op":"machine_meta_set","target":{"kind":"alias","alias":"mini"},"role_note":"builder","max_workers":8,"display_name":"Mini"}"#,
    )
    .unwrap();
    match set {
        Request::Machine(MachineReq::MachineMetaSet {
            role_note,
            max_workers,
            display_name,
            ..
        }) => {
            assert_eq!(role_note, Some(Some("builder".into())));
            assert_eq!(max_workers, Some(Some(8)));
            assert_eq!(display_name, Some(Some("Mini".into())));
        }
        other => panic!("unexpected variant: {other:?}"),
    }
}

#[test]
fn request_unknown_variant_exact_wording_duplicate_tags_and_malformed_ops() {
    let err = serde_json::from_str::<Request>(r#"{"op":"future_unknown_op_xyz"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with("unknown variant `future_unknown_op_xyz`, expected one of "),
        "unexpected unknown_variant wording: {err}"
    );
    assert!(is_unknown_variant_error(&err));
    assert!(is_unknown_variant_of(&err, "future_unknown_op_xyz"));
    // Expected list must include ops from all 6 migrated domains and legacy ops.
    for sample in [
        "remote_service",
        "admit",
        "token_create",
        "set_mode",
        "window_answer",
        "start",
        "chat_page",
        "diff_list",
        "room_answer",
    ] {
        assert!(
            err.contains(&format!("`{sample}`")),
            "missing `{sample}` in: {err}"
        );
    }

    // Duplicate `op` tags (top-level and nested) must fail closed.
    assert!(serde_json::from_str::<Request>(r#"{"op":"list","op":"list"}"#).is_err());
    assert!(serde_json::from_str::<Request>(r#"{"op":"token_list","op":"list"}"#).is_err());
    assert!(
        serde_json::from_str::<Request>(
            r#"{"op":"remote","machine":"m1","request":{"op":"list","op":"list"}}"#
        )
        .is_err()
    );

    // Malformed known ops (missing required fields, wrong types, missing op, non-object).
    for bad in [
        r#"{}"#,
        r#"[]"#,
        r#"{"op":123}"#,
        r#"{"op":"add_machine","alias":"m1"}"#,
        r#"{"op":"token_create","scope":"bogus"}"#,
        r#"{"op":"set_mode","id":"s1"}"#,
        r#"{"op":"approval_grant","name":"w1","level":"read"}"#,
        r#"{"op":"resize","id":"s1","cols":"wide","rows":24}"#,
        r#"{"op":"diff_file","session":"s1"}"#,
    ] {
        let res = serde_json::from_str::<Request>(bad);
        assert!(res.is_err(), "malformed input must fail: {bad}");
        let msg = res.unwrap_err().to_string();
        assert!(
            !is_unknown_variant_error(&msg) || bad.contains("bogus"),
            "malformed known op must not masquerade as unknown op: {bad} -> {msg}"
        );
    }
}

#[test]
fn migrated_sub_enums_match_access_table_with_zero_drift_and_reserved_phone_scopes_intact() {
    for (op, req) in all_93_migrated_requests() {
        let table_row = access_row(&req);
        let domain_row = match &req {
            Request::Machine(m) => m.access(),
            Request::Token(t) => t.access(),
            Request::Permission(p) => p.access(),
            Request::Approval(a) => a.access(),
            Request::Session(s) => s.access(),
            Request::Chat(c) => c.access(),
            other => panic!("expected migrated sub-enum for {op}, got {other:?}"),
        };
        assert_eq!(table_row, domain_row, "access parity drift on `{op}`");
        assert_ne!(table_row.paired_browser, BrowserAccess::Outbox);
        assert_ne!(table_row.paired_browser, BrowserAccess::Ask);
    }
    // Verify Envelope round-trip with a migrated request preserves exact wire format.
    let env = Envelope {
        token: "tok".into(),
        request: Request::Permission(PermissionReq::SetMode {
            id: "s1".into(),
            mode: "plan".into(),
        }),
    };
    let val: Value = serde_json::to_value(&env).unwrap();
    assert_eq!(val["request"]["op"], "set_mode");
    let back: Envelope = serde_json::from_value(val).unwrap();
    assert_eq!(variant_name(&back.request), "SetMode");
}
