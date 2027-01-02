//! A Hands Yes from its card to its one run, and everything that ends it first: a revoke, another chat in the app, the
//! owner's next words or stop, another session's message, a schedule run, a takeover, and the end of the seat.
use super::super::hands::tests::{
    LiveQueueBridge, TempHome, agent_caller, allow_apps, press_send, raise_send, say_yes,
    send_facts, snapped, verified_helper_caller, yes_and_run,
};
use super::*;
use crate::hands::steer::{self, Steer};
use crate::hands::{self, broker, lease, step};
use nunchiro_wire::{HandVerb, HandsReply, HandsReq};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP: &str = "com.apple.TextEdit";
const OTHER_APP: &str = "com.apple.Preview";

/// A helper that answers every job: a check finds the `Send` button, a snapshot gets the next id, an act works. It
/// keeps what it was told to do.
struct FakeHelper {
    acts: Arc<Mutex<Vec<Value>>>,
    controls: Arc<Mutex<Vec<(String, Value)>>>,
    title: Arc<Mutex<String>>,
    /// What an act comes back with.
    outcome: Arc<Mutex<Value>>,
    end: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FakeHelper {
    fn start(home: &Path) -> Self {
        Self::speaking(home, crate::hands::gate::HANDS_ACT_PROTOCOL)
    }

    /// A helper of protocol `version`.
    fn speaking(home: &Path, version: u32) -> Self {
        let b = broker::for_home(home);
        let acts: Arc<Mutex<Vec<Value>>> = Arc::default();
        let controls: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let title = Arc::new(Mutex::new("Draft".to_string()));
        let outcome = Arc::new(Mutex::new(json!({ "ok": true })));
        let end = Arc::new(AtomicBool::new(false));
        let thread = {
            let (b, acts, controls, title, outcome, end) = (
                b.clone(),
                Arc::clone(&acts),
                Arc::clone(&controls),
                title.clone(),
                outcome.clone(),
                end.clone(),
            );
            std::thread::spawn(move || {
                let mut snapshots = 0;
                while !end.load(Ordering::SeqCst) {
                    let wait = Duration::from_millis(20);
                    let Some(job) = b.next_with_protocol(None, vec![], Some(version), wait) else {
                        continue;
                    };
                    let verb = job.args["verb"]["verb"].as_str().unwrap_or_default();
                    let reply = if job.id == 0 {
                        lock(&controls).push((job.op, job.args));
                        continue;
                    } else if job.op.starts_with("sign_in_") {
                        // This test's own process stands for the app.
                        super::hands_signin_tests::process(std::process::id() as i32)
                    } else if job.op != "hands_verb" {
                        json!({ "armed": true })
                    } else if job.args["precheck"] == json!(true) {
                        let mut facts = send_facts();
                        facts["window_title"] = json!(*lock(&title));
                        facts
                    } else if verb == "snapshot" {
                        snapshots += 1;
                        json!({ "snapshot_id": format!("live-{snapshots}"), "elements": [] })
                    } else {
                        lock(&acts).push(job.args);
                        lock(&outcome).clone()
                    };
                    b.done(job.id, Ok(reply)).unwrap();
                }
            })
        };
        assert!(b.wait_until_attached(Duration::from_secs(5)));
        Self {
            acts,
            controls,
            title,
            outcome,
            end,
            thread: Some(thread),
        }
    }

    fn acts(&self) -> usize {
        lock(&self.acts).len()
    }
}

impl Drop for FakeHelper {
    fn drop(&mut self) {
        self.end.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Fixture {
    home: TempHome,
    sessions: Arc<Mutex<Sessions>>,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let home = TempHome::new(tag);
        allow_apps(&home.0);
        let sessions = Arc::new(Mutex::new(Sessions::open(&home.0).unwrap()));
        Self { home, sessions }
    }

    fn bridge(&self, sid: &str) -> LiveQueueBridge {
        LiveQueueBridge {
            sessions: self.sessions.clone(),
            caller_key: sid.into(),
        }
    }

    /// `sid` has a lease for the app and looked at it just now.
    fn lease(&self, sid: &str) -> String {
        let leases = lease::for_home(&self.home.0);
        leases.set_kill_switch_ready(true);
        let lease = leases.grant(sid, APP, "APPLE", queue::now_ms()).unwrap();
        snapped(&self.home.0, sid, "snap-1");
        lease.lease_id
    }

    /// The agent presses `Send` and gets its card.
    fn card(&self, sid: &str) -> String {
        let data = press_send(&self.bridge(sid), &self.home.0).unwrap();
        data["card"]
            .as_str()
            .unwrap_or_else(|| panic!("{data}"))
            .to_string()
    }

    fn has_card(&self, card: &str) -> bool {
        lock(&self.sessions).queue.owner_decision(card).is_some()
    }

    fn ops(&self, sid: &str) -> u32 {
        lease::for_home(&self.home.0).list(Some(sid), queue::now_ms())[0].ops_left
    }

    fn lease_ran_out(&self) {
        let later = Instant::now()
            .checked_add(Duration::from_millis(lease::LEASE_MS))
            .unwrap();
        let left = lease::for_home(&self.home.0).list_at(None, later, queue::now_ms());
        assert!(left.is_empty());
    }

    fn ask(&self, sid: &str, req: HandsReq) -> Result<HandsReply, String> {
        hands::handle_request(
            &self.home.0,
            &agent_caller(sid, true),
            req,
            &self.bridge(sid),
        )
    }

    fn verb(&self, sid: &str, snapshot_id: Option<&str>, verb: HandVerb) -> Value {
        match self.ask(
            sid,
            HandsReq::Verb {
                target: Some(APP.into()),
                snapshot_id: snapshot_id.map(Into::into),
                verb,
            },
        ) {
            Ok(HandsReply::VerbResult { data, .. }) => data,
            other => panic!("{other:?}"),
        }
    }

    fn look(&self, sid: &str) -> Value {
        let window = "Draft".into();
        self.verb(
            sid,
            None,
            HandVerb::Snapshot {
                window,
                tree: false,
            },
        )
    }

    fn steered(&self, sid: &str, why: Steer) {
        hands_steer::steered(&mut lock(&self.sessions), sid, why);
    }

    fn refused_yes(&self, card: &str) -> String {
        say_yes(&self.sessions, card).unwrap_err()
    }

    /// A request from the Nunchiro window on this Mac.
    fn owner(&self, req: HandsReq) -> Result<HandsReply, String> {
        let window = hands::HandsCaller {
            owner_window: true,
            peer_sig_ok: false,
            ..verified_helper_caller()
        };
        hands::handle_request(&self.home.0, &window, req, &self.bridge("owner"))
    }

    /// Esc in the app, as the helper says it. The helper then exits and a new one comes back armed; every lease ended
    /// with the old one.
    fn esc(&self, sid: &str) {
        let stop = HandsReq::OwnerStop {
            caller_key: sid.into(),
        };
        let helper = verified_helper_caller();
        hands::handle_request(&self.home.0, &helper, stop, &self.bridge("owner")).unwrap();
        assert!(
            lease::for_home(&self.home.0)
                .list(None, queue::now_ms())
                .is_empty()
        );
        assert!(broker::for_home(&self.home.0).wait_until_attached(Duration::from_secs(5)));
        lease::for_home(&self.home.0).set_kill_switch_ready(true);
    }

    fn take_over(&self, sid: &str) -> Result<HandsReply, String> {
        self.owner(HandsReq::Takeover {
            session_id: sid.into(),
            bundle_id: APP.into(),
        })
    }

    /// The agent asks for a lease and gets its card.
    fn ask_lease(&self, sid: &str, app: &str) -> String {
        let req = HandsReq::LeaseRequest {
            bundle_id: app.into(),
            note: None,
        };
        match self.ask(sid, req) {
            Ok(HandsReply::LeaseRequested { card_id, .. }) => card_id,
            other => panic!("{other:?}"),
        }
    }

    /// Why the session may not act in `app` with a fresh snapshot; `None` when it may.
    fn held(&self, sid: &str, app: &str) -> Option<&'static str> {
        snapped(&self.home.0, sid, "probe");
        let held = steer::check_act(&self.home.0, sid, app, "probe").err();
        held.map(|h| h.reason)
    }

    fn pane_says_stopped(&self) -> bool {
        match self.owner(HandsReq::PaneState) {
            Ok(HandsReply::PaneState { stopped, .. }) => stopped,
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_yes_runs_the_step_once_also_after_its_lease_ran_out() {
    let f = Fixture::new("late-yes");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = f.card("one");
    f.lease_ran_out();
    // The lease is over, so the app is free for another chat.
    let other = f.lease("two");

    // `yes_while_other_chat_holds_app_keeps_card`
    let told = f.refused_yes(&card);
    assert!(told.contains("app_busy_by_other_chat"), "{told}");
    assert!(f.has_card(&card));
    assert_eq!(helper.acts(), 0);

    lease::for_home(&f.home.0).revoke(Some(&other));
    let told = yes_and_run(&f.bridge("one"), &card);
    assert!(told.contains("ran it once"), "{told}");
    assert_eq!(helper.acts(), 1);
    {
        let acts = lock(&helper.acts);
        assert_eq!(acts[0]["badge"], json!("run"));
        assert_eq!(acts[0]["approved"], json!(true));
        assert_eq!(
            acts[0]["expected_witness_hash"],
            send_facts()["witness_hash"]
        );
    }
    assert!(!f.has_card(&card));
    f.refused_yes(&card);
    assert_eq!(helper.acts(), 1);
    assert!(
        !lease::for_home(&f.home.0).is_kill_switch_ready(),
        "nothing uses an app now"
    );
    // The card's snapshot was kept for it and let go after.
    let kept: Vec<(String, Value)> = lock(&helper.controls)
        .iter()
        .filter(|(op, _)| op.starts_with("snapshot_"))
        .map(|(op, args)| (op.clone(), args["card_id"].clone()))
        .collect();
    assert_eq!(
        kept[0],
        ("snapshot_pin".to_string(), json!(card)),
        "{kept:?}"
    );
}

#[test]
fn revoke_by_expired_lease_id_kills_detached_hold() {
    let f = Fixture::new("revoke-late");
    let helper = FakeHelper::start(&f.home.0);
    let lease_id = f.lease("one");
    let card = f.card("one");
    f.lease_ran_out();
    hands::handle_request(
        &f.home.0,
        &hands::HandsCaller {
            owner_window: true,
            peer_sig_ok: false,
            ..verified_helper_caller()
        },
        HandsReq::LeaseRevoke {
            lease_id: Some(lease_id),
            session_id: None,
            bundle_id: None,
        },
        &f.bridge("owner"),
    )
    .unwrap();
    lease::for_home(&f.home.0).set_kill_switch_ready(true);
    f.refused_yes(&card);
    assert!(!f.has_card(&card));
    assert_eq!(helper.acts(), 0);
}

#[test]
fn repeated_identical_ask_reserves_once() {
    let f = Fixture::new("ask-twice");
    let _helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = f.card("one");
    assert_eq!(f.ops("one"), lease::LEASE_OPS - 1);
    for _ in 0..3 {
        assert_eq!(f.card("one"), card);
    }
    assert_eq!(f.ops("one"), lease::LEASE_OPS - 1);
    lock(&f.sessions)
        .handle(Request::Approval(ApprovalReq::Answer {
            item: card,
            answer: queue::Answer::Deny,
            confirmed: false,
        }))
        .unwrap();
    assert_eq!(f.ops("one"), lease::LEASE_OPS, "a No costs nothing");
}

#[test]
fn replaced_card_releases_old_hold_once() {
    let f = Fixture::new("replaced");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let mut cards = vec![f.card("one")];
    for title in ["Draft 2", "Draft 3", "Draft 4"] {
        *lock(&helper.title) = title.into();
        cards.push(f.card("one"));
        assert_eq!(f.ops("one"), lease::LEASE_OPS - 1, "{title}");
    }
    let last = cards.pop().unwrap();
    for old in &cards {
        assert!(*old != last && !f.has_card(old));
        f.refused_yes(old);
    }
    assert!(yes_and_run(&f.bridge("one"), &last).contains("ran it once"));
    assert_eq!(f.ops("one"), lease::LEASE_OPS - 1);
    assert_eq!(helper.acts(), 1);
}

#[test]
fn two_sessions_same_app_second_is_busy() {
    let f = Fixture::new("one-app-one-chat");
    let _helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    snapped(&f.home.0, "two", "snap-1");
    let request = || {
        f.ask(
            "two",
            HandsReq::LeaseRequest {
                bundle_id: APP.into(),
                note: None,
            },
        )
    };
    for refused in [
        request().unwrap_err(),
        press_send(&f.bridge("two"), &f.home.0).unwrap_err(),
        lease::for_home(&f.home.0)
            .grant("two", APP, "APPLE", queue::now_ms())
            .unwrap_err(),
    ] {
        assert!(refused.contains("app_busy_by_other_chat"), "{refused}");
        assert!(!refused.contains("one"), "names no other chat to an agent");
    }
    lease::for_home(&f.home.0).revoke_session("one");
    assert!(request().is_ok());
}

/// An open card holds an op, never the app: the owner may take an hour to answer it.
#[test]
fn a_running_op_holds_the_app_and_an_open_card_does_not() {
    let f = Fixture::new("running-op");
    f.lease("one");
    let card = raise_send(&f.sessions, "one", APP).unwrap();
    f.lease_ran_out();
    let leases = lease::for_home(&f.home.0);
    let now = queue::now_ms();
    assert_eq!(leases.held_by_other("two", APP, now), None);
    let open = step::claim(&f.home.0, &card, now).unwrap();
    assert_eq!(leases.held_by_other("two", APP, now), Some("one".into()));
    assert!(leases.grant("two", APP, "APPLE", now).is_err());
    // The run died without a word: the app comes free by itself.
    assert_eq!(leases.held_by_other("two", APP, now + 10 * 60_000), None);
    drop(open);
}

#[test]
fn stopped_turn_cannot_act_with_fresh_snapshot() {
    let f = Fixture::new("stopped-turn");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = f.card("one");
    // Esc in the app: the verified helper says so, and the chat's lease ends with it.
    f.esc("one");
    assert!(!f.has_card(&card));
    // A new lease after that is no new turn: the stop still holds for the chat.
    f.lease("one");
    let act = |why: &str| {
        let seen = f.look("one");
        let id = seen["snapshot_id"].as_str().unwrap();
        let data = f.verb("one", Some(id), HandVerb::Scroll { down: true });
        assert_eq!(
            (helper.acts() > 0, data["reason"].as_str().unwrap_or("ran")),
            (why == "ran", why)
        );
    };
    act("owner_stopped");
    f.steered("one", Steer::Moved);
    act("owner_stopped");
    f.steered("one", Steer::OwnerPrompt);
    act("ran");
}

#[test]
fn a_press_decided_before_the_owners_message_is_ref_stale() {
    let f = Fixture::new("stale-epoch");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let seen = f.look("one");
    assert_eq!(
        seen["steering_epoch"],
        json!(steer::stamp(&f.home.0, "one").epoch)
    );
    let id = seen["snapshot_id"].as_str().unwrap().to_string();
    f.steered("one", Steer::OwnerPrompt);
    for verb in [
        HandVerb::Press { index: 2 },
        HandVerb::Scroll { down: true },
    ] {
        assert_eq!(f.verb("one", Some(&id), verb)["reason"], json!("ref_stale"));
    }
    assert_eq!(helper.acts(), 0);
    assert_eq!(f.ops("one"), lease::LEASE_OPS, "it cost nothing");
}

/// The owner speaks between the Yes and the helper: the run ends before the app, and the session hears it.
#[test]
fn words_after_the_yes_and_before_the_run_win() {
    let f = Fixture::new("yes-then-words");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = f.card("one");
    let hands_yes = say_yes(&f.sessions, &card).unwrap();
    let super::super::hands::Claimed::Run(run) = hands_yes else {
        panic!("a Step's Yes runs it");
    };
    f.steered("one", Steer::OwnerPrompt);
    let told = hands::verbs::run_approved(
        &run.home,
        run.open,
        &run.summary,
        &run.app,
        &f.bridge("one"),
    )
    .line;
    assert!(told.contains("did not run"), "{told}");
    assert_eq!(helper.acts(), 0);
    assert_eq!(f.ops("one"), lease::LEASE_OPS);
}

/// After a core restart the queue still has the card, and nothing in memory says what it was decided on.
#[test]
fn a_card_from_before_a_core_restart_runs_nothing() {
    let f = Fixture::new("restart-card");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = {
        let mut reg = lock(&f.sessions);
        let ask = step::build_step_card(
            "one",
            APP,
            "APPLE",
            Some("snap-1".into()),
            &HandVerb::Press { index: 2 },
            &step::LiveElementWitness::default(),
            "a".repeat(64),
            None,
        );
        reg.queue.ask_owner("one", ask).unwrap()
    };
    let told = f.refused_yes(&card);
    assert!(told.contains("step_superseded"), "{told}");
    assert!(!f.has_card(&card));
    assert_eq!(helper.acts(), 0);
}

/// A live session in a Hands fixture, as the agent's own process.
fn live(f: &Fixture) -> String {
    cat_as(&mut lock(&f.sessions), &f.home.0, AgentKind::Claude)
}

fn end(f: &Fixture) {
    let _ = lock(&f.sessions).handle(Request::Stop);
}

/// What the owner's and the agents' requests do to an open Step, at the one door each comes through.
#[test]
fn the_owners_words_stop_and_schedules_retire_an_open_step() {
    fake_agents();
    let f = Fixture::new("doors");
    let id = live(&f);
    let stopped = |want: bool| {
        snapped(&f.home.0, &id, "probe");
        let held = steer::check_act(&f.home.0, &id, APP, "probe").is_err();
        assert_eq!(held, want);
    };
    f.lease(&id);
    let prompt = Request::Session(crate::api::SessionReq::AgentPrompt {
        id: id.clone(),
        text: "go on".into(),
    });
    let keys = |key: &str| {
        Request::Session(crate::api::SessionReq::AgentKeys {
            id: id.clone(),
            keys: vec![key.into()],
        })
    };
    let typed = Request::Session(crate::api::SessionReq::AgentSend {
        id: id.clone(),
        text: "half a line".into(),
    });
    // (the owner's request, whether the session is stopped after it)
    for (request, after) in [(keys("esc"), true), (typed, true), (prompt, false)] {
        let said = format!("{request:?}");
        let card = raise_send(&f.sessions, &id, APP).unwrap_or_else(|e| panic!("{said}: {e}"));
        let reply = lock(&f.sessions).handle(request);
        assert!(reply.is_ok(), "{said}: {reply:?}");
        assert!(!f.has_card(&card), "{said}");
        stopped(after);
    }

    // `schedule_into_open_seat_retires_old_step_approval`
    let card = raise_send(&f.sessions, &id, APP).unwrap();
    lock(&f.sessions).scheduled_run(&id, "nightly", crate::queue::now_ms());
    assert!(!f.has_card(&card));
    stopped(false);
    assert_eq!(f.ops(&id), lease::LEASE_OPS, "no closed card kept an op");

    // The core's own line to the session moves nothing.
    let card = raise_send(&f.sessions, &id, APP).unwrap();
    let before = steer::stamp(&f.home.0, &id);
    let _ = lock(&f.sessions).memory_line(&id, "a line of the core".into());
    assert!(steer::current(&f.home.0, &id, &before) && f.has_card(&card));

    // The last one, since it ends the process too.
    let reply = lock(&f.sessions).handle(keys("ctrl+c"));
    assert!(reply.is_ok() && !f.has_card(&card), "{reply:?}");
    stopped(true);
    end(&f);
}

/// Another session's message ends the open card, and speaks for nobody: a stop of the owner stays.
#[test]
fn another_sessions_message_supersedes_the_step_and_keeps_the_stop() {
    fake_agents();
    let f = Fixture::new("inter-agent");
    let id = live(&f);
    let peer = crate::grants::Caller {
        id: "peer".into(),
        project: f.home.0.canonicalize().unwrap(),
    };
    f.lease(&id);
    f.steered(&id, Steer::OwnerStop);
    let card = raise_send(&f.sessions, &id, APP).unwrap();
    let reply = lock(&f.sessions).handle_agent(
        &peer,
        Request::Session(crate::api::SessionReq::AgentPrompt {
            id: id.clone(),
            text: "do this first".into(),
        }),
    );
    assert!(reply.is_ok(), "{reply:?}");
    assert!(!f.has_card(&card));
    snapped(&f.home.0, &id, "probe");
    assert_eq!(
        steer::check_act(&f.home.0, &id, APP, "probe")
            .unwrap_err()
            .reason,
        "owner_stopped"
    );
    end(&f);
}

/// A seat that ends, or whose work goes to another agent, keeps no lease, no held op, no card and no app.
#[test]
fn failover_releases_old_session_lock() {
    fake_agents();
    let f = Fixture::new("seat-ends");
    let id = live(&f);
    type Ends = fn(&mut Sessions, &str);
    let ends: [(&str, Ends); 2] = [
        ("failover", |s, id| {
            failover::stop_prior_seat_for_test(s, id, true).unwrap();
        }),
        ("close", |s, id| close::close_queue(&mut s.queue, id, false)),
    ];
    for (how, run) in ends {
        f.lease(&id);
        let card = raise_send(&f.sessions, &id, APP).unwrap();
        run(&mut lock(&f.sessions), &id);
        assert!(!f.has_card(&card), "{how}");
        let leases = lease::for_home(&f.home.0);
        leases.set_kill_switch_ready(true);
        assert!(f.refused_yes(&card).len() > 1, "{how}");
        leases.grant("next", APP, "APPLE", queue::now_ms()).unwrap();
        leases.revoke_session("next");
    }
    end(&f);
}

#[test]
fn handoff_releases_the_old_seats_app() {
    let (registry, home, from) = handoff_core("hands-handoff");
    allow_apps(&home);
    let leases = lease::for_home(&home);
    let now = queue::now_ms();
    leases.grant(&from, APP, "APPLE", now).unwrap();
    let card = raise_send(&registry, &from, APP).unwrap();
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "over to you",
        (None, None),
    );
    assert!(matches!(reply, Ok(Reply::Switched { .. })), "{reply:?}");
    assert!(leases.list(None, queue::now_ms()).is_empty());
    assert!(
        registry
            .lock()
            .unwrap()
            .queue
            .owner_decision(&card)
            .is_none()
    );
    end_handoff(registry, home);
}

/// A lease card asked for before the owner's stop opens nothing after it, and one asked for since then opens its own
/// app only.
#[test]
fn an_older_lease_card_lifts_no_later_stop() {
    type Stops = fn(&Fixture);
    let stops: [(&str, Stops, &str); 2] = [
        ("esc", |f| f.esc("one"), "owner_stopped"),
        (
            "takeover",
            |f| drop(f.take_over("one").unwrap()),
            "owner_in_control",
        ),
    ];
    for (how, stop, in_app) in stops {
        let f = Fixture::new(&format!("old-lease-{how}"));
        let _helper = FakeHelper::start(&f.home.0);
        f.lease("one");
        let old = f.ask_lease("one", OTHER_APP);
        stop(&f);
        assert!(!f.has_card(&old), "{how}: the card goes with the stop");
        f.refused_yes(&old);
        assert_eq!(f.held("one", APP), Some(in_app), "{how}");
        assert_eq!(f.held("one", OTHER_APP), Some("owner_stopped"), "{how}");

        let new = f.ask_lease("one", OTHER_APP);
        say_yes(&f.sessions, &new).unwrap();
        assert_eq!(f.held("one", OTHER_APP), None, "{how}: the owner opened it");
        assert_eq!(f.held("one", APP), Some(in_app), "{how}: and nothing else");
        // The next stop closes that one again too.
        stop(&f);
        assert_eq!(f.held("one", OTHER_APP), Some("owner_stopped"), "{how}");
    }
}

/// A queue whose owner stops the session while its card is on the way.
struct StopsWhileAsking(LiveQueueBridge, PathBuf);

impl hands::OutboxBridge for StopsWhileAsking {
    fn with_stage_tx<T>(
        &self,
        f: impl FnOnce(&mut dyn hands::OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        self.0.with_stage_tx(f)
    }
    fn spend_card(&self, effect_id: &str, op: &str, args_hash: &str) -> Result<String, String> {
        self.0.spend_card(effect_id, op, args_hash)
    }
    fn ask_hands_card(&self, ask: queue::OwnerAsk) -> Result<String, String> {
        steer::advance(&self.1, &self.0.caller_key, Steer::OwnerStop);
        self.0.ask_hands_card(ask)
    }
    fn ask_hands_step(&self, ask: queue::OwnerAsk, step: step::NewStep) -> Result<String, String> {
        self.0.ask_hands_step(ask, step)
    }
    fn close_steps(&self, cards: &[String]) {
        self.0.close_steps(cards);
    }
}

#[test]
fn a_stop_while_a_lease_card_is_raised_closes_it() {
    let f = Fixture::new("stop-while-asking");
    let req = HandsReq::LeaseRequest {
        bundle_id: APP.into(),
        note: None,
    };
    let bridge = StopsWhileAsking(f.bridge("one"), f.home.0.clone());
    let told = hands::handle_request(&f.home.0, &agent_caller("one", true), req, &bridge);
    assert!(
        told.as_ref().is_err_and(|e| e.contains("step_superseded")),
        "{told:?}"
    );
    assert!(lock(&f.sessions).queue.owner_items().is_empty());
}

/// Every way the owner takes an app from a session also ends its act that already waits for the helper.
#[test]
fn losing_an_app_cancels_the_acts_on_their_way() {
    type Takes = fn(&Fixture);
    let takes: [(&str, Takes); 4] = [
        ("app revoke", |f| {
            let bundle_id = APP.into();
            f.owner(HandsReq::AppRevoke { bundle_id }).unwrap();
        }),
        ("allowlist revoke", |f| {
            hands::allowlist::AllowlistStore::with_lock(&f.home.0, |s| s.revoke(APP, 2_000))
                .unwrap();
        }),
        // This helper cannot drain, so the owner does not get the app, and the act ends all the same.
        ("takeover in another chat", |f| {
            f.take_over("two").unwrap_err();
        }),
        ("takeover in this chat", |f| {
            f.take_over("one").unwrap_err();
        }),
    ];
    for (how, take) in takes {
        let f = Fixture::new(&format!("cancel-{}", how.len()));
        let b = broker::for_home(&f.home.0);
        let poll = |ms| {
            b.next_with_protocol(
                None,
                vec![],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_millis(ms),
            )
        };
        poll(1);
        f.lease("one");
        let epoch = steer::stamp(&f.home.0, "one").epoch;
        let told = std::thread::scope(|s| {
            let act = s.spawn(|| {
                f.ask(
                    "one",
                    HandsReq::Verb {
                        target: Some(APP.into()),
                        snapshot_id: Some("snap-1".into()),
                        verb: HandVerb::Scroll { down: true },
                    },
                )
            });
            assert!(b.wait_for_queued_job_for_test(1, Duration::from_secs(5)));
            let mut ops = Vec::new();
            if how.starts_with("takeover") {
                let taking = s.spawn(|| take(&f));
                // Wait until `steer::advance` has cancelled `hands_verb` and bumped the epoch before polling.
                let started = Instant::now();
                while steer::stamp(&f.home.0, "one").epoch == epoch && !taking.is_finished() {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "{how}: epoch did not advance"
                    );
                    std::thread::sleep(Duration::from_millis(2));
                }
                let poll_started = Instant::now();
                loop {
                    if let Some(job) = poll(50) {
                        if job.id != 0 {
                            let res = if job.op == "sign_in_place" {
                                Err("no".into())
                            } else {
                                Ok(json!({ "ok": true }))
                            };
                            b.done(job.id, res).unwrap();
                        }
                        ops.push((job.op, job.args));
                    } else if taking.is_finished() {
                        break;
                    } else {
                        assert!(
                            poll_started.elapsed() < Duration::from_secs(5),
                            "{how}: takeover did not finish"
                        );
                    }
                }
                taking.join().unwrap();
            } else {
                take(&f);
                while let Some(job) = poll(50) {
                    if job.id != 0 {
                        b.done(job.id, Ok(json!({ "ok": true }))).unwrap();
                    }
                    ops.push((job.op, job.args));
                }
            }
            assert!(
                ops.iter().all(|(op, _)| op != "hands_verb"),
                "{how}: the act still left: {ops:?}"
            );
            let cancelled = ops.iter().any(|(op, args)| {
                op == "hands_cancel"
                    && args["caller_key"] == json!("one")
                    && args["epoch"].as_u64() > Some(epoch)
            });
            assert!(cancelled, "{how}: {ops:?}");
            act.join().unwrap()
        });
        assert!(told.is_err(), "{how}: {told:?}");
    }
}

/// An older helper does not know how to stop before a write, so nothing is checked, done or armed through it.
#[test]
fn an_older_helper_acts_for_nobody() {
    use crate::hands::gate::HANDS_ACT_PROTOCOL;
    for (version, acts) in [(HANDS_ACT_PROTOCOL - 1, 0), (HANDS_ACT_PROTOCOL, 2)] {
        let f = Fixture::new(&format!("protocol-{version}"));
        let helper = FakeHelper::speaking(&f.home.0, version);
        f.lease("one");
        let card = raise_send(&f.sessions, "one", APP).unwrap();
        let scroll = f.ask(
            "one",
            HandsReq::Verb {
                target: Some(APP.into()),
                snapshot_id: Some("snap-1".into()),
                verb: HandVerb::Scroll { down: true },
            },
        );
        let check = press_send(&f.bridge("one"), &f.home.0);
        let works = version == HANDS_ACT_PROTOCOL;
        for (what, reply) in [("act", scroll.map(drop)), ("check", check.map(drop))] {
            assert_eq!(reply.is_ok(), works, "{version} {what}: {reply:?}");
            if let Err(e) = reply {
                assert!(e.starts_with("hands_unsupported_op"), "{what}: {e}");
            }
        }
        // The Yes of a card this session really asked for, so its state is the one the check finds.
        let card = if works { f.card("one") } else { card };
        let told = yes_and_run(&f.bridge("one"), &card);
        assert_eq!(told.contains("ran it once"), works, "{version}: {told}");
        assert_eq!(helper.acts(), acts, "{version}");

        lease::for_home(&f.home.0).disarm_kill_switch();
        let armed =
            lease::ensure_kill_switch_armed(&f.home.0, &crate::hands::gate::Authority::Owner);
        assert_eq!(armed.is_ok(), works, "{version}: {armed:?}");
    }
}

/// An error of the write itself says nothing about the app, unless its code proves that the app was never asked.
#[test]
fn an_unclear_write_error_costs_the_op_and_may_have_run() {
    let failed = |code: i64| json!({ "handoff": true, "reason": "needs_front", "ax_error": code });
    let unclear = json!({ "handoff": true, "reason": "may_have_run" });
    for (outcome, ran) in [
        (failed(-25204), true),  // cannot complete
        (failed(-25200), true),  // failure
        (failed(-25202), true),  // the element is gone, maybe because it was pressed
        (failed(-99999), true),  // a code of a later macOS
        (failed(-25206), false), // action unsupported
        (unclear, true),
        (json!({ "handoff": true, "reason": "owner_active" }), false),
    ] {
        let f = Fixture::new("write-error");
        let helper = FakeHelper::start(&f.home.0);
        *lock(&helper.outcome) = outcome.clone();
        f.lease("one");
        f.verb("one", Some("snap-1"), HandVerb::Scroll { down: true });
        let left = lease::LEASE_OPS - u32::from(ran);
        assert_eq!(f.ops("one"), left, "{outcome}");

        let card = f.card("one");
        let told = yes_and_run(&f.bridge("one"), &card);
        assert_eq!(told.contains("may have run"), ran, "{outcome}: {told}");
        assert_eq!(told.contains("did not run"), !ran, "{outcome}: {told}");
    }
}

/// After Stop nothing starts the helper again: each refusal names the stop, and none says that the helper is offline,
/// which is what a request hears that got as far as the launch.
#[test]
fn nothing_reaches_for_the_helper_after_stop_all() {
    let f = Fixture::new("stop-all");
    f.lease("one");
    let card = raise_send(&f.sessions, "one", APP).unwrap();
    let Ok(super::super::hands::Claimed::Run(run)) = say_yes(&f.sessions, &card) else {
        panic!("a Step's Yes runs it");
    };
    f.owner(HandsReq::KillSwitch { reason: None }).unwrap();
    let told = hands::verbs::run_approved(
        &run.home,
        run.open,
        &run.summary,
        &run.app,
        &f.bridge("one"),
    )
    .line;
    assert!(told.contains("step_superseded"), "{told}");

    let event = json!({
        "summary": "Dentist", "startTime": "2026-11-20T10:00:00", "endTime": "2026-11-20T11:00:00"
    });
    let staged = hands::stage_effect_only(&f.home.0, "calendar_create", &event, 10_000).unwrap();
    let execute = hands::execute_staged_effect(
        &f.home.0,
        &staged.effect_id,
        "calendar_create",
        &event,
        &staged.binding_hash,
        1,
        10_001,
        Duration::from_millis(50),
    );
    let windows = HandVerb::Windows { app: APP.into() };
    let verb = |verb| HandsReq::Verb {
        target: None,
        snapshot_id: None,
        verb,
    };
    let refused = [
        ("staged effect", execute.map(drop)),
        (
            "bridge execute",
            f.owner(HandsReq::BridgeExecute {
                effect_id: staged.effect_id.clone(),
                op: "calendar_create".into(),
                args: event.clone(),
            })
            .map(drop),
        ),
        (
            "calendar list",
            f.owner(HandsReq::CalendarList {
                from: Some("2026-11-20T00:00:00Z".into()),
                to: Some("2026-11-21T00:00:00Z".into()),
                calendar: None,
            })
            .map(drop),
        ),
        ("apps", f.owner(verb(HandVerb::Apps)).map(drop)),
        ("windows", f.owner(verb(windows)).map(drop)),
    ];
    for (what, reply) in refused {
        let e = reply.expect_err(what);
        assert!(e.contains("hands_stopped"), "{what}: {e}");
    }
}

/// The stop of one chat and one app is as visible as a stop of everything, and a Yes on a new lease ends it.
#[test]
fn a_single_revoke_shows_in_the_pane_and_resume_or_a_yes_clears_it() {
    use hands::latch;
    let f = Fixture::new("single-revoke");
    let revoke = || {
        let lease_id = Some(f.lease("one"));
        f.owner(HandsReq::LeaseRevoke {
            lease_id,
            session_id: None,
            bundle_id: None,
        })
        .unwrap();
        lease::for_home(&f.home.0).set_kill_switch_ready(true);
    };
    let covered = || latch::covers(&f.home.0, "one", APP);
    assert!(!f.pane_says_stopped());
    revoke();
    assert!(covered() && f.pane_says_stopped());
    f.owner(HandsReq::Resume).unwrap();
    assert!(!covered() && !f.pane_says_stopped());

    let yes = || say_yes(&f.sessions, &f.ask_lease("one", APP)).map(drop);
    revoke();
    yes().unwrap();
    assert!(!covered(), "the owner's Yes ends the single stops");
    assert!(!f.pane_says_stopped());

    latch::set(&f.home.0, &[latch::LatchScope::All]).unwrap();
    yes().unwrap();
    assert!(latch::all_stopped(&f.home.0), "a stop of everything stays");

    // An app that is off the list has nothing left to stop.
    f.owner(HandsReq::Resume).unwrap();
    latch::set(&f.home.0, &[latch::LatchScope::App(APP.into())]).unwrap();
    let bundle_id = APP.to_uppercase();
    f.owner(HandsReq::AppRevoke { bundle_id }).unwrap();
    assert!(!f.pane_says_stopped());
}

/// A new lease is not added to an older one: the op its open card held and the card itself go at once.
#[test]
fn a_new_lease_ends_the_card_of_the_lease_it_replaces() {
    let f = Fixture::new("replaced-lease");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = f.card("one");
    let before = steer::stamp(&f.home.0, "one");
    say_yes(&f.sessions, &f.ask_lease("one", APP)).unwrap();
    assert!(!f.has_card(&card), "the old lease's card is closed");
    assert!(!steer::current(&f.home.0, "one", &before));
    assert_eq!(f.ops("one"), lease::LEASE_OPS);

    let second = lease::for_home(&f.home.0).list(Some("one"), queue::now_ms());
    let lease_id = Some(second[0].lease_id.clone());
    f.owner(HandsReq::LeaseRevoke {
        lease_id,
        session_id: None,
        bundle_id: None,
    })
    .unwrap();
    lease::for_home(&f.home.0).set_kill_switch_ready(true);
    f.refused_yes(&card);
    assert_eq!(helper.acts(), 0);
}

/// The helper went away with the Steps its cards showed: the cards close, and their sessions hear it.
#[test]
fn a_card_whose_step_is_gone_closes_at_the_next_tick() {
    let f = Fixture::new("dead-card");
    f.lease("one");
    let dead = raise_send(&f.sessions, "one", APP).unwrap();
    step::revoke_all(&f.home.0);
    lease::for_home(&f.home.0).revoke(None);
    f.lease("two");
    let live = raise_send(&f.sessions, "two", APP).unwrap();
    super::super::hands::expire_cards(&mut lock(&f.sessions), queue::now_ms());
    assert!(!f.has_card(&dead) && f.has_card(&live));
}

/// What moves a session on, at every door a message comes through. Only the owner's own words lift their stop.
#[test]
fn every_message_to_a_session_starts_a_new_epoch_and_only_the_owner_lifts_a_stop() {
    /// Stops the session, lets `deliver` bring the message, and looks at what it did.
    fn after_stop(what: &str, home: &Path, id: &str, lifts: bool, deliver: impl FnOnce()) {
        steer::advance(home, id, Steer::OwnerStop);
        let before = steer::stamp(home, id);
        deliver();
        assert!(!steer::current(home, id, &before), "{what}: the same epoch");
        snapped(home, id, "probe");
        let held = steer::check_act(home, id, APP, "probe").is_err();
        assert_eq!(held, !lifts, "{what}: stopped is {held}");
    }
    fake_agents();

    // An ACP agent takes any words as one whole prompt, with or without an Enter.
    let home = scratch("steer-acp");
    let mut core = Sessions::open(&home).unwrap();
    let project = fs::canonicalize(&home).unwrap();
    let (id, _) = next_switch_tests::start_fake_acp(&home, &project, &mut core, &[]);
    let send_text = |composer| {
        Request::Chat(ChatReq::SendText {
            id: id.clone(),
            text: "say:go on".into(),
            seen: vec![],
            composer,
            unheard: false,
        })
    };
    let typed = Request::Session(SessionReq::AgentSend {
        id: id.clone(),
        text: "say:go on".into(),
    });
    for (what, request) in [
        ("acp send-text", send_text(false)),
        ("acp composer", send_text(true)),
        ("acp agent-send", typed),
    ] {
        after_stop(what, &home, &id, true, || {
            drop(core.handle(request).unwrap())
        });
    }
    let _ = core.handle(Request::Stop);

    // The choice of an async question is the next prompt.
    let first = codex_working("Ask Codex to do anything");
    let mut f = flood_script(
        "steer-question",
        first.as_bytes(),
        "cat > got <&0 &\ncat burst\n",
    );
    wait_end(&f, first.len());
    let (home, id) = (f.home.to_path_buf(), f.id.clone());
    after_stop("question", &home, &id, true, || {
        answer_async_beta(&mut f, None);
    });

    // A hand-off back to a session that still runs.
    let (registry, home, from) = handoff_core("steer-handoff");
    in_full_access(&mut registry.lock().unwrap(), &[&from]);
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "take it",
        (None, None),
    );
    let Ok(Reply::Switched { session, .. }) = reply else {
        panic!("{reply:?}");
    };
    after_stop("handoff", &home, &from, true, || {
        let back = handoff_send(
            &registry,
            None,
            &session.id,
            AgentKind::Claude,
            None,
            "back",
            (None, None),
        );
        let Ok(Reply::Switched { session, .. }) = back else {
            panic!("{back:?}");
        };
        assert_eq!(session.id, from);
    });
    end_handoff(registry, home);

    // Another agent's words, keys and steer.
    let f = Fixture::new("steer-agents");
    let id = live(&f);
    let peer = crate::grants::Caller {
        id: "peer".into(),
        project: f.home.0.canonicalize().unwrap(),
    };
    let text = || "do this first".to_string();
    let by_peer = [
        Request::Session(SessionReq::AgentSend {
            id: id.clone(),
            text: text(),
        }),
        Request::Session(SessionReq::AgentPrompt {
            id: id.clone(),
            text: text(),
        }),
        Request::Chat(ChatReq::SteerNow {
            id: id.clone(),
            text: text(),
            seen: vec![],
        }),
        Request::Chat(ChatReq::SendText {
            id: id.clone(),
            text: text(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
        Request::Session(SessionReq::AgentKeys {
            id: id.clone(),
            keys: vec!["down".into()],
        }),
    ];
    for request in by_peer {
        let what = format!("{request:?}");
        after_stop(&what, &f.home.0, &id, false, || {
            let reply = lock(&f.sessions).handle_agent(&peer, request);
            assert!(reply.is_ok(), "{reply:?}");
        });
    }
    end(&f);
}

#[path = "hands_gate_tests.rs"]
mod gate; // what the helper gets once a stop, a revoke or the end of a lease holds
