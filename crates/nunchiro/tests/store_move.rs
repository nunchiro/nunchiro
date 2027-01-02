//! No home gets the task database from a version that still uses the files, and such a version does not start on one.
use std::{collections::BTreeMap, ffi::OsString, fs, path::Path, process::Command};

fn said(home: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
        .args(args)
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_SESSION")
        .output()
        .unwrap();
    assert!(!out.status.success(), "{args:?} went through");
    String::from_utf8(out.stderr).unwrap()
}
fn files(home: &Path) -> BTreeMap<OsString, Vec<u8>> {
    let all = fs::read_dir(home).unwrap().map(|e| e.unwrap());
    all.map(|e| (e.file_name(), fs::read(e.path()).unwrap()))
        .collect()
}

/// Remove it together with `READY` in the core's `database.rs`.
#[test]
fn the_move_is_locked_until_everything_uses_the_database() {
    let home = std::env::temp_dir().join(format!("store-move-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir(&home).unwrap();
    let home = home.as_path();
    let ledger = r#"{"version":1,"next":2,"tasks":[{"id":"t1","place":""}]}"#;
    fs::write(home.join("ledger.json"), ledger).unwrap();
    let before = files(home);
    for args in [
        &["prepare"][..],
        &["finish"],
        &["restore", "--file", "copy"],
    ] {
        let said = said(home, &[&["store"], args].concat());
        assert!(
            said.contains("the move is not ready in this version"),
            "{said}"
        );
    }
    for args in [
        &["restore", "1"][..],
        &["prepare"],
        &["restore", "--file", "copy"],
    ] {
        let said = said(home, &[&["--machine", "other", "store"], args].concat());
        assert!(said.contains("the task database is local"), "{said}");
    }
    assert!(files(home) == before, "a refused move changed the home");

    let state = r#"{"v":1,"store":"a","schema":1,"head":0,"moved_at":1}"#;
    fs::write(home.join("store.state"), state).unwrap();
    let said = said(home, &["serve"]);
    assert!(said.contains("cannot use the task database"), "{said}");
    assert_eq!(
        fs::read_to_string(home.join("ledger.json")).unwrap(),
        ledger
    );
    fs::remove_dir_all(home).unwrap();
}
