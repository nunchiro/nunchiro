use super::*;

#[test]
fn execute_refuses_plugin_part_stopped_before_spawn() {
    let dir = std::env::temp_dir().join(format!("ns-plugoff-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("cache")).unwrap();
    let owner = dir.canonicalize().unwrap();
    let before = live()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .subject_epoch(&owner, "plugin__p__c");
    stop_subjects(&owner, "plugin__p__");
    let marker = dir.join("ran");
    let fake = dir.join("sandbox-exec");
    fs::write(&fake, format!("#!/bin/sh\n: > '{}'\n", marker.display())).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let mut p = Profile::new(dir.clone(), dir.join("cache"), dir.clone());
    p.executable = fake;
    let c = base(&p, "(version 1)", 9, &dir, &dir).unwrap();
    let got = execute(
        c,
        Duration::from_secs(2),
        8192,
        Some(&owner),
        Some("plugin__p__c"),
        Some(before),
    );
    let ran = marker.exists();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        got.as_ref()
            .is_err_and(|e| e.contains("subject was stopped")),
        "expected stopped-subject refusal, got {got:?}"
    );
    assert!(!ran, "stopped plugin part must never spawn");
}
