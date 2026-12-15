//! The Assistant's folders (owner decision): a folder the owner names in a message typed in the window is the
//! Assistant's to read and write for that conversation. Through a real `serve`, a fake `claude` that draws Claude Code
//! 2.1.332's two `/add-dir` questions, and the seat's real lock hook.
#[path = "fixtures/home.rs"]
mod home;
use nunchiro_core::{
    api::*,
    schedule::{Run, Schedules},
    server::call,
    team::{Team, Teammate},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn wait(what: &str, done: impl FnMut() -> bool) {
    wait_for(what, 15, done)
}
/// What a failed wait prints: the core's log and, once the seat is open, its screen and row (the queue run is the
/// test's first CI run, and its failure said only what it waited for).
type Dump = Box<dyn Fn() -> String + Send>;
static DUMP: std::sync::Mutex<Option<Dump>> = std::sync::Mutex::new(None);
fn on_failure(dump: Dump) {
    *DUMP.lock().unwrap() = Some(dump);
}
fn wait_for(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while !done() {
        if Instant::now() >= until {
            let said = DUMP
                .lock()
                .unwrap()
                .as_ref()
                .map(|d| d())
                .unwrap_or_default();
            panic!("{what} (after {secs} s)\n{said}");
        }
        thread::sleep(Duration::from_millis(20));
    }
}
/// The last `n` lines of a file, for a failure's report.
fn tail(path: &Path, n: usize) -> String {
    let text = fs::read_to_string(path).unwrap_or_else(|e| format!("({}: {e})", path.display()));
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}
fn raw(home: &Path, token: &str, request: Value) -> Value {
    let mut sock = std::os::unix::net::UnixStream::connect(home.join("core.sock")).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    writeln!(sock, "{}", json!({"token":token,"request":request})).unwrap();
    let mut answer = String::new();
    BufReader::new(sock).read_line(&mut answer).unwrap();
    serde_json::from_str(&answer).unwrap()
}
/// One request as the owner's window sends it: over the window's WebSocket with the window token.
fn window(home: &Path, request: Value) -> Value {
    use tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};
    let info = serde_json::to_value(call(home, Request::WindowAuth).unwrap()).unwrap();
    let mut req = format!("ws://127.0.0.1:{}/ws", info["port"])
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", HeaderValue::from_static("tauri://localhost"));
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&format!(
            "nunchiro.v1, nunchiro.token.{}",
            info["token"].as_str().unwrap()
        ))
        .unwrap(),
    );
    let stream =
        std::net::TcpStream::connect(("127.0.0.1", info["port"].as_u64().unwrap() as u16)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut ws = tungstenite::client(req, stream).unwrap().0;
    ws.send(Message::Text(
        json!({"id":7,"request":request}).to_string().into(),
    ))
    .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(Instant::now() < until);
        if let Message::Text(t) = ws.read().unwrap() {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["id"] == 7 {
                return v["response"].clone();
            }
        }
    }
}
fn rows(home: &Path) -> Vec<Session> {
    match call(
        home,
        Request::Session(nunchiro_core::api::SessionReq::Snapshot),
    )
    .unwrap()
    {
        Reply::Snapshot { sessions, .. } => sessions,
        other => panic!("{other:?}"),
    }
}
fn mate(home: &Path, name: &str, project: Option<PathBuf>) -> Teammate {
    Team::open(home)
        .save(
            None,
            Teammate {
                id: String::new(),
                name: name.into(),
                job: format!("{name}'s job."),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project,
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()
        .into_iter()
        .find(|t| t.name == name)
        .unwrap()
}

/// A fake Claude in raw mode with bracketed paste on (a paste's markers are dropped): its input box (between two rules, with a faint suggested prompt, as Claude draws it), `/add-dir <folder>` with both questions (the cursor on "No, leave it out",
/// then on "1. Yes, for this session"), the "Added" line; any other line is echoed as "got: <line>". A line
/// `write <path> ...` is its Write tool under `--restricted`: outside its working folders (where it started, and each
/// folder added) it answers "outside: <name>" without asking the hook; inside, the seat's real lock hook decides, and
/// only its allow writes the file ("<decision>: <name>").
const FAKE: &str = r#"#!/usr/bin/python3
import json, os, subprocess, sys, tty
if sys.argv[1:2] == ["--version"]:
    print("2.1.332 (Claude Code)"); sys.exit(0)
dirs = [os.path.realpath(os.getcwd())]
def write(path):
    name = os.path.basename(path)
    if not any(path == d or path.startswith(d + "/") for d in dirs):
        return "outside: " + name
    call = json.dumps({"tool_name": "Write", "tool_input": {"file_path": path}}).encode()
    hook = subprocess.run(["@CLI@", "hook", "home-lock", "--mode", "ask"], input=call, capture_output=True,
                          env=dict(os.environ, NUNCHIRO_HOME="@HOME@"))
    try: decision = json.loads(hook.stdout)["hookSpecificOutput"]["permissionDecision"]
    except Exception: decision = "mode"
    if decision == "allow":
        with open(path, "w") as f: f.write("2026-12-07 11:00\n")
    return decision + ": " + name
tty.setraw(0)
out = lambda s: (os.write(1, s.encode()))
# As Claude Code does: bracketed paste on, so a long brief comes as one paste (the core waits for it to be read).
out("\x1b[?2004h")
box = lambda: out("\r\n" + "─" * 60 + "\r\n❯\u00a0\x1b[2mgive me today's brief\x1b[22m\r\n" + "─" * 60 + "\r\n")
out("\x1b[2J\x1b[H"); box()
line, state, folder, yes = "", None, "", False
def first():
    out("\x1b[2J\x1b[HAdding a new directory:\r\n " + folder + "\r\nThis session hasn't worked here before.\r\n\r\n"
        + ("  " if yes else "❯ ") + "No, leave it out\r\n" + ("❯ " if yes else "  ") + "Yes, add it\r\nEnter to confirm\r\n")
while True:
    data = os.read(0, 4096).decode(errors="replace").replace("\x1b[200~", "").replace("\x1b[201~", "")
    if not data: break
    if state == "first":
        if "\x1b[B" in data: yes = True; first()
        if "\r" in data and yes:
            state = "second"
            out("\x1b[2J\x1b[HAdd directory to workspace\r\n " + folder + "\r\n ❯ 1. Yes, for this session\r\n   2. Yes, and remember this directory\r\n   3. No\r\n")
        continue
    if state == "second":
        if "\r" in data:
            state = None
            dirs.append(folder)
            out("\x1b[2J\x1b[H⎿ Added " + folder + " as a working directory for this session\r\n"); box()
        continue
    for c in data:
        if c == "\r":
            if line.startswith("/add-dir "):
                folder, state, yes = line[9:], "first", False; first()
            elif line.startswith("write "):
                out("\x1b[2J\x1b[H" + write(line.split(" ")[1]) + "\r\n"); box()
            else:
                out("\x1b[2J\x1b[Hgot: " + line[:60] + "\r\n"); box()
            line = ""
            break
        line += c
"#;

#[test]
fn a_folder_named_in_the_owners_window_message_is_the_assistants_for_the_conversation() {
    let home = home::short("folders");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    let fake = FAKE
        .replace("@CLI@", &home::cli::path().to_string_lossy())
        .replace("@HOME@", &home.to_string_lossy());
    fs::write(&claude, fake).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    // The task folders live outside the core's home, as an owner's would.
    let work = fs::canonicalize(std::env::temp_dir())
        .unwrap()
        .join(format!("nunchiro-folders-run-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    let (run, other, quoted) = (work.join("run"), work.join("other"), work.join("quoted"));
    for d in [run.join("inbox"), other.clone(), quoted.clone()] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(run.join("inbox/a.eml"), "Subject: x\n").unwrap();
    fs::write(run.join("notes.txt"), "n\n").unwrap();
    let chief = mate(&home, "Chief", None);
    let alpha = fs::canonicalize(&home).unwrap();
    let mut s = Schedules::load(&home);
    s.add(
        Run {
            kind: AgentKind::Claude,
            project: alpha.clone(),
            label: "x".into(),
            model: None,
            effort: None,
            // A schedule's task names a folder: no grant from it.
            task: Some(format!("start in {}", other.display())),
            teammate: Some(chief.id.clone()),
            level: None,
        },
        "21:00".into(),
        false,
        None,
        &BTreeSet::from([alpha.to_string_lossy().into_owned()]),
        0,
        &|_| 0,
    )
    .unwrap();
    drop(s);
    let log = home.with_extension("log");
    let mut core = home::spawn_serve_logged(
        &home,
        &[
            ("PATH", path.as_str()),
            (
                "CLAUDE_CONFIG_DIR",
                &home.join("claude-home").to_string_lossy(),
            ),
            // The fake draws nothing for typed text, so each send's Enter waits out the settle time (3 s); the test is
            // about folders, not about that wait. 300 ms as prompt_enter.rs sets it (the hook's floor is 250 ms).
            ("NUNCHIRO_SETTLE_MS", "300"),
        ],
        &log,
    );
    {
        let (home, log) = (home.clone(), log.clone());
        on_failure(Box::new(move || {
            format!(
                "--- core log (last 80 lines)\n{}\n--- rows\n{:#?}",
                tail(&log, 80),
                rows(&home)
                    .iter()
                    .map(|r| (&r.label, &r.state))
                    .collect::<Vec<_>>()
            )
        }));
    }
    wait("the seat did not open", || {
        rows(&home).iter().any(|s| s.label == "Chief")
    });
    let seat = rows(&home)
        .into_iter()
        .find(|r| r.label == "Chief")
        .unwrap();
    let row = || rows(&home).into_iter().find(|r| r.id == seat.id).unwrap();
    {
        let (home, log, id) = (home.clone(), log.clone(), seat.id.clone());
        on_failure(Box::new(move || {
            let screen = match call(
                &home,
                Request::Session(nunchiro_core::api::SessionReq::Read {
                    id: id.clone(),
                    after: 0,
                }),
            ) {
                Ok(Reply::Output { data, .. }) => String::from_utf8_lossy(&data).into_owned(),
                other => format!("{other:?}"),
            };
            let tail_of = |s: &str| {
                s.chars()
                    .rev()
                    .take(1500)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>()
            };
            format!(
                "--- core log (last 80 lines)\n{}\n--- the seat's screen (last 1500 chars, escaped)\n{:?}\n--- the seat's row\n{}",
                tail(&log, 80),
                tail_of(&screen),
                rows(&home)
                    .into_iter()
                    .find(|r| r.id == id)
                    .map(|r| {
                        let sends = |list: &[nunchiro_core::delivery::Send]| {
                            list.iter()
                                .map(|s| format!("{} {} {:?}", s.sender, s.status, s.content.chars().take(80).collect::<String>()))
                                .collect::<Vec<_>>()
                        };
                        format!(
                            "state {:?}, pid {:?}, attention {:?}\npending {:?}\nsend log {:?}\nsend queue {:?}",
                            r.state,
                            r.pid,
                            r.attention,
                            r.pending.iter().map(|p| (&p.kind, &p.text)).collect::<Vec<_>>(),
                            sends(&r.send_log),
                            sends(&r.send_queue)
                        )
                    })
                    .unwrap_or_else(|| "(no row)".into())
            )
        }));
    }
    let screen = || match call(
        &home,
        Request::Session(nunchiro_core::api::SessionReq::Read {
            id: seat.id.clone(),
            after: 0,
        }),
    ) {
        Ok(Reply::Output { data, .. }) => String::from_utf8_lossy(&data).into_owned(),
        _ => String::new(),
    };
    let owner = fs::read_to_string(home.join("core.token"))
        .unwrap()
        .trim()
        .to_string();
    // Its turn ends (the fake sends no hook of its own).
    let stop = || {
        for event in ["UserPromptSubmit", "Stop"] {
            let r = raw(
                &home,
                &owner,
                json!({"op":"hook","id":seat.id,"event":event,"payload":{}}),
            );
            assert!(r["Err"].is_null(), "{r}");
        }
    };
    wait("the brief with the schedule's task was typed", || {
        screen().contains("got: ")
    });
    stop();
    // The owner's own socket, text the window makes itself (a pull request's "Fix with agent" goes as `agent_prompt`) and
    // a quoted line give none either; the words the owner typed in the composer (`folder_offer`) do.
    let said = raw(
        &home,
        &owner,
        json!({"op":"agent_prompt","id":seat.id,"text":format!("look at {}", other.display())}),
    );
    assert!(said["Err"].is_null(), "{said}");
    wait("the socket's message was typed", || {
        screen().contains("look at")
    });
    stop();
    let made = window(
        &home,
        json!({"op":"agent_prompt","id":seat.id,"text":format!("Fix the check in {}", other.display())}),
    );
    assert!(made["Err"].is_null(), "{made}");
    wait("the window's own prompt was typed", || {
        screen().contains("Fix the check")
    });
    stop();
    assert!(row().folders.is_empty());
    let offer = |text: &str| json!({"op":"folder_offer","id":seat.id,"text":text});
    let socket_offer = raw(
        &home,
        &owner,
        offer(&format!("look at {}", other.display())),
    );
    assert!(socket_offer["Err"].is_string(), "{socket_offer}");
    let text = format!(
        "Sort the mails in {}/inbox into {}/labels/Billing/ and note it in {}/notes.txt.\n> forwarded from Jordan: see {}",
        run.display(),
        run.display(),
        run.display(),
        quoted.display()
    );
    let offered = window(&home, offer(&text));
    assert_eq!(
        offered["Ok"]["folders"],
        json!([run.join("inbox"), run.clone()]),
        "{offered}"
    );
    let sent = window(&home, json!({"op":"agent_prompt","id":seat.id,"text":text}));
    assert!(sent["Err"].is_null(), "{sent}");
    wait_for("both folders were added", 30, || {
        row().folders == vec![run.join("inbox"), run.clone()]
    });
    wait("the owner's message went in after the folders", || {
        screen().contains("Sort the mails")
    });
    // Exactly those two: nothing from the schedule's task, the socket, the window's own prompt or the quoted line.
    assert_eq!(row().folders, vec![run.join("inbox"), run.clone()]);
    // The seat's real lock hook: writes inside run unasked; outside, Claude's own mode decides; rm still asks.
    let hook = |tool: &str, input: Value| {
        let mut cmd = std::process::Command::new(home::cli::path());
        cmd.args(["hook", "home-lock", "--mode", "ask"])
            .env("NUNCHIRO_HOME", &home)
            .env("NUNCHIRO_SESSION", &seat.id)
            .env_remove("NUNCHIRO_TOKEN")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                json!({"tool_name": tool, "tool_input": input})
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout)
            .ok()
            .and_then(|v| {
                v["hookSpecificOutput"]["permissionDecision"]
                    .as_str()
                    .map(String::from)
            })
            .unwrap_or_else(|| "mode".into())
    };
    let r = run.display();
    assert_eq!(
        hook("Write", json!({"file_path": run.join("drafts/reply.eml")})),
        "allow"
    );
    assert_eq!(
        hook("Edit", json!({"file_path": run.join("notes.txt")})),
        "allow"
    );
    assert_eq!(
        hook("Write", json!({"file_path": other.join("x.txt")})),
        "mode",
        "outside: the mode asks"
    );
    for line in [
        format!("mkdir -p {r}/labels/Billing"),
        format!("ls {r}/inbox"),
        format!("grep -l Subject {r}/inbox/a.eml"),
    ] {
        assert_eq!(hook("Bash", json!({"command": line})), "allow", "{line}");
    }
    fs::create_dir_all(run.join("labels/Billing")).unwrap();
    assert_eq!(
        hook(
            "Bash",
            json!({"command": format!("mv -n {r}/inbox/a.eml {r}/labels/Billing/")})
        ),
        "allow"
    );
    assert_eq!(
        hook(
            "Bash",
            json!({"command": format!("mkdir -p {r}/x && mv -n {r}/notes.txt {r}/x/")})
        ),
        "ask",
        "one changing command per line"
    );
    assert_eq!(
        hook("Bash", json!({"command": format!("rm {r}/inbox/a.eml")})),
        "ask"
    );
    assert_eq!(
        hook(
            "Bash",
            json!({"command": format!("mv {r}/inbox/a.eml {r}/x")})
        ),
        "ask"
    );
    // Remove ends the grant: the hook refuses the file tools there; the socket cannot remove one.
    let refused = raw(
        &home,
        &owner,
        json!({"op":"folder_remove","id":seat.id,"folder":run}),
    );
    assert!(refused["Err"].is_string(), "{refused}");
    let removed = window(
        &home,
        json!({"op":"folder_remove","id":seat.id,"folder":run}),
    );
    assert!(removed["Err"].is_null(), "{removed}");
    assert_eq!(row().folders, vec![run.join("inbox")]);
    assert_eq!(
        hook("Write", json!({"file_path": run.join("drafts/reply.eml")})),
        "deny"
    );
    assert_eq!(
        hook("Read", json!({"file_path": run.join("notes.txt")})),
        "deny"
    );
    assert_eq!(
        hook("Edit", json!({"file_path": run.join("inbox/a.eml")})),
        "allow",
        "inbox is still given"
    );
    // A path named that does not exist yet, beside a held folder, is granted at once as to be made (no `/add-dir`: it
    // is not there yet): exactly that path, so making it and moving into it run unasked, and a sibling still asks.
    let adds = || screen().matches("/add-dir").count();
    let before = adds();
    let sorted = window(
        &home,
        offer(&format!("put each mail in {r}/sorted/<label>/ please")),
    );
    assert_eq!(
        sorted["Ok"]["folders"],
        json!([run.join("sorted")]),
        "{sorted}"
    );
    assert_eq!(row().folders, vec![run.join("inbox"), run.join("sorted")]);
    for (line, want) in [
        (format!("mkdir -p {r}/sorted/Billing"), "allow"),
        (
            format!("mv -n {r}/inbox/a.eml {r}/sorted/Billing/"),
            "allow",
        ),
        (format!("mkdir -p {r}/unsorted"), "ask"),
    ] {
        assert_eq!(hook("Bash", json!({"command": line})), want, "{line}");
    }
    thread::sleep(Duration::from_millis(500));
    assert_eq!(adds(), before);
    // Naming the removed folder again gives it back at once: Claude still has it, so no `/add-dir` goes in.
    let again = window(
        &home,
        offer(&format!("and {}/notes.txt too", run.display())),
    );
    assert_eq!(again["Ok"]["folders"], json!([run.clone()]), "{again}");
    assert_eq!(
        row().folders,
        vec![run.join("inbox"), run.join("sorted"), run.clone()]
    );
    assert_eq!(
        hook("Edit", json!({"file_path": run.join("notes.txt")})),
        "allow"
    );
    thread::sleep(Duration::from_millis(500));
    assert_eq!(adds(), before);
    // A file to write that is not there yet, named beside a folder (the calendar task): Claude's file tools reach
    // working folders only, so the core adds the folder the file goes in and the hook lets exactly the named file be
    // written there. The row shows the file, never its folder; a file next to it is refused.
    stop();
    let plan = work.join("plan");
    fs::create_dir_all(plan.join("calendar")).unwrap();
    fs::write(plan.join("calendar/week.ics"), "BEGIN:VCALENDAR\n").unwrap();
    fs::write(plan.join("budget.txt"), "private\n").unwrap();
    let p = plan.display();
    let text = format!("write {p}/proposal.txt with a free hour from {p}/calendar/week.ics");
    let offered = window(&home, offer(&text));
    assert_eq!(
        offered["Ok"]["folders"],
        json!([plan.join("calendar"), plan.join("proposal.txt")]),
        "{offered}"
    );
    let sent = window(&home, json!({"op":"agent_prompt","id":seat.id,"text":text}));
    assert!(sent["Err"].is_null(), "{sent}");
    wait_for(
        "the granted file was written by the seat's Write",
        60,
        || screen().contains(": proposal.txt"),
    );
    assert!(
        screen().contains("allow: proposal.txt"),
        "the Write tool's answer for the granted file"
    );
    assert_eq!(
        fs::read_to_string(plan.join("proposal.txt")).unwrap(),
        "2026-12-07 11:00\n"
    );
    let given = row().folders;
    assert!(given.ends_with(&[plan.join("calendar"), plan.join("proposal.txt")]));
    assert!(!given.contains(&plan), "the file's folder is no grant");
    stop();
    let beside = format!("write {p}/other.txt");
    let sent = window(
        &home,
        json!({"op":"agent_prompt","id":seat.id,"text":beside}),
    );
    assert!(sent["Err"].is_null(), "{sent}");
    wait("the Write next to the granted file was answered", || {
        screen().contains(": other.txt")
    });
    assert!(screen().contains("deny: other.txt"), "refused by the hook");
    assert!(!plan.join("other.txt").exists());
    // The hook's own answers there: the granted file and the named folder, nothing else in the file's folder.
    for (tool, path, want) in [
        ("Edit", plan.join("proposal.txt"), "allow"),
        ("Write", plan.join("calendar/notes.txt"), "allow"),
        ("Read", plan.join("budget.txt"), "deny"),
        ("Edit", plan.join("budget.txt"), "deny"),
        ("Write", plan.join("proposal.txt.bak"), "deny"),
    ] {
        assert_eq!(
            hook(tool, json!({"file_path": path})),
            want,
            "{tool} {path:?}"
        );
    }
    for (line, want) in [
        (
            format!("cat {p}/proposal.txt {p}/calendar/week.ics"),
            "allow",
        ),
        (format!("ls {p}/calendar {r}/inbox"), "allow"),
        (format!("ls -R {p}/calendar {r}/inbox"), "allow"),
        (format!("cat {p}/budget.txt"), "ask"),
        // The folder that only carries the named file is no grant: a recursive listing of it asks.
        (format!("ls -R {p}"), "ask"),
        (format!("ls -Ra {p}/calendar"), "ask"),
    ] {
        assert_eq!(hook("Bash", json!({"command": line})), want, "{line}");
    }
    stop();
    // The grant file goes with the run.
    let grants = home.join("folders").join(format!("{}.json", seat.id));
    assert!(grants.exists());
    call(
        &home,
        Request::Session(nunchiro_core::api::SessionReq::Close {
            id: seat.id.clone(),
        }),
    )
    .unwrap();
    wait("the closed run's grant file was removed", || {
        !grants.exists()
    });
    core.stop();
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&work);
    let _ = fs::remove_file(&log);
}
