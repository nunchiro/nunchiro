//! A launch decision over already indexed facts. No reads or writes.
use super::{SkillEntry, is_valid_skill_name};
use std::{collections::BTreeMap, path::PathBuf};

pub const REFUSED: &str = "skill_scope_invalid: cannot enforce vault restrictions";
pub(crate) const SOURCE: &str = "skill_scope_invalid: invalid skill source";
pub(crate) const PRIVATE: &str = "skill_scope_invalid: cannot locate private skills";
pub(crate) const NO_GRANTS: &str = "skill_scope_invalid: missing session grants";
pub(crate) const NO_CODEX: &str = "skill_scope_invalid: missing private Codex home";
pub(crate) const NO_HOME: &str = "skill_scope_invalid: cannot locate the user home";
pub(crate) const NO_SESSION: &str = "skill_scope_invalid: missing vault session";
/// Refuses one skill: the code, then the skill and the reason in plain words.
pub fn refuse<T>(name: &str, why: &str) -> Result<T, String> {
    Err(format!(
        "skill_scope_invalid: the skill {name:?} cannot be used here: {why}"
    ))
}
pub fn reserved(name: &str) -> bool {
    ["nunchiro", "artifacts", "orchestration"]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n))
}

#[derive(Default, Clone, Debug)]
pub struct ProjectionPlan {
    pub mounts: Vec<SkillEntry>,
    pub suppressed: BTreeMap<String, PathBuf>,
    pub codex_paths: std::collections::BTreeSet<PathBuf>,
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
            let why = if entry.linked {
                "its folder is a link"
            } else if reserved(&entry.name) {
                "its name is reserved for Nunchiro"
            } else if !is_valid_skill_name(&entry.name) {
                "its name is not a valid skill name"
            } else if !seen.insert(entry.name.to_ascii_lowercase()) {
                "another skill has the same name (capital letters do not count)"
            } else if entry.sha256.len() != 64
                || !entry.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            {
                "its checksum is not valid"
            } else {
                continue;
            };
            return refuse(&entry.name, why);
            // Even a same-named global copy is outside the pinned mount.
        }
        Ok(Self {
            mounts,
            suppressed,
            codex_paths: Default::default(),
            plugins,
        })
    }
}
