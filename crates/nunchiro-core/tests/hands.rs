//! Integration tests for Nunchiro Hands helper security, staging, shortcuts pinning, Layer 1
//! bridge broker, and main-app TCC warning.
use nunchiro_core::hands::{
    self, Channel,
    peer_sig::{
        HelperIdentityPolicy, channel_bundle_id, designated_requirement_for,
        verify_stream_peer_signature,
    },
    shortcuts::ShortcutStore,
    stage::{
        LaunchCommand, StageOps, build_headless_launch_command, stage_bundle_with, staged_path,
    },
};
use nunchiro_core::permissions::{MainAppTccGrants, evaluate_tcc_report, probe_main_app_tcc};
use nunchiro_wire::{HandsRefusalCode, HandsReply, HandsReq};
use serde_json::json;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn temp_dir(tag: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = PathBuf::from(format!("/tmp/nh-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn peer_signature_check_refuses_untrusted_local_binary_on_real_unix_socket() {
    let (a, _b) = UnixStream::pair().unwrap();
    let policy = HelperIdentityPolicy::for_channel(Channel::Release, Some("TEAM123456".into()));
    let dr = designated_requirement_for(&policy);
    assert!(dr.contains("identifier \"dev.nunchiro.app.hands\""));
    assert!(dr.contains("subject.OU"));
    assert!(dr.contains("TEAM123456"));

    // Real macOS Security.framework check via LOCAL_PEERTOKEN + SecCodeCopyGuestWithAttributes
    // + SecCodeCheckValidity must reject this unsigned/ad-hoc Rust test process.
    let err = verify_stream_peer_signature(&a, &policy).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::PeerUntrusted),
        "expected PeerUntrusted refusal, got: {err}"
    );
}

#[test]
fn channel_bundle_ids_and_staged_paths_are_isolated_outside_outer_app() {
    assert_eq!(
        channel_bundle_id(Channel::Release),
        "dev.nunchiro.app.hands"
    );
    assert_eq!(channel_bundle_id(Channel::Dev), "dev.nunchiro.app.hands");
    assert_eq!(channel_bundle_id(Channel::Rc), "dev.nunchiro.app.rc.hands");

    let user_home = Path::new("/Users/tester");
    let rel = staged_path(user_home, Channel::Release);
    let rc = staged_path(user_home, Channel::Rc);
    assert_eq!(
        rel,
        PathBuf::from("/Users/tester/Library/Application Support/Nunchiro/Nunchiro Hands.app")
    );
    assert_eq!(
        rc,
        PathBuf::from("/Users/tester/Library/Application Support/Nunchiro RC/Nunchiro Hands.app")
    );
    assert!(!rel.to_string_lossy().contains("Nunchiro.app/"));
    assert!(!rc.to_string_lossy().contains("Nunchiro RC.app/"));

    let cmd: LaunchCommand = build_headless_launch_command(&rel, Path::new("/tmp/h"));
    assert_eq!(cmd.program, "/usr/bin/open");
    assert_eq!(
        cmd.args,
        vec![
            "-g",
            "-j",
            "-a",
            "/Users/tester/Library/Application Support/Nunchiro/Nunchiro Hands.app",
            "--args",
            "--home",
            "/tmp/h"
        ]
    );
}

#[test]
fn stage_bundle_atomically_stages_and_rejects_symlinks_and_bad_signatures() {
    let root = temp_dir("stage");
    let src = root.join("Outer.app/Contents/Helpers/Nunchiro Hands.app");
    std::fs::create_dir_all(src.join("Contents/MacOS")).unwrap();
    std::fs::write(src.join("Contents/Info.plist"), "plist-v1").unwrap();
    let dest = root.join("Support/Nunchiro/Nunchiro Hands.app");

    let ops = StageOps {
        copy: Box::new(|from, to| {
            std::fs::create_dir_all(to.join("Contents/MacOS")).map_err(|e| e.to_string())?;
            let data =
                std::fs::read(from.join("Contents/Info.plist")).map_err(|e| e.to_string())?;
            std::fs::write(to.join("Contents/Info.plist"), data).map_err(|e| e.to_string())?;
            Ok(())
        }),
        verify: Box::new(|bundle| {
            if bundle.join("Contents/Info.plist").is_file() {
                Ok(())
            } else {
                Err("invalid bundle".into())
            }
        }),
    };

    stage_bundle_with(&src, &dest, &ops).unwrap();
    assert_eq!(
        std::fs::read_to_string(dest.join("Contents/Info.plist")).unwrap(),
        "plist-v1"
    );

    // Re-staging v2 atomically replaces v1 with no leftover temp sibling dirs.
    std::fs::write(src.join("Contents/Info.plist"), "plist-v2").unwrap();
    stage_bundle_with(&src, &dest, &ops).unwrap();
    assert_eq!(
        std::fs::read_to_string(dest.join("Contents/Info.plist")).unwrap(),
        "plist-v2"
    );
    let siblings: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(siblings, vec!["Nunchiro Hands.app"]);

    // Symlink at dest must be refused fail-closed.
    let link_dest = root.join("Support/Nunchiro/Linked.app");
    std::os::unix::fs::symlink(&src, &link_dest).unwrap();
    assert!(stage_bundle_with(&src, &link_dest, &ops).is_err());

    // Signature verification failure must refuse before swapping.
    let failing_ops = StageOps {
        copy: Box::new(|_, _| Ok(())),
        verify: Box::new(|_| Err("codesign verify failed".into())),
    };
    assert!(stage_bundle_with(&src, &dest, &failing_ops).is_err());
    assert_eq!(
        std::fs::read_to_string(dest.join("Contents/Info.plist")).unwrap(),
        "plist-v2"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn shortcuts_allowlist_pins_sha256_and_auto_revokes_on_edit() {
    let home = temp_dir("shortcuts");
    let sha_v1 = "a".repeat(64);
    let sha_v2 = "b".repeat(64);

    let mut store = ShortcutStore::open(&home).unwrap();
    // Unlisted shortcut is refused.
    let err = store
        .verify_or_revoke("Daily Note", &sha_v1, 1000)
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::PermissionDenied)
    );

    // Owner pins shortcut to v1 hash.
    store.allow("Daily Note", &sha_v1, 1000).unwrap();
    store.verify_or_revoke("Daily Note", &sha_v1, 1001).unwrap();

    // Editing the shortcut (v2 != v1) auto-revokes on disk and refuses with ShortcutRevoked.
    let err = store
        .verify_or_revoke("Daily Note", &sha_v2, 2000)
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::ShortcutRevoked)
    );

    // Persisted across reload: even reverting back to v1 stays revoked until owner re-allows.
    let mut reloaded = ShortcutStore::open(&home).unwrap();
    let err2 = reloaded
        .verify_or_revoke("Daily Note", &sha_v1, 3000)
        .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err2),
        Some(HandsRefusalCode::ShortcutRevoked)
    );
    let entries = reloaded.entries();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].revoked);

    // Symlinked store file is refused via O_NOFOLLOW.
    let sym_home = temp_dir("shortcuts-sym");
    std::os::unix::fs::symlink(
        home.join("hands-shortcuts.json"),
        sym_home.join("hands-shortcuts.json"),
    )
    .unwrap();
    assert!(ShortcutStore::open(&sym_home).is_err());

    let _ = std::fs::remove_dir_all(&sym_home);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn bridge_broker_executes_reads_and_effect_state_machine_writes_end_to_end() {
    let home = temp_dir("broker");
    let broker = hands::broker::for_home(&home);

    // Helper offline -> HelperOffline refusal.
    let offline = broker.run("calendar_list", json!({}), Duration::from_millis(50));
    assert_eq!(
        HandsRefusalCode::parse(&offline.unwrap_err()),
        Some(HandsRefusalCode::HelperOffline)
    );

    // Spawn simulated verified helper polling `next` and answering `done`.
    let helper_home = home.clone();
    let helper_thread = std::thread::spawn(move || {
        let b = hands::broker::for_home(&helper_home);
        for _ in 0..2 {
            if let Some(job) = b.next(
                Some("0.1.0".into()),
                vec!["com.apple.iCal".into()],
                Duration::from_secs(2),
            ) {
                if job.op == "calendar_list" {
                    let _ = b.done(
                        job.id,
                        Ok(json!({"events": [{"id": "e1", "title": "Standup"}]})),
                    );
                } else if job.op == "calendar_create" {
                    let _ = b.done(job.id, Ok(json!({"event": {"id": "e2"}})));
                }
            }
        }
    });

    // Wait briefly for helper heartbeat.
    for _ in 0..50 {
        if broker.status().available {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(broker.status().available);

    let res = broker
        .run("calendar_list", json!({}), Duration::from_secs(2))
        .unwrap();
    assert_eq!(res["events"][0]["title"], "Standup");

    // Write via Effect State Machine: stage -> approve -> tick -> execute -> Applied.
    let create_args = json!({
        "summary": "Dentist",
        "startTime": "2026-12-14T14:00:00",
        "endTime": "2026-12-14T15:00:00"
    });
    let staged = hands::stage_effect_only(&home, "calendar_create", &create_args, 10_000).unwrap();
    assert!(
        hands::execute_staged_effect(
            &home,
            &staged.effect_id,
            "calendar_create",
            &create_args,
            10_005,
            Duration::from_secs(2),
        )
        .is_err(),
        "must refuse executing Pending effect before owner approval"
    );

    hands::approve_and_ready_effect_for_test(&home, &staged.effect_id, 10_010).unwrap();
    let applied = hands::execute_staged_effect(
        &home,
        &staged.effect_id,
        "calendar_create",
        &create_args,
        10_010 + nunchiro_core::outbox::UNDO_MS + 1,
        Duration::from_secs(2),
    )
    .unwrap();
    assert_eq!(applied["event"]["id"], "e2");

    let _ = helper_thread.join();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn main_app_tcc_warning_flags_any_held_grant_and_stays_read_only() {
    let clean = evaluate_tcc_report(MainAppTccGrants {
        accessibility: false,
        automation_notes: false,
        automation_system_events: false,
        calendar: false,
        reminders: false,
    });
    assert!(!clean.warning);
    assert!(clean.held.is_empty());

    let leaky = evaluate_tcc_report(MainAppTccGrants {
        accessibility: true,
        automation_notes: true,
        automation_system_events: false,
        calendar: true,
        reminders: false,
    });
    assert!(leaky.warning);
    assert_eq!(
        leaky.held,
        vec!["accessibility", "automation_notes", "calendar"]
    );

    // Live read-only probe must succeed without panicking or prompting.
    let live = probe_main_app_tcc();
    assert_eq!(live.warning, !live.held.is_empty());
}

#[test]
fn hands_reach_gate_enforces_private_reach_fail_closed() {
    use nunchiro_core::caps::{Reach, WebReach};
    let no_private = Reach {
        private: false,
        web: WebReach::Sealed,
        hands: false,
    };
    let err = hands::check_private_reach(Some(no_private)).unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&err),
        Some(HandsRefusalCode::ReachDenied)
    );
    assert!(hands::check_private_reach(None).is_err());

    let with_private = Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    };
    assert!(hands::check_private_reach(Some(with_private)).is_ok());

    // Sanity check HandsReply TccCheck serialization shape.
    let reply = HandsReply::TccCheck {
        warning: leaky_flag(),
        held: vec!["accessibility".into()],
        grants: json!({"accessibility": true}),
    };
    let val = serde_json::to_value(&reply).unwrap();
    assert_eq!(val["type"], "hands_tcc_check");
    assert_eq!(HandsReq::TccCheck.op_name(), "hands_tcc_check");
}

fn leaky_flag() -> bool {
    true
}

#[test]
fn real_unix_socket_routes_hands_requests_and_enforces_peer_signature_and_token_denials() {
    let home = temp_dir("real-sock");
    let serve_home = home.clone();
    let server = std::thread::spawn(move || {
        let _ = nunchiro_core::server::serve(&serve_home);
    });
    for _ in 0..250 {
        if home.join("core.sock").exists()
            && home.join("core.token").exists()
            && nunchiro_core::server::call_hands(&home, HandsReq::Ping).is_ok()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // 1. Owner Ping, Status, Capabilities, TccCheck succeed over live core.sock.
    assert_eq!(
        nunchiro_core::server::call_hands(&home, HandsReq::Ping).unwrap(),
        HandsReply::Pong {
            protocol_version: nunchiro_wire::HANDS_PROTOCOL_VERSION
        }
    );
    assert!(matches!(
        nunchiro_core::server::call_hands(&home, HandsReq::Status).unwrap(),
        HandsReply::Status {
            available: false,
            ..
        }
    ));
    assert!(matches!(
        nunchiro_core::server::call_hands(&home, HandsReq::TccCheck).unwrap(),
        HandsReply::TccCheck { .. }
    ));

    // 2. HelperNext & HelperDone from non-helper peer are strictly REFUSED by code-signature check.
    let poll_err = nunchiro_core::server::call_hands(
        &home,
        HandsReq::HelperNext {
            helper_version: Some("0.1.0".into()),
            granted_apps: vec![],
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&poll_err),
        Some(HandsRefusalCode::PeerUntrusted),
        "expected PeerUntrusted on HelperNext from non-helper binary, got: {poll_err}"
    );
    let done_err = nunchiro_core::server::call_hands(
        &home,
        HandsReq::HelperDone {
            id: 1,
            ok: true,
            result: None,
            error: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&done_err),
        Some(HandsRefusalCode::PeerUntrusted),
        "expected PeerUntrusted on HelperDone from non-helper binary, got: {done_err}"
    );

    // 3. Outside tokens (even Full scope) are refused on all HandsReq ops.
    let (_tok, full_secret) =
        nunchiro_core::tokens::create(&home, nunchiro_core::tokens::Scope::Full, None, None)
            .unwrap();
    let tok_err = nunchiro_core::server::call_hands_with_token(
        &home,
        &full_secret,
        HandsReq::CalendarList {
            from: None,
            to: None,
            calendar: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&tok_err),
        Some(HandsRefusalCode::PermissionDenied)
    );

    // 4. Owner shortcut allowlist round-trip and BridgeStage Exact card creation over live socket.
    let sha = "c".repeat(64);
    assert_eq!(
        nunchiro_core::server::call_hands(
            &home,
            HandsReq::ShortcutAllow {
                name: "Morning Note".into(),
                content_sha256: sha.clone(),
            },
        )
        .unwrap(),
        HandsReply::Ack
    );
    let staged = nunchiro_core::server::call_hands(
        &home,
        HandsReq::BridgeStage {
            op: "shortcut_run".into(),
            args: json!({"name": "Morning Note", "content_sha256": sha, "input": "hello"}),
            source: Some("owner cli".into()),
        },
    )
    .unwrap();
    assert!(matches!(
        staged,
        HandsReply::BridgeStaged { ref op, .. } if op == "shortcut_run"
    ));

    let _ = nunchiro_core::server::call(&home, nunchiro_core::api::Request::Stop);
    let _ = server.join();
    let _ = std::fs::remove_dir_all(&home);
}
