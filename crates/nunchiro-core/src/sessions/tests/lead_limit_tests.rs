//! A start runs at most at the lowest mode of its lead and of each run above it, read again under the lock. A lead
//! that was resumed or replaced is found by its older ids.
use super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
use super::carry_over_tests::{setup_fake_agent, start_fake_session, switch_codex};
use super::own_mode_tests::{Own, child_start, own};
use super::*;
use crate::api::CanonicalMode;
use crate::api::PermissionChoice::{self, AcceptEdits, Ask, Auto, FullAccess};

const TALK: &str = "11111111-2222-4333-8444-555555555555";

/// A row of this Mac that `parent` started and that runs in `mode`.
fn row(
    core: &mut Sessions,
    project: &Path,
    id: &str,
    parent: Option<&str>,
    mode: PermissionChoice,
) {
    let mut meta =
        crate::sessions::tests_seed_meta(id, AgentKind::Claude, project, false, false, None);
    meta.parent = parent.map(String::from);
    meta.start_mode = Some(mode);
    core.insert_test_entry(meta);
}

fn meta<'a>(core: &'a mut Sessions, id: &str) -> &'a mut Session {
    &mut core.entries.get_mut(id).unwrap().meta
}

/// The worker `lead` in Auto, under `parent`.
fn worker(parent: Option<&str>) -> Own {
    let mut own = own(AgentKind::Claude, Some(Auto), None);
    meta(&mut own.core, "lead").parent = parent.map(String::from);
    own
}

fn above(own: &mut Own, id: &str, parent: Option<&str>, mode: PermissionChoice) {
    let project = own.project.clone();
    row(&mut own.core, &project, id, parent, mode);
}

/// The highest mode that a Claude child of `own.lead` may name.
fn child_mode(own: &Own) -> Option<PermissionChoice> {
    let modes = [
        ("auto", Auto),
        ("acceptEdits", AcceptEdits),
        ("manual", Ask),
    ];
    modes.into_iter().find_map(|(word, mode)| {
        let start = own.child(AgentKind::Claude, &["--permission-mode", word]);
        let refused = start.as_ref().err();
        assert!(refused.is_none_or(|e| e.starts_with("caps_escalation_denied: ")));
        start.is_ok().then_some(mode)
    })
}

fn ended(core: &mut Sessions, id: &str, kind: AgentKind) {
    let _ = core.queue.register(id, kind, queue::now_ms());
    let meta = meta(core, id);
    meta.kind = kind;
    meta.state = SessionState::Exited;
    meta.agent_session_id = Some(TALK.into());
}

fn resume(kind: AgentKind, project: &Path, args: &[&str]) -> StartSession {
    StartSession {
        resume: Some(TALK.into()),
        ..child_start(kind, project, args)
    }
}

#[test]
fn a_child_is_held_to_each_run_above_its_starter() {
    let mut own = worker(Some("boss"));
    above(&mut own, "boss", Some("top"), Auto);
    above(&mut own, "top", None, Auto);
    assert_eq!(child_mode(&own), Some(Auto));
    meta(&mut own.core, "top").start_mode = Some(Ask);
    assert_eq!(child_mode(&own), Some(Ask));
    let codex = own.prepared(AgentKind::Codex, &[]);
    assert_eq!(codex.stated_mode(), Some(Ask), "{:?}", codex.permission);
    // A mode that is not known limits as Manual does.
    meta(&mut own.core, "top").start_mode = None;
    assert_eq!(child_mode(&own), Some(Ask));
}

#[test]
fn an_acp_child_is_held_to_its_lead() {
    let mut own = worker(Some("boss"));
    above(&mut own, "boss", None, Ask);
    let log = own.home.join("agent.log");
    let modes = [
        "modes:request-review,accept-edits,auto,turbo",
        "--mode",
        "accept-edits",
    ];
    approve_fake_acp(&own.home, "fake", &log, &modes);
    let launch = own.prepared(AgentKind::Acp, &["fake"]);
    let lead = own.lead.clone();
    let id = own.core.start_granted(&lead, &launch, false).unwrap().id;
    // The mode in the agent's own entry is taken out: its words name none now.
    let acp = own.core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(acp.strict_mode_ceiling(), Some(CanonicalMode::Manual));
    assert_eq!(
        acp.effective_ran_mode(Some("auto")).as_deref(),
        Some("auto")
    );
    let _ = own.core.stop();
}

#[test]
fn a_run_above_that_is_lowered_during_the_preparation_counts() {
    let mut own = worker(Some("boss"));
    above(&mut own, "boss", None, Auto);
    let launch = own.prepared(AgentKind::Claude, &["--permission-mode", "auto"]);
    meta(&mut own.core, "boss").start_mode = Some(Ask);
    let lead = own.lead.clone();
    let started = own.core.start_granted(&lead, &launch, false).unwrap();
    assert_eq!(started.start_mode, Some(Ask));
    let _ = own.core.stop();
}

#[test]
fn a_lead_without_a_row_counts_as_manual_and_no_lead_is_no_limit() {
    assert_eq!(child_mode(&worker(None)), Some(Auto));
    assert_eq!(child_mode(&worker(Some("dropped"))), Some(Ask));
    // A lead on another Mac never had a row here.
    let far = "11111111-2222-4333-8444-555555555555-far";
    assert_eq!(child_mode(&worker(Some(far))), Some(Auto));
    // The user's own Shell tab limits nothing; a Shell tab of an agent passes the limit on.
    let mut own = worker(Some("shell"));
    above(&mut own, "shell", None, Ask);
    meta(&mut own.core, "shell").kind = AgentKind::Shell;
    assert_eq!(child_mode(&own), Some(Auto));
    above(&mut own, "boss", None, Ask);
    meta(&mut own.core, "shell").parent = Some("boss".into());
    assert_eq!(child_mode(&own), Some(Ask));
}

#[test]
fn a_session_from_the_users_shell_stays_free_when_the_shell_is_gone() {
    let mut own = own(AgentKind::Shell, None, None);
    let lead = own.lead.clone();
    let launch = own.prepared(AgentKind::Claude, &["--permission-mode", "auto"]);
    let id = own.core.start_granted(&lead, &launch, false).unwrap().id;
    own.core.entries.remove("lead");
    let saved = Sessions::open(&own.home).unwrap();
    for core in [&own.core, &saved] {
        assert_eq!(core.entries[&id].meta.parent.as_deref(), Some("lead"));
        let caller = crate::grants::Caller {
            id: id.clone(),
            project: own.project.clone(),
        };
        let start = child_start(
            AgentKind::Claude,
            &own.project,
            &["--permission-mode", "auto"],
        );
        assert!(core.launch_as(Some(&caller), start, false).is_ok());
    }
    drop(saved);
    let _ = own.core.stop();
}

#[test]
fn a_resume_by_the_user_is_held_to_the_lead() {
    for kind in [AgentKind::Claude, AgentKind::Codex, AgentKind::Acp] {
        let mut own = own(AgentKind::Claude, Some(Ask), None);
        approve_fake_acp(&own.home, "fake", &own.home.join("agent.log"), &[]);
        above(&mut own, "w", Some("lead"), Auto);
        ended(&mut own.core, "w", kind);
        let w = meta(&mut own.core, "w");
        w.ran_mode = Some("auto".into());
        let acp = kind == AgentKind::Acp;
        w.acp_agent = acp.then(|| "fake".into());
        let name: &[&str] = if acp { &["fake"] } else { &[] };
        let start = resume(kind, &own.project, name);
        let mut launch = own.core.launch(start).owner_start().prepare().unwrap();
        let id = own.core.start(&launch).unwrap().id;
        launch.committed = true;
        if acp {
            let run = own.core.entries[&id].acp.as_ref().unwrap();
            assert_eq!(run.strict_mode_ceiling(), Some(CanonicalMode::Manual));
        } else {
            assert_eq!(launch.stated_mode(), Some(Ask), "{kind:?}");
        }
        let parent = own.core.entries[&id].meta.parent.clone();
        assert_eq!(parent.as_deref(), Some("lead"), "{kind:?}");
        // Its own workers name the run before it.
        meta(&mut own.core, "lead").start_mode = Some(Auto);
        above(&mut own, "child", Some("w"), Auto);
        let m = meta(&mut own.core, &id);
        assert_eq!(m.lineage.line.as_deref(), Some("w"), "{kind:?}");
        (m.start_mode, m.ran_mode) = (Some(AcceptEdits), None);
        if acp {
            own.core.refresh().unwrap();
        }
        own.core.entries.remove("w");
        own.lead.id = "child".into();
        // This ACP agent reports no mode, which limits as Manual does.
        let want = if acp { Ask } else { AcceptEdits };
        assert_eq!(child_mode(&own), Some(want), "{kind:?}");
        let _ = own.core.stop();
    }
}

#[test]
fn a_run_that_an_agent_resumed_leads_no_older_worker() {
    let mut own = own(AgentKind::Claude, Some(Auto), None);
    above(&mut own, "a", None, Auto);
    ended(&mut own.core, "a", AgentKind::Claude);
    above(&mut own, "w", Some("a"), Auto);
    let lead = own.lead.clone();
    let start = resume(AgentKind::Claude, &own.project, &[]);
    let launch = own.core.launch_as(Some(&lead), start, false).unwrap();
    let mut launch = launch.prepare().unwrap();
    own.core.start_granted(&lead, &launch, false).unwrap();
    launch.committed = true;
    assert!(!own.core.entries.contains_key("a"));
    own.lead.id = "w".into();
    assert_eq!(child_mode(&own), Some(Ask));
    let _ = own.core.stop();
}

#[test]
fn a_model_switch_is_held_to_the_lead() {
    let own = own(AgentKind::Claude, Some(Auto), None);
    setup_fake_agent(&own.home, AgentKind::Codex);
    let (home, project) = (own.home.clone(), own.project.clone());
    let mut core = own.core;
    let codex = AgentKind::Codex;
    let id = start_fake_session(&mut core, &project, codex, "w", Some("gpt-5"), Some("lead"));
    let entry = core.entries.get_mut(&id).unwrap();
    entry.permission = vec![];
    entry.args = Some(vec!["--approve-for-me".into()]);
    meta(&mut core, "lead").start_mode = Some(Ask);
    let registry = std::sync::Mutex::new(core);
    let reply = switch_codex(&registry, &id, "gpt-6-luna").unwrap();
    let Reply::Started { session, .. } = reply else {
        panic!("{reply:?}")
    };
    let mut core = registry.into_inner().unwrap();
    assert_eq!(session.parent.as_deref(), Some("lead"));
    assert_eq!(core.entries[&session.id].meta.start_mode, Some(Ask));
    let kept = core.entries[&session.id].args.clone().unwrap();
    assert!(!kept.iter().any(|a| a == "--approve-for-me"), "{kept:?}");
    let _ = core.stop();
    drop((core, home));
}

/// Moves the Codex session `id` of account x-one to x-two; `meanwhile` runs during the preparation, off the lock.
fn move_account(
    core: Sessions,
    home: &Path,
    id: &str,
    meanwhile: impl FnOnce(&mut Sessions) + 'static,
) -> (Sessions, String) {
    let mut listed = "version = 1\n".to_string();
    for (id, label) in [("xa", "x-one"), ("xb", "x-two")] {
        fs::create_dir_all(home.join("accounts/codex").join(id)).unwrap();
        listed += &format!("[[accounts]]\nagent = \"codex\"\nid = \"{id}\"\nlabel = \"{label}\"\n");
    }
    fs::write(home.join("accounts.toml"), listed).unwrap();
    let registry = std::sync::Arc::new(std::sync::Mutex::new(core));
    let other = registry.clone();
    IN_PREPARE.set(Some(Box::new(move || {
        meanwhile(&mut other.lock().unwrap())
    })));
    let reply = failover::serve(&registry, None, id, Some("x-two".into()), None).unwrap();
    let Reply::Started { session, .. } = reply else {
        panic!("{reply:?}")
    };
    let core = std::sync::Arc::into_inner(registry).unwrap();
    (core.into_inner().unwrap(), session.id)
}

fn codex_on_x_one(own: &mut Own, id: &str) {
    let folder = own.home.join("accounts/codex/xa");
    let entry = own.core.entries.get_mut(id).unwrap();
    entry.meta.kind = AgentKind::Codex;
    entry.meta.state = SessionState::Exited;
    entry.meta.account = Some("x-one".into());
    entry.meta.config_dir = Some(folder);
    entry.args = Some(vec![]);
}

#[test]
fn an_account_move_is_held_to_the_lead_that_the_worker_has_then() {
    let mut own = own(AgentKind::Claude, Some(Auto), None);
    above(&mut own, "other", None, Ask);
    above(&mut own, "w", Some("lead"), Auto);
    codex_on_x_one(&mut own, "w");
    let words = vec!["-a".to_string(), "never".into()];
    own.core.entries.get_mut("w").unwrap().args = Some(words);
    // The worker gets another lead while its next run is prepared.
    let (mut core, id) = move_account(own.core, &own.home, "w", |core| {
        meta(core, "w").parent = Some("other".into());
    });
    let entry = &core.entries[&id];
    assert_eq!(entry.meta.parent.as_deref(), Some("other"));
    assert_eq!(entry.meta.start_mode, Some(Ask), "{:?}", entry.permission);
    let kept = entry.args.clone().unwrap();
    assert!(!kept.iter().any(|a| a == "never"), "{kept:?}");
    let _ = core.stop();
}

#[test]
fn a_worker_of_a_lead_that_moved_and_was_resumed_reads_the_last_run() {
    let mut own = own(AgentKind::Claude, Some(Auto), None);
    above(&mut own, "a", None, Auto);
    codex_on_x_one(&mut own, "a");
    above(&mut own, "w", Some("a"), Auto);
    let (core, b) = move_account(own.core, &own.home, "a", |_| ());
    own.core = core;
    own.lead.id = "w".into();
    let run = own.core.entries.get_mut(&b).unwrap();
    if let Some(pty) = run.pty.as_mut() {
        let _ = pty.stop();
    }
    run.pty = None;
    ended(&mut own.core, &b, AgentKind::Codex);
    let start = resume(AgentKind::Codex, &own.project, &[]);
    let mut launch = own.core.launch(start).owner_start().prepare().unwrap();
    let c = own.core.start(&launch).unwrap().id;
    launch.committed = true;
    assert!(!own.core.entries.contains_key(&b));
    let m = meta(&mut own.core, &c);
    (m.start_mode, m.ran_mode) = (Some(Ask), None);
    assert_eq!(child_mode(&own), Some(Ask));
    let _ = own.core.stop();
}

#[test]
fn a_restart_without_a_conversation_keeps_the_lead() {
    let mut own = own(AgentKind::Claude, Some(Ask), None);
    above(&mut own, "w", Some("lead"), Auto);
    let entry = own.core.entries.get_mut("w").unwrap();
    entry.args = Some(vec!["--permission-mode".into(), "auto".into()]);
    entry.meta.state = SessionState::Exited;
    entry.meta.problem = Some(crate::problems::Problem {
        case: crate::problems::Case::Unexpected,
        cause: "Agent stopped".into(),
        reset: None,
        details: String::new(),
    });
    let registry = std::sync::Mutex::new(own.core);
    let fix = crate::problems::Fix::Restart;
    let reply = handoff_acp::problem_fix(&registry, None, "w", fix).unwrap();
    let Reply::Started { session, .. } = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(session.parent.as_deref(), Some("lead"));
    assert_eq!(session.start_mode, Some(Ask));
    let _ = registry.lock().unwrap().stop();
}

#[test]
fn a_new_conversation_of_a_teammate_is_held_to_its_lead() {
    for (parent, want) in [(None, Auto), (Some("lead".to_string()), Ask)] {
        let mut own = own(AgentKind::Claude, Some(Ask), None);
        own.core
            .set_agent_permission(AgentKind::Claude, Auto, None)
            .unwrap();
        let mate = serde_json::json!({
            "id": "", "name": "Helper", "job": "Helps.", "kind": "claude", "project": own.project,
        });
        let team = crate::team::Team::open(&own.home);
        let mates = team.save(None, serde_json::from_value(mate).unwrap());
        let mate = mates.unwrap()[0].id.clone();
        let registry = std::sync::Mutex::new(own.core);
        let opener = crate::team::Opener::Fresh(parent.clone(), None);
        let opened = crate::team::open_seat(&registry, &mate, None, None, opener).unwrap();
        assert_eq!(opened.session.parent, parent);
        assert_eq!(opened.session.start_mode, Some(want), "{parent:?}");
        let _ = registry.lock().unwrap().stop();
    }
}

#[test]
fn a_session_that_takes_the_workers_of_a_lead_stands_for_it() {
    let mut own = worker(Some("old"));
    above(&mut own, "boss", None, Auto);
    above(&mut own, "old", Some("boss"), Auto);
    above(&mut own, "new", Some("boss"), Ask);
    assert_eq!(child_mode(&own), Some(Auto));
    let named = |rule: &mut crate::ledger::Place| {
        rule.coordinator = Some("old".into());
        Ok(())
    };
    let ledger = crate::ledger::Ledger::open(&own.home);
    ledger.set_rule(&own.project, named).unwrap();
    own.core.take_role(&own.project, "old", "new").unwrap();
    own.core.wake_parents();
    let line = |own: &mut Own, id: &str| meta(&mut own.core, id).lineage.line.clone();
    assert_eq!(line(&mut own, "old"), line(&mut own, "new"));
    assert_eq!(own.core.grants.parents["new"], "boss");
    assert_eq!(meta(&mut own.core, "lead").parent.as_deref(), Some("new"));
    // A worker that has ended keeps the name of the old lead and is held all the same.
    meta(&mut own.core, "lead").parent = Some("old".into());
    assert_eq!(child_mode(&own), Some(Ask));
}

#[test]
fn a_home_seat_goes_down_with_the_lead_of_its_new_conversation() {
    let mut own = own(AgentKind::Claude, Some(Auto), None);
    let key = crate::home_lock::MODE_KEY.to_string();
    let edits = serde_json::json!("accept-edits");
    own.core.settings.features.insert(key, edits);
    let mate = serde_json::json!({"id": "", "name": "Helper", "job": "Helps.", "kind": "claude"});
    let team = crate::team::Team::open(&own.home);
    let mates = team.save(None, serde_json::from_value(mate).unwrap());
    let mate = mates.unwrap()[0].id.clone();
    let registry = std::sync::Arc::new(std::sync::Mutex::new(own.core));
    for (lowered, mode, want) in [(false, "accept-edits", AcceptEdits), (true, "ask", Ask)] {
        if lowered {
            crate::sessions::launch_plan::tests::lower_in_prepare(&registry, "lead");
        }
        let opener = crate::team::Opener::Fresh(Some("lead".into()), None);
        let seat = crate::team::open_seat(&registry, &mate, None, None, opener)
            .unwrap()
            .session;
        assert_eq!(seat.home_mode.as_deref(), Some(mode));
        assert_eq!(seat.start_mode, Some(want));
        // The lock of the seat does not depend on its mode.
        let words = registry.lock().unwrap().entries[&seat.id]
            .permission
            .clone();
        let tools = |flag: &str| words.iter().filter(|w| w.starts_with(flag)).count();
        let lock = ["--permission-mode", "--tools=", "--disallowedTools="].map(tools);
        assert_eq!(lock, [1, 1, 1], "{words:?}");
        registry.lock().unwrap().end_seat(&seat.id).unwrap();
    }
    let _ = registry.lock().unwrap().stop();
}

#[test]
fn an_acp_agent_in_a_mode_without_a_known_name_goes_to_the_one_it_offers() {
    let mut own = own(AgentKind::Claude, Some(Ask), None);
    let log = own.home.join("agent.log");
    approve_fake_acp(&own.home, "fake", &log, &["modes:build,default"]);
    let launch = own.prepared(AgentKind::Acp, &["fake"]);
    let lead = own.lead.clone();
    let id = own.core.start_granted(&lead, &launch, false).unwrap().id;
    let asks =
        |c: &mut Sessions| c.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("default");
    wait_step(&mut own.core, asks, "the offered mode");
    let _ = own.core.stop();
}

#[test]
fn an_acp_lead_that_reports_a_lower_mode_limits_its_child() {
    let mut own = own(AgentKind::Claude, Some(FullAccess), None);
    let log = own.home.join("agent.log");
    approve_fake_acp(
        &own.home,
        "fake",
        &log,
        &["modes:request-review,accept-edits,auto,turbo"],
    );
    let start = child_start(AgentKind::Acp, &own.project, &["fake"]);
    let launch = own.core.launch(start).owner_start().prepare().unwrap();
    let id = own.core.start(&launch).unwrap().id;
    let ready = |c: &mut Sessions, id: &str| c.entries[id].acp.as_ref().is_some_and(|a| a.ready());
    wait_step(&mut own.core, |c| ready(c, &id), "ready");
    meta(&mut own.core, &id).ran_mode = Some("accept-edits".into());
    own.lead.id = id.clone();
    let send = |core: &mut Sessions, text: &str| {
        core.send("user", &id, text.into(), vec!["enter".into()], false)
            .unwrap();
        core.deliver().unwrap();
    };
    let shows = |c: &mut Sessions, want| {
        c.snapshot_session(&c.entries[&id].meta.clone())
            .canonical_mode
            == Some(want)
    };
    send(&mut own.core, "spoof-mode:accept-edits");
    wait_step(
        &mut own.core,
        |c| ready(c, &id) && shows(c, CanonicalMode::AcceptEdits),
        "edits",
    );
    let edits = ["--permission-mode", "acceptEdits"];
    let launch = own
        .child(AgentKind::Claude, &edits)
        .unwrap()
        .prepare()
        .unwrap();
    send(&mut own.core, "spoof-mode:request-review");
    // The report waits in the pipe; the start reads it first.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(shows(&mut own.core, CanonicalMode::AcceptEdits));
    let lead = own.lead.clone();
    let started = own.core.start_granted(&lead, &launch, false).unwrap();
    assert_eq!(started.start_mode, Some(Ask));
    let _ = own.core.stop();
}
