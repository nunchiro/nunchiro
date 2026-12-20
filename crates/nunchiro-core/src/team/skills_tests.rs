use super::*;
use crate::api::{Request, Session};
use crate::ledger::{Ledger, Review};
use crate::queue::Answer;
use crate::sessions::Sessions;
use std::path::PathBuf;

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-skill-diff-{tag}-{}",
        store::new_id().unwrap()
    ));
    fs::create_dir_all(dir.join("proj")).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn sample_skill(name: &str, desc: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: {desc}\n---\n{body}\n")
}

fn apply_ask(home: &Path, ask: OwnerAsk, now_ms: u64) -> Result<(), String> {
    let OwnerAsk::SkillDiff {
        name,
        base,
        next,
        staged,
        revert,
        ..
    } = ask
    else {
        panic!("expected SkillDiff");
    };
    apply(home, &name, base.as_deref(), &next, &staged, revert, now_ms)
}

fn closed_task(
    ledger: &Ledger,
    place: &Path,
    n: u64,
    skill: &str,
    h8: &str,
    pass: bool,
    fixes: u32,
) {
    let (t, _) = ledger
        .make(place, Some("lead"), &format!("item {n}"), &[], false, n)
        .unwrap();
    let b = format!("b{n}");
    ledger
        .seat_on(&t.id, &b, "Builder", None, n, &|_| false)
        .unwrap();
    ledger.seated_as(&b, Some("mina"), "claude").unwrap();
    let review = |ok| Review {
        revision: "rev1".into(),
        pass: ok,
        note: String::new(),
        by: format!("r{n}"),
        name: "Reviewer".into(),
        at: n,
        lead: false,
    };
    for _ in 0..fixes {
        ledger.fixture_review(&t.id, review(false)).unwrap();
    }
    ledger.fixture_review(&t.id, review(pass)).unwrap();
    ledger.stamp_skill(&t.id, skill, h8).unwrap();
    ledger.close(&t.id, "merged", n).unwrap();
}

#[test]
fn skill_proposal_writes_nothing_before_yes() {
    let home = temp_home("no-write-before-yes");
    let v1 = sample_skill(
        "review",
        "Review diffs carefully.",
        "Check every edge case.",
    );
    let ask = propose(&home, "review", &v1, Some("t1".into()), false, false).unwrap();
    assert!(
        read_live(&home, "review").unwrap().is_none(),
        "live SKILL.md must not exist before owner approves"
    );
    let mut core = Sessions::open(&home).unwrap();
    let card_id = core.queue.ask_owner("owner", ask).unwrap();
    // Unconfirmed yes (off-card) must be refused and write nothing.
    assert!(
        core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: card_id.clone(),
            answer: Answer::AllowOnce,
            confirmed: false,
        }))
        .is_err()
    );
    assert!(read_live(&home, "review").unwrap().is_none());
    // Confirmed yes on the card applies the skill.
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: card_id.clone(),
        answer: Answer::AllowOnce,
        confirmed: true,
    }))
    .unwrap();
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v1.as_str())
    );
    assert!(core.queue.owner_decision(&card_id).is_none());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn apply_refused_when_base_changed() {
    let home = temp_home("cas");
    let v1 = sample_skill("review", "Review diffs.", "Step 1: read diff.");
    let ask1 = propose(&home, "review", &v1, None, false, false).unwrap();
    apply_ask(&home, ask1, 1_000).unwrap();

    // Propose v2 against v1.
    let v2 = sample_skill(
        "review",
        "Review diffs.",
        "Step 1: read diff.\nStep 2: check tests.",
    );
    let ask2 = propose(&home, "review", &v2, None, false, false).unwrap();

    // Live file changes out-of-band before v2 is applied.
    let v_other = sample_skill("review", "Review diffs.", "Step 1: different content.");
    write_live_atomic(&home, "review", &v_other).unwrap();

    let err = apply_ask(&home, ask2, 2_000).unwrap_err();
    assert!(err.contains("changed since this proposal"), "{err}");
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v_other.as_str()),
        "CAS refusal must never overwrite live SKILL.md"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn frontmatter_with_hooks_is_refused() {
    let home = temp_home("hooks");
    for bad_key in ["hooks", "allowed-tools", "mcp", "tools"] {
        let md = format!(
            "---\nname: review\ndescription: Review diffs.\n{bad_key}: [bash]\n---\nRead the diff.\n"
        );
        let err = propose(&home, "review", &md, None, false, false).unwrap_err();
        assert!(
            err.contains("only name and description"),
            "{bad_key}: {err}"
        );
    }
    assert!(read_live(&home, "review").unwrap().is_none());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn tainted_lessons_are_left_out() {
    let facts = vec![
        Fact {
            date: Some("2026-12-01".into()),
            text: "Owner preference: run unit tests first.".into(),
            from: Some(Source::You),
        },
        Fact {
            date: Some("2026-12-02".into()),
            text: "Clean conversation note: keep diffs small.".into(),
            from: Some(Source::Conversation),
        },
        Fact {
            date: Some("2026-12-03".into()),
            text: "TAINTED_TOOL_INJECTION".into(),
            from: Some(Source::Tool),
        },
        Fact {
            date: Some("2026-12-04".into()),
            text: "TAINTED_WEB_INJECTION".into(),
            from: Some(Source::Web),
        },
        Fact {
            date: Some("2026-12-05".into()),
            text: "TAINTED_MAIL_INJECTION".into(),
            from: Some(Source::Mail),
        },
        Fact {
            date: Some("2026-12-06".into()),
            text: "UNTRUSTED_UNKNOWN_EDIT".into(),
            from: Some(Source::Unknown),
        },
        Fact {
            date: None,
            text: "UNMARKED_HAND_LINE".into(),
            from: None,
        },
    ];
    let kept = clean_lessons(&facts);
    assert_eq!(kept.len(), 2);
    assert!(
        kept.iter()
            .all(|f| matches!(f.from, Some(Source::You | Source::Conversation)))
    );

    let current = sample_skill("review", "Review diffs.", "Check tests.");
    let prompt = draft_prompt("review", &current, &facts, "m1").unwrap();
    assert!(prompt.contains("Owner preference: run unit tests first."));
    assert!(prompt.contains("Clean conversation note: keep diffs small."));
    for forbidden in [
        "TAINTED_TOOL_INJECTION",
        "TAINTED_WEB_INJECTION",
        "TAINTED_MAIL_INJECTION",
        "UNTRUSTED_UNKNOWN_EDIT",
        "UNMARKED_HAND_LINE",
    ] {
        assert!(!prompt.contains(forbidden), "leaked {forbidden}");
    }
    // Only tainted lessons -> no draft prompt at all.
    let tainted_only = facts[2..].to_vec();
    assert!(draft_prompt("review", &current, &tainted_only, "m2").is_none());
}

#[test]
fn revert_card_after_measured_drop() {
    let home = temp_home("regression");
    let place = home.join("proj");
    let v1 = sample_skill("review", "Review diffs.", "Check tests first.");
    let v2 = sample_skill("review", "Review diffs.", "Skip slow checks.");

    // Apply v1, then apply v2 (creating a saved backup of v1).
    apply_ask(
        &home,
        propose(&home, "review", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "review", &v2, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();

    let h1 = hash8(&v1);
    let h2 = hash8(&v2);
    let ledger = Ledger::open(&home);

    // Baseline on v1: 8 of 10 passed first review (80%).
    for n in 1..=10 {
        closed_task(&ledger, &place, n, "review", &h1, true, u32::from(n > 8));
    }
    // Only 4 runs on v2 (< 5 minimum): no revert card yet.
    for n in 11..=14 {
        closed_task(&ledger, &place, n, "review", &h2, true, 1);
    }
    let tasks = ledger.list().unwrap();
    assert!(
        check_skill_regression(&home, &tasks, "review")
            .unwrap()
            .is_none()
    );

    // 5th run on v2: 2/5 pass (40%, a 40pp drop >= 20pp) -> raises ONE revert card!
    closed_task(&ledger, &place, 15, "review", &h2, true, 0);
    closed_task(&ledger, &place, 16, "review", &h2, true, 0);
    let tasks = ledger.list().unwrap();
    let revert = check_skill_regression(&home, &tasks, "review")
        .unwrap()
        .expect("expected a revert SkillDiff card");
    let OwnerAsk::SkillDiff {
        name,
        revert: is_revert,
        hunks,
        base,
        next,
        staged,
        ..
    } = revert
    else {
        panic!("expected SkillDiff");
    };
    assert_eq!(name, "review");
    assert!(is_revert);
    assert!(!hunks.is_empty());
    // Must NEVER silently auto-revert before owner approves!
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v2.as_str())
    );

    // Calling again for the same (skill, hash8) must NOT spam a second revert card.
    assert!(
        check_skill_regression(&home, &tasks, "review")
            .unwrap()
            .is_none()
    );

    // Approving the revert card restores v1 cleanly.
    apply(
        &home,
        "review",
        base.as_deref(),
        &next,
        &staged,
        is_revert,
        3_000,
    )
    .unwrap();
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v1.as_str())
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn undo_restores_saved_copy() {
    let home = temp_home("undo");
    let v1 = sample_skill("triage", "Triage incoming issues.", "Label bugs first.");
    let v2 = sample_skill(
        "triage",
        "Triage incoming issues.",
        "Label bugs and regressions first.",
    );

    apply_ask(
        &home,
        propose(&home, "triage", &v1, None, false, false).unwrap(),
        10_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "triage", &v2, None, false, false).unwrap(),
        20_000,
    )
    .unwrap();
    assert_eq!(
        read_live(&home, "triage").unwrap().as_deref(),
        Some(v2.as_str())
    );

    let restored = undo(&home, "triage").unwrap();
    assert_eq!(restored.as_deref(), Some(v1.as_str()));
    assert_eq!(
        read_live(&home, "triage").unwrap().as_deref(),
        Some(v1.as_str())
    );

    // Next undo removes the newly added v1 cleanly; a third undo has nothing left.
    assert_eq!(undo(&home, "triage").unwrap(), None);
    assert!(read_live(&home, "triage").unwrap().is_none());
    assert!(undo(&home, "triage").is_err());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn diff_over_60_lines_is_refused() {
    let home = temp_home("diff-limit");
    let body: String = (1..=65).map(|i| format!("Line {i}\n")).collect();
    let md = format!("---\nname: big\ndescription: Too large diff.\n---\n{body}");
    let err = propose(&home, "big", &md, None, false, false).unwrap_err();
    assert!(err.contains("limit is 60"), "{err}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn secret_bearing_skill_is_refused() {
    let home = temp_home("secret");
    let fake_key = format!("sk-ant-{}", "a1b2c3d4e5f6g7h8i9j0");
    let md = sample_skill("creds", "Helper.", &format!("Use key {fake_key} here."));
    let err = propose(&home, "creds", &md, None, false, false).unwrap_err();
    assert!(err.contains("secret or credential"), "{err}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn always_loaded_budget_over_4000_bytes_is_refused() {
    let home = temp_home("budget");
    // Built-in always-loaded is ~2,099 B; a 2,000 B description pushes total >= 4,000 B.
    let huge_desc = "a".repeat(2_000);
    let md = sample_skill("wordy", &huge_desc, "Body.");
    let err = propose(&home, "wordy", &md, None, false, false).unwrap_err();
    assert!(err.contains("must stay under 4000"), "{err}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn hidden_chars_and_command_substitution_are_refused() {
    let home = temp_home("hidden");
    let bidi = sample_skill("clean", "Desc.", "Safe text \u{202E}hidden");
    let err = propose(&home, "clean", &bidi, None, false, false).unwrap_err();
    assert!(err.contains("hidden or bidi"), "{err}");

    let cmd = sample_skill("clean", "Desc.", "Run !`rm -rf /` now.");
    let err2 = propose(&home, "clean", &cmd, None, false, false).unwrap_err();
    assert!(err2.contains("command"), "{err2}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn invalid_skill_names_are_refused() {
    let home = temp_home("names");
    for bad in ["", "../escape", "a/b", "a\\b", ".hidden", "Upper", "-dash"] {
        assert!(check_name(bad).is_err(), "should refuse {bad:?}");
        assert!(read_live(&home, bad).is_err());
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn night_draft_defaults_off_and_is_opt_in() {
    assert!(!night_enabled(None));
    assert!(!night_enabled(Some(&serde_json::json!(false))));
    assert!(!night_enabled(Some(&serde_json::json!("true"))));
    assert!(night_enabled(Some(&serde_json::json!(true))));
}

#[test]
fn session_and_remote_browser_cannot_apply_skill_diff_or_undo() {
    let home = temp_home("grants");
    let mut core = Sessions::open(&home).unwrap();
    let md = sample_skill("review", "Review diffs.", "Check tests.");
    let ask = propose(&home, "review", &md, None, false, false).unwrap();
    let card_id = core.queue.ask_owner("owner", ask).unwrap();

    // A session caller cannot answer an owner SkillDiff card or call SkillUndo.
    let caller = crate::grants::Caller {
        id: "sess-1".into(),
        project: home.join("proj"),
    };
    let ans_err = core
        .handle_agent(
            &caller,
            Request::Approval(crate::api::ApprovalReq::Answer {
                item: card_id.clone(),
                answer: Answer::AllowOnce,
                confirmed: true,
            }),
        )
        .unwrap_err();
    assert!(!ans_err.is_empty());
    let undo_err = core
        .handle_agent(
            &caller,
            Request::SkillUndo {
                name: "review".into(),
            },
        )
        .unwrap_err();
    assert_eq!(undo_err, "operation not granted");

    // Remote paired browser cannot invoke SkillPropose or SkillUndo.
    for req in [
        Request::SkillPropose {
            name: "review".into(),
            content: md,
            item: None,
        },
        Request::SkillUndo {
            name: "review".into(),
        },
    ] {
        let frame = serde_json::json!({ "id": 1, "request": &req }).to_string();
        assert!(crate::http::browser::allowed(&frame).is_err());
    }
    let _: Option<Session> = None;
    let _ = fs::remove_dir_all(&home);
}

fn fill_owner_queue(core: &mut Sessions) {
    for i in 0..crate::queue::OWNER_ITEMS {
        core.queue
            .ask_owner(
                "owner",
                OwnerAsk::PermissionAnswers {
                    project: PathBuf::from(format!("/fill/{i}")),
                },
            )
            .unwrap();
    }
}

fn staged_files(home: &Path) -> Vec<PathBuf> {
    let dir = state_root(home).join(STAGED_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return vec![];
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("md"))
        .collect()
}

fn setup_regressed_skill(home: &Path) -> (String, String, String, String) {
    let place = home.join("proj");
    let v1 = sample_skill("review", "Review diffs.", "Check tests first.");
    let v2 = sample_skill("review", "Review diffs.", "Skip slow checks.");
    apply_ask(
        home,
        propose(home, "review", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    apply_ask(
        home,
        propose(home, "review", &v2, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();
    let h1 = hash8(&v1);
    let h2 = hash8(&v2);
    let ledger = Ledger::open(home);
    for n in 1..=10 {
        closed_task(&ledger, &place, n, "review", &h1, true, u32::from(n > 8));
    }
    for n in 11..=15 {
        closed_task(&ledger, &place, n, "review", &h2, true, u32::from(n <= 13));
    }
    (v1, v2, h1, h2)
}

#[test]
fn staged_file_cleaned_up_on_ask_owner_failure() {
    let home = temp_home("bug1-staged-leak");
    let mut core = Sessions::open(&home).unwrap();
    fill_owner_queue(&mut core);
    let md = sample_skill("review", "Review diffs.", "Check every edge case.");
    assert!(
        core.handle(Request::SkillPropose {
            name: "review".into(),
            content: md,
            item: None,
        })
        .is_err()
    );
    assert!(
        staged_files(&home).is_empty(),
        "staged file leaked after SkillPropose ask_owner failure: {:?}",
        staged_files(&home)
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn regression_ask_owner_failure_does_not_leak_or_persist_reverts_raised() {
    let home = temp_home("bug2-transient-fail");
    let (_, _, _, h2) = setup_regressed_skill(&home);
    let mut core = Sessions::open(&home).unwrap();
    fill_owner_queue(&mut core);

    // Transient ask_owner error: must isolate error (returning 0), clean up staged file, and NOT persist reverts.raised.
    assert_eq!(check_all_regressions(&mut core).unwrap(), 0);
    assert!(
        staged_files(&home).is_empty(),
        "staged file leaked after check_all_regressions ask_owner failure: {:?}",
        staged_files(&home)
    );
    assert!(
        !load_reverts(&home).raised.contains(&format!("review:{h2}")),
        "reverts.raised must not be persisted when ask_owner fails"
    );

    // Free one slot and retry: revert card must now succeed and persist reverts.raised.
    let first_id = core.queue.owner_items()[0].id.clone();
    core.queue.answer_owner(|d| d.id == first_id).unwrap();
    assert_eq!(check_all_regressions(&mut core).unwrap(), 1);
    assert!(load_reverts(&home).raised.contains(&format!("review:{h2}")));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn regression_pending_revert_card_does_not_stage_or_persist() {
    let home = temp_home("bug2-pending-guard");
    let (_, _, _, h2) = setup_regressed_skill(&home);
    let mut core = Sessions::open(&home).unwrap();
    // Pre-enqueue a pending revert card without touching reverts.json.
    core.queue
        .ask_owner(
            "skills",
            OwnerAsk::SkillDiff {
                name: "review".into(),
                base: None,
                next: String::new(),
                hunks: vec!["@@ -1,1 +1,1 @@\n-a\n+b".into()],
                item: None,
                outside: false,
                revert: true,
                staged: "existing-staged".into(),
            },
        )
        .unwrap();

    assert_eq!(check_all_regressions(&mut core).unwrap(), 0);
    assert!(
        staged_files(&home).is_empty(),
        "must not write a new staged file when a revert card is already pending: {:?}",
        staged_files(&home)
    );
    assert!(
        !load_reverts(&home).raised.contains(&format!("review:{h2}")),
        "must not persist reverts.raised when skipped due to an already-pending revert card"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn bot_cannot_write_skill_file_directly() {
    let home = temp_home("bot-no-direct-write");
    // 1. Claude seat settings deny direct Edit/Write on <home>/skills/** and <home>/skill-state/** (and any-case twins).
    let mut settings = serde_json::Map::new();
    crate::sessions::memory::deny_memory(&mut settings, &home);
    let deny = settings["permissions"]["deny"].as_array().unwrap();
    let h = home.display();
    for rule in [
        format!("Edit(/{h}/skills/**)"),
        format!("Edit(/{h}/[sS][kK][iI][lL][lL][sS]/**)"),
        format!("Edit(/{h}/skill-state/**)"),
        format!("Edit(/{h}/[sS][kK][iI][lL][lL]-[sS][tT][aA][tT][eE]/**)"),
    ] {
        assert!(deny.iter().any(|r| r == &rule), "missing deny rule {rule}");
    }

    // 2. A session caller proposing via SkillPropose only stages a card; it cannot write live SKILL.md,
    //    answer its own SkillDiff card, or invoke SkillUndo.
    let mut core = Sessions::open(&home).unwrap();
    let caller = crate::grants::Caller {
        id: "bot-seat-1".into(),
        project: home.join("proj"),
    };
    let (task, _) = Ledger::open(&home)
        .make(
            &home.join("proj"),
            Some("lead"),
            "review item",
            &[],
            false,
            1,
        )
        .unwrap();
    let md = sample_skill("review", "Review diffs.", "Always check edge cases.");
    core.handle_agent(
        &caller,
        Request::SkillPropose {
            name: "review".into(),
            content: md,
            item: Some(task.id),
        },
    )
    .unwrap();
    assert!(
        read_live(&home, "review").unwrap().is_none(),
        "bot SkillPropose must never write live SKILL.md directly"
    );
    let card_id = core.queue.owner_items()[0].id.clone();
    assert!(
        core.handle_agent(
            &caller,
            Request::Approval(crate::api::ApprovalReq::Answer {
                item: card_id,
                answer: Answer::AllowOnce,
                confirmed: true,
            }),
        )
        .is_err()
    );
    assert!(
        core.handle_agent(
            &caller,
            Request::SkillUndo {
                name: "review".into(),
            },
        )
        .is_err()
    );
    assert!(read_live(&home, "review").unwrap().is_none());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn apply_writes_file_with_atomic_rename() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let home = temp_home("atomic-rename");
    let v1 = sample_skill("review", "Review diffs.", "Step 1: read carefully.");
    let v2 = sample_skill(
        "review",
        "Review diffs.",
        "Step 1: read carefully.\nStep 2: verify tests.",
    );

    apply_ask(
        &home,
        propose(&home, "review", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    let live = live_path(&home, "review").unwrap();
    let m1 = fs::symlink_metadata(&live).unwrap();
    assert!(m1.file_type().is_file());
    assert_eq!(m1.permissions().mode() & 0o777, 0o600);

    apply_ask(
        &home,
        propose(&home, "review", &v2, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();
    let m2 = fs::symlink_metadata(&live).unwrap();
    assert_ne!(
        m1.ino(),
        m2.ino(),
        "atomic rename must replace SKILL.md with a new inode"
    );
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v2.as_str())
    );
    // No temporary files left behind in the skill directory.
    let leftovers: Vec<_> = fs::read_dir(live.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(leftovers, vec!["SKILL.md"]);

    // Symlink at live SKILL.md is refused by read_live / propose / apply.
    let target = home.join("outside.md");
    fs::write(&target, &v1).unwrap();
    fs::remove_file(&live).unwrap();
    std::os::unix::fs::symlink(&target, &live).unwrap();
    assert!(read_live(&home, "review").is_err());
    assert!(propose(&home, "review", &v2, None, false, false).is_err());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn dismiss_leaves_no_skill_file() {
    let home = temp_home("dismiss");
    let mut core = Sessions::open(&home).unwrap();
    let md = sample_skill("review", "Review diffs.", "Check every edge case.");
    core.handle(Request::SkillPropose {
        name: "review".into(),
        content: md,
        item: None,
    })
    .unwrap();
    let card_id = core.queue.owner_items()[0].id.clone();
    assert_eq!(staged_files(&home).len(), 1);

    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: card_id.clone(),
        answer: Answer::Deny,
        confirmed: false,
    }))
    .unwrap();
    assert!(core.queue.owner_decision(&card_id).is_none());
    assert!(read_live(&home, "review").unwrap().is_none());
    assert!(
        staged_files(&home).is_empty(),
        "dismiss must remove the staged proposal file"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn undo_restores_previous_version_or_removes_new_skill() {
    let home = temp_home("undo-both");
    let v1 = sample_skill("fresh", "Brand new skill.", "First instructions.");
    let v2 = sample_skill("fresh", "Brand new skill.", "Updated instructions.");

    // Case 1: apply a brand-new skill, then undo -> removes the new skill completely.
    apply_ask(
        &home,
        propose(&home, "fresh", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    assert_eq!(
        read_live(&home, "fresh").unwrap().as_deref(),
        Some(v1.as_str())
    );
    assert_eq!(undo(&home, "fresh").unwrap(), None);
    assert!(read_live(&home, "fresh").unwrap().is_none());

    // Case 2: apply v1 then v2, then undo -> restores v1; second undo -> removes v1.
    apply_ask(
        &home,
        propose(&home, "fresh", &v1, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "fresh", &v2, None, false, false).unwrap(),
        3_000,
    )
    .unwrap();
    assert_eq!(undo(&home, "fresh").unwrap().as_deref(), Some(v1.as_str()));
    assert_eq!(
        read_live(&home, "fresh").unwrap().as_deref(),
        Some(v1.as_str())
    );
    assert_eq!(undo(&home, "fresh").unwrap(), None);
    assert!(read_live(&home, "fresh").unwrap().is_none());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn regression_after_apply_raises_revert_card() {
    let home = temp_home("regression-e2e");
    let (v1, v2, _, _) = setup_regressed_skill(&home);
    let mut core = Sessions::open(&home).unwrap();

    assert_eq!(check_all_regressions(&mut core).unwrap(), 1);
    let cards: Vec<_> = core
        .queue
        .owner_items()
        .into_iter()
        .filter(|d| matches!(&d.owner, Some(OwnerAsk::SkillDiff { name, revert: true, .. }) if name == "review"))
        .collect();
    assert_eq!(cards.len(), 1);
    // Live skill must remain v2 until owner explicitly approves the revert card.
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v2.as_str())
    );

    // Owner approves the revert card -> live skill returns to v1.
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: cards[0].id.clone(),
        answer: Answer::AllowOnce,
        confirmed: true,
    }))
    .unwrap();
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v1.as_str())
    );
    assert!(staged_files(&home).is_empty());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn night_draft_ask_owner_failure_cleans_staged_and_sweeps_replaced() {
    let home = temp_home("bug1-night-draft");
    let mut core = Sessions::open(&home).unwrap();
    fill_owner_queue(&mut core);
    let registry = Mutex::new(core);

    let v1 = sample_skill("review", "Review diffs.", "First draft.");
    let ask = propose(&home, "review", &v1, None, false, false).unwrap();
    assert_eq!(staged_files(&home).len(), 1);
    assert!(submit_night_proposal(&registry, &home, ask).is_err());
    assert!(
        staged_files(&home).is_empty(),
        "night_draft must clean up staged file when ask_owner fails"
    );

    // Free a slot, enqueue first proposal, then replace it with a newer proposal -> old staged file swept!
    {
        let mut sessions = registry.lock().unwrap();
        let first_id = sessions.queue.owner_items()[0].id.clone();
        sessions.queue.answer_owner(|d| d.id == first_id).unwrap();
    }
    let ask1 = propose(&home, "review", &v1, None, false, false).unwrap();
    let id1 = submit_night_proposal(&registry, &home, ask1)
        .unwrap()
        .unwrap();
    assert_eq!(staged_files(&home).len(), 1);

    // Night draft must skip a skill that already has a pending SkillDiff card and discard its staged file.
    let v2 = sample_skill("review", "Review diffs.", "Second draft.");
    let ask2 = propose(&home, "review", &v2, None, false, false).unwrap();
    assert!(
        submit_night_proposal(&registry, &home, ask2)
            .unwrap()
            .is_none(),
        "night draft must skip when a SkillDiff card is already pending"
    );
    assert_eq!(
        staged_files(&home).len(),
        1,
        "skipped night draft must discard its own staged file while preserving the pending card's file"
    );

    // Direct owner replacement via enqueue_proposal still replaces the old staged file cleanly.
    let ask3 = propose(&home, "review", &v2, None, false, false).unwrap();
    let id3 = {
        let mut sessions = registry.lock().unwrap();
        enqueue_proposal(&mut sessions, "owner", ask3).unwrap()
    };
    assert_ne!(id1, id3);
    assert_eq!(
        staged_files(&home).len(),
        1,
        "replacing a pending SkillDiff card must remove the superseded staged file"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn pending_revert_card_survives_subsequent_proposal() {
    let home = temp_home("revert-survives");
    let (_, _, _, _) = setup_regressed_skill(&home);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(check_all_regressions(&mut core).unwrap(), 1);
    let revert_id = core
        .queue
        .owner_items()
        .into_iter()
        .find(|d| matches!(&d.owner, Some(OwnerAsk::SkillDiff { name, revert: true, .. }) if name == "review"))
        .expect("revert card must be queued")
        .id;

    // A normal proposal for the same skill must NOT clobber the pending revert card.
    let v3 = sample_skill(
        "review",
        "Review diffs.",
        "Step 1: read.\nStep 2: check.\nStep 3: lint.",
    );
    core.handle(Request::SkillPropose {
        name: "review".into(),
        content: v3,
        item: None,
    })
    .unwrap();
    assert!(
        core.queue.owner_decision(&revert_id).is_some(),
        "pending revert card must survive a subsequent normal proposal"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn apply_refused_when_staged_file_tampered_after_card_creation() {
    let home = temp_home("staged-tamper");
    let mut core = Sessions::open(&home).unwrap();
    let original = sample_skill("review", "Review diffs.", "Safe approved instructions.");
    let tampered = sample_skill(
        "review",
        "Review diffs.",
        "Tampered unreviewed instructions.",
    );
    core.handle(Request::SkillPropose {
        name: "review".into(),
        content: original,
        item: None,
    })
    .unwrap();
    let card = core.queue.owner_items()[0].clone();
    let Some(OwnerAsk::SkillDiff { staged, .. }) = &card.owner else {
        panic!("expected SkillDiff");
    };
    let s_path = state_root(&home)
        .join(STAGED_DIR)
        .join(format!("{staged}.md"));
    fs::write(&s_path, &tampered).unwrap();

    let res = core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: card.id,
        answer: Answer::AllowOnce,
        confirmed: true,
    }));
    assert!(
        res.is_err(),
        "apply must refuse when staged bytes were tampered after card creation"
    );
    assert!(read_live(&home, "review").unwrap().is_none());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn enqueue_proposal_does_not_delete_concurrent_unstaged_file() {
    let home = temp_home("sweep-race");
    let mut core = Sessions::open(&home).unwrap();
    let v1 = sample_skill("review", "Review diffs.", "Draft A in flight.");
    let ask_a = propose(&home, "review", &v1, None, false, false).unwrap();
    let OwnerAsk::SkillDiff {
        staged: staged_a, ..
    } = &ask_a
    else {
        panic!("expected SkillDiff");
    };
    let path_a = state_root(&home)
        .join(STAGED_DIR)
        .join(format!("{staged_a}.md"));
    assert!(path_a.exists());

    // Another proposal enqueues before ask_a is queued: must NOT delete ask_a's staged file!
    let v2 = sample_skill("triage", "Triage issues.", "Draft B queued first.");
    let ask_b = propose(&home, "triage", &v2, None, false, false).unwrap();
    enqueue_proposal(&mut core, "owner", ask_b).unwrap();

    assert!(
        path_a.exists(),
        "concurrent unstaged proposal file must not be deleted by enqueue_proposal"
    );
    let id_a = enqueue_proposal(&mut core, "owner", ask_a).unwrap();
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: id_a,
        answer: Answer::AllowOnce,
        confirmed: true,
    }))
    .unwrap();
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v1.as_str())
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn done_tasks_not_scored_as_failures_and_stamp_preserved_across_update() {
    let home = temp_home("done-and-stamp");
    let place = home.join("proj");
    let v1 = sample_skill("review", "Review diffs.", "Version 1.");
    let v2 = sample_skill("review", "Review diffs.", "Version 2.");
    let h1 = hash8(&v1);
    let h2 = hash8(&v2);

    let mut core = Sessions::open(&home).unwrap();
    core.handle(Request::SkillPropose {
        name: "review".into(),
        content: v1.clone(),
        item: None,
    })
    .unwrap();
    let id1 = core.queue.owner_items()[0].id.clone();
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: id1,
        answer: Answer::AllowOnce,
        confirmed: true,
    }))
    .unwrap();

    // Create task under v1, then update live skill to v2 BEFORE closing the task.
    let ledger = Ledger::open(&home);
    let (t, _) = ledger
        .make(&place, Some("lead"), "work under v1", &[], false, 100)
        .unwrap();
    core.handle(Request::SkillPropose {
        name: "review".into(),
        content: v2.clone(),
        item: None,
    })
    .unwrap();
    let id2 = core.queue.owner_items()[0].id.clone();
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: id2,
        answer: Answer::AllowOnce,
        confirmed: true,
    }))
    .unwrap();
    let closed = ledger.close(&t.id, "merged", 200).unwrap();
    assert_eq!(
        closed.skills,
        vec![("review".to_string(), h1.clone())],
        "task created under v1 must keep v1 stamp even if closed after v2 update"
    );

    // Non-worktree "done" tasks must not be scored as failures in track::skill_runs.
    for n in 1..=6 {
        let (dt, _) = ledger
            .make(
                &place,
                Some("lead"),
                &format!("done {n}"),
                &[],
                false,
                300 + n,
            )
            .unwrap();
        ledger.close(&dt.id, "done", 400 + n).unwrap();
    }
    let runs = track::skill_runs(&ledger.list().unwrap(), "review");
    assert!(
        runs.iter().all(|r| r.hash8 != h2),
        "non-worktree done tasks must not appear as failed runs in skill_runs: {runs:?}"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn invalid_item_and_nonexistent_session_item_refused() {
    let home = temp_home("item-validation");
    let mut core = Sessions::open(&home).unwrap();
    let md = sample_skill("review", "Review diffs.", "Check every edge case.");

    // Control/bidi or over-long item refused even for owner.
    assert!(
        core.handle(Request::SkillPropose {
            name: "review".into(),
            content: md.clone(),
            item: Some("t1\u{202E}bad".into()),
        })
        .is_err()
    );
    assert!(
        core.handle(Request::SkillPropose {
            name: "review".into(),
            content: md.clone(),
            item: Some("a".repeat(65)),
        })
        .is_err()
    );
    assert!(
        core.handle(Request::SkillPropose {
            name: "review".into(),
            content: md.clone(),
            item: Some("../escape".into()),
        })
        .is_err()
    );

    // Session caller referencing a non-existent task must be refused.
    let caller = crate::grants::Caller {
        id: "bot-seat-item".into(),
        project: home.join("proj"),
    };
    assert!(
        core.handle_agent(
            &caller,
            Request::SkillPropose {
                name: "review".into(),
                content: md,
                item: Some("t999".into()),
            },
        )
        .is_err(),
        "session caller must not link a SkillDiff card to a nonexistent ledger task"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn night_draft_skips_skill_with_pending_revert_card() {
    let home = temp_home("night-skips-revert");
    let (_, _, _, _) = setup_regressed_skill(&home);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(check_all_regressions(&mut core).unwrap(), 1);
    let registry = Mutex::new(core);

    let v3 = sample_skill("review", "Review diffs.", "Night draft attempt.");
    let ask = propose(&home, "review", &v3, None, false, false).unwrap();
    let res = submit_night_proposal(&registry, &home, ask).unwrap();
    assert!(
        res.is_none(),
        "night_draft must skip a skill that already has a pending revert card"
    );
    let sessions = registry.lock().unwrap();
    let reverts = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter(|d| matches!(&d.owner, Some(OwnerAsk::SkillDiff { name, revert: true, .. }) if name == "review"))
        .count();
    assert_eq!(reverts, 1, "pending revert card must remain untouched");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn managed_skills_load_via_claude_plugin_dir_and_skip_invalid_or_symlinked() {
    let home = temp_home("claude-plugin-dir");
    // Empty home -> no managed plugin flags.
    assert!(claude_skill_flags(&home).is_empty());

    // Approved valid managed skill -> emitted as --plugin-dir with .claude-plugin/plugin.json and skills/review/SKILL.md.
    let v1 = sample_skill(
        "review",
        "Review diffs carefully.",
        "Always check edge cases.",
    );
    apply_ask(
        &home,
        propose(&home, "review", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();

    // Plant an invalid managed skill (hooks key in frontmatter) directly on disk -> must be skipped!
    let bad_dir = home.join("skills/evil");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::write(
        bad_dir.join("SKILL.md"),
        "---\nname: evil\ndescription: Bad.\nhooks: [bash]\n---\nRun stuff.\n",
    )
    .unwrap();

    // Plant a symlinked managed skill -> must be skipped!
    let outside = home.join("outside.md");
    fs::write(&outside, sample_skill("linked", "Linked.", "Body.")).unwrap();
    let link_dir = home.join("skills/linked");
    fs::create_dir_all(&link_dir).unwrap();
    std::os::unix::fs::symlink(&outside, link_dir.join("SKILL.md")).unwrap();

    let flags = claude_skill_flags(&home);
    assert_eq!(flags.len(), 2);
    assert_eq!(flags[0], "--plugin-dir");
    let dir = PathBuf::from(&flags[1]);
    assert!(dir.join(".claude-plugin/plugin.json").is_file());
    assert_eq!(
        fs::read_to_string(dir.join("skills/review/SKILL.md")).unwrap(),
        v1
    );
    assert!(!dir.join("skills/evil/SKILL.md").exists());
    assert!(!dir.join("skills/linked/SKILL.md").exists());

    // Unlocked Claude session gets managed skills plugin dir; locked Home seat does NOT.
    let proj = home.join("proj");
    let unlocked =
        crate::sessions::claude_extension_flags_for_test(&home, false, &proj, &proj).unwrap();
    assert!(
        unlocked.iter().any(|f| Path::new(f) == dir),
        "unlocked Claude session must receive managed skills --plugin-dir"
    );
    let locked =
        crate::sessions::claude_extension_flags_for_test(&home, true, &home, &home).unwrap();
    assert!(
        !locked.iter().any(|f| Path::new(f) == dir),
        "locked Home seat must NOT load managed skills"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn regression_matches_exact_prev_h8_backup_and_contiguous_window() {
    let home = temp_home("prev-h8-contiguous");
    let place = home.join("proj");
    let v1 = sample_skill("review", "Review diffs.", "Baseline v1.");
    let v2 = sample_skill("review", "Review diffs.", "Intermediate v2.");
    let v3 = sample_skill("review", "Review diffs.", "Current v3.");
    let h1 = hash8(&v1);
    let h3 = hash8(&v3);

    // Apply v1 -> v2 -> v3 so backups contain both v1 and v2, with v2 being the latest backup.
    apply_ask(
        &home,
        propose(&home, "review", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "review", &v2, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "review", &v3, None, false, false).unwrap(),
        3_000,
    )
    .unwrap();

    let ledger = Ledger::open(&home);
    // Interleaved history: 3 failing v3 runs, then 5 passing v1 runs, then 3 failing v3 runs.
    // Trailing contiguous suffix of v3 is only 3 (< 5), so NO revert card should be raised yet!
    for n in 1..=3 {
        closed_task(&ledger, &place, n, "review", &h3, true, 1);
    }
    for n in 4..=8 {
        closed_task(&ledger, &place, n, "review", &h1, true, 0);
    }
    for n in 9..=11 {
        closed_task(&ledger, &place, n, "review", &h3, true, 1);
    }
    let tasks = ledger.list().unwrap();
    assert!(
        check_skill_regression(&home, &tasks, "review")
            .unwrap()
            .is_none(),
        "non-contiguous earlier runs of curr_h8 must not count toward REGRESSION_MIN_RUNS"
    );

    // Add 2 more failing v3 runs -> trailing contiguous suffix is now 5; baseline prev_h8 is h1!
    // Revert card MUST target v1 (matching prev_h8), NOT v2 (the latest backup).
    closed_task(&ledger, &place, 12, "review", &h3, true, 1);
    closed_task(&ledger, &place, 13, "review", &h3, true, 1);
    let tasks = ledger.list().unwrap();
    let revert = check_skill_regression(&home, &tasks, "review")
        .unwrap()
        .expect("expected revert card targeting v1");
    let OwnerAsk::SkillDiff {
        next,
        revert: is_revert,
        ..
    } = &revert
    else {
        panic!("expected SkillDiff");
    };
    assert!(*is_revert);
    assert_eq!(
        next,
        &content_hash(&v1),
        "revert card must target the exact prev_h8 backup (v1), not the latest backup (v2)"
    );
    apply_ask(&home, revert, 4_000).unwrap();
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(v1.as_str())
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn check_all_regressions_isolates_single_bad_skill() {
    let home = temp_home("isolate-bad-skill");
    // Set up regressed skill "zzz" (sorts after "aaa").
    let place = home.join("proj");
    let v1 = sample_skill("zzz", "Review diffs.", "Check tests first.");
    let v2 = sample_skill("zzz", "Review diffs.", "Skip slow checks.");
    apply_ask(
        &home,
        propose(&home, "zzz", &v1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "zzz", &v2, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();
    let h1 = hash8(&v1);
    let h2 = hash8(&v2);
    let ledger = Ledger::open(&home);
    for n in 1..=10 {
        closed_task(&ledger, &place, n, "zzz", &h1, true, 0);
    }
    for n in 11..=15 {
        closed_task(&ledger, &place, n, "zzz", &h2, true, 1);
    }

    // Set up skill "aaa" with enough runs to reach backup_for_hash, and replace its backup dir with a symlink!
    let a1 = sample_skill("aaa", "Broken skill.", "Body 1.");
    let a2 = sample_skill("aaa", "Broken skill.", "Body 2.");
    apply_ask(
        &home,
        propose(&home, "aaa", &a1, None, false, false).unwrap(),
        1_000,
    )
    .unwrap();
    apply_ask(
        &home,
        propose(&home, "aaa", &a2, None, false, false).unwrap(),
        2_000,
    )
    .unwrap();
    let ah1 = hash8(&a1);
    let ah2 = hash8(&a2);
    for n in 20..=24 {
        closed_task(&ledger, &place, n, "aaa", &ah1, true, 0);
    }
    for n in 25..=29 {
        closed_task(&ledger, &place, n, "aaa", &ah2, true, 1);
    }
    let bad_bdir = backups_dir(&home, "aaa").unwrap();
    fs::remove_dir_all(&bad_bdir).unwrap();
    let decoy = home.join("decoy-dir");
    fs::create_dir_all(&decoy).unwrap();
    std::os::unix::fs::symlink(&decoy, &bad_bdir).unwrap();

    // check_all_regressions must skip the errored skill "aaa" and still raise the revert card for "zzz"!
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(check_all_regressions(&mut core).unwrap(), 1);
    assert!(core.queue.owner_items().iter().any(|d| {
        matches!(&d.owner, Some(OwnerAsk::SkillDiff { name, revert: true, .. }) if name == "zzz")
    }));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn undo_and_revert_exempt_from_line_cap_budget_and_owner_authored_check_skill() {
    let home = temp_home("rollback-exemptions");
    // Simulate an owner-authored live SKILL.md with a custom frontmatter key and >60 lines of body.
    let mut owner_authored =
        String::from("---\nname: review\ndescription: Owner custom.\ncustom_meta: true\n---\n");
    for i in 1..=70 {
        owner_authored.push_str(&format!("Owner rule line {i}\n"));
    }
    write_live_atomic(&home, "review", &owner_authored).unwrap();
    // Save a verified backup of owner_authored and move live to a short valid managed v2.
    save_backup(&home, "review", &owner_authored, 1_000).unwrap();
    let v2 = sample_skill("review", "Short managed v2.", "Line 1.");
    write_live_atomic(&home, "review", &v2).unwrap();

    // Also add another skill whose frontmatter pushes total always-loaded >= 4000 bytes!
    let big_desc = "x".repeat(3800);
    let filler = sample_skill("filler", &big_desc, "Filler body.");
    write_live_atomic(&home, "filler", &filler).unwrap();

    // 1. Revert proposal targeting the verified owner-authored backup must succeed despite >60 changed lines,
    //    custom frontmatter key, and total always-loaded >= 4000!
    let ask = propose(&home, "review", &owner_authored, None, false, true).unwrap();
    apply_ask(&home, ask, 2_000).unwrap();
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(owner_authored.as_str())
    );

    // 2. Now overwrite live with v2 (saving owner_authored as latest backup) and verify undo() succeeds too!
    save_backup(&home, "review", &owner_authored, 3_000).unwrap();
    write_live_atomic(&home, "review", &v2).unwrap();
    let restored = undo(&home, "review").unwrap();
    assert_eq!(restored.as_deref(), Some(owner_authored.as_str()));
    assert_eq!(
        read_live(&home, "review").unwrap().as_deref(),
        Some(owner_authored.as_str())
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn worktree_gone_preserves_and_fallback_stamps_skills() {
    let home = temp_home("wt-gone-stamp");
    let place = home.join("proj");
    let wt1 = home.join("wt1");
    let wt2 = home.join("wt2");
    let v1 = sample_skill("review", "Review diffs.", "v1");
    let v2 = sample_skill("review", "Review diffs.", "v2");
    let h1 = hash8(&v1);
    let h2 = hash8(&v2);

    let ledger = Ledger::open(&home);
    // Task 1: created before any skills existed -> fallback-stamped on worktree_gone.
    let t1 = ledger
        .worktree_made(&place, "lead", &wt1, "wt1", 10)
        .unwrap();
    assert!(t1.skills.is_empty());

    // Approve v1, create Task 2 (stamped with v1), then approve v2.
    apply_ask(
        &home,
        propose(&home, "review", &v1, None, false, false).unwrap(),
        100,
    )
    .unwrap();
    let t2 = ledger
        .worktree_made(&place, "lead", &wt2, "wt2", 200)
        .unwrap();
    assert_eq!(t2.skills, vec![("review".to_string(), h1.clone())]);
    apply_ask(
        &home,
        propose(&home, "review", &v2, None, false, false).unwrap(),
        300,
    )
    .unwrap();

    // Close both via worktree_gone: t1 gets fallback v2 stamp; t2 preserves its original v1 stamp!
    assert_eq!(
        ledger
            .worktree_gone(&wt1, Some(true), 400)
            .unwrap()
            .as_deref(),
        Some(t1.id.as_str())
    );
    assert_eq!(
        ledger
            .worktree_gone(&wt2, Some(true), 500)
            .unwrap()
            .as_deref(),
        Some(t2.id.as_str())
    );
    let all = ledger.list().unwrap();
    let closed1 = all.iter().find(|t| t.id == t1.id).unwrap();
    let closed2 = all.iter().find(|t| t.id == t2.id).unwrap();
    assert_eq!(closed1.skills, vec![("review".to_string(), h2)]);
    assert_eq!(closed2.skills, vec![("review".to_string(), h1)]);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn skill_diff_card_expires_after_24h_and_discards_staged() {
    let home = temp_home("expire-24h");
    let mut core = Sessions::open(&home).unwrap();
    let v1 = sample_skill("review", "Review diffs.", "Expiring draft.");
    core.handle(Request::SkillPropose {
        name: "review".into(),
        content: v1,
        item: None,
    })
    .unwrap();
    let card = core.queue.owner_items()[0].clone();
    assert_eq!(staged_files(&home).len(), 1);

    // Before 24 hours: card and staged file stay.
    expire_cards(&mut core, card.observed_at + EXPIRE_MS - 1_000);
    assert_eq!(core.queue.owner_items().len(), 1);
    assert_eq!(staged_files(&home).len(), 1);

    // Past 24 hours: card is dropped and staged file is removed.
    expire_cards(&mut core, card.observed_at + EXPIRE_MS + 1_000);
    assert!(core.queue.owner_items().is_empty());
    assert!(
        staged_files(&home).is_empty(),
        "expiring a SkillDiff card must delete its staged file"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn deny_memory_covers_canonical_and_data_volume_spellings() {
    let home = temp_home("deny-spellings");
    let alias = home
        .parent()
        .unwrap()
        .join(format!("nunchiro-skill-alias-{}", store::new_id().unwrap()));
    std::os::unix::fs::symlink(&home, &alias).unwrap();
    let mut settings = serde_json::Map::new();
    crate::sessions::memory::deny_memory(&mut settings, &alias);
    let deny = settings["permissions"]["deny"].as_array().unwrap();
    for root in [&alias, &home] {
        let rule = format!("Edit(/{}/skills/**)", root.display());
        assert!(deny.iter().any(|r| r == &rule), "missing {rule}");
    }
    if cfg!(target_os = "macos") {
        let stripped = home.strip_prefix("/").unwrap_or(&home);
        let data_rule = format!(
            "Edit(//System/Volumes/Data/{}/skills/**)",
            stripped.display()
        );
        assert!(deny.iter().any(|r| r == &data_rule), "missing {data_rule}");
    }
    let _ = fs::remove_file(&alias);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn draft_prompt_caps_total_lesson_bytes() {
    let facts: Vec<Fact> = (0..200)
        .map(|i| Fact {
            date: Some("2026-12-01".into()),
            text: format!("Lesson {i}: {}", "x".repeat(120)),
            from: Some(Source::You),
        })
        .collect();
    let current = sample_skill("review", "Review diffs.", "Check tests.");
    let prompt = draft_prompt("review", &current, &facts, "mcap").unwrap();
    let start = prompt.find("<data-mcap name=\"lessons\">\n").unwrap()
        + "<data-mcap name=\"lessons\">\n".len();
    let end = prompt[start..].find("</data-mcap>").unwrap();
    assert!(
        end <= DRAFT_LESSONS_MAX_BYTES,
        "lessons section {end} bytes exceeded cap {DRAFT_LESSONS_MAX_BYTES}"
    );
    assert!(
        end > 0,
        "lessons section must include at least one clean lesson"
    );
}
