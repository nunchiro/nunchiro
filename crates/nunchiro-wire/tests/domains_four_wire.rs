//! Differential flat-wire codec, three-state patch, unknown-variant wording, duplicate-tag,
//! malformed-input, and access-row tests for the four domain sub-enums:
//! `BoardReq`, `TreeReq`, `ScheduleReq`, and `WidgetReq`.
use nunchiro_vocab::{AgentKind, BrowserAccess, ClassifiedRequest};
use nunchiro_wire::{
    ApprovalLevel, BOARD_ALL_OPS, BoardAttachment, BoardColumn, BoardReceipt, BoardReq,
    BoardSource, BoardState, SCHEDULE_ALL_OPS, ScheduleReq, ScheduleRun, TREE_ALL_OPS, TeamLevel,
    TreeEdit, TreeReq, WIDGET_ALL_OPS, WidgetReq, WidgetTarget, is_unknown_variant_error,
    is_unknown_variant_of,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn board_corpus() -> Vec<BoardReq> {
    vec![
        BoardReq::BoardSnapshot,
        BoardReq::BoardBrief { id: "t1".into() },
        BoardReq::BoardPin {
            id: "t1".into(),
            kind: Some(AgentKind::Codex),
            expected: None,
        },
        BoardReq::BoardSeen {
            id: "s1".into(),
            completion_seq: 42,
        },
        BoardReq::BoardPut {
            id: Some("c1".into()),
            title: "Ship refactor".into(),
            note: "details".into(),
            session_id: Some("s1".into()),
            column: Some("todo".into()),
            work: Some("code".into()),
        },
        BoardReq::BoardDelete { id: "c1".into() },
        BoardReq::BoardMove {
            source: BoardSource::Manual,
            id: "c1".into(),
            column: "done".into(),
        },
        BoardReq::BoardResolve {
            identity: "card-1".into(),
            updated_at: 123456,
        },
        BoardReq::BoardColumnsPut {
            revision: "rev-1".into(),
            columns: vec![BoardColumn {
                id: "todo".into(),
                title: "To do".into(),
                states: vec![BoardState::Idle, BoardState::Working],
                needs_decision: false,
                proof: false,
            }],
        },
        BoardReq::BoardSettingsPut {
            revision: "rev-1".into(),
            stale_minutes: 30,
            turn_end_nudge: true,
            done_days: Some(7),
        },
        BoardReq::BoardTaskPut {
            id: "c1".into(),
            group: Some("g1".into()),
            reference: Some("PR-1".into()),
            receipt: Some(Some(BoardReceipt {
                sha: "abc123".into(),
                command: "cargo test".into(),
                result: "ok".into(),
            })),
            waits_on: Some(vec!["c0".into()]),
            attachments: Some(vec![BoardAttachment {
                session_id: "s1".into(),
                role: "worker".into(),
            }]),
        },
        BoardReq::BoardUndo { id: "c1".into() },
        BoardReq::BoardDone {
            id: "c1".into(),
            receipt: Some(BoardReceipt {
                sha: "abc123".into(),
                command: "cargo test".into(),
                result: "ok".into(),
            }),
        },
        BoardReq::BoardAdd {
            title: "New card".into(),
            group: Some("g1".into()),
            reference: Some("ref-1".into()),
            waits_on: Some(vec!["c0".into()]),
            attachments: Some(vec![BoardAttachment {
                session_id: "s1".into(),
                role: "lead".into(),
            }]),
            work: None,
        },
        BoardReq::BoardSelf,
        BoardReq::BoardSourceStatus { name: "gh".into() },
        BoardReq::BoardSourceGrant {
            name: "gh".into(),
            level: ApprovalLevel::Act,
            hash: "h123".into(),
        },
    ]
}

fn tree_corpus() -> Vec<TreeReq> {
    vec![
        TreeReq::TreeGet,
        TreeReq::TreeEdit {
            edit: TreeEdit::ProjectMove {
                project: "/tmp/proj".into(),
                group: Some("core".into()),
                index: Some(0),
            },
        },
    ]
}

fn schedule_corpus() -> Vec<ScheduleReq> {
    vec![
        ScheduleReq::ScheduleList,
        ScheduleReq::ScheduleAdd {
            run: ScheduleRun {
                kind: AgentKind::Claude,
                project: PathBuf::from("/tmp/proj"),
                label: "nightly".into(),
                model: Some("sonnet".into()),
                effort: None,
                task: Some("run checks".into()),
                teammate: Some("tm-1".into()),
                level: Some(TeamLevel::Standard),
            },
            at: "09:00".into(),
            daily: true,
            replace: Some("old-1".into()),
            days: vec![1, 2, 3, 4, 5],
        },
        ScheduleReq::ScheduleRemove { id: "sc-1".into() },
        ScheduleReq::ScheduleRunNow { id: "sc-1".into() },
        ScheduleReq::SchedulePause {
            id: "sc-1".into(),
            paused: true,
        },
        ScheduleReq::SchedulePrecheck {
            id: "sc-1".into(),
            command: "git status".into(),
        },
        ScheduleReq::SchedulePropose {
            who: "tester".into(),
            when: "daily 09:00".into(),
            task: "run suite".into(),
            level: Some(TeamLevel::Light),
        },
        ScheduleReq::ScheduleChange {
            id: "sc-1".into(),
            change: "pause".into(),
        },
    ]
}

fn widget_corpus() -> Vec<WidgetReq> {
    vec![
        WidgetReq::WidgetList,
        WidgetReq::WidgetRun {
            name: "status".into(),
            session: Some("s1".into()),
        },
        WidgetReq::WidgetAct {
            name: "status".into(),
            session: Some("s1".into()),
            row: None,
            ran_at_ms: None,
            text: Some("hello".into()),
            target: Some(WidgetTarget {
                session: Some("s1".into()),
                start: None,
            }),
            hash: Some("h123".into()),
            frame: Some("w-status-h123-act".into()),
        },
        WidgetReq::WidgetPage {
            name: "status".into(),
        },
        WidgetReq::WidgetPageData {
            name: "status".into(),
            hash: "h123".into(),
        },
    ]
}

#[test]
fn all_four_domain_corpora_cover_all_ops_and_round_trip() {
    let mut board_ops = BTreeSet::new();
    for req in board_corpus() {
        let json = serde_json::to_string(&req).expect("serialize BoardReq");
        let val: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["op"].as_str(), Some(req.op_name()));
        let back: BoardReq = serde_json::from_str(&json).expect("deserialize BoardReq");
        assert_eq!(back, req);
        assert!(board_ops.insert(req.op_name()));
    }
    assert_eq!(
        board_ops,
        BOARD_ALL_OPS.iter().copied().collect::<BTreeSet<_>>()
    );

    let mut tree_ops = BTreeSet::new();
    for req in tree_corpus() {
        let json = serde_json::to_string(&req).expect("serialize TreeReq");
        let val: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["op"].as_str(), Some(req.op_name()));
        let back: TreeReq = serde_json::from_str(&json).expect("deserialize TreeReq");
        assert_eq!(back, req);
        assert!(tree_ops.insert(req.op_name()));
    }
    assert_eq!(
        tree_ops,
        TREE_ALL_OPS.iter().copied().collect::<BTreeSet<_>>()
    );

    let mut schedule_ops = BTreeSet::new();
    for req in schedule_corpus() {
        let json = serde_json::to_string(&req).expect("serialize ScheduleReq");
        let val: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["op"].as_str(), Some(req.op_name()));
        let back: ScheduleReq = serde_json::from_str(&json).expect("deserialize ScheduleReq");
        assert_eq!(back, req);
        assert!(schedule_ops.insert(req.op_name()));
    }
    assert_eq!(
        schedule_ops,
        SCHEDULE_ALL_OPS.iter().copied().collect::<BTreeSet<_>>()
    );

    let mut widget_ops = BTreeSet::new();
    for req in widget_corpus() {
        let json = serde_json::to_string(&req).expect("serialize WidgetReq");
        let val: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["op"].as_str(), Some(req.op_name()));
        let back: WidgetReq = serde_json::from_str(&json).expect("deserialize WidgetReq");
        assert_eq!(back, req);
        assert!(widget_ops.insert(req.op_name()));
    }
    assert_eq!(
        widget_ops,
        WIDGET_ALL_OPS.iter().copied().collect::<BTreeSet<_>>()
    );
}

#[test]
fn board_task_put_three_state_receipt_and_ref_alias() {
    let absent: BoardReq =
        serde_json::from_value(json!({"op": "board_task_put", "id": "c1", "ref": "r1"})).unwrap();
    assert_eq!(
        absent,
        BoardReq::BoardTaskPut {
            id: "c1".into(),
            group: None,
            reference: Some("r1".into()),
            receipt: None,
            waits_on: None,
            attachments: None,
        }
    );

    let cleared: BoardReq =
        serde_json::from_value(json!({"op": "board_task_put", "id": "c1", "receipt": null}))
            .unwrap();
    assert_eq!(
        cleared,
        BoardReq::BoardTaskPut {
            id: "c1".into(),
            group: None,
            reference: None,
            receipt: Some(None),
            waits_on: None,
            attachments: None,
        }
    );
}

#[test]
fn unknown_variant_wording_and_duplicate_op_rejected() {
    let b_err = serde_json::from_str::<BoardReq>(r#"{"op":"board_future"}"#)
        .unwrap_err()
        .to_string();
    assert!(is_unknown_variant_error(&b_err), "{b_err}");
    assert!(is_unknown_variant_of(&b_err, "board_future"), "{b_err}");

    let t_err = serde_json::from_str::<TreeReq>(r#"{"op":"tree_future"}"#)
        .unwrap_err()
        .to_string();
    assert!(is_unknown_variant_of(&t_err, "tree_future"), "{t_err}");

    let s_err = serde_json::from_str::<ScheduleReq>(r#"{"op":"schedule_future"}"#)
        .unwrap_err()
        .to_string();
    assert!(is_unknown_variant_of(&s_err, "schedule_future"), "{s_err}");

    let w_err = serde_json::from_str::<WidgetReq>(r#"{"op":"widget_future"}"#)
        .unwrap_err()
        .to_string();
    assert!(is_unknown_variant_of(&w_err, "widget_future"), "{w_err}");

    assert!(serde_json::from_str::<BoardReq>(r#"{"op":"board_self","op":"board_self"}"#).is_err());
    assert!(serde_json::from_str::<TreeReq>(r#"{"op":"tree_get","op":"tree_get"}"#).is_err());
    assert!(
        serde_json::from_str::<ScheduleReq>(r#"{"op":"schedule_list","op":"schedule_list"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<WidgetReq>(r#"{"op":"widget_list","op":"widget_list"}"#).is_err()
    );
}

#[test]
fn classified_request_access_spot_checks() {
    assert_eq!(
        ClassifiedRequest::access(&BoardReq::BoardSnapshot).paired_browser,
        BrowserAccess::Watch
    );
    assert_eq!(
        ClassifiedRequest::access(&TreeReq::TreeGet).paired_browser,
        BrowserAccess::Watch
    );
    assert!(ClassifiedRequest::access(&ScheduleReq::ScheduleList).idle_read);
    assert!(ClassifiedRequest::access(&WidgetReq::WidgetList).idle_read);
}
