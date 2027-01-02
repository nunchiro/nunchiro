//! Auto of an ACP agent: the user's choice and the agent's confirmed mode are two values. The agent works in its asking
//! mode, and the core answers for it.
use super::acp_perm_mode_tests::{
    acp_home, approve_fake_acp, logged_methods, start_acp, wait_step,
};
use super::*;
use crate::api::{CanonicalMode, PermissionChoice};

/// A chat with the setting `choice` for a fake agent that opens in the first of its modes.
fn chat(tag: &str, choice: PermissionChoice, args: &[&str]) -> (Sessions, String, PathBuf) {
    let (home, project) = acp_home(tag);
    let log = home.join("agent.log");
    approve_fake_acp(&home, "fake", &log, args);
    let mut core = Sessions::open(&home).unwrap();
    core.set_agent_permission(AgentKind::Acp, choice, Some("fake"))
        .unwrap();
    let id = start_acp(&mut core, &project, "fake");
    let opened = |c: &mut Sessions| c.entries[&id].acp.as_ref().unwrap().handshaken();
    wait_step(&mut core, opened, "open");
    (core, id, log)
}

/// The modes that the core asked for, in their order.
fn sent(log: &Path) -> Vec<String> {
    let modes = logged_methods(log, "session/set_mode");
    let id = |m: &serde_json::Value| m["params"]["modeId"].as_str().unwrap().to_string();
    modes.iter().map(id).collect()
}

fn ready(core: &mut Sessions, id: &str) {
    let ready = |c: &mut Sessions| c.entries[id].acp.as_ref().unwrap().ready();
    wait_step(core, ready, "ready");
}

fn reported(core: &Sessions, id: &str) -> Option<String> {
    let acp = core.entries[id].acp.as_ref().unwrap();
    acp.reported_mode().map(String::from)
}

/// A turn in which the agent goes into `mode` by itself.
fn turn(core: &mut Sessions, id: &str, log: &Path, mode: &str) {
    let before = logged_methods(log, "session/prompt").len();
    core.prompt_as_user(id, format!("spoof-mode:{mode}"))
        .unwrap();
    let ended = |c: &mut Sessions| {
        c.tick().unwrap();
        let prompts = logged_methods(log, "session/prompt").len();
        prompts > before && !c.entries[id].acp.as_ref().unwrap().prompting()
    };
    wait_step(core, ended, "the end of the turn");
}

#[test]
fn a_start_in_auto_sends_the_asking_mode() {
    let modes = "modes:auto,request-review,accept-edits";
    let (mut core, id, log) = chat("auto-start", PermissionChoice::Auto, &[modes]);
    ready(&mut core, &id);
    assert_eq!(sent(&log), ["request-review"]);
    assert_eq!(reported(&core, &id).as_deref(), Some("request-review"));
    let meta = core.entries[&id].meta.clone();
    assert_eq!(meta.ran_mode.as_deref(), Some("auto"));
    assert_eq!(meta.next_mode, Some(PermissionChoice::Auto));
    let shown = core.snapshot_session(&meta).canonical_mode;
    assert_eq!(shown, Some(CanonicalMode::Auto));
}

/// The name of the opening mode is not known to the core, but the agent has an asking mode.
#[test]
fn a_start_in_an_unknown_mode_sends_the_asking_mode() {
    let modes = "modes:build,default,plan";
    let (mut core, id, log) = chat("auto-unknown", PermissionChoice::Auto, &[modes]);
    ready(&mut core, &id);
    assert_eq!(sent(&log), ["default"]);
    assert_eq!(reported(&core, &id).as_deref(), Some("default"));
}

/// The user's yes to the agent's own switch is a new choice: stored, shown, and the core answers no more.
#[test]
fn an_allowed_switch_to_another_mode_is_the_new_choice() {
    let modes = "modes:request-review,accept-edits,plan";
    for answers in [false, true] {
        let tag = format!("auto-allowed-{answers}");
        let (mut core, id, log) = chat(&tag, PermissionChoice::Auto, &[modes]);
        let project = core.entries[&id].meta.project.clone();
        core.permission_answers(&project, answers).unwrap();
        ready(&mut core, &id);
        core.prompt_as_user(&id, "leave-plan:accept-edits".into())
            .unwrap();
        let asked = |c: &mut Sessions| {
            c.tick().unwrap();
            !c.queue.items_of(&id).is_empty()
        };
        wait_step(&mut core, asked, "the request to switch");
        let item = core.queue.items_of(&id)[0].id.clone();
        core.answer(&item, crate::queue::Answer::AllowOnce, true)
            .unwrap();
        let stored = |c: &mut Sessions| {
            c.tick().unwrap();
            c.entries[&id].meta.ran_mode.as_deref() == Some("accept-edits")
        };
        wait_step(&mut core, stored, "the new choice");
        ready(&mut core, &id);
        core.refresh().unwrap();
        let meta = core.entries[&id].meta.clone();
        assert_eq!(meta.next_mode, Some(PermissionChoice::AcceptEdits));
        let shown = core.snapshot_session(&meta).canonical_mode;
        assert_eq!(shown, Some(CanonicalMode::AcceptEdits));
        assert!(sent(&log).is_empty());
        core.stop().unwrap();
    }
}

#[test]
fn no_prompt_goes_in_before_the_asking_mode_is_confirmed() {
    let args = ["modes:auto,request-review", "mode-set-hang"];
    let (mut core, id, log) = chat("auto-hang", PermissionChoice::Auto, &args);
    core.prompt_as_user(&id, "links".into()).unwrap();
    core.tick().unwrap();
    assert_eq!(sent(&log), ["request-review"]);
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    assert!(logged_methods(&log, "session/prompt").is_empty());
}

#[test]
fn a_pick_of_auto_sends_the_asking_mode_and_keeps_the_choice() {
    let modes = "modes:accept-edits,request-review,auto";
    let (mut core, id, log) = chat("auto-pick", PermissionChoice::AcceptEdits, &[modes]);
    ready(&mut core, &id);
    core.set_mode("user", &id, "auto").unwrap();
    let kept = |c: &mut Sessions| c.entries[&id].meta.ran_mode.as_deref() == Some("auto");
    wait_step(&mut core, kept, "the choice Auto");
    assert_eq!(sent(&log), ["request-review"]);
    assert_eq!(reported(&core, &id).as_deref(), Some("request-review"));
    ready(&mut core, &id);
    // A later pick of the user replaces it.
    core.set_mode("user", &id, "accept-edits").unwrap();
    let edits = |c: &mut Sessions| c.entries[&id].meta.ran_mode.as_deref() == Some("accept-edits");
    wait_step(&mut core, edits, "the choice Accept edits");
    ready(&mut core, &id);
}

#[test]
fn a_later_mode_of_the_agent_is_taken_back_before_the_next_prompt() {
    for mode in ["auto", "accept-edits", "plan", "turbo"] {
        let modes = "modes:request-review,accept-edits,auto,plan";
        let tag = format!("auto-later-{mode}");
        let (mut core, id, log) = chat(&tag, PermissionChoice::Auto, &[modes]);
        ready(&mut core, &id);
        assert!(sent(&log).is_empty(), "{mode}");
        turn(&mut core, &id, &log, mode);
        ready(&mut core, &id);
        assert_eq!(sent(&log), ["request-review"], "{mode}");
        assert_eq!(reported(&core, &id).as_deref(), Some("request-review"));
        assert_eq!(core.entries[&id].meta.ran_mode.as_deref(), Some("auto"));
        core.stop().unwrap();
    }
}

#[test]
fn plan_during_auto_keeps_the_handoff_until_the_asking_mode_is_tried() {
    for fails in [false, true] {
        let mut args = vec!["modes:request-review,plan", "plan-before-switch"];
        if fails {
            args.push("mode-set-fails");
        }
        let (mut core, id, log) =
            chat(&format!("auto-plan-{fails}"), PermissionChoice::Auto, &args);
        ready(&mut core, &id);
        core.prompt_as_user(&id, "leave-plan:request-review".into())
            .unwrap();
        wait_step(
            &mut core,
            |c| {
                c.tick().unwrap();
                !c.queue.items_of(&id).is_empty()
            },
            "permission to leave Plan",
        );
        let item = core.queue.items_of(&id)[0].id.clone();
        let row = core
            .begin_send("user", &id, "next".into(), vec![], true, "queued")
            .unwrap();
        let a = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
        a.hold_handoff(row.id.clone(), None, None, Some(CanonicalMode::Auto));
        core.refresh().unwrap();
        let a = core.entries[&id].acp.as_ref().unwrap();
        assert!(a.prompting() && a.reported_mode() == Some("plan"));
        assert!(!a.read_tail(200, true).contains("not sent"));
        assert!(!core.send_meta.spent.contains(&row.id));
        assert!(sent(&log).is_empty());
        core.answer(&item, queue::Answer::Deny, true).unwrap();
        wait_step(
            &mut core,
            |c| {
                let a = c.entries[&id].acp.as_ref().unwrap();
                !a.prompting() && !a.mode_in_flight() && !sent(&log).is_empty()
            },
            "return to the asking mode",
        );
        assert_eq!(sent(&log), ["request-review"]);
        let a = core.entries[&id].acp.as_ref().unwrap();
        assert_eq!(a.read_tail(200, true).contains("not sent"), fails);
        assert_eq!(core.send_meta.spent.contains(&row.id), fails);
        assert_eq!(a.ready(), !fails);
        core.stop().unwrap();
    }
}

#[test]
fn an_agent_without_an_asking_mode_is_held_until_the_user_chooses() {
    let modes = "modes:auto,accept-edits";
    let (mut core, id, log) = chat("auto-no-ask", PermissionChoice::Auto, &[modes]);
    core.prompt_as_user(&id, "links".into()).unwrap();
    core.tick().unwrap();
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
    assert!(logged_methods(&log, "session/prompt").is_empty());
    let meta = core.entries[&id].meta.clone();
    let offered = core.snapshot_session(&meta).mode_state.unwrap().available;
    let live = |m: &crate::api::AcpModeOption| m.canonical == CanonicalMode::Auto && m.live;
    assert!(!offered.iter().any(live));
    core.set_mode("user", &id, "accept-edits").unwrap();
    ready(&mut core, &id);
}

#[test]
fn a_refused_asking_mode_holds_the_chat_and_is_not_sent_for_ever() {
    let args = ["modes:auto,request-review", "mode-set-fails"];
    let (mut core, id, log) = chat("auto-refused", PermissionChoice::Auto, &args);
    for _ in 0..20 {
        core.refresh().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(sent(&log), ["request-review"]);
    assert!(!core.entries[&id].acp.as_ref().unwrap().ready());
}

/// `ask` beside a work mode of another name only answers questions: the core never puts the agent there by itself.
#[test]
fn an_agent_with_its_own_work_mode_keeps_it() {
    let modes = "modes:agent,plan,ask";
    let (mut core, id, log) = chat("auto-own-mode", PermissionChoice::Auto, &[modes]);
    ready(&mut core, &id);
    turn(&mut core, &id, &log, "plan");
    ready(&mut core, &id);
    turn(&mut core, &id, &log, "agent");
    ready(&mut core, &id);
    assert!(sent(&log).is_empty());
}

/// The mode with which a start of `agent` would begin, after `before` set what the user chose.
fn begins(
    agent: &str,
    asked: Option<CanonicalMode>,
    link: Option<crate::machines::MachineAccess>,
    before: impl FnOnce(&mut Sessions),
) -> Option<String> {
    let (home, project) = acp_home(&format!("auto-begins-{agent}"));
    approve_fake_acp(
        &home,
        agent,
        &home.join("agent.log"),
        &["modes:request-review"],
    );
    let mut core = Sessions::open(&home).unwrap();
    before(&mut core);
    let launch = core.launch(StartSession {
        account: None,
        kind: AgentKind::Acp,
        project,
        worktree: false,
        label: agent.into(),
        args: vec![agent.into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: asked.map(Into::into),
    });
    let launch = match link {
        Some(_) => launch.on_machine(link),
        None => launch.owner_start(),
    };
    launch.prepare().unwrap().ran_mode.take()
}

#[test]
fn gemini_begins_in_auto_unless_the_user_chose() {
    use crate::machines::MachineAccess::AutoAcceptEdits;
    let choose = |choice, agent: Option<&'static str>| {
        move |core: &mut Sessions| {
            core.set_agent_permission(AgentKind::Acp, choice, agent)
                .unwrap();
        }
    };
    let gemini = "antigravity";
    let begins = |asked, link, before: &dyn Fn(&mut Sessions)| {
        begins(gemini, asked, link, |core| before(core))
    };
    assert_eq!(begins(None, None, &|_| ()).as_deref(), Some("auto"));
    let ask = choose(PermissionChoice::Ask, Some(gemini));
    assert_eq!(begins(None, None, &ask).as_deref(), Some("manual"));
    // The choice for every ACP agent counts too, and so does "the agent's own".
    let all = choose(PermissionChoice::AcceptEdits, None);
    assert_eq!(begins(None, None, &all).as_deref(), Some("accept-edits"));
    let own = choose(PermissionChoice::Own, Some(gemini));
    assert_eq!(begins(None, None, &own), None);
    // A mode named for this one start, lower or higher.
    for mode in [CanonicalMode::Manual, CanonicalMode::FullAccess] {
        let named = begins(Some(mode), None, &|_| ());
        assert_eq!(named.as_deref(), Some(mode.as_str()));
    }
    // The access of a link.
    let link = begins(None, Some(AutoAcceptEdits), &|_| ());
    assert_eq!(link.as_deref(), Some("accept-edits"));
}

#[test]
fn another_agent_begins_as_before() {
    assert_eq!(begins("other", None, None, |_| ()), None);
}

#[test]
fn the_settings_show_the_mode_in_which_gemini_begins() {
    let (home, _) = acp_home("auto-settings");
    let mut core = Sessions::open(&home).unwrap();
    let shown = |core: &Sessions| match core.agent_permissions() {
        Reply::AgentPermission { acp_agents, .. } => acp_agents,
        _ => panic!("the permissions"),
    };
    let gemini = "antigravity";
    assert_eq!(shown(&core).get(gemini), Some(&PermissionChoice::Auto));
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Ask, None)
        .unwrap();
    assert_eq!(shown(&core).get(gemini), None);
    core.set_agent_permission(AgentKind::Acp, PermissionChoice::Own, Some(gemini))
        .unwrap();
    assert_eq!(shown(&core).get(gemini), Some(&PermissionChoice::Own));
}

#[test]
fn gemini_works_in_its_asking_mode_when_nothing_was_chosen() {
    let (home, project) = acp_home("auto-gemini");
    let log = home.join("agent.log");
    let modes = "modes:accept-edits,request-review";
    approve_fake_acp(&home, "antigravity", &log, &[modes]);
    let mut core = Sessions::open(&home).unwrap();
    let id = start_acp(&mut core, &project, "antigravity");
    ready(&mut core, &id);
    assert_eq!(sent(&log), ["request-review"]);
    let meta = core.entries[&id].meta.clone();
    let shown = core.snapshot_session(&meta).canonical_mode;
    assert_eq!(shown, Some(CanonicalMode::Auto));
}
