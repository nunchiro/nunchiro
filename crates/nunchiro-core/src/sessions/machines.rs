//! Remote machines: saved aliases, forwarding rights and the remote children this registry owns.
use super::*;
use crate::api::{ApprovalReq, ChatReq, MachineReq, PermissionReq, SessionReq};

fn check_remote_start_project(
    sessions: &Sessions,
    alias: &str,
    caller: &crate::grants::Caller,
    session: &StartSession,
    access: crate::machines::MachineAccess,
    allow_full: bool,
) -> Result<PathBuf, String> {
    let mapped = (sessions.settings)
        .remote_project(alias, &caller.project)
        .ok_or_else(|| {
            RefusalCode::ProjectNotAllowed.format("remote project is not mapped for this caller")
        })?;
    if !mapped.is_absolute() || session.project != mapped {
        return Err(RefusalCode::ProjectNotAllowed.format("outside remote project mapping"));
    }
    crate::machines::admission::check_access_ceiling(access, allow_full, session)?;
    Ok(mapped)
}

fn effective_access(
    access: crate::machines::MachineAccess,
    allow_full: bool,
) -> crate::machines::MachineAccess {
    if !allow_full && access == crate::machines::MachineAccess::FullAccess {
        crate::machines::MachineAccess::Auto
    } else {
        access
    }
}

/// Free function (not an `impl Sessions` method) so `Sessions` method count stays within ratchet.
fn wrap_remote_start(
    cap: Option<u32>,
    access: crate::machines::MachineAccess,
    request: &Request,
) -> Request {
    let mut start = request.clone();
    let mut inner = &mut start;
    if let Request::Session(SessionReq::StartAnyway { start }) = inner {
        inner = start;
    }
    // An older core there reads only the bare name of a mode. Its setting limits a pick from here too.
    if let Request::Session(SessionReq::Start { session, .. }) = inner {
        session.permission_mode = session.permission_mode.map(|mode| mode.mode().into());
    }
    let start = MachineReq::MachineStart {
        access,
        start: Box::new(start),
    };
    Request::Machine(MachineReq::Admit {
        cap,
        start: Box::new(start.into()),
    })
}

/// Check whether `alias` has running sessions or in-progress starts that block removal/unlink.
/// Free function (not an `impl Sessions` method) so `Sessions` method count stays within ratchet.
pub(super) fn check_machine_forget_sessions(s: &Sessions, alias: &str) -> Result<(), String> {
    crate::machines::valid_alias(alias)?;
    if s.remote.starting.contains_key(alias) {
        return Err("machine start in progress; retry removal".into());
    }
    if s.remote
        .cache
        .get(alias)
        .into_iter()
        .flatten()
        .any(|row| row.state == SessionState::Running)
        || s.entries.values().any(|e| {
            e.meta.machine.as_deref() == Some(alias) && e.meta.state == SessionState::Running
        })
    {
        return Err("Stop its sessions first".into());
    }
    Ok(())
}

/// Stop this alias' master off the registry lock, then persist removal under it.
pub(crate) fn forget_machine(registry: &std::sync::Mutex<Sessions>, alias: &str) -> Response {
    crate::machines::valid_alias(alias)?;
    {
        let mut s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        s.check_machine_forget(alias)?;
        if !s.remote.forgetting.insert(alias.into()) {
            return Err("machine is already being forgotten".into());
        }
        if let Some(cancel) = s.remote.cancel.get(alias) {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let mut s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        if !s.remote.refreshing.contains(alias) {
            let result = s.forget_machine(alias);
            s.remote.forgetting.remove(alias);
            return result;
        }
        if std::time::Instant::now() >= until {
            s.remote.forgetting.remove(alias);
            return Err("machine channel is still closing; retry removal".into());
        }
        drop(s);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
impl Sessions {
    // v1a-06
    pub(crate) fn remote_home(&self) -> PathBuf {
        self.home.clone()
    }
    // v1a-06: the local registry is the authority for remote children.
    pub(crate) fn remote_owned(
        &self,
        caller: &crate::grants::Caller,
        alias: &str,
        id: &str,
    ) -> bool {
        self.remote
            .children
            .get(&(alias.into(), id.into()))
            .is_some_and(|c| c.parent == caller.id)
    }
    /// The alias' saved settings; a machine with none (remembered by a CLI call only) has the defaults.
    pub(crate) fn machine_config(&self, alias: &str) -> crate::machines::Config {
        self.settings
            .machines
            .get(alias)
            .cloned()
            .unwrap_or_default()
    }
    /// SET-2: live delegated/staffed/teammate/remote-started workers running locally on This Mac.
    pub(crate) fn local_active_workers(&self) -> u32 {
        self.entries
            .values()
            .filter(|e| crate::machines::admission::is_worker_entry(&e.meta, e.agent_live()))
            .count() as u32
    }
    /// SET-2: reserve an atomic destination worker slot under `Mutex<Sessions>`.
    pub(crate) fn reserve_worker_slot(&mut self, cap: Option<u32>) -> Result<u64, String> {
        let active = self.local_active_workers() as usize;
        self.worker_slots
            .reserve(active, cap, std::time::Instant::now())
    }
    /// SET-2: re-check cap and consume reservation token atomically at commit time.
    pub(crate) fn commit_worker_slot(
        &mut self,
        token: u64,
        cap: Option<u32>,
    ) -> Result<(), String> {
        let active = self.local_active_workers() as usize;
        self.worker_slots
            .commit_check(token, active, cap, std::time::Instant::now())
    }
    /// SET-2: release an uncommitted reservation token.
    pub(crate) fn release_worker_slot(&mut self, token: u64) {
        self.worker_slots.release(token);
    }
    /// SET-2: durable receipt lookup across restarts via persisted `Session.start_receipt`.
    pub(crate) fn find_session_by_receipt(
        &self,
        caller_id: Option<&str>,
        receipt: &str,
    ) -> Option<Session> {
        self.entries
            .values()
            .find(|e| {
                e.meta.machine.is_none()
                    && e.meta.start_receipt.as_deref() == Some(receipt)
                    && e.meta.parent.as_deref() == caller_id
            })
            .map(|e| e.meta.clone())
    }
    /// DF-01: find an unclosed, non-failed local session started with `receipt` by the same lead
    /// under another name (`store::RemoteName`).
    pub(crate) fn find_stale_receipt_session(
        &self,
        caller_id: &str,
        receipt: &str,
    ) -> Option<String> {
        let lead = crate::machines::caller_lead_id(caller_id)?;
        self.entries
            .values()
            .find(|e| {
                e.meta.machine.is_none()
                    && e.meta.start_receipt.as_deref() == Some(receipt)
                    // Closed sessions were explicitly ended; Failed sessions (including an ACP
                    // worker that failed later) are already stopped, so permitting a fresh start
                    // with the same receipt is intentional.
                    && !matches!(e.meta.state, SessionState::Closed | SessionState::Failed)
                    && e.meta.parent.as_deref().is_some_and(|parent| {
                        parent != caller_id && crate::machines::caller_lead_id(parent) == Some(lead)
                    })
            })
            .map(|e| e.meta.id.clone())
    }
    /// SET-2: persist receipt and remote-worker marker on a newly started session.
    pub(crate) fn mark_started_receipt(
        &mut self,
        session_id: &str,
        receipt: Option<String>,
        remote_worker: bool,
    ) {
        if receipt.is_none() && !remote_worker {
            return;
        }
        if let Some(entry) = self.entries.get_mut(session_id) {
            if let Some(r) = receipt {
                entry.meta.start_receipt = Some(r);
            }
            if remote_worker {
                entry.meta.remote_worker = true;
            }
            if let Err(e) = self.save() {
                crate::digest::faults::record(
                    &self.home,
                    crate::digest::faults::Place::Receipts,
                    format_args!("start receipt metadata not saved yet: {e}"),
                );
            }
        }
    }
    /// SET-2: cached active worker count for a paired environment (`None` when not connected/cached).
    pub(crate) fn remote_active_workers(&self, alias: &str) -> Option<u32> {
        let up = self
            .remote
            .channels
            .get(alias)
            .is_some_and(|c| c.state == crate::machines::ChannelState::Up);
        let cached = self.remote.cache.get(alias);
        if !up && cached.is_none() {
            return None;
        }
        let count = cached
            .map(|list| {
                list.iter()
                    .filter(|s| {
                        s.state == SessionState::Running
                            && !s.agent_ended
                            && s.kind != AgentKind::Shell
                            && (s.parent.is_some() || s.teammate.is_some() || s.remote_worker)
                    })
                    .count() as u32
            })
            .unwrap_or(0);
        Some(count)
    }
    /// SET-2: summary of This Mac for `Reply::Machines` / `Reply::MachineDetails`.
    pub(crate) fn local_machine(
        &self,
        meta_file: &crate::machines::meta::MetaFile,
    ) -> crate::machines::meta::LocalMachine {
        crate::machines::meta::LocalMachine {
            label: crate::machines::meta::local_label(),
            display_name: None,
            local_name: None,
            role_note: meta_file.this_mac.role_note.clone(),
            max_workers: meta_file.this_mac.max_workers,
            active_workers: self.local_active_workers(),
        }
    }
    /// SET-2: whether `id` refers to a remote, mirrored, or forwarded-worker session
    /// (cannot be named a project coordinator).
    #[cfg(test)]
    pub(crate) fn mark_remote_grant_for_test(&mut self, id: &str) {
        self.grants.remote.insert(id.to_string());
    }
    #[cfg(test)]
    pub(crate) fn set_state_for_test(&mut self, id: &str, state: SessionState) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.meta.state = state;
        }
    }
    pub(crate) fn is_remote_session(&self, id: &str) -> bool {
        let mut stack = vec![id];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(cur) = stack.pop() {
            if seen.len() >= 32 || !seen.insert(cur) {
                continue;
            }
            if self.grants.remote.contains(cur)
                || crate::machines::caller_lead_id(cur).is_some()
                || self.remote.cache.values().flatten().any(|s| s.id == cur)
            {
                return true;
            }
            let meta = self.entries.get(cur).map(|e| &e.meta).or_else(|| {
                self.close_hold
                    .closing
                    .as_ref()
                    .filter(|c| c.entry.meta.id == cur)
                    .map(|c| &c.entry.meta)
            });
            if let Some(meta) = meta {
                if meta.remote_worker
                    || meta.machine.is_some()
                    || meta
                        .parent
                        .as_deref()
                        .is_some_and(|p| crate::machines::caller_lead_id(p).is_some())
                {
                    return true;
                }
                if let Some(p) = meta.parent.as_deref() {
                    stack.push(p);
                }
                if let Some(sp) = meta.side_parent.as_deref() {
                    stack.push(sp);
                }
            }
        }
        false
    }
    pub(crate) fn machine_details(
        &self,
        alias: Option<String>,
    ) -> Result<
        Vec<(
            String,
            crate::machines::Config,
            Option<crate::machines::Channel>,
        )>,
        String,
    > {
        let aliases = self.remote_aliases(crate::machines::known(&self.home)?);
        if let Some(alias) = &alias {
            crate::machines::valid_alias(alias)?;
            if !aliases.contains(alias) {
                return Err("machine alias is not listed".into());
            }
        }
        Ok(aliases
            .into_iter()
            .filter(|a| alias.as_ref().is_none_or(|one| one == a))
            .map(|a| {
                let config = self.settings.machines.get(&a).cloned().unwrap_or_default();
                let channel = self.remote.channels.get(&a).cloned();
                (a, config, channel)
            })
            .collect())
    }
    pub(super) fn add_machine(
        &mut self,
        alias: String,
        host: String,
        user: Option<String>,
        port: Option<u32>,
        replace: bool,
    ) -> Response {
        crate::machines::valid_alias(&alias)?;
        crate::machines::discovery::validate(&host, user.as_deref(), port)?;
        if self
            .remote
            .updating_access
            .iter()
            .any(|a| a.eq_ignore_ascii_case(&alias))
        {
            return Err(crate::machines::read_only::updating_access_refusal(&alias));
        }
        let v2 = crate::machines::policy::load_v2(&self.home)?;
        if v2.is_read_only(&alias) || v2.is_read_only(&host) {
            return Err(format!(
                "machine {alias} conflicts with a read-only link; change its link with machines link"
            ));
        }
        let aliases = self.remote_aliases(crate::machines::known(&self.home)?);
        let listed = aliases.contains(&alias);
        if !replace
            && let Some(other) = aliases
                .iter()
                .find(|a| a.as_str() != alias && a.eq_ignore_ascii_case(&alias))
        {
            return Err(format!(
                "machine alias {alias} collides with existing machine {other}"
            ));
        }
        if replace && !listed {
            return Err("machine alias is not listed".into());
        }
        if !replace && (listed || self.remote.refreshing.contains(&alias)) {
            return Err("machine alias already listed or closing".into());
        }
        let (path, file, mut machines) = self.saved_machines()?;
        if !replace && machines.contains_key(&alias) {
            return Err("machine alias already listed".into());
        }
        let old = machines.get(&alias).cloned().unwrap_or_default();
        // An edit that changes nothing writes nothing. A changed one is read at the next connection
        // (`discovery::options`); the open channel and its sessions stay.
        if replace && (old.host.as_ref(), &old.user, old.port) == (Some(&host), &user, port) {
            return Ok(Reply::Ack);
        }
        let host_changed = replace && old.host.as_deref() != Some(host.as_str());
        let alias_key = alias.clone();
        machines.insert(
            alias,
            crate::machines::Config {
                projects: old.projects,
                host: Some(host),
                user,
                port,
                access: old.access,
            },
        );
        let reply = self.save_machines(&path, file, machines)?;
        if replace {
            super::remote_lead::machine_changed(self, &alias_key);
        }
        if host_changed {
            self.remote.transports.remove(&alias_key);
            if self.remote.routes.invalidate_machine(&alias_key)
                && let Err(e) = self.remote.routes.save(&self.home)
            {
                eprintln!("remote routes invalidation not saved: {e}");
            }
        }
        Ok(reply)
    }
    /// settings.json and the machines block it holds, read for one change.
    fn saved_machines(
        &self,
    ) -> Result<
        (
            PathBuf,
            serde_json::Value,
            BTreeMap<String, crate::machines::Config>,
        ),
        String,
    > {
        let path = self.home.join("settings.json");
        let file = settings_file(&path)?;
        let machines = match file.get("machines") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("invalid machines settings: {e}"))?,
            None => BTreeMap::new(),
        };
        Ok((path, file, machines))
    }
    fn save_machines(
        &mut self,
        path: &Path,
        mut file: serde_json::Value,
        machines: BTreeMap<String, crate::machines::Config>,
    ) -> Response {
        file["machines"] = serde_json::to_value(&machines).map_err(|e| e.to_string())?;
        store::write_capped(
            path,
            &serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?,
            store::SETTINGS_READ_MAX,
        )?;
        self.settings.machines = machines;
        Ok(Reply::Ack)
    }
    /// `AddMachine` and `MachineSet`: one arm in `handle`.
    pub(super) fn machine_request(&mut self, request: Request) -> Response {
        match request {
            Request::Machine(MachineReq::AddMachine {
                alias,
                host,
                user,
                port,
                replace,
            }) => self.add_machine(alias, host, user, port, replace),
            Request::Machine(MachineReq::MachineSet {
                alias,
                access,
                projects,
            }) => self.machine_set(alias, access, projects),
            Request::Machine(MachineReq::MachineMetaSet {
                target,
                role_note,
                max_workers,
                display_name,
            }) => self.machine_meta_set(target, role_note, max_workers, display_name),
            Request::Machine(MachineReq::Links) => {
                let (machine_id, links) = super::machine_links::link_views(self, &self.home)?;
                Ok(Reply::Links { machine_id, links })
            }
            Request::Machine(MachineReq::MachineList) => crate::machines::list_cached(self, None),
            Request::Machine(MachineReq::RoleSkillsSeen) => {
                Err("note and role requests run off the registry lock".into())
            }
            Request::Machine(MachineReq::ForgetMachine { .. }) => {
                Err("machine removal requires unlocked owner dispatch".into())
            }
            Request::Machine(
                MachineReq::MachineDetails { .. }
                | MachineReq::MachineAliases
                | MachineReq::MachineProbe { .. }
                | MachineReq::MachineShare
                | MachineReq::MachineTrust { .. }
                | MachineReq::StorageReport,
            ) => Err("machine discovery requires unlocked owner dispatch".into()),
            Request::Machine(
                MachineReq::RemoteService { .. }
                | MachineReq::Remote { .. }
                | MachineReq::Forwarded { .. }
                | MachineReq::MachineStatus { .. }
                | MachineReq::Health
                | MachineReq::FolderProbe { .. }
                | MachineReq::MachinePolicy { .. }
                | MachineReq::PlaceExplain { .. }
                | MachineReq::PlaceStart { .. },
            ) => Err("transport requires owner dispatch".into()),
            Request::Machine(
                MachineReq::MachineStart { .. }
                | MachineReq::Admit { .. }
                | MachineReq::MachineSettings { .. },
            ) => Err("start requires launch preparation".into()),
            _ => Err("not a machine settings request".into()),
        }
    }
    /// The owner's access ceiling and project folders for a listed machine. No disk access but settings.json: the
    /// window offers only its own project paths, which are canonical, so nothing here resolves a path.
    fn machine_set(
        &mut self,
        alias: String,
        access: Option<crate::machines::MachineAccess>,
        projects: Option<BTreeMap<PathBuf, PathBuf>>,
    ) -> Response {
        crate::machines::valid_alias(&alias)?;
        if self
            .remote
            .updating_access
            .iter()
            .any(|a| a.eq_ignore_ascii_case(&alias))
        {
            return Err(crate::machines::read_only::updating_access_refusal(&alias));
        }
        if crate::machines::policy::is_read_only(&self.home, &alias)? {
            return Err(format!(
                "machine {alias} is linked as read-only; change its link with machines link"
            ));
        }
        if access == Some(crate::machines::MachineAccess::FullAccess) {
            crate::machines::policy::check_allow_full_access(&self.home)?;
        }
        if let Some(projects) = &projects {
            crate::machines::policy::check_machine_folders(projects)?;
        }
        if !self
            .remote_aliases(crate::machines::known(&self.home)?)
            .contains(&alias)
        {
            return Err("machine alias is not listed".into());
        }
        if self.remote.forgetting.contains(&alias) {
            return Err("machine is being forgotten".into());
        }
        let (path, file, mut machines) = self.saved_machines()?;
        // A remembered-only alias gets a Config with no host: ssh's own config still names the machine.
        let old = machines.get(&alias).cloned().unwrap_or_default();
        let new = crate::machines::Config {
            access: access.unwrap_or(old.access),
            projects: projects.unwrap_or_else(|| old.projects.clone()),
            ..old.clone()
        };
        if machines.contains_key(&alias)
            && (new.access, &new.projects) == (old.access, &old.projects)
        {
            return Ok(Reply::Ack);
        }
        machines.insert(alias, new);
        self.save_machines(&path, file, machines)
    }
    fn check_machine_forget(&self, alias: &str) -> Result<(), String> {
        crate::machines::valid_alias(alias)?;
        if self
            .remote
            .updating_access
            .iter()
            .any(|a| a.eq_ignore_ascii_case(alias))
        {
            return Err(crate::machines::read_only::updating_access_refusal(alias));
        }
        check_machine_forget_sessions(self, alias)
    }
    fn forget_read_only(&mut self, key: &str) -> Response {
        let pin = crate::machines::share::known_hosts(&self.home, key);
        let _ = fs::remove_file(&pin);
        if let Some(cancel) = self.remote.cancel.get(key) {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.remote.channels.remove(key);
        self.remote.cache.remove(key);
        self.remote.trees.remove(key);
        self.remote.decisions.remove(key);
        self.remote.unseen_starts.remove(key);
        self.remote.answered.remove(key);
        self.remote.health.remove(key);
        self.remote.transports.remove(key);
        super::remote_lead::machine_changed(self, key);
        if self.remote.routes.invalidate_machine(key)
            && let Err(e) = self.remote.routes.save(&self.home)
        {
            eprintln!("remote routes invalidation not saved: {e}");
        }
        let cleared = crate::ledger::Ledger::open(&self.home).clear_default_machine(key)?;
        crate::machines::meta::remove_machine(&self.home, key, cleared, crate::queue::now_ms())?;
        Ok(Reply::Ack)
    }
    fn forget_machine(&mut self, alias: &str) -> Response {
        self.check_machine_forget(alias)?;
        let mut known = crate::machines::known(&self.home)?;
        let path = self.home.join("settings.json");
        let mut file = settings_file(&path)?;
        let mut machines: BTreeMap<String, crate::machines::Config> = match file.get("machines") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("invalid machines settings: {e}"))?,
            None => BTreeMap::new(),
        };
        // Validate sidecar BEFORE any write so a corrupt machine-meta store refuses cleanly.
        let v2 = crate::machines::policy::load_v2(&self.home)?;
        let meta_file = v2.to_v1_shadow();
        let listed = known.iter().any(|a| a == alias)
            || machines.contains_key(alias)
            || self.settings.machines.contains_key(alias);
        if !listed {
            if let Some(ro_key) = v2.read_only_key_ci(alias) {
                return self.forget_read_only(&ro_key);
            }
            // Allow idempotent replay cleanup if a previous removal crashed after writing settings.json.
            let cleared = crate::ledger::Ledger::open(&self.home).clear_default_machine(alias)?;
            let had_meta = meta_file.machines.contains_key(alias);
            if !cleared.is_empty() || had_meta {
                crate::machines::meta::remove_machine(
                    &self.home,
                    alias,
                    cleared,
                    crate::queue::now_ms(),
                )?;
                return Ok(Reply::Ack);
            }
            return Err("machine alias is not listed".into());
        }
        machines.remove(alias);
        file["machines"] = serde_json::to_value(&machines).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
        let remembered = self.home.join("machines.json");
        let previous = match crate::store::read_regular(&remembered) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        // A pinned key left behind would be trusted for the next machine saved under this alias. Removed before the
        // saves, so a failure here changes nothing; a failed save below writes it back, as the machine stays saved.
        let pin = crate::machines::share::known_hosts(&self.home, alias);
        let pinned = match crate::store::read_regular(&pin) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        if pinned.is_some() {
            fs::remove_file(&pin).map_err(|e| e.to_string())?;
        }
        let restore = |e: String| match &pinned {
            Some(b) => match store::write_capped(&pin, b, store::READ_MAX) {
                Ok(()) => e,
                Err(r) => format!("{e}; pinned host key restore failed: {r}"),
            },
            None => e,
        };
        known.retain(|a| a != alias);
        // Remove remembered aliases first: a failed settings write rolls them back; memory changes only on success.
        store::write_capped(
            &remembered,
            &serde_json::to_vec(&serde_json::json!({"version":1,"machines":known}))
                .map_err(|e| e.to_string())?,
            store::READ_MAX,
        )
        .map_err(&restore)?;
        if let Err(e) = store::write_capped(&path, &bytes, store::SETTINGS_READ_MAX) {
            if let Err(rollback) = match previous {
                Some(b) => store::write_capped(&remembered, &b, store::READ_MAX),
                None => fs::remove_file(&remembered).map_err(|e| e.to_string()),
            } {
                return Err(restore(format!(
                    "settings.json write failed: {e}; machines.json rollback failed: {rollback}; stores diverged"
                )));
            }
            return Err(restore(e));
        }
        self.settings.machines = machines;
        if let Some(cancel) = self.remote.cancel.get(alias) {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.remote.channels.remove(alias);
        self.remote.cache.remove(alias);
        self.remote.trees.remove(alias);
        self.remote.decisions.remove(alias);
        self.remote.unseen_starts.remove(alias);
        self.remote.answered.remove(alias);
        self.remote.health.remove(alias);
        self.remote.transports.remove(alias);
        super::remote_lead::machine_changed(self, alias);
        if self.remote.routes.invalidate_machine(alias)
            && let Err(e) = self.remote.routes.save(&self.home)
        {
            eprintln!("remote routes invalidation not saved: {e}");
        }
        let cleared = crate::ledger::Ledger::open(&self.home).clear_default_machine(alias)?;
        crate::machines::meta::remove_machine(&self.home, alias, cleared, crate::queue::now_ms())?;
        Ok(Reply::Ack)
    }
    /// SET-2: owner-only update of `machine-meta.v2.json` for This Mac or a configured/known paired alias.
    fn machine_meta_set(
        &self,
        target: crate::machines::meta::MetaTarget,
        role_note: Option<Option<String>>,
        max_workers: Option<Option<u32>>,
        display_name: Option<Option<String>>,
    ) -> Response {
        if let crate::machines::meta::MetaTarget::Alias { alias } = &target {
            crate::machines::valid_alias(alias)?;
            let aliases = self.remote_aliases(crate::machines::known(&self.home)?);
            let v2 = crate::machines::policy::load_v2(&self.home)?;
            let known_ro = role_note.is_none()
                && max_workers.is_none()
                && v2
                    .machines
                    .get(alias)
                    .is_some_and(|e| e.read_only.is_some());
            if !known_ro && !aliases.iter().any(|a| a == alias) {
                return Err(format!("unknown machine {alias}"));
            }
        }
        crate::machines::meta::set_fields(
            &self.home,
            &target,
            role_note,
            max_workers,
            display_name,
        )?;
        Ok(Reply::Ack)
    }
    // v1a-06
    pub(crate) fn remote_aliases(&self, known: Vec<String>) -> Vec<String> {
        let v2 = crate::machines::policy::load_v2_or_default(&self.home);
        known
            .into_iter()
            .chain(self.settings.machines.keys().cloned())
            .filter(|alias| !v2.is_read_only(alias))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn remote_authorize_owner(
        &self,
        access: crate::machines::MachineAccess,
        alias_cap: Option<u32>,
        request: &Request,
    ) -> Result<Request, String> {
        let allow_full = crate::machines::policy::allow_full_access_unlocked(&self.home);
        let eff_access = effective_access(access, allow_full);
        // The other Mac's core enforces this machine's access and cap on the owner's starts there.
        match request {
            Request::Session(SessionReq::Start { session, .. }) => {
                crate::sessions::placement::check_start_may_remote(
                    self, &self.home, None, session,
                )?;
                crate::machines::admission::check_access_ceiling(access, allow_full, session)?;
                Ok(wrap_remote_start(alias_cap, eff_access, request))
            }
            Request::Session(SessionReq::StartAnyway { start }) => {
                if let Request::Session(SessionReq::Start { session, .. }) = &**start {
                    crate::sessions::placement::check_start_may_remote(
                        self, &self.home, None, session,
                    )?;
                    crate::machines::admission::check_access_ceiling(access, allow_full, session)?;
                }
                Ok(wrap_remote_start(alias_cap, eff_access, request))
            }
            // Origin enforces its effective link ceiling and Allow Full access lock
            // on relayed SetMode (ACP + Claude) and raw Shift+Tab before forwarding over SSH.
            Request::Permission(PermissionReq::SetMode { mode, .. }) => {
                let canon = crate::caps::canonical::from_native(AgentKind::Acp, mode)
                    .or_else(|| crate::caps::canonical::from_native(AgentKind::Claude, mode));
                if (canon == Some(crate::api::CanonicalMode::FullAccess)
                    || mode.trim() == super::model_mode::BYPASS)
                    && !allow_full
                {
                    return Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into());
                }
                if eff_access < crate::machines::MachineAccess::FullAccess {
                    let cap = crate::agent_permission::capped_choice(
                        eff_access,
                        PermissionChoice::FullAccess,
                    );
                    let check_mode = canon
                        .and_then(|c| crate::caps::canonical::to_native(AgentKind::Acp, c))
                        .unwrap_or(mode);
                    crate::caps::check_acp_mode_option(cap, check_mode)?;
                }
                Ok(request.clone())
            }
            Request::Chat(ChatReq::SendKeys { keys, .. })
            | Request::Session(SessionReq::AgentKeys { keys, .. })
                if eff_access < crate::machines::MachineAccess::FullAccess
                    && keys.iter().any(|k| k.eq_ignore_ascii_case("shift+tab")) =>
            {
                Err("caps_escalation_denied: change this session's mode from its mode list".into())
            }
            Request::Chat(ChatReq::SendText { text, .. })
                if eff_access < crate::machines::MachineAccess::FullAccess
                    && super::seats::has_shift_tab_seq(text) =>
            {
                Err("caps_escalation_denied: change this session's mode from its mode list".into())
            }
            Request::Machine(MachineReq::MachineStart { .. }) => {
                Err("machine_start is made by this core".into())
            }
            Request::Machine(MachineReq::Admit { .. }) => Err("admit is made by this core".into()),
            _ => Ok(request.clone()),
        }
    }
}
impl Settings {
    pub(super) fn remote_project(&self, alias: &str, local_project: &Path) -> Option<PathBuf> {
        let cfg = self.machines.get(alias)?;
        if let Some(p) = cfg.projects.get(local_project) {
            return Some(p.clone());
        }
        let canon = crate::machines::policy::canonical_local_path(local_project);
        cfg.projects
            .iter()
            .find(|(k, _)| crate::machines::policy::canonical_local_path(k) == canon)
            .map(|(_, v)| v.clone())
    }
}
impl Sessions {
    // v1a-06
    pub(crate) fn remote_authorize(
        &mut self,
        caller: Option<&crate::grants::Caller>,
        alias: &str,
        alias_cap: Option<u32>,
        request: &Request,
    ) -> Result<Request, String> {
        let access = self.machine_config(alias).access;
        let Some(caller) = caller else {
            return self.remote_authorize_owner(access, alias_cap, request);
        };
        crate::sessions::placement::check_caller_may_remote(self, &self.home, &caller.id)?;
        if matches!(
            request,
            Request::Machine(
                MachineReq::Health | MachineReq::Links | MachineReq::FolderProbe { .. }
            )
        ) {
            return Ok(request.clone());
        }
        if let Some(start) = crate::sessions::placement::inner_start_session(request) {
            crate::sessions::placement::check_start_may_remote(
                self,
                &self.home,
                Some(caller),
                start,
            )?;
        }
        let allow_full = crate::machines::policy::allow_full_access_unlocked(&self.home);
        let eff_access = effective_access(access, allow_full);
        let is_start = matches!(request, Request::Session(SessionReq::Start { .. }));
        let project = if let Request::Session(SessionReq::Start { session, .. }) = request {
            check_remote_start_project(self, alias, caller, session, access, allow_full)?
        } else if matches!(
            request,
            Request::Session(SessionReq::List | SessionReq::Snapshot)
        ) {
            (self.settings.remote_project(alias, &caller.project))
                .ok_or("remote project is not mapped for this caller")?
        } else {
            let id = if let Request::Approval(ApprovalReq::Answer { item, answer, .. }) = request {
                self.remote
                    .cache
                    .get(alias)
                    .into_iter()
                    .flatten()
                    .find(|s| s.pending.iter().any(|i| &i.id == item))
                    .map(|s| {
                        let mut decision =
                            s.pending.iter().find(|i| &i.id == item).unwrap().clone();
                        // The peer's card says what its session read; what the local caller read counts too.
                        decision.after_reading =
                            decision.after_reading.max(self.read_outside(&caller.id));
                        // As the forwarded caller's `permission_answers` below: off below Full access. The caller is a
                        // local session; only its exact folder's switch counts, not a linked repository's (fails closed).
                        crate::grants::check_answer(
                            &decision,
                            answer,
                            eff_access == crate::machines::MachineAccess::FullAccess
                                && self.settings.agent_answers_exact(&caller.project),
                        )
                        .map(|()| s.id.as_str())
                    })
                    .transpose()?
                    .ok_or("remote decision not found in grants")?
            } else {
                crate::grants::request_target(request).ok_or("remote operation not granted")?
            };
            if !self.remote_owned(caller, alias, id) {
                return Err("outside remote session grants".into());
            }
            self.remote
                .children
                .get(&(alias.into(), id.into()))
                .unwrap()
                .project
                .clone()
        };
        let after_reading = self.read_outside(&caller.id);
        let receipt = crate::machines::admission::start_receipt_of(request);
        let id = super::remote_lead::send_as(self, &caller.id, alias, receipt)?;
        let forwarded = Request::Machine(MachineReq::Forwarded {
            caller: crate::machines::Caller {
                id,
                project,
                // v1a-06; below Full access its children's permission questions go to the owner. The card-answering
                // meaning, still sent under its old name: an older peer core reads only that. The local caller's exact
                // folder only, as above. A caller that read outside content carries no yes (an answer, keys) to any
                // peer, an older one included.
                permission_answers: eff_access == crate::machines::MachineAccess::FullAccess
                    && self.settings.agent_answers_exact(&caller.project)
                    && after_reading.is_none(),
                after_reading,
                access: (is_start && eff_access != crate::machines::MachineAccess::FullAccess)
                    .then_some(eff_access),
            },
            request: Box::new(request.clone()),
        });
        Ok(if is_start {
            MachineReq::Admit {
                cap: alias_cap,
                start: Box::new(forwarded),
            }
            .into()
        } else {
            forwarded
        })
    }
    /// v1a-06: `session` is the caller's worker. `unsure`: the reply to a start with a receipt, or to one sent before the
    /// address was edited, does not say that by itself.
    pub(crate) fn remote_child(
        &mut self,
        alias: &str,
        caller: &crate::grants::Caller,
        session: &Session,
        unsure: bool,
    ) {
        if unsure {
            return super::remote_lead::ask_again(self, &caller.id, alias);
        }
        self.remote.children.insert(
            (alias.into(), session.id.clone()),
            crate::machines::Child {
                parent: caller.id.clone(),
                project: session.project.clone(),
            },
        );
    }
    // v1a-06: forwarding carries the LOCAL permission grant; never inherit remote user settings.
    fn remote_policy<T>(
        &mut self,
        caller: &crate::grants::Caller,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        // A permission answer is a Full access right: never while this Mac's own Allow Full access is off.
        let enabled = self
            .remote
            .callers
            .get(&caller.id)
            .is_some_and(|c| c.permission_answers)
            && super::settings::allow_full_access(&self.settings, &self.home);
        // v1a-23: keeps the V1A-04 rule for this caller id. Ticket 32: a start decides by the request's own `remote`
        // flag instead (`launch_as`, `start_granted`), so a local token call of that id is never started as remote.
        self.grants.remote.insert(caller.id.clone());
        let previous = self
            .settings
            .agent_answers
            .insert(caller.project.clone(), enabled);
        let result = f(self);
        if let Some(previous) = previous {
            self.settings
                .agent_answers
                .insert(caller.project.clone(), previous);
        } else {
            self.settings.agent_answers.remove(&caller.project);
        }
        result
    }
    // v1a-06
    pub(crate) fn check_remote_agent(
        &mut self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(), String> {
        self.remote_policy(caller, |s| s.check_agent(caller, request))
    }
    // v1a-06
    pub(crate) fn handle_remote_agent(
        &mut self,
        caller: &crate::grants::Caller,
        request: Request,
    ) -> Response {
        self.remote_policy(caller, |s| s.handle_agent(caller, request))
    }
}

#[cfg(test)]
#[path = "remote_policy_tests.rs"]
mod remote_policy_tests;
