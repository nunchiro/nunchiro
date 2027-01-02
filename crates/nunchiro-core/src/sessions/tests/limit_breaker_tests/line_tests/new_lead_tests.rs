//! The limit of the workers around New Lead: they stand under the session that took over.
use super::*;
use crate::api::CanonicalMode as M;
use crate::team::turnover::{How, run};
use crate::team::{Fresh, Op};

impl Tree {
    /// The user presses New Lead and starts it past the check of the note, which nobody wrote.
    fn new_lead(&self, old: &str) -> String {
        self.coordinates(old);
        let now = std::time::Duration::ZERO;
        let checked = run(&self.core, &self.project, How::Now, now);
        assert!(checked.unwrap().is_none());
        let new = run(&self.core, &self.project, How::Anyway, now).unwrap();
        new.expect("a new Lead").session.id
    }
    fn auto_lead(&self) -> String {
        let id = self.lead("auto");
        self.shows(&id, Some("auto"));
        id
    }
    /// The user chooses `id` as the Lead in the window.
    fn chooses(&self, id: &str) {
        let request = crate::api::Request::Task {
            operation: "coordinator".into(),
            id: None,
            text: id.into(),
            accept: vec![],
            project: Some(self.project.clone()),
            path: None,
            session: None,
            cites: None,
            all: false,
            level: None,
            who: None,
            due: None,
            effort: None,
            package: None,
            why: None,
            explain: None,
            account: None,
            after: vec![],
            item: None,
        };
        crate::ledger::dispatch(&self.core, None, request).unwrap();
    }
    /// The bot that leads the project.
    fn chief(&self, kind: &str, agent: Option<&str>) -> String {
        let chief = serde_json::json!({
            "id": "", "name": "Chief", "job": "Leads.", "kind": kind, "agent": agent,
            "project": self.project, "lead": true,
        });
        let chief = serde_json::from_value(chief).unwrap();
        let all = Team::open(&self.home).save(None, chief).unwrap();
        all.into_iter().find(|m| m.name == "Chief").unwrap().id
    }
    /// The user presses Open for `bot`, or its new conversation, with the mode picked in the window.
    fn presses_open(&self, bot: &str, fresh: bool, picked: Option<M>) -> Result<String, String> {
        let open = Op::TeamOpen {
            id: bot.into(),
            fresh: fresh.then_some(Fresh::Close),
            undo: None,
            seat: None,
            anyway: true,
            permission_mode: picked,
        };
        crate::team::window(&self.core, &self.home, open)?;
        Ok(self.core().seat_of(bot).expect("a seat"))
    }
    fn set_to(&self, kind: AgentKind, choice: PermissionChoice) {
        self.core()
            .set_agent_permission(kind, choice, None)
            .unwrap();
    }
    fn parent(&self, id: &str) -> Option<String> {
        self.core().entries[id].meta.parent.clone()
    }
}

/// The user chooses another Lead directly after New Lead: the worker stays under the one that took over, also for what
/// it starts itself.
#[test]
fn a_worker_stays_under_the_lead_that_took_over_when_another_is_chosen() {
    let t = Tree::new();
    let [old, other] = [(); 2].map(|()| t.auto_lead());
    let worker = t.worker(&old, "auto");
    t.shows(&worker, Some("auto"));
    let new = t.new_lead(&old);
    t.chooses(&other);
    t.core().wake_parents();
    assert_eq!(t.parent(&worker), Some(new.clone()));
    t.shows(&new, Some("manual"));
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
}

/// The user closes the old Lead and the new one directly after New Lead, and the project's bot leads: the worker stays
/// under the one that took over.
#[test]
fn a_worker_stays_under_the_lead_that_took_over_when_a_bot_leads() {
    let t = Tree::new();
    t.claude_runs_in_auto();
    let bot = t.chief("claude", None);
    let seat = t.fresh(&bot, None);
    t.shows(&seat, Some("auto"));
    let old = t.auto_lead();
    let worker = t.worker(&old, "auto");
    let new = t.new_lead(&old);
    t.shows(&new, Some("manual"));
    for id in [&old, &new] {
        t.core().close(id, true, true).unwrap();
    }
    t.core().wake_parents();
    assert_eq!(t.core().coordinator_key(&t.project), Some(bot));
    assert_eq!(t.parent(&worker), Some(new));
    t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
}

/// The core stops directly after the write of the role: the next one finishes the takeover, and the lower of the two
/// Leads limits a worker as without the stop, also a worker that had ended before.
#[test]
fn a_start_after_a_stop_gives_the_same_limit() {
    for (runs, old_goes_down) in [(true, true), (true, false), (false, true), (false, false)] {
        let t = Tree::new();
        let [old, new] = [(); 2].map(|()| t.auto_lead());
        let worker = t.worker(&old, "auto");
        if !runs {
            t.end(&worker);
        }
        t.coordinates(&old);
        t.reopen(|home| {
            let workers = if runs { vec![worker.clone()] } else { vec![] };
            let ledger = crate::ledger::Ledger::open(home);
            let from = Some((old.as_str(), workers));
            ledger.name_lead(&t.project, from, &new).unwrap();
        });
        t.core().wake_parents();
        t.shows(if old_goes_down { &old } else { &new }, Some("manual"));
        t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
    }
}

/// The user named the seat of a bot as the Lead. Its workers, also ended ones, are under the bot's next seat and under
/// the lead above the bot.
#[test]
fn a_worker_is_under_the_next_seat_of_a_named_bot() {
    for (runs, led) in [(false, false), (true, false), (false, true), (true, true)] {
        let t = Tree::new();
        t.claude_runs_in_auto();
        let mate = t.mate("Helper");
        let top = t.auto_lead();
        let old = if led {
            t.opens(&top, &mate).id
        } else {
            t.fresh(&mate, None)
        };
        t.shows(&old, Some("auto"));
        let worker = t.worker(&old, "auto");
        if !runs {
            t.end(&worker);
        }
        let new = t.new_lead(&old);
        assert_eq!(t.core().seat_of(&mate), Some(new.clone()));
        t.exactly(&new, if led { Auto } else { FullAccess });
        t.shows(if led { &top } else { &new }, Some("manual"));
        t.at_most(&t.resume(&worker, &AUTO).unwrap().id, Ask);
    }
}

/// The user starts a Lead: Full access, whatever the setting and the Lead before it have. Only "Allow Full access" off
/// lowers it.
#[test]
fn a_lead_that_the_user_starts_is_in_full_access() {
    for (allow, most) in [(true, FullAccess), (false, Auto)] {
        let t = Tree::new();
        t.set_to(AgentKind::Claude, Ask);
        set_allow_full(&mut t.core(), allow);
        t.exactly(&t.new_lead(&t.lead("manual")), most);
        drop(t); // the next tree waits for its environment
        let t = Tree::new();
        t.set_to(AgentKind::Claude, Ask);
        set_allow_full(&mut t.core(), allow);
        let bot = t.chief("claude", None);
        let first = t.presses_open(&bot, false, None).unwrap();
        t.exactly(&first, most);
        t.shows(&first, Some("manual"));
        let next = t.presses_open(&bot, true, None).unwrap();
        assert_ne!(next, first);
        t.exactly(&next, most);
    }
}

/// The user switches "Allow Full access" off while the start of a Lead is prepared.
#[test]
fn a_lead_does_not_start_in_full_access_that_was_switched_off() {
    for (kind, args) in [
        (AgentKind::Claude, vec![]),
        (AgentKind::Acp, vec!["antigravity"]),
    ] {
        let t = Tree::new();
        approve_fake_acp(&t.home, "antigravity", &t.home.join("acp.log"), &[]);
        set_allow_full(&mut t.core(), true);
        let start = StartSession {
            kind,
            ..claude_start(&t.project, &args)
        };
        let launch = {
            let core = t.core();
            let launch = core.launch(start).owner_start();
            launch.starts_lead(&core, None, Default::default())
        };
        let launch = launch.prepare().unwrap();
        set_allow_full(&mut t.core(), false);
        let refused = t.core().start(&launch).map(|new| new.ran_mode);
        assert_eq!(refused, Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into()));
    }
}

/// The same for a start that names no mode, where Claude's own settings say Full access: it starts lower.
#[test]
fn an_own_full_access_that_was_switched_off_is_lowered() {
    let t = Tree::new();
    let own = r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#;
    fs::write(t.home.join("user/.claude/settings.json"), own).unwrap();
    set_allow_full(&mut t.core(), true);
    t.set_to(AgentKind::Claude, PermissionChoice::Own);
    let start = claude_start(&t.project, &[]);
    let launch = t.core().launch(start).owner_start().prepare().unwrap();
    set_allow_full(&mut t.core(), false);
    let id = t.core().start(&launch).unwrap().id;
    t.at_most(&id, Auto);
}

/// The user opens an ended Lead again, as a bot or in its tab. The setting does not lower it, and a mode that was lowered
/// in the chat stays.
#[test]
fn a_lead_opened_again_is_not_lowered_to_the_setting() {
    for bot in [true, false] {
        for (shown, most) in [(None, FullAccess), (Some("auto"), Auto)] {
            let t = Tree::new();
            set_allow_full(&mut t.core(), true);
            t.set_to(AgentKind::Claude, Ask);
            let chief = bot.then(|| t.chief("claude", None));
            let id = match &chief {
                Some(chief) => t.presses_open(chief, false, None).unwrap(),
                None => t.new_lead(&t.lead("manual")),
            };
            t.exactly(&id, FullAccess);
            if shown.is_some() {
                t.shows(&id, shown);
            }
            for works in [true, false] {
                t.core().queue.acp_turn(&id, works).unwrap();
            }
            t.has_a_record(&id);
            t.reopen(|_| ());
            let next = match &chief {
                Some(chief) => t.presses_open(chief, false, None).unwrap(),
                None => {
                    let talk = t.core().entries[&id].meta.agent_session_id.clone();
                    let next = t.again_in_the_window(&id, talk.as_deref(), true);
                    next.unwrap().id
                }
            };
            assert_ne!(next, id);
            assert!(t.argv(&next).iter().any(|word| word == "--resume"));
            t.exactly(&next, most);
        }
    }
}

/// A mode that the user picked for this start counts, and only for a Lead.
#[test]
fn a_lead_starts_in_the_mode_picked_for_it() {
    let t = Tree::new();
    let bot = t.chief("claude", None);
    for (picked, most) in [
        (M::Manual, Ask),
        (M::Auto, Auto),
        (M::AcceptEdits, AcceptEdits),
    ] {
        let seat = t.presses_open(&bot, true, Some(picked)).unwrap();
        t.exactly(&seat, most);
    }
    let helper = t.mate("Helper");
    let refused = t.presses_open(&helper, false, Some(M::Auto)).unwrap_err();
    assert!(refused.contains("only the Lead"), "{refused}");
    assert_eq!(t.core().seat_of(&helper), None);
}

/// Only the press starts a Lead in Full access: a message, a page or a card opens its seat in the setting, and a bot that
/// leads nothing is in the setting also with the press.
#[test]
fn a_seat_without_the_press_of_a_lead_is_in_the_setting() {
    let t = Tree::new();
    t.set_to(AgentKind::Claude, Ask);
    let bot = t.chief("claude", None);
    let opened = open_seat(&t.core, &bot, None, None, Opener::Window).unwrap();
    t.exactly(&opened.session.id, Ask);
    let helper = t.mate("Helper");
    t.exactly(&t.presses_open(&helper, false, None).unwrap(), Ask);
}

/// What holds the old Lead back beside its mode holds the new one too.
#[test]
fn a_new_lead_keeps_the_other_limits_of_the_lead_before() {
    type Row = fn(&mut Session);
    let limits: [Row; 3] = [
        |row| row.machine_access = Some(crate::machines::MachineAccess::AutoAcceptEdits),
        |row| row.no_mcp = true,
        |row| row.read_only = true,
    ];
    for (at, limit) in limits.into_iter().enumerate() {
        let t = Tree::new();
        let old = t.lead("manual");
        limit(&mut t.core().entries.get_mut(&old).unwrap().meta);
        let new = t.new_lead(&old);
        let row = t.core().entries[&new].meta.clone();
        match at {
            0 => t.exactly(&new, AcceptEdits),
            1 => assert!(row.no_mcp),
            _ => assert!(row.read_only),
        }
    }
}

/// An ACP agent that leads. One without a flag for Full access starts in Auto.
#[test]
fn an_acp_lead_starts_in_full_access_or_in_the_picked_mode() {
    for (agent, picked, mode) in [
        ("antigravity", None, M::FullAccess),
        ("antigravity", Some(M::AcceptEdits), M::AcceptEdits),
        ("fake", None, M::Auto),
        ("fake", Some(M::AcceptEdits), M::AcceptEdits),
    ] {
        let t = Tree::new();
        let modes = ["modes:request-review,accept-edits,auto,turbo", "load"];
        approve_fake_acp(&t.home, agent, &t.home.join("acp.log"), &modes);
        let set = (t.core()).set_agent_permission(AgentKind::Acp, Ask, Some(agent));
        set.unwrap();
        let bot = t.chief("acp", Some(agent));
        let seat = t.presses_open(&bot, false, picked).unwrap();
        let begins = |c: &mut Sessions| {
            let meta = c.entries[&seat].meta.clone();
            let ready = c.entries[&seat].acp.as_ref().is_some_and(|a| a.ready());
            ready && c.snapshot_session(&meta).canonical_mode == Some(mode)
        };
        wait_step(&mut t.core(), begins, &format!("{agent}, {picked:?}"));
    }
}
