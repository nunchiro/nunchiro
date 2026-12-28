//! A Lead and a delegated worker start Claude with its prompt suggestions off; the owner's own sessions keep them.
//! Each test reads the environment a fake Claude really started with.
use super::handoff_pick_tests::handoff_send;
use super::*;
use crate::sessions::launch_plan::tests::{fixture, recording_claude, suggestions, verified};
use crate::sessions::{failover, writer};
use std::sync::Mutex;

/// A home with the recording Claude, its project, and a running session `lead` that starts the workers.
struct Fix {
    home: PathBuf,
    proj: PathBuf,
    reg: Mutex<Sessions>,
    lead: crate::grants::Caller,
}
impl Fix {
    fn new(name: &str) -> Self {
        fake_agents();
        let (home, _, task) = fixture(&format!("suggestions-{name}"));
        recording_claude(&home);
        verified(&home, &task.place, crate::accounts::Agent::Claude);
        spare_account(&home);
        let mut core = Sessions::open(&home).unwrap();
        let id = cat_as(&mut core, &task.place, AgentKind::Claude);
        Fix {
            lead: crate::grants::Caller {
                id,
                project: task.place.clone(),
            },
            proj: task.place,
            home,
            reg: Mutex::new(core),
        }
    }
    fn plain(&self, kind: AgentKind) -> StartSession {
        StartSession {
            kind,
            ..claude_start(&self.proj, &[])
        }
    }
    /// `start` by `caller`; None is the owner.
    fn start(&self, caller: Option<&crate::grants::Caller>, start: StartSession) -> Session {
        let launch = self.reg.lock().unwrap().launch_as(caller, start, false);
        let launch = launch.unwrap();
        let launch = if caller.is_none() {
            launch.owner_start().pressed(true) // as the window does
        } else {
            launch
        };
        let mut launch = launch.prepare().unwrap();
        let mut core = self.reg.lock().unwrap();
        let started = match caller {
            Some(caller) => core.start_granted(caller, &launch, false),
            None => core.start(&launch),
        };
        launch.committed = true;
        started.unwrap()
    }
    fn worker(&self) -> Session {
        self.start(Some(&self.lead), self.plain(AgentKind::Claude))
    }
    fn owners(&self) -> Session {
        self.start(None, self.plain(AgentKind::Claude))
    }
    /// The run of `id` ends; its row stays.
    fn end(&self, id: &str) {
        failover::stop_prior_seat_for_test(&mut self.reg.lock().unwrap(), id, true).unwrap();
    }
    /// The owner continues `old` from History.
    fn resumed(&self, old: &Session) -> Session {
        self.end(&old.id);
        self.start(
            None,
            StartSession {
                resume: old.agent_session_id.clone(),
                ..self.plain(AgentKind::Claude)
            },
        )
    }
    /// To the spare account, with the conversation's record as Claude keeps it.
    fn failed_over(&self, old: &Session) -> Session {
        let slug = old.cwd.to_string_lossy();
        let slug = slug.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let folder = old.config_dir.as_ref().unwrap().join("projects").join(slug);
        fs::create_dir_all(&folder).unwrap();
        let record = format!("{}.jsonl", old.agent_session_id.as_ref().unwrap());
        fs::write(folder.join(record), "{}\n").unwrap();
        let spare = Some("spare".into());
        started(failover::serve(&self.reg, None, &old.id, spare, None))
    }
    /// The Restart of a problem card, after the agent of `old` ended by itself.
    fn restarted(&self, old: &Session) -> Session {
        self.end(&old.id);
        let mut core = self.reg.lock().unwrap();
        core.entries.get_mut(&old.id).unwrap().meta.problem = Some(crate::problems::Problem {
            case: crate::problems::Case::Unexpected,
            cause: "Agent stopped".into(),
            reset: None,
            details: String::new(),
        });
        drop(core);
        let fix = crate::problems::Fix::Restart;
        started(crate::sessions::problem_fix(&self.reg, None, &old.id, fix))
    }
    fn shown(&self, session: &Session) -> String {
        suggestions(&self.home, &session.id)
    }
    fn coordinator(&self, id: Option<&str>) {
        crate::ledger::Ledger::open(&self.home)
            .set_rule(&self.proj, |p| {
                p.coordinator = id.map(Into::into);
                Ok(())
            })
            .unwrap();
    }
}
impl Drop for Fix {
    fn drop(&mut self) {
        if let Ok(mut core) = self.reg.lock() {
            let _ = core.handle(Request::Stop);
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}
/// A second Claude account beside `verified`'s, so a failover never reaches the real one of whoever runs this.
fn spare_account(home: &Path) {
    let id = store::new_id().unwrap();
    crate::accounts::real_folder(home, crate::accounts::Agent::Claude, &id, true).unwrap();
    let file = home.join("accounts.toml");
    let all = fs::read_to_string(&file).unwrap();
    let new = format!("{all}[[accounts]]\nagent = \"claude\"\nid = \"{id}\"\nlabel = \"spare\"\n");
    fs::write(file, new).unwrap();
}
fn started(reply: Response) -> Session {
    match reply {
        Ok(Reply::Started { session, .. } | Reply::Switched { session, .. }) => session,
        other => panic!("not started: {other:?}"),
    }
}

#[test]
fn a_managed_run_stays_managed() {
    let f = Fix::new("stays");
    let worker = f.worker();
    assert_eq!(f.shown(&worker), "false", "the worker");
    let resumed = f.resumed(&worker);
    assert_eq!(f.shown(&resumed), "false", "resumed by the owner");
    let fast = {
        let mut core = f.reg.lock().unwrap();
        core.entries.get_mut(&resumed.id).unwrap().meta.ran_mode = Some("manual".into());
        let modes = crate::api::Modes {
            fast: Some(true),
            ..Default::default()
        };
        started(core.restart_resumed(&resumed.id, vec![], None, None, Some(modes)))
    };
    assert_eq!(f.shown(&fast), "false", "a fast-mode restart");
    f.reg
        .lock()
        .unwrap()
        .entries
        .get_mut(&fast.id)
        .unwrap()
        .meta
        .ran_mode = Some("manual".into());
    let moved = f.failed_over(&fast);
    assert_eq!(f.shown(&moved), "false", "a failover");
    let again = f.restarted(&f.worker());
    assert_eq!(f.shown(&again), "false", "a problem card's Restart");
}

#[test]
fn a_codex_worker_handed_to_claude_stays_managed() {
    let f = Fix::new("handed");
    let codex = {
        let mut core = f.reg.lock().unwrap();
        let id = cat_as(&mut core, &f.proj, AgentKind::Codex);
        core.set_core_parent(&id, &f.lead.id);
        id
    };
    let kind = AgentKind::Claude;
    let handed = started(handoff_send(
        &f.reg,
        None,
        &codex,
        kind,
        None,
        "go on",
        (None, None),
    ));
    assert_eq!(f.shown(&handed), "false");
}

#[test]
fn a_session_named_coordinator_gets_it_at_its_next_launch() {
    let f = Fix::new("named");
    let first = f.owners();
    assert_eq!(f.shown(&first), "unset", "the owner's own session");
    f.coordinator(Some(&first.id));
    let lead = f.resumed(&first);
    assert_eq!(f.shown(&lead), "false", "it coordinates now");
    f.coordinator(None);
    let plain = f.resumed(&lead);
    assert_eq!(f.shown(&plain), "unset", "it no longer coordinates");
}

/// A session its owner started on this Mac from another one is marked as a remote worker, so a replacement stores the
/// core's own staffing receipt on it. It is still the owner's.
#[test]
fn the_owners_session_from_another_mac_keeps_suggestions_when_replaced() {
    for by in [Fix::failed_over, Fix::restarted] {
        let f = Fix::new("remote-owner");
        let first = f.owners();
        assert_eq!(f.shown(&first), "unset");
        {
            let mut core = f.reg.lock().unwrap();
            core.mark_started_receipt(&first.id, None, true);
            core.entries.get_mut(&first.id).unwrap().meta.ran_mode = Some("manual".into());
        }
        let replaced = by(&f, &first);
        assert_eq!(f.shown(&replaced), "unset");
        let receipt = replaced.start_receipt.clone().unwrap_or_default();
        assert!(receipt.starts_with("staff-core-"), "{receipt:?}");
        assert_eq!(f.shown(&f.resumed(&replaced)), "unset");
    }
}

/// The writer the owner hands a task to, with no Lead running. Not covered: a role without a parent keeps no mark
/// through a replacement, so its launch after the next one shows suggestions again.
#[test]
fn a_staffed_role_without_a_lead_is_managed() {
    let f = Fix::new("handover");
    let hand = |from: Option<&str>| {
        let launch = writer::hand_launch(
            &f.reg.lock().unwrap(),
            f.plain(AgentKind::Claude),
            from,
            None,
        );
        let mut launch = writer::prepare_hand_launch(launch.unwrap()).unwrap();
        let mut core = f.reg.lock().unwrap();
        let session = match from {
            Some(old) => {
                failover::stop_prior_seat_for_test(&mut core, old, true).unwrap();
                launch.replace(&mut core, old)
            }
            None => core.start_with_parent(&launch, None),
        };
        launch.committed = true;
        session.unwrap()
    };
    let first = hand(None);
    assert_eq!(f.shown(&first), "false", "a new writer");
    let next = hand(Some(&f.owners().id));
    assert_eq!(f.shown(&next), "false", "a writer that takes over");
    assert_eq!(f.shown(&f.resumed(&next)), "unset", "the known limit");
}

/// A new level opens a new seat in place of the idle one, and the core marks it as it marks a replaced worker.
#[test]
fn an_ordinary_teammate_keeps_suggestions_at_another_level() {
    use crate::team::{Level, Opener, Team, open_seat};
    let f = Fix::new("level");
    let mate = serde_json::from_value(serde_json::json!({
        "id": "", "name": "Helper", "job": "Helps.", "kind": "claude", "project": f.proj,
    }));
    let all = Team::open(&f.home).save(None, mate.unwrap()).unwrap();
    let open = |level| open_seat(&f.reg, &all[0].id, None, level, Opener::Window).unwrap();
    let first = open(None).session;
    assert_eq!(f.shown(&first), "unset");
    {
        // Its first turn is over, so the seat is idle.
        let mut core = f.reg.lock().unwrap();
        core.queue.acp_turn(&first.id, true).unwrap();
        core.queue.acp_turn(&first.id, false).unwrap();
        let entry = core.entries.get_mut(&first.id).unwrap();
        entry.meta.send_queue.clear();
        entry.delivery = Default::default();
        entry.delivery.touch_input(0, false);
    }
    let deep = open(Some(Level::Deep));
    assert!(deep.started && deep.session.id != first.id);
    let receipt = deep.session.start_receipt.clone().unwrap_or_default();
    assert!(receipt.starts_with("staff-core-"), "{receipt:?}");
    assert_eq!(f.shown(&deep.session), "unset");
    assert_eq!(f.shown(&f.resumed(&deep.session)), "unset", "a resume");
}
