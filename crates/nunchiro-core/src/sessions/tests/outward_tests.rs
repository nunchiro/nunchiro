//! In the registry: how often a stopped command goes back to its agent before the owner's card.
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

/// Twice in one turn, then the card. The turn is the core's own count of finished ones, so the returns come back with
/// the next turn and never without one.
#[test]
fn a_stopped_command_goes_back_twice_in_a_turn() {
    let mut f = unobserved("outward-back", b"ready\r\n");
    assert_eq!(answers(&mut f.core, &f.id, &json!({}), 5), "rrccc");
    for _ in 0..2 {
        finish_a_turn(&mut f.core, &f.id);
        assert_eq!(answers(&mut f.core, &f.id, &json!({}), 3), "rrc");
    }
    // A second end of the same turn is no new turn.
    says(&mut f.core, &f.id, "Stop", json!({})).unwrap();
    assert_eq!(answers(&mut f.core, &f.id, &json!({}), 2), "cc");
    assert!(f.core.queue.items().is_empty(), "the hook raises the card");
}

/// Nothing that the caller says of its turn is read: no name and no number starts a new count.
#[test]
fn a_caller_cannot_start_a_new_count() {
    let mut f = unobserved("outward-names", b"ready\r\n");
    assert_eq!(
        answers(&mut f.core, &f.id, &json!({"turn_id": "t0"}), 2),
        "rr"
    );
    for turn in [
        json!({"prompt_id": "p1"}),
        json!({"turn_id": "t1"}),
        json!({"prompt_id": "p2", "completion_seq": 99, "turn": 99}),
        json!({}),
    ] {
        assert_eq!(answers(&mut f.core, &f.id, &turn, 1), "c", "{turn}");
    }
}

/// A session's token asks for that session only: another one's returns are not used up and not read.
#[test]
fn a_token_asks_only_for_its_own_session() {
    let mut f = unobserved("outward-token", b"ready\r\n");
    let ask = |id: &str| {
        Request::Session(crate::api::SessionReq::Hook {
            id: id.into(),
            event: "OutwardStopped".into(),
            payload: json!({}),
        })
    };
    f.core.entries.get_mut(&f.id).unwrap().token = Some("own".into());
    assert!(f.core.authorize_hook("own", &ask(&f.id)));
    assert!(!f.core.authorize_hook("other", &ask(&f.id)));
    assert!(!f.core.authorize_hook("own", &ask("another")));
    assert!(says(&mut f.core, "another", "OutwardStopped", json!({})).is_err());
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
    let none = json!({});
    assert_eq!(answers(&mut f.core, &f.id, &none, 3), "rrc");
    assert_eq!(answers(&mut f.core, &second, &none, 3), "rrc");
    assert_eq!(answers(&mut f.core, &f.id, &none, 1), "c");
    finish_a_turn(&mut f.core, &f.id);
    assert_eq!(answers(&mut f.core, &second, &none, 1), "c");
    assert_eq!(answers(&mut f.core, &f.id, &none, 3), "rrc");
}

/// An agent that stopped reading cannot be told that its command goes back. The owner gets the card, so the request is
/// never without an answer. What the card cannot show whole is still no card.
#[test]
fn a_stopped_command_is_a_card_when_the_agent_cannot_be_told() {
    let home = scratch("outward-deaf");
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(&home).unwrap();
    let (id, log) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &[]);
    let long = format!("true {}\ntrue npm publish", "a".repeat(4100));
    let script = "true\ntrue npm publish";
    let sh = |script: &str| json!({"command": "/bin/sh", "args": ["-c", script]});
    let text = format!("terminal-deaf:{}", json!([sh(&long), sh(script)]));
    core.send("user", &id, text, vec!["enter".into()], false)
        .unwrap();
    core.deliver().unwrap();
    let pause = || std::thread::sleep(std::time::Duration::from_millis(20));
    let start = std::time::Instant::now();
    while !fs::read_to_string(&log).unwrap().contains("terminal-deaf") {
        assert!(start.elapsed().as_secs() < 20, "the agent got its prompt");
        pause();
    }
    // Now it reads nothing more: its pipe fills, then the queue behind it, until nothing goes in for 200 ms.
    let mut full = 0;
    while full < 10 {
        assert!(start.elapsed().as_secs() < 20, "the queue is full");
        let acp = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
        full = match acp.cancel(&mut core.queue) {
            Ok(()) => 0,
            Err(_) => full + 1,
        };
        if full > 0 {
            pause();
        }
    }
    for _ in 0..250 {
        core.tick().unwrap();
        if !core.queue.items_of(&id).is_empty() {
            break;
        }
        pause();
    }
    let texts: Vec<String> = (core.queue.items_of(&id).into_iter())
        .map(|item| item.text)
        .collect();
    assert_eq!(texts, [format!("Allow: /bin/sh -c {script}")]);
    let _ = core.handle(Request::Stop);
}
