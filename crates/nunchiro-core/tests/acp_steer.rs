//! Integration tests for ACP `SteerNow` (UX-MID-01 Part C / §4, §6.4).
#[path = "fixtures/home.rs"]
mod home;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const FAKE: &str = "[[agent]]\nname = \"fake\"\n{fake}]\nenv = []\n";
const TIMEOUT: Duration = Duration::from_secs(15);

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py")
}

struct Core {
    home: PathBuf,
    project: PathBuf,
    log: PathBuf,
    _guard: home::ServeGuard,
}

impl Core {
    fn new(tag: &str, extra_env: &[(&str, &str)]) -> Self {
        let home = home::short(tag);
        let project = home::short(&format!("{tag}p"));
        let log = home.join("agent.log");
        let fake = format!(
            "command = \"/usr/bin/python3\"\nargs = [{:?}, {:?}",
            fixture().display().to_string(),
            log.display().to_string()
        );
        fs::write(home.join("agents.toml"), FAKE.replace("{fake}", &fake)).unwrap();
        let guard = home::spawn_serve_logged(&home, extra_env, &home.join("core.log"));
        Self {
            home,
            project,
            log,
            _guard: guard,
        }
    }

    fn raw(&self, request: Value) -> Value {
        let token = fs::read_to_string(self.home.join("core.token")).unwrap_or_default();
        let Ok(mut s) = UnixStream::connect(self.home.join("core.sock")) else {
            return Value::Null;
        };
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let line = json!({"token": token.trim(), "request": request}).to_string() + "\n";
        s.write_all(line.as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = BufReader::new(s).read_line(&mut reply);
        serde_json::from_str(&reply).unwrap_or(Value::Null)
    }

    fn approve(&self, name: &str) {
        let hash = self.raw(json!({"op":"acp_agent_status","name":name}))["Ok"]["view"]["hash"]
            .as_str()
            .expect("agent hash")
            .to_string();
        let ok = self.raw(json!({"op":"acp_agent_grant","name":name,"hash":hash}));
        assert!(ok["Ok"].is_object(), "approve {name}: {ok}");
    }

    fn start_acp(&self) -> String {
        self.approve("fake");
        let reply = self.raw(json!({
            "op": "start",
            "session": {
                "kind": "acp",
                "project": self.project,
                "args": ["fake"],
                "resume": null
            }
        }));
        let id = reply["Ok"]["session"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("start: {reply}"))
            .to_string();
        home::wait_until("acp handshake ready", TIMEOUT, || {
            let s = self.session(&id);
            if s["state"] == "running" && !self.logged("session/new").is_empty() {
                Ok(())
            } else {
                Err(s)
            }
        });
        // Wait briefly for Ready event to be pumped so session_id is known.
        home::wait_until("acp session ready for prompts", TIMEOUT, || {
            let s = self.session(&id);
            if s["model"].is_string() {
                Ok(())
            } else {
                Err(s)
            }
        });
        id
    }

    fn session(&self, id: &str) -> Value {
        let snap = self.raw(json!({"op": "snapshot"}));
        snap["Ok"]["sessions"]
            .as_array()
            .and_then(|arr| arr.iter().find(|s| s["id"] == id))
            .cloned()
            .unwrap_or(Value::Null)
    }

    fn logged_all(&self) -> Vec<Value> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    fn logged(&self, method: &str) -> Vec<Value> {
        self.logged_all()
            .into_iter()
            .filter(|m| m["method"] == method)
            .collect()
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
        let _ = fs::remove_dir_all(&self.project);
    }
}

fn prompt_texts(core: &Core) -> Vec<String> {
    core.logged("session/prompt")
        .iter()
        .map(|m| {
            m["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

fn wait_working(core: &Core, id: &str) {
    home::wait_until("acp session working", TIMEOUT, || {
        let s = core.session(id);
        if s["attention"]["working"] == true {
            Ok(())
        } else {
            Err(s["attention"].clone())
        }
    });
}

/// "working" is the core's state: the agent reads and logs the prompt a moment later. A test that stops the agent, or
/// counts its prompts before the turn ends, waits for the log first.
fn wait_first_prompt(core: &Core) {
    home::wait_until("the agent logged the first prompt", TIMEOUT, || {
        let prompts = prompt_texts(core);
        if prompts.is_empty() {
            Err(prompts)
        } else {
            Ok(())
        }
    });
}

fn wait_idle(core: &Core, id: &str, min_seq: u64) {
    home::wait_until("acp session idle", TIMEOUT, || {
        let s = core.session(id);
        let seq = s["completion_seq"].as_u64().unwrap_or(0);
        if s["attention"]["working"] == false && seq >= min_seq {
            Ok(())
        } else {
            Err(json!({"working": s["attention"]["working"], "seq": seq}))
        }
    });
}

#[test]
fn acp_steer_delivers_queued_text_once_after_cancel() {
    let core = Core::new("acpsteer30", &[]);
    let id = core.start_acp();
    for i in 0..30 {
        let seq_before = core.session(&id)["completion_seq"].as_u64().unwrap_or(0);
        let p = core.raw(json!({"op":"agent_prompt","id":id,"text":"hold"}));
        assert!(p["Ok"].is_object(), "run {i} hold prompt: {p}");
        wait_working(&core, &id);

        let text = format!("say:steer-{i}");
        let steer = core.raw(json!({"op":"steer_now","id":id,"text":text,"seen":[]}));
        assert_eq!(
            steer["Ok"]["type"], "delivery",
            "run {i} expected Delivery reply: {steer}"
        );
        assert_eq!(
            steer["Ok"]["send"]["status"], "queued",
            "run {i} expected queued row: {steer}"
        );

        wait_idle(&core, &id, seq_before + 2);
        let all = core.logged_all();
        let cancels = all
            .iter()
            .filter(|m| m["method"] == "session/cancel")
            .count();
        assert_eq!(cancels, i + 1, "run {i}: exactly one cancel per steer");
        let prompts = prompt_texts(&core);
        assert_eq!(
            prompts.iter().filter(|t| **t == text).count(),
            1,
            "run {i}: steered text must arrive exactly once: {prompts:?}"
        );
        // Verify ordering: the cancel for this run came before the steered prompt.
        let last_cancel = all
            .iter()
            .rposition(|m| m["method"] == "session/cancel")
            .unwrap();
        let steered_pos = all
            .iter()
            .position(|m| {
                m["method"] == "session/prompt"
                    && m["params"]["prompt"][0]["text"].as_str() == Some(text.as_str())
            })
            .unwrap();
        assert!(
            last_cancel < steered_pos,
            "run {i}: cancel ({last_cancel}) must precede steered prompt ({steered_pos})"
        );
    }
}

#[test]
fn acp_steer_timeout_keeps_text_visible() {
    use std::os::unix::fs::MetadataExt;

    // The core counts STEER_SLOW from the steer on. On a busy Mac the reading below can come after that time, and then
    // it says nothing about the time before. So the reading is timed: one that came too late is not judged, and a new
    // core with a longer limit is asked. One reading must be in time, or the test fails.
    let mut limits = [300, 3_000, 30_000].map(Duration::from_millis).into_iter();
    let (core, id, gate, send_id, stamp_before, slow) = loop {
        let slow = limits.next().expect("no reading came before STEER_SLOW");
        let ms = slow.as_millis().to_string();
        let core = Core::new("acpslow", &[("NUNCHIRO_STEER_SLOW_MS", &ms)]);
        let id = core.start_acp();
        let gate = core.home.join("release-deaf");
        let p = core.raw(
            json!({"op":"agent_prompt","id":id,"text":format!("hold-deaf:{}", gate.display())}),
        );
        assert!(p["Ok"].is_object(), "hold-deaf prompt: {p}");
        wait_working(&core, &id);
        wait_first_prompt(&core);

        let asked = Instant::now();
        let steer = core.raw(json!({"op":"steer_now","id":id,"text":"say:after-slow","seen":[]}));
        assert_eq!(steer["Ok"]["send"]["status"], "queued", "{steer}");
        let send_id = steer["Ok"]["send"]["id"].as_str().unwrap().to_string();

        // Initially waits as "stopping" before STEER_SLOW elapses.
        let s0 = core.session(&id);
        let meta_before = fs::metadata(core.home.join("sessions.json")).unwrap();
        if asked.elapsed() >= slow {
            continue;
        }
        assert_eq!(
            s0["send_waits"][&send_id].as_str(),
            Some("stopping"),
            "expected stopping before STEER_SLOW: {s0}"
        );
        let stamp_before = (
            meta_before.ino(),
            meta_before.mtime(),
            meta_before.mtime_nsec(),
        );
        break (core, id, gate, send_id, stamp_before, slow);
    };

    // Wait for STEER_SLOW -> send_waits transitions from stopping to stop_slow AND core persists the revision bump.
    home::wait_until(
        "send_waits becomes stop_slow with revision bump",
        slow + TIMEOUT,
        || {
            let s = core.session(&id);
            let why = s["send_waits"][&send_id].as_str().unwrap_or("");
            let meta_now = fs::metadata(core.home.join("sessions.json")).unwrap();
            let stamp_now = (meta_now.ino(), meta_now.mtime(), meta_now.mtime_nsec());
            if why == "stop_slow" && stamp_now != stamp_before {
                Ok(())
            } else {
                Err(json!({"why": why, "saved": stamp_now != stamp_before}))
            }
        },
    );

    // Row stays queued and no second prompt was written yet.
    let s = core.session(&id);
    assert!(
        s["send_queue"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == send_id && r["status"] == "queued"),
        "row must remain queued while slow: {s}"
    );
    assert_eq!(
        prompt_texts(&core).len(),
        1,
        "no prompt written before release"
    );

    // Release the deaf turn -> steered text goes in exactly once.
    fs::write(&gate, "go").unwrap();
    wait_idle(&core, &id, 2);
    assert_eq!(
        prompt_texts(&core)
            .iter()
            .filter(|t| t.as_str() == "say:after-slow")
            .count(),
        1
    );
}

#[test]
fn acp_steer_natural_finish_first_sends_once() {
    let core = Core::new("acpnat", &[]);
    let id = core.start_acp();
    let p = core.raw(json!({"op":"agent_prompt","id":id,"text":"hold-finish"}));
    assert!(p["Ok"].is_object(), "{p}");
    wait_working(&core, &id);

    let steer = core.raw(json!({"op":"steer_now","id":id,"text":"say:after-natural","seen":[]}));
    assert_eq!(steer["Ok"]["send"]["status"], "queued", "{steer}");
    wait_idle(&core, &id, 2);
    assert_eq!(
        prompt_texts(&core)
            .iter()
            .filter(|t| t.as_str() == "say:after-natural")
            .count(),
        1
    );
}

#[test]
fn acp_second_steer_waits_behind_the_first() {
    let core = Core::new("acpsec", &[]);
    let id = core.start_acp();
    let gate = core.home.join("gate-two");
    let p = core
        .raw(json!({"op":"agent_prompt","id":id,"text":format!("hold-deaf:{}", gate.display())}));
    assert!(p["Ok"].is_object(), "{p}");
    wait_working(&core, &id);

    let s1 = core.raw(json!({"op":"steer_now","id":id,"text":"say:first","seen":[]}));
    assert_eq!(s1["Ok"]["send"]["status"], "queued", "{s1}");
    let s2 = core.raw(json!({"op":"steer_now","id":id,"text":"say:second","seen":[]}));
    assert_eq!(s2["Ok"]["send"]["status"], "queued", "{s2}");

    // Only one session/cancel was written for A.
    home::wait_until("one cancel logged", TIMEOUT, || {
        let n = core.logged("session/cancel").len();
        if n == 1 { Ok(()) } else { Err(n) }
    });
    thread::sleep(Duration::from_millis(120));
    assert_eq!(core.logged("session/cancel").len(), 1, "no second cancel");

    fs::write(&gate, "go").unwrap();
    wait_idle(&core, &id, 3);
    assert_eq!(
        core.logged("session/cancel").len(),
        1,
        "B is never cancelled"
    );
    let prompts = prompt_texts(&core);
    assert_eq!(prompts[1], "say:first");
    assert_eq!(prompts[2], "say:second");
}

#[test]
fn acp_steer_refused_while_a_card_waits() {
    let core = Core::new("acpcard", &[]);
    let id = core.start_acp();
    let p = core.raw(json!({"op":"agent_prompt","id":id,"text":"cancel-me"}));
    assert!(p["Ok"].is_object(), "{p}");
    home::wait_until("permission card pending", TIMEOUT, || {
        let s = core.session(&id);
        if !s["pending"].as_array().unwrap_or(&vec![]).is_empty() {
            Ok(())
        } else {
            Err(s["pending"].clone())
        }
    });

    let err = core.raw(json!({"op":"steer_now","id":id,"text":"say:blocked","seen":[]}));
    assert_eq!(err["Err"], "agent_blocked", "{err}");
    assert!(
        core.session(&id)["send_queue"]
            .as_array()
            .unwrap()
            .is_empty(),
        "no row saved on agent_blocked"
    );
    assert!(
        core.logged("session/cancel").is_empty(),
        "no cancel sent on agent_blocked"
    );
}

#[test]
fn acp_ask_during_steer_is_refused_never_allowed() {
    let core = Core::new("acpaskrefuse", &[]);
    let id = core.start_acp();
    // Enable auto-allow on this project!
    let on = core.raw(json!({"op":"permission_answers","project":core.project,"on":true}));
    assert!(on["Ok"].is_object(), "enable auto-allow: {on}");

    let p = core.raw(json!({"op":"agent_prompt","id":id,"text":"hold-ask"}));
    assert!(p["Ok"].is_object(), "{p}");
    wait_working(&core, &id);

    let steer =
        core.raw(json!({"op":"steer_now","id":id,"text":"say:after-refused-ask","seen":[]}));
    assert_eq!(steer["Ok"]["send"]["status"], "queued", "{steer}");

    wait_idle(&core, &id, 2);
    // The ask that arrived during steer MUST have been answered with cancelled (refusal), NEVER allow_once!
    let replies: Vec<Value> = core
        .logged_all()
        .into_iter()
        .filter(|m| m["id"].as_str().is_some_and(|s| s.starts_with("agent-")))
        .collect();
    assert_eq!(
        replies.len(),
        1,
        "expected exactly one reply to the ask: {replies:?}"
    );
    assert_eq!(
        replies[0]["result"]["outcome"]["outcome"], "cancelled",
        "ask during steer must be refused, never auto-allowed: {:?}",
        replies[0]
    );
    assert!(
        core.session(&id)["pending"].as_array().unwrap().is_empty(),
        "no card created for ask during steer"
    );
    assert_eq!(
        prompt_texts(&core)
            .iter()
            .filter(|t| t.as_str() == "say:after-refused-ask")
            .count(),
        1
    );
}

#[test]
fn acp_cancel_send_during_steer_sends_nothing() {
    let core = Core::new("acpcancelsend", &[]);
    let id = core.start_acp();
    let gate = core.home.join("gate-cancel");
    let p = core
        .raw(json!({"op":"agent_prompt","id":id,"text":format!("hold-deaf:{}", gate.display())}));
    assert!(p["Ok"].is_object(), "{p}");
    wait_working(&core, &id);

    let steer = core.raw(json!({"op":"steer_now","id":id,"text":"say:never-send","seen":[]}));
    let send_id = steer["Ok"]["send"]["id"].as_str().unwrap().to_string();
    let cancel = core.raw(json!({"op":"cancel_send","id":id,"send":send_id}));
    assert!(cancel["Ok"].is_object(), "cancel_send: {cancel}");

    // Release the turn: it finishes, and zero further prompts are sent.
    fs::write(&gate, "go").unwrap();
    wait_idle(&core, &id, 1);
    thread::sleep(Duration::from_millis(150));
    assert_eq!(prompt_texts(&core).len(), 1, "zero steered prompts sent");
}

#[test]
fn acp_steer_close_cancels_the_row() {
    let core = Core::new("acpclose", &[]);
    let id = core.start_acp();
    let gate = core.home.join("gate-close");
    let p = core
        .raw(json!({"op":"agent_prompt","id":id,"text":format!("hold-deaf:{}", gate.display())}));
    assert!(p["Ok"].is_object(), "{p}");
    wait_working(&core, &id);
    wait_first_prompt(&core);

    let steer = core.raw(json!({"op":"steer_now","id":id,"text":"say:closed-away","seen":[]}));
    let send_id = steer["Ok"]["send"]["id"].as_str().unwrap().to_string();
    let closed = core.raw(json!({"op":"close","id":id}));
    assert!(closed["Ok"].is_object(), "close: {closed}");

    let s = core.session(&id);
    assert!(
        s["send_log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == send_id && r["status"] == "canceled"),
        "steered row must be canceled on close: {s}"
    );
    thread::sleep(Duration::from_millis(120));
    assert_eq!(prompt_texts(&core).len(), 1, "no write after close");
}

#[test]
fn send_text_reaches_an_acp_agent_as_one_prompt() {
    let core = Core::new("acpsendtxt", &[]);
    let id = core.start_acp();

    // Without trailing \r, followed by `send_keys enter` (the "text, then enter" idiom) -> one prompt.
    let r1 = core.raw(json!({"op":"send_text","id":id,"text":"say:no-cr"}));
    assert_eq!(r1["Ok"]["type"], "delivery", "{r1}");
    assert_eq!(r1["Ok"]["send"]["status"], "delivered", "{r1}");
    let ent = core.raw(json!({"op":"send_keys","id":id,"keys":["enter"]}));
    assert!(ent["Ok"].is_object(), "follow-up enter must Ack: {ent}");
    // A second lone enter is refused with the clear ACP error.
    let ent2 = core.raw(json!({"op":"send_keys","id":id,"keys":["enter"]}));
    assert!(
        ent2["Err"]
            .as_str()
            .unwrap_or("")
            .contains("an ACP agent has no terminal"),
        "{ent2}"
    );
    wait_idle(&core, &id, 1);

    // With trailing \r and paste wrappers -> stripped, one prompt, no held_enter.
    let r2 = core.raw(json!({"op":"send_text","id":id,"text":"\x1b[200~say:with-cr\r\x1b[201~"}));
    assert_eq!(r2["Ok"]["type"], "delivery", "{r2}");
    wait_idle(&core, &id, 2);

    // While busy -> queued Delivery reply!
    let hold = core.raw(json!({"op":"send_text","id":id,"text":"hold"}));
    assert_eq!(hold["Ok"]["type"], "delivery", "{hold}");
    wait_working(&core, &id);
    let busy = core.raw(json!({"op":"send_text","id":id,"text":"say:queued-by-send-text"}));
    assert_eq!(busy["Ok"]["type"], "delivery", "{busy}");
    assert_eq!(busy["Ok"]["send"]["status"], "queued", "{busy}");

    // Blank / control text -> clear ACP error.
    let blank = core.raw(json!({"op":"send_text","id":id,"text":"   "}));
    assert!(
        blank["Err"]
            .as_str()
            .unwrap_or("")
            .contains("an ACP agent has no terminal"),
        "{blank}"
    );
    let ctrl = core.raw(json!({"op":"send_text","id":id,"text":"\x07"}));
    assert!(
        ctrl["Err"]
            .as_str()
            .unwrap_or("")
            .contains("an ACP agent has no terminal"),
        "{ctrl}"
    );

    // Release held turn via send_keys esc -> queued prompt runs once.
    let esc = core.raw(json!({"op":"send_keys","id":id,"keys":["esc"]}));
    assert!(esc["Ok"].is_object(), "{esc}");
    wait_idle(&core, &id, 4);
    assert_eq!(
        prompt_texts(&core),
        vec![
            "say:no-cr",
            "say:with-cr",
            "hold",
            "say:queued-by-send-text"
        ]
    );
}

#[test]
fn send_text_esc_stops_an_acp_turn() {
    let core = Core::new("acpesc", &[]);
    let id = core.start_acp();

    // At rest: `\x1b` alone returns Ack without sending session/cancel.
    let idle_esc = core.raw(json!({"op":"send_text","id":id,"text":"\x1b"}));
    assert!(idle_esc["Ok"].is_object(), "idle esc: {idle_esc}");
    assert!(core.logged("session/cancel").is_empty());

    // While running: `\x1b` alone stops the turn via session/cancel.
    let p = core.raw(json!({"op":"agent_prompt","id":id,"text":"hold"}));
    assert!(p["Ok"].is_object(), "{p}");
    wait_working(&core, &id);
    let stop = core.raw(json!({"op":"send_text","id":id,"text":"\x1b"}));
    assert!(stop["Ok"].is_object(), "busy esc: {stop}");
    wait_idle(&core, &id, 1);
    assert_eq!(core.logged("session/cancel").len(), 1);
}

#[test]
fn focus_report_is_no_acp_prompt() {
    let core = Core::new("acpfocus", &[]);
    let id = core.start_acp();
    for report in ["\x1b[I", "\x1b[O", "\x1b[1;1R"] {
        let r = core.raw(json!({"op":"send_text","id":id,"text":report}));
        assert!(r["Ok"].is_object(), "report {report:?}: {r}");
    }
    thread::sleep(Duration::from_millis(120));
    assert!(
        prompt_texts(&core).is_empty(),
        "terminal reports must send no prompt"
    );
}

#[test]
fn send_text_to_an_ended_acp_agent_says_so() {
    let core = Core::new("acpended", &[]);
    let id = core.start_acp();
    let closed = core.raw(json!({"op":"close","id":id}));
    assert!(closed["Ok"].is_object(), "{closed}");
    let r = core.raw(json!({"op":"send_text","id":id,"text":"hello"}));
    assert_eq!(r["Err"], "agent is not running", "{r}");
    let k = core.raw(json!({"op":"send_keys","id":id,"keys":["esc"]}));
    assert_eq!(k["Err"], "agent is not running", "{k}");
}
