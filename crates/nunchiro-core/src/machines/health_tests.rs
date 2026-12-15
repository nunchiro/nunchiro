use super::*;

#[test]
fn health_snapshot_reports_v1_facts_without_leaking_paths() {
    let dir = std::env::temp_dir().join(format!("ns-health-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    let snap = collect(
        &dir,
        LocalFacts {
            active: 1,
            starting: 0,
            worktrees_dir: None,
        },
    );
    assert_eq!(snap.v, 1);
    assert!(!snap.machine.id.is_empty());
    assert_eq!(snap.machine.id, machine_id(&dir));
    assert!(snap.hw.cores >= 1);
    assert!(snap.capacity.limit >= 1 && snap.capacity.limit <= probe::LIMIT_SCHEMA_MAX);
    assert!(snap.capacity.suggested >= 1 && snap.capacity.suggested <= snap.capacity.limit);
    assert_eq!(snap.capacity.active, 1);
    assert_eq!(snap.heavy.source, "automatic");
    assert!(snap.health.signals.is_empty());
    let json = serde_json::to_string(&snap).unwrap();
    assert!(
        !json.contains(dir.to_str().unwrap()),
        "snapshot leaked home path: {json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn health_and_folder_probe_use_quick_ssh_bound() {
    let quick = std::time::Duration::from_secs(6);
    assert_eq!(
        crate::machines::ssh_limit(&crate::api::Request::Machine(
            crate::api::MachineReq::Health
        )),
        quick
    );
    assert_eq!(
        crate::machines::ssh_limit(&crate::api::Request::Machine(
            crate::api::MachineReq::FolderProbe {
                repos: vec!["github.com/org/repo".into()],
                hints: vec![],
            }
        )),
        quick
    );
}

#[test]
fn suggested_capacity_does_not_panic_when_limit_below_four() {
    assert_eq!(suggested_capacity(Some(16), 1), 1);
    assert_eq!(suggested_capacity(Some(16), 3), 3);
    assert_eq!(suggested_capacity(Some(2), 3), 3);
    assert_eq!(suggested_capacity(None, 2), 2);
    assert_eq!(suggested_capacity(Some(16), 32), 16);
    assert_eq!(suggested_capacity(Some(2), 32), 4);
}
