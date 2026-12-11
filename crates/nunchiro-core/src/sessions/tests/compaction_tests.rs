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
/// The only hook of a compaction Nunchiro installs (`HOOK_EVENTS` has no PreCompact or PostCompact); no Stop follows.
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
