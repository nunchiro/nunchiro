//! Window WebSocket deadline stream, cadence helpers, and per-home test counters.
use std::os::fd::AsRawFd;
#[cfg(test)]
use std::{collections::BTreeMap, path::Path, sync::Arc};
use std::{
    net::TcpStream,
    time::{Duration, Instant},
};

/// The read timeout of a window loop without a wake pipe, which must poll for output.
pub(super) const POLL: Duration = Duration::from_millis(8);
/// v1a-27: after a wake the loop ignores further wakes this long, so a flooding session costs each window at most
/// one output pass per interval; output that arrives meanwhile goes out in one frame.
pub(super) const BATCH: Duration = Duration::from_millis(2);
pub(super) const SNAPSHOT_EVERY: Duration = Duration::from_millis(100);
/// A window loop's timed checks (snapshot, resync, chat, layout) run every `SNAPSHOT_EVERY` while its `FastWindow`
/// lasts after agent output or a holder end, then every `IDLE_EVERY`. Output and remote updates still wake at once.
pub(super) const IDLE_EVERY: Duration = Duration::from_millis(2000);
/// The longest a window goes without building a snapshot while nothing it counts changed (matches `IDLE_EVERY`).
pub(super) const SNAPSHOT_FORCE: Duration = Duration::from_secs(2);
pub(super) const LAYOUT_EVERY: Duration = Duration::from_millis(250);

/// `NUNCHIRO_WINDOW_TICK_MS`: a fixed idle wait. A test makes it far longer than any echo it waits for, so a return to
/// fixed-interval polling shows up as a timeout, not as a slow host.
pub(super) fn tick_override() -> Option<Duration> {
    static TICK: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *TICK.get_or_init(|| {
        std::env::var("NUNCHIRO_WINDOW_TICK_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map(|ms: u64| Duration::from_millis(ms.clamp(1, i32::MAX as u64)))
    })
}

pub(super) fn tick() -> Duration {
    tick_override().unwrap_or(POLL)
}

pub(super) fn cadence(active_until: Instant) -> Duration {
    if Instant::now() < active_until {
        SNAPSHOT_EVERY
    } else {
        IDLE_EVERY
    }
}

/// Computes the next idle wake deadline for a window loop, clamped to `question_due` whenever a held question is hidden.
pub(super) fn next_due(
    snapshot_at: Instant,
    synced_at: Instant,
    layout_at: Instant,
    has_window: bool,
    every: Duration,
    question_due: Option<Instant>,
) -> Instant {
    let layout_due = has_window.then(|| layout_at + LAYOUT_EVERY.max(every));
    let due = (snapshot_at.min(synced_at) + every).min(layout_due.unwrap_or(snapshot_at + every));
    question_due.map_or(due, |q| due.min(q))
}

/// Look 11-17 v8 (area B S2-1) & L6-3: hides questions whose choices are still being drawn on screen, returning the
/// earliest instant any hidden question's `QUESTION_HOLD_MS` expires so the window wakes on time.
pub(super) fn hide_held_questions(sessions: &mut [crate::api::Session]) -> Option<Instant> {
    let now_ms = crate::queue::now_ms();
    let now = Instant::now();
    let mut earliest: Option<Duration> = None;
    for session in sessions {
        session.pending.retain(|item| {
            let Some(left) = crate::sessions::question_hold_left(item, now_ms) else {
                return true;
            };
            earliest = Some(earliest.map_or(left, |cur| cur.min(left)));
            false
        });
    }
    earliest.map(|left| now + left)
}

// v1a-27: test counters are per core home; concurrent fixture windows must not share measurements.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct OutputCounts {
    pub(super) locks: std::sync::atomic::AtomicU64,
    pub(crate) passes: std::sync::atomic::AtomicU64,
    pub(crate) builds: std::sync::atomic::AtomicU64, // snapshots built
    pub(crate) tick_ms: std::sync::atomic::AtomicU64, // optional per-home idle poll override
}

#[cfg(test)]
pub(crate) fn output_counts(home: &Path) -> Arc<OutputCounts> {
    use std::{
        path::PathBuf,
        sync::{Mutex, OnceLock},
    };
    static COUNTS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<OutputCounts>>>> = OnceLock::new();
    COUNTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .entry(home.into())
        .or_default()
        .clone()
}

/// A stream whose reads share one deadline, so trickling a byte at a time cannot extend the handshake.
pub(super) struct Deadline {
    pub(super) stream: TcpStream,
    pub(super) until: Option<Instant>,
    pub(super) first: Option<Instant>, // v1a-13: FIRST_BYTES deadline until the first byte arrives
    pub(super) wake: Option<crate::pty::Wake>, // set once authenticated: an idle read also ends on PTY output
    pub(super) quiet: Option<Instant>, // v1a-27: set by a wake; until then an idle read ignores the wake
    // S9: the loop's next timed check (snapshot, resync, layout); an idle read with a wake pipe waits until then.
    pub(super) due: Instant,
    #[cfg(test)]
    pub(super) counts: Option<Arc<OutputCounts>>,
}

impl std::io::Read for Deadline {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(until) = self.until {
            let until = self.first.map_or(until, |first| first.min(until)); // v1a-13
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        } else if let Some(wake) = &self.wake {
            // tungstenite reads only when it has no complete frame buffered: this is the idle wait. Return to the
            // loop when output arrives or the tick passes; sleep only until the socket has bytes otherwise.
            let mut fds = [
                libc::pollfd {
                    fd: self.stream.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wake.fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // v1a-27: within `BATCH` of a wake, wait on the socket alone first; output that arrives meanwhile
            // stays in the wake pipe and goes out with the next pass, so any flood costs each loop one pass per
            // `BATCH`.
            let left = (self.quiet.take()).map_or(Duration::ZERO, |q| {
                q.saturating_duration_since(Instant::now())
            });
            if !left.is_zero() {
                unsafe { libc::poll(fds.as_mut_ptr(), 1, left.as_micros().div_ceil(1000) as i32) };
            }
            if fds[0].revents == 0 {
                // S9: no fixed tick: output, a layout command or a job reply wakes the loop (`pty::wake_windows`).
                #[cfg(test)]
                let test_tick = self
                    .counts
                    .as_ref()
                    .map(|c| c.tick_ms.load(std::sync::atomic::Ordering::Relaxed))
                    .filter(|&ms| ms > 0)
                    .map(Duration::from_millis);
                #[cfg(not(test))]
                let test_tick: Option<Duration> = None;
                let idle = tick_override()
                    .or(test_tick)
                    .unwrap_or_else(|| self.due.saturating_duration_since(Instant::now()));
                unsafe { libc::poll(fds.as_mut_ptr(), 2, idle.as_micros().div_ceil(1000) as i32) };
                if fds[0].revents == 0 {
                    wake.drain(); // only now: output that arrived beside a frame must still wake the next idle wait
                    if fds[1].revents != 0 {
                        self.quiet = Some(Instant::now() + BATCH);
                    }
                    return Err(std::io::ErrorKind::WouldBlock.into());
                }
            }
        }
        let n = self.stream.read(buf)?;
        if n > 0 {
            self.first = None; // v1a-13
        }
        Ok(n)
    }
}

impl std::io::Write for Deadline {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}
