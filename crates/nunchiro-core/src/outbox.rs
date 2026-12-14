//! Outbox card rules: one outward tool call staged as an owner card (`queue::OwnerAsk::Outward`).
//! Only arguments the card shows are accepted, so what the owner approves is the whole call.
//! A yes (after a 10 s undo) lets that one call through once, within 10 minutes (`Request::OutboxSpend`);
//! mail and event cards also offer opening a draft by hand (`mailto` / `.ics`).
pub mod effect;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Exact helper operations accepted directly by name without an MCP server prefix.
pub const HELPER_OPS: [&str; 5] = [
    "calendar_create",
    "calendar_move",
    "reminder_add",
    "reminder_complete",
    "shortcut_run",
];

/// Whether `tool` is one of the exact helper operations.
pub fn is_helper_op(tool: &str) -> bool {
    HELPER_OPS.contains(&tool)
}

/// One structured display line on an Exact card, validated against control and hidden/bidi characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Line {
    pub label: String,
    pub value: String,
}

impl Line {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Result<Self, String> {
        let label = label.into();
        let value = value.into();
        if label.trim().is_empty()
            || label
                .chars()
                .any(|c| c.is_control() || crate::board::rights::hidden(c))
        {
            return Err("card line label has invalid characters".into());
        }
        if value
            .chars()
            .any(|c| c.is_control() || crate::board::rights::hidden(c))
        {
            return Err("card line value has control or hidden characters".into());
        }
        Ok(Self { label, value })
    }

    pub fn body(label: impl Into<String>, value: impl Into<String>) -> Result<Self, String> {
        let label = label.into();
        let value = value.into();
        if label.trim().is_empty()
            || label
                .chars()
                .any(|c| c.is_control() || crate::board::rights::hidden(c))
        {
            return Err("card line label has invalid characters".into());
        }
        if value.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\t' | '\r')) || crate::board::rights::hidden(c)
        }) {
            return Err("card line value has control or hidden characters".into());
        }
        Ok(Self { label, value })
    }
}

/// Whether an outward call can be reversed, undone briefly before sending, or not undone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum Reversible {
    Yes,
    Undo(u64),
    #[default]
    No,
}

/// Structured effect metadata shown on an Exact card.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Effect {
    pub target: String,
    pub reversible: Reversible,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub money: Option<(i64, String)>,
}

/// The most body characters a card takes: percent-encoded, a longer mailto URL may be cut by its handler without a word.
/// Refused at stage time, never cut.
pub const BODY_MAX: usize = 8000;
pub const SUBJECT_MAX: usize = 300;
pub const SOURCE_MAX: usize = 200;
/// Recipients (to, cc, bcc) on one card.
pub const RECIPIENTS_MAX: usize = 50;
/// Outward cards waiting at once, so the 64 owner items keep room for merge, goal and schedule cards.
pub const CARDS_MAX: usize = 20;
/// An unanswered card expires as No.
pub const EXPIRE_MS: u64 = 24 * 60 * 60 * 1000;
/// After the user's yes, the card can be undone for this long; then it is approved to spend.
pub const UNDO_MS: u64 = 10_000;
/// An approved card is spent once within this long, or it lapses as No.
pub const SPEND_MS: u64 = 10 * 60 * 1000;
/// The recipient domains the user said yes to that the core keeps (oldest dropped first).
pub const DOMAINS_MAX: usize = 64;

/// What a card's call does, read from its arguments: who it reaches and what it says.
#[derive(Debug, Default, PartialEq)]
pub struct Shown {
    /// "mail", "event", "command", or "helper".
    pub kind: &'static str,
    /// The tool's own name after its server prefix (`send_message`, `create_event`, or helper op).
    pub op: String,
    /// The recipients (to, then cc and bcc), lowercased.
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub body: String,
    /// An event's `startTime` and `endTime`, as given.
    pub start: String,
    pub end: String,
    /// Structured display lines shown on the card.
    pub lines: Vec<Line>,
    /// Target, reversibility and optional verified monetary amount.
    pub effect: Effect,
}
impl Shown {
    pub fn recipients(&self) -> impl Iterator<Item = &String> {
        self.to.iter().chain(&self.cc).chain(&self.bcc)
    }
}

/// The tool's name after its server prefix (`mcp__gmail__send_message` is `send_message`).
pub fn op(tool: &str) -> &str {
    tool.rsplit_once("__").map_or(tool, |(_, op)| op)
}

/// One line of visible text: no control or hidden characters (they reorder or hide what the user reads). Refused, never
/// cleaned: the stored call must be the call the seat makes.
fn one_line(key: &str, v: &Value, max: usize) -> Result<String, String> {
    let s = v.as_str().ok_or_else(|| format!("`{key}` must be text"))?;
    if s.chars()
        .any(|c| c.is_control() || crate::board::rights::hidden(c))
    {
        return Err(format!("`{key}` has control or hidden characters"));
    }
    if s.chars().count() > max {
        return Err(format!("`{key}` is longer than {max} characters"));
    }
    Ok(s.to_string())
}

fn non_empty_one_line(key: &str, v: &Value, max: usize) -> Result<String, String> {
    let s = one_line(key, v, max)?;
    if s.trim().is_empty() {
        return Err(format!("`{key}` must not be empty"));
    }
    Ok(s)
}

fn sha256_hex(key: &str, v: &Value) -> Result<String, String> {
    let s = one_line(key, v, 64)?;
    if s.len() != 64
        || !s
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(format!(
            "`{key}` must be a 64-character lowercase SHA-256 hex digest"
        ));
    }
    Ok(s)
}

/// A body: newlines and tabs allowed, no other control or hidden character, at most `BODY_MAX` characters.
fn body_text(key: &str, v: &Value) -> Result<String, String> {
    let s = v.as_str().ok_or_else(|| format!("`{key}` must be text"))?;
    if s.chars().any(|c| {
        (c.is_control() && c != '\n' && c != '\t' && c != '\r') || crate::board::rights::hidden(c)
    }) {
        return Err(format!("`{key}` has control or hidden characters"));
    }
    let n = s.chars().count();
    if n > BODY_MAX {
        return Err(format!(
            "`{key}` has {n} characters; an Outbox card takes at most {BODY_MAX} (a mail app could cut a longer one): shorten it"
        ));
    }
    Ok(s.to_string())
}

fn addresses(key: &str, v: &Value) -> Result<Vec<String>, String> {
    let list = v
        .as_array()
        .ok_or_else(|| format!("`{key}` must be a list of addresses"))?;
    list.iter()
        .map(|a| {
            let a = a
                .as_str()
                .ok_or_else(|| format!("`{key}` must be a list of addresses"))?;
            if a.contains('<') {
                return Err(format!("`{key}`: {a:?} is not a plain address"));
            }
            address(a)
        })
        .collect()
}

fn reject_unknown_keys(map: &Map<String, Value>, op: &str, allowed: &[&str]) -> Result<(), String> {
    if let Some(key) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!(
            "`{key}` is not shown on an Outbox card, so it cannot be staged (allowed for {op}: {})",
            allowed.join(", ")
        ));
    }
    Ok(())
}

fn need_key<'a>(map: &'a Map<String, Value>, op: &str, key: &str) -> Result<&'a Value, String> {
    map.get(key).ok_or_else(|| format!("{op} needs `{key}`"))
}

fn checked_time_pair(map: &Map<String, Value>, op: &str) -> Result<(String, String), String> {
    let start = one_line("startTime", need_key(map, op, "startTime")?, 40)?;
    let end = one_line("endTime", need_key(map, op, "endTime")?, 40)?;
    if event_time(&end)? <= event_time(&start)? {
        return Err("the event ends before it starts".into());
    }
    Ok((start, end))
}

/// Checks a staged call: the tool is one the Outbox knows (command, exact helper op, or full MCP tool name);
/// every argument is one the card shows (an allowlist: anything else is refused); each value is well formed.
/// Returns what the card shows, including structured `lines` and `effect`.
pub fn check(tool: &str, args: &Value) -> Result<Shown, String> {
    if tool == COMMAND {
        return check_command(args);
    }
    if is_helper_op(tool) {
        return check_helper(tool, args);
    }
    check_mcp(tool, args)
}

fn check_mcp(tool: &str, args: &Value) -> Result<Shown, String> {
    // The full name with its server (`mcp__<server>__<tool>`): the hash and the hook's gate are about that exact tool.
    let server = tool
        .strip_prefix("mcp__")
        .and_then(|rest| rest.rsplit_once("__"))
        .map(|(server, _)| server);
    if tool.len() > 200
        || server.is_none_or(str::is_empty)
        || !tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "{tool:?} is not a full MCP tool name (mcp__<server>__<tool>)"
        ));
    }
    let map = args
        .as_object()
        .ok_or("the arguments must be one JSON object")?;
    let op = op(tool).to_string();
    // Only calls whose whole effect is in their arguments: a reply or forward takes a message id, and Gmail then picks
    // recipients and content the card never showed. A reply is a send_message with its replyThreadId.
    let (kind, allowed): (&'static str, &[&str]) = match op.as_str() {
        "send_message" => (
            "mail",
            &["to", "cc", "bcc", "subject", "body", "replyThreadId"],
        ),
        "create_event" => (
            "event",
            &[
                "summary",
                "startTime",
                "endTime",
                "description",
                "location",
                "timeZone",
                "calendarId",
            ],
        ),
        _ => {
            return Err(format!(
                "{tool} is not an Outbox call: only a mail's send_message (a reply too, with its replyThreadId) and a calendar's create_event"
            ));
        }
    };
    reject_unknown_keys(map, &op, allowed)?;
    let mut shown = Shown {
        kind,
        op: op.clone(),
        ..Shown::default()
    };
    for (key, v) in map {
        match key.as_str() {
            "to" => shown.to = addresses(key, v)?,
            "cc" => shown.cc = addresses(key, v)?,
            "bcc" => shown.bcc = addresses(key, v)?,
            "subject" | "summary" => shown.subject = one_line(key, v, SUBJECT_MAX)?,
            "body" | "description" => shown.body = body_text(key, v)?,
            "startTime" | "endTime" => {
                let at = one_line(key, v, 40)?;
                event_time(&at)?;
                *if key == "startTime" {
                    &mut shown.start
                } else {
                    &mut shown.end
                } = at;
            }
            // Another calendar than the user's own is not one the card can name.
            "calendarId" if v != "primary" => {
                return Err(
                    "`calendarId` other than \"primary\" is not shown on an Outbox card".into(),
                );
            }
            "calendarId" => {}
            _ => {
                one_line(key, v, 300)?;
            }
        }
    }
    if kind == "mail" {
        need_key(map, &op, "subject")?;
        if shown.to.is_empty() {
            return Err(format!("{op} needs `to`"));
        }
        if shown.recipients().count() > RECIPIENTS_MAX {
            return Err(format!(
                "an Outbox card reaches at most {RECIPIENTS_MAX} recipients"
            ));
        }
        populate_mail_meta(&mut shown, map)?;
    } else {
        need_key(map, &op, "summary")?;
        need_key(map, &op, "startTime")?;
        need_key(map, &op, "endTime")?;
        if event_time(&shown.end)? <= event_time(&shown.start)? {
            return Err("the event ends before it starts".into());
        }
        populate_event_meta(&mut shown, map)?;
    }
    Ok(shown)
}

fn populate_mail_meta(shown: &mut Shown, map: &Map<String, Value>) -> Result<(), String> {
    shown.lines.push(Line::new("To", shown.to.join(", "))?);
    if !shown.cc.is_empty() {
        shown.lines.push(Line::new("Cc", shown.cc.join(", "))?);
    }
    if !shown.bcc.is_empty() {
        shown.lines.push(Line::new("Bcc", shown.bcc.join(", "))?);
    }
    shown.lines.push(Line::new("Subject", &shown.subject)?);
    if let Some(thread) = map.get("replyThreadId").and_then(Value::as_str) {
        shown.lines.push(Line::new("In thread", thread)?);
    }
    if !shown.body.is_empty() {
        shown.lines.push(Line::body("Body", &shown.body)?);
    }
    shown.effect = Effect {
        target: format!("mail:{}", shown.to.join(",")),
        reversible: Reversible::Undo(UNDO_MS / 1000),
        money: None,
    };
    Ok(())
}

fn populate_event_meta(shown: &mut Shown, map: &Map<String, Value>) -> Result<(), String> {
    shown.lines.push(Line::new("Summary", &shown.subject)?);
    shown.lines.push(Line::new("Starts", &shown.start)?);
    shown.lines.push(Line::new("Ends", &shown.end)?);
    if let Some(loc) = map.get("location").and_then(Value::as_str) {
        shown.lines.push(Line::new("Location", loc)?);
    }
    if let Some(tz) = map.get("timeZone").and_then(Value::as_str) {
        shown.lines.push(Line::new("Time zone", tz)?);
    }
    if map.contains_key("calendarId") {
        shown.lines.push(Line::new("Calendar", "primary")?);
    }
    if !shown.body.is_empty() {
        shown.lines.push(Line::body("Description", &shown.body)?);
    }
    shown.effect = Effect {
        target: "calendar:primary".into(),
        reversible: Reversible::Yes,
        money: None,
    };
    Ok(())
}

fn check_helper(op: &str, args: &Value) -> Result<Shown, String> {
    let map = args
        .as_object()
        .ok_or("the arguments must be one JSON object")?;
    match op {
        "calendar_create" => check_calendar_create(map),
        "calendar_move" => check_calendar_move(map),
        "reminder_add" => check_reminder_add(map),
        "reminder_complete" => check_reminder_complete(map),
        "shortcut_run" => check_shortcut_run(map),
        _ => Err(format!("{op} is not an Outbox helper call")),
    }
}

fn check_calendar_create(map: &Map<String, Value>) -> Result<Shown, String> {
    const ALLOWED: [&str; 6] = [
        "summary",
        "startTime",
        "endTime",
        "description",
        "location",
        "calendar",
    ];
    reject_unknown_keys(map, "calendar_create", &ALLOWED)?;
    let summary = non_empty_one_line(
        "summary",
        need_key(map, "calendar_create", "summary")?,
        SUBJECT_MAX,
    )?;
    let (start, end) = checked_time_pair(map, "calendar_create")?;
    let description = map
        .get("description")
        .map(|v| body_text("description", v))
        .transpose()?
        .unwrap_or_default();
    let location = map
        .get("location")
        .map(|v| one_line("location", v, SUBJECT_MAX))
        .transpose()?;
    let calendar = map
        .get("calendar")
        .map(|v| non_empty_one_line("calendar", v, SUBJECT_MAX))
        .transpose()?;
    let mut lines = vec![
        Line::new("Summary", &summary)?,
        Line::new("Starts", &start)?,
        Line::new("Ends", &end)?,
    ];
    if let Some(loc) = &location {
        lines.push(Line::new("Location", loc)?);
    }
    if let Some(cal) = &calendar {
        lines.push(Line::new("Calendar", cal)?);
    }
    if !description.is_empty() {
        lines.push(Line::body("Description", &description)?);
    }
    Ok(Shown {
        kind: "helper",
        op: "calendar_create".into(),
        subject: summary,
        body: description,
        start,
        end,
        lines,
        effect: Effect {
            target: format!("calendar:{}", calendar.as_deref().unwrap_or("default")),
            reversible: Reversible::Yes,
            money: None,
        },
        ..Shown::default()
    })
}

fn check_calendar_move(map: &Map<String, Value>) -> Result<Shown, String> {
    const ALLOWED: [&str; 5] = ["event_id", "startTime", "endTime", "calendar", "title"];
    reject_unknown_keys(map, "calendar_move", &ALLOWED)?;
    let event_id = non_empty_one_line(
        "event_id",
        need_key(map, "calendar_move", "event_id")?,
        SUBJECT_MAX,
    )?;
    let (start, end) = checked_time_pair(map, "calendar_move")?;
    let calendar = map
        .get("calendar")
        .map(|v| non_empty_one_line("calendar", v, SUBJECT_MAX))
        .transpose()?;
    let title = map
        .get("title")
        .map(|v| one_line("title", v, SUBJECT_MAX))
        .transpose()?;
    let mut lines = vec![
        Line::new("Event", &event_id)?,
        Line::new("Starts", &start)?,
        Line::new("Ends", &end)?,
    ];
    if let Some(t) = &title {
        lines.push(Line::new("Title", t)?);
    }
    if let Some(cal) = &calendar {
        lines.push(Line::new("Calendar", cal)?);
    }
    Ok(Shown {
        kind: "helper",
        op: "calendar_move".into(),
        subject: title.unwrap_or_else(|| event_id.clone()),
        start,
        end,
        lines,
        effect: Effect {
            target: format!(
                "calendar:{}:{event_id}",
                calendar.as_deref().unwrap_or("default")
            ),
            reversible: Reversible::Yes,
            money: None,
        },
        ..Shown::default()
    })
}

fn check_reminder_add(map: &Map<String, Value>) -> Result<Shown, String> {
    const ALLOWED: [&str; 4] = ["title", "due", "notes", "list"];
    reject_unknown_keys(map, "reminder_add", &ALLOWED)?;
    let title = non_empty_one_line(
        "title",
        need_key(map, "reminder_add", "title")?,
        SUBJECT_MAX,
    )?;
    let due = match map.get("due") {
        Some(v) => {
            let at = one_line("due", v, 40)?;
            event_time(&at)?;
            Some(at)
        }
        None => None,
    };
    let notes = map
        .get("notes")
        .map(|v| body_text("notes", v))
        .transpose()?
        .unwrap_or_default();
    let list = map
        .get("list")
        .map(|v| non_empty_one_line("list", v, SUBJECT_MAX))
        .transpose()?;
    let mut lines = vec![Line::new("Title", &title)?];
    if let Some(d) = &due {
        lines.push(Line::new("Due", d)?);
    }
    if let Some(l) = &list {
        lines.push(Line::new("List", l)?);
    }
    if !notes.is_empty() {
        lines.push(Line::body("Notes", &notes)?);
    }
    Ok(Shown {
        kind: "helper",
        op: "reminder_add".into(),
        subject: title,
        body: notes,
        start: due.unwrap_or_default(),
        lines,
        effect: Effect {
            target: format!("reminders:{}", list.as_deref().unwrap_or("default")),
            reversible: Reversible::Yes,
            money: None,
        },
        ..Shown::default()
    })
}

fn check_reminder_complete(map: &Map<String, Value>) -> Result<Shown, String> {
    const ALLOWED: [&str; 3] = ["reminder_id", "title", "list"];
    reject_unknown_keys(map, "reminder_complete", &ALLOWED)?;
    let reminder_id = non_empty_one_line(
        "reminder_id",
        need_key(map, "reminder_complete", "reminder_id")?,
        SUBJECT_MAX,
    )?;
    let title = map
        .get("title")
        .map(|v| one_line("title", v, SUBJECT_MAX))
        .transpose()?;
    let list = map
        .get("list")
        .map(|v| non_empty_one_line("list", v, SUBJECT_MAX))
        .transpose()?;
    let mut lines = vec![Line::new("Reminder", &reminder_id)?];
    if let Some(t) = &title {
        lines.push(Line::new("Title", t)?);
    }
    if let Some(l) = &list {
        lines.push(Line::new("List", l)?);
    }
    Ok(Shown {
        kind: "helper",
        op: "reminder_complete".into(),
        subject: title.unwrap_or_else(|| reminder_id.clone()),
        lines,
        effect: Effect {
            target: format!(
                "reminders:{}:{reminder_id}",
                list.as_deref().unwrap_or("default")
            ),
            reversible: Reversible::Yes,
            money: None,
        },
        ..Shown::default()
    })
}

fn check_shortcut_run(map: &Map<String, Value>) -> Result<Shown, String> {
    const ALLOWED: [&str; 4] = ["name", "identifier", "content_sha256", "input"];
    reject_unknown_keys(map, "shortcut_run", &ALLOWED)?;
    let name = non_empty_one_line("name", need_key(map, "shortcut_run", "name")?, SUBJECT_MAX)?;
    let identifier = map
        .get("identifier")
        .map(|v| non_empty_one_line("identifier", v, SUBJECT_MAX))
        .transpose()?;
    let sha = sha256_hex(
        "content_sha256",
        need_key(map, "shortcut_run", "content_sha256")?,
    )?;
    let input = map
        .get("input")
        .map(|v| body_text("input", v))
        .transpose()?
        .unwrap_or_default();
    let mut lines = vec![
        Line::new("Shortcut", &name)?,
        Line::new("Content SHA-256", &sha)?,
    ];
    if let Some(id) = &identifier {
        lines.push(Line::new("Identifier", id)?);
    }
    if !input.is_empty() {
        lines.push(Line::body("Input", &input)?);
    }
    Ok(Shown {
        kind: "helper",
        op: "shortcut_run".into(),
        subject: name.clone(),
        body: input,
        lines,
        effect: Effect {
            target: format!("shortcut:{}", identifier.as_deref().unwrap_or(&name)),
            reversible: Reversible::No,
            money: None,
        },
        ..Shown::default()
    })
}

/// A command card's tool: the seat runs its line with Claude's Bash tool, once, after the owner's yes.
pub const COMMAND: &str = "Bash";
/// The longest line, and the most words, a command card takes.
const LINE_MAX: usize = 2000;
const WORDS_MAX: usize = 32;

/// The largest file a command card reads (the program and each file it names), checked before any read.
pub const FILE_MAX: u64 = 32 * 1024;

/// A command card's line: one space between plain words (letters, digits and `._/-+,:@%=`), so the shell runs exactly
/// the words the card shows: no quote, glob, `~`, `$`, redirect, separator or line break. The program and every file
/// are full paths (`bound` then requires a regular file); the other words are flags (`--name`, `--name=value`, a
/// two-character `-x`), each judged by `send_command::call`. A bare word could name more code the card does not bind (a
/// launcher's `python3 -m mod`, `sh -c name`, `make target`), and zsh reads a word that starts with `=` as a PATH lookup.
pub fn command_words(line: &str) -> Result<Vec<&str>, String> {
    let words: Vec<&str> = line.split(' ').collect();
    if line.len() > LINE_MAX || words.len() > WORDS_MAX {
        return Err(format!(
            "a command card takes one line of at most {WORDS_MAX} words and {LINE_MAX} characters"
        ));
    }
    if words.iter().any(|w| {
        w.is_empty()
            || !w
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._/-+,:@%=".contains(&b))
    }) {
        return Err("a command card's line is plain words with one space between: letters, digits and ._/-+,:@%= only (no quotes, globs, ~, $, redirects or separators); put text in a file the command reads".into());
    }
    if !words[0].starts_with('/') || words.iter().any(|w| !w.starts_with(['/', '-'])) {
        return Err("a command card is a program and the files it uses, each named by its full path (/...), and flags: no other word, so put recipients and text in a file".into());
    }
    Ok(words)
}

/// The call a card binds and the seat's hook checks: an MCP call's arguments as they are; a command's line with what
/// `send_command::call` reads now (the program and every file whole, the draft's fields), given the seat's folder
/// `cwd` and the `folders` it can write. A file that changes after the owner's yes makes another call, which the card
/// does not allow.
pub fn bound(
    tool: &str,
    args: &Value,
    cwd: Option<&std::path::Path>,
    folders: &[std::path::PathBuf],
) -> Result<Value, String> {
    if tool != COMMAND {
        return Ok(args.clone());
    }
    let line = args
        .get("command")
        .and_then(Value::as_str)
        .ok_or("a command card needs `command`")?;
    crate::send_command::call(line, cwd, folders)
}

/// A file's text as a card shows it: newlines and tabs, no other control or hidden character (refused, never cleaned).
pub(crate) fn file_text(word: &str, text: String) -> Result<String, String> {
    if text.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t' | '\r')) || crate::board::rights::hidden(c)
    }) {
        return Err(format!("{word} has control or hidden characters"));
    }
    Ok(text)
}

/// `check` for a command card: the line alone as the seat stages it, or `bound`'s form (the core's own reading): the
/// line, every file with its hash and whole text (the program first), and the draft's recipients and fields.
fn check_command(args: &Value) -> Result<Shown, String> {
    let map = args
        .as_object()
        .ok_or("the arguments must be one JSON object")?;
    const KEYS: [&str; 9] = [
        "command", "files", "to", "cc", "bcc", "from", "replyTo", "subject", "headers",
    ];
    if let Some(key) = map.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!(
            "`{key}` is not shown on an Outbox card (a command card takes `command`)"
        ));
    }
    let line = map
        .get("command")
        .and_then(Value::as_str)
        .ok_or("a command card needs `command`")?;
    let words = command_words(line)?;
    let files = map
        .get("files")
        .map(|f| f.as_array().cloned().unwrap_or_default());
    for f in files.iter().flatten() {
        let keys = f
            .as_object()
            .map(|o| o.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        if keys
            .iter()
            .any(|k| !["path", "sha256", "text", "target", "draft"].contains(&k.as_str()))
            || !f["path"].is_string()
            || !f["text"].is_string()
            || !f["sha256"]
                .as_str()
                .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("a command card's `files` are each a path, sha256 and text".into());
        }
    }
    let list = |key: &str| {
        map.get(key)
            .map(|v| addresses(key, v))
            .transpose()
            .map(Option::unwrap_or_default)
    };
    let from = list("from")?;
    let reply_to = list("replyTo")?;
    let mut headers = Vec::new();
    for h in map
        .get("headers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        headers.push(one_line("headers", h, 1000)?);
    }
    let subject_line = map
        .get("subject")
        .map(|s| one_line("subject", s, SUBJECT_MAX))
        .transpose()?;
    let body = files
        .iter()
        .flatten()
        .filter_map(|f| Some(format!("{}\n{}", f["path"].as_str()?, f["text"].as_str()?)))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut shown = Shown {
        kind: "command",
        op: "command".into(),
        to: list("to")?,
        cc: list("cc")?,
        bcc: list("bcc")?,
        subject: line.into(),
        body,
        ..Shown::default()
    };
    if shown.recipients().count() > RECIPIENTS_MAX {
        return Err(format!(
            "a command card reaches at most {RECIPIENTS_MAX} recipients"
        ));
    }
    populate_command_meta(
        &mut shown,
        &CommandMeta {
            line,
            program: words[0],
            from: &from,
            reply_to: &reply_to,
            subject: subject_line.as_deref(),
            headers: &headers,
        },
    )?;
    Ok(shown)
}

struct CommandMeta<'a> {
    line: &'a str,
    program: &'a str,
    from: &'a [String],
    reply_to: &'a [String],
    subject: Option<&'a str>,
    headers: &'a [String],
}

fn populate_command_meta(shown: &mut Shown, meta: &CommandMeta<'_>) -> Result<(), String> {
    shown.lines.push(Line::new("Command", meta.line)?);
    if !meta.from.is_empty() {
        shown.lines.push(Line::new("From", meta.from.join(", "))?);
    }
    if !shown.to.is_empty() {
        shown.lines.push(Line::new("To", shown.to.join(", "))?);
    }
    if !shown.cc.is_empty() {
        shown.lines.push(Line::new("Cc", shown.cc.join(", "))?);
    }
    if !shown.bcc.is_empty() {
        shown.lines.push(Line::new("Bcc", shown.bcc.join(", "))?);
    }
    if !meta.reply_to.is_empty() {
        shown
            .lines
            .push(Line::new("Reply-To", meta.reply_to.join(", "))?);
    }
    if let Some(subj) = meta.subject {
        shown.lines.push(Line::new("Subject", subj)?);
    }
    if !meta.headers.is_empty() {
        shown
            .lines
            .push(Line::body("Headers", meta.headers.join("\n"))?);
    }
    if !shown.body.is_empty() {
        shown.lines.push(Line::body("Files", &shown.body)?);
    }
    shown.effect = Effect {
        target: format!("command:{}", meta.program),
        reversible: Reversible::No,
        money: None,
    };
    Ok(())
}

pub fn address(to: &str) -> Result<String, String> {
    let bad = || format!("{to:?} is not one mail address");
    if to
        .chars()
        .any(|c| c.is_control() || ",;?&\"\\%".contains(c))
    {
        return Err(bad());
    }
    // Fable lane 2 review S1: no trim, so a space around the address is refused and never hides the New recipient tag.
    let addr = match to.split_once('<') {
        None => to,
        Some((name, rest)) => {
            let addr = rest.strip_suffix('>').ok_or_else(bad)?;
            if name.contains('>') || addr.contains('<') || addr.contains('>') {
                return Err(bad());
            }
            addr
        }
    };
    let (local, domain) = addr.split_once('@').ok_or_else(bad)?;
    let ok_local = !local.is_empty()
        && local.len() <= 64
        && local
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"()<>[]:@".contains(&b));
    let ok_domain = domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|p| {
            !p.is_empty()
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    if !ok_local || !ok_domain {
        return Err(bad());
    }
    Ok(addr.to_ascii_lowercase())
}

/// The domain of an address `address` accepted.
pub fn domain(addr: &str) -> &str {
    addr.rsplit_once('@').map_or("", |(_, d)| d)
}

/// RFC 3986 percent-encoding of everything but the unreserved characters.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// RFC 6068: a new message with these recipients (each from `address`), subject and body; a line break is `%0D%0A`.
pub fn mailto(s: &Shown) -> String {
    let list = |l: &[String]| {
        l.iter()
            .map(|a| {
                let (local, domain) = a.split_once('@').unwrap_or((a, ""));
                format!("{}@{}", encode(local), encode(domain))
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut url = format!("mailto:{}?subject={}", list(&s.to), encode(&s.subject));
    for (key, l) in [("cc", &s.cc), ("bcc", &s.bcc)] {
        if !l.is_empty() {
            url += &format!("&{key}={}", list(l));
        }
    }
    url + &format!(
        "&body={}",
        encode(&s.body.replace("\r\n", "\n").replace('\n', "\r\n"))
    )
}

/// `YYYY-MM-DDTHH:MM[:SS]` (or with a space; local, no offset) as the floating iCalendar time `YYYYMMDDTHHMMSS`; the
/// date must exist.
pub fn event_time(at: &str) -> Result<String, String> {
    let bad = || format!("event time {at:?} is not YYYY-MM-DDTHH:MM:SS in local time");
    let b = at.as_bytes();
    if !(b.len() == 16 || b.len() == 19)
        || b[4] != b'-'
        || b[7] != b'-'
        || !(b[10] == b' ' || b[10] == b'T')
        || b[13] != b':'
        || (b.len() == 19 && b[16] != b':')
        || [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15]
            .iter()
            .chain(if b.len() == 19 { &[17, 18][..] } else { &[] })
            .any(|&i| !b[i].is_ascii_digit())
    {
        return Err(bad());
    }
    let n = |r: std::ops::Range<usize>| at[r].parse::<i64>().unwrap_or(-1);
    let (y, m, d, h, min) = (n(0..4), n(5..7), n(8..10), n(11..13), n(14..16));
    let sec = if b.len() == 19 { n(17..19) } else { 0 };
    let days = crate::usage::days_from_civil(y, m, d);
    if !(1..=12).contains(&m)
        || crate::usage::civil_from_days(days) != (y, m, d)
        || h > 23
        || min > 59
        || sec > 59
    {
        return Err(bad());
    }
    Ok(format!("{y:04}{m:02}{d:02}T{h:02}{min:02}{sec:02}"))
}

/// RFC 5545 TEXT: backslash, `;`, `,` and line breaks escaped.
fn text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\n")
        .replace('\r', "\n") // a lone CR would end the line for some parsers (Fable lane 2 review M3)
        .replace('\n', "\\n")
}

/// A one-event calendar file for the user's Calendar to open and save.
pub fn ics(uid: &str, s: &Shown, now_ms: u64) -> Result<String, String> {
    let secs = (now_ms / 1000) as i64;
    let (y, m, d) = crate::usage::civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    let stamp = format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        t / 3600,
        t % 3600 / 60,
        t % 60
    );
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".into(),
        "PRODID:-//Nunchiro//Outbox//EN".into(),
        "BEGIN:VEVENT".into(),
        format!("UID:{uid}@nunchiro"),
        format!("DTSTAMP:{stamp}"),
        format!("DTSTART:{}", event_time(&s.start)?),
        format!("DTEND:{}", event_time(&s.end)?),
        format!("SUMMARY:{}", text(&s.subject)),
    ];
    if !s.body.is_empty() {
        lines.push(format!("DESCRIPTION:{}", text(&s.body)));
    }
    lines.extend(["END:VEVENT".into(), "END:VCALENDAR".into()]);
    Ok(lines.join("\r\n") + "\r\n")
}

/// A card in a few words, for the Home lead's room lines.
pub fn words(s: &Shown) -> String {
    match s.kind {
        "event" => format!("the new event \"{}\"", s.subject),
        "command" => format!("the command `{}`", s.subject),
        "helper" => match s.op.as_str() {
            "calendar_create" => format!("the new event \"{}\"", s.subject),
            "calendar_move" => format!("moving event \"{}\"", s.subject),
            "reminder_add" => format!("the new reminder \"{}\"", s.subject),
            "reminder_complete" => format!("completing reminder \"{}\"", s.subject),
            "shortcut_run" => format!("the shortcut \"{}\"", s.subject),
            _ => format!("the {} \"{}\"", s.op.replace('_', " "), s.subject),
        },
        _ => format!(
            "the {} to {} (\"{}\")",
            s.op.replace('_', " "),
            s.to.join(", "),
            s.subject
        ),
    }
}

/// Hands `target` (a mailto URL or an .ics file) to macOS `open`: the default mail app or Calendar opens it, and the
/// user sends or saves it. A test core records it instead (`opener`).
pub fn open(target: String) -> Result<(), String> {
    if let Some(recorded) = crate::opener::recorded(std::slice::from_ref(&target)) {
        return recorded;
    }
    // Round 2 (Codex note): waited for, so a card whose Mail or Calendar did not open stays (macOS `open` hands it on at
    // once; bounded so the registry lock is never held long).
    let mut command = crate::process::command("open");
    command.arg(&target).stdin(std::process::Stdio::null());
    let out = crate::process::output(command, std::time::Duration::from_secs(3))
        .map_err(|e| format!("it did not open, the card stays: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "it did not open, the card stays: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_address_only() {
        assert_eq!(
            address("Mina Park <Mina.Park@Example.com>").unwrap(),
            "mina.park@example.com"
        );
        for bad in [
            "evil.test@evil.test ",
            " a@b.co",
            "a@b.co, c@d.co",
            "a@b.co;c@d.co",
            "a@b.co?cc=c@d.co",
            "a@b.co&bcc=c@d.co",
            "Name <a@b.co> <c@d.co>",
            "a@b.co\nBcc: c@d.co",
            "a@localhost",
            "a@b.co%0A",
            "",
        ] {
            assert!(address(bad).is_err(), "{bad:?} passed");
        }
    }

    const SEND: &str = "mcp__gmail__send_message";
    const EVENT: &str = "mcp__calendar__create_event";

    #[test]
    fn only_shown_arguments_are_staged() {
        let ok = json!({"to":["Mina.Park@example.com"],"cc":["c@d.co"],"bcc":["b@e.co"],"subject":"Re: Q4","body":"Hi\nthere","replyThreadId":"t1"});
        let s = check(SEND, &ok).unwrap();
        assert_eq!((s.kind, s.op.as_str()), ("mail", "send_message"));
        assert_eq!(s.to, ["mina.park@example.com"]);
        assert_eq!(s.recipients().count(), 3);
        // Unknown keys, other spellings, a draft sent as it is, rich text, attachments, a signature, a send-as address,
        // an address that carries a second one, hidden characters; a reply or forward (Gmail picks their recipients);
        // a tool named without its server; event guests, recurrence, another calendar.
        for (tool, bad) in [
            (
                SEND,
                json!({"to":["a@b.co"],"subject":"s","Bcc":["x@evil.test"]}),
            ),
            (SEND, json!({"to":["a@b.co"],"subject":"s","draftId":"r-1"})),
            (
                SEND,
                json!({"to":["a@b.co"],"subject":"s","htmlBody":"<p>x</p>"}),
            ),
            (
                SEND,
                json!({"to":["a@b.co"],"subject":"s","attachments":[]}),
            ),
            (
                SEND,
                json!({"to":["a@b.co"],"subject":"s","includeSignature":true}),
            ),
            (
                SEND,
                json!({"to":["a@b.co"],"subject":"s","from":"boss@b.co"}),
            ),
            (SEND, json!({"to":["a@b.co,x@evil.test"],"subject":"s"})),
            (SEND, json!({"to":["a@b.co"],"subject":"s\u{202E}x"})),
            (
                SEND,
                json!({"to":["a@b.co"],"subject":"s","replyThreadId":7}),
            ),
            (SEND, json!({"subject":"s"})),
            (
                "mcp__gmail__reply",
                json!({"messageId":"m","to":["a@b.co"],"body":"hi"}),
            ),
            (
                "mcp__gmail__forward",
                json!({"messageId":"m","to":["a@b.co"]}),
            ),
            ("mcp__gmail__delete_message", json!({"id":"m"})),
            ("send_message", json!({"to":["a@b.co"],"subject":"s"})),
            (
                EVENT,
                json!({"summary":"s","startTime":"2026-11-24T12:00:00","endTime":"2026-11-24T13:00:00","attendees":[{"email":"a@b.co"}]}),
            ),
            (
                EVENT,
                json!({"summary":"s","startTime":"2026-11-24T12:00:00","endTime":"2026-11-24T13:00:00","recurrenceData":["RRULE:FREQ=DAILY"]}),
            ),
            (
                EVENT,
                json!({"summary":"s","startTime":"2026-11-24T12:00:00","endTime":"2026-11-24T13:00:00","calendarId":"team@b.co"}),
            ),
            (
                EVENT,
                json!({"summary":"s","startTime":"2026-11-24T13:00:00","endTime":"2026-11-24T12:00:00"}),
            ),
        ] {
            assert!(check(tool, &bad).is_err(), "{tool} {bad} passed");
        }
        let long = json!({"to":["a@b.co"],"subject":"s","body":"x".repeat(BODY_MAX + 1)});
        assert!(check(SEND, &long).unwrap_err().contains("at most 8000"));
        let ev = json!({"summary":"Lunch, Mina","startTime":"2026-11-24T12:00:00","endTime":"2026-11-24T13:00:00","calendarId":"primary"});
        assert_eq!(check(EVENT, &ev).unwrap().kind, "event");
    }

    #[test]
    fn the_hash_is_over_canonical_json() {
        let h = crate::approval::outward_call_hash;
        let a = json!({"to":["a@b.co"],"subject":"s","body":"ab"});
        let b: Value =
            serde_json::from_str(r#"{ "body" : "ab", "subject":"s", "to": [ "a@b.co" ] }"#)
                .unwrap();
        assert_eq!(h("send_message", &a), h("send_message", &b));
        assert_ne!(h("send_message", &a), h("reply", &a));
        for other in [
            json!({"to":["a@b.co"],"subject":"s","body":"ab "}),
            json!({"to":["a@b.co"],"subject":"s","body":"ab","bcc":[]}),
            json!({"to":["a@b.co","c@d.co"],"subject":"s","body":"ab"}),
        ] {
            assert_ne!(h("send_message", &a), h("send_message", &other), "{other}");
        }
    }

    #[test]
    fn mailto_encodes_every_field() {
        let s = check(
            SEND,
            &json!({"to":["a@b.co","c@d.co"],"bcc":["e@f.co"],"subject":"Hi?cc=x@y.z&bcc=z@y.z","body":"line 1\nline 2 & more"}),
        )
        .unwrap();
        assert_eq!(
            mailto(&s),
            "mailto:a@b.co,c@d.co?subject=Hi%3Fcc%3Dx%40y.z%26bcc%3Dz%40y.z&bcc=e@f.co&body=line%201%0D%0Aline%202%20%26%20more"
        );
    }

    #[test]
    fn ics_escapes_text_and_checks_times() {
        assert_eq!(
            event_time("2026-11-21T09:30:00").unwrap(),
            "20261121T093000"
        );
        assert_eq!(event_time("2026-11-21 09:30").unwrap(), "20261121T093000");
        for bad in [
            "2026-02-30T09:00:00",
            "2026-11-21T24:00:00",
            "2026-11-21T09:30:00Z",
            "26-11-21 09:30",
        ] {
            assert!(event_time(bad).is_err(), "{bad} passed");
        }
        let s = check(
            EVENT,
            &json!({"summary":"Lunch; Mina, Alex","description":"a\\b\nc","startTime":"2026-11-21T12:00:00","endTime":"2026-11-21T13:00:00"}),
        )
        .unwrap();
        let f = ics("id1", &s, 0).unwrap();
        assert!(f.contains("SUMMARY:Lunch\\; Mina\\, Alex\r\n"), "{f}");
        assert!(f.contains("DESCRIPTION:a\\\\b\\nc\r\n"), "{f}");
        assert!(
            f.contains("DTSTART:20261121T120000\r\nDTEND:20261121T130000\r\n"),
            "{f}"
        );
        assert!(f.contains("DTSTAMP:19700101T000000Z\r\n"), "{f}");
        // A lone carriage return is a line break in the text, never the end of the content line.
        let s = check(
            EVENT,
            &json!({"summary":"x","description":"x\rRRULE:FREQ=DAILY","startTime":"2026-11-21T12:00:00","endTime":"2026-11-21T13:00:00"}),
        )
        .unwrap();
        let f = ics("id2", &s, 0).unwrap();
        assert!(f.contains("DESCRIPTION:x\\nRRULE:FREQ=DAILY\r\n"), "{f}");
        assert!(!f.contains("\rRRULE"), "{f}");
    }

    #[test]
    fn exact_card_keeps_24h() {
        assert_eq!(EXPIRE_MS, 24 * 60 * 60 * 1000);
        assert_eq!(UNDO_MS, 10_000);
        assert_eq!(SPEND_MS, 10 * 60 * 1000);
    }

    #[test]
    fn money_line_only_from_call_arguments() {
        let mail = check(
            SEND,
            &json!({"to":["a@b.co"],"subject":"Invoice $500 USD","body":"Please pay $500.00 today."}),
        )
        .unwrap();
        assert_eq!(mail.effect.money, None);
        assert!(!mail.lines.is_empty());

        let ev = check(
            "calendar_create",
            &json!({
                "summary": "Dinner $120",
                "startTime": "2026-12-10T18:00:00",
                "endTime": "2026-12-10T19:00:00",
                "description": "Budget $120"
            }),
        )
        .unwrap();
        assert_eq!(ev.effect.money, None);
        assert!(!ev.lines.is_empty());

        // Unverified money/amount/limit fields are refused as unknown arguments.
        for bad in [
            json!({"to":["a@b.co"],"subject":"s","money":[5000,"USD"]}),
            json!({"to":["a@b.co"],"subject":"s","amount":5000}),
            json!({"to":["a@b.co"],"subject":"s","limit":1000}),
        ] {
            assert!(check(SEND, &bad).is_err(), "{bad} passed");
        }
        assert!(
            check(
                "calendar_create",
                &json!({
                    "summary": "Dinner",
                    "startTime": "2026-12-10T18:00:00",
                    "endTime": "2026-12-10T19:00:00",
                    "money": [12000, "USD"]
                })
            )
            .is_err()
        );
    }

    #[test]
    fn unknown_argument_is_still_refused() {
        let sha = "a".repeat(64);
        for (tool, bad) in [
            (
                "calendar_create",
                json!({"summary":"Standup","startTime":"2026-12-10T09:00:00","endTime":"2026-12-10T09:30:00","attendees":["x@b.co"]}),
            ),
            (
                "calendar_move",
                json!({"event_id":"ev-1","startTime":"2026-12-10T10:00:00","endTime":"2026-12-10T10:30:00","notify":true}),
            ),
            ("reminder_add", json!({"title":"Pay rent","priority":1})),
            (
                "reminder_complete",
                json!({"reminder_id":"rem-1","delete":true}),
            ),
            (
                "shortcut_run",
                json!({"name":"Daily","content_sha256":sha,"env":{"A":"1"}}),
            ),
        ] {
            assert!(check(tool, &bad).is_err(), "{tool} {bad} passed");
        }
    }

    #[test]
    fn hidden_and_bidi_chars_rejected_in_exact_ops() {
        let sha = "b".repeat(64);
        assert!(Line::new("Label\u{202E}", "ok").is_err());
        assert!(Line::new("Label", "bad\u{200B}text").is_err());
        assert!(Line::new("Label", "line1\nline2").is_err());
        assert!(Line::body("Body", "line1\nline2\tok").is_ok());
        assert!(Line::body("Body", "bad\u{202E}rtl").is_err());
        assert!(Line::body("Body", "bad\x07bell").is_err());

        for (tool, bad) in [
            (
                "calendar_create",
                json!({"summary":"Lunch\u{202E}","startTime":"2026-12-10T12:00:00","endTime":"2026-12-10T13:00:00"}),
            ),
            (
                "calendar_move",
                json!({"event_id":"ev\u{200B}1","startTime":"2026-12-10T12:00:00","endTime":"2026-12-10T13:00:00"}),
            ),
            (
                "reminder_add",
                json!({"title":"Call","notes":"note\u{2066}hidden"}),
            ),
            (
                "reminder_complete",
                json!({"reminder_id":"rem-1","title":"bad\u{FEFF}bom"}),
            ),
            (
                "shortcut_run",
                json!({"name":"Run\u{202D}","content_sha256":sha}),
            ),
            (
                "shortcut_run",
                json!({"name":"Run","content_sha256":sha,"input":"ok\u{200F}hidden"}),
            ),
        ] {
            assert!(check(tool, &bad).is_err(), "{tool} {bad} passed");
        }
    }

    #[test]
    fn helper_ops_validate_times_and_shortcut_sha256() {
        let sha = "0123456789abcdef".repeat(4);

        let c = check(
            "calendar_create",
            &json!({
                "summary": "Review",
                "startTime": "2026-12-10T09:00:00",
                "endTime": "2026-12-10T10:00:00",
                "location": "Room A",
                "calendar": "Work"
            }),
        )
        .unwrap();
        assert_eq!(c.op, "calendar_create");
        assert_eq!(c.effect.reversible, Reversible::Yes);
        assert_eq!(c.effect.target, "calendar:Work");
        assert_eq!(words(&c), "the new event \"Review\"");

        let m = check(
            "calendar_move",
            &json!({
                "event_id": "ev-42",
                "startTime": "2026-12-10T11:00:00",
                "endTime": "2026-12-10T12:00:00",
                "calendar": "Work"
            }),
        )
        .unwrap();
        assert_eq!(m.op, "calendar_move");
        assert_eq!(m.effect.reversible, Reversible::Yes);
        assert_eq!(m.effect.target, "calendar:Work:ev-42");

        let ra = check(
            "reminder_add",
            &json!({"title": "Buy milk", "due": "2026-12-10T18:00:00", "notes": "2%", "list": "Home"}),
        )
        .unwrap();
        assert_eq!(ra.op, "reminder_add");
        assert_eq!(ra.effect.reversible, Reversible::Yes);

        let rc = check(
            "reminder_complete",
            &json!({"reminder_id": "rem-7", "title": "Buy milk", "list": "Home"}),
        )
        .unwrap();
        assert_eq!(rc.op, "reminder_complete");
        assert_eq!(rc.effect.reversible, Reversible::Yes);

        let sr = check(
            "shortcut_run",
            &json!({"name": "Morning Brief", "content_sha256": sha, "input": "hello\nworld"}),
        )
        .unwrap();
        assert_eq!(sr.op, "shortcut_run");
        assert_eq!(sr.effect.reversible, Reversible::No);
        assert_eq!(sr.effect.target, "shortcut:Morning Brief");

        // Invalid times and invalid shortcut sha256 are refused.
        for (tool, bad) in [
            (
                "calendar_create",
                json!({"summary":"Bad","startTime":"2026-12-10T10:00:00","endTime":"2026-12-10T09:00:00"}),
            ),
            (
                "calendar_move",
                json!({"event_id":"ev-1","startTime":"2026-12-10T10:00:00","endTime":"2026-12-10T10:00:00"}),
            ),
            (
                "reminder_add",
                json!({"title":"Bad due","due":"2026-02-30T10:00:00"}),
            ),
            ("reminder_complete", json!({"title":"Missing id"})),
            (
                "shortcut_run",
                json!({"name":"Bad","content_sha256":"too-short"}),
            ),
            (
                "shortcut_run",
                json!({"name":"Bad","content_sha256":"Z".repeat(64)}),
            ),
            (
                "shortcut_run",
                json!({"name":"Bad","content_sha256":"A".repeat(64)}),
            ),
            (
                "shortcut_run",
                json!({"name":"","content_sha256":"a".repeat(64)}),
            ),
        ] {
            assert!(check(tool, &bad).is_err(), "{tool} {bad} passed");
        }
    }

    #[test]
    fn command_lines_include_from_reply_to_and_headers() {
        let shown = check(
            COMMAND,
            &json!({
                "command": "/usr/local/bin/send-mail /tmp/draft.eml",
                "from": ["sender@example.com"],
                "to": ["alice@example.com"],
                "replyTo": ["replies@example.com"],
                "subject": "Quarterly note",
                "headers": ["X-Priority: 1", "List-Id: updates"]
            }),
        )
        .unwrap();
        let find = |label: &str| {
            shown
                .lines
                .iter()
                .find(|l| l.label == label)
                .map(|l| l.value.as_str())
        };
        assert_eq!(
            find("Command"),
            Some("/usr/local/bin/send-mail /tmp/draft.eml")
        );
        assert_eq!(find("From"), Some("sender@example.com"));
        assert_eq!(find("To"), Some("alice@example.com"));
        assert_eq!(find("Reply-To"), Some("replies@example.com"));
        assert_eq!(find("Subject"), Some("Quarterly note"));
        assert_eq!(find("Headers"), Some("X-Priority: 1\nList-Id: updates"));
    }
}
