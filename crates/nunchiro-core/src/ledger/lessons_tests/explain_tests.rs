//! The three parts that explain a lesson to the user: when they are taken, what they survive, and where they never go.
use super::*;
use serde_json::json;

const WAITS: &str = "this lesson already waits";

fn parts() -> Explain {
    Explain {
        happened: "A test failed on 0.1 + 0.2.".into(),
        keep: "Agents count money in cents.".into(),
        leave: "A sum can be wrong by a cent.".into(),
    }
}

fn told(task: &str, text: &str, explain: Option<Explain>) -> Entry {
    Entry {
        evidence: Some("test_tax.py failed".into()),
        explain,
        ..entry(task, text, 2)
    }
}

/// The only lesson that waits.
fn one(home: &Path) -> Entry {
    let mut all = Notes::open(home).waiting().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn no(home: &Path, id: &str) -> u32 {
    let weeks = Notes::open(home).read().unwrap().weeks;
    let mut items = weeks.into_iter().flat_map(|w| w.items);
    items.find(|i| i.id == id).unwrap().no
}

/// Refused, and nothing is written.
#[track_caller]
fn refused(home: &Path, entry: Entry) -> String {
    let was = bytes(home);
    let why = add(home, entry).unwrap_err();
    assert_eq!(bytes(home), was);
    why
}

#[test]
fn a_lesson_keeps_its_three_parts_through_answer_undo_move_and_export() {
    let home = home("parts");
    let (from, to) = (Path::new("/w/shop"), Path::new("/w/new"));
    let id = task_at(&home, from, "Tax");
    add(&home, told(&id, "A", Some(parts()))).unwrap();
    let whole = json!({"happened": parts().happened, "keep": parts().keep, "leave": parts().leave});
    assert_eq!(file(&home)["waiting"][0]["explain"], whole);
    weekly(&home, 1, |_| true).unwrap();
    // In the week, "Not now" included, it is the same lesson.
    hide_week(&home, &[no(&home, "l1")]).unwrap();
    assert_eq!(one(&home).explain, Some(parts()));
    let answered = || file(&home)["weeks"][0]["items"][0]["answer"]["entry"]["explain"].clone();
    decline(&home, "l1", no(&home, "l1")).unwrap();
    assert_eq!(answered(), whole);
    undo(&home, "l1", no(&home, "l1")).unwrap();
    assert_eq!(one(&home).explain, Some(parts()));
    accept(&home, "l1", Some(no(&home, "l1")), None, Scope::Me, 9).unwrap();
    assert_eq!(answered(), whole);
    let mut moving = Notes::open(&home).moving().unwrap();
    moving.go(from, to).unwrap();
    drop(moving);
    assert_eq!(answered(), whole);
    undo(&home, "l1", no(&home, "l1")).unwrap();
    let mut moving = Notes::open(&home).moving().unwrap();
    moving.go(to, from).unwrap();
    drop(moving);
    let (out, other) = (home.join("out.json"), home.join("other"));
    crate::export::export(&home, &out).unwrap();
    crate::export::import(&other, &out).unwrap();
    assert_eq!(one(&other), one(&home));
    assert_eq!(one(&other).explain, Some(parts()));
}

#[test]
fn one_or_two_parts_are_refused_and_named() {
    let home = home("parts-some");
    let id = task(&home, "Tax");
    let only = |happened: &str, keep: &str, leave: &str| {
        let e = Explain {
            happened: happened.into(),
            keep: keep.into(),
            leave: leave.into(),
        };
        refused(&home, told(&id, "A", Some(e)))
    };
    let needs = |what: &str| format!("not stored: the explanation needs {what} too");
    assert_eq!(only("x", "", ""), needs("--if-kept, --if-not"));
    assert_eq!(only("x", "y", ""), needs("--if-not"));
    assert_eq!(only("", "y", "z"), needs("--happened"));
    // An older window and an older core show the evidence, so the parts never come without it.
    for evidence in [None, Some(" ".into())] {
        let bare = Entry {
            evidence,
            ..told(&id, "A", Some(parts()))
        };
        assert_eq!(refused(&home, bare), needs("--evidence"));
    }
    add(&home, told(&id, "A", Some(parts()))).unwrap();
}

#[test]
fn blank_parts_are_refused() {
    let home = home("parts-blank");
    let id = task(&home, "Tax");
    let blank = Explain {
        happened: " ".into(),
        keep: "\n\t".into(),
        leave: String::new(),
    };
    assert_eq!(
        refused(&home, told(&id, "A", Some(blank))),
        "not stored: the explanation needs --happened, --if-kept, --if-not too"
    );
}

#[test]
fn a_part_that_is_too_long_is_refused_not_cut() {
    let home = home("parts-long");
    let id = task(&home, "Tax");
    // Characters, not bytes.
    let with = |n: usize| Explain {
        keep: "돈".repeat(n),
        ..parts()
    };
    assert_eq!(
        refused(&home, told(&id, "A", Some(with(161)))),
        "--if-kept is longer than 160 characters"
    );
    add(&home, told(&id, "A", Some(with(160)))).unwrap();
    assert_eq!(one(&home).explain, Some(with(160)));
}

#[test]
fn a_secret_in_a_part_is_masked() {
    let home = home("parts-secret");
    let id = task(&home, "Tax");
    let secret = format!("{}{}", "sk-ant-", "api03-SecretValue1234567890");
    let e = Explain {
        happened: format!("The log had {secret}\nin it."),
        // Short enough as it is given, and longer than a part may be when it is masked: it is stored whole.
        leave: "password=x ".repeat(14),
        ..parts()
    };
    add(&home, told(&id, "A", Some(e))).unwrap();
    assert!(!String::from_utf8(bytes(&home)).unwrap().contains(&secret));
    let stored = one(&home).explain.unwrap();
    assert_eq!(stored.happened, format!("The log had {REDACTED} in it."));
    assert!(stored.leave.chars().count() > 160, "{}", stored.leave);
    // Hidden characters are refused, as in the lesson's text.
    let hidden = Explain {
        leave: "A sum is wrong.\u{E0069}".into(),
        ..parts()
    };
    let was = bytes(&home);
    let why = add(&home, told(&id, "B", Some(hidden))).unwrap_err();
    assert!(why.contains("hidden characters"), "{why}");
    assert_eq!(bytes(&home), was);
}

#[test]
fn an_older_lesson_shows_its_evidence() {
    let home = home("parts-none");
    let place = home.join("p");
    std::fs::create_dir_all(place.join("shop")).unwrap();
    let id = task_at(&home, &place, "Tax");
    add(&home, told(&id, "old", None)).unwrap();
    add(&home, told(&id, "new", Some(parts()))).unwrap();
    assert!(file(&home)["waiting"][0].get("explain").is_none());
    weekly(&home, 1, |_| true).unwrap();
    let _turn = crate::tree::CHECKS_TEST.lock();
    look(&home);
    let card = serde_json::to_value(week_cards(&home)).unwrap();
    let [old, new] = [0, 1].map(|n| card[0]["lessons"][n].clone());
    assert_eq!(old["evidence"], "test_tax.py failed");
    assert!(old.get("explain").is_none(), "{old}");
    assert_eq!(new["explain"], json!(parts()));
    // An agent reads both in `task lessons`.
    let said = list(&home, None).unwrap();
    assert_eq!(said.matches("evidence: test_tax.py failed").count(), 2);
    assert_eq!(said.matches("what happened: ").count(), 1, "{said}");
    for part in [parts().happened, parts().keep, parts().leave] {
        assert!(said.contains(&part), "{said}");
    }
}

#[test]
fn no_brief_and_no_note_has_a_part() {
    for (name, brief) in briefs("parts-briefs", Some(parts())) {
        assert!(brief.contains("ACCEPTED-LESSON"), "{name}: {brief}");
        for part in [parts().happened, parts().keep, parts().leave] {
            assert!(!brief.contains(&part), "{name}: {brief}");
        }
    }
}

#[test]
fn the_same_words_with_parts_fill_an_empty_entry_once() {
    let home = home("parts-fill");
    let id = task(&home, "Tax");
    add(&home, entry(&id, "A", 2)).unwrap();
    let before = one(&home);
    assert_eq!(refused(&home, told(&id, "A", None)), WAITS);
    let mut again = told(&id, " A ", Some(parts()));
    again.lesson.at = 9;
    assert_eq!(add(&home, again).unwrap(), "l1");
    let filled = Entry {
        evidence: Some("test_tax.py failed".into()),
        explain: Some(parts()),
        ..before
    };
    assert_eq!(one(&home), filled, "nothing else changed");
    assert_eq!(refused(&home, told(&id, "A", Some(parts()))), WAITS);
    // Evidence that is there stays.
    add(&home, told(&id, "B", None)).unwrap();
    let other = Entry {
        evidence: Some("other".into()),
        ..told(&id, "B", Some(parts()))
    };
    add(&home, other).unwrap();
    let b = Notes::open(&home).waiting().unwrap().remove(1);
    assert_eq!(b.evidence.as_deref(), Some("test_tax.py failed"));
    assert_eq!(b.explain, Some(parts()));
}

#[test]
fn parts_added_after_a_web_page_carry_its_mark() {
    use Outside::*;
    for (first, later, mark) in [
        (None, Web, Web),
        (None, NotKnown, NotKnown),
        (None, None, None),
        (Web, None, Web),
        (Web, NotKnown, Web),
        (Mail, Web, Mail),
        (NotKnown, None, NotKnown),
    ] {
        let home = home("parts-mark");
        let id = task(&home, "Tax");
        let with = |outside, explain| Entry {
            outside,
            ..told(&id, "A", explain)
        };
        add(&home, with(first, Option::None)).unwrap();
        add(&home, with(later, Some(parts()))).unwrap();
        assert_eq!(one(&home).outside, mark, "{first:?}, then {later:?}");
    }
}

#[test]
fn a_lesson_of_a_week_takes_no_parts_later() {
    let home = home("parts-week");
    let id = task(&home, "Tax");
    add(&home, told(&id, "A", None)).unwrap();
    weekly(&home, 1, |_| true).unwrap();
    assert_eq!(refused(&home, told(&id, "A", Some(parts()))), WAITS);
    // Also when only the item says so, and when only the lesson does.
    for (shown, weeks) in [(false, true), (true, false)] {
        let mut now = file(&home);
        if !shown {
            now["waiting"][0].as_object_mut().unwrap().remove("shown");
        }
        if !weeks {
            now.as_object_mut().unwrap().remove("weeks");
        }
        let was = bytes(&home);
        std::fs::write(home.join("notes.json"), now.to_string()).unwrap();
        assert_eq!(refused(&home, told(&id, "A", Some(parts()))), WAITS);
        std::fs::write(home.join("notes.json"), was).unwrap();
    }
}

#[test]
fn another_seat_cannot_fill_the_parts() {
    let home = home("parts-seat");
    let id = task(&home, "Tax");
    add(&home, told(&id, "A", None)).unwrap();
    let mut other = told(&id, "A", Some(parts()));
    other.lesson.name = "Reviewer · tax".into();
    assert_eq!(refused(&home, other), WAITS);
    add(&home, told(&id, "A", Some(parts()))).unwrap();
}
