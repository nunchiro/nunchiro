//! The Mac's own line for heavy work (mockup docs/design/lead-structure-m5/index.html, F4): compiles and test suites a
//! seat starts wait for a free slot, so many lanes building at once never jam the Mac. A seat's `Bash` call passes its
//! PreToolUse hook (`nunchiro hook mac`), which asks here and waits ("Waiting for the Mac", first in, first out); its
//! PostToolUse hook (`nunchiro hook mac --done`) frees the slot. Reading, editing and chat never wait.
//!
//! Heavy is a fixed list (cargo, xcodebuild, pnpm, npm or yarn build and test, tsc, playwright) plus what this Mac saw
//! run long before (`OBSERVED`). The slots follow the core's CPU count, and one under memory pressure. The user alone
//! lets a waiting job run now, or keeps a place to one heavy job at a time (`Place.one_heavy`); an agent never jumps
//! the line. A seat that waits here is not stalled (`Sessions::seat_facts`).
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Seen to run at least this long: the same command waits in line from then on.
const LONG_MS: u64 = 90_000;
/// A waiter that stopped asking this long ago is gone (its hook ended).
const GONE_MS: u64 = 30_000;
/// A slot whose release never came (the agent was stopped mid-command) is freed after this long.
const LEASE_MS: u64 = 2 * 60 * 60_000;
/// Commands remembered as heavy, newest last.
const OBSERVED_KEPT: usize = 50;
const OBSERVED: &str = "mac-heavy.json";

/// One `Bash` call of a seat: its session, the subagent that made it ("" the session's own), the agent's own call id,
/// its command's short key.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    session: String,
    agent: String,
    call: String,
    key: String,
    place: PathBuf,
    since: u64,
    seen: u64,
    now_please: bool,
}

#[derive(Debug, Default)]
struct Line {
    running: Vec<Job>,
    waiting: Vec<Job>,
    /// Light calls under way, to see which run long: (session, call) -> (key, start).
    started: BTreeMap<(String, String), (String, u64)>,
}

static LINES: Mutex<BTreeMap<PathBuf, Line>> = Mutex::new(BTreeMap::new());

/// What the hook is told.
#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    Go,
    /// Waits in line at this place (1: next).
    Wait(usize),
}

/// The short key of a command: its first two words after any `cd ... &&` and `VAR=value` prefixes.
pub fn key_of(command: &str) -> String {
    let segment = command
        .split("&&")
        .map(str::trim)
        .find(|s| !s.starts_with("cd ") && !s.is_empty())
        .unwrap_or("");
    segment
        .split_whitespace()
        .filter(|w| !w.contains('=') || w.starts_with('-'))
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `command` is heavy work: a part of it is on the list, or this Mac saw its key run long (`observed`).
pub fn heavy(command: &str, observed: &[String]) -> bool {
    let parts = command
        .split(['&', '|', ';', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty());
    for part in parts {
        let words: Vec<&str> = part
            .split_whitespace()
            .filter(|w| !w.contains('='))
            .collect();
        let program = words
            .first()
            .map(|w| w.rsplit('/').next().unwrap_or(w))
            .unwrap_or("");
        let rest = &words[1.min(words.len())..];
        let has = |set: &[&str]| rest.iter().take(3).any(|w| set.contains(w));
        let listed = match program {
            "cargo" => has(&[
                "build", "test", "check", "clippy", "nextest", "run", "bench", "doc", "b", "t", "c",
            ]),
            "xcodebuild" | "tsc" | "playwright" | "swiftc" => true,
            "pnpm" | "npm" | "yarn" | "bun" => has(&["build", "test", "tsc", "playwright", "e2e"]),
            "npx" | "pnpx" | "bunx" => has(&["tsc", "playwright", "vitest", "jest"]),
            "swift" => has(&["build", "test"]),
            _ => false,
        };
        if listed || observed.iter().any(|k| *k == key_of(part)) {
            return true;
        }
    }
    false
}

/// The slots for heavy work now: one for every five cores (at least one), and one only under memory pressure.
pub fn slots() -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    if pressure() >= 2 {
        1
    } else {
        (cores / 5).max(1)
    }
}

/// macOS's memory pressure level (1 normal, 2 warning, 4 critical); 1 when it cannot be read.
fn pressure() -> i32 {
    let mut level: i32 = 1;
    let mut size = std::mem::size_of::<i32>();
    let name = c"kern.memorystatus_vm_pressure_level";
    // SAFETY: a named integer read into `level`, whose size is passed; nothing is written.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut level as *mut i32).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 { level } else { 1 }
}

/// The commands this Mac saw run long, from `home`.
pub fn observed(home: &Path) -> Vec<String> {
    crate::store::open_regular(&home.join(OBSERVED))
        .and_then(|f| crate::store::read_capped(f, 64 << 10))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn remember(home: &Path, key: &str) {
    let mut all = observed(home);
    if key.is_empty() || all.iter().any(|k| k == key) {
        return;
    }
    all.push(key.to_string());
    let from = all.len().saturating_sub(OBSERVED_KEPT);
    let _ = crate::store::atomic_write(
        &home.join(OBSERVED),
        &serde_json::to_vec(&all[from..]).unwrap_or_default(),
    );
}

/// What a waiting or running job needs to know about the registry.
pub struct Ask<'a> {
    pub home: &'a Path,
    pub session: &'a str,
    /// The payload's `agent_id`: a subagent's calls run beside the session's own.
    pub agent: &'a str,
    pub call: &'a str,
    pub command: &'a str,
    pub place: &'a Path,
    pub slots: usize,
    pub now: u64,
}

/// A seat's `Bash` call asks to run (and asks again while it waits). `live`: whether a session is still running;
/// `one`: whether a place runs one heavy job at a time (`Place.one_heavy`).
pub fn ask(a: &Ask, live: &dyn Fn(&str) -> bool, one: &dyn Fn(&Path) -> bool) -> Turn {
    let observed = observed(a.home);
    let Ok(mut lines) = LINES.lock() else {
        return Turn::Go;
    };
    let line = lines.entry(a.home.to_path_buf()).or_default();
    let mine = |j: &Job| j.session == a.session && j.call == a.call;
    line.running
        .retain(|j| live(&j.session) && a.now.saturating_sub(j.since) < LEASE_MS);
    line.waiting
        .retain(|j| mine(j) || (live(&j.session) && a.now.saturating_sub(j.seen) < GONE_MS));
    line.started
        .retain(|(s, _), (_, at)| live(s) && a.now.saturating_sub(*at) < LEASE_MS);
    if line.running.iter().any(mine) {
        return Turn::Go;
    }
    // A new call of the same agent: its earlier one is over. Claude runs a command that is not read-only alone, so
    // this frees the slot of a call that was denied after its wait (no PostToolUse comes for it).
    line.running
        .retain(|j| !(j.session == a.session && j.agent == a.agent));
    if !heavy(a.command, &observed) {
        line.started.insert(
            (a.session.into(), a.call.into()),
            (key_of(a.command), a.now),
        );
        return Turn::Go;
    }
    match line.waiting.iter_mut().find(|j| mine(j)) {
        Some(j) => j.seen = a.now,
        None => line.waiting.push(Job {
            session: a.session.into(),
            agent: a.agent.into(),
            call: a.call.into(),
            key: key_of(a.command),
            place: a.place.to_path_buf(),
            since: a.now,
            seen: a.now,
            now_please: false,
        }),
    }
    admit(line, a.slots, one, a.now);
    if line.running.iter().any(mine) {
        return Turn::Go;
    }
    Turn::Wait(line.waiting.iter().position(mine).map_or(1, |i| i + 1))
}

/// First in, first out: each waiter in order runs while a slot is free and its place's "One at a time" allows it; one
/// the user said to run now always does.
fn admit(line: &mut Line, slots: usize, one: &dyn Fn(&Path) -> bool, now: u64) {
    let mut i = 0;
    while i < line.waiting.len() {
        let j = &line.waiting[i];
        let place_busy = one(&j.place) && line.running.iter().any(|r| r.place == j.place);
        if j.now_please || (line.running.len() < slots && !place_busy) {
            let mut j = line.waiting.remove(i);
            j.since = now;
            line.running.push(j);
        } else {
            i += 1;
        }
    }
}

/// The call ended (its PostToolUse hook): its slot is free; a light call that ran long is heavy from now on.
pub fn done(home: &Path, session: &str, call: &str, now: u64) {
    let long = {
        let Ok(mut lines) = LINES.lock() else {
            return;
        };
        let line = lines.entry(home.to_path_buf()).or_default();
        line.running
            .retain(|j| !(j.session == session && j.call == call));
        line.started
            .remove(&(session.to_string(), call.to_string()))
            .filter(|(_, at)| now.saturating_sub(*at) >= LONG_MS)
            .map(|(key, _)| key)
    };
    if let Some(key) = long {
        remember(home, &key);
    }
}

/// The user's "Run now": every waiting job of `session` runs at once, whatever the slots. How many there were.
pub fn run_now(home: &Path, session: &str) -> usize {
    let Ok(mut lines) = LINES.lock() else {
        return 0;
    };
    let line = lines.entry(home.to_path_buf()).or_default();
    let mut n = 0;
    for j in line.waiting.iter_mut().filter(|j| j.session == session) {
        j.now_please = true;
        n += 1;
    }
    n
}

/// Where `session` waits in line (1: next) and the command's key, while it does.
pub fn waiting(home: &Path, session: &str) -> Option<(usize, String)> {
    let lines = LINES.lock().ok()?;
    let line = lines.get(home)?;
    line.waiting
        .iter()
        .position(|j| j.session == session)
        .map(|i| (i + 1, line.waiting[i].key.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("gov-{name}-{}", crate::store::new_id().unwrap()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn asking<'a>(
        home: &'a Path,
        session: &'a str,
        command: &'a str,
        place: &'a Path,
        now: u64,
    ) -> Ask<'a> {
        Ask {
            home,
            session,
            agent: "",
            call: "c1",
            command,
            place,
            slots: 1,
            now,
        }
    }
    const LIVE: fn(&str) -> bool = |_| true;
    const AUTO: fn(&Path) -> bool = |_| false;

    #[test]
    fn the_list_and_what_ran_long() {
        let none: Vec<String> = vec![];
        for heavy_one in [
            "cargo test -p nunchiro-core",
            "cd crates && CARGO_TARGET_DIR=/t cargo clippy --all-targets",
            "pnpm build",
            "npx playwright test x.spec.ts",
            "xcodebuild -scheme App",
            "npm run test",
        ] {
            assert!(heavy(heavy_one, &none), "{heavy_one}");
        }
        for light in [
            "ls -la",
            "git status",
            "cat Cargo.toml",
            "rg cargo",
            "cargo --version",
            "pnpm install",
        ] {
            assert!(!heavy(light, &none), "{light}");
        }
        assert_eq!(key_of("cd web && FOO=1 make e2e -j4"), "make e2e");
        assert!(heavy("make e2e", &["make e2e".into()]));
    }

    /// One slot: the second heavy job waits until the first is done; a light command never waits.
    #[test]
    fn a_heavy_job_waits_for_a_free_slot_and_a_light_one_never() {
        let h = home("line");
        let p = PathBuf::from("/p");
        let a = asking(&h, "s1", "cargo test", &p, 1);
        assert_eq!(ask(&a, &LIVE, &AUTO), Turn::Go);
        let b = asking(&h, "s2", "pnpm build", &p, 2);
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Wait(1));
        assert_eq!(waiting(&h, "s2"), Some((1, "pnpm build".into())));
        assert_eq!(
            ask(&asking(&h, "s3", "git status", &p, 3), &LIVE, &AUTO),
            Turn::Go
        );
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Wait(1), "still full");
        done(&h, "s1", "c1", 4);
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Go, "a slot freed");
        assert_eq!(waiting(&h, "s2"), None);
        std::fs::remove_dir_all(h).unwrap();
    }

    /// The user's Run now lets a waiter run whatever the slots; a session that ended leaves the line and its slot.
    #[test]
    fn run_now_and_gone_sessions() {
        let h = home("now");
        let p = PathBuf::from("/p");
        assert_eq!(
            ask(&asking(&h, "s1", "cargo build", &p, 1), &LIVE, &AUTO),
            Turn::Go
        );
        let b = asking(&h, "s2", "cargo build", &p, 2);
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Wait(1));
        assert_eq!(run_now(&h, "s9"), 0, "nothing waits");
        assert_eq!(run_now(&h, "s2"), 1);
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Go);
        // s1 and s2 end without their release: the next one runs.
        let c = asking(&h, "s3", "cargo build", &p, 3);
        let only_s3 = |s: &str| s == "s3";
        assert_eq!(ask(&c, &only_s3, &AUTO), Turn::Go);
        std::fs::remove_dir_all(h).unwrap();
    }

    /// "One at a time" keeps one heavy job of the place running, even with slots free; another place goes on.
    #[test]
    fn one_at_a_time_holds_a_place_to_one_job() {
        let h = home("one");
        let (p, q) = (PathBuf::from("/p"), PathBuf::from("/q"));
        let one = |place: &Path| place == Path::new("/p");
        let mut a = asking(&h, "s1", "cargo test", &p, 1);
        a.slots = 4;
        assert_eq!(ask(&a, &LIVE, &one), Turn::Go);
        let mut b = asking(&h, "s2", "cargo test", &p, 2);
        b.slots = 4;
        assert_eq!(ask(&b, &LIVE, &one), Turn::Wait(1));
        let mut c = asking(&h, "s3", "cargo test", &q, 3);
        c.slots = 4;
        assert_eq!(ask(&c, &LIVE, &one), Turn::Go);
        std::fs::remove_dir_all(h).unwrap();
    }

    /// A call denied after its wait sends no release: the same agent's next call frees its slot; another agent's
    /// call does not.
    #[test]
    fn the_next_call_of_an_agent_frees_its_last_slot() {
        let h = home("next");
        let p = PathBuf::from("/p");
        assert_eq!(
            ask(&asking(&h, "s1", "cargo test", &p, 1), &LIVE, &AUTO),
            Turn::Go
        );
        let mut other = asking(&h, "s1", "cargo build", &p, 2);
        other.agent = "sub1";
        other.call = "c2";
        assert_eq!(
            ask(&other, &LIVE, &AUTO),
            Turn::Wait(1),
            "a subagent's call runs beside it"
        );
        let mut next = asking(&h, "s1", "ls", &p, 3);
        next.call = "c3";
        assert_eq!(ask(&next, &LIVE, &AUTO), Turn::Go);
        assert_eq!(ask(&other, &LIVE, &AUTO), Turn::Go, "c1 was over");
        std::fs::remove_dir_all(h).unwrap();
    }

    /// A light command seen to run long is heavy from then on.
    #[test]
    fn a_long_run_is_remembered() {
        let h = home("long");
        let p = PathBuf::from("/p");
        assert_eq!(
            ask(&asking(&h, "s1", "make e2e", &p, 1), &LIVE, &AUTO),
            Turn::Go
        );
        done(&h, "s1", "c1", 1 + LONG_MS);
        assert_eq!(observed(&h), ["make e2e"]);
        assert!(heavy("make e2e", &observed(&h)));
        std::fs::remove_dir_all(h).unwrap();
    }
}
