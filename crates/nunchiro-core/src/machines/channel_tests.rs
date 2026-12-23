use super::{Channel, ChannelState, Stop, accept, clean, set};
use crate::api::{MachineReq, Request, Session};
use crate::machines::policy::{Action, LinkAccess};
use crate::queue::Attention;
use crate::sessions::{Sessions, machine_links};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[test]
fn probing_unlisted_fqdn_before_linking_short_alias_leaves_no_ghost_rows_or_routes() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("mf2-probe-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();

    let stub_ssh = home.join("stub-ssh");
    let health_json = serde_json::json!({
        "Ok": {
            "type": "health",
            "health": {
                "v": 1,
                "at_ms": 1,
                "machine": {
                    "id": "peer-uuid",
                    "name": "travel-air",
                    "form": "laptop",
                    "os": "macos",
                    "os_version": "15.4",
                    "arch": "arm64",
                    "nunchiro": "0.1.0",
                    "protocol": 2
                },
                "hw": { "cores": 8, "ram_gb": 16 },
                "capacity": { "limit": 64, "limit_reason": "pty", "suggested": 12, "active": 0, "starting": 0, "held": 0 },
                "heavy": { "slots": 2, "source": "auto", "running": 0, "waiting": 0 },
                "health": {
                    "memory": { "level": "normal" },
                    "cpu": {},
                    "disk": [],
                    "signals": {}
                },
                "provides": [],
                "accepts": { "new_workers": true, "reasons": [] }
            }
        }
    })
    .to_string();
    let stream_sessions = serde_json::json!({
        "type": "sessions",
        "sessions": [{
            "id": "peer-sess-1",
            "kind": "claude",
            "project": "/tmp/demo",
            "cwd": "/tmp/demo",
            "label": "Remote Worker",
            "state": "running",
            "agent_session_id": null,
            "agent_version": null,
            "untested": false,
            "pid": null,
            "pending": []
        }],
        "ssh_login": false
    })
    .to_string();
    fs::write(
        &stub_ssh,
        format!(
            "#!/bin/sh\ncase \"$*\" in\n  *\"--stream\"*)\n    printf '%s\\n' '{{\"type\":\"hello\",\"protocol\":2,\"version\":\"0.1.0\",\"capabilities\":[\"remote_chat\"]}}'\n    printf '%s\\n' '{stream_sessions}'\n    sleep 0.3\n    ;;\n  *)\n    cat >/dev/null\n    printf '%s\\n' '{health_json}'\n    ;;\nesac\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&stub_ssh, fs::Permissions::from_mode(0o700)).unwrap();
    unsafe { std::env::set_var("NUNCHIRO_SSH", &stub_ssh) };

    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let fqdn = "travel-air.tail1234.ts.net";

    // Probe the unlisted Tailscale FQDN (as LinkModal does before clicking Link).
    crate::machines::dispatch_owner(
        &registry,
        &home,
        "",
        fqdn.into(),
        None,
        Request::Machine(MachineReq::Health),
        &stopping,
    )
    .expect("health probe should succeed");

    // Also test accept() directly against an unlisted FQDN.
    let stop = Stop {
        core: stopping.clone(),
        machine: Arc::default(),
        retry: Arc::default(),
        pinned: Arc::new(AtomicBool::new(false)),
        last_used: Arc::new(AtomicU64::new(crate::queue::now_ms())),
    };
    accept(&registry, fqdn, &stop, stream_sessions.as_bytes());

    // Give any spuriously spawned background channel a moment to push if buggy.
    std::thread::sleep(std::time::Duration::from_millis(120));

    {
        let s = registry.lock().unwrap();
        assert!(
            !s.remote.channels.contains_key(fqdn),
            "unlisted probe FQDN must not spawn a background channel"
        );
        assert!(
            !s.remote.cache.contains_key(fqdn),
            "unlisted probe FQDN must not store ghost session rows"
        );
        assert!(
            !s.remote.health.contains_key(fqdn),
            "unlisted probe FQDN must not store ghost health"
        );
        assert_eq!(
            s.remote.routes.machine_for("peer-sess-1"),
            None,
            "unlisted probe FQDN must not record sticky routes"
        );
    }

    // Now link the peer under its short alias `travel-air` with host = FQDN.
    machine_links::dispatch_policy(
        &home,
        true,
        "",
        Action::Link {
            from: None,
            to: "travel-air".into(),
            access: LinkAccess::Manual,
            host: Some(fqdn.into()),
            user: None,
            port: None,
            transport: Some("ssh+tailscale".into()),
            preview_folders: BTreeMap::new(),
        },
        || registry.lock().map_err(|_| "lock".into()),
    )
    .expect("link under short alias should succeed");

    // Pushed sessions for the linked short alias must attach cleanly under `travel-air`.
    accept(&registry, "travel-air", &stop, stream_sessions.as_bytes());
    {
        let s = registry.lock().unwrap();
        assert_eq!(
            s.remote.routes.machine_for("peer-sess-1"),
            Some("travel-air"),
            "linked short alias must own peer session route"
        );
        let rows = s
            .remote
            .cache
            .get("travel-air")
            .expect("linked short alias must hold pushed session rows");
        assert!(
            rows.iter().any(|r| r.id == "peer-sess-1"),
            "peer-sess-1 must be attached under travel-air"
        );
        assert!(!s.remote.cache.contains_key(fqdn));
    }

    stopping.store(true, Ordering::SeqCst);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn remote_user_override_passes_user_for_read_only_probe_and_refuses_mutations() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("s3-user-probe-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();

    let argv = super::remote_argv_with_user(
        &home,
        "travel-air.tail1234.ts.net",
        Some("devuser"),
        None,
        None,
    )
    .unwrap()
    .into_iter()
    .map(|a| a.into_string().unwrap())
    .collect::<Vec<_>>();
    assert!(
        argv.windows(2).any(|w| w == ["-o", "User=devuser"]),
        "expected -o User=devuser in argv: {argv:?}"
    );
    assert!(
        argv.windows(2)
            .any(|w| w == ["-o", "StrictHostKeyChecking=yes"]),
        "StrictHostKeyChecking=yes must remain pinned"
    );
    assert!(
        argv.windows(2).any(|w| w == ["-o", "BatchMode=yes"]),
        "BatchMode=yes must remain pinned"
    );

    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let err = crate::machines::dispatch_owner(
        &registry,
        &home,
        "",
        "travel-air.tail1234.ts.net".into(),
        Some("devuser".into()),
        Request::Session(crate::api::SessionReq::List),
        &stopping,
    )
    .unwrap_err();
    assert!(
        err.contains("remote transport operation not permitted"),
        "non-probe remote user override must be refused: {err}"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn clean_sanitizes_and_bounds_peer_activity() {
    let mut row: Session = serde_json::from_value(serde_json::json!({
        "id": "remote-act-1",
        "kind": "claude",
        "project": "/tmp/demo",
        "cwd": "/tmp/demo",
        "label": "worker",
        "state": "running",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "attention": Attention {
            working: true,
            activity: Some(format!(
                "Bash: curl --token supersecret99 --config=/Users/alice/.aws/credentials {}",
                "가".repeat(120)
            )),
            ..Attention::default()
        },
        "pending": [],
        "send_log": [],
        "send_queue": []
    }))
    .unwrap();
    let cleaned = clean("macbook", vec![row.clone()]);
    let act = cleaned[0]
        .attention
        .activity
        .as_deref()
        .expect("sanitized activity present");
    assert!(act.chars().count() <= 80, "oversized activity: {act}");
    assert!(act.ends_with('…'));
    assert!(!act.contains("supersecret99"), "unredacted token: {act}");
    assert!(!act.contains("alice"), "leaked username: {act}");

    // Whitespace-only activity is cleared to None.
    row.attention.activity = Some("  \x1b[31m\n\t ".into());
    let cleaned_blank = clean("macbook", vec![row]);
    assert_eq!(cleaned_blank[0].attention.activity, None);
}

#[test]
fn inbound_link_view_is_bound_to_the_connected_alias() {
    with_peer(|registry, home, stop, frame| {
        let id = super::super::health::machine_id(home);
        let push = |frame: &serde_json::Value| {
            accept(registry, "studio", stop, frame.to_string().as_bytes())
        };
        let views = || {
            machine_links::link_views(&registry.lock().unwrap(), home)
                .unwrap()
                .1
        };
        push(&frame);
        push(&frame);
        let links = views();
        assert_eq!(links.len(), 2, "expected outbound and inbound links");
        assert_eq!(links[0].to, "peer-id");
        let incoming = &links[1];
        assert!(!incoming.editable);
        assert_eq!(incoming.alias.as_deref(), Some("studio"));
        assert_eq!(incoming.from, "peer-id");
        assert_eq!(incoming.to, id);
        assert_eq!(incoming.access, LinkAccess::ReadOnly);
        let mut unrelated = frame.clone();
        unrelated["link"]["to"] = "elsewhere".into();
        push(&unrelated);
        assert_eq!(views().len(), 1);
        push(&frame);
        set(
            &mut registry.lock().unwrap(),
            "studio",
            ChannelState::Down,
            None,
        );
        assert_eq!(views().len(), 1);
    });
}

fn with_peer(check: impl FnOnce(&Mutex<Sessions>, &std::path::Path, &Stop, serde_json::Value)) {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("incoming-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    super::super::remember(&home, "studio").unwrap();
    let mut s = Sessions::open(&home).unwrap();
    let id = super::super::health::machine_id(&home);
    let mut channel = Channel::new(1);
    channel.state = ChannelState::Up;
    s.remote.channels.insert("studio".into(), channel);
    let registry = Mutex::new(s);
    let stop = Stop {
        core: Arc::default(),
        machine: Arc::default(),
        retry: Arc::default(),
        pinned: Arc::new(AtomicBool::new(true)),
        last_used: Arc::default(),
    };
    let frame = serde_json::json!({"type":"peer","machine_id":"peer-id","link":{
        "from":"peer-id","to":id,"access":"read-only","transport":"ssh","state":"standby","editable":true
    }});
    check(&registry, &home, &stop, frame);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn ingress_discards_oversized_peer_transport() {
    with_peer(|registry, _, stop, mut frame| {
        frame["link"]["transport"] = "x".repeat(65536).into();
        accept(registry, "studio", stop, frame.to_string().as_bytes());
        assert!(
            registry.lock().unwrap().remote.channels["studio"]
                .peer
                .as_ref()
                .unwrap()
                .1
                .is_none()
        );
    });
}

#[test]
fn duplicate_peer_ids_preserve_both_local_aliases() {
    with_peer(|registry, home, stop, frame| {
        super::super::remember(home, "alpha").unwrap();
        let mut channel = Channel::new(2);
        channel.state = ChannelState::Up;
        registry
            .lock()
            .unwrap()
            .remote
            .channels
            .insert("alpha".into(), channel);
        for alias in ["studio", "alpha"] {
            accept(registry, alias, stop, frame.to_string().as_bytes());
        }
        let views = || {
            machine_links::link_views(&registry.lock().unwrap(), home)
                .unwrap()
                .1
        };
        assert_eq!(views().iter().filter(|l| !l.editable).count(), 2);
        accept(
            registry,
            "alpha",
            stop,
            br#"{"type":"peer","machine_id":"studio","link":null}"#,
        );
        assert!(
            !views()
                .iter()
                .any(|l| l.alias.as_deref() == Some("alpha") && l.to == "studio")
        );
    });
}

#[test]
fn health_binding_survives_conflicting_stream_and_restart() {
    with_peer(|registry, home, stop, frame| {
        let mut snap = super::super::health::collect_counts(home, 0, 0);
        snap.machine.id = "trusted-peer".into();
        {
            let mut s = registry.lock().unwrap();
            assert!(super::learn_peer(&s, "studio", &snap.machine.id));
            s.remote.health.insert("studio".into(), snap);
        }
        accept(registry, "studio", stop, frame.to_string().as_bytes());
        let check = |s: &Sessions| {
            let links = machine_links::link_views(s, home).unwrap().1;
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].to, "trusted-peer");
        };
        check(&registry.lock().unwrap());
        check(&Sessions::open(home).unwrap());
    });
}

#[test]
fn learn_peer_rejects_read_only_host_and_wrong_case_alias() {
    let dir = tempfile::tempdir().unwrap();
    let s = Sessions::open(dir.path()).unwrap();
    let mut file = super::super::policy::MetaFileV2::default();
    let entry = file.machines.entry("studio".into()).or_default();
    entry.read_only = Some(super::super::policy::ReadOnlyLink {
        host: Some("studio.local".into()),
        ..Default::default()
    });
    super::super::policy::save_v2(dir.path(), &file).unwrap();

    assert!(!super::learn_peer(
        &s,
        "studio.local",
        "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"
    ));
    assert!(!super::learn_peer(
        &s,
        "Studio",
        "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"
    ));
    let after = super::super::policy::load_v2(dir.path()).unwrap();
    assert!(!after.machines.contains_key("studio.local"));
    assert!(!after.machines.contains_key("Studio"));
    assert!(super::learn_peer(
        &s,
        "studio",
        "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"
    ));
}
