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
        brief_delivery: None,
        briefed_by: None,
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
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
            faults: Default::default(),
            receipts: vec![],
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

#[test]
fn liveness_u_mf_11_a2_sanitizes_name_toctou_checks_seq_wait_and_rolls_back_episode() {
    let home = scratch("umf11");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let ledger = Ledger::open(&home);
    let (mut task, _) = ledger
        .make(&proj, Some("lead"), "TOCTOU item", &[], false, 1)
        .unwrap();
    task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats.push(crate::ledger::Seat {
                session: "w1".into(),
                name: "Evil\nName\r\x1b[31m\u{202e}Injected".into(),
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
            });
            Ok(true)
        })
        .unwrap();
    let a2 = Alert {
        item: task.id.clone(),
        line: 2,
        to: To::Seat("L".into()),
        key: format!("{}:r1:writing", task.id),
        status: "writing",
        cites: vec![],
    };
    let prompt = alert_prompt(&task, &a2, "Evil\nSecondLine\r\x1b[31m", 10);
    assert!(
        !prompt.contains('\n') && !prompt.contains('\r') && !prompt.contains("SecondLine"),
        "A2 prompt must sanitize actor_name to one clean line: {prompt:?}"
    );

    // deliver_under_lock skips when cur.seq != task.seq or cur.wait.is_some().
    let core = crate::sessions::Sessions::open(&home).unwrap();
    let registry = Mutex::new(core);
    let mut stale_task = task.clone();
    stale_task.seq = task.seq + 5;
    let facts = BTreeMap::from([("w1".into(), resting("Builder", 0))]);
    let err_seq = deliver_under_lock(
        &registry,
        &ledger,
        &stale_task,
        "w1",
        &facts,
        "hi".into(),
        100,
    )
    .unwrap_err();
    assert!(matches!(err_seq, DeliverErr::Skipped(_)), "{err_seq:?}");

    // Non-skipped error rolls back MEMORY.episodes to prev_episode.
    let prev = Episode {
        key: a2.key.clone(),
        since: 0,
        lines: 1,
        last: 20 * M,
    };
    let next = Episode {
        key: a2.key.clone(),
        since: 0,
        lines: 2,
        last: 30 * M,
    };
    {
        let mut mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
        mem.episodes.insert(task.id.clone(), next.clone());
    }
    rollback_episode(&task.id, Some(&prev));
    {
        let mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(mem.episodes.get(&task.id), Some(&prev));
    }
    rollback_episode(&task.id, None);
    {
        let mem = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!mem.episodes.contains_key(&task.id));
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn deliver_under_lock_classifies_core_may_toctou_skips_without_room_pollution() {
    let home = scratch("toctou-skip");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let script = home.join("idle.sh");
    fs::write(
        &script,
        "#!/bin/sh\nstty raw -echo\ni=0; while [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(crate::api::StartSession {
            account: None,
            kind: crate::api::AgentKind::Shell,
            project: proj.clone(),
            worktree: false,
            label: "Builder".into(),
            args: vec![script.to_str().unwrap().into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let seat = core.start(&launch).unwrap().id;
    launch.committed = true;

    // Direct `core_may` check for stopped seat must return `Skipped`.
    assert!(matches!(
        core.core_may("missing-seat"),
        Err(super::super::CoreLineErr::Skipped(
            "skipped: the seat is not running"
        ))
    ));

    let live_f = core.live_seat_facts(&seat);
    let ledger = Ledger::open(&home);
    let _ = ledger.set_rule(&proj, |p| {
        p.auto = true;
        Ok(())
    });
    let (task, _) = ledger
        .make(&proj, Some("lead"), "TOCTOU skip check", &[], false, 1)
        .unwrap();

    // `seat` is live and `proj` has `auto = true`, so `deliver_under_lock` passes all its
    // pre-checks and enters `sessions.core_line`, where `core_may` returns a TOCTOU `Skipped`
    // because `seat` is no longer on an open auto-advance task.
    assert!(matches!(
        core.core_may(&seat),
        Err(super::super::CoreLineErr::Skipped(
            "skipped: the seat is on no open task of a place with auto-advance on"
        ))
    ));

    let facts = BTreeMap::from([(seat.clone(), live_f.clone())]);
    let registry = Mutex::new(core);
    let err = deliver_under_lock(
        &registry,
        &ledger,
        &task,
        &seat,
        &facts,
        "Please check in.".into(),
        live_f.last.saturating_add(15 * M),
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            DeliverErr::Skipped(
                "skipped: the seat is on no open task of a place with auto-advance on"
            )
        ),
        "TOCTOU skip inside core_line must classify as Skipped (never Failed): {err:?}"
    );
    // Project room must remain completely clean (no "core could not act" pollution).
    let room_entries = crate::room::Log::open(&home, &proj).read().unwrap();
    assert!(
        room_entries.is_empty(),
        "TOCTOU skip must not pollute project room: {room_entries:?}"
    );
    drop(registry);
    let _ = fs::remove_dir_all(&home);
}

/// Alerts of one pass over `task` with writer `w` and an idle lead.
fn look(task: &Task, w: LiveSeat, mem: &mut Memory, now: u64) -> Vec<LiveAction> {
    let lead = resting("Lead", 0);
    let facts = BTreeMap::from([("w".into(), w), ("L".into(), lead.clone())]);
    let leads: LiveLeads = BTreeMap::from([("lead".into(), ("L".into(), lead))]);
    let item = live_item_of(task, true, "r1", &facts, &leads, None, now);
    plan_live(&[(task, item)], &facts, mem, now)
}

/// A worker busy for an hour, then eight hours with the lid closed: the time nobody watched is not quiet time, neither
/// on the pass that wakes nor on the ones after it. A seat still quiet a full wait later is alerted as ever.
#[test]
fn a_pass_after_a_long_gap_sends_no_alert() {
    let task = sample_task("gap", Path::new("/p"), Some("lead"), &[("w", true)]);
    let working = |last| LiveSeat {
        working: true,
        ..resting("Builder", last)
    };
    for busy in [true, false] {
        let mut mem = Memory::default();
        let (t0, mut now) = (1_000 * M, 1_000 * M);
        // Busy: an old episode whose seat moved just before the sleep. Resting: 10 quiet minutes before it.
        let end = t0 + if busy { 60 * M } else { 10 * M };
        while now <= end {
            let w = if busy {
                working(now)
            } else {
                resting("Builder", t0)
            };
            assert!(look(&task, w, &mut mem, now).is_empty());
            now += EVERY_MS;
        }
        let w = if busy {
            working(end)
        } else {
            resting("Builder", t0)
        };
        let wake = end + 8 * 60 * M;
        let first = (0..=60)
            .find(|pass| !look(&task, w.clone(), &mut mem, wake + pass * EVERY_MS).is_empty());
        // 20 watched minutes are 40 passes; the resting seat's clock had run 19 of them before the gap (the first pass
        // after a start only looks).
        let due = if busy { 40 } else { 21 };
        assert_eq!(first, Some(due), "busy {busy}: the first pass that alerts");
    }
}

#[test]
fn the_first_pass_after_a_restart_sends_no_alert() {
    let mut task = sample_task("boot", Path::new("/p"), Some("lead"), &[("w", true)]);
    task.watch.episode = "boot:r1:writing".into();
    task.watch.alerts = 1;
    let w = LiveSeat {
        queued: Some(("row".into(), 10 * M)),
        ..resting("Builder", 10 * M)
    };
    let acts = look(&task, w, &mut Memory::default(), 500 * M);
    assert!(acts.is_empty(), "first pass after a restart: {acts:?}");
}

fn state_of(f: &LiveSeat) -> SeatState {
    state(&f.to_seat_facts(false), crate::queue::now_ms())
}

#[test]
fn seat_with_no_facts_is_unknown_not_ended() {
    let home = scratch("no-facts");
    let core = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(
        state_of(&core.live_seat_facts("never-seen")),
        SeatState::Unknown
    );
    let task = sample_task("t", Path::new("/p"), None, &[("w", true)]);
    let none = BTreeMap::new();
    let item = live_item_of(&task, true, "r1", &none, &BTreeMap::new(), None, M);
    assert_eq!(item.seats[0].state, SeatState::Unknown);
    assert_eq!(item.writer.as_deref(), Some("w"), "still holds its item");
    let _ = fs::remove_dir_all(&home);
}

/// A seat whose exit the core holds on record stays `Ended`: while its row is listed, while its close can be undone,
/// and once the row is gone and only the event journal names it.
#[test]
fn a_seat_with_a_stored_exit_is_still_ended() {
    let home = scratch("exited");
    let script = home.join("idle.sh");
    fs::write(&script, "#!/bin/sh\nexec sleep 20\n").unwrap();
    fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(crate::api::StartSession {
            account: None,
            kind: crate::api::AgentKind::Shell,
            project: home.clone(),
            worktree: false,
            label: "Builder".into(),
            args: vec![script.to_str().unwrap().into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let seat = core.start(&launch).unwrap().id;
    launch.committed = true;
    assert_ne!(state_of(&core.live_seat_facts(&seat)), SeatState::Ended);
    // The first close leaves a Closed row; closing that row takes it out of the registry while it can be undone.
    for step in ["closed row", "pending close"] {
        core.handle(crate::api::SessionReq::Close { id: seat.clone() }.into())
            .unwrap();
        let state = state_of(&core.live_seat_facts(&seat));
        assert_eq!(state, SeatState::Ended, "{step}");
    }
    drop(core);

    let dir = home.join("logs").join("events");
    fs::create_dir_all(&dir).unwrap();
    let (y, m, d) = crate::usage::civil_from_days((crate::queue::now_ms() / (24 * 60 * M)) as i64);
    let line = |kind: &str, id: &str, state: Option<&str>| {
        serde_json::json!({"type": kind, "session": id, "state": state}).to_string() + "\n"
    };
    fs::write(
        dir.join(format!("events-{y:04}-{m:02}-{d:02}.ndjson")),
        line("session_started", "closed", Some("working"))
            + &line("session_ended", "closed", None)
            + &line("state", "vanished", Some("exited"))
            + &line("state", "vanished", Some("working")),
    )
    .unwrap();
    let mut facts: BTreeMap<String, LiveSeat> = ["closed", "vanished", "never-seen"]
        .map(|id| (id.to_string(), LiveSeat::unseen()))
        .into();
    settle_absent(&home, &mut facts, &mut BTreeMap::new());
    assert_eq!(state_of(&facts["closed"]), SeatState::Ended);
    assert_eq!(state_of(&facts["vanished"]), SeatState::Unknown);
    assert_eq!(state_of(&facts["never-seen"]), SeatState::Unknown);
    let _ = fs::remove_dir_all(&home);
}

/// Passes every 30 s from `from` to `to`; each line the core sends or counts, as (its pass, its number,
/// its target). A line to an unobserved seat cannot be typed, so its episode goes back as `execute_alert` does.
fn lines(w: &LiveSeat, mem: &mut Memory, from: u64, to: u64) -> Vec<(u64, u8, Option<To>)> {
    let task = sample_task("walk", Path::new("/p"), Some("lead"), &[("w", true)]);
    let mut out = vec![];
    for pass in 0..=(to - from) / EVERY_MS {
        for act in look(&task, w.clone(), mem, from + pass * EVERY_MS) {
            match act {
                LiveAction::Alert {
                    alert,
                    prev_episode,
                    ..
                } => {
                    if w.unobserved && alert.to == To::Seat("w".into()) {
                        let prev = prev_episode.expect("an episode began before its first line");
                        mem.episodes.insert(task.id.clone(), prev);
                    }
                    out.push((pass, alert.line, Some(alert.to)));
                }
                LiveAction::PersistEpisode { episode, .. } => out.push((pass, episode.lines, None)),
                other => panic!("unexpected {other:?}"),
            }
        }
    }
    out
}

/// Nothing can be typed into a seat the core cannot see: A1 is counted, the lead hears at A2, and A3 ends it.
#[test]
fn an_unknown_writer_counts_a1_and_reaches_the_lead_then_the_digest() {
    let t0 = 1_000 * M;
    let sent = lines(
        &LiveSeat::unseen(),
        &mut Memory::default(),
        t0,
        t0 + 180 * M,
    );
    assert_eq!(
        sent,
        [
            (41, 1, None),
            (61, 2, Some(To::Seat("L".into()))),
            (81, 3, Some(To::Digest)),
        ]
    );
}

#[test]
fn only_watched_time_counts_over_repeated_sleeps() {
    let (t0, mut mem) = (1_000 * M, Memory::default());
    let w = resting("Builder", t0);
    let to_w = Some(To::Seat("w".into()));
    // 7.5 minutes (the first pass only looks) and 8 more: 4.5 of the 20 are left.
    assert_eq!(lines(&w, &mut mem, t0, t0 + 8 * M), []);
    let wake = t0 + 500 * M;
    assert_eq!(lines(&w, &mut mem, wake, wake + 8 * M), []);
    let wake = wake + 500 * M;
    assert_eq!(lines(&w, &mut mem, wake, wake + 9 * M), [(9, 1, to_w)]);
    // A1 went 4.5 minutes before this sleep: A2 is due after the other 5.5.
    let wake = wake + 500 * M;
    assert_eq!(
        lines(&w, &mut mem, wake, wake + 8 * M),
        [(11, 2, Some(To::Seat("L".into())))]
    );
}

#[test]
fn a_clock_set_back_and_corrected_sends_no_early_alert() {
    let (t0, mut mem) = (1_000 * M, Memory::default());
    let w = resting("Builder", t0);
    assert_eq!(lines(&w, &mut mem, t0, t0 + 10 * M), []);
    assert_eq!(lines(&w, &mut mem, t0 - 60 * M, t0 - 55 * M), []);
    let fixed = t0 + 15 * M;
    let to_w = Some(To::Seat("w".into()));
    assert_eq!(lines(&w, &mut mem, fixed, fixed + 25 * M), [(40, 1, to_w)]);
}

/// The passes of these tests share `MEMORY`: one core at a time.
static ONE_CORE: Mutex<()> = Mutex::new(());

/// Starts a session on `home`'s idle script.
fn start_idle(core: &mut crate::sessions::Sessions, home: &Path, label: &str) -> String {
    let mut launch = core
        .launch(crate::api::StartSession {
            account: None,
            kind: crate::api::AgentKind::Shell,
            project: home.join("proj"),
            worktree: false,
            label: label.into(),
            args: vec![home.join("idle.sh").to_str().unwrap().into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    id
}

/// A core with a live worker on an open task of a place with auto-advance on, watched by the real pass.
struct Floor {
    home: PathBuf,
    registry: Mutex<crate::sessions::Sessions>,
    worker: String,
    lead: Option<String>,
    task: String,
    now: u64,
    _one: std::sync::MutexGuard<'static, ()>,
}

impl Floor {
    /// `lead_here`: the task's lead has a seat on this Mac; else its key names none here (it works on another Mac).
    fn new(tag: &str, lead_here: bool) -> Self {
        let one = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
        *MEMORY.lock().unwrap_or_else(|e| e.into_inner()) = Memory::default();
        let home = scratch(tag);
        let proj = home.join("proj");
        fs::create_dir_all(&proj).unwrap();
        let script = home.join("idle.sh");
        fs::write(&script, "#!/bin/sh\nstty raw -echo\nexec sleep 60\n").unwrap();
        fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let mut core = crate::sessions::Sessions::open(&home).unwrap();
        let worker = start_idle(&mut core, &home, "Builder");
        let lead = lead_here.then(|| start_idle(&mut core, &home, "Lead"));
        let ledger = Ledger::open(&home);
        ledger
            .set_rule(&proj, |p| {
                (p.auto, p.coordinator) = (true, lead.clone());
                Ok(())
            })
            .unwrap();
        let key = lead.as_deref().unwrap_or("lead-on-another-mac");
        let (task, _) = ledger
            .make(&proj, Some(key), "Fix parser", &[], false, 1)
            .unwrap();
        let seats = sample_task("t", &proj, None, &[(&worker, true)]).seats;
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.seats = seats.clone();
                Ok(true)
            })
            .unwrap();
        Self {
            home,
            registry: Mutex::new(core),
            worker,
            lead,
            task: task.id,
            now: crate::queue::now_ms(),
            _one: one,
        }
    }
    /// The worker's turn starts (`true`) or ends cleanly (`false`), as the queue records it.
    fn turn(&self, working: bool) {
        self.turn_of(&self.worker, working);
    }
    fn turn_of(&self, id: &str, working: bool) {
        let mut core = self.registry.lock().unwrap();
        core.queue.acp_turn(id, working).unwrap();
    }
    fn edit(&self, change: impl Fn(&mut Task)) {
        let ledger = Ledger::open(&self.home);
        ledger
            .change_task_with_wakes(&self.task, |t, _| {
                change(t);
                Ok(true)
            })
            .unwrap();
    }
    /// The Digest lines of the task.
    fn digest(&self) -> Vec<String> {
        let all = Ledger::open(&self.home).list().unwrap();
        let task = all.into_iter().find(|t| t.id == self.task).unwrap();
        let lines = task.history.into_iter();
        let lines = lines.filter(|h| h.kind == "watch_digest");
        lines.map(|h| h.note).collect()
    }
    fn lead_lines(&self) -> Vec<String> {
        self.told(self.lead.as_ref().unwrap())
    }
    /// The worker's screen shows a usage limit that resets in about two hours (`true`), or no longer (`false`).
    fn limit(&self, shown: bool) {
        let now = crate::queue::now_ms() as i64 / 1000;
        let hour = (now / 3600 + 2) % 24;
        let (h, half) = ((hour + 11) % 12 + 1, if hour < 12 { "am" } else { "pm" });
        let line = format!("You've hit your 5-hour limit \u{b7} resets {h}{half} (UTC)");
        crate::usage::observe_limit(
            &self.home,
            &self.worker,
            crate::api::AgentKind::Claude,
            None,
            if shown { &line } else { "" },
            now,
            &|_| 0,
        );
        let core = self.registry.lock().unwrap();
        assert_eq!(core.quota_until(&self.worker).is_some(), shown);
    }
    /// The real pass every 30 s for `minutes` of its own clock.
    fn watch_for(&mut self, minutes: u64) {
        for _ in 0..minutes * M / EVERY_MS {
            self.now += EVERY_MS;
            pass_in_mode(&self.registry, &self.home, Mode::Live, self.now);
        }
    }
    /// The core's lines sent to session `id`.
    fn told(&self, id: &str) -> Vec<String> {
        let meta = self.registry.lock().unwrap().session_meta(id).unwrap();
        let rows = meta.send_log.iter().chain(&meta.send_queue);
        rows.map(|s| s.content.clone()).collect()
    }
}

impl Drop for Floor {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn a_finished_worker_whose_lead_is_on_another_mac_gets_no_note() {
    let mut floor = Floor::new("done-far", false);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(90);
    assert_eq!(floor.told(&floor.worker), Vec::<String>::new());
}

#[test]
fn a_finished_worker_is_told_to_its_lead_once() {
    let mut floor = Floor::new("done-here", true);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(90);
    assert_eq!(floor.told(&floor.worker), Vec::<String>::new());
    let lead = floor.told(floor.lead.as_ref().unwrap());
    assert_eq!(lead.len(), 1, "{lead:?}");
    assert!(
        lead[0].contains(&floor.task) && lead[0].contains("ended its turn"),
        "{lead:?}"
    );
}

#[test]
fn a_finished_lead_that_is_its_own_worker_is_not_told_of_itself() {
    let mut floor = Floor::new("done-self", false);
    let (ledger, worker) = (Ledger::open(&floor.home), floor.worker.clone());
    ledger
        .set_rule(&floor.home.join("proj"), |p| {
            p.coordinator = Some(worker.clone());
            Ok(())
        })
        .unwrap();
    ledger
        .change_task_with_wakes(&floor.task, |t, _| {
            t.lead = Some(worker.clone());
            Ok(true)
        })
        .unwrap();
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(90);
    assert_eq!(floor.told(&floor.worker), Vec::<String>::new());
    assert_eq!(floor.digest().len(), 1, "{:?}", floor.digest());
}

/// A resumed run keeps the turn count of the run before it, which may have stopped in the middle of a turn.
#[test]
fn a_resumed_run_has_no_ended_turn_before_its_own_turn_ends() {
    let floor = Floor::new("resumed", false);
    floor.turn(true);
    floor.turn(false);
    let core = floor.registry.lock().unwrap();
    let turn = core.queue.attention(&floor.worker);
    let run = core.session_meta(&floor.worker).unwrap();
    assert!(ended_turn(&turn, run.started_at).is_some());
    assert_eq!(ended_turn(&turn, Some(turn.working_since + 1)), None);
}

/// No turn of it ever ended: it stopped in the middle, or never began.
#[test]
fn a_worker_without_a_clean_end_still_gets_the_note() {
    for hangs in [false, true] {
        let mut floor = Floor::new("no-end", true);
        if hangs {
            floor.turn(true);
        }
        floor.watch_for(28);
        let told = floor.told(&floor.worker);
        assert_eq!(told.len(), 1, "hangs {hangs}: {told:?}");
        assert!(told[0].contains("Continue, commit"), "{told:?}");
    }
}

#[test]
fn a_new_turn_after_the_clean_end_is_watched_again() {
    let mut floor = Floor::new("again", false);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(5);
    floor.turn(true);
    floor.watch_for(30);
    let told = floor.told(&floor.worker);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Continue, commit"), "{told:?}");
}

/// An ACP turn that ends in an error reaches the queue as `acp_turn(id, false)`, as a clean end does.
#[test]
fn a_failed_turn_with_no_lead_here_gets_one_digest_line() {
    let mut floor = Floor::new("failed-far", false);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(90);
    assert_eq!(floor.told(&floor.worker), Vec::<String>::new());
    let digest = floor.digest();
    assert_eq!(digest.len(), 1, "{digest:?}");
    assert!(digest[0].contains("ended its turn"), "{digest:?}");
    // The next ended turn is news again, though its line reads the same.
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(90);
    assert_eq!(floor.digest().len(), 2, "{:?}", floor.digest());
}

#[test]
fn a_hold_after_the_line_does_not_repeat_it() {
    let mut floor = Floor::new("hold", true);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(30);
    assert_eq!(floor.lead_lines().len(), 1);
    floor.limit(true);
    floor.watch_for(5);
    floor.limit(false);
    floor.watch_for(60);
    assert_eq!(floor.lead_lines().len(), 1, "{:?}", floor.lead_lines());
    assert_eq!(floor.told(&floor.worker), Vec::<String>::new());
}

#[test]
fn an_owner_card_after_the_line_does_not_repeat_it() {
    let mut floor = Floor::new("card", true);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(30);
    assert_eq!(floor.lead_lines().len(), 1);
    floor.edit(|t| {
        t.ask = Some(crate::ledger::Ask::new("q1", "Which one?", vec![], "w", 1).unwrap());
    });
    floor.watch_for(5);
    floor.edit(|t| t.ask = None);
    floor.watch_for(60);
    assert_eq!(floor.lead_lines().len(), 1, "{:?}", floor.lead_lines());
}

/// A review's own lines in between take the place of the stored episode, and the revision may move.
#[test]
fn a_review_after_the_line_does_not_repeat_it() {
    let mut floor = Floor::new("review", true);
    floor.turn(true);
    floor.turn(false);
    floor.watch_for(30);
    floor.edit(|t| {
        t.review = Some(
            serde_json::from_value(serde_json::json!({
                "pass": false, "by": "r", "name": "Reviewer", "revision": "", "at": 1
            }))
            .unwrap(),
        );
    });
    floor.watch_for(30);
    floor.edit(|t| t.review = None);
    floor.watch_for(60);
    let told = floor.lead_lines();
    let ended = told.iter().filter(|l| l.contains("its worker")).count();
    assert_eq!((ended, told.len()), (1, 2), "{told:?}");
}

#[test]
fn a_turn_from_before_the_seat_does_not_count_for_the_new_task() {
    let mut floor = Floor::new("second", true);
    floor.turn(true);
    floor.turn(false);
    std::thread::sleep(std::time::Duration::from_millis(5));
    let ledger = Ledger::open(&floor.home);
    ledger.close(&floor.task, "done", 1).unwrap();
    let proj = floor.home.join("proj");
    let (task, _) = ledger
        .make(&proj, floor.lead.as_deref(), "Second", &[], false, 1)
        .unwrap();
    floor.task = task.id;
    let mut seats = sample_task("t", &proj, None, &[(&floor.worker, true)]).seats;
    seats[0].at = crate::queue::now_ms();
    floor.edit(|t| t.seats = seats.clone());
    floor.watch_for(28);
    let told = floor.told(&floor.worker);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Continue, commit"), "{told:?}");
    assert_eq!(floor.lead_lines(), Vec::<String>::new());
}

#[test]
fn the_line_waits_until_every_live_writer_ended_its_turn() {
    for quiet_is_last in [false, true] {
        let mut floor = Floor::new("two", true);
        let second = start_idle(&mut floor.registry.lock().unwrap(), &floor.home, "Second");
        let proj = floor.home.join("proj");
        let pair = if quiet_is_last {
            [(floor.worker.as_str(), true), (second.as_str(), true)]
        } else {
            [(second.as_str(), true), (floor.worker.as_str(), true)]
        };
        let mut seats = sample_task("t", &proj, None, &pair).seats;
        seats[usize::from(quiet_is_last)].name = "Second".into();
        floor.edit(|t| t.seats = seats.clone());
        floor.turn(true);
        floor.turn(false);
        floor.turn_of(&second, true);
        floor.watch_for(40);
        assert_eq!(floor.told(&floor.worker), Vec::<String>::new());
        let (note, parent) = (floor.told(&second), floor.lead_lines());
        assert_eq!((note.len(), parent.len()), (1, 1), "{note:?} {parent:?}");
        assert!(note[0].contains("Continue, commit"), "{note:?}");
        assert!(parent[0].contains("after A1 on Second"), "{parent:?}");
        floor.turn_of(&second, false);
        floor.watch_for(60);
        let lead = floor.lead_lines();
        assert_eq!(lead.len(), 2, "{lead:?}");
        assert!(lead[1].contains("ended its turn"), "{lead:?}");
    }
}

#[test]
fn r32_liveness_keeps_legacy_lead_and_blocks_cross_project_delivery() {
    let _one = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    *MEMORY.lock().unwrap_or_else(|e| e.into_inner()) = Memory::default();
    let home = scratch("r32");
    let (dir1, dir2) = (home.join("p1"), home.join("p2"));
    fs::create_dir_all(&dir1).unwrap();
    fs::create_dir_all(&dir2).unwrap();
    let script = home.join("idle.sh");
    fs::write(&script, "#!/bin/sh\nstty raw -echo\nexec sleep 60\n").unwrap();
    fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let start_in = |core: &mut crate::sessions::Sessions, dir: &Path, label: &str| {
        let mut launch = core
            .launch(crate::api::StartSession {
                account: None,
                kind: crate::api::AgentKind::Shell,
                project: dir.to_path_buf(),
                worktree: false,
                label: label.into(),
                args: vec![script.to_str().unwrap().into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .prepare()
            .unwrap();
        let id = core.start(&launch).unwrap().id;
        launch.committed = true;
        id
    };
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let s1 = start_in(&mut core, &dir1, "Lead");
    let s2 = start_in(&mut core, &dir2, "Lead");
    let ((_proj_a, l_a), (proj_b, l_b)) = if s1 < s2 {
        ((dir1, s1), (dir2, s2))
    } else {
        ((dir2, s2), (dir1, s1))
    };
    core.seat_session(&l_a, "bot-lead", None).unwrap();
    core.seat_session(&l_b, "bot-lead", None).unwrap();
    let worker = start_in(&mut core, &proj_b, "Builder");
    let ledger = Ledger::open(&home);
    ledger
        .set_rule(&proj_b, |p| {
            p.auto = true;
            Ok(())
        })
        .unwrap();
    let (task, _) = ledger
        .make(&proj_b, Some("bot-lead"), "Fix parser", &[], false, 1)
        .unwrap();
    let seats = sample_task("t", &proj_b, None, &[(&worker, true)]).seats;
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats = seats.clone();
            Ok(true)
        })
        .unwrap();
    core.queue.acp_turn(&worker, true).unwrap();
    core.queue.acp_turn(&worker, false).unwrap();

    let reg = Mutex::new(core);
    let mut now = crate::queue::now_ms();
    for _ in 0..90 * M / EVERY_MS {
        now += EVERY_MS;
        pass_in_mode(&reg, &home, Mode::Live, now);
    }
    let told = |id: &str| -> Vec<String> {
        let meta = reg.lock().unwrap().session_meta(id).unwrap();
        meta.send_log
            .iter()
            .chain(&meta.send_queue)
            .map(|s| s.content.clone())
            .collect()
    };
    let digest: Vec<_> = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task.id)
        .unwrap()
        .history
        .into_iter()
        .filter(|h| h.kind == "watch_digest")
        .collect();
    assert!(told(&l_b).is_empty(), "R32 must not switch to L_B");
    assert!(
        told(&l_a).is_empty(),
        "S row must not deliver B's alert to L_A"
    );
    assert!(
        digest.is_empty(),
        "R32 still observed L_A as coordinator, not None"
    );
    let _ = reg.lock().unwrap().stop();
    drop(reg);
    let _ = fs::remove_dir_all(&home);
}
