//! Unit tests kept out of `outward.rs`: skipping exact unquoted `2>/dev/null` in
//! `tokenize_statements` while keeping every other redirection fail-closed.
use super::*;
use serde_json::json;

fn bash(c: &str) -> Option<Kind> {
    kind("Bash", &json!({ "command": c }))
}

#[test]
fn read_only_searches_with_exact_stderr_dev_null_do_not_ask() {
    for c in [
        r#"grep -rn "published\|schema.json" src 2>/dev/null | head -5"#,
        "grep -rn published src 2>/dev/null",
        "rg visibility web/src 2>/dev/null | wc -l",
        "grep -rn publish src 2>/dev/null; echo ok",
        "grep -rn publish src 2>/dev/null && echo ok",
        "grep -rn publish src 2>/dev/null|head -5",
        "rg visibility web/src 2>/dev/null\necho ok",
    ] {
        assert_eq!(bash(c), None, "expected no publish ask for: {c}");
    }
}

#[test]
fn stderr_dev_null_does_not_bypass_publish_or_other_redirections() {
    for c in [
        "npm publish 2>/dev/null",
        "2>/dev/null npm publish",
        "grep -rn publish src 2>/dev/null | sh",
        "rg --pre 'npm publish' x 2>/dev/null",
        "grep publish x 2>/tmp/run.sh",
        "grep publish x >/dev/null",
        "grep publish x 1>/dev/null",
        "grep publish x 2>&1",
        "grep publish x &>/dev/null",
        "grep publish x 2>>/dev/null",
        "grep publish x 2>/dev/null2",
        "grep publish x 2>/dev/nullx",
        "grep publish x foo2>/dev/null",
        "grep publish x 2> /dev/null",
        "grep publish x 2>/dev/null &",
        "grep publish x 2>/dev/null >/tmp/out",
    ] {
        assert_eq!(
            bash(c),
            Some(Kind::Publish),
            "expected Publish ask for: {c}"
        );
    }
}
