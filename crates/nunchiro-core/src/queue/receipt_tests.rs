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
                group: crate::templates::TemplateGroup::Coding,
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
            },
        ),
        (
            "lease",
            OwnerAsk::Lease {
                space: "sp".into(),
                host: "example.com".into(),
                note: None,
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
