//! Per-bot clamped `Reach` sidecar stored under `<home>/team/<bot-id>/reach.json`.
//!
//! Kept outside `team/bots.rs` (`bots.json`) so older builds remain byte-compatible.
//! Reads use `O_NOFOLLOW | O_NONBLOCK` and a strict byte cap, failing closed on any symlink,
//! non-regular file, or corrupt JSON so a seat never silently widens past its approved reach.
use crate::caps::{Reach, WebReach};
use crate::store;
use crate::team::face::validate_bot_id;
use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const REACH_FILE: &str = "reach.json";
const REACH_VERSION: u32 = 1;
const REACH_MAX_BYTES: usize = 4096;

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredReach {
    v: u32,
    private: bool,
    web: WebReach,
    hands: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    toggle_created: bool,
}

impl From<Reach> for StoredReach {
    fn from(r: Reach) -> Self {
        Self {
            v: REACH_VERSION,
            private: r.private,
            web: r.web,
            hands: r.hands,
            toggle_created: false,
        }
    }
}

impl TryFrom<StoredReach> for Reach {
    type Error = String;

    fn try_from(s: StoredReach) -> Result<Self, Self::Error> {
        if s.v != REACH_VERSION {
            return Err(format!("unsupported bot reach version: {}", s.v));
        }
        Ok(Reach {
            private: s.private,
            web: s.web,
            hands: s.hands,
        })
    }
}

pub fn path(home: &Path, bot_id: &str) -> Result<PathBuf, String> {
    validate_bot_id(bot_id)?;
    Ok(home.join("team").join(bot_id).join(REACH_FILE))
}

fn c_path(path: &Path) -> Result<CString, String> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| "invalid path".into())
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
            "bot reach folder is a symlink or file: {}",
            path.display()
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => store::private_dir(path),
        Err(e) => Err(format!("bot reach folder unreadable: {e}")),
    }
}

fn save_stored(home: &Path, bot_id: &str, stored: StoredReach) -> Result<(), String> {
    validate_bot_id(bot_id)?;
    let team_dir = home.join("team");
    ensure_real_dir(&team_dir)?;
    let bot_dir = team_dir.join(bot_id);
    ensure_real_dir(&bot_dir)?;
    let _bot_fd = open_dir_nofollow(None, &team_dir)
        .and_then(|t| open_dir_nofollow(Some(&t), Path::new(bot_id)))
        .map_err(|e| format!("bot reach folder unsafe: {e}"))?;
    let file_path = bot_dir.join(REACH_FILE);
    if let Ok(m) = fs::symlink_metadata(&file_path)
        && !m.file_type().is_file()
    {
        return Err("bot reach sidecar is a symlink or non-regular file".into());
    }
    let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
    store::atomic_write(&file_path, &bytes)
}

/// Persists the approved, clamped `Reach` for `bot_id` atomically into `<home>/team/<id>/reach.json`.
pub fn save(home: &Path, bot_id: &str, reach: Reach) -> Result<(), String> {
    save_stored(home, bot_id, StoredReach::from(reach))
}

fn load_stored(home: &Path, bot_id: &str) -> Result<Option<StoredReach>, String> {
    validate_bot_id(bot_id)?;
    let team_dir = home.join("team");
    let team_fd = match open_dir_nofollow(None, &team_dir) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("bot reach folder unreadable: {e}")),
    };
    let bot_fd = match open_dir_nofollow(Some(&team_fd), Path::new(bot_id)) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("bot reach folder unreadable: {e}")),
    };
    let file = match open_file_nofollow(&bot_fd, REACH_FILE) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("bot reach sidecar unreadable: {e}")),
    };
    let meta = file
        .metadata()
        .map_err(|e| format!("bot reach sidecar unreadable: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("bot reach sidecar is not a regular file".into());
    }
    if meta.len() > REACH_MAX_BYTES as u64 {
        return Err("bot reach sidecar exceeds size limit".into());
    }
    let mut buf = Vec::with_capacity((meta.len() as usize).min(REACH_MAX_BYTES));
    file.take((REACH_MAX_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("bot reach sidecar unreadable: {e}"))?;
    if buf.len() > REACH_MAX_BYTES {
        return Err("bot reach sidecar exceeds size limit".into());
    }
    let stored: StoredReach =
        serde_json::from_slice(&buf).map_err(|e| format!("bot reach sidecar invalid: {e}"))?;
    if stored.v != REACH_VERSION {
        return Err(format!("unsupported bot reach version: {}", stored.v));
    }
    Ok(Some(stored))
}

/// Loads `<home>/team/<id>/reach.json` using `O_NOFOLLOW | O_NONBLOCK` and a strict size cap.
/// Returns `Ok(None)` when absent, and `Err` (fail-closed) if tampered, symlinked, oversized, or corrupt.
pub fn load(home: &Path, bot_id: &str) -> Result<Option<Reach>, String> {
    load_stored(home, bot_id)?.map(Reach::try_from).transpose()
}

fn remove_file_nofollow(home: &Path, bot_id: &str) -> Result<(), String> {
    validate_bot_id(bot_id)?;
    let team_dir = home.join("team");
    let team_fd = match open_dir_nofollow(None, &team_dir) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("bot reach folder unreadable: {e}")),
    };
    let bot_fd = match open_dir_nofollow(Some(&team_fd), Path::new(bot_id)) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("bot reach folder unreadable: {e}")),
    };
    let cname = CString::new(REACH_FILE).map_err(|_| "invalid file name".to_string())?;
    let rc = unsafe { libc::unlinkat(bot_fd.as_raw_fd(), cname.as_ptr(), 0) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::NotFound {
            return Err(format!("bot reach sidecar not removed: {err}"));
        }
    }
    Ok(())
}

/// Updates only `private` on a bot's persisted `reach.json`, preserving other fields and enforcing
/// the no-private-open-web invariant (`private == true` clears `WebReach::Sealed` to `WebReach::None`).
/// Deletes `reach.json` on disabling `private` ONLY when the sidecar was created by this toggle
/// (`toggle_created == true`) and holds no other grants (`web == WebReach::None && !hands`);
/// install-approved template sidecars stay on disk with `private = false` so their ceiling never widens.
pub fn set_private(home: &Path, bot_id: &str, private: bool) -> Result<Reach, String> {
    let existing = load_stored(home, bot_id)?;
    let mut stored = match existing {
        Some(s) => s,
        None => StoredReach {
            v: REACH_VERSION,
            private: false,
            web: WebReach::None,
            hands: false,
            toggle_created: private,
        },
    };
    stored.private = private;
    if private && stored.web == WebReach::Sealed {
        stored.web = WebReach::None;
    }
    if !stored.private && stored.toggle_created && stored.web == WebReach::None && !stored.hands {
        remove_file_nofollow(home, bot_id)?;
    } else if existing.is_some() || private {
        save_stored(home, bot_id, stored)?;
    }
    Reach::try_from(stored)
}

/// Loads persisted `Reach` sidecars for all listed bots (absent or unreadable sidecars are omitted).
pub fn read_all(home: &Path, bots: &[super::Bot]) -> std::collections::BTreeMap<String, Reach> {
    bots.iter()
        .filter_map(|b| load(home, &b.id).ok().flatten().map(|r| (b.id.clone(), r)))
        .collect()
}

/// Applies the bot's persisted `reach.json` (if any) to a `Launch` before `prepare()`.
/// Always tags `launch.teammate`, and drops owner MCP servers whenever `private == false`.
pub(crate) fn apply_to_launch(
    home: &Path,
    bot_id: &str,
    launch: crate::sessions::Launch,
) -> Result<crate::sessions::Launch, String> {
    let reach = load(home, bot_id)?;
    let mut launch = launch.with_teammate(bot_id);
    if reach.is_some_and(|r| !r.private) {
        launch = launch.without_owner_mcp();
    }
    Ok(launch)
}

fn unlink_quiet(path: &Path, bot_id: &str, label: &str) {
    if let Ok(c) = c_path(path) {
        let rc = unsafe { libc::unlink(c.as_ptr()) };
        if rc != 0 {
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::NotFound {
                eprintln!("bot {bot_id}: {label} not removed: {err}");
            }
        }
    }
}

/// Removes non-memory bot sidecar artifacts (`reach.json`, `grants.json`, `SOUL.md`, `first.json`, `group.json`, `skills/`)
/// during `Team::remove`, preserving `MEMORY.md` so owner notes survive a normal removal.
pub(crate) fn remove_artifacts(team_dir: &Path, bot_id: &str) {
    if validate_bot_id(bot_id).is_err() {
        return;
    }
    let bot_dir = team_dir.join(bot_id);
    unlink_quiet(&bot_dir.join(REACH_FILE), bot_id, REACH_FILE);
    unlink_quiet(
        &bot_dir.join(crate::team::grants::GRANTS_FILE),
        bot_id,
        crate::team::grants::GRANTS_FILE,
    );
    unlink_quiet(&bot_dir.join("delegation.json"), bot_id, "delegation.json");
    unlink_quiet(&bot_dir.join("SOUL.md"), bot_id, "SOUL.md");
    unlink_quiet(&bot_dir.join("first.json"), bot_id, "first.json");
    let group = super::group::FILE;
    unlink_quiet(&bot_dir.join(group), bot_id, group);
    crate::team::bot_skills::remove_in_team_dir(team_dir, bot_id);
}

/// Removes the freshly-created files and the empty bot directory after a rolled-back install, also of a bot that never came
/// into the roster (`Team::remove` does not know it).
pub(crate) fn remove_fresh_bot_dir(home: &Path, bot_id: &str) {
    if validate_bot_id(bot_id).is_err() {
        return;
    }
    // A bot that is still listed keeps its files: without `reach.json` it could reach more.
    let listed = super::Team::open(home).list();
    if !listed.is_ok_and(|all| all.iter().all(|t| t.id != bot_id)) {
        return;
    }
    let bot_dir = home.join("team").join(bot_id);
    remove_artifacts(&home.join("team"), bot_id);
    unlink_quiet(&bot_dir.join("MEMORY.md"), bot_id, "MEMORY.md");
    if let Err(e) = fs::remove_dir(&bot_dir)
        && e.kind() != io::ErrorKind::NotFound
    {
        eprintln!("bot {bot_id}: directory not removed on rollback: {e}");
    }
}
