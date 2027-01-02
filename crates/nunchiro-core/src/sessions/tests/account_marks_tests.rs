//! A session that goes on on another account is the same session to the core.
use super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
use super::carry_over_tests::{setup_fake_agent, start_fake_session, switch_codex};
use super::*;
use crate::team::Source::{self, Mail, Tool, Web};

/// What the core decides by: the mark that the session's yes and its words carry (`read_outside`), and whether a Hands
/// card of a session that it wrote to may start with "Read window text" ticked (`hands_may_read`).
type Decides = (Option<Source>, bool);

fn decides(core: &mut Sessions, project: &Path, id: &str) -> Decides {
    let claude = AgentKind::Claude;
    let hears = start_fake_session(core, project, claude, "hears", Some("opus"), None);
    let words = SessionReq::AgentPrompt {
        id: hears.clone(),
        text: "the result".into(),
    };
    core.pass_outside(id, &Request::Session(words));
    let may_read = crate::sessions::memory::hands_may_read(core, &hears);
    (core.read_outside(id), may_read)
}

struct Moves {
    home: ScratchDir,
    project: PathBuf,
    registry: std::sync::Mutex<Sessions>,
    old: String,
}
impl Moves {
    /// A session with `mark` that runs on the first of two accounts.
    fn new(name: &str, kind: AgentKind, mark: Option<Source>) -> Self {
        let home = scratch(&format!("marks-{name}-{kind:?}-{mark:?}"));
        let project = home.join("proj");
        fs::create_dir_all(&project).unwrap();
        let project = fs::canonicalize(&project).unwrap();
        setup_fake_agent(&home, AgentKind::Codex);
        setup_fake_agent(&home, AgentKind::Claude);
        let (agent, model) = match kind {
            AgentKind::Codex => ("codex", "gpt-5"),
            _ => ("claude", "opus"),
        };
        let folders = home.join("accounts").join(agent);
        let mut listed = "version = 1\n".to_string();
        for (id, label) in [("xa", "x-one"), ("xb", "x-two")] {
            fs::create_dir_all(folders.join(id)).unwrap();
            listed +=
                &format!("[[accounts]]\nagent = \"{agent}\"\nid = \"{id}\"\nlabel = \"{label}\"\n");
        }
        fs::write(home.join("accounts.toml"), listed).unwrap();

        let mut core = Sessions::open(&home).unwrap();
        let old = start_fake_session(&mut core, &project, kind, "moves", Some(model), None);
        core.queue.acp_turn(&old, true).unwrap();
        core.queue.acp_turn(&old, false).unwrap();
        let folder = fs::canonicalize(folders.join("xa")).unwrap();
        let row = &mut core.entries.get_mut(&old).unwrap().meta;
        // Claude goes on with the conversation's record, which the core copies to the other account.
        let records = folder.join("projects/p");
        fs::create_dir_all(&records).unwrap();
        let record = format!("{}.jsonl", row.agent_session_id.as_ref().unwrap());
        fs::write(records.join(record), "{}\n").unwrap();
        (row.account, row.config_dir) = (Some("x-one".into()), Some(folder));
        if let Some(mark) = mark {
            crate::team::mark_outside(&core.home, &old, mark).unwrap();
        }
        Moves {
            home,
            project,
            registry: std::sync::Mutex::new(core),
            old,
        }
    }
    fn decides(&self, id: &str) -> Decides {
        decides(&mut self.registry.lock().unwrap(), &self.project, id)
    }
    fn change_account(&self) -> Response {
        failover::serve(&self.registry, None, &self.old, Some("x-two".into()), None)
    }
    /// The marks written for the session `id`.
    fn written(&self, id: &str) -> Option<Source> {
        crate::team::outside(&self.home, &[id.to_string()])
    }
    fn hand_off(&self, to: AgentKind) -> Response {
        let agent = (to == AgentKind::Acp).then_some("fake");
        if let Some(name) = agent {
            approve_fake_acp(&self.home, name, &self.home.join("agent.log"), &["load"]);
        }
        let pick = (None, None);
        handoff_send(&self.registry, None, &self.old, to, agent, "go on", pick)
    }
    /// The agent of the session `id` ends.
    fn ends(&self, id: &str) {
        let mut core = self.registry.lock().unwrap();
        let entry = core.entries.get_mut(id).unwrap();
        entry.pty.take().unwrap().stop().unwrap();
        (entry.meta.state, entry.meta.pid) = (SessionState::Exited, None);
    }
    /// The agent has ended, and the card restarts it.
    fn restart_on_card(&self, conversation: bool) -> Response {
        self.ends(&self.old);
        {
            let mut core = self.registry.lock().unwrap();
            let row = &mut core.entries.get_mut(&self.old).unwrap().meta;
            (row.account, row.config_dir) = (None, None);
            row.agent_session_id = row.agent_session_id.take().filter(|_| conversation);
            row.problem = Some(crate::problems::Problem {
                case: crate::problems::Case::Unexpected,
                cause: "Agent stopped".into(),
                reset: None,
                details: String::new(),
            });
        }
        let fix = crate::problems::Fix::Restart;
        handoff_acp::problem_fix(&self.registry, None, &self.old, fix)
    }
    /// The old session is the writer of a task, so a hand-off stops it.
    fn seat(&self) {
        let ledger = crate::ledger::Ledger::open(&self.home);
        let (task, _) = ledger
            .make(&self.project, None, "Ship fix", &[], false, 1)
            .unwrap();
        ledger.attach(&task.id, &self.project, 2).unwrap();
        let (folder, dead) = (Some(self.project.as_path()), |_: &str| false);
        ledger
            .seat_with_write(&task.id, &self.old, "Builder", folder, 3, &dead, true, None)
            .unwrap();
    }
    /// A Claude session starts in the place of the old one, as after a stall.
    fn replace(&self) -> Session {
        let mut core = self.registry.lock().unwrap();
        let mut launch = core.launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: self.project.clone(),
            worktree: false,
            label: "next".into(),
            args: vec![],
            model: Some("opus".into()),
            effort: None,
            resume: None,
            permission_mode: None,
        });
        launch.follow(&core, &self.old);
        let launch = launch.prepare().unwrap();
        core.start_with_parent(&launch, None).unwrap()
    }
    /// No mark can be written while `body` runs.
    fn unwritable<T>(&self, body: impl FnOnce() -> T) -> T {
        let marks = self.home.join("memory-state/outside");
        let aside = self.home.join("memory-state/aside");
        fs::create_dir_all(&marks).unwrap();
        fs::rename(&marks, &aside).unwrap();
        // The core writes through no link. A file here would read as `Tool`, and a `Tool` then needs no write.
        std::os::unix::fs::symlink("nowhere", &marks).unwrap();
        let out = body();
        fs::remove_file(&marks).unwrap();
        fs::rename(&aside, &marks).unwrap();
        out
    }
    fn end(self) {
        let _ = self.registry.lock().unwrap().handle(Request::Stop);
    }
}

/// The session that a reply says goes on.
fn next(done: Response) -> Session {
    match done.unwrap() {
        Reply::Started { session, .. } | Reply::Switched { session, .. } => session,
        other => panic!("{other:?}"),
    }
}

/// The core moves a session with `mark` from the first account to the second: what it decides by before and after.
fn moved(kind: AgentKind, mark: Option<Source>) -> [Decides; 2] {
    let m = Moves::new("account", kind, mark);
    let before = m.decides(&m.old);
    let new = next(m.change_account());
    assert_ne!(new.id, m.old);
    assert_eq!(new.account.as_deref(), Some("x-two"));
    assert_eq!(m.written(&new.id), mark, "{kind:?}");
    let after = m.decides(&new.id);
    m.end();
    [before, after]
}

/// The core does not see the tool calls of a Codex session, so one without a mark counts as `Tool`.
#[test]
fn an_account_change_keeps_the_sessions_marks() {
    let cases = [
        ("codex, marked", AgentKind::Codex, Some(Web)),
        ("codex, read mail", AgentKind::Codex, Some(Mail)),
        ("codex", AgentKind::Codex, None),
        ("claude, marked", AgentKind::Claude, Some(Web)),
        ("claude", AgentKind::Claude, None),
    ];
    let had = cases.map(|(name, kind, mark)| (name, moved(kind, mark)));
    let want = [
        ("codex, marked", [(Some(Web), false); 2]),
        ("codex, read mail", [(Some(Mail), false); 2]),
        ("codex", [(Some(Tool), true); 2]),
        ("claude, marked", [(Some(Web), false); 2]),
        ("claude", [(None, true); 2]),
    ];
    assert_eq!(had, want);
}

/// The mark cannot be written: nothing starts, and the old session runs on. The next try goes through.
#[test]
fn an_account_change_waits_for_the_mark() {
    for kind in [AgentKind::Codex, AgentKind::Claude] {
        let m = Moves::new("unwritten", kind, Some(Web));
        m.unwritable(|| m.change_account()).unwrap_err();
        {
            let core = m.registry.lock().unwrap();
            let ids: Vec<&String> = core.entries.keys().collect();
            assert_eq!(ids, [&m.old], "{kind:?}");
            assert!(core.entries[&m.old].agent_live(), "{kind:?}");
        }
        let new = next(m.change_account());
        assert_eq!(m.decides(&new.id), (Some(Web), false), "{kind:?}");
        m.end();
    }
}

#[test]
fn a_new_session_has_the_stronger_of_both_marks() {
    let m = Moves::new("stronger", AgentKind::Codex, None);
    let core = m.registry.lock().unwrap();
    let marks = [None, Some(Tool), Some(Web), Some(Mail)];
    for (o, old) in marks.into_iter().enumerate() {
        for (n, new) in marks.into_iter().enumerate() {
            let ids = [format!("old-{o}-{n}"), format!("new-{o}-{n}")];
            for (id, mark) in ids.iter().zip([old, new]) {
                if let Some(mark) = mark {
                    crate::team::mark_outside(&core.home, id, mark).unwrap();
                }
            }
            crate::sessions::memory::keep_outside(&core, &ids[0], &ids[1]).unwrap();
            let has = crate::team::outside(&core.home, &ids[1..]);
            assert_eq!(has, old.max(new), "old {old:?}, new {new:?}");
        }
    }
    drop(core);
    m.end();
}

/// The written marks go along (account change is covered by `an_account_change_keeps_the_sessions_marks`).
#[test]
fn a_session_that_goes_on_elsewhere_keeps_its_marks() {
    type Way = fn(&Moves) -> Response;
    let ways: [(&str, Way); 5] = [
        ("model", |m| switch_codex(&m.registry, &m.old, "gpt-6-luna")),
        ("card", |m| m.restart_on_card(true)),
        ("fresh-card", |m| m.restart_on_card(false)),
        ("hand-off", |m| m.hand_off(AgentKind::Claude)),
        ("hand-off-acp", |m| m.hand_off(AgentKind::Acp)),
    ];
    for (way, go) in ways {
        for mark in [Some(Web), None] {
            let m = Moves::new(way, AgentKind::Codex, mark);
            let new = next(go(&m));
            assert_ne!(new.id, m.old);
            assert_eq!(m.written(&new.id), mark, "{way}");
            m.end();
        }
    }
}

#[test]
fn a_replacement_has_the_written_marks_of_the_old_session() {
    for (kind, mark) in [
        (AgentKind::Codex, None),
        (AgentKind::Codex, Some(Web)),
        (AgentKind::Claude, None),
    ] {
        let m = Moves::new("replaced", kind, mark);
        let new = m.replace();
        assert_eq!(m.written(&new.id), mark, "{kind:?}");
        m.end();
    }
}

/// A Codex session counts as `Tool` without a mark, and its lessons say that it is not known what it read.
#[test]
fn a_lesson_after_an_account_change_says_not_known() {
    let m = Moves::new("lesson", AgentKind::Codex, None);
    let new = next(m.change_account());
    let mark = crate::sessions::memory::outside_mark(&m.registry.lock().unwrap(), &new.id);
    assert_eq!(mark, crate::ledger::lessons::Outside::NotKnown);
    m.end();
}

/// The mark cannot be written: no other agent starts, and the old session runs on. The next try goes through.
#[test]
fn a_hand_off_waits_for_the_mark() {
    for writer in [false, true] {
        let m = Moves::new(&format!("hand-off-{writer}"), AgentKind::Codex, Some(Web));
        if writer {
            m.seat();
        }
        let claude = AgentKind::Claude;
        m.unwritable(|| m.hand_off(claude)).unwrap_err();
        {
            let core = m.registry.lock().unwrap();
            assert_eq!(core.entries.len(), 1, "writer of a task: {writer}");
            assert!(core.entries[&m.old].agent_live(), "{writer}");
        }
        let new = next(m.hand_off(claude));
        assert_eq!(m.written(&new.id), Some(Web), "{writer}");
        m.end();
    }
}

/// A target that waits for a decision takes no text, so it gets no mark either. The next try brings both.
#[test]
fn a_refused_hand_off_leaves_no_mark() {
    let answers = |core: &Sessions, id: &str| {
        let row = &core.entries[id].meta;
        crate::sessions::refresh::acp_answers_permissions(&core.settings, &core.home, row, None)
    };
    for to in [AgentKind::Acp, AgentKind::Claude] {
        let m = Moves::new(&format!("refused-{to:?}"), AgentKind::Codex, None);
        // A giver without a named mode would be refused before the question of the target counts.
        in_full_access(&mut m.registry.lock().unwrap(), &[&m.old]);
        let target = next(m.hand_off(to)).id;
        crate::team::mark_outside(&m.home, &m.old, Web).unwrap();
        let ask = {
            let mut core = m.registry.lock().unwrap();
            core.permission_answers(&m.project, true).unwrap();
            assert!(answers(&core, &target), "{to:?}");
            let kind = queue::Kind::Permission;
            core.queue.acp_ask(&target, kind, "edit".into()).unwrap()
        };
        assert_eq!(m.hand_off(to).unwrap_err(), "agent_blocked", "{to:?}");
        assert_eq!(m.written(&target), None, "{to:?}");
        {
            let mut core = m.registry.lock().unwrap();
            assert!(answers(&core, &target), "{to:?}");
            core.queue.remove(&ask).unwrap();
        }
        assert_eq!(next(m.hand_off(to)).id, target);
        assert_eq!(m.written(&target), Some(Web), "{to:?}");
        m.end();
    }
}

/// The hand-off goes on with an ended session of the other agent: it starts only with the mark.
#[test]
fn a_hand_off_that_resumes_waits_for_the_mark() {
    let m = Moves::new("resumes", AgentKind::Codex, None);
    let claude = AgentKind::Claude;
    let ended = next(m.hand_off(claude)).id;
    m.ends(&ended);
    {
        let mut core = m.registry.lock().unwrap();
        core.queue.acp_turn(&ended, true).unwrap();
        core.queue.acp_turn(&ended, false).unwrap();
        let row = &mut core.entries.get_mut(&ended).unwrap().meta;
        row.agent_session_id = Some("conv-ended".into());
    }
    crate::team::mark_outside(&m.home, &m.old, Web).unwrap();
    let rows = || -> Vec<String> { m.registry.lock().unwrap().entries.keys().cloned().collect() };
    let before = rows();
    m.unwritable(|| m.hand_off(claude)).unwrap_err();
    assert_eq!(rows(), before);
    let new = next(m.hand_off(claude));
    assert_eq!(new.agent_session_id.as_deref(), Some("conv-ended"));
    assert_eq!(m.written(&new.id), Some(Web));
    m.end();
}

/// An ended ACP session goes on in a new run: the user resumes it, or a session without a mark hands its work to it.
#[test]
fn a_resumed_acp_session_keeps_its_marks() {
    type Way = fn(&Moves, &Session) -> Response;
    let ways: [(&str, Way); 2] = [
        ("resume", |m, ended| {
            let mut core = m.registry.lock().unwrap();
            let start = StartSession {
                kind: AgentKind::Acp,
                resume: ended.agent_session_id.clone(),
                ..claude_start(&m.project, &["fake"])
            };
            let launch = core.launch(start).owner_start().prepare().unwrap();
            let session = core.start(&launch)?;
            let placed = None;
            Ok(Reply::Started { session, placed })
        }),
        ("hand-off-back", |m, _| m.hand_off(AgentKind::Acp)),
    ];
    for (way, go) in ways {
        for mark in [Some(Web), None] {
            let m = Moves::new(&format!("{way}-{mark:?}"), AgentKind::Codex, None);
            let old = next(m.hand_off(AgentKind::Acp)).id;
            if let Some(mark) = mark {
                crate::team::mark_outside(&m.home, &old, mark).unwrap();
            }
            let ended = {
                let mut core = m.registry.lock().unwrap();
                core.permission_answers(&m.project, true).unwrap();
                let known = |c: &mut Sessions| c.entries[&old].meta.agent_session_id.is_some();
                wait_step(&mut core, known, "the conversation");
                core.end_seat(&old).unwrap();
                core.entries[&old].meta.clone()
            };
            let new = next(go(&m, &ended)).id;
            assert_ne!(new, old, "{way}");
            {
                let mut core = m.registry.lock().unwrap();
                let loaded = |c: &mut Sessions| !c.entries.contains_key(&old);
                wait_step(&mut core, loaded, "the loaded conversation");
                assert_eq!(m.written(&new), mark, "{way}");
                let (row, home) = (&core.entries[&new].meta, &core.home);
                let answers = crate::sessions::refresh::acp_answers_permissions(
                    &core.settings,
                    home,
                    row,
                    None,
                );
                assert_eq!(answers, mark.is_none(), "{way}, {mark:?}");
            }
            m.end();
        }
    }
}
