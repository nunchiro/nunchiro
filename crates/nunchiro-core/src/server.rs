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
pub(crate) mod hands;
mod listen;
#[cfg(test)]
use client::Until;
#[cfg(test)]
pub(crate) fn call_on_for_test(stream: UnixStream, token: &str, request: Request) -> Response {
    client::call_on(stream, token, request, None)
}
pub(crate) use client::call_with_token;
pub use client::{
    call, call_browser, call_by, call_hands, call_hands_with_token, call_hands_within, call_local,
    call_page, call_provider, call_value,
};
pub(crate) use listen::wait_readable;
#[cfg(test)]
use listen::{exit_on_signal, flock_failure, serve_locked};
pub use listen::{serve, serve_recording};
mod peer;
mod remote;
use remote::inside_token;
#[cfg(test)]
pub(crate) use remote::{check_session_remote_caller, run_owner_chat_read};
pub(crate) use remote::{remote_from_owner, token_equal};
pub(super) type Registry = Arc<Mutex<Sessions>>;
mod reply;
mod start;
#[cfg(test)]
pub(crate) use start::dispatch_destination_start_for_test;
use start::{drop_and_wake, handle_start};
mod start_record;
mod wire_domains;
pub(crate) use cadence::FastWindow;
#[cfg(test)]
pub(crate) use cadence::holds_active;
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

/// Sets 2 s read/write timeouts and reads one bounded newline-delimited frame. Returns `Ok(None)`
/// when the peer already closed before `setsockopt` (liveness probe -> EINVAL).
fn read_connection_line(stream: &mut UnixStream) -> Result<Option<String>, String> {
    for set in [UnixStream::set_read_timeout, UnixStream::set_write_timeout] {
        match set(stream, Some(Duration::from_secs(2))) {
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) => return Ok(None),
            result => result.map_err(|e| e.to_string())?,
        }
    }
    let mut line = String::new();
    BufReader::new((&mut *stream).take(FRAME_BYTES))
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(Some(line))
}

/// Parses a legacy `Envelope` line and refuses connecting `Nunchiro Hands.app` peers via
/// `nunchiro_safety::authorize(..., CallerClass::Hands)` before any legacy handler runs.
fn parse_legacy_envelope(
    stream: &UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    line: &str,
) -> Result<Envelope, String> {
    if !line.ends_with('\n') {
        return Err("incomplete or oversized request".into());
    }
    let mut env: Envelope = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let is_hands_peer = match peer {
        Ok(p) => crate::hands::peer_sig::is_hands_helper_peer(stream, p),
        Err(e) => {
            eprintln!("hands peer identity unavailable; failing closed as Hands: {e}");
            true
        }
    };
    if is_hands_peer {
        env.request = nunchiro_safety::authorize(env.request, nunchiro_safety::CallerClass::Hands)
            .map_err(|e| e.to_string())?
            .into_request();
    }
    Ok(env)
}

fn dispatch_token_request(home: &Path, owner: bool, req: &TokenReq) -> Response {
    if !owner {
        return Err("operation not granted".into());
    }
    match req {
        TokenReq::TokenCreate {
            scope,
            project,
            expires_in_ms,
        } => crate::tokens::create(home, *scope, project.as_deref(), *expires_in_ms)
            .map(|(token, secret)| Reply::TokenCreated { token, secret }),
        TokenReq::TokenList => crate::tokens::list(home).map(|tokens| Reply::Tokens { tokens }),
        TokenReq::TokenRevoke { id } => crate::tokens::revoke(home, id).map(|()| Reply::Ack),
    }
}

/// Owner-only tree/close requests whose disk checks run strictly off the registry lock.
#[allow(clippy::result_large_err)]
fn dispatch_owner_tree_or_close<'a>(
    sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    request: Request,
    relock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
) -> Result<Response, (std::sync::MutexGuard<'a, Sessions>, Request)> {
    // Q9 en-b-J6-2: an added folder is checked on disk off the registry lock (owner only: `check_agent` above).
    if let Request::Tree(TreeReq::TreeEdit { edit }) = request {
        drop(sessions);
        let edit = match crate::tree::check_edit(edit) {
            Ok(edit) => edit,
            Err(e) => return Ok(Err(e)),
        };
        return Ok(relock()
            .ok_or_else(|| "session registry unavailable".to_string())
            .and_then(|mut s| s.handle(Request::Tree(TreeReq::TreeEdit { edit }))));
    }
    if crate::sessions::library::is_model_scout(&request) {
        drop(sessions);
        return Ok(crate::sessions::library::run_model_scout_off_lock(
            home, request,
        ));
    }
    crate::sessions::close_request_off_lock(sessions, home, request, false, relock)
}

fn prepare_board(
    registry: &Registry,
    home: &Path,
    caller: Option<&crate::grants::Caller>,
    request: &Request,
) -> Result<
    (
        crate::ledger::round::BoardScope,
        Option<crate::ledger::close::BoardProbeScope>,
    ),
    String,
> {
    let reviews = crate::ledger::round::observe_board(home)?;
    if !crate::ledger::close::is_board_close(request) {
        return Ok((reviews, None));
    }
    if let Some(agent) = caller {
        crate::ledger::close::guard_board_close(registry, home, agent, request)?;
        Ok((reviews, None))
    } else {
        Ok((
            reviews,
            Some(crate::ledger::close::prepare_owner_board_close(
                home, request,
            )?),
        ))
    }
}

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
    let Some(line) = read_connection_line(stream)? else {
        return Ok(());
    };
    if hands::is_hands_line(&line) {
        return hands::handle_connection(stream, &peer, &line, token, sessions, home);
    }
    if let Some(res) = wire_domains::try_handle_connection(
        stream, &peer, &line, token, sessions, stopping, quitting, home, fast,
    ) {
        return res;
    }
    let mut outside = false; // ticket 573 round 3: an outside token's request
    let mut presented = None; // round 6: a non-owner credential, resolved for the redaction below
    let peer_fd = std::os::fd::AsRawFd::as_raw_fd(stream);
    let mut post_holds = false;
    let mut post_noted = false;
    let response: Response = (|| {
        let mut env = parse_legacy_envelope(stream, &peer, &line)?;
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
        presented = (!owner).then(|| env.token.clone());
        let (request, start_flags) =
            crate::machines::admission::unwrap_start_envelope(sessions, home, env.request, owner)?;
        let from_relay = remote::eager_set_mode_relay(owner, &request, &peer);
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
        // v2-10c: the library cache, read by the owner only (the app's `serve`); never a session or remote caller.
        // Unlocked: a resolve hashes stored files and never waits on the network.
        match &env.request {
            Request::LibsResolve { .. } | Request::LibsEntry { .. } if !owner => {
                return Err("operation not granted".into());
            }
            Request::Token(req) => return dispatch_token_request(home, owner, req),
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
        if let Request::Machine(MachineReq::MachineSettings { machine, inner }) = env.request {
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
        match remote::dispatch_pre_lock_machine(
            home,
            owner,
            &env.token,
            env.request,
            start_flags.admit_cap,
            || {
                sessions
                    .lock()
                    .map_err(|_| "session registry unavailable".to_string())
            },
            |m, u, r| remote_from_owner(sessions, home, &env.token, m, u, r, stopping),
            |label, retry| crate::machines::status(sessions, home, label, retry),
            |caller, req, cap| {
                crate::machines::forwarded(sessions, home, caller, req, stopping, cap)
            },
        ) {
            std::ops::ControlFlow::Break(reply) => return reply,
            std::ops::ControlFlow::Continue(req) => env.request = req,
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
        if let Request::Session(SessionReq::AgentRead { id, source, lines }) = &env.request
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
        if let Request::Session(SessionReq::Events { project, since }) = &env.request {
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
        if let Request::Approval(ApprovalReq::SetupStatus { .. } | ApprovalReq::SetupGrant { .. }) =
            &env.request
        {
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
            match crate::machines::split_session_remote(&sessions, env.request) {
                std::ops::ControlFlow::Break((machine, mut request, check_mismatch)) => {
                    let caller_id = remote::check_session_remote_caller(
                        &sessions,
                        &env.token,
                        &machine,
                        &request,
                        check_mismatch,
                    )?;
                    drop(sessions);
                    crate::sessions::remote_lead::ask_first(
                        registry, &env.token, &machine, &request,
                    )?;
                    check_request(home, Asker::Agent, &caller_id, &mut request, true)?;
                    return remote::with_named_placed(
                        crate::grants::dispatch_remote(
                            registry,
                            &env.token,
                            machine.clone(),
                            request,
                            stopping,
                        ),
                        machine,
                    );
                }
                std::ops::ControlFlow::Continue(req) => env.request = req,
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
                    Request::Session(
                        SessionReq::AgentPrompt { id, .. } | SessionReq::AgentSend { id, .. },
                    )
                    | Request::Chat(ChatReq::SendText { id, .. } | ChatReq::SteerNow { id, .. }) => {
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
        if caller.is_none() {
            match dispatch_owner_tree_or_close(sessions, home, env.request, || registry.lock().ok())
            {
                Ok(reply) => return reply,
                Err((s, req)) => (sessions, env.request) = (s, req),
            }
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
        if matches!(
            env.request,
            Request::Session(SessionReq::AgentFailover { .. })
        ) || (caller.is_none()
            && matches!(
                env.request,
                Request::Session(SessionReq::SwitchModel { .. })
            ))
        {
            drop(sessions);
            return crate::sessions::failover::dispatch(registry, caller.as_ref(), env.request);
        }
        if let Request::Machine(MachineReq::ForgetMachine { alias }) = env.request {
            drop(sessions);
            return crate::sessions::forget_machine(registry, &alias);
        }
        if let Request::Machine(MachineReq::MachineDetails { alias }) = env.request {
            drop(sessions);
            return crate::machines::discovery::reply(registry, alias);
        }
        // v25f: outside the registry lock, as MachineDetails; a probe may wait on ssh for seconds.
        if let Request::Machine(MachineReq::MachineAliases) = env.request {
            drop(sessions);
            return crate::machines::aliases::reply(registry, home);
        }
        if let Request::Machine(MachineReq::MachineProbe { host, user, port }) = env.request {
            drop(sessions);
            return crate::machines::aliases::probe(&host, user.as_deref(), port);
        }
        if let Request::Machine(MachineReq::MachineShare) = env.request {
            drop(sessions);
            return crate::machines::share::reply();
        }
        if let Request::Machine(MachineReq::MachineTrust { alias, link }) = env.request {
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
        if matches!(env.request, Request::Widget(WidgetReq::WidgetAct { .. })) {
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
        if let usage @ Request::AccountUsage { .. } = &env.request {
            drop(sessions); // v2-2c: reads transcripts, so off the registry lock
            let reply = crate::usage::reply_to(home, usage);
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
        if let Request::Chat(ChatReq::HandoffPreview {
            id,
            through,
            last_five,
        }) = &env.request
        {
            drop(sessions);
            return crate::http::read_handoff(registry, id, through.as_deref(), *last_five);
        }
        if let Request::Chat(send @ ChatReq::HandoffSend { .. }) = &env.request {
            drop(sessions);
            return crate::sessions::handoff_send(registry, Some(stopping), send);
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
        if let Request::Approval(ApprovalReq::AgentCommandCheck {
            agent,
            path,
            args,
            env,
        }) = env.request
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
        // v1b-02 / REMOTE-CHAT-01: authorization above is unchanged; no chat/context/PR-badge I/O under the registry lock.
        if let Some(read) = crate::machines::chat_relay::classify_owner_chat_read(&env.request) {
            return remote::run_owner_chat_read(sessions, home, registry, read);
        }
        // The starts waiting for memory: the owner's alone (`check_agent` refuses a session caller too).
        if let Request::Session(
            SessionReq::MemoryWaitList
            | SessionReq::MemoryWaitGo { .. }
            | SessionReq::MemoryWaitCancel { .. }
            | SessionReq::StartOrWait { .. },
        ) = &env.request
        {
            if caller.is_some() {
                return Err("operation not granted".into());
            }
            drop(sessions);
            return match &env.request {
                Request::Session(SessionReq::MemoryWaitGo { id }) => {
                    crate::pressure::answer(registry, stopping, id, true)
                }
                Request::Session(SessionReq::MemoryWaitCancel { id }) => {
                    crate::pressure::answer(registry, stopping, id, false)
                }
                Request::Session(SessionReq::MemoryWaitList) => Ok(Reply::MemoryWait {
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
        if let Request::Schedule(ScheduleReq::ScheduleRunNow { id }) = &env.request {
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
        // Git and PR probes run off both locks. Owner writes still go through board Undo.
        let _board_probes;
        let request = &env.request;
        if crate::board::needs_projection(request) {
            drop(sessions);
            _board_probes = prepare_board(registry, home, caller.as_ref(), request)?;
            sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
        }
        match crate::machines::admission::split_start_request(env.request, owner)? {
            std::ops::ControlFlow::Break(s) => {
                let ctx = (home, env.token.as_str(), caller.as_ref(), stopping.as_ref());
                return handle_start(registry, sessions, ctx, &peer, start_flags, s);
            }
            std::ops::ControlFlow::Continue(req) => env.request = req,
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
        let mut sessions = match crate::templates::dispatch::try_off_lock(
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
        let relay_verified = matches!(
            env.request,
            Request::Approval(ApprovalReq::WindowAnswer { .. })
        ) && owner
            && caller.is_none()
            && peer.as_ref().is_ok_and(|p| crate::peer::is_relay(p, home));
        peer::check_window_only(&sessions, &mut env.request, relay_verified)?;
        // Ticket 396: an owner answer in a resize's redraw gap waits for the redraw, the registry released between tries.
        if caller.is_none() && matches!(env.request, Request::Approval(ApprovalReq::Answer { .. }))
        {
            drop(sessions);
            return crate::server::hands::answer_owner_off_lock(registry, stopping, env.request);
        }
        let hook_event = match &env.request {
            Request::Session(SessionReq::Hook { event, payload, .. })
                if event == "PermissionRequest" =>
            {
                payload["nunchiro_event_id"].as_str().map(str::to_string)
            }
            _ => None,
        };
        let hook_session = match &env.request {
            Request::Session(SessionReq::Hook { id, .. }) => Some(id.clone()),
            _ => None,
        };
        // Ticket 991 B3: set by `nunchiro hook --hold`, whose own bounds and the agent's hook timeout are long too.
        let hold = matches!(&env.request, Request::Session(SessionReq::Hook { payload, .. }) if payload["nunchiro_hold"] == true);
        let aggregate = matches!(env.request, Request::Session(SessionReq::Snapshot)); // v1a-06
        let listed = matches!(
            env.request,
            Request::Session(SessionReq::Snapshot | SessionReq::List)
        ); // v1a-06
        // v1b-02: retain payload until the existing queue/waiting effects have completed.
        let chat_stop = match &env.request {
            Request::Session(SessionReq::Hook { id, event, payload }) if event == "Stop" => {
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
            Request::Session(SessionReq::Hook { id, event, .. })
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
            Request::Session(SessionReq::Hook { id, event, payload })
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
            (None, None) => remote::heard(&mut sessions, from_relay, env.request),
        };
        if let Some(event) = hook_event.filter(|_| reply.is_ok()) {
            let (wait, long) =
                begin_hook_wait(&mut sessions.queue, hook_session.as_deref(), &event, hold);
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
        let nudge = nudge.filter(|_| reply.is_ok()).and_then(|(me, event)| {
            match sessions.snapshot(&crate::queue::view::Device::MAC) {
                Ok(Reply::Snapshot { sessions: list, .. }) => Some((list, me, event)),
                _ => None,
            }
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
            crate::machines::snapshot(
                registry,
                home,
                &env.token,
                Some(&crate::queue::view::Device::MAC),
                &mut reply,
                stopping,
            )?;
        } else if caller.is_some() && listed {
            crate::machines::snapshot(registry, home, &env.token, None, &mut reply, stopping)?;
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
            // The deny did not leave: the question takes today's path too (the person's queue item).
            if let Some(hook) = asked
                && let Ok(mut sessions) = sessions.lock()
            {
                crate::sessions::question_unsent(&mut sessions, hook);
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
fn begin_hook_wait(
    queue: &mut crate::queue::Queue,
    session_id: Option<&str>,
    event: &str,
    hold: bool,
) -> (bool, bool) {
    let wait = queue.begin_hook(event, crate::queue::now_ms());
    // Ticket 991 B3: only a permission hook is held; a question's choice is typed on the agent's dialog (area B S2-1).
    let items = queue.items();
    let answerable = items.iter().any(|i| {
        i.hook_event_id.as_deref() == Some(event) && i.kind == crate::queue::Kind::Permission
    });
    let question = items.iter().any(|i| {
        i.hook_event_id.as_deref() == Some(event) && i.kind == crate::queue::Kind::Question
    });
    let wait = wait && !question;
    let long = wait
        && hold
        && answerable
        && queue.hold_hook_for(session_id, event, crate::queue::now_ms());
    (wait, long)
}
#[cfg(test)]
mod tests;
