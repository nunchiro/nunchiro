//! An ACP session of the user that starts again: at most in the mode in which it ran, and at most in the setting for new
//! sessions. The user can raise it afterwards.
use super::super::super::acp_perm_mode_tests::logged_methods;
use super::*;
use crate::api::CanonicalMode;
use crate::api::PermissionChoice::{AcceptEdits, Own};

/// The agent begins in Auto, also when it loads a conversation.
const IN_AUTO: &str = "modes:auto,request-review,accept-edits,turbo";
const IN_ASK: &str = "modes:request-review,accept-edits,auto,turbo";
/// The agent offers no Auto of its own.
const NO_AUTO: &str = "modes:request-review,accept-edits";

fn log_of(t: &Tree) -> PathBuf {
    t.home.join("acp.log")
}

/// What the fake agent offers from its next start on.
fn agent(t: &Tree, modes: &[&str]) {
    let modes = [modes, &["load"]].concat();
    approve_fake_acp(&t.home, "fake", &log_of(t), &modes);
}

fn setting(t: &Tree, choice: PermissionChoice) {
    let stored = (t.core()).set_agent_permission(AgentKind::Acp, choice, Some("fake"));
    stored.unwrap();
}

/// The agent has opened its session, and no change of the mode is on its way.
fn settles(t: &Tree, id: &str) {
    let still = |c: &mut Sessions| {
        let acp = c.entries[id].acp.as_ref();
        acp.is_some_and(|a| a.handshaken() && !a.mode_in_flight())
    };
    wait_step(&mut t.core(), still, "the mode of the agent");
}

/// A new session of the user.
fn starts(t: &Tree) -> String {
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    settles(t, &id);
    id
}

/// The mode that the window shows.
fn mode(t: &Tree, id: &str) -> Option<CanonicalMode> {
    let core = t.core();
    let meta = core.entries[id].meta.clone();
    core.snapshot_session(&meta).canonical_mode
}

fn picks(t: &Tree, id: &str, mode: &str) {
    t.core().set_mode("user", id, mode).unwrap();
    settles(t, id);
}

/// The agent stops by itself.
fn stops(t: &Tree, id: &str) {
    let mut core = t.core();
    let entry = core.entries.get_mut(id).unwrap();
    entry.acp.as_mut().unwrap().stop();
    let gone = |c: &mut Sessions| c.entries[id].acp.is_none();
    wait_step(&mut core, gone, "the end of the agent");
}

fn talk(t: &Tree, id: &str) -> Option<String> {
    t.core().entries[id].meta.agent_session_id.clone()
}

/// Resume in the window, for the ended session `id`.
fn resumes(t: &Tree, id: &str) -> String {
    let talk = talk(t, id).expect("a conversation");
    let next = t.again_in_the_window(id, Some(&talk), true).unwrap().id;
    settles(t, &next);
    next
}

/// Restart in the window, for the running session `id`.
fn restarts(t: &Tree, id: &str) -> String {
    let talk = talk(t, id).expect("a conversation");
    let next = t.restarts_in_the_window(id, Some(&talk)).unwrap().id;
    settles(t, &next);
    next
}

/// The mode for the next start, as sessions.json has it now.
fn stored(t: &Tree, id: &str) -> serde_json::Value {
    let text = fs::read_to_string(t.home.join("sessions.json")).unwrap();
    let all: serde_json::Value = serde_json::from_str(&text).unwrap();
    let rows = all["sessions"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == id).expect("its row");
    row["next_mode"].clone()
}

/// The user quits Nunchiro, `change` edits the row of `id`, and Nunchiro opens again.
fn reopens(t: &Tree, id: &str, change: impl FnOnce(&mut serde_json::Value)) {
    t.reopen(|home| {
        let file = home.join("sessions.json");
        let text = fs::read_to_string(&file).unwrap();
        let mut all: serde_json::Value = serde_json::from_str(&text).unwrap();
        let rows = all["sessions"].as_array_mut().unwrap();
        change(rows.iter_mut().find(|row| row["id"] == id).unwrap());
        fs::write(&file, all.to_string()).unwrap();
    });
    set_allow_full(&mut t.core(), true);
}

fn takes_prompts(t: &Tree, id: &str) -> bool {
    t.core().entries[id].acp.as_ref().unwrap().ready()
}

fn prompts(t: &Tree, id: &str, text: &str) {
    t.core().prompt_as_user(id, text.into()).unwrap();
}

/// Some passes of the core, until `done`.
fn passes(t: &Tree, done: impl Fn() -> bool) -> bool {
    for _ in 0..100 {
        t.core().tick().unwrap();
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

#[test]
fn an_ended_acp_session_begins_at_most_in_its_old_mode() {
    let modes = [
        ("manual", CanonicalMode::Manual),
        ("accept-edits", CanonicalMode::AcceptEdits),
        ("auto", CanonicalMode::Auto),
    ];
    for (pick, want) in modes {
        let t = Tree::new();
        agent(&t, &[IN_AUTO]);
        setting(&t, Auto);
        let id = starts(&t);
        picks(&t, &id, pick);
        assert_eq!(mode(&t, &id), Some(want), "{pick}, before");
        stops(&t, &id);
        let next = resumes(&t, &id);
        assert_eq!(mode(&t, &next), Some(want), "{pick}");
        assert!(takes_prompts(&t, &next), "{pick}");
    }
}

/// Accept edits, then the setting goes down to Ask: the restart and the resume take the setting.
#[test]
fn a_setting_lowered_while_it_ran_lowers_the_restart() {
    for running in [true, false] {
        let t = Tree::new();
        agent(&t, &["modes:accept-edits,request-review,auto"]);
        setting(&t, AcceptEdits);
        let id = starts(&t);
        assert_eq!(mode(&t, &id), Some(CanonicalMode::AcceptEdits));
        setting(&t, Ask);
        let next = if running {
            restarts(&t, &id)
        } else {
            stops(&t, &id);
            resumes(&t, &id)
        };
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual), "{running}");
        assert!(takes_prompts(&t, &next), "{running}");
    }
}

/// With the setting "own" the core only lowers: an agent that begins in Ask stays there.
#[test]
fn the_mode_of_an_agent_with_its_own_setting_is_kept() {
    let ways = [
        (IN_AUTO, CanonicalMode::AcceptEdits),
        (IN_ASK, CanonicalMode::Manual),
    ];
    for running in [true, false] {
        for (modes, want) in ways {
            let t = Tree::new();
            agent(&t, &[modes]);
            setting(&t, Own);
            let id = starts(&t);
            picks(&t, &id, "accept-edits");
            let next = if running {
                restarts(&t, &id)
            } else {
                stops(&t, &id);
                resumes(&t, &id)
            };
            assert_eq!(mode(&t, &next), Some(want), "{modes}, {running}");
        }
    }
}

/// The agent reports Ask while the core answers for it in Auto. A pick of Ask needs no request, and the core can stop
/// before its next pass.
#[test]
fn a_lower_pick_is_saved_before_the_next_pump() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Auto);
    let id = starts(&t);
    assert_eq!(mode(&t, &id), Some(CanonicalMode::Auto));
    assert_eq!(stored(&t, &id), "auto");
    t.core().set_mode("user", &id, "manual").unwrap();
    assert_eq!(stored(&t, &id), "ask");
    reopens(&t, &id, |_| ());
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
}

#[test]
fn a_pending_pick_cannot_raise_the_resume_or_the_running_restart_limit() {
    for running in [true, false] {
        let t = Tree::new();
        agent(&t, &[NO_AUTO]);
        setting(&t, Ask);
        let id = starts(&t);
        picks(&t, &id, "auto");
        assert_eq!(mode(&t, &id), Some(CanonicalMode::Manual));
        assert_eq!(stored(&t, &id), "ask");
        agent(&t, &[IN_AUTO]);
        let next = if running {
            restarts(&t, &id)
        } else {
            stops(&t, &id);
            assert_eq!(stored(&t, &id), "ask");
            resumes(&t, &id)
        };
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
        assert!(takes_prompts(&t, &next));
        if running {
            t.core().set_mode("user", &next, "auto").unwrap_err();
        }
    }
}

#[test]
fn a_later_pick_clears_that_choice() {
    let t = Tree::new();
    agent(&t, &[NO_AUTO]);
    setting(&t, Ask);
    let id = starts(&t);
    picks(&t, &id, "auto");
    picks(&t, &id, "accept-edits");
    {
        let core = t.core();
        let snap = core.snapshot_session(&core.entries[&id].meta);
        assert_eq!(snap.mode_state.unwrap().pending_restart_mode, None);
    }
    assert_eq!(stored(&t, &id), "accept-edits");
    stops(&t, &id);
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::AcceptEdits));
}

/// While a turn runs the core refuses the pick, so the session stays in its mode.
#[test]
fn a_refused_downgrade_is_not_recorded() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    prompts(&t, &id, "hold");
    let sent = || !logged_methods(&log_of(&t), "session/prompt").is_empty();
    assert!(passes(&t, sent), "the prompt went in");
    t.core().set_mode("user", &id, "manual").unwrap_err();
    assert_eq!(stored(&t, &id), "auto");
}

/// A later run in Auto that is not of this conversation, only of the same conversation id.
fn beside(change: impl FnOnce(&Tree, &mut Session)) {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Own);
    let id = starts(&t);
    picks(&t, &id, "manual");
    stops(&t, &id);
    let kind = AgentKind::Acp;
    let mut row = crate::sessions::tests_seed_meta("b", kind, &t.project, false, false, None);
    (row.agent_session_id, row.acp_agent) = (talk(&t, &id), Some("fake".into()));
    (row.start_mode, row.started_at) = (Some(Auto), Some(u64::MAX));
    change(&t, &mut row);
    t.core().insert_test_entry(row);
    t.core().entries.get_mut("b").unwrap().meta.state = SessionState::Exited;
    // This start names no session, so only the conversation says which run it goes on for.
    let next = t.start(None, t.again(&id, &[]), |_| ()).unwrap().id;
    settles(&t, &next);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
}

#[test]
fn one_conversation_id_in_two_projects_does_not_mix() {
    beside(|t, row| row.project = t.home.join("elsewhere"));
}

#[test]
fn one_conversation_id_of_two_agents_does_not_mix() {
    beside(|_, row| row.acp_agent = Some("other".into()));
}

/// The switch of the project answers for the agent as in Auto. A session that ended in Ask asks the user again, until
/// the user picks Auto.
#[test]
fn automatic_answers_wait_after_a_resume() {
    automatic_answers_wait(false);
}

#[test]
fn automatic_answers_wait_after_a_restart() {
    automatic_answers_wait(true);
}

fn automatic_answers_wait(running: bool) {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Own);
    let id = starts(&t);
    if !running {
        stops(&t, &id);
    }
    let mut core = t.core();
    let project = core.entries[&id].meta.project.clone();
    core.settings.permission_answers.insert(project, true);
    drop(core);
    let next = if running {
        restarts(&t, &id)
    } else {
        resumes(&t, &id)
    };
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    let allowed = || {
        let log = fs::read_to_string(log_of(&t)).unwrap();
        log.contains(r#""optionId":"once""#)
    };
    let asks = || !t.core().queue.items_of(&next).is_empty();
    prompts(&t, &next, "later");
    assert!(passes(&t, || asks() || allowed()), "the agent asked");
    assert!(!allowed(), "the core answered for the user");
    // A first start in the same project has the automatic answers, as before.
    let first = starts(&t);
    assert_eq!(mode(&t, &first), Some(CanonicalMode::Auto));
}

#[test]
fn allowing_a_mode_request_does_not_restore_automatic_answers() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Own);
    let id = starts(&t);
    stops(&t, &id);
    t.core()
        .settings
        .permission_answers
        .insert(t.project.clone(), true);
    let next = resumes(&t, &id);
    prompts(&t, &next, "leave-plan:accept-edits");
    let card = || t.core().queue.items_of(&next).first().map(|i| i.id.clone());
    assert!(passes(&t, || card().is_some()));
    let item = card().unwrap();
    t.core()
        .handle(crate::api::Request::Approval(
            crate::api::ApprovalReq::Answer {
                item: item.clone(),
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            },
        ))
        .unwrap();
    assert!(passes(&t, || mode(&t, &next)
        == Some(CanonicalMode::AcceptEdits)
        && takes_prompts(&t, &next)));
    prompts(&t, &next, "later");
    assert!(passes(&t, || card().is_some_and(|id| id != item)));
}

#[test]
fn allowing_native_auto_from_manual_keeps_manual_held() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Own);
    let id = starts(&t);
    stops(&t, &id);
    let next = resumes(&t, &id);
    prompts(&t, &next, "leave-plan:auto");
    let card = || t.core().queue.items_of(&next).first().map(|i| i.id.clone());
    assert!(passes(&t, || card().is_some()));
    // Drop the read lock before locking again for handle().
    let item = card().unwrap();
    t.core()
        .handle(crate::api::Request::Approval(
            crate::api::ApprovalReq::Answer {
                item,
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            },
        ))
        .unwrap();
    assert!(passes(&t, || {
        t.core().entries[&next]
            .acp
            .as_ref()
            .is_some_and(|a| a.reported_mode() == Some("auto") && !a.ready())
    }));
    assert_eq!(stored(&t, &next), "ask");
}

#[test]
fn a_pick_of_auto_brings_the_automatic_answers_back() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Own);
    let id = starts(&t);
    stops(&t, &id);
    let next = resumes(&t, &id);
    picks(&t, &next, "auto");
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
    prompts(&t, &next, "later");
    let allowed = || {
        let log = fs::read_to_string(log_of(&t)).unwrap();
        log.contains(r#""optionId":"once""#)
    };
    assert!(passes(&t, allowed), "the core answered");
}

#[test]
fn a_resumed_session_can_pick_core_auto_without_a_native_switch() {
    for offers in [NO_AUTO, "modes:build", "no-modes"] {
        let t = Tree::new();
        agent(&t, &[offers]);
        setting(&t, Ask);
        let id = starts(&t);
        stops(&t, &id);
        setting(&t, Auto);
        let next = resumes(&t, &id);
        assert_eq!(stored(&t, &next), "ask");
        let before = logged_methods(&log_of(&t), "session/set_mode").len();
        {
            let mut core = t.core();
            let snap = core.snapshot_session(&core.entries[&next].meta);
            let options = snap.mode_state.unwrap().available;
            let auto = options
                .iter()
                .find(|m| m.canonical == CanonicalMode::Auto)
                .unwrap();
            assert!(auto.live && !auto.applies_after_restart && auto.native.is_none());
            let reply = core.set_mode("user", &next, "auto").unwrap();
            assert!(matches!(
                reply,
                crate::api::Reply::ModeUpdated {
                    live: true,
                    applies_after_restart: false,
                    ..
                }
            ));
        }
        assert_eq!(stored(&t, &next), "auto", "before the next pass");
        settles(&t, &next);
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
        assert!(takes_prompts(&t, &next));
        assert_eq!(
            logged_methods(&log_of(&t), "session/set_mode").len(),
            before
        );
        prompts(&t, &next, "later");
        assert!(passes(&t, || fs::read_to_string(log_of(&t))
            .unwrap()
            .contains(r#""optionId":"once""#)));
        stops(&t, &next);
        assert_eq!(stored(&t, &next), "auto", "{offers}");
        let last = resumes(&t, &next);
        assert_eq!(mode(&t, &last), Some(CanonicalMode::Auto));
    }
}

#[test]
fn core_auto_is_saved_even_without_a_known_report() {
    for offers in ["modes:build", "no-modes"] {
        let t = Tree::new();
        agent(&t, &[offers]);
        setting(&t, Auto);
        let id = starts(&t);
        prompts(&t, &id, "later");
        assert!(passes(&t, || fs::read_to_string(log_of(&t))
            .unwrap()
            .contains(r#""optionId":"once""#)));
        assert_eq!(t.core().entries[&id].meta.start_mode, Some(Ask));
        stops(&t, &id);
        assert_eq!(stored(&t, &id), "auto", "{offers}");
        let next = resumes(&t, &id);
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
        assert!(takes_prompts(&t, &next));
    }
}

#[test]
fn project_auto_is_saved_and_a_running_restart_keeps_its_ceiling() {
    let t = Tree::new();
    agent(&t, &[NO_AUTO]);
    setting(&t, Ask);
    t.core()
        .settings
        .permission_answers
        .insert(t.project.clone(), true);
    let id = starts(&t);
    // The stored choice counts before the project's answers, until the user picks Auto.
    assert_eq!(mode(&t, &id), Some(CanonicalMode::Manual));
    assert_eq!(stored(&t, &id), "ask");
    picks(&t, &id, "auto");
    assert_eq!(mode(&t, &id), Some(CanonicalMode::Auto));
    assert_eq!(stored(&t, &id), "auto");
    let next = restarts(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    picks(&t, &next, "auto");
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
    assert_eq!(stored(&t, &next), "auto");
    t.core().set_mode("user", &next, "full-access").unwrap_err();
    let core = t.core();
    let saved = core
        .settings
        .features
        .get(crate::agent_permission::FEATURE_KEY);
    assert_eq!(
        crate::agent_permission::stored_acp_choice(saved, "fake"),
        Ask
    );
}

#[test]
fn a_core_auto_pick_cannot_release_a_held_resume() {
    let t = Tree::new();
    agent(&t, &[NO_AUTO]);
    setting(&t, Ask);
    let id = starts(&t);
    stops(&t, &id);
    agent(&t, &["modes:turbo,accept-edits"]);
    let next = resumes(&t, &id);
    assert!(!takes_prompts(&t, &next));
    t.core().set_mode("user", &next, "auto").unwrap_err();
    assert!(!takes_prompts(&t, &next));
    assert_eq!(stored(&t, &next), "ask");
}

#[test]
fn a_resume_in_auto_requests_the_asking_mode_to_lower_a_higher_mode() {
    for setting_now in [Own, Auto] {
        for fails in [false, true] {
            let t = Tree::new();
            let modes = "modes:turbo,auto,request-review";
            agent(&t, &[modes]);
            setting(&t, Own);
            let id = starts(&t);
            picks(&t, &id, "auto");
            stops(&t, &id);
            assert_eq!(stored(&t, &id), "auto");
            setting(&t, setting_now);
            if fails {
                agent(&t, &[modes, "mode-set-fails"]);
            }
            let switches = || logged_methods(&log_of(&t), "session/set_mode");
            let before = switches().len();
            let next = resumes(&t, &id);
            assert_eq!(switches().len(), before + 1);
            assert_eq!(switches()[before]["params"]["modeId"], "request-review");
            assert_eq!(takes_prompts(&t, &next), !fails);
            if !fails {
                let core = t.core();
                let a = core.entries[&next].acp.as_ref().unwrap();
                assert_eq!(a.reported_mode(), Some("request-review"));
                assert_eq!(core.entries[&next].meta.next_mode, Some(Auto));
                drop(core);
                assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
            }
        }
    }
}

/// How the user chose a mode below Auto for a chat that is new. `Stored`: in Providers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lower {
    Start,
    LinkedStart,
    Pick,
    PickForBot,
    Stored,
}

/// A new chat in `mode`, in a project with automatic answers. The agent has no Auto of its own.
fn lowered(t: &Tree, how: Lower, mode: CanonicalMode) -> String {
    agent(t, &["modes:request-review,accept-edits,plan,turbo"]);
    let stored = (how == Lower::Stored).then(|| crate::caps::canonical::to_choice(mode));
    setting(t, stored.unwrap_or(Own));
    t.core().permission_answers(&t.project, true).unwrap();
    let named = matches!(how, Lower::Start | Lower::LinkedStart);
    let start = StartSession {
        kind: AgentKind::Acp,
        permission_mode: named.then_some(crate::api::StartMode::Picked { picked: mode }),
        ..claude_start(&t.project, &["fake"])
    };
    let launch = t.core().launch(start);
    let launch = match how {
        Lower::LinkedStart => launch
            .owner_terminal()
            .on_machine(Some(crate::machines::MachineAccess::FullAccess)),
        _ => launch.owner_start(),
    };
    let mut launch = launch.prepare().unwrap();
    let id = t.core().start(&launch).unwrap().id;
    launch.committed = true;
    settles(t, &id);
    if !named && stored.is_none() {
        assert_eq!(self::mode(t, &id), Some(CanonicalMode::Auto));
        let bot = (how == Lower::PickForBot).then(|| "helper".into());
        t.core().entries.get_mut(&id).unwrap().meta.teammate = bot;
        picks(t, &id, mode.as_str());
    }
    id
}

/// A chat in Manual or Accept edits asks for each action, also when it is new. The answers come back with Auto.
#[test]
fn a_lower_mode_of_a_new_chat_asks_until_auto_is_picked() {
    use CanonicalMode::{AcceptEdits, Manual};
    for (how, lower) in [
        (Lower::Start, Manual),
        (Lower::Start, AcceptEdits),
        (Lower::LinkedStart, Manual),
        (Lower::Pick, Manual),
        (Lower::Pick, AcceptEdits),
        (Lower::PickForBot, Manual),
        (Lower::Stored, Manual),
        (Lower::Stored, AcceptEdits),
    ] {
        let t = Tree::new();
        let id = lowered(&t, how, lower);
        assert_eq!(mode(&t, &id), Some(lower), "{how:?}");
        let allowed = || {
            let log = fs::read_to_string(log_of(&t)).unwrap();
            log.contains(r#""optionId":"once""#)
        };
        let card = || t.core().queue.items_of(&id).first().map(|i| i.id.clone());
        prompts(&t, &id, "later");
        assert!(passes(&t, || card().is_some() || allowed()), "{how:?}");
        assert!(!allowed(), "{how:?}, {lower:?}: no card");
        if matches!(how, Lower::LinkedStart | Lower::PickForBot) {
            continue; // Auto comes back in a chat of the user on this Mac
        }
        let item = card().unwrap();
        let no = crate::queue::Answer::Deny;
        t.core().answer(&item, no, true).unwrap();
        assert!(passes(&t, || card().is_none() && takes_prompts(&t, &id)));
        picks(&t, &id, "auto");
        assert_eq!(mode(&t, &id), Some(CanonicalMode::Auto), "{how:?}");
        prompts(&t, &id, "later");
        assert!(passes(&t, allowed), "{how:?}: no answer in Auto");
    }
}

/// Auto before the first prompt: the agent gets its asking mode again, and the chat takes prompts.
#[test]
fn auto_directly_after_a_start_in_accept_edits_works() {
    for how in [Lower::Start, Lower::Pick, Lower::Stored] {
        let t = Tree::new();
        let id = lowered(&t, how, CanonicalMode::AcceptEdits);
        picks(&t, &id, "auto");
        assert!(passes(&t, || takes_prompts(&t, &id)), "{how:?}: held");
        let switches = logged_methods(&log_of(&t), "session/set_mode");
        let last = &switches.last().unwrap()["params"]["modeId"];
        assert_eq!(last, "request-review", "{how:?}");
        let answers = || {
            let log = fs::read_to_string(log_of(&t)).unwrap();
            log.matches(r#""optionId":"once""#).count()
        };
        prompts(&t, &id, "later");
        assert!(passes(&t, || answers() == 1), "{how:?}: no answer in Auto");
        picks(&t, &id, "manual");
        prompts(&t, &id, "later");
        let card = || !t.core().queue.items_of(&id).is_empty();
        assert!(passes(&t, || card() || answers() > 1), "{how:?}");
        assert_eq!(answers(), 1, "{how:?}: no card in Manual");
    }
}

#[test]
fn a_manual_pick_overrides_project_answers_and_auto_is_offered_again() {
    for running in [false, true] {
        let t = Tree::new();
        agent(&t, &["modes:request-review,plan,turbo"]);
        setting(&t, Auto);
        t.core()
            .settings
            .permission_answers
            .insert(t.project.clone(), true);
        let id = starts(&t);
        assert_eq!(stored(&t, &id), "auto");
        let next = if running {
            setting(&t, Ask);
            restarts(&t, &id)
        } else {
            stops(&t, &id);
            let id = resumes(&t, &id);
            assert_eq!(mode(&t, &id), Some(CanonicalMode::Auto));
            picks(&t, &id, "manual");
            assert_eq!(mode(&t, &id), Some(CanonicalMode::Manual));
            stops(&t, &id);
            assert_eq!(stored(&t, &id), "ask");
            resumes(&t, &id)
        };
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
        {
            let core = t.core();
            let snap = core.snapshot_session(&core.entries[&next].meta);
            assert!(
                snap.mode_state
                    .unwrap()
                    .available
                    .iter()
                    .any(|m| m.canonical == CanonicalMode::Auto
                        && m.live
                        && !m.applies_after_restart)
            );
        }
        picks(&t, &next, "auto");
        assert_eq!(stored(&t, &next), "auto");
        if running {
            t.core().set_mode("user", &next, "full-access").unwrap_err();
        }
        prompts(&t, &next, "later");
        assert!(passes(&t, || fs::read_to_string(log_of(&t))
            .unwrap()
            .contains(r#""optionId":"once""#)));
    }
}

#[test]
fn own_and_terminal_resumes_ask_for_the_offered_mode_when_the_report_is_unknown_or_missing() {
    for window in [true, false] {
        for initial in [IN_ASK, IN_AUTO] {
            for missing in [true, false] {
                let t = Tree::new();
                setting(&t, Own);
                agent(&t, &[initial]);
                let id = starts(&t);
                stops(&t, &id);
                if missing {
                    agent(&t, &[initial, "omit-current"]);
                } else {
                    agent(&t, &["modes:custom,request-review,auto"]);
                }
                let next = if window {
                    resumes(&t, &id)
                } else {
                    let start = t.again(&id, &[]);
                    let launch = t.core().launch(start).owner_terminal();
                    let mut launch = launch.prepare().unwrap();
                    let next = t.core().start(&launch).unwrap().id;
                    launch.committed = true;
                    settles(&t, &next);
                    next
                };
                let switches = logged_methods(&log_of(&t), "session/set_mode");
                assert_eq!(switches.len(), 1, "{window} {initial} {missing}");
                assert_eq!(switches[0]["params"]["modeId"], "request-review");
                assert!(takes_prompts(&t, &next));
            }
        }
    }
}

#[test]
fn a_resume_in_auto_without_an_asking_mode_explains_the_hold() {
    let t = Tree::new();
    agent(&t, &["modes:turbo,auto"]);
    setting(&t, Own);
    let id = starts(&t);
    assert_eq!(mode(&t, &id), Some(CanonicalMode::FullAccess));
    stops(&t, &id);
    setting(&t, Auto);
    let next = resumes(&t, &id);
    let switches = logged_methods(&log_of(&t), "session/set_mode");
    assert!(switches.is_empty());
    assert_ne!(mode(&t, &next), Some(CanonicalMode::Auto));
    assert!(!takes_prompts(&t, &next));
    assert!(chat(&t, &next).contains("Auto needs a mode that asks for permission"));
    prompts(&t, &next, "wait");
    t.core().tick().unwrap();
    assert!(logged_methods(&log_of(&t), "session/prompt").is_empty());
}

#[test]
fn an_in_flight_downgrade_saves_both_modes_before_the_next_pass_even_on_own() {
    for (choice, modes, before) in [
        (
            AcceptEdits,
            "modes:accept-edits,request-review,auto,turbo",
            "accept-edits",
        ),
        (Own, IN_AUTO, "auto"),
    ] {
        let t = Tree::new();
        agent(&t, &[modes, "mode-set-hang"]);
        setting(&t, choice);
        let id = starts(&t);
        assert_eq!(stored(&t, &id), before);
        if choice == Own {
            assert!(t.core().entries[&id].meta.ran_mode.is_none());
        }
        t.core().set_mode("user", &id, "manual").unwrap();
        assert!(t.core().entries[&id].acp.as_ref().unwrap().mode_in_flight());
        let text = fs::read_to_string(t.home.join("sessions.json")).unwrap();
        let all: serde_json::Value = serde_json::from_str(&text).unwrap();
        let row = all["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap();
        assert_eq!(row["ran_mode"], "manual");
        assert_eq!(row["next_mode"], "ask");
    }
}

#[test]
fn a_resumed_ask_session_takes_a_pick_of_accept_edits() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "manual");
    stops(&t, &id);
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    picks(&t, &next, "accept-edits");
    assert_eq!(mode(&t, &next), Some(CanonicalMode::AcceptEdits));
    assert!(takes_prompts(&t, &next));
    assert_eq!(stored(&t, &next), "accept-edits");
}

/// The agent refuses the higher mode that the user picked. It goes there by itself later: the limit is still Ask.
#[test]
fn a_failed_pick_leaves_the_limit() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Own);
    let id = starts(&t);
    stops(&t, &id);
    agent(&t, &[IN_ASK, "mode-set-fails"]);
    let next = resumes(&t, &id);
    picks(&t, &next, "accept-edits");
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    assert_eq!(stored(&t, &next), "ask");
    assert!(takes_prompts(&t, &next));
    let gate = t.home.join("gate");
    prompts(
        &t,
        &next,
        &format!("hold-widen:{}:accept-edits", gate.display()),
    );
    fs::write(&gate, "").unwrap();
    let went = || {
        let core = t.core();
        let acp = core.entries[&next].acp.as_ref().unwrap();
        acp.reported_mode() == Some("accept-edits")
    };
    assert!(passes(&t, went), "the agent went to accept edits");
    assert!(!takes_prompts(&t, &next), "no message goes in above Ask");
    assert_eq!(stored(&t, &next), "ask");
}

/// The agent loads the conversation in Auto and does not go down.
#[test]
fn no_prompt_goes_out_before_the_lower_mode_is_confirmed() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "manual");
    stops(&t, &id);
    agent(&t, &[IN_AUTO, "mode-set-hang"]);
    let talk = talk(&t, &id).unwrap();
    let next = t.again_in_the_window(&id, Some(&talk), true).unwrap().id;
    let open = |c: &mut Sessions| c.entries[&next].acp.as_ref().unwrap().handshaken();
    wait_step(&mut t.core(), open, "the conversation");
    assert!(!takes_prompts(&t, &next));
    let _ = t.core().prompt_as_user(&next, "fix the links".into());
    let sent = || !logged_methods(&log_of(&t), "session/prompt").is_empty();
    assert!(!passes(&t, sent), "a message went in above Ask");
}

/// The agent runs in a mode whose name the core does not know: it counts as Ask, and it still takes messages.
#[test]
fn an_unknown_mode_name_counts_as_ask() {
    let t = Tree::new();
    agent(&t, &["modes:build"]);
    setting(&t, Own);
    let id = starts(&t);
    assert_eq!(stored(&t, &id), "ask");
    stops(&t, &id);
    let next = resumes(&t, &id);
    assert!(takes_prompts(&t, &next));
    stops(&t, &next);
    agent(&t, &[IN_AUTO]);
    let last = resumes(&t, &next);
    assert_eq!(mode(&t, &last), Some(CanonicalMode::Manual));
}

/// A name that a later Nunchiro wrote: the row is still read, and it counts as Ask.
#[test]
fn a_row_with_an_unreadable_next_mode_is_read() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    stops(&t, &id);
    reopens(&t, &id, |row| {
        row["next_mode"] = "of a later version".into()
    });
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
}

/// The row as this version writes it, with the field that the Nunchiro before it does not know.
#[test]
fn a_row_with_a_next_mode_keeps_everything_else() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    stops(&t, &id);
    let before = t.core().entries[&id].meta.clone();
    reopens(&t, &id, |row| row["next_mode"] = "accept-edits".into());
    let after = t.core().entries[&id].meta.clone();
    let kept = |m: &Session| (m.agent_session_id.clone(), m.start_mode, m.ran_mode.clone());
    assert_eq!(kept(&after), kept(&before));
}

/// A row of the Nunchiro before this one: the lower mode that it recorded counts.
#[test]
fn a_row_without_a_next_mode_goes_on_from_the_recorded_mode() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "accept-edits");
    stops(&t, &id);
    reopens(&t, &id, |row| {
        row.as_object_mut().unwrap().remove("next_mode");
    });
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::AcceptEdits));
}

/// After Restart of a running session the user can go up to its mode before, and not above. Once it has ended, a resume
/// takes any mode again.
#[test]
fn a_restarted_session_goes_up_to_its_mode_before() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "accept-edits");
    let next = restarts(&t, &id);
    picks(&t, &next, "manual");
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    picks(&t, &next, "accept-edits");
    assert_eq!(mode(&t, &next), Some(CanonicalMode::AcceptEdits));
    t.core().set_mode("user", &next, "auto").unwrap_err();
    assert_eq!(mode(&t, &next), Some(CanonicalMode::AcceptEdits));
    stops(&t, &next);
    let last = resumes(&t, &next);
    assert_eq!(mode(&t, &last), Some(CanonicalMode::AcceptEdits));
    picks(&t, &last, "auto");
    assert_eq!(mode(&t, &last), Some(CanonicalMode::Auto));
}

/// The agent refuses the lower mode: the chat says that it takes no message, and a pick of the user lets it go on.
#[test]
fn the_chat_says_that_the_lower_mode_is_not_in_effect() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "manual");
    stops(&t, &id);
    agent(&t, &[IN_AUTO, "mode-set-fails-once"]);
    let next = resumes(&t, &id);
    let says = || {
        let core = t.core();
        let chat = core.entries[&next]
            .acp
            .as_ref()
            .unwrap()
            .read_tail(200, true);
        chat.contains("This chat takes no messages") && chat.contains("pick a permission mode")
    };
    assert!(passes(&t, says), "the chat says so");
    assert!(!takes_prompts(&t, &next));
    picks(&t, &next, "auto");
    assert!(passes(&t, || takes_prompts(&t, &next)), "after the pick");
    let core = t.core();
    let a = core.entries[&next].acp.as_ref().unwrap();
    assert_eq!(a.reported_mode(), Some("request-review"));
    drop(core);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
}

/// The agent ended before it reported a conversation, so a new one begins in the place of the old session.
#[test]
fn a_session_without_a_conversation_begins_at_most_in_its_old_mode() {
    for ended in [true, false] {
        let t = Tree::new();
        agent(&t, &[IN_AUTO]);
        setting(&t, Auto);
        let id = starts(&t);
        picks(&t, &id, "manual");
        if ended {
            stops(&t, &id);
        } else {
            t.closes_in_the_window(&id);
        }
        let next = t.again_in_the_window(&id, None, ended).unwrap().id;
        settles(&t, &next);
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual), "{ended}");
        assert!(takes_prompts(&t, &next), "{ended}");
    }
}

/// A setting alone cannot establish which mode the agent ran in.
#[test]
fn a_session_that_has_not_opened_yet_counts_as_manual() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, AcceptEdits);
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    assert_eq!(stored(&t, &id), "ask");
}

/// The setting is Accept edits, and the agent begins in Ask. A new session and a resume in the window are switched up to
/// Accept edits. A resume in a terminal stays in the mode of the agent.
#[test]
fn a_resume_in_a_terminal_is_never_switched_up() {
    for window in [true, false] {
        let t = Tree::new();
        agent(&t, &[IN_ASK]);
        setting(&t, AcceptEdits);
        let id = starts(&t);
        assert_eq!(mode(&t, &id), Some(CanonicalMode::AcceptEdits));
        stops(&t, &id);
        if window {
            let next = resumes(&t, &id);
            assert_eq!(mode(&t, &next), Some(CanonicalMode::AcceptEdits));
            continue;
        }
        let start = t.again(&id, &[]);
        let launch = t.core().launch(start).owner_terminal();
        let mut launch = launch.prepare().unwrap();
        let next = t.core().start(&launch).unwrap().id;
        launch.committed = true;
        settles(&t, &next);
        assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
        assert!(takes_prompts(&t, &next));
    }
}

/// The user picked Auto for after the restart. The session still runs in Ask, so its workers do too.
#[test]
fn a_choice_for_after_the_restart_does_not_raise_the_workers() {
    let t = Tree::new();
    agent(&t, &[NO_AUTO]);
    setting(&t, Ask);
    let id = starts(&t);
    picks(&t, &id, "auto");
    assert_eq!(stored(&t, &id), "ask");
    t.limited(t.child(&id, &AUTO), None, Ask);
}

#[test]
fn no_fallback_switch_when_the_exact_resume_mode_is_missing() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "accept-edits");
    stops(&t, &id);
    agent(&t, &["modes:auto,request-review"]);
    let count = || logged_methods(&log_of(&t), "session/set_mode").len();
    let before = count();
    let next = resumes(&t, &id);
    assert!(!takes_prompts(&t, &next));
    assert_eq!(count(), before);
}

#[test]
fn a_lower_report_after_a_refusal_does_not_release_the_resume() {
    let t = Tree::new();
    agent(&t, &[IN_ASK]);
    setting(&t, Own);
    let id = starts(&t);
    stops(&t, &id);
    agent(&t, &[IN_AUTO, "mode-set-fails", "lower-after-refusal"]);
    let next = resumes(&t, &id);
    assert!(passes(&t, || mode(&t, &next) == Some(CanonicalMode::Manual)));
    assert!(!takes_prompts(&t, &next));
    picks(&t, &next, "manual");
    assert!(takes_prompts(&t, &next));
}

fn chat(t: &Tree, id: &str) -> String {
    t.core().entries[id]
        .acp
        .as_ref()
        .unwrap()
        .read_tail(200, true)
}

#[test]
fn a_lower_resume_is_announced_once_after_confirmation() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    assert!(!chat(&t, &id).contains("This chat resumed"));
    stops(&t, &id);
    setting(&t, Ask);
    let next = resumes(&t, &id);
    let line = "This chat resumed in Manual. It was previously in Auto. Automatic answers are off.";
    assert_eq!(chat(&t, &next).matches(line).count(), 1);
    picks(&t, &next, "accept-edits");
    assert_eq!(chat(&t, &next).matches("This chat resumed").count(), 1);
}

#[test]
fn a_resume_in_auto_does_not_claim_that_answers_are_off() {
    let t = Tree::new();
    agent(&t, &[IN_AUTO]);
    setting(&t, Auto);
    let id = starts(&t);
    picks(&t, &id, "full-access");
    let next = restarts(&t, &id);
    let text = chat(&t, &next);
    assert!(text.contains("This chat resumed in Auto. It was previously in Full access."));
    assert!(!text.contains("Automatic answers are off"));
}

#[test]
fn an_unchanged_or_held_mode_has_no_lower_resume_notice() {
    for refused in [false, true] {
        let t = Tree::new();
        agent(&t, &[IN_AUTO]);
        setting(&t, Auto);
        let id = starts(&t);
        stops(&t, &id);
        if refused {
            setting(&t, Ask);
            agent(&t, &[IN_AUTO, "mode-set-fails", "lower-after-refusal"]);
        }
        let next = resumes(&t, &id);
        if refused {
            assert!(passes(&t, || mode(&t, &next) == Some(CanonicalMode::Manual)));
            assert!(!takes_prompts(&t, &next));
            picks(&t, &next, "manual");
        }
        assert!(!chat(&t, &next).contains("This chat resumed"));
    }
}

/// A new session of `name`, ended. `forget`: its row says no mode, as one of an older version.
fn ended(t: &Tree, name: &str, forget: bool) -> String {
    approve_fake_acp(&t.home, name, &log_of(t), &[IN_ASK, "load"]);
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &[name])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    settles(t, &id);
    stops(t, &id);
    if forget {
        let mut core = t.core();
        let meta = &mut core.entries.get_mut(&id).unwrap().meta;
        (meta.ran_mode, meta.start_mode, meta.next_mode) = (None, None, None);
    }
    id
}

/// Nothing says in which mode the session ran: Gemini goes on in Auto, at most in the setting, and another agent in Manual.
/// The chat does not say that the mode was lowered, because that is not known.
#[test]
fn an_unknown_mode_goes_on_in_the_default_of_the_agent() {
    use CanonicalMode::{Auto as InAuto, Manual};
    for (name, setting, goes_on) in [
        ("antigravity", None, InAuto),
        ("antigravity", Some(Ask), Manual),
        ("fake", None, Manual),
    ] {
        let t = Tree::new();
        let id = ended(&t, name, true);
        if let Some(choice) = setting {
            (t.core())
                .set_agent_permission(AgentKind::Acp, choice, Some(name))
                .unwrap();
        }
        let next = resumes(&t, &id);
        assert_eq!(mode(&t, &next), Some(goes_on), "{name} {setting:?}");
        assert!(!chat(&t, &next).contains("This chat resumed"), "{name}");
    }
}

#[test]
fn a_linked_gemini_resume_obeys_the_old_choice_link_and_current_setting() {
    use crate::machines::MachineAccess;
    for (manual, link, setting, expected) in [
        (true, MachineAccess::Auto, None, Ask),
        (false, MachineAccess::FullAccess, None, Auto),
        (false, MachineAccess::AutoAcceptEdits, None, AcceptEdits),
        (false, MachineAccess::Auto, Some(Ask), Ask),
    ] {
        let t = Tree::new();
        let name = "antigravity";
        let id = if manual {
            approve_fake_acp(&t.home, name, &log_of(&t), &[IN_ASK, "load"]);
            let start = StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &[name])
            };
            let id = t.start(None, start, |_| ()).unwrap().id;
            settles(&t, &id);
            picks(&t, &id, "manual");
            stops(&t, &id);
            id
        } else {
            ended(&t, name, true)
        };
        let start = t.again(&id, &[]);
        let launch = t
            .core()
            .launch(start)
            .owner_terminal()
            .on_machine(Some(link));
        let mut launch = launch.prepare().unwrap();
        if let Some(choice) = setting {
            t.core()
                .set_agent_permission(AgentKind::Acp, choice, Some(name))
                .unwrap();
        }
        let next = t.core().start(&launch).unwrap().id;
        launch.committed = true;
        settles(&t, &next);
        assert_eq!(
            mode(&t, &next),
            crate::caps::canonical::from_choice(expected)
        );
        assert_eq!(t.core().entries[&next].meta.next_mode, Some(expected));
    }
}

#[test]
fn a_gemini_resume_keeps_manual_recorded_only_in_ran_mode() {
    let t = Tree::new();
    let id = ended(&t, "antigravity", true);
    t.core().entries.get_mut(&id).unwrap().meta.ran_mode = Some("manual".into());
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    assert_eq!(stored(&t, &next), "ask");
}

fn gemini(t: &Tree) -> String {
    start_gemini(t, None)
}

fn start_gemini(t: &Tree, permission_mode: Option<CanonicalMode>) -> String {
    approve_fake_acp(&t.home, "antigravity", &log_of(t), &[IN_ASK, "load"]);
    let start = StartSession {
        kind: AgentKind::Acp,
        permission_mode: permission_mode.map(Into::into),
        ..claude_start(&t.project, &["antigravity"])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    settles(t, &id);
    id
}

/// Start from an Auto project. The Lead may have gone down to Manual by the time the seat starts.
fn gemini_child(kind: AgentKind, review: bool) {
    for lower in [false, true] {
        let t = Tree::new();
        let lead = gemini(&t);
        t.coordinates(&lead);
        assert_eq!(mode(&t, &lead), Some(CanonicalMode::Auto));
        let start = StartSession {
            kind,
            args: crate::ledger::seat_args(kind, !review, "auto", false),
            ..claude_start(&t.project, &[])
        };
        let prepared = |t: &Tree| {
            if lower {
                picks(t, &lead, "manual");
                assert_eq!(mode(t, &lead), Some(CanonicalMode::Manual));
            }
        };
        let child = if review {
            let caller = t.caller(&lead);
            let launch = t
                .core()
                .launch_as_review(Some(&caller), start, false)
                .unwrap();
            let mut launch = launch.prepare().unwrap();
            prepared(&t);
            let mut core = t.core();
            launch.name(&core, Some(&lead));
            let child = core.start_with_parent(&launch, Some(&lead)).unwrap();
            launch.committed = true;
            child
        } else {
            t.start(Some(&lead), start, prepared).unwrap()
        };
        assert_eq!(child.kind, kind);
        assert_eq!(child.parent.as_ref(), Some(&lead));
        t.at_most(&child.id, if lower || review { Ask } else { Auto });
    }
}

#[test]
fn gemini_lead_starts_a_codex_worker_within_its_mode() {
    gemini_child(AgentKind::Codex, false);
}

#[test]
fn gemini_lead_starts_a_claude_worker_within_its_mode() {
    gemini_child(AgentKind::Claude, false);
}

#[test]
fn gemini_lead_starts_a_reviewer_within_its_mode() {
    gemini_child(AgentKind::Claude, true);
}

/// Only a lower setting chosen by the user lowers the pick on restart.
#[test]
fn a_pick_in_a_gemini_chat_stays_after_a_restart() {
    let t = Tree::new();
    let mut id = gemini(&t);
    for (pick, kept) in [
        ("accept-edits", CanonicalMode::AcceptEdits),
        ("manual", CanonicalMode::Manual),
    ] {
        picks(&t, &id, pick);
        id = restarts(&t, &id);
        assert_eq!(mode(&t, &id), Some(kept));
        assert!(!chat(&t, &id).contains("This chat resumed"));
    }
    drop(t);
    let t = Tree::new();
    let mut id = gemini(&t);
    picks(&t, &id, "full-access");
    id = restarts(&t, &id);
    assert_eq!(mode(&t, &id), Some(CanonicalMode::FullAccess));
    assert_eq!(stored(&t, &id), "full-access");
    assert!(takes_prompts(&t, &id));
    assert!(!chat(&t, &id).contains("This chat resumed"));
    t.core()
        .set_agent_permission(AgentKind::Acp, Auto, Some("antigravity"))
        .unwrap();
    id = restarts(&t, &id);
    assert_eq!(mode(&t, &id), Some(CanonicalMode::Auto));
    let line = "This chat resumed in Auto. It was previously in Full access.";
    assert!(chat(&t, &id).contains(line));
}

#[test]
fn gemini_full_access_with_project_answers_accepts_the_first_prompt() {
    let t = Tree::new();
    t.core()
        .set_agent_permission(AgentKind::Acp, FullAccess, Some("antigravity"))
        .unwrap();
    t.core().permission_answers(&t.project, true).unwrap();
    let id = gemini(&t);
    assert_eq!(mode(&t, &id), Some(CanonicalMode::FullAccess));
    {
        let core = t.core();
        let entry = &core.entries[&id];
        let acp = entry.acp.as_ref().unwrap();
        assert!(acp.spawned_with_skip());
        assert!(crate::sessions::refresh::acp_answers_permissions(
            &core.settings,
            &t.home,
            &entry.meta,
            None
        ));
        assert!(!acp.mode_unmet());
        acp.check_three_auto_cards(false);
    }
    prompts(&t, &id, "hold");
    let sent = || !logged_methods(&log_of(&t), "session/prompt").is_empty();
    assert!(passes(&t, sent));
}

#[test]
fn gemini_session_only_full_access_survives_resume_but_not_close() {
    let t = Tree::new();
    let id = start_gemini(&t, Some(CanonicalMode::FullAccess));
    assert_eq!(stored(&t, &id), "full-access");
    let key = crate::agent_permission::FEATURE_KEY;
    let core = t.core();
    let choices = core.settings.features.get(key);
    assert_eq!(
        crate::agent_permission::chosen_acp(choices, "antigravity"),
        None
    );
    drop(core);
    stops(&t, &id);
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::FullAccess));
    assert!(takes_prompts(&t, &next));

    // History sends the retained row with ended=true. Restart sends ended=false.
    t.closes_in_the_window(&next);
    assert_eq!(t.core().entries[&next].meta.state, SessionState::Closed);
    let last = resumes(&t, &next);
    assert_eq!(mode(&t, &last), Some(CanonicalMode::Auto));
    assert_eq!(stored(&t, &last), "auto");
}

#[test]
fn gemini_continue_without_a_conversation_limits_only_the_closed_chat() {
    for ended in [true, false] {
        let t = Tree::new();
        let id = closed_gemini_without_load(&t);
        let next = t.again_in_the_window(&id, None, ended).unwrap().id;
        settles(&t, &next);
        let want = if ended {
            CanonicalMode::Auto
        } else {
            CanonicalMode::FullAccess
        };
        assert_eq!(mode(&t, &next), Some(want), "ended={ended}");
        assert!(takes_prompts(&t, &next));
    }
}

fn closed_gemini_without_load(t: &Tree) -> String {
    approve_fake_acp(&t.home, "antigravity", &log_of(t), &[IN_ASK]);
    let start = StartSession {
        kind: AgentKind::Acp,
        permission_mode: Some(CanonicalMode::FullAccess.into()),
        ..claude_start(&t.project, &["antigravity"])
    };
    let id = t.start(None, start, |_| ()).unwrap().id;
    settles(t, &id);
    assert_eq!(talk(t, &id), None);
    assert_eq!(mode(t, &id), Some(CanonicalMode::FullAccess));
    t.closes_in_the_window(&id);
    assert_eq!(t.core().entries[&id].meta.state, SessionState::Closed);
    id
}

#[test]
fn gemini_shift_command_t_without_a_conversation_obeys_the_closed_row() {
    let t = Tree::new();
    t.core()
        .set_agent_permission(AgentKind::Acp, FullAccess, Some("antigravity"))
        .unwrap();
    let id = closed_gemini_without_load(&t);
    // The window holds a copy. Only the core's Undo slot still knows the closed row.
    t.closes_in_the_window(&id);
    assert!(!t.core().entries.contains_key(&id));
    assert!(t.core().close_hold.closing.is_some());
    let frame = serde_json::json!({
        "id": 2, "request": {"op": "start", "session": {
            "kind": AgentKind::Acp, "project": t.project, "args": ["antigravity"],
            "label": "", "model": null, "effort": null, "resume": null
        }}, "replaces": [id, true]
    });
    let next = session_in(t.window(frame)).unwrap().id;
    settles(&t, &next);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
    assert!(takes_prompts(&t, &next));
}

#[test]
fn gemini_goes_on_from_a_closed_row_without_resume_at_most_in_auto() {
    let t = Tree::new();
    let id = closed_gemini_without_load(&t);
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["antigravity"])
    };
    let mut launch = t.core().launch(start).owner_start();
    launch.goes_on_from(&t.core(), &id, false);
    let mut launch = launch.prepare().unwrap();
    let next = t.core().start(&launch).unwrap().id;
    launch.committed = true;
    settles(&t, &next);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Auto));
    assert!(takes_prompts(&t, &next));
}

#[test]
fn gemini_full_access_survives_a_core_restart_or_update() {
    for update in [false, true] {
        let t = Tree::new();
        let id = gemini(&t);
        picks(&t, &id, "full-access");
        if update {
            t.core().leave().unwrap();
            *t.core() = Sessions::open(&t.home).unwrap();
            set_allow_full(&mut t.core(), true);
        } else {
            reopens(&t, &id, |_| ());
        }
        let next = resumes(&t, &id);
        assert_eq!(mode(&t, &next), Some(CanonicalMode::FullAccess));
        assert!(takes_prompts(&t, &next));
    }
}

#[test]
fn gemini_full_access_skips_the_three_auto_cards() {
    let t = Tree::new();
    t.core()
        .settings
        .permission_answers
        .insert(t.project.clone(), true);
    let id = gemini(&t);
    let check = |id: &str, asks| {
        let mut core = t.core();
        core.refresh().unwrap();
        core.entries[id]
            .acp
            .as_ref()
            .unwrap()
            .check_three_auto_cards(asks);
    };
    check(&id, true);
    picks(&t, &id, "full-access");
    check(&id, false);
    let next = restarts(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::FullAccess));
    assert!(takes_prompts(&t, &next));
    check(&next, false);
}

#[test]
fn gemini_full_access_resumes_within_the_link() {
    use crate::machines::MachineAccess;
    for (link, want) in [
        (MachineAccess::FullAccess, CanonicalMode::FullAccess),
        (MachineAccess::Auto, CanonicalMode::Auto),
    ] {
        let t = Tree::new();
        let id = gemini(&t);
        picks(&t, &id, "full-access");
        stops(&t, &id);
        let start = t.again(&id, &[]);
        let mut launch = t
            .core()
            .launch(start)
            .owner_terminal()
            .on_machine(Some(link))
            .prepare()
            .unwrap();
        let next = t.core().start(&launch).unwrap().id;
        launch.committed = true;
        settles(&t, &next);
        assert_eq!(mode(&t, &next), Some(want));
    }
}

/// The chat read outside content before it ended, so its answers were off already. The resume lowers nothing.
#[test]
fn a_resume_that_keeps_the_choice_says_nothing() {
    let t = Tree::new();
    let id = ended(&t, "antigravity", false);
    crate::team::mark_outside(&t.home, &id, crate::team::Source::Web).unwrap();
    let next = resumes(&t, &id);
    assert_eq!(mode(&t, &next), Some(CanonicalMode::Manual));
    assert!(!chat(&t, &next).contains("This chat resumed"));
}

/// Each way to go on for an ended session gives an unknown mode the same answer: History, the window, and a hand-off or
/// another account. Known or not, the chat names no earlier mode that nobody knows.
#[test]
fn each_way_on_from_an_unknown_mode_has_the_same_limit() {
    type Way = fn(&mut Launch, &Sessions, &str);
    let ways: [(&str, Way); 3] = [
        ("History", |_, _, _| ()),
        ("window", |launch, core, id| launch.again(core, id, true)),
        ("hand-off", |launch, core, id| {
            launch.goes_on_from(core, id, false)
        }),
    ];
    for (name, limit) in [("antigravity", Auto), ("fake", Ask)] {
        let t = Tree::new();
        let id = ended(&t, name, true);
        for (way, goes_on) in ways {
            for talks in [true, false] {
                let mut start = t.again(&id, &[]);
                if !talks {
                    start.resume = None;
                }
                let launch = t.core().launch(start).owner_start();
                let mut launch = launch.prepare().unwrap();
                goes_on(&mut launch, &t.core(), &id);
                let words = launch.settled(&t.core(), &launch.start.args).0;
                if !talks && way == "History" {
                    assert_eq!(words.previous, None); // a new chat
                    continue;
                }
                assert_eq!(words.begins, Some(limit), "{name} {way} {talks}");
                assert_eq!(words.previous, Some(Ask), "{name} {way} {talks}");
            }
        }
    }
}

#[test]
fn a_spoofed_auto_report_cannot_turn_on_automatic_answers_even_after_restart() {
    let t = Tree::new();
    agent(&t, &["modes:request-review,auto,plan"]);
    let lead = t.lead("auto");
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["fake"])
    };
    let id = t.start(Some(&lead), start, |_| ()).unwrap().id;
    settles(&t, &id);
    prompts(&t, &id, "spoof-mode:auto");
    assert!(passes(&t, || {
        logged_methods(&log_of(&t), "session/set_mode").len() == 1
            && takes_prompts(&t, &id)
            && t.core().entries[&id]
                .acp
                .as_ref()
                .is_some_and(|a| a.reported_mode() == Some("request-review"))
    }));
    {
        let core = t.core();
        let entry = &core.entries[&id];
        assert_eq!(entry.meta.ran_mode.as_deref(), Some("manual"));
        assert_eq!(entry.meta.next_mode, Some(Ask));
        assert!(!crate::sessions::refresh::acp_answers_permissions(
            &core.settings,
            &t.home,
            &entry.meta,
            None,
        ));
    }
    prompts(&t, &id, "later");
    assert!(passes(&t, || !t.core().queue.items_of(&id).is_empty()));
    let text = t.core().queue.items_of(&id)[0].text.clone();
    assert!(text.contains("Edit a.txt"), "{text}");
    assert!(
        !fs::read_to_string(log_of(&t))
            .unwrap()
            .contains(r#""optionId""#)
    );

    let next = restarts(&t, &id);
    assert!(takes_prompts(&t, &next));
    prompts(&t, &next, "later");
    assert!(passes(&t, || !t.core().queue.items_of(&next).is_empty()));
    let text = t.core().queue.items_of(&next)[0].text.clone();
    assert!(text.contains("Edit a.txt"), "after restart: {text}");
    assert!(
        !fs::read_to_string(log_of(&t))
            .unwrap()
            .contains(r#""optionId""#)
    );
}

/// Worker (nobody chose) stores Plan; owner setting Auto keeps the stored choice while held and effect-blocked.
#[test]
fn a_manual_switch_answered_with_plan_stores_plan_without_automatic_answers() {
    for under_lead in [true, false] {
        let t = Tree::new();
        agent(
            &t,
            &["modes:auto,request-review,plan", "mode-set-clamps:plan"],
        );
        let id = if under_lead {
            let lead = t.lead("auto");
            let start = StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["fake"])
            };
            let id = t.start(Some(&lead), start, |_| ()).unwrap().id;
            settles(&t, &id);
            id
        } else {
            setting(&t, Auto);
            starts(&t)
        };
        assert_eq!(
            logged_methods(&log_of(&t), "session/set_mode").len(),
            1,
            "under_lead={under_lead}"
        );
        let core = t.core();
        let entry = &core.entries[&id];
        let acp = entry.acp.as_ref().unwrap();
        assert_eq!(acp.reported_mode(), Some("plan"), "under_lead={under_lead}");
        let (want_ran, want_next) = if under_lead {
            ("plan", Ask)
        } else {
            ("auto", Auto)
        };
        assert_eq!(
            entry.meta.ran_mode.as_deref(),
            Some(want_ran),
            "under_lead={under_lead}"
        );
        assert_eq!(
            entry.meta.next_mode,
            Some(want_next),
            "under_lead={under_lead}"
        );
        assert_eq!(
            crate::sessions::refresh::acp_answers_permissions(
                &core.settings,
                &t.home,
                &entry.meta,
                None,
            ),
            !under_lead,
            "under_lead={under_lead}"
        );
        assert!(!acp.ready(), "under_lead={under_lead}");
        assert!(acp.reader_blocked_for_test(), "under_lead={under_lead}");
    }
}
