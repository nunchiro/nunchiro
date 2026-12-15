//! Forward-compatibility tests for read-only CLI snapshot commands (`agent list`, `agent list --json`,
//! `session list`, `snapshot --json`, `serve status --json`) talking to a newer core that emits
//! unrecognized future `OwnerAsk` variants, `AskView` variants, taint sources, or snapshot fields.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

struct FakeCore {
    home: PathBuf,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FakeCore {
    fn start(tag: &str, response_line: String) -> Self {
        let home = home::short(tag);
        fs::write(home.join("core.token"), "tok-compat").unwrap();
        let listener = UnixListener::bind(home.join("core.sock")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut req = String::new();
                        let _ = BufReader::new(&stream).read_line(&mut req);
                        let _ = stream.write_all(response_line.as_bytes());
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            home,
            stop,
            handle: Some(handle),
        }
    }

    fn cli(&self, args: &[&str]) -> Output {
        let mut cmd: Command = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
        cmd.args(args)
            .env("NUNCHIRO_HOME", &self.home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE");
        cmd.output().unwrap()
    }
}

impl Drop for FakeCore {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn future_snapshot_line() -> String {
    let payload = json!({
        "Ok": {
            "type": "snapshot",
            "future_snapshot_field": {"version": 99},
            "sessions": [{
                "id": "s-live-1",
                "kind": "claude",
                "project": "/tmp/demo",
                "cwd": "/tmp/demo",
                "label": "Lead",
                "state": "running",
                "agent_session_id": null,
                "agent_version": null,
                "untested": false,
                "pid": 12345,
                "future_session_field": "ignored"
            }],
            "owner_decisions": [
                {
                    "id": "card-future-type",
                    "session_id": "s-live-1",
                    "scope": "owner",
                    "kind": "owner",
                    "text": "Future owner ask by type tag",
                    "choices": [],
                    "sources": ["owner"],
                    "observed_at": 100,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null,
                    "owner": {
                        "type": "future_unknown_ask_v99",
                        "nested": {"flag": true, "items": [1, 2, 3]}
                    }
                },
                {
                    "id": "card-future-kind",
                    "session_id": "s-live-1",
                    "scope": "owner",
                    "kind": "owner",
                    "text": "Future owner ask with kind tag and future taint",
                    "choices": [],
                    "sources": ["owner"],
                    "observed_at": 101,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null,
                    "after_reading": "future_taint_source_v99",
                    "owner": {
                        "kind": "future_unknown_ask_v99",
                        "extra": 42
                    },
                    "future_decision_field": "kept-out"
                },
                {
                    "id": "card-evolved-known",
                    "session_id": "s-live-1",
                    "scope": "owner",
                    "kind": "owner",
                    "text": "Known owner ask whose nested struct gained a future field",
                    "choices": [],
                    "sources": ["owner"],
                    "observed_at": 102,
                    "actionable": true,
                    "reconciled": false,
                    "hook_event_id": null,
                    "owner": {
                        "type": "schedule",
                        "change": "add",
                        "run": {"kind": "future_run_v99", "future_field": true},
                        "when": {"kind": "daily", "hour": 9, "minute": 0, "future_when_field": 1},
                        "place": "/tmp/demo",
                        "line": "evolved schedule"
                    }
                }
            ],
            "asks": [
                {
                    "v": 1,
                    "id": "card-future-type",
                    "shape": "future_shape_v99",
                    "tier": "future_tier_v99",
                    "title": "Future ask title",
                    "body": [{"type": "future_block_v99", "data": 1}],
                    "taint": "future_taint_source_v99",
                    "bound": "h1",
                    "actions": [{"type": "future_action_v99"}],
                    "who": {"session": "s-live-1"},
                    "kind": "future_unknown_ask_v99",
                    "future_ask_field": true
                },
                {
                    "v": 2,
                    "id": "card-future-v2",
                    "kind": "future_v2_ask",
                    "future_only_schema": {"opaque": true}
                }
            ],
            "problem": {
                "case": "future_problem_case_v99",
                "cause": "Newer core reported a future problem case"
            }
        }
    });
    format!("{payload}\n")
}

#[test]
fn read_only_cli_commands_tolerate_future_owner_ask_and_snapshot_fields() {
    let core = FakeCore::start("fcompat", future_snapshot_line());

    let list_json = core.cli(&["agent", "list", "--json"]);
    assert!(
        list_json.status.success(),
        "agent list --json failed: {}",
        String::from_utf8_lossy(&list_json.stderr)
    );
    let rows: Value = serde_json::from_slice(&list_json.stdout).unwrap();
    let arr = rows.as_array().expect("agent list --json returns array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], "s-live-1");
    assert_eq!(arr[0]["label"], "Lead");

    let list_text = core.cli(&["agent", "list"]);
    assert!(
        list_text.status.success(),
        "agent list failed: {}",
        String::from_utf8_lossy(&list_text.stderr)
    );
    let stdout = String::from_utf8_lossy(&list_text.stdout);
    assert!(stdout.contains("s-live-1\tLead\t"), "got: {stdout}");

    let session_list = core.cli(&["session", "list"]);
    assert!(
        session_list.status.success(),
        "session list failed: {}",
        String::from_utf8_lossy(&session_list.stderr)
    );
    let sl: Value = serde_json::from_slice(&session_list.stdout).unwrap();
    assert_eq!(sl["sessions"][0]["id"], "s-live-1");

    let snap = core.cli(&["snapshot", "--json"]);
    assert!(
        snap.status.success(),
        "snapshot --json failed: {}",
        String::from_utf8_lossy(&snap.stderr)
    );
    let sv: Value = serde_json::from_slice(&snap.stdout).unwrap();
    assert_eq!(sv["sessions"][0]["id"], "s-live-1");
    let owner_decisions = sv["owner_decisions"]
        .as_array()
        .expect("owner_decisions array");
    assert_eq!(owner_decisions.len(), 3);
    for d in owner_decisions {
        assert_eq!(d["owner"]["type"], "unknown", "unexpected owner: {d}");
    }
    // Unrecognized taint source fails closed as "unknown", never cleared to null.
    assert_eq!(owner_decisions[1]["after_reading"], "unknown");
    let asks = sv["asks"].as_array().expect("asks array");
    assert_eq!(asks.len(), 2);
    for ask in asks {
        assert_eq!(ask["shape"], "unknown");
        assert_eq!(ask["tier"], "mac_only");
        let actions = ask["actions"].as_array().unwrap();
        assert!(
            !actions.iter().any(|a| a["type"] == "yes"),
            "unknown ask must never carry a yes action: {ask}"
        );
    }

    let status = core.cli(&["serve", "status", "--json"]);
    assert!(
        status.status.success(),
        "serve status --json failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let st: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(st["core"], true);
}

#[test]
fn read_only_cli_commands_fail_closed_on_malformed_snapshot() {
    let core = FakeCore::start(
        "fbad",
        "{\"Ok\":{\"type\":\"snapshot\",\"sessions\":\"not-an-array\"}}\n".into(),
    );
    let list_json = core.cli(&["agent", "list", "--json"]);
    assert!(
        !list_json.status.success(),
        "malformed snapshot must fail closed"
    );
}
