//! Idle CPU: when `watch_core` reads the core for the menu bar, the Dock badge and the closed-window alert. Each read is
//! a socket request, and the core checks the caller's process tree and every holder for each one (about 0.2% CPU at once
//! a second with five seats). While the window's page is linked, the core pushes it every snapshot that changed, so the
//! page hints here (`core_changed`) and the read follows at once. Without a hint the read comes after `QUIET`, for what
//! no push carries (the keep-awake cup) and for the core's liveness. With no linked page, or after a missed read, it
//! reads every second as before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{Runtime, Webview};

/// The fastest the tray reads, and its pace whenever no page can hint.
pub const EVERY: Duration = Duration::from_secs(1);
/// With the page linked and nothing heard (every snapshot change, keep-awake included, pushes and hints).
pub const QUIET: Duration = Duration::from_secs(10);

static HINT: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// The page's link to the core is up (its last hint said so). A page load or window close clears it until linked.
static LINKED: AtomicBool = AtomicBool::new(false);

fn ring() {
    let (flag, ring) = &HINT;
    *flag.lock().unwrap_or_else(|e| e.into_inner()) = true;
    ring.notify_all();
}

/// The page heard from the core: a snapshot push, or its link going up or down.
#[tauri::command]
pub fn core_changed<R: Runtime>(webview: Webview<R>, linked: bool) -> Result<(), String> {
    crate::cli_install::main_only(&webview)?;
    LINKED.store(linked, Ordering::Relaxed);
    ring();
    Ok(())
}

/// A page (re)loads or the main window is destroyed: drop back to 1 s reads and wake any quiet sleep immediately.
pub fn unlinked() {
    LINKED.store(false, Ordering::Relaxed);
    ring();
}

/// Whether the page can hint: linked, and the core answered the last read.
pub fn quiet(window: bool, answered: bool) -> bool {
    window && answered && LINKED.load(Ordering::Relaxed)
}

/// When the next read is due without a hint.
pub fn due(last: Instant, quiet: bool) -> Instant {
    last + if quiet { QUIET } else { EVERY }
}

/// Waits for the next read: until `due`, or a hint, and never sooner than `EVERY` after `last`.
pub fn wait(last: Instant, quiet: bool) {
    let until = due(last, quiet);
    let (flag, ring) = &HINT;
    let mut hinted = flag.lock().unwrap_or_else(|e| e.into_inner());
    while !*hinted {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        hinted = ring
            .wait_timeout(hinted, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    *hinted = false;
    drop(hinted);
    let left = (last + EVERY).saturating_duration_since(Instant::now());
    if !left.is_zero() {
        std::thread::sleep(left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tests share the process-wide LINKED/HINT statics, so serialize them.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn tray_reads_every_second_unless_a_linked_page_can_hint() {
        let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let t = Instant::now();
        assert_eq!(due(t, false), t + EVERY);
        assert_eq!(due(t, true), t + QUIET);
        LINKED.store(true, Ordering::Relaxed);
        assert!(quiet(true, true));
        assert!(
            !quiet(false, true),
            "no window: the closed-window alert reads every second"
        );
        assert!(
            !quiet(true, false),
            "a missed read: the restart count runs at once a second"
        );
        unlinked();
        assert!(!quiet(true, true), "a page that has not linked cannot hint");
        *HINT.0.lock().unwrap() = false;
    }

    #[test]
    fn a_hint_ends_the_quiet_wait_but_keeps_a_second_between_reads() {
        let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        *HINT.0.lock().unwrap() = false;
        let last = Instant::now();
        ring();
        wait(last, true);
        let took = last.elapsed();
        assert!(took >= EVERY && took < QUIET, "{took:?}");
        assert!(!*HINT.0.lock().unwrap(), "the hint is spent");
    }

    #[test]
    fn unlinked_on_window_destroy_wakes_a_quiet_wait_immediately() {
        let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        *HINT.0.lock().unwrap() = false;
        LINKED.store(true, Ordering::Relaxed);
        let last = Instant::now() - EVERY;
        let t = std::thread::spawn(move || wait(last, true));
        std::thread::sleep(Duration::from_millis(30));
        unlinked();
        let started = Instant::now();
        t.join().unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "unlinked() did not wake quiet wait promptly"
        );
        assert!(!quiet(true, true));
    }
}
