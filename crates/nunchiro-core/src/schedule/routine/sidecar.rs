//! HMAC-SHA256 sealed sidecar (`<home>/schedule/alongside.json`) and separate runtime state store.

use super::{AlongsideConfig, RoutineMode, RoutineState};
use crate::schedule::{hmac, key, same};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub const SIDECAR_DIR: &str = "schedule";
pub const SIDECAR_FILE: &str = "alongside.json";
pub const STATE_DIR: &str = "alongside-state";
pub const CACHE_DIR: &str = "alongside-cache";
pub const FILE_MAX: u64 = 1 << 20;
pub const MAX_ROUTINES: usize = 100;
pub const MAX_FORCE_HOURS: u32 = 8_760;
pub const DEFAULT_MIN_FORCE_HOURS: u32 = 24;
pub const SKIPPED_UNCHANGED: &str = "skipped_unchanged";

const ENTRY_SEAL_DOMAIN: &[u8] = b"nunchiro-alongside-entry-v1\0";
const FILE_SEAL_DOMAIN: &[u8] = b"nunchiro-alongside-file-v1\0";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAlongside {
    version: u32,
    entries: Vec<AlongsideConfig>,
    file_seal: String,
}

/// HMAC-authenticated manager for `<home>/schedule/alongside.json`.
pub struct AlongsideStore {
    home: PathBuf,
    path: PathBuf,
    key: Vec<u8>,
    entries: Vec<AlongsideConfig>,
}

/// Validates a persistent page identifier (`1..=64` ASCII alphanumerics, `-`, or `_`).
pub fn valid_page_id(page: &str) -> bool {
    !page.is_empty()
        && page.len() <= 64
        && page
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) fn validate_config(cfg: &AlongsideConfig) -> Result<(), String> {
    if !crate::store::valid_id(&cfg.entry_id) {
        return Err("routine entry_id is invalid".into());
    }
    if let Some(page) = &cfg.page
        && !valid_page_id(page)
    {
        return Err(
            "routine page id must be 1 to 64 letters, digits, hyphens or underscores".into(),
        );
    }
    if let Some(hours) = cfg.min_force_hours
        && !(1..=MAX_FORCE_HOURS).contains(&hours)
    {
        return Err(format!(
            "routine min_force_hours must be between 1 and {MAX_FORCE_HOURS}"
        ));
    }
    if cfg.mode == RoutineMode::Alongside && cfg.inputs.is_empty() {
        return Err("an alongside routine needs at least one input source".into());
    }
    Ok(())
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn entry_seal(k: &[u8], cfg: &AlongsideConfig) -> String {
    let mut msg = ENTRY_SEAL_DOMAIN.to_vec();
    let body = serde_json::to_vec(&(
        &cfg.entry_id,
        cfg.mode,
        &cfg.inputs,
        &cfg.page,
        cfg.min_force_hours,
    ))
    .unwrap_or_default();
    msg.extend_from_slice(&body);
    hex_encode(&hmac(k, &msg))
}

fn file_seal(k: &[u8], version: u32, entries: &[AlongsideConfig]) -> String {
    let mut msg = FILE_SEAL_DOMAIN.to_vec();
    let seals: Vec<(&str, &str)> = entries
        .iter()
        .map(|e| (e.entry_id.as_str(), e.seal.as_str()))
        .collect();
    let body = serde_json::to_vec(&(version, seals)).unwrap_or_default();
    msg.extend_from_slice(&body);
    hex_encode(&hmac(k, &msg))
}

/// Checks that `dir` does not exist as a symlink (and if present is a real directory).
pub(crate) fn check_dir_not_symlink(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err("alongside schedule directory must not be a symlink".into())
        }
        Ok(meta) if !meta.is_dir() => Err("alongside schedule path is not a directory".into()),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("alongside schedule directory: {e}")),
    }
}

/// Checks that `<home>/schedule` and `<home>/schedule/alongside-state` are not symlinks.
pub(crate) fn check_state_dir(home: &Path) -> Result<(), String> {
    let sched_dir = home.join(SIDECAR_DIR);
    check_dir_not_symlink(&sched_dir)?;
    let state_dir = sched_dir.join(STATE_DIR);
    check_dir_not_symlink(&state_dir)
}

/// Ensures `dir` exists as a real 0700 directory (never through a symlink).
fn ensure_real_dir(dir: &Path) -> Result<(), String> {
    check_dir_not_symlink(dir)?;
    if !dir.exists() {
        let mut b = fs::DirBuilder::new();
        b.mode(0o700);
        b.create(dir)
            .map_err(|e| format!("alongside schedule directory: {e}"))?;
    }
    check_dir_not_symlink(dir)
}

/// Reads `path` strictly via `O_NOFOLLOW`, rejecting symlinks, non-regular files, and files > `FILE_MAX`.
pub(crate) fn read_regular_nofollow(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{name}: {e}")),
    };
    let meta = file.metadata().map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() || meta.len() > FILE_MAX {
        return Err(format!("{name} is not a regular file or is too large"));
    }
    let mut bytes = Vec::new();
    file.take(FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{name}: {e}"))?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(format!("{name} is not a regular file or is too large"));
    }
    Ok(Some(bytes))
}

/// Path to the owner-sealed sidecar `<home>/schedule/alongside.json`.
pub fn sidecar_path(home: &Path) -> PathBuf {
    home.join(SIDECAR_DIR).join(SIDECAR_FILE)
}

/// Path to one routine's separate state file `<home>/schedule/alongside-state/<entry_id>.json`.
pub fn state_path(home: &Path, entry_id: &str) -> Result<PathBuf, String> {
    if !crate::store::valid_id(entry_id) {
        return Err("routine entry_id is invalid".into());
    }
    Ok(home
        .join(SIDECAR_DIR)
        .join(STATE_DIR)
        .join(format!("{entry_id}.json")))
}

impl AlongsideStore {
    /// Loads and verifies `<home>/schedule/alongside.json`. Missing file loads cleanly as empty;
    /// any symlink, oversize file, malformed JSON, unknown version/field, or HMAC mismatch fails closed.
    pub fn load(home: &Path) -> Result<Self, String> {
        let dir = home.join(SIDECAR_DIR);
        check_dir_not_symlink(&dir)?;
        let path = sidecar_path(home);
        let Some(bytes) = read_regular_nofollow(&path)? else {
            return Ok(Self {
                home: home.to_path_buf(),
                path,
                key: vec![],
                entries: vec![],
            });
        };
        let k = key(&home.join(crate::schedule::KEY))?;
        let stored: StoredAlongside =
            serde_json::from_slice(&bytes).map_err(|e| format!("{SIDECAR_FILE}: {e}"))?;
        if stored.version != 1 {
            return Err(format!(
                "{SIDECAR_FILE}: unknown version {}",
                stored.version
            ));
        }
        if stored.entries.len() > MAX_ROUTINES {
            return Err(format!("{SIDECAR_FILE}: too many routines"));
        }
        verify_stored(&k, &stored)?;
        Ok(Self {
            home: home.to_path_buf(),
            path,
            key: k,
            entries: stored.entries,
        })
    }

    pub fn list(&self) -> &[AlongsideConfig] {
        &self.entries
    }

    pub fn get(&self, entry_id: &str) -> Option<&AlongsideConfig> {
        self.entries.iter().find(|e| e.entry_id == entry_id)
    }

    /// Owner-only upsert: validates, normalizes inputs, signs entry + file seal, and writes atomically.
    pub fn upsert(&mut self, mut cfg: AlongsideConfig) -> Result<AlongsideConfig, String> {
        cfg.inputs.sort();
        cfg.inputs.dedup();
        validate_config(&cfg)?;
        let k = self.ensure_key()?;
        cfg.seal = entry_seal(&k, &cfg);
        let mut next = self.entries.clone();
        if let Some(pos) = next.iter().position(|e| e.entry_id == cfg.entry_id) {
            next[pos] = cfg.clone();
        } else {
            if next.len() >= MAX_ROUTINES {
                return Err(format!("at most {MAX_ROUTINES} alongside routines"));
            }
            next.push(cfg.clone());
        }
        next.sort_by(|a, b| a.entry_id.cmp(&b.entry_id));
        self.write_entries(&k, next)?;
        Ok(cfg)
    }

    /// Owner-only removal of an alongside config and its separate runtime state file.
    pub fn remove(&mut self, entry_id: &str) -> Result<bool, String> {
        if !crate::store::valid_id(entry_id) {
            return Err("routine entry_id is invalid".into());
        }
        let before = self.entries.len();
        let mut next = self.entries.clone();
        next.retain(|e| e.entry_id != entry_id);
        let removed = next.len() < before;
        remove_state(&self.home, entry_id)?;
        if removed {
            let k = self.ensure_key()?;
            self.write_entries(&k, next)?;
        }
        Ok(removed)
    }

    /// Rebinds an alongside config and its state when a schedule entry is edited (`replace`).
    pub fn rebind(&mut self, old_id: &str, new_id: &str) -> Result<(), String> {
        if !crate::store::valid_id(new_id) {
            return Err("routine entry_id is invalid".into());
        }
        let Some(mut cfg) = self.get(old_id).cloned() else {
            return Ok(());
        };
        let old_state = load_state(&self.home, old_id).ok();
        cfg.entry_id = new_id.into();
        let k = self.ensure_key()?;
        cfg.seal = entry_seal(&k, &cfg);
        let mut next = self.entries.clone();
        next.retain(|e| e.entry_id != old_id && e.entry_id != new_id);
        next.push(cfg);
        next.sort_by(|a, b| a.entry_id.cmp(&b.entry_id));
        self.write_entries(&k, next)?;
        if let Some(mut st) = old_state {
            st.entry_id = new_id.into();
            if let Err(e) = save_state(&self.home, &st) {
                crate::digest::faults::record(
                    &self.home,
                    crate::digest::faults::Place::Schedules,
                    format_args!("alongside routine state rebind save failed: {e}"),
                );
            }
        }
        if let Err(e) = remove_state(&self.home, old_id) {
            eprintln!("alongside routine state rebind remove failed: {e}");
        }
        Ok(())
    }

    fn ensure_key(&mut self) -> Result<Vec<u8>, String> {
        if self.key.is_empty() {
            self.key = key(&self.home.join(crate::schedule::KEY))?;
        }
        Ok(self.key.clone())
    }

    fn write_entries(&mut self, k: &[u8], next: Vec<AlongsideConfig>) -> Result<(), String> {
        let dir = self.home.join(SIDECAR_DIR);
        ensure_real_dir(&dir)?;
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && meta.file_type().is_symlink()
        {
            return Err("alongside.json must not be a symlink".into());
        }
        let stored = StoredAlongside {
            version: 1,
            file_seal: file_seal(k, 1, &next),
            entries: next.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > FILE_MAX {
            return Err("alongside.json would be too large".into());
        }
        crate::store::atomic_write(&self.path, &bytes)?;
        self.entries = next;
        Ok(())
    }
}

fn verify_stored(k: &[u8], stored: &StoredAlongside) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for cfg in &stored.entries {
        validate_config(cfg).map_err(|m| format!("{SIDECAR_FILE}: {m}"))?;
        if !seen.insert(cfg.entry_id.as_str()) {
            return Err(format!("{SIDECAR_FILE}: duplicate entry {}", cfg.entry_id));
        }
        if cfg.inputs.windows(2).any(|w| w[0] >= w[1]) {
            return Err(format!(
                "{SIDECAR_FILE}: entry {} has unsorted or duplicate inputs",
                cfg.entry_id
            ));
        }
        if !same(&cfg.seal, &entry_seal(k, cfg)) {
            return Err(format!(
                "{SIDECAR_FILE}: entry {} failed integrity check",
                cfg.entry_id
            ));
        }
    }
    if !same(
        &stored.file_seal,
        &file_seal(k, stored.version, &stored.entries),
    ) {
        return Err(format!("{SIDECAR_FILE}: file seal failed integrity check"));
    }
    Ok(())
}

/// Loads one routine's separate runtime state from `<home>/schedule/alongside-state/<entry_id>.json`.
pub fn load_state(home: &Path, entry_id: &str) -> Result<RoutineState, String> {
    check_state_dir(home)?;
    let path = state_path(home, entry_id)?;
    let Some(bytes) = read_regular_nofollow(&path)? else {
        return Ok(RoutineState::empty(entry_id));
    };
    let state: RoutineState =
        serde_json::from_slice(&bytes).map_err(|e| format!("alongside state {entry_id}: {e}"))?;
    if state.version != 1 || state.entry_id != entry_id {
        return Err(format!(
            "alongside state {entry_id}: version or id mismatch"
        ));
    }
    Ok(state)
}

/// Saves one routine's separate runtime state without touching `schedule/alongside.json`.
pub fn save_state(home: &Path, state: &RoutineState) -> Result<(), String> {
    let sched_dir = home.join(SIDECAR_DIR);
    ensure_real_dir(&sched_dir)?;
    let state_dir = sched_dir.join(STATE_DIR);
    ensure_real_dir(&state_dir)?;
    let path = state_path(home, &state.entry_id)?;
    if let Ok(meta) = fs::symlink_metadata(&path)
        && meta.file_type().is_symlink()
    {
        return Err("alongside state file must not be a symlink".into());
    }
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > FILE_MAX {
        return Err("alongside state file would be too large".into());
    }
    crate::store::atomic_write(&path, &bytes)
}

pub(crate) fn remove_state(home: &Path, entry_id: &str) -> Result<(), String> {
    check_state_dir(home)?;
    let path = state_path(home, entry_id)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
