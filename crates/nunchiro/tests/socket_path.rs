//! v1a-69: a command with a home whose `core.sock` is too long fails with the length, not a log pointer.
//! And the test homes' own watcher (fixtures/home.rs): its list, and what it does once the test process is gone.
use std::{fs, path::Path, process::Command, thread};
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

/// Runs the test homes' watcher on `home` as if its test process were already gone.
fn reap(base: &Path, home: &Path) {
    let list = base.join("reap-list");
    fs::write(&list, format!("{}\n", home.display())).unwrap();
    let mut gone = Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let cli = Path::new(env!("CARGO_BIN_EXE_nunchiro"));
    assert!(
        home::reaper(&gone.id().to_string(), &list, cli)
            .status()
            .unwrap()
            .success()
    );
    assert!(!list.exists(), "the watcher removes its list");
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
