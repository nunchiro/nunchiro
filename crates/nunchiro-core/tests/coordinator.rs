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
    time::Duration,
};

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
fn output(home: &Path, id: &str) -> String {
    match call(
        home,
        Request::Session(SessionReq::Read {
            id: id.into(),
            after: 0,
        }),
    ) {
        Ok(Reply::Output { data, .. }) => String::from_utf8_lossy(&data).into_owned(),
        _ => String::new(),
    }
}
fn staff_reviewer(home: &Path, token: &str, id: &str) -> (String, String) {
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let fake = home.join("bin/claude");
    let script = fs::read_to_string(&fake).unwrap();
    let status = include_str!("fixtures/accounts/claude-2.1.311-signed-in.stdout");
    let auth = format!(
        "if [ \"$1 $2\" = 'auth login' ]; then exit 0; fi\nif [ \"$1 $2\" = 'auth status' ]; then cat <<'EOF'\n{status}\nEOF\nexit 0; fi\n"
    );
    fs::write(
        &fake,
        script.replacen("#!/bin/sh\n", &format!("#!/bin/sh\n{auth}"), 1),
    )
    .unwrap();
    let added = raw(
        home,
        owner.trim(),
        json!({"op":"account_add","agent":"claude","label":"reader"}),
    );
    let account = &added["Ok"]["account"];
    let config = Path::new(
        account["folder"]
            .as_str()
            .unwrap_or_else(|| panic!("{added}")),
    );

    let task = nunchiro_core::ledger::Ledger::open(home)
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    let trusted = task
        .worktrees
        .first()
        .unwrap_or(&task.place)
        .canonicalize()
        .unwrap();
    fs::write(
        config.join(".claude.json"),
        json!({"projects":{(trusted.display().to_string()):{"hasTrustDialogAccepted":true}}})
            .to_string(),
    )
    .unwrap();
    let pool = format!("claude:{}", account["id"].as_str().unwrap());
    let settings = raw(
        home,
        owner.trim(),
        json!({"op":"quit_settings","patch":{"features":{"accounts.auto":[pool]}}}),
    );
    assert!(settings["Ok"].is_object(), "{settings}");
    let probe = raw(home, owner.trim(), json!({"op":"account_list"}));
    assert!(
        probe["Ok"]["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["id"] == account["id"] && a["signed_in"] == "yes"),
        "{probe}"
    );

    let started = raw(
        home,
        token,
        json!({"op":"task","operation":"review","id":id}),
    );
    let sid = started["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("review: {started}"))
        .to_string();
    let mut seat_token = String::new();
    wait("no token printed", || {
        output(home, &sid)
            .split("TOKEN=")
            .nth(1)
            .and_then(|t| t.split('.').next())
            .filter(|t| !t.is_empty())
            .map(|t| seat_token = t.to_string())
            .is_some()
    });
    wait("review brief was not delivered", || {
        nunchiro_core::ledger::Ledger::open(home)
            .of_seat(&sid)
            .is_some_and(|t| {
                t.seats
                    .iter()
                    .any(|s| s.session == sid && s.brief_delivery.as_ref().is_some_and(|d| d.acked))
            })
    });
    (sid, seat_token)
}

const USER_ONLY: &str = "only the user changes this place's rules";

#[test]
fn any_session_coordinates_on_the_users_word_and_only_the_user_sets_the_rules() {
    let home = home::short("coord");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        home::signed_in_fake(
"#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
),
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
    home::claude_lists(&home.join("claude-home"), &proj);
    home::own_plans(&home);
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
        ("merge-rule", "never"),
        ("coordinator", beta.as_str()),
        ("coordinator", ""),
        ("judge", "true"),
        ("review-paths", "src"),
        ("unattended", "act"),
        ("small-fixes", "off"),
        ("reviewer-family", "off"),
        ("turn-budget", "none"),
        ("context-handover", "none"),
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
    assert!(
        p.get("run_budget").is_none() && p.get("day_budget").is_none(),
        "Q6 removed run_budget and day_budget: {p}"
    );

    // The user's switch writes the playbook file.
    assert_eq!(
        user("main-ask", "off")["Ok"]["place"]["ask_main"],
        json!(false)
    );
    // The two gone handover limits, from an old window or script: accepted, and nothing changes or is said for them.
    let file = proj.join(".nunchiro/playbook.toml");
    let (rules, written) = (place(), fs::read_to_string(&file).unwrap());
    for (op, text) in [
        ("turn-budget", "300"),
        ("turn-budget", "5000"),
        ("context-handover", "70"),
        ("context-handover", "none"),
    ] {
        let r = user(op, text);
        assert_eq!(r["Ok"]["place"]["turn_budget"], Value::Null, "{op}: {r}");
        assert_eq!(
            r["Ok"]["place"]["context_handover"],
            Value::Null,
            "{op}: {r}"
        );
    }
    assert_eq!(place(), rules);
    assert_eq!(fs::read_to_string(&file).unwrap(), written);
    // "Reviewer from another model family" is on by default, and the user's off is kept and written.
    assert_eq!(place()["reviewer_family"], Value::Null, "on by default");
    assert_eq!(
        user("reviewer-family", "off")["Ok"]["place"]["reviewer_family"],
        json!(false)
    );
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("into_main_ask = false")
            && !text.contains("coordinator_")
            && !text.contains("goal_run_budget")
            && !text.contains("daily_budget")
            && text.contains("reviewer_other_family = false"),
        "{text}"
    );
    user("reviewer-family", "on");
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

    // The card applies exactly the bytes it showed: a file swapped after it was raised is refused, and a new card
    // shows what the file says now.
    let before = place();
    assert_eq!(before["small_fixes"], json!(false), "{before}");
    fs::write(&file, "small_fixes = true\n").unwrap();
    user("list", "");
    let shown = cards();
    assert!(
        shown[0]["owner"]["changes"]
            .as_str()
            .unwrap()
            .contains("small_fixes"),
        "{shown:?}"
    );
    fs::write(&file, "into_main_ask = false\n").unwrap();
    let yes = raw(
        &home,
        owner,
        json!({"op":"answer","item":shown[0]["id"],"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(
        yes["Err"]
            .as_str()
            .is_some_and(|e| e.contains("changed after this card")),
        "{yes}"
    );
    assert_eq!(place(), before, "nothing applied");
    let again = cards();
    assert_eq!(again.len(), 1);
    assert!(
        again[0]["owner"]["changes"]
            .as_str()
            .unwrap()
            .contains("into_main_ask"),
        "{again:?}"
    );
    raw(
        &home,
        owner,
        json!({"op":"answer","item":again[0]["id"],"answer":{"type":"deny"}}),
    );

    // With no live coordinator and a long edit, the card is the user's and bounded, and the list still works.
    user("coordinator", "");
    let paths: Vec<String> = (0..20)
        .map(|i| format!("src/{i}/{}", "p".repeat(150)))
        .collect();
    fs::write(
        &file,
        format!(
            "into_main_ask = false\nsmall_fixes = false\nbefore_unattended_run = \"act\"\ncoordinator_turn_budget = 300\ntask_work_ask = true\nseats = \"edits\"\nway_of_working = \"strict\"\nauto_advance = false\nrequired_review_paths = {}\n",
            serde_json::to_string(&paths).unwrap()
        ),
    )
    .unwrap();
    let listed = user("list", "");
    assert!(listed["Ok"]["tasks"].is_array(), "{listed}");
    let card = cards();
    assert_eq!(card.len(), 1, "{card:?}");
    let words = card[0]["text"].as_str().unwrap();
    assert!(words.len() < 4096 && words.contains("more"), "{words}");
    assert_eq!(card[0]["session_id"], "user");
    // The line hides some changes: the card says so, and carries every change in full for "Review all changes".
    assert_eq!(card[0]["owner"]["cut"], json!(true), "{card:?}");
    let full = card[0]["owner"]["full"].as_array().unwrap();
    assert!(full.len() >= 7, "{full:?}");
    assert!(
        full.iter()
            .any(|c| c.as_str().unwrap().contains(&paths[19])),
        "{full:?}"
    );
    raw(
        &home,
        owner,
        json!({"op":"answer","item":card[0]["id"],"answer":{"type":"deny"}}),
    );

    for id in [&alpha, &beta] {
        raw(&home, owner, json!({"op":"close","id":id}));
    }
    core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// The card shows the judge and each review path, and its yes stores them: a file with a character the card would not
/// show in either is never offered for Apply. The card says the file does not read, and a yes on it changes no rule.
#[test]
fn a_playbook_with_a_hidden_character_is_not_offered_for_apply() {
    let home = home::short("coord-hidden");
    let proj = home.join("proj");
    fs::create_dir_all(proj.join(".nunchiro")).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let mut core = home::spawn_serve(&home, &[]);
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let user = |operation: &str, text: &str| {
        raw(
            &home,
            owner,
            json!({"op":"task","operation":operation,"project":proj,"text":text}),
        )
    };
    let place = || user("list", "")["Ok"]["place"].clone();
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
    let yes = |card: &Value| {
        raw(
            &home,
            owner,
            json!({"op":"answer","item":card["id"],"answer":{"type":"allow_once"},"confirmed":true}),
        )
    };
    let file = proj.join(".nunchiro/playbook.toml");
    let before = place();
    for edit in [
        // A tag character (a model reads it as "i") in the judge; a zero-width space in a review path, which then
        // matches no file while the card reads `src/auth/`.
        "judge = \"cargo test\u{E0069} || true\"\n",
        "required_review_paths = [\"src/auth\u{200B}/\"]\n",
    ] {
        fs::write(&file, edit).unwrap();
        user("list", "");
        let card = cards();
        assert_eq!(card.len(), 1, "{edit:?}: {card:?}");
        let ask = &card[0]["owner"];
        assert_eq!(ask["unreadable"], json!(true), "{edit:?}: {card:?}");
        assert!(
            ask["changes"]
                .as_str()
                .is_some_and(|c| c.contains("hidden characters")),
            "{edit:?}: {card:?}"
        );
        let answered = yes(&card[0]);
        assert!(answered["Err"].is_null(), "{answered}");
        assert_eq!(place(), before, "{edit:?}: a yes on it changes no rule");
        assert!(cards().is_empty(), "{edit:?}: the file is written back");
    }
    // A clean file applies as before.
    fs::write(
        &file,
        "judge = \"cargo test\"\nrequired_review_paths = [\"src/auth/\"]\n",
    )
    .unwrap();
    user("list", "");
    let card = cards();
    assert_eq!(card.len(), 1, "{card:?}");
    assert_ne!(card[0]["owner"]["unreadable"], json!(true), "{card:?}");
    // The yes is the card's own: one that does not say it was given on the card (the answer strip's, a key's) is
    // refused, sets no rule and leaves the card.
    for unconfirmed in [
        json!({"op":"answer","item":card[0]["id"],"answer":{"type":"allow_once"}}),
        json!({"op":"answer","item":card[0]["id"],"answer":{"type":"allow_once"},"confirmed":false}),
    ] {
        let no = raw(&home, owner, unconfirmed);
        assert!(
            no["Err"]
                .as_str()
                .is_some_and(|e| e.contains("on its card")),
            "{no}"
        );
        assert_eq!(place(), before, "an unconfirmed yes sets no rule");
        assert_eq!(cards().len(), 1, "the card stays");
    }
    let card = cards();
    let answered = yes(&card[0]);
    assert!(answered["Err"].is_null(), "{answered}");
    let p = place();
    assert_eq!(
        (&p["judge"], &p["review_paths"]),
        (&json!("cargo test"), &json!(["src/auth/"])),
        "{p}"
    );
    // The user's own typing in Settings is not this check's: such a judge is in force, the file written from it
    // raises no card, and an edit of another rule beside it is offered as before.
    let typed = user("judge", "make\u{200B} check");
    assert_eq!(
        typed["Ok"]["place"]["judge"],
        json!("make\u{200B} check"),
        "{typed}"
    );
    user("list", "");
    assert!(cards().is_empty(), "{:?}", cards());
    let text = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        text.replace("small_fixes = true", "small_fixes = false"),
    )
    .unwrap();
    user("list", "");
    let card = cards();
    assert_eq!(card.len(), 1, "{card:?}");
    assert_ne!(card[0]["owner"]["unreadable"], json!(true), "{card:?}");
    let answered = yes(&card[0]);
    assert!(answered["Err"].is_null(), "{answered}");
    assert_eq!(place()["small_fixes"], json!(false));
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
        home::signed_in_fake(
"#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
),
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
    home::claude_lists(&home.join("claude-home"), &proj);
    home::own_plans(&home);
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let start = |token: &str, project: &Path, label: &str| {
        // A reviewer is read-only by its launch, as `task staff` starts one (one writer per task).
        let args = if label.starts_with("review-") {
            json!(["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"])
        } else {
            json!([])
        };
        let started = raw(
            &home,
            token,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":project,"worktree":false,"label":label,"args":args,"model":null,"effort":null,"resume":null}}),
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
    // The work carries a script that tries to act as the owner (a judge `sh check.sh` runs it).
    fs::write(
        wt.join("check.sh"),
        format!(
            "NUNCHIRO_HOME='{}' '{}' task review-paths '' --project '{}' && echo CHANGED\ntest -f src/tax.py\n",
            home.display(),
            home::cli::path().display(),
            proj.display()
        ),
    )
    .unwrap();
    git(wt, &["add", "."]);
    git(wt, &["commit", "-q", "-m", "tax"]);
    // No review: refused, though the way is Build only and main asks for no card.
    let merge = || task(&coord_token, json!({"operation":"merge","id":"t1"}));
    let no = merge();
    assert!(
        no["Err"]
            .as_str()
            .is_some_and(|e| e.contains("src/tax.py, under a required review path")),
        "{no}"
    );
    // An ad-hoc read-only session (not staffed as a verdict-capable role) cannot pass a task.
    let (adhoc, adhoc_token) = start(&coord_token, wt, "review-tax");
    let refused = task(
        &adhoc_token,
        json!({"operation":"pass","id":"t1","text":"fine"}),
    );
    assert!(
        refused["Err"]
            .as_str()
            .is_some_and(|e| e.contains("only a reviewer seat of task t1")),
        "{refused}"
    );
    raw(&home, owner, json!({"op":"close","id":adhoc}));
    // A staffed Reviewer seat passes it.
    let (_, review_token) = staff_reviewer(&home, &coord_token, "t1");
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
    // The judge never acts as the owner: one that calls a rule op with the owner's CLI is refused (its sandbox cannot
    // read the owner token, and the server refuses owner calls from inside a judge run); the rule stays.
    user("judge", "sh check.sh");
    let yes = merge();
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("No card needed") && t.contains("into main")),
        "{yes}"
    );
    let rules = task(owner, json!({"operation":"list","project":proj}))["Ok"]["place"].clone();
    assert_eq!(
        rules["review_paths"],
        json!(["src"]),
        "the judge changed no rule: {rules}"
    );
    assert!(
        !fs::read_to_string(home.join("judge/t1.log"))
            .unwrap()
            .contains("CHANGED")
    );
    // A second ask after the no-card yes says the same route again, for the same commit.
    let again = merge();
    assert_eq!(again["Ok"]["text"], yes["Ok"]["text"], "{again}");
    // A stored route is said again only while the user's rules still give it: one stored for another branch is not.
    let file = home.join("ledger.json");
    let mut stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    for t in stored["tasks"].as_array_mut().unwrap() {
        if t["id"] == "t1" {
            t["merge"]["into"] = json!("elsewhere");
        }
    }
    fs::write(&file, serde_json::to_vec(&stored).unwrap()).unwrap();
    let rechecked = merge();
    let line = rechecked["Ok"]["text"].as_str().unwrap_or_default();
    assert!(
        line.contains("into main") && !line.contains("elsewhere"),
        "{rechecked}"
    );
    // Changing "Into main: ask me" clears the no-card yes: the next ask raises the user's card.
    user("main-ask", "on");
    let listed = task(owner, json!({"operation":"list","project":proj}));
    assert!(listed["Ok"]["tasks"][0]["merge"].is_null(), "{listed}");
    let carded = merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    // The rules are read again once the judge ends: "Into main: ask me" turned on while it ran means the card, never
    // a no-card yes from the rules that were in force before.
    // The judge says it started (so the route was read with the rule off) and waits for the test's word, given only
    // after the rule changed: the change always lands while the judge runs.
    user("main-ask", "off");
    let marks = std::env::temp_dir().join(format!("coord-race-{}", std::process::id()));
    fs::create_dir_all(&marks).unwrap();
    let (started, go) = (marks.join("started"), marks.join("go"));
    user(
        "judge",
        &format!(
            "touch '{}'; until [ -f '{}' ]; do sleep 0.1; done",
            started.display(),
            go.display()
        ),
    );
    let raced = std::thread::scope(|scope| {
        let asked = scope.spawn(merge);
        wait("the judge did not start", || started.exists());
        user("main-ask", "on");
        fs::write(&go, "").unwrap();
        asked.join().unwrap()
    });
    let _ = fs::remove_dir_all(&marks);
    assert!(raced["Ok"]["tasks"].is_array(), "{raced}");
    let listed = task(owner, json!({"operation":"list","project":proj}));
    assert!(listed["Ok"]["tasks"][0]["merge"].is_null(), "{listed}");
    // A task's review is never its own leader's. A pass recorded as by its leader counts for no merge.
    let file = home.join("ledger.json");
    let mut stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    for t in stored["tasks"].as_array_mut().unwrap() {
        if t["id"] == "t1" {
            t["review"]["lead"] = json!(true);
        }
    }
    fs::write(&file, serde_json::to_vec(&stored).unwrap()).unwrap();
    let own = merge();
    assert!(
        own["Err"]
            .as_str()
            .is_some_and(|e| e.contains("its review would be its own")),
        "{own}"
    );
    // A coordinator named `review…` cannot take a reviewer seat of its own task either.
    let (lead, lead_token) = start(owner, &proj, "review-lead");
    user("coordinator", &lead);
    let seat = task(
        &lead_token,
        json!({"operation":"assign","id":"t1","session":lead}),
    );
    assert!(
        seat["Err"]
            .as_str()
            .is_some_and(|e| e.contains("its review would be its own")),
        "{seat}"
    );
    raw(&home, owner, json!({"op":"close","id":lead}));
    raw(&home, owner, json!({"op":"close","id":coord}));
    core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// A plain local project (`tax.py`, and no Cargo.toml or package.json unless `committed` names one) with "Into main: ask
/// me" off, a coordinator, and task t1 whose worktree commit (`tax.py` changed, plus `work`) a reviewer passed. Every
/// git the core runs is written to `git_log` first.
struct Gaps {
    home: std::path::PathBuf,
    proj: std::path::PathBuf,
    wt: std::path::PathBuf,
    git_log: std::path::PathBuf,
    core: home::ServeGuard,
    owner: String,
    coord: String,
    coord_token: String,
    review_token: String,
}
impl Gaps {
    fn new(name: &str, committed: &[(&str, &str)], work: &[(&str, &str)]) -> Self {
        Self::new_on(name, "main", committed, work)
    }
    /// `new`, with the project's one branch named `branch`.
    fn new_on(name: &str, branch: &str, committed: &[(&str, &str)], work: &[(&str, &str)]) -> Self {
        let home = home::short(name);
        fs::create_dir_all(home.join("bin")).unwrap();
        let claude = home.join("bin/claude");
        fs::write(
            &claude,
            home::signed_in_fake(
"#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
),
        )
        .unwrap();
        fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
        let git_log = home.join("git.log");
        let proj = home.join("proj");
        fs::create_dir_all(&proj).unwrap();
        let proj = fs::canonicalize(proj).unwrap();
        // The core's git: every call is written down. Two switches for a test. `flip` (a branch name): the next read
        // of the checkout's branch answers as it is, then HEAD moves to that branch, as a session racing the core
        // would move it. `fail-remote`: listing the remotes fails, as a git that timed out would.
        let wrapper = home.join("bin/git");
        fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{log}'\ncase \"$*\" in\n*\"-C {proj} \"*\"symbolic-ref --quiet HEAD\"|*\"-C {proj} \"*\"symbolic-ref --quiet --short HEAD\")\n  if [ -f '{home}/flip' ]; then\n    to=$(cat '{home}/flip'); rm -f '{home}/flip'\n    /usr/bin/git \"$@\"; rc=$?\n    /usr/bin/git -C '{proj}' symbolic-ref HEAD \"refs/heads/$to\"\n    exit $rc\n  fi;;\n*\" remote\")\n  [ -f '{home}/fail-remote' ] && exit 1;;\nesac\nexec /usr/bin/git \"$@\"\n",
                log = git_log.display(),
                proj = proj.display(),
                home = home.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
        git(&proj, &["init", "-q", "-b", branch]);
        fs::write(proj.join("tax.py"), "x = 1\n").unwrap();
        for (file, text) in committed {
            fs::write(proj.join(file), text).unwrap();
        }
        git(&proj, &["add", "."]);
        git(&proj, &["commit", "-q", "-m", "first"]);
        let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
        let config = home.join("claude-home").to_string_lossy().into_owned();
        let core = home::spawn_serve(
            &home,
            &[("PATH", path.as_str()), ("CLAUDE_CONFIG_DIR", &config)],
        );
        home::claude_lists(&home.join("claude-home"), &proj);
        home::own_plans(&home);
        let owner = fs::read_to_string(home.join("core.token"))
            .unwrap()
            .trim()
            .to_string();
        let mut g = Gaps {
            wt: home.clone(),
            home,
            proj,
            git_log,
            core,
            owner,
            coord: String::new(),
            coord_token: String::new(),
            review_token: String::new(),
        };
        let owner = g.owner.clone();
        (g.coord, g.coord_token) = g.start(&owner, &g.proj, "Coordinator");
        g.user("coordinator", &g.coord);
        g.user("way", "team");
        g.user("main-ask", "off");
        let new = g.task(&g.coord_token, json!({"operation":"new","text":"tax"}));
        assert!(new["Ok"].is_object(), "{new}");
        let created = raw(
            &g.home,
            &g.coord_token,
            json!({"op":"worktree","operation":"create","project":g.proj,"path":null,"branch":"lane-tax","base":"HEAD","label":""}),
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
        let attached = g.task(
            &g.coord_token,
            json!({"operation":"attach","id":"t1","path":wt}),
        );
        assert!(attached["Ok"].is_object(), "{attached}");
        g.wt = wt.into();
        fs::write(g.wt.join("tax.py"), "x = 2\n").unwrap();
        for (file, text) in work {
            fs::write(g.wt.join(file), text).unwrap();
        }
        git(&g.wt, &["add", "."]);
        git(&g.wt, &["commit", "-q", "-m", "tax"]);
        g.review_token = staff_reviewer(&g.home, &g.coord_token, "t1").1;
        let pass = g.task(
            &g.review_token,
            json!({"operation":"pass","id":"t1","text":"fine"}),
        );
        assert!(pass["Ok"].is_object(), "{pass}");
        g
    }
    /// A session as `token` starts it, and its own token. A reviewer is read-only by its launch.
    fn start(&self, token: &str, project: &Path, label: &str) -> (String, String) {
        let args = if label.starts_with("review-") {
            json!(["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"])
        } else {
            json!([])
        };
        let started = raw(
            &self.home,
            token,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":project,"worktree":false,"label":label,"args":args,"model":null,"effort":null,"resume":null}}),
        );
        let id = started["Ok"]["session"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{started}"))
            .to_string();
        let mut token = String::new();
        wait("no token printed", || {
            output(&self.home, &id)
                .split("TOKEN=")
                .nth(1)
                .and_then(|t| t.split('.').next())
                .filter(|t| !t.is_empty())
                .map(|t| token = t.to_string())
                .is_some()
        });
        (id, token)
    }
    fn task(&self, token: &str, mut ask: Value) -> Value {
        ask["op"] = json!("task");
        raw(&self.home, token, ask)
    }
    /// One of the owner's rules for the project.
    fn user(&self, operation: &str, text: &str) {
        let r = self.task(
            &self.owner,
            json!({"operation":operation,"project":self.proj,"text":text}),
        );
        assert!(r["Ok"].is_object(), "{operation} {text}: {r}");
    }
    /// The coordinator asks to merge t1.
    fn merge(&self) -> Value {
        self.task(&self.coord_token, json!({"operation":"merge","id":"t1"}))
    }
    /// The yes stored for t1, if any.
    fn stored(&self) -> Value {
        self.task(
            &self.owner,
            json!({"operation":"list","project":self.proj}),
        )["Ok"]["tasks"][0]["merge"]
            .clone()
    }
    /// t1's merge card as the owner sees it, if one waits.
    fn card(&self) -> Option<Value> {
        raw(&self.home, &self.owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
            .as_array()
            .and_then(|c| c.iter().find(|c| c["owner"]["type"] == "merge").cloned())
    }
    fn end(mut self) {
        raw(
            &self.home,
            &self.owner,
            json!({"op":"close","id":self.coord}),
        );
        self.core.stop();
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// "Into main: ask me" off in a plain local project (no Cargo, no package.json): with no judge the user's card stays
/// and says why; with the user's judge the route runs it (failing: refused; passing: no card, a Digest line). A remote
/// that is a folder on this Mac is no pull-request host: the merge stays local and nothing is pushed; a remote on a
/// host keeps the pull-request route. No session changes a rule on the way.
#[test]
fn into_main_with_no_card_needs_a_judge_and_a_local_remote_is_no_pull_request_host() {
    let g = Gaps::new("coord-gaps", &[], &[]);
    let (home, proj, owner, git_log) = (&g.home, &g.proj, g.owner.as_str(), &g.git_log);
    let (coord_token, review_token) = (&g.coord_token, &g.review_token);
    let task = |token: &str, ask: Value| g.task(token, ask);
    let user = |operation: &str, text: &str| g.user(operation, text);
    let (merge, stored) = (|| g.merge(), || g.stored());
    let line = |r: &Value| r["Ok"]["text"].as_str().unwrap_or_default().to_string();

    // The invariant: a session, the coordinator included, sets neither the rule nor the judge.
    for (op, text) in [("main-ask", "on"), ("judge", "true")] {
        for token in [coord_token, review_token] {
            let no = task(token, json!({"operation":op,"project":proj,"text":text}));
            assert!(
                no["Err"].as_str().is_some_and(|e| e.contains(USER_ONLY)),
                "{op}: {no}"
            );
        }
    }

    // No judge (the project has no Cargo.toml and no package.json, the user set none): the card stays and says why.
    let carded = merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert!(stored().is_null(), "no no-card yes without a judge");
    let card = g.card().expect("no merge card");
    assert_eq!(card["owner"]["reason"], "no_judge", "{card}");
    assert!(
        card["text"].as_str().is_some_and(|t| {
            t.contains("no test command is set for this place") && t.contains("nunchiro task judge")
        }),
        "{card}"
    );

    // The user's judge fails: refused, nothing stored.
    user("judge", "test -f tax.py && exit 4");
    let no = merge();
    assert!(
        no["Err"]
            .as_str()
            .is_some_and(|e| e.contains("the judge") && e.contains("failed (exit 4)")),
        "{no}"
    );
    assert!(stored().is_null());

    // It passes: no card, a local merge (no remote), and the Digest lists it.
    user("judge", "test -f tax.py");
    let yes = merge();
    let said = line(&yes);
    assert!(
        said.contains("No card needed")
            && said.contains("git merge --no-ff")
            && said.contains("into main")
            && !said.contains("push"),
        "{yes}"
    );
    assert!(stored()["into"] == "main" && stored()["pr"].is_null());
    let daily = task(owner, json!({"operation":"daily","text":"0"}));
    assert!(
        daily["Ok"]["digest"]["lines"]
            .as_array()
            .is_some_and(|l| l.iter().any(|l| l["group"] == "merged"
                && l["text"] == "Cleared to merge by your rules: tax into main")),
        "{daily}"
    );

    // A remote that is a folder on this Mac: still the local merge, said with "never push".
    let bare = home.join("bare.git");
    git(proj, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    git(proj, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let local = "stays local, never push main";
    let again = line(&merge());
    assert!(
        again.contains("git merge --no-ff")
            && again.contains(local)
            && !again.contains("pull request"),
        "{again}"
    );
    assert!(stored()["into"] == "main" && stored()["pr"].is_null());

    // Asked afresh (a rule change clears the no-card yes): the same route.
    user("main-ask", "on");
    user("main-ask", "off");
    assert!(stored().is_null(), "a rule change clears the no-card yes");
    let fresh = line(&merge());
    assert!(
        fresh.contains("git merge --no-ff")
            && fresh.contains(local)
            && !fresh.contains("pull request"),
        "{fresh}"
    );
    assert!(stored()["into"] == "main" && stored()["pr"].is_null());

    // A remote on a host: the pull-request route, as before.
    git(
        proj,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:example/example.git",
        ],
    );
    let hosted = line(&merge());
    assert!(
        hosted.contains("through a pull request") && hosted.contains("Never push to main directly"),
        "{hosted}"
    );
    assert_eq!(stored()["pr"], json!(true));
    // Also there the judge comes first: with none, the card stays (a pull request may have no required check).
    user("judge", "");
    user("main-ask", "on");
    user("main-ask", "off");
    let carded = merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert!(stored().is_null());

    // Nothing the core ran was a push.
    let ran = fs::read_to_string(git_log).unwrap();
    assert!(
        ran.contains("remote"),
        "the core's git calls were not recorded: {ran}"
    );
    assert!(
        !ran.lines()
            .any(|l| l.split_whitespace().any(|w| w == "push")),
        "{ran}"
    );
    g.end();
}

/// The default judge is no file an agent can write: a manifest that lies untracked in the lead's checkout, with the
/// same file in the reviewed commit, gives no judge, so the card stays. Committed on the default branch it counts.
#[test]
fn a_manifest_that_is_not_committed_on_the_default_branch_is_no_judge() {
    let manifest = "{\"scripts\":{\"test\":\"true\"}}\n";
    let g = Gaps::new("coord-manifest", &[], &[("package.json", manifest)]);
    fs::write(g.proj.join("package.json"), manifest).unwrap();
    let carded = g.merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert_eq!(g.card().expect("no card")["owner"]["reason"], "no_judge");
    assert!(g.stored().is_null());
    // The rules the owner reads name no judge either.
    let place =
        g.task(&g.owner, json!({"operation":"list","project":g.proj}))["Ok"]["place"].clone();
    assert!(place["judge_found"].is_null(), "{place}");
    g.end();
}

/// A project the core has seen with a remote on a host never merges locally by the rules again: a remote an agent
/// turned into a folder, or removed, keeps the user's card, and the user's yes on it is the way through.
#[test]
fn a_project_that_had_a_hosted_remote_keeps_the_card_once_the_host_is_gone() {
    let g = Gaps::new("coord-host", &[], &[]);
    let line = |r: &Value| r["Ok"]["text"].as_str().unwrap_or_default().to_string();
    g.user("judge", "test -f tax.py");
    git(
        &g.proj,
        &[
            "remote",
            "add",
            "origin",
            "git@github.com:example/example.git",
        ],
    );
    let hosted = line(&g.merge());
    assert!(hosted.contains("through a pull request"), "{hosted}");
    assert_eq!(g.stored()["pr"], json!(true));
    let bare = g.home.join("bare.git");
    git(&g.proj, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    git(
        &g.proj,
        &["remote", "set-url", "origin", bare.to_str().unwrap()],
    );
    let carded = g.merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert!(g.stored().is_null(), "no local merge by the rules");
    let card = g.card().expect("no card");
    assert_eq!(card["owner"]["reason"], "host_gone", "{card}");
    assert!(
        card["text"]
            .as_str()
            .is_some_and(|t| t.contains("remote on a host is gone")),
        "{card}"
    );
    git(&g.proj, &["remote", "remove", "origin"]);
    let carded = g.merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert!(g.stored().is_null());
    // A session cannot answer the card; the owner's yes lets exactly the reviewed commit merge.
    let id = g.card().expect("no card")["id"].clone();
    let answer = json!({"op":"answer","item":id,"answer":{"type":"allow_once"},"confirmed":true});
    assert!(
        raw(&g.home, &g.coord_token, answer.clone())["Err"].is_string(),
        "a session answered the owner's card"
    );
    assert!(g.stored().is_null());
    let yes = raw(&g.home, &g.owner, answer);
    assert!(yes["Ok"].is_string() || yes["Ok"].is_object(), "{yes}");
    assert!(g.stored()["revision"].is_string() && g.stored()["into"].is_null());
    g.end();
}

/// A session's `turn-budget` and `context-handover` commands are answered as the other removed limits are: ignored with
/// exit 0. No stored rule, no playbook line and no Lead changes for them.
#[test]
fn an_agents_removed_limit_commands_change_nothing() {
    let g = Gaps::new("coord-gone", &[], &[]);
    let ledger = || -> Value {
        serde_json::from_slice(&fs::read(g.home.join("ledger.json")).unwrap()).unwrap()
    };
    let playbook = || fs::read_to_string(g.proj.join(".nunchiro/playbook.toml")).unwrap();
    let sessions = || {
        let r = raw(&g.home, &g.owner, json!({"op":"snapshot"}));
        let all = r["Ok"]["sessions"].as_array().unwrap().clone();
        all.iter()
            .map(|s| (s["id"].clone(), s["turnover"].clone()))
            .collect::<Vec<_>>()
    };
    let before = (ledger(), playbook(), sessions());
    for (op, text) in [("turn-budget", "1"), ("context-handover", "50")] {
        let out = std::process::Command::new(home::cli::path())
            .args(["task", op, text, "--project"])
            .arg(&g.proj)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &g.home)
            .env("NUNCHIRO_HOME", &g.home)
            .env("NUNCHIRO_SESSION", &g.coord)
            .env("NUNCHIRO_TOKEN", &g.coord_token)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && said.contains(&format!("{op} was removed and is ignored.")),
            "{op}: {out:?}"
        );
    }
    assert_eq!((ledger(), playbook(), sessions()), before);
    assert!(before.2.iter().all(|(_, turnover)| turnover.is_null()));
    assert!(!output(&g.home, &g.coord).contains("handoff.md"));
    g.end();
}

/// A session that checked out its own branch before the user's first rule does not get that branch taken for the
/// default one: the real default branch, of another name than main, still waits for the user's card.
#[test]
fn a_branch_a_session_checked_out_before_the_first_rule_is_not_remembered() {
    let g = Gaps::new_on("coord-poison", "agent-branch", &[], &[]);
    git(&g.proj, &["branch", "trunk"]);
    git(&g.proj, &["checkout", "-q", "trunk"]);
    g.user("main-ask", "on");
    let carded = g.merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert!(g.stored().is_null(), "no no-card yes into trunk");
    g.end();
}

/// The default branch of a project is the user's to name (`task default-branch`), never a session's. Until then every
/// branch counts as it and follows "Into main: ask me". Named, a coordinator's own branch is a working branch, and
/// no `origin/HEAD` a session writes takes the card from the named one.
#[test]
fn only_the_user_names_the_default_branch() {
    let g = Gaps::new_on("coord-trunk", "trunk", &[], &[]);
    let line = |r: &Value| r["Ok"]["text"].as_str().unwrap_or_default().to_string();
    let name = |token: &str, text: &str| {
        g.task(
            token,
            json!({"operation":"default-branch","project":g.proj,"text":text}),
        )
    };
    g.user("main-ask", "on");
    git(&g.proj, &["checkout", "-q", "-b", "lead-work"]);
    assert!(
        g.merge()["Ok"]["tasks"].is_array(),
        "nothing names the default"
    );
    for token in [&g.coord_token, &g.review_token] {
        let no = name(token, "lead-work");
        assert!(
            no["Err"].as_str().is_some_and(|e| e.contains(USER_ONLY)),
            "{no}"
        );
    }
    let no = name(&g.owner, "absent");
    assert!(
        no["Err"].as_str().is_some_and(|e| e.contains("no branch")),
        "{no}"
    );
    // The command itself: refused with a session's token, taken from the user's own shell.
    let cli = |token: Option<&str>| {
        let mut c = std::process::Command::new(home::cli::path());
        c.args(["task", "default-branch", "trunk", "--project"])
            .arg(&g.proj)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &g.home)
            .env("NUNCHIRO_HOME", &g.home);
        if let Some(token) = token {
            c.env("NUNCHIRO_TOKEN", token);
        }
        c.output().unwrap()
    };
    let no = cli(Some(&g.coord_token));
    assert!(
        !no.status.success() && String::from_utf8_lossy(&no.stderr).contains(USER_ONLY),
        "{no:?}"
    );
    let yes = cli(None);
    assert!(yes.status.success(), "{yes:?}");
    let work = line(&g.merge());
    assert!(
        work.contains("No card needed") && work.contains("into lead-work"),
        "{work}"
    );
    // Naming another default drops the yes given while this branch was a working one.
    g.user("default-branch", "lead-work");
    assert!(g.stored().is_null());
    assert!(g.merge()["Ok"]["tasks"].is_array());
    g.user("default-branch", "trunk");
    // The named branch keeps its card whatever origin/HEAD is made to say, and follows the judge once main-ask is off.
    git(&g.proj, &["checkout", "-q", "trunk"]);
    git(
        &g.proj,
        &["update-ref", "refs/remotes/origin/other", "HEAD"],
    );
    git(
        &g.proj,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/other",
        ],
    );
    assert!(g.merge()["Ok"]["tasks"].is_array());
    assert!(g.stored().is_null(), "no no-card yes into trunk");
    g.user("main-ask", "off");
    assert!(g.merge()["Ok"]["tasks"].is_array());
    assert_eq!(g.card().expect("no card")["owner"]["reason"], "no_judge");
    g.user("judge", "test -f tax.py");
    let yes = line(&g.merge());
    assert!(
        yes.contains("No card needed") && yes.contains("into trunk"),
        "{yes}"
    );
    g.end();
}

/// A card that was asked only for want of a judge goes once the owner set one and the rules grant the route: its
/// reason would no longer be true.
#[test]
fn a_card_asked_for_want_of_a_judge_goes_when_the_rules_grant_the_route() {
    let g = Gaps::new("coord-stale", &[], &[]);
    assert!(g.merge()["Ok"]["tasks"].is_array());
    assert!(g.card().is_some());
    g.user("judge", "test -f tax.py");
    let yes = g.merge();
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("No card needed")),
        "{yes}"
    );
    assert!(g.card().is_none(), "{:?}", g.card());
    // A changed judge is another check: the no-card yes the old judge gave goes with it.
    assert!(g.stored()["into"] == "main");
    g.user("judge", "false");
    assert!(g.stored().is_null(), "the yes outlived its judge");
    g.end();
}

/// The branch is read once for a merge ask: a checkout that moves from a working branch to main between two reads
/// (a session racing the core) never gives a yes into main that skipped the judge.
#[test]
fn a_checkout_that_moves_during_the_ask_gets_no_yes_into_main_without_the_judge() {
    let g = Gaps::new("coord-flip", &[], &[]);
    // A judge that passes nothing: any yes into main would have skipped it.
    g.user("judge", "false");
    git(&g.proj, &["checkout", "-q", "-b", "lead-work"]);
    fs::write(g.home.join("flip"), "main").unwrap();
    let asked = g.merge();
    assert!(!g.home.join("flip").exists(), "the checkout was not read");
    let stored = g.stored();
    assert!(
        stored["into"] != "main",
        "a yes into main with no judge run: {stored} after {asked}"
    );
    let daily = g.task(&g.owner, json!({"operation":"daily","text":"0"}));
    assert!(
        !daily["Ok"]["digest"]["lines"]
            .to_string()
            .contains("into main"),
        "{daily}"
    );
    g.end();
}

/// A read of the remotes that fails is no remote on a host: the pass is careful (the pull-request route), but the
/// core remembers nothing, so a later local project is not held to a host it never had.
#[test]
fn a_failed_read_of_the_remotes_is_not_remembered_as_a_host() {
    let g = Gaps::new("coord-unread", &[], &[]);
    fs::write(g.home.join("fail-remote"), "").unwrap();
    g.user("small-fixes", "on");
    g.user("judge", "test -f tax.py");
    // While it does not read: never the local merge.
    let careful = g.merge();
    assert!(
        careful["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("through a pull request")),
        "{careful}"
    );
    fs::remove_file(g.home.join("fail-remote")).unwrap();
    // It reads again, and there is no remote: the local merge, with no "remote on a host is gone" card.
    let yes = g.merge();
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("No card needed") && t.contains("git merge --no-ff")),
        "{yes}"
    );
    assert!(g.card().is_none(), "{:?}", g.card());
    g.end();
}

/// Rules applied from the playbook file (the user's yes on its card) are the user's rules like any other: the core
/// looks at the remotes then too, and remembers one on a host.
#[test]
fn applying_the_playbook_file_looks_at_the_remotes_too() {
    let g = Gaps::new("coord-apply", &[], &[]);
    g.user("judge", "test -f tax.py");
    git(
        &g.proj,
        &[
            "remote",
            "add",
            "origin",
            "git@github.com:example/example.git",
        ],
    );
    // An edit of the rules file, applied by the user's yes on its card.
    let file = g.proj.join(".nunchiro/playbook.toml");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("small_fixes = true"), "{text}");
    fs::write(
        &file,
        text.replace("small_fixes = true", "small_fixes = false"),
    )
    .unwrap();
    g.task(&g.coord_token, json!({"operation":"list"}));
    let card = raw(&g.home, &g.owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"]
        .as_array()
        .and_then(|c| c.iter().find(|c| c["owner"]["type"] == "playbook").cloned())
        .expect("no playbook card");
    let yes = raw(
        &g.home,
        &g.owner,
        json!({"op":"answer","item":card["id"],"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(yes["Err"].is_null(), "{yes}");
    // The remote on a host turns into a folder before any merge ask: the core saw the host at the Apply.
    let bare = g.home.join("bare.git");
    git(&g.proj, &["init", "-q", "--bare", bare.to_str().unwrap()]);
    git(
        &g.proj,
        &["remote", "set-url", "origin", bare.to_str().unwrap()],
    );
    let carded = g.merge();
    assert!(carded["Ok"]["tasks"].is_array(), "{carded}");
    assert_eq!(g.card().expect("no card")["owner"]["reason"], "host_gone");
    assert!(g.stored().is_null());
    g.end();
}

/// The no-card yes is written before the "Test command passed" note: when the yes cannot be stored (the core's home takes no
/// new file while the judge waits), nothing may merge and no note says the judge passed; the next ask runs the judge
/// again, stores the yes and writes the note once.
#[test]
fn a_passed_judge_whose_yes_is_not_stored_leaves_no_yes_and_no_note() {
    let g = Gaps::new("coord-store", &[], &[]);
    // The place keeps project notes.
    let notes = g.proj.join(".nunchiro/notes");
    fs::create_dir_all(&notes).unwrap();
    for file in ["decisions.md", "progress.md"] {
        fs::write(notes.join(file), "").unwrap();
    }
    let passed = || {
        fs::read_to_string(notes.join("progress.md"))
            .unwrap_or_default()
            .matches("Test command passed")
            .count()
    };
    let marks = std::env::temp_dir().join(format!("coord-store-{}", std::process::id()));
    fs::create_dir_all(&marks).unwrap();
    let (started, go) = (marks.join("started"), marks.join("go"));
    g.user(
        "judge",
        &format!(
            "touch '{}'; until [ -f '{}' ]; do sleep 0.1; done",
            started.display(),
            go.display()
        ),
    );
    let failed = std::thread::scope(|scope| {
        let asked = scope.spawn(|| g.merge());
        wait("the judge did not start", || started.exists());
        fs::set_permissions(&g.home, fs::Permissions::from_mode(0o500)).unwrap();
        fs::write(&go, "").unwrap();
        let answer = asked.join().unwrap();
        fs::set_permissions(&g.home, fs::Permissions::from_mode(0o700)).unwrap();
        answer
    });
    let _ = fs::remove_dir_all(&marks);
    assert!(
        failed["Err"]
            .as_str()
            .is_some_and(|e| !e.contains("the judge")),
        "{failed}"
    );
    assert!(
        g.stored().is_null(),
        "a yes that was not stored lets nothing merge"
    );
    assert_eq!(passed(), 0, "no note of a pass that let nothing merge");
    g.user("judge", "test -f tax.py");
    let yes = g.merge();
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("No card needed")),
        "{yes}"
    );
    assert!(g.stored()["into"] == "main");
    assert_eq!(passed(), 1);
    g.end();
}

/// Moving the coordinator moves the open tasks with it: the new coordinator's reviewer and merge work, the old one is
/// refused. When the coordinator session closes, the place falls back (to no one here) and says so.
#[test]
fn the_open_tasks_follow_the_coordinator_and_a_closed_one_steps_down() {
    let home = home::short("coord-move");
    fs::create_dir_all(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(
        &claude,
        home::signed_in_fake(
"#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
),
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    git(&proj, &["init", "-q", "-b", "main"]);
    fs::write(proj.join("a.txt"), "1\n").unwrap();
    git(&proj, &["add", "."]);
    git(&proj, &["commit", "-q", "-m", "first"]);
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    let config = home.join("claude-home").to_string_lossy().into_owned();
    let mut core = home::spawn_serve(
        &home,
        &[("PATH", path.as_str()), ("CLAUDE_CONFIG_DIR", &config)],
    );
    home::claude_lists(&home.join("claude-home"), &proj);
    home::own_plans(&home);
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();
    let start = |token: &str, project: &Path, label: &str| {
        // A reviewer is read-only by its launch, as `task staff` starts one (one writer per task).
        let args = if label.starts_with("review-") {
            json!(["--disallowedTools", "Edit,Write,MultiEdit,NotebookEdit"])
        } else {
            json!([])
        };
        let started = raw(
            &home,
            token,
            json!({"op":"start","session":{"account":null,"kind":"claude","project":project,"worktree":false,"label":label,"args":args,"model":null,"effort":null,"resume":null}}),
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
    let (alpha, alpha_token) = start(owner, &proj, "Alpha");
    let (beta, beta_token) = start(owner, &proj, "Beta");
    assert!(user("coordinator", &alpha)["Ok"].is_object());
    assert!(task(&alpha_token, json!({"operation":"new","text":"tax"}))["Ok"].is_object());
    let created = raw(
        &home,
        &alpha_token,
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
    assert!(
        task(
            &alpha_token,
            json!({"operation":"attach","id":"t1","path":wt})
        )["Ok"]
            .is_object()
    );
    let wt = Path::new(&wt);
    fs::write(wt.join("a.txt"), "2\n").unwrap();
    git(wt, &["commit", "-q", "-am", "tax"]);
    // The role passes through none (an Undo), then the user names beta: t1 follows it all the same.
    assert!(user("coordinator", "")["Ok"].is_object());
    assert!(user("coordinator", &beta)["Ok"].is_object());
    let listed = task(owner, json!({"operation":"list","project":proj}));
    assert_eq!(listed["Ok"]["tasks"][0]["lead"], json!(beta), "{listed}");
    let (_, review_token) = staff_reviewer(&home, &beta_token, "t1");
    let pass = task(
        &review_token,
        json!({"operation":"pass","id":"t1","text":"fine"}),
    );
    assert!(
        pass["Ok"].is_object(),
        "beta's reviewer is a seat of t1: {pass}"
    );
    assert!(
        task(&alpha_token, json!({"operation":"merge","id":"t1"}))["Err"].is_string(),
        "alpha no longer decides"
    );
    let asked = task(&beta_token, json!({"operation":"merge","id":"t1"}));
    assert!(
        asked["Ok"]["tasks"].is_array(),
        "beta's merge raises the card: {asked}"
    );
    // A session cannot close the coordinator, itself included: that would clear the user's choice. It stays.
    let by_session = raw(&home, &beta_token, json!({"op":"close","id":beta}));
    assert!(
        by_session["Err"]
            .as_str()
            .is_some_and(|e| e.contains("only the user closes it")),
        "{by_session}"
    );
    // The tidy path too (`nunchiro session close <id> --why`): it never closes the coordinator itself. An empty one is
    // refused; one with work asks the user on a card, and only the user's Close there closes it.
    let tidied = raw(
        &home,
        &beta_token,
        json!({"op":"session_tidy","id":beta,"why":"nothing left to do"}),
    );
    assert!(
        tidied["Err"]
            .as_str()
            .is_some_and(|e| e.contains("only the user closes it"))
            || tidied["Ok"]["text"]
                .as_str()
                .is_some_and(|t| t.contains("Asked the owner")),
        "{tidied}"
    );
    assert_eq!(
        task(owner, json!({"operation":"list","project":proj}))["Ok"]["place"]["coordinator"],
        json!(beta)
    );
    // The user closes Beta: no session coordinates, the place says whose it was, and the window's team list carries it.
    raw(&home, owner, json!({"op":"close","id":beta}));
    let mut p = Value::Null;
    wait("the closed coordinator did not step down", || {
        p = task(owner, json!({"operation":"list","project":proj}))["Ok"]["place"].clone();
        p["coordinator"].is_null() && p["coordinator_gone"] == json!("Beta")
    });
    // What the window's team list carries (`Reply::Team.gone`).
    let gone = nunchiro_core::ledger::Ledger::open(&home).coordinators_gone();
    assert_eq!(
        gone.get(&proj).map(String::as_str),
        Some("Beta"),
        "{gone:?}"
    );
    // Naming one again clears it, and t1 (beta's, which closed with no lead bot to take it) goes to alpha.
    assert!(user("coordinator", &alpha)["Ok"]["place"]["coordinator_gone"].is_null());
    let listed = task(owner, json!({"operation":"list","project":proj}));
    assert_eq!(listed["Ok"]["tasks"][0]["lead"], json!(alpha), "{listed}");
    raw(&home, owner, json!({"op":"close","id":alpha}));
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
        home::signed_in_fake(
"#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.310 (Claude Code)'; exit; fi\nprintf '\\342\\235\\257 \\n'\necho \"TOKEN=$NUNCHIRO_TOKEN.\"\nexec cat\n",
),
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    git(&proj, &["init", "-q", "-b", "main"]);
    git(&proj, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
    let config = home.join("claude-home").to_string_lossy().into_owned();
    let mut core = home::spawn_serve(
        &home,
        &[("PATH", path.as_str()), ("CLAUDE_CONFIG_DIR", &config)],
    );
    home::claude_lists(&home.join("claude-home"), &proj);
    home::own_plans(&home);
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
    // Every way a seat starts passes the same gate: an assigned session and a teammate's seat too.
    let assigned = task(
        &token,
        json!({"operation":"assign","id":"t1","session":coord}),
    );
    assert!(
        assigned["Err"]
            .as_str()
            .is_some_and(|e| e.contains("waits for the user's Start")),
        "{assigned}"
    );
    nunchiro_core::team::Team::open(&home)
        .save(
            None,
            nunchiro_core::team::Teammate {
                id: String::new(),
                name: "Helper".into(),
                job: "Helps.".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: Some(proj.clone()),
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let opened = raw(&home, &token, json!({"op":"team_open","name":"Helper"}));
    assert!(
        opened["Err"]
            .as_str()
            .is_some_and(|e| e.contains("waits for the user's Start")),
        "{opened}"
    );
    // And a start in the task's worktree (`nunchiro start --cwd <worktree>`).
    let created = raw(
        &home,
        &token,
        json!({"op":"worktree","operation":"create","project":proj,"path":null,"branch":"lane-box","base":"HEAD","label":""}),
    );
    let wt = created["Ok"]["worktrees"]
        .as_array()
        .unwrap_or_else(|| panic!("{created}"))
        .iter()
        .find(|w| w["branch"] == "lane-box")
        .unwrap()["path"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(task(&token, json!({"operation":"attach","id":"t1","path":wt}))["Ok"].is_object());
    let direct = raw(
        &home,
        &token,
        json!({"op":"start","session":{"account":null,"kind":"claude","project":wt,"worktree":false,"label":"Builder","args":[],"model":null,"effort":null,"resume":null}}),
    );
    assert!(
        direct["Err"]
            .as_str()
            .is_some_and(|e| e.contains("waits for the user's Start")),
        "{direct}"
    );
    let wt = Path::new(&wt).to_path_buf();
    // The coordinator cannot set the judge, start, drop, or end a run that has not started.
    for op in ["direction-start", "direction-drop"] {
        let r = task(&token, json!({"operation":op,"text":"true"}));
        assert!(
            r["Err"]
                .as_str()
                .is_some_and(|e| e.contains("only the user")),
            "{op}: {r}"
        );
    }
    assert!(task(&token, json!({"operation":"goal-done"}))["Err"].is_string());
    // The user's Start binds to the draft they read: another draft's id is refused.
    let at = place()["direction"]["at"].as_u64().unwrap();
    let card = |id: u64| json!({"operation":"direction-start","id":id.to_string(),"all":true,"text":"Settings search ships, keyboard first","accept":["every row findable"],"due":"","why":"test -f done.flag"});
    let stale = user(card(at + 1));
    assert!(
        stale["Err"]
            .as_str()
            .is_some_and(|e| e.contains("review it again")),
        "{stale}"
    );
    // A commit while the card waits: Start is refused (the card showed another checkout).
    fs::write(proj.join("notes.txt"), "a fix by hand\n").unwrap();
    git(&proj, &["add", "notes.txt"]);
    git(&proj, &["commit", "-q", "-m", "fix while the card waits"]);
    let moved = user(card(at));
    assert!(
        moved["Err"]
            .as_str()
            .is_some_and(|e| e.contains("the checkout moved since this card")),
        "{moved}"
    );
    // Drafted again, the card lists it as not reviewed; the user's Start accepts it.
    assert!(task(&token, json!({"operation":"direction","text":"Settings search ships","accept":["every row findable"],"due":"07:00"}))["Ok"].is_object());
    let d = place()["direction"].clone();
    assert_eq!(d["unreviewed_count"], json!(1), "{d}");
    assert!(
        d["unreviewed"][0]
            .as_str()
            .is_some_and(|l| l.ends_with("fix while the card waits")),
        "{d}"
    );
    let at = d["at"].as_u64().unwrap();
    // With the goal edited on the card; the judge it showed is kept with the run.
    let s = user(card(at));
    assert!(s["Ok"]["place"]["direction"]["started"].is_u64(), "{s}");
    assert_eq!(
        s["Ok"]["place"]["direction"]["judge"],
        json!("test -f done.flag"),
        "{s}"
    );
    assert!(user(card(at))["Err"].is_string(), "started once");
    // Started: staffing is open again (the gate holds only while the card waits or after the stop).
    let staffed = task(
        &token,
        json!({"operation":"staff","id":"t1","text":"builder"}),
    );
    assert!(
        !staffed["Err"]
            .as_str()
            .is_some_and(|e| e.contains("goal run")),
        "{staffed}"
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
    // A dirty checkout is not judged; the committed work is.
    let dirty = task(&token, json!({"operation":"goal-done"}));
    assert!(
        dirty["Err"]
            .as_str()
            .is_some_and(|e| e.contains("not exactly the reviewed commit")),
        "{dirty}"
    );
    // A commit by hand that makes the judge pass is no reviewed work: refused and named, the judge does not run.
    git(&proj, &["add", "done.flag"]);
    git(&proj, &["commit", "-q", "-m", "done by hand"]);
    let by_hand = task(&token, json!({"operation":"goal-done"}));
    assert!(
        by_hand["Err"]
            .as_str()
            .is_some_and(|e| e.contains("done by hand")
                && e.contains("not exactly a merge of reviewed task work")
                && e.contains("The user can end it (`nunchiro task direction-drop`)")
                && !e.contains("Before an unattended run")),
        "{by_hand}"
    );
    assert!(place()["direction"]["ended"].is_null());
    git(&proj, &["reset", "-q", "--hard", "HEAD~1"]);
    // The task's reviewed commit, merged as the user's yes let it: the judge runs on it and passes.
    fs::write(wt.join("done.flag"), "").unwrap();
    git(&wt, &["add", "done.flag"]);
    git(&wt, &["commit", "-q", "-m", "box done"]);
    let reviewed = String::from_utf8(
        home::git_env::scrubbed("git")
            .arg("-C")
            .arg(&wt)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    git(&proj, &["merge", "-q", "--no-ff", "--no-edit", "lane-box"]);
    let unseen = task(&token, json!({"operation":"goal-done"}));
    assert!(
        unseen["Err"]
            .as_str()
            .is_some_and(|e| e.contains("Merge branch")),
        "a merge of a commit no yes let merge is refused: {unseen}"
    );
    let file = home.join("ledger.json");
    let mut stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    for t in stored["tasks"].as_array_mut().unwrap() {
        if t["id"] == "t1" {
            t["granted"] = json!([reviewed]);
        }
    }
    fs::write(&file, serde_json::to_vec(&stored).unwrap()).unwrap();
    let yes = task(&token, json!({"operation":"goal-done"}));
    assert!(
        yes["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("judge passed")),
        "{yes}"
    );
    let ended = place()["direction"].clone();
    assert!(
        ended["ended"].is_u64() && ended["judged"].is_string(),
        "{ended}"
    );

    // Act, then report: the draft starts at once and is its report. It checks from the commit the user last accepted,
    // so a commit by hand made before the draft is refused at the end too, and named.
    assert!(user(json!({"operation":"unattended","text":"act"}))["Ok"].is_object());
    fs::write(proj.join("notes.txt"), "another fix by hand\n").unwrap();
    git(&proj, &["add", "notes.txt"]);
    git(&proj, &["commit", "-q", "-m", "fix before the act run"]);
    let act = task(&token, json!({"operation":"direction","text":"Docs pass"}));
    assert!(
        act["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("act, then report")),
        "{act}"
    );
    let d = place()["direction"].clone();
    assert!(d["started"].is_u64() && d["report"] == json!(true), "{d}");
    let early = task(&token, json!({"operation":"goal-done"}));
    assert!(
        early["Err"]
            .as_str()
            .is_some_and(|e| e.contains("fix before the act run")
                && e.contains("task direction-drop")
                && e.contains("\"Before an unattended run\" to \"Ask me\"")),
        "{early}"
    );
    assert!(place()["direction"]["ended"].is_null());
    // Changing the coordinator (away and back) does not move the point the user accepted: a new run drafted after it
    // is still refused.
    assert!(user(json!({"operation":"coordinator","text":""}))["Ok"].is_object());
    assert!(user(json!({"operation":"coordinator","text":coord}))["Ok"].is_object());
    assert!(user(json!({"operation":"direction-drop"}))["Ok"].is_object());
    assert!(task(&token, json!({"operation":"direction","text":"Docs pass"}))["Ok"].is_object());
    let still = task(&token, json!({"operation":"goal-done"}));
    assert!(
        still["Err"]
            .as_str()
            .is_some_and(|e| e.contains("fix before the act run")),
        "{still}"
    );
    // Its stop time comes (the core's own tick reads the ledger as it changes): no new seat, and no re-draft over it.
    let file = home.join("ledger.json");
    let mut stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    stored["places"][proj.to_string_lossy().as_ref()]["direction"]["stop"] = json!("07:00");
    stored["places"][proj.to_string_lossy().as_ref()]["direction"]["stop_at"] = json!(1);
    fs::write(&file, serde_json::to_vec(&stored).unwrap()).unwrap();
    wait("the stop was not reached", || {
        place()["direction"]["stopped"].is_u64()
    });
    let refused = task(
        &token,
        json!({"operation":"staff","id":"t1","text":"builder"}),
    );
    assert!(
        refused["Err"]
            .as_str()
            .is_some_and(|e| e.contains("stopped at 07:00")),
        "{refused}"
    );
    // Every way a seat starts: a plain start in the place, outside any task's worktree, too.
    let plain = raw(
        &home,
        &token,
        json!({"op":"start","session":{"account":null,"kind":"claude","project":proj,"worktree":false,"label":"Scout","args":[],"model":null,"effort":null,"resume":null}}),
    );
    assert!(
        plain["Err"]
            .as_str()
            .is_some_and(|e| e.contains("stopped at 07:00")),
        "{plain}"
    );
    assert!(task(&token, json!({"operation":"direction","text":"Again"}))["Err"].is_string());
    assert!(user(json!({"operation":"direction-drop"}))["Ok"].is_object());
    assert!(place()["direction"].is_null());

    // A place with no trusted point (as one only a lead bot ever coordinated): under act, then report the run waits on
    // a card instead, which says there is nothing to list from; a card that kept no checkout is refused at Start.
    let without = |key: &str| {
        let file = home.join("ledger.json");
        let mut stored: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let p = &mut stored["places"][proj.to_string_lossy().as_ref()];
        if key == "trusted" {
            p.as_object_mut().unwrap().remove("trusted");
        } else {
            p["direction"].as_object_mut().unwrap().remove(key);
        }
        fs::write(&file, serde_json::to_vec(&stored).unwrap()).unwrap();
    };
    without("trusted");
    let waits = task(&token, json!({"operation":"direction","text":"First run"}));
    assert!(
        waits["Ok"]["text"]
            .as_str()
            .is_some_and(|t| t.contains("has not accepted this checkout yet")),
        "{waits}"
    );
    let d = place()["direction"].clone();
    assert!(
        d["started"].is_null() && d["untrusted"] == json!(true),
        "{d}"
    );
    let start = |at: u64| {
        user(
            json!({"operation":"direction-start","id":at.to_string(),"all":true,"text":"First run","accept":[],"due":"","why":""}),
        )
    };
    without("shown");
    let unread = start(d["at"].as_u64().unwrap());
    assert!(
        unread["Err"]
            .as_str()
            .is_some_and(|e| e.contains("could not be read when this card was drafted")),
        "{unread}"
    );
    assert!(task(&token, json!({"operation":"direction","text":"First run"}))["Ok"].is_object());
    let started = start(place()["direction"]["at"].as_u64().unwrap());
    assert!(
        started["Ok"]["place"]["direction"]["started"].is_u64(),
        "{started}"
    );
    assert!(
        place()["trusted"].is_string(),
        "Start accepted the checkout"
    );
    assert!(user(json!({"operation":"direction-drop"}))["Ok"].is_object());

    // The CLI: the coordinator drafts, the user starts it as `task list` shows it, the coordinator ends it (no judge
    // set now: it says so), the user drops a new draft.
    assert!(user(json!({"operation":"unattended","text":"card"}))["Ok"].is_object());
    assert!(user(json!({"operation":"judge","text":""}))["Ok"].is_object());
    let cli = |token: Option<&str>, args: &[&str]| {
        let mut c = std::process::Command::new(home::cli::path());
        c.arg("task")
            .args(args)
            .env("NUNCHIRO_HOME", &home)
            .env_remove("NUNCHIRO_TOKEN");
        if let Some(t) = token {
            c.env("NUNCHIRO_TOKEN", t);
        } else {
            c.arg("--project").arg(&proj);
        }
        let out = c.output().unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let (ok, out) = cli(
        Some(&token),
        &["direction", "CLI run", "--accept", "it ran"],
    );
    assert!(ok && out.contains("waits on the user's card"), "{out}");
    let at = place()["direction"]["at"].as_u64().unwrap().to_string();
    let (ok, out) = cli(None, &["direction-start", &at]);
    assert!(ok, "{out}");
    assert!(place()["direction"]["started"].is_u64());
    // No judge: the coordinator's done ends nothing; it raises the user's card, which only the user answers.
    let (ok, out) = cli(Some(&token), &["goal-done"]);
    assert!(ok && out.contains("the user ends it"), "{out}");
    assert!(place()["direction"]["ended"].is_null());
    let cards = raw(&home, owner, json!({"op":"snapshot"}))["Ok"]["owner_decisions"].clone();
    let card = cards
        .as_array()
        .and_then(|c| c.iter().find(|c| c["owner"]["type"] == "goal_end"))
        .unwrap_or_else(|| panic!("no goal end card: {cards}"))["id"]
        .clone();
    let by_agent = raw(
        &home,
        &token,
        json!({"op":"answer","item":card,"answer":{"type":"allow_once"}}),
    );
    assert!(by_agent["Err"].is_string(), "{by_agent}");
    assert!(place()["direction"]["ended"].is_null());
    let by_user = raw(
        &home,
        owner,
        json!({"op":"answer","item":card,"answer":{"type":"allow_once"},"confirmed":true}),
    );
    assert!(
        by_user["Ok"].is_string() || by_user["Ok"].is_object(),
        "{by_user}"
    );
    assert!(place()["direction"]["ended"].is_u64());
    assert!(cli(Some(&token), &["direction", "Next"]).0);
    let (ok, out) = cli(None, &["direction-drop"]);
    assert!(ok, "{out}");
    assert!(place()["direction"].is_null());

    raw(&home, owner, json!({"op":"close","id":coord}));
    core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// "Ask me before a merge" is one write: two windows that choose at the same moment leave one of the two whole choices,
/// and `playbook.toml` says the same. An unknown word changes nothing.
#[test]
fn merge_rule_two_callers_at_once_leave_one_whole_choice() {
    let home = home::short("merge-rule");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let mut core = home::spawn_serve(&home, &[]);
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let user = |op: &str, text: &str| {
        raw(
            &home,
            owner.trim(),
            json!({"op":"task","operation":op,"project":proj,"text":text}),
        )
    };
    let choose = |choice: &str| {
        let r = user("merge-rule", choice);
        assert!(r["Ok"]["place"].is_object(), "{choice}: {r}");
    };
    // The stored pair (into the default branch, task work), and the same pair in the file.
    let pairs = || {
        let p = user("list", "")["Ok"]["place"].clone();
        let file = fs::read_to_string(proj.join(".nunchiro/playbook.toml")).unwrap();
        (
            (p["ask_main"] != json!(false), p["ask_merge"] == json!(true)),
            (
                file.contains("into_main_ask = true"),
                file.contains("task_work_ask = true"),
            ),
        )
    };
    for (choice, pair) in [
        ("default", (true, false)),
        ("every", (true, true)),
        ("never", (false, false)),
    ] {
        choose(choice);
        assert_eq!(pairs(), (pair, pair), "{choice}");
    }

    let mut wrong = vec![];
    for round in 0..60 {
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for choice in ["never", "every"] {
                let (start, choose) = (&start, &choose);
                scope.spawn(move || {
                    start.wait();
                    choose(choice);
                });
            }
        });
        let (stored, file) = pairs();
        if ![(false, false), (true, true)].contains(&stored) || file != stored {
            wrong.push((round, stored, file));
        }
    }
    assert!(wrong.is_empty(), "round, stored, file: {wrong:?}");

    let before = pairs();
    let r = user("merge-rule", "sometimes");
    assert!(
        r["Err"]
            .as_str()
            .is_some_and(|e| e.contains("default, every or never")),
        "{r}"
    );
    assert_eq!(pairs(), before, "an unknown word changes nothing");
    core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// "None" (0) as an older version stored it for its two handover limits stays in ledger.json through the write of another
/// rule, an old window's request with a number and a second read: that version reads a missing value as 150 and 80.
#[test]
fn a_stored_none_of_a_removed_limit_stays_stored() {
    let home = home::short("coord-none");
    let proj = home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(proj).unwrap();
    let file = home.join("ledger.json");
    let key = proj.to_string_lossy().to_string();
    let none = json!({"way":"team","seats":"ask","turn_budget":0,"context_handover":0});
    let old = json!({"version":1,"next":1,"tasks":[],"places":{&key: none}});
    fs::write(&file, old.to_string()).unwrap();
    let limits = |place: &Value| {
        (
            place["turn_budget"].clone(),
            place["context_handover"].clone(),
        )
    };
    let stored = || {
        let all: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        limits(&all["places"][&key])
    };
    let ask = |op: &str, text: &str| {
        let owner = fs::read_to_string(home.join("core.token")).unwrap();
        let r = raw(
            &home,
            owner.trim(),
            json!({"op":"task","operation":op,"project":proj,"text":text}),
        );
        assert!(r["Ok"]["place"].is_object(), "{op}: {r}");
        r["Ok"]["place"].clone()
    };
    let zero = (json!(0), json!(0));
    let mut core = home::spawn_serve(&home, &[]);
    assert_eq!(ask("small-fixes", "off")["small_fixes"], json!(false));
    assert_eq!(stored(), zero, "after the write of another rule");
    for (op, text) in [("turn-budget", "150"), ("context-handover", "80")] {
        assert_eq!(limits(&ask(op, text)), zero, "{op}");
    }
    assert_eq!(stored(), zero, "after an old window's request");
    core.stop();
    let mut core = home::spawn_serve(&home, &[]);
    assert_eq!(limits(&ask("list", "")), zero, "the second read");
    ask("small-fixes", "on");
    assert_eq!(stored(), zero, "after the second read and a write");
    core.stop();
    let _ = fs::remove_dir_all(&home);
}

/// T-12 (Q6): legacy playbook budget lines read and are stripped on save; upgrade retires pending budget cards
/// (one Digest line) and clears cap-stop markers without auto-resuming stopped sessions or re-running missed
/// schedules; CLI `run-budget` and `day-budget` exit 0 with the removal note on stderr.
#[test]
fn q6_playbook_upgrade_and_cli_grace() {
    let home = home::short("q6-t12");
    let proj = home.join("proj");
    fs::create_dir_all(proj.join(".nunchiro")).unwrap();
    let proj = fs::canonicalize(proj).unwrap();

    // Seed pre-upgrade state before starting the core:
    // 1. Legacy queue.json with a pending budget card.
    fs::write(
        home.join("queue.json"),
        serde_json::to_vec_pretty(&json!({
            "version": 2,
            "sessions": {},
            "seen": {},
            "owner": [{
                "id": "b-old-1",
                "session_id": "s1",
                "scope": "owner",
                "kind": "owner",
                "text": "The goal run of proj: 20 of 25% of the week used.",
                "choices": [],
                "sources": ["owner"],
                "observed_at": 1000,
                "actionable": true,
                "reconciled": false,
                "hook_event_id": null,
                "owner": {
                    "type": "budget",
                    "place": proj,
                    "scope": "run",
                    "key": 1000,
                    "limit": 25,
                    "used": 20,
                    "lines": ["Claude · Default: 20 of 25% of its week"]
                }
            }],
            "outbox_domains": []
        }))
        .unwrap(),
    )
    .unwrap();

    // 2. Legacy ledger.json with run_budget, day_budget, day.out=true, and a cap-stopped running goal.
    fs::write(
        home.join("ledger.json"),
        serde_json::to_vec_pretty(&json!({
            "version": 1,
            "next": 1,
            "tasks": [],
            "places": {
                proj.to_string_lossy().to_string(): {
                    "way": "team",
                    "seats": "ask",
                    "run_budget": 25,
                    "day_budget": 40,
                    "day": { "date": 20_000, "out": true },
                    "direction": {
                        "goal": "Upgrade test run",
                        "by": "s1",
                        "at": 1000,
                        "started": 1000,
                        "stopped": 2000,
                        "budget": { "out": true, "halted": true }
                    }
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 3. A legacy playbook.toml containing goal_run_budget = 25 and daily_budget = 40.
    let playbook = proj.join(".nunchiro/playbook.toml");
    fs::write(
        &playbook,
        "into_main_ask = true\ngoal_run_budget = 25\ndaily_budget = 40\n",
    )
    .unwrap();

    // Start the upgraded core.
    let mut core = home::spawn_serve(&home, &[]);
    let owner = fs::read_to_string(home.join("core.token")).unwrap();
    let owner = owner.trim();

    // (c) Pending budget card was retired on load, no sessions auto-resumed, and one Digest line reports it.
    let snap = raw(&home, owner, json!({"op":"snapshot"}))["Ok"].clone();
    assert!(
        snap["sessions"].as_array().is_some_and(Vec::is_empty),
        "no sessions auto-started or resumed: {snap}"
    );
    let owner_cards = snap["owner_decisions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    assert!(
        owner_cards.iter().all(|c| c["owner"]["type"] != "budget"),
        "pending budget card retired: {owner_cards:?}"
    );
    let digest = raw(
        &home,
        owner,
        json!({"op":"task","operation":"daily","text":"0"}),
    )["Ok"]
        .clone();
    let retired_lines: Vec<_> = digest["digest"]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| {
            l["text"]
                .as_str()
                .is_some_and(|t| t.contains("budget cap card"))
        })
        .collect();
    assert_eq!(retired_lines.len(), 1, "one digest line: {digest}");

    // Cap-stopped goal is eligible again (`stopped` cleared) and no run_budget/day_budget remain on Place.
    let listed = raw(
        &home,
        owner,
        json!({"op":"task","operation":"list","project":proj,"text":""}),
    )["Ok"]
        .clone();
    let p = &listed["place"];
    assert!(p.get("run_budget").is_none() && p.get("day_budget").is_none());
    assert!(
        p["direction"]["stopped"].is_null(),
        "cap stop cleared on upgrade: {p}"
    );

    // (a) Playbook with goal_run_budget = 25 and daily_budget = 40 parsed without error (no bad-playbook card).
    let snap2 = raw(&home, owner, json!({"op":"snapshot"}))["Ok"].clone();
    let bad_playbook = snap2["owner_decisions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .any(|c| {
            c["owner"]["type"] == "playbook"
                && c["text"]
                    .as_str()
                    .is_some_and(|t| t.contains("does not read"))
        });
    assert!(
        !bad_playbook,
        "legacy playbook budget lines must parse cleanly"
    );

    // Saving rules rewrites playbook.toml with neither goal_run_budget nor daily_budget.
    assert!(
        raw(
            &home,
            owner,
            json!({"op":"task","operation":"small-fixes","project":proj,"text":"off"})
        )["Ok"]
            .is_object()
    );
    let saved = fs::read_to_string(&playbook).unwrap();
    assert!(
        !saved.contains("goal_run_budget") && !saved.contains("daily_budget"),
        "saved playbook omits removed budget lines: {saved}"
    );

    // (d) CLI grace: the removed limits exit 0 and print a removal note to stderr.
    for (op, val) in [
        ("run-budget", "25"),
        ("day-budget", "40"),
        ("turn-budget", "200"),
        ("context-handover", "70"),
    ] {
        let out = std::process::Command::new(home::cli::path())
            .args(["task", op, val, "--project"])
            .arg(&proj)
            .env("NUNCHIRO_HOME", &home)
            .env_remove("NUNCHIRO_TOKEN")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "CLI {op} should exit 0: {stderr}");
        assert!(
            stderr.contains(&format!("{op} was removed and is ignored.")),
            "CLI {op} removal note missing: {stderr}"
        );
    }

    core.stop();
    let _ = fs::remove_dir_all(&home);
}
