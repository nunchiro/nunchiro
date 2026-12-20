use super::{KidState, Kids, fold};
use crate::api::AgentKind;
use serde_json::{Value, json};

fn append(kids: &mut Kids, v: Value) {
    fold(AgentKind::Claude, &v, kids);
}

fn launch() -> Kids {
    let mut kids = Kids::default();
    append(
        &mut kids,
        json!({"type":"assistant","timestamp":"2026-12-01T00:00:00Z","message":{"content":[
            {"type":"tool_use","id":"one","name":"Task"},{"type":"tool_use","id":"two","name":"Agent"}
        ]}}),
    );
    kids
}

#[test]
fn async_results_wait_for_their_own_completion() {
    for marker in [
        json!({"is_async":true}),
        json!({"content":[{"type":"text","text":"Async agent launched"}]}),
        json!({"content":"Async agent launched"}),
    ] {
        let mut kids = launch();
        let mut result = marker;
        result["type"] = "tool_result".into();
        result["tool_use_id"] = "one".into();
        append(
            &mut kids,
            json!({"type":"user","message":{"content":[result,{"type":"tool_result","tool_use_id":"two","content":"finished"}]}}),
        );
        assert_eq!(kids.kids[0].state, KidState::Working);
        assert_eq!(kids.kids[1].state, KidState::Done);
        append(
            &mut kids,
            json!({"type":"user","message":{"content":"<task-notification><task-id>one</task-id><status>failed</status>"}}),
        );
        assert_eq!(kids.kids[0].state, KidState::Failed);
    }
}

#[test]
fn background_id_maps_back_to_its_launch() {
    for record in [
        json!({"type":"attachment","attachment":{"type":"queued_command","prompt":"<task-notification><task-id>worker</task-id><status>completed</status>"}}),
        json!({"type":"user","message":{"content":[{"type":"text","text":"Another Claude session sent a message: <agent-message from=\"worker\">[Subagent hand-back] done</agent-message>"}]}}),
    ] {
        let mut kids = launch();
        let result = json!({"type":"user","toolUseResult":{"agentId":"worker","isAsync":true},"message":{"content":[{"type":"tool_result","tool_use_id":"one"}]}});
        append(&mut kids, result.clone());
        assert_eq!(kids.kids[0].state, KidState::Working);
        append(&mut kids, record);
        append(&mut kids, result);
        assert_eq!(kids.kids[0].state, KidState::Done);
        assert_eq!(kids.kids[1].state, KidState::Unknown);
    }
}
