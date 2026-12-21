//! Strict, fail-closed classifier for read-only local workspace inspection asks on non-Home ACP seats.
//!
//! When a non-Home coding seat has project `permission_answers: true` and effective ceiling >= Auto,
//! untainted writable seats use full local auto-allow. When the seat is tainted by outside content
//! (or is `--read-only`), this classifier allows ONLY strictly read-only, non-mutating, non-code-executing
//! local workspace inspection (`git` read subcommands, `rg`, `grep`, `ls`, `wc`, `head`, `tail`, `cat`,
//! `stat`, `file`, `pwd`, `dirname`, `basename`, `sort`, `uniq`, `cut`, `tr`, or `read`/`search` tool calls
//! with workspace-contained non-sensitive paths). All writes, mutations, code execution, redirects, secret
//! reads, outside-workspace paths, outward actions, elicitations, `terminal/create`, `switch_mode`, and
//! Home seats fail closed to owner cards.
use super::{
    Acp, auto_allow_option_with, extract_raw_commands, home_hands, is_outward_permission_with,
    is_truncated,
};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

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
    if has_non_empty_env(&call["rawInput"], 8) || has_unsafe_tool_name(call) {
        return None;
    }
    let option_id = options
        .iter()
        .find(|o| o["kind"] == "allow_once")
        .and_then(|o| o["optionId"].as_str())
        .filter(|id| !id.is_empty())?;
    is_readonly_local_call(call, kind, root).then_some(option_id)
}

fn has_non_empty_env(v: &Value, depth: usize) -> bool {
    if depth == 0 {
        return true;
    }
    match v {
        Value::Object(map) => {
            if let Some(env) = map.get("env") {
                let non_empty = match env {
                    Value::Null => false,
                    Value::Array(a) => !a.is_empty(),
                    Value::Object(o) => !o.is_empty(),
                    _ => true,
                };
                if non_empty {
                    return true;
                }
            }
            map.values().any(|c| has_non_empty_env(c, depth - 1))
        }
        Value::Array(arr) => arr.iter().any(|c| has_non_empty_env(c, depth - 1)),
        _ => false,
    }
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
    let raw = &call["rawInput"];
    let title = call["title"].as_str().unwrap_or_default();
    let (cmds, bad_shape) = extract_raw_commands(raw);
    if bad_shape || !validate_locations(&call["locations"], root) {
        return false;
    }
    if cmds.is_empty() {
        if !matches!(kind, Some("read" | "search")) {
            return false;
        }
        if !matches!(raw, Value::Null | Value::Object(_)) {
            return false;
        }
        if title_has_sensitive_path(title, root) {
            return false;
        }
        return validate_raw_paths(raw, root, 4);
    }
    if matches!(
        kind,
        Some("edit" | "delete" | "move" | "fetch" | "switch_mode")
    ) {
        return false;
    }
    if !validate_raw_cwd(raw, root, 4) {
        return false;
    }
    if is_command_shaped_title(title) {
        if !is_readonly_shell_command(title, root) {
            return false;
        }
    } else if title_has_sensitive_path(title, root) {
        return false;
    }
    cmds.iter().all(|cmd| is_readonly_shell_command(cmd, root))
}

fn validate_locations(locs: &Value, root: &Path) -> bool {
    match locs {
        Value::Null => true,
        Value::Array(arr) => arr.iter().all(|loc| match loc.get("path") {
            None | Some(Value::Null) => true,
            Some(Value::String(p)) => is_safe_workspace_path(p, root),
            Some(_) => false,
        }),
        _ => false,
    }
}

fn is_cwd_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "cwd" | "workdir" | "working_dir" | "working_directory" | "workingdirectory"
    )
}

fn validate_raw_cwd(v: &Value, root: &Path, depth: usize) -> bool {
    if depth == 0 {
        return false;
    }
    match v {
        Value::Object(map) => map.iter().all(|(k, val)| {
            if is_cwd_key(k) {
                match val {
                    Value::Null => true,
                    Value::String(s) => is_safe_workspace_path(s, root),
                    _ => false,
                }
            } else if val.is_object() || val.is_array() {
                validate_raw_cwd(val, root, depth - 1)
            } else {
                true
            }
        }),
        Value::Array(arr) => arr
            .iter()
            .all(|item| validate_raw_cwd(item, root, depth - 1)),
        _ => true,
    }
}

fn is_path_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "path"
            | "paths"
            | "file"
            | "files"
            | "filepath"
            | "file_path"
            | "dir"
            | "dirs"
            | "directory"
            | "folder"
            | "cwd"
            | "root"
            | "target"
            | "source"
            | "src"
            | "dest"
            | "uri"
            | "url"
            | "searchpath"
            | "search_path"
            | "searchdirectory"
            | "search_directory"
            | "absolutepath"
            | "absolute_path"
            | "relativepath"
            | "relative_path"
            | "targetfile"
            | "target_file"
            | "targetdir"
            | "target_dir"
            | "workingdirectory"
            | "working_directory"
            | "workdir"
    ) || lower.ends_with("_path")
        || lower.ends_with("_dir")
        || lower.ends_with("_file")
}

fn validate_path_value(val: &Value, root: &Path) -> bool {
    match val {
        Value::Null => true,
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return false;
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                return false;
            }
            let path = trimmed.strip_prefix("file://").unwrap_or(trimmed);
            is_safe_workspace_path(path, root)
        }
        Value::Array(arr) => arr.iter().all(|item| match item {
            Value::String(_) => validate_path_value(item, root),
            _ => false,
        }),
        _ => false,
    }
}

fn validate_raw_paths(v: &Value, root: &Path, depth: usize) -> bool {
    if depth == 0 {
        return false;
    }
    match v {
        Value::Null => true,
        Value::Object(map) => map.iter().all(|(k, val)| {
            if is_path_key(k) {
                validate_path_value(val, root)
            } else if val.is_object() || val.is_array() {
                validate_raw_paths(val, root, depth - 1)
            } else {
                true
            }
        }),
        Value::Array(arr) => arr
            .iter()
            .all(|item| validate_raw_paths(item, root, depth - 1)),
        _ => true,
    }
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
        if clean
            .split(['/', '\\'])
            .any(|c| c == ".." || is_sensitive_component(c))
        {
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
    let base = first.rsplit('/').next().unwrap_or(first);
    matches!(
        base,
        "git"
            | "rg"
            | "grep"
            | "egrep"
            | "fgrep"
            | "ls"
            | "wc"
            | "head"
            | "tail"
            | "cat"
            | "stat"
            | "file"
            | "pwd"
            | "dirname"
            | "basename"
            | "sort"
            | "uniq"
            | "cut"
            | "tr"
            | "sh"
            | "bash"
            | "zsh"
            | "env"
            | "xargs"
            | "eval"
            | "exec"
            | "sudo"
            | "find"
            | "sed"
            | "awk"
            | "python"
            | "python3"
            | "node"
            | "pnpm"
            | "npm"
            | "cargo"
            | "rm"
            | "mv"
            | "cp"
            | "touch"
            | "mkdir"
            | "chmod"
            | "chown"
            | "curl"
            | "wget"
            | "gh"
            | "tee"
    )
}

pub(crate) fn is_readonly_shell_command(cmd: &str, root: &Path) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_READONLY_CMD_BYTES {
        return false;
    }
    let cleaned = crate::team::strip_safe_stderr_dup(trimmed);
    let Some((statements, _)) = crate::outward::tokenize_statements(&cleaned) else {
        return false;
    };
    if statements
        .iter()
        .any(|stmt| stmt.len() > 1 && stmt.iter().any(Vec::is_empty))
    {
        return false;
    }
    let mut count = 0usize;
    for seg in statements.iter().flatten() {
        if seg.is_empty() {
            continue;
        }
        count += 1;
        if !is_readonly_segment(seg, root) {
            return false;
        }
    }
    count > 0
}

fn allowed_program_name(head: &str) -> Option<&str> {
    if head.is_empty() || head.contains(['*', '?', '[']) {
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
    let Some(head) = words.first() else {
        return false;
    };
    if head == "!"
        || crate::outward::is_env_assignment(head)
        || crate::outward::SHELL_RESERVED.contains(&head.as_str())
    {
        return false;
    }
    let Some(prog) = allowed_program_name(head) else {
        return false;
    };
    let args = &words[1..];
    match prog {
        "git" => is_readonly_git(args, root),
        "rg" => is_readonly_rg(args, root),
        "grep" | "egrep" | "fgrep" => is_readonly_grep(args, root),
        "ls" => is_readonly_ls(args, root),
        "wc" => is_readonly_wc(args, root),
        "head" => is_readonly_head_tail(args, root, false),
        "tail" => is_readonly_head_tail(args, root, true),
        "cat" => is_readonly_cat(args, root),
        "stat" => is_readonly_stat(args, root),
        "file" => is_readonly_file(args, root),
        "pwd" => args.iter().all(|a| matches!(a.as_str(), "-L" | "-P")),
        "dirname" | "basename" => is_readonly_path_name(args, root),
        "sort" => is_readonly_sort(args, root),
        "uniq" => is_readonly_uniq(args, root),
        "cut" => is_readonly_cut(args, root),
        "tr" => is_readonly_tr(args),
        _ => false,
    }
}

fn is_readonly_git(args: &[String], root: &Path) -> bool {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-C" {
            let Some(dir) = args.get(i + 1) else {
                return false;
            };
            if dir.starts_with('-') || !is_safe_workspace_path(dir, root) {
                return false;
            }
            i += 2;
            continue;
        }
        if matches!(
            a,
            "--no-pager" | "-P" | "--no-optional-locks" | "--literal-pathspecs" | "--no-advice"
        ) {
            i += 1;
            continue;
        }
        if a.starts_with('-') {
            return false;
        }
        break;
    }
    let Some(sub) = args.get(i).map(String::as_str) else {
        return false;
    };
    let rest = &args[i + 1..];
    if !git_args_safe_paths(rest, root) {
        return false;
    }
    match sub {
        "status" | "log" | "diff" | "show" | "rev-parse" | "ls-files" | "ls-tree"
        | "merge-base" | "describe" | "shortlog" | "rev-list" | "diff-tree" | "name-rev" => {
            git_read_sub_flags_ok(rest)
        }
        "cat-file" => {
            git_read_sub_flags_ok(rest)
                && !rest
                    .iter()
                    .any(|a| matches!(a.as_str(), "--textconv" | "--filters"))
        }
        "branch" => is_readonly_git_branch(rest),
        "remote" => is_readonly_git_remote(rest),
        "tag" => is_readonly_git_tag(rest),
        _ => false,
    }
}

fn git_read_sub_flags_ok(args: &[String]) -> bool {
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if after_dd {
            continue;
        }
        if a == "--output"
            || a.starts_with("--output=")
            || a == "--ext-diff"
            || a == "--exec"
            || a.starts_with("--exec=")
            || a == "-x"
        {
            return false;
        }
    }
    true
}

fn git_args_safe_paths(args: &[String], root: &Path) -> bool {
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if after_dd {
            if !is_safe_workspace_path(a, root) {
                return false;
            }
            continue;
        }
        if a.starts_with('-') {
            continue;
        }
        if let Some((_, rhs)) = a.split_once(':')
            && !rhs.is_empty()
            && !is_safe_workspace_path(rhs, root)
        {
            return false;
        }
        if a.starts_with(['/', '~']) && !is_safe_workspace_path(a, root) {
            return false;
        }
        if a.split(['/', '\\'])
            .any(|c| c == ".." || is_sensitive_component(c))
        {
            return false;
        }
    }
    true
}

fn is_readonly_git_branch(args: &[String]) -> bool {
    let (mut i, mut list_mode, mut positionals) = (0, false, 0usize);
    while i < args.len() {
        let a = args[i].as_str();
        if matches!(a, "-l" | "--list") {
            list_mode = true;
            i += 1;
            continue;
        }
        if matches!(
            a,
            "-a" | "--all"
                | "-r"
                | "--remotes"
                | "-v"
                | "-vv"
                | "--verbose"
                | "--show-current"
                | "--no-color"
                | "--color"
                | "--no-column"
                | "--column"
                | "-q"
                | "--quiet"
                | "--abbrev"
        ) || a.starts_with("--sort=")
            || a.starts_with("--format=")
            || a.starts_with("--color=")
            || a.starts_with("--abbrev=")
            || a.starts_with("--contains=")
            || a.starts_with("--no-contains=")
            || a.starts_with("--merged=")
            || a.starts_with("--no-merged=")
            || a.starts_with("--points-at=")
        {
            i += 1;
            continue;
        }
        if matches!(
            a,
            "--contains"
                | "--no-contains"
                | "--merged"
                | "--no-merged"
                | "--points-at"
                | "--sort"
                | "--format"
        ) {
            if args.get(i + 1).is_none() {
                return false;
            }
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            return false;
        }
        positionals += 1;
        i += 1;
    }
    positionals == 0 || list_mode
}

fn is_readonly_git_remote(args: &[String]) -> bool {
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] | ["-v"] | ["--verbose"] => true,
        ["get-url", rest @ ..] => {
            let mut names = 0usize;
            for a in rest {
                if matches!(*a, "--push" | "--all") {
                    continue;
                }
                if a.starts_with('-') {
                    return false;
                }
                names += 1;
            }
            names == 1
        }
        _ => false,
    }
}

fn is_readonly_git_tag(args: &[String]) -> bool {
    let (mut i, mut list_mode, mut positionals) = (0, false, 0usize);
    while i < args.len() {
        let a = args[i].as_str();
        if matches!(a, "-l" | "--list") {
            list_mode = true;
            i += 1;
            continue;
        }
        if matches!(a, "-n" | "--no-color" | "--color")
            || a.starts_with("-n")
            || a.starts_with("--sort=")
            || a.starts_with("--format=")
            || a.starts_with("--color=")
            || a.starts_with("--contains=")
            || a.starts_with("--no-contains=")
            || a.starts_with("--merged=")
            || a.starts_with("--no-merged=")
            || a.starts_with("--points-at=")
        {
            i += 1;
            continue;
        }
        if matches!(
            a,
            "--contains"
                | "--no-contains"
                | "--merged"
                | "--no-merged"
                | "--points-at"
                | "--sort"
                | "--format"
        ) {
            if args.get(i + 1).is_none() {
                return false;
            }
            i += 2;
            continue;
        }
        if a.starts_with('-') {
            return false;
        }
        positionals += 1;
        i += 1;
    }
    positionals == 0 || list_mode
}

const RG_VALUE_FLAGS: &[&str] = &[
    "-A",
    "-B",
    "-C",
    "-e",
    "-g",
    "-t",
    "-T",
    "-m",
    "-j",
    "-M",
    "-d",
    "-E",
    "--after-context",
    "--before-context",
    "--context",
    "--regexp",
    "--glob",
    "--iglob",
    "--type",
    "--type-not",
    "--max-count",
    "--max-depth",
    "--max-columns",
    "--threads",
    "--encoding",
    "--color",
    "--colors",
    "--engine",
    "--sort",
    "--sortr",
    "--replace",
    "--field-context-separator",
    "--field-match-separator",
    "--context-separator",
    "--path-separator",
];

const RG_BOOL_FLAGS: &[&str] = &[
    "--line-number",
    "--no-line-number",
    "--with-filename",
    "--no-filename",
    "--heading",
    "--no-heading",
    "--files",
    "--files-with-matches",
    "--files-without-match",
    "--count",
    "--count-matches",
    "--smart-case",
    "--ignore-case",
    "--case-sensitive",
    "--fixed-strings",
    "--word-regexp",
    "--line-regexp",
    "--invert-match",
    "--only-matching",
    "--hidden",
    "--no-ignore",
    "--multiline",
    "--multiline-dotall",
    "--pcre2",
    "--json",
    "--vimgrep",
    "--quiet",
    "--stats",
    "--text",
    "--null",
    "--follow",
    "--no-messages",
];

fn is_rg_short_bools(s: &str) -> bool {
    s.starts_with('-')
        && !s.starts_with("--")
        && s.len() > 1
        && s[1..].chars().all(|c| {
            matches!(
                c,
                'i' | 's'
                    | 'S'
                    | 'F'
                    | 'w'
                    | 'x'
                    | 'v'
                    | 'o'
                    | 'l'
                    | 'c'
                    | 'n'
                    | 'N'
                    | 'H'
                    | 'I'
                    | 'L'
                    | 'U'
                    | 'P'
                    | 'u'
                    | 'a'
                    | 'q'
                    | '0'
                    | 'b'
            )
        })
}

fn is_readonly_rg(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd, mut has_pattern_flag, mut files_only) = (0, false, false, false);
    let mut positionals: Vec<&str> = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if a == "--pre"
                || a.starts_with("--pre=")
                || a == "--pre-glob"
                || a.starts_with("--pre-glob=")
            {
                return false;
            }
            if matches!(a, "-f" | "--file" | "--ignore-file") {
                let Some(p) = args.get(i + 1) else {
                    return false;
                };
                if !is_safe_workspace_path(p, root) {
                    return false;
                }
                if a != "--ignore-file" {
                    has_pattern_flag = true;
                }
                i += 2;
                continue;
            }
            if let Some(p) = a
                .strip_prefix("--file=")
                .or_else(|| a.strip_prefix("--ignore-file="))
            {
                if !is_safe_workspace_path(p, root) {
                    return false;
                }
                if a.starts_with("--file=") {
                    has_pattern_flag = true;
                }
                i += 1;
                continue;
            }
            if RG_VALUE_FLAGS.contains(&a) {
                if args.get(i + 1).is_none() {
                    return false;
                }
                if matches!(a, "-e" | "--regexp") {
                    has_pattern_flag = true;
                }
                i += 2;
                continue;
            }
            if let Some((flag, _)) = a.split_once('=')
                && RG_VALUE_FLAGS.contains(&flag)
            {
                if flag == "--regexp" {
                    has_pattern_flag = true;
                }
                i += 1;
                continue;
            }
            if RG_BOOL_FLAGS.contains(&a) || is_rg_short_bools(a) {
                if a == "--files" {
                    files_only = true;
                }
                i += 1;
                continue;
            }
            return false;
        }
        positionals.push(a);
        i += 1;
    }
    let path_start = if has_pattern_flag || files_only { 0 } else { 1 };
    positionals
        .get(path_start..)
        .unwrap_or_default()
        .iter()
        .all(|p| is_safe_workspace_path(p, root))
}

const GREP_VALUE_FLAGS: &[&str] = &[
    "-e",
    "--regexp",
    "-m",
    "--max-count",
    "-A",
    "--after-context",
    "-B",
    "--before-context",
    "-C",
    "--context",
    "--include",
    "--exclude",
    "--exclude-dir",
    "--color",
    "--colour",
    "--binary-files",
    "-D",
    "--devices",
    "-d",
    "--directories",
];

const GREP_BOOL_FLAGS: &[&str] = &[
    "--extended-regexp",
    "--fixed-strings",
    "--basic-regexp",
    "--ignore-case",
    "--invert-match",
    "--word-regexp",
    "--line-regexp",
    "--count",
    "--files-with-matches",
    "--files-without-match",
    "--line-number",
    "--with-filename",
    "--no-filename",
    "--only-matching",
    "--quiet",
    "--silent",
    "--no-messages",
    "--recursive",
    "--text",
    "--null",
];

fn is_grep_short_bools(s: &str) -> bool {
    s.starts_with('-')
        && !s.starts_with("--")
        && s.len() > 1
        && s[1..].chars().all(|c| {
            matches!(
                c,
                'E' | 'F'
                    | 'G'
                    | 'P'
                    | 'i'
                    | 'v'
                    | 'w'
                    | 'x'
                    | 'c'
                    | 'l'
                    | 'L'
                    | 'n'
                    | 'H'
                    | 'h'
                    | 'o'
                    | 'q'
                    | 's'
                    | 'r'
                    | 'R'
                    | 'a'
                    | 'I'
                    | 'b'
                    | 'Z'
            )
        })
}

fn is_readonly_grep(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd, mut has_pattern_flag) = (0, false, false);
    let mut positionals: Vec<&str> = Vec::new();
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if matches!(a, "-f" | "--file") {
                let Some(p) = args.get(i + 1) else {
                    return false;
                };
                if !is_safe_workspace_path(p, root) {
                    return false;
                }
                has_pattern_flag = true;
                i += 2;
                continue;
            }
            if let Some(p) = a.strip_prefix("--file=") {
                if !is_safe_workspace_path(p, root) {
                    return false;
                }
                has_pattern_flag = true;
                i += 1;
                continue;
            }
            if GREP_VALUE_FLAGS.contains(&a) {
                if args.get(i + 1).is_none() {
                    return false;
                }
                if matches!(a, "-e" | "--regexp") {
                    has_pattern_flag = true;
                }
                i += 2;
                continue;
            }
            if let Some((flag, _)) = a.split_once('=')
                && GREP_VALUE_FLAGS.contains(&flag)
            {
                if flag == "--regexp" {
                    has_pattern_flag = true;
                }
                i += 1;
                continue;
            }
            if GREP_BOOL_FLAGS.contains(&a) || is_grep_short_bools(a) {
                i += 1;
                continue;
            }
            return false;
        }
        positionals.push(a);
        i += 1;
    }
    let path_start = if has_pattern_flag { 0 } else { 1 };
    positionals
        .get(path_start..)
        .unwrap_or_default()
        .iter()
        .all(|p| is_safe_workspace_path(p, root))
}

fn is_short_flag_set(a: &str, allowed: &str) -> bool {
    a.starts_with('-')
        && !a.starts_with("--")
        && a.len() > 1
        && a[1..].chars().all(|c| allowed.contains(c))
}

fn is_readonly_ls(args: &[String], root: &Path) -> bool {
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            let ok = matches!(
                a.as_str(),
                "--all"
                    | "--almost-all"
                    | "--human-readable"
                    | "--recursive"
                    | "--reverse"
                    | "--directory"
                    | "--color"
            ) || a.starts_with("--color=")
                || is_short_flag_set(a, "laA1hRtrSdFGpsin");
            if !ok {
                return false;
            }
            continue;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
    }
    true
}

fn is_readonly_wc(args: &[String], root: &Path) -> bool {
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            let ok = matches!(
                a.as_str(),
                "--lines" | "--words" | "--bytes" | "--chars" | "--max-line-length"
            ) || is_short_flag_set(a, "lwcmL");
            if !ok {
                return false;
            }
            continue;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
    }
    true
}

fn is_count_arg(s: &str) -> bool {
    let body = s.strip_prefix('+').unwrap_or(s);
    !body.is_empty() && body.chars().all(|c| c.is_ascii_digit())
}

fn is_readonly_head_tail(args: &[String], root: &Path, is_tail: bool) -> bool {
    let (mut i, mut after_dd) = (0, false);
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if is_tail
                && (matches!(a, "-f" | "-F" | "--follow" | "--retry") || a.starts_with("--follow="))
            {
                return false;
            }
            if matches!(a, "-n" | "-c" | "--lines" | "--bytes") {
                let Some(n) = args.get(i + 1) else {
                    return false;
                };
                if !is_count_arg(n) {
                    return false;
                }
                i += 2;
                continue;
            }
            let attached = a
                .strip_prefix("--lines=")
                .or_else(|| a.strip_prefix("--bytes="))
                .or_else(|| a.strip_prefix("-n"))
                .or_else(|| a.strip_prefix("-c"))
                .or_else(|| a.strip_prefix('-'));
            if attached.is_some_and(is_count_arg)
                || matches!(a, "-q" | "-v" | "--quiet" | "--verbose")
                || (is_tail && a == "-r")
            {
                i += 1;
                continue;
            }
            return false;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
        i += 1;
    }
    true
}

fn is_readonly_cat(args: &[String], root: &Path) -> bool {
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if a == "-" {
                continue;
            }
            let ok = matches!(
                a.as_str(),
                "--number"
                    | "--number-nonblank"
                    | "--squeeze-blank"
                    | "--show-ends"
                    | "--show-tabs"
            ) || is_short_flag_set(a, "nbsetvuETA");
            if !ok {
                return false;
            }
            continue;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
    }
    true
}

fn is_readonly_stat(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd) = (0, false);
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if matches!(a, "-f" | "-c" | "--format" | "--printf") {
                if args.get(i + 1).is_none() {
                    return false;
                }
                i += 2;
                continue;
            }
            if a.starts_with("--format=")
                || a.starts_with("--printf=")
                || matches!(a, "--terse" | "--dereference")
                || is_short_flag_set(a, "tLxsr")
            {
                i += 1;
                continue;
            }
            return false;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
        i += 1;
    }
    true
}

fn is_readonly_file(args: &[String], root: &Path) -> bool {
    let mut after_dd = false;
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            let ok = matches!(
                a.as_str(),
                "--brief" | "--mime" | "--mime-type" | "--mime-encoding" | "--dereference"
            ) || is_short_flag_set(a, "biILhs");
            if !ok {
                return false;
            }
            continue;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
    }
    true
}

fn is_readonly_path_name(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd) = (0, false);
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if a == "-s" {
                if args.get(i + 1).is_none() {
                    return false;
                }
                i += 2;
                continue;
            }
            if is_short_flag_set(a, "az") {
                i += 1;
                continue;
            }
            return false;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
        i += 1;
    }
    true
}

fn is_readonly_sort(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd) = (0, false);
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if matches!(a, "-k" | "-t" | "--key" | "--field-separator") {
                if args.get(i + 1).is_none() {
                    return false;
                }
                i += 2;
                continue;
            }
            if a.starts_with("--key=")
                || a.starts_with("--field-separator=")
                || matches!(
                    a,
                    "--reverse"
                        | "--numeric-sort"
                        | "--version-sort"
                        | "--unique"
                        | "--ignore-case"
                        | "--stable"
                        | "--check"
                )
                || is_short_flag_set(a, "rnghVufbdiscC")
            {
                i += 1;
                continue;
            }
            return false;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
        i += 1;
    }
    true
}

fn is_readonly_uniq(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd, mut positionals) = (0, false, 0usize);
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if matches!(a, "-f" | "-s" | "-w") {
                if args.get(i + 1).is_none() {
                    return false;
                }
                i += 2;
                continue;
            }
            if matches!(a, "--count" | "--repeated" | "--unique" | "--ignore-case")
                || is_short_flag_set(a, "cdDui")
            {
                i += 1;
                continue;
            }
            return false;
        }
        // `uniq INPUT OUTPUT` writes to a second positional argument; allow at most one (input).
        positionals += 1;
        if positionals > 1 || !is_safe_workspace_path(a, root) {
            return false;
        }
        i += 1;
    }
    true
}

fn is_readonly_cut(args: &[String], root: &Path) -> bool {
    let (mut i, mut after_dd) = (0, false);
    while i < args.len() {
        let a = args[i].as_str();
        if !after_dd && a == "--" {
            after_dd = true;
            i += 1;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            if matches!(
                a,
                "-d" | "-f"
                    | "-c"
                    | "-b"
                    | "--delimiter"
                    | "--fields"
                    | "--characters"
                    | "--bytes"
                    | "--output-delimiter"
            ) {
                if args.get(i + 1).is_none() {
                    return false;
                }
                i += 2;
                continue;
            }
            if a.starts_with("--delimiter=")
                || a.starts_with("--fields=")
                || a.starts_with("--characters=")
                || a.starts_with("--bytes=")
                || a.starts_with("--output-delimiter=")
                || (a.len() > 2 && matches!(&a[..2], "-d" | "-f" | "-c" | "-b"))
                || matches!(a, "--only-delimited" | "--complement")
                || is_short_flag_set(a, "sn")
            {
                i += 1;
                continue;
            }
            return false;
        }
        if !is_safe_workspace_path(a, root) {
            return false;
        }
        i += 1;
    }
    true
}

fn is_readonly_tr(args: &[String]) -> bool {
    let (mut after_dd, mut positionals) = (false, 0usize);
    for a in args {
        if !after_dd && a == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && a.starts_with('-') {
            let ok = matches!(
                a.as_str(),
                "--complement" | "--delete" | "--squeeze-repeats"
            ) || is_short_flag_set(a, "cCdsu");
            if !ok {
                return false;
            }
            continue;
        }
        positionals += 1;
    }
    (1..=2).contains(&positionals)
}

fn is_sensitive_component(comp: &str) -> bool {
    let lower = comp.to_ascii_lowercase();
    if lower.starts_with('.') && lower.contains(['*', '?', '[']) {
        return true;
    }
    matches!(
        lower.as_str(),
        ".env"
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".nunchiro"
            | ".claude"
            | ".codex"
            | ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".git-credentials"
            | ".docker"
            | ".kube"
            | ".git"
            | "keychain"
            | "secrets"
            | "credentials"
            | "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
    ) || lower.starts_with(".env.")
        || lower.ends_with(".env")
        || lower.starts_with("id_rsa.")
        || lower.starts_with("id_ed25519.")
        || lower.starts_with("id_ecdsa.")
        || lower.starts_with("id_dsa.")
        || lower.starts_with("credentials.")
        || lower.starts_with("secrets.")
}

pub(crate) fn is_safe_workspace_path(raw: &str, root: &Path) -> bool {
    if raw.is_empty() || raw.contains('\0') || raw.starts_with('~') {
        return false;
    }
    if raw == "/dev/null" {
        return true;
    }
    if raw
        .split(['/', '\\'])
        .any(|c| c == ".." || is_sensitive_component(c))
    {
        return false;
    }
    let path = Path::new(raw);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return false;
    };
    let candidate: PathBuf = if path.is_absolute() {
        path.to_path_buf()
    } else {
        canon_root.join(path)
    };
    let mut probe: Option<&Path> = Some(candidate.as_path());
    while let Some(cur) = probe {
        if let Ok(canon) = std::fs::canonicalize(cur) {
            return canon.starts_with(&canon_root);
        }
        probe = cur.parent();
    }
    false
}
