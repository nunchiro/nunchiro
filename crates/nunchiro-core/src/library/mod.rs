//! Read-through multi-file skill library, 3-tier token-budget selector, and per-seat projection engine.
//!
//! Scans user-local, vault, and project skill roots in deterministic priority order without moving
//! or mutating user skill files. Builds non-destructive per-seat symlink/config projections under
//! `<nunchiro_home>/seat-skills/<seat_id>/` tailored to each agent runtime.

pub mod bot_skills;
pub mod index;
pub mod project;
pub mod scan;
pub mod select;

#[cfg(test)]
mod tests;

pub use bot_skills::BotSkillSpec;
pub use index::SkillIndex;
pub use project::{
    ProjectionOptions, SEAT_SKILLS_DIR, SeatProjection, SeatRuntime, cleanup_seat_skills,
    is_valid_seat_id, project_seat_skills,
};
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
