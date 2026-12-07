use super::*;
use crate::digest::{Inputs, build, modes};
use crate::liveness::shadow::{Mode, mode, on};
use std::fs;
use std::path::PathBuf;

const M: u64 = 60_000;

fn scratch(tag: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/ns-o210-l-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn sample_task(id: &str, place: &Path, lead: Option<&str>, seats: &[(&str, bool)]) -> Task {
    let seats_json: Vec<_> = seats
        .iter()
        .enumerate()
        .map(|(i, (sid, writes))| {
            serde_json::json!({
                "session": sid,
                "name": if *writes { "Builder" } else { "Reviewer" },
                "role": if *writes { "builder" } else { "reviewer" },
                "writes": writes,
                "at": (i + 1) as u64
            })
        })
        .collect();
    serde_json::from_value(serde_json::json!({
        "id": id,
        "place": place,
        "title": "Fix parser",
        "lead": lead,
        "seats": seats_json,
        "created": 1,
        "updated": 1
    }))
    .unwrap()
}

fn resting(name: &str, last: u64) -> LiveSeat {
    LiveSeat {
        name: name.into(),
        live: true,
        last,
        ..LiveSeat::default()
    }
}

#[test]
fn liveness_orch_kernel_default_is_live_and_shadow_rolls_back() {
    assert_eq!(mode(None), Mode::Live);
    assert_eq!(mode(Some("live")), Mode::Live);
    assert_eq!(mode(Some("shadow")), Mode::Shadow);
    assert_eq!(mode(Some("off")), Mode::Off);
    assert!(on(None));
    assert!(on(Some("live")));
    assert!(on(Some("shadow")));
    assert!(!on(Some("off")));
}

#[test]
fn liveness_carbon_note_a_coordinator_held_unknown_over_5m_emits_hold_digest() {
    let task = sample_task("t1", Path::new("/p"), Some("lead"), &[("w", true)]);
    let mut coord = resting("Lead", 0);
    coord.queued = Some(("row-c".into(), 10 * M));
    let facts = BTreeMap::from([
        ("w".into(), resting("Builder", 0)),
        ("L".into(), coord.clone()),
    ]);
    let leads: LiveLeads = BTreeMap::from([("lead".into(), ("L".into(), coord))]);
    let mut mem = Memory::default();
    // At 5 min exact: no hold digest yet (> 5 min required).
    let item_5 = live_item_of(&task, true, "r1", &facts, &leads, None, 15 * M);
    let acts_5 = plan_live(&[(&task, item_5)], &facts, &mut mem, 15 * M);
    assert!(
        !acts_5
            .iter()
            .any(|a| matches!(a, LiveAction::HoldDigest { .. })),
        "at exactly 5 min, no hold digest yet"
    );
    // Past 5 min: coordinator Held(Unknown) emits HoldDigest once (and not again).
    let item_6 = live_item_of(&task, true, "r1", &facts, &leads, None, 15 * M + 1);
    let acts_6 = plan_live(&[(&task, item_6)], &facts, &mut mem, 15 * M + 1);
    assert!(
        acts_6.iter().any(|a| matches!(
            a,
            LiveAction::HoldDigest { seat_id, .. } if seat_id == "L"
        )),
        "expected coordinator HoldDigest, got {acts_6:?}"
    );
    let item_7 = live_item_of(&task, true, "r1", &facts, &leads, None, 16 * M);
    let acts_7 = plan_live(&[(&task, item_7)], &facts, &mut mem, 16 * M);
    assert!(
        !acts_7
            .iter()
            .any(|a| matches!(a, LiveAction::HoldDigest { .. })),
        "same hold must not duplicate Digest line"
    );
}

#[test]
fn liveness_carbon_note_b_coordinator_seated_as_writer_never_alerts_self_as_parent() {
    // Coordinator L is seated as writer on the task (s.session == lead seat "L").
    let task = sample_task("t2", Path::new("/p"), Some("lead"), &[("L", true)]);
    let coord = resting("Lead", 0);
    let facts = BTreeMap::from([("L".into(), coord.clone())]);
    let leads: LiveLeads = BTreeMap::from([("lead".into(), ("L".into(), coord))]);
    let item = live_item_of(&task, true, "r1", &facts, &leads, None, 0);
    assert_eq!(item.seats[0].parent, None, "self-parent must be filtered");
    let mut mem = Memory::default();
    let mut alerts = vec![];
    for m in 0..=60 {
        let now = m * M;
        let item = live_item_of(&task, true, "r1", &facts, &leads, None, now);
        for act in plan_live(&[(&task, item)], &facts, &mut mem, now) {
            if let LiveAction::Alert { alert, .. } = act {
                alerts.push((alert.line, alert.to));
            }
        }
    }
    // A1 to L, A2 has no distinct parent (counted, not sent to L), A3 to Digest.
    assert_eq!(alerts, vec![(1, To::Seat("L".into())), (3, To::Digest)]);
}

#[test]
fn liveness_quota_held_and_composer_draft_produce_zero_stall_alerts() {
    let task = sample_task("t3", Path::new("/p"), Some("lead"), &[("w", true)]);
    let coord = resting("Lead", 0);
    let leads: LiveLeads = BTreeMap::from([("lead".into(), ("L".into(), coord.clone()))]);
    for mut w in [
        LiveSeat {
            quota: true,
            ..resting("Builder", 0)
        },
        LiveSeat {
            composer_draft: true,
            queued: Some(("q1".into(), 0)),
            ..resting("Builder", 0)
        },
        LiveSeat {
            dialog: true,
            queued: Some(("q2".into(), 0)),
            ..resting("Builder", 0)
        },
        LiveSeat {
            working: true,
            queued: Some(("q3".into(), 0)),
            ..resting("Builder", 0)
        },
    ] {
        w.live = true;
        let facts = BTreeMap::from([("w".into(), w), ("L".into(), coord.clone())]);
        let mut mem = Memory::default();
        for m in 0..=120 {
            let now = m * M;
            let item = live_item_of(&task, true, "r1", &facts, &leads, None, now);
            let acts = plan_live(&[(&task, item)], &facts, &mut mem, now);
            assert!(
                acts.is_empty(),
                "expected 0 alerts and 0 hold digests, got {acts:?}"
            );
        }
    }
}

#[test]
fn liveness_persisted_watch_survives_restart_and_enforces_three_line_cap() {
    let home = scratch("persist");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let ledger = Ledger::open(&home);
    let (mut task, _) = ledger
        .make(&proj, Some("lead"), "Watch cap", &[], false, 1)
        .unwrap();
    let ep3 = Episode {
        key: format!("{}:r1:writing", task.id),
        since: 0,
        lines: 3,
        last: 40 * M,
    };
    let ev = ItemEvent {
        at: 40 * M,
        kind: "watch_digest".into(),
        note: format!("task {} (writing) quiet 40 min after A1 and A2", task.id),
    };
    persist_watch(&ledger, &task.id, &ep3, Some(ev)).unwrap();
    // Simulate restart: reload task from disk and start with empty in-memory Memory.
    task = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap();
    assert_eq!(task.watch.episode, ep3.key);
    assert_eq!(task.watch.alerts, 3);
    let coord = resting("Lead", 0);
    let facts = BTreeMap::from([
        ("w".into(), resting("Builder", 0)),
        ("L".into(), coord.clone()),
    ]);
    let leads: LiveLeads = BTreeMap::from([("lead".into(), ("L".into(), coord))]);
    let mut t_with_seat = task.clone();
    t_with_seat.seats.push(crate::ledger::Seat {
        session: "w".into(),
        name: "Builder".into(),
        role: "builder".into(),
        writes: true,
        briefed: true,
        worktree: None,
        at: 1,
        bot: None,
        family: None,
        kind: None,
        follows: None,
        briefed_by: None,
        keep_open: false,
    });
    let mut fresh_mem = Memory::default();
    for m in 50..=120 {
        let now = m * M;
        let item = live_item_of(&t_with_seat, true, "r1", &facts, &leads, None, now);
        let acts = plan_live(&[(&t_with_seat, item)], &facts, &mut fresh_mem, now);
        assert!(
            acts.is_empty(),
            "after restart with alerts=3, no 4th alert may fire: {acts:?}"
        );
    }
    // Verify Digest renders the persisted watch_digest as a line (0 owner cards).
    let daily = build(
        &[task],
        Inputs {
            owner: vec![],
            modes: modes(None),
            shows: "first".into(),
            runs: vec![],
            brief: None,
            retired_budget: None,
            machine_notices: vec![],
        },
        0,
    );
    assert_eq!(daily.cards, 0);
    assert_eq!(daily.counts.wrong, 1);
    assert!(
        daily
            .lines
            .iter()
            .any(|l| l.group == "stalls" && l.wrong && l.item.is_none()),
        "{:?}",
        daily.lines
    );
    let _ = fs::remove_dir_all(&home);
}
