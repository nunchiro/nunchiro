//! The line as the number of slots changes and an agent's calls follow each other.
use super::*;

/// `cargo test` of a session, asked at `now` with this number of slots.
fn turn(home: &Path, (session, call): (&str, &str), slots: usize, now: u64) -> Turn {
    let ask = Ask {
        home,
        session,
        agent: "",
        call,
        command: "cargo test",
        place: Path::new("/p"),
        slots: &|| slots,
        now,
    };
    super::ask(&ask, &|_| true, &|_| false)
}
fn home() -> PathBuf {
    let d = std::env::temp_dir().join(format!("gov-line-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A free slot is the first waiter's before it asks again, but that is a place in line and not a running job: with a
/// lower number by then it still waits. A running job always counts, and a waiter that stopped asking holds nobody.
#[test]
fn a_waiter_not_told_to_go_is_judged_again_with_the_number_of_now() {
    let h = home();
    let [s1, s2, s3, s4] = ["s1", "s2", "s3", "s4"].map(|s| (s, "c1"));
    assert_eq!(turn(&h, s1, 1, 1), Turn::Go);
    assert_eq!(turn(&h, s2, 1, 2), Turn::Wait(1));
    assert_ne!(turn(&h, s3, 2, 3), Turn::Go, "s2 is before it");
    assert_eq!(turn(&h, s2, 1, 4), Turn::Wait(1), "s1 has the one slot");
    assert_eq!(counts(&h), (1, 2));
    assert_eq!(turn(&h, s2, 2, 5), Turn::Go);
    assert_eq!(turn(&h, s3, 1, 6), Turn::Wait(1));
    assert_eq!(turn(&h, s2, 1, 7), Turn::Go, "told to go: it runs");
    done(&h, "s1", "c1", 8);
    assert_eq!(turn(&h, s3, 1, 9), Turn::Wait(1), "s2 still runs");
    assert_eq!(turn(&h, s4, 1, 10), Turn::Wait(2));
    done(&h, "s2", "c1", 11);
    assert_eq!(turn(&h, s4, 1, 12), Turn::Wait(2), "s3 is before it");
    let later = 9 + GONE_MS;
    assert_eq!(turn(&h, s4, 1, later), Turn::Go, "s3 stopped asking");
    std::fs::remove_dir_all(h).unwrap();
}

/// A waiting call that ended (Esc) keeps no slot from the same agent's next one; if both do ask, the one that runs
/// still counts.
#[test]
fn an_agents_waiting_call_does_not_hold_up_its_next_one() {
    let h = home();
    assert_eq!(turn(&h, ("s1", "c1"), 1, 1), Turn::Go);
    assert_eq!(turn(&h, ("s2", "c1"), 1, 2), Turn::Wait(1));
    done(&h, "s1", "c1", 3);
    assert_eq!(turn(&h, ("s2", "c2"), 1, 4), Turn::Go, "its c1 is over");
    assert_eq!(turn(&h, ("s2", "c1"), 1, 5), Turn::Wait(1), "c2 runs");
    std::fs::remove_dir_all(h).unwrap();
}
