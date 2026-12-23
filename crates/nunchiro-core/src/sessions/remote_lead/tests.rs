//! The Lead's side without a second core: what is saved, and which answers give a right.
use super::*;
use crate::{
    api::Session,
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
        let name = self.name();
        let link = machines::link_key(&self.s, "other");
        let q = self.question();
        (q.number, q.running) = (q.number + 1, true);
        Ask {
            number: q.number,
            lead: self.lead.clone(),
            alias: "other".into(),
            name,
            link,
        }
    }
    fn worker(&self) -> Session {
        row(&self.name())
    }
    fn owns(&self, worker: &Session) -> bool {
        self.s.remote_owned(&self.lead, "other", &worker.id)
    }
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
            registry.lock().unwrap().remote.asking == 0
        });
        let mut s = registry.lock().unwrap();
        let q = newest(&mut s, &lead, "other").unwrap();
        assert!(q.open && !q.running);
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
    let mut start = |s: &mut Sessions, receipt| send_as(s, &lead, "other", Some(receipt));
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
}
