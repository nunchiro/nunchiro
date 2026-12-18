//! The rules that hold after the owner stops, revokes or restarts: nothing that was on its way gets through, a stop is
//! said to be saved only when it is, and a budget that is gone stays gone.
use super::*;
use nunchiro_safety::hands_budget;
use nunchiro_vocab::HandsProfile;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Esc, or Pause in the menu bar, as the helper reports it for the chat, with the core's answer.
fn owner_stop(home: &Path, reg: &Registry, caller_key: String) -> Result<HandsReply, String> {
    let caller = HandsCaller {
        owner: true,
        owner_window: false,
        under_holder: false,
        core_under_holder: false,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: true,
        peer_sig_err: None,
        peer_pid: None,
    };
    let outbox = RegistryOutbox {
        sessions: reg,
        caller_key: "owner".into(),
    };
    crate::hands::handle_request(home, &caller, HandsReq::OwnerStop { caller_key }, &outbox)
}

fn auto_terms(bot: &str, profile: HandsProfile, app: &str) -> lease::Terms {
    lease::Terms {
        profile,
        read_text: false,
        auto: true,
        bot: Some(bot.into()),
        who: Some("Mira".into()),
        app_name: app.into(),
    }
}

/// The helper starts again without its hotkey, as after its exit, and the core hears it.
fn helper_restarts(core: &Core) {
    lease::for_home(&core.home).handle_passive_unarmed_poll();
}

#[test]
fn a_queued_read_after_stop_fails() {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.allow(NOTES, "APPLE", false);
    core.chat("a", json!({}));
    core.chat("b", json!({}));
    core.yes(&core.card("a", NOTES), false).unwrap();
    core.yes(&core.card("b", CALC), true).unwrap();
    core.button("Back");
    let b_read: Arc<Mutex<Option<Result<Value, String>>>> = Arc::default();
    let (reg, home, a, b) = (
        core.reg.clone(),
        core.home.clone(),
        core.id("a"),
        core.id("b"),
    );
    let (got, once) = (b_read.clone(), std::sync::atomic::AtomicBool::new(false));
    // A's read is with the helper. B's read waits behind it when the owner presses Esc for A.
    *core.helper.hook.lock().unwrap() = Some(Box::new(move |op| {
        if op != "hands_verb" || once.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let (reg2, home2, got) = (reg.clone(), home.clone(), got.clone());
        std::thread::spawn(move || {
            let verb = json!({ "verb": "snapshot", "window": "main", "tree": false });
            let read = json!({ "op": "hands_verb", "target": CALC, "verb": verb });
            let reply = super::door_tests::line_to(&reg2, &home2, "token-of-b", read);
            *got.lock().unwrap() = Some(reply);
        });
        let broker = crate::hands::broker::for_home(&home);
        let b_waits = || {
            let queued = broker.queued_for_test();
            queued
                .iter()
                .any(|j| j.op == "hands_verb" && j.args["caller_key"] == b.as_str())
        };
        wait_for("B's read in the queue", b_waits);
        owner_stop(&home, &reg, a.clone()).unwrap();
    }));
    let _ = core.snapshot("a", NOTES);
    wait_for("B's answer", || b_read.lock().unwrap().is_some());
    let reply = b_read.lock().unwrap().take().unwrap();
    let text = format!("{reply:?}");
    assert!(reply.is_err(), "B's read got through the stop: {text}");
    assert!(!text.contains(CANARY), "{text}");
    assert!(
        core.leases("b").is_empty(),
        "the stop ends the leases of every chat"
    );
}

#[test]
fn a_stop_that_was_not_saved_is_an_error_and_stops_everything() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let mode = |m| std::fs::set_permissions(&core.home, std::fs::Permissions::from_mode(m));
    mode(0o555).unwrap();
    let stop = owner_stop(&core.home, &core.reg, core.id("seat"));
    let shut = || {
        matches!(
            crate::hands::latch::standing(&core.home),
            crate::hands::latch::Standing::Shut(_)
        )
    };
    let all = shut();
    mode(0o755).unwrap();
    let err = stop.expect_err("a stop that is not on disk was told as saved");
    assert!(err.contains("not saved"), "{err}");
    assert!(all, "while the stop is not on disk, nothing of Hands runs");
    assert!(core.leases("seat").is_empty());
    // The disk takes it again at the next look after the wait: the chat's own stop is saved, and only it stays.
    std::thread::sleep(crate::hands::latch::RETRY + Duration::from_millis(50));
    assert!(!shut());
    assert!(!crate::hands::latch::all_stopped(&core.home));
    assert!(crate::hands::latch::covers(
        &core.home,
        &core.id("seat"),
        CALC
    ));
    let on_disk = std::fs::read_to_string(core.home.join(crate::hands::latch::LATCH_FILE));
    assert!(on_disk.unwrap().contains(&core.id("seat")));
}

#[test]
fn an_older_helper_is_not_eligible() {
    let home = std::env::temp_dir().join(format!("hs-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let broker = crate::hands::broker::for_home(&home);
    let end = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // The helper of the build before: it knows every job, but not that Pause and Esc end it.
    let helper = {
        let (b, end) = (broker.clone(), end.clone());
        std::thread::spawn(move || {
            while !end.load(std::sync::atomic::Ordering::SeqCst) {
                let job = b.next_with_protocol(None, vec![], Some(6), Duration::from_millis(20));
                if let Some(job) = job.filter(|j| j.id != 0) {
                    b.done(job.id, Ok(json!({ "armed": true }))).unwrap();
                }
            }
        })
    };
    assert!(broker.wait_until_attached(Duration::from_secs(5)));
    let armed = lease::ensure_kill_switch_armed(&home, &crate::hands::gate::Authority::Owner);
    end.store(true, std::sync::atomic::Ordering::SeqCst);
    helper.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
    assert!(armed.is_err(), "a v6 helper was armed: {armed:?}");
    assert!(!lease::for_home(&home).is_kill_switch_ready());
}

#[test]
fn a_row_that_no_longer_resolves_is_never_a_silent_success() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let row = core.leases("seat")[0].clone();
    // Before the owner's click reaches the core, the bot is done with the app and starts in it again.
    core.done("seat");
    started(core.use_app("seat", CALC));
    let stale = json!({ "op": "hands_lease_revoke", "lease_id": row["lease_id"] });
    let reply = core.window(stale);
    assert!(
        reply.is_err(),
        "a revoke that ended nothing was told as done: {reply:?}"
    );
    let pair = json!({
        "op": "hands_lease_revoke", "lease_id": row["lease_id"],
        "session_id": row["session_id"], "bundle_id": row["bundle_id"],
    });
    core.window(pair).unwrap();
    assert!(
        core.leases("seat").is_empty(),
        "the lease that replaced the row stays"
    );
    let snapshot = core.snapshot("seat", CALC);
    assert!(
        snapshot.is_err(),
        "the replacement still reads: {snapshot:?}"
    );
}

#[test]
fn an_action_in_a_second_app_stops_once_the_first_apps_time_is_over() {
    let (core, bot) = seated("careful");
    core.allow(NOTES, "APPLE", false);
    core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.done("seat");
    lease::ensure_kill_switch_armed(&core.home, &crate::hands::gate::Authority::Owner).unwrap();
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let now = crate::queue::now_ms();
    let notes = auto_terms(&bot, HandsProfile::Careful, "Notes");
    let at = |minutes: u64| now + minutes * 60_000;
    let granted = leases.grant_auto(&id, NOTES, "APPLE", &notes, at(59), || true);
    assert!(matches!(granted, Ok(lease::Auto::Given(_))), "{granted:?}");
    let held = leases.reserve_op(&id, NOTES, "APPLE", at(59)).unwrap();
    // Calculator's hour is over: nothing starts in any app of this run.
    let start = leases.start_op(&held, at(61));
    assert!(
        start.is_err(),
        "an action started after the run's time was over"
    );
    leases.settle_op(held, lease::OpEnd::NotStarted);
    let again = leases.reserve_op(&id, NOTES, "APPLE", at(61));
    assert_eq!(again.err(), Some(lease::run_over()));
}

#[test]
fn an_exhausted_budget_survives_a_restart() {
    let (core, bot) = seated("smooth");
    core.allow(NOTES, "APPLE", false);
    core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 1);
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let hold = leases
        .reserve_op(&id, CALC, "APPLE", crate::queue::now_ms())
        .unwrap();
    leases.start_op(&hold, crate::queue::now_ms()).unwrap();
    // The last action is with the helper when it starts again.
    helper_restarts(&core);
    leases.settle_op(hold, lease::OpEnd::Ran);
    lease::ensure_kill_switch_armed(&core.home, &crate::hands::gate::Authority::Owner).unwrap();
    let notes = auto_terms(&bot, HandsProfile::Smooth, "Notes");
    let next = leases.grant_auto(&id, NOTES, "APPLE", &notes, crate::queue::now_ms(), || true);
    assert_eq!(
        next,
        Err(lease::run_over()),
        "a second app after the budget was gone"
    );
    assert_eq!(leases.check_run(&id), Err(lease::run_over()));
}

#[test]
fn the_digest_counts_the_last_action_when_done_comes_during_it() {
    let (core, _) = seated("smooth");
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 1);
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let hold = leases
        .reserve_op(&id, CALC, "APPLE", crate::queue::now_ms())
        .unwrap();
    leases.start_op(&hold, crate::queue::now_ms()).unwrap();
    assert!(hold.sent(&leases), "the helper has the last action");
    core.done("seat");
    leases.settle_op(hold, lease::OpEnd::Ran);
    core.turn_over();
    let ops: Vec<u32> = core
        .digest()
        .iter()
        .map(|r| match r.effect {
            Effect::HandsRun { ops, .. } => ops,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(ops, [hands_budget(HandsProfile::Smooth).ops]);
}

#[test]
fn stop_survives_a_restart() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    owner_stop(&core.home, &core.reg, core.id("seat")).unwrap();
    helper_restarts(&core);
    crate::hands::steer::forget(&core.home, &core.id("seat"), crate::queue::now_ms());
    core.fire("seat");
    if let Ok(reply) = core.use_app("seat", CALC) {
        assert!(reply["data"]["started"].is_null(), "{reply}");
    }
    assert!(core.leases("seat").is_empty());
    assert!(core.snapshot("seat", CALC).is_err());
}

#[test]
fn revoke_survives_a_restart() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let row = core.leases("seat")[0].clone();
    let revoke = json!({
        "op": "hands_lease_revoke", "lease_id": row["lease_id"],
        "session_id": row["session_id"], "bundle_id": row["bundle_id"],
    });
    core.window(revoke).unwrap();
    helper_restarts(&core);
    crate::hands::steer::forget(&core.home, &core.id("seat"), crate::queue::now_ms());
    core.fire("seat");
    if let Ok(reply) = core.use_app("seat", CALC) {
        assert!(reply["data"]["started"].is_null(), "{reply}");
    }
    assert!(core.leases("seat").is_empty());
    assert!(core.snapshot("seat", CALC).is_err());
}
