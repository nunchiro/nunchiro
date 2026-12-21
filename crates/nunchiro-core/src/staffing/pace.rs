//! Adaptive 28-bucket usage-pattern pace learner. Pure, deterministic, zero I/O, zero wall clock.
//! Learns organic demand curves per pool while keeping all safety floors and billing invariants static.
use super::facts::PoolFacts;
use nunchiro_vocab::{Billing, Freshness, PoolId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BUCKETS_PER_DAY: usize = 4;
pub const DAYS_PER_WEEK: usize = 7;
pub const BUCKETS_PER_WEEK: usize = DAYS_PER_WEEK * BUCKETS_PER_DAY;
pub const MAX_WEEKS: usize = 8;
pub const MIN_VALID_COVERAGE: f64 = 0.80;
pub const MIN_LEARN_WEEKS: usize = 3;
pub const DIRICHLET_PRIOR: f64 = 4.0;
pub const WEEKLY_RESERVE_FLOOR: f64 = 10.0;
pub const SUPERVISOR_RESERVE_FLOOR: f64 = 3.0;
pub const MIN_REM_5H: f64 = 20.0;
pub const ASYMMETRIC_LOWER_CAP: f64 = 25.0;
pub const SELF_CORRECT_THRESHOLD: f64 = 15.0;
pub const EXPIRING_SURPLUS_MIN: f64 = 10.0;
pub const EXPIRING_HOURS_DEFAULT: f64 = 72.0;
pub const EXPIRING_HOURS_ADAPTIVE_MAX: f64 = 120.0;
pub const EXPIRING_ACTIVE_HOURS_MAX: f64 = 24.0;
pub const DEFAULT_SPREAD_THRESHOLD: u8 = 15;
pub const MIN_SPREAD_THRESHOLD: u8 = 10;
pub const MAX_SPREAD_THRESHOLD: u8 = 25;
pub const MIN_SEAT_SAMPLES: usize = 20;
const MAX_SEAT_SAMPLES: usize = 200;
const ACTIVE_BUCKET_MIN_PTS: f64 = 0.25;
const WEEK_HOURS: f64 = 168.0;
const BUCKET_HOURS: f64 = 6.0;

fn sanitize(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Origin of a recorded burn delta, isolating surplus boosts from organic demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BurnOrigin {
    Organic,
    SurplusBoost,
}

/// Accumulated burn within one 6-hour local bucket.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct BucketBurn {
    pub total_pts: f64,
    pub boost_pts: f64,
}

impl BucketBurn {
    /// Organic burn after subtracting recorded surplus-boost deltas.
    pub fn organic_pts(&self) -> f64 {
        (sanitize(self.total_pts) - sanitize(self.boost_pts)).max(0.0)
    }

    /// Record a tagged burn delta from Nunchiro (`Organic` or `SurplusBoost`).
    pub fn record(&mut self, origin: BurnOrigin, delta_pts: f64) {
        let d = sanitize(delta_pts);
        self.total_pts = sanitize(self.total_pts) + d;
        if origin == BurnOrigin::SurplusBoost {
            self.boost_pts = sanitize(self.boost_pts) + d;
        }
    }

    /// Record an observed total quota delta (external standalone CLI usage counts as organic).
    pub fn record_observed_total(&mut self, delta_pts: f64) {
        self.total_pts = sanitize(self.total_pts) + sanitize(delta_pts);
    }

    /// Attribute a portion of already-observed burn to a surplus boost so organic demand stays clean.
    pub fn record_boost_attribution(&mut self, boost_pts: f64) {
        self.boost_pts = sanitize(self.boost_pts) + sanitize(boost_pts);
    }

    pub(crate) fn sanitize_in_place(&mut self) {
        self.total_pts = sanitize(self.total_pts);
        self.boost_pts = sanitize(self.boost_pts);
    }
}

/// One weekly cycle of 28 six-hour local buckets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeekRecord {
    pub week_start_secs: i64,
    pub known_hours: f64,
    pub buckets: Vec<BucketBurn>,
}

impl WeekRecord {
    pub fn new(week_start_secs: i64) -> Self {
        Self {
            week_start_secs,
            known_hours: 0.0,
            buckets: vec![BucketBurn::default(); BUCKETS_PER_WEEK],
        }
    }

    /// Valid only when at least 80% of the week's hours were observed.
    pub fn is_valid(&self) -> bool {
        self.buckets.len() == BUCKETS_PER_WEEK
            && self.known_hours.is_finite()
            && self.known_hours >= WEEK_HOURS * MIN_VALID_COVERAGE
    }

    /// Historical organic burn remaining from `current_bucket` over `hours_left` until reset.
    pub fn remaining_organic(&self, current_bucket: usize, hours_left: f64) -> f64 {
        if self.buckets.len() != BUCKETS_PER_WEEK {
            return 0.0;
        }
        remaining_bucket_weights(current_bucket, hours_left)
            .into_iter()
            .map(|(idx, frac)| frac * self.buckets[idx].organic_pts())
            .sum()
    }

    pub(crate) fn sanitize_in_place(&mut self) {
        self.known_hours = sanitize(self.known_hours).min(WEEK_HOURS);
        self.buckets.resize(BUCKETS_PER_WEEK, BucketBurn::default());
        for b in &mut self.buckets {
            b.sanitize_in_place();
        }
    }
}

/// Persistent per-pool pace learning state (pure data; stored by `usage::history`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PoolPaceHistory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_tag: Option<String>,
    #[serde(default)]
    pub weeks: Vec<WeekRecord>,
    #[serde(default)]
    pub seat_burns: Vec<f64>,
    #[serde(default)]
    pub fallback_next_cycle: bool,
}

impl PoolPaceHistory {
    pub fn push_week(&mut self, mut week: WeekRecord) {
        week.sanitize_in_place();
        if let Some(existing) = self
            .weeks
            .iter_mut()
            .find(|w| w.week_start_secs == week.week_start_secs)
        {
            *existing = week;
        } else {
            self.weeks.push(week);
        }
        self.trim_weeks();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_sample(
        &mut self,
        week_start_secs: i64,
        bucket: usize,
        origin: BurnOrigin,
        delta_pts: f64,
        known_hours: f64,
        plan_tag: Option<&str>,
    ) {
        self.check_plan_tag(plan_tag);
        let idx = bucket % BUCKETS_PER_WEEK;
        let known = sanitize(known_hours).min(WEEK_HOURS);
        if let Some(w) = self
            .weeks
            .iter_mut()
            .find(|w| w.week_start_secs == week_start_secs)
        {
            w.sanitize_in_place();
            w.buckets[idx].record(origin, delta_pts);
            w.known_hours = w.known_hours.max(known);
        } else {
            let mut w = WeekRecord::new(week_start_secs);
            w.buckets[idx].record(origin, delta_pts);
            w.known_hours = known;
            self.weeks.push(w);
        }
        self.trim_weeks();
    }

    pub fn record_seat_burn(&mut self, burn_pts: f64) {
        if !burn_pts.is_finite() || burn_pts < 0.0 {
            return;
        }
        self.seat_burns.push(burn_pts);
        if self.seat_burns.len() > MAX_SEAT_SAMPLES {
            let drop = self.seat_burns.len() - MAX_SEAT_SAMPLES;
            self.seat_burns.drain(0..drop);
        }
    }

    /// Plan tier or quota change resets learned history cleanly.
    pub fn reset_for_plan_change(&mut self, new_plan_tag: Option<String>) {
        self.weeks.clear();
        self.seat_burns.clear();
        self.fallback_next_cycle = false;
        self.plan_tag = new_plan_tag;
    }

    pub fn check_plan_tag(&mut self, plan_tag: Option<&str>) {
        let Some(tag) = plan_tag.filter(|t| !t.trim().is_empty()) else {
            return;
        };
        if self.plan_tag.as_deref().is_some_and(|old| old != tag) {
            self.reset_for_plan_change(Some(tag.to_string()));
        } else if self.plan_tag.is_none() {
            self.plan_tag = Some(tag.to_string());
        }
    }

    /// Post-cycle self-correction: if organic burn exceeded predicted need by > 15 pts,
    /// force pure linear baseline (`w = 0.0`) on the next cycle.
    pub fn evaluate_cycle_end(&mut self, predicted_need: f64, actual_organic_burn: f64) {
        self.fallback_next_cycle =
            (sanitize(actual_organic_burn) - sanitize(predicted_need)) > SELF_CORRECT_THRESHOLD;
    }

    pub fn valid_weeks(&self) -> Vec<&WeekRecord> {
        let mut valid: Vec<&WeekRecord> = self.weeks.iter().filter(|w| w.is_valid()).collect();
        valid.sort_by_key(|w| w.week_start_secs);
        if valid.len() > MAX_WEEKS {
            valid.drain(0..(valid.len() - MAX_WEEKS));
        }
        valid
    }

    /// Noise-adapted spread threshold: `clamp(round(2 * median_seat_burn), 10, 25)` after >= 20 seats.
    pub fn spread_threshold(&self) -> u8 {
        let mut samples: Vec<f64> = self
            .seat_burns
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .collect();
        if samples.len() < MIN_SEAT_SAMPLES {
            return DEFAULT_SPREAD_THRESHOLD;
        }
        samples.sort_by(f64::total_cmp);
        let mid = samples.len() / 2;
        let median = if samples.len().is_multiple_of(2) {
            0.5 * (samples[mid - 1] + samples[mid])
        } else {
            samples[mid]
        };
        let raw = (2.0 * median).round() as i32;
        raw.clamp(
            i32::from(MIN_SPREAD_THRESHOLD),
            i32::from(MAX_SPREAD_THRESHOLD),
        ) as u8
    }

    pub fn return_threshold(&self) -> u8 {
        self.spread_threshold() / 2
    }

    pub(crate) fn sanitize_in_place(&mut self) {
        for w in &mut self.weeks {
            w.sanitize_in_place();
        }
        self.seat_burns.retain(|v| v.is_finite() && *v >= 0.0);
        if self.seat_burns.len() > MAX_SEAT_SAMPLES {
            let drop = self.seat_burns.len() - MAX_SEAT_SAMPLES;
            self.seat_burns.drain(0..drop);
        }
        self.trim_weeks();
    }

    fn trim_weeks(&mut self) {
        self.weeks.sort_by_key(|w| w.week_start_secs);
        let mut valid = Vec::new();
        let mut latest_partial: Option<WeekRecord> = None;
        for w in std::mem::take(&mut self.weeks) {
            if w.is_valid() {
                valid.push(w);
            } else {
                latest_partial = Some(w);
            }
        }
        if valid.len() > MAX_WEEKS {
            valid.drain(0..(valid.len() - MAX_WEEKS));
        }
        if let Some(partial) = latest_partial {
            valid.push(partial);
            valid.sort_by_key(|w| w.week_start_secs);
        }
        self.weeks = valid;
    }
}

/// Inputs for one deterministic pace forecast (zero wall clock).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaceInput {
    pub current_bucket: usize,
    pub hours_left: f64,
    pub rem_7d: f64,
    pub rem_5h: f64,
    pub billing: Billing,
    pub is_supervisor: bool,
    pub learning_enabled: bool,
}

/// Deterministic pace forecast for one pool.
#[derive(Debug, Clone, PartialEq)]
pub struct PaceForecast {
    pub valid_weeks: usize,
    pub weight: f64,
    pub even: f64,
    pub replay_p80: f64,
    pub live_run_rate: f64,
    pub need: f64,
    pub surplus: f64,
    pub active_hours_left: f64,
    pub reserve_floor: f64,
    pub reserve_only: bool,
    pub window_open: bool,
    pub expiring_push: bool,
    pub spread_threshold: u8,
    pub return_threshold: u8,
    pub verified_plan: bool,
    pub fallback_active: bool,
}

impl PaceForecast {
    /// One calm human-readable summary line for `Simulate` and `lead explain`.
    pub fn summary_line(&self, learning_enabled: bool) -> String {
        let keep = self.need.round().clamp(0.0, 100.0) as u8;
        if !learning_enabled {
            return format!("Pattern learning off · even baseline keeping {keep}%.");
        }
        if self.fallback_active {
            return format!("Baseline pace fallback this cycle · keeping {keep}%.");
        }
        if self.valid_weeks < MIN_LEARN_WEEKS {
            return format!(
                "Baseline pace ({}/{} weeks observed) · keeping {keep}%.",
                self.valid_weeks, MIN_LEARN_WEEKS
            );
        }
        format!(
            "Learned from {} weeks · keeping {keep}% for your pattern.",
            self.valid_weeks
        )
    }
}

/// Local bucket index `0..28` from weekday (`0=Mon..6=Sun`) and local hour (`0..23`).
pub fn bucket_index(weekday: u8, hour: u8) -> usize {
    (usize::from(weekday) % DAYS_PER_WEEK) * BUCKETS_PER_DAY + (usize::from(hour) % 24) / 6
}

/// Local bucket index `0..28` from local epoch seconds (1970-01-01 was Thursday = 3).
pub fn bucket_from_local_secs(local_secs: i64) -> usize {
    let day = local_secs.div_euclid(86_400);
    let weekday = (day + 3).rem_euclid(7) as usize;
    let hour = (local_secs.rem_euclid(86_400) / 3600) as usize;
    weekday * BUCKETS_PER_DAY + (hour / 6)
}

fn remaining_bucket_weights(current_bucket: usize, hours_left: f64) -> Vec<(usize, f64)> {
    let mut rem = sanitize(hours_left).min(WEEK_HOURS);
    let mut out = Vec::new();
    let mut offset = 0usize;
    while rem > 1e-9 && offset < BUCKETS_PER_WEEK {
        let step = rem.min(BUCKET_HOURS);
        out.push((
            (current_bucket + offset) % BUCKETS_PER_WEEK,
            step / BUCKET_HOURS,
        ));
        rem -= step;
        offset += 1;
    }
    out
}

fn percentile_80(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    if values.len() == 1 {
        return values[0];
    }
    let pos = 0.80 * (values.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    values[lo] + (pos - lo as f64) * (values[hi] - values[lo])
}

fn mean_organic_buckets(valid: &[&WeekRecord]) -> [f64; BUCKETS_PER_WEEK] {
    let mut means = [0.0; BUCKETS_PER_WEEK];
    if valid.is_empty() {
        return means;
    }
    let denom = valid.len() as f64;
    for w in valid {
        for (slot, b) in means.iter_mut().zip(w.buckets.iter()) {
            *slot += b.organic_pts();
        }
    }
    for slot in &mut means {
        *slot /= denom;
    }
    means
}

/// Pure deterministic pace forecast from historical weeks and current pool quota state.
pub fn forecast(history: &PoolPaceHistory, input: PaceInput) -> PaceForecast {
    let valid = history.valid_weeks();
    let n = valid.len().min(MAX_WEEKS);
    let hours_left = sanitize(input.hours_left).min(WEEK_HOURS);
    let rem_7d = sanitize(input.rem_7d).min(100.0);
    let rem_5h = sanitize(input.rem_5h).min(100.0);
    let even = (hours_left / WEEK_HOURS) * 100.0;

    let fallback_active = history.fallback_next_cycle;
    let use_learned = input.learning_enabled && !fallback_active && n >= MIN_LEARN_WEEKS;
    let weight = if use_learned {
        (n as f64) / (n as f64 + DIRICHLET_PRIOR)
    } else {
        0.0
    };

    let replay_p80 = if n == 0 {
        even
    } else {
        percentile_80(
            valid
                .iter()
                .map(|w| w.remaining_organic(input.current_bucket, hours_left))
                .collect(),
        )
    };

    let means = mean_organic_buckets(&valid);
    let rem_weights = remaining_bucket_weights(input.current_bucket, hours_left);
    let total_mean: f64 = means.iter().sum();
    let rem_mean: f64 = rem_weights.iter().map(|(i, f)| f * means[*i]).sum();
    let rem_demand_share = if total_mean > 0.0 {
        (rem_mean / total_mean).clamp(0.0, 1.0)
    } else {
        hours_left / WEEK_HOURS
    };
    let active_hours_left = if n == 0 {
        hours_left
    } else {
        rem_weights
            .iter()
            .filter(|(i, _)| means[*i] >= ACTIVE_BUCKET_MIN_PTS)
            .map(|(_, f)| f * BUCKET_HOURS)
            .sum()
    };

    let used_7d = (100.0 - rem_7d).clamp(0.0, 100.0);
    let live_run_rate = rem_demand_share * (used_7d / (1.0 - rem_demand_share).max(0.15));
    let blended = (1.0 - weight) * even + weight * replay_p80.max(live_run_rate);
    let need = blended.max(even - ASYMMETRIC_LOWER_CAP).max(0.0);
    let surplus = rem_7d - need;

    let reserve_floor = if input.is_supervisor {
        SUPERVISOR_RESERVE_FLOOR
    } else {
        WEEKLY_RESERVE_FLOOR
    };
    let reserve_only = rem_7d <= reserve_floor;
    let verified_plan = input.billing == Billing::Plan;
    let window_open = hours_left <= EXPIRING_HOURS_DEFAULT
        || (n >= MIN_LEARN_WEEKS
            && active_hours_left <= EXPIRING_ACTIVE_HOURS_MAX
            && hours_left <= EXPIRING_HOURS_ADAPTIVE_MAX);
    let expiring_push = verified_plan
        && window_open
        && surplus >= EXPIRING_SURPLUS_MIN
        && rem_5h >= MIN_REM_5H
        && rem_7d > reserve_floor;

    let spread_threshold = history.spread_threshold();
    PaceForecast {
        valid_weeks: n,
        weight,
        even,
        replay_p80,
        live_run_rate,
        need,
        surplus,
        active_hours_left,
        reserve_floor,
        reserve_only,
        window_open,
        expiring_push,
        spread_threshold,
        return_threshold: spread_threshold / 2,
        verified_plan,
        fallback_active,
    }
}

/// Whether new seats should shift from `from` to `to` (verified `Billing::Plan` only).
pub fn should_shift_pool(from: &PaceForecast, to: &PaceForecast, spread_threshold: u8) -> bool {
    to.verified_plan
        && !to.reserve_only
        && (from.reserve_only
            || (to.expiring_push && !from.expiring_push)
            || (to.surplus - from.surplus) >= f64::from(spread_threshold))
}

/// Hysteresis check: whether new seats may return from `current` back to `primary`.
pub fn should_return_to_primary(
    primary: &PaceForecast,
    current: &PaceForecast,
    return_threshold: u8,
) -> bool {
    primary.verified_plan
        && !primary.reserve_only
        && !(current.expiring_push && !primary.expiring_push)
        && (current.surplus - primary.surplus) <= f64::from(return_threshold)
}

/// Compact UI/CLI pace status derived from forecasts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaceSummary {
    pub enabled: bool,
    pub weeks: usize,
    pub reserved_pct: u8,
    pub fallback: bool,
    pub line: String,
}

/// Build pure pace forecasts for verified `Billing::Plan` pools with observed weekly windows.
pub fn forecasts_for_pools(
    histories: &BTreeMap<String, PoolPaceHistory>,
    pools: &[PoolFacts],
    now_secs: i64,
    local_offset_secs: i64,
    learning_enabled: bool,
) -> Vec<(PoolId, PaceForecast)> {
    let bucket = bucket_from_local_secs(now_secs.saturating_add(local_offset_secs));
    let mut out = Vec::new();
    for pool in pools {
        if pool.billing != Billing::Plan {
            continue;
        }
        let weekly = pool.windows.iter().find(|w| w.key == "weekly");
        let Some(w) = weekly.filter(|w| w.freshness != Freshness::Unknown && w.left_pct.is_some())
        else {
            continue;
        };
        let rem_7d = f64::from(w.left_pct.unwrap_or(0));
        let hours_left = w.resets_at.map_or(WEEK_HOURS / 2.0, |at| {
            ((at - now_secs).max(0) as f64 / 3600.0).min(WEEK_HOURS)
        });
        let rem_5h = pool
            .windows
            .iter()
            .find(|s| s.key == "session")
            .and_then(|s| {
                (s.freshness != Freshness::Unknown)
                    .then_some(s.left_pct)
                    .flatten()
            })
            .map_or(100.0, f64::from);
        let empty = PoolPaceHistory::default();
        let hist = histories.get(pool.id.as_str()).unwrap_or(&empty);
        let f = forecast(
            hist,
            PaceInput {
                current_bucket: bucket,
                hours_left,
                rem_7d,
                rem_5h,
                billing: pool.billing,
                is_supervisor: false,
                learning_enabled,
            },
        );
        out.push((pool.id.clone(), f));
    }
    out
}

/// One calm summary for `Simulate` and `lead explain` (picks winning pool, else first forecast, else baseline).
pub fn summarize_pace(
    histories: &BTreeMap<String, PoolPaceHistory>,
    forecasts: &[(PoolId, PaceForecast)],
    winner: Option<&PoolId>,
    learning_enabled: bool,
) -> PaceSummary {
    if let Some((_, f)) = winner
        .and_then(|id| forecasts.iter().find(|(p, _)| p == id))
        .or_else(|| forecasts.first())
    {
        return PaceSummary {
            enabled: learning_enabled,
            weeks: f.valid_weeks,
            reserved_pct: f.need.round().clamp(0.0, 100.0) as u8,
            fallback: f.fallback_active,
            line: f.summary_line(learning_enabled),
        };
    }
    let weeks = histories
        .values()
        .map(|h| h.valid_weeks().len())
        .max()
        .unwrap_or(0);
    let fallback = histories.values().any(|h| h.fallback_next_cycle);
    let baseline = PaceForecast {
        valid_weeks: weeks,
        weight: 0.0,
        even: 50.0,
        replay_p80: 50.0,
        live_run_rate: 0.0,
        need: WEEKLY_RESERVE_FLOOR,
        surplus: 0.0,
        active_hours_left: 0.0,
        reserve_floor: WEEKLY_RESERVE_FLOOR,
        reserve_only: false,
        window_open: false,
        expiring_push: false,
        spread_threshold: DEFAULT_SPREAD_THRESHOLD,
        return_threshold: DEFAULT_SPREAD_THRESHOLD / 2,
        verified_plan: false,
        fallback_active: fallback,
    };
    PaceSummary {
        enabled: learning_enabled,
        weeks,
        reserved_pct: WEEKLY_RESERVE_FLOOR as u8,
        fallback,
        line: baseline.summary_line(learning_enabled),
    }
}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
