//! Q9 en-b-J7-2: a Codex model switch's hook check (`codex_hooks_exclusive`: stats in every ancestor folder) is read
//! off the registry lock, as a plain Codex start's is in `Launch::prepare`: a hung mount must not hold the lock.
use super::*;

/// The folders and Home-lock state the check read: the start folder (the row's cwd, else its project),
/// the project, the account folder, and whether the restart runs under the Home lock.
pub(super) type Key = (PathBuf, PathBuf, Option<PathBuf>, bool);

/// The owner's `SwitchModel` (socket and HTTP): a Codex row's check first, then `handle` under the lock, which uses the
/// answer only when the restart starts in exactly those folders (otherwise `spawn` reads it again, as before).
/// Ticket 1150 round 2: the restart's Codex is asked here too, off the lock, whether it runs the outward hook, as the
/// command the restart will start (`restart_resumed`'s account, approved command and folder, read the same way). A no
/// or no answer refuses the switch before the running agent is touched; `spawn` starts only the Codex that said yes.
pub(crate) fn switch_model(registry: &std::sync::Mutex<Sessions>, request: Request) -> Response {
    switch_model_checked(registry, request, |_| Ok(()))
}

/// Runs `switch_model` with an extra under-lock TOCTOU check immediately before `sessions.handle` (used by
/// `failover.rs` `ModelOnly` to re-verify caller authority, liveness, and task custody under lock #3).
pub(crate) fn switch_model_checked(
    registry: &std::sync::Mutex<Sessions>,
    request: Request,
    check: impl FnOnce(&mut Sessions) -> Result<(), String>,
) -> Response {
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    let row = match &request {
        Request::SwitchModel { id, .. } => {
            let sessions = lock()?;
            (sessions.entries.get(id))
                .filter(|e| e.meta.kind == AgentKind::Codex)
                .map(|e| {
                    (
                        e.meta.cwd.clone(),
                        e.meta.project.clone(),
                        e.meta.config_dir.clone(),
                        sessions.settings.clone(),
                        sessions.home.clone(),
                        e.meta.home_lock,
                        e.daily_sandbox.clone(),
                        e.meta.id.clone(),
                        e.meta.folders.clone(),
                    )
                })
        }
        _ => None,
    };
    let mut read = None;
    let mut seat_trash = None;
    if let Some((cwd, project, config, settings, home, home_lock, mut daily, id, folders)) = row {
        // The switch's resume rule: the folder it ran in, else the project's.
        let cwd = if cwd.is_dir() { cwd } else { project.clone() };
        let locked = home_lock || crate::home_lock::in_home(&home, &cwd);
        if locked {
            crate::sandbox::daily::require_daily_seatbelt().map_err(super::launch::home_refusal)?;
        }
        // A confined seat's own Codex home is refreshed before its Codex is asked or restarted: the account's sign-in
        // and config again, and nothing the seat planted (`prepare_seat_codex_home`). The spec is the one the restart
        // uses (`restart_resumed`: grants read again, the account folder named again).
        if let Some(spec) = daily.as_mut().filter(|spec| spec.codex_home.is_some()) {
            let key = (spec.codex_home.as_deref())
                .and_then(Path::file_name)
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            let source = crate::accounts::config_home(AgentKind::Codex, config.as_deref());
            let made =
                crate::sandbox::daily::prepare_seat_codex_home(&home, &key, source.as_deref());
            crate::sandbox::daily::empty_seat_trash(&home, &key);
            made.map_err(super::launch::home_refusal)?;
            seat_trash = Some((home.clone(), key));
            spec.granted_folders = super::launch::load_granted_folders(&home, &[id], &folders);
            let again = (config.as_deref())
                .map(|folder| {
                    crate::accounts::folder_again(&home, crate::accounts::Agent::Codex, folder)
                })
                .transpose();
            spec.account_dir = again.ok().flatten().map(|(folder, _)| folder);
        }
        let seat = daily.as_ref().and_then(|spec| spec.codex_home.as_deref());
        let clear = codex_hooks_exclusive(&cwd, &project, config.as_deref(), seat);
        // What cannot be read here (an account or a command gone) is `restart_resumed`'s to refuse, in its own words.
        let agent = crate::accounts::Agent::Codex;
        let account = (config.as_deref())
            .map(|folder| crate::accounts::folder_again(&home, agent, folder))
            .transpose();
        let command = crate::approval::check_command(&home, AgentKind::Codex);
        if let (Ok(account), Ok(command)) = (account, command) {
            let program = agent_program("codex", command.as_ref());
            let account = account.map(|(folder, _)| (crate::accounts::variable(agent), folder));
            let (kind, env) = (AgentKind::Codex, BTreeMap::new());
            let mut cmd = seat_command(
                &settings,
                &home,
                &program,
                kind,
                locked,
                false,
                account.as_ref(),
                &env,
                &cwd,
            );
            set_seat_codex_home(&mut cmd, daily.as_ref());
            let ask = codex_ask(
                &cmd,
                &program,
                &cwd,
                locked,
                daily.as_ref().map(|s| (s, home.as_path())),
            )?;
            ask.runs_hook()?;
            read = Some(((cwd, project, config, locked), clear, ask));
        }
    }
    let mut sessions = lock()?;
    check(&mut sessions)?;
    sessions.switch_hooks = read;
    let reply = sessions.handle(request);
    sessions.switch_hooks = None;
    drop(sessions);
    // The restart refreshed the seat home again under the lock (`finish_restart`), only moving what the seat planted.
    if let Some((home, key)) = seat_trash {
        crate::sandbox::daily::empty_seat_trash(&home, &key);
    }
    reply
}
