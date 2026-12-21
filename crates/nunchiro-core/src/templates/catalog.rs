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
        key: "pr-manager",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/pr-manager/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/pr-manager/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "daily-chief",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/daily-chief/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/daily-chief/soul.md"),
            ),
            (
                "skills/brief-style/SKILL.md",
                include_str!(
                    "../../../nunchiro/guides/templates/daily-chief/skills/brief-style/SKILL.md"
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
    ShippedEntry {
        key: "workspace-cleanup",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/workspace-cleanup/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/workspace-cleanup/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "service-watcher",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/service-watcher/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/service-watcher/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "docs-sync",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/docs-sync/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/docs-sync/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "triage",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/triage/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/triage/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "bug-investigation",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/bug-investigation/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/bug-investigation/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "dependency-updates",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/dependency-updates/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/dependency-updates/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "design-director",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/design-director/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/design-director/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "security-redteam",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/security-redteam/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/security-redteam/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "system-architect",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/system-architect/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/system-architect/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "qa-breaker",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/qa-breaker/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/qa-breaker/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "perf-sre",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/perf-sre/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/perf-sre/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "product-strategist",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/product-strategist/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/product-strategist/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "media-writer",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/media-writer/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/media-writer/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "agent-smith",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/agent-smith/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/agent-smith/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "release-guardian",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/release-guardian/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/release-guardian/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "ci-build-doctor",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/ci-build-doctor/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/ci-build-doctor/soul.md"),
            ),
        ],
    },
    ShippedEntry {
        key: "migration-guardian",
        files: &[
            (
                "bot.toml",
                include_str!("../../../nunchiro/guides/templates/migration-guardian/bot.toml"),
            ),
            (
                "soul.md",
                include_str!("../../../nunchiro/guides/templates/migration-guardian/soul.md"),
            ),
        ],
    },
];

/// Keys of all shipped catalog templates, in display order.
pub fn keys() -> Vec<&'static str> {
    SHIPPED.iter().map(|entry| entry.key).collect()
}

fn canonical_key(key: &str) -> &str {
    match key {
        "pr-watcher" | "pr-closer" => "pr-manager",
        "release-notes" => "release-guardian",
        "morning-chief" | "evening-chief" | "open-loops" => "daily-chief",
        "deep-researcher" | "change-watcher" => "researcher",
        "nightly-audit" => "security-redteam",
        _ => key,
    }
}

/// Loads one shipped template bundle by its catalog key.
pub fn get(key: &str) -> Option<Bundle> {
    let key = canonical_key(key);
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
