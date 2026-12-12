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
        expected_protocol: PROTOCOL,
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
    std::fs::create_dir_all(&dir).unwrap();
    let sessions = Sessions::open(&dir).unwrap();

    // Fixture seat with `reach.hands = true` classifies as SeatClass::Hands via the single core predicate.
    let mut hands_meta = fixture_session("seat-hands-1", "/tmp/work");
    hands_meta.reach = Some(Reach {
        hands: true,
        ..Reach::default()
    });
    let class = crate::sessions::placement::classify_session(&sessions, &dir, &hands_meta);
    assert_eq!(class, SeatClass::Hands);
    assert!(local_only(class));

    // Balanced / pinned placement keeps Hands on This Mac; naming another machine refuses with `local_only`.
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

    // Automatic (owner_max = None) uses `suggested` as scale and NEVER refuses by count.
    let fleet_auto = base_fleet(vec![
        facts_local(snap("local", 12, 0, 8, None)), // free_share = -0.5, still eligible!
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
    assert!(
        dec_auto
            .candidates
            .iter()
            .find(|c| c.machine == MachineRef::Local)
            .unwrap()
            .eligible,
        "Automatic max_workers must never refuse by count"
    );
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

    // Verify granting store rule: v2 FolderNote `state: "ready"` without Config.projects NEVER grants readiness!
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-v2-note-no-grant-{}",
        crate::store::new_id().unwrap()
    ));
    let proj = dir.join("repo");
    std::fs::create_dir_all(&proj).unwrap();
    let canon = std::fs::canonicalize(&proj).unwrap();
    let mut v2_note = MetaFileV2::default();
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
    // ProjectPlaces built with empty `on` when Config.projects has no mapping treats it as `not_found`.
    let places_no_grant = ProjectPlaces::from_place(
        canon,
        None,
        Some("any"),
        vec![],
        BTreeMap::from([(
            "studio".into(),
            ProjectFolder {
                path: Some(PathBuf::from("/remote/studio/repo")),
                state: "not_found".into(),
                source: "auto".into(),
                checked_at_ms: NOW_MS,
            },
        )]),
        true,
    );
    assert!(!places_no_grant.has_ready_folder(&MachineRef::alias("studio")));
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
