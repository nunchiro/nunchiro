//! The kind of work on a board card: a new card of an agent names it, and the task it becomes keeps it. The requests are
//! JSON, as each program sends them.
use super::items_tests::{make_session, temp_home};
use super::rights::{Writer, close_write, serve};
use crate::api::{Reply, Session};
use crate::ledger::Ledger;
use serde_json::{Value, json};
use std::path::PathBuf;

struct Desk {
    home: PathBuf,
    sessions: Vec<Session>,
}

impl Desk {
    fn new(tag: &str) -> Self {
        let home = temp_home(tag);
        let place = home.join("proj");
        let lead = make_session("s1", "Lead", &place, false, false);
        // A session writes cards only while a worker of its own runs.
        let mut worker = make_session("s2", "Worker", &place, false, false);
        worker.parent = Some("s1".into());
        Self {
            home,
            sessions: vec![lead, worker],
        }
    }

    fn send(&self, agent: bool, request: Value) -> Result<Vec<Value>, String> {
        let writer = if agent {
            Writer::Session("s1")
        } else {
            Writer::Owner
        };
        let request = serde_json::from_value(request).unwrap();
        match serve(&self.home, &self.sessions, writer, request)? {
            Reply::BoardSnapshot { board } => Ok(board.cards),
            other => panic!("a board expected, got {other:?}"),
        }
    }

    fn id(&self, title: &str) -> String {
        let cards = self.send(false, json!({"op": "board_snapshot"})).unwrap();
        let card = cards.iter().find(|c| c["title"] == title);
        card.unwrap()["id"].as_str().unwrap().into()
    }

    /// The kind on the task that the card became.
    fn work(&self, title: &str) -> Value {
        let id = self.id(title);
        let tasks = Ledger::open(&self.home).list().unwrap();
        json!(tasks.iter().find(|t| t.id == id).expect("a task"))["work"].take()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[test]
fn drag_to_done_counts_once() {
    let desk = Desk::new("work-drag");
    let ledger = Ledger::open(&desk.home);
    let place = desk.home.join("proj");
    let made = ledger.make(&place, None, "Fix the lexer", &[], false, 1);
    let id = made.unwrap().0.id;
    let seated = ledger.seat_on(&id, "s2", "Builder", None, 2, &|_| true);
    seated.unwrap();
    for column in ["done", "todo", "done"] {
        let drag = json!({"op": "board_move", "source": "item", "id": id, "column": column});
        desk.send(false, drag).unwrap();
    }
    let text = std::fs::read_to_string(desk.home.join("work-results.json")).unwrap();
    let results: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(results["rows"].as_array().unwrap().len(), 1, "{text}");
    assert_eq!(results["rows"][0]["good"], 1);
}

#[test]
fn board_card_of_an_agent_needs_a_kind() {
    let desk = Desk::new("work-needed");
    for op in ["board_add", "board_put"] {
        let refused = desk
            .send(true, json!({"op": op, "title": "Card", "work": ""}))
            .unwrap_err();
        assert!(refused.starts_with("work_needed: "), "{refused}");
        assert!(refused.contains("\n  security_review: "), "{refused}");
        for agent in [true, false] {
            let refused = desk
                .send(agent, json!({"op": op, "title": "Card", "work": "codes"}))
                .unwrap_err();
            assert!(
                refused.contains("codes") && refused.contains("\n  code: "),
                "{refused}"
            );
        }
    }
    let cards = desk.send(false, json!({"op": "board_snapshot"})).unwrap();
    assert!(
        cards.iter().all(|c| c["title"] != "Card"),
        "nothing is created"
    );
    // A session that may write no card hears that, and not the kinds.
    let mut worker = Desk::new("work-worker");
    worker.sessions.truncate(1);
    let refused = worker
        .send(
            true,
            json!({"op": "board_add", "title": "Card", "work": ""}),
        )
        .unwrap_err();
    assert!(refused.starts_with("not the coordinator"), "{refused}");
    // The command line of an older app sends no word at all.
    desk.send(true, json!({"op": "board_add", "title": "Older"}))
        .unwrap();
    assert!(desk.work("Older").is_null());
}

#[test]
fn users_card_and_old_card_are_never_refused() {
    let desk = Desk::new("work-users");
    for (title, op, work) in [
        ("one", "board_add", Value::Null),
        ("two", "board_add", json!("")),
        ("three", "board_put", Value::Null),
        ("four", "board_put", json!("")),
    ] {
        let mut request = json!({"op": op, "title": title, "session_id": "s1", "work": work});
        if op == "board_add" {
            request["session_id"].take();
            request["attachments"] = json!([{"session_id": "s1", "role": ""}]);
        }
        desk.send(false, request).unwrap();
        assert!(desk.work(title).is_null());
    }
    let id = desk.id("three");
    let edit = json!({"op": "board_put", "id": id, "title": "three", "note": "It waits.", "session_id": "s1"});
    desk.send(true, edit.clone()).unwrap();
    desk.send(
        true,
        json!({"op": "board_move", "source": "manual", "id": id, "column": "working"}),
    )
    .unwrap();
    // A new word on a card that exists would be lost, so it names the command that changes it.
    let mut named = edit;
    named["work"] = json!("code");
    for agent in [true, false] {
        let refused = desk.send(agent, named.clone()).unwrap_err();
        assert!(refused.contains("nunchiro task work"), "{refused}");
    }
}

/// A card of an agent; the user changed the kind of its task to security.
fn card_with_the_users_kind(desk: &Desk) -> String {
    let add = json!({"op": "board_add", "title": "Card", "work": "small"});
    desk.send(true, add).unwrap();
    let id = desk.id("Card");
    let users = crate::ledger::work::Work {
        row: "security".into(),
        by_owner: true,
    };
    let set = Ledger::open(&desk.home).change_task_with_wakes(&id, |t, _| {
        t.work = Some(users);
        Ok(true)
    });
    set.unwrap();
    id
}

/// `task work` changes the ledger only; an undo makes the task again from the card.
#[test]
fn undo_of_a_deleted_card_keeps_the_kind_that_the_user_set() {
    let desk = Desk::new("work-undo");
    let id = card_with_the_users_kind(&desk);
    for op in ["board_delete", "board_undo"] {
        desk.send(false, json!({"op": op, "id": id})).unwrap();
    }
    assert_eq!(
        desk.work("Card"),
        json!({"row": "security", "by_owner": true})
    );
}

/// The same for the words on the card.
#[test]
fn undo_of_a_deleted_card_keeps_its_lines_and_notes() {
    let desk = Desk::new("work-undo-words");
    let id = card_with_the_users_kind(&desk);
    let ledger = Ledger::open(&desk.home);
    let word = |text: &str| -> crate::ledger::CardText {
        serde_json::from_value(
            json!({"text": text, "by": "user", "name": "user", "role": "owner", "at": 5}),
        )
        .unwrap()
    };
    let written = ledger.change_task_with_wakes(&id, |t, _| {
        t.lines.goal = Some(word("Why"));
        t.notes = vec![word("Chosen")];
        Ok(true)
    });
    let written = written.unwrap();
    for op in ["board_delete", "board_undo"] {
        desk.send(false, json!({"op": op, "id": id})).unwrap();
    }
    let tasks = ledger.list().unwrap();
    let back = tasks.iter().find(|t| t.id == id).expect("a task");
    assert_eq!((&back.lines, &back.notes), (&written.lines, &written.notes));
}

#[test]
fn deleted_card_keeps_the_kind_when_the_removal_ends_with_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let desk = Desk::new("work-undo-error");
    let id = card_with_the_users_kind(&desk);
    let mut disk = super::persistence::Disk::load(&desk.home).unwrap();
    let mode =
        |bits| std::fs::set_permissions(&desk.home, PermissionsExt::from_mode(bits)).unwrap();
    // A folder that cannot be read takes the new ledger, and only its sync fails.
    mode(0o300);
    let deleted = super::delete_manual(&desk.home, &mut disk, &id);
    mode(0o700);
    deleted.unwrap();
    let tasks = Ledger::open(&desk.home).list().unwrap();
    assert!(tasks.iter().all(|t| t.id != id), "the write went through");
    let kept = disk.deleted.last().unwrap().card.work.as_ref();
    assert_eq!(kept.map(|w| &*w.row), Some("security"));
}

/// The close guard closes the task before the board writes: no word may hide a move into Done from it.
#[test]
fn a_word_hides_no_move_into_done_from_the_close_guard() {
    let desk = Desk::new("work-close");
    let add = json!({"op": "board_add", "title": "Card", "work": "code"});
    desk.send(true, add).unwrap();
    let id = desk.id("Card");
    let close = |work: Value| {
        let put = json!({"op": "board_put", "id": id, "title": "Card", "session_id": "s1", "column": "done",
            "work": work});
        let put = serde_json::from_value(put).unwrap();
        close_write(&desk.home, &desk.sessions, "s1", &put)
    };
    for work in [Value::Null, json!("")] {
        assert!(close(work).unwrap().is_some());
    }
    let refused = close(json!("code")).err().expect("a refusal");
    assert!(refused.contains("nunchiro task work"), "{refused}");
}

#[test]
fn card_keeps_its_kind_as_a_task() {
    let desk = Desk::new("work-kept");
    for op in ["board_add", "board_put"] {
        let title = format!("Card of {op}");
        desk.send(true, json!({"op": op, "title": title, "work": "writing"}))
            .unwrap();
        assert_eq!(desk.work(&title), json!({"row": "writing"}));
        let title = format!("The user's card of {op}");
        desk.send(false, json!({"op": op, "title": title, "work": "code"}))
            .unwrap();
        assert_eq!(desk.work(&title), json!({"row": "code", "by_owner": true}));
    }
    let stored = std::fs::read_to_string(desk.home.join("board.json")).unwrap();
    assert!(
        stored.contains("writing"),
        "the card keeps it too: {stored}"
    );
}
