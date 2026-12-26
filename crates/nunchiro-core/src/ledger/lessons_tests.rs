//! The waiting lessons in `notes.json`: what adds one, what takes one away, and what never does. An older core is played
//! by writing `Task.learned`, as it did; a restart by `Sessions::open`; a refused write by the mode of the home folder.
use super::lessons::*;
use super::redact::REDACTED;
use super::*;
use crate::api::{Reply, Request};
use crate::notes::{Note, Notes, Scope, UNKNOWN};
use crate::queue::{OwnerAsk, view::Device};
use crate::sessions::Sessions;
use std::sync::Mutex;

mod explain_tests;
mod week_tests;

const PLACE: &str = "/proj";
const WAITS: &str = "not kept, the lesson still waits: ";
const GONE: &str = "this lesson no longer waits";

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-lessons-{name}-{}",
        store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn task_at(home: &Path, place: &Path, title: &str) -> String {
    let made = Ledger::open(home).make(place, Some("lead"), title, &[], false, 1);
    made.unwrap().0.id
}

fn task(home: &Path, title: &str) -> String {
    task_at(home, Path::new(PLACE), title)
}

fn said(text: &str, at: u64) -> Lesson {
    Lesson {
        id: None,
        text: text.into(),
        name: "Builder · tax".into(),
        role: "builder".into(),
        cites: Some("shop/tax.py".into()),
        at,
    }
}

fn entry(task: &str, text: &str, at: u64) -> Entry {
    Entry {
        id: String::new(),
        project: PathBuf::new(),
        task: task.into(),
        lesson: said(text, at),
        family: Some("claude".into()),
        evidence: None,
        explain: None,
        session: None,
        outside: Outside::None,
        shown: None,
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

fn bytes(home: &Path) -> Vec<u8> {
    std::fs::read(home.join("notes.json")).unwrap_or_default()
}

fn file(home: &Path) -> serde_json::Value {
    serde_json::from_slice(&bytes(home)).unwrap()
}

fn waiting(home: &Path) -> Vec<String> {
    let all = Notes::open(home).waiting().unwrap();
    all.into_iter().map(|e| e.lesson.text).collect()
}

fn notes(home: &Path) -> Vec<Note> {
    let all = Notes::open(home).list().unwrap();
    all.into_iter().map(|l| l.note).collect()
}

fn texts(home: &Path) -> Vec<String> {
    notes(home).into_iter().map(|n| n.text).collect()
}

fn the_task(home: &Path, id: &str) -> Task {
    let all = Ledger::open(home).list().unwrap();
    all.into_iter().find(|t| t.id == id).unwrap()
}

fn yes(home: &Path, id: &str) -> Result<Vec<Note>, String> {
    accept(home, id, None, None, Scope::Me, 9)
}

fn here(project: &str) -> Scope {
    Scope::Project {
        project: project.into(),
        area: None,
    }
}

/// How a write of a file in `home` fails: not at all, before the rename, after it (the folder cannot be read for its
/// sync), or so that the file cannot be read again either.
fn mode(home: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(home, std::fs::Permissions::from_mode(mode)).unwrap();
}
const FINE: u32 = 0o700;
const REFUSED: u32 = 0o500;
const AFTER_RENAME: u32 = 0o300;
const UNREADABLE: u32 = 0;

/// The request of the window's merge card.
fn keep(card: Option<&str>, task: &str, id: Option<&str>, lesson: Option<usize>) -> Request {
    Request::Note {
        operation: "keep".into(),
        id: id.map(Into::into),
        text: None,
        scope: Some(Scope::Me),
        task: Some(task.into()),
        card: card.map(Into::into),
        lesson,
        nos: vec![],
    }
}

/// The request, as this Mac's window sends it.
fn in_window(reg: &Mutex<Sessions>, request: Request) -> crate::api::Response {
    crate::notes::serve(reg, None, true, request)
}

/// The lessons on the card `id`, as the window gets it now.
fn on_card(reg: &Mutex<Sessions>, id: &str) -> Vec<(Option<String>, String)> {
    let snapshot = reg.lock().unwrap().snapshot(&Device::MAC).unwrap();
    let Reply::Snapshot {
        owner_decisions, ..
    } = snapshot
    else {
        panic!("a snapshot");
    };
    let card = owner_decisions.into_iter().find(|d| d.id == id).unwrap();
    let Some(OwnerAsk::Merge { learned, .. }) = card.owner else {
        panic!("a merge card");
    };
    learned.into_iter().map(|l| (l.id, l.text)).collect()
}

fn pair(id: Option<&str>, text: &str) -> (Option<String>, String) {
    (id.map(Into::into), text.into())
}

#[test]
fn each_proposal_waits_under_its_own_id_and_the_card_shows_the_newest_two() {
    let home = home("third");
    let id = task(&home, "Tax");
    let mut first = entry(&id, "one", 5);
    first.evidence = Some("the first proof".into());
    let mut ids = vec![add(&home, first).unwrap()];
    for text in ["two", "three"] {
        ids.push(add(&home, entry(&id, text, 5)).unwrap());
    }
    assert_eq!(ids, ["l1", "l2", "l3"]);
    // The same words for the same task: refused, and the agent hears why. Nothing is merged or hidden.
    let before = bytes(&home);
    let mut again = entry(&id, " one ", 6);
    again.evidence = Some("another proof".into());
    assert_eq!(add(&home, again).unwrap_err(), "this lesson already waits");
    assert_eq!(bytes(&home), before);
    // For another task they are another lesson.
    let other = task(&home, "Other");
    assert_eq!(add(&home, entry(&other, "one", 6)).unwrap(), "l4");
    let card: Vec<_> = for_card(&home, &id)
        .into_iter()
        .map(|l| (l.id.unwrap(), l.text))
        .collect();
    assert_eq!(
        card,
        [("l2".into(), "two".into()), ("l3".into(), "three".into())] as [(String, String); 2]
    );
    assert!(the_task(&home, &id).learned.is_empty());
    assert!(add(&home, entry("t99", "x", 1)).is_err(), "no such task");
}

#[test]
fn a_yes_makes_the_note_and_takes_the_entry_in_one_write() {
    let home = home("yes");
    let id = task(&home, "Tax");
    add(&home, entry(&id, "A", 2)).unwrap();
    add(&home, entry(&id, "B", 2)).unwrap();
    // The scope "project" is the project the entry has now, whatever path the card had.
    let card = Scope::Project {
        project: "/an/old/path".into(),
        area: Some("shop".into()),
    };
    let all = accept(&home, "l1", None, Some("the owner's own words"), card, 9).unwrap();
    assert_eq!(all, notes(&home), "the list as it was written");
    let note = &all[0];
    assert_eq!(note.text, "the owner's own words");
    assert_eq!(note.source, format!("Builder · tax, task {id}: Tax"));
    assert_eq!((note.cites.as_deref(), note.at), (Some("shop/tax.py"), 9));
    assert_eq!(
        note.scope,
        Scope::Project {
            project: PLACE.into(),
            area: Some("shop".into())
        }
    );
    assert_eq!(waiting(&home), ["B"]);
    // The same words in the same scope are one note; a merged task's lesson can still be kept.
    Ledger::open(&home).close(&id, "merged", 3).unwrap();
    accept(
        &home,
        "l2",
        None,
        Some("the owner's own words"),
        here("/x"),
        9,
    )
    .unwrap();
    assert_eq!(texts(&home).len(), 2, "another area is another scope");
    let other = task(&home, "Other");
    let third = add(&home, entry(&other, "C", 2)).unwrap();
    accept(
        &home,
        &third,
        None,
        Some("the owner's own words"),
        here("/x"),
        9,
    )
    .unwrap();
    assert_eq!(texts(&home).len(), 2);
    assert!(waiting(&home).is_empty());
}

#[test]
fn a_refused_note_changes_nothing_and_a_note_there_is_reused_before_the_limit() {
    let home = home("limit");
    let id = task(&home, "a");
    let mut full = serde_json::json!({"version": 1, "next": 1001, "notes": []});
    full["notes"] = (1..=1000)
        .map(|n| {
            serde_json::json!({"id": format!("n{n}"), "text": format!("note {n}"),
                "scope": {"kind": "me"}, "source": "the user", "at": n})
        })
        .collect();
    std::fs::write(home.join("notes.json"), full.to_string()).unwrap();
    let lesson = add(&home, entry(&id, "one too many", 2)).unwrap();
    let before = bytes(&home);
    let nobody = Scope::Role { role: " ".into() };
    for (text, scope, why) in [
        (None, nobody, "a role note names its role"),
        (
            Some(" "),
            Scope::Me,
            "a note needs its lesson in a line or two",
        ),
        (
            None,
            Scope::Me,
            "the list holds at most 1000 notes; remove some first",
        ),
    ] {
        let refused = accept(&home, &lesson, None, text, scope, 9).unwrap_err();
        assert_eq!(refused, format!("{WAITS}{why}"));
        assert_eq!(bytes(&home), before);
    }
    accept(&home, &lesson, None, Some("note 7"), Scope::Me, 9).unwrap();
    assert_eq!(notes(&home).len(), 1000);
    assert!(waiting(&home).is_empty());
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
    assert_eq!(yes(&home, "l4").unwrap_err(), GONE);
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
fn a_drop_whose_ledger_write_fails_after_the_rename_takes_the_entries_too() {
    let home = home("drop-late");
    let ledger = Ledger::open(&home);
    let kept = task(&home, "kept");
    add(&home, entry(&kept, "kept", 2)).unwrap();
    // One leaves the ledger, so that no later start can tell that it was dropped; the other stays there as dropped.
    let auto = ledger.make(Path::new(PLACE), None, "auto", &[], true, 1);
    for id in [auto.unwrap().0.id, task(&home, "row")] {
        add(&home, entry(&id, "dropped", 2)).unwrap();
        mode(&home, REFUSED);
        let refused = ledger.close(&id, "dropped", 3);
        mode(&home, FINE);
        assert!(refused.is_err());
        assert_eq!(
            waiting(&home),
            ["kept", "dropped"],
            "the task is still open"
        );
        mode(&home, AFTER_RENAME);
        let late = ledger.close(&id, "dropped", 3);
        mode(&home, FINE);
        assert!(late.is_err(), "the error is still told");
        let open = |t: &Task| t.id == id && t.closed.is_none();
        assert!(!ledger.list().unwrap().iter().any(open));
        assert_eq!(waiting(&home), ["kept"]);
    }
}

#[test]
fn a_task_closed_another_way_before_the_cleanup_of_its_failed_drop_keeps_its_entries() {
    let home = home("drop-overtaken");
    let ledger = Ledger::open(&home);
    for how in ["merged", "done", "removed"] {
        let id = task(&home, how);
        add(&home, entry(&id, how, 2)).unwrap();
        mode(&home, REFUSED);
        let refused = ledger.close(&id, "dropped", 3);
        mode(&home, FINE);
        assert!(refused.is_err());
        ledger.close(&id, how, 4).unwrap();
        // Called by hand: nothing here can hold the failed drop between its ledger lock and its own cleanup.
        drop_tasks(&home, std::slice::from_ref(&id));
        assert!(waiting(&home).contains(&how.to_string()), "{how}");
    }
}

#[test]
fn a_task_merged_and_cut_from_the_ledger_in_one_change_keeps_its_entries() {
    let home = home("cut");
    let ledger = Ledger::open(&home);
    let old = task(&home, "old");
    let lesson = add(&home, entry(&old, "still true", 2)).unwrap();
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
    sweep(&home).unwrap();
    assert_eq!(waiting(&home), ["still true"]);
    let note = &yes(&home, &lesson).unwrap()[0];
    assert_eq!(note.source, format!("Builder · tax, task {old}"));
}

#[test]
fn a_drop_cut_short_is_finished_at_the_next_start_or_change() {
    for restart in [true, false] {
        let home = home("crash");
        let (a, b) = (task(&home, "a"), task(&home, "b"));
        let lesson = add(&home, entry(&b, "dropped", 2)).unwrap();
        // The drop is on disk; the notes are as they were before it.
        let before = bytes(&home);
        Ledger::open(&home).close(&b, "dropped", 3).unwrap();
        std::fs::write(home.join("notes.json"), &before).unwrap();
        assert_eq!(waiting(&home), ["dropped"]);
        if restart {
            Sessions::open(&home).unwrap();
        } else {
            assert_eq!(yes(&home, &lesson).unwrap_err(), GONE);
            assert!(notes(&home).is_empty());
            add(&home, entry(&a, "new", 3)).unwrap();
        }
        assert!(!waiting(&home).contains(&"dropped".to_string()));
    }
}

#[test]
fn lessons_of_an_older_core_stay_on_their_task_and_are_kept_from_their_card() {
    let home = home("older");
    let id = task(&home, "Tax");
    let gone = task(&home, "Dropped");
    for text in ["old one", "old two"] {
        older_core_learns(&home, &id, text);
        older_core_learns(&home, &gone, "of a dropped task");
    }
    Ledger::open(&home).close(&gone, "dropped", 6).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    assert!(bytes(&home).is_empty(), "no take over");
    add(&home, entry(&id, "old one", 7)).unwrap();
    let shown = views(
        &Mutex::new(Sessions::open(&home).unwrap()),
        &home,
        vec![the_task(&home, &id)],
        true,
    );
    let learned = shown.unwrap().remove(0).task.learned;
    let ids: Vec<_> = learned.iter().map(|l| l.id.as_deref()).collect();
    assert_eq!(ids, [None, None, Some("l1")]);
    // A card is made of a view: only what stands on the task is stored with it.
    let mut task = the_task(&home, &id);
    task.learned = learned;
    let card = sessions.ask_merge("lead", &task, "abc123", None).unwrap();
    let queued = std::fs::read_to_string(home.join("queue.json")).unwrap();
    assert!(!queued.contains("\"l1\""), "{queued}");
    let reg = Mutex::new(sessions);
    let want = [
        pair(None, "old one"),
        pair(None, "old two"),
        pair(Some("l1"), "old one"),
    ];
    assert_eq!(on_card(&reg, &card), want);
    let listed = list(&home, None).unwrap();
    assert!(
        listed.contains(&format!("[task {id}, on the task] old one · old two")),
        "{listed}"
    );
    assert!(!listed.contains("of a dropped task"), "{listed}");
    assert!(
        !list(&home, Some(Path::new("/else")))
            .unwrap()
            .contains("old")
    );

    let ledger = std::fs::read(home.join("ledger.json")).unwrap();
    let told = |r| dispatch(&reg, None, r);
    for wrong in [
        keep(None, &id, None, Some(1)),
        keep(Some("replaced"), &id, None, Some(1)),
        keep(Some(&card), &gone, None, Some(1)),
        keep(Some(&card), &id, None, Some(2)), // the waiting one has an id
    ] {
        told(wrong).unwrap_err();
    }
    told(keep(Some(&card), &id, None, Some(1))).unwrap();
    assert_eq!(texts(&home), ["old two"]);
    assert_eq!(waiting(&home), ["old one"]);
    assert_eq!(on_card(&reg, &card), want, "it stays on the task");
    assert_eq!(std::fs::read(home.join("ledger.json")).unwrap(), ledger);

    // The lead asks again for other files: the first card is replaced, and an answer to it is refused.
    let second = reg
        .lock()
        .unwrap()
        .ask_merge("lead", &task, "def456", None)
        .unwrap();
    assert_ne!(second, card);
    told(keep(Some(&card), &id, None, Some(0))).unwrap_err();
    assert_eq!(texts(&home), ["old two"]);
}

#[test]
fn a_queued_card_shows_what_waits_now_and_an_old_one_answers_nothing_else() {
    let home = home("queued");
    let id = task(&home, "Tax");
    for text in ["A", "B"] {
        add(&home, entry(&id, text, 2)).unwrap();
    }
    let mut sessions = Sessions::open(&home).unwrap();
    let card = sessions
        .ask_merge("lead", &the_task(&home, &id), "abc123", None)
        .unwrap();
    let reg = Mutex::new(sessions);
    assert_eq!(
        on_card(&reg, &card),
        [pair(Some("l1"), "A"), pair(Some("l2"), "B")]
    );
    let press = || in_window(&reg, keep(Some(&card), &id, Some("l1"), None));
    // The reply of this one is lost: the user presses again. No second note, and the window hears what is true.
    press().unwrap();
    assert_eq!(press().unwrap_err(), GONE);
    // The same seat proposes the same words in the same millisecond: another lesson, which nobody answered.
    let mut again = entry(&id, "A", 2);
    again.evidence = Some("seen once more".into());
    assert_eq!(add(&home, again).unwrap(), "l4", "n3 is the note");
    let before = bytes(&home);
    assert_eq!(press().unwrap_err(), GONE);
    assert_eq!(bytes(&home), before);
    assert_eq!(texts(&home), ["A"]);
    // Opened again, after a restart too, the card has what waits at that moment.
    let now = [pair(Some("l2"), "B"), pair(Some("l4"), "A")];
    assert_eq!(on_card(&reg, &card), now);
    drop(reg);
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    assert_eq!(on_card(&reg, &card), now);
    // A file that cannot be read stops no merge: the card stands without them.
    std::fs::write(home.join("notes.json"), "{ not json").unwrap();
    assert!(on_card(&reg, &card).is_empty());
}

#[test]
fn a_write_that_fails_says_what_stands_in_the_file() {
    // Before the rename nothing changed; after it everything did.
    for (how, done) in [(REFUSED, false), (AFTER_RENAME, true)] {
        let home = home("refused");
        let (a, b) = (task(&home, "a"), task(&home, "b"));
        let lesson = add(&home, entry(&a, "A", 2)).unwrap();
        add(&home, entry(&b, "B", 2)).unwrap();
        let try_it = |change: &dyn Fn() -> Result<(), String>| {
            let before = bytes(&home);
            mode(&home, how);
            let said = change();
            mode(&home, FINE);
            assert_eq!(said.is_ok(), done, "{said:?}");
            assert_eq!(bytes(&home) != before, done);
            said.err().unwrap_or_default()
        };
        let why = try_it(&|| add(&home, entry(&a, "new", 3)).map(drop));
        assert!(!why.starts_with(UNKNOWN), "{why}");
        assert_eq!(waiting(&home).contains(&"new".to_string()), done);
        let why = try_it(&|| yes(&home, &lesson).map(drop));
        assert!(done || why.starts_with(WAITS), "{why}");
        assert_eq!(texts(&home), if done { vec!["A"] } else { vec![] });
        assert_eq!(waiting(&home).contains(&"A".to_string()), !done);
        // An open task keeps its lessons, whoever says that it was dropped: a failed move put the old ledger back.
        let open = bytes(&home);
        drop_tasks(&home, std::slice::from_ref(&b));
        assert_eq!(bytes(&home), open);
        Ledger::open(&home).close(&b, "dropped", 3).unwrap();
        std::fs::write(home.join("notes.json"), &open).unwrap();
        try_it(&|| {
            let before = bytes(&home);
            drop_tasks(&home, std::slice::from_ref(&b));
            (bytes(&home) != before).then_some(()).ok_or(String::new())
        });
        assert_eq!(waiting(&home).contains(&"B".to_string()), !done);
    }
}

#[test]
fn a_file_that_cannot_be_read_is_said_as_not_known() {
    let home = home("unknown");
    let id = task(&home, "a");
    let lesson = add(&home, entry(&id, "A", 2)).unwrap();
    // After the write: nobody can say whether it landed.
    let lost = Notes::open(&home).change(|s| {
        s.next += 1;
        mode(&home, UNREADABLE);
        Ok(())
    });
    mode(&home, FINE);
    assert!(lost.unwrap_err().starts_with(UNKNOWN));
    // Before it: the same words for each change of the user; the agent hears that its proposal is refused, and why.
    let newer = r#"{"version":2,"lessons":{"t1":["x"]}}"#;
    for damaged in [
        "{ not json",
        newer,
        r#"{"version":1,"next":1,"notes":[],"waiting":7}"#,
    ] {
        std::fs::write(home.join("notes.json"), damaged).unwrap();
        let notes = Notes::open(&home);
        for said in [
            yes(&home, &lesson).map(drop),
            notes.keep("x", Scope::Me, "the user", None, 9).map(drop),
            notes.edit("n1", Some("x"), None, 9).map(drop),
            notes.remove("n1").map(drop),
        ] {
            let said = said.unwrap_err();
            assert!(said.starts_with(UNKNOWN), "{said}");
        }
        let refused = add(&home, entry(&id, "new", 3)).unwrap_err();
        assert!(refused.starts_with("notes.json"), "{refused}");
        assert!(list(&home, None).unwrap_err().starts_with("notes.json"));
        assert_eq!(bytes(&home), damaged.as_bytes());
    }
}

#[test]
fn a_ledger_that_cannot_be_read_drops_no_lesson_and_answers_none() {
    let home = home("ledger");
    let id = task(&home, "a");
    let lesson = add(&home, entry(&id, "A", 2)).unwrap();
    std::fs::write(home.join("ledger.json"), "{ not json").unwrap();
    let refused = yes(&home, &lesson).unwrap_err();
    assert!(refused.starts_with(WAITS), "{refused}");
    sweep(&home).unwrap();
    assert_eq!(waiting(&home), ["A"]);
    let own = Notes::open(&home).keep("own", Scope::Me, "the user", None, 1);
    own.unwrap();
}

#[test]
fn a_refused_proposal_says_why_and_the_task_still_closes() {
    // By count.
    let by_count = home("count");
    let id = task(&by_count, "a");
    for n in 0..200 {
        add(&by_count, entry(&id, &format!("lesson {n}"), n)).unwrap();
    }
    // By size, with every entry as it would be stored.
    let by_size = home("size");
    let other = task(&by_size, "a");
    add(&by_size, entry(&other, "small", 1)).unwrap();
    let mut big = file(&by_size);
    big["waiting"][0]["evidence"] = "x".repeat((1 << 20) - 400).into();
    std::fs::write(by_size.join("notes.json"), big.to_string()).unwrap();
    // Unreadable.
    let damaged = home("damaged");
    let third = task(&damaged, "a");
    std::fs::write(damaged.join("notes.json"), "{ not json").unwrap();
    for (home, id, why, how) in [
        (by_count, id, "is full", "done"),
        (by_size, other, "is full", "merged"),
        (damaged, third, "notes.json: ", "dropped"),
    ] {
        let before = bytes(&home);
        let refused = add(&home, entry(&id, &"y".repeat(300), 2)).unwrap_err();
        assert!(refused.contains(why), "{refused}");
        assert_eq!(bytes(&home), before);
        Ledger::open(&home).close(&id, how, 3).unwrap();
        assert_eq!(the_task(&home, &id).closed.unwrap().how, how);
        assert_eq!(bytes(&home), before);
    }
}

#[test]
fn the_backup_is_made_before_the_first_waiting_lesson_and_never_replaced() {
    let home = home("backup");
    let backup = home.join("notes.json.before-waiting");
    let id = task(&home, "a");
    let own = |text| Notes::open(&home).keep(text, Scope::Me, "the user", None, 1);
    own("mine").unwrap();
    assert!(!backup.exists());
    let before = bytes(&home);
    let lesson = add(&home, entry(&id, "A", 2)).unwrap();
    assert_eq!(std::fs::read(&backup).unwrap(), before);
    yes(&home, &lesson).unwrap();
    own("later").unwrap();
    add(&home, entry(&id, "B", 2)).unwrap();
    assert_eq!(std::fs::read(&backup).unwrap(), before);
    // It is what an older app wrote, byte for byte: no list of waiting lessons in it.
    assert!(!String::from_utf8(before).unwrap().contains("waiting"));
}

#[test]
fn a_backup_whose_sync_failed_is_synced_before_the_first_waiting_lesson() {
    let home = home("backup-sync");
    let id = task(&home, "a");
    let own = Notes::open(&home).keep("mine", Scope::Me, "the user", None, 1);
    own.unwrap();
    let before = bytes(&home);
    // The first try leaves the backup under its name, but not surely on the disk; the second may not trust the name.
    for _ in 0..2 {
        mode(&home, AFTER_RENAME);
        let refused = add(&home, entry(&id, "A", 2));
        mode(&home, FINE);
        assert!(refused.is_err());
        assert_eq!(
            std::fs::read(home.join("notes.json.before-waiting")).unwrap(),
            before
        );
        assert_eq!(bytes(&home), before);
    }
    add(&home, entry(&id, "A", 2)).unwrap();
}

#[test]
fn an_older_app_that_changes_a_note_loses_no_note_and_ids_are_not_used_again() {
    let home = home("older-app");
    let id = task(&home, "a");
    let own = Notes::open(&home).keep("mine", Scope::Me, "the user", None, 1);
    own.unwrap();
    assert_eq!(add(&home, entry(&id, "A", 2)).unwrap(), "l2");
    // It reads the three fields it knows and writes them back.
    let mut old = file(&home);
    old.as_object_mut().unwrap().remove("waiting").unwrap();
    assert_eq!(old["version"], 1);
    std::fs::write(home.join("notes.json"), old.to_string()).unwrap();
    assert_eq!(texts(&home), ["mine"]);
    assert_eq!(add(&home, entry(&id, "A", 3)).unwrap(), "l3");
    assert_eq!(yes(&home, "l2").unwrap_err(), GONE);
}

/// Each text that an agent or Settings gets, in a home where one lesson was kept and one waits, both with `parts`.
fn briefs(name: &str, parts: Option<Explain>) -> Vec<(&'static str, String)> {
    let home = home(name);
    let place = home.join("shop");
    std::fs::create_dir_all(place.join("shop")).unwrap();
    std::fs::write(place.join("shop/tax.py"), "").unwrap(); // a note whose cited file is gone is in no brief
    let id = task_at(&home, &place, "Tax");
    let seat = Ledger::open(&home).seat_on(&id, "s1", "Builder · tax", None, 2, &|_| true);
    seat.unwrap();
    let lesson = |text| Entry {
        evidence: Some("seen".into()),
        explain: parts.clone(),
        ..entry(&id, text, 2)
    };
    let kept = add(&home, lesson("ACCEPTED-LESSON")).unwrap();
    add(&home, lesson("WAITING-LESSON")).unwrap();
    accept(&home, &kept, None, None, here("/any"), 9).unwrap();
    let team = crate::team::Team::open(&home);
    let mate = |name: &str, lead: bool| -> crate::team::Teammate {
        let mate = serde_json::json!({"id": "", "name": name, "job": "works", "kind": "claude",
            "project": place, "lead": lead});
        serde_json::from_value(mate).unwrap()
    };
    let lead = team.save(None, mate("Chief", true)).unwrap()[0].id.clone();
    let bot = team.save(None, mate("Inbox", false)).unwrap()[1].id.clone();
    let sessions = Sessions::open(&home).unwrap();
    let listed = Notes::open(&home).for_seat(Some(&place), Some("builder"));
    let first_prompt = sessions.with_notes("s1", "go", None).unwrap();
    vec![
        ("a Lead", team.brief(&lead, None).unwrap().2),
        ("a bot", team.brief(&bot, None).unwrap().2),
        ("a bot's task", team.brief(&bot, Some("sort")).unwrap().2),
        ("a seat's first prompt", first_prompt),
        ("note list", crate::notes::quote(&listed)),
        ("Settings", format!("{:?}", notes(&home))),
    ]
}

#[test]
fn no_brief_has_a_waiting_lesson() {
    for (name, brief) in briefs("briefs", None) {
        assert!(brief.contains("ACCEPTED-LESSON"), "{name}: {brief}");
        assert!(!brief.contains("WAITING-LESSON"), "{name}: {brief}");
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
    let ids: std::collections::BTreeSet<String> = file(&home)["waiting"]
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
    let raw = std::fs::read_to_string(home.join("notes.json")).unwrap();
    assert!(!raw.contains(&secret), "{raw}");
    let stored = &file(&home)["waiting"][0];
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

/// The project of each note and each waiting lesson, by id.
fn places(home: &Path) -> Vec<(String, String)> {
    let kept = notes(home).into_iter().rev().filter_map(|n| match n.scope {
        Scope::Project { project, .. } => Some((n.id, project)),
        _ => None,
    });
    let waiting = Notes::open(home).waiting().unwrap().into_iter();
    kept.chain(waiting.map(|e| (e.id, e.project)))
        .map(|(id, p)| (id, p.display().to_string()))
        .collect()
}

#[test]
fn a_move_takes_both_lists_and_comes_back_by_id() {
    let (from, to) = (Path::new("/w/shop"), Path::new("/w/new"));
    let home = home("move");
    let own = |text, place| Notes::open(&home).keep(text, here(place), "the user", None, 1);
    // A project with only waiting lessons moves too.
    let only = task_at(&home, from, "a");
    add(&home, entry(&only, "A", 2)).unwrap();
    let went = |from, to| {
        let mut moving = Notes::open(&home).moving().unwrap();
        moving.go(from, to).unwrap();
    };
    went(from, to);
    assert_eq!(
        places(&home),
        [("l1".into(), "/w/new".into())] as [(String, String); 1]
    );
    went(to, from);
    for (text, place) in [
        ("n", "/w/shop"),
        ("sub", "/w/shop/web"),
        ("alike", "/w/shop-2"),
    ] {
        own(text, place).unwrap();
    }
    let inside = task_at(&home, &from.join("api"), "b");
    add(&home, entry(&inside, "B", 2)).unwrap();
    // This note is at the new folder already: a way back that goes by the path would take it along.
    own("there", "/w/new").unwrap();
    let old = places(&home);
    let at = |project: &str| {
        let all = places(&home).into_iter();
        all.filter(|(_, p)| Path::new(p).starts_with(project))
            .count()
    };
    for (go, back) in [(FINE, FINE), (AFTER_RENAME, AFTER_RENAME), (REFUSED, FINE)] {
        let mut moving = Notes::open(&home).moving().unwrap();
        mode(&home, go);
        let gone = moving.go(from, to);
        mode(&home, FINE);
        assert_eq!(gone.is_ok(), go != REFUSED, "{gone:?}");
        let (left, moved) = if go == REFUSED { (4, 1) } else { (0, 5) };
        assert_eq!((at("/w/shop"), at("/w/new")), (left, moved));
        assert_eq!(at("/w/shop-2"), 1);
        mode(&home, back);
        moving.back();
        mode(&home, FINE);
        assert_eq!(places(&home), old);
    }
}

#[test]
fn a_proposal_and_a_yes_wait_for_the_whole_move_and_its_way_back() {
    let home = home("wait");
    let (from, to) = (Path::new("/w/shop"), Path::new("/w/new"));
    let id = task_at(&home, from, "a");
    let lesson = add(&home, entry(&id, "A", 2)).unwrap();
    let mut moving = Notes::open(&home).moving().unwrap();
    std::thread::scope(|s| {
        let new = s.spawn(|| add(&home, entry(&id, "B", 3)).unwrap());
        let yes = s.spawn(|| accept(&home, &lesson, None, None, here("/card"), 9).unwrap());
        Ledger::open(&home).locate(from, to).unwrap();
        moving.go(from, to).unwrap();
        // Both would be done long ago if nothing held them.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!new.is_finished() && !yes.is_finished());
        assert_eq!(
            places(&home),
            [("l1".into(), "/w/new".into())] as [(String, String); 1]
        );
        Ledger::open(&home).locate(to, from).unwrap();
        moving.back();
    });
    let shop = |id: &str| (id.to_string(), "/w/shop".to_string());
    let now = places(&home);
    assert!(
        now.len() == 2 && now.iter().all(|p| *p == shop(&p.0)),
        "{now:?}"
    );
}

struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn of<T: Clone>(&mut self, all: &Mutex<Vec<T>>) -> T {
        let all = all.lock().unwrap();
        all[self.below(all.len())].clone()
    }
}

/// What the two threads of the random test share.
struct World {
    home: PathBuf,
    reg: Mutex<Sessions>,
    place: Mutex<PathBuf>,
    tasks: Mutex<Vec<String>>,
    /// Every proposal that was stored: its id, its task and its words.
    proposed: Mutex<Vec<(String, String, &'static str)>>,
}

/// What one thread was told.
#[derive(Default)]
struct Told {
    accepted: Vec<(String, Note)>,
    dropped: Vec<String>,
    gone: Vec<String>,
    own: usize,
    moves: [usize; 2],
}

impl World {
    fn new(name: &str) -> Self {
        let home = home(name);
        let place = home.join("p");
        std::fs::create_dir_all(&place).unwrap();
        std::fs::create_dir_all(home.join("project-icons")).unwrap();
        std::fs::write(&crate::projects::icon_files(&home, &place)[0], "icon").unwrap();
        let mut sessions = Sessions::open(&home).unwrap();
        let edit = crate::tree::TreeEdit::Add {
            project: place.display().to_string(),
            added: true,
        };
        let edit = crate::api::TreeReq::TreeEdit { edit };
        sessions.handle(Request::Tree(edit)).unwrap();
        let tasks = (0..3).map(|n| task_at(&home, &place, &format!("task {n}")));
        World {
            tasks: Mutex::new(tasks.collect()),
            reg: Mutex::new(sessions),
            place: Mutex::new(place),
            proposed: Mutex::default(),
            home,
        }
    }

    fn propose(&self, r: &mut Random) {
        let task = r.of(&self.tasks);
        let text = ["A", "B", "C", "D"][r.below(4)];
        match add(&self.home, entry(&task, text, 1)) {
            Ok(id) => self.proposed.lock().unwrap().push((id, task, text)),
            Err(e) => assert!(
                e == "this lesson already waits"
                    || e == "the user answered this lesson this week"
                    || e.starts_with("no open task"),
                "{e}"
            ),
        }
    }

    fn answer(&self, r: &mut Random, told: &mut Told) {
        if self.proposed.lock().unwrap().is_empty() {
            return;
        }
        let (id, _, words) = r.of(&self.proposed);
        let scope = match r.below(4) {
            0 => Scope::Me,
            1 => here("/the/path/of/an/old/card"),
            2 => Scope::Role {
                role: "builder".into(),
            },
            _ => Scope::Role { role: " ".into() },
        };
        let refused = scope == Scope::Role { role: " ".into() };
        match accept(&self.home, &id, None, None, scope.clone(), 1) {
            Ok(all) => {
                assert!(!refused);
                let made = |n: &&Note| match (&n.scope, &scope) {
                    (Scope::Project { .. }, Scope::Project { .. }) => n.text == words,
                    (is, asked) => is == asked && n.text == words,
                };
                let made = all.iter().find(made).unwrap().clone();
                told.accepted.push((id, made));
            }
            Err(e) if e == GONE => told.gone.push(id),
            Err(e) => assert!(refused && e.starts_with(WAITS), "{e}"),
        }
    }

    fn drop_one(&self, r: &mut Random, told: &mut Told) {
        let place = self.place.lock().unwrap();
        let id = r.of(&self.tasks);
        if Ledger::open(&self.home).close(&id, "dropped", 1).is_ok() {
            told.dropped.push(id.clone());
            let new = task_at(&self.home, &place, "again");
            let mut tasks = self.tasks.lock().unwrap();
            tasks.retain(|t| *t != id);
            tasks.push(new);
        }
    }

    /// The real move of a project, and one in two fails at its last steps: the icon cannot be written.
    fn locate(&self, r: &mut Random, told: &mut Told) {
        let mut place = self.place.lock().unwrap();
        let next = self.home.join(format!("p{}", r.below(1 << 30)));
        std::fs::rename(&*place, &next).unwrap();
        let fails = r.below(2) == 0;
        let icons = self.home.join("project-icons");
        mode(&icons, if fails { REFUSED } else { FINE });
        let from = place.to_str().unwrap();
        let moved = crate::sessions::locate::serve(&self.reg, from, next.to_str().unwrap());
        mode(&icons, FINE);
        assert_eq!(moved.is_err(), fails, "{:?}", moved.err());
        told.moves[usize::from(fails)] += 1;
        if fails {
            std::fs::rename(&next, &*place).unwrap();
        } else {
            *place = next;
        }
    }

    fn run(&self, seed: u64, steps: usize) -> Told {
        let (mut r, mut told) = (Random(seed | 1), Told::default());
        for _ in 0..steps {
            match r.below(100) {
                0..=39 => self.propose(&mut r),
                40..=74 => self.answer(&mut r, &mut told),
                75..=80 => self.drop_one(&mut r, &mut told),
                81..=88 => self.locate(&mut r, &mut told),
                89..=90 => {
                    let mut reg = self.reg.lock().unwrap();
                    *reg = Sessions::open(&self.home).unwrap();
                }
                _ => {
                    let words = format!("own {seed} {}", told.own);
                    let notes = Notes::open(&self.home);
                    notes.keep(&words, Scope::Me, "the user", None, 1).unwrap();
                    told.own += 1;
                }
            }
        }
        told
    }
}

#[test]
fn random_orders_with_two_threads_lose_and_mix_no_lesson() {
    let seed = std::env::var("LESSONS_SEED")
        .ok()
        .and_then(|s| s.parse().ok());
    let seed = seed.unwrap_or_else(crate::queue::now_ms);
    println!("LESSONS_SEED={seed}");
    let w = World::new("random");
    let start = std::sync::Barrier::new(2);
    let run = |seed: u64| {
        start.wait();
        w.run(seed, 200)
    };
    let told = std::thread::scope(|s| {
        let threads = [1, 2].map(|n| s.spawn(move || run(seed.wrapping_mul(2 * n + 1))));
        threads.map(|t| t.join().unwrap())
    });
    let accepted: Vec<_> = told.iter().flat_map(|t| &t.accepted).collect();
    let dropped: Vec<_> = told.iter().flat_map(|t| &t.dropped).collect();
    let [moved, back] = [0, 1].map(|n| told.iter().map(|t| t.moves[n]).sum::<usize>());
    let proposed = w.proposed.lock().unwrap().clone();
    println!(
        "{} proposed, {} accepted, {} tasks dropped, {moved} moves, {back} came back",
        proposed.len(),
        accepted.len(),
        dropped.len(),
    );

    // Each proposal has its own id, was accepted at most once, and waits unless it was accepted or its task dropped.
    let ids: std::collections::BTreeSet<_> = proposed.iter().map(|(id, ..)| id).collect();
    assert_eq!(ids.len(), proposed.len());
    let taken: std::collections::BTreeSet<_> = accepted.iter().map(|(id, _)| id).collect();
    assert_eq!(taken.len(), accepted.len());
    let waits: Vec<_> = Notes::open(&w.home).waiting().unwrap();
    for (id, task, _) in &proposed {
        let want = !taken.contains(id) && !dropped.contains(&task);
        assert_eq!(waits.iter().any(|e| e.id == *id), want, "{id} of {task}");
    }
    assert!(waits.iter().all(|e| ids.contains(&e.id)));
    for id in told.iter().flat_map(|t| &t.gone) {
        assert!(
            waits.iter().all(|e| e.id != *id),
            "{id} was said to be gone"
        );
    }
    // Each yes has one note with its words in the scope it chose; no other change of the notes was lost.
    let place = w.place.lock().unwrap().clone();
    let now = notes(&w.home);
    let mut want: Vec<(String, String)> = accepted
        .iter()
        .map(|(_, n)| match &n.scope {
            Scope::Project { .. } => (
                n.text.clone(),
                format!("{:?}", here(place.to_str().unwrap())),
            ),
            scope => (n.text.clone(), format!("{scope:?}")),
        })
        .collect();
    want.sort();
    want.dedup();
    let (own, mut kept): (Vec<_>, Vec<_>) = now.iter().partition(|n| n.source == "the user");
    assert_eq!(own.len(), told.iter().map(|t| t.own).sum::<usize>());
    kept.sort_by_key(|n| n.text.clone());
    let mut kept: Vec<_> = kept
        .iter()
        .map(|n| (n.text.clone(), format!("{:?}", n.scope)))
        .collect();
    kept.sort();
    assert_eq!(kept, want);
    // Both lists and the ledger agree on where the project is.
    assert!(waits.iter().all(|e| e.project == place), "{waits:?}");
    let tasks = Ledger::open(&w.home).list().unwrap();
    assert!(tasks.iter().all(|t| t.place == place));
}
