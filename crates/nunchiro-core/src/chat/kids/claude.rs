//! Completion evidence for a Claude launch. Background task ids differ from the parent tool id.
use super::{KidState, Kids, failed_result, text_of};
use serde_json::Value;

fn launched(block: &Value, result: &Value) -> bool {
    let marker = |v: &Value| text_of(v).trim_start().starts_with("Async agent launched");
    block["is_async"] == true
        || result["isAsync"] == true
        || result["is_async"] == true
        || result["status"] == "async_launched"
        || marker(&block["content"])
        || block["content"]
            .as_array()
            .is_some_and(|a| a.iter().any(marker))
}

pub(super) fn result(record: &Value, block: &Value, kids: &mut Kids) {
    let Some(kid) = kids.kids.iter_mut().find(|k| block["tool_use_id"] == k.id) else {
        return;
    };
    let result = &record["toolUseResult"];
    if block["is_error"] == true || failed_result(&block["content"]) {
        kid.state = KidState::Failed;
    } else if launched(block, result) {
        if kid.state == KidState::Unknown {
            kid.state = KidState::Working;
        }
        for id in ["agentId", "backgroundTaskId"]
            .iter()
            .filter_map(|k| result[*k].as_str())
        {
            kids.launches.insert(id.into(), kid.id.clone());
        }
    } else if matches!(kid.state, KidState::Unknown | KidState::Working) {
        kid.state = KidState::Done;
    }
}

fn completion(text: &str) -> Option<(&str, KidState)> {
    let text = text.trim_start();
    if text.starts_with("<task-notification>") {
        let id = super::super::tagged(text, "tool-use-id")
            .or_else(|| super::super::tagged(text, "task-id"))?;
        let state = match super::super::tagged(text, "status")? {
            "completed" => KidState::Done,
            "failed" | "killed" => KidState::Failed,
            _ => return None,
        };
        return Some((id, state));
    }
    let message = text
        .strip_prefix("Another Claude session sent a message:")
        .unwrap_or(text)
        .trim_start();
    let (attrs, body) = message.strip_prefix("<agent-message ")?.split_once('>')?;
    if !body.trim_start().starts_with("[Subagent hand-back]") {
        return None;
    }
    let id = attrs.split_whitespace().find_map(|a| {
        let (key, value) = a.split_once('=')?;
        matches!(key, "tool-use-id" | "agent-id" | "from").then(|| value.trim_matches('"'))
    })?;
    Some((id, KidState::Done))
}

pub(super) fn notification(record: &Value, kids: &mut Kids) {
    if kids.kids.is_empty() {
        return;
    }
    let mut finish = |text: &str| {
        if let Some((id, state)) = completion(text) {
            let launch = kids.launches.get(id).map_or(id, String::as_str);
            if let Some(kid) = kids.kids.iter_mut().find(|k| {
                k.id == launch && matches!(k.state, KidState::Unknown | KidState::Working)
            }) {
                kid.state = state;
            }
        }
    };
    if record["type"] == "attachment" && record["attachment"]["type"] == "queued_command" {
        if let Some(prompt) = record["attachment"]["prompt"].as_str() {
            finish(prompt);
        }
    } else if record["type"] == "user" {
        let content = &record["message"]["content"];
        if let Some(text) = content.as_str() {
            finish(text);
        }
        for block in content.as_array().into_iter().flatten() {
            if let Some(text) = block.as_str().or_else(|| block["text"].as_str()) {
                finish(text);
            }
        }
    }
}
