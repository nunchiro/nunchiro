//! Explicit daylight-saving time (DST) resolution for local wall-clock schedules.
//!
//! Each local civil day maps a `HH:MM` wall time to one canonical UTC instant:
//! - Normal day: the unique UTC instant where `t + offset(t) == wall_secs`.
//! - Spring-forward gap (skipped wall time): fires once at the first valid UTC instant
//!   immediately after the forward clock jump (`DstKind::SpringForwardShifted`).
//! - Fall-back overlap (repeated wall hour): fires once at the first occurrence
//!   (`DstKind::FallBackFirst`), and never double-fires on the second occurrence.

const DAY_SECS: i64 = 86_400;

/// How a local wall-clock time resolved against the timezone offset function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DstKind {
    /// Unambiguous local wall-clock time.
    Exact,
    /// Wall-clock time fell inside a spring-forward gap and shifted to the first valid instant after it.
    SpringForwardShifted,
    /// Wall-clock time fell inside a fall-back overlap and resolved to the first occurrence only.
    FallBackFirst,
}

/// Resolved UTC instant (milliseconds since Unix epoch) and DST classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallResolution {
    pub utc_ms: u64,
    pub kind: DstKind,
}

/// Resolves `(day_index, minute)` (days since 1970-01-01, minute of day `0..1440`) to one
/// canonical UTC second and its DST classification under `offset` (`unix_secs -> offset_secs`).
pub fn resolve_local_wall_secs(
    day_index: i64,
    minute: u64,
    offset: &dyn Fn(i64) -> i64,
) -> (i64, DstKind) {
    let wall_secs = day_index * DAY_SECS + (minute as i64) * 60;
    let probe = [
        wall_secs - DAY_SECS,
        wall_secs - DAY_SECS / 2,
        wall_secs,
        wall_secs + DAY_SECS / 2,
        wall_secs + DAY_SECS,
    ];
    let mut offsets: Vec<i64> = probe.into_iter().map(offset).collect();
    offsets.sort_unstable();
    offsets.dedup();

    let mut matches: Vec<i64> = offsets
        .iter()
        .filter_map(|&off| {
            let cand = wall_secs - off;
            (offset(cand) == off).then_some(cand)
        })
        .collect();
    matches.sort_unstable();
    matches.dedup();

    match matches.as_slice() {
        [exact] => (*exact, DstKind::Exact),
        [first, ..] => (*first, DstKind::FallBackFirst),
        [] => {
            let shifted = find_spring_forward_instant(wall_secs, &offsets, offset);
            (shifted, DstKind::SpringForwardShifted)
        }
    }
}

/// Binary-searches the smallest UTC second `t` where `t + offset(t) >= wall_secs`.
fn find_spring_forward_instant(
    wall_secs: i64,
    offsets: &[i64],
    offset: &dyn Fn(i64) -> i64,
) -> i64 {
    let min_off = offsets.first().copied().unwrap_or(0);
    let max_off = offsets.last().copied().unwrap_or(0);
    let mut lo = wall_secs - max_off;
    let mut hi = wall_secs - min_off;
    for _ in 0..24 {
        if lo + offset(lo) < wall_secs {
            break;
        }
        lo -= 3_600;
    }
    for _ in 0..24 {
        if hi + offset(hi) >= wall_secs {
            break;
        }
        hi += 3_600;
    }
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if mid + offset(mid) >= wall_secs {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// Resolves a dated civil wall time `(day_index, minute)` to Unix milliseconds using explicit DST rules.
pub(crate) fn dated_wall_ms(day_index: i64, minute: u64, offset: &dyn Fn(i64) -> i64) -> i64 {
    resolve_local_wall_secs(day_index, minute, offset).0 * 1000
}

/// Day of week (`0` Sunday .. `6` Saturday) for a civil day index (`1970-01-01` was Thursday = `4`).
fn weekday_of_day(day_index: i64) -> u8 {
    (day_index + 4).rem_euclid(7) as u8
}

/// Next fire instant strictly after `now_ms` for local wall time `at` (`HH:MM`) on `days`
/// (empty = every day), applying explicit spring-forward and fall-back DST rules.
pub fn next_fire_dst(
    at: &str,
    days: &[u8],
    now_ms: u64,
    offset: &dyn Fn(i64) -> i64,
) -> Result<WallResolution, String> {
    let minute = super::minute_of_day(at)?;
    let now_secs = (now_ms / 1000) as i64;
    let local_now = now_secs + offset(now_secs);
    let start_day = local_now.div_euclid(DAY_SECS) - 1;
    let now_i128 = now_ms as i128;

    // At most 10 civil days covers a 1-day lookback, a full 7-day week, and any extreme offset shift.
    for delta in 0..=10 {
        let day = start_day + delta;
        if !days.is_empty() && !days.contains(&weekday_of_day(day)) {
            continue;
        }
        let (utc_secs, kind) = resolve_local_wall_secs(day, minute, offset);
        let utc_ms = (utc_secs as i128) * 1000;
        if utc_ms > now_i128 {
            return Ok(WallResolution {
                utc_ms: utc_ms as u64,
                kind,
            });
        }
    }
    Err(format!("could not resolve next fire time for {at:?}"))
}
