//! How many heavy jobs this machine runs at once: the number of its line (`crate::governor`) and of its health
//! snapshot. The owner's "Heavy jobs at once", else the automatic number, narrowed by the "Adjust when" rules whose
//! condition is active now; one under memory pressure, whatever the owner's number.
use super::{
    health::{self, SystemHealth},
    policy::{self, MachinePolicy},
};
use crate::{governor, probe};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

/// An ask that finds readings older than this starts new ones. They start `pmset`, and a waiting call asks every two
/// seconds. Memory and the settings are read at each ask.
const FRESH: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Readings {
    /// With the time at which they were taken: when the measurement began, since it can take long to end.
    last: Option<(Instant, SystemHealth)>,
    /// A refresh runs.
    refreshing: bool,
}
static READINGS: Mutex<BTreeMap<PathBuf, Readings>> = Mutex::new(BTreeMap::new());

/// Remembers a measurement of this machine that began at `taken`, unless a newer one is there.
pub(super) fn keep(home: &Path, taken: Instant, health: &SystemHealth) {
    if let Ok(mut all) = READINGS.lock() {
        let last = &mut all.entry(home.to_path_buf()).or_default().last;
        if last.as_ref().is_none_or(|(at, _)| *at <= taken) {
            *last = Some((taken, health.clone()));
        }
    }
}

/// This machine's settings; the automatic ones when they cannot be read.
fn settings(home: &Path) -> MachinePolicy {
    policy::load_v2(home)
        .map(|file| file.this_machine)
        .unwrap_or_default()
}

/// Measures this machine beside the ask when its readings are old. One refresh at a time: a disk that never answers
/// holds that one thread, and no call waits for it.
fn refresh(home: &Path, measure: impl FnOnce(&Path) -> SystemHealth + Send + 'static) {
    /// Ends the refresh when dropped: also after a panic, and when no thread could start.
    struct Refresh(PathBuf);
    impl Drop for Refresh {
        fn drop(&mut self) {
            if let Some(readings) = READINGS
                .lock()
                .ok()
                .as_mut()
                .and_then(|r| r.get_mut(&self.0))
            {
                readings.refreshing = false;
            }
        }
    }
    {
        let Ok(mut all) = READINGS.lock() else {
            return;
        };
        let readings = all.entry(home.to_path_buf()).or_default();
        let fresh = (readings.last.as_ref()).is_some_and(|(at, _)| at.elapsed() < FRESH);
        if fresh || readings.refreshing {
            return;
        }
        readings.refreshing = true;
    }
    let this = Refresh(home.to_path_buf());
    let _ = thread::Builder::new()
        .name("heavy-readings".into())
        .spawn(move || keep(&this.0, Instant::now(), &measure(&this.0)));
}

/// The slots of this machine's line now, from the last readings: it waits for none, so it may run under the registry
/// lock. Only a rule with a heavy jobs number that looks at more than memory needs new ones.
pub(crate) fn slots(home: &Path) -> usize {
    let policy = settings(home);
    if (policy.effective_when_rows().iter())
        .any(|row| row.set.heavy_jobs.is_some() && row.r#if != "memory_tight")
    {
        refresh(home, health::measure);
    }
    let memory = probe::memory_pressure();
    let mut health = (READINGS.lock().ok())
        .and_then(|all| Some(all.get(home)?.last.as_ref()?.1.clone()))
        .unwrap_or_default();
    health.memory = memory.into();
    limit(&policy, &health, probe::hardware().0, memory.level).0 as usize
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
