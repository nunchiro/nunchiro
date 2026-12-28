//! Restart in the window: it closes the session and starts one in its place. The new session has no higher mode than the
//! one before it.
use super::super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
use super::*;

const TALK: &str = "11111111-2222-4333-8444-555555555555";

impl Tree {
    /// One frame of the window.
    fn window(&self, frame: serde_json::Value) -> Response {
        let out = crate::http::tests::window_answer(&self.core, &self.home, frame);
        serde_json::from_value(out["response"].clone()).unwrap()
    }
    /// The start that the window sends for the session `id`, whose place the new one takes. `talk` is the conversation
    /// that goes on; before the first answer there is none.
    fn again_in_the_window(
        &self,
        id: &str,
        talk: Option<&str>,
        ended: bool,
    ) -> Result<Session, String> {
        let meta = self.core().entries[id].meta.clone();
        let args: Vec<_> = match meta.kind {
            AgentKind::Shell => vec!["/bin/cat"],
            _ => meta.acp_agent.iter().map(String::as_str).collect(),
        };
        let start = serde_json::json!({
            "kind": meta.kind, "project": meta.cwd, "label": meta.label, "args": args,
            "model": null, "effort": null, "resume": talk,
        });
        session_in(self.window(serde_json::json!({
            "id": 2, "request": { "op": "start", "session": start }, "replaces": [id, ended],
        })))
    }
    /// Restart of the running session `id`: the window closes it first.
    fn restarts_in_the_window(&self, id: &str, talk: Option<&str>) -> Result<Session, String> {
        self.closes_in_the_window(id);
        self.again_in_the_window(id, talk, false)
    }
    fn closes_in_the_window(&self, id: &str) {
        let close = serde_json::json!({ "id": 1, "request": { "op": "close", "id": id } });
        self.window(close).unwrap();
    }
    /// The agent of `id` stops by itself, and the user presses Restart on the card that shows then.
    fn fixed_by_its_card(&self, id: &str) -> Result<Session, String> {
        self.stops(id);
        let problem = crate::problems::Problem {
            case: crate::problems::Case::Unexpected,
            cause: "Agent stopped".into(),
            reset: None,
            details: String::new(),
        };
        self.core().entries.get_mut(id).unwrap().meta.problem = Some(problem);
        let fix = crate::problems::Fix::Restart;
        session_in(crate::sessions::problem_fix(&self.core, None, id, fix))
    }
    /// The conversation of a Codex session, as its agent reports it.
    fn talks(&self, id: &str) {
        let mut core = self.core();
        core.entries.get_mut(id).unwrap().meta.agent_session_id = Some(TALK.into());
    }
    fn codex_worker(&self, by: &str) -> String {
        let ask = crate::agent_permission::internal_codex_mode(&[]);
        let ask: Vec<&str> = ask.iter().map(String::as_str).collect();
        let start = StartSession {
            kind: AgentKind::Codex,
            ..claude_start(&self.project, &ask)
        };
        let id = self.start(Some(by), start, |_| ()).unwrap().id;
        self.at_most(&id, Ask);
        id
    }
    /// An ACP worker of `by` whose conversation is known.
    fn acp_worker(&self, by: &str) -> String {
        let modes = ["modes:request-review,accept-edits,auto,turbo", "load"];
        approve_fake_acp(&self.home, "fake", &self.home.join("acp.log"), &modes);
        let start = StartSession {
            kind: AgentKind::Acp,
            ..claude_start(&self.project, &["fake"])
        };
        let id = self.start(Some(by), start, |_| ()).unwrap().id;
        let known = |c: &mut Sessions| c.entries[&id].meta.agent_session_id.is_some();
        wait_step(&mut self.core(), known, "the conversation");
        id
    }
}

// Before the first answer: the window asks for a new conversation.

#[test]
fn a_claude_worker_that_restarts_before_its_first_answer_stays_below_its_lead() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let worker = t.worker(&lead, "manual");
    let next = t.restarts_in_the_window(&worker, None).unwrap();
    t.at_most(&next.id, Ask);
    assert_eq!(next.parent, Some(lead));
}

#[test]
fn a_codex_worker_that_restarts_before_its_first_answer_stays_below_its_lead() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let worker = t.codex_worker(&lead);
    let next = t.restarts_in_the_window(&worker, None).unwrap();
    t.at_most(&next.id, Ask);
}

/// A session of the user has no lead. The user put this one in Manual.
#[test]
fn a_session_of_the_user_that_restarts_before_its_first_answer_keeps_its_mode() {
    let t = Tree::new();
    let own = t.lead("manual");
    let next = t.restarts_in_the_window(&own, None).unwrap();
    t.at_most(&next.id, Ask);
}

// With its conversation.

#[test]
fn a_worker_that_restarts_with_its_conversation_stays_below_its_lead() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let claude = t.worker(&lead, "manual");
    let talk = t.core().entries[&claude].meta.agent_session_id.clone();
    let claude = t.restarts_in_the_window(&claude, talk.as_deref()).unwrap();
    t.exactly(&claude.id, Ask);
    let codex = t.codex_worker(&lead);
    t.talks(&codex);
    let codex = t.restarts_in_the_window(&codex, Some(TALK)).unwrap();
    t.at_most(&codex.id, Ask);
    // The lead goes up, and its workers do not.
    t.shows(&lead, Some("auto"));
    t.talks(&codex.id);
    for (worker, talk) in [(&claude, talk.as_deref()), (&codex, Some(TALK))] {
        assert_eq!(worker.parent.as_ref(), Some(&lead));
        let next = t.restarts_in_the_window(&worker.id, talk).unwrap();
        t.at_most(&next.id, Ask);
        assert_eq!(next.parent.as_ref(), Some(&lead));
    }
}

#[test]
fn a_claude_worker_that_restarts_with_its_conversation_keeps_its_lower_mode() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&worker, Some("manual"));
    let talk = t.core().entries[&worker].meta.agent_session_id.clone();
    let next = t.restarts_in_the_window(&worker, talk.as_deref()).unwrap();
    t.at_most(&next.id, Ask);
}

#[test]
fn a_codex_worker_that_restarts_with_its_conversation_keeps_its_lower_mode() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.codex_worker(&lead);
    t.talks(&worker);
    let next = t.restarts_in_the_window(&worker, Some(TALK)).unwrap();
    t.at_most(&next.id, Ask);
}

// What held the old session back, for a new conversation. A resume finds it in the runs that it continues.

/// Each session below restarts while it runs, and starts again after it had ended.
fn both_ways(t: &Tree, start: impl Fn() -> String, check: impl Fn(&Session)) {
    let running = start();
    check(&t.restarts_in_the_window(&running, None).unwrap());
    let ended = start();
    t.end(&ended);
    check(&t.again_in_the_window(&ended, None, true).unwrap());
}

#[test]
fn a_read_only_session_restarts_read_only() {
    let t = Tree::new();
    let codex = StartSession {
        kind: AgentKind::Codex,
        ..claude_start(&t.project, &["--sandbox", "read-only"])
    };
    let claude = claude_start(&t.project, &[crate::api::READ_ONLY_ARG]);
    for start in [codex, claude] {
        let old = || t.start(None, start.clone(), |_| ()).unwrap().id;
        both_ways(&t, old, |next| {
            assert!(t.core().launched_read_only(&next.id));
            let argv = t.argv(&next.id);
            let held = match next.kind {
                AgentKind::Codex => crate::codex_sandbox::stated(&argv) == Some(true),
                _ => argv.iter().any(|a| a == "--disallowedTools"),
            };
            assert!(held, "{argv:?}");
        });
    }
}

#[test]
fn a_session_without_mcp_servers_restarts_without_them() {
    let t = Tree::new();
    let old = || {
        let start = claude_start(&t.project, &[crate::api::NO_MCP_ARG]);
        t.start(None, start, |_| ()).unwrap().id
    };
    both_ways(&t, old, |next| {
        assert!(next.no_mcp);
        let argv = t.argv(&next.id);
        assert!(argv.iter().any(|a| a == "--strict-mcp-config"), "{argv:?}");
    });
}

/// The user of another Mac started this one, and that Mac has no Full access here.
#[test]
fn a_session_with_the_limit_of_another_mac_restarts_with_it() {
    let t = Tree::new();
    let limit = Some(crate::machines::MachineAccess::ApprovalRequired);
    let old = || {
        let id = t.lead("manual");
        t.core().entries.get_mut(&id).unwrap().meta.machine_access = limit;
        id
    };
    both_ways(&t, old, |next| {
        assert_eq!(next.machine_access, limit);
        t.at_most(&next.id, Ask);
    });
}

/// The lead has no MCP servers, so its worker has none.
#[test]
fn a_worker_restarts_with_the_grants_of_its_lead_at_most() {
    let t = Tree::new();
    let start = claude_start(&t.project, &[crate::api::NO_MCP_ARG]);
    let lead = t.start(None, start, |_| ()).unwrap().id;
    let off = |next: &Session| {
        let grants = next.effective_grants.as_ref().unwrap();
        assert_eq!(grants.native_mcp, crate::api::NativeMcp::Off);
    };
    let old = || {
        let worker = t.worker(&lead, "manual");
        off(&t.core().entries[&worker].meta);
        worker
    };
    both_ways(&t, old, off);
}

#[test]
fn a_session_with_a_skill_of_the_vault_restarts_in_the_vault() {
    let t = Tree::new();
    let old = t.lead("manual");
    let mut core = t.core();
    core.entries.get_mut(&old).unwrap().meta.skill_seat = Some(crate::api::SkillSeat {
        key: old.clone(),
        reason: "vault".into(),
        hat: None,
        pins: Default::default(),
        servers: vec![],
    });
    core.end_seat(&old).unwrap();
    for ended in [false, true] {
        let mut launch = core.launch(claude_start(&t.project, &[])).owner_start();
        launch.again(&core, &old, ended);
        assert!(launch.runtime.vaulted);
    }
}

/// A place in the Home folder is locked by its folder, so the restart needs no word about it.
#[test]
fn a_session_in_the_home_folder_restarts_with_its_lock() {
    let t = Tree::new();
    let home = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&home).unwrap();
    let old = || {
        let id = t.start(None, claude_start(&home, &[]), |_| ()).unwrap().id;
        assert!(t.core().entries[&id].meta.home_lock);
        id
    };
    both_ways(&t, old, |next| assert!(next.home_lock));
}

/// The start gets what held the old session back, and nothing else of it.
#[test]
fn a_restart_takes_no_role_and_no_grant() {
    let t = Tree::new();
    let old = t.lead("manual");
    {
        let mut core = t.core();
        let meta = &mut core.entries.get_mut(&old).unwrap().meta;
        meta.teammate = Some("bot".into());
        meta.grants_bot = Some("bot".into());
    }
    t.closes_in_the_window(&old);
    let core = t.core();
    let mut launch = core.launch(claude_start(&t.project, &[])).owner_start();
    launch.again(&core, &old, false);
    assert_eq!((&launch.teammate, &launch.grants_bot), (&None, &None));
    assert!(!launch.read_only && !launch.no_mcp && !launch.runtime.vaulted);
    // The marks for what `old` read from outside go along.
    assert_eq!(launch.goes_on_for(), Some(old.as_str()));
    drop((launch, core));
    let next = t.again_in_the_window(&old, None, false).unwrap();
    t.at_most(&next.id, Ask);
    let row = t.core().entries[&next.id].meta.clone();
    assert_eq!(
        (row.teammate, row.grants_bot, row.parent),
        (None, None, None)
    );
    assert_eq!(row.lineage.line, Some(next.id));
}

/// The user restarts a lead before its first answer and puts the new session in a higher mode.
#[test]
fn a_lead_that_restarts_does_not_lift_the_limit_of_its_workers() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let worker = t.worker(&lead, "manual");
    let next = t.restarts_in_the_window(&lead, None).unwrap();
    t.shows(&next.id, Some("auto"));
    let core = t.core();
    let above = core.entries[&worker].meta.lineage.under.clone().unwrap();
    let limit = crate::sessions::start::limit::limit_of(&core, &above);
    assert_eq!(limit, Ask);
}

/// The lead stops in its first turn, the user presses Restart on its card and puts the new session in a higher mode.
#[test]
fn a_lead_that_a_problem_card_restarts_does_not_lift_the_limit_of_its_workers() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let worker = t.worker(&lead, "manual");
    let next = t.fixed_by_its_card(&lead).unwrap();
    t.shows(&next.id, Some("auto"));
    let core = t.core();
    let above = core.entries[&worker].meta.lineage.under.clone().unwrap();
    let limit = crate::sessions::start::limit::limit_of(&core, &above);
    assert_eq!(limit, Ask);
}

/// The bot is the same one after the restart on its card, so its mode limits the workers that it had before.
#[test]
fn a_bot_that_a_problem_card_restarts_still_limits_its_workers() {
    let t = Tree::new();
    let bot = t.mate("Helper");
    let old = t.lead("auto");
    t.core().entries.get_mut(&old).unwrap().meta.teammate = Some(bot.clone());
    let worker = t.worker(&old, "auto");
    let next = t.fixed_by_its_card(&old).unwrap();
    assert_eq!(next.teammate, Some(bot));
    t.shows(&next.id, Some("manual"));
    let core = t.core();
    let above = core.entries[&worker].meta.lineage.under.clone().unwrap();
    let limit = crate::sessions::start::limit::limit_of(&core, &above);
    assert_eq!(limit, Ask);
}

/// A shell has no mode, but the agents that start in it stand under the lead of the shell.
#[test]
fn a_shell_of_a_lead_that_restarts_passes_the_limit_on() {
    for ended in [false, true] {
        let t = Tree::new();
        let lead = t.lead("manual");
        let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
        t.core().set_core_parent(&shell, &lead);
        t.closes_in_the_window(&shell);
        let next = t.again_in_the_window(&shell, None, ended).unwrap();
        assert_eq!(next.parent, Some(lead), "{ended}");
        t.limited(t.child(&next.id, &AUTO), None, Ask);
    }
}

/// The marks of a shell count for the agents that start in it, once the row of its lead is gone.
#[test]
fn a_shell_of_a_lead_restarts_with_what_held_it_back() {
    let limit = Some(crate::machines::MachineAccess::ApprovalRequired);
    for ended in [false, true] {
        let t = Tree::new();
        let start = claude_start(&t.project, &[crate::api::NO_MCP_ARG]);
        let lead = t.start(None, start, |_| ()).unwrap().id;
        let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
        t.core().set_core_parent(&shell, &lead);
        {
            let mut core = t.core();
            let grants = core.entries[&lead].meta.effective_grants.clone();
            let meta = &mut core.entries.get_mut(&shell).unwrap().meta;
            (meta.no_mcp, meta.read_only) = (true, true);
            (meta.machine_access, meta.effective_grants) = (limit, grants);
        }
        t.closes_in_the_window(&shell);
        let next = t.again_in_the_window(&shell, None, ended).unwrap();
        let grants = next.effective_grants.as_ref().unwrap();
        assert_eq!(grants.native_mcp, crate::api::NativeMcp::Off, "{ended}");
        assert_eq!((next.no_mcp, next.read_only), (true, true), "{ended}");
        assert_eq!(next.machine_access, limit, "{ended}");
    }
}

/// The shell of the user has no lead before the restart, and none after it.
#[test]
fn a_shell_of_the_user_restarts_without_a_limit() {
    let t = Tree::new();
    let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
    let next = t.restarts_in_the_window(&shell, None).unwrap();
    assert_eq!(next.parent, None);
    t.exactly(&t.worker(&next.id, "auto"), Auto);
}

/// What another Mac and the read-only mark allow stays, and the core writes the sandbox itself.
#[test]
fn a_read_only_codex_session_of_another_mac_restarts() {
    let t = Tree::new();
    let limit = Some(crate::machines::MachineAccess::ApprovalRequired);
    let start = StartSession {
        kind: AgentKind::Codex,
        ..claude_start(&t.project, &[crate::api::READ_ONLY_ARG])
    };
    let old = || {
        let id = t.start(None, start.clone(), |_| ()).unwrap().id;
        t.core().entries.get_mut(&id).unwrap().meta.machine_access = limit;
        id
    };
    both_ways(&t, old, |next| {
        assert_eq!(next.machine_access, limit);
        let argv = t.argv(&next.id);
        assert_eq!(crate::codex_sandbox::stated(&argv), Some(true), "{argv:?}");
    });
}

/// Its conversation goes on, and then again: the second restart has only the mark of the first one.
#[test]
fn a_read_only_codex_session_goes_on_read_only() {
    for args in [
        &["--sandbox", "read-only"][..],
        &[crate::api::READ_ONLY_ARG],
    ] {
        let t = Tree::new();
        let start = StartSession {
            kind: AgentKind::Codex,
            ..claude_start(&t.project, args)
        };
        let mut id = t.start(None, start, |_| ()).unwrap().id;
        for _ in 0..2 {
            t.talks(&id);
            id = t.restarts_in_the_window(&id, Some(TALK)).unwrap().id;
            let argv = t.argv(&id);
            assert_eq!(crate::codex_sandbox::stated(&argv), Some(true), "{argv:?}");
        }
    }
}

/// The user closed the ended session a moment ago, and its row waits for an Undo.
#[test]
fn a_session_that_goes_on_in_its_undo_time_keeps_what_held_it_back() {
    let t = Tree::new();
    let limit = Some(crate::machines::MachineAccess::ApprovalRequired);
    let old = t.lead("manual");
    t.stops(&old);
    {
        let mut core = t.core();
        let meta = &mut core.entries.get_mut(&old).unwrap().meta;
        meta.agent_session_id = Some(TALK.into());
        (meta.read_only, meta.no_mcp, meta.machine_access) = (true, true, limit);
    }
    t.closes_in_the_window(&old);
    let core = t.core();
    assert!(!core.entries.contains_key(&old));
    let start = StartSession {
        resume: Some(TALK.into()),
        ..claude_start(&t.project, &[])
    };
    let mut launch = core.launch(start).owner_start();
    launch.again(&core, &old, true);
    assert!(launch.read_only && launch.no_mcp);
    assert_eq!(launch.inherited_machine_cap, limit);
}

// The other ways back.

/// The worker started in Auto, and the user put it in Manual before its agent stopped by itself.
#[test]
fn a_worker_that_a_problem_card_restarts_keeps_its_lower_mode() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&worker, Some("manual"));
    let next = t.fixed_by_its_card(&worker).unwrap();
    t.at_most(&next.id, Ask);
}

/// The user resumes a worker that had ended, in the tab, in History or with Reopen.
#[test]
fn an_ended_worker_that_goes_on_keeps_its_lower_mode() {
    for talk in [None, Some(TALK)] {
        let t = Tree::new();
        let lead = t.lead("auto");
        let worker = t.codex_worker(&lead);
        t.talks(&worker);
        t.end(&worker);
        let next = t.again_in_the_window(&worker, talk, true).unwrap();
        t.at_most(&next.id, Ask);
    }
}

#[test]
fn a_codex_session_of_the_user_that_restarts_with_its_conversation_keeps_its_mode() {
    let t = Tree::new();
    let ask = crate::agent_permission::internal_codex_mode(&[]);
    let ask: Vec<&str> = ask.iter().map(String::as_str).collect();
    let start = StartSession {
        kind: AgentKind::Codex,
        ..claude_start(&t.project, &ask)
    };
    let own = t.start(None, start, |_| ()).unwrap().id;
    t.talks(&own);
    let next = t.restarts_in_the_window(&own, Some(TALK)).unwrap();
    t.at_most(&next.id, Ask);
}

#[test]
fn a_session_that_restarts_in_full_access_stays_there_until_the_setting_is_lower() {
    let t = Tree::new();
    let own = t.lead("bypassPermissions");
    let next = t.restarts_in_the_window(&own, None).unwrap();
    t.exactly(&next.id, FullAccess);
    let setting = |mode| {
        let mut core = t.core();
        core.set_agent_permission(AgentKind::Claude, mode, None)
            .unwrap();
    };
    setting(Ask);
    let low = t.restarts_in_the_window(&next.id, None).unwrap();
    t.at_most(&low.id, Ask);
    // The setting goes up again, and the session does not.
    setting(FullAccess);
    let last = t.restarts_in_the_window(&low.id, None).unwrap();
    t.at_most(&last.id, Ask);
}

/// Nobody knows which mode the session had: Auto, or the lower one of its lead and of the setting.
#[test]
fn a_restart_from_a_mode_that_is_not_known_is_at_most_in_auto() {
    let t = Tree::new();
    let lead = t.lead("bypassPermissions");
    let worker = t.codex_worker(&lead);
    {
        let mut core = t.core();
        let meta = &mut core.entries.get_mut(&worker).unwrap().meta;
        (meta.start_mode, meta.ran_mode) = (None, None);
    }
    let next = t.restarts_in_the_window(&worker, None).unwrap();
    t.at_most(&next.id, Auto);
}

/// An id that is made up, one of another agent, and one that still runs: the start gets no lead from them, and no mode.
#[test]
fn a_start_in_the_place_of_a_session_that_does_not_fit_is_only_lowered() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let (other, live) = (t.codex_worker(&lead), t.worker(&lead, "auto"));
    t.end(&other);
    for id in ["nobody", other.as_str(), live.as_str()] {
        let start = serde_json::json!({
            "kind": "claude", "project": t.project, "args": [], "model": null, "effort": null, "resume": null,
        });
        let next = session_in(t.window(serde_json::json!({
            "id": 1, "request": { "op": "start", "session": start }, "replaces": [id, false],
        })));
        let next = next.unwrap();
        t.at_most(&next.id, Ask);
        assert_eq!(next.parent, None, "{id}");
    }
    assert_eq!(t.core().entries[&live].meta.parent, Some(lead));
}

/// The setting is Full access. A session of the user that had ended starts again in the setting, but only that session.
#[test]
fn an_ended_session_of_the_user_that_does_not_fit_gives_ask() {
    let t = Tree::new();
    let codex = StartSession {
        kind: AgentKind::Codex,
        ..claude_start(&t.project, &[])
    };
    let other = t.start(None, codex, |_| ()).unwrap().id;
    t.end(&other);
    let live = t.lead("auto");
    let core = t.core();
    for id in ["nobody", other.as_str(), live.as_str()] {
        let mut launch = core.launch(claude_start(&t.project, &[])).owner_start();
        launch.again(&core, id, true);
        assert_eq!(launch.limit.cap, Ask, "{id}");
        assert_eq!(launch.limit.follows, None, "{id}");
    }
}

/// The start names the worker, but it is for another folder, another project or another ACP agent.
#[test]
fn a_start_somewhere_else_does_not_take_the_place_of_the_worker() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let (worker, codex) = (t.worker(&lead, "auto"), t.codex_worker(&lead));
    let acp = t.acp_worker(&lead);
    t.talks(&codex);
    let elsewhere = t.home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    for id in [&worker, &codex, &acp] {
        t.closes_in_the_window(id);
        let mut core = t.core();
        core.entries.get_mut(id).unwrap().meta.start_mode = Some(Auto);
    }
    let plain = claude_start(&t.project, &[]);
    let worktree = StartSession {
        worktree: true,
        ..plain.clone()
    };
    let agent = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["another"])
    };
    let project = StartSession {
        kind: AgentKind::Codex,
        resume: Some(TALK.into()),
        ..claude_start(&elsewhere, &[])
    };
    let acp_talk = t.core().entries[&acp].meta.agent_session_id.clone();
    let acp_project = StartSession {
        kind: AgentKind::Acp,
        resume: acp_talk,
        ..claude_start(&elsewhere, &["fake"])
    };
    let starts = [
        ("ACP project", &acp, acp_project, None),
        ("folder", &worker, plain, Some(elsewhere)),
        ("worktree", &worker, worktree, None),
        ("agent", &acp, agent, None),
        ("project", &codex, project, None),
    ];
    for (case, old, start, folder) in starts {
        let core = t.core();
        let mut launch = core.launch(start).owner_start().with_folder(folder);
        launch.again(&core, old, false);
        assert_eq!(launch.limit.cap, Ask, "{case}");
        assert_eq!(launch.limit.follows, None, "{case}");
    }
}

/// New sessions of this agent start in Auto. A mode that is not known counts as Ask here.
#[test]
fn an_acp_worker_that_restarts_in_the_window_keeps_its_lower_mode() {
    for mode in [Some(Ask), None] {
        let t = Tree::new();
        t.core()
            .set_agent_permission(AgentKind::Acp, Auto, Some("fake"))
            .unwrap();
        let lead = t.lead("auto");
        let worker = t.acp_worker(&lead);
        t.closes_in_the_window(&worker); // a running agent reports its mode again
        let talk = {
            let mut core = t.core();
            let meta = &mut core.entries.get_mut(&worker).unwrap().meta;
            (meta.start_mode, meta.ran_mode) = (mode, None);
            meta.agent_session_id.clone()
        };
        let next = t.again_in_the_window(&worker, talk.as_deref(), false);
        let next = next.unwrap();
        // The row says Ask until the agent reports; this is the mode that the core sets in it.
        let ran = t.core().entries[&next.id].meta.ran_mode.clone();
        let ran = ran.expect("a mode of the core");
        let ran = crate::caps::canonical::from_native(AgentKind::Acp, &ran);
        assert_eq!(ran.map(crate::caps::canonical::to_choice), Some(Ask));
    }
}
