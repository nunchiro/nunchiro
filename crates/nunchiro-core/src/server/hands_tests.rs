use super::*;
use crate::api::{LifetimePatch, Request, Session};
use crate::caps::{Reach, WebReach};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn scratch_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-server-hands-{tag}-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_session(home: &Path, id: &str, parent: Option<&str>, private: bool) -> Session {
    let reach = Reach {
        private,
        web: WebReach::None,
        hands: false,
    };
    serde_json::from_value(json!({
        "id": id,
        "kind": "shell",
        "project": home,
        "cwd": home,
        "label": id,
        "state": "closed",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "parent": parent,
        "reach": reach,
    }))
    .unwrap()
}

fn open_with_reach_sessions(home: &Path, rows: Vec<Session>) -> Sessions {
    crate::store::save(home, rows, BTreeMap::new()).unwrap();
    let mut reg = Sessions::open(home).unwrap();
    reg.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some([("life.reach".into(), json!("on"))].into()),
            ..Default::default()
        },
    })
    .unwrap();
    reg
}

#[test]
fn resolve_live_reach_returns_none_on_missing_ancestor() {
    let home = scratch_home("missing-anc");
    let rows = vec![make_session(&home, "child-1", Some("missing-parent"), true)];
    let reg = open_with_reach_sessions(&home, rows);
    assert_eq!(resolve_live_reach(&reg, &home, "child-1"), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn resolve_live_reach_returns_none_beyond_16_hop_parent_chain() {
    let home = scratch_home("deep-chain");
    // Build chain s-0 <- s-1 <- ... <- s-16 (17 nodes; s-15 has 16 nodes / 15 hops, s-16 exceeds 16).
    let mut rows = Vec::new();
    for i in 0..=16 {
        let id = format!("s-{i}");
        let parent = (i > 0).then(|| format!("s-{}", i - 1));
        rows.push(make_session(&home, &id, parent.as_deref(), true));
    }
    let reg = open_with_reach_sessions(&home, rows);
    assert_eq!(
        resolve_live_reach(&reg, &home, "s-15").map(|r| r.private),
        Some(true),
        "16-node chain (15 parent hops) must resolve"
    );
    assert_eq!(
        resolve_live_reach(&reg, &home, "s-16"),
        None,
        "chain deeper than 16 hops must fail closed with None"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn verified_helper_authorizes_only_helper_next_and_done() {
    let next = authorize_verified_helper_request(HandsReq::HelperNext {
        helper_version: Some("0.1.0".into()),
        granted_apps: vec![],
    })
    .expect("HelperNext must be authorized for CallerClass::Hands");
    assert_eq!(next.caller(), nunchiro_safety::CallerClass::Hands);

    let done = authorize_verified_helper_request(HandsReq::HelperDone {
        id: 1,
        ok: true,
        result: None,
        error: None,
    })
    .expect("HelperDone must be authorized for CallerClass::Hands");
    assert_eq!(done.caller(), nunchiro_safety::CallerClass::Hands);

    for denied in [
        HandsReq::Ping,
        HandsReq::Status,
        HandsReq::Capabilities { target: None },
        HandsReq::TccCheck,
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        },
        HandsReq::ShortcutList,
        HandsReq::ShortcutAllowlist,
        HandsReq::BridgeStage {
            op: "reminder_add".into(),
            args: json!({}),
            source: None,
        },
        HandsReq::BridgeExecute {
            effect_id: "eff-1".into(),
            op: "reminder_add".into(),
            args: json!({}),
        },
        HandsReq::BridgeReconcile {
            effect_id: "eff-1".into(),
            applied: false,
        },
        HandsReq::ShortcutAllow {
            name: "s".into(),
            content_sha256: "a".repeat(64),
        },
        HandsReq::ShortcutRevoke { name: "s".into() },
    ] {
        let err = authorize_verified_helper_request(denied.clone())
            .expect_err("non-helper HandsReq must be denied to CallerClass::Hands");
        assert!(
            err.contains("hands_denied"),
            "expected hands_denied for {denied:?}, got: {err}"
        );
    }
}
