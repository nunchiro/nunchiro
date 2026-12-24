//! When the auto-clean task asks git, and what it still sees between two looks.
use super::*;
use crate::worktree_clean::Candidate;

/// Ticks for 20 minutes over one merged, clean folder: the number of looks, and the minute the folder was due.
fn ticks(busy_at: Option<u64>) -> (usize, Option<f64>) {
    let path = PathBuf::from("/wt");
    let candidate = Candidate {
        path: path.clone(),
        merged: true,
        uncommitted: 0,
        running: false,
    };
    let (mut c, start) = (Cleaner::default(), Instant::now());
    let (mut looks, mut due) = (0, None);
    for secs in (0..20 * 60).step_by(TICK.as_secs() as usize) {
        let running = match busy_at {
            Some(at) if at == secs => vec![path.join("web")],
            _ => vec![],
        };
        if c.looks(true, start + Duration::from_secs(secs), &running) {
            looks += 1;
            let gone = c.due(true, 1 + secs * 1000, std::slice::from_ref(&candidate));
            if due.is_none() && !gone.is_empty() {
                due = Some(secs as f64 / 60.0);
            }
        }
    }
    (looks, due)
}

#[test]
fn git_is_asked_every_five_minutes_and_the_delay_stays() {
    assert_eq!(ticks(None), (4, Some(10.0)));
}

#[test]
fn a_session_between_two_looks_starts_the_delay_again() {
    // It ran only at 5:30: the look at 10:00 is the first that sees the folder idle again, not the third.
    assert_eq!(ticks(Some(330)), (4, None));
}

#[test]
fn turning_it_on_looks_at_the_next_tick() {
    let (mut c, at) = (Cleaner::default(), Instant::now());
    assert!(c.looks(true, at, &[]));
    assert!(!c.looks(true, at + TICK, &[]));
    assert!(c.looks(false, at + 2 * TICK, &[]));
    assert!(c.looks(true, at + 3 * TICK, &[]));
}
