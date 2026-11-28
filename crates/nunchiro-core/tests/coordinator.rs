//! Lead structure stage 1 through a real `serve`: any session becomes its project's coordinator on the user's word and
//! then decides for the place; the user's rules switchboard is the user's alone (the invariant: an agent cannot change the
//! rules, its permissions or the judge), and an edit of `.nunchiro/playbook.toml` made outside Settings takes no effect
//! before the user's yes on a Decisions card.
#[path = "fixtures/home.rs"]
mod home;
use nunchiro_core::{api::*, server::call};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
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
fn output(home: &Path, id: &str) -> String {
    match call(
        home,
        Request::Read {
            id: id.into(),
            after: 0,
        },
    ) {
        Ok(Reply::Output { data, .. }) => String::from_utf8_lossy(&data).into_owned(),
        _ => String::new(),
    }
}

const USER_ONLY: &str = "only the user changes this place's rules";

#[test]
fn any_session_coordinates_on_the_users_word_and_only_the_user_sets_the_rules() {
    let home = home::short("coord");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    let config = home.join("claude-home").to_string_lossy().into_owned();
    let mut core = home::spawn_serve(
        &home,
        &[("PATH", path.as_str()), ("CLAUDE_CONFIG_DIR", &config)],
    );
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let start = |label: &str| {
        let started = raw(
            &home,
            owner,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":proj,"worktree":false,"label":label,"args":[],"model":null,"effort":null,"resume":null}}),
        );
        let id = started["Ok"]["session"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{started}"))
            .to_string();
        let mut token = String::new();
        wait("no token printed", || {
            output(&home, &id)
                .split("TOKEN=")
                .nth(1)
                .and_then(|t| t.split('.').next())
                .filter(|t| !t.is_empty())
                .map(|t| token = t.to_string())
                .is_some()
        });
        (id, token)
    };
    let task = |token: &str, mut ask: Value| {
        ask["op"] = json!("task");
        raw(&home, token, ask)
    };
    let user = |operation: &str, text: &str| {
        task(
            owner,
            json!({"operation":operation,"project":proj,"text":text}),
        )
    };
    let place = || user("list", "")["Ok"]["place"].clone();
    let (alpha, alpha_token) = start("Settings search");
    let (beta, beta_token) = start("Search index");

    // No coordinator: a plain session cannot make a task.
    let no = task(&alpha_token, json!({"operation":"new","text":"search box"}));
    assert!(
        no["Err"]
            .as_str()
            .is_some_and(|e| e.contains("only the coordinator of a place or the user")),
        "{no}"
    );
    // The user's click: alpha coordinates and decides; beta still does not.
    let set = user("coordinator", &alpha);
    assert_eq!(set["Ok"]["place"]["coordinator"], json!(alpha), "{set}");
    let made = task(&alpha_token, json!({"operation":"new","text":"search box"}));
    assert!(made["Ok"]["tasks"][0]["id"].is_string(), "{made}");
    assert!(task(&beta_token, json!({"operation":"new","text":"x"}))["Err"].is_string());
    // A session of another project is refused, and the role moves at once to beta (one per project).
    let elsewhere = user("coordinator", "no-such-session");
    assert!(elsewhere["Err"].is_string(), "{elsewhere}");
    user("coordinator", &beta);
    assert!(task(&alpha_token, json!({"operation":"new","text":"y"}))["Err"].is_string());
    assert!(task(&beta_token, json!({"operation":"new","text":"y"}))["Ok"].is_object());
    // The Undo: alpha again.
    user("coordinator", &alpha);
    assert_eq!(place()["coordinator"], json!(alpha));

    // The invariant: no session, the coordinator included, changes a rule, the coordinator or the judge.
    for (op, text) in [
        ("main-ask", "off"),
        ("coordinator", beta.as_str()),
        ("coordinator", ""),
        ("judge", "true"),
        ("review-paths", "src"),
        ("unattended", "act"),
        ("small-fixes", "off"),
        ("turn-budget", "none"),
        ("playbook-file", ""),
    ] {
        let r = task(&alpha_token, json!({"operation":op,"text":text}));
        assert!(
            r["Err"].as_str().is_some_and(|e| e.contains(USER_ONLY)),
            "{op}: {r}"
        );
    }
    let p = place();
    assert_eq!(
        (&p["coordinator"], &p["ask_main"], &p["judge"]),
        (&json!(alpha), &Value::Null, &Value::Null),
        "nothing changed: {p}"
    );

    // The user's switch writes the playbook file.
    assert_eq!(
        user("main-ask", "off")["Ok"]["place"]["ask_main"],
        json!(false)
    );
    assert_eq!(
        user("turn-budget", "300")["Ok"]["place"]["turn_budget"],
        json!(300)
    );
    let file = proj.join(".nunchiro/playbook.toml");
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("into_main_ask = false") && text.contains("coordinator_turn_budget = 300"),
        "{text}"
    );
    // An edit made on disk (as any agent with file access can): the old rules hold, a card asks the user.
    let cards = || {
        raw(&home, owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter(|c| c["owner"]["type"] == "playbook")
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    fs::write(
        &file,
        text.replace("into_main_ask = false", "into_main_ask = true")
            .replace("small_fixes = true", "small_fixes = false"),
    )
    .unwrap();
    task(&alpha_token, json!({"operation":"list"}));
    assert_eq!(place()["ask_main"], json!(false), "the old rule holds");
    let card = cards();
    assert_eq!(card.len(), 1, "{card:?}");
    assert!(
        card[0]["owner"]["changes"]
            .as_str()
            .is_some_and(|c| c.contains("into_main_ask: false → true") && c.contains("small_fixes")),
        "{card:?}"
    );
    // The agent cannot answer it; the user's yes applies exactly what the card read.
    let own = raw(
        &home,
        &alpha_token,
        json!({"op":"answer","item":card[0]["id"],"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(own["Err"].is_string(), "{own}");
    let yes = raw(
        &home,
        owner,
        json!({"op":"answer","item":card[0]["id"],"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(yes["Err"].is_null(), "{yes}");
    let p = place();
    assert_eq!(
        (&p["ask_main"], &p["small_fixes"]),
        (&Value::Null, &json!(false)),
        "{p}"
    );
    assert!(cards().is_empty());
    // A no keeps the rules and writes the file back from them.
    fs::write(&file, "judge = \"true\"\n").unwrap();
    user("list", "");
    let card = cards();
    assert_eq!(card.len(), 1);
    assert_eq!(place()["judge"], Value::Null);
    let no = raw(
        &home,
        owner,
        json!({"op":"answer","item":card[0]["id"],"answer":{"type":"deny"}}),
    );
    assert!(no["Err"].is_null(), "{no}");
    assert_eq!(place()["judge"], Value::Null);
    assert!(
        !fs::read_to_string(&file)
            .unwrap()
            .contains("judge = \"true\"")
    );
    assert!(cards().is_empty());

    for id in [&alpha, &beta] {
        raw(&home, owner, json!({"op":"close","id":id}));
    }
    core.stop();
    let _ = fs::remove_dir_all(&home);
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

/// "Into main: ask me" off: the review still has to pass, whatever the way (here Build only, with a required review
/// path the task touches), and the core runs the judge on the reviewed files before the no-card merge: a failing judge
/// refuses it, a passing one lets it go.
#[test]
fn into_main_with_no_card_still_needs_the_review_and_the_judge() {
    let home = home::short("coord-judge");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let proj = home.join("proj");
    fs::create_dir_all(proj.join("src")).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    git(&proj, &["init", "-q", "-b", "main"]);
    fs::write(proj.join("src/tax.py"), "x = 1\n").unwrap();
    git(&proj, &["add", "."]);
    git(&proj, &["commit", "-q", "-m", "first"]);
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    let config = home.join("claude-home").to_string_lossy().into_owned();
    let mut core = home::spawn_serve(
        &home,
        &[("PATH", path.as_str()), ("CLAUDE_CONFIG_DIR", &config)],
    );
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let start = |token: &str, project: &Path, label: &str| {
        let started = raw(
            &home,
            token,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":project,"worktree":false,"label":label,"args":[],"model":null,"effort":null,"resume":null}}),
        );
        let id = started["Ok"]["session"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{started}"))
            .to_string();
        let mut token = String::new();
        wait("no token printed", || {
            output(&home, &id)
                .split("TOKEN=")
                .nth(1)
                .and_then(|t| t.split('.').next())
                .filter(|t| !t.is_empty())
                .map(|t| token = t.to_string())
                .is_some()
        });
        (id, token)
    };
    let task = |token: &str, mut ask: Value| {
        ask["op"] = json!("task");
        raw(&home, token, ask)
    };
    let user = |operation: &str, text: &str| {
        let r = task(
            owner,
            json!({"operation":operation,"project":proj,"text":text}),
        );
        assert!(r["Ok"].is_object(), "{operation} {text}: {r}");
    };
    let (coord, coord_token) = start(owner, &proj, "Coordinator");
    user("coordinator", &coord);
    user("way", "solo");
    user("review-paths", "src");
    user("main-ask", "off");
    user("judge", "test -f src/tax.py && exit 4");
    // The coordinator's task and worktree; the work touches the required path and is committed.
    assert!(task(&coord_token, json!({"operation":"new","text":"tax"}))["Ok"].is_object());
    let created = raw(
        &home,
        &coord_token,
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
    let attached = task(
        &coord_token,
        json!({"operation":"attach","id":"t1","path":wt}),
    );
    assert!(attached["Ok"].is_object(), "{attached}");
    let wt = Path::new(&wt);
    fs::write(wt.join("src/tax.py"), "x = 2\n").unwrap();
    git(wt, &["commit", "-q", "-am", "tax"]);
    // No review: refused, though the way is Build only and main asks for no card.
    let merge = || task(&coord_token, json!({"operation":"merge","id":"t1"}));
    let no = merge();
    assert!(
        no["Err"]
            .as_str()
            .is_some_and(|e| e.contains("not approved")),
        "{no}"
    );
    // A reviewer seat passes it.
    let (_, review_token) = start(&coord_token, wt, "review-tax");
    let pass = task(
        &review_token,
        json!({"operation":"pass","id":"t1","text":"fine"}),
    );
    assert!(pass["Ok"].is_object(), "{pass}");
    // The judge fails in the reviewed tree: refused, its output kept; nothing recorded as merged.
    let no = merge();
    assert!(
        no["Err"]
            .as_str()
            .is_some_and(|e| e.contains("the judge") && e.contains("failed (exit 4)")),
        "{no}"
    );
    assert!(home.join("judge/t1.log").exists());
    // The user's judge passes: the no-card line, into main locally (no remote here).
    user("judge", "test -f src/tax.py");
    let yes = merge();
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("No card needed") && t.contains("into main")),
        "{yes}"
    );
    raw(&home, owner, json!({"op":"close","id":coord}));
    core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// A goal run: the coordinator drafts the direction; no seat starts and only the user sets its judge or presses Start;
/// done is refused while the judge fails and taken once it passes. Under "Act, then report" the draft starts at once.
#[test]
fn a_goal_run_waits_for_the_users_start_and_ends_when_its_judge_passes() {
    let home = home::short("coord-goal");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    let config = home.join("claude-home").to_string_lossy().into_owned();
    let mut core = home::spawn_serve(
        &home,
        &[("PATH", path.as_str()), ("CLAUDE_CONFIG_DIR", &config)],
    );
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let started = raw(
        &home,
        owner,
        json!({"op":"start","session":{"account":null,"kind":"claude","project":proj,"worktree":false,"label":"Coordinator","args":[],"model":null,"effort":null,"resume":null}}),
    );
    let coord = started["Ok"]["session"]["id"].as_str().unwrap().to_string();
    let mut token = String::new();
    wait("no token printed", || {
        output(&home, &coord)
            .split("TOKEN=")
            .nth(1)
            .and_then(|t| t.split('.').next())
            .filter(|t| !t.is_empty())
            .map(|t| token = t.to_string())
            .is_some()
    });
    let task = |token: &str, mut ask: Value| {
        ask["op"] = json!("task");
        raw(&home, token, ask)
    };
    let user = |ask: Value| {
        let mut ask = ask;
        ask["project"] = json!(proj);
        task(owner, ask)
    };
    let place = || user(json!({"operation":"list"}))["Ok"]["place"].clone();
    assert!(user(json!({"operation":"coordinator","text":coord}))["Ok"].is_object());
    assert!(user(json!({"operation":"judge","text":"test -f done.flag"}))["Ok"].is_object());

    // The draft waits: nothing staffs a seat before the user's Start.
    let drafted = task(
        &token,
        json!({"operation":"direction","text":"Settings search ships","accept":["every row findable","8 languages"],"due":"07:00"}),
    );
    assert!(
        drafted["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("waits on the user's card")),
        "{drafted}"
    );
    let d = place()["direction"].clone();
    assert_eq!(
        (&d["goal"], &d["done"], &d["stop"], &d["started"]),
        (
            &json!("Settings search ships"),
            &json!(["every row findable", "8 languages"]),
            &json!("07:00"),
            &Value::Null
        ),
        "{d}"
    );
    assert!(task(&token, json!({"operation":"new","text":"box"}))["Ok"].is_object());
    let staff = task(
        &token,
        json!({"operation":"staff","id":"t1","text":"builder"}),
    );
    assert!(
        staff["Err"]
            .as_str()
            .is_some_and(|e| e.contains("waits for the user's Start")),
        "{staff}"
    );
    // The coordinator cannot set the judge, start, drop, or end a run that has not started.
    for op in ["direction-judge", "direction-start", "direction-drop"] {
        let r = task(&token, json!({"operation":op,"text":"true"}));
        assert!(
            r["Err"]
                .as_str()
                .is_some_and(|e| e.contains("only the user")),
            "{op}: {r}"
        );
    }
    assert!(task(&token, json!({"operation":"goal-done"}))["Err"].is_string());
    // The user's Start, with the goal edited on the card.
    let s =
        user(json!({"operation":"direction-start","text":"Settings search ships, keyboard first"}));
    assert!(s["Ok"]["place"]["direction"]["started"].is_u64(), "{s}");
    assert!(
        user(json!({"operation":"direction-start"}))["Err"].is_string(),
        "started once"
    );
    // Done is refused while the judge fails, taken once it passes.
    let no = task(&token, json!({"operation":"goal-done"}));
    assert!(
        no["Err"]
            .as_str()
            .is_some_and(|e| e.contains("the judge") && e.contains("failed")),
        "{no}"
    );
    assert!(place()["direction"]["ended"].is_null());
    fs::write(proj.join("done.flag"), "").unwrap();
    let yes = task(&token, json!({"operation":"goal-done"}));
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("judge passed")),
        "{yes}"
    );
    assert!(place()["direction"]["ended"].is_u64());

    // Act, then report: the draft starts at once and is its report.
    assert!(user(json!({"operation":"unattended","text":"act"}))["Ok"].is_object());
    let act = task(&token, json!({"operation":"direction","text":"Docs pass"}));
    assert!(
        act["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("act, then report")),
        "{act}"
    );
    let d = place()["direction"].clone();
    assert!(d["started"].is_u64() && d["report"] == json!(true), "{d}");
    assert!(user(json!({"operation":"direction-drop"}))["Ok"].is_object());
    assert!(place()["direction"].is_null());

    raw(&home, owner, json!({"op":"close","id":coord}));
    core.stop();
    let _ = fs::remove_dir_all(&home);
}
