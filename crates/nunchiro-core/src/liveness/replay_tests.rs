//! ORCH-2 §5.1 Phase 0b exit test: the watch replayed over recorded logs. Each fixture names its source; the replay
//! looks every 30 s, as `advance.rs` does, and counts the lines the watch would send.
use super::*;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// Replay clocks start here so negative fixture seconds stay positive milliseconds.
const BASE: u64 = 1_000_000_000_000;
const STEP_S: i64 = 30;

#[derive(Deserialize)]
struct Fixture {
    item: String,
    coordinator: String,
    writer: String,
    end_s: i64,
    events: Vec<Event>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
struct Event {
    at_s: i64,
    seat: Option<String>,
    state: Option<String>,
    revision: Option<String>,
    settled: Option<bool>,
    verdict: Option<String>,
}

fn ms(at_s: i64) -> u64 {
    (BASE as i64 + at_s * 1000) as u64
}

/// One seat in the replay: the fixture's word for it and when that began.
struct Seat {
    word: String,
    since: u64,
    last: u64,
}

fn hold_cause(word: &str) -> Option<HoldCause> {
    Some(match word.strip_prefix("held:")? {
        "prompt_open" => HoldCause::PromptOpen,
        "dialog" => HoldCause::Dialog,
        "composer_draft" => HoldCause::ComposerDraft,
        "busy" => HoldCause::Busy,
        _ => HoldCause::Unknown,
    })
}

fn facts(s: &Seat, children: bool) -> SeatFacts {
    SeatFacts {
        working: matches!(s.word.as_str(), "working" | "stopped"),
        last: s.last,
        needs_owner: s.word == "needs_you",
        held: hold_cause(&s.word),
        ended: s.word == "ended",
        children,
        ..SeatFacts::default()
    }
}

#[derive(Default)]
struct Outcome {
    alerts: Vec<(i64, Alert)>,
    /// Digest lines of `Held(Unknown)` rows, one per hold.
    hold_digests: usize,
}

fn replay(f: &Fixture) -> Outcome {
    let mut events = f.events.clone();
    events.sort_by_key(|e| e.at_s);
    let start = events.first().map(|e| e.at_s).unwrap_or(0);
    let mut seats: BTreeMap<String, Seat> = BTreeMap::new();
    let (mut revision, mut settled, mut verdict) = (String::new(), false, None);
    let mut ep: Option<Episode> = None;
    let mut out = Outcome::default();
    let mut noted: BTreeSet<(String, u64)> = BTreeSet::new();
    let mut next = 0;
    let mut t = start;
    while t <= f.end_s {
        let now = ms(t);
        while next < events.len() && events[next].at_s <= t {
            let e = &events[next];
            let at = ms(e.at_s);
            if let (Some(id), Some(word)) = (&e.seat, &e.state) {
                let s = seats.entry(id.clone()).or_insert(Seat {
                    word: String::new(),
                    since: at,
                    last: at,
                });
                (s.word, s.since, s.last) = (word.clone(), at, at);
            }
            revision = e.revision.clone().unwrap_or(revision);
            settled = e.settled.unwrap_or(settled);
            if let Some(v) = &e.verdict {
                verdict = Some(if v == "pass" {
                    Verdict::Pass
                } else {
                    Verdict::Changes
                });
            }
            next += 1;
        }
        // A working seat shows activity on every look; a stopped one keeps its last.
        for s in seats.values_mut().filter(|s| s.word == "working") {
            s.last = now;
        }
        let view = |id: &str, s: &Seat, children: bool, descendants_moving: bool| SeatView {
            id: id.into(),
            parent: (id != f.coordinator).then(|| f.coordinator.clone()),
            state: state(&facts(s, children), now),
            last: s.last,
            waits_on: None,
            descendants_moving,
        };
        let tree: Vec<SeatView> = seats
            .iter()
            .filter(|(id, _)| **id != f.coordinator)
            .map(|(id, s)| view(id, s, false, false))
            .collect();
        let children = tree
            .iter()
            .any(|s| s.state.counts_live() && s.state != SeatState::Resting);
        let moving = tree.iter().any(|s| s.state.moving());
        let item = ItemFacts {
            id: f.item.clone(),
            revision: revision.clone(),
            writer: tree
                .iter()
                .find(|s| s.id == f.writer && s.state != SeatState::Ended)
                .map(|s| s.id.clone()),
            settled,
            gate_needs_verdict: true,
            verdict,
            coordinator: seats
                .get(&f.coordinator)
                .map(|s| view(&f.coordinator, s, children, moving)),
            seats: tree.clone(),
            ..ItemFacts::default()
        };
        let (kept, alert) = watch(&item, ep.as_ref(), now);
        ep = kept;
        out.alerts.extend(alert.map(|a| (t, a)));
        for (id, s) in &seats {
            if let Some(cause) = hold_cause(&s.word)
                && hold_note(cause, s.since, now) == Some(HoldNote::Digest)
                && noted.insert((id.clone(), s.since))
            {
                out.hold_digests += 1;
            }
        }
        t += STEP_S;
    }
    out
}

fn to(alerts: &[(i64, Alert)], seat: &str) -> usize {
    alerts
        .iter()
        .filter(|(_, a)| a.to == To::Seat(seat.into()))
        .count()
}

fn episodes(alerts: &[(i64, Alert)]) -> BTreeSet<String> {
    alerts.iter().map(|(_, a)| a.key.clone()).collect()
}

fn load(json: &str) -> Fixture {
    serde_json::from_str(json).expect("fixture")
}

#[test]
fn liveness_replay_t195_writer_gets_none_of_the_four_nudges_after_the_pass() {
    let f = load(include_str!("fixtures/t195.json"));
    let out = replay(&f);
    // The old core: 4 nudges to the writer (m42, m50, m58, m62) and 1 owner stall card (m64).
    assert_eq!(to(&out.alerts, "W"), 0, "{:?}", out.alerts);
    assert_eq!(to(&out.alerts, "R"), 0);
    // After the pass the next actor is the coordinator: one episode, the approved change waits to merge. Its A2 has
    // no parent seat above the coordinator, so the episode is A1 to the coordinator and A3 to the Digest.
    assert_eq!(
        episodes(&out.alerts),
        BTreeSet::from(["t195:ec76cd406:passed".to_string()])
    );
    let lines: Vec<(u8, To)> = out
        .alerts
        .iter()
        .map(|(_, a)| (a.line, a.to.clone()))
        .collect();
    assert_eq!(lines, vec![(1, To::Seat("L".into())), (3, To::Digest)]);
    // A1 comes 20 min after the tree's last move (the Reviewer's turn end at 152 s), not earlier.
    assert!(out.alerts[0].0 >= 152 + 1200, "{:?}", out.alerts[0]);
}

#[test]
fn liveness_replay_22_delivery_holds_make_no_stall_line_under_any_cause() {
    #[derive(Deserialize)]
    struct Holds {
        holds: Vec<Hold>,
    }
    #[derive(Deserialize)]
    struct Hold {
        card: String,
        waited_s: i64,
        cleared_s: Option<i64>,
    }
    let holds: Holds =
        serde_json::from_str(include_str!("fixtures/delivery_holds.json")).expect("fixture");
    assert_eq!(holds.holds.len(), 22);
    // The log does not say why each row was held, so every hold is replayed under every cause.
    for cause in ["prompt_open", "dialog", "composer_draft", "busy", "unknown"] {
        let mut digests = 0;
        for h in &holds.holds {
            // The writer's turn ended a minute before the row was queued (the item still open, nothing settled);
            // the row waits until the seat moved again (an hour when the log never says), then the seat works a
            // minute and the replay ends.
            let clear = h.cleared_s.map(|c| h.waited_s + c).unwrap_or(3600);
            let f = Fixture {
                item: h.card.clone(),
                coordinator: "L".into(),
                writer: "W".into(),
                end_s: clear + 60,
                events: vec![
                    ev(-600, Some(("L", "resting")), Some("r1")),
                    ev(-600, Some(("W", "working")), None),
                    ev(-60, Some(("W", "resting")), None),
                    ev(0, Some(("W", &format!("held:{cause}"))), None),
                    ev(clear, Some(("W", "working")), None),
                ],
            };
            let out = replay(&f);
            assert!(
                out.alerts.is_empty(),
                "{} under {cause}: {:?}",
                h.card,
                out.alerts
            );
            digests += out.hold_digests;
        }
        // Owner stall cards: the old core made 22; the watch has no owner card at all, and no stall line here.
        // Only an unknown hold over 5 min writes its one Digest line.
        assert_eq!(digests, if cause == "unknown" { 22 } else { 0 }, "{cause}");
    }
}

fn ev(at_s: i64, seat: Option<(&str, &str)>, revision: Option<&str>) -> Event {
    Event {
        at_s,
        seat: seat.map(|(s, _)| s.into()),
        state: seat.map(|(_, w)| w.into()),
        revision: revision.map(Into::into),
        ..Event::default()
    }
}

#[test]
fn liveness_replay_p35_6r1_sigstop_still_alerts_one_episode() {
    let f = load(include_str!("fixtures/p35_6r1_sigstop.json"));
    let out = replay(&f);
    assert_eq!(episodes(&out.alerts).len(), 1, "{:?}", out.alerts);
    let (at, first) = &out.alerts[0];
    assert_eq!((first.line, &first.to), (1, &To::Seat("W".into())));
    assert_eq!(first.status, "writing");
    // Only after the stopped seat reads Quiet (25 min after its last activity at 5 s), and within one 30 s look of
    // the old core's nudge (1526 s).
    assert!((1505..1556).contains(at), "A1 at {at} s");
    // Left stopped for an hour, the episode stays one and stops at three lines: worker, its lead, the Digest.
    let long = Fixture { end_s: 3600, ..f };
    let lines: Vec<(u8, To)> = replay(&long)
        .alerts
        .iter()
        .map(|(_, a)| (a.line, a.to.clone()))
        .collect();
    assert_eq!(
        lines,
        vec![
            (1, To::Seat("W".into())),
            (2, To::Seat("L".into())),
            (3, To::Digest)
        ]
    );
}

#[test]
fn liveness_replay_t195_coordinator_busy_held_or_asking_after_the_pass_makes_no_line() {
    for word in [
        "held:composer_draft",
        "held:busy",
        "held:unknown",
        "needs_you",
        "working",
    ] {
        let mut f = load(include_str!("fixtures/t195.json"));
        // The coordinator stays in `word` from just after the pass to the end of the log.
        f.events
            .retain(|e| e.seat.as_deref() != Some("L") || e.at_s < 0);
        f.events.push(ev(100, Some(("L", word)), None));
        let out = replay(&f);
        assert!(out.alerts.is_empty(), "{word}: {:?}", out.alerts);
    }
}

#[test]
fn liveness_replay_p35_6r1_after_a1_a_hold_never_escalates() {
    for word in ["held:composer_draft", "held:unknown", "held:busy"] {
        let mut f = load(include_str!("fixtures/p35_6r1_sigstop.json"));
        f.end_s = 3600;
        f.events.push(ev(1600, Some(("W", word)), None));
        let out = replay(&f);
        let lines: Vec<u8> = out.alerts.iter().map(|(_, a)| a.line).collect();
        assert_eq!(lines, vec![1], "{word}: {:?}", out.alerts);
    }
}

#[test]
fn liveness_replay_p35_6r1_work_after_a1_restarts_the_ten_minutes_to_a2() {
    let mut f = load(include_str!("fixtures/p35_6r1_sigstop.json"));
    f.end_s = 3600;
    f.events.push(ev(1700, Some(("W", "working")), None));
    f.events.push(ev(1800, Some(("W", "resting")), None));
    let out = replay(&f);
    let a2 = out.alerts.iter().find(|(_, a)| a.line == 2).expect("A2");
    assert!(a2.0 >= 1800 + 600, "A2 at {} s: {:?}", a2.0, out.alerts);
}
