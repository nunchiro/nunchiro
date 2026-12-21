//! Local 0600-safe persistence for adaptive pace history (`usage-history.json`).
//! Corrupt or oversized files fall back cleanly to an empty history without crashing.
use crate::staffing::facts::{InFlight, PoolFacts};
use crate::staffing::pace::{
    BurnOrigin, PaceForecast, PoolPaceHistory, forecast_pool, forecasts_for_pools,
};
use nunchiro_vocab::{Billing, Freshness, PoolId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE_NAME: &str = "usage-history.json";
pub const VERSION: u32 = 1;
const HISTORY_READ_MAX: u64 = 512 << 10;

static HISTORY_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageHistory {
    pub version: u32,
    #[serde(default)]
    pub pools: BTreeMap<String, PoolPaceHistory>,
}

impl Default for UsageHistory {
    fn default() -> Self {
        Self {
            version: VERSION,
            pools: BTreeMap::new(),
        }
    }
}

impl UsageHistory {
    fn sanitize(mut self) -> Self {
        self.version = VERSION;
        for pool in self.pools.values_mut() {
            pool.sanitize_in_place();
        }
        self
    }
}

pub fn path(home: &Path) -> PathBuf {
    home.join(FILE_NAME)
}

fn load_unlocked(home: &Path) -> UsageHistory {
    let Ok(file) = crate::store::open_regular(&path(home)) else {
        return UsageHistory::default();
    };
    let Ok(bytes) = crate::store::read_capped(file, HISTORY_READ_MAX) else {
        return UsageHistory::default();
    };
    let Ok(parsed) = serde_json::from_slice::<UsageHistory>(&bytes) else {
        return UsageHistory::default();
    };
    if parsed.version != VERSION {
        return UsageHistory::default();
    }
    parsed.sanitize()
}

fn save_unlocked(home: &Path, history: &UsageHistory) -> Result<(), String> {
    let clean = history.clone().sanitize();
    let bytes = serde_json::to_vec(&clean).map_err(|e| e.to_string())?;
    crate::store::write_capped(&path(home), &bytes, HISTORY_READ_MAX)
}

/// Load `usage-history.json` safely; missing, symlinked, corrupt, or oversized files return empty.
pub fn load(home: &Path) -> UsageHistory {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked(home)
}

/// Atomically write `usage-history.json` with mode 0600 and bounded size cap.
pub fn save(home: &Path, history: &UsageHistory) -> Result<(), String> {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_unlocked(home, history)
}

/// Load, record one bucket sample, and persist atomically when `pace_learn_enabled` is true.
#[allow(clippy::too_many_arguments)]
pub fn record_sample(
    home: &Path,
    pool: &str,
    week_start_secs: i64,
    bucket: usize,
    origin: BurnOrigin,
    delta_pts: f64,
    known_hours: f64,
    plan_tag: Option<&str>,
    pace_learn_enabled: bool,
) -> Result<UsageHistory, String> {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !pace_learn_enabled {
        return Ok(UsageHistory::default());
    }
    let mut history = load_unlocked(home);
    history
        .pools
        .entry(pool.to_string())
        .or_default()
        .record_sample(
            week_start_secs,
            bucket,
            origin,
            delta_pts,
            known_hours,
            plan_tag,
        );
    save_unlocked(home, &history)?;
    Ok(history)
}

/// Record one observed per-seat quota burn delta atomically when `pace_learn_enabled` is true.
pub fn record_seat_burn(
    home: &Path,
    pool: &str,
    burn_pts: f64,
    pace_learn_enabled: bool,
) -> Result<UsageHistory, String> {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !pace_learn_enabled {
        return Ok(UsageHistory::default());
    }
    let mut history = load_unlocked(home);
    history
        .pools
        .entry(pool.to_string())
        .or_default()
        .record_seat_burn(burn_pts);
    save_unlocked(home, &history)?;
    Ok(history)
}

/// Evaluate completed cycle error and persist fallback state when `pace_learn_enabled` is true.
pub fn evaluate_cycle_end(
    home: &Path,
    pool: &str,
    predicted_need: f64,
    actual_organic_burn: f64,
    pace_learn_enabled: bool,
) -> Result<UsageHistory, String> {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !pace_learn_enabled {
        return Ok(UsageHistory::default());
    }
    let mut history = load_unlocked(home);
    history
        .pools
        .entry(pool.to_string())
        .or_default()
        .evaluate_cycle_end(predicted_need, actual_organic_burn);
    save_unlocked(home, &history)?;
    Ok(history)
}

/// Load history once, record any fresh verified `Billing::Plan` weekly quota snapshots when
/// `pace_learn_enabled` is true, and persist atomically if state changed.
pub fn observe_pools(
    home: &Path,
    pools: &[PoolFacts],
    in_flight: &InFlight,
    now_secs: i64,
    local_offset_secs: i64,
    pace_learn_enabled: bool,
) -> UsageHistory {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut history = load_unlocked(home);
    if !pace_learn_enabled {
        return history;
    }
    let mut dirty = false;
    for pool in pools {
        if pool.billing != Billing::Plan {
            continue;
        }
        let Some(weekly) = pool.windows.iter().find(|w| w.key == "weekly") else {
            continue;
        };
        if weekly.freshness != Freshness::Fresh {
            continue;
        }
        let (Some(left_pct), Some(resets_at), Some(seen_at)) =
            (weekly.left_pct, weekly.resets_at, weekly.seen_at)
        else {
            continue;
        };
        let seats = in_flight.count(&pool.id, pool.fingerprint.as_deref());
        let entry = history.pools.entry(pool.id.0.clone()).or_default();
        let boost = forecast_pool(entry, pool, now_secs, local_offset_secs, true, false)
            .is_some_and(|f| f.expiring_push);
        if entry.observe_weekly_snapshot(
            seen_at,
            resets_at,
            f64::from(left_pct),
            local_offset_secs,
            seats,
            boost,
        ) {
            dirty = true;
        }
    }
    if dirty {
        let _ = save_unlocked(home, &history);
    }
    history
}

/// Load pace history once (optionally recording fresh verified `Billing::Plan` snapshots)
/// and compute forecasts for `pools` in a single pass.
pub fn load_forecasts(
    home: &Path,
    pools: &[PoolFacts],
    in_flight: &InFlight,
    now_ms: u64,
    pace_learn_enabled: bool,
    is_supervisor: bool,
    record: bool,
) -> (UsageHistory, Vec<(PoolId, PaceForecast)>) {
    let now_secs = (now_ms / 1000) as i64;
    let offset = crate::usage::local_offset(now_secs);
    let history = if record {
        observe_pools(home, pools, in_flight, now_secs, offset, pace_learn_enabled)
    } else {
        load(home)
    };
    let list = forecasts_for_pools(
        &history.pools,
        pools,
        now_secs,
        offset,
        pace_learn_enabled,
        is_supervisor,
    );
    (history, list)
}

/// Remove `usage-history.json` (idempotent when already absent).
pub fn forget(home: &Path) -> Result<(), String> {
    let _guard = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match fs::remove_file(path(home)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
