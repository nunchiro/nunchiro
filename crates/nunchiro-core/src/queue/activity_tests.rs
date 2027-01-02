use super::*;

/// Output keeps a session's activity exact in memory, but queue.json gets a timestamp checkpoint at most every
/// ten seconds: each save rewrites the whole store with two full syncs under the registry lock, and a key typed
/// into any terminal waited behind it.
#[test]
fn output_checkpoints_activity_at_most_every_ten_seconds() {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-activity-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Claude, 1).unwrap();
    let saved = || fs::read_to_string(home.join("queue.json")).unwrap();
    let t0 = now_ms() + 60_000;
    q.activity("s", t0).unwrap();
    let first = saved();
    q.activity("s", t0 + 5_000).unwrap();
    assert_eq!(
        q.attention("s").last_activity,
        t0 + 5_000,
        "exact in memory"
    );
    assert_eq!(saved(), first, "no save within the checkpoint");
    q.activity("s", t0 + 10_000).unwrap();
    assert_ne!(saved(), first, "checkpointed after it");
    fs::remove_dir_all(home).unwrap();
}

/// Each session had its own ten seconds, so many busy sessions wrote the whole store many times in them.
#[test]
fn one_checkpoint_saves_the_exact_times_of_all_sessions() {
    use std::os::unix::fs::PermissionsExt;
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-checkpoint-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    let t0 = now_ms() + 60_000;
    let ids: Vec<String> = (0..5).map(|n| format!("s{n}")).collect();
    for id in &ids {
        q.register(id, AgentKind::Claude, t0).unwrap();
    }
    let on_disk = || {
        let disk: Value =
            serde_json::from_slice(&fs::read(home.join("queue.json")).unwrap()).unwrap();
        ids.iter()
            .map(|id| {
                disk["sessions"][id]["attention"]["last_activity"]
                    .as_u64()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    // Every session prints once a second, each at its own moment.
    let print = |q: &mut Queue, from: u64, to: u64| {
        let before = q.revision();
        for second in from..to {
            for (n, id) in ids.iter().enumerate() {
                q.activity(id, t0 + second * 1_000 + n as u64).unwrap();
            }
        }
        q.revision() - before
    };
    assert_eq!(print(&mut q, 1, 10), 0, "nothing is due yet");
    assert_eq!(print(&mut q, 10, 19), 1, "one save for all sessions");
    let first = vec![t0 + 10_000, t0 + 9_001, t0 + 9_002, t0 + 9_003, t0 + 9_004];
    assert_eq!(on_disk(), first, "the exact time of each session");

    // A failed save leaves the store as it was, and the next output tries again.
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let failed = q.activity("s0", t0 + 20_000);
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(failed.is_err());
    let sessions = q.disk.sessions.values();
    let kept: Vec<u64> = sessions.map(|s| s.attention.last_activity).collect();
    assert_eq!(kept, first, "no unsaved time in the store");
    assert_eq!(q.attention("s1").last_activity, t0 + 18_001, "still exact");
    q.activity("s0", t0 + 20_001).unwrap();
    assert_eq!(on_disk()[..2], [t0 + 20_001, t0 + 18_001]);

    // A stale row does not wait for the checkpoint.
    q.disk.sessions.get_mut("s1").unwrap().attention.stale = true;
    let before = q.revision();
    q.activity("s1", t0 + 20_002).unwrap();
    assert!(!q.attention("s1").stale);
    assert_eq!(q.revision() - before, 1);
    fs::remove_dir_all(home).unwrap();
}

fn shared_checkpoint(name: &str, t0: u64) -> (PathBuf, Queue) {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-{name}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    for id in ["busy", "failed", "quiet"] {
        q.register(id, AgentKind::Claude, t0).unwrap();
    }
    (home, q)
}
/// What the next core reads of a session: its activity time, its stale flag and its number of stale items.
fn reopened(home: &Path, id: &str) -> (u64, bool, usize) {
    let q = Queue::open(home).unwrap();
    let items = q.items_of(id);
    let stale = items.iter().filter(|i| i.kind == Kind::Stale).count();
    let a = q.attention(id);
    (a.last_activity, a.stale, stale)
}

#[test]
fn a_late_output_is_saved_also_just_after_the_checkpoint_of_another_session() {
    let t0 = now_ms() + 60_000;
    let (home, mut q) = shared_checkpoint("late-output", t0);
    q.activity("busy", t0 + 60_000).unwrap();
    q.activity("quiet", t0 + 61_000).unwrap();
    assert_eq!(reopened(&home, "quiet"), (t0 + 61_000, false, 0));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_shared_checkpoint_clears_a_stale_mark_only_together_with_the_later_time() {
    use std::os::unix::fs::PermissionsExt;
    let t0 = now_ms() + 60_000;
    let (home, mut q) = shared_checkpoint("stale-mark", t0);
    let turns = BTreeSet::from(["failed".to_string(), "quiet".to_string()]);
    for id in &turns {
        q.observe(id, "UserPromptSubmit", &json!({}), "hook", t0 + 1_000)
            .unwrap();
    }
    q.activity("quiet", t0 + 2_000).unwrap();
    q.tick(t0 + 40_000, 30_000, &turns).unwrap();
    assert_eq!(reopened(&home, "failed"), (t0 + 1_000, true, 1));
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let cleared = q.activity("failed", t0 + 41_000);
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(cleared.is_err() && q.attention("failed").stale);
    q.activity("busy", t0 + 42_000).unwrap();
    assert_eq!(reopened(&home, "failed"), (t0 + 41_000, false, 0));
    let quiet = (t0 + 2_000, true, 1);
    assert_eq!(reopened(&home, "quiet"), quiet, "no output after its mark");
    fs::remove_dir_all(home).unwrap();
}
