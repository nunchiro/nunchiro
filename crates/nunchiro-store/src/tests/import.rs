use super::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const PLAN: &str = r#"{"v":1,"stages":[{"name":"Now","cards":[],"new":1.5}]}"#;
const ARCHIVE: &[u8] =
    b"{\"v\":1,\"id\":\"t0\",\"project\":\"/w/closed\"}\nhunter2 \xff\n\n{\"v\":9}\r\n{\"cut\":";

/// The name of the plan file of a project.
fn plan(path: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(path.as_bytes());
    let name: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("roads/{name}")
}
pub(super) fn ledger() -> Value {
    let note = |by: &str, role: &str, text: &str| json!({"text": text, "by": by, "name": "n", "role": role, "at": 8});
    json!({
        "version": 2, "next": 9, "classic_migrated": true, "new": {"a": [1, null]},
        "tasks": [
            {"id": "t2", "created": 5, "place": "/w/app", "title": "hunter2 \u{e9}", "new": 7,
             "worktrees": ["/w/app", "/w/app/inner/x", "/w/application"],
             "ready": {"worktree": "/w/app/.wt/1", "new": true},
             "notes": [note("user", "answer", "Which? → this"), note("s1", "", "from an agent")],
             "lines": {"goal": note("user", "", "my goal"), "now": note("s1", "", "x")},
             "told": [{"at": 9, "session": "s1", "name": "n", "text": "do it"}],
             "review": {"revision": "abc", "pass": false, "note": "not yet", "by": "s2", "name": "n", "at": 10},
             "seats": [{"session": "s1", "worktree": "/w/app/inner", "at": 6}, {"session": "s2", "worktree": null}]},
            {"id": "t1", "created": 6, "place": "/h/me", "worktrees": [], "review": {"pass": true, "note": "", "by": "s2"}},
            {"id": "t3", "created": 7, "place": "", "ready": null}],
        "places": {"/w/app": {"way": "team"}, "/w/rule": {}},
        "hosted": ["/w/app", "/w/hosted"],
        "take_state": {"s1": {"at": 3}},
        "owed": [{"id": "quota-t2", "to": "s1", "line": "go", "at": 5}, {"id": "close-t1-4", "to": "s1", "line": "go", "at": 4}],
    })
}
pub(super) fn board() -> Value {
    let card = |id: &str| json!({"id": id, "title": "hunter2", "waits_on": [], "new": {}});
    json!({
        "version": 1, "columns": [{"id": "a"}], "config_stamp": [1, -2, 3, 4, 5, 6], "config_error": null,
        "manual": [card("c2"), card("c1")],
        "deleted": [{"card": card("c3"), "at": 0, "waited_by": []}, {"card": card("c3"), "at": 1, "waited_by": ["c1"]}],
        "seen": {"s1": 4}, "held": {}, "resolved": {"x y": 5}, "done_at": {"s1": 6}, "item_meta": {"t2": {"note": "n"}}, "new": [],
    })
}
/// A home with each case that the old files can hold.
pub(super) fn home(dir: &Path) -> OldFiles {
    let home = dir.join("home");
    for folder in ["roads", "packages"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    let app = plan("/w/app");
    let (ledger, board) = (ledger().to_string(), board().to_string());
    let all: [(String, &[u8]); 11] = [
        ("ledger.json".into(), ledger.as_bytes()),
        ("board.json".into(), board.as_bytes()),
        ("task-archive.jsonl".into(), ARCHIVE),
        (format!("{app}.json"), PLAN.as_bytes()),
        (format!("{app}.previous.json"), b"{\n \"v\": 1\n}\n"),
        (format!("{}.json", plan("/w/plan")), PLAN.as_bytes()),
        // Nobody knows its project, and a damaged one that was set aside.
        (format!("{}.json", plan("/w/gone")), PLAN.as_bytes()),
        (format!("{app}.json.v1.x.aside"), b"{\n\xff\n"),
        (
            "packages/t2.json".into(),
            br#"{"excerpt":[{"text":"hunter2","who":"K","by":"a session","at":3}],"see":[{"text":"a page","approved":{"by":"the user","at":4}},{"text":"no","approved":null}]}"#,
        ),
        ("packages/t1.json".into(), b"{\"cut"),
        ("packages/.tmp".into(), b""),
    ];
    for (name, bytes) in all {
        fs::write(home.join(name), bytes).unwrap();
    }
    OldFiles {
        home,
        user: "/h/me".into(),
        projects: vec!["/w/app/inner".into(), "/w/plan".into()],
    }
}
fn bytes(home: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let folders = [home.into(), home.join("roads"), home.join("packages")];
    let all = folders.iter().flat_map(|f| fs::read_dir(f).unwrap());
    let all = all.map(|e| e.unwrap().path()).filter(|p| p.is_file());
    all.map(|p| (p.clone(), fs::read(p).unwrap())).collect()
}

#[test]
fn every_record_of_the_old_files_comes_over_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let (from, db) = (home(dir.path()), dir.path().join("nunchiro.db"));
    let before = bytes(&from.home);
    let counts = from.import(&db, "store-1").unwrap();
    assert_eq!(from.check(&db), Ok(counts.clone()));
    assert_eq!(bytes(&from.home), before, "the old files are only read");
    for (what, n) in [
        ("projects", 7),
        ("lines to send", 2),
        ("words answer", 1),
        ("words goal", 1),
        ("words told", 1),
        ("words changes", 1),
        ("words quote", 1),
        ("words approved", 1),
        ("steps review", 2),
        ("steps worker", 2),
        ("records task", 3),
        ("records place", 2),
        ("records hosted", 2),
        ("records take", 1),
        ("records ledger", 4),
        ("records card", 2),
        ("records deleted", 2),
        ("records board", 5),
        ("records road", 2),
        ("records road_previous", 1),
        ("records package", 1),
        ("lines task-archive.jsonl ok", 2),
        ("lines task-archive.jsonl damaged", 2),
        ("lines task-archive.jsonl tail", 1),
        ("lines roads tail", 1),
        ("lines roads damaged", 1),
        ("lines packages tail", 2),
    ] {
        assert_eq!(counts.get(what), Some(&n), "{what}");
    }

    // The store opens it, in the order of the lists, and the first change comes after the start of the history.
    let store = Store::open(&db).unwrap();
    let state = store.read();
    let tasks: Vec<&str> = state.list("task").into_iter().map(|(k, _)| k).collect();
    assert_eq!((state.n, tasks), (10, vec!["t2", "t1", "t3"]));
    assert_eq!(put(&store, "t9", "x"), Ok(11));
    drop(store);

    // A path is stored with the innermost project around it, and a longer name beside a project is no part of it.
    let sql = Connection::open(&db).unwrap();
    let text = |q: &str| sql.query_row(q, [], |r| r.get::<_, String>(0)).unwrap();
    let id = |path: &str| text(&format!("SELECT id FROM project WHERE path = '{path}'"));
    let (app, inner) = (id("/w/app"), id("/w/app/inner"));
    let task = text("SELECT body FROM record WHERE kind = 'task' AND key = 't2'");
    let task: Value = serde_json::from_str(&task).unwrap();
    let trees = json!([
        format!("project:{app}"),
        format!("project:{inner}/x"),
        "/w/application"
    ]);
    assert_eq!(task["worktrees"], trees);
    assert_eq!(task["ready"]["worktree"], format!("project:{app}/.wt/1"));
    assert_eq!(task["seats"][0]["worktree"], format!("project:{inner}"));
    assert_eq!(
        text("SELECT path FROM project WHERE kind = 'home'"),
        "/h/me"
    );
    let told = text(
        "SELECT at || who || session || whose || kind || key || heard FROM words WHERE part = 'told'",
    );
    assert_eq!(told, "9users1ownertaskt2@51");
    let quote =
        text("SELECT at || who || whose || key || heard || text FROM words WHERE part = 'quote'");
    assert_eq!(quote, "3Kownert2@50hunter2");
    let steps = text(
        "SELECT group_concat(kind || key || stays || started) FROM change JOIN save s ON s.id = save WHERE save = 1",
    );
    assert_eq!(
        steps,
        "reviewt2@51import,workert2@51import,workert2@51import,reviewt1@61import"
    );
    let of = "SELECT path FROM project p JOIN line l ON l.project = p.id";
    assert_eq!(text(of), "/w/closed");
}

#[test]
fn the_check_finds_each_loss() {
    let dir = tempfile::tempdir().unwrap();
    let (from, db) = (home(dir.path()), dir.path().join("nunchiro.db"));
    from.import(&db, "store-1").unwrap();
    let whole = fs::read(&db).unwrap();
    for (loss, named) in [
        (
            "DELETE FROM record WHERE kind = 'task' AND key = 't1'",
            "ledger.json: tasks",
        ),
        (
            "UPDATE record SET place = 3 - place WHERE kind = 'card'",
            "board.json: manual",
        ),
        (
            "UPDATE record SET body = json_remove(body, '$.ready.new') WHERE kind = 'task' AND key = 't2'",
            "ledger.json: tasks",
        ),
        (
            "UPDATE record SET body = replace(body, '1.5', '1.25') WHERE kind = 'road'",
            "roads/",
        ),
        (
            "UPDATE record SET key = 'c3@2' WHERE key = 'c3@1'",
            "no file holds",
        ),
        (
            "UPDATE record SET project = NULL WHERE key = 't2'",
            "no file holds",
        ),
        (
            "DELETE FROM record WHERE kind = 'board' AND key = 'new'",
            "board.json: new",
        ),
        (
            "UPDATE line SET bytes = x'68' WHERE why = 'damaged' AND place = 1",
            "task-archive.jsonl",
        ),
        (
            "UPDATE line SET why = 'ok' WHERE why = 'damaged' AND place = 1",
            "no file holds",
        ),
        (
            "DELETE FROM to_send WHERE id = 'quota-t2'",
            "ledger.json: owed",
        ),
        (
            "UPDATE project SET path = '/w/other' WHERE path = '/w/rule'",
            "ledger.json: places",
        ),
        (
            "DELETE FROM words WHERE part = 'goal'",
            "the start of the history",
        ),
        (
            "UPDATE change SET now = '{}' WHERE kind = 'worker'",
            "the start of the history",
        ),
        (
            "INSERT INTO record VALUES ('new kind', 'k', 0, NULL, '{}', 0)",
            "no file holds",
        ),
    ] {
        fs::write(&db, &whole).unwrap();
        let sql = Connection::open(&db).unwrap();
        assert_ne!(sql.execute(loss, []).unwrap(), 0, "{loss}");
        drop(sql);
        let said = from.check(&db).unwrap_err();
        assert!(said.contains(named), "{loss}: {said}");
        assert!(!said.contains("hunter2"), "{said}");
    }
}

#[test]
fn what_cannot_be_kept_stops_the_import_and_leaves_no_database() {
    type Spoil = fn(&mut Value, &mut Value);
    let spoils: [(&str, Spoil); 9] = [
        ("tasks, entry 2: its id stands there twice", |l, _| {
            l["tasks"][1]["id"] = "t2".into()
        }),
        ("tasks, entry 3: it has no id", |l, _| {
            l["tasks"][2]["id"] = 3.into()
        }),
        ("tasks, entry 1: a path looks like a stored one", |l, _| {
            l["tasks"][0]["worktrees"][1] = "project:p1".into()
        }),
        ("tasks has an unexpected form", |l, _| {
            l["tasks"] = "hunter2".into()
        }),
        ("owed, entry 1: it has an unknown field", |l, _| {
            l["owed"][0]["new"] = "hunter2".into()
        }),
        ("places, entry 1: it names no project", |l, _| {
            l["places"][""] = json!({})
        }),
        ("ledger.json has an unknown version", |l, _| {
            l["version"] = 3.into()
        }),
        ("board.json has an unknown version", |_, b| {
            b["version"] = "hunter2".into()
        }),
        ("a record has", |_, b| {
            b["manual"][0]["note"] = "x".repeat(4 << 20).into()
        }),
    ];
    let dir = tempfile::tempdir().unwrap();
    let (from, db) = (home(dir.path()), dir.path().join("nunchiro.db"));
    let stops = |why: &str| {
        let said = from.import(&db, "store-1").unwrap_err();
        assert!(said.contains(why), "{why}: {said}");
        assert!(!said.contains("hunter2"), "{said}");
        assert!(!db.exists(), "{why}");
    };
    for (why, spoil) in spoils {
        let (mut ledger, mut board) = (ledger(), board());
        spoil(&mut ledger, &mut board);
        fs::write(from.home.join("ledger.json"), ledger.to_string()).unwrap();
        fs::write(from.home.join("board.json"), board.to_string()).unwrap();
        stops(why);
    }
    fs::write(from.home.join("board.json"), "{\n\"hunter2").unwrap();
    fs::write(from.home.join("ledger.json"), ledger().to_string()).unwrap();
    stops("board.json cannot be read at line 2");
    fs::remove_file(from.home.join("board.json")).unwrap();
    std::os::unix::fs::symlink("t2.json", from.home.join("packages/t5.json")).unwrap();
    stops("packages/t5.json cannot be read");
    fs::remove_file(from.home.join("packages/t5.json")).unwrap();

    // A database that stands there already is never replaced. An empty home is a home too.
    from.import(&db, "store-1").unwrap();
    let first = fs::read(&db).unwrap();
    assert!(from.import(&db, "store-2").is_err());
    assert_eq!(fs::read(&db).unwrap(), first);
    let from = OldFiles {
        home: dir.path().join("none"),
        user: "/h/me".into(),
        projects: vec![],
    };
    assert_eq!(
        from.import(&dir.path().join("empty.db"), "store-3")
            .unwrap()["projects"],
        0
    );
}
