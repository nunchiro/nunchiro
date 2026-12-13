//! Owner Shortcut allowlist with SHA-256 content-hash pinning and automatic revocation on edit.
//!
//! Persisted atomically in `<home>/hands-shortcuts.json` using `store::read_regular` (`O_NOFOLLOW`)
//! and `store::write_capped`. Any observed live hash drift immediately revokes the entry on disk.
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SHORTCUTS_FILE: &str = "hands-shortcuts.json";
pub const SHORTCUTS_VERSION: u64 = 1;
const NAME_MAX: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutEntry {
    pub name: String,
    pub content_sha256: String,
    pub pinned_at_ms: u64,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Disk {
    version: u64,
    entries: Vec<ShortcutEntry>,
}

pub struct ShortcutStore {
    path: PathBuf,
    entries: Vec<ShortcutEntry>,
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > NAME_MAX {
        return Err("shortcut name must be 1..=300 visible characters".into());
    }
    if name
        .chars()
        .any(|c| c.is_control() || crate::board::rights::hidden(c))
    {
        return Err("shortcut name has control or hidden characters".into());
    }
    Ok(())
}

fn validate_sha256(sha: &str) -> Result<(), String> {
    if sha.len() != 64
        || !sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("content_sha256 must be a 64-character lowercase SHA-256 hex digest".into());
    }
    Ok(())
}

impl ShortcutStore {
    pub fn open(home: &Path) -> Result<Self, String> {
        let path = home.join(SHORTCUTS_FILE);
        let bytes = match crate::store::read_regular(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    path,
                    entries: Vec::new(),
                });
            }
            Err(e) => return Err(format!("shortcut store unreadable: {e}")),
        };
        let disk: Disk =
            serde_json::from_slice(&bytes).map_err(|e| format!("shortcut store malformed: {e}"))?;
        if disk.version != SHORTCUTS_VERSION {
            return Err("shortcut store has an unsupported version".into());
        }
        Ok(Self {
            path,
            entries: disk.entries,
        })
    }

    pub fn entries(&self) -> &[ShortcutEntry] {
        &self.entries
    }

    pub fn allow(&mut self, name: &str, content_sha256: &str, now_ms: u64) -> Result<(), String> {
        validate_name(name)?;
        validate_sha256(content_sha256)?;
        let prev = self.entries.clone();
        self.entries.retain(|e| e.name != name);
        self.entries.push(ShortcutEntry {
            name: name.to_string(),
            content_sha256: content_sha256.to_string(),
            pinned_at_ms: now_ms,
            revoked: false,
            revoked_at_ms: None,
            revoked_reason: None,
        });
        self.entries.sort_by(|a, b| a.name.cmp(&b.name));
        self.save_or_rollback(prev)
    }

    pub fn revoke(&mut self, name: &str, reason: &str, now_ms: u64) -> Result<bool, String> {
        if !self.entries.iter().any(|e| e.name == name) {
            return Ok(false);
        }
        let prev = self.entries.clone();
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.name == name)
            .expect("entry exists");
        entry.revoked = true;
        entry.revoked_at_ms = Some(now_ms);
        entry.revoked_reason = Some(reason.to_string());
        self.save_or_rollback(prev)?;
        Ok(true)
    }

    /// Verifies that `name` is allowlisted, unrevoked, and matches `live_sha256`.
    /// If `live_sha256` differs from the pinned hash, automatically revokes on disk and refuses.
    pub fn verify_or_revoke(
        &mut self,
        name: &str,
        live_sha256: &str,
        now_ms: u64,
    ) -> Result<(), String> {
        validate_name(name)?;
        validate_sha256(live_sha256)?;
        let Some(idx) = self.entries.iter().position(|e| e.name == name) else {
            return Err(HandsRefusalCode::PermissionDenied
                .format(&format!("shortcut `{name}` is not on the owner allowlist")));
        };
        if self.entries[idx].revoked {
            let why = self.entries[idx]
                .revoked_reason
                .as_deref()
                .unwrap_or("revoked");
            return Err(HandsRefusalCode::ShortcutRevoked.format(&format!(
                "shortcut `{name}` is revoked ({why}); re-allow it after reviewing changes"
            )));
        }
        if self.entries[idx].content_sha256 != live_sha256 {
            let prev = self.entries.clone();
            self.entries[idx].revoked = true;
            self.entries[idx].revoked_at_ms = Some(now_ms);
            self.entries[idx].revoked_reason = Some("content_changed".into());
            self.save_or_rollback(prev)?;
            return Err(HandsRefusalCode::ShortcutRevoked.format(&format!(
                "shortcut `{name}` content hash changed; revoked automatically"
            )));
        }
        Ok(())
    }

    /// Reconciles live hashes returned by `shortcut_list`, revoking any edited shortcuts.
    pub fn sync_live_hashes(
        &mut self,
        live: &[(String, String)],
        now_ms: u64,
    ) -> Result<Vec<String>, String> {
        let prev = self.entries.clone();
        let mut revoked_names = Vec::new();
        for (name, sha) in live {
            if let Some(entry) = self.entries.iter_mut().find(|e| e.name == *name)
                && !entry.revoked
                && entry.content_sha256 != *sha
            {
                entry.revoked = true;
                entry.revoked_at_ms = Some(now_ms);
                entry.revoked_reason = Some("content_changed".into());
                revoked_names.push(name.clone());
            }
        }
        if !revoked_names.is_empty() {
            self.save_or_rollback(prev)?;
        }
        Ok(revoked_names)
    }

    fn save_or_rollback(&mut self, prev: Vec<ShortcutEntry>) -> Result<(), String> {
        let disk = Disk {
            version: SHORTCUTS_VERSION,
            entries: self.entries.clone(),
        };
        let bytes = serde_json::to_vec(&disk).map_err(|e| e.to_string())?;
        if let Err(e) = crate::store::write_capped(&self.path, &bytes, crate::store::READ_MAX) {
            self.entries = prev;
            return Err(e);
        }
        Ok(())
    }
}
