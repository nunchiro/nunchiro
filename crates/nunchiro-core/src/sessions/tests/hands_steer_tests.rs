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

/// A helper that answers every job: a check finds the `Send` button, a snapshot gets the next id, an act works. It
/// keeps what it was told to do.
struct FakeHelper {
    acts: Arc<Mutex<Vec<Value>>>,
    controls: Arc<Mutex<Vec<(String, Value)>>>,
    title: Arc<Mutex<String>>,
    end: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FakeHelper {
    fn start(home: &Path) -> Self {
        let b = broker::for_home(home);
        let acts: Arc<Mutex<Vec<Value>>> = Arc::default();
        let controls: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let title = Arc::new(Mutex::new("Draft".to_string()));
        let end = Arc::new(AtomicBool::new(false));
        let thread = {
            let (b, acts, controls, title, end) = (
                b.clone(),
                Arc::clone(&acts),
                Arc::clone(&controls),
                title.clone(),
                end.clone(),
            );
            std::thread::spawn(move || {
                let mut snapshots = 0;
                while !end.load(Ordering::SeqCst) {
                    let wait = Duration::from_millis(20);
                    let Some(job) = b.next_with_protocol(None, vec![], Some(3), wait) else {
                        continue;
                    };
                    let verb = job.args["verb"]["verb"].as_str().unwrap_or_default();
                    let reply = if job.id == 0 {
                        lock(&controls).push((job.op, job.args));
                        continue;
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
                        json!({ "ok": true })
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
    // Esc in the app: the verified helper says so.
    hands::handle_request(
        &f.home.0,
        &verified_helper_caller(),
        HandsReq::OwnerStop {
            caller_key: "one".into(),
        },
        &f.bridge("owner"),
    )
    .unwrap();
    assert!(!f.has_card(&card));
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
    );
    assert!(told.contains("did not run"), "{told}");
    assert_eq!(helper.acts(), 0);
    assert_eq!(f.ops("one"), lease::LEASE_OPS);
}

#[test]
fn takeover_hides_the_app_until_hand_back() {
    let f = Fixture::new("takeover");
    let helper = FakeHelper::start(&f.home.0);
    f.lease("one");
    let card = f.card("one");
    let window = hands::HandsCaller {
        owner_window: true,
        peer_sig_ok: false,
        ..verified_helper_caller()
    };
    let owner = |req| hands::handle_request(&f.home.0, &window, req, &f.bridge("owner")).unwrap();
    owner(HandsReq::Takeover {
        session_id: "one".into(),
        bundle_id: APP.into(),
    });
    assert!(!f.has_card(&card));
    let shot = HandVerb::Screenshot {
        window: "Draft".into(),
    };
    for data in [
        f.look("one"),
        f.verb("one", None, shot),
        f.verb("one", Some("snap-1"), HandVerb::Scroll { down: true }),
    ] {
        assert_eq!(data["reason"], json!("owner_in_control"), "{data}");
        assert!(data.get("elements").is_none());
    }
    owner(HandsReq::HandBack {
        session_id: "one".into(),
        bundle_id: APP.into(),
    });
    let seen = f.look("one");
    let id = seen["snapshot_id"].as_str().unwrap();
    f.verb("one", Some(id), HandVerb::Scroll { down: true });
    assert_eq!(helper.acts(), 1);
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
    lock(&f.sessions).scheduled_run(&id, "nightly");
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
