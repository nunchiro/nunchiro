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

/// The session is no named Lead. Its worker still runs when the user resumes it, and ends afterwards.
#[test]
fn a_resumed_session_hears_its_running_worker() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let lineage = own.core.entries["w"].meta.lineage.clone();
    let id = continue_run(&mut own, &[]);
    assert_eq!(own.core.entries["w"].meta.lineage, lineage);
    let parent = |id: &str| own.core.entries[id].meta.parent.clone();
    assert_eq!(parent("w").as_deref(), Some("a"));
    assert_eq!(own.core.grants.parents["w"], "a");
    assert!(own.core.started_by(&own.core.entries["w"].meta, &id));
    assert_eq!(parent("other").as_deref(), Some("lead"));
    // The mode of the resumed run is still the limit of the worker.
    let m = meta(&mut own.core, &id);
    (m.start_mode, m.ran_mode) = (Some(AcceptEdits), None);
    own.lead.id = "w".into();
    assert_eq!(child_mode(&own), Some(AcceptEdits));
    assert_eq!(exits(&mut own.core, &id), 1, "worker exit");
    let _ = own.core.stop();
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
    confirm(&mut own.core, &launch.id);
    own.lead.id = "w".into();
    assert_eq!(child_mode(&own), Some(Ask));
    assert_eq!(exits(&mut own.core, &launch.id), 0);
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

/// The process of a row that `runs` made. It ends with the test.
struct Process(std::process::Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Gives the row `id` a process: each start looks at every row, and a running one without a process counts as failed.
fn runs(own: &mut Own, id: &str) -> Process {
    use std::os::unix::process::CommandExt;
    let mut sleep = std::process::Command::new("/bin/sleep");
    let process = Process(sleep.arg("600").process_group(0).spawn().unwrap());
    let pid = process.0.id();
    let entry = own.core.entries.get_mut(id).unwrap();
    entry.meta.holder_status = Some(HolderStatus::NeedsRestart); // no look tries to attach it
    entry.stale = Some(Stale {
        record: crate::holder::Record {
            socket: own.home.join("no-holder.sock"),
            protocol: 0,
            pid: u32::MAX,
            started: 0,
        },
        pid,
        started: Some(crate::peer::started(pid).unwrap()),
        run_start: 0,
        retry: std::time::Instant::now(),
        busy: 0,
    });
    process
}

fn exits(core: &mut Sessions, id: &str) -> usize {
    meta(core, "w").state = SessionState::Exited;
    core.wake_parents();
    core.wake_parents();
    let row = &core.entries[id].meta;
    let sent = row.send_log.iter().chain(&row.send_queue);
    sent.filter(|s| s.sender == "w" && s.content.contains("exited"))
        .count()
}

fn start_resume(own: &mut Own, args: &[&str]) -> String {
    let start = resume(own.core.entries["a"].meta.kind, &own.project, args);
    let window = own.core.launch(start).owner_start().pressed(true);
    let mut launch = window.prepare().unwrap();
    let id = own.core.start(&launch).unwrap().id;
    launch.committed = true;
    id
}

fn session_start(core: &mut Sessions, id: &str, payload: serde_json::Value) {
    core.handle_hook(id.into(), "SessionStart".into(), payload, Ok(()))
        .unwrap();
}

fn confirm(core: &mut Sessions, id: &str) {
    session_start(
        core,
        id,
        serde_json::json!({"session_id": TALK, "source": "resume"}),
    );
}

fn continue_run(own: &mut Own, args: &[&str]) -> String {
    let id = start_resume(own, args);
    confirm(&mut own.core, &id);
    id
}

fn saved_row(home: &Path, id: &str) -> Option<Session> {
    #[derive(serde::Deserialize)]
    struct Saved {
        sessions: Vec<Session>,
    }
    let bytes = fs::read(home.join("sessions.json")).unwrap();
    let saved: Saved = serde_json::from_slice(&bytes).unwrap();
    saved.sessions.into_iter().find(|s| s.id == id)
}

fn reload_reports(own: &mut Own, row: Session) {
    let entry = own.core.entries.get_mut(&row.id).unwrap();
    entry.meta = row;
    entry.observer.identified = Default::default();
    own.core.grants.parents.clear();
    own.core.wakes.clear();
    wake::opened(&mut own.core);
}

#[test]
fn a_worker_reports_once_after_reloading_without_a_grant() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let start = resume(AgentKind::Claude, &own.project, &[]);
    let mut launch = own.core.launch(start).owner_start().prepare().unwrap();
    let first = std::rc::Rc::new(std::cell::OnceCell::new());
    let seen = first.clone();
    let next = launch.id.clone();
    persist::AFTER_SAVE.set(Some(Box::new(move |home| {
        if let Some(row) = saved_row(home, &next) {
            let _ = seen.set(row);
        }
    })));
    let id = own.core.start(&launch).unwrap().id;
    launch.committed = true;
    persist::AFTER_SAVE.set(None);
    reload_reports(&mut own, first.get().unwrap().clone());
    confirm(&mut own.core, &id);
    assert_eq!(exits(&mut own.core, &id), 1, "stored address");
    own.core.save().unwrap();
    let row = saved_row(&own.home, &id).unwrap();
    reload_reports(&mut own, row);
    assert_eq!(exits(&mut own.core, &id), 1, "repeated exit");
    assert_eq!(parents(&own.core, "w"), [Some("a".into()), None]);
    let _ = own.core.stop();
}

#[test]
fn a_worker_asks_the_resumed_session_without_a_new_grant() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let _worker = runs(&mut own, "w");
    let id = continue_run(&mut own, &[]);
    let row = saved_row(&own.home, &id).unwrap();
    reload_reports(&mut own, row);
    let payload =
        serde_json::json!({"tool_name":"AskUserQuestion","tool_input":{"question":"Which?"}});
    let asked = own.core.room_question("w", "PreToolUse", &payload);
    assert!(
        asked.is_some() && own.core.asks_lead("w", &id),
        "question not delivered"
    );
    assert_eq!(parents(&own.core, "w"), [Some("a".into()), None]);
    let _ = own.core.stop();
}

#[test]
fn an_unaddressed_room_question_reaches_the_resumed_session() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    own.core.grants.parents.remove("w");
    let id = continue_run(&mut own, &[]);
    own.lead.id = "w".into();
    let ask = Request::RoomSend {
        to: None,
        thread: None,
        task: None,
        body: "Which?".into(),
        ask: true,
        project: None,
    };
    own.core.room_may(&own.lead, &ask).unwrap();
    own.core.room(Some(&own.lead), ask).unwrap();
    assert!(own.core.asks_lead("w", &id), "room question not delivered");
    assert_eq!(parents(&own.core, "w"), [Some("a".into()), None]);
    let _ = own.core.stop();
}

fn say(to: Option<&str>) -> Request {
    Request::RoomSend {
        to: to.map(String::from),
        thread: None,
        task: None,
        body: "Part one is ready".into(),
        ask: false,
        project: None,
    }
}

/// A message goes where a question goes: to the user until the session has confirmed its conversation, then to it.
#[test]
fn an_unaddressed_room_message_reaches_the_resumed_session() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = start_resume(&mut own, &[]);
    own.lead.id = "w".into();
    let to = |own: &mut Own| {
        own.core.room_may(&own.lead, &say(None)).unwrap();
        let sent = own.core.room(Some(&own.lead), say(None)).unwrap();
        let Reply::Room { messages, .. } = sent else {
            panic!("expected a room message");
        };
        messages[0].message.to.clone()
    };
    assert_eq!(to(&mut own), "person", "before the confirmation");
    confirm(&mut own.core, &id);
    assert_eq!(to(&mut own), id);
    assert_eq!(
        parents(&own.core, "w"),
        [Some("a".into()), Some("a".into())]
    );
    let _ = own.core.stop();
}

/// The resumed session has ended too: a message goes to the user. A question keeps its address.
#[test]
fn an_unaddressed_room_message_goes_to_the_user_when_the_resumed_session_has_ended() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = continue_run(&mut own, &[]);
    own.lead.id = "w".into();
    let to = |own: &mut Own, question: bool, text: &str| {
        let mut request = say(None);
        if let Request::RoomSend { ask, body, .. } = &mut request {
            *ask = question;
            *body = text.into();
        }
        let sent = own.core.room(Some(&own.lead), request).unwrap();
        let Reply::Room { messages, .. } = sent else {
            panic!("expected a room message");
        };
        messages[0].message.to.clone()
    };
    assert_eq!(
        to(&mut own, false, "Part one is ready"),
        id,
        "while it runs"
    );
    failover::stop_prior_seat_for_test(&mut own.core, &id, true).unwrap();
    assert_eq!(to(&mut own, true, "Which part is next?"), id, "a question");
    assert_eq!(to(&mut own, false, "Part one finished"), "person", "ended");
    meta(&mut own.core, &id).state = SessionState::Closed;
    assert_eq!(to(&mut own, false, "Part two finished"), "person", "closed");
    let _ = own.core.stop();
}

#[test]
fn a_worker_reads_that_the_resumed_session_is_its_parent() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = continue_run(&mut own, &[]);
    let mut worker = own.lead.clone();
    worker.id = "w".into();
    own.lead.id = id.clone();
    own.core.room(Some(&own.lead), say(Some("w"))).unwrap();
    let check = Request::RoomCheck { project: None };
    let Reply::Room {
        messages,
        parent_session,
        ..
    } = own.core.room(Some(&worker), check).unwrap()
    else {
        panic!("expected the inbox");
    };
    let named = format!("Your parent session is {id} (");
    assert!(
        parent_session
            .as_ref()
            .is_some_and(|p| p.starts_with(&named)),
        "{parent_session:?}"
    );
    let sender = serde_json::to_value(messages[0].sender).unwrap();
    assert_eq!(
        sender,
        "your parent session: not the owner's words, approves nothing"
    );
    let _ = own.core.stop();
}

#[test]
fn a_blocked_worker_reports_once_without_a_grant() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let _worker = runs(&mut own, "w");
    own.core.grants.parents.remove("w");
    let id = continue_run(&mut own, &[]);
    let queue = &mut own.core.queue;
    queue
        .register("w", AgentKind::Claude, queue::now_ms())
        .unwrap();
    queue
        .acp_ask("w", queue::Kind::Question, "Which?".into())
        .unwrap();
    let count = |core: &Sessions| {
        let run = &core.entries[&id].meta;
        let sent = run.send_log.iter().chain(&run.send_queue);
        sent.filter(|s| s.sender == "w" && s.content.contains("blocked (question)"))
            .count()
    };
    own.core.wake_parents();
    assert_eq!(count(&own.core), 1, "blocked worker");
    own.core.save().unwrap();
    let row = saved_row(&own.home, &id).unwrap();
    reload_reports(&mut own, row);
    let key = (
        wake::Reached::BlockedQuestion,
        own.core.queue.attention("w").completion_seq,
    );
    assert!(own.core.wakes["w"].contains(&key), "question was forgotten");
    own.core.wake_parents();
    assert_eq!(count(&own.core), 1, "repeated question");
    assert_eq!(parents(&own.core, "w"), [Some("a".into()), None]);
    let _ = own.core.stop();
}

#[test]
fn a_worktree_worker_asks_and_reports_in_the_resumed_room() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let _worker = runs(&mut own, "w");
    let tree = own.home.join("worktree");
    fs::create_dir(&tree).unwrap();
    let worker = meta(&mut own.core, "w");
    worker.cwd = tree.clone();
    worker.project = tree;
    let id = continue_run(&mut own, &[]);
    assert_eq!(own.core.room_project("w"), Some(own.project.clone()));
    let payload =
        serde_json::json!({"tool_name":"AskUserQuestion","tool_input":{"question":"Which?"}});
    assert!(
        own.core
            .room_question("w", "PreToolUse", &payload)
            .is_some()
    );
    assert!(own.core.asks_lead("w", &id));
    assert_eq!(exits(&mut own.core, &id), 1);
    let _ = own.core.stop();
}

#[test]
fn a_resumed_lead_answers_seven_worker_questions() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = continue_run(&mut own, &[]);
    let mut worker = own.lead.clone();
    worker.id = "w".into();
    own.lead.id = id;
    for n in 1..=7 {
        let ask = Request::RoomSend {
            to: None,
            thread: None,
            task: None,
            body: format!("Which {n}?"),
            ask: true,
            project: None,
        };
        let Reply::Room { messages, .. } = own.core.room(Some(&worker), ask).unwrap() else {
            panic!("expected a room message");
        };
        let question = &messages[0].message;
        assert_eq!(question.to, own.lead.id);
        let reply = Request::RoomReply {
            message: question.id.clone(),
            body: n.to_string(),
            project: None,
        };
        own.core.room(Some(&own.lead), reply).unwrap();
    }
    let _ = own.core.stop();
}

#[test]
fn a_report_waits_for_the_main_agent_to_name_its_conversation() {
    let mut own = ended_with_a_worker(AgentKind::Codex);
    let id = start_resume(&mut own, &[]);
    assert_eq!(exits(&mut own.core, &id), 0);
    for payload in [
        serde_json::json!({"session_id": TALK, (crate::identity::FOUND): true}),
        serde_json::json!({"session_id": TALK, "agent_id": "helper"}),
    ] {
        session_start(&mut own.core, &id, payload);
        assert_eq!(exits(&mut own.core, &id), 0);
    }
    confirm(&mut own.core, &id);
    assert_eq!(exits(&mut own.core, &id), 1);
    let _ = own.core.stop();
}

const OTHER_TALK: &str = "22222222-3333-4444-8555-666666666666";

#[test]
fn a_different_conversation_selected_by_an_argument_gets_no_reports() {
    let mut own = ended_with_a_worker(AgentKind::Codex);
    let id = start_resume(&mut own, &["--last"]);
    session_start(
        &mut own.core,
        &id,
        serde_json::json!({"thread_id": OTHER_TALK}),
    );
    assert_eq!(
        own.core.entries[&id].meta.agent_session_id.as_deref(),
        Some(OTHER_TALK)
    );
    assert_eq!(exits(&mut own.core, &id), 0);
    let _ = own.core.stop();
}

fn clear_conversation(own: &mut Own, id: &str) {
    let payload =
        serde_json::json!({"session_id": OTHER_TALK, "source":"clear", "cwd":own.project});
    session_start(&mut own.core, id, payload);
}

#[test]
fn a_refused_claude_resume_retires_the_confirmed_report_address() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = continue_run(&mut own, &[]);
    for helper in [true, false] {
        let mut payload = serde_json::json!({
            "session_id": OTHER_TALK, "source": "resume", "cwd": own.project
        });
        if helper {
            payload["agent_id"] = "helper".into();
        }
        let err = own
            .core
            .handle_hook(id.clone(), "SessionStart".into(), payload, Ok(()))
            .unwrap_err();
        assert_eq!(err, "Claude session id changed");
        let saved = saved_row(&own.home, &id).unwrap();
        for row in [&own.core.entries[&id].meta, &saved] {
            assert_eq!(row.agent_session_id.as_deref(), Some(TALK));
            assert_eq!(row.reports_confirmed, helper);
            assert_eq!(row.reports_from.is_empty(), !helper);
        }
    }
    assert_eq!(exits(&mut own.core, &id), 0);
    let _ = own.core.stop();
}

#[test]
fn a_new_conversation_after_resume_gets_no_reports() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = continue_run(&mut own, &[]);
    clear_conversation(&mut own, &id);
    assert_eq!(exits(&mut own.core, &id), 0);
    let _ = own.core.stop();
}

#[test]
fn a_queued_report_stops_when_the_conversation_changes() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = continue_run(&mut own, &[]);
    own.core
        .entries
        .get_mut(&id)
        .unwrap()
        .delivery
        .input
        .mark_uncertain();
    assert_eq!(exits(&mut own.core, &id), 1);
    let row = own.core.entries[&id].meta.send_queue[0].clone();
    assert!(!wake::wake_stale(&own.core, &id, &row));
    clear_conversation(&mut own, &id);
    assert!(wake::wake_stale(&own.core, &id, &row));
    let _ = own.core.stop();
}

/// An older row had this conversation before its present one. Two rows with the same present one decide nothing.
#[test]
fn an_older_row_of_the_conversation_does_not_stop_the_reports() {
    for (talk, told) in [(OTHER_TALK, 1), (TALK, 0)] {
        let mut own = ended_with_a_worker(AgentKind::Claude);
        above(&mut own, "z", None, Auto);
        ended(&mut own.core, "z", AgentKind::Claude);
        let row = meta(&mut own.core, "z");
        row.agent_session_id = Some(talk.into());
        row.prior_agent_session_ids.push(TALK.into());
        let id = continue_run(&mut own, &[]);
        assert_eq!(exits(&mut own.core, &id), told, "{talk}");
        let _ = own.core.stop();
    }
}

#[test]
fn a_fork_receives_no_worker_reports() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let id = start_resume(&mut own, &["--fork-session"]);
    let payload = serde_json::json!({"session_id":OTHER_TALK, "source":"resume"});
    assert!(
        own.core
            .handle_hook(id.clone(), "SessionStart".into(), payload, Ok(()))
            .is_err()
    );
    assert_eq!(exits(&mut own.core, &id), 0);
    let _ = own.core.stop();
}

#[test]
fn an_earlier_conversation_receives_no_worker_reports() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    let old = meta(&mut own.core, "a");
    old.prior_agent_session_ids.push(TALK.into());
    old.agent_session_id = Some("22222222-3333-4444-8555-666666666666".into());
    let id = continue_run(&mut own, &[]);
    assert_eq!(exits(&mut own.core, &id), 0);
    let _ = own.core.stop();
}

#[test]
fn a_heard_exit_survives_undo_and_resume() {
    let mut own = ended_with_a_worker(AgentKind::Claude);
    meta(&mut own.core, "w").state = SessionState::Exited;
    wake::opened(&mut own.core);
    assert!(own.core.wakes.contains_key("w"));
    own.core.close("w", true, true).unwrap();
    own.core.wake_parents();
    let id = continue_run(&mut own, &[]);
    own.core.close_undo("w", 0).unwrap();
    assert!(own.core.wakes.contains_key("w"), "the exit was forgotten");
    assert_eq!(exits(&mut own.core, &id), 0);
    let _ = own.core.stop();
}

/// The stored parent of the running session `worker`, and the one that the core works with.
fn parents(core: &Sessions, worker: &str) -> [Option<String>; 2] {
    let stored = core.entries[worker].meta.parent.clone();
    [stored, core.grants.parents.get(worker).cloned()]
}

/// The session `a` has ended. Its worker `w` still runs, as does `other`, the worker of another session.
fn ended_with_a_worker(kind: AgentKind) -> Own {
    let mut own = own(AgentKind::Claude, Some(Auto), None);
    if kind == AgentKind::Codex {
        setup_fake_agent(&own.home, kind); // the one of `own` ends at once, and an ended agent hears nothing
    }
    above(&mut own, "a", None, Auto);
    ended(&mut own.core, "a", kind);
    above(&mut own, "w", Some("a"), Auto);
    above(&mut own, "other", Some("lead"), Auto);
    wake::opened(&mut own.core);
    own
}

#[test]
fn a_new_codex_conversation_on_another_account_receives_no_reports() {
    let mut own = ended_with_a_worker(AgentKind::Codex);
    codex_on_x_one(&mut own, "a");
    let (mut core, id) = move_account(own.core, &own.home, "a", |_| ());
    assert_eq!(parents(&core, "w"), [(); 2].map(|()| Some("a".into())));
    assert_eq!(exits(&mut core, &id), 0);
    let lead = Some("lead".to_string());
    assert_eq!(parents(&core, "other"), [lead.clone(), lead]);
    let _ = core.stop();
}

/// With its conversation, and as a new one when there was none.
#[test]
fn a_card_restart_hears_workers_only_in_the_same_conversation() {
    for talked in [true, false] {
        let mut own = ended_with_a_worker(AgentKind::Codex);
        let entry = own.core.entries.get_mut("a").unwrap();
        entry.args = Some(vec![]);
        entry.meta.agent_session_id = talked.then(|| TALK.into());
        entry.meta.problem = Some(crate::problems::Problem {
            case: crate::problems::Case::Unexpected,
            cause: "Agent stopped".into(),
            reset: None,
            details: String::new(),
        });
        let registry = std::sync::Mutex::new(own.core);
        let fix = crate::problems::Fix::Restart;
        let reply = handoff_acp::problem_fix(&registry, None, "a", fix).unwrap();
        let Reply::Started { session, .. } = reply else {
            panic!("{reply:?}")
        };
        let mut core = registry.into_inner().unwrap();
        if talked {
            confirm(&mut core, &session.id);
        }
        assert_eq!(parents(&core, "w"), [(); 2].map(|()| Some("a".into())));
        assert_eq!(
            exits(&mut core, &session.id),
            usize::from(talked),
            "card restart with conversation {talked}"
        );
        let lead = Some("lead".to_string());
        assert_eq!(parents(&core, "other"), [lead.clone(), lead], "{talked}");
        let _ = core.stop();
    }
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
