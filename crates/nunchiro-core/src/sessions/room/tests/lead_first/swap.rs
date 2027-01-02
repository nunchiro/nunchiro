//! A replaced core: the Lead it handed over still hears its workers.
use super::*;

#[test]
fn after_the_core_is_replaced_a_question_goes_to_the_lead_again() {
    // This core's own wind-down, and the mark an older core left in the files.
    for (name, stored) in [("lf-swap", false), ("lf-swap-old", true)] {
        let (mut f, lead, worker, _) = led(name);
        let spare = f.home.join("spare");
        fs::create_dir_all(&spare).unwrap();
        let mut core = std::mem::replace(&mut f.core, Sessions::open(&spare).unwrap());
        core.leave().unwrap();
        core.live_leaders(None).unwrap(); // a request that waited on the lock
        if stored {
            core.queue.close(&lead, true).unwrap();
        }
        drop(core);
        f.core = Sessions::open(&f.home).unwrap();
        asks(&mut f, &worker);
        assert_eq!(first(&f).lead, lead);
        pass(&mut f);
        assert!(cards(&f).is_empty(), "{name}: it went to the owner");
    }
}

/// A Lead whose agent ended before the core was replaced, and whose holder is not attached yet: a turn from before that
/// end, read from its transcript only now, says nothing about it.
#[test]
fn an_old_turn_of_a_lead_that_ended_brings_it_no_question() {
    let (mut f, lead, worker, _) = led("lf-swap-ended");
    f.core.queue.close(&lead, true).unwrap();
    restart_over(&mut f, |home| {
        fs::write(home.join(format!("agent-ended-{lead}")), "1\n").unwrap();
    });
    crate::sessions::reattach_tests::unattach(&mut f.core, &lead);
    let payload = json!({ "turn_id": "old" });
    for event in ["UserPromptSubmit", "Stop"] {
        let now = queue::now_ms();
        let queue = &mut f.core.queue;
        queue
            .observe(&lead, event, &payload, "transcript", now)
            .unwrap();
    }
    assert!(f.core.queue.attention(&lead).failed);
    let asked = hook(&mut f, &worker, "PreToolUse", question("AskUserQuestion"));
    assert!(asked.is_none(), "it went to the Lead");
    assert_eq!(questions(&f, &worker), 1, "the owner's card");
}
