//! Pure Home-seat lock decision slice over closed facts (ADR 0003).
//!
//! Zero filesystem reads, zero `Sessions` access, and zero memory reads: disk checks
//! (`canonical_ancestor`, `SOUL.md` canonicalization, verified Home-only server lookup, and socket
//! `spend`) remain in `nunchiro-core::home_lock` and pass closed booleans here.
use crate::outward::{CALENDAR, MAIL, publishes_in_home};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::fmt;

/// Read-only connector tools allowed according to the Home seat mode.
const READ_ALLOW: &[(&str, &str)] = &[
    (MAIL, "search_threads"),
    (MAIL, "get_thread"),
    (MAIL, "get_message"),
    (MAIL, "list_labels"),
    (MAIL, "list_drafts"),
    (MAIL, "get_draft"),
    (CALENDAR, "list_calendars"),
    (CALENDAR, "list_events"),
    (CALENDAR, "get_event"),
    (CALENDAR, "search_events"),
    (CALENDAR, "suggest_time"),
];

/// Gated outward connector tools that require an approved Outbox card spend.
pub const GATED: &[(&str, &str)] = &[(MAIL, "send_message"), (CALENDAR, "create_event")];

/// Connector write tools denied at launch layer 1.
const WRITE: &[(&str, &str)] = &[
    (MAIL, "reply"),
    (MAIL, "forward"),
    (MAIL, "create_draft"),
    (MAIL, "update_draft"),
    (MAIL, "delete_draft"),
    (MAIL, "trash_message"),
    (MAIL, "trash_thread"),
    (MAIL, "untrash_message"),
    (MAIL, "untrash_thread"),
    (MAIL, "label_message"),
    (MAIL, "label_thread"),
    (MAIL, "unlabel_message"),
    (MAIL, "unlabel_thread"),
    (MAIL, "update_message_labels"),
    (MAIL, "create_label"),
    (MAIL, "update_label"),
    (MAIL, "delete_label"),
    (MAIL, "mark_message_spam"),
    (MAIL, "mark_thread_spam"),
    (MAIL, "unmark_message_spam"),
    (MAIL, "unmark_thread_spam"),
    (MAIL, "apply_sensitive_message_label"),
    (MAIL, "apply_sensitive_thread_label"),
    (MAIL, "download_gmail_attachment"),
    (CALENDAR, "update_event"),
    (CALENDAR, "delete_event"),
    (CALENDAR, "respond_to_event"),
];

/// Built-in Claude tools permitted under the Home seat lock.
const BUILTIN: &[&str] = &["Read", "Grep", "Glob", "Edit", "Write", "Bash"];

const DENY_HEAD: &str = "--disallowedTools=Write(.claude/**),Edit(.claude/**),Write(~/.claude/**),Edit(~/.claude/**),Write(.git/**),Edit(.git/**),Write(.mcp.json),Edit(.mcp.json)";

/// The four Home seat permission modes, ordered strictest to broadest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Ask,
    AcceptEdits,
    Full,
    FullShell,
}

pub const MODE_NAMES: [(&str, Mode); 4] = [
    ("ask", Mode::Ask),
    ("accept-edits", Mode::AcceptEdits),
    ("full-access", Mode::Full),
    ("full-access-shell", Mode::FullShell),
];

/// Parse a stored or hook-line mode name; unknown values fail closed to `Mode::Ask`.
pub fn named(name: &str) -> Mode {
    MODE_NAMES
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(Mode::Ask, |(_, m)| *m)
}

/// Wire and settings string for `mode`.
pub fn name(mode: Mode) -> &'static str {
    MODE_NAMES
        .iter()
        .find(|(_, m)| *m == mode)
        .map_or("ask", |(n, _)| n)
}

/// A seat not started directly by the owner from the window never runs above `AcceptEdits`.
pub fn effective(mode: Mode, owner: bool) -> Mode {
    if owner {
        mode
    } else {
        mode.min(Mode::AcceptEdits)
    }
}

/// True when `tool` (`mcp__<server>__<tool>`) is on the connector read allowlist.
pub fn reads(tool: &str) -> bool {
    tool.strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .is_some_and(|t| READ_ALLOW.contains(&t))
}

/// Build the `--disallowedTools=...` argument for the Home seat lock.
pub fn deny_arg(servers: &[String]) -> String {
    let mut out = DENY_HEAD.to_string();
    for (server, tool) in WRITE {
        out.push_str(&format!(",mcp__{server}__{tool}"));
    }
    for server in servers {
        out.push_str(&format!(",mcp__{server}__*"));
    }
    out
}

/// Build the launch arguments for a Home-locked Claude seat (`mode` already capped via `effective`).
pub fn args(mode: Mode, servers: &[String], connectors_off: bool) -> Vec<String> {
    let claude_mode = if mode == Mode::Ask {
        "manual"
    } else {
        "acceptEdits"
    };
    let mut out = vec![
        "--permission-mode".into(),
        claude_mode.into(),
        "--restricted".into(),
        format!("--tools={}", BUILTIN.join(",")),
        deny_arg(servers),
    ];
    if connectors_off {
        out.push("--strict-mcp-config".into());
        out.push(r#"--mcp-config={"mcpServers":{}}"#.into());
    }
    out
}

/// True when `args` carries the Home seat lock deny prefix.
pub fn locked(args: &[String]) -> bool {
    args.iter().any(|a| a.starts_with(DENY_HEAD))
}

/// Normalize and deduplicate server names denied by wildcard at layer 1.
pub fn deny_servers(user: Vec<String>, connectors: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = user
        .into_iter()
        .chain(connectors.into_iter().map(|name| {
            name.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        }))
        .filter(|s| {
            !s.is_empty()
                && s != MAIL
                && s != CALENDAR
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Pure hook verdict for one tool call on a Home-locked seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Defer to Claude's own permission mode.
    Mode,
    Allow(&'static str),
    Ask(&'static str),
    Deny(&'static str),
    /// Outward call allowed only when the core spends an approved Outbox card for exact content.
    Spend,
}

pub const NO_CARD: &str = "Home seat: an outward action runs only after the owner's yes on its Outbox card, for exactly this content";
pub const ASK_SHELL: &str = "Home seat: shell commands always ask";
pub const NO_MCP_FLAG: &str = "--no-mcp";
pub const NO_HOME_CONNECTORS_FLAG: &str = "--no-home-connectors";
pub const ALLOW_HOME_CONNECTORS_FLAG: &str = "--allow-home-connectors";

const FULL: &str = "Home seat: Full access (Settings > Permissions & Approvals)";
const SETUP: &str = "Home seat: a setup step of its brief";
const SEAT_SKILL: &str = "Home seat: reading this seat's own skill";

const HANDS: &str = "Home seat: the core asks the owner before this reaches a Mac app";

const RESERVED_SKILL_NAMES: &[&str] = &["orchestration", "classic", "nunchiro", "team"];

const UNASKED_VERBS: &[&str] = &[
    "agent", "task", "schedule", "role", "note", "team", "outbox", "events", "skill", "memory",
];

fn plain(command: &str) -> bool {
    command.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
}

/// True for a single plain-ASCII `nunchiro <verb>` line with no shell metacharacters or `--machine`.
pub fn nunchiro_line(command: &str) -> bool {
    let command = command.trim_matches(' ');
    let mut words = command.split(' ').filter(|w| !w.is_empty());
    plain(command)
        && words.next() == Some("nunchiro")
        && words
            .next()
            .is_some_and(|verb| UNASKED_VERBS.contains(&verb))
        && !command.split(' ').any(|w| w.starts_with("--machine"))
        && !command.contains([
            ';', '&', '|', '<', '>', '(', ')', '$', '`', '\\', '\n', '\r',
        ])
}

/// The `nunchiro hands` sub-verbs a Home seat runs unasked: they read, or they act only under the owner's own card in the
/// core. `set` is not one (its text can be anything), nor is a sub-verb this list does not know.
const HANDS_UNASKED: &[&str] = &[
    "apps", "use", "windows", "snapshot", "press", "select", "menu", "scroll", "leases", "done",
];
/// The only flags such a line may carry.
const HANDS_FLAGS: &[&str] = &["--note", "--wait", "--window", "--tree"];

/// A character the shell takes as itself, outside quotes too.
fn bare(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._-:/,+@%=".contains(c)
}

/// A line's words as the shell reads them, for a line the shell can read one way only: ASCII letters, digits and
/// `._-:/,+@%=` stand bare, and any other printable character is inside plain quotes. A word never starts with a bare
/// `=`: zsh reads `=name` as the path of the program `name`.
fn strict_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in command.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == ' ' => words.extend(word.take()),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c == '=' && word.as_deref().is_none_or(str::is_empty) => return None,
            None if bare(c) => word.get_or_insert_default().push(c),
            None => return None,
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// True for one plain `nunchiro hands <verb>` line of `HANDS_UNASKED` with known flags only: no shell mark even inside
/// quotes, no other machine, no file. Its own rule, so `nunchiro_line`'s verbs and modes stay as they are.
pub fn hands_line(command: &str) -> bool {
    let command = command.trim_matches(' ');
    if !plain(command)
        || !command.starts_with("nunchiro hands ")
        || command.contains([';', '&', '|', '<', '>', '(', ')', '$', '`', '\\'])
    {
        return false;
    }
    strict_words(command).is_some_and(|words| hands_words(&words))
}

/// `nunchiro hands <verb>` of `HANDS_UNASKED` with known flags only, as the words the program gets.
fn hands_words(words: &[impl AsRef<str>]) -> bool {
    let mut words = words.iter().map(AsRef::as_ref);
    words.next() == Some("nunchiro")
        && words.next() == Some("hands")
        && words
            .next()
            .is_some_and(|verb| HANDS_UNASKED.contains(&verb))
        && words
            .all(|w| !w.starts_with('-') || HANDS_FLAGS.contains(&w.split('=').next().unwrap_or(w)))
}

/// `hands_line` for a call that names the program and its arguments apart. `args` are never put through the shell
/// rule above, which takes quotes away: they are read as they stand. Some agents still join them into one shell line,
/// so an argument holds bare characters and spaces only, and its space-split words pass too.
pub fn hands_args(args: &[&str]) -> bool {
    let plain =
        |a: &&str| !a.is_empty() && !a.starts_with('=') && a.chars().all(|c| bare(c) || c == ' ');
    let whole: Vec<&str> = core::iter::once("nunchiro")
        .chain(args.iter().copied())
        .collect();
    let split: Vec<&str> = whole
        .iter()
        .flat_map(|a| a.split(' ').filter(|w| !w.is_empty()))
        .collect();
    args.iter().all(plain)
        && !split.iter().any(|w| w.starts_with('='))
        && hands_words(&whole)
        && hands_words(&split)
}

/// True for a plain-ASCII `nunchiro outbox stage` line.
pub fn stage_line(command: &str) -> bool {
    command.is_ascii()
        && nunchiro_line(command)
        && command.split_whitespace().nth(1) == Some("outbox")
        && command.split_whitespace().nth(2) == Some("stage")
}

/// Returns the skill name for a strict single-command `nunchiro skill get <name>` line
/// (plain ASCII, no extra flags/args, no shell chaining, non-reserved valid skill name).
pub fn skill_get_line(command: &str) -> Option<&str> {
    if !nunchiro_line(command) {
        return None;
    }
    let mut words = command
        .trim_matches(' ')
        .split(' ')
        .filter(|w| !w.is_empty());
    let (Some("nunchiro"), Some("skill"), Some("get"), Some(name), None) = (
        words.next(),
        words.next(),
        words.next(),
        words.next(),
        words.next(),
    ) else {
        return None;
    };
    let valid = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && !RESERVED_SKILL_NAMES.contains(&name)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    valid.then_some(name)
}

/// Closed facts gathered by `nunchiro-core`'s L2 adapter and passed to the pure Home-lock decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeLockFacts<'a> {
    pub tool: &'a str,
    pub command: Option<&'a str>,
    pub dangerously_disable_sandbox: bool,
    pub mode: Mode,
    pub no_mcp: bool,
    /// True when legacy Claude Mail/Calendar cloud connectors are allowed for this Home seat.
    pub allow_home_connectors: bool,
    /// True when the core's disk loader verified `command` is an allowed setup line.
    pub is_setup_line: bool,
    /// True when the core's disk loader verified `command` is a `nunchiro skill get <name>` for
    /// a verified skill belonging to this seat's own bot.
    pub is_seat_skill_get: bool,
    /// True when `command` parsed as a single outbox-eligible command invocation.
    pub is_outbox_command: bool,
    /// True when the core's extension loader verified the MCP server as Home-only (and granted to
    /// this bot when running as a bot seat).
    pub is_verified_home_only_server: bool,
}

/// Pure Home-seat lock decision over closed facts.
pub fn decide_facts(facts: &HomeLockFacts<'_>) -> Decision {
    if facts.no_mcp && facts.tool.starts_with("mcp__") {
        return Decision::Deny(
            "Home seat: account connectors are off (Settings > Permissions & Approvals)",
        );
    }
    let full = facts.mode >= Mode::Full;
    let allow_full = if full {
        Decision::Allow(FULL)
    } else {
        Decision::Mode
    };
    let Some(rest) = facts.tool.strip_prefix("mcp__") else {
        return decide_builtin(facts, full);
    };
    let Some((server, name)) = rest.split_once("__") else {
        return Decision::Deny(NO_CARD);
    };
    if GATED.contains(&(server, name)) {
        if facts.allow_home_connectors {
            Decision::Spend
        } else {
            Decision::Deny("Home seat: account connectors are not granted to this seat")
        }
    } else if READ_ALLOW.contains(&(server, name)) {
        if facts.allow_home_connectors {
            allow_full
        } else {
            Decision::Deny("Home seat: account connectors are not granted to this seat")
        }
    } else if !name.is_empty()
        && server != MAIL
        && server != CALENDAR
        && facts.is_verified_home_only_server
    {
        Decision::Ask("Home seat: confirm call to a Home-only MCP server")
    } else {
        Decision::Deny(
            "Home seat: mail and calendar are read only and other connectors are off; an outward action needs an Outbox card",
        )
    }
}

fn decide_builtin(facts: &HomeLockFacts<'_>, full: bool) -> Decision {
    match facts.tool {
        "Bash" if facts.command.is_some_and(publishes_in_home) => {
            Decision::Ask(crate::outward::Kind::Publish.reason())
        }
        "Bash" if facts.mode == Mode::FullShell => Decision::Allow(FULL),
        "Bash" if facts.is_setup_line => Decision::Allow(SETUP),
        "Bash"
            if facts.is_seat_skill_get
                && facts.command.is_some_and(|c| skill_get_line(c).is_some()) =>
        {
            Decision::Allow(SEAT_SKILL)
        }
        "Bash" if facts.command.is_some_and(hands_line) => Decision::Allow(HANDS),
        "Bash" if full && facts.command.is_some_and(nunchiro_line) => Decision::Allow(FULL),
        "Bash" if facts.command == Some("nunchiro agent check") => {
            Decision::Allow("Home seat: the room check only reads this seat's own messages")
        }
        "Bash" if facts.command.is_some_and(stage_line) => {
            Decision::Allow("Home seat: staging an Outbox card sends nothing")
        }
        "Bash" if facts.is_outbox_command && !facts.dangerously_disable_sandbox => Decision::Spend,
        "Bash" => Decision::Ask(ASK_SHELL),
        t if BUILTIN.contains(&t) => Decision::Mode,
        _ => Decision::Deny("Home seat: this tool is not on the chief of staff's list"),
    }
}

/// Non-`Clone` witness minted exclusively by `decide_verdict()` when a Home-locked tool call is
/// allowed to proceed (or defer to Claude's own mode).
#[must_use = "a HomeLockPermit must be consumed when executing the permitted tool call"]
#[derive(Debug, PartialEq, Eq)]
pub struct HomeLockPermit {
    tool: String,
    command: Option<String>,
    decision: Decision,
}

impl HomeLockPermit {
    fn new(tool: &str, command: Option<&str>, decision: Decision) -> Self {
        Self {
            tool: tool.to_string(),
            command: command.map(str::to_string),
            decision,
        }
    }

    pub fn tool(&self) -> &str {
        &self.tool
    }

    pub fn command(&self) -> Option<&str> {
        self.command.as_deref()
    }

    pub const fn decision(&self) -> Decision {
        self.decision
    }

    /// Consume the permit at the execution boundary, returning the bound `(tool, command, decision)`.
    pub fn consume(self) -> (String, Option<String>, Decision) {
        (self.tool, self.command, self.decision)
    }
}

/// Typed refusal returned by `decide_verdict()` when a Home-locked call requires confirmation,
/// Outbox card spend, or is denied outright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeLockRefusal {
    Ask(&'static str),
    Spend,
    Deny(&'static str),
}

impl HomeLockRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Ask(_) => "home_lock_ask",
            Self::Spend => "home_lock_spend_required",
            Self::Deny(_) => "home_lock_denied",
        }
    }
}

impl fmt::Display for HomeLockRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ask(reason) | Self::Deny(reason) => write!(f, "{}: {reason}", self.code()),
            Self::Spend => write!(f, "{}: {NO_CARD}", self.code()),
        }
    }
}

/// Result-shaped pure Home-lock decision: returns `Ok(HomeLockPermit)` only for `Allow` or `Mode`,
/// and `Err(HomeLockRefusal)` for `Ask`, `Spend`, and `Deny`.
pub fn decide_verdict(facts: &HomeLockFacts<'_>) -> Result<HomeLockPermit, HomeLockRefusal> {
    match decide_facts(facts) {
        d @ (Decision::Allow(_) | Decision::Mode) => {
            Ok(HomeLockPermit::new(facts.tool, facts.command, d))
        }
        Decision::Ask(reason) => Err(HomeLockRefusal::Ask(reason)),
        Decision::Spend => Err(HomeLockRefusal::Spend),
        Decision::Deny(reason) => Err(HomeLockRefusal::Deny(reason)),
    }
}
