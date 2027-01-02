//! A named Lead that gets a new session id without a switch: the user resumes it, a card restarts it, or the core moves
//! it to another account. It leads two projects, each with an open task, and one worker tells it the end of a turn.
use super::*;
#[cfg(feature = "measure")]
use crate::api::CanonicalMode;
use crate::api::PermissionChoice::{self, Ask, Auto, FullAccess};
use crate::api::{MachineReq, NO_MCP_ARG};
use crate::machines::MachineAccess;
use crate::problems::{Case, Fix, Problem};
use crate::team::Source;

mod ended_bot_tests;
mod running_tests;

/// Who has it after the start: the "new" session, the "old" one, or "nobody".
#[derive(Debug, PartialEq)]
struct Had {
    roles: [&'static str; 2],
    tasks: [&'static str; 2],
    parent_of_worker: &'static str,
    line_of_worker: &'static str,
}
const KEPT: Had = Had {
    roles: ["new"; 2],
    tasks: ["new"; 2],
    parent_of_worker: "new",
    line_of_worker: "new",
};

/// What a start hears that would take the row of a Lead away and not its role.
const ONLY_THE_USER: &str = "This conversation belongs to the Lead; only the user can resume it, in the Nunchiro window or in a terminal without options after --.";

/// What the user hears then for a conversation that the Lead had before.
const EARLIER: &str =
    "This is an earlier conversation of the Lead; resume its last one, or close the Lead first.";

/// The agent of `id` ends by itself.
fn ends(core: &mut Sessions, id: &str) {
    let entry = core.entries.get_mut(id).unwrap();
    entry.pty.take().unwrap().stop().unwrap();
    (entry.meta.state, entry.meta.pid) = (SessionState::Exited, None);
}

fn started(done: Response) -> Result<Session, String> {
    match done? {
        Reply::Started { session, .. } => Ok(session),
        other => panic!("not started: {other:?}"),
    }
}

fn asked(session: StartSession) -> Request {
    SessionReq::Start {
        session,
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    }
    .into()
}

struct Led {
    p: Place,
    second: PathBuf,
    second_task: String,
}
impl Led {
    fn new(name: &str, kind: AgentKind) -> Self {
        let p = Place::of(name, kind);
        let second = p.home.join("second");
        fs::create_dir_all(&second).unwrap();
        let second = fs::canonicalize(&second).unwrap();
        let ledger = p.ledger();
        ledger.name_lead(&second, None, &p.lead).unwrap();
        let made = ledger.make(&second, Some(&p.lead), "the second check", &[], false, 1);
        Led {
            second_task: made.unwrap().0.id,
            second,
            p,
        }
    }
    fn row(&self, id: &str) -> Session {
        self.p.core().entries[id].meta.clone()
    }
    fn lead(&self) -> Session {
        self.row(&self.p.lead)
    }
    /// The mode in which the Lead, a Codex session, ran. `None`: it is not known.
    fn ran_in(&self, mode: Option<PermissionChoice>) {
        use crate::agent_permission::{codex_mode, launch_args};
        let words = |mode| launch_args(AgentKind::Codex, mode, &[], false, Default::default());
        let mut core = self.p.core();
        let entry = core.entries.get_mut(&self.p.lead).unwrap();
        entry.permission = mode.map(words).unwrap_or_default();
        entry.meta.start_mode = mode;
        entry.meta.ran_mode = mode.and_then(|m| codex_mode(m, &[])).map(String::from);
    }
    /// The agent of the Lead ends by itself.
    fn agent_ends(&self) {
        ends(&mut self.p.core(), &self.p.lead);
    }
    /// As above, and the core has not seen it yet.
    fn agent_ends_unseen(&self) {
        let mut core = self.p.core();
        let entry = core.entries.get_mut(&self.p.lead).unwrap();
        entry.pty.as_mut().unwrap().stop().unwrap();
    }
    /// What the window sends to resume the conversation of the Lead.
    fn start(&self) -> StartSession {
        let lead = self.lead();
        StartSession {
            kind: lead.kind,
            project: lead.project,
            worktree: false,
            label: lead.label,
            args: vec![],
            model: lead.model,
            effort: None,
            resume: lead.agent_session_id,
            account: lead.account,
            permission_mode: None,
        }
    }
    /// The Lead goes on in a new conversation, as after `/clear`: what resumes the one before.
    fn earlier(&self) -> StartSession {
        let id = "conv-before-the-clear";
        let mut core = self.p.core();
        let row = &mut core.entries.get_mut(&self.p.lead).unwrap().meta;
        row.prior_agent_session_ids = vec![id.into()];
        drop(core);
        StartSession {
            resume: Some(id.into()),
            ..self.start()
        }
    }
    fn pressed(&self, start: StartSession) -> Launch {
        let mut launch = self.p.core().launch(start).owner_start().pressed(true);
        launch.conversation_running = false; // the check of the start itself counts here
        launch.prepare().unwrap()
    }
    /// The user presses Resume in the window: the conversation of the Lead, ready to start.
    fn ready(&self) -> Launch {
        self.pressed(self.start())
    }
    fn go(&self, mut launch: Launch) -> String {
        let new = self.p.core().start(&launch).unwrap().id;
        launch.committed = true;
        new
    }
    fn resume(&self) -> String {
        self.go(self.ready())
    }
    /// The user presses Restart on the card of the ended Lead.
    fn card(&self) -> Session {
        self.card_of(&self.p.lead).unwrap()
    }
    fn card_of(&self, id: &str) -> Result<Session, String> {
        let problem = Problem {
            case: Case::Unexpected,
            cause: "Agent stopped".into(),
            reset: None,
            details: String::new(),
        };
        let row = self
            .p
            .core()
            .entries
            .get_mut(id)
            .map(|e| e.meta.problem = Some(problem));
        row.unwrap();
        started(handoff_acp::problem_fix(
            &self.p.reg,
            None,
            id,
            Fix::Restart,
        ))
    }
    /// After `on_an_account`: the user moves the Lead to the second one.
    fn to_the_other_account(&self) -> Result<Session, String> {
        let to = Some("x-two".to_string());
        started(failover::serve(&self.p.reg, None, &self.p.lead, to, None))
    }
    /// `start` comes over the socket: from another Mac when it has an `access` here, else from this one. `token` is that
    /// of the agent that asks, and empty for the user in a terminal.
    fn sent(
        &self,
        token: &str,
        access: Option<MachineAccess>,
        start: StartSession,
    ) -> Result<Session, String> {
        let mut request = asked(start);
        if let Some(access) = access {
            let start = Box::new(request);
            let start = Box::new(MachineReq::MachineStart { access, start }.into());
            request = MachineReq::Admit {
                cap: Some(4),
                start,
            }
            .into();
        }
        started(crate::server::dispatch_destination_start_for_test(
            &self.p.reg,
            &self.p.home,
            token,
            request,
        ))
    }
    /// The stored roles and tasks, and the sessions.
    fn holds(&self) -> (Vec<u8>, Vec<String>) {
        let rows = self.p.core().entries.keys().cloned().collect();
        (self.stored_ledger(), rows)
    }
    fn stored_ledger(&self) -> Vec<u8> {
        fs::read(self.p.home.join("ledger.json")).unwrap()
    }
    /// `id` leads both projects and has their tasks and the worker; no change is open.
    fn leads(&self, id: &str, case: &str) {
        let p = &self.p;
        assert_eq!(p.state(), all(id), "{case}");
        let second = [
            p.ledger().coordinator(&self.second),
            p.lead_of(&self.second_task),
        ];
        assert_eq!(second, [(); 2].map(|()| Some(id.to_string())), "{case}");
        p.settled();
    }
    /// The worker starts a turn and ends it.
    fn worker_turn(&self) {
        let mut core = self.p.core();
        core.queue.acp_turn(&self.p.worker, true).unwrap();
        core.queue.acp_turn(&self.p.worker, false).unwrap();
    }
    /// The worker ended a turn, and its line waits at the Lead.
    fn a_line_waits(&self) {
        let worker = &self.p.worker;
        self.worker_turn();
        let mut core = self.p.core();
        let told = (
            wake::Reached::Done,
            core.queue.attention(worker).completion_seq,
        );
        core.wakes.entry(worker.clone()).or_default().insert(told);
        let line = "worker ended a turn".to_string();
        core.begin_send(worker, &self.p.lead, line, vec![], true, "queued")
            .unwrap();
    }
    /// `id` is the seat of `bot`, as its end left it.
    fn seat_ended(&self, id: &str, bot: &str, state: SessionState) {
        let mut core = self.p.core();
        ends(&mut core, id);
        let row = &mut core.entries.get_mut(id).unwrap().meta;
        (row.teammate, row.state) = (Some(bot.into()), state);
    }
    /// The user opens `bot` in the window.
    fn opened(&self, bot: &str) -> String {
        let open = crate::team::Op::TeamOpen {
            id: bot.into(),
            fresh: None,
            undo: None,
            seat: None,
            anyway: true,
            permission_mode: None,
        };
        crate::team::window(&self.p.reg, &self.p.home, open).unwrap();
        self.p.core().seat_of(bot).unwrap()
    }
    /// From now a Claude agent takes the long first message of a new conversation: a terminal in line mode holds 1 KB.
    fn claude_reads(&self) {
        let bin = self.p.home.join("bin/claude");
        let script = fs::read_to_string(&bin).unwrap();
        let (draws, waits) = ("printf '", "while :; do sleep 1; done");
        assert!(script.contains(draws) && script.contains(waits));
        let script = script
            .replacen(draws, &format!("/bin/stty raw -echo\n{draws}"), 1)
            .replace(waits, "exec /bin/cat > /dev/null");
        fs::remove_file(&bin).unwrap(); // an agent that runs keeps its own file
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        crate::sessions::tests::carry_over_tests::approve_bin(
            &self.p.home,
            AgentKind::Claude,
            &bin,
        );
    }
    /// A schedule of `bot` is due.
    fn scheduled(&self, bot: &str) -> Session {
        let by = crate::team::Opener::Schedule("s1", crate::pressure::Who::Session);
        let opened = crate::team::open_seat(&self.p.reg, bot, Some("sort the mail"), None, by);
        opened.unwrap().session
    }
    fn roles(&self) -> [Option<String>; 2] {
        [&self.p.proj, &self.second].map(|place| self.p.ledger().coordinator(place))
    }
    fn lines_of_worker(&self, id: &str) -> usize {
        let core = self.p.core();
        let row = &core.entries[id].meta;
        let sends = row.send_queue.iter().chain(row.send_log.iter());
        sends.filter(|s| s.sender == self.p.worker).count()
    }
    /// The Lead runs on the first of two accounts of its agent.
    fn on_an_account(&self) {
        let lead = self.lead();
        let agent = match lead.kind {
            AgentKind::Codex => "codex",
            _ => "claude",
        };
        let folders = self.p.home.join("accounts").join(agent);
        let mut listed = "version = 1\n".to_string();
        for (id, label) in [("xa", "x-one"), ("xb", "x-two")] {
            fs::create_dir_all(folders.join(id)).unwrap();
            listed +=
                &format!("[[accounts]]\nagent = \"{agent}\"\nid = \"{id}\"\nlabel = \"{label}\"\n");
        }
        fs::write(self.p.home.join("accounts.toml"), listed).unwrap();
        let folder = fs::canonicalize(folders.join("xa")).unwrap();
        let records = folder.join("projects/p");
        fs::create_dir_all(&records).unwrap();
        let record = format!("{}.jsonl", lead.agent_session_id.unwrap());
        fs::write(records.join(record), "{}\n").unwrap();
        let mut core = self.p.core();
        let row = &mut core.entries.get_mut(&self.p.lead).unwrap().meta;
        (row.account, row.config_dir) = (Some("x-one".into()), Some(folder));
    }
    /// What `new` has once the worker has ended a turn, if it still runs.
    fn end(self, new: &str) -> Had {
        let p = &self.p;
        assert_ne!(new, p.lead);
        assert!(p.runs(new));
        if p.runs(&p.worker) {
            let mut core = p.core();
            core.queue.acp_turn(&p.worker, true).unwrap();
            core.queue.acp_turn(&p.worker, false).unwrap();
            core.wake_parents();
        }
        let who = |id: Option<String>| match id {
            None => "nobody",
            Some(id) if id == new => "new",
            Some(id) if id == p.lead => "old",
            Some(_) => "another session",
        };
        let told = |id: &&str| {
            let core = p.core();
            core.entries.get(*id).is_some_and(|e| {
                let mut sends = e.meta.send_queue.iter().chain(&e.meta.send_log);
                sends.any(|s| s.sender == p.worker)
            })
        };
        let told = [new, &p.lead].into_iter().find(told).map(String::from);
        let [role, task, parent] = p.state();
        let had = Had {
            roles: [role, p.ledger().coordinator(&self.second)].map(who),
            tasks: [task, p.lead_of(&self.second_task)].map(who),
            parent_of_worker: who(parent),
            line_of_worker: who(told),
        };
        self.p.end();
        had
    }
}

#[test]
fn a_lead_that_the_user_resumes_stays_the_lead() {
    let ended = {
        let l = Led::new("lead-resume-ended", AgentKind::Codex);
        l.agent_ends();
        let new = l.resume();
        l.end(&new)
    };
    // The worker ends with the core too, so it has no turn to tell.
    let quit = {
        let l = Led::new("lead-resume-quit", AgentKind::Codex);
        l.p.core().handle(Request::Stop).unwrap();
        *l.p.core() = Sessions::open(&l.p.home).unwrap();
        let new = l.resume();
        l.end(&new)
    };
    let no_line = Had {
        line_of_worker: "nobody",
        ..KEPT
    };
    assert_eq!(
        [("its agent ended", ended), ("Nunchiro was quit", quit)],
        [("its agent ended", KEPT), ("Nunchiro was quit", no_line)]
    );
}

#[test]
fn a_lead_that_a_card_restarts_stays_the_lead() {
    let card = |name: &str, conversation: bool| {
        let l = Led::new(name, AgentKind::Codex);
        crate::team::mark_outside(&l.p.home, &l.p.lead, Source::Web).unwrap();
        l.agent_ends();
        {
            let mut core = l.p.core();
            let row = &mut core.entries.get_mut(&l.p.lead).unwrap().meta;
            row.agent_session_id = row.agent_session_id.take().filter(|_| conversation);
        }
        let session = l.card();
        let mark = l.p.core().read_outside(&session.id);
        assert_eq!(mark, Some(Source::Web), "{name}");
        // The mode of the new Lead limits its worker.
        let [worker, new] = [&l.p.worker, &session.id].map(|id| l.row(id).lineage);
        assert_eq!(worker.under, new.line, "{name}");
        l.end(&session.id)
    };
    let names = ["with its conversation", "without a conversation"];
    let had = [
        card("lead-card-resume", true),
        card("lead-card-fresh", false),
    ];
    let had: Vec<_> = names.into_iter().zip(had).collect();
    let want: Vec<_> = names.map(|name| (name, KEPT)).into();
    assert_eq!(had, want);
}

#[test]
fn a_lead_that_goes_to_another_account_stays_the_lead() {
    let moved = |kind: AgentKind| {
        let l = Led::new(&format!("lead-account-{kind:?}"), kind);
        l.on_an_account();
        crate::team::mark_outside(&l.p.home, &l.p.lead, Source::Web).unwrap();
        let session = l.to_the_other_account().unwrap();
        assert_eq!(session.account.as_deref(), Some("x-two"));
        let mark = l.p.core().read_outside(&session.id);
        assert_eq!(mark, Some(Source::Web), "{kind:?}");
        l.end(&session.id)
    };
    assert_eq!(moved(AgentKind::Codex), KEPT, "Codex");
    assert_eq!(moved(AgentKind::Claude), KEPT, "Claude");
}

/// The user also names the resumed session as the Lead, in the project where it runs.
#[test]
fn a_resumed_lead_that_the_user_names_again_has_its_tasks_and_workers() {
    let l = Led::new("lead-named-again", AgentKind::Codex);
    l.agent_ends();
    let new = l.resume();
    l.p.choose(&l.p.proj, &new);
    assert_eq!(l.end(&new), KEPT);
}

/// The bot's seat is the named Lead, and the user opens the bot.
#[test]
fn a_bot_that_the_user_opens_goes_on_as_the_lead() {
    let l = Led::new("lead-bot-open", AgentKind::Claude);
    let bot = l.p.bot(); // it takes the role from the named session
    l.p.choose(&l.p.proj, &l.p.lead);
    l.seat_ended(&l.p.lead, &bot, SessionState::Resumable);
    let new = l.opened(&bot);
    assert_ne!(new, l.p.lead);
    assert_eq!(l.roles(), [(); 2].map(|()| Some(new.clone())));
    l.p.end();
}

/// The bot's seat is the named Lead, and a schedule of the bot goes on with its conversation.
#[test]
fn a_lead_bot_that_a_schedule_opens_goes_on_as_the_lead() {
    let l = Led::new("lead-bot-schedule", AgentKind::Claude);
    let bot = l.p.bot(); // it takes the role from the named session
    l.p.choose(&l.p.proj, &l.p.lead);
    l.seat_ended(&l.p.lead, &bot, SessionState::Resumable);
    let before = l.lead();
    let new = l.scheduled(&bot);
    assert_ne!(new.id, l.p.lead);
    assert_eq!(new.agent_session_id, before.agent_session_id);
    assert_eq!(l.roles(), [(); 2].map(|()| Some(new.id.clone())));
    l.p.end();
}

/// The next session of a lead bot starts at most in the mode of the one before it, also when Nunchiro's own setting and
/// Claude's are Full access. A mode that is not known counts as Ask. The words of the start count here: the footer that
/// the agent draws takes the place of the recorded mode.
#[cfg(feature = "measure")]
#[test]
fn the_next_session_of_a_lead_bot_has_no_higher_mode() {
    for way in ["window", "schedule"] {
        for (n, ran) in [Some(Ask), Some(Auto), None].into_iter().enumerate() {
            let l = Led::new(&format!("lead-bot-mode-{way}-{n}"), AgentKind::Claude);
            let bot = l.p.bot();
            l.p.choose(&l.p.proj, &l.p.lead);
            l.seat_ended(&l.p.lead, &bot, SessionState::Resumable);
            let own = l.p.proj.join(".claude");
            fs::create_dir_all(&own).unwrap();
            let own_mode = json!({"permissions": {"defaultMode": "bypassPermissions"}});
            fs::write(own.join("settings.json"), own_mode.to_string()).unwrap();
            {
                let mut core = l.p.core();
                crate::sessions::tests::perm_canon_r2_tests::set_allow_full(&mut core, true);
                let default = core.set_agent_permission(AgentKind::Claude, FullAccess, None);
                default.unwrap();
                let row = &mut core.entries.get_mut(&l.p.lead).unwrap().meta;
                (row.start_mode, row.ran_mode) = (ran, None);
            }
            let new = match way {
                "window" => l.opened(&bot),
                _ => l.scheduled(&bot).id,
            };
            let case = format!("{way}, the Lead ran in {ran:?}");
            assert_eq!(l.roles(), [(); 2].map(|()| Some(new.clone())), "{case}");
            let words = l.p.core().entries[&new].permission.clone();
            let mode = crate::caps::stated_mode(AgentKind::Claude, &[&words]);
            assert_eq!(mode, ran.or(Some(Ask)), "{case}: {words:?}");
            l.p.end();
        }
    }
}

/// The schedule of another bot, and one that starts a new conversation.
#[test]
fn a_schedule_that_does_not_go_on_for_the_lead_gets_no_role() {
    for case in ["another bot", "a new conversation"] {
        let l = Led::new(&format!("lead-schedule-{}", case.len()), AgentKind::Claude);
        l.claude_reads();
        let bot = l.p.bot();
        l.p.choose(&l.p.proj, &l.p.lead);
        let seat = if case == "another bot" {
            let (kind, model) = (AgentKind::Claude, Some("opus"));
            let mut core = l.p.core();
            let seat = start_fake_session(&mut core, &l.p.proj, kind, "seat", model, None);
            core.queue.acp_turn(&seat, true).unwrap();
            core.queue.acp_turn(&seat, false).unwrap();
            drop(core);
            l.seat_ended(&seat, &bot, SessionState::Resumable);
            l.agent_ends();
            seat
        } else {
            l.seat_ended(&l.p.lead, &bot, SessionState::Exited);
            l.p.lead.clone()
        };
        let before = l.row(&seat).agent_session_id;
        let new = l.scheduled(&bot);
        let goes_on = new.agent_session_id == before;
        assert_eq!(goes_on, case == "another bot", "{case}");
        let lead = Some(l.p.lead.clone());
        assert_eq!(l.roles(), [lead.clone(), lead], "{case}");
        assert!(l.p.core().entries.contains_key(&l.p.lead), "{case}");
        l.p.end();
    }
}

#[test]
fn a_resume_that_fails_leaves_the_lead_as_it_was() {
    let l = Led::new("lead-resume-fails", AgentKind::Codex);
    l.agent_ends();
    let launch = l.ready();
    let done =
        l.p.locked(0o500, || l.p.core().start(&launch).map(|s| s.id));
    done.unwrap_err();
    l.p.core().wake_parents();
    l.leads(&l.p.lead, "the role cannot be written");
    l.p.no_start();
    l.p.core().start(&launch).unwrap_err();
    l.leads(&l.p.lead, "the agent does not start");
    fs::remove_file(l.p.home.join("artifacts")).unwrap();
    let new = l.resume();
    assert_eq!(l.end(&new), KEPT);
}

/// The marks go before the role: when they cannot be written, nothing starts and the role is not touched.
#[test]
fn a_mark_that_cannot_be_written_leaves_the_role() {
    let l = Led::new("lead-mark-unwritten", AgentKind::Codex);
    crate::team::mark_outside(&l.p.home, &l.p.lead, Source::Web).unwrap();
    l.agent_ends();
    let launch = l.ready();
    let before = l.stored_ledger();
    // The core writes a mark through no link.
    let marks = l.p.home.join("memory-state/outside");
    let aside = l.p.home.join("memory-state/aside");
    fs::rename(&marks, &aside).unwrap();
    std::os::unix::fs::symlink("nowhere", &marks).unwrap();
    let done = l.p.core().start(&launch).map(|s| s.id);
    fs::remove_file(&marks).unwrap();
    fs::rename(&aside, &marks).unwrap();
    done.unwrap_err();
    assert!(l.stored_ledger() == before, "the ledger was written");
    l.leads(&l.p.lead, "the mark cannot be written");
    let new = l.go(launch);
    assert_eq!(l.p.core().read_outside(&new), Some(Source::Web));
    assert_eq!(l.end(&new), KEPT);
}

/// Each save of the sessions during the start fails once: the Lead is the session that has a row.
#[test]
fn a_resume_that_cannot_be_saved_leaves_one_lead() {
    let mut ends = [0, 0];
    for n in 0..6 {
        let l = Led::new(&format!("lead-resume-save-{n}"), AgentKind::Codex);
        l.agent_ends();
        let mut launch = l.ready();
        crate::room::faults::fail_save(n);
        let started = l.p.core().start(&launch).map(|s| s.id);
        crate::room::faults::fail_save(usize::MAX);
        launch.committed = started.is_ok();
        l.p.core().wake_parents();
        ends[usize::from(started.is_ok())] += 1;
        let lead = started.unwrap_or(l.p.lead.clone());
        assert!(l.p.core().entries.contains_key(&lead), "save {n}");
        l.leads(&lead, &format!("save {n}"));
        l.p.end();
    }
    assert!(ends.iter().all(|n| *n > 0), "failed, started: {ends:?}");
}

/// The new session of an account change cannot take the seat: it is closed, and the old one leads both projects and can
/// be resumed. Also when the role cannot be written back at once.
#[test]
fn a_seat_that_does_not_move_gives_the_role_back() {
    for kind in [AgentKind::Codex, AgentKind::Claude] {
        for locked in [false, true] {
            let case = format!("{kind:?}, folder locked: {locked}");
            let l = Led::new(&format!("lead-seat-stays-{kind:?}-{locked}"), kind);
            l.on_an_account();
            let home = l.p.home.to_path_buf();
            SEAT_STAYS.set(Some(Box::new(move || {
                if locked {
                    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
                }
                "the seat stays".into()
            })));
            let done = l.to_the_other_account();
            fs::set_permissions(&l.p.home, fs::Permissions::from_mode(0o700)).unwrap();
            let err = done.unwrap_err();
            assert!(err.contains("the seat stays"), "{case}: {err}");
            l.p.core().wake_parents();
            l.leads(&l.p.lead, &case);
            let runs: Vec<String> = {
                let core = l.p.core();
                let live = core.entries.values().filter(|e| e.agent_live());
                live.map(|e| e.meta.id.clone()).collect()
            };
            assert_eq!(runs, [l.p.worker.as_str()], "{case}");
            let new = l.resume();
            assert_eq!(l.end(&new), KEPT, "{case}");
        }
    }
}

/// A tick or a refresh inside the start finds a role that names a session without a row, and leaves it there.
#[test]
fn nothing_ends_the_change_during_the_start() {
    let l = Led::new("lead-follow-inside", AgentKind::Codex);
    crate::team::mark_outside(&l.p.home, &l.p.lead, Source::Web).unwrap();
    l.agent_ends();
    let role = || l.p.ledger().coordinator(&l.p.proj);
    let done: Result<(), String> =
        wake::restarts(&mut l.p.core(), &l.p.lead, "never-made", |core| {
            wake::follow(core);
            core.wake_parents();
            core.refresh()?;
            assert_eq!(role().as_deref(), Some("never-made"));
            let marks = crate::team::outside(&core.home, &["never-made".to_string()]);
            assert_eq!(
                marks,
                Some(Source::Web),
                "the marks are there before the start"
            );
            Err("no start".into())
        });
    assert_eq!(done.unwrap_err(), "no start");
    l.leads(&l.p.lead, "after the start");
    l.p.end();
}

/// An agent or a command resumes the conversation: refused while the session is a Lead, and the user still can.
#[test]
fn only_the_user_resumes_the_conversation_of_a_lead() {
    for still_leads in [true, false] {
        let l = Led::new(
            &format!("lead-resume-agent-{still_leads}"),
            AgentKind::Codex,
        );
        l.agent_ends();
        let launch = l.ready().pressed(false);
        if still_leads {
            let done = l.p.core().start(&launch).map(|s| s.id);
            assert_eq!(done, Err(ONLY_THE_USER.to_string()));
            assert!(l.p.core().entries.contains_key(&l.p.lead));
            l.leads(&l.p.lead, "not pressed");
            let new = l.resume();
            assert_eq!(l.end(&new), KEPT);
        } else {
            l.p.choose(&l.p.proj, "");
            l.p.choose(&l.second, "");
            l.go(launch);
            assert_eq!(l.roles(), [None, None]);
            l.p.end();
        }
    }
}

/// The user resumes the conversation in a terminal: of this Mac, or of another Mac that has Full access here. An option
/// of Nunchiro itself, such as `--no-mcp`, is no option of the agent.
#[test]
fn a_lead_that_the_user_resumes_in_a_terminal_stays_the_lead() {
    let link = Some(MachineAccess::FullAccess);
    for (way, kind, access, arg) in [
        ("here", AgentKind::Codex, None, None),
        ("link", AgentKind::Codex, link, None),
        ("no-mcp", AgentKind::Claude, None, Some(NO_MCP_ARG)),
    ] {
        let l = Led::new(&format!("lead-terminal-{way}"), kind);
        l.agent_ends();
        let start = StartSession {
            args: arg.map(String::from).into_iter().collect(),
            ..l.start()
        };
        let new = l.sent("", access, start);
        let new = new.unwrap_or_else(|e| panic!("{way}: {e}")).id;
        l.leads(&new, way);
        assert_eq!(l.end(&new), KEPT, "{way}");
    }
}

/// The user resumes a conversation from before `/clear`: it does not know what the Lead did since, so it is refused, and
/// the last one still can be resumed.
#[test]
fn an_earlier_conversation_of_a_lead_does_not_take_the_role() {
    let ways = [
        ("window", EARLIER),
        ("terminal", EARLIER),
        ("link", EARLIER),
        ("agent", ONLY_THE_USER),
    ];
    let told = ways.map(|(way, _)| {
        let l = Led::new(&format!("lead-earlier-{way}"), AgentKind::Claude);
        let start = l.earlier();
        l.agent_ends();
        let before = l.holds();
        let done = match way {
            "terminal" => l.sent("", None, start),
            "link" => l.sent("", Some(MachineAccess::FullAccess), start),
            _ => {
                let launch = l.pressed(start).pressed(way == "window");
                l.p.core().start(&launch)
            }
        };
        let told = done.map(|s| s.id).err();
        if told.is_some() {
            assert!(l.holds() == before, "{way}");
            l.leads(&l.p.lead, way);
            let new = l.resume();
            assert_eq!(l.end(&new), KEPT, "{way}");
        } else {
            l.p.end();
        }
        (way, told)
    });
    assert_eq!(told, ways.map(|(way, text)| (way, Some(text.to_string()))));
}

/// A closed Lead gave the role up: an earlier conversation of it is a session as any other.
#[test]
fn an_earlier_conversation_of_a_closed_lead_starts_without_the_role() {
    let l = Led::new("lead-earlier-closed", AgentKind::Claude);
    let start = l.earlier();
    l.agent_ends();
    l.p.close(&l.p.lead);
    l.p.core().finish_close(u64::MAX);
    let new = l.sent("", None, start).unwrap();
    assert!(l.p.runs(&new.id));
    let [first, second] = l.roles();
    assert_eq!(first, None);
    assert_ne!(second, Some(new.id)); // the close clears the first project; the second can still name the closed session
    l.p.end();
}

/// An option of the agent can make another conversation of it, and that one is not the Lead.
#[test]
fn a_terminal_resume_with_options_of_the_agent_is_refused() {
    let options: [(AgentKind, &[&str]); 4] = [
        (AgentKind::Claude, &["--fork-session"]),
        (AgentKind::Claude, &[NO_MCP_ARG, "--fork-session"]),
        (AgentKind::Claude, &["--resume", "another-conversation"]),
        (
            AgentKind::Codex,
            &["--dangerously-bypass-approvals-and-sandbox"],
        ),
    ];
    for (n, (kind, args)) in options.into_iter().enumerate() {
        let l = Led::new(&format!("lead-options-{n}"), kind);
        l.agent_ends();
        let before = l.holds();
        for access in [None, Some(MachineAccess::FullAccess)] {
            let start = StartSession {
                args: args.iter().map(|a| a.to_string()).collect(),
                ..l.start()
            };
            let done = l.sent("", access, start).map(|s| s.id);
            let case = format!("{args:?}, {access:?}");
            assert_eq!(done, Err(ONLY_THE_USER.to_string()), "{case}");
            assert!(l.holds() == before, "{case}");
            l.leads(&l.p.lead, &case);
        }
        l.p.end();
    }
}

/// Another Mac with a lower access names no Lead here.
#[test]
fn a_link_without_full_access_does_not_resume_a_lead() {
    use MachineAccess::{ApprovalRequired, Auto, AutoAcceptEdits};
    let l = Led::new("lead-link-lower", AgentKind::Codex);
    l.agent_ends();
    let before = l.holds();
    for access in [ApprovalRequired, AutoAcceptEdits, Auto] {
        let done = l.sent("", Some(access), l.start()).map(|s| s.id);
        assert_eq!(done, Err(ONLY_THE_USER.to_string()), "{access:?}");
        assert!(l.holds() == before, "{access:?}");
        l.leads(&l.p.lead, "a lower access");
    }
    l.p.end();
}

/// An agent of this Mac asks, and one of another Mac that has Full access here and started the session of the Lead.
#[test]
fn an_agent_does_not_resume_a_lead() {
    let l = Led::new("lead-agent-asks", AgentKind::Codex);
    let other = l.p.other("other");
    l.agent_ends();
    let before = l.holds();
    let start = || StartSession {
        model: None,
        ..l.start()
    };
    for id in [&l.p.worker, &other] {
        let token = l.p.core().entries[id].token.clone().unwrap();
        let done = l.sent(&token, None, start()).map(|s| s.id);
        assert_eq!(done, Err(ONLY_THE_USER.to_string()), "here");
        assert!(l.holds() == before, "here");
        l.leads(&l.p.lead, "an agent here");
    }
    let id = crate::machines::forwarded_caller_id("12345678-1234-1234-1234-1234567890ab", "far");
    for (owned, refused) in [
        (false, "resume outside session grants"),
        (true, ONLY_THE_USER),
    ] {
        if owned {
            let (lead, far) = (l.p.lead.clone(), id.clone());
            l.p.core().grants.parents.insert(lead, far);
        }
        let caller = crate::machines::Caller {
            id: id.clone(),
            project: l.p.proj.clone(),
            permission_answers: false,
            after_reading: None,
            access: Some(MachineAccess::FullAccess),
        };
        let stopping = std::sync::atomic::AtomicBool::new(false);
        let done = crate::machines::forwarded(
            &l.p.reg,
            &l.p.home,
            caller,
            asked(start()),
            &stopping,
            None,
        );
        assert_eq!(started(done).map(|s| s.id), Err(refused.to_string()));
        assert!(l.holds() == before, "owned: {owned}");
        l.leads(&l.p.lead, "an agent of another Mac");
    }
    l.p.end();
}

/// Three Macs, each with a Lead that ended: only the one that holds the resumed Lead changes.
#[test]
fn a_resume_over_a_link_changes_only_the_mac_of_the_lead() {
    let macs =
        ["one", "two", "three"].map(|name| Led::new(&format!("lead-mac-{name}"), AgentKind::Codex));
    macs.iter().for_each(Led::agent_ends);
    for (at, mac) in macs.iter().enumerate() {
        let before = macs.each_ref().map(Led::holds);
        let new = mac.sent("", Some(MachineAccess::FullAccess), mac.start());
        let new = new.unwrap_or_else(|e| panic!("Mac {at}: {e}")).id;
        mac.leads(&new, "the Mac of the Lead");
        for (other, held) in before.iter().enumerate() {
            assert_eq!(macs[other].holds() == *held, other != at, "{at}, {other}");
        }
    }
    for mac in macs {
        mac.p.end();
    }
}

/// Two resumes are ready. The session of the first one ends while the second one starts.
#[test]
fn a_second_resume_does_not_take_the_new_lead_away() {
    let l = Led::new("lead-second-resume", AgentKind::Codex);
    l.agent_ends();
    let again = l.start();
    let (first, second) = (l.ready(), l.ready());
    let new = l.go(first);
    let id = new.clone();
    IN_REFRESH.set(Some((1, Box::new(move |core| ends(core, &id))))); // the first one looks for a Lead
    let done = l.p.core().start(&second).map(|s| s.id);
    assert_eq!(done, Err(ONLY_THE_USER.to_string()));
    assert!(l.p.core().entries.contains_key(&new));
    l.leads(&new, "after the second resume");
    let next = l.go(l.pressed(again));
    l.leads(&next, "resumed again");
    l.p.end();
}

/// Two sessions have the conversation of the Lead, as an account change leaves them when the core stops in its undo:
/// the other one takes nothing away, and the user can resume the conversation.
#[test]
fn a_restart_of_another_session_does_not_take_the_lead_away() {
    let restart = |way: &str| {
        let l = Led::new(&format!("lead-two-rows-{way}"), AgentKind::Codex);
        l.agent_ends();
        let other = l.p.other("other");
        {
            let conversation = l.lead().agent_session_id;
            let mut core = l.p.core();
            core.queue.acp_turn(&other, true).unwrap();
            core.queue.acp_turn(&other, false).unwrap();
            core.entries.get_mut(&other).unwrap().meta.agent_session_id = conversation;
        }
        let done = if way == "model" {
            let done = l.p.try_switch(&other);
            assert!(done.is_ok() || l.p.runs(&other), "refused before the stop");
            done
        } else {
            ends(&mut l.p.core(), &other);
            l.card_of(&other).map(|s| s.id)
        };
        let refused = done == Err(ONLY_THE_USER.to_string());
        let row = l.p.core().entries.contains_key(&l.p.lead);
        if !refused {
            l.p.end();
            return (refused, row, None);
        }
        l.leads(&l.p.lead, way);
        if l.p.runs(&other) {
            ends(&mut l.p.core(), &other);
        }
        let new = l.resume();
        (refused, row, Some(l.end(&new)))
    };
    let had = ["model", "card"].map(|way| (way, restart(way)));
    let want = ["model", "card"].map(|way| (way, (true, true, Some(KEPT))));
    assert_eq!(had, want);
}

/// The Lead starts again before a tick gave the role back: the change before it ends first, on each way.
#[test]
fn an_open_change_ends_before_the_lead_starts_again() {
    type Way = fn(&Led) -> String;
    let ways: [(&str, Way); 4] = [
        ("resume", |l| l.resume()),
        ("card", |l| l.card().id),
        ("account", |l| l.to_the_other_account().unwrap().id),
        ("model", |l| l.p.switch(&l.p.lead)),
    ];
    for (way, go) in ways {
        let l = Led::new(&format!("lead-open-change-{way}"), AgentKind::Codex);
        match way {
            "account" => l.on_an_account(),
            "model" => {}
            _ => l.agent_ends(),
        }
        l.p.half();
        let new = go(&l);
        l.leads(&new, way);
        l.p.end();
    }
}

/// That change cannot be saved: the Lead does not start, and a later tick gives the role back.
#[test]
fn a_lead_waits_for_the_change_before_it() {
    let l = Led::new("lead-open-unsaved", AgentKind::Codex);
    l.agent_ends();
    l.p.half();
    l.p.core().refresh().unwrap();
    let done = l.p.locked(0o500, || {
        wake::restarts(&mut l.p.core(), &l.p.lead, "next", |_| Ok(()))
    });
    let err = done.unwrap_err();
    assert!(err.contains("not saved yet"), "{err}");
    l.p.core().wake_parents();
    l.leads(&l.p.lead, "after the next tick");
    l.p.end();
}

/// The change before it gave the role to another session: the old Lead starts again as any other session.
#[test]
fn a_replaced_lead_starts_again_without_the_role() {
    let p = Place::new("lead-replaced");
    let before = p.other("before");
    p.ledger().name_lead(&p.proj, None, &before).unwrap();
    crate::room::faults::fail_save(2); // after the two saves that join the two Leads
    let taken = p.core().take_role(&p.proj, &before, &p.lead);
    taken.unwrap();
    assert_eq!(p.ledger().unfollowed().unwrap().len(), 1);
    crate::room::faults::fail_save(usize::MAX);
    let inside = wake::restarts(&mut p.core(), &before, "never-made", |core| {
        let open = Ledger::open(&core.home).unfollowed()?.len();
        Ok((core.grants.led.clone(), open))
    });
    assert_eq!(inside, Ok((None, 0)));
    assert_eq!(p.ledger().coordinator(&p.proj).as_ref(), Some(&p.lead));
    p.end();
}

/// A start that is refused before the role moves forgets nothing that a worker told.
#[test]
fn a_refused_start_forgets_no_line_of_a_worker() {
    let l = Led::new("lead-refused-lines", AgentKind::Codex);
    l.a_line_waits();
    l.agent_ends();
    l.p.core().refresh().unwrap();
    let told = l.p.core().wakes.clone();
    let done = l.p.locked(0o500, || {
        wake::restarts(&mut l.p.core(), &l.p.lead, "next", |_| Ok(()))
    });
    done.unwrap_err();
    assert_eq!(l.p.core().wakes, told);
    l.p.end();
}

/// The core restarts, as after an update of the app, and the agent of the Lead runs on.
#[test]
fn a_running_lead_stays_the_lead_after_a_core_restart() {
    let l = Led::new("lead-core-restart", AgentKind::Codex);
    l.p.core().leave().unwrap();
    *l.p.core() = Sessions::open(&l.p.home).unwrap();
    assert!(l.p.runs(&l.p.lead));
    l.leads(&l.p.lead, "after the core restart");
    l.agent_ends();
    let new = l.resume();
    l.leads(&new, "resumed after it");
    l.p.end();
}

/// The user names another Lead, or none, while the start is prepared.
#[test]
fn a_choice_during_the_preparation_stays() {
    for nobody in [false, true] {
        let l = Led::new(&format!("lead-choice-prepare-{nobody}"), AgentKind::Codex);
        let other = l.p.other("other");
        l.agent_ends();
        let launch = l.ready();
        let chosen = (!nobody).then_some(other);
        l.p.choose(&l.p.proj, chosen.as_deref().unwrap_or_default());
        let new = l.go(launch);
        let ledger = l.p.ledger();
        assert_eq!(ledger.coordinator(&l.p.proj), chosen);
        assert_eq!(ledger.coordinator(&l.second).as_ref(), Some(&new));
        assert_eq!(l.p.lead_of(&l.second_task), Some(new));
        l.p.end();
    }
}

#[test]
fn two_starts_at_the_same_moment_leave_one_lead() {
    let l = Led::new("lead-two-starts", AgentKind::Codex);
    l.agent_ends();
    let (first, second) = (l.ready(), l.ready());
    let new = l.go(first);
    l.p.core().start(&second).unwrap_err();
    l.leads(&new, "after the second start");
    assert_eq!(l.end(&new), KEPT);
}

/// The new session has the mode, the grants and the outside mark that the same start without the role gives it.
#[test]
fn the_role_brings_no_rights() {
    let rights = |leads: bool| {
        let l = Led::new(&format!("lead-rights-{leads}"), AgentKind::Codex);
        crate::team::mark_outside(&l.p.home, &l.p.lead, Source::Web).unwrap();
        l.ran_in(Some(FullAccess)); // it limits nothing
        if !leads {
            l.p.choose(&l.p.proj, "");
            l.p.choose(&l.second, "");
        }
        l.agent_ends();
        let new = l.resume();
        let mark = l.p.core().read_outside(&new);
        let row = serde_json::to_value(&l.p.core().entries[&new].meta).unwrap();
        let home = l.p.home.to_str().unwrap().to_string();
        let row = [
            "start_mode",
            "ran_mode",
            "effective_grants",
            "reach",
            "read_only",
            "machine_access",
            "no_mcp",
            "home_lock",
            "level",
        ]
        .map(|key| (key, row[key].to_string().replace(&home, "home")));
        l.p.end();
        (mark, row)
    };
    let with_the_role = rights(true);
    assert_eq!(with_the_role.0, Some(Source::Web));
    assert_eq!(with_the_role, rights(false));
}

/// What a worker reaches while its Lead does not run is told to the next session of the Lead, once.
#[test]
fn a_report_to_an_ended_lead_reaches_its_next_session_once() {
    let cases = ["it was ended", "the line waited", "the end is not seen yet"];
    for (n, case) in cases.into_iter().enumerate() {
        let l = Led::new(&format!("lead-report-{n}"), AgentKind::Codex);
        if case != "it was ended" {
            l.a_line_waits();
        }
        match case {
            "the end is not seen yet" => l.agent_ends_unseen(),
            _ => l.agent_ends(),
        }
        if case == "it was ended" {
            l.worker_turn();
        }
        l.p.core().wake_parents();
        let new = l.resume();
        for _ in 0..3 {
            l.p.core().wake_parents();
        }
        assert_eq!(l.lines_of_worker(&new), 1, "{case}");
        l.p.end();
    }
}

/// The next session of a Lead runs at most in the mode of the one before it, on each way. A mode that is not known
/// counts as Ask.
#[cfg(feature = "measure")]
#[test]
fn the_next_session_of_a_lead_has_no_higher_mode() {
    type Way = fn(&Led) -> Session;
    let resume: Way = |l| {
        l.agent_ends();
        l.row(&l.resume())
    };
    let card: Way = |l| {
        l.agent_ends();
        l.card()
    };
    let account: Way = |l| {
        l.on_an_account();
        l.to_the_other_account().unwrap()
    };
    let switch: Way = |l| l.row(&l.p.switch(&l.p.lead));
    let ways = [
        ("resume", resume),
        ("card", card),
        ("account", account),
        ("model", switch),
    ];
    for (way, go) in ways {
        for (n, ran) in [Some(Ask), Some(Auto), None].into_iter().enumerate() {
            let l = Led::new(&format!("lead-mode-{way}-{n}"), AgentKind::Codex);
            let default =
                l.p.core()
                    .set_agent_permission(AgentKind::Codex, Auto, None);
            default.unwrap();
            l.ran_in(ran);
            let new = go(&l);
            // A model switch takes the words of the running session: they name no mode when that one has none.
            let want = if way == "model" {
                ran
            } else {
                ran.or(Some(Ask))
            };
            assert_eq!(new.start_mode, want, "{way}, the Lead ran in {ran:?}");
            l.leads(&new.id, way);
            l.p.end();
        }
    }
}

/// So it is for a resume in a terminal, here or on another Mac with Full access, also when it names a higher mode.
#[cfg(feature = "measure")]
#[test]
fn a_terminal_gives_the_next_session_of_a_lead_no_higher_mode() {
    let link = Some(MachineAccess::FullAccess);
    let ways = [
        ("here", None, None),
        ("here-named", None, Some(CanonicalMode::Auto)),
        ("link", link, None),
        ("link-named", link, Some(CanonicalMode::Auto)),
    ];
    for (way, access, permission_mode) in ways {
        for (n, ran) in [Some(Ask), Some(Auto), None].into_iter().enumerate() {
            let l = Led::new(&format!("lead-term-{way}-{n}"), AgentKind::Codex);
            let default =
                l.p.core()
                    .set_agent_permission(AgentKind::Codex, Auto, None);
            default.unwrap();
            l.ran_in(ran);
            l.agent_ends();
            let start = StartSession {
                permission_mode: permission_mode.map(Into::into),
                ..l.start()
            };
            let new = l.sent("", access, start);
            let new = new.unwrap_or_else(|e| panic!("{way}, the Lead ran in {ran:?}: {e}"));
            let mode = l.row(&new.id).start_mode;
            let lower = |mode| crate::caps::rank(mode) <= crate::caps::rank(ran.unwrap_or(Ask));
            assert!(
                mode.is_some_and(lower),
                "{way}, the Lead ran in {ran:?}: {mode:?}"
            );
            l.leads(&new.id, way);
            l.p.end();
        }
    }
}

/// The mode of the session before counts for a Lead only.
#[test]
fn a_session_that_is_no_lead_starts_in_the_chosen_mode() {
    let l = Led::new("no-lead-mode", AgentKind::Codex);
    let default =
        l.p.core()
            .set_agent_permission(AgentKind::Codex, Auto, None);
    default.unwrap();
    l.ran_in(Some(Ask));
    l.p.choose(&l.p.proj, "");
    l.p.choose(&l.second, "");
    l.agent_ends();
    assert_eq!(l.row(&l.resume()).start_mode, Some(Auto));
    l.p.end();
}

/// A second resume and a side chat of a Lead that runs, and its conversation in another project.
#[test]
fn a_start_that_does_not_go_on_for_the_lead_moves_nothing() {
    let l = Led::new("lead-runs-on", AgentKind::Codex);
    let before = l.stored_ledger();
    let again = l.ready(); // it takes the lock of the core too
    let again = l.p.core().start(&again).map(|s| s.id);
    again.unwrap_err();
    assert!(l.stored_ledger() == before, "a second resume");
    let side = [
        "--sandbox",
        "read-only",
        crate::api::SIDE_CHAT_ARG,
        &l.p.lead,
    ];
    l.go(l.pressed(StartSession {
        args: side.map(String::from).into(),
        resume: None,
        ..l.start()
    }));
    l.leads(&l.p.lead, "a side chat");
    l.agent_ends();
    l.go(l.pressed(StartSession {
        project: l.second.clone(),
        ..l.start()
    }));
    l.leads(&l.p.lead, "another project");
    l.p.end();
}

/// Nobody knows whether the session is a Lead: the resume is refused, and its row stays.
#[test]
fn a_resume_waits_for_a_ledger_that_can_be_read() {
    let l = Led::new("lead-ledger-unread", AgentKind::Codex);
    l.agent_ends();
    let launch = l.ready();
    let file = l.p.home.join("ledger.json");
    let set = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
    set(0o000);
    let done = l.p.core().start(&launch).map(|s| s.id);
    set(0o600);
    done.unwrap_err();
    assert!(l.p.core().entries.contains_key(&l.p.lead));
    l.leads(&l.p.lead, "the ledger cannot be read");
    let new = l.go(launch);
    assert_eq!(l.end(&new), KEPT);
}

/// An account change is undone, and one save fails: the stored Lead is a session that is stored too.
#[test]
fn an_undone_account_change_names_a_stored_session() {
    for kind in [AgentKind::Codex, AgentKind::Claude] {
        for n in 0..3 {
            let case = format!("{kind:?}, save {n}");
            let l = Led::new(&format!("lead-undo-{kind:?}-{n}"), kind);
            l.on_an_account();
            SEAT_STAYS.set(Some(Box::new(move || {
                crate::room::faults::fail_save(n);
                "the seat stays".into()
            })));
            l.to_the_other_account().unwrap_err();
            crate::room::faults::fail_save(usize::MAX);
            let stored = fs::read(l.p.home.join("sessions.json")).unwrap();
            let stored: Value = serde_json::from_slice(&stored).unwrap();
            let rows = stored["sessions"].as_array().unwrap();
            let role = l.p.ledger().coordinator(&l.p.proj).unwrap();
            assert!(rows.iter().any(|row| row["id"] == *role), "{case}");
            l.p.core().wake_parents();
            l.leads(&l.p.lead, &case);
            l.p.end();
        }
    }
}

/// The new session is closed, or it will be, before the change is complete: the role goes back.
#[test]
fn a_new_session_that_closes_completes_no_change() {
    for (n, case) in ["closed", "in its Undo time", "its agent does not end yet"]
        .into_iter()
        .enumerate()
    {
        let p = Place::new(&format!("lead-new-closes-{n}"));
        let next = p.other("next");
        wake::lead_restarts(&mut p.core(), &p.lead, &next).unwrap();
        {
            let mut core = p.core();
            match case {
                "closed" => drop(core.close_unsaved(&next, true).unwrap()),
                "in its Undo time" => drop(core.close_later(&next, true).unwrap()),
                _ => {
                    let live = unsafe { libc::getpgrp() } as u32;
                    exit_proof::record_hold(&mut core, &next, vec![live], false, true);
                }
            }
            core.wake_parents();
        }
        assert_eq!(p.state(), all(&p.lead), "{case}");
        p.settled();
        p.end();
    }
}

/// A change of a Lead is not saved yet: another session starts again all the same.
#[test]
fn only_a_lead_waits_for_the_change_before_it() {
    let p = Place::new("lead-others-go");
    let (before, other) = (p.other("before"), p.other("other"));
    p.ledger().name_lead(&p.proj, None, &before).unwrap();
    crate::room::faults::fail_save(2); // after the two saves that join the two Leads
    let taken = p.core().take_role(&p.proj, &before, &p.lead);
    taken.unwrap();
    let open = || p.ledger().unfollowed().unwrap().len();
    assert_eq!(open(), 1, "the takeover is saved already");
    for id in [&other, &p.worker] {
        crate::room::faults::fail_save(1); // after the save that joins the two Leads
        let done = wake::restarts(&mut p.core(), id, "never-made", |_| Ok(()));
        crate::room::faults::fail_save(usize::MAX);
        assert_eq!(done, Ok(()));
        assert_eq!(open(), 1, "it waits for the next tick");
    }
    p.core().wake_parents();
    // Not `settled`: a Lead that the user names takes the task of nobody too.
    assert_eq!(open(), 0, "the next tick ends it");
    assert_eq!(p.ledger().coordinator(&p.proj).as_ref(), Some(&p.lead));
    p.end();
}
