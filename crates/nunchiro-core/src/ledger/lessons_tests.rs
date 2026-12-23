//! `lessons-waiting.json`: what adds an entry, what takes one away, and what never does. An older core is played by
//! writing `Task.learned`, as it did; a restart by `Sessions::open`; a crash by putting one file back.
use super::lessons::*;
use super::redact::REDACTED;
use super::*;
use crate::notes::{Notes, Scope};
use crate::sessions::Sessions;

const PLACE: &str = "/proj";

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-lessons-{name}-{}",
        store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn task(home: &Path, title: &str) -> String {
    let made = Ledger::open(home).make(Path::new(PLACE), Some("lead"), title, &[], false, 1);
    made.unwrap().0.id
}

fn said(text: &str, at: u64) -> Lesson {
    Lesson {
        text: text.into(),
        name: "Builder · tax".into(),
        role: "builder".into(),
        cites: None,
        at,
    }
}

fn entry(task: &str, text: &str, at: u64) -> Entry {
    Entry {
        id: String::new(),
        project: PLACE.into(),
        task: task.into(),
        lesson: said(text, at),
        family: Some("claude".into()),
        evidence: None,
        outside: Outside::None,
        more: Default::default(),
    }
}

/// What an older core's `task learn` left: the newest two lessons, on the task.
fn older_core_learns(home: &Path, id: &str, text: &str) {
    Ledger::open(home)
        .change(|s| {
            let t = s.tasks.iter_mut().find(|t| t.id == id).unwrap();
            t.learned.push(said(text, 5));
            if t.learned.len() > 2 {
                t.learned.remove(0);
            }
            Ok(((), true))
        })
        .unwrap();
}

fn file(home: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(home.join(FILE)).unwrap()).unwrap()
}

fn waiting(home: &Path) -> Vec<String> {
    let file = file(home);
    let entries = file["entries"].as_array().unwrap().iter();
    entries
        .map(|e| e["text"].as_str().unwrap().to_string())
        .collect()
}

fn the_task(home: &Path, id: &str) -> Task {
    let all = Ledger::open(home).list().unwrap();
    all.into_iter().find(|t| t.id == id).unwrap()
}

/// The user's yes on the merge card, as `notes::serve` writes it.
fn note(home: &Path, id: &str, text: &str) {
    let source = format!("Builder · tax, task {id}: Tax");
    Notes::open(home)
        .keep(text, Scope::Me, &source, None, 9)
        .unwrap();
}

#[test]
fn a_third_lesson_stays_and_the_card_shows_the_newest_two() {
    let home = home("third");
    let id = task(&home, "Tax");
    for (at, text) in ["one", "two", "three", "two"].into_iter().enumerate() {
        add(&home, entry(&id, text, at as u64)).unwrap();
    }
    assert_eq!(waiting(&home), ["one", "two", "three"], "each text once");
    let card: Vec<String> = for_card(&home, &id).into_iter().map(|l| l.text).collect();
    assert_eq!(card, ["two", "three"]);
    assert!(the_task(&home, &id).learned.is_empty());
    assert!(add(&home, entry("t99", "x", 1)).is_err(), "no such task");
}

#[test]
fn a_merged_or_closed_task_keeps_its_entries_and_a_dropped_one_takes_them() {
    let home = home("closed");
    let ledger = Ledger::open(&home);
    let ids: Vec<String> = ["merged", "done", "removed", "dropped"]
        .into_iter()
        .map(|how| {
            let id = task(&home, how);
            add(&home, entry(&id, how, 2)).unwrap();
            id
        })
        .collect();
    for id in &ids {
        let how = the_task(&home, id).title;
        ledger.close(id, &how, 3).unwrap();
    }
    assert_eq!(waiting(&home), ["merged", "done", "removed"]);
    assert!(
        add(&home, entry(&ids[0], "late", 4)).is_err(),
        "a closed task"
    );

    // An unused automatic task leaves no row when it is dropped: its entries go all the same.
    let auto = ledger
        .make(Path::new(PLACE), None, "auto", &[], true, 1)
        .unwrap()
        .0;
    add(&home, entry(&auto.id, "auto", 5)).unwrap();
    ledger.close(&auto.id, "dropped", 6).unwrap();
    assert!(ledger.list().unwrap().iter().all(|t| t.id != auto.id));
    assert_eq!(waiting(&home), ["merged", "done", "removed"]);
}

#[test]
fn a_task_merged_and_cut_from_the_ledger_in_one_change_keeps_its_entries() {
    let home = home("cut");
    let ledger = Ledger::open(&home);
    let old = task(&home, "old");
    add(&home, entry(&old, "still true", 2)).unwrap();
    ledger
        .change(|s| {
            let like = s.tasks[0].clone();
            for n in 0..CLOSED_KEPT {
                let mut t = like.clone();
                t.id = format!("x{n}");
                t.closed = Some(Closed {
                    at: 2,
                    how: "merged".into(),
                    open_work: false,
                });
                s.tasks.push(t);
            }
            Ok(((), true))
        })
        .unwrap();
    ledger.close(&old, "merged", 3).unwrap();
    assert!(ledger.list().unwrap().iter().all(|t| t.id != old), "cut");
    take_over(&home).unwrap();
    assert_eq!(waiting(&home), ["still true"]);
}

#[test]
fn old_lessons_are_taken_over_once_and_the_ledger_is_not_changed() {
    let home = home("take");
    let ledger = Ledger::open(&home);
    let (open, merged, dropped) = (task(&home, "a"), task(&home, "b"), task(&home, "c"));
    for id in [&open, &merged, &dropped] {
        older_core_learns(&home, id, "same words");
    }
    older_core_learns(&home, &open, "second");
    ledger.close(&merged, "merged", 6).unwrap();
    ledger.close(&dropped, "dropped", 6).unwrap();
    let before = std::fs::read(home.join("ledger.json")).unwrap();

    Sessions::open(&home).unwrap();
    assert_eq!(waiting(&home), ["same words", "second", "same words"]);
    let first = &file(&home)["entries"][0];
    assert_eq!(first["outside"], "not_known");
    assert!(first["family"].is_null(), "{first}");
    let marks = file(&home)["taken"].as_array().unwrap().len();
    assert_eq!(marks, 4, "each has its mark in the write that added it");

    // Kept on the card with other words, so no note tells it: the mark does.
    kept(&home, &the_task(&home, &open), "same words");
    note(&home, &open, "the owner's own words");
    Sessions::open(&home).unwrap();
    take_over(&home).unwrap();
    assert_eq!(waiting(&home), ["second", "same words"]);
    assert_eq!(
        std::fs::read(home.join("ledger.json")).unwrap(),
        before,
        "an older core still reads its lessons"
    );
}

#[test]
fn a_way_back_to_an_older_core_brings_only_what_is_new() {
    let home = home("back");
    let ledger = Ledger::open(&home);
    let (a, b) = (task(&home, "a"), task(&home, "b"));
    older_core_learns(&home, &a, "kept");
    older_core_learns(&home, &b, "dropped");
    take_over(&home).unwrap();
    kept(&home, &the_task(&home, &a), "kept");
    add(&home, entry(&b, "new core", 6)).unwrap();

    // The older core runs again: it adds one, keeps one on its card, and drops a task, all without this file.
    older_core_learns(&home, &a, "from the older core");
    older_core_learns(&home, &a, "kept by the older core");
    note(&home, &a, "kept by the older core");
    let now = std::fs::read(home.join(FILE)).unwrap();
    ledger.close(&b, "dropped", 7).unwrap();
    std::fs::write(home.join(FILE), now).unwrap();

    Sessions::open(&home).unwrap();
    assert_eq!(waiting(&home), ["from the older core"]);
    // A drop that is taken back does not bring its lessons back either.
    ledger
        .change(|s| {
            s.tasks.iter_mut().for_each(|t| t.closed = None);
            Ok(((), true))
        })
        .unwrap();
    take_over(&home).unwrap();
    assert_eq!(waiting(&home), ["from the older core"]);
}

#[test]
fn a_crash_between_the_two_writes_is_finished_at_the_next_start() {
    let home = home("crash");
    let (a, b) = (task(&home, "a"), task(&home, "b"));
    add(&home, entry(&a, "kept", 2)).unwrap();
    add(&home, entry(&b, "dropped", 2)).unwrap();
    let list = std::fs::read(home.join(FILE)).unwrap();
    // The note and the drop are on disk; the list is as it was before them.
    note(&home, &a, "kept");
    Ledger::open(&home).close(&b, "dropped", 3).unwrap();
    std::fs::write(home.join(FILE), &list).unwrap();
    assert_eq!(waiting(&home).len(), 2);
    Sessions::open(&home).unwrap();
    assert!(waiting(&home).is_empty(), "{:?}", waiting(&home));
    // Said again after it was kept: it is a note already, and does not wait twice.
    add(&home, entry(&a, "kept", 4)).unwrap();
    assert!(waiting(&home).is_empty());
}

#[test]
fn a_full_list_refuses_and_removes_nothing() {
    // By count, from an older core's lessons too: what does not fit waits on its task.
    let by_count = home("count");
    let id = task(&by_count, "a");
    for n in 0..199 {
        add(&by_count, entry(&id, &format!("lesson {n}"), n)).unwrap();
    }
    older_core_learns(&by_count, &id, "old one");
    older_core_learns(&by_count, &id, "old two");
    let refused = add(&by_count, entry(&id, "one more", 200)).unwrap_err();
    assert!(refused.contains("is full"), "{refused}");
    let all = waiting(&by_count);
    assert_eq!((all.len(), all[0].as_str()), (200, "lesson 0"));
    assert_eq!(all[199], "old one");
    kept(&by_count, &the_task(&by_count, &id), "lesson 0");
    take_over(&by_count).unwrap();
    assert_eq!(
        waiting(&by_count)[199],
        "old two",
        "taken when there is room"
    );

    // By size.
    let by_size = home("size");
    let id = task(&by_size, "a");
    add(&by_size, entry(&id, "small", 1)).unwrap();
    let mut big = file(&by_size);
    big["entries"][0]["evidence"] = "x".repeat((1 << 20) - 700).into();
    let big = serde_json::to_vec_pretty(&big).unwrap();
    std::fs::write(by_size.join(FILE), &big).unwrap();
    let refused = add(&by_size, entry(&id, &"y".repeat(300), 2)).unwrap_err();
    assert!(refused.contains("is full"), "{refused}");
    assert_eq!(std::fs::read(by_size.join(FILE)).unwrap(), big);
}

#[test]
fn a_damaged_or_newer_file_is_left_alone_and_only_learn_says_so() {
    let newer = r#"{"version":2,"lessons":{"t1":["x"]}}"#;
    for bytes in ["{ not json", newer, r#"{"version":1,"entries":7}"#] {
        let home = home("damaged");
        let ledger = Ledger::open(&home);
        let (a, b) = (task(&home, "a"), task(&home, "b"));
        older_core_learns(&home, &a, "old");
        std::fs::write(home.join(FILE), bytes).unwrap();
        let refused = add(&home, entry(&a, "new", 2)).unwrap_err();
        assert!(refused.contains("left as it is"), "{refused}");
        assert!(list(&home, None).unwrap_err().contains(FILE));
        let sessions = std::sync::Mutex::new(Sessions::open(&home).unwrap());
        assert!(for_card(&home, &a).is_empty());
        kept(&home, &the_task(&home, &a), "old");
        let shown = views(&sessions, &home, ledger.list().unwrap()).unwrap();
        assert!(shown.iter().all(|v| v.task.learned.is_empty()));
        ledger.close(&a, "merged", 3).unwrap();
        ledger.close(&b, "dropped", 3).unwrap();
        assert!(ledger.list().unwrap().iter().all(|t| t.closed.is_some()));
        assert_eq!(std::fs::read_to_string(home.join(FILE)).unwrap(), bytes);
    }
}

#[test]
fn two_seats_at_the_same_moment_both_get_in() {
    let home = home("race");
    let id = task(&home, "a");
    std::thread::scope(|s| {
        for seat in 0..2 {
            let (home, id) = (&home, &id);
            s.spawn(move || {
                for n in 0..20 {
                    add(home, entry(id, &format!("seat {seat} lesson {n}"), n)).unwrap();
                }
            });
        }
    });
    assert_eq!(waiting(&home).len(), 40);
    let ids: std::collections::BTreeSet<String> = file(&home)["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].to_string())
        .collect();
    assert_eq!(ids.len(), 40, "each has its own id");
}

#[test]
fn text_and_evidence_are_cleaned_and_cut() {
    let home = home("clean");
    let id = task(&home, "a");
    let secret = format!("{}{}", "sk-ant-", "api03-SecretValue1234567890");
    let mut e = entry(&id, &format!("Never log {secret} here"), 2);
    e.evidence = Some(format!("seen {secret}\n{}", "x".repeat(400)));
    e.lesson.cites = Some("../../etc/passwd".into());
    add(&home, e).unwrap();
    let raw = std::fs::read_to_string(home.join(FILE)).unwrap();
    assert!(!raw.contains(&secret), "{raw}");
    let stored = &file(&home)["entries"][0];
    assert_eq!(stored["text"], format!("Never log {REDACTED} here"));
    let evidence = stored["evidence"].as_str().unwrap();
    assert!(evidence.starts_with(&format!("seen {REDACTED} xxx")));
    assert_eq!(evidence.chars().count(), 300);
    assert!(stored["cites"].is_null(), "no path out of the project");
}

#[test]
fn an_outside_mark_this_build_does_not_know_reads_as_not_known() {
    for (word, want) in [
        ("\"web\"", Outside::Web),
        ("\"none\"", Outside::None),
        ("\"fax\"", Outside::NotKnown),
    ] {
        assert_eq!(serde_json::from_str::<Outside>(word).unwrap(), want);
    }
    let mut bare = serde_json::to_value(entry("t1", "x", 1)).unwrap();
    bare.as_object_mut().unwrap().remove("outside");
    let bare: Entry = serde_json::from_value(bare).unwrap();
    assert_eq!(bare.outside, Outside::NotKnown);
}

#[test]
fn fields_of_a_later_build_stay_when_this_one_writes_the_file() {
    let home = home("later");
    let (a, b) = (task(&home, "a"), task(&home, "b"));
    add(&home, entry(&a, "stays", 2)).unwrap();
    add(&home, entry(&b, "goes", 2)).unwrap();
    let mut later = file(&home);
    later["entries"][0]["shown"] = serde_json::json!({"at": 7, "on": ["card"]});
    later["answers"] = serde_json::json!({"abc": {"yes": true, "undo": null}});
    std::fs::write(home.join(FILE), later.to_string()).unwrap();

    // Every kind of write: a new entry, a keep, a drop, a take-over and a moved project.
    add(&home, entry(&a, "new", 3)).unwrap();
    kept(&home, &the_task(&home, &a), "new");
    Ledger::open(&home).close(&b, "dropped", 4).unwrap();
    older_core_learns(&home, &a, "old");
    take_over(&home).unwrap();
    locate(&home, Path::new(PLACE), Path::new("/moved")).unwrap();

    let now = file(&home);
    assert_eq!(waiting(&home), ["stays", "old"]);
    let mut want = later["entries"][0].clone();
    want["project"] = "/moved".into();
    assert_eq!(now["entries"][0], want);
    assert_eq!(now["answers"], later["answers"]);
}
