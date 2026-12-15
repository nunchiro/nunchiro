//! Forward-compatible `Reply::Snapshot` decoding and fail-closed `OwnerAsk::Unknown`
//! authorization tests.
use super::*;
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::Sessions;
use serde_json::json;
use std::path::PathBuf;

fn temp_home(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!(
            "api-snap-compat-{tag}-{}",
            crate::store::new_id().unwrap()
        ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn snapshot_decodes_future_owner_ask_shapes_taint_asks_and_problem() {
    let line = json!({
        "Ok": {
            "type": "snapshot",
            "future_top_level": 123,
            "sessions": [],
            "owner_decisions": [
                {
                    "id": "d-type",
                    "session_id": "s1",
                    "scope": "owner",
                    "kind": "owner",
                    "text": "future by type",
                    "choices": [],
                    "sources": ["owner"],
                    "observed_at": 1,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null,
                    "owner": {"type": "future_unknown_ask_v99", "extra": true}
                },
                {
                    "id": "d-kind",
                    "session_id": "s1",
                    "scope": "owner",
                    "kind": "owner",
                    "text": "future by kind",
                    "choices": [],
                    "sources": ["owner"],
                    "observed_at": 2,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null,
                    "after_reading": "future_source_v99",
                    "owner": {"kind": "future_unknown_ask_v99", "extra": 7}
                },
                {
                    "id": "d-evolved",
                    "session_id": "s1",
                    "scope": "owner",
                    "kind": "owner",
                    "text": "evolved known variant",
                    "choices": [],
                    "sources": ["owner"],
                    "observed_at": 3,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null,
                    "owner": {
                        "type": "schedule",
                        "change": "add",
                        "run": {"kind": "future_run_v99", "future_field": true},
                        "when": {"kind": "daily", "hour": 9, "minute": 0, "future_when_field": 1},
                        "place": "/tmp/p",
                        "line": "evolved schedule"
                    }
                }
            ],
            "asks": [
                {
                    "v": 1,
                    "id": "d-kind",
                    "shape": "future_shape",
                    "tier": "future_tier",
                    "title": "Future",
                    "body": [{"type": "future_block"}],
                    "taint": "future_source_v99",
                    "bound": "b",
                    "actions": [{"type": "future_action"}],
                    "who": {"session": "s1"},
                    "kind": "future_unknown_ask_v99",
                    "extra_field": 1
                },
                {
                    "v": 2,
                    "id": "d-v2",
                    "kind": "future_v2_ask",
                    "opaque": true
                },
                {
                    "v": 2,
                    "id": "d-v2-compat",
                    "shape": "confirm",
                    "tier": "tap",
                    "title": "Future v2 confirm",
                    "body": [],
                    "taint": "web",
                    "bound": "b",
                    "actions": [{"type": "yes"}],
                    "who": {"session": "s-v2"},
                    "kind": "future_v2_confirm"
                },
                {
                    "v": 3,
                    "id": "d-v3-taint",
                    "taint": "future_taint_v3",
                    "who": {"session": "s-v3"},
                    "kind": "future_v3_ask"
                }
            ],
            "problem": {
                "case": "future_case_v99",
                "cause": "future core problem"
            }
        }
    })
    .to_string();

    let decoded = decode_response(&line)
        .expect("wire envelope must decode")
        .expect("reply must be Ok");
    let Reply::Snapshot {
        owner_decisions,
        asks,
        problem,
        ..
    } = decoded
    else {
        panic!("expected Reply::Snapshot, got {decoded:?}");
    };
    assert_eq!(owner_decisions.len(), 3);
    for d in &owner_decisions {
        assert_eq!(d.owner, Some(OwnerAsk::Unknown));
    }
    assert_eq!(
        owner_decisions[1].after_reading,
        Some(crate::team::Source::Unknown),
        "unknown taint source must fail closed to Source::Unknown"
    );
    assert_eq!(asks.len(), 4);
    assert_eq!(asks[0].shape, crate::queue::view::Shape::Unknown);
    assert_eq!(asks[0].tier, crate::queue::view::Tier::MacOnly);
    assert_eq!(asks[0].taint, Some(crate::team::Source::Unknown));
    assert_eq!(asks[1].id, "d-v2");
    assert_eq!(asks[1].shape, crate::queue::view::Shape::Unknown);
    assert_eq!(asks[1].tier, crate::queue::view::Tier::MacOnly);
    assert!(asks[1].actions.is_empty());
    assert_eq!(asks[2].id, "d-v2-compat");
    assert_eq!(asks[2].v, 2);
    assert_eq!(asks[2].shape, crate::queue::view::Shape::Unknown);
    assert_eq!(asks[2].tier, crate::queue::view::Tier::MacOnly);
    assert!(
        asks[2].actions.is_empty(),
        "v > 1 asks must always degrade to zero actions even when v1-compatible"
    );
    assert_eq!(asks[2].taint, Some(crate::team::Source::Web));
    assert_eq!(asks[2].who.session, "s-v2");
    assert_eq!(asks[3].id, "d-v3-taint");
    assert_eq!(asks[3].v, 3);
    assert_eq!(asks[3].taint, Some(crate::team::Source::Unknown));
    assert_eq!(asks[3].who.session, "s-v3");
    assert!(asks[3].actions.is_empty());
    assert!(problem.is_none());
}

#[test]
fn snapshot_fails_closed_on_malformed_containers() {
    for bad in [
        json!({"Ok": {"type": "snapshot", "sessions": "bad"}}),
        json!({"Ok": {"type": "snapshot", "sessions": [], "owner_decisions": "bad"}}),
        json!({"Ok": {"type": "snapshot", "sessions": [], "asks": "bad"}}),
        json!({"Ok": {"type": "snapshot", "sessions": [], "owner_decisions": [{"id": "d1", "owner": 42}]}}),
    ] {
        assert!(
            decode_response(&bad.to_string()).is_err(),
            "malformed snapshot must fail closed: {bad}"
        );
    }
}

#[test]
fn unknown_owner_ask_is_never_approved_by_sessions_answer() {
    let home = temp_home("unknown-answer");
    let mut sessions = Sessions::open(&home).unwrap();
    let id = sessions
        .queue
        .ask_owner("s1", OwnerAsk::Unknown)
        .expect("queue unknown ask for authorization test");

    // Unconfirmed and confirmed AllowOnce, plus Choose, must all fail closed.
    for req in [
        Request::Approval(ApprovalReq::Answer {
            item: id.clone(),
            answer: Answer::AllowOnce,
            confirmed: false,
        }),
        Request::Approval(ApprovalReq::WindowAnswer {
            item: id.clone(),
            answer: Answer::AllowOnce,
            confirmed: true,
        }),
        Request::Approval(ApprovalReq::WindowAnswer {
            item: id.clone(),
            answer: Answer::Choose { index: 0 },
            confirmed: true,
        }),
    ] {
        let err = sessions
            .handle(req)
            .expect_err("unknown OwnerAsk must never be approved");
        assert!(!err.is_empty());
    }
    // Item must still be pending (never silently consumed/approved).
    assert!(
        sessions.queue.owner_decision(&id).is_some(),
        "unknown OwnerAsk must remain unanswered after refused approvals"
    );
    let _ = std::fs::remove_dir_all(&home);
}
