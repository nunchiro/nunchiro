//! The user hands the work of a session to one that runs already. It goes on there only when that session may do no more
//! than its giver. After the user closes that session, the same conversation goes on in the mode of the giver.
use super::super::super::acp_perm_mode_tests::{
    approve_fake_acp, logged_methods, start_acp, wait_step,
};
use super::*;
mod one_gate_tests;

const BYPASS: &str = "⏵⏵ bypass permissions on";
const DONT_ASK: &str = "⏵⏵ don't ask on";
/// The conversation of an agent that has reported it.
const TALK: &str = "0f0f0f0f-1111-4222-8333-000000000001";

impl Tree {
    /// The user starts Codex with this setting.
    fn runs_codex(&self, setting: PermissionChoice) -> String {
        let kind = AgentKind::Codex;
        self.core()
            .set_agent_permission(kind, setting, None)
            .unwrap();
        let start = StartSession {
            kind,
            ..claude_start(&self.project, &[])
        };
        self.start(None, start, |_| ()).unwrap().id
    }
    /// A Claude session of the user in Manual, and one in Full access that has ended a turn.
    fn runs_in_manual(&self) -> String {
        self.runs_in("manual", FOOTERS[2].0, Ask)
    }
    fn runs_in_full_access(&self) -> String {
        let id = self.runs_in("bypassPermissions", BYPASS, FullAccess);
        self.ends_a_turn(&id);
        id
    }
    fn ends_a_turn(&self, id: &str) {
        for works in [true, false] {
            self.core().queue.acp_turn(id, works).unwrap();
        }
    }
    /// Both sessions are in one conversation, so a hand-off from one finds the other.
    fn one_conversation(&self, a: &str, b: &str) {
        let talk = crate::store::new_id().unwrap();
        let mut core = self.core();
        for id in [a, b] {
            core.entries.get_mut(id).unwrap().meta.conversation = Some(talk.clone());
        }
    }
    /// The user hands the work of `from` to the agent of `to`.
    fn hands(&self, from: &str, to: &str) -> Result<(Session, crate::delivery::Send), String> {
        let (kind, agent) = {
            let core = self.core();
            let meta = &core.entries[to].meta;
            (meta.kind, meta.acp_agent.clone())
        };
        let none = (None, None);
        match handoff_send(
            &self.core,
            None,
            from,
            kind,
            agent.as_deref(),
            "go on",
            none,
        )? {
            Reply::Switched { session, send } => Ok((session, send)),
            other => panic!("no hand-off in {other:?}"),
        }
    }
    /// What is wrong when the core has to refuse the work of `from` for `to`, because `to` may do more.
    fn went_in(&self, from: &str, to: &str) -> Option<String> {
        match self.hands(from, to) {
            Err(why) if why.starts_with("caps_escalation_denied") => None,
            Err(why) => Some(format!("refused for another reason: {why}")),
            Ok((session, _)) if session.id == to => Some("the work went in".into()),
            Ok((session, _)) => Some(format!("it went to {}", session.id)),
        }
    }
    /// `to` is refused, the user closes it and sends again. Gives the session in which its conversation goes on.
    fn closes_and_sends_again(&self, from: &str, to: &str) -> String {
        assert_eq!(self.went_in(from, to), None);
        assert!(self.live(from) && self.live(to), "a refusal stops nobody");
        self.end(to);
        self.hands(from, to).unwrap().0.id
    }
    /// `id` writes for a task whose sessions run at most in Auto.
    fn writes_for_a_task(&self, id: &str) -> (crate::ledger::Ledger, crate::ledger::Task) {
        let ledger = crate::ledger::Ledger::open(&self.home);
        let auto = |rule: &mut crate::ledger::Place| {
            rule.seats = "auto".into();
            Ok(())
        };
        ledger.set_rule(&self.project, auto).unwrap();
        let made = ledger.make(&self.project, None, "Fix links", &[], false, 1);
        let made = made.unwrap().0.id;
        let task = ledger.attach(&made, &self.project, 2).unwrap();
        let (at, dead) = (Some(self.project.as_path()), |_: &str| false);
        let seat = ledger.seat_with_write(&task.id, id, "Builder", at, 3, &dead, true, None);
        seat.unwrap();
        (ledger, task)
    }
    /// The run `id` goes on in the conversation `talk`, at most in Manual.
    fn goes_on_in_manual(&self, id: &str, talk: &str) {
        let argv = self.argv(id);
        assert!(argv.iter().any(|word| word == talk), "{argv:?}");
        self.at_most(id, Ask);
    }
}

fn with_codex() -> Tree {
    Tree::on(Some(crate::accounts::Agent::Codex))
}

/// The core knows both modes.
#[test]
fn work_goes_on_in_a_session_that_may_do_no_more() {
    let t = with_codex();
    let codex = t.runs_codex(FullAccess);
    t.exactly(&codex, FullAccess);
    let (manual, full) = (t.runs_in_manual(), t.runs_in_full_access());
    t.one_conversation(&manual, &codex);
    assert_eq!(t.went_in(&manual, &codex), None);
    t.one_conversation(&full, &codex);
    assert_eq!(t.hands(&full, &codex).unwrap().0.id, codex);
}

/// More library skills in the session that runs are no more rights. More MCP servers or connectors are.
#[test]
fn work_goes_to_a_session_with_more_skills_but_not_with_more_rights() {
    use crate::api::{EffectiveGrants, NativeMcp};
    let t = with_codex();
    let (full, codex) = (t.runs_in_full_access(), t.runs_codex(FullAccess));
    t.one_conversation(&full, &codex);
    let grants = EffectiveGrants {
        mcp_servers: vec![],
        skills: vec![],
        native_mcp: NativeMcp::Inherit,
        home_connectors: false,
    };
    let skilled = EffectiveGrants {
        skills: vec!["inspect".into()],
        ..grants.clone()
    };
    let has = |id: &str, grants: &EffectiveGrants| {
        t.core().entries.get_mut(id).unwrap().meta.effective_grants = Some(grants.clone());
    };
    has(&full, &grants);
    for more in [
        EffectiveGrants {
            mcp_servers: vec!["mail".into()],
            ..skilled.clone()
        },
        EffectiveGrants {
            home_connectors: true,
            ..skilled.clone()
        },
    ] {
        has(&codex, &more);
        assert_eq!(t.went_in(&full, &codex), None, "{more:?}");
    }
    has(&codex, &skilled);
    let own_off = EffectiveGrants {
        native_mcp: NativeMcp::Off,
        ..grants.clone()
    };
    has(&full, &own_off);
    assert_eq!(t.went_in(&full, &codex), None, "its own MCP servers");
    has(&full, &grants);
    assert_eq!(t.hands(&full, &codex).unwrap().0.id, codex);
}

/// The giver runs in `dontAsk`, and the core never read another mode of it.
#[test]
fn work_from_dont_ask_does_not_go_to_full_access() {
    let t = with_codex();
    let codex = t.runs_codex(FullAccess);
    t.exactly(&codex, FullAccess);
    let id = t.on_own_account("dontAsk");
    draws(&t.core, &id, DONT_ASK);
    assert_eq!(READ.with_borrow(String::clone), "DontAsk");
    t.one_conversation(&id, &codex);
    assert_eq!(t.went_in(&id, &codex), None);
}

/// The footer of the giver named Full access last. Now it shows `dontAsk`, or a name that is cut.
#[test]
fn work_after_a_footer_without_a_name_does_not_go_to_full_access() {
    let mut wrong = vec![];
    for shows in [DONT_ASK, "⏵⏵ bypass"] {
        let t = with_codex();
        let codex = t.runs_codex(FullAccess);
        t.exactly(&codex, FullAccess);
        let id = t.runs_in_full_access();
        draws(&t.core, &id, shows);
        assert!(
            !READ.with_borrow(|read| read.starts_with("Known")),
            "{shows}"
        );
        t.one_conversation(&id, &codex);
        wrong.extend(t.went_in(&id, &codex).map(|why| (shows, why)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Codex runs on its own settings, and those give Full access.
#[test]
fn work_from_manual_does_not_go_to_codex_whose_own_settings_give_full_access() {
    let t = with_codex();
    let agent = crate::accounts::Agent::Codex;
    let (folder, _) = crate::accounts::folder_by_label(&t.home, agent, "plan").unwrap();
    let file = folder.join("config.toml");
    let own = "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n";
    let trust = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{own}{trust}")).unwrap();
    let codex = t.runs_codex(PermissionChoice::Own);
    let argv = t.argv(&codex);
    let named = loudest(AgentKind::Codex, &argv);
    assert_eq!(named, None, "its own settings decide: {argv:?}");
    let id = t.runs_in_manual();
    t.one_conversation(&id, &codex);
    assert_eq!(t.went_in(&id, &codex), None);
}

/// The work waits while Claude works. The mode of Claude goes up before the turn ends, and in the last case down again.
#[test]
fn work_that_waits_does_not_go_into_a_higher_mode() {
    let auto = FOOTERS[0].0;
    let cases: [&[&str]; 3] = [&[], &[BYPASS], &[BYPASS, auto]];
    for shows in cases {
        let raised = shows.last() == Some(&BYPASS);
        let t = with_codex();
        let codex = t.runs_codex(Auto);
        t.exactly(&codex, Auto);
        let id = t.runs_in_auto();
        t.one_conversation(&codex, &id);
        t.core().queue.acp_turn(&id, true).unwrap();
        let (session, send) = t.hands(&codex, &id).unwrap();
        assert_eq!((session.id, send.status.as_str()), (id.clone(), "queued"));
        for footer in shows {
            draws(&t.core, &id, footer);
            t.core().flush_delivery().unwrap();
        }
        t.core().queue.acp_turn(&id, false).unwrap();
        let mut went = false;
        for _ in 0..150 {
            let mut core = t.core();
            core.flush_delivery().unwrap();
            let entry = &core.entries[&id];
            let written = |row: &crate::delivery::Send| {
                row.id == send.id && matches!(row.status.as_str(), "attempting" | "delivered")
            };
            went = entry.meta.send_queue.iter().any(written)
                || entry.meta.send_log.iter().any(written);
            if went {
                break;
            }
            drop(core);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let mode = if raised { FullAccess } else { Auto };
        assert_eq!(t.stored(&id), Some(mode));
        assert_eq!(went, !raised, "{shows:?}");
        let core = t.core();
        let row = core.snapshot_session(&core.entries[&id].meta);
        let why = row.send_waits.get(&send.id).map(String::as_str);
        assert_eq!(
            why,
            raised.then_some("mode"),
            "the window says why it waits"
        );
    }
}

#[test]
fn claude_goes_on_in_the_mode_of_the_giver_after_a_close() {
    let t = with_codex();
    let codex = t.runs_codex(Ask);
    let id = t.runs_in_full_access();
    let talk = t.core().entries[&id].meta.agent_session_id.clone().unwrap();
    t.one_conversation(&codex, &id);
    let next = t.closes_and_sends_again(&codex, &id);
    t.goes_on_in_manual(&next, &talk);
}

#[test]
fn codex_goes_on_in_the_mode_of_the_giver_after_a_close() {
    let t = with_codex();
    let codex = t.runs_codex(FullAccess);
    t.exactly(&codex, FullAccess);
    let id = t.runs_in_manual();
    reports_its_talk(&t, &codex);
    t.one_conversation(&id, &codex);
    let next = t.closes_and_sends_again(&id, &codex);
    t.goes_on_in_manual(&next, TALK);
}

fn reports_its_talk(t: &Tree, codex: &str) {
    let mut core = t.core();
    let meta = &mut core.entries.get_mut(codex).unwrap().meta;
    meta.agent_session_id = Some(TALK.into());
}

/// The giver writes for a task. The one that goes on is the only writer then.
#[test]
fn a_writer_goes_on_in_the_mode_of_the_giver_after_a_close() {
    let t = with_codex();
    let codex = t.runs_codex(FullAccess);
    t.exactly(&codex, FullAccess);
    let id = t.runs_in_manual();
    let (ledger, task) = t.writes_for_a_task(&id);
    reports_its_talk(&t, &codex);
    t.one_conversation(&id, &codex);
    let next = t.closes_and_sends_again(&id, &codex);
    t.goes_on_in_manual(&next, TALK);
    assert!(!t.live(&id), "one writer");
    assert_eq!(ledger.of_seat(&next).map(|task| task.id), Some(task.id));
}

/// An ACP agent gets its limit from the core, and not in its arguments. This one runs in its own first mode, Full access:
/// the setting Full access would be Auto for an agent that has no word for it, and then the core holds its work back.
#[test]
fn an_acp_agent_goes_on_in_the_mode_of_the_giver_after_a_close() {
    let t = Tree::new();
    let log = t.home.join("acp.log");
    let modes = ["modes:turbo,request-review,accept-edits,auto", "load"];
    approve_fake_acp(&t.home, "fake", &log, &modes);
    let id = t.runs_in_manual();
    let acp = start_acp(&mut t.core(), &t.project, "fake");
    let ready = |c: &mut Sessions| {
        let acp = c.entries[&acp].acp.as_ref().unwrap();
        acp.ready() && acp.reported_mode() == Some("turbo")
    };
    wait_step(&mut t.core(), ready, "the agent is ready");
    let talk = t.core().entries[&acp].meta.agent_session_id.clone();
    let talk = talk.expect("the agent told its conversation");
    t.one_conversation(&id, &acp);
    let next = t.closes_and_sends_again(&id, &acp);
    let limit = {
        let core = t.core();
        let acp = core.entries[&next].acp.as_ref().expect("it runs");
        acp.strict_mode_ceiling()
            .map(crate::caps::canonical::to_choice)
    };
    assert_eq!(limit, Some(Ask));
    let loads = |_: &mut Sessions| {
        let text = fs::read_to_string(&log).unwrap_or_default();
        text.lines()
            .any(|line| line.contains("session/load") && line.contains(talk.as_str()))
    };
    wait_step(&mut t.core(), loads, "the conversation goes on");
}

/// The agent opens in Full access again after the close, and the user hands it the work of `giver`, which runs in `most`.
/// The work goes in, and the agent does it at most in `most`.
fn an_acp_agent_gets_the_work_after_a_close(giver: fn(&Tree) -> String, most: PermissionChoice) {
    let t = Tree::new();
    let log = t.home.join("acp.log");
    let modes = ["modes:turbo,request-review,accept-edits,auto", "load"];
    approve_fake_acp(&t.home, "fake", &log, &modes);
    let id = giver(&t);
    let acp = start_acp(&mut t.core(), &t.project, "fake");
    let ready = |c: &mut Sessions| {
        let acp = c.entries[&acp].acp.as_ref().unwrap();
        acp.ready() && acp.reported_mode() == Some("turbo")
    };
    wait_step(&mut t.core(), ready, "the agent is ready");
    t.one_conversation(&id, &acp);
    let next = t.closes_and_sends_again(&id, &acp);
    let mut went = false;
    for _ in 0..250 {
        t.core().tick().unwrap();
        went = !logged_methods(&log, "session/prompt").is_empty();
        if went {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let core = t.core();
    let agent = core.entries[&next].acp.as_ref().expect("it runs");
    let (mode, asked) = (
        agent.reported_mode(),
        logged_methods(&log, "session/set_mode").len(),
    );
    assert!(
        !crate::sessions::handoff::may_more(&core.entries[&next], most),
        "{mode:?} is above {most:?}, {asked} switches sent, the work went in: {went}"
    );
    assert!(went, "no work went in, the agent is in {mode:?}");
}

#[test]
fn an_acp_agent_that_opens_above_auto_gets_the_work_of_a_giver_in_auto() {
    an_acp_agent_gets_the_work_after_a_close(Tree::runs_in_auto, Auto);
}

#[test]
fn an_acp_handoff_limited_to_auto_uses_the_asking_mode_and_three_acts_rule() {
    for (modes, initial, running, answers_edit) in [
        ("modes:turbo,auto,request-review", "turbo", false, true),
        ("modes:auto,request-review", "auto", false, true),
        ("modes:auto,request-review", "auto", true, true),
        ("modes:request-review,auto", "request-review", true, false),
    ] {
        let t = Tree::new();
        let log = t.home.join("acp.log");
        approve_fake_acp(&t.home, "fake", &log, &[modes, "load"]);
        let from = t.runs_in_auto();
        let id = if running {
            let acp = start_acp(&mut t.core(), &t.project, "fake");
            wait_step(
                &mut t.core(),
                |c| {
                    let a = c.entries[&acp].acp.as_ref().unwrap();
                    a.ready() && a.reported_mode() == Some(initial)
                },
                "initial mode",
            );
            t.one_conversation(&from, &acp);
            assert_eq!(t.hands(&from, &acp).unwrap().0.id, acp);
            acp
        } else {
            let handed = handoff_send(
                &t.core,
                None,
                &from,
                AgentKind::Acp,
                Some("fake"),
                "go on",
                (None, None),
            );
            session_in(handed).unwrap().id
        };
        wait_step(
            &mut t.core(),
            |c| {
                c.tick().unwrap();
                !logged_methods(&log, "session/prompt").is_empty()
                    && c.entries[&id].acp.as_ref().is_some_and(|a| a.ready())
            },
            "hand-off delivered in asking mode",
        );
        let switches: Vec<_> = logged_methods(&log, "session/set_mode")
            .into_iter()
            .filter_map(|v| v["params"]["modeId"].as_str().map(String::from))
            .collect();
        let want_switches = if answers_edit {
            vec!["request-review"]
        } else {
            vec![]
        };
        assert_eq!(switches, want_switches, "{modes} running={running}");
        {
            let core = t.core();
            let entry = &core.entries[&id];
            let acp = entry.acp.as_ref().unwrap();
            assert_eq!(
                acp.reported_mode(),
                Some("request-review"),
                "{modes} running={running}"
            );
            assert_eq!(
                entry.meta.ran_mode.as_deref(),
                answers_edit.then_some("auto"),
                "{modes} running={running}"
            );
            assert_eq!(
                entry.meta.next_mode,
                Some(if answers_edit { Auto } else { Ask }),
                "{modes} running={running}"
            );
            assert_eq!(
                crate::sessions::refresh::acp_answers_permissions(
                    &core.settings,
                    &t.home,
                    &entry.meta,
                    None,
                ),
                answers_edit,
                "{modes} running={running}"
            );
            acp.check_three_auto_cards(true);
        }
        t.core().prompt_as_user(&id, "later".into()).unwrap();
        if answers_edit {
            wait_step(
                &mut t.core(),
                |c| {
                    c.tick().unwrap();
                    fs::read_to_string(&log)
                        .unwrap_or_default()
                        .contains(r#""optionId":"once""#)
                        && c.entries[&id].acp.as_ref().is_some_and(|a| a.ready())
                },
                "ordinary edit auto-answered",
            );
            assert!(t.core().queue.items_of(&id).is_empty());
            t.core()
                .prompt_as_user(
                    &id,
                    r#"terminal:1:{"command":"git","args":["push"]}"#.into(),
                )
                .unwrap();
            wait_step(
                &mut t.core(),
                |c| {
                    c.tick().unwrap();
                    !c.queue.items_of(&id).is_empty()
                },
                "git push card",
            );
            let text = t.core().queue.items_of(&id)[0].text.clone();
            assert!(
                text.contains("git push"),
                "{modes} running={running}: {text}"
            );
        } else {
            wait_step(
                &mut t.core(),
                |c| {
                    c.tick().unwrap();
                    !c.queue.items_of(&id).is_empty()
                },
                "edit card when already in asking mode",
            );
            let text = t.core().queue.items_of(&id)[0].text.clone();
            assert!(
                text.contains("Edit a.txt"),
                "{modes} running={running}: {text}"
            );
            assert!(
                !fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains(r#""optionId""#),
                "{modes} running={running}"
            );
        }
    }
}

#[test]
fn an_acp_agent_that_opens_above_auto_gets_the_work_of_a_giver_in_manual() {
    an_acp_agent_gets_the_work_after_a_close(Tree::runs_in_manual, Ask);
}

/// The terminal shows Full access already, and no look of the core has read it.
#[test]
fn the_core_reads_the_footer_before_the_work_goes_in() {
    let t = with_codex();
    let codex = t.runs_codex(Auto);
    t.exactly(&codex, Auto);
    let id = t.runs_in_auto();
    t.one_conversation(&codex, &id);
    {
        let mut core = t.core();
        let observer = &mut core.entries.get_mut(&id).unwrap().observer;
        observer.screen.feed(&footer_bytes(BYPASS));
        observer.recheck = true;
    }
    assert_eq!(t.stored(&id), Some(Auto), "not read yet");
    assert_eq!(t.went_in(&codex, &id), None);
}

/// The ACP agent runs in Manual, so it may take the work of a session in `dontAsk`. It stays held to Manual for it.
#[test]
fn an_acp_agent_that_runs_is_held_to_manual_for_the_work_of_dont_ask() {
    let t = Tree::new();
    let log = t.home.join("acp.log");
    let modes = ["modes:request-review,accept-edits,auto", "load"];
    approve_fake_acp(&t.home, "fake", &log, &modes);
    let id = t.runs_in_full_access();
    draws(&t.core, &id, DONT_ASK);
    let acp = start_acp(&mut t.core(), &t.project, "fake");
    let ready = |c: &mut Sessions| {
        let acp = c.entries[&acp].acp.as_ref().unwrap();
        acp.ready() && acp.reported_mode() == Some("request-review")
    };
    wait_step(&mut t.core(), ready, "the agent is ready");
    t.one_conversation(&id, &acp);
    assert_eq!(t.hands(&id, &acp).unwrap().0.id, acp);
    let core = t.core();
    let limit = core.entries[&acp]
        .acp
        .as_ref()
        .unwrap()
        .strict_mode_ceiling();
    let limit = limit.map(crate::caps::canonical::to_choice);
    assert_eq!(limit, Some(Ask));
}
