//! Unit tests kept out of `queue/risk.rs`: single-quoted literal `${` in safe read-only search
//! commands and fail-closed guards for every other `${` shape.
use super::*;

fn bash(c: &str) -> bool {
    risky(
        Some("Bash"),
        &serde_json::json!({ "command": c }).to_string(),
        Path::new("/w/proj"),
    )
}

#[test]
fn single_quoted_literal_brace_in_read_only_search_is_not_risky() {
    for c in [
        "rg -e 'h-${' web/src",
        "grep -rn '${foo}' crates/nunchiro-core/src",
        "git grep '${bar}'",
        "rg 'h-${' web/src | head -20",
        "rg 'h-${' web/src 2>/dev/null | head -20",
        "rg 'h-${' web/src | wc -l",
    ] {
        assert!(!bash(c), "expected safe read-only search: {c}");
    }
}

#[test]
fn non_literal_or_non_search_brace_commands_stay_risky() {
    for c in [
        r#"rg -e "h-${x}" web/src"#,
        "rg -e h-${x} web/src",
        r#"sh -c 'rg "${x}"'"#,
        "bash -c 'echo ${HOME}'",
        "python3 -c '${x}'",
        "eval '${x}'",
        "awk '${x}'",
        "echo '${x}' | sh",
        "echo '${x}'",
        "rg --pre 'cmd' 'h-${' web/src",
        "rg --pre-glob '*.txt' 'h-${' web/src",
        "git -c core.fsmonitor=x grep '${bar}'",
        "git grep -O'sh' '${bar}'",
        "rg 'h-${' web/src | sh",
        "rg 'h-${' web/src && echo ${HOME}",
        "rg 'h-${' web/src && echo '${HOME}'",
        "rg 'h-${' web/src && rm -rf /",
        "rg 'h-${' web/src; rm -rf /tmp/x",
        "rg 'h-${' web/src && touch evil",
        "rg 'h-${",
        r#"rg "foo\"'${HOME}'""#,
        "rg 'h-${' /etc/passwd",
        "rg 'h-${' ../secret",
        "rg 'h-${' .git/config",
        "rg 'h-${' $HOME",
        "rg 'h-${' web/src > out.txt",
        "rg 'h-${' web/src >/dev/null",
        "2>/dev/null rg 'h-${' web/src",
        r#"rg 'h-${' "$(id)""#,
        "rg 'h-${' `id`",
    ] {
        assert!(bash(c), "expected risky command: {c}");
    }
}
