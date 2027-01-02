//! Starting a session: the caller's launch, the start itself and the folder probes of a refused start.
use super::*;
pub(super) mod limit; // the highest mode of a start
#[path = "seat_private.rs"]
mod seat_private;
pub(crate) use crate::machines::admission::Admission;
use limit::{Held, names_above};
use seat_private::SeatSources;

pub(super) fn lineage_vaulted(sessions: &Sessions, id: &str) -> bool {
    let mut pending = vec![id];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(meta) = sessions.entry_meta(id) {
            if meta.skill_seat.as_ref().is_some_and(|seat| {
                seat.reason == "vault"
                    || seat
                        .pins
                        .keys()
                        .any(|name| crate::library::vault::restricted(&sessions.home, name))
            }) {
                return true;
            }
            pending.extend(meta.parent.as_deref());
            pending.extend(meta.side_parent.as_deref());
        }
        pending.extend(sessions.grants.parents.get(id).map(String::as_str));
    }
    false
}

/// The running lead `key` (a session or a teammate) and its mode, for a seat that the core starts under it. None for the
/// user's own Shell tab, as in `Sessions::set_starter`.
pub(super) fn lead_mode(
    sessions: &Sessions,
    key: Option<&str>,
) -> Option<(String, PermissionChoice)> {
    let id = sessions.legacy_role_seat(key?)?;
    let line = limit::line_above(sessions, &id)?;
    let mode = limit::limit_of(sessions, &line);
    Some((id, mode))
}

/// The mode session `meta` runs in: what its start words state until its footer shows one, else the last one seen.
/// None when it is not known.
pub(super) fn own_mode_of(meta: &Session) -> Option<PermissionChoice> {
    // What an ACP agent reports is in `start_mode`. A row without it is older than that, so its mode is not known.
    if meta.kind == AgentKind::Acp {
        return meta.start_mode;
    }
    meta.start_mode.or_else(|| {
        crate::caps::canonical::from_native(meta.kind, meta.ran_mode.as_deref()?)
            .map(crate::caps::canonical::to_choice)
    })
}

/// `mode` as Claude's `--permission-mode` takes it.
fn mode_word(mode: PermissionChoice) -> &'static str {
    crate::caps::canonical::from_choice(mode)
        .and_then(|mode| crate::caps::canonical::to_native(AgentKind::Claude, mode))
        .unwrap_or("manual")
}

impl Launch {
    fn restrict_to_vault(&mut self) {
        self.runtime.vaulted = true;
        self.read_only = true;
        self.no_mcp = true;
    }

    // The guard must be disarmed before any fallible check under the registry
    // lock. A committed worker consumes one timestamp and needs no second gate.
    pub(crate) fn commit_slot(
        &self,
        sessions: &mut Sessions,
        guard: &mut crate::machines::admission::SlotGuard<'_>,
        cap: Option<u32>,
        caller: Option<&crate::grants::Caller>,
    ) -> Result<(), String> {
        guard.commit(sessions, cap)?;
        if let Some(caller) = caller {
            sessions.check_depth(&caller.id)?;
        }
        sessions.charge_worker(self, caller.map(|c| c.id.as_str()), true)
    }

    pub(crate) fn start_as(
        &self,
        sessions: &mut Sessions,
        parent: Option<&str>,
        admission: Admission<'_>,
    ) -> Result<Session, String> {
        sessions.start_with_admission(self, parent, admission)
    }

    pub(crate) fn replace(&self, sessions: &mut Sessions, old: &str) -> Result<Session, String> {
        let session = self.start_as(sessions, Some(old), Admission::Replacement(old))?;
        if let Some(parent) = &session.parent {
            sessions.set_core_parent(&session.id, parent);
        }
        Ok(session)
    }
}

impl Sessions {
    fn ran_read_only(&self, runs: &[String]) -> Result<bool, String> {
        let seats = || crate::ledger::Ledger::open(&self.home).seats_read_only(runs);
        Ok(runs.iter().any(|id| self.launched_read_only(id)) || seats()?)
    }
    pub fn launch(&self, start: StartSession) -> Launch {
        let project = fs::canonicalize(&start.project).ok();
        let runs = self.entries.values().filter(|e| {
            limit::continues(&start, &e.meta) && Some(&e.meta.project) == project.as_ref()
        });
        let prior = runs.clone().next();
        let conversation_running = runs.into_iter().any(|e| {
            e.meta.state == SessionState::Running || e.pty.as_ref().is_some_and(Pty::agent_running)
        });
        let start_resume_cwd = prior.map(|e| e.meta.cwd.clone()).filter(|cwd| cwd.is_dir());
        let resume_config = prior.map(|e| e.meta.config_dir.clone()); // v2-2b
        let ran_mode = prior.and_then(|e| e.meta.ran_mode.clone());
        let teammate = prior.and_then(|e| e.meta.teammate.clone());
        let (grants_bot, parent_grants) = launch_grants_lineage(self, prior, &teammate, &start);
        let no_mcp = prior.is_some_and(|e| e.meta.no_mcp); // a resume keeps it, as `home_lock`
        let hands_requested = prior.is_some_and(|e| e.meta.reach.is_some_and(|r| r.hands));
        let home_lock = prior
            .into_iter()
            .chain(side_parent(&start).and_then(|p| self.entries.get(&p)))
            .any(|e| e.meta.home_lock);
        // MF-4: a resumed conversation that ran read-only (by its launch or its seats) resumes read-only, so its ACP
        // file writes stay refused and, with `orch.seatbelt` on, `prepare` wraps it in Seatbelt again.
        let prior_runs = prior_resume_runs(&self.entries, &start, project.as_ref());
        let ran = self.ran_read_only(&prior_runs);
        let read_only = *ran.as_ref().unwrap_or(&true);
        let mut runtime = super::launch::runtime_of_prior(&self.home, prior.map(|e| &e.meta));
        runtime.unread = ran.err();
        runtime.vaulted |= side_parent(&start).is_some_and(|id| lineage_vaulted(self, &id))
            || prior_runs.iter().any(|id| lineage_vaulted(self, id));
        let inherited_machine_cap = prior_machine_access(&self.entries, &prior_runs);
        let mut limit = Held::in_place_of(None);
        limit.read(self, &start, project.as_deref().unwrap_or(&start.project));
        limit.typed = limit::typed(&start);
        Launch {
            limit,
            routing: None,
            home: self.home.clone(),
            settings: self.settings.clone(),
            start,
            id: String::new(),
            project: PathBuf::new(),
            cwd: PathBuf::new(),
            version: None,
            version_probe: Default::default(), // V1A-89
            worktree_created: WorktreeCreated::None,
            committed: false,
            codex_read_only: None,
            codex_hooks_clear: None,
            codex_listed: None,
            codex_asked: None,
            checkout_key: None,
            worktree_keys: BTreeMap::new(),
            readonly_sandbox: None,
            daily_sandbox: None,
            grant_source_ids: prior_runs,
            inherited_folders: prior.map(|e| e.meta.folders.clone()).unwrap_or_default(),
            codex_seat_key: prior.map(|e| e.meta.artifacts.clone().unwrap_or(e.meta.id.clone())),
            conversation_running,
            seat_home_made: None,
            ultracode: None,
            // v1a-09: a resumed conversation lives in the folder it ran in (a worktree), not the project's.
            folder: None,
            resume_cwd: start_resume_cwd,
            start_commit: None, // v1b-11
            config: None,       // v2-2a
            resume_config,      // v2-2b
            carry_from: None,
            account: None,        // v2-2b
            without_hooks: false, // v2-5b
            no_history: false,
            account_tab: false,
            owner: false,
            owner_terminal: false,
            machine: None,
            inherited_machine_cap,
            home_lock,
            home_mode: None,
            no_mcp: no_mcp || runtime.vaulted,
            explicit_no_mcp: false,
            read_only: read_only || runtime.vaulted,
            keep_open: false,
            hands_requested,
            hands_carried: false,
            permission: vec![],
            ran_mode,
            command: None,
            approved_args: vec![],
            bypass_disabled: false,
            env: BTreeMap::new(),
            origin: None,
            teammate,
            grants_bot,
            parent_grants,
            effective_grants: None,
            isolated_codex_home: None,
            session_preset_mcp: Vec::new(),
            hat: None,
            runtime,
            handoff_skills_cap: None,
            strict_acp_mode_ceiling: None,
            own_auto_fresh: false,
        }
    }
    /// ACCOUNTPICK: a session caller (token or remote) starts sessions on its own session's account only: none given
    /// means the caller's; another label is refused before anything is created. The owner (`None`) picks any; none
    /// given means the owner's default (ticket 1126).
    /// `remote`: as in `start_granted`.
    pub(crate) fn launch_as(
        &self,
        caller: Option<&crate::grants::Caller>,
        start: StartSession,
        remote: bool,
    ) -> Result<Launch, String> {
        self.launch_as_inner(caller, start, remote, true)
    }

    /// `task review` launch: carries caller token origin, Home lock, design hold, and account rules while
    /// delegating depth enforcement to the reviewer's parent (`coord`/lead) rather than a max-depth writer (§2.2).
    pub(crate) fn launch_as_review(
        &self,
        caller: Option<&crate::grants::Caller>,
        start: StartSession,
        remote: bool,
    ) -> Result<Launch, String> {
        self.launch_as_inner(caller, start, remote, false)
    }

    fn launch_as_inner(
        &self,
        caller: Option<&crate::grants::Caller>,
        mut start: StartSession,
        remote: bool,
        check_caller_depth: bool,
    ) -> Result<Launch, String> {
        if let Some(caller) = caller {
            // ORCH-2 K7 (§2.3): depth fence (orch.depth, 1..=6, default 3) blocks runaway spawn trees
            // including resumed starts (`start.resume.is_some()`).
            if check_caller_depth && start.kind != AgentKind::Shell {
                self.check_depth(&caller.id)?;
            }
            // Design first (project_notes.rs): no seat of the place starts until the user approves a direction.
            crate::project_notes::hold_for(self, &caller.id, &start.project)?;
            let own = self.caller_account(caller, remote);
            match &start.account {
                Some(label)
                    if Some(label) != own.as_ref()
                        && Some(label) != self.place_account(caller, remote).as_ref()
                        && Some(label)
                            != self.default_account(start.kind, remote).flatten().as_ref()
                        && !self.lead_any(caller, remote) =>
                {
                    return Err("a session can start sessions only on its own account".into());
                }
                // Ticket 451 (security look, reproduced): naming its own account on a resume would carry a conversation
                // that ran on another account into the caller's. Only the owner continues a conversation elsewhere.
                Some(_)
                    if start.resume.as_ref().is_some_and(|id| {
                        self.entries
                            .values()
                            .any(|e| e.meta.owns_agent_session_id(id) && e.meta.account != own)
                    }) =>
                {
                    return Err("a session can start sessions only on its own account".into());
                }
                // A resume keeps the account it ran on; `start_granted` checks that it is the caller's.
                // V2-4a (needs 87): an ACP session has no account.
                // Ticket 1126: a new one starts on its place's account (1120) where its agent has one by that label,
                // else on the owner's default (an explicit "Your own" is no label), else on the caller's own.
                None if !matches!(start.kind, AgentKind::Shell | AgentKind::Acp)
                    && start.resume.is_none() =>
                {
                    let agent = crate::accounts::agent_of(start.kind);
                    start.account = self
                        .place_account(caller, remote)
                        .filter(|l| {
                            agent.is_some_and(|a| {
                                crate::accounts::folder_by_label(&self.home, a, l).is_ok()
                            })
                        })
                        .map(Some)
                        .or_else(|| self.default_account(start.kind, remote))
                        .unwrap_or(own);
                }
                _ => {}
            }
        } else if start.account.is_none()
            && start.resume.is_none()
            && !matches!(start.kind, AgentKind::Shell | AgentKind::Acp)
        {
            // Codex security look P2 (1126 round 3): the owner's start with no account named (`session start`, a
            // schedule, a team start) takes the status bar's pick too. The window names its account itself.
            start.account = self.default_account(start.kind, remote).flatten();
        }
        self.check_side_resume(&start)?;
        let mut launch = self.launch(start);
        if launch.runtime.vaulted || caller.is_some_and(|c| lineage_vaulted(self, &c.id)) {
            if remote || matches!(launch.start.kind, AgentKind::Shell | AgentKind::Acp) {
                return Err(crate::library::plan::REFUSED.into());
            }
            launch.restrict_to_vault();
        }
        launch.runtime.managed |= caller.is_some();
        launch.origin = caller.and_then(|c| self.token_of(c));
        // Ticket 1002 lane 1 (check MUST 1): a session a locked one starts, in any folder, is locked too.
        launch.home_lock |= caller
            .and_then(|c| self.entries.get(&c.id))
            .is_some_and(|e| e.meta.home_lock);
        if let Some(caller) = caller {
            launch.own_auto_fresh = launch.start.resume.is_none() && !launch.is_acp_side_chat();
            if launch.start.resume.is_some() && (launch.hands_requested || launch.hands_carried) {
                return Err(
                    "caps_escalation_denied: only the owner can resume a hands session".into(),
                );
            }
            if launch.grants_bot.is_none() {
                launch.grants_bot = lineage_bot_id(self, &caller.id);
            }
            if let Some(caller_grants) = parent_effective_grants(self, &caller.id) {
                merge_parent_grants(&mut launch.parent_grants, caller_grants);
            }
            // The runs that it continues give it no parent, but their leads count.
            let leads = std::mem::take(&mut launch.limit.leads);
            launch.limit = Held::in_place_of(None);
            launch.limit.leads = leads;
            // For a review, `review.rs` names the parent right before the start.
            launch.limit.named = Some(Some(caller.id.clone()));
            self.set_starter(&mut launch, &caller.id, remote)?;
        }
        Ok(launch)
    }
    /// Holds an agent's child to the mode of the session on this Mac that starts it and of each run above that one, and
    /// refuses an argument above it. The user's own Shell tab, a token and a session on another Mac have no mode here:
    /// they start as before.
    fn set_starter(&self, launch: &mut Launch, caller: &str, remote: bool) -> Result<(), String> {
        if !remote {
            launch.limit.lead(self, Some(caller));
        }
        let held = !remote && launch.start.kind != AgentKind::Shell;
        let Some(meta) = self.resolve_lineage_meta(caller).filter(|_| held) else {
            return Ok(());
        };
        let mode = self.own_mode(&meta.id);
        launch.hold(self);
        let cap = launch.limit.cap;
        let Some(flag) = names_above(launch.start.kind, &launch.start.args, cap) else {
            return Ok(());
        };
        let own = mode_word(cap);
        let whose = match mode {
            Some(mode) if mode != cap => "the mode of your lead",
            _ => "your own mode",
        };
        let mut refusal = format!(
            "caps_escalation_denied: {flag} is above {whose}, {own}. Name {own}, or leave the mode out."
        );
        if mode.is_none() {
            refusal += " Your own mode is not known, so it counts as manual.";
        }
        Err(refusal)
    }
    /// The mode session `id` runs in: what its start words state until its footer shows one, else the last one
    /// seen. None when it is not known.
    fn own_mode(&self, id: &str) -> Option<PermissionChoice> {
        own_mode_of(self.entry_meta(id)?)
    }
    /// The highest mode in which a start that goes on for session `id` may begin. None when it is not known.
    fn last_mode(&self, id: &str) -> Option<PermissionChoice> {
        let row = self.entry_meta(id)?;
        match row.kind {
            AgentKind::Acp => row.next_mode.or(row.start_mode).or_else(|| {
                crate::caps::canonical::from_native(row.kind, row.ran_mode.as_deref()?)
                    .map(crate::caps::canonical::to_choice)
            }),
            _ => self.own_mode(id),
        }
    }
    fn check_side_resume(&self, start: &StartSession) -> Result<(), String> {
        if let Some(resume) = &start.resume
            && self
                .entries
                .values()
                .any(|entry| entry.meta.side_chat && entry.meta.owns_agent_session_id(resume))
        {
            return Err("Side chat is temporary; open a new side chat".into());
        }
        Ok(())
    }
    pub fn start(&mut self, launch: &Launch) -> Result<Session, String> {
        let kind = if launch.teammate.is_some() {
            Admission::Worker
        } else {
            Admission::Tab
        };
        self.start_with_admission(launch, None, kind)
    }

    pub(crate) fn start_with_parent(
        &mut self,
        launch: &Launch,
        parent: Option<&str>,
    ) -> Result<Session, String> {
        self.start_with_admission(launch, parent, Admission::Worker)
    }

    // Return whether a durable worker marker is needed, independently of
    // whether this launch consumes a new slot.
    fn admit_delegation(
        &mut self,
        launch: &Launch,
        parent: Option<&str>,
        admission: Admission<'_>,
    ) -> Result<bool, String> {
        use crate::machines::admission;
        if launch.start.kind == AgentKind::Shell {
            return Ok(false);
        }
        match admission {
            Admission::Tab => return Ok(false),
            Admission::Replacement(old) => {
                return Ok(self
                    .entries
                    .get(old)
                    .is_some_and(|e| admission::is_worker_entry(&e.meta, true)));
            }
            Admission::Reserved => return Ok(false),
            Admission::Worker | Admission::PlainChild => {}
        }
        if let Some(id) = parent {
            self.check_depth(id)?;
        }
        let cap = admission::effective_cap(&self.home, None)?;
        admission::check_commit_slot(self, cap)?;
        let depth_ok = matches!(admission, Admission::PlainChild)
            || parent.is_none_or(|p| self.session_depth(p) < 2);
        self.charge_worker(launch, parent, depth_ok)?;
        Ok(true)
    }

    fn charge_worker(
        &self,
        launch: &Launch,
        parent: Option<&str>,
        depth_ok: bool,
    ) -> Result<(), String> {
        let place = parent
            .and_then(|p| self.session_place(p).ok())
            .unwrap_or_else(|| launch.project.clone());
        crate::ledger::Ledger::open(&self.home).admit_place_start(&place, depth_ok, queue::now_ms())
    }

    fn start_with_admission(
        &mut self,
        launch: &Launch,
        parent: Option<&str>,
        admission: Admission<'_>,
    ) -> Result<Session, String> {
        // Ticket 1122 B: a start served after the Stop (the window's, in the stop's wake) spawned a holder the stopped
        // core never stops; it outlived the core and wrote into the data folder.
        if self.stopped() {
            return Err("core is stopping; nothing starts".into());
        }
        if let Some(why) = &launch.runtime.unread {
            return Err(why.clone());
        }
        let start = |s: &mut Self| s.start_admitted(launch, parent, admission);
        match self.resumed_lead(launch)? {
            Some(old) => super::wake::restarts(self, &old, &launch.id, start),
            None => start(self),
        }
    }

    /// The Lead whose conversation the user, or a schedule of its bot, continues: the start takes its row away. A closed
    /// Lead gave the role up. One from before `/clear` does not know what the Lead did since, so it is refused. The start
    /// itself refuses a conversation that still runs, and a side chat.
    fn resumed_lead(&mut self, launch: &Launch) -> Result<Option<String>, String> {
        if !launch.runtime.pressed || launch.start.resume.is_none() {
            return Ok(None);
        }
        self.refresh()?; // an agent can have ended a moment ago
        let ledger = crate::ledger::Ledger::open(&self.home);
        let mut lead = None;
        for id in self.prior_runs(&launch.start, &launch.project) {
            let row = &self.entries[&id].meta;
            if row.state == SessionState::Running || row.side_chat {
                return Ok(None);
            }
            let same_bot = launch.teammate.is_none() || launch.teammate == row.teammate;
            if same_bot && row.state != SessionState::Closed && ledger.leads(&id)? {
                if row.agent_session_id != launch.start.resume {
                    return Err("This is an earlier conversation of the Lead; resume its last one, or close the Lead first.".into());
                }
                lead.get_or_insert(id);
            }
        }
        Ok(lead)
    }

    fn start_admitted(
        &mut self,
        launch: &Launch,
        parent: Option<&str>,
        admission: Admission<'_>,
    ) -> Result<Session, String> {
        self.check_side_resume(&launch.start)?;
        let (command, account) = self.start_checks(launch)?; // claude_modes.rs, also a restart's before it stops
        self.refresh()?; // also what an ACP lead reported about its mode
        // Ticket 286 S3: the parent's agent, not its row: never from a shell left after the agent quit
        // or an unattached ACP row with no live process.
        if let Some(parent) = side_parent(&launch.start)
            && !self
                .entries
                .get(&parent)
                .is_some_and(|e| e.side_parent_attached() && self.agent_running(e))
        {
            return Err("Side chat parent is not running".into());
        }
        // Ticket 1002 lane 1: a Home seat, or a session a locked one started, runs only as a Claude start with the lock
        // `prepare` built; a path that skipped it is refused here, under the lock that starts.
        check_home_lock_present(&self.home, launch)?;
        launch.full_access_still_on(self)?;
        let reach = self.derive_start_reach(launch, parent)?;
        if !matches!(admission, Admission::Replacement(_)) {
            super::launch_plan::kind_still(launch)?;
        }
        super::launch_plan::bind(self, launch, reach)?;
        super::launch_plan::verify_scope(launch)?;
        if let Some(old) = launch.goes_on_for() {
            super::memory::keep_outside(self, old, &launch.id)?;
        }
        let browser_epoch = self.derive_start_browser_epoch(launch, parent, reach);
        if launch.start.kind == AgentKind::Acp {
            // MF-2: an ACP resume takes its seats back too, so one writer per task holds across it as for Claude.
            self.resume_gate(&launch.start, &launch.project)?;
            let worker = self.admit_delegation(launch, parent, admission)?;
            let mut session = self.spawn_acp(launch)?; // V2-4a
            self.apply_launch_flags(&mut session, launch, worker);
            self.record_start_reach(&mut session, reach, browser_epoch, false);
            self.reset_owner_breaker(launch, admission);
            return Ok(session);
        }
        admit_pty(self, None)?;
        let restored = self.resume_gate(&launch.start, &launch.project)?;
        let worker = self.admit_delegation(launch, parent, admission)?;
        let mut start = restored.unwrap_or_else(|| launch.start.clone());
        let (mut words, _, links) = launch.settled(self, &start.args);
        start.args = std::mem::take(&mut words.args);
        let mut session = self.spawn(
            &launch.id,
            &launch.project,
            &launch.cwd,
            &start,
            launch.version.clone(),
            launch.start_commit.clone(), // v1b-11
            launch.config.as_ref(),      // v2-2a
            account,                     // v2-2b
            launch.without_hooks,        // v2-5b
            launch.no_history,
            launch.account_tab,
            &words.permission,
            launch.bypass_disabled,
            command.as_ref(),
            &words.approved_args,
            &launch.env,
            launch.origin.clone(),
            // The last step can have made the sandbox read-only.
            (launch.codex_read_only)
                .map(|ro| ro || crate::codex_sandbox::stated(&words.permission) == Some(true)),
            launch.codex_hooks_clear,
            launch.codex_listed,
            (words.home_mode).filter(|_| launch.start.kind == AgentKind::Claude),
            launch.no_mcp,
            launch.owner || launch.owner_terminal, // ticket 1008 round 2
            parent.map_or(launch.owner || launch.runtime.pressed, |id| {
                launch.limit.follows.as_deref() == Some(id)
            }),
            parent,
            launch.ultracode,
            launch.codex_asked.as_ref(),
            launch.readonly_sandbox.as_ref(),
            launch.daily_sandbox.as_ref(),
            launch.teammate.as_deref(),
            launch.effective_grants.as_ref(),
            launch.isolated_codex_home.as_deref(),
            (&launch.runtime, links, reach, browser_epoch),
        )?;
        self.apply_launch_flags(&mut session, launch, worker);
        let strict = seat_private::launch_strict(launch);
        self.record_start_reach(&mut session, reach, browser_epoch, strict);
        if let Some(entry) = self.entries.get_mut(&session.id) {
            if let Some(Ok(key)) = &launch.checkout_key {
                entry.checkout_key = Some(key.clone());
            }
            entry.readonly_sandbox = launch.readonly_sandbox.clone();
            entry.daily_sandbox = launch.daily_sandbox.clone();
        }
        self.entry(&session.id)?.version_probe = launch.version_probe.take(); // V1A-89
        if launch.start.resume.is_some() {
            self.merge_yes_on_resume(&session.id);
        }
        self.reset_owner_breaker(launch, admission);
        // Look 11-17 v3 P5: a resume knows its mode before Claude draws its footer.
        self.entry(&session.id)?.meta.ran_mode = words.ran_mode.clone(); // Ticket 991 (B6 chip): Codex draws no footer to read it from again, so it is stored now.
        if launch.start.kind == AgentKind::Codex && words.ran_mode.is_some() {
            self.save_start_mode(&session.id);
            let meta = self.entry(&session.id)?.meta.clone();
            return Ok(self.snapshot_session(&meta));
        }
        Ok(session)
    }
    fn save_start_mode(&self, id: &str) {
        if let Err(e) = self.save() {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Settings,
                format_args!("start {id}: permission mode not saved: {e}"),
            );
        }
    }
    fn record_machine_access(&mut self, id: &str, launch: &Launch) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        let next = match (
            entry.meta.machine_access,
            launch
                .capped()
                .or_else(|| launch.effective_machine_access()),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if next != entry.meta.machine_access {
            entry.meta.machine_access = next;
            if let Err(e) = self.save() {
                crate::digest::faults::record(
                    &self.home,
                    crate::digest::faults::Place::Settings,
                    format_args!("start {id}: machine access not saved: {e}"),
                );
            }
        }
    }
    fn entry_meta(&self, id: &str) -> Option<&Session> {
        self.entries.get(id).map(|e| &e.meta).or_else(|| {
            self.close_hold
                .closing
                .as_ref()
                .filter(|c| c.entry.meta.id == id)
                .map(|c| &c.entry.meta)
        })
    }
    fn inferred_parent_reach(meta: &Session) -> Option<crate::caps::Reach> {
        if meta.kind == AgentKind::Shell {
            // Only reached when a parented Shell's ancestor is gone or cyclic: fail closed.
            return meta.parent.as_ref().map(|_| crate::caps::Reach::default());
        }
        Some(meta.reach.unwrap_or(crate::caps::Reach {
            private: !meta.no_mcp,
            web: crate::caps::WebReach::None,
            hands: false,
        }))
    }
    /// Resolves a lineage id to its governing non-Shell ancestor. An owner-opened Shell tab
    /// (`parent == None`) is excluded, while an agent-spawned Shell walks up `meta.parent` (and
    /// fails closed on a missing or cyclic ancestor so a Shell hop can never escape Reach).
    fn resolve_lineage_meta(&self, id: &str) -> Option<&Session> {
        let mut cur = self.entry_meta(id)?;
        let mut seen = Vec::new();
        while cur.kind == AgentKind::Shell {
            let parent_id = cur.parent.as_deref()?;
            if seen.contains(&cur.id.as_str()) || seen.len() >= 16 {
                return Some(cur);
            }
            seen.push(cur.id.as_str());
            let Some(next) = self.entry_meta(parent_id) else {
                return Some(cur);
            };
            cur = next;
        }
        Some(cur)
    }
    fn lineage_metas(&self, launch: &Launch, parent: Option<&str>) -> Vec<&Session> {
        let mut metas = Vec::new();
        let mut push_id = |id: &str| {
            if let Some(meta) = self.resolve_lineage_meta(id)
                && !metas.iter().any(|m: &&Session| m.id == meta.id)
            {
                metas.push(meta);
            }
        };
        if let Some(id) = parent {
            push_id(id);
        }
        if let Some(side) = side_parent(&launch.start) {
            push_id(&side);
        }
        for id in self.prior_runs(&launch.start, &launch.project) {
            push_id(&id);
        }
        if let Some(resume) = launch.start.resume.as_ref()
            && let Some(c) = self.close_hold.closing.as_ref()
            && c.entry.meta.kind == launch.start.kind
            && c.entry.meta.owns_agent_session_id(resume)
            && c.entry.meta.project == launch.project
        {
            push_id(&c.entry.meta.id);
        }
        metas
    }
    fn effective_browser_reach(&self, id: &str) -> crate::caps::Reach {
        self.entry_meta(id)
            .and_then(|m| m.reach)
            .or_else(|| {
                let ledger = crate::ledger::Ledger::open(&self.home);
                let task = ledger.of_seat(id)?;
                let seat = task.seats.iter().find(|s| s.session == id)?;
                let place = ledger.place(&task.place);
                Some(
                    crate::caps::of_seat_with_features(seat, &place, &self.settings.features).reach,
                )
            })
            .unwrap_or_default()
    }
    /// Authoritative in-memory Reach check for browser verbs on `id` when `life.reach` is `"on"`.
    pub(crate) fn check_browser_reach(&self, id: &str) -> Result<(), String> {
        let meta = self.entry_meta(id);
        let entry_reach = meta.and_then(|m| m.reach);
        let on = self.reach_enabled();
        if !on && entry_reach.is_none() {
            return Ok(());
        }
        let reach = self.effective_browser_reach(id);
        // The record was judged at start; a private source that appeared since is judged now. With reach off, a bot
        // seat's stored reach is checked as before reach isolation (no re-check, no agent browser rule).
        let source = meta
            .filter(|_| on && entry_reach.is_some())
            .and_then(|m| self.private_source(&SeatSources::of_meta(m, &self.home)));
        crate::browser::check_reach_with_source(true, reach, source.clone())?;
        if let Some(src) = source.filter(|_| !reach.private) {
            return Err(format!(
                "reach_denied: a private connector or server appeared since this seat started ({src}); start a new seat"
            ));
        }
        if on
            && reach.web == crate::caps::WebReach::Sealed
            && !crate::browser::agent_default_is_sealed(&self.settings.features)
        {
            return Err("reach_denied: the agent browser now holds your logins, and this seat started with the sealed browser; start a new seat".into());
        }
        Ok(())
    }
    fn has_space_profile_pick(&self, session_id: &str) -> bool {
        self.settings
            .features
            .get("browser.space_profiles")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .any(|row| {
                row.as_array()
                    .and_then(|a| a.first())
                    .and_then(serde_json::Value::as_str)
                    == Some(session_id)
            })
    }
    pub(crate) fn derive_start_browser_epoch(
        &self,
        launch: &Launch,
        parent: Option<&str>,
        reach: Option<crate::caps::Reach>,
    ) -> Option<u64> {
        let crate::caps::WebReach::Named(key) = reach?.web else {
            return None;
        };
        if self.has_space_profile_pick(&launch.id) {
            return None;
        }
        let lineage = self.lineage_metas(launch, parent);
        let bot_id = effective_bot_id(launch, &lineage)?;
        let active = crate::browser::active_bot_profile_ref(&self.settings.features, bot_id)?;
        (crate::caps::ProfileKey::from_id(&active.id) == key).then_some(active.epoch)
    }
    /// Authorizes an agent caller for `browser_run`, returning its session id and any active Named Bot Profile.
    pub(crate) fn authorize_browser_caller(
        &self,
        caller: &crate::grants::Caller,
    ) -> Result<(String, Option<crate::browser::ProfileRef>), String> {
        // Ticket 573: a browser space is a session's; no token has one, nor a token session (round 5).
        if self.token_of(caller).is_some() {
            return Err("operation not granted".into());
        }
        // Locked Home seats have no open browser; only a bound Named Bot Profile with an active epoch passes.
        if self.locked(&caller.id) {
            if !self.reach_enabled() {
                return Err("the chief of staff's seat has no browser in v1".into());
            }
            return match self.resolve_browser_dispatch(&caller.id) {
                Ok(Some(profile)) => Ok((caller.id.clone(), Some(profile))),
                Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::ProfileRevoked) => {
                    Err(e)
                }
                _ => Err("the chief of staff's seat has no browser in v1".into()),
            };
        }
        let profile = self.resolve_browser_dispatch(&caller.id)?;
        Ok((caller.id.clone(), profile))
    }

    /// Authoritative in-memory Reach and Named Bot Profile check for browser verbs on `id`.
    /// Returns `Ok(Some(ProfileRef))` for a bot-bound seat whose binding and monotonic epoch are still active,
    /// `Ok(None)` for a non-bound seat permitted by Reach, or `Err(...)` (`reach_denied:` / `profile_revoked:`).
    pub(crate) fn resolve_browser_dispatch(
        &self,
        id: &str,
    ) -> Result<Option<crate::browser::ProfileRef>, String> {
        let meta = self.entry_meta(id);
        let bound_epoch = meta.and_then(|m| m.browser_epoch);
        let teammate = meta.and_then(|m| m.teammate.as_deref());

        if let Some(expected_epoch) = bound_epoch {
            let Some(bot_id) = teammate else {
                return Err(format!(
                    "{} session lost its bot identity for browser profile binding",
                    crate::browser::PROFILE_REVOKED_PREFIX
                ));
            };
            let Some(active) =
                crate::browser::active_bot_profile_ref(&self.settings.features, bot_id)
            else {
                return Err(format!(
                    "{} browser profile binding for this bot was revoked or disabled",
                    crate::browser::PROFILE_REVOKED_PREFIX
                ));
            };
            if active.epoch != expected_epoch {
                return Err(format!(
                    "{} browser profile binding changed (epoch {} != {}); start a new seat to use the updated binding",
                    crate::browser::PROFILE_REVOKED_PREFIX,
                    active.epoch,
                    expected_epoch
                ));
            }
            if let Some(reach) = meta.and_then(|m| m.reach) {
                match reach.web {
                    crate::caps::WebReach::Named(k)
                        if k == crate::caps::ProfileKey::from_id(&active.id) => {}
                    _ => {
                        return Err(format!(
                            "{} browser profile binding no longer matches this seat's reach",
                            crate::browser::PROFILE_REVOKED_PREFIX
                        ));
                    }
                }
            }
            return Ok(Some(active));
        }

        self.check_browser_reach(id)?;

        if self.reach_enabled() {
            let reach = self.effective_browser_reach(id);
            if let crate::caps::WebReach::Named(k) = reach.web {
                let bot_bindings = crate::browser::stored_bot_profiles(&self.settings.features);
                let is_bot_bound_profile =
                    |pid: &str| bot_bindings.values().any(|b| b.profile_id == pid);
                let backed_by_space_pick = crate::browser::space_profile_pick_id(
                    &self.settings.features,
                    id,
                )
                .is_some_and(|pid| {
                    !is_bot_bound_profile(&pid) && crate::caps::ProfileKey::from_id(&pid) == k
                });
                if backed_by_space_pick {
                    return Ok(None);
                }
                let has_bot_binding = teammate.is_some_and(|b| bot_bindings.contains_key(b));
                let backed_by_default = !reach.private
                    && !has_bot_binding
                    && crate::browser::default_named_profile_id(&self.settings.features)
                        .is_some_and(|pid| {
                            !is_bot_bound_profile(&pid)
                                && crate::caps::ProfileKey::from_id(&pid) == k
                        });
                // The legacy shared store: the app opens it by its own rule, with no binding to check.
                let shared = !crate::browser::agent_default_is_sealed(&self.settings.features)
                    && k == crate::caps::shared_store_key();
                if backed_by_default || shared {
                    return Ok(None);
                }
                return Err(format!(
                    "{} browser profile binding for this seat is missing an active epoch or was revoked",
                    crate::browser::PROFILE_REVOKED_PREFIX
                ));
            }
        }

        Ok(None)
    }
    /// Drops any queued browser jobs whose bot binding, epoch, or hosts allowlist changed,
    /// and wakes the app's poll so stale bound views close immediately.
    pub(crate) fn notify_browser_bindings_changed(&self) {
        crate::browser::revoke_stale_jobs(&self.home, |job| {
            let Some(ref expected) = job.profile else {
                return true;
            };
            match self.resolve_browser_dispatch(&job.space) {
                Ok(Some(cur)) => {
                    cur.id == expected.id
                        && cur.epoch == expected.epoch
                        && cur.hosts == expected.hosts
                }
                _ => false,
            }
        });
    }
    /// The core's user home for the private check; `None` when it cannot be checked (`core_user_home`).
    pub(super) fn mcp_user_home(&self) -> Option<PathBuf> {
        #[cfg(test)]
        let var = None;
        #[cfg(not(test))]
        let var = std::env::var_os("HOME");
        core_user_home(var, &self.settings.user_home)
    }
    /// The core's own `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. Tests see none, as `mcp_user_home` sees the test's home: a
    /// test run from a seat on an account inherits that account's folder, which no test may read.
    fn mcp_core_config_var(&self, kind: AgentKind) -> Option<std::ffi::OsString> {
        #[cfg(test)]
        {
            let _ = kind;
            None
        }
        #[cfg(not(test))]
        {
            std::env::var_os(crate::accounts::variable(crate::accounts::agent_of(kind)?))
        }
    }
    /// Derives and clamps `Reach` on the start path when `life.reach` is `"on"`.
    pub(crate) fn derive_start_reach(
        &self,
        launch: &Launch,
        parent: Option<&str>,
    ) -> Result<Option<crate::caps::Reach>, String> {
        if launch.runtime.vaulted {
            return Ok(Some(crate::caps::Reach::default()));
        }
        let lineage = self.lineage_metas(launch, parent);
        let bot_id = effective_bot_id(launch, &lineage);
        let bot_reach = match bot_id {
            Some(id) => crate::team::reach::load(&self.home, id)?,
            None => None,
        };
        let (wants_hands, allow_hands) = resolve_hands_launch(launch, &lineage, bot_reach);
        // With reach off only a bot's stored reach (or explicit Hands seat) is applied, and never to a shell (as before reach isolation).
        if !self.reach_enabled()
            && ((bot_reach.is_none() && !wants_hands) || launch.start.kind == AgentKind::Shell)
        {
            // Not judged again: with reach off each session with MCP servers counts as private.
            let kept = launch.limit.reach_now(self);
            return Ok(kept.map(|r| crate::caps::Reach { hands: false, ..r }));
        }
        let in_home = launch.home_lock || crate::home_lock::in_home(&self.home, &launch.cwd);
        let (private_src, private_mcp) = self.start_private(launch, in_home);
        let (wants_bot_private, allow_private) =
            resolve_private_bot_launch(launch, &lineage, bot_reach);
        let effective_private = private_mcp || wants_bot_private;
        // The legacy shared store holds the owner's logins: an owner choice, recorded as that store, never as sealed.
        let shared =
            !effective_private && !crate::browser::agent_default_is_sealed(&self.settings.features);
        let owner_pick = (!in_home && !effective_private)
            .then(|| {
                crate::browser::owner_named_profile_pick(
                    &self.settings.features,
                    Some(&launch.id),
                    bot_id,
                    effective_private,
                )
            })
            .flatten();
        let reach_ceiling = build_reach_ceiling(
            in_home,
            allow_private,
            owner_pick.is_some() || shared,
            allow_hands,
        );
        let parent_reach = crate::caps::meet_parent_reach(
            lineage
                .iter()
                .filter_map(|m| Self::inferred_parent_reach(m))
                .chain(bot_reach)
                .chain(launch.limit.reach_now(self)),
        );
        let parent_owner_mcp =
            lineage.iter().all(|m| !m.no_mcp) && parent_reach.is_none_or(|r| r.private);
        // Under a sealed parent the shared store would be a step up, so the child keeps the sealed browser.
        let shared = shared && parent_reach.is_none_or(|r| r.web != crate::caps::WebReach::Sealed);
        let parent_caps = build_parent_caps(parent_reach, parent_owner_mcp, !lineage.is_empty());
        let binding = crate::caps::seat_profile_binding(
            &self.settings.features,
            Some(&launch.id),
            bot_id,
            effective_private,
        )
        .or_else(|| shared.then(crate::caps::shared_store_key));
        let ask = crate::caps::CapsAsk {
            owner_mcp: Some(private_mcp),
            reach: Some(crate::caps::ReachAsk {
                private: wants_bot_private.then_some(true),
                web: None,
                hands: Some(wants_hands),
                binding,
                owner_mcp: Some(private_mcp),
            }),
            reach_ceiling,
            ..crate::caps::CapsAsk::new(launch.start.kind)
        };
        let ledger = crate::ledger::Ledger::open(&self.home);
        let place = match launch.start.kind {
            AgentKind::Shell => ledger.place(&launch.project), // no rule of a place holds it
            _ => ledger.try_place(&launch.project)?,
        };
        let caps = crate::caps::clamp(
            &parent_caps,
            &place,
            &crate::caps::Limits { depth: 6 },
            &ask,
        )
        .map_err(|e| match &private_src {
            Some(src) => format!("{e}; private source: {src}"),
            None => e.to_string(),
        })?;
        if !launch.owner
            && !launch.owner_terminal
            && let Some(flag) =
                crate::caps::names_reach_widening(launch.start.kind, caps.reach, &launch.start.args)
        {
            return Err(crate::caps::Refusal::Widening {
                flag,
                ceiling: crate::caps::reach_summary(caps.reach),
            }
            .to_string());
        }
        Ok(Some(caps.reach))
    }
    fn record_start_reach(
        &mut self,
        session: &mut Session,
        reach: Option<crate::caps::Reach>,
        browser_epoch: Option<u64>,
        strict_mcp: bool,
    ) {
        session.machine_access = self
            .entries
            .get(&session.id)
            .and_then(|e| e.meta.machine_access);
        let Some(reach) = reach else { return };
        session.reach = Some(reach);
        session.browser_epoch = browser_epoch;
        session.strict_mcp = strict_mcp;
        if let Some(entry) = self.entries.get_mut(&session.id) {
            entry.meta.reach = Some(reach);
            entry.meta.browser_epoch = browser_epoch;
            entry.meta.strict_mcp = strict_mcp;
            if let Err(e) = self.save() {
                crate::digest::faults::record(
                    &self.home,
                    crate::digest::faults::Place::Settings,
                    format_args!("start {}: reach not saved: {e}", session.id),
                );
            }
        }
    }
    fn reset_owner_breaker(&mut self, launch: &Launch, admission: Admission<'_>) {
        if !matches!(admission, Admission::Tab)
            || !(launch.owner || launch.owner_terminal)
            || launch.start.kind == AgentKind::Shell
        {
            return;
        }
        let ledger = crate::ledger::Ledger::open(&self.home);
        let Ok(task) = ledger.of_worktree(&launch.cwd) else {
            return; // the stop of the task, or of the place: nobody knows which
        };
        if let Some(task) = task {
            if ledger.resume_staffing(&task.id).unwrap_or(false) {
                let _ = self.retire_item_ask(&task.id);
            }
        } else if ledger
            .resume_place_staffing(&launch.project)
            .unwrap_or(false)
        {
            crate::events::tasks(&launch.project);
        }
    }
    fn apply_launch_flags(&mut self, session: &mut Session, launch: &Launch, worker: bool) {
        if session.kind != AgentKind::Acp || session.skill_seat.is_none() {
            session.skill_seat = launch.runtime.row.clone();
        }
        super::launch_plan::stamp(self, session, launch);
        // Core-created seats (including parentless review seats) need durable
        // staffing provenance too. A caller receipt, when present, supersedes
        // this one under the same registry lock and its parent is persisted.
        if worker && session.start_receipt.is_none() {
            let marker = format!("staff-core-{}", session.id);
            self.mark_started_receipt(&session.id, Some(marker.clone()), false);
            session.start_receipt = Some(marker);
        }
        session.read_only |= self.record_launch_flags(&session.id, launch);
        // `spawn_acp` records the actually-delivered ACP `mcp_servers` in `effective_grants`;
        // preserve that set here and in `record_launch_flags` instead of overwriting it with the
        // unfiltered `launch.effective_grants`. `inherited_grants_cap` and
        // `parent_effective_grants` read this same field, so preserving the delivered set
        // deliberately fails closed for child sessions if a server binary was missing or dropped.
        let preserve_acp_grants =
            session.kind == AgentKind::Acp && session.effective_grants.is_some();
        if !preserve_acp_grants && let Some(grants) = &launch.effective_grants {
            session.effective_grants = Some(grants.clone());
        }
        if let Some(bot) = launch.effective_grants_bot() {
            session.grants_bot = Some(bot);
        }
        if let Some(access) = self
            .entries
            .get(&session.id)
            .and_then(|e| e.meta.machine_access)
            .or_else(|| {
                launch
                    .capped()
                    .or_else(|| launch.effective_machine_access())
            })
        {
            session.machine_access = Some(access);
        }
    }
    pub(super) fn record_launch_flags(&mut self, id: &str, launch: &Launch) -> bool {
        let ro = launch.read_only
            || crate::caps::launched_read_only(launch.start.kind, &launch.start.args);
        let mut persist = false;
        if let Some(entry) = self.entries.get_mut(id)
            && launch.runtime.row.is_some()
            && !(entry.meta.kind == AgentKind::Acp && entry.meta.skill_seat.is_some())
        {
            entry.meta.skill_seat = launch.runtime.row.clone();
            persist = true;
        }
        if let Some(grants) = &launch.effective_grants
            && let Some(entry) = self.entries.get_mut(id)
            && !(entry.meta.kind == AgentKind::Acp && entry.meta.effective_grants.is_some())
        {
            entry.meta.effective_grants = Some(grants.clone());
        }
        if let Some(bot) = launch.effective_grants_bot()
            && let Some(entry) = self.entries.get_mut(id)
            && entry.meta.grants_bot.as_deref() != Some(bot.as_str())
        {
            entry.meta.grants_bot = Some(bot);
            persist = true;
        }
        if ro {
            self.grants.read_only.insert(id.to_string());
            // R2-MF-2: on the row too, so a core restart reattaches (or resumes) it read-only, not as a writer.
            let marked = self.entries.get_mut(id).is_some_and(|e| {
                e.read_only = true;
                !std::mem::replace(&mut e.meta.read_only, true)
            });
            persist |= marked;
        }
        if persist && let Err(e) = self.save() {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Settings,
                format_args!("start {id}: launch flags not saved: {e}"),
            );
        }
        if launch.keep_open {
            self.grants.keep_open.insert(id.to_string());
        }
        self.record_machine_access(id, launch);
        ro
    }
}
pub(super) fn prior_machine_access(
    entries: &BTreeMap<String, Entry>,
    prior_ids: &[String],
) -> Option<crate::machines::MachineAccess> {
    prior_ids
        .iter()
        .filter_map(|id| entries[id].meta.machine_access)
        .min()
}
// v1a-33: how long a new session's folder probe may take before the session reads as blocked. macOS file access
// (Removable Volumes, Desktop, Documents, Downloads) refuses with EPERM or, for an app-started core, never answers.
pub(crate) const PROBE_BOUND: std::time::Duration = std::time::Duration::from_secs(2);
pub(super) const PROBES_MAX: usize = 32;
pub(super) type Probes = std::sync::Arc<std::sync::atomic::AtomicUsize>;
/// The one probe count of the process: session starts and refused starts (`refused_start`) both count against it.
pub(super) fn shared_probes() -> &'static Probes {
    static PROBES: std::sync::OnceLock<Probes> = std::sync::OnceLock::new();
    PROBES.get_or_init(Default::default)
}
/// Frees a probe's slot when its thread ends (a panic included), or when no thread was spawned.
struct ProbeSlot(Probes);
impl Drop for ProbeSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
pub(super) enum ProbeSkip {
    Full,
    NoThread,
}
/// Probes `folder` off this thread if `probes` has room (at most PROBES_MAX threads not yet answered). A probe stuck
/// in open() cannot be cancelled: it parks its thread, and its slot, until the folder answers or the core exits.
// shortcut: a shared prober thread would bound this at one; move to it if starts into such folders get frequent.
pub(super) fn spawn_probe(
    probes: &Probes,
    probe: fn(&Path) -> std::io::Result<()>,
    folder: &Path,
) -> Result<std::sync::mpsc::Receiver<std::io::Result<()>>, ProbeSkip> {
    let taken = probes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let slot = ProbeSlot(probes.clone());
    if taken >= PROBES_MAX {
        return Err(ProbeSkip::Full);
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let folder = folder.to_path_buf();
    // A thread the OS refuses only skips the probe (the closure and its slot drop); a panic here would poison the lock.
    std::thread::Builder::new()
        .name("folder-probe".into())
        .spawn(move || {
            let _slot = slot;
            let _ = sender.send(probe(&folder));
        })
        .map(|_| receiver)
        .map_err(|_| ProbeSkip::NoThread)
}
/// F15: the refusal prefix of a start whose folder the agent could not enter (PermissionNeeded.tsx). The rest
/// starts with `FILE_MODE` for a folder whose owner or mode refuses (EACCES), else it is macOS privacy (EPERM, no answer).
pub(crate) const FILE_ACCESS: &str = "file_access:";
pub(crate) const FILE_MODE: &str = "file_access: no permission to read";
/// F15: a refused start, as the window is told it and one core.log line. Called off the registry lock: the folder probe
/// waits at most `PROBE_BOUND`, and one that does not answer is the macOS privacy case (an app-started core's TCC wait).
pub(crate) fn refused_start(
    probe: fn(&Path) -> std::io::Result<()>,
    kind: AgentKind,
    cwd: &Path,
    e: String,
) -> String {
    refused_start_capped(shared_probes(), probe, kind, cwd, e)
}
pub(super) fn refused_start_capped(
    probes: &Probes,
    probe: fn(&Path) -> std::io::Result<()>,
    kind: AgentKind,
    cwd: &Path,
    e: String,
) -> String {
    // The probe counts against the starts' cap. A full cap spawns nothing and reads as a probe that did not answer;
    // a thread the OS refuses only skips the probe.
    let answer = match spawn_probe(probes, probe, cwd) {
        Ok(receiver) => receiver
            .recv_timeout(PROBE_BOUND)
            .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into())),
        Err(ProbeSkip::Full) => Err(std::io::ErrorKind::TimedOut.into()),
        Err(ProbeSkip::NoThread) => Ok(()),
    };
    let e = match answer {
        Err(f) if f.raw_os_error() == Some(libc::EACCES) => {
            format!("{FILE_MODE} {}: {e}", cwd.display())
        }
        Err(f)
            if matches!(
                f.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::TimedOut
            ) =>
        {
            format!("{FILE_ACCESS} cannot read {}: {e}", cwd.display())
        }
        _ => e,
    };
    // One log line: a newline in the folder or the reason must not start a second one.
    let line = format!("start refused: {kind:?} in {}: {e}", cwd.display());
    eprintln!("{}", escape_line(&line));
    e
}
pub(super) fn escape_line(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}
pub(crate) fn probe_folder(path: &Path) -> std::io::Result<()> {
    fs::read_dir(path)?.next().transpose().map(|_| ())
}

#[cfg(test)]
impl Sessions {
    pub(crate) fn settings_features_for_test(&self) -> BTreeMap<String, serde_json::Value> {
        self.settings.features.clone()
    }
    pub(crate) fn insert_test_entry(&mut self, meta: Session) {
        let id = meta.id.clone();
        self.entries
            .insert(id, super::persist::loaded_entry(&self.home, meta));
    }
}

#[cfg(test)]
pub(crate) fn tests_seed_meta(
    id: &str,
    kind: AgentKind,
    dir: &Path,
    home_lock: bool,
    no_mcp: bool,
    reach: Option<crate::caps::Reach>,
) -> Session {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "kind": kind,
        "project": dir,
        "cwd": dir,
        "label": id,
        "state": "running",
        "started_at": 1,
        "untested": false,
        "home_lock": home_lock,
        "no_mcp": no_mcp,
        "reach": reach,
    }))
    .unwrap()
}

/// A session and everyone it comes from, itself first: what any of them may not do with Mac apps, it may not do.
/// `None` when a link is missing or the chain is too long to trust.
pub(crate) fn hands_lineage<'a>(sessions: &'a Sessions, id: &str) -> Option<Vec<&'a Session>> {
    let mut chain: Vec<&Session> = Vec::new();
    let mut next = Some(id);
    while let Some(id) = next {
        if chain.len() >= 16 || chain.iter().any(|m| m.id == id) {
            return None;
        }
        let meta = sessions.entry_meta(id)?;
        chain.push(meta);
        next = (meta.parent.as_deref())
            .or(meta.side_parent.as_deref())
            .or(sessions.grants.parents.get(id).map(String::as_str));
    }
    Some(chain)
}

/// The login shell's held environment with the `env.inherit_shell` and `env.names` settings, as `seat_env` reads them.
pub(crate) type ShellPick<'a> = (
    &'a [(std::ffi::OsString, std::ffi::OsString)],
    bool,
    &'a [String],
);
/// The config folders a seat of `kind` on "Your own" may run with. `core`: the core's own variable. `shell`: the login
/// shell's held environment with the `env.inherit_shell` and `env.names` settings, `None` for a Home-locked seat,
/// which gets none of it. A locked seat keeps the one folder `accounts::config_home` names. Any other seat reads every
/// candidate (the core's value, each value the shell would pass, and the default under `home`), because the shell's
/// value replaces the core's only when it is passed. `None`: a relative value, which the agent resolves from a folder
/// this check does not know, so the caller counts MCP as present. An empty value is dropped, as before.
pub(crate) fn own_config_folders(
    kind: AgentKind,
    core: Option<&std::ffi::OsStr>,
    shell: Option<ShellPick<'_>>,
    home: &Path,
) -> Option<Vec<PathBuf>> {
    let Some(agent) = crate::accounts::agent_of(kind) else {
        return Some(Vec::new());
    };
    let default = home.join(match agent {
        crate::accounts::Agent::Claude => ".claude",
        crate::accounts::Agent::Codex => ".codex",
    });
    // A locked seat follows the same rule for the core's value: empty falls back to the default, relative fails closed.
    let Some((env, inherit, names)) = shell else {
        return match core.filter(|v| !v.is_empty()) {
            Some(v) if Path::new(v).is_relative() => None,
            Some(v) => Some(vec![PathBuf::from(v)]),
            None => Some(vec![default]),
        };
    };
    let variable = crate::accounts::variable(agent);
    let mut folders = Vec::new();
    for value in core
        .into_iter()
        .chain(crate::user_env::picked(env, inherit, names, variable))
        .filter(|v| !v.is_empty())
    {
        if Path::new(value).is_relative() {
            return None;
        }
        folders.push(PathBuf::from(value));
    }
    folders.push(default);
    Some(folders)
}
/// The core's `HOME` (`var`) when it is an absolute path, else `fallback` (the settings' user home) when that is: an
/// empty value would make the check read the core's working folder. `None` (count the seat private) when neither is.
pub(crate) fn core_user_home(var: Option<std::ffi::OsString>, fallback: &Path) -> Option<PathBuf> {
    var.map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| fallback.is_absolute().then(|| fallback.to_path_buf()))
}
/// Resolves initial `(grants_bot, parent_grants)` for `Sessions::launch` from a prior resumed row
/// and/or side-chat parent.
fn launch_grants_lineage(
    sessions: &Sessions,
    prior: Option<&Entry>,
    teammate: &Option<String>,
    start: &StartSession,
) -> (Option<String>, Option<crate::api::EffectiveGrants>) {
    let grants_bot = teammate
        .clone()
        .or_else(|| prior.and_then(|e| e.meta.grants_bot.clone()))
        .or_else(|| prior.and_then(|e| lineage_bot_id(sessions, &e.meta.id)))
        .or_else(|| side_parent(start).and_then(|p| lineage_bot_id(sessions, &p)));
    let mut parent_grants = side_parent(start).and_then(|p| parent_effective_grants(sessions, &p));
    if let Some(prior_entry) = prior
        && let Some(cap) = inherited_grants_cap(sessions, &prior_entry.meta)
    {
        merge_parent_grants(&mut parent_grants, cap);
    }
    (grants_bot, parent_grants)
}

/// Propagates the governing bot id and monotonic `effective_grants` cap from a prior/source row
/// (`meta`) onto `launch` across resume, failover, handoff, problem-fix restart, and model switch.
pub(super) fn carry_grants_from_meta(sessions: &Sessions, launch: &mut Launch, meta: &Session) {
    if launch.runtime.row.is_none()
        && let Some(scope) = meta.skill_seat.clone()
    {
        super::launch::choose(&mut launch.runtime, scope);
    }
    if lineage_vaulted(sessions, &meta.id) {
        launch.restrict_to_vault();
    }
    if launch.grants_bot.is_none() {
        launch.grants_bot = meta
            .teammate
            .clone()
            .or_else(|| meta.grants_bot.clone())
            .or_else(|| lineage_bot_id(sessions, &meta.id));
    }
    if let Some(cap) = inherited_grants_cap(sessions, meta) {
        merge_parent_grants(&mut launch.parent_grants, cap);
    }
    // Last: the runtime above may be a new one.
    launch.runtime.managed |= super::launch::managed_row(&sessions.home, meta);
}

/// Walks session lineage (`meta.teammate`, `meta.grants_bot`, else `meta.parent` / `grants.parents`)
/// to find the nearest governing bot id without claiming teammate-seat ownership.
pub(super) fn lineage_bot_id(sessions: &Sessions, id: &str) -> Option<String> {
    let mut cur = id;
    let mut seen = Vec::new();
    while seen.len() < 16 && !seen.contains(&cur) {
        seen.push(cur);
        if let Some(meta) = sessions.entry_meta(cur) {
            if let Some(bid) = meta.teammate.as_deref().or(meta.grants_bot.as_deref()) {
                return Some(bid.to_string());
            }
            if let Some(parent) = meta.parent.as_deref() {
                cur = parent;
                continue;
            }
        }
        if let Some(parent) = sessions.grants.parents.get(cur).map(String::as_str) {
            cur = parent;
            continue;
        }
        break;
    }
    None
}

fn fail_closed_grants() -> crate::api::EffectiveGrants {
    crate::api::EffectiveGrants {
        mcp_servers: Vec::new(),
        skills: Vec::new(),
        native_mcp: crate::api::NativeMcp::Off,
        home_connectors: false,
    }
}

pub(super) fn merge_parent_grants(
    slot: &mut Option<crate::api::EffectiveGrants>,
    cap: crate::api::EffectiveGrants,
) {
    match slot.as_mut() {
        Some(existing) => nunchiro_safety::grants::attenuate_grants(existing, &cap),
        None => *slot = Some(cap),
    }
}

/// Returns the monotonic `EffectiveGrants` ceiling for continuing/resuming/failing-over/
/// handing-off/restarting `meta`. Direct owner-opened teammate seats (`teammate.is_some()` with
/// `parent.is_none()`) return `None` so live `grants.json` edits apply; rows that are `limit::limited`
/// fail closed using their live parent (if present) and their own last recorded `effective_grants`.
pub(super) fn inherited_grants_cap(
    sessions: &Sessions,
    meta: &Session,
) -> Option<crate::api::EffectiveGrants> {
    let mut cap = None;
    if let Some(parent_id) = meta.parent.as_deref() {
        if let Some(pg) = parent_effective_grants(sessions, parent_id) {
            merge_parent_grants(&mut cap, pg);
        } else if let Some(own) = &meta.effective_grants {
            merge_parent_grants(&mut cap, own.clone());
        } else if meta.home_lock || meta.grants_bot.is_some() || meta.no_mcp {
            merge_parent_grants(&mut cap, fail_closed_grants());
        }
    }
    if limit::limited(sessions, meta) {
        if let Some(own) = &meta.effective_grants {
            merge_parent_grants(&mut cap, own.clone());
        } else if limit::held(meta) || meta.parent.is_none() {
            merge_parent_grants(&mut cap, fail_closed_grants());
        }
    }
    cap
}

/// Returns the governing ancestor's resolved `EffectiveGrants` for monotonic child attenuation.
pub(super) fn parent_effective_grants(
    sessions: &Sessions,
    id: &str,
) -> Option<crate::api::EffectiveGrants> {
    let meta = sessions.resolve_lineage_meta(id)?;
    if let Some(grants) = &meta.effective_grants {
        return Some(grants.clone());
    }
    if meta.no_mcp {
        return Some(fail_closed_grants());
    }
    None
}

/// The bot a seat runs as: its own teammate, else the nearest one in its lineage (a resumed or child bot seat).
fn effective_bot_id<'a>(launch: &'a Launch, lineage: &[&'a Session]) -> Option<&'a str> {
    launch
        .teammate
        .as_deref()
        .or_else(|| lineage.iter().find_map(|m| m.teammate.as_deref()))
}
#[cfg(test)]
impl Launch {
    pub(crate) fn set_test_home_mode(&mut self, mode: crate::home_lock::Mode) {
        self.home_mode = Some(mode);
    }
    pub(crate) fn set_test_no_mcp(&mut self, v: bool) {
        self.no_mcp = v;
    }
    pub(crate) fn set_test_home_lock(&mut self, v: bool) {
        self.home_lock = v;
    }
    pub(crate) fn set_test_project(&mut self, p: PathBuf) {
        self.project = p;
    }
    pub(crate) fn set_test_config_dir(&mut self, dir: PathBuf) {
        if let Some(agent) = crate::accounts::agent_of(self.start.kind) {
            self.config = Some((crate::accounts::variable(agent), dir));
        }
    }
    pub(crate) fn set_test_id(&mut self, id: &str) {
        self.id = id.into();
    }
    pub(crate) fn test_home_lock(&self) -> bool {
        self.home_lock
    }
    pub(crate) fn test_no_mcp(&self) -> bool {
        self.no_mcp
    }
}
fn prior_resume_runs(
    entries: &BTreeMap<String, Entry>,
    start: &StartSession,
    project: Option<&PathBuf>,
) -> Vec<String> {
    entries
        .values()
        .filter(|e| limit::continues(start, &e.meta) && Some(&e.meta.project) == project)
        .map(|e| e.meta.id.clone())
        .collect()
}

/// What refuses `launch` in the place of the Lead `id`, whose agent still runs: the start reads all of it again.
pub(super) fn may_replace(s: &mut Sessions, launch: &Launch, id: &str) -> Result<(), String> {
    s.check_side_resume(&launch.start)?;
    s.start_checks(launch)?;
    check_home_lock_present(&s.home, launch)?;
    s.derive_start_reach(launch, Some(id))?;
    super::launch_plan::verify_scope(launch)?;
    super::spawn::may_spawn(s, launch, id)?;
    s.resume_gate(&launch.start, &launch.project)?;
    admit_pty(s, Some(id))
}

pub(super) fn check_home_lock_present(home: &Path, launch: &Launch) -> Result<(), String> {
    let claude = launch.start.kind == AgentKind::Claude;
    let codex_or_acp = matches!(launch.start.kind, AgentKind::Codex | AgentKind::Acp);
    let in_home = crate::home_lock::in_home(home, &launch.cwd);
    let has_lock =
        (claude && launch.home_mode.is_some() && crate::home_lock::locked(&launch.permission))
            || (codex_or_acp && launch.daily_sandbox.is_some());
    if (launch.home_lock || ((claude || codex_or_acp) && in_home)) && !has_lock {
        return Err(if claude || codex_or_acp {
            "the Home seat lock is missing from this start".into()
        } else {
            "a Home seat starts only Claude, Codex, or ACP sessions (they carry its lock)".into()
        });
    }
    Ok(())
}

fn resolve_hands_launch(
    launch: &Launch,
    lineage: &[&Session],
    bot_reach: Option<crate::caps::Reach>,
) -> (bool, bool) {
    let is_shell = launch.start.kind == AgentKind::Shell;
    let own_bot_hands = launch.teammate.is_some()
        && bot_reach.is_some_and(|r| r.hands)
        && lineage.iter().all(|m| m.reach.is_none_or(|r| r.hands));
    let carried_hands =
        launch.hands_carried && !lineage.is_empty() && bot_reach.is_none_or(|r| r.hands);
    let wants_hands = !is_shell && (launch.hands_requested || carried_hands || own_bot_hands);
    let local_origin = launch.machine.is_none() && launch.inherited_machine_cap.is_none();
    let allow_hands = wants_hands
        && local_origin
        && if launch.hands_requested {
            launch.owner || launch.owner_terminal || own_bot_hands
        } else {
            carried_hands || launch.owner || launch.owner_terminal || own_bot_hands
        };
    (wants_hands, allow_hands)
}

fn build_parent_caps(
    parent_reach: Option<crate::caps::Reach>,
    parent_owner_mcp: bool,
    has_lineage: bool,
) -> crate::caps::Caps {
    match parent_reach {
        Some(reach) => crate::caps::Caps {
            depth: 1,
            owner_mcp: parent_owner_mcp,
            reach,
            ..crate::caps::Caps::owner()
        },
        None if has_lineage => crate::caps::Caps {
            depth: 1,
            owner_mcp: parent_owner_mcp,
            reach: crate::caps::Reach::default(),
            ..crate::caps::Caps::owner()
        },
        None => crate::caps::Caps::owner(),
    }
}

fn resolve_private_bot_launch(
    launch: &Launch,
    lineage: &[&Session],
    bot_reach: Option<crate::caps::Reach>,
) -> (bool, bool) {
    let is_shell = launch.start.kind == AgentKind::Shell;
    let wants = !is_shell
        && launch.teammate.is_some()
        && !launch.no_mcp
        && bot_reach.is_some_and(|r| r.private)
        && lineage
            .iter()
            .all(|m| Sessions::inferred_parent_reach(m).is_none_or(|r| r.private));
    let local_origin = launch.machine.is_none() && launch.inherited_machine_cap.is_none();
    (wants, wants && local_origin)
}

fn build_reach_ceiling(
    in_home: bool,
    allow_private: bool,
    allow_named_web: bool,
    allow_hands: bool,
) -> crate::caps::ReachCeiling {
    if in_home {
        crate::caps::ReachCeiling {
            allow_hands,
            ..crate::caps::ReachCeiling::home()
        }
    } else {
        crate::caps::ReachCeiling {
            allow_private,
            allow_named_web,
            allow_hands,
            ..crate::caps::ReachCeiling::default()
        }
    }
}

/// What the browser module's tests reach of the private check.
#[cfg(test)]
pub(crate) mod for_tests {
    pub(crate) use super::core_user_home;
    pub(crate) use super::seat_private::{launch_strict, seat_user_homes};
}

fn pty_full(retained: usize, ceiling: u32) -> bool {
    retained >= ceiling as usize
}

pub(super) fn admit_pty(sessions: &Sessions, replacing: Option<&str>) -> Result<(), String> {
    let retained = sessions
        .entries
        .values()
        .filter(|e| e.pty.is_some() && Some(e.meta.id.as_str()) != replacing)
        .count();
    let ceiling = crate::probe::seat_ceiling().0;
    if pty_full(retained, ceiling) {
        return Err(format!(
            "maximum {ceiling} retained PTYs; close an exited session first"
        ));
    }
    Ok(())
}

#[test]
fn retained_pty_admission_uses_resource_ceiling_above_32() {
    assert!(!pty_full(32, 252));
    assert!(pty_full(252, 252));
    assert!(pty_full(12, 12));
}

#[cfg(test)]
mod admission_tests;
#[cfg(test)]
mod tests;
