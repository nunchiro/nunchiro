//! The Mac's own line for heavy work (mockup docs/design/lead-structure-m5/index.html, F4): compiles and test suites a
//! seat starts wait for a free slot, so many lanes building at once never jam the Mac. A seat's `Bash` call passes its
//! PreToolUse hook (`nunchiro hook mac`), which asks here and waits ("Waiting for the Mac", first in, first out); its
//! PostToolUse hook (`nunchiro hook mac --done`) frees the slot. Reading, editing and chat never wait.
//!
//! Heavy is a fixed list (cargo, xcodebuild, pnpm, npm or yarn build and test, tsc, playwright) plus the exact commands
//! this Mac saw run long in the last two weeks (`OBSERVED`). The slots are this machine's "Heavy jobs at once"
//! (`machines/heavy.rs`): by default from its CPU count, and one under memory pressure. The user alone lets a waiting
//! job run now, or keeps a place to one heavy job at a time (`Place.one_heavy`); an agent never jumps the line. A seat
//! that waits here is not stalled (`Sessions::seat_facts`).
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
/// Commands remembered as heavy, newest last; each for this many days after it last ran long, and at most this long.
const OBSERVED_KEPT: usize = 50;
const OBSERVED_DAYS: u64 = 14;
const OBSERVED_LEN: usize = 500;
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

/// A command as this Mac remembers it: after any `cd ... &&` prefix and `VAR=value` words, with its spaces made single.
/// Only an exact repeat of a long run counts as heavy again.
pub fn key_of(command: &str) -> String {
    let segment = command
        .split("&&")
        .map(str::trim)
        .skip_while(|s| s.starts_with("cd ") || s.is_empty())
        .collect::<Vec<_>>()
        .join(" && ");
    segment
        .split_whitespace()
        .skip_while(|w| w.contains('=') && !w.starts_with('-'))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The command's own words: a heredoc's body (the lines after the first) and the text inside quotes are left out, so
/// `git commit -m "cargo test"` or a script fed on stdin is not read as a build.
fn plain(command: &str) -> String {
    let first = if command.contains("<<") {
        command.lines().next().unwrap_or("")
    } else {
        command
    };
    let mut out = String::new();
    let mut quote = None;
    for c in first.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None => out.push(c),
        }
    }
    out
}

/// Asking a tool about itself is light, whatever the tool.
const ABOUT: [&str; 8] = [
    "--version",
    "--help",
    "-v",
    "-V",
    "-h",
    "help",
    "--list",
    "-list",
];

/// Whether `command` is heavy work: a part of it is on the list, or this Mac saw it run long (`observed`).
pub fn heavy(command: &str, observed: &[String]) -> bool {
    if observed.iter().any(|k| *k == key_of(command)) {
        return true;
    }
    let plain = plain(command);
    let parts = plain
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
        // Only the tool's own first argument (after a `+toolchain`): `cargo test -v` still builds.
        let first = rest.iter().find(|w| !w.starts_with('+'));
        if first.is_some_and(|w| ABOUT.contains(w)) {
            continue;
        }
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
        if listed {
            return true;
        }
    }
    false
}

/// The automatic slots: one for every five cores (at least one). `Unknown` memory allows (same as normal); `Warn` and
/// `Critical` reduce to 1. The owner's number and rules come on top (`machines/heavy.rs`).
pub(crate) fn slots_for(cores: usize, level: crate::probe::MemoryLevel) -> usize {
    if level.is_above_normal() {
        1
    } else {
        (cores / 5).max(1)
    }
}

/// Snapshot counts of currently running and waiting heavy jobs for `home`.
pub(crate) fn counts(home: &Path) -> (u32, u32) {
    let Ok(lines) = LINES.lock() else {
        return (0, 0);
    };
    lines.get(home).map_or((0, 0), |line| {
        (line.running.len() as u32, line.waiting.len() as u32)
    })
}

/// The commands this Mac saw run long in the last `OBSERVED_DAYS`, from `home`.
pub fn observed(home: &Path, now: u64) -> Vec<String> {
    seen_long(home)
        .into_iter()
        .filter(|(_, at)| now.saturating_sub(*at) < OBSERVED_DAYS * 86_400_000)
        .map(|(key, _)| key)
        .collect()
}
/// Each remembered command with the time it last ran long (ms).
fn seen_long(home: &Path) -> Vec<(String, u64)> {
    crate::store::open_regular(&home.join(OBSERVED))
        .and_then(|f| crate::store::read_capped(f, 64 << 10))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn remember(home: &Path, key: &str, now: u64) {
    if key.is_empty() || key.len() > OBSERVED_LEN {
        return;
    }
    let mut all = seen_long(home);
    all.retain(|(k, at)| k != key && now.saturating_sub(*at) < OBSERVED_DAYS * 86_400_000);
    all.push((key.to_string(), now));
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
    /// How many heavy jobs run at once now; asked only for a heavy command.
    pub slots: &'a dyn Fn() -> usize,
    pub now: u64,
}

/// A seat's `Bash` call asks to run (and asks again while it waits). `live`: whether a session is still running;
/// `one`: whether a place runs one heavy job at a time (`Place.one_heavy`).
pub fn ask(a: &Ask, live: &dyn Fn(&str) -> bool, one: &dyn Fn(&Path) -> bool) -> Turn {
    let observed = observed(a.home, a.now);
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
    // this frees the slot of a call that was denied after its wait (no PostToolUse comes for it). A call that waits
    // already is no new one, and what runs beside it counts.
    if !line.waiting.iter().any(mine) {
        line.running
            .retain(|j| !(j.session == a.session && j.agent == a.agent));
    }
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
    let at = line.waiting.iter().position(mine).unwrap_or_default();
    if !may_go(line, at, (a.slots)(), one) {
        return Turn::Wait(at + 1);
    }
    let mut job = line.waiting.remove(at);
    job.since = a.now;
    line.running.push(job);
    Turn::Go
}

/// Whether the waiter at `at` runs now. First in, first out: each waiter before it that could run now has its slot kept,
/// but only the one that asks is let go, so a waiter not told yet is judged again with the number of its own ask. A
/// waiter runs while a slot is free and its place's "One at a time" allows it; one the user said to run now always does.
fn may_go(line: &Line, at: usize, slots: usize, one: &dyn Fn(&Path) -> bool) -> bool {
    let me = &line.waiting[at];
    let mut taken: Vec<&Path> = line.running.iter().map(|r| r.place.as_path()).collect();
    let free = |j: &Job, taken: &[&Path]| {
        let place_busy = one(&j.place) && taken.contains(&j.place.as_path());
        j.now_please || (taken.len() < slots && !place_busy)
    };
    for j in &line.waiting[..at] {
        // The same agent's earlier call is over (`ask`): it keeps no slot from this one.
        let mine = j.session == me.session && j.agent == me.agent;
        if !mine && free(j, &taken) {
            taken.push(&j.place);
        }
    }
    free(me, &taken)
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
        remember(home, &key, now);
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

/// Where `session` waits in line (1: next) and the command's key, while it does: its hook asked within `GONE_MS`.
/// Waiters whose hook stopped asking are not counted ahead of it. The caller checks that the session itself is live.
pub fn waiting(home: &Path, session: &str, now: u64) -> Option<(usize, String)> {
    let lines = LINES.lock().ok()?;
    let fresh: Vec<&Job> = (lines.get(home)?.waiting.iter())
        .filter(|j| now.saturating_sub(j.seen) < GONE_MS)
        .collect();
    let i = fresh.iter().position(|j| j.session == session)?;
    Some((i + 1, fresh[i].key.clone()))
}

#[cfg(test)]
#[path = "governor_tests.rs"]
mod line_tests;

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
            slots: &|| 1,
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
            "cargo build -v",
            "cargo test -- --list",
            "cargo +nightly test help",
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
            "cargo +nightly --version",
            "xcodebuild -list",
            "git commit -m \"run cargo test; pnpm build\"",
            "echo 'cargo test'",
            "cat > notes.md <<'EOF'\ncargo test\npnpm build\nEOF",
        ] {
            assert!(!heavy(light, &none), "{light}");
        }
        assert_eq!(key_of("cd web && FOO=1  make e2e   -j4"), "make e2e -j4");
        let seen = ["make e2e -j4".to_string()];
        assert!(heavy("cd web && make e2e -j4", &seen), "an exact repeat");
        assert!(!heavy("make e2e", &seen), "only an exact repeat");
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
        assert_eq!(waiting(&h, "s2", 2), Some((1, "pnpm build".into())));
        assert_eq!(
            ask(&asking(&h, "s3", "git status", &p, 3), &LIVE, &AUTO),
            Turn::Go
        );
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Wait(1), "still full");
        done(&h, "s1", "c1", 4);
        assert_eq!(ask(&b, &LIVE, &AUTO), Turn::Go, "a slot freed");
        assert_eq!(waiting(&h, "s2", 4), None);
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
        a.slots = &|| 4;
        assert_eq!(ask(&a, &LIVE, &one), Turn::Go);
        let mut b = asking(&h, "s2", "cargo test", &p, 2);
        b.slots = &|| 4;
        assert_eq!(ask(&b, &LIVE, &one), Turn::Wait(1));
        let mut c = asking(&h, "s3", "cargo test", &q, 3);
        c.slots = &|| 4;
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
        assert_eq!(observed(&h, 2 + LONG_MS), ["make e2e"]);
        assert!(heavy("make e2e", &observed(&h, 2 + LONG_MS)));
        let later = 1 + LONG_MS + OBSERVED_DAYS * 86_400_000;
        assert!(
            observed(&h, later).is_empty(),
            "two weeks later it is light again"
        );
        std::fs::remove_dir_all(h).unwrap();
    }

    /// A waiter whose hook stopped asking (Esc, a crash, a stopped seat) no longer reads as waiting, and is not
    /// counted ahead of one that still asks.
    #[test]
    fn a_hook_that_stopped_asking_is_not_waiting() {
        let h = home("gone");
        let p = PathBuf::from("/p");
        assert_eq!(
            ask(&asking(&h, "s1", "cargo test", &p, 1), &LIVE, &AUTO),
            Turn::Go
        );
        assert_eq!(
            ask(&asking(&h, "s2", "cargo test", &p, 2), &LIVE, &AUTO),
            Turn::Wait(1)
        );
        assert_eq!(
            ask(&asking(&h, "s3", "cargo test", &p, 3), &LIVE, &AUTO),
            Turn::Wait(2)
        );
        assert_eq!(waiting(&h, "s2", 2 + GONE_MS), None, "s2 stopped asking");
        assert_eq!(
            waiting(&h, "s3", 2 + GONE_MS),
            Some((1, "cargo test".into()))
        );
        std::fs::remove_dir_all(h).unwrap();
    }
}
