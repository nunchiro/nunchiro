//! Official `agy --print /usage --output-format json` 5h/weekly quota probe (0 OAuth reads, 0 direct vendor HTTP calls,
//! ADR #0001 safe). Cached in memory + `<home>/antigravity-limits.json` (0600, TTL 120s; Refresh bypasses cache with
//! a 5s refresh cooldown and single-flight deduplication across concurrent callers).
//!
//! Empirical verification (macOS, local `agy` CLI): `agy --print /usage --output-format json` completes in `<1s`
//! (`duration_seconds: 0`, `num_turns: 0`, `usage.total_tokens: 0`, `status: "SUCCESS"`, `command.name: "usage"`),
//! executes no model turn, and reports group quota buckets without account/email metadata. Managed runtime
//! `GEMINI_HOME` OAuth files are never read; limits reflect the user's local `agy` CLI sign-in on `PATH`.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Condvar, LazyLock, Mutex},
    time::Duration,
};

const AGY_LIMITS_FILE: &str = "antigravity-limits.json";
const CACHE_TTL: i64 = 120;
const REFRESH_COOLDOWN: i64 = 5;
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
    /// Optional non-secret cross-machine account fingerprint (16-char SHA-256 hex prefix) when reported by the CLI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_fingerprint: Option<String>,
}

struct Cached {
    /// The last probe attempt and the last forced one: what the TTL and the cooldown count from.
    fetched_at: i64,
    last_refresh_at: Option<i64>,
    /// The last good snapshot. A failed probe never replaces it with nothing.
    limits: Option<AgyLimits>,
}

type FlightSignal = Arc<(Mutex<bool>, Condvar)>;

static CACHE: Mutex<BTreeMap<PathBuf, Cached>> = Mutex::new(BTreeMap::new());
static IN_FLIGHT: LazyLock<Mutex<HashMap<PathBuf, FlightSignal>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WRITE_LOCK: Mutex<()> = Mutex::new(());

struct FlightGuard {
    home: PathBuf,
    signal: FlightSignal,
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = IN_FLIGHT.lock() {
            map.remove(&self.home);
        }
        let (lock, cv) = &*self.signal;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cv.notify_all();
        }
    }
}

fn valid_group_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= MAX_GROUP_NAME
}

fn valid_bucket_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_BUCKET_ID
}

fn valid_window(window: &str) -> bool {
    matches!(window, "5h" | "weekly")
}

/// A snapshot from disk, held to the rules of a probe answer: a group or bucket outside them is dropped.
fn checked(mut limits: AgyLimits) -> Option<AgyLimits> {
    limits.groups.retain_mut(|g| {
        g.buckets
            .retain(|b| valid_bucket_id(&b.id) && valid_window(&b.window) && b.left_pct <= 100);
        // A snapshot an older build kept: a disabled bucket as all left, the epoch as a reset time.
        for b in &mut g.buckets {
            if b.disabled {
                b.left_pct = 0;
            }
            b.resets_at = b.resets_at.filter(|t| *t > 0 && !b.disabled);
        }
        g.buckets.truncate(MAX_BUCKETS);
        valid_group_name(&g.name) && !g.buckets.is_empty()
    });
    limits.groups.truncate(MAX_GROUPS);
    (!limits.groups.is_empty()).then_some(limits)
}

fn parse_bucket(v: &Value) -> Option<AgyBucket> {
    let id = v["id"].as_str().filter(|s| valid_bucket_id(s))?;
    let window = v["window"].as_str().filter(|w| valid_window(w))?;
    // The CLI leaves `disabled` out unless it is true. A disabled bucket cannot be used at all: it reads as nothing
    // left, never as all left, whatever share the CLI prints with it.
    let disabled = v["disabled"].as_bool().unwrap_or(false);
    let left_pct = match v["remaining_fraction"].as_f64().filter(|f| f.is_finite()) {
        _ if disabled => 0,
        Some(f) => (f.clamp(0.0, 1.0) * 100.0).round() as u8,
        None => return None,
    };
    // A bucket never used prints the epoch (`1970-01-01T00:00:00Z`): that is "not started", not a reset in the past.
    let resets_at = v["reset_time"]
        .as_str()
        .and_then(super::epoch)
        .filter(|t| *t > 0 && !disabled);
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
        let Some(name) = g["name"].as_str().filter(|s| valid_group_name(s)) else {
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
        account_fingerprint: None,
    })
}

fn load_disk(home: &Path) -> Option<AgyLimits> {
    crate::store::open_regular(&home.join(AGY_LIMITS_FILE))
        .and_then(|f| crate::store::read_capped(f, CACHE_READ_MAX))
        .ok()
        .and_then(|b| serde_json::from_slice::<AgyLimits>(&b).ok())
        .and_then(checked)
}

fn save_disk(home: &Path, limits: &AgyLimits) {
    let Ok(_guard) = WRITE_LOCK.lock() else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(limits) else {
        return;
    };
    // `atomic_write` creates a mode-0600 temp file and atomically renames it over `path`.
    let _ = crate::store::atomic_write(&home.join(AGY_LIMITS_FILE), &bytes);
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
/// Concurrent cold-cache callers share a single in-flight probe per `home`, and consecutive `refresh: true` calls
/// within `REFRESH_COOLDOWN` (5s) reuse the cached snapshot without spawning `agy`. A failed probe returns the last
/// good snapshot (memory, else disk), whose `updated_at` says its age.
pub fn read_with_bin(
    bin: Option<&Path>,
    home: &Path,
    now: i64,
    refresh: bool,
) -> Option<AgyLimits> {
    if let Ok(cache) = CACHE.lock()
        && let Some(c) = cache.get(home)
    {
        if refresh {
            if c.last_refresh_at
                .is_some_and(|t| now >= t && now - t < REFRESH_COOLDOWN)
            {
                return c.limits.clone();
            }
        } else if now >= c.fetched_at && now - c.fetched_at < CACHE_TTL {
            return c.limits.clone();
        }
    }
    if !refresh
        && let Some(disk) = load_disk(home)
        && now >= disk.updated_at
        && now - disk.updated_at < CACHE_TTL
    {
        store_cache(home, now, false, Some(disk.clone()));
        return Some(disk);
    }

    // Single-flight guard: if another caller is already probing this `home`, wait for it and reuse its result.
    let existing = {
        let Ok(mut flights) = IN_FLIGHT.lock() else {
            return None;
        };
        if let Some(sig) = flights.get(home) {
            Some(sig.clone())
        } else {
            let sig: FlightSignal = Arc::new((Mutex::new(false), Condvar::new()));
            flights.insert(home.to_path_buf(), sig.clone());
            drop(flights);
            let _guard = FlightGuard {
                home: home.to_path_buf(),
                signal: sig,
            };
            let probed = bin.and_then(|b| run_probe(b, now));
            if let Some(ref limits) = probed {
                save_disk(home, limits);
            }
            let good = probed.or_else(|| cached(home));
            store_cache(home, now, refresh, good.clone());
            return good;
        }
    };
    if let Some(sig) = existing {
        let (lock, cv) = &*sig;
        if let Ok(mut done) = lock.lock() {
            while !*done {
                let Ok(next) = cv.wait(done) else {
                    break;
                };
                done = next;
            }
        }
    }
    CACHE
        .lock()
        .ok()
        .and_then(|c| c.get(home).and_then(|e| e.limits.clone()))
}

/// The last snapshot of `home`, from memory or disk, at any age. This read never starts `agy`.
/// The status bar can ask separately for a refresh based on the snapshot's time.
pub fn cached(home: &Path) -> Option<AgyLimits> {
    let kept = CACHE
        .lock()
        .ok()
        .and_then(|c| c.get(home).and_then(|e| e.limits.clone()));
    kept.or_else(|| load_disk(home))
}

fn store_cache(home: &Path, fetched_at: i64, is_refresh: bool, limits: Option<AgyLimits>) {
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() >= MAX_CACHED_HOMES && !cache.contains_key(home) {
            cache.clear();
        }
        let prev_refresh = cache.get(home).and_then(|c| c.last_refresh_at);
        let last_refresh_at = if is_refresh {
            Some(fetched_at)
        } else {
            prev_refresh
        };
        cache.insert(
            home.to_path_buf(),
            Cached {
                fetched_at,
                last_refresh_at,
                limits,
            },
        );
    }
}

pub(super) fn default_bin() -> Option<PathBuf> {
    if cfg!(test) || std::env::var_os("NUNCHIRO_AGY_LIMITS").is_some_and(|v| v == "off") {
        return None;
    }
    // User PATH `agy` only (ADR #0001: never inspect managed runtime `GEMINI_HOME` OAuth tokens).
    crate::firstrun::on_path("agy")
}
