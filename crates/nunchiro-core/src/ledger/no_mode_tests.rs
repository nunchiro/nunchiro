//! Three refusals protect files that are not committed. Nothing else holds such files, so each is proved here in a place
//! that has no work mode and no rows of one.
use super::*;
use std::path::{Path, PathBuf};

pub(super) fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
}

/// A home, its project, and a worktree of it with `a.txt` from the only commit.
pub(super) fn project(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let id = crate::store::new_id().unwrap();
    let home = std::env::temp_dir().join(format!("nunchiro-no-mode-{name}-{id}"));
    std::fs::create_dir_all(home.join("repo")).unwrap();
    let home = home.canonicalize().unwrap();
    let (repo, tree) = (home.join("repo"), home.join("tree"));
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-qm", "first"]);
    let path = tree.to_str().unwrap();
    git(&repo, &["worktree", "add", "-q", "--detach", path]);
    (home, repo, tree)
}

/// `place` reviews by hand and has a judge. No work mode is stored for it.
fn without_a_mode(ledger: &Ledger, place: &Path) {
    let rules = ledger.set_rule(place, |p| {
        p.way = "solo".into();
        super::ops::rule(p, "judge", "test -f a.txt", None)?;
        Ok(())
    });
    let rules = rules.unwrap();
    assert_eq!(rules.profile, None);
    assert!(rules.policy.is_empty());
}

/// One file that git tracks is changed, or one is new.
fn leave(dir: &Path, new: bool) {
    let file = if new { "new.txt" } else { "a.txt" };
    std::fs::write(dir.join(file), "two\n").unwrap();
}

fn asked(operation: &str, task: &Task) -> crate::api::Request {
    let ask = serde_json::json!({"op": "task", "operation": operation, "text": "", "id": task.id, "project": task.place});
    serde_json::from_value(ask).unwrap()
}

#[test]
fn prove_is_refused_with_uncommitted_files() {
    for in_worktree in [true, false] {
        for new in [true, false] {
            let (home, repo, tree) = project("prove");
            let ledger = Ledger::open(&home);
            without_a_mode(&ledger, &repo);
            let (task, _) = ledger.make(&repo, None, "Prove", &[], false, 1).unwrap();
            if in_worktree {
                ledger.attach(&task.id, &tree, 2).unwrap();
            }
            leave(if in_worktree { &tree } else { &repo }, new);
            let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
            let case = format!("worktree: {in_worktree}, new file: {new}");
            let refused = dispatch(&registry, None, asked("prove", &task));
            let why = refused.map(drop).expect_err(&case);
            assert!(why.contains("uncommitted changes"), "{case}: {why}");
            assert!(ledger.list().unwrap()[0].receipt.is_none(), "{case}");
            std::fs::remove_dir_all(home).unwrap();
        }
    }
}

/// The pass of a reviewer seat for the files as they are now, uncommitted ones included.
fn reviewed(ledger: &Ledger, task: &Task) {
    let revision = revision_of(task).unwrap();
    let review = Review {
        revision: revision.clone(),
        pass: true,
        note: "ok".into(),
        by: "reviewer".into(),
        name: "Reviewer".into(),
        at: 3,
        lead: false,
    };
    let task = ledger.fixture_review(&task.id, review).unwrap();
    assert!(super::review::passed(&task, Some(&revision)));
}

#[test]
fn merge_of_a_reviewed_worktree_is_refused_with_uncommitted_files() {
    let of_that_state = Some("reviewed with uncommitted files");
    let after_the_review = Some("a Reviewer must pass these files first");
    // A new file alone does not stop it: the yes names the commit, and the file is no part of it.
    for (new, before_review, refusal) in [
        (false, true, of_that_state),
        (false, false, after_the_review),
        (true, true, None),
    ] {
        let case = format!("new file: {new}, left before the review: {before_review}");
        let (home, repo, tree) = project("merge");
        let ledger = Ledger::open(&home);
        without_a_mode(&ledger, &repo);
        let (task, _) = ledger.make(&repo, None, "Merge", &[], false, 1).unwrap();
        std::fs::write(tree.join("b.txt"), "work\n").unwrap();
        git(&tree, &["add", "b.txt"]);
        git(&tree, &["commit", "-qm", "work"]);
        let task = ledger.attach(&task.id, &tree, 2).unwrap();
        if before_review {
            leave(&tree, new);
            reviewed(&ledger, &task);
        } else {
            reviewed(&ledger, &task);
            leave(&tree, new);
        }
        let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
        let merged = dispatch(&registry, None, asked("merge", &task)).map(drop);
        let cards = registry.lock().unwrap().queue.owner_items().len();
        if let Some(words) = refusal {
            let why = merged.expect_err(&case);
            assert!(why.contains(words), "{case}: {why}");
            assert_eq!(cards, 0, "{case}");
        } else {
            assert_eq!((merged, cards), (Ok(()), 1), "{case}: the user is asked");
        }
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn close_by_an_agent_is_refused_with_uncommitted_files() {
    // None: nothing is left in the worktree, so the same close goes through.
    for left in [Some(true), Some(false), None] {
        let (home, repo, tree) = project("close");
        let ledger = Ledger::open(&home);
        without_a_mode(&ledger, &repo);
        let (task, _) = ledger.make(&repo, None, "Close", &[], false, 1).unwrap();
        ledger.attach(&task.id, &tree, 2).unwrap();
        if let Some(new) = left {
            leave(&tree, new);
        }
        let request = close::CloseRequest {
            task_id: &task.id,
            how: "done",
            is_owner: false,
            enforce_close_guard: true,
            caller_session: Some("lead"),
            caller_name: "Lead",
            receipt: None,
            now: 3,
        };
        let closed =
            close::close_item_with_hooks(&ledger, request, None, &|_| Default::default(), &|_| {
                Ok(Default::default())
            })
            .map(drop);
        let open = ledger.list().unwrap()[0].closed.is_none();
        if left.is_some() {
            let why = closed.expect_err("files are left");
            assert!(why.contains("(dirty)"), "{why}");
            assert!(open);
        } else {
            assert_eq!((closed, open), (Ok(()), false));
        }
        std::fs::remove_dir_all(home).unwrap();
    }
}
