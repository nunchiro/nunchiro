use super::*;
use crate::store;

fn mk_repo(path: &Path, url: &str) {
    fs::create_dir_all(path.join(".git")).unwrap();
    fs::write(
        path.join(".git/config"),
        format!("[remote \"origin\"]\n\turl = {url}\n"),
    )
    .unwrap();
}

#[test]
fn normalize_origin_handles_https_ssh_scp_case_and_git_suffix() {
    for raw in [
        "https://github.com/Acme/App.git",
        "https://user@GitHub.COM:443/Acme/App.git/",
        "ssh://git@github.com:22/Acme/App.git",
        "git@GitHub.com:Acme/App.git",
        "git://github.com/Acme/App",
        "github.com/Acme/App",
    ] {
        assert_eq!(
            normalize_origin(raw).as_deref(),
            Some("github.com/Acme/App"),
            "raw={raw}"
        );
    }
    assert_eq!(normalize_origin(""), None);
    assert_eq!(normalize_origin("https://github.com/"), None);
}

#[test]
fn normalize_origin_strips_a_password_that_holds_an_at_sign() {
    // The password must never reach the other machine, even in part (`ss@github.com/...`).
    for raw in [
        "https://user:p@ss@github.com/org/repo.git",
        "https://user:p@ss@github.com:443/org/repo.git",
        "ssh://user:p@ss@github.com/org/repo.git",
    ] {
        assert_eq!(
            normalize_origin(raw).as_deref(),
            Some("github.com/org/repo"),
            "raw={raw}"
        );
    }
    // An `@` in the path is part of the path, not a user.
    assert_eq!(
        normalize_origin("https://github.com/org/repo@main").as_deref(),
        Some("github.com/org/repo@main")
    );
    assert_eq!(
        normalize_origin("git@github.com:org/repo@main").as_deref(),
        Some("github.com/org/repo@main")
    );
}

#[test]
fn probe_discovers_by_hint_and_roots_without_writing_and_respects_dir_bound() {
    let dir = std::env::temp_dir().join(format!("ns-fprobe-{}", store::new_id().unwrap()));
    fs::create_dir_all(&dir).unwrap();
    let repo_a = dir.join("Projects/alpha");
    let repo_b = dir.join("work/nested/beta");
    mk_repo(&repo_a, "git@GitHub.com:org/alpha.git");
    mk_repo(&repo_b, "https://github.com/org/beta.git");

    let res = probe(
        &dir,
        &[
            "https://github.com/org/alpha.git".into(),
            "github.com/org/beta".into(),
        ],
        &["Projects/alpha".into(), "../escape".into()],
        ProbeLimits::default(),
    );
    assert!(!res.truncated);
    assert_eq!(
        res.matches.get("github.com/org/alpha").unwrap(),
        &vec![fs::canonicalize(&repo_a).unwrap()]
    );
    assert_eq!(
        res.matches.get("github.com/org/beta").unwrap(),
        &vec![fs::canonicalize(&repo_b).unwrap()]
    );

    // Enforce tight directory bound: scanning stops cleanly with truncated=true.
    for i in 0..25 {
        fs::create_dir_all(dir.join(format!("src/d{i:02}"))).unwrap();
    }
    let bounded = probe(
        &dir,
        &["github.com/org/never".into()],
        &[],
        ProbeLimits {
            max_dirs: 5,
            max_duration: Duration::from_secs(5),
            max_depth: 3,
            max_entries_per_dir: MAX_ENTRIES_PER_DIR,
        },
    );
    assert!(bounded.truncated);
    assert_eq!(bounded.dirs_scanned, 5);

    // Enforce per-directory entry cap inside the read_dir loop.
    let entry_capped = probe(
        &dir,
        &["github.com/org/never".into()],
        &[],
        ProbeLimits {
            max_dirs: 2000,
            max_duration: Duration::from_secs(5),
            max_depth: 3,
            max_entries_per_dir: 3,
        },
    );
    assert!(entry_capped.truncated);

    // Enforce tight time bound: zero duration truncates immediately without scanning.
    let timed = probe(
        &dir,
        &["github.com/org/never".into()],
        &[],
        ProbeLimits {
            max_dirs: 2000,
            max_duration: Duration::ZERO,
            max_depth: 3,
            max_entries_per_dir: MAX_ENTRIES_PER_DIR,
        },
    );
    assert!(timed.truncated);
    assert_eq!(timed.dirs_scanned, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn probe_blocks_middle_component_symlink_hint_escape() {
    let base = std::env::temp_dir().join(format!("ns-fprobe-sym-{}", store::new_id().unwrap()));
    let fake_home = base.join("home");
    let outside = base.join("outside");
    let secret_repo = outside.join("secret-repo");
    fs::create_dir_all(&fake_home).unwrap();
    mk_repo(&secret_repo, "https://github.com/org/secret.git");
    std::os::unix::fs::symlink(&outside, fake_home.join("link")).unwrap();

    let res = probe(
        &fake_home,
        &["github.com/org/secret".into()],
        &["link/secret-repo".into()],
        ProbeLimits::default(),
    );
    assert!(
        res.matches.is_empty(),
        "middle-component symlink hint escaped home_dir: {:?}",
        res.matches
    );
    assert_eq!(res.dirs_scanned, 0);

    let _ = fs::remove_dir_all(&base);
}
