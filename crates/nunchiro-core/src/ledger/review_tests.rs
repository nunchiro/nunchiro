use super::*;

fn temp_home(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("review-open-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

#[test]
fn a_custom_read_only_role_without_verdict_is_no_review() {
    let home = temp_home("ro-no-verdict");
    let proj = home.join("repo");
    std::fs::create_dir_all(&proj).unwrap();

    std::fs::write(
        home.join("roles.seeded.json"),
        serde_json::json!({
            "version": 1,
            "seeded": ["builder", "reviewer", "lead", "scout"]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        home.join("roles.json"),
        serde_json::json!({
            "version": 1,
            "roles": [
                {
                    "id": "explorer",
                    "name": "Explorer",
                    "job": "Explores code without editing.",
                    "kind": "claude",
                    "writes": false,
                    "verdict": false
                },
                {
                    "id": "security-reviewer",
                    "name": "Security reviewer",
                    "job": "Reviews security boundaries.",
                    "kind": "claude",
                    "writes": false,
                    "verdict": true
                }
            ]
        })
        .to_string(),
    )
    .unwrap();

    let sessions = crate::sessions::Sessions::open(&home).unwrap();
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(&proj, None, "Check verdict role", &[], false, 1)
        .unwrap();

    // Seat custom non-verdict read-only role "Explorer": neither counts as review requested nor may issue verdict.
    let task = ledger
        .seat_with_write(
            &task.id,
            "s-explorer",
            "Explorer · Check verdict role",
            None,
            2,
            &|_| true,
            false,
            None,
        )
        .unwrap();
    let explorer = task
        .seats
        .iter()
        .find(|s| s.session == "s-explorer")
        .unwrap();
    assert!(!explorer.writes);
    assert!(
        !requested(&task),
        "custom read-only role without verdict must not mark review requested"
    );
    assert!(
        crate::ledger::item_ops::may_verdict(&task, explorer, &sessions, false).is_err(),
        "custom read-only role without verdict must not be allowed to issue a verdict"
    );

    // Seat custom verdict-capable read-only role "Security reviewer": counts as review requested and may issue verdict.
    let task = ledger
        .seat_with_write(
            &task.id,
            "s-sec",
            "Security reviewer · Check verdict role",
            None,
            3,
            &|_| true,
            false,
            None,
        )
        .unwrap();
    let sec = task.seats.iter().find(|s| s.session == "s-sec").unwrap();
    assert!(
        requested(&task),
        "custom read-only role with verdict: true must count as review requested"
    );
    assert!(
        crate::ledger::item_ops::may_verdict(&task, sec, &sessions, false).is_ok(),
        "custom read-only role with verdict: true must be allowed to issue a verdict"
    );

    // Unnamed read-only seat gets fallback role "reader" and verdict: Some(false).
    let task = ledger
        .seat_with_write(
            &task.id,
            "s-unnamed",
            "ad-hoc-read",
            None,
            4,
            &|_| true,
            false,
            None,
        )
        .unwrap();
    let unnamed = task
        .seats
        .iter()
        .find(|s| s.session == "s-unnamed")
        .unwrap();
    assert_eq!(unnamed.role, "reader");
    assert_eq!(unnamed.verdict, Some(false));
    assert!(!unnamed.counts_as_verdict());
    assert!(crate::ledger::item_ops::may_verdict(&task, unnamed, &sessions, false).is_err());

    // review_level_floor_for uses the role's name in its why-line.
    let (lvl, why) = review_level_floor_for(
        "Security reviewer",
        &[crate::team::Level::Deep],
        None,
        None,
        Some(crate::team::Level::Light),
    );
    assert_eq!(lvl, crate::team::Level::Deep);
    assert!(
        why.as_deref()
            .is_some_and(|w| w.starts_with("Security reviewer opens at deep")),
        "unexpected why: {why:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

fn round_seat(revision: &str, acked: bool) -> Seat {
    serde_json::from_value(serde_json::json!({
        "session":"reader", "name":"Reader", "role":"reviewer", "writes":false,
        "verdict":true, "at":2, "brief_delivery":{"revision":revision,"acked":acked}
    }))
    .unwrap()
}

fn approval(revision: String) -> Review {
    Review {
        revision,
        by: "reader".into(),
        name: "Reader".into(),
        pass: true,
        lead: false,
        at: 3,
        note: String::new(),
    }
}

#[test]
fn board_review_pending_delivery_has_no_credit() {
    let mut task = policy_task();
    task.seats.push(round_seat("current", false));
    task.review = Some(approval("current".into()));
    assert!(!passed(&task, Some("current")));
}

#[test]
fn board_review_rejects_advanced_head() {
    policy_worktree("team", |home, ledger, task| {
        let shown = revision_of(task).unwrap();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.seats.push(round_seat(&shown, true));
                Ok(true)
            })
            .unwrap();
        policy_git(
            &task.worktrees[0],
            &["commit", "--allow-empty", "-qm", "advance"],
        );
        let current = revision_of(task).unwrap();
        assert_ne!(shown, current);
        let refused = ledger.review(&task.id, approval(current)).is_err();
        assert!(ledger.review(&task.id, approval(shown)).is_err());
        let crate::api::Reply::BoardSnapshot { board } =
            crate::board::handle(home, &[], crate::api::BoardReq::BoardSnapshot.into()).unwrap()
        else {
            panic!()
        };
        let card = board.cards.iter().find(|c| c["id"] == task.id).unwrap();
        assert!(refused && card["review_stale"] == true);
    });
}

#[test]
fn board_review_missing_dependency_never_releases() {
    let mut task = policy_task();
    task.after.push("gone".into());
    let pending = blockers(&task, &[]);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].stage, "missing");
    assert_eq!(pending[0].id, "gone");
}

#[test]
fn board_review_auto_and_guard_defaults() {
    assert_eq!(Place::default().way, "auto");
    assert!(close::close_guard_enforced(&Default::default()));
    let mut value = serde_json::to_value(Place::default()).unwrap();
    value.as_object_mut().unwrap().remove("way");
    assert_eq!(serde_json::from_value::<Place>(value).unwrap().way, "auto");
}

#[test]
fn board_review_only_the_delivered_round_can_pass() {
    policy_worktree("team", |_, ledger, task| {
        let pin = revision_of(task).unwrap();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                let mut seat = round_seat(&pin, false);
                seat.brief_delivery.as_mut().unwrap().send = Some("brief".into());
                t.seats.push(seat);
                Ok(true)
            })
            .unwrap();
        round::delivered(ledger, "reader", "other");
        assert!(ledger.review(&task.id, approval(pin.clone())).is_err());
        round::delivered(ledger, "reader", "brief");
        let reviewed = ledger.review(&task.id, approval(pin.clone())).unwrap();
        assert!(passed(&reviewed, Some(&pin)));
        let next = ledger
            .change_task_with_wakes(&task.id, |t, _| {
                let mut seat = round_seat(&pin, false);
                seat.session = "second".into();
                t.seats.push(seat);
                Ok(true)
            })
            .unwrap();
        assert!(!passed(&next, Some(&pin)));
        assert!(ledger.review(&task.id, approval(pin)).is_err());
        ledger.reseat(&["reader".into()], "resumed", true).unwrap();
        let moved = ledger.of_seat("resumed").unwrap();
        let seat = moved.seats.iter().find(|s| s.session == "resumed").unwrap();
        assert!(!seat.brief_delivery.as_ref().unwrap().acked);
    });
}

#[test]
fn board_review_size_floor_in_every_mode() {
    for way in ["team", "auto", "solo"] {
        let rules = Place {
            way: way.into(),
            ..Default::default()
        };
        for (count, lines) in [(6, 1), (1, 81)] {
            let files = (0..count)
                .map(|i| FileChange {
                    path: i.to_string(),
                    status: 'M',
                    lines,
                    binary: false,
                })
                .collect();
            let Need::Review(reasons) = need(
                &policy_task(),
                &rules,
                Some("tip"),
                &Diff::Known { files },
                Some(0),
                Some("true"),
            ) else {
                panic!()
            };
            assert!(reasons.iter().any(|r| matches!(r, Reason::Large { .. })));
        }
    }
}

#[test]
fn deleting_a_manual_prerequisite_keeps_the_waiter_blocked() {
    let home = temp_home("missing-edge");
    let ledger = Ledger::open(&home);
    let place = home.join("repo");
    let (before, _) = ledger.make(&place, None, "before", &[], false, 1).unwrap();
    let (after, _) = ledger.make(&place, None, "after", &[], false, 2).unwrap();
    ledger
        .set_after(&after.id, std::slice::from_ref(&before.id), "owner", 3)
        .unwrap();
    assert!(ledger.remove_manual_item(&before.id).unwrap());
    let all = ledger.list().unwrap();
    let waiting = blockers(all.iter().find(|t| t.id == after.id).unwrap(), &all);
    assert_eq!(waiting[0].id, before.id);
    assert_eq!(waiting[0].stage, "missing");
    assert!(crate::ledger::after::releases(&all).is_empty());
    std::fs::remove_dir_all(home).unwrap();
}
