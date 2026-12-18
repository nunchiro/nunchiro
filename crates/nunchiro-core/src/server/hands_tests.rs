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
        protocol_version: Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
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

    let push = authorize_verified_helper_request(HandsReq::LiveFramePush {
        bundle_id: "com.apple.TextEdit".into(),
        window_title: "Draft.txt".into(),
        content_type: "image/jpeg".into(),
        frame_b64: "/9j/4AAQ".into(),
        sha256: "a".repeat(64),
        width: 800,
        height: 600,
        seq: 1,
        stopped: false,
    })
    .expect("LiveFramePush must be authorized for CallerClass::Hands");
    assert_eq!(push.caller(), nunchiro_safety::CallerClass::Hands);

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
        HandsReq::LeaseRevoke {
            lease_id: None,
            session_id: None,
            bundle_id: None,
        },
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStop { bundle_id: None },
        HandsReq::LiveFrame { bundle_id: None },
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
        r#"{"id":1,"request":{"op":"hands_lease_request","bundle_id":"com.apple.TextEdit"}}"#,
        r#"{"id":2,"request":{"op":"hands_shortcut_allow","name":"Deploy","content_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
        r#"{"id":3,"request":{"op":"hands_verb","target":"com.apple.TextEdit","verb":{"verb":"apps"}}}"#,
        r#"{"id":4,"request":{"op":"hands_bridge_stage","bridge_op":"reminder_add","args":{"title":"x"}}}"#,
        r#"{"id":5,"request":{"op":"hands_live_frame_push","bundle_id":"com.apple.TextEdit","window_title":"Draft","content_type":"image/jpeg","frame_b64":"/9j/4AAQ","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","width":1,"height":1,"seq":1}}"#,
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

    let live_frame = crate::http::wire_domains::try_handle_window_frame(
        r#"{"id":13,"request":{"op":"hands_live_frame"}}"#,
        &sessions,
        &home,
    )
    .unwrap();
    assert_eq!(
        live_frame["response"]["Ok"]["type"],
        json!("hands_live_frame")
    );
    assert_eq!(live_frame["response"]["Ok"]["active"], json!(false));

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
        r#"{"id":5,"request":{"op":"hands_witness_pick","bundle_id":"com.apple.TextEdit"}}"#,
        r#"{"id":6,"request":{"op":"hands_live_stream_start","bundle_id":"com.apple.TextEdit"}}"#,
        r#"{"id":7,"request":{"op":"hands_live_stream_stop"}}"#,
        r#"{"id":8,"request":{"op":"hands_live_frame"}}"#,
        r#"{"id":9,"request":{"op":"hands_live_frame_push","bundle_id":"com.apple.TextEdit","window_title":"Draft","content_type":"image/jpeg","frame_b64":"/9j/4AAQ","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","width":1,"height":1,"seq":1}}"#,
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
            Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_helper
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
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

    let reply = answer_with_origin(
        &sessions,
        &stopping,
        AnswerOrigin::LocalWindow,
        Ticked::default(),
        Request::Approval(crate::api::ApprovalReq::Answer {
            item: card_id,
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        }),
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

#[test]
fn witness_pick_owner_window_acl_active_lease_picker_flag_and_png_store() {
    use sha2::Digest;
    const ONE_PX_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let home = scratch_home("witness-pick-e2e");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));

    // 1. Without an active lease, owner-window WitnessPick is refused fail-closed (`AppDenied`).
    let no_lease_frame =
        r#"{"id":20,"request":{"op":"hands_witness_pick","bundle_id":"com.apple.TextEdit"}}"#;
    let no_lease_out =
        crate::http::wire_domains::try_handle_window_frame(no_lease_frame, &sessions, &home)
            .unwrap();
    let err = no_lease_out["response"]["Err"]
        .as_str()
        .expect("WitnessPick without active lease must fail");
    assert_eq!(
        HandsRefusalCode::parse(err),
        Some(HandsRefusalCode::AppDenied),
        "got: {err}"
    );

    // 2. Hard-denied / Nunchiro bundle is refused even from owner window.
    let denied_frame =
        r#"{"id":21,"request":{"op":"hands_witness_pick","bundle_id":"dev.nunchiro.app"}}"#;
    let denied_out =
        crate::http::wire_domains::try_handle_window_frame(denied_frame, &sessions, &home).unwrap();
    assert!(denied_out["response"]["Err"].is_string());

    // 3. Agent session and non-window owner (Unix socket) are refused with PermissionDenied.
    let outbox = RegistryOutbox {
        sessions: &sessions,
        caller_key: "sess-pick".into(),
    };
    let agent_caller = HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some("sess-pick".into()),
        reach: Some(Reach {
            private: true,
            web: WebReach::None,
            hands: true,
        }),
        door: HandsDoor::ByReach { private: true },
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    let agent_err = crate::hands::handle_request(
        &home,
        &agent_caller,
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&agent_err),
        Some(HandsRefusalCode::PermissionDenied),
        "agent must never trigger WitnessPick: {agent_err}"
    );
    let sock_owner = HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    let sock_err = crate::hands::handle_request(
        &home,
        &sock_owner,
        HandsReq::WitnessPick {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        &outbox,
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&sock_err),
        Some(HandsRefusalCode::PermissionDenied),
        "Unix socket owner must not trigger WitnessPick: {sock_err}"
    );

    // 4. Active lease + owner-window WS dispatches witness_pick with allow_picker=true and stores PNG.
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    leases
        .grant(
            "sess-pick",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();
    let raw = crate::images::decode(ONE_PX_PNG_B64).unwrap();
    let sha: String = sha2::Sha256::digest(&raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let sha_h = sha.clone();
    let broker = crate::hands::broker::for_home(&home);
    let b_h = broker.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let helper = std::thread::spawn(move || {
        let _ = b_h.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
            std::time::Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_h
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                std::time::Duration::from_secs(5),
            )
            .expect("expected witness_pick job");
        assert_eq!(job.op, "witness_pick");
        assert_eq!(job.args["allow_picker"], json!(true));
        assert_eq!(job.args["expected_bundle_id"], json!("com.apple.TextEdit"));
        assert_eq!(job.args["window_id"], json!(77));
        b_h.done(
            job.id,
            Ok(json!({
                "ok": true,
                "bundle_id": "com.apple.TextEdit",
                "window_id": 77,
                "window_title": "Picked.txt",
                "png_b64": ONE_PX_PNG_B64,
                "png_sha256": sha_h,
                "width": 1,
                "height": 1
            })),
        )
        .unwrap();
    });
    ready_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();

    let pick_frame = r#"{"id":22,"request":{"op":"hands_witness_pick","bundle_id":"com.apple.TextEdit","window_id":77}}"#;
    let picked =
        crate::http::wire_domains::try_handle_window_frame(pick_frame, &sessions, &home).unwrap();
    assert_eq!(
        picked["response"]["Ok"]["type"],
        json!("hands_witness_pick")
    );
    assert_eq!(
        picked["response"]["Ok"]["bundle_id"],
        json!("com.apple.TextEdit")
    );
    assert_eq!(
        picked["response"]["Ok"]["window_title"],
        json!("Picked.txt")
    );
    assert_eq!(picked["response"]["Ok"]["png_sha256"], json!(sha));
    assert_eq!(picked["response"]["Ok"]["png_b64"], json!(ONE_PX_PNG_B64));
    let latest = crate::hands::witness::latest(&home, crate::queue::now_ms())
        .expect("witness PNG must be stored as latest");
    assert_eq!(latest.png_sha256, sha);
    assert_eq!(latest.window_title, "Picked.txt");
    helper.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn answer_owner_off_lock_survives_real_unarmed_helper_next_and_post_expiry_rearm() {
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    use std::time::{Duration, Instant};

    let home = scratch_home("unarmed-helper-next-e2e");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = AtomicBool::new(false);
    let helper_caller = HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    };

    // Part 1: Pending Lease card while helper polls unarmed via real HandsReq::HelperNext.
    let card_1 = {
        let mut reg = sessions.lock().unwrap();
        let card = crate::hands::step::build_lease_card(
            "sess-unarmed-rearm",
            "com.apple.TextEdit",
            "APPLE",
            None,
            None,
        );
        reg.queue.ask_owner("sess-unarmed-rearm", card).unwrap()
    };
    let broker = crate::hands::broker::for_home(&home);
    let home_h = home.clone();
    let sess_h = sessions.clone();
    let hc_h = helper_caller.clone();
    let b_h = broker.clone();
    let helper_1 = std::thread::spawn(move || {
        let outbox = RegistryOutbox {
            sessions: &sess_h,
            caller_key: "owner".into(),
        };
        // Real unarmed HelperNext going through handle_helper_next!
        let reply = crate::hands::handle_request(
            &home_h,
            &hc_h,
            HandsReq::HelperNext {
                helper_version: Some("0.2.0".into()),
                granted_apps: vec!["accessibility".into()],
                protocol_version: Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                kill_switch_ready: Some(false),
                control_only: false,
            },
            &outbox,
        )
        .unwrap();
        let job = match reply {
            HandsReply::HelperJob { job: Some(j) } => j,
            other => panic!("expected kill_switch_arm job, got {other:?}"),
        };
        assert_eq!(job["op"], json!("kill_switch_arm"));
        let id = job["id"].as_u64().unwrap();
        b_h.done(id, Ok(json!({ "armed": true }))).unwrap();
    });
    assert!(broker.wait_for_poller_for_test(1, Duration::from_secs(2)));
    // Pending Lease card MUST NOT be retired by the unarmed HelperNext poll.
    assert!(
        sessions
            .lock()
            .unwrap()
            .queue
            .owner_decision(&card_1)
            .is_some(),
        "pending Lease card must survive idle unarmed HelperNext"
    );
    let reply_1 = answer_with_origin(
        &sessions,
        &stopping,
        AnswerOrigin::LocalWindow,
        Ticked::default(),
        Request::Approval(crate::api::ApprovalReq::Answer {
            item: card_1,
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        }),
    )
    .expect("Lease approval must succeed cleanly through real HelperNext");
    assert!(matches!(reply_1, crate::api::Reply::Ack));
    helper_1.join().unwrap();
    assert!(crate::hands::lease::for_home(&home).is_kill_switch_ready());

    // Part 2: Last lease naturally expires -> disarm_if_idle -> helper obeys kill_switch_disarm
    // and polls unarmed -> owner clicks Yes on an open Hands Step card -> re-arm succeeds!
    let step_card = {
        let mut reg = sessions.lock().unwrap();
        let witness = crate::hands::step::LiveElementWitness {
            app_name: Some("TextEdit".into()),
            window_title: "Draft".into(),
            role: "AXButton".into(),
            title: "Send".into(),
            label: "Send".into(),
            ..Default::default()
        };
        let verb = nunchiro_wire::HandVerb::Press { index: 1 };
        let card = crate::hands::step::build_step_card(
            "sess-unarmed-rearm",
            "com.apple.TextEdit",
            "APPLE",
            Some("snap-1".into()),
            &verb,
            &witness,
            "a".repeat(64),
            None,
        );
        let step = crate::hands::step::NewStep {
            session_id: "sess-unarmed-rearm".into(),
            bundle_id: "com.apple.TextEdit".into(),
            team_id: "APPLE".into(),
            snapshot_id: "snap-1".into(),
            act: crate::hands::step::StepAct::Verb(verb),
            state_hash: "a".repeat(64),
            stamp: crate::hands::steer::stamp(&home, "sess-unarmed-rearm"),
        };
        let now = crate::queue::now_ms();
        crate::hands::step::raise(&mut reg.queue, "sess-unarmed-rearm", card, step, now).unwrap()
    };

    // Expire the active lease naturally and trigger disarm_if_idle.
    let now_ms = crate::queue::now_ms();
    let after_lease = Instant::now()
        .checked_add(Duration::from_millis(crate::hands::lease::LEASE_MS))
        .unwrap();
    let _ = crate::hands::lease::for_home(&home).list_at(None, after_lease, now_ms);
    crate::hands::lease::refresh_kill_switch_from_broker_at(&home, now_ms);
    assert!(!crate::hands::lease::for_home(&home).is_kill_switch_ready());

    // Fake helper receives kill_switch_disarm (while still reporting armed=true), disarms itself,
    // then polls unarmed (kill_switch_ready=Some(false)), receives kill_switch_arm, and arms!
    let (disarmed_tx, disarmed_rx) = std::sync::mpsc::channel();
    let home_h2 = home.clone();
    let sess_h2 = sessions.clone();
    let hc_h2 = helper_caller;
    let b_h2 = broker.clone();
    let helper_2 = std::thread::spawn(move || {
        let outbox = RegistryOutbox {
            sessions: &sess_h2,
            caller_key: "owner".into(),
        };
        let disarm_reply = crate::hands::handle_request(
            &home_h2,
            &hc_h2,
            HandsReq::HelperNext {
                helper_version: Some("0.2.0".into()),
                granted_apps: vec!["accessibility".into()],
                protocol_version: Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                kill_switch_ready: Some(true),
                control_only: false,
            },
            &outbox,
        )
        .unwrap();
        match disarm_reply {
            HandsReply::HelperJob { job: Some(j) } => {
                assert_eq!(j["op"], json!("kill_switch_disarm"))
            }
            other => panic!("expected kill_switch_disarm, got {other:?}"),
        }
        let pin = b_h2.next_with_options(None, vec![], Some(2), true, Duration::from_millis(50));
        assert_eq!(pin.unwrap().op, "snapshot_pin");
        disarmed_tx.send(()).unwrap();
        // Helper obeys disarm and now polls with kill_switch_ready=Some(false)!
        let arm_reply = crate::hands::handle_request(
            &home_h2,
            &hc_h2,
            HandsReq::HelperNext {
                helper_version: Some("0.2.0".into()),
                granted_apps: vec!["accessibility".into()],
                protocol_version: Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                kill_switch_ready: Some(false),
                control_only: false,
            },
            &outbox,
        )
        .unwrap();
        let job = match arm_reply {
            HandsReply::HelperJob { job: Some(j) } => j,
            other => panic!("expected kill_switch_arm after disarm, got {other:?}"),
        };
        assert_eq!(job["op"], json!("kill_switch_arm"));
        b_h2.done(job["id"].as_u64().unwrap(), Ok(json!({ "armed": true })))
            .unwrap();
    });
    disarmed_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(broker.wait_for_poller_for_test(1, Duration::from_secs(2)));
    assert!(
        sessions
            .lock()
            .unwrap()
            .queue
            .owner_decision(&step_card)
            .is_some(),
        "open Hands Step card must NOT be retired when helper obeys kill_switch_disarm and polls unarmed"
    );
    let reply_2 = answer_with_origin(
        &sessions,
        &stopping,
        AnswerOrigin::LocalWindow,
        Ticked::default(),
        Request::Approval(crate::api::ApprovalReq::Answer {
            item: step_card,
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        }),
    )
    .expect("Step card approval after post-expiry disarm must re-arm and succeed");
    assert!(matches!(reply_2, crate::api::Reply::Ack));
    helper_2.join().unwrap();
    assert!(crate::hands::lease::for_home(&home).is_kill_switch_ready());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn live_stream_acl_eviction_and_kill_switch_cleanup() {
    use sha2::Digest;
    let home = scratch_home("live-acl-evict");
    let sessions = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let outbox = RegistryOutbox {
        sessions: &sessions,
        caller_key: "owner".into(),
    };
    let jpeg_bytes = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0xFF, 0xD9,
    ];
    let jpeg_b64 = crate::images::encode(&jpeg_bytes);
    let jpeg_sha: String = sha2::Sha256::digest(&jpeg_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    // Agent session with hands=true MUST be refused on every live-stream op.
    let agent_caller = HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some("sess-agent".into()),
        reach: Some(Reach {
            private: true,
            web: WebReach::None,
            hands: true,
        }),
        door: HandsDoor::ByReach { private: true },
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    for req in [
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStop { bundle_id: None },
        HandsReq::LiveFrame { bundle_id: None },
        HandsReq::LiveFramePush {
            bundle_id: "com.apple.TextEdit".into(),
            window_title: "Draft.txt".into(),
            content_type: "image/jpeg".into(),
            frame_b64: jpeg_b64.clone(),
            sha256: jpeg_sha.clone(),
            width: 800,
            height: 600,
            seq: 1,
            stopped: false,
        },
    ] {
        let err = crate::hands::handle_request(&home, &agent_caller, req.clone(), &outbox)
            .expect_err("agent session must never access live stream RPCs");
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::PermissionDenied),
            "expected PermissionDenied for {req:?}, got {err}"
        );
    }

    // Socket-only owner (owner_window = false) MUST be refused on WindowOnly live ops.
    let socket_owner = HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    for req in [
        HandsReq::LiveStreamStart {
            bundle_id: "com.apple.TextEdit".into(),
            window_id: None,
        },
        HandsReq::LiveStreamStop { bundle_id: None },
        HandsReq::LiveFrame { bundle_id: None },
    ] {
        let err = crate::hands::handle_request(&home, &socket_owner, req.clone(), &outbox)
            .expect_err("non-owner-window caller must be refused");
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::PermissionDenied),
            "expected PermissionDenied for {req:?}, got {err}"
        );
    }

    // Verified helper pushing live frame with NO active lease MUST fail closed and evict.
    let verified_helper = HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    };
    let push_req = HandsReq::LiveFramePush {
        bundle_id: "com.apple.TextEdit".into(),
        window_title: "Draft.txt".into(),
        content_type: "image/jpeg".into(),
        frame_b64: jpeg_b64.clone(),
        sha256: jpeg_sha.clone(),
        width: 800,
        height: 600,
        seq: 1,
        stopped: false,
    };
    let err = crate::hands::handle_request(&home, &verified_helper, push_req.clone(), &outbox)
        .expect_err("helper push without active lease must be rejected");
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::AppDenied)
    );

    // Grant active lease + start live stream + push valid frame + update cursor -> visible to owner window.
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    let now_ms = crate::queue::now_ms();
    leases
        .grant("sess-live", "com.apple.TextEdit", "APPLE", now_ms)
        .unwrap();
    let live = crate::hands::live::for_home(&home);
    live.start_stream("com.apple.TextEdit", "Draft.txt", now_ms);
    let ring = crate::hands::witness::ElementRing {
        x: 100.0,
        y: 80.0,
        w: 120.0,
        h: 40.0,
        window_w: 800.0,
        window_h: 600.0,
    };
    live.update_cursor_from_ring(
        "com.apple.TextEdit",
        &ring,
        "Send",
        "press",
        "sess-live",
        now_ms,
    );
    let ack = crate::hands::handle_request(&home, &verified_helper, push_req.clone(), &outbox)
        .expect("verified helper push with active lease must succeed");
    assert_eq!(ack, HandsReply::Ack);

    let owner_window = HandsCaller {
        owner: true,
        owner_window: true,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    let frame_reply = crate::hands::handle_request(
        &home,
        &owner_window,
        HandsReq::LiveFrame {
            bundle_id: Some("com.apple.TextEdit".into()),
        },
        &outbox,
    )
    .unwrap();
    match frame_reply {
        HandsReply::LiveFrame {
            active,
            frame_b64,
            sha256,
            cursor,
            ..
        } => {
            assert!(active);
            assert_eq!(frame_b64.as_deref(), Some(jpeg_b64.as_str()));
            assert_eq!(sha256.as_deref(), Some(jpeg_sha.as_str()));
            assert_eq!(cursor.as_ref().unwrap()["x"], json!(160.0));
            assert_eq!(cursor.as_ref().unwrap()["y"], json!(100.0));
        }
        other => panic!("expected LiveFrame, got {other:?}"),
    }

    // Kill-Switch immediately clears live frame and cursor, and rejects subsequent pushes.
    let ks = crate::hands::handle_request(
        &home,
        &owner_window,
        HandsReq::KillSwitch {
            reason: Some("pane_stop".into()),
        },
        &outbox,
    )
    .unwrap();
    assert!(matches!(ks, HandsReply::KillSwitch { .. }));
    let after = crate::hands::handle_request(
        &home,
        &owner_window,
        HandsReq::LiveFrame {
            bundle_id: Some("com.apple.TextEdit".into()),
        },
        &outbox,
    )
    .unwrap();
    match after {
        HandsReply::LiveFrame {
            active,
            frame_b64,
            cursor,
            ..
        } => {
            assert!(!active);
            assert!(frame_b64.is_none());
            assert!(cursor.is_none());
        }
        other => panic!("expected inactive LiveFrame after KillSwitch, got {other:?}"),
    }
    assert!(
        crate::hands::handle_request(&home, &verified_helper, push_req, &outbox).is_err(),
        "helper push after KillSwitch must be rejected"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn witness_pick_evicts_png_if_lease_ends_before_or_during_store() {
    use sha2::Digest;
    use std::time::Duration;
    const ONE_PX_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let home = scratch_home("witness-pick-race");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    leases
        .grant(
            "sess-race",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();
    let sessions = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let broker = crate::hands::broker::for_home(&home);
    let raw = crate::images::decode(ONE_PX_PNG_B64).unwrap();
    let sha: String = sha2::Sha256::digest(&raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let b_h = broker.clone();
    let sha_h = sha.clone();
    let helper = std::thread::spawn(move || {
        let _ = b_h.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_h
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                Duration::from_secs(5),
            )
            .expect("expected witness_pick job");
        assert_eq!(job.op, "witness_pick");
        b_h.done(
            job.id,
            Ok(json!({
                "ok": true,
                "bundle_id": "com.apple.TextEdit",
                "window_title": "Draft.txt",
                "png_b64": ONE_PX_PNG_B64,
                "png_sha256": sha_h,
                "width": 1,
                "height": 1,
            })),
        )
        .unwrap();
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    // Lease remains active past the pre-store check and through witness::store_png_b64;
    // revoke it inside the post-store hook so ONLY the post-store eviction guard catches the race.
    let home_hook = home.clone();
    let sha_hook = sha.clone();
    let leases_hook = leases.clone();
    crate::hands::set_after_picked_witness_store_hook(Box::new(move || {
        assert!(
            crate::hands::witness::read_png_b64(&home_hook, &sha_hook, crate::queue::now_ms())
                .is_ok(),
            "PNG must have been stored on disk before the post-store guard runs"
        );
        leases_hook.revoke(None);
    }));

    let out = crate::http::wire_domains::try_handle_window_frame(
        r#"{"id":99,"request":{"op":"hands_witness_pick","bundle_id":"com.apple.TextEdit"}}"#,
        &sessions,
        &home,
    )
    .unwrap();
    helper.join().unwrap();

    let err = out["response"]["Err"]
        .as_str()
        .expect("witness_pick must fail closed when lease ends during store");
    assert_eq!(
        HandsRefusalCode::parse(err),
        Some(HandsRefusalCode::AppDenied)
    );
    assert!(
        err.contains("while storing picked witness"),
        "expected post-store guard error, got: {err}"
    );
    assert!(
        crate::hands::witness::latest(&home, crate::queue::now_ms()).is_none(),
        "no witness metadata may remain after lease ended during witness_pick"
    );
    assert!(
        crate::hands::witness::read_png_b64(&home, &sha, crate::queue::now_ms()).is_err(),
        "no witness PNG may remain readable after lease ended during witness_pick"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// One open card of every kind that only this Mac's window may say Yes to.
fn window_only_cards(sessions: &mut Sessions, seat: &str) -> [String; 4] {
    let lease =
        crate::hands::step::build_lease_card(seat, "com.apple.TextEdit", "APPLE", None, None);
    let witness = crate::hands::step::LiveElementWitness {
        app_name: Some("TextEdit".into()),
        window_title: "Draft".into(),
        role: "AXButton".into(),
        title: "Send".into(),
        label: "Send".into(),
        ..Default::default()
    };
    let step = crate::hands::step::build_step_card(
        seat,
        "com.apple.TextEdit",
        "APPLE",
        Some("snap-1".into()),
        &nunchiro_wire::HandVerb::Press { index: 1 },
        &witness,
        "a".repeat(64),
        None,
    );
    let place = nunchiro_vocab::VerifiedPlace {
        app_name: "TextEdit".into(),
        bundle_id: "com.apple.TextEdit".into(),
        team_id: "APPLE".into(),
        signer: None,
        web: None,
    };
    let fill = crate::queue::OwnerAsk::HandsFill {
        space: seat.into(),
        kind: nunchiro_vocab::FillKind::Password,
        place: place.clone(),
        field: None,
        plain: false,
        state: "s".into(),
        note: None,
    };
    let sign_in = crate::queue::OwnerAsk::HandsHandoff {
        space: seat.into(),
        kind: "sign_in".into(),
        place,
        note: None,
    };
    [lease, step, sign_in, fill].map(|card| sessions.queue.ask_owner(seat, card).unwrap())
}

/// Only the window on this Mac may approve a Hands card. The owner socket and a verified SSH relay are refused in
/// both request shapes, before the relay's `WindowAnswer` becomes a plain `Answer`; a No is taken from anywhere.
#[test]
fn hands_yes_on_core_sock_or_from_ssh_relay_is_refused_and_deny_is_allowed() {
    use crate::api::ApprovalReq;
    use crate::queue::Answer;
    let home = scratch_home("yes-window-only");
    let mut s = Sessions::open(&home).unwrap();
    let cards = window_only_cards(&mut s, "sess-sock");
    let plain = |item: &str, answer: Answer| {
        Request::Approval(ApprovalReq::Answer {
            item: item.into(),
            answer,
            confirmed: true,
        })
    };
    let window = |item: &str, answer: Answer| {
        Request::Approval(ApprovalReq::WindowAnswer {
            item: item.into(),
            answer,
            confirmed: true,
        })
    };
    for item in &cards {
        for relay in [false, true] {
            for answer in [Answer::AllowOnce, Answer::Choose { index: 0 }] {
                for mut req in [plain(item, answer.clone()), window(item, answer.clone())] {
                    let before = req.clone();
                    let err =
                        crate::server::peer::check_window_only(&s, &mut req, relay).unwrap_err();
                    assert_eq!(
                        HandsRefusalCode::parse(&err),
                        Some(HandsRefusalCode::PermissionDenied),
                        "{before:?} relay={relay}: {err}"
                    );
                    assert_eq!(
                        format!("{req:?}"),
                        format!("{before:?}"),
                        "refused before the relay rewrite"
                    );
                }
            }
        }
        for deny in [Answer::Deny, Answer::DenyWith { text: "no".into() }] {
            crate::server::peer::check_window_only(&s, &mut plain(item, deny.clone()), false)
                .expect("a No is allowed on the socket");
            crate::server::peer::check_window_only(&s, &mut window(item, deny), true)
                .expect("a No is allowed from a verified relay");
        }
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// The second check, at the claim: a Yes that did not come from the window is refused even when nothing in front
/// of it looked, and the card stays.
#[test]
fn hands_yes_without_window_origin_is_refused_at_claim_time() {
    use crate::api::ApprovalReq;
    let home = scratch_home("yes-claim-origin");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    crate::hands::lease::for_home(&home).set_kill_switch_ready(true);
    let mut s = Sessions::open(&home).unwrap();
    let cards = window_only_cards(&mut s, "sess-claim");
    for item in &cards {
        let err = s
            .handle(Request::Approval(ApprovalReq::Answer {
                item: item.clone(),
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            }))
            .unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::PermissionDenied),
            "{err}"
        );
        assert!(s.queue.owner_decision(item).is_some(), "the card stays");
    }
    assert!(
        crate::hands::lease::for_home(&home)
            .list(None, crate::queue::now_ms())
            .is_empty(),
        "no lease came from a socket Yes"
    );
    let _ = std::fs::remove_dir_all(&home);
}

fn seat_caller(id: &str) -> HandsCaller {
    HandsCaller {
        owner: false,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: Some(id.into()),
        reach: Some(Reach {
            private: false,
            web: WebReach::None,
            hands: true,
        }),
        door: HandsDoor::ByReach { private: false },
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    }
}

fn helper_caller() -> HandsCaller {
    HandsCaller {
        owner: true,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        peer_sig_ok: true,
        ..seat_caller("")
    }
}

/// The stop of one app for one chat, the stop of everything, and a stop the core learned only from the helper's
/// marker: after each one a chat's own request starts no hotkey, also when the core starts again.
#[test]
fn kill_switch_then_bot_command_does_not_rearm() {
    use std::time::Duration;
    let home = scratch_home("latch-no-rearm");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let sessions = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let outbox = RegistryOutbox {
        sessions: &sessions,
        caller_key: "sess-bot".into(),
    };
    let broker = crate::hands::broker::for_home(&home);
    let leases = crate::hands::lease::for_home(&home);
    let seat = seat_caller("sess-bot");
    let attach = || {
        let _ = broker.next_with_protocol(
            None,
            vec![],
            Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
    };
    let ask = || {
        crate::hands::handle_request(
            &home,
            &seat,
            HandsReq::LeaseRequest {
                bundle_id: "com.apple.TextEdit".into(),
                note: None,
            },
            &outbox,
        )
    };
    let refused_verb = || {
        let reply = crate::hands::handle_request(
            &home,
            &seat,
            HandsReq::Verb {
                target: Some("com.apple.TextEdit".into()),
                snapshot_id: Some("s1".into()),
                verb: nunchiro_wire::HandVerb::Scroll { down: true },
            },
            &outbox,
        );
        let held = matches!(&reply, Ok(HandsReply::VerbResult { data, .. }) if data["reason"] == json!("owner_stopped"));
        assert!(held || reply.is_err(), "{reply:?}");
    };
    let stays_cold = |why: &str| {
        attach();
        match ask() {
            Ok(HandsReply::LeaseRequested { .. }) => {}
            other => panic!("{why}: the request is still a card, got {other:?}"),
        }
        refused_verb();
        assert!(
            !leases.is_kill_switch_ready(),
            "{why}: nothing armed the helper"
        );
        assert!(
            !broker.wait_for_queued_job_for_test(1, Duration::from_millis(20)),
            "{why}: no job waits for the helper"
        );
    };

    // Stop from the window's pane.
    attach();
    leases.set_kill_switch_ready(true);
    leases
        .grant("sess-bot", "com.apple.TextEdit", "APPLE", 1_000)
        .unwrap();
    handle_owner_window_hands(&sessions, &home, HandsReq::KillSwitch { reason: None }).unwrap();
    assert!(leases.list(None, 2_000).is_empty());
    stays_cold("after Stop");
    assert!(crate::hands::latch::all_stopped(&home));

    // A chat, the owner socket and the helper cannot resume; the window can.
    let mut owner_socket = helper_caller();
    owner_socket.peer_sig_ok = false;
    for caller in [&seat, &owner_socket, &helper_caller()] {
        let err =
            crate::hands::handle_request(&home, caller, HandsReq::Resume, &outbox).unwrap_err();
        assert_eq!(
            HandsRefusalCode::parse(&err),
            Some(HandsRefusalCode::PermissionDenied)
        );
    }
    assert!(crate::hands::latch::all_stopped(&home));
    match handle_owner_window_hands(&sessions, &home, HandsReq::PaneState).unwrap() {
        HandsReply::PaneState { stopped, .. } => assert!(stopped),
        other => panic!("{other:?}"),
    }
    handle_owner_window_hands(&sessions, &home, HandsReq::Resume).unwrap();
    match handle_owner_window_hands(&sessions, &home, HandsReq::PaneState).unwrap() {
        HandsReply::PaneState { stopped, .. } => assert!(!stopped),
        other => panic!("{other:?}"),
    }

    // Revoking one lease stops its chat and its app.
    attach();
    leases.set_kill_switch_ready(true);
    let now = crate::queue::now_ms();
    let lease = leases
        .grant("sess-bot", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    crate::hands::handle_request(
        &home,
        &owner_socket,
        HandsReq::LeaseRevoke {
            lease_id: Some(lease.lease_id),
            session_id: None,
            bundle_id: None,
        },
        &outbox,
    )
    .unwrap();
    let _ = broker.next_with_options(
        None,
        vec![],
        Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
        true,
        Duration::from_millis(5),
    );
    stays_cold("after one revoke");
    assert!(!crate::hands::latch::all_stopped(&home));
    handle_owner_window_hands(&sessions, &home, HandsReq::Resume).unwrap();

    // The helper stopped and exited; the core never heard it and finds the marker.
    attach();
    leases.set_kill_switch_ready(true);
    leases
        .grant("sess-bot", "com.apple.TextEdit", "APPLE", now)
        .unwrap();
    std::fs::write(home.join(crate::hands::latch::MARKER_FILE), b"hotkey\n").unwrap();
    refused_verb();
    assert!(
        leases.list(None, now).is_empty(),
        "the marker ended the lease"
    );
    stays_cold("after a marker");
    assert!(crate::hands::latch::all_stopped(&home));
    let _ = std::fs::remove_dir_all(&home);
}

/// While everything is stopped, the owner's Yes in the window grants that one lease and leaves the Stop set.
#[test]
fn a_window_yes_under_a_stop_grants_one_lease_and_leaves_the_stop() {
    use std::time::Duration;
    let home = scratch_home("latch-yes");
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    crate::hands::latch::set(&home, &[crate::hands::latch::LatchScope::All]).unwrap();
    let sessions = std::sync::Arc::new(std::sync::Mutex::new(Sessions::open(&home).unwrap()));
    let [lease, ..] = window_only_cards(&mut sessions.lock().unwrap(), "sess-yes");
    let broker = crate::hands::broker::for_home(&home);
    let _ = broker.next_with_protocol(
        None,
        vec![],
        Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
        Duration::from_millis(5),
    );
    let b = broker.clone();
    let helper = std::thread::spawn(move || {
        let job = b
            .next_with_protocol(
                None,
                vec![],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                Duration::from_secs(5),
            )
            .expect("the Yes arms the hotkey");
        assert_eq!(job.op, "kill_switch_arm");
        b.done(job.id, Ok(json!({ "armed": true }))).unwrap();
    });
    let yes = |origin| {
        answer_with_origin(
            &sessions,
            &std::sync::atomic::AtomicBool::new(false),
            origin,
            Ticked::default(),
            Request::Approval(crate::api::ApprovalReq::Answer {
                item: lease.clone(),
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            }),
        )
    };
    let err = yes(AnswerOrigin::Other).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::PermissionDenied)
    );
    assert!(
        !broker.wait_for_queued_job_for_test(1, Duration::from_millis(20)),
        "a refused Yes arms nothing"
    );
    yes(AnswerOrigin::LocalWindow).unwrap();
    helper.join().unwrap();
    assert_eq!(
        crate::hands::lease::for_home(&home)
            .list(Some("sess-yes"), crate::queue::now_ms())
            .len(),
        1
    );
    assert!(crate::hands::latch::all_stopped(&home));
    let _ = std::fs::remove_dir_all(&home);
}
