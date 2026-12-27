use super::*;

#[test]
fn a_live_scout_does_not_block_automatic_review() {
    let mut task: Task = serde_json::from_value(serde_json::json!({
        "id": "t1",
        "place": "/repo",
        "title": "Scout beside review",
        "created": 1,
        "updated": 1,
        "seats": [
            {
                "session": "s-scout",
                "name": "Scout · Scout beside review",
                "role": "scout",
                "writes": false,
                "verdict": false,
                "at": 2
            }
        ]
    }))
    .unwrap();

    assert!(
        !reviewer_active(&task, |id| id == "s-scout"),
        "a live Scout (writes: false, verdict: false) must not block automatic review"
    );

    // A live verdict-capable reviewer seat (even with a custom role name) DOES block duplicate automatic review.
    task.seats.push(
        serde_json::from_value(serde_json::json!({
            "session": "s-audit",
            "name": "Security reviewer · Scout beside review",
            "role": "security reviewer",
            "writes": false,
            "verdict": true,
            "at": 3
        }))
        .unwrap(),
    );
    assert!(
        reviewer_active(&task, |id| id == "s-scout" || id == "s-audit"),
        "a live verdict seat must count as an active reviewer"
    );

    // Legacy in-flight Reviewer seat persisted without an explicit `verdict` field still counts as active.
    let legacy_task: Task = serde_json::from_value(serde_json::json!({
        "id": "t2",
        "place": "/repo",
        "title": "Legacy reviewer in flight",
        "created": 1,
        "updated": 1,
        "seats": [
            {
                "session": "s-legacy",
                "name": "Reviewer · Legacy reviewer in flight",
                "role": "reviewer",
                "writes": false,
                "at": 2
            }
        ]
    }))
    .unwrap();
    assert!(
        reviewer_active(&legacy_task, |id| id == "s-legacy"),
        "legacy persisted Reviewer seat without explicit verdict must remain active across upgrade"
    );
}

#[test]
fn u6_replacement_preserves_custom_writer_role() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("act-u6-writer-role-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let roles = crate::roles::Roles::open(&dir);
    roles
        .save(crate::roles::Role {
            id: Some("rust-engineer".into()),
            name: "Rust engineer".into(),
            job: "Implements Rust changes.".into(),
            kind: crate::api::AgentKind::Claude,
            agent: None,
            model: None,
            effort: None,
            writes: true,
            verdict: false,
            coordinates: false,
            route: nunchiro_vocab::RouteRule::Follow,
            level: None,
            tags: vec![],
            skills: Default::default(),
        })
        .unwrap();

    let prev_seat: crate::ledger::Seat = serde_json::from_value(serde_json::json!({
        "session": "s-old",
        "name": "Rust engineer · Fix parser",
        "role": "rust engineer",
        "writes": true,
        "at": 10
    }))
    .unwrap();
    let writer_role = replacement_writer_role(&dir, Some(&prev_seat));
    assert_eq!(writer_role, "Rust engineer");

    let session: crate::api::Session = serde_json::from_value(serde_json::json!({
        "id": "s-new",
        "label": "Rust engineer · Fix parser",
        "project": "/repo",
        "cwd": "/repo",
        "kind": "claude",
        "state": "running",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null
    }))
    .unwrap();
    let p = PendingReplace {
        old: "s-old".into(),
        name: "Rust engineer · Fix parser".into(),
        kind: None,
        proc_id: None,
        at: 20,
    };
    let spec = FollowsSpec {
        p: &p,
        role: &writer_role,
        lead: None,
        level: None,
        folder: None,
    };
    let seat = follows_seat(&session, None, &spec, 25);
    assert_eq!(
        seat.role, "rust engineer",
        "U6 replacement seat must preserve the resolved custom writer role"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_policy_replacement_is_not_above_the_lead() {
    use crate::api::{AgentKind, PermissionChoice::Ask, PermissionChoice::Auto};
    use crate::sessions::launch_plan::tests::{
        fixture, led_by, lower_in_prepare, lower_when_staffed, seat_in_prepare, stopped_writer,
    };
    // The lead decides, or the stopped writer when that one ran lower. A lead that is lowered while the replacement is
    // staffed or prepared lowers it and does not refuse it: the old writer is gone.
    for (n, (mode, old_ran, lowered, want)) in [
        ("manual", "auto", "", Ask),
        ("auto", "manual", "", Ask),
        ("auto", "auto", "staffed", Ask),
        ("auto", "auto", "prepared", Ask),
        ("auto", "auto", "", Auto),
        ("manual", "auto", "opened", Ask),
    ]
    .into_iter()
    .enumerate()
    {
        let (home, ledger, task) = fixture(&format!("own-mode-replacement-{n}"));
        let (mut core, task, lead) = led_by(&home, &ledger, &task, mode);
        stopped_writer(&mut core, "stalled", &task.place, old_ran);
        let registry = std::sync::Arc::new(std::sync::Mutex::new(core));
        match lowered {
            "staffed" => lower_when_staffed(&lead),
            "prepared" => lower_in_prepare(&registry, &lead),
            // The teammate that leads the task opens its seat only then.
            "opened" => {
                let mate = |t: &mut Task| {
                    t.lead = Some("mate".into());
                    Ok(true)
                };
                ledger
                    .change_task_with_wakes(&task.id, |t, _| mate(t))
                    .unwrap();
                seat_in_prepare(&registry, &lead, "mate");
            }
            _ => {}
        }
        let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = gone.id();
        let _ = { gone }.wait();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.replacing = Some(PendingReplace {
                    old: "stalled".into(),
                    name: "Builder".into(),
                    kind: Some(AgentKind::Claude),
                    proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                    at: 1,
                });
                Ok(true)
            })
            .unwrap();
        replace_follow_ups(&registry, &home, crate::queue::now_ms());
        let task = ledger.list().unwrap().remove(0);
        let id = task.seats.last().map(|s| s.session.clone());
        let id = id.expect("the replacement is seated, not refused");
        let mut core = registry.lock().unwrap();
        let session = core.session_of(&id).unwrap();
        assert_eq!(session.parent.as_deref(), Some(lead.as_str()));
        assert_eq!(session.start_mode, Some(want), "{mode}");
        let lead_asks = core.session_of(&lead).unwrap().start_mode == Some(Ask);
        assert_eq!(lead_asks, !lowered.is_empty() || mode == "manual");
        let _ = core.stop();
        drop(core);
        let _ = std::fs::remove_dir_all(&home);
    }
}

/// The writer ran under a lead that goes down while its replacement is prepared. The lead of the task opens then, higher.
#[test]
fn a_policy_replacement_stays_under_the_lead_of_the_old_writer() {
    use crate::api::{AgentKind, PermissionChoice::Ask};
    use crate::sessions::launch_plan::tests::{
        fixture, led_by, lower_in_prepare, seat_in_prepare, stopped_writer_under,
    };
    let (home, ledger, task) = fixture("replacement-two-leads");
    let (mut core, task, lead) = led_by(&home, &ledger, &task, "auto");
    stopped_writer_under(&mut core, "stalled", &task.place, "old-lead");
    let registry = std::sync::Arc::new(std::sync::Mutex::new(core));
    lower_in_prepare(&registry, "old-lead");
    seat_in_prepare(&registry, &lead, "mate");
    let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    let _ = { gone }.wait();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.lead = Some("mate".into());
            t.replacing = Some(PendingReplace {
                old: "stalled".into(),
                name: "Builder".into(),
                kind: Some(AgentKind::Claude),
                proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                at: 1,
            });
            Ok(true)
        })
        .unwrap();
    replace_follow_ups(&registry, &home, crate::queue::now_ms());
    let task = ledger.list().unwrap().remove(0);
    let id = task.seats.last().map(|s| s.session.clone());
    let id = id.unwrap_or_else(|| panic!("the replacement is refused: {task:?}"));
    let mut core = registry.lock().unwrap();
    let session = core.session_of(&id).unwrap();
    assert_eq!(session.start_mode, Some(Ask));
    assert_eq!(session.lineage.under.as_deref(), Some("old-lead"));
    let _ = core.stop();
    drop(core);
    let _ = std::fs::remove_dir_all(&home);
}

/// The user's own Shell coordinates when the replacement is planned, and an agent when it starts. That agent and the lead
/// of the old writer are both in Auto: the row follows its parent.
#[test]
fn a_policy_replacement_follows_its_parent_when_the_modes_are_equal() {
    use crate::api::{AgentKind, PermissionChoice::Auto};
    use crate::sessions::launch_plan::tests::{
        fixture, led_by, shell_coordinates_first, stopped_writer_under,
    };
    let (home, ledger, task) = fixture("replacement-equal-leads");
    let (mut core, task, lead) = led_by(&home, &ledger, &task, "auto");
    stopped_writer_under(&mut core, "stalled", &task.place, "old-lead");
    shell_coordinates_first(&mut core, &home, &task.place, &lead);
    let registry = std::sync::Arc::new(std::sync::Mutex::new(core));
    let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    let _ = { gone }.wait();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.lead = None;
            t.replacing = Some(PendingReplace {
                old: "stalled".into(),
                name: "Builder".into(),
                kind: Some(AgentKind::Claude),
                proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                at: 1,
            });
            Ok(true)
        })
        .unwrap();
    replace_follow_ups(&registry, &home, crate::queue::now_ms());
    let task = ledger.list().unwrap().remove(0);
    let id = task.seats.last().map(|s| s.session.clone());
    let id = id.unwrap_or_else(|| panic!("the replacement is refused: {task:?}"));
    let mut core = registry.lock().unwrap();
    let session = core.session_of(&id).unwrap();
    assert_eq!(session.start_mode, Some(Auto));
    assert_eq!(session.parent.as_ref(), Some(&lead));
    assert_eq!(session.lineage.under.as_ref(), Some(&lead));
    let _ = core.stop();
    drop(core);
    let _ = std::fs::remove_dir_all(&home);
}

/// The writer the core starts in place of a stalled one, with no Lead running, is a delegated worker.
#[test]
fn a_replacement_writer_starts_without_suggestions() {
    use crate::sessions::launch_plan::tests::{fixture, recording_claude, suggestions, verified};
    let (home, ledger, task) = fixture("replacement-writer");
    recording_claude(&home);
    verified(&home, &task.place, crate::accounts::Agent::Claude);
    let text = crate::library::role_skills::tests::give(&home, "Builder");
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    let _ = { gone }.wait();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.replacing = Some(PendingReplace {
                old: "stalled".into(),
                name: "Builder".into(),
                kind: Some(crate::api::AgentKind::Claude),
                proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                at: 1,
            });
            Ok(true)
        })
        .unwrap();
    replace_follow_ups(&registry, &home, crate::queue::now_ms());
    let task = ledger.list().unwrap().remove(0);
    let id = task.seats.last().map(|s| s.session.clone());
    let id = id.expect("the replacement is seated");
    let shown = suggestions(&home, &id);
    let due = registry.lock().unwrap().due_text(&id);
    let _ = registry.lock().unwrap().stop();
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(shown, "false");
    assert_eq!(due, Some(text), "a new worker gets the skills of its role");
}

/// The replacement of a stalled writer reads where that one stopped, and starts also when git gives no answer.
#[test]
fn a_replacement_writer_is_told_where_the_old_one_stopped() {
    use crate::sessions::launch_plan::tests::{fixture, recording_claude, verified};
    for (git, want) in [
        (true, "  > ?? new.txt"),
        (false, "Nunchiro could not read git here"),
    ] {
        let (home, ledger, task) = fixture(&format!("replacement-stop-{git}"));
        recording_claude(&home);
        verified(&home, &task.place, crate::accounts::Agent::Claude);
        let mut init = std::process::Command::new("git");
        init.arg("-C").arg(&task.place);
        assert!(init.args(["init", "-q"]).status().unwrap().success());
        // Without a first commit, git gives an error for HEAD.
        if git {
            let mut first = std::process::Command::new("git");
            first.arg("-C").arg(&task.place);
            first.args(["-c", "user.name=t", "-c", "user.email=t@t"]);
            first.args(["-c", "commit.gpgsign=false", "commit", "-q"]);
            let made = first.args(["--allow-empty", "-m", "one"]).status();
            assert!(made.unwrap().success());
            std::fs::write(task.place.join("new.txt"), "x").unwrap();
        }
        let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
        let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = gone.id();
        let _ = { gone }.wait();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.replacing = Some(PendingReplace {
                    old: "stalled".into(),
                    name: "Builder".into(),
                    kind: Some(crate::api::AgentKind::Claude),
                    proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                    at: 1,
                });
                Ok(true)
            })
            .unwrap();
        crate::team::mark_outside(&home, "stalled", crate::team::Source::Web).unwrap();
        replace_follow_ups(&registry, &home, crate::queue::now_ms());
        let task = ledger.list().unwrap().remove(0);
        let mut core = registry.lock().unwrap();
        let id = task.seats.last().map(|s| s.session.clone());
        let id = id.expect("the replacement is seated");
        let mark = crate::team::outside(&home, std::slice::from_ref(&id));
        assert_eq!(mark, Some(crate::team::Source::Web));
        core.core_line(&id, "A later line.".into()).unwrap();
        let session = core.session_of(&id).unwrap();
        let sent = session.send_queue.iter().chain(&session.send_log);
        let sent = sent.filter(|s| s.status != "canceled");
        let sent: Vec<_> = sent.map(|s| s.content.clone()).collect();
        drop(core);
        // The session gets another task between the read and the line.
        let read = StopPoint {
            task: task.id.clone(),
            folder: None,
            text: "OLD TASK".into(),
        };
        let (other, _) = ledger
            .make(&task.place, None, "Fees", &[], false, 2)
            .unwrap();
        ledger
            .seat_with_write(&other.id, &id, "Builder", None, 3, &|_| false, true, None)
            .unwrap();
        tell_follows(&registry, "Builder", &id, &read).unwrap();
        let mut core = registry.lock().unwrap();
        let session = core.session_of(&id).unwrap();
        let mut rows = session.send_queue.iter().chain(&session.send_log);
        let old = rows.any(|s| s.content.contains("OLD TASK"));
        let _ = core.stop();
        drop(core);
        assert!(!old, "the line names a task that the session left");
        let _ = std::fs::remove_dir_all(&home);
        let line = sent.iter().find(|s| s.starts_with("You replace Builder"));
        let line = line.unwrap_or_else(|| panic!("no line: {sent:?}"));
        assert!(line.contains(want), "{line}");
    }
}

/// A ledger that cannot be read is an error: it must not look like a session that left the task.
#[test]
fn a_replacement_line_is_an_error_when_the_ledger_cannot_be_read() {
    let (home, _, task) =
        crate::sessions::launch_plan::tests::fixture("replacement-unreadable-ledger");
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let read = StopPoint {
        task: task.id,
        folder: None,
        text: "text".into(),
    };
    std::fs::write(home.join("ledger.json"), "{").unwrap();
    let told = tell_follows(&registry, "Builder", "next", &read);
    let _ = std::fs::remove_dir_all(&home);
    let why = told.expect_err("the read error was lost");
    assert!(why.starts_with("ledger.json: "), "{why}");
}

/// The old writer is stopped already. A kind that changes while its replacement is prepared must not cost the task its
/// writer. The first round keeps the kind, as a control.
#[test]
fn rows_breaker_kind_change_does_not_lose_the_replacement_writer() {
    use crate::sessions::launch_plan::tests::{
        fixture, kind_in_prepare, recording_claude, verified,
    };
    let _on = crate::staffing::rows::on_here();
    for next in ["code", "screens"] {
        let (home, ledger, task) = fixture(&format!("replacement-kind-{next}"));
        recording_claude(&home);
        verified(&home, &task.place, crate::accounts::Agent::Claude);
        let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
        let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = gone.id();
        let _ = { gone }.wait();
        ledger
            .change_task_with_wakes(&task.id, |t, _| {
                t.work = Some(crate::ledger::work::Work {
                    row: "code".into(),
                    by_owner: false,
                });
                t.replacing = Some(PendingReplace {
                    old: "stalled".into(),
                    name: "Builder".into(),
                    kind: Some(crate::api::AgentKind::Claude),
                    proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                    at: 1,
                });
                Ok(true)
            })
            .unwrap();
        kind_in_prepare(&home, &task.id, next);
        replace_follow_ups(&registry, &home, crate::queue::now_ms());
        let after = ledger.list().unwrap().remove(0);
        let _ = registry.lock().unwrap().stop();
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(after.seats.len(), 1, "{next}: {:?}", after.history);
    }
}

/// The row of the work has no model of the old writer's agent, and this work takes no other model.
#[test]
fn replacement_on_a_waiting_row_can_be_another_agent() {
    use crate::api::AgentKind::{Claude, Codex};
    use crate::sessions::launch_plan::tests::{fixture, recording_claude, verified};
    let _on = crate::staffing::rows::on_here();
    let (home, ledger, task) = fixture("replacement-waiting-row");
    recording_claude(&home);
    verified(&home, &task.place, crate::accounts::Agent::Claude);
    let registry = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    let _ = { gone }.wait();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.work = Some(crate::ledger::work::Work {
                row: "research".into(),
                by_owner: false,
            });
            t.replacing = Some(PendingReplace {
                old: "stalled".into(),
                name: "Builder".into(),
                kind: Some(Codex),
                proc_id: crate::proc_id::ProcId::leader(pid, Some(1)),
                at: 1,
            });
            Ok(true)
        })
        .unwrap();
    replace_follow_ups(&registry, &home, crate::queue::now_ms());
    let after = ledger.list().unwrap().remove(0);
    let _ = registry.lock().unwrap().stop();
    let _ = std::fs::remove_dir_all(&home);
    let kinds: Vec<_> = after.seats.iter().map(|seat| seat.kind).collect();
    assert_eq!(kinds, [Some(Claude)], "{:?}", after.history);
}
