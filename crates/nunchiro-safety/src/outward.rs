//! Pure outward-action classification and target-bound consuming permits (ADR 0003).
//!
//! Zero filesystem, process, network, or JSON library dependencies: callers extract command text
//! and approval fingerprints in `nunchiro-core` and pass closed facts here.
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::{fmt, mem};

/// The claude.ai Gmail connector as the CLI names its tools (`mcp__claude_ai_Gmail__*`).
pub const MAIL: &str = "claude_ai_Gmail";
/// The claude.ai Google Calendar connector.
pub const CALENDAR: &str = "claude_ai_Google_Calendar";

const VERBS: &[&str] = &["send", "post", "publish", "reply", "forward"];
const PACKAGERS: &[&str] = &["npm", "pnpm", "cargo"];
const SAFE_PIPE_SINKS: &[&str] = &["head", "tail", "wc", "cut", "tr", "nl", "cat"];

pub const SHELL_RESERVED: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "select", "repeat", "coproc", "alias", "function",
];

/// Classification of an outward tool call that acts outside the Mac in the owner's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Mail,
    Calendar,
    /// Any other MCP tool with a send verb.
    Post,
    /// A package, a release, a repository made public, a public gist, or a Home desktop launcher.
    Publish,
}

impl Kind {
    /// Stable refusal/card key (`decisions.outward.<name>`).
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Mail => "mail",
            Kind::Calendar => "calendar",
            Kind::Post => "post",
            Kind::Publish => "publish",
        }
    }

    /// Reason shown on permission prompts.
    pub const fn reason(self) -> &'static str {
        match self {
            Kind::Mail => "Send mail: Nunchiro asks before every outward action, in every session",
            Kind::Calendar => {
                "Create a calendar event: Nunchiro asks before every outward action, in every session"
            }
            Kind::Post => {
                "Send or post: Nunchiro asks before every outward action, in every session"
            }
            Kind::Publish => "Publish: Nunchiro asks before every outward action, in every session",
        }
    }

    /// True for connector or MCP tool calls rather than shell commands.
    pub const fn mcp(self) -> bool {
        !matches!(self, Kind::Publish)
    }
}

/// Sink category bound to an `OutwardPermit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutwardSink {
    SeatTextWrite,
    OutboxEmit,
    SubprocessSpawn,
}

/// Exact sink target and payload fingerprint bound into an `OutwardPermit`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutwardTarget {
    pub sink: OutwardSink,
    pub target_id: String,
    pub payload_fingerprint: String,
}

/// Explicit approval proof bound inside an `OutwardPermit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutwardApproval {
    /// Local non-outward sink call (`SeatTextWrite` / `SubprocessSpawn`) that needed no owner card.
    NotRequired,
    /// Owner explicitly approved the exact bound payload fingerprint.
    OwnerApproved,
}

const OUTBOX_APPROVAL_REASON: &str =
    "Outbox emit: Nunchiro requires exact owner approval before emitting an outbox payload";

/// Closed pure facts passed to `decide_outward()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutwardFacts<'a> {
    pub tool: &'a str,
    pub command: Option<&'a str>,
    pub in_home: bool,
    pub target: OutwardTarget,
    /// Exact payload fingerprint approved by the owner for this outward call, if any.
    pub owner_approved_fingerprint: Option<&'a str>,
}

/// Target-bound, consuming permit minted exclusively by `decide_outward()`.
///
/// Intentionally non-`Clone`, non-`Copy`, and non-`Deserialize`, with a private constructor so a
/// sink cannot duplicate or forge a permit for another target, command, or payload.
#[must_use = "an OutwardPermit must be consumed by its bound outward sink"]
#[derive(Debug, PartialEq, Eq)]
pub struct OutwardPermit {
    tool: String,
    command: Option<String>,
    target: OutwardTarget,
    classification: Option<Kind>,
    approval: OutwardApproval,
}

impl OutwardPermit {
    fn new(
        tool: String,
        command: Option<String>,
        target: OutwardTarget,
        classification: Option<Kind>,
        approval: OutwardApproval,
    ) -> Self {
        Self {
            tool,
            command,
            target,
            classification,
            approval,
        }
    }

    pub fn tool(&self) -> &str {
        &self.tool
    }

    pub fn command(&self) -> Option<&str> {
        self.command.as_deref()
    }

    pub fn target(&self) -> &OutwardTarget {
        &self.target
    }

    pub const fn classification(&self) -> Option<Kind> {
        self.classification
    }

    pub const fn approval(&self) -> OutwardApproval {
        self.approval
    }

    /// Consume the permit at the sink boundary, returning the bound target.
    pub fn consume(self) -> OutwardTarget {
        self.target
    }
}

/// Typed refusal when an outward sink call cannot be permitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutwardRefusal {
    EmptyTarget,
    EmptyPayloadFingerprint,
    ApprovalRequired {
        kind: Option<Kind>,
        reason: &'static str,
    },
    TargetMismatch {
        kind: Option<Kind>,
    },
}

impl OutwardRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::EmptyTarget => "outward_empty_target",
            Self::EmptyPayloadFingerprint => "outward_empty_payload_fingerprint",
            Self::ApprovalRequired { .. } => "outward_approval_required",
            Self::TargetMismatch { .. } => "outward_target_mismatch",
        }
    }
}

impl fmt::Display for OutwardRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTarget => write!(f, "{}: outward target id cannot be empty", self.code()),
            Self::EmptyPayloadFingerprint => {
                write!(
                    f,
                    "{}: outward payload fingerprint cannot be empty",
                    self.code()
                )
            }
            Self::ApprovalRequired { reason, .. } => write!(f, "{}: {reason}", self.code()),
            Self::TargetMismatch { kind } => write!(
                f,
                "{}: owner approval fingerprint does not match this {} payload",
                self.code(),
                kind.map_or("outbox", Kind::name)
            ),
        }
    }
}

impl From<OutwardRefusal> for String {
    fn from(r: OutwardRefusal) -> Self {
        r.to_string()
    }
}

/// Pure outward gate: classifies the call and mints a target-bound, non-`Clone` `OutwardPermit`
/// only when the target and payload fingerprint are non-empty and either the call is a non-outward
/// local sink call or an exact matching owner approval fingerprint is presented.
pub fn decide_outward(facts: &OutwardFacts<'_>) -> Result<OutwardPermit, OutwardRefusal> {
    if facts.target.target_id.trim().is_empty() {
        return Err(OutwardRefusal::EmptyTarget);
    }
    let payload_fp = facts.target.payload_fingerprint.trim();
    if payload_fp.is_empty() {
        return Err(OutwardRefusal::EmptyPayloadFingerprint);
    }
    let classification = if facts.in_home {
        classify_tool_in_home(facts.tool, facts.command)
    } else {
        classify_tool(facts.tool, facts.command)
    };
    let needs_approval = classification.is_some() || facts.target.sink == OutwardSink::OutboxEmit;
    let approval = if needs_approval {
        let reason = classification.map_or(OUTBOX_APPROVAL_REASON, Kind::reason);
        match facts.owner_approved_fingerprint {
            None => {
                return Err(OutwardRefusal::ApprovalRequired {
                    kind: classification,
                    reason,
                });
            }
            Some(approved)
                if approved.trim().is_empty()
                    || approved.trim() != payload_fp
                    || approved != facts.target.payload_fingerprint =>
            {
                return Err(OutwardRefusal::TargetMismatch {
                    kind: classification,
                });
            }
            Some(_) => OutwardApproval::OwnerApproved,
        }
    } else {
        OutwardApproval::NotRequired
    };
    Ok(OutwardPermit::new(
        facts.tool.to_string(),
        facts.command.map(str::to_string),
        facts.target.clone(),
        classification,
        approval,
    ))
}

/// Whether `command` is one simple command, as `tokenize_statements` splits it: no second command, no pipe, no line
/// end and nothing that the split does not know. The owner can read such a command at a glance. The split drops an
/// output that is thrown away (`2>/dev/null`), so it is still one; the card shows the whole text.
pub fn one_plain_command(command: &str) -> bool {
    let Some((statements, _)) = tokenize_statements(command) else {
        return false;
    };
    let one = matches!(statements.as_slice(), [one] if one.len() == 1 && !one[0].is_empty());
    one && !command.contains('\n')
}

/// The tools whose `command` a shell runs.
fn runs_a_shell(tool: &str) -> bool {
    matches!(tool, "Bash" | "Monitor")
}

/// Classify a tool call (`tool` + optional Bash `command` text) as outward or not.
pub fn classify_tool(tool: &str, command: Option<&str>) -> Option<Kind> {
    if let Some((server, name)) = tool.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
        let w = words(name);
        let starts = |vs: &[&str]| w.iter().any(|x| vs.iter().any(|v| x.starts_with(v)));
        let event = w.iter().any(|x| x == "create") && w.iter().any(|x| x.starts_with("event"));
        if !event && !starts(VERBS) {
            return None;
        }
        return Some(if server == CALENDAR || event {
            Kind::Calendar
        } else if server == MAIL || starts(&["reply", "forward"]) {
            Kind::Mail
        } else {
            Kind::Post
        });
    }
    (runs_a_shell(tool) && command.is_some_and(publishes)).then_some(Kind::Publish)
}

/// Same as `classify_tool`, plus macOS Home-seat desktop-launch / automation ask words
/// (`osascript`, `shortcuts run`, and `open -a`).
pub fn classify_tool_in_home(tool: &str, command: Option<&str>) -> Option<Kind> {
    if let Some(found) = classify_tool(tool, command) {
        return Some(found);
    }
    (runs_a_shell(tool) && command.is_some_and(publishes_in_home)).then_some(Kind::Publish)
}

/// Same as `classify_tool`, for the hook of a Claude or Codex seat in a project. Only there `command` is exactly the text
/// that a shell runs, so only there two forms need no card (`quiet_in_project`).
pub fn classify_tool_in_project(tool: &str, command: Option<&str>) -> Option<Kind> {
    let quiet = runs_a_shell(tool) && command.is_some_and(quiet_in_project);
    classify_tool(tool, command).filter(|_| !quiet)
}

/// Outward shell-command check for Home seats: includes every `publishes` word plus
/// `osascript`, `shortcuts run`, and `open -a`.
pub fn publishes_in_home(command: &str) -> bool {
    publishes(command) || home_ask_words(command)
}

fn home_ask_words(command: &str) -> bool {
    home_ask_words_depth(command, 0)
}

fn home_ask_words_depth(command: &str, depth: usize) -> bool {
    if depth > 4 {
        return true;
    }
    match quiet_tokenized(command) {
        Some((stmts, per_statement)) => {
            if stmts
                .iter()
                .flatten()
                .any(|seg| segment_has_home_ask(seg, depth))
            {
                return true;
            }
            let stmt_texts: Vec<String> = stmts
                .iter()
                .map(|segs| {
                    segs.iter()
                        .map(|w| w.join(" "))
                        .collect::<Vec<_>>()
                        .join(" | ")
                })
                .collect();
            if per_statement {
                stmt_texts
                    .iter()
                    .any(|s| fallback_home_ask(&normalize_text(s)))
            } else {
                fallback_home_ask(&normalize_text(&stmt_texts.join(" ; ")))
            }
        }
        None => {
            fallback_home_ask(&normalize_text(command))
                || fallback_home_ask(&normalize_text_keep_breaks(command))
        }
    }
}

fn fallback_home_ask(norm: &str) -> bool {
    let tokens: Vec<&str> = norm
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .collect();
    if tokens.contains(&"osascript") {
        return true;
    }
    if tokens.contains(&"shortcuts") && tokens.contains(&"run") {
        return true;
    }
    if tokens.contains(&"open") && fallback_open_has_app(norm) {
        return true;
    }
    false
}

fn fallback_open_has_app(norm: &str) -> bool {
    let words: Vec<&str> = norm.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        let has_open = w
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|t| t == "open");
        if !has_open {
            continue;
        }
        for arg in &words[i + 1..] {
            let trimmed = arg.trim_matches(|c: char| matches!(c, ',' | ')' | ']' | '}' | ';'));
            if trimmed == "--" {
                break;
            }
            if is_open_app_flag(trimmed) {
                return true;
            }
        }
    }
    false
}

pub fn is_env_assignment(word: &str) -> bool {
    let Some((key, _)) = word.split_once('=') else {
        return false;
    };
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_open_app_flag(arg: &str) -> bool {
    arg == "-a"
        || arg == "--application"
        || arg.starts_with("--application=")
        || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('a'))
}

fn open_args_has_app(args: &[String]) -> bool {
    for arg in args {
        if arg == "--" {
            break;
        }
        if is_open_app_flag(arg) {
            return true;
        }
    }
    false
}

fn skip_env_wrapper(words: &[String], idx: &mut usize, depth: usize) -> bool {
    *idx += 1;
    while *idx < words.len() {
        let a = words[*idx].as_str();
        if a == "--" {
            *idx += 1;
            break;
        }
        if a == "-S" || a == "--split-string" {
            if let Some(s) = words.get(*idx + 1)
                && home_ask_words_depth(s, depth + 1)
            {
                return true;
            }
            *idx += 2;
            continue;
        }
        if let Some(s) = a
            .strip_prefix("--split-string=")
            .or_else(|| a.strip_prefix("-S"))
        {
            if !s.is_empty() && home_ask_words_depth(s, depth + 1) {
                return true;
            }
            *idx += 1;
            continue;
        }
        if matches!(a, "-u" | "-C" | "-P" | "--unset" | "--chdir") {
            *idx += 2;
            continue;
        }
        if a.starts_with('-') || is_env_assignment(a) {
            *idx += 1;
            continue;
        }
        break;
    }
    false
}

fn skip_exec_wrapper(base: &str, words: &[String], idx: &mut usize) {
    *idx += 1;
    while *idx < words.len() {
        let a = words[*idx].as_str();
        if a == "--" {
            *idx += 1;
            break;
        }
        if matches!(
            (base, a),
            ("exec", "-a")
                | ("nice", "-n")
                | (
                    "sudo",
                    "-u" | "-g" | "-C" | "-p" | "-h" | "-r" | "-t" | "-T"
                )
                | ("caffeinate", "-t" | "-w")
                | ("arch", "-arch" | "-e")
                | (
                    "xargs",
                    "-n" | "-L" | "-P" | "-I" | "-J" | "-s" | "-E" | "-a" | "-d" | "-R"
                )
        ) {
            *idx += 2;
            continue;
        }
        if a.starts_with('-') || (base == "sudo" && is_env_assignment(a)) {
            *idx += 1;
            continue;
        }
        break;
    }
}

fn shell_c_has_home_ask(rest: &[String], depth: usize) -> bool {
    for (i, arg) in rest.iter().enumerate() {
        if arg == "--" {
            break;
        }
        let is_c = arg == "-c"
            || arg == "--command"
            || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('c'));
        if is_c {
            if let Some(script) = rest.get(i + 1)
                && home_ask_words_depth(script, depth + 1)
            {
                return true;
            }
            if rest.len() > i + 2 && home_ask_words_depth(&rest[i + 1..].join(" "), depth + 1) {
                return true;
            }
            break;
        }
    }
    false
}

fn segment_has_home_ask(words: &[String], depth: usize) -> bool {
    if depth > 4 {
        return true;
    }
    let mut idx = 0;
    while idx < words.len() {
        let w = words[idx].as_str();
        if is_env_assignment(w) {
            idx += 1;
            continue;
        }
        let base = w.rsplit('/').next().unwrap_or(w).to_ascii_lowercase();
        match base.as_str() {
            "env" => {
                if skip_env_wrapper(words, &mut idx, depth) {
                    return true;
                }
            }
            "command" | "nohup" | "time" | "builtin" => {
                idx += 1;
                while idx < words.len() && words[idx].starts_with('-') {
                    let stop = words[idx] == "--";
                    idx += 1;
                    if stop {
                        break;
                    }
                }
            }
            "exec" | "nice" | "sudo" | "caffeinate" | "arch" | "xargs" => {
                skip_exec_wrapper(base.as_str(), words, &mut idx)
            }
            "osascript" => return true,
            "shortcuts" => {
                return words[idx + 1..]
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case("run"));
            }
            "open" => return open_args_has_app(&words[idx + 1..]),
            "eval" => return home_ask_words_depth(&words[idx + 1..].join(" "), depth + 1),
            "sh" | "bash" | "zsh" | "dash" | "ksh" => {
                return shell_c_has_home_ask(&words[idx + 1..], depth);
            }
            _ => return false,
        }
    }
    false
}

fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut prev_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() || (c.is_ascii_uppercase() && prev_lower) {
            out.push(String::new());
        }
        if c.is_ascii_alphanumeric() {
            out.last_mut().unwrap().push(c.to_ascii_lowercase());
        }
        prev_lower = c.is_ascii_lowercase();
    }
    out.retain(|w| !w.is_empty());
    out
}

fn normalize_text(raw: &str) -> String {
    raw.replace("\\\r\n", "")
        .replace("\\\n", "")
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect::<String>()
        .to_ascii_lowercase()
}

fn normalize_text_keep_breaks(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect::<String>()
        .to_ascii_lowercase()
}

fn has_word(norm: &str, needle: &str) -> bool {
    norm.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == needle)
}

fn multi_word_publishes(norm: &str) -> bool {
    let w: Vec<&str> = norm
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |x: &str| w.contains(&x);
    (has("release") && has("create"))
        || (has("releases") && has("api"))
        || ((has("gist") || has("gists")) && (has("create") || has("public")))
        || ((has("repo") || has("repos")) && (has("create") || has("edit")) && has("public"))
}

fn single_word_publishes(norm: &str, command: &str) -> bool {
    let compact: String = norm.split_whitespace().collect();
    (norm.contains("publish") && !dry_run(command))
        || has_word(norm, "visibility")
        || compact.contains("private=false")
        || compact.contains("private:false")
}

/// Whether a shell command may publish packages, releases, gists, or public repositories.
pub fn publishes(command: &str) -> bool {
    if local_note_write(command) {
        return false;
    }
    match quiet_statements(command) {
        Some((stmts, per_statement)) => {
            let joined = stmts.join(" ; ");
            let full_norm = normalize_text(&joined);
            single_word_publishes(&full_norm, command)
                || if per_statement {
                    stmts
                        .iter()
                        .any(|s| multi_word_publishes(&normalize_text(s)))
                } else {
                    multi_word_publishes(&full_norm)
                }
        }
        None => {
            let folded = normalize_text(command);
            let kept = normalize_text_keep_breaks(command);
            single_word_publishes(&folded, command)
                || single_word_publishes(&kept, command)
                || multi_word_publishes(&folded)
                || multi_word_publishes(&kept)
        }
    }
}

/// `publishes`, and in Home `publishes_in_home`, for a command that comes as a line and its arguments apart. False when
/// joining keeps the words as they are: then the joined line says it all, and the caller judges that. Else the
/// arguments belong to the last command of the line. An argument with white space is read as a text of its own, behind
/// a neutral first word so that it is no command name; beside the other words only its first part counts.
pub fn publishes_apart(line: &str, args: &[String], in_home: bool) -> bool {
    let sign = |c: char| c.is_whitespace() || "'\"\\;&|<>()#$`".contains(c);
    if !args.iter().any(|arg| arg.is_empty() || arg.contains(sign)) {
        return false;
    }
    let last = tokenize_statements(line).and_then(|(statements, _)| statements.concat().pop());
    let plain = || line.split_whitespace().map(str::to_string).collect();
    let mut words: Vec<String> = last.unwrap_or_else(plain);
    words.extend_from_slice(args);
    let quiet = quiet_split((vec![vec![words.clone()]], false));
    let kept = quiet.map_or_else(|| words.clone(), |(kept, _)| kept.concat().concat());
    let asks = |text: &str| publishes(text) || (in_home && home_ask_words(text));
    let alone = |w: &String| w.contains(char::is_whitespace) && asks(&format!("- {w}"));
    let firsts = kept.iter().filter_map(|w| w.split_whitespace().next());
    let norm = normalize_text(&firsts.collect::<Vec<_>>().join(" "));
    // A space in a word is no gap here: the text in a word may only look like the flag of a dry run.
    let joined: Vec<String> = words.iter().map(|w| w.replace(' ', "_")).collect();
    single_word_publishes(&norm, &joined.join(" "))
        || multi_word_publishes(&norm)
        || (in_home && fallback_home_ask(&norm))
        || kept.iter().any(alone)
}

/// Whether the variables (name and value) that come beside `command` make it one that `publishes`, and in Home one that
/// `publishes_in_home`. Only what a variable adds counts, so quiet text of the command stays quiet: a value by itself, and
/// a value together with the words of a statement that names its variable.
pub fn publishes_beside(command: &str, vars: &[(String, String)], in_home: bool) -> bool {
    let asks = |text: &str| {
        let norm = normalize_text(text);
        single_word_publishes(&norm, "")
            || multi_word_publishes(&norm)
            || (in_home && fallback_home_ask(&norm))
    };
    let alone = |(name, value): &(String, String)| {
        let sign = |c: char| c.is_whitespace() || "'\"\\;&|<>()#$`{".contains(c);
        if value.contains(sign) {
            return asks(value);
        }
        // A folder may have any name: of a path only its last part can be a program, and these three only name places.
        let last = |path: &str| path.rsplit('/').next().unwrap_or_default().to_string();
        let lasts: Vec<String> = value.split(':').map(last).collect();
        !matches!(name.as_str(), "PWD" | "OLDPWD" | "HOME") && asks(&lasts.join(":"))
    };
    let together = |statement: &String| {
        // Only `$NAME` and `${NAME` name a variable. An equal word can be the value of a flag.
        let text = statement.replace("\\\n", "");
        let name = |rest: &str| {
            let rest = rest.strip_prefix('{').unwrap_or(rest);
            let word = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
            rest.chars().take_while(word).collect::<String>()
        };
        let names: Vec<String> = text.split('$').skip(1).map(name).collect();
        if names.is_empty() {
            return false;
        }
        let used = vars
            .iter()
            .filter(|(name, _)| !name.is_empty() && names.contains(name));
        let values: Vec<&str> = used.map(|(_, value)| value.as_str()).collect();
        let values = values.join(" ");
        // The values stand on both sides, because the order of the words can count.
        !values.is_empty() && asks(&format!("{values} {statement} {values}"))
    };
    let statements = match quiet_statements(command) {
        Some((statements, true)) => statements,
        Some((statements, false)) => vec![statements.join(" ; ")],
        None => vec![command.to_string()],
    };
    vars.iter().any(alone) || statements.iter().any(together)
}

const STDERR_DEV_NULL: &str = "2>/dev/null";

fn is_stderr_dev_null_word(tail: &str) -> bool {
    tail.strip_prefix(STDERR_DEV_NULL).is_some_and(|rest| {
        matches!(
            rest.chars().next(),
            None | Some(' ' | '\t' | ';' | '\n' | '|' | '&')
        )
    })
}

/// Tokenizes `command` into statements (split only on unquoted `\n`, `;`, and `&&`) of simple commands
/// (split on unquoted `|` / `||`). Skips the exact unquoted whole word `2>/dev/null` and fails closed
/// (`None`) on every other redirection or complex/ambiguous shell syntax, and on `<<` also inside quotes.
pub fn tokenize_statements(command: &str) -> Option<(Vec<Vec<Vec<String>>>, bool)> {
    (!command.contains("<<")).then(|| split_statements(command, false))?
}

/// `tokenize_statements`, but `<<` inside quotes is text. Outside quotes each `<` still ends the reading.
/// `exact` keeps a backslash inside double quotes where a shell keeps it; without it the backslash is dropped.
fn split_statements(command: &str, exact: bool) -> Option<(Vec<Vec<Vec<String>>>, bool)> {
    if command.contains('\r') {
        return None;
    }
    let mut statements: Vec<Vec<Vec<String>>> = vec![vec![vec![]]];
    let mut has_pipe = false;
    let (mut word, mut in_word, mut quote) = (String::new(), false, None);
    let mut chars = command.char_indices().peekable();
    let flush = |word: &mut String, in_word: &mut bool, stmts: &mut [Vec<Vec<String>>]| {
        if *in_word {
            stmts
                .last_mut()
                .and_then(|s| s.last_mut())
                .expect("non-empty statements")
                .push(mem::take(word));
            *in_word = false;
        }
    };
    while let Some((idx, c)) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), c) => word.push(c),
            (Some('"'), '"') => quote = None,
            (Some('"'), '$' | '`') => return None,
            (Some('"'), '\\') => match chars.next()? {
                (_, '\n') => {}
                (_, n) => {
                    if exact && !matches!(n, '$' | '`' | '"' | '\\') {
                        word.push('\\');
                    }
                    word.push(n);
                }
            },
            (Some(_), c) => word.push(c),
            (None, '2') if !in_word && is_stderr_dev_null_word(&command[idx..]) => {
                for _ in 0..STDERR_DEV_NULL.len() - 1 {
                    chars.next();
                }
            }
            (None, '$' | '`' | '(' | ')' | '{' | '}' | '<' | '>') => return None,
            (None, '#') if !in_word => return None,
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
            }
            (None, '\\') => match chars.next()? {
                (_, '\n') => {}
                (_, n) => {
                    word.push(n);
                    in_word = true;
                }
            },
            (None, ';' | '\n') => {
                flush(&mut word, &mut in_word, &mut statements);
                statements.push(vec![vec![]]);
            }
            (None, '&') => {
                if !matches!(chars.peek(), Some(&(_, '&'))) {
                    return None;
                }
                chars.next();
                flush(&mut word, &mut in_word, &mut statements);
                statements.push(vec![vec![]]);
            }
            (None, '|') => {
                if matches!(chars.peek(), Some(&(_, '&'))) {
                    return None;
                }
                if matches!(chars.peek(), Some(&(_, '|'))) {
                    chars.next();
                }
                has_pipe = true;
                flush(&mut word, &mut in_word, &mut statements);
                statements.last_mut()?.push(vec![]);
            }
            (None, ' ' | '\t') => {
                flush(&mut word, &mut in_word, &mut statements);
            }
            (None, c) if c.is_whitespace() => return None,
            (None, c) => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    flush(&mut word, &mut in_word, &mut statements);
    Some((statements, has_pipe))
}

/// Whether the whole command is one of two forms that need no card in the hook of a project: one recognized
/// `nunchiro agent start` with `<<` inside quotes, or a plain read of one repository. `agent prompt` and `agent send` keep
/// their rule.
fn quiet_in_project(command: &str) -> bool {
    let Some((statements, _)) = split_statements(command, true) else {
        return false;
    };
    let words: Vec<&str> = match statements.as_slice() {
        [one] if one.len() == 1 => one[0].iter().map(String::as_str).collect(),
        _ => return false,
    };
    if !command.contains("<<") {
        return plain_repo_view(&words);
    }
    let start = words.starts_with(&["nunchiro", "agent", "start"]);
    // The words without the prompt are judged as the words of any command.
    let kept = start.then(|| quiet_nunchiro(&words)).flatten();
    kept.is_some_and(|kept| {
        let norm = normalize_text(&kept.join(" "));
        !single_word_publishes(&norm, "") && !multi_word_publishes(&norm)
    })
}

/// Whether the words are `gh repo view OWNER/REPO --json FIELDS` and nothing more, which only reads.
fn plain_repo_view(words: &[&str]) -> bool {
    let (["gh", "repo", "view", repo, "--json", fields]
    | ["gh", "repo", "view", "--json", fields, repo]) = words
    else {
        return false;
    };
    let plain = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let letters = |f: &str| !f.is_empty() && f.chars().all(|c| c.is_ascii_alphabetic());
    let (owner, name) = repo.split_once('/').unwrap_or_default();
    plain(owner) && plain(name) && fields.split(',').all(letters)
}

/// Whether the whole command only writes its own text to one plain file: the plain `cat` form, that form after lines
/// that only turn on noclobber, or that form inside `sh -c`. Both others are reduced to the plain form and pass its
/// check; a command that does not reduce exactly is not a note, so it asks.
fn local_note_write(command: &str) -> bool {
    let mut cat = command;
    while let Some(rest) = ["set -C\n", "set -o noclobber\n"]
        .iter()
        .find_map(|line| cat.strip_prefix(line))
    {
        cat = rest;
    }
    pure_cat_heredoc_write(cat)
        || shell_c_as_plain_cat(command).is_some_and(|plain| pure_cat_heredoc_write(&plain))
}

/// `sh -c 'cat > "$0" <<'\''EOF'\'' …' path` as the plain `cat > path <<'EOF' …`, or `None` for any other form.
fn shell_c_as_plain_cat(command: &str) -> Option<String> {
    let mut rest = ["sh -c '", "bash -c '", "zsh -c '"]
        .iter()
        .find_map(|start| command.strip_prefix(start))?;
    let mut script = String::new();
    let arg = loop {
        let (text, after) = rest.split_once('\'')?;
        script.push_str(text);
        let Some(more) = after.strip_prefix("\\''") else {
            break after.strip_prefix(' ')?;
        };
        script.push('\'');
        rest = more;
    };
    let path = arg
        .strip_prefix('\'')
        .and_then(|a| a.strip_suffix('\''))
        .unwrap_or(arg);
    let (header, body) = script.split_once('\n')?;
    // The path is checked before it goes into the header: an argument such as `<<'EOF'` would else become syntax there.
    // `"$0"` must be the word after the redirection, and nowhere else, so that the path replaces the target only.
    let is_target = format!("{header} ").contains("> \"$0\" ");
    if !is_plain_note_path(path) || !is_target || header.matches("\"$0\"").count() != 1 {
        return None;
    }
    Some(format!("{}\n{body}", header.replace("\"$0\"", path)))
}

fn is_plain_note_path(path: &str) -> bool {
    let lower_path = path.to_ascii_lowercase();
    !(path.is_empty()
        || path.starts_with('-')
        || lower_path.starts_with("/dev/")
        || lower_path.contains(".git/hooks")
        || !path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-@+".contains(c)))
}

fn pure_cat_heredoc_write(command: &str) -> bool {
    if command.contains('\r') {
        return false;
    }
    let Some((header, rest)) = command.split_once('\n') else {
        return false;
    };
    if header.chars().any(|c| "$`;|&(){}#\\\"".contains(c)) {
        return false;
    }
    let tokens: Vec<&str> = header
        .split([' ', '\t'])
        .filter(|t| !t.is_empty())
        .collect();
    let (heredoc, path) = match tokens.as_slice() {
        ["cat", h, ">" | ">>", p] | ["cat", ">" | ">>", p, h] => (*h, *p),
        _ => return false,
    };
    let Some(delim) = heredoc
        .strip_prefix("<<'")
        .and_then(|s| s.strip_suffix('\''))
    else {
        return false;
    };
    if delim.is_empty()
        || !delim
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return false;
    }
    if !is_plain_note_path(path) {
        return false;
    }
    let mut lines = rest.lines();
    if !lines.any(|line| line == delim) {
        return false;
    }
    lines.all(|line| line.trim().is_empty())
}

fn git_grep_runs_pager(arg: &str) -> bool {
    arg.starts_with("--op") || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('O'))
}

fn quiet_statements(command: &str) -> Option<(Vec<String>, bool)> {
    let (stmts, per_statement) = quiet_tokenized(command)?;
    let out = stmts
        .into_iter()
        .map(|segs| {
            segs.into_iter()
                .map(|words| words.join(" "))
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect();
    Some((out, per_statement))
}

fn quiet_tokenized(command: &str) -> Option<(Vec<Vec<Vec<String>>>, bool)> {
    quiet_split(tokenize_statements(command)?)
}

/// Statements of simple commands of words, and a flag that belongs to them.
type Split = (Vec<Vec<Vec<String>>>, bool);

/// The words of `statements` without the text that only is shown, searched for or handed on as a message.
fn quiet_split((statements, has_pipe): Split) -> Option<Split> {
    let has_reserved = statements.iter().flatten().any(|seg| {
        seg.first()
            .is_some_and(|head| SHELL_RESERVED.contains(&head.as_str()))
            || seg
                .iter()
                .any(|x| has_word(&x.to_ascii_lowercase(), "alias"))
    });
    let mut out_stmts = Vec::with_capacity(statements.len());
    for stmt in statements {
        if stmt.len() > 1 && stmt.iter().any(Vec::is_empty) {
            return None;
        }
        let non_empty: Vec<&Vec<String>> = stmt.iter().filter(|seg| !seg.is_empty()).collect();
        let mut kept = Vec::new();
        for (idx, seg) in non_empty.iter().enumerate() {
            let w: Vec<&str> = seg.iter().map(String::as_str).collect();
            let downstream_safe = non_empty[idx + 1..].iter().all(|next| {
                next.first()
                    .is_some_and(|head| SAFE_PIPE_SINKS.contains(&head.as_str()))
            });
            let output_only = !has_reserved && matches!(w.first(), Some(&("echo" | "printf")));
            let search = output_only
                || matches!(w.first(), Some(&("grep" | "egrep" | "fgrep" | "rg")))
                || matches!(w.get(..2), Some(["git", "grep" | "log"]));
            if search {
                let runs = |x: &&str| {
                    (w[0] == "rg" && x.starts_with("--pre"))
                        || (w[0] == "git" && w.get(1) == Some(&"grep") && git_grep_runs_pager(x))
                };
                if w.iter().any(runs) || !downstream_safe {
                    return None;
                }
                continue;
            }
            if let Some(out) = quiet_nunchiro(&w) {
                if !downstream_safe {
                    return None;
                }
                kept.push(out);
                continue;
            }
            let flags: &[&str] = match w.get(..3) {
                Some(["git", "commit", ..]) => &["-m", "-am", "--message"],
                Some(["gh", "pr", "create" | "edit" | "comment"]) => {
                    &["-t", "--title", "-b", "--body"]
                }
                _ => &[],
            };
            if !flags.is_empty() && !downstream_safe {
                return None;
            }
            kept.push(strip_message_flags(&w, flags));
        }
        out_stmts.push(kept);
    }
    Some((out_stmts, !has_pipe && !has_reserved))
}

fn strip_message_flags(w: &[&str], flags: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip = false;
    for x in w {
        if mem::take(&mut skip) {
            continue;
        } else if flags.contains(x) {
            skip = true;
        } else if flags
            .iter()
            .any(|f| f.starts_with("--") && x.starts_with(&format!("{f}=")))
        {
            continue;
        } else {
            out.push((*x).to_string());
        }
    }
    out
}

fn is_plain_nunchiro_arg(x: &str) -> bool {
    !x.is_empty() && !x.starts_with('-')
}

fn has_leading_command_sigil(text: &str) -> bool {
    text.trim_start().starts_with(['!', '/', '#', '&'])
}

fn has_glob_char(token: &str) -> bool {
    token.contains(['*', '?', '['])
}

fn quiet_nunchiro(w: &[&str]) -> Option<Vec<String>> {
    let at = match w {
        ["nunchiro", "--machine", m, "agent", ..] if is_plain_nunchiro_arg(m) => 3,
        ["nunchiro", "agent", ..] => 1,
        _ => return None,
    };
    let mut out: Vec<String> = w[..=at].iter().map(|x| (*x).to_string()).collect();
    match &w[at + 1..] {
        [cmd @ ("prompt" | "send"), id, text, tail @ ..]
            if is_plain_nunchiro_arg(id)
                && !text.starts_with('-')
                && !has_leading_command_sigil(text) =>
        {
            out.extend([*cmd, *id].map(str::to_string));
            quiet_nunchiro_tail(tail, &mut out)?;
        }
        ["start", name, tail @ ..] if is_plain_nunchiro_arg(name) => {
            out.extend(["start", *name].map(str::to_string));
            quiet_nunchiro_start(tail, &mut out)?;
        }
        _ => return None,
    }
    (!out.iter().any(|t| has_glob_char(t))).then_some(out)
}

fn quiet_nunchiro_tail(tail: &[&str], out: &mut Vec<String>) -> Option<()> {
    let mut it = tail.iter();
    while let Some(&x) = it.next() {
        match x {
            "--wait" => out.push(x.to_string()),
            "--until" | "--timeout" => {
                let v = *it.next()?;
                out.extend([x, v].map(str::to_string));
            }
            _ => return None,
        }
    }
    Some(())
}

fn quiet_nunchiro_start(tail: &[&str], out: &mut Vec<String>) -> Option<()> {
    let mut stage2 = Vec::new();
    let mut prompts = 0usize;
    let mut it = tail.iter();
    while let Some(&x) = it.next() {
        match x {
            "--" => return None,
            "--read-only" | "--keep-open" => out.push(x.to_string()),
            "--item" | "--work" | "--preset" | "--follows" => {
                let v = *it.next()?;
                out.extend([x, v].map(str::to_string));
            }
            "--prompt" => {
                let v = *it.next()?;
                if has_leading_command_sigil(v) {
                    return None;
                }
                prompts += 1;
            }
            other => stage2.push(other),
        }
    }
    let mut has_agent = false;
    let mut s2 = stage2.iter();
    while let Some(&x) = s2.next() {
        match x {
            "--worktree" | "--anyway" => out.push(x.to_string()),
            "--kind" => {
                let k = *s2.next()?;
                if !matches!(k, "claude" | "codex") {
                    return None;
                }
                has_agent = true;
                out.extend([x, k].map(str::to_string));
            }
            "--agent" => {
                let a = *s2.next()?;
                if !a.strip_prefix("acp:").is_some_and(|s| !s.is_empty()) {
                    return None;
                }
                has_agent = true;
                out.extend([x, a].map(str::to_string));
            }
            "--project" | "--label" | "--model" | "--effort" | "--resume" | "--account"
            | "--receipt" | "--env" => {
                let v = *s2.next()?;
                out.extend([x, v].map(str::to_string));
            }
            _ => return None,
        }
    }
    (prompts == 1 && has_agent).then_some(())
}

fn dry_run(command: &str) -> bool {
    if !command
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " -_./@=:".contains(c))
    {
        return false;
    }
    let w: Vec<&str> = command.split(' ').filter(|w| !w.is_empty()).collect();
    let sub = if w.first() == Some(&"yarn") && w.get(1) == Some(&"npm") {
        2
    } else {
        1
    };
    w.first().is_some_and(|p| PACKAGERS.contains(p) || sub == 2)
        && w.get(sub) == Some(&"publish")
        && w.contains(&"--dry-run")
        && w.iter().filter(|x| x.contains("dry")).count() == 1
        && !w.contains(&"--")
}
