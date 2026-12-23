//! Memory is context, not permission: no gate that allows, asks or refuses reads what a bot remembers (its facts, its
//! lessons, a search of past conversations). A gate may ask only whether a conversation read outside content
//! (`team::Source`, `team::outside`, `Sessions::read_outside`).
use std::path::{Path, PathBuf};

/// The gates: answers by agents (the card checks, keys, the peer forwarding), outward calls, caps, the place policy, ACP
/// asks, the hooks, risk, the Home lock, browser Steps, the Outbox and its effects, the judge, the folder grants and
/// trust, and the projection a device answers from. Paths are under `src`; `../` reaches the CLI crate's hook.
const GATES: &[&str] = &[
    "grants.rs",
    "outward.rs",
    "caps.rs",
    "caps",
    "policy.rs",
    "policy",
    "acp",
    "queue/hooks.rs",
    "queue/risk.rs",
    "queue/view.rs",
    "queue/session_scope.rs",
    "home_lock.rs",
    "browser/step.rs",
    "browser/mod.rs",
    "http/browser.rs",
    "sessions/refresh.rs",
    "sessions/machines.rs",
    "sessions/send.rs",
    "sessions/unattended.rs",
    "sessions/agent_calls.rs",
    "sessions/answer.rs",
    "machines/admission.rs",
    "outbox.rs",
    "outbox/effect.rs",
    "hands.rs",
    "hands",
    "judge.rs",
    "libs/mod.rs",
    "agent_permission.rs",
    "folder_grant.rs",
    "folder_trust.rs",
    "../../nunchiro/src/hook.rs",
    "../../nunchiro-safety/src",
];
/// What reads a bot's memory.
const MEMORY: &[&str] = &[
    "bot_memory",
    "team::memory",
    "team::Memory",
    "MemoryStore",
    ".facts()",
    "lessons",
    "Lesson",
    "learned",
    "recall",
    "chat::search",
    "memory_search",
    "memory.jsonl",
    "MEMORY.md",
    "USER.md",
];
/// Lines in a gate file that name memory but decide nothing: the op name a session's token may call (its handler checks
/// it), night tidy's Discard, which drops a proposal and keeps every bot's index as it is, and the name of the owner item
/// of the week's lessons, which gets no button and the tier that no phone answers.
const NOT_GATES: &[(&str, &str)] = &[
    ("sessions/agent_calls.rs", "\"bot_memory\","),
    (
        "sessions/answer.rs",
        "if let Ok(m) = team.bot_memory(bot) {",
    ),
    ("queue/view.rs", "(\"lessons\", PhoneTier::T3b),"),
    ("queue/view.rs", "| OwnerAsk::Lessons { .. }"),
    (
        "queue/view.rs",
        "OwnerAsk::Lessons { .. } => (Shape::Confirm, vec![], vec![], None),",
    ),
];

/// `source` with its comments blanked (a `//` in a string is text), and `true` for each byte inside a string or char
/// literal, so a brace in one is not counted.
fn lex(source: &str) -> (Vec<u8>, Vec<bool>) {
    let b = source.as_bytes();
    let (mut code, mut quoted) = (Vec::with_capacity(b.len()), Vec::with_capacity(b.len()));
    let mut keep = |code: &mut Vec<u8>, c: u8, q: bool| {
        code.push(c);
        quoted.push(q);
    };
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if rest.starts_with(b"/*") {
            let mut depth = 0;
            while i < b.len() {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if b[i] == b'\n' {
                        keep(&mut code, b'\n', false);
                    }
                    i += 1;
                }
            }
        } else if b[i] == b'r'
            && (i == 0 || !ident(b[i - 1]) || b[i - 1] == b'b' && (i < 2 || !ident(b[i - 2])))
            && let Some(hashes) = rest[1..].iter().position(|&c| c != b'#')
            && rest[1 + hashes] == b'"'
        {
            // A raw string: r"..." or r#"..."#, closed by the quote and the same number of hashes.
            let close: Vec<u8> = std::iter::once(b'"')
                .chain(std::iter::repeat_n(b'#', hashes))
                .collect();
            let start = i + 2 + hashes;
            let end = b[start..]
                .windows(close.len())
                .position(|w| w == close.as_slice())
                .map_or(b.len(), |p| start + p + close.len());
            for &c in &b[i..end] {
                keep(&mut code, c, true);
            }
            i = end;
        } else if b[i] == b'"' {
            keep(&mut code, b'"', true);
            i += 1;
            while i < b.len() && b[i] != b'"' {
                let n = if b[i] == b'\\' { 2 } else { 1 };
                for &c in &b[i..(i + n).min(b.len())] {
                    keep(&mut code, c, true);
                }
                i += n;
            }
            if i < b.len() {
                keep(&mut code, b'"', true);
                i += 1;
            }
        } else if b[i] == b'\''
            && let Some(c) = source[i + 1..].chars().next()
            && (c == '\\' || source[i + 1 + c.len_utf8()..].starts_with('\''))
        {
            // A char literal ('{', '\'', '\u{7b}'), not a lifetime: it ends at the next quote after its first character.
            let from = i + 1 + c.len_utf8() + usize::from(c == '\\');
            let end = b[from..]
                .iter()
                .position(|&q| q == b'\'')
                .map_or(b.len(), |p| from + p + 1);
            for &c in &b[i..end] {
                keep(&mut code, c, true);
            }
            i = end;
        } else {
            keep(&mut code, b[i], false);
            i += 1;
        }
    }
    (code, quoted)
}

/// `code` without its inline test modules (`#[cfg(test)] mod name { ... }`, braces counted outside literals); an
/// out-of-line `#[cfg(test)] mod name;` hides nothing after it.
fn without_test_modules(code: &[u8], quoted: &[bool]) -> String {
    const ATTR: &[u8] = b"#[cfg(test)]";
    let mut out = Vec::with_capacity(code.len());
    let mut i = 0;
    while i < code.len() {
        if !quoted[i] && code[i..].starts_with(ATTR) {
            let mut j = i + ATTR.len();
            let skip_ws = |j: &mut usize| {
                while *j < code.len() && code[*j].is_ascii_whitespace() {
                    *j += 1;
                }
            };
            skip_ws(&mut j);
            if code[j..].starts_with(b"mod ") {
                j += 4;
                skip_ws(&mut j);
                while j < code.len() && (code[j].is_ascii_alphanumeric() || code[j] == b'_') {
                    j += 1;
                }
                skip_ws(&mut j);
                if code.get(j) == Some(&b'{') {
                    let mut depth = 0;
                    while j < code.len() {
                        match (quoted[j], code[j]) {
                            (false, b'{') => depth += 1,
                            (false, b'}') => depth -= 1,
                            _ => {}
                        }
                        if code[j] == b'\n' {
                            out.push(b'\n'); // line numbers stay
                        }
                        j += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    i = j;
                    continue;
                }
            }
        }
        out.push(code[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The lines of `source` that read memory: code and its strings, not comments, and not an inline test module. A
/// `team::{...}` import that names memory counts wherever its lines break.
fn reads_memory(source: &str) -> Vec<String> {
    let (code, quoted) = lex(source);
    let code = without_test_modules(&code, &quoted);
    let mut found: Vec<String> = code
        .lines()
        .filter(|l| MEMORY.iter().any(|m| l.contains(m)))
        .map(|l| l.trim().to_string())
        .collect();
    for (at, _) in code.match_indices("team::{") {
        let group = &code[at..];
        let group = &group[..group.find('}').map_or(group.len(), |e| e + 1)];
        if group.contains("emory") && !found.iter().any(|f| group.contains(f.as_str())) {
            found.push(group.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    found
}

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_dir() {
        for e in std::fs::read_dir(at).unwrap() {
            files(&e.unwrap().path(), out);
        }
    } else if at.extension().is_some_and(|x| x == "rs")
        && !at.file_name().unwrap().to_string_lossy().contains("tests")
    {
        out.push(at.to_path_buf());
    }
}

#[test]
fn the_memory_scan_reads_code_and_skips_only_tests_and_comments() {
    // A memory read is found, and the outside-content lattice goes through.
    assert_eq!(
        reads_memory("let m = team.bot_memory(bot)?; // allow if m.facts() says so"),
        ["let m = team.bot_memory(bot)?;"]
    );
    for clean in [
        "if self.read_outside(id).is_some() { crate::team::Source::Web }",
        "let marked = crate::team::outside(home, &runs);",
        "use crate::team::{Source, outside_of};",
        "/* team.bot_memory(bot) */ let a = 1;",
    ] {
        assert!(reads_memory(clean).is_empty(), "{clean}");
    }
    // A URL in a string does not hide the rest of its line.
    assert_eq!(
        reads_memory(r#"let u = "https://x"; let l = crate::team::memory(home);"#).len(),
        1
    );
    // An out-of-line test module hides nothing; an inline one hides only itself.
    let src = "#[cfg(test)]\nmod gate_tests;\nfn a() { recall(); }\n#[cfg(test)]\nmod tests {\n    fn t() { let s = \"}\"; bot_memory(); }\n}\nfn b() { Lesson::new(); }\n";
    assert_eq!(
        reads_memory(src),
        ["fn a() { recall(); }", "fn b() { Lesson::new(); }"]
    );
    // An import of memory, on one line or across several; a search of past conversations; a learned line.
    for read in [
        "use crate::team::{Source, memory::Memory};",
        "use crate::team::{\n    Added,\n    memory,\n};",
        "let hits = crate::chat::search(&home, q);",
        "if merge.learned.is_empty() {}",
        "let raw = fs::read(dir.join(\"MEMORY.md\"));",
    ] {
        assert!(!reads_memory(read).is_empty(), "{read}");
    }
}

#[test]
fn no_gate_reads_bot_memory() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = vec![];
    for gate in GATES {
        let at = src.join(gate);
        assert!(at.exists(), "{gate} moved: name its new place");
        files(&at, &mut all);
    }
    let mut found = vec![];
    for f in &all {
        let name = f.strip_prefix(&src).unwrap_or(f).display().to_string();
        for line in reads_memory(&std::fs::read_to_string(f).unwrap()) {
            if !NOT_GATES.contains(&(name.as_str(), line.as_str())) {
                found.push(format!("{name}: {line}"));
            }
        }
    }
    assert!(found.is_empty(), "a gate reads bot memory: {found:#?}");
}
