use super::{CODEX, refresh_before_copy};
use std::{fs, os::unix::fs::PermissionsExt};

#[test]
fn refreshes_once_before_copies_and_refuses_a_dead_source() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("refresh-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let source = root.canonicalize().unwrap();
    let program = source.join("fake-codex");
    fs::write(
        &program,
        r#"#!/bin/sh
read -r init
echo '{"id":1,"result":{}}'
read -r ready
read -r request
echo "$request" >> "$CODEX_HOME/requests"
if test -f "$CODEX_HOME/dead"; then
  echo '{"id":2,"error":{"message":"sensitive provider response"}}'
else
  echo '{"id":2,"result":{"account":{"type":"chatgpt"}}}'
fi
read -r done
"#,
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    CODEX.with(|p| *p.borrow_mut() = Some(program));
    let auth = source.join("auth.json");
    fs::write(&auth, br#"{"tokens":{}}"#).unwrap();
    for _ in 0..4 {
        refresh_before_copy(Some(&source), false).unwrap();
    }
    let second = source.join("second");
    fs::create_dir(&second).unwrap();
    let stamp = "2026-01-01T00:00:00Z";
    let at = crate::usage::epoch(stamp).unwrap() as u64;
    fs::write(
        second.join("auth.json"),
        serde_json::json!({"tokens":{},"last_refresh":stamp}).to_string(),
    )
    .unwrap();
    super::refresh_at(Some(&second), at + 86399, false).unwrap();
    assert!(!second.join("requests").exists());
    super::refresh_at(Some(&second), at + 86400, false).unwrap();
    assert!(second.join("requests").exists());
    refresh_before_copy(Some(&source), false).unwrap();
    let request: serde_json::Value =
        serde_json::from_slice(&fs::read(source.join("requests")).unwrap()).unwrap();
    assert_eq!(request["method"], "account/read");
    assert_eq!(request["params"]["refreshToken"], true);
    fs::write(&auth, br#"{"tokens":{"expired":true}}"#).unwrap();
    fs::write(source.join("dead"), "").unwrap();
    let refusal = refresh_before_copy(Some(&source), false).unwrap_err();
    assert!(refusal.contains("Sign in again") && !refusal.contains("sensitive"));
    CODEX.with(|p| *p.borrow_mut() = None);
    fs::remove_dir_all(source).unwrap();
}
