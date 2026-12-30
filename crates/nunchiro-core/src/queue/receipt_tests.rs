use super::receipt::{
    CHANGED_AFTER, Effect, MAX_RECEIPTS, Receipt, ReceiptRing, UNDO_WINDOW_MS, has_outward_effect,
    is_receipt_ask,
};
use super::{OwnerAsk, Queue};
use crate::api::Request;
use crate::loops::{Loops, draft, row_hash};
use serde_json::json;
use std::path::PathBuf;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-receipts-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_owner_asks() -> Vec<(&'static str, OwnerAsk)> {
    let row = draft("promise", "Mina", "send notes", None, "test").unwrap();
    let run = crate::schedule::Run {
        kind: crate::api::AgentKind::Claude,
        project: PathBuf::from("/p"),
        label: "Helper".into(),
        model: None,
        effort: None,
        task: Some("work".into()),
        teammate: None,
        level: None,
    };
    let when = crate::schedule::When {
        at: "09:00".into(),
        daily: true,
        days: vec![],
    };
    vec![
        (
            "approval",
            OwnerAsk::Approval {
                subject: crate::approval::SubjectKind::Widget,
                name: "w".into(),
                level: crate::approval::Level::Read,
                hash: "h".into(),
            },
        ),
        (
            "permission_answers",
            OwnerAsk::PermissionAnswers {
                project: "/p".into(),
            },
        ),
        ("lead_accounts", OwnerAsk::LeadAccounts),
        (
            "setup",
            OwnerAsk::Setup {
                path: "/p".into(),
                hash: "h".into(),
            },
        ),
        (
            "codex_reset",
            OwnerAsk::CodexReset {
                folder: None,
                account: "a".into(),
                reason: "r".into(),
            },
        ),
        (
            "merge",
            OwnerAsk::Merge {
                task: "t1".into(),
                title: "t".into(),
                place: "/p".into(),
                revision: "abc".into(),
                learned: vec![],
                reason: None,
            },
        ),
        (
            "goal",
            OwnerAsk::Goal {
                place: "/p".into(),
                lead: "l".into(),
                from: "Chief".into(),
                text: "ship".into(),
            },
        ),
        (
            "stall",
            OwnerAsk::Stall {
                task: "t1".into(),
                title: "t".into(),
                place: "/p".into(),
                seat: "s".into(),
                error: None,
            },
        ),
        (
            "schedule_add",
            OwnerAsk::Schedule {
                change: "add".into(),
                id: None,
                run: run.clone(),
                when: when.clone(),
                place: "/p".into(),
                line: "l".into(),
                reason: None,
            },
        ),
        (
            "schedule_failed",
            OwnerAsk::Schedule {
                change: "failed".into(),
                id: Some("e1".into()),
                run: run.clone(),
                when: when.clone(),
                place: "/p".into(),
                line: "l".into(),
                reason: Some("boom".into()),
            },
        ),
        (
            "outward",
            OwnerAsk::Outward {
                tool: "mcp__mail__send".into(),
                args: json!({"to": ["a@example.com"]}),
                source: None,
                new_domains: vec![],
                from: "Chief".into(),
                hash: "h".into(),
                yes_at: None,
                lines: vec![],
                effect: None,
                effect_id: None,
            },
        ),
        (
            "loop_add",
            OwnerAsk::Loop {
                change: "add".into(),
                row: row.clone(),
                from: "Chief".into(),
                why: None,
            },
        ),
        (
            "loop_close",
            OwnerAsk::Loop {
                change: "close".into(),
                row: row.clone(),
                from: "Chief".into(),
                why: Some("done".into()),
            },
        ),
        (
            "loop_overdue",
            OwnerAsk::Loop {
                change: "overdue".into(),
                row,
                from: String::new(),
                why: None,
            },
        ),
        (
            "tidy",
            OwnerAsk::Tidy {
                teammate: "m1".into(),
                name: "Scout".into(),
                file: "USER.md".into(),
                place: "/p".into(),
            },
        ),
        (
            "night_tidy",
            OwnerAsk::NightTidy {
                bots: vec!["m1".into()],
                place: "/p".into(),
            },
        ),
        (
            "session_close",
            OwnerAsk::SessionClose {
                from: "l".into(),
                target: "s".into(),
                label: "l".into(),
                place: "/p".into(),
                why: "done".into(),
            },
        ),
        (
            "trigger",
            OwnerAsk::Trigger {
                name: "tr".into(),
                on: crate::schedule::triggers::Source::Github,
                github: None,
                run,
                line: "l".into(),
                place: "/p".into(),
            },
        ),
        (
            "playbook",
            OwnerAsk::Playbook {
                place: "/p".into(),
                text: String::new(),
                hash: "h".into(),
                changes: "c".into(),
                full: vec![],
                cut: false,
                unreadable: false,
            },
        ),
        (
            "roadmap",
            OwnerAsk::Roadmap {
                place: "/p".into(),
                text: "1. Ship · open".into(),
            },
        ),
        (
            "design",
            OwnerAsk::Design {
                place: "/p".into(),
                question: "q?".into(),
                options: vec!["a".into()],
            },
        ),
        (
            "goal_end",
            OwnerAsk::GoalEnd {
                place: "/p".into(),
                goal: "g".into(),
                at: 1,
                started: None,
            },
        ),
        (
            "bot",
            OwnerAsk::Bot {
                name: "Notes".into(),
                job: "j".into(),
                why: "w".into(),
                from: "Chief".into(),
                place: "/p".into(),
            },
        ),
        (
            "item_ask",
            OwnerAsk::ItemAsk {
                source: None,
                task: "t1".into(),
                title: "t".into(),
                place: "/p".into(),
                ask_id: "a1".into(),
                text: "q".into(),
                options: vec![],
                by: "s".into(),
            },
        ),
        ("seal_agent_browser", OwnerAsk::SealAgentBrowser),
        (
            "effect_unknown",
            OwnerAsk::EffectUnknown {
                effect_id: "eff-1".into(),
                op: "calendar_create".into(),
                target: "calendar:Work".into(),
                at: 1,
            },
        ),
        (
            "face_offer",
            OwnerAsk::FaceOffer {
                bot: "b1".into(),
                bot_name: "Scout".into(),
                from: "Chief".into(),
                place: "/p".into(),
                stage: None,
                sha256: None,
                accent: None,
                extra: None,
            },
        ),
        (
            "skill_install",
            OwnerAsk::SkillInstall {
                name: "s".into(),
                bundle: "b".into(),
                source: "dir".into(),
                expected: "x".into(),
                findings: vec![],
                ceiling: "read_only_no_outbound".into(),
            },
        ),
        (
            "config_change",
            OwnerAsk::ConfigChange {
                before: nunchiro_wire::staffing::Style::Balanced,
                after: nunchiro_wire::staffing::Style::OnePlan,
                why: "why".into(),
                expected: "x".into(),
                model_adopt: None,
            },
        ),
        (
            "skill_diff",
            OwnerAsk::SkillDiff {
                name: "s".into(),
                base: None,
                next: String::new(),
                hunks: vec![],
                item: None,
                outside: false,
                revert: false,
                staged: String::new(),
            },
        ),
        (
            "install",
            OwnerAsk::Install {
                key: "k".into(),
                name: "n".into(),
                job: "j".into(),
                group: crate::templates::TemplateGroup::Code,
                subject: None,
                place: "/p".into(),
                hash: "h".into(),
                source_dir: None,
                parts: vec![],
                reach: crate::caps::Reach::default(),
                staged_by_owner: false,
                staged_by_label: None,
                details: crate::templates::InstallDetails::default(),
                imported: false,
                dropped: vec![],
            },
        ),
        (
            "step",
            OwnerAsk::Step {
                space: "sp".into(),
                verb: crate::browser::Verb::Click { index: 1 },
                label: "Send".into(),
                fields: vec![],
                url: "https://example.com".into(),
                shot: "ab".into(),
                state: "st".into(),
                note: None,
                hands: None,
            },
        ),
        (
            "lease",
            OwnerAsk::Lease {
                space: "sp".into(),
                host: "example.com".into(),
                note: None,
                hands: None,
            },
        ),
        (
            "handoff",
            OwnerAsk::Handoff {
                space: "sp".into(),
                reason: crate::browser::step::HandoffReason::Pay,
                label: "Buy".into(),
                host: "shop.example.com".into(),
                link: None,
                hands: None,
            },
        ),
        (
            "machine_policy",
            OwnerAsk::MachinePolicy {
                target: crate::machines::meta::MetaTarget::ThisMac,
                patch: crate::machines::policy::PolicyPatch::default(),
                reason: "r".into(),
                summary: "s".into(),
                from: "Main".into(),
                place: "/p".into(),
            },
        ),
        ("unknown", OwnerAsk::Unknown),
    ]
}

#[test]
fn receipt_kinds_hold_no_outward_effect() {
    let asks = sample_owner_asks();
    let receipt_names: Vec<&str> = asks
        .iter()
        .filter(|(_, ask)| is_receipt_ask(ask))
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(
        receipt_names,
        [
            "stall",
            "schedule_failed",
            "loop_add",
            "loop_close",
            "loop_overdue",
            "tidy",
            "roadmap"
        ]
    );
    for (name, ask) in &asks {
        if is_receipt_ask(ask) {
            assert!(
                !has_outward_effect(ask),
                "receipt kind {name} must never hold an outward effect"
            );
        }
        if has_outward_effect(ask) {
            assert!(
                !is_receipt_ask(ask),
                "outward/grant kind {name} must never become a receipt"
            );
        }
    }
    // Every Effect variant itself carries no outward effect.
    let effects = [
        Effect::LoopAdd {
            loop_id: "L1".into(),
            row_hash: "h".into(),
        },
        Effect::LoopClose {
            loop_id: "L1".into(),
            row_hash: "h".into(),
        },
        Effect::LoopOverdue {
            loop_id: "L1".into(),
        },
        Effect::Roadmap {
            place: "/p".into(),
            before: None,
            after_hash: "h".into(),
        },
        Effect::Tidy {
            teammate: "m1".into(),
            name: "Scout".into(),
            file: "USER.md".into(),
            place: "/p".into(),
            before: None,
            after_hash: None,
        },
        Effect::Stall {
            task: "t1".into(),
            place: "/p".into(),
        },
        Effect::ScheduleFailed {
            entry: "e1".into(),
            place: "/p".into(),
        },
        Effect::Unknown,
    ];
    for eff in effects {
        assert!(!eff.is_outward(), "{eff:?} must not have an outward effect");
    }
}

#[test]
fn undo_reverts_loop_add() {
    let home = temp_home("undo-loop-add");
    let loops = Loops::open(&home);
    let now = 1_000_000;
    let added = loops
        .add(
            draft("promise", "Mina Park", "send Q4 notes", None, "Chief").unwrap(),
            now,
        )
        .unwrap();
    assert_eq!(loops.list().unwrap().len(), 1);

    let mut ring = ReceiptRing::open(&home);
    let r = Receipt::new(
        "rcpt-1".into(),
        now,
        format!("Added open loop {}", added.id),
        None,
        None,
        None,
        Effect::LoopAdd {
            loop_id: added.id.clone(),
            row_hash: row_hash(&added),
        },
    );
    assert!(r.is_undoable(now + 1000));
    ring.push(r, now);
    ring.save(&home).unwrap();

    let undone = ring.undo(&home, "rcpt-1", now + 5_000).unwrap();
    assert_eq!(undone.undone_at, Some(now + 5_000));
    assert!(!undone.is_undoable(now + 5_001));
    assert!(
        loops.list().unwrap().is_empty(),
        "undoing loop_add must remove the added loop"
    );

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn undoable_row_survives_ring_full() {
    let now = 10_000_000;
    let mut ring = ReceiptRing::with_cap(4);
    let undoable = Receipt::new(
        "rcpt-undoable".into(),
        now,
        "Added open loop L1".into(),
        None,
        None,
        None,
        Effect::LoopAdd {
            loop_id: "L1".into(),
            row_hash: "abc".into(),
        },
    );
    ring.push(undoable, now);

    // Flood the ring well past capacity with non-undoable rows.
    for i in 0..(MAX_RECEIPTS.min(20) + 10) {
        let non_undo = Receipt::new(
            format!("rcpt-stall-{i}"),
            now + i as u64 + 1,
            format!("Task t{i} stalled"),
            None,
            None,
            None,
            Effect::Stall {
                task: format!("t{i}"),
                place: "/p".into(),
            },
        );
        ring.push(non_undo, now + i as u64 + 1);
    }

    assert_eq!(ring.rows().len(), 4, "ring stays bounded at capacity");
    assert!(
        ring.get("rcpt-undoable").is_some(),
        "active undoable receipt must survive ring eviction when non-undoable rows fill the ring"
    );

    // Once the 24h window passes, the expired receipt becomes eligible for eviction.
    let expired_now = now + UNDO_WINDOW_MS + 1;
    for i in 100..105 {
        let non_undo = Receipt::new(
            format!("rcpt-stall-{i}"),
            expired_now + i as u64,
            format!("Task t{i} stalled"),
            None,
            None,
            None,
            Effect::Stall {
                task: format!("t{i}"),
                place: "/p".into(),
            },
        );
        ring.push(non_undo, expired_now + i as u64);
    }
    assert!(
        ring.get("rcpt-undoable").is_none(),
        "expired receipt is evicted normally once 24h window closes"
    );
}

#[test]
fn unknown_effect_offers_no_undo() {
    let now = 5_000_000;
    let unknown_eff: Effect = serde_json::from_value(json!({
        "type": "future_effect_from_newer_core",
        "payload": 42
    }))
    .unwrap();
    assert_eq!(unknown_eff, Effect::Unknown);
    assert!(!unknown_eff.is_reversible());

    let r = Receipt::new(
        "rcpt-unknown".into(),
        now,
        "Future receipt".into(),
        None,
        None,
        None,
        unknown_eff,
    );
    assert!(!r.is_undoable(now));
    assert!(!r.view(now).undoable);

    // Even a deserialized receipt with a spoofed future undo_until stays non-undoable fail-closed.
    let crafted: Receipt = serde_json::from_value(json!({
        "id": "rcpt-crafted",
        "at": now,
        "text": "Crafted",
        "group": "notes",
        "kind": "future",
        "undo_until": now + UNDO_WINDOW_MS,
        "effect": { "type": "future_magic" }
    }))
    .unwrap();
    assert!(!crafted.is_undoable(now));
    assert!(!crafted.view(now).undoable);

    let home = temp_home("unknown-no-undo");
    let mut ring = ReceiptRing::open(&home);
    ring.push(crafted, now);
    assert!(ring.undo(&home, "rcpt-crafted", now + 1).is_err());
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn undo_expires_after_24h_and_refuses_when_data_moved() {
    let home = temp_home("expiry-and-moved");
    let loops = Loops::open(&home);
    let now = 2_000_000;
    let first = loops
        .add(
            draft("waiting", "Alex", "reply", None, "Chief").unwrap(),
            now,
        )
        .unwrap();
    let second = loops
        .add(
            draft("promise", "Dana", "deck", None, "Chief").unwrap(),
            now,
        )
        .unwrap();

    let mut ring = ReceiptRing::open(&home);
    ring.push(
        Receipt::new(
            "r-expire".into(),
            now,
            "Added L1".into(),
            None,
            None,
            None,
            Effect::LoopAdd {
                loop_id: first.id.clone(),
                row_hash: row_hash(&first),
            },
        ),
        now,
    );
    ring.push(
        Receipt::new(
            "r-moved".into(),
            now,
            "Added L2".into(),
            None,
            None,
            None,
            Effect::LoopAdd {
                loop_id: second.id.clone(),
                row_hash: row_hash(&second),
            },
        ),
        now,
    );

    // 24h expiry: at exactly now + UNDO_WINDOW_MS, Undo is no longer offered or accepted.
    assert!(
        ring.get("r-expire")
            .unwrap()
            .is_undoable(now + UNDO_WINDOW_MS - 1)
    );
    assert!(
        !ring
            .get("r-expire")
            .unwrap()
            .is_undoable(now + UNDO_WINDOW_MS)
    );
    assert!(ring.undo(&home, "r-expire", now + UNDO_WINDOW_MS).is_err());

    // Data moved after receipt: closing L2 changes its state, so Undo returns exact message and leaves L2 closed.
    loops.close(&second.id, now + 100).unwrap();
    let err = ring.undo(&home, "r-moved", now + 200).unwrap_err();
    assert_eq!(err, CHANGED_AFTER);
    assert!(
        loops.list().unwrap().iter().all(|r| r.id != second.id),
        "refused undo must not reopen or mutate L2"
    );

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn receipt_undo_request_is_owner_local_only_in_access_table() {
    use crate::access::{
        AgentAccess, BrowserAccess, HomeLockedAccess, OwnerAccess, PeerAccess, RouteKind,
        TokenAccess, access_row,
    };
    let req = Request::ReceiptUndo { id: "r1".into() };
    let row = access_row(&req);
    assert_eq!(row.owner, OwnerAccess::Any);
    assert_eq!(row.agent_session, AgentAccess::Deny);
    assert_eq!(row.token_session, TokenAccess::Never);
    assert_eq!(row.home_locked, HomeLockedAccess::Deny);
    assert_eq!(row.paired_browser, BrowserAccess::Deny);
    assert_eq!(row.peer_machine, PeerAccess::LocalOnly);
    assert_eq!(row.route, RouteKind::LocalOnly);
    let home = temp_home("queue-receipts");
    let q = Queue::open(&home).unwrap();
    assert!(q.receipt_views(1).is_empty());
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn undo_reverts_loop_close_and_roadmap_and_refuses_moved_roadmap() {
    let home = temp_home("undo-close-roadmap");
    let proj = temp_home("undo-roadmap-proj");
    let now = 3_000_000;

    // Loop close + undo reopens loop cleanly.
    let loops = Loops::open(&home);
    let added = loops
        .add(
            draft("promise", "Mina", "ship docs", None, "Chief").unwrap(),
            now,
        )
        .unwrap();
    let closed = loops.close(&added.id, now + 10).unwrap();
    assert!(loops.list().unwrap().is_empty());
    let mut ring = ReceiptRing::open(&home);
    ring.push(
        Receipt::new(
            "r-close".into(),
            now + 10,
            "Closed L1".into(),
            None,
            None,
            None,
            Effect::LoopClose {
                loop_id: closed.id.clone(),
                row_hash: row_hash(&closed),
            },
        ),
        now + 10,
    );
    ring.undo(&home, "r-close", now + 20).unwrap();
    assert_eq!(loops.list().unwrap().len(), 1);

    // Roadmap apply + undo removes file when none existed before, and refuses if file moved.
    let (before, after_hash) =
        crate::project_notes::apply_roadmap_receipt(&home, &proj, "1. Ship · open").unwrap();
    assert!(before.is_none());
    ring.push(
        Receipt::new(
            "r-roadmap".into(),
            now + 30,
            "Updated roadmap".into(),
            None,
            Some(proj.clone()),
            None,
            Effect::Roadmap {
                place: proj.clone(),
                before,
                after_hash,
            },
        ),
        now + 30,
    );
    ring.undo(&home, "r-roadmap", now + 40).unwrap();
    assert!(!proj.join(".nunchiro/notes/roadmap.md").exists());

    // Now apply again, mutate file externally, and confirm Undo refuses with exact message.
    let (before2, after_hash2) =
        crate::project_notes::apply_roadmap_receipt(&home, &proj, "1. Ship v2 · open").unwrap();
    ring.push(
        Receipt::new(
            "r-roadmap-moved".into(),
            now + 50,
            "Updated roadmap v2".into(),
            None,
            Some(proj.clone()),
            None,
            Effect::Roadmap {
                place: proj.clone(),
                before: before2,
                after_hash: after_hash2,
            },
        ),
        now + 50,
    );
    std::fs::write(
        proj.join(".nunchiro/notes/roadmap.md"),
        "# Edited by owner\n",
    )
    .unwrap();
    let err = ring.undo(&home, "r-roadmap-moved", now + 60).unwrap_err();
    assert_eq!(err, CHANGED_AFTER);
    assert_eq!(
        std::fs::read_to_string(proj.join(".nunchiro/notes/roadmap.md")).unwrap(),
        "# Edited by owner\n"
    );

    crate::project_notes::forget(&home);
    let _ = std::fs::remove_dir_all(home);
    let _ = std::fs::remove_dir_all(proj);
}

#[test]
fn schedule_failed_survives_full_undoable_ring() {
    let now = 20_000_000;
    let mut ring = ReceiptRing::with_cap(MAX_RECEIPTS);
    for i in 0..MAX_RECEIPTS {
        ring.push(
            Receipt::new(
                format!("rcpt-undo-{i}"),
                now + i as u64,
                format!("Added open loop L{i}"),
                None,
                None,
                None,
                Effect::LoopAdd {
                    loop_id: format!("L{i}"),
                    row_hash: format!("h{i}"),
                },
            ),
            now + i as u64,
        );
    }
    ring.push(
        Receipt::new(
            "rcpt-sched-e1".into(),
            now + MAX_RECEIPTS as u64 + 1,
            "Schedule failed: Nightly".into(),
            Some("exit 1".into()),
            Some(PathBuf::from("/p")),
            None,
            Effect::ScheduleFailed {
                entry: "e1".into(),
                place: PathBuf::from("/p"),
            },
        ),
        now + MAX_RECEIPTS as u64 + 1,
    );
    assert!(
        ring.has_schedule_failed("e1"),
        "failed-schedule notice must never be silently dropped when 256 active undoable rows fill the ring"
    );
    assert!(
        ring.get("rcpt-undo-0").is_some(),
        "active undoable rows must remain protected"
    );
    // Pushing one more undoable row onto the full ring must evict exactly one oldest undoable row
    // and must NEVER drop the operational ScheduleFailed notice.
    ring.push(
        Receipt::new(
            "rcpt-undo-extra".into(),
            now + MAX_RECEIPTS as u64 + 2,
            "Added open loop L-extra".into(),
            None,
            None,
            None,
            Effect::LoopAdd {
                loop_id: "L-extra".into(),
                row_hash: "h-extra".into(),
            },
        ),
        now + MAX_RECEIPTS as u64 + 2,
    );
    assert!(
        ring.has_schedule_failed("e1"),
        "failed-schedule notice must survive subsequent undoable pushes on a full ring"
    );
    assert!(
        ring.get("rcpt-undo-0").is_none(),
        "oldest undoable row should be evicted to make room for the incoming undoable row"
    );
    assert!(
        ring.get("rcpt-undo-1").is_some(),
        "only one undoable row should be evicted per incoming undoable push"
    );
    assert!(
        ring.get("rcpt-undo-extra").is_some(),
        "incoming undoable row must be stored"
    );
    assert_eq!(ring.rows().len(), MAX_RECEIPTS + 1);
}

#[test]
fn stripped_applied_tidy_never_becomes_can_tidy_notice() {
    let now = 40_000_000;
    let mut ring = ReceiptRing::with_cap(MAX_RECEIPTS);
    ring.push(
        Receipt::new(
            "rcpt-tidy-applied".into(),
            now,
            "Tidied Scout's MEMORY.md".into(),
            None,
            Some(PathBuf::from("/p")),
            None,
            Effect::Tidy {
                teammate: "m1".into(),
                name: "Scout".into(),
                file: "MEMORY.md".into(),
                place: PathBuf::from("/p"),
                before: Some("old memory content".into()),
                after_hash: Some("deadbeef".into()),
            },
        ),
        now,
    );
    // Trigger expiry-driven strip_before after 24h.
    let expired_now = now + UNDO_WINDOW_MS + 1;
    ring.push(
        Receipt::new(
            "rcpt-other".into(),
            expired_now,
            "Other note".into(),
            None,
            None,
            None,
            Effect::Unknown,
        ),
        expired_now,
    );
    let row = ring.get("rcpt-tidy-applied").expect("history row kept");
    assert!(
        !row.view(expired_now).can_tidy,
        "expired applied-tidy receipt must not become a Tidy now notice"
    );
    assert!(
        !row.effect.is_notice(),
        "expired applied-tidy receipt must not be classified as an operational notice"
    );
    assert!(
        !ring.clear_tidy_notice("m1", "MEMORY.md"),
        "clear_tidy_notice must not delete applied-tidy history rows"
    );
    assert!(
        ring.take_tidy_notice("rcpt-tidy-applied").is_err(),
        "take_tidy_notice must refuse applied-tidy history rows"
    );
}

#[test]
fn save_enforces_2mib_budget_for_large_tidy_snapshots_and_strips_expired_before() {
    let home = temp_home("budget-12kb");
    let now = 30_000_000;
    let payload = "a".repeat(12 * 1024);
    let mut ring = ReceiptRing::with_cap(MAX_RECEIPTS);
    for i in 0..MAX_RECEIPTS {
        ring.push(
            Receipt::new(
                format!("rcpt-tidy-{i}"),
                now + i as u64,
                format!("Tidied Scout's MEMORY.md #{i}"),
                None,
                Some(PathBuf::from("/p")),
                None,
                Effect::Tidy {
                    teammate: format!("m{i}"),
                    name: "Scout".into(),
                    file: "MEMORY.md".into(),
                    place: PathBuf::from("/p"),
                    before: Some(payload.clone()),
                    after_hash: Some(format!("hash-{i}")),
                },
            ),
            now + i as u64,
        );
    }
    ring.save(&home)
        .expect("256 x 12 KB Tidy snapshots must save cleanly within the 2 MiB file budget");
    let meta = std::fs::metadata(home.join("receipts.json")).unwrap();
    assert!(
        meta.len() <= 2 * 1024 * 1024,
        "receipts.json must stay strictly within 2 MiB cap"
    );
    let reloaded = ReceiptRing::open(&home);
    let newest = reloaded
        .get(&format!("rcpt-tidy-{}", MAX_RECEIPTS - 1))
        .unwrap();
    assert!(
        newest.is_undoable(now + MAX_RECEIPTS as u64 + 1),
        "newest active tidy snapshot must remain undoable"
    );
    let oldest = reloaded.get("rcpt-tidy-0").unwrap();
    assert!(
        !oldest.is_undoable(now + MAX_RECEIPTS as u64 + 1),
        "oldest pruned snapshot must fail closed as non-undoable"
    );

    // Expired before payload is stripped on save/prune.
    let mut ring2 = ReceiptRing::with_cap(MAX_RECEIPTS);
    ring2.push(
        Receipt::new(
            "rcpt-old-roadmap".into(),
            now,
            "Updated roadmap".into(),
            None,
            Some(PathBuf::from("/p")),
            None,
            Effect::Roadmap {
                place: PathBuf::from("/p"),
                before: Some(payload),
                after_hash: "h".into(),
            },
        ),
        now,
    );
    let after_expiry = now + UNDO_WINDOW_MS + 1;
    ring2.push(
        Receipt::new(
            "rcpt-trigger-prune".into(),
            after_expiry,
            "Overdue loop".into(),
            None,
            None,
            None,
            Effect::LoopOverdue {
                loop_id: "L9".into(),
            },
        ),
        after_expiry,
    );
    ring2.save(&home).unwrap();
    let reloaded2 = ReceiptRing::open(&home);
    match &reloaded2.get("rcpt-old-roadmap").unwrap().effect {
        Effect::Roadmap { before, .. } => assert!(
            before.is_none(),
            "expired receipt before payload must be stripped on save"
        ),
        other => panic!("unexpected effect: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn apply_tidy_records_undoable_receipt_and_undo_tidy_restores_or_refuses_if_moved() {
    use crate::sessions::Sessions;
    use crate::team::{Source, Team, Teammate};
    use std::sync::Mutex;

    let home = temp_home("undo-tidy-e2e");
    let team = Team::open(&home);
    let mate = team
        .save(
            None,
            Teammate {
                id: String::new(),
                name: "Scout".into(),
                job: "tracks notes".into(),
                kind: crate::api::AgentKind::Claude,
                agent: None,
                model: None,
                effort: None,
                project: None,
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
            },
        )
        .unwrap()
        .remove(0);
    let mem = team.bot_memory(&mate.id).unwrap();
    let now = crate::queue::now_ms();
    mem.add("Keep tests green.", Source::You, None, now)
        .unwrap();
    mem.add("Old log line to prune.", Source::You, None, now + 1)
        .unwrap();
    let before_bytes = std::fs::read_to_string(team.memory(&mate.id)).unwrap();
    let (facts, base) = mem.tidy_input().unwrap();
    let kept_only: Vec<_> = facts
        .iter()
        .filter(|f| f.text == "Keep tests green.")
        .cloned()
        .collect();
    assert!(
        mem.keep_tidy(kept_only, &base, "haiku", 10, now + 2)
            .unwrap()
    );

    let registry = Mutex::new(Sessions::open(&home).unwrap());
    let apply_json = format!(
        r#"{{"op":"memory_tidy","apply":{{"{}":{{"drop":["Old log line to prune."]}}}}}}"#,
        mate.id
    );
    crate::team::window(&registry, &home, serde_json::from_str(&apply_json).unwrap()).unwrap();
    let after_bytes = std::fs::read_to_string(team.memory(&mate.id)).unwrap();
    assert_ne!(after_bytes, before_bytes);

    let rcpt = registry
        .lock()
        .unwrap()
        .queue
        .receipts()
        .iter()
        .find(|r| {
            matches!(
                &r.effect,
                Effect::Tidy {
                    teammate,
                    before: Some(_),
                    after_hash: Some(_),
                    ..
                } if teammate == &mate.id
            )
        })
        .cloned()
        .expect("applying a tidy that rewrites MEMORY.md must record an undoable Tidy receipt");

    // Undo restores exact before bytes and must NOT turn the applied tidy into a "Tidy now" notice.
    let undone = registry
        .lock()
        .unwrap()
        .queue
        .undo_receipt(&rcpt.id, now + 5_000)
        .unwrap();
    assert!(
        !undone.view(now + 5_000).can_tidy,
        "undone applied-tidy receipt must never show Tidy now"
    );
    assert!(!undone.effect.is_notice());
    assert_eq!(
        std::fs::read_to_string(team.memory(&mate.id)).unwrap(),
        before_bytes
    );

    // Apply a second tidy, edit MEMORY.md externally, and verify Undo refuses with CHANGED_AFTER.
    let (facts2, base2) = mem.tidy_input().unwrap();
    let kept2: Vec<_> = facts2
        .iter()
        .filter(|f| f.text == "Keep tests green.")
        .cloned()
        .collect();
    assert!(
        mem.keep_tidy(kept2, &base2, "haiku", 10, now + 6_000)
            .unwrap()
    );
    crate::team::window(&registry, &home, serde_json::from_str(&apply_json).unwrap()).unwrap();
    let rcpt2 = registry
        .lock()
        .unwrap()
        .queue
        .receipts()
        .iter()
        .rev()
        .find(|r| {
            matches!(
                &r.effect,
                Effect::Tidy {
                    teammate,
                    before: Some(_),
                    after_hash: Some(_),
                    ..
                } if teammate == &mate.id
            )
        })
        .cloned()
        .unwrap();

    std::fs::write(team.memory(&mate.id), "# Edited externally\n").unwrap();
    let err = registry
        .lock()
        .unwrap()
        .queue
        .undo_receipt(&rcpt2.id, now + 7_000)
        .unwrap_err();
    assert_eq!(err, CHANGED_AFTER);
    assert_eq!(
        std::fs::read_to_string(team.memory(&mate.id)).unwrap(),
        "# Edited externally\n"
    );

    // Oversize-memory Tidy notice exposes can_tidy=true and digest_tidy wakes the teammate and consumes the notice.
    let notice = Receipt::new(
        "rcpt-tidy-notice".into(),
        now + 8_000,
        "Scout's MEMORY.md is over the 6 KB its brief quotes".into(),
        None,
        Some(team.home()),
        None,
        Effect::Tidy {
            teammate: mate.id.clone(),
            name: mate.name.clone(),
            file: "MEMORY.md".into(),
            place: team.home(),
            before: None,
            after_hash: None,
        },
    );
    assert!(notice.view(now + 8_000).can_tidy);
    assert!(!rcpt2.view(now + 8_000).can_tidy);
    {
        let mut sessions = registry.lock().unwrap();
        sessions.queue.record_receipt(notice).unwrap();
        sessions.digest_tidy("rcpt-tidy-notice").unwrap();
        assert!(
            sessions
                .queue
                .receipts()
                .iter()
                .all(|r| r.id != "rcpt-tidy-notice")
        );
        assert_eq!(sessions.goal_wakes.len(), 1);
        assert_eq!(sessions.goal_wakes[0].0, mate.id);
        assert!(sessions.goal_wakes[0].1.contains("tidy MEMORY.md now"));
    }

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn legacy_receipt_owner_items_stay_in_digest_even_under_card_mode() {
    let mk = |id: &str, text: &str, owner: serde_json::Value| -> super::Decision {
        serde_json::from_value(json!({
            "id": id, "session_id": "s", "scope": "owner", "kind": "owner", "text": text, "choices": [],
            "sources": ["owner"], "observed_at": 50, "actionable": true, "reconciled": false,
            "hook_event_id": null, "owner": owner,
        }))
        .unwrap()
    };
    let card_modes = crate::digest::modes(Some(&json!({
        "notes": "card",
        "schedules": "card",
        "stalls": "card"
    })));
    let legacy_items = vec![
        mk(
            "i-tidy",
            "Scout's MEMORY.md is over 6 KB",
            json!({"type":"tidy","teammate":"m1","name":"Scout","file":"MEMORY.md","place":"/p"}),
        ),
        mk(
            "i-roadmap",
            "propose roadmap",
            json!({"type":"roadmap","place":"/p","text":"1. Ship · open"}),
        ),
        mk(
            "i-stall",
            "task t1 is stuck",
            json!({"type":"stall","task":"t1","title":"Tax","place":"/p","seat":"Builder"}),
        ),
        mk(
            "i-sched-fail",
            "run schedule again",
            json!({"type":"schedule","change":"failed","id":"e1","run":{"kind":"claude","project":"/p","label":"x"},
                   "when":{"at":"09:00","daily":true},"place":"/p","line":"x","reason":"exit 1"}),
        ),
    ];
    let inputs = crate::digest::Inputs {
        owner: legacy_items,
        modes: card_modes,
        shows: "first".into(),
        ..crate::digest::Inputs::default()
    };
    let d = crate::digest::build(&[], inputs, 0);
    assert_eq!(d.cards, 0, "receipt-kind items never enter Decisions cards");
    assert_eq!(
        d.lines.len(),
        4,
        "legacy receipt-kind owner items must remain visible in Digest even when modes are set to card"
    );
}
