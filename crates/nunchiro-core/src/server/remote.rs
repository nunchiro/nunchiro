//! Owner checks at the socket: forwarding to another machine, a peer's session token, and token comparison.
use super::*;

/// The owner's request for another machine (the CLI's `--machine`, the window's New session on one; ticket 980).
/// A local owner-only operation is never forwarded; the window/owner APIs below stay local (v1a-06 merge).
pub(crate) fn remote_from_owner(
    sessions: &Arc<Mutex<Sessions>>,
    home: &Path,
    token: &str,
    machine: String,
    request: Request,
    stopping: &Arc<AtomicBool>,
) -> Response {
    if matches!(
        request,
        Request::ChatPage { .. }
            | Request::StartOrWait { .. } // the starts waiting for memory: this Mac's own
            | Request::MemoryWaitList
            | Request::MemoryWaitGo { .. }
            | Request::MemoryWaitCancel { .. }
            | Request::HandoffPreview { .. } // v2-3b
            | Request::HandoffSend { .. }
            | Request::PrChip { .. } // v2-8b
            | Request::PrLive { .. } // v2-8c
            | Request::PrLiveSet { .. }
            | Request::PrWatch { .. }
            | Request::PrFront { .. }
            | Request::PrView { .. } // V2.5-8/9
            | Request::PrList { .. }
            | Request::PrMerge { .. }
            | Request::PrBranch { .. } // ticket 373
            | Request::ApprovalStatus { .. }
            | Request::ApprovalGrant { .. }
            | Request::SetupStatus { .. } // ticket 259: this Mac's worktrees and approvals
            | Request::SetupGrant { .. }
            | Request::AgentCommandStatus { .. } // ticket 358: this Mac's own command
            | Request::AgentCommandCheck { .. }
            | Request::AgentCommandGrant { .. }
            | Request::AgentCommandReset { .. }
            | Request::AcpAgentStatus { .. } | Request::AcpAgentGrant { .. } // V2-4a: approving an agent is local and human-only
            | Request::AcpAgents | Request::AcpAgentCheck { .. } | Request::AcpAgentAdd { .. } // V2-4b: setup requests are local
            | Request::AcpAgentLogin { .. } | Request::AcpAgentSignIn { .. } | Request::AcpAgentSignInState { .. }
            | Request::AcpAgentSignInCancel { .. } | Request::AcpAgentSignOut { .. } | Request::AcpAgentTry { .. }
            | Request::AgentUpdateStart { .. } | Request::AgentUpdateCancel { .. } | Request::AgentUpdateState // ticket 358
            | Request::ExtensionsList | Request::ExtensionsMcpAdd { .. } | Request::ExtensionsMcpRemove { .. } // ticket 276
            | Request::ExtensionsItemFiles { .. } | Request::ExtensionsItemRead { .. } | Request::ExtensionsItemSave { .. }
            | Request::ExtensionsSkillNew { .. } | Request::ExtensionsItemRemove { .. }
            | Request::BoardResolve { .. } | Request::WidgetList | Request::WidgetRun { .. } | Request::WidgetAct { .. }
            | Request::WidgetPage { .. } | Request::WidgetPageData { .. } | Request::Plugin { .. } | Request::ImagePut { .. }
            | Request::AccountList | Request::AccountCheck { .. } | Request::AccountAdd { .. } | Request::AccountRemove { .. }
            | Request::AccountRename { .. } | Request::AccountSignIn { .. } | Request::AccountSignInCode { .. }
            | Request::AccountSignInCancel { .. } | Request::AccountSignInState { .. }
            | Request::SessionContext { .. } | Request::Subagents { .. } | Request::AccountUsage { .. } | Request::UsageDetail { .. }
            | Request::CodexResetRead { .. } | Request::CodexResetUse { .. } | Request::CodexResetLog // needs 225
            | Request::UserCommands { .. } // ticket-98
            | Request::FirstRun // v2-5a
            | Request::GitProviders { .. } // v25f: the CLI logins of this Mac
            | Request::ProjectCreate { .. } // ticket 370: makes a folder at a typed location
            | Request::OpenInEditor { .. } // V2.5-15: an editor opens on this Mac only
            | Request::EditorApps // ticket 375: this Mac's apps
            | Request::ProblemFix { .. } // v2-5b
            | Request::LimitResume { .. } // ticket 372: a timer that types into a local session
            | Request::Typing { .. } // the owner's typing and his choices on a waiting message stay local
            | Request::SendNow { .. }
            | Request::SendLater { .. }
            | Request::SendAttach { .. }
            | Request::SendDetach { .. }
            | Request::Direct { .. }
            | Request::DraftTaken { .. }
            | Request::DraftPutBack { .. }
            | Request::TakeBack { .. }
            | Request::TeamOpen { .. } // ticket 990: a seat opens on this Mac, for its own lead
            | Request::Task { .. } // ticket 990 slice g: the ledger is this core's
            | Request::Note { .. } // ticket 990 slice h
            | Request::Role { .. } // ticket 990 slice i
            | Request::CloseUndo { .. } // V2-6d
            | Request::CloseIdle { .. } // ticket 1130: the window's restart for a new MCP server
            | Request::ScheduleList // V2.5-11: a timer that starts agent work stays local
            | Request::ScheduleAdd { .. } | Request::ScheduleRemove { .. }
            | Request::ScheduleRunNow { .. } // ticket 993
            | Request::SchedulePause { .. }
            | Request::SchedulePrecheck { .. } // ORCH-2 U4
            | Request::Routine { .. }
            | Request::SchedulePropose { .. } | Request::ScheduleChange { .. } // schedules stay local
            | Request::SkillPropose { .. } | Request::SkillUndo { .. } // managed skills stay local
            | Request::BotOffer { .. } | Request::BotFaceSet { .. } | Request::BotFaceClear { .. } | Request::BotFaceUpload { .. } | Request::BotFaceGet { .. } | Request::BotFacePropose { .. } | Request::BotTemplates | Request::BotTemplateInstall { .. } | Request::BotExport { .. } | Request::TriggerPropose { .. } // made on this Mac
            | Request::BotMemory { .. } | Request::PageList | Request::PageGet { .. } | Request::PagePut { .. } | Request::PageAsk { .. } // a bot's memory and pages are this Mac's
            | Request::OutboxStage { .. } | Request::OutboxSpend { .. } | Request::StepShot { .. } | Request::BrowserTaken { .. } // the Outbox and the browser's Step pictures are this Mac's
            | Request::LibsResolve { .. } // v2-10c
            | Request::LibsEntry { .. }
            | Request::TokenCreate { .. } // ticket 573: a token is for this core only
            | Request::TokenList
            | Request::TokenRevoke { .. }
            | Request::WindowAuth // v1a-13: the window token never leaves this machine
            | Request::WindowAnswer { .. } // DF-02: made only by the owner-window RemoteTab route, never via Remote
    ) || crate::machines::is_local_only_machine_request(&request)
        || crate::git_write::form_op(&request) // the Diff panel's git ops: this Mac's folder
        // Integrations M1: a session's files are read on its Mac, which confines them itself; Nunchiro's data stays here.
        || matches!(&request, Request::FilesList { root, .. } | Request::FileRead { root, .. } | Request::FilesSearch { root, .. } | Request::FileWrite { root, .. } if root == "data")
        // Phase 4 M1: the other Mac's `files::write` confines the save and refuses Nunchiro's own files by their real
        // path; this typed-path check only answers early.
        || matches!(&request, Request::FileWrite { path, .. } if crate::files::touches_nunchiro(Path::new(path)))
    {
        return Err("operation is local owner-only; remote forwarding is not permitted".into());
    }
    if let Some(start) = crate::sessions::placement::inner_start_session(&request) {
        let guard = sessions
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        crate::sessions::placement::check_start_may_remote(&guard, home, None, start)?;
    }
    let reply =
        crate::machines::dispatch_owner(sessions, home, token, machine.clone(), request, stopping);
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
    on_owner_remote: impl FnOnce(String, Request) -> Response,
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
            ControlFlow::Break(on_owner_remote(machine, request))
        }
        PreLockRoute::MachineStatus { label, retry } => ControlFlow::Break(on_status(label, retry)),
        PreLockRoute::Forwarded {
            caller,
            mut request,
        } => {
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
