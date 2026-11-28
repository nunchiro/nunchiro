//! The core's stop and the waits it ends at once (`server` sets it; the sweeps and trigger threads wait on it).
use std::{
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The core's stop: sets `stopping` and wakes every task asleep in `wait_stop`, so a long wait ends at once.
pub(crate) fn stop(stopping: &AtomicBool) {
    let _held = STOP.0.lock().unwrap_or_else(|e| e.into_inner());
    stopping.store(true, Ordering::SeqCst);
    STOP.1.notify_all();
}
/// Sleeps up to `d`, or until `stop` sets `stopping`: a task's wait that the stop ends at once (no short sleep loop).
pub(crate) fn wait_stop(stopping: &AtomicBool, d: Duration) {
    let held = STOP.0.lock().unwrap_or_else(|e| e.into_inner());
    let _ = STOP
        .1
        .wait_timeout_while(held, d, |_| !stopping.load(Ordering::SeqCst));
}
static STOP: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
