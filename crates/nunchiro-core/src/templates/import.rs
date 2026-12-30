//! Inert `SOUL.md`-only importer: reads only `<dir>/SOUL.md` via `openat(O_NOFOLLOW | O_NONBLOCK | O_NOCTTY)`
//! and records every other entry name (never opening non-directories) as dropped.
use super::{
    BOT_NAME_MAX, BotSpec, Bundle, CheckedTemplate, GrantsSpec, KEY_MAX, Manifest, NeedsSpec,
    ReachSpec, SOUL_MAX, SeatHint, TemplateGroup,
};
use crate::board::rights::hidden;
use crate::team::{Level, group::strict, groups};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Maximum dropped entry names returned before appending `"and N more"`.
pub const IMPORT_DROPPED_CAP: usize = 64;
const IMPORT_MAX_DEPTH: usize = 8;
const IMPORT_MAX_SCAN: usize = 4096;

/// Result of loading an inert `SOUL.md`-only import folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedDir {
    pub bundle: Bundle,
    pub dropped: Vec<String>,
    pub(crate) group: Option<GroupFile>,
}

/// `group.json` beside the `SOUL.md` of an export: the exact built-in group, which `bot.toml` holds in an older word only,
/// and the name of the own one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupFile {
    pub v: u32,
    pub group: TemplateGroup,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
}
pub(crate) const GROUP_FILE: &str = "group.json";
const GROUP_FILE_MAX: u64 = 1024;

/// Opened as `SOUL.md` is. A file that is wrong in any way is one more entry that is left out.
fn read_group(root_fd: &OwnedFd) -> Option<GroupFile> {
    let name = CString::new(GROUP_FILE).ok()?;
    let file = File::from(open_nofollow(Some(root_fd), &name, false).ok()?);
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.nlink() != 1 || meta.len() > GROUP_FILE_MAX {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(GROUP_FILE_MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > GROUP_FILE_MAX {
        return None;
    }
    let mut read: GroupFile = strict(&bytes)?;
    let own = read.own.map(|name| groups::clean_name(&name));
    read.own = own.transpose().ok()?;
    (read.v == 1).then_some(read)
}

/// The import with its group: the exact built-in one for the bot, and the name of the own one, which the Bot part of the
/// card says. The hash covers the file, so a yes stands only for what was shown.
pub(crate) fn with_group(mut checked: CheckedTemplate, file: Option<GroupFile>) -> CheckedTemplate {
    let Some(file) = file else {
        return checked;
    };
    let bytes = serde_json::to_vec(&file).unwrap_or_default();
    let shown = BTreeMap::from([
        ("bundle".to_string(), checked.hash.clone().into_bytes()),
        (GROUP_FILE.to_string(), bytes),
    ]);
    checked.hash = super::hash_bundle(&Bundle { files: shown });
    checked.manifest.bot.group = file.group;
    if let Some(name) = &file.own
        && let Some(bot) = checked.parts.iter_mut().find(|p| p.id == "bot")
    {
        bot.detail
            .push_str(&format!("; came from the group {name}"));
    }
    checked.came_from = file.own;
    checked
}

struct DirStream(*mut libc::DIR);

impl Drop for DirStream {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                libc::closedir(self.0);
            }
        }
    }
}

fn open_nofollow(parent: Option<&OwnedFd>, name: &CStr, dir_only: bool) -> io::Result<OwnedFd> {
    let mut flags =
        libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOCTTY;
    if dir_only {
        flags |= libc::O_DIRECTORY;
    }
    let fd = unsafe {
        match parent {
            Some(dir) => libc::openat(dir.as_raw_fd(), name.as_ptr(), flags),
            None => libc::open(name.as_ptr(), flags),
        }
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn stat_at(dir_fd: &OwnedFd, name: &CStr) -> Option<libc::stat> {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::fstatat(
            dir_fd.as_raw_fd(),
            name.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    (rc == 0).then_some(st)
}

#[allow(clippy::unnecessary_cast)]
fn dev_ino(st: &libc::stat) -> (u64, u64) {
    (st.st_dev as u64, st.st_ino as u64)
}

fn sanitize_entry_name(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .chars()
        .map(|c| {
            if c.is_control() || hidden(c) || !crate::delivery::shown(c) {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// Sanitizes an arbitrary folder or bot name into a valid template `bot.key` (`[a-z0-9-]`, max 40).
pub(crate) fn sanitize_key(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            out.push(lower);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > KEY_MAX {
        out.truncate(KEY_MAX);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "imported-bot".into()
    } else {
        out
    }
}

fn display_name_from_key(key: &str) -> String {
    let mut name = String::new();
    for word in key.split('-').filter(|w| !w.is_empty()) {
        if !name.is_empty() {
            name.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            name.push(first.to_ascii_uppercase());
            name.push_str(chars.as_str());
        }
    }
    if name.chars().count() > BOT_NAME_MAX {
        name = name
            .chars()
            .take(BOT_NAME_MAX)
            .collect::<String>()
            .trim_end()
            .to_string();
    }
    if name.is_empty() {
        "Imported Bot".into()
    } else {
        name
    }
}

fn read_soul_only(root_fd: &OwnedFd) -> Result<(Vec<u8>, (u64, u64)), String> {
    let csoul = CString::new("SOUL.md").expect("static filename");
    let fd = match open_nofollow(Some(root_fd), &csoul, false) {
        Ok(fd) => fd,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err("import folder must contain SOUL.md".into());
        }
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err("SOUL.md cannot be a symlink".into());
        }
        Err(e) => return Err(format!("import SOUL.md unreadable: {e}")),
    };
    let file = File::from(fd);
    let meta = file
        .metadata()
        .map_err(|e| format!("import SOUL.md unreadable: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("SOUL.md must be a plain file".into());
    }
    if meta.nlink() != 1 {
        return Err("SOUL.md cannot be a hard link".into());
    }
    if meta.len() > SOUL_MAX as u64 {
        return Err("SOUL.md exceeds 16 KiB limit".into());
    }
    let soul_id = (meta.dev(), meta.ino());
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(SOUL_MAX));
    file.take((SOUL_MAX + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("import SOUL.md unreadable: {e}"))?;
    if bytes.len() > SOUL_MAX {
        return Err("SOUL.md exceeds 16 KiB limit".into());
    }
    Ok((bytes, soul_id))
}

/// The entries of a folder from its start: the copy of the descriptor shares its place with each other one.
fn entries_of(dir_fd: &OwnedFd) -> Result<DirStream, String> {
    let dup_fd = unsafe { libc::fcntl(dir_fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if dup_fd < 0 {
        return Err(format!(
            "import directory unreadable: {}",
            io::Error::last_os_error()
        ));
    }
    let raw_dir = unsafe { libc::fdopendir(dup_fd) };
    if raw_dir.is_null() {
        let err = io::Error::last_os_error();
        unsafe {
            libc::close(dup_fd);
        }
        return Err(format!("import directory unreadable: {err}"));
    }
    unsafe { libc::rewinddir(raw_dir) };
    Ok(DirStream(raw_dir))
}

/// Whether the folder has an entry of exactly this name: a volume can open "group.json" for a file with another spelling.
fn has_entry(dir_fd: &OwnedFd, name: &str) -> bool {
    let Ok(stream) = entries_of(dir_fd) else {
        return false;
    };
    loop {
        let ent = unsafe { libc::readdir(stream.0) };
        if ent.is_null() {
            return false;
        }
        if unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) }.to_bytes() == name.as_bytes() {
            return true;
        }
    }
}

fn scan_dropped(
    dir_fd: &OwnedFd,
    prefix: &str,
    depth: usize,
    soul_id: (u64, u64),
    entries: &mut Vec<String>,
    left: &mut usize,
    overflowed: &mut bool,
) -> Result<(), String> {
    let stream = entries_of(dir_fd)?;
    let mut subdirs: Vec<(CString, String)> = Vec::new();
    loop {
        let ent = unsafe { libc::readdir(stream.0) };
        if ent.is_null() {
            break;
        }
        let cname = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
        let raw = cname.to_bytes();
        if raw == b"." || raw == b".." {
            continue;
        }
        let mut st_cache: Option<Option<libc::stat>> = None;
        let d_type = unsafe { (*ent).d_type };
        let is_dir = match d_type {
            libc::DT_DIR => true,
            libc::DT_UNKNOWN => st_cache
                .get_or_insert_with(|| stat_at(dir_fd, cname))
                .as_ref()
                .is_some_and(|st| (st.st_mode & libc::S_IFMT) == libc::S_IFDIR),
            _ => false,
        };
        if prefix.is_empty()
            && !is_dir
            && st_cache
                .get_or_insert_with(|| stat_at(dir_fd, cname))
                .as_ref()
                .is_some_and(|st| dev_ino(st) == soul_id)
        {
            continue;
        }
        if *left == 0 {
            *overflowed = true;
            break;
        }
        *left -= 1;
        let clean = sanitize_entry_name(raw);
        let rel = if prefix.is_empty() {
            clean
        } else {
            format!("{prefix}/{clean}")
        };
        if is_dir {
            entries.push(format!("{rel}/"));
            if depth < IMPORT_MAX_DEPTH {
                subdirs.push((cname.to_owned(), rel));
            }
        } else {
            entries.push(rel);
        }
    }
    drop(stream);
    subdirs.sort_by(|a, b| a.1.cmp(&b.1));
    for (cname, rel) in subdirs {
        if *overflowed {
            break;
        }
        if let Ok(sub_fd) = open_nofollow(Some(dir_fd), &cname, true) {
            let _ = scan_dropped(&sub_fd, &rel, depth + 1, soul_id, entries, left, overflowed);
        }
    }
    Ok(())
}

/// Reads `<root>/SOUL.md` ONLY, lists every other entry as dropped (capped at 64 + `"and N more"`),
/// and constructs an inert in-memory `Bundle` with `seat = "none"`, `level = "standard"`, and zero reach.
pub fn load_dir(root: &Path) -> Result<ImportedDir, String> {
    load_dir_within(root, IMPORT_MAX_SCAN)
}

/// `load_dir` that lists at most `max` entries.
pub(super) fn load_dir_within(root: &Path, max: usize) -> Result<ImportedDir, String> {
    let croot = CString::new(root.as_os_str().as_bytes())
        .map_err(|_| "import directory unreadable: invalid path".to_string())?;
    let root_fd = match open_nofollow(None, &croot, true) {
        Ok(fd) => fd,
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err("import folder cannot be a symlink".into());
        }
        Err(e) if e.raw_os_error() == Some(libc::ENOTDIR) => {
            return Err("import path is not a directory".into());
        }
        Err(e) => return Err(format!("import directory unreadable: {e}")),
    };
    let (soul_bytes, soul_id) = read_soul_only(&root_fd)?;
    let mut dropped = Vec::new();
    let mut left = max;
    let mut overflowed = false;
    scan_dropped(
        &root_fd,
        "",
        0,
        soul_id,
        &mut dropped,
        &mut left,
        &mut overflowed,
    )?;
    // Apart from the scan, which ends at its limit.
    let group = read_group(&root_fd).filter(|_| has_entry(&root_fd, GROUP_FILE));
    if group.is_some() {
        dropped.retain(|name| name != GROUP_FILE);
    }
    dropped.sort();
    if dropped.len() > IMPORT_DROPPED_CAP {
        let extra = dropped.len() - IMPORT_DROPPED_CAP;
        dropped.truncate(IMPORT_DROPPED_CAP);
        if overflowed {
            dropped.push(format!("and {extra}+ more"));
        } else {
            dropped.push(format!("and {extra} more"));
        }
    } else if overflowed {
        dropped.push("and more".into());
    }

    let folder_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("imported-bot");
    let key = sanitize_key(folder_name);
    let name = display_name_from_key(&key);
    let manifest = Manifest {
        bot: BotSpec {
            key,
            group: TemplateGroup::Work,
            starts_in_project: false,
            name,
            job: "Imported bot (SOUL.md only)".into(),
            description: String::new(),
            seat: SeatHint::None,
            level: Some(Level::Standard),
            soul: "soul.md".into(),
            reach: ReachSpec::default(),
        },
        routines: Vec::new(),
        triggers: Vec::new(),
        skills: Vec::new(),
        grants: GrantsSpec::default(),
        needs: NeedsSpec::default(),
    };
    let toml_text =
        toml::to_string(&manifest).map_err(|e| format!("failed to build import manifest: {e}"))?;
    let mut files = BTreeMap::new();
    files.insert("bot.toml".into(), toml_text.into_bytes());
    files.insert("soul.md".into(), soul_bytes);
    Ok(ImportedDir {
        bundle: Bundle { files },
        dropped,
        group,
    })
}
