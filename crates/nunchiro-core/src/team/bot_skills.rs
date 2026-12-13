//! Per-bot skills stored under `<home>/team/<bot-id>/skills/<name>/SKILL.md`.
//!
//! Template-installed skills live inside each bot's own directory so they take effect for that bot's
//! seat (quoted into its brief after verification) and never overwrite the user's global `<home>/skills/`.
use crate::plugins::skills::check_skill;
use crate::store;
use crate::team::face::validate_bot_id;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const SKILLS_DIR: &str = "skills";
const SKILL_FILE: &str = "SKILL.md";
const MAX_BOT_SKILLS: usize = 8;
const MAX_SKILL_BYTES: usize = 32 * 1024;
const RESERVED_NAMES: &[&str] = &["orchestration", "classic", "nunchiro", "team"];

pub fn valid_name(name: &str) -> bool {
    !RESERVED_NAMES.contains(&name) && crate::approval::valid_name(name)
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

fn check_real_dir_if_exists(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_dir() => Ok(()),
        Ok(_) => Err("skill folder is a symlink or file".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("skill folder unreadable: {e}")),
    }
}

/// Validates that `<home>/team/<bot_id>/skills/<name>/SKILL.md` has no symlinks or non-directory ancestors.
pub fn check_target(home: &Path, bot_id: &str, name: &str) -> Result<(), String> {
    validate_bot_id(bot_id)?;
    if !valid_name(name) {
        return Err(format!("template skill name invalid: {name}"));
    }
    let team_dir = home.join("team");
    check_real_dir_if_exists(&team_dir)?;
    let bot_dir = team_dir.join(bot_id);
    check_real_dir_if_exists(&bot_dir)?;
    let skills_root = bot_dir.join(SKILLS_DIR);
    check_real_dir_if_exists(&skills_root)?;
    let skill_dir = skills_root.join(name);
    check_real_dir_if_exists(&skill_dir)?;
    let skill_file = skill_dir.join(SKILL_FILE);
    match fs::symlink_metadata(&skill_file) {
        Ok(m) if m.file_type().is_file() => Ok(()),
        Ok(_) => Err("skill folder is a symlink or file".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("skill file unreadable: {e}")),
    }
}

/// Backup record returned by `write_skill` so rollback can restore or remove exact created paths.
pub struct SkillBackup {
    pub file_path: PathBuf,
    pub prev: Option<Vec<u8>>,
    pub created_skill_dir: bool,
    pub created_skills_root: bool,
}

/// Safely writes `<home>/team/<bot_id>/skills/<name>/SKILL.md` verifying every ancestor with `O_NOFOLLOW`.
/// Fails closed if an existing `SKILL.md` is unreadable rather than silently overwriting it.
pub fn write_skill(
    home: &Path,
    bot_id: &str,
    name: &str,
    content: &str,
) -> Result<SkillBackup, String> {
    check_target(home, bot_id, name)?;
    let team_dir = home.join("team");
    store::private_dir(&team_dir)?;
    let bot_dir = team_dir.join(bot_id);
    store::private_dir(&bot_dir)?;
    let skills_root = bot_dir.join(SKILLS_DIR);
    let created_skills_root = matches!(
        fs::symlink_metadata(&skills_root),
        Err(e) if e.kind() == io::ErrorKind::NotFound
    );
    store::private_dir(&skills_root)?;
    let skill_dir = skills_root.join(name);
    let created_skill_dir = matches!(
        fs::symlink_metadata(&skill_dir),
        Err(e) if e.kind() == io::ErrorKind::NotFound
    );
    if let Err(e) = store::private_dir(&skill_dir) {
        if created_skills_root {
            let _ = fs::remove_dir(&skills_root);
        }
        return Err(e);
    }

    let cleanup_dirs = || {
        if created_skill_dir {
            let _ = fs::remove_dir(&skill_dir);
        }
        if created_skills_root {
            let _ = fs::remove_dir(&skills_root);
        }
    };

    // Verify full chain with O_NOFOLLOW openat before reading backup or writing.
    let skill_fd = open_dir_nofollow(None, &team_dir)
        .and_then(|t| open_dir_nofollow(Some(&t), Path::new(bot_id)))
        .and_then(|b| open_dir_nofollow(Some(&b), Path::new(SKILLS_DIR)))
        .and_then(|s| open_dir_nofollow(Some(&s), Path::new(name)))
        .map_err(|e| {
            cleanup_dirs();
            format!("skill folder is a symlink or unreadable: {e}")
        })?;

    let prev = match open_file_nofollow(&skill_fd, SKILL_FILE) {
        Ok(file) => {
            let meta = file.metadata().map_err(|e| {
                cleanup_dirs();
                format!("existing skill file unreadable: {e}")
            })?;
            if !meta.file_type().is_file() || meta.len() > MAX_SKILL_BYTES as u64 {
                cleanup_dirs();
                return Err("existing skill file is unsafe or oversized".into());
            }
            let mut buf = Vec::with_capacity(meta.len() as usize);
            file.take((MAX_SKILL_BYTES + 1) as u64)
                .read_to_end(&mut buf)
                .map_err(|e| {
                    cleanup_dirs();
                    format!("existing skill file unreadable: {e}")
                })?;
            if buf.len() > MAX_SKILL_BYTES {
                cleanup_dirs();
                return Err("existing skill file is unsafe or oversized".into());
            }
            Some(buf)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            cleanup_dirs();
            return Err(format!("existing skill file unreadable: {e}"));
        }
    };

    let file_path = skill_dir.join(SKILL_FILE);
    if let Err(e) = store::atomic_write(&file_path, content.as_bytes()) {
        cleanup_dirs();
        return Err(e);
    }

    Ok(SkillBackup {
        file_path,
        prev,
        created_skill_dir,
        created_skills_root,
    })
}

fn read_verified_skill(skills_fd: &OwnedFd, name: &str) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let dir_fd = open_dir_nofollow(Some(skills_fd), Path::new(name)).ok()?;
    let file = open_file_nofollow(&dir_fd, SKILL_FILE).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_SKILL_BYTES as u64 {
        return None;
    }
    let mut buf = Vec::with_capacity(meta.len() as usize);
    if file
        .take((MAX_SKILL_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .is_err()
        || buf.len() > MAX_SKILL_BYTES
    {
        return None;
    }
    let text = String::from_utf8(buf).ok()?;
    if check_skill(name, &text).is_err() {
        return None;
    }
    if crate::ledger::redact::redact_secrets(&text) != text {
        return None;
    }
    Some(text)
}

fn open_skills_root_fd(team_dir: &Path, bot_id: &str) -> Option<OwnedFd> {
    validate_bot_id(bot_id).ok()?;
    let team_fd = open_dir_nofollow(None, team_dir).ok()?;
    let bot_fd = open_dir_nofollow(Some(&team_fd), Path::new(bot_id)).ok()?;
    open_dir_nofollow(Some(&bot_fd), Path::new(SKILLS_DIR)).ok()
}

/// Loads one verified per-bot skill `<team_dir>/<bot_id>/skills/<name>/SKILL.md` without following symlinks.
pub fn load_bot_skill(team_dir: &Path, bot_id: &str, name: &str) -> Option<String> {
    let skills_fd = open_skills_root_fd(team_dir, bot_id)?;
    read_verified_skill(&skills_fd, name)
}

/// True when `name` is a verified per-bot skill belonging to `bot_id`.
pub fn has_bot_skill(team_dir: &Path, bot_id: &str, name: &str) -> bool {
    load_bot_skill(team_dir, bot_id, name).is_some()
}

/// Loads all verified per-bot skills under `<team_dir>/<bot_id>/skills/<name>/SKILL.md`.
pub fn load_bot_skills(team_dir: &Path, bot_id: &str) -> Vec<(String, String)> {
    let Some(skills_fd) = open_skills_root_fd(team_dir, bot_id) else {
        return vec![];
    };
    let skills_root = team_dir.join(bot_id).join(SKILLS_DIR);
    let Ok(entries) = fs::read_dir(&skills_root) else {
        return vec![];
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_name(n))
        .collect();
    names.sort();
    let mut out = Vec::new();
    for name in names.into_iter().take(MAX_BOT_SKILLS) {
        if let Some(text) = read_verified_skill(&skills_fd, &name) {
            out.push((name, text));
        }
    }
    out
}

/// Returns verified per-bot skill names for `bot_id`, sorted.
pub fn list_bot_skill_names(team_dir: &Path, bot_id: &str) -> Vec<String> {
    load_bot_skills(team_dir, bot_id)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// Formats verified per-bot skills as a lean brief index (names only; seat fetches bodies on demand
/// via seat-scoped `nunchiro skill get <name>`).
pub(crate) fn quote_brief(team_dir: &Path, bot_id: &str) -> String {
    let skills = load_bot_skills(team_dir, bot_id);
    if skills.is_empty() {
        return String::new();
    }
    let mut out = String::from("Your skills:\n");
    for (name, _) in skills {
        out.push_str(&format!("- {name} (run `nunchiro skill get {name}`)\n"));
    }
    out
}

/// Removes `<team_dir>/<bot_id>/skills` without following symlinks.
pub(crate) fn remove_in_team_dir(team_dir: &Path, bot_id: &str) {
    if validate_bot_id(bot_id).is_err() {
        return;
    }
    let skills_root = team_dir.join(bot_id).join(SKILLS_DIR);
    let Ok(meta) = fs::symlink_metadata(&skills_root) else {
        return;
    };
    if !meta.file_type().is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(&skills_root) {
        for entry in entries.flatten() {
            let dir = entry.path();
            let Ok(m) = fs::symlink_metadata(&dir) else {
                continue;
            };
            if m.file_type().is_dir() {
                let file = dir.join(SKILL_FILE);
                if fs::symlink_metadata(&file).is_ok()
                    && let Err(e) = fs::remove_file(&file)
                {
                    eprintln!("bot {bot_id}: skill file not removed: {e}");
                }
                if let Err(e) = fs::remove_dir(&dir) {
                    eprintln!("bot {bot_id}: skill dir not removed: {e}");
                }
            }
        }
    }
    if let Err(e) = fs::remove_dir(&skills_root) {
        eprintln!("bot {bot_id}: skills dir not removed: {e}");
    }
}
