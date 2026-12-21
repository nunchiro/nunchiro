//! Layer 2: on-demand Model Scout discovery, max-3-line comparison, and 1-click ConfigProposal.
//! Zero synthetic trial burn: research and compare against the model currently doing the job,
//! then offer a typed 1-click adoption proposal directly into real production work.
use super::baseline::{BaselineCatalog, BaselineModel};
use super::openrouter::{self, OpenRouterModel};
use super::stats::{self, LocalModelSummary, ModelStats};
use crate::staffing::taxonomy::{CohortTier, SkillAxis};
use nunchiro_vocab::Maker;
use nunchiro_wire::staffing::ConfigProposal;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const STATE_FILE_NAME: &str = "model-intel-state.json";
pub const STATE_VERSION: u32 = 1;
pub const STATE_READ_MAX: u64 = 512 << 10;
const WHY_MAX_CHARS: usize = 160;

static STATE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoutState {
    pub version: u32,
    #[serde(default)]
    pub initialized: bool,
    #[serde(default)]
    pub known_models: BTreeSet<String>,
    #[serde(default)]
    pub adopted_models: BTreeSet<String>,
    #[serde(default)]
    pub ignored_models: BTreeSet<String>,
    #[serde(default)]
    pub last_seen_prices: BTreeMap<String, String>,
    #[serde(default)]
    pub last_seen_tiers: BTreeMap<String, String>,
}

impl Default for ScoutState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            initialized: false,
            known_models: BTreeSet::new(),
            adopted_models: BTreeSet::new(),
            ignored_models: BTreeSet::new(),
            last_seen_prices: BTreeMap::new(),
            last_seen_tiers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedModel {
    pub model: String,
    pub harness: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelAlert {
    pub model: String,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryBatch {
    pub unseen_models: Vec<String>,
    #[serde(default)]
    pub unseen_entries: Vec<ObservedModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    #[serde(default)]
    pub alerts: Vec<ModelAlert>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoutFindings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_notes_summary: Option<String>,
    #[serde(default)]
    pub watchouts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    #[serde(default)]
    pub source_urls: Vec<String>,
    /// Explicitly tagged community feedback; shown collapsed and NEVER alters security/review floors.
    #[serde(default)]
    pub unverified_signal: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoutReport {
    pub candidate: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_model: Option<String>,
    pub lines: Vec<String>,
    pub unverified_signal: Vec<String>,
    pub source_urls: Vec<String>,
    pub proposal: ConfigProposal,
    pub synthetic_trial_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_stats_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tie_break_weight: Option<f64>,
}

pub fn state_path(home: &Path) -> PathBuf {
    home.join(STATE_FILE_NAME)
}

fn load_unlocked(home: &Path) -> ScoutState {
    let Ok(file) = crate::store::open_regular(&state_path(home)) else {
        return ScoutState::default();
    };
    let Ok(bytes) = crate::store::read_capped(file, STATE_READ_MAX) else {
        return ScoutState::default();
    };
    let Ok(parsed) = serde_json::from_slice::<ScoutState>(&bytes) else {
        return ScoutState::default();
    };
    if parsed.version != STATE_VERSION {
        return ScoutState::default();
    }
    parsed
}

fn save_unlocked(home: &Path, state: &ScoutState) -> Result<(), String> {
    let mut clean = state.clone();
    clean.version = STATE_VERSION;
    let bytes = serde_json::to_vec(&clean).map_err(|e| e.to_string())?;
    crate::store::write_capped(&state_path(home), &bytes, STATE_READ_MAX)
}

pub fn load_state(home: &Path) -> ScoutState {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked(home)
}

pub fn save_state(home: &Path, state: &ScoutState) -> Result<(), String> {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_unlocked(home, state)
}

pub fn ignore_model(home: &Path, model: &str) -> Result<ScoutState, String> {
    if !super::valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_unlocked(home);
    state.ignored_models.insert(model.to_string());
    save_unlocked(home, &state)?;
    Ok(state)
}

fn populate_missing_metadata(
    state: &mut ScoutState,
    baseline: &BaselineCatalog,
    live_models: &[OpenRouterModel],
) -> bool {
    let mut changed = false;
    let tracked: Vec<String> = state
        .adopted_models
        .iter()
        .chain(&state.known_models)
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for model in tracked {
        if !state.last_seen_prices.contains_key(&model)
            && let Some(live) = find_live(live_models, &model)
            && let Some(price_str) = format_price(live)
        {
            state.last_seen_prices.insert(model.clone(), price_str);
            changed = true;
        }
        if !state.last_seen_tiers.contains_key(&model)
            && let Some(base) = baseline.find(&model)
        {
            state
                .last_seen_tiers
                .insert(model.clone(), tier_signature(base));
            changed = true;
        }
    }
    changed
}

/// Seed baseline state on first run so already-present plan and role models never flood `unseen_models`.
pub fn ensure_baseline_seeded(
    home: &Path,
    seen_on_plan: &[ObservedModel],
    configured_role_models: &[String],
    baseline: &BaselineCatalog,
    live_models: &[OpenRouterModel],
) -> ScoutState {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_unlocked(home);
    let mut dirty = false;
    if !state.initialized {
        for entry in seen_on_plan {
            if super::valid_model_id(&entry.model) {
                state.known_models.insert(entry.model.clone());
            }
        }
        for model in configured_role_models {
            if super::valid_model_id(model) {
                state.known_models.insert(model.clone());
            }
        }
        state.initialized = true;
        dirty = true;
    }
    dirty |= populate_missing_metadata(&mut state, baseline, live_models);
    if dirty {
        let _ = save_unlocked(home, &state);
    }
    state
}

/// Record initial price and tier baselines for tracked models after an OpenRouter refresh without
/// overwriting existing snapshots (so subsequent price or tier changes surface alerts).
pub fn seed_missing_metadata(
    home: &Path,
    baseline: &BaselineCatalog,
    live_models: &[OpenRouterModel],
) -> Result<ScoutState, String> {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_unlocked(home);
    if populate_missing_metadata(&mut state, baseline, live_models) {
        save_unlocked(home, &state)?;
    }
    Ok(state)
}

pub fn mark_adopted(home: &Path, model: &str) -> Result<ScoutState, String> {
    if !super::valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    let catalog = super::baseline::bundled_baseline().ok();
    let cache = openrouter::load_cache(home);
    let _guard = STATE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load_unlocked(home);
    state.ignored_models.remove(model);
    state.known_models.insert(model.to_string());
    state.adopted_models.insert(model.to_string());
    if let Some(live) = find_live(&cache.models, model)
        && let Some(price_str) = format_price(live)
    {
        state.last_seen_prices.insert(model.to_string(), price_str);
    }
    if let Some(base) = catalog.as_ref().and_then(|c| c.find(model)) {
        state
            .last_seen_tiers
            .insert(model.to_string(), tier_signature(base));
    }
    save_unlocked(home, &state)?;
    Ok(state)
}

/// Compare seen plan models against known/adopted/ignored state and batch unseen models calmly.
/// Never auto-enables any model.
pub fn discover_unseen(seen_on_plan: &[String], state: &ScoutState) -> DiscoveryBatch {
    let observed: Vec<ObservedModel> = seen_on_plan
        .iter()
        .map(|model| ObservedModel {
            model: model.clone(),
            harness: String::new(),
        })
        .collect();
    discover_unseen_observed(&observed, state)
}

/// Compare observed `(model, harness)` plan models against state while preserving each model's harness.
pub fn discover_unseen_observed(
    seen_on_plan: &[ObservedModel],
    state: &ScoutState,
) -> DiscoveryBatch {
    let mut by_model: BTreeMap<String, String> = BTreeMap::new();
    for entry in seen_on_plan {
        if !super::valid_model_id(&entry.model) {
            continue;
        }
        if state.known_models.contains(&entry.model)
            || state.adopted_models.contains(&entry.model)
            || state.ignored_models.contains(&entry.model)
        {
            continue;
        }
        by_model
            .entry(entry.model.clone())
            .or_insert_with(|| entry.harness.clone());
    }
    let unseen_models: Vec<String> = by_model.keys().cloned().collect();
    let unseen_entries: Vec<ObservedModel> = by_model
        .into_iter()
        .map(|(model, harness)| ObservedModel { model, harness })
        .collect();
    let banner = if unseen_models.is_empty() {
        None
    } else {
        Some(format!(
            "New on your plan: {}. Not used automatically yet.",
            unseen_models.join(", ")
        ))
    };
    DiscoveryBatch {
        unseen_models,
        unseen_entries,
        banner,
        alerts: Vec::new(),
    }
}

fn is_canonical_slug(model: &str) -> bool {
    model
        .split_once('/')
        .is_some_and(|(vendor, slug)| !vendor.is_empty() && !slug.is_empty() && !slug.contains('/'))
}

/// Existing models surface alerts only on retirement, pricing change, or tier shift.
pub fn detect_existing_alerts(
    seen_on_plan: &[String],
    state: &ScoutState,
    baseline: &BaselineCatalog,
    live_models: &[OpenRouterModel],
) -> Vec<ModelAlert> {
    let seen_set: BTreeSet<&str> = seen_on_plan.iter().map(String::as_str).collect();
    let seen_has_slugs = seen_set.iter().any(|s| is_canonical_slug(s));
    let tracked: BTreeSet<&str> = state
        .adopted_models
        .iter()
        .chain(&state.known_models)
        .map(String::as_str)
        .collect();
    let mut alerts = Vec::new();
    for model in tracked {
        if is_canonical_slug(model) {
            let on_plan = seen_set.contains(model);
            let retired_from_live = !live_models.is_empty()
                && state.last_seen_prices.contains_key(model)
                && find_live(live_models, model).is_none()
                && !on_plan;
            let retired_from_plan = seen_has_slugs && !on_plan;
            if retired_from_live || retired_from_plan {
                alerts.push(ModelAlert {
                    model: model.to_string(),
                    kind: "retired".into(),
                    detail: format!("{model} is no longer listed on your signed-in plan."),
                });
                continue;
            }
        }
        if let Some(live) = find_live(live_models, model)
            && let Some(price_str) = format_price(live)
            && let Some(prev) = state.last_seen_prices.get(model)
            && prev != &price_str
        {
            alerts.push(ModelAlert {
                model: model.to_string(),
                kind: "pricing_changed".into(),
                detail: format!("{model} pricing changed ({prev} -> {price_str})."),
            });
        }
        if let Some(base) = baseline.find(model) {
            let tier_sig = tier_signature(base);
            if let Some(prev) = state.last_seen_tiers.get(model)
                && prev != &tier_sig
            {
                alerts.push(ModelAlert {
                    model: model.to_string(),
                    kind: "tier_shift".into(),
                    detail: format!("{model} baseline tier shifted."),
                });
            }
        }
    }
    alerts
}

/// Security invariant: `unverified_signal` NEVER relaxes `Maker::Unknown` fail-closed guards or review floors.
pub fn security_floor_preserved(
    maker: &Maker,
    review_deep_required: bool,
    _findings: &ScoutFindings,
) -> (bool, bool) {
    (maker.is_unknown(), review_deep_required)
}

fn tier_rank(tier: CohortTier) -> Option<u8> {
    match tier {
        CohortTier::Top => Some(4),
        CohortTier::Strong => Some(3),
        CohortTier::Ok => Some(2),
        CohortTier::Weak => Some(1),
        CohortTier::Unknown => None,
    }
}

fn tier_signature(model: &BaselineModel) -> String {
    SkillAxis::ALL
        .iter()
        .filter_map(|axis| {
            model
                .tiers
                .get(axis)
                .map(|t| format!("{}:{t:?}", axis.as_str()))
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn find_live<'a>(live_models: &'a [OpenRouterModel], model: &str) -> Option<&'a OpenRouterModel> {
    let needle = model.trim().to_ascii_lowercase();
    live_models
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(&needle))
        .or_else(|| {
            live_models.iter().find(|m| {
                m.id.split_once('/')
                    .is_some_and(|(_, slug)| slug.eq_ignore_ascii_case(&needle))
            })
        })
}

fn format_price(live: &OpenRouterModel) -> Option<String> {
    let p = live.pricing.prompt?;
    let c = live.pricing.completion?;
    Some(format!(
        "${:.2}/${:.2} per 1M",
        p * 1_000_000.0,
        c * 1_000_000.0
    ))
}

fn compare_axes_line(
    cand: Option<&BaselineModel>,
    curr: Option<&BaselineModel>,
    current_label: Option<&str>,
) -> String {
    let (mut better, mut worse, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for axis in SkillAxis::ALL {
        let ct = cand
            .and_then(|m| m.tiers.get(&axis).copied())
            .unwrap_or(CohortTier::Unknown);
        let rt = curr
            .and_then(|m| m.tiers.get(&axis).copied())
            .unwrap_or(CohortTier::Unknown);
        match (tier_rank(ct), tier_rank(rt)) {
            (Some(a), Some(b)) if a > b => better.push(axis.as_str()),
            (Some(a), Some(b)) if a < b => worse.push(axis.as_str()),
            (Some(_), Some(_)) => {}
            _ => unknown.push(axis.as_str()),
        }
    }
    let fmt = |v: &[&str]| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.join(", ")
        }
    };
    match current_label {
        Some(cur) => format!(
            "vs {cur} — Better: {} · Worse: {} · Unknown: {}",
            fmt(&better),
            fmt(&worse),
            fmt(&unknown)
        ),
        None => format!(
            "Baseline axes — Better: {} · Worse: {} · Unknown: {}",
            fmt(&better),
            fmt(&worse),
            fmt(&unknown)
        ),
    }
}

fn facts_line(
    cand_base: Option<&BaselineModel>,
    cand_live: Option<&OpenRouterModel>,
    findings: Option<&ScoutFindings>,
) -> String {
    let mut parts = Vec::new();
    if let Some(ctx) = cand_live.and_then(|m| m.context_length) {
        parts.push(format!("Context: {}k", ctx / 1000));
    }
    if let Some(price) = cand_live.and_then(format_price) {
        parts.push(format!("Price: {price}"));
    }
    let watchout = findings
        .and_then(|f| f.watchouts.first())
        .or_else(|| cand_base.and_then(|b| b.watchouts.first()));
    if let Some(w) = watchout {
        parts.push(format!("Watchout: {}", sanitize_line(w, 90)));
    } else if cand_base.is_some_and(|b| b.grounding_required) {
        parts.push("Watchout: grounding required for factual claims".into());
    }
    if parts.is_empty() {
        "Facts: no cached pricing or context metadata yet (use Check online to fetch).".into()
    } else {
        parts.join(" · ")
    }
}

fn lineage_line(
    cand_base: Option<&BaselineModel>,
    current_model: Option<&str>,
    findings: Option<&ScoutFindings>,
    candidate_local: Option<&LocalModelSummary>,
    current_local: Option<(&str, &LocalModelSummary)>,
) -> String {
    if let Some(local) = candidate_local {
        return format!(
            "Local: {} (benchmark tie-break weight {:.2}; direct adoption, no trial burn).",
            local.raw_counts, local.tie_break_weight
        );
    }
    let supersedes = findings
        .and_then(|f| f.supersedes.as_deref())
        .or_else(|| {
            let cur = current_model?;
            cand_base?
                .supersedes
                .iter()
                .find(|s| s.eq_ignore_ascii_case(cur))
                .map(String::as_str)
        })
        .or_else(|| cand_base.and_then(|b| b.supersedes.first().map(String::as_str)));
    let summary = findings.and_then(|f| f.release_notes_summary.as_deref());
    let base_line = match (supersedes, summary) {
        (Some(old), Some(note)) => format!(
            "Lineage: supersedes {old} · {} (direct adoption, no trial burn).",
            sanitize_line(note, 80)
        ),
        (Some(old), None) => {
            format!("Lineage: supersedes {old}. Ready for direct adoption into real work.")
        }
        (None, Some(note)) => {
            format!(
                "Notes: {} (direct adoption, no trial burn).",
                sanitize_line(note, 96)
            )
        }
        (None, None) => {
            "Direct adoption ready: tracks real outcomes passively without synthetic trials.".into()
        }
    };
    if let Some((cur, local)) = current_local {
        return format!("Current ({cur}): {} · {base_line}", local.raw_counts);
    }
    base_line
}

fn sanitize_line(text: &str, max: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

/// Compare candidate model X strictly against the current model doing the job (max 3 lines)
/// and produce a typed 1-click `ConfigProposal::ModelAdopt` with zero synthetic trial burn.
#[allow(clippy::too_many_arguments)]
pub fn compare_model(
    candidate: &str,
    current_model: Option<&str>,
    role: &str,
    harness: &str,
    baseline: &BaselineCatalog,
    live_models: &[OpenRouterModel],
    findings: Option<&ScoutFindings>,
) -> Result<ScoutReport, String> {
    compare_model_with_stats(
        candidate,
        current_model,
        role,
        harness,
        baseline,
        live_models,
        findings,
        None,
        0,
    )
}

/// Compare candidate model X against the current model, incorporating Layer 3 local scoreboard stats
/// and 90-day benchmark tie-break decay when available.
#[allow(clippy::too_many_arguments)]
pub fn compare_model_with_stats(
    candidate: &str,
    current_model: Option<&str>,
    role: &str,
    harness: &str,
    baseline: &BaselineCatalog,
    live_models: &[OpenRouterModel],
    findings: Option<&ScoutFindings>,
    local_stats: Option<&ModelStats>,
    now_ms: u64,
) -> Result<ScoutReport, String> {
    if !super::valid_model_id(candidate) {
        return Err("model_id_invalid".into());
    }
    let cand_base = baseline.find(candidate);
    let curr_base = current_model.and_then(|c| baseline.find(c));
    let cand_live = find_live(live_models, candidate);
    let cand_local = local_stats.and_then(|s| stats::summarize_model(s, candidate, now_ms));
    let curr_local = if cand_local.is_none() {
        current_model.and_then(|cur| {
            local_stats
                .and_then(|s| stats::summarize_model(s, cur, now_ms))
                .map(|summary| (cur, summary))
        })
    } else {
        None
    };

    let lines = vec![
        compare_axes_line(cand_base, curr_base, current_model),
        facts_line(cand_base, cand_live, findings),
        lineage_line(
            cand_base,
            current_model,
            findings,
            cand_local.as_ref(),
            curr_local.as_ref().map(|(cur, s)| (*cur, s)),
        ),
    ];

    let mut urls: BTreeSet<String> = BTreeSet::new();
    if let Some(b) = cand_base {
        urls.extend(b.source_urls.iter().cloned());
    }
    if let Some(f) = findings {
        for u in &f.source_urls {
            if u.starts_with("https://") {
                urls.insert(u.clone());
            }
        }
    }
    if urls.is_empty() {
        urls.insert("https://openrouter.ai/models".into());
    }

    let unverified_signal = findings
        .map(|f| {
            f.unverified_signal
                .iter()
                .map(|s| sanitize_line(s, 140))
                .filter(|s| !s.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default();

    let why_raw = match current_model {
        Some(cur) => format!("Adopt {candidate} for {role} (replacing {cur})"),
        None => format!("Adopt {candidate} for {role}"),
    };
    let proposal = ConfigProposal::ModelAdopt {
        role: sanitize_line(role, 40),
        harness: sanitize_line(harness, 40),
        model: candidate.to_string(),
        why: sanitize_line(&why_raw, WHY_MAX_CHARS),
    };

    let (local_stats_summary, tie_break_weight) = if let Some(ref s) = cand_local {
        (Some(s.raw_counts.clone()), Some(s.tie_break_weight))
    } else if let Some((cur, ref s)) = curr_local {
        (
            Some(format!("Current ({cur}): {}", s.raw_counts)),
            Some(s.tie_break_weight),
        )
    } else {
        (None, None)
    };

    Ok(ScoutReport {
        candidate: candidate.to_string(),
        current_model: current_model.map(String::from),
        lines,
        unverified_signal,
        source_urls: urls.into_iter().collect(),
        proposal,
        synthetic_trial_required: false,
        local_stats_summary,
        tie_break_weight,
    })
}

#[cfg(test)]
#[path = "scout_tests.rs"]
mod tests;
