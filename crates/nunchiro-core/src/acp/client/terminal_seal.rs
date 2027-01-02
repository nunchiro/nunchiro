//! Admission seal and bounded drain for ACP client terminals so shutdown exit proof
//! covers every tracked and in-flight terminal child without missing a spawn race.
use super::Terminal;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const SEAL_WAIT: Duration = Duration::from_millis(500);
const PRUNE_THRESHOLD: usize = 64;

#[derive(Default)]
struct State {
    sealed: bool,
    in_flight: usize,
    next_gen: u64,
    sealed_pids: BTreeMap<u32, u64>,
    pruning: bool,
}

struct Slot {
    state: Mutex<State>,
    drained: Condvar,
}

static SEALS: OnceLock<Mutex<BTreeMap<usize, Arc<Slot>>>> = OnceLock::new();

fn table() -> &'static Mutex<BTreeMap<usize, Arc<Slot>>> {
    SEALS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn slot_for(key: usize) -> Arc<Slot> {
    let mut map = table().lock().unwrap_or_else(|p| p.into_inner());
    map.entry(key)
        .or_insert_with(|| {
            Arc::new(Slot {
                state: Mutex::new(State::default()),
                drained: Condvar::new(),
            })
        })
        .clone()
}

fn record_pid(st: &mut State, pid: u32) {
    st.next_gen = st.next_gen.wrapping_add(1);
    st.sealed_pids.insert(pid, st.next_gen);
}

pub(super) fn drop_key(key: usize) {
    table()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
}

pub(super) struct InFlightGuard {
    slot: Arc<Slot>,
    armed: bool,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if self.armed {
            let mut st = self.slot.state.lock().unwrap_or_else(|p| p.into_inner());
            st.in_flight = st.in_flight.saturating_sub(1);
            self.slot.drained.notify_all();
        }
    }
}

struct PruneGuard(Arc<Slot>);

impl Drop for PruneGuard {
    fn drop(&mut self) {
        let mut st = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        st.pruning = false;
    }
}

pub(super) fn admit(
    key: usize,
    list: &Mutex<BTreeMap<String, Arc<Terminal>>>,
    max: usize,
) -> Result<InFlightGuard, String> {
    let slot = slot_for(key);
    {
        let mut st = slot.state.lock().map_err(|_| "terminals unavailable")?;
        if st.sealed {
            return Err("session is not running".into());
        }
        let len = list.lock().map_err(|_| "terminals unavailable")?.len();
        if len + st.in_flight >= max {
            return Err("too many terminals".into());
        }
        st.in_flight += 1;
    }
    Ok(InFlightGuard { slot, armed: true })
}

pub(super) fn abort_child(
    guard: &InFlightGuard,
    pid: Option<u32>,
    killer: &mut dyn portable_pty::ChildKiller,
    err: impl std::fmt::Display,
) -> String {
    if let Some(p) = pid {
        unsafe { libc::kill(-(p as i32), libc::SIGKILL) };
    }
    let _ = killer.kill();
    abort_pid(guard, pid);
    err.to_string()
}

pub(super) fn abort_terminal(guard: &InFlightGuard, terminal: &Terminal, err: String) -> String {
    terminal.kill();
    abort_pid(guard, terminal.pid);
    err
}

fn abort_pid(guard: &InFlightGuard, pid: Option<u32>) {
    // As a released terminal: what it started may outlive it.
    if let Some(pid) = pid
        && let Ok(mut st) = guard.slot.state.lock()
    {
        record_pid(&mut st, pid);
    }
}

/// A terminal is started and `all_pids` may not name it yet. Ask this first: after a no, `all_pids` has them all.
pub(super) fn starting(key: usize) -> bool {
    slot_for(key)
        .state
        .lock()
        .map_or(true, |st| st.in_flight > 0)
}

pub(super) fn register(
    guard: &mut InFlightGuard,
    list: &Mutex<BTreeMap<String, Arc<Terminal>>>,
    id: String,
    terminal: Arc<Terminal>,
) -> Result<(), String> {
    #[cfg(test)]
    if let Some(hook) = BEFORE_REGISTER.take() {
        hook();
    }
    let mut st = guard
        .slot
        .state
        .lock()
        .map_err(|_| "terminals unavailable")?;
    if st.sealed {
        if let Some(pid) = terminal.pid {
            record_pid(&mut st, pid);
        }
        terminal.kill();
        st.in_flight = st.in_flight.saturating_sub(1);
        guard.armed = false;
        guard.slot.drained.notify_all();
        return Err("session is not running".into());
    }
    list.lock()
        .map_err(|_| "terminals unavailable")?
        .insert(id, terminal);
    st.in_flight = st.in_flight.saturating_sub(1);
    guard.armed = false;
    guard.slot.drained.notify_all();
    Ok(())
}

fn group_esrch(pgid: i32) -> bool {
    pgid > 0
        && (unsafe { libc::kill(-pgid, 0) } == -1)
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// Inspects candidate PIDs strictly off-lock: fast `ESRCH` check first, then at most one
/// `/bin/ps` snapshot for any remaining groups (e.g. unreaped Darwin zombies).
fn confirmed_dead_pids(candidates: &[(u32, u64)]) -> Vec<(u32, u64)> {
    let mut dead = Vec::new();
    let mut needs_ps = Vec::new();
    for &(pid, seq) in candidates {
        if let Ok(pgid) = i32::try_from(pid)
            && group_esrch(pgid)
        {
            dead.push((pid, seq));
        } else {
            needs_ps.push((pid, seq));
        }
    }
    if !needs_ps.is_empty()
        && let Some(live) = crate::holder::local::live_groups()
    {
        for (pid, seq) in needs_ps {
            if let Ok(pgid) = i32::try_from(pid)
                && pgid > 0
                && !live.contains(&pgid)
            {
                dead.push((pid, seq));
            }
        }
    }
    dead
}

pub(super) fn release_one(
    key: usize,
    list: &Mutex<BTreeMap<String, Arc<Terminal>>>,
    id: &str,
    pid: Option<u32>,
) -> Result<(), String> {
    #[cfg(test)]
    if let Some(hook) = BEFORE_RELEASE_ONE.take() {
        hook();
    }
    let slot = slot_for(key);
    let candidates: Option<Vec<(u32, u64)>> = {
        let mut st = slot.state.lock().map_err(|_| "terminals unavailable")?;
        if let Some(pid) = pid {
            record_pid(&mut st, pid);
        }
        list.lock().map_err(|_| "terminals unavailable")?.remove(id);
        if !st.sealed && !st.pruning && st.sealed_pids.len() >= PRUNE_THRESHOLD {
            st.pruning = true;
            Some(
                st.sealed_pids
                    .iter()
                    .filter(|&(&p, _)| Some(p) != pid)
                    .map(|(&p, &g)| (p, g))
                    .collect(),
            )
        } else {
            None
        }
    };
    if let Some(candidates) = candidates {
        let _prune_guard = PruneGuard(slot.clone());
        #[cfg(test)]
        if let Some(hook) = DURING_PRUNE_PROBE.take() {
            hook();
        }
        let dead = confirmed_dead_pids(&candidates);
        if !dead.is_empty()
            && let Ok(mut st) = slot.state.lock()
            && !st.sealed
        {
            for (p, seq) in dead {
                if st.sealed_pids.get(&p) == Some(&seq) {
                    st.sealed_pids.remove(&p);
                }
            }
        }
    }
    Ok(())
}

pub(super) fn release_all(key: usize, list: &Mutex<BTreeMap<String, Arc<Terminal>>>) {
    let slot = slot_for(key);
    let mut st = slot.state.lock().unwrap_or_else(|p| p.into_inner());
    st.sealed = true;
    let drained: Vec<Arc<Terminal>> = match list.lock() {
        Ok(mut l) => std::mem::take(&mut *l).into_values().collect(),
        Err(p) => std::mem::take(&mut *p.into_inner()).into_values().collect(),
    };
    for t in &drained {
        if let Some(pid) = t.pid {
            record_pid(&mut st, pid);
        }
        t.kill();
    }
    let deadline = Instant::now() + SEAL_WAIT;
    while st.in_flight > 0 {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (next, res) = slot
            .drained
            .wait_timeout(st, rem)
            .unwrap_or_else(|p| p.into_inner());
        st = next;
        if res.timed_out() {
            break;
        }
    }
}

pub(super) fn all_pids(key: usize, list: &Mutex<BTreeMap<String, Arc<Terminal>>>) -> Vec<u32> {
    let slot = slot_for(key);
    #[cfg(test)]
    if let Some(pid) = INJECT_ON_ALL_PIDS.take()
        && let Ok(mut st) = slot.state.lock()
    {
        record_pid(&mut st, pid);
    }
    let Ok(st) = slot.state.lock() else {
        return vec![0];
    };
    let mut pids: Vec<u32> = list
        .lock()
        .map(|l| l.values().filter_map(|t| t.pid).collect())
        .unwrap_or_else(|_| vec![0]);
    for &pid in st.sealed_pids.keys() {
        if !pids.contains(&pid) {
            pids.push(pid);
        }
    }
    if st.sealed && st.in_flight > 0 {
        pids.push(0);
    }
    pids
}

#[cfg(test)]
thread_local! {
    pub(super) static BEFORE_REGISTER: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
    pub(super) static BEFORE_RELEASE_ONE: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
    pub(super) static DURING_PRUNE_PROBE: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
    pub(crate) static INJECT_ON_ALL_PIDS: std::cell::Cell<Option<u32>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
#[path = "terminal_seal_tests.rs"]
mod tests;
