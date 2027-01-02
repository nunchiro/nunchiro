use super::{agent_done, assert_waiter_state, commit_file, finish_with_hook, git, prerequisite};
use crate::ledger::{Ledger, Review, Task, close, in_project, lines, revision_of, view};
use std::path::{Path, PathBuf};

mod removal_tests;
mod window_done_tests;

fn lane() -> (PathBuf, Ledger, Task) {
    let (home, ledger, task) = prerequisite(false);
    ledger
        .set_place(&task.place, Some("solo"), None, None)
        .unwrap();
    let task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.auto = false;
            Ok(true)
        })
        .unwrap();
    let wt = &task.worktrees[0];
    git(wt, &["switch", "-qc", "lane"]);
    commit_file(wt, "shared");
    commit_file(wt, "second");
    (home, ledger, task)
}

fn squash(place: &Path) {
    git(place, &["merge", "--squash", "lane"]);
    git(place, &["commit", "-qm", "combined"]);
}

fn edit(place: &Path) {
    std::fs::write(place.join("shared"), "later\n").unwrap();
    git(place, &["commit", "-qam", "later"]);
}

fn current(ledger: &Ledger, task: &Task) -> Task {
    ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap()
}

fn give_away(ledger: &Ledger, task: &Task) {
    let (other, _) = ledger
        .make(&task.place, None, "next", &[], false, 2)
        .unwrap();
    ledger.attach(&other.id, &task.worktrees[0], 3).unwrap();
}

fn held(ledger: &Ledger, task: &Task) {
    let err = agent_done(ledger, task).unwrap_err();
    assert!(
        err.contains("branch") && err.contains("item_has_open_work"),
        "{err}"
    );
}

#[test]
fn squash_before_move_survives_a_later_edit() {
    let (home, ledger, task) = lane();
    squash(&task.place);
    give_away(&ledger, &task);
    edit(&task.place);
    assert_waiter_state(agent_done(&ledger, &task).unwrap(), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn squash_after_move_settles_the_saved_tip() {
    let (home, ledger, task) = lane();
    give_away(&ledger, &task);
    held(&ledger, &task);
    squash(&task.place);
    commit_file(&task.worktrees[0], "other");
    assert_waiter_state(agent_done(&ledger, &task).unwrap(), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn edited_squash_after_departure_is_inconclusive() {
    let (home, ledger, task) = lane();
    ledger.worktree_taken(&task.worktrees[0], 3).unwrap();
    squash(&task.place);
    edit(&task.place);
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn old_task_and_returning_folder_keep_the_first_move() {
    let (home, ledger, task) = lane();
    let mut old = serde_json::to_value(&task).unwrap();
    old.as_object_mut().unwrap().remove("departure");
    std::fs::write(
        &ledger.file,
        serde_json::json!({"version":1,"next":12,"tasks":[old]}).to_string(),
    )
    .unwrap();
    let ledger = Ledger::open(&home);
    // An old file has no project settings, so the project would ask for a review before the move is looked at.
    ledger
        .set_place(&task.place, Some("solo"), None, None)
        .unwrap();
    give_away(&ledger, &task);
    let wt = &task.worktrees[0];
    git(wt, &["switch", "--detach", "main"]);
    ledger.attach(&task.id, wt, 4).unwrap();
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn board_done_and_drag_keep_waiters_until_retry() {
    use crate::api::{BoardReq, Request};
    use crate::board::{
        Source,
        rights::{Writer, serve},
    };
    for drag in [false, true] {
        let (home, ledger, task) = lane();
        give_away(&ledger, &task);
        let id = task.id.clone();
        let req = Request::Board(if drag {
            BoardReq::BoardMove {
                id,
                source: Source::Item,
                column: "done".into(),
            }
        } else {
            BoardReq::BoardDone { id, receipt: None }
        });
        {
            let _probes = close::prepare_owner_board_close(&home, &req).unwrap();
            serve(&home, &[], Writer::Owner, req).unwrap();
        }
        assert_waiter_state(current(&ledger, &task), true);
        held(&ledger, &task);
        squash(&task.place);
        assert_waiter_state(agent_done(&ledger, &task).unwrap(), false);
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn move_after_done_keeps_open_work() {
    let (home, ledger, task) = lane();
    assert_waiter_state(ledger.close(&task.id, "done", 2).unwrap(), true);
    give_away(&ledger, &task);
    assert!(current(&ledger, &task).worktrees.is_empty());
    held(&ledger, &task);
    squash(&task.place);
    assert_waiter_state(agent_done(&ledger, &task).unwrap(), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn list_checks_the_mark_at_read_and_write() {
    let (home, ledger, task) = lane();
    let clean = home.join("clean");
    git(
        &task.place,
        &["worktree", "add", "--detach", clean.to_str().unwrap()],
    );
    ledger.attach(&task.id, &clean, 2).unwrap();
    give_away(&ledger, &task);
    let revision = revision_of(&current(&ledger, &task)).unwrap();
    ledger
        .fixture_review(
            &task.id,
            Review {
                revision: revision.clone(),
                pass: true,
                lead: false,
                by: "reader".into(),
                name: "Reader".into(),
                note: String::new(),
                at: 4,
            },
        )
        .unwrap();
    let approved = ledger.merge_ok(&task.id, &revision, 5).unwrap();
    assert!(!in_project(&approved));
    let row = view(approved, &|_| Default::default(), vec![], &revision);
    assert!(lines(&row, false).contains("branch"));
    assert!(
        ledger
            .close(&task.id, "merged", 6)
            .unwrap()
            .closed
            .is_none()
    );
    ledger.worktree_gone(&clean, Some(true), 7).unwrap();
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn two_moves_need_one_owner_decision() {
    let (home, ledger, task) = lane();
    let other = home.join("another");
    git(
        &task.place,
        &["worktree", "add", "--detach", other.to_str().unwrap()],
    );
    commit_file(&other, "third");
    ledger.attach(&task.id, &other, 2).unwrap();
    give_away(&ledger, &task);
    ledger.worktree_taken(&other, 4).unwrap();
    squash(&task.place);
    let err = agent_done(&ledger, &task).unwrap_err();
    assert!(
        err.contains("branch") && err.contains("other moves"),
        "{err}"
    );
    assert_waiter_state(
        finish_with_hook(&ledger, &task, true, &|_| Ok(Default::default())).unwrap(),
        true,
    );
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn missing_folder_keeps_an_automatic_task() {
    let (home, ledger, task) = prerequisite(false);
    let wt = &task.worktrees[0];
    git(&task.place, &["worktree", "remove", wt.to_str().unwrap()]);
    ledger.worktree_taken(wt, 3).unwrap();
    held(&ledger, &task);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn old_pending_heads_become_one_mark_on_save() {
    migrate_heads(false);
}

#[test]
fn budget_retirement_keeps_the_departing_commit() {
    migrate_heads(true);
}

fn migrate_heads(retire: bool) {
    let (home, ledger, task) = lane();
    let tip = revision_of(&task).unwrap();
    ledger.close(&task.id, "done", 2).unwrap();
    let read = || {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&ledger.file).unwrap()).unwrap()
    };
    let mut old = read();
    old["tasks"][0]["worktrees"] = serde_json::json!([]);
    old["pending_heads"] = serde_json::json!({(task.id.clone()):[[task.worktrees[0],tip]]});
    let place = task.place.to_str().unwrap();
    if retire {
        old["places"][place]["run_budget"] = 2.into();
    }
    std::fs::write(&ledger.file, old.to_string()).unwrap();
    if retire {
        ledger.retire_budget_caps(3).unwrap();
        assert!(read()["places"][place].get("run_budget").is_none());
    } else {
        ledger
            .make(&task.place, None, "next", &[], false, 3)
            .unwrap();
    }
    assert!(read().get("pending_heads").is_none());
    assert!(current(&ledger, &task).departure.is_some());
    held(&ledger, &task);
    squash(&task.place);
    assert_waiter_state(agent_done(&ledger, &task).unwrap(), false);
    std::fs::remove_dir_all(home).unwrap();
}

fn remove_folder(ledger: &Ledger, task: &Task, branch: &str, before_remove: impl FnOnce()) {
    let w: crate::api::Worktree = serde_json::from_value(serde_json::json!({
        "project":task.place, "path":task.worktrees[0], "branch":branch, "label":""
    }))
    .unwrap();
    let mut proof = close::departure(ledger, &w.path, Some(&w))
        .unwrap()
        .unwrap();
    before_remove();
    if w.path.exists() {
        git(
            &w.project,
            &["worktree", "remove", w.path.to_str().unwrap()],
        );
    }
    proof.removed(&w);
    ledger
        .worktree_gone_with_seats(&w.path, Some(proof.merged), Some(&proof), 9, |_| true)
        .unwrap();
}

#[test]
fn removal_checks_each_task_at_its_own_place_and_version() {
    let (home, ledger, task) = lane();
    let behind = home.join("behind");
    git(
        &task.place,
        &["worktree", "add", "--detach", behind.to_str().unwrap()],
    );
    let shared = |place: &Path, name: &str| {
        let (other, _) = ledger.make(place, None, name, &[], false, 2).unwrap();
        ledger
            .change_task_with_wakes(&other.id, |t, _| {
                t.worktrees.clone_from(&task.worktrees);
                Ok(true)
            })
            .unwrap()
    };
    let old = shared(&behind, "waiting");
    let edited = shared(&task.place, "edited");
    for t in [&task, &old, &edited] {
        ledger.close(&t.id, "done", 3).unwrap();
    }
    let open = shared(&task.place, "active");
    let tip = revision_of(&task).unwrap();
    squash(&task.place);
    remove_folder(&ledger, &task, "lane", || {
        ledger
            .change_task_with_wakes(&edited.id, |t, _| {
                t.title.push_str(" again");
                Ok(true)
            })
            .unwrap();
    });
    assert_waiter_state(current(&ledger, &task), false);
    assert_waiter_state(current(&ledger, &open), false);
    assert!(
        matches!(current(&ledger, &old).departure, Some(close::OpenWork::Moved {tip:Some(saved),..}) if saved == tip)
    );
    assert!(matches!(
        current(&ledger, &edited).departure,
        Some(close::OpenWork::Moved { tip: None, .. })
    ));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_dropped_task_has_no_move_to_confirm() {
    for guarded in [true, false] {
        let (home, ledger, task) = lane();
        give_away(&ledger, &task);
        assert!(current(&ledger, &task).departure.is_some());
        let closed = if guarded {
            close::close_item_with_hooks(
                &ledger,
                close::CloseRequest {
                    task_id: &task.id,
                    how: "dropped",
                    is_owner: true,
                    enforce_close_guard: true,
                    caller_session: None,
                    caller_name: "Owner",
                    receipt: None,
                    now: 5,
                },
                None,
                &|_| Default::default(),
                &|_| Ok(Default::default()),
            )
            .unwrap()
            .0
        } else {
            ledger.close(&task.id, "dropped", 5).unwrap()
        };
        assert!(current(&ledger, &task).departure.is_none());
        let row = view(closed, &|_| Default::default(), vec![], "");
        assert!(!lines(&row, true).contains("--confirm-moved"));
        assert_eq!(row.task.closed.unwrap().how, "dropped");
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn board_done_settles_merged_moves() {
    board_settles(false);
}

#[test]
fn dragging_to_done_settles_merged_moves() {
    board_settles(true);
}

fn board_settles(drag: bool) {
    use crate::api::{BoardReq, Request};
    use crate::board::{
        Source,
        rights::{Writer, serve},
    };
    for retry in [false, true] {
        let (home, ledger, task) = lane();
        give_away(&ledger, &task);
        let done = || {
            let id = task.id.clone();
            let req = Request::Board(if drag {
                BoardReq::BoardMove {
                    id,
                    source: Source::Item,
                    column: "done".into(),
                }
            } else {
                BoardReq::BoardDone { id, receipt: None }
            });
            let _probes = close::prepare_owner_board_close(&home, &req).unwrap();
            serve(&home, &[], Writer::Owner, req).unwrap();
        };
        if retry {
            done();
            assert_waiter_state(current(&ledger, &task), true);
        }
        squash(&task.place);
        done();
        let closed = current(&ledger, &task);
        assert!(closed.departure.is_none());
        assert_waiter_state(closed, false);
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn board_done_does_not_use_an_earlier_task_version() {
    use crate::api::{BoardReq, Request};
    use crate::board::rights::{Writer, serve};
    let (home, ledger, task) = lane();
    give_away(&ledger, &task);
    squash(&task.place);
    let req = Request::Board(BoardReq::BoardDone {
        id: task.id.clone(),
        receipt: None,
    });
    let _probes = close::prepare_owner_board_close(&home, &req).unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.title.push_str(" again");
            Ok(true)
        })
        .unwrap();
    serve(&home, &[], Writer::Owner, req).unwrap();
    let row = current(&ledger, &task);
    assert!(row.departure.is_some());
    assert_waiter_state(row, true);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn detached_head_is_checked_at_removal() {
    let (home, ledger, task) = prerequisite(false);
    remove_folder(&ledger, &task, "", || {});
    assert_waiter_state(current(&ledger, &task), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_switched_branch_is_checked_at_removal() {
    let (home, ledger, task) = lane();
    squash(&task.place);
    git(&task.worktrees[0], &["branch", "-m", "renamed"]);
    remove_folder(&ledger, &task, "lane", || {});
    assert_waiter_state(current(&ledger, &task), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_unreadable_head_keeps_an_uncertain_move() {
    let (home, ledger, task) = prerequisite(false);
    git(
        &task.place,
        &["worktree", "remove", task.worktrees[0].to_str().unwrap()],
    );
    remove_folder(&ledger, &task, "", || {});
    assert!(matches!(
        current(&ledger, &task).departure,
        Some(close::OpenWork::Moved { tip: None, .. })
    ));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn commits_that_change_no_file_keep_the_waiter() {
    let (home, ledger, task) = lane();
    let wt = &task.worktrees[0];
    git(wt, &["revert", "--no-edit", "HEAD", "HEAD~1"]);
    give_away(&ledger, &task);
    held(&ledger, &task);
    git(&task.place, &["merge", "--ff-only", "lane"]);
    assert_waiter_state(agent_done(&ledger, &task).unwrap(), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_submodule_that_git_hides_is_not_landed_by_a_squash_of_the_files() {
    let (home, _, task) = prerequisite(false);
    let place = &task.place;
    let link = |id: &str| {
        let entry = format!("160000,{},sub", id.repeat(40));
        git(place, &["update-index", "--add", "--cacheinfo", &entry]);
        git(place, &["commit", "-qm", "submodule"]);
    };
    let hidden = "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n";
    std::fs::write(place.join(".gitmodules"), hidden).unwrap();
    git(place, &["add", ".gitmodules"]);
    link("1");
    git(place, &["switch", "-qc", "lane"]);
    commit_file(place, "shared");
    link("2");
    git(place, &["switch", "-q", "main"]);
    git(place, &["checkout", "lane", "--", "shared"]);
    git(place, &["commit", "-qm", "combined"]);
    let landed = || crate::worktree_clean::squashed(place, "main", "lane");
    assert!(!landed());
    link("2");
    assert!(landed());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_moved_folder_still_needs_its_review_before_and_after_it_landed() {
    let (home, ledger, task) = lane();
    ledger
        .set_rule(&task.place, |p| {
            p.review_paths.push("shared".into());
            Ok(())
        })
        .unwrap();
    let still_owed = |when: &str| {
        let err = agent_done(&ledger, &task).unwrap_err();
        assert!(err.contains("required review path"), "{when}: {err}");
    };
    still_owed("with its folder");
    give_away(&ledger, &task);
    still_owed("after the move");
    squash(&task.place);
    still_owed("after it landed");
    assert!(current(&ledger, &task).closed.is_none());
    std::fs::remove_dir_all(home).unwrap();
}
