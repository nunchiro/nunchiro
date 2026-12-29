//! Read-through multi-file skill root scanner with path, symlink, and size safety guards.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

pub const SKILL_MD_NAME: &str = "SKILL.md";
pub const MAX_SKILL_MD_BYTES: u64 = 256 * 1024;
pub const MAX_BUNDLE_FILE_BYTES: u64 = 1024 * 1024;
pub const MAX_SCAN_ENTRIES_PER_ROOT: usize = 512;
pub const MAX_BUNDLE_FILES: usize = 256;
pub const MAX_BUNDLE_DEPTH: usize = 8;
const MAX_DESCRIPTION_CHARS: usize = 160;
const JUNK_NAMES: &[&str] = &["node_modules", "__pycache__", "target", ".DS_Store"];

/// Origin of a discovered skill, ordered from highest to lowest precedence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillSource {
    Project,
    Nunchiro,
    Agents,
    Claude,
    Codex,
    Antigravity,
}

impl SkillSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Nunchiro => "nunchiro",
            Self::Agents => "agents",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }
}

impl fmt::Display for SkillSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One configured skill root directory to scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRoot {
    pub path: PathBuf,
    pub source: SkillSource,
    /// When `false`, symlinks resolving outside `path` are refused (fail-closed).
    /// When `true` (user-managed external roots), top-level skill directories may symlink
    /// outside `path`, while inner bundle files remain confined to the resolved skill directory.
    pub trusted: bool,
    /// Optional parent boundary: when set, the canonicalized `path` itself must remain strictly
    /// inside the canonicalized `confine_parent` directory (rejects symlinked `.claude/skills`
    /// or `.claude` roots escaping a project directory).
    pub confine_parent: Option<PathBuf>,
}

impl SkillRoot {
    pub fn trusted(path: impl Into<PathBuf>, source: SkillSource) -> Self {
        Self {
            path: path.into(),
            source,
            trusted: true,
            confine_parent: None,
        }
    }

    pub fn untrusted(path: impl Into<PathBuf>, source: SkillSource) -> Self {
        Self {
            path: path.into(),
            source,
            trusted: false,
            confine_parent: None,
        }
    }

    pub fn untrusted_within(
        path: impl Into<PathBuf>,
        source: SkillSource,
        parent: impl Into<PathBuf>,
    ) -> Self {
        Self {
            path: path.into(),
            source,
            trusted: false,
            confine_parent: Some(parent.into()),
        }
    }
}

/// Ordered collection of skill roots scanned in priority order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillRoots {
    pub roots: Vec<SkillRoot>,
}

impl SkillRoots {
    pub fn new(roots: Vec<SkillRoot>) -> Self {
        Self { roots }
    }

    /// Builds the deterministic priority list of skill roots from explicit directories.
    /// Never reads `$HOME` implicitly so tests stay completely isolated.
    pub fn for_paths(
        nunchiro_home: &Path,
        user_home: Option<&Path>,
        project: Option<&Path>,
    ) -> Self {
        let mut roots = Vec::new();
        if let Some(proj) = project {
            roots.push(SkillRoot::untrusted_within(
                proj.join(".claude/skills"),
                SkillSource::Project,
                proj,
            ));
            roots.push(SkillRoot::untrusted_within(
                proj.join(".agents/skills"),
                SkillSource::Project,
                proj,
            ));
            roots.push(SkillRoot::untrusted_within(
                proj.join(".codex/skills"),
                SkillSource::Project,
                proj,
            ));
        }
        roots.push(SkillRoot::untrusted_within(
            nunchiro_home.join("library/vault"),
            SkillSource::Nunchiro,
            nunchiro_home.join("library"),
        ));
        roots.push(SkillRoot::untrusted(
            nunchiro_home.join("library/skills"),
            SkillSource::Nunchiro,
        ));
        if let Some(home) = user_home {
            roots.push(SkillRoot::trusted(
                home.join(".agents/skills"),
                SkillSource::Agents,
            ));
            roots.push(SkillRoot::trusted(
                home.join(".claude/skills"),
                SkillSource::Claude,
            ));
            roots.push(SkillRoot::trusted(
                home.join(".codex/skills"),
                SkillSource::Codex,
            ));
            roots.push(SkillRoot::trusted(
                home.join(".gemini/antigravity/skills"),
                SkillSource::Antigravity,
            ));
            roots.push(SkillRoot::trusted(
                home.join(".gemini/config/skills"),
                SkillSource::Antigravity,
            ));
            roots.push(SkillRoot::trusted(
                home.join(".gemini/skills"),
                SkillSource::Antigravity,
            ));
        }
        Self { roots }
    }

    pub fn agents_roots(&self) -> Vec<&Path> {
        self.roots
            .iter()
            .filter(|r| r.source == SkillSource::Agents)
            .map(|r| r.path.as_path())
            .collect()
    }
}

/// A sibling file inside a multi-file skill bundle (outside `SKILL.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillBundleFile {
    pub rel_path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// One scanned root that holds a skill of a name, with what lies there: another root can hold another text or a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SkillPlace {
    pub folder: PathBuf,
    pub source: PathBuf,
    pub full: bool,
    pub description: String,
}

/// Indexed metadata for one multi-file skill bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillEntry {
    pub name: String,
    pub root_dir: PathBuf,
    // Read-through catalogs may follow trusted directory links. Runtime copies may not.
    #[serde(skip)]
    pub(crate) linked: bool,
    // Every scanned root that holds a skill of this name, this one first: the index keeps one skill for each name.
    #[serde(skip)]
    pub(crate) folders: Vec<SkillPlace>,
    pub skill_md_path: PathBuf,
    pub extra_files: Vec<SkillBundleFile>,
    pub sha256: String,
    pub source_origin: SkillSource,
    pub description: String,
    pub tags: Vec<String>,
    pub size_bytes: u64,
}

impl SkillEntry {
    pub fn file_count(&self) -> usize {
        1 + self.extra_files.len()
    }
}

pub fn is_valid_skill_name(name: &str) -> bool {
    if super::plan::reserved(name) || name.is_empty() || name.len() > 128 {
        return false;
    }
    if name.starts_with('.') || name.starts_with('-') || name.contains("..") {
        return false;
    }
    if JUNK_NAMES.contains(&name) {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel.len() > 512 || rel.contains('\\') || rel.chars().any(char::is_control)
    {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    let mut saw_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let Some(s) = seg.to_str() else {
                    return false;
                };
                if s.is_empty() || s.starts_with('.') || JUNK_NAMES.contains(&s) {
                    return false;
                }
                saw_normal = true;
            }
            _ => return false,
        }
    }
    saw_normal
}

/// Reads a regular file up to `max_bytes`, failing closed on non-regular files, FIFOs, or overflow.
pub fn read_capped_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "{}: exceeds max size ({} bytes > {} bytes)",
            path.display(),
            meta.len(),
            max_bytes
        ));
    }
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "{}: exceeds max size ({max_bytes} bytes)",
            path.display()
        ));
    }
    Ok(buf)
}

/// Scans all roots in priority order and returns deduplicated skills sorted by name.
pub fn scan_roots(roots: &SkillRoots) -> Vec<SkillEntry> {
    let mut by_name: BTreeMap<String, SkillEntry> = BTreeMap::new();
    let mut ordered_roots: Vec<&SkillRoot> = roots.roots.iter().collect();
    ordered_roots.sort_by_key(|r| r.source);

    for root in ordered_roots {
        for entry in scan_single_root(root) {
            if entry
                .root_dir
                .ancestors()
                .any(|p| p.ends_with("library/quarantine"))
            {
                continue;
            }
            if let Some(vault) = entry
                .root_dir
                .parent()
                .filter(|dir| dir.ends_with("library/vault"))
            {
                if root.path.is_symlink()
                    || !vault
                        .parent()
                        .is_some_and(|library| super::vault::valid(library, &entry))
                {
                    continue;
                }
            } else if root.path.ends_with("library/vault") {
                continue;
            }
            let place = SkillPlace {
                folder: root.path.clone(),
                source: entry.root_dir.clone(),
                full: !entry.linked,
                description: entry.description.clone(),
            };
            let first = by_name.entry(entry.name.clone()).or_insert(entry);
            first.folders.push(place);
        }
    }
    by_name.into_values().collect()
}

fn scan_single_root(root: &SkillRoot) -> Vec<SkillEntry> {
    let Ok(canon_root) = fs::canonicalize(&root.path) else {
        return Vec::new();
    };
    if let Some(parent) = &root.confine_parent {
        let Ok(canon_parent) = fs::canonicalize(parent) else {
            return Vec::new();
        };
        if !canon_root.starts_with(&canon_parent) || canon_root == canon_parent {
            return Vec::new();
        }
    }
    let Ok(root_meta) = fs::metadata(&canon_root) else {
        return Vec::new();
    };
    if !root_meta.is_dir() {
        return Vec::new();
    }
    let Ok(dir_entries) = fs::read_dir(&canon_root) else {
        return Vec::new();
    };

    let mut names: Vec<String> = dir_entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_valid_skill_name(n))
        .collect();
    names.sort();
    names.truncate(MAX_SCAN_ENTRIES_PER_ROOT);

    let mut out = Vec::new();
    for name in names {
        let candidate = canon_root.join(&name);
        if let Some(entry) = scan_skill_bundle(&canon_root, &candidate, &name, root) {
            out.push(entry);
        }
    }
    out
}

pub(super) fn scan_skill_bundle(
    canon_root: &Path,
    candidate: &Path,
    name: &str,
    root: &SkillRoot,
) -> Option<SkillEntry> {
    let canon_dir = fs::canonicalize(candidate).ok()?;
    if !root.trusted && !canon_dir.starts_with(canon_root) {
        return None;
    }
    let dir_meta = fs::metadata(&canon_dir).ok()?;
    if !dir_meta.is_dir() {
        return None;
    }

    let skill_md_path = canon_dir.join(SKILL_MD_NAME);
    let canon_md = fs::canonicalize(&skill_md_path).ok()?;
    if !canon_md.starts_with(&canon_dir) {
        return None;
    }
    if !root.trusted && !canon_md.starts_with(canon_root) {
        return None;
    }

    let md_bytes = read_capped_file(&canon_md, MAX_SKILL_MD_BYTES).ok()?;
    let md_text = std::str::from_utf8(&md_bytes).ok()?;
    let normalized = md_text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    if let Some(front) = normalized
        .strip_prefix("---")
        .and_then(|body| body.split_once("\n---").map(|p| p.0))
        && front
            .lines()
            .filter_map(|l| l.trim().strip_prefix("name:"))
            .any(|n| super::plan::reserved(unquote_yaml(n.trim())))
    {
        return None;
    }
    let (description, tags) = parse_frontmatter_meta(md_text);

    let paths = collect_extra_files(&canon_dir, (!root.trusted).then_some(canon_root))?;
    let (sha256, extra_files) = compute_bundle_sha256(&md_bytes, paths)?;
    let size_bytes = md_bytes.len() as u64
        + extra_files
            .iter()
            .fold(0u64, |acc, f| acc.saturating_add(f.size_bytes));

    Some(SkillEntry {
        name: name.to_string(),
        linked: candidate != canon_dir || root.path.is_symlink(),
        folders: Vec::new(),
        root_dir: canon_dir,
        skill_md_path: canon_md,
        extra_files,
        sha256,
        source_origin: root.source,
        description,
        tags,
        size_bytes,
    })
}

fn collect_extra_files(
    canon_dir: &Path,
    confine_root: Option<&Path>,
) -> Option<Vec<(String, PathBuf)>> {
    let root_meta = fs::metadata(canon_dir).ok()?;
    let mut visited_dirs: HashSet<(u64, u64)> = HashSet::new();
    visited_dirs.insert((root_meta.dev(), root_meta.ino()));
    let mut stack: Vec<(PathBuf, usize)> = vec![(canon_dir.to_path_buf(), 0)];
    let mut files = Vec::new();

    while let Some((dir, depth)) = stack.pop() {
        let entries = fs::read_dir(&dir).ok()?;
        let mut child_paths = Vec::new();
        for entry in entries {
            child_paths.push(entry.ok()?.path());
        }
        child_paths.sort();

        for path in child_paths {
            let fname = path.file_name().and_then(|s| s.to_str())?;
            if fname.starts_with('.') || JUNK_NAMES.contains(&fname) {
                continue;
            }
            if depth == 0 && fname == SKILL_MD_NAME {
                continue;
            }
            let canon = fs::canonicalize(&path).ok()?;
            if !canon.starts_with(canon_dir) || confine_root.is_some_and(|r| !canon.starts_with(r))
            {
                return None;
            }
            let meta = fs::metadata(&canon).ok()?;
            if meta.is_dir() {
                if visited_dirs.insert((meta.dev(), meta.ino())) {
                    if depth >= MAX_BUNDLE_DEPTH {
                        return None;
                    }
                    stack.push((canon, depth + 1));
                }
            } else if meta.is_file() {
                if files.len() >= MAX_BUNDLE_FILES {
                    return None;
                }
                let rel = path.strip_prefix(canon_dir).ok()?;
                let rel_str = rel_path_to_posix(rel)?;
                if !is_safe_rel_path(&rel_str) {
                    return None;
                }
                files.push((rel_str, canon));
            } else {
                return None;
            }
        }
    }
    files.sort();
    Some(files)
}

fn rel_path_to_posix(rel: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_str()?.to_string()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One file's part of a bundle's hash.
fn frame(hasher: &mut Sha256, path: &str, bytes: &[u8]) {
    hasher.update((path.len() as u64).to_be_bytes());
    hasher.update(path.as_bytes());
    hasher.update((bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

/// The hash of a bundle from bytes already read: `SKILL.md` first, then its other files in the entry's order.
pub(super) fn sha256_of(files: &[(String, Vec<u8>)]) -> String {
    let mut hasher = Sha256::new();
    for (path, bytes) in files {
        frame(&mut hasher, path, bytes);
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn compute_bundle_sha256(
    md_bytes: &[u8],
    paths: Vec<(String, PathBuf)>,
) -> Option<(String, Vec<SkillBundleFile>)> {
    let mut hasher = Sha256::new();
    frame(&mut hasher, SKILL_MD_NAME, md_bytes);
    let mut files = Vec::new();
    for (rel_path, path) in paths {
        let bytes = read_capped_file(&path, MAX_BUNDLE_FILE_BYTES).ok()?;
        frame(&mut hasher, &rel_path, &bytes);
        files.push(SkillBundleFile {
            rel_path,
            size_bytes: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
        });
    }
    Some((
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        files,
    ))
}

fn parse_frontmatter_meta(raw: &str) -> (String, Vec<String>) {
    let cleaned = raw
        .strip_prefix('\u{feff}')
        .unwrap_or(raw)
        .replace("\r\n", "\n");
    let Some(rest) = cleaned.strip_prefix("---\n") else {
        return (first_body_line(&cleaned), Vec::new());
    };
    let Some((front, body)) = rest
        .split_once("\n---\n")
        .or_else(|| rest.strip_suffix("\n---").map(|f| (f, "")))
    else {
        return (first_body_line(&cleaned), Vec::new());
    };

    let mut description = String::new();
    let mut tags = Vec::new();
    let mut lines = front.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(val) = line.strip_prefix("description:") {
            description = read_yaml_scalar(val, &mut lines);
        } else if let Some(val) = line.strip_prefix("tags:") {
            tags = read_yaml_tags(val, &mut lines);
        }
    }
    if description.is_empty() {
        description = first_body_line(body);
    } else {
        description = sanitize_single_line(&description, MAX_DESCRIPTION_CHARS);
    }
    (description, tags)
}

fn read_yaml_scalar<'a, I: Iterator<Item = &'a str>>(
    first_val: &str,
    lines: &mut std::iter::Peekable<I>,
) -> String {
    let first = first_val.trim();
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
    collected
}

fn read_yaml_tags<'a, I: Iterator<Item = &'a str>>(
    first_val: &str,
    lines: &mut std::iter::Peekable<I>,
) -> Vec<String> {
    let first = first_val.trim();
    let mut tags = Vec::new();
    if let Some(inner) = first.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        for part in inner.split(',') {
            let tag = unquote_yaml(part).trim();
            if !tag.is_empty() {
                tags.push(tag.to_string());
            }
        }
        return tags;
    }
    if !first.is_empty() {
        for part in first.split(',') {
            let tag = unquote_yaml(part).trim();
            if !tag.is_empty() {
                tags.push(tag.to_string());
            }
        }
        return tags;
    }
    while let Some(next) = lines.peek() {
        let trimmed = next.trim();
        if next.starts_with([' ', '\t'])
            && let Some(item) = trimmed.strip_prefix('-')
        {
            let tag = unquote_yaml(item).trim();
            if !tag.is_empty() {
                tags.push(tag.to_string());
            }
            lines.next();
        } else {
            break;
        }
    }
    tags
}

fn unquote_yaml(raw: &str) -> &str {
    let v = raw.trim();
    [('"', '"'), ('\'', '\'')]
        .iter()
        .find_map(|(a, b)| v.strip_prefix(*a)?.strip_suffix(*b))
        .unwrap_or(v)
}

fn first_body_line(body: &str) -> String {
    for line in body.lines() {
        let trimmed = line.trim().trim_start_matches('#').trim();
        if !trimmed.is_empty() && trimmed != "---" {
            return sanitize_single_line(trimmed, MAX_DESCRIPTION_CHARS);
        }
    }
    String::new()
}

pub(crate) fn sanitize_single_line(text: &str, max_chars: usize) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let mut out: String = collapsed
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect();
    out.push('…');
    out
}
