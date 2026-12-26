//! One turn has one id: a prompt hook's `prompt_id` is its record's `promptId`. The hooks come at once and the records are
//! read later, so each case gives both sources of a worker in an order that Claude produces.
use super::*;

/// The prompt record of the turn that the hooks name `turn`.
fn asked(at: u64, turn: &str) -> Value {
    let mut record = user(at, &format!("r-{turn}-{at}"));
    record["promptId"] = turn.into();
    record
}
/// A record that Claude writes itself inside turn `turn`, or to go on after its end.
fn meta(at: u64, turn: &str, text: &str) -> Value {
    let mut record = asked(at, turn);
    record["isMeta"] = true.into();
    record["message"]["content"] = text.into();
    record
}
fn ended(at: u64, words: &str) -> Value {
    said(at, &format!("m-{at}"), Some(words), Some("end_turn"))
}
fn running(turn: &str) -> Value {
    let mut held = stop(turn, Some("Build started."));
    held["background_tasks"] = json!([{"id": "b1", "status": "running"}]);
    held
}

impl Pair {
    /// The turns that ended, and whether one runs.
    fn turns(&self) -> (u64, bool) {
        let a = self.f.core.queue.attention(&self.worker);
        (a.completion_seq, a.working)
    }
    fn restart_now(&mut self) {
        self.f.core.queue.flush().unwrap();
        self.f.core.queue = queue::Queue::open(&self.f.home).unwrap();
    }
    fn message(&mut self) {
        let prompt = SessionReq::AgentPrompt {
            id: self.worker.clone(),
            text: "next job".into(),
        };
        self.f.core.handle(prompt.into()).unwrap();
        self.waits("sent");
    }
    /// The message is in the queue, also after a delivery tick.
    fn waits(&mut self, why: &str) {
        self.f.core.deliver().unwrap();
        let rows = statuses(&self.f, &self.worker);
        assert_eq!(rows, [("next job".into(), "queued".into())], "{why}");
    }
    fn note(&self) -> bool {
        let items = self.f.core.queue.items_of(&self.worker);
        items.iter().any(|i| i.kind == queue::Kind::Background)
    }
}

/// Both hooks of turn 1 and the prompt hook of turn 2 come before the first record is read.
#[test]
fn records_of_the_turn_before_leave_the_running_turn() {
    // Whether the lead holds a line of an ended turn. An open card makes a line of its own.
    let told = |p: &mut Pair| p.lines().iter().any(|line| line.contains("ended a turn"));
    for card in [false, true] {
        let mut p = Pair::new(&format!("turn-before-{card}"), AgentKind::Claude);
        p.prompt("a");
        let (a, end) = (p.at(), p.at());
        p.stop("a", Some("first words"));
        assert_eq!(p.line(), with("first words"));
        let b = p.at();
        p.prompt("b");
        p.message();
        if card {
            let write = json!({"tool_name": "Write", "tool_input": {"file_path": "/w/a.txt"}});
            p.hook("PermissionRequest", write);
        }
        for (what, record) in [
            ("prompt 1", asked(a, "a")),
            ("end 1", ended(end, "first words")),
            ("prompt 2", asked(b, "b")),
        ] {
            p.records(&[record]);
            assert_eq!(p.turns(), (1, true), "card {card}: {what}");
            assert!(!told(&mut p), "card {card}: {what}");
            p.waits(what);
        }
        let end = p.at();
        p.records(&[ended(end, "second words")]);
        assert_eq!(p.turns(), (2, false), "card {card}: end 2");
        // With a card open the queue reads a prompt record without its time, so the words are in doubt.
        let line = if card {
            PLAIN.into()
        } else {
            with("second words")
        };
        assert_eq!(p.line(), line, "card {card}");
        p.stop("b", Some("second words"));
        assert_eq!(p.turns(), (2, false), "card {card}: Stop 2");
        p.lines();
        let made = 2 + usize::from(card);
        assert_eq!(p.made(), made, "one line for each turn, one for the card");
    }
}

/// Turn 1 is interrupted, which sends no hook. The core starts again before it reads the record of that.
#[test]
fn an_interrupt_read_after_a_restart_leaves_the_next_turn() {
    let mut p = Pair::new("interrupt-restart", AgentKind::Claude);
    p.prompt("a");
    let (cut, b) = (p.at(), p.at());
    p.prompt("b");
    p.restart_now();
    let mut interrupt = asked(cut, "a");
    interrupt["message"]["content"] = "[Request interrupted by user]".into();
    p.records(&[interrupt]);
    assert_eq!(p.turns(), (0, true), "the interrupt of turn 1");
    p.records(&[asked(b, "b")]);
    assert_eq!(p.turns(), (0, true), "the prompt of turn 2");
    p.stop("b", None);
    assert_eq!(p.turns(), (1, false));
}

#[test]
fn a_turn_seen_by_its_hooks_and_its_records_is_one() {
    let mut p = Pair::new("hooks-records", AgentKind::Claude);
    p.prompt("a");
    let (a, end) = (p.at(), p.at());
    p.stop("a", Some("Done."));
    assert_eq!(p.line(), with("Done."));
    p.records(&[asked(a, "a"), ended(end, "Done.")]);
    assert_eq!(p.turns(), (1, false), "hooks first");
    p.lines();
    assert_eq!(p.made(), 1);
    // The Stop hook ends the turn that its record named, also after a note of Claude about an image.
    for (turn, image) in [("b", false), ("c", true)] {
        let done = p.turns().0;
        p.prompt(turn);
        let (at, note) = (p.at(), p.at());
        p.records(&[asked(at, turn)]);
        if image {
            p.records(&[meta(note, turn, "[Image: original 800x600]")]);
        }
        assert_eq!(p.turns(), (done, true), "{turn} runs");
        p.stop(turn, Some("Done too."));
        assert_eq!(p.turns(), (done + 1, false), "the Stop hook of {turn}");
    }
}

/// The transcript is written anew (another inode), so it is read from its start while turn 2 runs.
#[test]
fn a_transcript_read_again_leaves_the_running_turn() {
    let mut p = Pair::new("read-again", AgentKind::Claude);
    let (a, end) = (p.at(), p.at());
    let first = [asked(a, "a"), ended(end, "first words")];
    p.records(&first);
    let b = p.at();
    p.prompt("b");
    p.records(&[asked(b, "b")]);
    p.message();
    let before = p.turns();
    assert_eq!(before, (1, true));
    // The old file stays under another name, so its inode is not given to the new one.
    fs::rename(&p.file, p.f.home.join("before.jsonl")).unwrap();
    p.records(&first);
    assert_eq!(p.turns(), before);
    p.waits("read again");
    let end = p.at();
    p.records(&[asked(b, "b"), ended(end, "second words")]);
    assert_eq!(p.turns(), (2, false));
}

/// The Stop hook of a turn that its record ended already is the only one that knows its background task.
#[test]
fn a_late_stop_hook_keeps_its_background_note() {
    let mut p = Pair::new("late-task", AgentKind::Claude);
    p.prompt("a");
    let (a, end) = (p.at(), p.at());
    p.records(&[asked(a, "a"), ended(end, "Build started.")]);
    p.hook("Stop", running("a"));
    assert!(p.note(), "the note of the idle session");
    assert_eq!(p.turns(), (1, false));
    // The same Stop, but turn 2 runs already: neither it nor the end of its task touches that turn.
    let mut p = Pair::new("later-task", AgentKind::Claude);
    p.prompt("a");
    let (a, end, late) = (p.at(), p.at(), p.at());
    p.records(&[asked(a, "a"), ended(end, "Build started.")]);
    p.prompt("b");
    p.hook_at(late, &store::new_id().unwrap(), "Stop", running("a"));
    assert_eq!(p.turns(), (1, true), "the late Stop");
    p.hook("SubagentStop", json!({"agent_id": "b1"}));
    assert_eq!(p.turns(), (1, true), "the end of its task");
    p.stop("b", None);
    assert_eq!(p.turns(), (2, false));
}

/// Claude goes on after a Stop hook's answer, under the id of the turn that ended.
#[test]
fn a_turn_that_goes_on_with_its_id_ends_again() {
    let mut p = Pair::new("goes-on", AgentKind::Claude);
    p.prompt("a");
    let (a, end) = (p.at(), p.at());
    p.records(&[asked(a, "a"), ended(end, "Done.")]);
    p.stop("a", Some("Done."));
    assert_eq!(p.turns(), (1, false));
    let (more, end) = (p.at(), p.at());
    p.records(&[meta(more, "a", "Stop hook feedback: run the tests")]);
    assert_eq!(p.turns(), (1, true), "Claude goes on");
    p.records(&[ended(end, "Tests pass.")]);
    assert_eq!(p.turns(), (2, false));
}

/// A prompt typed while turn 1 runs: its hook has the id of turn 1, and its record, the only start of turn 2, a new one.
/// The Stop hook of turn 2 can come before that record is read.
#[test]
fn a_queued_prompt_opens_its_turn() {
    for early in [false, true] {
        let mut p = Pair::new(&format!("queued-{early}"), AgentKind::Claude);
        p.prompt("a");
        p.prompt("a");
        p.stop("a", None);
        assert_eq!(p.turns(), (1, false));
        let (b, end) = (p.at(), p.at());
        if early {
            p.stop("b", None);
        }
        p.records(&[asked(b, "b")]);
        assert_eq!(p.turns(), (1, true), "early Stop {early}: turn 2 runs");
        p.records(&[ended(end, "second words")]);
        assert_eq!(p.turns(), (2, false), "early Stop {early}: turn 2 ends");
        if !early {
            p.stop("b", None);
            assert_eq!(p.turns(), (2, false), "its Stop hook");
        }
    }
}
