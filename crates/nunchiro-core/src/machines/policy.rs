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
pub const LABELS_REMOVE_MAX: usize = 32;
pub const LABEL_LEN_MAX: usize = 32;
pub const DISPLAY_NAME_MAX: usize = 80;
pub const SUMMARY_LEN_MAX: usize = 320;
pub const MAX_MACHINE_FOLDERS: usize = 64;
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

/// Legacy fallback for `Allow Full access` from `machine-meta.v2.json` `fleet.allow_full_access`.
/// Absent or `null` defaults to `true`; explicit `false`, malformed non-boolean, or unreadable store fails closed (`false`).
pub fn legacy_allow_full_access(home: &Path) -> bool {
    let Ok(file) = load_v2(home) else {
        return false;
    };
    match file.fleet.extra.get("allow_full_access") {
        None | Some(serde_json::Value::Null) => true,
        Some(serde_json::Value::Bool(b)) => *b,
        Some(_) => false,
    }
}

/// Reads the synced `Allow Full access` master unlock:
/// 1. Primary source: `settings.json` `features["permissions.allow_full_access"]` (fail-closed `false` on unreadable,
///    oversized, malformed JSON, non-object `features`, or non-boolean value).
/// 2. Legacy fallback: `machine-meta.v2.json` `fleet.allow_full_access` (fail-closed on unreadable store or non-boolean).
/// 3. Absent/null defaults to `true` (preserving existing Desktop users on update).
pub fn allow_full_access_unlocked(home: &Path) -> bool {
    let path = home.join("settings.json");
    match crate::store::read_settings(&path) {
        Ok(bytes) => {
            let Ok(doc) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
                return false;
            };
            let Some(obj) = doc.as_object() else {
                return false;
            };
            if let Some(features) = obj.get("features") {
                if !features.is_null() && !features.is_object() {
                    return false;
                }
                if let Some(val) = features.get(crate::caps::ALLOW_FULL_ACCESS_KEY)
                    && !val.is_null()
                {
                    return matches!(val, serde_json::Value::Bool(true));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    legacy_allow_full_access(home)
}

pub fn check_allow_full_access(home: &Path) -> Result<(), String> {
    if allow_full_access_unlocked(home) {
        Ok(())
    } else {
        Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into())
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
    #[serde(rename = "owner", alias = "manual")]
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
    pub display_name: Option<String>,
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
        self.display_name.is_none()
            && self.role_note.is_none()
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
        self.machines.iter().any(|(k, e)| {
            let Some(ro) = &e.read_only else {
                return false;
            };
            k.eq_ignore_ascii_case(alias)
                || ro
                    .host
                    .as_deref()
                    .is_some_and(|h| h.eq_ignore_ascii_case(alias))
        })
    }

    pub fn read_only_key_ci(&self, alias: &str) -> Option<String> {
        self.machines
            .iter()
            .find(|(k, e)| e.read_only.is_some() && k.eq_ignore_ascii_case(alias))
            .map(|(k, _)| k.clone())
    }

    /// Returns the conflicting `ReadOnly` alias if `alias` or `host` collides (case-insensitively)
    /// with any existing `ReadOnly` machine's alias or `host`, skipping `ignore_key` when widening.
    pub fn read_only_conflict(
        &self,
        alias: &str,
        host: Option<&str>,
        ignore_key: Option<&str>,
    ) -> Option<String> {
        self.machines
            .iter()
            .find(|(k, e)| {
                let Some(ro) = &e.read_only else {
                    return false;
                };
                if ignore_key.is_some_and(|ig| k.eq_ignore_ascii_case(ig)) {
                    return false;
                }
                let matches = |candidate: &str| {
                    k.eq_ignore_ascii_case(candidate)
                        || ro
                            .host
                            .as_deref()
                            .is_some_and(|h| h.eq_ignore_ascii_case(candidate))
                };
                matches(alias) || host.is_some_and(matches)
            })
            .map(|(k, _)| k.clone())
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

    pub fn status_display_and_policy(
        &self,
        alias: &str,
    ) -> (Option<String>, Option<MachinePolicy>) {
        let Some(entry) = self.machines.get(alias) else {
            return (None, None);
        };
        let display_name = entry.display_name.clone();
        let mut pol = entry.policy.clone();
        pol.display_name = display_name.clone();
        (display_name, Some(pol))
    }

    pub fn apply_local(&self, local: &mut Option<meta::LocalMachine>) {
        if let Some(l) = local {
            l.display_name = self.this_machine.display_name.clone();
            l.max_workers = self.this_machine.max_workers;
        }
    }
}

/// Result of evaluating a `MachinePolicy` with active condition names (narrowing only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePolicy {
    pub placement: Placement,
    pub max_workers: Option<u32>,
    pub heavy_jobs: u32,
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

/// Compute active condition names from a machine's readings. Missing readings never trigger a condition.
pub fn active_conditions(
    health: &health::SystemHealth,
    disk_low_gb: Option<u32>,
) -> BTreeSet<String> {
    let mut active = BTreeSet::new();
    if let Some(power) = &health.power {
        if power.source == "battery" {
            active.insert("on_battery".into());
        }
        if power.low_power == Some(true) {
            active.insert("low_power".into());
        }
    }
    let disk_low = health.disk.iter().any(|d| {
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
    if matches!(health.memory.level.as_str(), "warn" | "critical") {
        active.insert("memory_tight".into());
    }
    if health.cpu.idle_cores.is_some_and(|idle| idle < 2.0) {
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

/// Evaluate `policy` against `active` conditions and the automatic `heavy_jobs` baseline
/// (`cores / 5`, >= 1). Rows can ONLY narrow (order-independent); unknown `if` values are kept
/// and ignored; `heavy_jobs: None` (`Automatic`) can NEVER be widened.
pub fn effective_policy(
    policy: &MachinePolicy,
    active: &BTreeSet<String>,
    auto_heavy_slots: u32,
) -> EffectivePolicy {
    let mut placement = policy.placement;
    let mut max_workers = policy.max_workers;
    let mut heavy_jobs = policy.heavy_jobs.unwrap_or(auto_heavy_slots.max(1));
    let mut applied = Vec::new();
    for row in policy.effective_when_rows() {
        if !is_known_condition(&row.r#if) || !active.contains(&row.r#if) {
            continue;
        }
        if let Some(p) = row.set.placement {
            placement = placement.max(p);
        }
        max_workers = narrow_opt(max_workers, row.set.max_workers);
        if let Some(limit) = row.set.heavy_jobs {
            heavy_jobs = heavy_jobs.min(limit);
        }
        if !applied.contains(&row.r#if) {
            applied.push(row.r#if);
        }
    }
    EffectivePolicy {
        placement,
        max_workers,
        heavy_jobs: heavy_jobs.max(1),
        applied_conditions: applied,
    }
}

/// Resolve effective heavy job slots against automatic `cores / 5` baseline (never widens).
pub fn effective_heavy_slots(
    policy: &MachinePolicy,
    active: &BTreeSet<String>,
    auto_slots: u32,
) -> u32 {
    effective_policy(policy, active, auto_slots).heavy_jobs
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
        if set.len() > NEEDS_MAX {
            return Err(format!("at most {NEEDS_MAX} capability needs per project"));
        }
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
    if let Some(name) = &p.display_name {
        check_stored_display_name(name)?;
    }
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

/// Validate and normalize a machine display name input: trims whitespace, returns `Ok(None)`
/// when empty (clearing the name), and rejects control, hidden/BiDi/tag, or oversize (> 80 chars) input.
pub fn validate_display_name(raw: &str) -> Result<Option<String>, String> {
    if raw
        .chars()
        .any(|c| c.is_control() || meta::is_hidden_unicode(c))
    {
        return Err("display name cannot contain control or hidden characters".into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > DISPLAY_NAME_MAX {
        return Err(format!(
            "display name must be at most {DISPLAY_NAME_MAX} characters"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn check_stored_display_name(name: &str) -> Result<(), String> {
    let checked = validate_display_name(name)?;
    if checked.as_deref() != Some(name) {
        return Err("display name must be non-empty without leading or trailing whitespace".into());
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
        if let Some(name) = &entry.display_name {
            check_stored_display_name(name)?;
        }
        if entry.policy.display_name.is_some() {
            return Err(format!(
                "machine {alias} display_name must be stored on machine entry, not policy"
            ));
        }
        validate_policy(&entry.policy)?;
        if let Some(ro) = &entry.read_only {
            validate_transport(Some(ro.transport.clone()))?;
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

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    ino: u64,
    len: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
    ctime_sec: i64,
    ctime_nsec: i64,
}

fn regular_stamp(path: &Path) -> Result<Option<FileStamp>, String> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_file() => Ok(Some(FileStamp {
            ino: m.ino(),
            len: m.len(),
            mtime_sec: m.mtime(),
            mtime_nsec: m.mtime_nsec(),
            ctime_sec: m.ctime(),
            ctime_nsec: m.ctime_nsec(),
        })),
        Ok(_) => Err(format!("{} is not a regular file", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

struct CachedV2 {
    v2_stamp: Option<FileStamp>,
    v1_stamp: Option<FileStamp>,
    file: MetaFileV2,
}

fn v2_cache() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, CachedV2>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, CachedV2>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn merge_newer_v1(file: &mut MetaFileV2, v1: meta::MetaFile) {
    file.this_machine.role_note = v1.this_mac.role_note;
    if let Some(cap) = v1.this_mac.max_workers {
        file.this_machine.max_workers = Some(cap);
    } else if file
        .this_machine
        .max_workers
        .is_some_and(|n| n <= meta::MAX_WORKERS_MAX)
    {
        file.this_machine.max_workers = None;
    }
    for (alias, m) in v1.machines {
        if file.is_read_only(&alias) {
            continue;
        }
        let entry = file.machines.entry(alias).or_default();
        entry.policy.role_note = m.role_note;
        if let Some(cap) = m.max_workers {
            entry.policy.max_workers = Some(cap);
        } else if entry
            .policy
            .max_workers
            .is_some_and(|n| n <= meta::MAX_WORKERS_MAX)
        {
            entry.policy.max_workers = None;
        }
    }
}

fn v1_strictly_newer(v1: Option<FileStamp>, v2: Option<FileStamp>) -> bool {
    let (Some(a), Some(b)) = (v1, v2) else {
        return false;
    };
    (a.mtime_sec, a.mtime_nsec) > (b.mtime_sec, b.mtime_nsec)
}

/// Load `machine-meta.v2.json` (fail-closed on corrupt/symlink/bad version).
/// Falls back to migrating `machine-meta.v1.json` in memory when v2 does not exist yet.
/// Uses an inode/mtime/size cache so repeated reads under registry locks avoid disk parses.
pub fn load_v2(home: &Path) -> Result<MetaFileV2, String> {
    let p2 = path_v2(home);
    let p1 = meta::path(home);
    let s2 = regular_stamp(&p2).map_err(|e| format!("invalid machine metadata v2 store: {e}"))?;
    let s1 = regular_stamp(&p1).map_err(|e| format!("invalid machine metadata store: {e}"))?;
    if let Ok(cache) = v2_cache().lock()
        && let Some(hit) = cache.get(&p2)
        && hit.v2_stamp == s2
        && hit.v1_stamp == s1
    {
        return Ok(hit.file.clone());
    }
    let file = match store::read_regular(&p2) {
        Ok(bytes) => {
            let mut file: MetaFileV2 = serde_json::from_slice(&bytes)
                .map_err(|e| format!("invalid machine metadata v2 store: {e}"))?;
            validate_v2(&file)?;
            if v1_strictly_newer(s1, s2)
                && let Ok(v1) = meta::load_v1_only(home)
            {
                merge_newer_v1(&mut file, v1);
            }
            file
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let v1 = meta::load_v1_only(home)?;
            MetaFileV2::from_v1(v1)
        }
        Err(e) => return Err(format!("invalid machine metadata v2 store: {e}")),
    };
    if let Ok(mut cache) = v2_cache().lock() {
        if cache.len() >= 16 && !cache.contains_key(&p2) {
            cache.clear();
        }
        cache.insert(
            p2,
            CachedV2 {
                v2_stamp: s2,
                v1_stamp: s1,
                file: file.clone(),
            },
        );
    }
    Ok(file)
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

/// Save `machine-meta.v2.json` and refresh the `machine-meta.v1.json` downgrade shadow.
/// Writes the v1 shadow first so `v2_mtime >= v1_mtime` in normal operation and old-core v1 edits
/// after a downgrade have strictly newer mtime.
pub fn save_v2(home: &Path, file: &MetaFileV2) -> Result<(), String> {
    validate_v2(file)?;
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    let shadow = file.to_v1_shadow();
    meta::save(home, &shadow)?;
    let p2 = path_v2(home);
    store::write_capped(&p2, &bytes, STORE_V2_MAX_BYTES)?;
    if let Ok(mut cache) = v2_cache().lock() {
        cache.remove(&p2);
    }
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
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "meta::de_patch"
    )]
    pub display_name: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "meta::de_patch"
    )]
    pub role_note: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "meta::de_patch"
    )]
    pub max_workers: Option<Option<u32>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "meta::de_patch"
    )]
    pub heavy_jobs: Option<Option<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing: Option<Pacing>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "meta::de_patch"
    )]
    pub disk_low_gb: Option<Option<u32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels_add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels_remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet_runs_on: Option<FleetRunsOn>,
}

fn sanitize_summary_text(s: &str) -> String {
    s.chars()
        .filter(|&c| !c.is_control() && !meta::is_hidden_unicode(c))
        .map(|c| match c {
            '"' => '\'',
            c if c.is_whitespace() => ' ',
            other => other,
        })
        .collect()
}

impl PolicyPatch {
    pub fn is_empty(&self) -> bool {
        self.display_name.is_none()
            && self.role_note.is_none()
            && self.max_workers.is_none()
            && self.heavy_jobs.is_none()
            && self.placement.is_none()
            && self.pacing.is_none()
            && self.disk_low_gb.is_none()
            && self.labels_add.is_empty()
            && self.labels_remove.is_empty()
            && self.fleet_runs_on.is_none()
    }

    /// Validate and normalize every field so stored proposal patches contain only clean values.
    pub fn normalized(&self) -> Result<Self, String> {
        if self.labels_remove.len() > LABELS_REMOVE_MAX {
            return Err(format!(
                "at most {LABELS_REMOVE_MAX} labels may be removed at once"
            ));
        }
        if self.labels_add.len() > LABELS_MAX {
            return Err(format!("at most {LABELS_MAX} labels per machine"));
        }
        let display_name = match &self.display_name {
            Some(Some(raw)) => Some(validate_display_name(raw)?),
            Some(None) => Some(None),
            None => None,
        };
        let role_note = match &self.role_note {
            Some(Some(raw)) => Some(meta::validate_role_note(raw)?),
            Some(None) => Some(None),
            None => None,
        };
        let max_workers = match self.max_workers {
            Some(Some(n)) => Some(Some(meta::validate_max_workers(n)?)),
            other => other,
        };
        let heavy_jobs = match self.heavy_jobs {
            Some(Some(n)) => Some(Some(validate_heavy_jobs(n)?)),
            other => other,
        };
        let disk_low_gb = match self.disk_low_gb {
            Some(Some(n)) => Some(Some(validate_disk_low_gb(n)?)),
            other => other,
        };
        let mut add_set = BTreeSet::new();
        for l in &self.labels_add {
            add_set.insert(validate_label(l)?);
        }
        let mut rem_set = BTreeSet::new();
        for l in &self.labels_remove {
            rem_set.insert(validate_label(l)?);
        }
        Ok(Self {
            display_name,
            role_note,
            max_workers,
            heavy_jobs,
            placement: self.placement,
            pacing: self.pacing,
            disk_low_gb,
            labels_add: add_set.into_iter().collect(),
            labels_remove: rem_set.into_iter().collect(),
            fleet_runs_on: self.fleet_runs_on,
        })
    }

    pub fn summarize(&self) -> Result<String, String> {
        let mut parts = Vec::new();
        // Print fleet-level changes first so labels or notes can never push them out of view.
        if let Some(f) = self.fleet_runs_on {
            parts.push(format!("fleet.runs_on={f:?}").to_lowercase());
        }
        if let Some(name) = &self.display_name {
            parts.push(match name {
                Some(s) => format!("display_name=\"{}\"", sanitize_summary_text(s)),
                None => "display_name=clear".into(),
            });
        }
        if let Some(note) = &self.role_note {
            parts.push(match note {
                Some(s) => format!("role_note=\"{}\"", sanitize_summary_text(s)),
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
        let joined = parts.join(", ");
        if joined.chars().count() > SUMMARY_LEN_MAX {
            return Err(format!(
                "policy proposal summary exceeds {SUMMARY_LEN_MAX} characters; split into smaller proposals"
            ));
        }
        Ok(joined)
    }
}

pub fn apply_policy_patch(
    policy: &mut MachinePolicy,
    fleet: &mut Fleet,
    patch: &PolicyPatch,
) -> Result<(), String> {
    let clean = patch.normalized()?;
    if let Some(name_opt) = clean.display_name {
        policy.display_name = name_opt;
    }
    if let Some(note_opt) = clean.role_note {
        policy.role_note = note_opt;
    }
    if let Some(cap_opt) = clean.max_workers {
        policy.max_workers = cap_opt;
    }
    if let Some(heavy_opt) = clean.heavy_jobs {
        policy.heavy_jobs = heavy_opt;
    }
    if let Some(placement) = clean.placement {
        policy.placement = placement;
    }
    if let Some(pacing) = clean.pacing {
        policy.pacing = pacing;
    }
    if let Some(gb_opt) = clean.disk_low_gb {
        policy.disk_low_gb = gb_opt;
    }
    for rem in &clean.labels_remove {
        policy.labels.remove(rem);
    }
    for add in clean.labels_add {
        policy.labels.insert(add);
    }
    if policy.labels.len() > LABELS_MAX {
        return Err(format!("at most {LABELS_MAX} labels per machine"));
    }
    if let Some(runs_on) = clean.fleet_runs_on {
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

/// Canonicalize a local path when present on disk, falling back to the path as given.
/// On macOS, folds a leading `/System/Volumes/Data` APFS firmlink prefix so firmlink spellings compare equal.
pub fn canonical_local_path(path: &Path) -> PathBuf {
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(target_os = "macos")]
    if let Ok(rest) = canon.strip_prefix("/System/Volumes/Data") {
        return Path::new("/").join(rest);
    }
    canon
}

/// Validate one folder path: absolute, plain (no `.`, `..`, empty part or trailing `/` except `/`),
/// at most 4096 bytes, no control character.
pub fn check_plain_folder_path(path: &Path) -> Result<(), String> {
    let ok = path.to_str().is_some_and(|s| {
        s.starts_with('/')
            && s.len() <= 4096
            && !s.chars().any(char::is_control)
            && (s == "/"
                || s[1..]
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | "..")))
    });
    if ok {
        Ok(())
    } else {
        Err(format!(
            "invalid project folder path {}: use an absolute path without . or .. or a trailing /",
            path.display()
        ))
    }
}

/// Validate a machine's project folder pairs: absolute, plain (no `.`, `..`, empty part or trailing `/`
/// except root), at most 4096 bytes, no control character; at most 64 pairs.
pub fn check_machine_folders(projects: &BTreeMap<PathBuf, PathBuf>) -> Result<(), String> {
    if projects.len() > MAX_MACHINE_FOLDERS {
        return Err(format!(
            "at most {MAX_MACHINE_FOLDERS} project folders per machine"
        ));
    }
    for (k, v) in projects {
        if check_plain_folder_path(k).is_err() || check_plain_folder_path(v).is_err() {
            return Err(format!(
                "invalid project folder pair {} -> {}: use absolute paths without . or .. or a trailing /",
                k.display(),
                v.display()
            ));
        }
    }
    Ok(())
}

/// Check that a link mutation originates on This Mac. Remote-origin links are read-only here in v1.
/// An own id that could not be read or saved ("unknown") matches no origin.
pub fn check_local_origin(home: &Path, from: Option<&str>) -> Result<(), String> {
    let Some(origin) = from.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let local_id = health::machine_id(home);
    let own = health::valid_peer_id(&local_id) && origin == local_id;
    if origin == "this" || origin == "this-mac" || origin == "local" || own {
        return Ok(());
    }
    Err(format!(
        "remote-origin link is read-only here. Change this link on {origin}."
    ))
}

pub fn validate_transport(raw: Option<String>) -> Result<String, String> {
    match raw.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("ssh") => Ok("ssh".into()),
        Some("tailscale" | "ssh+tailscale") => Ok("ssh+tailscale".into()),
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
    if preview_folders.len() > MAX_MACHINE_FOLDERS {
        return Err(format!(
            "at most {MAX_MACHINE_FOLDERS} project folders per machine"
        ));
    }
    let entry = v2.machines.entry(alias.to_string()).or_default();
    for (home_dir, candidates) in preview_folders {
        check_plain_folder_path(home_dir)?;
        let canon_home = canonical_local_path(home_dir);
        check_plain_folder_path(&canon_home)?;
        if candidates.len() > MAX_MACHINE_FOLDERS {
            return Err(format!(
                "at most {MAX_MACHINE_FOLDERS} candidate folders per project"
            ));
        }
        for c in candidates {
            check_plain_folder_path(c)?;
        }
        let excluded = entry.folders.iter().any(|(k, n)| {
            n.source == FolderSource::Excluded
                && (k == home_dir || k == &canon_home || canonical_local_path(k) == canon_home)
        });
        if excluded {
            continue;
        }
        if entry.folders.len() >= MAX_MACHINE_FOLDERS && !entry.folders.contains_key(&canon_home) {
            return Err(format!(
                "at most {MAX_MACHINE_FOLDERS} project folders per machine"
            ));
        }
        match candidates.len() {
            1 => {
                let remote_dir = candidates[0].clone();
                let mut check_map = projects.clone();
                check_map.insert(canon_home.clone(), remote_dir.clone());
                check_machine_folders(&check_map)?;
                projects.insert(canon_home.clone(), remote_dir.clone());
                entry.folders.insert(
                    canon_home,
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
                    canon_home,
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
                    canon_home,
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
        .filter(|&c| !c.is_control() && !meta::is_hidden_unicode(c))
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
