//! A compaction is no prompt: the records Claude Code writes for one start no turn, so a seat compacted while it
//! sat at its prompt reads idle (or done) as before, and one compacted in the middle of a turn works until its Stop.
use super::perm_canon_r2_tests::IsolatedHome;
use super::*;
use serde_json::{Value, json};

/// What a compaction adds to Claude's transcript (Claude Code 2.1.299 to 2.1.333, `trigger` "auto" for an idle one
/// too): the boundary, the summary as a user record, then the files and lists Claude reads again.
fn compaction() -> Vec<Value> {
    vec![
        json!({"type":"system","subtype":"compact_boundary","content":"Conversation compacted","isMeta":false,
            "level":"info","compactMetadata":{"trigger":"auto","preTokens":204518},"uuid":"b1",
            "timestamp":"2026-11-02T19:58:22.180Z"}),
        json!({"type":"user","isCompactSummary":true,"isVisibleInTranscriptOnly":true,"promptId":"p1","uuid":"c1",
            "timestamp":"2026-11-02T19:58:22.176Z","message":{"role":"user","content":
            "This session is being continued from a previous conversation that ran out of context. The summary below covers the earlier portion of the conversation."}}),
        json!({"type":"attachment","attachment":{"type":"compact_file_reference"},"timestamp":"2026-11-02T19:58:22.954Z"}),
        json!({"type":"attachment","attachment":{"type":"task_status"},"timestamp":"2026-11-02T19:58:22.955Z"}),
    ]
}
/// A live seat of the fake `claude`. The queue reads a transcript by the kind a seat was started as, so the seat is
/// started as Claude (a shell's records make no events).
fn claude_seat(name: &str) -> Flood {
    fake_agents();
    let home = scratch(name);
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core.launch(claude_start(&home, &[])).prepare().unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    Flood { core, id, home }
}
fn hook(f: &mut Flood, event: &str, payload: Value) {
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: f.id.clone(),
            event: event.into(),
            payload,
        }))
        .unwrap();
}
/// Compaction transcript records followed by SessionStart(compact); no Stop follows an idle compaction.
fn compacted(f: &mut Flood) {
    read_transcript(f, compaction());
    hook(
        f,
        "SessionStart",
        json!({"hook_event_name":"SessionStart","source":"compact"}),
    );
}

#[test]
fn an_idle_compaction_starts_no_turn() {
    let mut f = claude_seat("compaction-idle");
    hook(&mut f, "UserPromptSubmit", json!({"prompt":"build it"}));
    read_transcript(
        &mut f,
        vec![
            json!({"type":"user","uuid":"u1","message":{"role":"user","content":"build it"}}),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Built."}],"stop_reason":"end_turn"}}),
        ],
    );
    hook(&mut f, "Stop", json!({}));
    let before = f.core.queue.attention(&f.id);
    assert!(!before.working, "the turn ended");
    // An hour at the empty prompt, then Claude Code compacts the conversation on its own.
    compacted(&mut f);
    let after = f.core.queue.attention(&f.id);
    assert!(
        !after.working,
        "an idle compaction is no turn: the seat reads as it did before"
    );
    assert_eq!(after.working_since, before.working_since);
    assert_eq!(after.completion_seq, before.completion_seq, "still done");
}

#[test]
fn a_compaction_inside_a_turn_works_until_the_turns_stop() {
    let mut f = claude_seat("compaction-turn");
    hook(&mut f, "UserPromptSubmit", json!({"prompt":"a long job"}));
    read_transcript(
        &mut f,
        vec![
            json!({"type":"user","uuid":"u1","message":{"role":"user","content":"a long job"}}),
            json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{}}],
                "stop_reason":"tool_use"}}),
            json!({"type":"user","uuid":"u2","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1"}]}}),
        ],
    );
    let before = f.core.queue.attention(&f.id);
    assert!(before.working);
    compacted(&mut f);
    let during = f.core.queue.attention(&f.id);
    assert!(during.working, "the prompt is still being worked on");
    assert_eq!(during.working_since, before.working_since, "the same turn");
    assert_eq!(during.completion_seq, before.completion_seq);
    read_transcript(
        &mut f,
        vec![
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Done."}],"stop_reason":"end_turn"}}),
        ],
    );
    hook(&mut f, "Stop", json!({}));
    let after = f.core.queue.attention(&f.id);
    assert!(!after.working, "the turn's Stop ends it");
    assert_eq!(after.completion_seq, before.completion_seq + 1, "once");
}

#[test]
fn a_compaction_inside_a_slash_skill_turn_works_until_the_turns_stop() {
    let mut f = claude_seat("compaction-slash");
    hook(&mut f, "UserPromptSubmit", json!({"prompt":"/review"}));
    read_transcript(
        &mut f,
        vec![
            json!({"type":"user","uuid":"k1","message":{"role":"user","content":
                "<command-message>review is running…</command-message>\n<command-name>/review</command-name>"}}),
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Reviewing…"}]}}),
        ],
    );
    let before = f.core.queue.attention(&f.id);
    assert!(before.working);
    compacted(&mut f);
    let during = f.core.queue.attention(&f.id);
    assert!(during.working, "the slash skill turn is still running");
    assert_eq!(during.working_since, before.working_since, "the same turn");
    assert_eq!(during.completion_seq, before.completion_seq);
    read_transcript(
        &mut f,
        vec![
            json!({"type":"assistant","message":{"content":[{"type":"text","text":"Looks good."}],"stop_reason":"end_turn"}}),
        ],
    );
    hook(&mut f, "Stop", json!({}));
    let after = f.core.queue.attention(&f.id);
    assert!(!after.working, "the turn's Stop ends it");
    assert_eq!(after.completion_seq, before.completion_seq + 1, "once");
}

fn hook_result(f: &mut Flood, event: &str, payload: Value) -> Response {
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: f.id.clone(),
            event: event.into(),
            payload,
        }))
}

/// Claude's folder for the seat, made here. The caller holds a user home of its own from before the seat starts, else
/// the folder stays in the real `~/.claude` of whoever runs the tests.
fn claude_project_dir(f: &Flood, _own: &IsolatedHome) -> PathBuf {
    let meta = &f.core.entries[&f.id].meta;
    let slug: String = meta
        .cwd
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let root = meta
        .config_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".claude"));
    let dir = root.join("projects").join(slug);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn precompact_sets_compacting_without_working_and_postcompact_clears_it() {
    let mut f = claude_seat("compaction-flag");
    hook(&mut f, "PreCompact", json!({"trigger": "manual"}));
    let during = f.core.queue.attention(&f.id);
    assert!(during.compacting, "PreCompact must set compacting");
    assert!(!during.working, "PreCompact must not set working");
    let snap = f.core.snapshot_session(&f.core.entries[&f.id].meta);
    assert!(snap.attention.compacting);
    assert!(!snap.attention.working);

    hook(&mut f, "PostCompact", json!({"trigger": "manual"}));
    let after = f.core.queue.attention(&f.id);
    assert!(!after.compacting, "PostCompact must clear compacting");
    assert!(!after.working);

    // Mid-turn compaction: working stays true, SessionStart(compact) clears compacting.
    hook(&mut f, "UserPromptSubmit", json!({"prompt": "work"}));
    hook(&mut f, "PreCompact", json!({"trigger": "auto"}));
    assert!(f.core.queue.attention(&f.id).compacting);
    assert!(f.core.queue.attention(&f.id).working);
    hook(
        &mut f,
        "SessionStart",
        json!({"hook_event_name": "SessionStart", "source": "compact"}),
    );
    let resumed = f.core.queue.attention(&f.id);
    assert!(
        !resumed.compacting,
        "SessionStart(compact) must clear compacting"
    );
    assert!(
        resumed.working,
        "mid-turn compaction keeps working until Stop"
    );
}

#[test]
fn compacting_clears_on_turn_and_session_lifecycle_and_never_persists() {
    let mut f = claude_seat("compaction-clear");
    // Subagent PreCompact must not mark the main session compacting.
    hook(&mut f, "PreCompact", json!({"agent_id": "sub-1"}));
    assert!(!f.core.queue.attention(&f.id).compacting);

    for clear_event in ["Stop", "UserPromptSubmit", "SessionEnd"] {
        hook(&mut f, "PreCompact", json!({}));
        assert!(f.core.queue.attention(&f.id).compacting);
        hook(&mut f, clear_event, json!({}));
        assert!(
            !f.core.queue.attention(&f.id).compacting,
            "{clear_event} must clear stale compacting"
        );
    }

    // Out-of-order delayed PreCompact stamped before PostCompact must not stick compacting.
    f.core
        .queue
        .observe(&f.id, "PostCompact", &json!({}), "hook", 200)
        .unwrap();
    f.core
        .queue
        .observe(&f.id, "PreCompact", &json!({}), "hook", 100)
        .unwrap();
    assert!(!f.core.queue.attention(&f.id).compacting);

    // Restart: compacting is shown-only and must never persist in queue.json.
    hook(&mut f, "PreCompact", json!({}));
    assert!(f.core.queue.attention(&f.id).compacting);
    let reopened = crate::queue::Queue::open(&f.home).unwrap();
    assert!(!reopened.attention(&f.id).compacting);
    let raw = fs::read_to_string(f.home.join("queue.json")).unwrap();
    assert!(!raw.contains("\"compacting\""));
}

#[test]
fn session_start_clear_and_compact_adopt_new_id_and_preserve_taint_and_grants() {
    let user = scratch("clear-adopt-user");
    let own = IsolatedHome::new(&user);
    let mut f = claude_seat("clear-adopt");
    let cwd = f.core.entries[&f.id].meta.cwd.clone();
    let subdir = cwd.join("nested");
    fs::create_dir_all(&subdir).unwrap();
    let old_id = f.core.entries[&f.id].meta.agent_session_id.clone().unwrap();

    // Mark outside taint and record a grant before /clear.
    crate::team::mark_outside(&f.home, &f.id, crate::team::Source::Mail).unwrap();
    f.core.grants.parents.insert(f.id.clone(), "lead-1".into());

    // 1. SessionStart(source="clear") with verified cwd and valid transcript_path adopts both.
    let new_id = "11111111-2222-4333-8444-555555555555";
    let proj_dir = claude_project_dir(&f, &own);
    let new_path = proj_dir.join(format!("{new_id}.jsonl"));
    fs::write(&new_path, "").unwrap();
    hook(
        &mut f,
        "SessionStart",
        json!({
            "source": "clear",
            "session_id": new_id,
            "cwd": cwd.display().to_string(),
            "transcript_path": new_path.display().to_string(),
        }),
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(new_id)
    );
    assert_eq!(
        f.core.entries[&f.id].observer.transcript,
        Some(fs::canonicalize(&new_path).unwrap())
    );
    assert_ne!(old_id, new_id);

    // Taint and grants MUST survive /clear adoption intact.
    assert_eq!(f.core.read_outside(&f.id), Some(crate::team::Source::Mail));
    assert_eq!(
        f.core.grants.parents.get(&f.id).map(String::as_str),
        Some("lead-1")
    );

    // 2. SessionStart(source="clear") from nested subdir with no transcript_path clears stale path.
    let third_id = "22222222-3333-4444-8555-666666666666";
    hook(
        &mut f,
        "SessionStart",
        json!({
            "source": "clear",
            "session_id": third_id,
            "cwd": subdir.display().to_string(),
        }),
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(third_id)
    );
    assert_eq!(f.core.entries[&f.id].observer.transcript, None);

    // 3. SessionStart(source="compact") with new id clears compacting and adopts new id.
    hook(&mut f, "PreCompact", json!({"trigger": "auto"}));
    assert!(f.core.queue.attention(&f.id).compacting);
    let fourth_id = "33333333-4444-4555-8666-777777777777";
    hook(
        &mut f,
        "SessionStart",
        json!({
            "source": "compact",
            "session_id": fourth_id,
            "cwd": cwd.display().to_string(),
        }),
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(fourth_id)
    );
    assert!(!f.core.queue.attention(&f.id).compacting);
    assert_eq!(f.core.read_outside(&f.id), Some(crate::team::Source::Mail));
}

#[test]
fn session_start_adversarial_adoption_variants_are_refused() {
    use std::os::unix::fs::symlink;
    let user = scratch("clear-adversarial-user");
    let own = IsolatedHome::new(&user);
    let mut f = claude_seat("clear-adversarial");
    let cwd = f.core.entries[&f.id].meta.cwd.clone();
    let old_id = f.core.entries[&f.id].meta.agent_session_id.clone().unwrap();
    let outside_dir = scratch("clear-outside");
    let escape_link = cwd.join("escape-link");
    symlink(&outside_dir, &escape_link).unwrap();

    // Missing source, unknown source, startup, resume, non-string source, subagent SessionStart.
    let cand = "44444444-5555-4666-8777-888888888888";
    for payload in [
        json!({"session_id": cand, "cwd": cwd}),
        json!({"source": "startup", "session_id": cand, "cwd": cwd}),
        json!({"source": "resume", "session_id": cand, "cwd": cwd}),
        json!({"source": "unknown", "session_id": cand, "cwd": cwd}),
        json!({"source": 42, "session_id": cand, "cwd": cwd}),
        json!({"source": "clear", "agent_id": "sub-1", "session_id": cand, "cwd": cwd}),
        // Missing/empty/relative/mismatched/symlink-escape cwd.
        json!({"source": "clear", "session_id": cand}),
        json!({"source": "clear", "session_id": cand, "cwd": ""}),
        json!({"source": "clear", "session_id": cand, "cwd": "."}),
        json!({"source": "clear", "session_id": cand, "cwd": outside_dir}),
        json!({"source": "clear", "session_id": cand, "cwd": escape_link}),
    ] {
        let err = hook_result(&mut f, "SessionStart", payload.clone()).unwrap_err();
        assert_eq!(err, "Claude session id changed", "payload: {payload}");
        assert_eq!(
            f.core.entries[&f.id].meta.agent_session_id.as_deref(),
            Some(old_id.as_str())
        );
    }

    // Empty and oversized session_id refused as invalid.
    for bad_id in ["", &"a".repeat(81), "../escape"] {
        let err = hook_result(
            &mut f,
            "SessionStart",
            json!({"source": "clear", "session_id": bad_id, "cwd": cwd}),
        )
        .unwrap_err();
        assert_eq!(err, "invalid agent session id", "bad_id: {bad_id}");
        assert_eq!(
            f.core.entries[&f.id].meta.agent_session_id.as_deref(),
            Some(old_id.as_str())
        );
    }

    // Spoofed transcript_path outside Claude's project dir fails atomically without adopting id.
    let _proj_dir = claude_project_dir(&f, &own);
    let evil_transcript = outside_dir.join(format!("{cand}.jsonl"));
    fs::write(&evil_transcript, "").unwrap();
    let err = hook_result(
        &mut f,
        "SessionStart",
        json!({
            "source": "clear",
            "session_id": cand,
            "cwd": cwd,
            "transcript_path": evil_transcript,
        }),
    )
    .unwrap_err();
    assert_eq!(
        err, "transcript outside session data root",
        "unexpected error: {err}"
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(old_id.as_str()),
        "spoofed transcript_path must not partially adopt new session_id"
    );

    // Non-SessionStart hooks with spoofed session_id never change agent_session_id.
    for event in ["PostToolUse", "UserPromptSubmit"] {
        hook(
            &mut f,
            event,
            json!({"source": "clear", "session_id": cand, "cwd": cwd}),
        );
        assert_eq!(
            f.core.entries[&f.id].meta.agent_session_id.as_deref(),
            Some(old_id.as_str()),
            "{event} must never adopt a new session_id"
        );
    }

    // Cross-session collision and wrong-session hook token are both refused.
    let mut launch2 = f.core.launch(claude_start(&f.home, &[])).prepare().unwrap();
    let id2 = f.core.start(&launch2).unwrap().id;
    launch2.committed = true;
    let peer_agent_id = f.core.entries[&id2].meta.agent_session_id.clone().unwrap();
    let err = hook_result(
        &mut f,
        "SessionStart",
        json!({"source": "clear", "session_id": peer_agent_id, "cwd": cwd}),
    )
    .unwrap_err();
    assert_eq!(err, "Claude session id changed");
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(old_id.as_str())
    );
    let peer_token = f.core.entries[&id2].token.clone().unwrap();
    assert!(
        !f.core.authorize_hook(
            &peer_token,
            &Request::Session(crate::api::SessionReq::Hook {
                id: f.id.clone(),
                event: "SessionStart".into(),
                payload: json!({"source": "clear", "session_id": cand, "cwd": cwd}),
            }),
        ),
        "another session's token must never authorize SessionStart for this session"
    );
    let _ = fs::remove_dir_all(outside_dir);
}

#[test]
fn session_start_missing_transcript_path_validates_lexically_and_adopts() {
    use std::os::unix::fs::symlink;
    let user = scratch("clear-missing-transcript-user");
    let own = IsolatedHome::new(&user);
    let mut f = claude_seat("clear-missing-transcript");
    let cwd = f.core.entries[&f.id].meta.cwd.clone();
    let proj_dir = claude_project_dir(&f, &own);
    let outside_dir = scratch("clear-missing-outside");

    // Seed an existing transcript and distant next_search so we prove adoption clears and reschedules.
    let old_id = f.core.entries[&f.id].meta.agent_session_id.clone().unwrap();
    let old_path = proj_dir.join(format!("{old_id}.jsonl"));
    fs::write(&old_path, "").unwrap();
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.observer.transcript = Some(old_path);
    let far_future = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(60))
        .unwrap();
    entry.observer.next_search = far_future;

    // Valid non-existent transcript_path inside expected Claude project dir adopts id and sets search_soon.
    let new_id = "aaaaaaaa-1111-4222-8333-444444444444";
    let missing_path = proj_dir.join(format!("{new_id}.jsonl"));
    assert!(!missing_path.exists());
    hook(
        &mut f,
        "SessionStart",
        json!({
            "source": "clear",
            "session_id": new_id,
            "cwd": cwd,
            "transcript_path": missing_path,
        }),
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(new_id)
    );
    assert_eq!(f.core.entries[&f.id].observer.transcript, None);
    let soon_limit = std::time::Instant::now()
        .checked_add(std::time::Duration::from_secs(2))
        .unwrap();
    assert!(
        f.core.entries[&f.id].observer.next_search <= soon_limit,
        "missing transcript adoption must schedule search_soon"
    );

    // Negative cases: wrong filename, outside parent dir, symlink-escaped parent, dangling symlink, .. traversal.
    let cand = "bbbbbbbb-1111-4222-8333-444444444444";
    let escape_parent = proj_dir.join("escape-parent");
    symlink(&outside_dir, &escape_parent).unwrap();
    let dangling = proj_dir.join(format!("{cand}.jsonl"));
    symlink(outside_dir.join("ghost.jsonl"), &dangling).unwrap();
    let other_name = proj_dir.join("wrong-name.jsonl");
    let outside_missing = outside_dir.join(format!("{cand}.jsonl"));
    let escaped_missing = escape_parent.join(format!("{cand}.jsonl"));
    let parent_traversal = proj_dir
        .join("..")
        .join(proj_dir.file_name().unwrap())
        .join("cccccccc-1111-4222-8333-444444444444.jsonl");
    for (bad_id, bad_path) in [
        (cand, &other_name),
        (cand, &outside_missing),
        (cand, &escaped_missing),
        (cand, &dangling),
        ("cccccccc-1111-4222-8333-444444444444", &parent_traversal),
    ] {
        let err = hook_result(
            &mut f,
            "SessionStart",
            json!({
                "source": "clear",
                "session_id": bad_id,
                "cwd": cwd,
                "transcript_path": bad_path,
            }),
        )
        .unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(
            f.core.entries[&f.id].meta.agent_session_id.as_deref(),
            Some(new_id),
            "bad missing transcript_path ({bad_path:?}) must not adopt {bad_id}"
        );
    }
    let _ = fs::remove_file(dangling);
    let _ = fs::remove_dir_all(outside_dir);
}

#[test]
fn session_start_token_origin_recorded_refused_at_cap_and_in_use_checks_token_and_closing() {
    let mut f = claude_seat("clear-token-cap");
    let cwd = f.core.entries[&f.id].meta.cwd.clone();
    let old_id = f.core.entries[&f.id].meta.agent_session_id.clone().unwrap();
    f.core.entries.get_mut(&f.id).unwrap().meta.token_origin = Some("token-origin-a".into());

    // (a) Token origin of detached old conversation is recorded on adoption.
    let adopted = "12121212-1111-4222-8333-444444444444";
    hook(
        &mut f,
        "SessionStart",
        json!({"source": "clear", "session_id": adopted, "cwd": cwd}),
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(adopted)
    );
    assert!(
        f.core
            .token_origins
            .conversations
            .contains(&crate::store::TokenConversation {
                kind: AgentKind::Claude,
                conversation: old_id.clone(),
                origin: "token-origin-a".into(),
            }),
        "old conversation token origin must be recorded on adoption"
    );

    // (c1) claude_id_in_use refuses adopting an id already recorded in token_conversations.
    let mut launch2 = f.core.launch(claude_start(&f.home, &[])).prepare().unwrap();
    let id2 = f.core.start(&launch2).unwrap().id;
    launch2.committed = true;
    let id2_orig = f.core.entries[&id2].meta.agent_session_id.clone().unwrap();
    let err = f
        .core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: id2.clone(),
            event: "SessionStart".into(),
            payload: json!({"source": "clear", "session_id": old_id, "cwd": cwd}),
        }))
        .unwrap_err();
    assert_eq!(err, "Claude session id changed");
    assert_eq!(
        f.core.entries[&id2].meta.agent_session_id.as_deref(),
        Some(id2_orig.as_str())
    );

    // (c2) claude_id_in_use refuses adopting an id owned by a session currently in `closing`.
    let mut launch3 = f.core.launch(claude_start(&f.home, &[])).prepare().unwrap();
    let id3 = f.core.start(&launch3).unwrap().id;
    launch3.committed = true;
    let closing_conv = f.core.entries[&id3].meta.agent_session_id.clone().unwrap();
    f.core.close(&id3, true, true).unwrap(); // Running -> Closed
    f.core.close(&id3, true, true).unwrap(); // Closed -> self.closing (Undo window)
    assert!(f.core.close_hold.closing.is_some());
    let err = f
        .core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: id2.clone(),
            event: "SessionStart".into(),
            payload: json!({"source": "clear", "session_id": closing_conv, "cwd": cwd}),
        }))
        .unwrap_err();
    assert_eq!(err, "Claude session id changed");
    assert_eq!(
        f.core.entries[&id2].meta.agent_session_id.as_deref(),
        Some(id2_orig.as_str())
    );

    // (b) Fail-closed when token_conversations is at TOKEN_CONVERSATIONS cap.
    let mut idx = 0usize;
    while f.core.token_origins.conversations.len() < crate::store::TOKEN_CONVERSATIONS {
        idx += 1;
        f.core
            .token_origins
            .conversations
            .push(crate::store::TokenConversation {
                kind: AgentKind::Claude,
                conversation: format!("00000000-0000-4000-8000-{idx:012}"),
                origin: "token-filler".into(),
            });
    }
    let over_cap = "34343434-1111-4222-8333-444444444444";
    let err = hook_result(
        &mut f,
        "SessionStart",
        json!({"source": "clear", "session_id": over_cap, "cwd": cwd}),
    )
    .unwrap_err();
    assert!(
        !err.is_empty(),
        "must refuse adoption at token_conversations cap"
    );
    assert_eq!(
        f.core.entries[&f.id].meta.agent_session_id.as_deref(),
        Some(adopted),
        "agent_session_id must stay unchanged when refused at cap"
    );
}

#[test]
fn resuming_pre_clear_conversation_preserves_taint_and_clamps() {
    fake_agents();
    let home = scratch("clear-resume-lineage");
    let mut core = Sessions::open(&home).unwrap();
    let start = claude_start(&home, &[]);
    let mut init_launch = core.launch(start.clone()).prepare().unwrap();
    let s_id = core.start(&init_launch).unwrap().id;
    init_launch.committed = true;
    let cwd = core.entries[&s_id].meta.cwd.clone();
    let old_conv = core.entries[&s_id].meta.agent_session_id.clone().unwrap();

    // Mark taint and security clamps (no_mcp, read_only, restricted Reach) on the session before /clear.
    crate::team::mark_outside(&home, &s_id, crate::team::Source::Mail).unwrap();
    let restricted_reach = crate::caps::Reach {
        private: false,
        web: crate::caps::WebReach::None,
        hands: false,
    };
    {
        let meta = &mut core.entries.get_mut(&s_id).unwrap().meta;
        meta.no_mcp = true;
        meta.read_only = true;
        meta.reach = Some(restricted_reach);
    }
    core.save().unwrap();

    // Adopt a new conversation via /clear.
    let new_conv = "56565656-1111-4222-8333-444444444444";
    core.handle(Request::Session(crate::api::SessionReq::Hook {
        id: s_id.clone(),
        event: "SessionStart".into(),
        payload: json!({"source": "clear", "session_id": new_conv, "cwd": cwd}),
    }))
    .unwrap();
    assert_eq!(
        core.entries[&s_id].meta.agent_session_id.as_deref(),
        Some(new_conv)
    );
    assert!(
        core.entries[&s_id]
            .meta
            .prior_agent_session_ids
            .contains(&old_conv)
    );

    // While live, resuming pre-/clear old_conv must be refused as already running.
    let mut resume_req = start.clone();
    resume_req.resume = Some(old_conv.clone());
    let live_launch = core.launch(resume_req.clone());
    assert!(
        live_launch.conversation_running,
        "live session must still report pre-/clear conversation as running"
    );

    // Stop/close session, then reload from disk to prove prior_agent_session_ids persists.
    core.close(&s_id, true, true).unwrap();
    let mut reopened = Sessions::open(&home).unwrap();
    reopened
        .settings
        .features
        .insert("life.reach".into(), json!("on"));

    let mut launch = reopened.launch(resume_req).prepare().unwrap();
    assert!(
        launch.no_mcp,
        "no_mcp must survive resume of pre-/clear conv"
    );
    assert!(
        launch.read_only,
        "read_only must survive resume of pre-/clear conv"
    );
    let resumed = reopened.start(&launch).unwrap();
    launch.committed = true;

    assert_eq!(
        reopened.read_outside(&resumed.id),
        Some(crate::team::Source::Mail),
        "Source::Mail outside taint must survive resume of pre-/clear conv"
    );
    assert!(resumed.no_mcp);
    assert!(resumed.read_only);
    assert!(
        resumed.resumed_from.contains(&s_id),
        "resumed_from must link pre-/clear session"
    );
    assert_eq!(
        resumed.reach,
        Some(restricted_reach),
        "Reach clamp must survive resume of pre-/clear conv"
    );
    assert!(
        resumed
            .prior_agent_session_ids
            .contains(&new_conv.to_string()),
        "carried-over post-/clear conv must stay on replacement row"
    );

    // Closing the resumed run and resuming the post-/clear `new_conv` must STILL link back to the lineage!
    reopened.close(&resumed.id, true, true).unwrap();
    let mut resume_new = start;
    resume_new.resume = Some(new_conv.into());
    let mut launch_new = reopened.launch(resume_new).prepare().unwrap();
    assert!(launch_new.no_mcp);
    assert!(launch_new.read_only);
    let resumed_new = reopened.start(&launch_new).unwrap();
    launch_new.committed = true;
    assert_eq!(
        reopened.read_outside(&resumed_new.id),
        Some(crate::team::Source::Mail),
        "carried-over post-/clear conv must not be orphaned when closed row was replaced"
    );

    // Bounded per-session adoption cap: exceeding MAX_PRIOR_AGENT_SESSION_IDS fails closed without dropping prior IDs.
    {
        let meta = &mut reopened.entries.get_mut(&resumed_new.id).unwrap().meta;
        let mut n = 0usize;
        while meta.prior_agent_session_ids.len() < crate::store::MAX_PRIOR_AGENT_SESSION_IDS {
            n += 1;
            meta.prior_agent_session_ids
                .push(format!("00000000-0000-4000-9000-{n:012}"));
        }
    }
    let capped_cur = reopened.entries[&resumed_new.id]
        .meta
        .agent_session_id
        .clone();
    let err = reopened
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: resumed_new.id.clone(),
            event: "SessionStart".into(),
            payload: json!({
                "source": "clear",
                "session_id": "67676767-1111-4222-8333-444444444444",
                "cwd": cwd,
            }),
        }))
        .unwrap_err();
    assert!(err.contains("too many prior"));
    assert_eq!(
        reopened.entries[&resumed_new.id].meta.agent_session_id,
        capped_cur
    );

    // Also prove home_lock survives resume of a pre-/clear conversation in a Home seat.
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let mut home_start = claude_start(&seat, &[]);
    home_start.project = seat.clone();
    let mut home_launch = reopened.launch(home_start.clone()).prepare().unwrap();
    let h_id = reopened.start(&home_launch).unwrap().id;
    home_launch.committed = true;
    assert!(reopened.entries[&h_id].meta.home_lock);
    let h_old = reopened.entries[&h_id]
        .meta
        .agent_session_id
        .clone()
        .unwrap();
    let h_cwd = reopened.entries[&h_id].meta.cwd.clone();
    crate::team::mark_outside(&home, &h_id, crate::team::Source::Mail).unwrap();
    let h_new = "68686868-1111-4222-8333-444444444444";
    reopened
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: h_id.clone(),
            event: "SessionStart".into(),
            payload: json!({"source": "clear", "session_id": h_new, "cwd": h_cwd}),
        }))
        .unwrap();
    reopened.close(&h_id, true, true).unwrap();
    let mut h_resume = home_start;
    h_resume.resume = Some(h_old);
    let mut h_launch = reopened.launch(h_resume).prepare().unwrap();
    assert!(
        h_launch.home_lock,
        "home_lock must survive pre-/clear resume"
    );
    let h_resumed = reopened.start(&h_launch).unwrap();
    h_launch.committed = true;
    assert!(h_resumed.home_lock);
    assert_eq!(
        reopened.read_outside(&h_resumed.id),
        Some(crate::team::Source::Mail)
    );
}

#[test]
fn sibling_seat_cannot_adopt_prior_historical_or_preexisting_transcript() {
    let user = scratch("clear-cross-session-user");
    let own = IsolatedHome::new(&user);
    let mut f = claude_seat("clear-cross-session");
    let cwd = f.core.entries[&f.id].meta.cwd.clone();
    let proj_dir = claude_project_dir(&f, &own);

    // Pre-existing owner transcript written BEFORE sibling seat S2 starts.
    let pre_existing_id = "78787878-1111-4222-8333-444444444444";
    let pre_existing_path = proj_dir.join(format!("{pre_existing_id}.jsonl"));
    fs::write(&pre_existing_path, "{\"type\":\"user\"}\n").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(15));

    // S1 runs conv_1, then /clears to conv_2.
    let conv_1 = f.core.entries[&f.id].meta.agent_session_id.clone().unwrap();
    let conv_2 = "89898989-1111-4222-8333-444444444444";
    hook(
        &mut f,
        "SessionStart",
        json!({"source": "clear", "session_id": conv_2, "cwd": cwd}),
    );

    // Start sibling locked seat S2 in the same folder.
    let mut launch2 = f.core.launch(claude_start(&f.home, &[])).prepare().unwrap();
    let s2_id = f.core.start(&launch2).unwrap().id;
    launch2.committed = true;
    f.core.entries.get_mut(&s2_id).unwrap().meta.home_lock = true;
    let s2_orig = f.core.entries[&s2_id]
        .meta
        .agent_session_id
        .clone()
        .unwrap();

    // 1. S2 cannot adopt S1's detached prior conv_1.
    let err = f
        .core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: s2_id.clone(),
            event: "SessionStart".into(),
            payload: json!({"source": "clear", "session_id": conv_1, "cwd": cwd}),
        }))
        .unwrap_err();
    assert_eq!(err, "Claude session id changed");
    assert_eq!(
        f.core.entries[&s2_id].meta.agent_session_id.as_deref(),
        Some(s2_orig.as_str())
    );

    // 2. S2 cannot adopt a historical conversation recorded in `self.ran` (even if its row aged out).
    let historical_id = "90909090-1111-4222-8333-444444444444";
    f.core
        .ran
        .lock()
        .unwrap()
        .note(&f.home, std::iter::once(historical_id))
        .unwrap();
    let err = f
        .core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: s2_id.clone(),
            event: "SessionStart".into(),
            payload: json!({"source": "clear", "session_id": historical_id, "cwd": cwd}),
        }))
        .unwrap_err();
    assert_eq!(err, "Claude session id changed");
    assert_eq!(
        f.core.entries[&s2_id].meta.agent_session_id.as_deref(),
        Some(s2_orig.as_str())
    );

    // 3. S2 cannot adopt a pre-existing owner transcript predating S2.started_at (with OR without transcript_path).
    for payload in [
        json!({
            "source": "clear",
            "session_id": pre_existing_id,
            "cwd": cwd,
            "transcript_path": pre_existing_path,
        }),
        json!({
            "source": "clear",
            "session_id": pre_existing_id,
            "cwd": cwd,
        }),
    ] {
        let err = f
            .core
            .handle(Request::Session(crate::api::SessionReq::Hook {
                id: s2_id.clone(),
                event: "SessionStart".into(),
                payload: payload.clone(),
            }))
            .unwrap_err();
        assert_eq!(err, "Claude session id changed", "payload: {payload}");
        assert_eq!(
            f.core.entries[&s2_id].meta.agent_session_id.as_deref(),
            Some(s2_orig.as_str())
        );
    }
}

#[test]
fn compacting_clears_on_interrupt_command_done_tick_clamps_future_and_rejects_non_string_agent_id()
{
    let mut f = claude_seat("compaction-mf4");
    let cwd = f.core.entries[&f.id].meta.cwd.clone();
    let old_id = f.core.entries[&f.id].meta.agent_session_id.clone().unwrap();

    // 1. Interrupted via screen (`Queue::observe` with source = "screen") clears compacting.
    hook(&mut f, "PreCompact", json!({"trigger": "manual"}));
    assert!(f.core.queue.attention(&f.id).compacting);
    f.core
        .queue
        .observe(
            &f.id,
            "Interrupted",
            &json!({}),
            "screen",
            crate::queue::now_ms(),
        )
        .unwrap();
    assert!(
        !f.core.queue.attention(&f.id).compacting,
        "screen Interrupted must clear compacting"
    );

    // 2. Interrupted via transcript (`Queue::transcript_batch`) clears compacting; stale timestamp before PreCompact does not.
    hook(&mut f, "PreCompact", json!({"trigger": "manual"}));
    assert!(f.core.queue.attention(&f.id).compacting);
    read_transcript(
        &mut f,
        vec![json!({
            "type": "user",
            "timestamp": "2020-01-01T00:00:00.000Z",
            "message": {"role": "user", "content": "[Request interrupted by user]"}
        })],
    );
    assert!(
        f.core.queue.attention(&f.id).compacting,
        "stale transcript Interrupted predating PreCompact must not clear compacting"
    );
    read_transcript(
        &mut f,
        vec![
            json!({"type": "user", "message": {"role": "user", "content": "[Request interrupted by user]"}}),
        ],
    );
    assert!(
        !f.core.queue.attention(&f.id).compacting,
        "transcript Interrupted must clear compacting"
    );

    // 3. CommandDone via transcript (failed /compact) clears compacting.
    hook(&mut f, "PreCompact", json!({"trigger": "manual"}));
    assert!(f.core.queue.attention(&f.id).compacting);
    read_transcript(
        &mut f,
        vec![
            json!({"type": "user", "message": {"role": "user", "content": "<local-command-stdout>Error</local-command-stdout>"}}),
        ],
    );
    assert!(
        !f.core.queue.attention(&f.id).compacting,
        "transcript CommandDone must clear compacting"
    );

    // 4. Queue::tick expires stuck compacting after REPLAY_PROMPT_STALE_MS (5 min).
    hook(&mut f, "PreCompact", json!({"trigger": "auto"}));
    assert!(f.core.queue.attention(&f.id).compacting);
    let live: std::collections::BTreeSet<String> = [f.id.clone()].into_iter().collect();
    f.core
        .queue
        .tick(crate::queue::now_ms() + 300_000, 3_600_000, &live)
        .unwrap();
    assert!(
        !f.core.queue.attention(&f.id).compacting,
        "Queue::tick must expire stale compacting after 5 minutes"
    );

    // 5. Forged future nunchiro_created on PreCompact is clamped to now_ms() so PostCompact clears it.
    let future_ts = crate::queue::now_ms() + 600_000;
    hook(
        &mut f,
        "PreCompact",
        json!({
            "nunchiro_event_id": "evt-future-compact",
            "nunchiro_created": future_ts,
            "trigger": "manual",
        }),
    );
    assert!(f.core.queue.attention(&f.id).compacting);
    hook(&mut f, "PostCompact", json!({"trigger": "manual"}));
    assert!(
        !f.core.queue.attention(&f.id).compacting,
        "forged future PreCompact timestamp must be clamped so PostCompact clears compacting"
    );

    // 6. Non-string, non-null agent_id (e.g., 123) is rejected as non-main in both PreCompact and SessionStart.
    for bad_agent in [json!(123), json!(true), json!([]), json!({})] {
        hook(&mut f, "PreCompact", json!({"agent_id": bad_agent}));
        assert!(
            !f.core.queue.attention(&f.id).compacting,
            "non-string agent_id {bad_agent} must not set compacting"
        );
        let cand = "abababab-1111-4222-8333-444444444444";
        let err = hook_result(
            &mut f,
            "SessionStart",
            json!({
                "source": "clear",
                "agent_id": bad_agent,
                "session_id": cand,
                "cwd": cwd,
            }),
        )
        .unwrap_err();
        assert_eq!(err, "Claude session id changed", "agent_id: {bad_agent}");
        assert_eq!(
            f.core.entries[&f.id].meta.agent_session_id.as_deref(),
            Some(old_id.as_str())
        );
    }
}
