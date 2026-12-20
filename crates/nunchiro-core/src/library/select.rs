//! Three-tier skill selection and token-budgeted catalog rendering.

use crate::library::bot_skills::BotSkillSpec;
use crate::library::index::SkillIndex;
use crate::library::scan::{SkillEntry, SkillSource, sanitize_single_line};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const DEFAULT_MAX_PINNED: usize = 3;
pub const DEFAULT_MAX_CATALOG_ENTRIES: usize = 12;
pub const MAX_CATALOG_TOKENS: usize = 400;
pub const MAX_CATALOG_BYTES: usize = 1_600;
const CATALOG_DESC_CHARS: usize = 88;
const CATALOG_HEADER: &str =
    "Available skills (`nunchiro skill get <name>` or `nunchiro skill find <query>`):\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionBudget {
    pub max_pinned: usize,
    pub max_catalog_entries: usize,
    pub max_catalog_tokens: usize,
    pub max_catalog_bytes: usize,
}

impl Default for SelectionBudget {
    fn default() -> Self {
        Self {
            max_pinned: DEFAULT_MAX_PINNED,
            max_catalog_entries: DEFAULT_MAX_CATALOG_ENTRIES,
            max_catalog_tokens: MAX_CATALOG_TOKENS,
            max_catalog_bytes: MAX_CATALOG_BYTES,
        }
    }
}

impl SelectionBudget {
    /// Returns a copy whose catalog token and byte limits are clamped to the hard ceilings
    /// (`MAX_CATALOG_TOKENS` and `MAX_CATALOG_BYTES`) so callers cannot bypass the budget.
    pub fn clamped(self) -> Self {
        Self {
            max_catalog_tokens: self.max_catalog_tokens.min(MAX_CATALOG_TOKENS),
            max_catalog_bytes: self.max_catalog_bytes.min(MAX_CATALOG_BYTES),
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub name: String,
    pub source_origin: SkillSource,
    pub description: String,
    pub file_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSelection {
    pub pinned: Vec<SkillEntry>,
    pub catalog: Vec<CatalogItem>,
    pub rendered_catalog: String,
    pub catalog_tokens: usize,
    pub catalog_bytes: usize,
    pub omitted_count: usize,
    pub truncated_pinned: Vec<String>,
    pub missing: Vec<String>,
}

/// Conservative token estimator: `max(ceil(utf8_bytes / 4), whitespace_words)`.
pub fn estimate_tokens(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    let byte_est = text.len().div_ceil(4);
    let word_est = text.split_whitespace().count();
    byte_est.max(word_est)
}

/// Resolves 3-tier skill selection (`pinned`, bounded `catalog`, and `disabled` exclusion).
pub fn select_skills(
    index: &SkillIndex,
    spec: &BotSkillSpec,
    budget: SelectionBudget,
) -> SkillSelection {
    let budget = budget.clamped();
    let norm = spec.normalized();
    let disabled: HashSet<&str> = norm.disabled.iter().map(String::as_str).collect();

    let mut pinned = Vec::new();
    let mut pinned_names: HashSet<String> = HashSet::new();
    let mut truncated_pinned = Vec::new();
    let mut missing = Vec::new();

    for name in &norm.pinned {
        match index.get(name) {
            Some(entry) => {
                if pinned.len() < budget.max_pinned {
                    pinned_names.insert(entry.name.clone());
                    pinned.push(entry.clone());
                } else {
                    truncated_pinned.push(name.clone());
                }
            }
            None => missing.push(name.clone()),
        }
    }

    let candidates = collect_catalog_candidates(index, &norm.recommended, &disabled, &pinned_names);
    let (catalog, rendered_catalog, omitted_count) = render_budgeted_catalog(&candidates, budget);
    let catalog_bytes = rendered_catalog.len();
    let catalog_tokens = estimate_tokens(&rendered_catalog);

    SkillSelection {
        pinned,
        catalog,
        rendered_catalog,
        catalog_tokens,
        catalog_bytes,
        omitted_count,
        truncated_pinned,
        missing,
    }
}

fn collect_catalog_candidates<'a>(
    index: &'a SkillIndex,
    recommended: &[String],
    disabled: &HashSet<&str>,
    pinned_names: &HashSet<String>,
) -> Vec<&'a SkillEntry> {
    let mut out = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for name in recommended {
        if disabled.contains(name.as_str()) || pinned_names.contains(name) {
            continue;
        }
        if let Some(entry) = index.get(name)
            && seen.insert(entry.name.as_str())
        {
            out.push(entry);
        }
    }
    for entry in index.list_by_priority() {
        if disabled.contains(entry.name.as_str()) || pinned_names.contains(&entry.name) {
            continue;
        }
        if seen.insert(entry.name.as_str()) {
            out.push(entry);
        }
    }
    out
}

fn format_catalog_line(name: &str, description: &str) -> String {
    let short = sanitize_single_line(description, CATALOG_DESC_CHARS);
    if short.is_empty() {
        format!("- {name}\n")
    } else {
        format!("- {name}: {short}\n")
    }
}

fn render_budgeted_catalog(
    candidates: &[&SkillEntry],
    budget: SelectionBudget,
) -> (Vec<CatalogItem>, String, usize) {
    let budget = budget.clamped();
    if candidates.is_empty() || budget.max_catalog_entries == 0 {
        return (Vec::new(), String::new(), candidates.len());
    }
    if CATALOG_HEADER.len() > budget.max_catalog_bytes
        || estimate_tokens(CATALOG_HEADER) > budget.max_catalog_tokens
    {
        return (Vec::new(), String::new(), candidates.len());
    }

    let mut rendered = String::from(CATALOG_HEADER);
    let mut catalog = Vec::new();

    for entry in candidates {
        if catalog.len() >= budget.max_catalog_entries {
            break;
        }
        let line = format_catalog_line(&entry.name, &entry.description);
        let next_len = rendered.len() + line.len();
        if next_len > budget.max_catalog_bytes {
            break;
        }
        let mut candidate_text = rendered.clone();
        candidate_text.push_str(&line);
        if estimate_tokens(&candidate_text) > budget.max_catalog_tokens {
            break;
        }
        rendered = candidate_text;
        catalog.push(CatalogItem {
            name: entry.name.clone(),
            source_origin: entry.source_origin,
            description: entry.description.clone(),
            file_count: entry.file_count(),
        });
    }

    if catalog.is_empty() {
        return (Vec::new(), String::new(), candidates.len());
    }
    let omitted = candidates.len().saturating_sub(catalog.len());
    (catalog, rendered, omitted)
}

/// Renders a compact `<= budget` Markdown catalog snippet for generic/ACP runtimes, listing
/// pinned skills first followed by catalog skills with `nunchiro skill get <name>` instructions.
pub fn render_generic_acp_catalog(selection: &SkillSelection, budget: SelectionBudget) -> String {
    let budget = budget.clamped();
    let mut lines: Vec<String> = Vec::new();
    for entry in &selection.pinned {
        lines.push(format_catalog_line(&entry.name, &entry.description));
    }
    for item in &selection.catalog {
        lines.push(format_catalog_line(&item.name, &item.description));
    }
    if lines.is_empty() {
        return String::new();
    }
    if CATALOG_HEADER.len() > budget.max_catalog_bytes
        || estimate_tokens(CATALOG_HEADER) > budget.max_catalog_tokens
    {
        return String::new();
    }
    let mut out = String::from(CATALOG_HEADER);
    let mut added = 0usize;
    for line in lines {
        if out.len() + line.len() > budget.max_catalog_bytes {
            break;
        }
        let mut next = out.clone();
        next.push_str(&line);
        if estimate_tokens(&next) > budget.max_catalog_tokens {
            break;
        }
        out = next;
        added += 1;
    }
    if added == 0 { String::new() } else { out }
}
