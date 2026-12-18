//! Zero-token diff-aware `alongside` routines.
//!
//! Routine specs live in an HMAC-SHA256 sealed sidecar (`<home>/schedule/alongside.json`) under
//! `schedule.key`, keeping legacy `<home>/schedules.json` byte-compatible and rollback-safe.
//! Per-routine run state and snapshots live separately in `<home>/schedule/alongside-state/`
//! so runtime ticks never rewrite or weaken the owner-sealed specification.

mod engine;
mod fetch;
mod hook;
mod sidecar;

pub use engine::{
    canonicalize_value, commit_run, diff_keyed_records, diff_output_items, evaluate_tick,
    format_diff_appendix, format_diff_appendix_with_current, hash_items, normalize_items,
    should_notify,
};
pub use fetch::{CoreFetcher, CoreSnapshot, SourceFetcher};
pub(crate) use hook::{
    commit_after_start, eval_before_start, on_schedule_remove, on_schedule_replace,
    preflight_schedule_change,
};
pub use sidecar::{
    AlongsideStore, CACHE_DIR, DEFAULT_MIN_FORCE_HOURS, FILE_MAX, MAX_FORCE_HOURS, MAX_ROUTINES,
    SIDECAR_DIR, SIDECAR_FILE, SKIPPED_UNCHANGED, STATE_DIR, load_state, save_state, sidecar_path,
    state_path, valid_page_id,
};
pub(crate) use sidecar::{remove_state, validate_config};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Execution mode for a schedule's alongside routine configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RoutineMode {
    /// Standard schedule behavior: always wakes the seat when due.
    Standard,
    /// Diff-aware alongside mode: Stage-1 0-token input hash skip + Stage-2 keyed diff.
    #[default]
    Alongside,
}

impl RoutineMode {
    pub fn parse(word: &str) -> Result<Self, String> {
        match word.trim().to_ascii_lowercase().as_str() {
            "standard" => Ok(Self::Standard),
            "alongside" => Ok(Self::Alongside),
            _ => Err("routine mode must be `alongside` or `standard`".into()),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Alongside => "alongside",
        }
    }
}

/// Closed set of deterministic built-in Stage-1 input sources (never arbitrary shell commands).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum InputSource {
    #[serde(rename = "digest")]
    Digest,
    #[serde(rename = "loops")]
    Loops,
    #[serde(rename = "outbox")]
    Outbox,
    #[serde(rename = "schedule_failures")]
    ScheduleFailures,
    #[serde(rename = "prs")]
    Prs,
    #[serde(rename = "calendar:today")]
    CalendarToday,
    #[serde(rename = "calendar:tomorrow")]
    CalendarTomorrow,
    #[serde(rename = "reminders:due")]
    RemindersDue,
}

impl InputSource {
    pub fn parse(word: &str) -> Result<Self, String> {
        match word.trim() {
            "digest" => Ok(Self::Digest),
            "loops" => Ok(Self::Loops),
            "outbox" => Ok(Self::Outbox),
            "schedule_failures" => Ok(Self::ScheduleFailures),
            "prs" => Ok(Self::Prs),
            "calendar:today" => Ok(Self::CalendarToday),
            "calendar:tomorrow" => Ok(Self::CalendarTomorrow),
            "reminders:due" => Ok(Self::RemindersDue),
            _ => Err(format!("unknown routine input source: {word:?}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Digest => "digest",
            Self::Loops => "loops",
            Self::Outbox => "outbox",
            Self::ScheduleFailures => "schedule_failures",
            Self::Prs => "prs",
            Self::CalendarToday => "calendar:today",
            Self::CalendarTomorrow => "calendar:tomorrow",
            Self::RemindersDue => "reminders:due",
        }
    }

    pub(crate) fn cache_filename(self) -> Option<&'static str> {
        match self {
            Self::CalendarToday => Some("calendar-today.json"),
            Self::CalendarTomorrow => Some("calendar-tomorrow.json"),
            Self::RemindersDue => Some("reminders-due.json"),
            _ => None,
        }
    }
}

/// Owner-sealed routine specification stored in `<home>/schedule/alongside.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AlongsideConfig {
    pub entry_id: String,
    #[serde(default)]
    pub mode: RoutineMode,
    pub inputs: Vec<InputSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_force_hours: Option<u32>,
    #[serde(default)]
    pub seal: String,
}

/// RPC actions for inspecting and configuring alongside routines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "RoutineAction"))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    List,
    Status {
        entry_id: String,
    },
    Set {
        entry_id: String,
        #[serde(default)]
        mode: RoutineMode,
        inputs: Vec<InputSource>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_force_hours: Option<u32>,
    },
    Clear {
        entry_id: String,
    },
}

impl Action {
    /// True when the action mutates the owner-sealed sidecar (`Set` or `Clear`).
    pub fn is_mutation(&self) -> bool {
        matches!(self, Self::Set { .. } | Self::Clear { .. })
    }
}

/// One normalized, keyed record produced by a deterministic fetcher or page output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct KeyedItem {
    pub id: String,
    pub source: InputSource,
    pub payload: Value,
}

/// One keyed record whose canonical payload changed between snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ChangedItem {
    pub id: String,
    pub source: InputSource,
    pub before: Value,
    pub after: Value,
}

/// Source that failed or timed out on a tick; its prior snapshot items are preserved as stale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct StaleSource {
    pub source: InputSource,
    pub reason: String,
}

/// Stage-2 structured diff between two keyed snapshots.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct KeyedDiff {
    pub added: Vec<KeyedItem>,
    pub changed: Vec<ChangedItem>,
    pub removed: Vec<KeyedItem>,
    pub stale_sources: Vec<StaleSource>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dropped_items: usize,
}

impl KeyedDiff {
    pub fn is_empty_delta(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }

    pub fn counts(&self) -> DiffCounts {
        DiffCounts {
            added: self.added.len(),
            changed: self.changed.len(),
            removed: self.removed.len(),
            stale_sources: self.stale_sources.len(),
        }
    }
}

/// Compact summary counts of a Stage-2 keyed diff.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DiffCounts {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub stale_sources: usize,
}

/// Outcome recorded on a routine's most recent tick evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LastCheckOutcome {
    SkippedUnchanged,
    SkippedWithStale,
    WokeInitial,
    WokeDiff,
    WokeMinForce,
    WokeForced,
}

/// Persisted runtime state for one routine in `<home>/schedule/alongside-state/<entry_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineState {
    pub version: u32,
    pub entry_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_completed_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_input_hash: Option<String>,
    #[serde(default)]
    pub skipped_runs: u64,
    #[serde(default)]
    pub woken_runs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<LastCheckOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale_sources: Vec<StaleSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<KeyedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_diff_counts: Option<DiffCounts>,
}

impl RoutineState {
    pub fn empty(entry_id: &str) -> Self {
        Self {
            version: 1,
            entry_id: entry_id.into(),
            last_checked_at: None,
            last_completed_at: None,
            last_input_hash: None,
            skipped_runs: 0,
            woken_runs: 0,
            last_outcome: None,
            stale_sources: vec![],
            items: vec![],
            last_diff_counts: None,
        }
    }

    pub fn summary(&self) -> RoutineStateSummary {
        RoutineStateSummary {
            last_checked_at: self.last_checked_at,
            last_completed_at: self.last_completed_at,
            last_input_hash: self.last_input_hash.clone(),
            skipped_runs: self.skipped_runs,
            woken_runs: self.woken_runs,
            last_outcome: self.last_outcome,
            stale_sources: self.stale_sources.clone(),
            cached_items: self.items.len(),
            last_diff_counts: self.last_diff_counts,
            state_error: None,
        }
    }
}

/// Compact runtime status summary returned by RPCs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RoutineStateSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_completed_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_input_hash: Option<String>,
    #[serde(default)]
    pub skipped_runs: u64,
    #[serde(default)]
    pub woken_runs: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<LastCheckOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale_sources: Vec<StaleSource>,
    #[serde(default)]
    pub cached_items: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_diff_counts: Option<DiffCounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_error: Option<String>,
}

/// Combined spec + status view returned by `Reply::Routines`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RoutineView {
    pub config: AlongsideConfig,
    pub state: RoutineStateSummary,
}

/// Why Stage-1 / Stage-2 decided to wake the LLM seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeReason {
    InitialBaseline,
    DiffChanged,
    MinForceElapsed,
    OwnerForced,
}

/// Result of evaluating one due routine tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickDecision {
    Skip {
        input_hash: String,
        stale_sources: Vec<StaleSource>,
        reason: String,
    },
    Wake {
        reason: WakeReason,
        input_hash: String,
        diff: KeyedDiff,
        prompt_appendix: String,
        pending_state: Box<RoutineState>,
    },
}

/// Loads one routine's summary, surfacing any state load error in `state_error`.
pub(crate) fn state_summary(home: &Path, entry_id: &str) -> RoutineStateSummary {
    match load_state(home, entry_id) {
        Ok(s) => s.summary(),
        Err(why) => {
            let line = why.split_whitespace().collect::<Vec<_>>().join(" ");
            RoutineStateSummary {
                state_error: Some(line.chars().take(200).collect()),
                ..RoutineStateSummary::default()
            }
        }
    }
}

/// Builds `RoutineView` rows for all configured alongside routines (optionally filtered to `allowed_ids`).
pub fn views(
    home: &Path,
    allowed_ids: Option<&BTreeSet<String>>,
) -> Result<Vec<RoutineView>, String> {
    let store = AlongsideStore::load(home)?;
    Ok(store
        .list()
        .iter()
        .filter(|cfg| allowed_ids.is_none_or(|ids| ids.contains(&cfg.entry_id)))
        .map(|cfg| RoutineView {
            config: cfg.clone(),
            state: state_summary(home, &cfg.entry_id),
        })
        .collect())
}
