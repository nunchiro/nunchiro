//! A model switch that starts the agent again gives the same conversation a new session id: a named Lead stays the Lead.
use super::carry_over_tests::{setup_fake_agent, start_fake_session, switch_codex};
use super::*;
use crate::ledger::{Ledger, Task};
use crate::sessions::wake;
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Mutex, MutexGuard};

mod choice_tests;
mod start_again_tests;

struct Place {
    home: ScratchDir,
    proj: PathBuf,
    reg: Mutex<Sessions>,
    lead: String,
    worker: String,
    task: String,
    /// A task that nobody leads.
    free: String,
}
/// The role, the task's Lead and the worker's parent.
type State = [Option<String>; 3];
fn all(id: &str) -> State {
    [(); 3].map(|()| Some(id.to_string()))
}

impl Place {
    /// A Lead that the user named, its open task and its running worker.
    fn new(name: &str) -> Self {
        Self::of(name, AgentKind::Codex)
    }
    fn of(name: &str, kind: AgentKind) -> Self {
        let home = scratch(name);
        let proj = home.join("proj");
        fs::create_dir_all(&proj).unwrap();
        let proj = fs::canonicalize(&proj).unwrap();
        setup_fake_agent(&home, kind);
        let mut core = Sessions::open(&home).unwrap();
        let mut start = |label: &str, parent: Option<&str>| {
            let model = if kind == AgentKind::Codex {
                "gpt-5"
            } else {
                "opus"
            };
            start_fake_session(&mut core, &proj, kind, label, Some(model), parent)
        };
        let lead = start("lead", None);
        let worker = start("worker", Some(&lead));
        core.queue.acp_turn(&lead, true).unwrap();
        core.queue.acp_turn(&lead, false).unwrap();
        let ledger = Ledger::open(&home);
        ledger.name_lead(&proj, None, &lead).unwrap();
        let made = |lead, title| ledger.make(&proj, lead, title, &[], false, 1).unwrap().0.id;
        let task = made(Some(lead.as_str()), "the 100 ms check");
        let free = made(None, "a task of nobody");
        Place {
            reg: Mutex::new(core),
            home,
            proj,
            lead,
            worker,
            task,
            free,
        }
    }
    fn core(&self) -> MutexGuard<'_, Sessions> {
        self.reg.lock().unwrap()
    }
    fn ledger(&self) -> Ledger {
        Ledger::open(&self.home)
    }
    /// A session of the place that works for nobody.
    fn other(&self, label: &str) -> String {
        let (kind, model) = (AgentKind::Codex, Some("gpt-5"));
        start_fake_session(&mut self.core(), &self.proj, kind, label, model, None)
    }
    fn try_switch(&self, id: &str) -> Result<String, String> {
        match switch_codex(&self.reg, id, "gpt-6-luna")? {
            Reply::Started { session, .. } => Ok(session.id),
            other => panic!("not started: {other:?}"),
        }
    }
    fn switch(&self, id: &str) -> String {
        self.try_switch(id).unwrap()
    }
    /// The Lead, a Claude session, restarts in fast mode.
    fn fast(&self) -> String {
        let fast = Request::Session(SessionReq::SwitchModel {
            id: self.lead.clone(),
            model: None,
            effort: None,
            fast: Some(true),
            ultracode: None,
        });
        match self.core().handle(fast).unwrap() {
            Reply::Started { session, .. } => session.id,
            other => panic!("not started: {other:?}"),
        }
    }
    fn lead_of(&self, task: &str) -> Option<String> {
        let all: Vec<Task> = self.ledger().list().unwrap();
        all.into_iter().find(|t| t.id == task).unwrap().lead
    }
    fn state(&self) -> State {
        let parent = self.core().entries[&self.worker].meta.parent.clone();
        let role = self.ledger().coordinator(&self.proj);
        [role, self.lead_of(&self.task), parent]
    }
    fn runs(&self, id: &str) -> bool {
        self.core().entries[id].meta.state == SessionState::Running
    }
    /// No takeover is open, and the task of nobody still is one.
    fn settled(&self) {
        let open = self.ledger().unfollowed().unwrap();
        assert!(open.is_empty(), "{open:?}");
        assert_eq!(self.lead_of(&self.free), None);
    }
    /// The moment in a switch in which the role is written and the new session does not exist.
    fn half(&self) -> &'static str {
        wake::lead_restarts(&mut self.core(), &self.lead, "never-made").unwrap();
        assert_eq!(
            self.ledger().coordinator(&self.proj).as_deref(),
            Some("never-made")
        );
        "never-made"
    }
    /// The start of every agent fails after the old one stopped.
    fn no_start(&self) {
        let artifacts = self.home.join("artifacts");
        let _ = fs::remove_dir_all(&artifacts);
        fs::write(artifacts, "no folder").unwrap();
    }
    fn locked<T>(&self, mode: u32, body: impl FnOnce() -> T) -> T {
        let set = |mode| fs::set_permissions(&self.home, fs::Permissions::from_mode(mode)).unwrap();
        set(mode);
        let out = body();
        set(0o700);
        out
    }
    /// The user picks `id` (empty: nobody) as the Lead.
    fn choose(&self, place: &Path, id: &str) {
        let ask = json!({"op": "task", "operation": "coordinator", "text": id, "project": place});
        let ask: Request = serde_json::from_value(ask).unwrap();
        crate::ledger::dispatch(&self.reg, None, ask).unwrap();
    }
    /// What a core sees that starts on the present files after `edit`, before its first tick.
    fn after_a_stop(&self, edit: impl FnOnce(&mut Value, &mut Value)) -> State {
        let read = |name: &str| -> Value {
            serde_json::from_slice(&fs::read(self.home.join(name)).unwrap()).unwrap()
        };
        let (mut ledger, mut sessions) = (read("ledger.json"), read("sessions.json"));
        edit(&mut ledger, &mut sessions);
        let home = scratch("lead-switch-next");
        for (name, value) in [("ledger.json", &ledger), ("sessions.json", &sessions)] {
            fs::write(home.join(name), serde_json::to_vec(value).unwrap()).unwrap();
        }
        let core = Sessions::open(&home).unwrap();
        let next = Ledger::open(&home);
        let task = next.list().unwrap();
        let role = next.coordinator(&self.proj);
        assert!(
            role.as_ref()
                .is_some_and(|id| core.entries.contains_key(id)),
            "the Lead has a row"
        );
        let task = task.into_iter().find(|t| t.id == self.task).unwrap();
        let parent = core.grants.parents.get(&self.worker).cloned();
        [role, task.lead, parent]
    }
    fn close(&self, id: &str) {
        let close = SessionReq::Close { id: id.into() };
        self.core().handle(Request::Session(close)).unwrap();
    }
    /// A bot that leads the place when the user names no session.
    fn bot(&self) -> String {
        if !self.home.join("bin/claude").exists() {
            setup_fake_agent(&self.home, AgentKind::Claude);
        }
        let bot = crate::team::Teammate {
            id: String::new(),
            name: "Lead bot".into(),
            job: "Leads.".into(),
            kind: AgentKind::Claude,
            model: None,
            effort: None,
            project: Some(self.proj.clone()),
            lead: true,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        };
        let all = crate::team::Team::open(&self.home).save(None, bot).unwrap();
        all[0].id.clone()
    }
    fn end(self) {
        let _ = self.core().handle(Request::Stop);
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn a_lead_that_changes_its_model_stays_the_lead() {
    let p = Place::new("lead-switch");
    let row = p.core().begin_send(
        &p.worker,
        &p.lead,
        "the last words of the worker".into(),
        vec![],
        true,
        "queued",
    );
    let row = row.unwrap().id;
    let new = p.switch(&p.lead);
    assert_ne!(new, p.lead);
    let waits = p.core().entries[&new].meta.send_queue.clone();
    assert_eq!(waits.iter().map(|s| &s.id).collect::<Vec<_>>(), [&row]);
    assert_eq!(p.state(), all(&new));
    p.settled();
    p.end();
}

#[test]
fn a_lead_that_restarts_for_fast_mode_stays_the_lead() {
    let p = Place::of("lead-fast", AgentKind::Claude);
    let new = p.fast();
    assert_ne!(new, p.lead);
    assert_eq!(p.state(), all(&new));
    p.settled();
    p.end();
}

/// Neither a worker nor a free session of the place gets the role by its own switch, also not one that names the
/// conversation of the Lead.
#[test]
fn a_switch_of_another_session_moves_no_role() {
    let p = Place::new("other-switch");
    p.switch(&p.other("free"));
    let same = p.other("same conversation");
    {
        let mut core = p.core();
        let conversation = core.entries[&p.lead].meta.agent_session_id.clone();
        let row = &mut core.entries.get_mut(&same).unwrap().meta;
        row.agent_session_id = conversation;
    }
    let _ = p.try_switch(&same);
    p.switch(&p.worker);
    let role = [p.ledger().coordinator(&p.proj), p.lead_of(&p.task)];
    assert_eq!(role, [(); 2].map(|()| Some(p.lead.clone())));
    p.settled();
    p.end();
}

/// A bot's seat that the user named: the role follows the session, the bot's own tasks stay the bot's.
#[test]
fn a_named_seat_of_a_bot_stays_the_lead() {
    let p = Place::of("bot-switch", AgentKind::Claude);
    let bot = Some("a-bot".to_string());
    p.core().entries.get_mut(&p.lead).unwrap().meta.teammate = bot;
    let made = p
        .ledger()
        .make(&p.proj, Some("a-bot"), "the bot's task", &[], false, 1);
    let of_the_bot = made.unwrap().0.id;
    let new = p.fast();
    assert_eq!(p.state(), all(&new));
    assert_eq!(p.lead_of(&of_the_bot).as_deref(), Some("a-bot"));
    p.end();
}

#[test]
fn a_failed_start_gives_the_role_back() {
    let p = Place::new("lead-no-start");
    p.no_start();
    let err = p.try_switch(&p.lead).unwrap_err();
    assert!(err.contains("stopped and did not restart"), "{err}");
    assert!(!p.runs(&p.lead));
    assert_eq!(p.state(), all(&p.lead));
    p.settled();
    p.end();
}

/// The switch ends early after the role is written: the old agent has stopped, and its row cannot be saved.
#[test]
fn an_early_end_of_the_switch_gives_the_role_back() {
    let p = Place::new("lead-early-end");
    crate::room::faults::fail_save(0);
    let err = p.try_switch(&p.lead).unwrap_err();
    assert!(err.contains("no space left"), "{err}");
    assert!(!p.runs(&p.lead));
    assert_eq!(p.state(), all(&p.lead));
    p.settled();
    p.end();
}

#[test]
fn a_refused_switch_writes_no_role() {
    let p = Place::new("lead-refused");
    let sends = p
        .core()
        .begin_send("user", &p.lead, "now".into(), vec![], true, "attempting");
    sends.unwrap();
    let before = fs::read(p.home.join("ledger.json")).unwrap();
    p.try_switch(&p.lead).unwrap_err();
    assert_eq!(fs::read(p.home.join("ledger.json")).unwrap(), before);
    assert!(p.runs(&p.lead));
    p.end();
}

/// The role cannot be written, or nobody knows whether it was: the agent runs on as the Lead.
#[test]
fn a_role_that_cannot_be_written_stops_the_switch() {
    for mode in [0o500, 0o300] {
        let p = Place::new(&format!("lead-unwritten-{mode}"));
        let done = p.locked(mode, || {
            wake::lead_restarts(&mut p.core(), &p.lead, "never-made")
        });
        done.unwrap_err();
        p.core().wake_parents();
        assert_eq!(p.state(), all(&p.lead), "folder mode {mode:o}");
        assert!(p.runs(&p.lead));
        p.settled();
        p.end();
    }
}

/// The role cannot be given back at once: a later tick does it.
#[test]
fn a_role_that_cannot_be_given_back_goes_back_later() {
    let p = Place::new("lead-back-later");
    let new = p.half();
    p.locked(0o500, || p.core().wake_parents());
    assert_eq!(p.ledger().coordinator(&p.proj).as_deref(), Some(new));
    p.core().wake_parents();
    assert_eq!(p.state(), all(&p.lead));
    p.settled();
    p.end();
}

/// The way back changes no session, so it does not wait for a save of them.
#[test]
fn a_role_goes_back_when_the_sessions_cannot_be_saved() {
    let p = Place::new("lead-back-no-save");
    p.half();
    crate::room::faults::fail_save(0);
    wake::follow(&mut p.core());
    assert_eq!(p.state(), all(&p.lead));
    p.settled();
    p.end();
}

/// The user closes the old Lead before the role is back: the place has no Lead, as after each close of a Lead, and its
/// tasks go to the bot that leads there, if there is one. The end of the Undo time changes nothing.
#[test]
fn a_role_does_not_go_back_to_a_closed_lead() {
    // The agent had stopped (its close can be undone); the Undo time is over; a bot leads.
    let cases = [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, false, true),
    ];
    for (stopped, late, with_bot) in cases {
        let case = format!("stopped {stopped}, late {late}, bot {with_bot}");
        let p = Place::new(&format!("lead-back-closed-{stopped}-{late}-{with_bot}"));
        let bot = with_bot.then(|| {
            let bot = p.bot(); // it takes the role from the named session
            p.ledger().name_lead(&p.proj, None, &p.lead).unwrap();
            bot
        });
        if stopped {
            p.no_start();
            p.try_switch(&p.lead).unwrap_err();
            assert!(!p.runs(&p.lead), "{case}");
        }
        p.half();
        p.close(&p.lead);
        if late {
            p.core().finish_close(u64::MAX);
        }
        p.core().wake_parents();
        p.core().finish_close(u64::MAX);
        p.core().wake_parents();
        let place = p.ledger().place(&p.proj);
        assert_eq!(place.coordinator, None, "{case}");
        assert!(place.coordinator_gone.is_some(), "{case}");
        assert!(p.ledger().unfollowed().unwrap().is_empty(), "{case}");
        let lead = bot.clone().or(Some(p.lead.clone()));
        assert_eq!(p.lead_of(&p.task), lead, "{case}");
        assert_eq!(p.lead_of(&p.free), bot, "{case}");
        p.end();
    }
}

/// The new Lead of an unfinished takeover is closed, and its row is gone before the next try: it did lead, so nothing
/// goes back to the Lead before it.
#[test]
fn a_closed_new_lead_gives_nothing_back() {
    let p = Place::new("lead-takeover-closed");
    let next = p.other("next");
    let from = Some((p.lead.as_str(), vec![p.worker.clone()]));
    p.ledger().name_lead(&p.proj, from, &next).unwrap();
    p.core().grants.followed = false;
    p.close(&next);
    p.core().entries.remove(&next);
    p.core().wake_parents();
    assert_eq!(p.state(), [None, Some(next), Some(p.lead.clone())]);
    assert!(p.ledger().unfollowed().unwrap().is_empty());
    p.end();
}

/// A request read the id of the session that was never made, and writes its task after the role is back. Many failed
/// switches keep only the last 16 ids, each one once.
#[test]
fn a_late_task_follows_the_role_back() {
    let p = Place::new("lead-back-late-task");
    let late = |lead: &str, title| {
        let made = p.ledger().make(&p.proj, Some(lead), title, &[], false, 1);
        p.lead_of(&made.unwrap().0.id)
    };
    let new = p.half();
    p.core().wake_parents();
    assert_eq!(late(new, "a late task"), Some(p.lead.clone()));
    for n in 0..20 {
        wake::lead_restarts(&mut p.core(), &p.lead, &format!("never-{n}")).unwrap();
        p.core().wake_parents();
    }
    let handed = p.ledger().place(&p.proj).handed.unwrap();
    let once: std::collections::BTreeSet<_> = handed.from.iter().collect();
    assert_eq!((handed.from.len(), once.len()), (16, 16), "{handed:?}");
    assert_eq!(p.state(), all(&p.lead));
    let next = p.switch(&p.lead);
    assert_eq!(late("never-19", "a later task"), Some(next));
    p.settled();
    p.end();
}

/// The user chooses during a switch that then fails: the choice stays, and nothing waits for the session that was never
/// made.
#[test]
fn a_choice_during_a_failed_switch_stays() {
    let p = Place::new("lead-choice");
    let other = p.other("other");
    p.half();
    p.choose(&p.proj, &other);
    p.core().wake_parents();
    let (chosen, lead) = (Some(other.clone()), Some(p.lead.clone()));
    assert_eq!(p.state(), [chosen.clone(), chosen, lead]);
    let open = p.ledger().unfollowed().unwrap();
    assert!(open.is_empty(), "{open:?}");
    p.end();
}

/// As above, and the user wants no Lead: the tasks are again those of the session that has them without a switch, and
/// the next Lead gets them.
#[test]
fn no_lead_chosen_during_a_failed_switch_stays() {
    let p = Place::new("lead-choice-none");
    p.half();
    p.choose(&p.proj, "");
    p.core().wake_parents();
    let lead = Some(p.lead.clone());
    assert_eq!(p.state(), [None, lead.clone(), lead]);
    p.settled();
    p.choose(&p.proj, &p.lead);
    assert_eq!(p.state(), all(&p.lead));
    p.end();
}

/// The takeover before this switch is not saved: the switch is refused and stops nothing. With the next good save it
/// goes on, and the workers of that takeover come along.
#[test]
fn a_switch_waits_for_the_takeover_before_it() {
    let p = Place::new("lead-open-takeover");
    let (before, late) = (p.other("before"), p.other("late"));
    p.core().set_core_parent(&late, &before);
    let ledger = p.ledger();
    ledger.name_lead(&p.proj, None, &before).unwrap();
    let from = Some((before.as_str(), vec![late.clone()]));
    ledger.name_lead(&p.proj, from, &p.lead).unwrap();
    crate::room::faults::fail_save(1); // after the save that joins the two Leads
    let err = p.try_switch(&p.lead).unwrap_err();
    assert!(err.contains("not saved yet"), "{err}");
    assert!(p.runs(&p.lead));
    assert_eq!(p.ledger().coordinator(&p.proj), Some(p.lead.clone()));
    let new = p.switch(&p.lead);
    let parent = p.core().entries[&late].meta.parent.clone();
    assert_eq!(parent.as_ref(), Some(&new));
    let role = p.ledger().coordinator(&p.proj);
    assert_eq!(role.as_ref(), Some(&new));
    p.end();
}

/// The folder of a project moves and leaves a link: the user can name the same session for the new path too. Both places
/// go with it, and both come back.
#[test]
fn a_lead_of_two_places_keeps_both() {
    let p = Place::new("lead-two-places");
    let moved = p.proj.with_file_name("moved");
    fs::rename(&p.proj, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &p.proj).unwrap();
    p.choose(&moved, &p.lead);
    let roles = || [&p.proj, &moved].map(|place| p.ledger().coordinator(place));
    let both = |id: &str| [(); 2].map(|()| Some(id.to_string()));
    assert_eq!(roles(), both(&p.lead), "one session, two places");
    let new = p.half();
    assert_eq!(roles(), both(new));
    p.core().wake_parents();
    assert_eq!(roles(), both(&p.lead));
    p.settled();
    p.end();
}

/// The core stops at each point of a switch: the next one has exactly one Lead, which has the task and the worker.
#[test]
fn a_stop_of_the_core_during_a_switch_leaves_one_lead() {
    let p = Place::new("lead-stop");
    let as_it_is = |_: &mut Value, _: &mut Value| {};
    assert_eq!(p.after_a_stop(as_it_is), all(&p.lead), "before the role");
    p.half();
    assert_eq!(p.after_a_stop(as_it_is), all(&p.lead), "before the new row");
    p.core().wake_parents();
    let new = p.switch(&p.lead);
    let place = p.proj.to_str().unwrap();
    let half = p.after_a_stop(|ledger, sessions| {
        ledger["places"][place]["handed"] = json!({"from": [p.lead], "to": new,
            "over": [p.lead, new], "workers": [p.worker]});
        let mut rows = sessions["sessions"].as_array_mut().unwrap().iter_mut();
        rows.find(|r| r["id"] == *p.worker).unwrap()["parent"] = json!(p.lead);
    });
    assert_eq!(half, all(&new), "before the workers");
    assert_eq!(p.after_a_stop(as_it_is), all(&new), "after the switch");
    p.end();
}
