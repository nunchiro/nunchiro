//! VC1 part B: a new agent version is checked for delivery on the first real session that gets a message. Three steps
//! are read with the readers the delivery path already uses (`sessions/deliver.rs`): the typed message landed (the
//! agent echoed it into its input box, or took a turn from it), Enter submitted it (a turn began), and the turn end was
//! read (the queue counted a finished turn). Each step that passed is kept in the version's record; a step not seen
//! within `STEP_LIMIT` puts its sentence in the record's failures, which the canary's card shows.
//!
//! Until all three passed, seats that sessions start on that version wait (`seat_waits`, held in `pressure::wait` with
//! the owner's Start anyway); the first seat on a new version is not held, since it is the one that gets checked. The
//! owner's own starts are never held. An active probe (a throwaway session sending a fixed prompt) can report through
//! the same `sent` and `tick`; none runs today, so a version is checked only once a session of the owner's gets a
//! message.
use super::{Kept, Record, current, key, save, with};
use crate::api::AgentKind;
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) const NO_LANDED: &str = "a typed message did not reach its input box within 2 minutes";
pub(crate) const NO_SUBMIT: &str = "Enter did not submit a typed message within 2 minutes";
pub(crate) const NO_TURN_END: &str =
    "the end of a turn was not read within 2 minutes of the agent going quiet";
/// How long one step may take: from the message's Enter to the turn's start, and from the agent going quiet (not
/// working) to its turn end. A long turn is never cut: only a quiet agent counts.
const STEP_LIMIT: Duration = Duration::from_secs(120);

/// The session whose delivery is being watched, from its last message the core wrote.
pub(crate) struct Watch {
    session: String,
    /// The queue's count of finished turns when the message went in.
    seq: u64,
    sent: Instant,
    echoed: bool,
    /// When the agent was last seen working on it, and when it went quiet after that.
    began: bool,
    quiet: Option<Instant>,
}

fn checked(r: &Record) -> bool {
    r.landed && r.submitted && r.turn_end
}
fn failed(r: &Record) -> bool {
    r.failed
        .iter()
        .any(|f| [NO_LANDED, NO_SUBMIT, NO_TURN_END].contains(&f.as_str()))
}
/// The record of `kind` that still needs its delivery seen: this build's, not yet checked, not failed.
fn wanted<'a>(kept: &'a mut Kept, k: &str, version: &str) -> Option<&'a mut Record> {
    kept.state
        .get_mut(k)
        .filter(|r| current(r, version) && !checked(r) && !failed(r))
}

/// The core wrote a message and its Enter into session `id` (`echoed`: the agent drew it in its box first); `seq` is
/// the queue's count of finished turns then. Starts or renews the watch on that session; another session takes it over
/// only once the watched one's message is older than `STEP_LIMIT` with nothing read.
pub(crate) fn sent(home: &Path, kind: AgentKind, version: &str, id: &str, echoed: bool, seq: u64) {
    let Some(k) = key(kind) else { return };
    with(home, |kept| {
        let Some(r) = wanted(kept, k, version) else {
            return;
        };
        let was = r.landed;
        r.landed |= echoed;
        let landed = r.landed != was;
        let taken = kept
            .deliveries
            .get(k)
            .is_some_and(|w| w.session != id && w.sent.elapsed() < STEP_LIMIT);
        if !taken {
            let w = Watch {
                session: id.into(),
                seq,
                sent: Instant::now(),
                echoed,
                began: false,
                quiet: None,
            };
            kept.deliveries.insert(k.into(), w);
        }
        if landed {
            save(home, &kept.state);
        }
    });
}

/// The session being watched for `kind`, so the delivery pass reads only its state.
pub(crate) fn watched(home: &Path, kind: AgentKind) -> Option<String> {
    let k = key(kind)?;
    with(home, |kept| {
        kept.deliveries.get(k).map(|w| w.session.clone())
    })
}

/// One delivery pass of the watched session: whether it works now and the queue's count of finished turns.
pub(crate) fn tick(home: &Path, kind: AgentKind, version: &str, id: &str, working: bool, seq: u64) {
    let Some(k) = key(kind) else { return };
    with(home, |kept| {
        let Some(mut w) = kept.deliveries.remove(k).filter(|w| w.session == id) else {
            return;
        };
        let Some(r) = wanted(kept, k, version) else {
            return;
        };
        let (keep, change) = step(&mut w, r, working, seq, Instant::now());
        if keep {
            kept.deliveries.insert(k.into(), w);
        }
        if change {
            save(home, &kept.state);
            crate::pty::wake_windows();
        }
    });
}

/// The core pressed Enter again on session `id` until its tries ran out and the words stayed in the box.
pub(crate) fn enter_not_taken(home: &Path, kind: AgentKind, version: &str, id: &str) {
    let Some(k) = key(kind) else { return };
    with(home, |kept| {
        if kept.deliveries.get(k).is_none_or(|w| w.session != id) {
            return;
        }
        if let Some(r) = wanted(kept, k, version) {
            r.failed.push(NO_SUBMIT.into());
            kept.deliveries.remove(k);
            save(home, &kept.state);
        }
    });
}

/// One step of the watch at `now`: whether it goes on, and whether the record changed.
fn step(w: &mut Watch, r: &mut Record, working: bool, seq: u64, now: Instant) -> (bool, bool) {
    let before = (r.landed, r.submitted, r.turn_end, r.failed.len());
    if working || seq != w.seq {
        // A turn began from the message: it reached the agent and Enter took it.
        w.began = true;
        r.landed = true;
        r.submitted = true;
    }
    if seq > w.seq {
        r.turn_end = true;
    }
    let mut keep = !checked(r);
    if keep {
        match (w.began, working) {
            (false, _) if now.saturating_duration_since(w.sent) >= STEP_LIMIT => {
                r.failed
                    .push(if w.echoed { NO_SUBMIT } else { NO_LANDED }.into());
                keep = false;
            }
            (true, true) => w.quiet = None,
            (true, false) => {
                let quiet = *w.quiet.get_or_insert(now);
                if now.saturating_duration_since(quiet) >= STEP_LIMIT {
                    r.failed.push(NO_TURN_END.into());
                    keep = false;
                }
            }
            _ => {}
        }
    }
    (
        keep,
        before != (r.landed, r.submitted, r.turn_end, r.failed.len()),
    )
}

/// Whether a seat a session starts with `kind` waits: its version is new to this core build, a seat already started on
/// it, and its delivery was not seen yet (or failed). The owner's Start anyway passes it.
/// shortcut: read over every core home this process keeps (one, outside tests), since the start check has no home;
/// pass the home in once the start checks take one.
pub(crate) fn seat_waits(kind: AgentKind) -> bool {
    let Some(k) = key(kind) else { return false };
    let all = super::KEPT.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().filter(|(home, _)| seen(home)).any(|(_, kept)| {
        kept.spawned.contains(k)
            && kept
                .state
                .get(k)
                .is_some_and(|r| r.build == super::build() && !checked(r))
    })
}

/// Every home outside tests; in a unit test only the home its own thread names (`SEATS_HOME`), so one test's record
/// never holds another test's starts in the same process.
#[cfg(not(test))]
fn seen(_: &Path) -> bool {
    true
}
#[cfg(test)]
fn seen(home: &Path) -> bool {
    SEATS_HOME.with(|h| h.borrow().as_deref() == Some(home))
}
#[cfg(test)]
thread_local! {
    static SEATS_HOME: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch(echoed: bool, now: Instant) -> Watch {
        Watch {
            session: "s1".into(),
            seq: 4,
            sent: now,
            echoed,
            began: false,
            quiet: None,
        }
    }

    #[test]
    fn a_message_that_lands_submits_and_ends_its_turn_passes_all_three_steps() {
        let (t, mut r) = (Instant::now(), Record::default());
        let mut w = watch(true, t);
        r.landed = true; // `sent` with the echo
        assert_eq!(
            step(&mut w, &mut r, false, 4, t),
            (true, false),
            "nothing yet"
        );
        assert_eq!(
            step(&mut w, &mut r, true, 4, t),
            (true, true),
            "the turn began"
        );
        assert!(r.landed && r.submitted && !r.turn_end);
        assert_eq!(
            step(&mut w, &mut r, false, 5, t),
            (false, true),
            "the turn end: done"
        );
        assert!(checked(&r) && r.failed.is_empty());
    }

    #[test]
    fn each_step_not_seen_in_time_is_named() {
        let t = Instant::now();
        let late = t + STEP_LIMIT;
        // No echo and no turn: the message did not land.
        let mut r = Record::default();
        assert_eq!(
            step(&mut watch(false, t), &mut r, false, 4, late),
            (false, true)
        );
        assert_eq!(r.failed, [NO_LANDED]);
        // Echoed, but no turn: Enter did not submit it.
        let mut r = Record {
            landed: true,
            ..Default::default()
        };
        assert_eq!(
            step(&mut watch(true, t), &mut r, false, 4, late),
            (false, true)
        );
        assert_eq!(r.failed, [NO_SUBMIT]);
        // The turn began, then the agent went quiet with no finished turn counted.
        let (mut r, mut w) = (Record::default(), watch(true, t));
        step(&mut w, &mut r, true, 4, t);
        assert_eq!(
            step(&mut w, &mut r, false, 4, t),
            (true, false),
            "quiet starts"
        );
        assert_eq!(
            step(&mut w, &mut r, true, 4, late - Duration::from_secs(1)),
            (true, false),
            "working again"
        );
        assert_eq!(
            step(&mut w, &mut r, false, 4, late),
            (true, false),
            "quiet again: its clock starts over"
        );
        assert_eq!(
            step(&mut w, &mut r, false, 4, late + STEP_LIMIT),
            (false, true)
        );
        assert_eq!(r.failed, [NO_TURN_END]);
        assert!(r.landed && r.submitted && !r.turn_end);
    }

    #[test]
    fn a_long_turn_is_never_a_failure() {
        let t = Instant::now();
        let (mut r, mut w) = (Record::default(), watch(true, t));
        for minutes in 0..60 {
            let now = t + Duration::from_secs(60 * minutes);
            assert!(step(&mut w, &mut r, true, 4, now).0);
        }
        assert!(r.failed.is_empty());
    }

    #[test]
    fn seats_wait_on_a_new_version_after_its_first_seat_until_its_delivery_is_seen() {
        let home =
            std::env::temp_dir().join(format!("nunchiro-canary-seats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let v = "9.9.9 (Claude Code)";
        let k = "codex";
        let kind = AgentKind::Codex;
        SEATS_HOME.with(|h| *h.borrow_mut() = Some(home.clone()));
        with(&home, |kept| {
            kept.state.insert(
                k.into(),
                Record {
                    version: v.into(),
                    build: super::super::build().into(),
                    ..Default::default()
                },
            );
        });
        assert!(
            !seat_waits(kind),
            "no seat on it yet: the first one is not held"
        );
        with(&home, |kept| kept.spawned.insert(k.into()));
        assert!(seat_waits(kind), "a seat runs on it: the next ones wait");
        sent(&home, kind, v, "s1", true, 0);
        assert_eq!(watched(&home, kind).as_deref(), Some("s1"));
        sent(&home, kind, v, "s2", true, 0);
        assert_eq!(
            watched(&home, kind).as_deref(),
            Some("s1"),
            "the watched session keeps it"
        );
        tick(&home, kind, v, "s1", true, 0);
        assert!(seat_waits(kind), "submitted, no turn end yet");
        tick(&home, kind, v, "s1", false, 1);
        assert!(!seat_waits(kind), "all three steps seen");
        assert!(watched(&home, kind).is_none());
        let saved: crate::agent_canary::State =
            serde_json::from_slice(&std::fs::read(home.join(super::super::FILE)).unwrap()).unwrap();
        assert!(checked(&saved[k]), "kept on disk");
        let _ = std::fs::remove_dir_all(&home);
    }
}
