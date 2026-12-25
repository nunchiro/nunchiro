//! OUTWARD-MEANING-01 in the registry: how often a stopped command goes back to its agent before the owner's card.
use super::*;
use serde_json::{Value, json};

fn says(core: &mut Sessions, id: &str, event: &str, payload: Value) -> Response {
    core.handle(Request::Session(crate::api::SessionReq::Hook {
        id: id.into(),
        event: event.into(),
        payload,
    }))
}

/// The core's answers to the next stopped commands: `r` it goes back, `c` it is a card.
fn answers(core: &mut Sessions, id: &str, turn: &Value, count: usize) -> String {
    let one = |_| match says(core, id, "OutwardStopped", turn.clone()) {
        Ok(Reply::HookDecision { decision: Some(d) }) if d == json!({"outward": "return"}) => 'r',
        Ok(Reply::HookDecision { decision: Some(d) }) if d == json!({"outward": "card"}) => 'c',
        other => panic!("{other:?}"),
    };
    (0..count).map(one).collect()
}

fn finish_a_turn(core: &mut Sessions, id: &str) {
    let before = core.queue.attention(id).completion_seq;
    says(core, id, "UserPromptSubmit", json!({"prompt": "go"})).unwrap();
    says(core, id, "Stop", json!({})).unwrap();
    assert_eq!(core.queue.attention(id).completion_seq, before + 1);
}

/// Twice in one turn, by the name that Claude (`prompt_id`) or Codex (`turn_id`) gives it, then the card.
#[test]
fn a_stopped_command_goes_back_twice_in_a_turn() {
    let mut f = unobserved("outward-back", b"ready\r\n");
    for turn in [
        json!({"prompt_id": "p1"}),
        json!({"prompt_id": "p2"}),
        json!({"turn_id": "t1"}),
        json!({"prompt_id": null, "turn_id": "t2"}),
    ] {
        assert_eq!(answers(&mut f.core, &f.id, &turn, 4), "rrcc", "{turn}");
    }
    assert!(f.core.queue.items().is_empty(), "the hook raises the card");
}

/// A call that names no turn counts in the turn that the core knows by its finished ones. So its returns come back with
/// the next turn and never without one.
#[test]
fn a_call_without_a_turn_counts_by_the_finished_turns() {
    let mut f = unobserved("outward-noturn", b"ready\r\n");
    assert_eq!(answers(&mut f.core, &f.id, &json!({}), 5), "rrccc");
    for _ in 0..2 {
        finish_a_turn(&mut f.core, &f.id);
        assert_eq!(answers(&mut f.core, &f.id, &json!({}), 3), "rrc");
    }
    // A second end of the same turn is no new turn.
    says(&mut f.core, &f.id, "Stop", json!({})).unwrap();
    assert_eq!(answers(&mut f.core, &f.id, &json!({}), 2), "cc");
}

/// Calls with a turn and calls without one share the count of the turn, in every order. A name that is empty, no text or
/// very long is no name.
#[test]
fn calls_with_and_without_a_turn_share_one_count() {
    let mut f = unobserved("outward-mixed", b"ready\r\n");
    let named = json!({"prompt_id": "p1"});
    assert_eq!(answers(&mut f.core, &f.id, &named, 1), "r");
    assert_eq!(answers(&mut f.core, &f.id, &json!({}), 1), "r");
    for other in [
        json!({}),
        named,
        json!({"prompt_id": ""}),
        json!({"turn_id": 7}),
        json!({"prompt_id": "p".repeat(5000)}),
        json!({"prompt_id": "q".repeat(5000)}),
        json!({"prompt_id": "p1"}),
        json!({}),
    ] {
        assert_eq!(answers(&mut f.core, &f.id, &other, 1), "c");
    }
}

/// Another session in the same turn has its own two returns, and gives none back to the first one.
#[test]
fn each_session_has_its_own_count() {
    let mut f = unobserved("outward-two", b"ready\r\n");
    let script = f.home.join("flood.sh");
    let mut launch = f
        .core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: f.home.to_path_buf(),
            worktree: false,
            label: String::new(),
            args: vec![script.to_str().unwrap().into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let second = f.core.start(&launch).unwrap().id;
    launch.committed = true;
    for turn in [json!({"prompt_id": "p1"}), json!({"prompt_id": "p2"})] {
        assert_eq!(answers(&mut f.core, &f.id, &turn, 3), "rrc");
        assert_eq!(answers(&mut f.core, &second, &turn, 3), "rrc");
        assert_eq!(answers(&mut f.core, &f.id, &turn, 1), "c");
    }
    finish_a_turn(&mut f.core, &f.id);
    assert_eq!(answers(&mut f.core, &second, &json!({}), 1), "c");
}
