use crate::api::{AgentKind, ChildCounts, Session, SessionState};
use crate::delivery::Send;
use crate::problems;
use crate::queue::child_counts::{populate, recompute_after_remote_merge};
use crate::queue::{Attention, Decision, Queue};
use crate::team::turnover::Turnover;
use std::collections::BTreeMap;

fn base_session(id: &str, state: SessionState) -> Session {
    let json = serde_json::json!({
        "id": id,
        "kind": "claude",
        "project": "/tmp/demo",
        "cwd": "/tmp/demo",
        "label": id,
        "state": state,
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "attention": Attention::default(),
        "pending": [],
        "send_log": [],
        "send_queue": []
    });
    serde_json::from_value(json).expect("valid fixture session")
}

fn decision(session_id: &str, kind: &str) -> Decision {
    serde_json::from_value::<Decision>(serde_json::json!({
        "id": format!("ask-{session_id}-{kind}"),
        "session_id": session_id,
        "scope": "main",
        "kind": kind,
        "text": "Continue?",
        "choices": [],
        "sources": [],
        "observed_at": 100,
        "actionable": true,
        "reconciled": false,
        "hook_event_id": null,
        "screen_text": null
    }))
    .expect("valid decision")
}

fn send_row(status: &str) -> Send {
    serde_json::from_value::<Send>(serde_json::json!({
        "id": format!("send-{status}"),
        "sender": "user",
        "at": 100,
        "content": "go",
        "keys": [],
        "submit": true,
        "status": status
    }))
    .expect("valid send row")
}

fn run_populate(sessions: &mut [Session], local_subs: &BTreeMap<String, u32>) {
    populate(sessions, "This Mac", local_subs, &BTreeMap::new());
}

fn by_id<'a>(sessions: &'a [Session], id: &str) -> &'a Session {
    sessions.iter().find(|s| s.id == id).expect("session found")
}

#[test]
fn waiting_for_children_truth_table() {
    let empty_subs = BTreeMap::new();

    // 1. Children finished, sessions still open -> false
    {
        let lead = base_session("lead", SessionState::Running);
        let mut child = base_session("child", SessionState::Running);
        child.parent = Some("lead".into());
        child.completion_seq = 1;
        let mut sessions = vec![lead, child];
        run_populate(&mut sessions, &empty_subs);
        assert!(!by_id(&sessions, "lead").attention.waiting_for_children);
        assert_eq!(by_id(&sessions, "lead").children.unwrap().running, 1);
    }

    // 2. Only failed children -> false
    {
        let lead = base_session("lead", SessionState::Running);
        let mut c1 = base_session("c1", SessionState::Failed);
        c1.parent = Some("lead".into());
        let mut c2 = base_session("c2", SessionState::Running);
        c2.parent = Some("lead".into());
        c2.attention.failed = true;
        let mut sessions = vec![lead, c1, c2];
        run_populate(&mut sessions, &empty_subs);
        assert!(!by_id(&sessions, "lead").attention.waiting_for_children);
    }

    // 3. Worker started but never prompted -> false
    {
        let lead = base_session("lead", SessionState::Running);
        let mut child = base_session("child", SessionState::Running);
        child.parent = Some("lead".into());
        let mut sessions = vec![lead, child];
        run_populate(&mut sessions, &empty_subs);
        assert!(!by_id(&sessions, "lead").attention.waiting_for_children);
    }

    // 4. Only a live Shell child (even working or waiting) -> false
    {
        let lead = base_session("lead", SessionState::Running);
        let mut sh = base_session("sh", SessionState::Running);
        sh.kind = AgentKind::Shell;
        sh.parent = Some("lead".into());
        sh.attention.working = true;
        sh.attention.waiting = true;
        let mut sessions = vec![lead, sh];
        run_populate(&mut sessions, &empty_subs);
        assert!(!by_id(&sessions, "lead").attention.waiting_for_children);
    }

    // 5. Active child triggers: working, compacting, starting, queued, attempting, needs_you -> true
    for case in [
        "working",
        "compacting",
        "starting",
        "queued",
        "attempting",
        "needs_you_perm",
        "needs_you_waiting",
    ] {
        let lead = base_session("lead", SessionState::Running);
        let mut child = base_session("child", SessionState::Running);
        child.parent = Some("lead".into());
        match case {
            "working" => child.attention.working = true,
            "compacting" => child.attention.compacting = true,
            "starting" => child.starting = true,
            "queued" => child.send_queue.push(send_row("queued")),
            "attempting" => child.send_queue.push(send_row("attempting")),
            "needs_you_perm" => child.pending.push(decision("child", "permission")),
            "needs_you_waiting" => child.attention.waiting = true,
            _ => unreachable!(),
        }
        let mut sessions = vec![lead, child];
        run_populate(&mut sessions, &empty_subs);
        assert!(
            by_id(&sessions, "lead").attention.waiting_for_children,
            "expected true for child case {case}"
        );
        assert!(
            !by_id(&sessions, "child").attention.waiting_for_children,
            "child itself has no active descendants ({case})"
        );
    }

    // 6. Own state wins: own card, failure, limit, work, compacting, starting, stale, input_blocked,
    // stuck, failed turnover, shell, ended -> false; only Stale/Background pending -> still true.
    for own_case in [
        "card",
        "waiting",
        "limit",
        "turnover_failed",
        "failed",
        "problem",
        "input_blocked",
        "stuck",
        "stale",
        "working",
        "compacting",
        "starting",
        "shell",
        "agent_ended",
        "exited",
    ] {
        let mut lead = base_session("lead", SessionState::Running);
        match own_case {
            "card" => lead.pending.push(decision("lead", "permission")),
            "waiting" => lead.attention.waiting = true,
            "limit" => {
                lead.limit = Some(crate::api::SessionLimit {
                    resets: "3pm".into(),
                    until: 9999999999,
                    armed: false,
                })
            }
            "turnover_failed" => {
                lead.turnover = Some(Turnover::Failed {
                    turn: 10,
                    asked: 100,
                    at: 200,
                    written: None,
                    missing: vec![],
                    note: "missing".into(),
                })
            }
            "failed" => lead.attention.failed = true,
            "problem" => {
                lead.problem = problems::ended(AgentKind::Claude, b"boom", Some(1), true);
            }
            "input_blocked" => lead.attention.input_blocked = true,
            "stuck" => lead.attention.stuck = true,
            "stale" => lead.attention.stale = true,
            "working" => lead.attention.working = true,
            "compacting" => lead.attention.compacting = true,
            "starting" => lead.starting = true,
            "shell" => lead.kind = AgentKind::Shell,
            "agent_ended" => lead.agent_ended = true,
            "exited" => lead.state = SessionState::Exited,
            _ => unreachable!(),
        }
        let mut child = base_session("child", SessionState::Running);
        child.parent = Some("lead".into());
        child.attention.working = true;
        let mut sessions = vec![lead, child];
        run_populate(&mut sessions, &empty_subs);
        assert!(
            !by_id(&sessions, "lead").attention.waiting_for_children,
            "own state {own_case} must win over active child"
        );
    }

    // Stale and Background pending items do not block own_at_rest.
    {
        let mut lead = base_session("lead", SessionState::Running);
        lead.pending.push(decision("lead", "stale"));
        lead.pending.push(decision("lead", "background"));
        let mut child = base_session("child", SessionState::Running);
        child.parent = Some("lead".into());
        child.attention.working = true;
        let mut sessions = vec![lead, child];
        run_populate(&mut sessions, &empty_subs);
        assert!(by_id(&sessions, "lead").attention.waiting_for_children);
    }

    // 7. Native subagent only -> true (for own row and ancestor)
    {
        let lead = base_session("lead", SessionState::Running);
        let mut mid = base_session("mid", SessionState::Running);
        mid.parent = Some("lead".into());
        let mut sessions = vec![lead, mid];
        let mut subs = BTreeMap::new();
        subs.insert("mid".into(), 1);
        run_populate(&mut sessions, &subs);
        assert!(by_id(&sessions, "mid").attention.waiting_for_children);
        assert!(by_id(&sessions, "lead").attention.waiting_for_children);
    }

    // 8. Grandchild active, middle lead idle -> both middle lead and top lead are true
    {
        let top = base_session("top", SessionState::Running);
        let mut mid = base_session("mid", SessionState::Running);
        mid.parent = Some("top".into());
        let mut gc = base_session("gc", SessionState::Running);
        gc.parent = Some("mid".into());
        gc.attention.working = true;
        let mut sessions = vec![top, mid, gc];
        run_populate(&mut sessions, &empty_subs);
        assert!(by_id(&sessions, "mid").attention.waiting_for_children);
        assert!(by_id(&sessions, "top").attention.waiting_for_children);
        assert!(!by_id(&sessions, "gc").attention.waiting_for_children);
    }

    // 9. Remote child after merge (active remote child, remote residual subagent, and stale remote flag cleared)
    {
        let lead = base_session("lead", SessionState::Running);
        let mut stale_remote = base_session("stale-remote", SessionState::Running);
        stale_remote.machine = Some("macbook".into());
        stale_remote.attention.waiting_for_children = true; // must be cleared

        let mut r_work = base_session("r-work", SessionState::Running);
        r_work.machine = Some("macbook".into());
        r_work.attention.working = true;

        let mut r_idle_with_sub = base_session("r-sub", SessionState::Running);
        r_idle_with_sub.machine = Some("studio".into());
        r_idle_with_sub.children = Some(ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        });

        let mut sessions = vec![lead, stale_remote, r_work, r_idle_with_sub];
        recompute_after_remote_merge(&mut sessions, "This Mac", [("r-work", "lead")]);
        assert!(by_id(&sessions, "lead").attention.waiting_for_children);
        assert!(
            !by_id(&sessions, "stale-remote")
                .attention
                .waiting_for_children
        );
        assert!(by_id(&sessions, "r-sub").attention.waiting_for_children);
    }

    // 10. Resumed chain -> child pointing to old id still marks resumed lead
    {
        let mut lead = base_session("lead-new", SessionState::Running);
        lead.resumed_from = vec!["lead-old".into()];
        let mut child = base_session("child", SessionState::Running);
        child.parent = Some("lead-old".into());
        child.attention.working = true;
        let mut sessions = vec![lead, child];
        run_populate(&mut sessions, &empty_subs);
        assert!(by_id(&sessions, "lead-new").attention.waiting_for_children);
    }

    // 11. Parent loop terminates safely
    {
        let mut a = base_session("a", SessionState::Running);
        a.parent = Some("b".into());
        a.attention.working = true;
        let mut b = base_session("b", SessionState::Running);
        b.parent = Some("a".into());
        let mut sessions = vec![a, b];
        run_populate(&mut sessions, &empty_subs);
        assert!(!by_id(&sessions, "a").attention.waiting_for_children);
        assert!(by_id(&sessions, "b").attention.waiting_for_children);
    }
}

#[test]
fn waiting_for_children_adds_no_count() {
    let lead = base_session("lead", SessionState::Running);
    let mut c_work = base_session("c-work", SessionState::Running);
    c_work.parent = Some("lead".into());
    c_work.attention.working = true;

    let mut c_done = base_session("c-done", SessionState::Running);
    c_done.parent = Some("lead".into());
    c_done.completion_seq = 1;

    let mut c_wait = base_session("c-wait", SessionState::Running);
    c_wait.parent = Some("lead".into());
    c_wait.pending.push(decision("c-wait", "question"));

    let mut c_fail = base_session("c-fail", SessionState::Failed);
    c_fail.parent = Some("lead".into());

    let mut sessions = vec![lead, c_work, c_done, c_wait, c_fail];
    let mut subs = BTreeMap::new();
    subs.insert("lead".into(), 1);
    run_populate(&mut sessions, &subs);

    let lead_after = by_id(&sessions, "lead");
    assert!(lead_after.attention.waiting_for_children);
    let expected_counts = ChildCounts {
        running: 3, // c-work + c-done (open live) + 1 local subagent
        needs_you: 1,
        failed: 1,
    };
    let mut expected_by_machine = BTreeMap::new();
    expected_by_machine.insert("This Mac".to_string(), expected_counts);
    assert_eq!(
        serde_json::to_vec(&lead_after.children).unwrap(),
        serde_json::to_vec(&Some(expected_counts)).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&lead_after.by_machine).unwrap(),
        serde_json::to_vec(&Some(expected_by_machine)).unwrap()
    );
}

#[test]
fn waiting_for_children_is_absent_when_false_and_never_stored() {
    // Wire: absent when false, present when true.
    let mut att = Attention::default();
    let v_false = serde_json::to_value(&att).unwrap();
    assert!(v_false.get("waiting_for_children").is_none());
    att.waiting_for_children = true;
    let v_true = serde_json::to_value(&att).unwrap();
    assert_eq!(
        v_true.get("waiting_for_children"),
        Some(&serde_json::json!(true))
    );

    // Store: Queue::open + register + acp_turn persists queue.json without waiting_for_children,
    // and persisting a live Sessions core + snapshot-only mark never writes waiting_for_children to sessions.json.
    let dir =
        std::env::temp_dir().join(format!("nunchiro-child-waits-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut q = Queue::open(&dir).unwrap();
    q.register("s1", AgentKind::Claude, 1_000).unwrap();
    q.acp_turn("s1", true).unwrap();
    let queue_json = std::fs::read_to_string(dir.join("queue.json")).unwrap();
    assert!(
        !queue_json.contains("waiting_for_children"),
        "queue.json must never store waiting_for_children: {queue_json}"
    );

    // Build stored rows (waiting_for_children == false) vs snapshot rows (waiting_for_children == true).
    let stored_lead = base_session("lead", SessionState::Running);
    let mut stored_child = base_session("child", SessionState::Running);
    stored_child.parent = Some("lead".into());
    stored_child.attention.working = true;
    let stored_rows = vec![stored_lead.clone(), stored_child.clone()];
    let mut snap_rows = stored_rows.clone();
    run_populate(&mut snap_rows, &BTreeMap::new());
    assert!(
        by_id(&snap_rows, "lead").attention.waiting_for_children,
        "snapshot must mark lead waiting_for_children == true"
    );
    assert!(
        !by_id(&stored_rows, "lead").attention.waiting_for_children,
        "stored row must keep waiting_for_children == false"
    );
    crate::store::save(&dir, stored_rows, BTreeMap::new()).unwrap();
    let sessions_json = std::fs::read_to_string(dir.join("sessions.json")).unwrap();
    assert!(
        !sessions_json.contains("waiting_for_children"),
        "sessions.json must never store waiting_for_children: {sessions_json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
