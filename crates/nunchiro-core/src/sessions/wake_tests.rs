//! Stale parent-wake cancellation tests: queued wake provenance, eager 1-tick cancellation while a
//! parent is busy, `row_gone` integration, and safety invariants for non-wake / attempting / joined rows.
use super::tests::{Fix, statuses};
use super::*;
use serde_json::json;

#[path = "wake_handed_tests.rs"]
mod handed;

fn busy_pair(name: &str) -> (Fix, String, String) {
    let (mut f, parent, child) = Fix::pair(name);
    f.core.queue.acp_turn(&parent, true).unwrap();
    (f, parent, child)
}

fn future_utc_limit_line(now_s: i64) -> String {
    let hour = ((now_s / 3600 + 2) % 24 + 24) % 24;
    let label = match hour {
        0 => "12am".to_string(),
        1..=11 => format!("{hour}am"),
        12 => "12pm".to_string(),
        h => format!("{}pm", h - 12),
    };
    format!("You've hit your limit · resets {label} (UTC)")
}

#[test]
fn stale_blocked_permission_wake_canceled_in_one_tick_while_parent_busy() {
    let (mut f, parent, child) = busy_pair("stale-perm");
    let item = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Permission, "run cargo test".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    let send_id = f.core.entries[&parent].meta.send_queue[0].id.clone();
    assert_eq!(
        f.core.entries[&parent].delivery.wake_keys.get(&send_id),
        Some(&(child.clone(), Reached::BlockedPermission, 0))
    );

    // Permission answered and child resumes working while parent stays busy.
    f.core.queue.remove(&item).unwrap();
    f.core.queue.acp_turn(&child, true).unwrap();
    f.core.wake_parents();

    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
    assert_eq!(
        statuses(&f, &parent),
        [("worker w1 blocked (permission)".into(), "canceled".into())]
    );
}

#[test]
fn stale_blocked_question_wake_canceled_in_one_tick_while_parent_busy() {
    let (mut f, parent, child) = busy_pair("stale-question");
    let item = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Question, "which option?".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    // Question answered and child resumes working while parent stays busy.
    f.core.queue.remove(&item).unwrap();
    f.core.queue.acp_turn(&child, true).unwrap();
    f.core.wake_parents();

    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
    assert_eq!(
        statuses(&f, &parent),
        [("worker w1 blocked (question)".into(), "canceled".into())]
    );
}

#[test]
fn stale_done_wake_canceled_on_reprompt_and_new_completion_seq() {
    let (mut f, parent, child) = busy_pair("stale-done");
    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    // Re-prompting the child starts a new turn; 1 tick cancels the stale Done wake.
    f.core.queue.acp_turn(&child, true).unwrap();
    f.core.wake_parents();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
    assert_eq!(
        statuses(&f, &parent),
        [(
            "worker w1 ended a turn (no report yet)".into(),
            "canceled".into()
        )]
    );

    // Finish turn 2 -> new Done wake queued at seq=2; advancing to seq=3 marks it stale in row_gone.
    f.core.queue.acp_turn(&child, false).unwrap();
    f.core.wake_parents();
    let row = f.core.entries[&parent].meta.send_queue[0].clone();
    assert!(!wake_stale(&f.core, &parent, &row));
    assert!(!f.core.row_gone(&parent, &row));

    f.finish_turn(&child);
    assert!(wake_stale(&f.core, &parent, &row));
    assert!(f.core.row_gone(&parent, &row));

    // Parent becomes idle before wake_parents runs: deliver() cancels the stale row via row_gone.
    f.core.queue.acp_turn(&parent, false).unwrap();
    f.finish_turn(&parent);
    f.core.deliver().unwrap();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
    assert!(
        f.core.entries[&parent]
            .meta
            .send_log
            .iter()
            .all(|s| s.status == "canceled"),
        "{:?}",
        statuses(&f, &parent)
    );
}

#[test]
fn stale_closed_child_wake_canceled_in_one_tick_while_parent_busy() {
    let (mut f, parent, child) = busy_pair("stale-closed");
    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    f.core
        .handle(SessionReq::Close { id: child.clone() }.into())
        .unwrap();
    f.core.wake_parents();

    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
    assert_eq!(
        statuses(&f, &parent),
        [(
            "worker w1 ended a turn (no report yet)".into(),
            "canceled".into()
        )]
    );
}

#[test]
fn closing_parent_clears_tracked_wake_keys() {
    let (mut f, parent, child) = busy_pair("parent-close-clears");
    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].delivery.wake_keys.len(), 1);

    f.core
        .handle(SessionReq::Close { id: parent.clone() }.into())
        .unwrap();
    assert!(
        f.core
            .entries
            .get(&parent)
            .is_none_or(|e| e.delivery.wake_keys.is_empty())
    );
}

#[test]
fn stale_quota_held_wake_canceled_when_resumed_while_parent_busy() {
    let (mut f, parent, child) = busy_pair("stale-quota");
    f.core.entries.get_mut(&child).unwrap().meta.kind = AgentKind::Claude;
    let now_s = queue::now_ms() as i64 / 1000;
    let limit_line = future_utc_limit_line(now_s);
    crate::usage::observe_limit(
        &f.home,
        &child,
        AgentKind::Claude,
        None,
        &limit_line,
        now_s,
        &|_| 0,
    );
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    let send_id = f.core.entries[&parent].meta.send_queue[0].id.clone();
    assert_eq!(
        f.core.entries[&parent].delivery.wake_keys.get(&send_id),
        Some(&(child.clone(), Reached::QuotaHeld, 0))
    );

    // Still quota held: preserved across ticks.
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    // Quota cleared and child resumes: canceled eagerly in 1 tick while parent stays busy.
    crate::usage::observe_limit(&f.home, &child, AgentKind::Claude, None, "", now_s, &|_| 0);
    f.core.queue.acp_turn(&child, true).unwrap();
    f.core.wake_parents();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
    assert_eq!(
        statuses(&f, &parent),
        [(
            "worker w1 reached its usage limit (quota held)".into(),
            "canceled".into()
        )]
    );
}

#[test]
fn terminal_exited_and_failed_wakes_preserved_while_parent_busy() {
    let (mut f, parent, w1) = busy_pair("keep-terminal");
    let w2 = f.session("w2", &f.home.join("w2"));
    f.core.grants.parents.insert(w2.clone(), parent.clone());
    f.core.entries.get_mut(&w1).unwrap().meta.state = SessionState::Failed;
    f.core.entries.get_mut(&w2).unwrap().meta.state = SessionState::Exited;

    f.core.wake_parents();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 2);
    assert_eq!(f.core.entries[&parent].delivery.wake_keys.len(), 2);
    for row in &f.core.entries[&parent].meta.send_queue {
        assert!(!wake_stale(&f.core, &parent, row));
        assert!(!f.core.row_gone(&parent, row));
    }

    // Closing one ended worker eagerly cancels only its wake; the other stays queued.
    f.core
        .handle(SessionReq::Close { id: w2.clone() }.into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w1 failed"
    );
}

#[test]
fn asks_lead_wake_preserved_when_raw_done_same_seq_and_canceled_when_working() {
    use crate::room::{By, Draft, Kind, Log};
    let (mut f, parent, child) = busy_pair("asks-lead-stale");
    f.core.entries.get_mut(&child).unwrap().meta.parent = Some(parent.clone());
    let log = Log::open(&f.core.home, &f.core.room_project(&child).unwrap());
    let ask = log
        .add(Draft {
            kind: Kind::Ask,
            from: child.clone(),
            to: parent.clone(),
            thread: Some(format!("q-{child}")),
            reply_to: None,
            body: "proceed with A or B?".into(),
            created_by: By::Agent,
            peers: false,
        })
        .unwrap();
    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    let row = f.core.entries[&parent].meta.send_queue[0].clone();
    assert_eq!(
        f.core.entries[&parent].delivery.wake_keys.get(&row.id),
        Some(&(child.clone(), Reached::AsksLead, 1))
    );

    // Child's raw state is (Done, 1) with the same completion_seq: must NOT be canceled.
    let snap = f.core.snapshot_session(&f.core.entries[&child].meta);
    assert_eq!(reached(&snap), Some(Reached::Done));
    assert_eq!(snap.completion_seq, 1);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert!(!wake_stale(&f.core, &parent, &row));
    assert!(!f.core.row_gone(&parent, &row));

    // Lead replies and child starts working: 1 tick eagerly cancels the AsksLead wake.
    log.add(Draft {
        kind: Kind::Reply,
        from: parent.clone(),
        to: child.clone(),
        thread: Some(format!("q-{child}")),
        reply_to: Some(ask.id),
        body: "use A".into(),
        created_by: By::Agent,
        peers: false,
    })
    .unwrap();
    f.core.queue.acp_turn(&child, true).unwrap();
    f.core.wake_parents();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
    assert!(f.core.entries[&parent].delivery.wake_keys.is_empty());
}

#[test]
fn wake_replace_preserved_while_parent_busy() {
    let (mut f, parent, child) = busy_pair("busy-replace");
    f.finish_turn(&child);
    f.core.wake_parents();
    let first_id = f.core.entries[&parent].meta.send_queue[0].id.clone();
    assert_eq!(
        f.core.entries[&parent].delivery.wake_keys.get(&first_id),
        Some(&(child.clone(), Reached::Done, 1))
    );

    f.finish_turn(&child);
    f.core.wake_parents();
    let queue = &f.core.entries[&parent].meta.send_queue;
    assert_eq!(queue.len(), 1);
    let second_id = queue[0].id.clone();
    assert_ne!(first_id, second_id);
    assert_eq!(
        f.core.entries[&parent].delivery.wake_keys.get(&second_id),
        Some(&(child.clone(), Reached::Done, 2))
    );
    assert!(
        !f.core.entries[&parent]
            .delivery
            .wake_keys
            .contains_key(&first_id)
    );
    assert_eq!(
        f.core.entries[&parent]
            .meta
            .send_log
            .iter()
            .filter(|s| s.status == "canceled")
            .count(),
        1
    );
}

#[test]
fn never_cancels_attempting_joined_core_memory_or_user_rows() {
    let (mut f, parent, child) = busy_pair("safety-invariants");
    let w2 = f.session("w2", &f.home.join("w2"));
    f.core.grants.parents.insert(w2.clone(), parent.clone());

    // Set up an open auto-advance task so `core_line` succeeds on `parent`.
    let ledger = crate::ledger::Ledger::open(&f.home);
    ledger
        .set_rule(&f.home, |p| {
            p.auto = true;
            Ok(())
        })
        .unwrap();
    let (task, _) = ledger.make(&f.home, None, "t", &[], false, 1).unwrap();
    ledger
        .seat_on(&task.id, &parent, "coord", None, 1, &|_| true)
        .unwrap();

    // Queue user prompt, memory_line, core_line, and two worker wakes on the busy parent.
    f.core
        .handle(
            SessionReq::AgentPrompt {
                id: parent.clone(),
                text: "owner prompt".into(),
            }
            .into(),
        )
        .unwrap();
    f.core.memory_line(&parent, "memory note".into()).unwrap();
    f.core.core_line(&parent, "core nudge".into()).unwrap();
    f.finish_turn(&child);
    f.finish_turn(&w2);
    f.core.wake_parents();

    let w1_row_id = f.core.entries[&parent]
        .meta
        .send_queue
        .iter()
        .find(|s| s.sender == child)
        .unwrap()
        .id
        .clone();
    let w2_row_id = f.core.entries[&parent]
        .meta
        .send_queue
        .iter()
        .find(|s| s.sender == w2)
        .unwrap()
        .id
        .clone();

    // Mark w1's wake as `attempting` and mark w2's wake as a `joined_rows` batch head.
    f.core
        .finish_send(&parent, &w1_row_id, "attempting")
        .unwrap();
    f.core
        .joined_rows
        .insert(w2_row_id.clone(), vec!["joined-child".into()]);

    // Close both workers so their wakes would be stale if unprotected.
    f.core
        .handle(SessionReq::Close { id: child.clone() }.into())
        .unwrap();
    f.core
        .handle(SessionReq::Close { id: w2.clone() }.into())
        .unwrap();
    f.core.wake_parents();

    // None of the 5 rows (user, memory, core, attempting wake, joined batch head) may be canceled.
    let ids: Vec<String> = f.core.entries[&parent]
        .meta
        .send_queue
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(ids.len(), 5, "{:?}", statuses(&f, &parent));
    assert!(ids.contains(&w1_row_id));
    assert!(ids.contains(&w2_row_id));
    for row in &f.core.entries[&parent].meta.send_queue {
        assert!(
            !wake_stale(&f.core, &parent, row),
            "row {row:?} flagged stale"
        );
    }
    let w2_row = f.core.entries[&parent]
        .meta
        .send_queue
        .iter()
        .find(|s| s.id == w2_row_id)
        .unwrap()
        .clone();
    assert!(!f.core.row_gone(&parent, &w2_row));
    assert!(f.core.entries[&parent].meta.send_log.is_empty());
}

#[test]
fn blocked_permission_resumed_then_blocked_again_same_seq_requeues_wake() {
    let (mut f, parent, child) = busy_pair("reblock-same-seq");
    let first = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Permission, "run step 1".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    // Permission answered and child resumes working: eager stale cancel drops the wake.
    f.core.queue.remove(&first).unwrap();
    f.core.queue.acp_turn(&child, true).unwrap();
    f.core.wake_parents();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());

    // Child blocks on another permission at the SAME completion_seq (0): wake must be re-queued.
    let _second = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Permission, "run step 2".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w1 blocked (permission)"
    );
}

#[test]
fn done_replaced_by_blocked_then_back_to_done_same_seq_requeues_done_wake() {
    let (mut f, parent, child) = busy_pair("done-blocked-done");
    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w1 ended a turn (no report yet)"
    );

    // Child enters BlockedPermission at the SAME completion_seq (1): replaces the queued Done wake.
    let perm = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Permission, "allow edit".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w1 blocked (permission)"
    );

    // Permission resolved and child returns to Done at the SAME completion_seq (1): Done wake must re-queue.
    f.core.queue.remove(&perm).unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w1 ended a turn (no report yet)"
    );
}

#[test]
fn deliver_row_gone_cancel_untells_wake_so_same_seq_reblock_requeues() {
    let (mut f, parent, w1) = busy_pair("deliver-row-gone-untell");
    let w2 = f.session("w2", &f.home.join("w2"));
    f.core.grants.parents.insert(w2.clone(), parent.clone());

    // Path 1: head row canceled via deliver() -> row_gone (deliver.rs head check).
    let p1 = f
        .core
        .queue
        .acp_ask(&w1, queue::Kind::Permission, "w1 step 1".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    f.core.queue.remove(&p1).unwrap();
    f.core.queue.acp_turn(&w1, true).unwrap();
    // Parent becomes idle and deliver() runs BEFORE wake_parents(): cancels w1's head wake via row_gone.
    f.core.queue.acp_turn(&parent, false).unwrap();
    f.finish_turn(&parent);
    f.core.deliver().unwrap();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());

    // Parent is busy again and w1 re-blocks at the SAME completion_seq (0): wake must re-queue.
    f.core.queue.acp_turn(&parent, true).unwrap();
    let _p2 = f
        .core
        .queue
        .acp_ask(&w1, queue::Kind::Permission, "w1 step 2".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w1 blocked (permission)"
    );

    // Path 2: secondary row canceled via deliver() -> row_gone in the batching `rest` loop.
    let w2_p1 = f
        .core
        .queue
        .acp_ask(&w2, queue::Kind::Permission, "w2 step 1".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 2);

    // w1 remains blocked (head row delivered), while w2 resumes working (rest row canceled via row_gone).
    f.core.queue.remove(&w2_p1).unwrap();
    f.core.queue.acp_turn(&w2, true).unwrap();
    f.core.queue.acp_turn(&parent, false).unwrap();
    f.finish_turn(&parent);
    f.core.deliver().unwrap();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());

    // Parent is busy again and w2 re-blocks at the SAME completion_seq (0): wake must re-queue.
    f.core.queue.acp_turn(&parent, true).unwrap();
    let _w2_p2 = f
        .core
        .queue
        .acp_ask(&w2, queue::Kind::Permission, "w2 step 2".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    assert_eq!(
        f.core.entries[&parent].meta.send_queue[0].content,
        "worker w2 blocked (permission)"
    );
}

#[test]
fn manual_cancel_does_not_requeue_wake() {
    let (mut f, parent, child) = busy_pair("manual-cancel-no-requeue");
    let _perm = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Permission, "run cmd".into())
        .unwrap();
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    let send_id = f.core.entries[&parent].meta.send_queue[0].id.clone();

    // Owner manually cancels the queued wake: must NOT untell wakes or re-queue on the next tick.
    f.core
        .handle(
            ChatReq::CancelSend {
                id: parent.clone(),
                send: send_id,
            }
            .into(),
        )
        .unwrap();
    f.core.wake_parents();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
}

#[test]
fn requeued_single_wake_after_dropped_enter_is_cancelable_and_replaceable() {
    let (mut f, parent, child) = busy_pair("requeued-empty-joined");
    let perm = f
        .core
        .queue
        .acp_ask(&child, queue::Kind::Permission, "run cmd".into())
        .unwrap();
    f.core.wake_parents();
    let first_id = f.core.entries[&parent].meta.send_queue[0].id.clone();

    // Simulate deliver() inserting an empty joined_rows entry for a single wake that was re-queued
    // after a dropped Enter.
    f.core.joined_rows.insert(first_id.clone(), Vec::new());

    // Newer wake must still replace the re-queued single wake.
    f.core.queue.remove(&perm).unwrap();
    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);
    let second_id = f.core.entries[&parent].meta.send_queue[0].id.clone();
    assert_ne!(first_id, second_id);

    // Empty joined_rows entry on the new single wake must also remain eligible for stale/gone cancel.
    f.core.joined_rows.insert(second_id.clone(), Vec::new());
    f.core.queue.acp_turn(&child, true).unwrap();
    let row = f.core.entries[&parent].meta.send_queue[0].clone();
    assert!(wake_stale(&f.core, &parent, &row));
    assert!(f.core.row_gone(&parent, &row));
    f.core.wake_parents();
    assert!(f.core.entries[&parent].meta.send_queue.is_empty());
}

#[test]
fn closed_task_with_open_worker_keeps_canceled_wake_suppressed() {
    let (mut f, parent, child) = busy_pair("closed-task-open-worker");
    let ledger = crate::ledger::Ledger::open(&f.home);
    let (task, _) = ledger
        .make(&f.home, Some("lead"), "work", &[], false, 1)
        .unwrap();
    ledger
        .seat_on(&task.id, &child, "w1", None, 1, &|_| true)
        .unwrap();

    f.finish_turn(&child);
    f.core.wake_parents();
    assert_eq!(f.core.entries[&parent].meta.send_queue.len(), 1);

    // Close only the task, leaving the worker session open in Done.
    ledger.close(&task.id, "done", queue::now_ms()).unwrap();
    assert!(f.core.wake_gone(&child));

    // Parent becomes idle: deliver() cancels via row_gone/wake_gone, and wake_parents() must not
    // re-queue or deliver the suppressed Done wake.
    f.core.queue.acp_turn(&parent, false).unwrap();
    f.finish_turn(&parent);
    f.core.deliver().unwrap();
    f.core.wake_parents();

    let expected = [(
        "worker w1 ended a turn (no report yet)".to_string(),
        "canceled".to_string(),
    )];
    assert!(
        f.core.entries[&parent].meta.send_queue.is_empty(),
        "{:?}",
        statuses(&f, &parent)
    );
    assert_eq!(statuses(&f, &parent), expected);

    // Second pass must remain unchanged.
    f.core.deliver().unwrap();
    f.core.wake_parents();
    assert!(
        f.core.entries[&parent].meta.send_queue.is_empty(),
        "{:?}",
        statuses(&f, &parent)
    );
    assert_eq!(statuses(&f, &parent), expected);
}

// The words of a worker's last message on its "ended a turn" line. They belong to one turn number: the record that
// ends the turn (the Stop hook or a transcript record) brings them, and nothing else does.

const PLAIN: &str = "worker w1 ended a turn (no report yet)";

/// `Fix::pair` with a worker whose turns end by hooks and transcript records, and which read nothing outside.
fn agent_pair(name: &str, kind: AgentKind) -> (Fix, String, String) {
    let (mut f, parent, child) = Fix::pair(name);
    f.core.entries.get_mut(&child).unwrap().meta.kind = kind;
    f.core.queue.set_kind(&child, kind);
    (f, parent, child)
}
fn hook(f: &mut Fix, id: &str, event: &str, payload: serde_json::Value) {
    f.core
        .handle(
            SessionReq::Hook {
                id: id.into(),
                event: event.into(),
                payload,
            }
            .into(),
        )
        .unwrap();
}
/// One whole turn by hooks, which ends with `text`.
fn say(f: &mut Fix, id: &str, text: &str) {
    hook(f, id, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(f, id, "Stop", json!({"last_assistant_message": text}));
}
/// One transcript batch, as the observer reads it.
fn read(f: &mut Fix, id: &str, records: Vec<serde_json::Value>) {
    let (key, offset) = f.core.queue.transcript_cursor(id);
    let job = waiting::TranscriptJob {
        session: f.core.entries[id].meta.clone(),
        path: None,
        key,
        offset,
        discarding: false,
    };
    let batch = waiting::transcript::Batch {
        key: "fixture:1:1".into(),
        end: offset + 1,
        records,
        skipped: 0,
        discarding: false,
    };
    f.core.apply_transcript(job, None, Ok(Some(batch))).unwrap();
}
/// The newest line the parent got.
fn told(f: &mut Fix, parent: &str) -> String {
    f.core.wake_parents();
    statuses(f, parent).pop().expect("a wake line").0
}
/// The line for a turn that ends with `text`.
fn line_for(name: &str, text: &str) -> String {
    let (mut f, parent, child) = agent_pair(name, AgentKind::Claude);
    say(&mut f, &child, text);
    told(&mut f, &parent)
}

#[test]
fn wake_on_done_carries_the_last_message() {
    assert_eq!(
        line_for("said-hook", "All tests pass.\n\nDetails follow."),
        "worker w1 ended a turn; last message: \"All tests pass.\""
    );
}

#[test]
fn wake_on_done_carries_the_last_message_of_the_transcript() {
    let (mut f, parent, child) = agent_pair("said-records", AgentKind::Claude);
    let end = end_record(Some("m1"), Some("All tests pass.\nDetails follow."));
    read(&mut f, &child, vec![prompt_record(), end]);
    let line = "worker w1 ended a turn; last message: \"All tests pass.\"";
    assert_eq!(told(&mut f, &parent), line);
    // The same turn's Stop hook comes after it: no second line.
    hook(
        &mut f,
        &child,
        "Stop",
        json!({"last_assistant_message": "All tests pass."}),
    );
    assert_eq!(told(&mut f, &parent), line);
    assert_eq!(statuses(&f, &parent).len(), 1);
}

/// The Stop hook of turn 1 arrives after the prompt of turn 2, which ends with no words: turn 1's are not told again.
#[test]
fn a_late_hook_brings_no_old_text() {
    let (mut f, parent, child) = agent_pair("said-late", AgentKind::Claude);
    say(&mut f, &child, "first answer");
    assert_eq!(
        told(&mut f, &parent),
        "worker w1 ended a turn; last message: \"first answer\""
    );
    let earlier = queue::now_ms() - 1;
    hook(&mut f, &child, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &mut f,
        &child,
        "Stop",
        json!({"last_assistant_message": "first answer", "nunchiro_created": earlier,
            "nunchiro_event_id": store::new_id().unwrap()}),
    );
    assert!(f.core.queue.attention(&child).working, "turn 2 goes on");
    f.core.queue.acp_turn(&child, false).unwrap();
    assert_eq!(told(&mut f, &parent), PLAIN);
}

/// A Stop held for a background task has words, but the task's end ends the turn: neither its words nor the held ones.
#[test]
fn a_background_end_has_no_text() {
    let (mut f, parent, child) = agent_pair("said-held", AgentKind::Claude);
    hook(&mut f, &child, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &mut f,
        &child,
        "Stop",
        json!({"last_assistant_message": "Started it.",
            "background_tasks": [{"id": "a1", "status": "running"}]}),
    );
    f.core.wake_parents();
    assert!(statuses(&f, &parent).is_empty(), "the turn is held");
    hook(
        &mut f,
        &child,
        "SubagentStop",
        json!({"agent_id": "a1", "last_assistant_message": "inner words"}),
    );
    assert_eq!(f.core.queue.attention(&child).completion_seq, 1);
    assert_eq!(told(&mut f, &parent), PLAIN);
}

/// Text of a worker that read outside content reaches only a lead that already carries as much.
#[test]
fn a_marked_workers_text_waits_for_a_lead_with_the_mark() {
    use crate::team::{Source, mark_outside};
    let text = "worker w1 ended a turn; last message (after reading: web): \"Found it.\"";
    let held = "worker w1 ended a turn (no report yet; after reading: web)";
    for (n, (lead, line)) in [
        (None, held),
        (Some(Source::Tool), held),
        (Some(Source::Web), text),
        (Some(Source::Mail), text),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut f, parent, child) = agent_pair(&format!("said-mark-{n}"), AgentKind::Claude);
        mark_outside(&f.core.home, &child, Source::Web).unwrap();
        if let Some(source) = lead {
            mark_outside(&f.core.home, &parent, source).unwrap();
        }
        say(&mut f, &child, "Found it.");
        assert_eq!(told(&mut f, &parent), line, "{lead:?}");
    }
}

/// The core does not see what a Codex worker reads, so its words count as a tool's.
#[test]
fn a_codex_workers_text_counts_as_a_tools() {
    let (mut f, parent, child) = agent_pair("said-codex", AgentKind::Codex);
    let event =
        |p: serde_json::Value| json!({"type": "event_msg", "timestamp": ENDED, "payload": p});
    let start = event(json!({"type": "task_started", "turn_id": "t1"}));
    let end =
        event(json!({"type": "task_complete", "turn_id": "t1", "last_agent_message": "Done."}));
    read(&mut f, &child, vec![start, end]);
    assert_eq!(
        told(&mut f, &parent),
        "worker w1 ended a turn (no report yet; after reading: a tool)"
    );
}

/// The mask runs before each cut: a secret that crosses one is not shown in part.
#[test]
fn a_secret_over_a_cut_is_not_shown() {
    let secret = "k7Qz".repeat(8);
    let token = ["ghp", "a8Kd03mXq71ZpLw55TnRb92V"].join("_");
    crate::logs::register(&secret, "wake-test");
    let starred = "w8*Rt".repeat(6); // only the text as written has it
    crate::logs::register(&starred, "wake-test");
    let shown = [
        line_for(
            "said-secret-200",
            &format!("{} {secret} end", "x".repeat(185)),
        ),
        line_for(
            "said-secret-4096",
            &format!("Ready.\n{}{secret} end", "a ".repeat(2040)),
        ),
        line_for(
            "said-secret-long",
            &format!("{}{secret} end", "a ".repeat(2040)),
        ),
        line_for(
            "said-secret-hidden",
            &format!("Key {}\u{200b}{}", &secret[..9], &secret[9..]),
        ),
        line_for(
            "said-secret-tail",
            &format!("{token}\u{202e}cYe64HsUfJgQ ok"),
        ),
        line_for("said-secret-soft", &format!("{token}\u{ad}cYe64HsUfJgQ ok")),
        line_for("said-secret-tab", &format!("{token}\tcYe64HsUfJgQ ok")),
        line_for("said-secret-star", &format!("Ready.\nKey {starred}")),
    ];
    crate::logs::unregister(&secret);
    crate::logs::unregister(&starred);
    assert!(shown.iter().all(|l| l == PLAIN), "{shown:?}");
}

/// The first line with words, in any alphabet; nothing in it closes the quotes.
#[test]
fn the_first_line_with_words_is_quoted() {
    for (n, (text, said)) in [
        (
            "He said \"ship it\" and \u{201c}go\u{201d}",
            "He said 'ship it' and 'go'",
        ),
        ("\n\n## 완료했습니다\nmore", "완료했습니다"),
        ("#12 is merged", "#12 is merged"),
        ("# **Done:** `__init__` *works*", "Done: __init__ works"),
        ("see https://a.b:80/x@y", "see https://a.b:80/x@y"),
        ("---\rГотово.\rmore", "Готово."),
        ("```rust\nfn main() {}\n```", "fn main() {}"),
        ("ok\u{202e}\u{1b}[2J\u{7} fi\u{ad}ne", "ok[2J fine"),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            line_for(&format!("said-words-{n}"), text),
            format!("worker w1 ended a turn; last message: \"{said}\"")
        );
    }
    let long = line_for("said-words-long", &"가".repeat(400));
    assert_eq!(long.matches('가').count(), 200);
    for (n, text) in ["", " \n\n", "---\n…"].into_iter().enumerate() {
        assert_eq!(line_for(&format!("said-words-none-{n}"), text), PLAIN);
    }
}

/// A resumed run takes over the turn count of the run it continues, but not its words.
#[test]
fn a_resumed_run_has_no_old_text() {
    let (mut f, _, child) = agent_pair("said-resume", AgentKind::Claude);
    say(&mut f, &child, "old answer");
    assert_eq!(f.core.queue.said(&child, 1), Some("old answer"));
    f.core.queue.prepare_resume(&child, "resumed1").unwrap();
    assert_eq!(f.core.queue.attention("resumed1").completion_seq, 1);
    assert_eq!(f.core.queue.said("resumed1", 1), None);
    // The transcript that it goes on with is read from its start: the old turn ends once more, with no words.
    let old = [prompt_record(), end_record(Some("m1"), Some("old answer"))];
    let (key, now) = ("fixture:2:2".to_string(), queue::now_ms());
    f.core
        .queue
        .transcript("resumed1", key, 2, &old, now)
        .unwrap();
    assert_eq!(f.core.queue.attention("resumed1").completion_seq, 2);
    assert_eq!(f.core.queue.said("resumed1", 2), None);
}

/// A signal of the turn is told instead of the last message.
#[test]
fn a_signal_wins_over_the_last_message() {
    let (mut f, parent, child) = agent_pair("said-signal", AgentKind::Claude);
    let ledger = crate::ledger::Ledger::open(&f.home);
    let (task, _) = ledger
        .make(&f.home, Some("lead"), "tax", &[], false, 1)
        .unwrap();
    ledger
        .seat_with_write(&task.id, &child, "w1", None, 1, &|_| true, true, None)
        .unwrap();
    let at = queue::now_ms() + 60_000;
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_signal(crate::ledger::Signal::new(
                &child,
                crate::ledger::SignalOutcome::Done,
                None,
                "all green",
                at,
            ));
            Ok(true)
        })
        .unwrap();
    say(&mut f, &child, "Other words.");
    assert_eq!(
        told(&mut f, &parent),
        "worker w1 done; signal: \"done: all green\""
    );
}

/// When the records of the fixtures were written: long before the test reads them, as in a batch that is read late.
const ASKED: &str = "2026-01-01T00:00:01.000Z";
const ENDED: &str = "2026-01-01T00:00:02.000Z";

/// A Claude record that ends a turn. Claude writes one message as several: its thinking first, then its text.
fn end_record(message: Option<&str>, text: Option<&str>) -> serde_json::Value {
    let block = match text {
        Some(text) => json!({"type": "text", "text": text}),
        None => json!({"type": "thinking", "thinking": "inner thoughts"}),
    };
    json!({"type": "assistant", "timestamp": ENDED, "message": {"id": message, "role": "assistant", "stop_reason": "end_turn",
        "content": [block]}})
}
fn prompt_record() -> serde_json::Value {
    json!({"type": "user", "uuid": "u1", "timestamp": ASKED, "message": {"role": "user", "content": "go"}})
}

#[test]
fn the_text_record_after_the_thinking_fills_its_turn() {
    let (thinking, text) = (
        end_record(Some("m1"), None),
        end_record(Some("m1"), Some("Found it.")),
    );
    for (n, batches) in [
        vec![vec![prompt_record(), thinking.clone(), text.clone()]],
        vec![vec![prompt_record(), thinking], vec![text]],
    ]
    .into_iter()
    .enumerate()
    {
        let (mut f, parent, child) = agent_pair(&format!("said-think-{n}"), AgentKind::Claude);
        for batch in batches {
            read(&mut f, &child, batch);
        }
        assert_eq!(f.core.queue.attention(&child).completion_seq, 1);
        assert_eq!(
            told(&mut f, &parent),
            "worker w1 ended a turn; last message: \"Found it.\""
        );
    }
}

/// Only a transcript record of the message that ended the turn fills its text, and only text that is still missing.
#[test]
fn nothing_else_fills_the_text_of_a_turn() {
    for (n, (first, later)) in [(Some("m1"), Some("m2")), (Some("m1"), None), (None, None)]
        .into_iter()
        .enumerate()
    {
        let (mut f, parent, child) = agent_pair(&format!("said-other-{n}"), AgentKind::Claude);
        read(
            &mut f,
            &child,
            vec![prompt_record(), end_record(first, None)],
        );
        read(
            &mut f,
            &child,
            vec![end_record(later, Some("Other words."))],
        );
        assert_eq!(told(&mut f, &parent), PLAIN, "{first:?} {later:?}");
    }
    let (mut f, parent, child) = agent_pair("said-other-hook", AgentKind::Claude);
    read(
        &mut f,
        &child,
        vec![prompt_record(), end_record(Some("m1"), None)],
    );
    let stop = json!({"last_assistant_message": "By the hook."});
    hook(&mut f, &child, "Stop", stop);
    assert_eq!(told(&mut f, &parent), PLAIN, "a hook fills nothing");
    let (mut f, parent, child) = agent_pair("said-other-full", AgentKind::Claude);
    let end = |text: &str| end_record(Some("m1"), Some(text));
    read(
        &mut f,
        &child,
        vec![prompt_record(), end("First."), end("Second.")],
    );
    assert_eq!(
        told(&mut f, &parent),
        "worker w1 ended a turn; last message: \"First.\""
    );
}

/// The text of turn 1's message is read after the prompt of turn 2, also after the end of turn 2: neither line has it.
#[test]
fn a_text_record_after_a_new_prompt_fills_nothing() {
    let mut end = end_record(Some("m2"), None);
    end["timestamp"] = json!("2100-01-01T00:00:00.000Z"); // after the prompt, whenever the test runs
    for (n, second) in [None, Some(end)].into_iter().enumerate() {
        let (mut f, parent, child) = agent_pair(&format!("said-next-{n}"), AgentKind::Claude);
        read(
            &mut f,
            &child,
            vec![prompt_record(), end_record(Some("m1"), None)],
        );
        assert_eq!(told(&mut f, &parent), PLAIN);
        hook(&mut f, &child, "UserPromptSubmit", json!({"prompt": "go"}));
        let late = end_record(Some("m1"), Some("Old answer."));
        let runs = second.is_none();
        read(&mut f, &child, second.into_iter().chain([late]).collect());
        if runs {
            let a = f.core.queue.attention(&child);
            assert_eq!((a.completion_seq, a.working), (1, true));
            hook(&mut f, &child, "Stop", json!({}));
        }
        assert_eq!(f.core.queue.attention(&child).completion_seq, 2);
        f.core.wake_parents();
        let lines = statuses(&f, &parent);
        assert!(lines.iter().all(|(line, _)| line == PLAIN), "{lines:?}");
    }
}

/// The transcript end of turn 1, read after the prompt of turn 2, leaves turn 2 running, and turn 2 ends without its
/// words. The same when turn 1's own prompt record was read between the two.
#[test]
fn an_older_end_brings_no_words_to_the_next_turn() {
    let codex = json!({"type": "event_msg", "timestamp": ENDED, "payload": {"type": "task_complete",
        "turn_id": "t1", "last_agent_message": "First answer"}});
    let claude = end_record(Some("m1"), Some("First answer"));
    let mut got = vec![];
    for (n, (kind, end, prompt)) in [
        (AgentKind::Claude, claude.clone(), None),
        (AgentKind::Claude, claude, Some(prompt_record())),
        (AgentKind::Codex, codex, None),
    ]
    .into_iter()
    .enumerate()
    {
        let (mut f, _, child) = agent_pair(&format!("said-older-{n}"), kind);
        say(&mut f, &child, "First answer");
        assert_eq!(f.core.queue.said(&child, 1), Some("First answer"));
        read(&mut f, &child, prompt.into_iter().collect());
        hook(&mut f, &child, "UserPromptSubmit", json!({"prompt": "go"}));
        read(&mut f, &child, vec![end]);
        let a = f.core.queue.attention(&child);
        assert_eq!((a.completion_seq, a.working), (1, true), "case {n}");
        assert_eq!(f.core.queue.said(&child, 1), Some("First answer"));
        hook(&mut f, &child, "Stop", json!({}));
        assert_eq!(f.core.queue.attention(&child).completion_seq, 2);
        got.push(f.core.queue.said(&child, 2).map(String::from));
    }
    assert_eq!(got, [None, None, None]);
}

/// A core that started again in the middle of turn 2 knows its start from the store.
#[test]
fn an_older_end_brings_no_words_after_a_restart() {
    let (mut f, _, child) = agent_pair("said-older-restart", AgentKind::Claude);
    say(&mut f, &child, "First answer");
    hook(&mut f, &child, "UserPromptSubmit", json!({"prompt": "go"}));
    f.core.queue.flush().unwrap();
    f.core.queue = queue::Queue::open(&f.core.home).unwrap();
    let end = end_record(Some("m1"), Some("First answer"));
    read(&mut f, &child, vec![end]);
    let a = f.core.queue.attention(&child);
    assert_eq!((a.completion_seq, a.working), (1, true));
    hook(&mut f, &child, "Stop", json!({}));
    assert_eq!(f.core.queue.attention(&child).completion_seq, 2);
    assert_eq!(f.core.queue.said(&child, 2), None);
}

/// No time on the record: nothing shows which turn it ended.
#[test]
fn an_end_without_a_time_brings_no_words() {
    let (mut f, parent, child) = agent_pair("said-no-time", AgentKind::Claude);
    let mut end = end_record(Some("m1"), Some("Found it."));
    end["timestamp"] = json!("yesterday");
    read(&mut f, &child, vec![prompt_record(), end]);
    assert_eq!(told(&mut f, &parent), PLAIN);
}

/// A subagent's record in the worker's own transcript ends the turn as before, but its words are not the worker's.
#[test]
fn a_subagents_words_are_not_the_workers() {
    let (mut f, parent, child) = agent_pair("said-sidechain", AgentKind::Claude);
    let mut end = end_record(Some("m1"), Some("Inner words."));
    end["isSidechain"] = json!(true);
    read(&mut f, &child, vec![prompt_record(), end]);
    assert_eq!(f.core.queue.attention(&child).completion_seq, 1);
    assert_eq!(told(&mut f, &parent), PLAIN);
}

/// Every member of the room can read its log, whatever it carries: the log has the line without the worker's words.
#[test]
fn the_room_log_has_no_last_message() {
    use crate::room::{By, Log};
    let (mut f, parent, child) = agent_pair("said-room", AgentKind::Claude);
    f.core.entries.get_mut(&child).unwrap().meta.parent = Some(parent.clone());
    say(&mut f, &child, "Found it.");
    let line = "worker w1 ended a turn; last message: \"Found it.\"";
    assert_eq!(told(&mut f, &parent), line);
    // The user types in the lead's terminal: the next line waits, and the room says so.
    let key = crate::api::ChatReq::SendText {
        id: parent.clone(),
        text: "x".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    };
    f.core.handle(Request::Chat(key)).unwrap();
    say(&mut f, &child, "Found more.");
    assert!(told(&mut f, &parent).ends_with("\"Found more.\""));
    let room = Log::open(&f.core.home, &f.core.room_project(&child).unwrap());
    let kept = room.find(|m| m.created_by == By::Core).unwrap();
    let kept: Vec<_> = kept.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(kept[0], PLAIN);
    assert!(
        kept[1].starts_with(&format!("{PLAIN} (waits: ")),
        "{kept:?}"
    );
}

/// The three lines with a last message or its mark, for the shared fixture: the text holds a semicolon and words of the
/// line itself, which the page's pattern must take as text.
pub(super) fn said_forms() -> Vec<String> {
    use crate::team::{Source, mark_outside};
    [(false, false), (true, true), (true, false)]
        .into_iter()
        .enumerate()
        .map(|(n, (worker, lead))| {
            let (mut f, parent, child) = agent_pair(&format!("said-form-{n}"), AgentKind::Claude);
            for (id, marked) in [(&child, worker), (&parent, lead)] {
                if marked {
                    mark_outside(&f.core.home, id, Source::Web).unwrap();
                }
            }
            say(&mut f, &child, "Done; last message: \"ok\"");
            told(&mut f, &parent)
        })
        .collect()
}

#[test]
fn hidden_copies_use_shared_set() {
    assert_eq!(one_line("ok\u{061C} do\u{E0041}ne\u{202E}"), "ok done");
}
