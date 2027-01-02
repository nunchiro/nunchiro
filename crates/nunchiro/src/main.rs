use nunchiro_core::api::{ChatReq, MachineReq, PermissionReq, SessionReq};
mod agent;
mod board; // V2.5-35
mod bot;
mod bot_face;
mod browser; // V2.5-20
mod diagnose; // v2-13b
mod events; // ticket 573 slice 2
mod extensions; // ticket 455
mod hands;
mod hook;
mod layout;
mod life;
#[cfg(test)]
mod life_tests;
mod mac_wait;
mod machine; // v1a-06
mod machines_cli;
mod mcp; // ticket 573
mod memory;
mod next_hint;
mod outbox; // ticket 1002 lane 2
mod page;
mod place;
mod plugin;
mod projects;
mod provider;
mod rights_hook;
mod routine;
mod skill; // V2.5-31
mod token; // ticket 573
mod tree;
mod trigger;
// v1b-14
#[path = "../../../app/src-tauri/src/passwd.rs"]
mod passwd; // ticket 1082 round 2: the account's home, which HOME cannot move
mod schedule; // ticket 993
mod task; // ticket 990 slice g
mod task_m2; // M2 §3.7 Work Item CLI ops
mod update; // ticket 1082
#[cfg(test)]
mod update_bin_sync_tests;
mod update_claims; // ticket 1082 round 3: shared with the app
mod widget;
mod work;
mod worktree;
use nunchiro_core::{
    accounts::{SignedIn, agent_name},
    api::*,
    export, server,
};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

// v1a-23: what the CLI prints when a session asked for one of the two human actions.
pub(crate) const WAITING: &str = "waiting for the owner in the Nunchiro window";
// v1a-23: set on the helper that finishes a `serve restart` asked from inside a session (the asking process's pid).
const RESTARTER: &str = "NUNCHIRO_RESTARTER";
/// F24: `scripts/build-rc.sh` stamps each RC; a build without a stamp (cargo, the owner's) never replaces a core.
const BUILD: Option<&str> = option_env!("NUNCHIRO_BUILD");
/// `scripts/build-release.sh` stamps each official release. It orders cores for `serve update` as `BUILD` does, but it
/// is not the mark of an RC: nothing is refused on the owner's home, where the official app's core lives.
const RELEASE: Option<&str> = option_env!("NUNCHIRO_RELEASE");
/// Ticket 1082: this binary's git commit (build.rs). A core of another commit from this same install is replaced by
/// `serve update`, so a build swapped in place takes over the core without a stamp.
const COMMIT: Option<&str> = option_env!("NUNCHIRO_GIT_SHA");

fn channel_from_stamps(
    build: Option<&str>,
    release: Option<&str>,
) -> nunchiro_core::hands::Channel {
    if build.is_some() {
        nunchiro_core::hands::Channel::Rc
    } else if release.is_some() {
        nunchiro_core::hands::Channel::Release
    } else {
        nunchiro_core::hands::Channel::Dev
    }
}

fn main() {
    nunchiro_core::hands::peer_sig::init_process_channel(channel_from_stamps(BUILD, RELEASE))
        .expect("process channel initialized once at startup");
    if let Err(e) = run() {
        if env::args()
            .skip(1)
            .take_while(|a| a != "--")
            .any(|a| a == "--json")
        {
            let code = WireRefusalCode::parse(&e).map(|c| c.as_str().to_string());
            eprintln!("{}", serde_json::json!({ "error": e, "code": code }));
        } else {
            eprintln!("nunchiro: {e}");
        }
        // Ticket 573 slice 2 (T3): 2 says the agent waits on a question or permission, so a script can answer it.
        std::process::exit(
            if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::AgentBlocked) {
                2
            } else {
                1
            },
        );
    }
}
fn home() -> Result<PathBuf, String> {
    let path = match env::var_os("NUNCHIRO_HOME") {
        Some(set) => PathBuf::from(set),
        None => default_home(
            cfg!(debug_assertions),
            &env::current_exe().map_err(|e| e.to_string())?,
            env::var_os("HOME"),
        )?,
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        Err("NUNCHIRO_HOME must be absolute".into())
    }
}
/// The home when NUNCHIRO_HOME is unset: `~/.nunchiro` for a release build. Ticket 1130 (11-20 incident: a debug build
/// from a worktree ran on the owner's `~/.nunchiro` and tried to replace the owner's core): a debug build uses
/// `nunchiro-home` in the folder of its executable (`target/debug`) instead.
fn dispatch_early(home: &Path, args: &[String]) -> Option<Result<(), String>> {
    match args.first().map(String::as_str) {
        Some("machine") => Some(machine::run(home, &args[1..])),
        Some("machines") => Some(machines_cli::run(home, &args[1..])),
        Some("place") => Some(place::run(home, &args[1..])),
        Some("projects") => Some(projects::run(home, &args[1..])),
        Some("provider") => Some(provider::run(home, &args[1..])),
        Some("tree") => Some(tree::run(home, &args[1..])),
        Some("life") => Some(life::run(home, &args[1..])),
        Some("hands") => Some(hands::run(home, &args[1..])),
        Some("hold") => Some(nunchiro_core::holder::main(home, &args[1..])),
        Some("backup") => Some(
            match args[1..].iter().map(String::as_str).collect::<Vec<_>>()[..] {
                [] => nunchiro_core::database::backup_state(home).map(|said| println!("{said}")),
                ["to", mac] => ensure_core(home)
                    .and_then(|()| call_local(home, nunchiro_core::database::backup_to(mac)))
                    .and_then(|_| nunchiro_core::database::backup_state(home))
                    .map(|said| println!("{said}")),
                _ => Err("usage: nunchiro backup [to <mac>|off]".into()),
            },
        ),
        Some("store") if args.get(1).is_some_and(|a| a == "restore") => {
            let done = match args[2..].iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["--file", file] => nunchiro_core::database::restore_file(home, Path::new(file)),
                [number] if let Ok(number) = number.parse() => {
                    nunchiro_core::database::restore(home, number)
                }
                _ => Err("usage: nunchiro store restore <number> | --file <copy>".into()),
            };
            Some(done.map(|done| println!("{done}")))
        }
        Some("store") => Some(
            nunchiro_core::database::move_home(home, args[1..].join(" ").as_str()).map(|counts| {
                for (what, n) in counts {
                    println!("{n:>9} {what}");
                }
                println!("equal to the files");
            }),
        ),
        Some(v @ ("export" | "import")) => Some(export::run(home, v, &args[1..])),
        _ => None,
    }
}

fn default_home(
    debug: bool,
    exe: &Path,
    user_home: Option<std::ffi::OsString>,
) -> Result<PathBuf, String> {
    if debug {
        return Ok(exe.parent().unwrap_or(exe).join("nunchiro-home"));
    }
    user_home
        .map(|h| PathBuf::from(h).join(".nunchiro"))
        .ok_or_else(|| "HOME is not set".into())
}
fn run() -> Result<(), String> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    // v1a-06: this is before any threads are started.
    if args.first().map(String::as_str) == Some("--machine") {
        let alias = args.get(1).ok_or("missing machine alias")?.clone();
        nunchiro_core::machines::valid_alias(&alias)?;
        unsafe {
            env::set_var("NUNCHIRO_MACHINE", alias);
        }
        args.drain(..2);
    }
    if args == ["--version"] {
        match option_env!("NUNCHIRO_GIT_SHA") {
            Some(sha) => println!("nunchiro {} ({sha})", env!("CARGO_PKG_VERSION")),
            None => println!("nunchiro {}", env!("CARGO_PKG_VERSION")),
        }
        return Ok(());
    }
    let home = home()?;
    // v1a-06 machine, v2-1a hold (a session's PTY holder, internal); export and import need no core.
    if let Some(res) = dispatch_early(&home, &args) {
        return res;
    }
    if args == ["serve"] && env::var_os("NUNCHIRO_MACHINE").is_none() {
        let user_home = env::var_os("HOME").map(PathBuf::from);
        refuse_rc_core_start(BUILD, &home, user_home.as_deref())?;
        // Ticket 575: `serve` reads the login shell's PATH once it holds the core lock, before any thread.
        nunchiro_core::login_path::request();
        // v2-1a: holders run as `nunchiro hold` from this binary.
        nunchiro_core::holder::use_executable(env::current_exe().map_err(|e| e.to_string())?);
        if let Some(build) = BUILD.or(RELEASE).and_then(|b| b.parse().ok()) {
            let _ = server::BUILD.set(build);
        }
        if let Some(commit) = COMMIT {
            let _ = server::COMMIT.set(commit.into());
        }
        return server::serve(&home);
    }
    if args == ["--help"] || args.is_empty() {
        println!(
            "nunchiro serve [stop [--yes]]\nnunchiro serve status [--json]\nnunchiro session start --kind claude|codex|shell --project DIR [--worktree] [--no-mcp] [--skill <name>]... [--mcp <name>]... [--hat <bot-id>] [--label TEXT] [--model MODEL] [--effort LEVEL] [--resume ID] [--account LABEL] [--env KEY=VALUE]... [-- ARGS...]\nnunchiro session start --agent acp:NAME --project DIR [--worktree] [--no-mcp] [--label TEXT] [--model MODEL] [--effort LEVEL] [--resume ID]\nnunchiro session list|read|send-text|send-keys|close|label|resize\nnunchiro snapshot --json\nnunchiro widget new NAME\nnunchiro widget allow NAME --read|--act\nnunchiro permission-answers on|off [--project DIR]\nNUNCHIRO_HOME defaults to ~/.nunchiro (a debug build: nunchiro-home beside its binary); settings.json supports disable_hook_injection and worktrees_dir.\nread emits JSON byte replay; send-text writes exact text, send-keys enter submits."
        );
        println!(
            "nunchiro agent start|failover|prompt|send|wait|read|get|list|close|send-keys|cancel|ask|reply|check\nnunchiro events [--project DIR] [--since ID]\nnunchiro agent thread read THREAD\nnunchiro worktree create|open|list|remove\nnunchiro layout <command> (see nunchiro layout --help)\nnunchiro session open --project DIR -- COMMAND\nnunchiro serve restart\nnunchiro serve update\nnunchiro diagnose [--summary]\nnunchiro account list [--json]\nnunchiro account codex-reset [--reason TEXT] [--account ID] [--yes]\nnunchiro account leads-any on|off\nnunchiro account version-check on|off (off by default, opt-in)\nnunchiro browser open|goto|snapshot|screenshot|click|fill|select|press|scroll|tabs|tab|handoff|lease ARGS (inside a session)"
        );
        println!(
            "nunchiro --machine <m> ...\nnunchiro machine status|list|meta [<args>]\nnunchiro machines [--json]\nnunchiro machines show|set|when|link|unlink|propose [<args>]\nnunchiro --version\nnunchiro hold <session-id> (internal: a session's PTY holder, started by the core)\nnunchiro export FILE (your data, never tokens or sign-ins)\nnunchiro import FILE (into a fresh home)\nnunchiro skill get nunchiro [--file NAME] [--full]\nnunchiro skill get orchestration [--file NAME] [--full]\nnunchiro skill get classic [--file NAME] [--full]\nnunchiro skill get team [--file NAME] [--full]\nnunchiro skill get <name> [--file PATH] [--project DIR] [--json]\nnunchiro skill list [--project DIR] [--json]\nnunchiro skill find <query> [--project DIR] [--limit N] [--json]\nnunchiro skill propose <name> --file <file> [--item <id>]\nnunchiro skill undo <name>"
        ); // v1a-06, v2-1a, V2.5-31
        println!(
            "nunchiro mcp -- a stdio MCP server: the agent, worktree and room verbs as tools\nnunchiro token create --scope read|supervised|full|trigger [--project DIR] [--expires 30m|12h|7d]\nnunchiro token list|revoke [--json] [ID]\nnunchiro api schema -- the local API as JSON Schema (docs/api.md)\nnunchiro plugin new|check|list|on|off|allow|run|remove|catalog|install ARGS (docs/plugins.md)\nnunchiro trigger add|provider|list|fire|pause|resume|remove|propose ARGS (docs/triggers.md)"
        ); // ticket 573
        println!(
            "nunchiro extensions list|show|new|on|off|mcp [<args>] (nunchiro extensions --help)"
        ); // ticket 455
        println!(
            "nunchiro board list|create|add|move|done|note|self|next [--json] (nunchiro board --help)"
        ); // V2.5-35
        println!(
            "nunchiro team open <name> [--level light|standard|deep] (inside a lead's session: opens a teammate of its place)"
        ); // ticket 990
        println!("{}", bot::USAGE);
        println!("{}", bot_face::USAGE);
        println!("{}\n{}", task::USAGE, task::LEAD); // ticket 990 slice g
        println!("{}", schedule::USAGE); // ticket 993
        println!("{}", routine::USAGE);
        println!("{}\n{}", page::USAGE, provider::USAGE);
        println!("{}\n{}", outbox::USAGE, life::USAGE); // ticket 1002 lane 2
        println!("{}\n{}\n{}", hands::USAGE, memory::USAGE, tree::USAGE);
        println!("{}\n{}\n{}", update::USAGE, projects::USAGE, place::USAGE); // ticket 1082
        return Ok(());
    }
    // V2.5-31: reads only the binary and the user's override folder; no core needed.
    if args.first().map(String::as_str) == Some("skill") {
        return skill::run(&home, &args[1..]);
    }
    // v2-13b
    if args.first().map(String::as_str) == Some("diagnose") {
        return diagnose::dispatch(&home, &args[1..]);
    }
    // Ticket 1002 lane 1: the Home seat lock's hook, decided here without the core.
    if args.first().map(String::as_str) == Some("hook")
        && args.get(1).map(String::as_str) == Some("home-lock")
    {
        hook::home_lock(&home, &args[2..]);
    }
    // Ticket 1130 S1: every Claude session's outward hook, decided here without the core. Ticket 1149: Codex's
    // (`--codex`) asks the core for the owner's card.
    if args.first().map(String::as_str) == Some("hook")
        && args.get(1).map(String::as_str) == Some("outward")
    {
        hook::outward(&home, &args[2..]);
    }
    // Ticket 1036: Claude's status line command (the per-session settings name it); never fails the line.
    if args.first().map(String::as_str) == Some("hook")
        && args.get(1).map(String::as_str) == Some("statusline")
    {
        hook::statusline(&home);
        return Ok(());
    }
    if args.first().map(String::as_str) == Some("hook") {
        let flag = args.get(2).map(String::as_str);
        return hook::run(&home, args.get(1).map(String::as_str).unwrap_or(""), flag);
    }
    // The local API's JSON Schema, generated from the core's types by its tests (docs/api.md); no core needed.
    if args.first().map(String::as_str) == Some("api") {
        return match args.as_slice() {
            [_, verb] if verb == "schema" => {
                print!(
                    "{}",
                    include_str!("../../../docs/api/nunchiro-api.schema.json")
                );
                Ok(())
            }
            _ => Err("usage: nunchiro api schema".into()),
        };
    }
    // v1b-14
    if args.first().map(String::as_str) == Some("widget") {
        return widget::run(&home, &args[1..], ensure_core);
    }
    if args.first().map(String::as_str) == Some("trigger") {
        return trigger::run(&home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("plugin") {
        return plugin::run(&home, &args[1..], ensure_core);
    }
    if args.first().map(String::as_str) == Some("extensions") {
        return extensions::run(&home, &args[1..], ensure_core);
    }
    // V2.5-20
    if args.first().map(String::as_str) == Some("browser") {
        return browser::run(&home, &args[1..], ensure_core);
    }
    // Ticket 990: a lead opens the seat of a teammate of its place; the core refuses any other caller.
    if args.first().map(String::as_str) == Some("team") {
        let usage = "usage: nunchiro team open <name> [--level light|standard|deep]";
        let (name, level) = match args.as_slice() {
            [_, verb, name] if verb == "open" => (name, None),
            [_, verb, name, flag, level] if verb == "open" && flag == "--level" => (
                name,
                Some(nunchiro_core::team::Level::parse(level).ok_or(usage)?),
            ),
            _ => return Err(usage.into()),
        };
        ensure_core(&home)?;
        let reply = call(
            &home,
            Request::TeamOpen {
                name: name.clone(),
                level,
            },
        )?;
        println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    // A bot's seat offers the user a new bot or proposes a custom portrait; the user's card commits it.
    if args.first().map(String::as_str) == Some("bot") {
        if args.get(1).map(String::as_str) == Some("face") {
            let req = bot_face::parse(&args[2..])?;
            ensure_core(&home)?;
            call(&home, req)?;
            println!(
                "The owner is asked on a card. Nothing changes before their yes; go on with your work."
            );
            return Ok(());
        }
        return bot::run(&home, &args[1..]);
    }
    // Ticket 990 slice g: the job ledger.
    if matches!(args.first().map(String::as_str), Some("task" | "lead")) {
        return task::dispatch(&home, &args).map_err(|e| work::with_command(e, &args));
    }
    // Ticket 993: schedules, read by the user and a place's lead; a lead's proposal is the user's card.
    if args.first().map(String::as_str) == Some("schedule") {
        return schedule::run(&home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("routine") {
        return routine::run(&home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("page") {
        return page::run(&home, &args[1..]);
    }
    // A bot's seat reads and changes its own memory.
    if args.first().map(String::as_str) == Some("memory") {
        return memory::run(&home, &args[1..]);
    }
    // Ticket 1002 lane 2: the Home lead's outward action is the user's Outbox card.
    if args.first().map(String::as_str) == Some("outbox") {
        return outbox::run(&home, &args[1..]);
    }
    // Ticket 990 slice i: the user's roles (m5 F2: a lead's proposal of a new one is retired).
    if args.first().map(String::as_str) == Some("role") {
        let usage = "usage: nunchiro role list";
        let request = Request::Role {
            operation: args.get(1).cloned().unwrap_or_default(),
            role: None,
            name: None,
            why: None,
        };
        match args.get(1).map(String::as_str) {
            Some("list") if args.len() == 2 => {}
            _ => return Err(usage.into()),
        }
        ensure_core(&home)?;
        match call(&home, request)? {
            Reply::Roles { roles } => {
                for r in roles {
                    let does = if r.writes {
                        "writes"
                    } else {
                        "reviews, never edits"
                    };
                    println!("{} ({does}): {}", r.name, r.job);
                }
            }
            reply => println!(
                "{}",
                serde_json::to_string(&reply).map_err(|e| e.to_string())?
            ),
        }
        return Ok(());
    }
    // Ticket 990 slice h: the notes this session reads (the owner's shell: every note).
    if args.first().map(String::as_str) == Some("note") {
        return note_list(&home, &args);
    }
    // V2.5-35
    if args.first().map(String::as_str) == Some("board") {
        return board::run(&home, &args[1..]).map_err(|e| work::with_command(e, &args));
    }
    if args.first().map(String::as_str) == Some("agent") {
        return agent::run(&home, &args[1..]).map_err(|e| work::with_command(e, &args));
    }
    // Ticket 573: the MCP server runs this binary per tool call, so a core starts on the first call, not here.
    if args == ["mcp"] {
        return mcp::run();
    }
    if args.first().map(String::as_str) == Some("token") {
        return token::run(&home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("events") {
        return events::run(&home, &args[1..]); // ticket 573 slice 2
    }
    // v2-2a
    if args.first().map(String::as_str) == Some("account") {
        return account(&home, &args[1..]);
    }
    // v1a-23
    if args.first().map(String::as_str) == Some("permission-answers") {
        return permission_answers(&home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("layout") {
        return layout::run(&home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("worktree") {
        return worktree::run(&home, &args[1..]);
    }
    if args.get(0..2) == Some(&["session".into(), "open".into()]) {
        let mut translated = vec![
            "session".into(),
            "start".into(),
            "--kind".into(),
            "shell".into(),
        ];
        translated.extend_from_slice(&args[2..]);
        ensure_core(&home)?;
        let reply = call(&home, parse(&translated)?)?;
        println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    // v1a-06: service lifecycle must act on the target core, not the local lifetime lock.
    if env::var_os("NUNCHIRO_MACHINE").is_some()
        && (args == ["serve"] || args == ["serve", "restart"])
    {
        ensure_core(&home)?;
        call(
            &home,
            Request::Machine(MachineReq::RemoteService {
                restart: args.len() == 2,
            }),
        )?;
        return Ok(());
    }
    let user_home = env::var_os("HOME").map(PathBuf::from);
    refuse_rc_on_owner_home(BUILD, &home, user_home.as_deref(), &args)?;
    // Internal: what the launchd job of `start_in_login_session` runs. It is already in the login session, so the
    // core starts as its child.
    if args == ["serve", "start", "--here"] {
        // launchd names its job here; the core's sessions should see what a terminal's shell sees. Single-threaded.
        let job = env::var("XPC_SERVICE_NAME")
            .ok()
            .filter(|label| label.starts_with(LOGIN_JOB));
        unsafe { env::set_var("XPC_SERVICE_NAME", "0") };
        let started = ensure_core_via(&home, None, true);
        // The job removes itself: it never outlives a caller that went away (an SSH connection that dropped).
        if let Some(label) = job {
            // Safety: getuid has no preconditions.
            let job = format!("gui/{}/{label}", unsafe { libc::getuid() });
            launchctl(&["bootout".as_ref(), job.as_ref()]);
        }
        return started;
    }
    if args == ["serve", "restart"] {
        // v1a-23: inside a session, a helper finishes the restart once this process has exited and the helper has
        // left the session's process tree (reparented). V2-1b r3: it starts a session of its own (setsid) and asks as
        // the owner, since a session may not make the core exit. This relies on the V1A-18 escape (setsid while the
        // asker exits), which any process in a session can also use.
        if env::var_os("NUNCHIRO_TOKEN").is_some() && env::var_os(RESTARTER).is_none() {
            use std::os::unix::process::CommandExt;
            let mut cmd = Command::new(env::current_exe().map_err(|e| e.to_string())?);
            cmd.args(["serve", "restart"])
                .env(RESTARTER, std::process::id().to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            // Safety: setsid is async-signal-safe.
            unsafe { cmd.pre_exec(nunchiro_core::process::setsid) };
            cmd.spawn().map_err(|e| e.to_string())?;
            println!("restarting the core; agents keep running");
            return Ok(());
        }
        let mut start = None;
        if let Some(asker) = env::var(RESTARTER).ok().and_then(|p| p.parse::<u32>().ok()) {
            let until = Instant::now() + Duration::from_secs(5);
            while std::os::unix::process::parent_id() == asker && Instant::now() < until {
                thread::sleep(Duration::from_millis(20));
            }
            // v1a-23 r2 (S3): the next core starts as the old one did, not with the asking session's environment.
            start = recorded_start(&home);
            // V2-1b r3: outside the session now, the helper asks as the owner (a session's token may not stop the
            // core). Single-threaded here.
            unsafe { env::remove_var("NUNCHIRO_TOKEN") };
        }
        return swap_core(&home, start.as_ref());
    }
    if args == ["serve", "update"] {
        return serve_update(&home);
    }
    if args == ["serve", "status"] || args == ["serve", "status", "--json"] {
        // Scripts read the JSON: a pipe gets it without --json too, as before the record's text existed.
        let json = args.len() == 3 || !std::io::IsTerminal::is_terminal(&std::io::stdout());
        return serve_status(&home, json);
    }
    if args.first().map(String::as_str) == Some("update") {
        return update::run(&home, &args[1..]);
    }
    let request = parse(&args)?;
    let stop = matches!(request, Request::Stop);
    if !stop {
        ensure_core(&home)?;
    } else if args.last().map(String::as_str) != Some("--yes")
        && std::io::IsTerminal::is_terminal(&std::io::stdin())
        && !confirm_stop(&home)
    {
        return Err("not stopped".into());
    }
    if let Request::Chat(ChatReq::SendText { id, .. }) = &request {
        wait_started(&home, id)?;
    }
    let list = matches!(request, Request::Session(SessionReq::List));
    let mut reply = call(&home, request)?;
    // Ticket 1016: `session list` reads a session's state as the tree does; `snapshot --json` and the List the
    // machine channel mirrors keep the stored one (a shell left after its agent ended still runs).
    if let (true, Reply::Snapshot { sessions, .. }) = (list, &mut reply) {
        sessions.iter_mut().for_each(|s| s.state = s.listed_state());
    }
    println!(
        "{}",
        serde_json::to_string(&reply).map_err(|e| e.to_string())?
    );
    check_started_reply(&reply)
}

pub(crate) fn failed_start_error(session: &Session) -> Option<String> {
    if session.state != SessionState::Failed {
        return None;
    }
    let problem = session.problem.as_ref();
    let cause = problem
        .map(|p| p.cause.as_str())
        .filter(|c| !c.is_empty())
        .unwrap_or("session failed to start");
    if problem.map(|p| p.case) == Some(nunchiro_core::problems::Case::NotInstalled) {
        let hint =
            nunchiro_core::problems::install_hint(session.kind, session.acp_agent.as_deref());
        Some(format!("{cause} {hint}"))
    } else {
        Some(cause.to_string())
    }
}

fn check_started_reply(reply: &Reply) -> Result<(), String> {
    if let Reply::Started { session, .. } = reply
        && let Some(err) = failed_start_error(session)
    {
        return Err(err);
    }
    Ok(())
}
/// Ticket 1025 (look v26-a-S3-6): Claude drops keys typed before its input box draws, so `session send-text` waits
/// while the session is `starting`, as the window's composer holds a first message. `starting` always ends (the box,
/// the first hook, or the core's quiet and silent limits); past the bound, or when the list cannot be read, it sends.
/// Lane w102 (look v34 c R5): a start question (folder trust, imports) keeps the session `starting`; text typed into it
/// was lost and its Enter answered the question. The text is held, as the composer holds it, until `send-keys` answers
/// the question; at the bound with the question still up it fails and types nothing. A question once the session was
/// ready (a permission prompt) is answered by the text at once, as before.
fn wait_started(home: &Path, id: &str) -> Result<(), String> {
    // NUNCHIRO_SEND_WAIT_MS: a test's shorter bound, as NUNCHIRO_SETTLE_MS shortens the settle time.
    let bound = std::env::var("NUNCHIRO_SEND_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(Duration::from_secs(150), Duration::from_millis);
    let until = Instant::now() + bound;
    let mut seen_starting = false;
    loop {
        let Ok(Reply::Snapshot { sessions, .. }) = call(home, Request::Session(SessionReq::List))
        else {
            return Ok(());
        };
        let Some(s) = sessions.iter().find(|s| s.id == id) else {
            return Ok(());
        };
        seen_starting |= s.starting;
        // The core's silent limit can end `starting` under a question still up: it is still the start's question.
        let start_question = seen_starting && s.attention.waiting;
        if !s.starting && !start_question {
            return Ok(());
        }
        if Instant::now() >= until {
            if start_question {
                return Err(format!(
                    "not sent: session {id} is showing a start question; answer it first with `nunchiro session send-keys {id} <key>`, then send the text"
                ));
            }
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
}
/// The owner app's home: any path with a `.nunchiro` folder in it (any case), or one inside `$HOME/.nunchiro`.
fn is_owner_home(home: &Path, user_home: Option<&Path>) -> bool {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let real = canon(home);
    // F24 r6: `~/.nunchiro` may be a link to a folder of another name, so look before and after resolving it.
    home.components()
        .chain(real.components())
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".nunchiro"))
        || user_home.is_some_and(|h| real.starts_with(canon(&h.join(".nunchiro"))))
}
/// S7 (11-11): an RC CLI run from a plain shell defaults to `~/.nunchiro` and started an RC core there at 22:57.
/// It may still talk to a core that is running; it never starts one on the owner's home.
fn refuse_rc_core_start(
    build: Option<&str>,
    home: &Path,
    user_home: Option<&Path>,
) -> Result<(), String> {
    if build.is_none() || !is_owner_home(home, user_home) {
        return Ok(());
    }
    Err(format!(
        "not started: this is an RC build and {} is the owner's home, where it never starts a core. Run it from a Nunchiro terminal, or set NUNCHIRO_HOME to this RC's own home.",
        home.display()
    ))
}
/// F24 r5: an RC's CLI typed by hand defaults to the owner's home, and an RC core there would write its own store
/// version over the owner's sessions. Same test as the app's `home_for`.
fn refuse_rc_on_owner_home(
    build: Option<&str>,
    home: &Path,
    user_home: Option<&Path>,
    args: &[String],
) -> Result<(), String> {
    let swaps = matches!(args, [serve, what] if serve == "serve" && (what == "restart" || what == "update"));
    if build.is_none() || !swaps || !is_owner_home(home, user_home) {
        return Ok(());
    }
    Err(format!(
        "not run: this is an RC build and {} is the owner's home, so `serve {}` would replace the owner's core with this RC. Run it from a Nunchiro terminal, or set NUNCHIRO_HOME to this RC's own home.",
        home.display(),
        args[1]
    ))
}
// V2-1b: the core exits and leaves every agent running in its holder; the next core reattaches them.
fn swap_core(home: &Path, start: Option<&Start>) -> Result<(), String> {
    let old = core_generation(home);
    call(home, Request::Exit)?;
    start_after_exit(home, start, old.as_deref())
}
/// What identifies the running core: `core.token` is rewritten at every core start.
fn core_generation(home: &Path) -> Option<Vec<u8>> {
    std::fs::read(home.join("core.token")).ok()
}
/// Waits for the core that was just asked to exit (`old`, its generation read before asking), then starts the next one.
/// Ticket 379: a next core another process already started, and that answers, is that next core.
fn start_after_exit(home: &Path, start: Option<&Start>, old: Option<&[u8]>) -> Result<(), String> {
    // F24: past the core's own wind-down (5 s for open connections such as a blocked hook, up to 30 s for a removal).
    let until = Instant::now() + Duration::from_secs(40);
    let lock = std::fs::File::open(home.join("core.lock")).map_err(|e| e.to_string())?;
    loop {
        if Instant::now() >= until {
            return Err("core stop timed out".into());
        }
        if old.is_some()
            && core_generation(home).as_deref() != old
            && std::os::unix::net::UnixStream::connect(home.join("core.sock")).is_ok()
        {
            return Ok(());
        }
        if !home.join("core.sock").exists() {
            match lock.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(error)) => return Err(error.to_string()),
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    drop(lock);
    ensure_core_from(home, start)
}
/// F24: run by the app at each page load. Replaces a core older than this binary (one that recorded no build is older
/// by definition) and prints `current`, `replaced`, or `kept` when a live session could not survive the swap.
fn serve_update(home: &Path) -> Result<(), String> {
    let me = env::current_exe().map_err(|e| e.to_string())?;
    println!("{}", update_core(home, BUILD.or(RELEASE), &me)?);
    Ok(())
}
fn update_core(home: &Path, build: Option<&str>, me: &Path) -> Result<&'static str, String> {
    ensure_core(home)?;
    // Ticket 1024: read as every other reader of the record does (1 MiB at most, a regular file only). One that is
    // not read names no older core, so nothing is replaced.
    let record = nunchiro_core::database::record_path(home);
    let started = match nunchiro_core::start_secrets::read_record(&record) {
        Some(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", record.display()))?
        }
        None => serde_json::Value::Null,
    };
    Ok(if !core_is_older(build, COMMIT, &started, me) {
        "current"
    } else {
        let holder_floor = nunchiro_core::holder::frame::MIN_COMPATIBLE;
        let old = core_generation(home);
        match call(home, Request::ExitIfIdle { holder_floor }) {
            Ok(_) => {
                start_after_exit(home, None, old.as_deref())?;
                "replaced"
            }
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::CoreBusy) => "kept",
            // Ticket 1110: a core already winding down (another `serve update`'s exit; the app runs one at each page
            // load) ran nothing. Wait for it to go and for the next core, as after an exit of our own.
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::CoreStopping) => {
                start_after_exit(home, None, old.as_deref())?;
                "replaced"
            }
            // shortcut: a core from before `exit_if_idle` can only be judged from what it left on disk, with a moment
            // between the read and the exit. It goes away with the first update past this build.
            Err(e) if nunchiro_core::api::refusal::is_unknown_variant_error(&e) => {
                let store = read_json(&home.join("sessions.json"))?;
                if swap_blockers(&store) + running_records(home) > 0 {
                    "kept"
                } else {
                    swap_core(home, None)?;
                    "replaced"
                }
            }
            Err(e) => return Err(e),
        }
    })
}
/// The sign-ins and sandbox runs a core has recorded as running: only a core from before `exit_if_idle` needs this.
fn running_records(home: &Path) -> usize {
    [".signin-logins", ".sandbox-runs"]
        .iter()
        .filter_map(|dir| std::fs::read_dir(home.join(dir)).ok())
        .map(Iterator::count)
        .sum()
}
/// A missing file reads as `null`: a home with no sessions yet has no blockers.
fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Value::Null),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
/// Whether the running core (its `core.start.json`) is an older build of this same install: a binary at path `me`
/// stamped `mine` (a higher stamp), or of another git commit `commit` (ticket 1082: a build swapped in place, stamped or
/// not). Two stamps that say this binary is the lower one are a downgrade and replace nothing. An update keeps the path;
/// any other core (the owner's, a cargo build) is never this binary's to replace.
fn core_is_older(
    mine: Option<&str>,
    commit: Option<&str>,
    started: &serde_json::Value,
    me: &Path,
) -> bool {
    let same_install = started["exe"]
        .as_str()
        .is_some_and(|exe| same_file(Path::new(exe), me));
    let core = started["build"].as_u64();
    match mine.and_then(|m| m.parse::<u64>().ok()) {
        Some(mine) if core.is_some_and(|c| c > mine) => false,
        Some(mine) if core.unwrap_or(0) < mine => same_install,
        _ => same_install && commit.is_some_and(|c| started["commit"].as_str() != Some(c)),
    }
}
/// Links resolved; a path that cannot be resolved is the same as nothing.
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}
/// Work a core swap would lose, as `sessions.json` shows it (a core from before `exit_if_idle`): an ACP agent is a child
/// of the core and ends with it, a queued send is cancelled, and a holder below this binary's protocol floor could not
/// be reattached.
fn swap_blockers(store: &serde_json::Value) -> usize {
    let chats = store["sessions"].as_array().map_or(0, |rows| {
        rows.iter()
            .filter(|s| {
                (s["kind"] == "acp" && s["state"] == "running")
                    || s["send_queue"].as_array().is_some_and(|q| !q.is_empty())
            })
            .count()
    });
    let floor = u64::from(nunchiro_core::holder::frame::MIN_COMPATIBLE);
    let holders = store["live"].as_object().map_or(0, |live| {
        live.values()
            .filter(|l| l["holder"]["protocol"].as_u64().is_some_and(|p| p < floor))
            .count()
    });
    chats + holders
}
// V2-1b: whether a core runs, and every holder listening in this data folder with the session that records it; a
// holder no running core serves (or that no record names) is orphaned. Reads, never starts a core.
fn serve_status(home: &Path, json: bool) -> Result<(), String> {
    let core = std::os::unix::net::UnixStream::connect(home.join("core.sock")).is_ok();
    // The raw file: loading it as the core does could set it aside.
    let store: serde_json::Value = std::fs::read(home.join("sessions.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let recorded = |socket: &Path| {
        store["live"].as_object().and_then(|live| {
            live.iter()
                .find(|(_, l)| l["holder"]["socket"].as_str() == socket.to_str())
                .map(|(id, _)| id.clone())
        })
    };
    let holders: Vec<serde_json::Value> = nunchiro_core::holder::sockets(home)
        .into_iter()
        .filter(|socket| std::os::unix::net::UnixStream::connect(socket).is_ok())
        .map(|socket| {
            let session = recorded(&socket);
            serde_json::json!({
                "socket": socket,
                "orphaned": !core || session.is_none(),
                "session": session,
            })
        })
        .collect();
    let record = nunchiro_core::record::read(home);
    // The low-memory kills macOS reported over the last 7 days (null when its reports cannot be listed).
    let kills = nunchiro_core::pressure::kills(7);
    if json {
        println!(
            "{}",
            serde_json::json!({"core": core, "holders": holders, "record": record.legacy(), "low_memory_kills_7d": kills,
                "delivery": record.delivery()})
        );
        return Ok(());
    }
    let orphaned = holders.iter().filter(|h| h["orphaned"] == true).count();
    println!(
        "core: {}\nholders: {} ({orphaned} orphaned)",
        if core { "running" } else { "not running" },
        holders.len()
    );
    match kills {
        Some(n) => println!("low-memory kills, last 7 days: {n}"),
        None => println!("low-memory kills, last 7 days: unknown (macOS reports not readable)"),
    }
    print!("{}", record_text(&record));
    Ok(())
}
/// The delivery record as `serve status` prints it on a terminal: per day, then per core restart.
fn record_text(record: &nunchiro_core::record::Record) -> String {
    let days = nunchiro_core::record::DAYS;
    let mut text = format!("\nPrompts, last {days} days (no message text is kept)\n");
    if record.days.is_empty() {
        text += "  none recorded\n";
    } else {
        text += "  day         delivered  sent again by the core  needed a person\n";
    }
    for (day, d) in &record.days {
        text += &format!(
            "  {day}  {:>9}  {:>22}  {:>15}\n",
            d.delivered, d.resent, d.person
        );
    }
    text += &format!("\nCore restarts, last {days} days (sessions running before -> came back)\n");
    if record.restarts.is_empty() {
        text += "  none recorded\n";
    }
    for r in &record.restarts {
        text += &format!(
            "  {}  {} -> {}\n",
            nunchiro_core::record::when(r.at_ms),
            r.before,
            r.after
        );
    }
    text
}
// v1a-09: from a terminal, ask once, listing what the full quit ends. Scripts (no tty) and `--yes` skip it.
fn confirm_stop(home: &Path) -> bool {
    let Ok(Reply::Snapshot { sessions, .. }) =
        call_once(home, Request::Session(SessionReq::Snapshot))
    else {
        return true; // no core to describe; Stop reports its own error
    };
    let running: Vec<_> = sessions
        .iter()
        .filter(|s| s.state == SessionState::Running)
        .collect();
    let pending: usize = sessions.iter().map(|s| s.pending.len()).sum();
    println!("This ends {} running agent(s) and the core:", running.len());
    for s in &running {
        println!("  {:?} {} (pid {})", s.kind, s.label, s.pid.unwrap_or(0));
    }
    println!(
        "{pending} pending queue item(s) will be dropped (sessions are offered for resume next time)."
    );
    print!("Quit and stop all agents? [y/N] ");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).is_ok() && line.trim().eq_ignore_ascii_case("y")
}
/// Fail closed on an unrecognized future `Reply` variant so `call(...)?;` and mutating commands
/// never mistake an unknown reply from a newer core for success (ADR 0004). Callers that need to
/// inspect unknown replies explicitly use [`call_value`].
fn reject_unknown_reply(reply: Response) -> Response {
    match reply {
        Ok(Reply::UnknownVariant(u)) => Err(format!(
            "unsupported reply variant `{}` from a newer core; update nunchiro",
            u.kind
        )),
        other => other,
    }
}
/// Every CLI request to the core goes through here or `call_once` (ticket 305). A core winding down for an exit or a
/// signal did not run the request (v1a-66, NOT_SERVED): once its socket closes (bounded at 10 s), the next core gets
/// it. An owner's full stop sticks (NOT_SERVED_QUIT is not retried), and Stop and Exit are never rerun.
pub(crate) fn call(home: &Path, request: Request) -> Response {
    reject_unknown_reply(call_retrying(home, request, server::call))
}
/// Like `call`, always talking to the local Home core even when `NUNCHIRO_MACHINE` is set.
pub(crate) fn call_local(home: &Path, request: Request) -> Response {
    reject_unknown_reply(call_retrying(home, request, server::call_local))
}
/// Like `call`, returning the raw JSON reply so hot-swap checks tolerate unknown enum variants from a newer core.
pub(crate) fn call_value(home: &Path, request: Request) -> Result<serde_json::Value, String> {
    call_retrying(home, request, server::call_value)
}
/// Typed domain wire clients that share the same exit wind-down retry rule as `call`.
pub(crate) fn call_browser(home: &Path, request: nunchiro_core::browser::BrowserReq) -> Response {
    reject_unknown_reply(call_retrying_typed(
        home,
        request,
        true,
        server::call_browser,
    ))
}
pub(crate) fn call_page(home: &Path, request: nunchiro_core::pages::PageReq) -> Response {
    reject_unknown_reply(call_retrying_typed(home, request, true, server::call_page))
}
pub(crate) fn call_role_skill(home: &Path, request: skill::RoleSkillReq) -> Response {
    reject_unknown_reply(call_retrying_typed(
        home,
        request,
        true,
        server::call_role_skill,
    ))
}
pub(crate) fn call_hands(
    home: &Path,
    request: nunchiro_core::hands::HandsReq,
) -> Result<nunchiro_core::hands::HandsReply, String> {
    call_retrying_typed(home, request, true, server::call_hands)
}
fn call_retrying<T>(
    home: &Path,
    request: Request,
    send: fn(&Path, Request) -> Result<T, String>,
) -> Result<T, String> {
    let retryable = !matches!(
        request,
        Request::Stop | Request::Exit | Request::ExitIfIdle { .. }
    );
    call_retrying_typed(home, request, retryable, send)
}
fn call_retrying_typed<Req: Clone, T>(
    home: &Path,
    request: Req,
    retryable: bool,
    send: fn(&Path, Req) -> Result<T, String>,
) -> Result<T, String> {
    let retry = retryable.then(|| request.clone());
    match (send(home, request), retry) {
        (Err(e), Some(request))
            if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::CoreStopping) =>
        {
            // A remote core's refusal: the local socket stays open, so retry at once.
            let until = Instant::now() + Duration::from_secs(10);
            while env::var_os("NUNCHIRO_MACHINE").is_none()
                && std::os::unix::net::UnixStream::connect(home.join("core.sock")).is_ok()
                && Instant::now() < until
            {
                thread::sleep(Duration::from_millis(20));
            }
            ensure_core(home)?;
            send(home, request)
        }
        (reply, _) => reply,
    }
}
/// One attempt, never a wait or a core start: the stop confirmation (it must not start a core) and the SSH relay
/// (its caller gives up at `machines::ssh_limit` for that request, so a relay still waiting would run the request twice).
pub(crate) fn call_once(home: &Path, request: Request) -> Response {
    server::call(home, request)
}
/// Like `call_once`, returning raw JSON so `update` can probe a newer core without failing on unknown reply variants.
pub(crate) fn call_once_value(home: &Path, request: Request) -> Result<serde_json::Value, String> {
    server::call_value(home, request)
}
fn ensure_core(home: &Path) -> Result<(), String> {
    // V2-2b: from inside a session (an agent on an account carries that account's folder and none of the owner's
    // keys), a new core starts as the old one did. Ticket 457 r2: a running core first, so a session's call reads no
    // keychain (`recorded_start` runs `security`; a locked keychain could wait 5 s on a dialog).
    if std::os::unix::net::UnixStream::connect(home.join("core.sock")).is_ok() {
        return Ok(());
    }
    let recorded = env::var_os("NUNCHIRO_TOKEN").and_then(|_| recorded_start(home));
    ensure_core_from(home, recorded.as_ref())
}
// v1a-23 r2 (S3): what the old core recorded at start (`core.start.json`): its executable and environment.
struct Start {
    exe: PathBuf,
    env: Vec<(String, String)>,
}
/// The dynamic loader's variables (macOS `DYLD_*`, the ELF loader's `LD_*`): never passed to a core, whether from
/// this CLI's environment or from `core.start.json`, which a same-user process can edit (ticket 1009 round 3: the
/// record would otherwise load a library into the core that gets the keychain's values).
fn loader_var(name: &str) -> bool {
    name.starts_with("DYLD_") || name.starts_with("LD_")
}
fn recorded_start(home: &Path) -> Option<Start> {
    let v: serde_json::Value = serde_json::from_slice(&nunchiro_core::start_secrets::read_record(
        &nunchiro_core::database::record_path(home),
    )?)
    .ok()?;
    let mut start = Start {
        exe: PathBuf::from(v["exe"].as_str()?),
        env: v["env"]
            .as_object()?
            .iter()
            .map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect::<Option<_>>()?,
    };
    // Ticket 457: the record names the secret variables; their values come from the keychain the old core wrote, as
    // its environment names it. A value the keychain does not give back is left out (the ticket 32 fallback).
    let names: Vec<&str> = v["secrets"]
        .as_array()
        .map(|a| a.iter().filter_map(|n| n.as_str()).collect())
        .unwrap_or_default();
    let recorded = |k: &str| {
        start
            .env
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
    };
    // Ticket 1009 round 2 (Fable S2): the values go only to this executable. `exe` is read from a file a same-user
    // process can edit, and the keychain trusts this program, so another `exe` would be handed the secrets.
    let own = |p: &Path| std::fs::canonicalize(p).ok();
    let me = env::current_exe().ok().and_then(|me| own(&me));
    let same = own(&start.exe).is_some_and(|e| me.as_ref() == Some(&e));
    // Round 4 (Fable S3): the checked path is the one started, so a link in the record switched after the check
    // cannot point the start elsewhere.
    if same && let Some(me) = me {
        start.exe = me;
    }
    if let Some(mut values) = (same && !names.is_empty())
        .then(|| nunchiro_core::start_secrets::keychain(recorded))
        .flatten()
        .and_then(|keychain| nunchiro_core::start_secrets::load(&keychain, home))
        // Round 9 (Codex MUST): an item from another generation (a failed update) is never applied.
        .filter(|values| {
            v["secrets_gen"].as_str().is_some()
                && values
                    .get(nunchiro_core::start_secrets::GEN)
                    .map(String::as_str)
                    == v["secrets_gen"].as_str()
        })
    {
        start.env.extend(
            names
                .iter()
                .filter_map(|n| Some((n.to_string(), values.remove(*n)?))),
        );
    }
    // Ticket 1009 round 6 (Codex MUST): a named secret this start could not restore tells the next core so; it then
    // keeps the item and the names for a later start that can read them, instead of replacing them with none.
    if names.iter().any(|n| !start.env.iter().any(|(k, _)| k == n)) {
        start.env.push((
            nunchiro_core::start_secrets::UNREAD.to_string(),
            "1".to_string(),
        ));
    }
    // v1a-30: a missing executable (an upgrade rebuilt or moved it) is swapped for this binary; the recorded
    // environment stays.
    if !start.exe.is_file() {
        start.exe = env::current_exe().ok()?;
    }
    Some(start)
}
/// True when the core answered while waiting. A free lock, or a lock *error* (`flock` unsupported on this
/// filesystem), ends the wait: the caller spawns a core, whose own `serve` reports its lock result.
fn wait_out_lock(
    mut try_lock: impl FnMut() -> Result<(), std::fs::TryLockError>,
    mut connected: impl FnMut() -> bool,
    limit: Duration,
) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if connected() {
            return true;
        }
        match try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
            _ => break,
        }
    }
    false
}
/// How a missing core is started. macOS ties the login keychain to the security session a process was born in: a core
/// started as the child of an SSH login, and every agent it starts, cannot read it (`claude` says "Not logged in",
/// `gh` that its token is invalid). So from an SSH login the core is started by the user's login (GUI) session.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CoreStart {
    Direct,
    LoginSession,
}
/// `matters`: `machines::login_session_matters`. `recorded`: a start from `core.start.json` (a restart asked from
/// inside a session) keeps the old core's environment and place, as before.
fn core_start(matters: bool, ssh_login: bool, recorded: bool) -> CoreStart {
    if matters && ssh_login && !recorded {
        CoreStart::LoginSession
    } else {
        CoreStart::Direct
    }
}
/// The one-shot launchd job that starts the core: `nunchiro serve start --here` with the home, run once at load.
/// It holds no secret, and no `KeepAlive`: the job ends as soon as the core answers.
fn login_job(label: &str, exe: &str, home: &str) -> String {
    let xml = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>{}</string>\n<key>ProgramArguments</key><array><string>{}</string><string>serve</string><string>start</string><string>--here</string></array>\n<key>EnvironmentVariables</key><dict><key>NUNCHIRO_HOME</key><string>{}</string></dict>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n",
        xml(label),
        xml(exe),
        xml(home)
    )
}
/// Starts the core from the user's login session: a job loaded into launchd's `gui/<uid>` domain (the way an app's
/// helper starts; herdr and Orca start their local servers so) runs this program there, and that run starts the core
/// as any terminal's would. The job and its file are removed again before this returns: nothing stays loaded, and the
/// core stops as every core does (`serve stop`). `Ok(false)`: no login session took the job (nobody is logged in at
/// this Mac's screen), so the caller starts the core itself.
const LOGIN_JOB: &str = "dev.nunchiro.core-start.";
/// Runs `launchctl`; true when it succeeded. `NUNCHIRO_LAUNCHCTL` names the program for fixtures, as `NUNCHIRO_SSH`
/// does for ssh.
fn launchctl(args: &[&std::ffi::OsStr]) -> bool {
    Command::new(env::var_os("NUNCHIRO_LAUNCHCTL").unwrap_or_else(|| "/bin/launchctl".into()))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
fn start_in_login_session(home: &Path) -> Result<bool, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let home = home.canonicalize().map_err(|e| e.to_string())?;
    let (Some(exe), Some(home_text)) = (exe.to_str(), home.to_str()) else {
        return Ok(false);
    };
    // Safety: getuid has no preconditions.
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let label = format!("{LOGIN_JOB}{}", std::process::id());
    // In the temp folder: launchd refuses a job file on an external volume, where a home may be.
    let file = env::temp_dir().join(format!("{label}.plist"));
    let _ = std::fs::remove_file(&file);
    let loaded = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(login_job(&label, exe, home_text).as_bytes())
        })
        .is_ok()
        && launchctl(&["bootstrap".as_ref(), domain.as_ref(), file.as_os_str()]);
    let _ = std::fs::remove_file(&file);
    if !loaded {
        return Ok(false);
    }
    // The job's own run waits 5 s for the core, after launchd started it.
    let until = Instant::now() + Duration::from_secs(10);
    let sock = home.join("core.sock");
    let mut up = false;
    while !up && Instant::now() < until {
        up = std::os::unix::net::UnixStream::connect(&sock).is_ok();
        if !up {
            thread::sleep(Duration::from_millis(20));
        }
    }
    // The core left the job as it started (its own session, `spawn_detached`), so removing the job stops nothing. The
    // job's own run removes it too (`serve start --here`); this covers a run that hangs.
    launchctl(&["bootout".as_ref(), format!("{domain}/{label}").as_ref()]);
    if up {
        Ok(true)
    } else {
        Err("core startup timed out in the login session; see logs/core.log".into())
    }
}
fn ensure_core_from(home: &Path, start: Option<&Start>) -> Result<(), String> {
    ensure_core_via(home, start, false)
}
/// `here`: this run is the login session's own (`serve start --here`), so the core starts as its child.
fn ensure_core_via(home: &Path, start: Option<&Start>, here: bool) -> Result<(), String> {
    if std::os::unix::net::UnixStream::connect(home.join("core.sock")).is_ok() {
        return Ok(());
    }
    // v1a-66: a stopping core removes core.sock before it exits and frees core.lock; wait out that gap (bounded,
    // like `serve restart`) instead of starting a core that fails with "core already running".
    if let Ok(lock) = std::fs::File::open(home.join("core.lock")) {
        let sock = home.join("core.sock");
        let connected = || std::os::unix::net::UnixStream::connect(&sock).is_ok();
        if wait_out_lock(|| lock.try_lock(), connected, Duration::from_secs(5)) {
            return Ok(());
        }
    }
    let user_home = env::var_os("HOME").map(PathBuf::from);
    refuse_rc_core_start(BUILD, home, user_home.as_deref())?;
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    // Chosen once the home exists (a test home is told by its place). With no login session the core starts here as
    // before; it then tells the machine that drives it (`machine relay --stream`), so that side can say why this
    // Mac's agents may not be signed in.
    let via = core_start(
        nunchiro_core::machines::login_session_matters(home),
        nunchiro_core::machines::ssh_login(),
        start.is_some(),
    );
    if !here && via == CoreStart::LoginSession && start_in_login_session(home)? {
        return Ok(());
    }
    let mut cmd = match start {
        Some(start) => {
            let mut cmd = Command::new(&start.exe);
            cmd.env_clear()
                .envs(
                    start
                        .env
                        .iter()
                        .filter(|(k, _)| !loader_var(k))
                        .map(|(k, v)| (k, v)),
                )
                .env("NUNCHIRO_HOME", home);
            // Ticket 1009 round 5 (Codex MUST): the core runs `SHELL` as its login probe; a recorded one could name
            // any program, so a start from the record uses the account's own login shell.
            if let Some(shell) = nunchiro_core::start_secrets::account_shell() {
                cmd.env("SHELL", shell);
            }
            cmd
        }
        None => {
            let mut cmd = Command::new(env::current_exe().map_err(|e| e.to_string())?);
            // An agent runs this: what Nunchiro set for that one Claude is no choice of the owner's.
            if env::var_os("NUNCHIRO_SESSION").is_some() {
                cmd.env_remove(nunchiro_core::SUGGESTIONS_ENV);
            }
            cmd
        }
    };
    // v1a-23 r2: a core never gets the dynamic loader's variables.
    for (key, _) in env::vars_os() {
        if loader_var(&key.to_string_lossy()) {
            cmd.env_remove(key);
        }
    }
    // V2-2b: an account's folder is never a core's "Your own".
    let accounts = [
        home.join("accounts"),
        home.canonicalize()
            .map_err(|e| e.to_string())?
            .join("accounts"),
    ];
    for key in nunchiro_core::accounts::CONFIG_ENV {
        let value = match start {
            Some(start) => start
                .env
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| PathBuf::from(v)),
            None => env::var_os(key).map(PathBuf::from),
        };
        if value.is_some_and(|v| accounts.iter().any(|a| v.starts_with(a))) {
            cmd.env_remove(key);
        }
    }
    cmd.env_remove("NUNCHIRO_MACHINE")
        // v1a-23: a core started from inside a session (a restart) is not that session.
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_SESSION")
        .env_remove(RESTARTER)
        .arg("serve") // v1a-06
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // v2-13a: the core writes its own redacted, rotated logs/core.log; a pre-v2 core.log is left alone. Its
        // stderr is ours only while it starts, so a core that cannot open its logs still says why.
        .stderr(Stdio::piped());
    // Detach the core from the invoking terminal without a second daemon binary. Ticket 1154: and from the caller.
    let (core, startup) = spawn_detached(&mut cmd)?;
    wait_for_core_startup(home, core, startup)
}
fn wait_for_core_startup(
    home: &Path,
    core: Detached,
    startup: Option<std::process::ChildStderr>,
) -> Result<(), String> {
    let sock = home.join("core.sock");
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if std::os::unix::net::UnixStream::connect(&sock).is_ok() {
            // Closed now (as `startup` goes): the core's later mirror writes fail (EPIPE) instead of filling a pipe
            // nobody reads.
            return Ok(());
        }
        if core.gone() {
            let mut reason = vec![];
            if let Some(err) = startup {
                use std::io::Read;
                let _ = err.take(4096).read_to_end(&mut reason);
            }
            let text = String::from_utf8_lossy(&reason);
            // Concurrent callers can both pass the pre-spawn lock check once a stopping core exits and frees
            // `core.lock`. The loser exits with "core already running" before the winner binds `core.sock`; wait for
            // the winner's socket within the remaining startup deadline instead of failing the caller.
            if text.contains("core already running") {
                let left = until.saturating_duration_since(Instant::now());
                let connected = || std::os::unix::net::UnixStream::connect(&sock).is_ok();
                if connected()
                    || std::fs::File::open(home.join("core.lock"))
                        .is_ok_and(|lock| wait_out_lock(|| lock.try_lock(), connected, left))
                {
                    return Ok(());
                }
            }
            // A core that refused before opening its logs (a too-long socket path) leaves no core.log to see.
            let hint = if home.join("logs/core.log").exists() {
                "; see logs/core.log"
            } else {
                ""
            };
            return Err(format!(
                "core startup failed: {}{hint}",
                nunchiro_core::logs::excerpt(text.trim())
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
    core.kill();
    Err("core startup timed out".into())
}
/// Ticket 1154: a process started by `spawn_detached`, known to this one by the process group its middle process led
/// (it is not this process's child). Round 2 (Codex P2): the middle process stays unreaped while this lives. Its pid
/// is the group's id, and a zombie keeps that number from going to another process, so the group asked or stopped
/// here is never someone else's. Dropping this reaps it, on every way out.
struct Detached(std::process::Child);
impl Detached {
    fn group(&self) -> libc::pid_t {
        -(self.0.id() as libc::pid_t)
    }
    /// No live process is left in the group. The unreaped middle process keeps the group itself, so the answer is
    /// then EPERM (nothing there to signal), not ESRCH: any refusal means gone, since the program runs as this user.
    fn gone(&self) -> bool {
        // Safety: kill has no memory effects; a negative pid names a group.
        unsafe { libc::kill(self.group(), 0) != 0 }
    }
    fn kill(&self) {
        // Safety: as in `gone`.
        unsafe { libc::kill(self.group(), libc::SIGKILL) };
    }
}
impl Drop for Detached {
    fn drop(&mut self) {
        let _ = self.0.wait();
    }
}
/// Ticket 1154: starts `cmd` outside the caller's session and process tree; returns it with its stderr when piped. A
/// session's CLI call may be the one that starts the next core (in the gap of an update's or a restart's core swap),
/// and every holder refuses a peer inside a session: by its session id, or as a child of a process inside one. Such
/// a core got no session back for as long as it ran. So the program starts in a session of its own and is forked
/// once more by a middle process that exits at once: launchd's child from its first moment.
fn spawn_detached(
    cmd: &mut Command,
) -> Result<(Detached, Option<std::process::ChildStderr>), String> {
    use std::os::unix::process::CommandExt;
    // Safety: setsid, fork and _exit are async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            nunchiro_core::process::setsid()?;
            match libc::fork() {
                -1 => Err(std::io::Error::last_os_error()),
                0 => Ok(()),
                _ => libc::_exit(0),
            }
        })
    };
    // `spawn` returns once the program itself runs (or with the reason it could not).
    let mut middle = cmd.spawn().map_err(|e| e.to_string())?;
    let startup = middle.stderr.take();
    Ok((Detached(middle), startup))
}
// v1a-23: `nunchiro permission-answers on|off [--project DIR]`; from inside a session `on` waits for the owner.
fn permission_answers(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (on, project) = match words.as_slice() {
        [state] => (*state, None),
        [state, "--project", dir] => (*state, Some(PathBuf::from(dir))),
        _ => return Err("usage: nunchiro permission-answers on|off [--project DIR]".into()),
    };
    let on = match on {
        "on" => true,
        "off" => false,
        _ => return Err("usage: nunchiro permission-answers on|off [--project DIR]".into()),
    };
    let project = match project {
        Some(p) => p,
        None => env::current_dir().map_err(|e| e.to_string())?,
    };
    ensure_core(home)?;
    match call(
        home,
        Request::Permission(PermissionReq::PermissionAnswers { project, on }),
    )? {
        Reply::Waiting { .. } => println!("{WAITING}"),
        Reply::PermissionAnswers { project, on } => println!(
            "verified yes {} for {}",
            if on { "on" } else { "off" },
            project.display()
        ),
        _ => return Err("unexpected reply".into()),
    }
    Ok(())
}
// v2-2a: the registry with each row's signed-in state, "Your own" first; tab-separated (a label holds no control
// characters) or the reply's JSON.
fn account(home: &Path, args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("codex-reset") {
        return codex_reset(home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("leads-any") {
        return leads_any(home, &args[1..]);
    }
    if args.first().map(String::as_str) == Some("version-check") {
        return version_check(home, &args[1..]);
    }
    let json = match args {
        [list] if list == "list" => false,
        [list, flag] if list == "list" && flag == "--json" => true,
        _ => return Err("usage: nunchiro account list [--json]".into()),
    };
    ensure_core(home)?;
    let Reply::Accounts { accounts, .. } = call(home, Request::AccountList)? else {
        return Err("unexpected reply".into());
    };
    if json {
        println!("{}", serde_json::json!({ "accounts": accounts }));
        return Ok(());
    }
    println!("agent\tid\tlabel\tfolder\tsigned_in");
    for a in accounts {
        let signed_in = match a.signed_in {
            SignedIn::Yes => "yes",
            SignedIn::No => "no",
            SignedIn::Unknown => "unknown",
        };
        let (agent, folder) = (agent_name(a.agent), a.folder.display());
        println!("{agent}\t{}\t{}\t{folder}\t{signed_in}", a.id, a.label);
    }
    Ok(())
}
/// Owner 2026-11-25: `nunchiro account leads-any on|off`, "Leads may use any of my accounts". The owner's write; from
/// inside a session `on` waits for the owner's card and `off` is refused (the core's owner-only settings write).
fn leads_any(home: &Path, args: &[String]) -> Result<(), String> {
    let on = on_off(args, "usage: nunchiro account leads-any on|off")?;
    let value = on.then_some(serde_json::Value::Bool(true));
    let said = "leads may use any of your accounts";
    owner_switch(home, nunchiro_core::accounts::LEADS_ANY, value, said, on)
}
/// VC1: `nunchiro account version-check on|off`, the core's own delivery turn on your default account when a new
/// Claude Code or Codex version appears (off by default).
fn version_check(home: &Path, args: &[String]) -> Result<(), String> {
    let on = on_off(
        args,
        "usage: nunchiro account version-check on|off (off by default, opt-in)",
    )?;
    let value = on.then_some(serde_json::Value::Bool(true));
    let said = "version-check turn on your default account (off by default)";
    owner_switch(home, "agents.version_check_turn", value, said, on)
}
fn on_off(args: &[String], usage: &str) -> Result<bool, String> {
    match args {
        [w] if w == "on" => Ok(true),
        [w] if w == "off" => Ok(false),
        _ => Err(usage.into()),
    }
}
/// One owner-only `features` switch (`None` removes the key, its default).
fn owner_switch(
    home: &Path,
    key: &str,
    value: Option<serde_json::Value>,
    said: &str,
    on: bool,
) -> Result<(), String> {
    ensure_core(home)?;
    let value = value.unwrap_or(serde_json::Value::Null);
    let patch = LifetimePatch {
        features: Some([(key.to_string(), value)].into()),
        ..Default::default()
    };
    match call(home, Request::QuitSettings { patch })? {
        Reply::Waiting { .. } => println!("{WAITING}"),
        Reply::QuitSettings { .. } => println!("{said}: {}", if on { "on" } else { "off" }),
        _ => return Err("unexpected reply".into()),
    }
    Ok(())
}
/// Needs 225: inside a session, the agent's ask to use one Codex reset ticket (the owner's policy decides: refused,
/// a card in the Decisions widget, or used); outside one, the owner's own use, confirmed by `--yes`.
fn codex_reset(home: &Path, args: &[String]) -> Result<(), String> {
    const USAGE: &str =
        "usage: nunchiro account codex-reset [--reason TEXT] [--account ID] [--yes]";
    let (mut reason, mut account, mut yes) = (String::new(), None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--reason" => reason = it.next().ok_or(USAGE)?.clone(),
            "--account" => account = Some(it.next().ok_or(USAGE)?.clone()),
            "--yes" => yes = true,
            _ => return Err(USAGE.into()),
        }
    }
    let agent = env::var_os("NUNCHIRO_TOKEN").is_some();
    if !agent && !yes {
        return Err(format!(
            "this uses one Codex reset ticket of {}; run again with --yes to use it",
            account.as_deref().unwrap_or("your own account")
        ));
    }
    ensure_core(home)?;
    match call(home, Request::CodexResetUse { account, reason })? {
        Reply::Waiting { .. } => println!("{WAITING}"),
        Reply::CodexResetUsed { outcome, .. } => println!("codex reset: {outcome}"),
        _ => return Err("unexpected reply".into()),
    }
    Ok(())
}
/// `session send-text`: keys typed into the session's terminal, as the CLI types them (no composer, nothing seen).
fn send_text(id: &str, text: &str) -> Request {
    Request::Chat(ChatReq::SendText {
        id: id.into(),
        text: text.into(),
        composer: false,
        unheard: false,
        seen: vec![],
    })
}
fn send_keys(id: &str, keys: &[&str]) -> Request {
    ChatReq::SendKeys {
        id: id.into(),
        keys: keys.iter().map(|s| (*s).into()).collect(),
        seen: vec![],
        composer: false,
    }
    .into()
}
fn parse(args: &[String]) -> Result<Request, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["serve", "stop"] | ["serve", "stop", "--yes"] => Ok(Request::Stop),
        ["snapshot", "--json"] => Ok(Request::Session(SessionReq::Snapshot)),
        ["session", "list"] => Ok(Request::Session(SessionReq::List)),
        ["session", "read", id] => Ok(Request::Session(SessionReq::Read {
            id: (*id).into(),
            after: 0,
        })),
        ["session", "read", id, "--after", after] => Ok(Request::Session(SessionReq::Read {
            id: (*id).into(),
            after: after.parse().map_err(|_| "invalid byte cursor")?,
        })),
        ["session", "send-text", id, text] => Ok(send_text(id, text)),
        ["session", "send-keys", id, keys @ ..] if !keys.is_empty() => Ok(send_keys(id, keys)),
        ["session", "close", id, "--why", why] => Ok(Request::Session(SessionReq::SessionTidy {
            id: (*id).into(),
            why: (*why).into(),
        })),
        ["session", "close", id] => Ok(SessionReq::Close { id: (*id).into() }.into()),
        ["session", "label", id, label] => Ok(SessionReq::Label {
            id: (*id).into(),
            label: (*label).into(),
        }
        .into()),
        ["session", "resize", id, cols, rows] => Ok(Request::Session(SessionReq::Resize {
            id: (*id).into(),
            cols: cols.parse().map_err(|_| "invalid columns")?,
            rows: rows.parse().map_err(|_| "invalid rows")?,
        })),
        ["session", "start", tail @ ..] => parse_session_start(tail),
        _ => Err("unknown command; use --help".into()),
    }
}

/// `nunchiro note list [--json]`.
fn note_list(home: &Path, args: &[String]) -> Result<(), String> {
    if args.get(1).map(String::as_str) != Some("list") || args.len() > 3 {
        return Err("usage: nunchiro note list [--json]".into());
    }
    ensure_core(home)?;
    let reply = call(
        home,
        Request::Note {
            operation: "list".into(),
            id: None,
            text: None,
            scope: None,
            task: None,
            card: None,
            lesson: None,
            nos: vec![],
        },
    )?;
    match reply {
        Reply::Notes { notes } if args.get(2).map(String::as_str) != Some("--json") => {
            let plain: Vec<_> = notes.into_iter().map(|l| l.note).collect();
            match nunchiro_core::notes::quote(&plain) {
                block if block.is_empty() => println!("No note yet."),
                block => print!("{block}"),
            }
        }
        reply => println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}

fn parse_session_start(tail: &[&str]) -> Result<Request, String> {
    let mut session = StartSession::empty(
        AgentKind::Shell,
        env::current_dir().map_err(|e| e.to_string())?,
    );
    let mut acp = None; // V2-4a
    let mut env = std::collections::BTreeMap::new(); // ticket 573; the core checks the names
    let mut receipt = None; // ticket 573 slice 2
    let mut anyway = false; // the owner's start past a memory-pressure hold
    let mut scope = vec![];
    let mut no_mcp = false;
    let mut i = 0;
    while i < tail.len() {
        match tail[i] {
            "--" => {
                session.args = tail[i + 1..].iter().map(|s| (*s).into()).collect();
                break;
            }
            "--worktree" => session.worktree = true,
            "--anyway" => anyway = true,
            "--no-mcp" => no_mcp = true,
            option => {
                i += 1;
                let value = *tail
                    .get(i)
                    .ok_or_else(|| format!("missing value for {option}"))?;
                match option {
                    "--kind" => {
                        session.kind = match value {
                            "claude" => AgentKind::Claude,
                            "codex" => AgentKind::Codex,
                            "shell" => AgentKind::Shell,
                            _ => return Err("invalid agent kind".into()),
                        }
                    }
                    "--project" => session.project = PathBuf::from(value),
                    "--label" => session.label = value.into(),
                    "--model" => session.model = Some(value.into()),
                    "--effort" => session.effort = Some(value.into()),
                    "--resume" => session.resume = Some(value.into()),
                    "--mcp" | "--skill" | "--hat" => {
                        scope.push(format!("--nunchiro-{}={value}", &option[2..]))
                    }
                    "--account" => session.account = Some(value.into()), // v2-2b
                    "--receipt" => {
                        server::check_receipt(value)?;
                        receipt = Some(value.into())
                    }
                    // Ticket 573 (cmux's `--env`): KEY=VALUE, repeatable, split at the first `=`.
                    "--env" => {
                        let (key, value) = value
                            .split_once('=')
                            .filter(|(key, _)| !key.is_empty())
                            .ok_or("--env takes KEY=VALUE")?;
                        if env.insert(key.to_string(), value.to_string()).is_some() {
                            return Err(format!("--env {key} given twice"));
                        }
                    }
                    // V2-4a: an approved `agents.toml` entry; it runs as approved, so no `-- ARGS`.
                    "--agent" => {
                        acp = Some(
                            value
                                .strip_prefix("acp:")
                                .filter(|name| !name.is_empty())
                                .ok_or("--agent takes acp:<name>")?
                                .to_string(),
                        )
                    }
                    _ => return Err(format!("unknown option: {option}")),
                }
            }
        }
        i += 1;
    }
    if let Some(name) = acp {
        if !session.args.is_empty() {
            return Err("an ACP agent runs with its approved args only".into());
        }
        session.kind = AgentKind::Acp;
        session.args = vec![name];
    }
    session.args.extend(scope);
    if no_mcp && !session.args.iter().any(|a| a == NO_MCP_ARG) {
        session.args.push(NO_MCP_ARG.into());
    }
    let start = Request::Session(SessionReq::Start {
        session,
        folder: None,
        env,
        receipt,
    });
    Ok(match anyway {
        true => Request::Session(SessionReq::StartAnyway {
            start: Box::new(start),
        }),
        false => start,
    })
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
