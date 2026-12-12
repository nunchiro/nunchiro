//! `machine-meta.v2.json` policy store, 5-level `LinkAccess`, narrowing `when` rules,
//! `ReadOnlyLink` hidden store, folder notes (`auto | manual | excluded`), and v1 downgrade shadow.
use super::{MachineAccess, health, meta, valid_alias};
use crate::store;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub const FILE_NAME_V2: &str = "machine-meta.v2.json";
pub const VERSION_V2: u32 = 2;
const STORE_V2_MAX_BYTES: u64 = 512 * 1024;
pub const LABELS_MAX: usize = 16;
pub const LABEL_LEN_MAX: usize = 32;
pub const HEAVY_JOBS_MIN: u32 = 1;
pub const HEAVY_JOBS_MAX: u32 = 64;
pub const WHEN_RULES_MAX: usize = 32;
pub const NEEDS_MAX: usize = 16;
pub const NEED_LEN_MAX: usize = 64;

/// 5-level directed link access. Order matters: ceiling comparison is `session_mode <= link.access`.
/// Wire names keep the four existing `MachineAccess` strings and add `read-only`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum LinkAccess {
    #[serde(rename = "read-only")]
    ReadOnly,
    #[default]
    #[serde(rename = "approval-required")]
    Manual,
    #[serde(rename = "auto-accept-edits")]
    AcceptEdits,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "full-access")]
    FullAccess,
}

impl LinkAccess {
    pub const fn as_wire_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::Manual => "approval-required",
            Self::AcceptEdits => "auto-accept-edits",
            Self::Auto => "auto",
            Self::FullAccess => "full-access",
        }
    }

    pub const fn as_cli_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::Manual => "manual",
            Self::AcceptEdits => "accept-edits",
            Self::Auto => "auto",
            Self::FullAccess => "full-access",
        }
    }

    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "read-only" => Ok(Self::ReadOnly),
            "manual" | "approval-required" => Ok(Self::Manual),
            "accept-edits" | "auto-accept-edits" => Ok(Self::AcceptEdits),
            "auto" => Ok(Self::Auto),
            "full-access" => Ok(Self::FullAccess),
            other => Err(format!(
                "invalid access level {other:?}; use read-only, manual, accept-edits, auto, or full-access"
            )),
        }
    }

    pub const fn to_writable(self) -> Option<MachineAccess> {
        match self {
            Self::ReadOnly => None,
            Self::Manual => Some(MachineAccess::ApprovalRequired),
            Self::AcceptEdits => Some(MachineAccess::AutoAcceptEdits),
            Self::Auto => Some(MachineAccess::Auto),
            Self::FullAccess => Some(MachineAccess::FullAccess),
        }
    }
}

impl From<MachineAccess> for LinkAccess {
    fn from(value: MachineAccess) -> Self {
        match value {
            MachineAccess::ApprovalRequired => Self::Manual,
            MachineAccess::AutoAcceptEdits => Self::AcceptEdits,
            MachineAccess::Auto => Self::Auto,
            MachineAccess::FullAccess => Self::FullAccess,
        }
    }
}

/// Interim core helper for the synced `Allow Full access` unlock: returns `true` until the
/// stored master setting is wired in a later wave.
pub fn allow_full_access_unlocked(_home: &Path) -> bool {
    true
}

pub fn check_allow_full_access(home: &Path) -> Result<(), String> {
    if allow_full_access_unlocked(home) {
        Ok(())
    } else {
        Err("Allow Full access is off; turn it on in Permissions & Approvals".into())
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FleetRunsOn {
    #[default]
    This,
    Any,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Fleet {
    #[serde(default)]
    pub runs_on: FleetRunsOn,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// Machine placement preference. Ordered from widest (`Prefer`) to narrowest (`Off`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Prefer,
    #[default]
    Normal,
    Avoid,
    Off,
}

impl Placement {
    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "prefer" => Ok(Self::Prefer),
            "normal" => Ok(Self::Normal),
            "avoid" => Ok(Self::Avoid),
            "off" => Ok(Self::Off),
            other => Err(format!(
                "invalid placement {other:?}; use prefer, normal, avoid, or off"
            )),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Pacing {
    #[default]
    Automatic,
    Off,
}

impl Pacing {
    pub fn parse_cli(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "auto" | "automatic" => Ok(Self::Automatic),
            "off" => Ok(Self::Off),
            other => Err(format!("invalid pacing {other:?}; use auto or off")),
        }
    }
}

/// Folder note provenance in `machine-meta.v2.json`. Notes never grant starts (`Config.projects` does).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FolderSource {
    Auto,
    #[default]
    #[serde(alias = "owner")]
    Manual,
    Excluded,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FolderNote {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub source: FolderSource,
    #[serde(default)]
    pub checked_at_ms: u64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_transport() -> String {
    "ssh".into()
}

/// Complete link record for a `Read only` machine. Stored ONLY in `machine-meta.v2.json` and
/// absent from both v1 granting stores (`machines.json` and `settings.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ReadOnlyLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u32>,
    #[serde(default = "default_transport")]
    pub transport: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_at_ms: Option<u64>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for ReadOnlyLink {
    fn default() -> Self {
        Self {
            host: None,
            user: None,
            port: None,
            transport: default_transport(),
            linked_at_ms: None,
            extra: serde_json::Map::new(),
        }
    }
}

/// Reserved schema entry for future custom signals. Never executed and no UI in v1.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SignalDef {
    #[serde(default)]
    pub on: String,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub every_s: u32,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Adjust {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy_jobs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Adjust {
    pub fn is_empty(&self) -> bool {
        self.placement.is_none() && self.heavy_jobs.is_none() && self.max_workers.is_none()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct When {
    #[serde(rename = "if")]
    pub r#if: String,
    #[serde(default)]
    pub set: Adjust,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// The 2 built-in default condition rows active when a machine is linked (`when: None`).
pub fn default_when_rows() -> Vec<When> {
    vec![
        When {
            r#if: "on_battery".into(),
            set: Adjust {
                placement: Some(Placement::Avoid),
                ..Default::default()
            },
            extra: serde_json::Map::new(),
        },
        When {
            r#if: "disk_low".into(),
            set: Adjust {
                placement: Some(Placement::Avoid),
                ..Default::default()
            },
            extra: serde_json::Map::new(),
        },
    ]
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MachinePolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_note: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub labels: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy_jobs: Option<u32>,
    #[serde(default)]
    pub placement: Placement,
    #[serde(default)]
    pub pacing: Pacing,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_low_gb: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Vec<When>>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl MachinePolicy {
    pub fn effective_when_rows(&self) -> Vec<When> {
        self.when.clone().unwrap_or_else(default_when_rows)
    }

    pub fn is_default(&self) -> bool {
        self.role_note.is_none()
            && self.labels.is_empty()
            && self.max_workers.is_none()
            && self.heavy_jobs.is_none()
            && self.placement == Placement::Normal
            && self.pacing == Pacing::Automatic
            && self.disk_low_gb.is_none()
            && self.when.is_none()
            && self.extra.is_empty()
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MachineEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub policy: MachinePolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<ReadOnlyLink>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<PathBuf, FolderNote>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl MachineEntry {
    pub fn is_empty(&self) -> bool {
        self.display_name.is_none()
            && self.policy.is_default()
            && self.read_only.is_none()
            && self.folders.is_empty()
            && self.extra.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaFileV2 {
    pub version: u32,
    #[serde(default)]
    pub fleet: Fleet,
    #[serde(default)]
    pub this_machine: MachinePolicy,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub machines: BTreeMap<String, MachineEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signals: BTreeMap<String, SignalDef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<meta::CleanupNotice>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for MetaFileV2 {
    fn default() -> Self {
        Self::new()
    }
}

impl MetaFileV2 {
    pub fn new() -> Self {
        Self {
            version: VERSION_V2,
            fleet: Fleet::default(),
            this_machine: MachinePolicy::default(),
            machines: BTreeMap::new(),
            signals: BTreeMap::new(),
            notices: Vec::new(),
            extra: serde_json::Map::new(),
        }
    }

    pub fn from_v1(v1: meta::MetaFile) -> Self {
        let mut out = Self::new();
        out.this_machine.role_note = v1.this_mac.role_note;
        out.this_machine.max_workers = v1.this_mac.max_workers;
        for (alias, m) in v1.machines {
            out.machines.insert(
                alias,
                MachineEntry {
                    policy: MachinePolicy {
                        role_note: m.role_note,
                        max_workers: m.max_workers,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        }
        out.notices = v1.notices;
        out
    }

    /// Build the `machine-meta.v1.json` downgrade shadow (`role_note`, `max_workers <= 64`,
    /// excluding `ReadOnly` machines).
    pub fn to_v1_shadow(&self) -> meta::MetaFile {
        let cap_v1 = |cap: Option<u32>| cap.filter(|&n| n <= meta::MAX_WORKERS_MAX);
        let mut machines = BTreeMap::new();
        for (alias, entry) in &self.machines {
            if entry.read_only.is_some() {
                continue;
            }
            let m = meta::Meta {
                role_note: entry.policy.role_note.clone(),
                max_workers: cap_v1(entry.policy.max_workers),
            };
            if !m.is_empty() {
                machines.insert(alias.clone(), m);
            }
        }
        meta::MetaFile {
            version: meta::VERSION,
            this_mac: meta::Meta {
                role_note: self.this_machine.role_note.clone(),
                max_workers: cap_v1(self.this_machine.max_workers),
            },
            machines,
            notices: self.notices.clone(),
        }
    }

    pub fn is_read_only(&self, alias: &str) -> bool {
        self.machines
            .get(alias)
            .is_some_and(|e| e.read_only.is_some())
    }

    pub fn read_only_aliases(&self) -> Vec<String> {
        self.machines
            .iter()
            .filter(|(_, v)| v.read_only.is_some())
            .map(|(k, _)| k.clone())
            .collect()
    }

    pub fn policy_for(&self, target: &meta::MetaTarget) -> MachinePolicy {
        match target {
            meta::MetaTarget::ThisMac => self.this_machine.clone(),
            meta::MetaTarget::Alias { alias } => self
                .machines
                .get(alias)
                .map(|e| e.policy.clone())
                .unwrap_or_default(),
        }
    }
}

/// Result of evaluating a `MachinePolicy` with active condition names (narrowing only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePolicy {
    pub placement: Placement,
    pub max_workers: Option<u32>,
    pub heavy_jobs: Option<u32>,
    pub applied_conditions: Vec<String>,
}

const KNOWN_CONDITIONS: &[&str] = &[
    "on_battery",
    "low_power",
    "disk_low",
    "memory_tight",
    "busy",
];

pub fn is_known_condition(name: &str) -> bool {
    KNOWN_CONDITIONS.contains(&name)
}

/// Compute active condition names from a `health::Snapshot`. Missing readings never trigger a condition.
pub fn active_conditions(
    snapshot: &health::Snapshot,
    disk_low_gb: Option<u32>,
) -> BTreeSet<String> {
    let mut active = BTreeSet::new();
    if let Some(power) = &snapshot.health.power {
        if power.source == "battery" {
            active.insert("on_battery".into());
        }
        if power.low_power == Some(true) {
            active.insert("low_power".into());
        }
    }
    let disk_low = snapshot.health.disk.iter().any(|d| {
        if matches!(d.level.as_str(), "low" | "critical") {
            return true;
        }
        if let (Some(threshold), Some(free)) = (disk_low_gb, d.free_gb) {
            return free < u64::from(threshold);
        }
        false
    });
    if disk_low {
        active.insert("disk_low".into());
    }
    if matches!(snapshot.health.memory.level.as_str(), "warn" | "critical") {
        active.insert("memory_tight".into());
    }
    if snapshot
        .health
        .cpu
        .idle_cores
        .is_some_and(|idle| idle < 2.0)
    {
        active.insert("busy".into());
    }
    active
}

fn narrow_opt(base: Option<u32>, rule: Option<u32>) -> Option<u32> {
    match (base, rule) {
        (Some(b), Some(r)) => Some(b.min(r)),
        (Some(b), None) => Some(b),
        (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

/// Evaluate `policy` against `active` conditions.
/// Rows can ONLY narrow (order-independent); unknown `if` values are kept and ignored.
pub fn effective_policy(policy: &MachinePolicy, active: &BTreeSet<String>) -> EffectivePolicy {
    let mut placement = policy.placement;
    let mut max_workers = policy.max_workers;
    let mut heavy_jobs = policy.heavy_jobs;
    let mut applied = Vec::new();
    for row in policy.effective_when_rows() {
        if !is_known_condition(&row.r#if) || !active.contains(&row.r#if) {
            continue;
        }
        if let Some(p) = row.set.placement {
            placement = placement.max(p);
        }
        max_workers = narrow_opt(max_workers, row.set.max_workers);
        heavy_jobs = narrow_opt(heavy_jobs, row.set.heavy_jobs);
        if !applied.contains(&row.r#if) {
            applied.push(row.r#if);
        }
    }
    EffectivePolicy {
        placement,
        max_workers,
        heavy_jobs,
        applied_conditions: applied,
    }
}

/// Resolve effective heavy job slots against automatic `cores / 5` baseline (never widens).
pub fn effective_heavy_slots(
    policy: &MachinePolicy,
    active: &BTreeSet<String>,
    auto_slots: u32,
) -> u32 {
    let base_slots = policy.heavy_jobs.unwrap_or(auto_slots);
    let mut slots = base_slots;
    for row in policy.effective_when_rows() {
        if is_known_condition(&row.r#if)
            && active.contains(&row.r#if)
            && let Some(limit) = row.set.heavy_jobs
        {
            slots = slots.min(limit);
        }
    }
    slots.max(1)
}

pub fn validate_label(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty()
        || s.len() > LABEL_LEN_MAX
        || !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b":-".contains(&b))
    {
        return Err(format!(
            "invalid machine label {raw:?}: use 1-{LABEL_LEN_MAX} lowercase letters, digits, ':' or '-'"
        ));
    }
    Ok(s.to_string())
}

pub fn validate_heavy_jobs(n: u32) -> Result<u32, String> {
    if !(HEAVY_JOBS_MIN..=HEAVY_JOBS_MAX).contains(&n) {
        return Err(format!(
            "heavy jobs must be between {HEAVY_JOBS_MIN} and {HEAVY_JOBS_MAX}"
        ));
    }
    Ok(n)
}

pub fn validate_disk_low_gb(n: u32) -> Result<u32, String> {
    if n == 0 {
        return Err("low disk mark must be at least 1 GB".into());
    }
    Ok(n)
}

pub fn validate_need(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty()
        || s.len() > NEED_LEN_MAX
        || !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b":._-".contains(&b))
    {
        return Err(format!(
            "invalid capability need {raw:?}: use 1-{NEED_LEN_MAX} lowercase letters, digits, ':', '.', '_' or '-'"
        ));
    }
    Ok(s.to_string())
}

pub fn validate_needs(raw: &[String]) -> Result<Vec<String>, String> {
    let mut set = BTreeSet::new();
    for item in raw {
        set.insert(validate_need(item)?);
    }
    if set.len() > NEEDS_MAX {
        return Err(format!("at most {NEEDS_MAX} capability needs per project"));
    }
    Ok(set.into_iter().collect())
}

pub fn validate_when_rule(rule: &When) -> Result<(), String> {
    if rule.r#if.is_empty()
        || rule.r#if.len() > 64
        || rule.r#if.chars().any(char::is_control)
        || rule.r#if.chars().any(char::is_whitespace)
    {
        return Err(format!("invalid condition name {:?}", rule.r#if));
    }
    if rule.set.is_empty() {
        return Err("condition rule must set placement, heavy_jobs, or max_workers".into());
    }
    if let Some(h) = rule.set.heavy_jobs {
        validate_heavy_jobs(h)?;
    }
    if let Some(m) = rule.set.max_workers {
        meta::validate_max_workers(m)?;
    }
    Ok(())
}

fn validate_policy(p: &MachinePolicy) -> Result<(), String> {
    if let Some(note) = &p.role_note {
        let checked = meta::validate_role_note(note)?;
        if checked.as_deref() != Some(note.as_str()) {
            return Err("role note has leading or trailing whitespace".into());
        }
    }
    if p.labels.len() > LABELS_MAX {
        return Err(format!("at most {LABELS_MAX} labels per machine"));
    }
    for label in &p.labels {
        validate_label(label)?;
    }
    if p.max_workers == Some(0) {
        return Err("worker cap must be at least 1".into());
    }
    if let Some(heavy) = p.heavy_jobs {
        validate_heavy_jobs(heavy)?;
    }
    if let Some(gb) = p.disk_low_gb {
        validate_disk_low_gb(gb)?;
    }
    if let Some(rows) = &p.when {
        if rows.len() > WHEN_RULES_MAX {
            return Err(format!(
                "at most {WHEN_RULES_MAX} condition rules per machine"
            ));
        }
        for row in rows {
            validate_when_rule(row)?;
        }
    }
    Ok(())
}

fn validate_v2(file: &MetaFileV2) -> Result<(), String> {
    if file.version != VERSION_V2 {
        return Err(format!(
            "unsupported machine metadata v2 version: {}",
            file.version
        ));
    }
    validate_policy(&file.this_machine)?;
    for (alias, entry) in &file.machines {
        valid_alias(alias)?;
        validate_policy(&entry.policy)?;
        if let Some(ro) = &entry.read_only {
            if let Some(host) = &ro.host {
                super::discovery::validate(host, ro.user.as_deref(), ro.port)?;
            } else if ro.user.is_some() || ro.port.is_some() {
                super::discovery::validate(alias, ro.user.as_deref(), ro.port)?;
            }
        }
    }
    Ok(())
}

pub fn path_v2(home: &Path) -> PathBuf {
    home.join(FILE_NAME_V2)
}

/// Load `machine-meta.v2.json` (fail-closed on corrupt/symlink/bad version).
/// Falls back to migrating `machine-meta.v1.json` in memory when v2 does not exist yet.
pub fn load_v2(home: &Path) -> Result<MetaFileV2, String> {
    match store::read_regular(&path_v2(home)) {
        Ok(bytes) => {
            let file: MetaFileV2 = serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid machine metadata v2 store: {e}"))?;
            validate_v2(&file)?;
            Ok(file)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let v1 = meta::load_v1_only(home)?;
            Ok(MetaFileV2::from_v1(v1))
        }
        Err(e) => Err(format!("invalid machine metadata v2 store: {e}")),
    }
}

pub fn load_v2_or_default(home: &Path) -> MetaFileV2 {
    match load_v2(home) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("nunchiro: machine metadata v2 unreadable ({e}); using defaults");
            MetaFileV2::new()
        }
    }
}

/// Save `machine-meta.v2.json` and immediately refresh the `machine-meta.v1.json` downgrade shadow.
pub fn save_v2(home: &Path, file: &MetaFileV2) -> Result<(), String> {
    validate_v2(file)?;
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    store::write_capped(&path_v2(home), &bytes, STORE_V2_MAX_BYTES)?;
    let shadow = file.to_v1_shadow();
    meta::save(home, &shadow)?;
    Ok(())
}

pub fn is_read_only(home: &Path, alias: &str) -> Result<bool, String> {
    Ok(load_v2(home)?.is_read_only(alias))
}

/// Directed link view for map/CLI/API (`Request::Links`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct LinkView {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    pub access: LinkAccess,
    pub transport: String,
    pub state: String,
    #[serde(default)]
    pub editable: bool,
}

/// Writable fleet totals. `Read only` machines are strictly excluded from writable counts and capacity.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FleetTotals {
    pub writable_machines: u32,
    pub read_only_machines: u32,
    pub active_workers: u32,
    pub capacity: u32,
}

pub fn compute_fleet_totals(
    local: Option<&meta::LocalMachine>,
    local_health: Option<&health::Snapshot>,
    machines: &[super::Status],
) -> FleetTotals {
    let mut totals = FleetTotals::default();
    if let Some(l) = local {
        totals.writable_machines += 1;
        totals.active_workers = totals.active_workers.saturating_add(l.active_workers);
        let cap = l
            .max_workers
            .or_else(|| local_health.map(|h| h.capacity.suggested))
            .unwrap_or(0);
        totals.capacity = totals.capacity.saturating_add(cap);
    }
    for m in machines {
        if m.access == LinkAccess::ReadOnly {
            totals.read_only_machines += 1;
            continue;
        }
        totals.writable_machines += 1;
        totals.active_workers = totals
            .active_workers
            .saturating_add(m.active_workers.unwrap_or(0));
        let cap = m
            .max_workers
            .or_else(|| m.health.as_ref().map(|h| h.capacity.suggested))
            .unwrap_or(0);
        totals.capacity = totals.capacity.saturating_add(cap);
    }
    totals
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PolicyPatch {
    #[serde(default, deserialize_with = "meta::de_patch")]
    pub role_note: Option<Option<String>>,
    #[serde(default, deserialize_with = "meta::de_patch")]
    pub max_workers: Option<Option<u32>>,
    #[serde(default, deserialize_with = "meta::de_patch")]
    pub heavy_jobs: Option<Option<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<Pacing>,
    #[serde(default, deserialize_with = "meta::de_patch")]
    pub disk_low_gb: Option<Option<u32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels_add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels_remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet_runs_on: Option<FleetRunsOn>,
}

impl PolicyPatch {
    pub fn is_empty(&self) -> bool {
        self.role_note.is_none()
            && self.max_workers.is_none()
            && self.heavy_jobs.is_none()
            && self.placement.is_none()
            && self.pacing.is_none()
            && self.disk_low_gb.is_none()
            && self.labels_add.is_empty()
            && self.labels_remove.is_empty()
            && self.fleet_runs_on.is_none()
    }

    pub fn summarize(&self) -> String {
        let mut parts = Vec::new();
        if let Some(note) = &self.role_note {
            parts.push(match note {
                Some(s) => format!("role_note={s:?}"),
                None => "role_note=clear".into(),
            });
        }
        if let Some(cap) = &self.max_workers {
            parts.push(match cap {
                Some(n) => format!("max_workers={n}"),
                None => "max_workers=automatic".into(),
            });
        }
        if let Some(heavy) = &self.heavy_jobs {
            parts.push(match heavy {
                Some(n) => format!("heavy_jobs={n}"),
                None => "heavy_jobs=automatic".into(),
            });
        }
        if let Some(p) = self.placement {
            parts.push(format!("placement={p:?}").to_lowercase());
        }
        if let Some(p) = self.pacing {
            parts.push(format!("pacing={p:?}").to_lowercase());
        }
        if let Some(gb) = &self.disk_low_gb {
            parts.push(match gb {
                Some(n) => format!("disk_low_gb={n}"),
                None => "disk_low_gb=automatic".into(),
            });
        }
        for l in &self.labels_add {
            parts.push(format!("label+{l}"));
        }
        for l in &self.labels_remove {
            parts.push(format!("label-{l}"));
        }
        if let Some(f) = self.fleet_runs_on {
            parts.push(format!("fleet.runs_on={f:?}").to_lowercase());
        }
        parts.join(", ")
    }
}

pub fn apply_policy_patch(
    policy: &mut MachinePolicy,
    fleet: &mut Fleet,
    patch: &PolicyPatch,
) -> Result<(), String> {
    if let Some(note_opt) = &patch.role_note {
        policy.role_note = match note_opt {
            Some(raw) => meta::validate_role_note(raw)?,
            None => None,
        };
    }
    if let Some(cap_opt) = &patch.max_workers {
        policy.max_workers = match cap_opt {
            Some(cap) => Some(meta::validate_max_workers(*cap)?),
            None => None,
        };
    }
    if let Some(heavy_opt) = &patch.heavy_jobs {
        policy.heavy_jobs = match heavy_opt {
            Some(h) => Some(validate_heavy_jobs(*h)?),
            None => None,
        };
    }
    if let Some(placement) = patch.placement {
        policy.placement = placement;
    }
    if let Some(pacing) = patch.pacing {
        policy.pacing = pacing;
    }
    if let Some(gb_opt) = &patch.disk_low_gb {
        policy.disk_low_gb = match gb_opt {
            Some(gb) => Some(validate_disk_low_gb(*gb)?),
            None => None,
        };
    }
    for rem in &patch.labels_remove {
        policy.labels.remove(rem.trim());
    }
    for add in &patch.labels_add {
        let valid = validate_label(add)?;
        policy.labels.insert(valid);
    }
    if policy.labels.len() > LABELS_MAX {
        return Err(format!("at most {LABELS_MAX} labels per machine"));
    }
    if let Some(runs_on) = patch.fleet_runs_on {
        fleet.runs_on = runs_on;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WhenAction {
    Add { rule: When },
    Remove { index: usize },
    Reset,
}

/// Unified action payload for `Request::MachinePolicy`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Action {
    Set {
        target: meta::MetaTarget,
        #[serde(flatten)]
        patch: PolicyPatch,
    },
    When {
        target: meta::MetaTarget,
        action: WhenAction,
    },
    Link {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        to: String,
        #[serde(default)]
        access: LinkAccess,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        transport: Option<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        preview_folders: BTreeMap<PathBuf, Vec<PathBuf>>,
    },
    Unlink {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        to: String,
    },
    FolderSet {
        machine: String,
        project: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remote_path: Option<PathBuf>,
    },
    Propose {
        target: meta::MetaTarget,
        #[serde(flatten)]
        patch: PolicyPatch,
        reason: String,
    },
}

pub const PROPOSE_REASON_MAX: usize = 200;

/// Validate a machine's project folder pairs: absolute, plain (no `.`, `..`, empty part or trailing `/`
/// except root), at most 4096 bytes, no control character; at most 64 pairs.
pub fn check_machine_folders(projects: &BTreeMap<PathBuf, PathBuf>) -> Result<(), String> {
    if projects.len() > 64 {
        return Err("at most 64 project folders per machine".into());
    }
    let plain = |p: &PathBuf| {
        p.to_str().is_some_and(|s| {
            s.starts_with('/')
                && s.len() <= 4096
                && !s.chars().any(char::is_control)
                && (s == "/"
                    || s[1..]
                        .split('/')
                        .all(|part| !matches!(part, "" | "." | "..")))
        })
    };
    match projects.iter().find(|(k, v)| !plain(k) || !plain(v)) {
        Some((k, v)) => Err(format!(
            "invalid project folder pair {} -> {}: use absolute paths without . or .. or a trailing /",
            k.display(),
            v.display()
        )),
        None => Ok(()),
    }
}

/// Check that a link mutation originates on This Mac. Remote-origin links are read-only here in v1.
pub fn check_local_origin(home: &Path, from: Option<&str>) -> Result<(), String> {
    let Some(origin) = from.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let local_id = health::machine_id(home);
    if origin == "this" || origin == "this-mac" || origin == "local" || origin == local_id {
        return Ok(());
    }
    Err(format!(
        "remote-origin link is read-only here. Change this link on {origin}."
    ))
}

pub fn validate_transport(raw: Option<String>) -> Result<String, String> {
    match raw.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("ssh") => Ok("ssh".into()),
        Some("ssh+tailscale") => Ok("ssh+tailscale".into()),
        Some(other) => Err(format!(
            "invalid link transport {other:?}; use ssh or ssh+tailscale"
        )),
    }
}

/// Apply Owner Decision 3 link-time preview auto-mapping:
/// ONLY at initial link creation AND ONLY when `candidates.len() == 1` AND never when `Excluded`.
pub fn apply_link_time_preview(
    v2: &mut MetaFileV2,
    alias: &str,
    projects: &mut BTreeMap<PathBuf, PathBuf>,
    preview_folders: &BTreeMap<PathBuf, Vec<PathBuf>>,
    is_new_link: bool,
    writable: bool,
    now_ms: u64,
) -> Result<(), String> {
    if !is_new_link || !writable || preview_folders.is_empty() {
        return Ok(());
    }
    let entry = v2.machines.entry(alias.to_string()).or_default();
    for (home_dir, candidates) in preview_folders {
        let excluded = entry
            .folders
            .get(home_dir)
            .is_some_and(|n| n.source == FolderSource::Excluded);
        if excluded {
            continue;
        }
        match candidates.len() {
            1 => {
                let remote_dir = candidates[0].clone();
                let mut check_map = projects.clone();
                check_map.insert(home_dir.clone(), remote_dir.clone());
                check_machine_folders(&check_map)?;
                projects.insert(home_dir.clone(), remote_dir.clone());
                entry.folders.insert(
                    home_dir.clone(),
                    FolderNote {
                        path: Some(remote_dir),
                        state: "ready".into(),
                        source: FolderSource::Auto,
                        checked_at_ms: now_ms,
                        extra: serde_json::Map::new(),
                    },
                );
            }
            0 => {
                entry.folders.insert(
                    home_dir.clone(),
                    FolderNote {
                        path: None,
                        state: "not_found".into(),
                        source: FolderSource::Auto,
                        checked_at_ms: now_ms,
                        extra: serde_json::Map::new(),
                    },
                );
            }
            _ => {
                entry.folders.insert(
                    home_dir.clone(),
                    FolderNote {
                        path: None,
                        state: "several".into(),
                        source: FolderSource::Auto,
                        checked_at_ms: now_ms,
                        extra: serde_json::Map::new(),
                    },
                );
            }
        }
    }
    Ok(())
}

pub fn clean_propose_reason(raw: &str) -> Result<String, String> {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{061C}'
                        | '\u{200B}'..='\u{200F}'
                        | '\u{2028}'..='\u{202E}'
                        | '\u{2060}'..='\u{206F}'
                        | '\u{FEFF}'
                        | '\u{E0000}'..='\u{E007F}'
                )
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err("propose requires a non-empty --reason".into());
    }
    if trimmed.chars().count() > PROPOSE_REASON_MAX {
        return Err(format!(
            "propose reason must be at most {PROPOSE_REASON_MAX} characters"
        ));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
