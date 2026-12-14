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
        protocol_version: Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
        kill_switch_ready: None,
        control_only: false,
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

    let ks = authorize_verified_helper_request(HandsReq::KillSwitch {
        reason: Some("hotkey".into()),
    })
    .expect("KillSwitch must be authorized for CallerClass::Hands");
    assert_eq!(ks.caller(), nunchiro_safety::CallerClass::Hands);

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
        HandsReq::Verb {
            target: Some("com.apple.TextEdit".into()),
            snapshot_id: None,
            verb: nunchiro_wire::HandVerb::Apps,
        },
        HandsReq::AppAllow {
            bundle_id: "com.apple.TextEdit".into(),
            team_id: "APPLE".into(),
            electron: false,
            allow_browser: false,
        },
        HandsReq::AppRevoke {
            bundle_id: "com.apple.TextEdit".into(),
        },
        HandsReq::AppAllowlist,
        HandsReq::LeaseRequest {
            bundle_id: "com.apple.TextEdit".into(),
            note: None,
        },
        HandsReq::LeaseList,
        HandsReq::LeaseRevoke { lease_id: None },
    ] {
        let err = authorize_verified_helper_request(denied.clone())
            .expect_err("non-helper HandsReq must be denied to CallerClass::Hands");
        assert!(
            err.contains("hands_denied"),
            "expected hands_denied for {denied:?}, got: {err}"
        );
    }
}

#[test]
fn resolve_live_reach_intersects_hands_across_lineage_and_bot_revocation() {
    let home = scratch_home("hands-reach-intersect");
    let mut parent = make_session(&home, "p-1", None, true);
    parent.reach = Some(Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    });
    let mut child = make_session(&home, "c-1", Some("p-1"), true);
    child.reach = Some(Reach {
        private: true,
        web: WebReach::None,
        hands: true,
    });
    let mut solo = make_session(&home, "solo-1", None, true);
    solo.teammate = Some("hands-bot".into());
    solo.reach = Some(Reach {
        private: true,
        web: WebReach::None,
        hands: true,
    });
    crate::team::reach::save(
        &home,
        "hands-bot",
        Reach {
            private: true,
            web: WebReach::None,
            hands: true,
        },
    )
    .unwrap();
    let reg = open_with_reach_sessions(&home, vec![parent, child, solo]);
    // Child whose parent lacks `hands` must resolve with `hands = false`.
    assert_eq!(
        resolve_live_reach(&reg, &home, "c-1").map(|r| r.hands),
        Some(false)
    );
    // Solo bot with live `hands: true` resolves `hands = true`.
    assert_eq!(
        resolve_live_reach(&reg, &home, "solo-1").map(|r| r.hands),
        Some(true)
    );
    // Revoking `hands` in live `<home>/team/hands-bot/reach.json` takes effect immediately.
    crate::team::reach::save(
        &home,
        "hands-bot",
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        },
    )
    .unwrap();
    assert_eq!(
        resolve_live_reach(&reg, &home, "solo-1").map(|r| r.hands),
        Some(false)
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn owner_window_ws_hands_allows_only_pane_ops_and_paired_browser_denies_all() {
    use sha2::Digest;
    const ONE_PX_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let home = scratch_home("ws-hands-gate");
    let sessions = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let raw = crate::images::decode(ONE_PX_PNG_B64).unwrap();
    let sha: String = sha2::Sha256::digest(&raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    crate::hands::witness::store_png_b64(
        &home,
        ONE_PX_PNG_B64,
        Some(&sha),
        "com.apple.TextEdit",
        "Draft.txt",
        1,
        1,
        None,
        crate::queue::now_ms(),
    )
    .unwrap();

    // Non-pane Hands ops MUST be refused on owner-window WS.
    for denied in [
        r#"{"id":1,"request":{"op":"hands_app_allow","bundle_id":"com.apple.TextEdit","team_id":"APPLE","electron":false,"allow_browser":false}}"#,
        r#"{"id":2,"request":{"op":"hands_shortcut_allow","name":"Deploy","content_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
        r#"{"id":3,"request":{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"apps"}}}"#,
        r#"{"id":4,"request":{"op":"hands_bridge_stage","bridge_op":"reminder_add","args":{"title":"x"}}}"#,
    ] {
        let out = crate::http::wire_domains::try_handle_window_frame(denied, &sessions, &home)
            .expect("Hands domain frame must be handled");
        let err = out["response"]["Err"]
            .as_str()
            .expect("non-pane Hands op must be refused on owner-window WS");
        assert_eq!(
            HandsRefusalCode::parse(err),
            Some(HandsRefusalCode::PermissionDenied),
            "expected PermissionDenied for {denied}, got: {err}"
        );
    }

    // Allowed pane ops (`hands_pane_state`, `hands_witness_shot`, `hands_kill_switch`) succeed.
    let pane = crate::http::wire_domains::try_handle_window_frame(
        r#"{"id":10,"request":{"op":"hands_pane_state"}}"#,
        &sessions,
        &home,
    )
    .unwrap();
    assert_eq!(pane["response"]["Ok"]["type"], json!("hands_pane_state"));

    let shot_frame =
        format!(r#"{{"id":11,"request":{{"op":"hands_witness_shot","sha":"{sha}"}}}}"#);
    let shot =
        crate::http::wire_domains::try_handle_window_frame(&shot_frame, &sessions, &home).unwrap();
    assert_eq!(shot["response"]["Ok"]["type"], json!("hands_witness_shot"));
    assert_eq!(shot["response"]["Ok"]["png_b64"], json!(ONE_PX_PNG_B64));

    let ks = crate::http::wire_domains::try_handle_window_frame(
        r#"{"id":12,"request":{"op":"hands_kill_switch","reason":"pane_stop"}}"#,
        &sessions,
        &home,
    )
    .unwrap();
    assert_eq!(ks["response"]["Ok"]["type"], json!("hands_kill_switch"));

    // Paired browser WS `http::browser::allowed` denies full frames for EVERY Hands op.
    for browser_frame in [
        r#"{"id":1,"request":{"op":"hands_pane_state"}}"#,
        r#"{"id":2,"request":{"op":"hands_kill_switch"}}"#,
        &shot_frame,
        r#"{"id":3,"request":{"op":"hands_app_allow","bundle_id":"com.apple.TextEdit","team_id":"APPLE","electron":false,"allow_browser":false}}"#,
        r#"{"id":4,"request":{"op":"hands_verb","verb":{"verb":"apps"}}}"#,
    ] {
        assert!(
            crate::http::browser::allowed(browser_frame).is_err(),
            "paired browser must deny Hands frame: {browser_frame}"
        );
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn owner_answer_lease_approval_arms_kill_switch_off_lock_without_deadlocking_sessions() {
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    use std::time::Duration;

    let home = scratch_home("offlock-lease-arm");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = AtomicBool::new(false);
    let card_id = {
        let mut reg = sessions.lock().unwrap();
        let card = crate::hands::step::build_lease_card(
            "sess-offlock",
            "com.apple.TextEdit",
            "APPLE",
            None,
            None,
        );
        reg.queue.ask_owner("sess-offlock", card).unwrap()
    };
    assert!(!crate::hands::lease::for_home(&home).is_kill_switch_ready());

    // Responder thread acquires `sessions.lock()` WHILE answering `kill_switch_arm` (mirroring
    // `server/hands.rs::inside_token` on `hands_done`). Would deterministically deadlock if
    // `answer_owner_off_lock` held `Mutex<Sessions>` during `ensure_kill_switch_armed`!
    let b_helper = crate::hands::broker::for_home(&home);
    let sessions_helper = sessions.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let helper = std::thread::spawn(move || {
        let _ = b_helper.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_helper
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                Duration::from_secs(5),
            )
            .expect("expected kill_switch_arm job");
        assert_eq!(job.op, "kill_switch_arm");
        {
            let _guard = sessions_helper.lock().unwrap();
        }
        b_helper.done(job.id, Ok(json!({ "armed": true }))).unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let reply = answer_owner_off_lock(
        &sessions,
        &stopping,
        Request::Answer {
            item: card_id,
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        },
    )
    .expect("off-lock Lease approval must succeed without deadlocking Mutex<Sessions>");
    assert!(matches!(reply, crate::api::Reply::Ack));
    assert!(crate::hands::lease::for_home(&home).is_kill_switch_ready());
    let active =
        crate::hands::lease::for_home(&home).list(Some("sess-offlock"), crate::queue::now_ms());
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].bundle_id, "com.apple.TextEdit");
    helper.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
}
