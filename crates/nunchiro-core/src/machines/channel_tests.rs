use super::clean;
use crate::api::Session;
use crate::queue::Attention;

#[test]
fn clean_sanitizes_and_bounds_peer_activity() {
    let mut row: Session = serde_json::from_value(serde_json::json!({
        "id": "remote-act-1",
        "kind": "claude",
        "project": "/tmp/demo",
        "cwd": "/tmp/demo",
        "label": "worker",
        "state": "running",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "attention": Attention {
            working: true,
            activity: Some(format!(
                "Bash: curl --token supersecret99 --config=/Users/alice/.aws/credentials {}",
                "가".repeat(120)
            )),
            ..Attention::default()
        },
        "pending": [],
        "send_log": [],
        "send_queue": []
    }))
    .unwrap();
    let cleaned = clean("macbook", vec![row.clone()]);
    let act = cleaned[0]
        .attention
        .activity
        .as_deref()
        .expect("sanitized activity present");
    assert!(act.chars().count() <= 80, "oversized activity: {act}");
    assert!(act.ends_with('…'));
    assert!(!act.contains("supersecret99"), "unredacted token: {act}");
    assert!(!act.contains("alice"), "leaked username: {act}");

    // Whitespace-only activity is cleared to None.
    row.attention.activity = Some("  \x1b[31m\n\t ".into());
    let cleaned_blank = clean("macbook", vec![row]);
    assert_eq!(cleaned_blank[0].attention.activity, None);
}
