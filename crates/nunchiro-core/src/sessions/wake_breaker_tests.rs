//! Breaker tests for the words on the wake line, written from the task text alone. Each case feeds a worker's hooks and
//! transcript records in an order an agent can produce, then reads the one line its busy lead holds.
use super::tests::{Fix, statuses};
use super::*;
use crate::team::{Source, mark_outside};
use serde_json::{Value, json};
use std::io::Write;

#[path = "turn_id_tests.rs"]
mod turn_id_tests;

const PLAIN: &str = "worker w1 ended a turn (no report yet)";

fn with(words: &str) -> String {
    format!("worker w1 ended a turn; last message: \"{words}\"")
}
/// The same line of a worker that read outside content, for a lead with an equal or higher mark.
fn with_mark(mark: &str, words: &str) -> String {
    format!("worker w1 ended a turn; last message (after reading: {mark}): \"{words}\"")
}

/// A lead (Claude, in a turn, so each line stays queued) and its worker of `kind`, whose transcript is a real file.
struct Pair {
    f: Fix,
    lead: String,
    worker: String,
    file: PathBuf,
    clock: u64,
}
impl Pair {
    fn new(name: &str, kind: AgentKind) -> Self {
        let (mut f, lead, worker) = Fix::pair(&format!("brk-{name}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        // The fixture starts shells: the queue must know the worker as the agent whose records it reads.
        f.core.queue.retain_sessions(|id| id != worker).unwrap();
        // Under 60 s ago: a Stop held for a background task is settled at that age.
        let clock = queue::now_ms() - 30_000;
        f.core.queue.register(&worker, kind, clock).unwrap();
        let file = f.home.join("worker.jsonl");
        let entry = f.core.entries.get_mut(&worker).unwrap();
        entry.meta.kind = kind;
        entry.meta.parent = Some(lead.clone());
        entry.meta.agent_session_id = Some("0123456789abcdef0123456789abcdef".into());
        entry.observer.transcript = Some(file.clone());
        Self {
            f,
            lead,
            worker,
            file,
            clock,
        }
    }
    /// The core starts again; the times after it are later than its start.
    fn restart(&mut self) {
        self.f.core.queue.flush().unwrap();
        self.f.core.queue = queue::Queue::open(&self.f.home).unwrap();
        self.clock = queue::now_ms() + 1_000;
    }
    /// Turn `turn` ended with no words.
    fn silent(&self, turn: u64, why: &str) {
        let queue = &self.f.core.queue;
        let a = queue.attention(&self.worker);
        assert_eq!((a.completion_seq, a.working), (turn, false), "{why}");
        assert_eq!(queue.said(&self.worker, turn), None, "{why}");
    }
    /// A later time (ms) on each call, always in the past.
    fn at(&mut self) -> u64 {
        self.clock += 100;
        self.clock
    }
    /// A worker's hook as `nunchiro hook` sends it, stamped `at`.
    fn hook_at(&mut self, at: u64, id: &str, event: &str, mut payload: Value) {
        payload["nunchiro_event_id"] = id.into();
        payload["nunchiro_created"] = at.into();
        let req = SessionReq::Hook {
            id: self.worker.clone(),
            event: event.into(),
            payload,
        };
        self.f.core.handle(req.into()).unwrap();
    }
    fn hook(&mut self, event: &str, payload: Value) {
        let at = self.at();
        self.hook_at(at, &store::new_id().unwrap(), event, payload);
    }
    fn prompt(&mut self, turn: &str) {
        self.hook(
            "UserPromptSubmit",
            json!({"prompt_id": turn, "turn_id": turn, "prompt": "go"}),
        );
    }
    fn stop(&mut self, turn: &str, words: Option<&str>) {
        self.hook("Stop", stop(turn, words));
    }
    /// Appends records to the transcript and reads them as the core's observer does.
    fn records(&mut self, records: &[Value]) {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
            .unwrap();
        for r in records {
            writeln!(file, "{r}").unwrap();
        }
        for job in self.f.core.transcript_jobs() {
            let (path, result) = job.read();
            self.f.core.apply_transcript(job, path, result).unwrap();
        }
    }
    /// The lines the lead holds after the core looked twice: a second look must change nothing.
    fn lines(&mut self) -> Vec<String> {
        self.f.core.wake_parents();
        self.f.core.wake_parents();
        statuses(&self.f, &self.lead)
            .into_iter()
            .filter(|(text, status)| text.starts_with("worker ") && status != "canceled")
            .map(|(text, _)| text)
            .collect()
    }
    /// Every line ever made, dropped ones too.
    fn made(&self) -> usize {
        statuses(&self.f, &self.lead)
            .iter()
            .filter(|(text, _)| text.starts_with("worker "))
            .count()
    }
    fn line(&mut self) -> String {
        let lines = self.lines();
        assert_eq!(lines.len(), 1, "one line per ended turn: {lines:?}");
        lines[0].clone()
    }
}

fn stop(turn: &str, words: Option<&str>) -> Value {
    json!({"prompt_id": turn, "turn_id": turn, "last_assistant_message": words})
}

/// Epoch ms as a transcript writes it (days to a date: Howard Hinnant's civil_from_days).
fn iso(ms: u64) -> String {
    let (days, day) = ((ms / 86_400_000) as i64, ms % 86_400_000);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (s, ms) = (day / 1000, day % 1000);
    let (h, min, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{ms:03}Z")
}
fn user(at: u64, uuid: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "timestamp": iso(at), "message": {"role": "user", "content": "go"}})
}
/// One record of assistant message `message`: a text block, or a thinking block when `text` is none.
fn said(at: u64, message: &str, text: Option<&str>, stop: Option<&str>) -> Value {
    let block = match text {
        Some(text) => json!({"type": "text", "text": text}),
        None => json!({"type": "thinking", "thinking": "hidden thoughts"}),
    };
    json!({"type": "assistant", "uuid": format!("{message}-{at}"), "timestamp": iso(at), "message": {
        "id": message, "role": "assistant", "model": "claude-opus-5-6", "stop_reason": stop, "content": [block]}})
}
fn system(at: u64, subtype: &str, content: &str) -> Value {
    json!({"type": "system", "subtype": subtype, "uuid": format!("s-{at}"), "timestamp": iso(at), "content": content})
}

/// Points 1 and 5, both agents: a Stop of turn 1 that comes again (the same event, a new copy, a copy stamped later) and
/// a late transcript end of turn 1, all while turn 2 runs. Turn 2 then ends and says nothing.
#[test]
fn breaker_a_repeated_or_late_stop_gives_no_words_to_the_next_turn() {
    for kind in [AgentKind::Claude, AgentKind::Codex] {
        let mut p = Pair::new(&format!("late-stop-{kind:?}"), kind);
        // The core does not see a Codex worker's reads, so it counts as marked: the lead needs the same mark.
        mark_outside(&p.f.home, &p.lead, Source::Tool).unwrap();
        let with = |words: &str| match kind {
            AgentKind::Codex => with_mark("a tool", words),
            _ => with(words),
        };
        p.prompt("t1");
        let (at, event) = (p.at(), store::new_id().unwrap());
        p.hook_at(at, &event, "Stop", stop("t1", Some("old words")));
        assert_eq!(p.line(), with("old words"), "{kind:?}");
        p.prompt("t2");
        p.hook_at(at, &event, "Stop", stop("t1", Some("old words")));
        let copy = store::new_id().unwrap();
        p.hook_at(at, &copy, "Stop", stop("t1", Some("old words")));
        p.stop("t1", Some("old words"));
        if kind == AgentKind::Codex {
            p.records(&[
                json!({"type": "event_msg", "timestamp": iso(at), "payload": {
                "type": "task_complete", "turn_id": "t1", "last_agent_message": "old words"}}),
            ]);
        }
        assert!(p.lines().is_empty(), "{kind:?}: turn 2 still runs");
        p.stop("t2", None);
        let line = p.line();
        assert!(!line.contains("old words"), "{kind:?}: {line}");
        assert!(line.contains("no report yet"), "{kind:?}: {line}");
        p.prompt("t3");
        p.stop("t3", Some("third words"));
        assert_eq!(p.line(), with("third words"), "{kind:?}");
    }
}

/// Point 1: the transcript of turn 1 is read only after turn 2 began. Its end makes no line, and turn 2's own end does
/// not carry the words of turn 1.
#[test]
fn breaker_a_late_transcript_end_gives_no_old_words_to_the_running_turn() {
    let mut p = Pair::new("late-end", AgentKind::Claude);
    p.prompt("p1");
    let (a, b, c) = (p.at(), p.at(), p.at());
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    p.prompt("p2");
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
        system(c, "turn_duration", ""),
    ]);
    assert!(p.lines().is_empty(), "turn 2 runs");
    let (a, b) = (p.at(), p.at());
    p.records(&[
        user(a, "u2"),
        said(b, "m2", Some("new words"), Some("end_turn")),
    ]);
    p.stop("p2", Some("new words"));
    let line = p.line();
    assert!(line == with("new words") || line == PLAIN, "{line}");
}

/// Point 1: Claude writes one message as a thinking record and a text record, both with "end_turn" (real shape, ticket
/// 1094's fixture). The first ends turn 1; the text is read only after turn 2 began.
#[test]
fn breaker_the_second_record_of_a_message_does_not_reach_the_next_turn() {
    let mut p = Pair::new("split-late", AgentKind::Claude);
    let (a, b, c) = (p.at(), p.at(), p.at());
    p.records(&[user(a, "u1"), said(b, "m1", None, Some("end_turn"))]);
    let first = p.line();
    assert!(!first.contains("hidden thoughts"), "{first}");
    p.prompt("p2");
    p.records(&[said(c, "m1", Some("late words"), Some("end_turn"))]);
    for line in p.lines() {
        assert!(!line.contains("late words"), "{line}");
    }
    p.stop("p2", None);
    for line in p.lines() {
        assert!(!line.contains("late words"), "{line}");
    }
    // The words of a turn that ends in order do come.
    p.prompt("p3");
    p.stop("p3", Some("third words"));
    assert_eq!(p.line(), with("third words"));
}

/// Points 1 and 5: the usual turn, seen by both sources, with the hook's Stop before or after the last records. The words
/// are the first ones of the last message (not of the message before its tool call), and the other source, which comes
/// after the line, makes no second line.
#[test]
fn breaker_both_sources_give_one_line_with_the_last_message() {
    for hook_first in [true, false] {
        let mut p = Pair::new(&format!("both-{hook_first}"), AgentKind::Claude);
        p.prompt("p1");
        let t: Vec<u64> = (0..6).map(|_| p.at()).collect();
        p.records(&[
            user(t[0], "u1"),
            said(t[1], "m1", Some("Let me look."), Some("tool_use")),
            json!({"type": "user", "uuid": "r1", "timestamp": iso(t[2]), "message": {"role": "user",
                "content": [{"type": "tool_result", "tool_use_id": "c1", "content": "ok"}]}}),
        ]);
        let last = [
            said(t[3], "m2", None, Some("end_turn")),
            said(t[4], "m2", Some("All 12 tests pass."), Some("end_turn")),
            system(t[5], "turn_duration", ""),
        ];
        if hook_first {
            p.stop("p1", Some("All 12 tests pass."));
            p.lines();
            p.records(&last);
        } else {
            p.records(&last);
            p.lines();
            p.stop("p1", Some("All 12 tests pass."));
        }
        let line = p.line();
        assert_eq!(line, with("All 12 tests pass."), "hook first: {hook_first}");
        assert_eq!(p.made(), 1, "hook first: {hook_first}: never made twice");
    }
}

/// Point 1: a subagent's words, by SubagentStop, by a Stop that carries its agent_id and by a sidechain record; before,
/// inside and after the main turn's end.
#[test]
fn breaker_a_subagents_words_never_show() {
    let mut p = Pair::new("subagent", AgentKind::Claude);
    let sub = |agent: &str| json!({"agent_id": agent, "prompt_id": "p1", "last_assistant_message": "sub words"});
    p.prompt("p1");
    p.hook("SubagentStop", sub("a1"));
    p.stop("p1", Some("main words"));
    p.hook("SubagentStop", sub("a2"));
    assert_eq!(p.line(), with("main words"));
    p.hook("Stop", sub("a3"));
    assert_eq!(p.line(), with("main words"));
    assert_eq!(p.made(), 1);
    p.prompt("p2");
    p.hook("SubagentStop", sub("a4"));
    p.hook("Stop", sub("a5"));
    let at = p.at();
    let mut side = said(at, "m9", Some("sub words"), None);
    side["isSidechain"] = true.into();
    p.records(&[side]);
    p.stop("p2", None);
    assert_eq!(p.line(), PLAIN);
}

/// Point 1: a Stop held for a background task is not the turn's last word. The turn's second Stop is; a new prompt that
/// ends the held turn takes nothing from it; and the task's own words never show.
#[test]
fn breaker_a_stop_held_for_a_background_task_leaves_no_words() {
    let held = |turn: &str, words: &str| {
        let mut v = stop(turn, Some(words));
        v["background_tasks"] = json!([{"id": "b1", "status": "running"}]);
        v
    };
    let mut p = Pair::new("background", AgentKind::Claude);
    p.prompt("p1");
    p.hook("Stop", held("p1", "Build started."));
    assert!(p.lines().is_empty(), "the turn is held");
    p.stop("p1", Some("Build is green."));
    assert_eq!(p.line(), with("Build is green."));
    p.prompt("p2");
    p.hook("Stop", held("p2", "Waiting for it."));
    p.prompt("p3");
    p.stop("p3", None);
    assert_eq!(p.line(), PLAIN, "p2's words are not p3's");
    p.prompt("p4");
    p.hook("Stop", held("p4", "Held again."));
    let task = json!({"agent_id": "b1", "last_assistant_message": "task words"});
    p.hook("SubagentStop", task);
    let line = p.line();
    assert!(!line.contains("task words"), "{line}");
}

/// Point 1: a turn that ends with no last message at all: the user's interrupt, and a /compact at the prompt.
#[test]
fn breaker_an_interrupt_or_a_compaction_ends_with_no_older_words() {
    let mut p = Pair::new("no-stop", AgentKind::Claude);
    p.prompt("p1");
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    p.prompt("p2");
    let at = p.at();
    let mut interrupt = user(at, "i1");
    interrupt["message"]["content"] = "[Request interrupted by user]".into();
    p.records(&[interrupt]);
    assert_eq!(p.line(), PLAIN, "the interrupted turn");
    let (a, b) = (p.at(), p.at());
    let compact = "<command-name>/compact</command-name>";
    p.records(&[
        system(a, "local_command", compact),
        system(b, "compact_boundary", "Conversation compacted"),
    ]);
    assert_eq!(p.line(), PLAIN, "the compaction");
}

/// Point 1: the transcript is written anew (another inode), so the core reads it from its start while turn 2 runs.
#[test]
fn breaker_a_transcript_read_again_brings_no_old_words() {
    let mut p = Pair::new("reread", AgentKind::Claude);
    let (a, b) = (p.at(), p.at());
    let first = [
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ];
    p.records(&first);
    assert_eq!(p.line(), with("old words"));
    // The old file stays under another name, so its inode is not given to the new one.
    fs::rename(&p.file, p.f.home.join("before.jsonl")).unwrap();
    p.prompt("p2");
    p.records(&first);
    p.stop("p2", None);
    for line in p.lines() {
        assert!(!line.contains("old words"), "read again: {line}");
    }
}

/// Point 2, each text as one turn's last message. A token is hidden where a wrong order of steps can lose it: behind the
/// 200-character cut, with a zero-width or a control character inside, on the line after its key.
#[test]
fn breaker_the_words_are_one_clean_short_line_with_no_secret() {
    // Built at run time so that no secret scanner flags the fixture.
    let token = format!("gh{}{}", "p_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    let (head, tail) = token.split_at(12);
    let pem = format!("-----BEGIN {} KEY-----", "PRIVATE");
    let secrets = [
        format!("The key is {token} now"),
        format!("{} {token}", "x".repeat(185)),
        format!("{} {token}", "x".repeat(170)),
        format!("The key is {head}\u{200b}{tail} now"),
        format!("The key is {head}\u{7}{tail} now"),
        "Set password=\nhunter2hunter2 there".into(),
        "Config: {\"password\": \"hunter2hunter2\"}".into(),
        format!("{pem}\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n"),
    ];
    let texts = [
        "He said \"done\"\nand \"more\"".to_string(),
        "\n\n  \nAll good".into(),
        "\u{1b}[31mred\u{1b}[0m \u{202e}abc\u{200b} tab\there\u{2028}next\u{85}x\r\nend".into(),
        "é".repeat(400),
        "\u{200b}\u{202e}\u{7}".into(),
        "   ".into(),
    ];
    let mut p = Pair::new("clean", AgentKind::Claude);
    p.prompt("p0");
    p.stop("p0", Some("All good"));
    assert_eq!(p.line(), with("All good"));
    let start = "worker w1 ended a turn; last message: \"";
    for (n, text) in secrets.iter().chain(&texts).enumerate() {
        p.prompt(&format!("q{n}"));
        p.stop(&format!("q{n}"), Some(text));
        let line = p.line();
        let bad = |c: char| c.is_control() || crate::board::rights::hidden(c);
        assert!(!line.chars().any(bad), "text {n}: {line:?}");
        for part in [&token[..10], &tail[..8], "hunter2", "MIIEvQ"] {
            assert!(!line.contains(part), "{part} of text {n}: {line:?}");
        }
        if line == PLAIN {
            continue; // in doubt the line stays as it is
        }
        let words = (line.strip_prefix(start))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap_or_else(|| panic!("text {n}: {line:?}"));
        assert!(!words.trim().is_empty(), "text {n}: empty quotes");
        assert!(!words.contains('"'), "text {n}: {line:?}");
        assert!(words.chars().count() <= 200, "text {n}: {line:?}");
    }
}

/// Point 3: the marks only rise, so one pair walks through them.
#[test]
fn breaker_marked_words_need_a_lead_with_the_same_mark() {
    let mut p = Pair::new("marks", AgentKind::Claude);
    let web = "worker w1 ended a turn (no report yet; after reading: web)";
    let mail = "worker w1 ended a turn (no report yet; after reading: mail)";
    // The worker's new mark, the lead's new mark, the line (none: it carries the words).
    let steps = [
        (Some(Source::Web), None, Some(web)),
        (None, Some(Source::Tool), Some(web)),
        (None, Some(Source::Web), None),
        (Some(Source::Mail), None, Some(mail)),
        (None, Some(Source::Mail), None),
    ];
    for (n, (worker, lead, kept_back)) in steps.into_iter().enumerate() {
        for (id, mark) in [(&p.worker, worker), (&p.lead, lead)] {
            if let Some(mark) = mark {
                mark_outside(&p.f.home, id, mark).unwrap();
            }
        }
        let words = format!("words of step {n}");
        p.prompt(&format!("p{n}"));
        p.stop(&format!("p{n}"), Some(&words));
        let mark = if n < 3 { "web" } else { "mail" };
        let expected = kept_back.map_or_else(|| with_mark(mark, &words), String::from);
        assert_eq!(p.line(), expected, "step {n}");
    }
}

/// Point 5: a lead that asks something takes no line, and the core tries again each tick: the words are still there, once.
/// A worker's own signal line stays as it is.
#[test]
fn breaker_a_refused_line_keeps_its_words_and_goes_once() {
    let mut p = Pair::new("retry", AgentKind::Claude);
    let ask = queue::Kind::Permission;
    let item = (p.f.core.queue)
        .acp_ask(&p.lead, ask, "run it".into())
        .unwrap();
    p.prompt("p1");
    p.stop("p1", Some("first words"));
    for _ in 0..3 {
        assert!(p.lines().is_empty(), "a lead that asks takes no line");
    }
    p.stop("p1", Some("first words"));
    p.f.core.queue.remove(&item).unwrap();
    assert_eq!(p.line(), with("first words"));
    p.lines();
    assert_eq!(p.made(), 1);
    // The next turn records a signal: that line is as today, with no words added.
    p.prompt("p2");
    let ledger = crate::ledger::Ledger::open(&p.f.home);
    let (task, _) = ledger
        .make(&p.f.home, Some("lead"), "tax", &[], false, 1)
        .unwrap();
    ledger
        .seat_with_write(&task.id, &p.worker, "w1", None, 1, &|_| true, true, None)
        .unwrap();
    let (worker, now) = (p.worker.clone(), queue::now_ms() + 1);
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.set_signal(crate::ledger::Signal::new(
                &worker,
                crate::ledger::SignalOutcome::Done,
                None,
                "all green",
                now,
            ));
            Ok(true)
        })
        .unwrap();
    p.stop("p2", Some("second words"));
    assert_eq!(p.line(), "worker w1 done; signal: \"done: all green\"");
}

/// Point 5: the words are in the lead's line only. Neither the queue's file nor the room's log holds them.
#[test]
fn breaker_the_queue_file_and_the_room_log_hold_no_words() {
    let mut p = Pair::new("stores", AgentKind::Claude);
    p.prompt("p1");
    let at = p.at();
    p.records(&[said(at, "m1", Some("zebra words"), None)]);
    p.stop("p1", Some("zebra words"));
    p.f.core.queue.save().unwrap();
    let stored = |p: &Pair| fs::read_to_string(p.f.home.join("queue.json")).unwrap();
    assert!(!stored(&p).contains("zebra"), "before the line");
    assert_eq!(p.line(), with("zebra words"));
    p.f.core.queue.save().unwrap();
    assert!(!stored(&p).contains("zebra"), "after the line");
    let project = p.f.core.room_project(&p.lead).unwrap();
    let log = crate::room::Log::open(&p.f.home, &project).read().unwrap();
    let said: Vec<_> = log
        .iter()
        .filter(|m| m.kind == crate::room::Kind::Typed && m.to == p.lead)
        .map(|m| m.body.as_str())
        .collect();
    assert_eq!(said, [PLAIN]);
}

// Step 2: written after the code was read. Each case names the state that the code trusts.

/// The time rule after a core restart: `Said.asked` is memory only and 0 then, and the first prompt record that is read
/// sets it, also when that prompt is older than the running turn. The end of turn 1 then counts as turn 2's.
#[test]
fn breaker_2_an_older_prompt_record_after_a_restart_opens_the_time_rule() {
    let mut p = Pair::new("restart", AgentKind::Claude);
    p.prompt("p1");
    let (a, b) = (p.at(), p.at());
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    p.prompt("p2");
    p.f.core.queue.flush().unwrap();
    p.f.core.queue = queue::Queue::open(&p.f.home).unwrap();
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ]);
    for line in p.lines() {
        assert!(!line.contains("old words"), "turn 2 runs: {line}");
    }
}

/// The transcript ended turn 1; the user's /compact started a command turn, which has no id. The Stop hook of turn 1, a
/// slow process stamped before the command, ends that command turn and brings turn 1's words a second time.
#[test]
fn breaker_2_a_slow_stop_hook_gives_no_words_to_a_command() {
    let mut p = Pair::new("slow-stop", AgentKind::Claude);
    p.prompt("p1");
    let (a, b, stopped, c) = (p.at(), p.at(), p.at(), p.at());
    p.records(&[user(a, "u1")]);
    p.records(&[said(b, "m1", Some("old words"), Some("end_turn"))]);
    assert_eq!(p.line(), with("old words"));
    let compact = "<command-name>/compact</command-name>";
    p.records(&[system(c, "local_command", compact)]);
    assert!(p.lines().is_empty(), "the command runs");
    let id = store::new_id().unwrap();
    p.hook_at(stopped, &id, "Stop", stop("p1", Some("old words")));
    for line in p.lines() {
        assert!(!line.contains("old words"), "the command's end: {line}");
    }
}

/// A token split by a character that no reader sees, but that the shared hidden set does not name.
#[test]
fn breaker_2_no_invisible_character_hides_a_secret() {
    let token = format!("gh{}{}", "p_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    let (head, tail) = token.split_at(16);
    let mut p = Pair::new("invisible", AgentKind::Claude);
    let mut shown = vec![];
    for c in [
        '\u{180e}',
        '\u{034f}',
        '\u{115f}',
        '\u{3164}',
        '\u{ffa0}',
        '\u{fe0f}',
        '\u{e0100}',
    ] {
        let turn = format!("p{:x}", u32::from(c));
        p.prompt(&turn);
        p.stop(&turn, Some(&format!("The key is {head}{c}{tail} now")));
        if p.line().contains(tail) {
            shown.push(format!("U+{:04X}", u32::from(c)));
        }
    }
    assert!(shown.is_empty(), "the token is shown with {shown:?} in it");
}

/// Usual ways to write a password in an answer.
#[test]
fn breaker_2_a_password_in_markdown_or_in_a_url_is_masked() {
    let word = "hunter2hunter2";
    let mut p = Pair::new("markdown", AgentKind::Claude);
    let mut shown = vec![];
    for (n, text) in [
        format!("password: {word}"),
        format!("**Password:** {word}"),
        format!("**Password**: {word}"),
        format!("- `password`: `{word}`"),
        format!("Connect with postgres://app:{word}@db.local/x"),
    ]
    .iter()
    .enumerate()
    {
        p.prompt(&format!("p{n}"));
        p.stop(&format!("p{n}"), Some(text));
        let line = p.line();
        if line.contains(word) {
            shown.push(line);
        }
    }
    assert!(shown.is_empty(), "{shown:#?}");
}

/// The Stop hook of turn 1 is lost and the prompt of turn 2 comes before the transcript is read; then one batch holds
/// both ends. And a prompt that the user queues while turn 1 still runs: its hook is older than turn 1's end.
#[test]
fn breaker_2_a_lost_stop_and_a_queued_prompt_keep_each_turns_words() {
    let mut p = Pair::new("lost-stop", AgentKind::Claude);
    p.prompt("p1");
    let t: Vec<u64> = (0..2).map(|_| p.at()).collect();
    p.prompt("p2");
    let (c, d) = (p.at(), p.at());
    p.records(&[
        user(t[0], "u1"),
        said(t[1], "m1", Some("first words"), Some("end_turn")),
        user(c, "u2"),
        said(d, "m2", Some("second words"), Some("end_turn")),
    ]);
    assert_eq!(p.line(), with("second words"));
    p.prompt("p3");
    let a = p.at();
    p.records(&[user(a, "u3")]);
    p.prompt("p4"); // queued while turn 3 runs
    let (b, c, d) = (p.at(), p.at(), p.at());
    p.records(&[said(b, "m3", Some("third words"), Some("end_turn"))]);
    p.stop("p3", Some("third words"));
    assert_eq!(p.line(), with("third words"));
    p.records(&[user(c, "u4")]);
    assert!(p.lines().is_empty(), "turn 4 runs");
    p.records(&[said(d, "m4", None, Some("end_turn"))]);
    assert_eq!(p.line(), PLAIN);
}

/// Codex sends no prompt hook in every version: the rollout file alone gives the turns, one of them aborted.
#[test]
fn breaker_2_a_codex_rollout_alone_gives_each_turns_words() {
    let mut p = Pair::new("codex-file", AgentKind::Codex);
    mark_outside(&p.f.home, &p.lead, Source::Tool).unwrap();
    let event = |at: u64, kind: &str, turn: &str, words: Option<&str>| {
        json!({"type": "event_msg", "timestamp": iso(at), "payload": {
            "type": kind, "turn_id": turn, "last_agent_message": words}})
    };
    let (a, b, c, d) = (p.at(), p.at(), p.at(), p.at());
    p.records(&[event(a, "task_started", "t1", None)]);
    p.records(&[event(b, "task_complete", "t1", Some("first words"))]);
    assert_eq!(p.line(), with_mark("a tool", "first words"));
    p.records(&[event(c, "task_started", "t2", None)]);
    p.records(&[event(b, "task_complete", "t1", Some("first words"))]);
    assert!(p.lines().is_empty(), "turn 2 runs");
    p.records(&[event(d, "turn_aborted", "t2", Some("cut words"))]);
    assert_eq!(p.line(), PLAIN);
}

/// The whole turn is read late: its hooks came first (no transcript path yet, or the core was away), then all of its
/// records in one batch. The record's prompt has another id than the hook's, so it opens a turn that never was.
#[test]
fn breaker_2_a_turn_read_late_does_not_tell_its_words_twice() {
    let mut p = Pair::new("read-late", AgentKind::Claude);
    p.prompt("p1");
    let (a, b) = (p.at(), p.at());
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ]);
    p.lines();
    let told = statuses(&p.f, &p.lead)
        .iter()
        .filter(|(text, _)| text.contains("old words"))
        .count();
    assert_eq!(told, 1, "the words of one turn, told once");
}

/// An ACP worker has no hook and no transcript: its line stays as it is today, also after a turn with words.
#[test]
fn breaker_2_an_acp_worker_keeps_the_plain_line() {
    let mut p = Pair::new("acp", AgentKind::Acp);
    for _ in 0..2 {
        p.f.core.queue.acp_turn(&p.worker, true).unwrap();
        assert!(p.lines().is_empty(), "the turn runs");
        p.f.core.queue.acp_turn(&p.worker, false).unwrap();
        assert_eq!(p.line(), PLAIN);
    }
}

/// The clock goes back an hour between two turns: the newer turn may lose its words, but never shows the older ones.
#[test]
fn breaker_2_a_clock_that_goes_back_brings_no_old_words() {
    let mut p = Pair::new("clock", AgentKind::Claude);
    p.prompt("p1");
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    let back = p.clock - 3_600_000;
    p.records(&[user(back, "u2")]);
    assert!(p.lines().is_empty(), "turn 2 runs");
    p.records(&[said(back + 9, "m2", Some("new words"), Some("end_turn"))]);
    let line = p.line();
    assert!(!line.contains("old words"), "{line}");
}

// Repairs 2: the same trap in three more orders.

/// A core that started again after turn 1 reads that turn's records only then: they are older than what the store saw.
#[test]
fn a_turn_read_after_a_restart_does_not_tell_its_words_twice() {
    let mut p = Pair::new("read-restart", AgentKind::Claude);
    p.prompt("p1");
    let (a, b) = (p.at(), p.at());
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    p.restart();
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ]);
    assert_eq!(p.f.core.queue.attention(&p.worker).completion_seq, 2);
    assert_eq!(p.f.core.queue.said(&p.worker, 2), None);
    // The next real turn has its words.
    p.prompt("p2");
    p.stop("p2", Some("new words"));
    assert_eq!(p.f.core.queue.said(&p.worker, 3), Some("new words"));
}

/// The records of turn 1 are read before its two hooks, which come slowly: they open and end a turn that never was.
#[test]
fn slow_hooks_after_the_records_do_not_tell_the_words_twice() {
    let mut p = Pair::new("slow-hooks", AgentKind::Claude);
    let (asked, a, b, stopped) = (p.at(), p.at(), p.at(), p.at());
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ]);
    assert_eq!(p.line(), with("old words"));
    let go = json!({"prompt_id": "p1", "prompt": "go"});
    p.hook_at(asked, &store::new_id().unwrap(), "UserPromptSubmit", go);
    let end = stop("p1", Some("old words"));
    p.hook_at(stopped, &store::new_id().unwrap(), "Stop", end);
    assert_eq!(p.f.core.queue.attention(&p.worker).completion_seq, 2);
    assert_eq!(p.f.core.queue.said(&p.worker, 2), None);
}

/// Turn 1 is read late, and its message has a thinking record and a text record: the second fills in nothing either.
#[test]
fn a_split_message_read_late_does_not_tell_its_words_twice() {
    let mut p = Pair::new("split-twice", AgentKind::Claude);
    p.prompt("p1");
    let (a, b, c) = (p.at(), p.at(), p.at());
    p.stop("p1", Some("old words"));
    assert_eq!(p.line(), with("old words"));
    p.records(&[
        user(a, "u1"),
        said(b, "m1", None, Some("end_turn")),
        said(c, "m1", Some("old words"), Some("end_turn")),
    ]);
    assert_eq!(p.f.core.queue.attention(&p.worker).completion_seq, 2);
    assert_eq!(p.f.core.queue.said(&p.worker, 2), None);
}

/// A slash command that goes on to a model turn is asked for like a prompt: its end has its words, by its records alone.
#[test]
fn a_command_that_becomes_a_turn_has_its_words() {
    let mut p = Pair::new("command-turn", AgentKind::Claude);
    let (a, b, c, d) = (p.at(), p.at(), p.at(), p.at());
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ]);
    assert_eq!(p.line(), with("old words"));
    let review = "<command-name>/review</command-name>";
    p.records(&[
        system(c, "local_command", review),
        said(d, "m2", Some("new words"), Some("end_turn")),
    ]);
    assert_eq!(p.line(), with("new words"));
}

// Repairs 3: what the outside check found.

/// Turn 1 is told by its records. Its prompt hook comes late, the core starts again, and its Stop hook comes.
#[test]
fn a_restart_between_two_late_hooks_does_not_tell_the_words_twice() {
    let mut p = Pair::new("restart-hooks", AgentKind::Claude);
    let (asked, a, b, stopped) = (p.at(), p.at(), p.at(), p.at());
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("old words"), Some("end_turn")),
    ]);
    assert_eq!(p.line(), with("old words"));
    let go = json!({"prompt_id": "p1", "prompt": "go"});
    p.hook_at(asked, &store::new_id().unwrap(), "UserPromptSubmit", go);
    p.restart();
    let end = stop("p1", Some("old words"));
    p.hook_at(stopped, &store::new_id().unwrap(), "Stop", end);
    p.silent(2, "the late Stop hook");
}

/// A command that became turn 1 is read late, the core starts again, and turn 1's last record is read: turn 1 was over
/// before, so neither counts again. A late prompt record with another name does open a turn (known), which ends without
/// the words of turn 1.
#[test]
fn a_late_command_across_a_restart_does_not_tell_the_words_twice() {
    for (n, turns) in [1, 1, 2].into_iter().enumerate() {
        let mut p = Pair::new(&format!("restart-command-{n}"), AgentKind::Claude);
        p.prompt("p1");
        let (a, b) = (p.at(), p.at());
        p.stop("p1", Some("old words"));
        assert_eq!(p.line(), with("old words"));
        let review = system(a, "local_command", "<command-name>/review</command-name>");
        let mut named = review.clone();
        named["promptId"] = "p1".into();
        p.records(&[[review, named, user(a, "u1")][n].clone()]);
        p.restart();
        p.records(&[said(b, "m1", Some("old words"), Some("end_turn"))]);
        assert_eq!(p.f.core.queue.said(&p.worker, 1), None, "after a restart");
        p.silent(turns, "the late record");
    }
}

/// What the words need is memory only: an event that changes nothing else writes no file, as before the words.
#[test]
fn the_times_of_the_words_write_no_file() {
    use std::os::unix::fs::MetadataExt;
    let mut p = Pair::new("no-save", AgentKind::Claude);
    p.prompt("p1");
    let (first, asked, now) = (p.clock, p.at(), p.at());
    let tool = json!({"tool_name": "Read", "tool_use_id": "c1"});
    p.hook_at(now, &store::new_id().unwrap(), "PreToolUse", tool);
    // Each save puts a new file in the place of the old one.
    let written = |p: &Pair| fs::metadata(p.f.home.join("queue.json")).unwrap().ino();
    let before = written(&p);
    let again = json!({"prompt_id": "p1", "at": asked});
    let queue = &mut p.f.core.queue;
    (queue.observe(&p.worker, "UserPromptSubmit", &again, "transcript", now)).unwrap();
    assert_eq!(written(&p), before, "a later time of the same prompt");
    p.restart();
    let before = written(&p);
    let again = json!({"prompt_id": "p1", "at": first});
    let queue = &mut p.f.core.queue;
    (queue.observe(&p.worker, "UserPromptSubmit", &again, "transcript", now)).unwrap();
    assert_eq!(written(&p), before, "a prompt read again after a start");
}

/// Turn 1 ends in every way that is no Stop of its own, then its records are read.
#[test]
fn every_end_of_a_turn_counts_before_its_late_records() {
    for end in ["task", "interrupt", "command", "tick", "deadline", "prompt"] {
        let mut p = Pair::new(&format!("end-{end}"), AgentKind::Claude);
        let slash = matches!(end, "command" | "deadline");
        let go = json!({"prompt_id": "p1", "prompt": if slash { "/review" } else { "go" }});
        p.hook("UserPromptSubmit", go);
        let (a, b) = (p.at(), p.at());
        if matches!(end, "task" | "tick" | "prompt") {
            let mut held = stop("p1", Some("old words"));
            held["background_tasks"] = json!([{"id": "b1", "status": "running"}]);
            p.hook("Stop", held);
        }
        let now = p.at();
        let queue = &mut p.f.core.queue;
        let live = std::collections::BTreeSet::from([p.worker.clone()]);
        match end {
            "task" => p.hook_at(
                now,
                &store::new_id().unwrap(),
                "SubagentStop",
                json!({"agent_id": "b1"}),
            ),
            "interrupt" => {
                (queue.observe(&p.worker, "Interrupted", &json!({}), "hook", now)).unwrap()
            }
            "command" => {
                (queue.observe(&p.worker, "CommandDone", &json!({}), "hook", now)).unwrap()
            }
            // Its own prompt record names another turn, so it ends the held one.
            "prompt" => {}
            _ => queue.tick(now + 200_000, u64::MAX, &live).unwrap(),
        }
        if end != "prompt" {
            p.silent(1, end);
        }
        p.records(&[
            user(a, "u1"),
            said(b, "m1", Some("old words"), Some("end_turn")),
        ]);
        p.silent(2, end);
    }
}

/// A prompt that ends a held turn is newer than that end: its own turn has its words.
#[test]
fn the_turn_after_a_held_one_has_its_words() {
    let mut p = Pair::new("after-held", AgentKind::Claude);
    p.prompt("p1");
    let mut held = stop("p1", Some("Build started."));
    held["background_tasks"] = json!([{"id": "b1", "status": "running"}]);
    p.hook("Stop", held);
    p.prompt("p2");
    p.stop("p2", Some("second words"));
    assert_eq!(p.line(), with("second words"));
}

/// The thinking of m1 ended turn 1; its text comes after the prompt of turn 2, and is written after it too.
#[test]
fn a_message_that_ended_a_turn_gives_the_next_one_nothing() {
    let mut p = Pair::new("one-id", AgentKind::Claude);
    let (a, b) = (p.at(), p.at());
    p.records(&[user(a, "u1"), said(b, "m1", None, Some("end_turn"))]);
    p.prompt("p2");
    let c = p.at();
    p.records(&[said(c, "m1", Some("first words"), Some("end_turn"))]);
    p.silent(2, "the text of m1");
    p.prompt("p3");
    p.stop("p3", Some("third words"));
    assert_eq!(p.line(), with("third words"));
}

/// A prompt of the same millisecond as the last end may be older than it.
#[test]
fn a_prompt_at_the_time_of_the_last_end_is_not_newer() {
    let mut p = Pair::new("same-ms", AgentKind::Claude);
    p.prompt("p1");
    p.stop("p1", Some("first words"));
    let (asked, id) = (p.clock, store::new_id().unwrap());
    p.hook_at(asked, &id, "UserPromptSubmit", json!({"prompt_id": "p2"}));
    p.stop("p2", Some("other words"));
    p.silent(2, "in doubt");
}

/// While turn 3 runs, the record that ended turn 1 is read. Its words are not the last ones, so only its time stops them.
#[test]
fn an_answer_from_two_turns_ago_does_not_come_back() {
    let mut p = Pair::new("two-ago", AgentKind::Claude);
    p.prompt("p1");
    let b = p.at();
    p.stop("p1", Some("first words"));
    p.prompt("p2");
    p.stop("p2", Some("second words"));
    assert_eq!(p.line(), with("second words"));
    p.prompt("p3");
    p.records(&[said(b, "m1", Some("first words"), Some("end_turn"))]);
    let a = p.f.core.queue.attention(&p.worker);
    assert_eq!((a.completion_seq, a.working), (2, true), "turn 3 runs");
    p.stop("p3", None);
    p.silent(3, "the first answer");
}

/// The net under the rules: the same words as the last ones do not come again. The lines themselves stay: one for each
/// turn, at the same look of the core.
#[test]
fn the_same_words_do_not_come_twice_in_a_row() {
    let walk = |name: &str, texts: [&str; 4]| {
        let mut p = Pair::new(name, AgentKind::Claude);
        let mut lines = vec![];
        for (n, text) in texts.into_iter().enumerate() {
            p.prompt(&format!("p{n}"));
            assert!(p.lines().is_empty(), "turn {n} runs");
            p.stop(&format!("p{n}"), Some(text));
            lines.push((p.line(), p.made()));
        }
        lines
    };
    let same = walk("same-words", ["Done.", "Done.", "Done.", "More."]);
    let other = walk("other-words", ["One.", "Two.", "Three.", "Four."]);
    let texts: Vec<&str> = same.iter().map(|(l, _)| l.as_str()).collect();
    let (done, more) = (with("Done."), with("More."));
    assert_eq!(texts, [done.as_str(), PLAIN, PLAIN, more.as_str()]);
    let made = |lines: &[(String, usize)]| lines.iter().map(|l| l.1).collect::<Vec<_>>();
    assert_eq!(made(&same), made(&other));
}

/// A message with a secret anywhere in it has no words: no part of it can be trusted to be clean.
#[test]
fn a_message_with_a_secret_is_not_quoted() {
    // Built at run time so that no secret scanner flags the fixture.
    let word = "hunter2hunter2";
    let token = format!("gh{}{}", "p_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8");
    let key = |end: &str| format!("-----{end} {} KEY-----", "PRIVATE");
    let (begin, end, body) = (key("BEGIN"), key("END"), "MIIEvQIBADANBgkqhkiG9w0BAQEF");
    let long = format!("{body}\n").repeat(200);
    let mut shown = vec![];
    for (name, text) in [
        ("first line", format!("password={word} is set")),
        ("later line", format!("Ready.\npassword={word}")),
        (
            "after the cut",
            format!("Ready.\n{}{token}", "a ".repeat(3000)),
        ),
        ("label on a fence", format!("```password:\n{word}\n```")),
        (
            "label on a tilde fence",
            format!("~~~ password:\n{word}\n~~~"),
        ),
        (
            "label, then a fence",
            format!("Password:\n```\n{word}\n```"),
        ),
        (
            "key begins on a fence",
            format!("```{begin}\n{body}\n{end}\n```"),
        ),
        ("key ends on a fence", format!("{begin}\n{body}\n```{end}")),
        (
            "only its end, on a fence",
            format!("{body}\n{body}\n```{end}"),
        ),
        ("key with \\r\\n", format!("{begin}\r\n{body}\r\n{end}\r\n")),
        ("end with \\r\\n", format!("{body}\r\n{body}\r\n{end}\r\n")),
        ("label with \\r\\n", format!("password:\r\n{word}\r\n")),
        ("label with \\r", format!("password:\r{word}")),
        ("long key", format!("{begin}\n{long}{end}")),
        ("end of a long key", format!("{long}{end}")),
        (
            "address",
            format!("Ready.\npostgres://app:{word}@db.local/x"),
        ),
        (
            "bold address",
            format!("Ready.\npostgres://app:**{word}**@db.local/x"),
        ),
        ("bold", format!("Ready.\n**Password:** {word}")),
        ("bold with __", format!("Ready.\n__Password:__ {word}")),
        (
            "bold with __, then the colon",
            format!("Ready.\n__Password__: {word}"),
        ),
        (
            "unseen",
            format!("Ready.\n{}\u{200b}{}", &token[..9], &token[9..]),
        ),
    ] {
        if let Some(words) = crate::ledger::redact::first_words(&text) {
            shown.push((name, words.chars().take(40).collect::<String>()));
        }
    }
    assert!(shown.is_empty(), "{shown:#?}");
}

// Repairs 4.

/// A text that was refused closes its message: the next part of it can be the bare secret. The Stop hook has the whole
/// text, so it closes the message too, in every order with the records.
#[test]
fn a_refused_text_leaves_nothing_to_the_rest_of_its_message() {
    let (label, word) = ("password=hunter2hunter2", "hunter2hunter2");
    for order in [
        "records",
        "thinking, hook, text",
        "prompt, hook, records",
        "hook, records",
    ] {
        let mut p = Pair::new(&format!("refused-{}", order.len()), AgentKind::Claude);
        p.prompt("p1");
        let (a, b, c, d) = (p.at(), p.at(), p.at(), p.at());
        let end = Some("end_turn");
        let (asked, thought) = (user(a, "u1"), said(b, "m1", None, end));
        let parts = [
            said(c, "m1", Some(label), end),
            said(d, "m1", Some(word), end),
        ];
        match order {
            "records" => p.records(&[asked]),
            "thinking, hook, text" => {
                p.records(&[asked, thought]);
                p.stop("p1", Some(label));
                p.records(&parts[1..]);
            }
            "prompt, hook, records" => {
                p.records(&[asked]);
                p.stop("p1", Some(label));
            }
            _ => {
                p.stop("p1", Some(label));
                p.records(&[asked]);
            }
        }
        p.records(&parts);
        p.silent(if order == "hook, records" { 2 } else { 1 }, order);
    }
}

/// A Stop hook with a clean text closes nothing: the text record still fills the turn that the thinking ended.
#[test]
fn a_clean_stop_hook_leaves_the_turn_to_the_text_record() {
    let mut p = Pair::new("clean-hook", AgentKind::Claude);
    p.prompt("p1");
    let (a, b, c) = (p.at(), p.at(), p.at());
    p.records(&[user(a, "u1"), said(b, "m1", None, Some("end_turn"))]);
    p.stop("p1", Some("All good."));
    p.records(&[said(c, "m1", Some("All good."), Some("end_turn"))]);
    assert_eq!(p.line(), with("All good."));
}

/// The clock moved back before the core started again: the store has seen later times than the start.
#[test]
fn a_clock_that_goes_back_over_a_restart_brings_no_old_words() {
    let mut p = Pair::new("clock-restart", AgentKind::Claude);
    p.clock = queue::now_ms() + 60_000;
    p.prompt("p1");
    let (a, b) = (p.at(), p.at());
    p.stop("p1", Some("Done."));
    assert_eq!(p.line(), with("Done."));
    p.restart();
    p.records(&[
        user(a, "u1"),
        said(b, "m1", Some("Done."), Some("end_turn")),
    ]);
    p.silent(2, "the clock went back");
}
