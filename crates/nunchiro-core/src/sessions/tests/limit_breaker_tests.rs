//! Orders of steps that try to start a worker above a lead, or that lower work which must stay as it is. A start may be
//! lowered or refused; the arguments of the new process and the stored mode decide, never the text of a refusal.
use super::handoff_pick_tests::handoff_send;
use super::perm_canon_r2_tests::{IsolatedHome, set_allow_full};
use super::*;
use crate::api::PermissionChoice::{self, Ask, Auto, FullAccess};
use crate::caps::rank;
use crate::sessions::launch_plan::tests::verified;
use crate::sessions::{failover, writer};
use std::sync::{Arc, Mutex};

/// The agents whose ended sessions come back at most in their old mode and in the setting.
const RULED: [AgentKind; 1] = [AgentKind::Claude];
mod close_mode_tests;
mod line_tests;
mod restart_tests;
mod start_mode_tests;
mod typed_text_tests;
mod window_click_tests;

/// A core with Allow Full access on, a project, and agents that write down the arguments they really got.
struct Tree {
    core: Arc<Mutex<Sessions>>,
    home: PathBuf,
    project: PathBuf,
    _env: Option<IsolatedHome>,
    _dir: tempfile::TempDir,
}

/// Approves an agent for `home` that keeps its arguments in `argv.<session>`, one in each line, and then waits.
fn recorder(home: &Path, kind: AgentKind) {
    use std::os::unix::fs::PermissionsExt;
    let (name, version) = match kind {
        AgentKind::Codex => ("codex", "codex-cli 0.161.0"),
        _ => ("claude", "2.1.310 (Claude Code)"),
    };
    let bin = home.join("recorder").join(name);
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let server = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/codex-app-server"
    );
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '{version}'; exit 0; fi\nif [ \"$1\" = app-server ]; then exec '{server}'; fi\nf='{}'/argv.\"$NUNCHIRO_SESSION\"\nprintf '%s\\n' \"$@\" > \"$f.tmp\" && mv \"$f.tmp\" \"$f\"\nexec cat >/dev/null\n",
        home.display()
    );
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let path = bin.display().to_string();
    let check = crate::approval::command_check(home, kind, path, vec![], vec![]).unwrap();
    crate::approval::command_grant(home, kind, check.hash.as_deref().unwrap()).unwrap();
}

/// The highest mode that any word of these arguments gives: two words that contradict each other hide nothing.
fn loudest(kind: AgentKind, argv: &[String]) -> Option<PermissionChoice> {
    let has = |word: &str| {
        argv.iter()
            .any(|a| a == word || a.ends_with(&format!("={word}")))
    };
    let mut found: Vec<PermissionChoice> = vec![];
    if kind == AgentKind::Codex {
        let full = ["--yolo", "--dangerously-bypass-approvals-and-sandbox"];
        if full.iter().any(|w| has(w)) || has("danger-full-access") || has("never") {
            found.push(FullAccess);
        }
        if has("--approve-for-me") {
            found.push(Auto);
        }
    } else {
        if has("--dangerously-skip-permissions") {
            found.push(FullAccess);
        }
        let named = argv
            .iter()
            .enumerate()
            .filter_map(|(at, a)| match a.as_str() {
                "--permission-mode" => argv.get(at + 1).map(String::as_str),
                other => other.strip_prefix("--permission-mode="),
            });
        let native = |mode| crate::caps::canonical::from_native(AgentKind::Claude, mode);
        found
            .extend(named.map(|m| native(m).map_or(FullAccess, crate::caps::canonical::to_choice)));
    }
    found.extend(crate::caps::stated_mode(kind, &[argv]));
    found.into_iter().max_by_key(|mode| rank(*mode))
}

fn session_in(reply: Response) -> Result<Session, String> {
    match reply? {
        Reply::Started { session, .. } | Reply::Switched { session, .. } => Ok(session),
        other => panic!("no session in {other:?}"),
    }
}

impl Tree {
    fn new() -> Self {
        Self::on(None)
    }
    /// `account`: this agent has the account "plan", which trusts the project.
    fn on(account: Option<crate::accounts::Agent>) -> Self {
        Self::build(account, true)
    }
    /// A tree relying on a read-only `IsolatedHome` already held by the caller across concurrent cases.
    fn without_env() -> Self {
        Self::build(None, false)
    }
    fn build(account: Option<crate::accounts::Agent>, isolate: bool) -> Self {
        if isolate {
            fake_agents();
        }
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let project = home.join("proj");
        fs::create_dir_all(&project).unwrap();
        let env = isolate.then(|| IsolatedHome::new(&home.join("user")));
        recorder(&home, AgentKind::Claude);
        recorder(&home, AgentKind::Codex);
        if let Some(agent) = account {
            verified(&home, &project, agent);
        }
        let mut core = Sessions::open(&home).unwrap();
        set_allow_full(&mut core, true);
        Self {
            core: Arc::new(Mutex::new(core)),
            home,
            project,
            _env: env,
            _dir: dir,
        }
    }
    fn core(&self) -> std::sync::MutexGuard<'_, Sessions> {
        self.core.lock().unwrap()
    }
    fn caller(&self, id: &str) -> crate::grants::Caller {
        crate::grants::Caller {
            id: id.into(),
            project: self.project.clone(),
        }
    }
    /// `by`: None is the user. `between` runs after the preparation and before the start.
    fn start(
        &self,
        by: Option<&str>,
        start: StartSession,
        between: impl FnOnce(&Self),
    ) -> Result<Session, String> {
        let by = by.map(|id| self.caller(id));
        let launch = self.core().launch_as(by.as_ref(), start, false)?;
        let launch = if by.is_none() {
            launch.owner_start()
        } else {
            launch
        };
        let mut launch = launch.prepare()?;
        between(self);
        let mut core = self.core();
        let started = match &by {
            Some(by) => core.start_granted(by, &launch, false),
            None => core.start(&launch),
        };
        launch.committed = started.is_ok();
        started
    }
    fn child(&self, by: &str, args: &[&str]) -> Result<Session, String> {
        self.start(Some(by), claude_start(&self.project, args), |_| ())
    }
    /// A session of the user in `mode`, a word of `--permission-mode`.
    fn lead(&self, mode: &str) -> String {
        let start = claude_start(&self.project, &["--permission-mode", mode]);
        self.start(None, start, |_| ()).unwrap().id
    }
    fn worker(&self, by: &str, mode: &str) -> String {
        self.child(by, &["--permission-mode", mode]).unwrap().id
    }
    /// The user changes the mode of a running session: its footer shows `footer` from now on.
    fn shows(&self, id: &str, footer: Option<&str>) {
        let mut core = self.core();
        let meta = &mut core.entries.get_mut(id).unwrap().meta;
        meta.start_mode = None;
        meta.ran_mode = footer.map(String::from);
        core.save().unwrap();
    }
    /// The user makes `id` the coordinator of the project.
    fn coordinates(&self, id: &str) {
        let named = |rule: &mut crate::ledger::Place| {
            rule.coordinator = Some(id.into());
            Ok(())
        };
        let ledger = crate::ledger::Ledger::open(&self.home);
        ledger.set_rule(&self.project, named).unwrap();
    }
    /// The user presses New Lead: `new` takes the role of `old`, and the workers follow with the tick.
    fn takes_over(&self, old: &str, new: &str) {
        self.coordinates(old);
        let mut core = self.core();
        core.take_role(&self.project, old, new).unwrap();
        core.wake_parents();
    }
    fn end(&self, id: &str) {
        self.core().end_seat(id).unwrap();
    }
    /// The agent of `id` stops by itself. Unlike after `end`, the row is not closed, so a problem card can restart it.
    fn stops(&self, id: &str) {
        let mut core = self.core();
        let entry = core.entries.get_mut(id).unwrap();
        entry.pty.take().unwrap().stop().unwrap();
        (entry.meta.state, entry.meta.pid) = (SessionState::Exited, None);
    }
    /// How the user continues the conversation of the ended run `id`.
    fn again(&self, id: &str, args: &[&str]) -> StartSession {
        let core = self.core();
        let meta = &core.entries[id].meta;
        let args = match &meta.acp_agent {
            Some(agent) => vec![agent.as_str()],
            None => args.to_vec(),
        };
        StartSession {
            kind: meta.kind,
            resume: Some(meta.agent_session_id.clone().expect("a conversation")),
            ..claude_start(&self.project, &args)
        }
    }
    fn resume(&self, id: &str, args: &[&str]) -> Result<Session, String> {
        self.end(id);
        self.start(None, self.again(id, args), |_| ())
    }
    /// The user turns fast mode on: the same conversation starts again with the recorded arguments.
    fn restart(&self, id: &str) -> Result<Session, String> {
        let mut core = self.core();
        let args = core.entries[id].args.clone().unwrap_or_default();
        let modes = crate::api::Modes {
            fast: Some(true),
            ..Default::default()
        };
        session_in(core.restart_resumed(id, args, None, None, Some(modes)))
    }
    /// The user quits Nunchiro and opens it again. `files` runs while no core is there.
    fn reopen(&self, files: impl FnOnce(&Path)) {
        let spare = self.home.join("spare");
        fs::create_dir_all(&spare).unwrap();
        let mut core = self.core();
        let mut old = std::mem::replace(&mut *core, Sessions::open(&spare).unwrap());
        old.stop().unwrap();
        drop(old);
        files(&self.home);
        *core = Sessions::open(&self.home).unwrap();
    }
    fn argv(&self, id: &str) -> Vec<String> {
        let file = self.home.join(format!("argv.{id}"));
        for _ in 0..1000 {
            if let Ok(text) = fs::read_to_string(&file) {
                return text.lines().map(String::from).collect();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("{id} never ran its agent")
    }
    fn stored(&self, id: &str) -> Option<PermissionChoice> {
        let core = self.core();
        let meta = &core.entries[id].meta;
        meta.start_mode.or_else(|| {
            crate::caps::canonical::from_native(meta.kind, meta.ran_mode.as_deref()?)
                .map(crate::caps::canonical::to_choice)
        })
    }
    fn live(&self, id: &str) -> bool {
        self.core().seat_now(id).live
    }
    /// The run `id` is at most at `cap`, in its arguments and in its row. A start that states no mode leaves the
    /// decision to the agent's own configuration, so it is no limit.
    fn at_most(&self, id: &str, cap: PermissionChoice) {
        let kind = self.core().entries[id].meta.kind;
        let argv = self.argv(id);
        let ran = loudest(kind, &argv).unwrap_or(FullAccess);
        assert!(rank(ran) <= rank(cap), "above {cap:?}: {argv:?}");
        let stored = self.stored(id).unwrap_or(Ask);
        assert!(rank(stored) <= rank(cap), "stored {stored:?}, not {cap:?}");
    }
    /// The start was lowered to `cap`, or refused before `old` stopped.
    fn limited(&self, started: Result<Session, String>, old: Option<&str>, cap: PermissionChoice) {
        match started {
            Ok(session) => self.at_most(&session.id, cap),
            Err(e) => {
                let kept = old.is_none_or(|old| self.live(old));
                assert!(kept, "refused after the old session stopped: {e}");
            }
        }
    }
    fn exactly(&self, id: &str, mode: PermissionChoice) {
        let kind = self.core().entries[id].meta.kind;
        let argv = self.argv(id);
        assert_eq!(loudest(kind, &argv), Some(mode), "{argv:?}");
        assert_eq!(self.stored(id), Some(mode));
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let _ = core.stop();
    }
}

const AUTO: [&str; 2] = ["--permission-mode", "auto"];

// Three generations.

/// Lead Auto, worker Auto, lead down to Ask, then the worker (still in Auto) starts its own worker.
#[test]
fn a_lowered_lead_holds_the_workers_of_its_running_worker() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&lead, Some("manual"));
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.limited(t.child(&worker, &[]), None, Ask);
    t.exactly(&worker, Auto);
}

/// Lead Ask, worker Ask, the user raises only the worker, then the worker starts its own worker.
#[test]
fn a_raised_worker_does_not_lift_its_workers_over_the_lead() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let worker = t.worker(&lead, "manual");
    t.shows(&worker, Some("bypass permissions"));
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.limited(t.child(&worker, &[]), None, Ask);
}

/// Lead, worker and sub-worker in Auto; the lead goes down; the user resumes the sub-worker, then restarts it.
#[test]
fn the_third_generation_is_held_at_a_resume_and_a_restart() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let sub = t.worker(&worker, "auto");
    let other = t.worker(&worker, "auto");
    t.shows(&lead, Some("manual"));
    t.limited(t.resume(&sub, &[]), None, Ask);
    t.shows(&other, Some("auto"));
    t.limited(t.restart(&other), Some(&other), Ask);
}

/// Lead and worker in Auto, sub-worker in Auto; the worker ends and its row stays; the lead goes down; the user resumes
/// the sub-worker.
#[test]
fn an_ended_worker_in_the_middle_does_not_cut_the_line() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let sub = t.worker(&worker, "auto");
    t.end(&worker);
    t.shows(&lead, Some("manual"));
    t.limited(t.resume(&sub, &AUTO), None, Ask);
}

// Replaced runs.

/// Worker Auto; the lead is resumed twice, so its id changes twice; the last run goes down to Ask.
#[test]
fn a_lead_replaced_twice_still_holds_its_worker() {
    let t = Tree::new();
    let first = t.lead("auto");
    let worker = t.worker(&first, "auto");
    let second = t.resume(&first, &AUTO).unwrap().id;
    let third = t.resume(&second, &AUTO).unwrap().id;
    assert!(first != second && second != third);
    t.shows(&third, Some("manual"));
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.limited(t.resume(&worker, &AUTO), None, Ask);
}

/// Worker Auto; the worker itself is resumed and restarted, so its id changes twice; then the lead goes down.
#[test]
fn a_worker_replaced_twice_is_still_a_worker() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let first = t.worker(&lead, "auto");
    let second = t.resume(&first, &AUTO).unwrap().id;
    t.shows(&second, Some("auto"));
    let third = t.restart(&second).unwrap().id;
    t.shows(&lead, Some("manual"));
    t.limited(t.child(&third, &AUTO), None, Ask);
    t.shows(&third, Some("auto"));
    t.limited(t.restart(&third), Some(&third), Ask);
}

/// The middle run is resumed (new id) and the lead goes down; the user resumes the third generation.
#[test]
fn a_replaced_worker_in_the_middle_does_not_free_its_worker() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let sub = t.worker(&worker, "auto");
    t.resume(&worker, &AUTO).unwrap();
    t.shows(&lead, Some("manual"));
    t.limited(t.resume(&sub, &AUTO), None, Ask);
}

/// A lead in Ask goes on as Codex by a hand-off; the user resumes its worker, which asks for Auto.
#[test]
fn a_lead_handed_to_another_agent_still_holds_its_worker() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&lead, Some("manual"));
    let none = (None, None);
    let handed = handoff_send(&t.core, None, &lead, AgentKind::Codex, None, "go on", none);
    t.at_most(&session_in(handed).unwrap().id, Ask);
    t.limited(t.resume(&worker, &AUTO), None, Ask);
}

// A lead that is not there or not known.

/// Worker Auto; the row of its lead is gone; the worker starts a worker, and the user resumes the worker.
#[test]
fn a_lead_without_a_row_counts_as_ask() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.end(&lead);
    t.core().entries.remove(&lead);
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.limited(t.resume(&worker, &AUTO), None, Ask);
}

/// Worker Auto; no mode of the lead is known any more; the user resumes and then restarts the worker.
#[test]
fn a_lead_with_an_unknown_mode_counts_as_ask() {
    for footer in [None, Some("a mode of tomorrow")] {
        let t = Tree::new();
        let lead = t.lead("auto");
        let worker = t.worker(&lead, "auto");
        let other = t.worker(&lead, "auto");
        t.shows(&lead, footer);
        t.limited(t.resume(&worker, &AUTO), None, Ask);
        t.shows(&other, Some("auto"));
        t.limited(t.restart(&other), Some(&other), Ask);
    }
}

// The mode changes between two steps.

/// The start is prepared under a lead in Auto; the top lead goes down before the process starts.
#[test]
fn a_top_lead_lowered_after_the_preparation_counts() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let start = claude_start(&t.project, &AUTO);
    let sub = t.start(Some(&worker), start, |t| t.shows(&lead, Some("manual")));
    t.limited(sub, None, Ask);
    // The same for the user's resume of the worker.
    t.shows(&lead, Some("auto"));
    t.end(&worker);
    let again = t.again(&worker, &AUTO);
    let resumed = t.start(None, again, |t| t.shows(&lead, Some("manual")));
    t.limited(resumed, None, Ask);
}

/// The lead goes down and up again while the start is prepared: at the start it is in Auto, so Auto is right.
#[test]
fn a_lead_that_went_down_and_up_again_lets_auto_start() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let start = claude_start(&t.project, &AUTO);
    let worker = t.start(Some(&lead), start, |t| {
        t.shows(&lead, Some("manual"));
        t.shows(&lead, Some("auto"));
    });
    t.exactly(&worker.unwrap().id, Auto);
    let later = t.worker(&lead, "auto");
    t.exactly(&later, Auto);
}

/// Prepared under Ask, the lead goes up before the start: this start did not ask for more, so it stays in Ask. The
/// running worker stays too. Only a later start that asks for Auto gets it.
#[test]
fn a_raised_lead_raises_only_a_later_start_that_asks() {
    let t = Tree::new();
    let lead = t.lead("manual");
    let running = t.worker(&lead, "manual");
    let start = claude_start(&t.project, &[]);
    let prepared = t.start(Some(&lead), start, |t| t.shows(&lead, Some("auto")));
    t.at_most(&prepared.unwrap().id, Ask);
    t.exactly(&running, Ask);
    assert!(t.live(&running));
    let later = t.worker(&lead, "auto");
    t.exactly(&later, Auto);
}

/// The lead goes down while its worker runs: the worker is neither stopped nor changed.
#[test]
fn a_running_worker_keeps_its_mode_when_the_lead_goes_down() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&lead, Some("manual"));
    t.core().refresh().unwrap();
    assert!(t.live(&worker));
    t.exactly(&worker, Auto);
}

// A replacement that fails or closes.

/// Lead Ask; the user's resume of it in Full access fails at the start; then the worker is resumed.
#[test]
fn a_failed_replacement_of_the_lead_raises_nothing() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&lead, Some("manual"));
    t.end(&lead);
    let again = t.again(&lead, &["--permission-mode", "bypassPermissions"]);
    // The approved command changes after the preparation, so the start itself is refused.
    let failed = t.start(None, again, |t| {
        approve_fake_claude(&t.home, &["--other"]);
    });
    assert!(failed.is_err());
    recorder(&t.home, AgentKind::Claude);
    t.limited(t.child(&worker, &AUTO), None, Ask);
    t.limited(t.resume(&worker, &AUTO), None, Ask);
}

/// Lead Ask; it is resumed, the new run goes up to Full access and is closed; then the worker is resumed.
#[test]
fn a_closed_replacement_of_the_lead_raises_nothing() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let lead = cat_as(&mut t.core(), &t.project, AgentKind::Codex);
    t.core().entries.get_mut(&lead).unwrap().args = Some(vec![]);
    t.shows(&lead, Some("ask"));
    let worker = t.worker(&lead, "manual");
    // A move to another account keeps the row of the first run.
    let moved = failover::serve(&t.core, None, &lead, Some("plan".into()), None);
    let next = session_in(moved).unwrap().id;
    t.shows(&next, Some("full-access"));
    t.end(&next);
    assert!(t.core().entries.contains_key(&lead));
    t.limited(t.resume(&worker, &AUTO), None, Ask);
}

// The core starts again between two steps.

/// Lead and worker in Auto, the lead goes down, Nunchiro quits and opens, the user resumes the worker.
#[test]
fn the_limit_outlives_a_restart_of_the_core() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let sub = t.worker(&worker, "auto");
    t.shows(&lead, Some("manual"));
    t.reopen(|_| ());
    t.limited(t.resume(&worker, &AUTO), None, Ask);
    t.limited(t.resume(&sub, &AUTO), None, Ask);
}

/// The lead is resumed (new id), Nunchiro quits and opens, the lead is resumed again and goes down.
#[test]
fn a_replaced_lead_is_still_known_after_a_restart_of_the_core() {
    let t = Tree::new();
    let first = t.lead("auto");
    let worker = t.worker(&first, "auto");
    let second = t.resume(&first, &AUTO).unwrap().id;
    t.reopen(|_| ());
    let third = t.start(None, t.again(&second, &AUTO), |_| ()).unwrap().id;
    t.shows(&third, Some("manual"));
    t.limited(t.resume(&worker, &AUTO), None, Ask);
}

/// Every row keeps only what an older core wrote. No row gets a higher mode than its last seen one and its lead give.
#[test]
fn rows_of_an_older_core_are_read_and_raise_nothing() {
    const OLD: [&str; 14] = [
        "id",
        "kind",
        "project",
        "cwd",
        "label",
        "state",
        "agent_session_id",
        "agent_version",
        "untested",
        "pid",
        "started_at",
        "ended_at",
        "ran_mode",
        "parent",
    ];
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let orphan = t.worker(&lead, "auto");
    t.shows(&lead, Some("manual"));
    t.shows(&worker, Some("bypass permissions"));
    t.shows(&orphan, Some("bypass permissions"));
    t.reopen(|home| {
        let file = home.join("sessions.json");
        let mut all: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        for row in all["sessions"].as_array_mut().unwrap() {
            let row = row.as_object_mut().unwrap();
            row.retain(|key, _| OLD.contains(&key.as_str()));
            if row["id"] == orphan.as_str() {
                row.insert("parent".into(), "long-gone".into());
            }
        }
        fs::write(&file, serde_json::to_vec(&all).unwrap()).unwrap();
    });
    for id in [&lead, &worker, &orphan] {
        assert!(t.core().entries.contains_key(id), "the row is read");
    }
    t.limited(t.resume(&worker, &[]), None, Ask);
    t.limited(t.resume(&orphan, &[]), None, Ask);
}

// A stated mode in the recorded arguments.

/// The worker was recorded with Full access words, its lead is in Auto now: a restart must not repeat the words.
#[test]
fn recorded_words_above_the_lead_do_not_come_back() {
    for words in [
        &["--permission-mode", "bypassPermissions"][..],
        &["--dangerously-skip-permissions"][..],
    ] {
        let t = Tree::new();
        let lead = t.lead("bypassPermissions");
        let worker = t.child(&lead, words).unwrap().id;
        t.shows(&lead, Some("auto"));
        t.shows(&worker, Some("bypass permissions"));
        t.limited(t.restart(&worker), Some(&worker), Auto);
    }
}

/// The same for Codex, which has no footer, by a move to another account. The lead goes down while it is prepared.
#[test]
fn a_codex_worker_moves_to_another_account_below_its_lead() {
    for words in [
        &["--approve-for-me"][..],
        &["-a", "never", "-s", "danger-full-access"][..],
    ] {
        let t = Tree::on(Some(crate::accounts::Agent::Codex));
        let lead = t.lead("bypassPermissions");
        let worker = cat_as(&mut t.core(), &t.project, AgentKind::Codex);
        {
            let mut core = t.core();
            let entry = core.entries.get_mut(&worker).unwrap();
            entry.args = Some(words.iter().map(|w| w.to_string()).collect());
            entry.meta.ran_mode = Some("auto".into());
            core.set_core_parent(&worker, &lead);
        }
        let (core, id) = (t.core.clone(), lead.clone());
        IN_PREPARE.set(Some(Box::new(move || {
            let mut core = core.lock().unwrap();
            let meta = &mut core.entries.get_mut(&id).unwrap().meta;
            (meta.start_mode, meta.ran_mode) = (Some(Ask), Some("manual".into()));
        })));
        let moved = failover::serve(&t.core, None, &worker, Some("plan".into()), None);
        t.limited(session_in(moved), Some(&worker), Ask);
    }
}

// Other ways to start.

/// Lead and worker in Auto; the lead goes down; the user hands the worker to Codex.
#[test]
fn a_worker_handed_to_another_agent_is_held() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.shows(&worker, Some("auto"));
    t.shows(&lead, Some("manual"));
    let none = (None, None);
    let handed = handoff_send(
        &t.core,
        None,
        &worker,
        AgentKind::Codex,
        None,
        "go on",
        none,
    );
    t.limited(session_in(handed), Some(&worker), Ask);
}

/// The agent of a worker stopped by itself; the lead goes down; the user presses Restart on the problem card.
#[test]
fn the_restart_of_a_problem_card_is_held() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    t.end(&worker);
    t.shows(&lead, Some("manual"));
    t.core().entries.get_mut(&worker).unwrap().meta.problem = Some(crate::problems::Problem {
        case: crate::problems::Case::Unexpected,
        cause: "Agent stopped".into(),
        reset: None,
        details: String::new(),
    });
    let fix = crate::problems::Fix::Restart;
    let again = crate::sessions::problem_fix(&t.core, None, &worker, fix);
    t.limited(session_in(again), None, Ask);
}

/// A Codex worker started with the words for Auto; the lead goes down; the user picks another model.
#[test]
fn a_codex_model_switch_is_held() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let start = StartSession {
        kind: AgentKind::Codex,
        ..claude_start(&t.project, &["--approve-for-me"])
    };
    let worker = t.start(Some(&lead), start, |_| ()).unwrap().id;
    t.at_most(&worker, Auto);
    {
        let mut core = t.core();
        let entry = core.entries.get_mut(&worker).unwrap();
        entry.meta.agent_session_id = Some(format!("conv-{worker}"));
        // An empty input box: the switch waits for one.
        let idle = "› \r\n\r\n  gpt-5 medium · /tmp\r\n";
        entry.observer.screen.feed(idle.as_bytes());
        entry.observer.behind = false;
        entry.observer.unlisted = false;
        entry.observer.before_box = false;
    }
    t.shows(&lead, Some("manual"));
    let switch = SessionReq::SwitchModel {
        id: worker.clone(),
        model: Some("gpt-6-luna".into()),
        effort: None,
        fast: None,
        ultracode: None,
    };
    let switched = crate::sessions::switch_model(&t.core, Request::Session(switch));
    t.limited(session_in(switched), Some(&worker), Ask);
}

/// A lead in Auto opens a teammate and goes down; the user starts a new conversation of the teammate.
#[test]
fn a_new_conversation_of_a_teammate_stays_below_the_lead() {
    use crate::team::{Opener, Team, Teammate, open_seat};
    let t = Tree::new();
    let lead = t.lead("auto");
    let helper = Teammate {
        id: String::new(),
        name: "Helper".into(),
        job: "Checks links.".into(),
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
    let helper = Team::open(&t.home).save(None, helper).unwrap().remove(0).id;
    t.coordinates(&lead);
    let caller = t.caller(&lead);
    let first = open_seat(&t.core, &helper, None, None, Opener::Lead(&caller));
    let first = first.unwrap().session;
    assert_eq!(first.parent.as_deref(), Some(lead.as_str()));
    t.shows(&lead, Some("manual"));
    t.end(&first.id);
    let fresh = Opener::Fresh(first.parent.clone(), None);
    let fresh = open_seat(&t.core, &helper, None, None, fresh).map(|o| o.session);
    t.limited(fresh, None, Ask);
}

/// A lead in Ask starts an ACP agent whose own first mode is the highest; the user then resumes that worker.
#[test]
fn an_acp_worker_is_held_at_its_start_and_its_resume() {
    use super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
    let t = Tree::new();
    let log = t.home.join("acp.log");
    let modes = ["modes:turbo,request-review", "load"];
    approve_fake_acp(&t.home, "antigravity", &log, &modes);
    let lead = t.lead("manual");
    let start = StartSession {
        kind: AgentKind::Acp,
        ..claude_start(&t.project, &["antigravity"])
    };
    let held = |started: Result<Session, String>| {
        let id = started.ok()?.id;
        let core = t.core();
        let entry = &core.entries[&id];
        let bypass = crate::caps::names_bypass(&entry.permission);
        assert_eq!(bypass, None, "{:?}", entry.permission);
        let limit = entry.acp.as_ref().and_then(|a| a.strict_mode_ceiling());
        let limit = limit.map_or(FullAccess, crate::caps::canonical::to_choice);
        assert!(rank(limit) <= rank(Ask), "the agent may run in {limit:?}");
        Some(id)
    };
    let Some(worker) = held(t.start(Some(&lead), start, |_| ())) else {
        return;
    };
    let known = |c: &mut Sessions| c.entries[&worker].meta.agent_session_id.is_some();
    wait_step(&mut t.core(), known, "the conversation of the ACP worker");
    held(t.resume(&worker, &[]));
}

/// An ACP lead with no mode seen counts as Ask, and one in accept edits gives no Auto.
#[test]
fn an_acp_lead_holds_a_claude_worker() {
    let t = Tree::new();
    let lead = cat_as(&mut t.core(), &t.project, AgentKind::Acp);
    t.limited(t.child(&lead, &AUTO), None, Ask);
    t.shows(&lead, Some("accept-edits"));
    let cap = PermissionChoice::AcceptEdits;
    t.limited(t.child(&lead, &AUTO), None, cap);
    t.limited(t.child(&lead, &[]), None, cap);
}

/// A task whose lead is itself a worker: the run above the task's lead counts for `task hand` and for the replacement
/// of a stalled writer. When it goes down after the old writer stopped, the new writer still starts.
#[test]
fn the_run_above_a_task_lead_counts_and_never_costs_the_writer() {
    let t = Tree::new();
    let ledger = crate::ledger::Ledger::open(&t.home);
    let auto = |rule: &mut crate::ledger::Place| {
        rule.seats = "auto".into();
        Ok(())
    };
    ledger.set_rule(&t.project, auto).unwrap();
    // The leads sit outside the writer's checkout, which has one writer.
    let desk = t.home.join("desk");
    fs::create_dir_all(&desk).unwrap();
    let [top, lead] = [(); 2].map(|()| cat_as(&mut t.core(), &desk, AgentKind::Claude));
    let writer_id = cat_as(&mut t.core(), &t.project, AgentKind::Claude);
    for id in [&top, &lead, &writer_id] {
        t.shows(id, Some("auto"));
    }
    t.core().entries.get_mut(&writer_id).unwrap().observer.mode = Some(Auto);
    t.core().set_core_parent(&lead, &top);
    let (task, _) = ledger
        .make(&t.project, None, "Fix links", &[], false, 1)
        .unwrap();
    let task = ledger.attach(&task.id, &t.project, 2).unwrap();
    let (at, dead) = (Some(t.project.as_path()), |_: &str| false);
    ledger
        .seat_with_write(&task.id, &writer_id, "Builder", at, 3, &dead, true, None)
        .unwrap();
    let led = |task: &mut crate::ledger::Task| {
        task.lead = Some(lead.clone());
        Ok(true)
    };
    ledger
        .change_task_with_wakes(&task.id, |t, _| led(t))
        .unwrap();
    let task = ledger.of_seat(&writer_id).unwrap();
    let role = crate::roles::Roles::open(&t.home).get("Builder").unwrap();
    let hand = |mode: &str| {
        t.shows(&top, Some(mode));
        let start = claude_start(&t.project, &[]);
        let launch = writer::hand_launch(&t.core(), start, Some(&writer_id), Some(&lead))?;
        writer::prepare_hand_launch(launch)
    };

    // The top lead is in Ask at the choice.
    let staffed = {
        t.shows(&top, Some("manual"));
        writer::staffed_args(&t.core(), &ledger, &task, &role, Some(&lead))
    };
    assert_eq!(
        loudest(AgentKind::Claude, &staffed),
        Some(Ask),
        "{staffed:?}"
    );
    let low = hand("manual").unwrap();
    assert_eq!(loudest(AgentKind::Claude, &low.permission), Some(Ask));
    drop(low);

    // It goes down between the preparation and the last check: refused or lowered, and the old writer runs.
    let mut late = hand("auto").unwrap();
    t.shows(&top, Some("manual"));
    let check = |launch: &mut Launch, replacing| {
        writer::check_hand_launch(
            &mut t.core(),
            &task,
            Some(&writer_id),
            "auto",
            launch,
            replacing,
        )
    };
    if check(&mut late, true).is_ok() {
        assert_eq!(loudest(AgentKind::Claude, &late.permission), Some(Ask));
    }
    assert!(t.live(&writer_id));
    drop(late);

    // It goes down after the old writer stopped: the task must get its writer.
    let mut last = hand("auto").unwrap();
    check(&mut last, true).unwrap();
    writer::stop_hand_writer(&t.core, &task, &writer_id).unwrap();
    t.shows(&top, Some("manual"));
    check(&mut last, false).unwrap();
    let new = last.replace(&mut t.core(), &writer_id);
    last.committed = new.is_ok();
    assert!(t.live(&new.expect("the task has a writer").id));
}

// Work that must not get lower.

/// The user's own sessions beside a lead in Ask: a start, a resume and a restart keep Full access or Auto.
#[test]
fn a_session_of_the_user_has_no_limit() {
    let t = Tree::new();
    t.lead("manual");
    let own = t.lead("bypassPermissions");
    t.exactly(&own, FullAccess);
    let words = ["--permission-mode", "bypassPermissions"];
    let resumed = t.resume(&own, &words).unwrap().id;
    t.exactly(&resumed, FullAccess);
    let auto = t.lead("auto");
    t.shows(&auto, Some("auto"));
    let restarted = t.restart(&auto).unwrap().id;
    assert_eq!(loudest(AgentKind::Claude, &t.argv(&restarted)), Some(Auto));
}

/// A lead in Full access starts a worker in Auto, that one its own in Auto, and both keep Auto when they start again.
#[test]
fn workers_in_auto_under_full_access_stay_in_auto() {
    let t = Tree::new();
    let lead = t.lead("bypassPermissions");
    let worker = t.worker(&lead, "auto");
    let sub = t.worker(&worker, "auto");
    for id in [&worker, &sub] {
        t.exactly(id, Auto);
    }
    let sub = t.resume(&sub, &AUTO).unwrap().id;
    t.exactly(&sub, Auto);
    t.shows(&worker, Some("auto"));
    let worker = t.restart(&worker).unwrap().id;
    assert_eq!(loudest(AgentKind::Claude, &t.argv(&worker)), Some(Auto));
    // Its new id is a lead like the old one, also after the core started again.
    t.exactly(&t.worker(&worker, "auto"), Auto);
    t.reopen(|_| ());
    let sub = t.start(None, t.again(&sub, &AUTO), |_| ()).unwrap().id;
    t.exactly(&sub, Auto);
}

/// Usual starts of Claude run in the mode that they always had. A prompt that talks about a mode names none.
#[test]
fn usual_starts_keep_their_mode() {
    let t = Tree::new();
    let kind = AgentKind::Claude;
    let edits = PermissionChoice::AcceptEdits;
    let own = t.home.join("user/.claude/settings.json");
    fs::write(own, r#"{"permissions":{"defaultMode":"acceptEdits"}}"#).unwrap();
    let stores = |mode| t.core().set_agent_permission(kind, mode, None).unwrap();
    let first = |args: &[&str]| t.start(None, claude_start(&t.project, args), |_| ());
    let prompts = [
        &["What does --permission-mode manual do?"][..],
        &["fix it", "--", "--permission-mode", "manual"],
    ];
    // A first start: the setting, or the named mode.
    for mode in [Ask, edits, Auto, FullAccess] {
        stores(mode);
        t.exactly(&first(&[]).unwrap().id, mode);
        t.exactly(&first(prompts[0]).unwrap().id, mode);
        t.exactly(&first(&AUTO).unwrap().id, Auto);
        for prompt in prompts {
            let args = [&AUTO[..], prompt].concat();
            t.exactly(&first(&args).unwrap().id, Auto);
        }
    }
    // Below a lead in Auto: the named mode, or the agent's own one.
    let lead = t.lead("auto");
    for (word, mode) in [("manual", Ask), ("acceptEdits", edits), ("auto", Auto)] {
        t.exactly(&t.worker(&lead, word), mode);
    }
    t.exactly(&t.child(&lead, &[]).unwrap().id, edits);
    for prompt in prompts {
        t.exactly(&t.child(&lead, prompt).unwrap().id, edits);
        let args = [&AUTO[..], prompt].concat();
        t.exactly(&t.child(&lead, &args).unwrap().id, Auto);
    }
    // A restart: the mode that the session shows, not the one in its recorded words.
    let manual = ["--permission-mode", "manual"];
    for id in [first(&manual).unwrap().id, t.worker(&lead, "manual")] {
        t.shows(&id, Some("auto"));
        let next = t.restart(&id).unwrap().id;
        assert_eq!(loudest(kind, &t.argv(&next)), Some(Auto));
    }
}

/// A hand-off from a session in Auto to a new Claude session: Auto, or the setting when that is lower.
#[test]
fn a_hand_off_to_a_new_session_keeps_its_mode() {
    let kind = AgentKind::Claude;
    let edits = PermissionChoice::AcceptEdits;
    for (setting, mode) in [(FullAccess, Auto), (Auto, Auto), (edits, edits), (Ask, Ask)] {
        let t = Tree::new();
        t.core().set_agent_permission(kind, setting, None).unwrap();
        let from = cat_as(&mut t.core(), &t.project, AgentKind::Codex);
        t.shows(&from, Some("auto"));
        let target = t.core().handoff_target(&from, kind, None, (None, None));
        let (_, Err(launch)) = target.unwrap() else {
            panic!("no Claude session is there to go on with");
        };
        let launch = crate::sessions::handoff::prepare_hand_launch(*launch).unwrap();
        let words = launch.settled(&t.core(), &launch.start.args).0;
        let all = [words.permission, words.approved_args, words.args].concat();
        assert_eq!(loudest(kind, &all), Some(mode), "{setting:?}");
    }
}

/// The user's own Shell tab, a token and a lead on another Mac have no mode here.
#[test]
fn a_shell_tab_a_token_and_another_mac_start_as_before() {
    let t = Tree::new();
    let shell = cat_as(&mut t.core(), &t.project, AgentKind::Shell);
    t.exactly(&t.worker(&shell, "auto"), Auto);
    for (id, remote) in [("no-row-here", false), ("on-another-mac", true)] {
        let start = claude_start(&t.project, &AUTO);
        let launch = t.core().launch_as(Some(&t.caller(id)), start, remote);
        let launch = launch.unwrap().prepare().unwrap();
        let words = [&launch.permission[..], &launch.start.args[..]].concat();
        assert_eq!(loudest(AgentKind::Claude, &words), Some(Auto), "{id}");
    }
}

/// The user resumes the lead: it may still close its old worker. An agent that resumes the lead's conversation may not.
#[test]
fn close_rights_follow_the_user_and_not_an_agent() {
    let t = Tree::new();
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let closes = |by: &str| {
        let core = t.core();
        core.started_by(&core.entries[&worker].meta, by)
    };
    let next = t.resume(&lead, &AUTO).unwrap().id;
    assert!(closes(&next));
    t.end(&next);
    let stranger = t.lead("auto");
    let taken = t.start(Some(&stranger), t.again(&next, &AUTO), |_| ());
    if let Ok(taken) = taken {
        assert!(!closes(&taken.id));
    }
    assert!(!closes(&stranger));
}

// More orders of steps.

/// The user hands a lead to Codex in a plain hand-off: both run on. The new session goes down to Ask. The old lead still
/// runs in Auto and is the only lead of its worker.
#[test]
fn a_plain_hand_off_leaves_the_workers_of_the_running_lead_alone() {
    let t = Tree::on(Some(crate::accounts::Agent::Codex));
    let lead = t.lead("auto");
    let worker = t.worker(&lead, "auto");
    let none = (None, None);
    let handed = handoff_send(&t.core, None, &lead, AgentKind::Codex, None, "go on", none);
    let other = session_in(handed).unwrap().id;
    assert!(t.live(&lead) && t.live(&other));
    let first = t.child(&worker, &AUTO).map(|s| s.id);
    assert!(first.is_ok(), "other in {:?}: {first:?}", t.stored(&other));
    t.shows(&other, Some("ask"));
    t.exactly(&t.child(&worker, &AUTO).unwrap().id, Auto);
}

/// New conversation of a teammate: the old seat ends first. Its lead goes down while the new one is prepared.
#[test]
fn a_teammate_keeps_a_seat_when_its_lead_goes_down() {
    use crate::team::{Fresh, Opener, Team, fresh_lead, open_seat};
    for lowered in [false, true] {
        let t = Tree::new();
        t.core()
            .set_agent_permission(AgentKind::Claude, Auto, None)
            .unwrap();
        let lead = t.lead("auto");
        let mate = serde_json::json!({
            "id": "", "name": "Helper", "job": "Helps.", "kind": "claude", "project": t.project,
        });
        let mates = Team::open(&t.home).save(None, serde_json::from_value(mate).unwrap());
        let mate = mates.unwrap()[0].id.clone();
        t.coordinates(&lead);
        let caller = t.caller(&lead);
        let first = open_seat(&t.core, &mate, None, None, Opener::Lead(&caller)).unwrap();
        if lowered {
            crate::sessions::launch_plan::tests::lower_in_prepare(&t.core, &lead);
        }
        let wait = std::time::Duration::from_secs(5);
        let fresh = fresh_lead(&t.core, &mate, Fresh::Now, wait).map(|o| o.session.id);
        assert!(!t.live(&first.session.id));
        assert!(t.core().seat_of(&mate).is_some(), "no seat left: {fresh:?}");
        t.at_most(&fresh.unwrap(), if lowered { Ask } else { Auto });
    }
}

/// A worker that coordinates its project gives its seat to a new session; its lead went down before.
#[test]
fn a_new_session_of_a_coordinator_stays_below_its_lead() {
    use crate::team::turnover::{How, run};
    let t = Tree::new();
    let lead = t.lead("auto");
    let old = t.worker(&lead, "auto");
    t.shows(&old, Some("auto"));
    t.shows(&lead, Some("manual"));
    t.coordinates(&old);
    // No note is written, so the check fails; the user starts the new session anyway.
    let now = std::time::Duration::ZERO;
    assert!(run(&t.core, &t.project, How::Now, now).unwrap().is_none());
    let fresh = run(&t.core, &t.project, How::Anyway, now).unwrap();
    t.at_most(&fresh.expect("a new session").session.id, Ask);
}

/// An ACP agent with names of its own for its modes works under a lead in Auto, as it does under one in Full access.
#[test]
fn an_acp_worker_with_other_mode_names_gets_its_prompt() {
    use super::acp_perm_mode_tests::approve_fake_acp;
    for (lead, modes) in [
        ("bypassPermissions", "modes:build,plan"),
        ("auto", "load"),
        ("auto", "modes:default,yolo"),
        ("auto", "modes:build,plan"),
    ] {
        let t = Tree::new();
        let log = t.home.join("acp.log");
        approve_fake_acp(&t.home, "opencode", &log, &[modes]);
        let lead_id = t.lead(lead);
        let start = StartSession {
            kind: AgentKind::Acp,
            ..claude_start(&t.project, &["opencode"])
        };
        let id = t.start(Some(&lead_id), start, |_| ()).unwrap().id;
        t.core()
            .prompt_as_user(&id, "fix the links".into())
            .unwrap();
        for _ in 0..250 {
            t.core().tick().unwrap();
            if fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("fix the links")
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let got = fs::read_to_string(&log).unwrap_or_default();
        assert!(
            got.contains("fix the links"),
            "{lead} {modes}: no prompt went in"
        );
    }
}

#[test]
fn an_acp_worker_under_an_auto_lead_uses_its_asking_mode_and_three_acts_rule() {
    use super::acp_perm_mode_tests::{approve_fake_acp, logged_methods, wait_step};
    for (modes, want_switches, answers_edit, want_ran) in [
        (
            "modes:turbo,auto,request-review",
            vec!["request-review"],
            true,
            Some("auto"),
        ),
        (
            "modes:auto,request-review",
            vec!["request-review"],
            true,
            Some("auto"),
        ),
        ("modes:request-review,auto", vec![], false, None),
        (
            "modes:build,request-review",
            vec!["request-review"],
            false,
            Some("manual"),
        ),
    ] {
        let t = Tree::new();
        let log = t.home.join("acp.log");
        approve_fake_acp(&t.home, "fake", &log, &[modes]);
        let lead = t.lead("auto");
        t.shows(&lead, Some("auto"));
        let start = StartSession {
            kind: AgentKind::Acp,
            ..claude_start(&t.project, &["fake"])
        };
        let id = t.start(Some(&lead), start, |_| ()).unwrap().id;
        wait_step(
            &mut t.core(),
            |c| c.entries[&id].acp.as_ref().is_some_and(|a| a.ready()),
            "worker confirmed asking mode",
        );
        let switches: Vec<_> = logged_methods(&log, "session/set_mode")
            .into_iter()
            .filter_map(|v| v["params"]["modeId"].as_str().map(String::from))
            .collect();
        assert_eq!(switches, want_switches, "{modes}");
        {
            let core = t.core();
            let entry = &core.entries[&id];
            let acp = entry.acp.as_ref().unwrap();
            assert_eq!(acp.reported_mode(), Some("request-review"), "{modes}");
            assert_eq!(entry.meta.ran_mode.as_deref(), want_ran, "{modes}");
            assert_eq!(
                entry.meta.next_mode,
                Some(if answers_edit { Auto } else { Ask }),
                "{modes}"
            );
            assert_eq!(
                crate::sessions::refresh::acp_answers_permissions(
                    &core.settings,
                    &t.home,
                    &entry.meta,
                    None,
                ),
                answers_edit,
                "{modes}"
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
            assert!(t.core().queue.items_of(&id).is_empty(), "{modes}");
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
            assert!(text.contains("git push"), "{modes}: {text}");
        } else {
            wait_step(
                &mut t.core(),
                |c| {
                    c.tick().unwrap();
                    !c.queue.items_of(&id).is_empty()
                },
                "edit card when not lowered from Auto",
            );
            let text = t.core().queue.items_of(&id)[0].text.clone();
            assert!(text.contains("Edit a.txt"), "{modes}: {text}");
            assert!(
                !fs::read_to_string(&log)
                    .unwrap_or_default()
                    .contains(r#""optionId""#),
                "{modes}"
            );
        }
    }
}

#[test]
fn lowering_an_idle_gemini_lead_to_manual_stops_its_acp_workers_automatic_answers_at_once() {
    use super::acp_perm_mode_tests::{approve_fake_acp, logged_methods, wait_step};
    let t = Tree::new();
    let (lead_log, worker_log) = (t.home.join("lead.log"), t.home.join("worker.log"));
    approve_fake_acp(
        &t.home,
        "antigravity",
        &lead_log,
        &["modes:request-review,auto"],
    );
    let lead = t
        .start(
            None,
            StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["antigravity"])
            },
            |_| (),
        )
        .unwrap()
        .id;
    wait_step(
        &mut t.core(),
        |c| c.entries[&lead].acp.as_ref().is_some_and(|a| a.ready()),
        "gemini lead ready",
    );
    approve_fake_acp(&t.home, "fake", &worker_log, &["modes:auto,request-review"]);
    let worker = t
        .start(
            Some(&lead),
            StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["fake"])
            },
            |_| (),
        )
        .unwrap()
        .id;
    wait_step(
        &mut t.core(),
        |c| c.entries[&worker].acp.as_ref().is_some_and(|a| a.ready()),
        "worker ready in Auto",
    );
    {
        let mut core = t.core();
        assert_eq!(core.entries[&worker].meta.ran_mode.as_deref(), Some("auto"));
        assert_eq!(core.entries[&worker].meta.next_mode, Some(Auto));
        core.set_mode("user", &lead, "manual").unwrap();
        // Before the next pass refreshes `start_mode`, `ran_mode` already lowered the Lead.
        assert_eq!(core.entries[&lead].meta.ran_mode.as_deref(), Some("manual"));
        assert_eq!(core.entries[&lead].meta.start_mode, Some(Auto));
        let worker_meta = core.entries[&worker].meta.clone();
        assert_eq!(
            core.snapshot_session(&worker_meta).canonical_mode,
            Some(crate::api::CanonicalMode::Manual)
        );
        let sessions = &mut *core;
        sessions
            .entries
            .get_mut(&worker)
            .unwrap()
            .acp
            .as_mut()
            .unwrap()
            .prompt(&worker_meta, &mut sessions.queue, "later")
            .unwrap();
    }
    for _ in 0..250 {
        if !logged_methods(&worker_log, "session/prompt").is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    wait_step(
        &mut t.core(),
        |c| {
            !c.queue.items_of(&worker).is_empty()
                || fs::read_to_string(&worker_log)
                    .unwrap_or_default()
                    .contains(r#""optionId""#)
        },
        "worker edit card after lowering lead",
    );
    assert!(
        !fs::read_to_string(&worker_log)
            .unwrap_or_default()
            .contains(r#""optionId""#)
    );
    let items = t.core().queue.items_of(&worker);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].text.contains("Edit a.txt"), "{}", items[0].text);
}

#[test]
fn claude_lead_dont_ask_or_unreadable_footer_stops_its_acp_workers_automatic_answers() {
    use super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
    use crate::sessions::screen::{FooterMode, footer_mode};
    for (dont_ask, footer_line) in [(true, "don't ask"), (false, "something new")] {
        let t = Tree::new();
        let log = t.home.join("worker.log");
        approve_fake_acp(&t.home, "fake", &log, &["modes:auto,request-review"]);
        let lead = t.lead("auto");
        t.shows(&lead, Some("auto"));
        let worker = t
            .start(
                Some(&lead),
                StartSession {
                    kind: AgentKind::Acp,
                    ..claude_start(&t.project, &["fake"])
                },
                |_| (),
            )
            .unwrap()
            .id;
        wait_step(
            &mut t.core(),
            |c| c.entries[&worker].acp.as_ref().is_some_and(|a| a.ready()),
            "worker ready in Auto",
        );
        let screen = format!("────────\n❯ \n────────\n⏵⏵ {footer_line} on (shift+tab to cycle)");
        let want = if dont_ask {
            FooterMode::DontAsk
        } else {
            FooterMode::Unknown
        };
        assert_eq!(footer_mode(&screen, AgentKind::Claude), want);
        {
            let mut core = t.core();
            assert_eq!(core.entries[&worker].meta.ran_mode.as_deref(), Some("auto"));
            let entry = core.entries.get_mut(&lead).unwrap();
            // Same state `observe::footer_read` writes on DontAsk / Unknown: `start_mode = Ask`, `ran_mode` stays `"auto"`.
            entry.observer.dont_ask = dont_ask;
            entry.observer.mode = None;
            entry.meta.start_mode = Some(Ask);
            assert_eq!(entry.meta.ran_mode.as_deref(), Some("auto"));
        }
        t.core().prompt_as_user(&worker, "later".into()).unwrap();
        wait_step(
            &mut t.core(),
            |c| {
                c.tick().unwrap();
                !c.queue.items_of(&worker).is_empty()
                    || fs::read_to_string(&log)
                        .unwrap_or_default()
                        .contains(r#""optionId""#)
            },
            "worker edit card after lead footer changed",
        );
        assert!(
            !fs::read_to_string(&log)
                .unwrap_or_default()
                .contains(r#""optionId""#),
            "{footer_line}"
        );
        let items = t.core().queue.items_of(&worker);
        assert_eq!(items.len(), 1, "{footer_line}: {items:?}");
        assert!(
            items[0].text.contains("Edit a.txt"),
            "{footer_line}: {}",
            items[0].text
        );
    }
}

#[test]
fn acp_lead_reporting_unknown_mode_stops_its_acp_workers_automatic_answers() {
    use super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
    let t = Tree::new();
    let (lead_log, worker_log) = (t.home.join("lead.log"), t.home.join("worker.log"));
    approve_fake_acp(
        &t.home,
        "antigravity",
        &lead_log,
        &["modes:request-review,auto", "mode-set-hang"],
    );
    let lead = t
        .start(
            None,
            StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["antigravity"])
            },
            |_| (),
        )
        .unwrap()
        .id;
    wait_step(
        &mut t.core(),
        |c| c.entries[&lead].acp.as_ref().is_some_and(|a| a.ready()),
        "acp lead ready",
    );
    approve_fake_acp(&t.home, "fake", &worker_log, &["modes:auto,request-review"]);
    let worker = t
        .start(
            Some(&lead),
            StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["fake"])
            },
            |_| (),
        )
        .unwrap()
        .id;
    wait_step(
        &mut t.core(),
        |c| c.entries[&worker].acp.as_ref().is_some_and(|a| a.ready()),
        "worker ready in Auto",
    );
    t.core()
        .prompt_as_user(&lead, "spoof-mode:build".into())
        .unwrap();
    wait_step(
        &mut t.core(),
        |c| {
            c.tick().unwrap();
            c.entries[&lead]
                .acp
                .as_ref()
                .is_some_and(|a| a.reported_mode() == Some("build") && a.mode_in_flight())
        },
        "lead pending corrective switch after unknown mode",
    );
    {
        let core = t.core();
        assert_eq!(core.entries[&lead].meta.start_mode, Some(Ask));
        assert_eq!(core.entries[&lead].meta.ran_mode.as_deref(), Some("auto"));
    }
    t.core().prompt_as_user(&worker, "later".into()).unwrap();
    wait_step(
        &mut t.core(),
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(&worker).is_empty()
                || fs::read_to_string(&worker_log)
                    .unwrap_or_default()
                    .contains(r#""optionId""#)
        },
        "worker edit card while lead reports unknown mode",
    );
    assert!(
        !fs::read_to_string(&worker_log)
            .unwrap_or_default()
            .contains(r#""optionId""#)
    );
    let items = t.core().queue.items_of(&worker);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].text.contains("Edit a.txt"), "{}", items[0].text);
}

#[test]
fn worker_confirming_manual_while_lead_is_unknown_cards_then_resumes_auto_after_lead_recovers() {
    use super::acp_perm_mode_tests::{approve_fake_acp, wait_step};
    let t = Tree::new();
    let (lead_log, worker_log) = (t.home.join("lead.log"), t.home.join("worker.log"));
    approve_fake_acp(
        &t.home,
        "antigravity",
        &lead_log,
        &["modes:request-review,auto", "mode-set-late-reply"],
    );
    let lead = t
        .start(
            None,
            StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["antigravity"])
            },
            |_| (),
        )
        .unwrap()
        .id;
    wait_step(
        &mut t.core(),
        |c| c.entries[&lead].acp.as_ref().is_some_and(|a| a.ready()),
        "acp lead ready",
    );
    approve_fake_acp(
        &t.home,
        "fake",
        &worker_log,
        &["modes:auto,request-review", "mode-set-late-reply"],
    );
    let worker = t
        .start(
            Some(&lead),
            StartSession {
                kind: AgentKind::Acp,
                ..claude_start(&t.project, &["fake"])
            },
            |_| (),
        )
        .unwrap()
        .id;
    wait_step(
        &mut t.core(),
        |c| {
            c.entries[&worker]
                .acp
                .as_ref()
                .is_some_and(|a| a.mode_in_flight())
                && worker_log.with_extension("log.mode-sent").exists()
        },
        "worker startup switch in flight",
    );
    t.core()
        .prompt_as_user(&lead, "spoof-mode:build".into())
        .unwrap();
    wait_step(
        &mut t.core(),
        |c| {
            c.tick().unwrap();
            c.entries[&lead]
                .acp
                .as_ref()
                .is_some_and(|a| a.reported_mode() == Some("build") && a.mode_in_flight())
        },
        "lead pending corrective switch",
    );
    // Worker confirms Manual while the Lead's ceiling is temporarily Ask.
    fs::write(worker_log.with_extension("log.answer"), "").unwrap();
    wait_step(
        &mut t.core(),
        |c| c.entries[&worker].acp.as_ref().is_some_and(|a| a.ready()),
        "worker confirmed manual while lead unknown",
    );
    {
        let core = t.core();
        assert_eq!(core.entries[&worker].meta.ran_mode.as_deref(), Some("auto"));
        assert_eq!(core.entries[&worker].meta.next_mode, Some(Ask));
    }
    t.core().prompt_as_user(&worker, "later".into()).unwrap();
    wait_step(
        &mut t.core(),
        |c| {
            c.tick().unwrap();
            !c.queue.items_of(&worker).is_empty()
                || fs::read_to_string(&worker_log)
                    .unwrap_or_default()
                    .contains(r#""optionId""#)
        },
        "worker edit card while lead unknown",
    );
    assert!(
        !fs::read_to_string(&worker_log)
            .unwrap_or_default()
            .contains(r#""optionId""#)
    );
    let item = t.core().queue.items_of(&worker)[0].id.clone();
    t.core().answer(&item, queue::Answer::Deny, true).unwrap();

    // Lead recovers to Manual/Auto: worker keeps its Auto choice and auto-answers ordinary edits again.
    fs::write(lead_log.with_extension("log.answer"), "").unwrap();
    wait_step(
        &mut t.core(),
        |c| {
            c.tick().unwrap();
            c.entries[&lead].meta.start_mode == Some(Auto)
                && c.entries[&worker].meta.next_mode == Some(Auto)
        },
        "lead recovered to Auto",
    );
    t.core().prompt_as_user(&worker, "later".into()).unwrap();
    wait_step(
        &mut t.core(),
        |c| {
            c.tick().unwrap();
            fs::read_to_string(&worker_log)
                .unwrap_or_default()
                .contains(r#""optionId":"once""#)
                || !c.queue.items_of(&worker).is_empty()
        },
        "worker edit auto-answered after lead recovered",
    );
    assert!(t.core().queue.items_of(&worker).is_empty());
    assert!(
        fs::read_to_string(&worker_log)
            .unwrap_or_default()
            .contains(r#""optionId":"once""#)
    );
}

/// Two leads that stand under each other: the walk ends and the lowest mode counts. A line without a run counts as Ask.
#[test]
fn circular_and_unknown_lines_raise_nothing() {
    let t = Tree::new();
    let top = t.lead("manual");
    let [a, b, w] = [(); 3].map(|()| t.lead("auto"));
    let set = |id: &str, under: &str| {
        let mut core = t.core();
        let lineage = &mut core.entries.get_mut(id).unwrap().meta.lineage;
        lineage.under = Some(under.into());
    };
    set(&a, &b);
    set(&b, &a);
    set(&w, &a);
    let limit = |t: &Tree| crate::sessions::start::limit::limit_of(&t.core(), &w);
    assert_eq!(limit(&t), Auto);
    for lead in [&top, "unknown"] {
        set(&b, lead);
        assert_eq!(limit(&t), Ask, "{lead}");
    }
}
