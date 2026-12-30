//! What an ACP seat's own tool calls and asks read from outside: the core marks the seat (`team::mark_outside`) as
//! they arrive, so its permission answers stop at once (`sessions::refresh::acp_answers_permissions`).
use super::{Acp, CMD_KEYS, TOO_LONG, is_truncated};
use crate::api::Session;
use crate::outward::{
    is_env_assignment, publishes, publishes_apart, publishes_beside, publishes_in_home,
};
use serde_json::{Map, Value, json};

/// Paths an ACP agent's file capabilities may never touch: Nunchiro's home and agent config folders.
pub(super) fn denied_paths(
    home: &std::path::Path,
    user: Option<&std::path::Path>,
) -> Vec<std::path::PathBuf> {
    let mut denied = vec![home.to_path_buf()];
    if let Some(user) = user {
        denied.extend([
            user.join(".claude"),
            user.join(".codex"),
            user.join(".nunchiro"),
        ]);
    }
    denied.extend(
        ["CLAUDE_CONFIG_DIR", "CODEX_HOME"]
            .iter()
            .filter_map(|v| std::env::var_os(v).map(std::path::PathBuf::from)),
    );
    denied
        .into_iter()
        .flat_map(|d| std::fs::canonicalize(&d).into_iter().chain([d]))
        .collect()
}

impl Acp {
    /// Why a request goes back to the agent and is no card: it is cut, or its stopped `terminal/create` is not one plain
    /// command and the turn has a return left. A Home seat's stopped command is always a card.
    pub(super) fn no_card(&mut self, cut: bool, terminal: Option<&Value>) -> Option<&'static str> {
        if cut {
            return Some(TOO_LONG);
        }
        let (_, plain) = crate::outward::acp_kind(terminal?, self.home_lock)?;
        let back = !plain && !self.home_lock && self.returns.one_more(self.prompt_id);
        back.then_some(crate::outward::GOES_BACK)
    }
    /// What a tool call's update tells about outside content: a read is marked at once; a call that completes without
    /// ever showing it read nothing from outside (an unknown kind, a cut or unreadable input) marks another tool's results.
    pub(super) fn note_outside(&mut self, session: &str, u: &Value) {
        let id = u["toolCallId"].as_str();
        let truncated = is_truncated(u);
        let explicit_kind = u["kind"].as_str();
        if let (Some(id), Some(kind), false) = (id, explicit_kind, truncated) {
            self.tool_kinds.insert(id.into(), kind.into());
        }
        let remembered = id.and_then(|id| self.tool_kinds.get(id).map(String::as_str));
        let (found, local) = call_reads(u, truncated, self.home_lock, remembered);
        if let Some(source) = found {
            self.mark(session, source);
        }
        if let (true, Some(id)) = (local, id) {
            self.local.insert(id.into());
        }
        let done = id.is_none_or(|_| matches!(u["status"].as_str(), Some("completed" | "failed")));
        if done {
            if let Some(id) = id {
                self.tool_kinds.remove(id);
            }
            if !id.is_some_and(|id| self.local.remove(id)) && !local {
                self.mark(session, crate::team::Source::Tool);
            }
        }
    }
    /// What a request of the agent would read from outside, as far as it shows it.
    pub(super) fn ask_reads(&self, method: &str, params: &Value) -> Option<crate::team::Source> {
        let call = &params["toolCall"];
        match method {
            "terminal/create" => terminal_reads(params, self.home_lock),
            "session/request_permission" => {
                let cut = super::is_truncated(params) || super::is_truncated(call);
                call_reads(call, cut, self.home_lock, self.kind_of(call)).0
            }
            _ => None,
        }
    }
    pub(super) fn mark(&self, session: &str, source: crate::team::Source) {
        if let Err(error) = crate::team::mark_outside(&self.home, session, source) {
            eprintln!("acp outside mark of {session} failed: {error}");
        }
    }
}

/// A seat and the runs it continues (a resume or an Undo gives a seat a new row): where its outside marks are read.
pub(crate) fn runs_of(meta: &Session) -> Vec<String> {
    std::iter::once(meta.id.clone())
        .chain(meta.resumed_from.iter().cloned())
        .collect()
}

fn has_non_empty_env(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Array(arr)) => !arr.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

/// What an ACP `terminal/create` request reads from outside, scanned directly from its structured `command`, `args`,
/// and `env` fields rather than a flattened display card. Any non-empty `env` disables the non-Home git exception.
pub(super) fn terminal_reads(params: &Value, home_lock: bool) -> Option<crate::team::Source> {
    use crate::team::{Source, outside_of_argv, outside_of_with};
    let Some(command) = params["command"].as_str() else {
        return Some(Source::Web);
    };
    let mut argv = vec![command.to_string()];
    match params.get("args") {
        None | Some(Value::Null) => {}
        Some(Value::Array(arr)) => {
            for item in arr {
                let Some(s) = item.as_str() else {
                    return Some(Source::Web);
                };
                argv.push(s.to_string());
            }
        }
        Some(_) => return Some(Source::Web),
    }
    let effective_home_lock = home_lock || has_non_empty_env(params.get("env"));
    if argv.len() == 1 {
        outside_of_argv(&argv, effective_home_lock).max(outside_of_with(
            "Bash",
            &json!({"command": command}),
            effective_home_lock,
        ))
    } else {
        outside_of_argv(&argv, effective_home_lock)
    }
}

enum RawCommand {
    Shell(String),
    Argv(Vec<String>),
    /// A command that came as one list.
    List(Vec<String>),
    UnpairedArgs(Vec<String>),
}

fn parse_string_vec(arr: &[Value], bad_shape: &mut bool) -> Vec<String> {
    let mut parts = Vec::with_capacity(arr.len());
    for item in arr {
        match item.as_str() {
            Some(s) => parts.push(s.to_string()),
            None => {
                *bad_shape = true;
                parts.push(item.to_string());
            }
        }
    }
    parts
}

fn collect_raw_entries(
    v: &Value,
    depth: usize,
    out: &mut Vec<RawCommand>,
    bad_shape: &mut bool,
    has_env: &mut bool,
) {
    if depth == 0 {
        *bad_shape = true;
        return;
    }
    match v {
        Value::String(s) => out.push(RawCommand::Shell(s.clone())),
        Value::Array(arr) => {
            for item in arr {
                collect_raw_entries(item, depth - 1, out, bad_shape, has_env);
            }
        }
        Value::Object(map) => {
            if has_non_empty_env(map.get("env")) {
                *has_env = true;
            }
            let args_vec = match map.get("args") {
                None | Some(Value::Null) => None,
                Some(Value::Array(arr)) => Some(parse_string_vec(arr, bad_shape)),
                Some(other) => {
                    *bad_shape = true;
                    Some(vec![other.to_string()])
                }
            };
            let mut paired_args = false;
            for key in CMD_KEYS {
                let Some(val) = map.get(*key).filter(|v| !v.is_null()) else {
                    continue;
                };
                let takes_args = matches!(
                    *key,
                    "command" | "cmd" | "program" | "executable" | "script" | "argv"
                );
                match val {
                    Value::String(s) => {
                        if takes_args
                            && let Some(args) = args_vec.as_deref().filter(|a| !a.is_empty())
                        {
                            let mut argv = Vec::with_capacity(1 + args.len());
                            argv.push(s.clone());
                            argv.extend(args.iter().cloned());
                            out.push(RawCommand::Argv(argv));
                            paired_args = true;
                        } else {
                            out.push(RawCommand::Shell(s.clone()));
                        }
                    }
                    Value::Array(arr) => {
                        let mut argv = parse_string_vec(arr, bad_shape);
                        if takes_args
                            && let Some(args) = args_vec.as_deref().filter(|a| !a.is_empty())
                        {
                            argv.extend(args.iter().cloned());
                            paired_args = true;
                        }
                        if !argv.is_empty() {
                            out.push(RawCommand::List(argv));
                        }
                    }
                    other => {
                        *bad_shape = true;
                        out.push(RawCommand::Shell(other.to_string()));
                    }
                }
            }
            if !paired_args && let Some(args) = args_vec.filter(|a| !a.is_empty()) {
                out.push(RawCommand::UnpairedArgs(args));
            }
            for (k, child) in map {
                if k == "args" || k == "env" || CMD_KEYS.contains(&k.as_str()) {
                    continue;
                }
                if child.is_object() || child.is_array() {
                    collect_raw_entries(child, depth - 1, out, bad_shape, has_env);
                }
            }
        }
        _ => {}
    }
}

/// Keys that hold the arguments of the command beside them, as `args` does.
const ARGUMENT_KEYS: &[&str] = &[
    "arguments",
    "argument",
    "arg",
    "params",
    "parameters",
    "flags",
    "options",
    "cmdArgs",
    "cmd_args",
    "commandArgs",
    "command_args",
    "commandArguments",
    "command_arguments",
];

/// Programs that act by words of their own, and the shells. A list that no key calls arguments is a command only with
/// one of them in it.
const PROGRAMS: &[&str] = &[
    "gh",
    "hub",
    "glab",
    "curl",
    "open",
    "shortcuts",
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
];

/// A request with more lists of words than this asks: the reading of each one takes time.
const MAX_LISTS: usize = 64;

/// What a list in `rawInput` is, by the place where it stands.
#[derive(Clone, Copy)]
enum Place {
    /// Under a key that means arguments.
    Arguments,
    /// Under no key: the whole input, or a list in a list.
    Bare,
    /// Under any other key, such as paths or labels: never joined.
    Other,
}

/// Whether a list of words that the known keys do not cover makes an act. `front` holds the known keys beside it, and the
/// list is judged as if it stood under `args` there. Stops at the first one, and after `left` lists.
fn loose_list_asks(
    v: &Value,
    (front, place): (&Map<String, Value>, Place),
    depth: usize,
    left: &mut usize,
    home: bool,
) -> bool {
    // Too deep: the reading of the known keys stops the request.
    if depth == 0 {
        return false;
    }
    match v {
        Value::Array(arr) => {
            let texts = || arr.iter().filter_map(Value::as_str);
            let program = |word: &str| PROGRAMS.contains(&word.rsplit('/').next().unwrap_or(word));
            let joins = match place {
                Place::Arguments => texts().next().is_some(),
                Place::Bare => !front.is_empty() || texts().any(program),
                Place::Other => false,
            };
            let mut with = None;
            if joins {
                let before = front.get("args").and_then(Value::as_array);
                let mut args = before.cloned().unwrap_or_default();
                args.extend(texts().map(Value::from));
                let mut joined = front.clone();
                joined.insert("args".into(), Value::Array(args));
                let request = Value::Object(joined.clone());
                if *left == 0 || command_asks(&request, home) {
                    return true;
                }
                *left -= 1;
                with = Some(joined);
            }
            // A list in a list of paths or labels is no part of the command beside them.
            let none = Map::new();
            let (inner, with) = match place {
                Place::Arguments => (Place::Arguments, with.as_ref().unwrap_or(front)),
                Place::Bare => (Place::Bare, with.as_ref().unwrap_or(front)),
                Place::Other => (Place::Bare, &none),
            };
            arr.iter().any(|item| {
                let front = if item.is_object() { front } else { with };
                loose_list_asks(item, (front, inner), depth - 1, left, home)
            })
        }
        Value::Object(map) => {
            let known = |key: &str| key == "args" || CMD_KEYS.contains(&key);
            let own = map.iter().filter(|(key, v)| known(key) && !v.is_null());
            let own: Map<String, Value> = own.map(|(k, v)| (k.clone(), v.clone())).collect();
            let front = if own.is_empty() { front } else { &own };
            map.iter().any(|(key, child)| {
                let place = match ARGUMENT_KEYS.contains(&key.as_str()) {
                    true => Place::Arguments,
                    false => Place::Other,
                };
                !known(key) && loose_list_asks(child, (front, place), depth - 1, left, home)
            })
        }
        _ => false,
    }
}

/// Keys of `rawInput` that hold the variables of a command.
const ENV_KEYS: &[&str] = &["env", "environment", "envVars", "env_vars"];

/// Puts the variables of one `ENV_KEYS` value into `out`: a list of `{name, value}` or of `NAME=value`, a map, or one
/// text, which is kept whole under its first name. A list may also only name variables; those bring no value.
fn collect_variables(v: &Value, out: &mut Vec<(String, String)>) {
    let text = |v: &Value| match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match v {
        Value::String(s) => {
            let name = s.split_once('=').map_or("", |(name, _)| name);
            out.push((name.into(), s.clone()));
        }
        Value::Array(items) => {
            for item in items {
                if let Some((name, value)) = item.as_str().and_then(|s| s.split_once('=')) {
                    out.push((name.into(), value.into()));
                } else if let Some(name) = item.get("name") {
                    out.push((text(name), text(&item["value"])));
                } else if item.is_object() {
                    collect_variables(item, out);
                }
            }
        }
        Value::Object(map) => out.extend(map.iter().map(|(name, v)| (name.clone(), text(v)))),
        _ => {}
    }
}

/// How much text the variables of one request may give to read.
pub(super) const MAX_BESIDE: usize = 8 * 1024 * 1024;

/// Whether a variable in `v`, at any depth, has a name that no shell takes, or makes one of `commands` outward. `left` is
/// the text that may still be read: each command once, and the variables once more for each `$` in it. Above it the request
/// asks.
pub(super) fn variables_ask(v: &Value, commands: &[String], home: bool, left: &mut usize) -> bool {
    match v {
        Value::Array(items) => items.iter().any(|v| variables_ask(v, commands, home, left)),
        Value::Object(map) => map.iter().any(|(key, v)| {
            if !ENV_KEYS.contains(&key.as_str()) {
                return variables_ask(v, commands, home, left);
            }
            let mut vars = Vec::new();
            collect_variables(v, &mut vars);
            // 16 and 64: a reading takes time also when the text is empty.
            let text: usize = vars.iter().map(|(n, v)| n.len() + v.len() + 16).sum();
            let reading = |c: &String| c.len() + 64 + (1 + c.matches('$').count()) * text;
            let Some(rest) = left.checked_sub(commands.iter().map(reading).sum()) else {
                return true;
            };
            *left = rest;
            let no_name =
                |name: &str| name.contains('=') || !is_env_assignment(&format!("{name}="));
            (!v.is_string() && vars.iter().any(|(name, _)| no_name(name)))
                || commands.iter().any(|c| publishes_beside(c, &vars, home))
        }),
        _ => false,
    }
}

/// Whether a request is outward by a list in it or by the variables beside its command.
pub(super) fn lists_ask(call: &Value, home: bool) -> bool {
    let raw = &call["rawInput"];
    let (mut commands, _) = super::extract_raw_commands(raw);
    commands.extend(call["title"].as_str().map(str::to_string));
    let (none, mut left) = (Map::new(), MAX_LISTS);
    variables_ask(raw, &commands, home, &mut { MAX_BESIDE })
        || command_asks(raw, home)
        || loose_list_asks(raw, (&none, Place::Bare), 8, &mut left, home)
}

/// Whether a command under the known keys of `raw` is outward, as one line or with its arguments apart. The first text of
/// a list is the line of the agent. A list that starts with a whole line may also hold more lines: each text that is no
/// value of a flag.
fn command_asks(raw: &Value, home: bool) -> bool {
    let line: fn(&str) -> bool = if home { publishes_in_home } else { publishes };
    let (commands, _) = super::extract_raw_commands(raw);
    let mut entries = Vec::new();
    collect_raw_entries(raw, 8, &mut entries, &mut false, &mut false);
    let spaced = |word: &str| word.contains(char::is_whitespace);
    let lines = |list: &[String]| {
        let mut pairs = list.windows(2);
        spaced(&list[0]) && pairs.any(|w| spaced(&w[1]) && !w[0].starts_with('-') && line(&w[1]))
    };
    let apart = |entry: &RawCommand| match entry {
        RawCommand::Shell(_) => false,
        // No program stands in front, and a sign in the first of more words says that it is an argument.
        RawCommand::UnpairedArgs(list)
            if list.len() > 1 && list[0].contains([';', '&', '|', '\n']) =>
        {
            publishes_apart("-", list, home)
        }
        RawCommand::Argv(list) => publishes_apart(&list[0], &list[1..], home),
        RawCommand::List(list) | RawCommand::UnpairedArgs(list) => {
            publishes_apart(&list[0], &list[1..], home) || lines(list)
        }
    };
    commands.iter().any(|text| line(text)) || entries.iter().any(apart)
}

/// What an ACP tool call (a `tool_call` update or an ask's `toolCall`) reads from outside, and whether it shows it
/// reads nothing from outside. A `fetch` reads the web; a name, title or command `team::outside_of_with` knows tells
/// its source; a call is local only by its own explicit local kind, or an `execute` call with an explicit command key
/// in an uncut input. Inherited `remembered_kind` applies only to `fetch` and title checks and never when truncated.
/// ponytail: web tool names or `search`/`other`/unkinded titles with a standalone web word or URL read as web (a web
/// search's `search` kind looks like a file search otherwise); upgrade to a table of each agent's tool names if missed.
pub(super) fn call_reads(
    call: &Value,
    truncated: bool,
    home_lock: bool,
    remembered_kind: Option<&str>,
) -> (Option<crate::team::Source>, bool) {
    use crate::team::{Source, outside_of_argv, outside_of_with};
    let raw = &call["rawInput"];
    let explicit_kind = call["kind"].as_str();
    let title_kind = explicit_kind.or_else(|| (!truncated).then_some(remembered_kind).flatten());
    let (mut entries, mut bad_shape, mut has_env) = (Vec::new(), false, false);
    collect_raw_entries(raw, 8, &mut entries, &mut bad_shape, &mut has_env);
    let effective_home_lock = home_lock || has_env;
    let bash = |c: &str| outside_of_with("Bash", &json!({ "command": c }), effective_home_lock);
    let mut found = (title_kind == Some("fetch")).then_some(Source::Web);
    let web_title_kind = matches!(title_kind, Some("search" | "other") | None);
    for (field, name) in ["title", "name", "toolName"]
        .iter()
        .filter_map(|k| call[*k].as_str().map(|v| (*k, v)))
    {
        let lower = name.to_lowercase();
        let has_url = lower.contains("http://") || lower.contains("https://");
        let is_web_word = if field == "title" {
            web_title_kind && has_web_word(name, false)
        } else {
            has_web_word(name, true)
        };
        found = found
            .max(outside_of_with(name, raw, effective_home_lock))
            .max(bash(name))
            .max((has_url || is_web_word).then_some(Source::Web));
    }
    for entry in &entries {
        let src = match entry {
            RawCommand::Shell(s) => bash(s),
            RawCommand::Argv(argv) | RawCommand::List(argv) => {
                let mut res = outside_of_argv(argv, effective_home_lock);
                if argv.len() == 1
                    || argv
                        .first()
                        .is_some_and(|a| a.chars().any(char::is_whitespace))
                {
                    res = res.max(bash(&argv[0])).max(bash(&argv.join(" ")));
                }
                res
            }
            // Unpaired `args` has no known program name, so scanning each element fails closed on purpose.
            RawCommand::UnpairedArgs(args) => outside_of_argv(args, effective_home_lock)
                .max(bash(&args.join(" ")))
                .max(args.iter().filter_map(|a| bash(a)).max()),
        };
        found = found.max(src);
    }
    let local = !truncated
        && !bad_shape
        && match explicit_kind {
            Some("read" | "edit" | "delete" | "move" | "search" | "think" | "switch_mode") => true,
            Some("execute") => has_explicit_command(raw, 8),
            _ => false,
        };
    (found, local && found.is_none())
}

/// Whole-word match for web tool words, keeping path separators (`/`, `\`, `.`) glued to their token so paths like
/// `web/src/Example.tsx` or `webpack.config.js` do not match, while trimming trailing/leading dots (`web.`).
fn has_web_word(s: &str, include_fetch: bool) -> bool {
    s.split(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '\\' | '.'))
        .any(|w| {
            let lower = w.trim_matches('.').to_ascii_lowercase();
            matches!(lower.as_str(), "web" | "webfetch" | "websearch")
                || (include_fetch && lower == "fetch")
        })
}

/// True when `rawInput` carries a non-empty command under an explicit command key (`CMD_KEYS`), never arbitrary nested
/// arrays such as `formats` or `labelIds`.
fn has_explicit_command(v: &Value, depth: usize) -> bool {
    let Some(map) = (depth > 0).then(|| v.as_object()).flatten() else {
        return false;
    };
    CMD_KEYS.iter().any(|k| match map.get(*k) {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Array(arr)) => {
            arr.iter().all(|item| item.is_string())
                && arr
                    .iter()
                    .any(|item| item.as_str().is_some_and(|s| !s.trim().is_empty()))
        }
        _ => false,
    }) || map
        .values()
        .any(|child| child.is_object() && has_explicit_command(child, depth - 1))
}
