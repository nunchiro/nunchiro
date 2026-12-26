//! Independent cases of one test at the same time: most of their time is waiting, not work.
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::thread::{Builder, scope};

const AT_ONCE: usize = 4;

/// Runs `run` for each of `cases`, at most `AT_ONCE` at the same moment, and gives the results in the order of the
/// cases. Each case has a thread of its own, so it starts with fresh thread-local values; it needs its own home too. A
/// case that panics stops no other: the test fails when all are over, and says which ones failed and why.
pub(super) fn each_case<C: std::fmt::Debug + Sync, R: Send>(
    cases: &[C],
    run: impl Fn(&C) -> R + Sync,
) -> Vec<R> {
    let (next, ended) = (AtomicUsize::new(0), Mutex::new(vec![]));
    scope(|s| {
        for _ in 0..AT_ONCE {
            s.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::SeqCst);
                    let Some(case) = cases.get(n) else { return };
                    let named = Builder::new().name(format!("{case:?}"));
                    let end = scope(|one| named.spawn_scoped(one, || run(case)).unwrap().join());
                    ended.lock().unwrap().push((n, end));
                }
            });
        }
    });
    let mut ended = ended.into_inner().unwrap();
    ended.sort_by_key(|(n, _)| *n);
    let (mut results, mut failed) = (vec![], vec![]);
    for (n, end) in ended {
        match end {
            Ok(result) => results.push(result),
            Err(why) => {
                let text = why.downcast_ref::<String>().cloned();
                let text = text.or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string()));
                failed.push(format!("{:?}: {}", cases[n], text.unwrap_or_default()));
            }
        }
    }
    let count = failed.len();
    assert!(
        failed.is_empty(),
        "{count} of {} cases failed:\n{}",
        cases.len(),
        failed.join("\n")
    );
    results
}

#[test]
fn four_cases_run_at_once_and_no_more() {
    let [started, running, most] = [const { AtomicUsize::new(0) }; 3];
    let cases: Vec<usize> = (0..8).collect();
    let doubled = each_case(&cases, |n| {
        most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
        started.fetch_add(1, Ordering::SeqCst);
        // Ends only when the other three of its four have started too.
        super::wait_for("four at once", &mut || {
            started.load(Ordering::SeqCst) >= (n / AT_ONCE + 1) * AT_ONCE
        });
        running.fetch_sub(1, Ordering::SeqCst);
        n * 2
    });
    assert_eq!(doubled, [0, 2, 4, 6, 8, 10, 12, 14], "in their order");
    assert_eq!(most.load(Ordering::SeqCst), AT_ONCE);
}

#[test]
fn a_failed_case_is_named_and_the_others_still_run() {
    let ran = AtomicUsize::new(0);
    let all = std::panic::AssertUnwindSafe(|| {
        each_case(&["a", "b", "c", "d", "e", "f"], |case| {
            ran.fetch_add(1, Ordering::SeqCst);
            assert!(!["a", "e"].contains(case), "no {case}");
        })
    });
    let why = std::panic::catch_unwind(all).unwrap_err();
    let why = why.downcast_ref::<String>().unwrap();
    assert_eq!(why, "2 of 6 cases failed:\n\"a\": no a\n\"e\": no e");
    assert_eq!(ran.load(Ordering::SeqCst), 6);
}
