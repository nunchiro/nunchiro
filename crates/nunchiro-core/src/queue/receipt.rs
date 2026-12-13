//! Receipts & 24h Undo: internal, non-outward effects that apply quietly and record into Digest.
//! Each Receipt offers `Undo` only while core can safely restore within a 24-hour window and the target data has not
//! moved since the receipt was recorded.
use super::OwnerAsk;
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How long (ms) an undoable receipt keeps its `Undo` action open (24 hours).
pub const UNDO_WINDOW_MS: u64 = 24 * 60 * 60 * 1000;
/// Maximum receipts kept in the persisted ring buffer.
pub const MAX_RECEIPTS: usize = 256;
/// Exact refusal message when target data moved after a receipt was recorded.
pub const CHANGED_AFTER: &str = "Changed after this. Not undone.";
const FILE_MAX: u64 = 2 * 1024 * 1024;
const RECEIPTS_FILE: &str = "receipts.json";

/// Whether `ask` belongs in Digest as a quiet Receipt rather than the interactive Decisions card list.
/// Exhaustive over every `OwnerAsk` variant: no wildcard arm.
pub fn is_receipt_ask(ask: &OwnerAsk) -> bool {
    match ask {
        OwnerAsk::Loop { .. }
        | OwnerAsk::Roadmap { .. }
        | OwnerAsk::Tidy { .. }
        | OwnerAsk::Stall { .. } => true,
        OwnerAsk::Schedule { change, .. } => change == "failed",
        OwnerAsk::Approval { .. }
        | OwnerAsk::PermissionAnswers { .. }
        | OwnerAsk::LeadAccounts
        | OwnerAsk::Setup { .. }
        | OwnerAsk::CodexReset { .. }
        | OwnerAsk::Merge { .. }
        | OwnerAsk::Goal { .. }
        | OwnerAsk::Outward { .. }
        | OwnerAsk::NightTidy { .. }
        | OwnerAsk::SessionClose { .. }
        | OwnerAsk::Trigger { .. }
        | OwnerAsk::Playbook { .. }
        | OwnerAsk::Design { .. }
        | OwnerAsk::GoalEnd { .. }
        | OwnerAsk::Bot { .. }
        | OwnerAsk::ItemAsk { .. }
        | OwnerAsk::SealAgentBrowser
        | OwnerAsk::FaceOffer { .. }
        | OwnerAsk::SkillDiff { .. }
        | OwnerAsk::Install { .. }
        | OwnerAsk::Step { .. }
        | OwnerAsk::Lease { .. }
        | OwnerAsk::Handoff { .. }
        | OwnerAsk::MachinePolicy { .. }
        | OwnerAsk::Unknown => false,
    }
}

/// Whether `ask` performs an outward effect, spends, or widens grants/rules (never eligible for a Receipt).
/// Exhaustive over every `OwnerAsk` variant: no wildcard arm.
pub fn has_outward_effect(ask: &OwnerAsk) -> bool {
    match ask {
        OwnerAsk::Loop { .. }
        | OwnerAsk::Roadmap { .. }
        | OwnerAsk::Tidy { .. }
        | OwnerAsk::Stall { .. }
        | OwnerAsk::Design { .. }
        | OwnerAsk::GoalEnd { .. }
        | OwnerAsk::ItemAsk { .. } => false,
        OwnerAsk::Schedule { change, .. } => change != "failed",
        OwnerAsk::Approval { .. }
        | OwnerAsk::PermissionAnswers { .. }
        | OwnerAsk::LeadAccounts
        | OwnerAsk::Setup { .. }
        | OwnerAsk::CodexReset { .. }
        | OwnerAsk::Merge { .. }
        | OwnerAsk::Goal { .. }
        | OwnerAsk::Outward { .. }
        | OwnerAsk::NightTidy { .. }
        | OwnerAsk::SessionClose { .. }
        | OwnerAsk::Trigger { .. }
        | OwnerAsk::Playbook { .. }
        | OwnerAsk::Bot { .. }
        | OwnerAsk::SealAgentBrowser
        | OwnerAsk::FaceOffer { .. }
        | OwnerAsk::SkillDiff { .. }
        | OwnerAsk::Install { .. }
        | OwnerAsk::Step { .. }
        | OwnerAsk::Lease { .. }
        | OwnerAsk::Handoff { .. }
        | OwnerAsk::MachinePolicy { .. }
        | OwnerAsk::Unknown => true,
    }
}

/// Closed set of internal receipt effects. An unrecognized effect from a newer core deserializes as `Unknown` and
/// offers NO `Undo` action (fail-closed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// Added an open loop; undo removes the added loop if unchanged.
    LoopAdd { loop_id: String, row_hash: String },
    /// Closed an open loop; undo reopens the loop if unchanged.
    LoopClose { loop_id: String, row_hash: String },
    /// An open loop passed its due date (row state; informational).
    LoopOverdue { loop_id: String },
    /// Wrote `.nunchiro/notes/roadmap.md`; undo restores `before` if current file hash matches `after_hash`.
    Roadmap {
        place: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        after_hash: String,
    },
    /// Memory tidy receipt: reversible only when core holds both `before` backup and `after_hash`.
    Tidy {
        teammate: String,
        name: String,
        file: String,
        place: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_hash: Option<String>,
    },
    /// Stalled task row state (informational).
    Stall { task: String, place: PathBuf },
    /// Failed scheduled run row state (informational; offers Run again / Pause).
    ScheduleFailed { entry: String, place: PathBuf },
    /// Unrecognized effect: never undoable (fail-closed).
    #[serde(other)]
    #[cfg_attr(test, schemars(skip))]
    Unknown,
}

impl Effect {
    /// No Receipt effect may ever perform an outward effect.
    pub fn is_outward(&self) -> bool {
        match self {
            Effect::LoopAdd { .. }
            | Effect::LoopClose { .. }
            | Effect::LoopOverdue { .. }
            | Effect::Roadmap { .. }
            | Effect::Tidy { .. }
            | Effect::Stall { .. }
            | Effect::ScheduleFailed { .. }
            | Effect::Unknown => false,
        }
    }

    /// True only when core has enough verified state to safely restore this effect.
    pub fn is_reversible(&self) -> bool {
        match self {
            Effect::LoopAdd { .. } | Effect::LoopClose { .. } | Effect::Roadmap { .. } => true,
            Effect::Tidy {
                before: Some(_),
                after_hash: Some(_),
                ..
            } => true,
            Effect::Tidy { .. }
            | Effect::LoopOverdue { .. }
            | Effect::Stall { .. }
            | Effect::ScheduleFailed { .. }
            | Effect::Unknown => false,
        }
    }

    pub fn kind_tag(&self) -> &'static str {
        match self {
            Effect::LoopAdd { .. } => "loop_add",
            Effect::LoopClose { .. } => "loop_close",
            Effect::LoopOverdue { .. } => "loop_overdue",
            Effect::Roadmap { .. } => "roadmap",
            Effect::Tidy { .. } => "tidy",
            Effect::Stall { .. } => "stall",
            Effect::ScheduleFailed { .. } => "schedule_failed",
            Effect::Unknown => "unknown",
        }
    }

    pub fn group(&self) -> &'static str {
        match self {
            Effect::Stall { .. } => "stalls",
            Effect::ScheduleFailed { .. } => "schedules",
            Effect::LoopAdd { .. }
            | Effect::LoopClose { .. }
            | Effect::LoopOverdue { .. }
            | Effect::Roadmap { .. }
            | Effect::Tidy { .. }
            | Effect::Unknown => "notes",
        }
    }

    pub fn wrong(&self) -> bool {
        matches!(self, Effect::Stall { .. } | Effect::ScheduleFailed { .. })
    }

    fn dedup_key(&self) -> Option<String> {
        match self {
            Effect::Tidy { teammate, file, .. } => Some(format!("tidy:{teammate}:{file}")),
            Effect::ScheduleFailed { entry, .. } => Some(format!("schedule_failed:{entry}")),
            Effect::Stall { task, .. } => Some(format!("stall:{task}")),
            Effect::LoopOverdue { loop_id } => Some(format!("loop_overdue:{loop_id}")),
            Effect::LoopAdd { .. }
            | Effect::LoopClose { .. }
            | Effect::Roadmap { .. }
            | Effect::Unknown => None,
        }
    }
}

/// Wire projection of one Receipt in `Digest` (omits internal restore payloads).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ReceiptView {
    pub id: String,
    pub at: u64,
    pub group: String,
    pub kind: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taint: Option<crate::team::Source>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undoable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrong: bool,
}

/// One persisted Receipt row in the core ring buffer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub id: String,
    pub at: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PathBuf>,
    pub group: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taint: Option<crate::team::Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<u64>,
    pub effect: Effect,
}

impl Receipt {
    pub fn new(
        id: String,
        at: u64,
        text: String,
        detail: Option<String>,
        place: Option<PathBuf>,
        taint: Option<crate::team::Source>,
        effect: Effect,
    ) -> Self {
        let undo_until = effect
            .is_reversible()
            .then(|| at.saturating_add(UNDO_WINDOW_MS));
        Self {
            id,
            at,
            text,
            detail,
            place,
            group: effect.group().into(),
            kind: effect.kind_tag().into(),
            taint,
            undo_until,
            undone_at: None,
            effect,
        }
    }

    /// True only while this receipt has not been undone, its effect is a known reversible effect, and `now` is within
    /// the 24-hour window. Fail-closed for `Effect::Unknown`.
    pub fn is_undoable(&self, now: u64) -> bool {
        self.undone_at.is_none()
            && self.effect.is_reversible()
            && self.undo_until.is_some_and(|until| now < until)
    }

    pub fn view(&self, now: u64) -> ReceiptView {
        let undoable = self.is_undoable(now);
        let entry = match &self.effect {
            Effect::ScheduleFailed { entry, .. } => Some(entry.clone()),
            _ => None,
        };
        let task = match &self.effect {
            Effect::Stall { task, .. } => Some(task.clone()),
            _ => None,
        };
        ReceiptView {
            id: self.id.clone(),
            at: self.at,
            group: self.group.clone(),
            kind: self.kind.clone(),
            text: self.text.clone(),
            detail: self.detail.clone(),
            place: self.place.clone(),
            taint: self.taint,
            undoable,
            undo_until: undoable.then_some(self.undo_until).flatten(),
            undone_at: self.undone_at,
            entry,
            task,
            wrong: self.effect.wrong(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredReceipts {
    version: u32,
    rows: Vec<Receipt>,
}

/// Bounded ring buffer of Receipts that protects active undoable rows from eviction by non-undoable entries.
#[derive(Debug, Clone)]
pub struct ReceiptRing {
    cap: usize,
    rows: Vec<Receipt>,
}

impl ReceiptRing {
    pub fn with_cap(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            rows: Vec::new(),
        }
    }

    pub fn open(home: &Path) -> Self {
        let path = home.join(RECEIPTS_FILE);
        let bytes = match store::open_regular(&path).and_then(|f| store::read_capped(f, FILE_MAX)) {
            Ok(b) => b,
            Err(_) => return Self::with_cap(MAX_RECEIPTS),
        };
        match serde_json::from_slice::<StoredReceipts>(&bytes) {
            Ok(s) if s.version == 1 => {
                let mut ring = Self::with_cap(MAX_RECEIPTS);
                ring.rows = s.rows;
                ring
            }
            _ => Self::with_cap(MAX_RECEIPTS),
        }
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        let path = home.join(RECEIPTS_FILE);
        let stored = StoredReceipts {
            version: 1,
            rows: self.rows.clone(),
        };
        let bytes = serde_json::to_vec(&stored).map_err(|e| e.to_string())?;
        store::write_capped(&path, &bytes, FILE_MAX)
    }

    pub fn rows(&self) -> &[Receipt] {
        &self.rows
    }

    pub fn get(&self, id: &str) -> Option<&Receipt> {
        self.rows.iter().find(|r| r.id == id)
    }

    pub fn views(&self, now: u64) -> Vec<ReceiptView> {
        self.rows.iter().map(|r| r.view(now)).collect()
    }

    /// Inserts `receipt` while keeping the ring bounded at `cap`.
    /// Oldest non-undoable (settled/expired/unknown) rows evict first so active undoable rows survive ring-full.
    pub fn push(&mut self, receipt: Receipt, now: u64) {
        if let Some(key) = receipt.effect.dedup_key() {
            self.rows
                .retain(|r| r.effect.dedup_key().as_deref() != Some(key.as_str()));
        }
        while self.rows.len() >= self.cap {
            if let Some(idx) = self.rows.iter().position(|r| !r.is_undoable(now)) {
                self.rows.remove(idx);
            } else if receipt.is_undoable(now) {
                self.rows.remove(0);
            } else {
                // Every slot holds an active undoable receipt and the incoming row is not undoable: preserve undoable rows.
                return;
            }
        }
        self.rows.push(receipt);
    }

    pub fn has_schedule_failed(&self, entry: &str) -> bool {
        self.rows
            .iter()
            .any(|r| matches!(&r.effect, Effect::ScheduleFailed { entry: e, .. } if e == entry))
    }

    pub fn clear_schedule_failed(&mut self, mut gone: impl FnMut(&str) -> bool) -> bool {
        let before = self.rows.len();
        self.rows
            .retain(|r| !matches!(&r.effect, Effect::ScheduleFailed { entry, .. } if gone(entry)));
        self.rows.len() != before
    }

    pub fn clear_stall(&mut self, task: &str) -> bool {
        let before = self.rows.len();
        self.rows
            .retain(|r| !matches!(&r.effect, Effect::Stall { task: t, .. } if t == task));
        self.rows.len() != before
    }

    /// Restores the effect recorded by receipt `id` if still within 24h and target data has not moved.
    pub fn undo(&mut self, home: &Path, id: &str, now: u64) -> Result<Receipt, String> {
        let idx = self
            .rows
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| "no such receipt".to_string())?;
        if self.rows[idx].undone_at.is_some() {
            return Err("already undone".into());
        }
        if !self.rows[idx].effect.is_reversible() {
            return Err("this receipt cannot be undone".into());
        }
        if !self.rows[idx].undo_until.is_some_and(|u| now < u) {
            return Err("the 24-hour undo window has passed".into());
        }
        revert_effect(home, &self.rows[idx].effect)?;
        self.rows[idx].undone_at = Some(now);
        let updated = self.rows[idx].clone();
        self.save(home)?;
        Ok(updated)
    }
}

fn revert_effect(home: &Path, effect: &Effect) -> Result<(), String> {
    match effect {
        Effect::LoopAdd { loop_id, row_hash } => {
            crate::loops::Loops::open(home).undo_add(loop_id, row_hash)
        }
        Effect::LoopClose { loop_id, row_hash } => {
            crate::loops::Loops::open(home).undo_close(loop_id, row_hash)
        }
        Effect::Roadmap {
            place,
            before,
            after_hash,
        } => crate::project_notes::undo_roadmap(home, place, before.as_deref(), after_hash),
        Effect::Tidy {
            teammate,
            file,
            before: Some(prev),
            after_hash: Some(expected_hash),
            ..
        } => undo_tidy(home, teammate, file, prev, expected_hash),
        Effect::Tidy { .. }
        | Effect::LoopOverdue { .. }
        | Effect::Stall { .. }
        | Effect::ScheduleFailed { .. }
        | Effect::Unknown => Err("this receipt cannot be undone".into()),
    }
}

fn undo_tidy(
    home: &Path,
    teammate: &str,
    file: &str,
    before: &str,
    expected_hash: &str,
) -> Result<(), String> {
    let team = crate::team::Team::open(home);
    let path = match file {
        "USER.md" => team.user(),
        "MEMORY.md" => team.memory(teammate),
        _ => return Err("this receipt cannot be undone".into()),
    };
    let current = store::read_regular(&path).map_err(|_| CHANGED_AFTER.to_string())?;
    if crate::team::face::sha256_hex(&current) != expected_hash {
        return Err(CHANGED_AFTER.into());
    }
    store::atomic_write(&path, before.as_bytes())
}

impl super::Queue {
    /// Records one internal Receipt into the bounded ring and persists it.
    pub fn record_receipt(&mut self, receipt: Receipt) -> Result<String, String> {
        let id = receipt.id.clone();
        let now = receipt.at;
        self.receipts.push(receipt, now);
        self.receipts.save(&self.home)?;
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(id)
    }

    /// All persisted Receipts in the ring.
    pub fn receipts(&self) -> &[Receipt] {
        self.receipts.rows()
    }

    /// Wire projection of Receipts for Digest at `now` (unix ms).
    pub fn receipt_views(&self, now: u64) -> Vec<ReceiptView> {
        self.receipts.views(now)
    }

    /// Undoes Receipt `id` at `now` (unix ms) if within 24h and target data has not moved.
    pub fn undo_receipt(&mut self, id: &str, now: u64) -> Result<Receipt, String> {
        let res = self.receipts.undo(&self.home, id, now)?;
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(res)
    }

    pub fn has_schedule_failed(&self, entry: &str) -> bool {
        self.receipts.has_schedule_failed(entry)
    }

    pub fn clear_schedule_failed(&mut self, gone: impl FnMut(&str) -> bool) {
        if self.receipts.clear_schedule_failed(gone) {
            let _ = self.receipts.save(&self.home);
            self.revision
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn clear_stall_receipt(&mut self, task: &str) {
        if self.receipts.clear_stall(task) {
            let _ = self.receipts.save(&self.home);
            self.revision
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}
