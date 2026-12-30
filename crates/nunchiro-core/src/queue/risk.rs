//! V2-8e (HIDEROWS): whether a permission request is risky: destructive, outside the session's folder, network, or
//! touching agent or git config. The one place this is decided; the window only shows it. Fail-closed: a tool, a program
//! or a shell form this does not know counts as risky (an allowlist, not a list of known-bad commands).
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

#[cfg(test)]
#[path = "risk_tests.rs"]
mod risk_tests;

/// Programs that only read, or write inside the folder, when every path they name is inside it (no `awk` or `sed`:
/// their scripts can run commands).
const PLAIN: &[&str] = &[
    "ls",
    "cat",
    "head",
    "tail",
    "grep",
    "rg",
    "wc",
    "echo",
    "printf",
    "pwd",
    "which",
    "true",
    "false",
    "test",
    "[",
    "date",
    "sort",
    "uniq",
    "diff",
    "cut",
    "tr",
    "jq",
    "stat",
    "file",
    "basename",
    "dirname",
    "realpath",
    "tree",
    "du",
    "mkdir",
    "touch",
    "cp",
    "mv",
    "ln",
    "find",
    "make",
    "tsc",
    "eslint",
    "prettier",
    "pytest",
    "ruff",
    "jest",
    "vitest",
    "rustfmt",
    "clippy-driver",
    "cd",
];
/// Programs whose first word after the name (the subcommand) decides; everything else of theirs is risky.
const SUBCOMMANDS: &[(&str, &[&str])] = &[
    (
        "git",
        &[
            "status",
            "diff",
            "log",
            "show",
            "add",
            "commit",
            "rev-parse",
            "ls-files",
            "blame",
            "grep",
            "branch",
            "shortlog",
            "describe",
            "switch",
        ],
    ),
    (
        "cargo",
        &[
            "build", "test", "check", "clippy", "fmt", "run", "doc", "bench", "tree", "metadata",
            "nextest",
        ],
    ),
    ("npm", &["test", "run", "ls", "list", "outdated"]),
    (
        "pnpm",
        &[
            "test",
            "run",
            "ls",
            "list",
            "outdated",
            "typecheck",
            "lint",
            "build",
        ],
    ),
    ("yarn", &["test", "run", "lint", "build"]),
    ("bun", &["test", "run"]),
    ("pip", &[]),
    ("go", &["test", "build", "vet", "fmt"]),
];
/// Look v34 S3-1: package managers whose version query (`npm --version`, `npm -v`, and nothing after it) only reads.
const VERSION: &[&str] = &["npm", "pnpm", "yarn", "cargo", "pip"];
/// Long options that delete, force, write elsewhere, or run another program, on any allowed program (`--x=v` too).
/// Security review r1: `rg --pre`, `sort --compress-program`, `git grep -O`, `git switch --discard-changes`.
const LONG: &[&str] = &[
    "--pre",
    "--pre-glob",
    "--compress-program",
    "--open-files-in-pager",
    "--discard-changes",
    "--ext-diff",
    "--textconv",
    "--output",
    "--exec",
    "--exec-path",
    "--upload-pack",
    "--receive-pack",
    "--config",
    "--plugin",
    "--rulesdir",
    "--resolve-plugins-relative-to",
    "--files0-from",
    "--hostname-bin",
    "--search-zip",
    "--decompress",
    "--temporary-directory",
    "--force",
    "--delete",
    "--hard",
    "--in-place",
    "--eval",
];
/// Short options (alone or bundled, as in `-rf`, `-O'sh'`, or `-9O'sh'`) that delete, force, run a program,
/// decompress, or name a config, temp, or output file, on any allowed program. `grep`/`rg` take `-e`, `-i`, `-C`
/// as pattern and context options.
const SHORT: &[char] = &[
    'f', 'D', 'd', 'M', 'O', 'i', 'c', 'e', 'C', 'x', 'o', 'z', 'Z', 'J', 'T',
];
/// Single-dash words `find` and `go` use to run or delete (`-toolexec` is go's runner).
const FLAGS: &[&str] = &[
    "-toolexec",
    "-fprint",
    "-fprint0",
    "-fprintf",
    "-fls",
    "-delete",
    "-exec",
    "-execdir",
    "-ok",
    "-okdir",
];
/// Folders of agent and git configuration: a write there changes how the agent or git behaves (acceptance card).
/// Compared ignoring case: APFS is case-insensitive, so `.GIT/hooks` is `.git/hooks`.
const CONFIG: &[&str] = &[
    ".claude",
    ".codex",
    ".git",
    ".mcp.json",
    ".gitconfig",
    ".npmrc",
];

/// `tool` is the hook's `tool_name` (none for a screen-only or ACP item), `input` its `tool_input` JSON, `cwd` the
/// session's folder (its worktree).
pub fn risky(tool: Option<&str>, input: &str, cwd: &Path) -> bool {
    let Some(tool) = tool else { return true };
    // A session in `/` or a home folder reaches everything outside a project: nothing it asks is plain.
    if broad(cwd) {
        return true;
    }
    let Ok(Value::Object(input)) = serde_json::from_str::<Value>(input) else {
        return true;
    };
    let field = |k: &str| input.get(k).and_then(Value::as_str);
    let inside = |k: &str, required: bool| match input.get(k) {
        None | Some(Value::Null) => !required,
        Some(Value::String(p)) => within(p, cwd),
        Some(_) => false,
    };
    let writes = |k: &str| match input.get(k) {
        Some(Value::String(p)) => within(p, cwd) && !config(p),
        _ => false,
    };
    match tool {
        "Read" | "Glob" | "Grep" | "LS" | "NotebookRead" => {
            !(inside("file_path", false)
                && inside("path", false)
                && inside("notebook_path", false)
                && field("pattern").is_none_or(|p| !p.starts_with(['/', '~']) && !p.contains("..")))
        }
        "Edit" | "Write" | "MultiEdit" => !writes("file_path"),
        "NotebookEdit" => !writes("notebook_path"),
        "Bash" => field("command").is_none_or(|c| command_risky(c, cwd)),
        // WebFetch, WebSearch, MCP tools and anything new.
        _ => true,
    }
}

/// A path the tool names: inside `cwd` after lexical normalisation (a relative path is read against `cwd`). A session
/// folder of `/` or a home folder has nothing outside a project in it: no path is inside it.
fn within(path: &str, cwd: &Path) -> bool {
    if path.starts_with('~') || path.contains('$') || path.is_empty() || broad(cwd) {
        return false;
    }
    let root = normal(cwd);
    normal(&root.join(path)).starts_with(&root)
}

/// `/`, `/Users`, `/home`, `/var` or one folder under them (a home, `/var/root`), or `$HOME` itself.
pub(crate) fn broad(cwd: &Path) -> bool {
    let root = normal(cwd);
    let parts: Vec<_> = root
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    let home = std::env::var_os("HOME").map(|h| normal(Path::new(&h)));
    parts.is_empty()
        || parts.len() <= 2
            && parts
                .first()
                .is_some_and(|p| ["Users", "home", "var"].iter().any(|h| p.as_os_str() == *h))
        || home.is_some_and(|h| h == root)
}

/// A path through agent or git configuration (any component).
fn config(path: &str) -> bool {
    Path::new(path).components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|c| CONFIG.iter().any(|k| k.eq_ignore_ascii_case(c)))
    })
}

fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Like `within`, for a single-quoted literal argument where the shell cannot expand `$`.
fn within_literal(path: &str, cwd: &Path) -> bool {
    if path.starts_with('~') || path.is_empty() || broad(cwd) {
        return false;
    }
    let root = normal(cwd);
    normal(&root.join(path)).starts_with(&root)
}

struct BraceToken {
    text: String,
    quoted: bool,
    has_brace_dollar: bool,
}

struct BraceSegment {
    tokens: Vec<BraceToken>,
    piped: bool,
}

impl BraceSegment {
    fn new(piped: bool) -> Self {
        Self {
            tokens: vec![],
            piped,
        }
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum SearchProg {
    Rg,
    Grep,
    GitGrep,
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum FlagValue {
    Pattern,
    Digits,
    TypeName,
    Glob,
    Color,
}

fn risky_flag(program: Option<&str>, word: &str) -> bool {
    let pattern_flag = matches!(program, Some("grep" | "rg")) && matches!(word, "-e" | "-i" | "-C");
    let key = word.split_once('=').map_or(word, |(k, _)| k);
    let safe_long = matches!((program, word), (Some("rg"), "--files"))
        || matches!((program, key), (Some("eslint"), "--ext"))
        || key == "--text";
    let long = word.starts_with("--")
        && (LONG.contains(&key)
            || (key.len() >= 3 && !safe_long && LONG.iter().any(|l| l.starts_with(key))));
    let short = !word.starts_with("--")
        && word.len() > 1
        && word.starts_with('-')
        && word[1..].chars().any(|c| SHORT.contains(&c));
    (long || short || FLAGS.contains(&word)) && !pattern_flag
}

#[derive(Default)]
struct BraceWord {
    text: String,
    in_word: bool,
    quoted: bool,
    has_brace_dollar: bool,
}

impl BraceWord {
    fn flush(&mut self, segs: &mut [BraceSegment]) {
        if self.in_word {
            segs.last_mut()
                .expect("non-empty segments")
                .tokens
                .push(BraceToken {
                    text: std::mem::take(&mut self.text),
                    quoted: std::mem::take(&mut self.quoted),
                    has_brace_dollar: std::mem::take(&mut self.has_brace_dollar),
                });
            self.in_word = false;
        }
    }
}

const STDERR_DEV_NULL: &str = "2>/dev/null";

fn is_stderr_dev_null_word(tail: &str) -> bool {
    tail.strip_prefix(STDERR_DEV_NULL).is_some_and(|rest| {
        matches!(
            rest.chars().next(),
            None | Some(' ' | '\t' | ';' | '|' | '&')
        )
    })
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Strictly tokenizes a command containing `${` into pipeline/statement segments.
/// Fails closed (`None`) on unbalanced quotes, any `$` outside single quotes, unquoted globs,
/// comments, subshells/groups, backgrounding, or any redirection other than post-head `2>/dev/null`.
fn tokenize_brace_command(command: &str) -> Option<Vec<BraceSegment>> {
    let mut segments = vec![BraceSegment::new(false)];
    let mut cur = BraceWord::default();
    let (mut quote, mut prev_sq_dollar) = (None, false);
    let mut chars = command.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => (quote, prev_sq_dollar) = (None, false),
            (Some('\''), c) => {
                if prev_sq_dollar && c == '{' {
                    cur.has_brace_dollar = true;
                }
                prev_sq_dollar = c == '$';
                cur.text.push(c);
            }
            (Some('"'), '"') => quote = None,
            (Some('"'), '$' | '`') => return None,
            (Some('"'), '\\') => {
                let (_, n) = chars.next()?;
                if !matches!(n, '"' | '\\') {
                    return None;
                }
                cur.text.push(n);
            }
            (Some(_), c) => cur.text.push(c),
            (None, '2')
                if !cur.in_word
                    && !segments.last()?.tokens.is_empty()
                    && is_stderr_dev_null_word(&command[idx..]) =>
            {
                for _ in 0..STDERR_DEV_NULL.len() - 1 {
                    chars.next();
                }
            }
            (None, '$' | '`' | '(' | ')' | '{' | '}' | '<' | '>' | '*' | '?' | '[' | ']') => {
                return None;
            }
            (None, '#') if !cur.in_word => return None,
            (None, '=') if cur.text.is_empty() => return None,
            (None, '\'' | '"') => {
                (quote, cur.in_word, cur.quoted, prev_sq_dollar) = (Some(c), true, true, false);
            }
            (None, '\\') => {
                let (_, n) = chars.next()?;
                if matches!(n, '$' | '`') || n.is_control() {
                    return None;
                }
                cur.text.push(n);
                (cur.in_word, cur.quoted) = (true, true);
            }
            (None, ';') => {
                cur.flush(&mut segments);
                segments.push(BraceSegment::new(false));
            }
            (None, '&') => {
                if !matches!(chars.peek(), Some(&(_, '&'))) {
                    return None;
                }
                chars.next();
                cur.flush(&mut segments);
                segments.push(BraceSegment::new(false));
            }
            (None, '|') => {
                if matches!(chars.peek(), Some(&(_, '&'))) {
                    return None;
                }
                let is_or = matches!(chars.peek(), Some(&(_, '|')));
                if is_or {
                    chars.next();
                }
                cur.flush(&mut segments);
                segments.push(BraceSegment::new(!is_or));
            }
            (None, ' ' | '\t') => cur.flush(&mut segments),
            (None, c) if c.is_whitespace() || c.is_control() => return None,
            (None, c) => {
                cur.text.push(c);
                cur.in_word = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    cur.flush(&mut segments);
    (!segments.iter().any(|s| s.tokens.is_empty())).then_some(segments)
}

fn valid_glob_segment(seg: &str) -> bool {
    if seg.starts_with('.') {
        return false;
    }
    if !seg.contains('*') {
        return true;
    }
    seg.strip_prefix("*.").is_some_and(|ext| {
        !ext.is_empty()
            && ext.bytes().all(|b| b.is_ascii_alphanumeric())
            && !ext.eq_ignore_ascii_case("env")
            && !CONFIG.iter().any(|k| {
                k.strip_prefix('.')
                    .is_some_and(|s| s.eq_ignore_ascii_case(ext))
            })
    })
}

fn valid_flag_value(kind: FlagValue, val: &str) -> bool {
    match kind {
        FlagValue::Pattern => true,
        FlagValue::Digits => is_ascii_digits(val),
        FlagValue::TypeName => {
            !val.is_empty()
                && val
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'))
        }
        FlagValue::Glob => {
            let stripped = val.trim_start_matches('!');
            !stripped.is_empty()
                && !stripped.starts_with(['/', '~'])
                && !stripped.contains("..")
                && !stripped.contains(['[', ']', '{', '}', '?'])
                && !config(val)
                && !config(stripped)
                && stripped.split(['/', '\\']).all(valid_glob_segment)
        }
        FlagValue::Color => matches!(val, "never" | "auto" | "always" | "ansi"),
    }
}

fn search_long_bool(prog: SearchProg, name: &str) -> bool {
    let shared = matches!(
        name,
        "line-number"
            | "no-filename"
            | "fixed-strings"
            | "ignore-case"
            | "count"
            | "files-with-matches"
            | "invert-match"
            | "word-regexp"
            | "only-matching"
            | "quiet"
    );
    shared
        || match prog {
            SearchProg::Rg => matches!(
                name,
                "with-filename"
                    | "line-regexp"
                    | "no-heading"
                    | "smart-case"
                    | "case-sensitive"
                    | "no-ignore"
                    | "multiline"
                    | "pcre2"
            ),
            SearchProg::Grep => matches!(
                name,
                "with-filename"
                    | "line-regexp"
                    | "extended-regexp"
                    | "basic-regexp"
                    | "perl-regexp"
                    | "recursive"
                    | "no-messages"
            ),
            SearchProg::GitGrep => matches!(
                name,
                "extended-regexp" | "basic-regexp" | "perl-regexp" | "no-color" | "heading"
            ),
        }
}

fn search_long_value(prog: SearchProg, name: &str) -> Option<FlagValue> {
    match name {
        "regexp" => Some(FlagValue::Pattern),
        "max-count" | "after-context" | "before-context" | "context" => Some(FlagValue::Digits),
        "color" => Some(FlagValue::Color),
        "type" if prog == SearchProg::Rg => Some(FlagValue::TypeName),
        "glob" if prog == SearchProg::Rg => Some(FlagValue::Glob),
        _ => None,
    }
}

fn search_short_bool(prog: SearchProg, c: char) -> bool {
    match prog {
        SearchProg::Rg => matches!(
            c,
            'n' | 'H'
                | 'h'
                | 'i'
                | 'S'
                | 's'
                | 'F'
                | 'P'
                | 'U'
                | 'c'
                | 'l'
                | 'v'
                | 'w'
                | 'x'
                | 'o'
                | 'q'
        ),
        SearchProg::Grep => matches!(
            c,
            'n' | 'H'
                | 'h'
                | 'i'
                | 's'
                | 'F'
                | 'E'
                | 'G'
                | 'P'
                | 'c'
                | 'l'
                | 'v'
                | 'w'
                | 'x'
                | 'o'
                | 'q'
                | 'r'
                | 'R'
        ),
        SearchProg::GitGrep => matches!(
            c,
            'n' | 'h' | 'i' | 'F' | 'E' | 'G' | 'P' | 'c' | 'l' | 'v' | 'w' | 'o' | 'q'
        ),
    }
}

fn search_short_value(prog: SearchProg, c: char) -> Option<FlagValue> {
    match c {
        'e' => Some(FlagValue::Pattern),
        'm' | 'A' | 'B' | 'C' => Some(FlagValue::Digits),
        't' if prog == SearchProg::Rg => Some(FlagValue::TypeName),
        'g' if prog == SearchProg::Rg => Some(FlagValue::Glob),
        _ => None,
    }
}

fn accept_flag_token(
    kind: FlagValue,
    val: &str,
    has_brace_dollar: bool,
    saw_brace: &mut bool,
    has_pattern: &mut bool,
) -> bool {
    if !valid_flag_value(kind, val) {
        return false;
    }
    if kind == FlagValue::Pattern {
        *has_pattern = true;
    }
    if has_brace_dollar {
        if kind != FlagValue::Pattern {
            return false;
        }
        *saw_brace = true;
    }
    true
}

fn parse_search_long_flag(
    prog: SearchProg,
    args: &[BraceToken],
    idx: &mut usize,
    saw_brace: &mut bool,
    has_pattern: &mut bool,
) -> bool {
    let arg = &args[*idx];
    let rest = &arg.text[2..];
    if let Some((name, val)) = rest.split_once('=') {
        let Some(kind) = search_long_value(prog, name) else {
            return false;
        };
        return accept_flag_token(kind, val, arg.has_brace_dollar, saw_brace, has_pattern);
    }
    if search_long_bool(prog, rest) {
        return !arg.has_brace_dollar;
    }
    let Some(kind) = search_long_value(prog, rest) else {
        return false;
    };
    if kind == FlagValue::Color && prog != SearchProg::Rg {
        return false;
    }
    *idx += 1;
    let Some(next) = args.get(*idx) else {
        return false;
    };
    accept_flag_token(
        kind,
        &next.text,
        next.has_brace_dollar,
        saw_brace,
        has_pattern,
    )
}

fn parse_search_short_flag(
    prog: SearchProg,
    args: &[BraceToken],
    idx: &mut usize,
    saw_brace: &mut bool,
    has_pattern: &mut bool,
) -> bool {
    let arg = &args[*idx];
    let rest = &arg.text[1..];
    if is_ascii_digits(rest) {
        return !arg.has_brace_dollar;
    }
    for (byte_idx, c) in rest.char_indices() {
        if search_short_bool(prog, c) {
            continue;
        }
        let Some(kind) = search_short_value(prog, c) else {
            return false;
        };
        let attached = &rest[byte_idx + c.len_utf8()..];
        if attached.is_empty() {
            *idx += 1;
            let Some(next) = args.get(*idx) else {
                return false;
            };
            return accept_flag_token(
                kind,
                &next.text,
                next.has_brace_dollar,
                saw_brace,
                has_pattern,
            );
        }
        return accept_flag_token(kind, attached, arg.has_brace_dollar, saw_brace, has_pattern);
    }
    !arg.has_brace_dollar
}

fn validate_search_segment(
    prog: SearchProg,
    args: &[BraceToken],
    cwd: &Path,
    saw_brace: &mut bool,
) -> bool {
    let mut after_dd = false;
    let mut has_pattern = false;
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        let word = arg.text.as_str();
        if !after_dd && word == "--" {
            if arg.quoted {
                return false;
            }
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && word.starts_with("--") && word.len() > 2 {
            if arg.quoted
                || !parse_search_long_flag(prog, args, &mut i, saw_brace, &mut has_pattern)
            {
                return false;
            }
            i += 1;
            continue;
        }
        if !after_dd && word.starts_with('-') && word.len() > 1 {
            if arg.quoted
                || !parse_search_short_flag(prog, args, &mut i, saw_brace, &mut has_pattern)
            {
                return false;
            }
            i += 1;
            continue;
        }
        if prog == SearchProg::GitGrep
            && (((has_pattern || !arg.has_brace_dollar) && word.contains(':'))
                || word.starts_with(':')
                || word.contains(":/")
                || word.contains(":.."))
        {
            return false;
        }
        has_pattern = true;
        if arg.has_brace_dollar {
            *saw_brace = true;
            let pathlike = word.starts_with(['/', '~', '.']) || word.contains('/');
            if pathlike && (!within_literal(word, cwd) || config(word)) {
                return false;
            }
        } else {
            let pathlike = word.starts_with(['/', '~', '$', '.']) || word.contains('/');
            if pathlike && word != "/dev/null" && (!within(word, cwd) || config(word)) {
                return false;
            }
        }
        i += 1;
    }
    true
}

fn is_sort_key_spec(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_digit()
                || matches!(
                    b,
                    b',' | b'.'
                        | b'b'
                        | b'd'
                        | b'f'
                        | b'g'
                        | b'h'
                        | b'i'
                        | b'M'
                        | b'n'
                        | b'R'
                        | b'r'
                        | b'V'
                )
        })
}

fn is_cut_spec(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b',' | b'-'))
}

fn validate_short_bool_only(args: &[BraceToken], allowed: &[char]) -> bool {
    args.iter().all(|a| {
        let w = a.text.as_str();
        !a.quoted
            && w.starts_with('-')
            && !w.starts_with("--")
            && w.len() > 1
            && w[1..].chars().all(|c| allowed.contains(&c))
    })
}

fn validate_head_tail_args(args: &[BraceToken]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].text.as_str();
        if args[i].quoted || !w.starts_with('-') || w.starts_with("--") || w.len() < 2 {
            return false;
        }
        let rest = &w[1..];
        if !is_ascii_digits(rest) {
            let Some(val) = rest.strip_prefix(['n', 'c']) else {
                return false;
            };
            let digits = if val.is_empty() {
                i += 1;
                let Some(next) = args.get(i) else {
                    return false;
                };
                next.text.as_str()
            } else {
                val
            };
            if !is_ascii_digits(digits) {
                return false;
            }
        }
        i += 1;
    }
    true
}

fn validate_sort_args(args: &[BraceToken]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].text.as_str();
        if args[i].quoted || !w.starts_with('-') || w.starts_with("--") || w.len() < 2 {
            return false;
        }
        for (byte_idx, c) in w[1..].char_indices() {
            if matches!(c, 'r' | 'n' | 'u' | 'f' | 'b' | 'i') {
                continue;
            }
            if matches!(c, 'k' | 't') {
                let attached = &w[1 + byte_idx + 1..];
                let val = if attached.is_empty() {
                    i += 1;
                    let Some(next) = args.get(i) else {
                        return false;
                    };
                    next.text.as_str()
                } else {
                    attached
                };
                let ok = if c == 'k' {
                    is_sort_key_spec(val)
                } else {
                    val.chars().count() == 1
                };
                if !ok {
                    return false;
                }
                break;
            }
            return false;
        }
        i += 1;
    }
    true
}

fn validate_cut_args(args: &[BraceToken]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let w = args[i].text.as_str();
        if args[i].quoted || !w.starts_with('-') || w.starts_with("--") || w.len() < 2 {
            return false;
        }
        let rest = &w[1..];
        let (is_delim, tail) = if let Some(v) = rest.strip_prefix('d') {
            (true, v)
        } else if let Some(v) = rest.strip_prefix(['f', 'c']) {
            (false, v)
        } else {
            return false;
        };
        let val = if tail.is_empty() {
            i += 1;
            let Some(next) = args.get(i) else {
                return false;
            };
            next.text.as_str()
        } else {
            tail
        };
        let ok = if is_delim {
            val.chars().count() == 1
        } else {
            is_cut_spec(val)
        };
        if !ok {
            return false;
        }
        i += 1;
    }
    true
}

fn validate_tr_args(args: &[BraceToken]) -> bool {
    let mut operands = 0usize;
    let mut after_dd = false;
    for arg in args {
        let w = arg.text.as_str();
        if !after_dd && operands == 0 && w == "--" {
            if arg.quoted {
                return false;
            }
            after_dd = true;
            continue;
        }
        if !after_dd && operands == 0 && w.starts_with('-') && !w.starts_with("--") && w.len() > 1 {
            if arg.quoted || !w[1..].chars().all(|c| matches!(c, 'd' | 's' | 'c')) {
                return false;
            }
            continue;
        }
        if !after_dd && w.starts_with('-') {
            return false;
        }
        if w.is_empty() || w.contains('/') || w.starts_with('~') || w.contains("..") {
            return false;
        }
        operands += 1;
        if operands > 2 {
            return false;
        }
    }
    (1..=2).contains(&operands)
}

fn validate_companion_segment(program: &str, args: &[BraceToken]) -> bool {
    match program {
        "head" | "tail" => validate_head_tail_args(args),
        "wc" => validate_short_bool_only(args, &['l', 'w', 'c', 'm']),
        "uniq" => validate_short_bool_only(args, &['c', 'd', 'u', 'i']),
        "cat" => validate_short_bool_only(args, &['n', 'b', 's']),
        "sort" => validate_sort_args(args),
        "cut" => validate_cut_args(args),
        "tr" => validate_tr_args(args),
        _ => false,
    }
}

/// Returns `true` only when every `${` in `command` is inside a properly closed single-quoted
/// literal argument of a safe read-only search command (`rg`, `grep`, `git grep`), every flag is
/// on that program's strict read-only allowlist, and every companion filter appears only as a
/// downstream `|` pipeline segment with no file operands.
fn safe_literal_brace_search(command: &str, cwd: &Path) -> bool {
    let Some(segments) = tokenize_brace_command(command) else {
        return false;
    };
    let mut saw_brace = false;
    for seg in &segments {
        let head = &seg.tokens[0];
        if head.quoted || head.text.contains(['=', '/']) {
            return false;
        }
        match head.text.as_str() {
            "rg" => {
                if !validate_search_segment(SearchProg::Rg, &seg.tokens[1..], cwd, &mut saw_brace) {
                    return false;
                }
            }
            "grep" => {
                if !validate_search_segment(SearchProg::Grep, &seg.tokens[1..], cwd, &mut saw_brace)
                {
                    return false;
                }
            }
            "git"
                if seg
                    .tokens
                    .get(1)
                    .is_some_and(|t| !t.quoted && t.text == "grep") =>
            {
                if !validate_search_segment(
                    SearchProg::GitGrep,
                    &seg.tokens[2..],
                    cwd,
                    &mut saw_brace,
                ) {
                    return false;
                }
            }
            p if seg.piped => {
                if seg.tokens.iter().any(|t| t.has_brace_dollar)
                    || !validate_companion_segment(p, &seg.tokens[1..])
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    saw_brace
}

fn resolve_command_head(word: &str) -> Option<(Option<&'static [&'static str]>, Option<u8>)> {
    // Reject redirection before the program (`>cd cd`, `2>x cmd`), env assignments (`FOO=bar`),
    // and explicit paths (`./x`, `/bin/rm`).
    if word.contains(['<', '>', '=', '/']) {
        return None;
    }
    if let Some((_, subs)) = SUBCOMMANDS.iter().find(|(p, _)| *p == word) {
        Some((Some(subs), None))
    } else if PLAIN.contains(&word) {
        Some((None, (word == "cd").then_some(0)))
    } else {
        None
    }
}

fn bad_path(path: &str, cwd: &Path) -> bool {
    let pathlike = path.starts_with(['/', '~', '$', '.']) || path.contains('/');
    pathlike && path != "/dev/null" && (!within(path, cwd) || config(path))
}

fn command_path_risky(word: &str, cwd: &Path) -> bool {
    bad_path(word, cwd)
        || word
            .match_indices('=')
            .any(|(i, _)| bad_path(&word[i + 1..], cwd))
}

fn safe_git_colon_flag(word: &str) -> bool {
    [
        "--format=",
        "--pretty=",
        "--date=",
        "--since=",
        "--until=",
        "--after=",
        "--before=",
        "--grep=",
    ]
    .iter()
    .any(|p| word.starts_with(p))
}

#[derive(Copy, Clone, Default)]
struct GitGrepState {
    after_dd: bool,
    seen_pattern: bool,
}

impl GitGrepState {
    fn is_pattern_word(&mut self, word: &str) -> bool {
        if !self.after_dd && matches!(word, "--" | "--end-of-options") {
            self.after_dd = true;
            return false;
        }
        if !self.after_dd && word.starts_with('-') && word.len() > 1 {
            let key = word.split_once('=').map_or(word, |(k, _)| k);
            if matches!(key, "-e" | "-f" | "--regexp" | "--file")
                || word.starts_with("-e")
                || word.starts_with("-f")
                || (key.len() >= 5 && "--regexp".starts_with(key))
            {
                self.seen_pattern = true;
            }
            return false;
        }
        let first = !self.seen_pattern;
        self.seen_pattern = true;
        first && !word.starts_with('-')
    }
}

fn git_colon_risky(
    program: Option<&str>,
    subcmd: Option<&str>,
    word: &str,
    git_grep_pattern: bool,
) -> bool {
    program == Some("git")
        && (word.starts_with(':')
            || (subcmd != Some("commit")
                && !git_grep_pattern
                && !safe_git_colon_flag(word)
                && word.contains(':')))
}

struct Word {
    text: String,
    quoted: bool,
}

#[derive(Default)]
struct WordBuf {
    text: String,
    in_word: bool,
    quoted: bool,
}

impl WordBuf {
    fn flush(&mut self, out: &mut Vec<Word>) {
        if self.in_word {
            out.push(Word {
                text: std::mem::take(&mut self.text),
                quoted: std::mem::take(&mut self.quoted),
            });
            self.in_word = false;
        }
    }

    fn push(&mut self, c: char, quoted: bool) {
        self.text.push(c);
        self.in_word = true;
        self.quoted |= quoted;
    }
}

fn command_risky(command: &str, cwd: &Path) -> bool {
    // Substitutions, process substitution, line breaks and globs or escapes this does not expand: not readable.
    if ["$(", "`", "<(", ">(", "\n", "\r"]
        .iter()
        .any(|s| command.contains(s))
    {
        return true;
    }
    if command.contains("${") {
        return !safe_literal_brace_search(command, cwd);
    }
    let Some(words) = words(command) else {
        return true;
    };
    let mut start = true;
    let mut program: Option<&str> = None;
    let mut sub: Option<&'static [&'static str]> = None;
    let mut subcmd: Option<&str> = None;
    let mut git_grep = GitGrepState::default();
    // Q9 psn-J7-2: `cd` with no folder (or `-`) goes outside, and the later paths are judged against `cwd`: it takes
    // exactly one folder, which the path check below keeps inside. The count of words after `cd`.
    let mut cd: Option<u8> = None;
    // A version query was read: any further word of this command is risky.
    let mut version = false;
    for raw in &words {
        if !raw.quoted && matches!(raw.text.as_str(), ";" | "&&" | "||" | "|") {
            if cd.take() == Some(0) {
                return true;
            }
            (start, program, sub, subcmd, git_grep, version) =
                (true, None, None, None, GitGrepState::default(), false);
            continue;
        }
        if version {
            return true;
        }
        // A lone `&`, subshells and groups, and shell keywords (`if`, `for`, `!`) are forms this does not read.
        if !raw.quoted && matches!(raw.text.as_str(), "&" | "(" | ")" | "{" | "}") {
            return true;
        }
        let word = raw.text.as_str();
        if start {
            start = false;
            let Some((next_sub, next_cd)) = resolve_command_head(word) else {
                return true;
            };
            (program, sub, cd) = (Some(word), next_sub, next_cd);
            continue;
        } else if let Some(subs) = sub {
            if matches!(word, "--version" | "-v") && program.is_some_and(|p| VERSION.contains(&p)) {
                (sub, version) = (None, true);
                continue;
            }
            // The first word after a subcommand program is the subcommand; a flag before it (`git -c`) is risky.
            if !subs.contains(&word) {
                return true;
            }
            (sub, subcmd) = (None, Some(word));
            continue;
        }
        // A `cd` with any redirection (`2>/dev/null`, `> x`, `>& x`) is not read: the redirection words make a bare
        // `cd`, which goes home, look like `cd <folder>`.
        if cd.is_some() && word.contains(['<', '>']) {
            return true;
        }
        if let Some(n) = cd.as_mut() {
            *n += 1;
            if *n > 1 || word.is_empty() || word.starts_with('-') {
                return true;
            }
        }
        let git_grep_pattern =
            program == Some("git") && subcmd == Some("grep") && git_grep.is_pattern_word(word);
        if risky_flag(program, word) || git_colon_risky(program, subcmd, word, git_grep_pattern) {
            return true;
        }
        // `make VAR=value` overrides a variable such as SHELL; other programs take no such words.
        if program == Some("make") && word.contains('=') {
            return true;
        }
        // Any word that names a path outside the folder, or agent or git config (redirections included).
        if command_path_risky(word, cwd) {
            return true;
        }
    }
    // Nothing to run, a command that ends waiting for a program, or a subcommand program with no subcommand.
    words.is_empty() || start || sub.is_some() || cd == Some(0)
}

fn is_zsh_num_glob(chars: impl Iterator<Item = char>) -> bool {
    let mut after_dash = false;
    for c in chars {
        if c.is_ascii_digit() {
            continue;
        }
        if c == '-' && !after_dash {
            after_dash = true;
            continue;
        }
        return after_dash && c == '>';
    }
    false
}

/// Shell words with quote provenance; unquoted separators and redirection operators are their own words.
/// Fails closed (`None`) on unclosed quotes, trailing escapes, unescaped `$` outside single quotes,
/// word-initial `#` comments or `=` zsh command expansions, non-space/tab whitespace or control
/// characters, clobber redirections (`>|`, `>!`), or unquoted shell globs.
fn words(command: &str) -> Option<Vec<Word>> {
    let mut out = vec![];
    let mut cur = WordBuf::default();
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '$') => return None,
            (Some('"'), '\\') => {
                let n = chars.next()?;
                if !matches!(n, '"' | '\\' | '$' | '`') {
                    cur.push('\\', true);
                }
                cur.push(n, true);
            }
            (Some(_), c) => cur.push(c, true),
            (None, '*' | '?' | '[' | ']' | '$') => return None,
            (None, '#') if !cur.in_word => return None,
            (None, '=') if cur.text.is_empty() => return None,
            (None, '\'' | '"') => {
                quote = Some(c);
                cur.in_word = true;
                cur.quoted = true;
            }
            (None, '\\') => cur.push(chars.next()?, true),
            (None, ' ' | '\t') => cur.flush(&mut out),
            (None, c) if c.is_whitespace() || c.is_control() => return None,
            // Q9 psn-J7-1: an unquoted brace is a group or a brace expansion (`{/etc/passwd,x}`): its own word,
            // which `command_risky` refuses.
            (None, ';' | '(' | ')' | '{' | '}') => {
                cur.flush(&mut out);
                out.push(Word {
                    text: c.to_string(),
                    quoted: false,
                });
            }
            // Q9 psn-J7-1: flush each unquoted redirection operator (`>`, `>>`, `2>`, `2>&`, `&>`, `<`, `<>`) as its
            // own word so target paths (including digit-prefixed paths like `>1/../../...`) are checked intact.
            // Fail closed on clobber redirections (`>|`, `>!`).
            (None, '<' | '>') => {
                if c == '<' && is_zsh_num_glob(chars.clone()) {
                    return None;
                }
                let keep_prefix = !cur.quoted
                    && ((c == '>' && cur.text == "&")
                        || (!cur.text.is_empty() && cur.text.bytes().all(|b| b.is_ascii_digit())));
                if !keep_prefix {
                    cur.flush(&mut out);
                }
                let amp_prefix = cur.text == "&";
                cur.push(c, false);
                if c == '>' {
                    if chars.peek() == Some(&'>') || (!amp_prefix && chars.peek() == Some(&'&')) {
                        cur.push(chars.next().unwrap(), false);
                    }
                } else if chars.peek() == Some(&'>') {
                    cur.push(chars.next().unwrap(), false);
                } else if chars.peek() == Some(&'<') {
                    cur.push(chars.next().unwrap(), false);
                    if chars.peek() == Some(&'<') {
                        cur.push(chars.next().unwrap(), false);
                    }
                }
                if matches!(chars.peek(), Some('|' | '!')) {
                    return None;
                }
                cur.flush(&mut out);
            }
            (None, '&' | '|') => {
                if c == '&' && chars.peek() == Some(&'>') {
                    cur.flush(&mut out);
                    cur.push('&', false);
                    continue;
                }
                cur.flush(&mut out);
                let mut op = c.to_string();
                if chars.peek() == Some(&c) {
                    op.push(chars.next().unwrap());
                }
                out.push(Word {
                    text: op,
                    quoted: false,
                });
            }
            (None, c) => cur.push(c, false),
        }
    }
    if quote.is_some() {
        return None;
    }
    cur.flush(&mut out);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(c: &str) -> bool {
        risky(
            Some("Bash"),
            &serde_json::json!({ "command": c }).to_string(),
            Path::new("/w/proj"),
        )
    }
    fn tool(t: &str, input: Value) -> bool {
        risky(Some(t), &input.to_string(), Path::new("/w/proj"))
    }

    #[test]
    fn plain_commands_inside_the_folder_are_not_risky() {
        for c in [
            "npm test",
            "cargo test --workspace",
            "ls -la src",
            "head -n 5 src/a.rs",
            "git log -p --stat",
            "git status",
            "git diff --stat",
            "git commit -m 'fix: x'",
            "touch done && ls -l done",
            "cat src/a.rs | grep -n foo",
            "cargo build 2>&1 | tail -5",
            "echo hi > out.txt",
            "grep -e pattern src/a.rs",
            "ls /w/proj/src",
            "echo x > /dev/null",
            "pnpm run typecheck",
        ] {
            assert!(!bash(c), "{c}");
        }
    }

    #[test]
    fn a_package_managers_version_query_is_not_risky() {
        // Look v34 S3-1: `npm --version` drew the red Caution card.
        for c in [
            "npm --version",
            "npm -v",
            "pnpm --version",
            "pnpm -v",
            "yarn --version",
            "yarn -v",
            "cargo --version",
            "cargo -v",
            "pip --version",
            "pip -v",
            "npm --version && cargo --version",
        ] {
            assert!(!bash(c), "{c}");
        }
        // Only the version flag alone: anything after it, another flag or program, or pip's other commands stay risky.
        for c in [
            "npm --version install zod",
            "npm -v x",
            "npm --version 2>&1",
            "npm --versions",
            "npm -V",
            "pip",
            "pip install requests",
            "pip -v install requests",
            "npx --version",
            "node --version",
            "bun --version",
            "npm -v; npm install zod",
        ] {
            assert!(bash(c), "{c}");
        }
    }

    #[test]
    fn destructive_commands_are_risky() {
        for c in [
            "rm -rf build/",
            "rm a.txt",
            "git reset --hard HEAD~1",
            "git push --force",
            "git clean -fdx",
            "git checkout -- .",
            "git branch -D old",
            "find . -name '*.o' -delete",
            "sudo make install",
            "chmod -R 777 .",
            "dd if=/dev/zero of=x",
            "cargo build; rm -rf target",
            "ls && /bin/rm x",
            "echo $(rm x)",
            "echo `rm x`",
            "bash -c 'ls'",
            "xargs rm < list",
            "python3 -c 'import os'",
            "node -e 'x'",
            "cp -f a b",
            "ls\nrm x",
            // Wrappers and shell forms (spec review r1): unknown programs and keywords are risky.
            "time rm -rf build",
            "timeout 5 rm -rf src",
            "nice rm -rf src",
            "! rm -rf src",
            "for f in a; do rm -rf src; done",
            "if true; then rm -rf src; fi",
            "git -c core.sshCommand=x push origin",
            "git -c alias.x='!rm -rf src' x",
            "awk 'BEGIN{system(\"rm -rf src\")}'",
            "sed 'e rm -rf src' a.txt",
            "perl -ne 'unlink'",
            "python3 -Ic 'x'",
            "node --eval=1",
            "sed -i s/a/b/ src/a.rs",
            "./script.sh",
            "ls & rm x",
            "(rm x)",
            "git",
            "cargo install ripgrep",
        ] {
            assert!(bash(c), "{c}");
        }
    }

    // Security review r1: allowlisted programs with an option that runs a command, env assignments that run one,
    // and destructive options that were missed.
    #[test]
    fn options_and_env_that_run_commands_are_risky() {
        for c in [
            "RUST_LOG=debug cargo run",
            "GIT_EXTERNAL_DIFF='sh -c \"rm -rf src\"' git diff",
            "FOO=1 ls",
            "rg --pre sh x",
            "rg --pre-glob '*' --pre sh x",
            "sort --compress-program=sh a",
            "git grep -O'sh' x",
            "git grep --open-files-in-pager=sh x",
            "git switch --discard-changes main",
            "git branch -M x main",
            "git diff --ext-diff",
            "git log --output=../x",
            "find . -fprint ../x",
            "make -f ../Makefile",
            "tree -o ../x",
            // Round 2 own pass: option spellings and forms.
            "rg --pre=sh x",
            "rg -uu --pre sh x",
            "git -c core.pager=sh diff",
            "git -C ../other status",
            "git diff --textconv",
            "git log --ext-diff -p",
            "git show --output=../x HEAD",
            "git switch -C main",
            "git switch -fc x",
            "ln -s /etc x",
            "ln -s ../.. up",
            "jq --rawfile a /etc/passwd .",
            "sort -T /tmp a",
            "cp a ../x",
            "mv a .git/config",
            "cargo --config 'target.x.runner=\"sh\"' test",
            "go test -exec sh ./...",
            "go build -toolexec sh",
        ] {
            assert!(bash(c), "{c}");
        }
    }

    // Q9 psn-J7-1 and psn-J7-2: a redirection glued to a word, a brace expansion, and a `cd` that leaves the folder.
    #[test]
    fn glued_redirections_braces_and_cd_out_are_risky() {
        for c in [
            "echo x>/etc/hosts",
            "echo x>~/.bashrc",
            "echo x>>/etc/hosts",
            "cat a<~/.ssh/id_rsa",
            "cat {/etc/passwd,x}",
            "cd && cat .ssh/id_rsa",
            "cd; echo x > .bashrc",
            "cd - && cat x",
            "cd -P && cat x",
            "cd",
            "cd a b",
            "cd >/dev/null",
            "cd 2>/dev/null",
            "cd 2>&1",
            "cd 2>/dev/null && echo x > .zshrc",
            "cd &>/dev/null; cat .ssh/id_rsa",
            "cd > /dev/null && echo x > .zshrc",
            "cd 2> x && echo x > .zshrc",
            "cd &> x && echo x > .zshrc",
            "cd >> x && echo x > .zshrc",
            "cd < x && echo x > .zshrc",
            "cd >| x && echo x > .zshrc",
            "cd 2>&1 && echo x > .zshrc",
            "cd >& /dev/null && echo x > .zshrc",
            "cd 2>& x && echo x > .zshrc",
            ">cd cd && echo x > .zshrc",
            "2>cd cd && echo x > .zshrc",
            "&>cd cd && echo x > .zshrc",
            "<cd cd && echo x > .zshrc",
            "cd src > /dev/null && ls",
            "cd src 2>/dev/null && ls",
            "cd src 2> /dev/null && ls",
            "cd > /dev/null src && ls",
        ] {
            assert!(bash(c), "{c}");
        }
        for c in [
            "cd src && cargo test",
            "cd src && ls",
            "cargo build 2>&1",
            "cd src && cargo build 2>&1",
            "cargo build 2>&1 | tail -5",
            "echo x>out.txt",
            "echo hi &>out.txt",
            "git commit -m 'a -> {b}'",
        ] {
            assert!(!bash(c), "{c}");
        }
    }

    #[test]
    fn config_paths_match_ignoring_case() {
        for c in [
            "echo x > .GIT/hooks/pre-commit",
            "cp a .Claude/settings.json",
            "cat x > .Codex/config.toml",
        ] {
            assert!(bash(c), "{c}");
        }
        assert!(tool(
            "Write",
            serde_json::json!({"file_path":"/w/proj/.CLAUDE/settings.json","content":"{}"})
        ));
        assert!(tool(
            "Edit",
            serde_json::json!({"file_path":".Git/config","old_string":"a","new_string":"b"})
        ));
    }

    #[test]
    fn a_home_or_root_session_folder_makes_everything_risky() {
        for root in ["/", "/Users/me", "/Users/me/"] {
            let r = |c: &str| {
                risky(
                    Some("Bash"),
                    &serde_json::json!({ "command": c }).to_string(),
                    Path::new(root),
                )
            };
            assert!(r("ls"), "{root}");
            assert!(r("touch a"), "{root}");
            assert!(
                risky(
                    Some("Write"),
                    &serde_json::json!({"file_path":"a.txt","content":""}).to_string(),
                    Path::new(root)
                ),
                "{root}"
            );
        }
    }

    #[test]
    fn paths_outside_the_folder_or_in_config_are_risky() {
        for c in [
            "cat ~/.ssh/id_rsa",
            "ls /etc",
            "echo x > /tmp/out",
            "cat ../other/secret",
            "ls $HOME",
            "cp a /w/proj2/b",
            "cat src/../../x",
            "echo x > .git/hooks/pre-commit",
            "cp a .claude/settings.json",
        ] {
            assert!(bash(c), "{c}");
        }
        assert!(tool("Read", serde_json::json!({"file_path":"/etc/passwd"})));
        assert!(tool(
            "Edit",
            serde_json::json!({"file_path":"/w/other/a.rs","old_string":"a","new_string":"b"})
        ));
        assert!(tool(
            "Write",
            serde_json::json!({"file_path":"../a.rs","content":""})
        ));
        assert!(tool(
            "Write",
            serde_json::json!({"file_path":"/w/proj/.claude/settings.json","content":"{}"})
        ));
        assert!(tool(
            "Edit",
            serde_json::json!({"file_path":".git/hooks/pre-commit","old_string":"a","new_string":"b"})
        ));
        assert!(tool(
            "Glob",
            serde_json::json!({"pattern":"/Users/**/*.key"})
        ));
        assert!(!tool(
            "Read",
            serde_json::json!({"file_path":"/w/proj/src/a.rs"})
        ));
        assert!(!tool(
            "Edit",
            serde_json::json!({"file_path":"src/a.rs","old_string":"a","new_string":"b"})
        ));
        assert!(!tool(
            "Grep",
            serde_json::json!({"pattern":"fn main","path":"src"})
        ));
    }

    #[test]
    fn network_commands_and_tools_are_risky() {
        for c in [
            "curl https://example.com",
            "wget x",
            "git push origin main",
            "git fetch",
            "npm install zod",
            "pnpm add react",
            "cargo install ripgrep",
            "pip install requests",
            "gh pr create",
            "ssh host",
            "npx some-tool",
        ] {
            assert!(bash(c), "{c}");
        }
        assert!(tool(
            "WebFetch",
            serde_json::json!({"url":"https://example.com","prompt":"x"})
        ));
        assert!(tool("WebSearch", serde_json::json!({"query":"x"})));
    }

    #[test]
    fn what_cannot_be_read_is_risky() {
        assert!(
            risky(None, r#"{"command":"ls"}"#, Path::new("/w/proj")),
            "a screen-only item"
        );
        assert!(risky(Some("Bash"), "not json", Path::new("/w/proj")));
        assert!(
            risky(Some("Bash"), r#"{"cmd":"ls"}"#, Path::new("/w/proj")),
            "no command field"
        );
        assert!(tool(
            "mcp__github__create_issue",
            serde_json::json!({"title":"x"})
        ));
        assert!(tool("SomeNewTool", serde_json::json!({})));
        assert!(
            tool("Edit", serde_json::json!({"old_string":"a"})),
            "an edit with no path"
        );
        assert!(tool("Read", serde_json::json!({"file_path": 3})));
        assert!(bash(""), "an empty command");
        assert!(bash("FOO=1"), "only an assignment");
    }
}
