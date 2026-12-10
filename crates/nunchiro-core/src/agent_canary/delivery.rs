//! VC1 part B: a new agent version is checked for delivery on the first real session that gets a message. Three steps
//! are read with the readers the delivery path already uses (`sessions/deliver.rs`): the typed message landed (the
//! agent echoed it into its input box, or took a turn from it), Enter submitted it (a turn began), and the turn end was
//! read (the queue counted a finished turn). Each step that passed is kept in the version's record.
//!
//! A step not seen within `STEP_LIMIT` is a miss; two misses in a row put its sentence in the record's failures, which
//! the canary's card shows. A session that exits or closes before its turn end is no miss: the next message is watched.
//! A failure is never final: the next message on that version is watched again, and a pass takes the sentence off the
//! card; the owner's Trust this version on the card (`trust`) marks the version checked.
//!
//! Until all three passed, seats that sessions start on that version wait (`seat_waits`, held in `pressure::wait` with
//! the owner's Start anyway); the first seat on a new version is not held, since it is the one that gets checked. The
//! owner's own starts are never held. Part A (`turn`) also runs one turn of its own on a new version, which reports
//! through the same `sent` and `tick`; one miss on that turn is already a failure.
use super::{Kept, Record, current, key, save, with};
use crate::api::AgentKind;
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) const NO_LANDED: &str = "a typed message did not reach its input box within 2 minutes";
pub(crate) const NO_SUBMIT: &str = "Enter did not submit a typed message within 2 minutes";
pub(crate) const NO_TURN_END: &str =
    "the end of a turn was not read within 2 minutes of the agent going quiet";
/// After `OVERDUE` of checking with no pass, the card says why, as far as the watches saw it.
pub(crate) const NEVER_TURN_END: &str =
    "the end of a turn was never read in 10 minutes of checking";
pub(crate) const ENDED_EVERY: &str = "the agent ended on every message in 10 minutes of checking";
pub(super) const STEPS: [&str; 5] = [
    NO_LANDED,
    NO_SUBMIT,
    NO_TURN_END,
    NEVER_TURN_END,
    ENDED_EVERY,
];
/// How long a version may be checked without a pass before the card shows: an agent that never goes quiet (no miss is
/// counted while it works) or that ends on every message (no miss either) still gets a card, and its Trust.
const OVERDUE: Duration = Duration::from_secs(600);
/// How long one step may take: from the message's Enter to the turn's start, and from the agent going quiet (not
/// working) to its turn end. A long turn is never cut: only a quiet agent counts.
const STEP_LIMIT: Duration = Duration::from_secs(120);
/// Misses in a row before a step fails: one slow or interrupted turn is no failure.
const STRIKES: u8 = 2;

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

/// A version's check in progress: since its first watched message, how many watches began, and how many of them ended
/// with their session (it exited or closed) before the turn end.
#[derive(Debug)]
pub(crate) struct Waited {
    since: Instant,
    watches: u32,
    ended: u32,
}

/// What one look at the watched session found.
#[derive(Debug, PartialEq, Eq)]
enum Out {
    /// Still going.
    Going,
    /// All three steps seen.
    Passed,
    /// This step was not seen in time.
    Missed(&'static str),
}

pub(super) fn checked(r: &Record) -> bool {
    r.landed && r.submitted && r.turn_end
}
/// The record of `kind` that still needs its delivery seen: this build's, not yet checked (a failed one is watched
/// again).
fn wanted<'a>(kept: &'a mut Kept, k: &str, version: &str) -> Option<&'a mut Record> {
    kept.state
        .get_mut(k)
        .filter(|r| current(r, version) && !checked(r))
}

/// The core wrote a message and its Enter into session `id` (`echoed`: the agent drew it in its box first); `seq` is
/// the queue's count of finished turns then. Starts or renews the watch on that session; another session takes it over
/// only once the watched one's message is older than `STEP_LIMIT` with nothing read. The canary's own turn always
/// takes it: a builder's long turn would otherwise keep it past the turn's limit, and the held seats wait on. The
/// trade-off: when that turn then ends with no answer, the session it took the watch from is no longer watched for its
/// turn end, so the check waits for the next message of that kind.
pub(crate) fn sent(home: &Path, kind: AgentKind, version: &str, id: &str, echoed: bool, seq: u64) {
    let Some(k) = key(kind) else { return };
    if !checks(home) {
        return;
    }
    with(home, |kept| {
        let Some(r) = wanted(kept, k, version) else {
            return;
        };
        let was = r.landed;
        r.landed |= echoed;
        let landed = r.landed != was;
        let taken = !super::turn::is_turn(kept, k, id)
            && kept
                .deliveries
                .get(k)
                .is_some_and(|w| w.session != id && w.sent.elapsed() < STEP_LIMIT);
        if !taken {
            let waited = kept.waited.entry(k.into()).or_insert(Waited {
                since: Instant::now(),
                watches: 0,
                ended: 0,
            });
            waited.watches += 1;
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

/// One delivery pass of the watched session `id`: its version (`None`: it is gone), whether its agent still runs and
/// works now, and the queue's count of finished turns. A session that ended or went is dropped from the watch with no
/// miss: the next message is watched.
pub(crate) fn tick(
    home: &Path,
    kind: AgentKind,
    version: Option<&str>,
    id: &str,
    live: bool,
    working: bool,
    seq: u64,
) {
    let Some(k) = key(kind) else { return };
    with(home, |kept| {
        let Some(mut w) = kept.deliveries.remove(k).filter(|w| w.session == id) else {
            return;
        };
        let Some(version) = version.filter(|_| live) else {
            if let Some(w) = kept.waited.get_mut(k) {
                w.ended += 1;
            }
            return;
        };
        let Some(r) = wanted(kept, k, version) else {
            return;
        };
        let before = (r.landed, r.submitted, r.turn_end);
        let out = step(&mut w, r, working, seq, Instant::now());
        let mut change = before != (r.landed, r.submitted, r.turn_end);
        match out {
            Out::Going => {
                kept.deliveries.insert(k.into(), w);
            }
            Out::Passed => change |= passed(kept, k),
            Out::Missed(why) => {
                let turn = super::turn::is_turn(kept, k, id);
                change |= missed(kept, k, why, turn)
            }
        }
        if change {
            save(home, &kept.state);
            crate::pty::wake_windows();
        }
    });
}

/// The core pressed Enter again on session `id` until its tries ran out and the words stayed in the box: a miss.
pub(crate) fn enter_not_taken(home: &Path, kind: AgentKind, version: &str, id: &str) {
    let Some(k) = key(kind) else { return };
    with(home, |kept| {
        if kept.deliveries.get(k).is_none_or(|w| w.session != id)
            || wanted(kept, k, version).is_none()
        {
            return;
        }
        kept.deliveries.remove(k);
        let turn = super::turn::is_turn(kept, k, id);
        if missed(kept, k, NO_SUBMIT, turn) {
            save(home, &kept.state);
        }
    });
}

/// All three seen: the misses are forgotten and an earlier failure leaves the card. Whether the record changed.
fn passed(kept: &mut Kept, k: &str) -> bool {
    kept.strikes.remove(k);
    kept.waited.remove(k);
    let Some(r) = kept.state.get_mut(k) else {
        return false;
    };
    let had = r.failed.len();
    r.failed.retain(|f| !STEPS.contains(&f.as_str()));
    had != r.failed.len()
}

/// A miss of step `why`: the second in a row (the first on the canary's own `turn`, which has no second message) is a
/// failure on the card (once), and the count starts again. Whether the record changed.
fn missed(kept: &mut Kept, k: &str, why: &'static str, turn: bool) -> bool {
    if let Some(t) = kept.turns.get_mut(k).filter(|_| turn) {
        t.missed = Some(why);
    }
    let n = kept.strikes.entry(k.into()).or_insert(0);
    *n += 1;
    if *n < STRIKES && !turn {
        return false;
    }
    kept.strikes.remove(k);
    let Some(r) = kept.state.get_mut(k) else {
        return false;
    };
    if r.failed.iter().any(|f| f == why) {
        return false;
    }
    r.failed.push(why.into());
    true
}

/// The owner's Trust this version on the canary's card: every agent version this build checks and has not seen deliver
/// counts as checked, and its card goes. How many were trusted.
pub(crate) fn trust(home: &Path) -> usize {
    with(home, |kept| {
        let mut n = 0;
        for (k, r) in kept.state.iter_mut() {
            if r.build == super::build() && (!checked(r) || !r.failed.is_empty()) {
                (r.landed, r.submitted, r.turn_end) = (true, true, true);
                r.failed.clear();
                kept.deliveries.remove(k);
                kept.strikes.remove(k);
                kept.waited.remove(k);
                n += 1;
            }
        }
        if n > 0 {
            save(home, &kept.state);
            crate::pty::wake_windows();
        }
        n
    })
}

/// Every delivery pass, watched or not: a check that waited `OVERDUE` with no pass puts why on the card, once.
pub(crate) fn overdue(home: &Path, kind: AgentKind) {
    let Some(k) = key(kind) else { return };
    with(home, |kept| {
        if overdue_at(kept, k, Instant::now()) {
            save(home, &kept.state);
            crate::pty::wake_windows();
        }
    });
}
/// `overdue` at `now`: whether the record changed.
fn overdue_at(kept: &mut Kept, k: &str, now: Instant) -> bool {
    let Some(w) = kept.waited.get(k) else {
        return false;
    };
    if now.saturating_duration_since(w.since) < OVERDUE {
        return false;
    }
    let why = match w.ended > 0 && w.ended >= w.watches {
        true => ENDED_EVERY,
        false => NEVER_TURN_END,
    };
    kept.waited.remove(k);
    let Some(r) = kept
        .state
        .get_mut(k)
        .filter(|r| r.build == super::build() && !checked(r))
    else {
        return false;
    };
    if r.failed.iter().any(|f| f == why) {
        return false;
    }
    r.failed.push(why.into());
    true
}

/// One look at the watch at `now`.
fn step(w: &mut Watch, r: &mut Record, working: bool, seq: u64, now: Instant) -> Out {
    if working || seq != w.seq {
        // A turn began from the message: it reached the agent and Enter took it.
        w.began = true;
        r.landed = true;
        r.submitted = true;
    }
    if seq > w.seq {
        r.turn_end = true;
    }
    if checked(r) {
        return Out::Passed;
    }
    match (w.began, working) {
        (false, _) if now.saturating_duration_since(w.sent) >= STEP_LIMIT => {
            Out::Missed(if w.echoed { NO_SUBMIT } else { NO_LANDED })
        }
        (true, true) => {
            w.quiet = None;
            Out::Going
        }
        (true, false) => {
            let quiet = *w.quiet.get_or_insert(now);
            match now.saturating_duration_since(quiet) >= STEP_LIMIT {
                true => Out::Missed(NO_TURN_END),
                false => Out::Going,
            }
        }
        _ => Out::Going,
    }
}

/// Whether a seat a session starts with `kind` waits: its version is new to this core build, a seat already started on
/// it, and its delivery was not seen yet (or failed). The owner's Start anyway passes it.
/// shortcut: read over every core home this process keeps (one, outside tests), since the start check has no home;
/// pass the home in once the start checks take one.
pub(crate) fn seat_waits(kind: AgentKind) -> bool {
    any_record(kind, |kept, k, r| kept.spawned.contains(k) && !checked(r))
}

/// Whether `kind`'s version failed a step (its card is up), so the wait says so.
pub(crate) fn check_failed(kind: AgentKind) -> bool {
    any_record(kind, |_, _, r| {
        r.failed.iter().any(|f| STEPS.contains(&f.as_str()))
    })
}

fn any_record(kind: AgentKind, f: impl Fn(&Kept, &str, &Record) -> bool) -> bool {
    let Some(k) = key(kind) else { return false };
    let all = super::KEPT.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().filter(|(home, _)| seen(home)).any(|(_, kept)| {
        kept.state
            .get(k)
            .is_some_and(|r| r.build == super::build() && f(kept, k, r))
    })
}

/// Whether this core checks delivery and holds seats for it: not a test core (`NUNCHIRO_KEYCHAIN` set, as cargo sets it
/// for every test, or a home under the temp folder, `start_secrets::temp_home`), whose fake agents never deliver like a
/// real one and whose second seats would wait. In this crate's unit tests only the home a test names (`SEATS_HOME`).
#[cfg(not(test))]
pub(crate) fn checks(home: &Path) -> bool {
    std::env::var_os("NUNCHIRO_KEYCHAIN").is_none() && !crate::start_secrets::temp_home(home)
}
#[cfg(test)]
pub(crate) fn checks(home: &Path) -> bool {
    seen(home)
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
/// A unit test's own home, the only one its thread checks.
#[cfg(test)]
pub(crate) fn opt_in(home: Option<&Path>) {
    SEATS_HOME.with(|h| *h.borrow_mut() = home.map(Path::to_path_buf));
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
        assert_eq!(step(&mut w, &mut r, false, 4, t), Out::Going, "nothing yet");
        assert_eq!(
            step(&mut w, &mut r, true, 4, t),
            Out::Going,
            "the turn began"
        );
        assert!(r.landed && r.submitted && !r.turn_end);
        assert_eq!(
            step(&mut w, &mut r, false, 5, t),
            Out::Passed,
            "the turn end"
        );
        assert!(checked(&r));
    }

    #[test]
    fn each_step_not_seen_in_time_is_a_miss_named_by_its_step() {
        let t = Instant::now();
        let late = t + STEP_LIMIT;
        let mut r = Record::default();
        assert_eq!(
            step(&mut watch(false, t), &mut r, false, 4, late),
            Out::Missed(NO_LANDED)
        );
        assert_eq!(
            step(&mut watch(true, t), &mut r, false, 4, late),
            Out::Missed(NO_SUBMIT)
        );
        let (mut r, mut w) = (Record::default(), watch(true, t));
        step(&mut w, &mut r, true, 4, t);
        assert_eq!(
            step(&mut w, &mut r, false, 4, t),
            Out::Going,
            "quiet starts"
        );
        assert_eq!(
            step(&mut w, &mut r, true, 4, late - Duration::from_secs(1)),
            Out::Going,
            "working again"
        );
        assert_eq!(
            step(&mut w, &mut r, false, 4, late),
            Out::Going,
            "quiet again: its clock starts over"
        );
        assert_eq!(
            step(&mut w, &mut r, false, 4, late + STEP_LIMIT),
            Out::Missed(NO_TURN_END)
        );
        assert!(r.landed && r.submitted && !r.turn_end && r.failed.is_empty());
    }

    #[test]
    fn a_long_turn_is_never_a_miss() {
        let t = Instant::now();
        let (mut r, mut w) = (Record::default(), watch(true, t));
        for minutes in 0..60 {
            let now = t + Duration::from_secs(60 * minutes);
            assert_eq!(step(&mut w, &mut r, true, 4, now), Out::Going);
        }
    }

    fn home(tag: &str) -> std::path::PathBuf {
        let home =
            std::env::temp_dir().join(format!("nunchiro-canary-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        SEATS_HOME.with(|h| *h.borrow_mut() = Some(home.clone()));
        home
    }
    const V: &str = "9.9.9 (Codex)";
    fn record(home: &Path) {
        with(home, |kept| {
            let r = Record {
                version: V.into(),
                build: super::super::build().into(),
                ..Default::default()
            };
            kept.state.insert("codex".into(), r);
        });
    }

    #[test]
    fn a_test_core_checks_nothing_and_holds_no_seat() {
        let h = std::env::temp_dir().join(format!("nunchiro-canary-off-{}", std::process::id()));
        std::fs::create_dir_all(&h).unwrap();
        SEATS_HOME.with(|s| *s.borrow_mut() = None); // not the home this test opts in
        assert!(!checks(&h));
        sent(&h, AgentKind::Codex, V, "s1", true, 0);
        assert!(watched(&h, AgentKind::Codex).is_none(), "no watch");
        // The rule outside unit tests: a temp-folder home, or cargo's NUNCHIRO_KEYCHAIN, is a test core.
        assert!(crate::start_secrets::temp_home(&h));
        assert!(
            std::env::var_os("NUNCHIRO_KEYCHAIN").is_some(),
            "cargo sets it for every test"
        );
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn seats_wait_on_a_new_version_after_its_first_seat_until_its_delivery_is_seen() {
        let (home, kind) = (home("seats"), AgentKind::Codex);
        record(&home);
        assert!(
            !seat_waits(kind),
            "no seat on it yet: the first one is not held"
        );
        with(&home, |kept| kept.spawned.insert("codex".into()));
        assert!(seat_waits(kind), "a seat runs on it: the next ones wait");
        sent(&home, kind, V, "s1", true, 0);
        assert_eq!(watched(&home, kind).as_deref(), Some("s1"));
        sent(&home, kind, V, "s2", true, 0);
        assert_eq!(
            watched(&home, kind).as_deref(),
            Some("s1"),
            "the watched session keeps it"
        );
        tick(&home, kind, Some(V), "s1", true, true, 0);
        assert!(seat_waits(kind), "submitted, no turn end yet");
        tick(&home, kind, Some(V), "s1", true, false, 1);
        assert!(!seat_waits(kind), "all three steps seen");
        assert!(watched(&home, kind).is_none());
        let saved: crate::agent_canary::State =
            serde_json::from_slice(&std::fs::read(home.join(super::super::FILE)).unwrap()).unwrap();
        assert!(checked(&saved["codex"]), "kept on disk");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_check_that_never_passes_raises_the_card_after_ten_minutes_with_why() {
        let (home, kind) = (home("overdue"), AgentKind::Codex);
        record(&home);
        // The agent works on and on: no miss, but after 10 minutes the card says no turn end was read.
        sent(&home, kind, V, "s1", true, 0);
        tick(&home, kind, Some(V), "s1", true, true, 0);
        let late = Instant::now() + OVERDUE;
        with(&home, |kept| {
            assert!(!overdue_at(kept, "codex", late - Duration::from_secs(1)))
        });
        with(&home, |kept| assert!(overdue_at(kept, "codex", late)));
        assert!(check_failed(kind));
        assert!(
            super::super::problem(&home)
                .unwrap()
                .cause
                .contains(NEVER_TURN_END)
        );
        // A retry: every watched session ends before its turn end, so the card says the agent ended each time.
        assert_eq!(trust(&home), 1);
        record(&home);
        for id in ["s2", "s3"] {
            sent(&home, kind, V, id, true, 0);
            tick(&home, kind, Some(V), id, false, false, 0);
        }
        let late = Instant::now() + OVERDUE;
        with(&home, |kept| assert!(overdue_at(kept, "codex", late)));
        let card = super::super::problem(&home).unwrap();
        assert!(card.cause.contains(ENDED_EVERY), "{}", card.cause);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_session_that_ends_is_no_miss_and_two_misses_fail_until_a_pass_or_trust() {
        let (home, kind) = (home("retry"), AgentKind::Codex);
        record(&home);
        with(&home, |kept| kept.spawned.insert("codex".into()));
        // The watched session exits before its turn end: dropped, no miss, nothing on the card.
        sent(&home, kind, V, "s1", true, 0);
        tick(&home, kind, Some(V), "s1", false, false, 0);
        assert!(watched(&home, kind).is_none() && !check_failed(kind));
        // One run-out of extra Enters is a miss, the second in a row a failure.
        sent(&home, kind, V, "s2", true, 0);
        enter_not_taken(&home, kind, V, "s2");
        assert!(!check_failed(kind), "one miss is no failure");
        sent(&home, kind, V, "s2", true, 0);
        enter_not_taken(&home, kind, V, "s2");
        assert!(check_failed(kind) && seat_waits(kind));
        // The next message is watched again; its pass takes the failure off the card and frees the seats.
        sent(&home, kind, V, "s3", true, 0);
        assert_eq!(watched(&home, kind).as_deref(), Some("s3"));
        tick(&home, kind, Some(V), "s3", true, false, 1);
        assert!(!check_failed(kind) && !seat_waits(kind));
        // Trust marks a failing version checked.
        record(&home);
        sent(&home, kind, V, "s4", true, 0);
        enter_not_taken(&home, kind, V, "s4");
        sent(&home, kind, V, "s4", true, 0);
        enter_not_taken(&home, kind, V, "s4");
        assert!(check_failed(kind));
        assert_eq!(trust(&home), 1);
        assert!(!check_failed(kind) && !seat_waits(kind));
        assert!(super::super::problem(&home).is_none(), "the card is gone");
        let _ = std::fs::remove_dir_all(&home);
    }
}
