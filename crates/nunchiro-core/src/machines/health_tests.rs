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

#[cfg(unix)]
#[test]
fn provides_are_found_as_a_launch_finds_them_with_a_tag_for_each_listed_acp_agent() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ns-provides-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    for (bin, mode) in [("claude", 0o755), ("codex", 0o644), ("agy", 0o755)] {
        std::fs::write(dir.join(bin), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join(bin), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let acp = |name: &str, command: &str| (name.to_string(), command.to_string());
    let listed = [
        acp("antigravity", "agy"),
        acp("ghost", "not-installed"),
        acp("Bad Name", "agy"),
        acp("byfile", dir.join("agy").to_str().unwrap()),
    ];
    let tags = provides_from(dir.as_os_str(), &listed);
    assert!(tags.contains(&"runtime:claude".to_string()), "{tags:?}");
    // A file that cannot be run is not an agent a launch could start.
    assert!(!tags.contains(&"runtime:codex".to_string()), "{tags:?}");
    assert!(
        tags.contains(&"runtime:acp:antigravity".to_string()),
        "{tags:?}"
    );
    assert!(tags.contains(&"runtime:acp:byfile".to_string()), "{tags:?}");
    assert!(
        !tags
            .iter()
            .any(|t| t.contains("ghost") || t.contains("Bad")),
        "{tags:?}"
    );
    // A relative `PATH` entry is never searched: a launch does not search it either.
    let relative = provides_from(std::ffi::OsStr::new("."), &listed[..1]);
    assert!(
        !relative.iter().any(|t| t.starts_with("runtime:")),
        "{relative:?}"
    );

    // One ad for each harness the machine can run. An ACP agent's sign-in and billing are its own: unknown.
    let ads = pool_ads(&dir, &tags);
    let harnesses: Vec<_> = ads.iter().map(|ad| ad.harness.as_str()).collect();
    assert_eq!(harnesses, ["claude", "acp:antigravity", "acp:byfile"]);
    let agy = &ads[1];
    assert_eq!(agy.signed_in, crate::accounts::SignedIn::Unknown);
    assert_eq!(agy.billing, nunchiro_vocab::Billing::Unknown);
    assert_eq!(agy.fingerprint, None);
    let json = serde_json::to_string(&ads).unwrap();
    assert!(
        !json.contains(dir.to_str().unwrap()),
        "an ad leaked a path: {json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_snapshot_from_an_older_core_reads_with_no_pools() {
    let dir = std::env::temp_dir().join(format!("ns-health-old-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    let snap = collect(
        &dir,
        LocalFacts {
            active: 0,
            starting: 0,
            worktrees_dir: None,
        },
    );
    let mut json = serde_json::to_value(&snap).unwrap();
    json.as_object_mut().unwrap().remove("pools");
    let old: Snapshot = serde_json::from_value(json).unwrap();
    assert!(old.pools.is_empty());
    assert_eq!(old.provides, snap.provides);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn an_added_account_with_no_safe_folder_is_never_advertised_as_a_plan() {
    use crate::accounts::{Agent, SignedIn, billing};
    let dir = std::env::temp_dir().join(format!("ns-ad-folder-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(dir.join("accounts/claude")).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"features":{"accounts.default.claude":"ad-no-folder"}}"#,
    )
    .unwrap();
    let (agent, id) = (Agent::Claude, "ad-no-folder");
    billing::record(
        agent,
        id.into(),
        SignedIn::Yes,
        billing::SignIn::Subscription,
    );
    let tags = ["runtime:claude".to_string()];
    // No folder: the account's own config cannot be read, and "Your own" config says nothing about it.
    let missing = pool_ads(&dir, &tags);
    assert_ne!(missing[0].billing, nunchiro_vocab::Billing::Plan);
    // A link in its place is not the account's folder.
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("accounts/claude").join(id)).unwrap();
    let linked = pool_ads(&dir, &tags);
    assert_ne!(linked[0].billing, nunchiro_vocab::Billing::Plan);
    billing::clear(agent, id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_that_cannot_be_read_are_never_advertised_as_a_plan() {
    use crate::accounts::{Agent, OWN, SignedIn, billing};
    let dir = std::env::temp_dir().join(format!("ns-ad-settings-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    // The owner's "this costs money" list is in this file: one that cannot be parsed may hold the pool.
    std::fs::write(dir.join("settings.json"), "{ not json").unwrap();
    billing::record(
        Agent::Codex,
        OWN.into(),
        SignedIn::Yes,
        billing::SignIn::Subscription,
    );
    let ads = pool_ads(&dir, &["runtime:codex".to_string()]);
    assert_eq!(ads[0].billing, nunchiro_vocab::Billing::Unknown);
    billing::clear(Agent::Codex, OWN);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_that_are_not_an_object_are_never_advertised_as_a_plan() {
    use crate::accounts::{Agent, OWN, SignedIn, billing};
    let dir = std::env::temp_dir().join(format!("ns-ad-shape-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    billing::record(
        Agent::Claude,
        OWN.into(),
        SignedIn::Yes,
        billing::SignIn::Subscription,
    );
    // Valid JSON that is not the settings object: the owner's "this costs money" list cannot be read from it.
    for text in ["[]", "null", "\"features\"", "42"] {
        std::fs::write(dir.join("settings.json"), text).unwrap();
        let ads = pool_ads(&dir, &["runtime:claude".to_string()]);
        assert_eq!(ads[0].billing, nunchiro_vocab::Billing::Unknown, "{text}");
    }
    billing::clear(Agent::Claude, OWN);
    let _ = std::fs::remove_dir_all(&dir);
}
