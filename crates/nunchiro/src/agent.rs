//! General orchestration commands; policy remains in the core.
use nunchiro_core::api::*;
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

mod choice;

/// Ticket 573 slice 2: an error starting with this exits 2: the agent waits on a question, permission or dialog.
pub const NEEDS_ANSWER: &str = "agent_blocked";
/// Ends with exit 2; `run` prints the agent's record.
fn needs_answer(session: &Session) -> Result<(), String> {
    Err(format!(
        "{NEEDS_ANSWER}: {} waits for an answer",
        session.id
    ))
}
/// A session that waits at a question in its terminal which no prompt may answer (a start question such as folder
/// trust): the core keeps a prompt sent to it in the queue.
fn at_dialog(session: &Session) -> bool {
    (session.pending.iter()).any(|d| d.kind == nunchiro_core::queue::Kind::Dialog)
}
fn cancel_command(session_id: &str, send_id: &str, machine: Option<&str>) -> String {
    match machine {
        Some(m) => format!("nunchiro --machine {m} agent cancel {session_id} {send_id}"),
        None => format!("nunchiro agent cancel {session_id} {send_id}"),
    }
}
/// Human-readable notice for a queued prompt/send returning exit 0: makes clear it has not been delivered yet and
/// prints the exact cancel command.
fn queued_notice(session: &Session, send_id: &str, machine: Option<&str>) -> String {
    let cancel = cancel_command(&session.id, send_id, machine);
    match status(session) {
        "working" => format!(
            "queued: prompt is waiting behind an active turn (not yet delivered); cancel with: {cancel}"
        ),
        "blocked" => format!(
            "queued: prompt is waiting while agent is blocked (not yet delivered); cancel with: {cancel}"
        ),
        _ => format!(
            "queued: prompt is waiting until the agent is ready for input (not yet delivered); cancel with: {cancel}"
        ),
    }
}
fn find_send<'a>(session: &'a Session, send_id: &str) -> Option<&'a nunchiro_core::delivery::Send> {
    session
        .send_queue
        .iter()
        .chain(session.send_log.iter())
        .find(|s| s.id == send_id)
}
/// Backward-compatible delivery JSON: preserves `type: "delivery"` and `send` untouched while adding `note` and
/// `cancel_command` so callers (including MCP tools) see why the prompt is queued and how to drop it.
fn queued_delivery_value(
    session: &Session,
    send: &nunchiro_core::delivery::Send,
    machine: Option<&str>,
) -> Result<serde_json::Value, String> {
    let mut value =
        serde_json::to_value(Reply::Delivery { send: send.clone() }).map_err(|e| e.to_string())?;
    value["note"] = queued_notice(session, &send.id, machine).into();
    value["cancel_command"] = cancel_command(&session.id, &send.id, machine).into();
    Ok(value)
}
fn output_queued_delivery(
    session: &Session,
    send: &nunchiro_core::delivery::Send,
    machine: Option<&str>,
) -> Result<(), String> {
    eprintln!("{}", queued_notice(session, &send.id, machine));
    println!("{}", queued_delivery_value(session, send, machine)?);
    Ok(())
}
fn fresh_queued_delivery(
    session: &Session,
    send: &nunchiro_core::delivery::Send,
    machine: Option<&str>,
) -> Result<(Option<String>, serde_json::Value), String> {
    let current = find_send(session, &send.id).unwrap_or(send);
    if current.status != "queued" {
        let value = serde_json::to_value(Reply::Delivery {
            send: current.clone(),
        })
        .map_err(|e| e.to_string())?;
        return Ok((None, value));
    }
    if at_dialog(session) {
        return Err(kept_behind(session, &current.id, machine));
    }
    Ok((
        Some(queued_notice(session, &current.id, machine)),
        queued_delivery_value(session, current, machine)?,
    ))
}
fn output_fresh_queued_delivery(
    session: &Session,
    send: &nunchiro_core::delivery::Send,
    machine: Option<&str>,
) -> Result<(), String> {
    let (notice, value) = fresh_queued_delivery(session, send, machine)?;
    if let Some(notice) = notice {
        eprintln!("{notice}");
    }
    println!("{value}");
    Ok(())
}
/// Ends with exit 2 for a prompt kept behind such a question: which session waits at what, that the prompt is kept,
/// what to do, and how to drop the prompt. `machine`: the `--machine` this command ran with.
fn kept_behind(session: &Session, send: &str, machine: Option<&str>) -> String {
    let name = match session.label.as_str() {
        "" => &session.id,
        label => label,
    };
    let choices = (session.pending.iter())
        .find(|d| d.kind == nunchiro_core::queue::Kind::Dialog)
        .map(|d| {
            let labels: Vec<String> = d
                .choices
                .iter()
                .map(|c| format!("\"{}\"", c.label))
                .collect();
            labels.join(" / ")
        })
        .unwrap_or_default();
    let (on, trust) = match machine {
        Some(m) => (
            format!(" on {m}"),
            " To trust a folder for later starts, run the agent once in that folder in a terminal on that Mac.",
        ),
        None => (String::new(), ""),
    };
    let cancel = cancel_command(&session.id, send, machine);
    format!(
        "{NEEDS_ANSWER}: {name} waits at a question in its terminal{on} ({choices}). The prompt is queued and goes in once \
         the question is answered there; the Nunchiro window shows the question as a card on that session.{trust} To \
         drop the prompt: {cancel}"
    )
}
fn read_agent(home: &Path, name: &str, tail: &[&str]) -> Result<(), String> {
    let mut lines = 50;
    let mut source = "screen";
    let mut i = 0;
    while i < tail.len() {
        let option = tail[i];
        i += 1;
        let value = *tail.get(i).ok_or("missing read option value")?;
        match option {
            "--lines" => lines = value.parse().map_err(|_| "invalid line count")?,
            "--source" if ["screen", "transcript"].contains(&value) => source = value,
            _ => return Err("invalid read option".into()),
        }
        i += 1;
    }
    let call_read = |id: String| {
        super::call(
            home,
            Request::Session(SessionReq::AgentRead {
                id,
                source: source.into(),
                lines,
            }),
        )
    };
    let reply = if can_direct_id(name) {
        match call_read(name.into()) {
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::SessionNotFound) => {
                call_read(resolve(home, name)?.id)?
            }
            other => other?,
        }
    } else {
        call_read(resolve(home, name)?.id)?
    };
    match reply {
        Reply::Text { text } => {
            println!("{text}");
            Ok(())
        }
        _ => Err("invalid read reply".into()),
    }
}

fn is_id_shape(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

fn can_direct_id(id: &str) -> bool {
    std::env::var_os("NUNCHIRO_TOKEN").is_none() && is_id_shape(id)
}

fn dispatch_prompt(
    home: &Path,
    command: &str,
    name: &str,
    text: &str,
) -> Result<(String, Reply), String> {
    if command == "prompt" && can_direct_id(name) {
        return match super::call(
            home,
            Request::Session(SessionReq::AgentPrompt {
                id: name.into(),
                text: text.into(),
            }),
        ) {
            Ok(reply) => Ok((name.to_string(), reply)),
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::SessionNotFound) => {
                let id = resolve(home, name)?.id;
                let reply = super::call(
                    home,
                    Request::Session(SessionReq::AgentPrompt {
                        id: id.clone(),
                        text: text.into(),
                    }),
                )?;
                Ok((id, reply))
            }
            Err(e) => Err(e),
        };
    }
    let b = resolve(home, name)?;
    // Home look S1-1: a lead's `agent send <assistant> "<job>"` typed the job into Claude's input and never
    // submitted it; the assistant sat idle. To an agent, `send` submits as `prompt` does (send-keys stays for
    // keys); only a shell gets the exact text with no Enter.
    let submit = command == "prompt" || b.kind != AgentKind::Shell;
    let id = b.id.clone();
    let request = if submit {
        Request::Session(SessionReq::AgentPrompt {
            id: id.clone(),
            text: text.into(),
        })
    } else {
        Request::Session(SessionReq::AgentSend {
            id: id.clone(),
            text: text.into(),
        })
    };
    let reply = super::call(home, request)?;
    Ok((id, reply))
}

fn first_wait_session(home: &Path, name: &str) -> Result<Session, String> {
    if can_direct_id(name) {
        match get(home, name) {
            Ok(s) => Ok(s),
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::SessionNotFound) => {
                resolve(home, name)
            }
            Err(e) => Err(e),
        }
    } else {
        resolve(home, name)
    }
}

const NOT_FOUND: &str = "agent not found";
const MIN_PREFIX_LEN: usize = 6;
const MAX_AMBIGUOUS_LISTED: usize = 5;

#[derive(Debug, PartialEq, Eq)]
enum ResolveMiss {
    NotFound,
    Ambiguous(String),
}

fn is_id_prefix(name: &str) -> bool {
    name.len() >= MIN_PREFIX_LEN
        && name.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && name.bytes().any(|b| b.is_ascii_hexdigit())
}

fn sanitize_label(label: &str) -> String {
    label
        .chars()
        .filter(|c| !c.is_control() && !nunchiro_core::board::rights::hidden(*c))
        .collect()
}

fn format_candidates(sessions: &[&Session]) -> String {
    let mut ordered: Vec<&Session> = sessions.to_vec();
    ordered.sort_by(|a, b| a.id.cmp(&b.id));
    let max_id_len = ordered
        .iter()
        .map(|s| s.id.chars().count())
        .max()
        .unwrap_or(0);
    let mut short_len = 8usize;
    while short_len < max_id_len {
        let mut seen = std::collections::HashSet::with_capacity(ordered.len());
        if ordered
            .iter()
            .all(|s| seen.insert(s.id.chars().take(short_len).collect::<String>()))
        {
            break;
        }
        short_len = (short_len + 4).min(max_id_len);
    }
    let mut parts: Vec<String> = ordered
        .iter()
        .take(MAX_AMBIGUOUS_LISTED)
        .map(|s| {
            let short: String = s.id.chars().take(short_len).collect();
            let label = sanitize_label(&s.label);
            if label.is_empty() {
                short
            } else {
                format!("{short} ({label})")
            }
        })
        .collect();
    if ordered.len() > MAX_AMBIGUOUS_LISTED {
        parts.push(format!("+{} more", ordered.len() - MAX_AMBIGUOUS_LISTED));
    }
    parts.join(", ")
}

fn resolve_in_snapshot(mut sessions: Vec<Session>, name: &str) -> Result<Session, ResolveMiss> {
    if let Some(at) = sessions.iter().position(|s| s.id == name) {
        return Ok(sessions.swap_remove(at));
    }
    // Sixth look (Home, S2): a seat replaced for another level leaves its ended session under the same label, and
    // the lead's `agent send <label>` was refused as ambiguous. The one that runs is the one meant.
    let mut label_idx: Vec<usize> = sessions
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (s.label == name).then_some(i))
        .collect();
    if label_idx
        .iter()
        .any(|&i| sessions[i].state == SessionState::Running)
    {
        label_idx.retain(|&i| sessions[i].state == SessionState::Running);
    }
    let prefix_idx: Vec<usize> = if is_id_prefix(name) {
        let lower = name.to_ascii_lowercase();
        sessions
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.id.to_ascii_lowercase().starts_with(&lower).then_some(i))
            .collect()
    } else {
        Vec::new()
    };
    let extra_prefix: Vec<usize> = prefix_idx
        .iter()
        .copied()
        .filter(|i| !label_idx.contains(i))
        .collect();
    if !label_idx.is_empty() && !extra_prefix.is_empty() {
        let combined: Vec<&Session> = label_idx
            .iter()
            .chain(extra_prefix.iter())
            .map(|&i| &sessions[i])
            .collect();
        return Err(ResolveMiss::Ambiguous(format!(
            "ambiguous agent \"{}\" matches both label and id prefix ({}); use full session id",
            sanitize_label(name),
            format_candidates(&combined)
        )));
    }
    if label_idx.len() > 1 {
        let refs: Vec<&Session> = label_idx.iter().map(|&i| &sessions[i]).collect();
        return Err(ResolveMiss::Ambiguous(format!(
            "ambiguous agent label \"{}\" ({}); use session id",
            sanitize_label(name),
            format_candidates(&refs)
        )));
    }
    if let Some(&at) = label_idx.first() {
        return Ok(sessions.swap_remove(at));
    }
    if prefix_idx.len() > 1 {
        let refs: Vec<&Session> = prefix_idx.iter().map(|&i| &sessions[i]).collect();
        return Err(ResolveMiss::Ambiguous(format!(
            "ambiguous agent id prefix \"{}\" ({}); use a longer prefix or full session id",
            sanitize_label(name),
            format_candidates(&refs)
        )));
    }
    if let Some(&at) = prefix_idx.first() {
        return Ok(sessions.swap_remove(at));
    }
    Err(ResolveMiss::NotFound)
}

fn resolve(home: &Path, name: &str) -> Result<Session, String> {
    let Reply::Snapshot { sessions, .. } =
        super::call(home, Request::Session(SessionReq::Snapshot))?
    else {
        return Err("invalid snapshot reply".into());
    };
    match resolve_in_snapshot(sessions, name) {
        Ok(session) => Ok(session),
        Err(ResolveMiss::Ambiguous(message)) => Err(message),
        Err(ResolveMiss::NotFound) => {
            // Durable sticky routes survive a core restart before the first remote push populates Snapshot.
            if is_id_shape(name) {
                return match get(home, name) {
                    Ok(session) => Ok(session),
                    Err(e)
                        if (e.starts_with("session ") && e.contains(" is on "))
                            || e.starts_with("machine ") =>
                    {
                        Err(e)
                    }
                    Err(_) => Err(NOT_FOUND.into()),
                };
            }
            Err(NOT_FOUND.into())
        }
    }
}
fn get(home: &Path, id: &str) -> Result<Session, String> {
    match super::call(
        home,
        Request::Session(SessionReq::AgentGet { id: id.into() }),
    )? {
        Reply::Agent { session } => Ok(session),
        _ => Err("invalid agent reply".into()),
    }
}
/// The tree's reading (`status` and `agentState` in types.ts, `Session::listed_state` of ticket 1016): a live
/// shell whose agent failed (a problem card, the failed flag) is failed, one whose agent quit is exited.
fn status(session: &Session) -> &str {
    let running = session.state == SessionState::Running;
    if session.state == SessionState::Failed
        || running && (session.problem.is_some() || session.attention.failed)
    {
        "failed"
    } else if !running || session.agent_ended {
        "exited"
    } else if nunchiro_core::delivery::blocked(&session.pending) {
        "blocked"
    } else if session.attention.working {
        "working"
    } else if session.completion_seq > 0 {
        "done"
    } else {
        "idle"
    }
}
fn matches(session: &Session, until: &[String]) -> bool {
    let state = status(session);
    until
        .iter()
        .any(|u| u == state || u == "idle" && state == "done")
}
/// Why a wait ends now: the agent no longer runs (its session ended, or it failed or quit and left its shell), so it
/// reaches no other state. `None` while it runs.
fn ended(session: &Session) -> Option<String> {
    let word = match status(session) {
        _ if session.state != SessionState::Running => format!("{:?}", session.state),
        word @ ("failed" | "exited") => word.into(),
        _ => return None,
    };
    Some(format!(
        "agent_ended: {} is {word}, not running",
        session.id
    ))
}
fn full_record(session: &Session) -> Result<serde_json::Value, String> {
    let mut value = serde_json::to_value(session).map_err(|e| e.to_string())?;
    value["status"] = status(session).into();
    value["agent_session"] = session.agent_session_id.clone().into();
    Ok(value)
}
// Only list and get omit prompt bodies. Active sends keep their text in send_queue.
fn record(session: &Session) -> Result<serde_json::Value, String> {
    let mut value = full_record(session)?;
    if let Some(log) = value["send_log"].as_array_mut() {
        for row in log.iter_mut().filter_map(serde_json::Value::as_object_mut) {
            row.remove("content");
            if let Some(replaced) = row
                .get_mut("replaced")
                .and_then(serde_json::Value::as_object_mut)
            {
                replaced.remove("original");
            }
        }
    }
    Ok(value)
}
fn output(session: &Session) -> Result<(), String> {
    println!("{}", full_record(session)?);
    Ok(())
}
fn options(args: &[String]) -> Result<(bool, Vec<String>, u64), String> {
    let mut wait = false;
    let mut until = vec![];
    let mut timeout = 300_000;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--wait" => wait = true,
            "--until" => {
                i += 1;
                let value = args.get(i).ok_or("missing until state")?;
                if !["working", "done", "idle", "blocked", "failed", "exited"]
                    .contains(&value.as_str())
                {
                    return Err("invalid until state".into());
                }
                until.push(value.clone());
            }
            "--timeout" => {
                i += 1;
                timeout = args
                    .get(i)
                    .ok_or("missing timeout")?
                    .parse()
                    .map_err(|_| "invalid timeout")?;
            }
            _ => return Err("unknown agent option".into()),
        }
        i += 1;
    }
    if until.is_empty() {
        until.push("done".into());
    }
    Ok((wait, until, timeout))
}
/// Ticket 571: the room options, after `send`, `ask`, `reply`, `check` or `thread read`; `positional` words must remain.
struct RoomArgs {
    to: Option<String>,
    thread: Option<String>,
    task: Option<String>,
    project: std::path::PathBuf,
    wait: bool,
    timeout: u64,
    words: Vec<String>,
}
fn room_args(home: &Path, args: &[&str], ask: bool, positional: usize) -> Result<RoomArgs, String> {
    let mut room = RoomArgs {
        to: None,
        thread: None,
        task: None,
        project: std::env::current_dir().map_err(|e| e.to_string())?,
        wait: false,
        timeout: 600,
        words: vec![],
    };
    let mut i = 0;
    while i < args.len() {
        let value = || args.get(i + 1).copied().ok_or("missing option value");
        match args[i] {
            "--to" if positional > 0 => {
                let to = value()?;
                // `person` is the person's seat; anything else is a session id or label.
                room.to = Some(if to == nunchiro_core::room::PERSON {
                    to.into()
                } else {
                    resolve(home, to)?.id
                });
                i += 1;
            }
            "--thread" if positional > 0 => {
                room.thread = Some(value()?.into());
                i += 1;
            }
            "--task" if positional > 0 => {
                room.task = Some(value()?.into());
                i += 1;
            }
            "--project" => {
                room.project = value()?.into();
                i += 1;
            }
            "--wait" if ask => room.wait = true,
            "--timeout" if ask => {
                room.timeout = value()?.parse().map_err(|_| "invalid timeout")?;
                i += 1;
            }
            // Round 2: `--` ends the options; every word after it is a positional word, even one that starts with `--`.
            "--" => {
                room.words
                    .extend(args[i + 1..].iter().map(|w| (*w).to_string()));
                break;
            }
            word if word.starts_with("--") => return Err(format!("unknown option {word}")),
            word => room.words.push(word.into()),
        }
        i += 1;
    }
    if room.words.len() != positional {
        return Err("wrong number of arguments".into());
    }
    Ok(room)
}
/// One JSON object per message: the body stays quoted data. C0 and C1 control characters other than newline and tab
/// are dropped: JSON escapes C0 but prints C1 (such as U+009B, a terminal control introducer) raw. The parent line is an
/// object of its own, and so is the last line when more waits; an empty inbox prints nothing.
fn room_print(reply: Reply) -> Result<(), String> {
    let Reply::Room {
        parent_session,
        messages,
        more,
    } = reply
    else {
        return Err("invalid room reply".into());
    };
    if let Some(parent) = parent_session.filter(|_| !messages.is_empty()) {
        println!("{}", serde_json::json!({"parent_session": parent}));
    }
    for mut line in messages {
        line.message
            .body
            .retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
        println!(
            "{}",
            serde_json::to_string(&line).map_err(|e| e.to_string())?
        );
    }
    if let Some(more) = more {
        println!("{}", serde_json::json!({"more": more}));
    }
    Ok(())
}
fn room_send(home: &Path, args: &[&str], ask: bool) -> Result<(), String> {
    let room = room_args(home, args, ask, 1)?;
    let reply = super::call(
        home,
        Request::RoomSend {
            to: room.to,
            thread: room.thread,
            task: room.task,
            body: room.words[0].clone(),
            ask,
            project: Some(room.project.clone()),
        },
    )?;
    if !room.wait {
        return room_print(reply);
    }
    let Reply::Room { messages, .. } = reply else {
        return Err("invalid room reply".into());
    };
    let ask = messages.first().ok_or("ask not recorded")?;
    let ask = ask.message.id.clone();
    let until = Instant::now() + Duration::from_secs(room.timeout);
    loop {
        let give_up = Instant::now() >= until;
        let answer = super::call(
            home,
            Request::RoomAnswer {
                ask: ask.clone(),
                give_up,
                project: Some(room.project.clone()),
            },
        );
        // Exit 2 tells a timeout from a refusal (exit 1), even if the core could not log the timeout event.
        let timeout = |why: &str| -> ! {
            eprintln!(
                "nunchiro: ask_timeout: no reply to {ask} within {} s{why}",
                room.timeout
            );
            std::process::exit(2);
        };
        let reply = match answer {
            Err(e) if give_up => timeout(&format!(" (timeout event not logged: {e})")),
            answer => answer?,
        };
        let Reply::Room { messages, .. } = &reply else {
            return Err("invalid room reply".into());
        };
        if !messages.is_empty() {
            return room_print(reply);
        }
        if give_up {
            timeout("");
        }
        thread::sleep(Duration::from_millis(200));
    }
}
pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    if let Some((first, tail)) = args.split_first()
        && first == "fanout"
        && !tail.iter().any(|a| a == "--help")
    {
        return fanout(home, tail);
    }
    let result = verb(home, args);
    // Ticket 573: exit 2 always prints the agent (its `pending` names what it asks), also when the core refused the
    // verb before any delivery.
    if let Err(e) = &result
        && CoreRefusalCode::parse(e) == Some(CoreRefusalCode::AgentBlocked)
        && let Some(session) = args.get(1).and_then(|name| resolve(home, name).ok())
    {
        output(&session)?;
    }
    result
}
/// `nunchiro agent`, `agent --help` and `agent <verb> ... --help` print this (look v10 Home S2-3: a lead's
/// `agent reply --help` failed with "unknown option --help", so it took its own working reply for a failure too and
/// answered by typing into the worker's terminal instead).
pub const USAGE: &str = "nunchiro agent start <name> --kind claude|codex --project <dir> [--worktree] [--no-mcp] [--skill <name>]... [--skills <name,...>] [--mcp <name>]... [--hat <bot-id>] [--machine <m>|local] [--needs <x,y>] [--item <id>|new:\"<outcome>\"] [--work <kind>] [--parent <item>] [--after <item,...>] [--read-only] [--preset <name>] [--follows <session>] [--keep-open] [--prompt \"<text>\"] [--model <m>] [--effort <level>] [--env <KEY=VALUE>]... [--receipt <id>] [--anyway] [-- <args>...]
nunchiro agent start <name> --agent acp:<name> --project <dir> [--worktree] [--no-mcp] [--machine <m>|local] [--needs <x,y>] [--model <m>] [--effort <level>] [--receipt <id>]
nunchiro agent fanout --plan <file.toml> [--max-parallel <n>] [--preview]
nunchiro agent failover <seat> [--account <label>] [--model <m>]
nunchiro agent prompt <agent> <text> [--wait] [--until done|idle|blocked]... [--timeout <ms>]
nunchiro agent send <agent> <text> [--wait] [--until ...] [--timeout <ms>]   (types the text into the agent's terminal)
nunchiro agent wait <agent> --until working|done|idle|blocked|failed|exited [--timeout <ms>]
nunchiro agent read <agent> [--lines <n>] [--source screen|transcript]
nunchiro agent get <agent> --json
nunchiro agent list [--mine] [--json]
nunchiro agent close <agent>
nunchiro agent send-keys <agent> <key>...
nunchiro agent cancel <agent> <send-id>
<agent> and <seat> accept a full session id, label, or unique >= 6-char hex id prefix.
The room (one quoted body after the options; `--` ends the options):
nunchiro agent send [--to <seat>] [--thread <name>] [--task <id>] <body>   (follow-ups to a worker on this Mac; it reads them with `agent check`)
nunchiro agent ask [--to <seat>] [--thread <name>] [--task <id>] [--wait [--timeout <s>]] <body>
nunchiro agent reply <message-id> <body>   (answers an ask; the id is the one `agent check` prints)
nunchiro agent check   (your unread messages; each one says who sent it)
nunchiro agent thread read <thread>";
fn verb(home: &Path, args: &[String]) -> Result<(), String> {
    // Only the options ask for help: a word after `--` belongs to the agent's own command line.
    if args.is_empty()
        || args
            .iter()
            .take_while(|a| *a != "--")
            .any(|a| a == "--help")
    {
        println!("{USAGE}");
        return Ok(());
    }
    super::ensure_core(home)?;
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        // Ticket 571: a room message has one word after its options; `send <agent> <text>` types into a terminal.
        ["send", rest @ ..]
            if rest.len() == 1 || rest.first().is_some_and(|w| w.starts_with("--")) =>
        {
            room_send(home, rest, false)
        }
        ["ask", rest @ ..] => room_send(home, rest, true),
        ["reply", rest @ ..] => {
            let room = room_args(home, rest, false, 2)?;
            room_print(super::call(
                home,
                Request::RoomReply {
                    message: room.words[0].clone(),
                    body: room.words[1].clone(),
                    project: Some(room.project),
                },
            )?)
        }
        ["check", rest @ ..] => {
            let room = room_args(home, rest, false, 0)?;
            room_print(super::call(
                home,
                Request::RoomCheck {
                    project: Some(room.project),
                },
            )?)
        }
        ["thread", "read", rest @ ..] => {
            let room = room_args(home, rest, false, 1)?;
            room_print(super::call(
                home,
                Request::RoomThread {
                    thread: room.words[0].clone(),
                    project: Some(room.project),
                },
            )?)
        }
        // `agent start --help` once started a session labeled "--help": a name never starts with "-".
        ["start", name, ..] if name.starts_with('-') => Err(format!(
            "usage: agent start <name> --kind claude|codex --project <dir> [options]; \"{name}\" is an option, not a name"
        )),
        ["start", name, tail @ ..] => start_agent(home, name, tail),
        ["failover", name, tail @ ..] => failover_agent(home, name, tail),
        ["get", name, "--json"] => record(&resolve(home, name)?).map(|row| println!("{row}")),
        // V2.5-30: the core decides who "mine" is (the token's or the peer-checked session); no option names it.
        ["list", flags @ ..] => {
            let (mut mine, mut json) = (false, false);
            for flag in flags {
                match *flag {
                    "--mine" => mine = true,
                    "--json" => json = true,
                    _ => return Err("unknown agent list option".into()),
                }
            }
            let req = SessionReq::AgentList { mine }.into();
            let Reply::Snapshot { sessions, .. } = super::call(home, req)? else {
                return Err("invalid list reply".into());
            };
            if json {
                let records = sessions.iter().map(record).collect::<Result<Vec<_>, _>>()?;
                println!("{}", serde_json::Value::from(records));
            } else {
                for s in &sessions {
                    let parent = s.parent.as_deref().unwrap_or("-");
                    println!("{}\t{}\t{}\t{}", s.id, s.label, status(s), parent);
                }
            }
            Ok(())
        }
        ["read", name, tail @ ..] => read_agent(home, name, tail),
        ["close", name] => close_agent(home, name),
        ["send-keys", name, keys @ ..] if !keys.is_empty() => {
            let session = resolve(home, name)?;
            let reply = super::call(
                home,
                Request::Session(SessionReq::AgentKeys {
                    id: session.id,
                    keys: keys.iter().map(|k| (*k).into()).collect(),
                }),
            )?;
            println!(
                "{}",
                serde_json::to_string(&reply).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        ["cancel", name, send] => cancel_agent(home, name, send),
        ["wait", name, tail @ ..] => wait_agent(home, name, tail),
        [command @ ("prompt" | "send"), name, text, tail @ ..] => {
            let (wait, until, timeout) =
                options(&tail.iter().map(|s| (*s).into()).collect::<Vec<_>>())?;
            let (id, reply) = dispatch_prompt(home, command, name, text)?;
            let Reply::Delivery { send } = reply else {
                return Err("invalid send reply".into());
            };
            let machine = std::env::var("NUNCHIRO_MACHINE").ok();
            if send.status == "queued" && (!wait || *command == "send") {
                // Kept behind a question: exit 2 with the reason, as for every blocked agent.
                let session = get(home, &id)?;
                return output_fresh_queued_delivery(&session, &send, machine.as_deref());
            }
            if *command == "send" {
                return output(&get(home, &id)?);
            }
            let start = Instant::now();
            let mut active = false;
            let mut delivered_since = None;
            loop {
                let session = get(home, &id)?;
                let row = find_send(&session, &send.id).ok_or("send log entry missing")?;
                if matches!(row.status.as_str(), "failed" | "canceled") {
                    return Err(format!("send {}", row.status));
                }
                if row.status == "queued" {
                    // Kept behind a question: no turn will end until someone answers it, so the wait ends now.
                    if at_dialog(&session) && !until.iter().any(|u| u == "blocked") {
                        return Err(kept_behind(&session, &row.id, machine.as_deref()));
                    }
                    if start.elapsed() >= Duration::from_millis(timeout)
                        || wait
                            && status(&session) == "blocked"
                            && until.iter().any(|u| u == "blocked")
                    {
                        output_queued_delivery(&session, row, machine.as_deref())?;
                        return Ok(());
                    }
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
                // v1a-15: a pasted prompt is `attempting` until its Enter; the stall clock starts at delivery.
                if row.status == "attempting" {
                    if start.elapsed() >= Duration::from_millis(timeout) {
                        return Err("agent_wait_timeout".into());
                    }
                    thread::sleep(Duration::from_millis(50));
                    continue;
                }
                let delivered_since = delivered_since.get_or_insert_with(Instant::now);
                if status(&session) == "blocked" {
                    if wait && until.iter().any(|u| u == "blocked") {
                        return output(&session);
                    }
                    return needs_answer(&session);
                }
                active |= row.status == "delivered"
                    && (session.completion_seq > row.completion_seq
                        || session.attention.working
                        || session.attention.last_activity > row.last_activity);
                if active && (!wait || matches(&session, &until)) {
                    return output(&session);
                }
                if let Some(e) = ended(&session) {
                    return Err(e);
                }
                if !active && delivered_since.elapsed() >= Duration::from_secs(5) {
                    return Err("agent_prompt_stalled".into());
                }
                if start.elapsed() >= Duration::from_millis(timeout) {
                    return Err("agent_wait_timeout".into());
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        _ => Err("unknown agent command".into()),
    }
}
/// 24 random hex characters.
fn new_receipt() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 12];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("receipt: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn work_request(
    operation: &str,
    id: Option<String>,
    text: String,
    project: Option<std::path::PathBuf>,
) -> Request {
    Request::Task {
        operation: operation.into(),
        id,
        text,
        project,
        accept: vec![],
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}

fn read_plan(path: &str) -> Result<String, String> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    const MAX: u64 = 256 * 1024;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| "--plan must be a readable regular file")?;
    let meta = file.metadata().map_err(|_| "cannot inspect --plan file")?;
    if !meta.is_file() {
        return Err("--plan must be a regular file".into());
    }
    if meta.len() > MAX {
        return Err("--plan exceeds 256 KiB".into());
    }
    let mut text = String::new();
    file.take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(|_| "cannot read --plan as UTF-8")?;
    if text.len() as u64 > MAX {
        return Err("--plan exceeds 256 KiB".into());
    }
    Ok(text)
}

fn fanout(home: &Path, args: &[String]) -> Result<(), String> {
    let mut plan = None;
    let mut parallel = 4usize;
    let mut preview = false;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--plan" if plan.is_none() => plan = Some(args.next().ok_or("missing --plan file")?),
            "--max-parallel" => {
                let n = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .ok_or("expected --max-parallel number")?;
                parallel = nunchiro_core::ledger::Ledger::fanout_parallelism(n)?;
            }
            "--preview" => preview = true,
            _ => return Err(format!("unexpected fanout argument {flag}")),
        }
    }
    let text = read_plan(plan.ok_or("expected --plan file")?)?;
    nunchiro_core::ledger::Ledger::validate_fanout(&text)?;
    if preview {
        println!("# max-parallel = {parallel}\n{text}");
        return Ok(());
    }
    let project = std::env::current_dir().map_err(|e| e.to_string())?;
    super::ensure_core(home)?;
    let mut ask = work_request("fanout", None, text, Some(project));
    if let Request::Task { item, .. } = &mut ask {
        *item = Some(Box::new(nunchiro_core::ledger::ItemParams {
            work: Some(String::new()),
            ..Default::default()
        }));
    }
    let Reply::Tasks { tasks, .. } = super::call_local(home, ask)? else {
        return Err("invalid task reply".into());
    };
    let ids: Vec<_> = tasks.iter().map(|v| v.task.id.clone()).collect();
    println!(
        "{}",
        serde_json::json!({"items":ids,"max_parallel":parallel})
    );
    run_plan(tasks, parallel, &mut |req| super::call_local(home, req))
}

/// Allocate a managed checkout through the ordinary start request. Attach
/// it before seat_up assigns the writer and delivers its brief.
fn launch_builder(
    mut staff: Reply,
    task: &nunchiro_core::ledger::Task,
    separate: bool,
    call: &mut dyn FnMut(Request) -> Response,
) -> Result<(String, Session, Option<String>), String> {
    if separate
        && let Reply::Staff {
            session,
            folder: None,
            ..
        } = &mut staff
    {
        session.worktree = true;
    }
    nunchiro_core::ledger::seat_up(staff, Some(task.title.clone()), &mut |request| {
        let reply = call(request)?;
        if let Reply::Started { session, .. } = &reply {
            if let Some(err) = super::failed_start_error(session) {
                return Err(err);
            }
            if session.cwd != task.place && !task.worktrees.contains(&session.cwd) {
                let mut attach = work_request(
                    "attach",
                    Some(task.id.clone()),
                    String::new(),
                    Some(task.place.clone()),
                );
                if let Request::Task { path, .. } = &mut attach {
                    *path = Some(session.cwd.clone());
                }
                call(attach)?;
            }
        }
        Ok(reply)
    })
}

/// The ledger owns the graph. Only dispatch unstaffed nodes whose blockers
/// have landed. Re-read after every wave so closed and claimed rows stay put.
fn run_plan(
    mut tasks: Vec<nunchiro_core::ledger::View>,
    limit: usize,
    call: &mut dyn FnMut(Request) -> Response,
) -> Result<(), String> {
    let ids: std::collections::BTreeSet<_> = tasks.iter().map(|v| v.task.id.clone()).collect();
    let project = tasks.first().ok_or("empty fanout")?.task.place.clone();
    let separate = ids.len() > 1 && limit > 1 && project.join(".git").exists();
    let limit = if separate { limit } else { 1 };
    let caller = std::env::var("NUNCHIRO_SESSION").ok();
    loop {
        let mut active = tasks.iter().map(|v| v.live.len()).sum::<usize>();
        let mut pending = false;
        for view in &tasks {
            let t = &view.task;
            if t.closed.is_some() || !t.seats.is_empty() {
                continue;
            }
            if view.blockers.iter().any(|b| b.dropped) {
                return Err(format!("{} has a dropped dependency", t.id));
            }
            let claimed = t
                .check_claim(caller.as_deref(), None, nunchiro_core::queue::now_ms())
                .is_err();
            if claimed
                || active >= limit
                || !view.blockers.is_empty()
                || t.wait.is_some()
                || t.ask.is_some()
            {
                pending = true;
                continue;
            }
            let req = work_request(
                "staff",
                Some(t.id.clone()),
                "Builder".into(),
                Some(project.clone()),
            );
            let started = call(req).and_then(|staff| launch_builder(staff, t, separate, call));
            match started {
                Ok((item, session, _)) => {
                    println!("{}", serde_json::json!({"item":item,"session":session.id}));
                    active += 1;
                }
                Err(e) if RefusalCode::parse(&e) == Some(RefusalCode::CapacityFull) => {
                    println!("{}", serde_json::json!({"item":t.id,"state":"ready"}));
                    pending = true;
                    break;
                }
                Err(e) => return Err(format!("{}: {e}", t.id)),
            }
        }
        if !pending {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
        let Reply::Tasks { tasks: all, .. } = call(work_request(
            "list",
            None,
            String::new(),
            Some(project.clone()),
        ))?
        else {
            return Err("invalid task reply".into());
        };
        tasks = all
            .into_iter()
            .filter(|v| ids.contains(&v.task.id))
            .collect();
    }
}

#[derive(Default)]
struct StartM2 {
    item: Option<String>,
    work: Option<String>,
    parent: Option<String>,
    after: Vec<String>,
    read_only: bool,
    preset: Option<String>,
    follows: Option<String>,
    keep_open: bool,
    prompt: Option<String>,
    machine: Option<String>,
    needs: Vec<String>,
    skills: Vec<String>,
    tail: Vec<String>,
}

fn wait_own_local_child(
    in_session: bool,
    caller_session: Option<&str>,
    caller_kind: Option<AgentKind>,
    target: &Session,
    until: &[String],
) -> bool {
    in_session
        && caller_kind != Some(AgentKind::Shell)
        && caller_session.is_some_and(|me| !me.is_empty() && target.parent.as_deref() == Some(me))
        && target.machine.is_none()
        && !target.remote_worker
        && target.teammate.is_none()
        && until.iter().any(|u| u == "done" || u == "idle")
}

fn wait_agent(home: &Path, name: &str, tail: &[&str]) -> Result<(), String> {
    let (_, until, timeout) = options(&tail.iter().map(|s| (*s).into()).collect::<Vec<_>>())?;
    let mut first = Some(first_wait_session(home, name)?);
    let target = first.as_ref().unwrap();
    let id = target.id.clone();
    let in_session = std::env::var_os("NUNCHIRO_TOKEN").is_some();
    let caller = std::env::var("NUNCHIRO_SESSION").ok();
    let caller_kind = if std::env::var_os("NUNCHIRO_MACHINE").is_none()
        && wait_own_local_child(in_session, caller.as_deref(), None, target, &until)
    {
        crate::next_hint::caller_kind(home, None)
    } else {
        None
    };
    let own_local = std::env::var_os("NUNCHIRO_MACHINE").is_none()
        && wait_own_local_child(in_session, caller.as_deref(), caller_kind, target, &until);
    if own_local {
        eprintln!(
            "hint: the user cannot talk with you while this waits. This worker wakes this session by itself; you can end your turn now."
        );
    }
    let start = Instant::now();
    loop {
        let session = match first.take() {
            Some(s) => s,
            None => get(home, &id)?,
        };
        if matches(&session, &until) {
            return output(&session);
        }
        if status(&session) == "blocked" {
            return needs_answer(&session);
        }
        // Ticket 305: a session that no longer runs (it ended, or a next core found it Resumable) never
        // reaches another state, so the wait ends now rather than at its timeout; so does an agent that
        // failed or quit and left its shell (w73), which a wait for idle or done once read as idle.
        if let Some(e) = ended(&session) {
            return Err(e);
        }
        if start.elapsed() >= Duration::from_millis(timeout) {
            if own_local {
                eprintln!("hint: the worker still runs. End your turn; you are told when it ends.");
            }
            return Err("agent_wait_timeout".into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn cancel_agent(home: &Path, name: &str, send: &str) -> Result<(), String> {
    let session = resolve(home, name)?;
    super::call(
        home,
        Request::Chat(ChatReq::CancelSend {
            id: session.id,
            send: send.into(),
        }),
    )?;
    Ok(())
}

fn close_agent(home: &Path, name: &str) -> Result<(), String> {
    let call_close = |id: String| super::call(home, Request::Session(SessionReq::Close { id }));
    if can_direct_id(name) {
        match call_close(name.into()) {
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::SessionNotFound) => {
                call_close(resolve(home, name)?.id)?;
            }
            other => {
                other?;
            }
        }
    } else {
        call_close(resolve(home, name)?.id)?;
    }
    Ok(())
}

fn validate_need(tag: &str) -> Result<String, String> {
    let trimmed = tag.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":._-".contains(&b))
    {
        return Err(format!("invalid --needs capability: {tag}"));
    }
    Ok(trimmed.to_string())
}

fn parse_start_m2(tail: &[&str]) -> Result<StartM2, String> {
    let mut out = StartM2::default();
    let mut i = 0;
    while i < tail.len() {
        match tail[i] {
            "--" => {
                out.tail.extend(tail[i..].iter().map(|s| (*s).to_string()));
                break;
            }
            "--read-only" => out.read_only = true,
            "--keep-open" => out.keep_open = true,
            flag @ ("--parent" | "--after" | "--item" | "--work" | "--preset" | "--follows"
            | "--prompt" | "--machine" | "--needs" | "--skills") => {
                i += 1;
                let val = *tail
                    .get(i)
                    .ok_or_else(|| format!("missing value for {flag}"))?;
                match flag {
                    "--parent" if !val.trim().is_empty() && out.parent.is_none() => {
                        out.parent = Some(val.into())
                    }
                    "--parent" => return Err("expected one parent item".into()),
                    "--after" => {
                        for id in val.split(',').map(str::trim) {
                            if id.is_empty() {
                                return Err("expected an item id after --after".into());
                            }
                            out.after.push(id.into());
                        }
                    }
                    "--item" => out.item = Some(val.into()),
                    "--work" => out.work = Some(val.into()),
                    "--preset" => out.preset = Some(val.into()),
                    "--follows" => out.follows = Some(val.into()),
                    "--prompt" => out.prompt = Some(val.into()),
                    "--machine" => out.machine = Some(val.into()),
                    "--skills" => out.skills.extend(nunchiro::skill_names(val)?),
                    "--needs" => {
                        for part in val.split(',') {
                            out.needs.push(validate_need(part)?);
                        }
                    }
                    _ => unreachable!(),
                }
            }
            other => out.tail.push(other.to_string()),
        }
        i += 1;
    }
    if out.needs.len() > 16 {
        return Err("at most 16 --needs capabilities are allowed".into());
    }
    Ok(out)
}

fn apply_preset(
    home: &Path,
    name: &str,
    m2: &mut StartM2,
    args: &mut Vec<String>,
    core_chooses: bool,
) -> Result<(String, usize), String> {
    let Reply::Roles { roles } = super::call_local(
        home,
        Request::Role {
            operation: "list".into(),
            role: None,
            name: None,
            why: None,
        },
    )?
    else {
        return Err("invalid role reply".into());
    };
    let role = roles
        .into_iter()
        .find(|r| r.name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| format!("unknown preset {name}"))?;
    add_role(role, m2, args, core_chooses)
}

fn add_role(
    role: nunchiro_core::roles::Role,
    m2: &mut StartM2,
    args: &mut Vec<String>,
    core_chooses: bool,
) -> Result<(String, usize), String> {
    if core_chooses && role.writes && m2.read_only {
        return Err(choice::refused("--read-only"));
    }
    if !role.writes {
        m2.read_only = true;
    }
    if core_chooses {
        // The core reads the role itself. A default of the role that is passed on would count as the caller's choice.
        m2.preset = Some(role.name.clone());
        return Ok((role.name, role.skills.pins().count()));
    }
    let at = args.iter().position(|s| s == "--").unwrap_or(args.len());
    let has = |flag: &str| args[..at].iter().any(|a| a == flag);
    let mut add = Vec::new();
    if !has("--kind") && !has("--agent") {
        let kind = match role.kind {
            AgentKind::Codex => "codex",
            AgentKind::Shell => "shell",
            _ => "claude",
        };
        add.extend(["--kind".into(), kind.into()]);
    }
    if !has("--model")
        && let Some(model) = role.model
    {
        add.extend(["--model".into(), model]);
    }
    if !has("--effort")
        && let Some(effort) = role.effort
    {
        add.extend(["--effort".into(), effort]);
    }
    args.splice(at..at, add);
    m2.preset = Some(role.name.clone());
    Ok((role.name, role.skills.pins().count()))
}

/// The skills of a role are kept on this Mac only and go with a seat in the role; a worker on another Mac or without an
/// item has none, and its starter must know.
fn role_skills_note(reply: &Reply, role: &Option<(String, usize)>, item: bool) -> Option<String> {
    let Reply::Started { session, .. } = reply else {
        return None;
    };
    let (role, n) = role.as_ref().filter(|r| r.1 > 0)?;
    match &session.machine {
        Some(machine) => Some(format!(
            "role {role} has {n} skills; they do not go to {machine}, this worker has none of them"
        )),
        None if item => None,
        None => Some(format!(
            "role {role} has {n} skills; without --item this worker has no seat in the role and none of them"
        )),
    }
}

fn inject_start_flags(
    req: &mut Request,
    read_only: bool,
    keep_open: bool,
) -> Option<std::path::PathBuf> {
    let start = match req {
        Request::Session(SessionReq::Start { session, .. }) => session,
        Request::Session(SessionReq::StartAnyway { start }) => match start.as_mut() {
            Request::Session(SessionReq::Start { session, .. }) => session,
            _ => return None,
        },
        _ => return None,
    };
    if read_only {
        start.args.push(READ_ONLY_ARG.into());
    }
    if keep_open {
        start.args.push(KEEP_OPEN_ARG.into());
    }
    Some(start.project.clone())
}

fn format_start_prompt_refusal(session: &Session, err: &str) -> String {
    let target = if session.label.trim().is_empty() {
        session.id.clone()
    } else {
        format!("{} ({})", session.id, session.label)
    };
    if let Some(code) = WireRefusalCode::parse(err) {
        let code = code.as_str();
        let detail = err
            .strip_prefix(code)
            .and_then(|rest| rest.strip_prefix(": "))
            .unwrap_or(err);
        format!("{code}: started session {target}, but its prompt was refused: {detail}")
    } else {
        format!("started session {target}, but its prompt was refused: {err}")
    }
}

fn start_receipt(args: &mut Vec<String>) -> Result<String, String> {
    let at_sep = args.iter().position(|s| s == "--").unwrap_or(args.len());
    let receipt = match args[..at_sep].iter().position(|s| s == "--receipt") {
        Some(i) => args
            .get(i + 1)
            .ok_or("missing value for --receipt")?
            .clone(),
        None => {
            let receipt = new_receipt()?;
            args.splice(at_sep..at_sep, ["--receipt".into(), receipt.clone()]);
            receipt
        }
    };
    Ok(receipt)
}

fn target_machine(m2: &StartM2) -> Result<Option<String>, String> {
    let target = (m2.machine.clone()).or_else(|| std::env::var("NUNCHIRO_MACHINE").ok());
    if let Some(ref m) = target
        && !m.eq_ignore_ascii_case("auto")
        && !m.eq_ignore_ascii_case("local")
        && !m.eq_ignore_ascii_case("this")
        && !m.eq_ignore_ascii_case("this-mac")
    {
        nunchiro_core::machines::valid_alias(m)?;
    }
    Ok(target)
}

fn start_agent(home: &Path, name: &str, tail: &[&str]) -> Result<(), String> {
    let mut m2 = parse_start_m2(tail)?;
    let table_on = nunchiro_core::staffing::rows::table_on();
    let clean_needs = nunchiro_core::machines::policy::validate_needs(&m2.needs)?;
    let target_machine = target_machine(&m2)?;
    let core_chooses = choice::core_chooses(table_on, &m2, target_machine.as_deref())?;
    let mut args = vec![
        "session".into(),
        "start".into(),
        "--label".into(),
        name.into(),
    ];
    args.extend(choice::named_agent(table_on, &m2).into_iter().flatten());
    for skill in &m2.skills {
        args.extend(["--skill".into(), skill.clone()]);
    }
    args.extend(m2.tail.iter().cloned());
    let preset = (m2.preset.clone()).or_else(|| core_chooses.then(|| choice::role(&m2)));
    let role = preset.map(|preset| apply_preset(home, &preset, &mut m2, &mut args, core_chooses));
    let role = role.transpose()?;
    let receipt = start_receipt(&mut args)?;
    let mut req = super::parse(&args)?;
    let home_project = inject_start_flags(&mut req, m2.read_only, m2.keep_open);
    let (item_id, waiting) = resolve_start_item(home, name, &m2, home_project.clone(), &receipt)?;
    if waiting {
        println!(
            "{}",
            serde_json::json!({"item":item_id,"state":"waiting","receipt":receipt})
        );
        return Ok(());
    }
    let prompted = m2.prompt.is_some();
    let (mut advice, mut level) = (None, None);
    let reply = match &item_id {
        Some(item) if core_chooses => {
            let (reply, chosen) = choice::start(home, item, &m2, req, &receipt)?;
            level = chosen;
            reply
        }
        item => {
            advice = (item.as_ref()).and_then(|id| choice::advice(home, table_on, id, &m2));
            super::call_local(home, placed(req, target_machine, clean_needs))?
        }
    };
    if let Reply::Started { ref session, .. } = reply {
        if let Some(err) = super::failed_start_error(session) {
            let mut value = serde_json::to_value(&reply).map_err(|e| e.to_string())?;
            value["receipt"] = receipt.into();
            println!("{value}");
            return Err(err);
        }
        if let Some(ref tid) = item_id {
            link_started_seat(home, tid, home_project.as_deref(), session, &m2, level).map_err(
                |e| {
                    format!(
                        "started session {} ({}), but assigning to item {tid} failed: {e}",
                        session.id, session.label
                    )
                },
            )?;
        }
        if let Some(text) = m2.prompt {
            super::call_local(
                home,
                Request::Session(SessionReq::AgentPrompt {
                    id: session.id.clone(),
                    text,
                }),
            )
            .map_err(|e| format_start_prompt_refusal(session, &e))?;
        }
    }
    let mut value = serde_json::to_value(&reply).map_err(|e| e.to_string())?;
    value["receipt"] = receipt.into();
    if let Some(note) = role_skills_note(&reply, &role, item_id.is_some()) {
        value["role_skills"] = note.into();
    }
    if let Reply::Started { ref session, .. } = reply
        && let Some(next) = crate::next_hint::next_hint(
            std::env::var_os("NUNCHIRO_TOKEN").is_some(),
            crate::next_hint::caller_kind(home, session.parent.as_deref()),
            session,
            prompted,
        )
    {
        value["next"] = next.into();
    }
    if let Some(tid) = item_id {
        value["item"] = tid.into();
    }
    if let Some(line) = advice {
        value["choice"] = line.into();
    }
    println!("{value}");
    Ok(())
}

/// The start as a request that the core may place on another machine, where the caller may ask for that.
fn placed(req: Request, machine: Option<String>, needs: Vec<String>) -> Request {
    if machine.is_none() && needs.is_empty() && std::env::var_os("NUNCHIRO_TOKEN").is_some() {
        return req;
    }
    Request::Machine(MachineReq::PlaceStart {
        machine,
        needs,
        start: Box::new(req),
    })
}

fn failover_agent(home: &Path, name: &str, tail: &[&str]) -> Result<(), String> {
    if name.starts_with('-') {
        return Err(format!(
            "usage: agent failover <seat> [--account <label>] [--model <m>]; \"{name}\" is an option, not a seat"
        ));
    }
    let (mut account, mut model) = (None, None);
    let mut i = 0;
    while i < tail.len() {
        let flag = tail[i];
        i += 1;
        let val = *tail
            .get(i)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag {
            "--account" => account = Some(val.to_string()),
            "--model" => model = Some(val.to_string()),
            _ => return Err(format!("unknown failover option {flag}")),
        }
        i += 1;
    }
    let call_failover = |id: String| {
        super::call(
            home,
            Request::Session(SessionReq::AgentFailover {
                id,
                account: account.clone(),
                model: model.clone(),
            }),
        )
    };
    let reply = if can_direct_id(name) {
        match call_failover(name.into()) {
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::SessionNotFound) => {
                call_failover(resolve(home, name)?.id)?
            }
            other => other?,
        }
    } else {
        call_failover(resolve(home, name)?.id)?
    };
    println!(
        "{}",
        serde_json::to_string(&reply).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn resolve_start_item(
    home: &Path,
    name: &str,
    options: &StartM2,
    project: Option<std::path::PathBuf>,
    receipt: &str,
) -> Result<(Option<String>, bool), String> {
    let linked = options.parent.is_some() || !options.after.is_empty();
    let spec = options.item.as_deref();
    // Item creation and seat assignment are separate requests. Refuse before either
    // creating a waiting item or launching a session that cannot be assigned.
    if linked || spec.is_some() {
        super::call_local(
            home,
            work_request("check_staff", None, String::new(), project.clone()),
        )?;
    }
    if linked && spec.is_some_and(|item| !item.starts_with("new:")) {
        return Err("--parent and --after require a new item".into());
    }
    if options.work.is_some() && !linked && spec.is_none_or(|item| !item.starts_with("new:")) {
        return Err("--work names the kind of a new item: use it with --item new:\"<outcome>\", --parent or --after".into());
    }
    if let Some(outcome) = spec
        .and_then(|s| s.strip_prefix("new:"))
        .or(linked.then_some(name))
    {
        let outcome = outcome.trim().trim_matches('"');
        let reply = super::call_local(
            home,
            Request::Task {
                operation: "new".into(),
                id: None,
                text: outcome.into(),
                accept: vec![],
                project,
                path: None,
                session: None,
                cites: None,
                all: false,
                level: None,
                who: None,
                due: None,
                effort: None,
                package: None,
                why: None,
                explain: None,
                account: None,
                after: options.after.clone(),
                item: Some(Box::new(nunchiro_core::ledger::ItemParams {
                    parent: options.parent.clone(),
                    request_id: Some(receipt.into()),
                    work: Some(options.work.clone().unwrap_or_default()),
                    ..Default::default()
                })),
            },
        )?;
        let Reply::Tasks { tasks, .. } = reply else {
            return Err("invalid task reply".into());
        };
        let created = tasks.first().ok_or("task was not created")?;
        return Ok((Some(created.task.id.clone()), !created.blockers.is_empty()));
    }
    Ok((spec.map(str::to_owned), false))
}

fn link_started_seat(
    home: &Path,
    item_id: &str,
    home_project: Option<&Path>,
    session: &Session,
    m2: &StartM2,
    level: Option<nunchiro_core::team::Level>,
) -> Result<(), String> {
    let ledger_project = home_project
        .map(Path::to_path_buf)
        .unwrap_or_else(|| session.project.clone());
    if session.machine.is_none() && session.cwd != session.project {
        let _ = super::call_local(
            home,
            Request::Task {
                operation: "attach".into(),
                id: Some(item_id.into()),
                text: String::new(),
                accept: vec![],
                project: Some(ledger_project.clone()),
                path: Some(session.cwd.clone()),
                session: None,
                cites: None,
                all: false,
                level: None,
                who: None,
                due: None,
                effort: None,
                package: None,
                why: None,
                explain: None,
                account: None,
                after: vec![],
                item: None,
            },
        );
    }
    super::call_local(
        home,
        Request::Task {
            operation: "assign".into(),
            id: Some(item_id.into()),
            text: m2.preset.clone().unwrap_or_default(),
            accept: vec![],
            project: Some(ledger_project),
            path: None,
            session: Some(session.id.clone()),
            cites: None,
            all: false,
            level,
            who: None,
            due: None,
            effort: None,
            package: None,
            why: None,
            explain: None,
            account: None,
            after: vec![],
            item: Some(Box::new(nunchiro_core::ledger::ItemParams {
                follows: m2.follows.clone(),
                keep_open: m2.keep_open,
                ..Default::default()
            })),
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> Session {
        serde_json::from_value(serde_json::json!({
            "id": "s1", "kind": "claude", "project": "/p", "cwd": "/p", "label": "one", "state": "running",
            "agent_session_id": null, "agent_version": null, "untested": false, "pid": null,
            "attention": {"completion_seq": 0, "working": false, "waiting": false, "stale": false,
            "failed": false, "last_activity": 0, "background": 0}, "pending": []
        }))
        .expect("session meta")
    }

    /// w73 (after ticket 1016): Claude exited with code 3 and left its shell. `agent list` and `agent get` say failed, as
    /// the tree and `session list` do; a wait for idle or done ends at once (`agent_ended`) instead of reading it idle,
    /// and a wait for failed returns it.
    #[test]
    fn an_agent_that_failed_reads_failed_and_ends_a_wait() {
        let idle = vec!["idle".to_string()];
        let mut s = running();
        assert_eq!(status(&s), "idle");
        assert!(matches(&s, &idle) && ended(&s).is_none());
        s.completion_seq = 1;
        s.agent_ended = true;
        assert_eq!(status(&s), "exited");
        s.problem = nunchiro_core::problems::ended(AgentKind::Claude, b"boom\r\n", Some(3), true);
        assert!(s.problem.is_some());
        assert_eq!(status(&s), "failed");
        assert_eq!(record(&s).unwrap()["status"], "failed");
        assert!(!matches(&s, &idle) && !matches(&s, &["done".into()]));
        assert!(matches(&s, &["failed".into()]));
        assert_eq!(
            ended(&s).as_deref(),
            Some("agent_ended: s1 is failed, not running")
        );
        let mut flagged = running();
        flagged.attention.failed = true;
        assert_eq!(status(&flagged), "failed");
        // A session that no longer runs keeps its stored state in the message (a next core found it Resumable).
        flagged.state = SessionState::Resumable;
        assert_eq!(
            ended(&flagged).as_deref(),
            Some("agent_ended: s1 is Resumable, not running")
        );
    }

    #[test]
    fn failover_agent_rejects_option_as_seat_and_unknown_flag() {
        let home = Path::new("/tmp/ns-o210-cli-unused");
        assert!(
            failover_agent(home, "--account", &[])
                .unwrap_err()
                .contains("is an option, not a seat")
        );
        assert!(
            failover_agent(home, "w1", &["--bogus", "x"])
                .unwrap_err()
                .contains("unknown failover option")
        );
        assert!(
            failover_agent(home, "w1", &["--account"])
                .unwrap_err()
                .contains("missing value for --account")
        );
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod extra_tests;

#[test]
fn library_start_skills_parse_scoped_names() {
    let parsed = parse_start_m2(&["--skills", "review,docs"]).unwrap();
    assert!(parsed.tail.is_empty());
    assert_eq!(parsed.skills, ["review", "docs"]);
    for bad in ["nunchiro", "../escape", "review,", "artifacts"] {
        assert!(parse_start_m2(&["--skills", bad]).is_err());
    }
}
