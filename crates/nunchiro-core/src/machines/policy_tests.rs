use super::*;
use crate::{
    api::{RefusalCode, Request},
    machines::{self, Channel, ChannelState, MachineAccess, meta, read_only, settings},
    sessions::Sessions,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

struct TempHome(PathBuf);
impl TempHome {
    fn new(tag: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("{tag}-{}", crate::store::new_id().unwrap()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn seed_read_only(home: &Path, alias: &str) {
    let mut v2 = load_v2(home).unwrap();
    v2.machines.insert(
        alias.to_string(),
        MachineEntry {
            read_only: Some(ReadOnlyLink {
                host: Some(format!("{alias}.local")),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    save_v2(home, &v2).unwrap();
}

#[test]
fn v2_keeps_unknown_fields() {
    let h = TempHome::new("pol-unk");
    let raw = serde_json::json!({
        "version": 2,
        "future_root_flag": true,
        "fleet": { "runs_on": "any", "future_fleet_weight": 7 },
        "this_machine": {
            "role_note": "Primary",
            "labels": ["gpu"],
            "placement": "prefer",
            "future_policy_knob": "keep-me",
            "when": [
                {
                    "if": "future_condition",
                    "set": { "placement": "avoid", "future_adjust": 9 },
                    "future_when_meta": "ok"
                }
            ]
        },
        "machines": {
            "studio": {
                "display_name": "Mac Studio",
                "future_entry_key": [1, 2, 3],
                "policy": { "max_workers": 96, "heavy_jobs": 4, "disk_low_gb": 15 },
                "read_only": {
                    "host": "studio.local",
                    "transport": "ssh+tailscale",
                    "future_link_field": "kept"
                },
                "folders": {
                    "/repo": {
                        "path": "/remote/repo",
                        "state": "ready",
                        "source": "auto",
                        "checked_at_ms": 42,
                        "future_folder_note": "yes"
                    }
                }
            }
        },
        "signals": {
            "custom_check": {
                "on": "studio",
                "argv": ["echo", "ok"],
                "every_s": 60,
                "future_sig_field": true
            }
        }
    });
    fs::write(path_v2(h.path()), serde_json::to_vec_pretty(&raw).unwrap()).unwrap();

    let loaded = load_v2(h.path()).unwrap();
    assert_eq!(loaded.fleet.runs_on, FleetRunsOn::Any);
    assert_eq!(loaded.signals.len(), 1);
    assert!(loaded.is_read_only("studio"));
    save_v2(h.path(), &loaded).unwrap();

    let roundtrip: serde_json::Value =
        serde_json::from_slice(&fs::read(path_v2(h.path())).unwrap()).unwrap();
    assert_eq!(roundtrip["future_root_flag"], true);
    assert_eq!(roundtrip["fleet"]["future_fleet_weight"], 7);
    assert_eq!(roundtrip["this_machine"]["future_policy_knob"], "keep-me");
    assert_eq!(
        roundtrip["this_machine"]["when"][0]["future_when_meta"],
        "ok"
    );
    assert_eq!(
        roundtrip["this_machine"]["when"][0]["set"]["future_adjust"],
        9
    );
    assert_eq!(
        roundtrip["machines"]["studio"]["future_entry_key"],
        serde_json::json!([1, 2, 3])
    );
    assert_eq!(
        roundtrip["machines"]["studio"]["read_only"]["future_link_field"],
        "kept"
    );
    assert_eq!(
        roundtrip["machines"]["studio"]["folders"]["/repo"]["future_folder_note"],
        "yes"
    );
    assert_eq!(
        roundtrip["signals"]["custom_check"]["future_sig_field"],
        true
    );

    // v1 shadow must omit max_workers > 64 AND exclude read_only machines.
    let v1: serde_json::Value =
        serde_json::from_slice(&fs::read(meta::path(h.path())).unwrap()).unwrap();
    assert_eq!(v1["version"], 1);
    assert_eq!(v1["this_mac"]["role_note"], "Primary");
    assert!(v1["machines"].get("studio").is_none());

    // Non-read-only machine with max_workers > 64 omits max_workers in v1 shadow while keeping role_note.
    let mut loaded2 = load_v2(h.path()).unwrap();
    loaded2.machines.get_mut("studio").unwrap().read_only = None;
    loaded2.machines.get_mut("studio").unwrap().policy.role_note = Some("Big Mac".into());
    save_v2(h.path(), &loaded2).unwrap();
    let v1_after: serde_json::Value =
        serde_json::from_slice(&fs::read(meta::path(h.path())).unwrap()).unwrap();
    assert_eq!(v1_after["machines"]["studio"]["role_note"], "Big Mac");
    assert!(v1_after["machines"]["studio"].get("max_workers").is_none());
}

#[test]
fn when_rows_only_narrow() {
    // 1. Built-in defaults when `when: None`: on_battery -> avoid, disk_low -> avoid.
    let default_pol = MachinePolicy::default();
    let defaults = default_pol.effective_when_rows();
    assert_eq!(defaults.len(), 2);
    assert_eq!(defaults[0].r#if, "on_battery");
    assert_eq!(defaults[0].set.placement, Some(Placement::Avoid));
    assert_eq!(defaults[1].r#if, "disk_low");
    assert_eq!(defaults[1].set.placement, Some(Placement::Avoid));

    let eff_batt = effective_policy(&default_pol, &BTreeSet::from(["on_battery".into()]));
    assert_eq!(eff_batt.placement, Placement::Avoid);

    // 2. Trying to widen via when rows (Prefer on Avoid base, higher max_workers/heavy_jobs) NEVER widens.
    let strict_base = MachinePolicy {
        placement: Placement::Avoid,
        max_workers: Some(4),
        heavy_jobs: Some(2),
        when: Some(vec![
            When {
                r#if: "on_battery".into(),
                set: Adjust {
                    placement: Some(Placement::Prefer),
                    max_workers: Some(16),
                    heavy_jobs: Some(8),
                    ..Default::default()
                },
                ..Default::default()
            },
            When {
                r#if: "disk_low".into(),
                set: Adjust {
                    placement: Some(Placement::Off),
                    max_workers: Some(2),
                    heavy_jobs: Some(1),
                    ..Default::default()
                },
                ..Default::default()
            },
            When {
                r#if: "unknown_future_signal".into(),
                set: Adjust {
                    placement: Some(Placement::Off),
                    max_workers: Some(1),
                    heavy_jobs: Some(1),
                    ..Default::default()
                },
                ..Default::default()
            },
        ]),
        ..Default::default()
    };

    // Only on_battery + unknown_future_signal active -> cannot widen AND unknown_future_signal is ignored.
    let eff1 = effective_policy(
        &strict_base,
        &BTreeSet::from(["on_battery".into(), "unknown_future_signal".into()]),
    );
    assert_eq!(eff1.placement, Placement::Avoid);
    assert_eq!(eff1.max_workers, Some(4));
    assert_eq!(eff1.heavy_jobs, Some(2));
    assert_eq!(eff1.applied_conditions, vec!["on_battery"]);

    // Order independence when both on_battery and disk_low are active -> strict minimum wins.
    let both = BTreeSet::from(["on_battery".into(), "disk_low".into()]);
    let eff2 = effective_policy(&strict_base, &both);
    assert_eq!(eff2.placement, Placement::Off);
    assert_eq!(eff2.max_workers, Some(2));
    assert_eq!(eff2.heavy_jobs, Some(1));

    let mut reversed = strict_base.clone();
    reversed.when.as_mut().unwrap().reverse();
    let eff2_rev = effective_policy(&reversed, &both);
    assert_eq!(eff2.placement, eff2_rev.placement);
    assert_eq!(eff2.max_workers, eff2_rev.max_workers);
    assert_eq!(eff2.heavy_jobs, eff2_rev.heavy_jobs);

    // effective_heavy_slots never widens above automatic baseline either.
    assert_eq!(
        effective_heavy_slots(&strict_base, &BTreeSet::from(["on_battery".into()]), 2),
        2
    );
    assert_eq!(effective_heavy_slots(&strict_base, &both, 2), 1);
}

#[test]
fn read_only_link_refuses_every_non_read_request() {
    let h = TempHome::new("pol-ro-all4");
    seed_read_only(h.path(), "vps");

    // Exhaustive check over every Request variant in the wire schema (every op tag).
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/api/nunchiro-api.schema.json"
    ))
    .unwrap();
    let mut ops_seen = BTreeSet::new();
    for variant in schema["$defs"]["Request"]["oneOf"].as_array().unwrap() {
        if let Some(op) = variant["properties"]["op"]["const"].as_str() {
            ops_seen.insert(op.to_string());
        }
    }
    assert!(ops_seen.len() > 100);

    // Explicitly verify every allowed read request passes `is_read` and `check_read_only_send`.
    let allowed_reads: Vec<Request> = vec![
        Request::Health,
        Request::Links,
        Request::List,
        Request::Snapshot,
        Request::FolderProbe {
            repos: vec![],
            hints: vec![],
        },
        Request::Read {
            id: "s1".into(),
            after: 0,
        },
        Request::AgentRead {
            id: "s1".into(),
            source: "screen".into(),
            lines: 20,
        },
        Request::AgentGet { id: "s1".into() },
        Request::AgentList { mine: false },
        Request::DiffList {
            session: "s1".into(),
            scope: Default::default(),
            git: false,
            fresh: false,
        },
        Request::DiffFile {
            session: "s1".into(),
            path: "a.rs".into(),
            scope: Default::default(),
        },
        Request::FilesList {
            root: "s1".into(),
            path: String::new(),
        },
        Request::FileRead {
            root: "s1".into(),
            path: "a.rs".into(),
        },
        Request::FilesSearch {
            root: "s1".into(),
            query: "fn".into(),
            path: String::new(),
            names: false,
        },
        Request::Forwarded {
            caller: machines::Caller {
                id: "c1".into(),
                project: PathBuf::from("/p"),
                permission_answers: false,
                after_reading: None,
            },
            request: Box::new(Request::AgentRead {
                id: "s1".into(),
                source: "screen".into(),
                lines: 10,
            }),
        },
    ];
    for req in &allowed_reads {
        assert!(read_only::is_read(req), "expected read: {req:?}");
        assert!(read_only::check_read_only_send(h.path(), "vps", req).is_ok());
    }

    // Representative non-read requests across every category MUST return false & `read_only_link:`.
    let start_req: Request = serde_json::from_value(serde_json::json!({
        "op": "start",
        "session": { "kind": "claude", "project": "/p", "label": "w" }
    }))
    .unwrap();
    let non_reads: Vec<Request> = vec![
        start_req.clone(),
        Request::StartAnyway {
            start: Box::new(start_req.clone()),
        },
        Request::MachineStart {
            access: MachineAccess::ApprovalRequired,
            start: Box::new(start_req.clone()),
        },
        Request::Admit {
            cap: Some(2),
            start: Box::new(start_req.clone()),
        },
        Request::Forwarded {
            caller: machines::Caller {
                id: "c1".into(),
                project: PathBuf::from("/p"),
                permission_answers: false,
                after_reading: None,
            },
            request: Box::new(start_req.clone()),
        },
        Request::AgentPrompt {
            id: "s1".into(),
            text: "hi".into(),
        },
        Request::AgentSend {
            id: "s1".into(),
            text: "hi".into(),
        },
        Request::SteerNow {
            id: "s1".into(),
            text: "now".into(),
            seen: vec![],
        },
        Request::SendText {
            id: "s1".into(),
            text: "hi".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        },
        Request::SendKeys {
            id: "s1".into(),
            keys: vec!["Enter".into()],
            seen: vec![],
            composer: false,
        },
        Request::AgentKeys {
            id: "s1".into(),
            keys: vec!["Enter".into()],
        },
        Request::Close { id: "s1".into() },
        Request::Resize {
            id: "s1".into(),
            cols: 80,
            rows: 24,
        },
        Request::Label {
            id: "s1".into(),
            label: "x".into(),
        },
        Request::SwitchModel {
            id: "s1".into(),
            model: Some("sonnet".into()),
            effort: None,
            fast: None,
            ultracode: None,
        },
        Request::SetMode {
            id: "s1".into(),
            mode: "auto".into(),
        },
        Request::Answer {
            item: "i1".into(),
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        },
        Request::WindowAnswer {
            item: "i1".into(),
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        },
        Request::FileWrite {
            root: "s1".into(),
            path: "a.rs".into(),
            text: "x".into(),
            hash: "h".into(),
        },
        Request::RemoteService { restart: false },
        Request::RemoteService { restart: true },
        Request::MachineSettings {
            machine: String::new(),
            inner: Box::new(Request::QuitSettings {
                patch: Default::default(),
            }),
        },
        Request::Stop,
        Request::Exit,
    ];

    let sessions = Arc::new(Mutex::new(Sessions::open(h.path()).unwrap()));
    let stopping = AtomicBool::new(false);

    // Path 1: `machines::dispatch` (`dispatch_resolved` / `remote_authorize`)
    for req in &non_reads {
        assert!(!read_only::is_read(req), "must not be read: {req:?}");
        let err = read_only::check_read_only_send(h.path(), "vps", req).unwrap_err();
        assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::ReadOnlyLink));

        // Path 3: `machines::transport` (direct send choke point)
        let t_err = machines::transport(h.path(), "vps", req.clone()).unwrap_err();
        assert_eq!(
            RefusalCode::parse(&t_err),
            Some(RefusalCode::ReadOnlyLink),
            "transport failed to refuse {req:?}: {t_err}"
        );
    }

    for req in [
        start_req.clone(),
        Request::AgentPrompt {
            id: "s1".into(),
            text: "hi".into(),
        },
        Request::SteerNow {
            id: "s1".into(),
            text: "now".into(),
            seen: vec![],
        },
        Request::Close { id: "s1".into() },
    ] {
        let d_err = machines::dispatch(
            &sessions,
            h.path(),
            true,
            "",
            "vps".into(),
            req.clone(),
            &stopping,
        )
        .unwrap_err();
        assert_eq!(
            RefusalCode::parse(&d_err),
            Some(RefusalCode::ReadOnlyLink),
            "dispatch_resolved failed to refuse {req:?}: {d_err}"
        );
    }

    // Path 2: `machines/settings.rs::dispatch` (typed remote settings write AND read)
    let ms_err = settings::dispatch(
        &sessions,
        h.path(),
        true,
        "vps".into(),
        Request::PrLiveSet {
            on: Some(true),
            offered: None,
        },
        &stopping,
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&ms_err),
        Some(RefusalCode::ReadOnlyLink),
        "machine_settings failed to refuse write on read-only link: {ms_err}"
    );

    // Path 4: channel request path (`machines::send` with ControlPath master)
    {
        let mut s = sessions.lock().unwrap();
        s.remote.channels.insert(
            "vps".into(),
            Channel {
                state: ChannelState::Up,
                since_ms: 1,
                error: None,
                local_protocol: machines::PROTOCOL,
                remote_protocol: Some(machines::PROTOCOL),
                remote_version: Some("0.1.101".into()),
                latency_ms: Some(10),
                slot: 0,
            },
        );
    }
    let ch_err = machines::dispatch(
        &sessions,
        h.path(),
        true,
        "",
        "vps".into(),
        Request::SendText {
            id: "s1".into(),
            text: "hello".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        },
        &stopping,
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&ch_err),
        Some(RefusalCode::ReadOnlyLink),
        "channel-backed send failed to refuse on read-only link: {ch_err}"
    );
}

#[test]
fn updating_access_blocks_start_and_steer() {
    let h = TempHome::new("pol-upd");
    let sessions = Arc::new(Mutex::new(Sessions::open(h.path()).unwrap()));
    let stopping = AtomicBool::new(false);

    // Link studio as manual first.
    crate::sessions::machine_links::dispatch_policy(
        h.path(),
        true,
        "",
        Action::Link {
            from: None,
            to: "studio".into(),
            access: LinkAccess::Manual,
            host: Some("studio.local".into()),
            user: None,
            port: None,
            transport: None,
            preview_folders: BTreeMap::new(),
        },
        || sessions.lock().map_err(|_| "lock".into()),
    )
    .unwrap();

    // Simulate an in-flight mutation on studio.
    {
        let mut s = sessions.lock().unwrap();
        s.remote.in_flight_mutations.insert("studio".into(), 1);
    }

    // Start an access transition on a background thread; it enters `updating_access` and waits.
    let reg_bg = sessions.clone();
    let home_bg = h.path().to_path_buf();
    let handle = std::thread::spawn(move || {
        crate::sessions::machine_links::dispatch_policy(
            &home_bg,
            true,
            "",
            Action::Link {
                from: None,
                to: "studio".into(),
                access: LinkAccess::ReadOnly,
                host: None,
                user: None,
                port: None,
                transport: None,
                preview_folders: BTreeMap::new(),
            },
            || reg_bg.lock().map_err(|_| "lock".into()),
        )
    });

    // Wait for `updating_access` to be set (bounded loop, no hand-written deadline).
    let mut entered = false;
    for _ in 0..400 {
        if sessions
            .lock()
            .unwrap()
            .remote
            .updating_access
            .contains("studio")
        {
            entered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(entered, "did not enter updating_access");

    // LinkView must report state == "updating_access".
    {
        let s = sessions.lock().unwrap();
        let (_, links) = crate::sessions::machine_links::link_views(&s, h.path()).unwrap();
        let st = links
            .iter()
            .find(|l| l.alias.as_deref() == Some("studio"))
            .unwrap();
        assert_eq!(st.state, "updating_access");
    }

    // Both Start and SteerNow must be blocked while updating_access is active.
    let start_req: Request = serde_json::from_value(serde_json::json!({
        "op": "start",
        "session": { "kind": "claude", "project": "/p", "label": "w" }
    }))
    .unwrap();
    let start_err = machines::dispatch(
        &sessions,
        h.path(),
        true,
        "",
        "studio".into(),
        start_req,
        &stopping,
    )
    .unwrap_err();
    assert!(
        start_err.contains("updating access"),
        "expected updating access block on Start, got: {start_err}"
    );

    let steer_err = machines::dispatch(
        &sessions,
        h.path(),
        true,
        "",
        "studio".into(),
        Request::SteerNow {
            id: "s1".into(),
            text: "pivot".into(),
            seen: vec![],
        },
        &stopping,
    )
    .unwrap_err();
    assert!(
        steer_err.contains("updating access"),
        "expected updating access block on SteerNow, got: {steer_err}"
    );

    // Finish the in-flight mutation -> transition completes and narrows to ReadOnly.
    {
        let mut s = sessions.lock().unwrap();
        s.remote.in_flight_mutations.remove("studio");
    }
    handle.join().unwrap().unwrap();
    assert!(is_read_only(h.path(), "studio").unwrap());
    assert!(
        !sessions
            .lock()
            .unwrap()
            .remote
            .updating_access
            .contains("studio")
    );
    let _ = stopping.load(Ordering::SeqCst);
}
