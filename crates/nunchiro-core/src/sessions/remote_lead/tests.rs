//! The Lead's side without a second core: what is saved, and which answers give a right.
use super::*;
use crate::{
    api::Session,
    machines::compatibility_tests::AFTER_REQUEST,
    sessions::reattach_tests::{Fake, recorded, wait},
};
use std::{fs, path::PathBuf};

const TOKEN: &str = "agent-token";
const OUTSIDE: &str = "outside remote session grants";

/// A core that restarted under a running Lead, which had sent a request to `other` before.
struct Restarted {
    s: Sessions,
    lead: Caller,
    home: PathBuf,
    agent: std::process::Child,
    _holder: Fake,
}
impl Drop for Restarted {
    fn drop(&mut self) {
        let _ = self.agent.kill();
        let _ = self.agent.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}
fn restarted(tag: &str) -> Restarted {
    let (home, agent, holder, id) = recorded(tag, 1);
    let machine =
        serde_json::json!({"host":"one","projects":{home.to_str().unwrap():"/remote/project"}});
    fs::write(
        home.join("settings.json"),
        serde_json::json!({"machines":{"other":machine}}).to_string(),
    )
    .unwrap();
    let mut s = Sessions::open(&home).unwrap();
    let lead = s.agent_caller(TOKEN).unwrap();
    assert_eq!(lead.id, id);
    let list = Request::Session(SessionReq::List);
    s.remote_authorize(Some(&lead), "other", None, &list)
        .unwrap();
    drop(s);
    Restarted {
        s: Sessions::open(&home).unwrap(),
        lead,
        home,
        agent,
        _holder: holder,
    }
}
impl Restarted {
    fn name(&self) -> String {
        let name = self.s.entries[&self.lead.id].remote.name.as_ref().unwrap();
        machines::forwarded_caller_id(&name.id, &self.lead.id)
    }
    fn question(&mut self) -> &mut Question {
        newest(&mut self.s, &self.lead.id, "other").unwrap()
    }
    /// What `begin` sends, without the ssh.
    fn ask(&mut self) -> Ask {
        let ask = next(&mut self.s, &self.lead, "other").unwrap();
        let q = self.question();
        (q.number, q.running, q.end) = (ask.number, true, ask.end.clone());
        ask
    }
    fn worker(&self) -> Session {
        row(&self.name())
    }
    fn owns(&self, worker: &Session) -> bool {
        self.s.remote_owned(&self.lead, "other", &worker.id)
    }
    /// The core as its threads see it; `s` is an empty one from here on.
    fn shared(&mut self) -> Registry {
        let empty = Sessions::open(&self.home.join("none")).unwrap();
        Arc::new(Mutex::new(std::mem::replace(&mut self.s, empty)))
    }
}
/// An ssh that notes that it ran (`sent`), waits while `hold` is there and gives `reply`. Each test has its own process
/// under nextest, so the variable is this test's alone.
fn ssh(home: &Path, reply: &Response) {
    use std::os::unix::fs::PermissionsExt;
    let (file, home) = (home.join("ssh"), home.display());
    let reply = serde_json::to_string(reply).unwrap();
    let text = format!(
        "#!/bin/sh\ncat > '{home}/sent'\nwhile [ -e '{home}/hold' ]; do sleep 0.02; done\ncat <<'END'\n{reply}\nEND\n"
    );
    fs::write(&file, text).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    unsafe { std::env::set_var("NUNCHIRO_SSH", &file) };
}
fn start(receipt: Option<&str>) -> Request {
    let session = serde_json::json!({"kind":"shell","project":"/remote/project","label":"w","args":["/bin/cat"]});
    let start = serde_json::json!({"op":"start","receipt":receipt,"session":session});
    serde_json::from_value(start).unwrap()
}
fn dispatch(registry: &Registry, home: &Path, request: Request) -> Response {
    let stopping = std::sync::atomic::AtomicBool::new(false);
    machines::dispatch(
        registry,
        home,
        false,
        TOKEN,
        "other".into(),
        request,
        &stopping,
    )
}
fn host(registry: &Registry, host: &str) {
    let mut s = registry.lock().unwrap();
    s.add_machine("other".into(), host.into(), None, None, true)
        .unwrap();
}
fn row(parent: &str) -> Session {
    serde_json::from_value(serde_json::json!({
        "id": store::new_id().unwrap(), "kind": "shell", "project": "/remote/project", "cwd": "/remote/project",
        "label": "w", "state": "running", "agent_session_id": null, "agent_version": null, "untested": false,
        "pid": 7, "parent": parent,
    }))
    .unwrap()
}
fn answer(rows: &[&Session]) -> Response {
    Ok(serde_json::from_value(serde_json::json!({"type":"snapshot","sessions":rows})).unwrap())
}
fn stored_name(home: &std::path::Path, lead: &str) -> Option<String> {
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("sessions.json")).unwrap()).unwrap();
    let id = &stored["live"][lead]["remote_name"]["id"];
    id.as_str().map(str::to_string)
}

// `remote_authorize` returns what is sent afterwards: by then the name is on disk. A failed save sends nothing.
#[test]
fn the_name_is_saved_before_the_request_leaves_and_outlives_the_core() {
    let mut core = restarted("name");
    let list = Request::Session(SessionReq::List);
    let name = core.name();
    let id = stored_name(&core.home, &core.lead.id).unwrap();
    assert_eq!(name, machines::forwarded_caller_id(&id, &core.lead.id));
    let sent = core
        .s
        .remote_authorize(Some(&core.lead), "other", None, &list);
    assert!(
        serde_json::to_string(&sent.unwrap())
            .unwrap()
            .contains(&name)
    );

    core.s.entries.get_mut(&core.lead.id).unwrap().remote = Lead::default();
    let file = core.home.join("sessions.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir_all(file.join("in-the-way")).unwrap();
    let refused = core
        .s
        .remote_authorize(Some(&core.lead), "other", None, &list);
    let error = refused.unwrap_err();
    assert!(error.starts_with("nothing was sent to other: "), "{error}");
    assert!(core.s.entries[&core.lead.id].remote.name.is_none());
}

// Addition 1: only the answer to the newest question ends "not asked"; it wakes who reads the list.
#[test]
fn an_older_answer_changes_nothing() {
    let mut core = restarted("older");
    let worker = core.worker();
    let older = core.ask();
    let newest = core.ask();
    assert!(!settle(&mut core.s, &older, answer(&[&worker])));
    assert!(!settle(&mut core.s, &older, Err("late".into())));
    assert!(!core.owns(&worker));
    let q = core.question();
    assert!(q.open && q.running && q.tries == 0);
    let revision = core.s.revision();
    assert!(settle(&mut core.s, &newest, answer(&[&worker])));
    assert!(core.owns(&worker) && !core.question().open);
    assert!(core.s.revision() > revision);
    // The reply to a start with a receipt: a question that was on its way before it says nothing about that worker.
    let before = core.ask();
    let (lead, started) = (core.lead.clone(), core.worker());
    core.s.remote_child("other", &lead, &started, true);
    assert!(!settle(&mut core.s, &before, answer(&[])));
    assert!(core.question().open && !core.owns(&started));
}

// Each row is checked, whatever the other Mac sends.
#[test]
fn only_the_leads_own_living_rows_give_a_right() {
    let mut core = restarted("rows");
    let mut closed = core.worker();
    closed.state = SessionState::Closed;
    let foreign = row(&machines::forwarded_caller_id(
        &store::new_id().unwrap(),
        &core.lead.id,
    ));
    let mut local = core.worker();
    local.id = core.lead.id.clone();
    let elsewhere = core.worker();
    let (cache, rows) = (&mut core.s.remote.cache, vec![elsewhere.clone()]);
    cache.insert("third".into(), rows);
    let ask = core.ask();
    let rows = [&closed, &foreign, &local, &elsewhere];
    assert!(!settle(&mut core.s, &ask, answer(&rows)));
    assert!(core.s.remote.children.is_empty());
}

// Addition 2: a failed question is repeated after a pause, a limited number of times, and one at a time.
#[test]
fn a_failed_background_question_pauses_and_stops() {
    // Only this test's own questions run it: each test has its own process under nextest.
    unsafe { std::env::set_var("NUNCHIRO_SSH", "/usr/bin/false") };
    let mut core = restarted("due");
    let rows = vec![core.worker()];
    core.s.remote.cache.insert("other".into(), rows);
    let (home, lead) = (core.home.clone(), core.lead.id.clone());
    let s = std::mem::replace(&mut core.s, Sessions::open(&home.join("none")).unwrap());
    let registry: Registry = Arc::new(Mutex::new(s));
    let asked = |change: &dyn Fn(&mut Question)| {
        change(newest(&mut registry.lock().unwrap(), &lead, "other").unwrap());
        ask_due(&registry);
        ask_due(&registry); // the same moment
        wait("the end of the question", || {
            !newest(&mut registry.lock().unwrap(), &lead, "other")
                .unwrap()
                .running
        });
        let mut s = registry.lock().unwrap();
        assert_eq!(s.remote.asking, 0);
        let q = newest(&mut s, &lead, "other").unwrap();
        assert!(q.open);
        (q.number, q.tries)
    };
    assert_eq!(asked(&|_| {}), (1, 1));
    assert_eq!(asked(&|_| {}), (1, 1), "no pause");
    for n in 2..=PAUSES.len() + 1 {
        assert_eq!(asked(&|q| q.again = None), (n as u64, n));
    }
    let last = (PAUSES.len() as u64 + 1, PAUSES.len() + 1);
    assert_eq!(asked(&|q| q.again = None), last, "no limit");
    assert_eq!(asked(&|q| q.since = 7), (last.0 + 1, 1), "a new connection");
}

// Addition 3: a repeat goes only where the first start certainly went.
#[test]
fn a_repeated_receipt_needs_the_same_mac() {
    let mut core = restarted("receipt");
    let lead = core.lead.id.clone();
    let name = core.name();
    let start = |s: &mut Sessions, receipt| send_as(s, &lead, "other", Some(receipt));
    assert_eq!(start(&mut core.s, "r-1"), Ok(name.clone()));
    core.s = Sessions::open(&core.home).unwrap();
    assert_eq!(start(&mut core.s, "r-1"), Ok(name.clone()));
    // Another account of the same host may be another core.
    let user = Some("someone".into());
    let edit = (core.s).add_machine("other".into(), "one".into(), user, None, true);
    edit.unwrap();
    let error = start(&mut core.s, "r-1").unwrap_err();
    assert!(error.starts_with("start_receipt_stale: "), "{error}");
    assert_eq!(start(&mut core.s, "r-2"), Ok(name));
    // Same address, another machine behind it: known on both sides, it is refused; unknown, the address decides.
    let sent = |peer: Option<&str>| store::SentStart {
        receipt: "r".into(),
        machine: "other".into(),
        link: "l".into(),
        peer: peer.map(str::to_string),
    };
    assert!(sent(Some("a")).same_mac(&sent(Some("a"))) && sent(None).same_mac(&sent(Some("a"))));
    assert!(!sent(Some("a")).same_mac(&sent(Some("b"))));
}

// The Lead's agent ended, or nobody can tell: its shell's token gets nothing, and neither does a late answer.
#[test]
fn an_ended_agent_gets_nothing_back() {
    for unreadable in [false, true] {
        let mut core = restarted(if unreadable { "unread" } else { "ended" });
        let worker = core.worker();
        let ask = core.ask();
        let marker = core.home.join(format!("agent-ended-{}", core.lead.id));
        if unreadable {
            std::os::unix::fs::symlink(&marker, &marker).unwrap(); // a loop
        } else {
            fs::write(&marker, "0\n").unwrap();
        }
        assert!(!settle(&mut core.s, &ask, answer(&[&worker])));
        assert!(!core.owns(&worker));
        assert_eq!(
            core.s.agent_caller(TOKEN).err(),
            Some("unauthorized".into())
        );
    }
}

// A stored route names the Lead as parent. It finds the machine; without the other Mac's answer it gives nothing.
#[test]
fn a_stored_route_gives_no_right() {
    let mut core = restarted("route");
    let worker = core.worker();
    let (id, parent) = (worker.id.clone(), Some(core.lead.id.clone()));
    let routes = &mut core.s.remote.routes;
    assert!(routes.record(&id, "other", parent, Some("/remote/project".into()), 1));
    routes.save(&core.home).unwrap();
    core.s = Sessions::open(&core.home).unwrap();
    assert_eq!(core.s.remote.routes.machine_for(&id), Some("other"));
    let ask = core.ask();
    assert!(!settle(&mut core.s, &ask, answer(&[])));
    let get = serde_json::from_value(serde_json::json!({"op":"agent_get","id":id})).unwrap();
    let got = core
        .s
        .remote_authorize(Some(&core.lead), "other", None, &get);
    assert_eq!(got.err(), Some(OUTSIDE.into()));
}

// The answer is about the Mac that was asked, not about the one the alias reaches now.
#[test]
fn an_answer_after_a_host_change_is_dropped() {
    let mut core = restarted("host");
    let (first, worker) = (core.worker(), core.worker());
    let ask = core.ask();
    assert!(settle(&mut core.s, &ask, answer(&[&first])));
    let ask = core.ask();
    let edit = (core.s).add_machine("other".into(), "two".into(), None, None, true);
    edit.unwrap();
    assert!(!core.owns(&first), "a right on the old Mac is left");
    assert!(!settle(&mut core.s, &ask, answer(&[&worker])));
    assert!(core.s.remote.children.is_empty() && core.question().open);
    // The link alone, as when the number were the same.
    let mut ask = core.ask();
    ask.link = "old".into();
    assert!(!settle(&mut core.s, &ask, answer(&[&worker])));
    assert!(core.s.remote.children.is_empty() && core.question().open);
    // The folder map it was made from.
    let ask = core.ask();
    let machine = core.s.settings.machines.get_mut("other").unwrap();
    machine.projects.clear();
    assert!(!settle(&mut core.s, &ask, answer(&[&worker])));
    assert!(core.s.remote.children.is_empty() && core.question().open);
}

fn started(worker: &Session) -> Response {
    Ok(serde_json::from_value(serde_json::json!({"type":"started","session":worker})).unwrap())
}

// The host is changed after the check under the lock and before ssh gets its arguments: nothing is sent.
#[test]
fn a_command_goes_only_to_the_mac_that_was_checked() {
    static CORE: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let mut core = restarted("checked");
    let (home, worker) = (core.home.clone(), core.worker());
    let registry = core.shared();
    ssh(&home, &started(&worker));
    CORE.set(registry.clone()).ok().unwrap();
    AFTER_REQUEST.set(Some(|_| host(CORE.get().unwrap(), "two")));
    let sent = dispatch(&registry, &home, start(Some("r-1")));
    assert!(!home.join("sent").exists(), "sent to the new Mac: {sent:?}");
    let error = sent.unwrap_err();
    assert!(error.contains("nothing was sent"), "{error}");
}

// A start without a receipt went to the old Mac and its reply comes after the edit: no right, and the Lead asks again.
#[test]
fn a_late_start_reply_after_a_host_change_gives_no_right() {
    let mut core = restarted("late");
    let (home, lead, worker) = (core.home.clone(), core.lead.clone(), core.worker());
    let registry = core.shared();
    ssh(&home, &started(&worker));
    for changed in [false, true] {
        fs::write(home.join("hold"), "").unwrap();
        thread::scope(|scope| {
            let sent = scope.spawn(|| dispatch(&registry, &home, start(None)));
            wait("ssh", || home.join("sent").exists());
            if changed {
                host(&registry, "two");
            }
            fs::remove_file(home.join("sent")).unwrap();
            fs::remove_file(home.join("hold")).unwrap();
            sent.join().unwrap().unwrap();
        });
        let mut s = registry.lock().unwrap();
        assert_eq!(s.remote_owned(&lead, "other", &worker.id), !changed);
        let open = newest(&mut s, &lead.id, "other").unwrap().open;
        assert!(open, "the machine is not to be asked");
    }
}

// The answer is the whole list: who is closed or not in it is no worker of this Lead any more. It says nothing about a
// worker whose start was answered after the question left, and an error says nothing at all.
#[test]
fn an_answer_takes_rights_away_but_not_those_of_a_newer_start() {
    let mut core = restarted("revoke");
    let [kept, closed, gone, newer] = std::array::from_fn(|_| core.worker());
    let lead = core.lead.clone();
    let ask = core.ask();
    let first = answer(&[&kept, &closed, &gone]);
    assert!(settle(&mut core.s, &ask, first));
    let elsewhere = core.worker();
    core.s.remote_child("third", &lead, &elsewhere, false);
    let ask = core.ask();
    settle(&mut core.s, &ask, Err("no link".into()));
    assert!(
        core.owns(&closed) && core.owns(&gone),
        "an error took a right"
    );

    let ask = core.ask();
    core.s.remote_child("other", &lead, &newer, false);
    let mut row = closed.clone();
    row.state = SessionState::Closed;
    let revision = core.s.revision();
    assert!(settle(&mut core.s, &ask, answer(&[&kept, &row])));
    assert!(core.owns(&kept) && core.owns(&newer));
    assert!(!core.owns(&closed), "a closed worker keeps its right");
    assert!(
        !core.owns(&gone),
        "a worker the answer does not name keeps its right"
    );
    assert!(core.s.remote_owned(&lead, "third", &elsewhere.id));
    assert!(core.s.revision() > revision);
}

// Who joined a question gets its failure, also when another one already runs.
#[test]
fn a_waiter_gets_the_result_of_the_question_it_joined() {
    let mut core = restarted("joined");
    let first = core.ask();
    core.question().open = true;
    let (lead, worker) = (core.lead.id.clone(), core.worker());
    let registry = core.shared();
    let close = Request::Session(SessionReq::Close { id: worker.id });
    let waiter = {
        let registry = registry.clone();
        thread::spawn(move || ask_first(&registry, TOKEN, "other", &close))
    };
    wait("the waiter", || Arc::strong_count(&first.end) == 3);
    let mut s = registry.lock().unwrap();
    settle(&mut s, &first, Err("the first one failed".into()));
    let q = newest(&mut s, &lead, "other").unwrap();
    (q.number, q.running, q.end) = (q.number + 1, true, End::default());
    drop(s);
    assert_eq!(waiter.join().unwrap(), Err("the first one failed".into()));
}

// Resolving the Lead's folder may hang on a lost network disk: it is done by the question's thread, off the lock.
#[test]
fn a_question_is_prepared_off_the_lock() {
    unsafe { std::env::set_var("NUNCHIRO_SSH", "/usr/bin/false") };
    let mut core = restarted("prepared");
    let (home, lead) = (core.home.clone(), core.lead.clone());
    let link = home.join("link");
    let machine = core.s.settings.machines.get_mut("other").unwrap();
    machine.projects = BTreeMap::from([(link.clone(), "/remote/project".into())]);
    let registry = core.shared();
    let failed = || {
        let end = begin(&mut registry.lock().unwrap(), &registry, &lead, "other").unwrap();
        wait("the end of the question", || end.get().is_some());
        end.get().cloned().unwrap().unwrap_err()
    };
    assert!(failed().contains("not mapped"));
    std::os::unix::fs::symlink(&home, &link).unwrap();
    assert!(failed().contains("SSH"));
}

// The open connection still goes to the old Mac, and its version says nothing about the new one.
#[test]
fn an_old_channel_gives_no_error_for_the_new_mac() {
    let mut core = restarted("channel");
    let list = Request::Session(SessionReq::List);
    let link = machines::link_key(&core.s, "other");
    for (link, state, master) in [
        (link.clone(), ChannelState::Up, Ok(Some(3))),
        (link, ChannelState::VersionMismatch, Err("version mismatch")),
        ("old".into(), ChannelState::Up, Ok(None)),
        ("old".into(), ChannelState::VersionMismatch, Ok(None)),
    ] {
        let channel = machines::Channel {
            link,
            state,
            error: None,
            since_ms: 1,
            local_protocol: machines::PROTOCOL,
            remote_protocol: Some(machines::PROTOCOL),
            remote_version: None,
            latency_ms: None,
            slot: 3,
            old_address: false,
            peer: None,
            remote_chat: false,
        };
        core.s.remote.channels.insert("other".into(), channel);
        let got = machines::lead_master(&core.s, "other", &list);
        assert_eq!(got, master.map_err(str::to_string));
    }
}

// The core's stop waits for the open questions: one that panics is counted down too, and ends as a failed one.
#[test]
fn a_question_that_panics_is_no_open_question() {
    let mut core = restarted("panic");
    let ask = core.ask();
    let (home, lead, end) = (core.home.clone(), core.lead.id.clone(), ask.end.clone());
    let registry = core.shared();
    let asked = registry.clone();
    let _ = thread::spawn(move || {
        AFTER_REQUEST.set(Some(|_| panic!("while it was sent")));
        carry(&home, &asked, &ask);
    })
    .join();
    let error = end.get().cloned().unwrap().unwrap_err();
    assert!(error.contains("broke off"), "{error}");
    let mut s = registry.lock().unwrap();
    assert_eq!(s.remote.asking, 0);
    let q = newest(&mut s, &lead, "other").unwrap();
    assert!(q.open && !q.running && q.tries == 1);
}
