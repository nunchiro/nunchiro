//! The owner signs in by hand in a lent app: nobody types before the fence is up, and what they typed stays hidden from
//! agents whatever ends in between, the helper or the core.
use super::super::hands::tests::{
    LiveQueueBridge, TempHome, VALID_1PX_PNG_B64, agent_caller, allow_apps, owner_caller,
    send_facts, snapped, valid_1px_png_sha, verified_helper_caller,
};
use super::*;
use crate::hands::{self, broker, lease, live, steer, taint, witness};
use crate::queue::OwnerAsk;
use nunchiro_vocab::OriginState;
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply, HandsReq};
use serde_json::{Value, json};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub(super) const APP: &str = "com.apple.TextEdit";
pub(super) const SECRET: &str = "hunter2-CANARY";
/// A hash that a guess of the window's title could be checked against.
const TITLE_HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The lock of process `pid` as `bundle`.
fn lock_of(pid: i32, bundle: &str) -> taint::Lock {
    let (start_sec, start_usec) = broker::process_start_stamp(pid).unwrap();
    taint::Lock {
        bundle_id: bundle.into(),
        team_id: "APPLE".into(),
        pid,
        start_sec,
        start_usec,
        created_at_ms: 1,
        form: None,
    }
}

/// What a `sign_in_*` job says of process `pid`.
pub(super) fn process(pid: i32) -> Value {
    let (sec, usec) = broker::process_start_stamp(pid).unwrap();
    json!({
        "bundle_id": APP, "team_id": "APPLE", "app_name": "TextEdit", "maker": "Apple",
        "pid": pid, "start_sec": sec, "start_usec": usec, "drained": true, "web": false,
    })
}

/// The answers of a test's own vault, asked before any other.
pub(super) type Vault = Box<dyn FnMut(&broker::HandsJob) -> Option<Result<Value, String>> + Send>;

/// The app's process, and what its window shows.
pub(super) struct Screen {
    pub(super) app: Child,
    pub(super) vault: Option<Vault>,
    /// More of a `sign_in_*` reply, over `process`.
    says: Value,
    /// `sign_in_form` finds the form gone.
    form_gone: bool,
    /// The owner's lock comes while this job runs.
    locks_during: &'static str,
    /// Every job but the control ones: its op or verb, with its arguments.
    pub(super) jobs: Vec<(String, Value)>,
    /// Where a test hears the control jobs: `op bundle`.
    tell: Option<mpsc::Sender<String>>,
    /// Whether the app was locked and whether the owner had the app, when the drain was asked for.
    at_drain: Option<(bool, bool)>,
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.app.kill();
        let _ = self.app.wait();
    }
}

struct Helper {
    end: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Helper {
    fn start(home: &Path, screen: &Arc<Mutex<Screen>>, version: u32) -> Self {
        let b = broker::for_home(home);
        let end = Arc::new(AtomicBool::new(false));
        let (home, screen, ends, jobs) =
            (home.to_path_buf(), screen.clone(), end.clone(), b.clone());
        let thread = std::thread::spawn(move || {
            while !ends.load(Ordering::SeqCst) {
                let wait = Duration::from_millis(20);
                let Some(job) = jobs.next_with_protocol(None, vec![], Some(version), wait) else {
                    continue;
                };
                if job.id == 0 {
                    let bundle = job.args["bundle_id"].as_str().unwrap_or("*");
                    if let Some(tell) = &lock(&screen).tell {
                        let _ = tell.send(format!("{} {bundle}", job.op));
                    }
                    continue;
                }
                let reply = answer(&home, &mut lock(&screen), &job);
                jobs.done(job.id, reply).unwrap();
            }
        });
        assert!(b.wait_until_attached(Duration::from_secs(5)));
        Self {
            end,
            thread: Some(thread),
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.end.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A careless helper: it sends the secret and a picture whatever it was asked for, so what stays hidden is the core's.
fn answer(home: &Path, s: &mut Screen, job: &broker::HandsJob) -> Result<Value, String> {
    let verb = job.args["verb"]["verb"].as_str().unwrap_or(&job.op);
    let check = job.args["precheck"] == json!(true);
    let name = if check { "check" } else { verb };
    s.jobs.push((name.to_string(), job.args.clone()));
    if let Some(said) = s.vault.as_mut().and_then(|vault| vault(job)) {
        return said;
    }
    if name == s.locks_during {
        taint::add(home, lock_of(s.app.id() as i32, APP)).unwrap();
    }
    if job.op.starts_with("sign_in_") {
        if job.op == "sign_in_drain" {
            s.at_drain = Some((taint::locked(home, APP), !steer::taken(home).is_empty()));
        }
        let mut says = process(s.app.id() as i32);
        let more = s.says.as_object().unwrap().clone();
        says.as_object_mut().unwrap().extend(more);
        says["gone"] = json!(job.op == "sign_in_form" && s.form_gone);
        return Ok(says);
    }
    Ok(match verb {
        "snapshot" => json!({
            "snapshot_id": format!("live-{}", s.jobs.len()),
            "window_title": SECRET,
            "elements": [
                { "index": 1, "role": "AXTextField", "label": "Password", "value": SECRET, "witness_hash": TITLE_HASH },
                { "index": 2, "role": "AXRow", "title": SECRET, "label": SECRET, "description": SECRET },
            ],
            "texts": [{ "text": SECRET }],
            "png_b64": VALID_1PX_PNG_B64, "png_sha256": valid_1px_png_sha(),
        }),
        "windows" => {
            json!({ "windows": [{ "index": 0, "title": SECRET, "witness_hash": TITLE_HASH }] })
        }
        "screenshot" | "scroll" | "witness_pick" | "live_stream_start" => json!({
            "window_title": SECRET,
            "png_b64": VALID_1PX_PNG_B64, "png_sha256": valid_1px_png_sha(),
        }),
        _ if check => send_facts(),
        "press" => json!({ "ok": true }),
        _ => json!({ "armed": true }),
    })
}

pub(super) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct Fixture {
    pub(super) home: TempHome,
    pub(super) sessions: Arc<Mutex<Sessions>>,
    pub(super) screen: Arc<Mutex<Screen>>,
    helper: Option<Helper>,
}

impl Fixture {
    pub(super) fn new(tag: &str) -> Self {
        Self::speaking(tag, crate::hands::gate::HANDS_ACT_PROTOCOL)
    }

    pub(super) fn speaking(tag: &str, version: u32) -> Self {
        let home = TempHome::new(tag);
        allow_apps(&home.0);
        let screen = Arc::new(Mutex::new(Screen {
            vault: None,
            app: Command::new("/bin/sleep").arg("600").spawn().unwrap(),
            says: json!({}),
            form_gone: false,
            locks_during: "",
            jobs: vec![],
            tell: None,
            at_drain: None,
        }));
        let f = Self {
            sessions: Arc::new(Mutex::new(Sessions::open(&home.0).unwrap())),
            helper: Some(Helper::start(&home.0, &screen, version)),
            screen,
            home,
        };
        f.lend();
        f
    }

    /// `one` has a lease that lets it read the window's text.
    fn lend(&self) {
        let leases = lease::for_home(&self.home.0);
        leases.set_kill_switch_ready(true);
        let reading = lease::Terms {
            read_text: true,
            ..Default::default()
        };
        let (_, replaced) = leases
            .replace("one", APP, "APPLE", &reading, queue::now_ms())
            .unwrap();
        assert!(!replaced);
    }

    fn restart_helper(&mut self) {
        self.helper = None;
        self.helper = Some(Helper::start(
            &self.home.0,
            &self.screen,
            crate::hands::gate::HANDS_ACT_PROTOCOL,
        ));
    }

    /// Another core on the same files: all it knows in memory is kept by the folder's path, so the folder moves.
    fn restart_core(&mut self) {
        self.helper = None;
        let next = self.home.0.with_extension("restarted");
        std::fs::rename(&self.home.0, &next).unwrap();
        self.home.0 = next;
        self.sessions = Arc::new(Mutex::new(Sessions::open(&self.home.0).unwrap()));
        self.restart_helper();
        self.lend();
    }

    fn quit_app(&self) {
        let mut s = lock(&self.screen);
        s.app.kill().unwrap();
        s.app.wait().unwrap();
    }

    fn says(&self, more: Value) {
        lock(&self.screen).says = more;
    }

    pub(super) fn jobs(&self, name: &str) -> Vec<Value> {
        let s = lock(&self.screen);
        let of = s.jobs.iter().filter(|(n, _)| n == name);
        of.map(|(_, args)| args.clone()).collect()
    }

    fn bridge(&self, sid: &str) -> LiveQueueBridge {
        LiveQueueBridge {
            sessions: self.sessions.clone(),
            caller_key: sid.into(),
        }
    }

    pub(super) fn owner(&self, req: HandsReq) -> Result<HandsReply, String> {
        let window = hands::HandsCaller {
            owner_window: true,
            ..owner_caller()
        };
        hands::handle_request(&self.home.0, &window, req, &self.bridge("owner"))
    }

    pub(super) fn take_over(&self) -> Result<HandsReply, String> {
        self.owner(HandsReq::Takeover {
            session_id: "one".into(),
            bundle_id: APP.into(),
        })
    }

    fn hand_back(&self) -> Result<HandsReply, String> {
        self.owner(HandsReq::HandBack {
            session_id: "one".into(),
            bundle_id: APP.into(),
        })
    }

    /// `(place, moved, in_control)` as the window reads it now.
    fn place(&self) -> (nunchiro_vocab::VerifiedPlace, bool, bool) {
        match self.owner(HandsReq::SignInPlace {
            session_id: "one".into(),
            bundle_id: APP.into(),
        }) {
            Ok(HandsReply::SignInPlace {
                place,
                moved,
                in_control,
            }) => (place, moved, in_control),
            other => panic!("{other:?}"),
        }
    }

    pub(super) fn ask(&self, req: HandsReq) -> Result<HandsReply, String> {
        let one = agent_caller("one", true);
        hands::handle_request(&self.home.0, &one, req, &self.bridge("one"))
    }

    pub(super) fn verb(&self, verb: HandVerb) -> Value {
        snapped(&self.home.0, "one", "snap-1");
        let req = HandsReq::Verb {
            target: Some(APP.into()),
            snapshot_id: Some("snap-1".into()),
            verb,
        };
        match self.ask(req) {
            Ok(HandsReply::VerbResult { data, .. }) => data,
            other => panic!("{other:?}"),
        }
    }

    fn look(&self) -> Value {
        self.verb(HandVerb::Snapshot {
            window: "1".into(),
            tree: false,
        })
    }

    fn shoot(&self) -> Value {
        self.verb(HandVerb::Screenshot { window: "1".into() })
    }

    /// Every way to read the app or to act in its form gives nothing away.
    fn assert_fenced(&self, when: &str) {
        let seen = self.look();
        assert_eq!(
            seen["elements"][0]["value"],
            taint::HIDDEN,
            "{when}: {seen}"
        );
        assert_eq!(seen["texts"][0]["text"], taint::HIDDEN, "{when}");
        assert_eq!(
            self.jobs("snapshot").last().unwrap()["read_text"],
            json!(false)
        );
        let shots = self.jobs("screenshot").len();
        let acts = [
            HandVerb::Screenshot { window: "1".into() },
            HandVerb::Press { index: 1 },
            HandVerb::SetValue {
                index: 1,
                text: "x".into(),
            },
            HandVerb::Select {
                index: 1,
                option: "x".into(),
            },
            HandVerb::Menu {
                path: vec!["Edit".into(), "Copy".into()],
            },
        ];
        for verb in acts {
            let data = self.verb(verb);
            assert_eq!(data["reason"], json!("would_show_secret"), "{when}: {data}");
        }
        assert_eq!(
            self.jobs("screenshot").len(),
            shots,
            "{when}: no job for a picture"
        );
        assert!(
            self.jobs("check").is_empty() && self.jobs("press").is_empty(),
            "{when}"
        );
        let scrolled = self.verb(HandVerb::Scroll { down: true });
        let windows = self.verb(HandVerb::Windows { app: APP.into() });
        for data in [&seen, &scrolled, &windows] {
            for gone in [SECRET, "witness_hash", TITLE_HASH] {
                assert!(!data.to_string().contains(gone), "{when}: {data}");
            }
            assert!(data.get("png_sha256").is_none(), "{when}");
        }
        assert!(
            witness::latest(&self.home.0, queue::now_ms()).is_none(),
            "{when}"
        );
        for picture in [
            HandsReq::WitnessPick {
                bundle_id: APP.into(),
                window_id: None,
            },
            HandsReq::LiveStreamStart {
                bundle_id: APP.into(),
                window_id: None,
            },
        ] {
            let told = self.owner(picture).unwrap_err();
            assert!(told.contains("would_show_secret"), "{when}: {told}");
        }
    }

    pub(super) fn cards(&self) -> Vec<queue::Decision> {
        lock(&self.sessions).queue.owner_items()
    }

    pub(super) fn ask_sign_in(&self, note: Option<&str>) -> Result<String, String> {
        match self.ask(HandsReq::HandoffRequest {
            bundle_id: APP.into(),
            reason: "sign_in".into(),
            note: note.map(Into::into),
        })? {
            HandsReply::LeaseRequested { card_id, .. } => Ok(card_id),
            other => panic!("{other:?}"),
        }
    }

    pub(super) fn answer(&self, card: &str, answer: queue::Answer) -> Response {
        lock(&self.sessions).handle(Request::Approval(ApprovalReq::Answer {
            item: card.into(),
            answer,
            confirmed: true,
        }))
    }
}

/// Only the process itself, its form or the owner ends the lock: not the helper's exit, not a new core, not time.
#[test]
fn sign_in_lock_survives_helper_exit_and_core_restart_and_ends_with_the_process() {
    let mut f = Fixture::new("signin-life");
    assert!(
        f.look().to_string().contains(SECRET),
        "before: the lease reads text"
    );
    assert!(f.shoot()["ok"] == json!(true));
    f.take_over().unwrap();
    f.hand_back().unwrap();
    f.assert_fenced("after the hand-back");
    f.restart_helper();
    f.assert_fenced("after a helper exit");
    f.restart_core();
    f.assert_fenced("after a core restart");
    assert!(
        steer::expire_takeovers(&f.home.0, queue::now_ms() + 100 * steer::TAKEOVER_MS).is_empty()
    );
    f.assert_fenced("much later");
    f.quit_app();
    assert!(!taint::locked(&f.home.0, APP), "the process is gone");
    assert!(f.look().to_string().contains(SECRET));
    assert_eq!(f.shoot()["ok"], json!(true));
}

#[test]
fn takeover_waits_for_the_lock_and_the_drain_and_drops_what_was_seen() {
    let f = Fixture::new("signin-drain");
    f.look();
    f.shoot();
    assert!(witness::latest(&f.home.0, queue::now_ms()).is_some());
    live::for_home(&f.home.0).start_stream(APP, "Draft", queue::now_ms());
    let HandsReply::SignInPlace { in_control, .. } = f.take_over().unwrap() else {
        panic!("a Takeover says where the owner is");
    };
    assert!(in_control);
    assert_eq!(
        lock(&f.screen).at_drain,
        Some((true, false)),
        "the lock is on disk, and the owner has not heard yet that they may type"
    );
    assert!(witness::latest(&f.home.0, queue::now_ms()).is_none());
    assert_eq!(live::for_home(&f.home.0).stream_gen(APP), None);
    let HandsReply::PaneState {
        ax_outline,
        takeovers,
        sign_in_locks,
        ..
    } = f.owner(HandsReq::PaneState).unwrap()
    else {
        panic!("pane state");
    };
    assert!(ax_outline.is_none());
    assert_eq!(takeovers[0]["bundle_id"], APP);
    assert_eq!(sign_in_locks[0]["bundle_id"], APP);

    for verb in [
        HandVerb::Snapshot {
            window: "1".into(),
            tree: false,
        },
        HandVerb::Screenshot { window: "1".into() },
        HandVerb::Press { index: 1 },
        HandVerb::Scroll { down: true },
    ] {
        assert_eq!(f.verb(verb)["reason"], json!("owner_in_control"));
    }
}

/// The frame was on its way when the owner took over: it is stored nowhere and goes to nobody.
#[test]
fn a_frame_that_arrives_after_the_lock_is_refused() {
    let f = Fixture::new("signin-frame");
    f.take_over().unwrap();
    let store = live::for_home(&f.home.0);
    store.start_stream(APP, "Draft", queue::now_ms());
    let push = HandsReq::LiveFramePush {
        bundle_id: APP.into(),
        window_title: "Draft".into(),
        content_type: "image/png".into(),
        frame_b64: "iVBORw0KGgo=".into(),
        sha256: "a".repeat(64),
        width: 1,
        height: 1,
        seq: 1,
        stopped: false,
    };
    let helper = verified_helper_caller();
    let told = hands::handle_request(&f.home.0, &helper, push, &f.bridge("owner")).unwrap_err();
    assert!(told.contains("would_show_secret"), "{told}");
    assert_eq!(store.stream_gen(APP), None, "the stream is off too");
}

#[test]
fn takeover_is_refused_when_the_fence_is_not_up() {
    let refused = |f: &Fixture, why: &str| {
        let told = f.take_over().unwrap_err();
        assert!(steer::taken(&f.home.0).is_empty(), "{why}: {told}");
        told
    };
    let f = Fixture::new("signin-refused");
    f.says(json!({ "drained": false }));
    refused(&f, "the live picture runs on");
    assert!(
        !taint::locked(&f.home.0, APP),
        "nobody typed, so nothing stays locked"
    );
    f.says(json!({ "pid": std::process::id() }));
    refused(&f, "the process is not the one the kernel knows");
    f.says(json!({ "team_id": "EVIL012345" }));
    refused(&f, "another maker's app");
    f.says(json!({}));
    let file = f.home.0.join(taint::TAINT_FILE);
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let told = refused(&f, "the lock cannot be written");
    assert!(told.contains("do not type yet"), "{told}");
    drop(f);
    let old = Fixture::speaking("signin-old", 4);
    refused(&old, "a helper that cannot drain");
}

#[test]
fn the_window_hears_that_the_address_changed() {
    let f = Fixture::new("signin-moved");
    let page = |url: &str| json!({ "web": true, "nearest": url, "outermost": url });
    f.says(page("https://login.example.com"));
    let (place, moved, in_control) = f.place();
    assert_eq!((moved, in_control), (false, false));
    let site = place.web.as_ref().unwrap().site.as_ref().unwrap();
    assert_eq!(
        (site.before.as_str(), site.domain.as_str()),
        ("login.", "example.com")
    );
    f.take_over().unwrap();
    assert!(!f.place().1);
    f.says(page("https://example.com.evil.net"));
    let (place, moved, in_control) = f.place();
    assert!(moved && in_control);
    assert_eq!(place.web.unwrap().site.unwrap().domain, "evil.net");
    f.says(json!({ "web": true }));
    let place = f.place().0;
    let state = place.web.unwrap().state;
    assert_eq!(state, OriginState::Unread, "its own warning");
}

/// The helper was starting the picture when the owner's lock came: it is stopped again, and nothing of it is kept.
#[test]
fn a_picture_that_was_on_its_way_when_the_lock_came_is_dropped() {
    let listen = |f: &Fixture| {
        let (tell, told) = mpsc::channel();
        lock(&f.screen).tell = Some(tell);
        // In any order, and other jobs may come between.
        move |mut ops: Vec<&str>| {
            while !ops.is_empty() {
                let told = told
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or_else(|e| panic!("the helper never heard {ops:?}: {e}"));
                ops.retain(|op| told != format!("{op} {APP}"));
            }
        }
    };
    let f = Fixture::new("signin-live-race");
    let hears = listen(&f);
    lock(&f.screen).locks_during = "live_stream_start";
    let told = f
        .owner(HandsReq::LiveStreamStart {
            bundle_id: APP.into(),
            window_id: None,
        })
        .unwrap_err();
    assert!(told.contains("would_show_secret"), "{told}");
    assert_eq!(live::for_home(&f.home.0).stream_gen(APP), None);
    hears(vec!["live_stream_stop", "witness_evict"]);

    let f = Fixture::new("signin-pick-race");
    let hears = listen(&f);
    lock(&f.screen).locks_during = "witness_pick";
    let told = f
        .owner(HandsReq::WitnessPick {
            bundle_id: APP.into(),
            window_id: None,
        })
        .unwrap_err();
    assert!(told.contains("would_show_secret"), "{told}");
    assert!(witness::latest(&f.home.0, queue::now_ms()).is_none());
    hears(vec!["witness_evict"]);
}

/// Of two forms the proof of one ends nothing: the owner has to clear the lock, or the process has to end.
#[test]
fn a_second_form_during_the_takeover_leaves_the_lock_to_the_owner() {
    let f = Fixture::new("signin-two-forms");
    let form = |c: &str| json!({ "form": c.repeat(64), "form_window": 7 });
    f.says(form("a"));
    f.take_over().unwrap();
    f.says(form("b"));
    f.place();
    f.hand_back().unwrap();
    lock(&f.screen).form_gone = true;
    f.assert_fenced("one of two forms is gone");
    assert!(f.jobs("sign_in_form").is_empty());
}

#[test]
fn the_lock_ends_when_the_helper_proves_that_the_form_is_gone() {
    let f = Fixture::new("signin-form");
    f.says(json!({ "form": "f".repeat(64), "form_window": 7 }));
    f.take_over().unwrap();
    f.place();
    lock(&f.screen).form_gone = true;
    assert_eq!(f.look()["reason"], json!("owner_in_control"));
    assert!(
        f.jobs("sign_in_form").is_empty(),
        "no proof counts while the owner types"
    );
    lock(&f.screen).form_gone = false;
    f.hand_back().unwrap();
    f.assert_fenced("the form is there");
    let asked = f.jobs("sign_in_form").pop().unwrap();
    assert_eq!(
        (asked["form_window"].clone(), asked["form"].clone()),
        (json!(7), json!("f".repeat(64)))
    );
    lock(&f.screen).form_gone = true;
    assert!(f.look().to_string().contains(SECRET));
    assert!(!taint::locked(&f.home.0, APP));
}

/// The app ended and started again while the owner was in it: they may have signed in in the new process.
#[test]
fn an_app_that_restarted_during_the_takeover_is_locked_again() {
    let f = Fixture::new("signin-restarted-app");
    f.take_over().unwrap();
    f.quit_app();
    lock(&f.screen).app = Command::new("/bin/sleep").arg("600").spawn().unwrap();
    f.hand_back().unwrap();
    f.assert_fenced("the next process");
    let locks = taint::locks(&f.home.0).unwrap();
    assert_eq!(locks.len(), 1);
    assert_eq!(locks[0].pid, lock(&f.screen).app.id() as i32);
    f.quit_app();
    assert!(!taint::locked(&f.home.0, APP));
}

/// The owner can type in the next process of the app before Nunchiro reads it, so the form that shows then proves nothing
/// about what they typed: only the end of that process or the owner ends its lock. This holds when the first process
/// ended and when it still runs, and whether the next one is seen by a read of the address or by another start.
#[test]
fn another_process_during_the_takeover_never_gets_a_form() {
    let start = || Command::new("/bin/sleep").arg("600").spawn().unwrap();
    for (first_ended, by_a_read) in [(true, true), (false, true), (true, false), (false, false)] {
        let when = format!("first ended: {first_ended}, by a read: {by_a_read}");
        let f = Fixture::new("signin-next-process");
        f.says(json!({ "form": "a".repeat(64), "form_window": 7 }));
        f.take_over().unwrap();
        let first = lock(&f.screen).app.id() as i32;
        assert!(
            taint::locks(&f.home.0).unwrap()[0].form.is_some(),
            "{when}: nobody typed before the first one was locked"
        );
        if first_ended {
            f.quit_app();
        }
        let mut old = std::mem::replace(&mut lock(&f.screen).app, start());
        if by_a_read {
            f.place();
        } else {
            f.take_over().unwrap();
        }
        let next = lock(&f.screen).app.id() as i32;
        let form_of = |pid: i32| {
            let locks = taint::locks(&f.home.0).unwrap();
            let of = locks.into_iter().find(|l| l.pid == pid);
            of.map(|l| l.form.is_some())
        };
        assert_eq!(form_of(next), Some(false), "{when}");
        assert_eq!(
            form_of(first),
            (!first_ended).then_some(true),
            "{when}: the first one keeps its own"
        );
        let _ = old.kill();
        let _ = old.wait();
        f.hand_back().unwrap();
        lock(&f.screen).form_gone = true;
        f.assert_fenced(&when);
        f.quit_app();
        assert!(!taint::locked(&f.home.0, APP), "{when}");
    }
}

/// A start that fails takes away only a lock that it made itself, never the one of a takeover that goes on.
#[test]
fn a_failed_second_start_leaves_the_lock_of_the_next_process() {
    let f = Fixture::new("signin-second-start");
    f.take_over().unwrap();
    f.quit_app();
    lock(&f.screen).app = Command::new("/bin/sleep").arg("600").spawn().unwrap();
    f.says(json!({ "drained": false }));
    assert!(f.take_over().is_err());
    assert!(taint::locked(&f.home.0, APP));
}

#[test]
fn the_owner_clears_the_lock_and_only_after_the_hand_back() {
    let f = Fixture::new("signin-clear");
    let clear = || {
        f.owner(HandsReq::ClearSignInLock {
            bundle_id: APP.into(),
        })
    };
    f.take_over().unwrap();
    assert!(clear().is_err(), "the owner is still typing");
    assert!(taint::locked(&f.home.0, APP));
    f.hand_back().unwrap();
    assert!(taint::locked(&f.home.0, APP));
    clear().unwrap();
    assert!(f.look().to_string().contains(SECRET));
}

/// A lock file that cannot be read locks every app, and the owner's window can end that too.
#[test]
fn an_unreadable_lock_file_locks_every_app_until_the_owner_clears_it() {
    let f = Fixture::new("signin-unreadable");
    std::fs::write(f.home.0.join(taint::TAINT_FILE), b"{").unwrap();
    f.assert_fenced("unreadable");
    let HandsReply::PaneState { sign_in_locks, .. } = f.owner(HandsReq::PaneState).unwrap() else {
        panic!("pane state");
    };
    assert_eq!(sign_in_locks, [json!({ "bundle_id": "*" })]);
    f.owner(HandsReq::ClearSignInLock {
        bundle_id: "*".into(),
    })
    .unwrap();
    assert!(f.look().to_string().contains(SECRET));
}

/// Another app is not locked, but a picture of it could show the locked one's window: only a newer helper takes it.
#[test]
fn while_any_app_is_locked_an_old_helper_takes_no_picture() {
    let old = Fixture::speaking(
        "signin-old-picture",
        crate::hands::gate::HANDS_ACT_PROTOCOL - 1,
    );
    let data = old.shoot();
    assert_eq!(data["reason"], json!("pixel_witness_unavailable"), "{data}");
    let pid = lock(&old.screen).app.id() as i32;
    taint::add(&old.home.0, lock_of(pid, "com.apple.Preview")).unwrap();
    let data = old.shoot();
    assert_eq!(data["reason"], json!("pixel_witness_unavailable"), "{data}");
}

/// No agent, no terminal of the owner and no relayed device starts, ends or reads a sign-in, or clears its lock.
#[test]
fn sign_in_is_the_window_of_this_mac_only() {
    let f = Fixture::new("signin-window");
    let (session_id, bundle_id) = ("one".to_string(), APP.to_string());
    for req in [
        HandsReq::Takeover {
            session_id: session_id.clone(),
            bundle_id: bundle_id.clone(),
        },
        HandsReq::HandBack {
            session_id: session_id.clone(),
            bundle_id: bundle_id.clone(),
        },
        HandsReq::SignInPlace {
            session_id,
            bundle_id: bundle_id.clone(),
        },
        HandsReq::ClearSignInLock { bundle_id },
    ] {
        assert!(hands::is_owner_window_op(&req), "{req:?}");
        assert_eq!(
            req.access().owner,
            nunchiro_vocab::OwnerAccess::WindowOnly,
            "{req:?}"
        );
        for caller in [
            agent_caller("one", true),
            owner_caller(),
            verified_helper_caller(),
        ] {
            let told = hands::handle_request(&f.home.0, &caller, req.clone(), &f.bridge("one"))
                .unwrap_err();
            let code = HandsRefusalCode::parse(&told);
            assert_eq!(
                code,
                Some(HandsRefusalCode::PermissionDenied),
                "{req:?}: {told}"
            );
        }
    }
    assert!(lock(&f.screen).jobs.is_empty() && steer::taken(&f.home.0).is_empty());
}

#[test]
fn the_card_shows_what_nunchiro_read_and_goes_with_the_hand_back() {
    let f = Fixture::new("signin-card");
    f.says(json!({ "web": true, "nearest": "http://a.com", "outermost": "http://a.com" }));
    let card = f
        .ask_sign_in(Some("This is bank.com,\nsee https://bank.com"))
        .unwrap();
    let items = f.cards();
    let Some(OwnerAsk::HandsHandoff {
        kind, place, note, ..
    }) = &items[0].owner
    else {
        panic!("{items:?}");
    };
    assert_eq!(
        (kind.as_str(), place.app_name.as_str()),
        ("sign_in", "TextEdit")
    );
    assert_eq!(place.web.as_ref().unwrap().state, OriginState::Http);
    assert_eq!(note.as_deref(), Some("This is see"));
    assert_eq!(items[0].text, "sign in to TextEdit by hand");
    let again = f.ask_sign_in(None).unwrap();
    assert_eq!(f.cards().len(), 1, "one card for one app");

    let told = f.answer(&again, queue::Answer::AllowOnce).unwrap_err();
    assert!(told.contains("window on this Mac only"), "{card}: {told}");
    f.take_over().unwrap();
    assert_eq!(f.cards().len(), 1, "it stays for Done, go on");
    assert!(
        f.answer(&again, queue::Answer::Deny).is_err(),
        "a No does not end a Takeover"
    );
    assert!(f.ask_sign_in(None).is_err(), "the owner is at it");
    f.hand_back().unwrap();
    assert!(f.cards().is_empty());
    assert!(taint::locked(&f.home.0, APP));
}

#[test]
fn a_hand_off_needs_a_lease_and_a_known_kind_and_ends_with_a_stop() {
    let f = Fixture::new("signin-ask");
    let ask = |sid: &str, reason: &str| {
        let req = HandsReq::HandoffRequest {
            bundle_id: APP.into(),
            reason: reason.into(),
            note: None,
        };
        let caller = agent_caller(sid, true);
        hands::handle_request(&f.home.0, &caller, req, &f.bridge(sid))
    };
    assert!(
        ask("two", "sign_in")
            .unwrap_err()
            .contains("no Hands lease")
    );
    assert!(ask("one", "pay").unwrap_err().contains("sign_in"));
    assert!(f.cards().is_empty());
    for end in [steer::Steer::Moved, steer::Steer::OwnerStop] {
        ask("one", "code").unwrap();
        hands_steer::steered(&mut lock(&f.sessions), "one", end);
        assert_eq!(f.cards().is_empty(), end == steer::Steer::OwnerStop);
    }
}

#[test]
fn a_forgotten_takeover_ends_after_30_minutes_and_the_lock_stays() {
    let f = Fixture::new("signin-forgotten");
    f.ask_sign_in(None).unwrap();
    f.take_over().unwrap();
    let start = queue::now_ms();
    let at =
        |min: u64| super::super::hands::expire_cards(&mut lock(&f.sessions), start + min * 60_000);
    at(29);
    assert_eq!((steer::taken(&f.home.0).len(), f.cards().len()), (1, 1));
    at(31);
    assert_eq!((steer::taken(&f.home.0).len(), f.cards().len()), (0, 0));
    assert!(taint::locked(&f.home.0, APP));
    snapped(&f.home.0, "one", "s");
    let held = steer::check_act(&f.home.0, "one", APP, "s").unwrap_err();
    assert_eq!(held.reason, "owner_stopped", "nobody spoke to it yet");
}
