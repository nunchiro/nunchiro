//! Who gets through the Hands door and what it opens, asked as an agent asks: one JSON line on `core.sock`. The owner
//! answers as the window does: one JSON frame.
use super::*;
use crate::api::{AgentKind, Request, StartSession};
use crate::caps::WebReach;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) const NOTES: &str = "com.apple.Notes";
pub(super) const CALC: &str = "com.apple.calculator";
const CHROME: &str = "com.google.Chrome";

/// Runs right before the helper answers a job, with the job's name.
pub(super) type Hook = Box<dyn FnMut(&str) + Send>;

/// A helper that knows three apps. It keeps the arguments of every verb.
pub(super) struct Helper {
    pub(super) hook: Arc<Mutex<Option<Hook>>>,
    /// What a verb gives back besides its snapshot.
    pub(super) seen: Arc<Mutex<Value>>,
    pub(super) verbs: Arc<Mutex<Vec<Value>>>,
    /// What the menu bar item shows.
    pub(super) menu: Arc<Mutex<Value>>,
    team: Arc<Mutex<String>>,
    identified: Arc<Mutex<Vec<String>>>,
    end: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Helper {
    fn start(home: &Path) -> Self {
        let b = crate::hands::broker::for_home(home);
        let verbs: Arc<Mutex<Vec<Value>>> = Arc::default();
        let identified: Arc<Mutex<Vec<String>>> = Arc::default();
        let team = Arc::new(Mutex::new("APPLE".to_string()));
        let end = Arc::new(AtomicBool::new(false));
        let hook: Arc<Mutex<Option<Hook>>> = Arc::default();
        let seen = Arc::new(Mutex::new(json!({})));
        let menu: Arc<Mutex<Value>> = Arc::default();
        let thread = {
            let menu = menu.clone();
            let (b, verbs, end) = (b.clone(), verbs.clone(), end.clone());
            let (hook, seen) = (hook.clone(), seen.clone());
            let (team, identified) = (team.clone(), identified.clone());
            std::thread::spawn(move || {
                while !end.load(Ordering::SeqCst) {
                    let wait = Duration::from_millis(20);
                    let Some(job) = b.next_with_protocol(None, vec![], Some(9), wait) else {
                        continue;
                    };
                    if job.op == "menu_status" {
                        *menu.lock().unwrap() = job.args["rows"].clone();
                    }
                    if job.id == 0 {
                        continue;
                    }
                    if let Some(hook) = hook.lock().unwrap().as_mut() {
                        hook(&job.op);
                    }
                    let reply = match job.op.as_str() {
                        "app_identify" => {
                            let id = job.args["bundle_id"].as_str().unwrap().to_string();
                            identified.lock().unwrap().push(id.clone());
                            let name = id.rsplit('.').next().unwrap().to_string();
                            json!({
                                "bundle_id": id, "app_name": name, "maker": "Apple",
                                "team_id": *team.lock().unwrap(),
                                "electron": false, "browser": false,
                            })
                        }
                        "guide_preview" => {
                            verbs.lock().unwrap().push(job.args);
                            json!({"ok":true})
                        }
                        "hands_verb" => {
                            verbs.lock().unwrap().push(job.args);
                            let mut out = json!({ "snapshot_id": "snap-1", "elements": [] });
                            let more = seen.lock().unwrap().as_object().unwrap().clone();
                            out.as_object_mut().unwrap().extend(more);
                            out
                        }
                        _ => json!({ "armed": true }),
                    };
                    b.done(job.id, Ok(reply)).unwrap();
                }
            })
        };
        assert!(b.wait_until_attached(Duration::from_secs(5)));
        Self {
            hook,
            seen,
            verbs,
            menu,
            team,
            identified,
            end,
            thread: Some(thread),
        }
    }
}

impl Helper {
    /// The helper is gone, for a test that brings its own.
    pub(super) fn stop(&mut self) {
        self.end.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) struct Core {
    pub(super) home: PathBuf,
    pub(super) reg: Registry,
    pub(super) helper: Helper,
    /// The session id of each chat, by the name the test gave it.
    ids: Mutex<BTreeMap<String, String>>,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

pub(super) fn reach(private: bool, hands: bool) -> Reach {
    Reach {
        private,
        web: WebReach::None,
        hands,
    }
}

impl Core {
    /// A core as it is after an install: no setting was touched.
    pub(super) fn new() -> Self {
        let home = std::env::temp_dir().join(format!("hd-{}", crate::store::new_id().unwrap()));
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        let reg: Registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
        let helper = Helper::start(&home);
        let ids = Mutex::default();
        Self {
            home,
            reg,
            helper,
            ids,
        }
    }

    /// A running Claude chat the test calls `name`, whose record also holds `more`.
    pub(super) fn chat(&self, name: &str, mut more: Value) {
        let mut reg = self.reg.lock().unwrap();
        let args = ["/bin/sh", "-c", "exec /bin/sleep 60"];
        let mut launch = reg
            .launch(StartSession {
                account: None,
                kind: AgentKind::Shell,
                project: self.home.clone(),
                worktree: false,
                label: String::new(),
                args: args.map(String::from).to_vec(),
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .prepare()
            .unwrap();
        let id = reg.start(&launch).unwrap().id;
        launch.committed = true;
        for link in ["parent", "side_parent"] {
            if let Some(known) = more[link].as_str().and_then(|n| self.ids().get(n).cloned()) {
                more[link] = json!(known);
            }
        }
        more.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        if more.get("kind").is_none() {
            more["kind"] = json!("claude");
        }
        let token = format!("token-of-{name}");
        crate::sessions::hands::tests::recast_entry(&mut reg, &id, &more, &token);
        self.ids().insert(name.into(), id);
    }

    pub(super) fn ids(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, String>> {
        self.ids.lock().unwrap()
    }

    pub(super) fn id(&self, name: &str) -> String {
        self.ids()[name].clone()
    }

    pub(super) fn bot(&self, id: &str, reach: Reach) {
        crate::team::reach::save(&self.home, id, reach).unwrap();
    }

    pub(super) fn allow(&self, bundle: &str, team: &str, browser: bool) {
        crate::hands::allowlist::AllowlistStore::with_lock(&self.home, |s| {
            s.allow(bundle, team, false, browser, 1_000).map(drop)
        })
        .unwrap();
    }

    pub(super) fn line(&self, token: &str, request: Value) -> Result<Value, String> {
        line_to(&self.reg, &self.home, token, request)
    }

    pub(super) fn ask(&self, id: &str, request: Value) -> Result<Value, String> {
        self.line(&format!("token-of-{id}"), request)
    }

    pub(super) fn use_app(&self, id: &str, bundle: &str) -> Result<Value, String> {
        self.ask(
            id,
            json!({ "op": "hands_lease_request", "bundle_id": bundle }),
        )
    }

    pub(super) fn card(&self, id: &str, bundle: &str) -> String {
        self.use_app(id, bundle).unwrap()["card_id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    pub(super) fn snapshot(&self, id: &str, bundle: &str) -> Result<Value, String> {
        let verb = json!({ "verb": "snapshot", "window": "main", "tree": false });
        self.ask(
            id,
            json!({ "op": "hands_verb", "target": bundle, "verb": verb }),
        )
    }

    /// The cards on the owner's list, as the window reads them.
    pub(super) fn cards(&self) -> Vec<Value> {
        let items = self.reg.lock().unwrap().queue.owner_items();
        items
            .iter()
            .map(|i| serde_json::to_value(i).unwrap())
            .collect()
    }

    /// One frame from the window on this Mac.
    pub(super) fn window(&self, request: Value) -> Result<Value, String> {
        let frame = json!({ "id": 1, "request": request }).to_string();
        let out = crate::http::wire_domains::try_handle_window_frame(&frame, &self.reg, &self.home)
            .unwrap();
        match out["response"].get("Ok") {
            Some(ok) => Ok(ok.clone()),
            None => Err(out["response"]["Err"].as_str().unwrap().to_string()),
        }
    }

    pub(super) fn yes(&self, card: &str, read_text: bool) -> Result<Value, String> {
        self.window(json!({ "op": "hands_lease_allow", "card_id": card, "read_text": read_text }))
    }

    pub(super) fn recorded_reach(&self, id: &str) -> Option<Reach> {
        self.reg
            .lock()
            .unwrap()
            .session_meta(&self.id(id))
            .unwrap()
            .reach
    }

    /// What the core told the chat.
    pub(super) fn heard(&self, id: &str) -> Vec<String> {
        let meta = self.reg.lock().unwrap().session_meta(&self.id(id)).unwrap();
        meta.send_log
            .iter()
            .chain(&meta.send_queue)
            .map(|s| s.content.clone())
            .collect()
    }

    pub(super) fn leases(&self, id: &str) -> Vec<Value> {
        let listed = self
            .ask(id, json!({ "op": "hands_lease_list" }))
            .unwrap_or_else(|e| {
                // A chat that has ended is "unauthorized": what the core knows of its end is said here.
                let reg = self.reg.lock().unwrap();
                let m = reg.session_meta(&self.id(id)).unwrap();
                let end = (m.state, m.ended_at, m.problem);
                panic!("{e}: the chat is {end:?}")
            });
        listed["leases"].as_array().unwrap().clone()
    }
}

/// `Core::line` with the registry and the home only, for a hook that cannot borrow the `Core`.
pub(super) fn line_to(
    reg: &Registry,
    home: &Path,
    token: &str,
    request: Value,
) -> Result<Value, String> {
    let (mut near, mut far) = UnixStream::pair().unwrap();
    let peer = crate::peer::of(&far);
    let line = format!("{}\n", json!({ "token": token, "request": request }));
    handle_connection(&mut far, &peer, &line, "owner", reg, home).unwrap();
    drop(far);
    let mut text = String::new();
    near.read_to_string(&mut text).unwrap();
    let reply: Value = serde_json::from_str(&text).unwrap();
    match reply.get("Ok") {
        Some(ok) => Ok(ok.clone()),
        None => Err(reply["Err"].as_str().unwrap().to_string()),
    }
}

pub(super) fn refused(result: Result<Value, String>, code: HandsRefusalCode) -> String {
    let err = result.unwrap_err();
    assert_eq!(HandsRefusalCode::parse(&err), Some(code), "{err}");
    err
}

#[test]
fn default_home_plain_chat_hands_use_raises_one_card() {
    let core = Core::new();
    core.chat("plain", json!({}));
    let first = core.card("plain", NOTES);
    assert_eq!(
        core.card("plain", NOTES),
        first,
        "asked again: the same card"
    );
    let cards = core.cards();
    assert_eq!(cards.len(), 1, "{cards:?}");
    let app = &cards[0]["owner"]["hands"];
    assert_eq!(app["bundle_id"], NOTES);
    assert_eq!(app["first_use"], true);
    assert_eq!(
        app["personal"], true,
        "the card says it holds personal data"
    );
    assert_eq!(app["maker"], "Apple");

    // Nothing of the app before the Yes, and one Yes both allows it and gives the lease.
    refused(
        core.snapshot("plain", NOTES),
        HandsRefusalCode::AppNotAllowed,
    );
    core.yes(&first, true).unwrap();
    assert!(core.cards().is_empty());
    core.snapshot("plain", NOTES).unwrap();
    let list = core.window(json!({ "op": "hands_app_allowlist" })).unwrap();
    assert_eq!(list["entries"][0]["bundle_id"], NOTES);
    assert_eq!(list["entries"][0]["app_name"], "Notes");
}

/// The card is the plain chat's only permission: an app on the owner's list is still shut without a lease.
#[test]
fn plain_chat_acts_only_under_its_own_lease() {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.chat("plain", json!({}));
    refused(core.snapshot("plain", CALC), HandsRefusalCode::AppDenied);
    let handoff = json!({ "op": "hands_verb", "verb": { "verb": "handoff", "reason": "x" } });
    refused(
        core.ask("plain", handoff.clone()),
        HandsRefusalCode::AppDenied,
    );
    core.yes(&core.card("plain", CALC), false).unwrap();
    core.snapshot("plain", CALC).unwrap();
    core.ask("plain", handoff).unwrap();
    refused(
        core.ask("plain", json!({ "op": "hands_notes_search", "query": "a" })),
        HandsRefusalCode::ReachDenied,
    );
}

#[test]
fn only_a_plain_chat_on_this_mac_asks_with_a_card() {
    let core = Core::new();
    let access = serde_json::to_value(crate::machines::MachineAccess::default()).unwrap();
    for (id, more) in [
        ("shell", json!({ "kind": "shell" })),
        ("worker", json!({ "remote_worker": true })),
        ("mirror", json!({ "machine": "studio" })),
        ("inbound", json!({ "machine_access": access })),
        ("token", json!({ "token_origin": "token-1" })),
        ("orphan", json!({ "parent": "nobody" })),
        ("no-hands", json!({ "reach": reach(true, false) })),
    ] {
        core.chat(id, more);
        let err = core.use_app(id, NOTES).unwrap_err();
        assert!(err.starts_with("hands_"), "{id}: {err}");
    }
    assert!(core.cards().is_empty());
}

#[test]
fn bot_without_hands_reach_is_refused_with_flag_off() {
    let core = Core::new();
    core.bot("no-file-elsewhere", reach(true, true));
    core.bot("reader", reach(true, false));
    core.chat("seat", json!({ "teammate": "reader" }));
    core.chat("unset", json!({ "teammate": "new-bot" }));
    for id in ["seat", "unset"] {
        refused(core.use_app(id, NOTES), HandsRefusalCode::ReachDenied);
    }
    assert!(core.cards().is_empty());
}

#[test]
fn bot_with_hands_reach_works_with_flag_off() {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.bot("clerk", reach(false, true));
    core.chat("seat", json!({ "teammate": "clerk" }));
    core.yes(&core.card("seat", CALC), false).unwrap();
    core.snapshot("seat", CALC).unwrap();
    // The owner takes the permission away: it counts for the next request, lease or not.
    core.bot("clerk", reach(false, false));
    refused(core.snapshot("seat", CALC), HandsRefusalCode::ReachDenied);
}

#[test]
fn child_of_hands_false_parent_cannot_raise_card() {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.bot("reader", reach(false, false));
    core.bot("clerk", reach(false, true));
    core.chat("reader-seat", json!({ "teammate": "reader" }));
    core.chat("clerk-seat", json!({ "teammate": "clerk" }));
    core.chat("shut", json!({ "reach": reach(false, false) }));
    for (id, more) in [
        ("of-reader", json!({ "parent": "reader-seat" })),
        ("of-shut", json!({ "parent": "shut" })),
        (
            "side-of-shut",
            json!({ "side_chat": true, "side_parent": "shut" }),
        ),
        ("went-on", json!({ "grants_bot": "reader" })),
        ("deep", json!({ "parent": "of-shut" })),
    ] {
        core.chat(id, more);
        refused(core.use_app(id, CALC), HandsRefusalCode::ReachDenied);
    }
    assert!(core.cards().is_empty());
    core.chat("of-clerk", json!({ "parent": "clerk-seat" }));
    core.card("of-clerk", CALC);
}

/// A child is no way around what its parent may not do: the limits of everyone it comes from are its own.
#[test]
fn a_child_keeps_the_limits_of_the_sessions_it_comes_from() {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.allow(CHROME, "EQHXZ8M8AV", true);
    let access = serde_json::to_value(crate::machines::MachineAccess::default()).unwrap();
    for (parent, more) in [
        ("worker", json!({ "remote_worker": true })),
        ("mirror", json!({ "machine": "studio" })),
        ("inbound", json!({ "machine_access": access })),
        ("shell", json!({ "kind": "shell" })),
    ] {
        core.chat(parent, more);
        let (child, deep) = (format!("of-{parent}"), format!("deep-{parent}"));
        core.chat(&child, json!({ "parent": parent }));
        core.chat(&deep, json!({ "side_chat": true, "side_parent": child }));
        for id in [child, deep] {
            refused(core.use_app(&id, CALC), HandsRefusalCode::ReachDenied);
        }
    }
    // A shell is no Hands caller, also when a bot's Reach is on its record.
    core.chat(
        "bot-shell",
        json!({ "kind": "shell", "reach": reach(true, true) }),
    );
    refused(
        core.use_app("bot-shell", CALC),
        HandsRefusalCode::ReachDenied,
    );
    // A remote session is no Hands caller either, even when its record or lineage carries a Hands-capable Reach or bot.
    core.bot("remote-hands-bot", reach(true, true));
    core.chat(
        "remote-reach",
        json!({ "remote_worker": true, "reach": reach(true, true) }),
    );
    core.chat(
        "remote-bot",
        json!({ "remote_worker": true, "teammate": "remote-hands-bot" }),
    );
    core.chat("of-remote-bot", json!({ "parent": "remote-bot" }));
    for id in ["remote-reach", "remote-bot", "of-remote-bot"] {
        refused(core.use_app(id, CALC), HandsRefusalCode::ReachDenied);
    }

    // The Reach setting is off here: the record is still the owner's word on the chat and on what it starts.
    assert!(!core.reg.lock().unwrap().reach_enabled());
    core.chat("open", json!({ "reach": reach(false, true) }));
    core.chat("private", json!({ "reach": reach(true, true) }));
    core.chat("of-open", json!({ "parent": "open" }));
    core.chat("of-private", json!({ "parent": "private" }));
    for id in ["open", "of-open"] {
        let err = refused(core.use_app(id, NOTES), HandsRefusalCode::ReachDenied);
        assert!(err.contains("personal data"), "{err}");
    }
    for id in ["private", "of-private"] {
        refused(core.use_app(id, CHROME), HandsRefusalCode::ReachDenied);
    }
    assert!(core.cards().is_empty());
    core.card("of-private", NOTES);
}

#[test]
fn never_writes_meta_reach() {
    let core = Core::new();
    core.bot("clerk", reach(false, true));
    core.chat("plain", json!({}));
    core.chat("seat", json!({ "teammate": "clerk" }));
    for id in ["plain", "seat"] {
        core.yes(&core.card(id, CALC), false).unwrap();
        core.snapshot(id, CALC).unwrap();
        core.ask(id, json!({ "op": "hands_lease_done", "bundle_id": CALC }))
            .unwrap();
        assert_eq!(core.recorded_reach(id), None, "{id}");
    }
    let saved = std::fs::read_to_string(core.home.join("sessions.json")).unwrap_or_default();
    assert!(!saved.contains("\"hands\""), "{saved}");
}

#[test]
fn yes_in_chat_a_gives_chat_b_no_text() {
    let core = Core::new();
    core.chat("a", json!({}));
    core.chat("b", json!({}));
    let reads = || {
        let verbs = core.helper.verbs.lock().unwrap();
        verbs.last().unwrap()["read_text"].clone()
    };
    core.yes(&core.card("a", NOTES), true).unwrap();
    core.snapshot("a", NOTES).unwrap();
    assert_eq!(reads(), true, "a's own choice");
    core.ask("a", json!({ "op": "hands_lease_done", "bundle_id": NOTES }))
        .unwrap();

    core.yes(&core.card("b", NOTES), false).unwrap();
    core.snapshot("b", NOTES).unwrap();
    assert_eq!(reads(), false, "b's card said labels only");
    core.ask("b", json!({ "op": "hands_lease_done", "bundle_id": NOTES }))
        .unwrap();

    // And a's next lease starts from its own card again.
    core.yes(&core.card("a", NOTES), false).unwrap();
    core.snapshot("a", NOTES).unwrap();
    assert_eq!(reads(), false);
}

/// The box starts empty only after the web or mail. What another tool gave the chat, Hands itself too, changes nothing.
#[test]
fn read_text_box_starts_empty_after_web_or_mail() {
    use crate::team::Source;
    for (source, wants) in [
        (None, true),
        (Some(Source::Tool), true),
        (Some(Source::Web), false),
        (Some(Source::Mail), false),
    ] {
        let core = Core::new();
        core.chat("plain", json!({}));
        if let Some(source) = source {
            crate::team::mark_outside(&core.home, &core.id("plain"), source).unwrap();
        }
        core.card("plain", NOTES);
        let app = core.cards()[0]["owner"]["hands"].clone();
        assert_eq!(
            app["wants_read"].as_bool().unwrap_or(false),
            wants,
            "{source:?}"
        );
    }
}

/// The box starts empty also where the core cannot say what was read: an agent it does not see, or any session the chat
/// comes from that read the web or is such an agent.
#[test]
fn read_text_box_starts_empty_when_reads_are_not_seen() {
    use crate::team::Source;
    let core = Core::new();
    core.chat("seen", json!({}));
    core.chat("read-web", json!({}));
    crate::team::mark_outside(&core.home, &core.id("read-web"), Source::Web).unwrap();
    for (id, more, wants) in [
        ("plain", json!({}), true),
        ("acp", json!({ "kind": "acp" }), true),
        ("of-seen", json!({ "parent": "seen" }), true),
        ("codex", json!({ "kind": "codex" }), false),
        ("hookless", json!({ "without_hooks": true }), false),
        ("of-web", json!({ "parent": "read-web" }), false),
        (
            "side-of-web",
            json!({ "side_chat": true, "side_parent": "read-web" }),
            false,
        ),
        ("of-codex", json!({ "parent": "codex" }), false),
    ] {
        core.chat(id, more);
        let card = core.card(id, NOTES);
        let cards = core.cards();
        let app = cards.iter().find(|c| c["id"] == card.as_str()).unwrap();
        let got = app["owner"]["hands"]["wants_read"].as_bool();
        assert_eq!(got.unwrap_or(false), wants, "{id}");
    }
}

#[test]
fn a_late_web_read_empties_the_box_of_the_open_card() {
    use crate::team::Source;
    let core = Core::new();
    core.chat("head", json!({}));
    core.chat("plain", json!({ "parent": "head" }));
    core.card("plain", NOTES);
    let wants = || {
        let reg = core.reg.lock().unwrap();
        let crate::api::Reply::Snapshot {
            owner_decisions, ..
        } = reg.snapshot(&crate::queue::view::Device::MAC).unwrap()
        else {
            panic!("no snapshot")
        };
        let card = serde_json::to_value(&owner_decisions[0]).unwrap();
        card["owner"]["hands"]["wants_read"]
            .as_bool()
            .unwrap_or(false)
    };
    assert!(wants());
    crate::team::mark_outside(&core.home, &core.id("head"), Source::Web).unwrap();
    assert!(!wants(), "its parent read the web since");
}

/// A plain chat may hold an app with personal data, so it never gets the owner's browser beside it.
#[test]
fn a_plain_chat_cannot_use_an_opted_in_browser() {
    let core = Core::new();
    core.allow(CHROME, "EQHXZ8M8AV", true);
    core.allow("com.example.surf", "ABCDE12345", true);
    core.chat("plain", json!({}));
    for app in [CHROME, "com.example.surf"] {
        let err = refused(core.use_app("plain", app), HandsRefusalCode::AppNotAllowed);
        assert!(err.contains("nunchiro browser"), "{err}");
        refused(core.snapshot("plain", app), HandsRefusalCode::AppNotAllowed);
    }
    assert!(core.cards().is_empty());
}

/// Without "Read window text" a chat gets no window title and no picture, whatever the helper sends. With it, it does.
#[test]
fn a_labels_only_lease_gives_no_title_and_no_picture() {
    const TITLE: &str = "Re: the offer";
    let core = Core::new();
    *core.helper.seen.lock().unwrap() = json!({
        "window": TITLE,
        "window_title": TITLE,
        "elements": [{ "index": 0, "window_title": TITLE, "witness_hash": "ab" }],
        "windows": [{ "index": 0, "title": TITLE }, { "index": 4, "title": TITLE }],
    });
    core.chat("plain", json!({}));
    let verb = |verb: Value| {
        let ask = json!({ "op": "hands_verb", "target": NOTES, "verb": verb });
        core.ask("plain", ask)
    };
    let windows = || verb(json!({ "verb": "windows", "app": NOTES })).unwrap();
    let shot = || verb(json!({ "verb": "screenshot", "window": "" }));
    let read_text = || core.helper.verbs.lock().unwrap().last().unwrap()["read_text"].clone();

    core.yes(&core.card("plain", NOTES), false).unwrap();
    let list = windows();
    assert_eq!(read_text(), false);
    assert!(!list.to_string().contains(TITLE), "{list}");
    assert_eq!(list["data"]["windows"][1]["title"], "Window 4");
    let snap = core.snapshot("plain", NOTES).unwrap();
    assert!(!snap.to_string().contains(TITLE), "{snap}");
    assert!(!snap.to_string().contains("witness_hash"), "{snap}");
    let asked = core.helper.verbs.lock().unwrap().len();
    let err = refused(shot(), HandsRefusalCode::AppDenied);
    assert!(err.contains("Read window text"), "{err}");
    assert_eq!(
        core.helper.verbs.lock().unwrap().len(),
        asked,
        "no picture was taken"
    );

    core.ask(
        "plain",
        json!({ "op": "hands_lease_done", "bundle_id": NOTES }),
    )
    .unwrap();
    core.yes(&core.card("plain", NOTES), true).unwrap();
    assert_eq!(windows()["data"]["windows"][0]["title"], TITLE);
    assert_eq!(read_text(), true);
    let snap = core.snapshot("plain", NOTES).unwrap();
    assert_eq!(snap["data"]["window_title"], TITLE);
    shot().unwrap();
}

/// The agent's words cannot push the box and the buttons of its card out of sight.
#[test]
fn the_note_on_a_card_is_one_short_line() {
    let core = Core::new();
    core.chat("plain", json!({}));
    let note = format!("read\n\n\n the\tlist {}", "x".repeat(900));
    core.ask(
        "plain",
        json!({ "op": "hands_lease_request", "bundle_id": NOTES, "note": note }),
    )
    .unwrap();
    let cards = core.cards();
    let shown = cards[0]["owner"]["note"].as_str().unwrap();
    assert!(shown.starts_with("read the list x"), "{shown}");
    assert!(shown.chars().count() <= 240, "{shown}");
}

#[test]
fn private_bot_cannot_use_opted_in_browser() {
    let core = Core::new();
    core.allow(CHROME, "EQHXZ8M8AV", true);
    core.bot("aide", reach(true, true));
    core.bot("surfer", reach(false, true));
    core.chat("private", json!({ "teammate": "aide" }));
    core.chat("open", json!({ "teammate": "surfer" }));
    refused(
        core.use_app("private", CHROME),
        HandsRefusalCode::ReachDenied,
    );
    refused(
        core.snapshot("private", CHROME),
        HandsRefusalCode::ReachDenied,
    );
    let card = core.card("open", CHROME);
    // It became private while its card waited.
    core.bot("surfer", reach(true, true));
    refused(core.yes(&card, false), HandsRefusalCode::ReachDenied);
    assert!(core.leases("open").is_empty());
}

#[test]
fn bot_needs_private_for_personal_apps() {
    let core = Core::new();
    core.bot("clerk", reach(false, true));
    core.bot("aide", reach(true, true));
    core.chat("open", json!({ "teammate": "clerk" }));
    core.chat("private", json!({ "teammate": "aide" }));
    for app in [
        "com.apple.mail",
        "com.apple.MobileSMS",
        "com.apple.Notes",
        "com.apple.iCal",
        "com.apple.reminders",
        "com.apple.AddressBook",
        "com.apple.Photos",
    ] {
        let err = refused(core.use_app("open", app), HandsRefusalCode::ReachDenied);
        assert!(err.contains("personal data"), "{err}");
        core.allow(app, "APPLE", false);
        refused(core.use_app("open", app), HandsRefusalCode::ReachDenied);
        refused(core.snapshot("open", app), HandsRefusalCode::ReachDenied);
    }
    assert!(core.cards().is_empty());
    core.card("private", NOTES);
}

#[test]
fn head_cannot_answer_child_hands_card() {
    use crate::queue::Answer;
    let core = Core::new();
    core.chat("head", json!({}));
    core.chat("child", json!({ "parent": "head" }));
    let card = core.card("child", NOTES);
    let mut reg = core.reg.lock().unwrap();
    let caller = reg.agent_caller("token-of-head").unwrap();
    for answer in [Answer::AllowOnce, Answer::Deny] {
        let request = Request::Approval(crate::api::ApprovalReq::Answer {
            item: card.clone(),
            answer,
            confirmed: true,
        });
        reg.handle_agent(&caller, request).unwrap_err();
    }
    assert!(reg.queue.owner_decision(&card).is_some(), "the card stays");
    drop(reg);
    let allow = json!({ "op": "hands_lease_allow", "card_id": card, "read_text": true });
    refused(
        core.ask("head", allow.clone()),
        HandsRefusalCode::PermissionDenied,
    );
    // The owner's own socket does not reach it either: the Yes is a click in the window.
    refused(
        core.line("owner", allow),
        HandsRefusalCode::PermissionDenied,
    );
    assert!(core.leases("child").is_empty());
}

#[test]
fn a_new_app_is_allowed_only_by_the_window_and_only_as_it_was_shown() {
    let core = Core::new();
    core.chat("plain", json!({}));
    let allow = json!({ "op": "hands_app_allow", "bundle_id": CALC, "team_id": "APPLE" });
    refused(
        core.line("owner", allow),
        HandsRefusalCode::PermissionDenied,
    );

    // Denied apps and browsers never reach the helper, and no card is raised for them.
    for app in [
        "com.apple.Terminal",
        "com.apple.Passwords",
        CHROME,
        "not an app",
    ] {
        core.use_app("plain", app).unwrap_err();
    }
    assert!(core.helper.identified.lock().unwrap().is_empty());
    assert!(
        core.use_app("plain", "com.apple.Safari")
            .unwrap_err()
            .contains("nunchiro browser")
    );

    // One question about a new app at a time.
    let card = core.card("plain", CALC);
    refused(core.use_app("plain", NOTES), HandsRefusalCode::AppDenied);

    // Another app took the name since the card: the Yes allows nothing, and the card is gone.
    *core.helper.team.lock().unwrap() = "ABCDE12345".into();
    refused(core.yes(&card, true), HandsRefusalCode::AppNotAllowed);
    assert!(core.cards().is_empty());
    assert!(core.leases("plain").is_empty());
    let list = core.window(json!({ "op": "hands_app_allowlist" })).unwrap();
    assert_eq!(list["entries"], json!([]));
}

/// After a Stop a chat's own request starts nothing, so it cannot ask about a new app either.
#[test]
fn a_stop_refuses_a_new_app() {
    let core = Core::new();
    core.chat("plain", json!({}));
    core.window(json!({ "op": "hands_kill_switch", "reason": "pane_stop" }))
        .unwrap();
    let err = refused(core.use_app("plain", CALC), HandsRefusalCode::AppDenied);
    assert!(err.contains("hands_stopped"), "{err}");
    assert!(core.helper.identified.lock().unwrap().is_empty());
}

#[test]
fn done_ends_only_the_callers_own_lease() {
    let core = Core::new();
    core.allow(CALC, "APPLE", false);
    core.allow(NOTES, "APPLE", false);
    core.chat("a", json!({}));
    core.chat("b", json!({}));
    core.yes(&core.card("a", CALC), false).unwrap();
    core.yes(&core.card("b", NOTES), false).unwrap();
    let done = |id: &str, app: &str| {
        core.ask(id, json!({ "op": "hands_lease_done", "bundle_id": app }))
            .unwrap()
    };
    done("a", NOTES);
    assert_eq!((core.leases("a").len(), core.leases("b").len()), (1, 1));
    done("a", CALC);
    assert_eq!((core.leases("a").len(), core.leases("b").len()), (0, 1));
    // It is no stop: the chat can ask again, and gets its card.
    core.card("a", CALC);
}

pub(super) fn wait_for_card(card: &str, wait_ms: Option<u64>) -> Value {
    let mut ask = json!({ "op": "hands_card_wait", "card_id": card, "left_ms": 45_000 });
    if let Some(ms) = wait_ms {
        ask["wait_ms"] = json!(ms);
    }
    ask
}

fn until_it_waits(core: &Core, name: &str, card: &str) {
    let start = std::time::Instant::now();
    while !crate::hands::wait::waits(&core.home, &core.id(name), card) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the call of {name} never waited at its card"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A scope waits for its threads before it passes a panic on.
struct EndOnDrop<'a>(&'a AtomicBool);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_waiting_call_hears_the_answer_and_the_chat_is_not_told_twice() {
    let core = Core::new();
    core.chat("plain", json!({}));
    core.chat("other", json!({}));
    let card = core.card("plain", NOTES);
    // Another chat's card is none of its business.
    let foreign = core.ask("other", wait_for_card(&card, Some(0))).unwrap();
    assert_eq!(foreign["data"]["answer"], "later");
    let early = core.ask("plain", wait_for_card(&card, Some(0))).unwrap();
    assert_eq!(early["data"]["answer"], "waiting");

    let answer = std::thread::scope(|s| {
        let call = s.spawn(|| core.ask("plain", wait_for_card(&card, None)).unwrap());
        until_it_waits(&core, "plain", &card);
        core.yes(&card, true).unwrap();
        call.join().unwrap()
    });
    assert_eq!(answer["data"]["answer"], "yes");
    let line = answer["data"]["line"].as_str().unwrap();
    assert!(line.contains("gave you a Hands lease"), "{line}");
    assert_eq!(core.heard("plain"), Vec::<String>::new());
}

/// Another chat that waits on the card too gets nothing, takes nothing and holds nobody up.
#[test]
fn another_chat_cannot_wait_on_a_card() {
    let core = Core::new();
    core.chat("plain", json!({}));
    core.chat("other", json!({}));
    for wait_ms in [None, Some(5_000)] {
        let card = core.card("plain", NOTES);
        let foreign = || {
            let start = std::time::Instant::now();
            let got = core.ask("other", wait_for_card(&card, wait_ms)).unwrap();
            assert!(start.elapsed() < Duration::from_secs(4), "it waited");
            got["data"].clone()
        };
        let end = AtomicBool::new(false);
        // The second time its call is there first, as one that has not looked at the card yet.
        let first = wait_ms.map(|_| {
            crate::hands::wait::Place::take(&core.home, &core.id("other"), &card).unwrap()
        });
        let answer = std::thread::scope(|s| {
            assert_eq!(foreign(), json!({ "answer": "later", "line": "" }));
            let call = s.spawn(|| core.ask("plain", wait_for_card(&card, None)).unwrap());
            until_it_waits(&core, "plain", &card);
            let ends = EndOnDrop(&end);
            let more = s.spawn(|| {
                let mut all = vec![foreign()];
                while !end.load(Ordering::SeqCst) {
                    all.push(foreign());
                }
                all
            });
            core.yes(&card, true).unwrap();
            let answer = call.join().unwrap();
            drop(ends);
            for got in more.join().unwrap() {
                assert_eq!(got, json!({ "answer": "later", "line": "" }));
            }
            answer
        });
        assert_eq!(answer["data"]["answer"], "yes", "{answer}");
        drop(first);
        let line = answer["data"]["line"].as_str().unwrap();
        assert!(line.contains("gave you a Hands lease"), "{line}");
        assert_eq!(core.heard("plain"), Vec::<String>::new());
        assert_eq!(core.heard("other"), Vec::<String>::new());
        let done = json!({ "op": "hands_lease_done", "bundle_id": NOTES });
        core.ask("plain", done).unwrap();
    }
    // The owner's own socket is no session, so it has no card to wait for.
    core.line("owner", wait_for_card("c", Some(0))).unwrap_err();
}

/// What ends the approval while the helper still answers for it. The Yes gives nothing and leaves nothing armed.
#[test]
fn a_yes_that_fails_while_the_helper_answers_leaves_nothing_armed() {
    for (at, ends, arms) in [
        // The check of the app finished after the card went, or after the helper stopped on the hotkey.
        ("app_identify", "deny", 1),
        ("app_identify", "marker", 0),
        // The hotkey was being armed.
        ("kill_switch_arm", "deny", 1),
        ("kill_switch_arm", "marker", 1),
        ("kill_switch_arm", "stop", 1),
    ] {
        let core = Core::new();
        core.chat("plain", json!({}));
        let card = core.card("plain", NOTES);
        let leases = crate::hands::lease::for_home(&core.home);
        leases.disarm_kill_switch();
        let armed = Arc::new(Mutex::new(0));
        let (reg, home, item, count) = (
            core.reg.clone(),
            core.home.clone(),
            card.clone(),
            armed.clone(),
        );
        let mut done = false;
        *core.helper.hook.lock().unwrap() = Some(Box::new(move |op| {
            if op == "kill_switch_arm" {
                *count.lock().unwrap() += 1;
            }
            if op != at || std::mem::replace(&mut done, true) {
                return;
            }
            match ends {
                "deny" => {
                    let deny = Request::Approval(crate::api::ApprovalReq::Answer {
                        item: item.clone(),
                        answer: crate::queue::Answer::Deny,
                        confirmed: true,
                    });
                    reg.lock().unwrap().handle(deny).unwrap();
                }
                "marker" => {
                    let file = home.join(crate::hands::latch::MARKER_FILE);
                    std::fs::write(file, b"").unwrap();
                }
                _ => {
                    let req = HandsReq::KillSwitch {
                        reason: Some("pane_stop".into()),
                    };
                    handle_owner_window_hands(&reg, &home, req).unwrap();
                }
            }
        }));
        core.yes(&card, true).unwrap_err();
        *core.helper.hook.lock().unwrap() = None;
        assert!(!leases.is_kill_switch_ready(), "{ends} at {at}");
        assert_eq!(*armed.lock().unwrap(), arms, "{ends} at {at}");
        assert!(core.leases("plain").is_empty(), "{ends} at {at}");
    }
}

#[test]
fn an_unattended_run_does_not_wait_unless_it_says_so() {
    let core = Core::new();
    core.chat("night", json!({ "schedule": "sched-1" }));
    // The owner asked for the card, and their schedule fired before they answered it.
    let id = core.id("night");
    let words = crate::hands::steer::Steer::OwnerPrompt;
    crate::sessions::hands_steer::steered(&mut core.reg.lock().unwrap(), &id, words);
    let card = core.card("night", NOTES);
    let now = crate::queue::now_ms();
    core.reg.lock().unwrap().scheduled_run(&id, "sched-1", now);
    let start = std::time::Instant::now();
    let reply = core.ask("night", wait_for_card(&card, None)).unwrap();
    assert_eq!(reply["data"]["answer"], "waiting");
    assert!(start.elapsed() < Duration::from_secs(10), "it did not wait");
    assert_eq!(core.cards().len(), 1, "the card stays for the owner");
}

/// Both places that take the window's requests refuse the same ones.
#[test]
fn only_the_window_starts_or_ends_a_sign_in_by_hand() {
    let core = Core::new();
    core.chat("plain", json!({}));
    core.card("plain", NOTES);
    let target = json!({ "session_id": core.id("plain"), "bundle_id": NOTES });
    for op in [
        "hands_takeover",
        "hands_hand_back",
        "hands_clear_sign_in_lock",
        "hands_sign_in_place",
    ] {
        let mut request = target.clone();
        request["op"] = json!(op);
        if op == "hands_clear_sign_in_lock" {
            request.as_object_mut().unwrap().remove("session_id");
        }
        // An agent's own line, and the line of the owner's shell. A line from another Mac over SSH ends on this socket too.
        for token in ["token-of-plain", ""] {
            let err = core.line(token, request.clone()).unwrap_err();
            assert!(err.contains("window"), "{op} {token:?}: {err}");
        }
        let seen = core.window(request);
        let door = |e: &String| e.contains("window");
        assert!(!seen.as_ref().is_err_and(door), "{op}: {seen:?}");
    }
}

#[test]
fn the_window_allowlists_are_one_list() {
    let core = Core::new();
    for req in [
        json!({ "op": "hands_verb", "verb": { "verb": "apps" } }),
        json!({ "op": "hands_lease_done", "bundle_id": CALC }),
        json!({ "op": "hands_card_wait", "card_id": "c", "left_ms": 0 }),
        json!({ "op": "hands_owner_stop", "caller_key": "c" }),
        json!({ "op": "hands_ping" }),
    ] {
        refused(core.window(req.clone()), HandsRefusalCode::PermissionDenied);
        let req: HandsReq = serde_json::from_value(req).unwrap();
        handle_owner_window_hands(&core.reg, &core.home, req).unwrap_err();
    }
    core.window(json!({ "op": "hands_status" })).unwrap();
    core.window(json!({ "op": "hands_app_revoke", "bundle_id": CALC }))
        .unwrap();
}

/// The build before this one reads its files strictly: an unknown card kind or a changed version hides or refuses them.
/// These are its own shapes, so a card and an app written here still open after the owner goes back to it.
#[test]
fn the_previous_build_still_reads_the_card_and_the_app_list() {
    #[derive(serde::Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum OldAsk {
        Lease {
            space: String,
            host: String,
            note: Option<String>,
            hands: Option<OldTarget>,
        },
    }
    #[derive(serde::Deserialize)]
    struct OldTarget {
        bundle_id: String,
        team_id: String,
        app_name: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct OldApps {
        version: u64,
        entries: Vec<OldApp>,
    }
    #[derive(serde::Deserialize)]
    struct OldApp {
        bundle_id: String,
        team_id: String,
        #[serde(default)]
        electron: bool,
        #[serde(default)]
        allow_browser: bool,
        added_at_ms: u64,
        #[serde(default)]
        revoked: bool,
        revoked_at_ms: Option<u64>,
    }
    let core = Core::new();
    core.chat("plain", json!({}));
    let request = json!({ "op": "hands_lease_request", "bundle_id": NOTES, "note": "tidy" });
    let card = core.ask("plain", request).unwrap()["card_id"].clone();
    let file = |name: &str| std::fs::read(core.home.join(name)).unwrap();

    let queue: Value = serde_json::from_slice(&file("queue.json")).unwrap();
    assert_eq!(queue["version"], crate::store::VERSION);
    assert_eq!(queue["owner"][0]["owner"]["hands"]["first_use"], true);
    let OldAsk::Lease {
        space,
        host,
        note,
        hands,
    } = serde_json::from_value(queue["owner"][0]["owner"].clone()).unwrap();
    let old = hands.unwrap();
    assert_eq!(space, core.id("plain"));
    assert!(host.contains("Notes"), "{host}");
    assert_eq!(note.as_deref(), Some("tidy"));
    assert_eq!((&*old.bundle_id, &*old.team_id), (NOTES, "APPLE"));
    assert_eq!(old.app_name.as_deref(), Some("Notes"));

    core.yes(card.as_str().unwrap(), true).unwrap();
    let apps: OldApps = serde_json::from_slice(&file("hands-apps.json")).unwrap();
    assert_eq!(apps.version, 1);
    let app = &apps.entries[0];
    assert_eq!((&*app.bundle_id, &*app.team_id), (NOTES, "APPLE"));
    assert!(!app.electron && !app.allow_browser && !app.revoked);
    assert!(app.added_at_ms > 0 && app.revoked_at_ms.is_none());
}

/// Over the socket neither the owner's own token nor an agent's starts, ends or reads a sign-in, clears its lock, or
/// reaches the saved ones.
#[test]
fn a_sign_in_over_the_socket_is_refused_for_everybody() {
    let core = Core::new();
    core.allow(NOTES, "APPLE", false);
    core.chat("plain", json!({}));
    let of = |op: &str| json!({ "op": op, "session_id": core.id("plain"), "bundle_id": NOTES });
    for request in [
        of("hands_takeover"),
        of("hands_hand_back"),
        of("hands_sign_in_place"),
        json!({ "op": "hands_clear_sign_in_lock", "bundle_id": NOTES }),
        json!({ "op": "hands_fill_allow", "card_id": "c", "item": "i" }),
        of("hands_secret_sheet"),
        json!({ "op": "hands_secret_sheet_state", "sheet": "s" }),
        json!({ "op": "hands_code_panel", "session_id": core.id("plain"), "bundle_id": NOTES, "item": "i" }),
        json!({ "op": "hands_vault_list" }),
        json!({ "op": "hands_vault_list", "card_id": "c" }),
        json!({ "op": "hands_vault_remove", "id": "i" }),
        json!({ "op": "hands_vault_wipe" }),
    ] {
        refused(
            core.line("owner", request.clone()),
            HandsRefusalCode::PermissionDenied,
        );
        refused(
            core.ask("plain", request),
            HandsRefusalCode::PermissionDenied,
        );
    }
    assert!(crate::hands::steer::taken(&core.home).is_empty());
    assert!(!crate::hands::taint::any(&core.home));
}
