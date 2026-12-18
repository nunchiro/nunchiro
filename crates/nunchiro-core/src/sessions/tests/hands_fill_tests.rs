//! A saved sign-in goes into a field: only with the owner's click, only where the rule lets it, and only once the app
//! is locked for agents. The core never holds a secret, and no session hears which sign-in it was.
use super::super::hands::tests::snapped;
use super::super::hands_steer;
use super::hands_signin_tests::{APP, Fixture, SECRET, lock, process};
use super::*;
use crate::hands::steer::{self, Steer};
use crate::hands::wait::{How, Outcome, Place};
use crate::hands::{broker, latch, lease, live, taint, witness};
use crate::queue::OwnerAsk;
use crate::server::hands::{allow_fill, list_for_card};
use nunchiro_vocab::{FillKind, VaultItem};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply, HandsReq};
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PASSWORD: u32 = 3;
const CODE: u32 = 4;
/// The owner's own name for the sign-in: theirs alone.
const LABEL: &str = "Work-CANARY";
const SITE: &str = "https://chat.example.com";

/// What the app shows and how its helper answers.
struct Page {
    place: Value,
    /// The code field shows what is in it.
    plain: bool,
    witness: char,
    /// The reply to `fill_secret`.
    fills: Result<Value, String>,
    /// The helper has not been opened with Touch ID.
    locked: bool,
    /// Whether the app was locked when the fill came.
    fenced: Option<bool>,
    /// The sign-in makes codes.
    totp: bool,
    /// The page that comes after one more look at the field.
    next: Option<Value>,
    /// When the owner was asked for Touch ID.
    asked_at: u64,
    /// The helper names a form of this field.
    form: bool,
    /// While this job runs, a fill of another session comes and its lock goes again.
    fill_during: &'static str,
    /// The owner hands the app back while they are asked for Touch ID.
    back_at_touch: bool,
}

struct Vault {
    f: Fixture,
    page: Arc<Mutex<Page>>,
}

fn saved(origin: Option<&str>) -> VaultItem {
    VaultItem {
        id: "v1".into(),
        label: LABEL.into(),
        app_bundle_id: APP.into(),
        team_id: "APPLE".into(),
        origin: origin.map(Into::into),
        has_password: true,
        has_totp: true,
        once: false,
        created_at_ms: 1,
        used_at_ms: None,
    }
}

fn web(near: &str, out: &str) -> Value {
    json!({ "electron": true, "web": true, "nearest": near, "outermost": out })
}

impl Vault {
    fn new(tag: &str) -> Self {
        let f = Fixture::speaking(tag, crate::hands::gate::HANDS_ACT_PROTOCOL);
        let page = Arc::new(Mutex::new(Page {
            place: json!({}),
            plain: false,
            witness: 'a',
            fills: Ok(json!({ "ok": true, "kept": true })),
            locked: false,
            fenced: None,
            totp: true,
            next: None,
            asked_at: 0,
            form: false,
            fill_during: "",
            back_at_touch: false,
        }));
        let (home, shown) = (f.home.0.clone(), page.clone());
        let mut screen = lock(&f.screen);
        let pid = screen.app.id() as i32;
        screen.vault = Some(Box::new(move |job| {
            let mut page = lock(&shown);
            let verb = job.args["verb"]["verb"].as_str().unwrap_or(&job.op);
            let check = job.args["precheck"] == json!(true);
            if page.fill_during == if check { "check" } else { verb } {
                broker::for_home(&home).close_app(APP);
            }
            let refused = Err("hands_vault_locked: keychain_locked: confirm it first".to_string());
            let mut at = process(pid);
            let more = page.place.as_object().unwrap().clone();
            at.as_object_mut().unwrap().extend(more);
            match job.op.as_str() {
                "fill_look" => {
                    at["browser"] = json!(false);
                    let secure = !page.plain || job.args["index"] == json!(PASSWORD);
                    at["field"] = json!({
                        "secure": secure, "single_line": !secure, "empty": true,
                        "names": "Code otp", "label": "Code",
                    });
                    at["witness_hash"] = json!(page.witness.to_string().repeat(64));
                    if page.form {
                        at["form"] = json!("f".repeat(64));
                        at["form_window"] = json!(7);
                    }
                    if let Some(next) = page.next.take() {
                        page.place = next;
                    }
                    Some(Ok(at))
                }
                "fill_secret" => {
                    page.fenced = Some(taint::locked(&home, APP));
                    if page.locked {
                        return Some(refused);
                    }
                    Some(page.fills.clone())
                }
                "vault_list" => {
                    let origin = job.args["origin"].as_str();
                    let mut item = saved(origin);
                    item.has_totp = page.totp;
                    Some(Ok(json!({ "items": [item] })))
                }
                "vault_unlock" if page.locked => Some(refused),
                "vault_unlock" => {
                    page.asked_at = queue::now_ms();
                    if page.back_at_touch {
                        assert!(steer::hand_back(&home, "one", APP));
                    }
                    Some(Ok(json!({ "unlocked": true })))
                }
                "code_panel" => Some(Ok(json!({ "shown": true }))),
                "vault_remove" | "vault_wipe" => Some(Err(broker::MAY_HAVE_RUN.into())),
                "secret_sheet" => Some(Ok(json!({ "sheet": "s1", "state": "open" }))),
                _ => None,
            }
        }));
        drop(screen);
        Self { f, page }
    }

    fn request(&self, index: u32, kind: FillKind) -> Result<HandsReply, String> {
        snapped(&self.f.home.0, "one", "snap-1");
        self.f.ask(HandsReq::FillRequest {
            bundle_id: APP.into(),
            snapshot_id: "snap-1".into(),
            index,
            kind,
            note: None,
        })
    }

    fn card(&self, index: u32, kind: FillKind) -> String {
        match self.request(index, kind) {
            Ok(HandsReply::LeaseRequested { card_id, .. }) => card_id,
            other => panic!("the owner is asked: {other:?}"),
        }
    }

    fn allow(&self, card: &str, item: &str) -> Result<HandsReply, String> {
        allow_fill(&self.f.sessions, &AtomicBool::new(false), card, item)
    }

    /// The owner picks the sign-in, and the fill ends.
    fn click(&self, card: &str) -> Outcome {
        let place = Place::take(&self.f.home.0, "one", card).unwrap();
        self.allow(card, "v1").unwrap();
        place.wait(Duration::from_secs(20)).unwrap()
    }

    fn fills(&self) -> Vec<Value> {
        self.f.jobs("fill_secret")
    }

    fn locked(&self) -> bool {
        taint::locked(&self.f.home.0, APP)
    }
}

#[test]
fn a_click_fills_once_behind_the_lock_and_the_core_learns_no_secret() {
    let v = Vault::new("fill-once");
    let card = v.card(PASSWORD, FillKind::Password);
    let items = v.f.cards();
    assert_eq!(items[0].text, "put a saved password in TextEdit");
    assert!(v.fills().is_empty() && !v.locked(), "a card fills nothing");

    let HandsReply::VaultList { items } = list_for_card(&v.f.sessions, &v.f.home.0, &card).unwrap()
    else {
        panic!("the names on the card");
    };
    assert_eq!(items[0].label, LABEL);

    let told = v.click(&card);
    assert_eq!(told.how, How::Yes, "{}", told.line);
    assert!(
        !told.line.contains(LABEL) && !told.line.contains("v1"),
        "{}",
        told.line
    );
    let fills = v.fills();
    assert_eq!(fills.len(), 1);
    assert_eq!(fills[0]["item"], "v1");
    assert_eq!(fills[0]["approved"], true);
    assert_eq!(fills[0]["expected_witness_hash"], "a".repeat(64));
    assert_eq!(
        fills[0]["pid"],
        process(lock(&v.f.screen).app.id() as i32)["pid"]
    );
    assert_eq!(
        lock(&v.page).fenced,
        Some(true),
        "the lock is there before the secret"
    );
    assert_eq!(
        v.f.jobs("sign_in_drain").len(),
        1,
        "and the live picture is off"
    );
    assert!(v.locked(), "and it stays");
    assert!(v.f.cards().is_empty());
    assert!(v.allow(&card, "v1").is_err(), "a click is for one fill");
    assert_eq!(v.fills().len(), 1);
    let home = &v.f.home.0;
    assert_eq!(
        lease::for_home(home).list(Some("one"), queue::now_ms())[0].ops_left,
        lease::LEASE_OPS - 1
    );
    // Neither the name of the sign-in nor its number is written anywhere.
    for file in std::fs::read_dir(home).unwrap().flatten() {
        let bytes = std::fs::read(file.path()).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(LABEL), "{:?}", file.path());
    }
}

/// One click covers the password and the code of the same sign-in, each once.
#[test]
fn one_click_covers_the_code_of_the_same_sign_in_for_two_minutes() {
    let v = Vault::new("fill-attempt");
    lock(&v.page).place = web(SITE, SITE);
    let code = || v.request(CODE, FillKind::Code);
    let by_itself = |r: Result<HandsReply, String>| match r {
        Ok(HandsReply::VerbResult { data, .. }) => data["answer"] == "yes",
        Ok(HandsReply::LeaseRequested { card_id, .. }) => {
            v.f.answer(&card_id, queue::Answer::Deny).unwrap();
            false
        }
        other => panic!("{other:?}"),
    };
    let sign_in = || v.click(&v.card(PASSWORD, FillKind::Password));

    assert_eq!(sign_in().how, How::Yes);
    assert!(by_itself(code()), "the code of this sign-in");
    let filled = v.fills();
    assert_eq!(
        (
            &filled[1]["kind"],
            &filled[1]["approved"],
            &filled[1]["origin"]
        ),
        (&json!("code"), &json!(false), &json!(SITE))
    );
    assert!(!by_itself(code()), "and only one");

    sign_in();
    assert!(
        !by_itself(v.request(PASSWORD, FillKind::Password)),
        "not the password again"
    );
    for end in [Steer::Moved, Steer::OwnerStop, Steer::Takeover] {
        sign_in();
        hands_steer::steered(&mut lock(&v.f.sessions), "one", end);
        hands_steer::steered(&mut lock(&v.f.sessions), "one", Steer::OwnerPrompt);
        assert!(!by_itself(code()), "{end:?}");
    }
    sign_in();
    lock(&v.page).place = web("https://other.example.com", "https://other.example.com");
    assert!(!by_itself(code()), "another address");
    lock(&v.page).place = web(SITE, SITE);
    assert!(!by_itself(code()), "and the click is gone for good");

    sign_in();
    lock(&v.page).plain = true;
    let before = v.fills().len();
    let card = v.card(CODE, FillKind::Code);
    assert_eq!(
        v.fills().len(),
        before,
        "a field that shows its text waits for its own click"
    );
    assert!(matches!(
        &v.f.cards()[0].owner,
        Some(OwnerAsk::HandsFill { plain: true, .. })
    ));
    v.click(&card);
    assert_eq!(v.fills().last().unwrap()["plain"], true);
}

/// What an answer to a request of the session was: the field was filled, nothing was filled, or the owner is asked.
fn answer(v: &Vault, index: u32, kind: FillKind) -> &'static str {
    match v.request(index, kind) {
        Ok(HandsReply::VerbResult { data, .. }) if data["answer"] == "yes" => "filled",
        Ok(HandsReply::VerbResult { .. }) => "not now",
        Ok(HandsReply::LeaseRequested { card_id, .. }) => {
            v.f.answer(&card_id, queue::Answer::Deny).unwrap();
            "asked"
        }
        other => panic!("{other:?}"),
    }
}

/// A click for a password covers the code that comes after it, and nothing else does.
#[test]
fn only_the_last_password_click_covers_a_code() {
    type Step = fn(&Vault);
    fn not_ready() -> Result<Value, String> {
        Ok(json!({ "handoff": true, "reason": "code_not_ready" }))
    }
    let password: Step = |v| drop(v.click(&v.card(PASSWORD, FillKind::Password)));
    let rows: &[(&str, &[Step], FillKind, &str)] = &[
        ("its code", &[password], FillKind::Code, "filled"),
        (
            "a password after the click for a code",
            &[|v| drop(v.click(&v.card(CODE, FillKind::Code)))],
            FillKind::Password,
            "asked",
        ),
        (
            "a code after a click for a sign-in without one",
            &[
                password,
                |v| lock(&v.page).totp = false,
                password,
                |v| lock(&v.page).totp = true,
            ],
            FillKind::Code,
            "asked",
        ),
        (
            "a code after a later click that filled nothing",
            &[
                password,
                |v| lock(&v.page).fills = not_ready(),
                password,
                |v| lock(&v.page).fills = Ok(json!({ "ok": true, "kept": true })),
            ],
            FillKind::Code,
            "asked",
        ),
        (
            "a code after the page changed under the one before",
            &[password, |v| {
                lock(&v.page).next = Some(web("https://b.example.com", "https://b.example.com"));
                assert_eq!(answer(v, CODE, FillKind::Code), "not now");
                lock(&v.page).place = web(SITE, SITE);
            }],
            FillKind::Code,
            "asked",
        ),
        (
            "a code after the helper saw another page",
            &[password, |v| {
                lock(&v.page).fills = Ok(json!({ "handoff": true, "reason": "address_changed" }));
                assert_eq!(answer(v, CODE, FillKind::Code), "not now");
                lock(&v.page).fills = Ok(json!({ "ok": true, "kept": true }));
            }],
            FillKind::Code,
            "asked",
        ),
        (
            "a code that was not ready a moment ago",
            &[password, |v| {
                lock(&v.page).fills = not_ready();
                assert_eq!(answer(v, CODE, FillKind::Code), "not now");
                lock(&v.page).fills = Ok(json!({ "ok": true, "kept": true }));
            }],
            FillKind::Code,
            "filled",
        ),
    ];
    let wrong: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(n, (what, steps, kind, want))| {
            let v = Vault::new(&format!("fill-cover-{n}"));
            lock(&v.page).place = web(SITE, SITE);
            steps.iter().for_each(|step| step(&v));
            let index = match kind {
                FillKind::Password => PASSWORD,
                FillKind::Code => CODE,
            };
            let got = answer(&v, index, *kind);
            (got != *want).then(|| format!("{what}: {got}, not {want}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The two minutes start with the click, before Touch ID, and the helper hears when they end.
#[test]
fn the_click_ends_two_minutes_after_it_was_made() {
    let v = Vault::new("fill-clock");
    v.click(&v.card(PASSWORD, FillKind::Password));
    assert_eq!(answer(&v, CODE, FillKind::Code), "filled");
    let asked_at = lock(&v.page).asked_at;
    let fills = v.fills();
    let until = fills[0]["until_ms"].as_u64().expect("a click has an end");
    assert!(
        until <= asked_at + crate::hands::fill::ATTEMPT_MS,
        "{until}"
    );
    assert_eq!(
        fills[1]["until_ms"], until,
        "the code is under the same click"
    );
    assert_eq!(fills[0]["field_names"], "Code otp", "what the rule judged");
}

/// What a code field shows can stay on the screen as text when the field is gone, so nothing ends that lock by itself.
#[test]
fn a_code_that_shows_leaves_a_lock_without_a_form() {
    let v = Vault::new("fill-form");
    lock(&v.page).form = true;
    let form = |v: &Vault| taint::locks(&v.f.home.0).unwrap()[0].form.is_some();
    v.click(&v.card(PASSWORD, FillKind::Password));
    assert!(form(&v), "a password field that was read");
    lock(&v.page).plain = true;
    v.click(&v.card(CODE, FillKind::Code));
    assert!(
        !form(&v),
        "a code that shows ends the proof of the lock before it"
    );
    taint::clear(&v.f.home.0, APP).unwrap();
    v.click(&v.card(CODE, FillKind::Code));
    assert!(v.locked() && !form(&v), "and its own lock has none");
}

/// A read or an act that was let in before a fill gives nothing out after it, also when the lock of the fill is gone
/// again and the app looks open.
#[test]
fn what_was_let_in_before_a_fill_ends_with_it() {
    let window = || "1".to_string();
    let verbs = [
        (
            "snapshot",
            HandVerb::Snapshot {
                window: window(),
                tree: false,
            },
        ),
        ("windows", HandVerb::Windows { app: APP.into() }),
        ("screenshot", HandVerb::Screenshot { window: window() }),
        ("check", HandVerb::Press { index: 1 }),
        ("scroll", HandVerb::Scroll { down: true }),
    ];
    let mut wrong = Vec::new();
    for (job, verb) in verbs {
        let v = Vault::new(&format!("fill-ticket-{job}"));
        lock(&v.page).fill_during = job;
        let data = v.f.verb(verb);
        let held = data["reason"] == json!("would_show_secret") || job == "scroll";
        let kept = witness::latest(&v.f.home.0, queue::now_ms()).is_some();
        if !held || kept || data.to_string().contains(SECRET) || !v.f.jobs("press").is_empty() {
            wrong.push(format!("{job}: kept a picture: {kept}, told {data}"));
        }
    }
    let v = Vault::new("fill-ticket-owner");
    for (job, req) in [
        (
            "witness_pick",
            HandsReq::WitnessPick {
                bundle_id: APP.into(),
                window_id: None,
            },
        ),
        (
            "live_stream_start",
            HandsReq::LiveStreamStart {
                bundle_id: APP.into(),
                window_id: None,
            },
        ),
    ] {
        lock(&v.page).fill_during = job;
        let told = v.f.owner(req);
        let kept = witness::latest(&v.f.home.0, queue::now_ms()).is_some()
            || live::for_home(&v.f.home.0).stream_gen(APP).is_some();
        if kept
            || !told
                .as_ref()
                .is_err_and(|e| e.contains("would_show_secret"))
        {
            wrong.push(format!("{job}: kept a picture: {kept}, told {told:?}"));
        }
    }
    let b = broker::for_home(&v.f.home.0);
    let ticket = b.app_ticket(APP);
    v.click(&v.card(PASSWORD, FillKind::Password));
    if b.if_open(&ticket, || ()).is_some() {
        wrong.push("a fill ends what was let in before it".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The helper ended since the click: the vault is shut, so the owner is asked again.
#[test]
fn a_shut_vault_asks_the_owner_and_locks_nothing() {
    let v = Vault::new("fill-shut");
    v.click(&v.card(PASSWORD, FillKind::Password));
    taint::clear(&v.f.home.0, APP).unwrap();
    lock(&v.page).locked = true;
    let card = v.card(CODE, FillKind::Code);
    assert!(!v.locked(), "nothing was filled");
    let told = v.allow(&card, "v1").unwrap_err();
    assert_eq!(
        HandsRefusalCode::parse(&told),
        Some(HandsRefusalCode::VaultLocked)
    );
    assert_eq!(v.f.cards().len(), 1, "the card stays");
    lock(&v.page).locked = false;
    assert_eq!(v.click(&card).how, How::Yes);
}

#[test]
fn a_place_where_nothing_may_be_filled_gets_no_card_and_no_lock() {
    let v = Vault::new("fill-place");
    for (place, word) in [
        (web("http://a.com", "http://a.com"), "address_not_encrypted"),
        (
            web("https://a.com", "https://b.com"),
            "frame_origin_mismatch",
        ),
        (json!({ "electron": true, "web": true }), "address_unread"),
        (json!({ "electron": true }), "address_unread"),
        (
            json!({ "web": true, "nearest": SITE, "outermost": SITE }),
            "embedded_page_by_hand",
        ),
    ] {
        lock(&v.page).place = place;
        let told = v.request(PASSWORD, FillKind::Password).unwrap_err();
        assert!(told.contains(word), "{word}: {told}");
    }
    lock(&v.page).place = json!({});
    lock(&v.page).plain = true;
    crate::hands::allowlist::AllowlistStore::with_lock(&v.f.home.0, |s| {
        s.allow(APP, "APPLE", false, true, 1).map(|_| ())
    })
    .unwrap();
    let told = v.request(PASSWORD, FillKind::Password).unwrap_err();
    assert!(told.contains("browser_by_hand"), "{told}");
    assert!(v.f.cards().is_empty() && v.fills().is_empty() && !v.locked());
}

/// What was true when the owner was asked is read again after their click.
#[test]
fn a_field_or_page_that_changed_since_the_card_gets_nothing() {
    let v = Vault::new("fill-changed");
    let change = |what: &str, of: &dyn Fn(&mut Page)| {
        let card = v.card(CODE, FillKind::Code);
        of(&mut lock(&v.page));
        let told = v.click(&card);
        assert_eq!(told.how, How::No, "{what}: {}", told.line);
        assert!(v.fills().is_empty() && !v.locked(), "{what}");
        told.line
    };
    change("another field", &|p| p.witness = 'b');
    change("it shows its text now", &|p| p.plain = true);
    let moved = change("another page", &|p| p.place = web(SITE, SITE));
    assert!(moved.contains("address_changed"), "{moved}");
    let card = v.card(CODE, FillKind::Code);
    let wrong = v.allow(&card, "v2").unwrap_err();
    assert!(wrong.contains("no_such_item"), "{wrong}");
    hands_steer::steered(&mut lock(&v.f.sessions), "one", Steer::OwnerStop);
    assert!(v.allow(&card, "v1").is_err(), "the stop closed the card");
    assert!(v.fills().is_empty() && v.f.cards().is_empty());
}

/// The lock goes only when it is sure that nothing was written.
#[test]
fn a_fill_that_may_have_run_keeps_the_lock() {
    let v = Vault::new("fill-unsure");
    let handoff = |reason: &str| Ok(json!({ "handoff": true, "reason": reason }));
    for (reply, how, stays) in [
        (handoff("code_not_ready"), How::No, false),
        (Ok(json!({ "ok": true, "kept": false })), How::Unsure, true),
        (handoff("may_have_run"), How::Unsure, true),
        (
            Err("hands_handoff: the helper broke".into()),
            How::Unsure,
            true,
        ),
    ] {
        let _ = taint::clear(&v.f.home.0, APP);
        lock(&v.page).fills = reply.clone();
        let told = v.click(&v.card(PASSWORD, FillKind::Password));
        assert_eq!(
            (told.how, v.locked()),
            (how, stays),
            "{reply:?}: {}",
            told.line
        );
    }
    // A lock that was there before is not this fill's to end.
    lock(&v.page).fills = handoff("code_not_ready");
    v.click(&v.card(PASSWORD, FillKind::Password));
    assert!(v.locked());
}

#[test]
fn a_fill_card_has_no_plain_yes_and_a_session_cannot_reach_the_vault() {
    let v = Vault::new("fill-doors");
    let card = v.card(PASSWORD, FillKind::Password);
    for answer in [queue::Answer::AllowOnce, queue::Answer::Choose { index: 0 }] {
        v.f.answer(&card, answer).unwrap_err();
    }
    let window = [
        HandsReq::SecretSheet {
            session_id: "one".into(),
            bundle_id: APP.into(),
        },
        HandsReq::SecretSheetState { sheet: "s1".into() },
        HandsReq::CodePanel {
            session_id: "one".into(),
            bundle_id: APP.into(),
            item: "v1".into(),
        },
        HandsReq::VaultList { card_id: None },
        HandsReq::VaultRemove { id: "v1".into() },
        HandsReq::VaultWipe,
        HandsReq::FillAllow {
            card_id: card.clone(),
            item: "v1".into(),
        },
    ];
    for req in window {
        assert!(crate::hands::is_owner_window_op(&req), "{req:?}");
        assert_eq!(req.access().owner, nunchiro_vocab::OwnerAccess::WindowOnly);
        v.f.ask(req.clone()).expect_err(req.op_name());
    }
    assert!(v.fills().is_empty());
    v.f.answer(&card, queue::Answer::Deny).unwrap();
    assert!(v.f.cards().is_empty());
}

fn show_code(v: &Vault) -> Result<HandsReply, String> {
    v.f.owner(HandsReq::CodePanel {
        session_id: "one".into(),
        bundle_id: APP.into(),
        item: "v1".into(),
    })
}

fn open_sheet(v: &Vault, session_id: &str, bundle_id: &str) -> Result<HandsReply, String> {
    v.f.owner(HandsReq::SecretSheet {
        session_id: session_id.into(),
        bundle_id: bundle_id.into(),
    })
}

/// The helper's own windows are for an open card of this chat and this app, and not while the owner stopped either.
#[test]
fn the_helper_shows_a_window_only_for_an_open_card() {
    let v = Vault::new("fill-windows");
    let opened = |v: &Vault| v.f.jobs("secret_sheet").len() + v.f.jobs("code_panel").len();
    let mut wrong = Vec::new();
    let mut no = |what: &str, told: Result<HandsReply, String>, before: usize| {
        if told.is_ok() || opened(&v) != before {
            wrong.push(format!("{what}: {told:?}"));
        }
    };
    no("no card", open_sheet(&v, "one", APP), 0);
    v.f.take_over().unwrap();
    no("a Takeover nobody asked for", show_code(&v), 0);
    steer::hand_back(&v.f.home.0, "one", APP);
    hands_steer::steered(&mut lock(&v.f.sessions), "one", Steer::OwnerPrompt);
    taint::clear(&v.f.home.0, APP).unwrap();

    let card = v.card(PASSWORD, FillKind::Password);
    let now = opened(&v);
    no("another chat", open_sheet(&v, "two", APP), now);
    no("another app", open_sheet(&v, "one", "com.apple.Notes"), now);
    open_sheet(&v, "one", APP).unwrap();
    let now = opened(&v);
    for stop in [
        latch::LatchScope::Session("one".into()),
        latch::LatchScope::App(APP.into()),
    ] {
        latch::set(&v.f.home.0, std::slice::from_ref(&stop)).unwrap();
        no("a sheet under a stop", open_sheet(&v, "one", APP), now);
        no(
            "the names under a stop",
            list_for_card(&v.f.sessions, &v.f.home.0, &card),
            now,
        );
        std::fs::remove_file(v.f.home.0.join(latch::LATCH_FILE)).unwrap();
    }
    assert!(list_for_card(&v.f.sessions, &v.f.home.0, &card).is_ok());
    std::fs::write(v.f.home.0.join(latch::MARKER_FILE), "").unwrap();
    no(
        "the names after the helper stopped",
        list_for_card(&v.f.sessions, &v.f.home.0, &card),
        now,
    );
    if !v.f.cards().is_empty() {
        wrong.push("the helper's stop closes the card".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The owner gave the app back while Touch ID waited: an agent can look at it again, so no code comes up.
#[test]
fn a_code_does_not_come_up_after_the_hand_back() {
    let v = Vault::new("fill-panel-back");
    v.f.ask_sign_in(None).unwrap();
    v.f.take_over().unwrap();
    lock(&v.page).back_at_touch = true;
    let told = show_code(&v);
    assert!(v.f.jobs("code_panel").is_empty(), "{told:?}");
    assert!(told.unwrap_err().contains("only while you work"));
}

/// Nobody can say whether the keychain deleted it: the owner must not read that nothing happened.
#[test]
fn a_delete_without_an_answer_stays_uncertain() {
    let v = Vault::new("fill-delete");
    for req in [
        HandsReq::VaultRemove { id: "v1".into() },
        HandsReq::VaultWipe,
    ] {
        let told = v.f.owner(req.clone()).unwrap_err();
        assert!(told.starts_with("hands_handoff: may_have_run: "), "{told}");
    }
}

#[test]
fn a_code_is_shown_only_while_the_owner_has_the_app() {
    let v = Vault::new("fill-panel");
    let show = || show_code(&v);
    assert!(show().is_err());
    let card = v.f.ask_sign_in(None).unwrap();
    v.f.take_over().unwrap();
    show().unwrap();
    assert!(list_for_card(&v.f.sessions, &v.f.home.0, &card).is_ok());
    assert!(
        v.request(CODE, FillKind::Code).is_err(),
        "the owner is at it"
    );
    assert!(steer::taken_by(&v.f.home.0, "one", APP).is_some());
    let opened = open_sheet(&v, "one", APP);
    assert!(
        matches!(opened, Ok(HandsReply::SecretSheet { .. })),
        "{opened:?}"
    );
    assert_eq!(v.f.jobs("secret_sheet")[0]["session"], "one");
}

/// While another live lease keeps `kill_switch_ready == true` and an unsaved stop activates `Standing::Shut`,
/// approving a `Lease`, `Step`, or `HandsFill` card must be refused WITHOUT spending the card and WITHOUT
/// clearing `Standing::Shut` via `allow_again`.
#[test]
fn unsaved_stop_refuses_lease_step_and_fill_cards_without_spending_or_clearing_shut() {
    use crate::server::hands::{allow_lease, answer_page};
    use std::os::unix::fs::PermissionsExt;

    let v = Vault::new("fill-unsaved-shut");
    let home = v.f.home.0.clone();
    // Create an open HandsFill card and an open Step card for chat "one", plus a Lease card for chat "four".
    let fill_card = v.card(PASSWORD, FillKind::Password);
    let step_card = {
        let mut s = lock(&v.f.sessions);
        let witness = crate::hands::step::LiveElementWitness {
            app_name: Some("TextEdit".into()),
            window_title: "Draft".into(),
            role: "AXButton".into(),
            title: "Send".into(),
            label: "Send".into(),
            ..Default::default()
        };
        let verb = HandVerb::Press { index: 1 };
        let ask = crate::hands::step::build_step_card(
            "one",
            APP,
            "APPLE",
            Some("snap-1".into()),
            &verb,
            &witness,
            "a".repeat(64),
            None,
        );
        let new_step = crate::hands::step::NewStep {
            session_id: "one".into(),
            bundle_id: APP.into(),
            team_id: "APPLE".into(),
            snapshot_id: "snap-1".into(),
            act: crate::hands::step::StepAct::Verb(verb),
            state_hash: "a".repeat(64),
            stamp: steer::stamp(&home, "one"),
        };
        crate::hands::step::raise(&mut s.queue, "one", ask, new_step, queue::now_ms()).unwrap()
    };
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.Notes", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let lease_card = {
        let mut s = lock(&v.f.sessions);
        let ask =
            crate::hands::step::build_lease_card("four", "com.apple.Notes", "APPLE", None, None);
        s.queue.ask_owner("four", ask).unwrap()
    };
    // Grant a live lease to chat "three" (keeps kill_switch_ready == true) and chat "two" (which we revoke).
    let leases = lease::for_home(&home);
    let now = queue::now_ms();
    leases.set_kill_switch_ready(true);
    leases
        .grant("three", "com.apple.Preview", "APPLE", now)
        .unwrap();
    let two_lease = leases
        .grant("two", "com.apple.Notes", "APPLE", now)
        .unwrap();

    // Make home read-only and revoke chat "two" -> Standing::Shut (unsaved), while kill_switch_ready stays true.
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o500)).unwrap();
    let revoke_res = v.f.owner(HandsReq::LeaseRevoke {
        lease_id: Some(two_lease.lease_id),
        session_id: None,
        bundle_id: None,
    });
    assert!(
        revoke_res.is_err(),
        "revoke on read-only home must fail to save"
    );
    assert!(
        leases.is_kill_switch_ready(),
        "chat three keeps kill_switch_ready == true"
    );
    assert!(matches!(latch::standing(&home), latch::Standing::Shut(_)));

    let stopping = AtomicBool::new(false);
    // 1. Approving Lease card must fail without spending the card or granting a lease.
    let lease_err = allow_lease(&v.f.sessions, &stopping, lease_card.clone(), false).unwrap_err();
    assert!(
        lease_err.contains("not saved"),
        "Lease approval must fail with unsaved stop: {lease_err}"
    );
    assert!(
        lock(&v.f.sessions)
            .queue
            .owner_decision(&lease_card)
            .is_some(),
        "Lease card must stay unspent"
    );
    assert!(
        leases.list(Some("four"), queue::now_ms()).is_empty(),
        "chat four must get no lease"
    );

    // 2. Approving Step card must fail without spending the card.
    let step_err = answer_page(
        &v.f.sessions,
        &stopping,
        true,
        crate::sessions::hands::yes_request(step_card.clone()),
    )
    .unwrap_err();
    assert!(
        step_err.contains("not saved"),
        "Step approval must fail with unsaved stop: {step_err}"
    );
    assert!(
        lock(&v.f.sessions)
            .queue
            .owner_decision(&step_card)
            .is_some(),
        "Step card must stay unspent"
    );

    // 3. Approving HandsFill card must fail without spending the card.
    let fill_err = v.allow(&fill_card, "v1").unwrap_err();
    assert!(
        fill_err.contains("not saved"),
        "HandsFill approval must fail with unsaved stop: {fill_err}"
    );
    assert!(
        lock(&v.f.sessions)
            .queue
            .owner_decision(&fill_card)
            .is_some(),
        "HandsFill card must stay unspent"
    );

    // 4. Direct `allow_again` while home is unwritable must NOT clear Standing::Shut.
    latch::allow_again(&home, "two", "com.apple.Notes");
    assert!(
        matches!(latch::standing(&home), latch::Standing::Shut(_)),
        "allow_again on unwritable home must NOT clear Standing::Shut"
    );

    let _ = std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700));
}
