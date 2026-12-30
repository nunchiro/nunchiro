use super::*;

#[test]
fn health_snapshot_reports_v1_facts_without_leaking_paths() {
    let dir = std::env::temp_dir().join(format!("ns-health-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    let snap = collect(
        &dir,
        LocalFacts {
            active: 1,
            starting: 0,
            worktrees_dir: None,
        },
    );
    assert_eq!(snap.v, 1);
    assert!(!snap.machine.id.is_empty());
    assert_eq!(snap.machine.id, machine_id(&dir));
    assert!(snap.hw.cores >= 1);
    assert!(snap.capacity.limit >= 1 && snap.capacity.limit <= probe::LIMIT_SCHEMA_MAX);
    assert!(snap.capacity.suggested >= 1 && snap.capacity.suggested <= snap.capacity.limit);
    assert_eq!(snap.capacity.active, 1);
    assert_eq!(snap.heavy.source, "automatic");
    assert!(snap.health.signals.is_empty());
    let json = serde_json::to_string(&snap).unwrap();
    assert!(
        !json.contains(dir.to_str().unwrap()),
        "snapshot leaked home path: {json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn health_and_folder_probe_use_quick_ssh_bound() {
    let quick = std::time::Duration::from_secs(6);
    assert_eq!(
        crate::machines::ssh_limit(&crate::api::Request::Machine(
            crate::api::MachineReq::Health
        )),
        quick
    );
    assert_eq!(
        crate::machines::ssh_limit(&crate::api::Request::Machine(
            crate::api::MachineReq::FolderProbe {
                repos: vec!["github.com/org/repo".into()],
                hints: vec![],
            }
        )),
        quick
    );
}

#[test]
fn suggested_capacity_does_not_panic_when_limit_below_four() {
    assert_eq!(suggested_capacity(Some(16), 1), 1);
    assert_eq!(suggested_capacity(Some(16), 3), 3);
    assert_eq!(suggested_capacity(Some(2), 3), 3);
    assert_eq!(suggested_capacity(None, 2), 2);
    assert_eq!(suggested_capacity(Some(16), 32), 16);
    assert_eq!(suggested_capacity(Some(2), 32), 4);
}

#[cfg(unix)]
#[test]
fn provides_are_found_as_a_launch_finds_them_with_a_tag_for_each_listed_acp_agent() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ns-provides-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    for (bin, mode) in [("claude", 0o755), ("codex", 0o644), ("agy", 0o755)] {
        std::fs::write(dir.join(bin), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join(bin), std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let acp = |name: &str, command: &str| (name.to_string(), command.to_string());
    let listed = [
        acp("antigravity", "agy"),
        acp("ghost", "not-installed"),
        acp("Bad Name", "agy"),
        acp("byfile", dir.join("agy").to_str().unwrap()),
    ];
    let tags = provides_from(dir.as_os_str(), &listed);
    assert!(tags.contains(&"runtime:claude".to_string()), "{tags:?}");
    // A file that cannot be run is not an agent a launch could start.
    assert!(!tags.contains(&"runtime:codex".to_string()), "{tags:?}");
    assert!(
        tags.contains(&"runtime:acp:antigravity".to_string()),
        "{tags:?}"
    );
    assert!(tags.contains(&"runtime:acp:byfile".to_string()), "{tags:?}");
    assert!(
        !tags
            .iter()
            .any(|t| t.contains("ghost") || t.contains("Bad")),
        "{tags:?}"
    );
    // A relative `PATH` entry is never searched: a launch does not search it either.
    let relative = provides_from(std::ffi::OsStr::new("."), &listed[..1]);
    assert!(
        !relative.iter().any(|t| t.starts_with("runtime:")),
        "{relative:?}"
    );

    // One ad for each harness the machine can run. An ACP agent's sign-in and billing are its own: unknown.
    let ads = pool_ads(&dir, &tags);
    let harnesses: Vec<_> = ads.iter().map(|ad| ad.harness.as_str()).collect();
    assert_eq!(harnesses, ["claude", "acp:antigravity", "acp:byfile"]);
    let agy = &ads[1];
    assert_eq!(agy.signed_in, crate::accounts::SignedIn::Unknown);
    assert_eq!(agy.billing, nunchiro_vocab::Billing::Unknown);
    assert_eq!(agy.fingerprint, None);
    let json = serde_json::to_string(&ads).unwrap();
    assert!(
        !json.contains(dir.to_str().unwrap()),
        "an ad leaked a path: {json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_snapshot_from_an_older_core_reads_with_no_pools() {
    let dir = std::env::temp_dir().join(format!("ns-health-old-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    let snap = collect(
        &dir,
        LocalFacts {
            active: 0,
            starting: 0,
            worktrees_dir: None,
        },
    );
    let mut json = serde_json::to_value(&snap).unwrap();
    json.as_object_mut().unwrap().remove("pools");
    let old: Snapshot = serde_json::from_value(json).unwrap();
    assert!(old.pools.is_empty());
    assert_eq!(old.provides, snap.provides);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn an_added_account_with_no_safe_folder_is_never_advertised_as_a_plan() {
    use crate::accounts::{Agent, SignedIn, billing};
    let dir = std::env::temp_dir().join(format!("ns-ad-folder-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(dir.join("accounts/claude")).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"features":{"accounts.default.claude":"ad-no-folder"}}"#,
    )
    .unwrap();
    let (agent, id) = (Agent::Claude, "ad-no-folder");
    billing::record(
        agent,
        id.into(),
        SignedIn::Yes,
        billing::SignIn::Subscription,
    );
    let tags = ["runtime:claude".to_string()];
    // No folder: the account's own config cannot be read, and "Your own" config says nothing about it.
    let missing = pool_ads(&dir, &tags);
    assert_ne!(missing[0].billing, nunchiro_vocab::Billing::Plan);
    // A link in its place is not the account's folder.
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("accounts/claude").join(id)).unwrap();
    let linked = pool_ads(&dir, &tags);
    assert_ne!(linked[0].billing, nunchiro_vocab::Billing::Plan);
    billing::clear(agent, id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_that_cannot_be_read_are_never_advertised_as_a_plan() {
    use crate::accounts::{Agent, OWN, SignedIn, billing};
    let dir = std::env::temp_dir().join(format!("ns-ad-settings-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    // The owner's "this costs money" list is in this file: one that cannot be parsed may hold the pool.
    std::fs::write(dir.join("settings.json"), "{ not json").unwrap();
    billing::record(
        Agent::Codex,
        OWN.into(),
        SignedIn::Yes,
        billing::SignIn::Subscription,
    );
    let ads = pool_ads(&dir, &["runtime:codex".to_string()]);
    assert_eq!(ads[0].billing, nunchiro_vocab::Billing::Unknown);
    billing::clear(Agent::Codex, OWN);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_that_are_not_an_object_are_never_advertised_as_a_plan() {
    use crate::accounts::{Agent, OWN, SignedIn, billing};
    let dir = std::env::temp_dir().join(format!("ns-ad-shape-{}", store::new_id().unwrap()));
    std::fs::create_dir_all(&dir).unwrap();
    billing::record(
        Agent::Claude,
        OWN.into(),
        SignedIn::Yes,
        billing::SignIn::Subscription,
    );
    // Valid JSON that is not the settings object: the owner's "this costs money" list cannot be read from it.
    for text in ["[]", "null", "\"features\"", "42"] {
        std::fs::write(dir.join("settings.json"), text).unwrap();
        let ads = pool_ads(&dir, &["runtime:claude".to_string()]);
        assert_eq!(ads[0].billing, nunchiro_vocab::Billing::Unknown, "{text}");
    }
    billing::clear(Agent::Claude, OWN);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A home that holds this file makes each new id wait before it is written; the file gets one byte per new id.
const PAUSE_FILE: &str = "pause-before-write";
const CHILD_HOME: &str = "NUNCHIRO_TEST_MACHINE_ID_HOME";

pub(super) fn pause_before_write(home: &Path) {
    use std::io::Write;
    let marker = std::fs::OpenOptions::new()
        .append(true)
        .open(home.join(PAUSE_FILE));
    if let Ok(mut marker) = marker {
        marker.write_all(b"x").unwrap();
        println!("\npaused");
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

fn paused_home(tag: &str) -> store::scratch_fixture::ScratchDir {
    let home = store::scratch_fixture::ScratchDir::new(tag);
    std::fs::write(home.join(PAUSE_FILE), "").unwrap();
    home
}

fn ids_made(home: &Path) -> usize {
    std::fs::read(home.join(PAUSE_FILE)).unwrap().len()
}

fn on_disk(home: &Path) -> String {
    std::fs::read_to_string(home.join(MACHINE_ID_FILE)).unwrap()
}

/// What eight callers at the same moment get.
fn ids_at_once(home: &Path) -> Vec<String> {
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|s| {
        let callers: Vec<_> = (0..8)
            .map(|_| {
                s.spawn(|| {
                    start.wait();
                    machine_id(home)
                })
            })
            .collect();
        callers.into_iter().map(|c| c.join().unwrap()).collect()
    })
}

/// Another process that asks for the id of `home` once `go` is called.
struct Caller {
    child: std::process::Child,
    out: std::io::BufReader<std::process::ChildStdout>,
}

impl Caller {
    fn new(home: &Path) -> Self {
        use std::process::{Command, Stdio};
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "machines::health::tests::machine_id_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_HOME, home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut caller = Self { child, out };
        caller.line("ready");
        caller
    }
    fn go(&mut self) {
        drop(self.child.stdin.take());
    }
    /// The rest of the next line that starts with `prefix`.
    fn line(&mut self, prefix: &str) -> String {
        use std::io::BufRead;
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.out.read_line(&mut line).unwrap();
            assert!(read > 0, "the child ended before it said {prefix:?}");
            if let Some(rest) = line.strip_prefix(prefix) {
                return rest.trim().to_string();
            }
        }
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn machine_id_child() {
    let Some(home) = std::env::var_os(CHILD_HOME) else {
        return; // only the child a `Caller` starts runs it
    };
    println!("\nready");
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    println!("\nid={}", machine_id(Path::new(&home)));
}

#[test]
fn callers_at_once_in_one_process_get_the_id_on_disk() {
    let home = paused_home("machine-id-threads");
    let ids = ids_at_once(&home);
    assert_eq!(ids, vec![on_disk(&home); 8]);
    assert!(valid_peer_id(&ids[0]));
    assert_eq!(ids_made(&home), 1);
}

#[test]
fn callers_at_once_in_two_processes_get_the_id_on_disk() {
    let home = paused_home("machine-id-processes");
    let mut callers = [Caller::new(&home), Caller::new(&home)];
    callers.iter_mut().for_each(Caller::go);
    let ids = callers.each_mut().map(|c| c.line("id="));
    assert_eq!(ids, [on_disk(&home), on_disk(&home)]);
    assert!(valid_peer_id(&ids[0]));
    assert_eq!(ids_made(&home), 1);
}

#[test]
fn a_valid_machine_id_file_is_only_read() {
    use std::os::unix::fs::MetadataExt;
    let home = paused_home("machine-id-valid");
    let path = home.join(MACHINE_ID_FILE);
    std::fs::write(&path, "kept-id\n").unwrap();
    let state = || {
        let m = std::fs::metadata(&path).unwrap();
        (m.ino(), m.mtime(), m.mtime_nsec(), on_disk(&home))
    };
    let before = state();
    assert_eq!(ids_at_once(&home), vec!["kept-id"; 8]);
    assert_eq!(state(), before);
    assert_eq!(ids_made(&home), 0);
    // No lock either: nothing but the two files of this test is in the home.
    assert_eq!(std::fs::read_dir(&home).unwrap().count(), 2);
}

#[test]
fn an_invalid_machine_id_file_is_replaced_once() {
    for bad in [&b""[..], b" \n", b"../x", b"\xff\xfe", b"unknown"] {
        let home = paused_home("machine-id-invalid");
        std::fs::write(home.join(MACHINE_ID_FILE), bad).unwrap();
        let ids = ids_at_once(&home);
        assert_eq!(ids, vec![on_disk(&home); 8], "{bad:?}");
        assert!(valid_peer_id(&ids[0]), "{bad:?}: {ids:?}");
        assert_eq!(ids_made(&home), 1, "{bad:?}");
    }
}

#[test]
fn an_unreadable_machine_id_file_is_never_replaced() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let home = paused_home("machine-id-unreadable");
    let path = home.join(MACHINE_ID_FILE);
    std::fs::write(&path, "kept-id").unwrap();
    let mode = |m| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o000);
    assert_eq!(machine_id(&home), "unknown");
    mode(0o600);
    assert_eq!(machine_id(&home), "kept-id", "the error passed");

    let aside = home.join("aside");
    std::fs::rename(&path, &aside).unwrap();
    symlink(&aside, &path).unwrap();
    assert_eq!(machine_id(&home), "unknown");
    assert!(path.symlink_metadata().unwrap().is_symlink());

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(machine_id(&home), "unknown");
    assert!(path.is_dir());
    assert_eq!(ids_made(&home), 0);
}

#[test]
fn a_machine_id_that_cannot_be_saved_is_unknown() {
    use std::os::unix::fs::PermissionsExt;
    let home = store::scratch_fixture::ScratchDir::new("machine-id-unsaved");
    let mode = |m| std::fs::set_permissions(&home, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    let no_lock = machine_id(&home);
    mode(0o700);
    // With the lock file there, the write itself is what fails.
    std::fs::write(home.join(MACHINE_ID_LOCK_FILE), "").unwrap();
    mode(0o500);
    let no_write = machine_id(&home);
    mode(0o700);
    assert_eq!([no_lock.as_str(), no_write.as_str()], ["unknown"; 2]);
    assert_eq!(machine_id(&home.join("missing")), "unknown");
    assert!(!home.join(MACHINE_ID_FILE).exists());
    assert_eq!(machine_id(&home), on_disk(&home), "the error passed");
}

#[test]
fn a_caller_killed_before_the_write_leaves_no_id_and_no_lock() {
    let home = paused_home("machine-id-killed");
    let mut caller = Caller::new(&home);
    caller.go();
    caller.line("paused");
    drop(caller); // SIGKILL
    assert!(!home.join(MACHINE_ID_FILE).exists());
    let id = machine_id(&home);
    assert!(valid_peer_id(&id));
    assert_eq!(id, on_disk(&home));
}

#[test]
fn a_lock_file_that_is_a_hard_link_is_refused_before_the_lock() {
    use std::os::unix::fs::PermissionsExt;
    let home = paused_home("machine-id-lock-hard-link");
    let other = home.join("core.lock");
    std::fs::write(&other, "held").unwrap();
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o640)).unwrap();
    std::fs::hard_link(&other, home.join(MACHINE_ID_LOCK_FILE)).unwrap();
    let holder = std::fs::File::open(&other).unwrap();
    // SAFETY: `holder` is an open file of this test.
    let locked = unsafe { libc::flock(holder.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    assert_eq!(locked, 0);

    let (tell, told) = std::sync::mpsc::channel();
    let id = std::thread::scope(|s| {
        s.spawn(|| tell.send(machine_id(&home)).unwrap());
        let id = told.recv_timeout(std::time::Duration::from_secs(5));
        drop(holder); // a caller that waits for the lock can end now, so a failure does not hang the test
        id
    });
    assert_eq!(id.as_deref(), Ok("unknown"), "the caller did not come back");
    assert!(!home.join(MACHINE_ID_FILE).exists());
    assert_eq!(ids_made(&home), 0);
    assert_eq!(std::fs::read(&other).unwrap(), b"held");
    let mode = std::fs::metadata(&other).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[test]
fn a_lock_file_that_is_a_symbolic_link_is_not_followed() {
    let home = paused_home("machine-id-lock-link");
    let lock = home.join(MACHINE_ID_LOCK_FILE);
    let target = home.join("target");
    std::os::unix::fs::symlink(&target, &lock).unwrap();
    assert_eq!(machine_id(&home), "unknown");
    assert!(!target.exists(), "the link was followed");
    std::fs::write(&target, "kept").unwrap();
    assert_eq!(machine_id(&home), "unknown");
    assert_eq!(std::fs::read(&target).unwrap(), b"kept");
    assert!(lock.symlink_metadata().unwrap().is_symlink());
    assert!(!home.join(MACHINE_ID_FILE).exists());
    assert_eq!(ids_made(&home), 0);
}

#[test]
fn a_folder_at_the_lock_file_is_refused() {
    let home = paused_home("machine-id-lock-folder");
    let lock = home.join(MACHINE_ID_LOCK_FILE);
    std::fs::create_dir(&lock).unwrap();
    assert_eq!(machine_id(&home), "unknown");
    assert!(lock.is_dir());
    assert!(!home.join(MACHINE_ID_FILE).exists());
    assert_eq!(ids_made(&home), 0);
}

/// A core from before the real measurement sends `cores - load`; one with no number yet leaves the field out.
#[test]
fn processor_readings_of_an_older_core_and_unknown_ones_stay_readable() {
    let busy = |cpu: &CpuHealth| {
        let health = SystemHealth {
            cpu: cpu.clone(),
            ..Default::default()
        };
        crate::machines::policy::active_conditions(&health, None).contains("busy")
    };
    let older: CpuHealth = serde_json::from_str(r#"{"load1":10.4,"idle_cores":0.0}"#).unwrap();
    assert_eq!((older.load1, older.idle_cores), (Some(10.4), Some(0.0)));
    assert!(busy(&older));
    let unknown: CpuHealth = serde_json::from_str(r#"{"load1":10.4}"#).unwrap();
    assert_eq!(unknown.idle_cores, None);
    assert!(!busy(&unknown), "unknown is not busy");
    assert_eq!(
        serde_json::to_string(&unknown).unwrap(),
        r#"{"load1":10.4}"#
    );
}
