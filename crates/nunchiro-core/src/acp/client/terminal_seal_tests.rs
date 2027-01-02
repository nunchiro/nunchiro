use super::super::*;
use super::{BEFORE_REGISTER, BEFORE_RELEASE_ONE, DURING_PRUNE_PROBE, record_pid, slot_for};

impl crate::acp::Acp {
    /// A terminal that is started and not registered yet, for as long as the test keeps it.
    pub(crate) fn hold_terminal_start(&self) -> impl Sized + use<> {
        let terminals = &self.client.terminals;
        let key = Arc::as_ptr(terminals) as usize;
        super::admit(key, &terminals.list, TERMINALS_MAX).unwrap()
    }
}

struct CleanDir(PathBuf);
impl Drop for CleanDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn terminals_seal_rejects_new_and_kills_in_flight_creates() {
    let dir = CleanDir(tests::scratch("acp-term-seal"));
    let root = std::fs::canonicalize(&dir.0).unwrap();
    let (out, _rx) = mpsc::sync_channel(8);
    let terminals = Arc::new(Terminals {
        root: root.clone(),
        env: vec![],
        out,
        list: Mutex::new(BTreeMap::new()),
        read_only: false,
        readonly_policy: None,
        home_lock: false,
        daily_write_allow: None,
        daily_tmpdir: None,
    });

    let (spawned_tx, spawned_rx) = mpsc::channel();
    let (proceed_tx, proceed_rx) = mpsc::channel();
    let t_creator = terminals.clone();
    let creator = std::thread::spawn(move || {
        BEFORE_REGISTER.set(Some(Box::new(move || {
            let _ = spawned_tx.send(());
            let _ = proceed_rx.recv();
        })));
        t_creator.create(&json!({ "command": "/bin/sleep", "args": ["30"] }))
    });

    spawned_rx.recv().unwrap();

    let t_sealer = terminals.clone();
    let sealer = std::thread::spawn(move || {
        t_sealer.release_all();
    });
    let slot = slot_for(&*terminals as *const Terminals as usize);
    for _ in 0..200 {
        if slot.state.lock().unwrap().sealed {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(slot.state.lock().unwrap().sealed);
    proceed_tx.send(()).unwrap();

    sealer.join().unwrap();
    let create_res = creator.join().unwrap();
    assert!(
        create_res.is_err(),
        "in-flight terminal creation racing seal must be rejected: {create_res:?}"
    );

    let pids = super::all_pids(&*terminals as *const Terminals as usize, &terminals.list);
    assert_eq!(
        pids.len(),
        1,
        "all_pids must include the in-flight spawned terminal PID after sealing: {pids:?}"
    );
    let pid = pids[0];
    assert!(
        pid > 0,
        "drained seal must not include fail-closed sentinel 0"
    );
    for _ in 0..200 {
        if crate::holder::local::group_live(pid as i32) == Some(false) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        crate::holder::local::group_live(pid as i32),
        Some(false),
        "in-flight child killed by seal must exit cleanly"
    );

    let after = terminals.create(&json!({ "command": "/bin/sleep", "args": ["30"] }));
    assert!(
        after.is_err(),
        "terminal creation after seal must be refused: {after:?}"
    );
}

#[test]
fn terminals_release_retains_pid_for_exit_proof() {
    let dir = CleanDir(tests::scratch("acp-term-release-pid"));
    let root = std::fs::canonicalize(&dir.0).unwrap();
    let (out, _rx) = mpsc::sync_channel(8);
    let terminals = Arc::new(Terminals {
        root,
        env: vec![],
        out,
        list: Mutex::new(BTreeMap::new()),
        read_only: false,
        readonly_policy: None,
        home_lock: false,
        daily_write_allow: None,
        daily_tmpdir: None,
    });

    let created = terminals
        .create(&json!({ "command": "/bin/sleep", "args": ["30"] }))
        .unwrap();
    let id = created["terminalId"].as_str().unwrap().to_string();
    let key = &*terminals as *const Terminals as usize;
    let before_pids = super::all_pids(key, &terminals.list);
    assert_eq!(before_pids.len(), 1);
    let pid = before_pids[0];
    assert!(pid > 0);

    // Concurrent `terminal/release` removes the entry from `list` right after signaling it.
    terminals.kill(&json!({ "terminalId": id }), true).unwrap();
    terminals.release_all();

    let after_pids = super::all_pids(key, &terminals.list);
    assert!(
        after_pids.contains(&pid),
        "PID removed via concurrent terminal/release must still be returned for exit proof: {after_pids:?}"
    );
    for _ in 0..200 {
        if crate::holder::local::group_live(pid as i32) == Some(false) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        crate::holder::local::group_live(pid as i32),
        Some(false),
        "released terminal process group must exit cleanly"
    );
}

#[test]
fn terminals_release_prune_does_not_hold_seal_mutex() {
    let dir = CleanDir(tests::scratch("acp-term-prune-offlock"));
    let root = std::fs::canonicalize(&dir.0).unwrap();
    let (out, _rx) = mpsc::sync_channel(8);
    let terminals = Arc::new(Terminals {
        root,
        env: vec![],
        out,
        list: Mutex::new(BTreeMap::new()),
        read_only: false,
        readonly_policy: None,
        home_lock: false,
        daily_write_allow: None,
        daily_tmpdir: None,
    });

    let created = terminals
        .create(&json!({ "command": "/bin/sleep", "args": ["30"] }))
        .unwrap();
    let id = created["terminalId"].as_str().unwrap().to_string();
    let key = &*terminals as *const Terminals as usize;
    let released_pid = super::all_pids(key, &terminals.list)[0];
    let slot = slot_for(key);
    // Use PIDs well above Linux's hard PID_MAX_LIMIT (4,194,304) so they never collide with live
    // processes on Linux CI while staying positive i32s for `kill(-pgid, 0) == ESRCH`.
    const DEAD_BASE: u32 = 1_000_000_000;
    {
        // Seed 64 dead PIDs to trigger off-lock pruning during `release_one`.
        let mut st = slot.state.lock().unwrap();
        for p in DEAD_BASE..(DEAD_BASE + 64) {
            record_pid(&mut st, p);
        }
    }

    let (probing_tx, probing_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    let t_rel = terminals.clone();
    let id_rel = id.clone();
    let releaser = std::thread::spawn(move || {
        DURING_PRUNE_PROBE.set(Some(Box::new(move || {
            let _ = probing_tx.send(());
            let _ = resume_rx.recv();
        })));
        t_rel.kill(&json!({ "terminalId": id_rel }), true).unwrap();
    });

    // Wait until `release_one` is actively inside its off-lock liveness probe.
    probing_rx.recv().unwrap();

    // Seal mutex MUST NOT be held during liveness inspection: concurrent `try_lock`, `all_pids`,
    // and re-registering a candidate PID must complete immediately without blocking.
    {
        let mut st = slot
            .state
            .try_lock()
            .expect("seal mutex must NOT be held during off-lock PID pruning");
        // Re-register one of the candidate dead PIDs while pruning is in flight; generation
        // tracking must prevent the stale prune pass from removing it.
        record_pid(&mut st, DEAD_BASE + 5);
    }
    let concurrent_pids = super::all_pids(key, &terminals.list);
    assert!(
        concurrent_pids.contains(&released_pid),
        "newly released PID must already be registered before off-lock pruning: {concurrent_pids:?}"
    );

    resume_tx.send(()).unwrap();
    releaser.join().unwrap();

    let after = super::all_pids(key, &terminals.list);
    assert!(
        after.contains(&released_pid),
        "released PID must be preserved after off-lock pruning: {after:?}"
    );
    assert!(
        after.contains(&(DEAD_BASE + 5)),
        "re-registered PID must NOT be removed by stale prune pass: {after:?}"
    );
    assert!(
        !after.contains(&DEAD_BASE),
        "confirmed-dead un-re-registered PID must be pruned: {after:?}"
    );
    terminals.release_all();
}

#[test]
fn terminals_prune_fails_closed_when_ps_output_saturates() {
    // A live process group (our own) fails the fast ESRCH check and falls back to `live_groups()`.
    // When `/bin/ps` output saturates the stdout cap (`live_groups()` returns `None`),
    // `confirmed_dead_pids` MUST fail closed and NOT prune the tracked PID.
    let live_pgid = unsafe { libc::getpgrp() } as u32;
    crate::holder::local::PS_CAP_OVERRIDE.set(Some(32));
    let dead = super::confirmed_dead_pids(&[(live_pgid, 1)]);
    crate::holder::local::PS_CAP_OVERRIDE.set(None);
    assert!(
        dead.is_empty(),
        "saturated ps output must NEVER prune tracked PIDs: {dead:?}"
    );
}

#[test]
fn terminals_concurrent_release_and_seal_never_loses_pid() {
    let dir = CleanDir(tests::scratch("acp-term-overlap-release-seal"));
    let root = std::fs::canonicalize(&dir.0).unwrap();
    let (out, _rx) = mpsc::sync_channel(8);
    let terminals = Arc::new(Terminals {
        root,
        env: vec![],
        out,
        list: Mutex::new(BTreeMap::new()),
        read_only: false,
        readonly_policy: None,
        home_lock: false,
        daily_write_allow: None,
        daily_tmpdir: None,
    });

    let created = terminals
        .create(&json!({ "command": "/bin/sleep", "args": ["30"] }))
        .unwrap();
    let id = created["terminalId"].as_str().unwrap().to_string();
    let key = &*terminals as *const Terminals as usize;
    let pid = super::all_pids(key, &terminals.list)[0];
    assert!(pid > 0);

    // Synchronize `terminal/release` right after `t.kill()` and before `release_one` locks the seal,
    // while `release_all` concurrently seals and drains `list`.
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let b_rel = barrier.clone();
    let t_rel = terminals.clone();
    let id_rel = id.clone();
    let releaser = std::thread::spawn(move || {
        BEFORE_RELEASE_ONE.set(Some(Box::new(move || {
            b_rel.wait();
        })));
        t_rel.kill(&json!({ "terminalId": id_rel }), true).unwrap();
    });

    let b_seal = barrier.clone();
    let t_seal = terminals.clone();
    let sealer = std::thread::spawn(move || {
        b_seal.wait();
        t_seal.release_all();
    });

    releaser.join().unwrap();
    sealer.join().unwrap();

    let after_pids = super::all_pids(key, &terminals.list);
    assert!(
        after_pids.contains(&pid),
        "overlapping terminal/release and release_all must never drop PID: {after_pids:?}"
    );
    for _ in 0..200 {
        if crate::holder::local::group_live(pid as i32) == Some(false) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        crate::holder::local::group_live(pid as i32),
        Some(false),
        "terminal process group must exit cleanly after overlapping release and seal"
    );
}
