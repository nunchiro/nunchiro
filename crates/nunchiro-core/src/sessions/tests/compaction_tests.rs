//! A compaction is no prompt: the records Claude Code writes for one start no turn, so a seat compacted while it
//! sat at its prompt reads idle (or done) as before, and one compacted in the middle of a turn works until its Stop.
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
        .handle(Request::Hook {
            id: f.id.clone(),
            event: event.into(),
            payload,
        })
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
    f.core.handle(Request::Hook {
        id: f.id.clone(),
        event: event.into(),
        payload,
    })
}

fn claude_project_dir(f: &Flood) -> PathBuf {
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
    let proj_dir = claude_project_dir(&f);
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
    assert!(
        err.contains("transcript") || err.contains("No such file"),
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
            &Request::Hook {
                id: f.id.clone(),
                event: "SessionStart".into(),
                payload: json!({"source": "clear", "session_id": cand, "cwd": cwd}),
            },
        ),
        "another session's token must never authorize SessionStart for this session"
    );
    let _ = fs::remove_dir_all(outside_dir);
}
