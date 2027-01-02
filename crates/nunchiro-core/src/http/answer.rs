//! One window frame's answer on the frame loop: layout, watches, and the requests the loop runs itself.
use super::*;
use crate::api::{ApprovalReq, ChatReq, MachineReq, SessionReq};
use crate::sessions::{Admission, Admission::Tab, close_off_lock};

type Reg = Mutex<Sessions>;

fn answer_machine(registry: &Reg, home: &Path, req: MachineReq) -> Response {
    match req {
        MachineReq::ForgetMachine { alias } => crate::sessions::forget_machine(registry, &alias),
        MachineReq::MachineDetails { alias } => crate::machines::discovery::reply(registry, alias),
        MachineReq::MachineAliases => crate::machines::aliases::reply(registry, home),
        MachineReq::MachineProbe { host, user, port } => {
            crate::machines::aliases::probe(&host, user.as_deref(), port)
        }
        MachineReq::MachineShare => crate::machines::share::reply(),
        MachineReq::MachineTrust { alias, link } => {
            crate::machines::share::trust(registry, home, &alias, &link)
        }
        MachineReq::MachineStatus { label, retry } => {
            crate::machines::status(registry, home, label, retry)
        }
        other => {
            let sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            let (mut sessions, request) =
                match Sessions::run_off_lock_io(sessions, home, Request::Machine(other)) {
                    Ok(reply) => return reply,
                    Err(pair) => pair,
                };
            sessions.handle_heard(request)
        }
    }
}

/// A move to Done is stored and answered at once: Git and GitHub take seconds, and this runs on the frame loop.
fn board_write(
    registry: &Arc<Reg>,
    home: &Path,
    mut sessions: std::sync::MutexGuard<'_, Sessions>,
    request: Request,
) -> Response {
    let id = crate::ledger::close::moved_item(&request).cloned();
    let reply = sessions.handle_heard(request);
    if reply.is_ok()
        && let Some(id) = id
    {
        let (registry, home) = (registry.clone(), home.to_path_buf());
        thread::spawn(move || {
            if let Err(e) = check_done(&registry, &home, &id) {
                eprintln!("task {id}: its mark of open work stays: {e}");
            }
        });
    }
    reply
}

/// Takes the mark of open work off a task that is done, once full and fresh proof shows that nothing is open.
fn check_done(registry: &Reg, home: &Path, id: &str) -> Result<(), String> {
    use crate::ledger::{Ledger, after, close};
    let _one = close::LOOK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let ledger = Ledger::open(home);
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    // A session can work in a folder without a seat on the task.
    let seats = |sessions: &Sessions, task: &crate::ledger::Task| {
        if task.worktrees.iter().any(|w| sessions.live_in(w)) {
            return Err("a session runs in its folder".to_string());
        }
        let now = |s: &crate::ledger::Seat| (s.session.clone(), sessions.seat_now(&s.session));
        Ok(task.seats.iter().map(now).collect())
    };
    let looked = close::look(
        &ledger,
        id,
        &crate::pr_live::refresh_prs_for_close,
        &|task| {
            let sessions = lock()?;
            seats(&sessions, task)
        },
        &|path| {
            let sessions = lock().ok()?;
            sessions.recorded_worktree(path)
        },
    )?;
    let Some(looked) = looked else { return Ok(()) };
    // No session starts, and no Undo of the window comes, between this reading of the sessions and the save.
    let mut sessions = lock()?;
    let now = seats(&sessions, &looked.snap.task)?;
    let Some(task) = looked.save(&ledger, now)? else {
        return Ok(());
    };
    let retired = sessions.retire_merge_card(&task.id);
    drop(sessions);
    after::release(registry, home);
    crate::team::skills::check_all_regressions_off_lock(registry, home);
    crate::events::tasks(&task.place);
    retired
}

/// A ledger, note or role request with the owner's reach. `window`: it came through this Mac's own window.
pub(super) fn ledger(registry: &Reg, window: bool, request: Request) -> Response {
    if crate::notes::is_note(&request) {
        return crate::notes::serve(registry, None, window, request);
    }
    crate::database::save::button(|| crate::ledger::dispatch(registry, None, request))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn answer(
    frame: Frame,
    registry: &Arc<Reg>,
    stopping: &AtomicBool, // ticket 39
    watches: &mut BTreeMap<String, (u64, bool, Pace)>,
    home: &Path,
    window: Option<&layout::Window>,
    layout_stamp: &mut layout::Stamp,
    device: &crate::queue::view::Device,
) -> serde_json::Value {
    let response: Response = crate::database::save::button(|| {
        if frame.layout_focus {
            window.ok_or("not allowed from the browser")?.focus();
            return Ok(Reply::Ack);
        }
        if let Some(value) = frame.layout_save {
            // The saving window already shows this layout: no event back to it for its own write.
            return layout::save(home, value).map(|stamp| {
                *layout_stamp = stamp;
                Reply::Ack
            });
        }
        if let Some(seq) = frame.layout_done {
            layout::done(home, seq, frame.error.map_or(Ok(frame.text), Err));
            return Ok(Reply::Ack);
        }
        if let Some(id) = frame.watch {
            if !watches.contains_key(&id) && watches.len() >= MAX_WATCHES {
                return Err("too many watched sessions".into());
            }
            // Only live sessions can be watched; the probe read also rejects a cursor past the end.
            registry
                .lock()
                .map_err(|_| "session registry unavailable")?
                .output(&id, frame.after)?;
            // v1a-53: a (re)watch counts from its replay frame, as the window's acks do.
            watches.insert(id, (frame.after, true, Pace::default()));
            return Ok(Reply::Ack);
        }
        if let Some(id) = frame.unwatch {
            watches.remove(&id);
            return Ok(Reply::Ack);
        }
        // The window is the owner, so its "Start anyway" passes a memory hold; a paired page never sends it
        // (`access::access_row`).
        let (request, old) = (frame.request.ok_or("frame has no request")?, frame.replaces);
        let (request, anyway) = crate::pressure::unwrap_anyway(request, true)?;
        match request {
            // The window is a client like the CLI, minus hook intake and core shutdown (ticket 09 owns
            // quit through its own confirmation).
            Request::Session(SessionReq::Hook { .. })
            | Request::Stop
            | Request::ExitIfIdle { .. } => Err("not allowed from the window".into()),
            // This connection's own projection: a paired browser never reads the Mac's.
            Request::Session(
                SessionReq::List | SessionReq::Snapshot | SessionReq::AgentList { mine: false },
            ) => registry
                .lock()
                .map_err(|_| "session registry unavailable")?
                .snapshot(device),
            // v1b-02
            Request::Chat(req @ ChatReq::ChatPage { .. }) => read_chat_req(registry, req),
            // v2-3a
            Request::Chat(ChatReq::HandoffPreview {
                id,
                through,
                last_five,
            }) => read_handoff(registry, &id, through.as_deref(), last_five),
            // v2-3b
            Request::Chat(send @ ChatReq::HandoffSend { .. }) => {
                crate::sessions::handoff_send(registry, Some(stopping), &send)
            }
            // V2-4b: the setup requests (the list and the check also run off the frame loop, above).
            request @ (Request::AcpAgents
            | Request::AcpAgentCheck { .. }
            | Request::AcpAgentAdd { .. }
            | Request::AcpAgentLogin { .. }) => {
                crate::acp::setup(home, registry, Some(stopping), request)
            }
            // Ticket 358 (sign-in and sign-out run as jobs, above)
            request @ (Request::AcpAgentSignInState { .. }
            | Request::AcpAgentSignInCancel { .. }) => {
                crate::acp::setup(home, registry, Some(stopping), request)
            }
            // Ticket 358
            Request::Approval(ApprovalReq::AgentCommandCheck {
                agent,
                path,
                args,
                env,
            }) => crate::approval::command_check(home, agent, path, args, env)
                .map(|check| Reply::CommandCheck { check }),
            // Ticket 276: the window's extensions requests (the browser role refuses them via `access::access_row`).
            request @ (Request::ExtensionsList
            | Request::ExtensionsMcpAdd { .. }
            | Request::ExtensionsMcpRemove { .. }
            | Request::ExtensionsItemFiles { .. }
            | Request::ExtensionsItemRead { .. }
            | Request::ExtensionsItemSave { .. }
            | Request::ExtensionsSkillNew { .. }
            | Request::ExtensionsItemRemove { .. }) => crate::extensions::owner(home, request),
            // v2-8b
            Request::PrChip { id } => read_pr_chip(registry, &id),
            // V2-CF4
            Request::Chat(ChatReq::Subagents { id, open }) => {
                read_subagents(registry, &id, open.as_deref())
            }
            // Q9 en-b-J6-2: an added folder is checked on disk off the registry lock.
            Request::Tree(TreeReq::TreeEdit { edit }) => {
                let edit = crate::tree::check_edit(edit)?;
                registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?
                    .handle(Request::Tree(TreeReq::TreeEdit { edit }))
            }
            // Ticket 1040: the folder stats and a Locate's folder check run off the registry lock too.
            Request::ProjectFolders => crate::sessions::locate::folders(registry),
            Request::ProjectLocate { from, to } => {
                crate::sessions::locate::serve(registry, &from, &to)
            }
            // Q9 en-b-J7-2: a Codex switch's hook check is read off the registry lock.
            request @ Request::Session(SessionReq::SwitchModel { .. }) => {
                crate::sessions::switch_model(registry, request)
            }
            // v2-8c
            request @ (Request::PrLive { .. }
            | Request::PrLiveSet { .. }
            | Request::PrWatch { .. }
            | Request::PrFront { .. }) => crate::pr_live::answer(registry, request),
            Request::Chat(ChatReq::SessionContext { id, refresh }) => {
                crate::session_context::reply(home, registry, &id, refresh)
            }
            Request::Machine(req) => answer_machine(registry, home, req),
            usage @ Request::AccountUsage { .. } => crate::usage::reply_to(home, &usage),
            Request::UsageDetail {
                days,
                account,
                sessions,
            } => {
                crate::usage::detail_reply(home, days, crate::usage::Filter::new(account, sessions))
            }
            request @ (Request::CodexResetRead { .. }
            | Request::CodexResetUse { .. }
            | Request::CodexResetLog) => crate::codex_reset::owner(home, request), // needs 225
            // ticket-98: reached by the CLI/owner socket; the window's frame loop runs it as a job (ticket 113).
            Request::UserCommands { kind } => crate::user_commands::reply(kind),
            Request::FirstRun => crate::firstrun::reply(),
            // v2-5b: launch preparation runs off the registry lock.
            Request::ProblemFix { id, fix } => {
                crate::sessions::problem_fix(registry, None, &id, fix)
            }
            // v2-2a: the login start runs off the registry lock (the list runs off the frame loop, above).
            request @ (Request::AccountList
            | Request::AccountCheck { .. }
            | Request::AccountAdd { .. }
            | Request::AccountRename { .. }
            | Request::AccountRemove { .. }) => {
                crate::accounts::handle(home, registry, None, request)
            }
            Request::Session(SessionReq::Start {
                session,
                folder,
                env,
                receipt: _, // ticket 573: the window never retries a start
            }) => {
                // Held as the socket's start, at critical only; the window's "Start anyway" passes it.
                let who = crate::pressure::Who::Window;
                if !anyway {
                    crate::plugins::check_start(home, crate::plugins::Asker::Owner, &session)?;
                }
                crate::pressure::check_start(&session, who, anyway, "window start")?;
                window_start(registry, &session, folder, env, None, Tab, old)
            }
            // The owner's held click waits and starts by itself; the status bar lists it with Start anyway and Cancel.
            Request::Session(SessionReq::StartOrWait { start }) => {
                let Request::Session(SessionReq::Start {
                    session,
                    folder,
                    env,
                    ..
                }) = *start
                else {
                    return Err("start_or_wait carries a start only".into());
                };
                let who = crate::pressure::Who::Window;
                crate::plugins::check_start(home, crate::plugins::Asker::Owner, &session)?;
                if let Err(held) =
                    crate::pressure::check_start(&session, who, false, "window start")
                {
                    let agent = crate::pressure::kind_name(session.kind).to_string();
                    let project = crate::pressure::place_name(&session.project);
                    // shortcut: no key, so two clicks are two entries, as two clicks are two sessions when memory is free.
                    let key = format!("window:{}", crate::queue::now_ms());
                    let go: crate::pressure::Go = Box::new(move |registry, _, done| match done {
                        crate::pressure::Done::Released | crate::pressure::Done::Anyway => {
                            match window_start(registry, &session, folder, env, None, Tab, old)? {
                                Reply::Started { session, .. } => Ok(session.id),
                                _ => Err("the core started nothing".into()),
                            }
                        }
                        _ => Err(String::new()),
                    });
                    let from = crate::pressure::from(who);
                    crate::pressure::hold(
                        key,
                        agent,
                        project,
                        crate::pressure::Asker::Owner,
                        from,
                        go,
                    );
                    return Ok(Reply::MemoryWaiting { text: held });
                }
                window_start(registry, &session, folder, env, None, Tab, old)
            }
            Request::Session(SessionReq::MemoryWaitGo { id }) => {
                crate::pressure::answer(registry, stopping, &id, true)
            }
            Request::Session(SessionReq::MemoryWaitCancel { id }) => {
                crate::pressure::answer(registry, stopping, &id, false)
            }
            // The window is the owner: a trigger card's "Turn this trigger off", and the list.
            Request::Trigger { action } => {
                crate::schedule::triggers::handle(registry, stopping, home, action)
            }
            Request::Session(SessionReq::MemoryWaitList) => Ok(Reply::MemoryWait {
                entries: crate::pressure::shown()
                    .iter()
                    .filter_map(|e| serde_json::to_value(e).ok())
                    .collect(),
            }),
            // Ticket 396: as the owner socket's answer, it waits for a resize redraw off the registry lock.
            request @ Request::Approval(ApprovalReq::Answer { .. }) => {
                // `window` is this Mac's own window; a paired browser has none.
                crate::server::hands::answer_page(registry, stopping, window.is_some(), request)
            }
            // v1b-20: the window holds the owner token; the act locks the registry itself.
            request @ Request::Widget(WidgetReq::WidgetAct { .. }) => {
                crate::widgets::act::handle(home, registry, None, request)
            }
            request @ (Request::BotTemplates
            | Request::BotTemplateInstall { .. }
            | Request::BotExport { .. }) => {
                crate::templates::dispatch::dispatch_off_lock(registry, None, request)
            }
            request => {
                let sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
                // v1b-19: the window holds the owner token; runs happen after the lock is released.
                if crate::widgets::routed(&request) {
                    return crate::widgets::handle(home, sessions, request);
                }
                let (mut sessions, request) =
                    match Sessions::run_off_lock_io(sessions, home, request) {
                        Ok(reply) => return reply,
                        Err(pair) => pair,
                    };
                // Ticket 1013 F6: the window's own Close keeps the done tab; the owner socket's is a command's.
                if let Request::Session(SessionReq::Close { id }) = &request {
                    return close_off_lock(sessions, home, id, true, || registry.lock().ok());
                }
                // The owner's decision: a folder named in a message the owner typed in this window's composer is the
                // Assistant's for the conversation (the app's window only: not the paired browser, a socket, a
                // schedule, a seat, or text the window makes itself such as a pull request's "Fix with agent").
                if window.is_some() {
                    match &request {
                        Request::Session(SessionReq::FolderOffer { id, text }) => {
                            return Ok(Reply::FolderOffered {
                                folders: sessions.grant_named_folders(id, text),
                            });
                        }
                        Request::Session(SessionReq::FolderRemove { id, folder }) => {
                            return sessions.remove_folder(id, folder);
                        }
                        _ => {}
                    }
                }
                board_write(registry, home, sessions, request)
            }
        }
    });
    super::refusal::reply_frame(frame.id, &response)
}

/// The window's start past its memory check: as the owner socket's.
/// The window's Start of `session` with no "Start anyway", for a start the core makes on the user's behalf (a
/// coordinator's turnover): a plugin's check, the memory hold (`pressure::HELD_WINDOW`), then the window's own start.
/// `ran_mode`: the permission mode the session it replaces (`old`) ran with, so the new one starts in exactly that
/// mode, or in the lower one that the lead of `old` allows now.
pub(crate) fn start_like_window(
    registry: &Mutex<Sessions>,
    home: &Path,
    session: &crate::api::StartSession,
    ran_mode: Option<String>,
    old: &str,
    admission: Admission<'_>,
) -> Response {
    crate::plugins::check_start(home, crate::plugins::Asker::Owner, session)?;
    crate::pressure::check_start(session, crate::pressure::Who::Window, false, "window start")?;
    window_start(
        registry,
        session,
        None,
        Default::default(),
        Some((old, ran_mode)), // it coordinates its place
        admission,
        None,
    )
}

/// `beside`: a session that runs on, and its mode. `old`: the one that the user starts again, and whether it had ended.
fn window_start(
    registry: &Mutex<Sessions>,
    session: &crate::api::StartSession,
    folder: Option<std::path::PathBuf>,
    env: std::collections::BTreeMap<String, String>,
    beside: Option<(&str, Option<String>)>,
    admission: Admission<'_>,
    old: Option<(String, bool)>,
) -> Response {
    let own = beside.is_none() && old.is_none();
    let (beside, ran_mode) = beside.unzip();
    let launch = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let launch = sessions.launch(session.clone());
        match beside {
            Some(old) => launch.with_choice_of(&sessions, old)?,
            None => launch,
        }
    };
    let mut launch = launch
        .with_ran_mode(ran_mode.flatten())
        .managed(beside.is_some())
        .owner_start() // ticket 362: the window is the owner
        .pressed(beside.is_none())
        .with_folder(folder.clone())
        .with_env(env)?;
    if let Some((old, ended)) = old.filter(|(old, _)| !old.is_empty()) {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        launch.again(&sessions, &old, ended);
    }
    // v2-5b: a missing agent still opens a tab, with its card.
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
        if let Some(old) = beside {
            launch.limit.beside = true;
            launch.limit.after = Some(old.into());
            launch.follow(&sessions, old);
        }
        launch.start_as(&mut sessions, None, admission)
    };
    // F15: as the owner socket's Start, the refusal is named off the lock.
    let result = result.map_err(|e| {
        crate::sessions::refused_start(crate::sessions::probe_folder, session.kind, &launch.cwd, e)
    });
    if result.is_ok() {
        launch.committed = true;
    }
    // V2-4b: as the owner socket's Start: a failed ACP agent leaves a row with its card.
    if let Err(e) = &result
        && session.kind == crate::api::AgentKind::Acp
    {
        return registry
            .lock()
            .map_err(|_| "session registry unavailable")?
            .start_failed_at(session, folder.as_deref(), own, e.clone());
    }
    result.map(|session| Reply::Started {
        session,
        placed: None,
    })
}

/// The requests the frame loop hands to a job: a plugin request (the catalogue and an install fetch,
/// `plugins_online.rs`), the PR view's `gh` runs, and bot portrait operations (sanitization and I/O).
pub(super) fn off_loop(request: &Request) -> bool {
    matches!(
        request,
        Request::Plugin { .. }
            | Request::PrView { .. }
            | Request::PrList { .. }
            | Request::PrMerge { .. }
            | Request::PrBranch { .. }
            | Request::BotFaceSet { .. }
            | Request::BotFaceUpload { .. }
            | Request::BotFaceGet { .. }
            | Request::BotFaceClear { .. }
    ) || crate::sessions::library::is_model_scout(request)
}
pub(super) fn job(
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
    request: Request,
) -> impl FnOnce() -> Response + Send + 'static {
    let (registry, home) = (registry.clone(), home.to_path_buf());
    move || {
        if crate::sessions::library::is_model_scout(&request) {
            return crate::sessions::library::run_model_scout_off_lock(&home, request);
        }
        match request {
            Request::Plugin { .. } => {
                let sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
                crate::plugins::handle(&home, sessions, request)
            }
            Request::BotFaceSet { .. }
            | Request::BotFaceUpload { .. }
            | Request::BotFaceGet { .. }
            | Request::BotFaceClear { .. } => crate::team::face::handle_request(&home, request),
            _ => crate::pr::answer(&registry, request),
        }
    }
}
fn read_chat_req(registry: &Reg, req: ChatReq) -> Response {
    match req {
        ChatReq::ChatPage {
            id,
            before,
            after,
            generation,
        } => read_chat(registry, &id, before, after, generation),
        _ => unreachable!(),
    }
}
