//! Structured diffs are derived from the settings the owner would edit.
use super::{ModelAdoptAsk, OwnerAsk};
use crate::api::AgentKind;
use crate::model_intel::{baseline, openrouter, scout, stats, valid_model_id};
use crate::roles::{Role, Roles};
use crate::staffing::taxonomy::SeatKind;
use nunchiro_wire::staffing::{ConfigProposal, Style};
use serde_json::{Value, json};
use std::path::Path;

pub(crate) fn etag(file: &Value) -> String {
    crate::library::scan::sha256_hex(file.to_string().as_bytes())
}

fn roles_etag(roles: &[Role]) -> String {
    let serialized = serde_json::to_vec(roles).unwrap_or_default();
    crate::library::scan::sha256_hex(&serialized)
}

fn check_why(why: &str) -> Result<(), String> {
    if why.trim().is_empty() || why.chars().count() > 160 || why.chars().any(char::is_control) {
        return Err("config_reason_invalid".into());
    }
    Ok(())
}

/// Resolve a launchable harness name to `(AgentKind, Option<acp_agent>, canonical_harness)`.
/// Service providers (e.g. `openrouter`) are never launchable ACP agents.
pub(crate) fn parse_harness(
    home: &Path,
    harness: &str,
) -> Result<(AgentKind, Option<String>, String), String> {
    let h = harness.trim().to_ascii_lowercase();
    match h.as_str() {
        "claude" => Ok((AgentKind::Claude, None, "claude".into())),
        "codex" => Ok((AgentKind::Codex, None, "codex".into())),
        _ => {
            if let Some(agent) = h.strip_prefix("acp:")
                && crate::approval::valid_name(agent)
                && !crate::acp::is_known_service(agent)
                && crate::acp::config::find(home, agent).is_ok()
            {
                return Ok((
                    AgentKind::Acp,
                    Some(agent.to_string()),
                    format!("acp:{agent}"),
                ));
            }
            Err("model_harness_invalid".into())
        }
    }
}

fn check_not_media_generator(home: &Path, model: &str) -> Result<(), String> {
    if baseline::bundled_baseline()
        .ok()
        .and_then(|c| c.find(model).map(|m| m.seat_kind))
        == Some(SeatKind::MediaGenerator)
    {
        return Err("model_not_agent_seat".into());
    }
    let cache = openrouter::load_cache(home);
    if cache.models.iter().any(|m| {
        (m.id.eq_ignore_ascii_case(model)
            || m.id
                .split_once('/')
                .is_some_and(|(_, slug)| slug.eq_ignore_ascii_case(model)))
            && !m.output_modalities.is_empty()
            && !m.output_modalities.iter().any(|out| out == "text")
    }) {
        return Err("model_not_agent_seat".into());
    }
    Ok(())
}

fn build_adopted_role(
    home: &Path,
    current: &Role,
    harness: &str,
    model: &str,
) -> Result<(Role, String), String> {
    if !valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    check_not_media_generator(home, model)?;
    let (kind, agent, canonical_harness) = parse_harness(home, harness)?;
    let mut candidate = current.clone();
    if candidate.kind != kind || candidate.agent != agent || kind == AgentKind::Acp {
        candidate.effort = None;
    }
    candidate.kind = kind;
    candidate.agent = agent;
    candidate.model = Some(model.to_string());
    let checked = match crate::roles::checked(candidate.clone()) {
        Ok(role) => role,
        Err(err) if err == "unknown effort for this model" && candidate.effort.is_some() => {
            candidate.effort = None;
            crate::roles::checked(candidate)?
        }
        Err(err) => return Err(err),
    };
    Ok((checked, canonical_harness))
}

pub(crate) fn propose(
    file: &Value,
    home: &Path,
    proposal: ConfigProposal,
) -> Result<OwnerAsk, String> {
    match proposal {
        ConfigProposal::Style { value: after, why } => {
            check_why(&why)?;
            let before = serde_json::from_value(file["features"]["team.style"].clone())
                .unwrap_or(Style::Balanced);
            Ok(OwnerAsk::ConfigChange {
                before,
                after,
                why,
                expected: etag(file),
                model_adopt: None,
            })
        }
        ConfigProposal::ModelAdopt {
            role,
            harness,
            model,
            why,
        } => {
            check_why(&why)?;
            let roles = Roles::open(home).list()?;
            let current = roles
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(role.trim()))
                .ok_or_else(|| "model_role_unknown".to_string())?;
            let (_, canonical_harness) = build_adopted_role(home, current, &harness, &model)?;
            Ok(OwnerAsk::ConfigChange {
                before: Style::Balanced,
                after: Style::Balanced,
                why,
                expected: roles_etag(&roles),
                model_adopt: Some(ModelAdoptAsk {
                    role: current.name.clone(),
                    harness: canonical_harness,
                    before_model: current.model.clone(),
                    model,
                }),
            })
        }
    }
}

/// Apply an owner-approved `ModelAdopt` proposal to `roles.json` without relaxing review floors,
/// cross-maker rules, or `authority::meet()`.
pub(crate) fn apply_model_adopt(
    home: &Path,
    adopt: &ModelAdoptAsk,
    expected: &str,
    hash: &str,
) -> Result<(), String> {
    if expected != hash {
        return Err("config_changed".into());
    }
    let store = Roles::open(home);
    let roles = store.list()?;
    if roles_etag(&roles) != hash {
        return Err("config_changed".into());
    }
    let Some(current) = roles
        .into_iter()
        .find(|r| r.name.eq_ignore_ascii_case(&adopt.role))
    else {
        return Err("config_changed".into());
    };
    let (updated, _) = build_adopted_role(home, &current, &adopt.harness, &adopt.model)?;
    store.save(updated)?;
    let _ = scout::mark_adopted(home, &adopt.model);
    Ok(())
}

pub(crate) fn forget_pace(home: &Path) -> Result<Value, String> {
    crate::usage::history::forget(home)?;
    Ok(json!({ "forgotten": true }))
}

fn default_target_role(home: &Path) -> (String, String, Option<String>) {
    let roles = Roles::open(home).list().unwrap_or_default();
    if let Some(builder) = roles
        .iter()
        .find(|r| r.name.eq_ignore_ascii_case("Builder"))
        .or_else(|| roles.first())
    {
        let harness = match builder.kind {
            AgentKind::Claude => "claude".to_string(),
            AgentKind::Codex => "codex".to_string(),
            AgentKind::Acp => builder
                .agent
                .as_deref()
                .filter(|a| !crate::acp::is_known_service(a))
                .map(|a| format!("acp:{a}"))
                .unwrap_or_else(|| "claude".to_string()),
            AgentKind::Shell => "claude".to_string(),
        };
        return (builder.name.clone(), harness, builder.model.clone());
    }
    ("Builder".into(), "claude".into(), None)
}

fn harness_for_model(home: &Path, model: &str, fallback_harness: &str) -> String {
    if matches!(model, "opus" | "sonnet" | "haiku" | "fable") {
        return "claude".into();
    }
    if crate::agent_models::codex()
        .iter()
        .chain(&crate::agent_models::fallback())
        .any(|m| m.value == model)
    {
        return "codex".into();
    }
    if let Ok((_, _, canonical)) = parse_harness(home, fallback_harness) {
        let accepted = Roles::open(home)
            .list()
            .ok()
            .and_then(|roles| {
                roles
                    .iter()
                    .find(|r| r.name.eq_ignore_ascii_case("Builder"))
                    .or_else(|| roles.first())
                    .cloned()
            })
            .is_none_or(|role| build_adopted_role(home, &role, &canonical, model).is_ok());
        if accepted {
            return canonical;
        }
    }
    if let Ok(entries) = crate::acp::config::load(home)
        && let Some(entry) = entries
            .into_iter()
            .find(|e| !crate::acp::is_known_service(&e.name))
    {
        return format!("acp:{}", entry.name);
    }
    "claude".into()
}

pub(crate) fn model_intel(
    home: &Path,
    seen_on_plan: &[scout::ObservedModel],
) -> Result<Value, String> {
    let catalog = baseline::bundled_baseline()?;
    let cache = openrouter::load_cache(home);
    let roles = Roles::open(home).list().unwrap_or_default();
    let configured_models: Vec<String> = roles.iter().filter_map(|r| r.model.clone()).collect();
    let state = scout::ensure_baseline_seeded(
        home,
        seen_on_plan,
        &configured_models,
        &catalog,
        &cache.models,
    );
    let mut discovery = scout::discover_unseen_observed(seen_on_plan, &state);
    let seen_ids: Vec<String> = seen_on_plan.iter().map(|m| m.model.clone()).collect();
    discovery.alerts = scout::detect_existing_alerts(&seen_ids, &state, &catalog, &cache.models);
    let stats_store = stats::load_stats(home);
    let now = super::now_ms();
    let scoreboard: Vec<Value> = stats_store
        .cohorts
        .values()
        .map(|row| {
            json!({
                "model": row.model,
                "cohort": row.cohort,
                "level": row.level,
                "kept": row.positive_samples(),
                "total": row.explicit_samples(),
                "unknown": row.unknown,
                "raw_counts": row.format_raw_counts(),
                "tie_break_weight": stats::cohort_tie_break_weight(row, now),
                "demotion": stats::suggest_demotion(row),
            })
        })
        .collect();
    let (default_role, default_harness, current_model) = default_target_role(home);
    Ok(json!({
        "discovery": discovery,
        "baseline_version": catalog.version,
        "baseline_count": catalog.models.len(),
        "sources": catalog.sources,
        "cache_fetched_at_ms": cache.fetched_at_ms,
        "cache_count": cache.models.len(),
        "default_role": default_role,
        "default_harness": default_harness,
        "current_model": current_model,
        "stats": scoreboard,
        "blind_picks": stats_store.blind_picks.values().collect::<Vec<_>>(),
    }))
}

fn build_scout_reply(
    home: &Path,
    model: &str,
    catalog: &baseline::BaselineCatalog,
    cache: &openrouter::OpenRouterCache,
    refreshed: bool,
    refresh_error: Option<String>,
) -> Result<Value, String> {
    let (role, default_harness, current_model) = default_target_role(home);
    let harness = harness_for_model(home, model, &default_harness);
    let stats_store = stats::load_stats(home);
    let report = scout::compare_model_with_stats(
        model,
        current_model.as_deref(),
        &role,
        &harness,
        catalog,
        &cache.models,
        None,
        Some(&stats_store),
        super::now_ms(),
    )?;
    Ok(json!({
        "report": report,
        "refreshed": refreshed,
        "refresh_error": refresh_error,
        "cache_fetched_at_ms": cache.fetched_at_ms,
    }))
}

/// Offline-only scout comparison using Layer 1 baseline, local cache, and Layer 3 scoreboard.
pub(crate) fn model_scout_offline(home: &Path, model: &str) -> Result<Value, String> {
    if !valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    let catalog = baseline::bundled_baseline()?;
    let cache = openrouter::load_cache(home);
    build_scout_reply(home, model, &catalog, &cache, false, None)
}

/// Off-lock scout handler: runs optional OpenRouter HTTPS refresh outside the `Sessions` lock.
pub(crate) fn model_scout_off_lock(
    home: &Path,
    model: &str,
    refresh: bool,
) -> Result<Value, String> {
    if !valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    let catalog = baseline::bundled_baseline()?;
    let mut cache = openrouter::load_cache(home);
    let mut refresh_error: Option<String> = None;
    if refresh {
        match openrouter::refresh_cache(home, super::now_ms()) {
            Ok(fresh) => {
                let _ = scout::seed_missing_metadata(home, &catalog, &fresh.models);
                cache = fresh;
            }
            Err(e) => refresh_error = Some(e),
        }
    }
    build_scout_reply(
        home,
        model,
        &catalog,
        &cache,
        refresh && refresh_error.is_none(),
        refresh_error,
    )
}

#[cfg(test)]
pub(crate) fn model_scout(home: &Path, model: &str, refresh: bool) -> Result<Value, String> {
    model_scout_off_lock(home, model, refresh)
}

pub(crate) fn model_ignore(home: &Path, model: &str) -> Result<Value, String> {
    let state = scout::ignore_model(home, model)?;
    Ok(json!({
        "ignored": model,
        "ignored_count": state.ignored_models.len(),
    }))
}

pub(crate) fn model_outcome(
    home: &Path,
    model: &str,
    cohort: &str,
    level: &str,
    outcome: &str,
    kept_pct: Option<u8>,
) -> Result<Value, String> {
    let parsed = stats::OwnerOutcome::from_signal(Some(outcome), kept_pct);
    let updated = stats::record_outcome(
        home,
        model,
        cohort,
        level,
        stats::PreferenceOrigin::OwnerExplicit,
        parsed,
    )?;
    let key = format!(
        "{model}|{}|{}",
        cohort.trim().to_ascii_lowercase(),
        level.trim().to_ascii_lowercase()
    );
    let row = updated.cohorts.get(&key);
    Ok(json!({
        "recorded": true,
        "raw_counts": row.map(stats::CohortStats::format_raw_counts),
        "demotion": row.and_then(stats::suggest_demotion),
    }))
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
