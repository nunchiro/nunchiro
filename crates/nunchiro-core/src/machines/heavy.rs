//! How many heavy jobs this machine runs at once: the number of its line (`crate::governor`) and of its health
//! snapshot. The owner's "Heavy jobs at once", else the automatic number, narrowed by the "Adjust when" rules whose
//! condition is active now; one under memory pressure, whatever the owner's number.
use super::{
    health::{self, SystemHealth},
    policy::{self, MachinePolicy},
};
use crate::{
    api::{Request, SessionReq},
    governor, probe,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// The readings behind the conditions serve this long. They start `pmset`, and every `Bash` call of a seat asks, a
/// waiting one every two seconds. Memory and the settings are read at each ask.
const FRESH: Duration = Duration::from_secs(15);

static LAST: Mutex<BTreeMap<PathBuf, (Instant, SystemHealth)>> = Mutex::new(BTreeMap::new());

/// Remembers a measurement of this machine for the next asks.
pub(super) fn keep(home: &Path, health: &SystemHealth) {
    if let Ok(mut last) = LAST.lock() {
        last.insert(home.to_path_buf(), (Instant::now(), health.clone()));
    }
}

/// This machine's settings; the automatic ones when they cannot be read.
fn settings(home: &Path) -> MachinePolicy {
    policy::load_v2(home)
        .map(|file| file.this_machine)
        .unwrap_or_default()
}

/// Before a heavy-work ask takes the registry lock: measures this machine if a rule needs it and the last measurement
/// is old. Calls that ask at the same time share one measurement.
pub(crate) fn before_ask(home: &Path, request: &Request) {
    static ONE: Mutex<()> = Mutex::new(());
    if !matches!(request, Request::Session(SessionReq::Hook { event, .. }) if event == "MacWait") {
        return;
    }
    let rows = settings(home).effective_when_rows();
    if rows.iter().all(|row| row.set.heavy_jobs.is_none()) {
        return;
    }
    let _one = ONE.lock();
    let fresh = LAST
        .lock()
        .is_ok_and(|last| last.get(home).is_some_and(|(at, _)| at.elapsed() < FRESH));
    if !fresh {
        keep(home, &health::measure(home));
    }
}

/// The slots of this machine's line now. Starts nothing, so it may run under the registry lock.
pub(crate) fn slots(home: &Path) -> usize {
    let memory = probe::memory_pressure();
    let mut health = LAST
        .lock()
        .ok()
        .and_then(|last| last.get(home).map(|(_, health)| health.clone()))
        .unwrap_or_default();
    health.memory = memory.into();
    limit(&settings(home), &health, probe::hardware().0, memory.level).0 as usize
}

/// The number and what set it: `automatic`, `owner`, `condition` (a rule) or `memory`.
pub(super) fn limit(
    policy: &MachinePolicy,
    health: &SystemHealth,
    cores: u32,
    level: probe::MemoryLevel,
) -> (u32, &'static str) {
    let automatic = governor::slots_for(cores as usize, probe::MemoryLevel::Normal) as u32;
    let base = policy.heavy_jobs.unwrap_or(automatic);
    let active = policy::active_conditions(health, policy.disk_low_gb);
    let narrowed = policy::effective_heavy_slots(policy, &active, automatic);
    if level.is_above_normal() && narrowed > 1 {
        (1, "memory")
    } else if narrowed < base {
        (narrowed, "condition")
    } else if policy.heavy_jobs.is_some() {
        (narrowed, "owner")
    } else {
        (narrowed, "automatic")
    }
}

#[cfg(test)]
#[path = "heavy_tests.rs"]
mod tests;
