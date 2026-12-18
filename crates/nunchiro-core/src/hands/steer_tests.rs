//! The steering epoch, the stop fence and Takeover, and what a new epoch does to the helper's queue.
use super::*;
use crate::hands::{HandsCaller, broker, verbs};
use nunchiro_wire::HandVerb;
use serde_json::{Value, json};
use std::time::Duration;

const APP: &str = "com.apple.TextEdit";

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nch-steer-{tag}-{}",
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh(home: &Path, sid: &str, snapshot: &str) {
    note_snapshot(home, sid, snapshot, &stamp(home, sid));
}

#[test]
fn a_snapshot_holds_only_in_its_own_epoch() {
    let home = Home::new("epoch");
    let home = home.0.as_path();
    assert_eq!(check_act(home, "a", APP, "s1"), Err(STALE), "unknown");
    fresh(home, "a", "s1");
    assert_eq!(check_act(home, "a", APP, "s1"), Ok(()));
    assert_eq!(
        check_act(home, "b", APP, "s1"),
        Err(STALE),
        "another session's"
    );

    // The helper was still reading when the owner's message came: what it read belongs to before the message.
    let asked = stamp(home, "a");
    advance(home, "a", Steer::OwnerPrompt);
    note_snapshot(home, "a", "s2", &asked);
    assert_eq!(check_act(home, "a", APP, "s1"), Err(STALE));
    assert_eq!(check_act(home, "a", APP, "s2"), Err(STALE));
    fresh(home, "a", "s3");
    assert_eq!(check_act(home, "a", APP, "s3"), Ok(()));
}

#[test]
fn stop_esc_and_takeover_hold_the_session_until_it_is_spoken_to() {
    let home = Home::new("fence");
    let home = home.0.as_path();
    for lifts in [Steer::OwnerPrompt, Steer::HandBack] {
        advance(home, "a", Steer::OwnerStop);
        // Text typed without an Enter, another process and the owner's own schedule are not the owner speaking.
        for silent in [Steer::Moved, Steer::Schedule] {
            advance(home, "a", silent);
            fresh(home, "a", "after-stop");
            assert_eq!(
                check_act(home, "a", APP, "after-stop"),
                Err(STOPPED),
                "{silent:?}"
            );
        }
        advance(home, "a", lifts);
        fresh(home, "a", "after-words");
        assert_eq!(check_act(home, "a", APP, "after-words"), Ok(()));
    }
    stamp(home, "b");
    stop_all(home);
    for sid in ["a", "b"] {
        fresh(home, sid, "x");
        assert_eq!(check_act(home, sid, APP, "x"), Err(STOPPED));
    }
}

fn place() -> VerifiedPlace {
    VerifiedPlace {
        app_name: "TextEdit".into(),
        bundle_id: APP.into(),
        team_id: "APPLE".into(),
        signer: None,
        web: None,
    }
}

#[test]
fn takeover_blocks_looking_and_acting_and_ends_after_30_minutes() {
    let home = Home::new("takeover");
    let home = home.0.as_path();
    fresh(home, "a", "s1");
    take_over(home, "a", place(), 1_000);
    assert_eq!(check_read(home, "COM.APPLE.TEXTEDIT"), Err(IN_CONTROL));
    assert_eq!(check_read(home, "com.apple.Preview"), Ok(()));
    assert_eq!(check_act(home, "b", APP, "s1"), Err(IN_CONTROL), "any chat");

    assert!(hand_back(home, "a", APP));
    assert!(!hand_back(home, "a", APP), "there is none now");
    assert_eq!(check_act(home, "a", APP, "s1"), Err(STALE));
    fresh(home, "a", "s2");
    assert_eq!(check_act(home, "a", APP, "s2"), Ok(()));

    take_over(home, "a", place(), 1_000);
    take_over(home, "a", place(), 61_000);
    assert!(expire_takeovers(home, 1_000 + TAKEOVER_MS).is_empty());
    assert_eq!(
        expire_takeovers(home, 61_000 + TAKEOVER_MS),
        [("a".to_string(), APP.to_string())]
    );
    assert_eq!(check_read(home, APP), Ok(()));
    fresh(home, "a", "s3");
    assert_eq!(
        check_act(home, "a", APP, "s3"),
        Err(STOPPED),
        "nobody spoke to the session yet"
    );
}

#[test]
fn another_agent_process_and_a_reopened_id_start_new_epochs() {
    let home = Home::new("process");
    let home = home.0.as_path();
    seen(home, "a", "41:7");
    let first = stamp(home, "a");
    seen(home, "a", "41:7");
    assert!(current(home, "a", &first));
    seen(home, "a", "42:9");
    assert!(!current(home, "a", &first));
    assert!(stamp(home, "a").epoch > first.epoch);

    let last = stamp(home, "a").epoch;
    forget(home, "a", 1);
    assert!(stamp(home, "a").epoch > last, "no number is used twice");
}

fn verb_args(sid: &str, epoch: u64, verb: &HandVerb, precheck: bool) -> Value {
    let mut args = json!({ "caller_key": sid, "steering_epoch": epoch, "verb": verb });
    if precheck {
        args["precheck"] = json!(true);
    }
    args
}

fn app(b: &broker::Broker) -> broker::AppTicket {
    b.app_ticket("com.example.app")
}

fn attach(b: &broker::Broker) {
    b.next_with_protocol(
        None,
        vec![],
        Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
        Duration::from_millis(1),
    );
}

/// The message comes while the session's press waits for the helper: it ends as "nothing ran", another session's press
/// stays, and the helper hears of the new epoch on its control line, for a press it already has.
#[test]
fn a_message_ends_the_sessions_waiting_press_and_no_other() {
    let home = Home::new("abort");
    let home = home.0.as_path();
    let b = broker::for_home(home);
    attach(&b);
    let old = stamp(home, "a").epoch;
    let press = HandVerb::Press { index: 1 };
    let wait = Duration::from_secs(5);
    std::thread::scope(|s| {
        let mine = s.spawn(|| b.run_verb(&app(&b), verb_args("a", old, &press, false), 3, wait));
        assert!(b.wait_for_queued_job_for_test(1, wait));
        let other = s.spawn(|| b.run_verb(&app(&b), verb_args("b", old, &press, false), 3, wait));
        assert!(b.wait_for_queued_job_for_test(2, wait));

        advance(home, "a", Steer::OwnerPrompt);
        assert_eq!(
            mine.join().unwrap(),
            (false, Err(broker::NOT_STARTED.into()))
        );
        let cancel = b
            .next_with_options(
                None,
                vec![],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                true,
                wait,
            )
            .unwrap();
        assert_eq!(cancel.op, "hands_cancel");
        assert_eq!(
            cancel.args,
            json!({ "caller_key": "a", "epoch": stamp(home, "a").epoch })
        );
        let job = b
            .next_with_protocol(
                None,
                vec![],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                wait,
            )
            .unwrap();
        assert_eq!(job.args["caller_key"], json!("b"));
        b.done(job.id, Ok(json!({ "ok": true }))).unwrap();
        assert_eq!(other.join().unwrap(), (true, Ok(json!({ "ok": true }))));
    });
    // A press that was decided before the message and comes late never enters the queue.
    assert_eq!(
        b.run_verb(&app(&b), verb_args("a", old, &press, false), 3, wait),
        (false, Err(broker::NOT_STARTED.into()))
    );
}

/// A secret goes into an app: what waits for the helper there never starts, what was let in before and comes late never
/// enters the queue, and another app goes on.
#[test]
fn a_closed_app_ends_what_waits_and_what_comes_late() {
    let home = Home::new("closed");
    let home = home.0.as_path();
    let b = broker::for_home(home);
    attach(&b);
    let press = HandVerb::Press { index: 1 };
    let args = || verb_args("a", 1, &press, false);
    let wait = Duration::from_secs(5);
    let (mine, other) = (app(&b), b.app_ticket("com.example.other"));
    let held = |r: (bool, Result<Value, String>)| {
        assert!(!r.0 && r.1.unwrap_err().contains("would_show_secret"));
    };
    std::thread::scope(|s| {
        let waits = s.spawn(|| b.run_verb(&mine, args(), 3, wait));
        assert!(b.wait_for_queued_job_for_test(1, wait));
        let goes_on = s.spawn(|| b.run_verb(&other, args(), 3, wait));
        assert!(b.wait_for_queued_job_for_test(2, wait));
        b.close_app("COM.example.app");
        held(waits.join().unwrap());
        held(b.run_verb(&mine, args(), 3, Duration::ZERO));
        assert!(b.if_open(&mine, || ()).is_none() && b.is_open(&other));
        let job = b
            .next_with_protocol(
                None,
                vec![],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                wait,
            )
            .unwrap();
        b.done(job.id, Ok(json!({ "ok": true }))).unwrap();
        assert_eq!(goes_on.join().unwrap(), (true, Ok(json!({ "ok": true }))));
    });
    assert!(b.is_open(&app(&b)), "what comes after it is let in anew");
}

/// The kill-switch ends a waiting press as "nothing ran"; a reply to a job of an earlier core is refused.
#[test]
fn kill_switch_cancels_queued_jobs_and_a_foreign_job_id_completes_nothing() {
    let home = Home::new("nonce");
    let home = home.0.as_path();
    let b = broker::for_home(home);
    attach(&b);
    let press = HandVerb::Press { index: 1 };
    let wait = Duration::from_secs(5);
    std::thread::scope(|s| {
        let queued = s.spawn(|| b.run_verb(&app(&b), verb_args("a", 1, &press, false), 3, wait));
        assert!(b.wait_for_queued_job_for_test(1, wait));
        assert_eq!(b.kill_switch_abort(true), (0, 1));
        let (started, res) = queued.join().unwrap();
        assert!(!started && res.unwrap_err().contains("stopped before job started"));

        attach(&b);
        let running = s.spawn(|| b.run_verb(&app(&b), verb_args("a", 1, &press, false), 3, wait));
        let job = b
            .next_with_protocol(
                None,
                vec![],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                wait,
            )
            .unwrap();
        let count = job.id & u64::from(u32::MAX);
        assert_ne!(job.id, count, "the id carries this core's own random part");
        let foreign = count | (((job.id >> 32) ^ 1) << 32);
        assert!(b.done(foreign, Ok(json!({ "ok": true }))).is_err());
        assert!(b.done(count, Ok(json!({ "ok": true }))).is_err());
        b.done(job.id, Ok(json!({ "ok": "mine" }))).unwrap();
        assert_eq!(running.join().unwrap(), (true, Ok(json!({ "ok": "mine" }))));
    });
}

/// The helper answers after the caller gave up: the caller heard a result id, and the late reply carries the same id.
#[test]
fn a_lost_reply_names_its_result_and_comes_later() {
    let home = Home::new("late");
    let b = broker::for_home(&home.0);
    attach(&b);
    let press = HandVerb::Press { index: 1 };
    std::thread::scope(|s| {
        let gone = s.spawn(|| {
            b.run_verb(
                &app(&b),
                verb_args("a", 1, &press, false),
                3,
                Duration::from_millis(80),
            )
        });
        let job = b
            .next_with_protocol(
                None,
                vec![],
                Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                Duration::from_secs(5),
            )
            .unwrap();
        let (started, told) = gone.join().unwrap();
        let told = told.unwrap_err();
        let id = format!("hr-{:x}", job.id);
        assert!(
            started && told.contains("may_have_run") && told.contains(&id),
            "{told}"
        );
        let late = b.done(job.id, Ok(json!({ "ok": true }))).unwrap().unwrap();
        assert_eq!(
            (late.caller_key.as_str(), late.result_id.as_str()),
            ("a", id.as_str())
        );
        assert!(b.done(job.id, Ok(json!({ "ok": true }))).is_err(), "once");
    });
}

/// The helper needs the last word for a session only, so a helper that is slow to ask finds a short list.
#[test]
fn waiting_control_ops_stay_few() {
    let h = Home::new("control-cap");
    let b = broker::for_home(&h.0);
    let poll = || {
        b.next_with_protocol(
            None,
            vec![],
            Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
            Duration::from_millis(1),
        )
    };
    poll();
    let mut last = 0;
    for i in 0..200 {
        b.pin_snapshot("a", &format!("snap-{i}"), &format!("card-{i}"));
        advance(&h.0, "a", Steer::OwnerPrompt);
        last = stamp(&h.0, "a").epoch;
    }
    let waiting: Vec<_> = std::iter::from_fn(poll).collect();
    assert!(waiting.len() <= 64, "{} wait", waiting.len());
    let cancels: Vec<_> = waiting.iter().filter(|j| j.op == "hands_cancel").collect();
    assert_eq!(cancels.len(), 1);
    assert_eq!(cancels[0].args["epoch"], json!(last));
}

/// A late answer says the same about an act as one in time does.
#[test]
fn a_late_write_error_may_have_run() {
    let failed = |code: i64| json!({ "handoff": true, "reason": "needs_front", "ax_error": code });
    for (reply, says) in [
        (Ok(failed(-25204)), "it may have run"),
        (Ok(failed(-25200)), "it may have run"),
        (
            Ok(json!({ "handoff": true, "reason": "may_have_run" })),
            "it may have run",
        ),
        (Err("the helper broke".to_string()), "it may have run"),
        (Ok(failed(-25206)), "it did not run"),
        (
            Ok(json!({ "handoff": true, "reason": "ref_stale" })),
            "it did not run",
        ),
        (Ok(json!({ "ok": true })), "it ran once"),
    ] {
        let late = broker::LateReply {
            caller_key: "a".into(),
            result_id: "hr-1".into(),
            result: reply,
        };
        let line = late.line();
        assert!(line.contains(says), "{line}");
    }
}

/// One list says which verbs act, for the dispatch and for a stop alike: a verb that is sent to act is one that a stop
/// ends, and a read is neither.
#[test]
fn a_verb_acts_for_the_dispatch_exactly_when_a_stop_ends_it() {
    let acting = [
        HandVerb::Press { index: 0 },
        HandVerb::SetValue {
            index: 0,
            text: "x".into(),
        },
        HandVerb::Select {
            index: 0,
            option: "x".into(),
        },
        HandVerb::Menu {
            path: vec!["File".into()],
        },
        HandVerb::Scroll { down: true },
    ];
    let reading = [
        HandVerb::Apps,
        HandVerb::Snapshot {
            window: "x".into(),
            tree: false,
        },
        HandVerb::Screenshot { window: "x".into() },
        HandVerb::Handoff { reason: "x".into() },
    ];
    let home = Home::new("acts");
    let b = broker::for_home(&home.0);
    let wait = Duration::from_secs(5);
    let ended = |verb: &HandVerb, args: Value| {
        attach(&b);
        std::thread::scope(|s| {
            let run = s.spawn(|| b.run_verb(&app(&b), args, 3, wait));
            assert!(b.wait_for_queued_job_for_test(1, wait));
            let ended = b.abort_queued_mutating_jobs() == 1;
            if !ended {
                let job = b
                    .next_with_protocol(
                        None,
                        vec![],
                        Some(crate::hands::verbs::HANDS_ACT_PROTOCOL),
                        wait,
                    )
                    .unwrap();
                b.done(job.id, Ok(json!({}))).unwrap();
            }
            let _ = run.join().unwrap();
            assert!(ended || verbs::verb_act(verb).is_none(), "{verb:?}");
            ended
        })
    };
    for verb in &acting {
        assert!(verbs::verb_act(verb).is_some(), "{verb:?}");
        assert!(ended(verb, verb_args("a", 1, verb, false)), "{verb:?}");
        assert!(
            ended(verb, verb_args("a", 1, verb, true)),
            "its check is of no use either"
        );
    }
    for verb in &reading {
        assert!(verbs::verb_act(verb).is_none(), "{verb:?}");
        assert!(!ended(verb, verb_args("a", 1, verb, false)), "{verb:?}");
    }
    // A verb this core does not know is stopped like one that acts.
    assert!(ended(
        &acting[0],
        json!({ "caller_key": "a", "steering_epoch": 1, "verb": { "verb": "teleport" } })
    ));
}

/// Only the window on this Mac takes an app over and hands it back, and only the verified helper reports its Esc.
#[test]
fn an_agent_cannot_steer_itself() {
    let home = Home::new("who");
    let home = home.0.as_path();
    struct None_;
    impl crate::hands::OutboxBridge for None_ {
        fn with_stage_tx<T>(
            &self,
            _f: impl FnOnce(&mut dyn crate::hands::OutboxStageTx) -> Result<T, String>,
        ) -> Result<T, String> {
            Err("unused".into())
        }
        fn spend_card(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("unused".into())
        }
        fn ask_hands_card(&self, _: crate::queue::OwnerAsk) -> Result<String, String> {
            Err("unused".into())
        }
        fn ask_hands_step(
            &self,
            _: crate::queue::OwnerAsk,
            _: crate::hands::step::NewStep,
        ) -> Result<String, String> {
            Err("unused".into())
        }
    }
    let agent = HandsCaller::for_session("a");
    advance(home, "a", Steer::OwnerStop);
    for req in [
        nunchiro_wire::HandsReq::HandBack {
            session_id: "a".into(),
            bundle_id: APP.into(),
        },
        nunchiro_wire::HandsReq::Takeover {
            session_id: "a".into(),
            bundle_id: APP.into(),
        },
        nunchiro_wire::HandsReq::OwnerStop {
            caller_key: "b".into(),
        },
        nunchiro_wire::HandsReq::Resume,
    ] {
        let said = format!("{req:?}");
        assert!(
            crate::hands::handle_request(home, &agent, req, &None_).is_err(),
            "{said}"
        );
    }
    fresh(home, "a", "s");
    assert_eq!(check_act(home, "a", APP, "s"), Err(STOPPED));
    assert_eq!(check_read(home, APP), Ok(()));
}
