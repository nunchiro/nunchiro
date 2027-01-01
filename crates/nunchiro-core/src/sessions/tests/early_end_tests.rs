//! A scheduled run whose agent has ended before the core first looks at its session.
use super::*;
use crate::schedule::{Last, Outcome, Run, fire, retry_key};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Mutex, atomic::AtomicBool};

const ENDED: &str = "the session ended before the task was done";
const APP_CLOSED: &str = "interrupted when the app closed";

/// A core with one daily schedule, whose Claude ends as soon as it starts. No tick runs by itself here, so a test
/// decides when the core looks.
struct Fixture {
    home: PathBuf,
    core: Mutex<Sessions>,
    schedule: String,
    due: u64,
}
impl Fixture {
    fn new(name: &str) -> Self {
        // The system temp dir keeps the holder's socket path short enough (as `dead_card_tests`).
        let home = std::env::temp_dir().join(format!("ns-ee-{name}-{}-0", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("bin")).unwrap();
        let home = fs::canonicalize(home).unwrap();
        let bin = home.join("bin/claude");
        let script = "#!/bin/sh\n[ \"$1\" != --version ] || echo '2.1.326 (Claude Code)'\nexit 0\n";
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
        let (kind, path) = (AgentKind::Claude, bin.to_str().unwrap().to_string());
        let check = crate::approval::command_check(&home, kind, path, vec![], vec![]).unwrap();
        crate::approval::command_grant(&home, kind, check.hash.as_deref().unwrap()).unwrap();
        let mut core = Sessions::open(&home).unwrap();
        let run = Run {
            kind,
            project: home.clone(),
            label: "nightly".into(),
            model: None,
            effort: None,
            task: None,
            teammate: None,
            level: None,
        };
        // The session of a shell makes the folder a known project for the start.
        cat_as(&mut core, &home, AgentKind::Shell);
        let known = std::collections::BTreeSet::from([home.to_string_lossy().into_owned()]);
        let entry = core
            .schedules
            .add(run, "21:00".into(), true, None, &known, 0, &|_| 0)
            .unwrap();
        Self {
            home,
            core: Mutex::new(core),
            schedule: entry.id,
            due: entry.next_ms,
        }
    }
    fn fire(&self) {
        fire(&self.core, &AtomicBool::new(false), self.due, &|_| 0);
    }
    fn last(&self) -> Last {
        let all = self.core.lock().unwrap().schedules.list().unwrap();
        all[0].last.clone().expect("a run")
    }
    fn runs(&self) -> usize {
        self.core.lock().unwrap().schedules.list().unwrap()[0]
            .earlier
            .len()
            + 1
    }
    /// Waits for the end of the agent without a look of the core.
    fn agent_ended(&self, session: &str) {
        let marker = self.home.join(format!("agent-ended-{session}"));
        wait_for("the agent ends", &mut || marker.exists());
    }
    fn look(&self) {
        self.core.lock().unwrap().tick().unwrap();
    }
    fn reruns(&self) -> Vec<String> {
        self.core.lock().unwrap().schedule_reruns.clone()
    }
    fn result(&self) -> (Option<Outcome>, Option<String>) {
        let last = self.last();
        (last.result, last.reason)
    }
    /// One run whose agent has ended, not looked at yet. Its session.
    fn ended_run(&self) -> String {
        self.fire();
        let id = self.last().session.expect("the run started");
        self.agent_ended(&id);
        id
    }
    fn restart(self, stop: bool) -> Self {
        let Self {
            home,
            core,
            schedule,
            due,
        } = self;
        if stop {
            core.lock().unwrap().handle(Request::Stop).unwrap();
        }
        drop(core);
        let core = Mutex::new(Sessions::open(&home).unwrap());
        Self {
            home,
            core,
            schedule,
            due,
        }
    }
    fn done(self) {
        self.core.lock().unwrap().handle(Request::Stop).unwrap();
        drop(self.core);
        let _ = fs::remove_dir_all(self.home);
    }
}
fn failed(reason: &str) -> (Option<Outcome>, Option<String>) {
    (Some(Outcome::Failed), Some(reason.into()))
}

#[test]
fn a_run_that_ended_before_the_first_look_is_run_again_once() {
    let f = Fixture::new("first");
    let first = f.ended_run();
    f.look();
    assert_eq!(f.result(), failed(ENDED));
    assert_eq!(f.reruns(), [retry_key(&f.schedule)]);
    let second = f.ended_run();
    assert_ne!(first, second);
    f.look();
    assert_eq!(f.result(), failed(ENDED));
    assert!(f.reruns().is_empty(), "the second failure is the user's");
    f.fire();
    assert_eq!(f.runs(), 2);
    f.done();
}

/// The start gives the lock back before the run is recorded: a tick in between sees the end of a session that no
/// schedule names yet.
#[test]
fn a_run_that_was_seen_ended_before_it_was_recorded_is_run_again() {
    let f = Fixture::new("record");
    let entry = f.core.lock().unwrap().schedules.list().unwrap().remove(0);
    let (id, _) = crate::schedule::start(
        &f.core,
        &AtomicBool::new(false),
        &entry,
        crate::pressure::Who::Session,
        crate::plugins::Asker::Schedule,
    )
    .unwrap();
    f.agent_ended(&id);
    f.look();
    {
        let mut core = f.core.lock().unwrap();
        core.scheduled_run(&id, &entry.id, f.due);
        let last = Last {
            session: Some(id),
            at: f.due,
            result: None,
            reason: None,
        };
        core.schedules.record(&entry, last);
    }
    f.look();
    assert_eq!(f.result(), failed(ENDED));
    assert_eq!(f.reruns(), [retry_key(&f.schedule)]);
    f.done();
}

/// The list of schedules says why a run did not start, so no session stays for it.
#[test]
fn a_run_that_finds_no_agent_leaves_no_session() {
    let f = Fixture::new("missing");
    let entry = f.core.lock().unwrap().schedules.list().unwrap().remove(0);
    let sessions = || -> Vec<String> { f.core.lock().unwrap().entries.keys().cloned().collect() };
    let before = sessions();
    NO_AGENT.set(true);
    let why = crate::schedule::start(
        &f.core,
        &AtomicBool::new(false),
        &entry,
        crate::pressure::Who::Session,
        crate::plugins::Asker::Schedule,
    )
    .unwrap_err();
    assert!(why.contains("No such file"), "{why}");
    assert_eq!(sessions(), before);
    f.done();
}

#[test]
fn a_run_first_seen_ended_by_the_next_core_is_not_run_again() {
    for stop in [true, false] {
        let f = Fixture::new(&format!("closed-{stop}"));
        f.ended_run();
        let f = f.restart(stop);
        f.look();
        assert_eq!(f.result(), failed(APP_CLOSED), "stop: {stop}");
        assert!(f.reruns().is_empty(), "stop: {stop}");
        f.fire();
        assert_eq!(f.runs(), 1, "stop: {stop}");
        f.done();
    }
}

#[test]
fn a_restart_between_the_end_and_the_second_run_adds_no_run() {
    let f = Fixture::new("between");
    f.ended_run();
    f.look();
    let f = f.restart(false);
    f.look();
    f.fire();
    assert_eq!(f.runs(), 1);
    f.done();
}

#[test]
fn a_second_run_that_ended_while_the_app_was_closed_is_the_last() {
    let f = Fixture::new("second");
    f.ended_run();
    f.core.lock().unwrap().schedule_reruns = vec![retry_key(&f.schedule)];
    f.ended_run();
    let f = f.restart(true);
    f.look();
    assert_eq!(f.result(), failed(APP_CLOSED));
    f.fire();
    assert_eq!(f.runs(), 2);
    f.done();
}

#[test]
fn a_run_the_user_ended_before_the_first_look_is_not_run_again() {
    let f = Fixture::new("user");
    let id = f.ended_run();
    let now = Some(std::time::Instant::now());
    f.core
        .lock()
        .unwrap()
        .entry(&id)
        .unwrap()
        .observer
        .user_input = now;
    f.look();
    assert_eq!(f.result().0, Some(Outcome::Failed));
    assert!(f.reruns().is_empty());
    f.done();
}
