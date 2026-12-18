//! Rules that hold whatever else happens at the same moment: what is over stays over for what already waits, and what
//! the core tells the owner is what happened. Each looks at what the helper receives, what a chat gets back, or what the
//! Digest and the window say.
use super::jobs::{Desk, ITEM, revoke};
use super::*;
use nunchiro_vocab::HandsProfile;
use std::os::unix::fs::PermissionsExt;

/// The helper starts again without its hotkey, as after its exit, and the core hears it.
fn helper_restarts(home: &Path) {
    lease::for_home(home).handle_passive_unarmed_poll();
}

/// `chat` has `app` on the owner's Yes, with the text of its windows.
fn lend(core: &Core, chat: &str, app: &str) {
    core.allow(app, "APPLE", false);
    core.chat(chat, json!({}));
    core.yes(&core.card(chat, app), true).unwrap();
}

/// How many actions the Digest tells of.
fn told_actions(core: &Core) -> u32 {
    let ops = |r: &Receipt| match r.effect {
        Effect::HandsRun { ops, .. } => ops,
        _ => unreachable!(),
    };
    core.digest().iter().map(ops).sum()
}

#[test]
fn no_chat_reads_while_a_stop_is_not_saved() {
    let core = Core::new();
    lend(&core, "a", NOTES);
    lend(&core, "b", CALC);
    core.button("Back");
    let before = core.snapshot("b", CALC).unwrap();
    assert!(before.to_string().contains(CANARY), "B reads its own app");
    let mode = |m| std::fs::set_permissions(&core.home, std::fs::Permissions::from_mode(m));
    mode(0o555).unwrap();
    let told = revoke(&core, "a", NOTES);
    let read = core.snapshot("b", CALC);
    mode(0o755).unwrap();
    let told = told.expect_err("a stop that is not on disk was told as saved");
    assert!(told.contains("not saved"), "{told}");
    let text = format!("{read:?}");
    assert!(
        read.is_err() && !text.contains(CANARY),
        "B read a window while nothing of Hands may run: {text}"
    );
}

#[test]
fn an_older_helper_never_gets_a_secret() {
    let desk = Desk::new(true);
    let card = desk.fill_card();
    desk.older_helper(6);
    let pick = json!({ "op": "hands_fill_allow", "card_id": card, "item": ITEM });
    let heard = desk.core.heard("seat").len();
    // The fill runs behind the answer to the click: the chat hears how it went.
    if desk.core.window(pick).is_ok() {
        wait_for("the end of the fill", || {
            desk.core.heard("seat").len() > heard
        });
    }
    assert!(
        !desk.got("fill_secret"),
        "a helper that writes on after Pause and Esc got a secret to write"
    );
}

#[test]
fn an_older_helper_never_deletes_the_saved_sign_ins() {
    let desk = Desk::new(true);
    desk.older_helper(6);
    for (op, job) in [
        (json!({ "op": "hands_vault_wipe" }), "vault_wipe"),
        (
            json!({ "op": "hands_vault_remove", "id": ITEM }),
            "vault_remove",
        ),
    ] {
        let told = desk.core.window(op);
        assert!(!desk.got(job), "an older helper got {job}");
        assert!(told.is_err(), "{job} was told as done: {told:?}");
    }
}

#[test]
fn a_queued_action_never_runs_after_the_run_is_over() {
    let core = Core::new();
    let bot = core.mate("Mira");
    core.chat("seat", json!({ "teammate": bot }));
    // A schedule began the run in Calculator almost an hour ago, and its hour there ends in a few seconds. First of all,
    // because a clock that goes back ends every run.
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let hour = nunchiro_safety::hands_budget(HandsProfile::Careful)
        .lease_ms
        .unwrap();
    let over_at = crate::queue::now_ms() + 5_000;
    let terms = lease::Terms {
        profile: HandsProfile::Careful,
        read_text: false,
        auto: true,
        bot: Some(bot.clone()),
        who: Some("Mira".into()),
        app_name: "Calculator".into(),
    };
    let began = over_at - hour;
    leases.begin_run(&id, Some(began), began);
    leases.set_kill_switch_ready(true);
    let calc = leases.grant_auto(&id, CALC, "APPLE", &terms, began, || true);
    assert!(matches!(calc, Ok(lease::Auto::Given(_))), "{calc:?}");
    // Calculator went idle since, and the bot goes on in Notes.
    core.allow(NOTES, "APPLE", false);
    core.change(json!({ "kind": "profile", "bundle_id": NOTES, "profile": "smooth" }));
    core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
    core.button("Back");
    started(core.use_app("seat", NOTES));
    let desk = Desk::with(core);
    desk.hold("press");
    std::thread::scope(|s| {
        let press = s.spawn(|| desk.core.try_press("seat", NOTES));
        wait_for("the press in the queue", || {
            desk.waits() || press.is_finished()
        });
        assert!(
            desk.waits(),
            "the press never got that far: {:?}",
            press.join()
        );
        wait_for("the end of the hour", || crate::queue::now_ms() > over_at);
        let now = crate::queue::now_ms();
        crate::sessions::hands::expire_cards(&mut desk.core.reg.lock().unwrap(), now);
        assert_eq!(leases.check_run(&id), Err(lease::run_over()));
        desk.release();
    });
    assert!(
        !desk.got("press"),
        "the helper got a press of a run whose time was over"
    );
}

#[test]
fn a_spent_run_stays_over_after_esc_and_resume() {
    let (core, bot) = seated("smooth");
    core.allow(NOTES, "APPLE", false);
    core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 1);
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let now = crate::queue::now_ms();
    let last = leases.reserve_op(&id, CALC, "APPLE", now).unwrap();
    leases.start_op(&last, now).unwrap();
    // The run's last action is with the helper when the owner presses Esc, which ends the helper.
    core.esc("seat");
    helper_restarts(&core.home);
    leases.settle_op(last, lease::OpEnd::Ran);
    core.window(json!({ "op": "hands_resume" })).unwrap();
    let next = core.use_app("seat", NOTES);
    assert!(
        core.leases("seat").is_empty(),
        "the same fire of the schedule got a second budget: {next:?}"
    );
}

#[test]
fn a_list_of_apps_names_none_whose_lease_ended_meanwhile() {
    for end in ["the owner's revoke", "the helper's restart"] {
        let core = Core::new();
        lend(&core, "a", CALC);
        let row = core.leases("a")[0].clone();
        *core.helper.seen.lock().unwrap() = json!({
            "apps": [{ "bundle_id": CALC, "is_apple_platform": true, "name": "Calculator" }],
        });
        let ask = json!({ "op": "hands_verb", "verb": { "verb": "apps" } });
        let before = core.ask("a", ask.clone()).unwrap();
        assert!(
            before.to_string().contains(CALC),
            "A hears of its own app: {before}"
        );
        let (reg, home) = (core.reg.clone(), core.home.clone());
        // The helper has the question when the lease ends.
        *core.helper.hook.lock().unwrap() = Some(Box::new(move |op| {
            if op != "hands_verb" {
                return;
            }
            if end == "the helper's restart" {
                return helper_restarts(&home);
            }
            let revoke = json!({
                "op": "hands_lease_revoke", "lease_id": row["lease_id"],
                "session_id": row["session_id"], "bundle_id": row["bundle_id"],
            });
            let frame = json!({ "id": 1, "request": revoke }).to_string();
            let out = crate::http::wire_domains::try_handle_window_frame(&frame, &reg, &home);
            assert!(out.unwrap()["response"].get("Ok").is_some());
        }));
        let told = core.ask("a", ask);
        assert!(core.leases("a").is_empty());
        let text = format!("{told:?}");
        assert!(
            !text.contains(CALC),
            "after {end} the chat still heard of the app: {text}"
        );
    }
}

#[test]
fn the_owner_never_confirms_window_text_they_were_not_shown() {
    let (core, _) = seated("smooth");
    core.change(json!({ "kind": "read_text", "bundle_id": CALC, "on": false }));
    let path = core.home.join(crate::hands::authority::AUTHORITY_FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    let changed = text.replace("\"read_text\": false", "\"read_text\": true");
    assert_ne!(changed, text, "{text}");
    std::fs::write(&path, changed).unwrap();
    let page = core.page();
    assert_eq!(page["standing"], "confirm");
    let claim = page["claim"].clone();
    core.change(json!({ "kind": "confirm", "seen": claim["digest"] }));
    started(core.use_app("seat", CALC));
    let reads = core.leases("seat")[0]["read_text"] == true;
    let apps = page["apps"].as_array().unwrap();
    let name = &apps.iter().find(|a| a["bundle_id"] == CALC).unwrap()["name"];
    let texts = claim["read_text"].as_array();
    let shown = texts.is_some_and(|apps| apps.iter().any(|a| a["app"] == *name));
    assert!(
        !reads || shown,
        "the bot reads window text, and the page the owner confirmed said nothing of it: {claim}"
    );
}

#[test]
fn a_revoke_that_names_half_a_lease_ends_nothing() {
    for half in ["bundle_id", "session_id"] {
        let core = Core::new();
        lend(&core, "a", CALC);
        lend(&core, "b", NOTES);
        let named = match half {
            "bundle_id" => NOTES.to_string(),
            _ => core.id("b"),
        };
        let told = core.window(json!({ "op": "hands_lease_revoke", half: named }));
        assert_eq!(
            (core.leases("a").len(), told.is_err()),
            (1, true),
            "only {half} of B's lease was named: A's leases, and whether it was refused ({told:?})"
        );
    }
}

#[test]
fn the_digest_counts_no_action_that_the_helper_never_got() {
    let desk = Desk::new(false);
    desk.hold("press");
    let told = std::thread::scope(|s| {
        let press = s.spawn(|| desk.core.try_press("seat", CALC));
        wait_for("the press in the queue", || {
            desk.waits() || press.is_finished()
        });
        revoke(&desk.core, "seat", CALC).unwrap();
        desk.release();
        press.join().unwrap()
    });
    assert!(!desk.got("press"), "the revoke came first: {told:?}");
    assert!(told.is_err(), "the chat hears that nothing ran: {told:?}");
    desk.core.turn_over();
    assert_eq!(
        desk.core.digest().len(),
        1,
        "the work that ended has its row"
    );
    assert_eq!(
        told_actions(&desk.core),
        0,
        "the Digest tells of an action that never ran"
    );
}

/// A queued action that ends while the helper has it counts, so the rule above is about the queue alone.
#[test]
fn the_digest_counts_an_action_that_the_helper_got() {
    let desk = Desk::new(false);
    desk.core.try_press("seat", CALC).unwrap();
    assert!(desk.got("press"));
    desk.core.done("seat");
    desk.core.turn_over();
    assert_eq!(told_actions(&desk.core), 1);
}

/// The owner takes the app away while the helper has the action: it may have reached the app, so it counts.
#[test]
fn the_digest_counts_an_action_that_a_revoke_found_with_the_helper() {
    let desk = Desk::new(false);
    desk.keep("press");
    std::thread::scope(|s| {
        let press = s.spawn(|| desk.core.try_press("seat", CALC));
        wait_for("the press with the helper", || {
            desk.got("press") || press.is_finished()
        });
        revoke(&desk.core, "seat", CALC).unwrap();
        desk.release();
        let _ = press.join().unwrap();
    });
    assert!(desk.got("press"));
    desk.core.turn_over();
    assert_eq!(
        told_actions(&desk.core),
        1,
        "the helper had the action when its lease ended"
    );
}
