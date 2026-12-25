//! Read-through multi-file skill library, 3-tier token-budget selector, and per-seat projection engine.
//!
//! Scans user-local, vault, and project skill roots in deterministic priority order without moving
//! or mutating user skill files. Runtime appliers use pinned private copies.

pub mod mcp;
pub mod plan;
pub use plan::ProjectionPlan;
pub mod bot_skills;
pub mod index;
pub mod project;
pub mod role_skills;
pub mod scan;
pub mod select;

#[cfg(test)]
mod tests;

pub use bot_skills::BotSkillSpec;
pub use index::SkillIndex;
pub use scan::{
    MAX_BUNDLE_DEPTH, MAX_BUNDLE_FILE_BYTES, MAX_BUNDLE_FILES, MAX_SCAN_ENTRIES_PER_ROOT,
    MAX_SKILL_MD_BYTES, SKILL_MD_NAME, SkillBundleFile, SkillEntry, SkillRoot, SkillRoots,
    SkillSource, is_safe_rel_path, is_valid_skill_name, read_capped_file, scan_roots,
};
pub use select::{
    CatalogItem, DEFAULT_MAX_CATALOG_ENTRIES, DEFAULT_MAX_PINNED, MAX_CATALOG_BYTES,
    MAX_CATALOG_TOKENS, SelectionBudget, SkillSelection, estimate_tokens,
    render_generic_acp_catalog, select_skills,
};

mod oss;
pub(crate) mod vault;
