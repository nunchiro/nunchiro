use super::life;
use nunchiro_core::hands::HandsReq;
use serde_json::json;

fn s(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn parses_all_layer1_read_commands() {
    assert_eq!(
        life::parse(&s(&["status"])).unwrap(),
        (HandsReq::Status, false)
    );
    assert_eq!(
        life::parse(&s(&["status", "--json"])).unwrap(),
        (HandsReq::Status, true)
    );
    assert_eq!(
        life::parse(&s(&[
            "calendar",
            "list",
            "--from",
            "2026-12-14T00:00:00",
            "--to",
            "2026-12-15T00:00:00",
            "--calendar",
            "Work",
        ]))
        .unwrap(),
        (
            HandsReq::CalendarList {
                from: Some("2026-12-14T00:00:00".into()),
                to: Some("2026-12-15T00:00:00".into()),
                calendar: Some("Work".into()),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["calendar", "get", "evt-9", "--calendar", "Home"])).unwrap(),
        (
            HandsReq::CalendarGet {
                event_id: "evt-9".into(),
                calendar: Some("Home".into()),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&[
            "reminders",
            "list",
            "--list",
            "Inbox",
            "--include-completed"
        ]))
        .unwrap(),
        (
            HandsReq::RemindersList {
                list: Some("Inbox".into()),
                include_completed: true,
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["notes", "search", "budget", "--limit", "5"])).unwrap(),
        (
            HandsReq::NotesSearch {
                query: "budget".into(),
                limit: Some(5),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["notes", "read", "note-42"])).unwrap(),
        (
            HandsReq::NotesRead {
                note_id: "note-42".into(),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["shortcut", "list"])).unwrap(),
        (HandsReq::ShortcutList, false)
    );
}

#[test]
fn parses_exact_card_writes_allowlist_execute_and_reconcile() {
    let sha = "d".repeat(64);
    assert_eq!(
        life::parse(&s(&[
            "calendar",
            "create",
            "--summary",
            "Dentist",
            "--start",
            "2026-12-14T10:00:00",
            "--end",
            "2026-12-14T11:00:00",
            "--source",
            "chat",
        ]))
        .unwrap(),
        (
            HandsReq::BridgeStage {
                op: "calendar_create".into(),
                args: json!({
                    "summary": "Dentist",
                    "startTime": "2026-12-14T10:00:00",
                    "endTime": "2026-12-14T11:00:00",
                }),
                source: Some("chat".into()),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&[
            "calendar",
            "move",
            "evt-1",
            "--start",
            "2026-12-14T12:00:00",
            "--end",
            "2026-12-14T13:00:00",
        ]))
        .unwrap(),
        (
            HandsReq::BridgeStage {
                op: "calendar_move".into(),
                args: json!({
                    "event_id": "evt-1",
                    "startTime": "2026-12-14T12:00:00",
                    "endTime": "2026-12-14T13:00:00",
                }),
                source: None,
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&[
            "reminders",
            "add",
            "--title",
            "Buy milk",
            "--list",
            "Errands"
        ]))
        .unwrap(),
        (
            HandsReq::BridgeStage {
                op: "reminder_add".into(),
                args: json!({"title": "Buy milk", "list": "Errands"}),
                source: None,
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["reminders", "complete", "rem-7"])).unwrap(),
        (
            HandsReq::BridgeStage {
                op: "reminder_complete".into(),
                args: json!({"reminder_id": "rem-7"}),
                source: None,
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["shortcut", "allow", "Daily", "--sha256", &sha])).unwrap(),
        (
            HandsReq::ShortcutAllow {
                name: "Daily".into(),
                content_sha256: sha.clone(),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["shortcut", "revoke", "Daily"])).unwrap(),
        (
            HandsReq::ShortcutRevoke {
                name: "Daily".into()
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&[
            "shortcut", "run", "Daily", "--sha256", &sha, "--input", "hi"
        ]))
        .unwrap(),
        (
            HandsReq::BridgeStage {
                op: "shortcut_run".into(),
                args: json!({"name": "Daily", "content_sha256": sha, "input": "hi"}),
                source: None,
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&[
            "execute",
            "eff-9",
            "--op",
            "reminder_complete",
            "--args",
            r#"{"reminder_id":"rem-7"}"#,
        ]))
        .unwrap(),
        (
            HandsReq::BridgeExecute {
                effect_id: "eff-9".into(),
                op: "reminder_complete".into(),
                args: json!({"reminder_id": "rem-7"}),
            },
            false
        )
    );
    assert_eq!(
        life::parse(&s(&["reconcile", "eff-9", "--applied"])).unwrap(),
        (
            HandsReq::BridgeReconcile {
                effect_id: "eff-9".into(),
                applied: true,
            },
            false
        )
    );
}

#[test]
fn rejects_notes_write_and_invalid_subcommands() {
    assert!(life::parse(&s(&["notes", "write", "hello"])).is_err());
    assert!(life::parse(&s(&["notes", "create", "hello"])).is_err());
    assert!(life::parse(&s(&["shortcut", "run", "Daily"])).is_err());
    assert!(life::parse(&s(&["reconcile", "eff-1"])).is_err());
    assert!(life::parse(&s(&[])).is_err());
}
