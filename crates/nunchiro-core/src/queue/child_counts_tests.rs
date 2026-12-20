use super::{populate, recompute_after_remote_merge, running_subagents};
use crate::api::{AgentKind, ChildCounts, Session, SessionState};
use crate::chat::kids::{Kid, KidState, Kids};
use crate::queue::{Attention, Decision};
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

fn sum_machines(map: &BTreeMap<String, ChildCounts>) -> ChildCounts {
    let mut sum = ChildCounts::default();
    for c in map.values() {
        sum.add(*c);
    }
    sum
}

#[test]
fn children_by_machine_sums_to_children() {
    let lead = base_session("lead", SessionState::Running);

    let mut c_wait = base_session("c-wait", SessionState::Running);
    c_wait.parent = Some("lead".into());
    c_wait.attention.waiting = true;
    c_wait.pending.push(
        serde_json::from_value::<Decision>(serde_json::json!({
            "id": "ask-1",
            "session_id": "c-wait",
            "scope": "main",
            "kind": "permission",
            "text": "Run test",
            "choices": [],
            "sources": [],
            "observed_at": 100,
            "actionable": true,
            "reconciled": false,
            "hook_event_id": null,
            "screen_text": null
        }))
        .expect("valid decision"),
    );

    let mut gc_fail = base_session("gc-fail", SessionState::Failed);
    gc_fail.parent = Some("c-wait".into());

    let mut c_done = base_session("c-done", SessionState::Exited);
    c_done.parent = Some("lead".into());

    let standalone = base_session("solo", SessionState::Running);

    // First pass: local snapshot with 2 local provider-native subagents under Lead.
    let mut sessions = vec![lead, c_wait, gc_fail, c_done, standalone];
    let mut local_subs = BTreeMap::new();
    local_subs.insert("lead".into(), 2);
    populate(&mut sessions, "This Mac", &local_subs, &BTreeMap::new());

    // Second pass: remote rows merged from macbook and studio.
    let mut r_work = base_session("r-work", SessionState::Running);
    r_work.parent = Some("lead".into());
    r_work.machine = Some("macbook".into());
    // Remote peer reported rgc-wait (needs_you: 1) + 1 remote provider-native subagent (running: 1).
    r_work.children = Some(ChildCounts {
        running: 1,
        needs_you: 1,
        failed: 0,
    });

    let mut rgc_wait = base_session("rgc-wait", SessionState::Running);
    rgc_wait.parent = Some("r-work".into());
    rgc_wait.machine = Some("macbook".into());
    rgc_wait.attention.waiting = true;

    let mut r_fail = base_session("r-fail", SessionState::Running);
    r_fail.machine = Some("studio".into());
    r_fail.attention.failed = true;

    sessions.extend([r_work, rgc_wait, r_fail]);
    recompute_after_remote_merge(&mut sessions, "This Mac", [("r-fail", "lead")]);

    let by_id = |id: &str| sessions.iter().find(|s| s.id == id).unwrap();

    // Lead totals across all depths + subagents:
    // - This Mac: 2 local subagents (running) + c-wait (needs_you) + gc-fail (failed)
    // - macbook: r-work (running) + 1 remote subagent (running) + rgc-wait (needs_you)
    // - studio: r-fail (failed)
    let lead_s = by_id("lead");
    assert_eq!(
        lead_s.children,
        Some(ChildCounts {
            running: 4,
            needs_you: 2,
            failed: 2,
        })
    );
    let lead_bm = lead_s.by_machine.as_ref().expect("lead by_machine present");
    assert_eq!(
        lead_bm.get("This Mac"),
        Some(&ChildCounts {
            running: 2,
            needs_you: 1,
            failed: 1,
        })
    );
    assert_eq!(
        lead_bm.get("macbook"),
        Some(&ChildCounts {
            running: 2,
            needs_you: 1,
            failed: 0,
        })
    );
    assert_eq!(
        lead_bm.get("studio"),
        Some(&ChildCounts {
            running: 0,
            needs_you: 0,
            failed: 1,
        })
    );

    // Remote worker r-work keeps its own grandchild + remote subagent without double counting.
    let r_work_s = by_id("r-work");
    assert_eq!(
        r_work_s.children,
        Some(ChildCounts {
            running: 1,
            needs_you: 1,
            failed: 0,
        })
    );

    // Strict summation invariant on every session.
    for s in &sessions {
        match (s.children, &s.by_machine) {
            (Some(c), Some(bm)) => assert_eq!(sum_machines(bm), c, "session {}", s.id),
            (None, None) => {}
            other => panic!("mismatched children/by_machine on {}: {other:?}", s.id),
        }
    }

    // Standalone session with 0 descendants omits both fields on the wire.
    let solo_json = serde_json::to_value(by_id("solo")).unwrap();
    assert!(solo_json.get("children").is_none());
    assert!(solo_json.get("by_machine").is_none());
}

#[test]
fn provider_native_subagents_filter_running_only() {
    let kids = Kids {
        launches: Default::default(),
        kids: vec![
            Kid {
                id: "k1".into(),
                label: "working".into(),
                state: KidState::Working,
                started_at: None,
            },
            Kid {
                id: "k2".into(),
                label: "started-unknown".into(),
                state: KidState::Unknown,
                started_at: Some(1_700_000_000),
            },
            Kid {
                id: "k3".into(),
                label: "undated-unknown".into(),
                state: KidState::Unknown,
                started_at: None,
            },
            Kid {
                id: "k4".into(),
                label: "finished".into(),
                state: KidState::Done,
                started_at: Some(1_700_000_000),
            },
            Kid {
                id: "k5".into(),
                label: "failed".into(),
                state: KidState::Failed,
                started_at: Some(1_700_000_000),
            },
        ],
    };
    assert_eq!(running_subagents(&kids), 2);
}

#[test]
fn cycle_and_resumed_parent_links_are_handled_safely() {
    let mut a = base_session("a", SessionState::Running);
    a.parent = Some("b".into());
    let mut b = base_session("b", SessionState::Running);
    b.parent = Some("a".into());
    let mut resumed_lead = base_session("lead-new", SessionState::Running);
    resumed_lead.kind = AgentKind::Codex;
    resumed_lead.resumed_from = vec!["lead-old".into()];
    let mut child = base_session("child", SessionState::Running);
    child.parent = Some("lead-old".into());

    let mut sessions = vec![a, b, resumed_lead, child];
    populate(
        &mut sessions,
        "This Mac",
        &BTreeMap::new(),
        &BTreeMap::new(),
    );

    let lead = sessions.iter().find(|s| s.id == "lead-new").unwrap();
    assert_eq!(
        lead.children,
        Some(ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        })
    );
    assert_eq!(
        sum_machines(lead.by_machine.as_ref().unwrap()),
        lead.children.unwrap()
    );

    // In an A <-> B cycle, neither node counts itself as its own descendant.
    let a_row = sessions.iter().find(|s| s.id == "a").unwrap();
    let b_row = sessions.iter().find(|s| s.id == "b").unwrap();
    assert_eq!(
        a_row.children,
        Some(ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        })
    );
    assert_eq!(
        b_row.children,
        Some(ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        })
    );
}

#[test]
fn cross_machine_descendants_under_remote_parent_are_not_double_counted() {
    // Remote parent on macbook was pushed with children={running: 2}:
    // 1 provider-native subagent on macbook + 1 cross-machine child `c-local` on This Mac.
    let mut r_parent = base_session("r-parent", SessionState::Running);
    r_parent.machine = Some("macbook".into());
    r_parent.children = Some(ChildCounts {
        running: 2,
        needs_you: 0,
        failed: 0,
    });

    // Cross-machine child is also present locally on This Mac.
    let mut c_local = base_session("c-local", SessionState::Running);
    c_local.parent = Some("r-parent".into());

    let mut sessions = vec![c_local, r_parent];
    recompute_after_remote_merge(&mut sessions, "This Mac", []);

    let parent = sessions.iter().find(|s| s.id == "r-parent").unwrap();
    assert_eq!(
        parent.children,
        Some(ChildCounts {
            running: 2,
            needs_you: 0,
            failed: 0,
        })
    );
    let bm = parent.by_machine.as_ref().expect("by_machine present");
    assert_eq!(
        bm.get("This Mac"),
        Some(&ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        })
    );
    assert_eq!(
        bm.get("macbook"),
        Some(&ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        })
    );
    assert_eq!(sum_machines(bm), parent.children.unwrap());
}
