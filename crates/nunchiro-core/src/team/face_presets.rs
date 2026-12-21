//! Bundled Sunlit PixelBot 256x256 PNG portraits for the shipped launch templates.
use super::face::{FaceSidecar, FaceSource, set_image, sha256_hex, strip_png_metadata};
use std::path::Path;

/// One shipped portrait asset embedded directly in the core binary (single source with `web/src/bots/avatars/`).
pub struct BundledPortrait {
    pub slug: &'static str,
    pub png: &'static [u8],
}

macro_rules! portraits {
    ($($slug:literal),+ $(,)?) => {
        &[$(BundledPortrait {
            slug: $slug,
            png: include_bytes!(concat!("../../../../web/src/bots/avatars/", $slug, ".png")),
        }),+]
    };
}

pub const BUNDLED_PORTRAITS: &[BundledPortrait] = portraits![
    "agent-smith",
    "bot-designer",
    "bug-investigation",
    "change-watcher",
    "ci-build-doctor",
    "migration-guardian",
    "deep-researcher",
    "dependency-updates",
    "design-director",
    "docs-sync",
    "errand-runner",
    "evening-chief",
    "kuvis",
    "media-writer",
    "morning-chief",
    "nightly-audit",
    "open-loops",
    "perf-sre",
    "pr-closer",
    "pr-watcher",
    "product-strategist",
    "qa-breaker",
    "receipts-clerk",
    "release-guardian",
    "release-notes",
    "researcher",
    "security-redteam",
    "service-watcher",
    "system-architect",
    "triage",
    "workspace-cleanup",
];

/// Returns the embedded 256x256 PNG bytes for a known portrait slug or shipped template key.
pub fn bundled_png(slug: &str) -> Option<&'static [u8]> {
    let slug = match slug {
        "daily-chief" => "morning-chief",
        "pr-manager" => "pr-watcher",
        _ => slug,
    };
    BUNDLED_PORTRAITS
        .iter()
        .find(|entry| entry.slug == slug)
        .map(|entry| entry.png)
}

/// Installs the bundled portrait for `slug` onto `bot_id` as a `FaceSource::Generated` sidecar, if one exists.
pub fn install_bundled_portrait(
    home: &Path,
    bot_id: &str,
    slug: &str,
    at: u64,
) -> Result<Option<FaceSidecar>, String> {
    let Some(raw) = bundled_png(slug) else {
        return Ok(None);
    };
    let clean = strip_png_metadata(raw)?;
    let sha = sha256_hex(&clean);
    let sidecar = set_image(home, bot_id, &clean, &sha, FaceSource::Generated, at)?;
    Ok(Some(sidecar))
}
