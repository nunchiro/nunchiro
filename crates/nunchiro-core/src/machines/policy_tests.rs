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
        Self(fs::canonicalize(&dir).unwrap_or(dir))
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

/// Settings shows no pacing control, as no start reads the value: a stored one loads and stays through another change.
#[test]
fn stored_pacing_loads_and_another_policy_change_keeps_it() {
    let h = TempHome::new("pol-pace");
    let raw = serde_json::json!({ "version": 2, "this_machine": { "pacing": "off" } });
    fs::write(path_v2(h.path()), raw.to_string()).unwrap();
    let mut v2 = load_v2(h.path()).unwrap();
    assert_eq!(v2.this_machine.pacing, Pacing::Off);
    let patch: PolicyPatch =
        serde_json::from_value(serde_json::json!({ "max_workers": 3 })).unwrap();
    apply_policy_patch(&mut v2.this_machine, &mut v2.fleet, &patch).unwrap();
    save_v2(h.path(), &v2).unwrap();
    let back = load_v2(h.path()).unwrap().this_machine;
    assert_eq!((back.pacing, back.max_workers), (Pacing::Off, Some(3)));
}

/// What the command line sends: a value that nobody named is not on the wire, so the core keeps it. A named "clear" is.
#[test]
fn a_change_of_one_value_keeps_the_others_over_the_wire() {
    let sent = |request: &Request| -> Request {
        serde_json::from_str(&serde_json::to_string(request).unwrap()).unwrap()
    };
    let set = |patch: PolicyPatch| {
        let request = sent(&Request::Machine(crate::api::MachineReq::MachinePolicy {
            action: Action::Set {
                target: meta::MetaTarget::ThisMac,
                patch,
            },
        }));
        let Request::Machine(crate::api::MachineReq::MachinePolicy {
            action: Action::Set { patch, .. },
        }) = request
        else {
            panic!("another request")
        };
        let mut policy = MachinePolicy {
            role_note: Some("Primary".into()),
            max_workers: Some(3),
            heavy_jobs: Some(2),
            ..Default::default()
        };
        apply_policy_patch(&mut policy, &mut Fleet::default(), &patch).unwrap();
        policy
    };
    let after = set(PolicyPatch {
        disk_low_gb: Some(Some(20)),
        ..Default::default()
    });
    assert_eq!(after.role_note.as_deref(), Some("Primary"));
    assert_eq!((after.max_workers, after.heavy_jobs), (Some(3), Some(2)));
    assert_eq!(after.disk_low_gb, Some(20));
    let after = set(PolicyPatch {
        heavy_jobs: Some(None),
        ..Default::default()
    });
    assert_eq!((after.max_workers, after.heavy_jobs), (Some(3), None));

    let request = sent(&Request::Machine(crate::api::MachineReq::MachineMetaSet {
        target: meta::MetaTarget::ThisMac,
        role_note: Some(Some("Primary".into())),
        max_workers: None,
        display_name: None,
    }));
    let Request::Machine(crate::api::MachineReq::MachineMetaSet { max_workers, .. }) = request
    else {
        panic!("another request")
    };
    assert_eq!(max_workers, None, "kept, not cleared");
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

    let eff_batt = effective_policy(&default_pol, &BTreeSet::from(["on_battery".into()]), 2);
    assert_eq!(eff_batt.placement, Placement::Avoid);
    assert_eq!(eff_batt.heavy_jobs, 2);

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
        2,
    );
    assert_eq!(eff1.placement, Placement::Avoid);
    assert_eq!(eff1.max_workers, Some(4));
    assert_eq!(eff1.heavy_jobs, 2);
    assert_eq!(eff1.applied_conditions, vec!["on_battery"]);

    // Order independence when both on_battery and disk_low are active -> strict minimum wins.
    let both = BTreeSet::from(["on_battery".into(), "disk_low".into()]);
    let eff2 = effective_policy(&strict_base, &both, 2);
    assert_eq!(eff2.placement, Placement::Off);
    assert_eq!(eff2.max_workers, Some(2));
    assert_eq!(eff2.heavy_jobs, 1);

    let mut reversed = strict_base.clone();
    reversed.when.as_mut().unwrap().reverse();
    let eff2_rev = effective_policy(&reversed, &both, 2);
    assert_eq!(eff2.placement, eff2_rev.placement);
    assert_eq!(eff2.max_workers, eff2_rev.max_workers);
    assert_eq!(eff2.heavy_jobs, eff2_rev.heavy_jobs);

    // C3 / Fable S3: Automatic (`heavy_jobs: None`) must NEVER be widened by a `when` rule!
    let auto_heavy = MachinePolicy {
        heavy_jobs: None,
        when: Some(vec![When {
            r#if: "on_battery".into(),
            set: Adjust {
                heavy_jobs: Some(64),
                ..Default::default()
            },
            ..Default::default()
        }]),
        ..Default::default()
    };
    let eff_auto = effective_policy(&auto_heavy, &BTreeSet::from(["on_battery".into()]), 2);
    assert_eq!(
        eff_auto.heavy_jobs, 2,
        "Automatic heavy_jobs (auto_slots=2) must never widen to 64"
    );
    let auto_narrow = MachinePolicy {
        heavy_jobs: None,
        when: Some(vec![When {
            r#if: "on_battery".into(),
            set: Adjust {
                heavy_jobs: Some(1),
                ..Default::default()
            },
            ..Default::default()
        }]),
        ..Default::default()
    };
    assert_eq!(
        effective_policy(&auto_narrow, &BTreeSet::from(["on_battery".into()]), 2).heavy_jobs,
        1
    );

    // effective_heavy_slots never widens above automatic baseline either.
    assert_eq!(
        effective_heavy_slots(&strict_base, &BTreeSet::from(["on_battery".into()]), 2),
        2
    );
    assert_eq!(effective_heavy_slots(&strict_base, &both, 2), 1);
    assert_eq!(
        effective_heavy_slots(&auto_heavy, &BTreeSet::from(["on_battery".into()]), 2),
        2
    );
}

fn synth_schema_value(
    node: &serde_json::Value,
    defs: &serde_json::Map<String, serde_json::Value>,
    depth: usize,
) -> serde_json::Value {
    if depth > 16 {
        return serde_json::json!({"op": "list"});
    }
    if let Some(c) = node.get("const") {
        return c.clone();
    }
    if let Some(arr) = node.get("enum").and_then(serde_json::Value::as_array)
        && let Some(first) = arr.first()
    {
        return first.clone();
    }
    if let Some(r) = node.get("$ref").and_then(serde_json::Value::as_str) {
        let name = r.trim_start_matches("#/$defs/");
        if name == "Request" {
            return serde_json::json!({"op": "list"});
        }
        if let Some(target) = defs.get(name) {
            return synth_schema_value(target, defs, depth + 1);
        }
    }
    if let Some(arr) = node
        .get("oneOf")
        .or_else(|| node.get("anyOf"))
        .and_then(serde_json::Value::as_array)
    {
        for opt in arr {
            if opt.get("type").and_then(serde_json::Value::as_str) == Some("null") {
                continue;
            }
            return synth_schema_value(opt, defs, depth + 1);
        }
        return serde_json::Value::Null;
    }
    let ty = node.get("type");
    let primary = match ty {
        Some(serde_json::Value::String(s)) => Some(s.as_str()),
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .filter_map(serde_json::Value::as_str)
            .find(|&t| t != "null"),
        _ => None,
    };
    match primary {
        Some("string") => serde_json::json!("s"),
        Some("integer") | Some("number") => serde_json::json!(1),
        Some("boolean") => serde_json::json!(false),
        Some("array") => serde_json::json!([]),
        Some("null") => serde_json::Value::Null,
        Some("object") | None => {
            let mut obj = serde_json::Map::new();
            let req_keys: BTreeSet<&str> = node
                .get("required")
                .and_then(serde_json::Value::as_array)
                .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
                .unwrap_or_default();
            if let Some(props) = node
                .get("properties")
                .and_then(serde_json::Value::as_object)
            {
                for (k, v) in props {
                    if req_keys.contains(k.as_str()) || v.get("const").is_some() {
                        obj.insert(k.clone(), synth_schema_value(v, defs, depth + 1));
                    }
                }
            }
            serde_json::Value::Object(obj)
        }
        _ => serde_json::Value::Null,
    }
}

#[test]
fn read_only_link_refuses_every_non_read_request() {
    let h = TempHome::new("pol-ro-all4");
    seed_read_only(h.path(), "vps");

    // Exhaustive check over EVERY SINGLE Request op in the wire schema (no untested ops_seen!).
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/api/nunchiro-api.schema.json"
    ))
    .unwrap();
    let defs = schema["$defs"].as_object().unwrap();
    let allowed_read_ops: BTreeSet<&str> = BTreeSet::from([
        "health",
        "links",
        "list",
        "snapshot",
        "folder_probe",
        "read",
        "agent_read",
        "agent_get",
        "agent_list",
        "chat_page",
        "session_context",
        "account_usage",
        "usage_detail",
    ]);
    let mut ops_seen = BTreeSet::new();
    let mut tested_ops = BTreeSet::new();
    for variant in schema["$defs"]["Request"]["oneOf"].as_array().unwrap() {
        let Some(op) = variant["properties"]["op"]["const"].as_str() else {
            continue;
        };
        ops_seen.insert(op.to_string());
        if op == "forwarded" {
            // Test BOTH a forwarded read (allowed) and a forwarded mutation (refused).
            let fwd_read = Request::Machine(crate::api::MachineReq::Forwarded {
                caller: machines::Caller {
                    id: "c1".into(),
                    project: PathBuf::from("/p"),
                    permission_answers: false,
                    after_reading: None,
                    access: None,
                },
                request: Box::new(Request::Session(crate::api::SessionReq::List)),
            });
            assert!(read_only::is_read(&fwd_read));
            assert!(read_only::check_read_only_send(h.path(), "vps", &fwd_read).is_ok());

            let fwd_mut = Request::Machine(crate::api::MachineReq::Forwarded {
                caller: machines::Caller {
                    id: "c1".into(),
                    project: PathBuf::from("/p"),
                    permission_answers: false,
                    after_reading: None,
                    access: None,
                },
                request: Box::new(Request::Session(crate::api::SessionReq::Close {
                    id: "s1".into(),
                })),
            });
            assert!(!read_only::is_read(&fwd_mut));
            let err = read_only::check_read_only_send(h.path(), "vps", &fwd_mut).unwrap_err();
            assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::ReadOnlyLink));
            tested_ops.insert(op.to_string());
            continue;
        }
        let sample_val = synth_schema_value(variant, defs, 0);
        let req: Request = serde_json::from_value(sample_val.clone()).unwrap_or_else(|e| {
            panic!("failed to synthesize Request for op {op:?} from {sample_val}: {e}")
        });
        if allowed_read_ops.contains(op) {
            assert!(read_only::is_read(&req), "expected read op {op:?}");
            assert!(
                read_only::check_read_only_send(h.path(), "vps", &req).is_ok(),
                "expected read op {op:?} to pass check_read_only_send"
            );
        } else {
            assert!(!read_only::is_read(&req), "op {op:?} must NOT be a read");
            let err = read_only::check_read_only_send(h.path(), "vps", &req)
                .expect_err(&format!("op {op:?} must be refused on ReadOnly link"));
            assert_eq!(
                RefusalCode::parse(&err),
                Some(RefusalCode::ReadOnlyLink),
                "op {op:?} returned wrong refusal: {err}"
            );
        }
        tested_ops.insert(op.to_string());
    }
    assert!(ops_seen.len() > 100);
    assert_eq!(
        tested_ops, ops_seen,
        "every single op in nunchiro-api.schema.json must be exercised"
    );

    // Fable S8 + Carbon S5: project/data file reads and diff reads MUST be refused on ReadOnly links!
    for file_req in [
        Request::Chat(crate::api::ChatReq::DiffList {
            session: "s1".into(),
            scope: Default::default(),
            git: false,
            fresh: false,
        }),
        Request::Chat(crate::api::ChatReq::DiffFile {
            session: "s1".into(),
            path: "a.rs".into(),
            scope: Default::default(),
        }),
        Request::FilesList {
            root: "data".into(),
            path: String::new(),
        },
        Request::FileRead {
            root: "data".into(),
            path: "a.rs".into(),
        },
        Request::FilesSearch {
            root: "s1".into(),
            query: "fn".into(),
            path: String::new(),
            names: false,
        },
    ] {
        assert!(!read_only::is_read(&file_req), "must refuse {file_req:?}");
        let err = read_only::check_read_only_send(h.path(), "vps", &file_req).unwrap_err();
        assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::ReadOnlyLink));
        assert!(
            err.contains("nunchiro machines link"),
            "refusal should mention CLI recovery path: {err}"
        );
    }

    // Representative non-read requests across all 4 send paths.
    let start_req: Request = serde_json::from_value(serde_json::json!({
        "op": "start",
        "session": { "kind": "claude", "project": "/p", "label": "w" }
    }))
    .unwrap();
    let non_reads: Vec<Request> = vec![
        start_req.clone(),
        Request::Session(crate::api::SessionReq::StartAnyway {
            start: Box::new(start_req.clone()),
        }),
        Request::Machine(crate::api::MachineReq::MachineStart {
            access: MachineAccess::ApprovalRequired,
            start: Box::new(start_req.clone()),
        }),
        Request::Machine(crate::api::MachineReq::Admit {
            cap: Some(2),
            start: Box::new(start_req.clone()),
        }),
        Request::Machine(crate::api::MachineReq::Forwarded {
            caller: machines::Caller {
                id: "c1".into(),
                project: PathBuf::from("/p"),
                permission_answers: false,
                after_reading: None,
                access: None,
            },
            request: Box::new(start_req.clone()),
        }),
        Request::Session(crate::api::SessionReq::AgentPrompt {
            id: "s1".into(),
            text: "hi".into(),
        }),
        Request::Session(crate::api::SessionReq::AgentSend {
            id: "s1".into(),
            text: "hi".into(),
        }),
        Request::Chat(crate::api::ChatReq::SteerNow {
            id: "s1".into(),
            text: "now".into(),
            seen: vec![],
        }),
        Request::Chat(crate::api::ChatReq::SendText {
            id: "s1".into(),
            text: "hi".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
        Request::Chat(crate::api::ChatReq::SendKeys {
            id: "s1".into(),
            keys: vec!["Enter".into()],
            seen: vec![],
            composer: false,
        }),
        Request::Session(crate::api::SessionReq::AgentKeys {
            id: "s1".into(),
            keys: vec!["Enter".into()],
        }),
        Request::Session(crate::api::SessionReq::Close { id: "s1".into() }),
        Request::Session(crate::api::SessionReq::Resize {
            id: "s1".into(),
            cols: 80,
            rows: 24,
        }),
        Request::Session(crate::api::SessionReq::Label {
            id: "s1".into(),
            label: "x".into(),
        }),
        Request::Session(crate::api::SessionReq::SwitchModel {
            id: "s1".into(),
            model: Some("sonnet".into()),
            effort: None,
            fast: None,
            ultracode: None,
        }),
        Request::Permission(crate::api::PermissionReq::SetMode {
            id: "s1".into(),
            mode: "auto".into(),
        }),
        Request::Chat(crate::api::ChatReq::SessionContext {
            id: "s1".into(),
            refresh: true,
        }),
        Request::Chat(crate::api::ChatReq::HandoffPreview {
            id: "s1".into(),
            through: None,
            last_five: true,
        }),
        Request::Approval(crate::api::ApprovalReq::Answer {
            item: "i1".into(),
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        }),
        Request::Approval(crate::api::ApprovalReq::WindowAnswer {
            item: "i1".into(),
            answer: crate::queue::Answer::AllowOnce,
            confirmed: true,
        }),
        Request::FileWrite {
            root: "s1".into(),
            path: "a.rs".into(),
            text: "x".into(),
            hash: "h".into(),
        },
        Request::Machine(crate::api::MachineReq::RemoteService { restart: false }),
        Request::Machine(crate::api::MachineReq::RemoteService { restart: true }),
        Request::Machine(crate::api::MachineReq::MachineSettings {
            machine: String::new(),
            inner: Box::new(Request::QuitSettings {
                patch: Default::default(),
            }),
        }),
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
        Request::Session(crate::api::SessionReq::AgentPrompt {
            id: "s1".into(),
            text: "hi".into(),
        }),
        Request::Chat(crate::api::ChatReq::SteerNow {
            id: "s1".into(),
            text: "now".into(),
            seen: vec![],
        }),
        Request::Session(crate::api::SessionReq::Close { id: "s1".into() }),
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
    let vps = "vps".to_string();
    let read = crate::api::MachineReq::RoleSkillsSeen.into();
    let err = settings::dispatch(&sessions, h.path(), true, vps, read, &stopping).unwrap_err();
    assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::ReadOnlyLink));

    // Path 4: channel request path (`machines::send` with ControlPath master)
    {
        let mut s = sessions.lock().unwrap();
        s.remote.channels.insert(
            "vps".into(),
            Channel {
                link: String::new(),
                state: ChannelState::Up,
                since_ms: 1,
                error: None,
                local_protocol: machines::PROTOCOL,
                remote_protocol: Some(machines::PROTOCOL),
                remote_version: Some("0.1.101".into()),
                latency_ms: Some(10),
                slot: 0,
                old_address: false,
                peer: None,
                remote_chat: true,
            },
        );
    }
    let ch_err = machines::dispatch(
        &sessions,
        h.path(),
        true,
        "",
        "vps".into(),
        Request::Chat(crate::api::ChatReq::SendText {
            id: "s1".into(),
            text: "hello".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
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
        Request::Chat(crate::api::ChatReq::SteerNow {
            id: "s1".into(),
            text: "pivot".into(),
            seen: vec![],
        }),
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

#[test]
fn c2_case_insensitive_and_host_alias_read_only_and_trust_pin_protection() {
    let h = TempHome::new("pol-c2");
    seed_read_only(h.path(), "vps");
    let v2 = load_v2(h.path()).unwrap();

    // Case-insensitive match on alias AND on ReadOnlyLink.host.
    assert!(v2.is_read_only("vps"));
    assert!(v2.is_read_only("VPS"));
    assert!(v2.is_read_only("Vps"));
    assert!(v2.is_read_only("vps.local"));
    assert!(v2.is_read_only("VPS.local"));
    assert!(v2.is_read_only("VPS.LOCAL"));

    // check_read_only_send refuses dialing mixed-case alias OR ro.host directly!
    for target in ["vps", "VPS", "vps.local", "VPS.local"] {
        let err = read_only::check_read_only_send(
            h.path(),
            target,
            &Request::Session(crate::api::SessionReq::Close { id: "s1".into() }),
        )
        .unwrap_err();
        assert_eq!(
            RefusalCode::parse(&err),
            Some(RefusalCode::ReadOnlyLink),
            "target {target} must be refused"
        );
    }

    // AddMachine refuses case-colliding alias and host matching a ReadOnly peer.
    let sessions = Arc::new(Mutex::new(Sessions::open(h.path()).unwrap()));
    {
        let mut s = sessions.lock().unwrap();
        let err_alias = s
            .handle(Request::Machine(crate::api::MachineReq::AddMachine {
                alias: "VPS".into(),
                host: "other.local".into(),
                user: None,
                port: None,
                replace: false,
            }))
            .unwrap_err();
        assert!(err_alias.contains("read-only"), "{err_alias}");

        let err_host = s
            .handle(Request::Machine(crate::api::MachineReq::AddMachine {
                alias: "sneaky".into(),
                host: "VPS.local".into(),
                user: None,
                port: None,
                replace: false,
            }))
            .unwrap_err();
        assert!(err_host.contains("read-only"), "{err_host}");
    }

    // apply_link refuses creating a writable alias colliding with ReadOnly alias/host.
    let link_err = crate::sessions::machine_links::dispatch_policy(
        h.path(),
        true,
        "",
        Action::Link {
            from: None,
            to: "VPS".into(),
            access: LinkAccess::Manual,
            host: Some("other.local".into()),
            user: None,
            port: None,
            transport: None,
            preview_folders: BTreeMap::new(),
        },
        || sessions.lock().map_err(|_| "lock".into()),
    )
    .unwrap_err();
    assert!(link_err.contains("collides"), "{link_err}");

    let host_err = crate::sessions::machine_links::dispatch_policy(
        h.path(),
        true,
        "",
        Action::Link {
            from: None,
            to: "bypass".into(),
            access: LinkAccess::Manual,
            host: Some("VPS.local".into()),
            user: None,
            port: None,
            transport: None,
            preview_folders: BTreeMap::new(),
        },
        || sessions.lock().map_err(|_| "lock".into()),
    )
    .unwrap_err();
    assert!(host_err.contains("conflicts"), "{host_err}");

    // MachineTrust (`share::trust` and `share::commit`) refuses overwriting `known_hosts.d/<ro_alias>` in any case!
    let pin = machines::share::known_hosts(h.path(), "vps");
    fs::create_dir_all(pin.parent().unwrap()).unwrap();
    fs::write(&pin, "vps.local ssh-ed25519 ORIGINAL\n").unwrap();
    let blob = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
    let fp = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";
    let link = format!("nunchiro-machine:v1?host=vps.local&user=me&port=22&hostkey={fp}&label=vps");
    for alias in ["vps", "VPS"] {
        let trust_err = machines::share::trust(&sessions, h.path(), alias, &link).unwrap_err();
        assert!(trust_err.contains("already named"), "{trust_err}");
        let commit_err = machines::share::commit(
            &sessions,
            h.path(),
            alias,
            "vps.local",
            &format!("vps.local ssh-ed25519 {blob}\n"),
            fp,
        )
        .unwrap_err();
        assert!(commit_err.contains("already named"), "{commit_err}");
    }
    assert_eq!(
        fs::read_to_string(&pin).unwrap(),
        "vps.local ssh-ed25519 ORIGINAL\n"
    );
}

#[test]
fn mf2_labels_remove_sanitized_bounded_and_fleet_first_in_summary() {
    let bad = PolicyPatch {
        labels_remove: vec!["BAD LABEL\nINJECT".into()],
        ..Default::default()
    };
    assert!(bad.normalized().is_err());

    let too_many = PolicyPatch {
        labels_remove: (0..=LABELS_REMOVE_MAX).map(|i| format!("l{i}")).collect(),
        ..Default::default()
    };
    assert!(too_many.normalized().is_err());

    let big = PolicyPatch {
        fleet_runs_on: Some(FleetRunsOn::Any),
        role_note: Some(Some("Build box".into())),
        labels_add: (0..16).map(|i| format!("gpu-worker-{i:02}")).collect(),
        labels_remove: (0..32).map(|i| format!("old-label-{i:02}")).collect(),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let too_long = big.summarize().unwrap_err();
    assert!(
        too_long.contains("exceeds"),
        "overlong proposal summary must be refused, not truncated: {too_long}"
    );

    let fit = PolicyPatch {
        fleet_runs_on: Some(FleetRunsOn::Any),
        role_note: Some(Some(format!("a{}\u{E000}b", "\u{00A0}".repeat(77)))),
        max_workers: Some(Some(64)),
        placement: Some(Placement::Avoid),
        ..Default::default()
    }
    .normalized()
    .unwrap();
    let summary = fit.summarize().unwrap();
    assert!(
        summary.starts_with("fleet.runs_on=any"),
        "fleet change must appear FIRST: {summary}"
    );
    assert!(
        summary.contains("max_workers=64") && summary.contains("placement=avoid"),
        "all fields must appear un-truncated: {summary}"
    );
    assert!(
        !summary.contains("\\u{"),
        "role_note must be formatted plainly without Debug escapes: {summary}"
    );
    assert!(
        summary.chars().count() <= SUMMARY_LEN_MAX,
        "summary exceeded cap: {}",
        summary.chars().count()
    );
}

#[test]
fn c5_symlink_cannot_bypass_excluded_and_preview_folders_bounded_in_all_arms() {
    let h = TempHome::new("pol-c5");
    let real_dir = h.path().join("real-proj");
    fs::create_dir_all(&real_dir).unwrap();
    let canon_dir = fs::canonicalize(&real_dir).unwrap();
    let sym_dir = h.path().join("sym-proj");
    std::os::unix::fs::symlink(&real_dir, &sym_dir).unwrap();

    let mut v2 = MetaFileV2::new();
    v2.machines
        .entry("studio".into())
        .or_default()
        .folders
        .insert(
            canon_dir.clone(),
            FolderNote {
                path: None,
                state: "removed".into(),
                source: FolderSource::Excluded,
                checked_at_ms: 1,
                extra: serde_json::Map::new(),
            },
        );

    // Passing the symlink path in preview_folders must match the canonical Excluded tombstone!
    let mut projects = BTreeMap::new();
    let mut preview = BTreeMap::new();
    preview.insert(sym_dir.clone(), vec![PathBuf::from("/remote/proj")]);
    apply_link_time_preview(&mut v2, "studio", &mut projects, &preview, true, true, 2).unwrap();
    assert!(
        projects.is_empty(),
        "symlink path must NOT bypass Excluded tombstone: {projects:?}"
    );

    // Bad paths in 0-match and multi-match arms must be rejected.
    for candidates in [vec![], vec![PathBuf::from("/r/a"), PathBuf::from("/r/b")]] {
        let mut bad_preview = BTreeMap::new();
        bad_preview.insert(PathBuf::from("/ok/../escape"), candidates);
        assert!(
            apply_link_time_preview(
                &mut v2,
                "studio",
                &mut projects,
                &bad_preview,
                true,
                true,
                3
            )
            .is_err(),
            "bad path in non-1 arm must fail"
        );
    }

    // Oversized (> 64) 0-match preview_folders must be refused.
    let mut huge_preview = BTreeMap::new();
    for i in 0..=MAX_MACHINE_FOLDERS {
        huge_preview.insert(PathBuf::from(format!("/proj/{i}")), vec![]);
    }
    assert!(
        apply_link_time_preview(
            &mut v2,
            "studio",
            &mut projects,
            &huge_preview,
            true,
            true,
            4
        )
        .is_err(),
        "oversized 0-match preview_folders must be refused"
    );
}

#[test]
fn s2_s4_s1_narrow_widen_preserves_folders_caps_over_64_and_legacy_forget_read_only() {
    let h = TempHome::new("pol-s24");
    let proj = h.path().join("proj");
    fs::create_dir_all(&proj).unwrap();
    let canon_proj = fs::canonicalize(&proj).unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(h.path()).unwrap()));

    // Link studio as Manual, map a folder, narrow to ReadOnly, then re-widen to Manual -> folder preserved!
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
    crate::sessions::machine_links::dispatch_policy(
        h.path(),
        true,
        "",
        Action::FolderSet {
            machine: "studio".into(),
            project: canon_proj.clone(),
            remote_path: Some(PathBuf::from("/remote/proj")),
        },
        || sessions.lock().map_err(|_| "lock".into()),
    )
    .unwrap();
    crate::sessions::machine_links::dispatch_policy(
        h.path(),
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
        || sessions.lock().map_err(|_| "lock".into()),
    )
    .unwrap();
    assert!(is_read_only(h.path(), "studio").unwrap());
    crate::sessions::machine_links::dispatch_policy(
        h.path(),
        true,
        "",
        Action::Link {
            from: None,
            to: "studio".into(),
            access: LinkAccess::Manual,
            host: None,
            user: None,
            port: None,
            transport: None,
            preview_folders: BTreeMap::new(),
        },
        || sessions.lock().map_err(|_| "lock".into()),
    )
    .unwrap();
    assert_eq!(
        sessions
            .lock()
            .unwrap()
            .machine_config("studio")
            .projects
            .get(&canon_proj),
        Some(&PathBuf::from("/remote/proj"))
    );

    // Preserve the configured maximum on disk, but admit within the machine budget.
    let mut v2 = load_v2(h.path()).unwrap();
    v2.this_machine.max_workers = Some(96);
    save_v2(h.path(), &v2).unwrap();
    assert_eq!(
        load_v2(h.path()).unwrap().this_machine.max_workers,
        Some(96)
    );
    let limit = machines::health::collect_counts(h.path(), 0, 0)
        .capacity
        .limit;
    assert_eq!(
        machines::admission::effective_cap(h.path(), None).unwrap(),
        Some(96.min(limit))
    );

    // Carbon N3 & C4: validate_role_note strips invisible Unicode Tag/BiDi/zero-width chars;
    // validate_v2 rejects raw hidden chars on disk + bad display_name + bad ro.transport.
    assert_eq!(
        meta::validate_role_note(
            "GPU\u{202E}box\u{E0041}\u{200B}\u{FEFF}\u{061C}\u{2060}\u{2028}\u{2029}"
        )
        .unwrap(),
        Some("GPUbox".into())
    );
    assert_eq!(meta::validate_role_note("\u{200B}\u{E0041}").unwrap(), None);
    let mut bad_v2 = load_v2(h.path()).unwrap();
    bad_v2
        .machines
        .entry("studio".into())
        .or_default()
        .display_name = Some("bad\u{E0041}name".into());
    assert!(save_v2(h.path(), &bad_v2).is_err());
    let mut bad_tr = load_v2(h.path()).unwrap();
    bad_tr.machines.entry("ro-tr".into()).or_default().read_only = Some(ReadOnlyLink {
        transport: "exec;rm".into(),
        ..Default::default()
    });
    assert!(save_v2(h.path(), &bad_tr).is_err());

    // Carbon S4: legacy ForgetMachine cleanly removes a ReadOnly machine.
    seed_read_only(h.path(), "robox");
    assert!(is_read_only(h.path(), "robox").unwrap());
    crate::sessions::forget_machine(&sessions, "robox").unwrap();
    assert!(!is_read_only(h.path(), "robox").unwrap());
}

#[test]
fn usage_reads_allowed_on_read_only_link_and_refused_to_agents() {
    let h = TempHome::new("pol-ro-usage");
    seed_read_only(h.path(), "vps");

    let reqs = [
        Request::AccountUsage {
            limits: false,
            refresh: false,
            cached: false,
        },
        Request::AccountUsage {
            limits: false,
            refresh: true,
            cached: false,
        },
        Request::AccountUsage {
            limits: true,
            refresh: false,
            cached: false,
        },
        Request::UsageDetail {
            days: 30,
            account: None,
            sessions: None,
        },
    ];
    let mut sessions = crate::sessions::Sessions::open(h.path()).unwrap();
    let caller = crate::grants::Caller {
        id: "agent-sess-1".into(),
        project: h.path().to_path_buf(),
    };
    for req in &reqs {
        assert!(
            read_only::is_read(req),
            "expected read-only usage op: {req:?}"
        );
        assert!(
            read_only::check_read_only_send(h.path(), "vps", req).is_ok(),
            "owner usage read should pass ReadOnly link check: {req:?}"
        );
        assert!(
            sessions.check_agent(&caller, req).is_err(),
            "session agent must be refused local usage read: {req:?}"
        );
        assert!(
            sessions
                .remote_authorize(Some(&caller), "vps", None, req)
                .is_err(),
            "session agent must be refused remote usage read: {req:?}"
        );
        let frame = serde_json::json!({ "id": 1, "request": req }).to_string();
        assert!(
            crate::http::browser::allowed(&frame).is_err(),
            "paired browser must be refused usage read: {req:?}"
        );
    }
}

#[test]
fn display_name_set_clear_persists_across_reopen_and_rejects_bad_input() {
    use crate::api::{Reply, Request};
    use crate::sessions::machine_links::dispatch_policy;

    let h = TempHome::new("pol-display-name");
    let proj = h.path().join("proj");
    fs::create_dir_all(&proj).unwrap();

    let sessions = std::sync::Mutex::new(Sessions::open(h.path()).unwrap());
    let lock = || sessions.lock().map_err(|_| "lock".to_string());
    {
        let mut s = lock().unwrap();
        s.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
            alias: "studio".into(),
            host: "studio.local".into(),
            user: None,
            port: None,
            replace: false,
        }))
        .unwrap();
    }
    seed_read_only(h.path(), "robox");

    let parse_policy = |val: serde_json::Value| -> Action { serde_json::from_value(val).unwrap() };

    // 1. Set trimmed display_name for This Mac, writable peer, and read-only peer.
    dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "this_mac" },
            "display_name": "  Home Studio  "
        })),
        lock,
    )
    .unwrap();
    dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "alias", "alias": "studio" },
            "display_name": "  Build Mac  "
        })),
        lock,
    )
    .unwrap();
    dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "alias", "alias": "robox" },
            "display_name": "Watcher"
        })),
        lock,
    )
    .unwrap();

    let v2 = load_v2(h.path()).unwrap();
    assert_eq!(
        v2.machines
            .get("studio")
            .and_then(|e| e.display_name.as_deref()),
        Some("Build Mac")
    );
    assert_eq!(
        v2.machines
            .get("robox")
            .and_then(|e| e.display_name.as_deref()),
        Some("Watcher")
    );

    // 2. Reopen core and verify MachineList exposes display_name on local + peers.
    let reopened = Sessions::open(h.path()).unwrap();
    let Reply::Machines {
        machines, local, ..
    } = machines::list_cached(&reopened, None).unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    let local_json = serde_json::to_value(local.unwrap()).unwrap();
    assert_eq!(local_json["display_name"], "Home Studio");
    let studio_json =
        serde_json::to_value(machines.iter().find(|m| m.machine == "studio").unwrap()).unwrap();
    assert_eq!(studio_json["policy"]["display_name"], "Build Mac");
    let robox_json =
        serde_json::to_value(machines.iter().find(|m| m.machine == "robox").unwrap()).unwrap();
    assert_eq!(robox_json["policy"]["display_name"], "Watcher");

    // 3. Clearing with empty string, whitespace, and null removes display_name cleanly.
    let sessions2 = std::sync::Mutex::new(reopened);
    let lock2 = || sessions2.lock().map_err(|_| "lock".to_string());
    dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "this_mac" },
            "display_name": ""
        })),
        lock2,
    )
    .unwrap();
    dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "alias", "alias": "studio" },
            "display_name": "   "
        })),
        lock2,
    )
    .unwrap();
    dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "alias", "alias": "robox" },
            "display_name": null
        })),
        lock2,
    )
    .unwrap();

    let v2_cleared = load_v2(h.path()).unwrap();
    assert_eq!(
        v2_cleared
            .machines
            .get("studio")
            .and_then(|e| e.display_name.as_deref()),
        None
    );
    assert_eq!(
        v2_cleared
            .machines
            .get("robox")
            .and_then(|e| e.display_name.as_deref()),
        None
    );
    let s2_guard = sessions2.lock().unwrap();
    let Reply::Machines {
        machines: m2,
        local: l2,
        ..
    } = machines::list_cached(&s2_guard, None).unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    let l2_json = serde_json::to_value(l2.unwrap()).unwrap();
    assert!(l2_json.get("display_name").is_none());
    let st2_json =
        serde_json::to_value(m2.iter().find(|m| m.machine == "studio").unwrap()).unwrap();
    assert!(st2_json["policy"].get("display_name").is_none());
    drop(s2_guard);

    // 4. Rejects invisible tag, BiDi, zero-width, control, and oversize (>80 chars) names.
    for bad in [
        "bad\u{E0041}name".to_string(),
        "bad\u{202E}name".to_string(),
        "bad\u{200B}name".to_string(),
        "bad\nname".to_string(),
        "x".repeat(DISPLAY_NAME_MAX + 1),
    ] {
        let err = dispatch_policy(
            h.path(),
            true,
            "",
            parse_policy(serde_json::json!({
                "op": "set",
                "target": { "kind": "alias", "alias": "studio" },
                "display_name": bad
            })),
            lock2,
        )
        .unwrap_err();
        assert!(!err.is_empty(), "expected validation refusal");
    }

    // 5. Non-owner/session caller is refused for both Set and Propose.
    let err = dispatch_policy(
        h.path(),
        false,
        "session-tok",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "this_mac" },
            "display_name": "Hijacked"
        })),
        lock2,
    )
    .unwrap_err();
    assert!(err.contains("not granted"), "{err}");

    // 6. Fail closed when machine-meta.v2.json is corrupt.
    let v2_path = path_v2(h.path());
    let saved_bytes = fs::read(&v2_path).unwrap();
    fs::write(&v2_path, b"{not json").unwrap();
    let err = dispatch_policy(
        h.path(),
        true,
        "",
        parse_policy(serde_json::json!({
            "op": "set",
            "target": { "kind": "this_mac" },
            "display_name": "Valid"
        })),
        lock2,
    )
    .unwrap_err();
    assert!(err.contains("invalid machine metadata"), "{err}");
    fs::write(&v2_path, saved_bytes).unwrap();
}

#[test]
fn peer_display_name_reads_entry_only_and_rejects_peer_policy_display_name() {
    let mut v2 = MetaFileV2::new();
    v2.machines.insert(
        "studio".into(),
        MachineEntry {
            display_name: None,
            policy: MachinePolicy {
                display_name: Some("Stale Policy Name".into()),
                ..Default::default()
            },
            ..Default::default()
        },
    );

    let (dn, pol) = v2.status_display_and_policy("studio");
    assert_eq!(dn, None);
    assert_eq!(pol.unwrap().display_name, None);

    v2.machines.get_mut("studio").unwrap().display_name = Some("Canonical".into());
    let (dn2, pol2) = v2.status_display_and_policy("studio");
    assert_eq!(dn2.as_deref(), Some("Canonical"));
    assert_eq!(pol2.unwrap().display_name.as_deref(), Some("Canonical"));

    let h = TempHome::new("pol-peer-dn");
    assert!(save_v2(h.path(), &v2).is_err());
}

#[test]
fn an_unknown_own_id_never_makes_an_origin_local() {
    use std::os::unix::fs::PermissionsExt;
    let h = TempHome::new("pol-local-origin");
    let id_file = h.path().join("machine-id");
    fs::write(&id_file, "own-id").unwrap();
    let mode = |m| fs::set_permissions(&id_file, fs::Permissions::from_mode(m)).unwrap();
    let local = |from| check_local_origin(h.path(), from).is_ok();
    let always = [
        None,
        Some(""),
        Some("this"),
        Some("this-mac"),
        Some("local"),
    ];

    mode(0o000);
    assert_eq!(health::machine_id(h.path()), "unknown");
    assert!(!local(Some("unknown")), "\"unknown\" counted as local");
    assert!(!local(Some("own-id")));
    assert!(always.into_iter().all(local));

    mode(0o600);
    assert!(local(Some("own-id")));
    assert!(!local(Some("unknown")));
    assert!(!local(Some("other-id")));
    assert!(always.into_iter().all(local));
}
