//! v1a-69: a command with a home whose `core.sock` is too long fails with the length, not a log pointer.
//! And the test homes' own watcher (fixtures/home.rs): its list, and what it does once the test process is gone.
use std::{fs, path::Path, process::Command, thread, time::Duration};
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;

#[test]
fn cli_shows_socket_path_refusal() {
    let base = home::short("cli-long");
    let pad = 104 - base.as_os_str().len() - "/".len() - "/core.sock".len();
    let long = base.join("x".repeat(pad));
    fs::create_dir_all(&long).unwrap();
    let out = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["session", "list"])
        .env("NUNCHIRO_HOME", &long)
        .env("HOME", &base)
        .env_remove("NUNCHIRO_TOKEN")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains(long.join("core.sock").to_str().unwrap()),
        "{err}"
    );
    assert!(err.contains("104") && err.contains("103"), "{err}");
    assert!(!err.contains("see logs/core.log"), "{err}");
    fs::remove_dir_all(base).unwrap();
}

/// The test homes' watcher on `home`, as if its test process were already gone; `wait` seconds between its passes.
fn watcher(base: &Path, home: &Path, wait: &str) -> Command {
    let list = base.join("reap-list");
    fs::write(&list, format!("{}\n", home.display())).unwrap();
    let mut gone = Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let cli = Path::new(env!("CARGO_BIN_EXE_nunchiro"));
    let mut watcher = home::reaper(&gone.id().to_string(), &list, cli);
    watcher.arg(wait);
    watcher
}

/// Runs that watcher to its end.
fn reap(base: &Path, home: &Path) {
    assert!(watcher(base, home, "0").status().unwrap().success());
    assert!(
        !base.join("reap-list").exists(),
        "the watcher removes its list"
    );
}

#[test]
fn homes_listed_from_several_threads_stay_one_a_line() {
    let base = home::short("reap-list");
    let list = base.join("list");
    fs::write(&list, "").unwrap();
    let homes: Vec<_> = (0..8).map(|n| base.join(format!("home-{n}"))).collect();
    thread::scope(|s| {
        for home in &homes {
            s.spawn(|| (0..500).for_each(|_| home::list_home(&list, home)));
        }
    });
    let text = fs::read_to_string(&list).unwrap();
    let broken: Vec<_> = text
        .lines()
        .filter(|line| !homes.iter().any(|home| home.to_str() == Some(line)))
        .collect();
    assert!(
        broken.is_empty(),
        "{} of {} lines are not one home, the first: {:?}",
        broken.len(),
        text.lines().count(),
        broken[0]
    );
    assert_eq!(text.lines().count(), 8 * 500);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn watcher_removes_a_long_homes_holder_socket_from_the_shared_folder() {
    let base = home::short("reap-long");
    let long = base.join("x".repeat(60));
    fs::create_dir_all(&long).unwrap();
    let socket = nunchiro_core::holder::socket_path(&long, "a-session").unwrap();
    assert!(!socket.starts_with(&long), "{}", socket.display());
    let _holder = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    reap(&base, &long);
    let left = socket.exists();
    let _ = fs::remove_file(&socket);
    assert!(!left, "the holder socket stays: {}", socket.display());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn watcher_resumes_a_core_its_test_stopped() {
    let base = home::short("reap-stop");
    let mut core = Command::new("sleep").arg("60").spawn().unwrap();
    let pid = core.id().to_string();
    fs::write(base.join("stopped-core.pid"), &pid).unwrap();
    let kill = Command::new("/bin/kill").args(["-STOP", &pid]).status();
    reap(&base, &base);
    assert!(!base.join("stopped-core.pid").exists(), "used once");
    let state = Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid])
        .output();
    core.kill().unwrap();
    core.wait().unwrap();
    assert!(kill.unwrap().success());
    let state = String::from_utf8(state.unwrap().stdout).unwrap();
    assert!(!state.contains('T'), "still stopped: {state:?}");
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn watcher_does_not_carry_the_mark_of_a_test_sh_run() {
    let watcher = home::reaper("1", Path::new("list"), Path::new("cli"));
    assert!(
        watcher
            .get_envs()
            .any(|(name, value)| name == "TEST_SH_RUN" && value.is_none())
    );
}

/// A `serve restart` in flight when the run is cut outlives its test process, and starts its core after the watcher
/// went through that home.
#[test]
fn watcher_stops_a_core_started_after_its_first_pass() {
    let base = home::short("reap-again");
    // The first pass removes this, after its own `serve stop`: the core below starts later than that.
    let first_pass = base.join("holders/first-pass.sock");
    fs::create_dir(base.join("holders")).unwrap();
    fs::write(&first_pass, "").unwrap();
    let mut watcher = watcher(&base, &base, "5").spawn().unwrap();
    home::wait_for("the first pass", Duration::from_secs(10), || {
        !first_pass.exists()
    });
    let mut core = home::spawn_serve(&base, &[]);
    assert!(watcher.wait().unwrap().success());
    home::wait_for(
        "the core started after the watcher's first pass to end",
        Duration::from_secs(5),
        || core.child.try_wait().unwrap().is_some(),
    );
}
