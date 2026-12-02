//! v1a-69: a command with a home whose `core.sock` is too long fails with the length, not a log pointer.
//! And the test homes' own watcher (fixtures/home.rs): its list, and what it does once the test process is gone.
use std::{fs, thread};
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
