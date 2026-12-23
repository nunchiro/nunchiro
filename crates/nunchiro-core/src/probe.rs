//! Shared OS hardware and memory-pressure probe (L1 platform module).
//! Used by `pressure.rs`, `governor.rs`, and `machines/health.rs` so all surfaces read one
//! consistent measurement with `settled()` semantics and `Unknown` as a legal allowing value.
use std::{ffi::CStr, path::Path, sync::OnceLock, time::Duration};

/// A warning with at least this percent of memory free reads as normal.
pub const WARNING_FREE: i32 = 25;

/// Debug builds only: test hook for faking memory pressure (level integer, "fail", or path).
const FAKE_PRESSURE: &str = "NUNCHIRO_TEST_MEMORY_PRESSURE";

/// Debug builds only: the program run in place of `pmset`, so a test can make the power reading slow.
#[cfg(target_os = "macos")]
const FAKE_PMSET: &str = "NUNCHIRO_TEST_PMSET";

/// Schema bound on reported `capacity.limit` (measured PTY + FD ceiling).
pub const LIMIT_SCHEMA_MAX: u32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryLevel {
    Normal,
    Warn,
    Critical,
    Unknown,
}

impl MemoryLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Warn => "warn",
            Self::Critical => "critical",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_above_normal(self) -> bool {
        matches!(self, Self::Warn | Self::Critical)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryReading {
    pub level: MemoryLevel,
    pub free_pct: Option<u8>,
    /// Raw macOS-equivalent pressure integer (`1` normal, `2` warning, `4` critical, `None` unknown).
    pub raw_level: Option<i32>,
}

/// Apply the settled rule: macOS keeps "warning" sticky after memory is free again, so a warning
/// with at least `WARNING_FREE` percent free reads as normal; critical always stays critical.
pub fn settled(level: i32, free: Option<i32>) -> i32 {
    if level == 2 && free.is_some_and(|f| f >= WARNING_FREE) {
        1
    } else {
        level
    }
}

fn level_from_raw(raw: Option<i32>) -> MemoryLevel {
    match raw {
        Some(1) => MemoryLevel::Normal,
        Some(2) => MemoryLevel::Warn,
        Some(l) if l >= 4 => MemoryLevel::Critical,
        _ => MemoryLevel::Unknown,
    }
}

/// Shared memory pressure reading with `settled()` applied.
/// Missing or unreadable readings return `MemoryLevel::Unknown` (`raw_level: None`), which allows.
pub fn memory_pressure() -> MemoryReading {
    if cfg!(debug_assertions) {
        return debug_memory_pressure();
    }
    read_os_memory()
}

fn debug_memory_pressure() -> MemoryReading {
    let fake = match std::env::var(FAKE_PRESSURE) {
        Ok(v) if v.starts_with('/') => match std::fs::read_to_string(v) {
            Ok(s) => s,
            Err(_) => {
                return MemoryReading {
                    level: MemoryLevel::Unknown,
                    free_pct: None,
                    raw_level: None,
                };
            }
        },
        Ok(v) => v,
        Err(_) => {
            return MemoryReading {
                level: MemoryLevel::Normal,
                free_pct: free_memory_pct().and_then(|f| u8::try_from(f.clamp(0, 100)).ok()),
                raw_level: Some(1),
            };
        }
    };
    let parsed: Option<i32> = fake.trim().parse().ok();
    let level = level_from_raw(parsed);
    MemoryReading {
        level,
        free_pct: None,
        raw_level: if level == MemoryLevel::Unknown {
            None
        } else {
            parsed
        },
    }
}

/// Raw OS memory pressure reading (never uses the debug test hook).
pub fn read_os_memory() -> MemoryReading {
    let raw = raw_memory_level();
    let free = free_memory_pct();
    let settled_raw = raw.map(|l| settled(l, free));
    MemoryReading {
        level: level_from_raw(settled_raw),
        free_pct: free.and_then(|f| u8::try_from(f.clamp(0, 100)).ok()),
        raw_level: settled_raw,
    }
}

#[cfg(target_os = "macos")]
pub fn raw_memory_level() -> Option<i32> {
    sysctl_i32(c"kern.memorystatus_vm_pressure_level")
}

#[cfg(target_os = "macos")]
pub fn free_memory_pct() -> Option<i32> {
    sysctl_i32(c"kern.memorystatus_level")
}

#[cfg(target_os = "linux")]
pub fn raw_memory_level() -> Option<i32> {
    let psi = std::fs::read_to_string("/proc/pressure/memory").ok()?;
    parse_linux_psi(&psi)
}

#[cfg(target_os = "linux")]
pub fn free_memory_pct() -> Option<i32> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_linux_meminfo_free_pct(&meminfo)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn raw_memory_level() -> Option<i32> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn free_memory_pct() -> Option<i32> {
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_psi(text: &str) -> Option<i32> {
    let mut some_avg10: Option<f64> = None;
    let mut full_avg10: Option<f64> = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let kind = parts.next()?;
        for kv in parts {
            if let Some(val) = kv.strip_prefix("avg10=")
                && let Ok(n) = val.parse::<f64>()
            {
                match kind {
                    "some" => some_avg10 = Some(n),
                    "full" => full_avg10 = Some(n),
                    _ => {}
                }
            }
        }
    }
    if full_avg10.is_some_and(|v| v >= 20.0) {
        Some(4)
    } else if some_avg10.is_some_and(|v| v >= 20.0) {
        Some(2)
    } else if some_avg10.is_some() || full_avg10.is_some() {
        Some(1)
    } else {
        None
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_linux_meminfo_free_pct(text: &str) -> Option<i32> {
    let (mut total, mut avail) = (None::<u64>, None::<u64>);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest.split_whitespace().next().and_then(|s| s.parse().ok());
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail = rest.split_whitespace().next().and_then(|s| s.parse().ok());
        }
    }
    let (t, a) = (total?, avail?);
    (t > 0).then(|| ((a.saturating_mul(100)) / t) as i32)
}

#[cfg(target_os = "macos")]
fn sysctl_i32(name: &CStr) -> Option<i32> {
    let mut value: i32 = 0;
    let mut size = std::mem::size_of::<i32>();
    // SAFETY: reading a named integer sysctl into a stack i32 of matching size.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && size == std::mem::size_of::<i32>()).then_some(value)
}

#[cfg(target_os = "macos")]
fn sysctl_u64(name: &CStr) -> Option<u64> {
    let mut value: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: reading a named u64 sysctl into a stack u64 of matching size.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && size == std::mem::size_of::<u64>()).then_some(value)
}

#[cfg(target_os = "macos")]
fn sysctl_string(name: &CStr) -> Option<String> {
    let mut size: usize = 0;
    // SAFETY: first call queries the required buffer size without writing.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || size == 0 || size > 4096 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: buffer is allocated with `size` bytes matching the sysctl length.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(size);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    String::from_utf8(buf).ok()
}

/// CPU cores and installed RAM in GB (rounded, `None` when unreadable).
pub fn hardware() -> (u32, Option<u32>) {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    let ram_gb = ram_bytes().map(|b| ((b + (1u64 << 29)) / (1u64 << 30)) as u32);
    (cores, ram_gb)
}

fn ram_bytes() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        sysctl_u64(c"hw.memsize")
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        let kb: u64 = text
            .lines()
            .find_map(|l| l.strip_prefix("MemTotal:"))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()?;
        Some(kb.saturating_mul(1024))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// The daemon only raises its own soft limit. Admission always probes the actual
/// limit again, including when the kernel declined this best-effort request.
pub(crate) fn raise_nofile() {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: both calls receive a valid stack rlimit for this process.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) == 0 {
            let target = lim.rlim_max.min(4096);
            if target > lim.rlim_cur {
                lim.rlim_cur = target;
                libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
            }
        }
    }
}

/// Measured kernel seat ceiling (reported fact only; never enforces here).
pub fn seat_ceiling() -> (u32, &'static str) {
    const PTY_RESERVE: u32 = 16;
    const FD_RESERVE: u64 = 64;
    const FDS_PER_SEAT: u64 = 16;

    let pty_cap = pty_max().map(|m| m.saturating_sub(PTY_RESERVE).clamp(1, LIMIT_SCHEMA_MAX));
    let fd_cap = nofile_limit().map(|n| {
        let usable = n.saturating_sub(FD_RESERVE) / FDS_PER_SEAT;
        (usable as u32).clamp(1, LIMIT_SCHEMA_MAX)
    });
    match (pty_cap, fd_cap) {
        (Some(p), Some(f)) if p <= f => (p, "pty"),
        (Some(_), Some(f)) => (f, "fd"),
        (Some(p), None) => (p, "pty"),
        (None, Some(f)) => (f, "fd"),
        (None, None) => (64, "unknown"),
    }
}

fn pty_max() -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        sysctl_i32(c"kern.tty.ptmx_max").and_then(|v| u32::try_from(v).ok())
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/kernel/pty/max")
            .ok()?
            .trim()
            .parse()
            .ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

fn nofile_limit() -> Option<u64> {
    let mut lim = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: valid pointer to stack rlimit struct.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) } != 0 {
        return None;
    }
    let val = lim.rlim_cur;
    (val > 0 && val != libc::RLIM_INFINITY).then_some(val)
}

/// 1-minute load average and derived idle cores (`(cores - load1).max(0.0)`).
pub fn cpu_load(cores: u32) -> (Option<f64>, Option<f64>) {
    let mut avg = [0.0f64; 1];
    // SAFETY: valid 1-element array matching nelem=1.
    let rc = unsafe { libc::getloadavg(avg.as_mut_ptr(), 1) };
    if rc < 1 || !avg[0].is_finite() {
        return (None, None);
    }
    let load1 = (avg[0] * 10.0).round() / 10.0;
    let idle = ((cores as f64 - avg[0]).max(0.0) * 10.0).round() / 10.0;
    (Some(load1), Some(idle))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskReading {
    pub free_gb: Option<u64>,
    pub total_gb: Option<u64>,
    pub level: &'static str,
    pub dev: Option<u64>,
}

/// Measure filesystem capacity for `path` via `statvfs` without writing or spawning.
pub fn disk_space(path: &Path, is_state: bool) -> DiskReading {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let Ok(cpath) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return DiskReading {
            free_gb: None,
            total_gb: None,
            level: "unknown",
            dev: None,
        };
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: valid NUL-terminated path and stack statvfs struct.
    if unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) } != 0 {
        return DiskReading {
            free_gb: None,
            total_gb: None,
            level: "unknown",
            dev: None,
        };
    }
    let frsize = if stat.f_frsize > 0 {
        stat.f_frsize as u128
    } else {
        stat.f_bsize as u128
    };
    let free_bytes = (stat.f_bavail as u128).saturating_mul(frsize);
    let total_bytes = (stat.f_blocks as u128).saturating_mul(frsize);
    let gib: u128 = 1024 * 1024 * 1024;
    let free_gb = (free_bytes / gib) as u64;
    let total_gb = (total_bytes / gib) as u64;
    let low_threshold_bytes = (10 * gib).min(total_bytes / 20);
    let level = if is_state && free_bytes < gib {
        "critical"
    } else if total_bytes > 0 && free_bytes < low_threshold_bytes {
        "low"
    } else {
        "ok"
    };
    let dev = std::fs::metadata(path).ok().map(|m| m.dev());
    DiskReading {
        free_gb: Some(free_gb),
        total_gb: Some(total_gb),
        level,
        dev,
    }
}

fn is_hidden_unicode(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{E000}'..='\u{F8FF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{F0000}'..='\u{FFFFD}'
            | '\u{100000}'..='\u{10FFFD}'
    )
}

pub fn sanitize_machine_name(raw: &str, strip_local: bool) -> Option<String> {
    let mut s = raw.trim();
    if strip_local
        && let Some(prefix) = s
            .strip_suffix(".local")
            .or_else(|| s.strip_suffix(".LOCAL"))
    {
        s = prefix.trim();
    }
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control() && !is_hidden_unicode(*c))
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unknown") {
        return None;
    }
    let capped: String = trimmed.chars().take(80).collect();
    let final_str = capped.trim();
    (!final_str.is_empty()).then(|| final_str.to_string())
}

pub fn resolve_local_machine_name(
    computer_name: Option<&str>,
    local_host_name: Option<&str>,
    hostname: Option<&str>,
) -> Option<String> {
    computer_name
        .and_then(|s| sanitize_machine_name(s, false))
        .or_else(|| local_host_name.and_then(|s| sanitize_machine_name(s, true)))
        .or_else(|| hostname.and_then(|s| sanitize_machine_name(s, true)))
}

#[cfg(target_os = "macos")]
fn run_scutil(key: &str) -> Option<String> {
    let mut cmd = crate::process::command("/usr/sbin/scutil");
    cmd.args(["--get", key]);
    let out = crate::process::output(cmd, Duration::from_secs(1)).ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn gethostname_raw() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: valid writable buffer with explicit length.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..len]).ok().map(String::from)
}

/// Real human-readable local machine name (cached per process): macOS `ComputerName`,
/// falling back to `LocalHostName`, then POSIX `gethostname` (without `.local`).
pub fn local_machine_name() -> Option<String> {
    static CACHED: OnceLock<Option<String>> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            let (comp, local_host) = (run_scutil("ComputerName"), run_scutil("LocalHostName"));
            #[cfg(not(target_os = "macos"))]
            let (comp, local_host): (Option<String>, Option<String>) = (None, None);
            let host = gethostname_raw();
            resolve_local_machine_name(comp.as_deref(), local_host.as_deref(), host.as_deref())
        })
        .clone()
}

pub fn host_display_name() -> String {
    local_machine_name().unwrap_or_else(|| "unknown".into())
}

#[cfg(any(target_os = "macos", test))]
fn macos_machine_form(hw_model: Option<&str>, pmset_batt: Option<&str>) -> &'static str {
    if pmset_batt.is_some_and(|out| out.contains("InternalBattery")) {
        return "laptop";
    }
    match hw_model {
        Some(m) if m.starts_with("MacBook") => "laptop",
        Some(m) if m.starts_with("Mac") || m.starts_with("iMac") => "desktop",
        _ => "unknown",
    }
}

#[cfg(target_os = "macos")]
fn run_pmset(args: &[&str]) -> Option<String> {
    let fake = std::env::var_os(FAKE_PMSET).filter(|_| cfg!(debug_assertions));
    let mut cmd = crate::process::command(fake.unwrap_or_else(|| "/usr/bin/pmset".into()));
    cmd.args(args);
    let out = crate::process::output(cmd, Duration::from_secs(2)).ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn machine_form() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        let batt = run_pmset(&["-g", "batt"]);
        macos_machine_form(sysctl_string(c"hw.model").as_deref(), batt.as_deref())
    }
    #[cfg(target_os = "linux")]
    {
        if Path::new("/sys/class/power_supply/BAT0").exists()
            || Path::new("/sys/class/power_supply/BAT1").exists()
        {
            "laptop"
        } else {
            "server"
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        "unknown"
    }
}

pub fn os_version() -> String {
    #[cfg(target_os = "macos")]
    {
        sysctl_string(c"kern.osproductversion").unwrap_or_else(|| "unknown".into())
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown".into())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        "unknown".into()
    }
}

pub fn canonical_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerReading {
    pub source: String,
    pub pct: Option<u8>,
    pub low_power: Option<bool>,
}

/// Detect machine form and battery reading together so `pmset` runs once per snapshot.
pub fn machine_form_and_power() -> (&'static str, Option<PowerReading>) {
    #[cfg(target_os = "macos")]
    {
        let hw_model = sysctl_string(c"hw.model");
        let batt = run_pmset(&["-g", "batt"]);
        let general = if batt
            .as_deref()
            .is_some_and(|out| out.contains("InternalBattery"))
        {
            run_pmset(&["-g"])
        } else {
            None
        };
        macos_form_and_power(hw_model.as_deref(), batt.as_deref(), general.as_deref())
    }
    #[cfg(target_os = "linux")]
    {
        let power = linux_power_reading();
        let form = if power.is_some() { "laptop" } else { "server" };
        (form, power)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        ("unknown", None)
    }
}

/// Battery reading when the machine has a battery (`None` on desktops/servers with no battery).
pub fn power_reading() -> Option<PowerReading> {
    machine_form_and_power().1
}

#[cfg(target_os = "linux")]
fn linux_power_reading() -> Option<PowerReading> {
    let dir = [
        "/sys/class/power_supply/BAT0",
        "/sys/class/power_supply/BAT1",
    ]
    .into_iter()
    .map(Path::new)
    .find(|p| p.exists())?;
    let pct = std::fs::read_to_string(dir.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok());
    let status = std::fs::read_to_string(dir.join("status")).unwrap_or_default();
    let source = if status.trim().eq_ignore_ascii_case("Discharging") {
        "battery"
    } else {
        "ac"
    };
    Some(PowerReading {
        source: source.into(),
        pct,
        low_power: None,
    })
}

#[cfg(any(target_os = "macos", test))]
fn macos_form_and_power(
    hw_model: Option<&str>,
    pmset_batt: Option<&str>,
    pmset_general: Option<&str>,
) -> (&'static str, Option<PowerReading>) {
    let form = macos_machine_form(hw_model, pmset_batt);
    let power = if form == "laptop" {
        pmset_batt
            .and_then(|batt| parse_pmset_batt(batt, pmset_general.and_then(parse_pmset_low_power)))
    } else {
        None
    };
    (form, power)
}

#[cfg(any(target_os = "macos", test))]
fn parse_pmset_low_power(output: &str) -> Option<bool> {
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        if parts.next() == Some("lowpowermode") {
            return match parts.next() {
                Some("1") => Some(true),
                Some("0") => Some(false),
                _ => None,
            };
        }
    }
    None
}

#[cfg(any(target_os = "macos", test))]
fn parse_pmset_batt(output: &str, low_power: Option<bool>) -> Option<PowerReading> {
    let mut lines = output.lines();
    let header = lines.next()?;
    let batt_line = lines.find(|l| l.contains("InternalBattery"))?;
    let source = if header.contains("Battery Power") {
        "battery"
    } else {
        "ac"
    };
    let pct = batt_line
        .split_whitespace()
        .find_map(|w| w.trim_end_matches(';').strip_suffix('%'))
        .and_then(|n| n.parse::<u8>().ok());
    Some(PowerReading {
        source: source.into(),
        pct,
        low_power,
    })
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
