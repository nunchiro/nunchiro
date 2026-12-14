//! Per-bot `grants.json` sidecar stored under `<home>/team/<bot-id>/grants.json`.
//!
//! Kept outside `team/bots.rs` (`bots.json` is `deny_unknown_fields` v1) so older builds remain
//! byte-compatible. Reads use `O_NOFOLLOW | O_NONBLOCK` and a strict byte cap, failing closed on
//! symlinks, non-regular files, unknown fields, or corrupt JSON.
use crate::api::NativeMcp;
use crate::store;
use crate::team::{Team, face::validate_bot_id, reach as bot_reach};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub(crate) const GRANTS_FILE: &str = "grants.json";
const GRANTS_VERSION: u32 = 1;
const GRANTS_MAX_BYTES: usize = 8192;
pub const GRANTS_MCP_MAX: usize = 16;
const MIGRATION_MARKER: &str = ".grants-migrated-v1";

/// Typed per-bot launch grants persisted in `<home>/team/<bot-id>/grants.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BotGrants {
    /// Sealed MCP server names explicitly granted to this bot (intersected with verified sealed
    /// servers at launch).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp: Vec<String>,
    /// Explicit opt-in for legacy Claude Mail/Calendar cloud connectors on private Home seats.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home_connectors: bool,
    /// Optional explicit override for runtime native MCP (`inherit` | `off`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_mcp: Option<NativeMcp>,
}

impl BotGrants {
    pub fn is_empty(&self) -> bool {
        self.mcp.is_empty() && !self.home_connectors && self.native_mcp.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredGrants {
    v: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mcp: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    home_connectors: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_mcp: Option<NativeMcp>,
}

/// Validates a sealed MCP server name (`[A-Za-z0-9_-]`, 1..=64 bytes).
pub fn valid_mcp_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Validates `grants` before persisting or accepting from a template manifest.
pub fn validate(grants: &BotGrants) -> Result<(), String> {
    if grants.mcp.len() > GRANTS_MCP_MAX {
        return Err(format!(
            "bot grants declare too many MCP servers (limit {GRANTS_MCP_MAX})"
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for name in &grants.mcp {
        if !valid_mcp_name(name) {
            return Err(format!("bot grants MCP server name invalid: {name}"));
        }
        if !seen.insert(name.as_str()) {
            return Err(format!("bot grants declare duplicate MCP server: {name}"));
        }
    }
    Ok(())
}

impl TryFrom<StoredGrants> for BotGrants {
    type Error = String;

    fn try_from(s: StoredGrants) -> Result<Self, Self::Error> {
        if s.v != GRANTS_VERSION {
            return Err(format!("unsupported bot grants version: {}", s.v));
        }
        let grants = BotGrants {
            mcp: s.mcp,
            home_connectors: s.home_connectors,
            native_mcp: s.native_mcp,
        };
        validate(&grants)?;
        Ok(grants)
    }
}

pub fn path(home: &Path, bot_id: &str) -> Result<PathBuf, String> {
    validate_bot_id(bot_id)?;
    Ok(home.join("team").join(bot_id).join(GRANTS_FILE))
}

fn open_dir_nofollow(parent: Option<&OwnedFd>, name: &Path) -> io::Result<OwnedFd> {
    let cname = CString::new(name.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;
    let flags =
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    let fd = unsafe {
        match parent {
            Some(dir) => libc::openat(dir.as_raw_fd(), cname.as_ptr(), flags),
            None => libc::open(cname.as_ptr(), flags),
        }
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn open_file_nofollow(parent: &OwnedFd, name: &str) -> io::Result<File> {
    let cname = CString::new(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid file name"))?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    let fd = unsafe { libc::openat(parent.as_raw_fd(), cname.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn ensure_real_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "bot grants folder is a symlink or file: {}",
            path.display()
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => store::private_dir(path),
        Err(e) => Err(format!("bot grants folder unreadable: {e}")),
    }
}

/// Persists `grants` atomically into `<home>/team/<bot-id>/grants.json` without touching `bots.json`.
pub fn save(home: &Path, bot_id: &str, grants: &BotGrants) -> Result<(), String> {
    validate_bot_id(bot_id)?;
    validate(grants)?;
    let team_dir = home.join("team");
    ensure_real_dir(&team_dir)?;
    let bot_dir = team_dir.join(bot_id);
    ensure_real_dir(&bot_dir)?;
    let _bot_fd = open_dir_nofollow(None, &team_dir)
        .and_then(|t| open_dir_nofollow(Some(&t), Path::new(bot_id)))
        .map_err(|e| format!("bot grants folder unsafe: {e}"))?;
    let file_path = bot_dir.join(GRANTS_FILE);
    if let Ok(m) = fs::symlink_metadata(&file_path)
        && !m.file_type().is_file()
    {
        return Err("bot grants sidecar is a symlink or non-regular file".into());
    }
    let stored = StoredGrants {
        v: GRANTS_VERSION,
        mcp: grants.mcp.clone(),
        home_connectors: grants.home_connectors,
        native_mcp: grants.native_mcp,
    };
    let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
    store::atomic_write(&file_path, &bytes)
}

/// Loads `<home>/team/<bot-id>/grants.json` using `O_NOFOLLOW | O_NONBLOCK` and a strict byte cap.
/// Returns `Ok(None)` when absent, and `Err` (fail-closed) if tampered, symlinked, oversized, or corrupt.
pub fn load(home: &Path, bot_id: &str) -> Result<Option<BotGrants>, String> {
    validate_bot_id(bot_id)?;
    let team_dir = home.join("team");
    let team_fd = match open_dir_nofollow(None, &team_dir) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("bot grants folder unreadable: {e}")),
    };
    let bot_fd = match open_dir_nofollow(Some(&team_fd), Path::new(bot_id)) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("bot grants folder unreadable: {e}")),
    };
    let file = match open_file_nofollow(&bot_fd, GRANTS_FILE) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("bot grants sidecar unreadable: {e}")),
    };
    let meta = file
        .metadata()
        .map_err(|e| format!("bot grants sidecar unreadable: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("bot grants sidecar is not a regular file".into());
    }
    if meta.len() > GRANTS_MAX_BYTES as u64 {
        return Err("bot grants sidecar exceeds size limit".into());
    }
    let mut buf = Vec::with_capacity((meta.len() as usize).min(GRANTS_MAX_BYTES));
    file.take((GRANTS_MAX_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("bot grants sidecar unreadable: {e}"))?;
    if buf.len() > GRANTS_MAX_BYTES {
        return Err("bot grants sidecar exceeds size limit".into());
    }
    let stored: StoredGrants =
        serde_json::from_slice(&buf).map_err(|e| format!("bot grants sidecar invalid: {e}"))?;
    BotGrants::try_from(stored).map(Some)
}

/// One-time, idempotent migration from legacy `home.connectors_off` into per-bot `grants.json`.
/// Leaves `home.connectors_off` untouched and readable in `settings.json`, never overwrites an
/// existing `grants.json`, and stamps `.grants-migrated-v1` on first open even when
/// `home.connectors_off` is absent/null so late toggling never retroactively grants `home_connectors`.
pub fn migrate_home_connectors_off(
    home: &Path,
    features: &BTreeMap<String, Value>,
) -> Result<usize, String> {
    let marker = home.join(MIGRATION_MARKER);
    let legacy_marker = home.join("team").join(MIGRATION_MARKER);
    if fs::symlink_metadata(&marker).is_ok() || fs::symlink_metadata(&legacy_marker).is_ok() {
        return Ok(0);
    }
    let Some(raw) = features
        .get(crate::home_lock::CONNECTORS_OFF_KEY)
        .filter(|v| !v.is_null())
    else {
        store::atomic_write(&marker, b"1\n")?;
        return Ok(0);
    };
    let team_dir = home.join("team");
    if !fs::symlink_metadata(&team_dir).is_ok_and(|m| m.file_type().is_dir()) {
        store::atomic_write(&marker, b"1\n")?;
        return Ok(0);
    }
    let connectors_off = raw != &Value::Bool(false);
    let team = Team::open(home);
    let mates = match team.list() {
        Ok(m) => m,
        Err(_) => return Ok(0),
    };
    let mut migrated = 0usize;
    for mate in mates.into_iter().filter(|m| m.project.is_none()) {
        if load(home, &mate.id)?.is_some() {
            continue;
        }
        let non_private = match bot_reach::load(home, &mate.id) {
            Ok(Some(r)) => !r.private,
            Ok(None) => false,
            Err(_) => true, // fail-closed on corrupt/unreadable reach.json
        };
        let grants = if connectors_off || non_private {
            BotGrants {
                mcp: Vec::new(),
                home_connectors: false,
                native_mcp: Some(NativeMcp::Off),
            }
        } else if mate.lead {
            BotGrants {
                mcp: Vec::new(),
                home_connectors: true,
                native_mcp: Some(NativeMcp::Inherit),
            }
        } else {
            BotGrants {
                mcp: Vec::new(),
                home_connectors: false,
                native_mcp: Some(NativeMcp::Off),
            }
        };
        save(home, &mate.id, &grants)?;
        migrated += 1;
    }
    store::atomic_write(&marker, b"1\n")?;
    Ok(migrated)
}
