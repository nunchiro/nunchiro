//! Owner-only ephemeral witness PNG storage and target element-ring geometry for Mac-app Hands.
//!
//! Stores validated on-demand PNG captures from the streamless `SCContentSharingPicker` ->
//! `SCScreenshotManager` path in `<home>/hands-witness/<sha256>.png` (`0700` dir, `0600` files),
//! capped in size and count, with automatic TTL expiry and immediate purge on Kill-Switch / lease end.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const WITNESS_DIR: &str = "hands-witness";
/// Maximum decoded PNG payload stored per witness frame (512 KiB).
pub const WITNESS_MAX_BYTES: usize = 512 * 1024;
/// Maximum number of witness PNG files retained per home before LRU eviction.
const MAX_FILES: usize = 32;
/// Maximum lifetime of an ephemeral witness PNG on disk (15 minutes).
pub const WITNESS_TTL_MS: u64 = 15 * 60 * 1000;

/// Target element bounding box relative to its enclosing window frame for ring overlay rendering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementRing {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub window_w: f64,
    pub window_h: f64,
}

impl ElementRing {
    /// Parses a validated `element_ring` JSON object emitted by the helper, enforcing finite
    /// coordinates and strict containment (`x + w <= window_w`, `y + h <= window_h`).
    pub fn from_json(v: &Value) -> Option<Self> {
        let f = |k: &str| v.get(k).and_then(Value::as_f64).filter(|n| n.is_finite());
        let x = f("x")?;
        let y = f("y")?;
        let w = f("w")?;
        let h = f("h")?;
        let window_w = f("window_w")?;
        let window_h = f("window_h")?;
        if window_w <= 0.0 || window_h <= 0.0 || w <= 0.0 || h <= 0.0 || x < 0.0 || y < 0.0 {
            return None;
        }
        if x >= window_w || y >= window_h {
            return None;
        }
        let clamped_w = w.min(window_w - x);
        let clamped_h = h.min(window_h - y);
        if clamped_w <= 0.0 || clamped_h <= 0.0 {
            return None;
        }
        Some(Self {
            x,
            y,
            w: clamped_w,
            h: clamped_h,
            window_w,
            window_h,
        })
    }
}

/// Metadata for the most recent validated per-verb PNG witness and optional target element ring.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LatestWitness {
    pub png_sha256: String,
    pub bundle_id: String,
    pub window_title: String,
    pub width: u32,
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<ElementRing>,
    pub ts_ms: u64,
}

#[derive(Default)]
struct WitnessState {
    files: VecDeque<(String, String, u64)>,
    latest: Option<LatestWitness>,
}

fn registry() -> &'static Mutex<HashMap<PathBuf, Arc<Mutex<WitnessState>>>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<WitnessState>>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

fn sweep_disk_dir(home: &Path) {
    let dir = home.join(WITNESS_DIR);
    let Ok(dir_meta) = std::fs::symlink_metadata(&dir) else {
        return;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) == Some("png") {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn store(home: &Path) -> Arc<Mutex<WitnessState>> {
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = all.get(&key) {
        return existing.clone();
    }
    // First initialization after core start/restart: sweep any orphaned PNGs on disk.
    sweep_disk_dir(home);
    let fresh = Arc::new(Mutex::new(WitnessState::default()));
    all.insert(key, fresh.clone());
    fresh
}

#[cfg(test)]
pub(crate) fn reset_store_for_test(home: &Path) {
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
}

fn is_valid_sha(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn witness_path(home: &Path, sha: &str) -> PathBuf {
    home.join(WITNESS_DIR).join(format!("{sha}.png"))
}

fn reap_expired(home: &Path, st: &mut WitnessState, now_ms: u64) {
    while let Some((sha, _, at_ms)) = st.files.front() {
        if now_ms.saturating_sub(*at_ms) < WITNESS_TTL_MS {
            break;
        }
        let old = sha.clone();
        st.files.pop_front();
        if !st.files.iter().any(|(s, _, _)| s == &old) {
            let _ = std::fs::remove_file(witness_path(home, &old));
        }
    }
    if let Some(ref latest) = st.latest
        && now_ms.saturating_sub(latest.ts_ms) >= WITNESS_TTL_MS
    {
        st.latest = None;
    }
}

/// Validates PNG header + size cap + required 64-hex SHA-256 digest, persists the witness frame
/// under `0700`/`0600` permissions, updates the latest witness reference, and returns its metadata.
#[allow(clippy::too_many_arguments)]
pub fn store_png_b64(
    home: &Path,
    png_b64: &str,
    claimed_sha256: Option<&str>,
    bundle_id: &str,
    window_title: &str,
    width: u32,
    height: u32,
    ring: Option<ElementRing>,
    now_ms: u64,
) -> Result<LatestWitness, String> {
    let claimed = claimed_sha256
        .map(str::trim)
        .filter(|s| is_valid_sha(s))
        .ok_or_else(|| "hands witness missing valid 64-hex sha256".to_string())?;
    let png = crate::images::decode(png_b64)
        .map_err(|_| "hands witness png failed base64 decoding".to_string())?;
    if png.is_empty() || png.len() > WITNESS_MAX_BYTES || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("hands witness payload is not a valid PNG within size bounds".into());
    }
    let sha: String = Sha256::digest(&png)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !claimed.eq_ignore_ascii_case(&sha) {
        return Err("hands witness sha256 mismatch".into());
    }
    // Ensure initial orphan sweep happens before writing the new witness file.
    let arc = store(home);
    let dir = home.join(WITNESS_DIR);
    crate::store::private_dir(&dir)?;
    crate::store::atomic_write(&witness_path(home, &sha), &png)?;

    let latest = LatestWitness {
        png_sha256: sha.clone(),
        bundle_id: bundle_id.to_string(),
        window_title: window_title.to_string(),
        width,
        height,
        ring,
        ts_ms: now_ms,
    };
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());
    reap_expired(home, &mut st, now_ms);
    st.files.retain(|(s, _, _)| s != &sha);
    st.files.push_back((sha, bundle_id.to_string(), now_ms));
    while st.files.len() > MAX_FILES {
        if let Some((evicted, _, _)) = st.files.pop_front()
            && !st.files.iter().any(|(s, _, _)| s == &evicted)
        {
            let _ = std::fs::remove_file(witness_path(home, &evicted));
        }
    }
    st.latest = Some(latest.clone());
    Ok(latest)
}

/// Reads one stored witness PNG as base64 (strictly validated 64-hex SHA-256, live `st.files`
/// membership, bounded size, PNG header, and live SHA-256 verification).
pub fn read_png_b64(home: &Path, sha: &str, now_ms: u64) -> Result<String, String> {
    if !is_valid_sha(sha) {
        return Err("no such hands witness picture".into());
    }
    let sha_lower = sha.to_ascii_lowercase();
    let arc = store(home);
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());
    reap_expired(home, &mut st, now_ms);
    if !st.files.iter().any(|(s, _, _)| s == &sha_lower) {
        return Err("no such hands witness picture".into());
    }
    drop(st);
    let png = crate::store::read_regular(&witness_path(home, &sha_lower))
        .map_err(|_| "no such hands witness picture")?;
    if png.is_empty() || png.len() > WITNESS_MAX_BYTES || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("no such hands witness picture".into());
    }
    let actual_sha: String = Sha256::digest(&png)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual_sha != sha_lower {
        return Err("no such hands witness picture".into());
    }
    Ok(crate::images::encode(&png))
}

/// Returns the latest non-expired witness metadata for `home`, if any.
pub fn latest(home: &Path, now_ms: u64) -> Option<LatestWitness> {
    let arc = store(home);
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());
    reap_expired(home, &mut st, now_ms);
    st.latest.clone()
}

/// Clears `latest` witness metadata so a stale PNG never reappears after a
/// `pixel_witness_unavailable` handoff (preserves existing Step-card PNG files until expiry/revoke).
pub fn clear_latest(home: &Path) {
    let arc = store(home);
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());
    st.latest = None;
}

/// Evicts all witness PNGs belonging to `bundle_id` (called on `AppRevoke` or targeted `LeaseRevoke`).
pub fn clear_bundle(home: &Path, bundle_id: &str) {
    let needle = bundle_id.trim();
    if needle.is_empty() {
        return;
    }
    let arc = store(home);
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());
    let mut removed_shas = Vec::new();
    st.files.retain(|(sha, bid, _)| {
        let hit = bid.eq_ignore_ascii_case(needle);
        if hit {
            removed_shas.push(sha.clone());
        }
        !hit
    });
    if st
        .latest
        .as_ref()
        .is_some_and(|l| l.bundle_id.eq_ignore_ascii_case(needle))
    {
        st.latest = None;
    }
    let to_delete: Vec<String> = removed_shas
        .into_iter()
        .filter(|sha| !st.files.iter().any(|(s, _, _)| s == sha))
        .collect();
    drop(st);
    for sha in to_delete {
        let path = witness_path(home, &sha);
        if let Ok(meta) = std::fs::symlink_metadata(&path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Deletes all ephemeral witness PNGs for `home` (called on Kill-Switch or last lease end).
pub fn clear_all(home: &Path) {
    let arc = store(home);
    let mut st = arc.lock().unwrap_or_else(|e| e.into_inner());
    st.files.clear();
    st.latest = None;
    drop(st);
    sweep_disk_dir(home);
}
