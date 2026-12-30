use super::*;

const CORES: u32 = 10;
const LOAD: Option<f64> = Some(10.44);

fn at(start: Instant, secs: u64) -> Instant {
    start + Duration::from_secs(secs)
}
fn ticked(busy: u64, idle: u64) -> Option<Ticks> {
    Some(Ticks { busy, idle })
}
/// Two readings 10 seconds apart, half of the time idle.
fn half_idle(start: Instant) -> Usage {
    let mut usage = Usage::default();
    usage.take(start, ticked(1_000, 5_000));
    usage.take(at(start, 10), ticked(6_000, 10_000));
    usage
}

#[test]
fn a_high_load_with_idle_processors_is_not_a_full_machine() {
    let start = Instant::now();
    let usage = half_idle(start);
    let read = reading(LOAD, &usage, at(start, 11), CORES);
    assert_eq!(read, (Some(10.4), Some(5.0)));
}

#[test]
fn a_low_load_with_working_processors_is_not_a_free_machine() {
    let start = Instant::now();
    let mut usage = Usage::default();
    usage.take(start, ticked(0, 0));
    usage.take(at(start, 10), ticked(9_000, 1_000));
    let read = reading(Some(0.5), &usage, at(start, 10), CORES);
    assert_eq!(read, (Some(0.5), Some(1.0)));
}

#[test]
fn the_first_reading_gives_no_number() {
    let start = Instant::now();
    let mut usage = Usage::default();
    assert_eq!(reading(LOAD, &usage, start, CORES), (Some(10.4), None));
    usage.take(start, ticked(1_000, 5_000));
    assert_eq!(reading(LOAD, &usage, start, CORES), (Some(10.4), None));
}

#[test]
fn a_failed_reading_ends_the_number_and_two_new_ones_bring_it_back() {
    let start = Instant::now();
    let mut usage = half_idle(start);
    let idle = |usage: &Usage, secs| reading(LOAD, usage, at(start, secs), CORES).1;
    usage.take(at(start, 15), None);
    assert_eq!(idle(&usage, 15), None, "after the failed reading");
    usage.take(at(start, 20), ticked(9_000, 11_000));
    assert_eq!(idle(&usage, 20), None, "one reading after it");
    usage.take(at(start, 30), ticked(11_000, 19_000));
    assert_eq!(idle(&usage, 30), Some(8.0));
}

#[test]
fn a_counter_that_goes_backwards_gives_no_number() {
    let start = Instant::now();
    for after in [ticked(500, 9_000), ticked(9_000, 500)] {
        let mut usage = Usage::default();
        usage.take(start, ticked(1_000, 5_000));
        usage.take(at(start, 10), after);
        let read = reading(LOAD, &usage, at(start, 10), CORES);
        assert_eq!(read, (Some(10.4), None), "{after:?}");
    }
}

#[test]
fn readings_with_no_time_between_them_give_no_number() {
    let start = Instant::now();
    let mut usage = Usage::default();
    usage.take(start, ticked(1_000, 5_000));
    usage.take(start, ticked(1_001, 5_000));
    assert_eq!(reading(LOAD, &usage, start, CORES).1, None, "same moment");
    usage.take(at(start, 10), ticked(1_000, 5_000));
    let read = reading(LOAD, &usage, at(start, 10), CORES);
    assert_eq!(read.1, None, "same counters");
}

#[test]
fn an_early_reading_keeps_the_number_and_an_old_number_is_not_shown() {
    let start = Instant::now();
    let mut usage = half_idle(start);
    usage.take(at(start, 15), ticked(6_500, 10_000)); // five busy seconds are no window
    let idle = |usage: &Usage, secs| reading(LOAD, usage, at(start, secs), CORES).1;
    assert_eq!(idle(&usage, 40), Some(5.0));
    assert_eq!(idle(&usage, 41), None);
    // Readings that lie too far apart say nothing about now.
    usage.take(at(start, 100), ticked(7_000, 90_000));
    assert_eq!(idle(&usage, 100), None);
}

#[test]
fn linux_counters_count_disk_waits_as_idle_and_guest_time_once() {
    let stat = "cpu  100 20 30 400 50 6 7 8 90 10\ncpu0 1 1 1 1 1 1 1 1 1 1\n";
    assert_eq!(parse_linux_stat(stat), ticked(171, 450));
    for bad in ["", "cpu  1 2 3", "cpu  1 2 x 4 5", "cpu0 1 2 3 4 5"] {
        assert_eq!(parse_linux_stat(bad), None, "{bad:?}");
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn the_counters_of_this_machine_can_be_read() {
    let read = ticks().expect("no counters");
    assert!(read.busy > 0 && read.idle > 0, "{read:?}");
}
