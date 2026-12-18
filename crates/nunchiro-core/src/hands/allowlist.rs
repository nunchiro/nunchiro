//! Owner Mac-app allowlist storing verified `(bundle_id, team_id)` pairs for Hands AX verbs.
//!
//! Persisted atomically in `<home>/hands-apps.json` using `store::open_regular` (`O_NOFOLLOW`),
//! hardlink/owner/mode verification, and `store::write_capped`, serialized by an in-process
//! mutex and an OS `flock(LOCK_EX)`. Every write and read enforces `nunchiro_safety::hands`
//! fail-closed: the immutable hard denylist always wins over any allowlist entry, and empty or
//! wildcard `team_id` values are refused.
use nunchiro_safety::{
    AllowedAppEntry, AppIdentity, HandsPolicyRefusal, check_hard_denylist, is_personal_browser,
    validate_allowlist_entry,
};
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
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

pub(super) fn verify_secure_home_dir(home: &Path) -> Result<(), String> {
    let euid = unsafe { libc::geteuid() };
    let home_meta = fs::symlink_metadata(home).map_err(|e| {
        HandsRefusalCode::EffectBlocked.format(&format!("hands home dir unavailable: {e}"))
    })?;
    if home_meta.file_type().is_symlink() || !home_meta.is_dir() {
        return Err(HandsRefusalCode::EffectBlocked
            .format("hands home dir must be a real directory (not a symlink)"));
    }
    if home_meta.uid() != euid {
        return Err(HandsRefusalCode::EffectBlocked.format("hands home dir owner uid mismatch"));
    }
    if let Some(parent) = home.parent()
        && let Ok(pm) = fs::symlink_metadata(parent)
        && pm.file_type().is_symlink()
    {
        return Err(HandsRefusalCode::EffectBlocked
            .format("hands home parent directory must not be a symlink"));
    }
    Ok(())
}

struct FileFlock(std::fs::File);

impl Drop for FileFlock {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an open lock file owned by this guard.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

fn acquire_flock(home: &Path) -> Result<FileFlock, String> {
    verify_secure_home_dir(home)?;
    let lock_path = home.join(APPS_LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| {
            HandsRefusalCode::EffectBlocked.format(&format!("app store lock failed: {e}"))
        })?;
    let meta = file.metadata().map_err(|e| {
        HandsRefusalCode::EffectBlocked.format(&format!("app store lock metadata failed: {e}"))
    })?;
    let euid = unsafe { libc::geteuid() };
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != euid {
        return Err(HandsRefusalCode::EffectBlocked
            .format("app store lock file failed regular/hardlink/owner verification"));
    }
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
    /// The app's name and who signed it, as they were when the owner allowed it. Shown, never checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
    /// The owner added it without a card, and what they read there was "Read text off". Kept here because the sealed
    /// settings can be out of reach at that moment.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_off: bool,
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

/// A web browser is never offered on a card: the agent has its own browser.
pub(super) fn no_browser() -> String {
    HandsRefusalCode::AppNotAllowed
        .format("web browsers are not used through Hands; use `nunchiro browser` for web pages")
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
        verify_secure_home_dir(home)?;
        let path = home.join(APPS_FILE);
        let file = match crate::store::open_regular(&path) {
            Ok(file) => file,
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
        let meta = file.metadata().map_err(|e| {
            HandsRefusalCode::EffectBlocked
                .format(&format!("hands app allowlist metadata failed: {e}"))
        })?;
        let euid = unsafe { libc::geteuid() };
        if !meta.is_file() || meta.nlink() != 1 || meta.uid() != euid || (meta.mode() & 0o077) != 0
        {
            return Err(HandsRefusalCode::EffectBlocked
                .format("hands app allowlist failed regular/hardlink/owner/mode verification"));
        }
        let bytes = crate::store::read_capped(file, crate::store::READ_MAX).map_err(|e| {
            HandsRefusalCode::EffectBlocked.format(&format!("hands app allowlist unreadable: {e}"))
        })?;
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

    fn write_entries(path: &Path, entries: &[AllowedAppRecord]) -> Result<(), String> {
        let disk = Disk {
            version: APPS_VERSION,
            entries: entries.to_vec(),
        };
        let bytes = serde_json::to_vec_pretty(&disk).map_err(|e| e.to_string())?;
        crate::store::write_capped(path, &bytes, crate::store::READ_MAX).map_err(|e| {
            HandsRefusalCode::EffectBlocked
                .format(&format!("hands app allowlist write failed: {e}"))
        })?;
        if let Some(home) = path.parent() {
            super::authority::revised(home);
        }
        Ok(())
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
    /// Deduplicates all case-insensitive prior entries and persists to disk BEFORE committing
    /// in-memory state.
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
        self.allow_named(entry, None, None, false, now_ms)
    }

    /// `allow` with the names the owner read on the card.
    pub(crate) fn allow_named(
        &mut self,
        entry: AllowedAppEntry,
        app_name: Option<String>,
        maker: Option<String>,
        text_off: bool,
        now_ms: u64,
    ) -> Result<AllowedAppRecord, String> {
        validate_allowlist_entry(&entry).map_err(format_policy_refusal)?;
        let record = AllowedAppRecord {
            bundle_id: entry.bundle_id,
            team_id: entry.team_id,
            electron: entry.electron,
            allow_browser: entry.allow_browser,
            app_name,
            maker,
            text_off,
            added_at_ms: now_ms,
            revoked: false,
            revoked_at_ms: None,
        };
        let mut next = self.entries.clone();
        next.retain(|e| !e.bundle_id.eq_ignore_ascii_case(&record.bundle_id));
        next.push(record.clone());
        Self::write_entries(&self.path, &next)?;
        self.entries = next;
        Ok(record)
    }

    /// Revokes ALL case-insensitive matches for `bundle_id` on disk BEFORE committing in-memory
    /// state so future AX verbs against it fail closed. Then ends what any session had of the app.
    pub fn revoke(&mut self, bundle_id: &str, now_ms: u64) -> Result<bool, String> {
        self.revoke_and_cut(bundle_id, now_ms)
            .map(|lost| lost.is_some())
    }

    /// `revoke` that returns what `lease::cut_bundle` does, for a caller that can close cards; `None` when the app was
    /// not on the list.
    pub(super) fn revoke_and_cut(
        &mut self,
        bundle_id: &str,
        now_ms: u64,
    ) -> Result<Option<super::lease::Lost>, String> {
        let target = bundle_id.trim();
        let mut next = self.entries.clone();
        let mut matched = false;
        for entry in &mut next {
            if entry.bundle_id.eq_ignore_ascii_case(target) {
                entry.revoked = true;
                entry.revoked_at_ms = Some(now_ms);
                matched = true;
            }
        }
        if !matched {
            return Ok(None);
        }
        Self::write_entries(&self.path, &next)?;
        self.entries = next;
        let home = self.path.parent();
        let lost = home.map(|home| super::lease::cut_bundle(home, target));
        Ok(Some(lost.unwrap_or_default()))
    }

    /// The owner's record for an app a chat asks for, `None` when the owner was never asked about it. Refuses what no
    /// card may offer: a denied app, a web browser, a name that is no bundle id.
    pub(crate) fn known(&self, bundle_id: &str) -> Result<Option<&AllowedAppRecord>, String> {
        match self.lookup_active(bundle_id) {
            Ok(entry) => Ok(self
                .entries
                .iter()
                .find(|e| !e.revoked && e.bundle_id.eq_ignore_ascii_case(&entry.bundle_id))),
            Err(e) if e == format_policy_refusal(HandsPolicyRefusal::BrowserNotOptedIn) => {
                Err(no_browser())
            }
            Err(e) if e == format_policy_refusal(HandsPolicyRefusal::NotAllowlisted) => {
                if nunchiro_safety::is_valid_bundle_id(bundle_id.trim()) {
                    Ok(None)
                } else {
                    Err(HandsRefusalCode::AppNotAllowed
                        .format("this is no app bundle id; name the app like com.apple.Notes"))
                }
            }
            Err(e) => Err(e),
        }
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
