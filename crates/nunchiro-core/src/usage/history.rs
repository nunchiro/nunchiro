//! Local 0600-safe persistence for adaptive pace history (`usage-history.json`).
//! Corrupt or oversized files fall back cleanly to an empty history without crashing.
use crate::staffing::pace::{BurnOrigin, PoolPaceHistory};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "usage-history.json";
pub const VERSION: u32 = 1;
const HISTORY_READ_MAX: u64 = 512 << 10;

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

/// Load `usage-history.json` safely; missing, symlinked, corrupt, or oversized files return empty.
pub fn load(home: &Path) -> UsageHistory {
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

/// Atomically write `usage-history.json` with mode 0600 and bounded size cap.
pub fn save(home: &Path, history: &UsageHistory) -> Result<(), String> {
    let clean = history.clone().sanitize();
    let bytes = serde_json::to_vec(&clean).map_err(|e| e.to_string())?;
    crate::store::write_capped(&path(home), &bytes, HISTORY_READ_MAX)
}

/// Load, record one bucket sample, and persist atomically.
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
) -> Result<UsageHistory, String> {
    let mut history = load(home);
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
    save(home, &history)?;
    Ok(history)
}

/// Remove `usage-history.json` (idempotent when already absent).
pub fn forget(home: &Path) -> Result<(), String> {
    match fs::remove_file(path(home)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
