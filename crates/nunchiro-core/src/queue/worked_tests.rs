//! Working time: a turn without the time that it waited.
use super::*;
use crate::api::AgentKind;
use crate::queue::Kind;
use serde_json::json;

fn queue(tag: &str) -> (tempfile::TempDir, Queue) {
    let home = tempfile::Builder::new().prefix(tag).tempdir().unwrap();
    let mut q = Queue::open(home.path()).unwrap();
    q.register("s", AgentKind::Codex, 1).unwrap();
    (home, q)
}

fn hook(q: &mut Queue, event: &str, at: u64) {
    let p = json!({"turn_id": "t1"});
    q.observe("s", event, &p, "hook", at).unwrap();
}

#[test]
fn time_that_waits_for_the_user_is_not_working_time() {
    let (_home, mut q) = queue("worked-permission");
    hook(&mut q, "UserPromptSubmit", 100);
    q.acp_ask("s", Kind::Permission, "Run the tests".into())
        .unwrap();
    // The card came by the clock of this Mac; the test sets its own times.
    let s = q.disk.sessions.get_mut("s").unwrap();
    let card = std::mem::take(&mut s.items);
    s.worked = Default::default();
    set_waiting(s, 150);
    s.items = card.clone();
    set_waiting(s, 200);
    set_waiting(s, 300);
    s.items.clear();
    set_waiting(s, 600);
    s.items = card;
    set_waiting(s, 900);
    hook(&mut q, "Stop", 1000);
    assert_eq!(q.take_worked(), [("s".to_string(), 400)]);
    assert!(q.take_worked().is_empty(), "each turn is told once");
}

#[test]
fn time_in_an_ask_that_waits_is_not_working_time() {
    let (_home, mut q) = queue("worked-ask");
    q.asked("s", 5_000);
    hook(&mut q, "UserPromptSubmit", 100);
    q.asked("s", 300);
    q.asked("s", 200);
    hook(&mut q, "Stop", 1000);
    assert_eq!(q.take_worked(), [("s".to_string(), 400)]);
}

#[test]
fn wait_that_is_too_long_to_add_leaves_no_work() {
    let (_home, mut q) = queue("worked-full");
    hook(&mut q, "UserPromptSubmit", 100);
    q.asked("s", 300);
    q.asked("s", u64::MAX);
    hook(&mut q, "Stop", 1000);
    assert_eq!(q.take_worked(), [("s".to_string(), 0)]);
}

#[test]
fn turn_that_ended_before_a_restart_is_told_after_it() {
    let (home, mut q) = queue("worked-restart");
    hook(&mut q, "UserPromptSubmit", 100);
    hook(&mut q, "Stop", 1000);
    drop(q);
    let mut q = Queue::open(home.path()).unwrap();
    assert_eq!(q.take_worked(), [("s".to_string(), 900)]);
}

/// An account move and a stop end a session in the middle of its turn.
#[test]
fn turn_that_a_close_cuts_off_is_told() {
    let (_home, mut q) = queue("worked-cut");
    hook(&mut q, "UserPromptSubmit", 100);
    q.disk
        .sessions
        .get_mut("s")
        .unwrap()
        .attention
        .last_activity = 700;
    q.activity.insert("s".into(), 900);
    q.close("s", false).unwrap();
    // Until its last output, not until this close.
    assert_eq!(q.take_worked(), [("s".to_string(), 800)]);
    q.close("s", false).unwrap();
    assert!(q.take_worked().is_empty(), "no turn was open any more");
}

/// The next prompt ends a held turn at its Stop; the tick and a close must not add the idle time.
#[test]
fn idle_time_after_a_held_stop_is_not_work() {
    let held = |tag| {
        let (home, mut q) = queue(tag);
        hook(&mut q, "UserPromptSubmit", 100);
        let p = json!({"turn_id": "t1", "background_tasks": [{"id": "b1", "status": "running"}]});
        q.observe("s", "Stop", &p, "hook", 1000).unwrap();
        (home, q)
    };
    let (_home, mut q) = held("worked-held");
    let live = std::collections::BTreeSet::from(["s".to_string()]);
    let later = 1000 + crate::queue::HELD_STOP_MS;
    q.tick(later, 600_000, &live).unwrap();
    assert_eq!(q.take_worked(), [("s".to_string(), 900)]);
    let (_home, mut q) = held("worked-held-close");
    q.activity.insert("s".into(), later);
    q.close("s", false).unwrap();
    assert_eq!(q.take_worked(), [("s".to_string(), 900)]);
}

/// The real way of a card: it opens and closes inside a turn.
#[test]
fn open_card_stops_the_clock_of_its_turn() {
    let (_home, mut q) = queue("worked-card");
    let began = std::time::Instant::now();
    q.acp_turn("s", true).unwrap();
    let card = q.acp_ask("s", Kind::Permission, "Run".into()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(60));
    q.remove(&card).unwrap();
    q.acp_turn("s", false).unwrap();
    let all = began.elapsed().as_millis() as u64;
    let worked = q.take_worked();
    assert_eq!(worked.len(), 1);
    assert!(worked[0].1 + 55 <= all, "{worked:?} of {all}");
}
