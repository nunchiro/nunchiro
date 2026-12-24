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
/// L4 (`p15` Lever 2): how long after a terminal keystroke (`send_text` / `send_keys`) the tagged session bypasses
/// `BATCH` quiet waits when its own replay tail advances.
pub(super) const ECHO_FLUSH: Duration = Duration::from_millis(100);
pub(super) const SNAPSHOT_EVERY: Duration = Duration::from_millis(100);
/// A window loop's timed checks (snapshot, resync, chat, layout) run every `SNAPSHOT_EVERY` while its `FastWindow`
/// lasts after agent output or a holder end, then every `IDLE_EVERY`. Output and remote updates still wake at once.
pub(super) const IDLE_EVERY: Duration = Duration::from_millis(2000);
/// The longest a window goes without building a snapshot while nothing it counts changed (matches `IDLE_EVERY`).
pub(super) const SNAPSHOT_FORCE: Duration = Duration::from_secs(2);
/// Agent output moves the sessions' `last_activity` at almost every check. Alone it is sent this seldom; any other change
/// goes at once and takes the present clocks with it. `SNAPSHOT_FORCE` brings the last one after the output ends.
pub(super) const CLOCKS_ALONE_EVERY: Duration = Duration::from_secs(10);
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
pub(super) fn hide_held_questions(
    sessions: &mut [crate::api::Session],
    asks: &mut Vec<crate::queue::view::AskView>,
) -> Option<Instant> {
    let now_ms = crate::queue::now_ms();
    let now = Instant::now();
    let mut earliest: Option<Duration> = None;
    for session in sessions {
        session.pending.retain(|item| {
            let Some(left) = crate::sessions::question_hold_left(item, now_ms) else {
                return true;
            };
            earliest = Some(earliest.map_or(left, |cur| cur.min(left)));
            // Its projection is held with it.
            asks.retain(|a| a.id != item.id);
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

/// L4 (`p15` Lever 2): per-window echo fast-path state for the last interactively typed watched session.
pub(super) struct EchoWatch {
    pub(super) id: String,
    pub(super) until: Instant,
    pub(super) cursor: u64,
    pub(super) tail: Option<crate::pty::Tail>,
}

impl EchoWatch {
    pub(super) fn active(&self, now: Instant) -> bool {
        now < self.until
    }

    pub(super) fn has_unread(&self) -> bool {
        self.tail
            .as_ref()
            .is_some_and(|tail| tail.end() > self.cursor)
    }
}

/// A stream whose reads share one deadline, so trickling a byte at a time cannot extend the handshake.
pub(super) struct Deadline {
    pub(super) stream: TcpStream,
    pub(super) until: Option<Instant>,
    pub(super) first: Option<Instant>, // v1a-13: FIRST_BYTES deadline until the first byte arrives
    pub(super) wake: Option<crate::pty::Wake>, // set once authenticated: an idle read also ends on PTY output
    pub(super) quiet: Option<Instant>, // v1a-27: set by a wake; until then an idle read ignores the wake
    // L4 (`p15` Lever 2): active echo-tagged session, early echo-only wake marker, and deferred non-echo wake.
    pub(super) echo: Option<EchoWatch>,
    pub(super) echo_only: bool,
    pub(super) pending_wake: bool,
    // S9: the loop's next timed check (snapshot, resync, layout); an idle read with a wake pipe waits until then.
    pub(super) due: Instant,
    #[cfg(test)]
    pub(super) counts: Option<Arc<OutputCounts>>,
}

impl Deadline {
    pub(super) fn take_echo_only(&mut self) -> bool {
        std::mem::take(&mut self.echo_only)
    }

    pub(super) fn active_echo_id(&self, now: Instant) -> Option<&str> {
        self.echo
            .as_ref()
            .filter(|e| e.active(now))
            .map(|e| e.id.as_str())
    }

    /// Waits out `BATCH` quiet window `q`; returns `true` when an active echo-tagged session has unread bytes and
    /// should flush immediately (`echo_only = true`), keeping `quiet` and deferring non-echo wakes in `pending_wake`.
    fn wait_quiet(&mut self, q: Instant, fds: &mut [libc::pollfd; 2]) -> bool {
        if !self.echo.as_ref().is_some_and(|e| e.tail.is_some()) {
            let left = q.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                unsafe { libc::poll(fds.as_mut_ptr(), 1, left.as_micros().div_ceil(1000) as i32) };
            }
            return false;
        }
        if self.echo.as_ref().is_some_and(EchoWatch::has_unread) {
            self.quiet = Some(q);
            self.echo_only = true;
            return true;
        }
        loop {
            let now = Instant::now();
            let left = q.saturating_duration_since(now);
            if left.is_zero() {
                return false;
            }
            if self.echo.as_ref().is_some_and(|e| !e.active(now)) {
                self.echo = None;
                fds[0].revents = 0;
                unsafe { libc::poll(fds.as_mut_ptr(), 1, left.as_micros().div_ceil(1000) as i32) };
                return false;
            }
            fds[0].revents = 0;
            fds[1].revents = 0;
            unsafe { libc::poll(fds.as_mut_ptr(), 2, left.as_micros().div_ceil(1000) as i32) };
            if fds[0].revents != 0 {
                return false;
            }
            if fds[1].revents != 0 {
                if let Some(wake) = &self.wake {
                    wake.drain();
                }
                self.pending_wake = true;
                if self
                    .echo
                    .as_ref()
                    .is_some_and(|e| e.active(Instant::now()) && e.has_unread())
                {
                    self.quiet = Some(q);
                    self.echo_only = true;
                    return true;
                }
                continue;
            }
            return false;
        }
    }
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
        } else if self.wake.is_some() {
            let now = Instant::now();
            if self.echo.as_ref().is_some_and(|e| !e.active(now)) {
                self.echo = None;
            }
            // tungstenite reads only when it has no complete frame buffered: this is the idle wait. Return to the
            // loop when output arrives or the tick passes; sleep only until the socket has bytes otherwise.
            let mut fds = [
                libc::pollfd {
                    fd: self.stream.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: self.wake.as_ref().unwrap().fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // v1a-27: within `BATCH` of a wake, wait on the socket alone first; output that arrives meanwhile
            // stays in the wake pipe and goes out with the next pass, so any flood costs each loop one pass per
            // `BATCH`.
            // L4 (`p15` Lever 2): while an interactive echo tag is active on a watched session, watch the wake pipe
            // during `BATCH` so the echo-tagged session flushes with zero batch delay when its own tail advances,
            // while non-echo wakes stay deferred until `quiet` expires (`pending_wake`).
            if let Some(q) = self.quiet.take()
                && self.wait_quiet(q, &mut fds)
            {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            if fds[0].revents == 0 {
                if self.pending_wake {
                    self.pending_wake = false;
                    self.wake.as_ref().unwrap().drain();
                    self.quiet = Some(Instant::now() + BATCH);
                    return Err(std::io::ErrorKind::WouldBlock.into());
                }
                if self.echo.as_ref().is_some_and(EchoWatch::has_unread) {
                    fds[0].revents = 0;
                    unsafe { libc::poll(fds.as_mut_ptr(), 1, 0) };
                    if fds[0].revents == 0 {
                        self.wake.as_ref().unwrap().drain();
                        self.quiet = Some(Instant::now() + BATCH);
                        return Err(std::io::ErrorKind::WouldBlock.into());
                    }
                }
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
                    self.wake.as_ref().unwrap().drain(); // only now: output that arrived beside a frame must still wake the next idle wait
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

#[cfg(test)]
mod echo_tests {
    use super::*;
    use std::{io::Read, net::TcpListener, sync::Mutex, thread};

    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        (server, client)
    }

    fn make_tail(end: u64) -> (Arc<Mutex<crate::replay::Replay>>, crate::pty::Tail) {
        let mut r = crate::replay::Replay::default();
        r.end = end;
        let arc = Arc::new(Mutex::new(r));
        (arc.clone(), crate::pty::Tail(arc))
    }

    #[test]
    fn echo_watch_bypasses_quiet_batch_only_for_echo_tail_and_preserves_non_echo_wake() {
        let (server, _client) = pair();
        let wake = crate::pty::Wake::subscribe().unwrap();
        wake.drain();
        let (replay, tail) = make_tail(10);
        let now = Instant::now();
        // The watch outlives both phases: a short `until` expired under CPU load and turned phase 2 into a plain
        // quiet wait. Expiry has its own test (expired_echo_watch_is_cleared_and_keeps_standard_batch_quiet).
        let mut dl = Deadline {
            stream: server,
            until: None,
            first: None,
            wake: Some(wake),
            quiet: None,
            echo: Some(EchoWatch {
                id: "s-echo".into(),
                until: now + Duration::from_secs(10),
                cursor: 10,
                tail: Some(tail),
            }),
            echo_only: false,
            pending_wake: false,
            due: now + Duration::from_secs(2),
            counts: None,
        };

        // 1. A non-echo wake (tail unchanged) during quiet must NOT wake early, and must defer via pending_wake.
        let non_echo = thread::spawn(|| {
            thread::sleep(Duration::from_millis(5));
            crate::pty::wake_windows();
        });
        // Set quiet right before the read and compare with it, not with a start time taken before the spawn.
        let q = Instant::now() + Duration::from_millis(40);
        dl.quiet = Some(q);
        let mut buf = [0u8; 8];
        let err = dl.read(&mut buf).unwrap_err();
        non_echo.join().unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
        assert!(Instant::now() >= q, "non-echo wake broke BATCH quiet early");
        assert!(!dl.take_echo_only(), "non-echo wake must not set echo_only");

        // 2. An echo-session tail advance during quiet MUST wake immediately with echo_only=true and keep quiet.
        // A 10 s quiet proves the early return by state: only the echo path hands back this same `q`; a full quiet
        // wait would replace it with a new BATCH deadline. No wall-clock bound, so a late wake thread cannot fail it.
        let q = Instant::now() + Duration::from_secs(10);
        dl.quiet = Some(q);
        dl.pending_wake = false;
        let replay_bg = replay.clone();
        let echo_wake = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            replay_bg.lock().unwrap().end = 11;
            crate::pty::wake_windows();
        });
        let err = dl.read(&mut buf).unwrap_err();
        echo_wake.join().unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
        assert!(dl.take_echo_only(), "echo wake must set echo_only");
        assert_eq!(
            dl.quiet,
            Some(q),
            "echo wake waited for BATCH quiet instead of returning early with quiet kept for non-echo sessions"
        );
        assert!(
            dl.pending_wake,
            "deferred wake flag must stay set so non-echo output still flushes when quiet expires"
        );
    }

    #[test]
    fn expired_echo_watch_is_cleared_and_keeps_standard_batch_quiet() {
        let (server, _client) = pair();
        let wake = crate::pty::Wake::subscribe().unwrap();
        wake.drain();
        let (replay, tail) = make_tail(10);
        let now = Instant::now();
        let mut dl = Deadline {
            stream: server,
            until: None,
            first: None,
            wake: Some(wake),
            quiet: Some(now + Duration::from_millis(35)),
            echo: Some(EchoWatch {
                id: "s-echo".into(),
                until: now - Duration::from_millis(1),
                cursor: 10,
                tail: Some(tail),
            }),
            echo_only: false,
            pending_wake: false,
            due: now + Duration::from_secs(2),
            counts: None,
        };
        let replay_bg = replay.clone();
        let bg = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            replay_bg.lock().unwrap().end = 12;
            crate::pty::wake_windows();
        });
        let started = Instant::now();
        let mut buf = [0u8; 8];
        let err = dl.read(&mut buf).unwrap_err();
        bg.join().unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
        assert!(dl.echo.is_none(), "expired echo watch must clear");
        assert!(!dl.take_echo_only());
        assert!(
            started.elapsed() >= Duration::from_millis(25),
            "expired echo watch must keep standard BATCH quiet: {:?}",
            started.elapsed()
        );
    }
}
