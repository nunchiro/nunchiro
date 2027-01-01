use nunchiro_core::{api::*, chat::Store};
use serde_json::json;
use std::{fs, path::PathBuf};

fn home(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("chat-{name}-{}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p.canonicalize().unwrap()
}
#[test]
fn chat_unknown_version_keeps_each_turn_and_queue_on_restart() {
    let home = home("unknown");
    let mut store = Store::open(&home, "session-1").unwrap();
    store.stop("turn-1", "first").unwrap();
    store.stop("turn-1", "first").unwrap();
    store.stop("turn-2", "second").unwrap();
    drop(store);
    let store = Store::open(&home, "session-1").unwrap();
    let page = store
        .page(AgentKind::Claude, Some("2.1.310 (Claude Code)"), &[], None)
        .unwrap();
    assert_eq!(page.events.len(), 3);
    assert_eq!(
        page.events[0].data,
        json!({"kind":"version_banner","agent":"claude","version":"2.1.310 (Claude Code)"})
    );
    assert_eq!(
        page.events[1].data,
        json!({"kind":"final_text","turn_id":"turn-1","text":"first"})
    );
    assert_eq!(
        page.events[2].data,
        json!({"kind":"final_text","turn_id":"turn-2","text":"second"})
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_cache_rejects_broken_and_newer_stores_without_rewriting() {
    let home = home("broken");
    let mut s = Store::open(&home, "session-1").unwrap();
    s.stop("turn-1", "done").unwrap();
    drop(s);
    let path = home.join("chat/session-1.json");
    let good: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for bad in [
        json!([]),
        json!({"version":"1"}),
        {
            let mut v = good.clone();
            v["version"] = json!(99);
            v
        },
        {
            let mut v = good.clone();
            v["offset"] = json!(1);
            v
        },
        {
            let mut v = good.clone();
            v["finals"] = json!([["same", "a"], ["same", "b"]]);
            v
        },
    ] {
        let bytes = serde_json::to_vec(&bad).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(Store::open(&home, "session-1").is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_readonly_tail_restart_partial_line_and_skipped_count() {
    use std::os::unix::fs::PermissionsExt;
    let home = home("tail");
    let path = home.join("fixture.jsonl");
    let original=b"{\"type\":\"user\",\"message\":{\"content\":\"hello\"}}\nnot json\n{\"type\":\"future\",\"message\":{}}\n{\"type\":\"assistant\"";
    fs::write(&path, original).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    drop(s);
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    let page = s
        .page(
            AgentKind::Claude,
            Some("2.1.310 (Claude Code)"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_eq!(page.events.len(), 2);
    assert_eq!(page.events[1].data, json!({"kind":"skipped","count":2}));
    assert_eq!(
        fs::metadata(home.join("chat/session-1.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(home.join("chat"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_unknown_version_banner_stays_available_on_newest_and_older_pages() {
    let home = home("banner");
    let mut s = Store::open(&home, "session-1").unwrap();
    for i in 0..205 {
        s.stop(&format!("turn-{i}"), "done").unwrap();
    }
    let page = s
        .page(AgentKind::Claude, Some("future"), &[], None)
        .unwrap();
    assert_eq!(page.events.len(), 200);
    assert_eq!(page.banner.unwrap().data["kind"], "version_banner");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_cache_rejects_invalid_event_data_without_rewriting() {
    let home = home("bad-event");
    let mut s = Store::open(&home, "session-1").unwrap();
    s.stop("turn-1", "done").unwrap();
    drop(s);
    let path = home.join("chat/session-1.json");
    let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    disk["feed"]["events"] = json!([{"schema_version":1,"cursor":1,"data":{"kind":"message","role":"assistant","text":9}}]);
    let bytes = serde_json::to_vec(&disk).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(Store::open(&home, "session-1").is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_malformed_interrupted_turn_cannot_poison_cache() {
    let home = home("invalid-turn");
    let path = home.join("fixture.jsonl");
    fs::write(
        &path,
        json!({"type":"user","uuid":9,"message":{"content":"[Request interrupted by user]"}})
            .to_string()
            + "\n",
    )
    .unwrap();
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    drop(s);
    let s = Store::open(&home, "session-1").unwrap();
    let page = s
        .page(
            AgentKind::Claude,
            Some("2.1.310 (Claude Code)"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_eq!(page.events[0].data, json!({"kind":"skipped","count":1}));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_replacement_shrink_and_growing_rewrite_start_new_generations() {
    let home = home("generation");
    let path = home.join("fixture.jsonl");
    let line = |text: &str| json!({"type":"user","message":{"content":text}}).to_string() + "\n";
    fs::write(&path, line("first")).unwrap();
    let mut s = Store::open(&home, "session-1").unwrap();
    let mut last = 0;
    for text in [
        "first",
        "replacement",
        "x",
        "same inode rewrite grows well beyond old end",
    ] {
        if text == "replacement" {
            fs::rename(&path, home.join("old.jsonl")).unwrap();
        }
        fs::write(&path, line(text)).unwrap();
        s.refresh(AgentKind::Claude, &path).unwrap();
        let page = s
            .page(
                AgentKind::Claude,
                Some("2.1.310 (Claude Code)"),
                nunchiro_core::chat::TESTED_VERSIONS,
                None,
            )
            .unwrap();
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0].data["text"], text);
        assert!(page.generation > last);
        last = page.generation;
    }
    drop(s);
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    assert_eq!(s.generation(), last);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_legacy_v1_cache_is_refused_without_rewrite() {
    let home = home("legacy");
    fs::create_dir_all(home.join("chat")).unwrap();
    let path = home.join("chat/session-1.json");
    let v1_meta = json!({
        "version": 1,
        "generation": 0,
        "key": "",
        "offset": 0,
        "discarding": false,
        "events": {"id": "log1", "count": 0, "end": 0},
        "skipped": 0
    })
    .to_string();
    fs::write(&path, &v1_meta).unwrap();
    let err = Store::open(&home, "session-1").err().unwrap();
    assert!(
        err.contains("invalid or unsupported chat metadata"),
        "{err}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), v1_meta);

    let v1_legacy = json!({"version":1,"feed":{"events":[{"schema_version":1,"cursor":1,"data":{"kind":"message","role":"user","text":"old history"}}]},"key":"","offset":0,"discarding":false,"finals":[["turn-1","old final"]],"extension":true}).to_string();
    fs::write(&path, &v1_legacy).unwrap();
    assert!(Store::open(&home, "session-1").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), v1_legacy);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_restart_pages_past_a_byte_limited_resident_tail() {
    let home = home("large-tail");
    let path = home.join("fixture.jsonl");
    let line = json!({"type":"user","message":{"content":"x".repeat(11000)}}).to_string() + "\n";
    fs::write(
        &path,
        line.repeat(199) + &json!({"type":"user","message":{"content":"last"}}).to_string() + "\n",
    )
    .unwrap();
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    drop(s);
    let s = Store::open(&home, "session-1").unwrap();
    let page = s
        .since(
            AgentKind::Claude,
            Some("2.1.310 (Claude Code)"),
            nunchiro_core::chat::TESTED_VERSIONS,
            199,
        )
        .unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0].data["text"], "last");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_duplicate_legacy_history_fields_are_rejected_without_rewrite() {
    let home = home("duplicate-legacy");
    fs::create_dir_all(home.join("chat")).unwrap();
    let path = home.join("chat/session-1.json");
    let bytes=br#"{"version":1,"key":"","offset":0,"discarding":false,"feed":{"events":[]},"feed":{"events":[]},"finals":[]}"#;
    fs::write(&path, bytes).unwrap();
    assert!(Store::open(&home, "session-1").is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::remove_dir_all(home).unwrap();
}

/// Ticket 383: a real codex-cli 0.162.1 rollout reaches the chat page, and a cache indexed before the injected-block
/// filter is read again, so a resumed session loses the bubbles it had stored.
#[test]
fn codex_0_162_reply_reaches_the_page_and_an_old_cache_rereads() {
    let home = home("codex-162");
    let rollout = home.join("rollout.jsonl");
    fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/chat/codex-0.162.1/transcript.jsonl"),
        &rollout,
    )
    .unwrap();
    let read = |store: &Store| {
        store
            .page(
                AgentKind::Codex,
                Some("codex-cli 0.162.1"),
                nunchiro_core::chat::TESTED_VERSIONS,
                None,
            )
            .unwrap()
    };
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let page = read(&store);
    assert!(page.banner.is_none(), "0.162 is a tested version");
    let replies = page
        .events
        .iter()
        .filter(|e| e.data["kind"] == "message" && e.data["role"] == "assistant")
        .count();
    assert_eq!(replies, 2);
    let before = store.generation();
    drop(store);
    let meta = home.join("chat/session-1.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("codex_injected");
    fs::write(&meta, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    assert_eq!(
        store.generation(),
        before + 1,
        "the old cache is read again"
    );
    assert_eq!(read(&store).events.len(), page.events.len());
    fs::remove_dir_all(home).unwrap();
}

/// Ticket 409: a cache written when bookkeeping records counted as skipped re-reads once, and the count drops to the
/// lines really left out; the re-read cache keeps its count and is not read again.
#[test]
fn chat_old_skipped_count_rereads_once() {
    let home = home("skip-409");
    let path = home.join("fixture.jsonl");
    fs::write(
        &path,
        "{\"type\":\"user\",\"message\":{\"content\":\"hello\"}}\n{\"type\":\"ai-title\"}\nnot json\n",
    )
    .unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Claude, &path).unwrap();
    let skipped = |store: &Store| {
        store
            .page(
                AgentKind::Claude,
                Some("2.1.310 (Claude Code)"),
                nunchiro_core::chat::TESTED_VERSIONS,
                None,
            )
            .unwrap()
            .skipped
    };
    assert_eq!(skipped(&store), 1, "only the unreadable line");
    let before = store.generation();
    drop(store);
    let meta = home.join("chat/session-1.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("skip_409");
    state["skipped"] = json!(31);
    fs::write(&meta, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Claude, &path).unwrap();
    assert_eq!(
        store.generation(),
        before + 1,
        "the old cache is read again"
    );
    assert_eq!(skipped(&store), 1);
    store.refresh(AgentKind::Claude, &path).unwrap();
    assert_eq!(store.generation(), before + 1, "once");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_open_turn_with_long_paths_still_reopens() {
    // Q9 ja-J19-1: 200 long paths in an open turn once made a state file the next open refused (64 KiB limit).
    let home = home("longpaths");
    let path = home.join("fixture.jsonl");
    let long = "d".repeat(400);
    let lines: Vec<String> = (0..200)
        .map(|i| json!({"type":"assistant","cwd":"/w/p","message":{"content":[{"type":"tool_use","id":format!("t{i}"),"name":"Write","input":{"file_path":format!("/w/p/{long}/f{i}")}}]}}).to_string())
        .collect();
    fs::write(&path, lines.join("\n") + "\n").unwrap();
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    drop(s);
    let mut s = Store::open(&home, "session-1").unwrap();
    s.refresh(AgentKind::Claude, &path).unwrap();
    fs::remove_dir_all(home).unwrap();
}
// The flake in chat_http_rotation_resets_live_cursor_and_history: an agent replacing its transcript (one rename) while
// the chat indexes it must never answer an error, or the window's live watch ends.
#[cfg(feature = "measure")]
#[test]
fn chat_refresh_survives_transcript_rotation_mid_index() {
    let home = home("rotate");
    let path = home.join("rotate.jsonl");
    let line = |text: &str| json!({"type":"user","message":{"content":text}}).to_string() + "\n";
    fs::write(&path, line("first")).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let rotator = {
        let (path, stop) = (path.clone(), stop.clone());
        std::thread::spawn(move || {
            let next = path.with_extension("next");
            for i in 0.. {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                fs::write(&next, line(&format!("generation {i}"))).unwrap();
                fs::rename(&next, &path).unwrap();
            }
        })
    };
    let mut s = Store::open(&home, "session-1").unwrap();
    let errors = (0..500)
        .filter_map(|_| s.refresh(AgentKind::Claude, &path).err())
        .collect::<Vec<_>>();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    rotator.join().unwrap();
    assert!(
        errors.is_empty(),
        "{} of 500 refreshes failed: {:?}",
        errors.len(),
        errors.first()
    );
}

/// CMD-CHAT-01: a Claude cache written before command and boundary rows re-reads once, so a resumed chat gets them.
#[test]
fn chat_old_claude_cache_rereads_once_for_command_rows() {
    let home = home("cmd-chat-01");
    let path = home.join("fixture.jsonl");
    fs::write(
        &path,
        "{\"type\":\"system\",\"subtype\":\"local_command\",\"content\":\"<command-name>/effort</command-name>\"}\n",
    )
    .unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Claude, &path).unwrap();
    let rows = |store: &Store| {
        store
            .page(
                AgentKind::Claude,
                Some("2.1.310 (Claude Code)"),
                nunchiro_core::chat::TESTED_VERSIONS,
                None,
            )
            .unwrap()
            .events
            .into_iter()
            .filter(|e| e.data["kind"] == "command")
            .count()
    };
    assert_eq!(rows(&store), 1);
    let before = store.generation();
    drop(store);
    let meta = home.join("chat/session-1.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("cmd_rows");
    fs::write(&meta, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Claude, &path).unwrap();
    assert_eq!(
        store.generation(),
        before + 1,
        "the old cache is read again"
    );
    assert_eq!(rows(&store), 1);
    store.refresh(AgentKind::Claude, &path).unwrap();
    assert_eq!(store.generation(), before + 1, "once");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn codex_0_178_is_tested_and_zero_skipped() {
    let home = home("codex-178");
    let rollout = home.join("rollout.jsonl");
    fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/chat/codex-0.178.0/transcript.jsonl"),
        &rollout,
    )
    .unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let page = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.178.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert!(page.banner.is_none(), "codex-cli 0.178.0 must be tested");
    assert_eq!(
        page.skipped, 0,
        "0.178 bookkeeping records must not be skipped"
    );
    let texts: Vec<_> = page
        .events
        .iter()
        .filter(|e| e.data["kind"] == "message")
        .map(|e| {
            (
                e.data["role"].as_str().unwrap(),
                e.data["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        texts,
        vec![
            ("user", "Say hello please"),
            ("assistant", "Hello from codex 0.178."),
        ]
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_untested_claude_only_shows_banner_and_stop_text_with_indexed_messages() {
    let home = home("claude-untested");
    let transcript = home.join("transcript.jsonl");
    fs::write(
        &transcript,
        r#"{"type":"user","message":{"content":"parsed prompt"}}
{"type":"assistant","message":{"content":[{"type":"text","text":"parsed reply"}]}}
"#,
    )
    .unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Claude, &transcript).unwrap();
    store.stop("turn-1", "hook reply").unwrap();
    let version = "2.2.0 (Claude Code)";
    let page = store
        .page(
            AgentKind::Claude,
            Some(version),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_eq!(page.events.len(), 2);
    assert_eq!(
        page.events[0].data,
        json!({"kind":"version_banner","agent":"claude","version":version})
    );
    assert_eq!(
        page.events[1].data,
        json!({"kind":"final_text","turn_id":"turn-1","text":"hook reply"})
    );
    assert_eq!(page.generation, store.generation());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_untested_version_without_stops_projects_transcript_messages_with_banner() {
    let home = home("codex-untested-fallback");
    let rollout = home.join("rollout.jsonl");
    // Turn 1: standard user + assistant messages.
    // Turn 2: user message + task_complete.last_agent_message with no assistant response_item.message.
    let lines = [
        json!({"type":"session_meta","payload":{"id":"conv-199","cwd":"/project","cli_version":"0.199.0","source":"cli"}}),
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t-1"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"First prompt"}]}}),
        json!({"type":"response_item","payload":{"type":"custom_tool_call","call_id":"c-1","name":"shell","input":"echo hi"}}),
        json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c-1","output":"hi"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"First reply"}]}}),
        json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"t-1","last_agent_message":"First reply"}}),
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t-2"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Second prompt"}]}}),
        json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"t-2","last_agent_message":"Fallback reply from task_complete"}}),
    ];
    fs::write(
        &rollout,
        lines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let page = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_ne!(page.generation, store.generation());
    assert_eq!(
        page.banner.as_ref().map(|b| b.data["kind"].as_str()),
        Some(Some("version_banner")),
        "untested version keeps its version banner"
    );
    assert_eq!(page.events[0].data["kind"], "version_banner");
    let msgs: Vec<_> = page
        .events
        .iter()
        .skip(1)
        .map(|e| {
            (
                e.data["kind"].as_str(),
                e.data["role"].as_str(),
                e.data["text"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        msgs,
        vec![
            (Some("message"), Some("user"), Some("First prompt")),
            (Some("message"), Some("assistant"), Some("First reply")),
            (Some("message"), Some("user"), Some("Second prompt")),
            (
                Some("message"),
                Some("assistant"),
                Some("Fallback reply from task_complete"),
            ),
        ]
    );
    // Live tailing via since(page.end) picks up turn 3 cleanly.
    let mut f = fs::OpenOptions::new().append(true).open(&rollout).unwrap();
    use std::io::Write;
    writeln!(
        f,
        "{}",
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t-3"}})
    )
    .unwrap();
    writeln!(
        f,
        "{}",
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Third prompt"}]}})
    )
    .unwrap();
    drop(f);
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let live = store
        .since(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            page.end,
        )
        .unwrap();
    assert_eq!(live.events.len(), 1);
    assert_eq!(live.events[0].data["text"], "Third prompt");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_untested_fallback_enforces_page_bytes_disjoint_gen_no_stop_flip_and_commentary_final() {
    let home = home("codex-untested-hardened");
    let rollout = home.join("rollout.jsonl");

    // 1. Commentary followed by a distinct task_complete.last_agent_message preserves BOTH,
    //    and an existing Codex cache with skipped == 0 backfills cleanly.
    let turn1 = [
        json!({"type":"session_meta","payload":{"id":"conv-200","cwd":"/project","cli_version":"0.199.0","source":"cli"}}),
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t-1"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Check the files"}]}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Looking at the files now..."}]}}),
        json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"t-1","last_agent_message":"Final answer after commentary"}}),
    ];
    fs::write(
        &rollout,
        turn1
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let tested = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.178.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    let texts: Vec<_> = tested
        .events
        .iter()
        .filter(|e| e.data["kind"] == "message")
        .map(|e| e.data["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        vec![
            "Check the files",
            "Looking at the files now...",
            "Final answer after commentary",
        ],
        "distinct completion-only final message must not be suppressed by intermediate commentary"
    );
    assert_eq!(tested.skipped, 0);

    // Simulate a pre-existing Codex cache with skipped == 0 predating `codex_final_reply`: must backfill once.
    let gen_before = store.generation();
    drop(store);
    let state_path = home.join("chat/session-1.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("codex_final_reply");
    fs::write(&state_path, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    assert_eq!(
        store.generation(),
        gen_before + 1,
        "Codex cache with skipped == 0 lacking codex_final_reply must backfill once"
    );

    // 2. Append 4x 600 KiB messages (~2.4 MiB) and assert untested fallback enforces PAGE_BYTES (2 MiB).
    let big = "x".repeat(600 * 1024);
    let turn2 = [
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t-2"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":big}]}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":big}]}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":big}]}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":big}]}}),
        json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"t-2","last_agent_message":big}}),
    ];
    let mut f = fs::OpenOptions::new().append(true).open(&rollout).unwrap();
    use std::io::Write;
    for line in &turn2 {
        writeln!(f, "{line}").unwrap();
    }
    drop(f);
    store.refresh(AgentKind::Codex, &rollout).unwrap();

    let page = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    let page_bytes: usize = page
        .events
        .iter()
        .map(|e| serde_json::to_vec(e).unwrap().len() + 8)
        .sum();
    assert!(
        page_bytes <= 2 * 1024 * 1024,
        "untested fallback page exceeded PAGE_BYTES: {page_bytes} bytes across {} events",
        page.events.len()
    );
    assert!(
        page.before.is_some(),
        "truncated untested page must expose a before cursor"
    );

    // 3. Generation is strictly disjoint from next transcript rotation (`store.generation() + 1`).
    assert_ne!(
        page.generation,
        store.generation() + 1,
        "untested fallback generation must not collide with next rotation generation"
    );

    // 4. Firing a Stop hook after transcript messages exist must not wipe user prompts (no content flip).
    store.stop("t-1", "Final answer after commentary").unwrap();
    let after_stop = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_eq!(
        after_stop.generation, page.generation,
        "Stop hook after indexed transcript messages must not flip generation/source"
    );
    assert!(
        after_stop
            .events
            .iter()
            .any(|e| e.data["kind"] == "message" && e.data["role"] == "user"),
        "user prompts must not disappear after Stop hook fires"
    );

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_untested_user_only_transcript_stop_never_drops_prompts() {
    let home = home("codex-untested-user-only-stop");
    let rollout = home.join("rollout.jsonl");
    // Transcript has ONLY a user prompt (no assistant message indexed yet).
    let lines = [
        json!({"type":"session_meta","payload":{"id":"conv-201","cwd":"/project","cli_version":"0.199.0","source":"cli"}}),
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t-1"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"User prompt before reply"}]}}),
    ];
    fs::write(
        &rollout,
        lines
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();

    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let before_stop = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert!(
        before_stop
            .events
            .iter()
            .any(|e| e.data["kind"] == "message" && e.data["text"] == "User prompt before reply"),
        "user prompt should be visible before Stop fires"
    );

    // Stop hook fires before any assistant message is indexed in the transcript.
    store.stop("t-1", "Stop hook reply").unwrap();
    let after_stop = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_eq!(
        after_stop.generation, before_stop.generation,
        "Stop hook on user-only transcript must not flip generation and wipe prompts"
    );
    assert!(
        after_stop
            .events
            .iter()
            .any(|e| e.data["kind"] == "message" && e.data["text"] == "User prompt before reply"),
        "user prompt must never be dropped when Stop fires before assistant is indexed"
    );

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_stale_before_cursor_resets_cleanly_after_rotation_and_source_switch() {
    let home = home("stale-before-cursor");
    let seat_codex = home.join("seat-codex");
    fs::create_dir_all(seat_codex.join("sessions")).unwrap();
    let rollout = seat_codex.join("sessions/rollout-conv-stale.jsonl");
    let make_lines = |count: usize, prefix: &str| {
        let mut lines = vec![
            json!({"type":"session_meta","payload":{"id":"conv-stale","cwd":"/project","cli_version":"0.199.0","source":"cli"}})
                .to_string(),
        ];
        for i in 0..count {
            lines.push(
                json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{prefix}-{i}")}]}})
                    .to_string(),
            );
        }
        lines.join("\n") + "\n"
    };
    let meta = |version: &str| -> Session {
        let mut s: Session = serde_json::from_value(json!({
            "id": "session-stale",
            "kind": "codex",
            "project": home,
            "cwd": home,
            "label": "stale",
            "state": "running",
            "agent_session_id": "conv-stale",
            "agent_version": version,
            "untested": false,
            "pid": null,
            "pending": []
        }))
        .unwrap();
        s.codex_home = Some(seat_codex.clone());
        s
    };

    // 1. Tested mode: write 10 prompts, rotate/shrink to 1 prompt, query with stale before=10 and old gen.
    fs::write(&rollout, make_lines(10, "old")).unwrap();
    let mut cache = nunchiro_core::chat::Cache::new(&home);
    let tested_meta = meta("codex-cli 0.178.0");
    let first = cache
        .plan_source(&tested_meta, Some(rollout.clone()), None, None)
        .unwrap()
        .read_live(None)
        .unwrap();
    let old_gen = first.generation;
    let old_before = first.end; // 10 (> new end + 1 after shrink to 1)
    assert!(old_before > 2);

    fs::write(&rollout, make_lines(1, "fresh")).unwrap();
    let reset = cache
        .plan_source(&tested_meta, Some(rollout.clone()), Some(old_before), None)
        .unwrap()
        .read_live(Some(old_gen))
        .expect("stale before cursor with old generation must return a reset page, not invalid chat cursor");
    assert_ne!(reset.generation, old_gen);
    assert!(reset.events.iter().any(|e| e.data["text"] == "fresh-0"));

    // 2. Untested fallback mode: rotate/shrink from 10 prompts to 1 prompt and send stale before + old gen.
    let untested_meta = meta("codex-cli 0.199.0");
    fs::write(&rollout, make_lines(10, "untested-old")).unwrap();
    let u_first = cache
        .plan_source(&untested_meta, Some(rollout.clone()), None, None)
        .unwrap()
        .read_live(None)
        .unwrap();
    let u_old_gen = u_first.generation;
    let u_old_before = u_first.end; // 11 (> new end + 1 after shrink to 1)

    fs::write(&rollout, make_lines(1, "untested-fresh")).unwrap();
    let u_reset = cache
        .plan_source(
            &untested_meta,
            Some(rollout.clone()),
            Some(u_old_before),
            None,
        )
        .unwrap()
        .read_live(Some(u_old_gen))
        .expect("stale before cursor in untested fallback must reset cleanly");
    assert_ne!(u_reset.generation, u_old_gen);
    assert!(
        u_reset
            .events
            .iter()
            .any(|e| e.data["text"] == "untested-fresh-0")
    );

    // 3. Source switch (stops -> messages): 5 Stop finals give end=6; once a 1-prompt transcript
    //    switches the source to `messages` (end=2), sending stale before=6 with the old stops gen
    //    must cleanly return the fresh messages page rather than `invalid chat cursor`.
    let sw_meta: Session = {
        let mut s = meta("codex-cli 0.199.0");
        s.id = "session-switch".into();
        s.agent_session_id = Some("conv-switch".into());
        s
    };
    let sw_rollout = seat_codex.join("sessions/rollout-conv-switch.jsonl");
    for i in 0..5 {
        cache
            .stop_plan(&sw_meta, format!("t-{i}"), format!("stop-{i}"))
            .unwrap()
            .persist_bounded()
            .unwrap();
    }
    let stops_first = cache
        .plan_source(&sw_meta, None, None, None)
        .unwrap()
        .read_live(None)
        .unwrap();
    assert_eq!(stops_first.end, 6);
    fs::write(&sw_rollout, make_lines(1, "switched-prompt")).unwrap();
    let sw_reset = cache
        .plan_source(&sw_meta, Some(sw_rollout), Some(stops_first.end), None)
        .unwrap()
        .read_live(Some(stops_first.generation))
        .expect("stale before cursor across stops->messages source switch must reset cleanly");
    assert_ne!(sw_reset.generation, stops_first.generation);
    assert!(
        sw_reset
            .events
            .iter()
            .any(|e| e.data["text"] == "switched-prompt-0")
    );

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_untested_messages_page_enforces_exact_page_bytes_after_cursor_rollover() {
    const PAGE_BYTES: usize = 2 * 1024 * 1024;
    let home = home("exact-page-bytes-rollover");
    let rollout = home.join("rollout.jsonl");

    // Measure exact serialized framing size of a message event at a given cursor and text length.
    let record_bytes = |cursor: u64, text_len: usize| -> usize {
        let ev = nunchiro_core::chat::Event {
            schema_version: 1,
            cursor,
            data: json!({"kind":"message","role":"user","text":"a".repeat(text_len)}),
        };
        serde_json::to_vec(&ev).unwrap().len() + 8
    };

    // Build 10 messages (stored cursors 1..=10, each well under transcript line limits) so:
    // - stored cursors 2..=10 (9 events) sum to PAGE_BYTES - 1 (fit in Log::range before +1).
    // - stored cursor 1 pushes total over PAGE_BYTES so Log::range drops it (reached_start == false -> NO banner).
    // - after messages_page increments cursors (2..=10 -> 3..=11), cursor 9 -> 10 adds +1 byte,
    //   making shifted per-event sum == PAGE_BYTES (old per-event estimator keeps all 9 events and
    //   exceeds PAGE_BYTES on the wire due to Page JSON framing, whereas wire-size enforcement trims).
    let mut lengths = [0usize; 11]; // 1-indexed
    let mut used = 0usize;
    for c in 2..=9u64 {
        let overhead = record_bytes(c, 0);
        let slice = PAGE_BYTES / 9;
        lengths[c as usize] = slice - overhead;
        used += record_bytes(c, lengths[c as usize]);
    }
    let overhead_10 = record_bytes(10, 0);
    lengths[10] = (PAGE_BYTES - used) - overhead_10 - 1;
    let stored_sum: usize = (2..=10u64)
        .map(|c| record_bytes(c, lengths[c as usize]))
        .sum();
    let shifted_sum: usize = (2..=10u64)
        .map(|c| record_bytes(c + 1, lengths[c as usize]))
        .sum();
    assert_eq!(
        stored_sum,
        PAGE_BYTES - 1,
        "stored cursors 2..=10 must equal PAGE_BYTES - 1"
    );
    assert_eq!(
        shifted_sum, PAGE_BYTES,
        "cursor 9 -> 10 rollover must bring shifted per-event sum to exact PAGE_BYTES"
    );

    let mut lines = vec![
        json!({"type":"session_meta","payload":{"id":"conv-exact","cwd":"/project","cli_version":"0.199.0","source":"cli"}})
            .to_string(),
    ];
    for c in 1..=10u64 {
        let text = if c == 1 {
            "short-1".to_string()
        } else {
            "a".repeat(lengths[c as usize])
        };
        lines.push(
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}})
                .to_string(),
        );
    }
    fs::write(&rollout, lines.join("\n") + "\n").unwrap();

    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let page = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    let serialized = serde_json::to_vec(&page).unwrap().len();
    assert!(
        serialized <= PAGE_BYTES,
        "messages_page serialized ChatPage exceeded PAGE_BYTES: {serialized} > {PAGE_BYTES}"
    );
    // Oldest event (stored cursor 2 -> shifted cursor 3) had to be trimmed so shifted cursors 4..=11
    // (8 events) remain, and `before` must accurately point to 4 so backward pagination retrieves cursor 3.
    assert_eq!(page.events.len(), 8);
    assert_eq!(page.events.first().map(|e| e.cursor), Some(4));
    assert_eq!(page.events.last().map(|e| e.cursor), Some(11));
    assert_eq!(page.before, Some(4));

    let older = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.199.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            page.before,
        )
        .unwrap();
    assert_eq!(
        older.events.last().map(|e| e.cursor),
        Some(3),
        "paginating backward from before=4 must retrieve trimmed cursor 3 without gaps"
    );

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_open_rejects_generation_at_or_above_untested_namespace_bit() {
    let home = home("bad-gen-bit");
    let mut s = Store::open(&home, "session-1").unwrap();
    s.stop("turn-1", "done").unwrap();
    drop(s);
    let path = home.join("chat/session-1.json");
    let mut disk: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    disk["generation"] = json!(1u64 << 48);
    let bytes = serde_json::to_vec(&disk).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(
        Store::open(&home, "session-1").is_err(),
        "stored generation >= (1 << 48) must be rejected on open"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_read_live_enforces_page_bytes_with_no_transcript_notice() {
    const PAGE_BYTES: usize = 2 * 1024 * 1024;
    let home = home("no-transcript-page-bytes");
    let rollout = home.join("rollout.jsonl");

    // Populate a store with 9 events whose serialized Page WITHOUT `no_transcript` fits just under
    // PAGE_BYTES (leaving < 20 bytes headroom), so adding `no_transcript` pushes it over PAGE_BYTES.
    let mut lines = vec![
        json!({"type":"session_meta","payload":{"id":"conv-notx","cwd":"/project","cli_version":"0.178.0","source":"cli"}})
            .to_string(),
    ];
    let slice = (PAGE_BYTES - 1024) / 9;
    for _ in 0..9 {
        lines.push(
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"a".repeat(slice)}]}})
                .to_string(),
        );
    }
    fs::write(&rollout, lines.join("\n") + "\n").unwrap();

    let mut store = Store::open(&home, "codex-s-notx").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let base_page = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.178.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    let base_len = serde_json::to_vec(&base_page).unwrap().len();
    assert!(base_len <= PAGE_BYTES, "base page must fit: {base_len}");
    let extra = PAGE_BYTES - base_len - 10;
    drop(store);

    // Rebuild with the last message extended so base_len == PAGE_BYTES - 10.
    fs::remove_dir_all(home.join("chat")).unwrap();
    let last_text = "a".repeat(slice + extra);
    *lines.last_mut().unwrap() = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":last_text}]}})
        .to_string();
    fs::write(&rollout, lines.join("\n") + "\n").unwrap();

    let mut store = Store::open(&home, "codex-s-notx").unwrap();
    store.refresh(AgentKind::Codex, &rollout).unwrap();
    let exact_page = store
        .page(
            AgentKind::Codex,
            Some("codex-cli 0.178.0"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    let exact_len = serde_json::to_vec(&exact_page).unwrap().len();
    assert!(
        exact_len <= PAGE_BYTES && PAGE_BYTES - exact_len < 32,
        "expected tight headroom before no_transcript, got {exact_len} / {PAGE_BYTES}"
    );
    drop(store);

    // Remove transcript file so ReadPlan::read_live attaches `no_transcript`.
    fs::remove_file(&rollout).unwrap();
    let meta: nunchiro_core::api::Session = serde_json::from_value(json!({
        "id": "s-notx",
        "kind": "codex",
        "project": "/project",
        "cwd": "/project",
        "label": "s-notx",
        "state": "closed",
        "agent_session_id": null,
        "agent_version": "codex-cli 0.178.0",
        "untested": false,
        "pid": null,
    }))
    .unwrap();
    let mut cache = nunchiro_core::chat::Cache::new(&home);
    let page = cache
        .plan_source(&meta, Some(rollout), None, None)
        .unwrap()
        .read_live(None)
        .unwrap();
    assert!(page.no_transcript.is_some());
    let serialized = serde_json::to_vec(&page).unwrap().len();
    assert!(
        serialized <= PAGE_BYTES,
        "read_live serialized Page with no_transcript exceeded PAGE_BYTES: {serialized} > {PAGE_BYTES}"
    );
    assert_eq!(page.events.len(), 8);
    assert_eq!(page.before, Some(2));

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn chat_banner_caps_oversized_version_and_log_reads_legacy_max_record() {
    const PAGE_BYTES: usize = 2 * 1024 * 1024;
    const MAX_RECORD: usize = PAGE_BYTES - 4 * 1024;

    // (a) Max-size record with a 6 KiB version string still serializes <= PAGE_BYTES.
    let home_a = home("banner-cap-6k");
    let mut store = Store::open(&home_a, "session-1").unwrap();
    let empty_ev = nunchiro_core::chat::Event {
        schema_version: 1,
        cursor: 1,
        data: json!({"kind":"final_text","turn_id":"turn-1","text":""}),
    };
    let overhead = serde_json::to_vec(&empty_ev).unwrap().len();
    let max_text = "x".repeat(MAX_RECORD - overhead);
    store.stop("turn-1", &max_text).unwrap();

    let huge_version = "v".repeat(6 * 1024);
    let page = store
        .page(AgentKind::Claude, Some(&huge_version), &[], None)
        .unwrap();
    let serialized = serde_json::to_vec(&page).unwrap().len();
    assert!(
        serialized <= PAGE_BYTES,
        "max-size record with 6 KiB version string exceeded PAGE_BYTES: {serialized} > {PAGE_BYTES}"
    );
    let banner_ver = page
        .banner
        .as_ref()
        .and_then(|b| b.data["version"].as_str())
        .unwrap();
    assert!(
        banner_ver.chars().count() <= 256,
        "banner version must be capped to <= 256 chars, got {}",
        banner_ver.chars().count()
    );
    // Multi-byte version strings also truncate cleanly on a char boundary.
    let utf8_version = "한".repeat(300);
    let utf8_page = store
        .page(AgentKind::Claude, Some(&utf8_version), &[], None)
        .unwrap();
    assert_eq!(
        utf8_page.banner.unwrap().data["version"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        256
    );
    fs::remove_dir_all(home_a).unwrap();

    // (b) Existing on-disk record of PAGE_BYTES - 100 bytes (> MAX_RECORD) remains readable.
    let home_b = home("legacy-record-read");
    let chat_dir = home_b.join("chat");
    fs::create_dir_all(&chat_dir).unwrap();
    let log_id = "legacylog1";
    let empty_msg = nunchiro_core::chat::Event {
        schema_version: 1,
        cursor: 1,
        data: json!({"kind":"message","role":"user","text":""}),
    };
    let msg_overhead = serde_json::to_vec(&empty_msg).unwrap().len();
    let target_len = PAGE_BYTES - 100;
    assert!(target_len > MAX_RECORD && target_len <= PAGE_BYTES);
    let legacy_ev = nunchiro_core::chat::Event {
        schema_version: 1,
        cursor: 1,
        data: json!({"kind":"message","role":"user","text":"a".repeat(target_len - msg_overhead)}),
    };
    let rec_bytes = serde_json::to_vec(&legacy_ev).unwrap();
    assert_eq!(rec_bytes.len(), target_len);

    let mut data_file = Vec::with_capacity(8 + rec_bytes.len());
    data_file.extend_from_slice(&(rec_bytes.len() as u64).to_be_bytes());
    data_file.extend_from_slice(&rec_bytes);
    fs::write(chat_dir.join(format!("{log_id}.events")), &data_file).unwrap();
    fs::write(chat_dir.join(format!("{log_id}.index")), 0u64.to_be_bytes()).unwrap();
    let state = json!({
        "version": 2,
        "generation": 1,
        "key": "",
        "offset": 0,
        "discarding": false,
        "fingerprint": null,
        "events": { "id": log_id, "count": 1, "end": data_file.len() as u64 },
        "skipped": 0,
    });
    fs::write(
        chat_dir.join("session-legacy.json"),
        serde_json::to_vec(&state).unwrap(),
    )
    .unwrap();

    let opened = Store::open(&home_b, "session-legacy")
        .expect("existing on-disk record between MAX_RECORD and PAGE_BYTES must remain readable");
    let page = opened
        .page(
            AgentKind::Claude,
            Some("2.1.310 (Claude Code)"),
            nunchiro_core::chat::TESTED_VERSIONS,
            None,
        )
        .unwrap();
    assert_eq!(page.events.len(), 1);
    assert_eq!(
        page.events[0].data["text"].as_str().unwrap().len(),
        target_len - msg_overhead
    );
    fs::remove_dir_all(home_b).unwrap();
}

#[test]
fn resumed_chat_reindexes_internal_messages_once() {
    let home = home("internal-messages");
    let path = home.join("fixture.jsonl");
    let prompt = json!({"type":"user","message":{"content":"owner words"}});
    let body = json!({"type":"user","isMeta":true,"sourceToolUseID":"skill","message":{"content":"instructions"}});
    fs::write(&path, format!("{prompt}\n{body}\n")).unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    store.refresh(AgentKind::Claude, &path).unwrap();
    let before = store.generation();
    drop(store);
    let meta = home.join("chat/session-1.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&meta).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("claude_injected");
    fs::write(&meta, serde_json::to_vec(&state).unwrap()).unwrap();
    let mut store = Store::open(&home, "session-1").unwrap();
    for _ in 0..2 {
        store.refresh(AgentKind::Claude, &path).unwrap();
        assert_eq!(store.generation(), before + 1);
        let page = store
            .page(
                AgentKind::Claude,
                Some("2.1.310 (Claude Code)"),
                nunchiro_core::chat::TESTED_VERSIONS,
                None,
            )
            .unwrap();
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.events[0].data["text"], "owner words");
    }
    fs::remove_dir_all(home).unwrap();
}
