//! Shipped pure-data bot templates embedded directly in the core binary.
use super::{Bundle, TemplateInfo, check_bundle};
use crate::caps::ReachCeiling;
use std::collections::BTreeMap;

struct ShippedEntry {
    key: &'static str,
    files: &'static [(&'static str, &'static str)],
}

const SHIPPED: &[ShippedEntry] = &[
    ShippedEntry {
        key: "bot-designer",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/bot-designer/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/bot-designer/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "pr-watcher",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/pr-watcher/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/pr-watcher/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "nightly-audit",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/nightly-audit/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/nightly-audit/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "release-notes",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/release-notes/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/release-notes/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "morning-chief",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/morning-chief/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/morning-chief/soul.md"),
            ),
            (
                "skills/brief-style/SKILL.md",
                include_str!(
                    "../../../nunchiro/guides/templates/morning-chief/skills/brief-style/SKILL.md"
                ),
            ),
        ],
    },
    ShippedEntry {
        key: "receipts-clerk",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/receipts-clerk/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/receipts-clerk/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "errand-runner",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/errand-runner/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/errand-runner/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "researcher",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/researcher/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/researcher/soul.md"),
            ),
        ],
    },
];

/// Keys of all shipped catalog templates, in display order.
pub fn keys() -> Vec<&'static str> {
    SHIPPED.iter().map(|entry| entry.key).collect()
}

/// Loads one shipped template bundle by its catalog key.
pub fn get(key: &str) -> Option<Bundle> {
    let entry = SHIPPED.iter().find(|item| item.key == key)?;
    let files = entry
        .files
        .iter()
        .map(|(path, content)| ((*path).to_string(), content.as_bytes().to_vec()))
        .collect::<BTreeMap<_, _>>();
    Some(Bundle { files })
}

/// Metadata summary for every shipped template, checked under the Home ceiling.
pub fn list_info() -> Vec<TemplateInfo> {
    SHIPPED
        .iter()
        .filter_map(|entry| {
            let bundle = get(entry.key)?;
            let checked = check_bundle(&bundle, ReachCeiling::home(), true).ok()?;
            Some(checked.info())
        })
        .collect()
}
