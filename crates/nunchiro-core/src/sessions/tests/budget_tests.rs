//! Q6 budget-cap removal upgrade tests (pending budget cards retired on load + reported once in Digest;
//! stored budget-stop markers cleared without auto-resuming stopped sessions or re-running missed schedules)
//! and usage-check panic-guard test.
use super::*;
use crate::ledger::{Ledger, goal};
use serde_json::json;

/// Q6 upgrade (T-12 c): a ledger saved with a cap-stopped goal and a pending budget card retires the budget card
/// on load (persisted out of queue.json), emits one Digest line, clears the cap-stop marker so the goal is
/// eligible again, and does NOT auto-resume stopped sessions or re-run missed schedules.
#[test]
fn upgrade_retires_pending_budget_cards_and_cap_stop_without_auto_resume() {
    let home = fs::canonicalize(scratch("q6-upgrade")).unwrap();
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();

    // Seed a legacy queue.json containing one pending budget card and one unrelated approval card.
    let mut q = queue::Queue::open(&home).unwrap();
    q.ask_owner(
        "s1",
        queue::OwnerAsk::Approval {
            subject: crate::approval::SubjectKind::Widget,
            name: "keep".into(),
            level: crate::approval::Level::Read,
            hash: "h1".into(),
        },
    )
    .unwrap();
    drop(q);
    let mut qdisk: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
    qdisk["owner"].as_array_mut().unwrap().push(json!({
        "id": "b1",
        "session_id": "s1",
        "scope": "owner",
        "kind": "owner",
        "text": "The goal run of proj: 20 of 25% of the week used.",
        "choices": [],
        "sources": ["owner"],
        "observed_at": 1000,
        "actionable": true,
        "reconciled": false,
        "hook_event_id": null,
        "owner": {
            "type": "budget",
            "place": project,
            "scope": "run",
            "key": 1000,
            "limit": 25,
            "used": 20,
            "lines": ["Claude · Default: 20 of 25% of its week"]
        }
    }));
    fs::write(
        home.join("queue.json"),
        serde_json::to_vec_pretty(&qdisk).unwrap(),
    )
    .unwrap();

    // Seed a legacy ledger.json with run_budget, day_budget, day.out=true, and a cap-stopped running goal
    // (stopped set by budget.halted=true, stop_at absent) plus a second project whose goal actually passed stop_at.
    let timed_out = home.join("timed");
    fs::create_dir_all(&timed_out).unwrap();
    let timed_out = fs::canonicalize(&timed_out).unwrap();
    let ledger_json = json!({
        "version": 1,
        "next": 1,
        "tasks": [],
        "places": {
            project.to_string_lossy().to_string(): {
                "way": "team",
                "seats": "ask",
                "run_budget": 10,
                "day_budget": 20,
                "day": { "date": 20_000, "out": true },
                "direction": {
                    "goal": "Ship v2",
                    "by": "s1",
                    "at": 1000,
                    "started": 1000,
                    "stopped": 2000,
                    "budget": { "out": true, "halted": true }
                }
            },
            timed_out.to_string_lossy().to_string(): {
                "way": "team",
                "seats": "ask",
                "direction": {
                    "goal": "Overnight pass",
                    "by": "s2",
                    "at": 1000,
                    "started": 1000,
                    "stop": "07:00",
                    "stop_at": 1500,
                    "stopped": 1500,
                    "budget": { "out": true, "halted": true }
                }
            }
        }
    });
    fs::write(
        home.join("ledger.json"),
        serde_json::to_vec_pretty(&ledger_json).unwrap(),
    )
    .unwrap();

    // Seed a legacy closed/stopped session in sessions.json (must NOT auto-resume on open).
    let initial = Sessions::open(&home).unwrap();
    let retired = initial.queue.owner_items();
    assert_eq!(
        retired.len(),
        1,
        "pending budget card retired, approval kept"
    );
    assert!(matches!(
        retired[0].owner,
        Some(queue::OwnerAsk::Approval { .. })
    ));

    // One Digest line reports the retired cap card.
    let digest = crate::digest::build(&[], initial.digest_inputs(), 0);
    let budget_lines: Vec<_> = digest
        .lines
        .iter()
        .filter(|l| l.text.contains("budget cap card"))
        .collect();
    assert_eq!(budget_lines.len(), 1, "one digest line: {budget_lines:?}");

    // Cap-stopped goal is now eligible again (`stopped` cleared, `seat_gate` Ok).
    let p = Ledger::open(&home).place(&project);
    let d = p.direction.as_ref().unwrap();
    assert!(d.stopped.is_none(), "cap-only stop cleared: {d:?}");
    assert!(goal::seat_gate(&p, queue::now_ms()).is_ok());

    // Goal whose stop_at genuinely passed stays stopped.
    let tp = Ledger::open(&home).place(&timed_out);
    let td = tp.direction.as_ref().unwrap();
    assert_eq!(
        td.stopped,
        Some(1500),
        "real stop_at stop preserved: {td:?}"
    );
    assert!(goal::seat_gate(&tp, queue::now_ms()).is_err());

    // Stored files were cleaned: reopening does not re-emit the retired card digest line.
    assert!(initial.entries.is_empty(), "no sessions auto-started");
    drop(initial);
    let reopened = Sessions::open(&home).unwrap();
    let digest2 = crate::digest::build(&[], reopened.digest_inputs(), 0);
    assert!(
        digest2
            .lines
            .iter()
            .all(|l| !l.text.contains("budget cap card")),
        "retired card line emitted once on upgrade, not on subsequent opens"
    );

    fs::remove_dir_all(home).unwrap();
}

/// The usage check's "one at a time" flag is cleared when its thread panics, so a later tick reads again.
#[test]
fn a_panicking_usage_check_clears_its_flag() {
    static FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    let ended = std::thread::spawn(|| {
        let _busy = super::super::seats::ClearOnDrop(&FLAG);
        panic!("a usage read that failed");
    })
    .join();
    assert!(ended.is_err());
    assert!(!FLAG.load(std::sync::atomic::Ordering::SeqCst));
}
