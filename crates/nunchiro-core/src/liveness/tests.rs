use super::*;

const M: u64 = 60_000;

fn seat(id: &str, state: SeatState, last: u64) -> SeatView {
    SeatView {
        id: id.into(),
        parent: Some("lead".into()),
        state,
        last,
        waits_on: None,
        descendants_moving: false,
    }
}

fn lead(state: SeatState, descendants_moving: bool) -> SeatView {
    SeatView {
        parent: None,
        descendants_moving,
        ..seat("lead", state, 0)
    }
}

/// An item whose writer `w` holds it with nothing settled: the writer row.
fn writing(w: SeatState, last: u64) -> ItemFacts {
    ItemFacts {
        id: "t1".into(),
        revision: "r1".into(),
        writer: Some("w".into()),
        gate_needs_verdict: true,
        coordinator: Some(lead(SeatState::Resting, false)),
        seats: vec![seat("w", w, last)],
        ..ItemFacts::default()
    }
}

/// Every look from `from` to `to` (inclusive) one minute apart; the lines that went.
fn run(item: &ItemFacts, from: u64, to: u64) -> Vec<(u64, Alert)> {
    let mut ep: Option<Episode> = None;
    let mut out = vec![];
    let mut now = from;
    while now <= to {
        let (next, alert) = watch(item, ep.as_ref(), now);
        ep = next;
        out.extend(alert.map(|a| (now, a)));
        now += M;
    }
    out
}

#[test]
fn liveness_state_order_unknown_and_ended_first_then_owner_then_transport() {
    let now = 100 * M;
    let unseen = SeatFacts {
        unobserved: true,
        ended: true,
        working: true,
        ..Default::default()
    };
    assert_eq!(state(&unseen, now), SeatState::Unknown);
    let ended = SeatFacts {
        ended: true,
        needs_owner: true,
        ..Default::default()
    };
    assert_eq!(state(&ended, now), SeatState::Ended);
    let asking = SeatFacts {
        needs_owner: true,
        held: Some(HoldCause::Busy),
        working: true,
        last: now,
        ..Default::default()
    };
    assert_eq!(state(&asking, now), SeatState::NeedsYou);
    let quota = SeatFacts {
        quota: true,
        held: Some(HoldCause::Unknown),
        ..Default::default()
    };
    assert_eq!(state(&quota, now), SeatState::QuotaHeld);
    let held = SeatFacts {
        held: Some(HoldCause::ComposerDraft),
        working: true,
        last: now,
        ..Default::default()
    };
    assert_eq!(state(&held, now), SeatState::Held(HoldCause::ComposerDraft));
    let starting = SeatFacts {
        starting: true,
        ..Default::default()
    };
    assert_eq!(state(&starting, now), SeatState::Starting);
}

#[test]
fn liveness_working_turns_quiet_after_25_minutes_without_activity() {
    let f = |last| SeatFacts {
        working: true,
        last,
        ..Default::default()
    };
    let now = 100 * M;
    assert_eq!(state(&f(now - 24 * M), now), SeatState::Working);
    assert_eq!(state(&f(now - 25 * M), now), SeatState::Quiet);
    // A seat marked working that never moved has no quiet to count yet.
    assert_eq!(state(&f(0), now), SeatState::Working);
}

#[test]
fn liveness_turn_end_reads_waiting_external_then_children_then_resting() {
    let now = 100 * M;
    let both = SeatFacts {
        item_wait: true,
        children: true,
        ..Default::default()
    };
    assert_eq!(state(&both, now), SeatState::WaitingExternal);
    let children = SeatFacts {
        children: true,
        ..Default::default()
    };
    assert_eq!(state(&children, now), SeatState::WaitingForChildren);
    assert_eq!(state(&SeatFacts::default(), now), SeatState::Resting);
}

#[test]
fn liveness_t1_quiet_and_unknown_count_as_live_only_ended_does_not() {
    use SeatState::*;
    for s in [
        Starting,
        Working,
        WaitingForChildren,
        WaitingExternal,
        NeedsYou,
        QuotaHeld,
        Held(HoldCause::Unknown),
        Resting,
        Quiet,
        Unknown,
    ] {
        assert!(s.counts_live(), "{s:?} must count as live");
    }
    assert!(!Ended.counts_live());
}

#[test]
fn liveness_t3_auto_close_only_settled_and_resting_never_kept_open() {
    use SeatState::*;
    assert!(may_auto_close(true, Resting, false));
    assert!(!may_auto_close(true, Resting, true), "--keep-open");
    assert!(!may_auto_close(false, Resting, false), "not settled");
    for s in [
        Working,
        NeedsYou,
        Held(HoldCause::ComposerDraft),
        Quiet,
        Unknown,
        WaitingForChildren,
        Starting,
    ] {
        assert!(!may_auto_close(true, s, false), "{s:?}");
    }
}

#[test]
fn liveness_hold_notes_are_transport_states_not_stalls() {
    let at = 10 * M;
    assert_eq!(
        hold_note(HoldCause::PromptOpen, at, at + 60 * M),
        Some(HoldNote::NoSecondCard)
    );
    assert_eq!(
        hold_note(HoldCause::Dialog, at, at),
        Some(HoldNote::NoSecondCard)
    );
    assert_eq!(
        hold_note(HoldCause::ComposerDraft, at, at),
        Some(HoldNote::DraftInBox)
    );
    assert_eq!(
        hold_note(HoldCause::Busy, at, at + 60 * M),
        Some(HoldNote::AtTurnEnd)
    );
    assert_eq!(hold_note(HoldCause::Unknown, at, at + 5 * M), None);
    assert_eq!(
        hold_note(HoldCause::Unknown, at, at + 5 * M + 1),
        Some(HoldNote::Digest)
    );
}

#[test]
fn liveness_table_first_match_owner_then_external_then_writer() {
    let mut item = writing(SeatState::Resting, 0);
    assert_eq!(
        next_actor(&item).map(|n| (n.actor, n.alert)),
        Some((NextActor::Writer("w".into()), true))
    );
    item.wait_live = true;
    assert_eq!(
        next_actor(&item).map(|n| (n.actor, n.alert)),
        Some((NextActor::External, false))
    );
    item.owner_ask = true;
    assert_eq!(
        next_actor(&item).map(|n| (n.actor, n.alert)),
        Some((NextActor::Owner, false))
    );
    let mut held = writing(SeatState::Held(HoldCause::Dialog), 0);
    assert_eq!(next_actor(&held).unwrap().actor, NextActor::Owner);
    held.seats[0].state = SeatState::NeedsYou;
    assert_eq!(next_actor(&held).unwrap().actor, NextActor::Owner);
    let mut custody = writing(SeatState::Resting, 0);
    custody.owner_custody = true;
    assert_eq!(next_actor(&custody).unwrap().actor, NextActor::Owner);
}

#[test]
fn liveness_table_after_settle_the_coordinator_is_next_never_the_writer() {
    let mut item = writing(SeatState::Resting, 0);
    item.settled = true;
    let n = next_actor(&item).unwrap();
    assert_eq!((n.actor, n.alert), (NextActor::Coordinator, true));
    item.verdict = Some(Verdict::Changes);
    let changes = next_actor(&item).unwrap();
    assert_eq!(changes.actor, NextActor::Coordinator);
    assert_ne!(changes.status, n.status);
    item.verdict = Some(Verdict::Pass);
    let pass = next_actor(&item).unwrap();
    assert_eq!((pass.actor, pass.alert), (NextActor::Coordinator, true));
    // Settled and no verdict needed: nothing is owed.
    let mut solo = writing(SeatState::Resting, 0);
    (solo.settled, solo.gate_needs_verdict) = (true, false);
    assert_eq!(next_actor(&solo), None);
}

#[test]
fn liveness_episode_capped_at_three_lines_a1_a2_a3_digest() {
    let item = writing(SeatState::Resting, 0);
    let lines = run(&item, 0, 200 * M);
    let got: Vec<(u64, u8, To)> = lines
        .iter()
        .map(|(t, a)| (*t, a.line, a.to.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (20 * M, 1, To::Seat("w".into())),
            (30 * M, 2, To::Seat("lead".into())),
            (40 * M, 3, To::Digest),
        ]
    );
    assert!(lines.iter().all(|(_, a)| a.key == "t1:r1:writing"));
}

#[test]
fn liveness_new_key_needs_a_new_alert_and_restarts_the_count() {
    let item = writing(SeatState::Resting, 0);
    let mut ep = None;
    let mut sent = 0;
    for m in 0..=60 {
        let (next, alert) = watch(&item, ep.as_ref(), m * M);
        sent += alert.is_some() as u32;
        ep = next;
    }
    assert_eq!(sent, 3);
    let mut moved = item.clone();
    moved.revision = "r2".into();
    let (next, alert) = watch(&moved, ep.as_ref(), 61 * M);
    assert!(alert.is_none(), "a new key waits its own 20 minutes");
    assert_eq!(next.as_ref().map(|e| e.lines), Some(0));
    assert_eq!(next.as_ref().map(|e| e.since), Some(61 * M));
}

#[test]
fn liveness_tree_condition_any_moving_seat_keeps_it_silent() {
    for s in [
        SeatState::Working,
        SeatState::Starting,
        SeatState::WaitingExternal,
        SeatState::Held(HoldCause::Busy),
    ] {
        let mut item = writing(SeatState::Resting, 0);
        item.seats.push(seat("helper", s, 0));
        assert!(run(&item, 0, 120 * M).is_empty(), "{s:?}");
    }
}

#[test]
fn liveness_quiet_clock_starts_at_the_tree_s_last_activity() {
    let item = writing(SeatState::Resting, 15 * M);
    let lines = run(&item, 0, 60 * M);
    assert_eq!(lines.first().map(|(t, _)| *t), Some(35 * M));
}

#[test]
fn liveness_delivery_hold_never_starts_an_episode() {
    for cause in [
        HoldCause::PromptOpen,
        HoldCause::Dialog,
        HoldCause::ComposerDraft,
        HoldCause::Busy,
        HoldCause::Unknown,
    ] {
        let item = writing(SeatState::Held(cause), 0);
        assert!(run(&item, 0, 240 * M).is_empty(), "{cause:?}");
    }
}

#[test]
fn liveness_t4_waiting_coordinator_is_not_alerted_while_a_descendant_moves() {
    let mut item = writing(SeatState::Resting, 0);
    item.settled = true;
    item.coordinator = Some(lead(SeatState::WaitingForChildren, true));
    assert!(run(&item, 0, 240 * M).is_empty());
    item.coordinator = Some(lead(SeatState::WaitingForChildren, false));
    let lines = run(&item, 0, 240 * M);
    assert_eq!(
        lines.first().map(|(_, a)| a.to.clone()),
        Some(To::Seat("lead".into()))
    );
}

#[test]
fn liveness_deadlock_goes_to_the_root_coordinator_citing_the_cycle() {
    let mut a = seat("a", SeatState::WaitingForChildren, 0);
    let mut b = seat("b", SeatState::Resting, 0);
    a.waits_on = Some(("b".into(), "m7".into()));
    b.waits_on = Some(("a".into(), "m9".into()));
    assert_eq!(
        deadlock(&[a.clone(), b.clone()]),
        Some(vec!["m7".into(), "m9".into()])
    );
    let mut item = writing(SeatState::Resting, 0);
    item.seats = vec![a.clone(), b.clone()];
    let lines = run(&item, 0, 30 * M);
    let (_, first) = lines.first().expect("A1");
    assert_eq!(first.to, To::Seat("lead".into()));
    assert_eq!(first.status, "deadlock");
    assert_eq!(first.cites, vec!["m7".to_string(), "m9".to_string()]);
    // One seat works: no deadlock.
    let mut c = seat("c", SeatState::Working, 0);
    c.waits_on = Some(("a".into(), "m11".into()));
    assert_eq!(deadlock(&[a.clone(), b.clone(), c]), None);
    // One seat waits on nobody: no deadlock.
    assert_eq!(deadlock(&[a, seat("b", SeatState::Resting, 0)]), None);
}

#[test]
fn liveness_owner_and_external_rows_never_alert() {
    let mut item = writing(SeatState::Resting, 0);
    item.owner_ask = true;
    assert!(run(&item, 0, 240 * M).is_empty());
    let mut waiting = writing(SeatState::Resting, 0);
    waiting.wait_live = true;
    assert!(run(&waiting, 0, 240 * M).is_empty());
}

/// A passed item: the coordinator `lead` is next, in `state`, last active at `last`.
fn passed(state: SeatState, last: u64) -> ItemFacts {
    let mut item = writing(SeatState::Resting, 0);
    (item.settled, item.verdict) = (true, Some(Verdict::Pass));
    item.coordinator = Some(SeatView {
        last,
        ..lead(state, false)
    });
    item
}

#[test]
fn liveness_coordinator_owner_decision_routes_its_turn_to_the_owner() {
    use SeatState::*;
    for s in [
        NeedsYou,
        Held(HoldCause::PromptOpen),
        Held(HoldCause::Dialog),
    ] {
        for verdict in [Some(Verdict::Pass), Some(Verdict::Changes), None] {
            let mut item = passed(s, 0);
            item.verdict = verdict;
            assert_eq!(
                next_actor(&item).map(|n| (n.actor, n.alert)),
                Some((NextActor::Owner, false)),
                "{s:?} {verdict:?}"
            );
            assert!(run(&item, 0, 240 * M).is_empty(), "{s:?} {verdict:?}");
        }
    }
    // While the writer is next, the coordinator's own decision is not this item's.
    let mut writer = writing(SeatState::Resting, 0);
    writer.coordinator = Some(lead(NeedsYou, false));
    assert_eq!(
        next_actor(&writer).unwrap().actor,
        NextActor::Writer("w".into())
    );
}

#[test]
fn liveness_coordinator_working_or_held_keeps_its_turn_silent() {
    use SeatState::*;
    for s in [
        Working,
        Starting,
        Held(HoldCause::ComposerDraft),
        Held(HoldCause::Busy),
        Held(HoldCause::Unknown),
    ] {
        assert!(run(&passed(s, 0), 0, 240 * M).is_empty(), "{s:?}");
    }
}

#[test]
fn liveness_coordinator_activity_starts_its_quiet_clock() {
    let lines = run(&passed(SeatState::Resting, 15 * M), 0, 60 * M);
    assert_eq!(lines.first().map(|(t, _)| *t), Some(35 * M));
}

/// The writer row's lines over an hour: `seat(m)` is the writer's state and last activity at minute `m`.
fn lines_with(seat: &dyn Fn(u64) -> (SeatState, u64)) -> Vec<(u64, u8)> {
    let mut ep = None;
    let mut out = vec![];
    for m in 0..=120 {
        let (state, last) = seat(m);
        let (next, alert) = watch(&writing(state, last), ep.as_ref(), m * M);
        ep = next;
        out.extend(alert.map(|a| (m, a.line)));
    }
    out
}

#[test]
fn liveness_work_after_a1_restarts_the_ten_minutes_to_a2() {
    // A1 at 20 min; the writer works at 25 min, the revision unchanged, and rests again.
    let lines = lines_with(&|m| (SeatState::Resting, if m >= 25 { 25 * M } else { 0 }));
    assert_eq!(lines, vec![(20, 1), (35, 2), (45, 3)]);
}

#[test]
fn liveness_hold_after_a1_never_escalates() {
    for cause in [
        HoldCause::PromptOpen,
        HoldCause::Dialog,
        HoldCause::ComposerDraft,
        HoldCause::Busy,
        HoldCause::Unknown,
    ] {
        let lines = lines_with(&|m| {
            let s = if m > 20 {
                SeatState::Held(cause)
            } else {
                SeatState::Resting
            };
            (s, 0)
        });
        assert_eq!(lines, vec![(20, 1)], "{cause:?}");
    }
}

fn waiting(id: &str, on: &str, msg: &str) -> SeatView {
    SeatView {
        waits_on: Some((on.into(), msg.into())),
        ..seat(id, SeatState::Resting, 0)
    }
}

#[test]
fn liveness_deadlock_an_ended_seat_does_not_hide_a_live_cycle() {
    // An ended seat waits on nobody, or on a seat it can no longer hear from: neither counts.
    let gone = seat("old", SeatState::Ended, 0);
    let gone_waiting = SeatView {
        waits_on: Some(("x".into(), "m0".into())),
        ..gone.clone()
    };
    for g in [gone, gone_waiting] {
        assert_eq!(
            deadlock(&[waiting("a", "b", "m7"), g, waiting("b", "a", "m9")]),
            Some(vec!["m7".into(), "m9".into()])
        );
    }
}

#[test]
fn liveness_deadlock_a_wait_outside_the_tree_is_no_cycle() {
    assert_eq!(deadlock(&[waiting("w", "lead", "m1")]), None);
    assert_eq!(
        deadlock(&[waiting("a", "b", "m1"), waiting("b", "lead", "m2")]),
        None
    );
}

#[test]
fn liveness_deadlock_cites_only_the_cycle_s_messages() {
    assert_eq!(
        deadlock(&[
            waiting("x", "lead", "m1"),
            waiting("y", "z", "m2"),
            waiting("z", "y", "m3")
        ]),
        Some(vec!["m2".into(), "m3".into()])
    );
}
