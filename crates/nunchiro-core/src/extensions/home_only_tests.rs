use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-ext-home-only-{name}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn existing_global_and_project_seals_stay_valid_without_home_only() {
    let home = scratch("compat");
    let proj = home.join("proj-a");
    std::fs::create_dir_all(&proj).unwrap();
    let proj_canon = std::fs::canonicalize(&proj).unwrap();
    let proj_str = proj_canon.to_str().unwrap();

    // Compute seals using the legacy payload shape (without any home_only tag).
    let key = crate::schedule::key(&home.join(KEY_FILE)).unwrap();
    let hex = |msg: Vec<u8>| -> String {
        crate::schedule::hmac(&key, &msg)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let global_mac =
        hex(
            serde_json::to_vec(&("extensions.mcp", "global_s", "g-mcp", &["--stdio"][..])).unwrap(),
        );
    let proj_mac =
        hex(
            serde_json::to_vec(&("extensions.mcp", "proj_s", "p-mcp", &["-v"][..], proj_str))
                .unwrap(),
        );

    let mut servers = serde_json::Map::new();
    servers.insert(
        "global_s".into(),
        serde_json::json!({ "command": "g-mcp", "args": ["--stdio"], "seal": global_mac }),
    );
    servers.insert(
        "proj_s".into(),
        serde_json::json!({ "command": "p-mcp", "args": ["-v"], "project": proj_str, "seal": proj_mac }),
    );
    write_own(&home, servers).unwrap();

    let listed = own_servers(&home);
    assert_eq!(listed.len(), 2);
    for s in &listed {
        assert!(!s.changed, "legacy seal should remain valid: {s:?}");
        assert!(!s.home_only, "absent home_only must read as false: {s:?}");
    }
    let for_proj: Vec<String> = sealed_for(&home, &proj_canon)
        .into_iter()
        .map(|(n, _, _)| n)
        .collect();
    assert!(for_proj.contains(&"global_s".to_string()));
    assert!(for_proj.contains(&"proj_s".to_string()));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn home_only_never_mounts_in_unlocked_flags_and_mounts_via_home_only_flags() {
    let home = scratch("scope");
    let home_place = crate::team::Team::open(&home).home();
    std::fs::create_dir_all(&home_place).unwrap();
    let home_sub = home_place.join("sub");
    std::fs::create_dir_all(&home_sub).unwrap();
    let project = home.join("code-repo");
    std::fs::create_dir_all(&project).unwrap();
    let symlink_home = home.join("home-link");
    std::os::unix::fs::symlink(&home_place, &symlink_home).unwrap();

    mcp_add_scoped(
        &home,
        "personal_cal",
        &["cal-mcp".into(), "--ro".into()],
        None,
        true,
    )
    .unwrap();
    mcp_add(&home, "shared_docs", &["docs-mcp".into()], None).unwrap();
    mcp_add(&home, "repo_tools", &["repo-mcp".into()], Some(&project)).unwrap();

    let listed = own_servers(&home);
    let personal = listed.iter().find(|s| s.name == "personal_cal").unwrap();
    assert!(personal.home_only);
    assert!(personal.project.is_none());
    assert!(!personal.changed);

    // Unlocked flag builders NEVER mount home_only servers for any path (even Home itself).
    for path in [&home_place, &home_sub, &symlink_home, &project] {
        let cf: Vec<String> = claude_flags(&home, &[], path)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            !cf.iter().any(|a| a.contains("personal_cal")),
            "claude_flags must never mount home_only server for {path:?}: {cf:?}"
        );
        assert!(cf.iter().any(|a| a.contains("shared_docs")));
        let xf: Vec<String> = codex_flags(&home, path)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            !xf.iter().any(|a| a.contains("mcp_servers.personal_cal.")),
            "codex_flags must never mount home_only server for {path:?}: {xf:?}"
        );
    }

    // Dedicated locked-Home helper mounts ONLY verified home_only servers.
    let home_flags: Vec<String> = claude_home_only_mcp_flags(&home)
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert_eq!(home_flags.len(), 1);
    assert!(home_flags[0].starts_with("--mcp-config="));
    assert!(home_flags[0].contains("personal_cal"));
    assert!(!home_flags[0].contains("shared_docs"));
    assert!(!home_flags[0].contains("repo_tools"));

    // Sealed name helpers partition home_only vs global/project servers cleanly (respecting SealScope::Project).
    let all_names = sealed_names(&home);
    assert!(all_names.contains(&"personal_cal".to_string()));
    assert!(all_names.contains(&"shared_docs".to_string()));
    assert!(all_names.contains(&"repo_tools".to_string()));
    let canonical_project = std::fs::canonicalize(&project).unwrap();
    let proj_scoped = own_server_names_for(&home, &canonical_project);
    assert!(!proj_scoped.contains(&"personal_cal".to_string()));
    assert!(proj_scoped.contains(&"shared_docs".to_string()));
    assert!(proj_scoped.contains(&"repo_tools".to_string()));
    let other_proj = home.join("other-repo");
    std::fs::create_dir_all(&other_proj).unwrap();
    let other_scoped = own_server_names_for(&home, &std::fs::canonicalize(&other_proj).unwrap());
    assert!(!other_scoped.contains(&"personal_cal".to_string()));
    assert!(other_scoped.contains(&"shared_docs".to_string()));
    assert!(!other_scoped.contains(&"repo_tools".to_string()));

    // Verification helper succeeds only for verified home_only servers and never creates a key file.
    assert!(is_verified_home_only_server(&home, "personal_cal"));
    assert!(!is_verified_home_only_server(&home, "shared_docs"));
    assert!(!is_verified_home_only_server(&home, "repo_tools"));
    assert!(!is_verified_home_only_server(&home, "missing"));
    assert!(!is_verified_home_only_server(&home, "../bad"));

    let fresh = scratch("no-key-side-effect");
    assert!(!is_verified_home_only_server(&fresh, "personal_cal"));
    assert!(!fresh.join(KEY_FILE).exists());
    let _ = std::fs::remove_dir_all(&fresh);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn home_lock_in_home_handles_nested_and_symlink_paths() {
    let home = scratch("in-home");
    let home_place = crate::team::Team::open(&home).home();
    std::fs::create_dir_all(&home_place).unwrap();
    let home_sub = home_place.join("sub");
    std::fs::create_dir_all(&home_sub).unwrap();
    let nested_new = home_place.join("a/b/c");
    let sibling = home_place.parent().unwrap().join(format!(
        "{}-other",
        home_place.file_name().unwrap().to_str().unwrap()
    ));
    std::fs::create_dir_all(&sibling).unwrap();
    let project = home.join("code-repo");
    std::fs::create_dir_all(&project).unwrap();
    let symlink_home = home.join("home-link");
    std::os::unix::fs::symlink(&home_place, &symlink_home).unwrap();
    let symlink_out = home_place.join("escape-link");
    std::os::unix::fs::symlink(&project, &symlink_out).unwrap();
    let broken_link = home_place.join("broken-link");
    std::os::unix::fs::symlink(home.join("does-not-exist"), &broken_link).unwrap();

    for allowed in [
        home_place.clone(),
        home_sub,
        nested_new,
        symlink_home.clone(),
        symlink_home.join("future/sub"),
    ] {
        assert!(
            crate::home_lock::in_home(&home, &allowed),
            "expected in_home=true for {allowed:?}"
        );
    }

    for denied in [
        project,
        sibling,
        symlink_out.clone(),
        symlink_out.join("new-sub"),
        broken_link.clone(),
        broken_link.join("child"),
        home_place.join("missing/../../code-repo"),
        PathBuf::from("relative/path"),
    ] {
        assert!(
            !crate::home_lock::in_home(&home, &denied),
            "expected in_home=false for {denied:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn home_only_seal_fails_legacy_verification() {
    let home = scratch("older-build");
    mcp_add_scoped(&home, "mail_box", &["mail-mcp".into()], None, true).unwrap();
    let key = crate::schedule::key(&home.join(KEY_FILE)).unwrap();
    let raw = own_raw(&home).unwrap();
    let entry = raw.get("mail_box").unwrap();
    let stored_mac = entry.get("seal").unwrap().as_str().unwrap();

    // What an older build computes when it ignores `home_only` and sees `project: None`:
    let older_mac = seal(&key, "mail_box", "mail-mcp", &[], SealScope::Global);
    assert_ne!(
        stored_mac, older_mac,
        "home_only seal must fail verification on older builds so they never launch it globally"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn home_only_tampering_and_conflicting_scope_are_refused() {
    let home = scratch("tamper");
    let proj = home.join("repo");
    std::fs::create_dir_all(&proj).unwrap();

    // Combining project and home_only is refused.
    assert!(
        mcp_add_scoped(&home, "bad_both", &["x-mcp".into()], Some(&proj), true)
            .unwrap_err()
            .contains("home-only")
    );

    // Non-window callers are refused.
    for caller in [Caller::Agent, Caller::Remote, Caller::Widget] {
        let err = handle(
            &home,
            &home,
            caller,
            Request::ExtensionsMcpAdd {
                name: "x".into(),
                command: vec!["x-mcp".into()],
                project: None,
                home_only: true,
            },
        )
        .unwrap_err();
        assert_eq!(err, "operation not granted");
    }

    // Adding with home_only then re-adding globally or for a project is refused.
    mcp_add_scoped(&home, "notes", &["notes-mcp".into()], None, true).unwrap();
    assert!(
        mcp_add_scoped(&home, "notes", &["notes-mcp".into()], None, false)
            .unwrap_err()
            .contains("Home only")
    );
    assert!(mcp_add_scoped(&home, "notes", &["notes-mcp".into()], Some(&proj), false).is_err());
    // Re-adding with the same home_only scope succeeds.
    mcp_add_scoped(
        &home,
        "notes",
        &["notes-mcp".into(), "--v2".into()],
        None,
        true,
    )
    .unwrap();

    // Tampering home_only on disk (removing, flipping to false, non-bool, adding project) invalidates seal.
    let key = crate::schedule::key(&home.join(KEY_FILE)).unwrap();
    let orig = own_raw(&home).unwrap().get("notes").unwrap().clone();
    assert!(verified(&key, "notes", &orig).is_some());

    let mut removed = orig.clone();
    removed.as_object_mut().unwrap().remove("home_only");
    assert!(verified(&key, "notes", &removed).is_none());

    let mut flipped = orig.clone();
    flipped["home_only"] = serde_json::json!(false);
    assert!(verified(&key, "notes", &flipped).is_none());

    let mut string_bool = orig.clone();
    string_bool["home_only"] = serde_json::json!("true");
    assert!(verified(&key, "notes", &string_bool).is_none());

    // Even with a forged seal carrying both project and home_only: true, verified() fails closed.
    let proj_str = proj.to_str().unwrap();
    let forged_msg = serde_json::to_vec(&(
        "extensions.mcp",
        "notes",
        "notes-mcp",
        &[] as &[&str],
        proj_str,
        true,
    ))
    .unwrap();
    let both_mac: String = crate::schedule::hmac(&key, &forged_msg)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let both = serde_json::json!({
        "command": "notes-mcp",
        "args": [],
        "project": proj_str,
        "home_only": true,
        "seal": both_mac,
    });
    assert!(verified(&key, "notes", &both).is_none());

    // A tampered on-disk entry with both project and home_only reports an invalid scope on conflict.
    let mut servers = own_raw(&home).unwrap();
    servers.insert("notes".into(), both);
    write_own(&home, servers).unwrap();
    assert!(!is_verified_home_only_server(&home, "notes"));
    assert!(
        mcp_add_scoped(&home, "notes", &["notes-mcp".into()], None, true)
            .unwrap_err()
            .contains("an invalid scope")
    );

    let _ = std::fs::remove_dir_all(&home);
}
