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
