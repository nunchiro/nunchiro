//! A turn copies no history: a snapshot holds the session's own send log, a save writes the rows from where they are,
//! and a hook event leaves the replayed ids where they are. Each grew with what was kept (256 rows a session, up to
//! 32,768 ids), on every look, save and hook, and the core's memory grew with those copies.
//! Copies are counted, not bytes: by the list a snapshot holds (the same one), and by how many allocations a step
//! makes with much kept against little kept.
use super::*;
use crate::delivery::{SEND_LOG_LIMIT, Send};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

/// The system allocator, counting the allocations of a thread while it asks (`allocations`). This test binary's only
/// allocator: every other thread and test passes straight through.
struct Counting;
thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}
fn count() {
    let _ = COUNT.try_with(|c| c.set(c.get().map(|n| n + 1)));
}
// SAFETY: every call is the system allocator's own, with the caller's arguments.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// How many allocations `work` made on this thread, and what it returned.
fn allocations<T>(work: impl FnOnce() -> T) -> (usize, T) {
    COUNT.with(|c| c.set(Some(0)));
    let out = work();
    (COUNT.with(|c| c.replace(None)).unwrap(), out)
}
/// The most allocations a step may make with a full history over what it makes with an empty one: fewer than one per
/// four rows, where a copy made several per row.
const SLACK: usize = SEND_LOG_LIMIT / 4;

fn row(n: usize) -> Send {
    Send {
        id: format!("s{n}"),
        sender: "user".into(),
        at: n as u64,
        completion_seq: 0,
        last_activity: 0,
        content: format!("line {n}"),
        keys: vec![],
        submit: true,
        status: "delivered".into(),
        settle: None,
        remote: None,
        replaced: None,
    }
}
fn queued_row(n: usize) -> Send {
    Send {
        status: "queued".into(),
        ..row(n)
    }
}

/// A snapshot holds the session's own send log: an `agent get` or a window's look copies no row of it, also while a
/// send is queued.
#[test]
fn a_snapshot_shares_the_send_log() {
    let (mut core, home, target, _) = two_shells("copy-snap");
    core.entry(&target).unwrap().meta.send_log = (0..SEND_LOG_LIMIT).map(row).collect();
    let own = core.entries[&target].meta.send_log.as_ptr();
    let shown = core.snapshot_session(&core.entries[&target].meta);
    assert_eq!(shown.send_log.len(), SEND_LOG_LIMIT);
    assert!(
        std::ptr::eq(shown.send_log.as_ptr(), own),
        "the snapshot holds a copy of the send log's rows"
    );
    drop(shown);
    let looks = |core: &mut Sessions, rows: usize| {
        let meta = &mut core.entry(&target).unwrap().meta;
        meta.send_log = (0..rows).map(row).collect();
        meta.send_queue = vec![queued_row(rows)];
        let meta = meta.clone();
        allocations(|| core.snapshot_session(&meta)).0
    };
    let (empty, full) = (looks(&mut core, 0), looks(&mut core, SEND_LOG_LIMIT));
    assert!(
        full <= empty + SLACK,
        "a snapshot with a send queued made {full} allocations with a full log, {empty} with an empty one"
    );
    finish(core, home);
}

/// What a snapshot shows is as it was: the log and the queue's rows in time order, the newest `SEND_LOG_LIMIT`, to a
/// reader in this process and as JSON. The session's own log keeps its order, and a later change to it does not
/// reach a snapshot already taken.
#[test]
fn a_snapshot_shows_the_log_and_the_queue_in_time_order() {
    let (mut core, home, target, _) = two_shells("copy-view");
    // Rows that ended out of time order, and two queued rows: one older than every row of the log, one newer.
    let mut log: Vec<Send> = (10..10 + SEND_LOG_LIMIT).map(row).collect();
    log.swap(3, 200);
    let queue = vec![queued_row(5), queued_row(999)];
    let meta = &mut core.entry(&target).unwrap().meta;
    meta.send_log = log.iter().cloned().collect();
    meta.send_queue = queue.clone();
    let mut want = log.clone();
    want.extend(queue);
    want.sort_by_key(|s| s.at);
    want.drain(..want.len() - SEND_LOG_LIMIT);
    let shown = core.snapshot_session(&core.entries[&target].meta);
    assert_eq!(
        serde_json::to_value(&shown.send_log).unwrap(),
        serde_json::Value::Array(as_json(&want))
    );
    assert_eq!(as_json(&shown.send_log), as_json(&want));
    assert_eq!(
        as_json(&core.entries[&target].meta.send_log),
        as_json(&log),
        "the session's own log is as it was"
    );
    core.entry(&target).unwrap().meta.send_log.clear();
    assert_eq!(as_json(&shown.send_log), as_json(&want));
    // With nothing queued and the rows in time order, the snapshot's JSON is the log's.
    let meta = &mut core.entry(&target).unwrap().meta;
    meta.send_queue.clear();
    meta.send_log = (0..3).map(row).collect();
    let shown = core.snapshot_session(&core.entries[&target].meta);
    assert_eq!(
        serde_json::to_value(&shown.send_log).unwrap(),
        serde_json::Value::Array(as_json(&(0..3).map(row).collect::<Vec<_>>()))
    );
    finish(core, home);
}

/// A full send log's list holds room for the limit's rows, not for twice that: every send that ends makes room
/// first. The rows kept are the newest, as before.
#[test]
fn a_full_send_log_holds_room_for_its_limit() {
    let (mut core, home, target, _) = two_shells("copy-room");
    let meta = &mut core.entry(&target).unwrap().meta;
    // A log read from a store has room for the rows it held; the next ones grow it.
    meta.send_log = (0..100).map(row).collect();
    for n in 100..400 {
        retire_send(meta, &mut BTreeMap::new(), queued_row(n), "delivered");
        assert!(
            meta.send_log.capacity() <= SEND_LOG_LIMIT,
            "after {n} sends the log holds room for {} rows, {SEND_LOG_LIMIT} are kept",
            meta.send_log.capacity()
        );
    }
    assert_eq!(
        as_json(&meta.send_log),
        as_json(&(400 - SEND_LOG_LIMIT..400).map(row).collect::<Vec<_>>())
    );
    finish(core, home);
}

/// A save writes the rows from where they are: with a full send log it makes about as many allocations as with an
/// empty one (it cloned every session and its log, and built the whole file in memory).
#[test]
fn a_save_copies_no_send_log() {
    let (mut core, home, target, _) = two_shells("copy-save");
    let saves = |core: &mut Sessions, rows: usize| {
        core.entry(&target).unwrap().meta.send_log = (0..rows).map(row).collect();
        core.save().unwrap(); // the first save of a state may do work a later one does not
        allocations(|| core.save().unwrap()).0
    };
    let (empty, full) = (saves(&mut core, 0), saves(&mut core, SEND_LOG_LIMIT));
    assert!(
        full <= empty + SLACK,
        "a save made {full} allocations with a full send log, {empty} with an empty one"
    );
    // The file holds every row.
    let saved = crate::store::load_live(&home).unwrap().0;
    let saved = saved.iter().find(|s| s.id == target).unwrap();
    assert_eq!(
        as_json(&saved.send_log),
        as_json(&(0..SEND_LOG_LIMIT).map(row).collect::<Vec<_>>())
    );
    finish(core, home);
}

/// A hook event leaves the replayed ids where they are: with 3,000 of them it makes about as many allocations as
/// with a few (`Queue::change` cloned the whole store, every id with it, before each event).
#[test]
fn a_hook_event_copies_no_replayed_ids() {
    use crate::queue::{Queue, journal};
    let home = scratch("copy-seen");
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Claude, 1).unwrap();
    // One time for every event, so after the first nothing but the ids changes and no event is saved.
    let created = crate::queue::now_ms();
    let hook = |q: &mut Queue| {
        let event = journal::Event {
            version: 1,
            event_id: crate::store::new_id().unwrap(),
            session_id: "s".into(),
            event: "Notification".into(),
            payload: serde_json::json!({}),
            created,
        };
        allocations(|| q.replay(&event).unwrap()).0
    };
    hook(&mut q);
    let few = hook(&mut q);
    for _ in 0..3000 {
        hook(&mut q);
    }
    let many = hook(&mut q);
    assert!(
        many <= few + SLACK,
        "a hook event made {many} allocations with 3,000 replayed ids, {few} with two"
    );
    fs::remove_dir_all(home).ok();
}
