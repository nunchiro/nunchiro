//! A launch decision over already indexed facts. No reads or writes.
use super::{SkillEntry, is_valid_skill_name};
use std::{collections::BTreeMap, path::PathBuf};

pub const REFUSED: &str = "skill_scope_invalid";
pub fn reserved(name: &str) -> bool {
    ["nunchiro", "artifacts", "orchestration"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

#[derive(Default, Clone, Debug)]
pub struct ProjectionPlan {
    pub mounts: Vec<SkillEntry>,
    pub suppressed: BTreeMap<String, PathBuf>,
    pub plugins: Vec<String>,
}

impl ProjectionPlan {
    pub fn new(
        mounts: Vec<SkillEntry>,
        suppressed: BTreeMap<String, PathBuf>,
        plugins: Vec<String>,
    ) -> Result<Self, String> {
        let mut seen = std::collections::BTreeSet::new();
        for entry in &mounts {
            if entry.linked
                || !is_valid_skill_name(&entry.name)
                || reserved(&entry.name)
                || !seen.insert(entry.name.to_ascii_lowercase())
                || entry.sha256.len() != 64
                || !entry.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return Err(REFUSED.into());
            }
            // Even a same-named global copy is outside the pinned mount.
        }
        Ok(Self {
            mounts,
            suppressed,
            plugins,
        })
    }
}
