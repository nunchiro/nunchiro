//! Breaker tests for the words on the wake line, written from the task text alone. Each case feeds a worker's hooks and
//! transcript records in an order an agent can produce, then reads the one line its busy lead holds.
use super::tests::{Fix, statuses};
use super::*;
use crate::team::{Source, mark_outside};
use serde_json::{Value, json};
use std::io::Write;

const PLAIN: &str = "worker w1 ended a turn (no report yet)";

fn with(words: &str) -> String {
    format!("worker w1 ended a turn; last message: \"{words}\"")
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
        f.core.queue.register(&worker, kind, 1).unwrap();
        let file = f.home.join("worker.jsonl");
        let entry = f.core.entries.get_mut(&worker).unwrap();
        entry.meta.kind = kind;
        entry.meta.parent = Some(lead.clone());
        entry.meta.agent_session_id = Some("0123456789abcdef0123456789abcdef".into());
        entry.observer.transcript = Some(file.clone());
        let clock = queue::now_ms() - 60_000;
        Self {
            f,
            lead,
            worker,
            file,
            clock,
        }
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

/// Point 1: the transcript of turn 1 is read only after turn 2 began. On main its end may end turn 2 too early (known);
/// that early line must not carry the words of turn 1, and turn 2's own end must not either.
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
    for line in p.lines() {
        assert!(!line.contains("old words"), "early end: {line}");
    }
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
            said(t[3], "m2", Some("All 12 tests pass."), None),
            said(t[4], "m2", None, Some("end_turn")),
            system(t[5], "turn_duration", ""),
        ];
        if hook_first {
            p.stop("p1", Some("All 12 tests pass."));
            p.lines();
            p.records(&last);
        } else {
            // One record per read, with a look of the core after each.
            for record in last {
                p.records(&[record]);
                p.lines();
            }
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

/// Point 1: a resumed worker. Its new run reads a transcript that holds the conversation from before; and a file written
/// anew (another inode) is read from its start again while a new turn runs.
#[test]
fn breaker_the_history_of_a_resumed_run_is_not_told_as_new() {
    let mut p = Pair::new("resumed", AgentKind::Claude);
    let past = p.clock - 3_600_000;
    let history = [
        user(past, "u0"),
        said(past + 100, "m0", Some("history words"), Some("end_turn")),
        system(past + 200, "turn_duration", ""),
    ];
    let started = Some(p.clock);
    p.f.core.entries.get_mut(&p.worker).unwrap().meta.started_at = started;
    p.records(&history);
    for line in p.lines() {
        assert!(!line.contains("history words"), "at the resume: {line}");
    }
    p.prompt("p1");
    p.stop("p1", Some("fresh words"));
    assert_eq!(p.line(), with("fresh words"));
    // The old file stays under another name, so its inode is not given to the new one.
    fs::rename(&p.file, p.f.home.join("before.jsonl")).unwrap();
    p.prompt("p2");
    p.records(&history);
    p.stop("p2", None);
    for line in p.lines() {
        assert!(!line.contains("history words"), "read again: {line}");
        assert!(!line.contains("fresh words"), "read again: {line}");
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
        let expected = kept_back.map_or_else(|| with(&words), String::from);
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
