//! Bounded inert snapshots. Copy ordinary files only and strip executable bits.
use super::{
    MAX_BUNDLE_DEPTH, MAX_BUNDLE_FILE_BYTES, MAX_BUNDLE_FILES, MAX_SKILL_MD_BYTES, SKILL_MD_NAME,
    is_safe_rel_path, plan,
};
use crate::store;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
};

pub(super) const INVALID: &str = "skill_scope_invalid: cannot verify skill bundle";
#[derive(Default)]
pub(super) struct Snapshot {
    files: BTreeMap<String, Vec<u8>>,
    findings: BTreeSet<String>,
    entries: usize,
    bytes: usize,
}
impl Snapshot {
    pub fn read(root: &Path) -> Result<Self, String> {
        let mut snap = Self::default();
        snap.walk(root, root, 0)?;
        if !snap.files.contains_key(SKILL_MD_NAME) {
            return Err(INVALID.into());
        }
        Ok(snap)
    }
    pub fn checked(root: &Path, name: &str) -> Result<Self, String> {
        let snapshot = Self::read(root)?;
        let text = std::str::from_utf8(&snapshot.files[SKILL_MD_NAME]).map_err(|_| INVALID)?;
        crate::plugins::skills::check_skill(name, text).map_err(|_| INVALID)?;
        Ok(snapshot)
    }
    fn walk(&mut self, root: &Path, dir: &Path, depth: usize) -> Result<(), String> {
        if depth > MAX_BUNDLE_DEPTH || !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(INVALID.into());
        }
        for child in fs::read_dir(dir).map_err(|_| INVALID)? {
            self.entries += 1;
            if self.entries > MAX_BUNDLE_FILES * 2 {
                return Err(INVALID.into());
            }
            let path = child.map_err(|_| INVALID)?.path();
            let rel = path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .ok_or(INVALID)?;
            if !is_safe_rel_path(rel) || rel.split('/').any(plan::reserved) {
                return Err(INVALID.into());
            }
            let meta = path.symlink_metadata().map_err(|_| INVALID)?;
            if meta.is_dir() {
                self.walk(root, &path, depth + 1)?;
                continue;
            }
            if !meta.is_file() || meta.nlink() != 1 || self.files.len() >= MAX_BUNDLE_FILES {
                return Err(INVALID.into());
            }
            let cap = if rel == SKILL_MD_NAME {
                MAX_SKILL_MD_BYTES
            } else {
                MAX_BUNDLE_FILE_BYTES
            };
            let data = store::read_capped(store::open_regular(&path).map_err(|_| INVALID)?, cap)
                .map_err(|_| INVALID)?;
            if rel == SKILL_MD_NAME && data.contains(&0) {
                return Err(INVALID.into());
            }
            self.bytes += data.len();
            if self.bytes > 16 * 1024 * 1024 {
                return Err(INVALID.into());
            }
            self.inspect(rel, &data, meta.mode() & 0o111 != 0);
            self.files.insert(rel.into(), data);
        }
        Ok(())
    }
    fn inspect(&mut self, rel: &str, bytes: &[u8], executable: bool) {
        let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
        let path = rel.to_ascii_lowercase();
        if executable
            || text.starts_with("#!")
            || path.contains("hook")
            || [".sh", ".py", ".js", ".command"]
                .iter()
                .any(|ext| path.ends_with(ext))
        {
            self.findings.insert("script".into());
        }
        for (key, words) in [
            ("shell", &["/bin/", "bash", "sudo ", "eval ", "$("][..]),
            ("network", &["http:", "https:", "curl ", "wget ", "fetch("]),
            (
                "environment",
                &["getenv", "process.env", "$home", "_key", "_token"],
            ),
        ] {
            if words.iter().any(|w| text.contains(w)) {
                self.findings.insert(key.into());
            }
        }
    }
    pub fn findings(&self) -> Vec<String> {
        self.findings.iter().cloned().collect()
    }
    pub fn write(&self, dir: &Path) -> Result<(), String> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|_| INVALID)?;
        for (rel, data) in &self.files {
            let path = dir.join(rel);
            store::private_dir(path.parent().ok_or(INVALID)?)?;
            store::atomic_write(&path, data)?;
        }
        Ok(())
    }
}
