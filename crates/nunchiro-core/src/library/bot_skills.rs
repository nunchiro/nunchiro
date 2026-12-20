//! Declarative per-bot skill specification for bot configs and templates.

use crate::library::scan::is_valid_skill_name;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Per-bot skill selection rules (`pinned`, `recommended`, `disabled`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BotSkillSpec {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recommended: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled: Vec<String>,
}

impl BotSkillSpec {
    pub fn is_empty(&self) -> bool {
        self.pinned.is_empty() && self.recommended.is_empty() && self.disabled.is_empty()
    }

    pub fn is_disabled(&self, name: &str) -> bool {
        self.disabled.iter().any(|d| d == name)
    }

    pub fn validate(&self) -> Result<(), String> {
        for (field, list) in [
            ("pinned", &self.pinned),
            ("recommended", &self.recommended),
            ("disabled", &self.disabled),
        ] {
            for name in list {
                if !is_valid_skill_name(name) {
                    return Err(format!("invalid skill name in {field}: {name:?}"));
                }
            }
        }
        Ok(())
    }

    /// Returns a deduplicated copy with disabled skills removed from `pinned` and `recommended`,
    /// and pinned skills removed from `recommended`, preserving declaration order.
    pub fn normalized(&self) -> Self {
        let mut disabled_seen = HashSet::new();
        let disabled: Vec<String> = self
            .disabled
            .iter()
            .filter(|n| disabled_seen.insert((*n).clone()))
            .cloned()
            .collect();

        let mut pinned_seen = HashSet::new();
        let pinned: Vec<String> = self
            .pinned
            .iter()
            .filter(|n| !disabled_seen.contains(*n) && pinned_seen.insert((*n).clone()))
            .cloned()
            .collect();

        let mut rec_seen = HashSet::new();
        let recommended: Vec<String> = self
            .recommended
            .iter()
            .filter(|n| {
                !disabled_seen.contains(*n)
                    && !pinned_seen.contains(*n)
                    && rec_seen.insert((*n).clone())
            })
            .cloned()
            .collect();

        Self {
            pinned,
            recommended,
            disabled,
        }
    }
}
