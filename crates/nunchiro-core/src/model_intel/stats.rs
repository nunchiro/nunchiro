//! Layer 3: passive local workspace empirical scoreboard (`model-stats.json`).
//! Zero prompt/response text stored. Silence maps to `Unknown`. AI judge scores are never
//! accepted as owner preference. Minimum n >= 12 explicit real-work floor before demotion.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const STATS_FILE_NAME: &str = "model-stats.json";
pub const STATS_VERSION: u32 = 1;
pub const STATS_READ_MAX: u64 = 512 << 10;
pub const MIN_DEMOTION_SAMPLES: u32 = 12;
pub const TIE_BREAK_DECAY_DAYS: f64 = 90.0;

static STATS_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OwnerOutcome {
    Kept,
    KeptAfterEdits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kept_pct: Option<u8>,
    },
    Redone,
    Discarded,
    Unknown,
}

impl OwnerOutcome {
    /// Parse an explicit owner outcome signal. Silence / missing / unrecognized always maps to `Unknown`.
    pub fn from_signal(signal: Option<&str>, kept_pct: Option<u8>) -> Self {
        let Some(raw) = signal else {
            return Self::Unknown;
        };
        match raw.trim().to_ascii_lowercase().as_str() {
            "kept" => Self::Kept,
            "kept_after_edits" => Self::KeptAfterEdits {
                kept_pct: kept_pct.map(|p| p.min(100)),
            },
            "redone" => Self::Redone,
            "discarded" => Self::Discarded,
            _ => Self::Unknown,
        }
    }
}

/// Distinct origin boundary ensuring AI judge scores are never treated as owner preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferenceOrigin {
    OwnerExplicit,
    AiJudge,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CohortStats {
    pub model: String,
    pub cohort: String,
    pub level: String,
    pub kept: u32,
    pub kept_after_edits: u32,
    pub redone: u32,
    pub discarded: u32,
    pub unknown: u32,
    #[serde(default)]
    pub kept_pct_sum: u64,
    #[serde(default)]
    pub kept_pct_count: u32,
    #[serde(default)]
    pub first_recorded_at_ms: u64,
}

impl CohortStats {
    /// Explicit non-`Unknown` real-work outcome count.
    pub fn explicit_samples(&self) -> u32 {
        self.kept
            .saturating_add(self.kept_after_edits)
            .saturating_add(self.redone)
            .saturating_add(self.discarded)
    }

    /// Positive outcomes (`Kept` + `KeptAfterEdits`).
    pub fn positive_samples(&self) -> u32 {
        self.kept.saturating_add(self.kept_after_edits)
    }

    /// Raw-count summary string (e.g. `"9 of 12 kept"`), never bare percentages.
    pub fn format_raw_counts(&self) -> String {
        format!(
            "{} of {} kept",
            self.positive_samples(),
            self.explicit_samples()
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemotionSuggestion {
    pub model: String,
    pub cohort: String,
    pub level: String,
    pub kept: u32,
    pub total: u32,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlindPickRecord {
    pub winner: String,
    pub loser: String,
    pub cohort: String,
    pub wins: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelStats {
    pub version: u32,
    #[serde(default)]
    pub cohorts: BTreeMap<String, CohortStats>,
    #[serde(default)]
    pub blind_picks: BTreeMap<String, BlindPickRecord>,
}

impl Default for ModelStats {
    fn default() -> Self {
        Self {
            version: STATS_VERSION,
            cohorts: BTreeMap::new(),
            blind_picks: BTreeMap::new(),
        }
    }
}

pub fn stats_path(home: &Path) -> PathBuf {
    home.join(STATS_FILE_NAME)
}

fn clean_slug(raw: &str) -> Result<String, String> {
    let norm = raw.trim().to_ascii_lowercase();
    if norm.is_empty()
        || norm.len() > 48
        || !norm
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err("model_stats_cohort_invalid".into());
    }
    Ok(norm)
}

fn load_unlocked(home: &Path) -> ModelStats {
    let Ok(file) = crate::store::open_regular(&stats_path(home)) else {
        return ModelStats::default();
    };
    let Ok(bytes) = crate::store::read_capped(file, STATS_READ_MAX) else {
        return ModelStats::default();
    };
    let Ok(parsed) = serde_json::from_slice::<ModelStats>(&bytes) else {
        return ModelStats::default();
    };
    if parsed.version != STATS_VERSION {
        return ModelStats::default();
    }
    parsed
}

fn save_unlocked(home: &Path, stats: &ModelStats) -> Result<(), String> {
    let mut clean = stats.clone();
    clean.version = STATS_VERSION;
    let bytes = serde_json::to_vec(&clean).map_err(|e| e.to_string())?;
    crate::store::write_capped(&stats_path(home), &bytes, STATS_READ_MAX)
}

/// Load `model-stats.json` safely; missing, symlinked, corrupt, or oversized files return empty.
pub fn load_stats(home: &Path) -> ModelStats {
    let _guard = STATS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked(home)
}

/// Atomically persist `model-stats.json` with mode 0600 and bounded size cap.
pub fn save_stats(home: &Path, stats: &ModelStats) -> Result<(), String> {
    let _guard = STATS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    save_unlocked(home, stats)
}

/// Record one explicit owner outcome strictly isolated by `(model, cohort, level)`.
/// Refuses `PreferenceOrigin::AiJudge`. Stores aggregate counts only (zero prompt/response text).
pub fn record_outcome(
    home: &Path,
    model: &str,
    cohort: &str,
    level: &str,
    origin: PreferenceOrigin,
    outcome: OwnerOutcome,
) -> Result<ModelStats, String> {
    record_outcome_at(
        home,
        model,
        cohort,
        level,
        origin,
        outcome,
        crate::queue::now_ms(),
    )
}

/// Record one explicit owner outcome with an explicit timestamp (`now_ms`) for 90-day decay tracking.
pub fn record_outcome_at(
    home: &Path,
    model: &str,
    cohort: &str,
    level: &str,
    origin: PreferenceOrigin,
    outcome: OwnerOutcome,
    now_ms: u64,
) -> Result<ModelStats, String> {
    if origin != PreferenceOrigin::OwnerExplicit {
        return Err("ai_judge_not_owner_preference".into());
    }
    if !super::valid_model_id(model) {
        return Err("model_id_invalid".into());
    }
    let cohort = clean_slug(cohort)?;
    let level = clean_slug(level)?;
    let key = format!("{model}|{cohort}|{level}");

    let _guard = STATS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut stats = load_unlocked(home);
    let entry = stats.cohorts.entry(key).or_insert_with(|| CohortStats {
        model: model.to_string(),
        cohort: cohort.clone(),
        level: level.clone(),
        ..CohortStats::default()
    });
    if !matches!(outcome, OwnerOutcome::Unknown) && entry.first_recorded_at_ms == 0 && now_ms > 0 {
        entry.first_recorded_at_ms = now_ms;
    }
    match outcome {
        OwnerOutcome::Kept => entry.kept = entry.kept.saturating_add(1),
        OwnerOutcome::KeptAfterEdits { kept_pct } => {
            entry.kept_after_edits = entry.kept_after_edits.saturating_add(1);
            if let Some(pct) = kept_pct {
                entry.kept_pct_sum = entry.kept_pct_sum.saturating_add(u64::from(pct.min(100)));
                entry.kept_pct_count = entry.kept_pct_count.saturating_add(1);
            }
        }
        OwnerOutcome::Redone => entry.redone = entry.redone.saturating_add(1),
        OwnerOutcome::Discarded => entry.discarded = entry.discarded.saturating_add(1),
        OwnerOutcome::Unknown => entry.unknown = entry.unknown.saturating_add(1),
    }
    save_unlocked(home, &stats)?;
    Ok(stats)
}

/// Record one owner blind pairwise pick (`winner` over `loser` within `cohort`).
pub fn record_blind_pick(
    home: &Path,
    winner: &str,
    loser: &str,
    cohort: &str,
) -> Result<ModelStats, String> {
    if !super::valid_model_id(winner) || !super::valid_model_id(loser) || winner == loser {
        return Err("model_id_invalid".into());
    }
    let cohort = clean_slug(cohort)?;
    let key = format!("{winner}|{loser}|{cohort}");

    let _guard = STATS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut stats = load_unlocked(home);
    let entry = stats
        .blind_picks
        .entry(key)
        .or_insert_with(|| BlindPickRecord {
            winner: winner.to_string(),
            loser: loser.to_string(),
            cohort: cohort.clone(),
            wins: 0,
        });
    entry.wins = entry.wins.saturating_add(1);
    save_unlocked(home, &stats)?;
    Ok(stats)
}

/// Suggest demotion only when explicit non-`Unknown` real-work count `n >= 12` and kept ratio < 50%.
pub fn suggest_demotion(stats: &CohortStats) -> Option<DemotionSuggestion> {
    let total = stats.explicit_samples();
    if total < MIN_DEMOTION_SAMPLES {
        return None;
    }
    let kept = stats.positive_samples();
    if kept.saturating_mul(2) >= total {
        return None;
    }
    Some(DemotionSuggestion {
        model: stats.model.clone(),
        cohort: stats.cohort.clone(),
        level: stats.level.clone(),
        kept,
        total,
        summary: stats.format_raw_counts(),
    })
}

/// External benchmark tie-break weight: stays 1.0 while `real_samples < 12`, then decays
/// linearly from 1.0 to 0.0 over 90 days, clamped safely against NaN / inf / negative inputs.
pub fn external_tie_break_weight(age_days: f64, real_samples: u32) -> f64 {
    if real_samples < MIN_DEMOTION_SAMPLES || age_days.is_nan() {
        return 1.0;
    }
    if age_days.is_infinite() {
        return if age_days.is_sign_positive() {
            0.0
        } else {
            1.0
        };
    }
    (1.0 - age_days / TIE_BREAK_DECAY_DAYS).clamp(0.0, 1.0)
}

const MS_PER_DAY: f64 = 86_400_000.0;

/// Compute the 90-day benchmark tie-break weight for one cohort row at `now_ms`.
pub fn cohort_tie_break_weight(row: &CohortStats, now_ms: u64) -> f64 {
    let age_days = if row.first_recorded_at_ms > 0 && now_ms > row.first_recorded_at_ms {
        (now_ms - row.first_recorded_at_ms) as f64 / MS_PER_DAY
    } else {
        0.0
    };
    external_tie_break_weight(age_days, row.explicit_samples())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalModelSummary {
    pub kept: u32,
    pub total: u32,
    pub raw_counts: String,
    pub tie_break_weight: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demotion: Option<DemotionSuggestion>,
}

fn model_matches(recorded: &str, needle: &str) -> bool {
    if recorded.eq_ignore_ascii_case(needle) {
        return true;
    }
    recorded
        .split_once('/')
        .is_some_and(|(_, slug)| slug.eq_ignore_ascii_case(needle))
        || needle
            .split_once('/')
            .is_some_and(|(_, slug)| slug.eq_ignore_ascii_case(recorded))
}

/// Aggregate local empirical outcomes for `model` at `now_ms`, applying the 90-day tie-break decay.
pub fn summarize_model(stats: &ModelStats, model: &str, now_ms: u64) -> Option<LocalModelSummary> {
    let mut kept = 0u32;
    let mut total = 0u32;
    let mut earliest_ms = 0u64;
    let mut demotion = None;
    for row in stats.cohorts.values() {
        if !model_matches(&row.model, model) {
            continue;
        }
        kept = kept.saturating_add(row.positive_samples());
        total = total.saturating_add(row.explicit_samples());
        if row.first_recorded_at_ms > 0
            && (earliest_ms == 0 || row.first_recorded_at_ms < earliest_ms)
        {
            earliest_ms = row.first_recorded_at_ms;
        }
        if demotion.is_none() {
            demotion = suggest_demotion(row);
        }
    }
    if total == 0 {
        return None;
    }
    let age_days = if earliest_ms > 0 && now_ms > earliest_ms {
        (now_ms - earliest_ms) as f64 / MS_PER_DAY
    } else {
        0.0
    };
    Some(LocalModelSummary {
        kept,
        total,
        raw_counts: format!("{kept} of {total} kept"),
        tie_break_weight: external_tie_break_weight(age_days, total),
        demotion,
    })
}

/// Passively record one owner-explicit task completion or drop outcome into `model-stats.json`.
/// Zero prompt or response text is stored; credits the task's actual recorded writer seat model.
pub fn record_task_outcome(
    home: &Path,
    model: &str,
    role: &str,
    redone_before_done: bool,
    how: &str,
) {
    let model = model.trim();
    if model.is_empty() || !super::valid_model_id(model) {
        return;
    }
    let outcome = match how {
        "done" | "merged" if redone_before_done => OwnerOutcome::KeptAfterEdits { kept_pct: None },
        "done" | "merged" => OwnerOutcome::Kept,
        _ => OwnerOutcome::Discarded,
    };
    let cohort = role
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>();
    let cohort = if cohort.is_empty() {
        "code".to_string()
    } else {
        cohort
    };
    let _ = record_outcome(
        home,
        model,
        &cohort,
        "standard",
        PreferenceOrigin::OwnerExplicit,
        outcome,
    );
}

#[cfg(test)]
#[path = "stats_tests.rs"]
mod tests;
