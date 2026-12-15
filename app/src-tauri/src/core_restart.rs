//! Core restart backoff and user-triggered background service restart from the menu bar tray.
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

/// The wait before the next restart of a core that keeps failing: doubles from 500 ms up to 10 s (t3code
/// `DesktopBackendManager`).
pub(crate) fn restart_delay(failures: u32) -> Duration {
    Duration::from_millis(500)
        .saturating_mul(2u32.saturating_pow(failures))
        .min(Duration::from_secs(10))
}

/// How long a core must keep answering before its earlier deaths stop counting.
pub(crate) const CORE_HEALTHY: Duration = Duration::from_secs(30);

/// When the next automatic restart may run. Every attempt backs off, also one whose core came up and then died at once.
pub(crate) struct Restarts {
    failures: u32,
    next: Instant,
    healthy_since: Option<Instant>,
}

impl Restarts {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            failures: 0,
            next: now,
            healthy_since: None,
        }
    }

    pub(crate) fn due(&self, now: Instant) -> bool {
        now >= self.next
    }

    pub(crate) fn attempted(&mut self, now: Instant) {
        self.next = now + restart_delay(self.failures);
        self.failures = self.failures.saturating_add(1);
    }

    pub(crate) fn answered(&mut self, now: Instant) {
        let since = *self.healthy_since.get_or_insert(now);
        if now.duration_since(since) >= CORE_HEALTHY {
            self.failures = 0;
        }
    }

    pub(crate) fn missed(&mut self) {
        self.healthy_since = None;
    }
}

fn log_restart_error(line: &str) {
    crate::rc_update::log_line(line);
    eprintln!("nunchiro: {line}");
}

/// Restarts the background service off the main thread without stopping running agents, then hands the open main
/// window a fresh boot so it reconnects to the new core automatically.
pub(crate) fn restart_core(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        let home = crate::home();
        let own = crate::own_cli();
        let _ = restart_core_at(&home, own.as_deref(), log_restart_error, || {
            if let Some(page) = app.get_webview("main") {
                crate::hand_boot(page);
            }
        });
    });
}

/// Serialized `nunchiro serve restart` with explicit inputs so tests can verify command wiring, refusal handling,
/// lock ordering, and post-restart handoff without spawning a live window.
pub(crate) fn restart_core_at(
    home: &Result<PathBuf, String>,
    own: Option<&Path>,
    mut log: impl FnMut(&str),
    after_restart: impl FnOnce(),
) -> Result<(), String> {
    let refused = crate::refusal(home, own);
    if crate::FOREIGN_RUN.load(Ordering::Relaxed) || refused.is_some() {
        let why = refused
            .as_deref()
            .unwrap_or("this run attached to a core it did not start");
        let msg = format!("not restarting the core: {why}");
        log(&crate::redact(&msg, crate::core_generation().as_deref()));
        return Err(msg);
    }
    let result = restart_core_cli(home.as_deref().ok(), &mut log);
    after_restart();
    result
}

/// Runs `nunchiro serve restart` while holding `core_start_turn()` so it serializes cleanly with `ensure_core()`.
fn restart_core_cli(home: Option<&Path>, mut log: impl FnMut(&str)) -> Result<(), String> {
    let _turn = crate::core_start_turn();
    let output = crate::core_command(home, |key| std::env::var_os(key))
        .args(["serve", "restart"])
        .output();
    let result = match output {
        Ok(out) if out.status.success() => {
            crate::CORE_KEPT.store(false, Ordering::Relaxed);
            Ok(())
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = stderr.trim();
            if detail.is_empty() {
                Err(format!("nunchiro serve restart failed ({})", out.status))
            } else {
                Err(format!("nunchiro serve restart failed: {detail}"))
            }
        }
        Err(e) => Err(format!("cannot run the nunchiro CLI: {e}")),
    };
    if let Err(ref msg) = result {
        log(&crate::redact(msg, crate::core_generation().as_deref()));
    }
    result
}
