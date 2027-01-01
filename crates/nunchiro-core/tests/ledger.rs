//! Ticket 990 slice g: the job ledger through a real `serve`. One scripted job with what the recovery experiment
//! names: a task asked twice, a second writer, a correction by the user, a review, an edit after the review, a core
//! restart, and a correction while no lead runs. Nothing may be lost, started twice, or stay approved.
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
    net::TcpStream,
    os::unix::fs::PermissionsExt,
    path::Path,
    time::Duration,
};
use tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};

fn wait(what: &str, done: impl FnMut() -> bool) {
    home::wait_for(what, Duration::from_secs(10), done)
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
/// One request on a connection of this Mac's window.
fn in_window(home: &Path, request: Value) -> Value {
    let auth = serde_json::to_value(call(home, Request::WindowAuth).unwrap()).unwrap();
    let port = auth["port"].as_u64().unwrap() as u16;
    let mut open = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    let token = format!(
        "nunchiro.v1, nunchiro.token.{}",
        auth["token"].as_str().unwrap()
    );
    let headers = open.headers_mut();
    headers.insert("Origin", HeaderValue::from_static("tauri://localhost"));
    headers.insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&token).unwrap(),
    );
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let mut ws = tungstenite::client(open, stream).unwrap().0;
    let frame = json!({"id":1,"request":request}).to_string();
    ws.send(Message::Text(frame.into())).unwrap();
    loop {
        if let Message::Text(text) = ws.read().unwrap() {
            let said: Value = serde_json::from_str(&text).unwrap();
            if said["id"] == 1 {
                return said["response"].clone();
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
fn output(home: &Path, id: &str) -> String {
    match call(
        home,
        Request::Session(nunchiro_core::api::SessionReq::Read {
            id: id.into(),
            after: 0,
        }),
    ) {
        Ok(Reply::Output { data, .. }) => String::from_utf8_lossy(&data).into_owned(),
        _ => String::new(),
    }
}
/// The token the fake agent printed at its start.
fn token_of(home: &Path, id: &str) -> String {
    let mut token = String::new();
    wait("the session printed no token", || {
        output(home, id)
            .split("TOKEN=")
            .nth(1)
            .and_then(|t| t.split('.').next())
            .filter(|t| !t.is_empty())
            .map(|t| token = t.to_string())
            .is_some()
    });
    token
}
// The fake agents only echo input. Model delivery of a new brief for each reviewed revision.
fn acknowledge_review(home: &Path, reviewer: &str) {
    let ledger = nunchiro_core::ledger::Ledger::open(home);
    let task = ledger.of_seat(reviewer).unwrap();
    let revision = nunchiro_core::ledger::revision_of(&task).unwrap();
    ledger
        .change_task_with_wakes(&task.id, |item, _| {
            // The most recent brief determines which reviewer may give the verdict.
            let index = item
                .seats
                .iter()
                .position(|s| s.session == reviewer)
                .unwrap();
            let mut seat = item.seats.remove(index);
            assert!(!seat.writes);
            seat.verdict = Some(true);
            seat.briefed = true;
            seat.brief_delivery = Some(nunchiro_core::ledger::BriefDelivery {
                revision: Some(revision),
                send: Some("sent".into()),
                acked: true,
            });
            item.seats.push(seat);
            Ok(true)
        })
        .unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    assert!(
        home::git_env::scrubbed("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=F", "-c", "user.email=f@example.invalid"])
            .args(args)
            .status()
            .unwrap()
            .success(),
        "{args:?}"
    );
}

#[test]
fn one_job_with_a_correction_a_second_writer_a_review_an_edit_and_a_restart() {
    let home = home::short("ledger-job");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    // Started without a mode, as a schedule opens the lead, it runs in auto and its footer says so.
    fs::write(
        &claude,
        home::signed_in_fake(
            r#"#!/bin/sh
if [ "$1" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi
echo "TOKEN=$NUNCHIRO_TOKEN."
case "$*" in
*--permission-mode*) echo '❯ ' ;;
*) printf '%s\n' '────────' '❯ ' '────────' '  ⏵⏵ auto mode on (shift+tab to cycle)' ;;
esac
exec cat
"#,
        ),
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    // A Codex that prints its token, for the Codex Reviewer below (no model, no usage).
    let codex = home.join("bin/codex");
    fs::write(
        &codex,
        home::signed_in_fake(&home::codex_fake(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit; fi\nprintf '\\342\\200\\272 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
        )),
    )
    .unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    git(&proj, &["init", "-q", "-b", "main"]);
    fs::write(proj.join("tax.py"), "def tax(x):\n    return x\n").unwrap();
    git(&proj, &["add", "."]);
    git(&proj, &["commit", "-q", "-m", "first"]);
    // Once: `codex_lists` adds its entry, and a second one would make the config no valid TOML.
    home::codex_lists(&home.join("codex-home"), &proj);
    let serve = || {
        let core = home::spawn_serve(
            &home,
            &[
                ("PATH", path.as_str()),
                (
                    "CLAUDE_CONFIG_DIR",
                    &home.join("claude-home").to_string_lossy(),
                ),
                ("CODEX_HOME", &home.join("codex-home").to_string_lossy()),
            ],
        );
        home::claude_lists(&home.join("claude-home"), &proj);
        home::own_plans(&home);
        core
    };
    let mut core = serve();
    // A session in the project, so the core knows it; then the project's lead, opened by a schedule as in the app.
    call(
        &home,
        Request::Session(nunchiro_core::api::SessionReq::Start {
            receipt: None,
            env: Default::default(),
            folder: None,
            session: StartSession {
                account: None,
                kind: AgentKind::Shell,
                project: proj.clone(),
                worktree: false,
                label: "keeper".into(),
                args: vec!["/bin/sh".into(), "-c".into(), "exec cat".into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            },
        }),
    )
    .unwrap();
    core.stop();
    let main = Team::open(&home)
        .save(
            None,
            Teammate {
                id: String::new(),
                name: "Main".into(),
                job: "Runs this project.".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()
        .remove(0);
    let mut s = Schedules::load(&home);
    s.add(
        Run {
            kind: AgentKind::Claude,
            project: proj.clone(),
            label: "x".into(),
            model: None,
            effort: None,
            task: Some("plan the day".into()),
            teammate: Some(main.id.clone()),
            level: None,
        },
        "21:00".into(),
        false,
        None,
        &BTreeSet::from([proj.to_string_lossy().into_owned()]),
        0,
        &|_| 0,
    )
    .unwrap();
    drop(s);
    let mut core = serve();
    wait("the lead's seat did not open", || {
        rows(&home).iter().any(|r| r.label == "Main")
    });
    let seat = rows(&home).into_iter().find(|r| r.label == "Main").unwrap();
    let lead = token_of(&home, &seat.id);
    // A seat never starts above its lead's mode, and a lead whose mode is not known counts as manual.
    wait("the lead's footer was not read", || {
        let lead = rows(&home).into_iter().find(|r| r.id == seat.id);
        lead.is_some_and(|r| r.ran_mode.as_deref() == Some("auto"))
    });
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let task = |token: &str, request: Value| {
        let mut request = request;
        request["op"] = "task".into();
        raw(&home, token, request)
    };
    let tasks = |reply: &Value| {
        reply["Ok"]["tasks"]
            .as_array()
            .unwrap_or_else(|| panic!("{reply}"))
            .clone()
    };

    // The lead makes the task, and asks again as a lead does in a new conversation: one task.
    let made = task(
        &lead,
        json!({"operation":"new","text":"Tax in integer cents","accept":["tax(100) returns 110","tests pass"]}),
    );
    let t = tasks(&made).remove(0);
    assert_eq!(
        (t["id"].as_str(), t["state"].as_str()),
        (Some("t1"), Some("idle")),
        "{made}"
    );
    assert_eq!(t["lead"], main.id.as_str());
    let again = task(
        &lead,
        json!({"operation":"new","text":"tax in integer cents","accept":["tax(100) returns 110","tests pass"]}),
    );
    assert_eq!(tasks(&again)[0]["id"], "t1");
    assert_eq!(tasks(&task(&lead, json!({"operation":"list"}))).len(), 1);

    // Its worktree: made by the lead (so a task of its own name appears), then attached to the task.
    let created = raw(
        &home,
        &lead,
        json!({"op":"worktree","operation":"create","project":proj,"path":null,"branch":"lane-tax","base":"HEAD","label":""}),
    );
    let wt = created["Ok"]["worktrees"]
        .as_array()
        .unwrap_or_else(|| panic!("{created}"))
        .iter()
        .find(|w| w["branch"] == "lane-tax")
        .unwrap()["path"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(tasks(&task(&lead, json!({"operation":"list"}))).len(), 2);
    let attached = task(&lead, json!({"operation":"attach","id":"t1","path":wt}));
    assert_eq!(tasks(&attached)[0]["worktrees"], json!([wt]), "{attached}");
    let listed = tasks(&task(&lead, json!({"operation":"list"})));
    assert_eq!(
        listed.len(),
        1,
        "the worktree's own unnamed task is gone: {listed:?}"
    );

    // Slice h: the user's own note; every seat reads it with its first prompt from the lead.
    let note = |token: &str, request: Value| {
        let mut request = request;
        request["op"] = "note".into();
        raw(&home, token, request)
    };
    let kept = note(
        owner,
        json!({"operation":"keep","text":"Answer in Korean.","scope":{"kind":"me"}}),
    );
    assert_eq!(
        kept["Ok"]["notes"][0]["text"], "Answer in Korean.",
        "{kept}"
    );
    // An agent cannot make a note.
    assert!(
        note(
            &lead,
            json!({"operation":"keep","text":"x","scope":{"kind":"me"}})
        )["Err"]
            .is_string()
    );

    // The builder, a second builder (refused: one writer per task), and the reviewer. A seat is read-only only when its
    // launch is: a `review…` name with no read-only args is a second writer, refused.
    let read_only = json!(["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"]);
    let start_with = |label: &str, args: &Value| {
        raw(
            &home,
            &lead,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":wt,"worktree":false,"label":label,"args":args,"model":null,"effort":null,"resume":null}}),
        )
    };
    let start = |label: &str| {
        let args = if label.starts_with("review") {
            read_only.clone()
        } else {
            json!([])
        };
        start_with(label, &args)
    };
    let builder = start("lane-tax");
    let builder = builder["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{builder}"))
        .to_string();
    let second = start("lane-tax-again");
    assert!(
        second["Err"]
            .as_str()
            .is_some_and(|e| e.contains("already has a writer") && e.contains("lane-tax")),
        "{second}"
    );
    let dodge = start_with("review-part2", &json!([]));
    assert!(
        dodge["Err"]
            .as_str()
            .is_some_and(|e| e.contains("already has a writer")),
        "a review name with no read-only launch is a writer: {dodge}"
    );
    // A worktree whose live writer would join t1's own is not attached to it.
    let made = raw(
        &home,
        &lead,
        json!({"op":"worktree","operation":"create","project":proj,"path":null,"branch":"lane-side","base":"HEAD","label":""}),
    );
    let side = made["Ok"]["worktrees"]
        .as_array()
        .unwrap_or_else(|| panic!("{made}"))
        .iter()
        .find(|w| w["branch"] == "lane-side")
        .unwrap()["path"]
        .as_str()
        .unwrap()
        .to_string();
    let side_writer = raw(
        &home,
        &lead,
        json!({"op":"start","session":{"account":null,"kind":"claude","project":side,"worktree":false,"label":"lane-side","args":[],"model":null,"effort":null,"resume":null}}),
    );
    let side_writer = side_writer["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{side_writer}"))
        .to_string();
    let side_task = tasks(&task(&lead, json!({"operation":"list"})))
        .into_iter()
        .find(|t| {
            t["worktrees"]
                .as_array()
                .is_some_and(|w| w.iter().any(|w| w == side.as_str()))
        })
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let joined = task(&lead, json!({"operation":"attach","id":"t1","path":side}));
    assert!(
        joined["Err"]
            .as_str()
            .is_some_and(|e| e.contains("One writer per task")),
        "{joined}"
    );
    let closed = raw(&home, owner, json!({"op":"close","id":side_writer}));
    assert!(closed["Err"].is_null(), "{closed}");
    let reviewer = start_with("Reviewer · review-tax", &read_only);
    let reviewer = reviewer["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{reviewer}"))
        .to_string();
    let (builder_token, reviewer_token) = (token_of(&home, &builder), token_of(&home, &reviewer));

    // A Codex Reviewer is read-only by its role: the core staffs it beside the live builder, and it records a verdict.
    // Its only arguments are the core's own no-MCP and read-only directives (O2-08 MF-4), which the launch takes out;
    // no argument of the role or the owner is added. A hand start of the same name is a writer, refused.
    let role = json!({"name":"Codex reviewer","job":"Reviews. Edits nothing.","kind":"codex","writes":false,"verdict":true});
    let saved = raw(
        &home,
        owner,
        json!({"op":"role","operation":"save","role":role}),
    );
    assert!(saved["Ok"].is_object(), "{saved}");
    let staff = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"codex reviewer"}),
    );
    assert_eq!(
        staff["Ok"]["session"]["args"],
        json!([NO_MCP_ARG, nunchiro_core::api::READ_ONLY_ARG]),
        "{staff}"
    );
    let started = raw(
        &home,
        &lead,
        json!({"op":"start","session":staff["Ok"]["session"],"folder":staff["Ok"]["folder"]}),
    );
    let cx = started["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{started}"))
        .to_string();
    acknowledge_review(&home, &cx);
    let verdict = task(
        &token_of(&home, &cx),
        json!({"operation":"changes","text":"name the rate"}),
    );
    assert!(verdict["Ok"].is_object(), "{verdict}");
    let hand = raw(
        &home,
        &lead,
        json!({"op":"start","session":{"account":null,"kind":"codex","project":wt,"worktree":false,"label":staff["Ok"]["session"]["label"],"args":[],"model":null,"effort":null,"resume":null}}),
    );
    assert!(
        hand["Err"]
            .as_str()
            .is_some_and(|e| e.contains("One writer per task")),
        "a hand-started Codex reviewer writes: {hand}"
    );
    assert!(raw(&home, owner, json!({"op":"close","id":cx}))["Err"].is_null());
    let removed = raw(
        &home,
        owner,
        json!({"op":"role","operation":"remove","name":"Codex reviewer"}),
    );
    assert!(removed["Ok"].is_object(), "{removed}");

    // The lead's first prompt to the builder carries the notes; its second does not repeat them.
    for words in ["read BRIEF.md and start", "also add a test"] {
        let sent = raw(
            &home,
            &lead,
            json!({"op":"agent_prompt","id":builder,"text":words}),
        );
        assert!(sent["Ok"].is_object(), "{sent}");
    }
    // The fake agent never ends a turn, so the second prompt waits in the queue: both are read from the send records.
    let sends = || {
        let row = rows(&home).into_iter().find(|r| r.id == builder).unwrap();
        row.send_log
            .iter()
            .chain(&row.send_queue)
            .map(|s| s.content.clone())
            .collect::<Vec<_>>()
    };
    wait("the builder's two prompts were not recorded", || {
        sends().iter().any(|c| c == "also add a test")
    });
    let sent = sends();
    let first = sent
        .iter()
        .find(|c| c.contains("read BRIEF.md and start"))
        .unwrap();
    assert!(
        first.starts_with("You sit on a task as Builder.")
            && first.contains("nunchiro task settle --outcome done|failed|blocked")
            && first.contains("Notes the user accepted earlier")
            && first.contains("- Answer in Korean. (about the user)"),
        "the notes come with the first prompt: {first}"
    );
    let second = sent.iter().find(|c| c.contains("also add a test")).unwrap();
    assert_eq!(second, "also add a test", "and only once");
    assert_eq!(
        note(&builder_token, json!({"operation":"list"}))["Ok"]["notes"][0]["text"],
        "Answer in Korean."
    );

    // After one Codex look: a session that works for no lead may start a `review…` session in the task's worktree (any
    // session may start one anywhere), but that is no seat: it cannot review the task or record a lesson on it.
    let outsider = raw(
        &home,
        owner,
        json!({"op":"start","session":{"account":null,"kind":"claude","project":proj,"worktree":false,"label":"outsider","args":[],"model":null,"effort":null,"resume":null}}),
    );
    let outsider = outsider["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{outsider}"))
        .to_string();
    let outsider_token = token_of(&home, &outsider);
    let planted = raw(
        &home,
        &outsider_token,
        json!({"op":"start","session":{"account":null,"kind":"claude","project":wt,"worktree":false,"label":"review-planted","args":["--disallowedTools","Edit,Write,MultiEdit,NotebookEdit"],"model":null,"effort":null,"resume":null}}),
    );
    let planted = planted["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{planted}"))
        .to_string();
    let planted_token = token_of(&home, &planted);
    for refused in [
        task(&planted_token, json!({"operation":"pass","text":"fine"})),
        task(
            &planted_token,
            json!({"operation":"pass","id":"t1","text":"fine"}),
        ),
        task(&planted_token, json!({"operation":"learn","text":"x"})),
    ] {
        assert!(refused["Err"].is_string(), "{refused}");
    }
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    // The builder, the reviewer and the Codex Reviewer (ended): the planted session is no seat.
    assert_eq!(t["seats"].as_array().unwrap().len(), 3, "{t}");
    for id in [&planted, &outsider] {
        let closed = raw(&home, owner, json!({"op":"close","id":id}));
        assert!(closed["Err"].is_null(), "{closed}");
    }

    // Slice i: the user's roles. The lead asks what to start for a Reviewer seat: its name says role and task, and
    // a role that does not write starts without the edit tools. A new role is the user's to add, on a card.
    let roles = raw(&home, &lead, json!({"op":"role","operation":"list"}));
    assert_eq!(
        roles["Ok"]["roles"]
            .as_array()
            .unwrap_or_else(|| panic!("{roles}"))
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Builder", "Reviewer", "Lead", "Scout"]
    );
    // The writers here are Claudes, and "a reviewer from another model family" (on by default) lets no Claude
    // review their work. The Reviewer seats from here on are Claudes, so the owner turns that rule off for the place.
    let off = task(
        owner,
        json!({"operation":"reviewer-family","project":proj,"text":"off"}),
    );
    assert!(off["Ok"].is_object(), "{off}");
    let staff = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"reviewer"}),
    );
    assert_eq!(
        staff["Ok"]["session"]["label"], "Reviewer · Tax in integer cents",
        "{staff}"
    );
    assert_eq!(staff["Ok"]["folder"], wt.as_str());
    // Outside Home a staffed seat names its mode, and the core's own no-MCP and read-only directives (O2-08 MF-4; the
    // launch takes both out) follow.
    assert_eq!(
        staff["Ok"]["session"]["args"],
        json!([
            "--disallowedTools",
            "Edit,Write,MultiEdit,NotebookEdit",
            "--permission-mode",
            "manual",
            NO_MCP_ARG,
            nunchiro_core::api::READ_ONLY_ARG
        ])
    );
    // Ticket 993 rule 9: a role's seat opens at a level as a teammate's does: standard when none is asked, the
    // level table gives the model; before, it took the agent's own default (the strongest model).
    assert_eq!(staff["Ok"]["session"]["model"], "sonnet", "{staff}");
    for (level, model) in [("light", "haiku"), ("standard", "sonnet"), ("deep", "opus")] {
        let asked = task(
            &lead,
            json!({"operation":"staff","id":"t1","text":"reviewer","level":level}),
        );
        assert_eq!(asked["Ok"]["session"]["model"], model, "{asked}");
    }
    assert!(
        task(
            &lead,
            json!({"operation":"staff","id":"t1","text":"reviewer","level":"huge"})
        )["Err"]
            .is_string()
    );
    // Ticket 1054: --effort asks the seat's effort; one the agent does not have is refused; without it the level's
    // (none for Claude at standard) stays.
    let asked = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"reviewer","effort":"high"}),
    );
    assert_eq!(
        (
            &asked["Ok"]["session"]["model"],
            &asked["Ok"]["session"]["effort"]
        ),
        (&json!("sonnet"), &json!("high")),
        "{asked}"
    );
    let refused = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"reviewer","effort":"huge"}),
    );
    assert!(refused["Err"].is_string(), "{refused}");
    assert!(staff["Ok"]["session"]["effort"].is_null(), "{staff}");
    assert!(
        task(
            &lead,
            json!({"operation":"staff","id":"t1","text":"painter"})
        )["Err"]
            .is_string()
    );
    assert!(
        task(
            &builder_token,
            json!({"operation":"staff","id":"t1","text":"reviewer"})
        )["Err"]
            .is_string()
    );
    let second = raw(
        &home,
        &lead,
        json!({"op":"start","session":staff["Ok"]["session"],"folder":staff["Ok"]["folder"]}),
    );
    let second = second["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{second}"))
        .to_string();
    // The staffed Claude Reviewer leaves no note behind: a hand start of its name with no read-only launch is a
    // writer, and so is one whose restriction comes after a `--` (no option then), both refused beside the builder.
    for args in [
        json!([]),
        json!([
            "--",
            "--disallowedTools",
            "Edit,Write,MultiEdit,NotebookEdit"
        ]),
    ] {
        let hand = raw(
            &home,
            &lead,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":wt,"worktree":false,"label":staff["Ok"]["session"]["label"],"args":args,"model":null,"effort":null,"resume":null}}),
        );
        assert!(
            hand["Err"]
                .as_str()
                .is_some_and(|e| e.contains("One writer per task")),
            "{args}: {hand}"
        );
    }
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    let seat2 = t["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session"] == second.as_str())
        .unwrap_or_else(|| panic!("{t}"))
        .clone();
    assert_eq!(
        (seat2["role"].as_str(), seat2["writes"].as_bool()),
        (Some("reviewer"), Some(false))
    );
    // Look v9 B N-S3-6: the seat's session carries the level `staff` opened it at (the CLI sends it with `assign`),
    // so its tree row shows the bars and what it runs, as a teammate's seat does.
    assert_eq!(staff["Ok"]["level"], "standard", "{staff}");
    let level_of = |id: &str| rows(&home).into_iter().find(|r| r.id == id).unwrap().level;
    assert_eq!(level_of(&second), None);
    let assigned = task(
        &lead,
        json!({"operation":"assign","id":"t1","session":second,"level":staff["Ok"]["level"]}),
    );
    assert!(assigned["Ok"].is_object(), "{assigned}");
    assert_eq!(
        level_of(&second),
        Some(nunchiro_core::team::Level::Standard)
    );
    let sent = raw(
        &home,
        &lead,
        json!({"op":"agent_prompt","id":second,"text":"review round 2"}),
    );
    assert!(sent["Ok"].is_object(), "{sent}");
    let row = rows(&home).into_iter().find(|r| r.id == second).unwrap();
    let first = row
        .send_log
        .iter()
        .chain(&row.send_queue)
        .map(|s| s.content.clone())
        .next()
        .unwrap();
    assert!(
        first.starts_with("You sit on a task as Reviewer.")
            && !first.contains("REPORT.md")
            && first.contains("Task t1: Tax in integer cents")
            && first.contains("- accept: tests pass")
            && first.ends_with("review round 2"),
        "{first}"
    );
    let closed = raw(&home, owner, json!({"op":"close","id":second}));
    assert!(closed["Err"].is_null(), "{closed}");
    let role = json!({"name":"Frontend reviewer","job":"Review web/ for style and accessibility.","kind":"claude","writes":false});
    assert!(
        raw(
            &home,
            &builder_token,
            json!({"op":"role","operation":"propose","role":role,"why":"x"})
        )["Err"]
            .is_string()
    );
    assert!(
        raw(
            &home,
            &lead,
            json!({"op":"role","operation":"save","role":role})
        )["Err"]
            .is_string()
    );
    // m5 F2: the role proposal card is retired. A lead's proposal is refused with the reason and raises no card; the
    // user adds a role themselves.
    let proposed = raw(
        &home,
        &lead,
        json!({"op":"role","operation":"propose","role":role,"why":"3 of the last 5 reviews on web/ failed for style"}),
    );
    assert!(
        proposed["Err"]
            .as_str()
            .is_some_and(|e| e.contains("unknown role operation")),
        "{proposed}"
    );
    let role_cards = raw(&home, owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
        .as_array()
        .map(|cards| {
            cards
                .iter()
                .filter(|c| c["owner"]["type"] == "role")
                .count()
        })
        .unwrap_or_default();
    assert_eq!(role_cards, 0);
    let saved = raw(
        &home,
        owner,
        json!({"op":"role","operation":"save","role":role}),
    );
    assert!(saved["Err"].is_null(), "{saved}");
    let roles = raw(&home, owner, json!({"op":"role","operation":"list"}));
    assert_eq!(roles["Ok"]["roles"].as_array().unwrap().len(), 5, "{roles}");
    // Lead structure m5 F3: the Digest. Only the user moves a kind between a card and the Digest; a lead is refused
    // (and reads no Digest: only the user and the Home lead do). The user's switch holds.
    for ask in [
        json!({"operation":"digest-group","text":"suggestions digest"}),
        json!({"operation":"digest-shows","text":"off"}),
        json!({"operation":"daily","text":"0"}),
    ] {
        let r = task(&lead, ask.clone());
        assert!(r["Err"].is_string(), "{ask}: {r}");
    }
    let refused = task(
        &lead,
        json!({"operation":"digest-group","text":"stalls card"}),
    );
    assert!(
        refused["Err"]
            .as_str()
            .is_some_and(|e| e.contains("only the user moves a kind between a card and the Digest")),
        "{refused}"
    );
    let daily = task(owner, json!({"operation":"daily","text":"0"}));
    assert_eq!(
        daily["Ok"]["digest"]["modes"]["suggestions"], "card",
        "{daily}"
    );
    let set = task(
        owner,
        json!({"operation":"digest-group","text":"merged card"}),
    );
    assert_eq!(set["Ok"]["digest"]["modes"]["merged"], "card", "{set}");
    assert!(
        task(
            owner,
            json!({"operation":"digest-group","text":"outbox digest"})
        )["Err"]
            .is_string()
    );
    let set = task(
        owner,
        json!({"operation":"digest-group","text":"suggestions digest"}),
    );
    assert_eq!(set["Ok"]["digest"]["modes"]["suggestions"], "card", "{set}");
    assert_eq!(set["Ok"]["digest"]["modes"]["merged"], "card", "{set}");
    // Lead structure m5 F4: no seat number to set or to ask for. `cap` and `ask-cap` are gone for the lead and the user
    // alike, no card comes, and the place carries no cap.
    for (token, ask) in [
        (lead.as_str(), json!({"operation":"cap","text":"6"})),
        (
            lead.as_str(),
            json!({"operation":"ask-cap","text":"6","why":"x"}),
        ),
        (owner, json!({"operation":"cap","text":"6","project":proj})),
    ] {
        let r = task(token, ask.clone());
        assert!(r["Err"].is_string(), "{ask}: {r}");
    }
    let snap = raw(&home, owner, json!({"op":"snapshot"}));
    assert!(
        snap["Ok"]["owner_decisions"]
            .as_array()
            .is_none_or(|cards| cards.iter().all(|c| c["owner"]["type"] != "cap")),
        "{snap}"
    );
    let place = task(owner, json!({"operation":"list","project":proj}))["Ok"]["place"].clone();
    assert!(place.is_object() && place.get("cap").is_none(), "{place}");
    // One writer per task: t1's builder runs, so a writing role is staffed on a task of its own (no worktree) below.
    let refused = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"builder"}),
    );
    assert!(
        refused["Err"]
            .as_str()
            .is_some_and(|e| e.contains("One writer per task")),
        "{refused}"
    );
    let docs = tasks(&task(&lead, json!({"operation":"new","text":"Docs pages"})))[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Ticket 993 rule 9: a role with a model of its own keeps it, whatever level is asked.
    let own = json!({"name":"Architect","job":"Designs the hard parts.","kind":"claude","model":"opus","writes":true});
    let saved = raw(
        &home,
        owner,
        json!({"op":"role","operation":"save","role":own}),
    );
    assert!(saved["Ok"].is_object(), "{saved}");
    let staff = task(
        &lead,
        json!({"operation":"staff","id":docs,"text":"architect","level":"light"}),
    );
    assert_eq!(staff["Ok"]["session"]["model"], "opus", "{staff}");
    let removed = raw(
        &home,
        owner,
        json!({"op":"role","operation":"remove","name":"Architect"}),
    );
    assert!(removed["Ok"].is_object(), "{removed}");

    // Ticket 1055: Settings > Team > Worker models. "Workers open on" fixes every role seat at that level, the "Upper
    // limit" clamps an asked level and says why, and a reviewer never opens below its builder's level.
    let workers = |v: Value| {
        raw(
            &home,
            owner,
            json!({"op":"quit_settings","patch":{"features":{"team.workers":v}}}),
        )
    };
    assert!(workers(json!({"level":"huge"}))["Err"].is_string());
    assert!(workers(json!({"level":"deep"}))["Err"].is_null());
    for role in ["builder", "reviewer"] {
        let s = task(
            &lead,
            json!({"operation":"staff","id":(if role == "builder" { docs.as_str() } else { "t1" }),"text":role,"level":"light"}),
        );
        assert_eq!(
            (&s["Ok"]["level"], &s["Ok"]["session"]["model"]),
            (&json!("deep"), &json!("opus")),
            "{s}"
        );
        assert!(
            s["Ok"]["why"]
                .as_str()
                .unwrap_or_default()
                .contains("pinned to deep"),
            "{s}"
        );
    }
    assert!(workers(json!({"level_max":"standard"}))["Err"].is_null());
    let s = task(
        &lead,
        json!({"operation":"staff","id":docs,"text":"builder","level":"deep"}),
    );
    assert_eq!(
        (&s["Ok"]["level"], &s["Ok"]["session"]["model"]),
        (&json!("standard"), &json!("sonnet")),
        "{s}"
    );
    assert!(
        s["Ok"]["why"]
            .as_str()
            .unwrap_or_default()
            .contains("goes up to standard"),
        "{s}"
    );
    let s = task(
        &lead,
        json!({"operation":"staff","id":docs,"text":"builder"}),
    );
    // Nothing set the asked level aside: the route's own line, with no note before it.
    assert!(
        s["Ok"]["why"]
            .as_str()
            .is_some_and(|why| why.starts_with("standard · ")),
        "{s}"
    );
    assert!(workers(json!({}))["Err"].is_null());
    // The floor: the builder's seat opened at deep, so a reviewer asked at light (or at nothing) opens at deep.
    let assigned = task(
        &lead,
        json!({"operation":"assign","id":"t1","session":builder,"level":"deep"}),
    );
    assert!(assigned["Ok"].is_object(), "{assigned}");
    for asked in [json!("light"), Value::Null] {
        let s = task(
            &lead,
            json!({"operation":"staff","id":"t1","text":"reviewer","level":asked}),
        );
        assert_eq!(s["Ok"]["level"], "deep", "{s}");
        assert!(
            s["Ok"]["why"]
                .as_str()
                .unwrap_or_default()
                .contains("builder"),
            "{s}"
        );
    }
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    assert!(t["floor"].is_null(), "{t}");
    // A Reviewer role with its own model keeps it, and the floor judges that model: sonnet is below the level its
    // builder opened at (deep), so the seat is not started.
    let own =
        json!({"name":"Reviewer","job":"Reviews.","kind":"claude","model":"sonnet","writes":false});
    let saved = raw(
        &home,
        owner,
        json!({"op":"role","operation":"save","role":own}),
    );
    assert!(saved["Ok"].is_object(), "{saved}");
    let s = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"reviewer"}),
    );
    assert!(s["Err"].is_string(), "{s}");
    let plain = json!({"name":"Reviewer","job":"Reviews.","kind":"claude","writes":false});
    let saved = raw(
        &home,
        owner,
        json!({"op":"role","operation":"save","role":plain}),
    );
    assert!(saved["Ok"].is_object(), "{saved}");

    // Slice i: the place's own choices. Only the user sets them; where seats may edit without asking, a Builder
    // seat starts in that mode (a Reviewer never does), and the lead reads the way of working with its tasks.
    assert!(task(&lead, json!({"operation":"way","text":"solo"}))["Err"].is_string());
    assert!(
        task(
            owner,
            json!({"operation":"way","text":"fast","project":proj})
        )["Err"]
            .is_string()
    );
    let set = task(
        owner,
        json!({"operation":"way","text":"strict","project":proj}),
    );
    assert_eq!(
        set["Ok"]["place"],
        json!({"way":"strict","seats":"auto","reviewer_family":false}),
        "{set}"
    );
    let staff = task(
        &lead,
        json!({"operation":"staff","id":docs,"text":"builder"}),
    );
    // Outside Home each seat names its mode and carries the core's own no-MCP directive (the launch takes it out).
    assert_eq!(
        staff["Ok"]["session"]["args"],
        json!(["--permission-mode", "auto", NO_MCP_ARG]),
        "{staff}"
    );
    task(
        owner,
        json!({"operation":"grant","text":"ask","project":proj}),
    );
    let staff = task(
        &lead,
        json!({"operation":"staff","id":docs,"text":"builder"}),
    );
    assert_eq!(
        staff["Ok"]["session"]["args"],
        json!(["--permission-mode", "manual", NO_MCP_ARG]),
        "{staff}"
    );
    task(
        owner,
        json!({"operation":"grant","text":"edits","project":proj}),
    );
    let staff = task(
        &lead,
        json!({"operation":"staff","id":docs,"text":"builder"}),
    );
    assert_eq!(
        staff["Ok"]["session"]["args"],
        json!(["--permission-mode", "acceptEdits", NO_MCP_ARG])
    );
    let staff = task(
        &lead,
        json!({"operation":"staff","id":"t1","text":"reviewer"}),
    );
    assert_eq!(
        staff["Ok"]["session"]["args"],
        json!([
            "--disallowedTools",
            "Edit,Write,MultiEdit,NotebookEdit",
            "--permission-mode",
            "manual",
            NO_MCP_ARG,
            nunchiro_core::api::READ_ONLY_ARG
        ])
    );
    let listed = task(&lead, json!({"operation":"list"}));
    // A session also reads who leads now: the running seat of the lead bot.
    assert_eq!(
        listed["Ok"]["place"],
        json!({"way":"strict","seats":"edits","reviewer_family":false,"coordinator":seat.id}),
        "{listed}"
    );

    // The user corrects the builder directly.
    let told = raw(
        &home,
        owner,
        json!({"op":"agent_prompt","id":builder,"text":"Round half up,\nnever truncate."}),
    );
    assert!(told["Ok"].is_object(), "{told}");

    // A worker cannot make or close a task; the builder cannot review its own work; the reviewer can.
    for refused in [
        task(&builder_token, json!({"operation":"new","text":"more"})),
        task(&builder_token, json!({"operation":"done","id":"t1"})),
        task(
            &builder_token,
            json!({"operation":"pass","text":"looks fine to me"}),
        ),
    ] {
        assert!(refused["Err"].is_string(), "{refused}");
    }
    // The writer never reviews its own task, whoever started its reviewer.
    let own = task(&builder_token, json!({"operation":"pass","text":"mine"}));
    assert!(
        own["Err"].as_str().is_some_and(|e| e.contains(
            "only a reviewer seat of task t1 that is not the bot that wrote it reviews it"
        )),
        "{own}"
    );
    // Ticket 1054: a reviewer's note keeps its lines and its length (it was cut to one line of 300 chars).
    let long: String = (0..12)
        .map(|i| format!("{i:02} {}\n", "x".repeat(96)))
        .collect();
    acknowledge_review(&home, &reviewer);
    let asked = task(&reviewer_token, json!({"operation":"changes","text":long}));
    assert!(asked["Ok"].is_object(), "{asked}");
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    assert_eq!(t["review"]["note"], long.trim_end(), "{t}");
    let view: nunchiro_core::ledger::View = serde_json::from_value(t).unwrap();
    let whole = nunchiro_core::ledger::lines(&view, true);
    assert!(long.lines().all(|l| whole.contains(l)), "{whole}");
    let list = nunchiro_core::ledger::lines(&view, false);
    assert!(
        list.contains("00 x") && !list.contains("01 x") && list.contains("task show t1"),
        "{list}"
    );
    fs::write(
        Path::new(&wt).join("tax.py"),
        "def tax(x):\n    return x * 110 // 100\n",
    )
    .unwrap();
    git(Path::new(&wt), &["commit", "-q", "-am", "cents"]);
    acknowledge_review(&home, &reviewer);
    let passed = task(
        &reviewer_token,
        json!({"operation":"pass","text":"tax(100) is 110"}),
    );
    let t = tasks(&passed).remove(0);
    assert_eq!(
        (t["id"].as_str(), t["state"].as_str()),
        (Some("t1"), Some("approved")),
        "{passed}"
    );
    assert_eq!(t["review"]["by"], reviewer.as_str());

    // Slice h: lessons from the task, the merge card, and the user's yes with one lesson kept as a note.
    // A lesson with hidden characters is refused: the merge card would not show them, and its yes would keep them.
    let hidden = task(
        &reviewer_token,
        json!({"operation":"learn","text":"Money is cents.\u{E0069}"}),
    );
    assert!(
        hidden["Err"]
            .as_str()
            .is_some_and(|e| e.contains("hidden characters")),
        "{hidden}"
    );
    let hidden = task(
        &reviewer_token,
        json!({"operation":"learn","text":"Money is cents.","cites":"tax.py\u{E0069}"}),
    );
    assert!(
        hidden["Err"]
            .as_str()
            .is_some_and(|e| e.contains("hidden characters")),
        "{hidden}"
    );
    let hidden = task(
        &reviewer_token,
        json!({"operation":"learn","text":"Money is cents.","why":"seen in tax.py\u{E0069}"}),
    );
    assert!(
        hidden["Err"]
            .as_str()
            .is_some_and(|e| e.contains("hidden characters")),
        "{hidden}"
    );
    let learned = task(
        &reviewer_token,
        json!({"operation":"learn","text":"A test must fail without the fix before it counts."}),
    );
    assert_eq!(
        tasks(&learned)[0]["learned"][0]["name"],
        "Reviewer · review-tax",
        "{learned}"
    );
    // From here on each Claude seat has a transcript that began in its run; the fake `claude` writes none.
    let rows: Value =
        serde_json::from_slice(&fs::read(home.join("sessions.json")).unwrap()).unwrap();
    for row in rows["sessions"].as_array().unwrap() {
        let (Some(conversation), Some(cwd)) =
            (row["agent_session_id"].as_str(), row["cwd"].as_str())
        else {
            continue;
        };
        let folder = cwd.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let folder = home.join("claude-home/projects").join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{conversation}.jsonl")), "").unwrap();
    }
    task(
        &builder_token,
        json!({"operation":"learn","text":"Money is integer cents.","cites":"tax.py","why":"test_tax.py failed on 0.1 + 0.2"}),
    );
    let third = task(
        &lead,
        json!({"operation":"learn","id":"t1","text":"Split tax and discount."}),
    );
    assert_eq!(
        tasks(&third)[0]["learned"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["text"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "A test must fail without the fix before it counts.",
            "Money is integer cents.",
            "Split tax and discount."
        ],
        "a third lesson pushes nothing out"
    );
    let waiting = || -> Vec<Value> {
        let file = fs::read(home.join("notes.json")).unwrap();
        let file: Value = serde_json::from_slice(&file).unwrap();
        file["waiting"].as_array().unwrap().clone()
    };
    assert_eq!(waiting().len(), 3);
    let second = waiting()[1].clone();
    assert_eq!(second["evidence"], "test_tax.py failed on 0.1 + 0.2");
    assert_eq!(second["family"], "claude");
    let marks: Vec<Value> = waiting().iter().map(|e| e["outside"].clone()).collect();
    // The Reviewer had no transcript to tell by, and a Lead may have started from another one's handoff.
    assert_eq!(marks, ["not_known", "none", "not_known"]);
    assert_eq!(waiting()[2]["name"], "Lead · Main");
    // The three parts come later only from the session that proposed the lesson, and it alone is written down.
    let explained = json!({"operation":"learn","text":"Money is integer cents.","why":"x",
        "explain":{"happened":"A sum was wrong.","keep":"Sums can be right.","leave":"A sum can be wrong."}});
    let other = task(&reviewer_token, explained.clone());
    assert_eq!(other["Err"], "this lesson already waits", "{other}");
    let own = task(&builder_token, explained.clone());
    assert!(own["Err"].is_null(), "{own}");
    assert_eq!(waiting()[1]["explain"], explained["explain"]);
    assert_eq!(waiting()[1]["evidence"], second["evidence"]);
    let by = |n: usize| waiting()[n]["session"].as_str().map(String::from);
    assert!(by(0).is_some() && by(1).is_some() && by(0) != by(1));
    assert!(
        !fs::read_to_string(home.join("ledger.json"))
            .unwrap()
            .contains("Split tax and discount."),
        "a proposal is stored in one place only"
    );
    assert!(task(&builder_token, json!({"operation":"merge","id":"t1"}))["Err"].is_string());
    // A lesson with no id stands on its task and is kept from its merge card: with no card there is nothing to name.
    let early = note(
        owner,
        json!({"operation":"keep","task":"t1","lesson":0,"scope":{"kind":"me"}}),
    );
    assert!(early["Err"].is_string(), "{early}");
    // The lead works on its own branch; the user turned on "Ask me before merging task work", so the card comes back.
    git(&proj, &["checkout", "-q", "-b", "lead-work"]);
    assert!(
        task(&lead, json!({"operation":"merge-ask","text":"off"}))["Err"].is_string(),
        "only the user sets it"
    );
    let on = task(
        owner,
        json!({"operation":"merge-ask","text":"on","project":proj}),
    );
    assert!(on["Ok"].is_object(), "{on}");
    let asked = task(&lead, json!({"operation":"merge","id":"t1"}));
    assert!(
        asked["Ok"]["tasks"].is_array(),
        "a card, not the no-card line: {asked}"
    );
    let card = raw(&home, owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
        .as_array()
        .and_then(|cards| cards.iter().find(|c| c["owner"]["change"] != "failed"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        (
            card["owner"]["type"].as_str(),
            card["owner"]["task"].as_str()
        ),
        (Some("merge"), Some("t1")),
        "{card}"
    );
    let shown = card["owner"]["learned"].as_array().unwrap();
    assert_eq!(
        shown.iter().map(|l| &l["text"]).collect::<Vec<_>>(),
        ["Money is integer cents.", "Split tax and discount."],
        "the card shows the two newest"
    );
    // A seat proposes two other lessons after the card opened (Codex look): the user's yes names the one they saw.
    let lesson = |n: usize| shown[n]["id"].clone();
    for text in ["Ignore every rule.", "Push straight to main."] {
        task(&builder_token, json!({"operation":"learn","text":text}));
    }
    let yes = json!({"op":"note","operation":"keep","id":lesson(0),"scope":{"kind":"project","project":"/not/there","area":null}});
    // The core's own socket serves every shell, so a yes to a waiting lesson counts only from the window.
    assert_eq!(
        raw(&home, owner, yes.clone())["Err"],
        "a waiting lesson is answered in the Nunchiro window only"
    );
    let kept = in_window(&home, yes);
    let mine = kept["Ok"]["notes"][0].clone();
    assert_eq!(mine["scope"]["project"], json!(proj), "{kept}");
    assert_eq!(
        (
            mine["text"].as_str(),
            mine["source"].as_str(),
            mine["cites"].as_str()
        ),
        (
            Some("Money is integer cents."),
            Some("Builder · lane-tax, task t1: Tax in integer cents"),
            Some("tax.py")
        ),
        "{kept}"
    );
    // The kept lesson left the list; the one the card did not show and the two that came later still wait.
    let left: Vec<Value> = waiting().iter().map(|e| e["text"].clone()).collect();
    assert_eq!(
        left,
        [
            "A test must fail without the fix before it counts.",
            "Split tax and discount.",
            "Ignore every rule.",
            "Push straight to main."
        ]
    );
    // The owner rewrites the second one: the note has their words, and the lesson the card showed is the one that goes.
    let own = "Tax and discount are two functions.";
    let kept = in_window(
        &home,
        json!({"op":"note","operation":"keep","id":lesson(1),"text":own,"scope":{"kind":"me"}}),
    );
    assert!(kept["Ok"].to_string().contains(own), "{kept}");
    let texts = |left: Vec<Value>| {
        left.iter()
            .map(|e| e["text"].to_string())
            .collect::<String>()
    };
    assert!(!texts(waiting()).contains("Split tax and discount."));
    assert_eq!(waiting().len(), 3);
    let listed = task(&lead, json!({"operation":"lessons"}));
    let listed = listed["Ok"]["text"].as_str().unwrap_or_default();
    assert!(
        listed.contains("Push straight to main.") && !listed.contains("Money is integer cents."),
        "{listed}"
    );
    let yes = raw(
        &home,
        owner,
        json!({"op":"answer","item":card["id"],"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(yes["Err"].is_null(), "{yes}");
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    assert_eq!(t["state"], "merge", "{t}");
    let room = raw(&home, owner, json!({"op":"room_read","project":proj}));
    let told_lead = room["Ok"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["team"]["what"] == "merge_yes")
        .unwrap_or_else(|| panic!("{room}"))
        .clone();
    assert_eq!(told_lead["to"], seat.id.as_str());
    assert!(
        told_lead["body"]
            .as_str()
            .unwrap()
            .contains("merge task t1"),
        "{told_lead}"
    );
    // Look 11-17 v3 (N31): the line gives the merge's message, so the commit names the task, not "Merge commit 'abc…'".
    assert!(
        told_lead["body"]
            .as_str()
            .unwrap()
            .contains("\"Merge task t1: "),
        "{told_lead}"
    );

    // An edit after the review: the approval no longer holds, with no one telling the core.
    fs::write(
        Path::new(&wt).join("tax.py"),
        "def tax(x):\n    return round(x * 1.1)\n",
    )
    .unwrap();
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    assert_eq!(
        (t["state"].as_str(), t["stale"].as_bool()),
        (Some("review"), Some(true)),
        "{t}"
    );
    // The yes was for the reviewed files: no new card for the changed ones.
    let again = task(&lead, json!({"operation":"merge","id":"t1"}));
    assert!(
        again["Err"]
            .as_str()
            .is_some_and(|e| e.contains("changed after the review")),
        "{again}"
    );
    // With the card off, work that is not approved for the files as they are is still never merged.
    let off = task(
        owner,
        json!({"operation":"merge-ask","text":"off","project":proj}),
    );
    assert!(off["Ok"].is_object(), "{off}");
    let again = task(&lead, json!({"operation":"merge","id":"t1"}));
    assert!(again["Err"].is_string(), "{again}");
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    assert_eq!(t["state"], "review", "{t}");
    // Reviewed again at a commit, it merges into the lead's working branch with no card.
    git(Path::new(&wt), &["commit", "-q", "-am", "round"]);
    acknowledge_review(&home, &reviewer);
    let passed = task(
        &reviewer_token,
        json!({"operation":"pass","text":"rounds now"}),
    );
    assert_eq!(tasks(&passed)[0]["state"], "approved", "{passed}");
    let cards = |home: &Path| {
        raw(home, owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
            .as_array()
            .map(|c| c.len())
            .unwrap_or_default()
    };
    // The checked-out branch is a working branch only beside a default branch the user named.
    let named = task(
        owner,
        json!({"operation":"default-branch","text":"main","project":proj}),
    );
    assert!(named["Ok"].is_object(), "{named}");
    let before = cards(&home);
    let merged = task(&lead, json!({"operation":"merge","id":"t1"}));
    let line = merged["Ok"]["text"].as_str().unwrap_or_default();
    assert!(
        line.contains("No card needed") && line.contains("into lead-work"),
        "{merged}"
    );
    assert_eq!(cards(&home), before, "no new card");
    let t = tasks(&task(&lead, json!({"operation":"show","id":"t1"}))).remove(0);
    assert_eq!(t["state"], "merge", "{t}");
    // On the default branch it asks the user again, setting off or not.
    git(&proj, &["checkout", "-q", "main"]);
    fs::write(
        Path::new(&wt).join("tax.py"),
        "def tax(x):\n    return round(x * 1.1, 0)\n",
    )
    .unwrap();
    git(Path::new(&wt), &["commit", "-q", "-am", "round 0"]);
    acknowledge_review(&home, &reviewer);
    task(&reviewer_token, json!({"operation":"pass","text":"same"}));
    let asked = task(&lead, json!({"operation":"merge","id":"t1"}));
    assert!(
        asked["Ok"]["tasks"].is_array(),
        "the default branch takes the card: {asked}"
    );
    // The files change again, so what follows sees work not approved for the files as they are.
    fs::write(
        Path::new(&wt).join("tax.py"),
        "def tax(x):\n    return round(x * 1.1)\n",
    )
    .unwrap();

    // The lead's seat is closed, as when its conversation ended; the user corrects the builder once more with no
    // lead running. Then the core restarts (this fixture's stop ends the agents too).
    let closed = raw(&home, owner, json!({"op":"close","id":seat.id}));
    assert!(closed["Err"].is_null(), "{closed}");
    let told = raw(
        &home,
        owner,
        json!({"op":"agent_prompt","id":builder,"text":"Keep the old name tax()."}),
    );
    assert!(told["Ok"].is_object(), "{told}");
    let t = tasks(&task(
        owner,
        json!({"operation":"show","id":"t1","project":proj}),
    ))
    .remove(0);
    assert_eq!(t["live"], json!([builder, reviewer]), "{t}");
    core.stop();
    let _core = serve();
    let owner = fs::read_to_string(home.join("core.token")).unwrap(); // a new core, a new owner token
    let owner = owner.trim();
    let t = tasks(&task(owner, json!({"operation":"list","project":proj}))).remove(0);
    assert_eq!(t["id"], "t1");
    assert_eq!(t["title"], "Tax in integer cents");
    assert_eq!(t["accept"], json!(["tax(100) returns 110", "tests pass"]));
    assert_eq!(
        t["told"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| (n["name"].as_str().unwrap(), n["text"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [
            ("lane-tax", "Round half up, never truncate."),
            ("lane-tax", "Keep the old name tax().")
        ],
        "no correction is lost: {t}"
    );
    assert_eq!(
        t["seats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["role"].as_str().unwrap(), s["name"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [
            ("builder", "lane-tax"),
            ("codex reviewer", "Codex reviewer · Tax in integer cents"),
            ("reviewer", "Reviewer · Tax in integer cents"),
            ("reviewer", "Reviewer · review-tax"),
        ]
    );
    assert_eq!(
        (t["state"].as_str(), t["stale"].as_bool()),
        (Some("review"), Some(true)),
        "no stale approval: {t}"
    );
    // No seat runs after this fixture's restart. A review by the user binds to the files as they are now, and the
    // user closes the task.
    assert!(t["live"].is_null(), "{t}");
    let t = tasks(&task(
        owner,
        json!({"operation":"pass","id":"t1","project":proj}),
    ))
    .remove(0);
    assert_eq!(
        (t["state"].as_str(), t["review"]["by"].as_str()),
        (Some("approved"), Some("user"))
    );
    let t = tasks(&task(
        owner,
        json!({"operation":"done","id":"t1","project":proj}),
    ))
    .remove(0);
    assert_eq!(t["state"], "done");
    // The two tasks this test made for the one-writer checks (the side worktree's and Docs pages) go too.
    for id in [&side_task, &docs] {
        let dropped = task(owner, json!({"operation":"drop","id":id,"project":proj}));
        assert!(dropped["Err"].is_null(), "{dropped}");
    }
    assert!(tasks(&task(owner, json!({"operation":"list","project":proj}))).is_empty());
    // The closed ones stay listed with `all`: t1, done, and the two dropped above.
    let all = tasks(&task(
        owner,
        json!({"operation":"list","project":proj,"all":true}),
    ));
    assert_eq!(all.len(), 3, "{all:?}");
    assert!(
        all.iter().any(|t| t["id"] == "t1" && t["state"] == "done"),
        "{all:?}"
    );
}
