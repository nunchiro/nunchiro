//! How much of the processor is in use, from the time counters of the system, read twice. The load average is another
//! value: it also counts work that only waits.
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// Two readings are at least this far apart, so one short burst does not make a busy machine.
const WINDOW: Duration = Duration::from_secs(10);
/// An older result, or readings further apart, say nothing about now.
const MAX_AGE: Duration = Duration::from_secs(30);

/// Processor time since the start of the machine, over all cores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticks {
    pub busy: u64,
    pub idle: u64,
}

#[derive(Default)]
pub struct Usage {
    last: Option<(Instant, Ticks)>,
    /// The idle share between the last two readings, and when it was found.
    idle: Option<(Instant, f64)>,
}
static USAGE: Mutex<Usage> = Mutex::new(Usage {
    last: None,
    idle: None,
});

impl Usage {
    /// Takes one reading of the counters. A failed one also ends the number before it.
    pub fn take(&mut self, now: Instant, read: Option<Ticks>) {
        let age = |at: Instant| now.saturating_duration_since(at);
        let before = self.last.filter(|(at, _)| age(*at) <= MAX_AGE);
        if read.is_some() && before.is_some_and(|(at, _)| age(at) < WINDOW) {
            return;
        }
        self.idle = (before.zip(read))
            .and_then(|((_, before), after)| idle_share(before, after))
            .map(|share| (now, share));
        self.last = read.map(|read| (now, read));
    }
}

/// None when a counter went backwards or no time passed: unknown is neither busy nor free.
fn idle_share(before: Ticks, after: Ticks) -> Option<f64> {
    let idle = after.idle.checked_sub(before.idle)?;
    let all = after.busy.checked_sub(before.busy)?.checked_add(idle)?;
    (all > 0).then(|| idle as f64 / all as f64)
}

/// The load and the idle cores, each with its own meaning.
fn reading(
    load: Option<f64>,
    usage: &Usage,
    now: Instant,
    cores: u32,
) -> (Option<f64>, Option<f64>) {
    let idle = (usage.idle).filter(|(at, _)| now.saturating_duration_since(*at) <= MAX_AGE);
    (
        load.map(tenth),
        idle.map(|(_, share)| tenth(share * f64::from(cores))),
    )
}
/// 1-minute load average and idle cores, from the last readings of `take_reading`: it waits for none.
pub fn cpu_load(cores: u32) -> (Option<f64>, Option<f64>) {
    let usage = USAGE.lock().unwrap_or_else(|e| e.into_inner());
    reading(load1(), &usage, Instant::now(), cores)
}
/// Called by a pass of the core that already runs (`server/listen.rs`), every few seconds.
pub(crate) fn take_reading() {
    let read = ticks();
    let mut usage = USAGE.lock().unwrap_or_else(|e| e.into_inner());
    usage.take(Instant::now(), read);
}
#[cfg(test)]
pub(crate) fn was_read() -> bool {
    USAGE.lock().unwrap().last.is_some()
}

/// The 1-minute load average.
fn load1() -> Option<f64> {
    let mut avg = [0.0f64; 1];
    // SAFETY: valid 1-element array matching nelem=1.
    let rc = unsafe { libc::getloadavg(avg.as_mut_ptr(), 1) };
    (rc == 1 && avg[0].is_finite()).then_some(avg[0])
}
fn tenth(n: f64) -> f64 {
    (n * 10.0).round() / 10.0
}

#[cfg(target_os = "macos")]
fn ticks() -> Option<Ticks> {
    // Kept: each call of `mach_host_self` takes one more reference to the port.
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    #[allow(deprecated)]
    // SAFETY: takes no argument and returns a port name.
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    // SAFETY: a plain struct of integers.
    let mut info: libc::host_cpu_load_info = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    // SAFETY: `info` holds `count` integers, the size of this flavor.
    let rc = unsafe {
        libc::host_statistics(
            host,
            libc::HOST_CPU_LOAD_INFO,
            (&raw mut info).cast(),
            &mut count,
        )
    };
    if rc != libc::KERN_SUCCESS || count != libc::HOST_CPU_LOAD_INFO_COUNT {
        return None;
    }
    let of = |state: libc::c_int| u64::from(info.cpu_ticks[state as usize]);
    Some(Ticks {
        busy: of(libc::CPU_STATE_USER) + of(libc::CPU_STATE_SYSTEM) + of(libc::CPU_STATE_NICE),
        idle: of(libc::CPU_STATE_IDLE),
    })
}
#[cfg(target_os = "linux")]
fn ticks() -> Option<Ticks> {
    parse_linux_stat(&std::fs::read_to_string("/proc/stat").ok()?)
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn ticks() -> Option<Ticks> {
    None
}

/// The first line: user nice system idle iowait irq softirq steal, then guest time that user already holds. A core
/// that waits for a disk is idle.
#[cfg(any(target_os = "linux", test))]
fn parse_linux_stat(stat: &str) -> Option<Ticks> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    let n: Vec<u64> = (line.split_whitespace().take(8))
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let idle = n.get(3)?.checked_add(*n.get(4)?)?;
    let all = n.iter().try_fold(0u64, |sum, n| sum.checked_add(*n))?;
    Some(Ticks {
        busy: all - idle,
        idle,
    })
}

#[cfg(test)]
#[path = "cpu_tests.rs"]
mod tests;
