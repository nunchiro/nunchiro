//! Official `agy --print /usage --output-format json` 5h/weekly quota probe (0 OAuth reads, 0 direct vendor HTTP calls,
//! ADR #0001 safe). Cached in memory + `<home>/antigravity-limits.json` (0600, TTL 120s; Refresh bypasses cache).
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};

const AGY_LIMITS_FILE: &str = "antigravity-limits.json";
const CACHE_TTL: i64 = 120;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const CACHE_READ_MAX: u64 = 64 << 10;
const MAX_GROUPS: usize = 16;
const MAX_BUCKETS: usize = 16;
const MAX_GROUP_NAME: usize = 128;
const MAX_BUCKET_ID: usize = 64;
const MAX_CACHED_HOMES: usize = 64;
const SAFE_ENV: &[&str] = &["HOME", "PATH", "TMPDIR", "USER", "LANG"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AgyBucket {
    pub id: String,
    /// `"5h"` or `"weekly"`.
    pub window: String,
    /// Remaining share `0..=100` (from `remaining_fraction * 100`, clamped and rounded).
    pub left_pct: u8,
    /// Reset time as Unix epoch seconds, when reported and valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AgyGroup {
    pub name: String,
    pub buckets: Vec<AgyBucket>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AgyLimits {
    /// Unix epoch seconds when this snapshot was collected.
    pub updated_at: i64,
    pub groups: Vec<AgyGroup>,
}

struct Cached {
    fetched_at: i64,
    limits: Option<AgyLimits>,
}

static CACHE: Mutex<BTreeMap<PathBuf, Cached>> = Mutex::new(BTreeMap::new());
static WRITE_LOCK: Mutex<()> = Mutex::new(());

fn parse_bucket(v: &Value) -> Option<AgyBucket> {
    let id = v["id"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= MAX_BUCKET_ID)?;
    let window = v["window"]
        .as_str()
        .filter(|w| matches!(*w, "5h" | "weekly"))?;
    let disabled = v["disabled"].as_bool().unwrap_or(false);
    let left_pct = match v["remaining_fraction"].as_f64().filter(|f| f.is_finite()) {
        Some(f) => (f.clamp(0.0, 1.0) * 100.0).round() as u8,
        None if disabled => 100,
        None => return None,
    };
    let resets_at = v["reset_time"].as_str().and_then(super::epoch);
    Some(AgyBucket {
        id: id.to_string(),
        window: window.to_string(),
        left_pct,
        resets_at,
        disabled,
    })
}

/// Parses stdout of `agy --print /usage --output-format json`.
pub fn parse_output(stdout: &[u8], now: i64) -> Option<AgyLimits> {
    let v: Value = serde_json::from_slice(stdout).ok()?;
    if v["status"].as_str() != Some("SUCCESS") || v["command"]["name"].as_str() != Some("usage") {
        return None;
    }
    let raw_groups = v["command"]["data"]["groups"].as_array()?;
    let mut groups = Vec::new();
    for g in raw_groups.iter().take(MAX_GROUPS) {
        let Some(name) = g["name"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= MAX_GROUP_NAME)
        else {
            continue;
        };
        let buckets: Vec<AgyBucket> = g["buckets"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MAX_BUCKETS)
            .filter_map(parse_bucket)
            .collect();
        if !buckets.is_empty() {
            groups.push(AgyGroup {
                name: name.to_string(),
                buckets,
            });
        }
    }
    (!groups.is_empty()).then_some(AgyLimits {
        updated_at: now,
        groups,
    })
}

fn load_disk(home: &Path) -> Option<AgyLimits> {
    crate::store::open_regular(&home.join(AGY_LIMITS_FILE))
        .and_then(|f| crate::store::read_capped(f, CACHE_READ_MAX))
        .ok()
        .and_then(|b| serde_json::from_slice::<AgyLimits>(&b).ok())
        .filter(|l| !l.groups.is_empty())
}

fn save_disk(home: &Path, limits: &AgyLimits) {
    let Ok(_guard) = WRITE_LOCK.lock() else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(limits) else {
        return;
    };
    let path = home.join(AGY_LIMITS_FILE);
    if crate::store::atomic_write(&path, &bytes).is_ok() {
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
}

fn run_probe(binary: &Path, now: i64) -> Option<AgyLimits> {
    let mut cmd = crate::process::command(binary);
    cmd.env_clear();
    for name in SAFE_ENV {
        if let Some(val) = std::env::var_os(name) {
            cmd.env(name, val);
        }
    }
    cmd.env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .args(["--print", "/usage", "--output-format", "json"])
        .stdin(Stdio::null());
    let out = crate::process::output(cmd, PROBE_TIMEOUT).ok()?;
    if !out.status.success() {
        return None;
    }
    parse_output(&out.stdout, now)
}

/// Reads Antigravity limits using `bin` (when present), honoring the 120s memory+disk TTL unless `refresh` is true.
pub fn read_with_bin(
    bin: Option<&Path>,
    home: &Path,
    now: i64,
    refresh: bool,
) -> Option<AgyLimits> {
    if !refresh {
        if let Ok(cache) = CACHE.lock()
            && let Some(c) = cache.get(home)
            && now >= c.fetched_at
            && now - c.fetched_at < CACHE_TTL
        {
            return c.limits.clone();
        }
        if let Some(disk) = load_disk(home)
            && now >= disk.updated_at
            && now - disk.updated_at < CACHE_TTL
        {
            store_cache(home, now, Some(disk.clone()));
            return Some(disk);
        }
    }
    let probed = bin.and_then(|b| run_probe(b, now));
    if let Some(ref limits) = probed {
        save_disk(home, limits);
    }
    store_cache(home, now, probed.clone());
    probed
}

fn store_cache(home: &Path, fetched_at: i64, limits: Option<AgyLimits>) {
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() >= MAX_CACHED_HOMES && !cache.contains_key(home) {
            cache.clear();
        }
        cache.insert(home.to_path_buf(), Cached { fetched_at, limits });
    }
}

fn default_bin() -> Option<PathBuf> {
    if cfg!(test) || std::env::var_os("NUNCHIRO_AGY_LIMITS").is_some_and(|v| v == "off") {
        return None;
    }
    crate::firstrun::on_path("agy")
}

/// Reads Antigravity limits for `home`, resolving `agy` from the core's PATH (never invoked in Rust unit tests).
pub(crate) fn read(home: &Path, now: i64, refresh: bool) -> Option<AgyLimits> {
    let bin = default_bin();
    read_with_bin(bin.as_deref(), home, now, refresh)
}
