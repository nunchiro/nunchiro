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
