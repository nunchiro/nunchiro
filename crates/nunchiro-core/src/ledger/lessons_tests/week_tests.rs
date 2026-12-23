//! The week of lessons: which ones are chosen, what each answer does once and only once, what an undo gives back and
//! what it never takes, and who may answer.
use super::*;
use crate::ledger::lessons::full;
use crate::notes::Stored;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

const DAY: u64 = 24 * 60 * 60 * 1000;
const ANSWERED: &str = "this lesson was already answered";
const CHANGED: &str = "this lesson was changed since";
const THIS_WEEK: &str = "the user answered this lesson this week";

fn stored(home: &Path) -> Stored {
    Notes::open(home).read().unwrap()
}

/// The items of the only week: the lesson, its number and whether it has an answer.
fn items(home: &Path) -> Vec<(String, u32, bool)> {
    let weeks = stored(home).weeks;
    assert!(weeks.len() < 2, "{weeks:?}");
    let all = weeks.into_iter().flat_map(|w| w.items);
    all.map(|i| (i.id, i.no, i.answer.is_some())).collect()
}

fn no(home: &Path, id: &str) -> u32 {
    let all = stored(home).weeks.into_iter().flat_map(|w| w.items);
    all.into_iter().find(|i| i.id == id).unwrap().no
}

fn ids(home: &Path) -> Vec<String> {
    items(home).into_iter().map(|(id, ..)| id).collect()
}

/// A home with one task and the lessons `texts`, shown in a week.
fn week(name: &str, texts: &[&str]) -> (PathBuf, String) {
    let home = home(name);
    let id = task(&home, "Tax");
    for text in texts {
        add(&home, entry(&id, text, 2)).unwrap();
    }
    weekly(&home, 1).unwrap();
    (home, id)
}

fn keep_it(home: &Path, id: &str) -> Vec<Note> {
    accept(home, id, Some(no(home, id)), None, Scope::Me, 9).unwrap()
}

/// `change` is refused with `why`, and the file stays as it is, byte for byte.
#[track_caller]
fn refused<T: std::fmt::Debug>(home: &Path, why: &str, change: Result<T, String>, was: &[u8]) {
    assert_eq!(change.unwrap_err(), why);
    assert_eq!(bytes(home), was);
}

#[test]
fn six_weeks_without_an_answer_show_each_lesson_before_one_comes_again() {
    let home = home("rounds");
    let id = task(&home, "a");
    for n in 0..12 {
        add(&home, entry(&id, &format!("lesson {n}"), 1)).unwrap();
    }
    // Another project has its own week.
    let other = task_at(&home, Path::new("/other"), "b");
    add(&home, entry(&other, "alone", 1)).unwrap();
    let mut shown = vec![];
    for week in 0..6 {
        let made = 100 + week * 7 * DAY;
        weekly(&home, made).unwrap();
        let before = bytes(&home);
        weekly(&home, made + 7 * DAY - 1).unwrap();
        assert_eq!(bytes(&home), before, "not due yet");
        let weeks = stored(&home).weeks;
        assert_eq!(weeks.len(), 2, "one row for each project");
        let of = |p: &str| weeks.iter().find(|w| w.project == Path::new(p)).unwrap();
        assert_eq!(of("/other").items.len(), 1);
        assert_eq!(of(PLACE).items.len(), 5);
        shown.extend(of(PLACE).items.iter().map(|i| i.id.clone()));
    }
    assert_eq!(
        shown[..12],
        (1..=12).map(|n| format!("l{n}")).collect::<Vec<_>>()
    );
    assert_eq!(shown[12..24], shown[..12]);
    assert_eq!(shown[24..], shown[..6]);
    // One that was never shown comes before all of those.
    let new = add(&home, entry(&id, "new", 1)).unwrap();
    weekly(&home, 100 + 42 * DAY).unwrap();
    let here = stored(&home).weeks;
    let here = here.iter().find(|w| w.project == Path::new(PLACE)).unwrap();
    assert_eq!((&here.items[0].id, &here.items[1].id), (&new, &shown[6]));
}

#[test]
fn no_week_is_made_of_nothing_and_a_clock_that_was_wrong_delays_one_by_a_week_at_most() {
    let home = home("clock");
    weekly(&home, 5).unwrap();
    assert!(!home.join("notes.json").exists());
    let id = task(&home, "a");
    add(&home, entry(&id, "A", 1)).unwrap();
    weekly(&home, 900 * DAY).unwrap();
    let row = stored(&home).weeks.remove(0);
    weekly(&home, 10 * DAY).unwrap();
    let now = stored(&home).weeks.remove(0);
    assert_eq!((now.made, &now.items), (10 * DAY, &row.items));
    // The last lesson was answered: the row stays, however old it is, and the answer can still be undone.
    decline(&home, "l1", no(&home, "l1")).unwrap();
    let before = bytes(&home);
    weekly(&home, 99 * DAY).unwrap();
    assert_eq!(bytes(&home), before);
}

#[test]
fn every_press_counts_once_and_a_late_one_changes_nothing() {
    let (home, task) = week("presses", &["A", "B", "C"]);
    let first = no(&home, "l2");
    let me = || Scope::Me;
    keep_it(&home, "l2");
    let kept = no(&home, "l2");
    assert!(kept > first);
    assert_eq!(
        (texts(&home), waiting(&home)),
        (vec!["B".into()], vec!["A".into(), "C".into()])
    );
    let was = bytes(&home);
    refused(
        &home,
        ANSWERED,
        accept(&home, "l2", Some(first), None, me(), 9),
        &was,
    );
    refused(
        &home,
        ANSWERED,
        accept(&home, "l2", Some(kept), None, me(), 9),
        &was,
    );
    refused(
        &home,
        ANSWERED,
        accept(&home, "l2", None, None, me(), 9),
        &was,
    );
    refused(&home, ANSWERED, decline(&home, "l2", kept), &was);
    refused(&home, CHANGED, undo(&home, "l2", first), &was);
    refused(&home, CHANGED, undo(&home, "l1", no(&home, "l1")), &was);
    refused(&home, GONE, decline(&home, "l99", 1), &was);
    refused(&home, CHANGED, undo(&home, "l99", 1), &was);
    // While it can be undone, nobody proposes it a second time.
    refused(&home, THIS_WEEK, add(&home, entry(&task, "B", 3)), &was);

    undo(&home, "l2", kept).unwrap();
    assert_eq!(
        (texts(&home).len(), waiting(&home)),
        (0, vec!["A".into(), "B".into(), "C".into()])
    );
    let was = bytes(&home);
    refused(&home, CHANGED, undo(&home, "l2", kept), &was);
    let late = accept(&home, "l2", Some(first), None, me(), 9);
    refused(&home, &format!("{WAITS}{CHANGED}"), late, &was);
    refused(&home, CHANGED, decline(&home, "l2", first), &was);
    refused(
        &home,
        "this lesson already waits",
        add(&home, entry(&task, "B", 3)),
        &was,
    );

    // The other answer, after a restart too.
    decline(&home, "l2", no(&home, "l2")).unwrap();
    drop(Sessions::open(&home).unwrap());
    refused(
        &home,
        THIS_WEEK,
        add(&home, entry(&task, "B", 3)),
        &bytes(&home),
    );
    undo(&home, "l2", no(&home, "l2")).unwrap();
    assert_eq!(waiting(&home), ["A", "B", "C"]);
    assert!(texts(&home).is_empty());
}

#[test]
fn a_week_closes_only_as_it_was_shown_and_when_each_lesson_has_its_answer() {
    let (home, task) = week("close", &["A", "B"]);
    let nos = || items(&home).iter().map(|i| i.1).collect::<Vec<_>>();
    const SINCE: &str = "these lessons were changed since";
    keep_it(&home, "l1");
    let was = bytes(&home);
    let half = nos();
    refused(
        &home,
        "a lesson still waits for its answer",
        close_week(&home, &half),
        &was,
    );
    decline(&home, "l2", no(&home, "l2")).unwrap();
    let was = bytes(&home);
    refused(&home, SINCE, close_week(&home, &half), &was);
    refused(&home, SINCE, close_week(&home, &nos()[..1]), &was);
    refused(&home, SINCE, close_week(&home, &[]), &was);
    let (seen, kept) = (nos(), no(&home, "l1"));
    close_week(&home, &seen).unwrap();
    let row = stored(&home).weeks.remove(0);
    assert!(row.closed && row.items.is_empty() && row.made == 1);
    assert_eq!(texts(&home), ["A"], "the note stays");
    let was = bytes(&home);
    refused(&home, SINCE, close_week(&home, &seen), &was);
    refused(&home, SINCE, close_week(&home, &[]), &was);
    refused(&home, CHANGED, undo(&home, "l1", kept), &was);
    refused(&home, GONE, decline(&home, "l2", seen[1]), &was);
    // The words can be proposed again, and the next week is due seven days after the last.
    let again = add(&home, entry(&task, "B", 3)).unwrap();
    weekly(&home, 7 * DAY).unwrap();
    assert!(ids(&home).is_empty());
    weekly(&home, 7 * DAY + 1).unwrap();
    assert_eq!(ids(&home), [again]);
    assert!(!stored(&home).weeks[0].closed);
}

#[test]
fn a_new_week_ends_the_undo_of_the_last_one() {
    let (home, _) = week("replaced", &["A", "B"]);
    keep_it(&home, "l1");
    let kept = no(&home, "l1");
    weekly(&home, 8 * DAY).unwrap();
    assert_eq!(ids(&home), ["l2"], "the one without an answer comes again");
    refused(&home, CHANGED, undo(&home, "l1", kept), &bytes(&home));
    assert_eq!(texts(&home), ["A"]);
}

/// The first yes made the note. After `use_it` an undo gives the lesson back and leaves the note alone.
fn survives(name: &str, use_it: impl Fn(&Path, &str), words: &str) {
    let (home, _) = week(name, &["A", "A too", "B"]);
    let note = keep_it(&home, "l1").remove(0).id;
    use_it(&home, &note);
    undo(&home, "l1", no(&home, "l1")).unwrap();
    let left = notes(&home);
    let left: Vec<_> = left.iter().map(|n| (&n.id[..], &n.text[..])).collect();
    assert_eq!(left, [(&note[..], words)], "{name}");
    assert!(waiting(&home).contains(&"A".to_string()));
}

#[test]
fn an_undo_never_takes_a_note_that_somebody_used_since() {
    let own = |home: &Path, text| {
        let kept = Notes::open(home).keep(text, Scope::Me, "the user", None, 1);
        kept.unwrap();
    };
    let edit = |home: &Path, id: &str, text| {
        let edited = Notes::open(home).edit(id, text, Some(Scope::Me), 5);
        edited.unwrap();
    };
    let yes_too = |home: &Path, _: &str| {
        accept(home, "l2", Some(no(home, "l2")), Some("A"), Scope::Me, 9).unwrap();
    };
    survives("used-yes", yes_too, "A");
    // Both undone: nobody knows any more whose it is, so it stays.
    let both = |home: &Path, note: &str| {
        yes_too(home, note);
        undo(home, "l2", no(home, "l2")).unwrap();
    };
    survives("used-both", both, "A");
    survives("used-own", |home, _| own(home, "A"), "A");
    survives("used-edit", |home, id| edit(home, id, Some("mine")), "mine");
    survives("used-scope", |home, id| edit(home, id, None), "A");
    let back = |home: &Path, id: &str| {
        edit(home, id, Some("other"));
        edit(home, id, Some("A"));
    };
    survives("used-back", back, "A");

    // A note from before is never the answer's own; one that is gone already comes back in no form.
    let (home, _) = week("before", &["A", "B"]);
    own(&home, "A");
    let before = notes(&home);
    keep_it(&home, "l1");
    undo(&home, "l1", no(&home, "l1")).unwrap();
    assert_eq!(notes(&home), before);
    let made = keep_it(&home, "l2").into_iter().find(|n| n.text == "B");
    Notes::open(&home).remove(&made.unwrap().id).unwrap();
    undo(&home, "l2", no(&home, "l2")).unwrap();
    assert_eq!(notes(&home), before);
    assert_eq!(waiting(&home), ["A", "B"]);
}

#[test]
fn a_yes_on_the_merge_card_is_the_answer_of_the_week_too() {
    let (home, task) = week("both-cards", &["A", "B", "C", "D", "E", "F"]);
    // The merge card shows the newest two; the week has only the first of them.
    let on_merge: Vec<_> = for_card(&home, &task)
        .into_iter()
        .map(|l| l.id.unwrap())
        .collect();
    assert_eq!(on_merge, ["l5", "l6"]);
    let next = stored(&home).next;
    yes(&home, "l6").unwrap();
    assert_eq!(stored(&home).next, next + 1, "one number, for the note");
    assert_eq!(items(&home).iter().filter(|i| i.2).count(), 0);
    yes(&home, "l5").unwrap();
    assert_eq!(items(&home).iter().filter(|i| i.2).count(), 1);
    undo(&home, "l5", no(&home, "l5")).unwrap();
    assert_eq!(texts(&home), ["F"]);
    assert_eq!(waiting(&home), ["A", "B", "C", "D", "E"]);
}

#[test]
fn a_dropped_task_takes_its_open_items_and_marks_the_answered_ones() {
    // One leaves the ledger when it is dropped, the other stays there as dropped.
    for auto in [true, false] {
        let home = home("week-drop");
        let made = Ledger::open(&home).make(Path::new(PLACE), None, "a", &[], auto, 1);
        let (id, other) = (made.unwrap().0.id, task(&home, "other"));
        for text in ["own", "reused", "edited", "no", "open"] {
            add(&home, entry(&id, text, 2)).unwrap();
        }
        weekly(&home, 1).unwrap();
        let last = add(&home, entry(&other, "stays", 2)).unwrap();
        for lesson in ["l1", "l2", "l3"] {
            keep_it(&home, lesson);
        }
        decline(&home, "l4", no(&home, "l4")).unwrap();
        let note = |text: &str| {
            notes(&home)
                .into_iter()
                .find(|n| n.text == text)
                .unwrap()
                .id
        };
        let all = Notes::open(&home);
        all.keep("reused", Scope::Me, "the user", None, 3).unwrap();
        all.edit(&note("edited"), Some("mine"), None, 3).unwrap();
        Ledger::open(&home).close(&id, "dropped", 4).unwrap();
        sweep(&home).unwrap(); // the one that stands as dropped, at the next change at the latest
        assert_eq!(ids(&home), ["l1", "l2", "l3", "l4"]);
        let week = stored(&home).weeks.remove(0);
        assert!(
            week.items
                .iter()
                .all(|i| i.answer.as_ref().unwrap().dropped)
        );
        for lesson in ["l1", "l2", "l3", "l4"] {
            undo(&home, lesson, no(&home, lesson)).unwrap();
        }
        assert!(ids(&home).is_empty());
        assert_eq!(
            texts(&home).into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from(["mine".into(), "reused".into()])
        );
        assert_eq!(waiting(&home), ["stays"]);
        yes(&home, &last).unwrap();
    }
}

#[test]
fn an_undo_works_when_the_list_is_full() {
    let (home, task) = week("week-full", &["A"]);
    let fill = |from: usize| {
        for n in from..200 {
            add(&home, entry(&task, &format!("lesson {n}"), 1)).unwrap();
        }
    };
    fill(1);
    let is_full = || full(&stored(&home).waiting);
    assert!(is_full(), "200");
    decline(&home, "l1", no(&home, "l1")).unwrap();
    assert!(!is_full(), "199");
    add(&home, entry(&task, "one more", 1)).unwrap();
    undo(&home, "l1", no(&home, "l1")).unwrap();
    assert_eq!(waiting(&home).len(), 201);
    assert_eq!(waiting(&home)[0], "A", "in its old place");
    assert!(is_full());
    let more = add(&home, entry(&task, "no room", 1)).unwrap_err();
    assert!(more.contains("is full"), "{more}");
    // By size: what the window says and what a proposal hears are one rule.
    let mut big = stored(&home).waiting;
    big.truncate(1);
    for (size, want) in [
        ((1 << 20) - (20 << 10), false),
        ((1 << 20) - (4 << 10), true),
    ] {
        big[0].evidence = Some("x".repeat(size));
        assert_eq!(full(&big), want, "{size}");
    }
}

#[test]
fn each_change_of_a_week_is_whole_or_did_not_happen() {
    for (how, done) in [(REFUSED, false), (AFTER_RENAME, true)] {
        let home = home("week-write");
        let id = task(&home, "a");
        for text in ["A", "B", "C"] {
            add(&home, entry(&id, text, 2)).unwrap();
        }
        // Tried with a bad disk first; then done, if it was not.
        let change = |name: &str, change: &dyn Fn() -> Result<(), String>| {
            let before = bytes(&home);
            mode(&home, how);
            let said = change();
            mode(&home, FINE);
            assert_eq!(said.is_ok(), done, "{name}: {said:?}");
            assert_eq!(bytes(&home) != before, done, "{name}");
            if !done {
                assert!(!said.unwrap_err().starts_with(UNKNOWN), "{name}");
                change().unwrap();
            }
            assert_ne!(bytes(&home), before, "{name}");
        };
        change("week", &|| weekly(&home, 1));
        // The numbers as the window showed them, before each press.
        let press = |name: &str, lesson: &str, f: &dyn Fn(u32) -> Result<Vec<Note>, String>| {
            let shown = no(&home, lesson);
            change(name, &|| f(shown).map(drop));
        };
        press("keep", "l1", &|n| {
            accept(&home, "l1", Some(n), None, Scope::Me, 9)
        });
        press("undo a yes", "l1", &|n| undo(&home, "l1", n));
        assert_eq!((texts(&home).len(), waiting(&home).len()), (0, 3));
        press("decline", "l1", &|n| decline(&home, "l1", n));
        press("undo a no", "l1", &|n| undo(&home, "l1", n));
        for lesson in ["l1", "l2", "l3"] {
            keep_it(&home, lesson);
        }
        let nos: Vec<u32> = items(&home).iter().map(|i| i.1).collect();
        change("close", &|| close_week(&home, &nos).map(drop));
        assert_eq!(texts(&home).len(), 3);
    }
}

/// The week of `place` as if it was chosen at `at`.
fn chosen_at(home: &Path, place: &Path, at: u64) {
    let mut all = file(home);
    let weeks = all["weeks"].as_array_mut().unwrap();
    let row = weeks
        .iter_mut()
        .find(|w| w["project"] == *place.to_str().unwrap());
    row.unwrap()["made"] = at.into();
    std::fs::write(home.join("notes.json"), all.to_string()).unwrap();
}

fn rows(home: &Path) -> Vec<(String, u64, Vec<String>)> {
    let weeks = stored(home).weeks.into_iter();
    let row = |w: Week| {
        for a in w.items.iter().filter_map(|i| i.answer.as_ref()) {
            assert_eq!(a.entry.project, w.project, "the copy is where its week is");
        }
        let ids = w.items.into_iter().map(|i| i.id).collect();
        (w.project.display().to_string(), w.made, ids)
    };
    let mut rows: Vec<_> = weeks.map(row).collect();
    rows.sort();
    rows
}

#[test]
fn a_move_takes_the_weeks_and_brings_back_exactly_what_it_changed() {
    let home = home("week-move");
    let (from, to) = (Path::new("/w/shop"), Path::new("/w/new"));
    let places = ["/w/shop", "/w/shop/api", "/w/shop-2", "/w/new"];
    for place in places {
        let id = task_at(&home, Path::new(place), "a");
        for text in ["A", "B"] {
            add(&home, entry(&id, text, 2)).unwrap();
        }
        weekly(&home, 1).unwrap();
    }
    for (place, at) in places.into_iter().zip([30, 20, 20, 10]) {
        chosen_at(&home, Path::new(place), at);
    }
    let all = stored(&home);
    let first = |place: &str| {
        let row = all.weeks.iter().find(|w| w.project == Path::new(place));
        row.unwrap().items[0].id.clone()
    };
    for place in &places[..3] {
        keep_it(&home, &first(place));
    }
    let before = stored(&home);
    for (go, back) in [(FINE, FINE), (AFTER_RENAME, AFTER_RENAME), (REFUSED, FINE)] {
        let mut moving = Notes::open(&home).moving().unwrap();
        moving.check(from, to).unwrap();
        assert_eq!(stored(&home), before, "a look only");
        mode(&home, go);
        let gone = moving.go(from, to);
        mode(&home, FINE);
        assert_eq!(gone.is_ok(), go != REFUSED);
        if go != REFUSED {
            let went: Vec<_> = rows(&home)
                .into_iter()
                .map(|(p, made, _)| (p, made))
                .collect();
            let row = |p: &str, made| (p.to_string(), made);
            assert_eq!(
                went,
                [
                    row("/w/new", 30),
                    row("/w/new/api", 20),
                    row("/w/shop-2", 20)
                ]
            );
            // The lessons of the week that gave way still wait.
            assert_eq!(waiting(&home).len(), 5);
        }
        mode(&home, back);
        moving.back();
        mode(&home, FINE);
        assert_eq!(stored(&home), before);
    }
}

#[test]
fn of_two_weeks_the_later_one_stays_and_an_answer_is_never_lost_in_a_move() {
    let (from, to) = (Path::new("/w/shop"), Path::new("/w/new"));
    // When each was made; whether the older one has an answer. The same time: the one with the higher number stays.
    for (shop, new, stays) in [(9, 5, "shop"), (5, 9, "new"), (5, 5, "new")] {
        for answered in [false, true] {
            let home = home("week-two");
            let mut lesson = BTreeMap::new();
            for (name, place) in [("shop", from), ("new", to)] {
                let id = task_at(&home, place, name);
                lesson.insert(name, add(&home, entry(&id, name, 2)).unwrap());
                weekly(&home, 1).unwrap();
            }
            chosen_at(&home, from, shop);
            chosen_at(&home, to, new);
            let gives_way = if stays == "shop" { "new" } else { "shop" };
            if answered {
                decline(&home, &lesson[gives_way], no(&home, &lesson[gives_way])).unwrap();
            }
            // An answer gives its item a new number; the same `made` is decided by the highest one.
            if answered && shop == new {
                keep_it(&home, &lesson[stays]);
            }
            let was = bytes(&home);
            let mut moving = Notes::open(&home).moving().unwrap();
            let (check, go) = (moving.check(from, to), moving.go(from, to));
            assert_eq!(
                (check.is_err(), go.is_err()),
                (answered, answered),
                "{check:?}"
            );
            if answered {
                assert_eq!(bytes(&home), was);
                continue;
            }
            assert_eq!(
                rows(&home),
                [("/w/new".into(), shop.max(new), vec![lesson[stays].clone()])]
            );
            assert_eq!(waiting(&home).len(), 2, "both still wait");
        }
    }
}

#[test]
fn a_move_that_would_lose_an_answer_is_refused_before_its_first_write() {
    let w = World::new("week-refused-move");
    let (from, to) = (w.place.lock().unwrap().clone(), w.home.join("new"));
    std::fs::create_dir_all(&to).unwrap();
    let id = task_at(&w.home, &to, "old");
    add(&w.home, entry(&id, "A", 2)).unwrap();
    weekly(&w.home, 1).unwrap();
    decline(&w.home, "l1", no(&w.home, "l1")).unwrap();
    let here = w.tasks.lock().unwrap()[0].clone();
    add(&w.home, entry(&here, "B", 2)).unwrap();
    weekly(&w.home, 2).unwrap();
    let files = || {
        let all = std::fs::read_dir(&w.home).unwrap().flatten();
        let at = |e: std::fs::DirEntry| (e.path(), e.metadata().unwrap().modified().unwrap());
        all.map(at)
            .filter(|(p, _)| p.is_file())
            .collect::<BTreeMap<_, _>>()
    };
    let before = files();
    let move_it =
        || crate::sessions::locate::serve(&w.reg, from.to_str().unwrap(), to.to_str().unwrap());
    let why = move_it().unwrap_err();
    assert!(
        why.starts_with("both folders have lessons of a week"),
        "{why}"
    );
    assert_eq!(files(), before, "not one file was written");
    close_week(&w.home, &[stored(&w.home).weeks[0].items[0].no]).unwrap();
    move_it().unwrap();
}

/// A request of the week, as the window sends it.
fn press(operation: &str, id: Option<&str>, nos: &[u32]) -> Request {
    Request::Note {
        operation: operation.into(),
        id: id.map(Into::into),
        text: None,
        scope: (operation == "keep").then_some(Scope::Me),
        task: None,
        card: None,
        lesson: None,
        nos: nos.into(),
    }
}

#[test]
fn only_the_window_answers_undoes_and_closes() {
    let (home, _) = week("door", &["A", "B"]);
    decline(&home, "l2", no(&home, "l2")).unwrap();
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    let row = |id: &str| {
        serde_json::json!({"id": id, "label": id, "kind": "claude", "project": place, "cwd": place,
            "state": "exited", "pid": null, "exit_code": 0, "agent_session_id": null, "agent_version": null, "untested": false, "args": []})
    };
    let who = ["lead", "bot", "worker", "far"];
    let saved = serde_json::json!({"version": 1, "sessions": who.map(row)});
    std::fs::write(home.join("sessions.json"), saved.to_string()).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    sessions.grants.remote.insert("far".into());
    let reg = Mutex::new(sessions);
    let (open, answered) = (no(&home, "l1"), no(&home, "l2"));
    let all = || {
        [
            press("keep", Some("l1"), &[open]),
            press("keep", Some("l1"), &[]), // from a merge card
            press("not_keep", Some("l1"), &[open]),
            press("undo", Some("l2"), &[answered]),
            press("close", None, &[open, answered]),
        ]
    };
    let was = bytes(&home);
    for request in all() {
        // The owner's socket: a shell, or another Mac that acts for the owner.
        let why = dispatch(&reg, None, request).unwrap_err();
        assert_eq!(
            why,
            "a waiting lesson is answered in the Nunchiro window only"
        );
    }
    for id in who {
        let caller = crate::grants::Caller {
            id: id.into(),
            project: place.clone(),
        };
        for request in all() {
            // Refused as a session, whatever door it came through.
            for window in [false, true] {
                let why = crate::notes::serve(&reg, Some(&caller), window, request.clone());
                assert_eq!(
                    why.unwrap_err(),
                    "only the user keeps, edits and removes notes",
                    "{id}"
                );
            }
        }
    }
    assert_eq!(bytes(&home), was);
    // A press that does not name one lesson and one number does nothing.
    for wrong in [
        press("not_keep", Some("l1"), &[]),
        press("not_keep", None, &[open]),
        press("undo", Some("l2"), &[answered, open]),
        press("keep", Some("l1"), &[open, answered]),
    ] {
        in_window(&reg, wrong).unwrap_err();
    }
    assert_eq!(bytes(&home), was);
    in_window(&reg, press("undo", Some("l2"), &[answered])).unwrap();
    in_window(&reg, press("not_keep", Some("l1"), &[open])).unwrap();
    in_window(&reg, press("keep", Some("l2"), &[no(&home, "l2")])).unwrap();
    let nos: Vec<u32> = items(&home).iter().map(|i| i.1).collect();
    in_window(&reg, press("close", None, &nos)).unwrap();
    assert_eq!(texts(&home), ["B"]);
}

#[test]
fn over_the_socket_only_the_window_has_the_week_and_answers_it() {
    let home = home("socket");
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    let task = task_at(&home, &place, "a");
    add(&home, entry(&task, "A", 1)).unwrap();
    weekly(&home, 1).unwrap();
    let registry = std::sync::Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (port, token) = crate::http::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    let mut window = crate::http::tests::connect(port, &token);
    let mut feed = crate::http::tests::connect(port, &token);
    let send = |ws: &mut tungstenite::WebSocket<_>, frame: serde_json::Value| {
        let ws: &mut tungstenite::WebSocket<
            tungstenite::stream::MaybeTlsStream<std::net::TcpStream>,
        > = ws;
        ws.send(tungstenite::Message::Text(frame.to_string().into()))
            .unwrap();
        loop {
            let said = ws.read().unwrap();
            if let Ok(text) = said.to_text()
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(text)
                && v["id"] == frame["id"]
            {
                return v["response"].clone();
            }
        }
    };
    send(&mut feed, serde_json::json!({"id": 1, "layout_feed": true}));
    let shown = no(&home, "l1");
    let nay = serde_json::to_value(press("not_keep", Some("l1"), &[shown])).unwrap();
    let was = bytes(&home);
    let refused = send(&mut feed, serde_json::json!({"id": 2, "request": nay}));
    let why = refused["Err"].as_str();
    assert_eq!(
        why,
        Some("a waiting lesson is answered in the Nunchiro window only")
    );
    assert_eq!(bytes(&home), was);
    let snapshot = serde_json::json!({"id": 3, "request": {"op": "snapshot"}});
    let own = send(&mut window, snapshot).to_string();
    assert!(
        own.contains(&format!("\"lessons:{}\"", place.display())),
        "{own}"
    );
    // The same words on core.sock, from a shell.
    let ask = Request::Session(crate::api::SessionReq::Snapshot);
    let shell = registry.lock().unwrap().handle(ask).unwrap();
    let shell = serde_json::to_string(&shell).unwrap();
    assert!(!shell.contains("lessons:"), "{shell}");
    let done = send(&mut window, serde_json::json!({"id": 4, "request": nay}));
    assert!(done.get("Ok").is_some(), "{done}");
    assert!(waiting(&home).is_empty());
    stopping.store(true, Ordering::SeqCst);
}

fn lessons_of(card: &crate::queue::Decision) -> (&[WeekLesson], usize, bool) {
    let Some(OwnerAsk::Lessons {
        lessons,
        waiting,
        full,
        ..
    }) = &card.owner
    else {
        panic!("{card:?}");
    };
    (lessons, *waiting, *full)
}

#[test]
fn the_window_gets_each_week_as_the_file_says_it_and_no_agent_does() {
    let home = home("cards");
    let place = home.join("p");
    std::fs::create_dir_all(place.join("shop")).unwrap();
    std::fs::write(place.join("shop/tax.py"), "").unwrap();
    let id = task_at(&home, &place, "Tax");
    let mut first = entry(&id, "A", 7);
    (first.evidence, first.outside) = (Some("seen".into()), Outside::Web);
    add(&home, first).unwrap();
    for text in ["B", "C", "D", "E", "F"] {
        let mut e = entry(&id, text, 7);
        e.lesson.cites = (text == "C").then(|| "shop/gone.py".into());
        add(&home, e).unwrap();
    }
    // A project whose folder is not there, as after an import on another Mac.
    let away = task_at(&home, &home.join("away"), "b");
    add(&home, entry(&away, "far", 7)).unwrap();
    assert!(week_cards(&home).is_empty());
    weekly(&home, 40).unwrap();
    assert_eq!(stored(&home).weeks.len(), 2);

    let sessions = Mutex::new(Sessions::open(&home).unwrap());
    let look = || {
        let own = sessions.lock().unwrap().snapshot(&Device::MAC).unwrap();
        let text = serde_json::to_string(&own).unwrap();
        assert!(!text.contains("lessons:"), "the shell's snapshot has none");
        let mut shown = own;
        show_weeks(&home, &Device::MAC, &mut shown);
        let Reply::Snapshot {
            owner_decisions,
            asks,
            ..
        } = shown
        else {
            panic!("a snapshot")
        };
        (owner_decisions, asks.len())
    };
    let mut phone = sessions.lock().unwrap().snapshot(&Device::PAIRED).unwrap();
    show_weeks(&home, &Device::PAIRED, &mut phone);
    assert!(!serde_json::to_string(&phone).unwrap().contains("lessons:"));
    let (cards, asks) = look();
    assert_eq!((cards.len(), asks), (1, 1));
    assert_eq!(cards[0].observed_at, 40);
    assert_eq!(cards[0].text, "choose which lessons of p to keep");
    let (lessons, waits, is_full) = lessons_of(&cards[0]);
    assert_eq!((lessons.len(), waits, is_full), (5, 6, false));
    let a = &lessons[0];
    assert_eq!(
        (&a.id[..], a.no, &a.text[..], &a.task),
        ("l1", no(&home, "l1"), "A", &id)
    );
    assert_eq!(
        (a.title.as_deref(), &a.role[..], a.at),
        (Some("Tax"), "builder", 7)
    );
    assert_eq!(
        (a.evidence.as_deref(), a.outside),
        (Some("seen"), Outside::Web)
    );
    assert_eq!(
        (a.cites.as_deref(), a.missing),
        (Some("shop/tax.py"), false)
    );
    assert_eq!(
        (a.state, a.in_briefs, a.undo_removes_note),
        (WeekState::Waits, false, false)
    );
    assert!(lessons[2].missing);

    // Kept for this project: a brief has it only while its file is there. Kept for the user: always.
    let kept = |id: &str, scope| accept(&home, id, Some(no(&home, id)), None, scope, 9).unwrap();
    kept("l1", here("/any"));
    kept("l3", here("/any"));
    kept("l4", Scope::Me);
    decline(&home, "l5", no(&home, "l5")).unwrap();
    let state = |at: usize| {
        let (cards, _) = look();
        let l = &lessons_of(&cards[0]).0[at];
        (l.state, l.in_briefs, l.undo_removes_note)
    };
    assert_eq!(state(0), (WeekState::Kept, true, true));
    assert_eq!(state(2), (WeekState::Kept, false, true), "its file is gone");
    assert_eq!(state(3), (WeekState::Kept, true, true));
    assert_eq!(state(4), (WeekState::NotKept, false, false));
    let seat = Notes::open(&home).for_seat(Some(&place), Some("builder"));
    let seat: BTreeSet<_> = seat.iter().map(|n| &n.text[..]).collect();
    assert_eq!(seat, BTreeSet::from(["A", "D"]), "as the briefs do it");
    let note = |text: &str| {
        notes(&home)
            .into_iter()
            .find(|n| n.text == text)
            .unwrap()
            .id
    };
    Notes::open(&home)
        .edit(&note("D"), Some("D!"), None, 9)
        .unwrap();
    assert_eq!(
        state(3),
        (WeekState::Kept, true, false),
        "the user's own now"
    );
    Notes::open(&home).remove(&note("A")).unwrap();
    assert_eq!(
        state(0),
        (WeekState::NotKept, false, false),
        "the note was removed"
    );
    // All answered: it is still there for the undo, but nothing waits for the user.
    decline(&home, "l2", no(&home, "l2")).unwrap();
    let (cards, asks) = look();
    assert_eq!((cards.len(), asks), (1, 0));
    assert_eq!(lessons_of(&cards[0]).1, 1, "the sixth");
    // The task left the ledger: no title, and the lesson stays.
    std::fs::remove_file(home.join("ledger.json")).unwrap();
    assert_eq!(lessons_of(&look().0[0]).0[0].title, None);
    let of_place: Vec<u32> = stored(&home)
        .weeks
        .iter()
        .find(|w| w.project == place)
        .unwrap()
        .items
        .iter()
        .map(|i| i.no)
        .collect();
    close_week(&home, &of_place).unwrap();
    assert!(look().0.is_empty());
    std::fs::write(home.join("notes.json"), "{ not json").unwrap();
    assert!(look().0.is_empty());
}

#[test]
fn an_older_app_that_drops_the_lists_loses_no_note() {
    let (home, _) = week("older-week", &["A", "B"]);
    keep_it(&home, "l1");
    let full = file(&home);
    for lists in [&["weeks"][..], &["waiting", "weeks"], &["waiting"]] {
        let mut old = full.clone();
        for list in lists {
            old.as_object_mut().unwrap().remove(*list).unwrap();
        }
        std::fs::write(home.join("notes.json"), old.to_string()).unwrap();
        weekly(&home, 2).unwrap();
        week_cards(&home);
        assert_eq!(texts(&home), ["A"]);
        let waits = !lists.contains(&"waiting");
        assert_eq!(
            ids(&home).contains(&"l2".to_string()),
            waits || lists.len() == 1
        );
        Notes::open(&home)
            .keep("own", Scope::Me, "the user", None, 1)
            .unwrap();
        assert_eq!(
            ids(&home).contains(&"l2".to_string()),
            waits,
            "no item without its lesson"
        );
    }
}

#[test]
fn the_core_makes_the_week_in_its_own_pass() {
    let home = home("pass");
    let id = task(&home, "a");
    add(&home, entry(&id, "A", 1)).unwrap();
    let registry = std::sync::Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let pass = crate::schedule::spawn(registry, stopping.clone()).unwrap();
    let made = || !stored(&home).weeks.is_empty();
    let there = (0..400).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(25));
        made()
    });
    stopping.store(true, Ordering::SeqCst);
    pass.join().unwrap();
    assert!(there);
}

/// What the two threads share beside the `World`.
struct Weeks {
    w: World,
    now: AtomicU64,
    /// Held by each change of the user's notes and by each reading that is checked: the notes the user made, edited or
    /// used, with their words, and the ones the user removed.
    own: Mutex<(BTreeMap<String, String>, BTreeSet<String>)>,
}

/// What one thread was told: each answer and each undo of a lesson, and the note of each yes.
#[derive(Default)]
struct Pressed {
    told: Told,
    answers: Vec<String>,
    declined: BTreeSet<String>,
    undone: Vec<String>,
    notes: Vec<(String, String)>,
    closed: usize,
    late: usize,
}

impl Weeks {
    /// Everything that is true in each single reading of the file.
    fn check(&self) {
        let own = self.own.lock().unwrap();
        let s = stored(&self.w.home);
        let mut places: Vec<&str> = s.waiting.iter().map(|e| &e.id[..]).collect();
        let waits: BTreeSet<&str> = places.iter().copied().collect();
        let mut nos = vec![];
        for w in &s.weeks {
            assert!(
                w.items.len() <= 5 && !(w.closed && !w.items.is_empty()),
                "{w:?}"
            );
            for i in &w.items {
                nos.push(i.no);
                let Some(a) = &i.answer else {
                    assert!(waits.contains(&i.id[..]), "{} has no lesson", i.id);
                    continue;
                };
                places.push(&i.id);
                assert_eq!((&a.entry.id, &a.entry.project), (&i.id, &w.project));
                if let Some(k) = &a.kept {
                    let there = s.notes.iter().any(|n| n.id == k.note);
                    assert!(there || own.1.contains(&k.note), "{} lost its note", i.id);
                    assert!(
                        !k.own || !own.0.contains_key(&k.note),
                        "{} is the user's",
                        k.note
                    );
                }
            }
        }
        for (what, mut all) in [
            (
                "lesson",
                places.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
            ),
            ("number", nos.iter().map(u32::to_string).collect()),
            (
                "project",
                s.weeks
                    .iter()
                    .map(|w| w.project.display().to_string())
                    .collect(),
            ),
        ] {
            let count = all.len();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), count, "a {what} stands in two places: {s:?}");
        }
        for (id, text) in &own.0 {
            let there = s.notes.iter().any(|n| n.id == *id && n.text == *text);
            assert!(there, "the user's note {id} is gone or changed");
        }
    }

    /// One press on what a window shows, now or, one in four times, some changes ago.
    fn press(&self, r: &mut Random, seen: &mut Stored, p: &mut Pressed) {
        if r.below(4) != 0 {
            *seen = stored(&self.w.home);
        }
        let home = &self.w.home;
        // A close often when it can count, and now and then when it cannot.
        let row = seen.weeks.iter().find(|w| !w.items.is_empty());
        let ready = row.is_some_and(|w| w.items.iter().all(|i| i.answer.is_some()));
        if let Some(row) = row
            && r.below(if ready { 2 } else { 12 }) == 0
        {
            let nos: Vec<u32> = row.items.iter().map(|i| i.no).collect();
            p.closed += usize::from(close_week(home, &nos).is_ok());
            return;
        }
        let items: Vec<&Item> = seen.weeks.iter().flat_map(|w| &w.items).collect();
        if items.is_empty() {
            return;
        }
        let i = items[r.below(items.len())];
        let id = || i.id.clone();
        let said = match (i.answer.is_some(), r.below(3)) {
            // A second press on an answer, with the number of now.
            (true, 0) => decline(home, &i.id, i.no).map(|_| panic!("answered twice")),
            (true, 1) => return,
            (true, _) => undo(home, &i.id, i.no).map(|_| p.undone.push(id())),
            (_, 0) => decline(home, &i.id, i.no).map(|_| {
                p.declined.insert(id());
                p.answers.push(id());
            }),
            _ => {
                let words = seen
                    .waiting
                    .iter()
                    .find(|e| e.id == i.id)
                    .map(|e| &e.lesson.text);
                accept(home, &i.id, Some(i.no), None, Scope::Me, 1).map(|all| {
                    let made = all
                        .iter()
                        .find(|n| n.scope == Scope::Me && Some(&n.text) == words);
                    p.notes.push((id(), made.unwrap().id.clone()));
                    p.answers.push(id());
                })
            }
        };
        if let Err(e) = said {
            let known =
                [ANSWERED, CHANGED, GONE].contains(&&e[..]) || e == format!("{WAITS}{CHANGED}");
            assert!(known, "{e}");
            p.late += 1;
        }
    }

    /// The user's own note: made (often with the words of a lesson), edited or removed.
    fn own_note(&self, r: &mut Random) {
        let mut own = self.own.lock().unwrap();
        let notes = Notes::open(&self.w.home);
        let all = notes.list().unwrap();
        let pick = (!all.is_empty()).then(|| all[r.below(all.len())].note.clone());
        match (r.below(3), pick) {
            (0, Some(n)) => {
                // The other thread's undo can be faster.
                if notes.remove(&n.id).is_ok() {
                    own.0.remove(&n.id);
                    own.1.insert(n.id);
                }
            }
            (1, Some(n)) => {
                let words = ["A", "B", "mine"][r.below(3)];
                if notes.edit(&n.id, Some(words), None, 1).is_ok() {
                    own.0.insert(n.id, words.into());
                }
            }
            _ => {
                let words = ["A", "B", "C", "mine"][r.below(4)];
                let made = notes.keep(words, Scope::Me, "the user", None, 1).unwrap().0;
                own.0.insert(made.id, words.into());
            }
        }
    }

    fn run(&self, seed: u64, steps: usize) -> Pressed {
        let (mut r, mut p) = (Random(seed | 1), Pressed::default());
        let mut seen = stored(&self.w.home);
        for _ in 0..steps {
            match r.below(100) {
                0..=24 => self.w.propose(&mut r),
                25..=31 => {
                    let now = self
                        .now
                        .fetch_add(r.below(6) as u64 * DAY, Ordering::SeqCst);
                    weekly(&self.w.home, now).unwrap();
                }
                32..=71 => self.press(&mut r, &mut seen, &mut p),
                72..=77 => {
                    // The merge card, which names no number.
                    let task = r.of(&self.w.tasks);
                    if let Some(l) = for_card(&self.w.home, &task).pop() {
                        let id = l.id.unwrap();
                        if let Ok(all) = accept(&self.w.home, &id, None, None, Scope::Me, 1) {
                            let made = all
                                .iter()
                                .find(|n| n.scope == Scope::Me && n.text == l.text);
                            p.notes.push((id.clone(), made.unwrap().id.clone()));
                            p.answers.push(id);
                        }
                    }
                }
                78..=89 => self.own_note(&mut r),
                90..=93 => self.w.drop_one(&mut r, &mut p.told),
                94..=97 => self.w.locate(&mut r, &mut p.told),
                _ => {
                    let mut reg = self.w.reg.lock().unwrap();
                    *reg = Sessions::open(&self.w.home).unwrap();
                }
            }
            self.check();
        }
        p
    }
}

#[test]
fn random_orders_with_two_threads_keep_each_lesson_in_one_place() {
    let seed = std::env::var("LESSONS_SEED").ok();
    let seed = seed.and_then(|s| s.parse().ok());
    let seed = seed.unwrap_or_else(crate::queue::now_ms);
    println!("LESSONS_SEED={seed}");
    let all = Weeks {
        w: World::new("random-week"),
        now: AtomicU64::new(DAY),
        own: Mutex::default(),
    };
    let start = std::sync::Barrier::new(2);
    let run = |seed: u64| {
        start.wait();
        all.run(seed, 250)
    };
    let told = std::thread::scope(|s| {
        let threads = [1, 2].map(|n| s.spawn(move || run(seed.wrapping_mul(2 * n + 1))));
        threads.map(|t| t.join().unwrap())
    });
    let count = |of: fn(&Pressed) -> usize| told.iter().map(of).sum::<usize>();
    println!(
        "{} answers, {} undone, {} weeks closed, {} late presses, {} tasks dropped",
        count(|p| p.answers.len()),
        count(|p| p.undone.len()),
        count(|p| p.closed),
        count(|p| p.late),
        count(|p| p.told.dropped.len()),
    );
    // Each kind of press happened, or the run proves less than it says.
    assert!(
        count(|p| p.undone.len()) > 0 && count(|p| p.late) > 0,
        "LESSONS_SEED={seed}"
    );
    // Each answer was undone, or it stands: then the lesson waits no more. Nothing else takes a lesson, but its drop.
    let s = stored(&all.w.home);
    let own = all.own.lock().unwrap();
    for (id, task, _) in all.w.proposed.lock().unwrap().iter() {
        let times = |of: fn(&Pressed) -> &Vec<String>| {
            told.iter().flat_map(of).filter(|i| *i == id).count()
        };
        let stands = times(|p| &p.answers) - times(|p| &p.undone);
        assert!(stands <= 1, "{id} was answered twice");
        let dropped = told.iter().any(|p| p.told.dropped.contains(task));
        let waits = s.waiting.iter().any(|e| e.id == *id);
        assert_eq!(waits, stands == 0 && !dropped, "{id} of {task}");
        // One that was only ever kept, and is: its last note is there, unless the user removed it.
        if stands == 1 && !told.iter().any(|p| p.declined.contains(id)) {
            let made = told.iter().flat_map(|p| &p.notes).filter(|(l, _)| l == id);
            let there = |n: &String| s.notes.iter().any(|x| x.id == *n) || own.1.contains(n);
            assert!(
                made.map(|(_, n)| n).any(there),
                "{id} was kept and has no note"
            );
        }
    }
}
