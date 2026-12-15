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
        "rg -rn 'h-${[0-9]+}' web/src | head -20",
        "grep -rn '${foo}' crates/nunchiro-core/src",
        "grep -rn '${foo}' crates/nunchiro-core/src | sort -u | wc -l",
        "git grep '${bar}'",
        "git grep -n '${bar}'",
        "git grep -e '${bar}'",
        "rg 'h-${' web/src | head -20",
        "rg 'h-${' web/src 2>/dev/null | head -20",
        "rg 'h-${' web/src | wc -l",
        "rg -n 'h-${' web/src | cut -d: -f1 | uniq -c",
        "rg --line-number --no-heading --color=never --fixed-strings 'h-${' web/src",
        "rg -t rust -g '*.rs' -A 2 -B 1 -m 10 'h-${' crates/nunchiro-core/src | tail -n 5",
        "rg -- 'h-${' web/src | tr -d '\\r' | cat -n",
        "grep -2 -in '${foo}' crates/nunchiro-core/src | sort -rn -k 1,2 -t :",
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
        // Strict flag allowlist, short-flag digit bypasses, and companion hardening.
        "git grep --open='touch PWNED;:' '${x}'",
        "git grep --op=sh '${bar}'",
        "git grep -9O'cmd;:' '${x}'",
        "git grep -1Osh '${bar}'",
        "git grep -n9O'cmd;:' '${x}'",
        "git grep --no-index '${bar}'",
        "rg --hostname-bin=./x.sh -F '${x}' src",
        "rg -z '${bar}' web/src",
        "rg --search-zip '${bar}' web/src",
        "rg --unknown-flag '${bar}' web/src",
        "grep -Z '${bar}' web/src",
        "grep --decompress '${bar}' web/src",
        "rg '${x}' src | sort --compress-prog=./c.sh -S 1M",
        "rg 'h-${' web/src | sort -S 1b --compress=sh",
        "rg '${x}' src | sort --out=Makefile",
        "rg '${x}' src | sort --outp=src/main.rs",
        "rg '${x}' src | sort -o out",
        "rg '${x}' src | sort -T/tmp",
        "rg '${x}' src | sort --temporary-directory=/tmp",
        "rg '${x}' src | sort Cargo.toml",
        "rg '${x}' src | uniq - src/main.rs",
        "rg 'h-${' web/src; uniq Cargo.toml src/lib.rs",
        "rg 'h-${' web/src; sort --files0=list.txt",
        "rg 'h-${' web/src && head -20",
        "rg 'h-${' web/src || wc -l",
        "rg 'h-${' web/src | cat /etc/passwd",
        "rg 'h-${' web/src | head -n 5 Cargo.toml",
        "rg 'h-${' web/src | cut -d: -f1 Cargo.toml",
        "rg 'h-${' web/src | tr /etc/passwd a",
        "grep -5f/etc/passwd '${x}'",
        "rg -0f/etc/passwd '${bar}' web/src",
        "rg -0f.git/config '${bar}' web/src",
        "rg 'h-${' /Users/alice/env=prod/secrets.json",
        "rg 'h-${' ../other/a=b.txt",
        "rg 'h-${' '.git/a=b'",
        "rg 'h-${' .g?t/config",
        "rg 'h-${' web/src/*",
        r"rg 'a\'${HOME}'' web/src",
        "rg $'${HOME}' web/src",
        r#"rg $"${HOME}" web/src"#,
        "rg 'h-${' web/src |& head -5",
        "rg 'h-${' web/src &",
        "FOO=1 rg 'h-${' web/src",
    ] {
        assert!(bash(c), "expected risky command: {c}");
    }
}

#[test]
fn hardened_flags_and_positional_equals_without_braces_stay_risky() {
    for c in [
        "git grep --open='touch PWNED;:' foo",
        "git grep --op=sh bar",
        "git grep -9O'cmd;:' foo",
        "git grep -1Osh bar",
        "git grep -n9O'cmd;:' foo",
        "rg --hostname-bin=./x.sh -F foo src",
        "rg -z bar web/src",
        "rg --search-zip bar web/src",
        "grep -Z bar web/src",
        "grep --decompress bar web/src",
        "sort --compress-prog=./c.sh -S 1M a",
        "sort -S 1b --compress=sh a",
        "sort --out=Makefile a",
        "sort --outp=src/main.rs a",
        "sort -T/tmp a",
        "sort --temporary-directory=/tmp a",
        "sort --files0=list.txt",
        "grep -5f/etc/passwd foo",
        "rg -0f/etc/passwd bar web/src",
        "rg -0f.git/config bar web/src",
        "rg foo /Users/alice/env=prod/secrets.json",
        "rg foo ../other/a=b.txt",
        "rg foo '.git/a=b'",
        "cat /Users/alice/env=prod/secrets.json",
        "cat ../other/a=b.txt",
        "cat .git/a=b",
    ] {
        assert!(bash(c), "expected risky command: {c}");
    }
}
