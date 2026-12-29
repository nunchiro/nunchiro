//! A start that finds no agent. Only the plain first start of the user leaves a session with a card, because nothing held
//! it back. Every other start answers with its error, makes no session, and leaves the one before it as it was.
use super::*;
use crate::api::{CanonicalMode, MachineReq, NO_MCP_ARG, READ_ONLY_ARG, Request, SessionReq};
use crate::machines::MachineAccess;
use crate::team::{Opener, open_seat};

/// The program of the fake ACP agent goes away, or is there again.
fn acp_agent_is(t: &Tree, there: bool) {
    let programs = ["/usr/bin/python3", "/nonexistent/agent"];
    let (old, new) = (programs[usize::from(there)], programs[usize::from(!there)]);
    let list = t.home.join("agents.toml");
    let text = fs::read_to_string(&list).unwrap().replace(old, new);
    fs::write(&list, text).unwrap();
    let view = crate::approval::agent_status(&t.home, "fake").unwrap();
    crate::approval::grant_agent(&t.home, "fake", &view.hash).unwrap();
}

/// The next start of `kind` finds no program.
fn agent_is_missing(t: &Tree, kind: AgentKind) {
    match kind {
        AgentKind::Acp => acp_agent_is(t, false),
        _ => NO_AGENT.set(true),
    }
}

/// Each session and what holds it back.
fn sessions(t: &Tree) -> Vec<(String, Vec<serde_json::Value>)> {
    const LIMITS: [&str; 8] = [
        "parent",
        "lineage",
        "start_mode",
        "machine_access",
        "no_mcp",
        "reach",
        "teammate",
        "agent_session_id",
    ];
    let core = t.core();
    let limits = |entry: &Entry| {
        let row = serde_json::to_value(&entry.meta).unwrap();
        LIMITS.iter().map(|key| row[*key].clone()).collect()
    };
    let rows = core.entries.iter();
    rows.map(|(id, entry)| (id.clone(), limits(entry)))
        .collect()
}

/// `start` finds no agent: it answers with that error, and every session is as it was.
fn leaves_all(t: &Tree, case: &str, start: impl FnOnce() -> Result<Session, String>) {
    let before = sessions(t);
    let why = start().map(|s| s.state).expect_err(case);
    assert!(why.contains("No such file"), "{case}: {why}");
    assert_eq!(sessions(t), before, "{case}");
}

/// The first start that the window sends.
fn in_the_window(t: &Tree, start: StartSession) -> Result<Session, String> {
    let request = serde_json::json!({ "op": "start", "session": start });
    session_in(t.window(serde_json::json!({ "id": 1, "request": request })))
}

/// The start of the user over the socket: in a terminal, or from another Mac that has an `access` here.
fn over_the_socket(
    t: &Tree,
    access: Option<MachineAccess>,
    receipt: Option<String>,
    session: StartSession,
) -> Result<Session, String> {
    let mut request: Request = SessionReq::Start {
        session,
        folder: None,
        env: Default::default(),
        receipt,
    }
    .into();
    if let Some(access) = access {
        let start = Box::new(request);
        let start = Box::new(MachineReq::MachineStart { access, start }.into());
        request = MachineReq::Admit {
            cap: Some(4),
            start,
        }
        .into();
    }
    let answer = crate::server::dispatch_destination_start_for_test(&t.core, &t.home, "", request);
    session_in(answer)
}

fn fake_acp(t: &Tree) -> StartSession {
    let modes = ["modes:request-review,accept-edits,auto,turbo", "load"];
    approve_fake_acp(&t.home, "fake", &t.home.join("acp.log"), &modes);
    StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    }
}

/// New sessions start in Auto; the worker is in Ask below its lead. The window closed it first, or it had ended.
#[test]
fn a_restart_that_finds_no_agent_leaves_the_session_with_its_limits() {
    for kind in [AgentKind::Claude, AgentKind::Acp] {
        for ended in [false, true] {
            let case = format!("{kind:?}, ended: {ended}");
            let t = Tree::new();
            let lead = t.lead("manual");
            let old = match kind {
                AgentKind::Acp => t.acp_worker(&lead),
                _ => t.worker(&lead, "manual"),
            };
            let name = (kind == AgentKind::Acp).then_some("fake");
            t.core().set_agent_permission(kind, Auto, name).unwrap();
            match ended {
                true => t.end(&old),
                false => t.closes_in_the_window(&old),
            }
            agent_is_missing(&t, kind);
            leaves_all(&t, &case, || t.again_in_the_window(&old, None, ended));
            if kind == AgentKind::Acp {
                acp_agent_is(&t, true);
            }
            let next = t.again_in_the_window(&old, None, ended).unwrap();
            assert_eq!(next.parent.as_ref(), Some(&lead), "{case}");
            if kind == AgentKind::Claude {
                t.at_most(&next.id, Ask);
            }
        }
    }
}

#[test]
fn a_restart_of_a_bot_that_finds_no_agent_leaves_its_session() {
    let t = Tree::new();
    let old = seat_without_servers(&t, &t.mate("Helper"));
    t.closes_in_the_window(&old);
    NO_AGENT.set(true);
    leaves_all(&t, "a bot", || t.again_in_the_window(&old, None, false));
    let next = t.again_in_the_window(&old, None, false).unwrap();
    runs_without_servers(&t, &next);
}

/// The conversation of an ended worker goes on: in the window, and in a terminal.
#[test]
fn a_resume_that_finds_no_agent_leaves_the_session() {
    for terminal in [false, true] {
        let case = format!("terminal: {terminal}");
        let t = Tree::new();
        let lead = t.lead("manual");
        let old = t.worker(&lead, "manual");
        t.core()
            .set_agent_permission(AgentKind::Claude, Auto, None)
            .unwrap();
        let start = t.again(&old, &[]);
        t.end(&old);
        let resume = || match terminal {
            true => over_the_socket(&t, None, None, start.clone()),
            false => t.again_in_the_window(&old, start.resume.as_deref(), true),
        };
        NO_AGENT.set(true);
        leaves_all(&t, &case, resume);
        t.at_most(&resume().unwrap().id, Ask);
    }
}

/// A session of the user ran in Ask, and new ones start in Full access. Its next start goes on in Ask: after one that
/// found no agent, and from the card of one whose agent stopped. So does its worker, which only this session limits.
#[test]
fn a_session_without_a_lead_keeps_its_mode_when_a_start_fails() {
    for goes_on in [true, false] {
        for terminal in [false, true] {
            // In a terminal only a conversation names the session before.
            if terminal && !goes_on {
                continue;
            }
            let case = format!("goes on: {goes_on}, terminal: {terminal}");
            let t = Tree::new();
            let old = t.lead("manual");
            let worker = t.worker(&old, "manual");
            t.shows(&worker, Some("auto"));
            let mut core = t.core();
            core.set_agent_permission(AgentKind::Claude, FullAccess, None)
                .unwrap();
            drop(core);
            let start = t.again(&old, &[]);
            t.stops(&worker);
            t.stops(&old);
            let talk = start.resume.as_deref().filter(|_| goes_on);
            NO_AGENT.set(true);
            leaves_all(&t, &case, || match terminal {
                true => over_the_socket(&t, None, None, start.clone()),
                false => t.again_in_the_window(&old, talk, true),
            });
            let next = t.again_in_the_window(&worker, None, true).unwrap();
            t.at_most(&next.id, Ask);
            let next = t.again_in_the_window(&old, talk, true).unwrap();
            t.at_most(&next.id, Ask);
            t.at_most(&t.fixed_by_its_card(&next.id).unwrap().id, Ask);
        }
    }
}

/// Another Mac starts a session under its access here, and the user starts the role of a task.
#[test]
fn a_start_over_a_link_or_for_a_role_that_finds_no_agent_leaves_no_session() {
    let t = Tree::new();
    let role = format!("staff-{}", crate::store::new_id().unwrap());
    let link = Some(MachineAccess::ApprovalRequired);
    for (case, access, receipt) in [("a link", link, None), ("a role", None, Some(role))] {
        NO_AGENT.set(true);
        let start = claude_start(&t.project, &[]);
        leaves_all(&t, case, || over_the_socket(&t, access, receipt, start));
    }
}

/// The user asks for less than a new session has. The model picker does it too, to keep the mode of the session that it
/// replaces.
#[test]
fn a_first_start_with_a_limit_that_finds_no_agent_leaves_no_session() {
    let t = Tree::new();
    fs::create_dir_all(t.home.join("library/vault/inspect")).unwrap();
    let limits: [&[&str]; 4] = [
        &[NO_MCP_ARG],
        &[READ_ONLY_ARG],
        &["--permission-mode", "manual"],
        &["--nunchiro-skill=inspect"],
    ];
    let mut starts: Vec<_> = (limits.iter())
        .map(|args| claude_start(&t.project, args))
        .collect();
    starts.push(StartSession {
        permission_mode: Some(CanonicalMode::Manual),
        ..claude_start(&t.project, &[])
    });
    let mut acp = fake_acp(&t);
    acp.args.push(READ_ONLY_ARG.into());
    acp_agent_is(&t, false);
    starts.push(acp);
    for start in starts {
        for terminal in [false, true] {
            NO_AGENT.set(start.kind != AgentKind::Acp);
            let mode = start.permission_mode;
            let case = format!("{:?}, {mode:?}, terminal: {terminal}", start.args);
            leaves_all(&t, &case, || match terminal {
                true => over_the_socket(&t, None, None, start.clone()),
                false => in_the_window(&t, start.clone()),
            });
        }
    }
}

/// The pick names no session, so none lowers its mode.
#[test]
fn a_pick_starts_in_the_mode_that_it_states() {
    let t = Tree::new();
    let start = claude_start(&t.project, &["--permission-mode", "auto"]);
    let next = session_in(t.window(serde_json::json!({
        "id": 1, "request": { "op": "start", "session": start }, "replaces": ["", false],
    })));
    let argv = t.argv(&next.unwrap().id);
    assert_eq!(loudest(AgentKind::Claude, &argv), Some(Auto), "{argv:?}");
}

/// The model picker starts another agent in the place of a session that goes on. No card is left that it had to close: the
/// next close ends the Undo of the one before it.
#[test]
fn a_pick_that_finds_no_agent_leaves_the_undo_of_a_closed_session() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let closed = t.worker(&lead, "manual");
    t.stops(&closed);
    t.closes_in_the_window(&closed);
    NO_AGENT.set(true);
    leaves_all(&t, "a pick", || {
        let request =
            serde_json::json!({ "op": "start", "session": claude_start(&t.project, &[]) });
        let place = serde_json::json!(["", false]);
        session_in(t.window(serde_json::json!({ "id": 1, "request": request, "replaces": place })))
    });
    let undo = serde_json::json!({ "op": "close_undo", "id": closed });
    t.window(serde_json::json!({ "id": 2, "request": undo }))
        .unwrap();
    assert!(t.core().entries.contains_key(&closed));
}

#[test]
fn a_hand_off_that_finds_no_agent_leaves_the_session() {
    let t = Tree::new();
    fake_acp(&t);
    t.core()
        .set_agent_permission(AgentKind::Acp, Ask, Some("fake"))
        .unwrap();
    let lead = t.lead("manual");
    let worker = t.worker(&lead, "manual");
    acp_agent_is(&t, false);
    let (to, none) = (AgentKind::Acp, (None, None));
    leaves_all(&t, "a hand-off", || {
        let handed = handoff_send(&t.core, None, &worker, to, Some("fake"), "go on", none);
        session_in(handed)
    });
    assert!(t.live(&worker));
}

/// A bot that ran before, and one that never ran.
#[test]
fn a_bot_that_finds_no_agent_leaves_no_session() {
    for ran in [true, false] {
        for by in ["the user", "a new conversation", "a lead", "a schedule"] {
            let t = Tree::new();
            let bot = t.mate("Helper");
            if ran {
                t.end(&seat_without_servers(&t, &bot));
            }
            let lead = t.lead("manual");
            t.coordinates(&lead);
            let caller = t.caller(&lead);
            let opener = match by {
                "the user" => Opener::Window,
                "a new conversation" => Opener::Fresh(None, None),
                "a lead" => Opener::Lead(&caller),
                _ => Opener::Schedule("s1", crate::pressure::Who::Session),
            };
            NO_AGENT.set(true);
            leaves_all(&t, &format!("{by}, ran before: {ran}"), || {
                open_seat(&t.core, &bot, None, None, opener).map(|opened| opened.session)
            });
        }
    }
}

/// The next session of a Lead starts beside it, before it takes over.
#[test]
fn the_next_session_of_a_lead_that_finds_no_agent_leaves_no_session() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let start = claude_start(&t.project, &[]);
    NO_AGENT.set(true);
    leaves_all(&t, "a new conversation", || {
        let (mode, tab) = (Some("manual".into()), crate::sessions::Admission::Tab);
        let next = crate::http::start_like_window(&t.core, &t.home, &start, mode, &lead, tab);
        session_in(next)
    });
}

/// A Lead that the user named, with its task and its worker.
fn a_lead(t: &Tree) -> String {
    let lead = t.lead("manual");
    t.worker(&lead, "manual");
    t.coordinates(&lead);
    let ledger = crate::ledger::Ledger::open(&t.home);
    ledger
        .make(&t.project, Some(&lead), "the check", &[], false, 1)
        .unwrap();
    lead
}

/// As `leaves_all`, and `lead` has its role, its task and its worker.
fn leaves_the_lead(
    t: &Tree,
    lead: &str,
    case: &str,
    start: impl FnOnce() -> Result<Session, String>,
) {
    let stored = || fs::read(t.home.join("ledger.json")).unwrap();
    let before = stored();
    leaves_all(t, case, start);
    assert!(stored() == before, "{case}: the role or the task changed");
    let ledger = crate::ledger::Ledger::open(&t.home);
    assert_eq!(ledger.coordinator(&t.project).as_deref(), Some(lead));
    let tasks = ledger.list().unwrap();
    let leads: Vec<_> = tasks.iter().map(|task| task.lead.as_deref()).collect();
    assert_eq!(leads, [Some(lead)], "{case}");
    let core = t.core();
    let mut rows = core.entries.values();
    assert!(rows.any(|e| e.meta.parent.as_deref() == Some(lead)));
}

/// Its agent had ended by itself, so nothing closed it before the press.
#[test]
fn a_lead_stays_the_lead_when_its_restart_finds_no_agent() {
    let t = Tree::new();
    let lead = a_lead(&t);
    t.stops(&lead);
    NO_AGENT.set(true);
    leaves_the_lead(&t, &lead, "restart", || {
        t.again_in_the_window(&lead, None, true)
    });
}

#[test]
fn a_lead_stays_the_lead_when_its_resume_finds_no_agent() {
    for terminal in [false, true] {
        let t = Tree::new();
        let lead = a_lead(&t);
        let start = t.again(&lead, &[]);
        t.stops(&lead);
        let talk = start.resume.clone();
        let case = format!("resume, terminal: {terminal}");
        NO_AGENT.set(true);
        leaves_the_lead(&t, &lead, &case, || match terminal {
            true => over_the_socket(&t, None, None, start),
            false => t.again_in_the_window(&lead, talk.as_deref(), true),
        });
    }
}

#[test]
fn a_lead_stays_the_lead_when_a_link_finds_no_agent() {
    let t = Tree::new();
    let lead = a_lead(&t);
    let start = t.again(&lead, &[]);
    t.stops(&lead);
    let access = Some(MachineAccess::FullAccess);
    NO_AGENT.set(true);
    leaves_the_lead(&t, &lead, "link", || {
        over_the_socket(&t, access, None, start)
    });
}

#[test]
fn a_lead_stays_the_lead_when_its_hand_off_finds_no_agent() {
    let t = Tree::new();
    fake_acp(&t);
    t.core()
        .set_agent_permission(AgentKind::Acp, Ask, Some("fake"))
        .unwrap();
    let lead = a_lead(&t);
    acp_agent_is(&t, false);
    let (to, none) = (AgentKind::Acp, (None, None));
    leaves_the_lead(&t, &lead, "hand-off", || {
        let handed = handoff_send(&t.core, None, &lead, to, Some("fake"), "go on", none);
        session_in(handed)
    });
    assert!(t.live(&lead));
}

/// The seat of the bot is the Lead, and the user opens the bot.
#[test]
fn a_lead_stays_the_lead_when_its_bot_finds_no_agent() {
    let t = Tree::new();
    let bot = t.mate("Helper");
    let lead = a_lead(&t);
    t.stops(&lead);
    {
        let mut core = t.core();
        let row = &mut core.entries.get_mut(&lead).unwrap().meta;
        (row.teammate, row.state) = (Some(bot.clone()), SessionState::Resumable);
    }
    NO_AGENT.set(true);
    leaves_the_lead(&t, &lead, "bot", || {
        open_seat(&t.core, &bot, None, None, Opener::Window).map(|opened| opened.session)
    });
}

/// The restart of a Lead that runs is one step in the core, and the missing agent is found before the old one stops.
#[test]
fn a_lead_that_runs_goes_on_when_its_restart_finds_no_agent() {
    let t = Tree::new();
    let lead = a_lead(&t);
    // It goes on in a known conversation, so it has ended a turn.
    for works in [true, false] {
        t.core().queue.acp_turn(&lead, works).unwrap();
    }
    NO_AGENT.set(true);
    leaves_the_lead(&t, &lead, "restart in place", || {
        let fix = crate::problems::Fix::RestartRunning;
        session_in(crate::sessions::problem_fix(&t.core, None, &lead, fix))
    });
    assert!(t.live(&lead));
}

/// Nothing stood above this one, so its card gives nothing away.
#[test]
fn the_plain_first_start_of_the_user_keeps_its_card() {
    for kind in [AgentKind::Claude, AgentKind::Acp] {
        for terminal in [false, true] {
            let t = Tree::new();
            let start = match kind {
                AgentKind::Acp => fake_acp(&t),
                _ => claude_start(&t.project, &[]),
            };
            agent_is_missing(&t, kind);
            let failed = match terminal {
                true => over_the_socket(&t, None, None, start),
                false => in_the_window(&t, start),
            };
            let failed = failed.unwrap();
            assert_eq!(failed.state, SessionState::Failed);
            let case = failed.problem.map(|p| p.case);
            assert!(case == Some(crate::problems::Case::NotInstalled));
            assert!(t.core().entries.contains_key(&failed.id));
        }
    }
}
