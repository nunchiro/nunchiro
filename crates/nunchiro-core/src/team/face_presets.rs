//! Bundled Sunlit PixelBot 256x256 PNG portraits for the shipped launch templates.
use super::face::{FaceSidecar, FaceSource, set_image, sha256_hex, strip_png_metadata};
use std::path::Path;

/// One shipped portrait asset embedded directly in the core binary (single source with `web/src/bots/avatars/`).
pub struct BundledPortrait {
    pub slug: &'static str,
    pub png: &'static [u8],
}

pub const BUNDLED_PORTRAITS: &[BundledPortrait] = &[
    BundledPortrait {
        slug: "bot-designer",
        png: include_bytes!("../../../../web/src/bots/avatars/bot-designer.png"),
    },
    BundledPortrait {
        slug: "pr-watcher",
        png: include_bytes!("../../../../web/src/bots/avatars/pr-watcher.png"),
    },
    BundledPortrait {
        slug: "nightly-audit",
        png: include_bytes!("../../../../web/src/bots/avatars/nightly-audit.png"),
    },
    BundledPortrait {
        slug: "release-notes",
        png: include_bytes!("../../../../web/src/bots/avatars/release-notes.png"),
    },
    BundledPortrait {
        slug: "morning-chief",
        png: include_bytes!("../../../../web/src/bots/avatars/morning-chief.png"),
    },
    BundledPortrait {
        slug: "receipts-clerk",
        png: include_bytes!("../../../../web/src/bots/avatars/receipts-clerk.png"),
    },
    BundledPortrait {
        slug: "errand-runner",
        png: include_bytes!("../../../../web/src/bots/avatars/errand-runner.png"),
    },
    BundledPortrait {
        slug: "researcher",
        png: include_bytes!("../../../../web/src/bots/avatars/researcher.png"),
    },
];

/// Maps expanded catalog template keys onto existing bundled Sunlit PixelBot portrait presets.
fn canonical_slug(slug: &str) -> &str {
    match slug {
        "workspace-cleanup" => "nightly-audit",
        "service-watcher" => "pr-watcher",
        "evening-chief" => "morning-chief",
        "open-loops" => "receipts-clerk",
        "change-watcher" => "researcher",
        "pr-closer" => "pr-watcher",
        "docs-sync" => "release-notes",
        "triage" => "errand-runner",
        "bug-investigation" => "nightly-audit",
        "dependency-updates" => "receipts-clerk",
        "design-director" => "bot-designer",
        "security-redteam" => "nightly-audit",
        "system-architect" => "researcher",
        "qa-breaker" => "pr-watcher",
        "perf-sre" => "pr-watcher",
        "product-strategist" => "morning-chief",
        "deep-researcher" => "researcher",
        "media-writer" => "release-notes",
        "agent-smith" => "bot-designer",
        "release-guardian" => "receipts-clerk",
        _ => slug,
    }
}

/// Returns the embedded 256x256 PNG bytes for a known portrait slug or shipped template key.
pub fn bundled_png(slug: &str) -> Option<&'static [u8]> {
    let target = canonical_slug(slug);
    BUNDLED_PORTRAITS
        .iter()
        .find(|entry| entry.slug == target)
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
