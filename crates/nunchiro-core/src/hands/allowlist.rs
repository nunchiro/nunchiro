//! Owner Mac-app allowlist storing verified `(bundle_id, team_id)` pairs for Hands AX verbs.
//!
//! Persisted atomically in `<home>/hands-apps.json` using `store::read_regular` (`O_NOFOLLOW`)
//! and `store::write_capped`, serialized by an in-process mutex and an OS `flock(LOCK_EX)`.
//! Every write and read enforces `nunchiro_safety::hands` fail-closed: the immutable hard
//! denylist always wins over any allowlist entry, and empty or wildcard `team_id` values are
//! refused.
use nunchiro_safety::{
    AllowedAppEntry, AppIdentity, HandsPolicyRefusal, check_hard_denylist, is_personal_browser,
    validate_allowlist_entry,
};
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const APPS_FILE: &str = "hands-apps.json";
const APPS_LOCK_FILE: &str = ".hands-apps.lock";
pub const APPS_VERSION: u64 = 1;

fn lock_for_home(home: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut map = LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(key).or_default().clone()
}

struct FileFlock(std::fs::File);

impl Drop for FileFlock {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an open lock file owned by this guard.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

fn acquire_flock(home: &Path) -> Result<FileFlock, String> {
    let lock_path = home.join(APPS_LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| {
            HandsRefusalCode::EffectBlocked.format(&format!("app store lock failed: {e}"))
        })?;
    loop {
        // SAFETY: `file` is a valid fd opened exclusively for locking.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok(FileFlock(file));
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return Err(
            HandsRefusalCode::EffectBlocked.format(&format!("app store flock failed: {err}"))
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowedAppRecord {
    pub bundle_id: String,
    pub team_id: String,
    #[serde(default)]
    pub electron: bool,
    #[serde(default)]
    pub allow_browser: bool,
    pub added_at_ms: u64,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at_ms: Option<u64>,
}

impl AllowedAppRecord {
    pub fn to_safety_entry(&self) -> AllowedAppEntry {
        AllowedAppEntry {
            bundle_id: self.bundle_id.clone(),
            team_id: self.team_id.clone(),
            electron: self.electron,
            allow_browser: self.allow_browser,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Disk {
    version: u64,
    entries: Vec<AllowedAppRecord>,
}

pub struct AllowlistStore {
    path: PathBuf,
    entries: Vec<AllowedAppRecord>,
}

pub fn format_policy_refusal(refusal: HandsPolicyRefusal) -> String {
    match refusal {
        HandsPolicyRefusal::HardDenied(_) => {
            HandsRefusalCode::AppDenied.format(&refusal.to_string())
        }
        _ => HandsRefusalCode::AppNotAllowed.format(&refusal.to_string()),
    }
}

impl AllowlistStore {
    /// Serializes a read-modify-write transaction on `<home>/hands-apps.json`.
    pub fn with_lock<T>(
        home: &Path,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let mem = lock_for_home(home);
        let _mem_guard = mem.lock().unwrap_or_else(|e| e.into_inner());
        let _file_guard = acquire_flock(home)?;
        let mut store = Self::open(home)?;
        f(&mut store)
    }

    pub fn open(home: &Path) -> Result<Self, String> {
        let path = home.join(APPS_FILE);
        let bytes = match crate::store::read_regular(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    path,
                    entries: Vec::new(),
                });
            }
            Err(e) => {
                return Err(HandsRefusalCode::EffectBlocked
                    .format(&format!("hands app allowlist unreadable: {e}")));
            }
        };
        let disk: Disk = serde_json::from_slice(&bytes).map_err(|e| {
            HandsRefusalCode::EffectBlocked.format(&format!("hands app allowlist malformed: {e}"))
        })?;
        if disk.version != APPS_VERSION {
            return Err(HandsRefusalCode::EffectBlocked
                .format("hands app allowlist has an unsupported version"));
        }
        Ok(Self {
            path,
            entries: disk.entries,
        })
    }

    fn save(&self) -> Result<(), String> {
        let disk = Disk {
            version: APPS_VERSION,
            entries: self.entries.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&disk).map_err(|e| e.to_string())?;
        crate::store::write_capped(&self.path, &bytes, crate::store::READ_MAX).map_err(|e| {
            HandsRefusalCode::EffectBlocked
                .format(&format!("hands app allowlist write failed: {e}"))
        })
    }

    pub fn entries(&self) -> &[AllowedAppRecord] {
        &self.entries
    }

    /// Returns active, non-revoked allowlist entries that pass pure safety validation
    /// (defense-in-depth against corrupted or stale persisted files).
    pub fn active_safety_entries(&self) -> Vec<AllowedAppEntry> {
        self.entries
            .iter()
            .filter(|r| !r.revoked)
            .map(AllowedAppRecord::to_safety_entry)
            .filter(|e| validate_allowlist_entry(e).is_ok())
            .collect()
    }

    /// Validates and persists one `(bundle_id, team_id)` allowlist entry.
    pub fn allow(
        &mut self,
        bundle_id: &str,
        team_id: &str,
        electron: bool,
        allow_browser: bool,
        now_ms: u64,
    ) -> Result<AllowedAppRecord, String> {
        let entry = AllowedAppEntry {
            bundle_id: bundle_id.trim().to_string(),
            team_id: team_id.trim().to_string(),
            electron,
            allow_browser,
        };
        validate_allowlist_entry(&entry).map_err(format_policy_refusal)?;
        let record = AllowedAppRecord {
            bundle_id: entry.bundle_id,
            team_id: entry.team_id,
            electron: entry.electron,
            allow_browser: entry.allow_browser,
            added_at_ms: now_ms,
            revoked: false,
            revoked_at_ms: None,
        };
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.bundle_id.eq_ignore_ascii_case(&record.bundle_id))
        {
            *existing = record.clone();
        } else {
            self.entries.push(record.clone());
        }
        self.save()?;
        Ok(record)
    }

    /// Revokes `bundle_id` on disk so future AX verbs against it fail closed.
    pub fn revoke(&mut self, bundle_id: &str, now_ms: u64) -> Result<bool, String> {
        let target = bundle_id.trim();
        let Some(existing) = self
            .entries
            .iter_mut()
            .find(|e| e.bundle_id.eq_ignore_ascii_case(target))
        else {
            return Ok(false);
        };
        existing.revoked = true;
        existing.revoked_at_ms = Some(now_ms);
        self.save()?;
        Ok(true)
    }

    /// Enforces immutable hard denylist FIRST, then resolves an active allowlist record for
    /// `bundle_id`. Always fails closed on denied, unknown, revoked, or non-opted-in browsers.
    pub fn lookup_active(&self, bundle_id: &str) -> Result<AllowedAppEntry, String> {
        let trimmed = bundle_id.trim();
        let probe = AppIdentity {
            bundle_id: Some(trimmed),
            ..AppIdentity::default()
        };
        if let Some(cat) = check_hard_denylist(&probe) {
            return Err(format_policy_refusal(HandsPolicyRefusal::HardDenied(cat)));
        }
        let Some(rec) = self
            .entries
            .iter()
            .find(|e| !e.revoked && e.bundle_id.eq_ignore_ascii_case(trimmed))
        else {
            if is_personal_browser(&probe) {
                return Err(format_policy_refusal(HandsPolicyRefusal::BrowserNotOptedIn));
            }
            return Err(format_policy_refusal(HandsPolicyRefusal::NotAllowlisted));
        };
        let safety_entry = rec.to_safety_entry();
        validate_allowlist_entry(&safety_entry).map_err(format_policy_refusal)?;
        Ok(safety_entry)
    }
}
