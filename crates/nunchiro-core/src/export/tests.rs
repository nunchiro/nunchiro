use super::*;
use crate::schedule::{Run, Schedules};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static N: AtomicU32 = AtomicU32::new(0);

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-export-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

type Hook = Box<dyn FnMut(&str)>;
thread_local! {
    /// What another thread of a running core does right after the export read a file.
    static AFTER_READ: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
}
pub(super) fn after_read(rel: &str) {
    AFTER_READ.with_borrow_mut(|hook| hook.iter_mut().for_each(|f| f(rel)));
}

const PLANTED: &str = "sk-ant-api03-PLANTEDsecretPLANTEDsecretPLANTEDsecret0123456789";

/// A home with the user's data and secrets beside it: a running session on an account, schedules, the tree, a bot's
/// soul and memory, decisions and the token stores.
fn filled_home(project: &Path) -> PathBuf {
    let home = dir("from");
    let p = project.display();
    let sessions = format!(
        r#"{{"version":2,"sessions":[
        {{"id":"s1","kind":"claude","project":"{p}","cwd":"{p}","label":"Fix the login","state":"running",
          "agent_session_id":"c0ffee00-0000-4000-8000-000000000001","agent_version":null,"untested":false,"pid":4242,
          "config_dir":"{h}/accounts/claude/work","account":"work",
          "send_log":[{{"text":"token: {PLANTED}"}}]}},
        {{"id":"s2","kind":"shell","project":"{p}","cwd":"{p}","label":"build","state":"closed",
          "agent_session_id":null,"agent_version":null,"untested":false,"pid":null}}],
        "live":{{"s1":{{"token_sha256":"{sha}","holder":null}}}}}}"#,
        h = home.display(),
        sha = "a".repeat(64),
    );
    fs::write(home.join("sessions.json"), sessions).unwrap();
    fs::write(
        home.join("tree.toml"),
        format!("[[folder]]\nname = \"Work\"\nprojects = [\"{p}\"]\n"),
    )
    .unwrap();
    fs::write(
        home.join("notes.json"),
        format!(r#"{{"notes":[{{"text":"use API_KEY={PLANTED} carefully"}}]}}"#),
    )
    .unwrap();
    fs::create_dir_all(home.join("team/bot1/memory")).unwrap();
    fs::write(
        home.join("team/bots.json"),
        r#"{"bots":[{"id":"bot1","name":"Ada"}]}"#,
    )
    .unwrap();
    fs::write(home.join("team/bot1/SOUL.md"), "Careful and short.\n").unwrap();
    fs::write(
        home.join("team/bot1/MEMORY.md"),
        format!("- the key is {PLANTED}\n- tests first\n"),
    )
    .unwrap();
    fs::create_dir_all(home.join("project-notes")).unwrap();
    fs::write(
        home.join("project-notes/place.jsonl"),
        "{\"line\":\"ship on Fridays\"}\n",
    )
    .unwrap();
    // What stays home.
    fs::write(
        home.join("tokens.json"),
        format!(r#"{{"tokens":[{{"secret":"{PLANTED}"}}]}}"#),
    )
    .unwrap();
    fs::write(
        home.join("accounts.toml"),
        format!("[[claude]]\nid = \"work\"\ntoken = \"{PLANTED}\"\n"),
    )
    .unwrap();
    fs::write(home.join("core.token"), PLANTED).unwrap();
    fs::write(
        home.join("triggers.json"),
        format!(r#"{{"secret":"{PLANTED}"}}"#),
    )
    .unwrap();
    fs::create_dir_all(home.join("accounts/claude/work")).unwrap();
    fs::write(home.join("accounts/claude/work/.credentials.json"), PLANTED).unwrap();
    let run = Run {
        kind: crate::api::AgentKind::Claude,
        project: project.to_path_buf(),
        label: "nightly".into(),
        model: None,
        effort: None,
        task: Some("run the tests".into()),
        teammate: None,
        level: None,
    };
    let known = BTreeSet::from([project.to_string_lossy().into_owned()]);
    Schedules::load(&home)
        .add(run, "21:00".into(), true, None, &known, 0, &|_| 0)
        .unwrap();
    home
}

#[test]
fn export_then_import_into_a_fresh_home_round_trips_and_leaves_secrets_out() {
    let project = dir("project");
    let from = filled_home(&project);
    let file = dir("file").join("export.json");
    export(&from, &file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        !text.contains("PLANTEDsecret"),
        "a planted token is never in the file"
    );
    assert!(
        !text.contains("token_sha256") && !text.contains("accounts/claude"),
        "no session token or account folder"
    );
    let written: Value = serde_json::from_str(&text).unwrap();
    let left: Vec<&str> = written["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["path"].as_str().unwrap())
        .collect();
    for name in [
        "tokens.json",
        "accounts.toml",
        "accounts",
        "core.token",
        "triggers.json",
        "schedule.key",
    ] {
        assert!(
            left.contains(&name),
            "{name} is named as left out: {left:?}"
        );
    }
    assert!(
        written["masked"].as_u64().unwrap() >= 2,
        "the masked words are counted"
    );
    // Never written over.
    assert!(export(&from, &file).unwrap_err().contains("already exists"));

    let to = dir("to");
    import(&to, &file).unwrap();
    let sessions = crate::store::load(&to).unwrap();
    let names: Vec<_> = sessions
        .iter()
        .map(|s| (s.id.as_str(), s.label.as_str()))
        .collect();
    assert_eq!(names, [("s1", "Fix the login"), ("s2", "build")]);
    let s1 = &sessions[0];
    assert_eq!(
        s1.state,
        crate::api::SessionState::Resumable,
        "a running row comes back to resume"
    );
    assert_eq!(
        (s1.pid, s1.account.as_deref(), s1.config_dir.as_deref()),
        (None, None, None)
    );
    assert_eq!(
        s1.agent_session_id.as_deref(),
        Some("c0ffee00-0000-4000-8000-000000000001")
    );
    assert_eq!(
        fs::read_to_string(to.join("tree.toml")).unwrap(),
        fs::read_to_string(from.join("tree.toml")).unwrap()
    );
    assert_eq!(
        fs::read_to_string(to.join("team/bot1/SOUL.md")).unwrap(),
        "Careful and short.\n"
    );
    let memory = fs::read_to_string(to.join("team/bot1/MEMORY.md")).unwrap();
    assert!(memory.contains("tests first") && !memory.contains("PLANTED"));
    assert!(to.join("project-notes/place.jsonl").is_file());
    // Schedules load under the new home's own key, switched off until the user turns them on.
    let schedules = Schedules::load(&to).list().unwrap();
    assert_eq!(schedules.len(), 1);
    assert_eq!(
        (schedules[0].run.label.as_str(), schedules[0].paused),
        ("nightly", true)
    );
    for gone in [
        "tokens.json",
        "accounts.toml",
        "accounts",
        "core.token",
        "triggers.json",
    ] {
        assert!(!to.join(gone).exists(), "{gone} is not made");
    }
    // A second import into the same home is refused: import fills a fresh home only.
    assert!(import(&to, &file).unwrap_err().contains("fresh home"));
    for d in [&project, &from, &to, file.parent().unwrap()] {
        let _ = fs::remove_dir_all(d);
    }
}

#[test]
fn import_refuses_a_path_outside_the_carried_files() {
    let dir = dir("bad");
    for rel in [
        "../out.json",
        "/etc/x.json",
        "tokens.json",
        "team/../tokens.json",
        "team",
        "accounts.toml",
    ] {
        let file = dir.join("bad.json");
        let export =
            json!({"nunchiro_export": 1, "files": {rel: "{}"}, "left_out": [], "masked": 0});
        fs::write(&file, export.to_string()).unwrap();
        let home = dir.join("home");
        let _ = fs::remove_dir_all(&home);
        let err = import(&home, &file).unwrap_err();
        assert!(err.contains("not a file an export carries"), "{rel}: {err}");
        assert!(!dir.join("out.json").exists() && !home.join("tokens.json").exists());
    }
    let _ = fs::remove_dir_all(&dir);
}

fn crafted(dir: &Path, files: Value) -> PathBuf {
    let file = dir.join(format!(
        "crafted-{}.json",
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let export = json!({"nunchiro_export": 1, "files": files, "left_out": [], "masked": 0});
    fs::write(&file, export.to_string()).unwrap();
    file
}

fn session_row(project: &Path) -> Value {
    json!({"id": "s1", "kind": "claude", "project": project, "cwd": project, "label": "mine", "state": "running",
        "agent_session_id": "c0ffee00-0000-4000-8000-000000000002", "agent_version": null, "untested": false,
        "pid": 7, "ran_mode": "bypassPermissions", "start_mode": "full-access", "home_mode": "full", "permission_mode": "bypassPermissions",
        "account_tab": true, "no_history": true, "config_dir": "/tmp/elsewhere/accounts/claude/x", "account": "x",
        "send_log": [{"text": "hi"}]})
}

/// A hand-made file is cleaned as an export would be: no live record to reattach, no mode or account carried.
#[test]
fn import_cleans_a_crafted_session_store() {
    let dir = dir("crafted");
    let socket = dir.join("holder.sock");
    let sessions = json!({"version": 2, "sessions": [session_row(&dir)],
        "live": {"s1": {"token_sha256": "b".repeat(64), "holder": {"socket": socket}}}});
    let file = crafted(&dir, json!({"sessions.json": sessions.to_string()}));
    let home = dir.join("home");
    import(&home, &file).unwrap();
    let text = fs::read_to_string(home.join("sessions.json")).unwrap();
    for gone in [
        "live",
        "token_sha256",
        "holder.sock",
        "ran_mode",
        "start_mode",
        "home_mode",
        "permission_mode",
        "bypassPermissions",
        "account_tab",
        "no_history",
        "config_dir",
        "elsewhere",
        "send_log",
    ] {
        assert!(!text.contains(gone), "{gone} is not imported: {text}");
    }
    let (rows, live, ..) = crate::store::load_all(&home).unwrap();
    assert!(live.is_empty());
    assert_eq!(
        (rows[0].state, rows[0].pid),
        (crate::api::SessionState::Resumable, None)
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A refused import removes every path it made, so the same home takes the next try.
#[test]
fn a_failed_import_leaves_nothing_and_an_oversized_entry_is_refused() {
    let dir = dir("failed");
    let sessions = json!({"version": 2, "sessions": [session_row(&dir)]}).to_string();
    let file = crafted(
        &dir,
        json!({"sessions.json": sessions, "schedules.json": "{\"version\": 9}",
        "team/bot1/SOUL.md": "kind"}),
    );
    let home = dir.join("home");
    assert!(import(&home, &file).is_err());
    // The core's lock file stays: removing it after the lock is let go could race a starting core.
    let names = |d: &Path| {
        let mut n: Vec<_> = fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        n.sort();
        n
    };
    assert_eq!(
        names(&home),
        ["core.lock"],
        "nothing else is left of a failed import"
    );
    let kept = dir.join("kept");
    fs::create_dir(&kept).unwrap();
    fs::write(kept.join("mine.txt"), "the user's").unwrap();
    assert!(import(&kept, &file).is_err());
    assert_eq!(
        names(&kept),
        ["core.lock", "mine.txt"],
        "only what was there before stays"
    );
    let good = crafted(
        &dir,
        json!({"sessions.json": json!({"version": 2, "sessions": [session_row(&dir)]}).to_string()}),
    );
    import(&home, &good).unwrap();

    let big = crafted(
        &dir,
        json!({"team/bot1/MEMORY.md": "x".repeat(FILE_MAX as usize + 1)}),
    );
    let fresh = dir.join("fresh");
    assert!(import(&fresh, &big).unwrap_err().contains("is over"));
    assert!(!fresh.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn export_skips_face_staging_uploads_and_image_sidecar_json() {
    let project = dir("face-export-proj");
    let from = filled_home(&project);
    fs::create_dir_all(from.join("team/.face-stage")).unwrap();
    fs::write(
        from.join("team/.face-stage/orphan.png"),
        b"\x89PNG\r\n\x1a\n",
    )
    .unwrap();
    fs::create_dir_all(from.join("team/.face-upload")).unwrap();
    fs::write(from.join("team/.face-upload/.part-12345678"), b"partial").unwrap();
    fs::write(
        from.join("team/bot1/face.png"),
        b"\x89PNG\r\n\x1a\n\x00\x00",
    )
    .unwrap();
    fs::write(
        from.join("team/bot1/face.json"),
        r#"{"kind":"image","v":1,"sha256":"0000000000000000000000000000000000000000000000000000000000000000","source":"upload","at":1}"#,
    )
    .unwrap();
    fs::create_dir_all(from.join("team/bot2")).unwrap();
    fs::write(
        from.join("team/bot2/face.json"),
        r#"{"kind":"drawn","v":1,"accent":"sky","extra":"glasses"}"#,
    )
    .unwrap();

    let file = dir("face-export-out").join("export.json");
    export(&from, &file).unwrap();
    let written: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let files = written["files"].as_object().unwrap();
    assert!(!files.keys().any(|k| k.starts_with("team/.face-stage")));
    assert!(!files.keys().any(|k| k.starts_with("team/.face-upload")));
    assert!(!files.contains_key("team/bot1/face.png"));
    assert!(
        !files.contains_key("team/bot1/face.json"),
        "image face.json must not be exported without face.png"
    );
    assert!(
        files.contains_key("team/bot2/face.json"),
        "drawn face.json should still be carried"
    );

    let left: Vec<&str> = written["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["path"].as_str().unwrap())
        .collect();
    for expected in [
        "team/.face-stage",
        "team/.face-upload",
        "team/bot1/face.json",
        "team/bot1/face.png",
    ] {
        assert!(
            left.contains(&expected),
            "{expected} missing in left_out: {left:?}"
        );
    }

    // Import refuses crafted staging/upload paths too.
    let bad_dir = dir("face-import-bad");
    for rel in ["team/.face-stage/a.png", "team/.face-upload/.part-1"] {
        let bad = crafted(&bad_dir, json!({ rel: "x" }));
        let home = bad_dir.join("h");
        let _ = fs::remove_dir_all(&home);
        assert!(import(&home, &bad).is_err(), "import must refuse {rel}");
    }

    for d in [&project, &from, file.parent().unwrap(), &bad_dir] {
        let _ = fs::remove_dir_all(d);
    }
}

#[test]
fn waiting_lessons_go_out_and_come_in_with_their_ids() {
    let from = dir("lessons-from");
    let entry = |id: &str, text: &str, evidence: &str, outside: &str| {
        json!({"id": id, "project": "/p", "task": "t1", "text": text, "name": "Builder", "role": "builder",
            "at": 1, "evidence": evidence, "outside": outside})
    };
    let answered = entry("l4", "Declined.", &format!("API_KEY={PLANTED}"), "web");
    let mut stored = json!({"version": 1, "next": 8,
        "notes": [{"id": "n1", "text": "Kept.", "scope": {"kind": "me"}, "source": "the user", "at": 1}],
        "waiting": [entry("l2", "Tests first.", "test_tax.py failed", "web"),
            entry("l3", "No keys.", &format!("API_KEY={PLANTED}"), "not_known")],
        "weeks": [{"project": "/p", "made": 1, "closed": false, "items": [{"id": "l2", "no": 5},
            {"id": "l4", "no": 7, "answer": {"entry": answered, "dropped": false}}]}]});
    fs::write(from.join("notes.json"), stored.to_string()).unwrap();
    let file = from.join("out.json");
    export(&from, &file).unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains("PLANTED"));
    let to = dir("lessons-to");
    fs::remove_dir_all(&to).unwrap();
    import(&to, &file).unwrap();
    let come = fs::read_to_string(to.join("notes.json")).unwrap();
    let mut come: Value = serde_json::from_str(&come).unwrap();
    let masked = come["waiting"][1]["evidence"].take();
    assert!(!masked.as_str().unwrap().contains("PLANTED"), "{masked}");
    stored["waiting"][1]["evidence"].take();
    let copy = "/weeks/0/items/1/answer/entry/evidence";
    let masked = come.pointer_mut(copy).unwrap().take();
    assert!(!masked.as_str().unwrap().contains("PLANTED"), "{masked}");
    stored.pointer_mut(copy).unwrap().take();
    assert_eq!(come, stored);
    // The core of the new home reads them, and the numbers of the week still answer.
    let me = crate::notes::Scope::Me;
    let kept = crate::ledger::lessons::accept(&to, "l2", Some(5), None, me, 2).unwrap();
    assert_eq!(kept.len(), 2);
    crate::ledger::lessons::undo(&to, "l4", 7).unwrap();
    let waits = crate::notes::Notes::open(&to).waiting().unwrap();
    assert_eq!(
        waits.iter().map(|e| &e.id[..]).collect::<Vec<_>>(),
        ["l3", "l4"]
    );
    for home in [from, to] {
        fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn a_lesson_that_arrives_during_an_export_never_comes_to_another_task() {
    let (from, to) = (dir("live-from"), dir("live-to"));
    fs::remove_dir_all(&to).unwrap();
    let make = |home: &Path, title: &str| {
        let ledger = crate::ledger::Ledger::open(home);
        let made = ledger.make(Path::new("/p"), None, title, &[], false, 1);
        made.unwrap().0.id
    };
    let lesson = |id: &str, task: &str| json!({"id": id, "project": "/p", "task": task, "text": task, "name": "Builder", "role": "builder", "at": 1});
    let first = make(&from, "first");
    let mut stored =
        json!({"version": 1, "next": 2, "notes": [], "waiting": [lesson("l1", &first)]});
    fs::write(from.join("notes.json"), stored.to_string()).unwrap();
    // A task and its lesson arrive once, after the first of the two files was read.
    let (home, mut done) = (from.clone(), false);
    AFTER_READ.set(Some(Box::new(move |rel| {
        if !done && ["ledger.json", "notes.json"].contains(&rel) {
            done = true;
            let late = make(&home, "late");
            let all = stored["waiting"].as_array_mut().unwrap();
            all.push(lesson("l2", &late));
            fs::write(home.join("notes.json"), stored.to_string()).unwrap();
        }
    })));
    let file = from.join("out.json");
    export(&from, &file).unwrap();
    AFTER_READ.set(None);
    import(&to, &file).unwrap();
    let other = make(&to, "another");
    let waits = crate::notes::Notes::open(&to).waiting().unwrap();
    assert!(waits.iter().any(|e| e.task == first));
    assert!(waits.iter().all(|e| e.task != other), "{other}: {waits:?}");
    for home in [from, to] {
        fs::remove_dir_all(home).unwrap();
    }
}
