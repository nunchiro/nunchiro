//! Per-bot skills stored under `<home>/team/<bot-id>/skills/<name>/SKILL.md`.
//!
//! Template-installed skills live inside each bot's own directory so they take effect for that bot's
//! seat (quoted into its brief after verification) and never overwrite the user's global `<home>/skills/`.
use crate::plugins::skills::check_skill;
use crate::store;
use crate::team::Team;
use crate::team::face::validate_bot_id;
use nunchiro_wire::{
    AttachedBotSkill, BotSkillReply, BotSkillReq, DisabledGlobalSkill, LocalSkillCandidate,
    LocalSkillSource, SkillAttachMode,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const SKILLS_DIR: &str = "skills";
const SKILL_FILE: &str = "SKILL.md";
pub const MAX_BOT_SKILLS: usize = 12;
pub const MAX_SKILL_BYTES: usize = 32 * 1024;
const MAX_SCAN_ENTRIES: usize = 200;
const MAX_EXTRA_DEPTH: usize = 8;
const MAX_EXTRA_VISIT: usize = 256;
const MAX_DESCRIPTION_CHARS: usize = 140;
const DISABLED_GLOBAL_DIR: &str = "disabled-global-skills";
const DISABLED_META_FILE: &str = "backup.json";
const DISABLED_ENTRY_NAME: &str = "entry";
const RESERVED_NAMES: &[&str] = &["orchestration", "classic", "nunchiro", "team"];

static SKILL_OP_LOCK: Mutex<()> = Mutex::new(());

fn op_lock() -> Result<MutexGuard<'static, ()>, String> {
    SKILL_OP_LOCK
        .lock()
        .map_err(|_| "bot skill store unavailable".into())
}

pub fn valid_name(name: &str) -> bool {
    !crate::library::plan::reserved(name)
        && !RESERVED_NAMES.contains(&name)
        && crate::approval::valid_name(name)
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
    for name in names.into_iter().take(MAX_SCAN_ENTRIES) {
        if let Some(text) = read_verified_skill(&skills_fd, &name) {
            out.push((name, text));
            if out.len() >= MAX_BOT_SKILLS {
                break;
            }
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

/// Removes `<team_dir>/<bot_id>/skills` without following symlinks and scrubs `bot_id` from
/// `attached_bots` in any disabled global skill backup metadata so backups remain discoverable
/// and restorable after bot deletion.
pub(crate) fn remove_in_team_dir(team_dir: &Path, bot_id: &str) {
    if validate_bot_id(bot_id).is_err() {
        return;
    }
    let skills_root = team_dir.join(bot_id).join(SKILLS_DIR);
    if let Ok(meta) = fs::symlink_metadata(&skills_root)
        && meta.file_type().is_dir()
    {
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
    if let Some(nunchiro_home) = team_dir.parent()
        && let Ok(_lock) = op_lock()
    {
        scrub_bot_from_backups_unlocked(nunchiro_home, bot_id);
    }
}

/// Rolls back a `write_skill` call, restoring prior bytes or removing newly created paths.
pub fn rollback_write(backup: SkillBackup) {
    if let Some(prev) = backup.prev {
        let _ = store::atomic_write(&backup.file_path, &prev);
        return;
    }
    let _ = fs::remove_file(&backup.file_path);
    if backup.created_skill_dir
        && let Some(skill_dir) = backup.file_path.parent()
    {
        let _ = fs::remove_dir(skill_dir);
    }
    if backup.created_skills_root
        && let Some(skills_root) = backup.file_path.parent().and_then(Path::parent)
    {
        let _ = fs::remove_dir(skills_root);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DisabledGlobalBackup {
    version: u32,
    name: String,
    source_kind: LocalSkillSource,
    original_path: PathBuf,
    display_path: String,
    was_symlink: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    symlink_target: Option<PathBuf>,
    #[serde(default)]
    attached_bots: Vec<String>,
    disabled_at_ms: u64,
}

fn is_single_normal_component(name: &str) -> bool {
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn check_valid_skill_name(name: &str) -> Result<(), String> {
    if !valid_name(name) || !is_single_normal_component(name) {
        return Err(format!("invalid skill name: {name}"));
    }
    Ok(())
}

fn ensure_bot_exists(nunchiro_home: &Path, bot_id: &str) -> Result<(), String> {
    validate_bot_id(bot_id)?;
    let list = Team::open(nunchiro_home).list()?;
    if list.iter().any(|t| t.id == bot_id) {
        Ok(())
    } else {
        Err("bot not found".into())
    }
}

fn source_root(nunchiro_home: &Path, user_home: &Path, source: LocalSkillSource) -> PathBuf {
    match source {
        LocalSkillSource::Agents => user_home.join(".agents").join(SKILLS_DIR),
        LocalSkillSource::Claude => user_home.join(".claude").join(SKILLS_DIR),
        LocalSkillSource::Codex => user_home.join(".codex").join(SKILLS_DIR),
        LocalSkillSource::Nunchiro => nunchiro_home.join(SKILLS_DIR),
    }
}

fn display_path_for(
    nunchiro_home: &Path,
    user_home: &Path,
    source: LocalSkillSource,
    name: &str,
) -> String {
    match source {
        LocalSkillSource::Agents => format!("~/.agents/skills/{name}"),
        LocalSkillSource::Claude => format!("~/.claude/skills/{name}"),
        LocalSkillSource::Codex => format!("~/.codex/skills/{name}"),
        LocalSkillSource::Nunchiro => {
            let full = nunchiro_home.join(SKILLS_DIR).join(name);
            if let Ok(rel) = full.strip_prefix(user_home) {
                format!("~/{}", rel.display())
            } else {
                format!("~/.nunchiro/skills/{name}")
            }
        }
    }
}

fn resolve_source_entry(
    nunchiro_home: &Path,
    user_home: &Path,
    source: LocalSkillSource,
    name: &str,
) -> Result<PathBuf, String> {
    check_valid_skill_name(name)?;
    Ok(source_root(nunchiro_home, user_home, source).join(name))
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() <= max_chars {
        return trimmed;
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn unquote_yaml(raw: &str) -> &str {
    let v = raw.trim();
    [('"', '"'), ('\'', '\'')]
        .iter()
        .find_map(|(a, b)| v.strip_prefix(*a)?.strip_suffix(*b))
        .unwrap_or(v)
}

fn extract_description(text: &str) -> String {
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some((front, body)) = rest.split_once("\n---\n")
    {
        let mut lines = front.lines().peekable();
        while let Some(line) = lines.next() {
            if let Some(val) = line.strip_prefix("description:") {
                let first = val.trim();
                let mut collected = String::new();
                if !matches!(first, "" | ">" | "|" | ">-" | "|-") {
                    collected.push_str(unquote_yaml(first));
                }
                while let Some(next) = lines.peek() {
                    if next.starts_with([' ', '\t']) {
                        if !collected.is_empty() {
                            collected.push(' ');
                        }
                        collected.push_str(next.trim());
                        lines.next();
                    } else {
                        break;
                    }
                }
                if !collected.is_empty() {
                    return truncate_chars(&collected, MAX_DESCRIPTION_CHARS);
                }
            }
        }
        return first_body_line(body);
    }
    first_body_line(text)
}

fn first_body_line(body: &str) -> String {
    for line in body.lines() {
        let trimmed = line.trim().trim_start_matches('#').trim();
        if !trimmed.is_empty() && trimmed != "---" {
            return truncate_chars(trimmed, MAX_DESCRIPTION_CHARS);
        }
    }
    String::new()
}

struct ReadLocalSkill {
    bytes: u64,
    description: String,
    text: Option<String>,
    ineligible_reason: Option<String>,
}

fn read_capped_regular_file(skill_file: &Path) -> Result<(Vec<u8>, u64), (u64, String)> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
    let file = opts
        .open(skill_file)
        .map_err(|e| (0, format!("unreadable: {e}")))?;
    let meta = file
        .metadata()
        .map_err(|e| (0, format!("unreadable: {e}")))?;
    if !meta.file_type().is_file() {
        return Err((0, "SKILL.md is not a regular file".into()));
    }
    let bytes = meta.len();
    if bytes > MAX_SKILL_BYTES as u64 {
        return Err((
            bytes,
            format!(
                "too large ({} KiB; max {} KiB)",
                bytes.div_ceil(1024),
                MAX_SKILL_BYTES / 1024
            ),
        ));
    }
    let mut buf = Vec::with_capacity(bytes as usize);
    file.take((MAX_SKILL_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|_| (bytes, "unreadable SKILL.md".into()))?;
    if buf.len() > MAX_SKILL_BYTES {
        return Err((
            buf.len() as u64,
            format!("too large (max {} KiB)", MAX_SKILL_BYTES / 1024),
        ));
    }
    Ok((buf, bytes))
}

/// Reads and validates a local `SKILL.md` safely up to `MAX_SKILL_BYTES` (follows symlinks on read
/// so symlinked user skills work, while refusing non-regular targets, secrets, and invalid skills).
fn read_local_skill(skill_file: &Path, name: &str) -> ReadLocalSkill {
    let (buf, bytes) = match read_capped_regular_file(skill_file) {
        Ok(pair) => pair,
        Err((bytes, reason)) => {
            return ReadLocalSkill {
                bytes,
                description: String::new(),
                text: None,
                ineligible_reason: Some(reason),
            };
        }
    };
    let Ok(text) = String::from_utf8(buf) else {
        return ReadLocalSkill {
            bytes,
            description: String::new(),
            text: None,
            ineligible_reason: Some("SKILL.md is not valid UTF-8".into()),
        };
    };
    if crate::ledger::redact::redact_secrets(&text) != text {
        return ReadLocalSkill {
            bytes,
            description: String::new(),
            text: None,
            ineligible_reason: Some("contains secret or credential".into()),
        };
    }
    let description = extract_description(&text);
    if !valid_name(name) || !is_single_normal_component(name) {
        return ReadLocalSkill {
            bytes,
            description,
            text: None,
            ineligible_reason: Some("invalid skill name".into()),
        };
    }
    if let Err(reason) = check_skill(name, &text) {
        return ReadLocalSkill {
            bytes,
            description,
            text: None,
            ineligible_reason: Some(reason),
        };
    }
    ReadLocalSkill {
        bytes,
        description,
        text: Some(text),
        ineligible_reason: None,
    }
}

/// Counts extra supporting files or folders inside `skill_dir` beyond top-level `SKILL.md`.
/// Resolves `skill_dir` once if symlinked, then traverses with `symlink_metadata` (never following
/// inner symlinks), bounded depth, visited `(dev, ino)` deduplication, and bounded visit count.
fn count_extra_files(skill_dir: &Path) -> Result<u32, String> {
    let root = fs::canonicalize(skill_dir)
        .map_err(|e| format!("could not resolve local skill directory: {e}"))?;
    let root_meta =
        fs::metadata(&root).map_err(|e| format!("could not inspect local skill directory: {e}"))?;
    if !root_meta.is_dir() {
        return Err("local skill is not a readable directory".into());
    }

    let mut visited_dirs: HashSet<(u64, u64)> = HashSet::new();
    visited_dirs.insert((root_meta.dev(), root_meta.ino()));
    let mut stack: Vec<(PathBuf, usize)> = vec![(root, 0)];
    let mut extra: u32 = 0;
    let mut seen: usize = 0;

    while let Some((dir, depth)) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => {
                if depth == 0 {
                    return Err("could not read local skill directory".into());
                }
                extra = extra.saturating_add(1);
                continue;
            }
        };
        let mut had_child = false;
        for entry in entries {
            seen += 1;
            if seen > MAX_EXTRA_VISIT {
                return Ok(extra.max(1));
            }
            let Ok(entry) = entry else {
                extra = extra.saturating_add(1);
                continue;
            };
            let file_name = entry.file_name();
            if file_name == ".DS_Store" || (depth == 0 && file_name == SKILL_FILE) {
                continue;
            }
            had_child = true;
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                extra = extra.saturating_add(1);
                continue;
            };
            if meta.file_type().is_dir() {
                if depth >= MAX_EXTRA_DEPTH {
                    extra = extra.saturating_add(1);
                    continue;
                }
                if visited_dirs.insert((meta.dev(), meta.ino())) {
                    stack.push((path, depth + 1));
                } else {
                    extra = extra.saturating_add(1);
                }
            } else {
                extra = extra.saturating_add(1);
            }
        }
        if depth > 0 && !had_child {
            extra = extra.saturating_add(1);
        }
    }
    Ok(extra)
}

/// Scans whitelisted local user skill roots (`~/.agents/skills`, `~/.claude/skills`,
/// `~/.codex/skills`, and `<nunchiro_home>/skills`) and reports eligibility per skill.
pub fn scan_local_skills(
    nunchiro_home: &Path,
    user_home: &Path,
    bot_id: Option<&str>,
) -> Result<Vec<LocalSkillCandidate>, String> {
    if let Some(id) = bot_id {
        ensure_bot_exists(nunchiro_home, id)?;
    }
    let team_dir = nunchiro_home.join("team");
    let mut out = Vec::new();
    for &source in LocalSkillSource::ALL {
        let root = source_root(nunchiro_home, user_home, source);
        let root_ok = if source == LocalSkillSource::Nunchiro {
            fs::symlink_metadata(&root).is_ok_and(|m| m.file_type().is_dir())
        } else {
            fs::metadata(&root).is_ok_and(|m| m.is_dir())
        };
        if !root_ok {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .take(MAX_SCAN_ENTRIES)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort();
        for name in names {
            let entry_path = root.join(&name);
            let Ok(sym_meta) = fs::symlink_metadata(&entry_path) else {
                continue;
            };
            let is_symlink = sym_meta.file_type().is_symlink();
            if !fs::metadata(&entry_path).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            let skill_file = entry_path.join(SKILL_FILE);
            if fs::metadata(&skill_file).is_err() {
                continue;
            }
            let read = read_local_skill(&skill_file, &name);
            let (extra_files_count, ineligible_reason) = match count_extra_files(&entry_path) {
                Ok(n) => (n, read.ineligible_reason),
                Err(reason) => (0, read.ineligible_reason.or(Some(reason))),
            };
            let already_attached =
                bot_id.is_some_and(|id| valid_name(&name) && has_bot_skill(&team_dir, id, &name));
            out.push(LocalSkillCandidate {
                display_path: display_path_for(nunchiro_home, user_home, source, &name),
                name,
                source_kind: source,
                bytes: read.bytes,
                description: read.description,
                is_symlink,
                already_attached,
                extra_files_count,
                ineligible_reason,
            });
        }
    }
    out.sort_by(|a, b| a.source_kind.cmp(&b.source_kind).then(a.name.cmp(&b.name)));
    Ok(out)
}

fn backup_dir_path(nunchiro_home: &Path, source: LocalSkillSource, name: &str) -> PathBuf {
    nunchiro_home
        .join(DISABLED_GLOBAL_DIR)
        .join(source.as_str())
        .join(name)
}

fn read_backup_at(
    nunchiro_home: &Path,
    source: LocalSkillSource,
    name: &str,
) -> Option<DisabledGlobalBackup> {
    if !valid_name(name) || !is_single_normal_component(name) {
        return None;
    }
    let root = nunchiro_home.join(DISABLED_GLOBAL_DIR);
    let root_fd = open_dir_nofollow(None, &root).ok()?;
    let src_fd = open_dir_nofollow(Some(&root_fd), Path::new(source.as_str())).ok()?;
    let dir_fd = open_dir_nofollow(Some(&src_fd), Path::new(name)).ok()?;
    let mut file = open_file_nofollow(&dir_fd, DISABLED_META_FILE).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() > 16 * 1024 {
        return None;
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn symlink_already_at_dest(
    nunchiro_home: &Path,
    user_home: &Path,
    backup: &DisabledGlobalBackup,
) -> bool {
    let Some(ref target) = backup.symlink_target else {
        return false;
    };
    let Ok(dest) = resolve_source_entry(nunchiro_home, user_home, backup.source_kind, &backup.name)
    else {
        return false;
    };
    fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_symlink())
        && fs::read_link(&dest).ok().as_deref() == Some(target.as_path())
}

fn backup_is_active(
    nunchiro_home: &Path,
    user_home: Option<&Path>,
    backup: &DisabledGlobalBackup,
) -> bool {
    if !valid_name(&backup.name) || !is_single_normal_component(&backup.name) {
        return false;
    }
    if backup.was_symlink {
        if backup.symlink_target.is_none() {
            return false;
        }
        if let Some(uh) = user_home
            && symlink_already_at_dest(nunchiro_home, uh, backup)
        {
            return false;
        }
        true
    } else {
        let entry = backup_dir_path(nunchiro_home, backup.source_kind, &backup.name)
            .join(DISABLED_ENTRY_NAME);
        fs::symlink_metadata(&entry).is_ok()
    }
}

fn remove_stale_backup_dir(nunchiro_home: &Path, source: LocalSkillSource, name: &str) {
    let disabled_root = nunchiro_home.join(DISABLED_GLOBAL_DIR);
    let source_dir = disabled_root.join(source.as_str());
    let backup_dir = source_dir.join(name);
    if check_real_dir_if_exists(&disabled_root).is_err()
        || check_real_dir_if_exists(&source_dir).is_err()
        || check_real_dir_if_exists(&backup_dir).is_err()
    {
        return;
    }
    let meta_path = backup_dir.join(DISABLED_META_FILE);
    if fs::symlink_metadata(&meta_path).is_ok_and(|m| m.file_type().is_file()) {
        let _ = fs::remove_file(&meta_path);
    }
    let _ = fs::remove_dir(&backup_dir);
    let _ = fs::remove_dir(&source_dir);
    let _ = fs::remove_dir(&disabled_root);
}

fn clear_stale_backup_slot_if_safe(
    nunchiro_home: &Path,
    user_home: &Path,
    source: LocalSkillSource,
    name: &str,
) {
    let backup_dir = backup_dir_path(nunchiro_home, source, name);
    if fs::symlink_metadata(&backup_dir).is_err() {
        return;
    }
    let stale = match read_backup_at(nunchiro_home, source, name) {
        Some(backup) => !backup_is_active(nunchiro_home, Some(user_home), &backup),
        None => {
            let meta_absent = matches!(
                fs::symlink_metadata(backup_dir.join(DISABLED_META_FILE)),
                Err(e) if e.kind() == io::ErrorKind::NotFound
            );
            let entry_absent = matches!(
                fs::symlink_metadata(backup_dir.join(DISABLED_ENTRY_NAME)),
                Err(e) if e.kind() == io::ErrorKind::NotFound
            );
            meta_absent && entry_absent
        }
    };
    if stale {
        remove_stale_backup_dir(nunchiro_home, source, name);
    }
}

fn load_all_backups(nunchiro_home: &Path, user_home: Option<&Path>) -> Vec<DisabledGlobalBackup> {
    let root = nunchiro_home.join(DISABLED_GLOBAL_DIR);
    let Ok(meta) = fs::symlink_metadata(&root) else {
        return vec![];
    };
    if !meta.file_type().is_dir() {
        return vec![];
    }
    let mut out = Vec::new();
    for &source in LocalSkillSource::ALL {
        let src_dir = root.join(source.as_str());
        let Ok(m) = fs::symlink_metadata(&src_dir) else {
            continue;
        };
        if !m.file_type().is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&src_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if let Some(backup) = read_backup_at(nunchiro_home, source, &name)
                && backup.source_kind == source
                && backup.name == name
                && backup_is_active(nunchiro_home, user_home, &backup)
            {
                out.push(backup);
            }
        }
    }
    out.sort_by(|a, b| a.source_kind.cmp(&b.source_kind).then(a.name.cmp(&b.name)));
    out
}

fn disabled_globals_from_backups(backups: &[DisabledGlobalBackup]) -> Vec<DisabledGlobalSkill> {
    backups
        .iter()
        .map(|b| DisabledGlobalSkill {
            source_kind: b.source_kind,
            name: b.name.clone(),
            display_path: b.display_path.clone(),
            attached_bots: b.attached_bots.clone(),
            moved_at_ms: b.disabled_at_ms,
        })
        .collect()
}

fn scrub_bot_from_backups_unlocked(nunchiro_home: &Path, bot_id: &str) {
    let disabled_root = nunchiro_home.join(DISABLED_GLOBAL_DIR);
    if check_real_dir_if_exists(&disabled_root).is_err() {
        return;
    }
    for mut backup in load_all_backups(nunchiro_home, None) {
        if !backup.attached_bots.iter().any(|id| id == bot_id) {
            continue;
        }
        let source_dir = disabled_root.join(backup.source_kind.as_str());
        let backup_dir = source_dir.join(&backup.name);
        if check_real_dir_if_exists(&source_dir).is_err()
            || check_real_dir_if_exists(&backup_dir).is_err()
        {
            continue;
        }
        backup.attached_bots.retain(|id| id != bot_id);
        let meta_path = backup_dir.join(DISABLED_META_FILE);
        if let Ok(bytes) = serde_json::to_vec_pretty(&backup)
            && let Err(e) = store::atomic_write(&meta_path, &bytes)
        {
            eprintln!("bot {bot_id}: backup metadata not updated: {e}");
        }
    }
}

fn find_backup_for_skill(
    backups: &[DisabledGlobalBackup],
    bot_id: &str,
    name: &str,
) -> Option<DisabledGlobalBackup> {
    backups
        .iter()
        .find(|b| b.name == name && b.attached_bots.iter().any(|id| id == bot_id))
        .cloned()
}

fn list_attached_skills_unlocked(
    nunchiro_home: &Path,
    user_home: Option<&Path>,
    bot_id: &str,
) -> Result<(Vec<AttachedBotSkill>, Vec<DisabledGlobalSkill>), String> {
    ensure_bot_exists(nunchiro_home, bot_id)?;
    let skills = load_bot_skills(&nunchiro_home.join("team"), bot_id);
    let backups = load_all_backups(nunchiro_home, user_home);
    let disabled_globals = disabled_globals_from_backups(&backups);
    let attached = skills
        .into_iter()
        .map(|(name, text)| {
            let backup = find_backup_for_skill(&backups, bot_id, &name);
            AttachedBotSkill {
                bytes: text.len() as u64,
                description: extract_description(&text),
                moved_from: backup.as_ref().map(|b| b.source_kind),
                moved_from_path: backup.as_ref().map(|b| b.display_path.clone()),
                can_restore_global: backup.is_some(),
                name,
            }
        })
        .collect();
    Ok((attached, disabled_globals))
}

/// Lists all verified skills attached to `bot_id`, annotated with reversible global-move metadata.
pub fn list_attached_skills(
    nunchiro_home: &Path,
    bot_id: &str,
) -> Result<Vec<AttachedBotSkill>, String> {
    let _lock = op_lock()?;
    list_attached_skills_unlocked(nunchiro_home, None, bot_id).map(|(skills, _)| skills)
}

/// Lists every active disabled global skill backup under `<nunchiro_home>/disabled-global-skills/`.
pub fn list_disabled_global_skills(
    nunchiro_home: &Path,
    user_home: Option<&Path>,
) -> Result<Vec<DisabledGlobalSkill>, String> {
    let _lock = op_lock()?;
    Ok(disabled_globals_from_backups(&load_all_backups(
        nunchiro_home,
        user_home,
    )))
}

/// Runs `read` with the names of the user's skills from `source` that lie with a bot now and can come back to their
/// folder at any time. None moves while it runs, so the names and what `read` finds in that folder belong together.
pub(crate) fn with_moved_names<T>(
    nunchiro_home: &Path,
    source: LocalSkillSource,
    read: impl FnOnce(Vec<String>) -> Result<T, String>,
) -> Result<T, String> {
    let _lock = op_lock()?;
    let backups = load_all_backups(nunchiro_home, None).into_iter();
    let names = backups.filter(|b| b.source_kind == source).map(|b| b.name);
    read(names.collect())
}

fn disable_global_entry(
    nunchiro_home: &Path,
    user_home: &Path,
    bot_id: &str,
    source: LocalSkillSource,
    name: &str,
    src_entry: &Path,
    src_meta: &fs::Metadata,
) -> Result<(), String> {
    let disabled_root = nunchiro_home.join(DISABLED_GLOBAL_DIR);
    check_real_dir_if_exists(&disabled_root)?;
    let source_dir = disabled_root.join(source.as_str());
    check_real_dir_if_exists(&source_dir)?;
    let backup_dir = source_dir.join(name);
    clear_stale_backup_slot_if_safe(nunchiro_home, user_home, source, name);
    if fs::symlink_metadata(&backup_dir).is_ok() {
        return Err("global backup already exists for this skill".into());
    }
    let was_symlink = src_meta.file_type().is_symlink();
    let symlink_target = if was_symlink {
        Some(
            fs::read_link(src_entry)
                .map_err(|e| format!("could not read local skill symlink: {e}"))?,
        )
    } else if !src_meta.file_type().is_dir() {
        return Err("local skill entry is neither a directory nor a symlink".into());
    } else {
        None
    };
    store::private_dir(&disabled_root)?;
    store::private_dir(&source_dir)?;
    store::private_dir(&backup_dir)?;
    let meta = DisabledGlobalBackup {
        version: 1,
        name: name.to_string(),
        source_kind: source,
        original_path: src_entry.to_path_buf(),
        display_path: display_path_for(nunchiro_home, user_home, source, name),
        was_symlink,
        symlink_target,
        attached_bots: vec![bot_id.to_string()],
        disabled_at_ms: crate::queue::now_ms(),
    };
    let meta_bytes = serde_json::to_vec_pretty(&meta)
        .map_err(|e| format!("could not serialize skill backup: {e}"))?;
    let meta_path = backup_dir.join(DISABLED_META_FILE);
    if let Err(e) = store::atomic_write(&meta_path, &meta_bytes) {
        let _ = fs::remove_dir(&backup_dir);
        return Err(e);
    }
    let moved = if was_symlink {
        fs::remove_file(src_entry).map_err(|e| format!("could not disable global symlink: {e}"))
    } else {
        fs::rename(src_entry, backup_dir.join(DISABLED_ENTRY_NAME))
            .map_err(|e| format!("could not move global skill to backup: {e}"))
    };
    if let Err(e) = moved {
        let _ = fs::remove_file(&meta_path);
        let _ = fs::remove_dir(&backup_dir);
        return Err(e);
    }
    Ok(())
}

/// Attaches a validated local skill from a whitelisted root to `bot_id`, either copying or moving
/// it out of the global skill folder into a reversible backup.
pub fn attach_local_skill(
    nunchiro_home: &Path,
    user_home: &Path,
    bot_id: &str,
    source: LocalSkillSource,
    name: &str,
    mode: SkillAttachMode,
) -> Result<Vec<AttachedBotSkill>, String> {
    let _lock = op_lock()?;
    attach_local_skill_unlocked(nunchiro_home, user_home, bot_id, source, name, mode)
        .map(|(skills, _)| skills)
}

fn attach_local_skill_unlocked(
    nunchiro_home: &Path,
    user_home: &Path,
    bot_id: &str,
    source: LocalSkillSource,
    name: &str,
    mode: SkillAttachMode,
) -> Result<(Vec<AttachedBotSkill>, Vec<DisabledGlobalSkill>), String> {
    ensure_bot_exists(nunchiro_home, bot_id)?;
    let src_entry = resolve_source_entry(nunchiro_home, user_home, source, name)?;
    let team_dir = nunchiro_home.join("team");
    if !has_bot_skill(&team_dir, bot_id, name)
        && list_bot_skill_names(&team_dir, bot_id).len() >= MAX_BOT_SKILLS
    {
        return Err(format!(
            "bot already has the maximum of {MAX_BOT_SKILLS} skills"
        ));
    }
    let src_meta =
        fs::symlink_metadata(&src_entry).map_err(|_| format!("local skill not found: {name}"))?;
    if !fs::metadata(&src_entry).is_ok_and(|m| m.is_dir()) {
        return Err(format!("local skill is not a readable directory: {name}"));
    }
    let read = read_local_skill(&src_entry.join(SKILL_FILE), name);
    let text = match read.text {
        Some(t) => t,
        None => {
            return Err(read
                .ineligible_reason
                .unwrap_or_else(|| "skill is not eligible".into()));
        }
    };
    if mode == SkillAttachMode::MoveGlobal {
        let extra_files = count_extra_files(&src_entry)?;
        if extra_files > 0 {
            let noun = if extra_files == 1 {
                "file or folder"
            } else {
                "files or folders"
            };
            return Err(format!(
                "cannot move multi-file skill ({extra_files} supporting {noun} beyond SKILL.md); moving multi-file skills is not supported yet so supporting files are never stranded — use Copy only instead"
            ));
        }
        clear_stale_backup_slot_if_safe(nunchiro_home, user_home, source, name);
        if fs::symlink_metadata(backup_dir_path(nunchiro_home, source, name)).is_ok() {
            return Err("global backup already exists for this skill".into());
        }
    }
    let written = write_skill(nunchiro_home, bot_id, name, &text)?;
    if mode == SkillAttachMode::MoveGlobal
        && let Err(e) = disable_global_entry(
            nunchiro_home,
            user_home,
            bot_id,
            source,
            name,
            &src_entry,
            &src_meta,
        )
    {
        rollback_write(written);
        return Err(e);
    }
    list_attached_skills_unlocked(nunchiro_home, Some(user_home), bot_id)
}

fn verify_removable_skill_nofollow(
    nunchiro_home: &Path,
    bot_id: &str,
    name: &str,
) -> Result<(), String> {
    check_target(nunchiro_home, bot_id, name)?;
    let team_dir = nunchiro_home.join("team");
    let skills_fd = open_skills_root_fd(&team_dir, bot_id)
        .ok_or_else(|| format!("skill is not attached to this bot: {name}"))?;
    let dir_fd = open_dir_nofollow(Some(&skills_fd), Path::new(name))
        .map_err(|_| format!("skill is not attached to this bot: {name}"))?;
    let file = open_file_nofollow(&dir_fd, SKILL_FILE)
        .map_err(|_| format!("skill file not found: {name}"))?;
    if !file
        .metadata()
        .map_err(|e| format!("skill file unreadable: {e}"))?
        .file_type()
        .is_file()
    {
        return Err("skill file is not a regular file".into());
    }
    Ok(())
}

fn remove_single_skill_nofollow(
    nunchiro_home: &Path,
    bot_id: &str,
    name: &str,
) -> Result<(), String> {
    check_target(nunchiro_home, bot_id, name)?;
    let team_dir = nunchiro_home.join("team");
    let skills_fd = open_skills_root_fd(&team_dir, bot_id)
        .ok_or_else(|| format!("skill is not attached to this bot: {name}"))?;
    let dir_fd = open_dir_nofollow(Some(&skills_fd), Path::new(name))
        .map_err(|_| format!("skill is not attached to this bot: {name}"))?;
    let file = open_file_nofollow(&dir_fd, SKILL_FILE)
        .map_err(|_| format!("skill file not found: {name}"))?;
    if !file
        .metadata()
        .map_err(|e| format!("skill file unreadable: {e}"))?
        .file_type()
        .is_file()
    {
        return Err("skill file is not a regular file".into());
    }
    drop(file);
    let cfile = CString::new(SKILL_FILE).map_err(|_| "invalid skill file".to_string())?;
    if unsafe { libc::unlinkat(dir_fd.as_raw_fd(), cfile.as_ptr(), 0) } != 0 {
        return Err(format!(
            "could not remove skill file: {}",
            io::Error::last_os_error()
        ));
    }
    drop(dir_fd);
    let cname = CString::new(name).map_err(|_| "invalid skill name".to_string())?;
    let _ = unsafe { libc::unlinkat(skills_fd.as_raw_fd(), cname.as_ptr(), libc::AT_REMOVEDIR) };
    drop(skills_fd);
    let _ = fs::remove_dir(team_dir.join(bot_id).join(SKILLS_DIR));
    Ok(())
}

fn restore_global_unlocked(
    nunchiro_home: &Path,
    user_home: &Path,
    source: LocalSkillSource,
    name: &str,
) -> Result<String, String> {
    check_valid_skill_name(name)?;
    let disabled_root = nunchiro_home.join(DISABLED_GLOBAL_DIR);
    check_real_dir_if_exists(&disabled_root)?;
    let source_dir = disabled_root.join(source.as_str());
    check_real_dir_if_exists(&source_dir)?;
    let backup_dir = source_dir.join(name);
    check_real_dir_if_exists(&backup_dir)?;
    let backup = read_backup_at(nunchiro_home, source, name)
        .ok_or_else(|| format!("no disabled global backup found for skill {name}"))?;
    if backup.source_kind != source || backup.name != name {
        return Err("disabled global backup metadata mismatch".into());
    }
    let dest = resolve_source_entry(nunchiro_home, user_home, source, name)?;
    if backup.was_symlink {
        if symlink_already_at_dest(nunchiro_home, user_home, &backup) {
            remove_stale_backup_dir(nunchiro_home, source, name);
            return Ok(backup.display_path);
        }
    } else {
        let entry = backup_dir.join(DISABLED_ENTRY_NAME);
        if fs::symlink_metadata(&entry).is_err() {
            if fs::symlink_metadata(&dest).is_ok() {
                remove_stale_backup_dir(nunchiro_home, source, name);
                return Ok(backup.display_path);
            }
            return Err("disabled global skill backup directory is missing".into());
        }
    }
    if fs::symlink_metadata(&dest).is_ok() {
        return Err("global skill already exists at destination; refusing to overwrite".into());
    }
    if let Some(parent) = dest.parent()
        && fs::metadata(parent).is_err()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not recreate global skills folder: {e}"))?;
    }
    if backup.was_symlink {
        let target = backup
            .symlink_target
            .as_ref()
            .ok_or_else(|| "backup metadata missing symlink target".to_string())?;
        std::os::unix::fs::symlink(target, &dest)
            .map_err(|e| format!("could not restore global skill symlink: {e}"))?;
    } else {
        let entry = backup_dir.join(DISABLED_ENTRY_NAME);
        fs::rename(&entry, &dest)
            .map_err(|e| format!("could not restore global skill directory: {e}"))?;
    }
    let _ = fs::remove_file(backup_dir.join(DISABLED_META_FILE));
    let _ = fs::remove_dir(&backup_dir);
    let _ = fs::remove_dir(&source_dir);
    let _ = fs::remove_dir(&disabled_root);
    Ok(backup.display_path)
}

/// Removes an attached skill from `bot_id` without following symlinks, optionally restoring its
/// disabled global backup.
pub fn remove_bot_skill(
    nunchiro_home: &Path,
    user_home: &Path,
    bot_id: &str,
    name: &str,
    restore_global: bool,
) -> Result<Vec<AttachedBotSkill>, String> {
    let _lock = op_lock()?;
    remove_bot_skill_unlocked(nunchiro_home, user_home, bot_id, name, restore_global)
        .map(|(skills, _)| skills)
}

fn remove_bot_skill_unlocked(
    nunchiro_home: &Path,
    user_home: &Path,
    bot_id: &str,
    name: &str,
    restore_global: bool,
) -> Result<(Vec<AttachedBotSkill>, Vec<DisabledGlobalSkill>), String> {
    ensure_bot_exists(nunchiro_home, bot_id)?;
    check_valid_skill_name(name)?;
    verify_removable_skill_nofollow(nunchiro_home, bot_id, name)?;

    let backups = load_all_backups(nunchiro_home, Some(user_home));
    let matching_backup = find_backup_for_skill(&backups, bot_id, name);
    let should_restore = restore_global && matching_backup.is_some();

    if should_restore && let Some(ref backup) = matching_backup {
        // Fail closed BEFORE deleting the bot's copy if global restore conflicts or fails.
        restore_global_unlocked(nunchiro_home, user_home, backup.source_kind, name)?;
    }

    remove_single_skill_nofollow(nunchiro_home, bot_id, name)?;

    if !should_restore
        && let Some(mut backup) = matching_backup
        && backup.attached_bots.iter().any(|id| id == bot_id)
    {
        backup.attached_bots.retain(|id| id != bot_id);
        let meta_path =
            backup_dir_path(nunchiro_home, backup.source_kind, name).join(DISABLED_META_FILE);
        if let Ok(bytes) = serde_json::to_vec_pretty(&backup) {
            let _ = store::atomic_write(&meta_path, &bytes);
        }
    }
    list_attached_skills_unlocked(nunchiro_home, Some(user_home), bot_id)
}

/// Result of restoring a disabled global skill backup.
#[derive(Debug, Clone)]
pub struct RestoreGlobalResult {
    pub display_path: String,
    pub skills: Option<Vec<AttachedBotSkill>>,
    pub disabled_globals: Vec<DisabledGlobalSkill>,
}

/// Explicitly restores a disabled global skill backup back to its original global slot.
pub fn restore_global_skill(
    nunchiro_home: &Path,
    user_home: &Path,
    source: LocalSkillSource,
    name: &str,
    bot_id: Option<&str>,
) -> Result<(String, Option<Vec<AttachedBotSkill>>), String> {
    let _lock = op_lock()?;
    restore_global_skill_unlocked(nunchiro_home, user_home, source, name, bot_id)
        .map(|res| (res.display_path, res.skills))
}

fn restore_global_skill_unlocked(
    nunchiro_home: &Path,
    user_home: &Path,
    source: LocalSkillSource,
    name: &str,
    bot_id: Option<&str>,
) -> Result<RestoreGlobalResult, String> {
    if let Some(id) = bot_id {
        ensure_bot_exists(nunchiro_home, id)?;
    }
    let display_path = restore_global_unlocked(nunchiro_home, user_home, source, name)?;
    match bot_id {
        Some(id) => {
            let (skills, disabled_globals) =
                list_attached_skills_unlocked(nunchiro_home, Some(user_home), id)?;
            Ok(RestoreGlobalResult {
                display_path,
                skills: Some(skills),
                disabled_globals,
            })
        }
        None => {
            let disabled_globals =
                disabled_globals_from_backups(&load_all_backups(nunchiro_home, Some(user_home)));
            Ok(RestoreGlobalResult {
                display_path,
                skills: None,
                disabled_globals,
            })
        }
    }
}

/// Dispatches an owner-authorized `BotSkillReq` with an explicit `user_home` (used by tests).
pub fn handle_request(
    nunchiro_home: &Path,
    user_home: &Path,
    req: BotSkillReq,
) -> Result<BotSkillReply, String> {
    match req {
        BotSkillReq::BotSkillsList { bot_id } => {
            let _lock = op_lock()?;
            let (skills, disabled_globals) =
                list_attached_skills_unlocked(nunchiro_home, Some(user_home), &bot_id)?;
            Ok(BotSkillReply::BotSkills {
                bot_id,
                skills,
                max_skills: MAX_BOT_SKILLS,
                disabled_globals,
            })
        }
        BotSkillReq::BotLocalSkillsScan { bot_id } => {
            let skills = scan_local_skills(nunchiro_home, user_home, bot_id.as_deref())?;
            let disabled_globals = list_disabled_global_skills(nunchiro_home, Some(user_home))?;
            Ok(BotSkillReply::BotLocalSkills {
                skills,
                disabled_globals,
            })
        }
        BotSkillReq::BotSkillAttach {
            bot_id,
            source_kind,
            name,
            mode,
        } => {
            let _lock = op_lock()?;
            let (skills, disabled_globals) = attach_local_skill_unlocked(
                nunchiro_home,
                user_home,
                &bot_id,
                source_kind,
                &name,
                mode,
            )?;
            Ok(BotSkillReply::BotSkills {
                bot_id,
                skills,
                max_skills: MAX_BOT_SKILLS,
                disabled_globals,
            })
        }
        BotSkillReq::BotSkillRemove {
            bot_id,
            name,
            restore_global,
        } => {
            let _lock = op_lock()?;
            let (skills, disabled_globals) = remove_bot_skill_unlocked(
                nunchiro_home,
                user_home,
                &bot_id,
                &name,
                restore_global,
            )?;
            Ok(BotSkillReply::BotSkills {
                bot_id,
                skills,
                max_skills: MAX_BOT_SKILLS,
                disabled_globals,
            })
        }
        BotSkillReq::BotSkillRestoreGlobal {
            source_kind,
            name,
            bot_id,
        } => {
            let _lock = op_lock()?;
            let restored = restore_global_skill_unlocked(
                nunchiro_home,
                user_home,
                source_kind,
                &name,
                bot_id.as_deref(),
            )?;
            Ok(BotSkillReply::BotSkillRestored {
                source_kind,
                name,
                restored_path: restored.display_path,
                skills: restored.skills,
                disabled_globals: restored.disabled_globals,
            })
        }
    }
}

/// Dispatches an owner-authorized `BotSkillReq` using the process's `$HOME`.
pub fn handle_owner_request(
    nunchiro_home: &Path,
    req: BotSkillReq,
) -> Result<BotSkillReply, String> {
    let user_home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_string())?;
    handle_request(nunchiro_home, &user_home, req)
}

#[cfg(test)]
#[path = "bot_skills_tests.rs"]
mod tests;
