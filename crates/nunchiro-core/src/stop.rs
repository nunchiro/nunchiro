//! The core's stop and the waits it ends at once (`server` sets it; the sweeps and trigger threads wait on it).
use std::{
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The core's stop: sets `stopping` and wakes every task asleep in `wait_stop`, the tick and the window loops, so a
/// long wait ends at once.
pub(crate) fn stop(stopping: &AtomicBool) {
    {
        let _held = STOP.0.lock().unwrap_or_else(|e| e.into_inner());
        stopping.store(true, Ordering::SeqCst);
        STOP.1.notify_all();
    }
    crate::pty::wake_windows();
}
/// Sleeps up to `d`, or until `stop` sets `stopping`: a task's wait that the stop ends at once (no short sleep loop).
pub(crate) fn wait_stop(stopping: &AtomicBool, d: Duration) {
    let held = STOP.0.lock().unwrap_or_else(|e| e.into_inner());
    let _ = STOP
        .1
        .wait_timeout_while(held, d, |_| !stopping.load(Ordering::SeqCst));
}
/// `wait_stop` that also ends once `changed` holds; whoever makes it hold calls `wake` after.
pub(crate) fn wait_stop_or(stopping: &AtomicBool, d: Duration, changed: impl Fn() -> bool) {
    let held = STOP.0.lock().unwrap_or_else(|e| e.into_inner());
    let _ = STOP
        .1
        .wait_timeout_while(held, d, |_| !stopping.load(Ordering::SeqCst) && !changed());
}
/// Makes every `wait_stop_or` look at its condition again.
pub(crate) fn wake() {
    let _held = STOP.0.lock().unwrap_or_else(|e| e.into_inner());
    STOP.1.notify_all();
}
static STOP: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
