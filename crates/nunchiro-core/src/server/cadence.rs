//! When a core loop runs at its fast cadence: a request holds it for `ACTIVE`; agent output holds it only for
//! `PASSIVE` while the registry has nothing in flight, so seats at rest that redraw a footer do not pin the core.
use super::{ACTIVE, PASSIVE};
use std::time::{Duration, Instant};

/// One loop's fast cadence. `output_until` never moves the end back, so output cannot cut a request's hold short.
pub(crate) struct FastWindow {
    until: Instant,
    seq: u64,
    output_at: Instant,
    in_flight: bool,
}
impl FastWindow {
    /// A new loop starts fast; `seq` is `pty::output_seq` now.
    pub(crate) fn new(now: Instant, seq: u64) -> Self {
        Self {
            until: now + ACTIVE,
            seq,
            output_at: now,
            in_flight: false,
        }
    }
    pub(crate) fn until(&self) -> Instant {
        self.until
    }
    pub(crate) fn hold(&mut self, now: Instant, d: Duration) {
        self.until = self.until.max(now + d);
    }
    /// Takes `pty::output_seq`; whether agent output came since the last call.
    pub(crate) fn output(&mut self, now: Instant, seq: u64) -> bool {
        if seq == self.seq {
            return false;
        }
        (self.seq, self.output_at) = (seq, now);
        self.hold(now, if self.in_flight { ACTIVE } else { PASSIVE });
        true
    }
    /// The registry's answer (`Sessions::in_flight`). It is read after the output that may have started the work, so a
    /// yes also stretches that output's hold to the full `ACTIVE`.
    pub(crate) fn in_flight(&mut self, yes: bool) {
        self.in_flight = yes;
        if yes {
            self.hold(self.output_at, ACTIVE);
        }
    }
}

/// L6-3 & NT-07: pure read-only polls and `Remote` relays do not hold the local `FastWindow` at `ACTIVE`,
/// so remote SSH `relay --stream` (`Request::List` at 5 Hz) and CLI read polls never pin an idle core at `TICK`.
pub(crate) fn holds_active(req: &crate::api::Request) -> bool {
    crate::access::access_row(req).holds_active
}

/// Holds `FastWindow` at `ACTIVE` when `req` is mutating, waking the core loop only on idle-to-active transitions.
/// Returns `true` when it rang `wake_windows()`.
#[cfg(test)]
pub(crate) fn note_request(
    fast: Option<&std::sync::Mutex<FastWindow>>,
    req: &crate::api::Request,
) -> bool {
    if let Some(fast) = fast
        && holds_active(req)
    {
        let now = Instant::now();
        let mut f = fast.lock().unwrap_or_else(|e| e.into_inner());
        let was_idle = f.until() <= now;
        f.hold(now, ACTIVE);
        drop(f);
        if was_idle {
            crate::pty::wake_windows();
            return true;
        }
    }
    false
}

/// NT-07: post-request revision wake. Runs AFTER a request commits under `Sessions`:
/// - holds `FastWindow` at `ACTIVE` when `holds` is true, and
/// - rings `wake_windows()` when state changed (`changed`) or `FastWindow` transitioned from idle to active.
pub(crate) fn note_post_request(
    fast: Option<&std::sync::Mutex<FastWindow>>,
    holds: bool,
    changed: bool,
) -> bool {
    let mut wake = changed;
    if holds && let Some(fast) = fast {
        let now = Instant::now();
        let mut f = fast.lock().unwrap_or_else(|e| e.into_inner());
        let was_idle = f.until() <= now;
        f.hold(now, ACTIVE);
        drop(f);
        wake |= was_idle;
    }
    if wake {
        crate::pty::wake_windows();
    }
    wake
}

/// A test that holds this stops the next tick before its registry lock, as a slow save would.
#[cfg(test)]
pub(crate) fn tick_gate(home: &std::path::Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    use std::{
        collections::BTreeMap,
        path::PathBuf,
        sync::{Arc, Mutex},
    };
    static GATES: Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let mut gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
    gates.entry(home.to_path_buf()).or_default().clone()
}

#[cfg(test)]
pub(crate) fn tick_counts(home: &std::path::Path) -> std::sync::Arc<std::sync::atomic::AtomicU64> {
    use std::{
        collections::BTreeMap,
        path::PathBuf,
        sync::{Arc, Mutex, OnceLock, atomic::AtomicU64},
    };
    static COUNTS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<AtomicU64>>>> = OnceLock::new();
    COUNTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(home.to_path_buf())
        .or_default()
        .clone()
}
