//! Owner checks at the socket: forwarding to another machine, a peer's session token, and token comparison.
use super::*;

/// The owner's request for another machine (the CLI's `--machine`, the window's New session on one; ticket 980).
/// Local-only operations (`access::PeerAccess::LocalOnly`) are never forwarded (ADR 0002).
pub(crate) fn remote_from_owner(
    sessions: &Arc<Mutex<Sessions>>,
    home: &Path,
    token: &str,
    machine: String,
    user: Option<String>,
    request: Request,
    stopping: &Arc<AtomicBool>,
) -> Response {
    if crate::access::access_row(&request).peer_machine == crate::access::PeerAccess::LocalOnly {
        return Err("operation is local owner-only; remote forwarding is not permitted".into());
    }
    if let Some(start) = crate::sessions::placement::inner_start_session(&request) {
        let guard = sessions
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        crate::sessions::placement::check_start_may_remote(&guard, home, None, start)?;
    }
    let reply = crate::machines::dispatch_owner(
        sessions,
        home,
        token,
        machine.clone(),
        user,
        request,
        stopping,
    );
    with_named_placed(reply, machine)
}

pub(crate) fn with_named_placed(reply: Response, machine: String) -> Response {
    crate::sessions::placement::attach_placed(
        reply,
        crate::machines::place::PlacedReply::simple(
            &crate::machines::place::MachineRef::alias(machine),
            "named",
            vec![],
        ),
    )
}

/// What another Mac of the user asks of this one itself, off the registry lock. The rest goes on.
pub(super) fn for_this_mac(
    sessions: &Registry,
    home: &Path,
    owner: bool,
    peer: &std::io::Result<crate::peer::Peer>,
    request: Request,
    stopping: &AtomicBool,
) -> std::ops::ControlFlow<Response, Request> {
    use std::ops::ControlFlow::{Break, Continue};
    let Request::Machine(request) = request else {
        return Continue(request);
    };
    match request {
        MachineReq::MachineSettings { machine, inner } => {
            let roles = || roles_for_relay(peer, home, sessions);
            settings::at_socket(sessions, home, owner, roles, machine, *inner, stopping)
        }
        MachineReq::StoreCopyPut { source, step } => {
            let relay = || peer.as_ref().is_ok_and(|p| crate::peer::is_relay(p, home));
            Break(if owner && relay() {
                crate::database::receive::step(home, source, step)
            } else {
                Err("operation not granted".into())
            })
        }
        request => Continue(request.into()),
    }
}

/// What the roles of this Mac carry, for the window of the user's other Mac: that window comes over the relay only.
pub(super) fn roles_for_relay(
    peer: &std::io::Result<crate::peer::Peer>,
    home: &Path,
    sessions: &Registry,
) -> Response {
    if !peer.as_ref().is_ok_and(|p| crate::peer::is_relay(p, home)) {
        return Err("operation not granted".into());
    }
    crate::sessions::role_skills::seen(sessions)
}

// v1a-13, v1a-23: for a peer inside a live session of this core, that session's token; `None` outside. A peer of
// another uid, or one the check cannot place, is refused (fail closed).
// Ticket 1023: the peer is the pid the kernel recorded at `connect`, placed by its ancestors and session id against
// the leaders this core started; nothing the caller sends or sets (its environment, the token it read) is asked.
// shortcut: this names a caller, it is no sandbox. A process that left its session's tree is the owner again (one
// fork with `setsid` while the parent exits, a child that outlives its session, a start through launchd or ssh;
// README "Known limit"). Upgrade when that must hold against a hostile agent: docs/v1/owner-boundary-spike.md.
pub(super) fn inside_token(
    peer: &std::io::Result<crate::peer::Peer>,
    sessions: &Mutex<Sessions>,
) -> Result<Option<String>, String> {
    let refused = |e: String| {
        eprintln!("owner peer check failed; owner authority refused: {e}");
        "owner peer check failed; owner authority refused".to_string()
    };
    let peer = peer.as_ref().map_err(|e| refused(e.to_string()))?;
    if peer.uid != unsafe { libc::geteuid() } {
        return Err(refused("another uid".into()));
    }
    let leaders = sessions
        .lock()
        .map_err(|_| "session registry unavailable")?
        .live_leaders()
        .map_err(refused)?;
    crate::judge::outside(peer).map_err(refused)?;
    let pairs: Vec<(u32, u32)> = leaders.iter().map(|(l, (h, _))| (*l, *h)).collect();
    match crate::peer::containing(peer, &pairs) {
        Ok(None) => Ok(None),
        Ok(Some(leader)) => leaders
            .get(&leader)
            .and_then(|(_, token)| token.clone())
            .map(Some)
            .ok_or_else(|| refused("the session has no token".into())),
        Err(e) => Err(refused(e.to_string())),
    }
}
pub(crate) fn token_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// Dispatch pre-lock machine/health/folder-probe/sticky-route requests without growing `server.rs::connection`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch_pre_lock_machine<'a>(
    home: &Path,
    owner: bool,
    token: &str,
    request: Request,
    admit_cap: Option<u32>,
    lock: impl Fn() -> Result<std::sync::MutexGuard<'a, Sessions>, String>,
    on_owner_remote: impl FnOnce(String, Option<String>, Request) -> Response,
    on_status: impl FnOnce(Option<String>, bool) -> Response,
    on_forwarded: impl FnOnce(crate::machines::Caller, Request, Option<u32>) -> Response,
) -> std::ops::ControlFlow<Response, Request> {
    use crate::machines::PreLockRoute;
    use std::ops::ControlFlow;
    match crate::machines::classify_pre_lock(owner, request, |req| {
        lock()
            .ok()
            .and_then(|s| crate::machines::sticky_route_target(&s, req))
    }) {
        PreLockRoute::LocalHealth => {
            let counts = lock().and_then(|s| {
                if !owner {
                    crate::machines::check_read_only_caller(&s, token, None)?;
                }
                Ok((
                    s.local_active_workers(),
                    s.worker_slots.live_count_now(std::time::Instant::now()) as u32,
                ))
            });
            ControlFlow::Break(counts.map(|(active, starting)| Reply::Health {
                health: crate::machines::health::collect_counts(home, active, starting),
            }))
        }
        PreLockRoute::Links => {
            let res = lock().and_then(|s| {
                if !owner {
                    crate::machines::check_links_caller(&s, token)?;
                }
                let (machine_id, links) = crate::sessions::machine_links::link_views(&s, home)?;
                Ok(Reply::Links { machine_id, links })
            });
            ControlFlow::Break(res)
        }
        PreLockRoute::MachinePolicy { action } => ControlFlow::Break(
            crate::sessions::machine_links::dispatch_policy(home, owner, token, action, lock),
        ),
        PreLockRoute::PlaceExplain(args) => ControlFlow::Break(
            crate::sessions::placement::dispatch_explain(home, owner, token, *args, lock),
        ),
        PreLockRoute::MachineList => {
            let meta_file = crate::machines::meta::load_or_default(home);
            let snap = lock().and_then(|s| {
                let caller_project = if !owner {
                    Some(crate::machines::check_machine_list_caller(&s, token)?)
                } else {
                    None
                };
                crate::machines::list_cached_snapshot(&s, &meta_file, caller_project.as_deref())
            });
            ControlFlow::Break(snap.map(crate::machines::finish_list_cached))
        }
        PreLockRoute::FolderProbe { repos, hints } => {
            if !owner
                && let Err(e) = lock().and_then(|s| {
                    crate::machines::check_read_only_caller(&s, token, Some((&repos, &hints)))
                })
            {
                return ControlFlow::Break(Err(e));
            }
            ControlFlow::Break(crate::machines::folder_probe(repos, hints))
        }
        PreLockRoute::OwnerRemote {
            machine,
            user,
            request,
            check_mismatch,
        } => {
            if check_mismatch {
                let checked = lock()
                    .and_then(|s| crate::machines::check_route_mismatch(&s, &machine, &request));
                if let Err(e) = checked {
                    return ControlFlow::Break(Err(e));
                }
            }
            ControlFlow::Break(on_owner_remote(machine, user, request))
        }
        PreLockRoute::MachineStatus { label, retry } => ControlFlow::Break(on_status(label, retry)),
        PreLockRoute::Forwarded {
            caller,
            mut request,
        } => {
            if let Some(start) = crate::sessions::placement::inner_start_session(&request)
                && let Err(e) = lock().and_then(|s| {
                    crate::sessions::placement::check_remote_destination_start(&s, home, start)
                })
            {
                return ControlFlow::Break(Err(e));
            }
            if let Err(e) = check_request(home, Asker::Agent, "", &mut request, true) {
                return ControlFlow::Break(Err(e));
            }
            ControlFlow::Break(on_forwarded(caller, request, admit_cap))
        }
        PreLockRoute::Unhandled(req) => ControlFlow::Continue(req),
    }
}

/// Check a session caller's remote eligibility under an already-held `&Sessions`.
pub(crate) fn check_session_remote_caller(
    sessions: &Sessions,
    token: &str,
    machine: &str,
    request: &Request,
    check_mismatch: bool,
) -> Result<String, String> {
    if check_mismatch {
        crate::machines::check_route_mismatch(sessions, machine, request)?;
    }
    let caller = sessions.agent_caller(token)?;
    crate::sessions::placement::check_caller_may_remote(
        sessions,
        &sessions.remote_home(),
        &caller.id,
    )?;
    if let Some(start) = crate::sessions::placement::inner_start_session(request) {
        crate::sessions::placement::check_start_may_remote(
            sessions,
            &sessions.remote_home(),
            Some(&caller),
            start,
        )?;
    }
    if sessions.token_of(&caller).is_some() {
        return Err("operation not granted to a token on another machine".into());
    }
    Ok(caller.id)
}
/// A session's request for another machine, off the lock. A right that a restart took is asked for first.
pub(super) fn from_session(
    registry: &Registry,
    home: &Path,
    token: &str,
    machine: String,
    caller_id: &str,
    mut request: Request,
    stopping: &AtomicBool,
) -> Response {
    crate::sessions::remote_lead::ask_first(registry, token, &machine, &request)?;
    check_request(home, Asker::Agent, caller_id, &mut request, true)?;
    let reply = crate::grants::dispatch_remote(registry, token, machine.clone(), request, stopping);
    with_named_placed(reply, machine)
}

/// Off-lock owner chat/context/PR-badge reads on `core.sock` (used by local CLI and verified SSH relays).
/// `SessionContext { refresh: true }` is intentionally NOT handled here and remains local window-only.
pub(crate) fn run_owner_chat_read(
    mut sessions: std::sync::MutexGuard<'_, Sessions>,
    home: &Path,
    registry: &crate::server::Registry,
    read: crate::machines::chat_relay::OwnerChatRead<'_>,
) -> Response {
    use crate::machines::chat_relay::OwnerChatRead;
    match read {
        OwnerChatRead::ChatPage {
            id,
            before,
            after,
            generation,
        } => {
            let id = id.to_string();
            if let Some(page) = sessions.acp_chat(&id, before, after) {
                return page.map(|page| Reply::ChatPage { session: id, page });
            }
            let plan = sessions.chat_plan(&id, before, after)?;
            drop(sessions);
            plan.read_live(generation)
                .map(|page| Reply::ChatPage { session: id, page })
        }
        OwnerChatRead::SessionContext { id } => {
            let id = id.to_string();
            drop(sessions);
            crate::session_context::reply(home, registry, &id, false)
        }
        OwnerChatRead::PrChip { id } => {
            let id = id.to_string();
            drop(sessions);
            crate::http::read_pr_chip(registry, &id)
        }
        OwnerChatRead::BotFace { id, sha16 } => {
            let query = crate::team::face::GetQuery {
                id: Some(id.into()),
                stage: None,
                sha16: sha16.into(),
            };
            drop(sessions);
            crate::team::face::get_png_b64(home, &query)
                .map(|png_b64| Reply::BotFacePng { png_b64 })
        }
    }
}

/// Computes fail-closed relay detection eagerly on arrival for `Request::SetMode`.
pub(super) fn eager_set_mode_relay(
    owner: bool,
    request: &Request,
    peer: &std::io::Result<crate::peer::Peer>,
) -> bool {
    owner
        && crate::sessions::model_mode::is_set_mode_request(request)
        && crate::peer::maybe_relay(peer)
}

/// Dispatches an owner socket request with the eagerly-computed fail-closed `from_relay` flag.
pub(super) fn heard(sessions: &mut Sessions, from_relay: bool, request: Request) -> Response {
    crate::sessions::model_mode::handle_heard_with_relay(sessions, request, from_relay)
}
