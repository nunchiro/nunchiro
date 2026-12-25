//! Results by kind, size and model: what counts as good, what counts once, and what the file never holds.
use super::results::{FILE, FILE_MAX, MODELS, Ran, Row, WorkResults, load};
use super::*;
use crate::team::Level;
use nunchiro_vocab::Harness;
use std::os::unix::fs::PermissionsExt;

struct World {
    root: PathBuf,
    home: PathBuf,
    place: PathBuf,
    ledger: Ledger,
}

fn claude(model: &str) -> Ran {
    Ran::new(&Harness("claude".into()), Some(model), None)
}

impl World {
    fn new(name: &str) -> Self {
        let root = super::item_ops_tests::scratch(name);
        // Side by side: the judge may read no project inside the home of the core.
        let (home, place) = (root.join("core"), root.join("proj"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&place).unwrap();
        Self {
            ledger: Ledger::open(&home),
            root,
            home,
            place,
        }
    }

    /// A task of the kind `code` with the writing seat `w1`.
    fn task(&self, title: &str) -> String {
        let id = self.unseated(title, "code");
        self.seat(&id, "w1");
        id
    }

    fn unseated(&self, title: &str, kind: &str) -> String {
        let made = self.ledger.make(&self.place, None, title, &[], false, 1);
        let id = made.unwrap().0.id;
        let kind = work::Work {
            row: kind.into(),
            by_owner: false,
        };
        self.edit(&id, |t| t.work = Some(kind));
        id
    }

    fn reader(&self, id: &str, session: &str) {
        let seated = (self.ledger).seat_as(id, session, "Reader", None, 3, &|_| true, true, None);
        seated.unwrap();
    }

    fn settle(&self, id: &str, session: &str) {
        self.edit(id, |t| {
            t.set_signal(Signal::new(session, SignalOutcome::Done, None, "", 3));
        });
    }

    fn edit(&self, id: &str, f: impl FnOnce(&mut Task)) {
        let edited = self.ledger.change_task_with_wakes(id, |t, _| {
            f(t);
            Ok(true)
        });
        edited.unwrap();
    }

    fn seat(&self, id: &str, session: &str) {
        let seated = (self.ledger).seat_on(id, session, "Builder", None, 2, &|_| false);
        seated.unwrap();
    }

    fn turn(&self, session: &str, model: &str, minutes: u64) {
        let (ran, size) = (claude(model), Some(Level::Light));
        let told = (self.ledger).turn_ended(session, &ran, size, minutes * 60_000);
        told.unwrap();
    }

    fn close(&self, id: &str, how: &str) {
        self.ledger.close(id, how, 9).unwrap();
    }

    fn rows(&self) -> Vec<Row> {
        load(&self.home).unwrap().expect("damaged").rows
    }

    fn row(&self) -> Row {
        let mut rows = self.rows();
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows.remove(0)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn result_counts_once_after_restart_and_reopen() {
    let w = World::new("results-once");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 3);
    w.close(&id, "done");
    let row = w.row();
    assert_eq!(
        (&*row.kind, &*row.size, &*row.model),
        ("code", "light", "haiku")
    );
    assert_eq!((row.good, row.dropped, row.first_ms), (1, 0, 9));
    assert_eq!(row.worked, [0, 1, 0, 0, 0, 0, 0, 0]);
    let again = Ledger::open(&w.home);
    let reopened = again.change_task_with_wakes(&id, |t, _| {
        t.closed = None;
        Ok(true)
    });
    reopened.unwrap();
    again.close(&id, "merged", 12).unwrap();
    assert_eq!(w.row(), row);
}

#[test]
fn account_move_is_not_a_bad_result() {
    let w = World::new("results-account");
    let id = w.task("Fix the lexer");
    w.turn("w1", "sonnet", 1);
    w.seat(&id, "w2");
    w.edit(&id, |t| t.seats[1].follows = Some("w1".into()));
    w.turn("w2", "sonnet", 1);
    w.close(&id, "merged");
    let row = w.row();
    assert_eq!((row.good, row.stronger.len()), (1, 0));
}

#[test]
fn dropped_is_neither_good_nor_bad() {
    let w = World::new("results-dropped");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    w.seat(&id, "w2");
    w.turn("w2", "opus", 1);
    w.close(&id, "dropped");
    let row = w.row();
    assert_eq!((row.good, row.stronger.len(), row.dropped), (0, 0, 1));
    assert_eq!(row.worked, [0; 8], "only good work has a time");
}

#[test]
fn settle_signal_changes_no_result() {
    let w = World::new("results-signal");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    w.edit(&id, |t| {
        t.set_signal(Signal {
            by: "w1".into(),
            outcome: SignalOutcome::Failed,
            revision: None,
            note: "gave up".into(),
            at: 3,
            request_id: None,
        });
    });
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((row.good, row.failed_test), (1, 0));
}

#[test]
fn task_removed_as_oldest_was_counted() {
    let w = World::new("results-oldest");
    let id = w.task("Fix the lexer");
    let closed = |at| {
        Some(Closed {
            at,
            how: "done".into(),
            open_work: false,
        })
    };
    // One write closes the task and brings 200 newer closed ones, so the task goes in the same write.
    let written = w.ledger.change_with_wakes(
        |tasks, _| {
            tasks[0].closed = closed(9);
            for n in 0..200 {
                let mut newer = tasks[0].clone();
                newer.id = format!("n{n}");
                newer.seats.clear();
                newer.closed = closed(10);
                tasks.push(newer);
            }
            Ok(true)
        },
        |tasks, _| tasks.iter().any(|t| t.id == id),
    );
    assert!(!written.unwrap(), "the task is still in the ledger");
    let row = w.row();
    assert_eq!((row.good, &*row.model), (1, "other"));
}

#[test]
fn finisher_is_named_and_not_the_planned_model() {
    let w = World::new("results-finisher");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    w.seat(&id, "w2");
    w.turn("w2", "sonnet", 1);
    // A third seat that ended no turn finished nothing.
    w.seat(&id, "w3");
    w.close(&id, "merged");
    let row = w.row();
    assert_eq!((&*row.model, row.good), ("haiku", 0));
    assert_eq!(row.stronger, [("sonnet".to_string(), 1)].into());
}

#[test]
fn weaker_finisher_is_a_good_result_of_the_first_model() {
    let w = World::new("results-weaker");
    let id = w.task("Fix the lexer");
    w.turn("w1", "opus", 1);
    w.seat(&id, "w2");
    w.turn("w2", "haiku", 1);
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, row.good), ("opus", 1));
}

#[test]
fn size_is_the_one_of_the_first_turn() {
    let w = World::new("results-first-size");
    let id = w.task("Fix the lexer");
    let told = |seat: &str, model: &str, size| w.ledger.turn_ended(seat, &claude(model), size, 1);
    told("w1", "haiku", None).unwrap();
    w.seat(&id, "w2");
    told("w2", "opus", Some(Level::Deep)).unwrap();
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, &*row.size), ("haiku", "light"));
}

#[test]
fn full_counters_stay_full() {
    const FULL: u32 = u32::MAX;
    let w = World::new("results-full");
    let stored = serde_json::json!({"version": 1, "kind_corrected": {"code": FULL}, "rows": [{
        "kind": "code", "size": "light", "model": "haiku", "good": FULL, "dropped": FULL,
        "failed_test": FULL, "fix_rounds": FULL, "stronger": {"opus": FULL}, "worked": vec![FULL; 8],
    }]});
    std::fs::write(w.home.join(FILE), stored.to_string()).unwrap();
    for how in ["good", "stronger", "dropped"] {
        let id = w.unseated(how, "code");
        w.seat(&id, how);
        w.edit(&id, |t| {
            t.fixes = 1;
            t.result.get_or_insert_default().failed_tests = FULL;
        });
        w.ledger
            .judged(&id, "tests", "the judge `tests` failed (exit 1)");
        w.turn(how, "haiku", 1);
        if how == "stronger" {
            w.turn(how, "opus", 1);
        }
        w.close(&id, if how == "dropped" { how } else { "done" });
    }
    super::results::corrected(&w.home, "code");
    let row = w.row();
    assert_eq!([row.good, row.dropped, row.stronger["opus"]], [FULL; 3]);
    assert_eq!([row.failed_test, row.fix_rounds, row.worked[0]], [FULL; 3]);
    let all = load(&w.home).unwrap().unwrap();
    assert_eq!(all.kind_corrected["code"], FULL);
}

#[test]
fn turn_of_a_reading_seat_is_no_work_on_the_task() {
    let w = World::new("results-reader");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    let read = (w.ledger).seat_as(&id, "r1", "Reviewer", None, 3, &|_| true, true, None);
    read.unwrap();
    w.turn("r1", "opus", 50);
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, row.good, row.worked[0]), ("haiku", 1, 1));
}

#[test]
fn reader_counts_when_no_seat_writes() {
    for kind in ["review", "security_review", "research", "read"] {
        let w = World::new(&format!("results-only-reader-{kind}"));
        let id = w.unseated("Look at the lexer", kind);
        w.reader(&id, "r1");
        w.turn("r1", "sonnet", 3);
        w.close(&id, "done");
        let row = w.row();
        assert_eq!((&*row.kind, &*row.model, row.good), (kind, "sonnet", 1));
        assert_eq!(row.worked, [0, 1, 0, 0, 0, 0, 0, 0]);
    }
    let w = World::new("results-code-reader");
    let id = w.unseated("Fix the lexer", "code");
    w.reader(&id, "r1");
    w.turn("r1", "sonnet", 3);
    w.close(&id, "done");
    assert!(w.rows().is_empty(), "nobody built it: {:?}", w.rows());
}

#[test]
fn of_two_readers_the_one_that_settled_counts() {
    let w = World::new("results-two-readers");
    let id = w.unseated("Compare the lexers", "research");
    w.reader(&id, "r1");
    w.reader(&id, "r2");
    w.turn("r1", "haiku", 1);
    w.turn("r2", "opus", 50);
    w.settle(&id, "r1");
    w.turn("r1", "haiku", 3);
    w.turn("r2", "opus", 50);
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, row.good, row.worked[1]), ("haiku", 1, 1));
    assert_eq!(row.stronger.len(), 0);
}

#[test]
fn settled_reader_counts_before_its_turn_ends() {
    let w = World::new("results-settled-first");
    let id = w.unseated("Compare the lexers", "research");
    w.reader(&id, "r1");
    w.reader(&id, "r2");
    w.turn("r2", "opus", 50);
    w.settle(&id, "r1");
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, row.good), ("other", 1));
    assert_eq!(row.worked, [0; 8], "the time of the other seat");
}

#[test]
fn unsettled_task_counts_the_reader_that_ended_last() {
    let w = World::new("results-last-reader");
    let id = w.unseated("Compare the lexers", "research");
    w.reader(&id, "r1");
    w.turn("r1", "haiku", 50);
    w.reader(&id, "r2");
    w.turn("r2", "sonnet", 1);
    // The Lead is no seat: its word names nobody.
    w.settle(&id, "lead");
    // Another run of the same worker, on a stronger model.
    w.reader(&id, "r3");
    w.edit(&id, |t| t.seats[2].follows = Some("r2".into()));
    w.turn("r3", "opus", 1);
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, row.good), ("sonnet", 0));
    assert_eq!(row.stronger, [("opus".to_string(), 1)].into());
}

#[test]
fn writer_that_comes_later_takes_the_count() {
    let w = World::new("results-late-writer");
    let id = w.unseated("Read the lexer", "read");
    w.reader(&id, "r1");
    w.turn("r1", "opus", 50);
    w.settle(&id, "r1");
    w.seat(&id, "w1");
    w.turn("w1", "haiku", 1);
    w.turn("r1", "opus", 50);
    w.close(&id, "done");
    let row = w.row();
    assert_eq!((&*row.model, row.good, row.worked[0]), ("haiku", 1, 1));
}

/// Open snapshots compare `seq`: a turn that ends must not refuse a review or a hand-off that is on its way.
#[test]
fn ended_turn_leaves_the_task_as_it_was() {
    let w = World::new("results-seq");
    let id = w.task("Fix the lexer");
    let seen = |t: Task| (t.seq, t.updated);
    let before = seen(w.ledger.list().unwrap().remove(0));
    w.turn("w1", "haiku", 1);
    let task = w.ledger.list().unwrap().remove(0);
    assert_eq!(task.id, id);
    assert!(task.result.is_some());
    assert_eq!(seen(task), before);
}

#[test]
fn free_model_name_is_stored_as_other() {
    let codex = Harness("codex".into());
    let word = |model| Ran::new(&codex, model, Some("high")).model;
    assert_eq!(word(Some("customer-x/private")), "other");
    assert_eq!(word(None), "other");
    assert_eq!(word(Some("gpt-6.1-sol")), "sol");
    assert_eq!(claude("claude-opus-4-5[1m]").model, "opus");
    assert_eq!(claude("fable").level, Some(Level::Deep));
}

#[test]
fn results_hold_no_text_and_no_path() {
    let w = World::new("results-text");
    let id = w.task("Secret plan");
    w.edit(&id, |t| t.work.as_mut().unwrap().row = "newer-word".into());
    w.turn("w1", "customer-x", 1);
    w.close(&id, "done");
    let file = w.home.join(FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    let place = w.place.to_str().unwrap();
    for word in [
        "Secret",
        "customer-x",
        "newer-word",
        "w1",
        "Builder",
        place,
        &*id,
    ] {
        assert!(!text.contains(word), "{word}: {text}");
    }
    assert_eq!(&*w.row().kind, "other");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn results_file_stays_under_its_limit() {
    let most = u32::MAX;
    let mut all = WorkResults::default();
    let words = || MODELS.into_iter().chain(["other"]);
    for (kind, _) in work::KINDS {
        for size in Level::ALL {
            for model in words() {
                all.rows.push(Row {
                    kind: kind.into(),
                    size: size.word().into(),
                    model: model.into(),
                    good: most,
                    stronger: words().map(|m| (m.to_string(), most)).collect(),
                    dropped: most,
                    failed_test: most,
                    fix_rounds: most,
                    worked: [most; 8],
                    first_ms: u64::MAX,
                    last_ms: u64::MAX,
                });
            }
        }
        all.kind_corrected.insert(kind.into(), most);
    }
    assert!((serde_json::to_vec(&all).unwrap().len() as u64) < FILE_MAX);
}

#[test]
fn results_of_a_newer_app_are_not_overwritten() {
    let w = World::new("results-newer-file");
    let file = w.home.join(FILE);
    let newer = r#"{"version":2,"rows":[],"later":{"good":41}}"#;
    std::fs::write(&file, newer).unwrap();
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    w.close(&id, "done");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
    let task = w.ledger.list().unwrap().remove(0);
    assert!(task.closed.is_some(), "the task goes on");
}

#[test]
fn results_that_cannot_be_read_now_are_kept() {
    let w = World::new("results-unreadable-file");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    w.close(&id, "done");
    let file = w.home.join(FILE);
    let mode = |mode| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode));
    mode(0o000).unwrap();
    let id = w.unseated("Fix the parser", "code");
    w.seat(&id, "w2");
    w.turn("w2", "opus", 1);
    w.close(&id, "done");
    mode(0o600).unwrap();
    assert_eq!(&*w.row().model, "haiku", "only this count is skipped");
}

#[test]
fn damaged_results_are_moved_aside() {
    for damaged in [
        "{\"version\":1,\"rows\":[{",
        "{\"version\":1,\"rows\":4}",
        "[]",
    ] {
        let w = World::new("results-damaged-file");
        std::fs::write(w.home.join(FILE), damaged).unwrap();
        for seat in ["w1", "w2"] {
            let id = w.unseated(seat, "code");
            w.seat(&id, seat);
            w.turn(seat, "haiku", 1);
            w.close(&id, "done");
        }
        assert_eq!(w.row().good, 2);
        let files = std::fs::read_dir(&w.home).unwrap();
        let aside: Vec<_> = files
            .map(|f| f.unwrap().path())
            .filter(|p| p.to_string_lossy().contains("work-results.json.bad-"))
            .collect();
        assert_eq!(aside.len(), 1, "{damaged}: {aside:?}");
        assert_eq!(std::fs::read_to_string(&aside[0]).unwrap(), damaged);
    }
}

#[test]
fn model_guide_counts_do_not_change() {
    let w = World::new("results-guide");
    let id = w.task("Fix the lexer");
    w.turn("w1", "haiku", 1);
    w.close(&id, "done");
    assert_eq!(w.row().good, 1);
    let guide = crate::model_intel::stats::load_stats(&w.home);
    assert!(guide.cohorts.is_empty(), "{guide:?}");
}

/// Runs the judge for real: the count reads the words that the judge ends with.
#[test]
fn only_tests_that_ran_and_failed_are_counted() {
    let w = World::new("results-judge");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&w.place)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "work"]);
    let head = git(&["rev-parse", "HEAD"]);
    let id = w.task("Fix the lexer");
    w.edit(&id, |t| t.worktrees = vec![w.place.clone()]);
    let task = w.ledger.list().unwrap().remove(0);
    let judge = |command: &str, commit: &str| ops::judge_task(&w.home, &task, command, commit);
    judge("true", &head).unwrap();
    judge("no-such-tool-here", &head).unwrap_err();
    judge("false", "0000000").unwrap_err();
    judge("false", &head).unwrap_err();
    w.close(&id, "dropped");
    assert_eq!(w.row().failed_test, 1);
}
