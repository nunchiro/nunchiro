//! What the owner's standing settings do for a bot: it starts in an app on its own, one budget per run, and a run that
//! nobody watches ends instead of waiting. Asked as an agent asks, changed as the window changes it.
use super::door_tests::{CALC, Core, NOTES, reach, refused};
use super::*;
use crate::hands::lease;
use crate::hands::steer::Steer;
use crate::queue::receipt::{Effect, HandsEnd, Receipt};
use crate::sessions::hands_steer;
use crate::team::{Source, Team, Teammate, mark_outside};
use serde_json::json;

const CANARY: &str = "Canary-7731";

impl Core {
    /// A bot of the team that may use Mac apps. Returns its id.
    fn mate(&self, name: &str) -> String {
        let mate = Teammate {
            id: String::new(),
            name: name.into(),
            job: "test".into(),
            kind: crate::api::AgentKind::Claude,
            model: None,
            effort: None,
            project: None,
            lead: false,
            level: None,
            level_max: None,
            next_level: None,
            agent: None,
        };
        let all = Team::open(&self.home).save(None, mate).unwrap();
        let id = all.iter().find(|t| t.name == name).unwrap().id.clone();
        self.bot(&id, reach(true, true));
        id
    }

    fn change(&self, change: Value) -> Value {
        self.try_change(change).unwrap()
    }

    fn try_change(&self, change: Value) -> Result<Value, String> {
        self.window(json!({ "op": "hands_mac_app_change", "change": change }))
            .map(|reply| reply["data"].clone())
    }

    /// Calculator, with `profile`, where `bot` starts on its own.
    fn auto(&self, bot: &str, profile: &str) {
        self.allow(CALC, "APPLE", false);
        self.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": profile }));
        self.change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "auto" }));
    }

    fn steer(&self, chat: &str, why: Steer) {
        let id = self.id(chat);
        hands_steer::steered(&mut self.reg.lock().unwrap(), &id, why);
    }

    /// A schedule fires into the chat.
    fn fire(&self, chat: &str) {
        let id = self.id(chat);
        self.reg
            .lock()
            .unwrap()
            .scheduled_run(&id, "sch-1", crate::queue::now_ms());
    }

    /// The button every press finds next.
    fn button(&self, label: &str) {
        *self.helper.seen.lock().unwrap() = json!({
            "inspect": true, "app_name": "Calculator", "window_title": CANARY,
            "role": "AXButton", "title": label, "label": label, "description": "",
            "identifier": "the-button", "frame_hash": "7777", "witness_hash": "7".repeat(64),
            "is_default_button": false, "window_edited": false, "in_web_content": false,
            "target_value_luhn": false,
            "container": {
                "role": "AXWindow", "read": "complete", "field_hints": [], "texts": [], "buttons": [label],
            },
            "rest": { "read": "complete", "field_hints": [] },
        });
    }

    fn press(&self, chat: &str, app: &str) -> Value {
        self.try_press(chat, app).unwrap()
    }

    fn try_press(&self, chat: &str, app: &str) -> Result<Value, String> {
        let seen = self.snapshot(chat, app)?;
        let press = json!({
            "op": "hands_verb", "target": app, "snapshot_id": seen["data"]["snapshot_id"],
            "verb": { "verb": "press", "index": 1 },
        });
        self.ask(chat, press).map(|reply| reply["data"].clone())
    }

    /// Leaves `ops` of every live lease.
    fn spend_to(&self, chat: &str, ops: u32) {
        let id = self.id(chat);
        let leases = lease::for_home(&self.home);
        while leases
            .list(Some(&id), crate::queue::now_ms())
            .first()
            .is_some_and(|l| l.ops_left > ops)
        {
            let hold = leases
                .reserve_op(&id, CALC, "APPLE", crate::queue::now_ms())
                .unwrap();
            leases.start_op(&hold, crate::queue::now_ms()).unwrap();
            assert!(hold.sent(&leases));
            leases.settle_op(hold, lease::OpEnd::Ran);
        }
    }

    /// The Hands rows of the owner's Digest.
    fn digest(&self) -> Vec<Receipt> {
        let reg = self.reg.lock().unwrap();
        let all = reg.queue.receipts().iter().cloned();
        all.filter(|r| matches!(r.effect, Effect::HandsRun { .. }))
            .collect()
    }
}

/// An approved step, and the helper's answers, run on threads of their own.
fn wait_for(what: &str, done: impl Fn() -> bool) {
    // A minute: a request goes through every check a real one does, also on a busy machine.
    for _ in 0..6_000 {
        if done() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("timed out: {what}");
}

fn started(reply: Result<Value, String>) -> String {
    let reply = reply.unwrap();
    assert_eq!(reply["data"]["started"], true, "{reply}");
    reply["data"]["line"].as_str().unwrap().to_string()
}

fn asks(reply: Result<Value, String>) -> String {
    let reply = reply.unwrap();
    let card = reply["card_id"].as_str();
    card.unwrap_or_else(|| panic!("{reply}")).to_string()
}

/// A bot of the team in its own seat, in a run the owner asked for, set to start in Calculator on its own.
fn seated(profile: &str) -> (Core, String) {
    let core = Core::new();
    let bot = core.mate("Mira");
    core.chat("seat", json!({ "teammate": bot }));
    core.auto(&bot, profile);
    core.steer("seat", Steer::OwnerPrompt);
    (core, bot)
}

#[test]
fn a_granted_bot_starts_without_a_card_and_never_above_smooth() {
    for (stored, profile, ops) in [
        ("careful", "careful", 150),
        ("smooth", "smooth", 300),
        ("trusted_app", "smooth", 300),
    ] {
        let (core, bot) = seated(stored);
        let line = started(core.use_app("seat", CALC));
        assert!(line.contains(&format!("{ops} of {ops} actions")), "{line}");
        assert!(core.cards().is_empty());
        let lease = &core.leases("seat")[0];
        assert_eq!(
            (&lease["profile"], &lease["auto"]),
            (&json!(profile), &json!(true))
        );
        assert_eq!(lease["bot"], json!(bot));
    }
}

#[test]
fn child_of_granted_bot_gets_no_auto_lease() {
    let (core, _) = seated("smooth");
    core.chat("child", json!({ "parent": "seat" }));
    core.steer("child", Steer::OwnerPrompt);
    asks(core.use_app("child", CALC));
    assert!(core.leases("child").is_empty());
}

#[test]
fn only_a_bot_with_hands_and_auto_starts_on_its_own() {
    let (core, bot) = seated("smooth");
    // "Ask", and a plain chat.
    core.change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "ask" }));
    asks(core.use_app("seat", CALC));
    core.chat("plain", json!({}));
    core.steer("plain", Steer::OwnerPrompt);
    asks(core.use_app("plain", CALC));
    // Its Reach no longer lets it use Mac apps at all.
    core.change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "auto" }));
    core.bot(&bot, reach(true, false));
    refused(core.use_app("seat", CALC), HandsRefusalCode::ReachDenied);
    // And such a bot cannot be set to Auto.
    core.try_change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "auto" }))
        .unwrap_err();
}

#[test]
fn a_bot_without_a_known_run_asks() {
    let (core, bot) = seated("smooth");
    core.chat("restarted", json!({ "teammate": bot }));
    asks(core.use_app("restarted", CALC));
}

#[test]
fn done_then_use_keeps_remaining_budget() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 120);
    core.ask(
        "seat",
        json!({ "op": "hands_lease_done", "bundle_id": CALC }),
    )
    .unwrap();
    assert!(core.leases("seat").is_empty());
    let line = started(core.use_app("seat", CALC));
    assert!(line.contains("120 of 300 actions"), "{line}");
}

#[test]
fn auto_lease_exhausted_does_not_renew_in_same_run() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 0);
    refused(core.try_press("seat", CALC), HandsRefusalCode::AppDenied);
    // The owner is there, so it asks; it never starts again by itself.
    asks(core.use_app("seat", CALC));
    asks(core.use_app("seat", CALC));
    // The owner's next words start a new run.
    core.steer("seat", Steer::OwnerPrompt);
    let line = started(core.use_app("seat", CALC));
    assert!(line.contains("300 of 300 actions"), "{line}");
}

#[test]
fn agent_message_does_not_start_new_run() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 0);
    // Another agent's words, and the core's own "go on".
    core.steer("seat", Steer::Moved);
    let id = core.id("seat");
    let _ = core.reg.lock().unwrap().prompt_as_user(&id, "go on".into());
    asks(core.use_app("seat", CALC));
    assert!(core.leases("seat").is_empty());
}

#[test]
fn a_bot_holds_one_app_without_a_card_at_a_time() {
    let (core, bot) = seated("smooth");
    core.allow(NOTES, "APPLE", false);
    core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
    started(core.use_app("seat", CALC));
    let err = refused(core.use_app("seat", NOTES), HandsRefusalCode::AppDenied);
    assert!(err.contains("hands done"), "{err}");
    core.chat("second", json!({ "teammate": bot }));
    core.steer("second", Steer::OwnerPrompt);
    refused(core.use_app("second", NOTES), HandsRefusalCode::AppDenied);
}

#[test]
fn an_auto_lease_ends_with_the_turn() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let later = crate::queue::now_ms() + 60_000;
    let leases = lease::for_home(&core.home);
    assert!(leases.settle_runs(later, |_| true).is_empty());
    let id = core.id("seat");
    assert_eq!(leases.list(Some(&id), later).len(), 1, "it still works");
    let ended = leases.settle_runs(later, |_| false);
    assert_eq!(ended.len(), 1, "and the Digest gets its row");
    assert!(leases.list(Some(&id), later).is_empty());
}

#[test]
fn a_stop_blocks_every_start_without_a_card() {
    for stop in ["all", "row", "esc"] {
        let (core, _) = seated("smooth");
        started(core.use_app("seat", CALC));
        match stop {
            "all" => core.window(json!({ "op": "hands_kill_switch", "reason": "owner" })),
            "row" => {
                let lease = core.leases("seat")[0]["lease_id"].clone();
                core.window(json!({ "op": "hands_lease_revoke", "lease_id": lease }))
            }
            _ => {
                core.esc("seat");
                Ok(json!({}))
            }
        }
        .unwrap();
        assert!(core.leases("seat").is_empty(), "{stop}");
        if let Ok(reply) = core.use_app("seat", CALC) {
            assert!(reply["data"]["started"].is_null(), "{stop}: {reply}");
        }
        assert!(core.leases("seat").is_empty(), "{stop}");
    }
}

#[test]
fn turning_auto_off_or_removing_the_bot_ends_its_lease() {
    for start in ["ask", "remove"] {
        let (core, bot) = seated("smooth");
        started(core.use_app("seat", CALC));
        core.change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": start }));
        assert!(core.leases("seat").is_empty(), "{start}");
        asks(core.use_app("seat", CALC));
    }
}

#[test]
fn a_blocked_step_ends_an_unattended_run_and_shows_in_the_digest() {
    let (core, _) = seated("smooth");
    core.fire("seat");
    started(core.use_app("seat", CALC));
    for label in ["Send", "Delete", "Save"] {
        core.button(label);
        core.fire("seat");
        started(core.use_app("seat", CALC));
        let told = core.press("seat", CALC);
        assert_eq!(told["reason"], "needs_owner", "{label}: {told}");
        assert!(core.cards().is_empty(), "{label}: nothing waits");
        assert!(core.leases("seat").is_empty());
        // The run is over for every app; the next fire is a new one.
        refused(core.use_app("seat", CALC), HandsRefusalCode::AppDenied);
        let row = core.digest().pop().unwrap();
        assert!(row.text.contains("Mira worked in"), "{}", row.text);
        let Effect::HandsRun { end, .. } = row.effect else {
            unreachable!()
        };
        assert_eq!(end, HandsEnd::NeedsYou);
    }
}

#[test]
fn a_spent_budget_ends_an_unattended_run() {
    let (core, _) = seated("smooth");
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 0);
    refused(core.use_app("seat", CALC), HandsRefusalCode::AppDenied);
    assert!(core.cards().is_empty());
    let Effect::HandsRun { end, ops, .. } = core.digest().pop().unwrap().effect else {
        unreachable!()
    };
    assert_eq!((end, ops), (HandsEnd::LimitReached, 300));
}

#[test]
fn expired_unattended_step_shows_in_digest() {
    let (core, _) = seated("smooth");
    // The owner asked for the work, then went away: the card waits its 30 minutes.
    started(core.use_app("seat", CALC));
    core.button("Send");
    let card = core.press("seat", CALC)["card"].clone();
    assert!(card.is_string(), "{card}");
    let later = crate::queue::now_ms() + 31 * 60_000;
    crate::sessions::hands::expire_cards(&mut core.reg.lock().unwrap(), later);
    assert!(core.cards().is_empty());
    let rows = core.digest();
    let ends: Vec<_> = rows
        .iter()
        .map(|r| match r.effect {
            Effect::HandsRun { end, .. } => end,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(ends, [HandsEnd::NoAnswer]);
}

#[test]
fn an_unanswered_request_of_a_bot_shows_in_the_digest() {
    let (core, bot) = seated("smooth");
    core.change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "ask" }));
    asks(core.use_app("seat", CALC));
    let later = crate::queue::now_ms() + 31 * 60_000;
    crate::sessions::hands::expire_cards(&mut core.reg.lock().unwrap(), later);
    let row = core.digest().pop().unwrap();
    assert!(row.text.contains("Mira waited for you"), "{}", row.text);
}

#[test]
fn receipt_has_no_canary_label_or_value() {
    let (core, _) = seated("trusted_app");
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.button(CANARY);
    core.press("seat", CALC);
    assert_eq!(core.digest().len(), 1);
    let file = std::fs::read_to_string(core.home.join("receipts.json")).unwrap();
    assert!(file.contains("hands_run"), "{file}");
    assert!(!file.contains(CANARY), "{file}");
    assert!(!file.contains("the-button"), "{file}");
}

/// A chat with a lease the owner gave by card, for Calculator at Trusted App.
fn trusted() -> Core {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "trusted_app" }));
    core.chat("plain", json!({}));
    core.steer("plain", Steer::OwnerPrompt);
    let card = core.card("plain", CALC);
    core.yes(&card, true).unwrap();
    core
}

#[test]
fn trusted_app_runs_local_changes_and_still_asks_for_the_rest() {
    let core = trusted();
    let lease = &core.leases("plain")[0];
    assert_eq!(
        (&lease["ops_total"], &lease["expires_at_ms"]),
        (&json!(500), &Value::Null)
    );
    core.button("Save");
    assert!(
        core.press("plain", CALC)["card"].is_null(),
        "a local change runs"
    );
    for label in ["Send", "Delete", "OK", "Apply", "Done", "Zorble"] {
        core.button(label);
        assert!(core.press("plain", CALC)["card"].is_string(), "{label}");
    }
}

#[test]
fn hands_verb_taint_does_not_disable_trusted_app() {
    let core = trusted();
    core.button("Save");
    mark_outside(&core.home, &core.id("plain"), Source::Tool).unwrap();
    assert!(core.press("plain", CALC)["card"].is_null());
}

#[test]
fn web_taint_does() {
    for source in [Source::Web, Source::Mail] {
        let core = trusted();
        core.button("Save");
        mark_outside(&core.home, &core.id("plain"), source).unwrap();
        assert!(core.press("plain", CALC)["card"].is_string(), "{source:?}");
    }
}

#[test]
fn a_remembered_button_runs_next_time_and_can_be_forgotten() {
    let core = trusted();
    core.button("Zorble");
    let card = core.press("plain", CALC)["card"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(core.cards()[0]["owner"]["hands"]["can_remember"], true);
    core.window(json!({ "op": "hands_step_allow", "card_id": card, "remember": true }))
        .unwrap();
    let rules = || {
        core.window(json!({ "op": "hands_mac_apps" })).unwrap()["data"]["apps"][0]["rules"].clone()
    };
    wait_for("the rule", || rules()[0]["name"] == "Zorble");
    assert!(
        core.press("plain", CALC)["card"].is_null(),
        "it asks no more"
    );
    // The web may steer the chat now, so the rule pauses.
    mark_outside(&core.home, &core.id("plain"), Source::Web).unwrap();
    assert!(core.press("plain", CALC)["card"].is_string());
    core.change(json!({ "kind": "forget", "rule_id": rules()[0]["id"] }));
    assert_eq!(rules(), json!([]));
}

#[test]
fn remember_is_never_offered_for_an_outward_button() {
    let core = trusted();
    core.button("Send");
    let card = core.press("plain", CALC)["card"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(core.cards()[0]["owner"]["hands"]["can_remember"].as_bool() != Some(true));
    let err = core
        .window(json!({ "op": "hands_step_allow", "card_id": card, "remember": true }))
        .unwrap_err();
    assert!(err.contains("always asks"), "{err}");
    assert_eq!(core.cards().len(), 1, "the card stays");
}

#[test]
fn three_handoffs_in_a_minute_set_the_session_back_to_careful() {
    let core = trusted();
    core.button("Save");
    core.helper.seen.lock().unwrap()["handoff"] = json!(true);
    core.helper.seen.lock().unwrap()["reason"] = json!("window_gone");
    for _ in 0..3 {
        core.press("plain", CALC);
    }
    assert_eq!(core.leases("plain")[0]["profile"], "careful");
    core.button("Save");
    assert!(
        core.press("plain", CALC)["card"].is_string(),
        "every change asks now"
    );
    let row = core.digest().pop().unwrap();
    assert!(row.text.contains("back at Careful"), "{}", row.text);
}

/// The build before this one reads both files: the row as one it does not know, the app list as it always was.
#[test]
fn the_previous_build_still_reads_the_digest_and_the_app_list() {
    #[derive(serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OldEffect {
        #[serde(other)]
        Unknown,
    }
    #[derive(serde::Deserialize)]
    struct OldReceipt {
        effect: OldEffect,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    #[expect(dead_code, reason = "only whether it reads matters")]
    struct OldApp {
        bundle_id: String,
        team_id: String,
        electron: bool,
        allow_browser: bool,
        added_at_ms: u64,
        revoked: bool,
    }
    let (core, _) = seated("smooth");
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.button("Send");
    core.press("seat", CALC);
    let file = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(core.home.join(name)).unwrap()).unwrap()
    };
    let rows = file("receipts.json")["rows"].clone();
    assert_eq!(rows[0]["effect"]["type"], "hands_run", "{rows}");
    let old: OldReceipt = serde_json::from_value(rows[0].clone()).unwrap();
    assert!(matches!(old.effect, OldEffect::Unknown));
    let apps = file("hands-apps.json")["entries"].clone();
    let old: Vec<OldApp> = serde_json::from_value(apps).unwrap();
    assert_eq!(old.len(), 1);
}

#[test]
fn only_the_window_changes_or_reads_the_settings() {
    let (core, bot) = seated("careful");
    let app = json!({ "kind": "profile", "bundle_id": CALC, "profile": "trusted_app" });
    for request in [
        json!({ "op": "hands_mac_app_change", "change": app }),
        json!({ "op": "hands_mac_app_change",
            "change": { "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "auto" } }),
        json!({ "op": "hands_mac_app_change", "change": { "kind": "forget", "rule_id": "r" } }),
        json!({ "op": "hands_mac_app_change", "change": { "kind": "confirm" } }),
        json!({ "op": "hands_mac_apps" }),
        json!({ "op": "hands_mac_app_icon", "bundle_id": CALC }),
        json!({ "op": "hands_running_apps" }),
        json!({ "op": "hands_step_allow", "card_id": "c", "remember": true }),
    ] {
        for token in ["token-of-seat", "owner"] {
            let err = core.line(token, request.clone()).unwrap_err();
            assert!(
                err.starts_with("hands_permission_denied"),
                "{request}: {err}"
            );
        }
        let req: HandsReq = serde_json::from_value(request).unwrap();
        assert_eq!(req.access().owner, nunchiro_vocab::OwnerAccess::WindowOnly);
        assert!(crate::hands::is_owner_window_op(&req));
    }
    assert_eq!(core.page()["apps"][0]["profile"], "careful");
}

impl Core {
    fn page(&self) -> Value {
        self.window(json!({ "op": "hands_mac_apps" })).unwrap()["data"].clone()
    }
}

#[test]
fn the_page_shows_apps_bots_and_live_work() {
    let (core, bot) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 288);
    let page = core.page();
    assert_eq!(page["standing"], "sealed");
    let app = &page["apps"][0];
    assert_eq!(
        (&app["bundle_id"], &app["profile"]),
        (&json!(CALC), &json!("smooth"))
    );
    assert_eq!(app["bots"], json!([{ "bot": bot, "auto": true }]));
    let lease = &app["leases"][0];
    assert_eq!(
        (&lease["ops_left"], &lease["ops_total"]),
        (&json!(288), &json!(300))
    );
    assert_eq!(
        (&lease["bot"], &lease["session_id"]),
        (&json!(bot), &json!(core.id("seat")))
    );
    assert_eq!(page["bots"], json!([{ "id": bot, "hands": true }]));
}

#[test]
fn a_web_based_app_is_never_trusted() {
    let (core, _) = seated("smooth");
    crate::hands::allowlist::AllowlistStore::with_lock(&core.home, |s| {
        s.allow("com.example.web", "ABCDE12345", true, false, 1)
            .map(drop)
    })
    .unwrap();
    let set = |profile: &str| {
        core.try_change(
            json!({ "kind": "profile", "bundle_id": "com.example.web", "profile": profile }),
        )
    };
    set("smooth").unwrap();
    assert!(set("trusted_app").unwrap_err().contains("Smooth"));
    assert_eq!(core.page()["apps"][1]["profile"], "smooth");
}

#[test]
fn a_stricter_profile_shrinks_the_lease_in_use() {
    let core = trusted();
    core.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "careful" }));
    let lease = &core.leases("plain")[0];
    assert_eq!(
        (&lease["profile"], &lease["ops_left"]),
        (&json!("careful"), &json!(150))
    );
    assert!(lease["expires_at_ms"].is_u64());
    core.button("Save");
    assert!(core.press("plain", CALC)["card"].is_string());
}

#[test]
fn a_changed_file_asks_the_owner_and_gives_nothing_meanwhile() {
    let (core, bot) = seated("smooth");
    let path = core.home.join(crate::hands::authority::AUTHORITY_FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"smooth\"", "\"trusted_app\"")).unwrap();
    let page = core.page();
    assert_eq!(page["standing"], "confirm");
    assert_eq!(page["apps"][0]["profile"], "careful");
    assert_eq!(page["apps"][0]["bots"], json!([]));
    assert_eq!(
        page["claim"]["profiles"],
        json!([{ "app": CALC, "profile": "trusted_app" }])
    );
    assert_eq!(page["claim"]["bots"], json!([{ "app": CALC, "bot": bot }]));
    asks(core.use_app("seat", CALC));
    core.try_change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "smooth" }))
        .unwrap_err();
    core.try_change(json!({ "kind": "confirm", "seen": "another file" }))
        .unwrap_err();
    // Start over: nothing of it counts.
    let page = core.change(json!({ "kind": "confirm" }));
    assert_eq!(
        (&page["standing"], &page["claim"]),
        (&json!("sealed"), &Value::Null)
    );
    assert_eq!(page["apps"][0]["profile"], "careful");
}

#[test]
fn a_running_app_is_added_careful_with_its_text_off() {
    let core = Core::new();
    let page = core.change(json!({ "kind": "add", "bundle_id": NOTES }));
    let app = &page["apps"][0];
    assert_eq!(
        (&app["bundle_id"], &app["name"]),
        (&json!(NOTES), &json!("Notes"))
    );
    assert_eq!(
        (&app["profile"], &app["read_text"]),
        (&json!("careful"), &json!(false))
    );
    // What no list may hold is refused here too.
    for denied in [
        "com.apple.systempreferences",
        "com.apple.Terminal",
        "com.google.Chrome",
    ] {
        core.try_change(json!({ "kind": "add", "bundle_id": denied }))
            .unwrap_err();
    }
    assert_eq!(core.page()["apps"].as_array().unwrap().len(), 1);
}

#[test]
fn a_removed_app_comes_back_with_nothing() {
    let (core, _) = seated("smooth");
    core.window(json!({ "op": "hands_app_revoke", "bundle_id": CALC }))
        .unwrap();
    assert_eq!(core.page()["apps"], json!([]));
    core.allow(CALC, "APPLE", false);
    let app = core.page()["apps"][0].clone();
    assert_eq!(
        (&app["profile"], &app["bots"]),
        (&json!("careful"), &json!([]))
    );
    asks(core.use_app("seat", CALC));
}

#[test]
fn a_removed_bot_leaves_no_grant() {
    let (core, bot) = seated("smooth");
    core.reg
        .lock()
        .unwrap()
        .teammate_removed(&bot, "Mira")
        .unwrap();
    assert_eq!(core.page()["apps"][0]["bots"], json!([]));
}

fn minutes(ms: u64) -> u64 {
    ms / 60_000
}

impl Core {
    fn done(&self, chat: &str) {
        let done = json!({ "op": "hands_lease_done", "bundle_id": CALC });
        self.ask(chat, done).unwrap();
    }

    /// Esc, or Pause in the menu bar, as the helper reports it for the chat.
    fn esc(&self, chat: &str) {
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
            sessions: &self.reg,
            caller_key: "owner".into(),
        };
        let stop = HandsReq::OwnerStop {
            caller_key: self.id(chat),
        };
        crate::hands::handle_request(&self.home, &caller, stop, &outbox).unwrap();
        // `owner_stop` clears `polled` as a real helper exits; wait for the test helper's next poll.
        assert!(
            crate::hands::broker::for_home(&self.home)
                .wait_until_attached(std::time::Duration::from_secs(5))
        );
    }

    fn armed(&self) -> bool {
        lease::for_home(&self.home).is_kill_switch_ready()
    }

    /// How the work that ended is told in the Digest, oldest first.
    fn ends(&self) -> Vec<HandsEnd> {
        let end = |r: &Receipt| match r.effect {
            Effect::HandsRun { end, .. } => end,
            _ => unreachable!(),
        };
        self.digest().iter().map(end).collect()
    }

    /// The core's tick, a minute after the chat's turn ended.
    fn turn_over(&self) {
        let later = crate::queue::now_ms() + 60_000;
        for (_, log) in lease::for_home(&self.home).settle_runs(later, |_| false) {
            crate::sessions::hands::record_run(&mut self.reg.lock().unwrap(), log);
        }
    }

    fn rules(&self) -> Value {
        self.page()["apps"][0]["rules"].clone()
    }
}

#[test]
fn a_stricter_profile_also_caps_what_the_run_takes_again() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 290);
    core.done("seat");
    core.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "careful" }));
    let line = started(core.use_app("seat", CALC));
    assert!(line.contains("150 of 150 actions"), "{line}");
    let end = core.leases("seat")[0]["expires_at_ms"].as_u64().unwrap();
    let left = end.saturating_sub(crate::queue::now_ms());
    assert!(minutes(left) <= 60, "{} minutes", minutes(left));
}

#[test]
fn a_lease_that_was_cut_short_is_not_taken_again_for_the_old_time() {
    let (core, bot) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "careful" }));
    core.done("seat");
    let terms = lease::Terms {
        profile: nunchiro_vocab::HandsProfile::Careful,
        read_text: false,
        auto: true,
        bot: Some(bot),
        who: Some("Mira".into()),
        app_name: "Calculator".into(),
    };
    lease::ensure_kill_switch_armed(&core.home, &crate::hands::gate::Authority::Owner).unwrap();
    let later = crate::queue::now_ms() + 70 * 60_000;
    let again = lease::for_home(&core.home)
        .grant_auto(&core.id("seat"), CALC, "APPLE", &terms, later, || true)
        .unwrap();
    assert_eq!(again, lease::Auto::Spent, "the hour is over");
}

#[test]
fn a_tripped_bot_starts_again_at_careful() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let leases = lease::for_home(&core.home);
    for _ in 0..3 {
        leases.strike(&core.id("seat"), "window_gone", crate::queue::now_ms());
    }
    core.done("seat");
    let line = started(core.use_app("seat", CALC));
    assert!(line.contains("150 of 150 actions"), "{line}");
    let lease = &core.leases("seat")[0];
    assert_eq!(lease["profile"], "careful");
    let left = lease["expires_at_ms"].as_u64().unwrap() - crate::queue::now_ms();
    assert!(minutes(left) <= 60, "{} minutes", minutes(left));
}

#[test]
fn esc_ends_what_started_without_a_card_and_says_so() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    assert!(core.armed());
    core.esc("seat");
    assert!(core.leases("seat").is_empty(), "the app is free");
    assert!(!core.armed(), "nothing is left that the hotkey stops");
    core.turn_over();
    assert_eq!(core.ends(), [HandsEnd::Stopped]);
}

#[test]
fn a_schedule_does_not_take_down_the_owners_esc_and_a_restart_does_not_either() {
    for restart in [false, true] {
        let (core, _) = seated("smooth");
        core.esc("seat");
        if restart {
            crate::hands::steer::forget(&core.home, &core.id("seat"), crate::queue::now_ms());
        }
        core.fire("seat");
        if let Ok(reply) = core.use_app("seat", CALC) {
            assert!(reply["data"]["started"].is_null(), "{restart}: {reply}");
        }
        assert!(core.leases("seat").is_empty(), "restart: {restart}");
        // The owner's own words do.
        core.steer("seat", Steer::OwnerPrompt);
        started(core.use_app("seat", CALC));
    }
}

#[test]
fn every_stop_of_everything_says_that_the_owner_stopped_it() {
    for stop in [
        json!({ "op": "hands_kill_switch", "reason": "owner" }),
        json!({ "op": "hands_lease_revoke" }),
        json!({ "op": "hands_app_revoke", "bundle_id": CALC }),
    ] {
        let (core, _) = seated("smooth");
        started(core.use_app("seat", CALC));
        core.window(stop.clone()).unwrap();
        core.turn_over();
        assert_eq!(core.ends(), [HandsEnd::Stopped], "{stop}");
    }
}

#[test]
fn a_request_that_gives_nothing_leaves_the_helper_unarmed() {
    let (core, _) = seated("smooth");
    // The app may never be used.
    core.use_app("seat", "com.apple.Terminal").unwrap_err();
    assert!(!core.armed(), "after a refusal");
    // The budget of a run nobody watches is gone.
    core.fire("seat");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 0);
    core.done("seat");
    refused(core.use_app("seat", CALC), HandsRefusalCode::AppDenied);
    assert!(!core.armed(), "after the last run");
}

#[test]
fn a_run_nobody_watches_never_waits_on_a_lease_card() {
    for case in ["ask", "new app", "no run", "stopped"] {
        let (core, bot) = seated("smooth");
        let (mut chat, mut app) = ("seat", CALC);
        match case {
            "ask" => {
                core.change(
                    json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "ask" }),
                );
                core.fire("seat");
            }
            "new app" => {
                core.fire("seat");
                app = NOTES;
            }
            // The core started again in the middle of the run.
            "no run" => {
                chat = "night";
                core.chat(chat, json!({ "teammate": bot, "schedule": "sch-1" }));
            }
            _ => {
                core.esc("seat");
                core.fire("seat");
            }
        }
        refused(core.use_app(chat, app), HandsRefusalCode::AppDenied);
        assert!(core.cards().is_empty(), "{case}: nothing waits");
        assert!(!core.armed(), "{case}");
        assert_eq!(core.ends(), [HandsEnd::NeedsYou], "{case}");
        let row = core.digest().pop().unwrap();
        assert!(row.text.contains("Mira"), "{case}: {}", row.text);
        // The run is over for every app.
        refused(core.use_app(chat, CALC), HandsRefusalCode::AppDenied);
        assert_eq!(core.digest().len(), 1, "{case}: told once");
    }
}

#[test]
fn a_call_waits_once_the_owner_talks_to_a_scheduled_chat() {
    let core = Core::new();
    core.chat("night", json!({ "schedule": "sched-1" }));
    core.steer("night", Steer::OwnerPrompt);
    let card = core.card("night", NOTES);
    let mut ask = super::door_tests::wait_for_card(&card, None);
    ask["left_ms"] = json!(1_500);
    let start = std::time::Instant::now();
    let reply = core.ask("night", ask).unwrap();
    assert_eq!(reply["data"]["answer"], "waiting");
    let took = start.elapsed().as_millis();
    assert!(took >= 1_400, "the owner is there, so it waits: {took} ms");
}

/// The chat reads the web while its card is open, or while the approved step already runs.
#[test]
fn a_button_is_not_remembered_once_the_chat_read_the_web() {
    for when in ["card open", "step runs"] {
        let core = trusted();
        core.button("Zorble");
        let card = core.press("plain", CALC)["card"].clone();
        assert_eq!(core.cards()[0]["owner"]["hands"]["can_remember"], true);
        let (home, id) = (core.home.clone(), core.id("plain"));
        let read_web = move || mark_outside(&home, &id, Source::Web).unwrap();
        if when == "card open" {
            read_web();
        } else {
            *core.helper.hook.lock().unwrap() = Some(Box::new(move |op| {
                if op == "hands_verb" {
                    read_web();
                }
            }));
        }
        let before = core.helper.verbs.lock().unwrap().len();
        core.window(json!({ "op": "hands_step_allow", "card_id": card, "remember": true }))
            .unwrap();
        wait_for("the step ran", || {
            core.heard("plain")
                .iter()
                .any(|l| l.contains("ran it once"))
        });
        assert!(core.helper.verbs.lock().unwrap().len() > before, "{when}");
        assert_eq!(core.rules(), json!([]), "{when}");
    }
}

#[test]
fn a_button_of_a_web_based_app_is_never_remembered() {
    let core = Core::new();
    crate::hands::allowlist::AllowlistStore::with_lock(&core.home, |s| {
        s.allow(CALC, "APPLE", true, false, 1).map(drop)
    })
    .unwrap();
    core.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "smooth" }));
    core.chat("plain", json!({}));
    core.steer("plain", Steer::OwnerPrompt);
    let card = core.card("plain", CALC);
    core.yes(&card, true).unwrap();
    core.button("Zorble");
    assert!(core.press("plain", CALC)["card"].is_string());
    let hands = core.cards()[0]["owner"]["hands"].clone();
    assert_ne!(hands["can_remember"], true, "{hands}");
}

#[test]
fn resume_lets_a_schedule_start_again_and_a_yes_opens_one_app() {
    let (core, _) = seated("smooth");
    core.window(json!({ "op": "hands_kill_switch", "reason": "owner" }))
        .unwrap();
    core.fire("seat");
    core.use_app("seat", CALC).unwrap_err();
    core.window(json!({ "op": "hands_resume" })).unwrap();
    assert!(
        crate::hands::broker::for_home(&core.home)
            .wait_until_attached(std::time::Duration::from_secs(5))
    );
    core.fire("seat");
    started(core.use_app("seat", CALC));

    // After Esc only a card opens the app, and its Yes takes the pause back for it, also on disk.
    let (core, _) = seated("smooth");
    core.esc("seat");
    let card = core.card("seat", CALC);
    core.yes(&card, false).unwrap();
    core.done("seat");
    core.fire("seat");
    started(core.use_app("seat", CALC));
}

#[test]
fn the_helper_goes_to_rest_when_the_last_turn_is_over() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    assert!(core.armed());
    let later = crate::queue::now_ms() + 60_000;
    crate::sessions::hands::expire_cards(&mut core.reg.lock().unwrap(), later);
    assert!(!core.armed());
}

#[test]
fn the_menu_bar_names_a_step_that_outlives_its_lease() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let now = crate::queue::now_ms();
    let hold = leases.reserve_op(&id, CALC, "APPLE", now).unwrap();
    assert!(leases.running_off_lease().is_empty(), "it waits for a yes");
    leases.start_op(&hold, now).unwrap();
    assert!(leases.running_off_lease().is_empty(), "its lease has a row");
    let tick = |at| crate::sessions::hands::expire_cards(&mut core.reg.lock().unwrap(), at);
    tick(now + 6_000);
    assert!(core.leases("seat").is_empty());
    let rows = || core.helper.menu.lock().unwrap().clone();
    wait_for("the step has its row", || {
        rows()[0]["caller_key"] == json!(id) && rows()[0]["paused"] == false
    });
    leases.settle_op(hold, lease::OpEnd::Ran);
    tick(now + 7_000);
    wait_for("the row goes", || rows() == json!([]));
}

#[test]
fn a_budget_counts_for_the_app_however_its_name_is_written() {
    let (core, bot) = seated("smooth");
    started(core.use_app("seat", CALC));
    core.spend_to("seat", 100);
    core.done("seat");
    let terms = lease::Terms {
        profile: nunchiro_vocab::HandsProfile::Smooth,
        read_text: false,
        auto: true,
        bot: Some(bot),
        who: Some("Mira".into()),
        app_name: "Calculator".into(),
    };
    lease::ensure_kill_switch_armed(&core.home, &crate::hands::gate::Authority::Owner).unwrap();
    let (id, app) = (core.id("seat"), CALC.to_uppercase());
    let now = crate::queue::now_ms();
    let again = lease::for_home(&core.home).grant_auto(&id, &app, "APPLE", &terms, now, || true);
    let lease::Auto::Given(view) = again.unwrap() else {
        panic!("the budget is not spent")
    };
    assert_eq!(view.ops_left, 100);
}

#[test]
fn an_action_given_back_never_lifts_a_lease_above_its_stricter_profile() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    let now = crate::queue::now_ms();
    let reserve = || leases.reserve_op(&id, CALC, "APPLE", now).unwrap();
    let holds = [reserve(), reserve()];
    core.change(json!({ "kind": "profile", "bundle_id": CALC, "profile": "careful" }));
    let left = || core.leases("seat")[0]["ops_left"].clone();
    let aside = left();
    for hold in holds {
        leases.settle_op(hold, lease::OpEnd::NotStarted);
    }
    assert_eq!((aside, left()), (json!(148), json!(150)), "of 150");
    core.done("seat");
    let line = started(core.use_app("seat", CALC));
    assert!(line.contains("150 of 150 actions"), "{line}");
}

/// The core's outbox of one chat. `then` runs once, after the request read that no stop holds and before its lease.
/// Each later call looks, as another chat of the bot could, whether the session holds a lease: `saw` says it did.
struct Midway<'a> {
    core: RegistryOutbox<'a>,
    then: std::sync::Mutex<Option<Box<dyn FnOnce() + 'a>>>,
    peek: Box<dyn Fn() -> bool + 'a>,
    saw: std::sync::atomic::AtomicBool,
}

impl Midway<'_> {
    fn look(&self) {
        if self.then.lock().unwrap().is_none() && (self.peek)() {
            self.saw.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl crate::hands::OutboxBridge for Midway<'_> {
    fn with_stage_tx<T>(
        &self,
        f: impl FnOnce(&mut dyn crate::hands::OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        self.core.with_stage_tx(f)
    }
    fn spend_card(&self, effect_id: &str, op: &str, args_hash: &str) -> Result<String, String> {
        self.core.spend_card(effect_id, op, args_hash)
    }
    fn ask_hands_card(&self, ask: crate::queue::OwnerAsk) -> Result<String, String> {
        self.core.ask_hands_card(ask)
    }
    fn ask_hands_step(
        &self,
        ask: crate::queue::OwnerAsk,
        step: crate::hands::step::NewStep,
    ) -> Result<String, String> {
        self.core.ask_hands_step(ask, step)
    }
    fn own_bot(&self) -> Option<crate::hands::autonomy::OwnBot> {
        self.look();
        self.core.own_bot()
    }
    fn reads_clean(&self) -> bool {
        self.look();
        let then = self.then.lock().unwrap().take();
        if let Some(then) = then {
            then();
        }
        self.core.reads_clean()
    }
}

#[test]
fn a_request_on_its_way_gets_no_lease_once_the_owner_said_stop() {
    let mut got = Vec::new();
    for stop in ["esc", "chat", "everything", "row", "bot", "app"] {
        let (core, bot) = seated("smooth");
        // Another chat works on, so the helper stays armed.
        core.chat("other", json!({}));
        core.yes(&core.card("other", NOTES), false).unwrap();
        if stop == "row" {
            started(core.use_app("seat", CALC));
        }
        let owner = || {
            let frame = match stop {
                "esc" => return core.esc("seat"),
                "chat" => return core.steer("seat", Steer::OwnerStop),
                "everything" => json!({ "op": "hands_lease_revoke" }),
                "row" => {
                    let lease = core.leases("seat")[0]["lease_id"].clone();
                    json!({ "op": "hands_lease_revoke", "lease_id": lease })
                }
                "bot" => {
                    let off =
                        json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "remove" });
                    json!({ "op": "hands_mac_app_change", "change": off })
                }
                _ => json!({ "op": "hands_app_revoke", "bundle_id": CALC }),
            };
            core.window(frame).unwrap();
            lease::ensure_kill_switch_armed(&core.home, &crate::hands::gate::Authority::Owner)
                .unwrap();
        };
        let caller = HandsCaller {
            owner: false,
            owner_window: false,
            under_holder: false,
            core_under_holder: false,
            session_id: Some(core.id("seat")),
            reach: None,
            door: HandsDoor::ByReach { private: true },
            binding_epoch: 1,
            outside_token: false,
            peer_sig_ok: false,
            peer_sig_err: None,
            peer_pid: None,
        };
        let outbox = Midway {
            core: RegistryOutbox {
                sessions: &core.reg,
                caller_key: core.id("seat"),
            },
            then: std::sync::Mutex::new(Some(Box::new(owner))),
            peek: Box::new(|| !core.leases("seat").is_empty()),
            saw: Default::default(),
        };
        let ask = HandsReq::LeaseRequest {
            bundle_id: CALC.into(),
            note: None,
        };
        let reply = crate::hands::handle_request(&core.home, &caller, ask, &outbox);
        assert!(
            outbox.then.lock().unwrap().is_none(),
            "{stop}: it was asked"
        );
        // Not even for a moment: a snapshot of another chat of the bot can take a lease that shows.
        let saw = outbox.saw.load(std::sync::atomic::Ordering::SeqCst);
        match reply {
            Err(e) if core.leases("seat").is_empty() && !saw => {
                assert!(e.contains("step_superseded"), "{stop}: {e}");
            }
            _ => got.push(stop),
        }
    }
    assert!(got.is_empty(), "a lease after the stop: {got:?}");
}

#[test]
fn a_revoked_row_takes_the_lease_that_replaced_it_on_the_way() {
    let (core, _) = seated("smooth");
    started(core.use_app("seat", CALC));
    let row = core.leases("seat")[0]["lease_id"].clone();
    // After the revoke read its row and before the stop stands, the bot is done with the app and starts in it again.
    let (reg, home) = (core.reg.clone(), core.home.clone());
    let token = "token-of-seat";
    lease::set_after_held_under_hook(Box::new(move || {
        let ask = |op: Value| super::door_tests::line_to(&reg, &home, token, op);
        ask(json!({ "op": "hands_lease_done", "bundle_id": CALC })).unwrap();
        let again = ask(json!({ "op": "hands_lease_request", "bundle_id": CALC }));
        assert_eq!(again.unwrap()["data"]["started"], true);
    }));
    let revoke = json!({ "op": "hands_lease_revoke", "lease_id": row });
    core.window(revoke).unwrap();
    assert!(core.leases("seat").is_empty(), "the new lease stays");
    let snapshot = core.snapshot("seat", CALC);
    assert!(snapshot.is_err(), "the new lease still acts: {snapshot:?}");
}

#[test]
fn the_last_action_ends_an_unattended_run_at_once() {
    for verb in ["press", "scroll"] {
        let (core, bot) = seated("smooth");
        core.allow(NOTES, "APPLE", false);
        core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
        core.fire("seat");
        started(core.use_app("seat", CALC));
        core.spend_to("seat", 1);
        core.button("Back");
        if verb == "press" {
            core.press("seat", CALC);
        } else {
            let seen = core.snapshot("seat", CALC).unwrap();
            let scroll = json!({
                "op": "hands_verb", "target": CALC, "snapshot_id": seen["data"]["snapshot_id"],
                "verb": { "verb": "scroll", "down": true },
            });
            core.ask("seat", scroll).unwrap();
        }
        assert!(core.leases("seat").is_empty(), "{verb}");
        assert_eq!(
            core.ends(),
            [HandsEnd::LimitReached],
            "{verb}: told at once"
        );
        assert!(!core.armed(), "{verb}");
        refused(core.use_app("seat", NOTES), HandsRefusalCode::AppDenied);
        assert!(core.leases("seat").is_empty(), "{verb}: no second app");
        assert_eq!(core.digest().len(), 1, "{verb}: told once");
        // The next fire is a new run.
        core.fire("seat");
        started(core.use_app("seat", NOTES));
    }
}

#[test]
fn a_budget_whose_time_is_over_ends_an_unattended_run_too() {
    // Also when its lease was given back before the time was over: its time still counted.
    for returned in [false, true] {
        let (core, bot) = seated("smooth");
        core.fire("seat");
        started(core.use_app("seat", CALC));
        if returned {
            core.done("seat");
            // Another chat keeps the helper armed.
            lease::ensure_kill_switch_armed(&core.home, &crate::hands::gate::Authority::Owner)
                .unwrap();
        }
        let terms = lease::Terms {
            profile: nunchiro_vocab::HandsProfile::Smooth,
            read_text: false,
            auto: true,
            bot: Some(bot),
            who: Some("Mira".into()),
            app_name: "Notes".into(),
        };
        let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
        let later = crate::queue::now_ms() + 121 * 60_000;
        let next = leases.grant_auto(&id, NOTES, "APPLE", &terms, later, || true);
        assert_eq!(next, Err(lease::run_over()), "returned: {returned}");
        assert_eq!(
            leases.check_run(&id),
            Err(lease::run_over()),
            "returned: {returned}"
        );
    }
}

#[test]
fn done_while_the_last_action_runs_still_ends_an_unattended_run() {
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
    // The bot gives the app back while its last action is still with the helper.
    core.done("seat");
    leases.settle_op(hold, lease::OpEnd::Ran);
    assert_eq!(leases.check_run(&id), Err(lease::run_over()));
    refused(core.use_app("seat", NOTES), HandsRefusalCode::AppDenied);
    assert!(core.leases("seat").is_empty(), "no second app");
    assert_eq!(core.ends(), [HandsEnd::LimitReached]);
}

#[test]
fn an_app_added_while_nothing_is_kept_keeps_its_text_off() {
    use crate::hands::authority::tests::keep;
    let (core, bot) = seated("smooth");
    keep(&core.home, false);
    let page = core.change(json!({ "kind": "add", "bundle_id": NOTES }));
    assert_eq!(page["standing"], "unavailable");
    let text = || core.page()["apps"][1]["read_text"].clone();
    assert_eq!(text(), false);
    keep(&core.home, true);
    assert_eq!(core.page()["standing"], "sealed");
    assert_eq!(text(), false, "the box the owner saw was off");
    core.chat("plain", json!({}));
    core.card("plain", NOTES);
    assert_ne!(core.cards()[0]["owner"]["hands"]["wants_read"], true);
    // "Auto" keeps what the page shows.
    core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
    assert_eq!(text(), false);
    core.change(json!({ "kind": "read_text", "bundle_id": NOTES, "on": true }));
    assert_eq!(text(), true);
}

#[path = "hands_stop_tests.rs"]
mod stop;

#[path = "hands_jobs_tests.rs"]
mod jobs;

#[path = "hands_rules_tests.rs"]
mod rules;

#[test]
fn fast_guide_window_only_preview_for_open_step_and_pay() {
    for label in ["Send", "Buy Now $49.99"] {
        let core = trusted();
        core.button(label);
        {
            let mut seen = core.helper.seen.lock().unwrap();
            seen["pid_start_stamp"] = json!("1.2");
            seen["guide_window"] = json!(27);
            seen["guide_pid"] = json!(31);
            seen["element_ring"] =
                json!({"x":10,"y":5,"w":50,"h":20,"window_w":360,"window_h":300});
        }
        let answer = core.press("plain", CALC);
        let card = answer["card"].as_str().unwrap();
        let request = |show: bool| json!({"op":"hands_step_preview","card_id":card,"show":show});
        assert!(core.ask("plain", request(true)).is_err());
        assert!(core.line("", request(true)).is_err());
        assert!(core.window(request(true)).is_ok());
        let preview = core.helper.verbs.lock().unwrap().last().unwrap().clone();
        assert_eq!(preview["window"], 27);
        assert_eq!(preview["pid_start_stamp"], "1.2");
        assert_eq!(preview["ring"]["x"].as_f64(), Some(10.0));
        for absent in ["verb", "text", "cue", "badge"] {
            assert!(preview.get(absent).is_none());
        }
        assert!(core.window(request(false)).is_ok());
        core.steer("plain", Steer::OwnerPrompt);
        assert!(core.window(request(true)).is_err());
    }
}

#[test]
fn fast_batch_agent_entry_budget_and_no_trusted_commit() {
    for label in ["Show more", "Save"] {
        let core = trusted();
        core.button(label);
        let seen = core.snapshot("plain", CALC).unwrap();
        core.spend_to("plain", 1);
        {
            let mut facts = core.helper.seen.lock().unwrap();
            facts["dialog"] = json!(false);
            facts["ok"] = json!(true);
        }
        let step = json!({"verb":"press","index":1});
        let mut req = json!({"op":"hands_batch","bundle_id":CALC,"snapshot_id":seen["data"]["snapshot_id"],
            "steps":[step,step,step],"session_id":"someone-else"});
        assert!(core.ask("plain", req.clone()).is_err());
        req["session_id"] = json!(core.id("plain"));
        let reply = core.ask("plain", req).unwrap();
        let expected = if label == "Save" {
            json!(["stopped", "not_run", "not_run"])
        } else {
            json!(["executed", "stopped", "not_run"])
        };
        assert_eq!(reply["steps"], expected, "{reply}");
        assert!(core.cards().is_empty());
    }
}
