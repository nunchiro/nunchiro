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
                core.steer("seat", Steer::OwnerStop);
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
fn an_unanswered_request_of_a_scheduled_bot_shows_in_the_digest() {
    let (core, bot) = seated("smooth");
    core.change(json!({ "kind": "bot", "bundle_id": CALC, "bot": bot, "start": "ask" }));
    core.fire("seat");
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
    // The approved step runs on its own thread.
    for _ in 0..500 {
        if rules()[0]["name"] == "Zorble" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(rules()[0]["name"], "Zorble");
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
