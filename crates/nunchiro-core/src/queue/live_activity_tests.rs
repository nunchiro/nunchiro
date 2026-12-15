use super::{ACTIVITY_MAX_CHARS, format_tool_activity};
use crate::api::AgentKind;
use crate::queue::{Attention, Queue, now_ms};
use crate::store;
use serde_json::json;
use std::fs;
use std::path::PathBuf;

fn scratch_home(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-live-act-{tag}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn activity_populates_throttles_and_clears_on_post_tool_and_stop() {
    let home = scratch_home("lifecycle");
    let mut q = Queue::open(&home).unwrap();
    let t0 = now_ms();
    q.register("s", AgentKind::Claude, t0).unwrap();
    q.observe("s", "UserPromptSubmit", &json!({}), "hook", t0 + 10)
        .unwrap();
    assert_eq!(q.attention("s").activity, None);

    // PreToolUse sets concise activity.
    q.observe(
        "s",
        "PreToolUse",
        &json!({ "tool_name": "Bash", "tool_input": { "command": "cargo test -p core\necho ignored" } }),
        "hook",
        t0 + 1_000,
    )
    .unwrap();
    assert_eq!(
        q.attention("s").activity.as_deref(),
        Some("Bash: cargo test -p core")
    );

    // Within 1 s, subsequent PreToolUse is throttled.
    q.observe(
        "s",
        "PreToolUse",
        &json!({ "tool_name": "Read", "tool_input": { "file_path": "/repo/src/lib.rs" } }),
        "hook",
        t0 + 1_500,
    )
    .unwrap();
    assert_eq!(
        q.attention("s").activity.as_deref(),
        Some("Bash: cargo test -p core")
    );

    // After 1 s, PreToolUse updates.
    q.observe(
        "s",
        "PreToolUse",
        &json!({ "tool_name": "Read", "tool_input": { "file_path": "/repo/src/lib.rs" } }),
        "hook",
        t0 + 2_100,
    )
    .unwrap();
    assert_eq!(
        q.attention("s").activity.as_deref(),
        Some("Read: src/lib.rs")
    );

    // PostToolUse clears immediately even within 1 s.
    q.observe("s", "PostToolUse", &json!({}), "hook", t0 + 2_200)
        .unwrap();
    assert_eq!(q.attention("s").activity, None);

    // Set again then Stop clears it too.
    q.observe(
        "s",
        "PreToolUse",
        &json!({ "tool_name": "Grep", "tool_input": { "pattern": "ChildCounts" } }),
        "hook",
        t0 + 2_300,
    )
    .unwrap();
    assert_eq!(
        q.attention("s").activity.as_deref(),
        Some("Grep: ChildCounts")
    );
    q.observe("s", "Stop", &json!({}), "hook", t0 + 2_400)
        .unwrap();
    assert_eq!(q.attention("s").activity, None);

    // Shown-only: never persisted to queue.json.
    let saved = fs::read_to_string(home.join("queue.json")).unwrap();
    assert!(!saved.contains("\"activity\""));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn activity_redacts_secrets_bounds_length_and_omits_none() {
    let secret_cmd = "curl -H 'Authorization: Bearer supersecret999' https://user:pass@api.example.com/v1?api_key=abc123 token=mysecret123 sk-1234567890abcdef";
    let formatted = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": secret_cmd }
    }))
    .unwrap();
    assert!(formatted.chars().count() <= ACTIVITY_MAX_CHARS);
    assert!(!formatted.contains("supersecret999"));
    assert!(!formatted.contains("user:pass"));
    assert!(!formatted.contains("api_key=abc123"));
    assert!(!formatted.contains("mysecret123"));
    assert!(!formatted.contains("sk-1234567890abcdef"));

    // Very long command truncates cleanly to <= 80 chars with ellipsis.
    let long = "a".repeat(200);
    let bounded = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": long }
    }))
    .unwrap();
    assert_eq!(bounded.chars().count(), ACTIVITY_MAX_CHARS);
    assert!(bounded.ends_with('…'));

    // Omitted when None on wire.
    let wire = serde_json::to_value(Attention::default()).unwrap();
    assert!(wire.get("activity").is_none());
}

#[test]
fn subagent_hooks_track_running_count_without_disk_io() {
    let home = scratch_home("subagents");
    let mut q = Queue::open(&home).unwrap();
    let t0 = now_ms();
    q.register("s", AgentKind::Claude, t0).unwrap();
    q.observe(
        "s",
        "SubagentStart",
        &json!({ "agent_id": "sub-1" }),
        "hook",
        t0 + 10,
    )
    .unwrap();
    q.observe(
        "s",
        "SubagentStart",
        &json!({ "agent_id": "sub-2" }),
        "hook",
        t0 + 20,
    )
    .unwrap();
    assert_eq!(q.running_subagents("s"), 2);
    q.observe(
        "s",
        "SubagentStop",
        &json!({ "agent_id": "sub-1" }),
        "hook",
        t0 + 30,
    )
    .unwrap();
    assert_eq!(q.running_subagents("s"), 1);
    q.observe("s", "Stop", &json!({}), "hook", t0 + 40).unwrap();
    assert_eq!(q.running_subagents("s"), 0);
    fs::remove_dir_all(home).unwrap();
}
