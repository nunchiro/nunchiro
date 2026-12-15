use super::*;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("tree-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(&dir).unwrap()
}

#[test]
fn located_preserves_linked_git_worktree_path() {
    let dir = temp_dir("locate-linked-wt");
    let repo = dir.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let git = |cwd: &Path, args: &[&str]| {
        let mut cmd = std::process::Command::new("git");
        for k in crate::process::FIXTURE_SCRUB {
            cmd.env_remove(k);
        }
        let out = cmd
            .arg("-C")
            .arg(cwd)
            .args([
                "-c",
                "user.name=F",
                "-c",
                "user.email=f@example.invalid",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&repo, &["init", "-q"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    let wt = dir.join("moved-wt");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            wt.to_str().unwrap(),
        ],
    );
    let wt_canon = fs::canonicalize(&wt).unwrap();
    let wt_str = wt_canon.to_str().unwrap();
    // Both `located()` and `TreeEdit::Add::checked()` must preserve the exact linked worktree path.
    assert_eq!(located(wt_str).unwrap(), wt_str);
    assert_eq!(
        check_edit(TreeEdit::Add {
            project: wt_str.into(),
            added: true,
        })
        .unwrap(),
        TreeEdit::Add {
            project: wt_str.into(),
            added: true,
        }
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn is_scratch_path_matches_only_dot_scratch_component() {
    assert!(is_scratch_path(Path::new("/work/repo/.scratch")));
    assert!(is_scratch_path(Path::new("/work/repo/.scratch/tmp-work")));
    assert!(!is_scratch_path(Path::new("/work/foo-scratch")));
    assert!(!is_scratch_path(Path::new("/work/foo-scratch/sub")));
    assert!(!is_scratch_path(Path::new("/work/.scratchpad/sub")));
}
