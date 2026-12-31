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

#[test]
fn road_locate_export_summary_names_a_missing_active_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    fs::create_dir(home.join("roads")).unwrap();
    let rel = format!("roads/{}.previous.json", "a".repeat(64));
    fs::write(home.join(&rel), r#"{"v":1,"stages":[]}"#).unwrap();
    let (_, written, said) = exported(home);
    assert!(
        written["left_out"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["path"] == rel && row["why"] == "missing active road")
    );
    assert!(said.contains("missing plan files"), "{said}");
}

#[test]
fn road_round8_export_reports_both_files_moved_after_listing() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().to_owned();
    fs::write(home.join("tree.toml"), "").unwrap();
    fs::create_dir(home.join("roads")).unwrap();
    let hash = crate::library::scan::sha256_hex(b"/old");
    let paths = ["json", "previous.json"].map(|ext| format!("roads/{hash}.{ext}"));
    for rel in &paths {
        fs::write(home.join(rel), r#"{"v":1,"stages":[]}"#).unwrap();
    }
    AFTER_READ.set(Some(Box::new(move |rel| {
        if rel == "tree.toml" {
            crate::ledger::road::Moving::begin(&home, Path::new("/old"), Path::new("/new"))
                .finish(true)
                .unwrap();
        }
    })));
    let (_, written, _) = exported(tmp.path());
    AFTER_READ.set(None);
    for rel in &paths {
        assert!(
            written["left_out"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["path"] == rel.as_str()
                    && row["why"].as_str().unwrap().contains("missing")),
            "{written}"
        );
    }
}

const GROUPS: &str =
    r#"{"v":1,"rev":1,"names":{"work":"Office"},"own":[{"id":"g-1","name":"Garden"}],"bots":{}}"#;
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
    fs::write(home.join("team/groups.json"), GROUPS).unwrap();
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

/// The user can hold the only copy of a skill in Nunchiro's own folder. The file does not carry it and says so.
#[test]
fn the_skills_in_nunchiros_own_folder_are_named_for_the_user() {
    let from = filled_home(&dir("project"));
    let out = dir("file");
    let written = |name: &str| {
        let file = out.join(name);
        let said = export(&from, &file).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("my own words"), "the file carries no skill");
        let left: Value = serde_json::from_str(&text).unwrap();
        let left = left["left_out"].as_array().unwrap().clone();
        let own = left.into_iter().filter(|l| {
            let path = l["path"].as_str().unwrap();
            path.starts_with("library/")
        });
        (said, own.collect::<Vec<_>>())
    };
    let skills = from.join("library/skills");
    let folder = format!("{}", skills.display());
    let (said, own) = written("none.json");
    assert!(!said.contains(&folder) && own.is_empty(), "{said} {own:?}");
    fs::create_dir_all(skills.join("review")).unwrap();
    fs::write(skills.join("review/SKILL.md"), "my own words").unwrap();
    fs::create_dir_all(skills.join("broken")).unwrap();
    fs::write(skills.join(".DS_Store"), "").unwrap();
    let (said, own) = written("two.json");
    assert!(said.contains(&folder), "{said}");
    let paths: Vec<_> = own.iter().map(|l| l["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["library/skills/broken", "library/skills/review"]);
    assert!(
        own.iter()
            .all(|l| l["why"].as_str().unwrap().contains("copy"))
    );
    fs::remove_dir_all(&skills).unwrap();
    fs::write(&skills, "").unwrap();
    let (said, own) = written("unreadable.json");
    assert!(said.contains(&folder), "{said}");
    assert_eq!(own.len(), 1, "a folder that cannot be read: {own:?}");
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
    let groups = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    assert_eq!(
        groups(&fs::read_to_string(to.join("team/groups.json")).unwrap()),
        groups(GROUPS),
        "own groups and changed names go along"
    );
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
        "pid": 7, "ran_mode": "bypassPermissions", "start_mode": "full-access", "next_mode": "full-access", "home_mode": "full", "permission_mode": "bypassPermissions",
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
        "next_mode",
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

const ARCHIVE: &str = "task-archive.jsonl";

/// The bundle that an export of `home` wrote, and the line that it printed.
fn exported(home: &Path) -> (PathBuf, Value, String) {
    let file = dir("archive-out").join("export.json");
    let said = export(home, &file).unwrap();
    let written = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    (file, written, said)
}

#[test]
fn the_task_archive_goes_out_last_and_masked_line_by_line() {
    let from = filled_home(&dir("archive-proj"));
    let whole = json!({"v": 1, "id": "t1", "notes": [{"text": format!("say \"{PLANTED}\"")}]});
    let cut = format!(r#"{{"v":1,"id":"t2","title":"token: {PLANTED} 질"#);
    let cut = &cut.as_bytes()[..cut.len() - 1]; // a write that ended inside a letter
    let bytes = [whole.to_string().as_bytes(), b"\n", cut].concat();
    fs::write(from.join(ARCHIVE), bytes).unwrap();
    let order = std::rc::Rc::new(std::cell::RefCell::new(vec![]));
    let reads = order.clone();
    AFTER_READ.set(Some(Box::new(move |rel| {
        reads.borrow_mut().push(rel.to_string())
    })));
    let (file, written, _) = exported(&from);
    AFTER_READ.set(None);
    assert!(!written.to_string().contains("PLANTEDsecret"));
    let text = written["files"][ARCHIVE].as_str();
    let text = text.expect("the archive is not in the bundle");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    let first: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(first["id"], "t1");
    let note = first["notes"][0]["text"].as_str().unwrap();
    assert!(note.contains("[redacted:"), "{note}");
    assert!(lines[1].contains(r#""id":"t2""#), "{text}");
    assert_eq!(order.borrow().last().unwrap(), ARCHIVE);
    let to = dir("archive-to");
    import(&to, &file).unwrap();
    // The import masks once more: a whole line comes back as it is, a cut one only keeps its secret out.
    let back = fs::read_to_string(to.join(ARCHIVE)).unwrap();
    assert_eq!(back.lines().next(), Some(lines[0]));
    assert_eq!(back.lines().count(), 2, "{back}");
    assert!(!back.contains("PLANTEDsecret"), "{back}");
}

#[test]
fn an_archive_that_cannot_go_along_is_named_and_stops_no_export() {
    type Make = fn(&Path);
    let cases: [(&str, Make); 3] = [
        ("over the size limit", |path| {
            let file = fs::File::create(path).unwrap();
            file.set_len(FILE_MAX + 1).unwrap();
        }),
        ("not a plain file", |path| fs::create_dir(path).unwrap()),
        ("Permission denied", |path| {
            use std::os::unix::fs::PermissionsExt;
            fs::write(path, "{}\n").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o0)).unwrap();
        }),
    ];
    for (why, make) in cases {
        let from = dir("archive-stays");
        fs::write(from.join("layout.toml"), "").unwrap();
        make(&from.join(ARCHIVE));
        let (file, written, said) = exported(&from);
        assert!(said.contains(ARCHIVE) && said.contains(why), "{said}");
        assert!(written["files"].get(ARCHIVE).is_none());
        let left = written["left_out"].as_array().unwrap().iter();
        let left: Vec<_> = left.filter(|l| l["path"] == ARCHIVE).collect();
        assert_eq!(left.len(), 1, "{left:?}");
        let to = dir("archive-stays-to");
        import(&to, &file).unwrap();
        assert!(!to.join(ARCHIVE).exists());
    }
}

/// Four files at their limit fill the bundle to its last byte. The dots pass the mask as they are.
#[test]
fn an_archive_past_the_room_of_the_bundle_is_left_out() {
    let from = dir("archive-full");
    fs::create_dir_all(from.join("team/bot1")).unwrap();
    let full = ".".repeat(FILE_MAX as usize);
    let names = [
        "tree.toml",
        "layout.toml",
        "team/bot1/a.md",
        "team/bot1/b.md",
    ];
    for name in names {
        fs::write(from.join(name), &full).unwrap();
    }
    fs::write(from.join(ARCHIVE), "{\"v\":1}\n").unwrap();
    let (_, written, said) = exported(&from);
    assert!(
        said.contains("task-archive.jsonl (over the size limit)"),
        "{said}"
    );
    let files = written["files"].as_object().unwrap();
    assert!(names.iter().all(|name| files.contains_key(*name)));
    assert!(!files.contains_key(ARCHIVE));
    fs::remove_dir_all(from).unwrap();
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

/// What `team/groups.json` and the group of `bot1` are in a fresh home after an export and an import.
fn groups_carried(groups: Value, first: Value) -> (Value, Value) {
    let project = dir("groups-project");
    let from = filled_home(&project);
    fs::write(from.join("team/groups.json"), groups.to_string()).unwrap();
    fs::write(from.join("team/bot1/group.json"), first.to_string()).unwrap();
    let file = dir("groups-file").join("export.json");
    export(&from, &file).unwrap();
    let to = dir("groups-to");
    import(&to, &file).unwrap();
    let read =
        |rel: &str| -> Value { serde_json::from_slice(&fs::read(to.join(rel)).unwrap()).unwrap() };
    let carried = (read("team/groups.json"), read("team/bot1/group.json"));
    for d in [&project, &from, &to, file.parent().unwrap()] {
        let _ = fs::remove_dir_all(d);
    }
    carried
}

/// Masked, two of them would be the same or too long, and the new home could read no group at all.
#[test]
fn a_group_name_with_a_password_is_left_out_and_the_other_groups_go_along() {
    let carried = groups_carried(
        json!({"v":1,"rev":3,"names":{"work":"password: office","money":"Bills"},"own":[
            {"id":"g-1","name":"Garden"},
            {"id":"g-2","name":"password: alpha"},
            {"id":"g-3","name":"password: beta"}],
            "bots":{"bot1":"g-2","bot2":"g-1","bot3":"code"},"moved":["bot1"]}),
        json!({"v":1,"group":"money","own":"My notes for the shop, password: alpha"}),
    );
    let groups = json!({"v":1,"rev":3,"names":{"money":"Bills"},"own":[{"id":"g-1","name":"Garden"}],
        "bots":{"bot2":"g-1","bot3":"code"},"moved":["bot1"]});
    assert_eq!(carried, (groups, json!({"v":1,"group":"money"})));
}

/// The built-in group has its own name again, which an own group took.
#[test]
fn a_built_in_group_that_gets_its_name_back_in_an_export_has_it_alone() {
    let (groups, _) = groups_carried(
        json!({"v":1,"rev":3,"names":{"work":"password: office","code":"Lab"},"own":[
            {"id":"g-1","name":"Work"},{"id":"g-2","name":"Garden"}],
            "bots":{"bot1":"g-1","bot2":"g-2"}}),
        json!({"v":1,"group":"money"}),
    );
    assert_eq!(groups["own"], json!([{"id":"g-2","name":"Garden"}]));
    assert_eq!(
        (&groups["names"], &groups["bots"]),
        (&json!({"code":"Lab"}), &json!({"bot2":"g-2"}))
    );
}

/// Only a name that a built-in group shows again is taken: the others have nothing to do with the password.
#[test]
fn a_group_name_with_a_password_takes_no_other_group_with_it() {
    let secret = json!({"id":"g-9","name":"password: garden"});
    let first = json!({"v":1,"group":"money"});
    let carried = |names: Value, own: Value| {
        let mut all = own.as_array().unwrap().clone();
        all.push(secret.clone());
        let store = json!({"v":1,"rev":3,"names":names,"own":all,"bots":{"bot1":"g-1"}});
        groups_carried(store, first.clone()).0
    };
    // An own group with the name that a renamed built-in one left, and two built-in ones that changed their names.
    for names in [
        json!({"work":"Office"}),
        json!({"work":"Code","code":"Office"}),
    ] {
        let own = json!([{"id":"g-1","name":"Work"}]);
        assert_eq!(
            carried(names.clone(), own.clone()),
            json!({"v":1,"rev":3,"names":names,"own":own,"bots":{"bot1":"g-1"}})
        );
    }
    let swapped = json!({"work":"Code","code":"Work"});
    let own = json!([{"id":"g-1","name":"Garden"}]);
    assert_eq!(carried(swapped.clone(), own)["names"], swapped);
}

/// Work shows its own name again, so Code cannot be called Work, so an own group cannot be called Code.
#[test]
fn a_built_in_name_that_comes_back_can_free_the_next_one() {
    let (groups, _) = groups_carried(
        json!({"v":1,"rev":3,"names":{"work":"password: office","code":"Work","life":"Home"},"own":[
            {"id":"g-1","name":"Code"},{"id":"g-2","name":"Life"}],
            "bots":{"bot1":"g-1","bot2":"g-2"}}),
        json!({"v":1,"group":"money"}),
    );
    assert_eq!(groups["names"], json!({"life":"Home"}));
    assert_eq!(groups["own"], json!([{"id":"g-2","name":"Life"}]));
    assert_eq!(groups["bots"], json!({"bot2":"g-2"}));
}
