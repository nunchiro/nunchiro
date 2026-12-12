//! Link lifecycle, fail-closed write order for `Read only` transitions, `Updating access`
//! transition lock, folder tombstones, and session policy proposals (`Needs you` cards).
//! Lives in L3 (`sessions/`) with free functions (no `impl Sessions`) so L2 `machines` gains
//! zero upward edges and `Sessions` method count does not grow.
use super::Sessions;
use crate::{
    api::{Reply, Response},
    grants::Caller,
    machines::{
        ChannelState, Config, discovery, health, known, meta,
        policy::{
            self, Action, FolderNote, FolderSource, LinkAccess, LinkView, PolicyPatch,
            ReadOnlyLink, WhenAction,
        },
        read_only, share, valid_alias,
    },
    queue::{OwnerAsk, now_ms},
    store,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::MutexGuard,
    time::{Duration, Instant},
};

const UPDATE_ACCESS_WAIT: Duration = Duration::from_secs(5);

fn link_state(sessions: &Sessions, alias: &str) -> String {
    if sessions.remote.updating_access.contains(alias) {
        return "updating_access".into();
    }
    match sessions.remote.channels.get(alias) {
        Some(c) if c.state == ChannelState::Up => {
            if sessions.remote_active_workers(alias).unwrap_or(0) > 0 {
                "in_use".into()
            } else {
                "standby".into()
            }
        }
        Some(c) if c.state == ChannelState::VersionMismatch => "update_needed".into(),
        Some(_) => "offline".into(),
        None => "standby".into(),
    }
}

/// Read-only view of all outgoing links from this core (writable and `Read only`).
pub(crate) fn link_views(
    sessions: &Sessions,
    home: &Path,
) -> Result<(String, Vec<LinkView>), String> {
    let from = health::machine_id(home);
    let v2 = policy::load_v2_or_default(home);
    let writable = sessions.remote_aliases(known(home)?);
    let mut views = Vec::new();
    for alias in writable {
        if v2.is_read_only(&alias) {
            continue;
        }
        let cfg = sessions.machine_config(&alias);
        let to = sessions
            .remote
            .health
            .get(&alias)
            .map(|h| h.machine.id.clone())
            .unwrap_or_else(|| alias.clone());
        views.push(LinkView {
            from: from.clone(),
            to,
            alias: Some(alias.clone()),
            access: LinkAccess::from(cfg.access),
            transport: "ssh".into(),
            state: link_state(sessions, &alias),
            editable: true,
        });
    }
    for (alias, entry) in &v2.machines {
        let Some(ro) = &entry.read_only else {
            continue;
        };
        let to = sessions
            .remote
            .health
            .get(alias)
            .map(|h| h.machine.id.clone())
            .unwrap_or_else(|| alias.clone());
        views.push(LinkView {
            from: from.clone(),
            to,
            alias: Some(alias.clone()),
            access: LinkAccess::ReadOnly,
            transport: ro.transport.clone(),
            state: link_state(sessions, alias),
            editable: true,
        });
    }
    Ok((from, views))
}

fn acquire_updating<'a>(
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    alias: &str,
) -> Result<(), String> {
    {
        let mut s = lock()?;
        if !s.remote.updating_access.insert(alias.to_string()) {
            return Err(format!("machine {alias} is already updating access"));
        }
    }
    let deadline = Instant::now() + UPDATE_ACCESS_WAIT;
    loop {
        let busy = {
            let s = lock()?;
            let muts = s
                .remote
                .in_flight_mutations
                .get(alias)
                .copied()
                .unwrap_or(0);
            let starts = s.remote.starting.get(alias).copied().unwrap_or(0);
            muts + starts > 0
        };
        if !busy {
            return Ok(());
        }
        if Instant::now() >= deadline {
            if let Ok(mut s) = lock() {
                s.remote.updating_access.remove(alias);
            }
            return Err(format!(
                "in-flight requests on {alias} are still running; retry updating access"
            ));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn release_updating<'a>(lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>, alias: &str) {
    if let Ok(mut s) = lock() {
        s.remote.updating_access.remove(alias);
    }
}

fn read_settings_machines(
    home: &Path,
) -> Result<(PathBuf, serde_json::Value, BTreeMap<String, Config>), String> {
    let path = home.join("settings.json");
    let file = match store::read_settings(&path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("invalid settings: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(e.to_string()),
    };
    let machines = match file.get("machines") {
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|e| format!("invalid machines settings: {e}"))?,
        None => BTreeMap::new(),
    };
    Ok((path, file, machines))
}

fn write_settings_machines(
    path: &Path,
    mut file: serde_json::Value,
    machines: &BTreeMap<String, Config>,
) -> Result<(), String> {
    file["machines"] = serde_json::to_value(machines).map_err(|e| e.to_string())?;
    store::write_capped(
        path,
        &serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?,
        store::SETTINGS_READ_MAX,
    )
}

/// Remove `alias` from both v1 granting stores (`machines.json` and `settings.json`).
fn remove_from_v1_stores(
    sessions: &mut Sessions,
    home: &Path,
    alias: &str,
) -> Result<Option<Config>, String> {
    let mut known_list = known(home)?;
    let (settings_path, settings_file, mut machines) = read_settings_machines(home)?;
    let prior = machines.remove(alias);
    let remembered_path = home.join("machines.json");
    let prev_known = match store::read_regular(&remembered_path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    if known_list.iter().any(|a| a == alias) {
        known_list.retain(|a| a != alias);
        store::write_capped(
            &remembered_path,
            &serde_json::to_vec(&serde_json::json!({"version": 1, "machines": known_list}))
                .map_err(|e| e.to_string())?,
            store::READ_MAX,
        )?;
    }
    if prior.is_some()
        && let Err(e) = write_settings_machines(&settings_path, settings_file, &machines)
    {
        if let Some(prev) = prev_known {
            let _ = store::write_capped(&remembered_path, &prev, store::READ_MAX);
        }
        return Err(e);
    }
    sessions.settings.machines = machines;
    Ok(prior)
}

#[allow(clippy::too_many_arguments)]
fn apply_link<'a>(
    home: &Path,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    from: Option<String>,
    to: String,
    access: LinkAccess,
    host: Option<String>,
    user: Option<String>,
    port: Option<u32>,
    transport: Option<String>,
    preview_folders: BTreeMap<PathBuf, Vec<PathBuf>>,
) -> Response {
    policy::check_local_origin(home, from.as_deref())?;
    valid_alias(&to)?;
    let transport = policy::validate_transport(transport)?;
    if let Some(h) = &host {
        discovery::validate(h, user.as_deref(), port)?;
    } else if user.is_some() || port.is_some() {
        discovery::validate(&to, user.as_deref(), port)?;
    }
    if access == LinkAccess::FullAccess {
        policy::check_allow_full_access(home)?;
    }
    acquire_updating(lock, &to)?;
    let result = apply_link_locked(
        home,
        lock,
        &to,
        access,
        host,
        user,
        port,
        transport,
        &preview_folders,
    );
    release_updating(lock, &to);
    result
}

#[allow(clippy::too_many_arguments)]
fn apply_link_locked<'a>(
    home: &Path,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    to: &str,
    access: LinkAccess,
    host: Option<String>,
    user: Option<String>,
    port: Option<u32>,
    transport: String,
    preview_folders: &BTreeMap<PathBuf, Vec<PathBuf>>,
) -> Response {
    let mut s = lock()?;
    if s.remote.forgetting.contains(to) {
        return Err("machine is being forgotten".into());
    }
    let mut v2 = policy::load_v2(home)?;
    let was_read_only = v2.is_read_only(to);
    let was_writable = !was_read_only && s.remote_aliases(known(home)?).iter().any(|a| a == to);
    let is_new_link = !was_read_only && !was_writable;

    match access.to_writable() {
        None => {
            // Narrowing or creating ReadOnly: remove from BOTH v1 granting stores FIRST (fail-closed).
            let prior = remove_from_v1_stores(&mut s, home, to)?;
            let prev_ro = v2.machines.get(to).and_then(|e| e.read_only.clone());
            let ro = ReadOnlyLink {
                host: host
                    .or_else(|| prior.as_ref().and_then(|c| c.host.clone()))
                    .or_else(|| prev_ro.as_ref().and_then(|r| r.host.clone())),
                user: user
                    .or_else(|| prior.as_ref().and_then(|c| c.user.clone()))
                    .or_else(|| prev_ro.as_ref().and_then(|r| r.user.clone())),
                port: port
                    .or_else(|| prior.as_ref().and_then(|c| c.port))
                    .or_else(|| prev_ro.as_ref().and_then(|r| r.port)),
                transport,
                linked_at_ms: prev_ro
                    .as_ref()
                    .and_then(|r| r.linked_at_ms)
                    .or_else(|| Some(now_ms())),
                extra: prev_ro.map(|r| r.extra).unwrap_or_default(),
            };
            let entry = v2.machines.entry(to.to_string()).or_default();
            entry.read_only = Some(ro);
            policy::save_v2(home, &v2)?;
            Ok(Reply::Ack)
        }
        Some(writable_access) => {
            // Widening or creating Writable: write v2 FIRST (clearing read_only), write v1 granting store LAST.
            let (settings_path, settings_file, mut machines) = read_settings_machines(home)?;
            let prev_ro = v2.machines.get(to).and_then(|e| e.read_only.clone());
            let old_cfg = machines.get(to).cloned().unwrap_or_default();
            let mut projects = old_cfg.projects.clone();
            let v2_backup = v2.clone();

            let entry = v2.machines.entry(to.to_string()).or_default();
            entry.read_only = None;
            policy::apply_link_time_preview(
                &mut v2,
                to,
                &mut projects,
                preview_folders,
                is_new_link,
                true,
                now_ms(),
            )?;
            policy::save_v2(home, &v2)?;

            let next_cfg = Config {
                projects,
                host: host
                    .or(old_cfg.host)
                    .or_else(|| prev_ro.as_ref().and_then(|r| r.host.clone())),
                user: user
                    .or(old_cfg.user)
                    .or_else(|| prev_ro.as_ref().and_then(|r| r.user.clone())),
                port: port
                    .or(old_cfg.port)
                    .or_else(|| prev_ro.as_ref().and_then(|r| r.port)),
                access: writable_access,
            };
            machines.insert(to.to_string(), next_cfg);
            if let Err(e) = write_settings_machines(&settings_path, settings_file, &machines) {
                let _ = policy::save_v2(home, &v2_backup);
                return Err(e);
            }
            s.settings.machines = machines;
            Ok(Reply::Ack)
        }
    }
}

fn apply_unlink<'a>(
    home: &Path,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    from: Option<String>,
    to: String,
) -> Response {
    policy::check_local_origin(home, from.as_deref())?;
    valid_alias(&to)?;
    acquire_updating(lock, &to)?;
    let res = apply_unlink_locked(home, lock, &to);
    release_updating(lock, &to);
    res
}

fn apply_unlink_locked<'a>(
    home: &Path,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    to: &str,
) -> Response {
    let mut s = lock()?;
    let v2 = policy::load_v2(home)?;
    let is_ro = v2.is_read_only(to);
    let is_writable = s.remote_aliases(known(home)?).iter().any(|a| a == to);
    if !is_ro && !is_writable {
        return Err("machine alias is not listed".into());
    }
    // Fail-closed: remove from both v1 granting stores FIRST, then v2.
    let _ = remove_from_v1_stores(&mut s, home, to)?;
    let pin = share::known_hosts(home, to);
    let _ = fs::remove_file(&pin);
    if let Some(cancel) = s.remote.cancel.get(to) {
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    s.remote.channels.remove(to);
    s.remote.cache.remove(to);
    s.remote.unseen_starts.remove(to);
    s.remote.answered.remove(to);
    s.remote.health.remove(to);
    s.remote.children.retain(|(m, _), _| m != to);
    if s.remote.routes.invalidate_machine(to)
        && let Err(e) = s.remote.routes.save(home)
    {
        eprintln!("remote routes invalidation not saved: {e}");
    }
    let cleared = crate::ledger::Ledger::open(home).clear_default_machine(to)?;
    meta::remove_machine(home, to, cleared, now_ms())?;
    Ok(Reply::Ack)
}

fn ensure_known_target(s: &Sessions, home: &Path, target: &meta::MetaTarget) -> Result<(), String> {
    if let meta::MetaTarget::Alias { alias } = target {
        valid_alias(alias)?;
        let v2 = policy::load_v2(home)?;
        let listed =
            v2.is_read_only(alias) || s.remote_aliases(known(home)?).iter().any(|a| a == alias);
        if !listed {
            return Err(format!("unknown machine {alias}"));
        }
    }
    Ok(())
}

fn apply_set(s: &Sessions, home: &Path, target: meta::MetaTarget, patch: PolicyPatch) -> Response {
    if patch.is_empty() {
        return Err("nothing to update".into());
    }
    ensure_known_target(s, home, &target)?;
    let mut v2 = policy::load_v2(home)?;
    let mut fleet = v2.fleet.clone();
    match &target {
        meta::MetaTarget::ThisMac => {
            policy::apply_policy_patch(&mut v2.this_machine, &mut fleet, &patch)?;
        }
        meta::MetaTarget::Alias { alias } => {
            let entry = v2.machines.entry(alias.clone()).or_default();
            policy::apply_policy_patch(&mut entry.policy, &mut fleet, &patch)?;
        }
    }
    v2.fleet = fleet;
    policy::save_v2(home, &v2)?;
    Ok(Reply::Ack)
}

fn apply_when(s: &Sessions, home: &Path, target: meta::MetaTarget, action: WhenAction) -> Response {
    ensure_known_target(s, home, &target)?;
    let mut v2 = policy::load_v2(home)?;
    let p = match &target {
        meta::MetaTarget::ThisMac => &mut v2.this_machine,
        meta::MetaTarget::Alias { alias } => {
            &mut v2.machines.entry(alias.clone()).or_default().policy
        }
    };
    match action {
        WhenAction::Add { rule } => {
            policy::validate_when_rule(&rule)?;
            let mut rows = p.effective_when_rows();
            if rows.len() >= policy::WHEN_RULES_MAX {
                return Err(format!(
                    "at most {} condition rules per machine",
                    policy::WHEN_RULES_MAX
                ));
            }
            rows.push(rule);
            p.when = Some(rows);
        }
        WhenAction::Remove { index } => {
            let mut rows = p.effective_when_rows();
            if index >= rows.len() {
                return Err(format!("condition rule index {index} out of range"));
            }
            rows.remove(index);
            p.when = Some(rows);
        }
        WhenAction::Reset => {
            p.when = None;
        }
    }
    policy::save_v2(home, &v2)?;
    Ok(Reply::Ack)
}

fn apply_folder_set(
    s: &mut Sessions,
    home: &Path,
    machine: String,
    project: PathBuf,
    remote_path: Option<PathBuf>,
) -> Response {
    valid_alias(&machine)?;
    let mut v2 = policy::load_v2(home)?;
    if v2.is_read_only(&machine) {
        return Err(read_only::read_only_refusal(&machine));
    }
    if !s.remote_aliases(known(home)?).iter().any(|a| a == &machine) {
        return Err(format!("unknown machine {machine}"));
    }
    let (settings_path, settings_file, mut machines) = read_settings_machines(home)?;
    let mut cfg = machines.get(&machine).cloned().unwrap_or_default();
    let ts = now_ms();
    match remote_path {
        Some(path) => {
            cfg.projects.insert(project.clone(), path.clone());
            policy::check_machine_folders(&cfg.projects)?;
            let entry = v2.machines.entry(machine.clone()).or_default();
            entry.folders.insert(
                project,
                FolderNote {
                    path: Some(path),
                    state: "ready".into(),
                    source: FolderSource::Manual,
                    checked_at_ms: ts,
                    extra: serde_json::Map::new(),
                },
            );
            policy::save_v2(home, &v2)?;
            machines.insert(machine, cfg);
            write_settings_machines(&settings_path, settings_file, &machines)?;
            s.settings.machines = machines;
        }
        None => {
            cfg.projects.remove(&project);
            machines.insert(machine.clone(), cfg);
            write_settings_machines(&settings_path, settings_file, &machines)?;
            s.settings.machines = machines;
            let entry = v2.machines.entry(machine).or_default();
            entry.folders.insert(
                project,
                FolderNote {
                    path: None,
                    state: "removed".into(),
                    source: FolderSource::Excluded,
                    checked_at_ms: ts,
                    extra: serde_json::Map::new(),
                },
            );
            policy::save_v2(home, &v2)?;
        }
    }
    Ok(Reply::Ack)
}

fn apply_propose(
    s: &mut Sessions,
    home: &Path,
    caller: &Caller,
    target: meta::MetaTarget,
    patch: PolicyPatch,
    reason: String,
) -> Response {
    if patch.is_empty() {
        return Err("propose requires at least one policy change".into());
    }
    ensure_known_target(s, home, &target)?;
    let v2 = policy::load_v2(home)?;
    let mut test_policy = v2.policy_for(&target);
    let mut test_fleet = v2.fleet.clone();
    policy::apply_policy_patch(&mut test_policy, &mut test_fleet, &patch)?;
    let reason = policy::clean_propose_reason(&reason)?;
    let summary = patch.summarize();
    let target_label = match &target {
        meta::MetaTarget::ThisMac => meta::local_label(),
        meta::MetaTarget::Alias { alias } => alias.clone(),
    };
    let from = s
        .entries
        .get(&caller.id)
        .map(|e| e.meta.label.clone())
        .unwrap_or_else(|| caller.id.clone());
    let ask = OwnerAsk::MachinePolicy {
        target,
        patch,
        reason,
        summary: format!("{target_label}: {summary}"),
        from,
        place: caller.project.clone(),
    };
    let id = s.queue.ask_owner(&caller.id, ask)?;
    s.changed();
    crate::pty::wake_windows();
    Ok(Reply::Waiting { item: id })
}

/// Dispatch `Request::MachinePolicy { action }` for owner or session callers.
pub(crate) fn dispatch_policy<'a>(
    home: &Path,
    owner: bool,
    token: &str,
    action: Action,
    lock: impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
) -> Response {
    if let Action::Propose {
        target,
        patch,
        reason,
    } = action
    {
        if owner {
            return Err(
                "machines propose is for session callers; use machines set directly".into(),
            );
        }
        let mut s = lock()?;
        let caller = s.agent_caller(token)?;
        if s.is_remote_session(&caller.id) {
            return Err("machine policy proposals are local to this Mac".into());
        }
        return apply_propose(&mut s, home, &caller, target, patch, reason);
    }
    if !owner {
        return Err("operation not granted".into());
    }
    match action {
        Action::Link {
            from,
            to,
            access,
            host,
            user,
            port,
            transport,
            preview_folders,
        } => apply_link(
            home,
            &lock,
            from,
            to,
            access,
            host,
            user,
            port,
            transport,
            preview_folders,
        ),
        Action::Unlink { from, to } => apply_unlink(home, &lock, from, to),
        Action::Set { target, patch } => {
            let s = lock()?;
            apply_set(&s, home, target, patch)
        }
        Action::When { target, action } => {
            let s = lock()?;
            apply_when(&s, home, target, action)
        }
        Action::FolderSet {
            machine,
            project,
            remote_path,
        } => {
            let mut s = lock()?;
            apply_folder_set(&mut s, home, machine, project, remote_path)
        }
        Action::Propose { .. } => unreachable!(),
    }
}

/// Answer an `OwnerAsk::MachinePolicy` card (`AllowOnce` applies the policy patch; `Deny` dismisses).
pub(crate) fn try_answer_proposal(
    s: &mut Sessions,
    id: &str,
    answer: &crate::queue::Answer,
    owner: Option<&OwnerAsk>,
) -> Option<Response> {
    let Some(OwnerAsk::MachinePolicy { target, patch, .. }) = owner else {
        return None;
    };
    Some(answer_proposal(
        s,
        id,
        answer,
        target.clone(),
        patch.clone(),
    ))
}

fn answer_proposal(
    s: &mut Sessions,
    id: &str,
    answer: &crate::queue::Answer,
    target: meta::MetaTarget,
    patch: PolicyPatch,
) -> Response {
    let yes = match answer {
        crate::queue::Answer::AllowOnce => true,
        crate::queue::Answer::Deny | crate::queue::Answer::DenyWith { .. } => false,
        _ => return Err("a machine policy card takes allow_once or deny".into()),
    };
    if yes {
        let home = s.remote_home();
        let _ = apply_set(s, &home, target, patch)?;
    }
    s.queue.answer_owner(|i| i.id == id)?;
    Ok(Reply::Ack)
}
