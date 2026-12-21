//! Structured diffs are derived from the settings the owner would edit.
use super::{ModelAdoptAsk, OwnerAsk};
use crate::api::AgentKind;
use crate::model_intel::{baseline, openrouter, scout, stats, valid_model_id};
use crate::roles::{Role, Roles};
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

fn parse_harness(harness: &str) -> Result<(AgentKind, Option<String>), String> {
    let h = harness.trim().to_ascii_lowercase();
    match h.as_str() {
        "claude" => Ok((AgentKind::Claude, None)),
        "codex" => Ok((AgentKind::Codex, None)),
        "openrouter" => Ok((AgentKind::Acp, Some("openrouter".into()))),
        _ => {
            if let Some(agent) = h.strip_prefix("acp:")
                && crate::approval::valid_name(agent)
            {
                return Ok((AgentKind::Acp, Some(agent.to_string())));
            }
            Err("model_harness_invalid".into())
        }
    }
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
            if !valid_model_id(&model) {
                return Err("model_id_invalid".into());
            }
            let _ = parse_harness(&harness)?;
            let roles = Roles::open(home).list()?;
            let current = roles
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(role.trim()))
                .ok_or_else(|| "model_role_unknown".to_string())?;
            Ok(OwnerAsk::ConfigChange {
                before: Style::Balanced,
                after: Style::Balanced,
                why,
                expected: roles_etag(&roles),
                model_adopt: Some(ModelAdoptAsk {
                    role: current.name.clone(),
                    harness: harness.trim().to_ascii_lowercase(),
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
    let Some(mut role) = roles
        .into_iter()
        .find(|r| r.name.eq_ignore_ascii_case(&adopt.role))
    else {
        return Err("config_changed".into());
    };
    let (kind, agent) = parse_harness(&adopt.harness)?;
    role.kind = kind;
    role.agent = agent;
    role.model = Some(adopt.model.clone());
    store.save(role)?;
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
                .map(|a| {
                    if a == "openrouter" {
                        "openrouter".to_string()
                    } else {
                        format!("acp:{a}")
                    }
                })
                .unwrap_or_else(|| "openrouter".to_string()),
            AgentKind::Shell => "openrouter".to_string(),
        };
        return (builder.name.clone(), harness, builder.model.clone());
    }
    ("Builder".into(), "openrouter".into(), None)
}

fn harness_for_model(model: &str, fallback_harness: &str) -> String {
    if model.contains('/') {
        return "openrouter".into();
    }
    if matches!(model, "opus" | "sonnet" | "haiku" | "fable") {
        return "claude".into();
    }
    if model.starts_with("gpt-") {
        return "codex".into();
    }
    fallback_harness.to_string()
}

pub(crate) fn model_intel(home: &Path, seen_on_plan: &[String]) -> Result<Value, String> {
    let catalog = baseline::bundled_baseline()?;
    let cache = openrouter::load_cache(home);
    let state = scout::load_state(home);
    let mut discovery = scout::discover_unseen(seen_on_plan, &state);
    discovery.alerts = scout::detect_existing_alerts(seen_on_plan, &state, &catalog, &cache.models);
    let stats_store = stats::load_stats(home);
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

pub(crate) fn model_scout(home: &Path, model: &str, refresh: bool) -> Result<Value, String> {
    if !valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    let catalog = baseline::bundled_baseline()?;
    let mut cache = openrouter::load_cache(home);
    let mut refresh_error: Option<String> = None;
    if refresh {
        match openrouter::refresh_cache(home, super::now_ms()) {
            Ok(fresh) => cache = fresh,
            Err(e) => refresh_error = Some(e),
        }
    }
    let (role, default_harness, current_model) = default_target_role(home);
    let harness = harness_for_model(model, &default_harness);
    let report = scout::compare_model(
        model,
        current_model.as_deref(),
        &role,
        &harness,
        &catalog,
        &cache.models,
        None,
    )?;
    Ok(json!({
        "report": report,
        "refreshed": refresh && refresh_error.is_none(),
        "refresh_error": refresh_error,
        "cache_fetched_at_ms": cache.fetched_at_ms,
    }))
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
