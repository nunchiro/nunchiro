//! Every job the core can send to the helper, against the four rules each of them keeps: none is delivered after the
//! owner's stop, after its lease is revoked, after the run it belongs to is over, or to a helper below the protocol it
//! needs. Asked as an agent or the window asks, and judged only by what the helper receives.
use super::*;
use crate::hands::broker::{self, Broker, HandsJob};
use crate::hands::gate::HANDS_ACT_PROTOCOL as ACT;
use crate::hands::signin::SIGN_IN_PROTOCOL as SIGN_IN;
use crate::hands::vault::VAULT_PROTOCOL as VAULT;
use nunchiro_wire::HANDS_PROTOCOL_VERSION as PICTURE;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TEXT_EDIT: &str = "com.apple.TextEdit";
/// The field of a password, and the sign-in that goes into it.
const FIELD: u32 = 3;
pub(super) const ITEM: &str = "v1";

/// A helper that takes one job at a time and keeps the name of each. A job it is told to hold stays in the core's
/// queue, as it does while the real helper is busy with another one.
struct Line {
    broker: Arc<Broker>,
    speaks: AtomicU32,
    hold: Mutex<Option<String>>,
    /// A job it takes and answers only when it is let go: the real helper is at work in the app.
    keeps: Mutex<Option<String>>,
    /// The held job is the next one in the queue.
    waits: AtomicBool,
    got: Mutex<Vec<String>>,
    /// What a verb gives back besides its snapshot.
    seen: Mutex<Value>,
    /// Looks at the queue so far.
    rounds: AtomicU64,
    end: AtomicBool,
}

/// What the table calls a job: its op, or its verb. A check of a verb is a job of its own.
fn name(job: &HandsJob) -> String {
    match job.args["verb"]["verb"].as_str() {
        Some(verb) if job.args["precheck"] == json!(true) => format!("{verb}, check"),
        Some(verb) => verb.to_string(),
        None => job.op.clone(),
    }
}

impl Line {
    fn poll(&self, take: bool, wait: u64) -> Option<HandsJob> {
        let speaks = Some(self.speaks.load(Ordering::SeqCst));
        let wait = Duration::from_millis(wait);
        self.broker
            .next_with_options(None, vec![], speaks, !take, wait)
    }

    fn run(&self) {
        let mut said = 0;
        while !self.end.load(Ordering::SeqCst) {
            let next = self.broker.queued_for_test().first().map(name);
            let held = next.is_some() && next == *self.hold.lock().unwrap();
            self.waits.store(held, Ordering::SeqCst);
            let speaks = self.speaks.load(Ordering::SeqCst);
            // A poll that takes nothing does not say which protocol the helper speaks.
            let take = !held && (next.is_some() || said != speaks);
            if take {
                said = speaks;
            }
            let job = self.poll(take, if take { 0 } else { 5 });
            self.rounds.fetch_add(1, Ordering::SeqCst);
            if let Some(job) = job.filter(|j| j.id != 0) {
                self.got.lock().unwrap().push(name(&job));
                let kept = || *self.keeps.lock().unwrap() == Some(name(&job));
                while kept() && !self.end.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                // Unknown when a stop gave the job up meanwhile.
                let _ = self.broker.done(job.id, Ok(self.answer(&job)));
            }
        }
    }

    fn answer(&self, job: &HandsJob) -> Value {
        let mut out = match job.op.as_str() {
            "hands_verb" => {
                let mut out = json!({ "snapshot_id": "snap-1", "elements": [] });
                let more = self.seen.lock().unwrap().as_object().unwrap().clone();
                out.as_object_mut().unwrap().extend(more);
                out
            }
            "app_identify" => json!({
                "bundle_id": job.args["bundle_id"], "app_name": "Some app", "maker": "Apple",
                "team_id": "APPLE", "electron": false, "browser": false,
            }),
            "vault_list" => json!({ "items": [{
                "id": ITEM, "label": "Work", "app_bundle_id": CALC, "team_id": "APPLE", "origin": null,
                "has_password": true, "has_totp": true, "once": false, "created_at_ms": 1, "used_at_ms": null,
            }] }),
            "vault_unlock" => json!({ "unlocked": true }),
            "code_panel" => json!({ "shown": true }),
            "secret_sheet" | "secret_sheet_state" => json!({ "sheet": "s1", "state": "open" }),
            "fill_secret" => json!({ "ok": true, "kept": true }),
            op if op.starts_with("sign_in_") || op == "fill_look" => place(),
            _ => json!({ "armed": true, "apps": [], "items": [] }),
        };
        if job.op == "fill_look" {
            out["browser"] = json!(false);
            out["witness_hash"] = json!("a".repeat(64));
            out["field"] = json!({
                "secure": true, "single_line": false, "empty": true, "names": "Password", "label": "Password",
            });
        }
        out
    }
}

/// What a `sign_in_*` job says of the app, whose process is this one, with a form on its screen.
fn place() -> Value {
    let pid = std::process::id() as i32;
    let (sec, usec) = broker::process_start_stamp(pid).unwrap();
    json!({
        "bundle_id": CALC, "team_id": "APPLE", "app_name": "Calculator", "maker": "Apple",
        "pid": pid, "start_sec": sec, "start_usec": usec, "drained": true, "web": false, "gone": false,
        "form": "f".repeat(64), "form_window": 7,
    })
}

/// A core whose helper is a `Line`.
pub(super) struct Desk {
    pub(super) core: Core,
    line: Arc<Line>,
    /// The last action a run nobody watches has in Notes: with its end the run is over.
    last: Mutex<Option<lease::OpHold>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.line.end.store(true, Ordering::SeqCst);
        let _ = self.thread.take().unwrap().join();
    }
}

impl Desk {
    /// A bot's seat with the owner's lease for Calculator that reads its text, in a run that a schedule began. With
    /// `watched`, the owner asked for the run.
    pub(super) fn new(watched: bool) -> Self {
        let core = Core::new();
        let bot = core.mate("Mira");
        core.chat("seat", json!({ "teammate": bot }));
        for (app, profile) in [(CALC, "trusted_app"), (NOTES, "smooth")] {
            core.allow(app, "APPLE", false);
            core.change(json!({ "kind": "profile", "bundle_id": app, "profile": profile }));
        }
        core.change(json!({ "kind": "bot", "bundle_id": NOTES, "bot": bot, "start": "auto" }));
        core.button("Back");
        core.steer("seat", Steer::OwnerPrompt);
        core.yes(&core.card("seat", CALC), true).unwrap();
        if !watched {
            core.fire("seat");
        }
        Self::with(core)
    }

    /// The run also uses Notes, and one action is left there, which is on its way.
    fn use_up_notes(&self) {
        started(self.core.use_app("seat", NOTES));
        *self.last.lock().unwrap() = Some(last_action_in_notes(&self.core));
    }

    pub(super) fn with(mut core: Core) -> Self {
        let seen = core.helper.seen.lock().unwrap().clone();
        core.helper.stop();
        let line = Arc::new(Line {
            broker: broker::for_home(&core.home),
            speaks: AtomicU32::new(ACT),
            hold: Mutex::default(),
            keeps: Mutex::default(),
            waits: AtomicBool::new(false),
            got: Mutex::default(),
            seen: Mutex::new(seen),
            rounds: AtomicU64::new(0),
            end: AtomicBool::new(false),
        });
        let polls = line.clone();
        let thread = Some(std::thread::spawn(move || polls.run()));
        Self {
            core,
            line,
            last: Mutex::default(),
            thread,
        }
    }

    pub(super) fn got(&self, job: &str) -> bool {
        self.line.got.lock().unwrap().iter().any(|j| j == job)
    }

    pub(super) fn hold(&self, job: &str) {
        *self.line.hold.lock().unwrap() = Some(job.into());
    }

    /// The helper takes `job` and answers it only after `release`.
    pub(super) fn keep(&self, job: &str) {
        *self.line.keeps.lock().unwrap() = Some(job.into());
    }

    /// The held job is the next one in the queue.
    pub(super) fn waits(&self) -> bool {
        self.line.waits.load(Ordering::SeqCst)
    }

    /// The helper is free again: it looks for its next job a few times.
    pub(super) fn release(&self) {
        *self.line.hold.lock().unwrap() = None;
        *self.line.keeps.lock().unwrap() = None;
        self.line_looks();
    }

    fn line_looks(&self) {
        let until = self.line.rounds.load(Ordering::SeqCst) + 4;
        wait_for("the helper's next looks", || {
            self.line.rounds.load(Ordering::SeqCst) >= until
        });
    }

    pub(super) fn older_helper(&self, speaks: u32) {
        self.line.speaks.store(speaks, Ordering::SeqCst);
        if self.line.hold.lock().unwrap().is_none() {
            self.line_looks();
        }
    }

    fn verb(&self, verb: Value) -> Result<Value, String> {
        self.core.ask("seat", verb_of(verb))
    }

    /// The button of the next check, and the snapshot it is in.
    fn look(&self) -> Value {
        self.core.snapshot("seat", CALC).unwrap()["data"].clone()
    }

    pub(super) fn fill_card(&self) -> Value {
        let seen = self.look();
        let ask = json!({
            "op": "hands_fill_request", "bundle_id": CALC, "snapshot_id": seen["snapshot_id"],
            "index": FIELD, "kind": "password",
        });
        self.core.ask("seat", ask).unwrap()["card_id"].clone()
    }

    fn sign_in_card(&self) {
        let ask = json!({ "op": "hands_handoff_request", "bundle_id": CALC, "reason": "sign_in" });
        self.core.ask("seat", ask).unwrap();
    }

    /// A request of the window about the chat's app.
    fn by_hand(&self, op: &str) -> Result<Value, String> {
        let (session, app) = (self.core.id("seat"), CALC);
        self.core
            .window(json!({ "op": op, "session_id": session, "bundle_id": app }))
    }

    /// A Calendar, Reminders, Notes or Shortcuts read of the chat, whose Reach opens them.
    fn bridge(&self, req: HandsReq) -> Result<Value, String> {
        let caller = HandsCaller {
            owner: false,
            owner_window: false,
            under_holder: false,
            core_under_holder: false,
            session_id: Some(self.core.id("seat")),
            reach: Some(reach(true, true)),
            door: HandsDoor::ByReach { private: true },
            binding_epoch: 1,
            outside_token: false,
            peer_sig_ok: false,
            peer_sig_err: None,
            peer_pid: None,
        };
        let outbox = RegistryOutbox {
            sessions: &self.core.reg,
            caller_key: self.core.id("seat"),
        };
        crate::hands::handle_request(&self.core.home, &caller, req, &outbox)
            .map(|reply| serde_json::to_value(reply).unwrap())
    }

    /// A write the owner approved, as far as the helper's job.
    fn write(&self, op: &str, given: &Value) -> Result<Value, String> {
        let text = |key: &str| given[key].as_str().unwrap();
        let (effect, binding) = (text("effect"), text("binding"));
        let at = given["at"].as_u64().unwrap();
        let wait = Duration::from_secs(5);
        crate::hands::execute_staged_effect(
            &self.core.home,
            effect,
            op,
            &given["args"],
            binding,
            1,
            at,
            wait,
        )
    }
}

/// Uses what the run has in Notes but for one action, and starts that one.
fn last_action_in_notes(core: &Core) -> lease::OpHold {
    let (id, leases) = (core.id("seat"), lease::for_home(&core.home));
    loop {
        let now = crate::queue::now_ms();
        let hold = leases.reserve_op(&id, NOTES, "APPLE", now).unwrap();
        leases.start_op(&hold, now).unwrap();
        let notes = |l: &lease::LeaseView| l.bundle_id == NOTES && l.ops_left == 0;
        if leases.list(Some(&id), now).iter().any(notes) {
            return hold;
        }
        leases.settle_op(hold, lease::OpEnd::Ran);
    }
}

fn verb_of(verb: Value) -> Value {
    json!({ "op": "hands_verb", "target": CALC, "verb": verb })
}

fn act_of(given: &Value, verb: Value) -> Value {
    let mut ask = verb_of(verb);
    ask["snapshot_id"] = given["snapshot_id"].clone();
    ask
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Rule {
    /// Esc, or Pause in the menu bar, for the chat.
    Esc,
    StopEverything,
    Revoked,
    RunOver,
    OlderHelper,
}

const RULES: [Rule; 5] = [
    Rule::Esc,
    Rule::StopEverything,
    Rule::Revoked,
    Rule::RunOver,
    Rule::OlderHelper,
];

/// When the job was asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Asked {
    /// Before: it waited for the helper when the rule began to hold.
    Before,
    After,
}

/// Who asks for a job and under what, which says the rules it keeps.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// The chat, under its lease.
    Chat,
    /// The chat, before it has a lease for the app.
    NoLease,
    /// What the owner said Yes to, in a run they asked for.
    Approved,
    /// The owner, in the window. Some of it shows an app that a chat has.
    Owner { view: bool },
    /// Calendar, Reminders, Notes and Shortcuts.
    Bridge,
}

struct Row {
    job: &'static str,
    /// The protocol the helper must speak.
    needs: u32,
    kind: Kind,
    /// What is there before anything is asked.
    given: fn(&Desk) -> Value,
    ask: fn(&Desk, &Value) -> Result<Value, String>,
}

impl Row {
    fn name(&self) -> String {
        let yes = (self.kind == Kind::Approved).then_some(" after a Yes");
        format!("{}{}", self.job, yes.unwrap_or_default())
    }

    /// Why the rule is not for this job, with the place that says so.
    fn exempt(&self, rule: Rule, asked: Asked) -> Option<&'static str> {
        use Kind::{Approved, Bridge, Chat, NoLease, Owner};
        Some(match (rule, self.kind) {
            (Rule::Esc, Owner { .. }) if asked == Asked::After => {
                "Esc stops one chat, not the owner's own requests (the head of `hands/latch.rs`)"
            }
            (Rule::Esc, Bridge) if asked == Asked::After => {
                "only a stop of everything covers the bridges (the head of `hands/latch.rs`)"
            }
            (Rule::Revoked | Rule::RunOver, Bridge) => {
                "a bridge needs private Reach and no lease or run (`hands::check_private_reach`)"
            }
            (Rule::Revoked, NoLease) => {
                "asked for before there is a lease (`hands::handle_lease_request`)"
            }
            (Rule::Revoked, Owner { view: false }) | (Rule::RunOver, Owner { .. }) => {
                "the owner's own request needs no lease and no run (`gate::refusal`, `Authority::Owner`)"
            }
            (Rule::RunOver, Approved) => {
                "only a run nobody watches is over (`run_is_over` in `hands/lease/runs.rs`)"
            }
            (Rule::OlderHelper, _) if self.needs == 0 => {
                "any helper may read for the bridges (`gate::class`)"
            }
            (_, Chat | NoLease | Approved | Owner { .. } | Bridge) => return None,
        })
    }
}

fn none(_: &Desk) -> Value {
    Value::Null
}

fn rows() -> Vec<Row> {
    let mut all = chat_rows();
    all.extend(act_rows());
    all.extend(sign_in_rows());
    all.extend(owner_rows());
    all.extend(bridge_rows());
    all
}

fn chat_rows() -> Vec<Row> {
    let row = |job, needs, kind, ask| Row {
        job,
        needs,
        kind,
        given: none,
        ask,
    };
    vec![
        row("windows", ACT, Kind::Chat, |d, _| {
            d.verb(json!({ "verb": "windows", "app": CALC }))
        }),
        row("snapshot", ACT, Kind::Chat, |d, _| {
            d.core.snapshot("seat", CALC)
        }),
        row("screenshot", PICTURE, Kind::Chat, |d, _| {
            d.verb(json!({ "verb": "screenshot", "window": "main" }))
        }),
        // It names no protocol of its own, and it is a verb of Layer 2 like the two reads above.
        row("apps", ACT, Kind::Chat, |d, _| {
            d.core.ask(
                "seat",
                json!({ "op": "hands_verb", "verb": { "verb": "apps" } }),
            )
        }),
        Row {
            job: "kill_switch_arm",
            needs: ACT,
            kind: Kind::NoLease,
            given: |d| {
                d.core.allow(TEXT_EDIT, "APPLE", false);
                lease::for_home(&d.core.home).disarm_kill_switch();
                Value::Null
            },
            ask: |d, _| d.core.use_app("seat", TEXT_EDIT),
        },
        row("app_identify", ACT, Kind::NoLease, |d, _| {
            d.core.use_app("seat", TEXT_EDIT)
        }),
    ]
}

fn act_rows() -> Vec<Row> {
    let row = |job, ask| Row {
        job,
        needs: ACT,
        kind: Kind::Chat,
        given: Desk::look,
        ask,
    };
    let field = |d: &Desk| {
        let mut seen = d.line.seen.lock().unwrap();
        seen["role"] = json!("AXTextField");
        seen["label"] = json!("Search");
        seen["title"] = json!("Search");
        seen["is_single_line"] = json!(true);
        drop(seen);
        d.look()
    };
    vec![
        row("press, check", |d, at| {
            let press = act_of(at, json!({ "verb": "press", "index": 1 }));
            d.core.ask("seat", press)
        }),
        row("press", |d, at| {
            let press = act_of(at, json!({ "verb": "press", "index": 1 }));
            d.core.ask("seat", press)
        }),
        Row {
            given: field,
            ..row("set_value", |d, at| {
                let set = json!({ "verb": "set_value", "index": 1, "text": "milk" });
                d.core.ask("seat", act_of(at, set))
            })
        },
        Row {
            given: |d| {
                d.line.seen.lock().unwrap()["role"] = json!("AXPopUpButton");
                d.look()
            },
            ..row("select", |d, at| {
                let select = json!({ "verb": "select", "index": 1, "option": "Back" });
                d.core.ask("seat", act_of(at, select))
            })
        },
        row("menu", |d, at| {
            let menu = json!({ "verb": "menu", "path": ["View", "Zoom In"] });
            d.core.ask("seat", act_of(at, menu))
        }),
        row("scroll", |d, at| {
            let scroll = act_of(at, json!({ "verb": "scroll", "down": true }));
            d.core.ask("seat", scroll)
        }),
        Row {
            job: "press",
            needs: ACT,
            kind: Kind::Approved,
            given: |d| {
                d.line.seen.lock().unwrap()["label"] = json!("Delete");
                d.line.seen.lock().unwrap()["title"] = json!("Delete");
                let press = act_of(&d.look(), json!({ "verb": "press", "index": 1 }));
                d.core.ask("seat", press).unwrap()["data"]["card"].clone()
            },
            ask: |d, card| {
                let yes = json!({ "op": "hands_step_allow", "card_id": card, "remember": false });
                d.core.window(yes)
            },
        },
    ]
}

fn sign_in_rows() -> Vec<Row> {
    let row = |job, needs, kind, given, ask| Row {
        job,
        needs,
        kind,
        given,
        ask,
    };
    let pick = |d: &Desk, card: &Value| {
        let pick = json!({ "op": "hands_fill_allow", "card_id": card, "item": ITEM });
        d.core.window(pick)
    };
    let owner = Kind::Owner { view: false };
    vec![
        row("fill_look", VAULT, Kind::Chat, Desk::look, |d, at| {
            let ask = json!({
                "op": "hands_fill_request", "bundle_id": CALC, "snapshot_id": at["snapshot_id"],
                "index": FIELD, "kind": "password",
            });
            d.core.ask("seat", ask)
        }),
        // It writes, so it needs the helper that ends at Pause and Esc.
        row("fill_secret", ACT, Kind::Chat, Desk::fill_card, pick),
        row("vault_unlock", VAULT, owner, Desk::fill_card, pick),
        row("sign_in_place", SIGN_IN, Kind::Chat, none, |d, _| {
            let ask =
                json!({ "op": "hands_handoff_request", "bundle_id": CALC, "reason": "sign_in" });
            d.core.ask("seat", ask)
        }),
        row("sign_in_drain", SIGN_IN, owner, none, |d, _| {
            d.by_hand("hands_takeover")
        }),
        row(
            "sign_in_form",
            SIGN_IN,
            Kind::Chat,
            |d| {
                d.by_hand("hands_takeover").unwrap();
                d.by_hand("hands_hand_back").unwrap()
            },
            |d, _| d.core.snapshot("seat", CALC),
        ),
        row(
            "secret_sheet",
            VAULT,
            owner,
            |d| {
                d.sign_in_card();
                Value::Null
            },
            |d, _| d.by_hand("hands_secret_sheet"),
        ),
        row("secret_sheet_state", VAULT, owner, none, |d, _| {
            let ask = json!({ "op": "hands_secret_sheet_state", "sheet": "s1" });
            d.core.window(ask)
        }),
        row(
            "code_panel",
            VAULT,
            owner,
            |d| {
                d.sign_in_card();
                d.by_hand("hands_takeover").unwrap()
            },
            |d, _| {
                let (session, app) = (d.core.id("seat"), CALC);
                d.core.window(json!({
                    "op": "hands_code_panel", "session_id": session, "bundle_id": app, "item": ITEM,
                }))
            },
        ),
    ]
}

fn owner_rows() -> Vec<Row> {
    let row = |job, needs, view, ask| Row {
        job,
        needs,
        kind: Kind::Owner { view },
        given: none,
        ask,
    };
    vec![
        row("vault_list", VAULT, false, |d, _| {
            d.core.window(json!({ "op": "hands_vault_list" }))
        }),
        // Both delete what the owner keeps.
        row("vault_remove", ACT, false, |d, _| {
            d.core
                .window(json!({ "op": "hands_vault_remove", "id": ITEM }))
        }),
        row("vault_wipe", ACT, false, |d, _| {
            d.core.window(json!({ "op": "hands_vault_wipe" }))
        }),
        row("app_icon", ACT, false, |d, _| {
            // One of its own: the core keeps every icon it has read.
            let app = "com.example.paint";
            d.core
                .window(json!({ "op": "hands_mac_app_icon", "bundle_id": app }))
        }),
        row("apps_running", ACT, false, |d, _| {
            d.core.window(json!({ "op": "hands_running_apps" }))
        }),
        row("witness_pick", PICTURE, true, |d, _| {
            d.core
                .window(json!({ "op": "hands_witness_pick", "bundle_id": CALC }))
        }),
        row("live_stream_start", PICTURE, true, |d, _| {
            d.core
                .window(json!({ "op": "hands_live_stream_start", "bundle_id": CALC }))
        }),
    ]
}

fn bridge_rows() -> Vec<Row> {
    let read = |job, ask| Row {
        job,
        needs: 0,
        kind: Kind::Bridge,
        given: none,
        ask,
    };
    macro_rules! write_row {
        ($op:literal, $args:expr) => {
            Row {
                job: $op,
                needs: ACT,
                kind: Kind::Bridge,
                given: |d| approved_write(d, $op, $args),
                ask: |d, given| d.write($op, given),
            }
        };
    }
    vec![
        read("calendar_list", |d, _| {
            d.bridge(HandsReq::CalendarList {
                from: None,
                to: None,
                calendar: None,
            })
        }),
        read("calendar_get", |d, _| {
            d.bridge(HandsReq::CalendarGet {
                event_id: "ev-1".into(),
                calendar: None,
            })
        }),
        read("reminders_list", |d, _| {
            d.bridge(HandsReq::RemindersList {
                list: None,
                include_completed: false,
            })
        }),
        read("notes_search", |d, _| {
            d.bridge(HandsReq::NotesSearch {
                query: "milk".into(),
                limit: None,
            })
        }),
        read("notes_read", |d, _| {
            d.bridge(HandsReq::NotesRead {
                note_id: "n-1".into(),
            })
        }),
        read("shortcut_list", |d, _| d.bridge(HandsReq::ShortcutList)),
        write_row!(
            "calendar_create",
            json!({ "summary": "Lunch", "startTime": "2026-12-10T10:00:00", "endTime": "2026-12-10T10:30:00" })
        ),
        write_row!(
            "calendar_move",
            json!({ "event_id": "ev-1", "startTime": "2026-12-10T10:00:00", "endTime": "2026-12-10T10:30:00" })
        ),
        write_row!("reminder_add", json!({ "title": "Milk" })),
        write_row!("reminder_complete", json!({ "reminder_id": "r-1" })),
        write_row!(
            "shortcut_run",
            json!({ "name": "Deploy", "content_sha256": "e".repeat(64) })
        ),
    ]
}

/// Stages the write and gives it the owner's Yes, so that only the run is left.
fn approved_write(desk: &Desk, op: &str, args: Value) -> Value {
    let home = &desk.core.home;
    if op == "shortcut_run" {
        crate::hands::shortcuts::ShortcutStore::with_lock(home, |s| {
            s.allow("Deploy", &"e".repeat(64), 1_000)
        })
        .unwrap();
    }
    let now = crate::queue::now_ms();
    let staged = crate::hands::stage_effect_only(home, op, &args, now).unwrap();
    crate::hands::approve_and_ready_effect_for_test(home, &staged.effect_id, now).unwrap();
    json!({
        "effect": staged.effect_id, "binding": staged.binding_hash, "args": args,
        "at": now + crate::outbox::UNDO_MS + 10,
    })
}

/// The owner ends the chat's lease for the app in Settings.
pub(super) fn revoke(core: &Core, chat: &str, app: &str) -> Result<Value, String> {
    let leases = core.leases(chat);
    let row = leases.iter().find(|l| l["bundle_id"] == app).unwrap();
    core.window(json!({
        "op": "hands_lease_revoke", "lease_id": row["lease_id"],
        "session_id": row["session_id"], "bundle_id": row["bundle_id"],
    }))
}

/// What happens to the job: the moment from which the rule holds.
fn begin(desk: &Desk, rule: Rule, needs: u32) {
    let core = &desk.core;
    match rule {
        Rule::Esc => core.esc("seat"),
        Rule::StopEverything => {
            core.window(json!({ "op": "hands_kill_switch", "reason": "owner" }))
                .unwrap();
        }
        Rule::Revoked => {
            revoke(core, "seat", CALC).unwrap();
        }
        Rule::RunOver => {
            let leases = lease::for_home(&core.home);
            let last = desk.last.lock().unwrap().take().unwrap_or_else(|| {
                core.fire("seat");
                let terms = lease::Terms {
                    profile: nunchiro_vocab::HandsProfile::Careful,
                    auto: true,
                    who: Some("Mira".into()),
                    app_name: "Notes".into(),
                    ..Default::default()
                };
                let given = leases.grant_auto(
                    &core.id("seat"),
                    NOTES,
                    "APPLE",
                    &terms,
                    crate::queue::now_ms(),
                    || true,
                );
                assert!(matches!(given, Ok(lease::Auto::Given(_))), "{given:?}");
                last_action_in_notes(core)
            });
            leases.settle_op(last, lease::OpEnd::Ran);
            let over = leases.check_run(&core.id("seat"));
            assert_eq!(over, Err(lease::run_over()), "the run is over");
        }
        Rule::OlderHelper => desk.older_helper(needs - 1),
    }
}

/// Whether the helper received the job although the rule held.
fn delivered(row: &Row, rule: Rule, asked: Asked) -> Result<bool, String> {
    // Requests for credentials can only queue in an attended chat. For the run boundary, start
    // the schedule after the request queues, then exhaust its budget as for every other row.
    let credentials = matches!(
        row.job,
        "fill_look"
            | "fill_secret"
            | "vault_unlock"
            | "sign_in_place"
            | "secret_sheet"
            | "code_panel"
    );
    let desk = Desk::new(row.kind == Kind::Approved || credentials);
    if rule == Rule::RunOver && !credentials {
        desk.use_up_notes();
    }
    let given = (row.given)(&desk);
    if asked == Asked::After {
        begin(&desk, rule, row.needs);
        desk.line.got.lock().unwrap().clear();
        let reply = (row.ask)(&desk, &given);
        // A Yes is answered before its run is: the job has a second and a half to show.
        for _ in 0..150 {
            if reply.is_err() || desk.got(row.job) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        return Ok(desk.got(row.job));
    }
    desk.hold(row.job);
    desk.line.got.lock().unwrap().clear();
    std::thread::scope(|s| {
        let call = s.spawn(|| (row.ask)(&desk, &given));
        // Twenty seconds for the job to reach the queue.
        let mut looks = 0;
        while !desk.waits() {
            looks += 1;
            if looks > 4_000 {
                desk.line.broker.kill_switch_abort(true);
                let got = desk.line.got.lock().unwrap().clone();
                return Err(format!("never queued: {:?} after {got:?}", call.join()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        begin(&desk, rule, row.needs);
        desk.release();
        let got = desk.got(row.job);
        // Whoever still waits for an answer waits no longer.
        desk.line.broker.kill_switch_abort(true);
        let _ = call.join();
        Ok(got)
    })
}

struct Cell {
    row: usize,
    rule: Rule,
    asked: Asked,
    /// `Ok(true)`: the helper received it.
    got: Result<bool, String>,
}

fn walk(rows: &[Row]) -> Vec<Cell> {
    let mut todo = Vec::new();
    for (row, of) in rows.iter().enumerate() {
        for rule in RULES {
            for asked in [Asked::Before, Asked::After] {
                if of.exempt(rule, asked).is_none() {
                    todo.push((row, rule, asked));
                }
            }
        }
    }
    let (next, cells) = (AtomicU64::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some(&(row, rule, asked)) =
                    todo.get(next.fetch_add(1, Ordering::SeqCst) as usize)
                {
                    let got = delivered(&rows[row], rule, asked);
                    cells.lock().unwrap().push(Cell {
                        row,
                        rule,
                        asked,
                        got,
                    });
                }
            });
        }
    });
    cells.into_inner().unwrap()
}

/// The table as text: one line for each job, and under it why a rule is not for it.
fn table(rows: &[Row], cells: &[Cell]) -> String {
    let mut out = format!("{:<20} needs", "job");
    for rule in RULES {
        let _ = write!(out, " | {:<21}", format!("{rule:?} (before/after)"));
    }
    out.push('\n');
    let mut reasons: Vec<&str> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let _ = write!(out, "{:<20} v{:<4}", row.name(), row.needs);
        for rule in RULES {
            for why in [Asked::Before, Asked::After].map(|asked| row.exempt(rule, asked)) {
                if let Some(why) = why.filter(|why| !reasons.contains(why)) {
                    reasons.push(why);
                }
            }
            let word = |asked| {
                if let Some(why) = row.exempt(rule, asked) {
                    let n = reasons.iter().position(|r| *r == why).unwrap();
                    return format!("-{}", n + 1);
                }
                let hit = |c: &&Cell| c.row == at && c.rule == rule && c.asked == asked;
                match &cells.iter().find(hit).unwrap().got {
                    Ok(true) => "FAIL".into(),
                    Ok(false) => "ok".into(),
                    Err(_) => "NOT TESTED".to_string(),
                }
            };
            let both = format!("{} / {}", word(Asked::Before), word(Asked::After));
            let _ = write!(out, " | {both:<21}");
        }
        out.push('\n');
    }
    for (n, why) in reasons.iter().enumerate() {
        let _ = writeln!(out, "-{}: {why}", n + 1);
    }
    out
}

#[test]
fn no_job_reaches_the_helper_once_its_stop_lease_run_or_protocol_says_no() {
    let rows = rows();
    let cells = walk(&rows);
    let table = table(&rows, &cells);
    eprintln!("{table}");
    let of = |c: &&Cell| format!("{} {:?} {:?}", rows[c.row].name(), c.rule, c.asked);
    let untested: Vec<String> = cells
        .iter()
        .filter_map(|c| Some(format!("{}: {}", of(&c), c.got.as_ref().err()?)))
        .collect();
    assert!(
        untested.is_empty(),
        "rows the test never reached: {untested:#?}"
    );
    let mut broken: Vec<String> = cells
        .iter()
        .filter(|c| c.got == Ok(true))
        .map(|c| of(&c))
        .collect();
    broken.sort();
    assert!(
        broken.is_empty(),
        "delivered all the same: {broken:#?}\n{table}"
    );
}
