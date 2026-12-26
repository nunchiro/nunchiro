//! More orders of events for a resume: a resumed session starts with no card of an ended process, a card of a living
//! process holds every message, and the first message waits for the agent's input box as after a fresh start.
use super::cases::each_case;
use super::*;
use crate::api::{ApprovalReq, SessionReq};
use std::time::Duration;

const LOADING: &[u8] = b"\x1b[2J\x1b[HLoading the conversation\r\n";
fn input_box() -> Vec<u8> {
    footer_bytes("\u{23f5}\u{23f5} accept edits on")
}

/// The two starts that must give the same steps.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    Fresh,
    Resumed,
}
const STARTS: [Start; 2] = [Start::Fresh, Start::Resumed];

/// A core with an approved fake Claude. Each run draws the file "screen" at its start, then each "draw-<session>" the
/// test writes, and again its last one at a resize; its input lands in "got-<session>".
struct Rig {
    core: Option<Sessions>,
    home: PathBuf,
    kind: AgentKind,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::write(self.home.join("stop"), "");
        if let Some(mut core) = self.core.take() {
            let _ = core.handle(Request::Stop);
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}
impl Rig {
    // Holder sockets bind under this home, so it is in the system temp dir, as in reattach_tests.
    fn new(tag: &str) -> Self {
        Self::of(tag, AgentKind::Claude)
    }
    fn of(tag: &str, kind: AgentKind) -> Self {
        let (name, version) = match kind {
            AgentKind::Codex => ("codex", "codex-cli 0.161.0"),
            _ => ("claude", "2.1.326 (Claude Code)"),
        };
        let home = std::env::temp_dir().join(format!("ns-rc-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("bin")).unwrap();
        let home = fs::canonicalize(home).unwrap();
        let bin = home.join("bin").join(name);
        let script = r#"#!/bin/sh
if [ "$1" = --version ]; then echo 'VERSION'; exit 0; fi
if [ "$1" = app-server ]; then exec 'APP_SERVER'; fi
cd 'HOME_DIR' || exit 1
s=$NUNCHIRO_SESSION
stty raw -echo
cp screen "now-$s"
trap 'cat "now-$s"' WINCH
cat > "got-$s" <&0 &
reader=$!
cat "now-$s"
i=0
while [ ! -f stop ] && [ ! -f "quit-$s" ] && [ $i -lt 6000 ]; do
  if [ -f "draw-$s" ]; then mv "draw-$s" "now-$s"; cat "now-$s"; fi
  sleep 0.05
  i=$((i+1))
done
kill $reader
"#
        .replace("HOME_DIR", home.to_str().unwrap())
        .replace("VERSION", version)
        .replace(
            "APP_SERVER",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/codex-app-server"
            ),
        );
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let path = bin.display().to_string();
        let check = crate::approval::command_check(&home, kind, path, vec![], vec![]).unwrap();
        crate::approval::command_grant(&home, kind, check.hash.as_deref().unwrap()).unwrap();
        let core = Some(Sessions::open(&home).unwrap());
        Self { core, home, kind }
    }
    fn c(&mut self) -> &mut Sessions {
        self.core.as_mut().unwrap()
    }
    fn try_start(&mut self, screen: &[u8], resume: Option<&str>) -> Result<String, String> {
        fs::write(self.home.join("screen"), screen).unwrap();
        let start = StartSession {
            kind: self.kind,
            resume: resume.map(String::from),
            ..claude_start(&self.home, &[])
        };
        let mut launch = self.c().launch(start).owner_start().prepare()?;
        let id = self.c().start(&launch)?.id;
        launch.committed = true;
        let now = self.home.join(format!("got-{id}"));
        wait_for("the agent runs", &mut || now.exists());
        self.ticks(300);
        Ok(id)
    }
    fn start(&mut self, screen: &[u8], resume: Option<&str>) -> String {
        self.try_start(screen, resume).unwrap()
    }
    /// A run at its input box with one finished turn: its id and its conversation.
    fn worked(&mut self) -> (String, String) {
        let id = self.start(&input_box(), None);
        self.turn(&id);
        let conversation = self.c().entries[&id].meta.agent_session_id.clone();
        (id, conversation.unwrap())
    }
    fn turn(&mut self, id: &str) {
        self.c().queue.acp_turn(id, true).unwrap();
        self.c().queue.acp_turn(id, false).unwrap();
    }
    fn tick(&mut self) {
        self.c().tick().unwrap();
        self.c().flush_delivery().unwrap();
    }
    fn ticks(&mut self, ms: u64) {
        for _ in 0..ms.div_ceil(20) {
            self.tick();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        wait_for(what, &mut || {
            self.tick();
            done(self)
        });
    }
    fn draw(&mut self, id: &str, bytes: &[u8]) {
        let (part, file) = (self.home.join("part"), self.home.join(format!("draw-{id}")));
        fs::write(&part, bytes).unwrap();
        fs::rename(part, &file).unwrap();
        wait_for("the agent draws", &mut || !file.exists());
        self.ticks(300);
    }
    fn typed(&self, id: &str) -> String {
        let got = fs::read(self.home.join(format!("got-{id}"))).unwrap_or_default();
        String::from_utf8(got).unwrap()
    }
    fn ask(&mut self, id: &str, event: &str) {
        let payload = serde_json::json!({
            "tool_name": "Bash", "tool_input": {"command": "echo same"}, "nunchiro_event_id": event,
        });
        self.hook(id, "PermissionRequest", payload).unwrap();
        self.c().queue.connect(queue::now_ms());
        assert!(self.c().queue.begin_hook(event, queue::now_ms()));
    }
    fn hook(&mut self, id: &str, event: &str, payload: serde_json::Value) -> Response {
        let (id, event) = (id.into(), event.into());
        self.c()
            .handle(Request::Session(SessionReq::Hook { id, event, payload }))
    }
    fn cards(&mut self, id: &str) -> Vec<queue::Decision> {
        let mut items = self.c().queue.items_of(id);
        items.retain(|i| crate::delivery::blocked(std::slice::from_ref(i)));
        items
    }
    fn no_card(&mut self, id: &str, when: &str) {
        let cards = self.cards(id);
        assert!(cards.is_empty(), "{when}: a card is left: {cards:?}");
        assert!(!self.c().queue.attention(id).waiting, "{when}: it waits");
    }
    fn say(&mut self, id: &str, text: &str) -> Response {
        self.c().send("user", id, text.into(), vec![], true)
    }
    fn status(&mut self, id: &str, text: &str) -> String {
        let meta = &self.c().entries[id].meta;
        let mut rows = meta.send_queue.iter().chain(&meta.send_log);
        rows.find(|s| s.content == text).unwrap().status.clone()
    }
    /// The message went in once, with its one Enter, and nothing else did.
    fn delivered_once(&mut self, id: &str, text: &str, when: &str) {
        self.until(&format!("{when}: {text} is not delivered"), |r| {
            r.typed(id).contains(text) && r.status(id, text) == "delivered"
        });
        self.ticks(500);
        assert_eq!(self.typed(id), format!("{text}\r"), "{when}");
    }
    fn kill(&mut self, id: &str) {
        let pid = self.c().entries[id].meta.pid.unwrap();
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    fn ended(&mut self, id: &str) {
        self.until("the end is seen", |r| {
            r.c().entries[id].meta.state != SessionState::Running
        });
    }
    /// The core goes and a new one opens the same home; "between" runs while there is none.
    fn new_core(&mut self, between: impl FnOnce()) {
        self.c().leave().unwrap();
        self.core = None;
        between();
        self.core = Some(Sessions::open(&self.home).unwrap());
    }
    fn end(&mut self, id: &str, how: &str) {
        let pid = self.c().entries[id].meta.pid.unwrap();
        let gone = move || {
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            wait_for("the agent is gone", &mut || {
                !crate::peer::running_since(pid, None)
            });
        };
        let close = SessionReq::Close { id: id.into() };
        match how {
            "closed" => drop(self.c().handle(Request::Session(close)).unwrap()),
            "ended by itself" => {
                fs::write(self.home.join(format!("quit-{id}")), "").unwrap();
                self.until("the agent quits", |r| !r.c().entries[id].agent_live());
                // A shell stays in its place until the tab closes.
                if self.c().entries[id].meta.state == SessionState::Running {
                    self.c().handle(Request::Session(close)).unwrap();
                }
            }
            "quit with the app" => {
                self.c().handle(Request::Stop).unwrap();
                self.core = None;
                self.core = Some(Sessions::open(&self.home).unwrap());
            }
            "ended between two cores" => self.new_core(gone),
            "crash" => {
                // What a kill -9 of the core leaves: the files as they were, before any save of its end.
                let files = ["sessions.json", "queue.json"].map(|n| self.home.join(n));
                let kept = files.clone().map(|f| fs::read(f).unwrap());
                self.new_core(move || {
                    gone();
                    for (file, bytes) in files.iter().zip(kept) {
                        fs::write(file, bytes).unwrap();
                    }
                });
            }
            _ => unreachable!(),
        }
        self.ended(id);
    }
}

/// Whatever way the old run ended, its card (from a hook, or from the screen) is not on the resumed session, and a
/// message goes in.
#[test]
fn every_way_to_end_leaves_no_card_on_the_resumed_session() {
    let ends = [
        "closed",
        "ended by itself",
        "quit with the app",
        "ended between two cores",
        "crash",
    ];
    let cases = ends.map(|how| [(how, "hook"), (how, "screen")]).concat();
    each_case(&cases, |&(how, card)| {
        let n = ends.iter().position(|end| *end == how).unwrap();
        let mut r = Rig::new(&format!("end{n}{card}"));
        let (old, conversation) = r.worked();
        if card == "hook" {
            r.ask(&old, "old");
        } else {
            r.draw(&old, &dialog_after(0));
        }
        assert_eq!(r.cards(&old).len(), 1, "the old run asks");
        r.end(&old, how);
        let new = r.start(&input_box(), Some(&conversation));
        r.no_card(&new, how);
        r.say(&new, "go on").unwrap();
        r.delivered_once(&new, "go on", how);
    });
}

/// The old process still ends while the resume comes, and its last hooks arrive after it.
#[test]
fn late_events_of_the_old_process_make_no_card_on_the_new_one() {
    let mut r = Rig::new("late");
    let (old, conversation) = r.worked();
    r.kill(&old);
    let mut new = None;
    wait_for("the resume is taken", &mut || {
        new = r.try_start(&input_box(), Some(&conversation)).ok();
        r.tick();
        new.is_some()
    });
    let new = new.unwrap();
    let turns = r.c().queue.attention(&new).completion_seq;
    let ask = serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "echo late"}});
    let _ = r.hook(&old, "PermissionRequest", ask.clone());
    let _ = r.hook(&old, "Stop", serde_json::json!({}));
    let _ = r.c().queue.replay(&queue::journal::Event {
        version: 1,
        event_id: "late".into(),
        session_id: old.clone(),
        event: "PermissionRequest".into(),
        payload: ask,
        created: queue::now_ms(),
    });
    r.ticks(300);
    r.no_card(&new, "after the late events");
    assert_eq!(r.c().queue.attention(&new).completion_seq, turns);
    r.say(&new, "go on").unwrap();
    r.delivered_once(&new, "go on", "after the late events");
}

/// The old question is in the terminal text that the resumed run shows above its own output. A new core reads that
/// text again.
#[test]
fn a_new_core_after_the_resume_does_not_bring_the_old_card_back() {
    let mut r = Rig::new("seed");
    let (old, conversation) = r.worked();
    r.draw(&old, &dialog_after(0));
    assert_eq!(r.cards(&old).len(), 1);
    r.end(&old, "closed");
    let new = r.start(b"", Some(&conversation));
    r.no_card(&new, "resumed");
    r.new_core(|| ());
    r.ticks(1500);
    r.no_card(&new, "with a new core");
    r.draw(&new, &input_box());
    r.say(&new, "go on").unwrap();
    r.delivered_once(&new, "go on", "with a new core");
}

/// Two resumes one after the other, each run with a card of its own at its end.
#[test]
fn the_second_resume_has_no_card_of_either_run() {
    let mut r = Rig::new("twice");
    let (first, conversation) = r.worked();
    r.ask(&first, "first");
    r.end(&first, "closed");
    let second = r.start(&input_box(), Some(&conversation));
    r.turn(&second);
    r.ask(&second, "second");
    assert_eq!(r.cards(&second).len(), 1, "only its own card");
    r.end(&second, "quit with the app");
    let third = r.start(&input_box(), Some(&conversation));
    r.no_card(&third, "third run");
    assert_eq!(r.c().queue.attention(&third).completion_seq, 2);
    r.say(&third, "go on").unwrap();
    r.delivered_once(&third, "go on", "third run");
}

/// A message sent at once after the resume meets a start question: it is taken, answers nothing, and goes in once
/// after the box shows.
#[test]
fn the_first_message_never_answers_a_start_question() {
    let mut r = Rig::new("question");
    let (old, conversation) = r.worked();
    r.end(&old, "closed");
    let new = r.start(LOADING, Some(&conversation));
    r.say(&new, "go on").unwrap();
    r.ticks(500);
    assert_eq!(r.typed(&new), "", "typed before the agent showed anything");
    assert_eq!(r.status(&new, "go on"), "queued");
    r.draw(&new, V5_TRUST.as_bytes());
    assert_eq!(r.cards(&new).len(), 1, "the start question has its card");
    r.ticks(1000);
    assert_eq!(r.typed(&new), "", "typed into the start question");
    r.draw(&new, &input_box());
    r.delivered_once(&new, "go on", "after the box");
}

/// The same screens give the same steps after a fresh start and after a resume.
#[test]
fn a_resume_holds_the_first_message_exactly_as_a_fresh_start() {
    let seen = each_case(&STARTS, |&start| {
        let mut r = Rig::new(&format!("same{start:?}"));
        let id = if start == Start::Resumed {
            let (old, conversation) = r.worked();
            r.end(&old, "closed");
            r.start(LOADING, Some(&conversation))
        } else {
            r.start(LOADING, None)
        };
        let mut seen = vec![format!("{}", r.say(&id, "go on").is_ok())];
        for screen in [LOADING, V5_TRUST.as_bytes(), LOADING, &input_box()] {
            r.draw(&id, screen);
            r.ticks(1000);
            seen.push(format!("{} {:?}", r.status(&id, "go on"), r.typed(&id)));
        }
        seen
    });
    let (fresh, resumed) = (&seen[0], &seen[1]);
    assert_eq!(fresh.last().unwrap(), "delivered \"go on\\r\"");
    assert_eq!(resumed, fresh);
}

/// A change of the model with a restart: the queued message moves to the new process and waits for its box.
#[test]
fn a_restart_for_the_model_carries_the_queue_and_waits_for_the_box() {
    let mut r = Rig::new("switch");
    let (old, _) = r.worked();
    let entry = r.c().entries.get_mut(&old).unwrap();
    (entry.args, entry.launch) = (Some(vec![]), Some(vec![]));
    entry.meta.ran_mode = Some("accept edits".into());
    let row = (r.c())
        .begin_send("user", &old, "go on".into(), vec![], true, "queued")
        .unwrap();
    fs::write(r.home.join("screen"), LOADING).unwrap();
    let reply = r.c().handle(Request::Session(SessionReq::SwitchModel {
        id: old,
        model: None,
        effort: None,
        fast: Some(true),
        ultracode: None,
    }));
    let Reply::Started { session, .. } = reply.unwrap() else {
        panic!("no restart")
    };
    let new = session.id;
    let got = r.home.join(format!("got-{new}"));
    wait_for("the agent runs", &mut || got.exists());
    r.ticks(1000);
    r.no_card(&new, "restarted");
    assert_eq!(r.c().queue.attention(&new).completion_seq, 1);
    assert_eq!(r.typed(&new), "", "typed before the box");
    assert_eq!(r.c().entries[&new].meta.send_queue[0].id, row.id);
    r.draw(&new, &input_box());
    r.delivered_once(&new, "go on", "after the box");
}

/// A new core takes over a living process that asks, one started fresh and one resumed: the card stays and holds.
#[test]
fn a_living_card_holds_messages_after_a_takeover() {
    for resumed in [false, true] {
        let mut r = Rig::new(&format!("living{resumed}"));
        let (mut id, conversation) = r.worked();
        if resumed {
            r.end(&id, "closed");
            id = r.start(&input_box(), Some(&conversation));
        }
        r.draw(&id, &dialog_after(0));
        let card = r.cards(&id).remove(0).id;
        assert!(r.say(&id, "before").is_err(), "resumed {resumed}");
        for core in 1..=2 {
            r.new_core(|| ());
            assert_eq!(r.cards(&id)[0].id, card, "resumed {resumed}, core {core}");
            let _ = r.say(&id, "held");
            r.ticks(1000);
            assert_eq!(r.cards(&id).len(), 1, "resumed {resumed}, core {core}");
            assert_eq!(r.typed(&id), "", "resumed {resumed}, core {core}");
            // The redraw may prove the question again under a new id; the next core must keep that one.
            if r.cards(&id)[0].id != card {
                break;
            }
        }
    }
}

/// The resumed process asks the very same thing by its hook: one new card, and the answer is for the new hook only.
#[test]
fn the_same_request_by_hook_is_a_new_card_of_the_new_process() {
    let mut r = Rig::new("hook");
    let (old, conversation) = r.worked();
    r.ask(&old, "old");
    let before = r.cards(&old).remove(0).id;
    r.end(&old, "closed");
    let new = r.start(&input_box(), Some(&conversation));
    r.no_card(&new, "resumed");
    r.ask(&new, "new");
    let cards = r.cards(&new);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].id != before && cards[0].actionable && !cards[0].reconciled);
    assert!(r.say(&new, "held").is_err(), "the new card blocks");
    let deny = |item: &str| {
        Request::Approval(ApprovalReq::Answer {
            item: item.into(),
            answer: queue::Answer::Deny,
            confirmed: true,
        })
    };
    let _ = r.c().handle(deny(&before));
    assert_eq!(r.c().queue.hook_response("new"), None, "the old card's id");
    r.c().handle(deny(&cards[0].id)).unwrap();
    assert!(r.c().queue.hook_response("new").is_some());
    assert_eq!(r.c().queue.hook_response("old"), None);
    assert_eq!(r.typed(&new), "");
}

/// The resumed process draws the very same question: a card that blocks, and its answer is typed there once.
#[test]
fn the_same_question_on_the_screen_is_a_card_of_the_new_process() {
    let mut r = Rig::new("screen");
    let (old, conversation) = r.worked();
    r.draw(&old, &dialog_after(0));
    let before = r.cards(&old).remove(0).id;
    r.end(&old, "closed");
    let new = r.start(&input_box(), Some(&conversation));
    r.no_card(&new, "resumed");
    r.draw(&new, &dialog_after(0));
    let cards = r.cards(&new);
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(cards[0].id != before && cards[0].actionable && !cards[0].reconciled);
    assert!(r.say(&new, "held").is_err(), "the new card blocks");
    r.c()
        .answer(&cards[0].id, queue::Answer::Deny, true)
        .unwrap();
    r.ticks(500);
    assert_eq!(r.typed(&new), "\x1b");
    assert_eq!(r.typed(&old), "");
}

/// An ACP agent that ended with a request open: the resumed one has no card, takes a message while it loads, and
/// its own request blocks.
#[test]
fn an_acp_resume_has_no_old_card_and_queues_while_it_loads() {
    let mut r = Rig::new("acp");
    let home = r.home.clone();
    let (old, log) = next_switch_tests::start_fake_acp(&home, &home, r.c(), &["load"]);
    let conversation = r.c().entries[&old].meta.agent_session_id.clone().unwrap();
    let edit = format!("edit:{}", home.join("edited").display());
    r.say(&old, &edit).unwrap();
    r.until("the old agent asks", |r| !r.cards(&old).is_empty());
    r.kill(&old);
    r.ended(&old);
    r.new_core(|| ());
    let start = StartSession {
        kind: AgentKind::Acp,
        label: "fake".into(),
        resume: Some(conversation),
        ..claude_start(&home, &["fake"])
    };
    let mut launch = r.c().launch(start).owner_start().prepare().unwrap();
    let new = r.c().start(&launch).unwrap().id;
    launch.committed = true;
    r.no_card(&new, "resumed");
    r.say(&new, "say:hello").unwrap();
    r.until("the message goes in", |r| {
        r.status(&new, "say:hello") == "delivered"
    });
    r.until("its turn ends", |r| !r.c().queue.attention(&new).working);
    let prompts = fs::read_to_string(&log).unwrap();
    let sent = |l: &&str| l.contains("session/prompt") && l.contains("say:hello");
    assert_eq!(prompts.lines().filter(sent).count(), 1, "once");
    r.say(&new, &edit).unwrap();
    r.until("the new agent asks", |r| !r.cards(&new).is_empty());
    r.ticks(300);
    assert_eq!(r.cards(&new).len(), 1);
    assert!(r.say(&new, "held").is_err(), "the new card blocks");
}

/// What is not a card of the process stays: the core's question to the owner, the turn counter and the old row's
/// messages. A message that was queued before the end is not typed into the new process by itself.
#[test]
fn a_resume_keeps_the_owners_cards_and_the_turn_counter() {
    let mut r = Rig::new("owner");
    let (old, conversation) = r.worked();
    r.turn(&old);
    let merge = queue::OwnerAsk::Merge {
        task: "t1".into(),
        title: "fig".into(),
        place: r.home.clone(),
        revision: "b688c42".into(),
        learned: vec![],
        reason: None,
    };
    r.c().queue.ask_owner(&old, merge).unwrap();
    let owner = |r: &mut Rig| -> Vec<String> {
        let mut items = r.c().queue.owner_items();
        items.retain(|i| matches!(i.owner, Some(queue::OwnerAsk::Merge { .. })));
        items.into_iter().map(|i| i.id).collect()
    };
    let asked = owner(&mut r);
    assert_eq!(asked.len(), 1);
    r.ask(&old, "old");
    (r.c())
        .begin_send("user", &old, "early".into(), vec![], true, "queued")
        .unwrap();
    r.kill(&old);
    r.ended(&old);
    assert_eq!(r.status(&old, "early"), "canceled");
    let new = r.start(&input_box(), Some(&conversation));
    assert_eq!(owner(&mut r), asked, "the owner's card stays");
    assert_eq!(r.c().queue.attention(&new).completion_seq, 2);
    r.no_card(&new, "resumed");
    r.say(&new, "go on").unwrap();
    r.delivered_once(&new, "go on", "resumed");
    r.new_core(|| ());
    assert_eq!(owner(&mut r), asked, "also with a new core");
    r.no_card(&new, "with a new core");
}

/// The steps of a first message sent by one route while the agent starts: after each screen, the row's state and what
/// was typed.
fn first_message(kind: AgentKind, route: &str, start: Start) -> Vec<String> {
    let mut r = Rig::of(&format!("f{kind:?}{route}{start:?}"), kind);
    let folder = r.home.to_str().unwrap().to_string();
    let codex_home = r.home.join("codex-home");
    fs::create_dir_all(&codex_home).unwrap();
    let trusted = format!("[projects.{folder:?}]\ntrust_level = \"trusted\"\n");
    fs::write(codex_home.join("config.toml"), trusted).unwrap();
    crate::agent_permission::CODEX_HOME_IN_TEST.set(Some(codex_home));
    let input = match kind {
        AgentKind::Codex => "\x1b[2J\x1b[H\u{203a} \r\n\r\n  gpt-5 medium \u{b7} ~/p\r\n".into(),
        _ => input_box(),
    };
    let id = if start == Start::Resumed {
        let old = r.start(&input, None);
        r.turn(&old);
        let conversation = store::new_id().unwrap();
        r.c().entries.get_mut(&old).unwrap().meta.agent_session_id = Some(conversation.clone());
        r.end(&old, "closed");
        r.start(LOADING, Some(&conversation))
    } else {
        r.start(LOADING, None)
    };
    let request = |text: &str, op: &str| {
        serde_json::from_value(serde_json::json!({
            "op": op, "id": id, "text": text, "composer": true, "seen": [],
        }))
        .unwrap()
    };
    let sent = match route {
        "box" => {
            let text = r
                .c()
                .handle(request("\x1b[200~go on\x1b[201~", "send_text"));
            let enter = Request::Chat(crate::api::ChatReq::SendKeys {
                id: id.clone(),
                keys: vec!["enter".into()],
                seen: vec![],
                composer: true,
            });
            (text.is_ok(), r.c().handle(enter).is_ok())
        }
        "steer" => {
            let steer = Request::Chat(crate::api::ChatReq::SteerNow {
                id: id.clone(),
                text: "go on".into(),
                seen: vec![],
            });
            (r.c().handle(steer).is_ok(), true)
        }
        _ => (r.say(&id, "go on").is_ok(), true),
    };
    let mut seen = vec![format!("{sent:?}")];
    for screen in [LOADING, &input] {
        r.draw(&id, screen);
        r.ticks(1500);
        let meta = &r.c().entries[&id].meta;
        let rows = meta.send_queue.iter().chain(&meta.send_log);
        let rows: Vec<_> = rows.map(|s| s.status.clone()).collect();
        seen.push(format!("{rows:?} {:?}", r.typed(&id)));
    }
    crate::agent_permission::CODEX_HOME_IN_TEST.set(None);
    seen
}

/// Codex, whose start has other marks than Claude's.
#[test]
fn a_codex_resume_holds_the_first_message_as_a_fresh_start() {
    let seen = each_case(&STARTS, |&start| {
        first_message(AgentKind::Codex, "send", start)
    });
    let (fresh, resumed) = (&seen[0], &seen[1]);
    assert!(fresh.last().unwrap().contains("go on"), "{fresh:?}");
    assert_eq!(resumed, fresh);
}

/// The window's message box and its Ctrl+Enter reach the agent by other ways than a prompt.
#[test]
fn the_message_box_and_ctrl_enter_hold_as_after_a_fresh_start() {
    let routes = ["box", "steer"];
    let cases = routes.map(|route| STARTS.map(|start| (route, start)));
    let seen = each_case(&cases.concat(), |&(route, start)| {
        first_message(AgentKind::Claude, route, start)
    });
    for (route, seen) in routes.iter().zip(seen.chunks(2)) {
        let (fresh, resumed) = (&seen[0], &seen[1]);
        assert!(
            fresh.last().unwrap().contains("go on"),
            "{route}: {fresh:?}"
        );
        assert_eq!(resumed, fresh, "{route}");
    }
}

/// An old prompt in the conversation that a resumed agent draws has the mark of the input box. The gate of a fresh
/// start takes such a row for the box too, so a resume does the same.
#[test]
fn a_drawn_old_prompt_counts_as_after_a_fresh_start() {
    let typed = each_case(&STARTS, |&start| {
        let mut r = Rig::new(&format!("history{start:?}"));
        let id = if start == Start::Resumed {
            let (old, conversation) = r.worked();
            r.end(&old, "closed");
            r.start(LOADING, Some(&conversation))
        } else {
            r.start(LOADING, None)
        };
        r.say(&id, "go on").unwrap();
        r.draw(
            &id,
            "\x1b[2J\x1b[H\u{276f} clean the build\r\n\r\n\u{23fa} Done.\r\n".as_bytes(),
        );
        r.ticks(1500);
        r.typed(&id)
    });
    assert_eq!(typed[1], typed[0]);
}

/// The terminal text of a resumed run begins with the old run's, its input box too. A new core that takes over
/// before the agent draws reads that box; it is not the box of this process. No turn ever finished here, so only the
/// screen can open the start.
#[test]
fn the_old_input_box_in_the_kept_text_is_not_the_new_one() {
    let mut r = Rig::new("oldbox");
    let old = r.start(&input_box(), None);
    let conversation = r.c().entries[&old].meta.agent_session_id.clone().unwrap();
    r.end(&old, "closed");
    let new = r.start(b"", Some(&conversation));
    r.new_core(|| ());
    r.say(&new, "go on").unwrap();
    r.ticks(1500);
    assert_eq!(r.typed(&new), "", "typed before the new process drew a box");
    r.draw(&new, &input_box());
    r.delivered_once(&new, "go on", "after the box");
}

/// The window's message box types straight into the terminal. An agent that has shown nothing yet may still throw away
/// what is typed (it sets its terminal up first), so the words wait in the queue until its box shows.
#[test]
fn the_message_box_types_nothing_before_the_resumed_agent_draws() {
    let cases = [
        (AgentKind::Codex, "no card"),
        (AgentKind::Codex, "card"),
        (AgentKind::Claude, "no card"),
    ];
    each_case(&cases, |&(kind, left)| {
        let mut r = Rig::of(&format!("quiet{kind:?}{}", left.len()), kind);
        let folder = r.home.to_str().unwrap().to_string();
        let codex_home = r.home.join("codex-home");
        fs::create_dir_all(&codex_home).unwrap();
        let trusted = format!("[projects.{folder:?}]\ntrust_level = \"trusted\"\n");
        fs::write(codex_home.join("config.toml"), trusted).unwrap();
        crate::agent_permission::CODEX_HOME_IN_TEST.set(Some(codex_home));
        let input = match kind {
            AgentKind::Codex => {
                b"\x1b[2J\x1b[H\xe2\x80\xba \r\n\r\n  gpt-5 medium \xc2\xb7 ~/p\r\n".to_vec()
            }
            _ => input_box(),
        };
        let old = r.start(&input, None);
        r.turn(&old);
        let conversation = store::new_id().unwrap();
        r.c().entries.get_mut(&old).unwrap().meta.agent_session_id = Some(conversation.clone());
        if left == "card" {
            r.ask(&old, "old");
        }
        r.end(&old, "closed");
        let id = r.start(b"", Some(&conversation));
        let text = serde_json::from_value(serde_json::json!({
            "op": "send_text", "id": id, "text": "\x1b[200~go on\x1b[201~", "composer": true, "seen": [],
        }));
        r.c().handle(text.unwrap()).unwrap();
        let enter = Request::Chat(crate::api::ChatReq::SendKeys {
            id: id.clone(),
            keys: vec!["enter".into()],
            seen: vec![],
            composer: true,
        });
        r.c().handle(enter).unwrap();
        r.ticks(1000);
        assert_eq!(
            r.typed(&id),
            "",
            "{kind:?}: typed before the agent showed anything"
        );
        r.draw(&id, &input);
        r.until("the message goes in", |r| r.typed(&id).contains("go on"));
        r.ticks(1000);
        assert_eq!(r.typed(&id).matches("go on").count(), 1, "{kind:?}");
        assert!(r.typed(&id).ends_with('\r'), "{kind:?}: {:?}", r.typed(&id));
        crate::agent_permission::CODEX_HOME_IN_TEST.set(None);
    });
}
