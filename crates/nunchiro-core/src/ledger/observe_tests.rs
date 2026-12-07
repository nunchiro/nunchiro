//! O2-07 tests: observed worktree + PR-open triggers, no commit trigger, `orch.items = "off"` rollback.
use crate::api::AgentKind;
use crate::ledger::{Ledger, Link, ObservedSession, PrSeen, items_enabled};
use crate::pr_live;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn temp_home(tag: &str) -> PathBuf {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-o207-obs-{tag}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn obs(id: &str, label: &str, project: PathBuf, cwd: PathBuf) -> ObservedSession {
    ObservedSession {
        id: id.into(),
        label: label.into(),
        project,
        cwd,
        kind: AgentKind::Claude,
    }
}

#[test]
fn observe_pr_open_creates_observed_item_and_attaches_to_existing_with_dedup_and_64_cap() {
    let home = temp_home("pr-open");
    let proj = home.join("repo");
    let wt = home.join("wt-1");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&wt).unwrap();

    // Trigger 2 (create): session opens a PR with no open Work Item -> creates auto item with session as writer.
    let s1 = obs("s1", "Builder-1", proj.clone(), wt.clone());
    let created = pr_live::observe_pr_url(
        &home,
        &s1,
        "https://github.com/nunchiro/nunchiro/pull/460",
        false,
        100,
    )
    .unwrap()
    .expect("observed item created");
    assert!(created.auto);
    assert!(created.is_code_item());
    assert_eq!(created.seats.len(), 1);
    assert_eq!(created.seats[0].session, "s1");
    assert!(created.seats[0].writes);
    assert_eq!(created.worktrees, vec![wt.clone()]);
    assert_eq!(
        created.links,
        vec![Link::Pr {
            repo: "nunchiro/nunchiro".into(),
            number: 460,
            seen: PrSeen::Open,
            seen_at: 100,
        }]
    );
    let seq1 = created.seq;

    // Trigger 2 (attach by session): same session opens another PR -> attaches to existing item, bumps seq.
    let attached = pr_live::observe_pr_url(
        &home,
        &s1,
        "https://github.com/nunchiro/nunchiro/pull/461",
        true,
        200,
    )
    .unwrap()
    .expect("attached to existing item");
    assert_eq!(attached.id, created.id);
    assert_eq!(attached.links.len(), 2);
    assert!(attached.seq > seq1);
    assert_eq!(Ledger::open(&home).list().unwrap().len(), 1);

    // Trigger 2 (attach by worktree + dedup): another session in the same worktree updates PR #461 state.
    let s2 = obs("s2", "Builder-2", proj.clone(), wt.clone());
    let deduped = pr_live::observe_pr_url(
        &home,
        &s2,
        "https://github.com/nunchiro/nunchiro/pull/461",
        false,
        300,
    )
    .unwrap()
    .expect("attached by worktree");
    assert_eq!(deduped.id, created.id);
    assert_eq!(deduped.links.len(), 2, "PR link deduped by repo+number");
    assert!(matches!(
        &deduped.links[1],
        Link::Pr {
            number: 461,
            seen: PrSeen::Open,
            ..
        }
    ));

    // Cap at 64 links enforced cleanly.
    for n in 1000u32..1062 {
        pr_live::observe_pr_url(
            &home,
            &s1,
            &format!("https://github.com/nunchiro/nunchiro/pull/{n}"),
            false,
            400 + u64::from(n),
        )
        .unwrap();
    }
    let err = pr_live::observe_pr_url(
        &home,
        &s1,
        "https://github.com/nunchiro/nunchiro/pull/9999",
        false,
        9000,
    )
    .unwrap_err();
    assert!(
        err.contains("64"),
        "expected 64-link cap refusal, got: {err}"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn observe_worktree_records_creating_session_as_writer() {
    let home = temp_home("wt-open");
    let proj = home.join("repo");
    let wt = home.join("wt-feat");
    let s1 = obs("sess-wt", "Lead", proj.clone(), proj.clone());
    let ledger = Ledger::open(&home);

    let item = ledger
        .observe_worktree(&proj, None, &wt, "feat-auth", Some(&s1), true, 50)
        .unwrap();
    assert!(item.auto);
    assert!(item.is_code_item());
    assert_eq!(item.worktrees, vec![wt.clone()]);
    assert_eq!(item.seats.len(), 1);
    assert_eq!(item.seats[0].session, "sess-wt");
    assert!(item.seats[0].writes);
    assert_eq!(item.seats[0].worktree, Some(wt));

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn orch_items_off_disables_observed_pr_trigger_and_commits_never_create_items() {
    let home = temp_home("off-and-no-commit");
    let proj = home.join("repo");
    fs::create_dir_all(&proj).unwrap();

    // Default is on.
    assert!(items_enabled(&home));

    // Explicit rollback: orch.items = "off".
    fs::write(
        home.join("settings.json"),
        serde_json::json!({"features": {"orch.items": "off"}}).to_string(),
    )
    .unwrap();
    assert!(!items_enabled(&home));

    let s1 = obs("s-off", "Agent", proj.clone(), proj.clone());
    let res = pr_live::observe_pr_url(
        &home,
        &s1,
        "https://github.com/nunchiro/nunchiro/pull/777",
        false,
        10,
    )
    .unwrap();
    assert!(
        res.is_none(),
        "orch.items=off must not create observed items"
    );
    assert!(Ledger::open(&home).list().unwrap().is_empty());

    // §7 Decision 7: plain git commits NEVER trigger observed Work Item creation even when orch.items="on".
    fs::write(
        home.join("settings.json"),
        serde_json::json!({"features": {"orch.items": "on"}}).to_string(),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&proj)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    fs::write(proj.join("a.txt"), "hello\n").unwrap();
    run(&["add", "a.txt"]);
    run(&["commit", "-q", "-m", "initial"]);
    assert!(
        Ledger::open(&home).list().unwrap().is_empty(),
        "commits must never auto-create Work Items (§7 Decision 7)"
    );

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn observe_pr_open_never_matches_readonly_reviewer_seat() {
    let home = temp_home("sf9-reviewer-pr");
    let proj = home.join("repo");
    let wt = home.join("wt-review");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&wt).unwrap();
    let ledger = Ledger::open(&home);

    // Code item with a writer and a read-only reviewer seat.
    let (task, _) = ledger
        .make(&proj, None, "Item under review", &[], false, 10)
        .unwrap();
    ledger.attach(&task.id, &wt, 11).unwrap();
    ledger
        .seat_on(&task.id, "writer-1", "Builder", Some(&wt), 12, &|_| true)
        .unwrap();
    ledger
        .seat_with_write(
            &task.id,
            "rev-1",
            "Reviewer",
            Some(&wt),
            13,
            &|_| true,
            false,
            None,
        )
        .unwrap();
    let before = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert!(
        before
            .seats
            .iter()
            .any(|s| s.session == "rev-1" && !s.writes),
        "reviewer seat must be read-only"
    );

    // Reviewer opens an unrelated PR from project root -> MUST NOT attach to `task`.
    let rev_root = obs("rev-1", "Reviewer", proj.clone(), proj.clone());
    let created = pr_live::observe_pr_url(
        &home,
        &rev_root,
        "https://github.com/nunchiro/nunchiro/pull/888",
        false,
        50,
    )
    .unwrap()
    .expect("separate observed item created");
    assert_ne!(
        created.id, task.id,
        "read-only reviewer PR must not attach to item under review"
    );
    let after = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert!(
        after.links.is_empty(),
        "item under review must remain free of reviewer's unrelated PR"
    );

    // Reviewer opening an unrelated PR even while cwd is the reviewed worktree -> STILL must not attach.
    let rev_wt = obs("rev-1", "Reviewer", proj.clone(), wt.clone());
    let created2 = pr_live::observe_pr_url(
        &home,
        &rev_wt,
        "https://github.com/nunchiro/nunchiro/pull/889",
        false,
        60,
    )
    .unwrap()
    .expect("separate observed item created");
    assert_ne!(created2.id, task.id);

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn handoff_auto_writer_respects_orch_items_off() {
    let home = temp_home("sf8-handoff-off");
    let proj = home.join("repo");
    let wt = home.join("wt-auto");
    let ledger = Ledger::open(&home);

    let creator = obs("lead-1", "Lead", proj.clone(), proj.clone());
    let item = ledger
        .observe_worktree(&proj, None, &wt, "auto-wt", Some(&creator), true, 10)
        .unwrap();

    // Disable orch.items -> handoff_auto_writer must be a no-op.
    fs::write(
        home.join("settings.json"),
        serde_json::json!({"features": {"orch.items": "off"}}).to_string(),
    )
    .unwrap();
    let child = obs("child-1", "Builder", proj.clone(), wt.clone());
    let handed = ledger
        .handoff_auto_writer(&item.id, "lead-1", &child, &wt, 20)
        .unwrap();
    assert!(
        !handed,
        "handoff_auto_writer must not run when orch.items is off"
    );
    let persisted = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == item.id)
        .unwrap();
    assert_eq!(persisted.seats[0].session, "lead-1");

    let _ = fs::remove_dir_all(&home);
}
