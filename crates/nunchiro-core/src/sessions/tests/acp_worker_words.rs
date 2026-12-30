//! Real ACP updates through to the line queued for a busy Lead.
use super::acp_perm_mode_tests::{approve_fake_acp, start_acp, wait_step};
use super::*;

fn worker(check: impl FnOnce(&mut Sessions, &str, &str)) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let project = home.join("project");
    fs::create_dir_all(&project).unwrap();
    approve_fake_acp(&home, "fake", &home.join("acp.log"), &[]);
    let mut core = Sessions::open(&home).unwrap();
    let lead = cat_as(&mut core, &project, AgentKind::Claude);
    core.queue.acp_turn(&lead, true).unwrap();
    let id = start_acp(&mut core, &project, "fake");
    core.set_core_parent(&id, &lead);
    wait_step(
        &mut core,
        |c| c.entries[&id].acp.as_ref().unwrap().ready(),
        "ACP ready",
    );
    check(&mut core, &lead, &id);
    let _ = core.handle(Request::Stop);
}

fn turn(core: &mut Sessions, id: &str, prompt: &str) {
    let seq = core.queue.attention(id).completion_seq;
    core.prompt_as_user(id, prompt.into()).unwrap();
    wait_step(
        core,
        |c| c.queue.attention(id).completion_seq == seq + 1,
        "ACP turn end",
    );
}

fn line(core: &mut Sessions, lead: &str) -> String {
    core.wake_parents();
    core.wake_parents();
    let rows = &core.entries[lead].meta.send_queue;
    assert_eq!(rows.len(), 1);
    rows[0].content.clone()
}

#[test]
fn only_this_prompts_final_reply_reaches_the_lead() {
    worker(|core, lead, id| {
        turn(core, id, "wake:chunks");
        assert_eq!(
            line(core, lead),
            "worker acp-fake ended a turn; last message: \"Tests passed\""
        );
        for prompt in ["usage:1:40", "wake:cut", "wake:cancel"] {
            turn(core, id, prompt);
            assert_eq!(
                line(core, lead),
                "worker acp-fake ended a turn (no report yet)",
                "{prompt}"
            );
        }
    });
}

#[test]
fn wake_after_last_card() {
    worker(|core, lead, id| {
        core.prompt_as_user(id, "wake:cards".into()).unwrap();
        wait_step(
            core,
            |c| !c.entries[id].acp.as_ref().unwrap().prompting() && c.queue.items_of(id).len() == 2,
            "both cards and the prompt response",
        );
        for _ in 0..2 {
            assert_eq!(core.queue.attention(id).completion_seq, 0);
            let card = core.queue.items_of(id)[0].id.clone();
            core.answer(&card, queue::Answer::Deny, true).unwrap();
        }
        assert_eq!(core.queue.attention(id).completion_seq, 1);
        assert_eq!(
            line(core, lead),
            "worker acp-fake ended a turn; last message: \"Tests passed\""
        );
    });
}

#[test]
fn quote_one_clean_line_and_screen_before_cutting() {
    worker(|core, lead, id| {
        let long = "é".repeat(220);
        turn(core, id, &format!("say:\"ok\"{long}\nmore"));
        let expected = format!("'ok'{}", "é".repeat(196));
        assert_eq!(
            line(core, lead),
            format!("worker acp-fake ended a turn; last message: \"{expected}\"")
        );
        let token = ["ghp", "a8Kd03mXq71ZpLw55TnRb92V"].join("_");
        turn(core, id, &format!("say:{long}\n{token}"));
        assert_eq!(
            line(core, lead),
            "worker acp-fake ended a turn (no report yet)"
        );
    });
}

#[test]
fn a_lead_cannot_receive_words_above_its_source_mark() {
    use crate::team::{Source, mark_outside};
    worker(|core, lead, id| {
        mark_outside(&core.home, id, Source::Web).unwrap();
        turn(core, id, "say:withheld");
        assert_eq!(
            line(core, lead),
            "worker acp-fake ended a turn (no report yet; after reading: web)"
        );
        mark_outside(&core.home, lead, Source::Web).unwrap();
        turn(core, id, "say:available");
        assert_eq!(
            line(core, lead),
            "worker acp-fake ended a turn; last message (after reading: web): \"available\""
        );
    });
}
