//! Non-Home ACP inspection asks. Tainted and read-only seats only get the
//! listed command and read shapes, subject to the project and seat ceilings.
use super::{Acp, auto_allow_option_with, home_hands, is_outward_permission_with, is_truncated};
use serde_json::Value;
use std::path::Path;

const MAX_READONLY_CMD_BYTES: usize = 8192;

/// Core auto-allow policy passed into `Acp::pump` for one seat on one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AcpAutoPolicy {
    /// Clean (untainted), writable, non-Home seat: auto-allow all non-outward local asks.
    pub full_local: bool,
    /// Non-Home seat with `permission_answers: true` and base ceiling >= Auto (even when tainted or `read_only`):
    /// auto-allow strictly read-only local workspace inspection asks only.
    pub read_only_local: bool,
}

impl Acp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pick_auto_allow<'a>(
        &self,
        id: &str,
        runs: &[String],
        method: &str,
        params: &Value,
        opts: &'a [Value],
        switch_mode: bool,
        reads: Option<crate::team::Source>,
        policy: AcpAutoPolicy,
    ) -> Option<&'a str> {
        if switch_mode {
            return None;
        }
        if policy.full_local && crate::team::outside(&self.home, runs).is_none() {
            return auto_allow_option_with(method, params, opts, self.home_lock);
        }
        if policy.read_only_local && !self.home_lock && reads.is_none() {
            return allow_option(
                method,
                params,
                opts,
                self.home_lock,
                &self.root,
                self.kind_of(&params["toolCall"]),
            );
        }
        if self.home_lock {
            return home_hands::allow_option(
                &self.home,
                id,
                method,
                params,
                opts,
                self.client.env_path(),
            );
        }
        None
    }
}

/// Returns the `allow_once` optionId when an ask passes the strict read-only local workspace inspection policy.
pub(super) fn allow_option<'a>(
    method: &str,
    params: &Value,
    options: &'a [Value],
    home_lock: bool,
    root: &Path,
    remembered_kind: Option<&str>,
) -> Option<&'a str> {
    if home_lock || method != "session/request_permission" {
        return None;
    }
    let call = &params["toolCall"];
    if is_truncated(params) || is_truncated(call) {
        return None;
    }
    let kind = call["kind"].as_str().or(remembered_kind);
    if kind == Some("switch_mode") || is_outward_permission_with(params, home_lock) {
        return None;
    }
    if has_unsafe_tool_name(call) {
        return None;
    }
    let option_id = options
        .iter()
        .find(|o| o["kind"] == "allow_once")
        .and_then(|o| o["optionId"].as_str())
        .filter(|id| !id.is_empty())?;
    is_readonly_local_call(call, kind, root).then_some(option_id)
}

fn has_unsafe_tool_name(call: &Value) -> bool {
    for key in ["name", "toolName"] {
        let Some(name) = call[key].as_str() else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("mcp__")
            || [
                "write", "edit", "delete", "remove", "move", "rename", "create", "mkdir", "patch",
                "apply", "fetch", "web", "http", "curl", "wget", "mail", "send", "post", "publish",
                "eval", "sudo", "terminal",
            ]
            .iter()
            .any(|bad| lower.contains(bad))
        {
            return true;
        }
    }
    false
}

fn is_readonly_local_call(call: &Value, kind: Option<&str>, root: &Path) -> bool {
    let Some(located) = checked_locations(&call["locations"], root) else {
        return false;
    };
    let title = call["title"].as_str().unwrap_or_default();
    let raw = &call["rawInput"];
    let Some(fields) = raw.as_object() else {
        return raw.is_null()
            && kind == Some("read")
            && located
            && !title_has_sensitive_path(title, root);
    };
    let command = match (fields.get("command"), fields.get("CommandLine")) {
        (None, None) => {
            return kind == Some("read")
                && !title_has_sensitive_path(title, root)
                && readonly_paths(fields, located, root);
        }
        (Some(cmd), None) => readonly_command(cmd, root),
        (None, Some(cmd)) => cmd
            .as_str()
            .is_some_and(|s| is_readonly_shell_command(s, root)),
        _ => false,
    };
    if !command
        || matches!(
            kind,
            Some("edit" | "delete" | "move" | "fetch" | "switch_mode")
        )
    {
        return false;
    }
    let mut cwd = false;
    for (key, value) in fields {
        match key.as_str() {
            "command" | "CommandLine" => (),
            "description" | "toolSummary" if value.is_string() => (),
            "timeout" if value.is_number() => (),
            k if !cwd && is_cwd_key(k) => {
                if !value.is_null() && !value.as_str().is_some_and(|s| is_workspace_root(s, root)) {
                    return false;
                }
                cwd = true;
            }
            _ => return false,
        }
    }
    if is_command_shaped_title(title) {
        is_readonly_shell_command(title, root)
    } else {
        !title_has_sensitive_path(title, root)
    }
}

fn readonly_paths(fields: &serde_json::Map<String, Value>, located: bool, root: &Path) -> bool {
    let mut found = false;
    for (key, value) in fields {
        match key.as_str() {
            "path" | "file_path" | "filePath" | "AbsolutePath" => {
                if found
                    || !value
                        .as_str()
                        .is_some_and(|s| is_safe_workspace_path(s, root))
                {
                    return false;
                }
                found = true;
            }
            "description" | "toolSummary" => {
                if !value.is_string() {
                    return false;
                }
            }
            _ if value.is_number() => (),
            _ => return false,
        }
    }
    located || found
}

fn readonly_command(value: &Value, root: &Path) -> bool {
    if let Some(line) = value.as_str() {
        return is_readonly_shell_command(line, root);
    }
    let Some(args) = value.as_array() else {
        return false;
    };
    // Require the same words whether the peer runs argv directly or joins them for a shell.
    let mut words = Vec::new();
    for arg in args {
        let Some(word) = arg.as_str() else {
            return false;
        };
        if word.is_empty()
            || word.contains(char::is_whitespace)
            || has_glob(word)
            || word.contains([
                '\'', '"', '\\', '|', ';', '&', '<', '>', '$', '`', '(', ')', '{', '}', '#',
            ])
        {
            return false;
        }
        words.push(word);
    }
    is_readonly_shell_command(&words.join(" "), root)
}

// None means malformed or unsafe. A valid but empty list is not evidence of a path.
fn checked_locations(locs: &Value, root: &Path) -> Option<bool> {
    if locs.is_null() {
        return Some(false);
    }
    let locations = locs.as_array()?;
    for loc in locations {
        let path = loc.get("path")?.as_str()?;
        is_safe_workspace_path(path, root).then_some(())?;
    }
    Some(!locations.is_empty())
}

fn is_cwd_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "cwd"
            | "workdir"
            | "work_dir"
            | "workingdir"
            | "working_dir"
            | "working_directory"
            | "workingdirectory"
    )
}

fn is_workspace_root(dir: &str, root: &Path) -> bool {
    let Ok(canonical) = root.canonicalize() else {
        return false;
    };
    is_safe_workspace_path(dir, root)
        && canonical
            .join(dir)
            .canonicalize()
            .is_ok_and(|p| p == canonical)
}

fn title_has_sensitive_path(title: &str, root: &Path) -> bool {
    for tok in title.split_whitespace() {
        let clean =
            tok.trim_matches(|c: char| matches!(c, '\'' | '"' | '`' | ',' | ';' | ':' | '(' | ')'));
        if clean.is_empty() {
            continue;
        }
        if clean.starts_with('~') {
            return true;
        }
        if clean.starts_with('/') && !is_safe_workspace_path(clean, root) {
            return true;
        }
        if sensitive_path(clean) {
            return true;
        }
    }
    false
}

fn is_command_shaped_title(title: &str) -> bool {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.contains(['|', ';', '&', '>', '<', '`', '$', '(', ')']) {
        return true;
    }
    let Some(first) = trimmed.split_whitespace().next() else {
        return true;
    };
    if first.starts_with(['/', '.', '~']) || first.contains('=') {
        return true;
    }
    // A command-like title must pass even when its program is not allowed.
    let base = first.rsplit('/').next().unwrap_or(first);
    in_list(
        base,
        "git rg grep egrep fgrep ls wc head tail cat stat file pwd dirname basename sort uniq cut tr \
         sh bash zsh env xargs eval exec sudo find sed awk python python3 node pnpm npm cargo \
         rm mv cp touch mkdir chmod chown curl wget gh tee",
    )
}

fn has_glob(word: &str) -> bool {
    word.contains(['*', '?', '['])
}

// Check before tokenize_statements discards quotes. Only search patterns and
// rg glob values may contain these characters after tokenization.
fn has_unsupported_syntax(cmd: &str) -> bool {
    let mut quote = None;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (None | Some('"'), '\\') => {
                chars.next();
            }
            (None, '*' | '?' | '[') => return true,
            (None, '|') if chars.peek() == Some(&'|') => return true,
            _ => {}
        }
    }
    false
}

fn is_readonly_shell_command(cmd: &str, root: &Path) -> bool {
    if cmd.len() > MAX_READONLY_CMD_BYTES || cmd.contains(['\r', '\n', '\0']) {
        return false;
    }
    let cleaned = crate::team::strip_safe_stderr_dup(cmd);
    if has_unsupported_syntax(&cleaned) {
        return false;
    }
    let Some((statements, _)) = crate::outward::tokenize_statements(&cleaned) else {
        return false;
    };
    !statements.is_empty()
        && statements
            .iter()
            .flatten()
            .all(|seg| is_readonly_segment(seg, root))
}

fn allowed_program_name(head: &str) -> Option<&str> {
    if head.is_empty() || has_glob(head) {
        return None;
    }
    if !head.contains('/') {
        return Some(head);
    }
    for prefix in [
        "/bin/",
        "/usr/bin/",
        "/usr/local/bin/",
        "/opt/homebrew/bin/",
    ] {
        if let Some(name) = head.strip_prefix(prefix)
            && !name.is_empty()
            && !name.contains('/')
        {
            return Some(name);
        }
    }
    None
}

fn is_readonly_segment(words: &[String], root: &Path) -> bool {
    let Some((head, args)) = words.split_first() else {
        return false;
    };
    let Some(prog) = allowed_program_name(head) else {
        return false;
    };
    let search = matches!(prog, "rg" | "grep");
    if args
        .iter()
        .any(|word| word.starts_with('=') || (!search && has_glob(word)))
    {
        return false;
    }
    match prog {
        "git" => is_readonly_git(args, root),
        "rg" | "grep" => is_readonly_search(prog, args, root),
        "pwd" => args.iter().all(|a| matches!(a.as_str(), "-L" | "-P")),
        "ls" | "wc" | "cat" | "head" | "tail" | "sort" | "uniq" => file_args(prog, args, root),
        _ => false,
    }
}

fn file_args(prog: &str, args: &[String], root: &Path) -> bool {
    let mut words = args.iter().map(String::as_str);
    let mut after_dd = false;
    let mut paths = 0;
    while let Some(arg) = words.next() {
        if !after_dd && arg == "--" {
            after_dd = true;
            continue;
        }
        if after_dd || !arg.starts_with('-') {
            paths += 1;
            // uniq writes to its second positional argument.
            if (prog == "uniq" && paths > 1) || !is_safe_workspace_path(arg, root) {
                return false;
            }
            continue;
        }
        let ok = match prog {
            "ls" => {
                is_short_flag_set(arg, "laA1hRtrSdFGpsin")
                    || in_list(
                        arg,
                        "--all --almost-all --human-readable --recursive --reverse --directory --color",
                    )
                    || arg.starts_with("--color=")
            }
            "wc" => {
                is_short_flag_set(arg, "lwcmL")
                    || in_list(arg, "--lines --words --bytes --chars --max-line-length")
            }
            "cat" => {
                is_short_flag_set(arg, "nbsetvuETA")
                    || in_list(
                        arg,
                        "- --number --number-nonblank --squeeze-blank --show-ends --show-tabs",
                    )
            }
            "head" | "tail" => match arg {
                "-n" | "-c" | "--lines" | "--bytes" => words.next().is_some_and(is_count_arg),
                "-q" | "-v" | "--quiet" | "--verbose" => true,
                "-r" => prog == "tail",
                _ => ["--lines=", "--bytes=", "-n", "-c", "-"]
                    .iter()
                    .any(|prefix| arg.strip_prefix(prefix).is_some_and(is_count_arg)),
            },
            "sort" => match arg {
                "-k" | "-t" | "--key" | "--field-separator" => words.next().is_some(),
                _ => {
                    arg.starts_with("--key=")
                        || arg.starts_with("--field-separator=")
                        || in_list(
                            arg,
                            "--reverse --numeric-sort --version-sort --unique --ignore-case --stable --check",
                        )
                        || is_short_flag_set(arg, "rnghVufbdiscC")
                }
            },
            "uniq" => match arg {
                "-f" | "-s" | "-w" => words.next().is_some_and(digits),
                _ => {
                    in_list(arg, "--count --repeated --unique --ignore-case")
                        || is_short_flag_set(arg, "cdDui")
                }
            },
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

fn is_count_arg(s: &str) -> bool {
    digits(s.strip_prefix('+').unwrap_or(s))
}

fn is_readonly_git(args: &[String], root: &Path) -> bool {
    let mut words = args.iter().map(String::as_str);
    let sub = loop {
        match words.next() {
            Some("--no-pager") => (),
            Some("-C") => {
                if !words
                    .next()
                    .is_some_and(|dir| !dir.starts_with('-') && is_workspace_root(dir, root))
                {
                    return false;
                }
            }
            Some("branch") => {
                return matches!(
                    words.next(),
                    None | Some("--show-current" | "-a" | "-v" | "-vv" | "--list")
                ) && words.next().is_none();
            }
            Some(sub) if in_list(sub, "status log diff show rev-parse ls-files merge-base") => {
                break sub;
            }
            _ => return false,
        }
    };
    while let Some(arg) = words.next() {
        if arg == "--" {
            return words.all(|path| is_safe_workspace_path(path, root));
        }
        if !arg.starts_with('-') {
            if !is_safe_workspace_path(arg, root)
                || arg
                    .rsplit_once(':')
                    .is_some_and(|(_, path)| !is_safe_workspace_path(path, root))
            {
                return false;
            }
            continue;
        }
        if git_switch(sub, arg) {
            continue;
        }
        let (flag, attached) = arg
            .split_once('=')
            .map_or((arg, None), |(k, v)| (k, Some(v)));
        if attached.is_some() && !flag.starts_with("--") {
            return false;
        }
        let Some(value) = attached.or_else(|| words.next()) else {
            return false;
        };
        if value.is_empty() || value.starts_with('-') {
            return false;
        }
        // A separate value may also be parsed as a positional path by Git.
        if attached.is_none() && !is_safe_workspace_path(value, root) {
            return false;
        }
        let ok = match (sub, flag) {
            ("log" | "show", "--format" | "--pretty") => git_format(value),
            ("log" | "show", "-n" | "--max-count") | ("log" | "show" | "diff", "-U") => {
                digits(value)
            }
            ("log" | "show", "--since" | "--until" | "--author" | "--grep")
            | ("log" | "show" | "diff", "-S" | "-G") => true,
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

fn git_switch(sub: &str, arg: &str) -> bool {
    match sub {
        "status" => matches!(arg, "--short" | "--porcelain" | "-s" | "-b" | "--no-color"),
        "rev-parse" => matches!(
            arg,
            "--short" | "--abbrev-ref" | "--verify" | "--show-toplevel"
        ),
        "ls-files" => arg == "--cached",
        "merge-base" => arg == "--all",
        "log" | "show" | "diff" => {
            in_list(
                arg,
                "--stat --shortstat --numstat --name-only --name-status -p -w --no-color -s",
            ) || (sub == "diff" && matches!(arg, "--cached" | "--staged"))
                || (sub == "log"
                    && in_list(arg, "--graph --all --no-merges --first-parent --follow"))
                || (sub != "diff"
                    && (in_list(arg, "--oneline --decorate -i")
                        || arg.strip_prefix('-').is_some_and(digits)))
        }
        _ => false,
    }
}

fn git_format(value: &str) -> bool {
    if matches!(value, "oneline" | "short" | "medium" | "full" | "fuller") {
        return true;
    }
    // A bare name can select a configured format. Require a built-in name or explicit placeholders.
    let mut rest = value;
    if !rest.contains('%') {
        return false;
    }
    while let Some((_, suffix)) = rest.split_once('%') {
        let Some(next) = [
            "H", "h", "T", "t", "P", "p", "an", "ae", "ad", "ar", "cn", "ce", "cd", "cr", "cI",
            "aI", "s", "b", "B", "d", "D", "n", "%",
        ]
        .iter()
        .find_map(|code| suffix.strip_prefix(code)) else {
            return false;
        };
        rest = next;
    }
    true
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn in_list(word: &str, list: &str) -> bool {
    list.split_ascii_whitespace().any(|item| item == word)
}

fn source_glob(value: &str) -> bool {
    let glob = value.strip_prefix('!').unwrap_or(value);
    glob.strip_prefix("**/*.")
        .or_else(|| glob.strip_prefix("*."))
        .is_some_and(|ext| in_list(ext, "rs ts tsx js jsx mjs css html py sh md swift toml"))
}

fn is_readonly_search(prog: &str, args: &[String], root: &Path) -> bool {
    let rg = prog == "rg";
    let (short, switches, values) = if rg {
        (
            "isSwFxvolcnNHIUPaq0b",
            "--line-number --no-line-number --with-filename --no-filename --heading --no-heading \
             --files --files-with-matches --files-without-match --count --count-matches --smart-case \
             --ignore-case --case-sensitive --fixed-strings --word-regexp --line-regexp --invert-match \
             --only-matching --multiline --multiline-dotall --pcre2 --json --vimgrep --quiet --stats \
             --text --null --no-messages",
            "-j -M -d -E --max-depth --max-columns --threads --encoding --colors --engine --sort \
             --sortr --replace --field-context-separator --field-match-separator --context-separator --path-separator",
        )
    } else {
        (
            "EFGPivwxclLnHhoqsaIbZ",
            "--extended-regexp --fixed-strings --basic-regexp --ignore-case --invert-match --word-regexp \
             --line-regexp --count --files-with-matches --files-without-match --line-number --with-filename \
             --no-filename --only-matching --quiet --silent --no-messages --text --null",
            "--include --exclude --exclude-dir --colour --binary-files -D --devices",
        )
    };
    let mut words = args.iter().map(String::as_str);
    let mut paths = Vec::new();
    let mut needs_pattern = true;
    while let Some(arg) = words.next() {
        if arg == "--" {
            paths.extend(words);
            break;
        }
        if !arg.starts_with('-') {
            paths.push(arg);
            continue;
        }
        if in_list(arg, switches) || is_short_flag_set(arg, short) {
            if arg == "--files" {
                needs_pattern = false;
            }
            continue;
        }
        let (flag, value) = match arg.split_once('=') {
            Some((key, v)) if key.starts_with("--") || (!rg && key != "-f") => (key, v),
            Some(_) => return false,
            None => {
                let Some(v) = words.next() else {
                    return false;
                };
                (arg, v)
            }
        };
        match flag {
            "-e" | "--regexp" => needs_pattern = false,
            "-f" | "--file" => {
                if !is_safe_workspace_path(value, root) {
                    return false;
                }
                needs_pattern = false;
            }
            "--ignore-file" if rg => {
                if !is_safe_workspace_path(value, root) {
                    return false;
                }
            }
            "-g" | "--glob" if rg => {
                if !source_glob(value) {
                    return false;
                }
            }
            _ if (in_list(flag, values)
                || in_list(
                    flag,
                    "-m --max-count -A -B -C --after-context --before-context --context --color",
                ))
                && !has_glob(value) => {}
            _ => return false,
        }
    }
    paths
        .into_iter()
        .skip(usize::from(needs_pattern))
        .all(|p| is_safe_workspace_path(p, root))
}

fn is_short_flag_set(a: &str, allowed: &str) -> bool {
    a.starts_with('-')
        && !a.starts_with("--")
        && a.len() > 1
        && a[1..].chars().all(|c| allowed.contains(c))
}

fn is_sensitive_component(comp: &str) -> bool {
    let lower = comp.to_ascii_lowercase();
    in_list(
        &lower,
        ".env .ssh .aws .gnupg .nunchiro .claude .codex .netrc .npmrc .pypirc \
        .git-credentials .docker .kube .git keychain secrets credentials id_rsa id_ed25519 id_ecdsa id_dsa",
    ) || [
        ".env.",
        "id_rsa.",
        "id_ed25519.",
        "id_ecdsa.",
        "id_dsa.",
        "credentials.",
        "secrets.",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
        || [".env", ".pem", ".key", ".p12", ".pfx"]
            .iter()
            .any(|ext| lower.ends_with(ext))
        || (lower.starts_with('.') && has_glob(&lower))
}

fn sensitive_path(path: &str) -> bool {
    let mut gh = false;
    for component in path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != ".")
    {
        if component == ".."
            || is_sensitive_component(component)
            || (gh && component.eq_ignore_ascii_case("hosts.yml"))
        {
            return true;
        }
        gh = component.eq_ignore_ascii_case("gh");
    }
    false
}

fn is_safe_workspace_path(raw: &str, root: &Path) -> bool {
    if raw.trim().is_empty()
        || raw.trim() != raw
        || has_glob(raw)
        || raw.contains('\0')
        || raw.starts_with('~')
    {
        return false;
    }
    if raw == "/dev/null" {
        return true;
    }
    if sensitive_path(raw) || raw.contains("://") {
        return false;
    }
    let Ok(canon_root) = root.canonicalize() else {
        return false;
    };
    let candidate = canon_root.join(raw);
    // A path may not exist yet. Check its nearest existing ancestor and
    // inspect the resolved components too, including local symlink targets.
    for path in candidate.ancestors() {
        match path.canonicalize() {
            Ok(canon) => {
                return canon
                    .strip_prefix(&canon_root)
                    .ok()
                    .and_then(Path::to_str)
                    .is_some_and(|p| !sensitive_path(p));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => (),
            Err(_) => return false,
        }
    }
    false
}
