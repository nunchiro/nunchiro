use super::*;
use crate::ledger::{Ledger, Review};
use std::path::Path;

fn home(tag: &str) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-track-{tag}-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(home.join("proj")).unwrap();
    std::fs::canonicalize(home).unwrap()
}

/// A task in `place` built by `builder` (bot, family) and reviewed by `reviewer`, with `fixes` FIX rounds before the
/// last review, closed as `how`.
#[allow(clippy::too_many_arguments)]
fn task(
    l: &Ledger,
    place: &Path,
    n: u64,
    builder: (&str, &str),
    reviewer: Option<&str>,
    fixes: u32,
    pass: bool,
    how: &str,
) {
    let (t, _) = l
        .make(place, Some("lead"), &format!("task {n}"), &[], false, n)
        .unwrap();
    let b = format!("b{n}");
    l.seat_on(&t.id, &b, "Builder", None, n, &|_| false)
        .unwrap();
    l.seated_as(&b, Some(builder.0), builder.1).unwrap();
    if let Some(r) = reviewer {
        let s = format!("r{n}");
        l.seat_as(&t.id, &s, "Reviewer · tax", None, n, &|_| false, true, None)
            .unwrap();
        l.seated_as(&s, Some(r), "codex").unwrap();
    }
    let review = |pass| Review {
        revision: "x".into(),
        pass,
        note: String::new(),
        by: format!("r{n}"),
        name: "Reviewer".into(),
        at: n,
        lead: false,
    };
    for _ in 0..fixes {
        l.fixture_review(&t.id, review(false)).unwrap();
    }
    l.fixture_review(&t.id, review(pass)).unwrap();
    l.close(&t.id, how, n).unwrap();
}

/// The record is counted per bot x model family x task kind from what the core records: merged with a passing review
/// and no fix round is "passed"; a FIX round, a drop, another bot's task each count where they belong.
#[test]
fn counts_per_bot_family_and_kind() {
    let home = home("count");
    let l = Ledger::open(&home);
    let place = home.join("proj");
    for n in 1..=6 {
        task(
            &l,
            &place,
            n,
            ("mina", "claude"),
            Some("ori"),
            u32::from(n == 2),
            true,
            "merged",
        );
    }
    task(&l, &place, 7, ("mina", "codex"), None, 0, true, "merged");
    task(&l, &place, 8, ("mina", "claude"), None, 0, false, "dropped");
    task(
        &l,
        &place,
        9,
        ("dalsu", "claude"),
        Some("mina"),
        1,
        true,
        "merged",
    );
    let tasks = l.list().unwrap();
    let r = of(&tasks, "mina");
    assert_eq!((r.tasks, r.passed, r.places), (8, 6, 1), "{r:?}");
    assert_eq!(
        r.families,
        BTreeMap::from([("claude".into(), 7), ("codex".into(), 1)])
    );
    let claude = r.rows.iter().find(|row| row.family == "claude").unwrap();
    assert_eq!(
        (claude.done, claude.passed, claude.dropped, claude.small),
        (6, 5, 1, false),
        "{r:?}"
    );
    let codex = r.rows.iter().find(|row| row.family == "codex").unwrap();
    assert!(codex.small, "one task is a small sample");
    // Mina reviewed Dalsu's task, which had a fix round: one review that found something.
    assert_eq!((r.reviews, r.found), (1, 1));
    assert_eq!(of(&tasks, "dalsu").tasks, 1);
    assert_eq!(of(&tasks, "nobody"), Record::default());
    let _ = std::fs::remove_dir_all(home);
}

/// Fewer than five tasks is a small sample: shown, never a reason to pick.
#[test]
fn a_small_sample_is_no_reason() {
    let home = home("small");
    let l = Ledger::open(&home);
    let place = home.join("proj");
    for n in 1..=4 {
        task(&l, &place, n, ("mina", "claude"), None, 0, true, "merged");
    }
    let r = of(&l.list().unwrap(), "mina");
    assert_eq!(r.tasks, 4);
    assert!(r.rows.iter().all(|row| row.small), "{r:?}");
    assert_eq!(reason(&r), None);
    task(&l, &place, 5, ("mina", "claude"), None, 1, true, "merged");
    let r = of(&l.list().unwrap(), "mina");
    assert_eq!(
        reason(&r).as_deref(),
        Some("4 of 5 Other tasks on Claude passed first review")
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn a_kind_is_what_most_changed_files_are() {
    let f = |v: &[&str]| kind_of(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(f(&[]), None);
    assert_eq!(
        f(&["web/src/a.tsx", "web/src/b.css", "crates/x.rs"]).as_deref(),
        Some("UI")
    );
    assert_eq!(f(&["crates/x.rs", "crates/y.rs"]).as_deref(), Some("Rust"));
    assert_eq!(
        f(&["web/tests/a.spec.ts", "crates/core/tests/b.rs"]).as_deref(),
        Some("Tests")
    );
    assert_eq!(f(&["docs/a.md"]).as_deref(), Some("Docs and strings"));
}

/// An agent cannot write its record: a seat counts only by the bot the core recorded from its own session record
/// (`seated_as`, which no request reaches); a seat named after a bot, or a task an agent closed, counts for no bot.
#[test]
fn an_agent_cannot_write_the_record() {
    let home = home("agent");
    let l = Ledger::open(&home);
    let place = home.join("proj");
    let (t, _) = l
        .make(&place, Some("lead"), "claims", &[], false, 1)
        .unwrap();
    l.seat_on(&t.id, "s1", "mina", None, 1, &|_| false).unwrap();
    l.close(&t.id, "merged", 2).unwrap();
    assert_eq!(of(&l.list().unwrap(), "mina"), Record::default());
    let _ = std::fs::remove_dir_all(home);
}

/// A bot's session used again on a later task keeps its earlier task in the record: a closed task keeps its seats.
#[test]
fn a_reused_session_keeps_its_earlier_tasks() {
    let home = home("reuse");
    let l = Ledger::open(&home);
    let place = home.join("proj");
    for n in 1..=2 {
        let (t, _) = l
            .make(&place, Some("lead"), &format!("task {n}"), &[], false, n)
            .unwrap();
        l.seat_on(&t.id, "same", "Builder", None, n, &|_| false)
            .unwrap();
        l.seated_as("same", Some("mina"), "claude").unwrap();
        l.close(&t.id, "merged", n).unwrap();
    }
    assert_eq!(of(&l.list().unwrap(), "mina").tasks, 2);
    let _ = std::fs::remove_dir_all(home);
}

/// A review counts for the seat that gave it: the last verdict's, or one that asked for changes. A seat of the bot
/// that gave no verdict counts nothing, and "found" is the bot's own verdict asking for changes, not another's.
#[test]
fn a_review_counts_for_the_seat_that_gave_it() {
    let home = home("reviews");
    let l = Ledger::open(&home);
    let place = home.join("proj");
    let review = |by: &str, pass| Review {
        revision: "x".into(),
        pass,
        note: String::new(),
        by: by.into(),
        name: "Reviewer".into(),
        at: 1,
        lead: false,
    };
    // (who sends it back, who passes it) per task; "ori" sits on every task as a reviewer.
    for (n, fix, pass) in [
        (1, None, "other"),
        (2, Some("ori"), "other"),
        (3, Some("other"), "ori"),
    ] {
        let (t, _) = l
            .make(&place, Some("lead"), &format!("task {n}"), &[], false, n)
            .unwrap();
        l.seat_on(&t.id, &format!("b{n}"), "Builder", None, n, &|_| false)
            .unwrap();
        for who in ["ori", "other"] {
            let s = format!("{who}{n}");
            l.seat_as(&t.id, &s, "Reviewer · tax", None, n, &|_| false, true, None)
                .unwrap();
            l.seated_as(&s, Some(who), "codex").unwrap();
        }
        if let Some(who) = fix {
            l.fixture_review(&t.id, review(&format!("{who}{n}"), false))
                .unwrap();
        }
        l.fixture_review(&t.id, review(&format!("{pass}{n}"), true))
            .unwrap();
    }
    let r = of(&l.list().unwrap(), "ori");
    assert_eq!((r.reviews, r.found), (2, 1), "{r:?}");
    let _ = std::fs::remove_dir_all(home);
}
