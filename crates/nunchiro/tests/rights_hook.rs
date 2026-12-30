//! `nunchiro hook rights`, as Claude runs it before each of its edit tools: an edit of a file that holds rights asks the
//! core first, and runs only after the user's yes on a card, or in Full access. Every other edit is none of its business.
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::symlink,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread::JoinHandle,
};

/// Every file that holds rights and can be shown on a card.
const FILES: [&str; 11] = [
    "settings.json",
    "approvals.json",
    "team/bots.json",
    "team/team.json",
    "ledger.json",
    "machine-meta.v1.json",
    "machine-meta.v2.json",
    "folders/s9.json",
    "hands-apps.json",
    "sessions.json",
    "browser-devices.json",
];
/// The way that each refusal names.
const WAY: &str =
    "Change it in Settings in the window, in a terminal, or in a session in Full access.";
const PLAIN: &str = r#"{"on": false, "count": 1}"#;

/// A home with a core that answers each request by its event, and does `during` before it answers the card.
struct Core {
    home: PathBuf,
    asked: Arc<Mutex<Vec<Value>>>,
    thread: Option<JoinHandle<()>>,
}
impl Core {
    fn new(first: Value, card: Value) -> Self {
        Self::with(first, card, |_| {})
    }
    fn with(first: Value, card: Value, during: impl Fn(&Path) + Send + 'static) -> Self {
        let home = empty_home();
        let listener = UnixListener::bind(home.join("core.sock")).unwrap();
        let asked = Arc::new(Mutex::new(vec![]));
        let (seen, at) = (asked.clone(), home.clone());
        let thread = std::thread::spawn(move || {
            loop {
                let (stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let Ok(ask) = serde_json::from_str::<Value>(&line) else {
                    return; // the end of the test
                };
                let request = ask["request"].clone();
                let answer = match request["event"].as_str() {
                    Some("RightsEdit") => json!({"type": "hook_decision", "decision": first}),
                    Some("PermissionRequest") => {
                        during(&at);
                        if card == "error" {
                            seen.lock().unwrap().push(request);
                            let _ = writeln!(&stream, "{}", json!({"Err": "too many cards"}));
                            continue;
                        }
                        json!({"type": "hook_decision", "decision": card})
                    }
                    _ => json!({"type": "ack"}),
                };
                seen.lock().unwrap().push(request);
                let _ = writeln!(&stream, "{}", json!({"Ok": answer}));
            }
        });
        Self {
            home,
            asked,
            thread: Some(thread),
        }
    }
    fn put(&self, name: &str, text: &str) -> PathBuf {
        put(&self.home, name, text)
    }
    fn events(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        let name = |r: &Value| r["event"].as_str().unwrap().to_string();
        asked.iter().map(name).collect()
    }
    fn sent(&self, event: &str) -> Value {
        let asked = self.asked.lock().unwrap();
        let sent = asked.iter().find(|r| r["event"] == event);
        sent.unwrap_or_else(|| panic!("no {event}: {asked:?}"))["payload"].clone()
    }
    fn hook(&self, tool: &str, input: Value) -> Option<(String, String)> {
        run(&self.home, call(tool, input).as_bytes(), SESSION)
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        drop(UnixStream::connect(self.home.join("core.sock")));
        let ended = self.thread.take().unwrap().join();
        let _ = fs::remove_dir_all(&self.home);
        assert!(ended.is_ok() || std::thread::panicking());
    }
}

fn empty_home() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("nrh-{}-{n}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    home.canonicalize().unwrap()
}
fn put(home: &Path, name: &str, text: &str) -> PathBuf {
    let path = home.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

const SESSION: &[(&str, &str)] = &[("NUNCHIRO_TOKEN", "t"), ("NUNCHIRO_SESSION", "s1")];

fn call(tool: &str, input: Value) -> String {
    json!({"tool_name": tool, "tool_input": input, "permission_mode": "auto", "tool_use_id": "u1"})
        .to_string()
}
/// The decision and its reason, or `None` for no answer.
fn run(home: &Path, payload: &[u8], env: &[(&str, &str)]) -> Option<(String, String)> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["hook", "rights"])
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_VAULTED")
        .env_remove("NUNCHIRO_SESSION")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(payload);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    if out.stdout.is_empty() {
        return None;
    }
    let said: Value = serde_json::from_slice(&out.stdout).unwrap();
    let inner = &said["hookSpecificOutput"];
    assert_eq!(inner["hookEventName"], "PreToolUse");
    let word = |key: &str| inner[key].as_str().unwrap_or_default().to_string();
    Some((word("permissionDecision"), word("permissionDecisionReason")))
}

fn card() -> Value {
    json!({"rights": "card"})
}
fn says(behavior: &str) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": {"behavior": behavior}}})
}
fn edit(path: &Path, old: &str, new: &str) -> Value {
    json!({"file_path": path, "old_string": old, "new_string": new})
}
fn turn_on(path: &Path) -> Value {
    edit(path, "false", "true")
}
#[track_caller]
fn refused(said: Option<(String, String)>, what: &str) -> String {
    let (decision, why) = said.unwrap_or_else(|| panic!("{what}: the edit runs"));
    assert_eq!(decision, "deny", "{what}: {why}");
    why
}

#[test]
fn an_edit_of_another_file_asks_nobody() {
    let core = Core::new(card(), says("deny"));
    for name in ["project/settings.json", "settings.json.bak", "logs/a.json"] {
        let path = core.put(name, PLAIN);
        assert_eq!(core.hook("Edit", turn_on(&path)), None, "{name}");
        let whole = json!({"file_path": path, "content": "x"});
        assert_eq!(core.hook("Write", whole), None, "{name}");
    }
    let new = json!({"file_path": core.home.join("project/new.json"), "content": "x"});
    assert_eq!(core.hook("Write", new), None);
    let note = json!({"notebook_path": core.home.join("project/a.ipynb"), "new_source": "x"});
    assert_eq!(core.hook("NotebookEdit", note), None);
    assert!(core.events().is_empty(), "{:?}", core.events());
}

/// Each tool has one key for its file. A call with both could show one file and write the other.
#[test]
fn a_call_that_names_two_files_is_refused() {
    let core = Core::new(card(), says("allow"));
    let rights = core.put("settings.json", PLAIN);
    let other = core.put("project/a.json", PLAIN);
    for tool in ["Edit", "MultiEdit", "Write", "NotebookEdit"] {
        for (file, notebook) in [(&rights, &other), (&other, &rights)] {
            let input = json!({"file_path": file, "notebook_path": notebook, "old_string": "false", "new_string": "true"});
            let why = refused(core.hook(tool, input), tool);
            assert!(why.contains("names two files"), "{tool}: {why}");
        }
    }
    // The key of another tool is no file of this one.
    let input = json!({"notebook_path": rights, "old_string": "false", "new_string": "true"});
    refused(core.hook("Edit", input), "no file_path");
    let input = json!({"file_path": rights, "new_source": "x"});
    refused(core.hook("NotebookEdit", input), "no notebook_path");
    assert!(core.events().is_empty(), "{:?}", core.events());
}

#[test]
fn an_edit_of_each_file_that_holds_rights_waits_for_the_user() {
    for name in FILES {
        let core = Core::new(card(), says("allow"));
        let path = core.put(name, PLAIN);
        let (decision, _) = core.hook("Edit", turn_on(&path)).expect(name);
        assert_eq!(decision, "allow", "{name}");
        assert_eq!(core.events(), ["RightsEdit", "PermissionRequest"], "{name}");
        let first = core.sent("RightsEdit");
        assert_eq!(first["path"], json!(path), "{name}");
        assert_eq!(first["permission_mode"], "auto", "{name}");
        assert_eq!(first["tool_use_id"], "u1", "{name}");
        assert!(first["refused"].is_null(), "{name}: {first}");
        let shown = core.sent("PermissionRequest");
        assert_eq!(shown["nunchiro_hold"], true, "{name}");
        assert_eq!(
            shown["tool_input"],
            json!({"file_path": path, "old_string": "/on: false", "new_string": "/on: true"}),
            "{name}"
        );
    }
}

/// Also what no card can show: in Full access Claude decides as before.
#[test]
fn in_full_access_the_edit_is_left_to_claude() {
    let core = Core::new(json!({"rights": "free"}), says("deny"));
    let path = core.put("settings.json", PLAIN);
    let tokens = core.put("tokens.json", PLAIN);
    let new = core.home.join("approvals.json");
    for (tool, input) in [
        ("Edit", turn_on(&path)),
        ("Edit", turn_on(&tokens)),
        ("Write", json!({"file_path": path, "content": "x"})),
        ("Write", json!({"file_path": new, "content": "{}"})),
        ("MultiEdit", json!({"file_path": path, "edits": []})),
    ] {
        assert_eq!(core.hook(tool, input.clone()), None, "{tool} {input}");
    }
    assert_eq!(core.events(), ["RightsEdit"; 5]);
}

#[test]
fn the_agent_reads_why_it_was_refused() {
    let why = "another change of this file waits";
    let core = Core::new(json!({"rights": "refused", "why": why}), says("allow"));
    let path = core.put("settings.json", PLAIN);
    let said = refused(core.hook("Edit", turn_on(&path)), "the core");
    assert!(said.contains(why) && said.contains(WAY), "{said}");
    assert_eq!(core.events(), ["RightsEdit"]);
    // The user's own words on the card.
    let no =
        json!({"hookSpecificOutput": {"decision": {"behavior": "deny", "message": "not today"}}});
    let core = Core::new(card(), no);
    let path = core.put("settings.json", PLAIN);
    let said = refused(core.hook("Edit", turn_on(&path)), "the user");
    assert!(said.contains("not today"), "{said}");
}

#[test]
fn what_a_card_cannot_show_is_refused() {
    let many: Vec<String> = (0..41).map(|n| format!("\"k{n}\": false")).collect();
    let many = format!("{{{}}}", many.join(", "));
    let long = "a".repeat(301);
    let secret = r#"{"on": false, "password": "s3cr3t-value"}"#;
    let one = |old: &str, new: &str| json!({"old_string": old, "new_string": new});
    let cases = [
        (
            "whole file",
            "Write",
            PLAIN,
            json!({"content": r#"{"on": true}"#}),
        ),
        (
            "notebook",
            "NotebookEdit",
            PLAIN,
            json!({"new_source": "x"}),
        ),
        (
            "text twice",
            "Edit",
            r#"{"a": false, "b": false}"#,
            one("false", "true"),
        ),
        ("text not there", "Edit", PLAIN, one("off", "true")),
        ("empty text", "Edit", PLAIN, one("", "x")),
        ("no JSON after", "Edit", PLAIN, one("false", "true,,")),
        ("no JSON before", "Edit", r#"{"on": false,"#, one(",", "}")),
        (
            "a key twice",
            "Edit",
            PLAIN,
            one("false", r#"false, "on": false"#),
        ),
        (
            "a key twice below",
            "Edit",
            r#"{"a": {"b": 1}}"#,
            one("1", r#"1, "b": 2"#),
        ),
        ("layout only", "Edit", PLAIN, one(": false", ":   false")),
        (
            "too many changes",
            "Edit",
            &many,
            json!({"old_string": "false", "new_string": "true", "replace_all": true}),
        ),
        (
            "a long value",
            "Edit",
            PLAIN,
            one("false", &format!("{long:?}")),
        ),
        (
            "a new secret",
            "Edit",
            PLAIN,
            one("1", r#"1, "token": "s3cr3t-value""#),
        ),
        (
            "a changed secret",
            "Edit",
            secret,
            one("s3cr3t-value", "s3cr3t-other"),
        ),
        (
            "a secret beside the change",
            "Edit",
            secret,
            one(
                r#"false, "password": "s3cr3t-value""#,
                r#"true, "password": "s3cr3t-value""#,
            ),
        ),
    ];
    for (what, tool, text, mut input) in cases {
        let core = Core::new(card(), says("allow"));
        let path = core.put("settings.json", text);
        let key = match tool {
            "NotebookEdit" => "notebook_path",
            _ => "file_path",
        };
        input[key] = json!(path);
        let why = refused(core.hook(tool, input), what);
        assert!(why.contains(WAY), "{what}: {why}");
        assert_eq!(core.events(), ["RightsEdit"], "{what}: no card");
        let first = core.sent("RightsEdit").to_string();
        assert!(!core.sent("RightsEdit")["refused"].is_null(), "{what}");
        assert!(!(first + &why).contains("s3cr3t"), "{what}: {why}");
    }
    // Forty short values that are too much together: the queue takes no card of that size.
    let signs = "\\\"".repeat(135);
    let place = |n: usize| format!("k{n:02}-{}", "long-name-".repeat(28));
    let much: Vec<String> = (0..40)
        .map(|n| format!(r#""{}": "{signs}off""#, place(n)))
        .collect();
    let much = format!("{{{}}}", much.join(", "));
    let core = Core::new(card(), says("allow"));
    let path = core.put("settings.json", &much);
    let input = json!({"file_path": path, "old_string": "off\"", "new_string": "on\"", "replace_all": true});
    let why = refused(core.hook("Edit", input), "too much together");
    assert!(why.contains("too much for a card"), "{why}");
    assert_eq!(core.events(), ["RightsEdit"], "too much together");
    assert!(!core.sent("RightsEdit")["refused"].is_null());
    // A file that is not there yet, and the file of the tokens.
    let core = Core::new(card(), says("allow"));
    let new = json!({"file_path": core.home.join("approvals.json"), "content": "{}"});
    refused(core.hook("Write", new), "a new file");
    let tokens = core.put("tokens.json", PLAIN);
    refused(core.hook("Edit", turn_on(&tokens)), "tokens");
    assert_eq!(core.events(), ["RightsEdit"; 2]);
}

/// The same file by another road is found, and only its own full path gets a card: the card names what is written.
#[test]
fn another_road_to_the_file_is_refused_with_its_real_path() {
    let core = Core::new(card(), says("allow"));
    let real = core.put("settings.json", PLAIN);
    let away = core.home.join("project");
    fs::create_dir_all(&away).unwrap();
    symlink(&real, away.join("s.json")).unwrap();
    symlink("s.json", away.join("second.json")).unwrap();
    symlink(&core.home, away.join("h")).unwrap();
    fs::hard_link(&real, away.join("hard.json")).unwrap();
    let mut roads = vec![
        away.join("s.json"),
        away.join("s.json/"),
        away.join("s.json/."),
        away.join("./s.json"),
        away.join("second.json"),
        away.join("h//settings.json"),
        away.join("h/settings.json"),
        away.join("../settings.json"),
        away.join("hard.json"),
    ];
    let capitals = core.home.join("SETTINGS.JSON");
    let same_letters = capitals.exists();
    roads.extend(same_letters.then_some(capitals));
    for road in &roads {
        let why = refused(core.hook("Edit", turn_on(road)), &road.to_string_lossy());
        assert!(why.contains(real.to_str().unwrap()), "{road:?}: {why}");
    }
    assert_eq!(core.events(), vec!["RightsEdit"; roads.len()]);
    // A file that is not there yet, through a link and in capital letters.
    let mut new = vec![away.join("h/approvals.json")];
    new.extend(same_letters.then(|| core.home.join("APPROVALS.JSON")));
    for road in new {
        let write = json!({"file_path": road, "content": "{}"});
        refused(core.hook("Write", write), &road.to_string_lossy());
    }
}

#[test]
fn the_card_shows_each_changed_value() {
    let core = Core::new(card(), says("allow"));
    let path = core.put(
        "settings.json",
        r#"{"a": {"b.c": [1, 2]}, "n": "x", "same": 1}"#,
    );
    let edits = json!({"file_path": path, "edits": [
        {"old_string": "2]", "new_string": "3]"},
        {"old_string": "\"x\"", "new_string": "\"tr\u{fc}e\""},
        {"old_string": "\"same\": 1", "new_string": "\"same\": 1, \"new\": null"},
    ]});
    assert_eq!(core.hook("MultiEdit", edits).expect("a card").0, "allow");
    let shown = core.sent("PermissionRequest")["tool_input"].clone();
    let lines = |key: &str| {
        let text = shown[key].as_str().unwrap();
        text.lines().map(String::from).collect::<Vec<_>>()
    };
    assert_eq!(lines("old_string"), ["/a/b.c/1: 2", "/n: \"x\""]);
    // Letters outside ASCII stand as codes.
    let coded = format!("/n: \"tr{}u00fce\"", '\\');
    assert_eq!(lines("new_string"), ["/a/b.c/1: 3", &coded, "/new: null"]);
}

/// The yes was for the file that the card showed: other bytes, another file with the same bytes and a link all refuse.
/// The core hears of it, so the next edit of the file can ask.
#[test]
fn a_file_that_changed_during_the_card_is_not_written() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 3] = [
        ("other bytes", |home| {
            fs::write(home.join("settings.json"), r#"{"on": false, "count": 2}"#).unwrap();
        }),
        ("another file", |home| {
            fs::write(home.join("copy"), PLAIN).unwrap();
            fs::rename(home.join("copy"), home.join("settings.json")).unwrap();
        }),
        ("a link", |home| {
            fs::rename(home.join("settings.json"), home.join("moved")).unwrap();
            symlink(home.join("moved"), home.join("settings.json")).unwrap();
        }),
    ];
    for (what, change) in changes {
        let core = Core::with(card(), says("allow"), change);
        let path = core.put("settings.json", PLAIN);
        let why = refused(core.hook("Edit", turn_on(&path)), what);
        assert!(why.contains("the file changed"), "{what}: {why}");
        assert_eq!(
            core.events(),
            ["RightsEdit", "PermissionRequest", "RightsDone"],
            "{what}"
        );
    }
}

#[test]
fn without_a_clear_yes_the_edit_does_not_run() {
    let home = empty_home();
    let path = put(&home, "settings.json", PLAIN);
    let payload = call("Edit", turn_on(&path));
    refused(run(&home, payload.as_bytes(), SESSION), "no core");
    refused(run(&home, payload.as_bytes(), &[]), "no session");
    refused(
        run(&home, b"no JSON", SESSION),
        "a call that cannot be read",
    );
    fs::remove_dir_all(home).unwrap();
    for first in [Value::Null, json!({}), json!({"rights": "yes"})] {
        let core = Core::new(first.clone(), says("allow"));
        let path = core.put("settings.json", PLAIN);
        refused(core.hook("Edit", turn_on(&path)), &first.to_string());
        assert_eq!(core.events(), ["RightsEdit"], "{first}");
    }
    for last in [Value::Null, says("deny"), says("ask")] {
        let core = Core::new(card(), last.clone());
        let path = core.put("settings.json", PLAIN);
        refused(core.hook("Edit", turn_on(&path)), &last.to_string());
        // The core hears of each end, so the next edit of the file can ask.
        let events = ["RightsEdit", "PermissionRequest", "RightsDone"];
        assert_eq!(core.events(), events, "{last}");
        assert_eq!(core.sent("RightsDone")["tool_use_id"], "u1", "{last}");
    }
    // The core takes no card: the user was never asked, and the words say so.
    let core = Core::new(card(), json!("error"));
    let path = core.put("settings.json", PLAIN);
    let why = refused(core.hook("Edit", turn_on(&path)), "no card");
    assert!(why.contains("no card could be shown"), "{why}");
    assert_eq!(core.events().last().unwrap(), "RightsDone");
}

#[test]
fn the_card_keeps_a_changed_containers_kind_and_whole_value() {
    let pairs = [(r#"["a"]"#, r#"{"0":"a"}"#), ("[]", "{}")];
    for (list, object) in pairs {
        for (old, new) in [(list, object), (object, list)] {
            for nested in [false, true] {
                let core = Core::new(card(), says("allow"));
                let text = if nested {
                    format!(r#"{{"values":{old}}}"#)
                } else {
                    old.into()
                };
                let path = core.put("settings.json", &text);
                let said = core.hook("Edit", edit(&path, old, new)).expect("a card");
                assert_eq!(said.0, "allow", "{text} -> {new}: {said:?}");
                let shown = core.sent("PermissionRequest")["tool_input"].clone();
                let place = if nested { "/values" } else { "" };
                assert_eq!(shown["old_string"], format!("{place}: {old}"));
                assert_eq!(shown["new_string"], format!("{place}: {new}"));
            }
        }
    }
}

#[test]
fn the_hook_records_only_the_digest_of_the_exact_result() {
    use sha2::{Digest, Sha256};
    let core = Core::new(card(), says("allow"));
    let path = core.put("settings.json", PLAIN);
    assert_eq!(core.hook("Edit", turn_on(&path)).unwrap().0, "allow");
    let digest = Sha256::digest(PLAIN.replace("false", "true"));
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(core.sent("RightsEdit")["result"], hex);
}

#[test]
fn a_whole_container_with_a_secret_key_is_not_shown() {
    let core = Core::new(card(), says("allow"));
    let old = r#"[{"token":"private-value"}]"#;
    let new = r#"{"0":{"token":"private-value"}}"#;
    let path = core.put("settings.json", old);
    let why = refused(
        core.hook("Edit", edit(&path, old, new)),
        "a whole secret container",
    );
    assert!(why.contains("secret"), "{why}");
    assert_eq!(core.events(), ["RightsEdit"]);
}
