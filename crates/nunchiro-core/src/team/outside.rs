//! Command-position shell scan for outside-content taint (`team::outside_of` / `team::outside_of_with`).
//!
//! Parses clean shell statements via `outward::tokenize_statements`, inspects only program-position words
//! (unwrapping env assignments, common execution wrappers, and bounded `sh -c` recursion), and fails closed
//! to whole-text scanning whenever tokenization fails or dynamic wrappers (`xargs`, `eval`, `find -exec`,
//! `source`, `.`, shell control flow) appear.
//!
//! Default `outside_of` and Home seats (`home_lock == true`) always mark `git fetch`/`git pull` as `Source::Web`.
//! Non-Home coding project seats (`home_lock == false`) allow plain named-remote `git fetch`/`git pull`
//! (with `-C <dir>` and safe sync flags only) while keeping URLs, SCP specs, local paths, unsafe git flags,
//! env overrides, `git clone`, `git ls-remote`, `git submodule`, `curl`, `wget`, `gh`, web tools, and browsers
//! marked `Source::Web`.
use super::memory::Source;

/// Nunchiro's own MCP server, as docs/cli.md names it.
const OWN_SERVER: &str = "nunchiro";
const MAX_SHELL_DEPTH: usize = 4;
const MAX_SHELL_SCAN_BYTES: usize = 64 * 1024;

const SHELL_RESERVED: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "select", "repeat", "coproc", "alias", "function",
];

/// What a tool call reads from outside this Mac's conversation, by its name and input as an agent's hook gives them
/// (Claude and Codex): a mail connector, a web fetch or search, another MCP server's results, or a shell command that
/// fetches a page, an issue or a repository. Nunchiro's own MCP server is not outside.
/// Fails closed (as a Home seat / unknown context): `git fetch` and `git pull` always count as `Source::Web`.
pub fn outside_of(tool: &str, input: &serde_json::Value) -> Option<Source> {
    outside_of_with(tool, input, true)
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
    let allow_named_remote_git = !home_lock;
    if let Some(command) = input["command"].as_str() {
        return shell_command_outside(command, 0, allow_named_remote_git);
    }
    if let Some(arr) = input["command"].as_array() {
        if arr.is_empty() {
            return None;
        }
        let mut argv = Vec::with_capacity(arr.len());
        for item in arr {
            let Some(s) = item.as_str() else {
                return Some(Source::Web);
            };
            argv.push(s.to_string());
        }
        let raw = argv.join(" ");
        return segment_outside(&argv, 0, allow_named_remote_git, &raw);
    }
    None
}

fn has_shell_glob(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

fn is_test_bracket_cmd(w: &str) -> bool {
    matches!(w, "[" | "[[" | "/bin/[" | "/usr/bin/[")
}

fn whole_text_words_outside(text: &str) -> Option<Source> {
    let words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || ";|&()\"'`=".contains(c))
        .filter(|w| !w.is_empty())
        .map(|w| w.rsplit('/').next().unwrap_or(w).to_ascii_lowercase())
        .collect();
    let fetches = words.iter().enumerate().any(|(i, w)| {
        matches!(w.as_str(), "curl" | "wget" | "gh")
            || (w == "nunchiro" && words[i + 1..].iter().any(|next| next == "browser"))
            || (w == "git"
                && words[i + 1..].iter().any(|next| {
                    matches!(
                        next.as_str(),
                        "clone" | "pull" | "fetch" | "ls-remote" | "submodule"
                    )
                }))
    });
    fetches.then_some(Source::Web)
}

/// Whole-text fallback scan used whenever shell tokenization fails or a dynamic wrapper (`xargs`, `eval`,
/// `find -exec`, `source`, `.`, shell control flow) runs. Checks both raw tokens and quote/backslash-stripped
/// text so split spellings like `c""url` or `c\url` inside unparseable shell still fail closed.
fn whole_text_outside(command: &str) -> Option<Source> {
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

fn shell_command_outside(
    command: &str,
    depth: usize,
    allow_named_remote_git: bool,
) -> Option<Source> {
    if depth > MAX_SHELL_DEPTH {
        return Some(Source::Web);
    }
    if command.len() > MAX_SHELL_SCAN_BYTES {
        return whole_text_outside(command);
    }
    let Some((statements, _)) = crate::outward::tokenize_statements(command) else {
        return whole_text_outside(command);
    };
    if statements
        .iter()
        .any(|stmt| stmt.len() > 1 && stmt.iter().any(Vec::is_empty))
    {
        return whole_text_outside(command);
    }
    let has_reserved = statements.iter().flatten().any(|seg| {
        seg.first()
            .is_some_and(|head| SHELL_RESERVED.contains(&head.as_str()))
    });
    if has_reserved {
        return whole_text_outside(command);
    }
    for seg in statements.iter().flatten() {
        if !seg.is_empty()
            && let Some(src) = segment_outside(seg, depth, allow_named_remote_git, command)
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
            if let Some(s) = words.get(*idx + 1)
                && let Some(src) = shell_command_outside(s, depth + 1, false)
            {
                return WrapperStep::Done(Some(src));
            }
            *idx += 2;
            continue;
        }
        if let Some(s) = a
            .strip_prefix("--split-string=")
            .or_else(|| a.strip_prefix("-S"))
            && !s.is_empty()
        {
            if let Some(src) = shell_command_outside(s, depth + 1, false) {
                return WrapperStep::Done(Some(src));
            }
            *idx += 1;
            continue;
        }
        if matches!(
            a,
            "-u" | "-C" | "-P" | "-a" | "--unset" | "--chdir" | "--argv0"
        ) {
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

fn skip_arg_wrapper(words: &[String], idx: &mut usize, value_flags: &[&str], env_ok: bool) {
    *idx += 1;
    while *idx < words.len() {
        let a = words[*idx].as_str();
        if a == "--" {
            *idx += 1;
            break;
        }
        if value_flags.contains(&a) {
            *idx += 2;
            continue;
        }
        if a.starts_with('-') || (env_ok && crate::outward::is_env_assignment(a)) {
            *idx += 1;
            continue;
        }
        break;
    }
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
    // `timeout` always consumes one positional `<duration>` before the command.
    if *idx < words.len() {
        *idx += 1;
    }
    WrapperStep::Continue
}

fn shell_c_outside(rest: &[String], depth: usize, allow_git_sync: bool) -> Option<Source> {
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        if arg == "--" {
            break;
        }
        if matches!(arg, "-o" | "+o") {
            i += 2;
            continue;
        }
        let is_c = arg == "-c"
            || arg == "--command"
            || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('c'));
        if is_c {
            let script = rest.get(i + 1)?;
            if let Some(src) = shell_command_outside(script, depth + 1, allow_git_sync) {
                return Some(src);
            }
            if rest.len() > i + 2 && crate::outward::tokenize_statements(script).is_none() {
                return whole_text_outside(&rest[i + 1..].join(" "));
            }
            return None;
        }
        if !arg.starts_with('-') && !arg.starts_with('+') {
            break;
        }
        i += 1;
    }
    None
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
        match base.as_str() {
            "env" => {
                allow_git_sync = false;
                if let WrapperStep::Done(res) =
                    skip_env_wrapper(words, &mut idx, depth, raw_command)
                {
                    return res;
                }
            }
            "sudo" => {
                allow_git_sync = false;
                skip_arg_wrapper(words, &mut idx, SUDO_VALUE_FLAGS, true);
            }
            "exec" => {
                allow_git_sync = false;
                skip_arg_wrapper(words, &mut idx, &["-a"], false);
            }
            "command" | "nohup" | "time" | "builtin" => {
                skip_arg_wrapper(words, &mut idx, &[], false)
            }
            "nice" => skip_arg_wrapper(words, &mut idx, &["-n"], false),
            "caffeinate" => skip_arg_wrapper(words, &mut idx, &["-t", "-w"], false),
            "arch" => skip_arg_wrapper(words, &mut idx, &["-arch", "-e"], false),
            "timeout" => {
                if let WrapperStep::Done(res) = skip_timeout_wrapper(words, &mut idx, raw_command) {
                    return res;
                }
            }
            "bash" | "sh" | "zsh" | "dash" | "ksh" => {
                return shell_c_outside(&words[idx + 1..], depth, allow_git_sync);
            }
            "xargs" | "source" | "." | "parallel" => return whole_text_outside(raw_command),
            "eval" => {
                let joined = words[idx + 1..].join(" ");
                return whole_text_outside(raw_command).max(shell_command_outside(
                    &joined,
                    depth + 1,
                    false,
                ));
            }
            "find" => {
                let execs = words[idx + 1..]
                    .iter()
                    .any(|a| matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir"));
                return execs.then(|| whole_text_outside(raw_command)).flatten();
            }
            "rg" => {
                let runs_pre = words[idx + 1..].iter().any(|a| a.starts_with("--pre"));
                return runs_pre.then(|| whole_text_outside(raw_command)).flatten();
            }
            "curl" | "wget" | "gh" => return Some(Source::Web),
            "nunchiro" => return nunchiro_outside(&words[idx + 1..]),
            "git" => return git_outside(&words[idx + 1..], allow_git_sync, raw_command),
            _ => return None,
        }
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
            let risky = args[i + 1..]
                .iter()
                .any(|x| x.eq_ignore_ascii_case("browser") || has_shell_glob(x));
            return risky.then_some(Source::Web);
        }
        return a.eq_ignore_ascii_case("browser").then_some(Source::Web);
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
    "--exec-path",
    "--list-cmds",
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
];

enum GitGlobalScan {
    Subcommand { idx: usize, only_safe_global: bool },
    Done(Option<Source>),
}

fn scan_git_global_flags(args: &[String]) -> GitGlobalScan {
    let mut i = 0;
    let mut only_safe_global = true;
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
            i += 2;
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
            i += 1;
            continue;
        }
        if GIT_GLOBAL_BOOL_FLAGS.contains(&a)
            || a.starts_with("--git-dir=")
            || a.starts_with("--work-tree=")
            || a.starts_with("--namespace=")
            || a.starts_with("--super-prefix=")
            || a.starts_with("--exec-path=")
        {
            only_safe_global = false;
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            let risky = args[i + 1..].iter().any(|t| {
                has_shell_glob(t)
                    || matches!(
                        t.to_ascii_lowercase().as_str(),
                        "clone" | "pull" | "fetch" | "ls-remote" | "submodule"
                    )
            });
            return GitGlobalScan::Done(risky.then_some(Source::Web));
        }
        break;
    }
    GitGlobalScan::Subcommand {
        idx: i,
        only_safe_global,
    }
}

fn git_outside(args: &[String], allow_git_sync: bool, raw_command: &str) -> Option<Source> {
    let (i, only_safe_global) = match scan_git_global_flags(args) {
        GitGlobalScan::Subcommand {
            idx,
            only_safe_global,
        } => (idx, only_safe_global),
        GitGlobalScan::Done(res) => return res,
    };
    let sub = args.get(i)?;
    if has_shell_glob(sub) {
        return Some(Source::Web);
    }
    match sub.to_ascii_lowercase().as_str() {
        "clone" | "ls-remote" | "submodule" => Some(Source::Web),
        "fetch" | "pull" => {
            if allow_git_sync && only_safe_global && is_safe_named_remote_git_sync(&args[i + 1..]) {
                None
            } else {
                Some(Source::Web)
            }
        }
        "grep" => {
            let runs_pager = args[i + 1..].iter().any(|x| {
                x.starts_with("--op")
                    || (x.starts_with('-') && !x.starts_with("--") && x.contains('O'))
            });
            runs_pager
                .then(|| whole_text_outside(raw_command))
                .flatten()
        }
        _ => None,
    }
}

fn is_safe_git_sync_flag(a: &str) -> bool {
    if matches!(
        a,
        "-q" | "--quiet"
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
            .all(|c| matches!(c, 'q' | 'v' | 'p' | 'P' | 't' | 'n' | 'f'))
}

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

fn is_safe_git_refspec(s: &str) -> bool {
    let body = s.strip_prefix('+').unwrap_or(s);
    if body.is_empty() || body.contains("://") || body.contains('@') {
        return false;
    }
    match body.split_once(':') {
        None => is_safe_git_ref_part(body),
        Some((src, dst)) => {
            !dst.contains(':') && is_safe_git_ref_part(src) && is_safe_git_ref_part(dst)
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
