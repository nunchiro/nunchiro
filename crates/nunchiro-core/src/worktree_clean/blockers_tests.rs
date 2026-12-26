use super::*;
use crate::api::Request;
use crate::sessions::{Sessions, WorktreePlan};
use crate::worktree_clean::{Cleaner, pass};
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let mut c = Command::new("git");
    for k in crate::process::FIXTURE_SCRUB {
        c.env_remove(k);
    }
    let ok = c
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=F", "-c", "user.email=f@example.invalid"])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn home(name: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::canonicalize(home).unwrap()
}

#[test]
fn describe_loss_blocker_allows_clean_detached_head_with_no_unpushed_commits() {
    let clean_detached = WorktreeLoss {
        uncommitted: vec![],
        uncommitted_total: 0,
        ignored: vec![],
        ignored_total: 0,
        unpushed: vec![],
        unpushed_total: 0,
        kept_on: None,
        linked: vec![],
        too_large: false,
    };
    assert_eq!(describe_loss_blocker(&clean_detached, "feat"), None);

    let unpushed_detached = WorktreeLoss {
        unpushed: vec!["abc1234 wip".into()],
        unpushed_total: 1,
        ..clean_detached
    };
    let reason = describe_loss_blocker(&unpushed_detached, "feat").unwrap();
    assert!(reason.contains("detached HEAD") && reason.contains("1 unpushed commit"));
}

#[test]
fn describe_loss_blocker_counts_unlisted_dirty_tracked_files_accurately() {
    let loss = WorktreeLoss {
        uncommitted: (0..200).map(|i| format!(" M src/file_{i}.rs")).collect(),
        uncommitted_total: 250,
        ignored: vec![],
        ignored_total: 0,
        unpushed: vec![],
        unpushed_total: 0,
        kept_on: Some("feat".into()),
        linked: vec![],
        too_large: false,
    };
    let reason = describe_loss_blocker(&loss, "feat").unwrap();
    assert!(
        reason.contains("dirty working tree")
            && reason.contains("+50 more uncommitted changes")
            && !reason.contains("untracked files"),
        "unexpected reason: {reason}"
    );
}

#[test]
fn reserve_failure_skips_stopping_and_classifies_live_session() {
    assert_eq!(describe_reserve_blocker("core is stopping", false), None);
    assert_eq!(describe_reserve_blocker(RESERVE_LIVE, true), None);
    assert_eq!(
        describe_reserve_blocker(RESERVE_LIVE, false).as_deref(),
        Some("active session running in worktree")
    );
    // Substring "live" in an arbitrary error must NOT be misclassified as a live session.
    assert_eq!(
        describe_reserve_blocker("delivery queue busy", false).as_deref(),
        Some("worktree busy: delivery queue busy")
    );
}

#[test]
fn turning_off_auto_clean_setting_clears_in_memory_blockers() {
    let dir = home("wtc-setting-off");
    let mut sessions = Sessions::open(&dir).unwrap().with_user_home(&dir);
    let wt = dir.join("worktrees/repo/feat");
    let mut map = BTreeMap::new();
    map.insert(wt.clone(), "untracked files: BRIEF.md".to_string());
    replace_blockers(&dir, &map);
    assert_eq!(
        blocker_reason_for(&dir, &wt).as_deref(),
        Some("untracked files: BRIEF.md")
    );
    sessions
        .handle(Request::QuitSettings {
            patch: crate::api::LifetimePatch {
                auto_clean_worktrees: Some(false),
                ..Default::default()
            },
        })
        .unwrap();
    assert_eq!(blocker_reason_for(&dir, &wt), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn manual_remove_clears_in_memory_blocker_and_list_surfaces_facts_blocker() {
    let dir = home("wtc-manual-remove");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let sessions = Sessions::open(&dir).unwrap().with_user_home(&dir);
    let plan = sessions
        .worktree_plan(
            None,
            Request::Worktree {
                operation: "create".into(),
                project: Some(repo.clone()),
                path: None,
                branch: Some("dirty-wt".into()),
                base: "HEAD".into(),
                label: String::new(),
                from: None,
                confirm: None,
            },
        )
        .unwrap();
    let wt = plan.run().unwrap().0[0].path.clone();
    git(&wt, &["commit", "-q", "--allow-empty", "-m", "work"]);
    git(
        &repo,
        &["merge", "-q", "--no-ff", "-m", "merge", "dirty-wt"],
    );
    std::fs::write(wt.join("BRIEF.md"), "untracked\n").unwrap();

    let root = dir.join("worktrees");
    let mut cleaner = Cleaner::default();
    assert!(
        pass(
            &dir,
            &root,
            true,
            1,
            &[],
            &mut cleaner,
            &mut |_| Ok(()),
            &mut |_| {},
            &|| false,
        )
        .is_empty()
    );
    // `WorktreePlan::owner(..., "list")` surfaces the in-memory blocker on `facts.auto_clean_blocked`.
    let (listed, _, _) = WorktreePlan::owner(&dir, &root, "list", None)
        .run()
        .unwrap();
    let reason = listed
        .iter()
        .find(|w| w.path == wt)
        .and_then(|w| w.facts.as_ref())
        .and_then(|f| f.auto_clean_blocked.as_deref())
        .unwrap_or_default();
    assert!(
        reason.contains("untracked") && reason.contains("BRIEF.md"),
        "expected BRIEF.md blocker in facts, got: {reason:?}"
    );

    // Manual confirmed remove clears the in-memory blocker immediately.
    let (_, _, loss) = sessions
        .worktree_plan(
            None,
            Request::Worktree {
                operation: "remove".into(),
                project: Some(repo.clone()),
                path: Some(wt.clone()),
                branch: None,
                base: "HEAD".into(),
                label: String::new(),
                from: None,
                confirm: None,
            },
        )
        .unwrap()
        .run()
        .unwrap();
    assert!(loss.is_some());
    let (_, _, remaining_loss) = sessions
        .worktree_plan(
            None,
            Request::Worktree {
                operation: "remove".into(),
                project: Some(repo.clone()),
                path: Some(wt.clone()),
                branch: None,
                base: "HEAD".into(),
                label: String::new(),
                from: None,
                confirm: loss,
            },
        )
        .unwrap()
        .run()
        .unwrap();
    assert!(remaining_loss.is_none() && !wt.exists());
    assert_eq!(blocker_reason_for(&dir, &wt), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With a tip only the core's own proof counts: a confirm that came with it is gone, whatever is checked later.
#[test]
fn a_tip_takes_the_place_of_a_confirm() {
    let commits = WorktreeLoss {
        unpushed_total: 1,
        ..Default::default()
    };
    let home = Path::new("/nowhere");
    let confirmed = |tip: Option<String>| {
        let mut plan = WorktreePlan::owner(home, home, "remove", Some(home.into()));
        plan.excuse(Some(commits.clone()));
        plan.expect_tip(tip).unwrap();
        plan.agreed().0.cloned()
    };
    assert_eq!(confirmed(None), Some(commits.clone()));
    assert_eq!(confirmed(Some("a".repeat(40))), None);
}

/// The proof is for the commit that was sent, not for whatever the folder is at when the core looks.
#[test]
fn a_proof_is_for_the_tip_that_was_sent() {
    use crate::worktree_clean::trunk::proved_loss;
    let dir = std::env::temp_dir().join(format!("ns-proof-tip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (repo, wt) = (dir.join("repo"), dir.join("wt"));
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "initial"]);
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "work", wt.to_str().unwrap()],
    );
    git(&wt, &["commit", "-q", "--allow-empty", "-m", "own"]);
    let trunk = "refs/remotes/origin/main";
    let hub = "https://github.com/acme/app.git";
    git(&repo, &["remote", "add", "origin", hub]);
    git(&repo, &["update-ref", trunk, "refs/heads/work"]);
    git(&repo, &["symbolic-ref", "refs/remotes/origin/HEAD", trunk]);
    let read = |rev| crate::worktree_clean::read(&wt, &["rev-parse", rev]).unwrap();
    let (tip, before) = (read("HEAD"), read("HEAD~1"));
    let proved = proved_loss(&wt, &repo, tip.trim());
    let other = proved_loss(&wt, &repo, before.trim());
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(proved.is_some());
    assert_eq!(other, None);
}
