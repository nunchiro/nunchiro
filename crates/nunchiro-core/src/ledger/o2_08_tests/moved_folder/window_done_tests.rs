//! Done in the window is stored and answered at once; the look at Git and GitHub comes after it and only takes the mark
//! of open work away.
use super::{assert_waiter_state, close, commit_file, current, git, give_away, lane, squash};
use crate::api::{BoardReq, Request};
use crate::ledger::{Ledger, PrSeen, SeatNow, Task};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

type Registry = Arc<Mutex<crate::sessions::Sessions>>;
type Seats = Result<BTreeMap<String, SeatNow>, String>;
type Prs = BTreeMap<(String, u32), PrSeen>;

fn registry(home: &Path) -> Registry {
    Arc::new(Mutex::new(crate::sessions::Sessions::open(home).unwrap()))
}

fn asks(registry: &Registry, home: &Path, request: BoardReq) {
    let frame = serde_json::json!({"id": 1, "request": Request::Board(request)});
    let reply = crate::http::tests::window_answer(registry, home, frame);
    assert!(reply["response"]["Ok"].is_object(), "{reply}");
}

fn done(task: &Task, drag: bool) -> BoardReq {
    let id = task.id.clone();
    if drag {
        BoardReq::BoardMove {
            id,
            source: crate::board::Source::Item,
            column: "done".into(),
        }
    } else {
        BoardReq::BoardDone { id, receipt: None }
    }
}

fn settles(ledger: &Ledger, task: &Task) -> Task {
    for _ in 0..500 {
        if !close::pending_done(&current(ledger, task)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The look also retires the cards and tells the Lead: wait for its end before the home goes.
    drop(close::LOOK.lock());
    current(ledger, task)
}

fn merge(task: &Task) {
    git(&task.place, &["merge", "-q", "--ff-only", "lane"]);
}

fn look(ledger: &Ledger, task: &Task) -> Result<Option<Task>, String> {
    look_while(ledger, task, || {})
}

/// `during` happens after the first reading of the folders and before the save.
fn look_while(ledger: &Ledger, task: &Task, during: impl Fn()) -> Result<Option<Task>, String> {
    look_with(ledger, task, &|_| Default::default(), &|_| {
        during();
        Ok(Default::default())
    })
}

fn look_with(
    ledger: &Ledger,
    task: &Task,
    prs: close::PrRefreshHook<'_>,
    seats: close::SeatStateHook<'_>,
) -> Result<Option<Task>, String> {
    let record = |path: &Path| -> Option<crate::api::Worktree> {
        let store = std::fs::read(ledger.file.with_file_name("worktrees.json")).ok()?;
        let store: serde_json::Value = serde_json::from_slice(&store).ok()?;
        let rows: Vec<crate::api::Worktree> =
            serde_json::from_value(store["worktrees"].clone()).ok()?;
        rows.into_iter().find(|w| w.path == path)
    };
    match close::look(ledger, &task.id, prs, seats, &record)? {
        Some(looked) => looked.save(ledger, Default::default()),
        None => Ok(None),
    }
}

fn record(home: &Path, task: &Task, branch: &str) {
    let rows: Vec<_> = (task.worktrees.iter())
        .map(|w| {
            serde_json::json!({
                "project": task.place, "path": w, "branch": branch, "label": "", "root": home
            })
        })
        .collect();
    let store = serde_json::json!({"version": 1, "worktrees": rows});
    std::fs::write(home.join("worktrees.json"), store.to_string()).unwrap();
}

#[test]
fn window_done_settles_a_landed_move() {
    settles_a_landed_move(false);
}

#[test]
fn window_drag_to_done_settles_a_landed_move() {
    settles_a_landed_move(true);
}

fn settles_a_landed_move(drag: bool) {
    let (home, ledger, task) = lane();
    give_away(&ledger, &task);
    let registry = registry(&home);
    asks(&registry, &home, done(&task, drag));
    assert_waiter_state(current(&ledger, &task), true);
    squash(&task.place);
    asks(&registry, &home, done(&task, drag));
    let settled = settles(&ledger, &task);
    assert!(settled.departure.is_none());
    assert_waiter_state(settled, false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn window_answers_before_the_look() {
    let (home, ledger, task) = lane();
    merge(&task);
    record(&home, &task, "lane");
    let registry = registry(&home);
    let held = close::LOOK.lock().unwrap();
    asks(&registry, &home, done(&task, true));
    asks(&registry, &home, BoardReq::BoardSnapshot);
    let answered = current(&ledger, &task);
    assert_waiter_state(answered.clone(), true);
    drop(held);
    let settled = settles(&ledger, &task);
    assert_eq!(
        settled.closed.as_ref().unwrap().at,
        answered.closed.unwrap().at
    );
    assert_waiter_state(settled, false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_merged_clean_folder_and_a_merged_pull_request_settle() {
    let (home, ledger, task) = lane();
    merge(&task);
    record(&home, &task, "lane");
    link(&ledger, &task);
    ledger.close(&task.id, "done", 2).unwrap();
    let merged = |links: &[(String, u32)]| -> Prs {
        links.iter().map(|l| (l.clone(), PrSeen::Merged)).collect()
    };
    let got = look_with(&ledger, &task, &merged, &|_| Ok(Default::default()));
    assert!(got.unwrap().is_some());
    let settled = current(&ledger, &task);
    assert_eq!(settled.closed.as_ref().unwrap().at, 2);
    assert_waiter_state(settled, false);
    std::fs::remove_dir_all(home).unwrap();
}

fn link(ledger: &Ledger, task: &Task) {
    let pr = crate::ledger::parse_link("pr:org/repo#12").unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.links.push(pr);
            Ok(true)
        })
        .unwrap();
}

/// Open work keeps the mark, and the look writes nothing.
fn keeps(change: impl FnOnce(&Ledger, &Task)) {
    let (home, ledger, task) = lane();
    merge(&task);
    record(&home, &task, "lane");
    change(&ledger, &task);
    ledger.close(&task.id, "done", 3).unwrap();
    let before = std::fs::read(&ledger.file).unwrap();
    assert!(look(&ledger, &task).unwrap().is_none());
    assert_eq!(std::fs::read(&ledger.file).unwrap(), before);
    assert!(close::pending_done(&current(&ledger, &task)));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_commit_ahead_keeps_the_mark() {
    keeps(|_, t| commit_file(&t.worktrees[0], "third"));
}

#[test]
fn an_unsaved_file_keeps_the_mark() {
    keeps(|_, t| std::fs::write(t.worktrees[0].join("draft"), "x").unwrap());
}

#[test]
fn a_folder_that_cannot_be_read_keeps_the_mark() {
    keeps(|_, t| std::fs::remove_dir_all(&t.worktrees[0]).unwrap());
}

#[test]
fn an_open_pull_request_keeps_the_mark() {
    keeps(link);
}

#[test]
fn an_open_child_keeps_the_mark() {
    keeps(|ledger, t| {
        let (child, _) = ledger.make(&t.place, None, "part", &[], false, 2).unwrap();
        ledger
            .change_task_with_wakes(&child.id, |c, _| {
                c.parent = Some(t.id.clone());
                Ok(true)
            })
            .unwrap();
    });
}

#[test]
fn a_live_worker_and_unknown_seats_keep_the_mark() {
    let (home, ledger, task) = lane();
    merge(&task);
    record(&home, &task, "lane");
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats = vec![
                serde_json::from_value(serde_json::json!({
                    "session": "writer", "name": "Writer", "role": "builder", "writes": true, "at": 1
                }))
                .unwrap(),
            ];
            Ok(true)
        })
        .unwrap();
    ledger.close(&task.id, "done", 3).unwrap();
    let live = |_: &Task| -> Seats {
        let now = SeatNow {
            live: true,
            state: "working",
        };
        Ok([("writer".to_string(), now)].into())
    };
    let prs = |_: &[(String, u32)]| Prs::new();
    assert!(look_with(&ledger, &task, &prs, &live).unwrap().is_none());
    assert!(look_with(&ledger, &task, &prs, &|_| Err("busy".into())).is_err());
    assert!(close::pending_done(&current(&ledger, &task)));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_task_that_changes_during_the_look_keeps_its_new_state() {
    for closed_again in [false, true] {
        let (home, ledger, task) = lane();
        merge(&task);
        record(&home, &task, "lane");
        ledger.close(&task.id, "done", 3).unwrap();
        let moved = |_: &Task| -> Seats {
            ledger.change_task_with_wakes(&task.id, |t, _| {
                t.closed = None;
                Ok(true)
            })?;
            if closed_again {
                ledger.close(&task.id, "done", 5)?;
            }
            Ok(Default::default())
        };
        let prs = |_: &[(String, u32)]| Prs::new();
        assert!(look_with(&ledger, &task, &prs, &moved).is_err());
        let now = current(&ledger, &task);
        assert_eq!(now.closed.is_some(), closed_again);
        assert_eq!(close::pending_done(&now), closed_again);
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn an_open_task_gets_no_look() {
    let (home, ledger, task) = lane();
    merge(&task);
    let never = |_: &Task| -> Seats { panic!("a look at an open task") };
    let prs = |_: &[(String, u32)]| -> Prs { panic!("a look at an open task") };
    assert!(look_with(&ledger, &task, &prs, &never).unwrap().is_none());
    assert!(current(&ledger, &task).closed.is_none());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_folder_without_a_record_keeps_the_mark() {
    keeps(|ledger, _| std::fs::remove_file(ledger.file.with_file_name("worktrees.json")).unwrap());
}

#[test]
fn a_recorded_branch_with_open_work_keeps_the_mark() {
    let (home, ledger, task) = lane();
    record(&home, &task, "lane");
    git(&task.worktrees[0], &["switch", "-q", "--detach", "main"]);
    ledger.close(&task.id, "done", 3).unwrap();
    assert!(look(&ledger, &task).unwrap().is_none());
    assert!(close::pending_done(&current(&ledger, &task)));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_recorded_branch_that_is_gone_keeps_the_mark() {
    keeps(|_, t| {
        git(&t.worktrees[0], &["switch", "-q", "--detach"]);
        git(&t.place, &["branch", "-qD", "lane"]);
    });
}

#[test]
fn a_squash_merge_settles() {
    let (home, ledger, task) = lane();
    squash(&task.place);
    record(&home, &task, "lane");
    ledger.close(&task.id, "done", 3).unwrap();
    assert!(look(&ledger, &task).unwrap().is_some());
    assert_waiter_state(current(&ledger, &task), false);
    std::fs::remove_dir_all(home).unwrap();
}

/// Two clean and merged folders; `during` changes something that the ledger does not see.
fn keeps_after_a_change(during: fn(&Task)) {
    let (home, ledger, task) = lane();
    merge(&task);
    let second = home.join("second");
    let path = second.to_str().unwrap();
    git(&task.place, &["worktree", "add", "-q", "--detach", path]);
    let task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.worktrees.push(second.clone());
            Ok(true)
        })
        .unwrap();
    record(&home, &task, "lane");
    ledger.close(&task.id, "done", 3).unwrap();
    assert!(
        look_while(&ledger, &task, || during(&task))
            .unwrap()
            .is_none()
    );
    assert!(close::pending_done(&current(&ledger, &task)));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_file_saved_during_the_look_keeps_the_mark() {
    keeps_after_a_change(|t| std::fs::write(t.worktrees[0].join("draft"), "x").unwrap());
}

#[test]
fn a_commit_during_the_look_keeps_the_mark() {
    keeps_after_a_change(|t| commit_file(&t.worktrees[0], "third"));
}

#[test]
fn a_folder_renamed_during_the_look_keeps_the_mark() {
    keeps_after_a_change(|t| {
        std::fs::rename(&t.worktrees[0], t.worktrees[0].with_extension("old")).unwrap();
    });
}

#[test]
fn a_project_that_goes_back_during_the_look_keeps_the_mark() {
    keeps_after_a_change(|t| git(&t.place, &["switch", "-q", "--detach", "main~1"]));
}

#[test]
fn a_session_without_a_seat_in_the_folder_keeps_the_mark() {
    let (home, ledger, task) = lane();
    merge(&task);
    record(&home, &task, "lane");
    let registry = registry(&home);
    let start = serde_json::from_value(serde_json::json!({
        "kind": "shell", "project": task.worktrees[0], "worktree": false, "label": "Other",
        "args": ["/bin/cat"], "resume": null
    }))
    .unwrap();
    let mut launch = registry.lock().unwrap().launch(start).prepare().unwrap();
    let other = registry.lock().unwrap().start(&launch).unwrap().id;
    launch.committed = true;
    asks(&registry, &home, done(&task, true));
    // The look needs far less than two seconds here.
    for _ in 0..100 {
        assert!(close::pending_done(&current(&ledger, &task)));
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    registry.lock().unwrap().close(&other, true, false).unwrap();
    asks(&registry, &home, done(&task, true));
    assert_waiter_state(settles(&ledger, &task), false);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_task_opened_again_releases_no_waiter() {
    let (home, ledger, task) = lane();
    let (waiter, _) = ledger
        .make(&task.place, Some("lead"), "next", &[], false, 2)
        .unwrap();
    let after = std::slice::from_ref(&task.id);
    ledger.set_after(&waiter.id, after, "lead", 3).unwrap();
    let close = |how: Option<&str>| {
        let closed = how.map(|how| serde_json::json!({"at": 4, "how": how}));
        let closed = serde_json::from_value(closed.into()).unwrap();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.closed = closed;
                Ok(true)
            })
            .unwrap();
        crate::ledger::after::releases(&ledger.list().unwrap())
    };
    let notice = &close(Some("done"))[0];
    assert!(close(None).is_empty());
    let told = |r: &crate::ledger::after::Release| ledger.mark_released(&r.blocker, &r.waiters);
    assert!(told(notice).unwrap().is_empty());
    let again = &close(Some("done"))[0];
    assert_eq!(told(again).unwrap(), [waiter.id]);
    std::fs::remove_dir_all(home).unwrap();
}
