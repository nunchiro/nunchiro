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
        home.join("settings.json"),
        serde_json::json!({
            "features": {
                "roles.seeded": ["builder", "reviewer", "lead", "scout"]
            }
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
