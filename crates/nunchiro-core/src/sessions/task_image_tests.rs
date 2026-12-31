//! Confinement and access tests for reading a task's stored image link without a live session.
use super::*;
use crate::access::{
    AgentAccess, BrowserAccess, BrowserRole, CallerClass, HomeLockedAccess, OwnerAccess,
    PeerAccess, RouteKind, TokenAccess, TokenScope, access_row, authorize,
};
use crate::tree::{TreeEdit, check_edit};
use serde_json::json;
use std::sync::Mutex;

const PNG_1X1: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0a, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xae,
    0x42, 0x60, 0x82,
];

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, Mutex<Sessions>) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let proj = tmp.path().join("proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    let edit = check_edit(TreeEdit::Add {
        project: proj.to_string_lossy().into_owned(),
        added: true,
    })
    .unwrap();
    sessions
        .handle(Request::Tree(TreeReq::TreeEdit { edit }))
        .unwrap();
    (
        tmp,
        home,
        fs::canonicalize(proj).unwrap(),
        Mutex::new(sessions),
    )
}

fn write_ledger(home: &Path, tasks: serde_json::Value) {
    fs::write(
        home.join("ledger.json"),
        json!({"version": 1, "next": 9, "tasks": tasks}).to_string(),
    )
    .unwrap();
}

fn run_req(reg: &Mutex<Sessions>, home: &Path, req: Request) -> Response {
    match Sessions::run_off_lock_io(reg.lock().unwrap(), home, req) {
        Ok(reply) => reply,
        Err((_, _)) => Err("not handled off-lock".into()),
    }
}

fn file_read(root: &str, path: &str) -> Request {
    Request::FileRead {
        root: root.into(),
        path: path.into(),
    }
}

#[test]
fn task_image_reads_stored_png_without_session_and_caps_at_2mb() {
    let (_tmp, home, proj, reg) = setup();
    fs::write(proj.join("mockup.png"), PNG_1X1).unwrap();
    let mut huge = PNG_1X1.to_vec();
    huge.resize(files::MAX_READ as usize + 64, 0);
    fs::write(proj.join("huge.png"), &huge).unwrap();
    write_ledger(
        &home,
        json!([
            {"id": "t1", "place": proj, "title": "Pic", "created": 1, "updated": 1,
             "links": [{"kind": "file", "path": "mockup.png"}, {"kind": "file", "path": "huge.png"}]}
        ]),
    );
    let Reply::File(ok) = run_req(&reg, &home, file_read("task:t1", "mockup.png")).unwrap() else {
        panic!("expected File reply");
    };
    assert_eq!(ok.kind, files::Kind::Image);
    assert!(!ok.too_large);
    assert_eq!(ok.data.as_deref(), Some(PNG_1X1));
    assert!(ok.text.is_none());

    let Reply::File(big) = run_req(&reg, &home, file_read("task:t1", "huge.png")).unwrap() else {
        panic!("expected File reply");
    };
    assert_eq!(big.kind, files::Kind::Image);
    assert!(big.too_large);
    assert!(big.data.is_none());
    assert!(big.text.is_none());

    // List, search and write never accept task: roots.
    assert!(
        run_req(
            &reg,
            &home,
            Request::FilesList {
                root: "task:t1".into(),
                path: String::new(),
            },
        )
        .is_err()
    );
    assert!(
        run_req(
            &reg,
            &home,
            Request::FileWrite {
                root: "task:t1".into(),
                path: "mockup.png".into(),
                text: "x".into(),
                hash: "0".into(),
            },
        )
        .is_err()
    );
}

#[test]
fn task_image_refuses_link_outward_inward_dotdot_and_dotgit() {
    let (tmp, home, proj, reg) = setup();
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.png"), PNG_1X1).unwrap();
    fs::write(proj.join("real.png"), PNG_1X1).unwrap();
    fs::create_dir_all(proj.join(".git")).unwrap();
    fs::write(proj.join(".git/pic.png"), PNG_1X1).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.png"), proj.join("out.png")).unwrap();
    std::os::unix::fs::symlink(proj.join("real.png"), proj.join("in.png")).unwrap();
    write_ledger(
        &home,
        json!([
            {"id": "t1", "place": proj, "title": "Links", "created": 1, "updated": 1, "links": [
                {"kind": "file", "path": "out.png"},
                {"kind": "file", "path": "in.png"},
                {"kind": "file", "path": "../outside/secret.png"},
                {"kind": "file", "path": ".git/pic.png"}
            ]}
        ]),
    );
    for bad in ["out.png", "in.png", "../outside/secret.png", ".git/pic.png"] {
        assert!(
            run_req(&reg, &home, file_read("task:t1", bad)).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn task_image_refuses_changed_link_and_removed_task() {
    let (_tmp, home, proj, reg) = setup();
    fs::write(proj.join("v1.png"), PNG_1X1).unwrap();
    fs::write(proj.join("v2.png"), PNG_1X1).unwrap();
    write_ledger(
        &home,
        json!([
            {"id": "t1", "place": proj, "title": "Updated", "created": 1, "updated": 1,
             "links": [{"kind": "file", "path": "v2.png"}]}
        ]),
    );
    assert!(run_req(&reg, &home, file_read("task:t1", "v1.png")).is_err());
    assert!(run_req(&reg, &home, file_read("task:t1", "v2.png")).is_ok());
    // Removed task is refused.
    write_ledger(&home, json!([]));
    assert!(run_req(&reg, &home, file_read("task:t1", "v2.png")).is_err());
}

#[test]
fn task_image_refuses_another_project() {
    let (tmp, home, proj, reg) = setup();
    let other = tmp.path().join("other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("pic.png"), PNG_1X1).unwrap();
    let other_abs = fs::canonicalize(other.join("pic.png")).unwrap();
    write_ledger(
        &home,
        json!([
            {"id": "t1", "place": other, "title": "Unregistered", "created": 1, "updated": 1,
             "links": [{"kind": "file", "path": "pic.png"}]},
            {"id": "t2", "place": proj, "title": "Cross", "created": 2, "updated": 2,
             "links": [{"kind": "file", "path": other_abs}]}
        ]),
    );
    assert!(run_req(&reg, &home, file_read("task:t1", "pic.png")).is_err());
    assert!(
        run_req(
            &reg,
            &home,
            file_read("task:t2", other_abs.to_str().unwrap()),
        )
        .is_err()
    );
}

#[test]
fn task_image_refuses_text_and_svg_files() {
    let (_tmp, home, proj, reg) = setup();
    fs::write(proj.join("notes.txt"), "private text").unwrap();
    fs::write(proj.join("fake.png"), "not really a png").unwrap();
    fs::write(
        proj.join("vec.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    )
    .unwrap();
    write_ledger(
        &home,
        json!([
            {"id": "t1", "place": proj, "title": "Text", "created": 1, "updated": 1, "links": [
                {"kind": "file", "path": "notes.txt"},
                {"kind": "file", "path": "fake.png"},
                {"kind": "file", "path": "vec.svg"}
            ]}
        ]),
    );
    for bad in ["notes.txt", "fake.png", "vec.svg"] {
        assert!(
            run_req(&reg, &home, file_read("task:t1", bad)).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn task_image_refuses_agent_paired_browser_token_and_peer_machine() {
    let (_tmp, _home, proj, reg) = setup();
    let req = file_read("task:t1", "mockup.png");
    let row = access_row(&req);
    assert_eq!(row.owner, OwnerAccess::Any);
    assert_eq!(row.agent_session, AgentAccess::Deny);
    assert_eq!(row.token_session, TokenAccess::Never);
    assert_eq!(row.home_locked, HomeLockedAccess::Deny);
    assert_eq!(row.paired_browser, BrowserAccess::Deny);
    assert_eq!(row.peer_machine, PeerAccess::LocalOnly);
    assert_eq!(row.route, RouteKind::LocalOnly);
    let caller = crate::grants::Caller {
        id: "s1".into(),
        project: proj,
    };
    assert!(reg.lock().unwrap().check_agent(&caller, &req).is_err());
    let role = BrowserRole::Watch;
    let scope = TokenScope::Full;
    for caller in [
        CallerClass::PairedBrowser { role },
        CallerClass::OutsideToken { scope },
        CallerClass::PeerMachine { read_only: false },
    ] {
        assert!(authorize(file_read("task:t1", "mockup.png"), caller).is_err());
    }
}

#[test]
fn task_image_refuses_symlinked_project_root() {
    let (tmp, home, proj, reg) = setup();
    let outside = tmp.path().join("outside");
    let proj2 = tmp.path().join("proj2");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&proj2).unwrap();
    fs::write(outside.join("secret.png"), PNG_1X1).unwrap();
    fs::write(proj2.join("secret.png"), PNG_1X1).unwrap();
    let edit = check_edit(TreeEdit::Add {
        project: proj2.to_string_lossy().into_owned(),
        added: true,
    })
    .unwrap();
    reg.lock()
        .unwrap()
        .handle(Request::Tree(TreeReq::TreeEdit { edit }))
        .unwrap();
    write_ledger(
        &home,
        json!([
            {"id": "t1", "place": proj, "title": "Moved", "created": 1, "updated": 1,
             "links": [{"kind": "file", "path": "secret.png"}]}
        ]),
    );
    fs::remove_dir(&proj).unwrap();
    std::os::unix::fs::symlink(&outside, &proj).unwrap();
    assert!(run_req(&reg, &home, file_read("task:t1", "secret.png")).is_err());

    fs::remove_file(&proj).unwrap();
    std::os::unix::fs::symlink(&proj2, &proj).unwrap();
    assert!(run_req(&reg, &home, file_read("task:t1", "secret.png")).is_err());
}
