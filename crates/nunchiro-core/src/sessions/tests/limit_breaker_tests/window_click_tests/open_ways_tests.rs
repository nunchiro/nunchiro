//! Each way to open a session, with each agent. One row holds for Claude, Codex and an ACP agent alike: the mode in which
//! the new session really begins, and what it takes along from the session before it.
use super::super::super::acp_perm_mode_tests::logged_methods;
use super::super::super::carry_over_tests::switch_codex;
use super::super::close_mode_tests::hands_over_to;
use super::*;
use crate::library::role_skills::{RolePin, RoleSeat, RoleSkills};
use crate::machines::MachineAccess;
use crate::pressure::Who;
use crate::team::{Opener, Source, Team, open_seat};

const AGENTS: [(AgentKind, &str); 3] = [
    (AgentKind::Claude, ""),
    (AgentKind::Codex, ""),
    (AgentKind::Acp, "antigravity"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// The user starts a new session in the window.
    Start,
    /// Resume in the window.
    Resume,
    /// Resume by the user of another Mac whose Access is this mode.
    Link(PermissionChoice),
    /// Restart in the window while the session runs.
    Restart,
    /// Another model or fast mode, for which the running session starts again.
    Switch,
    /// The user restarts the running Lead on its card, after a finished turn.
    InPlace,
    /// The user goes on with the running session on another account, in the window.
    Continue,
    /// The core moves the running session to another account.
    Failover,
    /// The user hands the work to an agent that had no part in it.
    HandOff,
    /// The same to an agent whose session of this work ended in this mode.
    HandBack(PermissionChoice),
    /// The same to an agent whose session of this work still runs in this mode.
    HandTo(PermissionChoice),
    /// The user presses New Lead. Only what goes along is held here, not the mode.
    NewLead,
    /// The session starts a worker and names no mode.
    Worker,
    /// A new writer takes over the task of the session. The project lets writers run at most in Auto.
    Writer,
}
use Way::{
    Continue, Failover, HandBack, HandOff, HandTo, InPlace, Link, NewLead, Restart, Resume, Start,
    Switch, Worker, Writer,
};

/// Facts of each row: Allow Full access is on, the session before it is the user's own and has no Lead, its row names its
/// mode, and no start has typed arguments or an environment.
/// The way; the mode of the session before it, or of the one that gives the work; the setting for new sessions; the mode
/// in which the new session begins. None: nothing starts, because it would be above the one that asks.
type Row = (
    Way,
    PermissionChoice,
    PermissionChoice,
    Option<PermissionChoice>,
);

/// An ACP agent has no account, it takes another model while it runs, and the window restarts it also as a Lead. Another
/// account in the window is for Claude.
fn has(kind: AgentKind, way: Way) -> bool {
    match way {
        Continue => kind == AgentKind::Claude,
        Switch | Failover | InPlace => kind != AgentKind::Acp,
        _ => true,
    }
}

/// The name of `mode` in the row of a session.
fn footer(kind: AgentKind, mode: PermissionChoice) -> &'static str {
    match (kind, mode) {
        (AgentKind::Codex, Ask) => "ask",
        (AgentKind::Codex, FullAccess) => "full-access",
        (_, Ask) => "manual",
        (_, FullAccess) => "bypass permissions",
        _ => "auto",
    }
}

impl Place<'_> {
    fn start_of(&self) -> StartSession {
        let agent = (self.kind == AgentKind::Acp).then_some(self.agent);
        StartSession {
            kind: self.kind,
            ..claude_start(&self.folder, agent.as_slice())
        }
    }
    /// A session of the user that runs in `mode`, on the user's own account. `n` makes its conversation.
    fn runs(&self, mode: PermissionChoice, n: usize) -> String {
        let acp = self.kind == AgentKind::Acp;
        self.stores(if acp { Own } else { mode });
        let start = StartSession {
            account: (!acp).then(String::new),
            ..self.start_of()
        };
        let id = self.t.start(None, start, |_| ()).unwrap().id;
        let shown = footer(self.kind, mode);
        if acp {
            self.settles(&id);
            self.t.core().set_mode("user", &id, shown).unwrap();
            self.settles(&id);
            return id;
        }
        self.t.shows(&id, Some(shown));
        let talk = format!("0f0f0f0f-1111-4222-8333-{n:012}");
        let mut core = self.t.core();
        core.entries.get_mut(&id).unwrap().meta.agent_session_id = Some(talk);
        core.save().unwrap();
        id
    }
    /// The session from which `way` goes on, in `mode`. A hand-off comes from another agent.
    fn before_way(&self, way: Way, mode: PermissionChoice) -> String {
        let (t, kind) = (self.t, self.kind);
        match way {
            Start => String::new(),
            Resume | Link(_) => self.ended(Some(footer(kind, mode)), "footer", 1),
            Worker => {
                assert_eq!(mode, Ask);
                t.lead("manual")
            }
            HandOff | HandBack(_) | HandTo(_) => {
                let at = AGENTS.iter().position(|(other, _)| *other == kind).unwrap();
                let (other, agent) = AGENTS[(at + 1) % AGENTS.len()];
                let giver = Place::of(t, other, agent, false).runs(mode, 1);
                let to = match way {
                    HandBack(old) => {
                        let to = self.ended(Some(footer(kind, old)), "footer", 2);
                        self.ends_a_turn(&to);
                        to
                    }
                    HandTo(now) => self.runs(now, 2),
                    _ => return giver,
                };
                let mut core = t.core();
                for id in [&giver, &to] {
                    let meta = &mut core.entries.get_mut(id).unwrap().meta;
                    meta.conversation = Some("work".into());
                }
                giver
            }
            _ => self.runs(mode, 1),
        }
    }
    /// Claude keeps a conversation only after a finished turn: without one a hand-off starts a new conversation.
    fn ends_a_turn(&self, id: &str) {
        for works in [true, false] {
            self.t.core().queue.acp_turn(id, works).unwrap();
        }
    }
    /// The user, or the session `id`, goes `way` from `id` while the setting is `setting`.
    fn goes(&self, way: Way, id: &str, setting: PermissionChoice) -> Result<Session, String> {
        self.stores(setting);
        let (t, kind) = (self.t, self.kind);
        let talk = || t.core().entries[id].meta.agent_session_id.clone();
        match way {
            Start => t.start(None, self.start_of(), |_| ()),
            Resume => self.press(id, Listed, setting),
            Link(access) => {
                let access = match access {
                    Ask => MachineAccess::ApprovalRequired,
                    _ => MachineAccess::Auto,
                };
                Ok(t.sent(access, t.again(id, &[]), false))
            }
            Restart => t.restarts_in_the_window(id, talk().as_deref()),
            Switch if kind == AgentKind::Codex => {
                {
                    // An idle input box: the core switches only then.
                    let mut core = t.core();
                    let seen = &mut core.entries.get_mut(id).unwrap().observer;
                    let idle = "› \r\n\r\n  gpt-5 medium · /tmp\r\n";
                    seen.screen.feed(idle.as_bytes());
                    (seen.behind, seen.unlisted, seen.before_box) = (false, false, false);
                }
                session_in(switch_codex(&t.core, id, "gpt-6-luna"))
            }
            Switch => t.restart(id),
            InPlace => {
                t.coordinates(id);
                t.restarts_running(id)
            }
            Continue => {
                t.has_a_record(id);
                let start = serde_json::json!({
                    "kind": kind, "project": self.folder, "label": "", "resume": talk(),
                    "account": "plan",
                });
                t.closes_in_the_window(id);
                session_in(send(
                    t,
                    serde_json::json!({
                        "id": 2, "request": { "op": "start", "session": start }, "replaces": [id, false],
                    }),
                ))
            }
            Failover => {
                if kind == AgentKind::Claude {
                    t.has_a_record(id);
                }
                t.moves(id)
            }
            HandOff | HandBack(_) | HandTo(_) => {
                let agent = (kind == AgentKind::Acp).then_some(self.agent);
                let none = (None, None);
                let new = session_in(handoff_send(&t.core, None, id, kind, agent, "go on", none))?;
                if matches!(way, HandBack(_)) && kind != AgentKind::Acp {
                    let word = ["resume", "--resume"][usize::from(kind == AgentKind::Claude)];
                    let old = [word, "0f0f0f0f-1111-4222-8333-000000000002"];
                    let argv = t.argv(&new.id);
                    assert!(argv.windows(2).any(|pair| pair == old), "{argv:?}");
                }
                Ok(new)
            }
            NewLead => {
                t.coordinates(id);
                t.presses_new_lead(|| ())
            }
            Worker => t.start(Some(id), self.start_of(), |_| ()),
            Writer => hands_over_to(t, id, self.start_of()),
        }
    }
    fn holds(&self, (way, before, setting, want): Row) {
        let id = self.before_way(way, before);
        if way != Start {
            assert_eq!(self.t.core().entries[&id].meta.parent, None);
            if self.kind != AgentKind::Acp {
                assert_eq!(self.t.stored(&id), Some(before));
            }
        }
        match (self.goes(way, &id, setting), want) {
            (Ok(new), Some(want)) => {
                assert_ne!(new.id, id);
                if matches!(way, Continue | Failover) {
                    assert_eq!(new.account.as_deref(), Some("plan"));
                }
                assert_eq!(self.begins_in(&new.id), label(want));
            }
            (Ok(new), None) => panic!("{} began", self.begins_in(&new.id)),
            (Err(why), None) => assert!(why.contains("caps_escalation_denied"), "{why}"),
            (Err(why), Some(_)) => panic!("did not start: {why}"),
        }
    }
}

/// Runs `check` for each of `rows` with each agent that has its way.
fn each_agent<R: Copy + std::fmt::Debug + Sync>(
    rows: &[R],
    way: impl Fn(R) -> Way,
    check: impl Fn(&Place, R) + Sync,
) {
    let all = rows
        .iter()
        .flat_map(|row| AGENTS.map(|agent| (agent, *row)));
    let cases: Vec<_> = all
        .filter(|((kind, _), row)| has(*kind, way(*row)))
        .collect();
    fake_agents();
    let dir = tempfile::tempdir().unwrap();
    let _home = IsolatedHome::new(&dir.path().canonicalize().unwrap().join("user"));
    each_case(&cases, |&((kind, agent), row)| {
        let t = Tree::build(crate::accounts::agent_of(kind), false);
        check(&Place::of(&t, kind, agent, false), row);
    });
}

#[test]
fn each_way_begins_in_the_same_mode_with_each_agent() {
    let rows: [Row; 23] = [
        (Start, Own, Ask, Some(Ask)),
        (Start, Own, FullAccess, Some(FullAccess)),
        (Resume, Auto, Ask, Some(Ask)),
        (Resume, FullAccess, Auto, Some(Auto)),
        (Resume, FullAccess, FullAccess, Some(FullAccess)),
        (Link(Ask), FullAccess, FullAccess, Some(Ask)),
        (Link(Auto), FullAccess, FullAccess, Some(Auto)),
        (Restart, Ask, FullAccess, Some(Ask)),
        (Restart, Auto, FullAccess, Some(Auto)),
        (Restart, FullAccess, FullAccess, Some(FullAccess)),
        (InPlace, Ask, FullAccess, Some(Ask)),
        (InPlace, Auto, FullAccess, Some(Auto)),
        (Switch, Ask, FullAccess, Some(Ask)),
        (Switch, Auto, Ask, Some(Auto)),
        (HandOff, Ask, FullAccess, Some(Ask)),
        (HandOff, Auto, FullAccess, Some(Auto)),
        (HandOff, FullAccess, Auto, Some(Auto)),
        (HandBack(FullAccess), Ask, FullAccess, Some(Ask)),
        (HandBack(FullAccess), Auto, FullAccess, Some(Auto)),
        (HandTo(FullAccess), Ask, FullAccess, None),
        (Worker, Ask, FullAccess, Some(Ask)),
        (Writer, Ask, FullAccess, Some(Ask)),
        (Writer, Auto, FullAccess, Some(Auto)),
    ];
    each_agent(&rows, |row| row.0, |place, row| place.holds(row));
}

/// The user hands a Claude chat in Plan to another agent, which starts in Plan too, whatever the setting is. A Codex
/// session of the same work that runs and may write does not get it.
#[test]
fn a_hand_off_of_a_chat_in_plan_starts_in_plan() {
    let check = |place: &Place, setting| {
        let (t, kind) = (place.t, place.kind);
        if kind == AgentKind::Claude {
            return;
        }
        let giver = Place::of(t, AgentKind::Claude, "", false).runs(Ask, 1);
        t.shows(&giver, Some("plan"));
        if kind == AgentKind::Codex {
            let runs = place.runs(Ask, 2);
            for id in [&giver, &runs] {
                let mut core = t.core();
                let meta = &mut core.entries.get_mut(id).unwrap().meta;
                meta.conversation = Some("work".into());
            }
            let why = place.goes(HandOff, &giver, setting).unwrap_err();
            assert!(why.contains("broader permissions"), "{why}");
            assert!(t.live(&runs));
            let mut core = t.core();
            let meta = &mut core.entries.get_mut(&runs).unwrap().meta;
            meta.conversation = None;
        }
        let id = place.goes(HandOff, &giver, setting).unwrap().id;
        if kind == AgentKind::Acp {
            place.settles(&id);
        } else {
            // Codex ends at once when a read-only start gets a folder to write in.
            let argv = t.argv(&id);
            assert!(argv.iter().any(|w| w == "read-only"), "{argv:?}");
            assert!(!argv.iter().any(|w| w == "--add-dir"), "{argv:?}");
        }
        let core = t.core();
        let now = core.snapshot_session(&core.entries[&id].meta.clone());
        let plan = Some(crate::api::CanonicalMode::Plan);
        assert_eq!(now.canonical_mode, plan, "{kind:?}, {setting:?}");
    };
    each_agent(&[Ask, FullAccess], |_| HandOff, check);
}

/// The folder of the account belongs to the whole process, so these rows run one after the other.
#[test]
fn a_running_session_goes_on_as_it_is_on_another_account() {
    let rows: [Row; 4] = [
        (Continue, Ask, FullAccess, Some(Ask)),
        (Continue, Auto, FullAccess, Some(Auto)),
        (Failover, Ask, FullAccess, Some(Ask)),
        (Failover, Auto, Ask, Some(Auto)),
    ];
    for (kind, agent) in AGENTS {
        let on = |check: &dyn Fn(&Place)| {
            let t = Tree::on(crate::accounts::agent_of(kind));
            check(&Place::of(&t, kind, agent, false));
        };
        for row in rows.into_iter().filter(|row| has(kind, row.0)) {
            on(&|place| place.holds(row));
        }
        for way in [Continue, Failover]
            .into_iter()
            .filter(|way| has(kind, *way))
        {
            on(&|place| place.takes_along(way));
        }
    }
}

impl Place<'_> {
    /// What the user chose for a session, the text of its role and the mark for what it read outside go along on `way`.
    fn takes_along(&self, way: Way) {
        let t = self.t;
        let skill = t.home.join("library/skills/inspect");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), "# Inspect").unwrap();
        let start = claude_start(&t.project, &["--nunchiro-skill=inspect"]);
        let chosen = t.start(None, start, |_| ()).unwrap();
        let pins = |of: &Session| of.skill_seat.as_ref().map(|seat| seat.pins.clone());
        assert!(pins(&chosen).is_some_and(|pins| pins.contains_key("inspect")));
        let id = self.before_way(way, Auto);
        let role = RoleSeat {
            role: "Builder".into(),
            skills: RoleSkills {
                always: vec![RolePin {
                    name: "tidy".into(),
                    sha256: String::new(),
                }],
                when_needed: vec![],
            },
            due: false,
        };
        {
            let mut core = t.core();
            let meta = &mut core.entries.get_mut(&id).unwrap().meta;
            meta.skill_seat = chosen.skill_seat.clone();
            if let Some(grants) = &mut meta.effective_grants {
                grants.skills = vec!["inspect".into()];
            }
            meta.role_skills = Some(role.clone());
            core.save().unwrap();
        }
        crate::team::mark_outside(&t.home, &id, Source::Web).unwrap();
        let new = self.goes(way, &id, Auto).unwrap().id;
        let row = t.core().entries[&new].meta.clone();
        assert_eq!(pins(&row), pins(&chosen), "{way:?}, skills");
        assert_eq!(self.mark(&new), Some(Source::Web), "{way:?}, outside mark");
        // The seat of a Lead is no role of a task.
        if way != NewLead {
            let kept = row.role_skills.expect("a role");
            assert_eq!(
                (kept.role, kept.skills),
                (role.role, role.skills),
                "{way:?}"
            );
        }
    }
    fn mark(&self, id: &str) -> Option<Source> {
        crate::team::outside(&self.t.home, &[id.to_string()])
    }
    /// A bot that leads the project ended a turn and stopped. The same core goes on, and its row is set by hand to one that
    /// can resume. Gives its conversation.
    fn resting(&self, bot: &str) -> Option<String> {
        let t = self.t;
        let old = open_seat(&t.core, bot, None, None, Opener::Window);
        let id = old.unwrap().session.id;
        if self.kind == AgentKind::Acp {
            let answered = |c: &mut Sessions| {
                let _ = c.deliver();
                let a = c.queue.attention(&id);
                a.completion_seq > 0 && !a.working
            };
            wait_step(&mut t.core(), answered, "the answer to the brief");
            self.halts(&id);
        } else {
            self.ends_a_turn(&id);
            t.stops(&id);
        }
        crate::team::mark_outside(&t.home, &id, Source::Web).unwrap();
        let mut core = t.core();
        let meta = &mut core.entries.get_mut(&id).unwrap().meta;
        meta.state = crate::api::SessionState::Resumable;
        let known = "0f0f0f0f-1111-4222-8333-000000000003";
        meta.agent_session_id.get_or_insert(known.into());
        meta.agent_session_id.clone()
    }
}

#[test]
fn each_way_takes_the_skills_the_role_and_the_outside_mark_along() {
    let ways = [
        Resume,
        Restart,
        InPlace,
        Switch,
        HandOff,
        HandBack(Auto),
        NewLead,
    ];
    each_agent(&ways, |way| way, |place, way| place.takes_along(way));
}

/// Two ways of a schedule of a bot that leads its project. Without an earlier conversation it starts one, with the brief.
/// Else it goes on in that one: it gets the task alone and keeps the mark.
#[test]
fn a_scheduled_bot_gets_its_brief_only_in_a_new_conversation() {
    each_agent(
        &[false, true],
        |_| Start,
        |place, again| {
            let (t, acp) = (place.t, place.kind == AgentKind::Acp);
            let mate = serde_json::json!({
                "id": "", "name": "Planner", "job": "Plans the week.", "kind": place.kind,
                "agent": acp.then_some(place.agent), "project": t.project, "lead": true,
            });
            let mate = serde_json::from_value(mate).unwrap();
            let bot = Team::open(&t.home).save(None, mate).unwrap().remove(0).id;
            let talk = again.then(|| place.resting(&bot)).flatten();
            let prompts = || logged_methods(&t.home.join("acp.log"), "session/prompt");
            let before = prompts().len();
            let run = Opener::Schedule("s1", Who::Window);
            let new = open_seat(&t.core, &bot, Some("Check the links."), None, run);
            let new = new.unwrap().session;
            let queued = serde_json::to_string(&t.core().entries[&new.id].meta.send_queue).unwrap();
            let mut said = String::new();
            if acp {
                let sent = |c: &mut Sessions| {
                    let _ = c.deliver();
                    prompts().len() > before
                };
                wait_step(&mut t.core(), sent, "the prompt of the schedule");
                said = serde_json::to_string(&prompts()[before..]).unwrap();
            }
            said += &queued;
            assert!(said.contains("Check the links."), "{said}");
            assert_eq!(said.contains("Plans the week."), !again, "{said}");
            let row = t.core().entries[&new.id].meta.clone();
            assert_eq!(place.mark(&new.id), again.then_some(Source::Web));
            if again {
                assert_eq!(row.agent_session_id, talk);
            }
        },
    );
}
