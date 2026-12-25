//! v1a-66: a short core home for tests that start `serve`. macOS `sun_path` holds 103 bytes, and a home under the
//! worktree's `.scratch/` pushes `core.sock` past that once the worktree name is long enough.
#[path = "cli.rs"]
pub mod cli;
#[path = "git_env.rs"]
pub mod git_env;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

/// Shell line a fake agent runs BEFORE it prints anything: the PTY takes bytes unchanged (no CR->LF, no echo, no line
/// buffering) from the first moment. `stty raw` later would also drop OPOST and change how the screen renders, so the
/// fakes keep it where it was and only set the input side early.
#[allow(dead_code)]
pub const FAKE_INPUT_RAW: &str = "stty -icrnl -echo -icanon";

/// Codex's config in `codex_home` lists `folder` as trusted, as a folder the owner works in is (Codex writes this
/// entry itself when its folder question is answered): a fixture Codex seat there takes its first message at once.
/// Without the entry the core holds a seat's first message until its start is over (the quiet time, 20 s).
#[allow(dead_code)]
pub fn codex_lists(codex_home: &Path, folder: &Path) {
    use std::io::Write;
    fs::create_dir_all(codex_home).unwrap();
    let folder = folder.canonicalize().unwrap();
    let entry = format!(
        "[projects.{:?}]\ntrust_level = \"trusted\"\n",
        folder.to_str().unwrap()
    );
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(codex_home.join("config.toml"))
        .unwrap()
        .write_all(entry.as_bytes())
        .unwrap();
}

/// Ticket 1150: a fake `codex` script (sh or python3) for a test, made to answer the core's question too. Before every
/// Codex start the core runs that Codex as `codex app-server ...` and asks which hooks it would run; only a Codex that
/// lists Nunchiro's outward hook, on and trusted, is started. A fake that says nothing is refused like a real one
/// ("Codex did not say whether it runs Nunchiro's outward-action check"), so every fake `codex` a test starts goes
/// through here: its first line after `#!` hands that run to `fixtures/codex-app-server`, which says yes.
#[allow(dead_code)]
pub fn codex_fake(script: &str) -> String {
    let yes = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../nunchiro-core/tests/fixtures/codex-app-server"
    );
    let (first, rest) = script.split_once('\n').expect("a script");
    let asked = match first.contains("python") {
        true => format!(
            "import os, sys\nif sys.argv[1:2] == ['app-server']: os.execv('{yes}', ['{yes}'])\n"
        ),
        false => format!("[ \"$1\" != app-server ] || exec '{yes}'\n"),
    };
    format!("{first}\n{asked}{rest}")
}

/// A fake `claude` or `codex` script (sh) made to answer the agent's own status command (`claude auth status --json`,
/// `codex login status`) as an account signed in on a subscription. The core staffs a seat by itself only on an
/// account whose status command said so; a fake that drops into its prompt there leaves the account unknown.
#[allow(dead_code)]
pub fn signed_in_fake(script: &str) -> String {
    let (first, rest) = script.split_once('\n').expect("a script");
    let status = concat!(
        "case \"$1 $2\" in\n",
        "'auth status') echo '{\"loggedIn\":true,\"authMethod\":\"claude.ai\",\"apiProvider\":\"firstParty\",\"subscriptionType\":\"max\"}'; exit 0;;\n",
        "'login status') echo 'Logged in using ChatGPT' >&2; exit 0;;\n",
        "esac\n",
    );
    format!("{first}\n{status}{rest}")
}

/// Claude's config in `config` lists `folder` as one the owner accepted, as `codex_lists` does for Codex: the core
/// staffs a seat by itself only in a folder its agent already trusts.
#[allow(dead_code)]
pub fn claude_lists(config: &Path, folder: &Path) {
    fs::create_dir_all(config).unwrap();
    let folder = folder.canonicalize().unwrap();
    let entry = format!(
        "{{\"projects\":{{{:?}:{{\"hasTrustDialogAccepted\":true}}}}}}",
        folder.to_str().unwrap()
    );
    fs::write(config.join(".claude.json"), entry).unwrap();
}

/// Both "Your own" accounts as a signed-in owner's Mac has them, for a test that has the core staff a seat by
/// itself. The owner's check of each, as the Accounts page asks it: a test core runs no status command by itself,
/// and the answers are kept in memory only, so call this after every core start (the core's fake agents answer
/// through `signed_in_fake`). And Claude's limits as its status line last told them, with all of both windows left:
/// an account whose limits were never seen takes one running seat only.
#[allow(dead_code)]
pub fn own_plans(home: &Path) {
    use nunchiro_core::accounts::Agent;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let window = |secs: u64| format!("{{\"left_pct\":100,\"resets_at\":{}}}", now + secs);
    let told = format!(
        "{{\"own\":{{\"at\":{now},\"session\":{},\"weekly\":{},\"session_at\":{now},\"weekly_at\":{now}}}}}",
        window(5 * 3600),
        window(7 * 24 * 3600)
    );
    fs::write(home.join("claude-limits.json"), told).unwrap();
    for agent in [Agent::Claude, Agent::Codex] {
        nunchiro_core::server::call(
            home,
            nunchiro_core::api::Request::AccountCheck { agent, force: true },
        )
        .unwrap();
    }
}

/// A fresh, canonical `ns-<tag>-<pid>-<n>` folder under the system temp dir. Panics when its `core.sock` would not
/// fit, so a long tag fails here instead of as a core that never becomes ready.
pub fn short(tag: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let home = loop {
        let home = std::env::temp_dir().join(format!(
            "ns-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::create_dir(&home) {
            Ok(()) => break home,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("{}: {e}", home.display()),
        }
    };
    let home = home.canonicalize().unwrap();
    let sock = home.join("core.sock");
    assert!(
        sock.as_os_str().len() <= nunchiro_core::server::SOCKET_PATH_MAX,
        "test home too long for core.sock: {}",
        sock.display()
    );
    reap_holders_after_exit(&home);
    home
}

/// A run stopped by a signal (Ctrl-C, a cancelled nextest run) never reaches a harness's Drop, and its core takes the
/// signal as `exit`: the session holders it started outlive it by design (own process group) and their home stays,
/// so they never end. One detached watcher per test process removes the holder sockets of this process's homes once
/// the process is gone; each holder then exits on its own (ticket 416: socket gone for 30 s). The homes stay.
/// The sockets of a home whose path is too long for a socket in it lie in `/tmp/nunchiro-<uid>/`; those go too.
/// A core that still answers then is one the signal never reached: a test's `serve restart` (or any CLI call on a
/// home with no core) starts it detached, in a session of its own, and while it lives its holders stay attached and
/// do not end by that rule. The watcher asks it to stop first, through its own home (`serve stop` ends its sessions
/// and never starts a core). A core its test stopped gets CONT first, by the PID that test left in
/// `<home>/stopped-core.pid`. A home that is still there (a cut run; a passed test removes its home) gets a second
/// pass 20 s later, for the core that a CLI call in flight at the cut starts after the first one.
fn reap_holders_after_exit(home: &Path) {
    static LIST: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let list = LIST.get_or_init(|| {
        let pid = std::process::id().to_string();
        // The start time too: a list an earlier process of this PID left (its watcher was killed) never takes the name.
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let list = std::env::temp_dir().join(format!("ns-reap-{pid}-{started}"));
        // create_new: never follows or truncates a file planted at the name (Codex w21 r1 MUST); none, no watcher.
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&list)
            .ok()?;
        // Where `cli::path` looks, without its assert: a test that starts no core needs no CLI, and none, no stop.
        let cli = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.parent()?.join("nunchiro")))
            .unwrap_or_default();
        reaper(&pid, &list, &cli).spawn().ok()?;
        Some(list)
    });
    if let Some(list) = list {
        list_home(list, home);
    }
}

/// Adds one home to the watcher's list, in one write: `writeln!` on a File is two (the path, then the newline), and
/// the lines of tests on several threads then ran together, so the watcher saw 2 homes of 6.
pub fn list_home(list: &Path, home: &Path) {
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new().append(true).open(list) {
        let _ = f.write_all(format!("{}\n", home.display()).as_bytes());
    }
}

/// What the watcher runs, as `sh -c WATCH sh <pid> <list> <cli> [<seconds before the second pass>]`.
const WATCH: &str = r#"
while kill -0 "$1" 2>/dev/null; do sleep 1; done
cli=$3
tmp=/tmp/nunchiro-$(id -u)
sha12() { if command -v shasum >/dev/null 2>&1; then shasum -a 256; else sha256sum; fi | cut -c1-12; }
# One pass over the homes on stdin. Prints each home that is still there: those get the second pass.
pass() {
  while IFS= read -r h; do
    [ -L "$h" ] && continue
    # A core its own test stopped (SIGSTOP) cannot answer `serve stop`: that test left the core's PID here. The
    # file goes with the CONT: by the second pass the PID may be another process's.
    p=$(cat "$h/stopped-core.pid" 2>/dev/null)
    case $p in '' | *[!0-9]*) ;; *) kill -CONT "$p" 2>/dev/null; rm -f "$h/stopped-core.pid" ;; esac
    [ -S "$h/core.sock" ] && [ -x "$cli" ] && env -u NUNCHIRO_TOKEN -u NUNCHIRO_SESSION -u NUNCHIRO_MACHINE NUNCHIRO_HOME="$h" "$cli" serve stop </dev/null >/dev/null 2>&1
    [ -L "$h/holders" ] || rm -f "$h"/holders/*.sock
    # A home too long for a socket in it: the holders' other place, named by the home's hash (holder/mod.rs
    # `socket_path`). /tmp is shared: only a real folder of this user's is touched.
    [ -d "$tmp" ] && [ ! -L "$tmp" ] && [ -O "$tmp" ] && rm -f "$tmp/$(printf %s "$h" | sha12)"-*.sock
    [ -d "$h" ] && printf '%s\n' "$h"
  done
}
again=$(pass < "$2")
rm -f "$2"
# A CLI call in flight at the cut (a test's `serve restart`) outlives its test process and starts its core after the
# pass above; it first waits up to 15 s for the old core's answer. shortcut: one more pass 20 s later; a call that
# takes longer is not caught, upgrade to passes until a pass finds no core.
[ -z "$again" ] || { sleep "${4:-20}"; printf '%s\n' "$again" | pass >/dev/null; }
"#;

/// The watcher: waits until process `pid` is gone, then goes through the homes in `list` (one a line) and removes it.
pub fn reaper(pid: &str, list: &Path, cli: &Path) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    // Its own process group: the signal that ends the run's group does not end the watcher. A symlinked home or
    // holders folder is skipped (Codex w21 r2). shortcut: a swap between the check and rm is not caught; the
    // homes live in the user's private TMPDIR, upgrade to fd-relative unlinks if they ever move out of it.
    let mut watcher = std::process::Command::new("/bin/sh");
    watcher
        .args(["-c", WATCH])
        .arg("sh")
        .arg(pid)
        .arg(list)
        .arg(cli)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Not a part of the run for scripts/test.sh to name and stop: on Linux it reads the mark of a /bin/sh too.
        .env_remove("TEST_SH_RUN")
        .process_group(0);
    watcher
}

/// Ticket 1002: the core skips a run more than 2 h late. Tests make their entries at time 0 to mean "missed while no
/// core ran", so each such entry is moved to a second ago: the start then catches it up, as one missed just now.
/// `next_ms` is outside the MAC. A file that does not parse is left as it is (the tests of a broken file).
fn missed_just_now(home: &Path) {
    let path = home.join("schedules.json");
    let Ok(mut file) = fs::read(&path).map(|b| serde_json::from_slice::<serde_json::Value>(&b))
    else {
        return;
    };
    let Ok(file) = file.as_mut() else { return };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut moved = false;
    for e in file["schedules"].as_array_mut().into_iter().flatten() {
        let due = e["paused"] != true
            && e["next_ms"]
                .as_u64()
                .is_some_and(|n| n + 2 * 3_600_000 < now);
        if due {
            e["next_ms"] = (now - 1000).into();
            moved = true;
        }
    }
    if moved {
        fs::write(&path, serde_json::to_vec_pretty(file).unwrap()).unwrap();
    }
}

/// A `nunchiro serve` a test started. Dropping it (pass, fail or panic) stops that one daemon by its own PID
/// and, on a pass, removes the home. Nothing here matches processes by name.
#[allow(dead_code)]
pub struct ServeGuard {
    pub child: Child,
    pub home: PathBuf,
    stopped: bool,
}

#[allow(dead_code)]
impl ServeGuard {
    /// Stops the daemon now. The home is handed on: a later `serve` on it (a restart) owns it, so this guard's Drop
    /// neither stops that core nor removes the folder.
    pub fn stop(&mut self) {
        self.stopped = true;
        let _ = nunchiro_core::server::call(&self.home, nunchiro_core::api::Request::Stop);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ServeGuard {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        self.stop();
        if !thread::panicking() {
            let _ = fs::remove_dir_all(&self.home);
        }
    }
}

/// Starts `nunchiro serve` on `home` with no stdio and a bare PATH, plus `envs`; returns once the core answers.
#[allow(dead_code)]
pub fn spawn_serve(home: &Path, envs: &[(&str, &str)]) -> ServeGuard {
    spawn_serve_to(home, envs, Stdio::null())
}
/// `spawn_serve` with the core's own log (its stderr) kept in `log`, for a test that prints it when a wait fails.
#[allow(dead_code)]
pub fn spawn_serve_logged(home: &Path, envs: &[(&str, &str)], log: &Path) -> ServeGuard {
    spawn_serve_to(home, envs, Stdio::from(fs::File::create(log).unwrap()))
}
fn spawn_serve_to(home: &Path, envs: &[(&str, &str)], stderr: Stdio) -> ServeGuard {
    missed_just_now(home);
    let user = home.join("user");
    fs::create_dir_all(&user).unwrap();
    let bin = cli::path();
    let child = git_env::scrubbed(bin)
        .arg("serve")
        .env("NUNCHIRO_HOME", home)
        .env("PATH", "/usr/bin:/bin")
        // Never the developer's home or agent config folder: they would decide what a test seat may reach.
        .env("HOME", &user)
        .env("CLAUDE_CONFIG_DIR", user.join(".claude"))
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_WINDOW_ORIGINS")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .spawn()
        .unwrap();
    let guard = ServeGuard {
        child,
        home: home.to_path_buf(),
        stopped: false,
    };
    // A panic here drops `guard`, which stops this daemon by its PID.
    wait_until("the core to become ready", Duration::from_secs(5), || {
        match nunchiro_core::server::call(
            home,
            nunchiro_core::api::Request::Session(nunchiro_core::api::SessionReq::Snapshot),
        ) {
            Ok(nunchiro_core::api::Reply::Snapshot { .. }) => Ok(()),
            Ok(_) => Err("a reply other than Snapshot".to_string()),
            Err(e) => Err(e),
        }
    });
    guard
}

/// The tests' one wait: checks `condition` every 20 ms until it returns `Ok`, and once `deadline` has passed panics
/// with what it waited for and the last state the condition reported (its `Err`). A hand-written
/// `Instant::now() + ...` loop in a test is counted by scripts/test-deadlines.py, and that count may only fall.
#[allow(dead_code)]
pub fn wait_until<T, S: std::fmt::Debug>(
    what: &str,
    deadline: Duration,
    mut condition: impl FnMut() -> Result<T, S>,
) -> T {
    let start = Instant::now();
    loop {
        match condition() {
            Ok(value) => return value,
            Err(last) if start.elapsed() >= deadline => {
                panic!("timed out after {deadline:?} waiting for: {what}\nlast observed: {last:?}")
            }
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Ends a session whose agent ended: its wrapper leaves a shell, and `exit` quits it. The wrapper first drops what is
/// typed until one second was quiet, so `exit` goes only every 1.5 s, but the state is looked at on every poll.
#[allow(dead_code)]
pub fn wait_exited(
    what: &str,
    deadline: Duration,
    mut type_exit: impl FnMut(),
    mut exited: impl FnMut() -> bool,
) {
    let mut typed: Option<Instant> = None;
    wait_for(what, deadline, || {
        if exited() {
            return true;
        }
        if typed.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500)) {
            typed = Some(Instant::now());
            type_exit();
        }
        false
    });
}

/// `wait_until` for a yes/no condition; the last observed state is how many checks said no.
#[allow(dead_code)]
pub fn wait_for(what: &str, deadline: Duration, mut done: impl FnMut() -> bool) {
    let mut checks = 0u32;
    wait_until(what, deadline, || {
        checks += 1;
        if done() {
            Ok(())
        } else {
            Err(format!("still false after {checks} checks"))
        }
    })
}
