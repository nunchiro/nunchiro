//! The end of sessions.rs, moved out whole on 2026-11-20 (the publish scan's 1 MiB limit): `handoff_send`,
//! `problem_fix`, restarts and the ACP sessions' launch and sends.
use super::*;

/// v2-3b: `handoff_send` for the window and the owner socket. Nothing is written to any PTY unless the text passes;
/// a new or resumed target is prepared off the registry lock, like `start`.
pub(crate) fn handoff_send(
    registry: &std::sync::Mutex<Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    request: &ChatReq,
) -> Response {
    let ChatReq::HandoffSend {
        from,
        to,
        text,
        acp_agent,
        model,
        effort,
    } = request
    else {
        return Err("not a hand-off".into());
    };
    let (to, acp_agent) = (*to, acp_agent.as_deref());
    // OD28-01i: the model and effort the target starts on (`handoff_target` checks them).
    let pick = (model.as_deref(), effort.as_deref());
    let text = crate::chat::handoff::outgoing(text);
    if text.trim().is_empty() {
        return Err("nothing to send".into());
    }
    crate::delivery::check_text(to, &text)?;
    // Ticket 39: before any lookup or prepare, and again under the lock that starts and sends.
    let stopped = || stopping.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst));
    if stopped() {
        return Err("core is stopping".into());
    }
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    // Bound first: a guard taken in a `match` scrutinee would live through `prepare` (version probe, worktree).
    let target = lock()?.handoff_target(from, to, acp_agent, pick)?.1;
    let prepared = match target {
        Ok(_) => None,
        Err(launch) => {
            // A new seat for the handoff waits under memory pressure as the window's start (a resume never does).
            let who = crate::pressure::Who::Window;
            crate::pressure::check_start(&launch.start, who, false, "handoff")?;
            Some(launch.prepare()?)
        }
    };
    #[cfg(test)]
    if let Some(hook) = BEFORE_DECIDE.take() {
        hook(registry);
    }
    let mut sessions = lock()?;
    if stopped() {
        return Err("core is stopping".into());
    }
    // Decided again under the lock that starts and sends: a handoff that ran meanwhile may have started or resumed
    // the target (then the prepared launch is dropped and rolled back), or given `from` its conversation.
    let (conversation, target) = sessions.handoff_target(from, to, acp_agent, pick)?;
    let target = match (target, prepared) {
        (Ok(id), _) => id,
        // The prepared launch must be the one decided now (a new session, or a resume of the same conversation).
        (Err(now), Some(mut launch)) if same_start(&now.start, &launch.start) => {
            let session = match sessions.start_with_parent(&launch, Some(from)) {
                Ok(session) => session,
                // V2-4b: an ACP agent that cannot start leaves a failed row with its card (none for an entry that
                // is not approved or changed: the window opens the setup sheet).
                Err(e) if launch.start.kind == AgentKind::Acp => {
                    return sessions.start_failed(&launch.start, e);
                }
                Err(e) => return Err(e),
            };
            launch.committed = true;
            // OD28-01i: a hand-off's pick must apply exactly, or its text stays stopped in the new chat (a plain
            // start with an unlisted model keeps the agent's own, ticket 358). Still unapplied: the agent's
            // handshake is read under this lock only after the text is queued below.
            if let Some(acp) = sessions
                .entries
                .get_mut(&session.id)
                .and_then(|e| e.acp.as_mut())
            {
                acp.strict_start_pick();
            }
            session.id
        }
        // Anything else is dropped here, which rolls the prepared launch back.
        (Err(_), _) => return Err("handoff target changed; try again".into()),
    };
    sessions.handoff_finish(from, &target, &conversation, text)
}
/// Ticket 39: whether a prepared hand-off launch starts what is decided now: every field the start uses (a field
/// added to `StartSession` fails to compile here until it is compared).
pub(super) fn same_start(a: &StartSession, b: &StartSession) -> bool {
    let StartSession {
        kind,
        project,
        worktree,
        label,
        args,
        model,
        effort,
        resume,
        account,
    } = a;
    (
        kind, project, worktree, label, args, model, effort, resume, account,
    ) == (
        &b.kind,
        &b.project,
        &b.worktree,
        &b.label,
        &b.args,
        &b.model,
        &b.effort,
        &b.resume,
        &b.account,
    )
}

/// V2-5b: a problem card's fix. The ended session starts again as it ran (its conversation resumed when there is one),
/// or once without Nunchiro hooks; a fresh start closes the old row once the new one runs (a resume replaces it).
/// Owner and window only; a running session is refused, so no screen text can restart a working one.
pub(crate) fn problem_fix(
    registry: &std::sync::Mutex<Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    id: &str,
    fix: crate::problems::Fix,
) -> Response {
    let lock = || registry.lock().map_err(|_| "session registry unavailable");
    if fix == crate::problems::Fix::TrustVersion {
        let home = lock()?.home().to_path_buf();
        crate::agent_canary::trust(&home);
        return Ok(Reply::Ack);
    }
    let mut launch = lock()?.restart_launch(id, fix)?;
    launch.without_hooks = fix == crate::problems::Fix::StartWithoutHooks;
    let mut launch = launch.prepare()?;
    let mut sessions = lock()?;
    // Checked again under the lock that starts: the row may have been closed or restarted meanwhile.
    sessions.restart_launch(id, fix)?;
    if stopping.is_some_and(|s| s.load(std::sync::atomic::Ordering::SeqCst)) {
        return Err("core is stopping".into());
    }
    let prior_placed_by = sessions
        .entries
        .get(id)
        .and_then(|e| e.meta.placed_by.clone());
    let mut session = sessions.start_with_parent(&launch, Some(id))?;
    if session.placed_by.is_none()
        && let Some(pb) = prior_placed_by
        && let Some(entry) = sessions.entries.get_mut(&session.id)
    {
        entry.meta.placed_by = Some(pb.clone());
        session.placed_by = Some(pb);
        if let Err(e) = sessions.save() {
            eprintln!("problem fix: placed_by not saved yet: {e}");
        }
    }
    launch.committed = true;
    // The new session runs either way: a failed close of the old row is logged, not returned. V2-6d: the core's own
    // close of a replaced row, so it closes at once (no Undo, and the user's pending close keeps its window).
    if sessions.entries.contains_key(id)
        && let Err(e) = sessions.close_now(id, true)
    {
        eprintln!("problem fix: closing {id} failed: {e}");
    }
    Ok(Reply::Started {
        session,
        placed: None,
    })
}

impl Sessions {
    /// V2-5b: the launch that starts an ended session again, as the window's v1a-33 restart does.
    pub(crate) fn restart_launch(
        &self,
        id: &str,
        fix: crate::problems::Fix,
    ) -> Result<Launch, String> {
        let entry = self.entries.get(id).ok_or("unknown session")?;
        let meta = &entry.meta;
        if meta.side_chat {
            return Err("Side chat is temporary; open a new side chat".into());
        }
        // Ticket 286: a session whose agent ended (its shell still Running) restarts like an exited one.
        if meta.state == SessionState::Closed || entry.agent_live() {
            return Err("only an ended session can be restarted".into());
        }
        // A shell keeps no record of a login tab's account folder: started again it could sign in elsewhere.
        if meta.kind == AgentKind::Shell {
            return Err("start this shell again by hand".into());
        }
        // Only the fix the session's own card offers.
        let offered = match fix {
            crate::problems::Fix::Restart => crate::problems::Case::Unexpected,
            crate::problems::Fix::StartWithoutHooks => crate::problems::Case::HookTrust,
            crate::problems::Fix::TrustVersion => crate::problems::Case::AgentChanged, // answered before this
        };
        if meta.problem.as_ref().map(|p| p.case) != Some(offered) {
            return Err("this card offers another fix".into());
        }
        let resume = meta.agent_session_id.clone().filter(|_| {
            meta.kind == AgentKind::Codex || self.queue.attention(id).completion_seq > 0
        });
        let args = match (&resume, &entry.args) {
            (None, Some(args)) => args.clone(),
            _ => vec![],
        };
        if resume.is_none() && meta.cwd != meta.project {
            return Err("this session ran in a worktree; start it again there by hand".into());
        }
        let mut launch = self
            .launch(StartSession {
                kind: meta.kind,
                project: meta.project.clone(),
                worktree: false,
                label: meta.label.clone(),
                args,
                model: meta.model.clone(),
                effort: meta.effort.clone(),
                account: meta.account.clone().filter(|_| resume.is_none()),
                resume,
            })
            .owner_start()
            .with_inherited_machine_cap(meta.machine_access);
        launch.teammate = meta.teammate.clone();
        super::start::carry_grants_from_meta(self, &mut launch, meta);
        launch.home_lock |= meta.home_lock;
        launch.no_mcp |= meta.no_mcp;
        launch.hands_requested = false;
        launch.hands_carried |= meta.reach.is_some_and(|r| r.hands);
        if meta.home_lock {
            if !launch.grant_source_ids.iter().any(|s| s == id) {
                launch.grant_source_ids.push(id.to_string());
            }
            for folder in &meta.folders {
                if !launch.inherited_folders.contains(folder) {
                    launch.inherited_folders.push(folder.clone());
                }
            }
        }
        Ok(launch)
    }
    /// V2-5b: an owner's Start whose agent is missing still gets a tab: a failed session showing its card. Any other
    /// error is returned as it was.
    pub(crate) fn start_failed(&mut self, start: &StartSession, error: String) -> Response {
        self.start_failed_at(start, None, error)
    }
    pub(crate) fn start_failed_at(
        &mut self,
        start: &StartSession,
        folder: Option<&Path>,
        error: String,
    ) -> Response {
        let (acp_agent, problem) = failed_card(start, &error);
        let (Some(problem), Ok(project)) = (problem, fs::canonicalize(&start.project)) else {
            return Err(error);
        };
        let cwd = folder
            .map(|p| managed_start_folder(&self.home, &self.settings, &project, p))
            .transpose()?
            .unwrap_or_else(|| project.clone());
        let id = store::new_id()?;
        self.queue.register(&id, start.kind, queue::now_ms())?;
        let meta = failed_session_meta(id.clone(), start, project, cwd, acp_agent, problem);
        let read_only = crate::caps::launched_read_only(start.kind, &start.args);
        self.entries.insert(
            id.clone(),
            failed_entry(meta.clone(), start.args.clone(), read_only),
        );
        self.queue.close(&id, true)?;
        if let Err(e) = self.save() {
            self.entries.remove(&id);
            return Err(e);
        }
        // V2-4b: a Claude entry refused for lack of an API key keeps its V2-4a reply (the refusal as an error) beside
        // the failed row that carries its one-line card.
        if meta.problem.as_ref().map(|p| p.case) == Some(crate::problems::Case::AcpRefused) {
            return Err(error);
        }
        Ok(Reply::Started {
            session: self.snapshot_session(&meta),
            placed: None,
        })
    }
}

/// V2-4b: a failed start's card and, for an ACP agent, the agent it names (`start.args[0]`); an entry not approved or
/// changed is no card.
fn failed_card(
    start: &StartSession,
    error: &str,
) -> (Option<String>, Option<crate::problems::Problem>) {
    let acp_agent = (start.kind == AgentKind::Acp)
        .then(|| start.args.first().cloned())
        .flatten();
    let problem = match &acp_agent {
        Some(name) => crate::problems::acp_failed(&crate::acp::label_of(name), error),
        None => crate::problems::start_failed(start.kind, error),
    };
    (acp_agent, problem)
}

fn clear_acp_prior(queue: &mut queue::Queue, old: &str, id: &str) -> Result<(), String> {
    queue.prepare_resume(old, id)?;
    for item in queue.items_of(id) {
        if item.scope == "acp" {
            queue.remove(&item.id)?;
        }
    }
    Ok(())
}

fn verify_acp_home_isolation(home: &Path, acp_agent: &str, launch: &Launch) -> Result<(), String> {
    if !launch.home_lock {
        return Ok(());
    }
    let needs_off = launch
        .effective_grants
        .as_ref()
        .is_some_and(|g| g.native_mcp == crate::api::NativeMcp::Off);
    if !needs_off {
        return Ok(());
    }
    let variant = crate::acp::isolation::identify_variant(home, acp_agent);
    if !crate::acp::isolation::is_isolation_proved(home, &variant.key) {
        return Err(
            nunchiro_safety::grants::GrantsRefusal::AcpIsolationUnproved {
                variant: variant.label,
            }
            .to_string(),
        );
    }
    Ok(())
}

fn launch_granted_folders(launch: &Launch) -> Vec<PathBuf> {
    launch
        .daily_sandbox
        .as_ref()
        .map_or_else(Vec::new, |s| s.granted_folders.clone())
}

fn prior_conversation(entries: &BTreeMap<String, Entry>, prior: &[String]) -> Option<String> {
    prior
        .iter()
        .find_map(|id| entries[id].meta.conversation.clone())
}

fn acp_machine_access(
    entries: &BTreeMap<String, Entry>,
    launch: &Launch,
    prior: &[String],
) -> Option<crate::machines::MachineAccess> {
    launch
        .capped()
        .or_else(|| launch.effective_machine_access())
        .into_iter()
        .chain(super::start::prior_machine_access(entries, prior))
        .min()
}

fn acp_entry(meta: Session, token: String, launch: &Launch, acp: crate::acp::Acp) -> Entry {
    let linked = super::settings::linked_worktree::linked_parent(&launch.home, &meta.project);
    Entry {
        meta,
        pty: None,
        pty_size: None,
        token_hash: Some(store::token_sha256(&token)),
        token: Some(token),
        stale: None,
        observer: waiting::Observer::default(),
        delivery: EntryDelivery::default(),
        switch: None,
        walk: None,
        walk_error: None,
        skip_chosen: false,
        skip_hold: None,
        args: None,
        read_only: launch.read_only,
        checkout_key: launch
            .checkout_key
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned(),
        readonly_sandbox: launch.readonly_sandbox.clone(),
        daily_sandbox: launch.daily_sandbox.clone(),
        permission: vec![],
        bypass_disabled: false,
        saved: Default::default(),
        probe: None,
        version_probe: None,
        acp: Some(acp),
        agent_ended: false,
        card_due: None,
        launch: None,
        linked,
    }
}

fn acp_launch_agent(launch: &Launch) -> Result<&str, String> {
    let start = &launch.start;
    match start.args.as_slice() {
        [name] => Ok(name.as_str()),
        [name, flag, ..]
            if flag == SIDE_CHAT_ARG
                && matches!(start.args.len(), 2..=4)
                && launch.read_only
                && start.resume.is_none()
                && !name.is_empty()
                && !name.starts_with('-') =>
        {
            launch.check_acp_side_chat_sandbox()?;
            Ok(name.as_str())
        }
        args if args.iter().any(|a| a == SIDE_CHAT_ARG) => {
            Err("invalid temporary Side chat launch".into())
        }
        _ => Err("an ACP session takes its agent name only (acp:<name>)".into()),
    }
}

// V2-4a: ACP sessions. The agent is a stdio child of the core (no PTY, no holder); it launches only at the
// `agents.toml` content a human approved, checked again right here under the lock that spawns it.
impl Sessions {
    /// The rows an ACP resume continues. Resumed only through `session/load` of a conversation this core recorded for
    /// the same agent.
    /// The bot an ACP start runs as: its own, else the one the sessions it resumes ran as, so the seat keeps it.
    fn acp_teammate(&self, launch: &Launch, prior: &[String]) -> Option<String> {
        launch.teammate.clone().or_else(|| {
            prior
                .iter()
                .find_map(|id| self.entries[id].meta.teammate.clone())
        })
    }
    fn acp_prior(&self, launch: &Launch, name: &str) -> Result<Vec<String>, String> {
        let start = &launch.start;
        Ok(match &start.resume {
            None => vec![],
            Some(resume) => {
                let prior: Vec<String> = self
                    .entries
                    .values()
                    .filter(|e| {
                        e.meta.kind == AgentKind::Acp
                            && e.meta.acp_agent.as_deref() == Some(name)
                            && e.meta.project == launch.project
                            && e.meta.agent_session_id.as_ref() == Some(resume)
                    })
                    .map(|e| e.meta.id.clone())
                    .collect();
                if prior.is_empty() {
                    return Err("no resumable session of this agent".into());
                }
                // Also while an earlier resume of it still loads (its prior rows stay until then, below).
                if prior
                    .iter()
                    .any(|id| self.entries[id].meta.state == SessionState::Running)
                    || self
                        .close_hold
                        .acp_loading
                        .values()
                        .any(|rows| rows.iter().any(|row| prior.contains(row)))
                {
                    return Err("conversation is already running".into());
                }
                prior
            }
        })
    }
    pub(super) fn spawn_acp(&mut self, launch: &Launch) -> Result<Session, String> {
        if launch.origin.is_some() {
            return Err("a token session runs only Claude".into()); // ticket 573
        }
        let start = &launch.start;
        let name = acp_launch_agent(launch)?;
        if start.account.is_some() || launch.account.is_some() || launch.config.is_some() {
            return Err("an ACP agent has no account; it signs in on its own".into());
        }
        let proof = crate::approval::check_agent(&self.home, name)?;
        let prior = self.acp_prior(launch, name)?;
        let daily_run = self.prepare_daily_run(launch);
        if launch.home_lock && daily_run.is_none() {
            return Err("the Home seat lock is missing from this start".into());
        }
        verify_acp_home_isolation(&self.home, name, launch)?;
        let resolved_mcp =
            crate::acp::mcp::resolve_for_launch(&self.home, launch.effective_grants.as_ref());
        let acp = crate::acp::Acp::spawn_with_readonly(
            &proof,
            &launch.cwd,
            &self.home,
            start.resume.clone(),
            launch.read_only,
            launch.readonly_sandbox.as_ref(),
            daily_run.as_ref().map(|(s, p)| (s, p.as_path())),
            &launch.permission,
            resolved_mcp.wire,
        )?;
        let id = launch.id.clone();
        match prior.first() {
            Some(old) => clear_acp_prior(&mut self.queue, old, &id)?,
            None => self.queue.register(&id, AgentKind::Acp, queue::now_ms())?,
        }
        // In memory only: the agent never sees it (its env is the allowed names); an inside peer's owner token is
        // swapped for it, so the agent CLI run from the agent acts as this session.
        let token = super::spawn::session_token()?;
        let meta = self.acp_session_meta(launch, name, &prior, &acp, &resolved_mcp.sent_names);
        // Ticket 1130 B-L3 round 3: the rows this run continues stay until `session/load` has succeeded (`refresh`
        // drops them then): the agent loads after this start, and a load that fails must leave the conversation, with
        // its id, in History.
        if !prior.is_empty() {
            self.close_hold.acp_loading.insert(id.clone(), prior);
        }
        super::launch::persist_daily_grants(&self.home, &id, &meta.folders);
        self.entries
            .insert(id.clone(), acp_entry(meta.clone(), token, launch, acp));
        if let Err(e) = self.save() {
            rollback_failed_acp_save(&mut self.entries, &mut self.close_hold.acp_loading, &id);
            return Err(e);
        }
        // shortcut: the agent's own list decides at apply time (`Acp::want` says an unlisted value in the chat and
        // leaves the agent's own), for the owner's start and an agent caller's alike.
        if start.model.is_some() || start.effort.is_some() {
            self.seat_wants(&id, start.model.clone(), start.effort.clone());
        }
        Ok(self.snapshot_session(&meta))
    }
    /// A queued send may go now: an ACP agent takes a prompt between turns, other agents by `delivery::ready`.
    pub(super) fn send_ready(&mut self, id: &str, snapshot: &Session) -> Result<bool, String> {
        // Ticket 1191: nothing goes into a stopped agent: it would read as delivered and wait unseen in its input. The
        // rows stay queued (the snapshot says "stuck") and go once it runs again, or the owner cancels them.
        if self.seat_stuck(id) {
            return Ok(false);
        }
        let entry = self.entry(id)?;
        Ok(match &entry.acp {
            Some(acp) => acp.ready() && !crate::delivery::blocked(&snapshot.pending),
            None => {
                let screen = entry.observer.screen.text();
                // Over once: a later question (a turn's permission prompt) restarts the quiet time, and no hold.
                entry.observer.unlisted = entry.observer.start_holds();
                !entry.observer.unlisted
                    && crate::delivery::ready(
                        snapshot.kind,
                        &snapshot.attention,
                        &snapshot.pending,
                        &screen,
                    )
                    && !dialog_up(&screen, snapshot.kind)
                    && !shown_settling(entry)
            }
        })
    }
    /// Whether an answer to an async question can go in while the turn runs: the screen is current and shows the input
    /// box (so no dialog), and no request waits (a permission's hook is known before its dialog draws).
    pub(super) fn steer_ready(&mut self, id: &str) -> Result<bool, String> {
        // Ticket 1191: a stopped agent takes nothing, as in `send_ready`.
        let blocked = crate::delivery::blocked(&self.queue.items_of(id)) || self.seat_stuck(id);
        let entry = self.entry(id)?;
        Ok(entry.acp.is_none()
            && !blocked
            && !entry.observer.behind
            && !shown_settling(entry)
            && composer(&entry.observer.screen.text(), entry.meta.kind).is_some())
    }
    /// An ACP send: Esc or Ctrl+C cancels the turn; text is one prompt. No other key reaches the agent.
    pub(super) fn acp_send(
        &mut self,
        id: &str,
        send: &crate::delivery::Send,
    ) -> Result<(), String> {
        let entry = self.entries.get_mut(id).ok_or("session not found")?;
        let acp = entry.acp.as_mut().ok_or("session is not running")?;
        let keys: Vec<String> = send.keys.iter().map(|k| k.to_ascii_lowercase()).collect();
        if keys.len() == 1
            && matches!(keys[0].as_str(), "esc" | "escape" | "ctrl+c")
            && send.content.is_empty()
        {
            return acp.cancel(&mut self.queue);
        }
        if !keys.iter().all(|k| k == "enter") || send.content.trim().is_empty() {
            return Err("an ACP agent takes a text prompt or Esc".into());
        }
        acp.prompt(&entry.meta, &mut self.queue, &send.content)
    }
    /// An ACP session's chat, from its `session/update`s; `None` for other sessions (their chat is the transcript).
    pub(crate) fn acp_chat(
        &self,
        id: &str,
        before: Option<u64>,
        after: Option<u64>,
    ) -> Option<Result<crate::chat::Page, String>> {
        let entry = self.entries.get(id)?;
        (entry.meta.kind == AgentKind::Acp).then(|| match &entry.acp {
            Some(acp) => acp.chat(before, after),
            // shortcut: the chat of an ended ACP run is kept in memory only; a restored or ended row shows none until
            // a resume replays it through `session/load`. Persist the feed if V2-4b needs ended chats.
            None => crate::chat::Feed::default().page(None),
        })
    }
    /// V2-CF4: what the tree needs to show a session's sub-agents, read-only: the children an ACP agent announced
    /// (`subagent_update`, in memory), else the metadata and transcript path the caller folds outside this lock.
    pub(crate) fn kids_source(
        &mut self,
        id: &str,
    ) -> Result<(crate::chat::kids::Kids, Option<KidsFold>), String> {
        let entry = self.entry(id)?;
        if entry.meta.kind == AgentKind::Acp {
            let kids = entry
                .acp
                .as_ref()
                .map_or_else(Default::default, |a| a.kids().clone());
            return Ok((kids, None));
        }
        let meta = entry.meta.clone();
        // The chat reads the same file: its own path when one was found. Look 11-17 v4 B S1-1: the confined locate
        // (a walk of the agent's sessions folder, which can be on a volume macOS holds behind a dialog) runs in the
        // caller, after this lock is released; under it every request waited on the walk.
        let path = entry.observer.transcript.clone();
        Ok((Default::default(), Some((meta, path))))
    }
}

impl Sessions {
    fn acp_session_meta(
        &self,
        launch: &Launch,
        name: &str,
        prior: &[String],
        acp: &crate::acp::Acp,
        sent_mcp_servers: &[String],
    ) -> Session {
        let start = &launch.start;
        Session {
            side_chat: start.args.iter().any(|arg| arg == SIDE_CHAT_ARG),
            stopped_sends: Vec::new(),
            codex_home: None,
            send_waits: Default::default(),
            side_parent: side_parent(start),
            side_split: side_split(start),
            machine: None,
            id: launch.id.clone(),
            kind: AgentKind::Acp,
            project: launch.project.clone(),
            cwd: launch.cwd.clone(),
            label: start.label.clone(),
            auto_label: false,
            closed_by_command: false,
            state: SessionState::Running,
            agent_session_id: None,
            prior_agent_session_ids: vec![],
            agent_version: None,
            untested: false,
            pid: Some(acp.pid()),
            completion_seq: 0,
            attention: Box::default(),
            pending: vec![],
            send_log: Default::default(),
            send_queue: vec![],
            model: None,
            effort: None,
            pending_switch: None,
            start_commit: launch.start_commit.clone(),
            artifacts: None,
            blocked: None,
            holder_status: None,
            config_dir: None,
            account: None,
            conversation: prior_conversation(&self.entries, prior),
            acp_agent: Some(name.to_string()),
            problem: None,
            without_hooks: false,
            no_history: false,
            account_tab: false,
            home_lock: launch.home_lock,
            reach: None,
            effective_grants: launch.effective_grants.as_ref().map(|g| {
                crate::api::EffectiveGrants {
                    mcp_servers: sent_mcp_servers.to_vec(),
                    ..g.clone()
                }
            }),
            placed_by: prior
                .iter()
                .find_map(|id| self.entries[id].meta.placed_by.clone()),
            browser_epoch: None,
            no_mcp: launch.no_mcp,
            strict_mcp: false,
            read_only: launch.read_only,
            home_mode: None,
            start_receipt: None,
            remote_worker: false,
            machine_access: acp_machine_access(&self.entries, launch, prior),
            permission_mode: None,
            canonical_mode: None,
            starting: false,
            start_held: false,
            at_box: false,
            draft_home: None,
            take_back: false,
            turnover: None,
            design_first: false,
            ran_mode: acp.effective_ran_mode(launch.ran_mode.as_deref()),
            mode_state: None,
            parent: None,
            teammate: self.acp_teammate(launch, prior),
            grants_bot: launch.effective_grants_bot(),
            resumed_from: vec![],
            owned_from: vec![],
            folders: launch_granted_folders(launch),
            level: None,
            schedule: None,
            token_origin: None,
            closed_at: None,
            ended_at: None,
            started_at: Some(queue::now_ms()),
            agent_ended: false,
            limit: None,
            folder_gone: false,
            ended_ask: None,
            modes: None,
            children: None,
            by_machine: None,
        }
    }
    fn prepare_daily_run(
        &self,
        launch: &Launch,
    ) -> Option<(crate::sandbox::DailyLock, std::path::PathBuf)> {
        launch.daily_sandbox.as_ref().map(|spec| {
            (
                spec.for_run(&self.home, &launch.id, None),
                crate::sandbox::daily::profile_path(&self.home, &launch.id),
            )
        })
    }
}

fn failed_session_meta(
    id: String,
    start: &StartSession,
    project: PathBuf,
    cwd: PathBuf,
    acp_agent: Option<String>,
    problem: crate::problems::Problem,
) -> Session {
    Session {
        side_chat: start.args.iter().any(|arg| arg == SIDE_CHAT_ARG),
        stopped_sends: Vec::new(),
        codex_home: None,
        send_waits: Default::default(),
        side_parent: side_parent(start),
        side_split: side_split(start),
        machine: None,
        id,
        kind: start.kind,
        cwd,
        project,
        label: start.label.clone(),
        auto_label: false,
        closed_by_command: false,
        state: SessionState::Failed,
        agent_session_id: None,
        prior_agent_session_ids: vec![],
        agent_version: None,
        untested: false,
        pid: None,
        completion_seq: 0,
        attention: Box::default(),
        pending: vec![],
        send_log: Default::default(),
        send_queue: vec![],
        model: start.model.clone(),
        effort: start.effort.clone(),
        pending_switch: None,
        start_commit: None,
        artifacts: None,
        blocked: None,
        holder_status: None,
        config_dir: None,
        account: None,
        conversation: None,
        problem: Some(problem),
        without_hooks: false,
        no_history: false,
        account_tab: false,
        home_lock: false, // a failed start runs nothing
        reach: None,
        effective_grants: None,
        placed_by: None,
        browser_epoch: None,
        no_mcp: false,
        strict_mcp: false,
        read_only: false, // a failed start runs nothing
        home_mode: None,
        start_receipt: None,
        remote_worker: false,
        machine_access: None,
        permission_mode: None, // CHAT-PERMCHIP
        canonical_mode: None,
        starting: false,
        start_held: false,
        at_box: false,
        draft_home: None,
        take_back: false,
        turnover: None,
        design_first: false,
        ran_mode: None,
        mode_state: None, // CHAT-MODELIST
        parent: None,     // V2.5-30
        teammate: None,
        grants_bot: None,
        resumed_from: vec![],
        owned_from: vec![],
        folders: vec![],
        level: None,
        schedule: None,
        token_origin: None, // ticket 573: an ACP agent or a failed start; `spawn_acp` refuses a token's
        closed_at: None,
        ended_at: None,
        started_at: Some(queue::now_ms()),
        agent_ended: false, // ticket 286
        limit: None,        // ticket 372: set per snapshot
        folder_gone: false, // look 1117 v13: set per snapshot
        ended_ask: None,    // look 1117 v10 N10-S3-3: set per snapshot
        modes: None,
        children: None,
        by_machine: None,
        acp_agent, // V2-4b: the sheet and the install page need the name
    }
}

fn rollback_failed_acp_save(
    entries: &mut BTreeMap<String, Entry>,
    acp_loading: &mut BTreeMap<String, Vec<String>>,
    id: &str,
) {
    if let Some(mut entry) = entries.remove(id)
        && let Some(acp) = entry.acp.as_mut()
    {
        acp.stop();
    }
    acp_loading.remove(id);
}

fn failed_entry(meta: Session, args: Vec<String>, read_only: bool) -> Entry {
    Entry {
        meta,
        pty: None,
        pty_size: None,
        token: None,
        token_hash: None,
        stale: None,
        observer: Default::default(),
        delivery: Default::default(),
        switch: None,
        walk: None,
        walk_error: None,
        skip_chosen: false,
        skip_hold: None,
        args: Some(args),
        read_only,
        checkout_key: None,
        readonly_sandbox: None,
        daily_sandbox: None,
        permission: vec![],
        bypass_disabled: false,
        saved: Default::default(),
        probe: None,
        version_probe: None,
        acp: None, // V2-4a
        agent_ended: false,
        card_due: None,
        launch: None,
        linked: None,
    }
}
