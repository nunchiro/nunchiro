//! Declarative bot template bundles, pure-data validator, deterministic content hashing, and one-card owner install.
pub mod apply;
pub mod catalog;
pub(crate) mod dispatch;
pub mod export;
pub mod import;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_catalog_verification;
#[cfg(test)]
mod tests_groups;
#[cfg(test)]
mod tests_import_export;
#[cfg(test)]
mod tests_security;
mod validate;

pub use catalog::list_info as catalog_info;
pub use validate::{check, check_bundle};

use crate::caps::{Reach, WebReach};
use crate::schedule::triggers::GithubEvent;
use crate::team::Level;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use validate::{check_dir_allowed, check_path_allowed};

/// Maximum `soul.md` size in bytes (16 KiB).
pub const SOUL_MAX: usize = 16 * 1024;
pub(super) const MANIFEST_MAX: usize = 64 * 1024;
pub(super) const BUNDLE_MAX_BYTES: usize = 512 * 1024;
pub(super) const BUNDLE_MAX_FILES: usize = 32;
/// Hard ceiling on total directory entries visited before sorting, bounding memory on huge folders.
const BUNDLE_MAX_ENTRIES: usize = BUNDLE_MAX_FILES + 16;
pub(super) const KEY_MAX: usize = 40;
pub(super) const BOT_NAME_MAX: usize = 40;
pub(super) const BOT_JOB_MAX: usize = 2000;
pub(super) const BOT_DESC_MAX: usize = 300;
pub(super) const LABEL_MAX: usize = 80;
pub(super) const TASK_MAX: usize = 4000;
pub(super) const PRECHECK_MAX: usize = 256;
pub(super) const ROUTINES_MAX: usize = 8;
pub(super) const TRIGGERS_MAX: usize = 4;
pub(super) const SKILLS_MAX: usize = 8;
pub(super) const NEEDS_MAX: usize = 16;

fn default_soul_path() -> String {
    "soul.md".into()
}

/// The subject of a template: one closed word each. Bundles and waiting install cards may still hold an older word;
/// one that says nothing about the subject reads as `Work` (an export wrote `daily` for every Home bot).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TemplateGroup {
    #[serde(alias = "meta", alias = "daily", alias = "specialist")]
    Work,
    #[serde(alias = "coding")]
    Code,
    Content,
    Research,
    Life,
    Money,
}

/// The word of the older five, for all that an older core may read: a stored install card and a written bot.toml.
pub(crate) fn old_group_word<S: serde::Serializer>(
    g: &TemplateGroup,
    s: S,
) -> Result<S::Ok, S::Error> {
    s.serialize_str(match g {
        TemplateGroup::Code => "coding",
        TemplateGroup::Research => "research",
        _ => "daily",
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SeatHint {
    #[default]
    None,
    Chief,
    Lead,
}

impl SeatHint {
    pub fn as_str(self) -> Option<&'static str> {
        match self {
            SeatHint::None => None,
            SeatHint::Chief => Some("chief"),
            SeatHint::Lead => Some("lead"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum WebSpec {
    #[default]
    None,
    Sealed,
    Named,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReachSpec {
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub web: WebSpec,
    #[serde(default)]
    pub hands: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct BotSpec {
    pub key: String,
    /// An export and a made-up import manifest keep an older word: an older core reads the first and gets the same
    /// hash for the second.
    #[serde(serialize_with = "old_group_word")]
    pub group: TemplateGroup,
    /// The install sheet offers the project in front first, not Home. Never read from the group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_in_project: bool,
    pub name: String,
    pub job: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub seat: SeatHint,
    #[serde(default)]
    pub level: Option<Level>,
    #[serde(default = "default_soul_path")]
    pub soul: String,
    #[serde(default)]
    pub reach: ReachSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RoutineSpec {
    pub label: String,
    pub when: String,
    pub task: String,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub precheck: Option<String>,
    #[serde(default)]
    pub level: Option<Level>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TriggerSourceSpec {
    Cli,
    Github,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct TriggerSpec {
    pub name: String,
    pub on: TriggerSourceSpec,
    #[serde(default)]
    pub event: Option<GithubEvent>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    pub task: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SkillSpec {
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct NeedsSpec {
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Typed `[grants]` declaration in a template manifest (free-text `[needs] bridges` is gone).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct GrantsSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home_connectors: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_mcp: Option<crate::api::NativeMcp>,
}

impl GrantsSpec {
    pub fn is_empty(&self) -> bool {
        self.mcp.is_empty() && !self.home_connectors && self.native_mcp.is_none()
    }

    pub fn to_bot_grants(&self) -> crate::team::grants::BotGrants {
        crate::team::grants::BotGrants {
            mcp: self.mcp.clone(),
            home_connectors: self.home_connectors,
            native_mcp: self.native_mcp,
        }
    }

    pub fn from_bot_grants(g: crate::team::grants::BotGrants) -> Self {
        Self {
            mcp: g.mcp,
            home_connectors: g.home_connectors,
            native_mcp: g.native_mcp,
        }
    }

    pub fn grants_preview(target: &str) -> Option<GrantsSpec> {
        let bundle = catalog::get(target).or_else(|| Bundle::from_dir(Path::new(target)).ok())?;
        let raw = bundle.files.get("bot.toml")?;
        let text = std::str::from_utf8(raw).ok()?;
        let manifest: Manifest = toml::from_str(text).ok()?;
        (!manifest.grants.is_empty()).then_some(manifest.grants)
    }
}

/// Returns requested `[grants]` from a catalog key or local template directory for CLI preview.
pub fn preview_grants(target: &str) -> Option<GrantsSpec> {
    GrantsSpec::grants_preview(target)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub bot: BotSpec,
    #[serde(default, rename = "routine")]
    pub routines: Vec<RoutineSpec>,
    #[serde(default, rename = "trigger")]
    pub triggers: Vec<TriggerSpec>,
    #[serde(default, rename = "skill")]
    pub skills: Vec<SkillSpec>,
    #[serde(default, skip_serializing_if = "GrantsSpec::is_empty")]
    pub grants: GrantsSpec,
    #[serde(default)]
    pub needs: NeedsSpec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum InstallPartKind {
    Bot,
    Routine,
    Trigger,
    Skill,
    Need,
}

/// One selectable row on the owner Install sheet and Install card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InstallPart {
    pub id: String,
    pub kind: InstallPartKind,
    pub label: String,
    pub detail: String,
    /// Exact verbatim precheck command for built-in catalog routines, if declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precheck: Option<String>,
    /// Routines and triggers default to false; bot and skills default to true.
    pub default_on: bool,
    /// Current selection state shown on the Install card.
    pub checked: bool,
}

/// Full routine details surfaced in the expandable inspect section of InstallSheet and InstallCard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct RoutinePreview {
    pub label: String,
    pub when: String,
    pub task: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precheck: Option<String>,
}

/// Full trigger details surfaced in the expandable inspect section of InstallSheet and InstallCard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TriggerPreview {
    pub name: String,
    pub on: TriggerSourceSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<GithubEvent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub task: String,
}

/// Full skill content preview surfaced in the expandable inspect section of InstallSheet and InstallCard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SkillPreview {
    pub name: String,
    pub content: String,
}

/// Structured consent payload shown verbatim in the expandable "Inspect details" section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct InstallDetails {
    #[serde(default)]
    pub seat: SeatHint,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub soul: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routines: Vec<RoutinePreview>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerPreview>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<SkillPreview>,
    #[serde(default, skip_serializing_if = "GrantsSpec::is_empty")]
    pub grants: GrantsSpec,
}

/// Catalog summary returned to the window gallery and `nunchiro bot templates`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TemplateInfo {
    pub key: String,
    pub group: TemplateGroup,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_in_project: bool,
    pub name: String,
    pub job: String,
    pub description: String,
    pub seat: SeatHint,
    pub reach: ReachSpec,
    pub hash: String,
    pub parts: Vec<InstallPart>,
    #[serde(default)]
    pub details: InstallDetails,
}

/// Pure-data template bundle in memory: relative POSIX paths mapped to raw file bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub files: BTreeMap<String, Vec<u8>>,
}

/// Validated template bundle with canonical SHA-256 content hash, clamped reach, and install parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedTemplate {
    pub manifest: Manifest,
    pub soul: String,
    pub skills: BTreeMap<String, String>,
    pub reach: Reach,
    pub hash: String,
    pub parts: Vec<InstallPart>,
    pub details: InstallDetails,
    pub(crate) is_catalog: bool,
    /// The own group that an imported bot had where it was exported.
    pub(crate) came_from: Option<String>,
}

impl CheckedTemplate {
    pub fn info(&self) -> TemplateInfo {
        let description = if self.manifest.bot.description.is_empty() {
            self.manifest.bot.job.clone()
        } else {
            self.manifest.bot.description.clone()
        };
        TemplateInfo {
            key: self.manifest.bot.key.clone(),
            group: self.manifest.bot.group,
            starts_in_project: self.manifest.bot.starts_in_project,
            name: self.manifest.bot.name.clone(),
            job: self.manifest.bot.job.clone(),
            description,
            seat: self.manifest.bot.seat,
            reach: self.manifest.bot.reach,
            hash: self.hash.clone(),
            parts: self.parts.clone(),
            details: self.details.clone(),
        }
    }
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

fn open_nofollow_nonblock(parent: Option<&OwnedFd>, name: &CStr) -> io::Result<OwnedFd> {
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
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

fn read_dir_entries(
    dir_fd: &OwnedFd,
    entries_seen: &mut usize,
) -> Result<Vec<(CString, String)>, String> {
    let dup_fd = unsafe { libc::fcntl(dir_fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if dup_fd < 0 {
        return Err(format!(
            "template directory unreadable: {}",
            io::Error::last_os_error()
        ));
    }
    let raw_dir = unsafe { libc::fdopendir(dup_fd) };
    if raw_dir.is_null() {
        let err = io::Error::last_os_error();
        unsafe {
            libc::close(dup_fd);
        }
        return Err(format!("template directory unreadable: {err}"));
    }
    let stream = DirStream(raw_dir);
    let mut entries = Vec::new();
    loop {
        let ent = unsafe { libc::readdir(stream.0) };
        if ent.is_null() {
            break;
        }
        let cname = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
        if cname.to_bytes() == b"." || cname.to_bytes() == b".." {
            continue;
        }
        *entries_seen += 1;
        if *entries_seen > BUNDLE_MAX_ENTRIES {
            return Err("template has too many files".into());
        }
        let name = cname
            .to_str()
            .map_err(|_| "template contains non-UTF-8 filename".to_string())?
            .to_string();
        entries.push((cname.to_owned(), name));
    }
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(entries)
}

impl Bundle {
    /// Loads a pure-data template directory via `openat(O_NOFOLLOW | O_NONBLOCK)` and `fstat`,
    /// refusing symlinks, FIFOs, executable files, non-UTF-8 filenames, and oversized bundles.
    pub fn from_dir(root: &Path) -> Result<Self, String> {
        let croot = CString::new(root.as_os_str().as_bytes())
            .map_err(|_| "template directory unreadable: invalid path".to_string())?;
        let root_fd = match open_nofollow_nonblock(None, &croot) {
            Ok(fd) => fd,
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
                return Err(
                    "template contains a symlink; only plain data files are allowed".into(),
                );
            }
            Err(e) => return Err(format!("template directory unreadable: {e}")),
        };
        let root_file = File::from(root_fd);
        let meta = root_file
            .metadata()
            .map_err(|e| format!("template directory unreadable: {e}"))?;
        if !meta.is_dir() {
            return Err("template path is not a directory".into());
        }
        let root_fd = OwnedFd::from(root_file);
        let mut files = BTreeMap::new();
        let mut total = 0usize;
        let mut entries_seen = 0usize;
        walk_dir(&root_fd, "", &mut files, &mut total, &mut entries_seen)?;
        Ok(Self { files })
    }
}

fn walk_dir(
    dir_fd: &OwnedFd,
    prefix: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    total: &mut usize,
    entries_seen: &mut usize,
) -> Result<(), String> {
    let entries = read_dir_entries(dir_fd, entries_seen)?;
    for (cname, name) in entries {
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let entry_fd = match open_nofollow_nonblock(Some(dir_fd), &cname) {
            Ok(fd) => fd,
            Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
                return Err(
                    "template contains a symlink; only plain data files are allowed".into(),
                );
            }
            Err(e) => return Err(format!("template file unreadable: {e}")),
        };
        let file = File::from(entry_fd);
        let meta = file
            .metadata()
            .map_err(|e| format!("template file unreadable: {e}"))?;
        if meta.is_dir() {
            check_dir_allowed(&rel)?;
            let sub_fd = OwnedFd::from(file);
            walk_dir(&sub_fd, &rel, files, total, entries_seen)?;
            continue;
        }
        if !meta.file_type().is_file() {
            return Err(format!("template contains a non-regular file: {rel}"));
        }
        if meta.permissions().mode() & 0o111 != 0 {
            return Err(format!(
                "template contains an executable file ({rel}); scripts are not allowed"
            ));
        }
        check_path_allowed(&rel)?;
        if files.len() >= BUNDLE_MAX_FILES {
            return Err("template has too many files".into());
        }
        let remaining = BUNDLE_MAX_BYTES.saturating_sub(*total);
        if meta.len() > remaining as u64 {
            return Err("template exceeds maximum bundle size".into());
        }
        let mut bytes = Vec::with_capacity((meta.len() as usize).min(remaining));
        file.take((remaining + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("template file unreadable: {e}"))?;
        if bytes.len() > remaining {
            return Err("template exceeds maximum bundle size".into());
        }
        *total += bytes.len();
        files.insert(rel, bytes);
    }
    Ok(())
}

/// Deterministic SHA-256 content hash over all canonicalized bundle paths and bytes.
pub fn hash_bundle(bundle: &Bundle) -> String {
    let mut hasher = Sha256::new();
    for (path, bytes) in &bundle.files {
        hasher.update((path.len() as u64).to_le_bytes());
        hasher.update(path.as_bytes());
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn reach_label(reach: Reach) -> String {
    let web = match reach.web {
        WebReach::None => "no web",
        WebReach::Sealed => "sealed web",
        WebReach::Named(_) => "named web",
    };
    let priv_word = if reach.private { "private" } else { "standard" };
    if reach.hands {
        format!("{priv_word}, {web}, hands")
    } else {
        format!("{priv_word}, {web}")
    }
}
