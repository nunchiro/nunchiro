use super::*;
use crate::{
    api::{
        AgentKind, RefusalCode,
        refusal::{classify_remote_start_error, is_definite_pre_side_effect_refusal},
    },
    caps::{Reach, WebReach},
    machines::{
        PROTOCOL, health,
        policy::{Adjust, FleetRunsOn, LinkAccess, MachinePolicy, MetaFileV2, Placement, When},
    },
    sessions::Sessions,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const NOW_MS: u64 = 1_750_000_000_000;

fn snap(
    alias: &str,
    active: u32,
    starting: u32,
    suggested: u32,
    owner_max: Option<u32>,
) -> health::Snapshot {
    health::Snapshot {
        v: health::SCHEMA_VERSION,
        at_ms: NOW_MS - 5_000,
        machine: health::MachineIdentity {
            id: format!("id-{alias}"),
            name: alias.to_string(),
            form: "desktop".into(),
            os: "macos".into(),
            os_version: "15.0".into(),
            arch: "arm64".into(),
            nunchiro: "0.1.101".into(),
            protocol: PROTOCOL,
        },
        hw: health::Hardware {
            cores: 10,
            ram_gb: Some(32),
        },
        capacity: health::Capacity {
            limit: 256,
            limit_reason: "pty".into(),
            owner_max,
            suggested,
            active,
            starting,
            held: 0,
        },
        heavy: health::Heavy {
            slots: 2,
            source: "auto".into(),
            running: 0,
            waiting: 0,
        },
        health: health::SystemHealth {
            memory: health::MemoryHealth {
                level: "normal".into(),
                free_pct: Some(50),
            },
            cpu: health::CpuHealth {
                load1: Some(1.0),
                idle_cores: Some(8.0),
            },
            disk: vec![health::DiskHealth {
                role: "state".into(),
                free_gb: Some(100),
                total_gb: Some(512),
                level: "normal".into(),
            }],
            power: Some(health::PowerHealth {
                source: "ac".into(),
                pct: Some(100),
                low_power: Some(false),
            }),
            signals: BTreeMap::new(),
        },
        provides: vec![
            "os:macos".into(),
            "arch:arm64".into(),
            "agent:claude".into(),
        ],
        accepts: health::Accepts {
            new_workers: true,
            reasons: vec![],
        },
        pools: vec![],
    }
}

fn facts_local(h: health::Snapshot) -> MachineFacts {
    MachineFacts {
        machine: MachineRef::Local,
        reachability: Reachability::Online,
        protocol: Some(PROTOCOL),
        access: LinkAccess::FullAccess,
        active: h.capacity.active,
        starting: h.capacity.starting,
        health: Some(h),
        last_error: None,
    }
}

fn facts_peer(alias: &str, access: LinkAccess, h: health::Snapshot) -> MachineFacts {
    MachineFacts {
        machine: MachineRef::alias(alias),
        reachability: Reachability::Online,
        protocol: Some(PROTOCOL),
        access,
        active: h.capacity.active,
        starting: h.capacity.starting,
        health: Some(h),
        last_error: None,
    }
}

fn ready_folder(path: &str) -> ProjectFolder {
    ProjectFolder {
        path: Some(PathBuf::from(path)),
        state: "ready".into(),
        source: "owner".into(),
        checked_at_ms: NOW_MS,
    }
}

fn base_fleet(machines: Vec<MachineFacts>) -> FleetSnapshot {
    FleetSnapshot {
        now_ms: NOW_MS,
        allow_full_access: true,
        routes: BTreeMap::new(),
        machines,
    }
}

fn base_places(peers: &[&str]) -> ProjectPlaces {
    let mut on = BTreeMap::new();
    for p in peers {
        on.insert((*p).to_string(), ready_folder(&format!("/remote/{p}/repo")));
    }
    ProjectPlaces {
        project: PathBuf::from("/local/repo"),
        repo: Some("github.com/org/repo".into()),
        runs_on: RunsOn::Default,
        needs: vec![],
        on,
        local_ready: true,
    }
}

fn base_ask<'a>(class: SeatClass, target: Target, needs: &'a [String]) -> Ask<'a> {
    Ask {
        class,
        kind: AgentKind::Claude,
        mode: PermissionMode::Manual,
        project: Path::new("/local/repo"),
        target,
        needs,
        continues: None,
    }
}

fn set_policy(v2: &mut MetaFileV2, alias: Option<&str>, pol: MachinePolicy) {
    match alias {
        None => v2.this_machine = pol,
        Some(a) => {
            v2.machines.entry(a.to_string()).or_default().policy = pol;
        }
    }
}

fn fixture_session(id: &str, project: &str) -> crate::api::Session {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "kind": "claude",
        "project": project,
        "cwd": project,
        "label": id,
        "state": "running",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
    }))
    .unwrap()
}

// =========================================================================
// Mandatory Named Tests 1..3: Single Core Predicate `local_only(class)`
// =========================================================================

#[test]
fn home_seat_is_never_placed_remotely() {
    assert!(local_only(SeatClass::HomeBot));
    assert!(local_only(SeatClass::ChiefOfStaff));
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    set_policy(
        &mut v2,
        None,
        MachinePolicy {
            placement: Placement::Off,
            ..Default::default()
        },
    );
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer(
            "studio",
            LinkAccess::FullAccess,
            snap("studio", 0, 0, 32, None),
        ),
    ]);
    let mut places = base_places(&["studio"]);
    places.runs_on = RunsOn::Machine {
        alias: "studio".into(),
    };

    // Unset / auto target on HomeBot or ChiefOfStaff stays on This Mac even if project is pinned to studio & local is Off.
    for class in [SeatClass::HomeBot, SeatClass::ChiefOfStaff] {
        let d_unset = place(&base_ask(class, Target::Unset, &[]), &fleet, &v2, &places).unwrap();
        assert_eq!(d_unset.machine, MachineRef::Local);
        assert_eq!(d_unset.rule, "local_only");

        let d_auto = place(&base_ask(class, Target::Any, &[]), &fleet, &v2, &places).unwrap();
        assert_eq!(d_auto.machine, MachineRef::Local);
        assert_eq!(d_auto.rule, "local_only");

        // Explicitly naming another machine fails closed with `local_only`.
        let err = place(
            &base_ask(
                class,
                Target::Machine {
                    alias: "studio".into(),
                },
                &[],
            ),
            &fleet,
            &v2,
            &places,
        )
        .unwrap_err();
        assert_eq!(err.code, RefusalCode::LocalOnly);
    }
}

#[test]
fn lead_is_never_placed_remotely() {
    assert!(local_only(SeatClass::Lead));
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let fleet = base_fleet(vec![
        facts_local(snap("local", 2, 0, 4, Some(2))),
        facts_peer(
            "studio",
            LinkAccess::FullAccess,
            snap("studio", 0, 0, 32, None),
        ),
    ]);
    let mut places = base_places(&["studio"]);
    places.runs_on = RunsOn::Machine {
        alias: "studio".into(),
    };

    let dec = place(
        &base_ask(SeatClass::Lead, Target::Unset, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::Local);
    assert_eq!(dec.rule, "local_only");

    let err = place(
        &base_ask(
            SeatClass::Lead,
            Target::Machine {
                alias: "studio".into(),
            },
            &[],
        ),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::LocalOnly);
    assert!(err.format_wire().starts_with("local_only: "));
}

#[test]
fn hands_seat_is_never_placed_remotely() {
    assert!(local_only(SeatClass::Hands));
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-hands-local-only-{}",
        crate::store::new_id().unwrap()
    ));
    let local_proj = dir.join("work");
    let remote_proj = dir.join("remote-work");
    std::fs::create_dir_all(&local_proj).unwrap();
    std::fs::create_dir_all(&remote_proj).unwrap();
    let local_proj = std::fs::canonicalize(&local_proj).unwrap();
    let remote_proj = std::fs::canonicalize(&remote_proj).unwrap();

    let mut sessions = Sessions::open(&dir).unwrap();
    sessions
        .handle(crate::api::Request::QuitSettings {
            patch: crate::api::LifetimePatch {
                features: Some([("life.reach".into(), serde_json::json!("on"))].into()),
                ..Default::default()
            },
        })
        .unwrap();
    sessions
        .handle(crate::api::Request::Machine(
            crate::api::MachineReq::AddMachine {
                alias: "studio".into(),
                host: "studio.local".into(),
                user: None,
                port: None,
                replace: false,
            },
        ))
        .unwrap();
    sessions
        .handle(crate::api::Request::Machine(
            crate::api::MachineReq::MachineSet {
                alias: "studio".into(),
                access: Some(crate::machines::MachineAccess::FullAccess),
                projects: Some(BTreeMap::from([(local_proj.clone(), remote_proj.clone())])),
            },
        ))
        .unwrap();

    // 1. Real Hands start request (`HANDS_ARG`) classifies as SeatClass::Hands via the single
    //    core predicate, strips `--nunchiro-hands` in Launch, derives `reach.hands == true`, and
    //    is refused on every remote placement / remote_authorize path.
    let mut hands_start = crate::api::StartSession {
        kind: AgentKind::Claude,
        project: local_proj.clone(),
        worktree: false,
        label: "hands-seat".into(),
        args: vec![crate::api::HANDS_ARG.into()],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    };
    let start_class =
        crate::sessions::placement::classify_start_seat(&sessions, &dir, None, &hands_start);
    assert_eq!(start_class, SeatClass::Hands);
    assert!(local_only(start_class));

    let remote_start_err =
        crate::sessions::placement::check_start_may_remote(&sessions, &dir, None, &hands_start)
            .unwrap_err();
    assert!(
        remote_start_err.starts_with("local_only: "),
        "expected local_only refusal for Hands start, got: {remote_start_err}"
    );

    let owner_remote_req = crate::api::Request::Session(crate::api::SessionReq::Start {
        session: hands_start.clone(),
        folder: None,
        env: BTreeMap::new(),
        receipt: Some("rcpt-hands-1".into()),
    });
    let auth_err = sessions
        .remote_authorize(None, "studio", Some(4), &owner_remote_req)
        .unwrap_err();
    assert!(
        auth_err.starts_with("local_only: "),
        "remote_authorize must refuse Hands start with local_only:, got: {auth_err}"
    );

    // Owner launch derives `reach.hands == true` and strips HANDS_ARG; non-owner child cannot self-escalate.
    let mut owner_launch = sessions.launch(hands_start.clone()).owner_terminal();
    owner_launch.take_no_mcp_arg();
    assert!(
        !owner_launch
            .start_args()
            .iter()
            .any(|a| a == crate::api::HANDS_ARG),
        "HANDS_ARG must be consumed internally and never passed to the agent"
    );
    let derived = sessions
        .derive_start_reach(&owner_launch, None)
        .unwrap()
        .expect("owner Hands launch must derive Reach");
    assert!(
        derived.hands,
        "owner Hands launch must record reach.hands = true"
    );

    let mut non_owner_launch = sessions.launch(hands_start.clone());
    non_owner_launch.take_no_mcp_arg();
    assert!(
        sessions
            .derive_start_reach(&non_owner_launch, None)
            .is_err(),
        "non-owner launch must not self-escalate reach.hands"
    );

    // 2. Real persisted Hands seat (bot with `reach.hands == true`): classified as SeatClass::Hands,
    //    refused remote forwarding, refused remote resume, and kept on Local by `plan_start` & `place()`.
    let mut hands_meta = fixture_session("seat-hands-1", &local_proj.to_string_lossy());
    hands_meta.state = crate::api::SessionState::Closed;
    hands_meta.agent_session_id = Some("agent-hands-uuid-1".into());
    hands_meta.reach = Some(derived);
    let class = crate::sessions::placement::classify_session(&sessions, &dir, &hands_meta);
    assert_eq!(class, SeatClass::Hands);
    assert!(local_only(class));

    crate::store::save(&dir, vec![hands_meta.clone()], BTreeMap::new()).unwrap();
    let sessions_with_seat = std::sync::Mutex::new(Sessions::open(&dir).unwrap());
    let lock = || {
        sessions_with_seat
            .lock()
            .map_err(|_| "lock poisoned".to_string())
    };
    {
        let s = lock().unwrap();
        let caller_err =
            crate::sessions::placement::check_caller_may_remote(&s, &dir, "seat-hands-1")
                .unwrap_err();
        assert!(
            caller_err.starts_with("local_only: "),
            "Hands caller remote forwarding must refuse local_only:, got: {caller_err}"
        );
    }

    // `plan_start` with explicit `--machine studio` refuses `local_only:`; `auto` forces Local (`local_only`).
    let plan_remote_err = crate::sessions::placement::plan_start(
        &dir,
        None,
        &hands_start,
        None,
        Some("studio"),
        &[],
        false,
        &lock,
    )
    .unwrap_err();
    assert!(
        plan_remote_err.starts_with("local_only: "),
        "plan_start targeting studio must refuse local_only:, got: {plan_remote_err}"
    );
    let (plan_auto, _) = crate::sessions::placement::plan_start(
        &dir,
        None,
        &hands_start,
        None,
        Some("auto"),
        &[],
        false,
        &lock,
    )
    .unwrap()
    .expect("local_only Hands seat must return Local decision");
    assert_eq!(plan_auto.machine, MachineRef::Local);
    assert_eq!(plan_auto.rule, "local_only");

    // Resuming the persisted Hands seat targeting `studio` refuses `local_only:`.
    hands_start.args.clear();
    hands_start.resume = Some("agent-hands-uuid-1".into());
    let resume_remote_err = crate::sessions::placement::plan_start(
        &dir,
        None,
        &hands_start,
        None,
        Some("studio"),
        &[],
        false,
        &lock,
    )
    .unwrap_err();
    assert!(
        resume_remote_err.starts_with("local_only: "),
        "resuming Hands seat on studio must refuse local_only:, got: {resume_remote_err}"
    );

    // 2b. Destination-side guards: MachineStart, Admit, and Admit(MachineStart) carrying HANDS_ARG
    //     or resuming a local Hands seat MUST all be refused with `local_only:` on the destination core.
    let mut dest_hands_start = hands_start.clone();
    dest_hands_start.resume = None;
    dest_hands_start.args = vec![crate::api::HANDS_ARG.into()];
    let raw_hands_req = crate::api::Request::Session(crate::api::SessionReq::Start {
        session: dest_hands_start.clone(),
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    });
    let raw_resume_req = crate::api::Request::Session(crate::api::SessionReq::Start {
        session: hands_start.clone(),
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    });
    for (label, wrapped) in [
        (
            "MachineStart+HANDS_ARG",
            crate::api::Request::Machine(crate::api::MachineReq::MachineStart {
                access: crate::machines::MachineAccess::FullAccess,
                start: Box::new(raw_hands_req.clone()),
            }),
        ),
        (
            "Admit+HANDS_ARG",
            crate::api::Request::Machine(crate::api::MachineReq::Admit {
                cap: Some(4),
                start: Box::new(raw_hands_req.clone()),
            }),
        ),
        (
            "Admit+MachineStart+HANDS_ARG",
            crate::api::Request::Machine(crate::api::MachineReq::Admit {
                cap: Some(4),
                start: Box::new(crate::api::Request::Machine(
                    crate::api::MachineReq::MachineStart {
                        access: crate::machines::MachineAccess::FullAccess,
                        start: Box::new(raw_hands_req),
                    },
                )),
            }),
        ),
        (
            "MachineStart+ResumeHands",
            crate::api::Request::Machine(crate::api::MachineReq::MachineStart {
                access: crate::machines::MachineAccess::FullAccess,
                start: Box::new(raw_resume_req.clone()),
            }),
        ),
        (
            "Admit+ResumeHands",
            crate::api::Request::Machine(crate::api::MachineReq::Admit {
                cap: Some(4),
                start: Box::new(raw_resume_req),
            }),
        ),
    ] {
        let err = crate::server::dispatch_destination_start_for_test(
            &sessions_with_seat,
            &dir,
            "",
            wrapped,
        )
        .unwrap_err();
        assert!(
            err.starts_with("local_only: "),
            "destination {label} must refuse local_only:, got: {err}"
        );
    }

    // Remote-origin `derive_start_reach` (machine / inherited_machine_cap) MUST NEVER grant `reach.hands == true`.
    {
        let s = lock().unwrap();
        let mut remote_machine_launch = s
            .launch(dest_hands_start.clone())
            .owner_terminal()
            .on_machine(Some(crate::machines::MachineAccess::FullAccess));
        remote_machine_launch.take_no_mcp_arg();
        assert!(
            s.derive_start_reach(&remote_machine_launch, None).is_err(),
            "remote MachineStart launch must never derive reach.hands == true"
        );
        let mut inherited_cap_launch = s
            .launch(dest_hands_start.clone())
            .owner_terminal()
            .with_inherited_machine_cap(Some(crate::machines::MachineAccess::FullAccess));
        inherited_cap_launch.take_no_mcp_arg();
        assert!(
            s.derive_start_reach(&inherited_cap_launch, None).is_err(),
            "launch with inherited_machine_cap must never derive reach.hands == true"
        );

        // Shell with HANDS_ARG must NEVER derive `reach.hands == true` (reach on or off).
        let shell_hands = crate::api::StartSession {
            kind: AgentKind::Shell,
            project: local_proj.clone(),
            worktree: false,
            label: "shell-hands".into(),
            args: vec![crate::api::HANDS_ARG.into()],
            model: None,
            effort: None,
            resume: None,
            account: None,
            permission_mode: None,
        };
        let mut shell_launch = s.launch(shell_hands).owner_terminal();
        shell_launch.take_no_mcp_arg();
        let shell_reach = s.derive_start_reach(&shell_launch, None).unwrap();
        assert!(
            shell_reach.is_none_or(|r| !r.hands),
            "Shell must never receive reach.hands == true: {shell_reach:?}"
        );
    }

    // 3. Pure `place()` with fleet `runs_on: Any` keeps Hands on This Mac and refuses named peer.
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer(
            "studio",
            LinkAccess::FullAccess,
            snap("studio", 0, 0, 32, None),
        ),
    ]);
    let places = base_places(&["studio"]);

    let dec = place(&base_ask(class, Target::Any, &[]), &fleet, &v2, &places).unwrap();
    assert_eq!(dec.machine, MachineRef::Local);
    assert_eq!(dec.rule, "local_only");

    let err = place(
        &base_ask(
            class,
            Target::Machine {
                alias: "studio".into(),
            },
            &[],
        ),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::LocalOnly);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn private_bot_pay_and_profile_bound_are_local_only() {
    for class in [
        SeatClass::PrivateBot,
        SeatClass::Pay,
        SeatClass::ProfileBound,
    ] {
        assert!(local_only(class), "{class:?} must be local_only");
        let v2 = MetaFileV2::default();
        let fleet = base_fleet(vec![
            facts_local(snap("local", 0, 0, 8, None)),
            facts_peer(
                "studio",
                LinkAccess::FullAccess,
                snap("studio", 0, 0, 32, None),
            ),
        ]);
        let places = base_places(&["studio"]);
        let dec = place(&base_ask(class, Target::Any, &[]), &fleet, &v2, &places).unwrap();
        assert_eq!(dec.machine, MachineRef::Local);
        assert_eq!(dec.rule, "local_only");
        let err = place(
            &base_ask(
                class,
                Target::Machine {
                    alias: "studio".into(),
                },
                &[],
            ),
            &fleet,
            &v2,
            &places,
        )
        .unwrap_err();
        assert_eq!(err.code, RefusalCode::LocalOnly);
    }

    // Verify real `classify_session` maps PrivateBot and ProfileBound seats accurately.
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-priv-prof-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let sessions = Sessions::open(&dir).unwrap();

    let mut priv_meta = fixture_session("priv-1", "/tmp/work");
    priv_meta.reach = Some(Reach {
        private: true,
        ..Reach::default()
    });
    assert_eq!(
        crate::sessions::placement::classify_session(&sessions, &dir, &priv_meta),
        SeatClass::PrivateBot
    );

    let mut prof_meta = fixture_session("prof-1", "/tmp/work");
    prof_meta.reach = Some(Reach {
        web: WebReach::Named(crate::caps::ProfileKey([1; 8])),
        ..Reach::default()
    });
    assert_eq!(
        crate::sessions::placement::classify_session(&sessions, &dir, &prof_meta),
        SeatClass::ProfileBound
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// =========================================================================
// Mandatory Named Test 4: Link Access Ceiling & Allow Full Access
// =========================================================================

#[test]
fn balanced_never_exceeds_link_access() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    // Turn off local so only peers compete.
    set_policy(
        &mut v2,
        None,
        MachinePolicy {
            placement: Placement::Off,
            ..Default::default()
        },
    );
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer(
            "ro-box",
            LinkAccess::ReadOnly,
            snap("ro-box", 0, 0, 32, None),
        ),
        facts_peer(
            "manual-box",
            LinkAccess::Manual,
            snap("manual-box", 0, 0, 32, None),
        ),
        facts_peer(
            "edits-box",
            LinkAccess::AcceptEdits,
            snap("edits-box", 0, 0, 32, None),
        ),
        facts_peer(
            "auto-box",
            LinkAccess::Auto,
            snap("auto-box", 0, 0, 16, None),
        ),
        facts_peer(
            "full-box",
            LinkAccess::FullAccess,
            snap("full-box", 0, 0, 16, None),
        ),
    ]);
    let places = base_places(&["ro-box", "manual-box", "edits-box", "auto-box", "full-box"]);

    // Ask for Auto mode -> ro-box (read_only), manual-box & edits-box (access_below_mode) are excluded.
    let mut ask = base_ask(SeatClass::Worker, Target::Any, &[]);
    ask.mode = PermissionMode::Auto;
    let dec = place(&ask, &fleet, &v2, &places).unwrap();
    assert_eq!(dec.rule, "balanced");
    assert!(
        dec.machine == MachineRef::alias("auto-box")
            || dec.machine == MachineRef::alias("full-box")
    );
    let ro = dec
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::alias("ro-box"))
        .unwrap();
    assert!(!ro.eligible);
    assert!(ro.blocked_by.contains(&"read_only".to_string()));
    for low in ["manual-box", "edits-box"] {
        let c = dec
            .candidates
            .iter()
            .find(|c| c.machine == MachineRef::alias(low))
            .unwrap();
        assert!(!c.eligible);
        assert!(c.blocked_by.contains(&"access_below_mode".to_string()));
    }

    // Ask for FullAccess mode when `allow_full_access == true` -> only full-box qualifies.
    ask.mode = PermissionMode::FullAccess;
    let dec_full = place(&ask, &fleet, &v2, &places).unwrap();
    assert_eq!(dec_full.machine, MachineRef::alias("full-box"));

    // Ask for FullAccess mode when `allow_full_access == false` -> even FullAccess link is capped at Auto!
    let mut locked_fleet = fleet.clone();
    locked_fleet.allow_full_access = false;
    let err = place(&ask, &locked_fleet, &v2, &places).unwrap_err();
    assert_eq!(err.code, RefusalCode::NoReadyMachine);
    let full_cand = err
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::alias("full-box"))
        .unwrap();
    assert!(
        full_cand
            .blocked_by
            .contains(&"access_below_mode".to_string())
    );
}

// =========================================================================
// Mandatory Named Tests 5 & 6: Named & Pinned Never Move (§5.9 rule 4)
// =========================================================================

#[test]
fn named_machine_offline_is_refused_not_moved() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let mut studio = facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 16, None));
    studio.reachability = Reachability::Offline;
    studio.last_error = Some("last seen 3 min ago".into());
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 16, None)),
        studio,
        facts_peer("mini", LinkAccess::Auto, snap("mini", 0, 0, 16, None)),
    ]);
    let places = base_places(&["studio", "mini"]);

    let err = place(
        &base_ask(
            SeatClass::Worker,
            Target::Machine {
                alias: "studio".into(),
            },
            &[],
        ),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::Offline);
    assert!(err.message.contains("studio"));
}

#[test]
fn pinned_project_offline_is_refused_not_moved() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let mut studio = facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 16, None));
    studio.reachability = Reachability::Offline;
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 16, None)),
        studio,
        facts_peer("mini", LinkAccess::Auto, snap("mini", 0, 0, 16, None)),
    ]);
    let mut places = base_places(&["studio", "mini"]);
    places.runs_on = RunsOn::Machine {
        alias: "studio".into(),
    };

    let err = place(
        &base_ask(SeatClass::Worker, Target::Unset, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::Offline);
    assert!(err.message.contains("studio"));
}

#[test]
fn continues_offline_is_refused_and_online_stays_even_when_full() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let mut studio_offline = facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 8, None));
    studio_offline.reachability = Reachability::Offline;
    let mut fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 16, None)),
        studio_offline,
    ]);
    fleet
        .routes
        .insert("sess-42".into(), MachineRef::alias("studio"));
    let places = base_places(&["studio"]);

    let mut ask = base_ask(SeatClass::Worker, Target::Any, &[]);
    ask.continues = Some("sess-42");

    // Offline durable route -> refused with `offline`, never moves to local.
    let err = place(&ask, &fleet, &v2, &places).unwrap_err();
    assert_eq!(err.code, RefusalCode::Offline);

    // Online durable route -> stays on studio even if studio is at worker cap `full`.
    fleet.machines[1].reachability = Reachability::Online;
    fleet.machines[1].health = Some(snap("studio", 2, 0, 8, Some(2)));
    let dec = place(&ask, &fleet, &v2, &places).unwrap();
    assert_eq!(dec.machine, MachineRef::alias("studio"));
    assert_eq!(dec.rule, "continues");
}

// =========================================================================
// Mandatory Named Tests 7 & 8: Ranking (Free Share & Tier / Avoid)
// =========================================================================

#[test]
fn balanced_picks_largest_free_share_within_tier() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    // Local: 3 of 4 used -> free_share = 0.25
    // mini: 1 of 4 used -> free_share = 0.75
    // studio: 2 of 4 used -> free_share = 0.50
    let fleet = base_fleet(vec![
        facts_local(snap("local", 3, 0, 4, Some(4))),
        facts_peer("mini", LinkAccess::Auto, snap("mini", 1, 0, 4, Some(4))),
        facts_peer("studio", LinkAccess::Auto, snap("studio", 2, 0, 4, Some(4))),
    ]);
    let places = base_places(&["mini", "studio"]);

    let dec = place(
        &base_ask(SeatClass::Worker, Target::Unset, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.rule, "balanced");
    assert_eq!(dec.machine, MachineRef::alias("mini"));

    // Automatic balances by suggested capacity but admits up to the machine limit.
    let fleet_auto = base_fleet(vec![
        facts_local(snap("local", 12, 0, 8, None)), // over budget
        facts_peer("studio", LinkAccess::Auto, snap("studio", 2, 0, 10, None)), // free_share = 0.8
    ]);
    let dec_auto = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet_auto,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec_auto.machine, MachineRef::alias("studio"));
    let local = dec_auto
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::Local)
        .unwrap();
    assert!(local.eligible);
    assert_eq!(local.owner_max, Some(256));
}

#[test]
fn avoid_is_used_only_when_others_are_full() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    set_policy(
        &mut v2,
        Some("macbook"),
        MachinePolicy {
            placement: Placement::Avoid,
            ..Default::default()
        },
    );
    // Local (Normal) has 1 free slot (3/4); macbook (Avoid) is completely empty (0/16).
    let fleet = base_fleet(vec![
        facts_local(snap("local", 3, 0, 4, Some(4))),
        facts_peer(
            "macbook",
            LinkAccess::Auto,
            snap("macbook", 0, 0, 16, Some(16)),
        ),
    ]);
    let places = base_places(&["macbook"]);

    let dec1 = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(
        dec1.machine,
        MachineRef::Local,
        "Normal tier must win over Avoid while it still has room"
    );

    // Now local is full (4/4) -> macbook (Avoid) is used as fallback!
    let mut fleet_full = fleet;
    fleet_full.machines[0].health = Some(snap("local", 4, 0, 4, Some(4)));
    let dec2 = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet_full,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec2.machine, MachineRef::alias("macbook"));
    assert_eq!(dec2.rule, "balanced");
}

#[test]
fn effective_policy_default_conditions_narrow_tier_only_and_never_refuse() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    // macbook is on battery -> default `on_battery -> avoid` moves it to tier 2.
    let mut mbp_snap = snap("macbook", 0, 0, 16, None);
    mbp_snap.health.power = Some(health::PowerHealth {
        source: "battery".into(),
        pct: Some(64),
        low_power: Some(false),
    });
    // mini has low disk (5 GB < default 10 GB) -> default `disk_low -> avoid` + demotion.
    let mut mini_snap = snap("mini", 0, 0, 16, None);
    mini_snap.health.disk[0].free_gb = Some(5);
    mini_snap.health.disk[0].level = "low".into();

    let fleet = base_fleet(vec![
        facts_local(snap("local", 3, 0, 8, None)),
        facts_peer("macbook", LinkAccess::Auto, mbp_snap.clone()),
        facts_peer("mini", LinkAccess::Auto, mini_snap),
    ]);
    let places = base_places(&["macbook", "mini"]);

    // Local (Normal, AC, plenty disk) beats both Avoid peers.
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::Local);
    let mbp = dec
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::alias("macbook"))
        .unwrap();
    assert_eq!(mbp.tier, 2);
    assert!(mbp.applied_conditions.contains(&"on_battery".to_string()));

    // When macbook is the ONLY eligible machine (local Off), on_battery NEVER refuses it!
    set_policy(
        &mut v2,
        None,
        MachinePolicy {
            placement: Placement::Off,
            ..Default::default()
        },
    );
    let only_mbp_fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer("macbook", LinkAccess::Auto, mbp_snap),
    ]);
    let dec_only = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &only_mbp_fleet,
        &v2,
        &base_places(&["macbook"]),
    )
    .unwrap();
    assert_eq!(dec_only.machine, MachineRef::alias("macbook"));

    // Explicit `when` rule lowering `max_workers` enforces the narrowed cap.
    set_policy(
        &mut v2,
        Some("macbook"),
        MachinePolicy {
            max_workers: Some(8),
            when: Some(vec![When {
                r#if: "on_battery".into(),
                set: Adjust {
                    placement: None,
                    heavy_jobs: None,
                    max_workers: Some(2),
                    extra: serde_json::Map::new(),
                },
                extra: serde_json::Map::new(),
            }]),
            ..Default::default()
        },
    );
    let mut busy_mbp = snap("macbook", 2, 0, 16, None);
    busy_mbp.health.power = Some(health::PowerHealth {
        source: "battery".into(),
        pct: Some(50),
        low_power: Some(false),
    });
    let capped_fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer("macbook", LinkAccess::Auto, busy_mbp),
    ]);
    let err = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &capped_fleet,
        &v2,
        &base_places(&["macbook"]),
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::NoReadyMachine);
    let mbp_c = err
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::alias("macbook"))
        .unwrap();
    assert!(mbp_c.blocked_by.contains(&"full".to_string()));
}

// =========================================================================
// Mandatory Named Tests 9, 10, 11: Folder, Needs, No Ready Machine
// =========================================================================

#[test]
fn machine_without_folder_is_never_chosen() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    set_policy(
        &mut v2,
        Some("studio"),
        MachinePolicy {
            placement: Placement::Prefer,
            ..Default::default()
        },
    );
    let fleet = base_fleet(vec![
        facts_local(snap("local", 1, 0, 8, None)),
        facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 32, None)),
    ]);
    // studio has NO ready folder in places.on (only "found" or absent).
    let mut places = base_places(&[]);
    places.on.insert(
        "studio".into(),
        ProjectFolder {
            path: Some(PathBuf::from("/remote/studio/repo")),
            state: "found".into(),
            source: "auto".into(),
            checked_at_ms: NOW_MS,
        },
    );

    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::Local);
    let studio_c = dec
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::alias("studio"))
        .unwrap();
    assert!(!studio_c.eligible);
    assert!(studio_c.blocked_by.contains(&"no_folder".to_string()));

    // Verify granting store rule via real `build_project_places`: v2 FolderNote `state: "ready"`
    // WITHOUT a `Config.projects` mapping (`mapped_folder: None`) MUST yield `not_found` -> `no_folder`!
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-v2-note-no-grant-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = dir.join("repo");
    std::fs::create_dir_all(&proj).unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();
    let mut v2_note = MetaFileV2::default();
    v2_note.fleet.runs_on = FleetRunsOn::Any;
    v2_note
        .machines
        .entry("studio".into())
        .or_default()
        .folders
        .insert(
            canon.clone(),
            crate::machines::policy::FolderNote {
                path: Some(PathBuf::from("/remote/studio/repo")),
                state: "ready".into(),
                source: crate::machines::policy::FolderSource::Auto,
                checked_at_ms: NOW_MS,
                extra: serde_json::Map::new(),
            },
        );
    let peer_without_config = crate::sessions::placement::PeerSnap {
        alias: "studio".into(),
        reachability: Reachability::Online,
        access: LinkAccess::Auto,
        health: Some(snap("studio", 0, 0, 8, None)),
        active: 0,
        starting: 0,
        last_error: None,
        mapped_folder: None, // No Config.projects entry!
        needs_health_probe: false,
        health_stale: false,
        blocked_by_transition: false,
    };
    let place_cfg = crate::ledger::Place {
        runs_on: Some("any".into()),
        ..Default::default()
    };
    let places_no_grant = crate::sessions::placement::build_project_places(
        &canon,
        &v2_note,
        &place_cfg,
        &[peer_without_config],
    );
    assert!(!places_no_grant.has_ready_folder(&MachineRef::alias("studio")));
    let dec_no_grant = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2_note,
        &places_no_grant,
    )
    .unwrap();
    let studio_no_grant = dec_no_grant
        .candidates
        .iter()
        .find(|c| c.machine == MachineRef::alias("studio"))
        .unwrap();
    assert!(
        studio_no_grant
            .blocked_by
            .contains(&"no_folder".to_string()),
        "v2 ready note without Config.projects must block with no_folder, got: {:?}",
        studio_no_grant.blocked_by
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn needs_must_be_subset_of_provides() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let mut linux_snap = snap("vps", 0, 0, 16, None);
    linux_snap.provides = vec!["os:linux".into(), "arch:x86_64".into(), "gpu:nvidia".into()];

    let mut mac_snap = snap("studio", 0, 0, 32, None);
    mac_snap.provides = vec!["os:macos".into(), "arch:arm64".into()];

    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer("vps", LinkAccess::Auto, linux_snap),
        facts_peer("studio", LinkAccess::Auto, mac_snap),
    ]);
    let places = base_places(&["vps", "studio"]);

    // Needs ["os:linux", "gpu:nvidia"] -> only vps qualifies.
    let needs = vec!["os:linux".into(), "gpu:nvidia".into()];
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &needs),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::alias("vps"));

    // Explicit named machine missing a need -> refused with `needs_unmet`.
    let err = place(
        &base_ask(
            SeatClass::Worker,
            Target::Machine {
                alias: "studio".into(),
            },
            &needs,
        ),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::NeedsUnmet);
    assert!(err.message.contains("os:linux"));
}

#[test]
fn no_ready_machine_lists_every_reason() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    // Local is Off -> MUST NOT silently fall back to This Mac!
    set_policy(
        &mut v2,
        None,
        MachinePolicy {
            placement: Placement::Off,
            ..Default::default()
        },
    );
    let mut studio = facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 8, None));
    studio.reachability = Reachability::Offline;

    let ro = facts_peer("vps", LinkAccess::ReadOnly, snap("vps", 0, 0, 8, None));

    let mut mem_crit = snap("mini", 0, 0, 8, None);
    mem_crit.health.memory.level = "critical".into();
    let mini = facts_peer("mini", LinkAccess::Auto, mem_crit);

    let mut disk_crit = snap("air", 0, 0, 8, None);
    disk_crit.health.disk[0].level = "critical".into();
    let air = facts_peer("air", LinkAccess::Auto, disk_crit);

    let full_box = facts_peer("box", LinkAccess::Auto, snap("box", 2, 0, 8, Some(2)));

    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        studio,
        ro,
        mini,
        air,
        full_box,
    ]);
    let places = base_places(&["studio", "vps", "mini", "air", "box"]);

    let err = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::NoReadyMachine);
    assert_eq!(err.candidates.len(), 6);
    assert!(err.message.contains("local: placement_off"));
    assert!(err.message.contains("studio: offline"));
    assert!(err.message.contains("vps: read_only"));
    assert!(err.message.contains("mini: memory_critical"));
    assert!(err.message.contains("air: disk_critical"));
    assert!(err.message.contains("box: full"));

    // Every single reason code emitted is in the closed REASON_CODES list.
    for cand in &err.candidates {
        for code in &cand.blocked_by {
            assert!(
                REASON_CODES.contains(&code.as_str()),
                "unexpected reason code {code}"
            );
            assert!(!reason_sentence(code).is_empty());
        }
    }
}

// =========================================================================
// Mandatory Named Tests 12 & 13: Honest `start_outcome_unknown` & Bounded Retry
// =========================================================================

#[test]
fn lost_start_reply_is_reconciled_on_same_machine() {
    // 1. Wire classification: post-dispatch reply loss becomes `start_outcome_unknown:`,
    //    whereas explicit worktree error stays untyped and pre-connect stays `offline:`.
    let lost = classify_remote_start_error("studio", "channel closed while waiting for reply");
    assert_eq!(
        RefusalCode::parse(&lost),
        Some(RefusalCode::StartOutcomeUnknown)
    );

    let wt = classify_remote_start_error("studio", "worktree start failed: branch exists");
    assert_eq!(RefusalCode::parse(&wt), None);
    assert!(!is_definite_pre_side_effect_refusal(&wt));

    let offline =
        classify_remote_start_error("studio", "ssh: connect to host studio: connection refused");
    assert_eq!(RefusalCode::parse(&offline), Some(RefusalCode::Offline));
    assert!(is_definite_pre_side_effect_refusal(&offline));

    // 2. `run_placement_attempts`: on `start_outcome_unknown`, reconciles on the SAME machine
    //    and NEVER tries the second balanced candidate!
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let fleet = base_fleet(vec![
        facts_local(snap("local", 3, 0, 4, Some(4))),
        facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 8, Some(8))),
        facts_peer("mini", LinkAccess::Auto, snap("mini", 1, 0, 8, Some(8))),
    ]);
    let places = base_places(&["studio", "mini"]);
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::alias("studio"));

    let mut tried_targets = Vec::new();
    let mut reconciled_targets = Vec::new();
    let (session_id, placed) = run_placement_attempts(
        &dec,
        |target| {
            tried_targets.push(target.clone());
            Err(RefusalCode::StartOutcomeUnknown.format("reply lost after sending start to studio"))
        },
        |target| {
            reconciled_targets.push(target.clone());
            Ok("reconciled-session-1")
        },
    )
    .unwrap();
    assert_eq!(session_id, "reconciled-session-1");
    assert_eq!(tried_targets, vec![MachineRef::alias("studio")]);
    assert_eq!(reconciled_targets, vec![MachineRef::alias("studio")]);
    assert_eq!(placed.machine, "studio");
    assert!(placed.tried.is_empty());

    // If same-machine reconciliation also fails, returns `start_outcome_unknown` and NEVER retries mini/local!
    let mut tried_targets2 = Vec::new();
    let err = run_placement_attempts::<&str, _, _>(
        &dec,
        |target| {
            tried_targets2.push(target.clone());
            Err(RefusalCode::StartOutcomeUnknown.format("reply lost"))
        },
        |_| Err("offline: studio unreachable during reconcile".into()),
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&err),
        Some(RefusalCode::StartOutcomeUnknown)
    );
    assert_eq!(tried_targets2, vec![MachineRef::alias("studio")]);
}

#[test]
fn balanced_retries_only_after_definite_refusal() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let fleet = base_fleet(vec![
        facts_peer("a-box", LinkAccess::Auto, snap("a-box", 0, 0, 10, Some(10))), // 1.00
        facts_peer("b-box", LinkAccess::Auto, snap("b-box", 1, 0, 10, Some(10))), // 0.90
        facts_peer("c-box", LinkAccess::Auto, snap("c-box", 2, 0, 10, Some(10))), // 0.80
        facts_peer("d-box", LinkAccess::Auto, snap("d-box", 3, 0, 10, Some(10))), // 0.70
        facts_local(snap("local", 4, 0, 10, Some(10))),                           // 0.60
    ]);
    let places = base_places(&["a-box", "b-box", "c-box", "d-box"]);
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::alias("a-box"));

    // 1. Definite pre-side-effect refusals (`capacity_full`, `offline`) advance up to 3rd candidate (`c-box`),
    //    recording every attempt in `placed.tried`.
    let mut seen = Vec::new();
    let (ok_id, placed) = run_placement_attempts(
        &dec,
        |t| {
            seen.push(t.as_label().to_string());
            match t.as_label() {
                "a-box" => Err(RefusalCode::CapacityFull.format("a-box is full")),
                "b-box" => Err(RefusalCode::Offline.format("b-box connection refused")),
                "c-box" => Ok("sess-c"),
                other => panic!("unexpected target {other}"),
            }
        },
        |_| unreachable!("no reconcile on definite refusal"),
    )
    .unwrap();
    assert_eq!(ok_id, "sess-c");
    assert_eq!(seen, vec!["a-box", "b-box", "c-box"]);
    assert_eq!(placed.machine, "c-box");
    assert_eq!(placed.tried.len(), 2);
    assert_eq!(placed.tried[0].machine, "a-box");
    assert_eq!(placed.tried[0].code, RefusalCode::CapacityFull);
    assert_eq!(placed.tried[1].machine, "b-box");
    assert_eq!(placed.tried[1].code, RefusalCode::Offline);

    // 2. Cap at MAX_BALANCED_ATTEMPTS = 3: if 3rd also fails, d-box and local are NEVER tried.
    let attempts = Cell::new(0usize);
    let err = run_placement_attempts::<&str, _, _>(
        &dec,
        |_| {
            attempts.set(attempts.get() + 1);
            Err(RefusalCode::CapacityFull.format("full"))
        },
        |_| unreachable!(),
    )
    .unwrap_err();
    assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::CapacityFull));
    assert_eq!(attempts.get(), MAX_BALANCED_ATTEMPTS);

    // 3. Non-definite refusal (`worktree start failed` or `approval_required`) NEVER retries another machine!
    for non_retryable in [
        "worktree start failed: branch already exists".to_string(),
        RefusalCode::ApprovalRequired.format("mode above access"),
    ] {
        let count = Cell::new(0usize);
        let err = run_placement_attempts::<&str, _, _>(
            &dec,
            |_| {
                count.set(count.get() + 1);
                Err(non_retryable.clone())
            },
            |_| unreachable!(),
        )
        .unwrap_err();
        assert_eq!(err, non_retryable);
        assert_eq!(count.get(), 1, "must not retry after {non_retryable}");
    }

    // 4. Named start NEVER retries another machine even on `capacity_full` or `offline`.
    let named_dec = place(
        &base_ask(
            SeatClass::Worker,
            Target::Machine {
                alias: "a-box".into(),
            },
            &[],
        ),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(named_dec.rule, "named");
    let named_count = Cell::new(0usize);
    let err = run_placement_attempts::<&str, _, _>(
        &named_dec,
        |_| {
            named_count.set(named_count.get() + 1);
            Err(RefusalCode::CapacityFull.format("a-box race"))
        },
        |_| unreachable!(),
    )
    .unwrap_err();
    assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::CapacityFull));
    assert_eq!(named_count.get(), 1);
}

#[test]
fn deterministic_tiebreakers_demotions_local_then_alias() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    // All equal free_share (0.5) and Normal tier:
    // stale-box has stale snapshot (>60s) -> 1 demotion;
    // warn-box has memory_warn -> 1 demotion;
    // local and alpha both have 0 demotions -> local wins over alpha!
    let mut stale_s = snap("stale-box", 2, 0, 4, Some(4));
    stale_s.at_ms = NOW_MS - STALE_SNAPSHOT_MS - 1_000;
    let mut warn_s = snap("warn-box", 2, 0, 4, Some(4));
    warn_s.health.memory.level = "warn".into();

    let fleet = base_fleet(vec![
        facts_peer("alpha", LinkAccess::Auto, snap("alpha", 2, 0, 4, Some(4))),
        facts_peer("stale-box", LinkAccess::Auto, stale_s),
        facts_peer("warn-box", LinkAccess::Auto, warn_s),
        facts_local(snap("local", 2, 0, 4, Some(4))),
    ]);
    let places = base_places(&["alpha", "stale-box", "warn-box"]);
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::Local);
    let ranked = dec.ranked_eligible();
    assert_eq!(
        ranked,
        vec![
            MachineRef::Local,
            MachineRef::alias("alpha"),
            MachineRef::alias("stale-box"),
            MachineRef::alias("warn-box"),
        ]
    );
}

// =========================================================================
// Fix Round 1 Red-First Regression Tests (F1–F8)
// =========================================================================

#[test]
fn place_start_reply_wait_covers_start_and_reconcile_budget() {
    use crate::api::{Request, StartSession};
    use crate::server::wait::reply_wait;
    let start = Request::Session(crate::api::SessionReq::Start {
        session: StartSession {
            kind: AgentKind::Claude,
            project: PathBuf::from("/tmp/p"),
            label: "w1".into(),
            args: vec![],
            worktree: false,
            resume: None,
            model: None,
            effort: None,
            account: None,
            permission_mode: None,
        },
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    });
    let placed = Request::Machine(crate::api::MachineReq::PlaceStart {
        machine: Some("auto".into()),
        needs: vec![],
        start: Box::new(start.clone()),
    });
    let start_wait = reply_wait(&start);
    let place_wait = reply_wait(&placed);
    assert!(
        place_wait >= start_wait,
        "PlaceStart reply_wait ({place_wait:?}) must be >= Start reply_wait ({start_wait:?})"
    );
    assert!(
        place_wait >= start_wait + std::time::Duration::from_secs(60),
        "PlaceStart reply_wait ({place_wait:?}) must include reconcile budget"
    );
}

#[test]
fn remote_worktree_and_midstream_ssh_errors_never_retry_second_machine() {
    // Decoded remote application errors containing "Permission denied", "Could not resolve host",
    // or "Connection refused" must NEVER be rewritten to `offline:` and must trigger 0 retries!
    for remote_app_err in [
        "worktree start failed: fatal: could not create directory: Permission denied",
        "worktree start failed: fatal: Could not resolve host: github.com",
        "Connection refused (os error 61)",
    ] {
        let classified = classify_remote_start_error("studio", remote_app_err);
        assert_ne!(
            RefusalCode::parse(&classified),
            Some(RefusalCode::Offline),
            "decoded remote error must not become offline: {classified}"
        );
        assert!(
            !is_definite_pre_side_effect_refusal(&classified),
            "decoded remote error must not be retryable: {classified}"
        );
    }

    // Mid-stream SSH drop containing "Host is unreachable" must become `start_outcome_unknown:`,
    // NEVER `offline:` (zero fallback retry onto a second machine!).
    let mid_stream = classify_remote_start_error(
        "studio",
        "machine studio: SSH exit status: 255: ssh_dispatch_run_fatal: Connection to 10.0.0.2 port 22: Host is unreachable",
    );
    assert_eq!(
        RefusalCode::parse(&mid_stream),
        Some(RefusalCode::StartOutcomeUnknown),
        "mid-stream SSH drop must become start_outcome_unknown, got: {mid_stream}"
    );
    assert!(!is_definite_pre_side_effect_refusal(&mid_stream));

    // Anchored pre-connect SSH errors still become `offline:`.
    for pre_connect in [
        "machine studio: SSH exit status: 255: ssh: connect to host studio port 22: Connection refused",
        "machine studio: SSH exit status: 255: ssh: Could not resolve hostname studio: nodename nor servname provided",
        "machine studio: SSH exit status: 255: kex_exchange_identification: Connection closed by remote host",
        "machine studio: SSH exit status: 255: Host key verification failed.",
        "machine studio: SSH exit status: 255: Permission denied (publickey).",
    ] {
        let classified = classify_remote_start_error("studio", pre_connect);
        assert_eq!(
            RefusalCode::parse(&classified),
            Some(RefusalCode::Offline),
            "anchored pre-connect SSH error must become offline: {classified}"
        );
        assert!(is_definite_pre_side_effect_refusal(&classified));
    }

    // Verify run_placement_attempts makes ZERO fallback attempts on a second machine for all 3 errors!
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    let fleet = base_fleet(vec![
        facts_local(snap("local", 3, 0, 4, Some(4))),
        facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 8, Some(8))),
        facts_peer("mini", LinkAccess::Auto, snap("mini", 1, 0, 8, Some(8))),
    ]);
    let places = base_places(&["studio", "mini"]);
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::alias("studio"));

    for raw in [
        "worktree start failed: Permission denied",
        "worktree start failed: Could not resolve host",
        "machine studio: SSH exit status: 255: ssh_dispatch_run_fatal: Connection to 10.0.0.2 port 22: Host is unreachable",
    ] {
        let mut targets = Vec::new();
        let classified = classify_remote_start_error("studio", raw);
        let _ = run_placement_attempts::<&str, _, _>(
            &dec,
            |t| {
                targets.push(t.clone());
                Err(classified.clone())
            },
            |t| {
                assert_eq!(t, &MachineRef::alias("studio"));
                Err("still unknown".into())
            },
        );
        assert_eq!(
            targets,
            vec![MachineRef::alias("studio")],
            "must never retry onto a second machine for {raw:?}"
        );
    }
}

#[test]
fn pinned_project_beats_target_any() {
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    set_policy(
        &mut v2,
        Some("studio"),
        MachinePolicy {
            placement: Placement::Prefer,
            ..Default::default()
        },
    );
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, Some(8))),
        facts_peer(
            "studio",
            LinkAccess::Auto,
            snap("studio", 0, 0, 16, Some(8)),
        ),
        facts_peer("mini", LinkAccess::Auto, snap("mini", 0, 0, 32, Some(8))),
    ]);

    // 1. Project pinned to `RunsOn::This` MUST stay on This Mac even with `--machine auto` (Target::Any).
    let mut places_this = base_places(&["studio", "mini"]);
    places_this.runs_on = RunsOn::This;
    let dec_this = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places_this,
    )
    .unwrap();
    assert_eq!(dec_this.machine, MachineRef::Local);
    assert_eq!(dec_this.rule, "project_pinned");

    // 2. Project pinned to `RunsOn::Machine { alias: "mini" }` MUST stay on `mini` even with `--machine auto`
    //    (and even when `studio` has Prefer placement!).
    let mut places_mini = base_places(&["studio", "mini"]);
    places_mini.runs_on = RunsOn::Machine {
        alias: "mini".into(),
    };
    let dec_mini = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet,
        &v2,
        &places_mini,
    )
    .unwrap();
    assert_eq!(dec_mini.machine, MachineRef::alias("mini"));
    assert_eq!(dec_mini.rule, "project_pinned");
}

#[test]
fn resume_continues_remote_and_local_only_class_by_agent_session_id() {
    use crate::api::{Request, StartSession};
    use crate::caps::{ProfileKey, Reach, WebReach};
    use crate::sessions::{Sessions, placement, tests_seed_meta};
    use std::sync::Mutex;

    let home = std::env::temp_dir().join(format!(
        "nunchiro-f2-resume-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = home.join("repo");
    let remote_proj = home.join("remote-repo");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&remote_proj).unwrap();
    let canon_proj = std::fs::canonicalize(&proj).unwrap();
    let canon_remote = std::fs::canonicalize(&remote_proj).unwrap();

    let mut s = Sessions::open(&home).unwrap();
    s.handle(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "studio".into(),
        host: "studio.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    s.handle(Request::Machine(crate::api::MachineReq::MachineSet {
        alias: "studio".into(),
        access: Some(crate::machines::MachineAccess::Auto),
        projects: Some(BTreeMap::from([(canon_proj.clone(), canon_remote)])),
    }))
    .unwrap();

    // (a) Cached remote session on offline `studio` with agent conversation UUID `conv-rem-1`.
    let mut rem_meta = tests_seed_meta(
        "rem-sess-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        None,
    );
    rem_meta.agent_session_id = Some("conv-rem-1".into());
    rem_meta.machine = Some("studio".into());
    s.remote.cache.insert("studio".into(), vec![rem_meta]);
    s.remote.channels.insert(
        "studio".into(),
        crate::machines::Channel {
            link: String::new(),
            state: crate::machines::ChannelState::Down,
            error: Some("connection refused".into()),
            since_ms: 1,
            local_protocol: crate::machines::PROTOCOL,
            remote_protocol: Some(crate::machines::PROTOCOL),
            remote_version: None,
            latency_ms: None,
            slot: 1,
            old_address: false,
            peer: None,
            remote_chat: false,
        },
    );

    // (b) Local Lead (coordinator) with agent conversation UUID `conv-lead-1`.
    let mut lead_meta = tests_seed_meta(
        "lead-sess-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        None,
    );
    lead_meta.agent_session_id = Some("conv-lead-1".into());
    s.insert_test_entry(lead_meta);
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&canon_proj, |p| {
            p.coordinator = Some("lead-sess-1".into());
            Ok(())
        })
        .unwrap();

    // (c) Local ProfileBound session with agent conversation UUID `conv-prof-1`.
    let mut prof_meta = tests_seed_meta(
        "prof-sess-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        Some(Reach {
            private: false,
            web: WebReach::Named(ProfileKey::from_id("work-profile")),
            hands: false,
        }),
    );
    prof_meta.agent_session_id = Some("conv-prof-1".into());
    s.insert_test_entry(prof_meta);

    let reg = Mutex::new(s);
    let lock = || reg.lock().map_err(|_| "lock".to_string());

    let mk_resume = |conv: &str| StartSession {
        kind: AgentKind::Claude,
        project: canon_proj.clone(),
        label: "resumed".into(),
        args: vec![],
        worktree: false,
        resume: Some(conv.into()),
        model: None,
        effort: None,
        account: None,
        permission_mode: None,
    };

    // Resuming remote session under `--machine auto` MUST stay on `studio` (refuse offline, never move!).
    let rem_err = placement::plan_start(
        &home,
        None,
        &mk_resume("conv-rem-1"),
        None,
        Some("auto"),
        &[],
        false,
        &lock,
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&rem_err),
        Some(RefusalCode::Offline),
        "resuming offline remote session under auto must refuse offline, got: {rem_err}"
    );

    // Resuming Lead conversation targeting `studio` MUST refuse with `local_only:`.
    let lead_err = placement::plan_start(
        &home,
        None,
        &mk_resume("conv-lead-1"),
        None,
        Some("studio"),
        &[],
        false,
        &lock,
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&lead_err),
        Some(RefusalCode::LocalOnly),
        "resuming Lead conversation remotely must refuse local_only, got: {lead_err}"
    );

    // Resuming ProfileBound conversation targeting `studio` MUST refuse with `local_only:`.
    let prof_err = placement::plan_start(
        &home,
        None,
        &mk_resume("conv-prof-1"),
        None,
        Some("studio"),
        &[],
        false,
        &lock,
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&prof_err),
        Some(RefusalCode::LocalOnly),
        "resuming ProfileBound conversation remotely must refuse local_only, got: {prof_err}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn remote_session_cannot_chain_onto_second_peer() {
    use crate::api::{Request, StartSession};
    use crate::grants::Caller;
    use crate::sessions::{Sessions, placement, tests_seed_meta};
    use std::sync::Mutex;

    let home = std::env::temp_dir().join(format!(
        "nunchiro-f5-chain-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = home.join("repo");
    let peer_b_proj = home.join("peer-b-repo");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&peer_b_proj).unwrap();
    let canon_proj = std::fs::canonicalize(&proj).unwrap();
    let canon_b = std::fs::canonicalize(&peer_b_proj).unwrap();

    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    set_policy(
        &mut v2,
        Some("peer-b"),
        MachinePolicy {
            placement: Placement::Prefer,
            ..Default::default()
        },
    );
    crate::machines::policy::save_v2(&home, &v2).unwrap();

    let mut s = Sessions::open(&home).unwrap();
    s.handle(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "peer-b".into(),
        host: "peer-b.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    s.handle(Request::Machine(crate::api::MachineReq::MachineSet {
        alias: "peer-b".into(),
        access: Some(crate::machines::MachineAccess::FullAccess),
        projects: Some(BTreeMap::from([(canon_proj.clone(), canon_b)])),
    }))
    .unwrap();
    s.remote.channels.insert(
        "peer-b".into(),
        crate::machines::Channel {
            link: String::new(),
            state: crate::machines::ChannelState::Up,
            error: None,
            since_ms: 1,
            local_protocol: crate::machines::PROTOCOL,
            remote_protocol: Some(crate::machines::PROTOCOL),
            remote_version: None,
            latency_ms: None,
            slot: 1,
            old_address: false,
            peer: None,
            remote_chat: false,
        },
    );
    let mut b_snap = snap("peer-b", 0, 0, 16, None);
    b_snap.at_ms = crate::queue::now_ms();
    s.remote.health.insert("peer-b".into(), b_snap);

    // 1. Lead-forwarded worker (after restart: NOT in `grants.remote`, only parent has `<uuid>-<lead>`).
    let mut w_fwd = tests_seed_meta("w-fwd", AgentKind::Claude, &canon_proj, false, false, None);
    w_fwd.parent = Some(crate::machines::forwarded_caller_id(
        "12345678-1234-1234-1234-1234567890ab",
        "origin-lead",
    ));
    s.insert_test_entry(w_fwd);

    // 2. Owner MachineStart worker (`remote_worker = true`, `parent = None`).
    let mut w_owner = tests_seed_meta(
        "w-owner",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        None,
    );
    w_owner.remote_worker = true;
    s.insert_test_entry(w_owner);

    // 3. Remote Shell (`remote_worker = true`, `kind = Shell`).
    let mut w_shell = tests_seed_meta("w-shell", AgentKind::Shell, &canon_proj, false, false, None);
    w_shell.remote_worker = true;
    s.insert_test_entry(w_shell);

    // 4. Local child W2 spawned by W_owner (`parent = Some("w-owner")`, `remote_worker = false`).
    let mut w_child = tests_seed_meta(
        "w-child",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        None,
    );
    w_child.parent = Some("w-owner".into());
    s.insert_test_entry(w_child);

    let ids = ["w-fwd", "w-owner", "w-shell", "w-child"];
    for id in ids {
        assert!(
            s.is_remote_session(id),
            "{id} must be recognized by is_remote_session"
        );
        assert!(
            placement::check_caller_may_remote(&s, &home, id).is_err(),
            "{id} must be refused by check_caller_may_remote (Request::Remote)"
        );
    }

    let reg = Mutex::new(s);
    let lock = || reg.lock().map_err(|_| "lock".to_string());
    let start = StartSession {
        kind: AgentKind::Claude,
        project: canon_proj.clone(),
        label: "chained".into(),
        args: vec![],
        worktree: false,
        resume: None,
        model: None,
        effort: None,
        account: None,
        permission_mode: None,
    };

    for id in ids {
        let caller = Caller {
            id: id.into(),
            project: canon_proj.clone(),
        };
        // Explicit peer `peer-b` refused.
        assert!(
            placement::plan_start(
                &home,
                Some(&caller),
                &start,
                None,
                Some("peer-b"),
                &[],
                false,
                &lock
            )
            .is_err(),
            "{id} must not PlaceStart onto peer-b"
        );
        // `--machine auto` refused.
        assert!(
            placement::plan_start(
                &home,
                Some(&caller),
                &start,
                None,
                Some("auto"),
                &[],
                false,
                &lock
            )
            .is_err(),
            "{id} must not PlaceStart with --machine auto"
        );
        // Unset target under FleetRunsOn::Any clamped strictly to Local!
        let (dec, _) =
            placement::plan_start(&home, Some(&caller), &start, None, None, &[], false, &lock)
                .unwrap()
                .expect("clamped decision");
        assert_eq!(
            dec.machine,
            MachineRef::Local,
            "{id} unset start under FleetRunsOn::Any must stay Local"
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn access_ceiling_and_mode_from_start_close_bypass_and_widening_gaps() {
    use crate::api::{Request, StartSession};
    use crate::machines::{MachineAccess, admission};
    use crate::sessions::Sessions;

    let mk = |kind: AgentKind, args: &[&str]| StartSession {
        kind,
        project: PathBuf::from("/tmp/p"),
        label: "w".into(),
        args: args.iter().map(|s| (*s).to_string()).collect(),
        worktree: false,
        resume: None,
        model: None,
        effort: None,
        account: None,
        permission_mode: None,
    };

    // Bypass & widening flags must NEVER classify as Manual!
    for (kind, args) in [
        (AgentKind::Claude, &["--permission-mode", "dontAsk"][..]),
        (AgentKind::Claude, &["--permission-mode=dontAsk"][..]),
        (
            AgentKind::Claude,
            &["--allow-dangerously-skip-permissions"][..],
        ),
        (AgentKind::Claude, &["--allowedTools", "Bash"][..]),
        (AgentKind::Claude, &["--settings", "override.json"][..]),
        (AgentKind::Claude, &["--bare"][..]),
        (AgentKind::Codex, &["--full-auto"][..]),
        (AgentKind::Codex, &["-c", "approval_policy=\"never\""][..]),
        (
            AgentKind::Codex,
            &["-c", "sandbox_mode=\"danger-full-access\""][..],
        ),
        (AgentKind::Codex, &["-a", "on-failure"][..]),
        (AgentKind::Codex, &["-p", "myprofile"][..]),
    ] {
        let s = mk(kind, args);
        assert_eq!(
            admission::mode_from_start(&s),
            PermissionMode::FullAccess,
            "expected FullAccess for {kind:?} {args:?}"
        );
    }

    assert_eq!(
        admission::mode_from_start(&mk(AgentKind::Codex, &["--approve-for-me"])),
        PermissionMode::Auto
    );
    assert_eq!(
        admission::mode_from_start(&mk(AgentKind::Codex, &["-c", "approvals_reviewer=agent"])),
        PermissionMode::Auto
    );
    assert_eq!(
        admission::mode_from_start(&mk(
            AgentKind::Claude,
            &["--permission-mode", "acceptEdits"]
        )),
        PermissionMode::AcceptEdits
    );
    assert_eq!(
        admission::mode_from_start(&mk(AgentKind::Claude, &[])),
        PermissionMode::Manual
    );

    // Verify `remote_authorize` enforces `allow_full_access: false` AND full mode ceiling on Request::Remote!
    let home = std::env::temp_dir().join(format!(
        "nunchiro-f6-ceiling-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = home.join("repo");
    let remote_proj = home.join("remote-repo");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&remote_proj).unwrap();
    let canon_proj = std::fs::canonicalize(&proj).unwrap();
    let canon_remote = std::fs::canonicalize(&remote_proj).unwrap();

    let mut s = Sessions::open(&home).unwrap();
    s.handle(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "studio".into(),
        host: "studio.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    s.handle(Request::Machine(crate::api::MachineReq::MachineSet {
        alias: "studio".into(),
        access: Some(MachineAccess::FullAccess),
        projects: Some(BTreeMap::from([(canon_proj.clone(), canon_remote.clone())])),
    }))
    .unwrap();
    // Direct check_access_ceiling enforces allow_full_access=false and all modes!
    let skip_only = mk(AgentKind::Claude, &["--dangerously-skip-permissions"]);
    assert_eq!(
        RefusalCode::parse(
            &admission::check_access_ceiling(MachineAccess::FullAccess, false, &skip_only)
                .unwrap_err()
        ),
        Some(RefusalCode::ApprovalRequired)
    );
    assert!(admission::check_access_ceiling(MachineAccess::FullAccess, true, &skip_only).is_ok());

    // Set `fleet.allow_full_access = false` -> FullAccess link MUST clamp to Auto and refuse bypass
    // over BOTH `Request::Remote` (`remote_authorize`) AND `PlaceStart` (`plan_start`)!
    let mut v2 = MetaFileV2::default();
    v2.fleet
        .extra
        .insert("allow_full_access".into(), serde_json::Value::Bool(false));
    crate::machines::policy::save_v2(&home, &v2).unwrap();

    let mut skip_start = mk(AgentKind::Claude, &["--dangerously-skip-permissions"]);
    skip_start.project = canon_remote.clone();
    let err = s
        .remote_authorize(
            None,
            "studio",
            None,
            &Request::Session(crate::api::SessionReq::Start {
                session: skip_start.clone(),
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            }),
        )
        .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&err),
        Some(RefusalCode::ApprovalRequired),
        "allow_full_access: false must refuse bypass over Request::Remote, got: {err}"
    );

    // Lead-forwarded start on FullAccess link with `allow_full_access: false` propagates clamped `Auto` cap!
    let lead_caller = crate::grants::Caller {
        id: "lead-cap".into(),
        project: canon_proj.clone(),
    };
    let mut clean_lead_start = mk(AgentKind::Claude, &[]);
    clean_lead_start.project = canon_remote.clone();
    let wrapped = s
        .remote_authorize(
            Some(&lead_caller),
            "studio",
            None,
            &Request::Session(crate::api::SessionReq::Start {
                session: clean_lead_start,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            }),
        )
        .unwrap();
    match wrapped {
        Request::Machine(crate::api::MachineReq::Admit { start, .. }) => match *start {
            Request::Machine(crate::api::MachineReq::Forwarded { caller, .. }) => {
                assert_eq!(
                    caller.access,
                    Some(MachineAccess::Auto),
                    "Lead-forwarded start must carry clamped access cap"
                );
            }
            other => panic!("expected Forwarded inside Admit, got {other:?}"),
        },
        other => panic!("expected Admit, got {other:?}"),
    }

    // On Manual link, Codex `--approve-for-me`, Claude `--permission-mode dontAsk`, and `--allowedTools Bash` MUST be refused!
    s.handle(Request::Machine(crate::api::MachineReq::MachineSet {
        alias: "studio".into(),
        access: Some(MachineAccess::ApprovalRequired),
        projects: None,
    }))
    .unwrap();
    for (kind, args) in [
        (AgentKind::Codex, &["--approve-for-me"][..]),
        (AgentKind::Claude, &["--permission-mode", "dontAsk"][..]),
        (AgentKind::Claude, &["--allowedTools", "Bash"][..]),
    ] {
        let mut req_s = mk(kind, args);
        req_s.project = canon_remote.clone();
        let err = s
            .remote_authorize(
                None,
                "studio",
                None,
                &Request::Session(crate::api::SessionReq::Start {
                    session: req_s,
                    folder: None,
                    env: BTreeMap::new(),
                    receipt: None,
                }),
            )
            .unwrap_err();
        assert_eq!(
            RefusalCode::parse(&err),
            Some(RefusalCode::ApprovalRequired),
            "{kind:?} {args:?} on Manual link must refuse approval_required, got: {err}"
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_data_volume_firmlink_stays_home_local_only() {
    use crate::api::StartSession;
    use crate::sessions::{Sessions, placement};

    let home = std::env::temp_dir().join(format!(
        "nunchiro-f7-firmlink-{}",
        crate::store::new_id().unwrap()
    ));
    let team_home = home.join("team").join("home");
    std::fs::create_dir_all(&team_home).unwrap();
    let canon_team_home = std::fs::canonicalize(&team_home).unwrap();
    let stripped = canon_team_home
        .strip_prefix("/")
        .expect("canonical path starts with /");
    let firmlink = PathBuf::from("/System/Volumes/Data").join(stripped);

    assert!(
        crate::home_lock::in_home(&home, &firmlink),
        "firmlink spelling {} must be recognized by home_lock::in_home",
        firmlink.display()
    );
    let s = Sessions::open(&home).unwrap();
    let start = StartSession {
        kind: AgentKind::Claude,
        project: firmlink,
        label: "home-attempt".into(),
        args: vec![],
        worktree: false,
        resume: None,
        model: None,
        effort: None,
        account: None,
        permission_mode: None,
    };
    let class = placement::classify_start_seat(&s, &home, None, &start);
    assert!(
        local_only(class),
        "firmlink Home path must classify as local_only (HomeBot/ChiefOfStaff), got: {class:?}"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn classify_session_and_start_seat_cover_lead_home_hands_private_and_profile_bound() {
    use crate::api::StartSession;
    use crate::caps::{ProfileKey, Reach, WebReach};
    use crate::sessions::{Sessions, placement, tests_seed_meta};

    let home = std::env::temp_dir().join(format!(
        "nunchiro-f8-classify-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = home.join("repo");
    let team_home = home.join("team").join("home");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&team_home).unwrap();
    let canon_proj = std::fs::canonicalize(&proj).unwrap();
    let canon_home = std::fs::canonicalize(&team_home).unwrap();

    let s = Sessions::open(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&canon_proj, |p| {
            p.coordinator = Some("coord-1".into());
            Ok(())
        })
        .unwrap();

    // 1. Coordinator / Lead
    let coord = tests_seed_meta(
        "coord-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        None,
    );
    assert_eq!(
        placement::classify_session(&s, &home, &coord),
        SeatClass::Lead
    );

    // 2. ChiefOfStaff (`home_lock: true`) & HomeBot (in_home start)
    let cos = tests_seed_meta("cos-1", AgentKind::Claude, &canon_home, true, false, None);
    assert_eq!(
        placement::classify_session(&s, &home, &cos),
        SeatClass::ChiefOfStaff
    );
    let home_start = StartSession {
        kind: AgentKind::Claude,
        project: canon_home.clone(),
        label: "hb".into(),
        args: vec![],
        worktree: false,
        resume: None,
        model: None,
        effort: None,
        account: None,
        permission_mode: None,
    };
    assert_eq!(
        placement::classify_start_seat(&s, &home, None, &home_start),
        SeatClass::HomeBot
    );

    // 3. Hands
    let hands = tests_seed_meta(
        "hands-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        Some(Reach {
            private: false,
            web: WebReach::None,
            hands: true,
        }),
    );
    assert_eq!(
        placement::classify_session(&s, &home, &hands),
        SeatClass::Hands
    );

    // 4. PrivateBot
    let priv_bot = tests_seed_meta(
        "priv-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        Some(Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }),
    );
    assert_eq!(
        placement::classify_session(&s, &home, &priv_bot),
        SeatClass::PrivateBot
    );

    // 5. ProfileBound (named profile != shared_store_key) vs ordinary shared_store_key (`default`)!
    let prof_bound = tests_seed_meta(
        "prof-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        Some(Reach {
            private: false,
            web: WebReach::Named(ProfileKey::from_id("work-profile")),
            hands: false,
        }),
    );
    assert_eq!(
        placement::classify_session(&s, &home, &prof_bound),
        SeatClass::ProfileBound
    );

    let shared_default = tests_seed_meta(
        "shared-1",
        AgentKind::Claude,
        &canon_proj,
        false,
        false,
        Some(Reach {
            private: false,
            web: WebReach::Named(crate::caps::shared_store_key()),
            hands: false,
        }),
    );
    assert_eq!(
        placement::classify_session(&s, &home, &shared_default),
        SeatClass::OwnerSession,
        "shared_store_key() must NOT classify ordinary sessions as ProfileBound"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fix1_should_and_nit_guards_label_spoof_machine_limit_continues_access_and_tried_details() {
    // 1. Owner label `os:linux` must NEVER spoof detected `os:linux` capability (only `label:os:linux`).
    let mut v2 = MetaFileV2::default();
    v2.fleet.runs_on = FleetRunsOn::Any;
    set_policy(
        &mut v2,
        Some("mac-spoof"),
        MachinePolicy {
            labels: BTreeSet::from(["os:linux".into()]),
            ..Default::default()
        },
    );
    let mut mac_snap = snap("mac-spoof", 0, 0, 8, None);
    mac_snap.provides = vec!["os:macos".into()];
    let fleet = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer("mac-spoof", LinkAccess::Auto, mac_snap),
    ]);
    let places = base_places(&["mac-spoof"]);
    let needs = vec!["os:linux".into()];
    let err = place(
        &base_ask(SeatClass::Worker, Target::Any, &needs),
        &fleet,
        &v2,
        &places,
    )
    .unwrap_err();
    assert_eq!(err.code, RefusalCode::NoReadyMachine);
    // Asking for `label:os:linux` DOES match the owner label!
    let label_needs = vec!["label:os:linux".into()];
    let dec = place(
        &base_ask(SeatClass::Worker, Target::Any, &label_needs),
        &fleet,
        &v2,
        &places,
    )
    .unwrap();
    assert_eq!(dec.machine, MachineRef::alias("mac-spoof"));

    // 2. A full machine still admits a local owner session.
    let mut local_low_limit = snap("local", 12, 0, 8, None);
    local_low_limit.capacity.limit = 12;
    let fleet_limit = base_fleet(vec![facts_local(local_low_limit)]);
    let dec_owner = place(
        &base_ask(SeatClass::OwnerSession, Target::Unset, &[]),
        &fleet_limit,
        &MetaFileV2::default(),
        &base_places(&[]),
    )
    .unwrap();
    assert_eq!(dec_owner.machine, MachineRef::Local);

    // 3. Rule 2 (`continues`) enforces `access_below_mode`!
    let mut fleet_cont = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer("studio", LinkAccess::Manual, snap("studio", 0, 0, 8, None)),
    ]);
    fleet_cont
        .routes
        .insert("s-remote".into(), MachineRef::alias("studio"));
    let mut ask_cont = base_ask(SeatClass::Worker, Target::Unset, &[]);
    ask_cont.continues = Some("s-remote");
    ask_cont.mode = PermissionMode::Auto;
    let cont_err = place(&ask_cont, &fleet_cont, &v2, &base_places(&["studio"])).unwrap_err();
    assert_eq!(cont_err.code, RefusalCode::ApprovalRequired);

    // 4. All balanced retries failing preserves `tried` details in refusal error!
    let fleet_all_fail = base_fleet(vec![
        facts_local(snap("local", 0, 0, 8, None)),
        facts_peer("studio", LinkAccess::Auto, snap("studio", 0, 0, 8, None)),
    ]);
    let dec_bal = place(
        &base_ask(SeatClass::Worker, Target::Any, &[]),
        &fleet_all_fail,
        &v2,
        &base_places(&["studio"]),
    )
    .unwrap();
    let all_err = run_placement_attempts::<&str, _, _>(
        &dec_bal,
        |t| Err(RefusalCode::CapacityFull.format(&format!("{} full", t.as_label()))),
        |_| unreachable!(),
    )
    .unwrap_err();
    assert_eq!(
        RefusalCode::parse(&all_err),
        Some(RefusalCode::CapacityFull)
    );
    assert!(
        all_err.contains("tried:") && all_err.contains("local") && all_err.contains("studio"),
        "expected tried summary when all balanced attempts fail, got: {all_err}"
    );
}

#[test]
fn placed_by_provenance_omits_default_local_and_records_rule_and_reason() {
    let default_reply = PlacedReply::simple(&MachineRef::Local, "default_local", vec![]);
    assert_eq!(default_reply.to_placed_by(), None);

    let balanced_reply = PlacedReply::simple(
        &MachineRef::alias("studio"),
        "balanced",
        vec![
            "local: 2 of 4, normal".into(),
            "studio: 0 of 4, prefer".into(),
        ],
    );
    let pb = balanced_reply
        .to_placed_by()
        .expect("non-default placement produces PlacedBy");
    assert_eq!(pb.rule, "balanced");
    assert_eq!(pb.reason.as_deref(), Some("0 of 4, prefer"));

    let pinned_reply = PlacedReply::simple(&MachineRef::alias("macbook"), "project_pinned", vec![]);
    let pinned_pb = pinned_reply.to_placed_by().unwrap();
    assert_eq!(pinned_pb.rule, "project_pinned");
    assert_eq!(pinned_pb.reason, None);
}

#[test]
fn remote_placed_by_evicts_oldest_and_prefers_non_live_over_live() {
    let pb = |rule: &str| crate::api::PlacedBy {
        rule: rule.into(),
        reason: None,
    };

    // 1. Evicts oldest insertion ("z-oldest"), NOT lexicographically lowest ("a-newer").
    let mut cache = RemotePlacedBy::default();
    let empty_live = BTreeSet::new();
    cache.insert_capped("z-oldest".into(), pb("balanced"), &empty_live, 2);
    cache.insert_capped("a-newer".into(), pb("named"), &empty_live, 2);
    cache.insert_capped("m-newest".into(), pb("continues"), &empty_live, 2);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get("z-oldest"), None);
    assert_eq!(cache.get("a-newer"), Some(&pb("named")));
    assert_eq!(cache.get("m-newest"), Some(&pb("continues")));

    // 2. Prefers evicting an ended/non-live session ("ended-middle") over an older live session.
    let mut cache = RemotePlacedBy::default();
    let live: BTreeSet<&str> = ["live-oldest"].into_iter().collect();
    cache.insert_capped("live-oldest".into(), pb("balanced"), &live, 2);
    cache.insert_capped("ended-middle".into(), pb("named"), &live, 2);
    cache.insert_capped("newest".into(), pb("continues"), &live, 2);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get("live-oldest"), Some(&pb("balanced")));
    assert_eq!(cache.get("ended-middle"), None);
    assert_eq!(cache.get("newest"), Some(&pb("continues")));

    // 3. When all cached entries are live, falls back to evicting the oldest live entry.
    let mut cache = RemotePlacedBy::default();
    let all_live: BTreeSet<&str> = ["z-live-1", "a-live-2"].into_iter().collect();
    cache.insert_capped("z-live-1".into(), pb("balanced"), &all_live, 2);
    cache.insert_capped("a-live-2".into(), pb("named"), &all_live, 2);
    cache.insert_capped("m-live-3".into(), pb("continues"), &all_live, 2);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get("z-live-1"), None);
    assert_eq!(cache.get("a-live-2"), Some(&pb("named")));
    assert_eq!(cache.get("m-live-3"), Some(&pb("continues")));

    // 4. Updating an existing key refreshes its recency without evicting another entry.
    let mut cache = RemotePlacedBy::default();
    cache.insert_capped("first".into(), pb("balanced"), &empty_live, 2);
    cache.insert_capped("second".into(), pb("named"), &empty_live, 2);
    cache.insert_capped("first".into(), pb("continues"), &empty_live, 2);
    cache.insert_capped("third".into(), pb("local_only"), &empty_live, 2);
    assert_eq!(cache.get("first"), Some(&pb("continues")));
    assert_eq!(cache.get("second"), None);
    assert_eq!(cache.get("third"), Some(&pb("local_only")));

    // 5. Default cap stays bounded at REMOTE_PLACED_CAP (256).
    let mut big = RemotePlacedBy::default();
    for i in 0..(REMOTE_PLACED_CAP + 10) {
        big.insert(format!("sess-{i:04}"), pb("balanced"), &empty_live);
    }
    assert_eq!(big.len(), REMOTE_PLACED_CAP);
    assert_eq!(big.get("sess-0000"), None);
    assert_eq!(big.get("sess-0009"), None);
    assert_eq!(big.get("sess-0010"), Some(&pb("balanced")));
    assert_eq!(
        big.get(&format!("sess-{:04}", REMOTE_PLACED_CAP + 9)),
        Some(&pb("balanced"))
    );
}

#[test]
fn record_placed_by_persists_local_and_caches_remote_and_skips_default_local() {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-record-placed-by-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let proj = std::fs::canonicalize(&proj).unwrap();

    let mut sessions = Sessions::open(&home).unwrap();
    let launch = sessions
        .launch(crate::api::StartSession {
            kind: AgentKind::Shell,
            project: proj.clone(),
            worktree: false,
            label: "placed-local".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: None,
            account: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let local_session = sessions.start(&launch).unwrap();
    let local_id = local_session.id.clone();

    let find_placed = |s: &mut Sessions, id: &str| match s
        .handle(crate::api::Request::Session(crate::api::SessionReq::List))
        .unwrap()
    {
        crate::api::Reply::Snapshot { sessions, .. } => sessions
            .into_iter()
            .find(|row| row.id == id)
            .and_then(|row| row.placed_by),
        other => panic!("expected Reply::Snapshot, got {other:?}"),
    };

    // 1. default_local leaves placed_by unset.
    let mut default_reply = crate::api::Reply::Started {
        session: local_session.clone(),
        placed: None,
    };
    crate::sessions::placement::record_placed_by(
        &mut sessions,
        &mut default_reply,
        &PlacedReply::simple(&MachineRef::Local, "default_local", vec![]),
    );
    let crate::api::Reply::Started { session: s, .. } = &default_reply else {
        panic!("expected Started");
    };
    assert_eq!(s.placed_by, None);
    assert_eq!(find_placed(&mut sessions, &local_id), None);

    // 2. Non-default local placement updates reply, in-memory entry, and persists on disk.
    let mut local_reply = crate::api::Reply::Started {
        session: local_session.clone(),
        placed: None,
    };
    crate::sessions::placement::record_placed_by(
        &mut sessions,
        &mut local_reply,
        &PlacedReply::simple(
            &MachineRef::Local,
            "local_only",
            vec!["local: hands seat".into()],
        ),
    );
    let expected_local = crate::api::PlacedBy {
        rule: "local_only".into(),
        reason: Some("hands seat".into()),
    };
    let crate::api::Reply::Started { session: s, .. } = &local_reply else {
        panic!("expected Started");
    };
    assert_eq!(s.placed_by.as_ref(), Some(&expected_local));
    assert_eq!(
        find_placed(&mut sessions, &local_id).as_ref(),
        Some(&expected_local)
    );
    let _ = sessions.handle(crate::api::Request::Session(
        crate::api::SessionReq::Close {
            id: local_id.clone(),
        },
    ));
    drop(sessions);

    // Reloading from disk preserves persisted placed_by.
    let mut reopened = Sessions::open(&home).unwrap();
    assert_eq!(
        find_placed(&mut reopened, &local_id).as_ref(),
        Some(&expected_local)
    );
    drop(reopened);

    // 3. Remote placement records in remote.placed_by cache and hydrates remote.cache rows.
    let mut sessions = Sessions::open(&home).unwrap();
    let mut remote_row = local_session.clone();
    remote_row.id = "remote-sess-1".into();
    remote_row.machine = Some("studio".into());
    remote_row.placed_by = None;
    sessions
        .remote
        .cache
        .insert("studio".into(), vec![remote_row.clone()]);

    let mut remote_reply = crate::api::Reply::Started {
        session: remote_row.clone(),
        placed: None,
    };
    crate::sessions::placement::record_placed_by(
        &mut sessions,
        &mut remote_reply,
        &PlacedReply::simple(
            &MachineRef::alias("studio"),
            "balanced",
            vec!["studio: 0 of 4, prefer".into()],
        ),
    );
    let expected_remote = crate::api::PlacedBy {
        rule: "balanced".into(),
        reason: Some("0 of 4, prefer".into()),
    };
    assert_eq!(
        sessions.remote.placed_by.get("remote-sess-1"),
        Some(&expected_remote)
    );
    assert_eq!(
        sessions.remote.cache["studio"][0].placed_by.as_ref(),
        Some(&expected_remote)
    );
    let hydrated = with_remote_placed_by(&remote_row, &sessions.remote.placed_by);
    assert_eq!(hydrated.placed_by.as_ref(), Some(&expected_remote));

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn protocol_two_peer_accepted_for_ordinary_placed_start_and_refused_for_typed_permission_mode() {
    let prev_proto = PROTOCOL - 1;
    assert!(
        crate::machines::channel::accepts(prev_proto),
        "previous protocol {prev_proto} must be accepted by channel::accepts"
    );

    let mut studio_snap = snap("studio", 0, 0, 16, None);
    studio_snap.machine.protocol = prev_proto;
    let mut studio_facts = facts_peer("studio", LinkAccess::FullAccess, studio_snap);
    studio_facts.protocol = Some(prev_proto);

    let mut old_snap = snap("ancient", 0, 0, 16, None);
    old_snap.machine.protocol = PROTOCOL - 2;
    let mut old_facts = facts_peer("ancient", LinkAccess::FullAccess, old_snap);
    old_facts.protocol = Some(PROTOCOL - 2);

    let fleet = base_fleet(vec![
        facts_local(snap("local", 4, 0, 16, None)),
        studio_facts,
        old_facts,
    ]);
    let policy = MetaFileV2::default();
    let places = base_places(&["studio", "ancient"]);
    let ask = base_ask(
        SeatClass::Worker,
        Target::Machine {
            alias: "studio".into(),
        },
        &[],
    );

    let decision = place(&ask, &fleet, &policy, &places).expect(
        "protocol-2 peer must be accepted for ordinary placed starts instead of update_needed",
    );
    assert_eq!(decision.machine, MachineRef::alias("studio"));

    let old_ask = base_ask(
        SeatClass::Worker,
        Target::Machine {
            alias: "ancient".into(),
        },
        &[],
    );
    let old_refusal = place(&old_ask, &fleet, &policy, &places)
        .expect_err("protocol-1 peer must still be refused with update_needed");
    assert!(
        old_refusal
            .candidates
            .iter()
            .find(|c| c.machine == MachineRef::alias("ancient"))
            .is_some_and(|c| c.blocked_by.iter().any(|b| b == "update_needed")),
        "protocol-{} peer must still be blocked with update_needed, got: {:?}",
        PROTOCOL - 2,
        old_refusal.candidates
    );

    // Typed permission_mode still strictly requires START_PERMISSION_MODE_PROTOCOL.
    let home =
        std::env::temp_dir().join(format!("nunchiro-proto2-typed-perm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut s = Sessions::open(&home).unwrap();
    s.remote.channels.insert(
        "studio".into(),
        crate::machines::Channel {
            state: crate::machines::ChannelState::Up,
            error: None,
            since_ms: 1,
            local_protocol: PROTOCOL,
            remote_protocol: Some(prev_proto),
            link: String::new(),
            remote_version: None,
            latency_ms: None,
            slot: 1,
            old_address: false,
            peer: None,
            remote_chat: false,
        },
    );
    let err = crate::machines::check_remote_start_permission_mode(&s, "studio")
        .expect_err("protocol-2 peer must still be refused for typed permission_mode");
    assert_eq!(
        err,
        crate::api::RefusalCode::UnsupportedVersion.format(&format!(
            "studio runs an older Nunchiro (protocol {prev_proto}) without typed start permission_mode support"
        )),
    );
    let _ = std::fs::remove_dir_all(&home);
}
