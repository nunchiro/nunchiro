//! Item questions (`nunchiro task ask`) are answered in the chat: any option by its index, or the owner's own words.
use super::*;
use crate::queue::Answer;
use crate::sessions::Sessions;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-item-reply-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// A task with an open question from session `s-asker` and its owner item; returns the item's id.
fn asked(home: &std::path::Path, text: &str, options: &[&str]) -> (Sessions, String, String) {
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let ledger = Ledger::open(home);
    let (task, _) = ledger.make(&proj, None, "Pick", &[], false, 1).unwrap();
    let opts = options.iter().map(|o| o.to_string()).collect();
    let ask = Ask::new("ask-1", text, opts, "s-asker", 2).unwrap();
    let task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_ask(ask.clone())?;
            Ok(true)
        })
        .unwrap();
    let mut sessions = Sessions::open(home).unwrap();
    let id = sessions
        .ask_item("s-asker", &task, task.ask.as_ref().unwrap())
        .unwrap();
    (sessions, id, task.id)
}

fn answered(home: &std::path::Path, task: &str) -> (bool, Vec<String>) {
    let ledger = Ledger::open(home);
    let open = ledger
        .list()
        .unwrap()
        .into_iter()
        .any(|t| t.id == task && t.ask.is_some());
    let lines = ledger
        .owed_wakes()
        .unwrap()
        .into_iter()
        .map(|w| w.line)
        .collect();
    (open, lines)
}

#[test]
fn item_ask_takes_option_two() {
    let home = scratch("option");
    let (mut sessions, id, task) = asked(&home, "Which way?", &["Left", "Middle", "Right"]);
    let reply = answer_item_ask(&mut sessions, &id, &Answer::Choose { index: 2 });
    assert!(matches!(reply, Ok(Some(_))), "{reply:?}");
    let (open, lines) = answered(&home, &task);
    assert!(!open);
    assert!(lines.iter().any(|l| l.ends_with(": Right")), "{lines:?}");
    assert!(sessions.queue.owner_decision(&id).is_none());
    // An index past the options is refused and leaves the question open.
    let (mut sessions, id, _) = asked(&scratch("past"), "Which way?", &["Left"]);
    assert!(answer_item_ask(&mut sessions, &id, &Answer::Choose { index: 1 }).is_err());
    assert!(sessions.queue.owner_decision(&id).is_some());
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn item_ask_takes_free_text() {
    let home = scratch("text");
    let (mut sessions, id, task) = asked(&home, "Which way?", &["Left"]);
    let words = Answer::ChooseWith {
        index: 1,
        text: "Neither: go\u{E0041} around".into(),
    };
    let reply = answer_item_ask(&mut sessions, &id, &words);
    assert!(matches!(reply, Ok(Some(_))), "{reply:?}");
    let (open, lines) = answered(&home, &task);
    assert!(!open);
    assert!(
        lines.iter().any(|l| l.ends_with(": Neither: go  around")),
        "{lines:?}"
    );
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn ask_text_drops_hidden_tag_characters() {
    let ask = Ask::new(
        "a1",
        "Ship\u{E0049}\u{E0047}\u{E004E} now?\u{202E}",
        vec!["Y\u{E0041}es".into()],
        "s1",
        1,
    )
    .unwrap();
    assert_eq!(ask.text, "Ship now?");
    assert_eq!(ask.options, ["Yes"]);
    // Lines stay: a question may have more than one.
    let ask = Ask::new("a2", "One\nTwo", vec![], "s1", 1).unwrap();
    assert_eq!(ask.text, "One\nTwo");
}

#[test]
fn a_stale_item_answer_is_refused_not_dropped() {
    let home = scratch("stale");
    let (mut sessions, id, task) = asked(&home, "Which way?", &["Left"]);
    // The task asks something else before the owner answers the first question.
    let next = Ask::new("ask-2", "Which colour?", vec![], "s-asker", 3).unwrap();
    Ledger::open(&home)
        .change_task_with_wakes(&task, |t, _| {
            t.set_ask(next.clone())?;
            Ok(true)
        })
        .unwrap();
    let words = Answer::ChooseWith {
        index: 1,
        text: "Go left".into(),
    };
    let reply = answer_item_ask(&mut sessions, &id, &words);
    assert_eq!(
        reply.err().as_deref(),
        Some("this question is no longer open")
    );
    // The new question stays open and nothing was sent as its answer.
    let (open, lines) = answered(&home, &task);
    assert!(open);
    assert!(!lines.iter().any(|l| l.contains("Go left")), "{lines:?}");
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn ask_text_drops_control_characters() {
    let ask = Ask::new(
        "a1",
        "Ship\u{1b}[2J now\u{0}?\nReally?",
        vec!["Y\u{1b}es\u{0}".into()],
        "s1",
        1,
    )
    .unwrap();
    assert_eq!(ask.text, "Ship[2J now?\nReally?");
    assert_eq!(ask.options, ["Yes"]);
    // A task's ask set directly is cleaned the same way.
    let home = scratch("control");
    let ledger = Ledger::open(&home);
    let (task, _) = ledger.make(&home, None, "Pick", &[], false, 1).unwrap();
    let raw = Ask {
        id: "a2".into(),
        text: "Go\u{1b}\u{0}\u{E0041} on?".into(),
        options: vec![],
        by: "s1".into(),
        at: 1,
    };
    let task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_ask(raw.clone())?;
            Ok(true)
        })
        .unwrap();
    assert_eq!(task.ask.unwrap().text, "Go on?");
    let _ = std::fs::remove_dir_all(home);
}
