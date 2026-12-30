//! Bundled Sunlit PixelBot 256x256 PNG portraits for the shipped launch templates.
use super::face::{self, FaceSidecar, FaceSource, sha256_hex, strip_png_metadata};
use std::{collections::BTreeSet, path::Path};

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

/// Installs the bundled portrait for `slug`, if one exists, onto the new bot `bot_id`. None when the bot has one by now:
/// the window lists a new bot before this, so the user may have been faster.
pub fn install_bundled_portrait(
    home: &Path,
    bot_id: &str,
    slug: &str,
    at: u64,
) -> Result<Option<FaceSidecar>, String> {
    let _one = face::writing();
    if !face::never_set(home, bot_id) {
        return Ok(None);
    }
    install(home, bot_id, slug, at)
}

/// The caller holds `face::writing` and has seen that the bot has no portrait.
fn install(home: &Path, bot_id: &str, slug: &str, at: u64) -> Result<Option<FaceSidecar>, String> {
    let Some(raw) = bundled_png(slug) else {
        return Ok(None);
    };
    let clean = strip_png_metadata(raw)?;
    let sha = sha256_hex(&clean);
    let sidecar = face::write_image(home, bot_id, &clean, &sha, FaceSource::Generated, at)?;
    Ok(Some(sidecar))
}

/// The main bot's portrait: no other bot gets it by itself.
const MAIN: &str = "kuvis";
/// The labels that the window shows for a preset (`web/src/bots/s01Avatars.ts`), where they are not its slug in words.
const LABELS: [(&str, &str); 4] = [
    ("morning", "morning-chief"),
    ("performance-sre", "perf-sre"),
    ("security-red-team", "security-redteam"),
    ("migration-data-guardian", "migration-guardian"),
];

fn words(name: &str) -> String {
    let parts = name.split(|c: char| !c.is_ascii_alphanumeric());
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    parts.join("-").to_ascii_lowercase()
}

/// The preset that belongs to this bot: the main bot's, or the one that its name says: a slug, a label or a template.
fn own_preset(bot: &super::Bot, templates: &[crate::templates::TemplateInfo]) -> Option<String> {
    if bot.seat == super::Seat::Chief {
        return Some(MAIN.into());
    }
    let name = words(&bot.name);
    let label = LABELS.iter().find(|(label, _)| *label == name);
    let label = label.map(|(_, slug)| slug.to_string());
    let template = templates.iter().find(|t| words(&t.name) == name);
    [Some(name), label, template.map(|t| t.key.clone())]
        .into_iter()
        .flatten()
        .find(|slug| slug != MAIN && bundled_png(slug).is_some())
}

/// Gives a bundled portrait to each bot that never had one (`only`: to this new bot): its own preset, else the next one
/// that no bot has. One step for every other writer (`face::writing`), so no choice of the user lands between the look
/// and the write, and two new bots never get the same one. A bot whose write fails stays as it is, and the next start
/// tries again.
pub(crate) fn give_missing(home: &Path, only: Option<&str>) {
    // Before the roster is read: a bot made meanwhile, with its portrait, would be missing in it.
    let _one = face::writing();
    let bots = match super::Team::open(home).bots() {
        Ok(bots) => bots,
        Err(e) => return eprintln!("bot portraits: {e}"),
    };
    if only.is_none() {
        for b in &bots {
            if let Err(e) = face::settle(home, &b.id) {
                eprintln!("bot portraits: {e}");
            }
        }
    }
    let missing: Vec<_> = (bots.iter())
        .filter(|b| only.is_none_or(|id| b.id == id) && face::never_set(home, &b.id))
        .collect();
    if missing.is_empty() {
        return;
    }
    let templates = crate::templates::catalog::list_info();
    let sha = |png: &[u8]| strip_png_metadata(png).map(|clean| sha256_hex(&clean));
    let free: Vec<_> = (BUNDLED_PORTRAITS.iter())
        .filter(|p| p.slug != MAIN)
        .filter_map(|p| Some((p.slug, sha(p.png).ok()?)))
        .collect();
    let mut used: BTreeSet<String> = (bots.iter())
        .filter_map(|b| face::image_sha(home, &b.id))
        .collect();
    let (own, other): (Vec<_>, Vec<_>) = (missing.into_iter())
        .map(|bot| (bot, own_preset(bot, &templates)))
        .partition(|(_, slug)| slug.is_some());
    // The bots with a preset of their own first, so that no other bot takes it.
    for (at, (bot, slug)) in own.into_iter().chain(other).enumerate() {
        let next = || free.iter().find(|(_, sha)| !used.contains(sha));
        let slug = slug.unwrap_or_else(|| next().unwrap_or(&free[at % free.len()]).0.into());
        match install(home, &bot.id, &slug, crate::queue::now_ms()) {
            Ok(Some(FaceSidecar::Image { sha256, .. })) => {
                used.insert(sha256);
            }
            Ok(_) => {}
            Err(e) => eprintln!("bot {}: its portrait was not written: {e}", bot.id),
        }
    }
}
