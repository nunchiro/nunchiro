//! Read-only `Request::Health` snapshot (`v: 1`), answered by each machine's own core.
//! Never leaks any filesystem path outside the snapshot fields; missing readings report `unknown`.
use crate::{probe, store};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

pub const SCHEMA_VERSION: u32 = 1;
const MACHINE_ID_FILE: &str = "machine-id";
const MACHINE_ID_LOCK_FILE: &str = ".machine-id.lock";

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
    /// What each harness on this machine can run on. A core from before this field sends none: its machine is then
    /// ranked as unverified, never taken as signed in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<PoolAd>,
}

/// The most models one `PoolAd` names.
pub const POOL_MODELS_MAX: usize = 64;

/// One harness on a machine, as its own core sees it: installed, and whether its default account is signed in and
/// on a plan. No account name, email or path: the fingerprint is the non-secret hash the status command gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PoolAd {
    /// `claude`, `codex` or `acp:<name>`.
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub signed_in: crate::accounts::SignedIn,
    #[serde(default)]
    pub billing: nunchiro_vocab::Billing,
    /// At most `POOL_MODELS_MAX` model names; empty when the core holds no list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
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

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MemoryHealth {
    pub level: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_pct: Option<u8>,
}

impl From<probe::MemoryReading> for MemoryHealth {
    fn from(read: probe::MemoryReading) -> Self {
        Self {
            level: read.level.as_str().into(),
            free_pct: read.free_pct,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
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

pub fn valid_peer_id(id: &str) -> bool {
    store::valid_id(id) && id != "unknown"
}

/// Stable per-core machine identity persisted in `<home>/machine-id` (survives alias renames). Made once: every caller,
/// in this process or another, gets the id on disk. "unknown" when it cannot be read or saved: `valid_peer_id` refuses
/// that value, so no peer learns an id that is not on disk.
pub fn machine_id(home: &Path) -> String {
    let path = home.join(MACHINE_ID_FILE);
    let id = match saved_id(&path) {
        Ok(None) => create_id(home, &path),
        Ok(Some(id)) => Ok(id),
        Err(e) => Err(e),
    };
    id.unwrap_or_else(|_| "unknown".into())
}

/// The id in the file; `None` when there is no file or it holds no valid id, so one may be made. A file that is there
/// but cannot be read is an error: it may hold this machine's identity.
fn saved_id(path: &Path) -> Result<Option<String>, String> {
    let bytes = match store::read_regular(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        read => read.map_err(|e| e.to_string())?,
    };
    let id = std::str::from_utf8(&bytes).map(str::trim).ok();
    Ok(id.filter(|id| valid_peer_id(id)).map(str::to_owned))
}

/// Makes the id unless another caller did since the first look, and returns what the disk then holds.
fn create_id(home: &Path, path: &Path) -> Result<String, String> {
    let _lock = lock_id(home).map_err(|e| e.to_string())?;
    if let Some(id) = saved_id(path)? {
        return Ok(id);
    }
    let id = store::new_id()?;
    #[cfg(test)]
    tests::pause_before_write(home);
    store::atomic_write(path, id.as_bytes())?;
    saved_id(path)?.ok_or_else(|| "machine id was not saved".into())
}

struct IdLock(std::fs::File);

impl Drop for IdLock {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an open lock file owned by this guard.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// Waits for the lock that one maker of the id holds. Each call opens the file itself, so it also keeps out the other
/// threads of this process; the kernel frees it when its holder dies. A file that is not this user's own, with one link,
/// is refused before the lock: a hard link to a file that something else keeps locked would block the caller for good.
fn lock_id(home: &Path) -> std::io::Result<IdLock> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .mode(0o600)
        .open(home.join(MACHINE_ID_LOCK_FILE))?;
    let meta = file.metadata()?;
    // SAFETY: geteuid takes no argument and cannot fail.
    let euid = unsafe { libc::geteuid() };
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != euid {
        return Err(std::io::Error::other(
            "machine id lock is not a plain file of this user",
        ));
    }
    // SAFETY: `file` is a valid fd opened only for locking.
    while unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
    Ok(IdLock(file))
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

/// This machine's memory, CPU, disks and power now, for `machines/heavy.rs`. Starts `pmset`: never under the registry
/// lock.
pub(super) fn measure(home: &Path) -> SystemHealth {
    let (cores, _) = probe::hardware();
    let memory = probe::memory_pressure();
    measured(home, saved_worktrees_dir(home), cores, memory).1
}

/// The machine's form (from the same `pmset` run as its power) and its readings. The first disk is the state disk.
fn measured(
    home: &Path,
    worktrees_dir: Option<PathBuf>,
    cores: u32,
    memory: probe::MemoryReading,
) -> (&'static str, SystemHealth) {
    let (load1, idle_cores) = probe::cpu_load(cores);
    let state_disk = probe::disk_space(home, true);
    let mut disk = vec![DiskHealth {
        role: "state".into(),
        free_gb: state_disk.free_gb,
        total_gb: state_disk.total_gb,
        level: state_disk.level.into(),
    }];
    if let Some(wt_dir) = worktrees_dir.filter(|p| p.exists()) {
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
    let (form, power) = probe::machine_form_and_power();
    let health = SystemHealth {
        memory: memory.into(),
        cpu: CpuHealth { load1, idle_cores },
        disk,
        power: power.map(|p| PowerHealth {
            source: p.source,
            pct: p.pct,
            low_power: p.low_power,
        }),
        signals: BTreeMap::new(),
    };
    (form, health)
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
    let taken = std::time::Instant::now();
    let (machine_form, health) = measured(home, facts.worktrees_dir, cores, mem);
    super::heavy::keep(home, taken, &health);
    let (heavy_running, heavy_waiting) = crate::governor::counts(home);
    let (heavy_slots, heavy_source) =
        super::heavy::limit(&v2.this_machine, &health, cores, mem.level);

    let mut reasons = Vec::new();
    if mem.level == probe::MemoryLevel::Critical {
        reasons.push("memory_critical".into());
    }
    if health.disk[0].level == "critical" {
        reasons.push("disk_critical".into());
    }
    if let Some(cap) = owner_max
        && facts.active.saturating_add(facts.starting) >= cap
    {
        reasons.push("full".into());
    }

    let mut provides = detect_provides(home);
    let pools = pool_ads(home, &provides);
    add_labels(&mut provides, &v2.this_machine.labels);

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
            source: heavy_source.into(),
            running: heavy_running,
            waiting: heavy_waiting,
        },
        health,
        provides,
        accepts: Accepts {
            new_workers: reasons.is_empty(),
            reasons,
        },
        pools,
    }
}

/// The capability tags of this machine, found the way a launch finds a program: the first executable file of that
/// name in an absolute entry of the core's `PATH`, which holds the login shell's `PATH` once `serve` has adopted it
/// (`login_path`). So a tag never names a program a seat could not start. Spawns nothing, leaks no path.
fn detect_provides(home: &Path) -> Vec<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    // An ACP agent runs only from its `agents.toml` entry, so only a listed agent gets a tag.
    let acp: Vec<(String, String)> = crate::acp::config::load(home)
        .unwrap_or_default()
        .into_iter()
        .map(|e| (e.name, e.command))
        .collect();
    provides_from(&path, &acp)
}

/// `detect_provides` over a given `PATH` and the ACP agents (name, command) the owner listed.
fn provides_from(path: &std::ffi::OsStr, acp: &[(String, String)]) -> Vec<String> {
    let mut tags = vec![
        format!("os:{}", std::env::consts::OS),
        format!("arch:{}", probe::canonical_arch()),
    ];
    let on_path = |bin: &str| crate::firstrun::in_paths(path, bin).is_some();
    for (bin, tag) in [
        ("claude", "runtime:claude"),
        ("codex", "runtime:codex"),
        ("git", "git"),
        ("gh", "gh"),
    ] {
        if on_path(bin) {
            tags.push(tag.into());
        }
    }
    for (name, command) in acp {
        let found = if command.contains('/') {
            crate::acp::found(command).is_some()
        } else {
            on_path(command)
        };
        let tag = format!("runtime:acp:{name}");
        if found && crate::approval::valid_name(name) && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

fn add_labels(provides: &mut Vec<String>, labels: &std::collections::BTreeSet<String>) {
    for label in labels {
        let tag = format!("label:{label}");
        if !provides.contains(&tag) {
            provides.push(tag);
        }
    }
}

/// One ad for each harness this machine can run (`runtime:*` in `provides`). Claude and Codex: the account new
/// sessions use, from what the core already knows (its last status check, the owner's settings, the agent's own
/// config); nothing is started here. An ACP agent's sign-in is its own: unknown.
fn pool_ads(home: &Path, provides: &[String]) -> Vec<PoolAd> {
    use crate::accounts::{Agent, OWN, SignedIn, billing};
    // None: `settings.json` is there and could not be read or parsed. The owner's "this costs money" list is in
    // it, so no pool is a plan.
    let stored = match store::read_settings(&home.join("settings.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(BTreeMap::new()),
        Err(_) => None,
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
            .ok()
            .and_then(|v| match v.as_object()?.get("features") {
                None | Some(serde_json::Value::Null) => Some(BTreeMap::new()),
                Some(features) => serde_json::from_value(features.clone()).ok(),
            }),
    };
    let readable = stored.is_some();
    let features: BTreeMap<String, serde_json::Value> = stored.unwrap_or_default();
    let mut ads = Vec::new();
    for tag in provides {
        let Some(harness) = tag.strip_prefix("runtime:") else {
            continue;
        };
        let agent = match harness {
            "claude" => Some(Agent::Claude),
            "codex" => Some(Agent::Codex),
            _ => None,
        };
        let (fingerprint, signed_in, billing) = match agent {
            Some(agent) => {
                let pool = billing::default_pool(&features, agent);
                let id = pool.as_str().split_once(':').map_or(OWN, |(_, id)| id);
                // An added account whose folder is missing or unsafe has no config to read: "Your own" folder
                // says nothing about it, so its billing stays unproved.
                let config = if id == OWN {
                    crate::accounts::config_home(agent_kind(agent), None)
                } else {
                    crate::accounts::real_folder(home, agent, id, false).ok()
                };
                let signed_in = match (id == OWN, crate::accounts::fingerprint(agent, id)) {
                    (true, _) => {
                        crate::accounts::last_own_state(agent).unwrap_or(SignedIn::Unknown)
                    }
                    // A fingerprint is kept only while the account's status check says signed in.
                    (false, Some(_)) => SignedIn::Yes,
                    (false, None) => SignedIn::Unknown,
                };
                (
                    crate::accounts::fingerprint(agent, id),
                    signed_in,
                    if readable {
                        billing::of(&features, agent, id, config.as_deref(), None)
                    } else {
                        nunchiro_vocab::Billing::Unknown
                    },
                )
            }
            None => (None, SignedIn::Unknown, nunchiro_vocab::Billing::Unknown),
        };
        ads.push(PoolAd {
            harness: harness.to_string(),
            fingerprint,
            signed_in,
            billing,
            models: vec![],
            runtime_version: None,
            layout: None,
        });
    }
    ads
}

fn agent_kind(agent: crate::accounts::Agent) -> crate::api::AgentKind {
    match agent {
        crate::accounts::Agent::Claude => crate::api::AgentKind::Claude,
        crate::accounts::Agent::Codex => crate::api::AgentKind::Codex,
    }
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
