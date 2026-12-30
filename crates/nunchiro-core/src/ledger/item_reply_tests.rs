//! Item questions (`nunchiro task ask`) are answered in the chat: any option by its index, or the owner's own words.
use super::*;
use crate::queue::Answer;
use crate::sessions::Sessions;
use serde_json::{Value, json};
use std::path::PathBuf;

#[test]
fn answer_store_keeps_a_damaged_file_and_takes_the_next_answer() {
    for bad in [
        "{",
        r#"{"version":2,"rows":[]}"#,
        r#"{"version":1,"rows":[{}]}"#,
    ] {
        let home = scratch("damage");
        let (mut core, card, task) = asked(&home, "Which?", &["Right"]);
        std::fs::write(home.join("task-answers.json"), bad).unwrap();
        answer_item_ask(&mut core, &card, &Answer::Choose { index: 0 }).unwrap();
        assert_eq!(answered(&home, &task), (false, vec!["Right".into()]));
        assert!(core.queue.owner_decision(&card).is_none());
        let kept: Vec<String> = std::fs::read_dir(&home)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains("task-answers.json."))
            .map(|p| std::fs::read_to_string(p).unwrap())
            .collect();
        assert_eq!(kept, [bad], "the damaged file is kept as it was");
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn answer_store_refuses_words_that_no_terminal_takes() {
    let home = scratch("refused");
    let (mut core, _, task) = asked(&home, "Which?", &["Right"]);
    let mut open = Ledger::open(&home).list().unwrap().remove(0);
    let mut ask = open.ask.take().unwrap();
    // An option that came in without the cleaning of `Ask::new`.
    ask.options = vec![format!("Ri{}ght", char::from(0x85))];
    let card = core.ask_item("s-asker", &open, &ask).unwrap();
    let refused = answer_item_ask(&mut core, &card, &Answer::Choose { index: 0 });
    assert_eq!(refused.err().as_deref(), Some("invalid send text"));
    assert_eq!(answered(&home, &task), (true, vec![]));
    assert!(core.queue.owner_decision(&card).is_some());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn answer_store_follows_a_project_that_moved() {
    let home = scratch("moved");
    let (mut core, card, _) = asked(&home, "Which?", &["Right"]);
    answer_item_ask(&mut core, &card, &Answer::Choose { index: 0 }).unwrap();
    let (old, new) = (home.join("proj"), home.join("new"));
    let add = json!({"op": "tree_edit", "edit": {"op": "add", "project": old, "added": true}});
    core.handle(serde_json::from_value(add).unwrap()).unwrap();
    std::fs::rename(&old, &new).unwrap();
    let core = std::sync::Mutex::new(core);
    let (from, to) = (old.to_str().unwrap(), new.to_str().unwrap());
    crate::sessions::locate::serve(&core, from, to).unwrap();
    assert_eq!(rows(&home)[0]["place"], to);
    drop(core);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn answer_store_survives_each_save_and_an_older_ledger() {
    for stage in 0..4 {
        let home = scratch("recover");
        crate::team::mark_outside(&home, "s-asker", crate::team::Source::Web).unwrap();
        let (mut core, card, task) = asked(&home, "Which?", &["Right"]);
        let ledger = Ledger::open(&home);
        let ask = ledger.list().unwrap().remove(0).ask.unwrap();
        let row = json!({"task":task, "place":home.join("proj"), "ask":ask,"answer":"Right",
            "state":if stage==3 {"sent"} else {"waiting"}, "send_id":(stage==3).then_some("answer-a"),
            "incarnation":(stage==3).then_some("old")});
        std::fs::write(
            home.join("task-answers.json"),
            json!({"version":1,"rows":[row]}).to_string(),
        )
        .unwrap();
        if stage > 0 {
            ledger
                .change_task_with_wakes(&task, |t, _| {
                    t.ask = None;
                    Ok(true)
                })
                .unwrap();
        }
        if stage > 1 {
            core.queue.answer_owner(|i| i.id == card).unwrap();
        }
        drop(core);
        let core = Sessions::open(&home).unwrap();
        assert!(
            ledger.list().unwrap()[0].ask.is_none(),
            "saved question still open"
        );
        assert!(core.queue.owner_decision(&card).is_none(), "stale card");
        // The task took the answer itself in every later stage, so only here does the start write it on the card.
        let on_card = || {
            let notes = ledger.list().unwrap().remove(0).notes;
            let words = notes.into_iter().map(|n| (n.text, n.role, n.outside));
            words.collect::<Vec<_>>()
        };
        let mark = Some(crate::team::Source::Web);
        let expected = match stage {
            0 => vec![("Which? → Right".to_string(), "answer".to_string(), mark)],
            _ => vec![],
        };
        assert_eq!(on_card(), expected, "stage {stage}");
        assert_eq!(
            rows(&home)[0]["state"],
            if stage == 3 { "not_sure" } else { "waiting" }
        );
        drop(core);
        let path = home.join("ledger.json");
        let mut old: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("answers");
        std::fs::write(path, old.to_string()).unwrap();
        let core = Sessions::open(&home).unwrap();
        assert_eq!(rows(&home).len(), 1);
        assert_eq!(rows(&home)[0]["answer"], "Right");
        assert_eq!(on_card(), expected, "stage {stage}, second start");
        drop(core);
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn answer_store_lets_the_core_start_without_a_readable_ledger() {
    let home = scratch("no-ledger");
    let (core, _, task) = asked(&home, "Which?", &["Right"]);
    let ask = Ledger::open(&home).list().unwrap().remove(0).ask.unwrap();
    drop(core);
    let row = json!({"task": task, "place": home.join("proj"), "ask": ask, "answer": "Right",
        "state": "sent", "send_id": "answer-a", "incarnation": "old"});
    let file = json!({"version": 1, "rows": [row]}).to_string();
    std::fs::write(home.join("task-answers.json"), file).unwrap();
    std::fs::write(home.join("ledger.json"), "{").unwrap();
    let core = Sessions::open(&home).unwrap();
    assert_eq!(rows(&home)[0]["state"], "not_sure");
    drop(core);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn answer_store_keeps_identical_words_on_two_tasks_and_a_newer_card() {
    let home = scratch("distinct");
    let (mut core, card, first) = asked(&home, "First?", &["Right"]);
    let ledger = Ledger::open(&home);
    let choice = Answer::Choose { index: 0 };
    answer_item_ask(&mut core, &card, &choice).unwrap();
    let (second, _) = ledger
        .make(&home.join("proj"), None, "Next", &[], false, 3)
        .unwrap();
    for (task, id) in [(&second.id, "ask-2"), (&first, "ask-3")] {
        let ask = Ask::new(id, "Next?", vec!["Right".into()], "s-asker", 4).unwrap();
        let t = ledger
            .change_task_with_wakes(task, |t, _| {
                t.set_ask(ask.clone())?;
                Ok(true)
            })
            .unwrap();
        let card = core.ask_item("s-asker", &t, &ask).unwrap();
        if task == &second.id {
            answer_item_ask(&mut core, &card, &choice).unwrap();
        }
    }
    drop(core);
    let core = Sessions::open(&home).unwrap();
    assert!(core.queue.card_of_ask(&first, "ask-3").is_some());
    assert_eq!(rows(&home).len(), 2, "distinct answers");
    assert_eq!(answered(&home, &first), (true, vec!["Right".into()]));
    assert_eq!(answered(&home, &second.id), (false, vec!["Right".into()]));
    std::fs::remove_dir_all(home).unwrap();
}

fn rows(home: &std::path::Path) -> Vec<Value> {
    let Ok(bytes) = std::fs::read(home.join("task-answers.json")) else {
        return vec![];
    };
    serde_json::from_slice::<Value>(&bytes).unwrap()["rows"]
        .as_array()
        .unwrap()
        .clone()
}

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
    assert!(
        ledger.owed_wakes().unwrap().is_empty(),
        "answer entered the wake queue"
    );
    let lines = rows(home)
        .iter()
        .filter(|r| r["task"] == task)
        .map(|r| r["answer"].as_str().unwrap().to_owned())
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
    assert_eq!(lines, ["Right"]);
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
    assert_eq!(lines, ["Neither: go around"]);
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
        conversation: None,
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
