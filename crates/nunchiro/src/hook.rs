//! Bounded hook bridge. The core first; the journal only for an event the core did not answer. Stdout is only an
//! explicit user decision, or (V2.5-39, ticket 187,
//! needs 154 item 12) the turn-end nudge's one context line on `UserPromptSubmit`, in exactly the shape
//! `board::nudge::is_context` allows, or (ticket 571) the room's ask deny on `PreToolUse` and its notice line on
//! `PostToolUse`, in exactly the shapes `room::is_hook_output` allows.
use nunchiro_core::{
    api::{Envelope, Reply, Request, Response},
    queue::journal::{self, Event},
};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
/// `--hold` (ticket 991 B3): the agent gave this hook a long timeout (Claude's permission hook), so the core may keep
/// it until the person answers the card (`queue::HOLD_MS`); the bounds here follow. `--home-lock`: the hook of a
/// confined Codex Home seat, which answers a `nunchiro hands` line the lock runs unasked by itself. `mac` is the Mac's line for heavy
/// work (`mac_wait`), `--done` its release. `rights` is the look at an edit (`rights_hook`).
pub fn run(home: &Path, event: &str, flag: Option<&str>) -> Result<(), String> {
    if event == "rights" {
        crate::rights_hook::run(home);
    }
    if event == "mac" {
        crate::mac_wait::run(home, flag == Some("--done"));
        return Ok(());
    }
    let hold = flag == Some("--hold");
    let home_lock = flag == Some("--home-lock");
    let extra = Duration::from_millis(if hold {
        nunchiro_core::queue::HOLD_MS
    } else {
        0
    });
    // V2.5-48: the 1.8 s bound below counts from here; the core counts the nudge budget from it too.
    let started_ms = nunchiro_core::queue::now_ms();
    let (tx, rx) = mpsc::channel();
    let home = PathBuf::from(home);
    let event = event.to_string();
    thread::spawn(move || {
        let _ = tx.send(forward(&home, &event, started_ms, (hold, home_lock), extra));
    });
    match rx.recv_timeout(Duration::from_millis(nunchiro_core::queue::HOOK_BOUND_MS) + extra) {
        Ok(Ok(Some(decision))) => println!(
            "{}",
            serde_json::to_string(&decision).map_err(|e| e.to_string())?
        ),
        Ok(Ok(None)) => {}
        Ok(Err(e)) => eprintln!("nunchiro hook: {e}"),
        Err(_) => eprintln!("nunchiro hook: bounded timeout; no decision"),
    }
    Ok(())
}
fn forward(
    home: &Path,
    event: &str,
    started_ms: u64,
    (hold, home_lock): (bool, bool),
    extra: Duration,
) -> Result<Option<serde_json::Value>, String> {
    let id = env::var("NUNCHIRO_SESSION").map_err(|e| e.to_string())?;
    let name = event.to_string();
    let mut payload = vec![];
    std::io::stdin()
        .take(65537)
        .read_to_end(&mut payload)
        .map_err(|e| e.to_string())?;
    if payload.len() > 65536 {
        return Err("hook payload exceeds 64 KiB".into());
    }
    let mut payload: serde_json::Value =
        serde_json::from_slice(&payload).map_err(|e| e.to_string())?;
    if home_lock && event == "PermissionRequest" && hands_call(home, &id, &payload) {
        return Ok(Some(serde_json::json!({"hookSpecificOutput": {
            "hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}
        }})));
    }
    if let Some(object) = payload.as_object_mut() {
        // Ours alone: an agent's own payload never asks for the hold.
        object.remove("nunchiro_hold");
        if hold {
            object.insert("nunchiro_hold".into(), true.into());
        }
    }
    let event = Event::new(id, event.into(), payload)?;
    // The core first: a seat's state follows this event, and the journal's two disk syncs under its lock came before
    // every send. The journal is the replay copy for a core that is down. A core that answers within `QUICK` costs
    // no file at all; one still silent then gets the file written while the answer is waited for (so it is on disk
    // long before the agent's own hook timeout can end this process), and an answer removes it. With no answer
    // (down, gone before it answered, an error reply, silent to the read bound) the file stays, as it always did.
    let mut journaled = None;
    let write = |journaled: &mut Option<PathBuf>| {
        // A journal that cannot be written (full, a failing disk) loses the event only if no core takes it.
        *journaled = journal::write(home, &event)
            .inspect_err(|e| eprintln!("nunchiro hook: journal write failed: {e}"))
            .ok();
    };
    let answered = exchange(home, &event, started_ms, extra, &mut || {
        write(&mut journaled)
    });
    let decision = match answered {
        Ok(decision) => decision,
        Err(error) => {
            // The send may have reached a core that then failed: the next core start replays the file, and the
            // queue's `seen` ids drop an event it had already applied and saved.
            if journaled.is_none() {
                write(&mut journaled);
            }
            return Err(error);
        }
    };
    // Left behind (the removal failed), the file is replayed at the next core start and dropped there by its id.
    if let Some(path) = journaled
        && let Err(error) = fs::remove_file(path)
    {
        eprintln!("nunchiro hook: journal cleanup failed: {error}");
    }
    Ok(decision.filter(|d| match name.as_str() {
        "UserPromptSubmit" => nunchiro_core::board::nudge::is_context(d),
        "PreToolUse" | "PostToolUse" => nunchiro_core::room::is_hook_output(&name, d),
        _ => true,
    }))
}
/// A shell call that is one `nunchiro hands` line the Home lock runs unasked (`home_lock::hands_unasked`), the same rule
/// as Claude's hook. Anything else goes on to the core, which asks the owner.
fn hands_call(home: &Path, id: &str, payload: &serde_json::Value) -> bool {
    let grants = nunchiro_core::folder_grant::load(home, id);
    let folders =
        nunchiro_core::send_command::seat_folders(home, grants.start.as_deref(), &grants.granted);
    payload["tool_name"] == "Bash"
        && payload["tool_input"]["command"].as_str().is_some_and(|c| {
            nunchiro_core::home_lock::hands_unasked(
                c,
                env::var_os("PATH").as_deref(),
                &env::current_exe().unwrap_or_default(),
                &folders,
            )
        })
}
/// How long a hook waits for the core's answer before it writes its journal file and goes on waiting.
const QUICK: Duration = Duration::from_millis(200);
/// Base socket read bound in `exchange` before adding `--hold`'s `HOLD_MS`.
const EXCHANGE_BASE_MS: u64 = 1_600;
/// One hook event to the core and the core's answer to it, if it gave one; the read waits `extra` longer for a hold.
/// `slow` runs once if no answer came within `QUICK`; the time it takes counts against the same read bound.
pub(crate) fn exchange(
    home: &Path,
    event: &Event,
    started_ms: u64,
    extra: Duration,
    slow: &mut dyn FnMut(),
) -> Result<Option<serde_json::Value>, String> {
    // A missing/rotated session token never falls back to owner authority.
    let token = env::var("NUNCHIRO_TOKEN").map_err(|e| e.to_string())?;
    let mut stream = UnixStream::connect(home.join("core.sock")).map_err(|e| e.to_string())?;
    let bound = std::time::Instant::now() + Duration::from_millis(EXCHANGE_BASE_MS) + extra;
    stream
        .set_read_timeout(Some(QUICK))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_millis(100)))
        .map_err(|e| e.to_string())?;
    let envelope = Envelope {
        token,
        request: Request::Session(nunchiro_core::api::SessionReq::Hook {
            id: event.session_id.clone(),
            event: event.event.clone(),
            payload: event.payload.clone(),
        }),
    };
    let mut envelope = serde_json::to_value(&envelope).map_err(|e| e.to_string())?;
    envelope["started_ms"] = started_ms.into();
    let mut bytes = serde_json::to_vec(&envelope).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    stream.write_all(&bytes).map_err(|e| e.to_string())?;
    let mut line = String::new();
    let mut reader = BufReader::new((&stream).take(65536));
    match reader.read_line(&mut line) {
        // Nothing yet (what did arrive stays in `line` and the reader): `slow`, then the rest of the bound.
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            slow();
            let left = bound.saturating_duration_since(std::time::Instant::now());
            // A core that answered and closed while `slow` ran: macOS refuses the option on such a socket (EINVAL).
            // Its answer is already here and the read below ends at once, so the old timeout is as good.
            match stream.set_read_timeout(Some(left.max(Duration::from_millis(1)))) {
                Err(e) if e.raw_os_error() == Some(libc::EINVAL) => {}
                set => set.map_err(|e| e.to_string())?,
            }
            reader.read_line(&mut line).map_err(|e| e.to_string())?;
        }
        read => {
            read.map_err(|e| e.to_string())?;
        }
    }
    let response: Response = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match response? {
        Reply::HookDecision { decision } => Ok(decision),
        Reply::Ack => Ok(None),
        _ => Err("unexpected hook reply".into()),
    }
}

/// Ticket 1002 lane 1, layer 2: the Home seat lock's PreToolUse hook (`nunchiro_core::home_lock::decide`). `args`:
/// `--mode <name>` (the start's effective mode; anything else is Ask). Decided here; only an outward tool
/// asks the core, to spend the owner's yes for this exact call. Fail closed (Fable check M1): a payload it cannot read
/// exits 2 and a failed run blocks (`onFailure`), so Claude refuses the call; a core that is down or says no refuses it.
/// The largest tool call the lock reads (a Write of a big file included); a larger one is refused, never judged in part.
pub(crate) const PAYLOAD_MAX: u64 = nunchiro_core::queue::HOOK_PAYLOAD_MAX;
/// A `nunchiro` line runs unasked only when its `nunchiro` is this CLI, not one the seat put first on PATH
/// (`home_lock::own_cli`, against the seat's writable `folders`).
fn own_cli(command: &str, folders: &[std::path::PathBuf]) -> bool {
    nunchiro_core::home_lock::own_cli(
        command,
        env::var_os("PATH").as_deref(),
        &env::current_exe().unwrap_or_default(),
        folders,
    )
}

/// A `nunchiro` line whose `nunchiro` is not this CLI asks, and says why (Full access, shell included asks nothing).
fn ask_if_foreign_nunchiro(
    tool: &str,
    mode: nunchiro_core::home_lock::Mode,
    input: &serde_json::Value,
    folders: &[std::path::PathBuf],
) {
    let command = input.get("command").and_then(serde_json::Value::as_str);
    let Some(c) = command.filter(|c| {
        tool == "Bash"
            && mode != nunchiro_core::home_lock::Mode::FullShell
            && (nunchiro_core::home_lock::nunchiro_line(c)
                || nunchiro_core::home_lock::hands_line(c))
            && !own_cli(c, folders)
    }) else {
        return;
    };
    let out = nunchiro_core::home_lock::hook_output(
        "ask",
        &format!(
            "Home seat: the `nunchiro` in `{}` is not the Nunchiro CLI (another comes first on PATH, or PATH holds a folder this conversation can write), so it asks",
            c.split(' ')
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
                .escape_default()
        ),
    );
    println!("{}", pinned(out, tool, input));
    std::process::exit(0);
}

/// A `nunchiro` line the hook allows or asks about runs the CLI the core ships, by its full path, whatever PATH the
/// shell has: the answer hands Claude the call with that first word (`updatedInput`, which replaces the whole input).
fn pinned(mut out: serde_json::Value, tool: &str, input: &serde_json::Value) -> serde_json::Value {
    let decided = out["hookSpecificOutput"]["permissionDecision"].as_str();
    let line = input
        .get("command")
        .and_then(serde_json::Value::as_str)
        .filter(|_| tool == "Bash" && matches!(decided, Some("allow" | "ask")))
        .and_then(|c| nunchiro_core::home_lock::pin_cli(c, &env::current_exe().ok()?));
    if let Some(line) = line {
        let mut updated = input.clone();
        updated["command"] = line.into();
        out["hookSpecificOutput"]["updatedInput"] = updated;
    }
    out
}

pub fn home_lock(home: &Path, args: &[String]) -> ! {
    use nunchiro_core::home_lock::{ASK_SHELL, Decision, Mode, NO_CARD, hook_output, spend};
    let (mode, no_mcp, allow_home_connectors, bot_id) = parse_home_lock_flags(args);
    let (cwd, tool, input) = read_home_lock_call();
    // The folders the owner gave this run (`folder_grant`): its file writes there run unasked, and a removed one is
    // refused. No session or no file: no grant, the lock's own rules decide.
    let grants = env::var("NUNCHIRO_SESSION")
        .map(|id| nunchiro_core::folder_grant::load(home, &id))
        .unwrap_or_default();
    if let Some(verdict) =
        nunchiro_core::folder_grant::decide(&tool, &input, cwd.as_deref(), &grants)
    {
        let out = match verdict {
            nunchiro_core::folder_grant::Verdict::Allow(why) => hook_output("allow", why),
            nunchiro_core::folder_grant::Verdict::Ask(why) => hook_output("ask", why),
            nunchiro_core::folder_grant::Verdict::Deny(why) => hook_output("deny", why),
        };
        println!("{out}");
        std::process::exit(0);
    }
    use nunchiro_core::send_command;
    // The folders this seat can write: its start folder (never the shell's current one), its artifact folders and its
    // grants. A command card is read and bound against them, at staging and here.
    let folders = send_command::seat_folders(home, grants.start.as_deref(), &grants.granted);
    let bind = |input: &serde_json::Value| {
        nunchiro_core::home_lock::bound(&tool, input, cwd.as_deref(), &folders).and_then(|call| {
            env::var("NUNCHIRO_TOKEN")
                .map_err(|e| e.to_string())
                .and_then(|token| spend(&home.join("core.sock"), &token, &tool, &call))
        })
    };
    // A send command the owner named (or set in Settings) runs only as its spent Outbox card: run directly, in any
    // spelling, it is refused with the way to stage it. Full access, shell included runs every shell command unasked,
    // so the hook stays out there (that mode's page says the card is not enforced).
    let command = input.get("command").and_then(serde_json::Value::as_str);
    // A `nunchiro` line whose `nunchiro` is not this CLI asks, before anything else reads it as a stage line.
    ask_if_foreign_nunchiro(&tool, mode, &input, &folders);
    // Staging a card (`nunchiro outbox stage --command '<program> ...'`) names the program and sends nothing: it goes
    // on to the lock's own rule, which lets it through.
    if let Some(command) = command.filter(|c| {
        tool == "Bash" && mode != Mode::FullShell && !nunchiro_core::home_lock::stage_line(c)
    }) {
        let commands = [grants.commands.clone(), send_command::configured(home)].concat();
        let named = send_command::sent_by(command, &commands)
            .or_else(|| send_command::other_spelling(command, &commands));
        if let Some(program) = named {
            // As the general command card (`home_lock::decide`): a run outside Claude's sandbox never spends a card.
            let unsandboxed = input
                .get("dangerouslyDisableSandbox")
                .is_some_and(|v| v != &serde_json::Value::Bool(false));
            let out = match if unsandboxed {
                Err("a send command never runs outside Claude's sandbox".to_string())
            } else {
                bind(&input)
            } {
                Ok(_card) => hook_output(
                    "allow",
                    "Home seat: the owner said yes to this exact send on its Outbox card",
                ),
                Err(e) => hook_output(
                    "deny",
                    &format!(
                        "Home seat: {} sends only through an Outbox card. Stage it: nunchiro outbox stage --command '{} <full path to each file>' --source \"<what it answers>\", every word a full path or a flag; after the user's yes, run exactly that line once. ({e})",
                        program.display(),
                        program.display()
                    ),
                ),
            };
            println!("{out}");
            std::process::exit(0);
        }
    }
    let out = match nunchiro_core::home_lock::decide_locked_for_seat(
        &tool,
        &input,
        mode,
        home,
        no_mcp,
        allow_home_connectors,
        bot_id,
    ) {
        Decision::Mode => None,
        Decision::Allow(why) => Some(hook_output("allow", why)),
        Decision::Ask(why) => Some(hook_output("ask", why)),
        Decision::Deny(why) => Some(hook_output("deny", why)),
        Decision::Spend => Some(
            // A command card's line is hashed with its files as they are now (`outbox::bound`).
            match bind(&input) {
                Ok(_card) => hook_output(
                    "allow",
                    "Home seat: the owner said yes to this exact call on its Outbox card",
                ),
                // A shell line with no approved card is an ordinary command: it asks, as every one does.
                Err(_) if tool == nunchiro_core::home_lock::COMMAND => {
                    hook_output("ask", ASK_SHELL)
                }
                Err(e) => {
                    eprintln!("Home seat lock: {e}");
                    hook_output("deny", NO_CARD)
                }
            },
        ),
    };
    if let Some(out) = out {
        println!("{}", pinned(out, &tool, &input));
    }
    std::process::exit(0);
}

fn read_home_lock_call() -> (Option<PathBuf>, String, serde_json::Value) {
    let mut payload = vec![];
    let call = std::io::stdin()
        .take(PAYLOAD_MAX + 1)
        .read_to_end(&mut payload)
        .ok()
        .filter(|n| *n as u64 <= PAYLOAD_MAX)
        .and_then(|_| serde_json::from_slice::<serde_json::Value>(&payload).ok());
    let cwd = call
        .as_ref()
        .and_then(|v| v.get("cwd")?.as_str().map(std::path::PathBuf::from));
    let Some((tool, input)) = call.and_then(|v| {
        let tool = v.get("tool_name")?.as_str()?.to_string();
        Some((tool, v.get("tool_input").cloned().unwrap_or_default()))
    }) else {
        eprintln!("Home seat lock: this tool call could not be read, so it is refused");
        std::process::exit(2);
    };
    (cwd, tool, input)
}

fn parse_home_lock_flags(
    args: &[String],
) -> (nunchiro_core::home_lock::Mode, bool, bool, Option<&str>) {
    use nunchiro_core::home_lock::{
        ALLOW_HOME_CONNECTORS_FLAG, NO_HOME_CONNECTORS_FLAG, NO_MCP_FLAG, named,
    };
    let mode = match args {
        [flag, mode, ..] if flag == "--mode" => named(mode),
        _ => named(""),
    };
    let no_mcp = args.iter().any(|a| a == NO_MCP_FLAG);
    // Fail-closed by default: legacy Mail/Calendar cloud connectors require explicit opt-in.
    let allow_home_connectors = !no_mcp
        && !args.iter().any(|a| a == NO_HOME_CONNECTORS_FLAG)
        && args.iter().any(|a| a == ALLOW_HOME_CONNECTORS_FLAG);
    let bot_id = args
        .windows(2)
        .find_map(|w| (w[0] == "--bot").then_some(w[1].as_str()));
    (mode, no_mcp, allow_home_connectors, bot_id)
}

/// Ticket 1130 S1: every Claude session's own PreToolUse hook (`nunchiro_core::outward`): an outward call asks, in
/// every permission mode, decided here without the core (a core that is down never opens it). `--home-lock`: a locked
/// Home seat, whose lock hook gates its connector calls by the Outbox card; only shell publish commands ask here. A
/// payload it cannot read asks too. Ticket 1149, `--codex`: every Codex session's, where the same call waits for the
/// owner's card (`codex_card`) and a payload it cannot read is refused. Ticket 1151: an outward call the card would
/// not show whole (`shown_whole`) is refused for Claude too, not asked; a call that is not outward is not looked at.
/// A shell command that is not one plain command goes back to its agent first (`stopped`).
pub fn outward(home: &Path, args: &[String]) -> ! {
    use nunchiro_core::{
        home_lock::hook_output,
        outward::{kind_in_home, kind_in_project},
    };
    let started = Instant::now();
    let locked = args.iter().any(|a| a == "--home-lock");
    let codex = args.iter().any(|a| a == "--codex");
    let vaulted =
        args.iter().any(|a| a == "--vaulted") || std::env::var_os("NUNCHIRO_VAULTED").is_some();
    let mut payload = vec![];
    let call = std::io::stdin()
        .take(PAYLOAD_MAX + 1)
        .read_to_end(&mut payload)
        .ok()
        .filter(|n| *n as u64 <= PAYLOAD_MAX)
        .and_then(|_| serde_json::from_slice::<serde_json::Value>(&payload).ok());
    let out = match call
        .as_ref()
        .and_then(|v| Some((v.get("tool_name")?.as_str()?, v)))
    {
        Some(_) if vaulted => Some(hook_output("deny", "operation not granted")),
        None if codex || vaulted => Some(hook_output(
            "deny",
            "Nunchiro could not read this tool call, so it is refused",
        )),
        None => Some(hook_output(
            "ask",
            "Nunchiro could not read this tool call, so it asks",
        )),
        Some((tool, v)) => {
            let input = v.get("tool_input").unwrap_or(&serde_json::Value::Null);
            if locked {
                kind_in_home(tool, input)
            } else {
                kind_in_project(tool, input)
            }
        }
        .filter(|k| !(locked && !codex && k.mcp()))
        .and_then(|k| {
            let hold = Duration::from_millis(nunchiro_core::queue::HOLD_MS);
            stopped(home, v, k, (locked, codex), (started, hold))
        }),
    };
    if let Some(out) = out {
        println!("{out}");
    }
    std::process::exit(0);
}

/// The answer to an outward call. A shell command that is not one plain command goes back to its agent with fixed words,
/// but only when the core says so (twice in a turn). Everything else is the owner's card, or a refusal: a plain command,
/// a locked Home seat, an MCP tool, a call that the card cannot show whole, no core, and any other answer of the core.
/// `(started, hold)`: when this hook began and how long a card may be held. Codex runs the tool when the hook is late,
/// so the question to the core takes its time from the card's.
fn stopped(
    home: &Path,
    call: &serde_json::Value,
    kind: nunchiro_core::outward::Kind,
    (locked, codex): (bool, bool),
    (started, hold): (Instant, Duration),
) -> Option<serde_json::Value> {
    use nunchiro_core::{
        home_lock::hook_output,
        outward::{GOES_BACK, one_plain_command},
    };
    let command = call["tool_input"]["command"].as_str().unwrap_or_default();
    let may_go_back = !locked && !kind.mcp() && !one_plain_command(command) && fits_a_card(call);
    if may_go_back && core_returns(home, started) {
        return Some(hook_output("deny", GOES_BACK));
    }
    match codex {
        true => codex_card(home, call, kind, (started, hold)),
        false if shown_whole(call) => Some(hook_output("ask", kind.reason())),
        false => Some(hook_output(
            "deny",
            &not_shown(kind, "it has a field named like a secret"),
        )),
    }
}
/// Whether the core lets this session's stopped command go back. It gets nothing of the call, and only its explicit yes
/// counts: no session, no core, an error, a late or an unknown answer is a no.
fn core_returns(home: &Path, started: Instant) -> bool {
    let ask = || {
        let id = env::var("NUNCHIRO_SESSION").map_err(|e| e.to_string())?;
        let event = Event::new(id, "OutwardStopped".into(), serde_json::json!({}))?;
        exchange(home, &event, began_ms(started), Duration::ZERO, &mut || {})
    };
    matches!(ask(), Ok(Some(answer)) if answer["outward"] == "return")
}
/// The wall clock at `started`, as the core takes it.
pub(crate) fn began_ms(started: Instant) -> u64 {
    nunchiro_core::queue::now_ms().saturating_sub(started.elapsed().as_millis() as u64)
}
/// Whether a held card can carry this call: whole, and in the 64 KiB of a hook event.
fn fits_a_card(call: &serde_json::Value) -> bool {
    let mut payload = call.clone();
    payload["nunchiro_hold"] = true.into();
    payload.to_string().len() <= 65536 && shown_whole(call)
}

/// Tickets 1149 round 2 and 1151: the owner never allows what the card does not show. The card's text is the call's
/// input as the hook event carries it, and `Event::new` leaves out every field named like a secret (at any depth),
/// while the agent would run the call with them. False too when no event can be made of the call.
fn shown_whole(call: &serde_json::Value) -> bool {
    Event::new(String::new(), String::new(), call.clone())
        .is_ok_and(|e| e.payload["tool_input"] == call["tool_input"])
}
/// What the agent is told when its outward call is refused for that (`why`); a field's name and value are not repeated.
fn not_shown(kind: nunchiro_core::outward::Kind, why: &str) -> String {
    format!(
        "{}: this call cannot be shown whole on Nunchiro's card ({why}), so the user was not asked and it did not run",
        kind.reason().split(':').next().unwrap_or_default()
    )
}

/// Ticket 1149: Codex 0.161 has no "ask" for a PreToolUse hook: only "deny" (or exit 2) stops the tool, and a hook that
/// answers anything else, fails or times out lets it run (probe 2026-11-26, docs/cli.md). So the hook asks itself: the
/// call goes to the core as a held permission request (`--hold`'s path), the owner answers its card, and everything
/// but the owner's allow is a deny: a deny, no window to ask, no answer in `HOLD_MS`, no core, no token, any error.
/// `None` (no output): the owner allowed it and Codex runs the tool.
fn codex_card(
    home: &Path,
    call: &serde_json::Value,
    kind: nunchiro_core::outward::Kind,
    (started, hold): (Instant, Duration),
) -> Option<serde_json::Value> {
    use nunchiro_core::{home_lock::hook_output, queue};
    let head = kind.reason().split(':').next().unwrap_or_default();
    let mut payload = call.clone();
    payload["nunchiro_hold"] = true.into();
    let event = env::var("NUNCHIRO_SESSION")
        .map_err(|e| e.to_string())
        .and_then(|id| Event::new(id, "PermissionRequest".into(), payload));
    // Round 2: a call too large for a card, or with a field the event drops (`shown_whole`), is refused, not asked.
    if !fits_a_card(call) {
        let why = "it is over 64 KiB, or has a field named like a secret";
        return Some(hook_output("deny", &not_shown(kind, why)));
    }
    let asked = event.and_then(|event| {
        let left = hold.saturating_sub(started.elapsed());
        exchange(home, &event, began_ms(started), left, &mut || {})
    });
    let decision = match &asked {
        Ok(Some(d)) => &d["hookSpecificOutput"]["decision"],
        Ok(None) => &serde_json::Value::Null,
        Err(e) => {
            eprintln!("nunchiro hook: {e}");
            &serde_json::Value::Null
        }
    };
    if decision["behavior"] == "allow" {
        return None;
    }
    // The owner's own deny carries their words (or the plain "do not retry"); anything else names why nothing ran.
    let unanswered = format!(
        "{head}: Nunchiro asks the user before every outward action and got no yes, so this did not run. Tell the user; they answer in Nunchiro"
    );
    let why = match decision["behavior"] == "deny" {
        true => decision["message"].as_str().unwrap_or(queue::DENY_PLAIN),
        false => &unanswered,
    };
    Some(hook_output("deny", why))
}

/// Ticket 1036: Claude Code's status line command in a Nunchiro session. Claude pipes it JSON with `rate_limits`
/// (`five_hour`, `seven_day`: `used_percentage`, `resets_at`); only `rate_limits` goes to the core, as a `StatusLine`
/// hook of this session (its token), for the usage bar. The user's own status line command (project local, project,
/// then their Claude settings, as Claude Code layers them) runs with the same input and its output is the line, so
/// the user's status line is unchanged. The core is waited on at most `STATUS_WAIT`; it never blocks the line.
const STATUS_WAIT: Duration = Duration::from_millis(500);
pub fn statusline(home: &Path) {
    let mut input = vec![];
    if std::io::stdin()
        .take(1 << 20)
        .read_to_end(&mut input)
        .is_err()
    {
        return;
    }
    let (tx, rx) = mpsc::channel();
    if let Some(payload) = forwarded(&input) {
        let home = home.to_path_buf();
        thread::spawn(move || {
            let _ = tx.send(tell(&home, payload));
        });
    }
    if let Some(command) = own_status_line() {
        let child = std::process::Command::new("/bin/sh")
            .args(["-c", &command])
            .stdin(std::process::Stdio::piped())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&input);
            }
            let _ = child.wait();
        }
    }
    let _ = rx.recv_timeout(STATUS_WAIT);
}
/// What of the status line JSON goes to the core: `rate_limits` (ticket 1036) and `context_window` (ticket 1048, the
/// session's real window for the Context widget), each only when it is an object; None when neither is.
fn forwarded(input: &[u8]) -> Option<serde_json::Value> {
    let v = serde_json::from_slice::<serde_json::Value>(input).ok()?;
    let out: serde_json::Map<_, _> = ["rate_limits", "context_window"]
        .into_iter()
        .filter(|k| v[*k].is_object())
        .map(|k| (k.to_string(), v[k].clone()))
        .collect();
    (!out.is_empty()).then_some(out.into())
}
fn tell(home: &Path, payload: serde_json::Value) -> Result<(), String> {
    let id = env::var("NUNCHIRO_SESSION").map_err(|e| e.to_string())?;
    let token = env::var("NUNCHIRO_TOKEN").map_err(|e| e.to_string())?;
    let mut stream = UnixStream::connect(home.join("core.sock")).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(STATUS_WAIT))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(STATUS_WAIT))
        .map_err(|e| e.to_string())?;
    let envelope = Envelope {
        token,
        request: Request::Session(nunchiro_core::api::SessionReq::Hook {
            id,
            event: "StatusLine".into(),
            payload,
        }),
    };
    let mut bytes = serde_json::to_vec(&envelope).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    stream.write_all(&bytes).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream.take(65536))
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(())
}
/// The status line command the user set, read as Claude Code layers settings: the folder's
/// `.claude/settings.local.json`, then `.claude/settings.json`, then the account's (`CLAUDE_CONFIG_DIR`) or
/// `~/.claude/settings.json`. Ours (in the session's `--settings` file) is never one of these.
fn own_status_line() -> Option<String> {
    let user = env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude")));
    let files = [
        Some(PathBuf::from(".claude/settings.local.json")),
        Some(PathBuf::from(".claude/settings.json")),
        user.map(|u| u.join("settings.json")),
    ];
    files.into_iter().flatten().find_map(|f| {
        let v: serde_json::Value = serde_json::from_slice(&fs::read(f).ok()?).ok()?;
        let command = v["statusLine"]["command"].as_str()?.trim().to_string();
        // A line that names this command again would run itself.
        (!command.is_empty() && !command.contains("hook statusline")).then_some(command)
    })
}

#[cfg(test)]
#[path = "hook_late_tests.rs"]
mod late_tests;
#[cfg(test)]
mod tests {
    use super::forwarded;
    use serde_json::json;
    /// Ticket 1048: the status line's `context_window` goes to the core beside `rate_limits`; without it, the payload is
    /// what ticket 1036 sent.
    #[test]
    fn t1048_statusline_forwards_context_window() {
        let limits = json!({"five_hour": {"used_percentage": 12.0, "resets_at": 1}});
        let window = json!({"context_window_size": 1_000_000, "used_percentage": 36});
        let both = json!({"model": {"id": "x"}, "rate_limits": limits, "context_window": window});
        assert_eq!(
            forwarded(both.to_string().as_bytes()),
            Some(json!({"rate_limits": limits, "context_window": window}))
        );
        let old = json!({"model": {"id": "x"}, "rate_limits": limits});
        assert_eq!(
            forwarded(old.to_string().as_bytes()),
            Some(json!({"rate_limits": limits}))
        );
        let only = json!({"context_window": window, "rate_limits": null});
        assert_eq!(
            forwarded(only.to_string().as_bytes()),
            Some(json!({"context_window": window}))
        );
        assert_eq!(forwarded(br#"{"model":{"id":"x"}}"#), None);
        assert_eq!(forwarded(b"not json"), None);
    }

    /// Guards the hold budget constants (`HOLD_MS`, `EXCHANGE_BASE_MS`, `HOOK_BOUND_MS`, `HOLD_HOOK_TIMEOUT_SECS`) and
    /// confirms the pre-upgrade `LEGACY_HOLD_MS` cap ends 10 s before an older Codex session's 1,810 s hook timeout.
    #[test]
    fn hold_wait_budgets_nest_between_core_hold_and_agent_timeout() {
        let hold_ms = nunchiro_core::queue::HOLD_MS;
        let exchange_ms = super::EXCHANGE_BASE_MS + hold_ms;
        let run_ms = nunchiro_core::queue::HOOK_BOUND_MS + hold_ms;
        let agent_ms = nunchiro_core::queue::HOLD_HOOK_TIMEOUT_SECS * 1_000;
        assert_eq!(hold_ms, 12 * 60 * 60 * 1_000);
        assert!(hold_ms < exchange_ms && exchange_ms < run_ms && run_ms < agent_ms);
        assert_eq!(nunchiro_core::queue::LEGACY_HOLD_MS, 30 * 60 * 1_000);
        assert_eq!(nunchiro_core::queue::LEGACY_HOLD_MS + 10_000, 1_810 * 1_000);
    }
}
