//! Link lifecycle, fail-closed write order for `Read only` transitions, `Updating access`
//! transition lock, folder tombstones, and session policy proposals (`Needs you` cards).
//! Lives in L3 (`sessions/`) with free functions (no `impl Sessions`) so L2 `machines` gains
//! zero upward edges and `Sessions` method count does not grow.
use super::Sessions;
use crate::{
    api::{Reply, Request, Response},
    grants::Caller,
    machines::{
        ChannelState, Config, discovery, health, known, meta,
        policy::{
            self, Action, FolderNote, FolderSource, LinkAccess, LinkView, MetaFileV2, PolicyPatch,
            ReadOnlyLink, WhenAction,
        },
        read_only, share, tailscale, valid_alias,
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

/// Local links followed by any matching reverse links advertised on live channels.
pub(crate) fn link_views(
    sessions: &Sessions,
    home: &Path,
) -> Result<(String, Vec<LinkView>), String> {
    let from = health::machine_id(home);
    let v2 = policy::load_v2_or_default(home);
    let writable = sessions.remote_aliases(known(home)?);
    let aliases: std::collections::BTreeSet<_> = writable
        .iter()
        .chain(v2.machines.keys())
        .map(|a| a.to_ascii_lowercase())
        .collect();
    let target = |alias: &str| {
        let live = sessions
            .remote
            .health
            .get(alias)
            .map(|h| h.machine.id.as_str());
        let channel = sessions
            .remote
            .channels
            .get(alias)
            .filter(|c| c.state == ChannelState::Up)
            .and_then(|c| c.peer.as_ref())
            .map(|(id, _)| id.as_str());
        live.or(channel)
            .or_else(|| meta::learned_peer(&v2, alias))
            .filter(|id| {
                health::valid_peer_id(id)
                    && *id != from
                    && !aliases.contains(&id.to_ascii_lowercase())
            })
            .unwrap_or(alias)
            .to_owned()
    };
    let mut views = Vec::new();
    for alias in writable {
        if v2.is_read_only(&alias) {
            continue;
        }
        let cfg = sessions.machine_config(&alias);
        let to = target(&alias);
        let transport = sessions
            .remote
            .transports
            .get(&alias)
            .cloned()
            .unwrap_or_else(|| tailscale::classify_host(cfg.host.as_deref(), &alias).into());
        views.push(LinkView {
            from: from.clone(),
            to,
            alias: Some(alias.clone()),
            access: LinkAccess::from(cfg.access),
            transport,
            state: link_state(sessions, &alias),
            editable: true,
        });
    }
    for (alias, entry) in &v2.machines {
        let Some(ro) = &entry.read_only else {
            continue;
        };
        let to = target(alias);
        let transport = if tailscale::is_tailscale_transport(&ro.transport)
            || tailscale::classify_host(ro.host.as_deref(), alias) == "tailscale"
            || sessions
                .remote
                .transports
                .get(alias)
                .is_some_and(|t| tailscale::is_tailscale_transport(t))
        {
            "tailscale".into()
        } else {
            ro.transport.clone()
        };
        views.push(LinkView {
            from: from.clone(),
            to,
            alias: Some(alias.clone()),
            access: LinkAccess::ReadOnly,
            transport,
            state: link_state(sessions, alias),
            editable: true,
        });
    }
    append_inbound(sessions, &from, &mut views);
    Ok((from, views))
}

fn append_inbound(sessions: &Sessions, local: &str, views: &mut Vec<LinkView>) {
    let mut inbound = BTreeMap::new();
    for view in views.iter() {
        let Some(alias) = &view.alias else { continue };
        let Some((id, link)) = sessions
            .remote
            .channels
            .get(alias)
            .filter(|c| c.state == ChannelState::Up)
            .and_then(|c| c.peer.as_ref())
        else {
            continue;
        };
        let Some(link) = link else { continue };
        if id != &view.to || id == alias || link.to != local {
            continue;
        }
        inbound.entry(alias.clone()).or_insert_with(|| LinkView {
            alias: Some(alias.clone()),
            editable: false,
            from: id.clone(),
            to: link.to.clone(),
            access: link.access,
            transport: link.transport.clone(),
            state: link.state.clone(),
        });
    }
    views.extend(inbound.into_values());
}

/// RAII guard for `remote.updating_access`: guarantees cleanup even on panic or early return.
struct UpdatingGuard<'a, 'b, F>
where
    F: Fn() -> Result<MutexGuard<'a, Sessions>, String>,
{
    lock: &'b F,
    alias: String,
}

impl<'a, 'b, F> Drop for UpdatingGuard<'a, 'b, F>
where
    F: Fn() -> Result<MutexGuard<'a, Sessions>, String>,
{
    fn drop(&mut self) {
        if let Ok(mut s) = (self.lock)() {
            s.remote.updating_access.remove(&self.alias);
        }
    }
}

/// RAII guard for `remote.forgetting`: guarantees cleanup even on panic or early return.
struct ForgettingGuard<'a, 'b, F>
where
    F: Fn() -> Result<MutexGuard<'a, Sessions>, String>,
{
    lock: &'b F,
    alias: String,
}

impl<'a, 'b, F> Drop for ForgettingGuard<'a, 'b, F>
where
    F: Fn() -> Result<MutexGuard<'a, Sessions>, String>,
{
    fn drop(&mut self) {
        if let Ok(mut s) = (self.lock)() {
            s.remote.forgetting.remove(&self.alias);
        }
    }
}

fn acquire_updating<'a, 'b, F>(lock: &'b F, alias: &str) -> Result<UpdatingGuard<'a, 'b, F>, String>
where
    F: Fn() -> Result<MutexGuard<'a, Sessions>, String>,
{
    {
        let mut s = lock()?;
        if s.remote
            .updating_access
            .iter()
            .any(|a| a.eq_ignore_ascii_case(alias))
        {
            return Err(format!("machine {alias} is already updating access"));
        }
        s.remote.updating_access.insert(alias.to_string());
    }
    let guard = UpdatingGuard {
        lock,
        alias: alias.to_string(),
    };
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
            return Ok(guard);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "in-flight requests on {alias} are still running; retry updating access"
            ));
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// None: the list of the tree cannot be read, so the projects of the sessions are not all of them.
pub(crate) fn whole_project_list(s: &Sessions) -> Option<std::collections::BTreeSet<String>> {
    s.tree.is_ok().then(|| s.project_roots())
}

pub(super) fn tear_down_channel(s: &mut Sessions, home: &Path, alias: &str) {
    if let Some(cancel) = s.remote.cancel.get(alias) {
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    s.remote.channels.remove(alias);
    s.remote.cache.remove(alias);
    s.remote.trees.remove(alias);
    s.remote.decisions.remove(alias);
    s.remote.roads.remove(alias);
    crate::machines::projects::changed();
    s.remote.unseen_starts.remove(alias);
    s.remote.answered.remove(alias);
    s.remote.health.remove(alias);
    s.remote.transports.remove(alias);
    super::remote_lead::machine_changed(s, alias);
    if s.remote.routes.invalidate_machine(alias)
        && let Err(e) = s.remote.routes.save(home)
    {
        eprintln!("remote routes invalidation not saved: {e}");
    }
}

fn check_link_conflicts(
    v2: &MetaFileV2,
    writable_aliases: &[String],
    to: &str,
    host: Option<&str>,
    access: LinkAccess,
    was_read_only: bool,
) -> Result<(), String> {
    if let Some(other) = writable_aliases
        .iter()
        .find(|a| a.as_str() != to && a.eq_ignore_ascii_case(to))
    {
        return Err(format!(
            "machine alias {to} collides with existing machine {other}"
        ));
    }
    if let Some(other) = v2.read_only_key_ci(to).filter(|k| k.as_str() != to) {
        return Err(format!(
            "machine alias {to} collides with existing read-only machine {other}"
        ));
    }
    if access.to_writable().is_some()
        && let Some(conflict) = v2.read_only_conflict(to, host, was_read_only.then_some(to))
    {
        return Err(format!(
            "machine {to} conflicts with read-only link {conflict}; change or unlink {conflict} first"
        ));
    }
    Ok(())
}

fn preserve_folders_on_narrow(
    entry: &mut policy::MachineEntry,
    projects: &BTreeMap<PathBuf, PathBuf>,
    ts: u64,
) {
    for (local_dir, remote_dir) in projects {
        let canon = policy::canonical_local_path(local_dir);
        let note = entry.folders.entry(canon).or_insert_with(|| FolderNote {
            path: Some(remote_dir.clone()),
            state: "ready".into(),
            source: FolderSource::Manual,
            checked_at_ms: ts,
            extra: serde_json::Map::new(),
        });
        if note.source != FolderSource::Excluded {
            note.path = Some(remote_dir.clone());
            note.state = "ready".into();
        }
    }
}

fn restore_folders_on_widen(
    entry: &policy::MachineEntry,
    projects: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<(), String> {
    for (local_dir, note) in &entry.folders {
        if note.source == FolderSource::Excluded {
            continue;
        }
        let Some(remote_dir) = &note.path else {
            continue;
        };
        let canon = policy::canonical_local_path(local_dir);
        projects.entry(canon).or_insert_with(|| remote_dir.clone());
    }
    policy::check_machine_folders(projects)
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
    let _updating = acquire_updating(lock, &to)?;
    apply_link_locked(
        home,
        lock,
        &to,
        access,
        host,
        user,
        port,
        transport,
        &preview_folders,
    )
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
    if s.remote
        .forgetting
        .iter()
        .any(|a| a.eq_ignore_ascii_case(to))
    {
        return Err("machine is being forgotten".into());
    }
    let mut v2 = policy::load_v2(home)?;
    let writable_aliases = s.remote_aliases(known(home)?);
    let was_read_only = v2.machines.get(to).is_some_and(|e| e.read_only.is_some());
    check_link_conflicts(
        &v2,
        &writable_aliases,
        to,
        host.as_deref(),
        access,
        was_read_only,
    )?;
    let was_writable = !was_read_only && writable_aliases.iter().any(|a| a == to);
    let is_new_link = !was_read_only && !was_writable;

    match access.to_writable() {
        None => apply_link_read_only(
            &mut s,
            home,
            &mut v2,
            to,
            host,
            user,
            port,
            transport,
            !is_new_link,
        ),
        Some(writable_access) => apply_link_writable(
            &mut s,
            home,
            &mut v2,
            to,
            writable_access,
            host,
            user,
            port,
            transport,
            preview_folders,
            was_read_only,
            is_new_link,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_link_read_only(
    s: &mut Sessions,
    home: &Path,
    v2: &mut MetaFileV2,
    to: &str,
    host: Option<String>,
    user: Option<String>,
    port: Option<u32>,
    transport: String,
    existing: bool,
) -> Response {
    // Fable S1: invalidate sticky routes BEFORE removing v1 stores so a crash mid-narrowing
    // never leaves a sticky route that auto-remembers an unlisted alias as ApprovalRequired.
    if s.remote.routes.invalidate_machine(to)
        && let Err(e) = s.remote.routes.save(home)
    {
        eprintln!("remote routes invalidation not saved: {e}");
    }
    // Fable S2: clear any project default_machine pins pointing at this newly ReadOnly machine.
    let _ = crate::ledger::Ledger::open(home).clear_default_machine(to)?;

    // Narrowing or creating ReadOnly: remove from BOTH v1 granting stores FIRST (fail-closed).
    let prior = remove_from_v1_stores(s, home, to)?;
    let prev_ro = v2.machines.get(to).and_then(|e| e.read_only.clone());
    let old_conn = (
        prior
            .as_ref()
            .and_then(|c| c.host.clone())
            .or_else(|| prev_ro.as_ref().and_then(|r| r.host.clone())),
        prior
            .as_ref()
            .and_then(|c| c.user.clone())
            .or_else(|| prev_ro.as_ref().and_then(|r| r.user.clone())),
        prior
            .as_ref()
            .and_then(|c| c.port)
            .or_else(|| prev_ro.as_ref().and_then(|r| r.port)),
    );
    let next_conn = (
        host.or_else(|| old_conn.0.clone()),
        user.or_else(|| old_conn.1.clone()),
        port.or(old_conn.2),
    );
    let conn_changed = existing && next_conn != old_conn;
    let ro = ReadOnlyLink {
        host: next_conn.0,
        user: next_conn.1,
        port: next_conn.2,
        transport,
        linked_at_ms: prev_ro
            .as_ref()
            .and_then(|r| r.linked_at_ms)
            .or_else(|| Some(now_ms())),
        extra: prev_ro.map(|r| r.extra).unwrap_or_default(),
    };
    let entry = v2.machines.entry(to.to_string()).or_default();
    // Fable S2: preserve mapped project folders in v2 so Manual -> ReadOnly -> Manual keeps them.
    if let Some(cfg) = &prior {
        preserve_folders_on_narrow(entry, &cfg.projects, now_ms());
    }
    entry.read_only = Some(ro);
    policy::save_v2(home, v2)?;
    if conn_changed {
        tear_down_channel(s, home, to);
    }
    Ok(Reply::Ack)
}

#[allow(clippy::too_many_arguments)]
fn apply_link_writable(
    s: &mut Sessions,
    home: &Path,
    v2: &mut MetaFileV2,
    to: &str,
    writable_access: crate::machines::MachineAccess,
    host: Option<String>,
    user: Option<String>,
    port: Option<u32>,
    transport: String,
    preview_folders: &BTreeMap<PathBuf, Vec<PathBuf>>,
    was_read_only: bool,
    is_new_link: bool,
) -> Response {
    // Widening or creating Writable: write v2 FIRST (clearing read_only), write v1 granting store LAST.
    let (settings_path, settings_file, mut machines) = read_settings_machines(home)?;
    let prev_ro = v2.machines.get(to).and_then(|e| e.read_only.clone());
    let old_cfg = machines.get(to).cloned().unwrap_or_default();
    let old_conn = (
        old_cfg
            .host
            .clone()
            .or_else(|| prev_ro.as_ref().and_then(|r| r.host.clone())),
        old_cfg
            .user
            .clone()
            .or_else(|| prev_ro.as_ref().and_then(|r| r.user.clone())),
        old_cfg
            .port
            .or_else(|| prev_ro.as_ref().and_then(|r| r.port)),
    );
    let mut projects = old_cfg.projects.clone();
    let v2_backup = v2.clone();

    let entry = v2.machines.entry(to.to_string()).or_default();
    entry.read_only = None;
    if was_read_only {
        restore_folders_on_widen(entry, &mut projects)?;
    }
    policy::apply_link_time_preview(
        v2,
        to,
        &mut projects,
        preview_folders,
        is_new_link,
        true,
        now_ms(),
    )?;
    policy::save_v2(home, v2)?;

    let next_conn = (
        host.or_else(|| old_conn.0.clone()),
        user.or_else(|| old_conn.1.clone()),
        port.or(old_conn.2),
    );
    let conn_changed = !is_new_link && next_conn != old_conn;
    let next_cfg = Config {
        projects,
        host: next_conn.0,
        user: next_conn.1,
        port: next_conn.2,
        access: writable_access,
    };
    machines.insert(to.to_string(), next_cfg);
    if let Err(e) = write_settings_machines(&settings_path, settings_file, &machines) {
        if let Err(rb) = policy::save_v2(home, &v2_backup) {
            return Err(format!("{e}; v2 rollback failed: {rb}; stores diverged"));
        }
        return Err(e);
    }
    s.settings.machines = machines;
    if conn_changed {
        tear_down_channel(s, home, to);
    }
    if tailscale::is_tailscale_transport(&transport) {
        s.remote
            .transports
            .insert(to.to_string(), "tailscale".into());
    }
    Ok(Reply::Ack)
}

fn apply_unlink<'a>(
    home: &Path,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    from: Option<String>,
    to: String,
) -> Response {
    policy::check_local_origin(home, from.as_deref())?;
    valid_alias(&to)?;
    let _updating = acquire_updating(lock, &to)?;
    apply_unlink_locked(home, lock, &to)
}

fn apply_unlink_locked<'a>(
    home: &Path,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    to: &str,
) -> Response {
    {
        let mut s = lock()?;
        if s.remote.starting.keys().any(|a| a.eq_ignore_ascii_case(to)) {
            return Err("machine start in progress; retry removal".into());
        }
        if s.remote
            .forgetting
            .iter()
            .any(|a| a.eq_ignore_ascii_case(to))
        {
            return Err("machine is already being forgotten".into());
        }
        let v2 = policy::load_v2(home)?;
        let is_ro = v2.read_only_key_ci(to).is_some();
        let is_writable = s.remote_aliases(known(home)?).iter().any(|a| a == to);
        if !is_ro && !is_writable {
            return Err("machine alias is not listed".into());
        }
        s.remote.forgetting.insert(to.to_string());
        if let Some(cancel) = s.remote.cancel.get(to) {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let _forgetting = ForgettingGuard {
        lock,
        alias: to.to_string(),
    };
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let mut s = lock()?;
        if !s.remote.refreshing.contains(to) {
            if s.remote.starting.keys().any(|a| a.eq_ignore_ascii_case(to)) {
                return Err("machine start in progress; retry removal".into());
            }
            let v2 = policy::load_v2(home)?;
            let key = v2.read_only_key_ci(to).unwrap_or_else(|| to.to_string());
            // Fail-closed: remove from both v1 granting stores FIRST, then v2.
            let _ = remove_from_v1_stores(&mut s, home, &key)?;
            let pin = share::known_hosts(home, &key);
            let _ = fs::remove_file(&pin);
            tear_down_channel(&mut s, home, &key);
            let cleared = crate::ledger::Ledger::open(home).clear_default_machine(&key)?;
            meta::remove_machine(home, &key, cleared, now_ms())?;
            return Ok(Reply::Ack);
        }
        if Instant::now() >= until {
            return Err("machine channel is still closing; retry removal".into());
        }
        drop(s);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ensure_known_target(s: &Sessions, home: &Path, target: &meta::MetaTarget) -> Result<(), String> {
    if let meta::MetaTarget::Alias { alias } = target {
        valid_alias(alias)?;
        let v2 = policy::load_v2(home)?;
        let listed = v2
            .machines
            .get(alias)
            .is_some_and(|e| e.read_only.is_some())
            || s.remote_aliases(known(home)?).iter().any(|a| a == alias);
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
            let mut rest = patch.clone();
            let dn_patch = rest.display_name.take();
            let entry = v2.machines.entry(alias.clone()).or_default();
            if let Some(name_opt) = dn_patch {
                entry.display_name = match name_opt {
                    Some(raw) => policy::validate_display_name(&raw)?,
                    None => None,
                };
                entry.policy.display_name = None;
            }
            if !rest.is_empty() {
                policy::apply_policy_patch(&mut entry.policy, &mut fleet, &rest)?;
            }
            if entry.is_empty() {
                v2.machines.remove(alias);
            }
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
    if s.remote
        .updating_access
        .iter()
        .any(|a| a.eq_ignore_ascii_case(&machine))
    {
        return Err(read_only::updating_access_refusal(&machine));
    }
    policy::check_plain_folder_path(&project)?;
    let canon = policy::canonical_local_path(&project);
    policy::check_plain_folder_path(&canon)?;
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
    // Deduplicate any non-canonical aliases of the same folder before updating.
    cfg.projects
        .retain(|k, _| k != &project && policy::canonical_local_path(k) != canon);
    let entry = v2.machines.entry(machine.clone()).or_default();
    entry
        .folders
        .retain(|k, _| k == &canon || policy::canonical_local_path(k) != canon);
    match remote_path {
        Some(path) => {
            cfg.projects.insert(canon.clone(), path.clone());
            policy::check_machine_folders(&cfg.projects)?;
            if entry.folders.len() >= policy::MAX_MACHINE_FOLDERS
                && !entry.folders.contains_key(&canon)
            {
                return Err(format!(
                    "at most {} project folders per machine",
                    policy::MAX_MACHINE_FOLDERS
                ));
            }
            entry.folders.insert(
                canon,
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
            if entry.folders.len() >= policy::MAX_MACHINE_FOLDERS
                && !entry.folders.contains_key(&canon)
            {
                return Err(format!(
                    "at most {} project folders per machine",
                    policy::MAX_MACHINE_FOLDERS
                ));
            }
            machines.insert(machine, cfg);
            write_settings_machines(&settings_path, settings_file, &machines)?;
            s.settings.machines = machines;
            entry.folders.insert(
                canon,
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

fn check_propose_caller(
    s: &Sessions,
    token: &str,
    req: &Request,
) -> Result<(Caller, PathBuf), String> {
    let caller = s.agent_caller(token)?;
    s.check_token(&caller, req)?;
    if s.token_of(&caller).is_some() {
        return Err("operation not granted to a token".into());
    }
    if s.locked(&caller.id) {
        s.check_locked(&caller, req)?;
    }
    if s.is_remote_session(&caller.id) {
        return Err("machine policy proposals are local to this Mac".into());
    }
    if s.entries
        .get(&caller.id)
        .is_some_and(|e| e.meta.schedule.is_some())
    {
        return Err("a scheduled run cannot propose machine policy changes".into());
    }
    let who = s.task_caller(Some(&caller), None).map_err(|_| {
        "only a project lead session may propose machine policy changes".to_string()
    })?;
    let Some(place) = who.place.filter(|_| who.decides) else {
        return Err("only a project lead session may propose machine policy changes".into());
    };
    Ok((caller, place))
}

fn apply_propose(
    s: &mut Sessions,
    home: &Path,
    caller: &Caller,
    place: PathBuf,
    target: meta::MetaTarget,
    patch: PolicyPatch,
    reason: String,
) -> Response {
    if patch.is_empty() {
        return Err("propose requires at least one policy change".into());
    }
    if patch.fleet_runs_on.is_some() {
        return Err(
            "fleet-wide runs_on cannot be proposed from a machine proposal; ask the owner to change it directly"
                .into(),
        );
    }
    if patch.display_name.is_some() {
        return Err(
            "machine display name cannot be proposed from a machine proposal; ask the owner to change it directly"
                .into(),
        );
    }
    let patch = patch.normalized()?;
    ensure_known_target(s, home, &target)?;
    let v2 = policy::load_v2(home)?;
    let mut test_policy = v2.policy_for(&target);
    let mut test_fleet = v2.fleet.clone();
    policy::apply_policy_patch(&mut test_policy, &mut test_fleet, &patch)?;
    let reason = policy::clean_propose_reason(&reason)?;
    let summary = patch.summarize()?;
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
        place,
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
        let req = Request::Machine(crate::api::MachineReq::MachinePolicy {
            action: Action::Propose {
                target: target.clone(),
                patch: patch.clone(),
                reason: reason.clone(),
            },
        });
        let mut s = lock()?;
        let (caller, place) = check_propose_caller(&s, token, &req)?;
        return apply_propose(&mut s, home, &caller, place, target, patch, reason);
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
