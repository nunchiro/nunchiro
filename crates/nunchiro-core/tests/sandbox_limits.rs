// v1b-21: runner limits, kill reach and the per-run HOME. Limits are read back or proven with tiny overrides; nothing
// here generates load (ruling 05:02).
use nunchiro_core::{
    approval::{self, Level},
    sandbox::{self, Profile},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Home(PathBuf);
impl Home {
    fn new() -> Self {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!(
                "limits-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(&p).unwrap();
        Self(p.canonicalize().unwrap())
    }
    fn proof(&self, script: &str) -> approval::Proof {
        let d = self.0.join("sources/demo");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("widget.toml"),
            "version=1\nkind='integration'\ncommand=['/bin/sh','run.sh']\n",
        )
        .unwrap();
        fs::write(d.join("run.sh"), script).unwrap();
        let v = approval::source_status(&self.0, "demo").unwrap();
        approval::grant_source(&self.0, "demo", Level::Read, &v.hash).unwrap();
        approval::check_source(&self.0, "demo").unwrap()
    }
    fn profile(&self) -> Profile {
        Profile::new(
            self.0.join("core-home"),
            self.0.join("cache/sources/demo"),
            self.0.join("fake-home"),
        )
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// One group SIGKILL can miss a child whose fork is in flight (addendum 07:32: a child outlived its run once; a probe
// outside the sandbox left survivors in 8 of 30 kills). The parent forks across the timeout so the kill lands inside
// the loop; every child records its own pid first, so a survivor is seen even if its parent died before fork returned.
// A child sleeps 30 s, so a survivor stays plainly alive and one holding the output would keep the run for 30 s; the run
// must end within a few seconds. A killed child is dead once it is a zombie (as the run's own kill loop counts it): its
// new parent may reap it late on a loaded machine, where `kill(pid, 0)` still answers for it.
#[test]
fn sandbox_kill_reaches_children_forked_during_the_kill() {
    let h = Home::new();
    let mut p = h.profile();
    // Warm the once-per-process self-check so the clock below measures only the kill.
    sandbox::run(&p, &h.proof("echo warm\n")).unwrap();
    let proof = h.proof(
        "/usr/bin/perl -e 'for (1..100) { my $p = fork(); defined $p or last; if ($p == 0) { open(my $f, \">>\", \"$ENV{NUNCHIRO_CACHE}/pids\"); print $f \"$$\\n\"; close $f; sleep 30; exit 0 } select(undef,undef,undef,0.001) } sleep 30'\n",
    );
    p.timeout = Duration::from_millis(50);
    let pids = p.cache.join("pids");
    for _ in 0..10 {
        let _ = fs::remove_file(&pids);
        let start = Instant::now();
        let began = std::time::SystemTime::now();
        // The timeout, not "could not stop the run": a run the kill could not end is the failure looked for here.
        assert_eq!(
            sandbox::run(&p, &proof).unwrap_err(),
            "sandbox timeout or output cap exceeded"
        );
        let elapsed = start.elapsed();
        let recorded: Vec<i32> = fs::read_to_string(&pids)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.parse().ok())
            .collect();
        // A child the kill reached is gone within moments, even on a loaded machine; a survivor sleeps on for 30 s.
        let until = Instant::now() + Duration::from_secs(5);
        let mut alive: Vec<i32> = recorded.iter().copied().filter(|&p| running(p)).collect();
        while !alive.is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            alive.retain(|&p| running(p));
        }
        // Only a process this run started: a recorded pid the system gave to another process since is left alone.
        for &pid in alive.iter().filter(|&&p| started_since(p, began)) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        assert!(alive.is_empty(), "children outlived the run: {alive:?}");
        assert!(
            elapsed < Duration::from_secs(10), // far under the 30 s a survivor holding the output would take
            "a forked child held the output open for {elapsed:?}"
        );
    }
}

/// Whether `pid` started at or after `since` (to the second, as the kernel records it).
fn started_since(pid: i32, since: std::time::SystemTime) -> bool {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    let since = since
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    got == size && info.pbi_start_tvsec >= since
}

/// Whether `pid` is a process that has not ended: a zombie (ended, not yet reaped) is not.
fn running(pid: i32) -> bool {
    const SZOMB: u32 = 5;
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    got == size && info.pbi_status != SZOMB
}

fn run(p: &Profile, proof: &approval::Proof) -> String {
    String::from_utf8(sandbox::run(p, proof).unwrap()).unwrap()
}

#[test]
fn sandbox_planted_zshenv_in_cache_does_not_run() {
    let h = Home::new();
    let p = h.profile();
    fs::create_dir_all(&p.cache).unwrap();
    fs::write(p.cache.join(".zshenv"), "echo PLANTED\n").unwrap();
    fs::write(p.cache.join(".gitconfig"), "[user]\n\tname = PLANTED\n").unwrap();
    let proof = h.proof("/bin/zsh -c 'echo zsh-ok'\n/bin/ls -A \"$HOME\"\necho end\n");
    assert_eq!(run(&p, &proof), "zsh-ok\nend\n");
}

#[test]
fn sandbox_home_is_empty_and_new_each_run() {
    let h = Home::new();
    let p = h.profile();
    let proof = h.proof(
        "echo \"$HOME\"\necho \"$TMPDIR\"\n/bin/ls -A \"$HOME\"\n/usr/bin/stat -f %Lp \"$HOME\"\necho kept > \"$HOME/x\" || exit 9\n",
    );
    let first = run(&p, &proof);
    let second = run(&p, &proof);
    let lines: Vec<&str> = first.lines().collect();
    assert_eq!(lines.len(), 3, "{first}");
    assert_eq!(lines[0], lines[1], "TMPDIR is the run's HOME");
    assert_eq!(lines[2], "700");
    let runs = p.cache.canonicalize().unwrap().join(".runs");
    assert!(lines[0].starts_with(runs.to_str().unwrap()), "{first}");
    assert!(
        !std::path::Path::new(lines[0]).exists(),
        "HOME kept after the run"
    );
    assert_ne!(first.lines().next(), second.lines().next());
    assert_eq!(second.lines().count(), 3, "second HOME not empty: {second}");
}

#[test]
fn sandbox_cache_path_env_set() {
    let h = Home::new();
    let p = h.profile();
    let proof = h.proof("echo \"$NUNCHIRO_CACHE\"\necho saved > \"$NUNCHIRO_CACHE/note\"\n");
    assert_eq!(
        run(&p, &proof).trim_end(),
        p.cache.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(fs::read_to_string(p.cache.join("note")).unwrap(), "saved\n");
}

#[test]
fn sandbox_file_size_limit_reads_back_and_stops_a_large_write() {
    let h = Home::new();
    let mut p = h.profile();
    let proof = h.proof("ulimit -f\n");
    // Default: 64 MiB in the 1024-byte blocks /bin/sh reports.
    assert_eq!(run(&p, &proof), "65536\n");
    p.cache_limit = 1024 * 1024;
    assert_eq!(run(&p, &proof), "1024\n");
    let proof = h.proof(
        "/bin/dd if=/dev/zero of=\"$NUNCHIRO_CACHE/big\" bs=65536 count=32 2>/dev/null && exit 9\necho stopped\n",
    );
    assert_eq!(run(&p, &proof), "stopped\n");
    assert!(fs::metadata(p.cache.join("big")).unwrap().len() <= 1024 * 1024);
}

#[test]
fn sandbox_cache_over_cap_refuses_and_keeps_the_cache() {
    let h = Home::new();
    let mut p = h.profile();
    p.cache_limit = 1024 * 1024;
    fs::create_dir_all(&p.cache).unwrap();
    fs::write(p.cache.join("old"), vec![7u8; 2 * 1024 * 1024]).unwrap();
    let proof = h.proof("echo should-not-run\n");
    assert_eq!(sandbox::run(&p, &proof).unwrap_err(), "cache over 1 MiB");
    assert_eq!(
        fs::metadata(p.cache.join("old")).unwrap().len(),
        2 * 1024 * 1024
    );
    fs::remove_file(p.cache.join("old")).unwrap();
    assert_eq!(run(&p, &proof), "should-not-run\n");
}

// RLIMIT_NPROC is per user on macOS: the child gets the user's current count plus headroom, so it bounds only the
// widget's forks; this process (and every other process of the user) keeps its own limit.
#[test]
fn sandbox_process_limit_reads_back_and_leaves_the_caller_alone() {
    let h = Home::new();
    let p = h.profile();
    let mut before: libc::rlimit = unsafe { std::mem::zeroed() };
    unsafe { libc::getrlimit(libc::RLIMIT_NPROC, &mut before) };
    let limit: u64 = run(&p, &h.proof("ulimit -u\n")).trim().parse().unwrap();
    let mut after: libc::rlimit = unsafe { std::mem::zeroed() };
    unsafe { libc::getrlimit(libc::RLIMIT_NPROC, &mut after) };
    assert_eq!(
        (before.rlim_cur, before.rlim_max),
        (after.rlim_cur, after.rlim_max)
    );
    let users = std::process::Command::new("/bin/ps")
        .args(["-U", &unsafe { libc::getuid() }.to_string(), "-o", "pid="])
        .output()
        .unwrap()
        .stdout
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .count() as u64;
    assert!(
        limit < before.rlim_cur,
        "{limit} not below {}",
        before.rlim_cur
    );
    assert!(
        limit >= users && limit <= users + 64 + 64,
        "{limit} vs {users} user processes"
    );
}

#[test]
fn sandbox_symlink_planted_in_cache_cannot_write_outside() {
    let h = Home::new();
    let p = h.profile();
    let outside = h.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&p.cache).unwrap();
    std::os::unix::fs::symlink(&outside, p.cache.join("link")).unwrap();
    let proof = h.proof(
        "if echo bad > \"$NUNCHIRO_CACHE/link/x\" 2>/dev/null; then exit 42; fi\necho DENIED\n",
    );
    assert_eq!(run(&p, &proof), "DENIED\n");
    assert!(!outside.join("x").exists());
}

#[test]
fn sandbox_runs_never_share_a_run_dir_and_leave_none_behind() {
    let h = Home::new();
    let mut p = h.profile();
    let proof = h.proof("/bin/pwd -P\n");
    let (a, b) = (run(&p, &proof), run(&p, &proof));
    assert_ne!(a, b);
    let runs = p.cache.join(".runs");
    // A run dir left by a killed core is swept by the next run of the subject.
    fs::create_dir_all(runs.join("stale/home")).unwrap();
    let slow = h.proof("/bin/sleep 3\n");
    p.timeout = Duration::from_millis(100);
    assert!(sandbox::run(&p, &slow).is_err());
    p.timeout = Duration::from_secs(5);
    run(&p, &proof);
    assert_eq!(fs::read_dir(&runs).unwrap().count(), 0);
}

#[test]
fn sandbox_hangul_cache_path_and_output() {
    let h = Home::new();
    let mut p = h.profile();
    p.cache = h.0.join("sources/demo/캐시");
    let proof = h.proof(
        "echo \"한글 출력\" > \"$NUNCHIRO_CACHE/메모\"\n/bin/cat \"$NUNCHIRO_CACHE/메모\"\n",
    );
    assert_eq!(run(&p, &proof), "한글 출력\n");
    assert!(p.cache.join("메모").exists());
}

// v1b-21 r2: a core that died mid-run left a record in its home (never in the widget-writable cache). The next open
// kills that group only while its leader is the same process, and removes the run dirs the dead core left.
#[test]
fn sandbox_sweep_kills_recorded_runs_and_removes_stale_run_dirs() {
    use std::os::unix::process::CommandExt;
    let h = Home::new();
    let spawn = || {
        std::process::Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap()
    };
    let (mut ours, mut other) = (spawn(), spawn());
    let records = h.0.join(".sandbox-runs");
    fs::create_dir_all(&records).unwrap();
    let (s, u) = sandbox::group_start(ours.id() as i32).unwrap();
    fs::write(records.join(ours.id().to_string()), format!("{s}.{u}")).unwrap();
    // A reused id: same pid, another start time. Never killed.
    let (s, u) = sandbox::group_start(other.id() as i32).unwrap();
    fs::write(
        records.join(other.id().to_string()),
        format!("{s}.{}", u + 1),
    )
    .unwrap();
    // Their subjects exist, so these caches are no orphans.
    for subject in ["widgets/w", "plugins/p", "sources/s"] {
        fs::create_dir_all(h.0.join(subject)).unwrap();
    }
    let stale = h.0.join("cache/widgets/w/.runs/old/home");
    let part = h.0.join("cache/plugins/p/part/.runs/old");
    fs::create_dir_all(&part).unwrap();
    fs::create_dir_all(&stale).unwrap();
    let outside = h.0.join("outside");
    fs::create_dir_all(outside.join("keep")).unwrap();
    fs::create_dir_all(h.0.join("cache/sources/s")).unwrap();
    std::os::unix::fs::symlink(&outside, h.0.join("cache/sources/s/.runs")).unwrap();

    sandbox::sweep(&h.0);

    std::thread::sleep(Duration::from_millis(100));
    assert!(ours.try_wait().unwrap().is_some(), "recorded run survived");
    let survived = other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(survived, "a mismatched record killed an unrelated process");
    assert_eq!(fs::read_dir(&records).unwrap().count(), 0);
    assert_eq!(
        fs::read_dir(h.0.join("cache/widgets/w/.runs"))
            .unwrap()
            .count(),
        0
    );
    assert!(!part.exists(), "a plugin part's stale run dir was kept");
    assert!(
        outside.join("keep").exists(),
        "sweep followed a symlinked .runs"
    );
}

// v1b-21 r3: a run that reaches its spawn after the core stopped (its self-check done outside the live lock) never
// starts; the next open of that home runs again.
#[test]
fn sandbox_run_after_stop_never_spawns() {
    let h = Home::new();
    let p = h.profile();
    sandbox::run(&p, &h.proof("echo warm\n")).unwrap();
    let proof = h.proof("echo ran > \"$NUNCHIRO_CACHE/marker\"\n/bin/sleep 30\n");
    sandbox::stop_all(&p.home);
    assert!(sandbox::run(&p, &proof).unwrap_err().contains("stopping"));
    assert!(!p.cache.join("marker").exists());
    sandbox::sweep(&p.home);
    assert_eq!(run(&p, &h.proof("echo again\n")), "again\n");
}

// Caches moved out of the approved folders to `<home>/cache`: the first open removes each old in-folder `cache/`
// once (never through a link), and a `cache/` an author puts there later is content the hash covers, kept.
#[test]
fn sandbox_sweep_removes_old_in_folder_caches_once() {
    let h = Home::new();
    for old in [
        "widgets/w/cache/out.json",
        "sources/s/cache/runs",
        "plugins/p/cache/part/x",
    ] {
        let f = h.0.join(old);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, "old").unwrap();
    }
    let outside = h.0.join("outside");
    fs::create_dir_all(outside.join("cache")).unwrap();
    fs::write(outside.join("cache/keep"), "keep").unwrap();
    std::os::unix::fs::symlink(&outside, h.0.join("widgets/linked")).unwrap();
    sandbox::sweep(&h.0);
    for gone in ["widgets/w/cache", "sources/s/cache", "plugins/p/cache"] {
        assert!(!h.0.join(gone).exists(), "{gone} was kept");
    }
    assert!(h.0.join("widgets/w").is_dir());
    assert!(outside.join("cache/keep").exists(), "sweep followed a link");
    fs::create_dir_all(h.0.join("widgets/w/cache")).unwrap();
    fs::write(h.0.join("widgets/w/cache/shipped"), "author").unwrap();
    sandbox::sweep(&h.0);
    assert!(
        h.0.join("widgets/w/cache/shipped").exists(),
        "a later cache/ was removed"
    );
}

// The move never follows a link: a linked `<folder>/cache` goes as the link alone, a file named `cache` is the
// folder's content and stays, and a linked `<home>/cache` stops the move (nothing removed, nothing written there).
#[test]
fn sandbox_sweep_moves_caches_without_following_links() {
    let h = Home::new();
    let outside = h.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep"), "keep").unwrap();
    fs::create_dir_all(h.0.join("widgets/a")).unwrap();
    std::os::unix::fs::symlink(&outside, h.0.join("widgets/a/cache")).unwrap();
    fs::create_dir_all(h.0.join("widgets/b")).unwrap();
    fs::write(h.0.join("widgets/b/cache"), "approved file").unwrap();
    sandbox::sweep(&h.0);
    assert!(
        h.0.join("widgets/a/cache").symlink_metadata().is_err(),
        "the link was kept"
    );
    assert!(outside.join("keep").exists(), "the move followed a link");
    assert_eq!(
        fs::read_to_string(h.0.join("widgets/b/cache")).unwrap(),
        "approved file"
    );

    let h = Home::new();
    let outside = h.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(h.0.join("widgets/w/cache")).unwrap();
    fs::write(h.0.join("widgets/w/cache/old"), "old").unwrap();
    std::os::unix::fs::symlink(&outside, h.0.join("cache")).unwrap();
    sandbox::sweep(&h.0);
    assert!(h.0.join("widgets/w/cache/old").exists());
    assert_eq!(
        fs::read_dir(&outside).unwrap().count(),
        0,
        "written through the link"
    );
}

// A removal that fails leaves the move to the next open; once all are gone it is marked done.
#[test]
fn sandbox_sweep_retries_a_move_that_failed() {
    use std::os::unix::fs::PermissionsExt;
    let h = Home::new();
    let stuck = h.0.join("widgets/w/cache/stuck");
    fs::create_dir_all(&stuck).unwrap();
    fs::write(stuck.join("x"), "x").unwrap();
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o500)).unwrap();
    sandbox::sweep(&h.0);
    assert!(
        !h.0.join("cache/.moved").exists(),
        "marked done after a failed removal"
    );
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o700)).unwrap();
    sandbox::sweep(&h.0);
    assert!(!h.0.join("widgets/w/cache").exists());
    assert!(h.0.join("cache/.moved").exists());
}

// A cache whose subject is gone is removed at open (never through a link), so a later subject of that name starts empty.
#[test]
fn sandbox_sweep_removes_orphan_caches() {
    let h = Home::new();
    for c in [
        "cache/widgets/gone/x",
        "cache/widgets/kept/x",
        "cache/sources/gone/x",
        "cache/plugins/gone/part/x",
        "cache/plugins/kept/part/x",
    ] {
        let f = h.0.join(c);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, "x").unwrap();
    }
    fs::create_dir_all(h.0.join("widgets/kept")).unwrap();
    fs::create_dir_all(h.0.join("plugins/kept")).unwrap();
    let outside = h.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep"), "keep").unwrap();
    std::os::unix::fs::symlink(&outside, h.0.join("cache/widgets/linked")).unwrap();
    sandbox::sweep(&h.0);
    for gone in [
        "cache/widgets/gone",
        "cache/sources/gone",
        "cache/plugins/gone",
    ] {
        assert!(!h.0.join(gone).exists(), "{gone} was kept");
    }
    assert!(h.0.join("cache/widgets/kept/x").exists());
    assert!(h.0.join("cache/plugins/kept/part/x").exists());
    assert!(outside.join("keep").exists(), "the sweep followed a link");
}
