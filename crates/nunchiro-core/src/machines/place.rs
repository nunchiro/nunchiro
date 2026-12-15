//! Pure, deterministic multi-machine placement (`place()`), closed `SeatClass` + `local_only(class)`,
//! closed reason codes, and bounded pre-side-effect retry / same-machine reconciliation.
//! Zero I/O and zero clock reads: every fact and reference timestamp is passed in explicitly.
use super::{
    health,
    policy::{self, FleetRunsOn, LinkAccess, MachinePolicy, MetaFileV2, Placement},
    valid_alias,
};
use crate::api::{AgentKind, RefusalCode, refusal::is_definite_pre_side_effect_refusal};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// Snapshots older than 60 seconds receive the `stale` demotion during balanced ranking.
pub const STALE_SNAPSHOT_MS: u64 = 60_000;

/// Maximum total attempts for a balanced start (initial candidate + at most 2 pre-side-effect retries).
pub const MAX_BALANCED_ATTEMPTS: usize = 3;

/// Closed list of placement filter, demotion, and condition reason codes (§5.11.8).
pub const REASON_CODES: &[&str] = &[
    "offline",
    "update_needed",
    "read_only",
    "access_below_mode",
    "no_folder",
    "needs_unmet",
    "placement_off",
    "full",
    "machine_limit",
    "memory_critical",
    "disk_critical",
    "memory_warn",
    "disk_low",
    "on_battery",
    "busy",
    "stale",
];

/// Canonical English sentence for each closed reason code (shared with `machines-access.ts`).
pub fn reason_sentence(code: &str) -> &'static str {
    match code {
        "offline" => "This machine is offline.",
        "update_needed" => {
            "This machine runs a different Nunchiro protocol version and needs an update."
        }
        "read_only" => "This link is Read only and cannot start new work.",
        "access_below_mode" => {
            "This link\u{2019}s access level is lower than the requested permission mode."
        }
        "no_folder" => "This project has no ready folder on this machine.",
        "needs_unmet" => "This machine does not provide all required capabilities.",
        "placement_off" => "Automatic placement is turned off for this machine.",
        "full" => "This machine has reached its worker limit.",
        "machine_limit" => "This machine has reached its operating system session limit.",
        "memory_critical" => "This machine is under critical memory pressure.",
        "disk_critical" => "This machine\u{2019}s state volume has less than 1 GiB of free space.",
        "memory_warn" => "This machine is under elevated memory pressure.",
        "disk_low" => "This machine is low on free disk space.",
        "on_battery" => "This machine is running on battery power.",
        "busy" => "This machine has few idle CPU cores right now.",
        "stale" => "This machine\u{2019}s health snapshot is older than 60 seconds.",
        _ => "This machine is not eligible for this start.",
    }
}

pub use nunchiro_safety::authorize::{local_only, local_only_sentence};
pub use nunchiro_vocab::SeatClass;

/// Typed `local_only:` refusal string for a seat class.
pub fn local_only_refusal(class: SeatClass) -> String {
    RefusalCode::LocalOnly.format(local_only_sentence(class))
}

/// Requested permission ceiling for placement checks.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    #[default]
    #[serde(alias = "ask", alias = "approval-required")]
    Manual,
    #[serde(alias = "auto-accept-edits", alias = "edits")]
    AcceptEdits,
    Auto,
    FullAccess,
}

impl PermissionMode {
    pub const fn required_link_access(self) -> LinkAccess {
        match self {
            Self::Manual => LinkAccess::Manual,
            Self::AcceptEdits => LinkAccess::AcceptEdits,
            Self::Auto => LinkAccess::Auto,
            Self::FullAccess => LinkAccess::FullAccess,
        }
    }

    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "manual" | "ask" | "approval-required" => Ok(Self::Manual),
            "accept-edits" | "auto-accept-edits" | "edits" => Ok(Self::AcceptEdits),
            "auto" => Ok(Self::Auto),
            "full-access" => Ok(Self::FullAccess),
            other => Err(format!(
                "invalid permission mode {other:?}; use manual, accept-edits, auto, or full-access"
            )),
        }
    }
}

/// Machine reference in placement decisions and candidate lists.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MachineRef {
    Local,
    Alias { alias: String },
}

impl MachineRef {
    pub fn alias(name: impl Into<String>) -> Self {
        Self::Alias { alias: name.into() }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    pub fn as_alias(&self) -> Option<&str> {
        match self {
            Self::Local => None,
            Self::Alias { alias } => Some(alias.as_str()),
        }
    }

    pub fn as_label(&self) -> &str {
        match self {
            Self::Local => "local",
            Self::Alias { alias } => alias.as_str(),
        }
    }
}

/// Caller-supplied target for a start or placement explanation.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    #[default]
    Unset,
    Local,
    Machine {
        alias: String,
    },
    Any,
}

/// Shared check for local-machine reserved words (`local`, `this`, `this-mac`).
pub(crate) fn is_local_word(value: &str) -> bool {
    value.eq_ignore_ascii_case("local")
        || value.eq_ignore_ascii_case("this")
        || value.eq_ignore_ascii_case("this-mac")
}

impl Target {
    pub fn parse_raw(raw: Option<&str>, paired_aliases: &[String]) -> Result<Self, String> {
        let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::Unset);
        };
        if value.eq_ignore_ascii_case("auto") {
            return Ok(Self::Any);
        }
        if is_local_word(value) && !paired_aliases.iter().any(|a| a.eq_ignore_ascii_case(value)) {
            return Ok(Self::Local);
        }
        valid_alias(value)?;
        Ok(Self::Machine {
            alias: value.to_string(),
        })
    }
}

/// Project-level placement setting derived from `Place.default_machine` and `Place.runs_on`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunsOn {
    #[default]
    Default,
    This,
    Any,
    Machine {
        alias: String,
    },
}

/// Folder state for one project on one machine (derived from granting store + v2 notes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProjectFolder {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub state: String,
    pub source: String,
    pub checked_at_ms: u64,
}

/// Derived view of one project's placement settings and granting-store folder availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProjectPlaces {
    pub project: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default)]
    pub runs_on: RunsOn,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub on: BTreeMap<String, ProjectFolder>,
    #[serde(default = "default_true")]
    pub local_ready: bool,
}

fn default_true() -> bool {
    true
}

impl ProjectPlaces {
    pub fn local_only_project(project: impl Into<PathBuf>) -> Self {
        Self {
            project: project.into(),
            repo: None,
            runs_on: RunsOn::Default,
            needs: Vec::new(),
            on: BTreeMap::new(),
            local_ready: true,
        }
    }

    pub fn from_place(
        project: PathBuf,
        default_machine: Option<String>,
        runs_on_raw: Option<&str>,
        needs: Vec<String>,
        on: BTreeMap<String, ProjectFolder>,
        local_ready: bool,
    ) -> Self {
        let runs_on = if let Some(alias) = default_machine {
            RunsOn::Machine { alias }
        } else {
            match runs_on_raw {
                Some("this") => RunsOn::This,
                Some("any") => RunsOn::Any,
                _ => RunsOn::Default,
            }
        };
        Self {
            project,
            repo: None,
            runs_on,
            needs,
            on,
            local_ready,
        }
    }

    fn has_ready_folder(&self, machine: &MachineRef) -> bool {
        match machine {
            MachineRef::Local => self.local_ready,
            MachineRef::Alias { alias } => self
                .on
                .get(alias)
                .is_some_and(|f| f.state == "ready" && f.path.is_some()),
        }
    }
}

/// Pure reachability state of a machine in `FleetSnapshot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Reachability {
    Online,
    Offline,
    UpdateNeeded,
    UpdatingAccess,
}

/// Pure per-machine facts supplied to `place()`.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineFacts {
    pub machine: MachineRef,
    pub reachability: Reachability,
    pub protocol: Option<u32>,
    pub access: LinkAccess,
    pub health: Option<health::Snapshot>,
    pub active: u32,
    pub starting: u32,
    pub last_error: Option<String>,
}

/// Pure fleet facts snapshot supplied to `place()`. Contains zero I/O handles and zero clocks.
#[derive(Debug, Clone, PartialEq)]
pub struct FleetSnapshot {
    pub now_ms: u64,
    pub expected_protocol: u32,
    pub allow_full_access: bool,
    pub routes: BTreeMap<String, MachineRef>,
    pub machines: Vec<MachineFacts>,
}

/// Placement request input to `place()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask<'a> {
    pub class: SeatClass,
    pub kind: AgentKind,
    pub mode: PermissionMode,
    pub project: &'a Path,
    pub target: Target,
    pub needs: &'a [String],
    pub continues: Option<&'a str>,
}

/// Evaluation of one machine candidate (eligible or blocked, with closed reason codes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Candidate {
    pub machine: MachineRef,
    pub eligible: bool,
    #[serde(default)]
    pub blocked_by: Vec<String>,
    pub tier: u8,
    #[serde(default)]
    pub demoted_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied_conditions: Vec<String>,
    pub free_share: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_max: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_needs: Vec<String>,
}

/// Successful placement decision from `place()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Decision {
    pub machine: MachineRef,
    pub rule: String,
    pub candidates: Vec<Candidate>,
}

impl Decision {
    /// Eligible candidates ordered strictly by balanced rank (deterministic).
    pub fn ranked_eligible(&self) -> Vec<MachineRef> {
        let mut eligible: Vec<&Candidate> = self.candidates.iter().filter(|c| c.eligible).collect();
        eligible.sort_by(|a, b| rank_candidates(a, b));
        eligible.into_iter().map(|c| c.machine.clone()).collect()
    }

    /// Build concise human-readable `because` summary lines matching §5.11.6.
    pub fn because_lines(&self) -> Vec<String> {
        self.candidates.iter().map(format_candidate_line).collect()
    }
}

/// Typed refusal returned by `place()` (includes full candidate breakdown).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Refusal {
    pub code: RefusalCode,
    pub message: String,
    pub candidates: Vec<Candidate>,
}

impl Refusal {
    pub fn format_wire(&self) -> String {
        self.code.format(&self.message)
    }
}

/// Record of one failed pre-side-effect attempt during balanced placement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TriedAttempt {
    pub machine: String,
    pub code: RefusalCode,
    pub message: String,
}

/// Placement summary attached to every start reply (`placed` object in §5.11.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PlacedReply {
    pub machine: String,
    pub rule: String,
    pub because: Vec<String>,
    #[serde(default)]
    pub tried: Vec<TriedAttempt>,
}

impl PlacedReply {
    pub fn from_decision(
        decision: &Decision,
        chosen: &MachineRef,
        tried: Vec<TriedAttempt>,
    ) -> Self {
        Self {
            machine: chosen.as_label().to_string(),
            rule: decision.rule.clone(),
            because: decision.because_lines(),
            tried,
        }
    }

    pub fn simple(machine: &MachineRef, rule: &str, because: Vec<String>) -> Self {
        Self {
            machine: machine.as_label().to_string(),
            rule: rule.to_string(),
            because,
            tried: Vec::new(),
        }
    }

    /// Converts a non-default placement reply into concise session snapshot provenance.
    pub fn to_placed_by(&self) -> Option<crate::api::PlacedBy> {
        if self.rule == "default_local" || self.rule.is_empty() {
            return None;
        }
        let prefix = format!("{}: ", self.machine);
        let reason = self
            .because
            .iter()
            .find_map(|line| line.strip_prefix(&prefix))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(160).collect::<String>());
        Some(crate::api::PlacedBy {
            rule: self.rule.clone(),
            reason,
        })
    }
}

pub(crate) const REMOTE_PLACED_CAP: usize = 256;

/// Bounded FIFO cache of hub-recorded `PlacedBy` provenance for remote sessions.
/// Evicts the oldest entry when full, preferring non-live sessions before live ones.
#[derive(Debug, Default)]
pub(crate) struct RemotePlacedBy {
    next_seq: u64,
    entries: BTreeMap<String, (u64, crate::api::PlacedBy)>,
}

impl RemotePlacedBy {
    pub(crate) fn get(&self, session_id: &str) -> Option<&crate::api::PlacedBy> {
        self.entries.get(session_id).map(|(_, pb)| pb)
    }

    pub(crate) fn insert(
        &mut self,
        session_id: String,
        placed_by: crate::api::PlacedBy,
        live_ids: &BTreeSet<&str>,
    ) {
        self.insert_capped(session_id, placed_by, live_ids, REMOTE_PLACED_CAP);
    }

    pub(crate) fn insert_capped(
        &mut self,
        session_id: String,
        placed_by: crate::api::PlacedBy,
        live_ids: &BTreeSet<&str>,
        cap: usize,
    ) {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        if let Some(slot) = self.entries.get_mut(&session_id) {
            *slot = (seq, placed_by);
            return;
        }
        while cap > 0 && self.entries.len() >= cap {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| !live_ids.contains(k.as_str()))
                .min_by_key(|(_, (s, _))| *s)
                .or_else(|| self.entries.iter().min_by_key(|(_, (s, _))| *s))
                .map(|(k, _)| k.clone());
            let Some(victim) = victim else {
                break;
            };
            self.entries.remove(&victim);
        }
        if cap > 0 {
            self.entries.insert(session_id, (seq, placed_by));
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Clones a cached remote `Session`, filling `placed_by` from the hub's local placement cache when absent.
pub(crate) fn with_remote_placed_by(
    row: &crate::api::Session,
    cache: &RemotePlacedBy,
) -> crate::api::Session {
    let mut out = row.clone();
    if out.placed_by.is_none() {
        out.placed_by = cache.get(&out.id).cloned();
    }
    out
}

/// Dry-run inputs for `Request::PlaceExplain`.
#[derive(Debug, Clone)]
pub struct ExplainArgs {
    pub project: PathBuf,
    pub machine: Option<String>,
    pub needs: Vec<String>,
    pub mode: Option<PermissionMode>,
    pub kind: Option<AgentKind>,
    pub continues: Option<String>,
    pub class: Option<SeatClass>,
}

/// Dry-run explanation payload for `Reply::PlaceExplain`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ExplainResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<Refusal>,
    pub candidates: Vec<Candidate>,
    pub reason_texts: BTreeMap<String, String>,
}

impl ExplainResult {
    pub fn from_outcome(outcome: Result<Decision, Refusal>) -> Self {
        let (decision, refusal, candidates) = match outcome {
            Ok(d) => {
                let c = d.candidates.clone();
                (Some(d), None, c)
            }
            Err(r) => {
                let c = r.candidates.clone();
                (None, Some(r), c)
            }
        };
        let mut reason_texts = BTreeMap::new();
        for c in &candidates {
            for code in c
                .blocked_by
                .iter()
                .chain(&c.demoted_by)
                .chain(&c.applied_conditions)
            {
                reason_texts
                    .entry(code.clone())
                    .or_insert_with(|| reason_sentence(code).to_string());
            }
        }
        Self {
            decision,
            refusal,
            candidates,
            reason_texts,
        }
    }
}

fn tier_rank(placement: Placement) -> u8 {
    match placement {
        Placement::Prefer => 0,
        Placement::Normal => 1,
        Placement::Avoid => 2,
        Placement::Off => 3,
    }
}

fn tier_word(tier: u8) -> &'static str {
    match tier {
        0 => "prefer",
        1 => "normal",
        2 => "avoid",
        _ => "off",
    }
}

fn format_candidate_line(c: &Candidate) -> String {
    let name = c.machine.as_label();
    if !c.eligible {
        return format!("{name}: {}", c.blocked_by.join(", "));
    }
    let mut notes: Vec<&str> = Vec::new();
    for cond in &c.applied_conditions {
        if !notes.contains(&cond.as_str()) {
            notes.push(cond.as_str());
        }
    }
    for dem in &c.demoted_by {
        if !notes.contains(&dem.as_str()) {
            notes.push(dem.as_str());
        }
    }
    let tier = tier_word(c.tier);
    if !notes.is_empty() {
        return format!("{name}: {tier} ({})", notes.join(", "));
    }
    let used = c
        .active
        .unwrap_or(0)
        .saturating_add(c.starting.unwrap_or(0));
    match c.owner_max {
        Some(cap) => format!("{name}: {used} of {cap}, {tier}"),
        None => format!("{name}: {used}, {tier}"),
    }
}

fn combined_needs(ask_needs: &[String], project_needs: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    for n in project_needs.iter().chain(ask_needs.iter()) {
        let trimmed = n.trim();
        if !trimmed.is_empty() {
            set.insert(trimmed.to_string());
        }
    }
    set.into_iter().collect()
}

fn machine_provides(facts: &MachineFacts, machine_policy: &MachinePolicy) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Some(h) = &facts.health {
        for tag in &h.provides {
            set.insert(tag.clone());
        }
    }
    for lbl in &machine_policy.labels {
        set.insert(format!("label:{lbl}"));
    }
    set
}

fn push_unique(list: &mut Vec<String>, code: &str) {
    if !list.iter().any(|existing| existing == code) {
        list.push(code.to_string());
    }
}

fn policy_for_machine(policy: &MetaFileV2, machine: &MachineRef) -> MachinePolicy {
    match machine {
        MachineRef::Local => policy.this_machine.clone(),
        MachineRef::Alias { alias } => policy
            .machines
            .get(alias)
            .map(|e| e.policy.clone())
            .unwrap_or_default(),
    }
}

fn check_access_and_reachability(
    facts: &MachineFacts,
    ask: &Ask,
    fleet: &FleetSnapshot,
    policy: &MetaFileV2,
    blocked: &mut Vec<String>,
) {
    match facts.reachability {
        Reachability::Online => {}
        Reachability::Offline | Reachability::UpdatingAccess => push_unique(blocked, "offline"),
        Reachability::UpdateNeeded => push_unique(blocked, "update_needed"),
    }
    let reported_proto = facts
        .protocol
        .or_else(|| facts.health.as_ref().map(|h| h.machine.protocol));
    if reported_proto.is_some_and(|p| p != fleet.expected_protocol) {
        push_unique(blocked, "update_needed");
    }
    if let Some(alias) = facts.machine.as_alias() {
        let is_ro = facts.access == LinkAccess::ReadOnly || policy.is_read_only(alias);
        if is_ro {
            push_unique(blocked, "read_only");
        } else {
            let eff_access = if !fleet.allow_full_access && facts.access == LinkAccess::FullAccess {
                LinkAccess::Auto
            } else {
                facts.access
            };
            if eff_access < ask.mode.required_link_access() {
                push_unique(blocked, "access_below_mode");
            }
        }
    }
}

fn check_health_and_demotions(
    facts: &MachineFacts,
    fleet: &FleetSnapshot,
    active_conds: &BTreeSet<String>,
    blocked: &mut Vec<String>,
    demoted: &mut Vec<String>,
) {
    if let Some(h) = &facts.health {
        match h.health.memory.level.as_str() {
            "critical" => push_unique(blocked, "memory_critical"),
            "warn" => push_unique(demoted, "memory_warn"),
            _ => {}
        }
        if h.health
            .disk
            .iter()
            .any(|d| d.role == "state" && d.level == "critical")
        {
            push_unique(blocked, "disk_critical");
        }
        if active_conds.contains("disk_low") {
            push_unique(demoted, "disk_low");
        }
        if fleet.now_ms.saturating_sub(h.at_ms) > STALE_SNAPSHOT_MS {
            push_unique(demoted, "stale");
        }
    } else if facts.reachability == Reachability::Online {
        push_unique(demoted, "stale");
    }
}

fn evaluate_candidate(
    facts: &MachineFacts,
    ask: &Ask,
    fleet: &FleetSnapshot,
    policy: &MetaFileV2,
    places: &ProjectPlaces,
    all_needs: &[String],
) -> Candidate {
    let machine_policy = policy_for_machine(policy, &facts.machine);
    let active_conds = facts
        .health
        .as_ref()
        .map(|h| policy::active_conditions(h, machine_policy.disk_low_gb))
        .unwrap_or_default();
    let auto_heavy = facts.health.as_ref().map_or(1, |h| (h.hw.cores / 5).max(1));
    let eff = policy::effective_policy(&machine_policy, &active_conds, auto_heavy);

    let mut blocked = Vec::new();
    check_access_and_reachability(facts, ask, fleet, policy, &mut blocked);
    if !places.has_ready_folder(&facts.machine) {
        push_unique(&mut blocked, "no_folder");
    }
    let provides = machine_provides(facts, &machine_policy);
    let missing_needs: Vec<String> = all_needs
        .iter()
        .filter(|n| !provides.contains(n.as_str()))
        .cloned()
        .collect();
    if !missing_needs.is_empty() {
        push_unique(&mut blocked, "needs_unmet");
    }
    if eff.placement == Placement::Off {
        push_unique(&mut blocked, "placement_off");
    }

    let (active, starting, _limit, suggested, dest_owner_max) = match &facts.health {
        Some(h) => (
            h.capacity.active,
            h.capacity.starting.max(facts.starting),
            Some(h.capacity.limit),
            h.capacity.suggested.max(1),
            h.capacity.owner_max,
        ),
        None => (facts.active, facts.starting, None, 4, None),
    };
    let effective_cap = super::admission::min_some(eff.max_workers, dest_owner_max);
    let counts_as_worker = !(facts.machine.is_local() && ask.class == SeatClass::OwnerSession);
    let used = active.saturating_add(starting);
    if counts_as_worker
        && let Some(cap) = effective_cap
        && used >= cap
    {
        push_unique(&mut blocked, "full");
    }
    // Pre-SCALE-01: `capacity.limit` is derived from default `rlim_cur` (often 256 -> limit 12 on macOS),
    // so it stays advisory until SCALE-01 raises `RLIMIT_NOFILE` at core startup. Keep `machine_limit`
    // in `REASON_CODES` and `check_explicit_target` ready for SCALE-01.

    let mut demoted = Vec::new();
    check_health_and_demotions(facts, fleet, &active_conds, &mut blocked, &mut demoted);

    let scale = effective_cap.unwrap_or(suggested).max(1) as f32;
    let free_share = (scale - used as f32) / scale;
    Candidate {
        machine: facts.machine.clone(),
        eligible: blocked.is_empty(),
        blocked_by: blocked,
        tier: tier_rank(eff.placement),
        demoted_by: demoted,
        applied_conditions: eff.applied_conditions,
        free_share,
        active: Some(active),
        starting: Some(starting),
        owner_max: effective_cap,
        suggested: Some(suggested),
        missing_needs,
    }
}

fn rank_candidates(a: &Candidate, b: &Candidate) -> Ordering {
    let fs_a = if a.free_share.is_finite() {
        a.free_share
    } else {
        f32::NEG_INFINITY
    };
    let fs_b = if b.free_share.is_finite() {
        b.free_share
    } else {
        f32::NEG_INFINITY
    };
    a.tier
        .cmp(&b.tier)
        .then_with(|| a.demoted_by.len().cmp(&b.demoted_by.len()))
        .then_with(|| fs_b.total_cmp(&fs_a))
        .then_with(|| b.machine.is_local().cmp(&a.machine.is_local()))
        .then_with(|| a.machine.as_label().cmp(b.machine.as_label()))
}

fn check_explicit_target(
    target: &MachineRef,
    candidates: &[Candidate],
    facts_list: &[MachineFacts],
) -> Result<(), Refusal> {
    let name = target.as_label();
    let Some(cand) = candidates.iter().find(|c| &c.machine == target) else {
        return Err(Refusal {
            code: RefusalCode::Offline,
            message: format!("{name} is offline or not linked."),
            candidates: candidates.to_vec(),
        });
    };
    let facts = facts_list.iter().find(|f| &f.machine == target);
    let has = |code: &str| cand.blocked_by.iter().any(|b| b == code);
    if has("read_only") {
        return Err(Refusal {
            code: RefusalCode::ReadOnlyLink,
            message: format!("The link to {name} is Read only. Change it in Settings > Machines."),
            candidates: candidates.to_vec(),
        });
    }
    if has("update_needed") {
        return Err(Refusal {
            code: RefusalCode::UnsupportedVersion,
            message: format!(
                "{name} runs a different Nunchiro protocol version and needs an update."
            ),
            candidates: candidates.to_vec(),
        });
    }
    if has("offline") {
        let extra = facts
            .and_then(|f| f.last_error.as_deref())
            .filter(|s| !s.is_empty())
            .map(|e| format!(" ({e})"))
            .unwrap_or_default();
        return Err(Refusal {
            code: RefusalCode::Offline,
            message: format!("{name} is offline{extra}."),
            candidates: candidates.to_vec(),
        });
    }
    if has("access_below_mode") {
        return Err(Refusal {
            code: RefusalCode::ApprovalRequired,
            message: format!(
                "{name} has a lower link access level than the requested permission mode."
            ),
            candidates: candidates.to_vec(),
        });
    }
    if has("no_folder") {
        return Err(Refusal {
            code: RefusalCode::ProjectNotAllowed,
            message: format!(
                "No folder on {name} for this project. Map it in Settings > Projects > Folders."
            ),
            candidates: candidates.to_vec(),
        });
    }
    if has("needs_unmet") {
        let missing = if cand.missing_needs.is_empty() {
            "required capabilities".to_string()
        } else {
            cand.missing_needs.join(", ")
        };
        return Err(Refusal {
            code: RefusalCode::NeedsUnmet,
            message: format!("{name} does not provide {missing}."),
            candidates: candidates.to_vec(),
        });
    }
    if has("full") {
        let cap = cand.owner_max.unwrap_or(0);
        let active = cand.active.unwrap_or(0);
        let starting = cand.starting.unwrap_or(0);
        return Err(Refusal {
            code: RefusalCode::CapacityFull,
            message: format!(
                "{name} is at its cap of {cap} workers ({active} active, {starting} starting)."
            ),
            candidates: candidates.to_vec(),
        });
    }
    if has("machine_limit") {
        return Err(Refusal {
            code: RefusalCode::CapacityFull,
            message: format!("{name} has reached its operating system session limit."),
            candidates: candidates.to_vec(),
        });
    }
    // Note: `placement_off`, `memory_critical`, and `disk_critical` do NOT refuse an explicit
    // named or pinned target (§5.11.7 "Off: You or a Lead can still name it", §5.11.8 memory/disk hold).
    Ok(())
}

fn check_continues_target(
    target: &MachineRef,
    candidates: &[Candidate],
    facts_list: &[MachineFacts],
) -> Result<(), Refusal> {
    if target.is_local() {
        return Ok(());
    }
    let name = target.as_label();
    let Some(cand) = candidates.iter().find(|c| &c.machine == target) else {
        return Err(Refusal {
            code: RefusalCode::Offline,
            message: format!("{name} is offline or not linked."),
            candidates: candidates.to_vec(),
        });
    };
    let has = |code: &str| cand.blocked_by.iter().any(|b| b == code);
    if has("read_only") {
        return Err(Refusal {
            code: RefusalCode::ReadOnlyLink,
            message: format!("The link to {name} is Read only. Change it in Settings > Machines."),
            candidates: candidates.to_vec(),
        });
    }
    if has("update_needed") {
        return Err(Refusal {
            code: RefusalCode::UnsupportedVersion,
            message: format!(
                "{name} runs a different Nunchiro protocol version and needs an update."
            ),
            candidates: candidates.to_vec(),
        });
    }
    if has("offline") {
        let extra = facts_list
            .iter()
            .find(|f| &f.machine == target)
            .and_then(|f| f.last_error.as_deref())
            .filter(|s| !s.is_empty())
            .map(|e| format!(" ({e})"))
            .unwrap_or_default();
        return Err(Refusal {
            code: RefusalCode::Offline,
            message: format!("{name} is offline{extra}."),
            candidates: candidates.to_vec(),
        });
    }
    if has("access_below_mode") {
        return Err(Refusal {
            code: RefusalCode::ApprovalRequired,
            message: format!(
                "{name} has a lower link access level than the requested permission mode."
            ),
            candidates: candidates.to_vec(),
        });
    }
    Ok(())
}

fn format_no_ready_machine(candidates: &[Candidate]) -> String {
    if candidates.is_empty() {
        return "no ready machine is available.".into();
    }
    let parts: Vec<String> = candidates
        .iter()
        .map(|c| {
            let reasons = if c.blocked_by.is_empty() {
                "unavailable".to_string()
            } else {
                c.blocked_by.join(", ")
            };
            format!("{}: {reasons}", c.machine.as_label())
        })
        .collect();
    format!("no ready machine ({})", parts.join("; "))
}

/// Pure, deterministic placement function (§5.11.6).
///
/// Precedence (first rule decides):
/// 1. Local-only class (`local_only(ask.class)`) -> This Mac (`local_only`), or refusal if another machine is named.
/// 2. Continues (`ask.continues` in durable route map) -> that machine (`continues`), or `offline`. Never moves.
/// 3. Named machine (`Target::Local | Target::Machine`) -> that machine (`named`), or typed refusal. Never moves.
/// 4. Project pinned (`RunsOn::This | RunsOn::Machine`) -> that machine (`project_pinned`), or typed refusal. Never moves.
/// 5. Balanced (`Target::Any`, `RunsOn::Any`, or `FleetRunsOn::Any`) -> filter + rank (`balanced`), or `no_ready_machine`.
/// 6. Otherwise -> This Mac (`default_local`).
pub fn place(
    ask: &Ask,
    fleet: &FleetSnapshot,
    policy: &MetaFileV2,
    places: &ProjectPlaces,
) -> Result<Decision, Refusal> {
    let all_needs = combined_needs(ask.needs, &places.needs);
    let candidates: Vec<Candidate> = fleet
        .machines
        .iter()
        .map(|m| evaluate_candidate(m, ask, fleet, policy, places, &all_needs))
        .collect();

    // 1. Local-only seat class always stays on This Mac; naming another machine fails closed.
    if local_only(ask.class) {
        if matches!(ask.target, Target::Machine { .. }) {
            return Err(Refusal {
                code: RefusalCode::LocalOnly,
                message: local_only_sentence(ask.class).to_string(),
                candidates,
            });
        }
        return Ok(Decision {
            machine: MachineRef::Local,
            rule: "local_only".into(),
            candidates,
        });
    }

    // 2. Continues a session/worktree on its durable route; never moves.
    if let Some(session_id) = ask.continues
        && let Some(routed) = fleet.routes.get(session_id)
    {
        check_continues_target(routed, &candidates, &fleet.machines)?;
        return Ok(Decision {
            machine: routed.clone(),
            rule: "continues".into(),
            candidates,
        });
    }

    // 3. Named machine (`--machine <alias>`, MCP `machine`, or `local`); never moves or falls back.
    match &ask.target {
        Target::Local => {
            check_explicit_target(&MachineRef::Local, &candidates, &fleet.machines)?;
            return Ok(Decision {
                machine: MachineRef::Local,
                rule: "named".into(),
                candidates,
            });
        }
        Target::Machine { alias } => {
            let target = MachineRef::alias(alias.clone());
            check_explicit_target(&target, &candidates, &fleet.machines)?;
            return Ok(Decision {
                machine: target,
                rule: "named".into(),
                candidates,
            });
        }
        Target::Any | Target::Unset => {}
    }

    // 4. Project pinned (`Place.default_machine` or `Place.runs_on = "this"`); never moves (§5.9 rule 5, §5.11.6 step 4).
    if matches!(ask.target, Target::Unset | Target::Any) {
        match &places.runs_on {
            RunsOn::This => {
                check_explicit_target(&MachineRef::Local, &candidates, &fleet.machines)?;
                return Ok(Decision {
                    machine: MachineRef::Local,
                    rule: "project_pinned".into(),
                    candidates,
                });
            }
            RunsOn::Machine { alias } => {
                let target = MachineRef::alias(alias.clone());
                check_explicit_target(&target, &candidates, &fleet.machines)?;
                return Ok(Decision {
                    machine: target,
                    rule: "project_pinned".into(),
                    candidates,
                });
            }
            RunsOn::Any | RunsOn::Default => {}
        }
    }

    // 5. Balanced placement (opt-in only: Target::Any, project RunsOn::Any, or fleet default Any).
    let balanced = ask.target == Target::Any
        || places.runs_on == RunsOn::Any
        || (places.runs_on == RunsOn::Default && policy.fleet.runs_on == FleetRunsOn::Any);
    if balanced {
        let mut eligible: Vec<&Candidate> = candidates.iter().filter(|c| c.eligible).collect();
        eligible.sort_by(|a, b| rank_candidates(a, b));
        let Some(winner) = eligible.first() else {
            return Err(Refusal {
                code: RefusalCode::NoReadyMachine,
                message: format_no_ready_machine(&candidates),
                candidates,
            });
        };
        return Ok(Decision {
            machine: winner.machine.clone(),
            rule: "balanced".into(),
            candidates,
        });
    }

    // 6. Default local (`FleetRunsOn::This`). Still checks explicit `needs` and local worker cap.
    check_explicit_target(&MachineRef::Local, &candidates, &fleet.machines)?;
    Ok(Decision {
        machine: MachineRef::Local,
        rule: "default_local".into(),
        candidates,
    })
}

/// Execute a placement decision with honest `start_outcome_unknown` same-machine reconciliation
/// and bounded pre-side-effect retries (max 3 total attempts) for balanced starts ONLY.
///
/// - Named, pinned, continued, local-only, and default-local starts NEVER try another machine.
/// - A lost/ambiguous reply (`start_outcome_unknown`) reconciles on the SAME destination using
///   `reconcile_same` and NEVER tries another candidate.
/// - Only definite pre-side-effect refusals (`capacity_full`, `offline`) advance to the next
///   eligible candidate during a balanced start; every failed attempt is recorded in `placed.tried`.
pub fn run_placement_attempts<T, F, R>(
    decision: &Decision,
    mut try_target: F,
    mut reconcile_same: R,
) -> Result<(T, PlacedReply), String>
where
    F: FnMut(&MachineRef) -> Result<T, String>,
    R: FnMut(&MachineRef) -> Result<T, String>,
{
    let targets: Vec<MachineRef> = if decision.rule == "balanced" {
        let mut ranked = decision.ranked_eligible();
        if ranked.is_empty() {
            ranked.push(decision.machine.clone());
        }
        ranked.truncate(MAX_BALANCED_ATTEMPTS);
        ranked
    } else {
        vec![decision.machine.clone()]
    };

    let mut tried = Vec::new();
    let total = targets.len();
    for (idx, target) in targets.into_iter().enumerate() {
        match try_target(&target) {
            Ok(val) => {
                return Ok((val, PlacedReply::from_decision(decision, &target, tried)));
            }
            Err(err) => {
                if RefusalCode::parse(&err) == Some(RefusalCode::StartOutcomeUnknown) {
                    return match reconcile_same(&target) {
                        Ok(val) => Ok((val, PlacedReply::from_decision(decision, &target, tried))),
                        Err(_) => Err(err),
                    };
                }
                if decision.rule == "balanced" && is_definite_pre_side_effect_refusal(&err) {
                    let code = RefusalCode::parse(&err).unwrap_or(RefusalCode::Offline);
                    tried.push(TriedAttempt {
                        machine: target.as_label().to_string(),
                        code,
                        message: err.clone(),
                    });
                    if idx + 1 < total {
                        continue;
                    }
                    if tried.len() > 1 {
                        let summary: Vec<String> = tried
                            .iter()
                            .map(|t| format!("{} ({})", t.machine, t.code.as_str()))
                            .collect();
                        return Err(format!("{err} (tried: {})", summary.join(", ")));
                    }
                    return Err(err);
                }
                return Err(err);
            }
        }
    }
    Err(RefusalCode::NoReadyMachine.format("no ready machine is available"))
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
