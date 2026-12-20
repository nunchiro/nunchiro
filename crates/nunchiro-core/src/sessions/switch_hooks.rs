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
    {
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        if let Some(reply) = super::next_switch::try_queue_or_cancel(&mut sessions, &request) {
            return reply;
        }
    }
    switch_model_checked(registry, request, |_| Ok(()))
}

struct CodexSwitchSnap {
    cwd: PathBuf,
    project: PathBuf,
    config: Option<PathBuf>,
    settings: Settings,
    home: PathBuf,
    home_lock: bool,
    daily: Option<crate::sandbox::DailyLock>,
    id: String,
    folders: Vec<PathBuf>,
    no_mcp: bool,
    codex_home: Option<PathBuf>,
    scoped: bool,
    vaulted: bool,
    artifacts: Option<String>,
    effective_bot: Option<String>,
    parent_grants: Option<crate::api::EffectiveGrants>,
}

struct SwitchCodexHome {
    isolated: Option<PathBuf>,
    trash: Option<(PathBuf, String)>,
}

fn snapshot_codex_switch(sessions: &Sessions, id: &str) -> Option<CodexSwitchSnap> {
    sessions
        .entries
        .get(id)
        .filter(|e| e.meta.kind == AgentKind::Codex)
        .map(|e| CodexSwitchSnap {
            cwd: e.meta.cwd.clone(),
            project: e.meta.project.clone(),
            config: e.meta.config_dir.clone(),
            settings: sessions.settings.clone(),
            home: sessions.home.clone(),
            home_lock: e.meta.home_lock,
            daily: e.daily_sandbox.clone(),
            id: e.meta.id.clone(),
            folders: e.meta.folders.clone(),
            no_mcp: e.meta.no_mcp,
            codex_home: e.meta.codex_home.clone(),
            scoped: e.meta.skill_seat.is_some(),
            vaulted: super::start::lineage_vaulted(sessions, id),
            artifacts: e.meta.artifacts.clone(),
            effective_bot: e
                .meta
                .teammate
                .clone()
                .or_else(|| e.meta.grants_bot.clone())
                .or_else(|| super::start::lineage_bot_id(sessions, id)),
            parent_grants: super::start::inherited_grants_cap(sessions, &e.meta),
        })
}

fn prepare_switch_codex_home(
    snap: &mut CodexSwitchSnap,
    locked: bool,
) -> Result<SwitchCodexHome, String> {
    if let Some(spec) = snap.daily.as_mut().filter(|spec| spec.codex_home.is_some()) {
        let key = (spec.codex_home.as_deref())
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let source = super::launch::codex_source_home_for(snap.config.as_deref());
        crate::codex_reset::refresh_before_copy(source.as_deref(), snap.config.is_some())?;
        // A scoped seat owns its live skills until finish_restart stops it.
        if !snap.scoped {
            // Locked Home Codex seat ALWAYS strips owner `[mcp_servers]`.
            let made = crate::sandbox::daily::prepare_seat_codex_home_with_mcp(
                &snap.home,
                &key,
                source.as_deref(),
                true,
            );
            crate::sandbox::daily::empty_seat_trash(&snap.home, &key);
            made.map_err(super::launch::home_refusal)?;
        }
        spec.granted_folders = super::launch::load_granted_folders(
            &snap.home,
            std::slice::from_ref(&snap.id),
            &snap.folders,
        );
        let again = (snap.config.as_deref())
            .map(|folder| {
                crate::accounts::folder_again(&snap.home, crate::accounts::Agent::Codex, folder)
            })
            .transpose();
        spec.account_dir = again.ok().flatten().map(|(folder, _)| folder);
        return Ok(SwitchCodexHome {
            isolated: None,
            trash: Some((snap.home.clone(), key)),
        });
    }
    if snap.scoped {
        let source = super::launch::codex_source_home_for(snap.config.as_deref());
        crate::codex_reset::refresh_before_copy(source.as_deref(), snap.config.is_some())?;
        // The live seat owns this directory until finish_restart stops it.
        return Ok(SwitchCodexHome {
            isolated: snap.codex_home.clone(),
            trash: None,
        });
    }
    if locked {
        return Ok(SwitchCodexHome {
            isolated: None,
            trash: None,
        });
    }
    let isolated = super::launch::codex_restart_needs_isolation(
        &snap.home,
        &snap.settings,
        &snap.project,
        snap.no_mcp,
        snap.effective_bot.as_deref(),
        snap.parent_grants.as_ref(),
    )?;
    if !isolated && snap.codex_home.is_none() {
        return Ok(SwitchCodexHome {
            isolated: None,
            trash: None,
        });
    }
    let key = snap
        .codex_home
        .as_deref()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .map(String::from)
        .unwrap_or_else(|| snap.artifacts.clone().unwrap_or_else(|| snap.id.clone()));
    let source = super::launch::codex_source_home_for(snap.config.as_deref());
    crate::codex_reset::refresh_before_copy(source.as_deref(), snap.config.is_some())?;
    let made_home = crate::sandbox::daily::prepare_seat_codex_home_with_mcp(
        &snap.home,
        &key,
        source.as_deref(),
        isolated,
    )?;
    crate::sandbox::daily::empty_seat_trash(&snap.home, &key);
    Ok(SwitchCodexHome {
        isolated: Some(made_home),
        trash: Some((snap.home.clone(), key)),
    })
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
        Request::Session(crate::api::SessionReq::SwitchModel { id, .. }) => {
            let sessions = lock()?;
            snapshot_codex_switch(&sessions, id)
        }
        _ => None,
    };
    let mut read = None;
    let mut seat_trash = None;
    if let Some(mut snap) = row {
        // The switch's resume rule: the folder it ran in, else the project's.
        let cwd = if snap.cwd.is_dir() {
            snap.cwd.clone()
        } else {
            snap.project.clone()
        };
        let locked = snap.home_lock || crate::home_lock::in_home(&snap.home, &cwd);
        if locked {
            crate::sandbox::daily::require_daily_seatbelt().map_err(super::launch::home_refusal)?;
        }
        let prep = prepare_switch_codex_home(&mut snap, locked)?;
        seat_trash = prep.trash;
        let seat = snap
            .daily
            .as_ref()
            .and_then(|spec| spec.codex_home.as_deref())
            .or(prep.isolated.as_deref());
        let clear = codex_hooks_exclusive(&cwd, &snap.project, snap.config.as_deref(), seat);
        // What cannot be read here (an account or a command gone) is `restart_resumed`'s to refuse, in its own words.
        let agent = crate::accounts::Agent::Codex;
        let account = (snap.config.as_deref())
            .map(|folder| crate::accounts::folder_again(&snap.home, agent, folder))
            .transpose();
        let command = crate::approval::check_command(&snap.home, AgentKind::Codex);
        if let (Ok(account), Ok(command)) = (account, command) {
            let program = agent_program("codex", command.as_ref());
            let account = account.map(|(folder, _)| (crate::accounts::variable(agent), folder));
            let (kind, env) = (AgentKind::Codex, BTreeMap::new());
            let mut cmd = seat_command(
                &snap.settings,
                &snap.home,
                &program,
                kind,
                locked,
                false,
                account.as_ref(),
                &env,
                &cwd,
            );
            set_seat_codex_home_opt(&mut cmd, snap.daily.as_ref(), prep.isolated.as_deref());
            let ask = codex_ask(
                &cmd,
                &program,
                &cwd,
                locked,
                snap.vaulted,
                snap.daily.as_ref().map(|s| (s, snap.home.as_path())),
            )?;
            ask.runs_hook()?;
            read = Some(((cwd, snap.project, snap.config, locked), clear, ask));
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

#[test]
fn scoped_worker_refused_switch() {
    let (home, _, task) = super::launch_plan::tests::fixture("switch-skills");
    let mut s = Sessions::open(&home).unwrap();
    let row = super::launch_plan::tests::worker_row(&task, "editor");
    s.entries
        .insert("worker".into(), super::persist::loaded_entry(&home, row));
    let mut snap = snapshot_codex_switch(&s, "worker").unwrap();
    let source = home.join("empty");
    std::fs::create_dir(&source).unwrap();
    snap.config = Some(source.clone());
    let dir =
        crate::sandbox::daily::prepare_seat_codex_home(&home, "worker", Some(&source)).unwrap();
    let skills = dir.join("skills");
    std::fs::create_dir_all(&skills).unwrap();
    std::fs::write(skills.join("active"), "keep").unwrap();
    let prep = prepare_switch_codex_home(&mut snap, false).unwrap();
    assert_eq!(prep.isolated, Some(dir));
    assert!(skills.join("active").exists());
}

#[test]
fn scoped_switch_refreshes_daily_grants_before_stop() {
    use crate::accounts::{self, Agent, SignedIn};
    use crate::sandbox::daily::{DailyLock, prepare_seat_codex_home};
    let (home, _, task) = super::launch_plan::tests::fixture("daily-switch");
    let mut s = Sessions::open(&home).unwrap();
    let mut row = super::launch_plan::tests::worker_row(&task, "editor");
    let (id, source) = accounts::fresh(&home, Agent::Codex, "Test", 0).unwrap();
    accounts::enroll(&home, Agent::Codex, &id, "Test", SignedIn::Yes).unwrap();
    row.config_dir = Some(source.clone());
    row.home_lock = true;
    row.folders.push(task.place.clone());
    let dir = prepare_seat_codex_home(&home, "worker", Some(&source)).unwrap();
    let skills = dir.join("skills");
    std::fs::create_dir_all(&skills).unwrap();
    std::fs::write(skills.join("active"), "keep").unwrap();
    s.entries
        .insert(row.id.clone(), super::persist::loaded_entry(&home, row));
    let mut snap = snapshot_codex_switch(&s, "worker").unwrap();
    let mut spec = DailyLock::for_home(&home, AgentKind::Codex, None, None, vec![]);
    spec.codex_home = Some(dir);
    snap.daily = Some(spec);
    let prep = prepare_switch_codex_home(&mut snap, true).unwrap();
    let spec = snap.daily.unwrap();
    assert!(skills.join("active").exists());
    assert_eq!(spec.granted_folders, [task.place]);
    assert_eq!(spec.account_dir, Some(source));
    assert_eq!(prep.trash, Some((home, "worker".into())));
}
