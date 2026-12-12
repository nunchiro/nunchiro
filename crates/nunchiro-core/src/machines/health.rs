//! Read-only `Request::Health` snapshot (`v: 1`), answered by each machine's own core.
//! Never leaks any filesystem path outside the snapshot fields; missing readings report `unknown`.
use crate::{probe, store};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const SCHEMA_VERSION: u32 = 1;
const MACHINE_ID_FILE: &str = "machine-id";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Snapshot {
    pub v: u32,
    pub at_ms: u64,
    pub machine: MachineIdentity,
    pub hw: Hardware,
    pub capacity: Capacity,
    pub heavy: Heavy,
    pub health: SystemHealth,
    pub provides: Vec<String>,
    pub accepts: Accepts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MachineIdentity {
    pub id: String,
    pub name: String,
    pub form: String,
    pub os: String,
    pub os_version: String,
    pub arch: String,
    pub nunchiro: String,
    pub protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Hardware {
    pub cores: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Capacity {
    pub limit: u32,
    pub limit_reason: String,
    #[serde(default)]
    pub owner_max: Option<u32>,
    pub suggested: u32,
    pub active: u32,
    pub starting: u32,
    pub held: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Heavy {
    pub slots: u32,
    pub source: String,
    pub running: u32,
    pub waiting: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SystemHealth {
    pub memory: MemoryHealth,
    pub cpu: CpuHealth,
    pub disk: Vec<DiskHealth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<PowerHealth>,
    #[serde(default)]
    pub signals: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MemoryHealth {
    pub level: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_pct: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct CpuHealth {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load1: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_cores: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct DiskHealth {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_gb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_gb: Option<u64>,
    pub level: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PowerHealth {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_power: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Accepts {
    pub new_workers: bool,
    pub reasons: Vec<String>,
}

/// Stable per-core machine identity persisted in `<home>/machine-id` (survives alias renames).
pub fn machine_id(home: &Path) -> String {
    let path = home.join(MACHINE_ID_FILE);
    if let Ok(bytes) = store::read_regular(&path)
        && let Ok(text) = std::str::from_utf8(&bytes)
    {
        let trimmed = text.trim();
        if !trimmed.is_empty() && store::valid_id(trimmed) {
            return trimmed.to_string();
        }
    }
    let id = store::new_id().unwrap_or_else(|_| "unknown".into());
    let _ = store::atomic_write(&path, id.as_bytes());
    id
}

/// Facts extracted under `Mutex<Sessions>` so hardware/disk probing runs off-lock.
pub(crate) struct LocalFacts {
    pub active: u32,
    pub starting: u32,
    pub worktrees_dir: Option<PathBuf>,
}

/// Read optional `worktrees_dir` from `settings.json` off-lock (never fails health on missing/invalid file).
fn saved_worktrees_dir(home: &Path) -> Option<PathBuf> {
    let bytes = store::read_regular(&home.join("settings.json")).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    val.get("worktrees_dir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Collect a complete `v: 1` `Health` snapshot off the registry lock.
pub(crate) fn collect_counts(home: &Path, active: u32, starting: u32) -> Snapshot {
    collect(
        home,
        LocalFacts {
            active,
            starting,
            worktrees_dir: saved_worktrees_dir(home),
        },
    )
}

fn suggested_capacity(ram_gb: Option<u32>, limit: u32) -> u32 {
    ram_gb.map_or(4, |gb| gb.max(4)).min(limit)
}

/// Collect a complete `v: 1` `Health` snapshot off the registry lock.
pub(crate) fn collect(home: &Path, facts: LocalFacts) -> Snapshot {
    let v2 = super::policy::load_v2_or_default(home);
    let owner_max = v2.this_machine.max_workers;
    let (cores, ram_gb) = probe::hardware();
    let (limit, limit_reason) = probe::seat_ceiling();
    let suggested = suggested_capacity(ram_gb, limit);
    let held = crate::pressure::shown().len() as u32;

    let mem = probe::memory_pressure();
    let (load1, idle_cores) = probe::cpu_load(cores);
    let state_disk = probe::disk_space(home, true);
    let mut disk = vec![DiskHealth {
        role: "state".into(),
        free_gb: state_disk.free_gb,
        total_gb: state_disk.total_gb,
        level: state_disk.level.into(),
    }];
    if let Some(wt_dir) = facts.worktrees_dir.filter(|p| p.exists()) {
        let wt_disk = probe::disk_space(&wt_dir, false);
        if wt_disk.dev.is_some() && wt_disk.dev != state_disk.dev {
            disk.push(DiskHealth {
                role: "worktrees".into(),
                free_gb: wt_disk.free_gb,
                total_gb: wt_disk.total_gb,
                level: wt_disk.level.into(),
            });
        }
    }
    let (machine_form, power) = probe::machine_form_and_power();
    let power = power.map(|p| PowerHealth {
        source: p.source,
        pct: p.pct,
        low_power: p.low_power,
    });
    let (heavy_running, heavy_waiting) = crate::governor::counts(home);
    let heavy_slots = crate::governor::slots_for(cores as usize, mem.level) as u32;

    let mut reasons = Vec::new();
    if mem.level == probe::MemoryLevel::Critical {
        reasons.push("memory_critical".into());
    }
    if state_disk.level == "critical" {
        reasons.push("disk_critical".into());
    }
    if let Some(cap) = owner_max
        && facts.active.saturating_add(facts.starting) >= cap
    {
        reasons.push("full".into());
    }

    let mut provides = detect_provides();
    for label in &v2.this_machine.labels {
        let tag = format!("label:{label}");
        if !provides.contains(&tag) {
            provides.push(tag);
        }
    }

    Snapshot {
        v: SCHEMA_VERSION,
        at_ms: crate::queue::now_ms(),
        machine: MachineIdentity {
            id: machine_id(home),
            name: probe::host_display_name(),
            form: machine_form.into(),
            os: std::env::consts::OS.into(),
            os_version: probe::os_version(),
            arch: probe::canonical_arch().into(),
            nunchiro: env!("CARGO_PKG_VERSION").into(),
            protocol: crate::machines::PROTOCOL,
        },
        hw: Hardware { cores, ram_gb },
        capacity: Capacity {
            limit,
            limit_reason: limit_reason.into(),
            owner_max,
            suggested,
            active: facts.active,
            starting: facts.starting,
            held,
        },
        heavy: Heavy {
            slots: heavy_slots,
            source: "automatic".into(),
            running: heavy_running,
            waiting: heavy_waiting,
        },
        health: SystemHealth {
            memory: MemoryHealth {
                level: mem.level.as_str().into(),
                free_pct: mem.free_pct,
            },
            cpu: CpuHealth { load1, idle_cores },
            disk,
            power,
            signals: BTreeMap::new(),
        },
        provides,
        accepts: Accepts {
            new_workers: reasons.is_empty(),
            reasons,
        },
    }
}

/// Detect symbolic capability tags on PATH without spawning subprocesses or leaking paths.
fn detect_provides() -> Vec<String> {
    let mut tags = vec![
        format!("os:{}", std::env::consts::OS),
        format!("arch:{}", probe::canonical_arch()),
    ];
    let path_env = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path_env).collect();
    let on_path = |bin: &str| {
        dirs.iter().any(|d| {
            let candidate = d.join(bin);
            std::fs::metadata(&candidate).is_ok_and(|m| m.is_file())
        })
    };
    if on_path("claude") {
        tags.push("runtime:claude".into());
    }
    if on_path("codex") {
        tags.push("runtime:codex".into());
    }
    if on_path("git") {
        tags.push("git".into());
    }
    if on_path("gh") {
        tags.push("gh".into());
    }
    tags
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
