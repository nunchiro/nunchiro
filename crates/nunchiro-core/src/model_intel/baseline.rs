//! Layer 0/1: legal-safe bundled offline baseline (`models.toml`).
//! Ships only Nunchiro's own coarse tiers, capability facts, watchouts, lineage, and public links.
use crate::staffing::taxonomy::{CohortTier, Modality, SeatKind, SkillAxis};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BUNDLED_TOML: &str = include_str!("models.toml");

const FORBIDDEN_SCORE_KEYS: &[&str] = &[
    "elo",
    "elo_score",
    "arena_score",
    "aa_score",
    "score",
    "scores",
    "rank",
    "ranking",
    "percentile",
    "benchmark_score",
    "leaderboard_score",
    "score_table",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineSource {
    pub id: String,
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineModel {
    pub id: String,
    pub family: String,
    #[serde(default)]
    pub seat_kind: SeatKind,
    #[serde(default)]
    pub input_modalities: Vec<Modality>,
    #[serde(default)]
    pub output_modalities: Vec<Modality>,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub supersedes: Vec<String>,
    #[serde(default)]
    pub grounding_required: bool,
    #[serde(default)]
    pub watchouts: Vec<String>,
    #[serde(default)]
    pub tiers: BTreeMap<SkillAxis, CohortTier>,
    #[serde(default)]
    pub source_urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineCatalog {
    pub version: u32,
    #[serde(default)]
    pub sources: Vec<BaselineSource>,
    #[serde(default)]
    pub models: Vec<BaselineModel>,
}

impl BaselineCatalog {
    /// Look up a model by exact id, provider-stripped suffix, or short Claude alias.
    pub fn find(&self, model_id: &str) -> Option<&BaselineModel> {
        let needle = model_id.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return None;
        }
        let alias = match needle.as_str() {
            "opus" => "anthropic/claude-opus-4.5",
            "sonnet" => "anthropic/claude-sonnet-4.5",
            "haiku" => "anthropic/claude-haiku-4.5",
            _ => needle.as_str(),
        };
        if let Some(exact) = self
            .models
            .iter()
            .find(|m| m.id.to_ascii_lowercase() == alias)
        {
            return Some(exact);
        }
        self.models.iter().find(|m| {
            m.id.split_once('/')
                .is_some_and(|(_, slug)| slug.eq_ignore_ascii_case(alias))
        })
    }
}

fn value_has_score_table(val: &toml::Value, is_root: bool) -> bool {
    match val {
        toml::Value::Table(map) => map.iter().any(|(k, v)| {
            let lower = k.to_ascii_lowercase();
            if FORBIDDEN_SCORE_KEYS.contains(&lower.as_str()) {
                return true;
            }
            if is_root && lower == "version" {
                return false;
            }
            value_has_score_table(v, false)
        }),
        toml::Value::Array(items) => items.iter().any(|v| value_has_score_table(v, false)),
        toml::Value::Integer(_) | toml::Value::Float(_) => true,
        _ => false,
    }
}

/// Legal guard: returns true if a TOML baseline embeds raw numeric score tables or leaderboard keys.
pub fn contains_raw_score_table(raw: &str) -> bool {
    let Ok(val) = toml::from_str::<toml::Value>(raw) else {
        return true;
    };
    value_has_score_table(&val, true)
}

pub fn parse_baseline(raw: &str) -> Result<BaselineCatalog, String> {
    if contains_raw_score_table(raw) {
        return Err("baseline_raw_scores_forbidden".into());
    }
    let catalog: BaselineCatalog =
        toml::from_str(raw).map_err(|_| "baseline_parse_failed".to_string())?;
    if catalog.version != 1 {
        return Err("baseline_version_unsupported".into());
    }
    for src in &catalog.sources {
        if !src.url.starts_with("https://") {
            return Err("baseline_source_url_invalid".into());
        }
    }
    for model in &catalog.models {
        if !super::valid_model_id(&model.id)
            || model.family.trim().is_empty()
            || !model.source_urls.iter().all(|u| u.starts_with("https://"))
        {
            return Err("baseline_model_entry_invalid".into());
        }
    }
    Ok(catalog)
}

pub fn bundled_baseline() -> Result<BaselineCatalog, String> {
    parse_baseline(BUNDLED_TOML)
}

#[cfg(test)]
#[path = "baseline_tests.rs"]
mod tests;
