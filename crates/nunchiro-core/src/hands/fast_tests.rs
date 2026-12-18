use super::*;
use crate::sessions::{Sessions, hands::tests::*};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::{BatchStatus::*, BatchStep, HighlightCue};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

const APP: &str = "com.apple.TextEdit";
const SID: &str = "chat";
fn fixture(profile: HandsProfile) -> (TempHome, LiveQueueBridge) {
    let home = TempHome::new("fast");
    allow_apps(&home.0);
    if profile != HandsProfile::Careful {
        authority::tests::set(&home.0, APP, profile);
    }
    let bridge = LiveQueueBridge {
        sessions: Arc::new(Mutex::new(Sessions::open(&home.0).unwrap())),
        caller_key: SID.into(),
    };
    lease::for_home(&home.0)
        .replace(
            SID,
            APP,
            "APPLE",
            &lease::Terms {
                profile,
                read_text: true,
                ..Default::default()
            },
            crate::queue::now_ms(),
        )
        .unwrap();
    snapped(&home.0, SID, "snap");
    (home, bridge)
}
fn batch() -> HandsReq {
    HandsReq::Batch {
        bundle_id: APP.into(),
        snapshot_id: "snap".into(),
        session_id: None,
        max_steps: None,
        steps: (1..=3).map(|index| BatchStep::Press { index }).collect(),
    }
}
fn highlight() -> HandsReq {
    highlight_with(HighlightCue::ClickHere)
}
fn highlight_with(cue: HighlightCue) -> HandsReq {
    HandsReq::Verb {
        target: Some(APP.into()),
        snapshot_id: Some("snap".into()),
        verb: HandVerb::Highlight { index: 1, cue },
    }
}
#[test]
fn careful_and_preview_door() {
    let (home, bridge) = fixture(HandsProfile::Careful);
    let agent = agent_caller(SID, true);
    assert!(
        handle_request(&home.0, &agent, batch(), &bridge)
            .unwrap_err()
            .contains("Careful")
    );
    for who in [
        agent,
        owner_caller(),
        HandsCaller {
            owner_window: true,
            ..owner_caller()
        },
    ] {
        assert!(
            handle_request(
                &home.0,
                &who,
                HandsReq::StepPreview {
                    card_id: "missing".into(),
                    show: true
                },
                &bridge
            )
            .is_err()
        );
    }
}

fn probe(case: &str, req: HandsReq) -> (Result<HandsReply, String>, usize) {
    let (home, bridge) = fixture(HandsProfile::Smooth);
    let path = &home.0;
    if case == "last" {
        let mgr = lease::for_home(path);
        let now = crate::queue::now_ms();
        for _ in 1..mgr.check_active(SID, APP, "APPLE", now).unwrap().ops_left {
            let hold = mgr.reserve_op(SID, APP, "APPLE", now).unwrap();
            assert!(!mgr.settle_op(hold, lease::OpEnd::Ran));
        }
    }
    let b = broker::for_home(path);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let helper = scope.spawn(|| fake_helper(path, case, &b, &done));
        assert!(b.wait_until_attached(Duration::from_secs(2)));
        let result = handle_request(path, &agent_caller(SID, true), req, &bridge);
        done.store(true, Ordering::Release);
        (result, helper.join().unwrap())
    })
}
#[test]
fn batch_refuses_drift_and_non_safe_before_second_run() {
    for case in [
        "send", "pay", "delete", "title", "origin", "sheet", "epoch", "stop", "takeover",
        "revision", "revoke", "stale", "latch", "taint", "trip",
    ] {
        let (r, n) = probe(case, batch());
        assert_eq!(n, 1, "{case}: {r:?}");
        assert!(
            matches!(&r,Ok(HandsReply::Batch{steps,stop_reason:Some(_),..}) if steps==&[Executed,Stopped,NotRun]),
            "{case}: {r:?}"
        );
    }
}
#[test]
fn batch_no_retry_or_continuation() {
    for (case, status) in [
        ("unsure", MayHaveRun),
        ("flag", MayHaveRun),
        ("esc", Stopped),
    ] {
        let (r, n) = probe(case, batch());
        assert_eq!(n, 1);
        assert!(matches!(r.unwrap(),HandsReply::Batch{steps,..} if steps==[status,NotRun,NotRun]));
    }
}
#[test]
fn batch_compact_result() {
    let (r, n) = probe("ok", batch());
    assert_eq!(n, 3, "{r:?}");
    let HandsReply::Batch {
        snapshot: Some(data),
        steps,
        ..
    } = r.unwrap()
    else {
        panic!()
    };
    assert_eq!(steps, vec![Executed; 3]);
    assert_eq!(data["snapshot_id"], "new");
    assert!(data["tree"].is_null() && data["png_b64"].is_null());
}
#[test]
fn guide_only_safe_without_badge() {
    for case in ["send", "pay", "delete", "secret", "taint"] {
        let (r, n) = probe(case, highlight());
        assert_eq!(n, 0);
        assert!(r.unwrap_err().contains("guide_not_allowed"));
    }
    let (r, n) = probe("ok", highlight());
    assert_eq!(n, 1, "{r:?}");
    assert!(r.is_ok());
}

fn fake_helper(path: &Path, case: &str, b: &broker::Broker, done: &AtomicBool) -> usize {
    let mut acts = 0;
    while !done.load(Ordering::Acquire) {
        let Some(j) = b.next_with_protocol(None, vec![], Some(9), Duration::from_millis(20)) else {
            continue;
        };
        if j.op != "hands_verb" {
            continue;
        }
        let args = j.args;
        let mut data = json!({"ok":true});
        if args["verb"]["verb"] == "snapshot" {
            data = json!({"snapshot_id":"new","elements":[{"role":"AXButton","index":1,"title":"Next"}],"png_b64":"hidden","tree":{"text":"hidden"}});
        } else if args["precheck"] == true {
            assert!(args.get("badge").is_none());
            let typing = args["verb"]["cue"] == "type_here";
            let role = if !typing {
                "AXButton"
            } else if case == "area" {
                "AXTextArea"
            } else {
                "AXTextField"
            };
            let mut title = if typing { "Draft" } else { "Show more" };
            if acts > 0 || args["verb"]["verb"] == "highlight" {
                match case {
                    "trip" => trip(path),
                    "epoch" => {
                        steer::advance(path, SID, steer::Steer::OwnerPrompt);
                    }
                    "stop" => {
                        steer::advance(path, SID, steer::Steer::OwnerStop);
                    }
                    "takeover" => {
                        steer::advance(path, SID, steer::Steer::Takeover);
                    }
                    "revoke" => {
                        lease::for_home(path).revoke(None);
                    }
                    "latch" => latch::set(path, &[latch::LatchScope::All]).unwrap(),
                    "taint" => {
                        let pid = std::process::id() as i32;
                        let (start_sec, start_usec) = broker::process_start_stamp(pid).unwrap();
                        taint::add(
                            path,
                            taint::Lock {
                                bundle_id: APP.into(),
                                team_id: "APPLE".into(),
                                pid,
                                start_sec,
                                start_usec,
                                created_at_ms: 1,
                                form: None,
                            },
                        )
                        .unwrap();
                    }
                    "revision" => authority::tests::set(path, APP, HandsProfile::Careful),
                    "send" => title = "Send",
                    "delete" => title = "Delete",
                    "pay" => title = "Buy Now $49.99",
                    _ => {}
                }
            }
            data = json!({
                "inspect":true,"role":role, "subrole":if case=="password" {"AXPasswordField"} else {""}, "title":title,"label":title,
                "identifier":"btn","frame_hash":"abcd","pay_context":case=="payment","truncated":case=="partial",
                "window_title":if acts>0&&case=="title"{"Other"}else{"Draft"},
                "origin":{"outer":if acts>0&&case=="origin"{"https://else.test"}else{"https://app.test"}},
                "dialog":acts>0&&case=="sheet","secure_field":case=="secret",
                "witness_hash":format!("{acts:064x}")
            });
            if acts > 0 && case == "stale" {
                data = json!({"handoff":true,"reason":"ref_stale"});
            }
        } else {
            assert_eq!(args["expected_witness_hash"], json!(format!("{acts:064x}")));
            if args["verb"]["verb"] == "highlight" {
                assert!(args.get("badge").is_none());
            } else {
                assert_eq!(args["badge"], "run");
            }
            if case == "revoked_during_guide" {
                lease::for_home(path).revoke(None);
            }
            acts += 1;
            if case == "unsure" {
                data = json!({"handoff":true,"reason":"may_have_run"});
            }
            if case == "flag" {
                data = json!({"handoff":true,"may_have_run":true,"ax_error":-25205});
            }
            if case == "esc" {
                data = json!({"handoff":true,"reason":"step_superseded"});
            }
        }
        let _ = b.done(j.id, Ok(data));
    }

    acts
}
#[test]
fn idle_disarm_waits_for_guide_and_ignores_late_hide() {
    let (home, bridge) = fixture(HandsProfile::Smooth);
    let mgr = lease::for_home(&home.0);
    mgr.revoke(None);
    mgr.set_kill_switch_ready(true);
    let (first, _) = mgr.start_guide(None, 0);
    let (next, old) = mgr.start_guide(Some("open"), 0);
    assert_eq!(old, Some(first));
    assert!(!mgr.guide_active(next, 1));
    guide::finish(&home.0, first);
    lease::disarm_if_idle(&home.0);
    assert!(mgr.is_kill_switch_ready());
    let hidden: HandsReq =
        serde_json::from_value(json!({"op":"hands_guide_hidden","guide_id":next})).unwrap();
    assert!(handle_request(&home.0, &agent_caller(SID, true), hidden.clone(), &bridge).is_err());
    assert!(mgr.is_kill_switch_ready());
    handle_request(&home.0, &verified_helper_caller(), hidden, &bridge).unwrap();
    assert!(!mgr.is_kill_switch_ready());
}

fn trip(home: &Path) {
    let mgr = lease::for_home(home);
    for _ in 0..3 {
        mgr.strike(SID, "handoff", crate::queue::now_ms());
    }
    assert!(mgr.tripped(SID));
}

#[test]
fn tripped_session_cannot_batch_under_a_new_smooth_lease() {
    let (home, bridge) = fixture(HandsProfile::Smooth);
    trip(&home.0);
    let mgr = lease::for_home(&home.0);
    let (view, _) = mgr
        .replace(
            SID,
            APP,
            "APPLE",
            &lease::Terms {
                profile: HandsProfile::Smooth,
                ..Default::default()
            },
            crate::queue::now_ms(),
        )
        .unwrap();
    assert!(mgr.tripped(SID));
    assert_eq!(view.profile, HandsProfile::Smooth);
    let why = handle_request(&home.0, &agent_caller(SID, true), batch(), &bridge).unwrap_err();
    assert!(why.contains("Careful does not allow batches"), "{why}");
}

#[test]
fn type_here_only_guides_plain_editable_fields() {
    for case in [
        "field", "area", "secret", "password", "payment", "pay", "send", "partial", "taint",
    ] {
        let (reply, n) = probe(case, highlight_with(HighlightCue::TypeHere));
        if matches!(case, "field" | "area") {
            assert!(reply.is_ok() && n == 1, "{case}: {reply:?}");
        } else {
            assert_eq!(n, 0, "{case}");
            assert!(reply.unwrap_err().contains("guide_not_allowed"), "{case}");
        }
    }
}

#[test]
fn final_highlight_survives_spending_but_not_revocation() {
    let (reply, n) = probe("last", highlight());
    assert!(reply.is_ok() && n == 1, "{reply:?}");
    let (reply, n) = probe("revoked_during_guide", highlight());
    assert_eq!(n, 1);
    assert!(reply.unwrap_err().contains("guide_not_allowed"));
}

#[test]
fn owner_preview_reconnects_and_disarms_on_abort() {
    let (home, bridge) = fixture(HandsProfile::Smooth);
    let path = &home.0;
    let mgr = lease::for_home(path);
    mgr.revoke(None);
    let witness = step::LiveElementWitness {
        guide_window: Some(1),
        guide_pid: Some(2),
        pid_start_stamp: "3.4".into(),
        element_ring: witness::ElementRing::from_json(
            &json!({"x":1,"y":1,"w":10,"h":10,"window_w":100,"window_h":100}),
        ),
        ..Default::default()
    };
    let card = bridge
        .ask_hands_card(step::build_pay_handoff_card(
            SID, APP, "APPLE", &witness, "Pay",
        ))
        .unwrap();
    guide::remember(path, &card, SID, APP, &witness, &steer::stamp(path, SID));
    let owner = HandsCaller {
        owner_window: true,
        ..owner_caller()
    };
    let preview = |show| {
        handle_request(
            path,
            &owner,
            HandsReq::StepPreview {
                card_id: card.clone(),
                show,
            },
            &bridge,
        )
    };
    let b = broker::for_home(path);
    b.next_with_protocol(None, vec![], Some(9), Duration::ZERO);
    b.kill_switch_abort(true);
    assert!(b.helper_disconnected_since_attach());
    // Reconnect after the disconnect refresh, before the arm request.
    let reconnect = path.clone();
    lease::TEST_AFTER_ARM_PRECHECK.with(|hook| {
        hook.replace(Some(Box::new(move || {
            lease::refresh_kill_switch_from_broker(&reconnect);
            broker::for_home(&reconnect).next_with_protocol(None, vec![], Some(9), Duration::ZERO);
        })))
    });
    for abort in [false, true] {
        let result = std::thread::scope(|scope| {
            let helper = scope.spawn(|| {
                while b.wait_for_queued_job_for_test(1, Duration::from_secs(2)) {
                    let Some(job) = b.next_with_protocol(None, vec![], Some(9), Duration::ZERO)
                    else {
                        continue;
                    };
                    match job.op.as_str() {
                        "kill_switch_arm" => {
                            b.done(job.id, Ok(json!({"armed":true}))).unwrap();
                        }
                        "guide_preview" => {
                            if abort {
                                assert!(mgr.end_guide(job.args["guide_id"].as_u64().unwrap()));
                            }
                            b.done(job.id, Ok(json!({"ok": !abort}))).unwrap();
                            return true;
                        }
                        _ => {}
                    }
                }
                false
            });
            let result = preview(true);
            assert!(
                helper.join().unwrap(),
                "preview never reached the helper: {result:?}"
            );
            result
        });
        lease::TEST_AFTER_ARM_PRECHECK.with(|hook| hook.take());
        if abort {
            assert!(result.is_err());
        } else {
            result.unwrap();
            assert!(mgr.is_kill_switch_ready());
            preview(false).unwrap();
        }
        assert!(!mgr.is_kill_switch_ready());
    }
}

#[test]
fn timed_out_owner_preview_has_no_late_session_reply() {
    let (home, _) = fixture(HandsProfile::Smooth);
    let b = broker::for_home(&home.0);
    let ticket = b.app_ticket(APP);
    let job = std::thread::scope(|scope| {
        let helper = scope.spawn(|| {
            b.next_with_protocol(None, vec![], Some(9), Duration::from_secs(2))
                .unwrap()
        });
        assert!(b.wait_until_attached(Duration::from_secs(2)));
        b.run_picture(
            "guide_preview",
            &ticket,
            json!({"caller_key":SID,"steering_epoch":1}),
            &gate::Authority::Owner,
            Duration::from_millis(100),
        )
        .unwrap_err();
        helper.join().unwrap()
    });
    assert_eq!(job.op, "guide_preview");
    assert!(!matches!(
        b.done(job.id, Ok(json!({"ok":true}))),
        Ok(Some(_))
    ));
}
