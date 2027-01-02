use super::{Channel, ChannelState, End, Held, Mark, Stop, Waits, clean, set, stream};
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
use std::time::Duration;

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

    let argv =
        super::remote_argv_with_user("travel-air.tail1234.ts.net", Some("devuser"), &[], None)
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

fn accept(registry: &Mutex<Sessions>, alias: &str, stop: &Stop, line: &[u8]) {
    super::accept(registry, alias, stop, &mut Held::default(), line).unwrap();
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
fn owner_keeps_the_last_peer_projects_offline_and_accepts_an_older_peer() {
    with_peer(|registry, home, stop, mut frame| {
        let push =
            |f: &serde_json::Value| accept(registry, "studio", stop, f.to_string().as_bytes());
        let status = || {
            let reply = super::super::status(registry, home, None, false).unwrap();
            serde_json::to_value(reply).unwrap()["machines"][0].clone()
        };
        push(&frame);
        assert!(status().get("tree").is_none());
        let tree = crate::tree::Tree {
            added: vec!["/private/a/shop".into(), "/private/b/shop".into()],
            folded: vec!["group:secret".into()],
            ..Default::default()
        };
        frame["tree"] = serde_json::json!(crate::machines::projects::share(&tree, &[]));
        assert!(!frame.to_string().contains("private"));
        assert!(!frame.to_string().contains("secret"));
        push(&frame);
        set(
            &mut registry.lock().unwrap(),
            "studio",
            ChannelState::Down,
            None,
        );
        let offline = status();
        assert_eq!(offline["channel"]["state"], "down");
        let rows = offline["tree"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0]["key"], rows[1]["key"]);
        assert!(rows.iter().all(|p| p["name"] == "shop"));
    });
}

#[test]
fn peer_decisions_are_bounded_and_older_frames_clear_the_projection() {
    with_peer(|registry, _, stop, mut frame| {
        let push =
            |f: &serde_json::Value| accept(registry, "studio", stop, f.to_string().as_bytes());
        let fetch = || super::super::projects::decisions(&registry.lock().unwrap().remote);
        let card = serde_json::json!({
            "identity": "manual:a", "source": "manual", "id": "a", "title": "Release",
            "question": "Ship?", "column": "needs-decision", "updated_at": 1
        });
        let mut unknown = card.clone();
        unknown["source"] = "future".into();
        let mut long = card.clone();
        long["title"] = "u".repeat(16_385).into();
        let mut control = card.clone();
        control["question"] = "Ship?\u{1b}".into();
        let owner = serde_json::json!({
            "id": "o", "session_id": "", "scope": "", "kind": "owner", "text": "A notice",
            "choices": [], "sources": [], "observed_at": 1, "actionable": false, "reconciled": true,
            "owner": {"type": "roadmap", "place": "shop", "text": "Done"}
        });
        let mut waiting = owner.clone();
        waiting["owner"] = serde_json::json!({"type": "lead_accounts"});
        let mut hidden = waiting.clone();
        hidden["owner"] =
            serde_json::json!({"type": "permission_answers", "project": "bad\u{0000}"});
        let ask = serde_json::json!({
            "v": 1, "id": "a1", "shape": "reply", "tier": "tap", "title": "Ship?",
            "bound": "", "actions": [], "who": {"session": ""}, "kind": "item_ask"
        });
        let mut bad = ask.clone();
        bad["says"] = "Ship?\u{202e}".into();
        frame["decisions"] = serde_json::json!({
            "asks": [ask, bad], "owner_decisions": [owner, waiting, hidden],
            "board_decisions": [card, unknown, long, control]
        });
        push(&frame);
        assert_eq!(fetch()[0].lists.board_decisions.len(), 1);
        assert_eq!(fetch()[0].lists.owner_decisions.len(), 1);
        assert_eq!(fetch()[0].lists.asks.len(), 1);
        assert!(Arc::ptr_eq(&fetch()[0].lists, &fetch()[0].lists));
        set(
            &mut registry.lock().unwrap(),
            "studio",
            ChannelState::Down,
            None,
        );
        assert!(fetch()[0].offline);
        set(
            &mut registry.lock().unwrap(),
            "studio",
            ChannelState::Up,
            None,
        );
        frame.as_object_mut().unwrap().remove("decisions");
        push(&frame);
        assert!(fetch().is_empty());
        frame["decisions"] = serde_json::json!({"asks": [], "owner_decisions": [], "board_decisions": vec![card; 4097]});
        push(&frame);
        assert!(fetch().is_empty());
    });
}

#[test]
fn an_unlinked_machine_leaves_nothing_of_it_in_this_window() {
    with_peer(|registry, home, stop, mut frame| {
        frame["decisions"] =
            serde_json::json!({"asks": [], "owner_decisions": [], "board_decisions": []});
        frame["roads"] = serde_json::json!({"projects": {}});
        accept(registry, "studio", stop, frame.to_string().as_bytes());
        assert!(
            registry
                .lock()
                .unwrap()
                .remote
                .decisions
                .contains_key("studio")
        );
        assert!(registry.lock().unwrap().remote.roads.contains_key("studio"));
        machine_links::dispatch_policy(
            home,
            true,
            "",
            Action::Unlink {
                from: None,
                to: "studio".into(),
            },
            || registry.lock().map_err(|_| "lock".into()),
        )
        .unwrap();
        assert!(registry.lock().unwrap().remote.decisions.is_empty());
        assert!(registry.lock().unwrap().remote.roads.is_empty());
    });
}

#[test]
fn peer_roads_keep_the_last_good_stages_and_only_a_good_read_empties_them() {
    with_peer(|registry, home, stop, mut frame| {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let good = |title: &str| {
            serde_json::json!({"stages":[{"name":"One","kind":"unheard","cards":[
                {"id":a,"title":title,"state":"odd","parent":b,"edges":{"c":{"needs":true}}}]}]})
        };
        let mut push = |roads: Option<serde_json::Value>, id: &str| {
            frame["machine_id"] = id.into();
            match roads {
                Some(roads) => frame["roads"] = roads,
                None => drop(frame.as_object_mut().unwrap().remove("roads")),
            }
            accept(registry, "studio", stop, frame.to_string().as_bytes());
            let reply = super::super::status(registry, home, None, false).unwrap();
            serde_json::to_value(reply).unwrap()["machines"][0]["roads"].clone()
        };
        let present = |road| serde_json::json!({"projects":{&b: road}});
        assert!(push(None, "peer-id").is_null());
        let first = push(Some(present(good("Plan\u{202e}"))), "peer-id");
        assert!(first.get("old").is_none());
        let road = &first["projects"][&b];
        assert!(road.get("old").is_none());
        // What this core does not know is not shown as something else.
        assert!(road["stages"][0]["kind"].is_null());
        let card = serde_json::json!({"id":a,"title":"Plan","state":"unknown"});
        assert_eq!(road["stages"][0]["cards"][0], card);

        let twice = serde_json::json!({"stages":[{"name":"One","cards":[card, card]}]});
        let half = serde_json::json!({"projects":{"no key": good("Plan")}});
        for (roads, whole, one) in [
            (
                Some(serde_json::json!({"old":"too_large","projects":{}})),
                "too_large",
                "",
            ),
            (
                Some(serde_json::json!({"old":"failed","projects":{}})),
                "failed",
                "",
            ),
            (
                Some(serde_json::json!({"old":"later version","projects":{}})),
                "failed",
                "",
            ),
            (Some(half), "failed", ""),
            (None, "unsupported", ""),
            (
                Some(present(serde_json::json!({"old":"failed","stages":[]}))),
                "",
                "failed",
            ),
            (Some(present(twice)), "", "failed"),
        ] {
            let held = push(roads, "peer-id");
            assert_eq!(held["old"].as_str().unwrap_or_default(), whole);
            let road = &held["projects"][&b];
            assert_eq!(road["old"].as_str().unwrap_or_default(), one);
            assert_eq!(
                road["stages"], first["projects"][&b]["stages"],
                "{whole}{one}"
            );
        }
        let again = push(Some(present(good("New"))), "peer-id");
        assert_eq!(
            again["projects"][&b]["stages"][0]["cards"][0]["title"],
            "New"
        );
        let none = serde_json::json!({"projects":{}});
        assert_eq!(push(Some(none.clone()), "peer-id"), none);
        // Another Mac behind the same alias never shows the stages of the first one.
        push(Some(present(good("First"))), "peer-id");
        assert!(push(None, "second-id").is_null());
    });
}

#[test]
fn a_folder_note_names_the_project_of_a_read_only_link_only() {
    with_peer(|registry, home, stop, mut frame| {
        let key = crate::team::face::sha256_hex(b"/far/shop");
        frame["roads"] =
            serde_json::json!({"projects":{&key:{"stages":[{"name":"One","cards":[]}]}}});
        accept(registry, "studio", stop, frame.to_string().as_bytes());
        for (read_only, name) in [(false, key.as_str()), (true, "/far/shop")] {
            let mut v2 = crate::machines::policy::load_v2(home).unwrap();
            let entry = v2.machines.entry("studio".into()).or_default();
            let note = serde_json::json!({"path": "/far/shop"});
            let note = serde_json::from_value(note).unwrap();
            entry.folders = BTreeMap::from([(PathBuf::from("/shop"), note)]);
            let link = serde_json::json!({"host": "studio.local", "transport": "ssh"});
            entry.read_only = read_only.then(|| serde_json::from_value(link).unwrap());
            crate::machines::policy::save_v2(home, &v2).unwrap();
            let reply = super::super::status(registry, home, None, false).unwrap();
            let reply = serde_json::to_value(reply).unwrap();
            let roads = &reply["machines"][0]["roads"]["projects"];
            assert!(roads.get(name).is_some(), "{read_only}: {roads}");
        }
    });
}

#[test]
fn a_new_address_clears_what_the_old_one_showed() {
    with_peer(|registry, _, stop, mut frame| {
        let add = |host: &str, replace| {
            let add = Request::Machine(MachineReq::AddMachine {
                alias: "mini".into(),
                host: host.into(),
                user: None,
                port: None,
                replace,
            });
            registry.lock().unwrap().handle(add).unwrap();
        };
        add("first.local", false);
        let mut channel = Channel::new(2);
        channel.state = ChannelState::Up;
        let channels = |s: &mut Sessions| s.remote.channels.insert("mini".into(), channel);
        channels(&mut registry.lock().unwrap());
        frame["decisions"] =
            serde_json::json!({"asks": [], "owner_decisions": [], "board_decisions": []});
        frame["roads"] = serde_json::json!({"projects": {}});
        accept(registry, "mini", stop, frame.to_string().as_bytes());
        let held = || {
            let s = registry.lock().unwrap();
            let r = &s.remote;
            (
                r.decisions.contains_key("mini"),
                r.roads.contains_key("mini"),
            )
        };
        assert_eq!(held(), (true, true));
        add("second.local", true);
        assert_eq!(held(), (false, false));
        // The connection to the first Mac is still up.
        accept(registry, "mini", stop, frame.to_string().as_bytes());
        assert_eq!(held(), (false, false));
    });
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

fn asking(id: &str, label: &str, card: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "kind": "claude", "project": "/demo", "cwd": "/demo", "label": label, "state": "running",
        "agent_session_id": null, "agent_version": null, "untested": false, "pid": null,
        "pending": [{
            "id": card, "session_id": id, "scope": "tool", "kind": "permission", "text": "Run ls?", "choices": [],
            "sources": ["hook"], "observed_at": 1, "actionable": true, "reconciled": false, "hook_event_id": null
        }]
    })
}

// One check is one read of the other core, which may be older than the answer.
#[test]
fn an_answered_card_returns_at_the_second_real_change_and_never_for_clocks() {
    with_peer(|registry, _, stop, _| {
        let mut held = Held::default();
        let mut push = |line: serde_json::Value| {
            let line = line.to_string();
            super::accept(registry, "studio", stop, &mut held, line.as_bytes()).unwrap();
        };
        let cards = || -> Vec<String> {
            let s = registry.lock().unwrap();
            let rows = s.remote.cache["studio"].iter();
            rows.flat_map(|r| r.pending.iter().map(|d| d.id.clone()))
                .collect()
        };
        let row = |seq: u64, more: bool, id: &str, label: &str, card: &str| serde_json::json!({"type":"row","seq":seq,"more":more,"row":asking(id, label, card)});
        push(
            serde_json::json!({"type":"sessions","seq":1,"sessions":[asking("a", "1", "card-a"), asking("b", "1", "card-b")]}),
        );
        assert_eq!(cards(), ["card-a", "card-b"]);
        {
            let mut s = registry.lock().unwrap();
            let answered = BTreeMap::from([("card-a".to_string(), Mark::Sent)]);
            s.remote.answered.insert("studio".into(), answered);
            s.remote.cache.get_mut("studio").unwrap()[0].pending.clear();
        }
        let clocks = |at: u64| {
            let s = registry.lock().unwrap();
            assert_eq!(s.remote.cache["studio"][0].attention.last_activity, at);
            s.remote.answered["studio"]["card-a"]
        };
        // Two clock messages waited in the pipe while the answer went out.
        push(serde_json::json!({"type":"clocks","seq":2,"at":{"a":5}}));
        push(serde_json::json!({"type":"clocks","seq":3,"at":{"a":6}}));
        assert_eq!((cards(), clocks(6)), (vec!["card-b".into()], Mark::Sent));
        push(row(4, true, "a", "2", "card-a"));
        assert_eq!(clocks(6), Mark::Sent, "half a check is not shown");
        push(row(5, false, "b", "2", "card-b"));
        push(serde_json::json!({"type":"clocks","seq":6,"at":{"a":7}}));
        assert_eq!((cards(), clocks(7)), (vec!["card-b".into()], Mark::Seen));
        push(row(7, false, "b", "3", "card-b"));
        assert_eq!(cards(), ["card-a", "card-b"], "the other Mac still waits");
    });
}

#[test]
fn a_card_that_came_while_the_machine_file_was_unreadable_shows_at_the_next_clocks() {
    with_peer(|registry, home, stop, _| {
        let mut held = Held::default();
        let mut push = |line: serde_json::Value| {
            let line = line.to_string();
            super::accept(registry, "studio", stop, &mut held, line.as_bytes()).unwrap();
            let s = registry.lock().unwrap();
            let rows = s.remote.cache.get("studio").into_iter().flatten();
            rows.map(|r| r.pending.len()).sum::<usize>()
        };
        let mut quiet = asking("a", "1", "card-a");
        quiet["pending"] = serde_json::json!([]);
        push(serde_json::json!({"type":"sessions","seq":1,"sessions":[quiet]}));
        let path = home.join("machines.json");
        let good = fs::read(&path).unwrap();
        fs::write(&path, "{").unwrap();
        let row = asking("a", "1", "card-a");
        assert_eq!(push(serde_json::json!({"type":"row","seq":2,"row":row})), 0);
        fs::write(&path, good).unwrap();
        assert_eq!(
            push(serde_json::json!({"type":"clocks","seq":3,"at":{}})),
            1
        );
    });
}

/// The end of the connection and the retry step after it (3 before).
fn after(registry: &Mutex<Sessions>, stop: &Stop, lines: &[&str]) -> (End, usize) {
    let hello = r#"{"type":"hello","protocol":3,"version":"0"}"#;
    let mut child = std::process::Command::new("/usr/bin/printf")
        .arg("%s\\n")
        .arg(hello)
        .args(lines)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut step = 3;
    let end = stream(&mut child, registry, "studio", stop, &mut step, &mut false);
    child.wait().unwrap();
    (end, step)
}

#[test]
fn a_gap_ends_the_link_and_only_a_link_that_works_retries_fast() {
    let old = r#"{"type":"sessions","sessions":[]}"#;
    let first = r#"{"type":"sessions","seq":1,"sessions":[]}"#;
    let clocks = r#"{"type":"clocks","seq":2,"at":{}}"#;
    let late = r#"{"type":"clocks","seq":3,"at":{}}"#;
    let unreadable = r#"{"type":"row","seq":2,"row":"new form"}"#;
    let unread_list = r#"{"type":"sessions","seq":1,"sessions":"new form"}"#;
    let peer = r#"{"type":"peer","machine_id":"peer-id","link":null}"#;
    let unread_peer = r#"{"type":"peer","machine_id":"peer-id","link":"new form"}"#;
    let cases: [(&[&str], bool, usize); 9] = [
        (&[], false, 3),
        (&[peer], false, 3),
        (&[old], false, 0),
        (&[first], false, 3),
        (&[first, peer, clocks], false, 0),
        (&[first, late], true, 3),
        (&[first, unreadable, late], true, 3),
        (&[first, unread_peer, clocks], false, 0),
        (&[unread_list, clocks], true, 3),
    ];
    with_peer(|registry, _, stop, _| {
        for (lines, gap, retry) in cases {
            let (end, step) = after(registry, stop, lines);
            let lost = matches!(&end, End::Lost(e) if e.contains("was lost or cannot be read"));
            assert_eq!((lost, step), (gap, retry), "{lines:?}");
            assert!(lost || matches!(end, End::Closed(_)), "{lines:?}");
        }
    });
}

#[test]
fn a_link_without_a_list_or_without_a_byte_ends_but_sleep_does_not_count() {
    let start = std::time::Instant::now();
    let none = Held::default();
    let old = Held {
        listed: true,
        ..Held::default()
    };
    let numbered = Held {
        listed: true,
        seq: 1,
        ..Held::default()
    };
    // The milliseconds until the link ends, in passes of 250.
    let ends = |held: &Held, heard: fn(u32) -> bool| {
        let mut waits = Waits::default();
        (0..=4 * 3600).find_map(|pass: u32| {
            let at = Duration::from_millis(250) * pass;
            let ended = waits.pass(start + at, heard(pass), held).is_err();
            ended.then_some(at.as_millis())
        })
    };
    assert_eq!(ends(&none, |_| false), Some(60_250));
    assert_eq!(ends(&none, |_| true), Some(60_250), "bytes, but no list");
    assert_eq!(ends(&old, |_| false), None);
    assert_eq!(ends(&numbered, |_| false), Some(90_250));
    assert_eq!(ends(&numbered, |_| true), None);
    assert_eq!(ends(&numbered, |pass| pass == 361), Some(180_500));
    // A clock that counts an hour of sleep.
    let mut waits = Waits::default();
    assert!(waits.pass(start, false, &numbered).is_ok());
    let hour = start + Duration::from_secs(3600);
    assert!(waits.pass(hour, false, &numbered).is_ok());
    assert!(
        waits
            .pass(hour + Duration::from_secs(1), false, &none)
            .is_ok()
    );
}

#[test]
fn a_rider_skips_the_settings_only_when_the_control_socket_is_there() {
    // A short folder: a socket's path holds 103 bytes.
    let home = std::env::temp_dir().join(format!("ns-pin-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let settings = r#"{"machines":{"box":{"host":"box.lan"}}}"#;
    fs::write(home.join("settings.json"), settings).unwrap();
    let path = home.join("0");
    let text = |own| -> String {
        let args = super::remote_argv(&home, "box", Some((&path, own))).unwrap();
        let args: Vec<_> = args.iter().map(|a| a.to_str().unwrap()).collect();
        args.join(" ")
    };
    // The vector that connects by itself, with the user's settings.
    let alone = format!(
        "-o HostName=box.lan -o BatchMode=yes -o ConnectTimeout=3 -o StrictHostKeyChecking=yes -o ControlMaster=no -o ControlPath={} -- box {}",
        path.display(),
        super::remote_command(false)
    );
    assert_eq!(text(false), alone);
    fs::write(&path, "").unwrap();
    assert_eq!(text(false), alone, "a file is no socket");
    fs::remove_file(&path).unwrap();
    let socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
    // They come first: ssh keeps the first value of an option.
    assert_eq!(
        text(false),
        format!("-F none -o ProxyCommand=/usr/bin/false -o SendEnv=LANG -o SendEnv=LC_* {alone}")
    );
    let master = text(true);
    assert!(!master.contains("-F ") && !master.contains("ProxyCommand"));
    drop(socket);
    let _ = fs::remove_dir_all(&home);
}

/// Ends what `riders_read_no_settings_and_a_dead_master_gets_no_connection` started, also when an assertion fails.
struct Throwaway(PathBuf, Vec<std::process::Child>);
impl Drop for Throwaway {
    fn drop(&mut self) {
        for child in &mut self.1 {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The real ssh against a throwaway sshd on 127.0.0.1 with its own keys and settings (never ~/.ssh). The forced command
/// answers for the relay, so nothing of this Mac's own Nunchiro runs, and HOME keeps its start files out of the shell.
#[test]
fn riders_read_no_settings_and_a_dead_master_gets_no_connection() {
    use std::process::{Command, Stdio};
    let home = std::env::temp_dir().join(format!("ns-ride-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let mut started = Throwaway(home.clone(), vec![]);
    let at = home.display();
    let script = |name: &str, text: &str| {
        fs::write(home.join(name), format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(home.join(name), fs::Permissions::from_mode(0o700)).unwrap();
    };
    let count = |name: &str, line: &str| {
        let text = fs::read_to_string(home.join(name)).unwrap_or_default();
        text.lines().filter(|l| l.contains(line)).count()
    };
    let wait = |what: &str, ready: &dyn Fn() -> bool| {
        for _ in 0..200 {
            if ready() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("no {what} in 10 s");
    };
    for key in ["host", "user"] {
        let made = Command::new("/usr/bin/ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(home.join(key))
            .status();
        assert!(made.unwrap().success());
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let public = fs::read_to_string(home.join("host.pub")).unwrap();
    fs::write(home.join("known"), format!("[127.0.0.1]:{port} {public}")).unwrap();
    script(
        "relay",
        "case $SSH_ORIGINAL_COMMAND in *--stream*) exec cat >/dev/null ;; esac\ncat >/dev/null\necho '{\"Ok\":{\"type\":\"ack\"}}'",
    );
    fs::write(
        home.join("sshd_config"),
        format!(
            "ListenAddress 127.0.0.1\nPort {port}\nHostKey {at}/host\nPidFile none\nAuthorizedKeysFile {at}/user.pub\n\
             StrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
             LogLevel VERBOSE\nSetEnv HOME={at}\nForceCommand {at}/relay\n"
        ),
    )
    .unwrap();
    // The user's settings: one line of `runs` for each ssh that reads them.
    fs::write(
        home.join("ssh_config"),
        format!(
            "IdentityFile {at}/user\nIdentitiesOnly yes\nIdentityAgent none\nUserKnownHostsFile {at}/known\n\
             GlobalKnownHostsFile /dev/null\nMatch exec \"echo read >> {at}/runs\"\n  ServerAliveInterval 15\n"
        ),
    )
    .unwrap();
    // The last `-F` wins, so a vector with its own one leaves these settings out as it leaves out ~/.ssh/config.
    script(
        "ssh",
        &format!("exec /usr/bin/ssh -F {at}/ssh_config \"$@\""),
    );
    fs::write(
        home.join("settings.json"),
        format!(r#"{{"machines":{{"box":{{"host":"127.0.0.1","port":{port}}}}}}}"#),
    )
    .unwrap();
    unsafe { std::env::set_var("NUNCHIRO_SSH", home.join("ssh")) };
    let sshd = Command::new("/usr/sbin/sshd")
        .arg("-D")
        .arg("-f")
        .arg(home.join("sshd_config"))
        .arg("-E")
        .arg(home.join("log"))
        .stdin(Stdio::null())
        .spawn();
    started.1.push(sshd.unwrap());
    wait("sshd", &|| count("log", "Server listening on") > 0);

    let path = super::control_path(&home, 0).unwrap();
    let master = Command::new(home.join("ssh"))
        .args(super::remote_argv(&home, "box", Some((&path, true))).unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    started.1.push(master.unwrap());
    wait("control socket", &|| path.exists());
    let ride = || {
        let list = Request::Session(crate::api::SessionReq::List);
        crate::machines::send(&home, "box", list, Some(&path))
    };
    let seen = || (count("runs", "read"), count("log", "Connection from"));
    for _ in 0..10 {
        assert!(matches!(ride(), Ok(crate::api::Reply::Ack)));
    }
    assert_eq!(seen(), (1, 1), "(settings read, connections)");

    // A killed master leaves its socket: an error, and `poll_watches` needs this prefix to keep the terminal.
    let mut master = started.1.pop().unwrap();
    master.kill().unwrap();
    master.wait().unwrap();
    assert!(path.exists());
    let error = ride().unwrap_err();
    assert!(error.starts_with("machine box: SSH "), "{error}");
    assert_eq!(seen(), (1, 1), "a dead master: {error}");

    // No socket: the rider connects by itself with the user's settings, as before.
    fs::remove_file(&path).unwrap();
    assert!(matches!(ride(), Ok(crate::api::Reply::Ack)));
    assert_eq!(seen(), (2, 2));
}
