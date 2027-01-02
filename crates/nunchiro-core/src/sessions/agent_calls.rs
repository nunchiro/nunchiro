//! Requests from session callers: who the caller is, what it may ask, and how its own requests run.
use super::*;
use crate::api::{
    ApprovalReq, BoardReq, ChatReq, MachineReq, PermissionReq, ScheduleReq, SessionReq,
};

fn starts_seat(request: &Request) -> bool {
    match request {
        Request::TeamOpen { .. }
        | Request::Session(SessionReq::Start { .. } | SessionReq::AgentFailover { .. })
        | Request::Machine(MachineReq::PlaceStart { .. }) => true,
        Request::Task { operation, .. } => matches!(
            operation.as_str(),
            "staff" | "hand" | "review" | "fanout" | "check_staff"
        ),
        _ => false,
    }
}

fn check_vault_start(sessions: &Sessions, caller: &crate::grants::Caller) -> Result<(), String> {
    if super::start::lineage_vaulted(sessions, &caller.id) {
        return Err("operation not granted".into());
    }
    Ok(())
}

fn is_agent_schedule(request: &Request) -> bool {
    matches!(
        request,
        Request::Schedule(
            ScheduleReq::ScheduleList
                | ScheduleReq::SchedulePropose { .. }
                | ScheduleReq::ScheduleChange { .. }
        ) | Request::Routine { .. }
    )
}

fn is_agent_board(request: &Request) -> bool {
    matches!(
        request,
        Request::Board(
            BoardReq::BoardSnapshot
                | BoardReq::BoardPut { .. }
                | BoardReq::BoardMove { .. }
                | BoardReq::BoardTaskPut { .. }
                | BoardReq::BoardDone { .. }
                | BoardReq::BoardAdd { .. }
                | BoardReq::BoardSelf
        )
    )
}
impl Sessions {
    /// v1a-23: the leader pid of each live local session, with its token (the owner peer check names the caller).
    /// A read takes them as they are: a new agent is in here before the lock is free, and one that ended since the last
    /// tick still counts as a session, never as the owner.
    pub(crate) fn live_leaders(
        &mut self,
        request: Option<&Request>,
    ) -> Result<BTreeMap<u32, (u32, Option<String>)>, String> {
        let read = self.board.ticked && request.is_some_and(is_read);
        // A request that waited on the lock while the core let go: looked up as it is, so it gets the wind-down reply.
        if !self.left && !read {
            self.refresh()?;
        }
        Ok(self
            .entries
            .values()
            .filter(|e| e.meta.machine.is_none() && e.meta.state == SessionState::Running)
            // V2-1a: with its holder's pid, the leader's parent (V2-1b: also an unattached holder's).
            .filter_map(|e| Some((e.meta.pid?, (e.holder()?.0.pid, e.token.clone()))))
            // V2-4a: an ACP agent and its terminals are children of the core, each leading its own session.
            .chain(
                self.entries
                    .values()
                    .filter(|e| e.meta.state == SessionState::Running)
                    .flat_map(|e| {
                        e.acp.iter().flat_map(|acp| {
                            std::iter::once(acp.pid())
                                .chain(acp.terminal_pids())
                                .map(|pid| (pid, (std::process::id(), e.token.clone())))
                        })
                    }),
            )
            .collect())
    }
    pub(crate) fn agent_caller(&self, token: &str) -> Result<crate::grants::Caller, String> {
        // Round 5 (review r4 MUST 1): a token session's own credential stays that session's caller, so it keeps its
        // room seat; `token_of` gives it the token's limits in every check.
        self.entries
            .values()
            .find(|entry| token_matches(entry, token) && self.agent_running(entry)) // ticket 286: not a shell's
            .map(|entry| crate::grants::Caller {
                id: entry.meta.id.clone(),
                project: entry.meta.project.clone(),
            })
            .or_else(|| self.token_caller(token)) // ticket 573: an outside token
            .ok_or_else(|| "unauthorized".into())
    }
    /// Needs 225: a Codex session's label and the account folder its reset ask is for (`None` = "Your own"). Any other
    /// session has no Codex ticket of its own, so it gets no answer here and its ask is refused.
    pub(crate) fn codex_reset_caller(&self, id: &str) -> Option<(String, Option<PathBuf>)> {
        let meta = &self.entries.get(id)?.meta;
        (meta.kind == AgentKind::Codex).then(|| (meta.label.clone(), meta.config_dir.clone()))
    }

    /// Ticket 286 S2/S3: `agent_live` plus the agent-ended marker itself, for the checks that must hold before
    /// `refresh` has latched it: a restarted core's first request, or a holder not attached (whose marker `refresh`
    /// never reads). Any marker counts, torn or not (the wrapper writes it only after the agent exited); one that
    /// cannot be read counts as ended.
    pub(super) fn agent_running(&self, entry: &Entry) -> bool {
        entry.agent_live()
            && !ended_marker(&self.home, &entry.meta.id)
                .try_exists()
                .unwrap_or(true)
    }
    /// v1a-10: session tokens launch only models and efforts the window offers. An ACP agent's own list decides at
    /// apply time (`Acp::want` says an unlisted value in the chat and leaves the agent's own).
    fn check_token_model(&self, session: &crate::api::StartSession) -> Result<(), String> {
        if session.kind == AgentKind::Acp || (session.model.is_none() && session.effort.is_none()) {
            return Ok(());
        }
        self.check_stored_model(
            session.kind,
            session.model.as_deref(),
            session.effort.as_deref(),
        )
    }
    /// v1a-23 (needs 47): a session caller runs the owner commands allowed by `access::access_row`,
    /// subject to dynamic per-request checks (launch model/skip-permissions, answer risk, close
    /// ownership, remote origin, place-start, and schedule reach). Static denials (`Deny`,
    /// `AskOwner`, `DenyAtTransport`) and pre-`check_agent` bypass routes (`Hook`, `Remote`,
    /// `MachinePolicy`) fail closed here.
    pub(crate) fn check_agent(
        &self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(), String> {
        if self.grants.remote.contains(&caller.id) {
            self.check_owned(caller, request)?;
        }
        if starts_seat(request) {
            check_vault_start(self, caller)?;
        }
        self.check_token(caller, request)?; // ticket 573
        if self.locked(&caller.id) {
            self.check_locked(caller, request)?; // ticket 1002 lane 1
        }
        self.check_locked_input(caller, request)?; // look v20 S2
        match crate::access::access_row(request).agent_session {
            crate::access::AgentAccess::Deny | crate::access::AgentAccess::AskOwner => {
                return Err("operation not granted".into());
            }
            crate::access::AgentAccess::DenyAtTransport => {
                return Err(match request {
                    Request::Session(
                        SessionReq::FolderOffer { .. } | SessionReq::FolderRemove { .. },
                    ) => "folder access is given and removed in the Nunchiro window only".into(),
                    Request::RoomRead { .. } | Request::RoomPin { .. } => {
                        "the whole room is the owner's to read".into()
                    }
                    _ => "operation not granted".into(),
                });
            }
            crate::access::AgentAccess::Allow | crate::access::AgentAccess::AllowWithCheck => {}
        }
        match request {
            // Pre-`check_agent` bypass routes (`authorize_hook`, `split_session_remote`,
            // `dispatch_policy`): if they reach `check_agent` directly (e.g. a foreign-id `Hook`
            // that failed `authorize_hook`, or a `Forwarded` inner request), fail closed here.
            Request::Session(SessionReq::Hook { .. })
            | Request::Machine(MachineReq::Remote { .. } | MachineReq::MachinePolicy { .. }) => {
                Err("operation not granted".into())
            }
            // Ticket 362: a session caller's child never has Skip permissions (or Codex's bypass) in reach, whatever it
            // asks for.
            Request::Session(SessionReq::Start { session, .. })
                if (session.kind == AgentKind::Claude && reaches_skip(&session.args))
                    || (session.kind == AgentKind::Codex
                        && reaches_codex_bypass(&session.args)) =>
            {
                Err("operation not granted".into())
            }
            Request::Session(SessionReq::Start {
                session, receipt, ..
            }) => {
                if receipt
                    .as_ref()
                    .and_then(|r| self.worker_slots.pending.get(r))
                    .is_some_and(|p| {
                        p.spend.is_some()
                            && p.caller.as_deref() == Some(&caller.id)
                            && serde_json::to_value(session).is_ok_and(|value| value == p.start)
                    })
                {
                    return super::launch_plan::metered::model(session);
                }
                self.check_token_model(session)
            }
            Request::Approval(ApprovalReq::Answer { item, answer, .. }) => {
                if matches!(
                    self.queue.owner_decision(item).and_then(|d| d.owner),
                    Some(
                        crate::queue::OwnerAsk::SkillInstall { .. }
                            | crate::queue::OwnerAsk::ConfigChange { .. }
                    )
                ) {
                    return Err("operation not granted".into());
                }
                // V2-8e: its risk, for check_answer, and what either session read from outside.
                let decision = self.annotated_for(&caller.id, self.queue.decision(item)?);
                crate::grants::check_answer(
                    &decision,
                    answer,
                    self.answers_on(&decision.session_id),
                )
            }
            // Needs 225 & managed skills: remote sessions never propose skills or use Codex resets;
            // explicit-account Codex resets are already `AgentAccess::Deny` in `access_row`.
            Request::Approval(ApprovalReq::ConfigPropose { .. })
            | Request::SkillPropose { .. }
            | Request::CodexResetUse { .. }
                if self.grants.remote.contains(&caller.id) =>
            {
                Err("operation not granted".into())
            }
            Request::Machine(MachineReq::PlaceStart { machine, start, .. }) => {
                self.check_place_start_agent(caller, machine.as_deref(), start)
            }
            // Ticket 286 r6 (Codex security review of 1a7025d4): a session caller closes only itself and the sessions
            // it started (their stored `parent`, which outlives a core restart, or a run it resumed: `started_by`); a
            // user tab or another parent's worker stays the owner's to close. Remote callers already passed
            // `check_owned` (their own workers only).
            Request::Session(SessionReq::Close { id })
                if *id != caller.id
                    && self
                        .entries
                        .get(id)
                        .is_some_and(|e| !self.started_by(&e.meta, &caller.id)) =>
            {
                Err("a session closes only itself and the sessions it started".into())
            }
            _ => self.check_schedule_agent(caller, request),
        }
    }
    fn check_place_start_agent(
        &self,
        caller: &crate::grants::Caller,
        machine: Option<&str>,
        start: &Request,
    ) -> Result<(), String> {
        if self.is_remote_session(&caller.id)
            && machine
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_some_and(|m| !crate::machines::place::is_local_word(m))
        {
            return Err("operation not granted".into());
        }
        match start {
            Request::Session(SessionReq::Start { .. }) => self.check_agent(caller, start),
            _ => Err("operation not granted".into()),
        }
    }
    /// Ticket 1002 lane 1: the session runs with the Home seat lock.
    pub(crate) fn locked(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.meta.home_lock)
    }
    #[cfg(test)]
    pub(crate) fn set_home_lock_for_test(&mut self, id: &str, locked: bool) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.meta.home_lock = locked;
        }
    }
    /// Ticket 1002 lane 1 (Fable check M5): what a locked session (the Home seat and what it started) may ask the core:
    /// static eligibility comes from `access::access_row(request).home_locked` (ADR 0002), followed by dynamic checks
    /// (plain Claude in Home, own/locked-child targets, and local-only placement).
    pub(crate) fn check_locked(
        &self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(), String> {
        let op = serde_json::to_value(request)
            .ok()
            .and_then(|v| Some(v.get("op")?.as_str()?.to_string()))
            .unwrap_or_default();
        let refused = || {
            Err(format!(
                "{op}: not for the chief of staff's seat (ticket 1002 seat lock)"
            ))
        };
        // Fable round 3 review M1: another session is its own only when it is locked too (an adopted pre-lock worker is
        // not).
        let own = |id: &str| {
            id == caller.id
                || self
                    .entries
                    .get(id)
                    .is_some_and(|e| e.meta.home_lock && self.started_by(&e.meta, &caller.id))
        };
        match request {
            Request::Machine(MachineReq::Remote { .. } | MachineReq::PlaceStart { .. }) => {
                check_locked_remote(self, caller, request, refused)
            }
            _ if crate::access::access_row(request).home_locked
                == crate::access::HomeLockedAccess::Deny =>
            {
                refused()
            }
            // A child is a Claude start in the Home folder itself (Fable review R1a, final S6: not a subfolder, whose
            // own `.claude` the parent could have written) with no arguments, env, folder or worktree;
            // `launch_as` locks it.
            Request::Session(SessionReq::Start {
                session,
                folder,
                env,
                ..
            }) if session.kind != AgentKind::Claude
                || !session.args.is_empty()
                || session.permission_mode.is_some()
                || !env.is_empty()
                || folder.is_some()
                || session.worktree
                || fs::canonicalize(&session.project).ok()
                    != Some(crate::team::Team::open(&self.home).home()) =>
            {
                refused()
            }
            Request::Session(
                SessionReq::AgentSend { id, .. } | SessionReq::AgentPrompt { id, .. },
            )
            | Request::Chat(ChatReq::SteerNow { id, .. } | ChatReq::CancelSend { id, .. })
            | Request::Session(SessionReq::AgentRead { id, .. } | SessionReq::Read { id, .. })
                if !own(id) =>
            {
                refused()
            }
            Request::Session(SessionReq::AgentGet { id }) if id != "self" && !own(id) => refused(),
            _ => Ok(()),
        }
    }
    /// Look v20 S2: a locked seat takes input (text, keys, a prompt, a send canceled, an answer to its prompt) only from
    /// the owner (the window and the owner socket never come here), itself, and a locked session that started it. A
    /// room line reaches it as the room's own fixed notice.
    fn check_locked_input(
        &self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(), String> {
        let target = match request {
            Request::Session(
                SessionReq::AgentSend { id, .. } | SessionReq::AgentPrompt { id, .. },
            )
            | Request::Chat(ChatReq::SteerNow { id, .. })
            | Request::Session(SessionReq::AgentKeys { id, .. })
            | Request::Chat(
                ChatReq::SendText { id, .. }
                | ChatReq::SendKeys { id, .. }
                | ChatReq::CancelSend { id, .. },
            )
            | Request::Session(SessionReq::AgentFailover { id, .. }) => id.clone(),
            Request::Approval(ApprovalReq::Answer { item, .. }) => {
                match self.queue.decision(item) {
                    Ok(d) => d.session_id,
                    Err(_) => return Ok(()), // not an agent's item: answering it reaches no seat
                }
            }
            _ => return Ok(()),
        };
        let from_its_lead = self.locked(&caller.id)
            && self
                .entries
                .get(&target)
                .is_some_and(|e| self.started_by(&e.meta, &caller.id));
        if self.locked(&target) && target != caller.id && !from_its_lead {
            return Err("refused: the chief of staff's seat is locked and takes input only from you, in the window (ticket 1002 seat lock); nothing was sent".into());
        }
        Ok(())
    }
    /// Whether `caller` started `meta`'s session: its stored `parent` is the caller, or a run the caller resumed. Look
    /// 1117 v13 B N13-S2-2: a seat started before a quit and Resume names its lead's old id, which the core keeps in the
    /// lead's `owned_from` (an owner's or the core's resume only); the lead could not close it or clean up its worktree.
    pub(super) fn started_by(&self, meta: &Session, caller: &str) -> bool {
        meta.parent.as_deref().is_some_and(|p| {
            p == caller
                || self
                    .entries
                    .get(caller)
                    .is_some_and(|c| c.meta.owned_from.iter().any(|r| r == p))
        })
    }
    /// v1a-23: whether an agent may answer the cards of the project the target session runs in.
    fn answers_on(&self, session: &str) -> bool {
        self.entries.get(session).is_some_and(|e| {
            self.settings
                .agent_answers_on(&e.meta.project, e.linked.as_deref())
        })
    }
    /// v1a-23: the two human actions asked by a session caller become one waiting item for the owner (one per
    /// subject or project; a repeat returns the same item). `None` for every other request.
    pub(crate) fn ask_owner(
        &mut self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Option<Response> {
        if crate::access::access_row(request).agent_session != crate::access::AgentAccess::AskOwner
        {
            return None;
        }
        use crate::approval::SubjectKind;
        let approval =
            |subject, name: &String, level, view: Result<crate::approval::View, String>| {
                view.map(|v| queue::OwnerAsk::Approval {
                    subject,
                    name: name.clone(),
                    level,
                    hash: v.hash,
                })
            };
        let ask = match request {
            Request::Approval(ApprovalReq::ApprovalGrant { name, level, .. }) => approval(
                SubjectKind::Widget,
                name,
                *level,
                crate::approval::status(&self.home, name),
            ),
            Request::Board(BoardReq::BoardSourceGrant { name, level, .. }) => approval(
                SubjectKind::Source,
                name,
                *level,
                crate::approval::source_status(&self.home, name),
            ),
            Request::Permission(PermissionReq::PermissionAnswers { project, on: true }) => {
                fs::canonicalize(project)
                    .map(|project| queue::OwnerAsk::PermissionAnswers { project })
                    .map_err(|e| e.to_string())
            }
            Request::QuitSettings { patch } if crate::account_near::asks_leads_any(patch) => {
                Ok(queue::OwnerAsk::LeadAccounts)
            }
            _ => return None,
        };
        // Ticket 573: an outside token never asks the owner for a setting.
        if self.token_of(caller).is_some() {
            return Some(Err("operation not granted".into()));
        }
        Some(
            ask.and_then(|ask| self.queue.ask_owner(&caller.id, ask))
                .map(|item| Reply::Waiting { item }),
        )
    }
    /// V1A-04 grants, now for remote callers only (V1A-06: `--machine` reach stays the owned workers).
    /// Ticket 573: the sessions a remote-flagged caller may see events of (`owns`, as its snapshot); `None` for any
    /// other caller.
    pub(crate) fn owned_sessions(
        &self,
        caller: &crate::grants::Caller,
    ) -> Option<std::collections::BTreeSet<String>> {
        self.grants.remote.contains(&caller.id).then(|| {
            self.entries
                .values()
                .filter(|e| self.grants.owns(caller, &e.meta))
                .map(|e| e.meta.id.clone())
                .collect()
        })
    }
    fn check_owned(&self, caller: &crate::grants::Caller, request: &Request) -> Result<(), String> {
        if let Request::Session(SessionReq::Start {
            session, folder, ..
        }) = request
        {
            let project = fs::canonicalize(&session.project).map_err(|e| e.to_string())?;
            // v1a-16
            if project != caller.project && !self.created_worktree(caller, &project)? {
                return Err("outside session grants".into());
            }
            if let Some(folder) = folder
                && !self.created_worktree(caller, folder)?
            {
                return Err("outside session grants".into());
            }
            self.check_token_model(session)?;
            if let Some(resume) = &session.resume
                && !self.entries.values().any(|e| {
                    e.meta.owns_agent_session_id(resume) && self.grants.owns(caller, &e.meta)
                })
            {
                return Err("resume outside session grants".into());
            }
            return Ok(());
        }
        if matches!(
            request,
            Request::Session(SessionReq::List | SessionReq::Snapshot | SessionReq::AgentList { .. }) // V2.5-30: filtered by `owns`
            | Request::Session(SessionReq::Events { .. }) // ticket 573: filtered by `owned_sessions`
        ) {
            return Ok(());
        }
        let id = if let Request::Approval(ApprovalReq::Answer { item, answer, .. }) = request {
            let decision = self.annotated_for(&caller.id, self.queue.decision(item)?); // V2-8e
            crate::grants::check_answer(
                &decision,
                answer,
                // A remote caller's project is a peer's path: exact only (`agent_answers_exact`).
                self.settings.agent_answers_exact(&caller.project),
            )?;
            decision.session_id
        } else if matches!(request, Request::Session(SessionReq::AgentGet { id }) if id == "self") {
            caller.id.clone()
        } else {
            crate::grants::request_target(request)
                .ok_or("operation not granted")?
                .to_string()
        };
        let entry = self.entries.get(&id).ok_or("session not found")?;
        if !self.grants.owns(caller, &entry.meta) {
            return Err("outside session grants".into());
        }
        Ok(())
    }
    /// A child started in a task's worktree takes its seat on that task, with the bot and model family the core knows
    /// it as (`team::track`), in one write; none when no task uses the folder.
    pub(super) fn seat_child(
        &self,
        ledger: &crate::ledger::Ledger,
        cwd: &Path,
        child: &Session,
        read_only: bool,
    ) -> Option<Result<crate::ledger::Task, String>> {
        let live = |s: &str| self.seat_now(s).live;
        let t = match ledger.of_worktree(cwd) {
            Ok(task) => task?,
            Err(e) => return Some(Err(e)),
        };
        let (now, label, known) = (queue::now_ms(), &child.label, self.seat_bot(&child.id));
        Some(ledger.seat_with_write(
            &t.id,
            &child.id,
            label,
            Some(cwd),
            now,
            &live,
            !read_only,
            known,
        ))
    }

    /// O2-07 Trigger 1: hands off an auto worktree item's creator seat to the first worker child,
    /// or creates an observed Work Item when a child starts with `--worktree` and no item owns it.
    fn observe_child_worktree(
        &self,
        ledger: &crate::ledger::Ledger,
        in_task: Option<&(crate::ledger::Task, PathBuf)>,
        caller_lead: (&str, Option<&str>),
        child: &Session,
        writes: bool,
        worktree_created: bool,
    ) {
        if !crate::ledger::items_enabled(&self.home) {
            return;
        }
        let (caller_id, lead) = caller_lead;
        let obs = crate::ledger::ObservedSession {
            id: child.id.clone(),
            label: child.label.clone(),
            project: child.project.clone(),
            cwd: child.cwd.clone(),
            kind: child.kind,
        };
        if let Some((task, cwd)) = in_task
            && writes
            && task.auto
            && task.seats.len() == 1
            && task.seats[0].session == caller_id
            && task.seats[0].writes
        {
            if ledger
                .handoff_auto_writer(&task.id, caller_id, &obs, cwd, queue::now_ms())
                .unwrap_or(false)
            {
                crate::events::tasks(&task.place);
            }
            return;
        }
        if !worktree_created
            || child.kind == AgentKind::Shell
            || !matches!(ledger.of_worktree(&child.cwd), Ok(None))
        {
            return;
        }
        let name = child
            .cwd
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&child.label);
        match ledger.observe_worktree(
            &child.project,
            lead,
            &child.cwd,
            name,
            Some(&obs),
            writes,
            queue::now_ms(),
        ) {
            Ok(task) => crate::events::tasks(&task.place),
            Err(e) => crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Tasks,
                format_args!("ledger observed worktree item not recorded: {e}"),
            ),
        }
    }
    /// K4 (§3.4): checks per-checkout writer exclusivity using precomputed off-lock checkout keys.
    /// MF-2: a checkout whose key cannot be read refuses the writer (`checkout_unresolved`), but in Home and for a Home
    /// seat (a plain folder by design); a resume is checked without the runs it continues.
    pub(crate) fn check_launch_checkout(
        &mut self,
        all: &[crate::ledger::Task],
        launch: &Launch,
        in_task: Option<&(crate::ledger::Task, PathBuf)>,
        handoff_caller: Option<&str>,
        replacing: Option<&str>,
    ) -> Result<(), String> {
        let candidate = match &launch.checkout_key {
            Some(Ok(k)) => k,
            _ if launch.home_lock || crate::home_lock::in_home(&self.home, &launch.cwd) => {
                return Ok(());
            }
            Some(Err(e)) => return Err(e.clone()),
            None => {
                return Err(format!(
                    "checkout_unresolved: {} was not read before the start",
                    launch.cwd.display()
                ));
            }
        };
        let mut prior = self.prior_runs(&launch.start, &launch.project);
        if let Some(old) = replacing
            && !prior.iter().any(|p| p == old)
        {
            prior.push(old.to_string());
        }
        let seat_keys = self.live_writer_keys(&prior);
        // O2-07 worktree handoff: when the lead in the parent checkout created an observed auto-item
        // and starts the first worker in that worktree, skip only the lead's seat-ownership check
        // while still refusing if the lead is physically running inside `candidate`.
        let skip_handoff = handoff_caller.filter(|c| {
            !seat_keys
                .get(*c)
                .is_some_and(|k| crate::ledger::checkout_conflicts(candidate, k))
        });
        let live = |s: &str| {
            skip_handoff != Some(s) && !prior.iter().any(|p| p == s) && self.seat_now(s).live
        };
        let res = crate::ledger::check_checkout_conflict(
            all,
            candidate,
            &live,
            &launch.worktree_keys,
            &seat_keys,
        );
        if let Err(e) = &res {
            let place = in_task.map_or(launch.project.as_path(), |(t, _)| t.place.as_path());
            self.writer_refused(place, e);
        }
        res
    }
    /// An agent start in a task's worktree (`in_task`), whoever's side starts it: one writer per task and per physical
    /// checkout (K4), plus the hidden safety limit. A seat is read-only only when its launch is (`launch.read_only` or
    /// `caps::launched_read_only`): never by its name alone.
    fn task_start_gate(
        &mut self,
        ledger: &crate::ledger::LedgerSnapshot,
        launch: &Launch,
        in_task: Option<&(crate::ledger::Task, PathBuf)>,
        caller: &str,
    ) -> Result<bool, String> {
        let read_only = launch.read_only
            || crate::caps::launched_read_only(launch.start.kind, &launch.start.args);
        let handoff = in_task.is_some_and(|(task, _)| {
            task.auto
                && task.seats.len() == 1
                && task.seats[0].session == caller
                && task.seats[0].writes
        });
        if !read_only && launch.start.kind != AgentKind::Shell {
            let all = ledger.tasks();
            self.check_launch_checkout(all, launch, in_task, handoff.then_some(caller), None)?;
        }
        let Some((task, cwd)) = in_task else {
            return Ok(read_only);
        };
        // ORCH-2 K7 (§2.3): an open 3-strike start breaker blocks automated/agent starts until owner reset or failover.
        if task.watch.breaker_open {
            return Err(crate::ledger::breaker::open_refusal(&task.id));
        }
        let live = |s: &str| self.seat_now(s).live;
        if !read_only && !handoff {
            let free = ledger.writer_free(cwd, &live);
            if let Err(e) = free {
                self.writer_refused(&task.place, &e);
                return Err(e);
            }
        }
        // The hidden safety limit of live task seats in a place, also for a seat started by hand.
        crate::ledger::under_limit(ledger.tasks(), &task.place, &live, &|_| None)?;
        Ok(read_only)
    }
    /// ORCH-2 K7 (§2.3): spawn depth of `id` (0 = owner-started root; child = parent + 1), cycle-safe.
    pub(crate) fn session_depth(&self, id: &str) -> u8 {
        let mut depth: u8 = 0;
        let mut cur = id;
        let mut seen = std::collections::BTreeSet::new();
        while seen.insert(cur) && depth < 16 {
            let parent = self
                .entries
                .get(cur)
                .and_then(|e| e.meta.parent.as_deref())
                .or_else(|| self.grants.parents.get(cur).map(String::as_str));
            let Some(p) = parent else {
                break;
            };
            depth = depth.saturating_add(1);
            cur = p;
        }
        depth
    }

    /// True when `id` is a core-briefed read-only review seat (`!writes && briefed_by == Core`).
    pub(crate) fn is_core_review_seat(&self, id: &str) -> Result<bool, String> {
        let core = Some(crate::ledger::BriefBy::Core);
        let reviews =
            |s: &crate::ledger::Seat| s.session == id && !s.writes && s.briefed_by == core;
        Ok(self.launched_read_only(id)
            && crate::ledger::Ledger::open(&self.home)
                .standing(id)?
                .is_some_and(|t| t.seats.iter().any(reviews)))
    }

    /// ORCH-2 K7 (§2.3): enforces `orch.depth` (owner-only 1..=6, default 3) before starting a child seat,
    /// and prevents core-briefed read-only review seats from restarting depth to spawn child agents.
    pub(crate) fn check_depth(&self, caller_id: &str) -> Result<(), String> {
        let limit = crate::caps::Limits::from_features(&self.settings.features).depth;
        if self.session_depth(caller_id) >= limit || self.is_core_review_seat(caller_id)? {
            return Err(crate::caps::Refusal::Depth { limit }.to_string());
        }
        Ok(())
    }

    /// Validates that `launch`'s account is permitted for `caller` and returns the account label to audit
    /// when only `lead_any` admitted the start.
    fn check_start_account(
        &self,
        caller: &crate::grants::Caller,
        launch: &Launch,
        remote: bool,
    ) -> Result<Option<String>, String> {
        if !remote
            && launch
                .routing
                .as_ref()
                .is_some_and(|r| r.plan.caller.as_ref() == Some(&caller.id))
        {
            super::launch_plan::validate(self, launch)?;
            return Ok(None);
        }
        let default = self.default_account(launch.start.kind, remote);
        if !matches!(launch.start.kind, AgentKind::Shell | AgentKind::Acp)
            && launch.account != self.caller_account(caller, remote)
            && default.as_ref() != Some(&launch.account)
            && (launch.account.is_none()
                || (launch.account != self.place_account(caller, remote)
                    && !self.lead_any(caller, remote)))
        {
            return Err("a session can start sessions only on its own account".into());
        }
        Ok((launch.account.is_some()
            && !matches!(launch.start.kind, AgentKind::Shell | AgentKind::Acp)
            && launch.account != self.caller_account(caller, remote)
            && launch.account != self.place_account(caller, remote)
            && default.as_ref() != Some(&launch.account))
        .then(|| launch.account.clone())
        .flatten())
    }

    /// Enforces bot-conversation privacy (`start.resume` and whitespace-free approved or caller args naming a bot's id)
    /// and `breaker_open`/`SAFETY_LIMIT` on resumed starts.
    fn check_resumed(
        &self,
        ledger: &crate::ledger::LedgerSnapshot,
        launch: &Launch,
        admission: Admission<'_>,
    ) -> Result<(), String> {
        if launch.start.kind == AgentKind::Shell {
            return Ok(());
        }
        if matches!(admission, Admission::PlainChild | Admission::Reserved) {
            let args = (launch.start.resume.iter())
                .chain(&launch.approved_args)
                .chain(&launch.start.args);
            let same_acp = |row: &Session| {
                row.kind != AgentKind::Acp || row.acp_agent.as_ref() == launch.start.args.first()
            };
            // One word with the id counts, and so does an option or a command with it, also with a space inside.
            // The agents read an id in capitals and without dashes too. Any other text only mentions the id, unless it
            // ends in the stored file of the chat.
            let plain = |text: &str| text.trim().to_ascii_lowercase().replace('-', "");
            let arg_names = |arg: &str, id: &str| {
                let name = arg.trim_start().starts_with(['-', '/']);
                let (arg, id) = (plain(arg), plain(id));
                let word = name || !arg.chars().any(char::is_whitespace);
                arg == id
                    || id.len() >= 16
                        && (word && arg.contains(&id) || arg.ends_with(&format!("{id}.jsonl")))
            };
            // Named limits: a conversation named by its title, and "continue the latest" without an id.
            let bot = |row: &Session| {
                row.teammate.is_some()
                    && row.kind == launch.start.kind
                    && same_acp(row)
                    && (row.agent_session_ids())
                        .any(|id| args.clone().any(|arg| arg_names(arg, id)))
            };
            if super::start::limit::rows(self).any(bot) {
                return Err("This is the conversation of a bot; only the user can resume it. Its Lead opens the bot with nunchiro team open.".into());
            }
        }
        if launch.start.resume.is_none() {
            return Ok(());
        }
        let prior = self.prior_runs(&launch.start, &launch.project);
        let seated = || prior.iter().find_map(|id| ledger.of_seat(id));
        let task = ledger.of_worktree(&launch.cwd).or_else(seated);
        let Some(task) = task else {
            return Ok(());
        };
        if task.watch.breaker_open {
            return Err(crate::ledger::breaker::open_refusal(&task.id));
        }
        let live = |s: &str| !prior.iter().any(|p| p == s) && self.seat_now(s).live;
        crate::ledger::under_limit(ledger.tasks(), &task.place, &live, &|_| None)
    }

    /// `remote`: this request came forwarded from another machine (ticket 32: per request, never remembered).
    pub(crate) fn start_granted(
        &mut self,
        caller: &crate::grants::Caller,
        launch: &Launch,
        remote: bool,
    ) -> Result<Session, String> {
        self.start_granted_as(caller, launch, remote, Admission::PlainChild, |_| Ok(()))
    }

    pub(crate) fn start_granted_as(
        &mut self,
        caller: &crate::grants::Caller,
        launch: &Launch,
        remote: bool,
        admission: Admission<'_>,
        commit: impl FnOnce(&mut Self) -> Result<(), String>,
    ) -> Result<Session, String> {
        check_vault_start(self, caller)?;
        // ORCH-2 K7 TOCTOU re-check under lock: enforce global `orch.depth` on all non-shell starts (including resume).
        if launch.start.kind != AgentKind::Shell {
            self.check_depth(&caller.id)?;
        }
        let worktree = launch.project != caller.project;
        if worktree && remote && !self.created_worktree(caller, &launch.project)? {
            return Err("outside session grants".into());
        }
        if remote
            && let Some(folder) = &launch.folder
            && self
                .entries
                .get(&caller.id)
                .is_none_or(|e| &e.meta.cwd != folder)
            && !self.created_worktree(caller, folder)?
        {
            return Err("outside session grants".into());
        }
        let lead_line = self.check_start_account(caller, launch, remote)?;
        let ledger = crate::ledger::Ledger::open(&self.home);
        let now = ledger.snapshot()?;
        let origin = super::seats::lead_origin_in(self, &caller.id, &now)?;
        let lead = origin.as_ref().map(|(key, _)| key.clone());
        let in_task = (launch.start.kind != AgentKind::Shell && launch.start.resume.is_none())
            .then(|| launch.cwd.clone())
            .and_then(|cwd| Some((now.of_worktree(&cwd)?.clone(), cwd)));
        let seat_in = in_task
            .as_ref()
            .filter(|(t, _)| t.lead == lead && origin.is_some_and(|(_, p)| t.place == p))
            .map(|(_, cwd)| cwd.clone());
        if seat_in.is_some() {
            self.task_caller(Some(caller), None)?
                .check_staffing(self.session_depth(&caller.id))?;
        }
        if launch.start.kind != AgentKind::Shell {
            let in_task = now.of_worktree(&launch.cwd).map(|t| t.place.clone());
            let project =
                fs::canonicalize(&launch.project).unwrap_or_else(|_| launch.project.clone());
            let own = self.session_place(&caller.id).ok();
            for place in [in_task, Some(project), own].into_iter().flatten() {
                crate::ledger::goal::seat_gate(&now.place(&place), queue::now_ms())?;
            }
        }
        self.check_resumed(&now, launch, admission)?;
        let read_only = self.task_start_gate(&now, launch, in_task.as_ref(), &caller.id)?;
        // Codex security look P2: the line is the audit of the start, so it is written first and a refused write
        // (a full room) refuses the start.
        if let Some(account) = &lead_line {
            self.lead_any_line(caller, launch, account)?;
        }
        let parent = match admission {
            Admission::Replacement(old) => {
                self.entries.get(old).and_then(|e| e.meta.parent.clone())
            }
            _ => Some(caller.id.clone()),
        };
        // A busy worktree retries the grant checks while the reservation is still held.
        commit(self)?;
        let mut child = launch.start_as(self, Some(&caller.id), admission)?;
        // The task is the caller's words, so what the caller read from outside comes with it.
        super::memory::pass_on(self, &caller.id, &child.id);
        if let Some(cwd) = &seat_in {
            self.record_child_seat(&ledger, cwd, &child, read_only);
        } else {
            self.observe_child_worktree(
                &ledger,
                in_task.as_ref(),
                (&caller.id, lead.as_deref()),
                &child,
                !read_only,
                launch.worktree_created.is_created(),
            );
        }
        if let Some(parent) = &parent {
            super::start::limit::set_parent(self, &child.id, parent);
        }
        if worktree {
            self.grants
                .worktrees
                .insert(child.id.clone(), launch.project.clone());
        }
        // V2.5-30: the parent link on the stored record outlives a core restart (the grants map does not). The child
        // already runs, so a failed save is logged, not returned; the next save writes it.
        child.parent = parent;
        // After one Codex look: a session's own start never takes a teammate's seat, also when it resumes a seat's
        // conversation (the resumed run would carry the mark, and a lead's mark opens its place's teammates). A seat
        // is marked only by `team::open_seat`, after this.
        child.teammate = None;
        // Codex security MUST (w20-h): nor the close rights of the run it resumes (a local agent can name any ended
        // run's conversation in its project); `resumed_from` stays, for the room's names only.
        child.owned_from.clear();
        if let Some(entry) = self.entries.get_mut(&child.id) {
            entry.meta.teammate = None;
            entry.meta.owned_from.clear();
        }
        if let Err(e) = self.save() {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Sessions,
                format_args!("parent link not saved yet: {e}"),
            );
        }
        Ok(child)
    }
    fn record_child_seat(
        &mut self,
        ledger: &crate::ledger::Ledger,
        cwd: &Path,
        child: &Session,
        read_only: bool,
    ) {
        let seated = self.seat_child(ledger, cwd, child, read_only);
        match seated {
            Some(Ok(task)) => {
                role_skills::carry_child(self, &child.id, task.role_of(&child.id));
                if let Err(e) = ledger.seat_kind(&child.id, child.kind) {
                    crate::digest::faults::record(
                        &self.home,
                        crate::digest::faults::Place::Tasks,
                        format_args!("ledger seat agent not recorded: {e}"),
                    );
                }
                crate::events::tasks(&task.place)
            }
            None => {}
            Some(Err(e)) => crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Tasks,
                format_args!("ledger seat not recorded: {e}"),
            ),
        }
    }
    // v1a-16: exactly the path of a present managed worktree of the caller's project that this session created.
    // v1a-21: a busy worktree lock is reported as busy instead of a refusal; v1a-22: `past_busy_worktree` retries it.
    fn created_worktree(
        &self,
        caller: &crate::grants::Caller,
        project: &Path,
    ) -> Result<bool, String> {
        let listed = self
            .worktree_plan(
                Some(caller),
                Request::Worktree {
                    operation: "list".into(),
                    project: Some(caller.project.clone()),
                    path: None,
                    branch: None,
                    base: String::new(),
                    label: String::new(),
                    from: None,
                    confirm: None,
                },
            )
            .and_then(WorktreePlan::execute);
        match listed {
            Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::WorktreeBusy) => Err(e),
            listed => Ok(listed.is_ok_and(|(worktrees, _)| {
                worktrees.iter().any(|w| {
                    w.path == project && !w.missing && w.creator.as_deref() == Some(&caller.id)
                })
            })),
        }
    }
    /// v1a-22: runs `f` under the registry lock, retrying a busy worktree lock for 500 ms with the registry
    /// released between tries; returns the guard `f` last succeeded under. Ticket 396: an answer waiting for a resize
    /// redraw retries the same way and, still not redrawn, gets the usual refusal.
    pub(crate) fn past_busy_worktree<T>(
        registry: &std::sync::Mutex<Sessions>,
        mut f: impl FnMut(&mut Sessions) -> Result<T, String>,
    ) -> Result<(std::sync::MutexGuard<'_, Sessions>, T), String> {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
        loop {
            let mut sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            match f(&mut sessions) {
                Err(e)
                    if matches!(
                        CoreRefusalCode::parse(&e),
                        Some(CoreRefusalCode::WorktreeBusy | CoreRefusalCode::ScreenRedrawing)
                    ) && std::time::Instant::now() < until =>
                {
                    drop(sessions);
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(e) if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::ScreenRedrawing) => {
                    return Err(NOT_ON_SCREEN.into());
                }
                result => return result.map(|t| (sessions, t)),
            }
        }
    }
    fn prepare_agent_call(
        &mut self,
        caller: &crate::grants::Caller,
        request: &mut Request,
    ) -> Result<(), String> {
        if let Request::Session(SessionReq::AgentGet { id }) = request
            && id == "self"
        {
            *id = caller.id.clone();
        }
        self.check_agent(caller, request)?;
        self.pass_outside(&caller.id, request);
        Ok(())
    }

    fn agent_machine_list(&self, caller: &crate::grants::Caller) -> Response {
        if self.grants.remote.contains(&caller.id) {
            return Err("machine list is local to this Mac".into());
        }
        crate::machines::list_cached(self, Some(&caller.project))
    }

    fn answer_as_agent(
        &mut self,
        caller: &crate::grants::Caller,
        item: &str,
        answer: &crate::queue::Answer,
        confirmed: bool,
    ) -> Response {
        let asked = self.queue.decision(item)?;
        let writes = super::hands_steer::writes(&asked, answer);
        let target = asked.session_id;
        let send = self.begin_send(
            &caller.id,
            &target,
            format!(
                "answer: {}",
                serde_json::to_string(answer).map_err(|e| e.to_string())?
            ),
            vec![],
            false,
            "attempting",
        )?;
        let result = self.answer(item, answer.clone(), confirmed);
        self.finish_send(
            &target,
            &send.id,
            if result.is_ok() {
                "delivered"
            } else {
                "failed"
            },
        )?;
        if writes {
            return super::hands_steer::agent_wrote(self, &target, result);
        }
        result
    }

    pub(crate) fn handle_agent(
        &mut self,
        caller: &crate::grants::Caller,
        mut request: Request,
    ) -> Response {
        let stop_point = self.send_meta.stop_point.take(); // also when this request is refused
        self.changed(); // as `handle`: an agent's request may change what a window's snapshot reads
        bring_current(self, &request)?;
        self.prepare_agent_call(caller, &mut request)?;
        match &request {
            Request::Machine(MachineReq::MachineList) => {
                return self.agent_machine_list(caller);
            }
            Request::Session(SessionReq::AgentSend { id, text })
            | Request::Chat(ChatReq::SendText { id, text, .. }) => {
                let reply = self.send(&caller.id, id, text.clone(), vec![], false);
                return super::hands_steer::agent_wrote(self, id, reply);
            }
            Request::Session(SessionReq::AgentPrompt { id, text }) => {
                let reply = seats::agent_prompt(self, &caller.id, id, text.clone(), stop_point);
                return super::hands_steer::agent_wrote(self, id, reply);
            }
            // v25-sendkeys: a session caller's steer takes the same checks as its own Esc and prompt.
            Request::Chat(ChatReq::SteerNow { id, text, seen }) => {
                let reply = self.steer_now(&caller.id, id, text.clone(), seen);
                return super::hands_steer::agent_wrote(self, id, reply);
            }
            Request::Chat(ChatReq::SendKeys { id, keys, .. })
            | Request::Session(SessionReq::AgentKeys { id, keys }) => {
                // v1a-23: the target's project; r2 (S1): a remote caller also needs the flag its machine delegated
                // (`remote_policy` puts it on `caller.project`), never only this machine's own setting.
                let enabled = self.answers_on(id)
                    && (!self.grants.remote.contains(&caller.id)
                        || self.settings.agent_answers_exact(&caller.project));
                let reply = self.agent_keys(&caller.id, id, keys.clone(), enabled);
                return super::hands_steer::agent_wrote(self, id, reply);
            }
            Request::Approval(ApprovalReq::Answer {
                item,
                answer,
                confirmed,
            }) => return self.answer_as_agent(caller, item, answer, *confirmed),
            // Ticket 993: only what the caller may read (`check_agent` refused every session that is no lead's seat).
            req if is_agent_schedule(req) => return self.handle_agent_schedule(caller, &request),
            Request::Approval(ApprovalReq::ConfigPropose { proposal }) => {
                return super::library::propose(self, &caller.id, proposal.clone());
            }
            Request::SkillPropose { .. } => {
                return crate::team::skills::propose_from_agent(self, caller, &request);
            }
            _ if self.is_bot_seat_call(&request) => {
                return self.handle_bot_seat_call(caller, &request);
            }
            Request::Approval(ApprovalReq::OutboxStage { .. }) => {
                return self.outbox_stage(caller, &request);
            } // ticket 1002
            Request::Approval(ApprovalReq::OutboxSpend { tool, args_hash }) => {
                return self.outbox_spend(caller, tool, args_hash);
            }
            // V2-1b: a session caller's close never ends an agent its holder no longer answers for.
            Request::Session(SessionReq::Close { id }) => {
                self.not_the_coordinator(id)?;
                return self.close(id, false, false);
            }
            Request::Session(SessionReq::SessionTidy { id, why }) => {
                return self.tidy_session(caller, id, why, queue::now_ms());
            }
            Request::Session(SessionReq::Resize { id, cols, rows }) => {
                // v1a-75: a session agent's resize never arms the V1A-71 grace, or it could keep a gone prompt's card.
                // Nor does it keep the screen for `restore_undrawn` (which holds the card and arms that grace): after
                // an agent's resize the screen is blank until the agent redraws, as before (Codex look on wave 14).
                self.resize_pty(id, *cols, *rows)?;
                self.entry(id)?.observer.unredrawn = None;
                return Ok(Reply::Ack);
            }
            _ => {}
        }
        // Ticket 571: the room stamps this caller as the sender.
        if room::is_room(&request) {
            return self.room(Some(caller), request);
        }
        // V2.5-35 (ticket 183): a session's board requests carry the caller the core resolved (token, peer check).
        if is_agent_board(&request) {
            return self.board(crate::board::rights::Writer::Session(&caller.id), request);
        }
        if let Request::Session(
            SessionReq::List | SessionReq::Snapshot | SessionReq::AgentList { .. },
        ) = request
        {
            // V2.5-30: `--mine` is the caller's direct children; the caller is the token's or the peer-checked session.
            let mine = matches!(
                request,
                Request::Session(SessionReq::AgentList { mine: true })
            );
            return Ok(Reply::Snapshot {
                sessions: self
                    .started_order()
                    .filter(|e| self.grants.owns(caller, &e.meta)) // v1a-23: every session, unless remote
                    .filter(|e| self.token_reaches(caller, &e.meta)) // ticket 573: a project token's project
                    .filter(|e| !mine || self.started_by(&e.meta, &caller.id))
                    .map(|e| self.snapshot_session(&e.meta))
                    .collect(),
                keep_awake_held: crate::keep_awake::held(), // V2-CF5
                problem: None, // v2-5b: the core's own problems are the owner's
                board_decisions: vec![], // v1b-18: board decisions are the owner's
                owner_decisions: vec![], // v1a-23: so are the waiting owner items
                asks: vec![],  // and every ask's projection
            });
        }
        self.handle(request)
    }
    /// Returns a snapshot of every tracked session (used by board close-guard off-lock checks).
    pub(crate) fn snapshot_sessions(&self) -> Vec<Session> {
        self.entries
            .values()
            .map(|e| self.snapshot_session(&e.meta))
            .collect()
    }
    /// V2.5-35: every board request, under the registry lock, with the live sessions the rights check reads.
    pub(super) fn board(&self, writer: crate::board::rights::Writer, request: Request) -> Response {
        let mut sessions = self.snapshot_sessions();
        for s in &mut sessions {
            s.attention.waiting |= super::room::waits_for_owner(self, &s.id);
        }
        let merging: Vec<String> = self
            .queue
            .owner_items()
            .into_iter()
            .filter_map(|i| match i.owner {
                Some(queue::OwnerAsk::Merge { task, .. }) => Some(task),
                _ => None,
            })
            .collect();
        let mut reply = crate::board::rights::serve_with_merging(
            &self.home, &sessions, writer, request, &merging,
        )?;
        if let Reply::BoardSnapshot { board } = &mut reply {
            crate::board::task_cards_by_merge(board, &merging);
            // A session reads the words of a card with `task show`, which passes their outside mark on.
            if matches!(writer, crate::board::rights::Writer::Session(_)) {
                for card in board.cards.iter_mut().filter_map(|c| c.as_object_mut()) {
                    card.remove("lines");
                    card.remove("notes");
                }
            }
        }
        Ok(reply)
    }
    pub fn authorize_hook(&self, token: &str, request: &Request) -> bool {
        match request {
            Request::Session(SessionReq::Hook { id, .. }) => self
                .entries
                .get(id)
                .is_some_and(|e| token_matches(e, token)),
            _ => false,
        }
    }
}
/// V2-1b: whether `token` is this session's: its agent's token (by hash, in constant time) or the in-memory alias an
/// inside peer's owner token is swapped for.
fn token_matches(entry: &Entry, token: &str) -> bool {
    let presented = store::token_sha256(token);
    entry
        .token_hash
        .as_ref()
        .is_some_and(|h| crate::server::token_equal(presented.as_bytes(), h.as_bytes()))
        || entry
            .token
            .as_ref()
            .is_some_and(|t| crate::server::token_equal(token.as_bytes(), t.as_bytes()))
}

fn check_locked_remote(
    sessions: &Sessions,
    caller: &crate::grants::Caller,
    request: &Request,
    refused: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    match request {
        Request::Machine(MachineReq::Remote { .. }) => {
            Err(crate::machines::place::local_only_refusal(
                crate::machines::place::SeatClass::ChiefOfStaff,
            ))
        }
        Request::Machine(MachineReq::PlaceStart { machine, start, .. }) => {
            if let Some(m) = machine.as_deref().map(str::trim).filter(|s| !s.is_empty())
                && !crate::machines::place::is_local_word(m)
                && !m.eq_ignore_ascii_case("auto")
            {
                return Err(crate::machines::place::local_only_refusal(
                    crate::machines::place::SeatClass::ChiefOfStaff,
                ));
            }
            match start.as_ref() {
                Request::Session(SessionReq::Start { .. }) => sessions.check_locked(caller, start),
                _ => refused(),
            }
        }
        _ => refused(),
    }
}
