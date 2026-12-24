//! Ticket 1094: every real turn end is counted. The fixtures are real record shapes from a lead's night (Claude Code
//! 2.1.330, Code Mode on), cut to the fields the detection reads; every text is "x".
use super::*;

const BACKGROUND: &str = include_str!("fixtures/1094-background-agent.jsonl");
const SCHEDULED: &str = include_str!("fixtures/1094-scheduled-code-mode-turn.jsonl");

fn open(tag: &str) -> (PathBuf, Queue) {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("turn-ends-{tag}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Claude, 1).unwrap();
    (home, q)
}
fn records(text: &str) -> Vec<Value> {
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
/// Each record read on its own, as the observer reads a growing transcript.
fn read(q: &mut Queue, records: &[Value], now: u64) {
    for r in records {
        let (_, end) = q.transcript_cursor("s");
        q.transcript("s", "fixture".into(), end + 1, std::slice::from_ref(r), now)
            .unwrap();
    }
}
fn live() -> BTreeSet<String> {
    BTreeSet::from(["s".to_string()])
}

/// Cause 1: a background agent launched in turn 1 ends while turn 2 runs; Claude writes that end as a queued command
/// (an attachment), not a user record. Was: turn 1's Stop held for the task, turn 2 started inside it, and no later
/// Stop counted (the lead's night: 0 of 36 turn ends after 18:25).
#[test]
fn a_background_agent_end_in_an_attachment_ends_every_turn() {
    let (home, mut q) = open("bg");
    read(&mut q, &records(BACKGROUND), 1000);
    let a = q.attention("s");
    assert_eq!(
        (a.completion_seq, a.working),
        (3, false),
        "three turns, idle"
    );
    assert!(q.items_of("s").is_empty(), "no background note left");
    fs::remove_dir_all(home).ok();
}

/// Cause 1, the task ending inside the turn that launched it: its end is an attachment too, so the Stop is not held.
#[test]
fn a_task_that_ends_inside_its_turn_does_not_hold_the_stop() {
    let (home, mut q) = open("bg-same");
    let all = records(BACKGROUND);
    // Turn 1 (prompt, launch), the task's end read before turn 1's end records.
    let turn = [&all[0], &all[1], &all[6], &all[2], &all[3], &all[4]].map(Clone::clone);
    read(&mut q, &turn, 1000);
    let a = q.attention("s");
    assert_eq!((a.completion_seq, a.working, a.background), (1, false, 0));
    fs::remove_dir_all(home).ok();
}

/// Not a cause, kept as a guard: a turn a scheduled prompt starts (an isMeta user record) in Code Mode (virtual
/// "stop_sequence" records, ticket 1056) ends once, at its real end.
#[test]
fn a_scheduled_code_mode_turn_ends_once_at_its_end() {
    let (home, mut q) = open("sched");
    let all = records(SCHEDULED);
    read(&mut q, &all[..5], 1000);
    let a = q.attention("s");
    assert_eq!(
        (a.completion_seq, a.working),
        (0, true),
        "virtual records end nothing"
    );
    read(&mut q, &all[5..], 1000);
    let a = q.attention("s");
    assert_eq!((a.completion_seq, a.working), (1, false));
    fs::remove_dir_all(home).ok();
}

/// Cause 2: the replayed-hook id set full (32768 ids, under a day of tool calls) refused every hook, so no hook Stop
/// reached the queue. The oldest quarter goes; the hook is taken.
#[test]
fn a_full_hook_id_set_still_takes_hooks() {
    let (home, mut q) = open("seen");
    q.change(|q| {
        for at in 0..SEEN_MAX as u64 {
            q.disk.seen.insert(store::new_id()?, 1_000_000 + at);
        }
        Ok(())
    })
    .unwrap();
    let event = |name: &str, created: u64| journal::Event {
        version: 1,
        event_id: store::new_id().unwrap(),
        session_id: "s".into(),
        event: name.into(),
        payload: json!({}),
        created,
    };
    let now = now_ms();
    q.replay(&event("UserPromptSubmit", now)).unwrap();
    q.replay(&event("Stop", now + 1)).unwrap();
    let a = q.attention("s");
    assert_eq!((a.completion_seq, a.working), (1, false));
    assert!(q.disk.seen.len() <= SEEN_MAX);
    assert!(Queue::open(&home).is_ok(), "the saved store still opens");
    fs::remove_dir_all(home).ok();
}

/// The self-heal: a Stop held for a task whose end never arrives settles after HELD_STOP_MS, also across a core
/// restart (the held Stop is in queue.json).
#[test]
fn a_held_stop_settles_after_a_restart() {
    let (home, mut q) = open("held");
    let all = records(BACKGROUND);
    read(&mut q, &all[..5], 10_000);
    assert!(q.attention("s").working, "held for the background agent");
    drop(q);
    let mut q = Queue::open(&home).unwrap();
    q.tick(10_000 + HELD_STOP_MS - 1, u64::MAX, &live())
        .unwrap();
    assert!(q.attention("s").working, "not before its time");
    q.tick(10_000 + HELD_STOP_MS, u64::MAX, &live()).unwrap();
    let a = q.attention("s");
    assert_eq!((a.completion_seq, a.working), (1, false));
    assert!(q.items_of("s").is_empty());
    fs::remove_dir_all(home).ok();
}

/// A held Stop with a question open waits for the answer; the self-heal never ends a turn that asks.
#[test]
fn a_held_stop_with_a_question_open_waits() {
    let (home, mut q) = open("held-ask");
    read(&mut q, &records(BACKGROUND)[..5], 10_000);
    q.observe(
        "s",
        "Question",
        &json!({"tool_name":"AskUserQuestion","tool_input":{}}),
        "hook",
        10_001,
    )
    .unwrap();
    q.tick(10_000 + HELD_STOP_MS * 2, u64::MAX, &live())
        .unwrap();
    assert!(q.attention("s").working);
    fs::remove_dir_all(home).ok();
}

/// Review r1 point 3: a Stop held for two background tasks; the first ends and Claude starts a turn by itself (no
/// prompt). Its records and output are activity: the held Stop is not settled while that turn shows any.
#[test]
fn a_turn_claude_starts_by_itself_is_not_settled() {
    let (home, mut q) = open("self-turn");
    q.observe("s", "UserPromptSubmit", &json!({}), "hook", 10_000)
        .unwrap();
    let two =
        json!({"background_tasks":[{"id":"a1","status":"running"},{"id":"a2","status":"running"}]});
    q.observe("s", "Stop", &two, "hook", 10_001).unwrap();
    assert_eq!(q.attention("s").background, 2);
    // a1 ends, told as a queued command; Claude starts working on it by itself.
    let done = json!({"type":"attachment","attachment":{"type":"queued_command",
        "prompt":"<task-notification><task-id>a1</task-id><status>completed</status>"}});
    read(&mut q, &[done], 20_000);
    let result = json!({"type":"user","uuid":"r1","message":{"role":"user",
        "content":[{"type":"tool_result","tool_use_id":"t1"}]}});
    read(&mut q, &[result], 50_000);
    q.activity("s", 65_000).unwrap();
    q.tick(10_001 + HELD_STOP_MS, u64::MAX, &live()).unwrap();
    q.tick(80_000, u64::MAX, &live()).unwrap();
    assert!(
        q.attention("s").working,
        "a turn that shows activity is not settled"
    );
    q.tick(65_000 + HELD_STOP_MS, u64::MAX, &live()).unwrap();
    assert!(
        !q.attention("s").working,
        "settled once it showed none for HELD_STOP_MS"
    );
    fs::remove_dir_all(home).ok();
}

/// Review r1 point 2: a prompt journaled long ago (a hook no core took, replayed at the next start) starts no turn;
/// a fresh one does.
#[test]
fn an_old_journaled_prompt_starts_no_turn() {
    let (home, mut q) = open("old-prompt");
    let event = |created: u64| journal::Event {
        version: 1,
        event_id: store::new_id().unwrap(),
        session_id: "s".into(),
        event: "UserPromptSubmit".into(),
        payload: json!({}),
        created,
    };
    q.replay(&event(now_ms() - 3_600_000)).unwrap();
    assert!(
        !q.attention("s").working,
        "an hour-old prompt says nothing about now"
    );
    q.replay(&event(now_ms())).unwrap();
    assert!(q.attention("s").working);
    fs::remove_dir_all(home).ok();
}

#[cfg(test)]
impl Queue {
    /// Test only: `id` is a session of `kind` (the wake tests start shells and read them as agents).
    pub(crate) fn set_kind(&mut self, id: &str, kind: AgentKind) {
        if let Some(s) = self.disk.sessions.get_mut(id) {
            s.kind = kind;
        }
    }
    /// Test only: makes the held Stop of `id`, and its last activity, `ms` older.
    pub(crate) fn age_held_stop(&mut self, id: &str, ms: u64) {
        if let Some(s) = self.disk.sessions.get_mut(id) {
            s.stop_at = s.stop_at.saturating_sub(ms);
        }
        self.age_activity(id, ms);
    }
    /// Test only: makes the last activity of `id` `ms` older.
    pub(crate) fn age_activity(&mut self, id: &str, ms: u64) {
        if let Some(s) = self.disk.sessions.get_mut(id) {
            s.attention.last_activity = s.attention.last_activity.saturating_sub(ms);
        }
        if let Some(at) = self.activity.get_mut(id) {
            *at = at.saturating_sub(ms);
        }
    }
}

/// Ticket 1133: a hook that changes only the replayed ids does not rewrite queue.json; `flush` writes them.
#[test]
fn replayed_ids_alone_do_not_rewrite_the_store() {
    let (home, mut q) = open("seen-only");
    let before = fs::read(home.join("queue.json")).unwrap();
    let id = store::new_id().unwrap();
    q.change(|q| {
        q.disk.seen.insert(id.clone(), now_ms());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        fs::read(home.join("queue.json")).unwrap(),
        before,
        "a seen-only change is not saved"
    );
    q.flush().unwrap();
    assert!(
        Queue::open(&home).unwrap().disk.seen.contains_key(&id),
        "flush saves the ids"
    );
    fs::remove_dir_all(home).ok();
}

/// Test only: the next hook looks at the journal folder, as if the time between two looks had passed.
#[cfg(test)]
impl Queue {
    fn look_due(&mut self) {
        if let Some((due, _)) = &mut self.looked {
            *due = std::time::Instant::now();
        }
    }
}
/// One hook event, as the hook process makes it.
fn hook_event(name: &str, created: u64) -> journal::Event {
    let mut event = journal::Event::new("s".into(), name.into(), json!({})).unwrap();
    event.created = created;
    event
}
/// A look at the journal folder now: a hook that carries no turn state makes it.
fn look(q: &mut Queue) {
    q.look_due();
    q.replay(&hook_event("Notification", now_ms())).unwrap();
}
fn seen(q: &Queue, id: &str) -> bool {
    q.disk.seen.contains_key(id)
}

/// The ids of old events were 96 % of queue.json, written again with each piece of a transcript. An id goes once two
/// looks found no journal file for it; a file counts by its name alone, whatever it holds.
#[test]
fn ids_no_file_can_bring_back_leave_the_store() {
    let (home, mut q) = open("ids-leave");
    let kept = store::new_id().unwrap();
    fs::create_dir_all(home.join("hook-journal")).unwrap();
    fs::write(home.join(format!("hook-journal/{kept}.json")), "").unwrap();
    q.change(|q| {
        q.disk.seen.insert(&kept, now_ms());
        for _ in 0..30_000 {
            q.disk.seen.insert(store::new_id()?, now_ms());
        }
        Ok(())
    })
    .unwrap();
    look(&mut q);
    assert!(q.disk.seen.len() > 30_000, "one look drops nothing");
    look(&mut q);
    q.transcript("s", "fixture".into(), 1, &[], now_ms())
        .unwrap();
    let bytes = fs::metadata(home.join("queue.json")).unwrap().len();
    assert!(bytes < 100_000, "queue.json has {bytes} bytes");
    assert!(seen(&Queue::open(&home).unwrap(), &kept));
    fs::remove_dir_all(home).ok();
}

/// What an old id is for: a Stop the core applied and could not answer waits as a file for the next core start. The
/// turn Claude started by itself since then (its transcript tells it, no hook) must not end by that old Stop.
#[test]
fn an_id_whose_journal_file_waits_is_kept() {
    let (home, mut q) = open("ids-file");
    let at = now_ms() - 23 * 3_600_000;
    q.observe("s", "UserPromptSubmit", &json!({}), "hook", at - 1)
        .unwrap();
    let stop = hook_event("Stop", at);
    q.replay(&stop).unwrap();
    journal::write(&home, &stop).unwrap();
    for _ in 0..3 {
        look(&mut q);
    }
    q.observe("s", "UserPromptSubmit", &json!({}), "transcript", now_ms())
        .unwrap();
    drop(q);
    let mut q = Queue::open(&home).unwrap();
    for (_, event) in journal::recover(&home, now_ms()).unwrap().0 {
        q.replay(&event).unwrap();
    }
    let a = q.attention("s");
    assert_eq!((a.completion_seq, a.working), (1, true));
    fs::remove_dir_all(home).ok();
}

/// The Mac sleeps between the core's save and the hook's own end. After the wake the event is old by the clock on the
/// wall, and the hook writes its file only then: no awake time passed, so its id is still there and stays.
#[test]
fn a_hook_that_writes_its_file_after_a_sleep_keeps_its_id() {
    let (home, mut q) = open("ids-sleep");
    let at = now_ms() - 15 * 60_000;
    q.observe("s", "UserPromptSubmit", &json!({}), "hook", at - 1)
        .unwrap();
    let stop = hook_event("Stop", at);
    q.replay(&stop).unwrap();
    look(&mut q); // before the sleep: no file yet
    q.replay(&hook_event("Notification", now_ms())).unwrap(); // the first hook after the wake
    assert!(seen(&q, &stop.event_id));
    journal::write(&home, &stop).unwrap();
    for _ in 0..3 {
        look(&mut q);
    }
    assert!(seen(&q, &stop.event_id), "its file waits");
    fs::remove_dir_all(home).ok();
}

/// A held permission hook whose first journal write failed has no file for hours, and may still write one when its
/// wait ends badly: its id stays while it waits, and two whole looks after that. A core that starts meanwhile knows
/// nothing of the wait: its first look drops nothing, and the file the hook wrote at the old core's end is there.
#[test]
fn a_waiting_hook_keeps_its_id_without_a_file() {
    let (home, mut q) = open("ids-hold");
    let mut asked = hook_event("PermissionRequest", now_ms());
    asked.payload["tool_name"] = json!("Bash");
    let id = asked.event_id.clone();
    q.replay(&asked).unwrap();
    q.connect(now_ms());
    assert!(q.begin_hook(&id, now_ms()) && q.hold_hook(&id, now_ms()));
    for _ in 0..3 {
        look(&mut q);
    }
    assert!(seen(&q, &id), "the hook still waits");
    q.flush().unwrap();

    let mut next = Queue::open(&home).unwrap();
    look(&mut next);
    let path = journal::write(&home, &asked).unwrap();
    look(&mut next);
    let card = next.items_of("s");
    next.replay(&asked).unwrap();
    assert_eq!(next.items_of("s"), card, "the old card did not come back");
    drop(next);
    fs::remove_file(path).unwrap();

    q.end_hook(&id);
    look(&mut q);
    assert!(seen(&q, &id), "one look after the wait drops nothing");
    look(&mut q);
    assert!(!seen(&q, &id));
    fs::remove_dir_all(home).ok();
}

/// What a look found is in memory only: an id the last core found free has its whole time again in the next one.
#[test]
fn the_first_look_after_a_start_drops_nothing() {
    let (home, mut q) = open("ids-start");
    let old = hook_event("Notification", now_ms());
    q.replay(&old).unwrap();
    look(&mut q);
    q.flush().unwrap();
    let mut q = Queue::open(&home).unwrap();
    look(&mut q);
    assert!(seen(&q, &old.event_id));
    look(&mut q);
    assert!(!seen(&q, &old.event_id));
    fs::remove_dir_all(home).ok();
}

/// A journal folder that cannot be read says nothing about any id: the hook is taken, no id goes, and what the look
/// before it found does not count any more.
#[test]
fn a_folder_that_cannot_be_read_empties_the_set() {
    let (home, mut q) = open("ids-unread");
    let old = hook_event("Notification", now_ms());
    q.replay(&old).unwrap();
    look(&mut q);
    fs::write(home.join("hook-journal"), "").unwrap(); // a file where the folder goes
    look(&mut q);
    assert!(seen(&q, &old.event_id), "no answer drops nothing");
    fs::remove_file(home.join("hook-journal")).unwrap();
    look(&mut q);
    assert!(seen(&q, &old.event_id), "this look is a first one again");
    look(&mut q);
    assert!(!seen(&q, &old.event_id));
    fs::remove_dir_all(home).ok();
}

/// An id that a hook's look dropped is back when that hook's save fails.
#[test]
fn a_dropped_id_is_back_when_the_save_fails() {
    use std::os::unix::fs::PermissionsExt;
    let (home, mut q) = open("ids-undo");
    let old = hook_event("Notification", now_ms());
    q.replay(&old).unwrap();
    look(&mut q);
    q.look_due();
    let prompt = hook_event("UserPromptSubmit", now_ms());
    // No file can be made in the home, so the save of the turn's start fails.
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let refused = q.replay(&prompt);
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(refused.is_err(), "the save was to fail: {refused:?}");
    assert!(seen(&q, &old.event_id));
    fs::remove_dir_all(home).ok();
}

/// A hook whose save fails is not counted as seen. The store goes back, and so do the replayed ids, which no copy
/// is kept of: the id is unseen and an old id this pass dropped is there again. The hook was not acknowledged, so its
/// journal file stays, and its replay is taken then.
#[test]
fn a_hook_whose_save_fails_is_taken_at_its_replay() {
    use std::os::unix::fs::PermissionsExt;
    let (home, mut q) = open("seen-undo");
    let old = store::new_id().unwrap();
    q.change(|q| {
        q.disk.seen.insert(old.clone(), 1); // older than a journal file lives: the next hook drops it
        Ok(())
    })
    .unwrap();
    let event = journal::Event {
        version: 1,
        event_id: store::new_id().unwrap(),
        session_id: "s".into(),
        event: "UserPromptSubmit".into(),
        payload: json!({}),
        created: now_ms(),
    };
    // No file can be made in the home, so the save of the turn's start fails.
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let refused = q.replay(&event);
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(refused.is_err(), "the save was to fail: {refused:?}");
    assert!(!q.attention("s").working, "the store went back");
    assert!(!q.disk.seen.contains_key(&event.event_id));
    assert!(q.disk.seen.contains_key(&old));
    q.replay(&event).unwrap();
    assert!(q.attention("s").working, "the replay is taken");
    assert!(q.disk.seen.contains_key(&event.event_id));
    assert!(!q.disk.seen.contains_key(&old));
    fs::remove_dir_all(home).ok();
}

fn command(name: &str) -> Value {
    json!({"type":"system","subtype":"local_command","content":format!(
        "<command-name>/{name}</command-name>\n<command-message>{name}</command-message>\n<command-args></command-args>")})
}
fn command_reply(text: &str) -> Value {
    json!({"type":"system","subtype":"local_command","content":text})
}

/// Today's Claude writes a slash command and its local answer as system `local_command` records. The answer ends the
/// command, also an error answer; was: the session read as working until it went stale.
#[test]
fn local_command_reply_ends_command() {
    for (name, reply) in [
        ("clear", "<local-command-stdout></local-command-stdout>"),
        (
            "reload-plugins",
            "<local-command-stdout>Reloaded: x</local-command-stdout>",
        ),
        (
            "reload-skills",
            "<local-command-stdout>x</local-command-stdout>",
        ),
        (
            "autocompact",
            "<local-command-stdout>x</local-command-stdout>",
        ),
        (
            "goal",
            "<local-command-stdout>Goal cleared: x</local-command-stdout>",
        ),
        (
            "compact",
            "<local-command-stderr>Error during compaction: x</local-command-stderr>",
        ),
    ] {
        let (home, mut q) = open(&format!("cmd-{name}"));
        q.observe(
            "s",
            "UserPromptSubmit",
            &json!({"prompt": format!("/{name}")}),
            "hook",
            1000,
        )
        .unwrap();
        read(&mut q, &[command(name), command_reply(reply)], 1001);
        let a = q.attention("s");
        assert_eq!(
            (a.completion_seq, a.working),
            (1, false),
            "/{name} with its hook"
        );
        fs::remove_dir_all(home).ok();
        // No hook for it: the command record itself starts the command state.
        let (home, mut q) = open(&format!("cmd-{name}-nohook"));
        read(&mut q, &[command(name)], 1000);
        assert!(q.attention("s").working, "/{name} runs");
        read(&mut q, &[command_reply(reply)], 1001);
        let a = q.attention("s");
        assert_eq!(
            (a.completion_seq, a.working),
            (1, false),
            "/{name} from its records"
        );
        fs::remove_dir_all(home).ok();
    }
}

/// A "!" command's output (Claude's bash mode) is no prompt: no turn starts, so none is left open.
#[test]
fn bash_stdout_is_not_a_prompt() {
    let (home, mut q) = open("bash");
    let user = |uuid: &str, text: &str| json!({"type":"user","uuid":uuid,"message":{"role":"user","content":text}});
    let input = user("b1", "<bash-input>ls</bash-input>");
    let output = user(
        "b2",
        "<bash-stdout>x</bash-stdout><bash-stderr></bash-stderr>",
    );
    assert_eq!(
        crate::waiting::transcript::events(AgentKind::Claude, &output),
        vec![]
    );
    read(&mut q, &[input, output], 1000);
    assert!(!q.attention("s").working, "a ! command starts no turn");
    fs::remove_dir_all(home).ok();
}

/// A skill run as a slash command: Claude writes its `<command-message>` line first. It is a command, not a prompt.
#[test]
fn command_message_first_skill_is_a_command() {
    let skill = json!({"type":"user","uuid":"k1","message":{"role":"user","content":
        "<command-message>x is running…</command-message>\n<command-name>/x</command-name>\n<command-args>y</command-args>"}});
    assert_eq!(
        crate::waiting::transcript::events(AgentKind::Claude, &skill),
        vec![("CommandSubmit".to_string(), json!({}))]
    );
}

/// A command whose answer the core never reads ends at the tick deadline; a model turn (a prompt, or a command that
/// went on to one) never does.
#[test]
fn command_state_ends_at_tick_deadline() {
    let deadline = commands::COMMAND_DEADLINE_MS;
    let (home, mut q) = open("deadline");
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"/x"}),
        "hook",
        10_000,
    )
    .unwrap();
    q.tick(10_000 + deadline - 1, u64::MAX, &live()).unwrap();
    assert!(q.attention("s").working, "not before its time");
    q.tick(10_000 + deadline, u64::MAX, &live()).unwrap();
    let a = q.attention("s");
    assert_eq!((a.completion_seq, a.working), (1, false));
    fs::remove_dir_all(home).ok();
    // A plain prompt's turn is never ended by the deadline.
    let (home, mut q) = open("deadline-prompt");
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"hello"}),
        "hook",
        10_000,
    )
    .unwrap();
    q.tick(10_000 + deadline * 3, u64::MAX, &live()).unwrap();
    assert!(q.attention("s").working, "a model turn ends at its Stop");
    fs::remove_dir_all(home).ok();
    // A skill command that went on to a model turn (a tool ran) ends at that turn's Stop only.
    let (home, mut q) = open("deadline-skill");
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"/x"}),
        "hook",
        10_000,
    )
    .unwrap();
    q.observe("s", "PostToolUse", &json!({}), "hook", 10_001)
        .unwrap();
    q.tick(10_001 + deadline * 3, u64::MAX, &live()).unwrap();
    assert!(q.attention("s").working, "the skill's model turn runs on");
    fs::remove_dir_all(home).ok();
}

/// The next prompt ends a command state: the turn is that prompt's model turn from then on, so a late command answer
/// does not end it.
#[test]
fn command_state_ends_at_next_prompt() {
    let (home, mut q) = open("next-prompt");
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"/x"}),
        "hook",
        10_000,
    )
    .unwrap();
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"hello"}),
        "hook",
        10_001,
    )
    .unwrap();
    // Both forms of the answer: today's system record and the user record Claude 2.1.329 wrote.
    let old = json!({"type":"user","message":{"role":"user","content":"<local-command-stdout>x</local-command-stdout>"}});
    read(
        &mut q,
        &[
            command_reply("<local-command-stdout>x</local-command-stdout>"),
            old,
        ],
        10_002,
    );
    assert!(q.attention("s").working, "the prompt's turn runs on");
    fs::remove_dir_all(home).ok();
}

#[test]
fn skill_prompt_record_with_real_times_survives_compaction() {
    let (home, mut q) = open("skill-times");
    let t = 1_796_083_200_000; // 2026-12-01T00:00:00Z
    let skill = json!({"type":"user","uuid":"k1","timestamp":"2026-12-01T00:00:00.000Z","message":{"role":"user",
        "content":"<command-message>x is running…</command-message>\n<command-name>/x</command-name>"}});
    let body = json!({"type":"user","uuid":"k2","isMeta":true,"timestamp":"2026-12-01T00:00:00.001Z",
        "message":{"role":"user","content":[{"type":"text","text":"Base directory for this skill: example\nDo the skill"}]}});
    let boundary = json!({"type":"system","subtype":"compact_boundary","timestamp":"2026-12-01T00:00:05.000Z",
        "content":"Conversation compacted"});
    read(&mut q, &[skill, body], t + 500);
    read(&mut q, &[boundary], t + 6000);
    let a = q.attention("s");
    assert_eq!(
        (a.completion_seq, a.working),
        (0, true),
        "the skill's model turn runs on"
    );
    fs::remove_dir_all(home).ok();
}

#[test]
fn assistant_record_after_start_clears_command_state() {
    let (home, mut q) = open("skill-assistant");
    let t = 1_796_083_200_000; // 2026-12-01T00:00:00Z
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"/x"}),
        "hook",
        t + 50,
    )
    .unwrap();
    let reply = json!({"type":"assistant","uuid":"a1","timestamp":"2026-12-01T00:00:00.200Z",
        "message":{"role":"assistant","model":"claude-sonnet-4-5","content":[{"type":"text","text":"Working"}]}});
    let boundary = json!({"type":"system","subtype":"compact_boundary","timestamp":"2026-12-01T00:00:05.000Z",
        "content":"Conversation compacted"});
    read(&mut q, &[reply], t + 500);
    read(&mut q, &[boundary], t + 6000);
    let a = q.attention("s");
    assert_eq!(
        (a.completion_seq, a.working),
        (0, true),
        "assistant reply after start marks a model turn"
    );
    fs::remove_dir_all(home).ok();
    // An older assistant record written before the command started does not clear the command state.
    let (home, mut q) = open("cmd-old-assistant");
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"/clear"}),
        "hook",
        t + 5000,
    )
    .unwrap();
    let old_reply = json!({"type":"assistant","uuid":"a0","timestamp":"2026-12-01T00:00:01.000Z",
        "message":{"role":"assistant","model":"claude-sonnet-4-5","content":[{"type":"text","text":"Earlier"}]}});
    read(&mut q, &[old_reply], t + 5100);
    read(
        &mut q,
        &[command_reply(
            "<local-command-stdout></local-command-stdout>",
        )],
        t + 5200,
    );
    let a = q.attention("s");
    assert_eq!(
        (a.completion_seq, a.working),
        (1, false),
        "stale assistant record leaves command state intact"
    );
    fs::remove_dir_all(home).ok();
}

#[test]
fn path_prompt_does_not_start_command_state() {
    let (home, mut q) = open("path-prompt");
    q.observe(
        "s",
        "UserPromptSubmit",
        &json!({"prompt":"/tmp/a.txt explain"}),
        "hook",
        10_000,
    )
    .unwrap();
    let boundary =
        json!({"type":"system","subtype":"compact_boundary","content":"Conversation compacted"});
    read(&mut q, &[boundary], 15_000);
    q.tick(
        15_000 + commands::COMMAND_DEADLINE_MS * 2,
        u64::MAX,
        &live(),
    )
    .unwrap();
    let a = q.attention("s");
    assert_eq!(
        (a.completion_seq, a.working),
        (0, true),
        "a file path prompt is a model turn, not a slash command"
    );
    fs::remove_dir_all(home).ok();
}
