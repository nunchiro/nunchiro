use super::{
    assert_waiter_state, close, commit_file, current, git, give_away, held, lane, remove_folder,
    squash,
};

#[test]
fn automatic_cleanup_checks_the_recorded_branch() {
    use crate::worktree_clean::{Cleaner, DELAY_MS, pass};
    let (home, ledger, task) = lane();
    let path = &task.worktrees[0];
    git(path, &["branch", "-m", "feat"]);
    let record = serde_json::json!({
        "project": task.place, "path": path, "branch": "feat", "label": ""
    });
    std::fs::write(
        home.join("worktrees.json"),
        serde_json::json!({"version": 1, "worktrees": [record]}).to_string(),
    )
    .unwrap();
    let (waiter, _) = ledger
        .make(&task.place, Some("lead"), "next", &[], false, 2)
        .unwrap();
    let waiter = ledger
        .set_after(&waiter.id, std::slice::from_ref(&task.id), "lead", 3)
        .unwrap();
    git(path, &["switch", "-qc", "other", "main"]);
    commit_file(path, "landed");
    git(&task.place, &["merge", "--ff-only", "other"]);
    let mut cleaner = Cleaner::default();
    for now in [1, 1 + DELAY_MS] {
        let done = pass(
            &home,
            &home,
            true,
            now,
            &[],
            &mut cleaner,
            &mut |_| Ok(()),
            &mut |_| {},
            &|| false,
        );
        assert_eq!(done.len(), usize::from(now > 1));
    }
    assert!(!path.exists());
    let saved = current(&ledger, &task);
    assert!(saved.closed.is_none());
    assert_eq!(
        serde_json::to_value(&saved).unwrap()["departure"]["kind"],
        "moved"
    );
    let all = ledger.list().unwrap();
    assert_eq!(
        crate::ledger::blockers(&current(&ledger, &waiter), &all).len(),
        1
    );
    assert!(crate::ledger::after::releases(&all).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn detached_head_keeps_the_recorded_branch_in_the_check() {
    let (home, ledger, task) = lane();
    git(&task.worktrees[0], &["switch", "--detach", "main"]);
    remove_folder(&ledger, &task, "lane", || {});
    assert!(current(&ledger, &task).departure.is_some());
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn removal_checks_the_recorded_branch_before_it_is_renamed() {
    let (home, ledger, task) = lane();
    git(&task.worktrees[0], &["switch", "--detach", "main"]);
    remove_folder(&ledger, &task, "lane", || {
        git(&task.place, &["branch", "-m", "lane", "other"]);
    });
    assert!(current(&ledger, &task).departure.is_some());
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn removal_checks_a_commit_added_to_the_branch_during_removal() {
    let (home, ledger, task) = lane();
    squash(&task.place);
    remove_folder(&ledger, &task, "lane", || {
        commit_file(&task.worktrees[0], "later");
    });
    assert!(current(&ledger, &task).departure.is_some());
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn removal_rechecks_the_original_head_against_the_project() {
    let (home, ledger, task) = lane();
    squash(&task.place);
    git(&task.worktrees[0], &["switch", "--detach"]);
    remove_folder(&ledger, &task, "lane", || {
        git(&task.place, &["switch", "--detach", "main~1"]);
        git(&task.place, &["branch", "-f", "lane", "HEAD"]);
    });
    assert!(current(&ledger, &task).departure.is_some());
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn removal_accepts_two_distinct_merged_commits() {
    let (home, ledger, task) = lane();
    squash(&task.place);
    git(&task.worktrees[0], &["switch", "--detach", "main"]);
    remove_folder(&ledger, &task, "lane", || {});
    assert_waiter_state(current(&ledger, &task), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn window_done_keeps_the_move_until_task_done() {
    window_done(false);
}

#[test]
fn window_drag_to_done_keeps_the_move_until_task_done() {
    window_done(true);
}

fn window_done(drag: bool) {
    use crate::api::{BoardReq, Request};
    use std::sync::{Arc, Mutex};
    let (home, ledger, task) = lane();
    give_away(&ledger, &task);
    let registry = Arc::new(Mutex::new(crate::sessions::Sessions::open(&home).unwrap()));
    let done = || {
        let id = task.id.clone();
        let request = Request::Board(if drag {
            BoardReq::BoardMove {
                id,
                source: crate::board::Source::Item,
                column: "done".into(),
            }
        } else {
            BoardReq::BoardDone { id, receipt: None }
        });
        let frame = serde_json::json!({"id": 1, "request": request});
        let reply = crate::http::tests::window_answer(&registry, &home, frame);
        assert!(reply["response"]["Ok"].is_object(), "{reply}");
    };
    done();
    assert_waiter_state(current(&ledger, &task), true);
    squash(&task.place);
    done();
    let closed = current(&ledger, &task);
    assert!(closed.departure.is_some());
    assert_waiter_state(closed, true);
    let checked = super::agent_done(&ledger, &task).unwrap();
    assert!(checked.departure.is_none());
    assert_waiter_state(checked, false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn one_removal_retires_both_merge_cards_and_releases_both_waiters() {
    let (home, ledger, task) = lane();
    let (other, _) = ledger
        .make(&task.place, None, "second", &[], false, 2)
        .unwrap();
    let other = ledger
        .change_task_with_wakes(&other.id, |t, _| {
            t.worktrees.clone_from(&task.worktrees);
            Ok(true)
        })
        .unwrap();
    let mut sessions = crate::sessions::Sessions::open(&home).unwrap();
    let cards = [&task, &other].map(|t| sessions.ask_merge("owner", t, "abc123", None).unwrap());
    assert_ne!(cards[0], cards[1]);
    let registry = std::sync::Mutex::new(sessions);
    squash(&task.place);
    let path = &task.worktrees[0];
    let w: crate::api::Worktree = serde_json::from_value(serde_json::json!({
        "project": task.place, "path": path, "branch": "lane", "label": ""
    }))
    .unwrap();
    let mut proof = close::departure(&ledger, path, Some(&w)).unwrap();
    git(&task.place, &["worktree", "remove", path.to_str().unwrap()]);
    proof.removed(&w);
    crate::ledger::worktree_removed(
        &registry,
        &home,
        path,
        Some(proof.merged),
        Some(&proof),
        &[],
        9,
    )
    .unwrap();
    for (t, card) in [&task, &other].into_iter().zip(cards) {
        assert_waiter_state(current(&ledger, t), false);
        assert!(
            registry
                .lock()
                .unwrap()
                .queue
                .owner_decision(&card)
                .is_none()
        );
    }
    std::fs::remove_dir_all(home).unwrap();
}
