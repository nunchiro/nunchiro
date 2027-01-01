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
/// Bounded extra slots reserved for operational notices (such as failed schedules) when all `MAX_RECEIPTS` slots hold active undoable rows.
const MAX_NOTICE_OVERFLOW: usize = 64;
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
        | OwnerAsk::SkillInstall { .. }
        | OwnerAsk::ConfigChange { .. }
        | OwnerAsk::SkillDiff { .. }
        | OwnerAsk::Install { .. }
        | OwnerAsk::Step { .. }
        | OwnerAsk::Lease { .. }
        | OwnerAsk::Handoff { .. }
        | OwnerAsk::HandsHandoff { .. }
        | OwnerAsk::HandsFill { .. }
        | OwnerAsk::MachinePolicy { .. }
        | OwnerAsk::EffectUnknown { .. }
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
        | OwnerAsk::SkillInstall { .. }
        | OwnerAsk::ConfigChange { .. }
        | OwnerAsk::SkillDiff { .. }
        | OwnerAsk::Install { .. }
        | OwnerAsk::Step { .. }
        | OwnerAsk::Lease { .. }
        | OwnerAsk::Handoff { .. }
        | OwnerAsk::HandsHandoff { .. }
        | OwnerAsk::HandsFill { .. }
        | OwnerAsk::MachinePolicy { .. }
        | OwnerAsk::EffectUnknown { .. }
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
    /// A bot or a schedule worked in Mac apps (informational). Names only who, which apps and how it went: nothing
    /// that was on the screen.
    HandsRun {
        bot: String,
        apps: Vec<String>,
        started: u64,
        ended: u64,
        ops: u32,
        end: HandsEnd,
    },
    /// Unrecognized effect: never undoable (fail-closed).
    #[serde(other)]
    #[cfg_attr(test, schemars(skip))]
    Unknown,
}

/// How a run's Mac app work ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HandsEnd {
    Done,
    /// It met something only the owner decides, and nobody was there.
    NeedsYou,
    LimitReached,
    /// The owner did not answer its card in time.
    NoAnswer,
    Stopped,
    /// Too many steps missed, so it went on at `Careful`.
    SetBack,
    #[serde(other)]
    Unknown,
}

impl HandsEnd {
    fn words(self) -> &'static str {
        match self {
            Self::Done => "Finished",
            Self::NeedsYou => "Stopped at a step that needs you",
            Self::LimitReached => "Stopped at its limit",
            Self::NoAnswer => "Stopped because you did not answer",
            Self::Stopped => "You stopped it",
            Self::SetBack => "Too many steps missed, so it asks before every change now",
            Self::Unknown => "Ended",
        }
    }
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
            | Effect::HandsRun { .. }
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
            | Effect::HandsRun { .. }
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
            Effect::HandsRun { .. } => "hands_run",
            Effect::Unknown => "unknown",
        }
    }

    pub fn group(&self) -> &'static str {
        match self {
            Effect::Stall { .. } => "stalls",
            Effect::ScheduleFailed { .. } => "schedules",
            Effect::HandsRun { .. } => "hands",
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

    /// Operational notices (deduplicated row-state entries) that must not be silently dropped when undoable rows fill the ring.
    pub fn is_notice(&self) -> bool {
        matches!(
            self,
            Effect::ScheduleFailed { .. }
                | Effect::Stall { .. }
                | Effect::LoopOverdue { .. }
                | Effect::Tidy {
                    before: None,
                    after_hash: None,
                    ..
                }
        )
    }

    fn dedup_key(&self) -> Option<String> {
        match self {
            Effect::Tidy {
                teammate,
                file,
                before: None,
                after_hash: None,
                ..
            } => Some(format!("tidy:{teammate}:{file}")),
            Effect::ScheduleFailed { entry, .. } => Some(format!("schedule_failed:{entry}")),
            Effect::Stall { task, .. } => Some(format!("stall:{task}")),
            Effect::LoopOverdue { loop_id } => Some(format!("loop_overdue:{loop_id}")),
            Effect::Tidy { .. }
            | Effect::LoopAdd { .. }
            | Effect::LoopClose { .. }
            | Effect::Roadmap { .. }
            | Effect::HandsRun { .. }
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
    pub can_tidy: bool,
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
    /// The Digest row of one run in Mac apps.
    pub(crate) fn hands_run(id: String, at: u64, log: crate::hands::lease::RunLog) -> Self {
        let apps = log.apps.join(", ");
        let minutes = log.ended_ms.saturating_sub(log.started_ms) / 60_000;
        let time = match minutes {
            0 => "under a minute".to_string(),
            1 => "1 minute".into(),
            n => format!("{n} minutes"),
        };
        let steps = match log.ops {
            1 => "1 step".to_string(),
            n => format!("{n} steps"),
        };
        let (text, detail) = match log.end {
            HandsEnd::SetBack => (
                format!("{} is back at Careful in {apps}", log.who),
                log.end.words().to_string(),
            ),
            HandsEnd::NoAnswer if log.ops == 0 => (
                format!("{} waited for you in {apps}", log.who),
                log.end.words().to_string(),
            ),
            end => (
                format!("{} worked in {apps}", log.who),
                format!("{} · {steps} · {time}", end.words()),
            ),
        };
        Self::new(
            id,
            at,
            text,
            Some(detail),
            None,
            None,
            Effect::HandsRun {
                bot: log.who,
                apps: log.apps,
                started: log.started_ms,
                ended: log.ended_ms,
                ops: log.ops,
                end: log.end,
            },
        )
    }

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

    /// Drops any inline `before` snapshot payload and closes undo (fail-closed so a stripped `Roadmap` never deletes
    /// a pre-existing file). Preserves `after_hash` on applied `Effect::Tidy` rows so they stay history entries
    /// instead of matching the pending oversize-notice shape (`before: None, after_hash: None`).
    fn strip_before(&mut self) -> usize {
        self.undo_until = None;
        match &mut self.effect {
            Effect::Roadmap { before, .. } | Effect::Tidy { before, .. } => {
                before.take().map_or(0, |s| s.len())
            }
            _ => 0,
        }
    }

    fn before_len(&self) -> usize {
        match &self.effect {
            Effect::Roadmap { before, .. } | Effect::Tidy { before, .. } => {
                before.as_ref().map_or(0, String::len)
            }
            _ => 0,
        }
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
        let can_tidy = matches!(
            &self.effect,
            Effect::Tidy {
                before: None,
                after_hash: None,
                ..
            }
        );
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
            can_tidy,
            wrong: self.effect.wrong(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredReceipts {
    version: u32,
    rows: Vec<Receipt>,
}

/// Bounded ring buffer of Receipts that protects active undoable rows and operational notices from eviction.
#[derive(Debug, Clone)]
pub struct ReceiptRing {
    cap: usize,
    last_now: u64,
    rows: Vec<Receipt>,
}

impl ReceiptRing {
    pub fn with_cap(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            last_now: 0,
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
                ring.last_now = s.rows.iter().map(|r| r.at).max().unwrap_or(0);
                ring.rows = s.rows;
                ring
            }
            _ => Self::with_cap(MAX_RECEIPTS),
        }
    }

    fn prune_expired_in(rows: &mut [Receipt], now: u64) {
        if now == 0 {
            return;
        }
        for row in rows {
            if !row.is_undoable(now) && row.before_len() > 0 {
                row.strip_before();
            }
        }
    }

    /// Serializes `rows` strictly within `FILE_MAX` by stripping expired `before` snapshots first, then oldest
    /// `before` payloads (failing closed on those rows), and finally dropping oldest non-notice rows if needed.
    fn serialize_within_budget(mut rows: Vec<Receipt>, now: u64) -> Result<Vec<u8>, String> {
        Self::prune_expired_in(&mut rows, now);
        let max = FILE_MAX as usize;
        loop {
            let stored = StoredReceipts {
                version: 1,
                rows: rows.clone(),
            };
            let bytes = serde_json::to_vec(&stored).map_err(|e| e.to_string())?;
            if bytes.len() <= max {
                return Ok(bytes);
            }
            let excess = bytes.len() - max;
            let mut freed = 0usize;
            for row in &mut rows {
                if row.before_len() > 0 {
                    freed += row.strip_before();
                    if freed >= excess + 1024 {
                        break;
                    }
                }
            }
            if freed > 0 {
                continue;
            }
            if let Some(idx) = rows.iter().position(|r| !r.effect.is_notice()) {
                rows.remove(idx);
            } else if !rows.is_empty() {
                rows.remove(0);
            } else {
                return Ok(bytes);
            }
        }
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        let path = home.join(RECEIPTS_FILE);
        let bytes = Self::serialize_within_budget(self.rows.clone(), self.last_now)?;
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

    /// Inserts `receipt` while keeping the ring bounded and protecting both active undoable rows and operational
    /// notices (such as failed schedules). Strips expired `before` payloads as time advances.
    pub fn push(&mut self, receipt: Receipt, now: u64) {
        self.last_now = self.last_now.max(now);
        Self::prune_expired_in(&mut self.rows, self.last_now);
        if let Some(key) = receipt.effect.dedup_key() {
            self.rows
                .retain(|r| r.effect.dedup_key().as_deref() != Some(key.as_str()));
        }
        let incoming_undoable = receipt.is_undoable(now);
        let incoming_notice = receipt.effect.is_notice();
        let max_total = self.cap + MAX_NOTICE_OVERFLOW;
        while self.rows.len() >= self.cap {
            if let Some(idx) = self
                .rows
                .iter()
                .position(|r| !r.is_undoable(now) && !r.effect.is_notice())
            {
                self.rows.remove(idx);
                continue;
            }
            let active_undoable = self.rows.iter().filter(|r| r.is_undoable(now)).count();
            if incoming_undoable {
                if active_undoable >= self.cap
                    && let Some(idx) = self.rows.iter().position(|r| r.is_undoable(now))
                {
                    self.rows.remove(idx);
                    continue;
                }
                if self.rows.len() >= max_total
                    && let Some(idx) = self.rows.iter().position(|r| r.effect.is_notice())
                {
                    self.rows.remove(idx);
                    continue;
                }
                break;
            }
            if incoming_notice {
                if (active_undoable < self.cap || self.rows.len() >= max_total)
                    && let Some(idx) = self.rows.iter().position(|r| r.effect.is_notice())
                {
                    self.rows.remove(idx);
                    continue;
                }
                break;
            }
            // Incoming row is neither undoable nor a notice, and all slots are active undoable rows or notices.
            return;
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

    pub fn clear_tidy_notice(&mut self, teammate: &str, file: &str) -> bool {
        let before = self.rows.len();
        self.rows.retain(|r| {
            !matches!(
                &r.effect,
                Effect::Tidy {
                    teammate: t,
                    file: f,
                    before: None,
                    after_hash: None,
                    ..
                } if t == teammate && f == file
            )
        });
        self.rows.len() != before
    }

    /// Consumes a pending oversize-memory Tidy notice receipt and returns `(teammate, file)` to wake for tidying.
    pub fn take_tidy_notice(&mut self, id: &str) -> Result<(String, String), String> {
        let idx = self
            .rows
            .iter()
            .position(|r| {
                r.id == id
                    && matches!(
                        &r.effect,
                        Effect::Tidy {
                            before: None,
                            after_hash: None,
                            ..
                        }
                    )
            })
            .ok_or_else(|| "no such receipt".to_string())?;
        let removed = self.rows.remove(idx);
        match removed.effect {
            Effect::Tidy { teammate, file, .. } => Ok((teammate, file)),
            _ => Err("no such receipt".into()),
        }
    }

    /// Restores the effect recorded by receipt `id` if still within 24h and target data has not moved.
    pub fn undo(&mut self, home: &Path, id: &str, now: u64) -> Result<Receipt, String> {
        self.last_now = self.last_now.max(now);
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
        self.rows[idx].strip_before();
        let updated = self.rows[idx].clone();
        if let Err(e) = self.save(home) {
            crate::digest::faults::record(
                home,
                crate::digest::faults::Place::Receipts,
                format_args!("receipts: undo state for {id} not persisted: {e}"),
            );
        }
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
        | Effect::HandsRun { .. }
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
    match file {
        "MEMORY.md" => team
            .bot_memory(teammate)
            .map_err(|_| "this receipt cannot be undone".to_string())?
            .restore_index_if_hash(before, expected_hash),
        "USER.md" => {
            let path = team.user();
            let current = store::read_regular(&path).map_err(|_| CHANGED_AFTER.to_string())?;
            if crate::team::face::sha256_hex(&current) != expected_hash {
                return Err(CHANGED_AFTER.into());
            }
            store::atomic_write(&path, before.as_bytes())
        }
        _ => Err("this receipt cannot be undone".into()),
    }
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

    pub fn clear_tidy_notice(&mut self, teammate: &str, file: &str) {
        if self.receipts.clear_tidy_notice(teammate, file) {
            let _ = self.receipts.save(&self.home);
            self.revision
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn take_tidy_notice(&mut self, id: &str) -> Result<(String, String), String> {
        let taken = self.receipts.take_tidy_notice(id)?;
        if let Err(e) = self.receipts.save(&self.home) {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Receipts,
                format_args!("receipts: tidy notice removal for {id} not persisted: {e}"),
            );
        }
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(taken)
    }
}
