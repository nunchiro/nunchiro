use super::meta::{self, MetaTarget};
use crate::{
    api::{Reply, Request, Session},
    grants::Caller,
    ledger::{self, Ledger},
    sessions::{self, Sessions},
    store,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

struct TempHome(PathBuf);
impl TempHome {
    fn new(tag: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("set2-2a-{tag}-{}", store::new_id().unwrap()));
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

fn task_req(op: &str, text: &str, project: PathBuf) -> Request {
    Request::Task {
        operation: op.into(),
        id: None,
        text: text.into(),
        accept: vec![],
        project: Some(project),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}

/// Map `project` to a folder on `alias`, as `Settings > Projects` does.
fn map_folder(registry: &Mutex<Sessions>, home: &Path, alias: &str, project: &Path) {
    crate::sessions::machine_links::dispatch_policy(
        home,
        true,
        "",
        crate::machines::policy::Action::FolderSet {
            machine: alias.into(),
            project: project.to_path_buf(),
            remote_path: Some(PathBuf::from("/remote/repo")),
        },
        || registry.lock().map_err(|_| "lock".into()),
    )
    .unwrap();
}

#[test]
fn default_machine_without_folder_is_refused() {
    let home = TempHome::new("default-machine-no-folder");
    let proj = home.path().join("alpha");
    fs::create_dir_all(&proj).unwrap();
    let canon = fs::canonicalize(&proj).unwrap();
    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    let registry = Mutex::new(core);

    let err = ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "macbook", canon.clone()),
    )
    .unwrap_err();
    assert!(err.contains("No folder on macbook"), "{err}");
    assert_eq!(
        Ledger::open(home.path()).place(&canon).default_machine,
        None
    );

    // `This Mac` and clearing (`""`) never need a folder.
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "this-mac", canon.clone()),
    )
    .unwrap();
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "", canon.clone()),
    )
    .unwrap();

    map_folder(&registry, home.path(), "macbook", &canon);
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "macbook", canon.clone()),
    )
    .unwrap();
    assert_eq!(
        Ledger::open(home.path())
            .place(&canon)
            .default_machine
            .as_deref(),
        Some("macbook")
    );
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "", canon.clone()),
    )
    .unwrap();
    assert_eq!(
        Ledger::open(home.path()).place(&canon).default_machine,
        None
    );
}

#[test]
fn machine_meta_set_wire_tri_state_and_owner_only() {
    let home = TempHome::new("meta-wire");
    let proj = home.path().join("proj-a");
    fs::create_dir_all(&proj).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();

    // Wire JSON tri-state: set both role_note and max_workers on macbook
    let req_set: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "alias", "alias": "macbook"},
        "role_note": "Heavy builds",
        "max_workers": 4
    }))
    .unwrap();
    core.handle_heard(req_set).unwrap();

    // Omitting max_workers keeps 4; null role_note clears role_note
    let req_clear_role: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "alias", "alias": "macbook"},
        "role_note": null
    }))
    .unwrap();
    core.handle_heard(req_clear_role).unwrap();
    let loaded = meta::load(home.path()).unwrap();
    assert_eq!(loaded.for_alias("macbook").role_note, None);
    assert_eq!(loaded.for_alias("macbook").max_workers, Some(4));

    // Explicit null on max_workers clears to unlimited (None)
    let req_clear_cap: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "alias", "alias": "macbook"},
        "max_workers": null
    }))
    .unwrap();
    core.handle_heard(req_clear_cap).unwrap();
    assert_eq!(
        meta::load(home.path())
            .unwrap()
            .for_alias("macbook")
            .max_workers,
        None
    );

    // Unknown alias refused
    let err = core
        .handle_heard(Request::Machine(crate::api::MachineReq::MachineMetaSet {
            target: MetaTarget::Alias {
                alias: "ghost".into(),
            },
            role_note: Some(Some("nope".into())),
            max_workers: None,
            display_name: None,
        }))
        .unwrap_err();
    assert!(err.contains("unknown machine"), "{err}");

    // Session caller refused for MachineMetaSet
    let caller = Caller {
        id: "sess-1".into(),
        project: proj.clone(),
    };
    let err = core
        .check_agent(
            &caller,
            &Request::Machine(crate::api::MachineReq::MachineMetaSet {
                target: MetaTarget::ThisMac,
                role_note: Some(Some("hijack".into())),
                max_workers: None,
                display_name: None,
            }),
        )
        .unwrap_err();
    assert!(err.contains("not granted"), "{err}");

    // Browser refused for MachineMetaSet and MachineList
    let ml_json =
        serde_json::to_string(&Request::Machine(crate::api::MachineReq::MachineList)).unwrap();
    assert!(crate::http::browser::allowed(&ml_json).is_err());
    let mm_json =
        serde_json::to_string(&Request::Machine(crate::api::MachineReq::MachineMetaSet {
            target: MetaTarget::ThisMac,
            role_note: None,
            max_workers: None,
            display_name: None,
        }))
        .unwrap();
    assert!(crate::http::browser::allowed(&mm_json).is_err());
}

#[test]
fn machine_list_cached_filters_session_projects_and_separates_local() {
    let home = TempHome::new("machine-list");
    let proj_a = home.path().join("proj-a");
    let proj_b = home.path().join("proj-b");
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();
    let canon_a = fs::canonicalize(&proj_a).unwrap();
    let canon_b = fs::canonicalize(&proj_b).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    // With 0 paired environments, machines is empty and local is Some(This Mac).
    let Reply::Machines {
        machines, local, ..
    } = core
        .handle_heard(Request::Machine(crate::api::MachineReq::MachineList))
        .unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    assert!(machines.is_empty());
    assert_eq!(local.as_ref().map(|l| l.label.as_str()), Some("This Mac"));

    // Add paired machine with two mapped projects + metadata on both This Mac and macbook
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    let mut map = BTreeMap::new();
    map.insert(canon_a.clone(), PathBuf::from("/remote/proj-a"));
    map.insert(canon_b.clone(), PathBuf::from("/remote/proj-b"));
    core.handle_heard(Request::Machine(crate::api::MachineReq::MachineSet {
        alias: "macbook".into(),
        access: None,
        projects: Some(map),
    }))
    .unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::MachineMetaSet {
        target: MetaTarget::ThisMac,
        role_note: Some(Some("Coordinator box".into())),
        max_workers: Some(Some(3)),
        display_name: None,
    }))
    .unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::MachineMetaSet {
        target: MetaTarget::Alias {
            alias: "macbook".into(),
        },
        role_note: Some(Some("GPU runner".into())),
        max_workers: Some(Some(6)),
        display_name: None,
    }))
    .unwrap();

    // Owner sees both projects + local + paired
    let Reply::Machines {
        machines, local, ..
    } = core
        .handle_heard(Request::Machine(crate::api::MachineReq::MachineList))
        .unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    assert_eq!(machines.len(), 1);
    assert_eq!(machines[0].projects.len(), 2);
    assert_eq!(machines[0].role_note.as_deref(), Some("GPU runner"));
    assert_eq!(machines[0].max_workers, Some(6));
    let local = local.unwrap();
    assert_eq!(local.role_note.as_deref(), Some("Coordinator box"));
    assert_eq!(local.max_workers, Some(3));

    // Session caller in proj_a sees ONLY proj_a mapping (never proj_b)
    let caller = Caller {
        id: "lead-a".into(),
        project: canon_a.clone(),
    };
    let Reply::Machines {
        machines, local, ..
    } = core
        .handle_agent(
            &caller,
            Request::Machine(crate::api::MachineReq::MachineList),
        )
        .unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    assert_eq!(machines.len(), 1);
    assert_eq!(machines[0].projects.len(), 1);
    assert!(machines[0].projects.contains_key(&canon_a));
    assert!(!machines[0].projects.contains_key(&canon_b));
    assert!(local.is_some());
}

#[test]
fn forget_machine_clears_multi_project_default_machine_emits_one_digest_notice_and_is_idempotent() {
    let home = TempHome::new("forget-cleanup");
    let proj_a = home.path().join("alpha");
    let proj_b = home.path().join("beta");
    let proj_c = home.path().join("gamma");
    fs::create_dir_all(&proj_a).unwrap();
    fs::create_dir_all(&proj_b).unwrap();
    fs::create_dir_all(&proj_c).unwrap();
    let canon_a = fs::canonicalize(&proj_a).unwrap();
    let canon_b = fs::canonicalize(&proj_b).unwrap();
    let canon_c = fs::canonicalize(&proj_c).unwrap();

    let seed_id = store::new_id().unwrap();
    let seed_session = serde_json::json!({
        "version": 2,
        "sessions": [{
            "id": seed_id,
            "kind": "claude",
            "project": canon_a,
            "cwd": canon_a,
            "label": "Lead A",
            "state": "exited",
            "untested": false
        }]
    });
    fs::write(
        home.path().join("sessions.json"),
        serde_json::to_vec(&seed_session).unwrap(),
    )
    .unwrap();
    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "unused".into(),
        host: "unused.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::MachineMetaSet {
        target: MetaTarget::Alias {
            alias: "macbook".into(),
        },
        role_note: Some(Some("Build Mac".into())),
        max_workers: Some(Some(2)),
        display_name: None,
    }))
    .unwrap();

    let registry = Mutex::new(core);

    // Unknown alias refused for default-machine
    let err = ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "nope", canon_a.clone()),
    )
    .unwrap_err();
    assert!(err.contains("unknown machine"), "{err}");

    // Session refused for default-machine
    let caller = Caller {
        id: seed_id.clone(),
        project: canon_a.clone(),
    };
    let err = ledger::dispatch(
        &registry,
        Some(&caller),
        task_req("default-machine", "macbook", canon_a.clone()),
    )
    .unwrap_err();
    assert!(
        err.contains("user") || err.contains("owner") || err.contains("only"),
        "{err}"
    );

    // Owner sets default-machine on alpha and beta; leaves gamma on This Mac
    map_folder(&registry, home.path(), "macbook", &canon_a);
    map_folder(&registry, home.path(), "macbook", &canon_b);
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "macbook", canon_a.clone()),
    )
    .unwrap();
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "macbook", canon_b.clone()),
    )
    .unwrap();
    assert!(
        !crate::playbook::path(&canon_a).exists(),
        "default-machine must not write playbook.toml"
    );

    let ledger = Ledger::open(home.path());
    assert_eq!(
        ledger.place(&canon_a).default_machine.as_deref(),
        Some("macbook")
    );
    assert_eq!(
        ledger.place(&canon_b).default_machine.as_deref(),
        Some("macbook")
    );
    assert_eq!(ledger.place(&canon_c).default_machine, None);

    // Removing an unused environment emits ZERO cleanup notices
    sessions::forget_machine(&registry, "unused").unwrap();
    assert!(meta::load(home.path()).unwrap().notices.is_empty());

    // Removing macbook clears alpha & beta, deletes macbook meta, and emits EXACTLY ONE notice
    sessions::forget_machine(&registry, "macbook").unwrap();
    assert_eq!(ledger.place(&canon_a).default_machine, None);
    assert_eq!(ledger.place(&canon_b).default_machine, None);
    let mf = meta::load(home.path()).unwrap();
    assert!(!mf.machines.contains_key("macbook"));
    assert_eq!(mf.notices.len(), 1);
    assert_eq!(mf.notices[0].machine, "macbook");
    assert_eq!(mf.notices[0].projects, vec!["alpha", "beta"]);

    // Digest surfaces the cleanup notice once
    let inputs = registry.lock().unwrap().digest_inputs();
    let daily = crate::digest::build(&[], inputs, 0);
    let note_lines: Vec<_> = daily
        .lines
        .iter()
        .filter(|l| l.text.contains("macbook") && l.text.contains("alpha, beta"))
        .collect();
    assert_eq!(
        note_lines.len(),
        1,
        "expected 1 digest cleanup line: {:?}",
        daily.lines
    );

    // Idempotent: clearing again yields 0 projects and does not add a duplicate notice
    let second = ledger.clear_default_machine("macbook").unwrap();
    assert!(second.is_empty());
    meta::remove_machine(home.path(), "macbook", second, crate::queue::now_ms()).unwrap();
    assert_eq!(meta::load(home.path()).unwrap().notices.len(), 1);
}

#[test]
fn remote_session_cannot_be_named_project_coordinator() {
    let home = TempHome::new("remote-coord");
    let proj = home.path().join("proj");
    fs::create_dir_all(&proj).unwrap();
    let canon = fs::canonicalize(&proj).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    let remote_session: Session = serde_json::from_value(serde_json::json!({
        "id": "remote-sess-1",
        "kind": "claude",
        "project": canon,
        "cwd": canon,
        "label": "Remote worker",
        "state": "running",
        "untested": false,
        "machine": "macbook"
    }))
    .unwrap();
    core.remote
        .cache
        .insert("macbook".into(), vec![remote_session]);
    let registry = Mutex::new(core);
    let err = ledger::dispatch(
        &registry,
        None,
        task_req("coordinator", "remote-sess-1", canon),
    )
    .unwrap_err();
    assert!(
        err.contains("remote session cannot coordinate"),
        "expected remote coordinator refusal, got: {err}"
    );
}

#[test]
fn corrupt_sidecar_fails_forget_early_while_reads_still_succeed() {
    let home = TempHome::new("corrupt-sidecar-read-forget");
    let proj = home.path().join("alpha");
    fs::create_dir_all(&proj).unwrap();
    let canon = fs::canonicalize(&proj).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: Some("alice".into()),
        port: None,
        replace: false,
    }))
    .unwrap();
    let registry = Mutex::new(core);
    map_folder(&registry, home.path(), "macbook", &canon);
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "macbook", canon.clone()),
    )
    .unwrap();

    // Mapping the folder wrote machine-meta.v2.json, which is the store once it exists: corrupt that sidecar.
    fs::write(crate::machines::policy::path_v2(home.path()), b"{not json").unwrap();

    // Read-only MachineList degrades gracefully instead of breaking Machines
    let list_reply = {
        let s = registry.lock().unwrap();
        crate::machines::list_cached(&s, None).unwrap()
    };
    assert!(matches!(list_reply, Reply::Machines { machines, .. } if machines.len() == 1));

    // Write path (forget_machine) fails closed BEFORE modifying settings.json or ledger
    let err = sessions::forget_machine(&registry, "macbook").unwrap_err();
    assert!(err.contains("invalid machine metadata"), "got: {err}");
    assert_eq!(
        Ledger::open(home.path())
            .place(&canon)
            .default_machine
            .as_deref(),
        Some("macbook")
    );
    let list_after = {
        let s = registry.lock().unwrap();
        crate::machines::list_cached(&s, None).unwrap()
    };
    assert!(matches!(list_after, Reply::Machines { machines, .. } if machines.len() == 1));
}

#[test]
fn forget_machine_replay_cleans_leftover_state_and_re_removal_emits_fresh_notice() {
    let home = TempHome::new("forget-replay-and-fresh-notice");
    let proj = home.path().join("alpha");
    fs::create_dir_all(&proj).unwrap();
    let canon = fs::canonicalize(&proj).unwrap();

    // Pair macbook, set default_machine + metadata, then remove macbook from settings.json/machines.json
    // directly to simulate a crash right after settings write before ledger/meta cleanup ran.
    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: Some("alice".into()),
        port: None,
        replace: false,
    }))
    .unwrap();
    let registry = Mutex::new(core);
    map_folder(&registry, home.path(), "macbook", &canon);
    ledger::dispatch(
        &registry,
        None,
        task_req("default-machine", "macbook", canon.clone()),
    )
    .unwrap();
    meta::set(
        home.path(),
        &MetaTarget::Alias {
            alias: "macbook".into(),
        },
        Some(Some("Build box".into())),
        Some(Some(3)),
    )
    .unwrap();
    drop(registry);
    fs::write(home.path().join("settings.json"), b"{}").unwrap();
    let _ = fs::remove_file(home.path().join("machines.json"));

    let registry = Mutex::new(Sessions::open(home.path()).unwrap());
    sessions::forget_machine(&registry, "macbook").unwrap();
    assert_eq!(
        Ledger::open(home.path()).place(&canon).default_machine,
        None
    );
    let mf = meta::load(home.path()).unwrap();
    assert!(!mf.machines.contains_key("macbook"));
    assert_eq!(mf.notices.len(), 1);
    let first_ts = mf.notices[0].at_ms;

    // Re-pairing and removing the same alias with the same project emits a new notice with fresh timestamp
    let second = meta::remove_machine(
        home.path(),
        "macbook",
        vec!["alpha".into()],
        first_ts + 5_000,
    )
    .unwrap()
    .expect("fresh notice expected");
    assert_eq!(second.at_ms, first_ts + 5_000);
    assert_eq!(meta::load(home.path()).unwrap().notices.len(), 2);
}

#[test]
fn forwarded_worker_cannot_coordinate_and_remote_caller_cannot_list_machines() {
    let home = TempHome::new("forwarded-coord-and-list");
    let proj = home.path().join("proj");
    fs::create_dir_all(&proj).unwrap();
    let canon = fs::canonicalize(&proj).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    core.mark_remote_grant_for_test("remote-lead");
    assert!(core.is_remote_session("remote-lead"));

    // Remote caller attempting MachineList is refused
    let caller = Caller {
        id: "remote-lead".into(),
        project: canon.clone(),
    };
    let err = core
        .handle_agent(
            &caller,
            Request::Machine(crate::api::MachineReq::MachineList),
        )
        .unwrap_err();
    assert!(
        err.contains("local to this Mac") || err.contains("operation not granted"),
        "expected remote MachineList refusal, got: {err}"
    );

    // Coordinator refuses remote-lead directly too
    let registry = Mutex::new(core);
    let err = ledger::dispatch(
        &registry,
        None,
        task_req("coordinator", "remote-lead", canon),
    )
    .unwrap_err();
    assert!(
        err.contains("remote session cannot coordinate"),
        "expected remote coordinator refusal, got: {err}"
    );
}

#[test]
fn add_machine_replace_with_changed_host_invalidates_routes() {
    let home = TempHome::new("replace-host-invalidates-routes");
    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "old.local".into(),
        user: Some("alice".into()),
        port: None,
        replace: false,
    }))
    .unwrap();
    assert!(
        core.remote
            .routes
            .record("sess-1", "macbook", None, None, 100)
    );
    core.remote.routes.save(home.path()).unwrap();
    assert_eq!(core.remote.routes.machine_for("sess-1"), Some("macbook"));

    // Updating user only (same host) keeps existing routes intact.
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "old.local".into(),
        user: Some("bob".into()),
        port: None,
        replace: true,
    }))
    .unwrap();
    assert_eq!(core.remote.routes.machine_for("sess-1"), Some("macbook"));

    // Replacing with a different host invalidates stale routes and bumps alias generation.
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "new.local".into(),
        user: Some("bob".into()),
        port: None,
        replace: true,
    }))
    .unwrap();
    assert_eq!(core.remote.routes.machine_for("sess-1"), None);
    let reloaded = crate::machines::routes::RouteStore::load(home.path(), &["macbook".into()]);
    assert_eq!(reloaded.machine_for("sess-1"), None);
    assert_eq!(reloaded.generations.get("macbook"), Some(&1));
}

#[test]
fn machine_meta_set_display_name_and_owner_only_refusal() {
    let home = TempHome::new("meta-display-name");
    let proj = home.path().join("proj");
    fs::create_dir_all(&proj).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
        alias: "macbook".into(),
        host: "macbook.local".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();

    // Set display_name via MachineMetaSet JSON for This Mac and peer alias.
    let req_local: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "this_mac"},
        "display_name": "  Primary Mac  "
    }))
    .unwrap();
    core.handle_heard(req_local).unwrap();

    let req_peer: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "alias", "alias": "macbook"},
        "display_name": "  Build Book  "
    }))
    .unwrap();
    core.handle_heard(req_peer).unwrap();

    let Reply::Machines {
        machines, local, ..
    } = crate::machines::list_cached(&core, None).unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    let local_json = serde_json::to_value(local.unwrap()).unwrap();
    assert_eq!(local_json["display_name"], "Primary Mac");
    let mb_json =
        serde_json::to_value(machines.iter().find(|m| m.machine == "macbook").unwrap()).unwrap();
    assert_eq!(mb_json["display_name"], "Build Book");

    // Clear with empty string and null.
    let clear_local: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "this_mac"},
        "display_name": "  "
    }))
    .unwrap();
    core.handle_heard(clear_local).unwrap();
    let clear_peer: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "alias", "alias": "macbook"},
        "display_name": null
    }))
    .unwrap();
    core.handle_heard(clear_peer).unwrap();

    let Reply::Machines {
        machines: m2,
        local: l2,
        ..
    } = crate::machines::list_cached(&core, None).unwrap()
    else {
        panic!("expected Reply::Machines");
    };
    assert!(
        serde_json::to_value(l2.unwrap())
            .unwrap()
            .get("display_name")
            .is_none()
    );
    assert!(
        serde_json::to_value(m2.iter().find(|m| m.machine == "macbook").unwrap())
            .unwrap()
            .get("display_name")
            .is_none()
    );

    // Session caller refused for MachineMetaSet with display_name.
    let caller = Caller {
        id: "sess-1".into(),
        project: proj,
    };
    let req_hijack: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "this_mac"},
        "display_name": "hijack"
    }))
    .unwrap();
    let err = core.check_agent(&caller, &req_hijack).unwrap_err();
    assert!(err.contains("not granted"), "{err}");
}

#[test]
fn machine_meta_set_refuses_read_only_host_and_wrong_case_without_orphan() {
    let home = TempHome::new("ro-meta-set");
    let mut v2 = crate::machines::policy::load_v2(home.path()).unwrap();
    v2.machines.insert(
        "studio".into(),
        crate::machines::policy::MachineEntry {
            read_only: Some(crate::machines::policy::ReadOnlyLink {
                host: Some("studio.local".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    crate::machines::policy::save_v2(home.path(), &v2).unwrap();

    let mut core = Sessions::open(home.path()).unwrap();
    for bad_alias in ["studio.local", "Studio"] {
        let req: Request = serde_json::from_value(serde_json::json!({
            "op": "machine_meta_set",
            "target": {"kind": "alias", "alias": bad_alias},
            "display_name": "Orphan"
        }))
        .unwrap();
        let err = core.handle_heard(req).unwrap_err();
        assert!(err.contains("unknown machine"), "{bad_alias}: {err}");
        let v2_after = crate::machines::policy::load_v2(home.path()).unwrap();
        assert!(
            !v2_after.machines.contains_key(bad_alias),
            "must not write orphan entry for {bad_alias}"
        );
    }

    // Exact stored read-only alias works cleanly and leaves read_only intact.
    let ok_req: Request = serde_json::from_value(serde_json::json!({
        "op": "machine_meta_set",
        "target": {"kind": "alias", "alias": "studio"},
        "display_name": "Watcher"
    }))
    .unwrap();
    core.handle_heard(ok_req).unwrap();
    let v2_final = crate::machines::policy::load_v2(home.path()).unwrap();
    assert_eq!(v2_final.machines.len(), 1);
    assert_eq!(
        v2_final
            .machines
            .get("studio")
            .and_then(|e| e.display_name.as_deref()),
        Some("Watcher")
    );
    assert!(
        v2_final
            .machines
            .get("studio")
            .is_some_and(|e| e.read_only.is_some())
    );
}

#[test]
fn local_machine_exposes_real_hostname_when_display_name_unset() {
    let home = TempHome::new("local-hostname-default");
    let core = Sessions::open(home.path()).unwrap();
    let Reply::Machines { local, .. } = crate::machines::list_cached(&core, None).unwrap() else {
        panic!("expected Reply::Machines");
    };
    let local_json = serde_json::to_value(local.unwrap()).unwrap();
    assert_eq!(local_json["label"], "This Mac");
    assert!(local_json.get("display_name").is_none());
    let local_name = local_json
        .get("local_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        !local_name.is_empty() && local_name != "This Mac" && local_name != "unknown",
        "expected real local machine hostname in local_name, got: {local_json}"
    );
}

#[test]
fn link_views_classifies_tailscale_and_ssh_transports() {
    let home = TempHome::new("link-views-tailscale");
    let mut core = Sessions::open(home.path()).unwrap();
    for (alias, host) in [
        ("ts-ip", "100.88.12.34"),
        ("ts-dns", "macbook.tail1234.ts.net"),
        ("ts-v6", "fd7a:115c:a1e0::42"),
        ("lan-box", "192.168.1.20"),
    ] {
        core.handle_heard(Request::Machine(crate::api::MachineReq::AddMachine {
            alias: alias.into(),
            host: host.into(),
            user: None,
            port: None,
            replace: false,
        }))
        .unwrap();
    }
    let (_, links) = crate::sessions::machine_links::link_views(&core, home.path()).unwrap();
    let transport_of = |alias: &str| {
        links
            .iter()
            .find(|l| l.alias.as_deref() == Some(alias))
            .map(|l| l.transport.as_str())
            .unwrap()
    };
    assert_eq!(transport_of("ts-ip"), "tailscale");
    assert_eq!(transport_of("ts-dns"), "tailscale");
    assert_eq!(transport_of("ts-v6"), "tailscale");
    assert_eq!(transport_of("lan-box"), "ssh");
}
