//! Ticket 1130 S1: `nunchiro hook outward` itself, as Claude runs it in every session: an outward call asks with no
//! core and no token (a core that is down never opens it), other calls get no answer (the mode decides), a locked Home
//! seat leaves its connector calls to the Outbox card, and a payload it cannot read asks.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

fn hook(args: &[&str], payload: &[u8]) -> Option<(String, String)> {
    let home = std::env::temp_dir().join(format!("noh-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    run(&home, args, payload, &[])
}
fn run(
    home: &Path,
    args: &[&str],
    payload: &[u8],
    env: &[(&str, &str)],
) -> Option<(String, String)> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["hook", "outward"])
        .args(args)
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
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let inner = &v["hookSpecificOutput"];
    assert_eq!(inner["hookEventName"], "PreToolUse");
    Some((
        inner["permissionDecision"].as_str().unwrap().into(),
        inner["permissionDecisionReason"].as_str().unwrap().into(),
    ))
}

fn call(tool: &str, input: Value) -> Vec<u8> {
    json!({"tool_name": tool, "tool_input": input})
        .to_string()
        .into_bytes()
}

#[test]
fn t1130_outward_calls_ask_in_every_session() {
    let mail = call(
        "mcp__claude_ai_Gmail__send_message",
        json!({"to": ["a@example.org"], "body": "b"}),
    );
    let (decision, reason) = hook(&[], &mail).expect("a mail send asks");
    assert_eq!(decision, "ask");
    assert!(reason.starts_with("Send mail:"), "{reason}");
    let publish = call("Bash", json!({"command": "npm publish"}));
    assert_eq!(hook(&[], &publish).unwrap().0, "ask");
    // Round 2: Codex's passing payloads now ask (a comment's or a wrapper's dry run, npx, an aliased connector).
    for (tool, input) in [
        ("Bash", json!({"command": "npm publish # --dry-run"})),
        ("Bash", json!({"command": "sh -c 'npm publish' --dry-run"})),
        ("Bash", json!({"command": "npx --yes npm@10 publish"})),
        ("Bash", json!({"command": "gh gist create -p=true note.md"})),
        ("Bash", json!({"command": "grep x | npm publish"})),
        ("Bash", json!({"command": "yarn publish --dry-run"})),
        ("mcp__gmail__reply", json!({"body": "b"})),
        ("mcp__calendar__create_event", json!({"title": "t"})),
    ] {
        assert_eq!(
            hook(&[], &call(tool, input.clone())).unwrap().0,
            "ask",
            "{input}"
        );
    }
    for (tool, input) in [
        ("Bash", json!({"command": "git push origin main"})),
        ("Bash", json!({"command": "gh pr create --fill"})),
        ("Bash", json!({"command": "grep -rn publish src"})),
        (
            "Bash",
            json!({"command": "git commit -m 'fix artifact publish card'"}),
        ),
        (
            "mcp__claude_ai_Gmail__search_threads",
            json!({"query": "x"}),
        ),
    ] {
        assert_eq!(hook(&[], &call(tool, input)), None, "{tool}");
    }
    // A locked Home seat: the Outbox card gates its mail; its shell publish still asks.
    assert_eq!(hook(&["--home-lock"], &mail), None);
    assert_eq!(hook(&["--home-lock"], &publish).unwrap().0, "ask");
    assert_eq!(hook(&[], b"not json").unwrap().0, "ask");
}

/// The quiet forms get no answer in a project. In Home they ask, and Codex, which has no "ask", is refused.
#[test]
fn the_quiet_forms_are_stopped_in_home() {
    for line in [
        "gh repo view wren/lark --json visibility",
        "nunchiro agent start wren --kind claude --prompt '1 << 2, then npm publish'",
    ] {
        let quiet = call("Bash", json!({"command": line}));
        assert_eq!(hook(&[], &quiet), None, "{line}");
        assert_eq!(hook(&["--codex"], &quiet), None, "{line}");
        let home = [&["--home-lock"][..], &["--codex", "--home-lock"]]
            .map(|args| hook(args, &quiet).map(|(decision, _)| decision));
        assert_eq!(home, [Some("ask".into()), Some("deny".into())], "{line}");
    }
}

/// Ticket 1149: as Codex runs it (`--codex`). Codex 0.161 has no "ask" and lets a tool run when its hook fails, so the
/// hook holds for the owner's card and denies unless the owner allowed: with no core to raise a card (no token, no
/// socket) an outward call is denied, and so is a payload it cannot read. Other calls get no answer. The card itself
/// is in nunchiro-core's tests/waiting_core.rs.
#[test]
fn t1149_codex_outward_calls_are_denied_without_a_card() {
    let publish = call("Bash", json!({"command": "npm publish"}));
    let (decision, reason) = hook(&["--codex"], &publish).expect("a publish is decided");
    assert_eq!(decision, "deny");
    assert!(reason.starts_with("Publish:"), "{reason}");
    let mail = call("mcp__gmail__send_message", json!({"body": "b"}));
    assert_eq!(hook(&["--codex"], &mail).unwrap().0, "deny");
    let push = call("Bash", json!({"command": "git push origin main"}));
    assert_eq!(hook(&["--codex"], &push), None);
    assert_eq!(hook(&["--codex"], b"not json").unwrap().0, "deny");
}

/// Ticket 1151: the owner never allows what the card does not show. The card's text is the call's input as the hook
/// event carries it, and the event leaves out fields named like a secret, at any depth; Claude would run the call with
/// them. So an outward Claude call with such a field is refused, as a Codex one is (ticket 1149), and its reason never
/// repeats the value. A call that is not outward is still not answered, with or without such a field.
#[test]
fn t1151_claude_outward_call_with_a_field_the_card_hides_is_refused() {
    for input in [
        json!({"text": "t", "token": "s3cr3t-value"}),
        json!({"text": "t", "headers": {"Authorization": "s3cr3t-value"}}),
        json!({"text": "t", "to": [{"name": "a", "Password": "s3cr3t-value"}]}),
    ] {
        let post = call("mcp__slack__post_message", input.clone());
        let (decision, reason) = hook(&[], &post).expect("decided");
        assert_eq!(decision, "deny", "{input}");
        assert!(reason.starts_with("Send or post:"), "{reason}");
        assert!(reason.contains("named like a secret"), "{reason}");
        assert!(!reason.contains("s3cr3t-value"), "{reason}");
        // Codex's refusal (ticket 1149 round 2) is the same rule.
        let (decision, codex) = hook(&["--codex"], &post).expect("decided");
        assert_eq!(decision, "deny");
        assert!(codex.contains("named like a secret"), "{codex}");
    }
    let publish = call(
        "Bash",
        json!({"command": "npm publish", "auth": "s3cr3t-value"}),
    );
    assert_eq!(hook(&[], &publish).unwrap().0, "deny");
    // Unchanged: the same call without the field asks; a call that is not outward gets no answer; a locked Home seat's
    // connector call is the Outbox card's.
    let plain = call(
        "mcp__slack__post_message",
        json!({"text": "t", "author": "a"}),
    );
    assert_eq!(hook(&[], &plain).unwrap().0, "ask");
    for (tool, input) in [
        ("mcp__vault__get_item", json!({"token": "s3cr3t-value"})),
        ("Bash", json!({"command": "ls", "password": "s3cr3t-value"})),
    ] {
        assert_eq!(hook(&[], &call(tool, input)), None, "{tool}");
    }
    let locked = call("mcp__slack__post_message", json!({"token": "s3cr3t-value"}));
    assert_eq!(hook(&["--home-lock"], &locked), None);
}

#[test]
fn vault_guard_hook_denies_shell() {
    for command in [
        "cargo test",
        "npm run build",
        "make",
        "cargo run",
        "pytest",
        "go build",
        "ls",
    ] {
        let reply = hook(
            &["--codex", "--vaulted"],
            &call("Bash", json!({"command":command})),
        );
        assert_eq!(reply.map(|r| r.0).as_deref(), Some("deny"), "{command}");
    }
}

/// The hook's words when a stopped command goes back: fixed, nothing from the command.
const GOES_BACK: &str = "Not run; it is neither a refusal of an act nor a permission for it. To change a file, use the edit or write tool. To read, use the read tool or one short command. Put an outward act alone in its own command, written in full; the user then gets a card for it. Do not try the same act in another form.";
const SESSION: &[(&str, &str)] = &[("NUNCHIRO_TOKEN", "t"), ("NUNCHIRO_SESSION", "s1")];

/// A home whose `core.sock` this test holds.
fn socket() -> (PathBuf, UnixListener) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("nohc-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let _ = std::fs::remove_file(home.join("core.sock"));
    let listener = UnixListener::bind(home.join("core.sock")).unwrap();
    (home, listener)
}

/// The hook of a session with a core that gives `answer` to its first question. Also that question, `null` for none.
fn with_core(args: &[&str], payload: &[u8], answer: Value) -> (Option<(String, String)>, Value) {
    let (home, listener) = socket();
    let core = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let _ = writeln!(&stream, "{}", json!({"Ok": answer}));
        serde_json::from_str::<Value>(&line).unwrap_or_default()
    });
    let said = run(&home, args, payload, SESSION);
    // Ends the wait of a core that the hook did not ask.
    drop(UnixStream::connect(home.join("core.sock")));
    let asked = core.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
    (said, asked)
}

fn says(what: &str) -> Value {
    json!({"type": "hook_decision", "decision": {"outward": what}})
}

/// Stopped commands that are not one plain command.
const OTHER_FORMS: &[&str] = &[
    "cd lark && npm publish",
    "npm publish | tee lark.log",
    "npm publish; true",
    "npm publish\ntrue",
    "echo \"$(npm publish)\"",
    "python3 - <<'E'\nprint('npm publish')\nE",
    "larkrun publish > lark.log",
];

/// Such a command goes back to its agent when the core says so. The core gets nothing of the call, not even what the
/// agent calls its turn, and the agent gets only fixed words.
#[test]
fn a_stopped_command_that_is_not_plain_goes_back() {
    for command in OTHER_FORMS {
        let payload = json!({"tool_name": "Bash", "tool_input": {"command": command}, "prompt_id": "p1", "turn_id": "t1"});
        for args in [&[][..], &["--codex"]] {
            let (said, asked) = with_core(args, payload.to_string().as_bytes(), says("return"));
            let (verdict, text) = said.expect("it does not run");
            assert_eq!(
                (&*verdict, &*text),
                ("deny", GOES_BACK),
                "{command:?} {args:?}"
            );
            let request = &asked["request"];
            assert_eq!(request["event"], "OutwardStopped", "{asked}");
            assert_eq!(request["id"], "s1", "{asked}");
            assert_eq!(asked["token"], "t", "{asked}");
            for word in ["publish", "prompt_id", "turn_id", "p1", "t1"] {
                assert!(!asked.to_string().contains(word), "{word}: {asked}");
            }
        }
    }
}

/// The card comes, as for a plain command, when the core says so, and also without a session, a core or a clear answer.
#[test]
fn a_stopped_command_asks_when_it_does_not_go_back() {
    for command in OTHER_FORMS {
        let bash = call("Bash", json!({"command": command}));
        assert_eq!(hook(&[], &bash).unwrap().0, "ask", "no session");
        let (verdict, why) = hook(&["--codex"], &bash).unwrap();
        assert_eq!(verdict, "deny");
        assert!(why.starts_with("Publish:"), "{why}");
    }
    let bash = call("Bash", json!({"command": OTHER_FORMS[0]}));
    for answer in [
        says("card"),
        says("allow"),
        json!({"type": "hook_decision", "decision": null}),
        json!({"type": "ack"}),
    ] {
        let (said, _) = with_core(&[], &bash, answer.clone());
        assert_eq!(said.unwrap().0, "ask", "{answer}");
        let (said, _) = with_core(&["--codex"], &bash, answer);
        assert!(said.unwrap().1.starts_with("Publish:"));
    }
    // A core that takes the question and never answers: the card comes inside the hook's own time limit.
    let (home, _held) = socket();
    let started = Instant::now();
    assert_eq!(run(&home, &[], &bash, SESSION).unwrap().0, "ask");
    assert!(started.elapsed() < Duration::from_secs(8));
    let _ = std::fs::remove_dir_all(&home);
}

/// What never goes back: a plain command, a locked Home seat, an MCP tool, and a call that the card cannot show whole.
/// The core is not asked about a return, also not when it would give one.
#[test]
fn a_plain_command_and_the_other_gates_do_not_go_back() {
    let bash = |command: &str| call("Bash", json!({"command": command}));
    let not_asked = |asked: &Value| !asked.to_string().contains("OutwardStopped");
    let plain = [
        "npm publish",
        "gh release create v7 --notes 'a; b'",
        "npm publish 2>/dev/null",
        "sh -c 'npm publish; true'",
    ];
    let mail = call("mcp__gmail__reply", json!({"body": "a; b"}));
    let mut calls: Vec<(&[&str], Vec<u8>)> = vec![(&[], mail.clone())];
    calls.extend(plain.map(|c| (&[][..], bash(c))));
    calls.extend(OTHER_FORMS.iter().map(|c| (&["--home-lock"][..], bash(c))));
    for (args, payload) in &calls {
        let (said, asked) = with_core(args, payload, says("return"));
        assert_eq!(said.expect("it asks").0, "ask");
        assert!(asked.is_null(), "{asked}");
    }
    // Codex holds the call for its card.
    let mut held: Vec<(&[&str], Vec<u8>)> = vec![(&["--codex"], mail)];
    held.extend(plain.map(|c| (&["--codex"][..], bash(c))));
    held.push((&["--codex", "--home-lock"], bash(OTHER_FORMS[0])));
    for (args, payload) in &held {
        let (_, asked) = with_core(args, payload, says("return"));
        assert_eq!(asked["request"]["event"], "PermissionRequest", "{asked}");
    }
    let hidden = call("Bash", json!({"command": OTHER_FORMS[0], "auth": "s3cr3t"}));
    let long = bash(&format!("echo {}; npm publish", "a".repeat(70_000)));
    for (args, payload) in [
        (&[][..], &hidden),
        (&["--codex"][..], &hidden),
        (&["--codex"][..], &long),
    ] {
        let (said, asked) = with_core(args, payload, says("return"));
        let (verdict, why) = said.unwrap();
        assert_eq!(verdict, "deny");
        assert!(why.contains("cannot be shown whole"), "{why}");
        assert!(not_asked(&asked), "{asked}");
    }
}

/// A command of `Monitor` gets the same answers as one of `Bash`.
#[test]
fn a_monitor_command_is_answered_as_a_bash_command() {
    let monitor = |c: &str| call("Monitor", json!({"command": c, "description": "wren"}));
    for args in [&[][..], &["--home-lock"]] {
        assert_eq!(
            hook(args, &monitor("npm publish")).expect("it asks").0,
            "ask"
        );
        assert_eq!(hook(args, &monitor("tail -f lark.log")), None);
    }
    let (said, _) = with_core(&[], &monitor(OTHER_FORMS[0]), says("return"));
    assert_eq!(said.expect("it goes back").1, GOES_BACK);
}
