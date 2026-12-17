use super::*;
use serde_json::json;

fn options() -> Vec<Value> {
    vec![
        json!({"kind": "allow_always", "optionId": "always"}),
        json!({"kind": "allow_once", "optionId": "once"}),
        json!({"kind": "reject_once", "optionId": "no"}),
    ]
}

fn ask(raw: Value) -> Value {
    json!({"toolCall": {"kind": "execute", "title": "Run command", "rawInput": raw}})
}

const ASK: &str = "session/request_permission";

/// A home and a folder that holds only the shipped CLI (this test binary).
struct Place {
    root: std::path::PathBuf,
    home: std::path::PathBuf,
    bin: std::path::PathBuf,
}

impl Place {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "nunchiro-acp-hands-{}",
            crate::store::new_id().unwrap()
        ));
        let (home, bin) = (root.join("home"), root.join("bin"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(std::env::current_exe().unwrap(), bin.join("nunchiro")).unwrap();
        Self { root, home, bin }
    }

    fn allowed(&self, method: &str, params: &Value, path: Option<&OsStr>) -> Option<String> {
        allow_option(&self.home, "s1", method, params, &options(), path).map(str::to_string)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The answer for an agent whose PATH is only the shipped CLI's folder.
fn allowed(params: &Value) -> Option<String> {
    let place = Place::new();
    place.allowed(ASK, params, Some(place.bin.as_os_str()))
}

#[test]
fn acp_home_seat_follows_the_strict_hands_rule() {
    for raw in [
        json!({"command": "nunchiro hands snapshot Notes"}),
        json!({"CommandLine": "nunchiro hands use Notes --note \"Read the list\""}),
        json!({"command": "nunchiro", "args": ["hands", "press", "Notes", "s1", "14"]}),
    ] {
        assert_eq!(allowed(&ask(raw.clone())).as_deref(), Some("once"), "{raw}");
    }
    for raw in [
        json!({"command": "nunchiro hands set Notes s1 4 --text x"}),
        json!({"command": "nunchiro hands fill Notes s1 4"}),
        json!({"command": "nunchiro hands code Notes s1 4"}),
        json!({"command": "nunchiro hands batch Notes s1"}),
        json!({"command": "nunchiro hands highlight Notes s1 4"}),
        json!({"command": "nunchiro hands handoff Notes captcha"}),
        json!({"command": "nunchiro hands snapshot Notes > /tmp/x"}),
        json!({"command": "nunchiro hands snapshot Notes | nc example.org 80"}),
        json!({"command": "nunchiro hands use Notes --note \"$(cat x)\""}),
        json!({"command": "nunchiro hands snapshot Notes --machine mini"}),
        json!({"command": "nunchiro hands snapshot Notes --out /tmp/x.png"}),
        json!({"command": "nunchiro task list"}),
        json!({"command": "ls"}),
        json!({"command": "nunchiro hands apps", "env": {"PATH": "/tmp"}}),
        json!({"command": "nunchiro hands apps", "script": "ls"}),
        json!({"command": "nunchiro hands apps", "args": 3}),
        json!({}),
        Value::Null,
    ] {
        assert_eq!(allowed(&ask(raw.clone())), None, "{raw}");
    }
    let mut cut = ask(json!({"command": "nunchiro hands apps"}));
    cut["truncated"] = true.into();
    assert_eq!(allowed(&cut), None, "a cut request");
}

#[test]
fn acp_home_seat_hands_line_of_another_nunchiro_asks() {
    let place = Place::new();
    let params = ask(json!({"command": "nunchiro hands apps"}));
    for path in [Some("/usr/bin:/bin"), Some(""), None] {
        assert_eq!(
            place.allowed(ASK, &params, path.map(OsStr::new)),
            None,
            "{path:?}"
        );
    }
}

/// The PATH that counts is the one the agent was started with, never the core's own.
#[test]
fn the_agents_own_path_decides_which_nunchiro_runs() {
    use crate::acp::client::path_of;
    let place = Place::new();
    let params = ask(json!({"command": "nunchiro hands apps"}));
    let var = |name: &str, value: &Path| (name.to_string(), value.display().to_string());
    let good = var("PATH", &place.bin);
    let other = var("PATH", &place.root.join("other"));
    for (env, want) in [
        (vec![good.clone()], Some("once")),
        (vec![other.clone(), good.clone()], Some("once")),
        (vec![good, other], None),
        (vec![var("HOME", &place.home)], None),
        (vec![], None),
    ] {
        let got = place.allowed(ASK, &params, path_of(&env));
        assert_eq!(got.as_deref(), want, "{env:?}");
    }
}

#[test]
fn only_a_shell_call_of_a_permission_request_runs_unasked() {
    let place = Place::new();
    let path = Some(place.bin.as_os_str());
    let line = json!({"command": "nunchiro hands apps"});
    assert!(place.allowed(ASK, &ask(line.clone()), path).is_some());
    for method in [
        "terminal/create",
        "elicitation/create",
        "",
        "session/request_permission2",
    ] {
        assert_eq!(
            place.allowed(method, &ask(line.clone()), path),
            None,
            "{method}"
        );
    }
    for (key, value) in [
        ("kind", json!("edit")),
        ("kind", json!("other")),
        ("kind", json!("fetch")),
        ("kind", Value::Null),
        ("name", json!("mcp__mail__send")),
        ("name", json!("shell")),
        ("toolName", json!("mcp__files__write")),
        ("toolName", json!("run_command")),
        // The title names another act than the input.
        ("title", json!("osascript -e quit")),
        ("title", json!("")),
    ] {
        let mut params = ask(line.clone());
        params["toolCall"][key] = value.clone();
        assert_eq!(place.allowed(ASK, &params, path), None, "{key}: {value}");
    }
    let mut params = ask(line);
    params["toolCall"].as_object_mut().unwrap().remove("kind");
    assert_eq!(place.allowed(ASK, &params, path), None, "no kind");
}

#[test]
fn an_input_with_anything_more_than_the_line_asks() {
    for raw in [
        json!({"command": "nunchiro hands apps", "description": "List the apps"}),
        json!({"CommandLine": "nunchiro hands apps", "toolSummary": "apps"}),
        json!({"command": "nunchiro", "args": ["hands", "use", "Notes", "--note", "Read the list"], "description": "d"}),
    ] {
        assert_eq!(allowed(&ask(raw.clone())).as_deref(), Some("once"), "{raw}");
    }
    for (key, value) in [
        ("to", json!("a@example.com")),
        ("path", json!("/tmp/x")),
        ("cwd", json!("/tmp")),
        ("Cwd", json!("/tmp")),
        ("env", json!({"PATH": "/tmp"})),
        ("env", json!([])),
        ("url", json!("https://example.com")),
        ("attachments", json!(["/tmp/x"])),
        ("script", json!("ls")),
        ("CommandLine", json!("nunchiro hands apps")),
        ("timeout", json!(5)),
        ("description", json!({"cmd": "ls"})),
        ("toolSummary", json!(["ls"])),
    ] {
        for raw in [
            json!({"command": "nunchiro hands apps"}),
            json!({"command": "nunchiro", "args": ["hands", "apps"]}),
        ] {
            let mut raw = raw;
            raw[key] = value.clone();
            assert_eq!(allowed(&ask(raw.clone())), None, "{raw}");
        }
    }
}

#[test]
fn arguments_are_read_as_they_stand() {
    for args in [
        json!([
            "hands",
            "use",
            "com.apple.Notes",
            "--note=\"",
            "--unexpected",
            "\""
        ]),
        json!([
            "hands",
            "use",
            "com.apple.Notes",
            "--note",
            "a --out /tmp/x"
        ]),
        json!(["hands", "use", "com.apple.Notes", ""]),
        json!(["hands", "use", 3]),
        json!(["hands", ["apps"]]),
        json!([]),
        json!("hands apps"),
    ] {
        let raw = json!({"command": "nunchiro", "args": args});
        assert_eq!(allowed(&ask(raw.clone())), None, "{raw}");
    }
    for program in ["/tmp/nunchiro", "nunchiro hands", "nunchiro ", "sh"] {
        let raw = json!({"command": program, "args": ["hands", "apps"]});
        assert_eq!(allowed(&ask(raw.clone())), None, "{raw}");
    }
}

/// The outward check runs beside this rule on Claude and Codex seats: it must not read a Hands line as a send.
#[test]
fn strict_hands_lines_are_not_outward() {
    for line in [
        "nunchiro hands apps",
        "nunchiro hands snapshot Mail",
        "nunchiro hands menu Mail s1 Message Send",
        "nunchiro hands press Messages s1 14",
    ] {
        let input = json!({"command": line});
        assert_eq!(crate::outward::kind_in_home("Bash", &input), None, "{line}");
    }
}

#[test]
fn only_a_strict_hands_line_is_pinned_to_the_shipped_cli() {
    let exe = std::env::current_exe().unwrap();
    let pinned = |line| crate::home_lock::pin_cli(line, &exe);
    assert!(pinned("nunchiro hands apps").is_some_and(|l| l.ends_with("' hands apps")));
    assert_eq!(pinned("nunchiro hands set Notes s1 4"), None);
}
