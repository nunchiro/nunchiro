//! One comparison for each hand-off to a session that runs: what may that session do now, and what may the giver do. The
//! text and every Enter wait for it.
use super::*;
use crate::sessions::delivery::PendingEnter;
use std::time::{Duration, Instant};

/// A footer whose name the core does not know.
const CUT: &str = "⏵⏵ bypass";

impl Tree {
    /// ACP agents that open in `mode` by themselves; nobody picked one for them. Without a mode they report none.
    fn runs_acp(&self, names: &[&str], mode: Option<&str>) -> Vec<String> {
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/acp/fake_agent.py"
        );
        let agent = |name: &&str| {
            let log = self.home.join(format!("{name}.log")).display().to_string();
            let mut args = vec![script.to_string(), log];
            args.extend(mode.map(|mode| format!("modes:{mode},request-review,turbo")));
            format!(
                "[[agent]]\nname = {name:?}\ncommand = \"/usr/bin/python3\"\nargs = {args:?}\nenv = []\n"
            )
        };
        let toml: String = names.iter().map(agent).collect();
        fs::write(self.home.join("agents.toml"), toml).unwrap();
        let start = |name: &&str| {
            let view = crate::approval::agent_status(&self.home, name).unwrap();
            crate::approval::grant_agent(&self.home, name, &view.hash).unwrap();
            let id = start_acp(&mut self.core(), &self.project, name);
            let ready = |c: &mut Sessions| {
                let acp = c.entries[&id].acp.as_ref().unwrap();
                acp.ready() && acp.reported_mode() == mode
            };
            wait_step(&mut self.core(), ready, "the agent is ready");
            id
        };
        names.iter().map(start).collect()
    }
    /// The work of `from` is in the box of `id`, and only its Enter is missing. Gives the row.
    fn pasted(&self, from: &str, id: &str) -> String {
        self.one_conversation(from, id);
        self.core().queue.acp_turn(id, true).unwrap();
        let send = self.hands(from, id).unwrap().1.id;
        let mut core = self.core();
        let entry = core.entries.get_mut(id).unwrap();
        let mut rows = entry.meta.send_queue.iter_mut();
        rows.find(|row| row.id == send).unwrap().status = "attempting".into();
        let (at, long_ago) = (
            entry.observer.output_offset,
            Instant::now() - Duration::from_secs(60),
        );
        entry.delivery.pending_enter = Some(PendingEnter {
            send: send.clone(),
            input: Default::default(),
            offset: at,
            written: long_ago,
            last: at,
            quiet: long_ago,
            held: false,
            over_suggestion: false,
        });
        core.queue.acp_turn(id, false).unwrap();
        send
    }
    /// The core wrote the row and its Enter within some looks.
    fn goes_in(&self, id: &str, send: &str, expect_delivery: bool) -> bool {
        // Check for early delivery well before the mode key settles after three seconds.
        let start = Instant::now();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(20));
            if !expect_delivery && start.elapsed() >= Duration::from_millis(750) {
                break;
            }
            let mut core = self.core();
            core.flush_delivery().unwrap();
            let log = &core.entries[id].meta.send_log;
            if log
                .iter()
                .any(|row| row.id == send && row.status == "delivered")
            {
                return true;
            }
        }
        false
    }
    /// The row is in the queue, and the window can say why.
    fn waits_for_the_mode(&self, id: &str, send: &str) -> bool {
        let core = self.core();
        let row = core.snapshot_session(&core.entries[id].meta);
        row.send_waits.get(send).is_some_and(|why| why == "mode")
    }
    /// The user picks another model for Codex while the work of `from` waits for it. Gives the new session and the row.
    fn changes_the_model(&self, from: &str, codex: &str) -> (String, String) {
        reports_its_talk(self, codex);
        self.core().queue.acp_turn(codex, true).unwrap();
        let send = self.hands(from, codex).unwrap().1.id;
        {
            let mut core = self.core();
            core.queue.acp_turn(codex, false).unwrap();
            let observer = &mut core.entries.get_mut(codex).unwrap().observer;
            let idle = "› \r\n\r\n  gpt-5 medium · /tmp\r\n";
            observer.screen.feed(idle.as_bytes());
            (observer.behind, observer.unlisted, observer.before_box) = (false, false, false);
        }
        let switch = SessionReq::SwitchModel {
            id: codex.into(),
            model: Some("gpt-6-luna".into()),
            effort: None,
            fast: None,
            ultracode: None,
        };
        let switched = crate::sessions::switch_model(&self.core, Request::Session(switch));
        (session_in(switched).unwrap().id, send)
    }
    fn in_auto(&self) -> (String, String) {
        let codex = self.runs_codex(Auto);
        self.exactly(&codex, Auto);
        (codex, self.runs_in_auto())
    }
}

#[test]
fn work_in_auto_goes_on_between_agents_that_open_in_auto() {
    let t = Tree::new();
    let acp = t.runs_acp(&["one", "two"], Some("auto"));
    let claude = t.runs_in_auto();
    let mut wrong = vec![];
    for (from, to) in [(&acp[0], &acp[1]), (&acp[1], &claude), (&claude, &acp[0])] {
        t.one_conversation(from, to);
        match t.hands(from, to) {
            Ok((session, _)) if session.id == *to => {}
            other => wrong.push((from, to, other.map(|(session, _)| session.id))),
        }
    }
    assert!(wrong.is_empty(), "{acp:?} {wrong:#?}");
}

/// Starts the session that gives the work.
type Giver = fn(&Tree) -> String;

/// Codex starts again for another model or on another account, in the mode that it had. The giver runs in the same one.
#[test]
fn work_goes_on_in_the_same_mode_after_a_change_of_codex() {
    let givers: [(PermissionChoice, Giver); 3] = [
        (Ask, Tree::runs_in_manual),
        (Auto, Tree::runs_in_auto),
        (FullAccess, Tree::runs_in_full_access),
    ];
    let mut wrong = vec![];
    for (mode, giver) in givers {
        let t = with_codex();
        let (codex, id) = (t.runs_codex(mode), giver(&t));
        t.one_conversation(&id, &codex);
        let (new, send) = t.changes_the_model(&id, &codex);
        {
            let core = t.core();
            let mut rows = core.entries[&new].meta.send_queue.iter();
            assert!(rows.any(|row| row.id == send), "the work went along");
            if crate::sessions::handoff::rose(&core, &new, &send) {
                wrong.push((mode, "model", "the work waits for the mode".to_string()));
            }
        }
        wrong.extend(t.hands(&id, &new).err().map(|why| (mode, "model", why)));

        drop(t); // it holds the lock of the test home, and the next one waits for it
        let t = with_codex();
        let kind = AgentKind::Codex;
        t.core().set_agent_permission(kind, mode, None).unwrap();
        let own = StartSession {
            kind,
            account: Some(String::new()),
            ..claude_start(&t.project, &[])
        };
        let codex = t.start(None, own, |_| ()).unwrap().id;
        let (new, id) = (t.moves(&codex).unwrap().id, giver(&t));
        t.one_conversation(&id, &new);
        wrong.extend(t.hands(&id, &new).err().map(|why| (mode, "account", why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// It counts as Manual when it gives work, and as Full access when it gets some.
#[test]
fn an_agent_that_reports_no_mode_is_not_known() {
    let t = Tree::new();
    let acp = t.runs_acp(&["one"], None).remove(0);
    let (auto, manual) = (t.runs_in_auto(), t.runs_in_manual());
    t.one_conversation(&auto, &acp);
    assert_eq!(t.went_in(&auto, &acp), None);
    t.one_conversation(&acp, &auto);
    assert_eq!(t.went_in(&acp, &auto), None);
    t.one_conversation(&acp, &manual);
    assert_eq!(t.hands(&acp, &manual).unwrap().0.id, manual);
}

/// The role holds what the session starts, and not what it does itself.
#[test]
fn a_role_in_a_task_does_not_make_a_session_smaller() {
    let t = with_codex();
    let codex = t.runs_codex(Auto);
    t.exactly(&codex, Auto);
    let id = t.runs_in_full_access();
    t.writes_for_a_task(&id);
    t.one_conversation(&codex, &id);
    assert_eq!(t.went_in(&codex, &id), None);
}

#[test]
fn the_enter_of_the_work_waits_for_the_mode() {
    for raised in [false, true] {
        let t = with_codex();
        let (codex, id) = t.in_auto();
        let send = t.pasted(&codex, &id);
        if raised {
            draws(&t.core, &id, BYPASS);
        }
        assert_eq!(t.goes_in(&id, &send, !raised), !raised);
        assert_eq!(t.waits_for_the_mode(&id, &send), raised);
    }
}

/// The box still holds the words after the first Enter, so the core presses again.
#[test]
fn another_enter_waits_for_the_mode_too() {
    for raised in [false, true] {
        let t = with_codex();
        let (codex, id) = t.in_auto();
        let send = t.pasted(&codex, &id);
        assert!(t.goes_in(&id, &send, true));
        let footer = if raised { BYPASS } else { FOOTERS[0].0 };
        let screen = String::from_utf8(footer_bytes(footer)).unwrap();
        let screen = screen.replacen("❯ ", "❯ go on", 1);
        draws_screen(&t.core, &id, screen.as_bytes());
        {
            let mut core = t.core();
            let entry = core.entries.get_mut(&id).unwrap();
            let check = entry.delivery.submitted.as_mut().expect("it is watched");
            check.text = "go on".into();
            check.at = Instant::now() - crate::sessions::deliver::SUBMIT_CHECK;
        }
        let pressed = (0..60).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            let mut core = t.core();
            core.flush_delivery().unwrap();
            let check = core.entries[&id].delivery.submitted.as_ref();
            check.is_some_and(|check| check.tries > 0)
        });
        assert_eq!(pressed, !raised);
    }
}

/// The box is free. The mode goes up directly after the hand-off, and no look of the core was between.
#[test]
fn the_work_waits_in_the_queue_until_the_mode_is_compared() {
    let t = with_codex();
    let (codex, id) = t.in_auto();
    t.one_conversation(&codex, &id);
    let (_, send) = t.hands(&codex, &id).unwrap();
    assert_eq!(send.status, "queued", "nothing is written yet");
    draws(&t.core, &id, BYPASS);
    assert!(!t.goes_in(&id, &send.id, false));
    assert!(t.waits_for_the_mode(&id, &send.id));
}

/// The footer had a name that the core does not know. A new core has not read the footer yet.
#[test]
fn a_new_core_does_not_know_a_mode_before_it_reads_the_footer() {
    for ran in [None, Some("manual")] {
        let t = with_codex();
        let codex = t.runs_codex(Ask);
        let id = t.runs_in_manual();
        draws(&t.core, &id, CUT);
        {
            let mut core = t.core();
            let entry = core.entries.get_mut(&id).unwrap();
            entry.meta.ran_mode = ran.map(String::from);
            entry.observer = crate::waiting::Observer {
                output_offset: entry.observer.output_offset,
                ..Default::default()
            };
        }
        t.one_conversation(&codex, &id);
        assert_eq!(t.went_in(&codex, &id), None, "{ran:?}");
        draws(&t.core, &id, FOOTERS[2].0);
        assert_eq!(t.hands(&codex, &id).unwrap().0.id, id);
    }
}

/// The setting is Manual, and the user gave Codex words of its own about its mode.
#[test]
fn codex_with_words_of_the_user_is_not_known() {
    let cases: [&[&str]; 3] = [
        &["-c", "sandbox_mode=\"danger-full-access\""],
        &["--profile", "loose"],
        &["-a", "never", "-s", "workspace-write"],
    ];
    let mut wrong = vec![];
    for words in cases {
        let t = with_codex();
        let kind = AgentKind::Codex;
        t.core().set_agent_permission(kind, Ask, None).unwrap();
        let start = StartSession {
            kind,
            ..claude_start(&t.project, words)
        };
        let codex = t.start(None, start, |_| ()).unwrap().id;
        let id = t.runs_in_manual();
        t.one_conversation(&id, &codex);
        wrong.extend(t.went_in(&id, &codex).map(|why| (words, why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The giver asks the user something while the new session is prepared, and no look of the core has read it.
#[test]
fn a_giver_that_asks_meanwhile_does_not_stop() {
    let t = with_codex();
    let kind = AgentKind::Codex;
    t.core().set_agent_permission(kind, Ask, None).unwrap();
    let id = t.runs_in_manual();
    t.writes_for_a_task(&id);
    let (core, from) = (t.core.clone(), id.clone());
    IN_PREPARE.set(Some(Box::new(move || {
        let ask = "\x1b[2J\x1b[HDo you want to proceed?\r\n❯ 1. Yes\r\n  2. No\r\nEsc to cancel · Tab to amend\r\n";
        let mut core = core.lock().unwrap();
        let observer = &mut core.entries.get_mut(&from).unwrap().observer;
        observer.screen.feed(ask.as_bytes());
        observer.recheck = true;
    })));
    let none = (None, None);
    let handed = session_in(handoff_send(&t.core, None, &id, kind, None, "go on", none));
    assert!(t.live(&id), "it stopped with an open question: {handed:?}");
    assert_eq!(handed.unwrap_err(), "answer the waiting decision first");
}

/// The user changes the mode in the terminal, and Claude has not drawn it yet. Neither the text nor its Enter goes in.
#[test]
fn a_mode_key_that_is_not_drawn_yet_holds_the_work() {
    let t = with_codex();
    let (codex, id) = t.in_auto();
    let send = t.pasted(&codex, &id);
    assert!(!crate::sessions::handoff::rose(&t.core(), &id, &send));
    let key = crate::api::ChatReq::SendText {
        id: id.clone(),
        text: "\x1b[Z".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    };
    t.core().handle(Request::Chat(key)).unwrap();
    let held = crate::sessions::handoff::rose(&t.core(), &id, &send);
    assert!(
        !t.goes_in(&id, &send, false),
        "the Enter came behind the key"
    );
    assert!(held, "the text would go in");
    assert!(t.waits_for_the_mode(&id, &send));
    let rose = || crate::sessions::handoff::rose(&t.core(), &id, &send);
    draws(&t.core, &id, FOOTERS[0].0);
    assert!(
        rose(),
        "Claude can draw the old mode before it reads the key"
    );
    let known = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        t.core().observe().unwrap();
        !rose()
    });
    assert!(
        known,
        "the footer names the mode, and the screen stands still"
    );
}

/// The agent reports its own lower mode, and the core answers its questions: that is Auto, on both sides of a hand-off.
#[test]
fn an_agent_whose_questions_the_core_answers_counts_as_auto() {
    let t = Tree::new();
    let kind = AgentKind::Acp;
    t.core()
        .set_agent_permission(kind, Auto, Some("one"))
        .unwrap();
    let acp = t.runs_acp(&["one"], Some("request-review")).remove(0);
    let auto = |c: &mut Sessions| c.entries[&acp].meta.start_mode == Some(Auto);
    wait_step(&mut t.core(), auto, "the core answers for it");
    let (claude, manual) = (t.runs_in_auto(), t.runs_in_manual());
    t.one_conversation(&manual, &acp);
    assert_eq!(t.went_in(&manual, &acp), None, "it may do more than Manual");
    let limit = |id: &str| {
        let core = t.core();
        core.entries[id].acp.as_ref().unwrap().strict_mode_ceiling()
    };
    assert_eq!(limit(&acp), None, "a refusal changes nothing in the target");
    t.one_conversation(&acp, &claude);
    let to = t.hands(&acp, &claude).map(|(session, _)| session.id);
    assert_eq!(to, Ok(claude));
}

/// A worker of a session in Auto runs in Manual, by words that the core completes. Typed words that ask for no more do not
/// make its mode unknown.
#[test]
fn only_words_that_can_raise_codex_make_its_mode_unknown() {
    let ask = crate::agent_permission::internal_codex_mode(&[]);
    let ask: Vec<&str> = ask.iter().map(String::as_str).collect();
    let cases: [&[&str]; 3] = [&["--sandbox", "read-only"], &["-s", "read-only"], &ask];
    let mut wrong = vec![];
    for words in cases {
        let t = with_codex();
        let lead = t.on_own_account("auto");
        let start = StartSession {
            kind: AgentKind::Codex,
            ..claude_start(&t.project, words)
        };
        let codex = t.start(Some(&lead), start, |_| ()).unwrap().id;
        if crate::sessions::handoff::may_more(&t.core().entries[&codex], Ask) {
            wrong.push(words);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The core itself starts Codex with a read-only sandbox, because the giver only reads.
#[test]
fn codex_that_goes_on_for_a_session_that_only_reads_is_in_manual() {
    let t = with_codex();
    let mut start = StartSession {
        account: Some(String::new()),
        ..claude_start(&t.project, &["--permission-mode", "manual"])
    };
    let read_only = crate::caps::read_only_args(AgentKind::Claude);
    start.args = [read_only, start.args].concat();
    let id = t.start(None, start, |_| ()).unwrap().id;
    draws(&t.core, &id, FOOTERS[2].0);
    t.has_a_record(&id);
    let codex = hands_to_codex_at(&t, &id, Ask).unwrap().id;
    let argv = t.argv(&codex);
    assert!(argv.iter().any(|word| word == "read-only"), "{argv:?}");
    let more = crate::sessions::handoff::may_more(&t.core().entries[&codex], Ask);
    assert!(!more, "{argv:?}");
}

/// The core ends, Codex runs on, and the next core takes it over with the bypass that the user typed.
#[test]
fn a_new_core_still_knows_the_bypass_of_codex() {
    let t = with_codex();
    let kind = AgentKind::Codex;
    t.core().set_agent_permission(kind, Ask, None).unwrap();
    let start = StartSession {
        kind,
        ..claude_start(&t.project, &["--yolo"])
    };
    let codex = t.start(None, start, |_| ()).unwrap().id;
    {
        let spare = t.home.join("spare");
        std::fs::create_dir_all(&spare).unwrap();
        let mut core = t.core();
        let mut old = std::mem::replace(&mut *core, Sessions::open(&spare).unwrap());
        old.leave().unwrap();
        drop(old);
        *core = Sessions::open(&t.home).unwrap();
    }
    assert!(t.live(&codex), "it runs on");
    let id = t.runs_in_manual();
    t.one_conversation(&id, &codex);
    assert_eq!(t.went_in(&id, &codex), None);
}

/// The core wrote its own mode beside the bypass of the user. The giver runs in just that mode, and is refused.
#[test]
fn a_bypass_beside_the_mode_of_the_core_counts_as_full_access() {
    let givers: [(PermissionChoice, Giver); 2] =
        [(Ask, Tree::runs_in_manual), (Auto, Tree::runs_in_auto)];
    let mut wrong = vec![];
    for (setting, giver) in givers {
        for word in ["--yolo", "--full-auto", "--dangerously-bypass"] {
            let t = with_codex();
            let kind = AgentKind::Codex;
            t.core().set_agent_permission(kind, setting, None).unwrap();
            let start = StartSession {
                kind,
                ..claude_start(&t.project, &[word])
            };
            let codex = t.start(None, start, |_| ()).unwrap().id;
            let id = giver(&t);
            t.one_conversation(&id, &codex);
            wrong.extend(t.went_in(&id, &codex).map(|why| (setting, word, why)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The words of the user stay with the session, and its row says Manual as before.
#[test]
fn codex_keeps_the_mode_of_its_row_after_a_change_of_the_model() {
    let t = with_codex();
    let kind = AgentKind::Codex;
    t.core().set_agent_permission(kind, Ask, None).unwrap();
    let words = ["-c", "sandbox_workspace_write.network_access=true"];
    let start = StartSession {
        kind,
        ..claude_start(&t.project, &words)
    };
    let codex = t.start(None, start, |_| ()).unwrap().id;
    let row = |id: &str| t.core().entries[id].meta.start_mode;
    assert_eq!(row(&codex), Some(Ask));
    let id = t.runs_in_full_access();
    t.one_conversation(&id, &codex);
    let (new, _) = t.changes_the_model(&id, &codex);
    assert_eq!(row(&new), Some(Ask));
}
