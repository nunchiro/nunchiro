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
fn home_only_server_mounts_in_home_and_never_in_project_seats() {
    let home = scratch("scope");
    let home_place = crate::team::Team::open(&home).home();
    std::fs::create_dir_all(&home_place).unwrap();
    let home_sub = home_place.join("sub");
    std::fs::create_dir_all(&home_sub).unwrap();
    let sibling = home_place.parent().unwrap().join(format!(
        "{}-other",
        home_place.file_name().unwrap().to_str().unwrap()
    ));
    std::fs::create_dir_all(&sibling).unwrap();
    let project = home.join("code-repo");
    std::fs::create_dir_all(&project).unwrap();
    let symlink_out = home_place.join("escape-link");
    std::os::unix::fs::symlink(&project, &symlink_out).unwrap();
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

    let listed = own_servers(&home);
    let personal = listed.iter().find(|s| s.name == "personal_cal").unwrap();
    assert!(personal.home_only);
    assert!(personal.project.is_none());
    assert!(!personal.changed);

    // Home seat (direct, subdir, and symlink to Home) mounts personal_cal in both Claude and Codex flags.
    for allowed in [&home_place, &home_sub, &symlink_home] {
        let cf: Vec<String> = claude_flags(&home, &[], allowed)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            cf.iter().any(|a| a.contains("personal_cal")),
            "claude_flags should include personal_cal for {allowed:?}: {cf:?}"
        );
        let xf: Vec<String> = codex_flags(&home, allowed)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            xf.iter().any(|a| a.contains("mcp_servers.personal_cal.")),
            "codex_flags should include personal_cal for {allowed:?}: {xf:?}"
        );
    }

    // Project seat, sibling prefix dir, and symlink inside Home pointing outside NEVER mount personal_cal.
    for denied in [&project, &sibling, &symlink_out] {
        let cf: Vec<String> = claude_flags(&home, &[], denied)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            !cf.iter().any(|a| a.contains("personal_cal")),
            "claude_flags must never mount home_only server in {denied:?}: {cf:?}"
        );
        assert!(
            cf.iter().any(|a| a.contains("shared_docs")),
            "global server should still mount in {denied:?}"
        );
        let xf: Vec<String> = codex_flags(&home, denied)
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(
            !xf.iter().any(|a| a.contains("mcp_servers.personal_cal.")),
            "codex_flags must never mount home_only server in {denied:?}: {xf:?}"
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
    let older_mac = seal(&key, "mail_box", "mail-mcp", &[], None, false);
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

    // Even with a freshly forged seal for (project + home_only: true), verified() fails closed.
    let proj_str = proj.to_str().unwrap();
    let both_mac = seal(&key, "notes", "notes-mcp", &[], Some(proj_str), true);
    let both = serde_json::json!({
        "command": "notes-mcp",
        "args": [],
        "project": proj_str,
        "home_only": true,
        "seal": both_mac,
    });
    assert!(verified(&key, "notes", &both).is_none());

    let _ = std::fs::remove_dir_all(&home);
}
