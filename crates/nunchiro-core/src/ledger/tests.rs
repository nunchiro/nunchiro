use super::*;

/// Ticket 1054 round 2 (Codex security look): a key, a colon and the secret on the next line is still masked.
#[test]
fn a_review_note_masks_a_secret_on_the_next_line() {
    let got = note("password:\ncorrect-horse-battery-staple");
    assert!(!got.contains("correct-horse"), "{got}");
    let got = note("token =\n  sk-ant-TEST0000000000abcdef\nmore");
    assert!(!got.contains("sk-ant-TEST"), "{got}");
}
#[test]
fn a_review_note_keeps_its_lines() {
    let text = "1. tax rounds down  \n2. no test for 0\n\nfix both";
    assert_eq!(
        note(text),
        "1. tax rounds down\n2. no test for 0\n\nfix both"
    );
}

/// Look 11-17 v5 item 4: a project whose lead's seat failed says so in the digest ("failed"), until a session of
/// that seat runs again.
#[test]
fn v5_4_the_digest_says_a_failed_lead() {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-digest-{}",
        crate::store::new_id().unwrap()
    ));
    let project = home.join("harbor");
    std::fs::create_dir_all(&project).unwrap();
    let project = std::fs::canonicalize(project).unwrap();
    let team = crate::team::Team::open(&home);
    let all = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "Lead".into(),
                job: "Leads.".into(),
                kind: crate::api::AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(project.clone()),
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let lead = all[0].id.clone();
    let row = |failed: bool, live: bool| {
        let mut f = crate::sessions::DigestFacts::default();
        if failed {
            f.seats_failed.insert(lead.clone());
        }
        if live {
            f.seats_live.insert(lead.clone());
        }
        digest(
            &[],
            vec![project.clone()],
            [(project.clone(), f)].into(),
            &team,
            0,
        )
        .remove(0)
        .lead_state
    };
    assert_eq!(row(false, false), None);
    assert_eq!(row(true, false).as_deref(), Some("failed"));
    assert_eq!(row(true, true), None, "a running seat session wins");
    // Look 11-17 v9 (Home S2-3): its folder removed, the project with a lead stays, as needing the user.
    std::fs::remove_dir_all(&project).unwrap();
    assert_eq!(row(false, false).as_deref(), Some("missing"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_session_that_waits_for_the_user_is_not_working() {
    // N2 (look 1117 v3)
    let working = crate::queue::Attention {
        working: true,
        ..Default::default()
    };
    assert!(working_now(true, &working, 0));
    assert!(!working_now(true, &working, 1), "a pending ask");
    let waiting = crate::queue::Attention {
        waiting: true,
        ..working.clone()
    };
    assert!(!working_now(true, &waiting, 0), "the agent waits");
    assert!(!working_now(false, &working, 0), "not running");
}

fn home(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("ledger-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}
fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
}

#[test]
fn a_task_asked_twice_is_one_task_and_survives_a_reopen() {
    let home = home("twice");
    let place = home.join("p");
    let (a, made) = Ledger::open(&home)
        .make(
            &place,
            Some("lead"),
            "  Add   tax() ",
            &["tests pass".into()],
            false,
            1,
        )
        .unwrap();
    assert!(made);
    assert_eq!((a.id.as_str(), a.title.as_str()), ("t1", "Add tax()"));
    // A new conversation asks again, in other letter case: the same task, nothing new.
    let (b, made) = Ledger::open(&home)
        .make(
            &place,
            Some("lead"),
            "add tax()",
            &["tests pass".into()],
            false,
            2,
        )
        .unwrap();
    assert!(!made);
    assert_eq!(b, a);
    // Another place has its own.
    let (c, made) = Ledger::open(&home)
        .make(&home.join("q"), None, "add tax()", &[], false, 3)
        .unwrap();
    assert!(made && c.id == "t2");
    // Closed: the title is free again.
    Ledger::open(&home).close("t1", "done", 4).unwrap();
    let (d, made) = Ledger::open(&home)
        .make(&place, Some("lead"), "Add tax()", &[], false, 5)
        .unwrap();
    assert!(made && d.id == "t3");
    assert_eq!(Ledger::open(&home).list().unwrap().len(), 3);
}

#[test]
fn one_writer_per_worktree_and_the_seat_follows_a_resume() {
    let home = home("writer");
    let (place, wt) = (home.join("p"), home.join("wt"));
    let l = Ledger::open(&home);
    let t = l.worktree_made(&place, "lead", &wt, "tax", 1).unwrap();
    assert!(t.auto && t.worktrees == [wt.clone()]);
    // A folder no task uses takes any start and records nothing.
    assert!(l.writer_free(&home.join("other"), |_| true).is_ok());
    assert!(
        l.seat(&home.join("other"), "s0", "x", 1, &|_| true)
            .unwrap()
            .is_none()
    );

    l.writer_free(&wt, |_| true).unwrap();
    l.seat(&wt, "s1", "lane-tax", 2, &|_| true)
        .unwrap()
        .unwrap();
    // A second builder while the first lives: refused with the words that name the first.
    let no = l.writer_free(&wt, |s| s == "s1").unwrap_err();
    assert!(no.contains("lane-tax") && no.contains("t1"), "{no}");
    // A reviewer is a seat whose launch does not write: it is never the second writer.
    let t = reader(&l, &wt, "s2", "Reviewer · tax", 3, &|_| true).unwrap();
    assert_eq!(
        t.seats
            .iter()
            .map(|s| (s.role.as_str(), s.writes))
            .collect::<Vec<_>>(),
        [("builder", true), ("reviewer", false)]
    );
    // The same start reported twice is one seat.
    let t = reader(&l, &wt, "s2", "Reviewer · tax", 3, &|_| true).unwrap();
    assert_eq!(t.seats.len(), 2);
    // The builder's run is resumed under a new id: still the one writer, now under that id.
    l.reseat(&["s1".into()], "s9", false).unwrap();
    assert!(l.writer_free(&wt, |s| s == "s9").is_err());
    // After one Codex look: a full task forgets its oldest ended seat, never a running one.
    for n in 0..SEATS_KEPT {
        reader(&l, &wt, &format!("r{n}"), "Reviewer · x", 5, &|s| {
            s == "s9"
        })
        .unwrap();
    }
    let t = l.of_worktree(&wt).unwrap().unwrap();
    assert_eq!(t.seats.len(), SEATS_KEPT);
    assert!(
        t.seats.iter().any(|s| s.session == "s9"),
        "the running writer stays"
    );
    assert!(l.writer_free(&wt, |s| s == "s9").is_err());
    assert!(
        reader(&l, &wt, "one-more", "Reviewer · x", 6, &|_| true).is_err(),
        "all running: no seat is dropped for a new one"
    );
    // The builder ended: the next builder is a new seat.
    l.writer_free(&wt, |_| false).unwrap();
    let t = l
        .seat(&wt, "s3", "lane-tax-2", 4, &|_| false)
        .unwrap()
        .unwrap();
    assert!(t.seats.iter().any(|s| s.session == "s3"));
}

/// Lead structure m5 F4: one writer per task, whatever worktree it sits in; a read-only seat is never held back, and an
/// ended writer frees the task. The rule has no switch.
#[test]
fn one_writer_per_task_across_its_worktrees() {
    let home = home("one-writer");
    let (place, w1, w2) = (home.join("p"), home.join("w1"), home.join("w2"));
    let l = Ledger::open(&home);
    let (t, _) = l.make(&place, Some("lead"), "keys", &[], false, 1).unwrap();
    for w in [&w1, &w2] {
        l.worktree_made(&place, "lead", w, "keys-lane", 1).unwrap();
        l.attach(&t.id, w, 2).unwrap();
    }
    l.seat(&w1, "s1", "Builder", 3, &|_| true).unwrap().unwrap();
    // A second writer in the task's other worktree: refused, naming the first and the way out.
    let no = l.writer_free(&w2, |s| s == "s1").unwrap_err();
    assert!(
        no.contains("already has a writer: Builder (s1)") && no.contains("One writer per task"),
        "{no}"
    );
    // The record refuses it too (a hand-started seat assigned to the task), and a reviewer is never refused. A name
    // that only starts like a reviewer's is a writer (`t97`): refused as well.
    assert!(l.seat(&w2, "s2", "Builder 2", 4, &|s| s == "s1").is_err());
    assert!(l.seat(&w2, "s2", "review-keys", 4, &|s| s == "s1").is_err());
    let r = reader(&l, &w2, "s3", "Reviewer · keys", 4, &|_| true).unwrap();
    assert_eq!(r.seats.iter().filter(|s| s.writes).count(), 1);
    // The writer ended: the next one may start.
    l.writer_free(&w2, |_| false).unwrap();
    l.seat(&w2, "s4", "Builder 3", 5, &|s| s == "s4").unwrap();
    // The room's refusal line is said at most once a minute for the same refusal.
    assert!(refusal_due("p\nsame refusal", 1_000));
    assert!(!refusal_due("p\nsame refusal", 30_000));
    assert!(refusal_due("p\nanother refusal", 30_000));
    assert!(refusal_due("p\nsame refusal", 70_000));
    // A task with no worktree is under the same rule.
    let (bare, _) = l.make(&place, Some("lead"), "docs", &[], false, 6).unwrap();
    l.seat_on(&bare.id, "b1", "Builder · docs", None, 6, &|_| true)
        .unwrap();
    assert!(
        l.seat_on(&bare.id, "b2", "Builder · docs", None, 7, &|_| true)
            .is_err()
    );
    l.seat_as(
        &bare.id,
        "b3",
        "Reviewer · docs",
        None,
        7,
        &|_| true,
        true,
        None,
    )
    .unwrap();
}

/// A read-only seat on the task of `wt`: only a read-only launch makes one (`t97`); `seat` records a writer.
fn reader(
    l: &Ledger,
    wt: &Path,
    s: &str,
    name: &str,
    now: u64,
    live: &dyn Fn(&str) -> bool,
) -> Result<Task, String> {
    let id = l.of_worktree(wt)?.ok_or("no task")?.id;
    l.seat_as(&id, s, name, Some(wt), now, live, true, None)
}

/// Review of the one-writer rule: a name never makes a seat read-only (only its launch does), and a resumed writer is
/// refused while its task has another live writer.
#[test]
fn a_seat_is_read_only_by_its_launch_and_a_resume_keeps_one_writer() {
    use crate::api::AgentKind;
    use crate::caps::{launched_read_only, read_only_args};
    assert!(launched_read_only(
        AgentKind::Claude,
        &read_only_args(AgentKind::Claude)
    ));
    assert!(!launched_read_only(AgentKind::Claude, &[]));
    // A Codex launch never makes a seat read-only: only the core's staffing of a Codex role that does not write does,
    assert!(read_only_args(AgentKind::Codex).is_empty());
    assert!(!launched_read_only(
        AgentKind::Codex,
        &["-s".into(), "read-only".into()]
    ));
    // Claude's restriction counts only as its first two arguments: after a `--` it is no option.
    let after_dashes: Vec<String> = [
        "--",
        "--disallowedTools",
        "Edit,Write,MultiEdit,NotebookEdit",
    ]
    .map(String::from)
    .into();
    assert!(!launched_read_only(AgentKind::Claude, &after_dashes));
    assert!(!launched_read_only(
        AgentKind::Claude,
        &["--disallowedTools".into(), "Edit".into()]
    ));
    let home = home("launch-ro");
    let place = home.join("p");
    let l = Ledger::open(&home);
    let (t, _) = l.make(&place, Some("lead"), "keys", &[], false, 1).unwrap();
    l.seat_as(&t.id, "b1", "Builder", None, 2, &|_| true, false, None)
        .unwrap();
    // A "review" name launched with no restriction is a second writer.
    assert!(
        l.seat_as(&t.id, "r1", "review-keys", None, 3, &|_| true, false, None)
            .is_err()
    );
    let t = l
        .seat_as(&t.id, "r2", "review-keys", None, 3, &|_| true, true, None)
        .unwrap();
    assert_eq!(t.seats.iter().filter(|s| s.writes).count(), 1);
    // b1 ended and b2 writes now: b1's resume is refused; with b2 ended it may take its seat back.
    l.seat_as(&t.id, "b2", "Builder", None, 4, &|s| s == "r2", false, None)
        .unwrap();
    let no = l
        .resume_free(&["b1".into()], &|s| s == "b2", false)
        .unwrap_err();
    assert!(
        no.contains("b2") && no.contains("One writer per task"),
        "{no}"
    );
    l.resume_free(&["b1".into()], &|_| false, false).unwrap();
    // A reviewer's resume launched read-only is never refused.
    l.resume_free(&["r2".into()], &|_| true, true).unwrap();
    // Resumed with no read-only launch (the window's Resume passes no args), the reviewer writes: refused while b2
    // writes, and once b2 ended its seat comes back as a writer.
    assert!(
        l.resume_free(&["r2".into()], &|s| s == "b2", false)
            .is_err()
    );
    l.resume_free(&["r2".into()], &|_| false, false).unwrap();
    l.reseat(&["r2".into()], "r3", false).unwrap();
    let t = l
        .list()
        .unwrap()
        .into_iter()
        .find(|x| x.id == t.id)
        .unwrap();
    assert!(t.seats.iter().any(|s| s.session == "r3" && s.writes));
    // A run whose every seat was read-only resumes read-only (`Sessions::spawn` puts its args back); a writer does not.
    l.seat_as(&t.id, "r4", "review-keys", None, 6, &|_| false, true, None)
        .unwrap();
    assert!(l.seats_read_only(&["r4".into()]).unwrap());
    assert!(!l.seats_read_only(&["r3".into()]).unwrap());
    assert!(!l.seats_read_only(&["nobody".into()]).unwrap());
}

#[test]
fn neither_the_legacy_place_cap_nor_the_start_budget_limits_live_seats() {
    let old: Place = serde_json::from_str(r#"{"way":"team","seats":"ask","cap":2}"#).unwrap();
    assert!(!serde_json::to_string(&old).unwrap().contains("cap"));
    let home = home("safety");
    let place = home.join("p");
    let l = Ledger::open(&home);
    let (t, _) = l.make(&place, Some("lead"), "many", &[], false, 1).unwrap();
    for n in 0..SAFETY_LIMIT - 1 {
        l.seat_as(
            &t.id,
            &format!("r{n}"),
            "Reviewer · many",
            None,
            2,
            &|_| true,
            true,
            None,
        )
        .unwrap();
    }
    let all = l.list().unwrap();
    let no_lead = |_: &str| None;
    // Past the old cap of 2, under the limit: no refusal.
    under_limit(&all, &place, &|_| true, &no_lead).unwrap();
    // A lead brings the live count to the start budget. Preflight still admits work.
    let lead = |_: &str| Some("lead-seat".to_string());
    under_limit(&all, &place, &|_| true, &lead).unwrap();
    // Ended seats do not count.
    under_limit(&all, &place, &|s| s == "lead-seat", &lead).unwrap();
}

#[test]
fn what_the_user_told_a_seat_is_kept_once() {
    let home = home("told");
    let (place, wt) = (home.join("p"), home.join("wt"));
    let l = Ledger::open(&home);
    l.worktree_made(&place, "lead", &wt, "tax", 1).unwrap();
    l.seat(&wt, "s1", "lane-tax", 2, &|_| true).unwrap();
    assert!(
        l.told(
            "s1",
            &wt,
            "lane-tax",
            "Use  integer cents,\nnot floats.",
            10
        )
        .unwrap()
    );
    // The same send reported by a second path, then really said again later.
    assert!(
        l.told("s1", &wt, "lane-tax", "Use integer cents, not floats.", 900)
            .unwrap()
    );
    assert!(
        l.told(
            "s1",
            &wt,
            "lane-tax",
            "Use integer cents, not floats.",
            60_000
        )
        .unwrap()
    );
    // A session that is no seat, in a folder no task uses: nothing to record.
    assert!(!l.told("zz", &home.join("other"), "x", "hello", 11).unwrap());
    // The user's own tab in the task's worktree counts for the task.
    assert!(
        l.told("mine", &wt, "my tab", "Also rename it.", 12)
            .unwrap()
    );
    let t = Ledger::open(&home).of_worktree(&wt).unwrap().unwrap();
    assert_eq!(
        t.told
            .iter()
            .map(|n| (n.at, n.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (10, "Use integer cents, not floats."),
            (60_000, "Use integer cents, not floats."),
            (12, "Also rename it."),
        ]
    );
}

#[test]
fn a_review_holds_for_one_revision_only() {
    let home = home("review");
    let wt = home.join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    git(&wt, &["init", "-q"]);
    std::fs::write(wt.join("a.txt"), "one\n").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-qm", "one"]);
    let l = Ledger::open(&home);
    let t = l
        .worktree_made(&home.join("p"), "lead", &wt, "tax", 1)
        .unwrap();
    l.seat(&wt, "s1", "lane-tax", 1, &|_| true).unwrap();
    reader(&l, &wt, "s2", "Reviewer · tax", 1, &|_| true).unwrap();
    let idle = |_: &str| SeatNow {
        live: true,
        state: "waiting",
    };
    let at = revision_of(&t).unwrap();
    assert_eq!(at.len(), 40, "a clean folder is its commit: {at}");
    assert_eq!(view(t.clone(), &idle, vec![], &at).state, "idle");
    let t = l
        .fixture_review(
            &t.id,
            Review {
                revision: at.clone(),
                pass: true,
                note: "ok".into(),
                by: "s2".into(),
                name: "review-tax".into(),
                at: 5,
                lead: false,
            },
        )
        .unwrap();
    let v = view(t.clone(), &idle, vec![], &revision_of(&t).unwrap());
    assert_eq!((v.state.as_str(), v.stale), ("approved", false));
    // An uncommitted edit after the approval: not approved any more.
    std::fs::write(wt.join("a.txt"), "two\n").unwrap();
    let dirty = revision_of(&t).unwrap();
    let v = view(t.clone(), &idle, vec![], &dirty);
    assert_eq!((v.state.as_str(), v.stale), ("review", true));
    // A second edit of the same file is a third revision, and so is a new untracked file.
    std::fs::write(wt.join("a.txt"), "three\n").unwrap();
    let dirty2 = revision_of(&t).unwrap();
    assert_ne!(dirty, dirty2);
    // An untracked file is in no merge: it changes nothing until it is added.
    std::fs::write(wt.join("new.txt"), "n\n").unwrap();
    assert_eq!(dirty2, revision_of(&t).unwrap());
    git(&wt, &["add", "new.txt"]);
    assert_ne!(dirty2, revision_of(&t).unwrap());
    // After one Codex look: an edit far past the first 64 KiB of a long file, and a changed binary file, are each a
    // new revision (the digest is of every changed file's whole content).
    let long = "line\n".repeat(40_000);
    std::fs::write(wt.join("long.txt"), format!("{long}end one\n")).unwrap();
    git(&wt, &["add", "long.txt"]);
    let far = revision_of(&t).unwrap();
    std::fs::write(wt.join("long.txt"), format!("{long}end two\n")).unwrap();
    assert_ne!(far, revision_of(&t).unwrap());
    std::fs::write(wt.join("blob.bin"), [0u8, 1, 2, 0, 255]).unwrap();
    git(&wt, &["add", "blob.bin"]);
    let bin = revision_of(&t).unwrap();
    std::fs::write(wt.join("blob.bin"), [0u8, 1, 3, 0, 255]).unwrap();
    assert_ne!(bin, revision_of(&t).unwrap());
    // Committed: still not what was reviewed.
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-qm", "two"]);
    assert!(view(t.clone(), &idle, vec![], &revision_of(&t).unwrap()).stale);
    // Back at the reviewed commit, the approval speaks again.
    git(&wt, &["reset", "-q", "--hard", "HEAD~1"]);
    assert_eq!(
        view(t.clone(), &idle, vec![], &revision_of(&t).unwrap()).state,
        "approved"
    );
    // A seat that waits for the user outranks every other word; a running reviewer reads "review".
    let asks = |s: &str| SeatNow {
        live: true,
        state: if s == "s1" { "permission" } else { "working" },
    };
    assert_eq!(view(t.clone(), &asks, vec![], &at).state, "needs");
    let reviewing = |s: &str| SeatNow {
        live: true,
        state: if s == "s2" { "working" } else { "waiting" },
    };
    assert_eq!(view(t.clone(), &reviewing, vec![], &at).state, "review");
    // An open ask of a seat (a Builder's question sent to its lead) reads "asked" while no other seat works; a
    // working one still reads its work.
    let ask = |from: &str| vec![(from.to_string(), "Builder → Lead: one or two?".to_string())];
    assert_eq!(view(t.clone(), &idle, ask("s9"), &at).state, "asked");
    assert_eq!(view(t.clone(), &reviewing, ask("s9"), &at).state, "review");
    // N14-S3-3: an asking seat whose agent ended (quit in its shell, no `lost` event) waits no more.
    assert_ne!(
        view(t.clone(), &|_: &str| SeatNow::default(), ask("s1"), &at).state,
        "asked"
    );
    // Look v10 Home S2-3: the asking seat itself runs a command while it waits (`ask --wait`): still "asked".
    let waits_in_turn = |s: &str| SeatNow {
        live: true,
        state: if s == "s1" { "working" } else { "waiting" },
    };
    let asked = view(t.clone(), &waits_in_turn, ask("s1"), &at);
    assert_eq!(
        (asked.state.as_str(), asked.asking),
        ("asked", vec!["s1".to_string()])
    );
    // A worktree that cannot be read has no revision: nothing binds to it and no review holds for it.
    let lost = Task {
        worktrees: vec![home.join("nowhere")],
        ..t.clone()
    };
    assert_eq!(revision_of(&lost), None);
    // A second worktree joins: the review never saw it, so it is gone.
    let t = l.attach(&t.id, &home.join("wt2"), 9).unwrap();
    assert!(t.review.is_none() && t.worktrees.len() == 2);
}

#[test]
fn worktrees_come_and_go() {
    let home = home("gone");
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q"]);
    git(&place, &["commit", "--allow-empty", "-qm", "base"]);
    for name in ["w2", "w4"] {
        git(
            &place,
            &[
                "worktree",
                "add",
                "--detach",
                home.join(name).to_str().unwrap(),
            ],
        );
    }
    let l = Ledger::open(&home);
    // A named task takes the worktree of the same name; the worktree's own unnamed task never appears.
    let (named, _) = l
        .make(&place, Some("lead"), "tax", &["cents".into()], false, 1)
        .unwrap();
    let t = l
        .worktree_made(&place, "lead", &home.join("w1"), "Tax", 2)
        .unwrap();
    assert_eq!((t.id.as_str(), t.auto), (named.id.as_str(), false));
    // An unnamed one, then moved to the named task with its seat and what was told there.
    let u = l
        .worktree_made(&place, "lead", &home.join("w2"), "tax-ui", 3)
        .unwrap();
    assert!(u.auto && u.id != named.id);
    l.seat(&home.join("w2"), "s5", "lane-ui", 3, &|_| true)
        .unwrap();
    l.told("s5", &home.join("w2"), "lane-ui", "Dark mode too.", 4)
        .unwrap();
    let t = l.attach(&named.id, &home.join("w2"), 5).unwrap();
    assert_eq!(t.worktrees.len(), 2);
    assert_eq!((t.seats.len(), t.told.len()), (1, 1));
    assert!(
        l.list().unwrap().iter().all(|x| x.id != u.id),
        "the emptied unnamed task is deleted"
    );
    // One worktree merges and goes: the task stays open for the other. The last one, unmerged: a named task stays
    // open with no worktree. Merged: closed.
    l.worktree_gone(&home.join("w1"), Some(true), 6).unwrap();
    assert!(l.of_worktree(&home.join("w2")).unwrap().is_some());
    l.worktree_gone(&home.join("w2"), Some(false), 7).unwrap();
    let t = l
        .list()
        .unwrap()
        .into_iter()
        .find(|x| x.id == named.id)
        .unwrap();
    assert!(t.closed.is_none() && t.worktrees.is_empty());
    // An unverified departure keeps the unnamed task. A clean take-back can delete it.
    let a = l
        .worktree_made(&place, "lead", &home.join("w3"), "docs", 8)
        .unwrap();
    l.worktree_gone(&home.join("w3"), Some(false), 9).unwrap();
    let a = l
        .list()
        .unwrap()
        .into_iter()
        .find(|x| x.id == a.id)
        .unwrap();
    assert!(a.closed.is_none());
    // N14-S3-2: closed as merged (by `task list`) before its folder went: the folder still leaves the task.
    let m = l
        .worktree_made(&place, "lead", &home.join("w6"), "merged-first", 10)
        .unwrap();
    l.close(&m.id, "merged", 10).unwrap();
    l.worktree_gone(&home.join("w6"), Some(true), 10).unwrap();
    let m = l
        .list()
        .unwrap()
        .into_iter()
        .find(|x| x.id == m.id)
        .unwrap();
    assert!(m.worktrees.is_empty() && m.closed.unwrap().how == "merged");
    let b = l
        .worktree_made(&place, "lead", &home.join("w4"), "spike", 10)
        .unwrap();
    l.worktree_taken(&home.join("w4"), 11).unwrap();
    assert!(l.list().unwrap().iter().all(|x| x.id != b.id));
    // An unnamed task dropped before anyone sat on it leaves no row; a named one stays as "dropped".
    let c = l
        .worktree_made(&place, "lead", &home.join("w5"), "lane-api", 12)
        .unwrap();
    assert_eq!(
        l.close(&c.id, "dropped", 13).unwrap().closed.unwrap().how,
        "dropped"
    );
    assert!(l.list().unwrap().iter().all(|x| x.id != c.id));
    let (d, _) = l
        .make(&place, Some("lead"), "a named task", &[], false, 14)
        .unwrap();
    l.close(&d.id, "dropped", 15).unwrap();
    assert!(l.list().unwrap().iter().any(|x| x.id == d.id));
}

/// Changing "Task work: ask me" or "Into main: ask me" clears a no-card yes the old rules gave; the user's own yes on a
/// card stays.
#[test]
fn a_merge_rule_change_clears_the_no_card_yes_only() {
    let home = home("mergerules");
    let place = home.join("p");
    let l = Ledger::open(&home);
    let (a, _) = l.make(&place, Some("lead"), "a", &[], false, 1).unwrap();
    let (b, _) = l.make(&place, Some("lead"), "b", &[], false, 1).unwrap();
    l.merge_granted(&a.id, "abc", "main", false, &l.place(&place), 2)
        .unwrap();
    l.merge_ok(&b.id, "def", 2).unwrap();
    let merge = |id: &str| {
        l.list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
            .merge
    };
    l.set_ask_merge(&place, false).unwrap();
    assert!(merge(&a.id).is_some(), "no change, nothing cleared");
    l.set_ask_merge(&place, true).unwrap();
    assert!(merge(&a.id).is_none(), "the rules' yes went");
    assert!(merge(&b.id).is_some(), "the user's card yes stays");
    // Read before a change of the rules, a yes is not stored after it.
    let before = l.place(&place);
    l.set_ask_merge(&place, false).unwrap();
    let e = l
        .merge_granted(&a.id, "abc", "main", false, &before, 3)
        .unwrap_err();
    assert!(e.contains("merge rules changed"), "{e}");
    assert!(merge(&a.id).is_none());
    l.merge_granted(&a.id, "abc", "main", false, &l.place(&place), 3)
        .unwrap();
    l.set_rule(&place, |p| {
        p.ask_main = !p.ask_main;
        Ok(())
    })
    .unwrap();
    assert!(merge(&a.id).is_none());
}

#[test]
fn a_task_is_in_the_project_once_its_approved_commit_is() {
    let home = home("inproject");
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q", "-b", "main"]);
    std::fs::write(place.join("a.txt"), "one\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "one"]);
    let wt = home.join("wt");
    git(
        &place,
        &["worktree", "add", "-q", "-b", "lane", wt.to_str().unwrap()],
    );
    std::fs::write(wt.join("b.txt"), "two\n").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-qm", "two"]);
    let l = Ledger::open(&home);
    let t = l.worktree_made(&place, "lead", &wt, "tax", 1).unwrap();
    let at = revision_of(&t).unwrap();
    let review = |revision: &str| Review {
        pass: true,
        revision: revision.into(),
        by: "user".into(),
        name: "Owner".into(),
        note: String::new(),
        at: 2,
        lead: false,
    };
    let t = l.fixture_review(&t.id, review(&at)).unwrap();
    assert!(!in_project(&t), "no yes from the user yet");
    let t = l.merge_ok(&t.id, &at, 3).unwrap();
    assert!(!in_project(&t), "approved, not merged yet");
    git(&place, &["merge", "-q", "lane"]);
    assert!(
        in_project(&t),
        "the approved commit is in the project's checkout"
    );
    // An edit after the yes: the files are no longer the approved ones.
    std::fs::write(wt.join("b.txt"), "three\n").unwrap();
    assert!(!in_project(&t));
}

/// A goal run's end reads only reviewed merges since its start: a yes keeps the commit it let merge (a no takes it
/// back), a plain or squash merge of it or a fast-forward to it passes, and a commit by hand, an edited merge or an edited
/// squash is named.
#[test]
fn a_goal_run_ends_only_on_merges_a_yes_let_in() {
    let home = home("goalreviewed");
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q", "-b", "main"]);
    std::fs::write(place.join("a.txt"), "one\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "one"]);
    let head = |dir: &Path| {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    let base = head(&place);
    let wt = home.join("wt");
    git(
        &place,
        &["worktree", "add", "-q", "-b", "lane", wt.to_str().unwrap()],
    );
    std::fs::write(wt.join("b.txt"), "two\n").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-qm", "two"]);
    let l = Ledger::open(&home);
    let t = l.worktree_made(&place, "lead", &wt, "tax", 1).unwrap();
    let at = revision_of(&t).unwrap();
    // As the goal run reads them: for the branch the checkout is on (main), at its tip.
    let granted = || ops::granted_of(&l, &place, &head(&place)).unwrap();
    l.merge_ok(&t.id, &at, 3).unwrap();
    l.merge_no(&t.id, 4).unwrap();
    assert!(granted().is_empty(), "a no takes the yes back");
    l.merge_granted(&t.id, &at, "main", false, &l.place(&place), 5)
        .unwrap();
    assert_eq!(granted(), std::slice::from_ref(&at));
    git(&place, &["merge", "-q", "--no-ff", "--no-edit", "lane"]);
    goal::reviewed(&place, Some(&base), "HEAD", &granted(), false).unwrap();
    assert!(
        goal::reviewed(&place, None, "HEAD", &granted(), false).is_err(),
        "no start commit kept"
    );
    // A commit by hand on top is named.
    std::fs::write(place.join("c.txt"), "by hand\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "by hand"]);
    // Read up to a recorded commit, the listing leaves out what came after it.
    let merged = head(&place);
    let before = goal::unreviewed(&place, &base, &format!("{merged}~1"), &granted()).unwrap();
    assert!(before.is_empty(), "{before:?}");
    let e = goal::reviewed(&place, Some(&base), "HEAD", &granted(), false).unwrap_err();
    assert!(
        e.contains("by hand") && e.contains("The user can end it (`nunchiro task direction-drop`)"),
        "{e}"
    );
    // A merge of the granted commit that changes more than the merge would is not reviewed work either.
    git(&place, &["reset", "-q", "--hard", "HEAD~2"]);
    git(&place, &["merge", "-q", "--no-ff", "--no-commit", "lane"]);
    std::fs::write(place.join("a.txt"), "edited in the merge\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "evil merge"]);
    let e = goal::reviewed(&place, Some(&base), "HEAD", &granted(), false).unwrap_err();
    assert!(e.contains("evil merge"), "{e}");
    // A squash merge of the granted commit (as a pull request host makes) is the same reviewed work; a fast-forward to
    // it too.
    git(&place, &["reset", "-q", "--hard", &base]);
    git(&place, &["merge", "-q", "--squash", "lane"]);
    git(&place, &["commit", "-qm", "squashed"]);
    goal::reviewed(&place, Some(&base), "HEAD", &granted(), false).unwrap();
    git(&place, &["reset", "-q", "--hard", &base]);
    git(&place, &["merge", "-q", "--ff-only", "lane"]);
    goal::reviewed(&place, Some(&base), "HEAD", &granted(), false).unwrap();
    // A squash that changed one more line is not.
    git(&place, &["reset", "-q", "--hard", &base]);
    git(&place, &["merge", "-q", "--squash", "lane"]);
    std::fs::write(place.join("b.txt"), "two\nand one more\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "squashed and edited"]);
    let e = goal::reviewed(&place, Some(&base), "HEAD", &granted(), false).unwrap_err();
    assert!(e.contains("squashed and edited"), "{e}");
}

/// A no-card yes of the user's rules is for one branch: its commit merged into another branch is no reviewed work
/// there. "Task work: ask me" is off by default, so a yes for the working branch has no judge behind it, and a goal run
/// on main must not end on it. The user's own yes on a card names no branch and counts on any.
#[test]
fn a_yes_for_the_working_branch_is_no_reviewed_work_on_main() {
    let home = home("goalbranch");
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q", "-b", "main"]);
    std::fs::write(place.join("a.txt"), "one\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "one"]);
    let head = |dir: &Path| {
        let o = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    let base = head(&place);
    git(&place, &["branch", "work"]);
    let wt = home.join("wt");
    git(
        &place,
        &["worktree", "add", "-q", "-b", "lane", wt.to_str().unwrap()],
    );
    std::fs::write(wt.join("b.txt"), "two\n").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-qm", "two"]);
    let l = Ledger::open(&home);
    let t = l.worktree_made(&place, "lead", &wt, "tax", 1).unwrap();
    let at = revision_of(&t).unwrap();
    let reviewed = |tip: &str| {
        let granted = ops::granted_of(&l, &place, tip).unwrap();
        goal::reviewed(&place, Some(&base), tip, &granted, false)
    };
    // The rules' yes for the working branch (no judge ran), and the commit merged into main instead.
    l.merge_granted(&t.id, &at, "work", false, &l.place(&place), 2)
        .unwrap();
    git(
        &place,
        &["merge", "-q", "--no-ff", "-m", "into main", "lane"],
    );
    let e = reviewed(&head(&place))
        .expect_err("a yes for the working branch let a merge into main count as reviewed work");
    assert!(e.contains("into main"), "{e}");
    // On the branch the yes named it is reviewed work.
    git(&place, &["checkout", "-q", "work"]);
    git(
        &place,
        &["merge", "-q", "--no-ff", "-m", "into work", "lane"],
    );
    let on_work = head(&place);
    reviewed(&on_work).unwrap();
    // A tip that is not the checked-out branch's (the checkout moved since the tip was read): no rules' yes counts.
    git(&place, &["checkout", "-q", "main"]);
    assert_eq!(
        ops::granted_of(&l, &place, &on_work).unwrap(),
        Vec::<String>::new()
    );
    // The user names that branch the default one: the yes it got as a working branch, with no judge, counts no more.
    git(&place, &["checkout", "-q", "work"]);
    l.set_rule(&place, |p| ops::rule(p, "default-branch", "work", None))
        .unwrap();
    assert_eq!(
        ops::granted_of(&l, &place, &on_work).unwrap(),
        Vec::<String>::new()
    );
    git(&place, &["checkout", "-q", "main"]);
    // The user's own yes on a card names no branch: the same commit is reviewed work on main too.
    l.merge_ok(&t.id, &at, 3).unwrap();
    reviewed(&head(&place)).unwrap();
}

fn task_without_package() -> Task {
    Task {
        said: vec![],
        id: "t3".into(),
        place: "/p".into(),
        title: "Tax in cents".into(),
        accept: vec!["tests pass".into()],
        lead: None,
        auto: false,
        worktrees: vec!["/p/w".into()],
        seats: vec![Seat {
            session: "s1".into(),
            name: "Builder · tax".into(),
            role: "builder".into(),
            writes: true,
            briefed: true,
            worktree: None,
            at: 1,
            bot: None,
            family: None,
            kind: None,
            follows: None,
            brief_delivery: None,
            briefed_by: None,
            keep_open: false,
            caps: None,
            route: None,
            verdict: None,
        }],
        told: vec![],
        departure: None,
        checkout_base: None,
        protected_seen: None,
        proof_lines: None,
        auto_risk: Default::default(),
        review: Some(Review {
            revision: "r".into(),
            pass: true,
            note: "fine\nsecond".into(),
            by: "user".into(),
            name: "Reviewer · tax".into(),
            at: 2,
            lead: false,
        }),
        lines: CardLines::default(),
        notes: vec![],
        learned: vec![],
        merge: None,
        granted: vec![],
        granted_into: vec![],
        writer_facts: vec![],
        staffing: vec![],
        staff_receipt: None,
        closed: None,
        stall: None,
        advance: Advance::default(),
        after: vec![],
        ordered: None,
        released: vec![],
        created: 1,
        updated: 2,
        fixes: 0,
        fixers: vec![],
        kind: None,
        parent: None,
        links: vec![],
        signal: None,
        wait: None,
        ask: None,
        custody: Custody::default(),
        receipt: None,
        watch: Watch::default(),
        column: None,
        pin: None,
        seq: 0,
        idea_sync_seq: None,
        request_id: None,
        history: vec![],
        ever_code: false,
        policy: vec![],
        replacing: None,
        skills: vec![],
        work: None,
        result: None,
        ready: None,
    }
}

/// Ticket 1095: a task with no package prints what it printed before the package existed, in \`show\` and \`list\`.
#[test]
fn a_task_with_no_package_prints_as_before() {
    let v = view(task_without_package(), &|_| SeatNow::default(), vec![], "r");
    let before = "t3 [approved] Tax in cents\n  accept: tests pass\n  worktree: /p/w\n  seat: builder · Builder · tax (s1, ended)\n  review by Reviewer · tax: pass: fine\n    second\n";
    assert_eq!(lines(&v, true), before);
    let shown = View {
        package: Some(package::Package::default()),
        ..v.clone()
    };
    assert_eq!(lines(&shown, true), before);
    assert!(!serde_json::to_string(&v).unwrap().contains("package"));
    // A package shows in \`show\` only, never in the list's rows.
    let mut p = package::Package::default();
    package::keep_brief(&mut p, "s1", "Builder · tax", "Read BRIEF.md", 1).unwrap();
    let filled = View {
        package: Some(p),
        ..v.clone()
    };
    assert_eq!(lines(&filled, false), lines(&v, false));
    assert!(lines(&filled, true).ends_with(
            "  package:\n    brief to Builder · tax (13 bytes): Read BRIEF.md (the whole text: nunchiro task show t3 --json)\n"
        ));
}

/// Ticket 1095 threat 5: a ledger from before the package loads as it was, and a package never writes into it.
#[test]
fn an_old_ledger_loads_unchanged_and_packages_stay_out_of_it() {
    let home = home("old-store");
    let old = r#"{
  "version": 1,
  "next": 3,
  "tasks": [
    {"id": "t1", "place": "/p", "title": "Old one", "accept": ["works"], "seats": [{"session": "s1", "name": "Builder · old", "role": "builder", "writes": true, "at": 1}], "created": 1, "updated": 1},
    {"id": "t2", "place": "/p", "title": "Old two", "closed": {"at": 3, "how": "done"}, "created": 2, "updated": 3}
  ],
  "places": {"/p": {"way": "strict", "seats": "ask"}}
}"#;
    std::fs::write(home.join("ledger.json"), old).unwrap();
    let l = Ledger::open(&home);
    let tasks = l.list().unwrap();
    assert_eq!(
        tasks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        ["t1", "t2"]
    );
    assert_eq!(tasks[0].seats[0].name, "Builder · old");
    assert_eq!(l.place(Path::new("/p")).way, "strict");
    let stored = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
    // The additions are the two markers. The place gets no `profile`: only a version with work modes added one. Such a
    // version reads a file with the markers and no `profile` as `interactive`, so nothing starts by itself there.
    let mut migrated = stored(old);
    migrated["classic_migrated"] = true.into();
    migrated["defaults_v3_migrated"] = true.into();
    assert_eq!(
        stored(&serde_json::to_string(&l.read().unwrap()).unwrap()),
        migrated,
        "read and written back, nothing else is added or lost"
    );
    // A package and a brief go to their own file; ledger.json stays byte for byte.
    let packages = Packages::open(&home);
    packages
        .change("t1", |p| {
            package::apply(
                p,
                &home,
                "background",
                "why",
                &Default::default(),
                "Lead · Main",
                true,
                4,
            )
        })
        .unwrap();
    let sent = l.brief("t1", "s1", "Read BRIEF.md", 5).unwrap();
    assert!(sent.contains("Background, the lead's words") && sent.ends_with("\nRead BRIEF.md"));
    assert!(
        l.brief("t1", "nobody", "x", 5)
            .unwrap_err()
            .contains("no seat")
    );
    assert!(
        l.brief("t2", "s1", "x", 5)
            .unwrap_err()
            .contains("no open task")
    );
    assert_eq!(
        std::fs::read_to_string(home.join("ledger.json")).unwrap(),
        old
    );
    // A ledger write after that holds no package either; the package is still there after done.
    l.close("t1", "done", 6).unwrap();
    assert!(
        !std::fs::read_to_string(home.join("ledger.json"))
            .unwrap()
            .contains("package")
    );
    let p = packages.get("t1").unwrap();
    assert_eq!(
        (p.background.unwrap().text, p.briefs.len()),
        ("why".to_string(), 1)
    );
    let _ = std::fs::remove_dir_all(home);
}

/// Ticket 1095: a task the core made and dropped unused leaves no row, unless its lead filled a package.
#[test]
fn a_dropped_auto_task_with_a_package_keeps_its_row() {
    let home = home("auto-package");
    let l = Ledger::open(&home);
    let (a, _) = l.make(&home, None, "wt-a", &[], true, 1).unwrap();
    let (b, _) = l.make(&home, None, "wt-b", &[], true, 1).unwrap();
    Packages::open(&home)
        .change(&b.id, |p| {
            package::apply(p, &home, "see", "a line", &Default::default(), "L", true, 1)
        })
        .unwrap();
    l.close(&a.id, "dropped", 2).unwrap();
    l.close(&b.id, "dropped", 2).unwrap();
    let ids: Vec<String> = l.list().unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(ids, [b.id]);
    let _ = std::fs::remove_dir_all(home);
}

/// Task dependencies: a ledger in which a task waits for another opens in a build that does not know the field (this
/// test was first run on the build before it), and a ledger with no dependency is written byte for byte as before.
#[test]
fn a_ledger_with_after_opens_and_one_without_is_written_as_before() {
    let home = home("after-compat");
    let newer = r#"{
  "version": 1,
  "next": 3,
  "tasks": [
    {"id": "t1", "place": "/p", "title": "a", "created": 1, "updated": 1},
    {"id": "t2", "place": "/p", "title": "b", "after": ["t1"], "created": 2, "updated": 2}
  ]
}"#;
    std::fs::write(home.join("ledger.json"), newer).unwrap();
    let l = Ledger::open(&home);
    assert_eq!(l.list().unwrap().len(), 2, "it opens with no error");
    let _ = std::fs::remove_dir_all(&home);

    let home = self::home("after-bytes");
    let l = Ledger::open(&home);
    let place = Path::new("/p");
    l.make(place, Some("lead"), "a", &["works".into()], false, 1)
        .unwrap();
    l.make(place, None, "b", &[], false, 2).unwrap();
    l.seat_on("t1", "s1", "Builder · a", None, 3, &|_| true)
        .unwrap();
    l.close("t2", "done", 4).unwrap();
    let file = std::fs::read_to_string(home.join("ledger.json")).unwrap();
    assert_eq!(
        file,
        include_str!("../../tests/fixtures/ledger/no-after.json")
    );
    let _ = std::fs::remove_dir_all(home);
}

/// A blocker that closes as merged or done holds its waiter no more; one dropped still shows, with its word.
#[test]
fn a_task_waits_until_its_blocker_lands() {
    let home = home("after-lands");
    let l = Ledger::open(&home);
    let p = Path::new("/p");
    for title in ["a", "b", "c"] {
        l.make(p, None, title, &[], false, 1).unwrap();
    }
    l.set_after(
        "t3",
        &["t1".into(), "t2".into(), "t1".into()],
        "Lead · x",
        2,
    )
    .unwrap();
    let waits = |l: &Ledger| {
        let all = l.list().unwrap();
        let c = all.iter().find(|t| t.id == "t3").unwrap();
        let b = blockers(c, &all);
        (
            b.into_iter().map(|b| (b.id, b.stage)).collect::<Vec<_>>(),
            waiters(&all[0], &all),
        )
    };
    assert_eq!(
        waits(&l),
        (
            vec![("t1".into(), "plan".into()), ("t2".into(), "plan".into())],
            1
        )
    );
    l.close("t1", "merged", 3).unwrap();
    l.close("t2", "dropped", 3).unwrap();
    assert_eq!(waits(&l), (vec![("t2".into(), "dropped".into())], 0));
    assert_eq!(
        l.list().unwrap()[2].ordered.as_ref().unwrap().by,
        "Lead · x"
    );
    let _ = std::fs::remove_dir_all(home);
}

/// Task dependencies: an automatic task others wait for is never deleted unseen (its worktree taken back, or dropped
/// empty): it closes as dropped, so its waiters ask instead of starting as if it had landed.
#[test]
fn an_automatic_blocker_that_goes_leaves_its_waiter_asking() {
    let home = home("after-auto");
    let l = Ledger::open(&home);
    let p = home.as_path();
    git(p, &["init", "-q"]);
    git(p, &["commit", "--allow-empty", "-qm", "base"]);
    let wt = home.join("wt");
    git(p, &["worktree", "add", "--detach", wt.to_str().unwrap()]);
    let a = l.worktree_made(p, "lead", &wt, "wt-a", 1).unwrap();
    let (b, _) = l.make(p, Some("lead"), "b", &[], false, 1).unwrap();
    l.set_after(&b.id, std::slice::from_ref(&a.id), "x", 2)
        .unwrap();
    l.worktree_taken(&wt, 3).unwrap();
    let all = l.list().unwrap();
    let got = blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all);
    assert_eq!(got.len(), 1, "{all:?}");
    assert!(got[0].dropped);
    // Dropped by hand while empty: the same.
    let (c, _) = l.make(p, None, "wt-c", &[], true, 4).unwrap();
    let (d, _) = l.make(p, Some("lead"), "d", &[], false, 4).unwrap();
    l.set_after(&d.id, std::slice::from_ref(&c.id), "x", 5)
        .unwrap();
    l.close(&c.id, "dropped", 6).unwrap();
    let all = l.list().unwrap();
    assert!(blockers(all.iter().find(|t| t.id == d.id).unwrap(), &all)[0].dropped);
    let _ = std::fs::remove_dir_all(home);
}

/// A scratch repository on `trunk` with one commit, `lead-work` beside it, and its git.
fn two_branches(name: &str) -> (PathBuf, PathBuf) {
    let home = home(name);
    let repo = home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "trunk"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
    git(&repo, &["branch", "lead-work"]);
    (home, repo)
}

fn on_default(branch: &str) -> Option<(String, bool)> {
    Some((branch.to_string(), true))
}

fn on_working(branch: &str) -> Option<(String, bool)> {
    Some((branch.to_string(), false))
}

/// Only the default branch the user named lets another branch be a working branch. With none named, or a name that is
/// no branch any more, whatever is checked out counts as the default one (so the card stays). `main` and `master`
/// always do. A detached HEAD is no branch at all.
#[test]
fn a_working_branch_needs_the_default_branch_the_user_named() {
    let (home, repo) = two_branches("default-branch");
    let on = |named: Option<&str>| ops::checkout_branch(&repo, named);
    assert_eq!(on(None), on_default("trunk"), "nothing names the default");
    assert_eq!(on(Some("trunk")), on_default("trunk"));
    git(&repo, &["checkout", "-q", "lead-work"]);
    assert_eq!(
        on(None),
        on_default("lead-work"),
        "in doubt: the card stays"
    );
    assert_eq!(on(Some("trunk")), on_working("lead-work"));
    git(&repo, &["branch", "-q", "master"]);
    git(&repo, &["checkout", "-q", "master"]);
    assert_eq!(on(Some("trunk")), on_default("master"));
    git(&repo, &["checkout", "-q", "lead-work"]);
    git(&repo, &["branch", "-q", "-m", "trunk", "primary"]);
    assert_eq!(
        on(Some("trunk")),
        on_default("lead-work"),
        "a renamed default"
    );
    git(&repo, &["checkout", "-q", "--detach"]);
    assert_eq!(on(None), None);
    assert_eq!(on(Some("primary")), None);
    let _ = std::fs::remove_dir_all(home);
}

/// A tag named like the default branch fools no reading of it: git shortens such a branch to `heads/trunk`, and
/// resolves `refs/heads/trunk` to a tag of that whole name once the branch is gone.
#[test]
fn a_tag_named_like_the_default_branch_changes_nothing() {
    let (home, repo) = two_branches("default-tag");
    git(&repo, &["tag", "trunk"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_default("trunk")
    );
    git(&repo, &["checkout", "-q", "lead-work"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_working("lead-work")
    );
    git(&repo, &["branch", "-q", "-D", "trunk"]);
    git(&repo, &["tag", "refs/heads/trunk"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_default("lead-work"),
        "a tag is no branch: the named default is gone"
    );
    let _ = std::fs::remove_dir_all(home);
}

/// `origin/HEAD` is a ref any session can write: it adds a branch that counts as the default one and takes none away.
#[test]
fn origin_head_never_outranks_the_users_default_branch() {
    let (home, repo) = two_branches("default-origin");
    let points = |branch: &str| {
        let to = format!("refs/remotes/origin/{branch}");
        git(&repo, &["update-ref", &to, "HEAD"]);
        git(&repo, &["symbolic-ref", "refs/remotes/origin/HEAD", &to]);
    };
    points("elsewhere");
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_default("trunk")
    );
    assert_eq!(ops::checkout_branch(&repo, None), on_default("trunk"));
    git(&repo, &["checkout", "-q", "lead-work"]);
    assert_eq!(
        ops::checkout_branch(&repo, None),
        on_default("lead-work"),
        "origin/HEAD alone makes no working branch"
    );
    points("lead-work");
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_default("lead-work")
    );
    let _ = std::fs::remove_dir_all(home);
}

/// The repository's `init.defaultBranch` is a session's to write: the same rule.
#[test]
fn a_configured_default_branch_exempts_no_branch() {
    let (home, repo) = two_branches("default-config");
    git(&repo, &["config", "init.defaultBranch", "lead-work"]);
    assert_eq!(
        ops::checkout_branch(&repo, None),
        on_default("trunk"),
        "a configured name makes no other branch a working branch"
    );
    git(&repo, &["checkout", "-q", "lead-work"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_default("lead-work")
    );
    git(&repo, &["config", "init.defaultBranch", "absent"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("trunk")),
        on_working("lead-work")
    );
    let _ = std::fs::remove_dir_all(home);
}

/// NT-06: case-only aliases of a default branch (`Develop` when `develop` is named, `Main`/`Master`, or a
/// case-variant of `origin/HEAD` / `init.defaultBranch`) must still count as the default branch on macOS.
#[test]
fn case_only_default_branch_aliases_count_as_default() {
    let (home, repo) = two_branches("default-case");
    // Rename `trunk` -> `develop` and check out a case-only alias `Develop` (symbolic HEAD pointing to
    // refs/heads/Develop, which on case-insensitive APFS aliases refs/heads/develop).
    git(&repo, &["branch", "-q", "-m", "trunk", "develop"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/Develop"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("develop")),
        on_default("Develop"),
        "case-only alias of named default branch must stay default"
    );
    // `Main` / `Master` case variants always count as default_by_name.
    git(&repo, &["checkout", "-q", "lead-work"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/Main"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("develop")),
        on_default("Main"),
        "Main must match default_by_name case-insensitively"
    );
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/Master"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("develop")),
        on_default("Master"),
        "Master must match default_by_name case-insensitively"
    );
    // `origin/HEAD` and `init.defaultBranch` case variants also stay default.
    git(&repo, &["checkout", "-q", "lead-work"]);
    git(&repo, &["config", "init.defaultBranch", "Lead-Work"]);
    assert_eq!(
        ops::checkout_branch(&repo, Some("develop")),
        on_default("lead-work"),
        "init.defaultBranch must match case-insensitively"
    );
    git(&repo, &["config", "--unset", "init.defaultBranch"]);
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/Lead-Work", "HEAD"],
    );
    git(
        &repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/Lead-Work",
        ],
    );
    assert_eq!(
        ops::checkout_branch(&repo, Some("develop")),
        on_default("lead-work"),
        "origin/HEAD must match case-insensitively"
    );
    let _ = std::fs::remove_dir_all(home);
}

/// The user's merge rules: reviewed task work merges into the coordinator's working branch with no card unless "Task
/// work: ask me" is on (off by default); into the default branch only after the user's card unless "Into main: ask me"
/// is off (on by default), and then a repository with a remote goes through a pull request, never a direct push.
#[test]
fn task_work_merges_by_the_users_two_merge_rules() {
    let home = home("merge-working");
    let repo = home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "first",
    ]);
    assert_eq!(
        ops::working_branch(&repo, Some("main")),
        None,
        "main is never a working branch"
    );
    git(&["checkout", "-q", "-b", "lead-work"]);
    assert_eq!(
        ops::working_branch(&repo, Some("main")).as_deref(),
        Some("lead-work")
    );
    git(&["checkout", "-q", "--detach"]);
    assert_eq!(
        ops::working_branch(&repo, Some("main")),
        None,
        "no branch checked out"
    );
    git(&["checkout", "-q", "-b", "master"]);
    assert_eq!(ops::working_branch(&repo, Some("main")), None);
    // Origin's default branch, whatever its name, is never one either.
    git(&["checkout", "-q", "-b", "trunk"]);
    git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/trunk",
    ]);
    assert_eq!(
        ops::working_branch(&repo, Some("main")),
        None,
        "origin's default"
    );
    git(&["checkout", "-q", "lead-work"]);
    assert_eq!(
        ops::working_branch(&repo, Some("main")).as_deref(),
        Some("lead-work")
    );
    // The settings: task work asks off and main asks on by default, the user's alone.
    let l = Ledger::open(&home);
    assert!(!l.place(&repo).ask_merge);
    assert!(l.place(&repo).ask_main);
    assert!(l.set_ask_merge(&repo, true).unwrap().ask_merge);
    assert!(l.place(&repo).ask_merge);
    use ops::Route;
    let work = || Some(("lead-work".to_string(), false));
    let main = || Some(("main".to_string(), true));
    let rules = |ask_merge: bool, ask_main: bool| Place {
        ask_merge,
        ask_main,
        ..Place::default()
    };
    // The working branch follows "Task work: ask me" only.
    assert_eq!(
        ops::merge_route(&rules(false, true), work(), true),
        Route::Merge("lead-work".into())
    );
    assert_eq!(
        ops::merge_route(&rules(true, false), work(), true),
        Route::Card
    );
    // Main asks while "Into main: ask me" is on, whatever the task-work rule.
    assert_eq!(
        ops::merge_route(&rules(false, true), main(), false),
        Route::Card
    );
    assert_eq!(
        ops::merge_route(&rules(false, true), main(), true),
        Route::Card
    );
    // Off: a repository with a remote goes through a pull request; one with none merges locally.
    assert_eq!(
        ops::merge_route(&rules(true, false), main(), true),
        Route::PullRequest("main".into())
    );
    assert_eq!(
        ops::merge_route(&rules(true, false), main(), false),
        Route::Merge("main".into())
    );
    // An unreadable or detached checkout always asks.
    assert_eq!(
        ops::merge_route(&rules(false, false), None, true),
        Route::Card
    );
    // The checkout as git reads it: on the working branch, then on main.
    assert_eq!(ops::checkout_branch(&repo, Some("main")), work());
    git(&["checkout", "-q", "main"]);
    assert_eq!(ops::checkout_branch(&repo, Some("main")), main());
    let line = Route::Merge("lead-work".into())
        .line("t1", "tax", "0123456789abcdef")
        .unwrap();
    assert!(
        line.contains("git merge --no-ff 0123456789abcdef")
            && line.contains("lead-work")
            && line.contains("Merge task t1: tax"),
        "{line}"
    );
    let line = Route::PullRequest("main".into())
        .line("t1", "tax", "0123456789abcdef")
        .unwrap();
    assert!(
        line.contains("pull request") && line.contains("Never push to main directly"),
        "{line}"
    );
    assert_eq!(Route::Card.line("t1", "tax", "0123"), None);
    let _ = std::fs::remove_dir_all(home);
}

/// A remote that is a folder on this Mac (a path or a `file://` URL) is no pull-request host; anything git reaches
/// over a network is one, also when only its push URL or an `insteadOf` rewrite leads there. Unsure counts as a host.
#[test]
fn a_remote_that_is_a_local_path_is_no_pull_request_host() {
    for url in [
        "/tmp/bare.git",
        "../bare.git",
        "bare",
        "./a:b",
        "/tmp/a://b",
        "file:///tmp/bare.git",
        "file://localhost/tmp/bare.git",
    ] {
        assert!(super::remotes::local_url(url), "{url}");
    }
    for url in [
        "git@github.com:o/r.git",
        "host:path",
        "https://github.com/o/r",
        "http://localhost/r",
        "ssh://git@host/o/r",
        "git://host/r",
        "ext::sh -c x",
        "FILE:///tmp/x",
        "",
    ] {
        assert!(!super::remotes::local_url(url), "{url}");
    }
    // As git reads a checkout.
    let home = home("remote-kind");
    let repo = home.join("repo");
    let bare = home.join("bare.git");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["init", "-q", "--bare", bare.to_str().unwrap()]);
    use ops::Remotes;
    assert_eq!(ops::remotes(&repo), Remotes::None);
    git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    assert_eq!(ops::remotes(&repo), Remotes::Local);
    git(&[
        "remote",
        "add",
        "mirror",
        &format!("file://{}", bare.display()),
    ]);
    assert_eq!(ops::remotes(&repo), Remotes::Local);
    // A path that git rewrites to a host is a host.
    git(&["config", "url.git@github.com:.insteadOf", "/gh/"]);
    git(&["remote", "add", "hub", "/gh/o/r.git"]);
    assert_eq!(ops::remotes(&repo), Remotes::Hosted);
    git(&["remote", "remove", "hub"]);
    assert_eq!(ops::remotes(&repo), Remotes::Local);
    // A push URL on a host: a push would leave this Mac.
    git(&[
        "remote",
        "set-url",
        "--push",
        "origin",
        "git@github.com:o/r.git",
    ]);
    assert_eq!(ops::remotes(&repo), Remotes::Hosted);
    let _ = std::fs::remove_dir_all(home);
}

/// What the coordinator is told with "Into main: ask me" off: no card only behind a judge, and no push where the
/// remote is a folder on this Mac.
#[test]
fn the_rule_sentences_say_when_main_still_asks() {
    let home = home("rule-sentences");
    let tree = home.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    let off = Place {
        ask_main: false,
        ..Place::default()
    };
    let none = ops::rule_sentences(&off, &tree);
    assert!(
        none.contains(
            "Merging into main asks the user while no test command is set for this place"
        ) && !none.contains("needs no card"),
        "{none}"
    );
    let judged = Place {
        judge: Some("true".into()),
        ..off
    };
    let set = ops::rule_sentences(&judged, &tree);
    assert!(
        set.contains("Merging into main needs no card")
            && set.contains("a folder on this Mac")
            && set.contains("never push"),
        "{set}"
    );
    let _ = std::fs::remove_dir_all(home);
}

/// What the remotes' own URLs do not show fails closed: a branch or a push default that names a URL instead of a
/// remote, and a remote with a foreign helper (`vcs`), each count as a host.
#[test]
fn a_remote_named_only_in_other_config_counts_as_a_host() {
    let home = home("remote-config");
    let repo = home.join("repo");
    let bare = home.join("bare.git");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["init", "-q", "--bare", bare.to_str().unwrap()]);
    git(&["remote", "add", "origin", bare.to_str().unwrap()]);
    use ops::Remotes;
    // A branch that follows a remote by its name, or the repository itself, changes nothing.
    git(&["config", "branch.main.remote", "origin"]);
    git(&["config", "branch.side.remote", "."]);
    assert_eq!(ops::remotes(&repo), Remotes::Local);
    for (key, value) in [
        ("branch.main.remote", "https://example.com/o/r.git"),
        // Unsure counts as a host: a path here is no remote's name.
        ("branch.main.pushRemote", bare.to_str().unwrap()),
        ("remote.pushDefault", "git@github.com:o/r.git"),
        ("remote.origin.vcs", "hg"),
    ] {
        git(&["config", key, value]);
        assert_eq!(ops::remotes(&repo), Remotes::Hosted, "{key}");
        git(&["config", "--unset", key]);
        assert_eq!(ops::remotes(&repo), Remotes::Local, "{key} taken back");
    }
    // A plain name that is no remote here reaches nothing.
    git(&["config", "remote.pushDefault", "upstream"]);
    assert_eq!(ops::remotes(&repo), Remotes::Local);
    let _ = std::fs::remove_dir_all(home);
}

/// The default judge is read from the branch being merged into (the checked-out default branch), never from a branch a
/// session can point a name at: a forged `origin/HEAD`, or a new branch called `main` beside the real default branch,
/// leaves a task's own manifest out.
#[test]
fn the_default_judge_is_read_from_the_checked_out_default_branch() {
    let home = home("judge-branch");
    let tree = home.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&tree)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    let found = || ops::judge_of(&Place::default(), &tree);
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    // The task's own commit brings the manifests.
    git(&["checkout", "-q", "-b", "lane-tax"]);
    std::fs::write(tree.join("Cargo.toml"), "").unwrap();
    std::fs::write(
        tree.join("package.json"),
        "{\"scripts\":{\"test\":\"true\"}}",
    )
    .unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "manifests"]);
    git(&["checkout", "-q", "main"]);
    assert_eq!(found(), None);
    // A session writes origin/HEAD (no remote is needed for that).
    git(&["update-ref", "refs/remotes/origin/lane-tax", "lane-tax"]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/lane-tax",
    ]);
    assert_eq!(found(), None, "a forged origin/HEAD");
    git(&["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"]);
    git(&["update-ref", "-d", "refs/remotes/origin/lane-tax"]);
    // The default branch is master; a session makes a branch called main at the task's commit.
    git(&["branch", "-q", "-m", "main", "master"]);
    git(&["branch", "-q", "main", "lane-tax"]);
    assert_eq!(found(), None, "a branch named main beside master");
    // A default branch of another name and no branch called main or master: the checked-out one is read, as the
    // route takes it for the default branch.
    git(&["branch", "-q", "-D", "main"]);
    git(&["branch", "-q", "-m", "master", "trunk"]);
    assert_eq!(found(), None);
    git(&["merge", "-q", "--ff-only", "lane-tax"]);
    assert_eq!(found().as_deref(), Some("npm test && cargo test"));
    let _ = std::fs::remove_dir_all(home);
}

/// The judge runs only at the commit the review named: a worktree that stands on another commit, clean and passing,
/// is refused before anything runs there.
#[test]
fn the_judge_runs_only_at_the_reviewed_commit() {
    let home = home("judge-commit");
    let (core, tree) = (home.join("core"), home.join("tree"));
    std::fs::create_dir_all(&core).unwrap();
    std::fs::create_dir_all(&tree).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&tree)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "reviewed"]);
    git(&["commit", "-q", "--allow-empty", "-m", "swapped in"]);
    let (reviewed, other) = (git(&["rev-parse", "HEAD~1"]), git(&["rev-parse", "HEAD"]));
    let (mut task, _) = Ledger::open(&core)
        .make(&tree, None, "tax", &[], false, 1)
        .unwrap();
    task.worktrees = vec![tree.clone()];
    // The worktree stands on the other commit; the review named the first.
    let ran = tree.join("ran");
    let no = ops::judge_task(&core, &task, "touch ran", &reviewed);
    assert!(no.is_err(), "{no:?}");
    assert!(!ran.exists(), "the judge ran on a commit no review named");
    // A review that names another number of commits than the task has worktrees judges nothing.
    let no = ops::judge_task(&core, &task, "touch ran", &format!("{reviewed} {other}"));
    assert!(no.is_err_and(|e| e.contains("nothing was judged")));
    assert!(!ran.exists());
    // At the reviewed commit it runs.
    ops::judge_task(&core, &task, "true", &other).unwrap();
    let _ = std::fs::remove_dir_all(home);
}

/// A place whose judge is none runs nothing; the default judge is the project's own test command, read from the
/// manifests committed on the default branch: a file that is only in the working tree, or only on another branch
/// (a task's own commit), names no judge.
#[test]
fn the_judge_of_a_place() {
    let home = home("judge-of");
    let tree = home.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&tree)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let none = Place {
        judge: Some(String::new()),
        ..Place::default()
    };
    let found = || ops::judge_of(&Place::default(), &tree);
    assert_eq!(ops::judge_of(&none, &tree), None);
    assert_eq!(found(), None);
    // Only in the working tree: an agent can write it.
    std::fs::write(tree.join("Cargo.toml"), "").unwrap();
    assert_eq!(found(), None, "an untracked manifest");
    git(&["add", "Cargo.toml"]);
    assert_eq!(found(), None, "a staged manifest");
    // Committed on another branch, the checkout on it: still not the default branch.
    git(&["checkout", "-q", "-b", "lane"]);
    git(&["commit", "-q", "-m", "manifest"]);
    assert_eq!(found(), None, "a task's own commit");
    // On the default branch it counts, whatever is checked out.
    git(&["checkout", "-q", "main"]);
    git(&["merge", "-q", "--ff-only", "lane"]);
    assert_eq!(found().as_deref(), Some("cargo test"));
    git(&["checkout", "-q", "lane"]);
    std::fs::remove_file(tree.join("Cargo.toml")).unwrap();
    assert_eq!(found().as_deref(), Some("cargo test"));
    // A package.json with a test script, with npm, or pnpm when its lock is committed too.
    git(&["checkout", "-q", "-f", "main"]);
    std::fs::write(tree.join("package.json"), "{\"scripts\":{\"test\":\"x\"}}").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "node"]);
    assert_eq!(found().as_deref(), Some("npm test && cargo test"));
    std::fs::write(tree.join("pnpm-lock.yaml"), "").unwrap();
    assert_eq!(found().as_deref(), Some("npm test && cargo test"));
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "pnpm"]);
    assert_eq!(found().as_deref(), Some("pnpm test && cargo test"));
    let _ = std::fs::remove_dir_all(home);
}

/// Required review paths match a listed file or anything inside a listed folder, never a sibling with the same prefix.
#[test]
fn a_required_review_path_matches_its_files() {
    let paths = vec!["src/auth".to_string(), "Cargo.toml".to_string()];
    assert!(ops::under("src/auth/login.rs", &paths));
    assert!(ops::under("src/auth", &paths));
    assert!(ops::under("Cargo.toml", &paths));
    assert!(!ops::under("src/authz.rs", &paths));
    assert!(!ops::under("web/Cargo.toml", &paths));
    let slash = vec!["src/".to_string()];
    assert!(ops::under("src/a.rs", &slash));
}

/// The "you are the coordinator" line names the place and the rules, and no limit an older version stored.
#[test]
fn the_coordinator_line_names_no_limit_of_the_lead() {
    let old = Place {
        turn_budget: 300,
        context_handover: 60,
        ..Place::default()
    };
    for place in [Place::default(), old] {
        let line = ops::coordinator_line("nunchiro", &place, Path::new("/p"));
        assert!(
            line.contains("coordinator of nunchiro") && !line.contains("budget"),
            "{line}"
        );
    }
}

/// A writer never reviews its own task: a reviewer seat that is the same bot as a writer seat is refused.
#[test]
fn a_bot_never_reviews_its_own_task() {
    let seat = |session: &str, writes: bool, bot: Option<&str>| Seat {
        session: session.into(),
        name: session.into(),
        role: if writes { "builder" } else { "reviewer" }.into(),
        writes,
        briefed: false,
        worktree: None,
        at: 1,
        bot: bot.map(Into::into),
        family: None,
        kind: None,
        follows: None,
        brief_delivery: None,
        briefed_by: None,
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    };
    let home = std::env::temp_dir().join(format!(
        "nunchiro-ownwork-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&home).unwrap();
    let (mut t, _) = Ledger::open(&home)
        .make(&home, None, "own", &[], false, 1)
        .unwrap();
    let core = crate::sessions::Sessions::open(&home).unwrap();
    t.seats = vec![
        seat("b", true, Some("mina")),
        seat("r1", false, Some("mina")),
        seat("r2", false, Some("ori")),
    ];
    assert!(super::record::own_work(&t, &t.seats[1], &core));
    assert!(!super::record::own_work(&t, &t.seats[2], &core));
    // A seat from before bots were recorded carries none: it is no bot's work.
    assert!(!super::record::own_work(
        &t,
        &seat("r3", false, None),
        &core
    ));
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn create_regression_distinct_requests_keep_their_prerequisites() {
    let home = home("distinct-requests");
    let ledger = Ledger::open(&home);
    ledger
        .change(|s| {
            s.next = 34;
            Ok(((), true))
        })
        .unwrap();
    for title in ["first", "second"] {
        ledger.make(&home, None, title, &[], false, 1).unwrap();
    }
    let create = |request: &str, after: &str, accept: &str| {
        ledger
            .make_item(
                &home,
                None,
                "review gate",
                &[accept.into()],
                false,
                Some(NewItem {
                    parent: None,
                    ref_link: None,
                    request_id: Some(request),
                    after: &[after.into()],
                    orderer: "owner",
                    work: Default::default(),
                    words: None,
                }),
                2,
            )
            .unwrap()
            .0
    };
    let a = create("qa-A", "t34", "A done");
    let b = create("qa-B", "t35", "B done");
    assert_ne!(a.id, b.id);
    assert_eq!(
        ledger
            .list()
            .unwrap()
            .iter()
            .find(|t| t.id == a.id)
            .unwrap()
            .after,
        ["t34"]
    );
    assert_eq!(b.after, ["t35"]);
    assert_eq!(create("qa-A", "t34", "A done"), a);
}

#[test]
fn create_regression_distinct_long_titles_are_rejected() {
    let home = home("long-titles");
    let ledger = Ledger::open(&home);
    let prefix = "검".repeat(200);
    let results = ["가", "나"]
        .map(|suffix| ledger.make(&home, None, &format!("{prefix}{suffix}"), &[], false, 1));
    assert!(
        results
            .iter()
            .all(|r| matches!(r, Err(e) if e.contains("200")))
    );
    assert!(ledger.list().unwrap().is_empty());
    ledger.make(&home, None, &prefix, &[], false, 2).unwrap();
}

#[test]
fn create_regression_accept301_is_rejected() {
    let home = home("long-accept");
    let ledger = Ledger::open(&home);
    let result = ledger.make(&home, None, "accept301", &["검".repeat(301)], false, 1);
    assert!(matches!(result, Err(e) if e.contains("300")));
    assert!(ledger.list().unwrap().is_empty());
    ledger
        .make(&home, None, "accept300", &["검".repeat(300)], false, 2)
        .unwrap();
}

#[test]
fn creation_limits_apply_to_masked_normalized_text() {
    let home = home("masked-length");
    let ledger = Ledger::open(&home);
    let padded = format!("  {}  test   ", " ".repeat(LINE_MAX));
    let (task, _) = ledger
        .make(
            &home,
            None,
            &padded,
            std::slice::from_ref(&padded),
            false,
            1,
        )
        .unwrap();
    assert_eq!(task.title, "test");
    assert_eq!(task.accept, ["test"]);
    let expands = |max| format!("{} password=x", "a".repeat(max - 11));
    assert!(
        ledger
            .make(&home, None, &expands(TITLE_MAX), &[], false, 2)
            .is_err()
    );
    assert!(
        ledger
            .make(&home, None, "new", &[expands(LINE_MAX)], false, 2)
            .is_err()
    );
}

#[test]
fn unkeyed_acceptance_promotes_auto_task_without_losing_prerequisites() {
    let home = home("promote");
    let ledger = Ledger::open(&home);
    let (first, _) = ledger.make(&home, None, "first", &[], false, 1).unwrap();
    let auto = ledger
        .worktree_made(&home, "lead", &home.join("wt"), "feature", 2)
        .unwrap();
    ledger
        .set_after(&auto.id, std::slice::from_ref(&first.id), "lead", 3)
        .unwrap();
    let (task, made) = ledger
        .make(&home, None, "feature", &["tested".into()], false, 4)
        .unwrap();
    assert!(!made && !task.auto);
    assert_eq!(task.id, auto.id);
    assert_eq!(task.worktrees, auto.worktrees);
    assert_eq!(task.after, [first.id]);
    assert_eq!(task.accept, ["tested"]);
}

fn review_checkout() -> (tempfile::TempDir, Ledger, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().canonicalize().unwrap().join("repo");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    git(&repo, &["init", "-qb", "main"]);
    std::fs::write(repo.join("sub/private"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(repo.join(".gitattributes"), "sub/private merge=probe\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "base"]);
    let ledger = Ledger::open(home.path());
    ledger
        .set_rule(&repo, |p| {
            p.review_paths.push("sub/private".into());
            Ok(())
        })
        .unwrap();
    (home, ledger, repo)
}

#[test]
fn board_review_subfolder_dirty_revision_tracks_edits() {
    let (_home, _, repo) = review_checkout();
    let sub = repo.join("sub");
    std::fs::write(sub.join("private"), "first").unwrap();
    let first = revision(&sub).unwrap();
    std::fs::write(sub.join("private"), "other").unwrap();
    assert_ne!(first, revision(&sub).unwrap());
}

#[test]
fn board_review_empty_pass_cannot_cover_direct_commit() {
    let (_home, ledger, repo) = review_checkout();
    let (task, _) = ledger.make(&repo, None, "direct", &[], false, 1).unwrap();
    std::fs::write(repo.join("sub/private"), "direct").unwrap();
    git(&repo, &["commit", "-qam", "direct"]);
    let pin = revision(&repo).unwrap();
    let (mut other, _) = ledger.make(&repo, None, "other", &[], false, 2).unwrap();
    assert_eq!(other.checkout_base.as_ref(), Some(&pin));
    other.review = Some(Review {
        by: "user".into(),
        name: "Owner".into(),
        pass: true,
        lead: false,
        at: 3,
        note: String::new(),
        revision: pin.clone(),
    });
    assert!(review::passed(&other, Some(&pin)));
    assert!(
        matches!(ops::checkout_changes(&task, Some(&pin), &[other]), ops::Diff::Known { files } if files.iter().any(|f| f.path == "sub/private"))
    );
}

#[test]
fn board_review_merge_driver_is_refused() {
    let (_home, ledger, repo) = review_checkout();
    let (mut side, _) = ledger.make(&repo, None, "side", &[], false, 1).unwrap();
    git(&repo, &["checkout", "-qb", "side"]);
    std::fs::write(repo.join("sub/private"), "side\ntwo\nthree\n").unwrap();
    git(&repo, &["commit", "-qam", "side"]);
    side.granted.push(revision(&repo).unwrap());
    git(&repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join("sub/private"), "one\ntwo\nmain\n").unwrap();
    git(&repo, &["commit", "-qam", "main"]);
    let (task, _) = ledger.make(&repo, None, "parent", &[], false, 2).unwrap();
    git(&repo, &["merge", "-qm", "merge", "side"]);
    let pin = revision(&repo).unwrap();
    git(&repo, &["config", "merge.probe.driver", "touch sentinel"]);
    let changes = ops::checkout_changes(&task, Some(&pin), &[side]);
    let read = crate::process::git_read(
        &repo,
        &["show", "--remerge-diff", "HEAD"],
        std::time::Duration::from_secs(10),
    );
    assert!(!repo.join("sentinel").exists());
    assert!(read.unwrap_err().contains("merge driver"));
    assert!(
        matches!(changes, ops::Diff::Known { files } if files.iter().any(|f| f.path == "sub/private"))
    );
}

fn merged_repo(name: &str) -> (PathBuf, PathBuf, Ledger) {
    let home = home(name);
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q", "-b", "main"]);
    std::fs::write(place.join("a.txt"), "one\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "base"]);
    (home.clone(), place, Ledger::open(&home))
}

fn add_merged_task(home: &Path, place: &Path, l: &Ledger, tag: &str, now: u64) -> (Task, PathBuf) {
    let approved = add_approved_task(home, place, l, tag, now);
    git(place, &["merge", "-q", "--no-edit", tag]);
    approved
}

fn add_approved_task(
    home: &Path,
    place: &Path,
    l: &Ledger,
    tag: &str,
    now: u64,
) -> (Task, PathBuf) {
    let wt = home.join(format!("wt-{tag}"));
    git(
        place,
        &["worktree", "add", "-q", "-b", tag, wt.to_str().unwrap()],
    );
    std::fs::write(wt.join(format!("{tag}.txt")), format!("{tag}\n")).unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-qm", tag]);
    let t = l.worktree_made(place, "lead", &wt, tag, now).unwrap();
    let at = revision_of(&t).unwrap();
    l.fixture_review(
        &t.id,
        Review {
            pass: true,
            revision: at.clone(),
            by: "user".into(),
            name: "Owner".into(),
            note: String::new(),
            at: now + 1,
            lead: false,
        },
    )
    .unwrap();
    let t = l.merge_ok(&t.id, &at, now + 2).unwrap();
    (t, wt)
}

fn ledger_stamp(home: &Path) -> (u64, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(home.join("ledger.json")).unwrap();
    (m.ino(), m.mtime(), m.mtime_nsec())
}

#[test]
fn close_merged_pass_closes_merged_task_and_frees_waiter_without_task_list() {
    let (home, place, l) = merged_repo("merge-pass");
    let (a, _) = add_merged_task(&home, &place, &l, "first", 1);
    let (b, _) = l.make(&place, Some("lead"), "next", &[], false, 5).unwrap();
    l.set_after(&b.id, std::slice::from_ref(&a.id), "lead", 6)
        .unwrap();
    // A merged PR alone without an approved local merge never auto-closes.
    let (pr_only, _) = l
        .make(&place, Some("lead"), "pr-only", &[], false, 7)
        .unwrap();
    l.change_task_with_wakes(&pr_only.id, |t, _| {
        t.add_link(Link::Pr {
            repo: "o/r".into(),
            number: 12,
            seen: PrSeen::Merged,
            seen_at: 8,
        })
    })
    .unwrap();

    // Reading the Board never mutates or closes the task.
    crate::board::rights::serve(
        &home,
        &[],
        crate::board::rights::Writer::Owner,
        crate::api::Request::Board(crate::api::BoardReq::BoardSnapshot),
    )
    .unwrap();
    let all = l.list().unwrap();
    assert!(all.iter().find(|t| t.id == a.id).unwrap().closed.is_none());
    assert_eq!(
        blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).len(),
        1
    );

    // The watch pass closes `a` and frees `b` without any `task list` call.
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    assert_eq!(record::close_merged_pass(&registry, &home, 20), 1);
    let all = l.list().unwrap();
    assert_eq!(
        all.iter()
            .find(|t| t.id == a.id)
            .unwrap()
            .closed
            .as_ref()
            .map(|c| c.how.as_str()),
        Some("merged")
    );
    assert!(blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).is_empty());
    assert!(
        all.iter()
            .find(|t| t.id == pr_only.id)
            .unwrap()
            .closed
            .is_none()
    );

    // A second pass with nothing to close does not rewrite ledger.json.
    let stamp = ledger_stamp(&home);
    assert_eq!(record::close_merged_pass(&registry, &home, 21), 0);
    assert_eq!(ledger_stamp(&home), stamp);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn reopened_task_from_done_or_undo_is_not_reclosed_for_same_merge() {
    let (home, place, l) = merged_repo("reopen-merge");
    let (a, wt_a) = add_merged_task(&home, &place, &l, "drag", 1);
    let (b, _) = add_merged_task(&home, &place, &l, "undo", 10);
    let (done_by_hand, _) = add_merged_task(&home, &place, &l, "done-hand", 20);
    let (dropped_by_hand, _) = add_merged_task(&home, &place, &l, "drop-hand", 30);
    l.close(&done_by_hand.id, "done", 35).unwrap();
    l.close(&dropped_by_hand.id, "dropped", 36).unwrap();

    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let board = |req| {
        crate::board::rights::serve(
            &home,
            &[],
            crate::board::rights::Writer::Owner,
            crate::api::Request::Board(req),
        )
        .unwrap()
    };
    let list_tasks = || {
        let req = serde_json::from_value(serde_json::json!({
            "op": "task", "operation": "list", "project": place
        }))
        .unwrap();
        ops::dispatch(&registry, None, req).unwrap()
    };

    // Owner closes `b` by hand, then brings it back with Undo before auto-close sees it.
    board(crate::api::BoardReq::BoardDone {
        id: b.id.clone(),
        receipt: None,
    });
    board(crate::api::BoardReq::BoardUndo { id: b.id.clone() });

    // `a` closes via the watch pass, then the owner drags it out of Done.
    assert_eq!(record::close_merged_pass(&registry, &home, 40), 1);
    board(crate::api::BoardReq::BoardMove {
        source: crate::board::Source::Item,
        id: a.id.clone(),
        column: "review".into(),
    });

    // Neither the watch pass nor `task list` re-closes `a` or `b` for the same merge,
    // and manually closed/dropped tasks keep their close reason.
    assert_eq!(record::close_merged_pass(&registry, &home, 41), 0);
    list_tasks();
    let all = l.list().unwrap();
    let find = |id: &str| all.iter().find(|t| t.id == id).unwrap();
    assert!(find(&a.id).closed.is_none());
    assert!(find(&a.id).merge.as_ref().unwrap().reopened);
    assert!(find(&b.id).closed.is_none());
    assert!(find(&b.id).merge.as_ref().unwrap().reopened);
    assert_eq!(find(&done_by_hand.id).closed.as_ref().unwrap().how, "done");
    assert_eq!(
        find(&dropped_by_hand.id).closed.as_ref().unwrap().how,
        "dropped"
    );

    // A new commit + review + merge approval on `a` closes normally.
    std::fs::write(wt_a.join("drag.txt"), "second\n").unwrap();
    git(&wt_a, &["add", "."]);
    git(&wt_a, &["commit", "-qm", "second"]);
    let at2 = revision_of(find(&a.id)).unwrap();
    l.fixture_review(
        &a.id,
        Review {
            pass: true,
            revision: at2.clone(),
            by: "user".into(),
            name: "Owner".into(),
            note: String::new(),
            at: 45,
            lead: false,
        },
    )
    .unwrap();
    l.merge_ok(&a.id, &at2, 46).unwrap();
    git(&place, &["merge", "-q", "--no-edit", "drag"]);
    assert_eq!(record::close_merged_pass(&registry, &home, 47), 1);
    let all = l.list().unwrap();
    assert_eq!(
        all.iter()
            .find(|t| t.id == a.id)
            .unwrap()
            .closed
            .as_ref()
            .map(|c| c.how.as_str()),
        Some("merged")
    );
    assert!(all.iter().find(|t| t.id == b.id).unwrap().closed.is_none());

    // Old files without `reopened` load cleanly, and older readers ignore `reopened`.
    let old: MergeOk = serde_json::from_str(r#"{"revision":"abc","at":1}"#).unwrap();
    assert!(!old.reopened);
    assert!(!serde_json::to_string(&old).unwrap().contains("reopened"));
    #[derive(serde::Deserialize)]
    struct OlderMergeOk {
        revision: String,
    }
    let marked = MergeOk {
        reopened: true,
        ..old
    };
    let older: OlderMergeOk =
        serde_json::from_str(&serde_json::to_string(&marked).unwrap()).unwrap();
    assert_eq!(older.revision, "abc");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn close_merged_reports_true_once_for_concurrent_readers_and_rechecks_under_lock() {
    let (home, place, l) = merged_repo("merge-race");
    let (a, _) = add_merged_task(&home, &place, &l, "race", 1);
    let seq_before = a.seq;

    // Two readers both see the merge off-lock: only the one that closes it gets true.
    let barrier = std::sync::Barrier::new(2);
    let mut t1 = a.clone();
    let mut t2 = a.clone();
    let (r1, r2) = std::thread::scope(|s| {
        let h1 = s.spawn(|| {
            l.close_merged_with(&mut t1, 10, |_| {
                barrier.wait();
                true
            })
        });
        let h2 = s.spawn(|| {
            l.close_merged_with(&mut t2, 10, |_| {
                barrier.wait();
                true
            })
        });
        (h1.join().unwrap().unwrap(), h2.join().unwrap().unwrap())
    });
    assert_ne!(r1, r2, "exactly one concurrent reader closes the task");
    let saved = l
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == a.id)
        .unwrap();
    assert_eq!(
        saved.closed.as_ref().map(|c| c.how.as_str()),
        Some("merged")
    );
    assert_eq!(saved.seq, seq_before + 1);

    // Git runs with neither registry nor ledger lock held, and a change during git stops the close.
    let (b, _) = add_merged_task(&home, &place, &l, "recheck", 20);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let mut tasks = vec![b.clone()];
    let closed = record::close_merged_in_with(&registry, &home, &mut tasks, None, None, 30, |t| {
        assert!(
            registry.try_lock().is_ok(),
            "registry lock must not be held while git runs"
        );
        l.merge_no(&t.id, 29).unwrap();
        true
    })
    .unwrap();
    assert_eq!(closed, 0);
    assert!(
        l.list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == b.id)
            .unwrap()
            .closed
            .is_none()
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn close_merged_pass_retries_after_git_failure_and_caps_each_pass() {
    let (home, place, l) = merged_repo("merge-cap");
    add_merged_task(&home, &place, &l, "retry", 1);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());

    // Failing git closes nothing, leaves ledger.json untouched, and succeeds on the next pass.
    std::fs::rename(place.join(".git"), place.join(".git-away")).unwrap();
    let stamp = ledger_stamp(&home);
    assert_eq!(record::close_merged_pass(&registry, &home, 10), 0);
    assert_eq!(ledger_stamp(&home), stamp);
    assert!(l.list().unwrap()[0].closed.is_none());
    std::fs::rename(place.join(".git-away"), place.join(".git")).unwrap();
    assert_eq!(record::close_merged_pass(&registry, &home, 11), 1);
    assert_eq!(
        l.list().unwrap()[0].closed.as_ref().map(|c| c.how.as_str()),
        Some("merged")
    );

    // One background pass inspects at most MERGE_PASS_CAP candidates; the next finishes the rest.
    let extra = 2;
    for i in 0..(record::MERGE_PASS_CAP + extra) {
        add_merged_task(&home, &place, &l, &format!("cap-{i}"), 20 + i as u64 * 5);
    }
    assert_eq!(
        record::close_merged_pass(&registry, &home, 100),
        record::MERGE_PASS_CAP
    );
    assert_eq!(record::close_merged_pass(&registry, &home, 101), extra);
    assert!(l.list().unwrap().iter().all(|t| t.closed.is_some()));
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn close_merged_list_returns_the_closed_task_even_when_archived() {
    let (home, place, l) = merged_repo("merge-archive");
    let (old, _) = add_approved_task(&home, &place, &l, "old", 1);
    let (newer, _) = l.make(&place, None, "newer", &[], false, 5).unwrap();
    l.close(&newer.id, "done", 6).unwrap();
    l.change(|s| {
        while s.tasks.len() <= CLOSED_KEPT {
            let mut t = s.tasks[1].clone();
            t.id = format!("t{}", s.next);
            s.next += 1;
            s.tasks.push(t);
        }
        Ok(((), true))
    })
    .unwrap();
    git(&place, &["merge", "-q", "old"]);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let req = serde_json::from_value(serde_json::json!({
        "op": "task", "operation": "list", "project": place, "all": true
    }))
    .unwrap();
    let crate::api::Reply::Tasks { tasks, .. } = ops::dispatch(&registry, None, req).unwrap()
    else {
        panic!("expected task list");
    };
    assert!(!l.list().unwrap().iter().any(|t| t.id == old.id));
    let line = std::fs::read_to_string(home.join("task-archive.jsonl")).unwrap();
    let archived: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(archived["id"], old.id);
    let shown = &tasks.iter().find(|v| v.task.id == old.id).unwrap().task;
    let closed = shown.closed.as_ref().expect("the list shows the close");
    assert_eq!(closed.how, "merged");
    assert_eq!(archived["closed"]["at"], closed.at);
    assert_eq!(shown.seq, old.seq + 1);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn close_merged_takes_the_time_after_checking_the_checkout() {
    let (home, place, l) = merged_repo("merge-time");
    let (mut task, _) = add_merged_task(&home, &place, &l, "ready", 5);
    let checked = std::cell::Cell::new(0);
    assert!(
        l.close_merged_with(&mut task, 1, |t| {
            let landed = in_project(t);
            checked.set(crate::queue::now_ms());
            landed
        })
        .unwrap()
    );
    let saved = l.list().unwrap().remove(0);
    let at = saved.closed.unwrap().at;
    assert!(at >= checked.get() && at <= crate::queue::now_ms());
    assert_eq!(saved.updated, at);
    assert_eq!(task.updated, at);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn close_merged_rotates_past_four_unmerged_branches() {
    let (home, place, l) = merged_repo("merge-rotation");
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    for i in 0..4 {
        add_approved_task(&home, &place, &l, &format!("waiting-{i}"), 1 + i * 5);
    }
    let (last, _) = add_merged_task(&home, &place, &l, "fifth", 30);
    let before = l.list().unwrap();
    assert_eq!(before.len(), 5);
    assert!(before.iter().all(|t| merge_revision(t).is_some()));
    assert!(before[..4].iter().all(|t| !in_project(t)));
    assert!(in_project(&before[4]));
    let first = record::close_merged_pass(&registry, &home, 40);
    let second = record::close_merged_pass(&registry, &home, 41);
    assert_eq!(first + second, 1);
    let after = l.list().unwrap();
    assert!(after[..4].iter().all(|t| t.closed.is_none()));
    assert_eq!(after[4].id, last.id);
    assert_eq!(after[4].closed.as_ref().unwrap().how, "merged");
    let _ = std::fs::remove_dir_all(home);
}

thread_local! {
    pub(super) static RELEASE_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn close_merged_watch_scans_once_even_without_a_new_close() {
    let (home, place, l) = merged_repo("merge-release");
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    add_merged_task(&home, &place, &l, "landed", 1);
    RELEASE_SCANS.set(0);
    assert_eq!(record::close_merged_pass(&registry, &home, 10), 1);
    assert_eq!(RELEASE_SCANS.replace(0), 1);
    assert_eq!(record::close_merged_pass(&registry, &home, 11), 0);
    assert_eq!(RELEASE_SCANS.replace(0), 1);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn checkout_of_task_branch_never_closes_with_worktree_present_detached_or_removed() {
    let (home, place, l) = merged_repo("checkout-no-close");
    let (a, wt) = add_approved_task(&home, &place, &l, "lane", 1);
    let (b, _) = l.make(&place, Some("lead"), "next", &[], false, 5).unwrap();
    l.set_after(&b.id, std::slice::from_ref(&a.id), "lead", 6)
        .unwrap();
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());

    // Worktree still present on its branch.
    git(
        &place,
        &["checkout", "--ignore-other-worktrees", "-q", "lane"],
    );
    assert!(!in_project(&a));
    assert_eq!(record::close_merged_pass(&registry, &home, 20), 0);
    let all = l.list().unwrap();
    assert!(all.iter().find(|t| t.id == a.id).unwrap().closed.is_none());
    assert_eq!(
        blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).len(),
        1
    );

    // Worktree detached at the approved commit, task branch checked out in place.
    git(&place, &["checkout", "-q", "main"]);
    git(&wt, &["checkout", "--detach", "-q"]);
    git(&place, &["checkout", "-q", "lane"]);
    assert!(!in_project(&a));
    assert_eq!(record::close_merged_pass(&registry, &home, 21), 0);
    let all = l.list().unwrap();
    assert!(all.iter().find(|t| t.id == a.id).unwrap().closed.is_none());
    assert_eq!(
        blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).len(),
        1
    );

    // Also when the task branch has one more commit than the approved one.
    git(&place, &["commit", "--allow-empty", "-q", "-m", "more"]);
    assert!(!in_project(&a));

    // Worktree removed on disk, task branch checked out in place.
    git(&place, &["worktree", "remove", wt.to_str().unwrap()]);
    assert!(!in_project(&a));
    assert_eq!(record::close_merged_pass(&registry, &home, 22), 0);
    let all = l.list().unwrap();
    assert!(all.iter().find(|t| t.id == a.id).unwrap().closed.is_none());
    assert_eq!(
        blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).len(),
        1
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn detached_head_never_closes_and_fast_forward_into_main_still_closes() {
    let (home, place, l) = merged_repo("detached-and-ff");
    let (a, _) = add_approved_task(&home, &place, &l, "lane-a", 1);
    let (b, _) = l.make(&place, Some("lead"), "next", &[], false, 5).unwrap();
    l.set_after(&b.id, std::slice::from_ref(&a.id), "lead", 6)
        .unwrap();
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());

    // Detached HEAD at the approved commit never closes.
    git(&place, &["checkout", "--detach", "-q", "lane-a"]);
    assert!(!in_project(&a));
    assert_eq!(record::close_merged_pass(&registry, &home, 20), 0);
    let all = l.list().unwrap();
    assert!(all.iter().find(|t| t.id == a.id).unwrap().closed.is_none());
    assert_eq!(
        blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).len(),
        1
    );

    // Real fast-forward merge into main closes and unblocks its waiter.
    git(&place, &["checkout", "-q", "main"]);
    git(&place, &["merge", "--ff-only", "-q", "lane-a"]);
    assert!(in_project(&a));
    assert_eq!(record::close_merged_pass(&registry, &home, 21), 1);
    let all = l.list().unwrap();
    assert_eq!(
        all.iter()
            .find(|t| t.id == a.id)
            .unwrap()
            .closed
            .as_ref()
            .map(|c| c.how.as_str()),
        Some("merged")
    );
    assert!(blockers(all.iter().find(|t| t.id == b.id).unwrap(), &all).is_empty());

    // Fast-forward merge into main also closes when the task's worktree is detached.
    let (c, wt_c) = add_approved_task(&home, &place, &l, "lane-c", 30);
    git(&wt_c, &["checkout", "--detach", "-q"]);
    git(&place, &["merge", "--ff-only", "-q", "lane-c"]);
    assert!(in_project(&c));
    assert_eq!(record::close_merged_pass(&registry, &home, 35), 1);
    assert_eq!(
        l.list()
            .unwrap()
            .iter()
            .find(|t| t.id == c.id)
            .unwrap()
            .closed
            .as_ref()
            .map(|c| c.how.as_str()),
        Some("merged")
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn forged_main_branch_and_wrong_into_branch_close_nothing() {
    let home = home("forged-main");
    let place = home.join("p");
    std::fs::create_dir_all(&place).unwrap();
    git(&place, &["init", "-q", "-b", "trunk"]);
    std::fs::write(place.join("a.txt"), "one\n").unwrap();
    git(&place, &["add", "."]);
    git(&place, &["commit", "-qm", "base"]);
    let l = Ledger::open(&home);
    let (a, _) = add_approved_task(&home, &place, &l, "lane", 1);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());

    // A session creating or moving a branch named `main` beside the real branch closes nothing.
    git(&place, &["branch", "-f", "main", "lane"]);
    assert!(!in_project(&a));
    assert_eq!(record::close_merged_pass(&registry, &home, 10), 0);

    // When `MergeOk.into` names `trunk`, checking out another branch (even `main` at the commit) closes nothing.
    let (g, _) = add_approved_task(&home, &place, &l, "lane-g", 15);
    let rev = revision_of(&g).unwrap();
    let g = l
        .merge_granted(&g.id, &rev, "trunk", false, &l.place(&place), 20)
        .unwrap();
    git(&place, &["branch", "-f", "main", "lane-g"]);
    git(&place, &["checkout", "-q", "main"]);
    assert!(!in_project(&g));
    assert_eq!(record::close_merged_pass(&registry, &home, 25), 0);

    git(&place, &["checkout", "-q", "trunk"]);
    git(&place, &["merge", "-q", "--no-edit", "lane-g"]);
    assert!(in_project(&g));
    assert_eq!(record::close_merged_pass(&registry, &home, 26), 1);
    let all = l.list().unwrap();
    assert!(all.iter().find(|t| t.id == a.id).unwrap().closed.is_none());
    assert_eq!(
        all.iter()
            .find(|t| t.id == g.id)
            .unwrap()
            .closed
            .as_ref()
            .map(|c| c.how.as_str()),
        Some("merged")
    );
    let _ = std::fs::remove_dir_all(home);
}

/// Any session can make a branch at the approved commit, so no branch counts as merged work only because it has
/// another name than the task's own.
#[test]
fn a_new_branch_at_the_approved_commit_is_no_merge() {
    let (home, place, l) = merged_repo("new-branch-no-merge");
    let (a, wt) = add_approved_task(&home, &place, &l, "lane", 1);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());

    git(&place, &["checkout", "-q", "-b", "other", "lane"]);
    assert_eq!(record::close_merged_pass(&registry, &home, 20), 0);

    git(&wt, &["switch", "-q", "-c", "lane-2"]);
    git(&place, &["checkout", "-q", "lane"]);
    assert_eq!(record::close_merged_pass(&registry, &home, 21), 0);
    let open = |l: &Ledger| {
        let all = l.list().unwrap();
        all.iter().find(|t| t.id == a.id).unwrap().closed.is_none()
    };
    assert!(open(&l));

    git(&place, &["checkout", "-q", "main"]);
    git(&place, &["merge", "-q", "--no-edit", "lane"]);
    assert_eq!(record::close_merged_pass(&registry, &home, 22), 1);
    assert!(!open(&l));
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn a_branch_name_keeps_the_no_break_space_at_its_end() {
    let (home, place, _) = merged_repo("branch-space");
    git(&place, &["checkout", "-q", "-b", "main\u{a0}"]);
    let branch = checkout::current_branch(&place);
    assert_eq!(branch.as_deref(), Some("main\u{a0}"));
    let _ = std::fs::remove_dir_all(home);
}
