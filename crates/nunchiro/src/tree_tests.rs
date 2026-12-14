use super::*;
use nunchiro_core::tree::TreeGroup;

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn parse_valid_commands() {
    assert_eq!(parse(&args(&[])).unwrap(), Command::Help);
    assert_eq!(parse(&args(&["--help"])).unwrap(), Command::Help);
    assert_eq!(
        parse(&args(&["list"])).unwrap(),
        Command::List { json: false }
    );
    assert_eq!(
        parse(&args(&["list", "--json"])).unwrap(),
        Command::List { json: true }
    );
    assert_eq!(
        parse(&args(&["remove", "/tmp/proj"])).unwrap(),
        Command::Remove {
            path: "/tmp/proj".into(),
            close_sessions: false,
        }
    );
    assert_eq!(
        parse(&args(&["remove", "/tmp/proj", "--close-sessions"])).unwrap(),
        Command::Remove {
            path: "/tmp/proj".into(),
            close_sessions: true,
        }
    );
    assert_eq!(
        parse(&args(&["remove", "--close-sessions", "/tmp/proj"])).unwrap(),
        Command::Remove {
            path: "/tmp/proj".into(),
            close_sessions: true,
        }
    );
    assert_eq!(
        parse(&args(&["prune"])).unwrap(),
        Command::Prune {
            close_sessions: false,
            dry_run: false,
        }
    );
    assert_eq!(
        parse(&args(&["prune", "--dry-run", "--close-sessions"])).unwrap(),
        Command::Prune {
            close_sessions: true,
            dry_run: true,
        }
    );
}

#[test]
fn parse_rejects_invalid_commands_and_flags() {
    assert!(parse(&args(&["bogus"])).is_err());
    assert!(parse(&args(&["list", "--bogus"])).is_err());
    assert!(parse(&args(&["remove"])).is_err());
    assert!(parse(&args(&["remove", "/a", "/b"])).is_err());
    assert!(parse(&args(&["remove", "/a", "--bogus"])).is_err());
    assert!(parse(&args(&["prune", "--bogus"])).is_err());
}

#[test]
fn resolve_project_path_keeps_missing_stored_path_and_canonicalizes_existing() {
    let dir = std::env::temp_dir().join(format!("nunchiro-tree-res-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let real = dir.join("real");
    let link = dir.join("link");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let canon = std::fs::canonicalize(&real).unwrap();
    let canon_str = canon.to_string_lossy().into_owned();
    let missing = "/nonexistent/deleted/project";
    let known = BTreeSet::from([canon_str.clone(), missing.to_string()]);

    // Existing symlink resolves to the canonical stored path.
    assert_eq!(
        resolve_project_path(link.to_str().unwrap(), &known).unwrap(),
        canon_str
    );
    // Missing path matches exact stored string (with trailing slashes or lexical `.`/`..`).
    assert_eq!(resolve_project_path(missing, &known).unwrap(), missing);
    assert_eq!(
        resolve_project_path("/nonexistent/deleted/project/", &known).unwrap(),
        missing
    );
    assert_eq!(
        resolve_project_path("/nonexistent/other/../deleted/./project///", &known).unwrap(),
        missing
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prune_candidates_skips_offline_and_no_access_and_continues_after_error() {
    let candidates = BTreeSet::from([
        "/p/a-ok".to_string(),
        "/p/b-offline".to_string(),
        "/p/c-noaccess".to_string(),
        "/p/d-fail".to_string(),
        "/p/e-good".to_string(),
    ]);
    let folders = BTreeMap::from([
        ("/p/a-ok".to_string(), FolderState::Ok),
        ("/p/b-offline".to_string(), FolderState::Offline),
        ("/p/c-noaccess".to_string(), FolderState::NoAccess),
        ("/p/d-fail".to_string(), FolderState::Missing),
        ("/p/e-good".to_string(), FolderState::Missing),
    ]);
    let mut session_reads = 0usize;
    let mut worktree_reads = Vec::new();
    let mut attempted = Vec::new();
    let res = prune_candidates(
        &candidates,
        &folders,
        false,
        false,
        || {
            session_reads += 1;
            Ok(Vec::new())
        },
        |p| {
            worktree_reads.push(p.to_string());
            Ok(Vec::new())
        },
        |p, _, _| {
            attempted.push(p.to_string());
            if p == "/p/d-fail" {
                Err("simulated rpc error".into())
            } else {
                Ok(())
            }
        },
    );
    let err = res.unwrap_err();
    assert!(err.contains("failed to prune 1 project(s)"), "{err}");
    // Fresh reads per Missing project only; Offline and NoAccess are never queried or removed.
    assert_eq!(session_reads, 2);
    assert_eq!(worktree_reads, vec!["/p/d-fail", "/p/e-good"]);
    assert_eq!(attempted, vec!["/p/d-fail", "/p/e-good"]);
}

#[test]
fn tree_projects_collects_union_of_all_fields() {
    let mut tree = Tree::default();
    tree.added.push("/p/added".into());
    tree.pins.push("/p/pinned".into());
    tree.groups.push(TreeGroup {
        name: "work".into(),
        projects: vec!["/p/grouped".into(), "/p/added".into()],
    });
    tree.names.insert("/p/named".into(), "Custom".into());
    let all = tree_projects(&tree);
    assert_eq!(
        all,
        BTreeSet::from([
            "/p/added".to_string(),
            "/p/grouped".to_string(),
            "/p/named".to_string(),
            "/p/pinned".to_string(),
        ])
    );
}
