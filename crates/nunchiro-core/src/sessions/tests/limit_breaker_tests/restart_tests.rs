//! Restart in the window: it closes the session and starts one in its place. The new session has no higher mode than the
//! one before it.
use super::super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
use super::*;
mod acp_tests;
mod failed_start_tests;

const TALK: &str = "11111111-2222-4333-8444-555555555555";

impl Tree {
    /// One frame of the window.
    fn window(&self, frame: serde_json::Value) -> Response {
        let out = crate::http::tests::window_answer(&self.core, &self.home, frame);
        serde_json::from_value(out["response"].clone()).unwrap()
    }
    /// The start that the window sends for the session `id`, whose place the new one takes. `talk` is the conversation
    /// that goes on; before the first answer there is none.
    pub(super) fn again_in_the_window(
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
    pub(super) fn restarts_in_the_window(
        &self,
        id: &str,
        talk: Option<&str>,
    ) -> Result<Session, String> {
        self.closes_in_the_window(id);
        self.again_in_the_window(id, talk, false)
    }
    pub(super) fn closes_in_the_window(&self, id: &str) {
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

/// The setting of Codex is Auto. The worker runs in Ask by the words of its lead, or by a sandbox of its own.
#[test]
fn a_codex_worker_in_ask_does_not_start_again_in_auto() {
    let t = Tree::new();
    let kind = AgentKind::Codex;
    t.core().set_agent_permission(kind, Auto, None).unwrap();
    let lead = t.lead("auto");
    let worker = t.codex_worker(&lead);
    let next = t.restarts_in_the_window(&worker, None).unwrap();
    t.at_most(&next.id, Ask);
    let start = StartSession {
        kind,
        ..claude_start(&t.project, &["-s", "read-only"])
    };
    let worker = t.start(Some(&lead), start, |_| ()).unwrap().id;
    t.at_most(&worker, Ask);
    t.end(&worker);
    let next = t.again_in_the_window(&worker, None, true).unwrap();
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

/// The browser and the Mac apps that a worker may use, at its first start and after a restart before its first answer.
fn keeps_its_reach(t: &Tree, lead: &str) {
    let args = ["--permission-mode", "manual", crate::api::NO_MCP_ARG];
    let old = || t.child(lead, &args).unwrap().id;
    let first = old();
    let had = t.core().entries[&first].meta.reach;
    let had = had.expect("the limit of the lead");
    assert!(!had.hands);
    both_ways(t, old, |next| assert_eq!(next.reach, Some(had)));
}

/// The lead has the browser without the logins of the user.
#[test]
fn a_worker_restarts_with_the_browser_limit_of_its_lead() {
    let t = Tree::new();
    let lead = t.lead("manual");
    {
        let mut core = t.core();
        let on = serde_json::json!("on");
        core.settings
            .features
            .insert(crate::caps::REACH_KEY.into(), on);
        core.entries.get_mut(&lead).unwrap().meta.reach = Some(crate::caps::Reach {
            web: crate::caps::WebReach::Sealed,
            ..Default::default()
        });
    }
    keeps_its_reach(&t, &lead);
}

/// The agents that start in a shell have its limit.
#[test]
fn a_shell_of_a_lead_restarts_with_its_browser_limit() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
    t.core().set_core_parent(&shell, &lead);
    let sealed = Some(crate::caps::Reach {
        web: crate::caps::WebReach::Sealed,
        ..Default::default()
    });
    t.core().entries.get_mut(&shell).unwrap().meta.reach = sealed;
    let next = t.restarts_in_the_window(&shell, None).unwrap();
    assert_eq!(next.reach, sealed);
}

/// A lead whose bot may use no browser. The limits of a bot count with the setting for reach off too.
fn lead_bot_without_a_browser(t: &Tree) -> String {
    let mate = crate::team::Teammate {
        id: String::new(),
        name: "Quiet".into(),
        job: "reads".into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: Some(t.project.clone()),
        lead: false,
        level: None,
        level_max: None,
        next_level: None,
        agent: None,
    };
    let bot = crate::team::Team::open(&t.home).save(None, mate).unwrap();
    let bot = bot.into_iter().find(|b| b.name == "Quiet").unwrap().id;
    crate::team::reach::save(&t.home, &bot, Default::default()).unwrap();
    let lead = t.lead("manual");
    t.core().entries.get_mut(&lead).unwrap().meta.teammate = Some(bot);
    lead
}

#[test]
fn a_worker_of_a_bot_restarts_with_the_browser_limit_of_the_bot() {
    let t = Tree::new();
    let lead = lead_bot_without_a_browser(&t);
    keeps_its_reach(&t, &lead);
}

#[test]
fn a_worker_of_a_bot_that_a_problem_card_restarts_keeps_its_browser_limit() {
    let t = Tree::new();
    let lead = lead_bot_without_a_browser(&t);
    let args = ["--permission-mode", "manual", crate::api::NO_MCP_ARG];
    let worker = t.child(&lead, &args).unwrap().id;
    let had = t.core().entries[&worker].meta.reach;
    assert!(had.is_some());
    let next = t.fixed_by_its_card(&worker).unwrap();
    assert_eq!(next.reach, had);
}

/// A worker whose row has this browser limit.
fn with_reach(t: &Tree, web: crate::caps::WebReach) -> String {
    let lead = t.lead("manual");
    let id = t.worker(&lead, "manual");
    let reach = crate::caps::Reach {
        web,
        ..Default::default()
    };
    t.core().entries.get_mut(&id).unwrap().meta.reach = Some(reach);
    id
}

/// The user changes a setting.
fn feature(t: &Tree, key: &str, value: &str) {
    let value = serde_json::json!(value);
    t.core().settings.features.insert(key.into(), value);
}

fn web_of(row: &Session) -> Option<crate::caps::WebReach> {
    row.reach.map(|reach| reach.web)
}

fn add_private_server(t: &Tree) {
    let server = r#"{"mcpServers":{"gmail":{"command":"/bin/true"}}}"#;
    fs::write(t.project.join(".mcp.json"), server).unwrap();
}

/// The limit stays when the user turned the setting off since, and no server that was there before stops the restart.
#[test]
fn a_restart_keeps_the_browser_limit_when_the_setting_is_off_now() {
    let t = Tree::new();
    let sealed = crate::caps::WebReach::Sealed;
    both_ways(
        &t,
        || with_reach(&t, sealed),
        |next| assert_eq!(web_of(next), Some(sealed)),
    );
}

/// A switch of the model or of fast mode starts the same conversation again.
#[test]
fn a_switch_keeps_the_browser_limit_when_the_setting_is_off_now() {
    let t = Tree::new();
    let sealed = crate::caps::WebReach::Sealed;
    let old = with_reach(&t, sealed);
    t.shows(&old, Some("manual"));
    let next = t.restart(&old).unwrap();
    assert_eq!(web_of(&next), Some(sealed));
}

/// Without a record and with the setting off nothing limits the browser, also not for a worker.
#[test]
fn a_worker_without_a_browser_limit_restarts_without_one() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let old = || t.worker(&lead, "manual");
    both_ways(&t, old, |next| assert_eq!(next.reach, None));
}

/// The worker started while the setting for reach was off, so its row says nothing. With the setting on it may use no
/// browser, and a restart does not change that.
#[test]
fn a_worker_without_a_recorded_reach_restarts_without_a_browser() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let args = ["--permission-mode", "manual", crate::api::NO_MCP_ARG];
    let old = || t.child(&lead, &args).unwrap();
    let (running, ended) = (old(), old());
    assert_eq!((running.reach, ended.reach), (None, None));
    feature(&t, crate::caps::REACH_KEY, "on");
    assert!(t.core().check_browser_reach(&running.id).is_err());
    t.end(&ended.id);
    let next = [
        t.restarts_in_the_window(&running.id, None),
        t.again_in_the_window(&ended.id, None, true),
    ];
    for next in next {
        let next = next.unwrap();
        assert_eq!(web_of(&next), Some(crate::caps::WebReach::None));
        assert!(t.core().check_browser_reach(&next.id).is_err());
    }
}

/// The same when the user turns the setting on while the restart is prepared.
#[test]
fn a_worker_without_a_recorded_reach_gets_no_browser_from_a_setting_that_comes_late() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let args = ["--permission-mode", "manual", crate::api::NO_MCP_ARG];
    let old = t.child(&lead, &args).unwrap();
    assert_eq!(old.reach, None);
    t.closes_in_the_window(&old.id);
    let core = t.core.clone();
    IN_PREPARE.set(Some(Box::new(move || {
        let on = serde_json::json!("on");
        let features = &mut core.lock().unwrap().settings.features;
        features.insert(crate::caps::REACH_KEY.into(), on);
    })));
    let next = t.again_in_the_window(&old.id, None, false).unwrap();
    assert_eq!(web_of(&next), Some(crate::caps::WebReach::None));
    assert!(t.core().check_browser_reach(&next.id).is_err());
}

/// The core stops after the first save of the new session. Its row has the limit of the bot from that save on.
#[test]
fn a_restart_that_the_core_does_not_finish_keeps_the_browser_limit() {
    let none = crate::caps::Reach::default();
    let t = Tree::new();
    let old = seat_without_servers(&t, "bot");
    t.core().entries.get_mut(&old).unwrap().meta.reach = Some(none);
    t.closes_in_the_window(&old);
    let held = |row: &serde_json::Value| row["lineage"]["held"] == true;
    let starts = || t.again_in_the_window(&old, None, false).unwrap();
    let (first, next) = first_save(held, starts);
    t.reopen(|home| fs::write(home.join("sessions.json"), first).unwrap());
    assert!(t.core().check_browser_reach(&next.id).is_err());
    let last = t.again_in_the_window(&next.id, None, true).unwrap();
    assert_eq!(web_of(&last), Some(none.web));
}

/// The rows as the first save during `starts` with a row that `fits` wrote them, and what `starts` gives.
fn first_save<T>(fits: fn(&serde_json::Value) -> bool, starts: impl FnOnce() -> T) -> (Vec<u8>, T) {
    let first = std::rc::Rc::new(std::cell::OnceCell::new());
    let seen = first.clone();
    crate::sessions::persist::AFTER_SAVE.set(Some(Box::new(move |home| {
        let bytes = fs::read(home.join("sessions.json")).unwrap();
        let rows: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        if rows["sessions"].as_array().unwrap().iter().any(fits) {
            let _ = seen.set(bytes);
        }
    })));
    let started = starts();
    crate::sessions::persist::AFTER_SAVE.set(None);
    let first = first.get().expect("a save with the new session");
    (first.clone(), started)
}

/// Nothing limits a session of the user, so the next one gets the browser that a new session gets now: after the user
/// turned the logins on for agents, and after a private server was added.
#[test]
fn a_session_of_the_user_restarts_with_the_browser_of_a_new_one() {
    let logins = |t: &Tree| feature(t, crate::browser::AGENT_DEFAULT_KEY, "built-in");
    let changes: [&dyn Fn(&Tree); 2] = [&logins, &add_private_server];
    for (case, change) in changes.iter().enumerate() {
        for ended in [false, true] {
            let t = Tree::new();
            feature(&t, crate::caps::REACH_KEY, "on");
            let sealed = crate::browser::AGENT_DEFAULT_SEALED;
            feature(&t, crate::browser::AGENT_DEFAULT_KEY, sealed);
            let old = t.lead("manual");
            let had = t.core().entries[&old].meta.reach;
            change(&t);
            let new = t.lead("manual");
            let new = t.core().entries[&new].meta.reach;
            assert_ne!(new, had, "{case}");
            t.closes_in_the_window(&old);
            let next = t.again_in_the_window(&old, None, ended).unwrap();
            assert_eq!(next.reach, new, "{case} {ended}");
        }
    }
}

/// The new session is not the bot, so the browser profile of the bot is not for it.
#[test]
fn a_restart_takes_no_browser_profile_of_a_bot() {
    let t = Tree::new();
    let profile = crate::caps::ProfileKey::from_id("errand");
    let none = Some(crate::caps::WebReach::None);
    let old = || bot_with_browser(&t, profile, Some(1));
    both_ways(&t, old, |next| assert_eq!(web_of(next), none));
}

/// The core stops after the first save of a bot with a browser profile of its own. That save has the mark of the profile.
#[test]
fn a_restart_takes_no_browser_profile_of_a_bot_whose_start_did_not_finish() {
    let t = Tree::new();
    let home = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&home).unwrap();
    let bot = t.mate("Helper");
    has_profiles(&t, "default");
    let own = serde_json::json!({ (bot.clone()): { "profile_id": "errand", "epoch": 1 } });
    let key = crate::browser::BOT_PROFILES_KEY.to_string();
    t.core().settings.features.insert(key, own);
    let of_bot = |row: &serde_json::Value| row["teammate"].is_string();
    let (first, old) = first_save(of_bot, || starts_as(&t, &bot, &home));
    let errand = crate::caps::ProfileKey::from_id("errand");
    let errand = Some(crate::caps::WebReach::Named(errand));
    assert_eq!((web_of(&old), old.browser_epoch), (errand, Some(1)));
    t.reopen(|home| fs::write(home.join("sessions.json"), first).unwrap());
    let next = t.again_in_the_window(&old.id, None, true).unwrap();
    assert_eq!(next.teammate, None);
    assert_eq!(web_of(&next), Some(crate::caps::WebReach::None));
}

/// The user chose a browser profile for all sessions. A bot without one of its own has it, and it is not the bot's.
#[test]
fn a_restart_in_the_place_of_a_bot_keeps_the_profile_that_the_user_chose() {
    let t = Tree::new();
    let bot = t.mate("Helper");
    has_profiles(&t, "work");
    let work = crate::caps::ProfileKey::from_id("work");
    let work = Some(crate::caps::WebReach::Named(work));
    let old = || {
        let old = starts_as(&t, &bot, &t.project);
        assert_eq!((web_of(&old), old.browser_epoch), (work, None));
        old.id
    };
    both_ways(&t, old, |next| assert_eq!(web_of(next), work));
}

/// Reach is on, and the user has two browser profiles. `default` is the one of a session without a choice.
fn has_profiles(t: &Tree, default: &str) {
    let row = |id: &str| serde_json::json!({ "id": id, "name": id, "hosts": ["example.com"] });
    let profiles = serde_json::json!({ "default": default, "list": [row("work"), row("errand")] });
    feature(t, crate::caps::REACH_KEY, "on");
    let sealed = crate::browser::AGENT_DEFAULT_SEALED;
    feature(t, crate::browser::AGENT_DEFAULT_KEY, sealed);
    let key = crate::browser::PROFILES_KEY.to_string();
    t.core().settings.features.insert(key, profiles);
}

/// The bot `bot` starts in `folder`.
fn starts_as(t: &Tree, bot: &str, folder: &Path) -> Session {
    let launch = t.core().launch(claude_start(folder, &[])).owner_start();
    let mut launch = launch.for_teammate(bot).prepare().unwrap();
    let session = t.core().start(&launch).unwrap();
    launch.committed = true;
    session
}

/// The shared browser is of the user, not of the bot.
#[test]
fn a_restart_in_the_place_of_a_bot_keeps_the_shared_browser() {
    let t = Tree::new();
    let shared = crate::caps::shared_store_key();
    let web = Some(crate::caps::WebReach::Named(shared));
    let old = || bot_with_browser(&t, shared, None);
    both_ways(&t, old, |next| assert_eq!(web_of(next), web));
}

fn bot_with_browser(t: &Tree, profile: crate::caps::ProfileKey, epoch: Option<u64>) -> String {
    let id = t.lead("manual");
    let mut core = t.core();
    let meta = &mut core.entries.get_mut(&id).unwrap().meta;
    meta.teammate = Some("bot".into());
    meta.reach = Some(crate::caps::Reach {
        web: crate::caps::WebReach::Named(profile),
        ..Default::default()
    });
    meta.browser_epoch = epoch;
    id
}

/// A private server was added since: as for a resume, the start is refused, and the session before it stays in the list.
#[test]
fn a_restart_that_the_browser_limit_refuses_keeps_the_old_session() {
    let t = Tree::new();
    let sealed = crate::caps::WebReach::Sealed;
    let (running, ended) = (with_reach(&t, sealed), with_reach(&t, sealed));
    t.stops(&ended);
    add_private_server(&t);
    feature(&t, crate::caps::REACH_KEY, "on");
    let refused = [
        t.again_in_the_window(&ended, None, true),
        t.restarts_in_the_window(&running, None),
    ];
    for (old, refused) in [&ended, &running].into_iter().zip(refused) {
        let why = refused.unwrap_err();
        assert!(why.starts_with("caps_escalation_denied: "), "{why}");
        assert!(why.contains("; private source: "), "{why}");
        assert!(t.core().entries.contains_key(old));
    }
}

/// The lead ends while its worker in the Home folder is prepared, so the row names no parent. The lead still limits it.
#[test]
fn a_worker_whose_lead_ended_restarts_without_a_new_server() {
    let t = Tree::new();
    let home = crate::team::Team::open(&t.home).home();
    fs::create_dir_all(&home).unwrap();
    let start = || claude_start(&home, &[]);
    let old = || {
        let lead = t.lead("manual");
        let mut launch = t.core().launch(start()).owner_start();
        launch.limit.lead(&t.core(), Some(&lead));
        let mut launch = launch.prepare().unwrap();
        t.end(&lead);
        let worker = t.core().start(&launch).unwrap();
        launch.committed = true;
        assert!(worker.home_lock);
        assert_eq!(
            (&worker.parent, &worker.lineage.under),
            (&None, &Some(lead))
        );
        worker
    };
    let servers = |row: &Session| row.effective_grants.clone().unwrap().mcp_servers;
    let (running, ended) = (old(), old());
    assert!(servers(&running).is_empty() && servers(&ended).is_empty());
    crate::extensions::mcp_add_scoped(&t.home, "diary", &["/bin/true".into()], None, true).unwrap();
    t.end(&ended.id);
    let next = [
        t.restarts_in_the_window(&running.id, None).unwrap(),
        t.again_in_the_window(&ended.id, None, true).unwrap(),
    ];
    for next in next {
        assert!(servers(&next).is_empty(), "{:?}", servers(&next));
    }
    // A new session of the user has it.
    let new = t.start(None, start(), |_| ()).unwrap();
    assert_eq!(servers(&new), ["diary"]);
}

/// A session of the bot `bot`, which ran without the MCP servers of the user.
fn seat_without_servers(t: &Tree, bot: &str) -> String {
    let id = t.lead("manual");
    let mut core = t.core();
    let meta = &mut core.entries.get_mut(&id).unwrap().meta;
    meta.teammate = Some(bot.into());
    meta.effective_grants.as_mut().unwrap().native_mcp = crate::api::NativeMcp::Off;
    id
}

fn runs_without_servers(t: &Tree, next: &Session) {
    let grants = next.effective_grants.as_ref().unwrap();
    assert_eq!(grants.native_mcp, crate::api::NativeMcp::Off);
    let argv = t.argv(&next.id);
    assert!(argv.iter().any(|a| a == "--strict-mcp-config"), "{argv:?}");
}

/// A new conversation is not the bot, but it gets no more than the bot.
#[test]
fn a_session_of_a_bot_restarts_with_the_grants_of_the_bot_at_most() {
    let t = Tree::new();
    let old = || seat_without_servers(&t, "bot");
    both_ways(&t, old, |next| runs_without_servers(&t, next));
}

/// The first restart is not the bot and has no lead. The second one has only the row of the first, also after the user
/// quit Nunchiro and opened it again.
#[test]
fn the_grants_of_a_bot_limit_the_second_restart_too() {
    let none = crate::caps::Reach::default();
    for quits in [false, true] {
        let t = Tree::new();
        let old = seat_without_servers(&t, "bot");
        t.core().entries.get_mut(&old).unwrap().meta.reach = Some(none);
        let next = t.restarts_in_the_window(&old, None).unwrap();
        runs_without_servers(&t, &next);
        let last = if quits {
            t.reopen(|_| ());
            t.again_in_the_window(&next.id, None, true)
        } else {
            t.restarts_in_the_window(&next.id, None)
        };
        let last = last.unwrap();
        runs_without_servers(&t, &last);
        assert_eq!(web_of(&last), Some(none.web));
    }
}

/// The row of a session that goes on for a bot, but is not the bot, names the bot and no lead.
#[test]
fn a_session_that_goes_on_for_a_bot_keeps_its_limits_at_the_second_restart() {
    let t = Tree::new();
    let old = seat_without_servers(&t, "bot");
    {
        let mut core = t.core();
        let meta = &mut core.entries.get_mut(&old).unwrap().meta;
        (meta.teammate, meta.grants_bot) = (None, Some("bot".into()));
    }
    let next = t.restarts_in_the_window(&old, None).unwrap();
    runs_without_servers(&t, &next);
    let last = t.restarts_in_the_window(&next.id, None).unwrap();
    runs_without_servers(&t, &last);
}

/// The bot itself goes on in its conversation: what the user allows it now counts, and not what its last run had.
#[test]
fn a_bot_that_goes_on_in_its_own_seat_has_its_grants_of_now() {
    let t = Tree::new();
    let bot = t.mate("Helper");
    let old = seat_without_servers(&t, &bot);
    let talk = t.core().entries[&old].meta.agent_session_id.clone();
    let next = t.restarts_in_the_window(&old, talk.as_deref()).unwrap();
    assert_eq!(next.teammate, Some(bot));
    let grants = next.effective_grants.unwrap();
    assert_eq!(grants.native_mcp, crate::api::NativeMcp::Inherit);
}

/// The hand-off gives the new session what the one before it had. That is no limit: both are sessions of the user.
#[test]
fn a_session_of_the_user_that_was_handed_over_gets_a_new_server_at_its_restart() {
    for ended in [false, true] {
        let t = Tree::new();
        let old = t.lead("manual");
        let none = (None, None);
        let handed = handoff_send(&t.core, None, &old, AgentKind::Codex, None, "go on", none);
        let codex = session_in(handed).unwrap();
        assert_eq!(codex.kind, AgentKind::Codex);
        crate::extensions::mcp_add(&t.home, "context7", &["/bin/true".into()], None).unwrap();
        t.closes_in_the_window(&codex.id);
        let next = t.again_in_the_window(&codex.id, None, ended).unwrap();
        assert_eq!(next.effective_grants.unwrap().mcp_servers, ["context7"]);
    }
}

/// "Add and restart session": the row says which servers the session of the user had, and that is no limit for the next.
#[test]
fn a_session_of_the_user_gets_the_server_that_was_added_before_its_restart() {
    for (talks, ended) in [(false, false), (false, true), (true, false), (true, true)] {
        let t = Tree::new();
        let mut id = t.lead("manual");
        let mut servers = vec![];
        // The second time the row is that of a restart.
        for name in ["context7", "playwright"] {
            let had = t.core().entries[&id].meta.clone();
            assert_eq!(had.effective_grants.unwrap().mcp_servers, servers);
            crate::extensions::mcp_add(&t.home, name, &["/bin/true".into()], None).unwrap();
            servers.push(name.to_string());
            let talk = had.agent_session_id.filter(|_| talks);
            t.closes_in_the_window(&id);
            let next = t.again_in_the_window(&id, talk.as_deref(), ended);
            id = next.unwrap().id;
            let argv = t.argv(&id);
            assert!(argv.iter().any(|a| a.contains(name)), "{argv:?}");
        }
        let grants = t.core().entries[&id].meta.effective_grants.clone();
        assert_eq!(grants.unwrap().mcp_servers, servers);
    }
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

/// The user starts an ended session of its own again, with its conversation and before its first answer. The setting is
/// Full access.
#[test]
fn an_ended_session_of_the_user_goes_on_at_most_in_its_mode() {
    for kind in RULED {
        for talk in [None, Some(TALK)] {
            for (old, want) in [(Some(Ask), Ask), (Some(Auto), Auto), (None, Auto)] {
                let t = Tree::new();
                t.core()
                    .set_agent_permission(kind, FullAccess, None)
                    .unwrap();
                let start = StartSession {
                    kind,
                    ..claude_start(&t.project, &[])
                };
                let own = t.start(None, start, |_| ()).unwrap().id;
                t.talks(&own);
                t.end(&own);
                {
                    let mut core = t.core();
                    let meta = &mut core.entries.get_mut(&own).unwrap().meta;
                    (meta.start_mode, meta.ran_mode) = (old, None);
                }
                let next = t.again_in_the_window(&own, talk, true).unwrap();
                t.at_most(&next.id, want);
                assert_eq!(next.parent, None, "{kind:?}, {talk:?}, {old:?}");
            }
        }
    }
}

/// An ended Home seat starts again in its own setting. In Full access too its agent runs in Accept edits, and a restart of
/// a seat that runs does not pass that.
#[test]
fn a_home_seat_of_the_user_comes_back_as_before() {
    for mode in ["ask", "accept-edits", "full-access", "full-access-shell"] {
        let t = Tree::new();
        let home = crate::team::Team::open(&t.home).home();
        fs::create_dir_all(&home).unwrap();
        let key = crate::home_lock::MODE_KEY.to_string();
        t.core().settings.features.insert(key, mode.into());
        let start = || t.start(None, claude_start(&home, &[]), |_| ()).unwrap();
        let check = |case: &str, row: &Session, mode: &str| {
            assert_eq!(row.home_mode.as_deref(), Some(mode), "{case}");
        };
        let runs = if mode == "ask" { "ask" } else { "accept-edits" };
        for (case, resumes, ended) in [
            ("a restart before the first answer", false, false),
            ("a restart with the conversation", true, false),
            ("an ended seat without an answer", false, true),
            ("an ended seat with its conversation", true, true),
        ] {
            let old = start();
            check("a first start", &old, mode);
            let talk = old.agent_session_id.clone().filter(|_| resumes);
            assert_eq!(talk.is_some(), resumes);
            match ended {
                true => t.end(&old.id),
                false => t.closes_in_the_window(&old.id),
            }
            let next = t.again_in_the_window(&old.id, talk.as_deref(), ended);
            check(case, &next.unwrap(), if ended { mode } else { runs });
        }
    }
}

/// A session ran in Full access and ended, by the setting or by a word of the user at its start. Then the setting goes
/// down: no way back starts it above that setting. A card that repeats typed words has a test of its own.
#[test]
fn an_ended_session_of_the_user_comes_back_below_a_setting_that_went_down() {
    let bypass = "--dangerously-bypass-approvals-and-sandbox";
    for (kind, word) in [
        (AgentKind::Claude, "--dangerously-skip-permissions"),
        (AgentKind::Codex, bypass),
    ] {
        if !RULED.contains(&kind) {
            continue;
        }
        for (named, talk, card) in [
            (false, false, false),
            (false, true, false),
            (false, false, true),
            (false, true, true),
            (true, false, false),
            (true, true, false),
        ] {
            for setting in [Ask, Auto] {
                let case = format!("{kind:?}, {named}, {talk}, {card}, {setting:?}");
                let t = Tree::new();
                let set = |mode| t.core().set_agent_permission(kind, mode, None).unwrap();
                set(FullAccess);
                let args = if named { vec![word] } else { vec![] };
                let start = StartSession {
                    kind,
                    ..claude_start(&t.project, &args)
                };
                let own = t.start(None, start, |_| ()).unwrap().id;
                t.exactly(&own, FullAccess);
                if talk {
                    t.talks(&own);
                }
                set(setting);
                let next = if card {
                    t.fixed_by_its_card(&own)
                } else {
                    t.end(&own);
                    t.again_in_the_window(&own, talk.then_some(TALK), true)
                };
                let next = next.unwrap_or_else(|e| panic!("{case}: {e}"));
                eprintln!("{case}");
                t.at_most(&next.id, setting);
            }
        }
    }
}
