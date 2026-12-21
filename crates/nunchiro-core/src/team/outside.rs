//! Command-position shell scan for outside-content taint (`team::outside_of` / `team::outside_of_with`).
//!
//! Parses clean shell statements via `outward::tokenize_statements`, inspects only program-position words
//! (unwrapping env assignments, common execution wrappers, and bounded `sh -c` recursion), and fails closed
//! to whole-text scanning whenever tokenization fails or dynamic wrappers (`xargs`, `eval`, `find -exec`,
//! `source`, `.`, `ssh`, `su`, `watch`, `script`, non-POSIX shells, or shell control flow) appear.
//!
//! Default `outside_of` and Home seats (`home_lock == true`) always mark `git fetch`/`git pull` as `Source::Web`.
//! Non-Home coding project seats (`home_lock == false`) allow plain named-remote `git fetch`/`git pull`
//! (with `-C <dir>` and safe sync flags only) while keeping URLs, SCP specs, local paths, unsafe git flags,
//! env overrides, remote/config mutations, `git clone`, `git ls-remote`, `git submodule`, `curl`, `wget`, `gh`,
//! web tools, and browsers marked `Source::Web`.
use super::memory::Source;

/// Nunchiro's own MCP server, as docs/cli.md names it.
const OWN_SERVER: &str = "nunchiro";
const MAX_SHELL_DEPTH: usize = 4;
const MAX_SHELL_SCAN_BYTES: usize = 64 * 1024;

/// What a tool call reads from outside this Mac's conversation, by its name and input as an agent's hook gives them
/// (Claude and Codex): a mail connector, a web fetch or search, another MCP server's results, or a shell command that
/// fetches a page, an issue or a repository. Nunchiro's own MCP server is not outside.
/// Fails closed (as a Home seat / unknown context): `git fetch` and `git pull` always count as `Source::Web`.
pub fn outside_of(tool: &str, input: &serde_json::Value) -> Option<Source> {
    outside_of_with(tool, input, true)
}

/// Scans a pre-tokenized command argv (e.g. from ACP `command`+`args`, argv arrays, or `terminal/create`) without
/// flattening argument boundaries through unquoted space-joining.
pub fn outside_of_argv(argv: &[String], home_lock: bool) -> Option<Source> {
    if argv.is_empty() {
        return None;
    }
    let total: usize = argv.iter().map(String::len).sum::<usize>() + argv.len().saturating_sub(1);
    if total > MAX_SHELL_SCAN_BYTES {
        return whole_text_outside(&argv.join(" "));
    }
    let raw = argv.join(" ");
    segment_outside(argv, 0, !home_lock, &raw)
}

/// Same as [`outside_of`], parameterized by whether the caller is a Home (`home_lock`) seat.
/// On non-Home coding project seats (`home_lock == false`), a plain `git fetch` or `git pull` targeting only a
/// configured named remote (with `-C <dir>` and safe sync flags only) does not mark `Source::Web`. Every Home seat,
/// URL/path remote, unsafe git flag, dynamic shell wrapper, or unparseable shell shape fails closed.
pub fn outside_of_with(tool: &str, input: &serde_json::Value, home_lock: bool) -> Option<Source> {
    let lower = tool.to_lowercase();
    if let Some(rest) = tool.strip_prefix("mcp__") {
        let server = rest.split("__").next().unwrap_or_default().to_lowercase();
        return match server {
            s if s == OWN_SERVER => None,
            s if s == crate::outward::MAIL.to_lowercase() || s.contains("mail") => {
                Some(Source::Mail)
            }
            s if s.contains("browser") || s.contains("fetch") || s.contains("web") => {
                Some(Source::Web)
            }
            _ => Some(Source::Tool),
        };
    }
    if matches!(
        lower.as_str(),
        "webfetch" | "websearch" | "web_fetch" | "web_search"
    ) {
        return Some(Source::Web);
    }
    let extra_args = match input.get("args") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(s) = item.as_str() else {
                    return Some(Source::Web);
                };
                out.push(s.to_string());
            }
            out
        }
        Some(_) => return Some(Source::Web),
    };
    if let Some(command) = input["command"].as_str() {
        if !extra_args.is_empty() {
            let mut argv = Vec::with_capacity(1 + extra_args.len());
            argv.push(command.to_string());
            argv.extend(extra_args);
            let mut res = outside_of_argv(&argv, home_lock);
            if command.chars().any(char::is_whitespace) {
                let joined = argv.join(" ");
                res = res
                    .max(shell_command_outside(command, 0, !home_lock, command))
                    .max(shell_command_outside(&joined, 0, !home_lock, &joined));
            }
            return res;
        }
        return shell_command_outside(command, 0, !home_lock, command);
    }
    if let Some(arr) = input["command"].as_array() {
        let mut argv = Vec::with_capacity(arr.len() + extra_args.len());
        for item in arr {
            let Some(s) = item.as_str() else {
                return Some(Source::Web);
            };
            argv.push(s.to_string());
        }
        argv.extend(extra_args);
        let mut res = outside_of_argv(&argv, home_lock);
        if argv
            .first()
            .is_some_and(|a| a.chars().any(char::is_whitespace))
        {
            let joined = argv.join(" ");
            res = res
                .max(shell_command_outside(&argv[0], 0, !home_lock, &argv[0]))
                .max(shell_command_outside(&joined, 0, !home_lock, &joined));
        }
        return res;
    }
    None
}

fn has_shell_glob(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

fn is_test_bracket_cmd(w: &str) -> bool {
    matches!(w, "[" | "[[" | "/bin/[" | "/usr/bin/[")
}

fn split_rough_segments(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut saw_heredoc = false;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('"'), '"') => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                let _ = chars.next();
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '<') if chars.peek().is_some_and(|(_, n)| *n == '<') => {
                saw_heredoc = true;
                let _ = chars.next();
            }
            (None, '\n') => {
                out.push(&text[start..i]);
                start = i + 1;
                if saw_heredoc {
                    return out;
                }
            }
            (None, ';' | '|' | '&' | '(') => {
                out.push(&text[start..i]);
                start = i + 1;
            }
            (None, _) => {}
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn is_pure_redirect_op(w: &str) -> bool {
    let trimmed = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
    matches!(trimmed, "<" | ">" | ">>" | "<>" | ">|" | "&>" | "&>>")
}

/// Checks whether any rough command head in `text` (after quote-aware statement splitting, skipping leading env
/// assignments, redirects, and shell reserved words) contains a shell glob (`*`, `?`, `[`). Preserves the glob
/// guard on fallback scans triggered by redirects or `$VAR` without false-positiving on argument globs or heredocs.
fn has_glob_command_head(text: &str) -> bool {
    for seg in split_rough_segments(text) {
        let mut skip_next = false;
        for w in seg.split_whitespace() {
            if skip_next {
                skip_next = false;
                continue;
            }
            if is_pure_redirect_op(w) {
                skip_next = true;
                continue;
            }
            let head = w.split(['<', '>']).next().unwrap_or(w);
            if head.is_empty()
                || head.chars().all(|c| c.is_ascii_digit())
                || head == "!"
                || crate::outward::is_env_assignment(head)
                || crate::outward::SHELL_RESERVED.contains(&head)
            {
                continue;
            }
            if !head.starts_with(['\'', '"']) && !is_test_bracket_cmd(head) && has_shell_glob(head)
            {
                return true;
            }
            break;
        }
    }
    false
}

fn whole_text_words_outside(text: &str) -> Option<Source> {
    let words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || ";|&()\"'`=<>{},$".contains(c))
        .filter(|w| !w.is_empty())
        .map(|w| w.rsplit('/').next().unwrap_or(w).to_ascii_lowercase())
        .collect();
    let (mut seen_browser, mut seen_hands, mut seen_git_fetch) = (false, false, false);
    let mut found: Option<Source> = None;
    for w in words.iter().rev() {
        if matches!(w.as_str(), "curl" | "wget" | "gh")
            || (w == "nunchiro" && seen_browser)
            || (w == "git" && seen_git_fetch)
        {
            return Some(Source::Web);
        }
        if w == "nunchiro" && seen_hands {
            found = found.max(Some(Source::Tool));
        }
        if w == "browser" {
            seen_browser = true;
        }
        if w == "hands" {
            seen_hands = true;
        }
        if matches!(
            w.as_str(),
            "clone" | "pull" | "fetch" | "ls-remote" | "submodule"
        ) {
            seen_git_fetch = true;
        }
    }
    found
}

/// Whole-text fallback scan used whenever shell tokenization fails or a dynamic wrapper (`xargs`, `eval`,
/// `find -exec`, `source`, `.`, `ssh`, `su`, `watch`, `script`, shell control flow) runs. Checks command-head
/// globs, raw tokens, and quote/backslash-stripped text so split spellings like `c""url` or `c\url` fail closed.
fn whole_text_outside(command: &str) -> Option<Source> {
    if has_glob_command_head(command) {
        return Some(Source::Web);
    }
    if let Some(src) = whole_text_words_outside(command) {
        return Some(src);
    }
    let stripped: String = command
        .replace("\\\r\n", "")
        .replace("\\\n", "")
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect();
    whole_text_words_outside(&stripped)
}

fn statement_mutates_env(seg: &[String]) -> bool {
    if seg.is_empty() {
        return false;
    }
    match seg.iter().find(|w| {
        !crate::outward::is_env_assignment(w) && !matches!(w.as_str(), "!" | "builtin" | "command")
    }) {
        None => true,
        Some(head) => {
            let base = head.rsplit('/').next().unwrap_or(head).to_ascii_lowercase();
            matches!(base.as_str(), "export" | "declare" | "typeset")
        }
    }
}

const STDERR_TO_STDOUT: &str = "2>&1";

fn is_stderr_to_stdout_word(tail: &str) -> bool {
    tail.strip_prefix(STDERR_TO_STDOUT).is_some_and(|rest| {
        matches!(
            rest.chars().next(),
            None | Some(' ' | '\t' | ';' | '\n' | '|' | '&')
        )
    })
}

/// Strips exact unquoted whole-word `2>&1` redirections before shell tokenization, leaving
/// `outward::tokenize_statements` fail-closed for publish checks while keeping every other
/// redirection, quote boundary, and comment intact.
pub(crate) fn strip_safe_stderr_dup(command: &str) -> std::borrow::Cow<'_, str> {
    if !command.contains(STDERR_TO_STDOUT) {
        return std::borrow::Cow::Borrowed(command);
    }
    let mut out = String::with_capacity(command.len());
    let mut quote: Option<char> = None;
    let mut in_word = false;
    let mut chars = command.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') | (Some('"'), '"') => {
                quote = None;
                out.push(c);
            }
            (Some('"'), '\\') => {
                out.push(c);
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            }
            (Some(_), _) => out.push(c),
            (None, '2') if !in_word && is_stderr_to_stdout_word(&command[idx..]) => {
                for _ in 0..STDERR_TO_STDOUT.len() - 1 {
                    chars.next();
                }
                out.push(' ');
            }
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
                out.push(c);
            }
            (None, '\\') => {
                in_word = true;
                out.push(c);
                if let Some((_, n)) = chars.next() {
                    out.push(n);
                }
            }
            (None, ' ' | '\t' | '\n' | ';' | '|' | '&') => {
                in_word = false;
                out.push(c);
            }
            (None, '#') if !in_word => {
                out.push_str(&command[idx..]);
                break;
            }
            (None, _) => {
                in_word = true;
                out.push(c);
            }
        }
    }
    std::borrow::Cow::Owned(out)
}

fn shell_command_outside(
    command: &str,
    depth: usize,
    allow_named_remote_git: bool,
    outer_raw: &str,
) -> Option<Source> {
    let fallback = || {
        whole_text_outside(outer_raw).max(
            (command != outer_raw)
                .then(|| whole_text_outside(command))
                .flatten(),
        )
    };
    if depth > MAX_SHELL_DEPTH {
        return Some(Source::Web);
    }
    if command.len() > MAX_SHELL_SCAN_BYTES {
        return fallback();
    }
    let cleaned = strip_safe_stderr_dup(command);
    let Some((statements, _)) = crate::outward::tokenize_statements(&cleaned) else {
        return fallback();
    };
    if statements
        .iter()
        .any(|stmt| stmt.len() > 1 && stmt.iter().any(Vec::is_empty))
    {
        return fallback();
    }
    let has_reserved = statements.iter().flatten().any(|seg| {
        seg.first()
            .is_some_and(|head| crate::outward::SHELL_RESERVED.contains(&head.as_str()))
    });
    if has_reserved {
        return fallback();
    }
    let mutates_env = statements
        .iter()
        .flatten()
        .any(|seg| statement_mutates_env(seg));
    let allow_git = allow_named_remote_git && !mutates_env;
    for seg in statements.iter().flatten() {
        if !seg.is_empty()
            && let Some(src) = segment_outside(seg, depth, allow_git, outer_raw)
        {
            return Some(src);
        }
    }
    None
}

enum WrapperStep {
    Continue,
    Done(Option<Source>),
}

fn skip_env_wrapper(
    words: &[String],
    idx: &mut usize,
    depth: usize,
    raw_command: &str,
) -> WrapperStep {
    *idx += 1;
    while *idx < words.len() {
        let a = words[*idx].as_str();
        if a == "--" {
            *idx += 1;
            break;
        }
        if a == "-S" || a == "--split-string" {
            let inner = words
                .get(*idx + 1)
                .and_then(|s| shell_command_outside(s, depth + 1, false, raw_command));
            return WrapperStep::Done(whole_text_outside(raw_command).max(inner));
        }
        if let Some(s) = a
            .strip_prefix("--split-string=")
            .or_else(|| a.strip_prefix("-S"))
            && !s.is_empty()
        {
            let inner = shell_command_outside(s, depth + 1, false, raw_command);
            return WrapperStep::Done(whole_text_outside(raw_command).max(inner));
        }
        if matches!(
            a,
            "-u" | "-C" | "-P" | "-a" | "--unset" | "--chdir" | "--argv0"
        ) {
            if words.get(*idx + 1).is_none() {
                return WrapperStep::Done(whole_text_outside(raw_command));
            }
            *idx += 2;
            continue;
        }
        if matches!(
            a,
            "-i" | "-0"
                | "-v"
                | "--ignore-environment"
                | "--null"
                | "--debug"
                | "--list-signal-handling"
        ) || a.starts_with("--unset=")
            || a.starts_with("--chdir=")
            || a.starts_with("--argv0=")
            || crate::outward::is_env_assignment(a)
        {
            *idx += 1;
            continue;
        }
        if a.starts_with('-') {
            return WrapperStep::Done(whole_text_outside(raw_command));
        }
        break;
    }
    WrapperStep::Continue
}

fn skip_arg_wrapper(
    words: &[String],
    idx: &mut usize,
    value_flags: &[&str],
    bool_flags: &[&str],
    env_ok: bool,
    raw_command: &str,
) -> WrapperStep {
    *idx += 1;
    while *idx < words.len() {
        let a = words[*idx].as_str();
        if a == "--" {
            *idx += 1;
            break;
        }
        if value_flags.contains(&a) {
            if words.get(*idx + 1).is_none() {
                return WrapperStep::Done(whole_text_outside(raw_command));
            }
            *idx += 2;
            continue;
        }
        if bool_flags.contains(&a) || (env_ok && crate::outward::is_env_assignment(a)) {
            *idx += 1;
            continue;
        }
        if a.starts_with('-') {
            return WrapperStep::Done(whole_text_outside(raw_command));
        }
        break;
    }
    WrapperStep::Continue
}

fn skip_timeout_wrapper(words: &[String], idx: &mut usize, raw_command: &str) -> WrapperStep {
    *idx += 1;
    while *idx < words.len() {
        let a = words[*idx].as_str();
        if a == "--" {
            *idx += 1;
            break;
        }
        if matches!(a, "-k" | "-s" | "--kill-after" | "--signal") {
            if words.get(*idx + 1).is_none() {
                return WrapperStep::Done(whole_text_outside(raw_command));
            }
            *idx += 2;
            continue;
        }
        if matches!(a, "--foreground" | "--preserve-status" | "-v" | "--verbose")
            || a.starts_with("--kill-after=")
            || a.starts_with("--signal=")
            || (a.starts_with("-k") && a.len() > 2)
            || (a.starts_with("-s") && a.len() > 2)
        {
            *idx += 1;
            continue;
        }
        if a.starts_with('-') {
            return WrapperStep::Done(whole_text_outside(raw_command));
        }
        break;
    }
    // `timeout` / `gtimeout` always consumes one positional `<duration>` before the command.
    if *idx < words.len() {
        *idx += 1;
    }
    WrapperStep::Continue
}

fn is_safe_shell_short_flag(c: char) -> bool {
    matches!(c, 'l' | 'e' | 'u' | 'x' | 'f' | 'i')
}

fn shell_c_outside(
    rest: &[String],
    depth: usize,
    allow_git_sync: bool,
    raw_command: &str,
) -> Option<Source> {
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        if matches!(arg, "-o" | "+o") {
            if rest.get(i + 1).is_none() {
                return whole_text_outside(raw_command);
            }
            i += 2;
            continue;
        }
        let is_c = arg == "-c"
            || arg == "--command"
            || (arg.starts_with('-')
                && !arg.starts_with("--")
                && arg.len() > 1
                && arg[1..].contains('c')
                && arg[1..]
                    .chars()
                    .all(|c| c == 'c' || is_safe_shell_short_flag(c)));
        if is_c {
            let Some(script) = rest.get(i + 1) else {
                return whole_text_outside(raw_command);
            };
            let mut found = shell_command_outside(script, depth + 1, allow_git_sync, raw_command);
            if rest.len() > i + 2 {
                found = found.max(whole_text_outside(&rest[i + 1..].join(" ")));
            }
            return found;
        }
        let known_bool = matches!(arg, "--login" | "--norc" | "--noprofile" | "--posix")
            || (arg.len() > 1
                && arg.starts_with(['-', '+'])
                && !arg.starts_with("--")
                && arg[1..].chars().all(is_safe_shell_short_flag));
        if known_bool {
            i += 1;
            continue;
        }
        return whole_text_outside(raw_command);
    }
    whole_text_outside(raw_command)
}

const SUDO_VALUE_FLAGS: &[&str] = &[
    "-u",
    "-g",
    "-C",
    "-p",
    "-h",
    "-r",
    "-t",
    "-T",
    "-D",
    "-R",
    "-U",
    "--user",
    "--group",
    "--close-from",
    "--prompt",
    "--host",
    "--role",
    "--type",
    "--command-timeout",
    "--chdir",
    "--chroot",
    "--other-user",
];

const SUDO_BOOL_FLAGS: &[&str] = &[
    "-E",
    "-H",
    "-n",
    "-A",
    "-b",
    "-B",
    "-i",
    "-k",
    "-K",
    "-P",
    "-S",
    "--preserve-env",
    "--set-home",
    "--non-interactive",
    "--askpass",
    "--background",
    "--bell",
    "--login",
    "--reset-timestamp",
    "--remove-timestamp",
    "--preserve-groups",
    "--stdin",
];

const ARCH_BOOL_FLAGS: &[&str] = &[
    "-arm64", "-x86_64", "-i386", "-ppc", "-ppc64", "-32", "-64", "-c", "-h",
];

fn unwrap_known_wrapper(
    base: &str,
    words: &[String],
    idx: &mut usize,
    depth: usize,
    allow_git_sync: &mut bool,
    raw_command: &str,
) -> Option<WrapperStep> {
    let step = match base {
        "env" => {
            *allow_git_sync = false;
            skip_env_wrapper(words, idx, depth, raw_command)
        }
        "sudo" => {
            *allow_git_sync = false;
            skip_arg_wrapper(
                words,
                idx,
                SUDO_VALUE_FLAGS,
                SUDO_BOOL_FLAGS,
                true,
                raw_command,
            )
        }
        "exec" => {
            *allow_git_sync = false;
            skip_arg_wrapper(words, idx, &["-a"], &["-c", "-l"], false, raw_command)
        }
        "command" => skip_arg_wrapper(words, idx, &[], &["-p", "-v", "-V"], false, raw_command),
        "nohup" | "builtin" => skip_arg_wrapper(words, idx, &[], &[], false, raw_command),
        "time" => skip_arg_wrapper(words, idx, &[], &["-p", "-l", "-h"], false, raw_command),
        "nice" => skip_arg_wrapper(words, idx, &["-n", "--adjustment"], &[], false, raw_command),
        "caffeinate" => skip_arg_wrapper(
            words,
            idx,
            &["-t", "-w"],
            &["-d", "-i", "-m", "-s", "-u"],
            false,
            raw_command,
        ),
        "arch" => {
            *allow_git_sync = false;
            skip_arg_wrapper(
                words,
                idx,
                &["-arch", "-e", "-d"],
                ARCH_BOOL_FLAGS,
                false,
                raw_command,
            )
        }
        "timeout" | "gtimeout" => skip_timeout_wrapper(words, idx, raw_command),
        _ => return None,
    };
    Some(step)
}

fn is_nested_exec_head(base: &str) -> bool {
    matches!(
        base,
        "bash"
            | "sh"
            | "zsh"
            | "dash"
            | "ksh"
            | "fish"
            | "tcsh"
            | "csh"
            | "env"
            | "sudo"
            | "exec"
            | "command"
            | "nohup"
            | "builtin"
            | "time"
            | "nice"
            | "caffeinate"
            | "arch"
            | "timeout"
            | "gtimeout"
            | "xargs"
            | "parallel"
            | "ssh"
            | "su"
            | "watch"
            | "script"
            | "find"
            | "rg"
            | "eval"
            | "git"
            | "nunchiro"
    )
}

fn unknown_program_outside(rest: &[String], depth: usize, raw_command: &str) -> Option<Source> {
    let bases: Vec<String> = rest
        .iter()
        .map(|w| w.rsplit('/').next().unwrap_or(w).to_ascii_lowercase())
        .collect();
    let mut seen_git_fetch = false;
    for w in bases.iter().rev() {
        if matches!(w.as_str(), "curl" | "wget" | "gh") || (w == "git" && seen_git_fetch) {
            return Some(Source::Web);
        }
        if matches!(
            w.as_str(),
            "clone" | "pull" | "fetch" | "ls-remote" | "submodule"
        ) {
            seen_git_fetch = true;
        }
    }
    let mut found = None;
    let mut heads = bases
        .iter()
        .enumerate()
        .filter(|(j, base)| *j + 1 < rest.len() && is_nested_exec_head(base));
    if let Some((first, _)) = heads.next() {
        let mut has_more = false;
        let mut later_exec = None;
        for (j, base) in heads {
            has_more = true;
            if later_exec.is_none() && !matches!(base.as_str(), "git" | "nunchiro" | "find" | "rg")
            {
                later_exec = Some(j);
            }
        }
        let recurse = |idx: usize| {
            if depth >= MAX_SHELL_DEPTH {
                whole_text_outside(raw_command)
            } else {
                segment_outside(&rest[idx..], depth + 1, false, raw_command)
            }
        };
        found = found.max(recurse(first));
        if found != Some(Source::Web)
            && let Some(exec_idx) = later_exec
        {
            found = found.max(recurse(exec_idx));
        }
        if found != Some(Source::Web) && has_more {
            found = found.max(whole_text_outside(raw_command));
        }
    }
    found
}

fn segment_outside(
    words: &[String],
    depth: usize,
    mut allow_git_sync: bool,
    raw_command: &str,
) -> Option<Source> {
    let mut idx = 0;
    while idx < words.len() {
        let w = words[idx].as_str();
        if crate::outward::is_env_assignment(w) {
            allow_git_sync = false;
            idx += 1;
            continue;
        }
        if w == "!" {
            idx += 1;
            continue;
        }
        if !is_test_bracket_cmd(w) && has_shell_glob(w) {
            return Some(Source::Web);
        }
        let base = w.rsplit('/').next().unwrap_or(w).to_ascii_lowercase();
        if let Some(step) = unwrap_known_wrapper(
            &base,
            words,
            &mut idx,
            depth,
            &mut allow_git_sync,
            raw_command,
        ) {
            match step {
                WrapperStep::Continue => continue,
                WrapperStep::Done(res) => return res,
            }
        }
        return match base.as_str() {
            "bash" | "sh" | "zsh" | "dash" | "ksh" => {
                shell_c_outside(&words[idx + 1..], depth, allow_git_sync, raw_command)
            }
            "xargs" | "source" | "." | "parallel" | "ssh" | "su" | "watch" | "script" | "fish"
            | "tcsh" | "csh" => whole_text_outside(raw_command),
            "eval" => {
                let joined = words[idx + 1..].join(" ");
                whole_text_outside(raw_command).max(shell_command_outside(
                    &joined,
                    depth + 1,
                    false,
                    raw_command,
                ))
            }
            "find" => {
                let execs = words[idx + 1..]
                    .iter()
                    .any(|a| matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir"));
                execs.then(|| whole_text_outside(raw_command)).flatten()
            }
            "rg" => {
                let runs_pre = words[idx + 1..].iter().any(|a| a.starts_with("--pre"));
                runs_pre.then(|| whole_text_outside(raw_command)).flatten()
            }
            "curl" | "wget" | "gh" => Some(Source::Web),
            "nunchiro" => nunchiro_outside(&words[idx + 1..]),
            "git" => git_outside(&words[idx + 1..], allow_git_sync, raw_command),
            _ => unknown_program_outside(&words[idx + 1..], depth, raw_command),
        };
    }
    None
}

fn nunchiro_outside(args: &[String]) -> Option<Source> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if has_shell_glob(a) {
            return Some(Source::Web);
        }
        if matches!(a, "--machine" | "--home") {
            if args.get(i + 1).is_none_or(|v| has_shell_glob(v)) {
                return Some(Source::Web);
            }
            i += 2;
            continue;
        }
        if a.starts_with("--machine=") || a.starts_with("--home=") {
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            let web = args[i + 1..]
                .iter()
                .any(|x| x.eq_ignore_ascii_case("browser") || has_shell_glob(x));
            if web {
                return Some(Source::Web);
            }
            let hands = args[i + 1..]
                .iter()
                .any(|x| x.eq_ignore_ascii_case("hands"));
            return hands.then_some(Source::Tool);
        }
        if a.eq_ignore_ascii_case("browser") {
            return Some(Source::Web);
        }
        return a.eq_ignore_ascii_case("hands").then_some(Source::Tool);
    }
    None
}

fn is_git_alias_override(cfg: &str) -> bool {
    cfg.to_ascii_lowercase().starts_with("alias.")
}

const GIT_GLOBAL_VALUE_FLAGS: &[&str] = &[
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--super-prefix",
    "--list-cmds",
    "--attr-source",
];

const GIT_GLOBAL_BOOL_FLAGS: &[&str] = &[
    "--no-pager",
    "-p",
    "--paginate",
    "-P",
    "--bare",
    "--no-replace-objects",
    "--literal-pathspecs",
    "--glob-pathspecs",
    "--noglob-pathspecs",
    "--icase-pathspecs",
    "--no-optional-locks",
    "--no-lazy-fetch",
    "--no-advice",
    "--html-path",
    "--man-path",
    "--info-path",
];

enum GitGlobalScan {
    Subcommand {
        idx: usize,
        only_safe_global: bool,
        scan_whole_text: bool,
    },
    Done(Option<Source>),
}

fn scan_git_global_flags(args: &[String], raw_command: &str) -> GitGlobalScan {
    let mut i = 0;
    let mut only_safe_global = true;
    let mut scan_whole_text = false;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-C" {
            let Some(dir) = args.get(i + 1) else {
                return GitGlobalScan::Done(Some(Source::Web));
            };
            if dir.is_empty() || dir.starts_with('-') || has_shell_glob(dir) {
                only_safe_global = false;
            }
            i += 2;
            continue;
        }
        if matches!(a, "-c" | "--config-env") {
            if args.get(i + 1).is_none_or(|v| is_git_alias_override(v)) {
                return GitGlobalScan::Done(Some(Source::Web));
            }
            only_safe_global = false;
            scan_whole_text = true;
            i += 2;
            continue;
        }
        if a == "--exec-path" || a.starts_with("--exec-path=") {
            only_safe_global = false;
            scan_whole_text = true;
            i += 1;
            continue;
        }
        if GIT_GLOBAL_VALUE_FLAGS.contains(&a) {
            only_safe_global = false;
            i += 2;
            continue;
        }
        if let Some(cfg) = a
            .strip_prefix("--config-env=")
            .or_else(|| a.strip_prefix("-c").filter(|s| !s.is_empty()))
        {
            if is_git_alias_override(cfg) {
                return GitGlobalScan::Done(Some(Source::Web));
            }
            only_safe_global = false;
            scan_whole_text = true;
            i += 1;
            continue;
        }
        if GIT_GLOBAL_BOOL_FLAGS.contains(&a)
            || a.starts_with("--git-dir=")
            || a.starts_with("--work-tree=")
            || a.starts_with("--namespace=")
            || a.starts_with("--super-prefix=")
            || a.starts_with("--attr-source=")
        {
            only_safe_global = false;
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            let risky_arg = args[i + 1..]
                .iter()
                .any(|t| has_shell_glob(t) || is_git_alias_override(t));
            return GitGlobalScan::Done(
                risky_arg
                    .then_some(Source::Web)
                    .max(whole_text_outside(raw_command)),
            );
        }
        break;
    }
    GitGlobalScan::Subcommand {
        idx: i,
        only_safe_global,
        scan_whole_text,
    }
}

fn git_remote_outside(args: &[String]) -> Option<Source> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if has_shell_glob(a) {
            return Some(Source::Web);
        }
        if matches!(a, "-v" | "--verbose") {
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            return Some(Source::Web);
        }
        return matches!(
            a.to_ascii_lowercase().as_str(),
            "add" | "set-url" | "update"
        )
        .then_some(Source::Web);
    }
    None
}

fn is_sensitive_git_config_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower.starts_with("remote.")
        || lower.starts_with("url.")
        || lower.starts_with("alias.")
        || lower.starts_with("http.")
        || lower.starts_with("protocol.")
        || lower.starts_with("credential.")
        || lower.starts_with("include.")
        || lower.starts_with("includeif.")
        || lower.starts_with("submodule.")
        || matches!(
            lower.as_str(),
            "core.sshcommand"
                | "core.gitproxy"
                | "core.fsmonitor"
                | "core.hookspath"
                | "core.askpass"
                | "ssh.variant"
                | "uploadpack.packobjectshook"
        )
        || lower.ends_with(".sshcommand")
        || lower.ends_with(".uploadpack")
        || lower.ends_with(".gitproxy")
}

fn git_config_outside(args: &[String]) -> Option<Source> {
    let (mut i, mut after_dd) = (0, false);
    let (mut read_only, mut explicit_write, mut edit_mode) = (false, false, false);
    let mut positionals: Vec<&str> = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if has_shell_glob(a) {
            return Some(Source::Web);
        }
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if matches!(
                a,
                "-f" | "--file" | "--blob" | "--type" | "--default" | "--comment"
            ) {
                i += 2;
                continue;
            }
            if matches!(
                a,
                "-l" | "--list"
                    | "--get"
                    | "--get-all"
                    | "--get-regexp"
                    | "--get-urlmatch"
                    | "--get-color"
                    | "--get-colorbool"
            ) {
                read_only = true;
            } else if matches!(
                a,
                "--add" | "--replace-all" | "--rename-section" | "--unset" | "--unset-all"
            ) {
                explicit_write = true;
            } else if matches!(a, "-e" | "--edit") {
                edit_mode = true;
            }
            i += 1;
            continue;
        }
        if positionals.is_empty() && !after_dd {
            match a.to_ascii_lowercase().as_str() {
                "get" | "list" => {
                    read_only = true;
                    i += 1;
                    continue;
                }
                "set" | "unset" | "rename-section" => {
                    explicit_write = true;
                    i += 1;
                    continue;
                }
                "edit" => {
                    edit_mode = true;
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        positionals.push(a);
        i += 1;
    }
    if edit_mode {
        return Some(Source::Web);
    }
    if read_only && !explicit_write {
        return None;
    }
    let is_write = explicit_write || positionals.len() >= 2;
    if !is_write {
        return None;
    }
    let key_risky = positionals
        .iter()
        .any(|p| is_sensitive_git_config_key(p))
        .then_some(Source::Web);
    let val_risky = positionals
        .iter()
        .filter_map(|p| whole_text_outside(p))
        .max();
    key_risky.max(val_risky)
}

fn git_archive_outside(args: &[String]) -> Option<Source> {
    for a in args {
        if a == "--" {
            break;
        }
        if has_shell_glob(a) || a == "--remote" || a.starts_with("--remote=") {
            return Some(Source::Web);
        }
    }
    None
}

fn git_outside(args: &[String], allow_git_sync: bool, raw_command: &str) -> Option<Source> {
    let (i, only_safe_global, scan_whole_text) = match scan_git_global_flags(args, raw_command) {
        GitGlobalScan::Subcommand {
            idx,
            only_safe_global,
            scan_whole_text,
        } => (idx, only_safe_global, scan_whole_text),
        GitGlobalScan::Done(res) => return res,
    };
    let floor = scan_whole_text
        .then(|| whole_text_outside(raw_command))
        .flatten();
    let Some(sub) = args.get(i) else {
        return floor;
    };
    if has_shell_glob(sub) {
        return Some(Source::Web);
    }
    let res = match sub.to_ascii_lowercase().as_str() {
        "clone" | "ls-remote" | "submodule" | "fetch-pack" => Some(Source::Web),
        "fetch" | "pull" => {
            if allow_git_sync && only_safe_global && is_safe_named_remote_git_sync(&args[i + 1..]) {
                None
            } else {
                Some(Source::Web)
            }
        }
        "remote" => git_remote_outside(&args[i + 1..]),
        "config" => git_config_outside(&args[i + 1..]),
        "archive" => git_archive_outside(&args[i + 1..]),
        "grep" => {
            let mut found = None;
            for x in &args[i + 1..] {
                if x.starts_with("--op") {
                    found = found.max(whole_text_outside(raw_command));
                } else if x.starts_with('-')
                    && !x.starts_with("--")
                    && let Some((_, attached)) = x.split_once('O')
                {
                    found = found.max(whole_text_outside(raw_command));
                    if !attached.is_empty() {
                        found = found.max(whole_text_outside(attached));
                    }
                }
            }
            found
        }
        _ => None,
    };
    floor.max(res)
}

fn is_safe_git_sync_flag(a: &str) -> bool {
    if matches!(
        a,
        "-a" | "--append"
            | "-q"
            | "--quiet"
            | "-v"
            | "--verbose"
            | "-p"
            | "--prune"
            | "-P"
            | "--prune-tags"
            | "-t"
            | "--tags"
            | "-n"
            | "--no-tags"
            | "--ff-only"
            | "--ff"
            | "--no-ff"
            | "--rebase"
            | "--no-rebase"
            | "--rebase=false"
            | "--rebase=true"
            | "--rebase=merges"
            | "--autostash"
            | "--no-autostash"
            | "--unshallow"
            | "-f"
            | "--force"
            | "--dry-run"
            | "--no-recurse-submodules"
            | "--recurse-submodules=no"
            | "--stat"
            | "--no-stat"
            | "--no-edit"
    ) {
        return true;
    }
    a.starts_with('-')
        && !a.starts_with("--")
        && a.len() > 2
        && a[1..]
            .chars()
            .all(|c| matches!(c, 'a' | 'q' | 'v' | 'p' | 'P' | 't' | 'n' | 'f'))
}

/// Allows plain configured remote names (`origin`, `github`, `upstream`). Rejects slashes, colons, `@`, leading
/// dots/dashes, and `..` so URLs, SCP specs, and parent/absolute paths never pass. Note: Git also resolves a bare
/// single-component directory name in the current working directory if no matching remote exists in `.git/config`,
/// which remains inside the local worktree rather than traversing outside.
fn is_safe_git_remote_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '.'])
        && !s.contains("..")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn is_safe_git_ref_part(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '.', '/'])
        && !s.ends_with(['.', '/'])
        && !s.contains("..")
        && !s.contains("//")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

fn is_safe_git_src_ref(s: &str) -> bool {
    if !is_safe_git_ref_part(s) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("refs/") {
        return lower
            .strip_prefix("refs/heads/")
            .or_else(|| lower.strip_prefix("refs/tags/"))
            .is_some_and(|rest| !rest.is_empty());
    }
    !matches!(
        lower.split('/').next(),
        Some(
            "pull"
                | "pull-requests"
                | "merge-requests"
                | "changes"
                | "remotes"
                | "notes"
                | "for"
                | "meta"
                | "keep-around"
                | "pipelines"
                | "environments"
                | "workspaces"
        )
    )
}

fn is_safe_git_dst_ref(s: &str) -> bool {
    if !is_safe_git_ref_part(s) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("refs/") {
        return lower
            .strip_prefix("refs/heads/")
            .or_else(|| lower.strip_prefix("refs/tags/"))
            .or_else(|| lower.strip_prefix("refs/remotes/"))
            .is_some_and(|rest| !rest.is_empty());
    }
    is_safe_git_src_ref(s)
}

fn is_safe_git_refspec(s: &str) -> bool {
    let body = s.strip_prefix('+').unwrap_or(s);
    if body.is_empty() || body.contains("://") || body.contains('@') {
        return false;
    }
    match body.split_once(':') {
        None => is_safe_git_src_ref(body),
        Some((src, dst)) => {
            !dst.contains(':') && is_safe_git_src_ref(src) && is_safe_git_dst_ref(dst)
        }
    }
}

fn is_safe_named_remote_git_sync(args: &[String]) -> bool {
    let mut i = 0;
    let mut after_dd = false;
    let mut has_all = false;
    let mut positionals: Vec<&str> = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if has_shell_glob(a) {
            return false;
        }
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if a == "--depth" {
                let Some(n) = args.get(i + 1) else {
                    return false;
                };
                if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
                    return false;
                }
                i += 2;
                continue;
            }
            if let Some(n) = a.strip_prefix("--depth=") {
                if n.is_empty() || !n.chars().all(|c| c.is_ascii_digit()) {
                    return false;
                }
                i += 1;
                continue;
            }
            if a == "--all" {
                has_all = true;
                i += 1;
                continue;
            }
            if is_safe_git_sync_flag(a) {
                i += 1;
                continue;
            }
            return false;
        }
        positionals.push(a);
        i += 1;
    }
    if has_all {
        return positionals.is_empty();
    }
    match positionals.as_slice() {
        [] => true,
        [remote, refspecs @ ..] => {
            is_safe_git_remote_name(remote) && refspecs.iter().all(|r| is_safe_git_refspec(r))
        }
    }
}
