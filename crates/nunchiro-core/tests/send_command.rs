//! A send command on an Outbox card: through a real `serve` and the seat's real lock hook, a shell command the owner
//! named as the way to send (or one set in Settings) never just asks. The hook stages an Outbox card with the command and
//! the draft it sends (To, Subject, the first lines); the user's yes lets exactly that command, on exactly that draft,
//! run once; a replay, or the same command on a changed draft, is refused. In Full access, shell included, the hook
//! stays out (that mode runs every shell command unasked, as its page says).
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
/// Past the card's 10 s undo time.
fn wait_long(what: &str, done: impl FnMut() -> bool) {
    wait_for(what, 30, done)
}
fn wait_for(what: &str, secs: u64, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        thread::sleep(Duration::from_millis(20));
    }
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
    match call(home, Request::Snapshot).unwrap() {
        Reply::Snapshot { sessions, .. } => sessions,
        other => panic!("{other:?}"),
    }
}
fn token_of(home: &Path, id: &str) -> String {
    let mut token = String::new();
    wait("the session printed no token", || {
        let out = match call(
            home,
            Request::Read {
                id: id.into(),
                after: 0,
            },
        ) {
            Ok(Reply::Output { data, .. }) => String::from_utf8_lossy(&data).into_owned(),
            _ => String::new(),
        };
        out.split("TOKEN=")
            .nth(1)
            .and_then(|t| t.split('.').next())
            .filter(|t| !t.is_empty())
            .map(|t| token = t.to_string())
            .is_some()
    });
    token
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

#[test]
fn a_named_send_command_runs_only_through_its_outbox_card() {
    let home = home::short("sendcmd");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    fs::create_dir_all(home.join("alpha")).unwrap();
    let alpha = fs::canonicalize(home.join("alpha")).unwrap();
    // The task's files live outside the core's home, as an owner's would.
    let work = fs::canonicalize(std::env::temp_dir())
        .unwrap()
        .join(format!("nunchiro-sendcmd-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    for d in ["bin", "drafts", "sent"] {
        fs::create_dir_all(work.join(d)).unwrap();
    }
    let send = work.join("bin/send-mail");
    fs::write(
        &send,
        "#!/bin/sh\ncat \"$@\" > \"$(dirname \"$0\")/../sent/$$.eml\"\n",
    )
    .unwrap();
    fs::set_permissions(&send, fs::Permissions::from_mode(0o755)).unwrap();
    let draft = work.join("drafts/reply.eml");
    fs::write(
        &draft,
        "To: Jordan Lee <jordan@partner.example.com>\nSubject: Re: Can we find an hour next week?\n\nHi Jordan,\nTuesday 8 Dec at 10:00 works.\n",
    )
    .unwrap();
    let chief = mate(&home, "Chief", None);
    let mut s = Schedules::load(&home);
    s.add(
        Run {
            kind: AgentKind::Claude,
            project: alpha.clone(),
            label: "x".into(),
            model: None,
            effort: None,
            task: Some("start".into()),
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
    let mut core = home::spawn_serve(
        &home,
        &[
            ("PATH", path.as_str()),
            (
                "CLAUDE_CONFIG_DIR",
                &home.join("claude-home").to_string_lossy(),
            ),
        ],
    );
    wait("the seat did not open", || {
        rows(&home).iter().any(|s| s.label == "Chief")
    });
    let seat = rows(&home)
        .into_iter()
        .find(|r| r.label == "Chief")
        .unwrap();
    let token = token_of(&home, &seat.id);
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim().to_string();
    let cards = || -> Vec<Value> {
        raw(&home, &owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|c| c["owner"]["type"] == "outward")
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    };
    // The seat's real lock hook, as Claude runs it for a Bash call.
    // The seat's shell finds the CLI the core ships on its PATH, as a real seat does.
    let cli_dir = home::cli::path().parent().unwrap().to_path_buf();
    let seat_path = format!("{}:/usr/bin:/bin", cli_dir.display());
    // The hook's whole answer, run from `dir` with the seat's shell PATH `path`.
    let hook_json = |mode: &str, command: &str, extra: Value, path: &str, dir: &Path| {
        let mut cmd = std::process::Command::new(home::cli::path());
        cmd.args(["hook", "home-lock", "--mode", mode])
            .current_dir(dir)
            .env("PATH", path)
            .env("NUNCHIRO_HOME", &home)
            .env("NUNCHIRO_SESSION", &seat.id)
            .env("NUNCHIRO_TOKEN", &token)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = cmd.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                {
                    let mut input = json!({"command": command, "description": "Send the reply"});
                    for (k, v) in extra.as_object().into_iter().flatten() {
                        input[k] = v.clone();
                    }
                    json!({"tool_name": "Bash", "tool_input": input}).to_string()
                }
                .as_bytes(),
            )
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap_or_default()
    };
    let hook_in = |mode: &str, command: &str, extra: Value, path: &str| {
        let v = hook_json(mode, command, extra, path, &home);
        v["hookSpecificOutput"]["permissionDecision"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| "mode".into())
    };
    let hook_with =
        |mode: &str, command: &str, extra: Value| hook_in(mode, command, extra, &seat_path);
    let hook = |mode: &str, command: &str| hook_with(mode, command, json!({}));
    let line = format!("{} {}", send.display(), draft.display());
    // Not named yet: a plain shell command, which asks as before; no card.
    assert_eq!(hook("ask", &line), "ask");
    assert!(cards().is_empty());
    // The owner names it as the way to send, and the drafts folder, in a message typed in the window.
    let offered = window(
        &home,
        json!({"op":"folder_offer","id":seat.id,"text":format!("Draft a reply in {}/. {} is the only way to send from here.", work.join("drafts").display(), send.display())}),
    );
    assert!(offered["Err"].is_null(), "{offered}");
    // The drafts folder is granted; the send command's own folder is not, or the command would sit in a folder the
    // conversation can write and never send through a card.
    assert_eq!(
        offered["Ok"]["folders"],
        json!([work.join("drafts")]),
        "{offered}"
    );
    let granted: Vec<PathBuf> = serde_json::from_value(offered["Ok"]["folders"].clone()).unwrap();
    let folders = nunchiro_core::send_command::seat_folders(&home, Some(&alpha), &granted);
    let called = nunchiro_core::send_command::call(&line, None, &folders);
    assert!(called.is_ok(), "{called:?}");
    // A later message naming the send command's folder does not grant it either.
    let later = window(
        &home,
        json!({"op":"folder_offer","id":seat.id,"text":format!("Keep notes in {}/.", work.join("bin").display())}),
    );
    assert_eq!(later["Ok"]["folders"], json!([]), "{later}");
    // Nor does a message naming the folder of a send command set in Settings.
    fs::create_dir_all(work.join("tools")).unwrap();
    let mail = work.join("tools/mail-out");
    fs::write(&mail, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&mail, fs::Permissions::from_mode(0o755)).unwrap();
    let settings_path = home.join("settings.json");
    let mut settings: Value = fs::read(&settings_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({}));
    settings["features"][nunchiro_core::send_command::KEY] = json!([mail]);
    fs::write(&settings_path, settings.to_string()).unwrap();
    let set = window(
        &home,
        json!({"op":"folder_offer","id":seat.id,"text":format!("Keep notes in {}/.", work.join("tools").display())}),
    );
    assert_eq!(set["Ok"]["folders"], json!([]), "{set}");
    // Now its run without a card is refused with the way to stage it; the hook stages nothing itself.
    assert_eq!(hook("ask", &line), "deny");
    assert!(cards().is_empty());
    // Another spelling of the named command is refused the same way.
    assert_eq!(hook("ask", &format!("env {line}")), "deny");
    assert_eq!(hook("ask", &format!("sh -c '{line}'")), "deny");
    assert_eq!(
        hook("ask", &format!("send-mail {}", draft.display())),
        "deny"
    );
    // The stage line names the program too, as it must: the seat's hook lets it through (it sends nothing).
    assert_eq!(
        hook(
            "ask",
            &format!("nunchiro outbox stage --command '{line}' --source \"Jordan's mail\"")
        ),
        "allow"
    );
    // A `nunchiro` the seat put first on PATH is not the CLI: its stage line, or any `nunchiro` line, asks.
    let planted = work.join("planted");
    fs::create_dir_all(&planted).unwrap();
    fs::write(planted.join("nunchiro"), "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(planted.join("nunchiro"), fs::Permissions::from_mode(0o755)).unwrap();
    let first = format!("{}:{seat_path}", planted.display());
    for c in [
        format!("nunchiro outbox stage --command '{line}' --source \"Jordan's mail\""),
        "nunchiro task list".to_string(),
    ] {
        assert_eq!(hook_in("ask", &c, json!({}), &first), "ask", "{c}");
        assert_eq!(hook_in("full-access", &c, json!({}), &first), "ask", "{c}");
    }
    // Whatever PATH the shell has, a `nunchiro` line the hook lets through runs the CLI the core ships: the answer hands
    // Claude the line with that CLI's full path as its first word. A relative PATH entry (the shell reads it from the
    // folder it is in, where the seat may have put its own `nunchiro`) asks, with the same pinned line.
    let shipped = format!(
        "'{}' ",
        fs::canonicalize(home::cli::path()).unwrap().display()
    );
    let stage = format!("nunchiro outbox stage --command '{line}' --source \"Jordan's mail\"");
    let pinned = |v: &Value| {
        v["hookSpecificOutput"]["updatedInput"]["command"]
            .as_str()
            .map(String::from)
    };
    let v = hook_json("ask", &stage, json!({}), &seat_path, &home);
    assert_eq!(
        v["hookSpecificOutput"]["permissionDecision"], "allow",
        "{v}"
    );
    assert_eq!(
        pinned(&v),
        Some(stage.replacen("nunchiro ", &shipped, 1)),
        "{v}"
    );
    assert_eq!(
        v["hookSpecificOutput"]["updatedInput"]["description"], "Send the reply",
        "{v}"
    );
    fs::create_dir_all(work.join("bin")).ok();
    fs::write(work.join("bin/nunchiro"), "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(work.join("bin/nunchiro"), fs::Permissions::from_mode(0o755)).unwrap();
    for path in [format!("bin:{seat_path}"), format!(":{seat_path}")] {
        let v = hook_json("full-access", "nunchiro task list", json!({}), &path, &work);
        assert_eq!(
            v["hookSpecificOutput"]["permissionDecision"], "ask",
            "{path}: {v}"
        );
        assert_eq!(pinned(&v), Some(format!("{shipped}task list")), "{v}");
    }
    // The seat stages the line (`nunchiro outbox stage --command`): the card shows the program, the draft whole and
    // its recipients.
    let staged = raw(
        &home,
        &token,
        json!({"op":"outbox_stage","tool":"Bash","args":{"command":line},"source":"Jordan's mail"}),
    );
    assert!(staged["Err"].is_null(), "{staged}");
    let card = cards().into_iter().next().expect("an Outbox card");
    let a = &card["owner"]["args"];
    assert_eq!(card["owner"]["tool"], "Bash", "{card}");
    assert_eq!(a["command"], line.as_str(), "{card}");
    assert_eq!(a["to"], json!(["jordan@partner.example.com"]), "{card}");
    assert_eq!(a["subject"], "Re: Can we find an hour next week?", "{card}");
    assert_eq!(a["files"][0]["path"], send.display().to_string(), "{card}");
    assert_eq!(a["files"][1]["draft"], true, "{card}");
    assert!(
        a["files"][1]["text"]
            .as_str()
            .is_some_and(|b| b.contains("Tuesday 8 Dec")),
        "{card}"
    );
    // Before the yes the named command is still refused.
    assert_eq!(hook("ask", &line), "deny");
    // The window's yes; after its 10 s undo the core tells the seat to run exactly that command once.
    let yes = window(
        &home,
        json!({"op":"answer","item":card["id"],"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(yes["Err"].is_null(), "{yes}");
    wait_long("the yes was not approved", || cards().is_empty());
    wait("the seat was not told to run it", || {
        rows(&home).iter().any(|r| {
            r.id == seat.id
                && r.send_log
                    .iter()
                    .chain(&r.send_queue)
                    .any(|s| s.content.contains("Run it now") && s.content.contains(&line))
        })
    });
    // A changed draft is not what the user saw: refused.
    let before = fs::read(&draft).unwrap();
    fs::write(
        &draft,
        "To: someone@else.example.com\nSubject: Other\n\nOther text\n",
    )
    .unwrap();
    assert_eq!(hook("ask", &line), "deny");
    fs::write(&draft, &before).unwrap();
    // A run outside Claude's sandbox never spends the card: refused, and the card stays approved.
    assert_eq!(
        hook_with("ask", &line, json!({"dangerouslyDisableSandbox": true})),
        "deny"
    );
    // Exactly that command on exactly that draft runs once; a replay is refused.
    assert_eq!(hook("ask", &line), "allow");
    assert_eq!(hook("ask", &line), "deny");
    // Full access, shell included: the hook stays out, as that mode's page says.
    let waiting = cards().len();
    assert_eq!(hook("full-access-shell", &line), "allow");
    assert_eq!(cards().len(), waiting);
    core.stop();
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&work);
}
