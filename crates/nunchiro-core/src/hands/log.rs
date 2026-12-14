//! Bounded in-memory step log and latest AX outline cache for the Hands Control Pane.
//!
//! Lives in L2 (`domains`) with zero disk persistence so restarts start with an empty, honest view.
use super::witness::ElementRing;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Maximum number of step log entries retained in the ring buffer per home.
pub const MAX_LOG_ENTRIES: usize = 100;
/// Maximum number of AX outline nodes cached from the latest Snapshot.
const MAX_OUTLINE_NODES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepLogStatus {
    Ok,
    Handoff,
    Refused,
    MayHaveRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AxOutlineNode {
    pub index: u32,
    pub role: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestAxOutline {
    pub bundle_id: String,
    pub window_title: String,
    pub ts_ms: u64,
    pub nodes: Vec<AxOutlineNode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepLogEntry {
    pub id: u64,
    pub ts_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub bundle_id: String,
    pub verb: String,
    pub status: StepLogStatus,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring_png_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ring: Option<ElementRing>,
}

#[derive(Default)]
struct LogState {
    next_id: u64,
    entries: VecDeque<StepLogEntry>,
    latest_ax_outline: Option<LatestAxOutline>,
}

#[derive(Default)]
pub struct HandsStepLog {
    state: Mutex<LogState>,
}

/// Returns the isolated per-home `HandsStepLog`.
pub fn for_home(home: &Path) -> Arc<HandsStepLog> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<HandsStepLog>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

/// Extracts bounded `[index] role · label` outline nodes from a Snapshot helper response.
pub fn parse_ax_outline(data: &Value) -> Vec<AxOutlineNode> {
    let Some(elements) = data.get("elements").and_then(Value::as_array) else {
        return Vec::new();
    };
    elements
        .iter()
        .take(MAX_OUTLINE_NODES)
        .filter_map(|el| {
            let index = u32::try_from(el.get("index")?.as_u64()?).ok()?;
            let role = el
                .get("role")
                .and_then(Value::as_str)
                .map(|s| super::step::clean_line(s, 64))
                .unwrap_or_default();
            let raw_label = el
                .get("label")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    el.get("title")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                })
                .or_else(|| {
                    el.get("description")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                })
                .or_else(|| el.get("identifier").and_then(Value::as_str))
                .unwrap_or("");
            let label = super::step::clean_line(raw_label, 120);
            Some(AxOutlineNode { index, role, label })
        })
        .collect()
}

/// Input arguments for appending one entry to `HandsStepLog`.
pub struct NewStepLog {
    pub ts_ms: u64,
    pub session_id: Option<String>,
    pub bundle_id: String,
    pub verb: String,
    pub status: StepLogStatus,
    pub summary: String,
    pub ring_png_id: Option<String>,
    pub ring: Option<ElementRing>,
}

impl HandsStepLog {
    pub fn record(&self, input: NewStepLog) -> StepLogEntry {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.next_id = s.next_id.saturating_add(1);
        let entry = StepLogEntry {
            id: s.next_id,
            ts_ms: input.ts_ms,
            session_id: input.session_id,
            bundle_id: super::step::clean_line(&input.bundle_id, 128),
            verb: super::step::clean_line(&input.verb, 64),
            status: input.status,
            summary: super::step::clean_line(&input.summary, 200),
            ring_png_id: input.ring_png_id,
            ring: input.ring,
        };
        if s.entries.len() >= MAX_LOG_ENTRIES {
            s.entries.pop_front();
        }
        s.entries.push_back(entry.clone());
        entry
    }

    pub fn set_ax_outline(
        &self,
        bundle_id: String,
        window_title: String,
        ts_ms: u64,
        nodes: Vec<AxOutlineNode>,
    ) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.latest_ax_outline = Some(LatestAxOutline {
            bundle_id: super::step::clean_line(&bundle_id, 128),
            window_title: super::step::clean_line(&window_title, 160),
            ts_ms,
            nodes,
        });
    }

    /// Clears the cached AX outline and step log entries (called on Kill-Switch and last-lease end).
    pub fn clear_all(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.entries.clear();
        s.latest_ax_outline = None;
    }

    /// Clears the cached AX outline only when it belongs to `bundle_id`.
    pub fn clear_outline_for_bundle(&self, bundle_id: &str) {
        let needle = bundle_id.trim();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.latest_ax_outline
            .as_ref()
            .is_some_and(|o| o.bundle_id.eq_ignore_ascii_case(needle))
        {
            s.latest_ax_outline = None;
        }
    }

    pub fn latest_ax_outline(&self) -> Option<LatestAxOutline> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .latest_ax_outline
            .clone()
    }

    pub fn entries(&self) -> Vec<StepLogEntry> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .iter()
            .cloned()
            .collect()
    }
}
