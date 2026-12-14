//! Bundled Sunlit Ghibli PixelBot 256x256 PNG portraits for the Home Chief and shipped launch templates.
use super::face::{FaceSidecar, FaceSource, set_image, sha256_hex, strip_png_metadata};
use std::path::Path;

/// One shipped portrait asset embedded directly in the core binary (single source with `web/src/bots/avatars/`).
pub struct BundledPortrait {
    pub slug: &'static str,
    pub png: &'static [u8],
}

pub const BUNDLED_PORTRAITS: &[BundledPortrait] = &[
    BundledPortrait {
        slug: "kuvis",
        png: include_bytes!("../../../../web/src/bots/avatars/kuvis.png"),
    },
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

/// Returns the embedded 256x256 PNG bytes for a known portrait slug (`kuvis` or one of the 8 launch templates).
pub fn bundled_png(slug: &str) -> Option<&'static [u8]> {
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
