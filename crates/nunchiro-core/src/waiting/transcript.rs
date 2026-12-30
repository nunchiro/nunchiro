//! Version-local transcript adapter: only turn/tool records, no credential files.
use crate::api::{AgentKind, Session};
use crate::transcript_record::{self as record, Kind as Record};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
/// A record's turn and tool events. Each carries `at`, when the record was written (epoch ms, from its `timestamp`):
/// the queue reads a transcript after the fact, and a record ends only what was asked before it was written.
pub fn events(kind: AgentKind, v: &Value) -> Vec<(String, Value)> {
    let mut out = events_of(kind, v);
    let at = v["timestamp"].as_str().and_then(|t| {
        let ms = t.get(19..23).filter(|f| f.starts_with('.'));
        let ms = ms.and_then(|f| f[1..].parse::<u64>().ok()).unwrap_or(0);
        Some(u64::try_from(crate::usage::epoch(t)?).ok()? * 1000 + ms)
    });
    if let Some(at) = at {
        for (_, payload) in &mut out {
            payload["at"] = at.into();
        }
    }
    out
}
fn events_of(kind: AgentKind, v: &Value) -> Vec<(String, Value)> {
    match kind {
        AgentKind::Claude => claude_events(v),
        AgentKind::Codex => codex_events(v),
        AgentKind::Shell | AgentKind::Acp => vec![], // V2-4a: an ACP chat comes from `session/update`
    }
}

fn claude_events(v: &Value) -> Vec<(String, Value)> {
    let mut out = vec![];
    let message = &v["message"];
    // Ticket 1094: a background task that ends while a turn runs is told to Claude as a queued command (an
    // attachment record), not as a user record. Missed, the task stayed counted, the turn's Stop was held for
    // it, and the session read as working for the rest of the night.
    if v["type"] == "attachment" && v["attachment"]["type"] == "queued_command" {
        if let Some(id) = task_done(v["attachment"]["prompt"].as_str().unwrap_or("")) {
            out.push(("TaskCompleted".into(), json!({"task_id":id})));
        }
        return out;
    }
    let event = |name: &str| vec![(name.to_string(), json!({}))];
    match record::classify(AgentKind::Claude, v) {
        Record::Injected => {
            if let Some(id) = task_done(&record::claude_text(v)) {
                out.push(("TaskCompleted".into(), json!({"task_id":id})));
            }
            return out;
        }
        // A compaction's summary (Claude Code also compacts a session at its prompt, and no Stop follows) and
        // a "!" command and its output start no turn.
        Record::CompactSummary | Record::Shell => return out,
        // A slash command's own records, in a user record (Claude 2.1.329) or a system `local_command` record;
        // a skill's first line can be its `<command-message>`.
        // Its `promptId` is the hook's id, as a prompt's is; a command that only opens a dialog has none.
        Record::Command => {
            let named = v["promptId"].as_str().map(|id| json!({"prompt_id":id}));
            return vec![("CommandSubmit".into(), named.unwrap_or_else(|| json!({})))];
        }
        // A command's answer, or the compaction /compact asked for, ends the command state.
        Record::CommandOutput | Record::Boundary => return event("CommandDone"),
        // Claude's own record of an interrupt ends the turn; it is not a new prompt.
        Record::Interrupt => return event("Interrupted"),
        Record::TurnEnd => return event("Stop"),
        class @ (Record::Prompt | Record::SkillPrompt | Record::ToolResult) => {
            if let Some(id) = v["toolUseResult"]["backgroundTaskId"].as_str().or_else(|| {
                v["toolUseResult"]["agentId"]
                    .as_str()
                    .filter(|_| v["toolUseResult"]["isAsync"] == true)
            }) {
                out.push(("BackgroundStarted".into(), json!({"task_id":id})));
            }
            let name = if class == Record::ToolResult {
                "ToolResult"
            } else {
                "UserPromptSubmit"
            };
            // The hook's id of this turn. Claude's own records (`isMeta`) repeat the id of a turn, also after its end,
            // so they name none; a Claude that writes no `promptId` leaves the record's own id.
            let turn = match v["promptId"].is_string() {
                true if v["isMeta"] == true => &Value::Null,
                true => &v["promptId"],
                false => &v["uuid"],
            };
            out.push((name.into(), json!({"prompt_id":turn})));
        }
        Record::Other => {}
    }
    if let Some(content) = message["content"].as_array() {
        for c in content {
            if c["type"] == "tool_use" && c["name"] == "AskUserQuestion" {
                out.push((
                    "Question".into(),
                    json!({"tool_name":c["name"],"tool_input":c["input"]}),
                ));
            }
        }
    }
    if v["type"] == "assistant"
        && v["isSidechain"] != true
        && v["isVirtual"] != true
        && message["model"] != "<synthetic>"
    {
        out.push(("Assistant".into(), json!({})));
    }
    // Ticket 1056: Code Mode writes each shell call a script makes as a virtual record with stop_reason
    // "stop_sequence" in the middle of the turn. Read as a Stop, it ended the turn early; the real Stop then
    // counted nothing, and the send queue waited for a finished turn for ever.
    if v["isVirtual"] != true
        && ["end_turn", "max_tokens", "stop_sequence", "refusal"]
            .iter()
            .any(|r| message["stop_reason"] == *r)
    {
        // As the Stop hook names it: the words that this record brings itself. A subagent's are not the session's.
        let said = (v["isSidechain"] != true).then(|| record::claude_text(v));
        let payload = json!({"last_assistant_message":said,"message_id":message["id"]});
        out.push(("Stop".into(), payload));
    }
    out
}

fn codex_events(v: &Value) -> Vec<(String, Value)> {
    let mut out = vec![];
    let p = &v["payload"];
    let event = match record::classify(AgentKind::Codex, v) {
        Record::TurnEnd => Some("Stop"),
        Record::Interrupt => Some("Interrupted"),
        Record::Boundary => Some("CommandDone"),
        _ => {
            (v["type"] == "event_msg" && p["type"] == "task_started").then_some("UserPromptSubmit")
        }
    };
    if let Some(event) = event {
        let said = &p["last_agent_message"];
        let payload = json!({"turn_id":p["turn_id"],"last_assistant_message":said});
        out.push((event.into(), payload));
    }
    if v["type"] == "response_item"
        && p["type"] == "function_call"
        && (p["name"] == "request_user_input" || p["name"] == "request_user_input_async")
    {
        let input = p["arguments"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or(Value::Null);
        out.push((
            "Question".into(),
            json!({"tool_name":p["name"],"tool_input":input,"tool_use_id":p["call_id"]}),
        ));
    }
    if v["type"] == "response_item" && p["type"] == "function_call_output" {
        // Ticket 691: only an accepted `request_user_input_async` leaves its question open.
        let output = p["output"]
            .as_str()
            .or_else(|| p["output"]["content"].as_str());
        let open = output.and_then(|o| serde_json::from_str::<Value>(o).ok())
            == Some(json!({"accepted": true}));
        out.push((
            "ToolResult".into(),
            json!({"tool_use_id":p["call_id"],"open":open}),
        ));
    }
    // Ticket 691: the answer to `request_user_input_async` arrives as a user message, maybe mid-turn.
    if record::classify(AgentKind::Codex, v) == Record::Prompt {
        out.push(("Answered".into(), json!({})));
    }
    out
}
/// The task id of a `<task-notification>` that says its background task ended.
fn task_done(text: &str) -> Option<&str> {
    fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
        let start = format!("<{name}>");
        let end = format!("</{name}>");
        text.split_once(&start)?.1.split_once(&end).map(|(v, _)| v)
    }
    if !text.trim_start().starts_with("<task-notification>") {
        return None;
    }
    let id = tag(text, "task-id")?;
    matches!(tag(text, "status"), Some("completed" | "failed" | "killed")).then_some(id)
}
/// The folder the session's agent writes its transcripts in: a confined Codex Home seat's own Codex home (Codex runs
/// there with a copy of the sign-in, never in the account folder), else the account folder, else "Your own".
fn data_root(session: &Session) -> Option<PathBuf> {
    match &session.codex_home {
        Some(seat) if session.kind == AgentKind::Codex => Some(seat.clone()),
        _ => crate::accounts::config_home(session.kind, session.config_dir.as_deref()), // v2-2b
    }
}
/// A confined Codex seat's own Codex home, which the seat itself writes.
fn seat_home(session: &Session) -> Option<&Path> {
    (session.kind == AgentKind::Codex)
        .then_some(session.codex_home.as_deref())
        .flatten()
}
/// `path` when it is a file in a real folder under the seat's `sessions`, checked without following a link: the seat
/// could plant one there to a transcript it may not read. The seat home itself is the core's (spelled as given or
/// resolved, since Codex may report either).
fn in_seat_sessions(seat: &Path, path: &Path) -> Result<PathBuf, String> {
    let outside = || "transcript outside session data root".to_string();
    let real = seat.canonicalize().map_err(|e| e.to_string())?;
    let rel = [seat, real.as_path()]
        .iter()
        .find_map(|root| path.strip_prefix(root.join("sessions")).ok())
        .ok_or_else(outside)?;
    let parts: Vec<_> = rel.components().collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(outside());
    }
    let mut cur = real.join("sessions");
    let real_dir = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    if !real_dir(&cur) {
        return Err(outside());
    }
    for (i, part) in parts.iter().enumerate() {
        cur.push(part);
        let ok = match i + 1 == parts.len() {
            true => fs::symlink_metadata(&cur).is_ok_and(|m| m.is_file()),
            false => real_dir(&cur),
        };
        if !ok {
            return Err(outside());
        }
    }
    Ok(cur)
}
/// macOS refuses a link in any part of the path, the last one included, at the open itself (macOS 11 and later). It
/// takes no `O_NOFOLLOW` beside it (EINVAL). Seat homes exist only under Seatbelt, so no other system reads one.
#[cfg(target_os = "macos")]
const NOFOLLOW_ANY: libc::c_int = libc::O_NOFOLLOW_ANY;
#[cfg(not(target_os = "macos"))]
const NOFOLLOW_ANY: libc::c_int = libc::O_NOFOLLOW;
/// Opens a transcript to read, never through a link at its end and never blocking on a FIFO. In a seat home (`seat`) no
/// part of the path may be a link either: a check before the open leaves a moment in which the seat swaps a folder for
/// one, so the open itself refuses it. The path must then be the resolved one `validate_path` or `locate` returns.
pub(crate) fn open_transcript(path: &Path, seat: bool) -> std::io::Result<fs::File> {
    let nofollow = if seat { NOFOLLOW_ANY } else { libc::O_NOFOLLOW };
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | nofollow)
        .open(path)
}
/// `open_transcript` for this session's own transcript.
pub(crate) fn open_session(session: &Session, path: &Path) -> std::io::Result<fs::File> {
    open_transcript(path, in_seat(session))
}
/// Whether the session's transcripts are in a confined seat's own Codex home, read with no link in any path part.
pub(crate) fn in_seat(session: &Session) -> bool {
    seat_home(session).is_some()
}
/// Whether a rollout's first line names conversation `id` run in `cwd`; None when it cannot be read.
fn rollout_names(file: fs::File, id: &str, cwd: &Path) -> Option<bool> {
    use std::io::BufRead;
    let mut first = String::new();
    std::io::BufReader::new(file.take(65536))
        .read_line(&mut first)
        .ok()?;
    let v: Value = serde_json::from_str(&first).ok()?;
    Some(
        v["type"] == "session_meta"
            && v["payload"]["id"] == id
            && v["payload"]["cwd"].as_str().map(Path::new) == Some(cwd),
    )
}
/// `locate` in a seat home, walked by folder descriptor: a folder the seat swaps for a link during the walk is never
/// followed, and the first line read is the file opened. The path is built on the resolved seat home, so a later
/// `open_transcript` with no link in any part reaches the same file or fails.
fn locate_in_seat(seat: &Path, id: &str, cwd: &Path) -> Result<Option<PathBuf>, String> {
    use std::os::unix::ffi::OsStrExt;
    let Some(root) = there(seat.canonicalize())? else {
        return Ok(None);
    };
    let root = root.join("sessions");
    let top = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC | NOFOLLOW_ANY)
        .open(&root);
    let Some(top) = there(top)? else {
        return Ok(None);
    };
    let wanted = format!("{id}.jsonl");
    let mut dirs = vec![(top, root)];
    let (mut found, mut visited) = (vec![], 0);
    while let Some((dir, path)) = dirs.pop() {
        for (name, kind) in crate::dirfd::entries(&dir, 20001, |_| true)? {
            visited += 1;
            if visited > 20000 {
                return Err(TOO_MANY.into());
            }
            let matches = name.to_bytes().ends_with(wanted.as_bytes());
            if !(kind == libc::DT_DIR
                || kind == libc::DT_UNKNOWN
                || (kind == libc::DT_REG && matches))
            {
                continue;
            }
            let file = crate::dirfd::open_at(&dir, &name, libc::O_RDONLY | libc::O_NONBLOCK, 0)
                .map_err(|e| e.to_string())?;
            let ty = file.metadata().map_err(|e| e.to_string())?.file_type();
            let here = path.join(std::ffi::OsStr::from_bytes(name.to_bytes()));
            if ty.is_dir() {
                dirs.push((file, here));
            } else if ty.is_file()
                && matches
                && rollout_names(file, id, cwd).ok_or(NO_FIRST_LINE)?
            {
                found.push(here);
            }
        }
    }
    the_one(found)
}
const TOO_MANY: &str = "too many files";
const NO_FIRST_LINE: &str = "a record of this conversation has no readable first line";
/// What a search opens first: None when it is not there.
fn there<T>(got: std::io::Result<T>) -> Result<Option<T>, String> {
    match got {
        Ok(got) => Ok(Some(got)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
fn the_one(mut found: Vec<PathBuf>) -> Result<Option<PathBuf>, String> {
    match found.len() {
        0 | 1 => Ok(found.pop()),
        _ => Err("two records name this conversation".into()),
    }
}
/// `search` for a caller that only wants the path.
pub fn locate(session: &Session) -> Option<PathBuf> {
    search(session).ok().flatten()
}
/// The session's transcript. None: there is no record. An error: the search could not read everything, or met two
/// records, so it proves nothing. A record it met on the way is not taken then: another one could be in the unread part.
pub(crate) fn search(session: &Session) -> Result<Option<PathBuf>, String> {
    let (Some(id), Some(root)) = (session.agent_session_id.as_ref(), data_root(session)) else {
        return Ok(None);
    };
    match session.kind {
        AgentKind::Claude => {
            let cwd = session
                .cwd
                .to_string_lossy()
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_string()
                    } else {
                        "-".into()
                    }
                })
                .collect::<String>();
            Ok(Some(
                root.join("projects").join(cwd).join(format!("{id}.jsonl")),
            ))
        }
        AgentKind::Codex => {
            // A seat writes its own Codex home: no link it plants there is ever walked.
            if let Some(seat) = seat_home(session) {
                return locate_in_seat(seat, id, &session.cwd);
            }
            let top = root.join("sessions");
            if there(fs::metadata(&top))?.is_none() {
                return Ok(None);
            }
            let mut dirs = vec![top];
            let mut found = vec![];
            let mut visited = 0;
            let told = |e: std::io::Error| e.to_string();
            while let Some(dir) = dirs.pop() {
                for entry in fs::read_dir(dir).map_err(told)? {
                    let entry = entry.map_err(told)?;
                    visited += 1;
                    if visited > 20000 {
                        return Err(TOO_MANY.into());
                    }
                    let ty = entry.file_type().map_err(told)?;
                    if ty.is_dir() {
                        dirs.push(entry.path());
                    } else if ty.is_file()
                        && entry
                            .file_name()
                            .to_str()
                            .is_some_and(|n| n.ends_with(&format!("{id}.jsonl")))
                        && rollout_names(
                            fs::File::open(entry.path()).map_err(told)?,
                            id,
                            &session.cwd,
                        )
                        .ok_or(NO_FIRST_LINE)?
                    {
                        found.push(entry.path());
                    }
                }
            }
            the_one(found)
        }
        AgentKind::Shell | AgentKind::Acp => Ok(None),
    }
}
/// Cursor, skipped-line count and event effects commit together in the queue.
pub struct Batch {
    pub key: String,
    pub end: u64,
    pub records: Vec<Value>,
    pub skipped: u64,
    pub discarding: bool,
}
pub fn read(
    path: &Path,
    previous_key: &str,
    offset: u64,
) -> Result<Option<(String, u64, Vec<Value>)>, String> {
    Ok(read_batch(path, previous_key, offset, false)?.map(|b| (b.key, b.end, b.records)))
}
pub fn read_batch(
    path: &Path,
    previous_key: &str,
    offset: u64,
    discarding: bool,
) -> Result<Option<Batch>, String> {
    read_batch_at(path, false, previous_key, offset, discarding)
}
/// `read_batch` of this session's transcript: in a seat home through no link in any part of the path.
pub(crate) fn read_session_batch(
    session: &Session,
    path: &Path,
    previous_key: &str,
    offset: u64,
    discarding: bool,
) -> Result<Option<Batch>, String> {
    read_batch_at(
        path,
        seat_home(session).is_some(),
        previous_key,
        offset,
        discarding,
    )
}
fn read_batch_at(
    path: &Path,
    seat: bool,
    previous_key: &str,
    offset: u64,
    discarding: bool,
) -> Result<Option<Batch>, String> {
    let file = match open_transcript(path, seat) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    read_batch_from(&file, path, previous_key, offset, discarding)
}
/// The next batch of a transcript already open, so a reader that keyed the file reads that same file even if the
/// agent renames a new one over its path meanwhile.
pub fn read_batch_from(
    mut file: &fs::File,
    path: &Path,
    previous_key: &str,
    offset: u64,
    mut discarding: bool,
) -> Result<Option<Batch>, String> {
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("transcript is not a regular file".into());
    }
    let key = format!("{}:{}:{}", path.display(), meta.dev(), meta.ino());
    let offset = if key == previous_key && offset <= meta.len() {
        offset
    } else {
        discarding = false;
        0
    };
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![];
    file.take(1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let Some(last) = bytes.iter().rposition(|b| *b == b'\n') else {
        return if !bytes.is_empty() && (discarding || bytes.len() == 1024 * 1024) {
            Ok(Some(Batch {
                key,
                end: offset + bytes.len() as u64,
                records: vec![],
                skipped: u64::from(!discarding),
                discarding: true,
            }))
        } else {
            Ok(None)
        };
    };
    let mut records = vec![];
    let mut skipped = 0;
    for line in bytes[..=last].split(|b| *b == b'\n') {
        if discarding {
            discarding = false;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        match serde_json::from_slice(line) {
            Ok(record) => records.push(record),
            Err(_) => skipped += 1,
        }
    }
    Ok(Some(Batch {
        key,
        end: offset + last as u64 + 1,
        records,
        skipped,
        discarding: false,
    }))
}

/// Expected Claude project folder (`<data_root>/projects/<slug>`) for `session`.
pub(crate) fn claude_project_dir(session: &Session) -> Result<PathBuf, String> {
    let cwd = session
        .cwd
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>();
    Ok(data_root(session)
        .ok_or("HOME missing")?
        .join("projects")
        .join(cwd))
}

/// Validates a hook's `transcript_path`, allowing a Claude `SessionStart` transcript that has not
/// been written to disk yet when its filename is `<id>.jsonl` inside the canonical Claude project dir.
pub fn validate_pending_path(session: &Session, path: &Path) -> Result<Option<PathBuf>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && session.kind == AgentKind::Claude => {
            let id = session
                .agent_session_id
                .as_deref()
                .ok_or("transcript identity is not known")?;
            if !path.is_absolute()
                || path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                return Err("invalid transcript path".into());
            }
            if path.file_name().and_then(|n| n.to_str()) != Some(&format!("{id}.jsonl")) {
                return Err("transcript conversation mismatch".into());
            }
            let expected = claude_project_dir(session)?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let raw_parent = path.parent().ok_or("invalid transcript path")?;
            if !fs::symlink_metadata(raw_parent).is_ok_and(|m| m.is_dir()) {
                return Err("transcript outside session data root".into());
            }
            let parent = raw_parent.canonicalize().map_err(|e| e.to_string())?;
            if parent != expected {
                return Err("transcript outside session data root".into());
            }
            Ok(None)
        }
        // Codex makes its file at the first turn, after this hook: the id counts, and the file is searched for later.
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                && session.kind == AgentKind::Codex
                && path.is_absolute()
                && names_codex_conversation(session, path) =>
        {
            Ok(None)
        }
        _ => validate_path(session, path).map(Some),
    }
}

/// Whether `path` is named as Codex names the file of the session's conversation: `rollout-<time>-<id>.jsonl`.
fn names_codex_conversation(session: &Session, path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str());
    session
        .agent_session_id
        .as_deref()
        .zip(name)
        .is_some_and(|(id, n)| n.starts_with("rollout-") && n.ends_with(&format!("-{id}.jsonl")))
}

/// Whether `candidate_id` already has a Claude transcript on disk that is a symlink or predates `session.started_at`.
pub(crate) fn claude_transcript_predates_session(session: &Session, candidate_id: &str) -> bool {
    claude_transcript_age(session, candidate_id) == Some(true)
}

/// The same, and `None` when nothing tells it: no transcript, or no creation time.
pub(crate) fn claude_transcript_age(session: &Session, candidate_id: &str) -> Option<bool> {
    let dir = claude_project_dir(session).ok()?;
    let path = dir.join(format!("{candidate_id}.jsonl"));
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(true),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Some(true);
            }
            let Some(started_at) = session.started_at else {
                return Some(true);
            };
            older_than_run(meta.created(), meta.modified(), started_at)
        }
    }
}

/// A file system can give no creation time. A file that was written to since the run began does not tell its age then.
pub(crate) fn older_than_run(
    created: std::io::Result<std::time::SystemTime>,
    modified: std::io::Result<std::time::SystemTime>,
    started_at: u64,
) -> Option<bool> {
    let predates = |st: &std::time::SystemTime| {
        st.duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
            .is_none_or(|ms| ms < started_at)
    };
    if modified.as_ref().map_or(true, predates) {
        return Some(true);
    }
    created.ok().map(|created| predates(&created))
}

/// Hooks may name only this conversation's transcript inside its agent data root.
pub fn validate_path(session: &Session, path: &Path) -> Result<PathBuf, String> {
    let id = session
        .agent_session_id
        .as_deref()
        .ok_or("transcript identity is not known")?;
    if !path.is_absolute() || path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
        return Err("invalid transcript path".into());
    }
    if let Some(seat) = seat_home(session) {
        if !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(&format!("{id}.jsonl")))
        {
            return Err("transcript conversation mismatch".into());
        }
        return in_seat_sessions(seat, path);
    }
    // A shell has none.
    let expected =
        match session.kind {
            AgentKind::Claude => {
                let parent = claude_project_dir(session)?;
                if path.file_name().and_then(|n| n.to_str()) != Some(&format!("{id}.jsonl")) {
                    return Err("transcript conversation mismatch".into());
                }
                parent
            }
            AgentKind::Codex => {
                if !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    n.starts_with("rollout-") && n.ends_with(&format!("{id}.jsonl"))
                }) {
                    return Err("transcript conversation mismatch".into());
                }
                data_root(session).ok_or("HOME missing")?.join("sessions")
            }
            AgentKind::Shell => return Err("shell sessions have no agent transcript".into()),
            AgentKind::Acp => return Err("ACP sessions have no agent transcript".into()), // V2-4a
        };
    let expected = expected.canonicalize().map_err(|e| e.to_string())?;
    // v1b-02 r2: canonicalization must not change the claimed conversation's filename.
    let name = path
        .file_name()
        .ok_or("invalid transcript filename")?
        .to_owned();
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if path.file_name() != Some(name.as_os_str()) {
        return Err("resolved transcript conversation mismatch".into());
    }
    if !path.starts_with(expected) {
        return Err("transcript outside session data root".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::SessionState;

    fn session(kind: AgentKind, cwd: &Path, config_dir: Option<PathBuf>) -> Session {
        serde_json::from_value(json!({
            "id": "s", "kind": kind, "project": cwd, "cwd": cwd, "label": "", "state": SessionState::Running,
            "agent_session_id": "0123456789abcdef0123456789abcdef", "agent_version": null, "untested": false,
            "pid": null, "config_dir": config_dir,
        }))
        .unwrap()
    }

    // Ticket 1056: a Code Mode shell call's virtual record is no Stop; a real record with the same stop_reason is.
    #[test]
    fn a_virtual_record_ends_no_turn() {
        let mut v = json!({"type":"assistant","isVirtual":true,"message":{"model":"<synthetic>","role":"assistant",
            "stop_reason":"stop_sequence","content":[{"type":"tool_use","id":"repl_1","name":"Bash","input":{}}]}});
        assert!(
            events(AgentKind::Claude, &v)
                .iter()
                .all(|(e, _)| e != "Stop")
        );
        v["isVirtual"] = false.into();
        assert!(
            events(AgentKind::Claude, &v)
                .iter()
                .any(|(e, _)| e == "Stop")
        );
    }

    // Ticket 1059: the /context table record starts no turn, so the session never reads as working after /context.
    #[test]
    fn t1059_context_record_is_no_prompt() {
        let v = crate::session_context::context_record();
        assert_eq!(events(AgentKind::Claude, &v), vec![]);
    }

    // Look 11-17 N0: Claude's interrupt record ends the turn; it never starts a new one.
    #[test]
    fn n0_claude_interrupt_record_is_no_prompt() {
        for text in [
            "[Request interrupted by user]",
            "[Request interrupted by user for tool use]",
        ] {
            let v = json!({"type":"user","uuid":"u1","message":{"role":"user","content":[{"type":"text","text":text}]}});
            assert_eq!(
                events(AgentKind::Claude, &v),
                vec![("Interrupted".to_string(), json!({}))]
            );
        }
    }

    // V2-2b acceptance `adapters_use_config_dir`: transcript lookup and the hook path check resolve under the
    // session's account folder when set, under "Your own" (the core's variable, else HOME's default) when not.
    #[test]
    fn adapters_use_config_dir() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("adapters-{}", std::process::id()));
        let cwd = root.join("proj");
        fs::create_dir_all(&cwd).unwrap();
        let (root, cwd) = (root.canonicalize().unwrap(), cwd.canonicalize().unwrap());
        let account = root.join("accounts/codex/a1");
        let id = "0123456789abcdef0123456789abcdef";

        let claude = session(AgentKind::Claude, &cwd, Some(account.clone()));
        let dashed: String = cwd
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        assert_eq!(
            locate(&claude).unwrap(),
            account
                .join("projects")
                .join(&dashed)
                .join(format!("{id}.jsonl"))
        );
        let own_claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".claude"));
        assert_eq!(
            locate(&session(AgentKind::Claude, &cwd, None)).unwrap(),
            own_claude
                .join("projects")
                .join(&dashed)
                .join(format!("{id}.jsonl"))
        );

        let rollout = account.join(format!("sessions/2026/10/27/rollout-x-{id}.jsonl"));
        fs::create_dir_all(rollout.parent().unwrap()).unwrap();
        fs::write(
            &rollout,
            format!(
                "{}\n",
                json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}})
            ),
        )
        .unwrap();
        let codex = session(AgentKind::Codex, &cwd, Some(account.clone()));
        assert_eq!(locate(&codex).unwrap(), rollout);
        assert_eq!(validate_path(&codex, &rollout).unwrap(), rollout);
        // "Your own" never finds or accepts the account's transcript.
        let own_codex = session(AgentKind::Codex, &cwd, None);
        assert_ne!(locate(&own_codex).as_ref(), Some(&rollout));
        assert!(validate_path(&own_codex, &rollout).is_err());
        // An account session never accepts a transcript outside its folder.
        let other = root.join(format!("elsewhere/sessions/rollout-x-{id}.jsonl"));
        fs::create_dir_all(other.parent().unwrap()).unwrap();
        fs::copy(&rollout, &other).unwrap();
        assert!(validate_path(&codex, &other).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
    // A confined Codex Home seat writes its transcripts in its own Codex home, never the account folder: lookup and
    // the hook path check use that home only.
    #[test]
    fn confined_codex_seat_transcript_is_read_from_its_own_codex_home() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("seat-transcript-{}", std::process::id()));
        let cwd = root.join("proj");
        fs::create_dir_all(&cwd).unwrap();
        let (root, cwd) = (root.canonicalize().unwrap(), cwd.canonicalize().unwrap());
        let account = root.join("accounts/codex/a1");
        let seat = root.join("codex-seats/seat-1");
        let id = "0123456789abcdef0123456789abcdef";
        let meta = format!(
            "{}\n",
            json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}})
        );
        let rollout = seat.join(format!("sessions/2026/12/10/rollout-x-{id}.jsonl"));
        let in_account = account.join(format!("sessions/2026/12/10/rollout-x-{id}.jsonl"));
        for path in [&rollout, &in_account] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &meta).unwrap();
        }
        let mut codex = session(AgentKind::Codex, &cwd, Some(account.clone()));
        codex.home_lock = true;
        codex.codex_home = Some(seat.clone());
        assert_eq!(locate(&codex), Some(rollout.clone()));
        assert_eq!(validate_path(&codex, &rollout).unwrap(), rollout);
        assert!(validate_path(&codex, &in_account).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
