//! Owner-only unix socket: one bounded JSON request and response per connection.
use crate::plugins::{Asker, check_request};
use crate::{api::*, sessions::Sessions, store};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
// Ticket 1162: two parts with their own job moved out; each child says its own in one `//!` line.
mod cadence;
mod client;
mod listen;
#[cfg(test)]
use client::Until;
pub(crate) use client::call_with_token;
pub use client::{call, call_by, call_value};
pub(crate) use listen::wait_readable;
#[cfg(test)]
use listen::{exit_on_signal, flock_failure, serve_locked};
pub use listen::{serve, serve_recording};
mod peer;
mod remote;
use remote::inside_token;
pub(crate) use remote::{remote_from_owner, token_equal};
mod reply;
mod start;
use start::{drop_and_wake, handle_start};
mod start_record;
pub(crate) use cadence::FastWindow;
use peer::{peer_gone, started_ms};
pub(crate) mod wait;
mod worktree_op;
use start_record::record_start;
pub(crate) use worktree_op::{record_started_worktree, started_reply, worktree};
const FRAME_BYTES: u64 = 512 * 1024;
/// A stopping core's reply to a request it never ran, while it winds down for an `exit` (`serve restart`) or a signal:
/// the agents stay for a next core, so the CLI sends such a request once more, to that core (ticket 305).
pub const NOT_SERVED: &str = "core is stopping; request not served";
/// The same reply during an owner's full stop, which sticks: the CLI does not retry it or start a core (ticket 305).
pub const NOT_SERVED_QUIT: &str = "core is quitting; request not served";
/// F24: a core's answer to `exit_if_idle` while exiting would lose work; it keeps running.
pub const EXIT_BUSY: &str = "core is busy; not exiting";
/// Ticket 1190: the refusal of a folder-trust Yes from anywhere but the owner's window.
pub(crate) const TRUST_WINDOW_ONLY: &str = "trust this folder in the Nunchiro window";
/// The core.log line for each request a winding-down core refused unread (ticket 305).
pub const NOT_SERVED_LOG: &str = "request not served: core is winding down";

/// v1a-66: macOS `sun_path` holds 103 bytes plus the NUL; Linux's 108 is not used, so a home that works on one
/// platform works on both.
pub const SOCKET_PATH_MAX: usize = 103;

/// F24: this binary's build stamp (an RC's or an official release's), set once by `nunchiro serve`; `core.start.json`
/// keeps it for `serve update`.
pub static BUILD: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
/// Ticket 1082: this binary's git commit (short), set once by `nunchiro serve`; `core.start.json` keeps it, so an update
/// can tell that the running core is the new build.
pub static COMMIT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// F24: left by a full stop or a signal until the next core starts, so the app can tell those from a crash.
const STOPPED: &str = "core.stopped";

#[allow(clippy::too_many_arguments)]
fn connection(
    stream: &mut UnixStream,
    token: &str,
    sessions: &Arc<Mutex<Sessions>>,
    stopping: &Arc<AtomicBool>,
    quitting: &AtomicBool,  // ticket 305
    home: &Path,            // v1a-06
    window: &(u16, String), // v1a-13
    fast: Option<&Mutex<FastWindow>>,
) -> Result<(), String> {
    let peer = crate::peer::of(stream); // v1a-13: read at once, before the peer can exit
    // V2.5-39, V2.5-48: the turn-end nudge's reply budget counts from here at the latest (`nudge::counted_from`).
    let (arrived, arrived_ms) = (std::time::Instant::now(), crate::queue::now_ms());
    // V2.5-48: a nudge whose history line is written, until its reply is handed over.
    let mut nudged = None;
    // Ticket 571: the question hook whose ask is recorded, until its deny is handed over.
    let mut asked = None;
    // A peer that already closed (the CLI's liveness probe) makes macOS `setsockopt` fail with EINVAL: nothing to
    // serve, nothing to log.
    for set in [UnixStream::set_read_timeout, UnixStream::set_write_timeout] {
        match set(stream, Some(Duration::from_secs(2))) {
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) => return Ok(()),
            result => result.map_err(|e| e.to_string())?,
        }
    }
    let mut line = String::new();
    BufReader::new((&mut *stream).take(FRAME_BYTES))
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let mut outside = false; // ticket 573 round 3: an outside token's request
    let mut presented = None; // round 6: a non-owner credential, resolved for the redaction below
    let peer_fd = std::os::fd::AsRawFd::as_raw_fd(stream);
    let mut post_holds = false;
    let mut post_noted = false;
    let response: Response = (|| {
        if !line.ends_with('\n') {
            return Err("incomplete or oversized request".into());
        }
        let mut env: Envelope = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        outside = env.token.starts_with(crate::tokens::SECRET_PREFIX);
        // v1a-06: network I/O never holds the local session registry.
        let mut owner = token_equal(env.token.as_bytes(), token.as_bytes());
        // v1a-13, v1a-23 (needs 47): the owner token is owner authority only for a peer outside every session of
        // this core. From inside one it is that session's caller, exactly like its session token (owner commands,
        // not the human set). Every later owner check below therefore sees an outside peer.
        if owner && let Some(session_token) = inside_token(&peer, sessions)? {
            env.token = session_token;
            owner = false;
        }
        if !owner {
            presented = Some(env.token.clone());
        }
        let (request, start_flags) =
            crate::machines::admission::unwrap_start_envelope(sessions, home, env.request, owner)?;
        env.request = request;
        post_holds = cadence::holds_active(&env.request);
        if let Request::WindowAuth = env.request {
            // Ticket 1002 (Fable lane 2 review M1): the window's token (which answers Outbox cards) goes to the app only.
            let app = peer.as_ref().is_ok_and(|p| crate::peer::is_app(p, home));
            return if owner && app {
                Ok(Reply::WindowAuth {
                    port: window.0,
                    token: window.1.clone(),
                })
            } else {
                Err("operation not granted".into())
            };
        }
        // V2.5-20: browser verbs wait for the app off the registry lock; the space is the session the token resolves to.
        if let Some(reply) = crate::browser::serve_checked(home, owner, &env.request, || {
            let sessions = sessions
                .lock()
                .map_err(|_| "session registry unavailable")?;
            let caller = sessions.agent_caller(&env.token)?;
            // Ticket 1002 lane 1 (Fable check M4): the chief of staff has no browser in v1 (the owner's logins).
            if sessions.locked(&caller.id) {
                return Err("the chief of staff's seat has no browser in v1".into());
            }
            // Ticket 573: a browser space is a session's; no token has one, nor a token session (round 5).
            match sessions.token_of(&caller) {
                Some(_) => Err("operation not granted".into()),
                None => {
                    sessions.check_browser_reach(&caller.id)?;
                    Ok(caller.id)
                }
            }
        }) {
            return reply;
        }
        // v2-10c: the library cache, read by the owner only (the app's `serve`); never a session or remote caller.
        // Unlocked: a resolve hashes stored files and never waits on the network.
        match &env.request {
            Request::LibsResolve { .. }
            | Request::LibsEntry { .. }
            | Request::TokenCreate { .. }
            | Request::TokenList
            | Request::TokenRevoke { .. }
                if !owner =>
            {
                return Err("operation not granted".into());
            }
            // Ticket 573: outside-caller tokens are the owner's to make; the file is read without the registry lock.
            Request::TokenCreate {
                scope,
                project,
                expires_in_ms,
            } => {
                return crate::tokens::create(home, *scope, project.as_deref(), *expires_in_ms)
                    .map(|(token, secret)| Reply::TokenCreated { token, secret });
            }
            Request::TokenList => {
                return crate::tokens::list(home).map(|tokens| Reply::Tokens { tokens });
            }
            Request::TokenRevoke { id } => {
                return crate::tokens::revoke(home, id).map(|()| Reply::Ack);
            }
            // Triggers, off the registry lock; every caller but the owner and a `trigger` token is refused there.
            Request::Trigger { action } => {
                let action = action.clone();
                return crate::schedule::triggers::asked(
                    sessions, stopping, home, owner, &env.token, action,
                );
            }
            Request::LibsResolve { urls, requester } => {
                return crate::libs::Libs::open(home)
                    .resolve(urls, requester)
                    .map(|results| Reply::LibsResolve { results });
            }
            Request::LibsEntry { sha384 } => {
                let found = crate::libs::Libs::open(home).served(sha384);
                return Ok(Reply::LibsEntry {
                    path: found.as_ref().map(|(_, p)| p.clone()),
                    entry: found.map(|(e, _)| e),
                });
            }
            _ => {}
        }
        if let Request::MachineSettings { machine, inner } = env.request {
            if !owner {
                return Err("operation not granted".into());
            }
            if machine.is_empty() {
                env.request = crate::machines::settings::unwrap_destination(home, owner, *inner)?;
            } else {
                return crate::machines::settings::dispatch(
                    sessions, home, owner, machine, *inner, stopping,
                );
            }
        }
        match env.request {
            Request::Remote { machine, request } if owner => {
                return remote_from_owner(sessions, home, &env.token, machine, *request, stopping);
            }
            Request::MachineStatus { label, retry } if owner => {
                return crate::machines::status(sessions, home, label, retry);
            }
            Request::Forwarded { caller, request } if owner => {
                // Another machine's agent: this Mac's plugin checks hold for what it sends and starts here.
                let mut request = request;
                check_request(home, Asker::Agent, "", &mut request, true)?;
                return crate::machines::forwarded(
                    sessions,
                    home,
                    caller,
                    *request,
                    stopping,
                    start_flags.admit_cap,
                );
            }
            _ => {}
        }
        let registry = sessions;
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        // Ticket 1002 lane 1 (Fable review S1, Codex MUST): a locked seat's request is judged before every arm below
        // (agent read, events, worktrees, ask_owner cards, Remote), not only in `check_agent`.
        if !owner
            && let Ok(caller) = sessions.agent_caller(&env.token)
            && sessions.locked(&caller.id)
        {
            sessions.check_locked(&caller, &env.request)?;
        }
        if let Request::AgentRead { id, source, lines } = &env.request
            && (source == "transcript" && !sessions.is_acp(id))
        {
            if stopping.load(Ordering::SeqCst) {
                return Err("core is stopping".into());
            }
            let owner = token_equal(env.token.as_bytes(), token.as_bytes());
            if !owner {
                let caller = sessions.agent_caller(&env.token)?;
                sessions.check_reader(&caller, &env.request)?;
            }
            let plan = sessions.transcript_read(id, *lines)?;
            drop(sessions);
            let reply = plan.read();
            let sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            if stopping.load(Ordering::SeqCst) {
                return Err("core is stopping".into());
            }
            if !owner {
                let caller = sessions.agent_caller(&env.token)?;
                sessions.check_agent(&caller, &env.request)?;
            }
            if !sessions.transcript_read_current(&plan) {
                return Err("transcript identity changed during read".into());
            }
            return reply;
        }
        // Bot memory layer 3: searched off the lock; a hit from a marked conversation marks the reader.
        if crate::chat::recall::asked(&env.request) {
            let owner = token_equal(env.token.as_bytes(), token.as_bytes());
            return crate::chat::recall::serve(
                registry,
                sessions,
                owner,
                &env.token,
                &env.request,
                home,
            );
        }
        // Ticket 573 slice 2: a session's token (or the owner token from inside a session, swapped above) reads its own
        // project's events only.
        if let Request::Events { project, since } = &env.request {
            let owner = token_equal(env.token.as_bytes(), token.as_bytes());
            // A remote-flagged caller (V1A-04) sees only the sessions it owns, as in its snapshot.
            let (mine, room, owned) = if owner {
                (None, None, None)
            } else {
                let caller = sessions.agent_caller(&env.token)?;
                sessions.check_agent(&caller, &env.request)?;
                let owned = sessions.owned_sessions(&caller);
                // Ticket 573 round 3: an outside token for every project has an empty project.
                let mine = Some(caller.project.clone()).filter(|p| !p.as_os_str().is_empty());
                // Room events follow the room API: a session reads its room (the top of its parent chain), a token
                // the project it was made for. A caller with no room sees none.
                let room = match mine {
                    Some(_) if caller.id.starts_with(crate::tokens::CALLER) => mine.clone(),
                    Some(_) => Some(sessions.room_project(&caller.id).unwrap_or_default()),
                    None => None,
                };
                (mine, room, owned)
            };
            drop(sessions);
            // A token's project is canonical; a session's may not be (/var and /private/var).
            let within = |m: &Option<std::path::PathBuf>, p: &Path| {
                m.as_ref().is_none_or(|m| {
                    *m == p
                        || fs::canonicalize(p).is_ok_and(|p| p == *m)
                        || fs::canonicalize(m).is_ok_and(|m| m == p)
                })
            };
            let (events, latest, gap) = crate::events::read(*since, |e| {
                within(
                    if e.kind.starts_with("room_") {
                        &room
                    } else {
                        &mine
                    },
                    &e.project,
                ) && project.as_ref().is_none_or(|q| *q == e.project)
                    && owned
                        .as_ref()
                        .is_none_or(|o| e.session.as_ref().is_some_and(|s| o.contains(s)))
            });
            return Ok(Reply::Events {
                events,
                latest,
                gap,
            });
        }
        // Ticket 259: a setup approval is a person's in the window or the token-less CLI; never a session's or a token's.
        if let Request::SetupStatus { .. } | Request::SetupGrant { .. } = &env.request {
            if !owner {
                return Err("operation not granted".into());
            }
            drop(sessions);
            return crate::worktree_setup::serve(registry, env.request);
        }
        if let Request::Worktree { .. } = &env.request {
            let owner = token_equal(env.token.as_bytes(), token.as_bytes());
            drop(sessions);
            return worktree(
                registry,
                (!owner).then_some(env.token.as_str()),
                env.request,
                Some(stopping.as_ref()),
            );
        }
        // v1a-23: a session caller runs the owner path below with its caller checks: the human set becomes a
        // waiting item (`ask_owner`), `check_agent` refuses what stays the user's, `handle_agent` keeps send
        // attribution and the answer rules.
        let caller = if owner || sessions.authorize_hook(&env.token, &env.request) {
            None
        } else {
            // Ticket 1002 lane 1 (Fable check M5c): a locked seat's lock does not exist on another machine.
            if matches!(env.request, Request::Remote { .. })
                && sessions
                    .agent_caller(&env.token)
                    .is_ok_and(|c| sessions.locked(&c.id))
            {
                return Err("the chief of staff's seat works on this Mac only".into());
            }
            if let Request::Remote { machine, request } = env.request {
                // Ticket 573: an outside token reaches this Mac's core only. Round 5 (security r4 MUST 1): by the resolved
                // caller, so a token session's own credential, which is the token (`agent_caller`), is held too.
                if sessions
                    .agent_caller(&env.token)
                    .is_ok_and(|c| sessions.token_of(&c).is_some())
                {
                    return Err("operation not granted to a token on another machine".into());
                }
                // A plugin's checks (messages, new sessions) before the request leaves this Mac, off the lock.
                let caller = sessions.agent_caller(&env.token)?;
                drop(sessions);
                let mut request = request;
                check_request(home, Asker::Agent, &caller.id, &mut request, true)?;
                return crate::grants::dispatch_remote(
                    registry, &env.token, machine, *request, stopping,
                );
            }
            let caller = sessions.agent_caller(&env.token)?;
            if let Some(reply) = sessions.ask_owner(&caller, &env.request) {
                return reply;
            }
            sessions.check_agent(&caller, &env.request)?;
            // A plugin's check before a message an agent or a token sends, once the caller may send it, off the lock
            // (a sandbox run of up to 5 s per check). The owner's socket and the window are no session caller.
            if crate::plugins::sends_text(&env.request) {
                // Only a message that would be taken reaches a check: its seat or room first.
                match &env.request {
                    Request::RoomSend { .. } | Request::RoomReply { .. } => {
                        sessions.room_may(&caller, &env.request)?;
                    }
                    Request::AgentPrompt { id, .. }
                    | Request::AgentSend { id, .. }
                    | Request::SendText { id, .. }
                    | Request::SteerNow { id, .. } => {
                        sessions.session_of(id)?;
                    }
                    _ => {}
                }
                let asker = match caller.id.starts_with(crate::tokens::CALLER) {
                    true => Asker::Token,
                    false => Asker::Agent,
                };
                drop(sessions);
                check_request(home, asker, &caller.id, &mut env.request, false)?;
                sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
            }
            Some(caller)
        };
        // Ticket 305: a request that waited on the registry lock while a Stop or Exit ran has not run, so it gets the
        // wind-down refusal (the CLI reruns NOT_SERVED on the next core), not the bare "core is stopping".
        if stopping.load(Ordering::SeqCst) {
            return Err(if quitting.load(Ordering::SeqCst) {
                NOT_SERVED_QUIT
            } else {
                NOT_SERVED
            }
            .into());
        }
        // Q9 en-b-J6-2: an added folder is checked on disk off the registry lock (owner only: `check_agent` above).
        if caller.is_none()
            && let Request::TreeEdit { edit } = env.request
        {
            drop(sessions);
            let edit = edit.checked()?;
            return registry
                .lock()
                .map_err(|_| "session registry unavailable")?
                .handle(Request::TreeEdit { edit });
        }
        if caller.is_none() && matches!(env.request, Request::ProjectFolders) {
            drop(sessions); // ticket 1040: owner only, as above
            return crate::sessions::locate::folders(registry);
        }
        if caller.is_none()
            && let Request::ProjectLocate { from, to } = &env.request
        {
            drop(sessions);
            return crate::sessions::locate::serve(registry, from, to);
        }
        if matches!(env.request, Request::AgentFailover { .. })
            || (caller.is_none() && matches!(env.request, Request::SwitchModel { .. }))
        {
            drop(sessions);
            return crate::sessions::failover::dispatch(registry, caller.as_ref(), env.request);
        }
        if let Request::ForgetMachine { alias } = env.request {
            drop(sessions);
            return crate::sessions::forget_machine(registry, &alias);
        }
        if let Request::MachineDetails { alias } = env.request {
            drop(sessions);
            return crate::machines::discovery::reply(registry, alias);
        }
        // v25f: outside the registry lock, as MachineDetails; a probe may wait on ssh for seconds.
        if let Request::MachineAliases = env.request {
            drop(sessions);
            return crate::machines::aliases::reply(registry, home);
        }
        if let Request::MachineProbe { host, user, port } = env.request {
            drop(sessions);
            return crate::machines::aliases::probe(&host, user.as_deref(), port);
        }
        if let Request::MachineShare = env.request {
            drop(sessions);
            return crate::machines::share::reply();
        }
        if let Request::MachineTrust { alias, link } = env.request {
            drop(sessions);
            return crate::machines::share::trust(registry, home, &alias, &link);
        }
        // v1b-19: owner only (v1a-23: `check_agent` above refuses these to session callers).
        if crate::widgets::routed(&env.request) {
            return crate::widgets::handle(home, sessions, env.request);
        }
        // Owner only, like the widget requests (`check_agent` refuses session callers and tokens).
        if matches!(env.request, Request::Plugin { .. }) {
            return crate::plugins::handle(home, sessions, env.request);
        }
        // v1b-20: owner only, like the two above; the act locks the registry itself.
        if matches!(env.request, Request::WidgetAct { .. }) {
            drop(sessions);
            return crate::widgets::act::handle(home, registry, Some(stopping), env.request);
        }
        // v2-2a: owner only (`check_agent` above refuses session callers); probes and the login start run unlocked.
        // v2-2d: so does remove, which takes the registry lock itself.
        if matches!(
            env.request,
            Request::AccountList
                | Request::AccountCheck { .. }
                | Request::AccountAdd { .. }
                | Request::AccountRename { .. }
                | Request::AccountRemove { .. }
        ) {
            drop(sessions);
            return crate::accounts::handle(home, registry, Some(stopping), env.request);
        }
        // Needs 225: codex runs for up to 40 s, so off the registry lock. A session caller reaches only the use (its ask,
        // under the owner's policy); `check_agent` above refused it the read and the log.
        if matches!(
            env.request,
            Request::CodexResetRead { .. } | Request::CodexResetUse { .. } | Request::CodexResetLog
        ) {
            drop(sessions);
            return match (env.request, &caller) {
                (Request::CodexResetUse { reason, .. }, Some(caller)) => {
                    crate::codex_reset::agent_use(registry, home, caller, &reason)
                }
                (_, Some(_)) => Err("operation not granted".into()),
                (request, None) => crate::codex_reset::owner(home, request),
            };
        }
        // Ticket 370: owner only, like the rest here; a Git step may wait up to its limit, so off the lock.
        if let Request::ProjectCreate { name, parent } = env.request {
            drop(sessions);
            return crate::projects::create(&name, parent.as_deref());
        }
        // v25f: owner only (`check_agent` refuses session callers); the probe runs CLIs for seconds, so off the lock.
        if let Request::GitProviders { login, logout } = env.request {
            drop(sessions);
            return crate::git_providers::handle(registry, Some(stopping), login, logout);
        }
        if let Request::AccountUsage { limits } = env.request {
            drop(sessions); // v2-2c: reads transcripts, so off the registry lock
            let reply = crate::usage::reply(home, limits);
            crate::account_near::after_usage(
                registry,
                home,
                &reply,
                crate::queue::now_ms() as i64 / 1000,
            );
            return reply;
        }
        if let Request::UsageDetail {
            days,
            account,
            sessions: only,
        } = env.request
        {
            drop(sessions);
            return crate::usage::detail_reply(
                home,
                days,
                crate::usage::Filter::new(account, only),
            );
        }
        // ticket-98: owner only (`check_agent` refuses session callers); reads the user's command files, off the registry lock.
        if let Request::UserCommands { kind } = &env.request {
            let kind = *kind;
            drop(sessions);
            return crate::user_commands::reply(kind);
        }
        // v2-5a: owner only like the accounts; runs `--version`, so off the registry lock.
        if matches!(env.request, Request::FirstRun) {
            drop(sessions);
            return crate::firstrun::reply();
        }
        // v2-5b: owner only (`check_agent` refuses session callers); launch preparation runs unlocked.
        if let Request::ProblemFix { id, fix } = &env.request {
            drop(sessions);
            return crate::sessions::problem_fix(registry, Some(stopping), id, *fix);
        }
        // v2-3b: owner only (`check_agent` refuses session callers); chat reads and launch preparation run unlocked.
        if let Request::HandoffPreview {
            id,
            through,
            last_five,
        } = &env.request
        {
            drop(sessions);
            return crate::http::read_handoff(registry, id, through.as_deref(), *last_five);
        }
        if let Request::HandoffSend {
            from,
            to,
            text,
            acp_agent,
        } = &env.request
        {
            drop(sessions);
            return crate::sessions::handoff_send(
                registry,
                Some(stopping),
                from,
                *to,
                acp_agent.as_deref(),
                text,
            );
        }
        // V2-4b: the setup requests are the owner's alone (`check_agent` refuses session callers): the list runs
        // `--version` probes, the check runs the typed command for up to 5 s, the login starts a tab; all off the lock.
        if matches!(
            env.request,
            Request::AcpAgents
                | Request::AcpAgentCheck { .. }
                | Request::AcpAgentAdd { .. }
                | Request::AcpAgentLogin { .. }
                | Request::AcpAgentSignIn { .. }
                | Request::AcpAgentSignInState { .. }
                | Request::AcpAgentSignInCancel { .. }
                | Request::AcpAgentSignOut { .. }
                | Request::AcpAgentTry { .. }
        ) {
            drop(sessions);
            return crate::acp::setup(home, registry, Some(stopping), env.request);
        }
        // Ticket 358: runs the typed path's `--version` for up to 5 s, off the lock.
        if let Request::AgentCommandCheck {
            agent,
            path,
            args,
            env,
        } = env.request
        {
            drop(sessions);
            return crate::approval::command_check(home, agent, path, args, env)
                .map(|check| Reply::CommandCheck { check });
        }
        // Ticket 276: the owner's extensions requests (session callers were refused by `check`); file reads, off the lock.
        if matches!(
            env.request,
            Request::ExtensionsList
                | Request::ExtensionsMcpAdd { .. }
                | Request::ExtensionsMcpRemove { .. }
                | Request::ExtensionsItemFiles { .. }
                | Request::ExtensionsItemRead { .. }
                | Request::ExtensionsItemSave { .. }
                | Request::ExtensionsSkillNew { .. }
                | Request::ExtensionsItemRemove { .. }
        ) {
            drop(sessions);
            return crate::extensions::owner(home, env.request);
        }
        // v1b-02: authorization above is unchanged; no chat I/O under the registry lock.
        if let Request::ChatPage { id, before, after } = &env.request {
            let id = id.clone();
            // V2-4a: an ACP chat is the agent's `session/update`s, held in memory.
            if let Some(page) = sessions.acp_chat(&id, *before, *after) {
                return page.map(|page| Reply::ChatPage { session: id, page });
            }
            let plan = sessions.chat_plan(&id, *before, *after)?;
            drop(sessions);
            return plan
                .read()
                .map(|page| Reply::ChatPage { session: id, page });
        }
        // The starts waiting for memory: the owner's alone (`check_agent` refuses a session caller too).
        if let Request::MemoryWaitList
        | Request::MemoryWaitGo { .. }
        | Request::MemoryWaitCancel { .. }
        | Request::StartOrWait { .. } = &env.request
        {
            if caller.is_some() {
                return Err("operation not granted".into());
            }
            drop(sessions);
            return match &env.request {
                Request::MemoryWaitGo { id } => {
                    crate::pressure::answer(registry, stopping, id, true)
                }
                Request::MemoryWaitCancel { id } => {
                    crate::pressure::answer(registry, stopping, id, false)
                }
                Request::MemoryWaitList => Ok(Reply::MemoryWait {
                    entries: crate::pressure::shown()
                        .iter()
                        .filter_map(|e| serde_json::to_value(e).ok())
                        .collect(),
                }),
                _ => Err("start_or_wait is the window's".into()),
            };
        }
        // Ticket 990: a lead opens a teammate of its place; the seat starts as the lead's worker.
        if let Request::TeamOpen { name, level } = &env.request {
            let caller = caller.as_ref().ok_or(
                "team open is for a lead's session; the owner opens a teammate in Settings > Team",
            )?;
            let id = sessions.lead_may_open(caller, name)?;
            drop(sessions);
            return crate::team::open_seat(
                registry,
                &id,
                None,
                *level,
                crate::team::Opener::Lead(caller),
            )
            .map(crate::team::Opened::reply);
        }
        // Ticket 993: the owner's Run now (`check_agent` above refused a session caller); the start runs off the lock.
        if let Request::ScheduleRunNow { id } = &env.request {
            drop(sessions);
            return crate::schedule::run_now(registry, id);
        }
        // Ticket 990 slices g to i: the ledger, notes and roles read git and small files, off the lock.
        if matches!(
            env.request,
            Request::Task { .. } | Request::Note { .. } | Request::Role { .. }
        ) {
            drop(sessions);
            return crate::ledger::dispatch(registry, caller.as_ref(), env.request);
        }
        // ORCH-2 K9 (§3.5): agent board closes run PR refresh and git unmerged checks off both locks.
        if let Some(ref agent_caller) = caller
            && crate::ledger::close::is_board_close(&env.request)
        {
            drop(sessions);
            crate::ledger::close::guard_board_close(registry, home, agent_caller, &env.request)?;
            sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
        }
        if let Request::Start {
            session,
            folder,
            env: start_env,
            receipt,
        } = env.request
        {
            return handle_start(
                registry,
                sessions,
                home,
                &env.token,
                caller.as_ref(),
                stopping,
                start_flags,
                (session, folder, start_env, receipt),
            );
        }
        if let Request::Layout { args } = env.request {
            drop(sessions);
            return crate::http::layout::forward(home, args).map(|text| Reply::Text { text });
        }
        if matches!(env.request, Request::BotFacePropose { .. }) {
            drop(sessions);
            let reply =
                crate::sessions::face::dispatch_propose(registry, caller.as_ref(), env.request);
            cadence::note_post_request(fast, post_holds, reply.is_ok());
            return reply;
        }
        let mut sessions = match crate::pages::dispatch::try_off_lock(
            sessions,
            home,
            registry,
            stopping,
            caller.as_ref(),
            env.request,
        ) {
            Ok(reply) => return reply,
            Err((s, req)) => {
                env.request = req;
                s
            }
        };
        let relay_verified = matches!(env.request, Request::WindowAnswer { .. })
            && owner
            && caller.is_none()
            && peer.as_ref().is_ok_and(|p| crate::peer::is_relay(p, home));
        peer::check_window_only(&sessions, &mut env.request, relay_verified)?;
        // Ticket 396: an owner answer in a resize's redraw gap waits for the redraw, the registry released between tries.
        if caller.is_none() && matches!(env.request, Request::Answer { .. }) {
            drop(sessions);
            return crate::templates::dispatch::answer_owner_off_lock(
                registry,
                stopping,
                env.request,
            );
        }
        let hook_event = match &env.request {
            Request::Hook { event, payload, .. } if event == "PermissionRequest" => {
                payload["nunchiro_event_id"].as_str().map(str::to_string)
            }
            _ => None,
        };
        let hook_session = match &env.request {
            Request::Hook { id, .. } => Some(id.clone()),
            _ => None,
        };
        // Ticket 991 B3: set by `nunchiro hook --hold`, whose own bounds and the agent's hook timeout are long too.
        let hold = matches!(&env.request, Request::Hook { payload, .. } if payload["nunchiro_hold"] == true);
        let aggregate = matches!(env.request, Request::Snapshot); // v1a-06
        let listed = matches!(env.request, Request::Snapshot | Request::List); // v1a-06
        // v1b-02: retain payload until the existing queue/waiting effects have completed.
        let chat_stop = match &env.request {
            Request::Hook { id, event, payload } if event == "Stop" => {
                Some((id.clone(), payload.clone()))
            }
            _ => None,
        };
        // V2-1b: exit leaves the agents. F24: `exit_if_idle` stops only when its reply is Ok (below).
        let stop = matches!(
            env.request,
            Request::Stop | Request::Exit | Request::ExitIfIdle { .. }
        );
        let quit = matches!(env.request, Request::Stop); // ticket 305: a full stop sticks
        // V2.5-39 (ticket 187): the turn-end nudge is for the session the token and peer check resolved, the hook's
        // own; the owner's hook calls and every payload field are ignored.
        let nudge = match &env.request {
            Request::Hook { id, event, .. }
                if !owner && (event == "Stop" || event == "UserPromptSubmit") =>
            {
                sessions
                    .agent_caller(&env.token)
                    .ok()
                    .filter(|caller| caller.id == *id)
                    .map(|caller| (caller.id, event.clone()))
            }
            _ => None,
        };
        // Ticket 571 (hooks slice): a session's own question tool call may become an ask to its lead
        // (`Sessions::room_question`). The ask is recorded only while the deny can still reach the bridge (the nudge's
        // budget, counted from the bridge's start); later, or for the owner's hook calls, the hook takes today's path.
        let question = match &env.request {
            Request::Hook { id, event, payload }
                if !owner
                    && caller.is_none()
                    && event == "PreToolUse"
                    && crate::board::nudge::counted_from(
                        arrived,
                        arrived_ms,
                        started_ms(&line),
                    )
                    .elapsed()
                        <= crate::board::nudge::BUDGET =>
            {
                sessions
                    .room_question(id, event, payload)
                    .map(|decision| (decision, env.request.clone()))
            }
            _ => None,
        };
        let mark = (sessions.revision(), sessions.queue.hidden_len());
        let reply = match (&caller, question) {
            (_, Some((decision, hook))) => {
                asked = Some(hook);
                Ok(Reply::HookDecision {
                    decision: Some(decision),
                })
            }
            (Some(caller), None) => sessions.handle_agent(caller, env.request), // v1a-23
            (None, None) => sessions.handle_heard(env.request),
        };
        if let Some(event) = hook_event.filter(|_| reply.is_ok()) {
            let wait = sessions.queue.begin_hook(&event, crate::queue::now_ms());
            // Ticket 991 B3: the one long waiter of this event; any other caller keeps the 1.4 s bound.
            // Only a request the hook itself can answer (allow or deny): a question's choice is typed on the agent's
            // own dialog, which is paired with its card once the hook has returned (seen with a real lead's question).
            let answerable = sessions.queue.items().iter().any(|i| {
                i.hook_event_id.as_deref() == Some(event.as_str())
                    && i.kind == crate::queue::Kind::Permission
            });
            // Look 11-17 v8 (area B S2-1): a question's hook is not waited for at all. Its answer is typed on the agent's
            // dialog, and while the hook waits the queue passes over that dialog's frames: the card stood 1.4 s with
            // the question and no choices. Ended now (below), the dialog pairs with the card as soon as it is drawn.
            let question = sessions.queue.items().iter().any(|i| {
                i.hook_event_id.as_deref() == Some(event.as_str())
                    && i.kind == crate::queue::Kind::Question
            });
            let wait = wait && !question;
            let long = wait
                && hold
                && answerable
                && sessions.queue.hold_hook(&event, crate::queue::now_ms());
            drop_and_wake(sessions, fast, post_holds, mark);
            post_noted = true;
            let deadline = std::time::Instant::now() + Duration::from_millis(1400);
            let decision = loop {
                let mut sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
                if let Some(decision) = sessions.queue.hook_response(&event) {
                    sessions.queue.end_hook(&event);
                    break Some(decision);
                }
                if !wait
                    || stopping.load(Ordering::SeqCst)
                    || !sessions.queue.hook_waits(&event, crate::queue::now_ms())
                    || (long && peer_gone(peer_fd))
                    || (!long && std::time::Instant::now() >= deadline)
                {
                    // A short waiter beside the event's long one (a replay) leaves that hold as it is.
                    if long || !sessions.queue.long_held(&event) {
                        sessions.queue.end_hook(&event);
                        if let Some(id) = &hook_session {
                            if hold {
                                sessions.unanswered_hold(id, &event); // ticket 1149
                            }
                            sessions.reread_screen(id);
                        }
                    }
                    break None;
                }
                drop(sessions);
                thread::sleep(Duration::from_millis(10));
            };
            return Ok(Reply::HookDecision { decision });
        }
        // V2.5-39: a pending nudge is the UserPromptSubmit reply, one context field (`board::nudge::on_hook`); a Stop
        // only decides it and keeps its Ack. The board is read after the registry guard is released; `on_hook`
        // re-takes the registry only for the history write. A Stop's v1b-02 plan is taken under the guard first and
        // its durable append still precedes the reply.
        let nudge =
            nudge
                .filter(|_| reply.is_ok())
                .and_then(|(me, event)| match sessions.snapshot() {
                    Ok(Reply::Snapshot { sessions: list, .. }) => Some((list, me, event)),
                    _ => None,
                });
        if let Some((list, me, event)) = nudge {
            let plan = match &chat_stop {
                Some((id, payload)) => sessions.chat_stop_plan(id, payload)?,
                None => None,
            };
            drop_and_wake(sessions, fast, post_holds, mark);
            post_noted = true;
            if let Some(plan) = plan {
                plan.persist_bounded()?;
            }
            let from = crate::board::nudge::counted_from(arrived, arrived_ms, started_ms(&line));
            return match crate::board::nudge::reply(home, &list, &me, &event, from, registry) {
                Some(nudge) => {
                    let decision = Some(nudge.output.clone());
                    nudged = Some(nudge);
                    Ok(Reply::HookDecision { decision })
                }
                // ORCH-2 U2: a writer's turn end with changed tracked files, under a `turn_end_clean` row, is held.
                None => crate::policy::gate::on_stop(home, registry, &me, &event)
                    .map_or(reply, |d| Ok(Reply::HookDecision { decision: Some(d) })),
            };
        }
        // v1b-02: only the durable append moves; success still precedes the existing Ack.
        if reply.is_ok()
            && let Some((id, payload)) = chat_stop
        {
            let plan = sessions.chat_stop_plan(&id, &payload)?;
            drop_and_wake(sessions, fast, post_holds, mark);
            post_noted = true;
            if let Some(plan) = plan {
                plan.persist_bounded()?;
            }
            return reply;
        }
        if stop && reply.is_ok() {
            if quit {
                quitting.store(true, Ordering::SeqCst); // before `stopping`, so the wind-down reads it
                let _ = fs::write(home.join(STOPPED), b""); // F24: before the socket goes
            }
            crate::stop::stop(stopping);
        }
        // v1a-06: append cached remote rows after releasing local state.
        drop_and_wake(sessions, fast, post_holds, mark);
        post_noted = true;
        // v1a-40, V1A-74 follow-up: the stopped sessions' scrollback is on disk before the Stop reply, written after
        // the registry lock is released.
        if stop {
            Sessions::drain_scrollback(registry);
        }
        // Ticket 457: after a full stop no session is left to restart from, so the start secrets' item goes (in process,
        // no dialog, outside the registry lock).
        if quit
            && reply.is_ok()
            && let Some(keychain) = crate::start_secrets::keychain(|k| std::env::var(k).ok())
        {
            crate::start_secrets::forget(&keychain, home);
        }
        let mut reply = reply?;
        if owner && aggregate {
            crate::machines::snapshot(registry, home, &env.token, true, &mut reply, stopping)?;
        } else if caller.is_some() && listed {
            crate::machines::snapshot(registry, home, &env.token, false, &mut reply, stopping)?;
        }
        Ok(reply)
    })();
    if !post_noted && post_holds {
        cadence::note_post_request(fast, true, response.is_ok());
    }
    // Ticket 573 round 3, a second guard behind `keep_out`: a reply to an outside token never carries the owner token
    // as typed (a screen an agent printed it on). shortcut: an encoded or split value is not caught; `keep_out` is the
    // boundary.
    // Round 6 (security r5 SHOULD 2): also for a token session's own credential, whose stored origin is a token.
    if !outside && let Some(presented) = &presented {
        outside = sessions.lock().is_ok_and(|s| {
            s.agent_caller(presented)
                .is_ok_and(|c| s.token_of(&c).is_some())
        });
    }
    let redact = (outside && !token.is_empty()).then_some(token);
    match reply::write(&mut *stream, &response, redact) {
        Ok(()) => Ok(()),
        Err(reply::WriteError::Encode(e)) => Err(e),
        Err(reply::WriteError::Io(e)) => {
            if let Some(nudge) = nudged {
                nudge.unsent(home, sessions);
            }
            // The deny did not leave: the question takes today's path too (the person's queue item); the ask stays in
            // the log, so the lead may still answer it.
            if let Some(hook) = asked
                && let Ok(mut sessions) = sessions.lock()
            {
                let _ = sessions.handle(hook);
            }
            Err(e)
        }
    }
}
pub use crate::machines::admission::check_receipt;

/// The registry tick: observers, delivery and the board run this often.
pub(crate) const TICK: Duration = Duration::from_millis(50);
/// S9 r3 & L6-3: the tick once nothing moved for ACTIVE and no shorter `next_deadline()` is pending.
pub(crate) const IDLE_TICK: Duration = Duration::from_millis(2000);
/// Idle CPU: the transcript observer's idle wait. Agents write their transcripts while they draw output, which
/// ends the wait at once; a line written with no output (rare) is read within this.
const OBSERVER_IDLE: Duration = Duration::from_secs(1);
/// S9 r3: how long the tick stays at TICK after a request, and after output while the registry has work in flight.
const ACTIVE: Duration = Duration::from_secs(2);
/// How long output holds TICK with nothing in flight: past the 100 ms quiet a screen read waits for
/// (`SWITCH_SETTLE`), and five ticks instead of forty for a footer an idle agent redraws.
const PASSIVE: Duration = Duration::from_millis(250);
/// Q9 en-a-J5-1: runs `work` on its own thread counted in `active`. The count drops when it ends, panics or gets no
/// thread, so the stop's wait for `active == 0` always ends.
fn counted(
    active: &Arc<std::sync::atomic::AtomicUsize>,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<thread::JoinHandle<()>> {
    struct Leave(Arc<std::sync::atomic::AtomicUsize>);
    impl Drop for Leave {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    active.fetch_add(1, Ordering::SeqCst);
    let leave = Leave(active.clone());
    thread::Builder::new().spawn(move || {
        let _leave = leave;
        work()
    })
}
#[cfg(test)]
mod tests;
