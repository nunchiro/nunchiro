//! In-memory read-through skill index for listing, lookup, keyword/tag search, and safe file reads.

use crate::library::scan::{
    MAX_BUNDLE_FILE_BYTES, MAX_SKILL_MD_BYTES, SkillEntry, SkillRoots, is_safe_rel_path,
    read_capped_file, scan_roots,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct SkillIndex {
    entries: BTreeMap<String, SkillEntry>,
    agents_roots: Vec<PathBuf>,
}

impl SkillIndex {
    pub fn scan(roots: &SkillRoots) -> Self {
        let entries = scan_roots(roots)
            .into_iter()
            .map(|e| (e.name.clone(), e))
            .collect();
        let agents_roots = roots
            .agents_roots()
            .into_iter()
            .map(PathBuf::from)
            .collect();
        Self {
            entries,
            agents_roots,
        }
    }

    pub fn from_entries(entries: Vec<SkillEntry>) -> Self {
        let mut map = BTreeMap::new();
        for entry in entries {
            map.entry(entry.name.clone()).or_insert(entry);
        }
        Self {
            entries: map,
            agents_roots: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&SkillEntry> {
        self.entries.get(name)
    }

    /// Lists all indexed skills sorted deterministically by name.
    pub fn list(&self) -> Vec<&SkillEntry> {
        self.entries.values().collect()
    }

    /// Lists all indexed skills sorted by source precedence, then name.
    pub fn list_by_priority(&self) -> Vec<&SkillEntry> {
        let mut items: Vec<&SkillEntry> = self.entries.values().collect();
        items.sort_by(|a, b| {
            a.source_origin
                .cmp(&b.source_origin)
                .then_with(|| a.name.cmp(&b.name))
        });
        items
    }

    /// Searches skill names, tags, and descriptions (case-insensitive AND over whitespace terms).
    pub fn find(&self, query: &str, limit: usize) -> Vec<&SkillEntry> {
        if limit == 0 {
            return Vec::new();
        }
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| t.to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if terms.is_empty() {
            return self.list_by_priority().into_iter().take(limit).collect();
        }

        let mut scored: Vec<(u32, &SkillEntry)> = self
            .entries
            .values()
            .filter_map(|entry| score_entry(entry, &terms).map(|s| (s, entry)))
            .collect();
        scored.sort_by(|(sa, ea), (sb, eb)| {
            sb.cmp(sa)
                .then_with(|| ea.source_origin.cmp(&eb.source_origin))
                .then_with(|| ea.name.cmp(&eb.name))
        });
        scored
            .into_iter()
            .take(limit)
            .map(|(_, entry)| entry)
            .collect()
    }

    /// Reads the resolved `SKILL.md` content for `name` (capped fail-closed).
    pub fn read_skill_md(&self, name: &str) -> Result<String, String> {
        let entry = self
            .get(name)
            .ok_or_else(|| format!("unknown skill: {name}"))?;
        let canon = fs::canonicalize(&entry.skill_md_path)
            .map_err(|e| format!("skill {name}: unreadable SKILL.md: {e}"))?;
        if !canon.starts_with(&entry.root_dir) {
            return Err(format!("skill {name}: SKILL.md escapes bundle root"));
        }
        let bytes = read_capped_file(&canon, MAX_SKILL_MD_BYTES)?;
        String::from_utf8(bytes).map_err(|_| format!("skill {name}: SKILL.md is not valid UTF-8"))
    }

    /// Reads a sibling file (`references/...`, `scripts/...`, etc.) inside `name`'s bundle.
    pub fn read_bundle_file(&self, name: &str, rel_path: &str) -> Result<String, String> {
        if !is_safe_rel_path(rel_path) {
            return Err(format!("invalid bundle file path: {rel_path}"));
        }
        let entry = self
            .get(name)
            .ok_or_else(|| format!("unknown skill: {name}"))?;
        let candidate = entry.root_dir.join(rel_path);
        let canon = fs::canonicalize(&candidate)
            .map_err(|e| format!("skill {name}: file {rel_path} unreadable: {e}"))?;
        if !canon.starts_with(&entry.root_dir) {
            return Err(format!("skill {name}: file {rel_path} escapes bundle root"));
        }
        let bytes = read_capped_file(&canon, MAX_BUNDLE_FILE_BYTES)?;
        String::from_utf8(bytes)
            .map_err(|_| format!("skill {name}: file {rel_path} is not valid UTF-8"))
    }

    pub fn agents_roots(&self) -> &[PathBuf] {
        &self.agents_roots
    }
}

fn score_entry(entry: &SkillEntry, terms: &[String]) -> Option<u32> {
    let name_lower = entry.name.to_ascii_lowercase();
    let desc_lower = entry.description.to_ascii_lowercase();
    let tags_lower: Vec<String> = entry.tags.iter().map(|t| t.to_ascii_lowercase()).collect();

    let mut total = 0u32;
    for term in terms {
        let mut term_score = 0u32;
        if name_lower == *term {
            term_score += 100;
        } else if name_lower.starts_with(term.as_str()) {
            term_score += 60;
        } else if name_lower.contains(term.as_str()) {
            term_score += 40;
        }
        if tags_lower.iter().any(|t| t == term) {
            term_score += 35;
        } else if tags_lower.iter().any(|t| t.contains(term.as_str())) {
            term_score += 20;
        }
        if desc_lower.contains(term.as_str()) {
            term_score += 15;
        }
        if term_score == 0 {
            return None;
        }
        total = total.saturating_add(term_score);
    }
    Some(total)
}
