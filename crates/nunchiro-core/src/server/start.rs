//! A new seat's start over the socket: the start itself, its hold on the session, and the wake after the lock drops.
use super::*;

/// A new seat's start over the socket, past its memory check: the owner's (`caller` none) or a session's, which is
/// checked again by its token at the start. `machine`: another Mac's owner sent it under that machine's access.
pub(super) fn handle_start<'a>(
    registry: &'a Mutex<Sessions>,
    sessions: std::sync::MutexGuard<'a, Sessions>,
    ctx: (&Path, &str, Option<&crate::grants::Caller>, &AtomicBool),
    peer: &std::io::Result<crate::peer::Peer>,
    mut flags: crate::machines::admission::StartFlags,
    req: crate::machines::admission::StartRequest,
) -> Response {
    let (home, req_token, caller, stopping) = ctx;
    if req.anyway {
        flags.anyway = true;
    }
    if caller.is_none() && crate::peer::maybe_relay(peer) {
        flags.from_relay = true;
    }
    if flags.from_admit || flags.machine.is_some() || flags.from_relay {
        crate::sessions::placement::check_remote_destination_start(&sessions, home, &req.session)?;
    }
    let home_origin = !flags.from_admit && flags.machine.is_none();
    if req
        .receipt
        .as_deref()
        .is_some_and(|r| r.starts_with("route-"))
    {
        if !home_origin || flags.from_relay || req.machine.is_some() || !req.env.is_empty() {
            return Err("operation not granted".into());
        }
        return run_local_start(registry, sessions, ctx, &flags, &req);
    }
    if home_origin && (req.from_place_start || flags.explicit_local || caller.is_some()) {
        drop(sessions);
        let lock = || {
            registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())
        };
        return crate::sessions::placement::execute_placed_start(
            home,
            caller,
            &req,
            &flags,
            lock,
            |s| run_local_start(registry, s, ctx, &flags, &req),
            |alias, remote_req| {
                if caller.is_some() {
                    crate::grants::dispatch_remote(
                        registry,
                        req_token,
                        alias.to_string(),
                        remote_req,
                        stopping,
                    )
                } else {
                    crate::machines::dispatch(
                        registry,
                        home,
                        true,
                        req_token,
                        alias.to_string(),
                        remote_req,
                        stopping,
                    )
                }
            },
        );
    }
    let reply = run_local_start(registry, sessions, ctx, &flags, &req);
    if home_origin {
        crate::sessions::placement::attach_placed(
            reply,
            crate::machines::place::PlacedReply::simple(
                &crate::machines::place::MachineRef::Local,
                "default_local",
                vec![],
            ),
        )
    } else {
        reply
    }
}

fn run_local_start<'a>(
    registry: &'a Mutex<Sessions>,
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    ctx: (&Path, &str, Option<&crate::grants::Caller>, &AtomicBool),
    flags: &crate::machines::admission::StartFlags,
    req: &crate::machines::admission::StartRequest,
) -> Response {
    let (home, req_token, caller, stopping) = ctx;
    let (session, folder, start_env, receipt) = (
        req.session.clone(),
        req.folder.clone(),
        req.env.clone(),
        req.receipt.clone(),
    );
    if flags.from_admit || flags.machine.is_some() || flags.from_relay {
        crate::sessions::placement::check_remote_destination_start(&sessions, home, &session)?;
    }
    let reservation = crate::sessions::launch_plan::take(
        &mut sessions,
        receipt.as_deref(),
        caller.map(|c| c.id.as_str()),
        &session,
        folder.as_deref(),
    )?;
    sessions = crate::machines::admission::check_start_plugin(
        registry,
        sessions,
        home,
        caller,
        &session,
        flags.anyway,
    )?;
    if let Some(access) = flags.machine {
        let allow_full = crate::machines::policy::allow_full_access_unlocked(home);
        crate::machines::admission::check_access_ceiling(access, allow_full, &session)?;
    }
    let mut claim = crate::machines::admission::ReceiptClaim::empty();
    if let Some(ref r) = receipt {
        let (s, hit) = crate::machines::admission::claim_or_wait_receipt(
            registry,
            sessions,
            caller.map(|c| c.id.clone()),
            r.clone(),
            &mut claim,
        )?;
        sessions = s;
        if let Some(reply) = hit {
            return Ok(reply);
        }
    }
    let who = if caller.is_none() {
        crate::pressure::Who::Owner
    } else {
        crate::pressure::Who::Session
    };
    if let Err(held) = crate::pressure::check_start(&session, who, flags.anyway, "start") {
        if reservation.is_some() {
            return Err(held);
        }
        let Some(caller) = caller else {
            return Err(held);
        };
        return Err(hold_session_start(
            &mut sessions,
            caller,
            req_token,
            session,
            folder,
            start_env,
        ));
    }
    let remote_origin = flags.from_admit || flags.machine.is_some();
    let held_slot = crate::machines::admission::reserve_start_slot(
        registry,
        sessions,
        home,
        &session,
        caller,
        flags.admit_cap,
        receipt.clone(),
        remote_origin,
    )?;
    let had_slot = held_slot.is_some();
    let reply = start_seat(
        registry,
        stopping,
        (caller, flags.machine, req_token),
        &session,
        folder,
        start_env,
        held_slot,
        reservation,
    );
    crate::machines::admission::finish_start_reply(
        registry,
        &mut claim,
        had_slot,
        receipt,
        remote_origin,
        &reply,
    );
    reply
}
#[allow(clippy::too_many_arguments)]
fn start_seat(
    registry: &Mutex<Sessions>,
    stopping: &AtomicBool,
    (caller, machine, token): (
        Option<&crate::grants::Caller>,
        Option<crate::machines::MachineAccess>,
        &str,
    ),
    session: &StartSession,
    folder: Option<std::path::PathBuf>,
    start_env: std::collections::BTreeMap<String, String>,
    mut admission: Option<crate::machines::admission::HeldSlot<'_>>,
    reservation: Option<crate::sessions::launch_plan::Reservation>,
) -> Response {
    let mut request = session.clone();
    if reservation.is_some() {
        request.account = None;
    }
    let held = admission.as_ref().and_then(|a| a.receipt.as_deref());
    let own = caller.is_none() && machine.is_none() && admission.is_none() && reservation.is_none();
    let mut launch = registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .launch_as(caller, request, false)?
        .managed(reservation.is_some())
        .for_role(held)
        .with_folder(folder.clone())
        .with_env(start_env)?;
    launch = crate::sessions::launch_plan::attach(launch, reservation)?;
    if caller.is_none() {
        launch = launch.owner_terminal().on_machine(machine); // ticket 1008 round 2
        // Another Mac names a Lead here only with Full access. An option of the agent can make another conversation of the
        // resumed one, so only Nunchiro's own options, which the core takes out, may stand here.
        let full = machine.is_none_or(|a| a == crate::machines::MachineAccess::FullAccess);
        let same = session.args.iter().all(|a| a.starts_with("--nunchiro-"));
        launch = launch.pressed(full && same);
    }
    // v2-5b: the owner's Start of a missing agent still opens a tab, with its card.
    let mut launch = match launch.prepare() {
        Ok(launch) => launch,
        Err(e) => {
            return registry
                .lock()
                .map_err(|_| "session registry unavailable")?
                .start_failed_at(session, folder.as_deref(), own, e);
        }
    };
    let result = {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let ready = if stopping.load(Ordering::SeqCst) {
            Err("core is stopping".into())
        } else {
            caller
                .map(|_| sessions.agent_caller(token))
                .transpose()
                .map(drop)
        };
        let started = if let Err(err) = ready {
            if let Some(held) = admission.as_mut() {
                held.guard.cancel(&mut sessions);
            }
            Err(err)
        } else {
            let slot = match admission.as_mut() {
                Some(held) => launch.commit_slot(&mut sessions, &mut held.guard, held.cap, caller),
                None => Ok(()),
            };
            slot.and_then(|()| match caller {
                Some(caller) => sessions.start_granted_as(
                    caller,
                    &launch,
                    false,
                    crate::sessions::Admission::Reserved,
                    |_| Ok(()),
                ),
                None if admission.is_some() => {
                    launch.start_as(&mut sessions, None, crate::sessions::Admission::Reserved)
                }
                None => sessions.start(&launch),
            })
        };
        match (started, admission.take()) {
            (Ok(mut s), Some(held)) => {
                sessions.mark_started_receipt(&s.id, held.receipt.clone(), held.remote_worker);
                if let Some(r) = held.receipt {
                    s.start_receipt = Some(r);
                }
                if held.remote_worker {
                    s.remote_worker = true;
                }
                Ok(s)
            }
            (other, _) => other,
        }
    };
    if result.is_err() {
        crate::sessions::flush_off_lock_stops(|| registry.lock().ok());
    }
    // F15: off the lock, so a folder that does not answer holds this request only.
    let result = result.map_err(|e| {
        crate::sessions::refused_start(crate::sessions::probe_folder, session.kind, &launch.cwd, e)
    });
    if result.is_ok() {
        launch.committed = true;
    }
    // v2-5b / ticket 573 slice 1: the owner's broken ACP adapter keeps its tab with a card, as missing agents do.
    if let (Err(e), None) = (&result, caller)
        && session.kind == AgentKind::Acp
    {
        return registry
            .lock()
            .map_err(|_| "session registry unavailable")?
            .start_failed_at(session, folder.as_deref(), own, e.clone());
    }
    started_reply(registry, session.worktree, result)
}

/// A session's held start, kept to go by itself (`pressure::wait`); the sentence it answers. The session hears how it
/// ended in one line.
fn hold_session_start(
    sessions: &mut Sessions,
    caller: &crate::grants::Caller,
    token: &str,
    session: StartSession,
    folder: Option<std::path::PathBuf>,
    start_env: std::collections::BTreeMap<String, String>,
) -> String {
    let asker = sessions
        .session_of(&caller.id)
        .map(|s| s.label)
        .unwrap_or_default();
    let agent = match session.label.trim() {
        "" => crate::pressure::kind_name(session.kind).to_string(),
        label => label.to_string(),
    };
    // The same start asked again while it waits is the same entry.
    let key =
        serde_json::to_string(&(&caller.id, &session, &folder, &start_env)).unwrap_or_default();
    let project = crate::pressure::place_name(&session.project);
    // VC1: held for a new agent version's delivery check, or for memory (`pressure::check_start`).
    let why = crate::pressure::Why::of(session.kind);
    // Released only once both clear: memory, and the check when it holds the seat too.
    let check = crate::agent_canary::seat_waits(session.kind).then_some(session.kind);
    let (caller, token, name) = (caller.clone(), token.to_string(), agent.clone());
    let go: crate::pressure::Go = Box::new(move |registry, stopping, done| {
        use crate::pressure::Done;
        let result = match done {
            Done::Released | Done::Anyway => {
                crate::machines::admission::reserve_held_slot(registry, &session, &caller)
                    .and_then(|admission| {
                        start_seat(
                            registry,
                            stopping,
                            (Some(&caller), None, &token),
                            &session,
                            folder,
                            start_env,
                            admission,
                            None,
                        )
                    })
                    .and_then(|reply| match reply {
                        Reply::Started { session, .. } => Ok(session.id),
                        _ => Err("the core started nothing".to_string()),
                    })
            }
            Done::Cancelled | Done::Dropped => Err(String::new()),
        };
        let line = crate::pressure::session_line(&name, done, &result, why);
        if let Ok(mut sessions) = registry.lock()
            && let Err(e) = sessions.memory_line(&caller.id, line)
        {
            eprintln!("memory pressure: the waiting start's line was not sent: {e}");
        }
        result
    });
    crate::pressure::hold_check(
        key,
        agent,
        project,
        crate::pressure::Asker::Session(asker),
        2,
        check,
        go,
    );
    why.waiting_session().to_string()
}

/// L6-3 & NT-07: drops the registry lock and runs post-request revision wake (`cadence::note_post_request`)
/// after state changes are committed, preventing stale pre-commit window wakes.
pub(super) fn drop_and_wake(
    sessions: std::sync::MutexGuard<'_, Sessions>,
    fast: Option<&Mutex<FastWindow>>,
    holds: bool,
    mark: (u64, usize),
) {
    let changed = sessions.revision() != mark.0 || sessions.queue.hidden_len() != mark.1;
    drop(sessions);
    cadence::note_post_request(fast, holds, changed);
}

#[cfg(test)]
pub(crate) fn dispatch_destination_start_for_test(
    registry: &Mutex<Sessions>,
    home: &Path,
    token: &str, // of the agent that asks; empty: the user
    request: Request,
) -> Response {
    let owner = token.is_empty();
    let stopping = AtomicBool::new(false);
    let (a, _b) = std::os::unix::net::UnixStream::pair().expect("unix stream pair");
    let peer = crate::peer::of(&a);
    let (inner, flags) =
        crate::machines::admission::unwrap_start_envelope(registry, home, request, owner)?;
    let std::ops::ControlFlow::Break(start_req) =
        crate::machines::admission::split_start_request(inner, owner)?
    else {
        panic!("expected start request");
    };
    let sessions = registry.lock().expect("session registry unavailable");
    let caller = (!owner).then(|| sessions.agent_caller(token)).transpose()?;
    handle_start(
        registry,
        sessions,
        (home, token, caller.as_ref(), &stopping),
        &peer,
        flags,
        start_req,
    )
}
