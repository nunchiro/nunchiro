//! The three parts that explain a lesson to the user: when they are taken, what they survive, and where they never go.
use super::*;
use serde_json::json;

const WAITS: &str = "this lesson already waits";
const SESSION: &str = "session-of-the-builder";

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
        session: Some(SESSION.into()),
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
    for evidence in [None, Some(" ".into()), Some(" \u{FE0F}".into())] {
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
    // U+FE0F is allowed after a space, and when the space is gone nothing of the part draws.
    for nothing in [" ", "\n\t", "", " \u{FE0F}"] {
        let blank = Explain {
            happened: nothing.into(),
            keep: nothing.into(),
            leave: nothing.into(),
        };
        assert_eq!(
            refused(&home, told(&id, "A", Some(blank))),
            "not stored: the explanation needs --happened, --if-kept, --if-not too",
            "{nothing:?}"
        );
    }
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
    let merge = serde_json::to_string(&for_card(&home, &id)).unwrap();
    for shown in [&card.to_string(), &said, &merge] {
        assert!(shown.contains("new") && !shown.contains(SESSION), "{shown}");
    }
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
    let bare = Entry {
        evidence: None,
        ..told(&id, "A", None)
    };
    add(&home, bare).unwrap();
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
fn a_lesson_that_a_week_shows_takes_the_parts() {
    let home = home("parts-week");
    let place = home.join("p");
    std::fs::create_dir_all(place.join("shop")).unwrap();
    let id = task_at(&home, &place, "Tax");
    add(&home, told(&id, "A", None)).unwrap();
    weekly(&home, 1, |_| true).unwrap();
    let shown = no(&home, "l1");
    let _turn = crate::tree::CHECKS_TEST.lock();
    look(&home);
    let card = || week_cards(&home).remove(0).lessons.remove(0);
    assert_eq!(card().explain, None);
    assert_eq!(add(&home, told(&id, "A", Some(parts()))).unwrap(), "l1");
    assert_eq!((card().no, card().explain), (shown, Some(parts())));
    assert_eq!(refused(&home, told(&id, "A", Some(parts()))), WAITS);
    // The user's press on the card as it was before the parts counts.
    decline(&home, "l1", shown).unwrap();
    let state = serde_json::to_value(card().state).unwrap();
    assert_eq!(state, "not_kept");
}

#[test]
fn an_answered_lesson_takes_no_parts_later() {
    type Answer = fn(&Path, u32) -> Result<Vec<Note>, String>;
    let answers: [Answer; 3] = [
        |home, no| decline(home, "l1", no),
        |home, no| accept(home, "l1", Some(no), None, Scope::Me, 9),
        |home, _| accept(home, "l1", None, None, Scope::Me, 9), // on the merge card
    ];
    for answer in answers {
        let home = home("parts-answered");
        let id = task(&home, "Tax");
        add(&home, told(&id, "A", None)).unwrap();
        weekly(&home, 1, |_| true).unwrap();
        answer(&home, no(&home, "l1")).unwrap();
        assert_eq!(
            refused(&home, told(&id, "A", Some(parts()))),
            "the user answered this lesson this week"
        );
        // After an undo it waits again.
        undo(&home, "l1", no(&home, "l1")).unwrap();
        assert_eq!(add(&home, told(&id, "A", Some(parts()))).unwrap(), "l1");
        assert_eq!(one(&home).explain, Some(parts()));
    }
}

#[test]
fn another_session_of_the_same_name_cannot_fill_the_parts() {
    let home = home("parts-seat");
    let id = task(&home, "Tax");
    let by = |session: Option<&str>, text: &str, explain| Entry {
        session: session.map(Into::into),
        ..told(&id, text, explain)
    };
    add(&home, by(Some("s1"), "A", None)).unwrap();
    for other in [Some("s2"), None] {
        assert_eq!(refused(&home, by(other, "A", Some(parts()))), WAITS);
    }
    // An entry of an older app says no session, so nobody can show that it is theirs.
    add(&home, by(None, "B", None)).unwrap();
    assert!(file(&home)["waiting"][1].get("session").is_none());
    for any in [Some("s1"), None] {
        assert_eq!(refused(&home, by(any, "B", Some(parts()))), WAITS);
    }
    assert_eq!(
        add(&home, by(Some("s1"), "A", Some(parts()))).unwrap(),
        "l1"
    );
}

#[test]
fn a_broken_explanation_reads_as_none_and_loses_nothing_else() {
    let home = home("parts-broken");
    let id = task(&home, "Tax");
    for text in ["answered", "broken", "whole"] {
        add(&home, told(&id, text, Some(parts()))).unwrap();
    }
    weekly(&home, 1, |_| true).unwrap();
    decline(&home, "l1", no(&home, "l1")).unwrap();
    let good = file(&home);
    for broken in [
        json!({"keep": 42}),
        json!("bad"),
        json!(null),
        json!([]),
        json!({"happened": "x", "keep": "y"}),
        json!({"happened": "x", "keep": " ", "leave": "z"}),
        json!({"happened": "x", "keep": "\u{FE0F}", "leave": "z"}),
    ] {
        let mut now = good.clone();
        now["waiting"][0]["explain"] = broken.clone();
        now["weeks"][0]["items"][0]["answer"]["entry"]["explain"] = broken.clone();
        std::fs::write(home.join("notes.json"), now.to_string()).unwrap();
        // The answer is still there to undo, and each lesson has its evidence.
        undo(&home, "l1", no(&home, "l1")).unwrap_or_else(|e| panic!("{broken}: {e}"));
        let mut all = Notes::open(&home).waiting().unwrap();
        all.sort_by(|a, b| a.id.cmp(&b.id));
        let got: Vec<_> = all
            .iter()
            .map(|e| (e.lesson.text.as_str(), e.explain.clone()))
            .collect();
        let want = [
            ("answered", None),
            ("broken", None),
            ("whole", Some(parts())),
        ];
        assert_eq!(got, want, "{broken}");
        assert!(
            all.iter()
                .all(|e| e.evidence.as_deref() == Some("test_tax.py failed"))
        );
    }
}

#[test]
fn a_broken_session_reads_as_none_and_loses_nothing_else() {
    let home = home("parts-broken-session");
    let id = task(&home, "Tax");
    for text in ["answered", "broken", "good"] {
        add(&home, told(&id, text, None)).unwrap();
    }
    weekly(&home, 1, |_| true).unwrap();
    decline(&home, "l1", no(&home, "l1")).unwrap();
    let good = file(&home);
    for broken in [json!(42), json!(["s1"]), json!({"id": "s1"}), json!(null)] {
        let mut now = good.clone();
        now["waiting"][0]["session"] = broken.clone();
        now["weeks"][0]["items"][0]["answer"]["entry"]["session"] = broken.clone();
        std::fs::write(home.join("notes.json"), now.to_string()).unwrap();
        assert_eq!(waiting(&home), ["broken", "good"], "{broken}");
        // Nobody can show that it is theirs.
        let parts_for = |text| told(&id, text, Some(parts()));
        assert_eq!(refused(&home, parts_for("broken")), WAITS, "{broken}");
        // Later writes keep all of them, the answer too.
        add(&home, parts_for("good")).unwrap();
        undo(&home, "l1", no(&home, "l1")).unwrap();
        assert_eq!(waiting(&home), ["answered", "broken", "good"], "{broken}");
        assert_eq!(refused(&home, parts_for("answered")), WAITS, "{broken}");
    }
}

#[test]
fn a_password_in_an_address_is_masked() {
    let home = home("parts-address");
    let id = task(&home, "Tax");
    let e = Explain {
        happened: "See (https://alice:demo123@example.org/a?b=1&c=2).".into(),
        keep: "ssh://alice:demo123@example.org,https://bob:demo123@example.org fails.".into(),
        leave: "https://example.org/@team and ann@example.org stay.".into(),
    };
    let long = Entry {
        // The cut at 300 characters is inside the password.
        evidence: Some(format!(
            "{} https://alice:demo123@example.org",
            "x".repeat(280)
        )),
        ..told(&id, "A", Some(e))
    };
    add(&home, long).unwrap();
    let raw = String::from_utf8(bytes(&home)).unwrap();
    assert!(!raw.contains("demo"), "{raw}");
    let stored = one(&home).explain.unwrap();
    let want = Explain {
        happened: format!("See (https://alice:{REDACTED}@example.org/a?b=1&c=2)."),
        keep: format!("{REDACTED} fails."),
        leave: "https://example.org/@team and ann@example.org stay.".into(),
    };
    assert_eq!(stored, want);
}

#[test]
fn of_two_fills_at_the_same_moment_one_wins() {
    let home = home("parts-race");
    let id = task(&home, "Tax");
    let text = |n: usize| format!("lesson {n}");
    for n in 0..20 {
        add(&home, told(&id, &text(n), None)).unwrap();
    }
    let start = std::sync::Barrier::new(2);
    let fill = |who: &str| -> Vec<bool> {
        start.wait();
        let one = |n| {
            let mine = Explain {
                happened: who.into(),
                ..parts()
            };
            let done = add(&home, told(&id, &text(n), Some(mine)));
            assert!(done == Ok(format!("l{}", n + 1)) || done == Err(WAITS.into()));
            done.is_ok()
        };
        (0..20).map(one).collect()
    };
    let [first, second] = std::thread::scope(|s| {
        let fill = &fill;
        let both = ["first", "second"].map(|who| s.spawn(move || fill(who)));
        both.map(|t| t.join().unwrap())
    });
    let all = Notes::open(&home).waiting().unwrap();
    assert_eq!(all.len(), 20, "nothing doubled");
    for (n, e) in all.iter().enumerate() {
        assert_ne!(first[n], second[n], "{n}");
        let winner = if first[n] { "first" } else { "second" };
        assert_eq!(e.explain.as_ref().unwrap().happened, winner, "{n}");
    }
}

/// Does `other` in the same moment as the parts come to the only lesson, and tells what the parts were told.
fn at_once(home: &Path, task: &str, other: impl FnOnce()) -> Result<String, String> {
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let fill = s.spawn(|| {
            start.wait();
            add(home, told(task, "A", Some(parts())))
        });
        start.wait();
        other();
        fill.join().unwrap()
    })
}

#[test]
fn a_fill_and_the_weekly_choice_at_the_same_moment_both_count() {
    for _ in 0..10 {
        let home = home("parts-choice");
        let id = task(&home, "Tax");
        add(&home, told(&id, "A", None)).unwrap();
        let filled = at_once(&home, &id, || weekly(&home, 1, |_| true).unwrap());
        assert_eq!(filled.unwrap(), "l1");
        let after = one(&home);
        assert!(after.shown.is_some());
        assert_eq!(after.explain, Some(parts()));
        let items = file(&home)["weeks"][0]["items"].clone();
        assert_eq!(items.as_array().unwrap().len(), 1);
    }
}

#[test]
fn a_fill_and_an_answer_at_the_same_moment_lose_and_double_nothing() {
    for n in 0..20 {
        let home = home("parts-press");
        let id = task(&home, "Tax");
        add(&home, told(&id, "A", None)).unwrap();
        weekly(&home, 1, |_| true).unwrap();
        let shown = no(&home, "l1");
        let keep = n % 2 == 0;
        let filled = at_once(&home, &id, || {
            // Later each time, so that each of the two comes first in some of the rounds.
            std::thread::sleep(std::time::Duration::from_millis(n));
            // The answer always counts, whether the parts came before it or not.
            let done = if keep {
                accept(&home, "l1", Some(shown), None, Scope::Me, 9)
            } else {
                decline(&home, "l1", shown)
            };
            done.unwrap();
        });
        assert!(waiting(&home).is_empty());
        assert_eq!(texts(&home), if keep { vec!["A"] } else { vec![] });
        let items = file(&home)["weeks"][0]["items"].clone();
        assert_eq!(items.as_array().unwrap().len(), 1);
        let stored = &items[0]["answer"]["entry"]["explain"];
        match filled {
            Ok(_) => assert_eq!(*stored, json!(parts())),
            Err(why) => {
                assert_eq!(why, "the user answered this lesson this week");
                assert!(stored.is_null());
            }
        }
    }
}
