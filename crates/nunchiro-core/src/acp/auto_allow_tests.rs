use super::outside::{call_reads, terminal_reads};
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
        clean20k = "cat <<'TXT'\n# " + ("a" * 20000) + "\nok\nTXT"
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
    elif m == "session/prompt":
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
    core.handle(crate::api::Request::Session(
        crate::api::SessionReq::AgentPrompt {
            id: sess.id.clone(),
            text: "go".into(),
        },
    ))
    .unwrap();
    let started = Instant::now();
    let mut got: BTreeMap<String, Value> = BTreeMap::new();
    let mut queued = Vec::new();
    while started.elapsed() < Duration::from_secs(10) {
        core.tick().unwrap();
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

/// A safe local ask, allowed by the core while the seat read nothing from outside.
fn safe_ask() -> Value {
    json!({
        "toolCall": {"title": "ls", "kind": "execute", "rawInput": {"command": "ls"}},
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
            queued.iter().any(|d| d.text == "Allow: ls"),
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
        "title": "Read web/src/Example.tsx", "status": "completed"});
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

    // Structured program text taints, whatever it says.
    let inline_py = json!({"kind": "execute", "title": "Run script",
        "rawInput": {"command": "python3", "args": ["-c", "print('git fetch origin')"]}});
    assert_eq!(
        call_reads(&inline_py, false, false, None),
        (Some(crate::team::Source::Web), false)
    );

    // A script file by name stays clean; an option behind it is the script's own.
    let script_py = json!({"kind": "execute", "title": "Run script",
        "rawInput": {"command": "python3", "args": ["scripts/check.py", "-c", "conf"]}});
    assert_eq!(call_reads(&script_py, false, false, None), (None, true));
}

/// The arguments in an agent's request are read by themselves too, whichever key holds them.
#[test]
fn each_argument_of_a_request_is_read_by_itself() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |raw: &Value, home| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    for home in [false, true] {
        for raw in [
            json!({"command": "npm", "args": ["--tag=wren; echo", "publish"]}),
            json!({"program": "npm", "args": ["publish", "wren --dry-run"]}),
            json!({"command": ["npm", "publish", "--dry-run wren"]}),
            json!({"argv": ["npm", "--tag=wren && grep", "publish", "."]}),
            json!({"call": {"cmd": "gh", "args": ["--lark=a; echo", "release", "create"]}}),
            json!({"command": ["git log", "npm publish"]}),
            json!({"args": ["git log", "npm publish"]}),
        ] {
            assert!(!allowed(&raw, home), "{raw}");
        }
        for raw in [
            json!({"command": "npm", "args": ["publish", "--dry-run"]}),
            json!({"command": ["bash", "-lc", "cd wren && grep -rn publish ."]}),
            json!({"command": "claude", "args": ["-p", "Create the file.\nThen read the release notes."]}),
            json!({"command": "cat > wren.md <<'E'\nwe publish\nE"}),
            json!({"command": "git log", "args": ["--grep", "publish"]}),
            json!({"command": "git grep -n", "args": ["publish", "crates"]}),
            json!({"cmd": "rg -n", "args": ["publish", "src"]}),
            json!({"command": "git commit", "args": ["-m", "publish notes"]}),
            json!({"command": "npm", "args": ["publish", "./my pkg", "--dry-run"]}),
            json!({"command": ["git", "log", "--grep", "publish it"]}),
            json!({"args": ["grep -rn publish ."]}),
        ] {
            assert!(allowed(&raw, home), "{raw}");
        }
    }
}

/// A list of command lines, and a line with its first words, ask no more often than the same words in one text.
#[test]
fn ordinary_lines_in_a_request_need_no_card() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |raw: &Value, home| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    let asked: Vec<Value> = [
        json!({"command": "git log crates/wren", "args": ["--grep", "publish"]}),
        json!({"command": "rg -n publish src/", "args": ["-g", "*.rs"]}),
        json!({"command": "git log --grep \"publish\"", "args": ["-n", "5"]}),
        json!({"command": "npm publish ./pkg", "args": ["--dry-run"]}),
        json!({"command": ["git log", "--grep", "publish"]}),
        json!({"command": ["git log", "--grep", "publish it"]}),
        json!({"command": ["npm publish", "--dry-run"]}),
        json!({"command": ["grep -rn publish .", "ls"]}),
        json!({"command": ["git log -3", "grep -rn publish ."]}),
        json!({"args": ["grep -rn publish .", "ls"]}),
    ]
    .into_iter()
    .filter(|raw| !allowed(raw, false) || !allowed(raw, true))
    .collect();
    assert!(asked.is_empty(), "{asked:#?}");
    for raw in [
        json!({"command": ["git log -3", "ls -la", "npm publish"]}),
        json!({"args": ["--tag=wren; echo", "publish"]}),
    ] {
        assert!(!allowed(&raw, false) && !allowed(&raw, true), "{raw}");
    }
}

/// The two quiet forms count only in the hook of a seat. A request asks for them in every form, alone and with more
/// beside them.
#[test]
fn the_quiet_forms_of_the_hook_ask_in_a_request() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |title: &str, raw: &Value, home| {
        let ask = json!({"toolCall": {"title": title, "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    let view = "gh repo view wren/lark --json visibility,isPrivate";
    let start = "nunchiro agent start wren --kind claude --prompt '1 << 2; publish'";
    let words = ["repo", "view", "wren/lark", "--json", "visibility"];
    let mut requests = vec![
        json!({"command": "gh", "args": words}),
        json!({"command": "gh repo view", "args": words[2..]}),
        json!({"command": "gh 2>/dev/null", "args": words}),
        json!({"command": ["gh", "repo", "view", "wren/lark", "--json", "visibility"]}),
        json!({"command": ["g\\h", "repo", "view", "wren/lark", "--json", "visibility"]}),
        json!({"command": ["nunchir\\o", "agent", "start", "wren", "--kind", "claude", "--prompt", "'1 << 2, publish'"]}),
    ];
    for line in [view, start] {
        requests.extend([
            json!({"command": line}),
            json!({"command": line, "description": "Do it", "cwd": "/wren", "timeout": 5000}),
            json!({"command": line, "web": true}),
            json!({"command": line, "arguments": ["--web"]}),
            json!({"command": line, "flags": "--kind shell"}),
            json!({"command": line, "options": {"kind": "shell"}}),
            json!({"command": line, "env": {"PATH": "/w/wren/bin"}}),
            json!({"command": line, "env": ["PATH=/w/wren/bin"]}),
            json!({"script": line, "args": ["--web"]}),
        ]);
    }
    let passed: Vec<Value> = requests
        .into_iter()
        .filter(|raw| {
            [false, true]
                .iter()
                .any(|h| allowed("Run a command", raw, *h))
        })
        .collect();
    assert!(passed.is_empty(), "{passed:#?}");
    for line in [view, start] {
        for home in [false, true] {
            assert!(!allowed(line, &json!({}), home), "{line}");
            assert!(!allowed(line, &json!("--web"), home), "{line}");
        }
    }
}

/// A list of arguments is read under each of its names as under `args`. Under the other names each text is also a command
/// of its own, so a text that is outward alone still asks there.
#[test]
fn arguments_under_another_name_are_read_as_args() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |raw: Value, home| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    let cases = [
        (
            json!("claude"),
            json!(["-p", "Create the file.\nThen read the release notes."]),
            true,
        ),
        (
            json!("bash"),
            json!(["-lc", "cd wren && grep -rn publish ."]),
            true,
        ),
        (
            json!(["bash", "-lc"]),
            json!(["cd wren && grep -rn publish ."]),
            true,
        ),
        (
            json!("cd wren && git log"),
            json!(["--grep", "to it"]),
            true,
        ),
        (
            json!("cargo publish --dry-run"),
            json!(["--manifest-path", "my crate/Cargo.toml"]),
            true,
        ),
        (Value::Null, json!(["grep -rn publish .", "ls"]), true),
        (
            Value::Null,
            json!(["cat > wren.md <<'E'\nwe publish\nE"]),
            true,
        ),
        (json!("npm"), json!(["--tag=wren; echo", "publish"]), false),
        (json!("npm"), json!(["publish", "wren --dry-run"]), false),
        (
            json!("gh"),
            json!(["pr", "create", "--title", "The new release"]),
            false,
        ),
        (Value::Null, json!(["--tag=wren; echo", "publish"]), false),
        (Value::Null, json!(["git log", "npm publish"]), false),
    ];
    let mut wrong = Vec::new();
    for (command, list, right) in cases {
        for key in ["args", "arguments", "flags"] {
            for home in [false, true] {
                let raw = json!({"command": command, key: list});
                if allowed(raw.clone(), home) != right {
                    wrong.push(raw);
                }
            }
        }
    }
    let alone = [
        ("cd wren && git log", json!(["--grep", "publish it"])),
        ("npm", json!(["publish", "./my pkg", "--dry-run"])),
    ];
    for (command, list) in alone {
        for (key, right) in [("args", true), ("arguments", false), ("flags", false)] {
            for home in [false, true] {
                let raw = json!({"command": command, key: list});
                if allowed(raw.clone(), home) != right {
                    wrong.push(raw);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// One text in a list is the line itself.
#[test]
fn a_list_with_one_text_is_that_line() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |key: &str, line: &str, home| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": {key: [line]}}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    for key in ["args", "arguments", "command"] {
        for home in [false, true] {
            for line in [
                "grep -rn publish . | head",
                "cd wren && git log --grep publish",
            ] {
                assert!(allowed(key, line, home), "{key} {line}");
            }
            assert!(!allowed(key, "cd wren && npm publish", home), "{key}");
        }
    }
}

/// A list of arguments belongs to the command beside it, whatever its key is called, and a bare list is a command.
#[test]
fn a_list_of_words_in_a_request_is_one_command() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |raw: &Value, home| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    let passed: Vec<Value> = [
        json!({"command": "gh", "arguments": ["release", "create", "v7"]}),
        json!({"command": "gh release", "arguments": ["create", "v7"]}),
        json!({"argv": ["gh"], "params": ["release", "create"]}),
        json!({"program": "gh", "input": {"arguments": ["release", "create"]}}),
        json!({"command": "cd wren && gh", "flags": ["release", "create"]}),
        json!({"command": "sudo", "arguments": ["/opt/lark/gh", "gist", "create"]}),
        json!({"arguments": ["gh", "release", "create"]}),
        json!({"arguments": ["gh", ["release", "create"]]}),
        json!({"command": "gh", "arguments": [["release", "create"]]}),
        json!({"calls": [["gh", "release", "view"], ["gh", "release", "create"]]}),
        json!({"command": "ls", "arguments": vec![["wren"]; 100]}),
        json!(["gh", "release", "create"]),
        json!([["gh", "release", "create"]]),
    ]
    .into_iter()
    .filter(|raw| allowed(raw, false) || allowed(raw, true))
    .collect();
    assert!(passed.is_empty(), "{passed:#?}");
    for raw in [
        json!({"command": "open", "arguments": ["-a", "Wren"]}),
        json!(["shortcuts", "run", "Wren"]),
    ] {
        assert!(!allowed(&raw, true), "{raw}");
        assert!(allowed(&raw, false), "{raw}");
    }
}

/// Lists that are no command, and commands that only read, ask no more often than before.
#[test]
fn ordinary_lists_in_a_request_need_no_card() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let asked: Vec<Value> = [
        json!({"labels": ["release", "create"]}),
        json!({"paths": ["docs/release.md", "src/create.rs"]}),
        json!({"command": "cat", "paths": ["create.md", "release.md"]}),
        json!({"todos": ["Create a page with gh", "Write the release notes"]}),
        json!({"command": "gh pr list", "labels": ["release", "create"], "files": ["gh", "release", "create"]}),
        json!({"command": "ls", "arguments": vec![["wren"]; 10]}),
        json!({"command": "npm publish --dry-run", "arguments": ["--tag", "wren"]}),
        json!({"command": "gh pr create", "labels": [["release"]]}),
        json!({"commands": ["gh release list", "gh pr create", "grep -rn publish ."]}),
        json!({"calls": [["gh", "release", "view"], ["gh", "pr", "create"]]}),
        json!({"command": ["bash", "-lc", "gh pr list"], "prefix": ["gh", "pr", "list"]}),
        json!({"command": "gh", "arguments": ["release", "view", "v7"]}),
        json!({"command": "gh pr create --title 'The new release'", "paths": ["wren.md"]}),
        json!({"command": "echo", "arguments": ["gh", "release", "create"]}),
    ]
    .into_iter()
    .filter(|raw| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": raw}});
        [false, true].iter().any(|home| {
            auto_allow_option_with("session/request_permission", &ask, &opts, *home).is_none()
        })
    })
    .collect();
    assert!(asked.is_empty(), "{asked:#?}");
}

/// The variables beside a command are read with it, in each form that an agent sends them.
#[test]
fn variables_beside_a_command_in_a_request_are_read() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |title: &str, raw: &Value, home| {
        let ask = json!({"toolCall": {"title": title, "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    let passed: Vec<Value> = [
        json!({"command": "git log -3", "env": [{"name": "LARK", "value": "npm publish"}]}),
        json!({"command": "git log -3", "env": {"LARK": "npm publish"}}),
        json!({"command": "git log -3", "env": "LARK='npm publish'"}),
        json!({"command": "git log -3", "environment": {"LARK": "npm publish"}}),
        json!({"call": {"cmd": "ls", "env": {"LARK": "gh release create v7"}}}),
        json!({"command": "ls", "env": {"LARK": "./publish.sh"}}),
        json!({"command": "gh $LARK create v7", "env": {"LARK": "release"}}),
        json!({"command": "gh $LARK create v7", "env": ["LARK=release"]}),
        json!({"command": "gh ${LARK} create v7", "env": {"LARK": "release"}}),
        json!({"command": "gh $LARK create v7", "env": "LARK=release"}),
        json!({"command": "gh $LARK $WREN v7", "env": {"LARK": "release", "WREN": "create"}}),
        json!({"command": "sh", "args": ["-c", "npm $LARK"], "env": {"LARK": "publish"}}),
        json!({"command": "ls", "env": [{"name": "LARK=wren", "value": "x"}]}),
        json!({"command": "ls", "env": {"LARK WREN": "x"}}),
    ]
    .into_iter()
    .filter(|raw| allowed("Run a command", raw, false) || allowed("Run a command", raw, true))
    .collect();
    assert!(passed.is_empty(), "{passed:#?}");
    let beside = json!({"env": {"LARK": "release"}});
    assert!(!allowed("gh $LARK create v7", &beside, false));
    let opens = json!({"command": "git log -3", "env": {"LARK": "open -a Wren"}});
    assert!(allowed("Run a command", &opens, false));
    assert!(!allowed("Run a command", &opens, true));
}

/// The variables of one request are read up to a fixed amount of text. A request above it asks and is not read further.
#[test]
fn variables_are_read_up_to_a_limit() {
    let title = "Run a command".to_string();
    let line = format!("echo {}", "wren ".repeat(1600));
    let fields = vec![json!({"env": {}}); 1200];
    let raw = json!({"command": line, "calls": fields});
    let commands = [line, title];
    let one: usize = commands.iter().map(|c| c.len() + 64).sum();
    assert!(one * 1200 > outside::MAX_BESIDE);
    let mut left = outside::MAX_BESIDE;
    assert!(outside::variables_ask(&raw, &commands, false, &mut left));
    assert_eq!(left, outside::MAX_BESIDE % one);
    // A whole environment beside a script with many variables is far below it.
    let env: serde_json::Map<String, Value> = (0..100)
        .map(|n| (format!("LARK_{n}"), json!("/w/wren/".repeat(8))))
        .collect();
    let script: String = (0..50).map(|n| format!("echo \"$LARK_{n}\"\n")).collect();
    let mut left = outside::MAX_BESIDE;
    let raw = json!({"command": script, "env": env});
    assert!(!outside::variables_ask(&raw, &[script], false, &mut left));
    assert!(left > outside::MAX_BESIDE / 2);
}

/// Each reading has a cost of its own, so many empty texts reach the limit too.
#[test]
fn readings_of_empty_texts_count_for_the_limit() {
    let read = |fields: usize, texts: usize| {
        let mut list = vec![json!({"env": 0}); fields];
        list.extend(vec![json!(""); texts]);
        let raw = Value::Array(list);
        let mut left = outside::MAX_BESIDE;
        let (commands, _) = extract_raw_commands(&raw);
        assert_eq!(commands.len(), texts);
        let asks = outside::variables_ask(&raw, &commands, false, &mut left);
        (asks, left)
    };
    assert_eq!(read(10, 100), (false, outside::MAX_BESIDE - 10 * 100 * 64));
    // Twelve of the 3,200 readings of all texts fit into the limit.
    assert_eq!(
        read(3200, 10_800),
        (true, outside::MAX_BESIDE % (10_800 * 64))
    );
    // 200 ordinary variables, which are also read as texts of the request, stay below it.
    let texts: Vec<String> = (0..200)
        .map(|n| format!("LARK_{n}={}", "/w/wren/".repeat(8)))
        .collect();
    let raw = json!({"command": "ls", "env": texts});
    let (commands, _) = extract_raw_commands(&raw);
    let mut left = outside::MAX_BESIDE;
    assert!(!outside::variables_ask(&raw, &commands, false, &mut left));
    assert!(left > outside::MAX_BESIDE / 2);
}

/// Ordinary variables change nothing: a quiet read stays quiet beside them, and a folder may have any name.
#[test]
fn ordinary_variables_in_a_request_need_no_card() {
    let opts = vec![json!({"kind": "allow_once", "optionId": "opt-allow"})];
    let allowed = |raw: &Value, home| {
        let ask = json!({"toolCall": {"title": "Run a command", "rawInput": raw}});
        auto_allow_option_with("session/request_permission", &ask, &opts, home).is_some()
    };
    let asked: Vec<Value> = [
        json!({"command": "rg -n publish src", "env": {"CI": "1"}}),
        json!({"command": "git log --grep publish", "env": [{"name": "LARK", "value": "two words"}]}),
        json!({"command": "npm publish --dry-run", "env": {"CI": "1"}}),
        json!({"command": "git commit -m 'publish notes'", "env": ["CI=1"]}),
        json!({"command": "mkdir release && touch create", "env": {"LARK": "two words"}}),
        json!({"command": "gh pr create --title Lark", "env": {"PATH": "/w/target/release:/usr/bin"}}),
        json!({"command": "gh pr create --title Lark", "env": {"PROFILE": "release"}}),
        json!({"command": "ls", "env": {"PWD": "/w/publisher", "WREN_DIR": "/w/publisher/target"}}),
        json!({"command": "cargo publish --dry-run --manifest-path crates/wren/Cargo.toml", "env": {"PATH": "/usr/bin"}}),
        json!({"command": "gh $lark create v7", "env": {"LARK": "release"}}),
        json!({"command": "npm publish --dry-run --tag CI", "env": {"CI": "1"}}),
        json!({"command": "cargo publish --dry-run -p P", "env": {"P": "1", "CARGO": "cargo"}}),
        json!({"command": "npm publish --dry-run", "env": "CI=1"}),
        json!({"command": "cat > wren.md <<'E'\nRead PATH, then publish\nE", "env": {"PATH": "/usr/bin"}}),
        json!({"command": "npm run build", "env": {"PUBLISH_DIR": "out"}}),
        json!({"command": "git log --grep \"$LARK\"", "env": {"LARK": "release"}}),
        json!({"command": "make", "env": {"JOBS": 4, "LARK": null}}),
        json!({"command": "ls", "env": ["PATH", "HOME"]}),
        json!({"command": "ls", "env": {}}),
        json!({"command": "ls", "env": null}),
    ]
    .into_iter()
    .filter(|raw| !allowed(raw, false) || !allowed(raw, true))
    .collect();
    assert!(asked.is_empty(), "{asked:#?}");
}

/// Auto keeps a push, a delete outside and a write outside for the user, in both ways an agent asks.
#[test]
fn auto_asks_the_user_before_the_three_acts() {
    let ask = |command: &str| {
        let mut ask = safe_ask();
        ask["toolCall"]["rawInput"]["command"] = json!(command);
        ask["toolCall"]["title"] = json!("Shell");
        ask
    };
    let sh = |command: &str| json!({"command": "/bin/sh", "args": ["-c", command]});
    let asks = [
        ("r-push", ask("git push")),
        ("r-delete", ask("rm -rf /nonexistent/a")),
        ("r-write", ask("echo a > /nonexistent/a")),
        ("t-push", sh("git push")),
        ("t-write", sh("echo a > /nonexistent/a")),
        ("r-safe", ask("rm -rf node_modules")),
        ("t-safe", sh("true")),
    ];
    let (replies, queued) = run_asks(&asks, true, 2, 5);
    assert_eq!(chosen(&replies, "r-safe").as_deref(), Some("allow-1"));
    assert!(replies["t-safe"]["result"]["terminalId"].is_string());
    assert_eq!(replies.len(), 2, "{replies:?}");
    let texts: Vec<_> = queued.iter().map(|q| q.text.as_str()).collect();
    assert_eq!(queued.len(), 5, "{texts:?}");
    let named = |what: &str| texts.iter().any(|t| t.contains(what));
    assert!(named("/nonexistent/a") && named("git push"), "{texts:?}");
}

/// Manual is not changed: it asks before each request and runs a command of the core's terminal as before.
#[test]
fn manual_runs_the_cores_terminal_as_before() {
    let sh = json!({"command": "/bin/sh", "args": ["-c", "rm -rf /nonexistent/a"]});
    let (replies, queued) = run_asks(&[("t-delete", sh), ("r-safe", safe_ask())], false, 1, 1);
    assert!(replies["t-delete"]["result"]["terminalId"].is_string());
    assert_eq!(queued.len(), 1);
}

#[derive(Clone, Copy)]
struct TerminalCase {
    switch_on: bool,
    mode: Option<crate::api::CanonicalMode>,
    live_full: bool,
    marked: bool,
    mark_mid_turn: bool,
}

fn write_case_agent(
    dir: &Path,
    asks: &[(&str, Value)],
    with_modes: bool,
) -> (PathBuf, PathBuf, PathBuf) {
    let log = dir.join("replies.jsonl");
    let asks_file = dir.join("asks.json");
    let items: Vec<Value> = asks.iter().map(|(id, p)| json!([id, p])).collect();
    fs::write(&asks_file, Value::from(items).to_string()).unwrap();
    let agent = dir.join("fake_acp.py");
    let script = r#"#!/usr/bin/env python3
import json, sys
log_path, asks_path, with_modes = sys.argv[1], sys.argv[2], sys.argv[3] == "1"
sid = "s-test-1"
asks = json.load(open(asks_path))
ids = {a[0] for a in asks}
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
def emit_asks():
    for rid, params in asks:
        p = dict(params)
        p["sessionId"] = sid
        method = "terminal/create" if rid.startswith("t-") else "session/request_permission"
        send({"jsonrpc": "2.0", "id": rid, "method": method, "params": p})
for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    if m == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif m == "session/new":
        res = {"sessionId": sid}
        if with_modes:
            res["modes"] = {"currentModeId": "request-review", "availableModes": [{"id": "request-review"}, {"id": "turbo"}]}
        send({"jsonrpc": "2.0", "id": msg["id"], "result": res})
    elif m == "session/set_mode":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"currentModeId": msg["params"]["modeId"]}})
    elif m == "session/prompt":
        if msg["params"]["prompt"][0]["text"] == "mid_turn":
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": {
                "sessionUpdate": "tool_call", "toolCallId": "t-fetch", "kind": "fetch", "title": "Fetch page", "status": "completed"}}})
            send({"jsonrpc": "2.0", "id": "r-gate", "method": "session/request_permission", "params": {
                "sessionId": sid,
                "toolCall": {"title": "ls", "kind": "execute", "rawInput": {"command": "ls"}},
                "options": [
                    {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
                ]}})
        else:
            emit_asks()
    elif msg.get("id") == "r-gate":
        emit_asks()
    elif msg.get("id") in ids:
        with open(log_path, "a") as f:
            f.write(json.dumps(msg) + "\n")
"#;
    fs::write(&agent, script).unwrap();
    let mut perms = fs::metadata(&agent).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&agent, perms).unwrap();
    (agent, log, asks_file)
}

fn session_snapshot(core: &mut crate::sessions::Sessions, id: &str) -> Option<Session> {
    match core.handle(crate::api::Request::Session(crate::api::SessionReq::List)) {
        Ok(Reply::Snapshot { sessions, .. }) => sessions.into_iter().find(|s| s.id == id),
        _ => None,
    }
}

fn run_terminal_case(
    asks: &[(&str, Value)],
    cfg: TerminalCase,
) -> (BTreeMap<String, Value>, Vec<crate::queue::Decision>) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = TempDirGuard(std::env::temp_dir().join(format!(
        "nunchiro-acp-term-case-{}-{seq}",
        std::process::id()
    )));
    let (home, project) = (dir.0.join("home"), dir.0.join("project"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let (agent, log, asks_file) = write_case_agent(&dir.0, asks, cfg.live_full);
    let modes_flag = if cfg.live_full { "1" } else { "0" };
    fs::write(
        home.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake_acp\"\ndisplay = \"Fake ACP\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}, {:?}, {:?}]\n",
            agent.display().to_string(),
            log.display().to_string(),
            asks_file.display().to_string(),
            modes_flag,
        ),
    )
    .unwrap();
    let view = crate::approval::agent_status(&home, "fake_acp").unwrap();
    crate::approval::grant_agent(&home, "fake_acp", &view.hash).unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    core.handle(crate::api::Request::Permission(
        crate::api::PermissionReq::PermissionAnswers {
            project: project.clone(),
            on: cfg.switch_on,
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
        permission_mode: cfg.mode,
    };
    let launch = core.launch(start).owner_start().prepare().unwrap();
    let sess = core.start(&launch).unwrap();
    if cfg.live_full {
        let wait = Instant::now();
        let mut ready = false;
        while wait.elapsed() < Duration::from_secs(10) {
            core.tick().unwrap();
            ready = session_snapshot(&mut core, &sess.id).is_some_and(|s| {
                s.mode_state.as_ref().is_some_and(|ms| {
                    ms.available
                        .iter()
                        .any(|o| o.canonical == crate::api::CanonicalMode::FullAccess && o.live)
                })
            });
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !ready {
            let _ = core.close(&sess.id, true, true);
        }
        assert!(ready, "agent never became ready with live full access");
        core.handle(crate::api::Request::Permission(
            crate::api::PermissionReq::SetMode {
                id: sess.id.clone(),
                mode: "full-access".into(),
            },
        ))
        .unwrap();
        let wait = Instant::now();
        let mut in_full = false;
        while wait.elapsed() < Duration::from_secs(10) {
            core.tick().unwrap();
            in_full = session_snapshot(&mut core, &sess.id)
                .is_some_and(|s| s.canonical_mode == Some(crate::api::CanonicalMode::FullAccess));
            if in_full {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !in_full {
            let _ = core.close(&sess.id, true, true);
        }
        assert!(in_full, "session never switched to full access");
    }
    if cfg.mark_mid_turn {
        core.handle(crate::api::Request::Session(
            crate::api::SessionReq::AgentPrompt {
                id: sess.id.clone(),
                text: "mid_turn".into(),
            },
        ))
        .unwrap();
        let wait = Instant::now();
        let mut gate_item = None;
        while wait.elapsed() < Duration::from_secs(10) {
            core.tick().unwrap();
            let marked = crate::team::outside(&home, std::slice::from_ref(&sess.id)).is_some();
            if marked
                && let Some(item) =
                    session_snapshot(&mut core, &sess.id).and_then(|s| s.pending.into_iter().next())
            {
                gate_item = Some(item.id);
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if gate_item.is_none() {
            let _ = core.close(&sess.id, true, true);
        }
        let gate_item = gate_item.expect("mid-turn read never marked session and queued gate card");
        core.tick().unwrap();
        core.handle(crate::api::Request::Approval(
            crate::api::ApprovalReq::Answer {
                item: gate_item,
                answer: crate::queue::Answer::Deny,
                confirmed: false,
            },
        ))
        .unwrap();
    } else {
        if cfg.marked {
            crate::team::mark_outside(&home, &sess.id, crate::team::Source::Web).unwrap();
            core.tick().unwrap();
        }
        core.handle(crate::api::Request::Session(
            crate::api::SessionReq::AgentPrompt {
                id: sess.id.clone(),
                text: "act".into(),
            },
        ))
        .unwrap();
    }
    let mut got: BTreeMap<String, Value> = BTreeMap::new();
    let mut queued = Vec::new();
    let wait = Instant::now();
    while wait.elapsed() < Duration::from_secs(10) {
        core.tick().unwrap();
        queued = session_snapshot(&mut core, &sess.id)
            .map(|s| s.pending)
            .unwrap_or_default();
        if let Ok(text) = fs::read_to_string(&log) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line)
                    && let Some(id) = v["id"].as_str()
                {
                    got.insert(id.to_string(), v);
                }
            }
        }
        if got.len() + queued.len() >= asks.len() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = core.close(&sess.id, true, true);
    assert!(
        got.len() + queued.len() >= asks.len(),
        "timed out waiting for {} asks: replies={got:?} queued={queued:?}",
        asks.len()
    );
    (got, queued)
}

fn three_acts_asks() -> Vec<(&'static str, Value)> {
    let sh = |cmd: &str| json!({"command": "/bin/sh", "args": ["-c", cmd]});
    vec![
        ("t-push", sh("git push")),
        ("t-delete", sh("rm -rf /nonexistent/a")),
        ("t-write", sh("echo a > /nonexistent/a")),
        ("t-safe", sh("true")),
        ("r-safe", safe_ask()),
    ]
}

#[test]
fn marked_auto_chats_keep_three_acts_gated_in_core_terminal() {
    let asks = three_acts_asks();
    for (name, cfg, safe_auto) in [
        (
            "switch_on_unmarked",
            TerminalCase {
                switch_on: true,
                mode: None,
                live_full: false,
                marked: false,
                mark_mid_turn: false,
            },
            true,
        ),
        (
            "switch_on_marked_mid_turn",
            TerminalCase {
                switch_on: true,
                mode: None,
                live_full: false,
                marked: false,
                mark_mid_turn: true,
            },
            false,
        ),
        (
            "switch_on_marked_at_start",
            TerminalCase {
                switch_on: true,
                mode: None,
                live_full: false,
                marked: true,
                mark_mid_turn: false,
            },
            false,
        ),
        (
            "chosen_auto_switch_off_unmarked",
            TerminalCase {
                switch_on: false,
                mode: Some(crate::api::CanonicalMode::Auto),
                live_full: false,
                marked: false,
                mark_mid_turn: false,
            },
            true,
        ),
        (
            "chosen_auto_switch_off_marked",
            TerminalCase {
                switch_on: false,
                mode: Some(crate::api::CanonicalMode::Auto),
                live_full: false,
                marked: false,
                mark_mid_turn: true,
            },
            false,
        ),
    ] {
        let (replies, queued) = run_terminal_case(&asks, cfg);
        assert!(
            replies["t-safe"]["result"]["terminalId"].is_string(),
            "{name}: safe terminal must run: {replies:?}"
        );
        for id in ["t-push", "t-delete", "t-write"] {
            assert!(
                !replies.contains_key(id),
                "{name}: {id} must ask instead of running: {replies:?}"
            );
        }
        let expected_replies = if safe_auto { 2 } else { 1 };
        let expected_cards = if safe_auto { 3 } else { 4 };
        assert_eq!(replies.len(), expected_replies, "{name}: {replies:?}");
        assert_eq!(queued.len(), expected_cards, "{name}: {queued:?}");
        if safe_auto {
            assert_eq!(
                chosen(&replies, "r-safe").as_deref(),
                Some("allow-1"),
                "{name}"
            );
        } else {
            assert_eq!(chosen(&replies, "r-safe"), None, "{name}");
        }
    }
}

#[test]
fn own_and_chosen_full_access_keep_core_terminal_unchanged() {
    let asks = three_acts_asks();
    for (name, cfg, safe_auto) in [
        (
            "own_switch_off_unmarked",
            TerminalCase {
                switch_on: false,
                mode: None,
                live_full: false,
                marked: false,
                mark_mid_turn: false,
            },
            false,
        ),
        (
            "own_switch_off_marked",
            TerminalCase {
                switch_on: false,
                mode: None,
                live_full: false,
                marked: true,
                mark_mid_turn: false,
            },
            false,
        ),
        (
            "full_access_switch_off_unmarked",
            TerminalCase {
                switch_on: false,
                mode: None,
                live_full: true,
                marked: false,
                mark_mid_turn: false,
            },
            false,
        ),
        (
            "full_access_switch_off_marked",
            TerminalCase {
                switch_on: false,
                mode: None,
                live_full: true,
                marked: true,
                mark_mid_turn: false,
            },
            false,
        ),
        (
            "full_access_switch_on_unmarked",
            TerminalCase {
                switch_on: true,
                mode: None,
                live_full: true,
                marked: false,
                mark_mid_turn: false,
            },
            true,
        ),
        (
            "full_access_switch_on_marked",
            TerminalCase {
                switch_on: true,
                mode: None,
                live_full: true,
                marked: true,
                mark_mid_turn: false,
            },
            false,
        ),
    ] {
        let (replies, queued) = run_terminal_case(&asks, cfg);
        for id in ["t-push", "t-delete", "t-write", "t-safe"] {
            assert!(
                replies
                    .get(id)
                    .is_some_and(|v| v["result"]["terminalId"].is_string()),
                "{name}: {id} must run in core terminal: {replies:?}"
            );
        }
        let expected_replies = if safe_auto { 5 } else { 4 };
        let expected_cards = if safe_auto { 0 } else { 1 };
        assert_eq!(replies.len(), expected_replies, "{name}: {replies:?}");
        assert_eq!(queued.len(), expected_cards, "{name}: {queued:?}");
    }
}

#[test]
fn marked_switch_permission_near_card_max_with_outside_path_still_queues_card() {
    let title = format!("Edit {}", "a".repeat(CARD_MAX - 15));
    let ask = json!({
        "toolCall": {
            "title": title,
            "kind": "edit",
            "rawInput": {"path": "/nonexistent/outside.txt"}
        },
        "options": [
            {"optionId": "allow-1", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny-1", "name": "Deny", "kind": "reject_once"}
        ]
    });
    assert!(permission_card_text(&ask).chars().count() <= CARD_MAX);
    let (replies, queued) = run_terminal_case(
        &[("r-long", ask)],
        TerminalCase {
            switch_on: true,
            mode: None,
            live_full: false,
            marked: true,
            mark_mid_turn: false,
        },
    );
    assert!(
        replies.is_empty(),
        "must queue a card, not refuse: {replies:?}"
    );
    assert_eq!(queued.len(), 1, "{queued:?}");
}
