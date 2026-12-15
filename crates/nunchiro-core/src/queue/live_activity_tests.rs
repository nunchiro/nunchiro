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

    // Set again then PostToolUseFailure clears it too.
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
    q.observe("s", "PostToolUseFailure", &json!({}), "hook", t0 + 2_350)
        .unwrap();
    assert_eq!(q.attention("s").activity, None);

    // Set again then Stop clears it too.
    q.observe(
        "s",
        "PreToolUse",
        &json!({ "tool_name": "Grep", "tool_input": { "pattern": "ChildCounts" } }),
        "hook",
        t0 + 2_375,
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
    let bearer = ["Bearer", "supersecret999"].join(" ");
    let auth_hdr = ["Authorization", &bearer].join(": ");
    let user_pass = ["user", "pass"].join(":");
    let api_kv = ["api_key", "abc123"].join("=");
    let tok_kv = ["token", "mysecret123"].join("=");
    let sk_tok = ["sk", "1234567890abcdef"].join("-");
    let secret_cmd = format!(
        "curl -H '{auth_hdr}' https://{user_pass}@api.example.com/v1?{api_kv} {tok_kv} {sk_tok}"
    );
    let formatted = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": secret_cmd }
    }))
    .unwrap();
    assert!(formatted.chars().count() <= ACTIVITY_MAX_CHARS);
    assert!(!formatted.contains("supersecret999"));
    assert!(!formatted.contains(&user_pass));
    assert!(!formatted.contains(&api_kv));
    assert!(!formatted.contains("mysecret123"));
    assert!(!formatted.contains(&sk_tok));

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
fn activity_redacts_space_separated_secret_flags_and_hyphenated_keys() {
    // Space-separated secret flags (--password, --token, -password) redact the following value,
    // while non-secret short flags like -p (cargo test -p core) stay untouched.
    let pw_flag = ["--password", "hunter2"].join(" ");
    let tok_flag = ["--token", "abc123"].join(" ");
    let spw_flag = ["-password", "secret99"].join(" ");
    let auth_flag = ["--auth-token", "tok456"].join(" ");
    let cmd = format!("cli {pw_flag} {tok_flag} {spw_flag} {auth_flag}");
    let formatted = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": cmd }
    }))
    .unwrap();
    assert!(
        !formatted.contains("hunter2"),
        "leaked password: {formatted}"
    );
    assert!(!formatted.contains("abc123"), "leaked token: {formatted}");
    assert!(
        !formatted.contains("secret99"),
        "leaked -password: {formatted}"
    );
    assert!(
        !formatted.contains("tok456"),
        "leaked --auth-token: {formatted}"
    );
    assert!(formatted.contains("--password [redacted]"));
    assert!(formatted.contains("--token [redacted]"));

    // Hyphenated secret keys in headers and key=value pairs.
    let hdr_k = ["X-Api-Key", "secretkey1"].join(": ");
    let ak2 = ["api-key", "secretkey2"].join("=");
    let at3 = ["access-token", "secretkey3"].join("=");
    let header_cmd = format!("curl -H \"{hdr_k}\" {ak2} {at3}");
    let header_fmt = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": header_cmd }
    }))
    .unwrap();
    assert!(
        !header_fmt.contains("secretkey1"),
        "leaked X-Api-Key: {header_fmt}"
    );
    assert!(
        !header_fmt.contains("secretkey2"),
        "leaked api-key: {header_fmt}"
    );
    assert!(
        !header_fmt.contains("secretkey3"),
        "leaked access-token: {header_fmt}"
    );
    assert!(header_fmt.contains("api-key=[redacted]"));
    assert!(header_fmt.contains("access-token=[redacted]"));
}

#[test]
fn activity_strips_home_usernames_from_flag_values_and_compact_paths() {
    // Flag values containing home paths after `=`.
    let flag_cmd = "aws --config=/Users/alice/.aws/credentials --file=/home/alice/foo"; // personal-data-ok
    let flag_fmt = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": flag_cmd }
    }))
    .unwrap();
    assert!(
        !flag_fmt.contains("alice"),
        "leaked home username: {flag_fmt}"
    );
    assert!(flag_fmt.contains("--config=.aws/credentials"), "{flag_fmt}");
    assert!(flag_fmt.contains("--file=~/foo"), "{flag_fmt}");

    // Standalone home directory path and direct child under home directory.
    let cd_fmt = format_tool_activity(&json!({
        "tool_name": "Bash",
        "tool_input": { "command": "cd /Users/alice" }
    }))
    .unwrap();
    assert_eq!(cd_fmt, "Bash: cd ~");

    let read_fmt = format_tool_activity(&json!({
        "tool_name": "Read",
        "tool_input": { "file_path": "/Users/alice/a.rs" }
    }))
    .unwrap();
    assert!(
        !read_fmt.contains("alice"),
        "leaked username in file_path: {read_fmt}"
    );
    assert_eq!(read_fmt, "Read: ~/a.rs");

    let linux_read = format_tool_activity(&json!({
        "tool_name": "Read",
        "tool_input": { "file_path": "/home/alice/notes.md" } // personal-data-ok
    }))
    .unwrap();
    assert!(
        !linux_read.contains("alice"),
        "leaked Linux username in file_path: {linux_read}"
    );
    assert_eq!(linux_read, "Read: ~/notes.md");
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
