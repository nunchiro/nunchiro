//! Ending sessions: close's checks, leave, stop, and dropping old Closed rows and their files.
use super::*;
/// v1a-68 r3 (needs 2, 78): the closed shells whose view the core holds, at most `REPLAY_BYTES` each (16 MiB).
pub(super) const CLOSED_VIEWS: usize = 16;
/// Milliseconds since the first call in this process: the monotonic elapsed time plus the largest lead the wall clock
/// ever had over it. A Mac sleep stops `Instant` but not the wall clock, so it adds its length to the lead and ends the
/// Undo window; the lead never shrinks, so a wall clock set back afterwards cannot run this clock backwards and widen
/// the window. A core restart (clock back to 0) ends a pending close at `open`.
// shortcut: a wall clock set forward ends a pending close early and stays in the lead (it only shortens the window);
// upgrade only if users report lost Undos.
pub(crate) fn close_clock() -> u64 {
    static START: std::sync::OnceLock<(std::time::Instant, std::time::SystemTime)> =
        std::sync::OnceLock::new();
    let (mono, wall) =
        START.get_or_init(|| (std::time::Instant::now(), std::time::SystemTime::now()));
    static OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    clock_ms(
        &OFFSET,
        mono.elapsed().as_millis() as u64,
        wall.elapsed().map_or(0, |d| d.as_millis() as u64),
    )
}
/// The two elapsed times of `close_clock`, combined through the lead kept in `offset`; `wall` is 0 when the wall clock
/// went back.
pub(super) fn clock_ms(offset: &std::sync::atomic::AtomicU64, mono: u64, wall: u64) -> u64 {
    let lead = wall.saturating_sub(mono);
    let kept = offset.fetch_max(lead, std::sync::atomic::Ordering::SeqCst);
    mono + kept.max(lead)
}
impl Sessions {
    /// V2-6d: puts the pending row back as it was; refused once its window has passed.
    pub(super) fn close_undo(&mut self, id: &str, now: u64) -> Response {
        self.finish_close(now);
        // A conversation resumed meanwhile owns the id now: bringing this row back would give two rows one id.
        if let Some(closing) = self
            .close_hold
            .closing
            .as_ref()
            .filter(|c| c.entry.meta.id == id)
            && closing.entry.meta.agent_session_ids().any(|conv| {
                self.entries
                    .values()
                    .any(|e| e.meta.owns_agent_session_id(conv))
            })
        {
            return Err("this session was resumed meanwhile; it can no longer be undone".into());
        }
        let Some(closing) = self.close_hold.closing.take_if(|c| c.entry.meta.id == id) else {
            return Err("this close can no longer be undone".into());
        };
        self.entries.insert(id.to_string(), closing.entry);
        if let Err(e) = self.save() {
            let entry = self.entries.remove(id).unwrap();
            self.close_hold.closing = Some(Closing { entry, ..closing });
            return Err(e);
        }
        Ok(Reply::Ack)
    }
    /// Ticket 1113: a current local lead reaches only its own place, including Home. Nothing a lead
    /// says about a target counts as no-work evidence; only this registry's untouched startup state does.
    pub(super) fn tidy_session(
        &mut self,
        caller: &crate::grants::Caller,
        id: &str,
        why: &str,
        now: u64,
    ) -> Response {
        let reach = self
            .schedule_reach(caller)?
            .unwrap_or_else(|| crate::team::Team::open(&self.home).home());
        let target = self.entries.get(id).ok_or("session not found")?;
        if target.meta.machine.is_some() || self.room_project(id).as_ref() != Some(&reach) {
            return Err("a lead tidies only local sessions in its place".into());
        }
        let why = queue::deny_note(why);
        if why.trim().is_empty() {
            return Err("say why this session should close (--why)".into());
        }
        let (label, place) = (target.meta.label.clone(), target.meta.project.clone());
        let who = self.task_caller(Some(caller), None)?;
        let lead = who.lead.ok_or("no lead for this session")?;
        let room = who.place.ok_or("no place for this session")?;
        if room != reach || self.seat_in(&lead, &room).as_ref() != Some(&caller.id) {
            return Err("a lead tidies only local sessions in its place".into());
        }
        let from = who.name;
        if self.empty_session(id, now) {
            self.not_the_coordinator(id)?;
            self.close(id, false, false)?;
            let body = format!(
                "Closed empty session {label} ({id}) · {}: {why}",
                place.display()
            );
            self.team_note(
                &room,
                &lead,
                Some(&caller.id),
                body.clone(),
                crate::room::TeamNote {
                    what: "session_empty_closed".into(),
                    worktree: None,
                    // The room renders this field; keep the reason visible as well as in its stored body.
                    name: Some(format!("{label}: {why}")),
                    branch: None,
                    merged: None,
                    seat: None,
                },
            );
            return Ok(Reply::Text { text: body });
        }
        let card = self.queue.ask_owner(
            &caller.id,
            queue::OwnerAsk::SessionClose {
                from,
                target: id.into(),
                label: label.clone(),
                place,
                why,
            },
        )?;
        Ok(Reply::Text {
            text: format!(
                "Asked the owner to close {label} ({id}), card {card}. It stays open until their Close."
            ),
        })
    }
    /// Positive evidence only: a first-run theme picker in a fresh Claude start with no input or conversation.
    /// The lead approved ten minutes idle instead of adding a focused-pane feed (plan checkpoint m1576).
    /// After a restart `before_box` is false, so missing in-memory evidence always takes the card path.
    pub(super) fn empty_session(&self, id: &str, now: u64) -> bool {
        let Some(e) = self.entries.get(id) else {
            return false;
        };
        let a = self.queue.attention(id);
        let registered = self.queue.registered(id);
        let screen = e.observer.screen.text();
        e.meta.kind == AgentKind::Claude
            && e.meta.machine.is_none()
            && e.agent_live()
            && e.pty.is_some()
            && e.stale.is_none()
            && e.observer.before_box
            && !e.observer.behind
            && e.observer.unredrawn.is_none()
            && screen.contains("Choose the text style")
            && screen.contains("/theme")
            && screen.contains("Dark mode")
            && screen.contains("Light mode")
            && e.meta.agent_session_id.is_none()
            && e.observer.transcript.is_none()
            && a.completion_seq == 0
            && !a.working
            && a.background == 0
            && a.observer_error.is_none()
            && registered > 0
            && now.saturating_sub(registered.max(a.last_activity)) >= 10 * 60_000
            && e.delivery.is_untouched()
            && e.meta.send_log.is_empty()
            && e.meta.send_queue.is_empty()
    }
    /// VC1: a canary turn a stopped core left (`agent_canary/turn.rs`) has no thread left to close it; it is closed at
    /// the next core's open, before the canary's first use removes its folder under the agent.
    pub(super) fn close_canary_turns(&mut self) {
        let turns: Vec<String> = self
            .entries
            .values()
            .filter(|e| {
                e.meta.state != SessionState::Closed
                    && crate::agent_canary::turn_folder(&self.home, &e.meta.project)
            })
            .map(|e| e.meta.id.clone())
            .collect();
        for id in turns {
            if let Err(e) = self.close(&id, true, false) {
                eprintln!("agent check: {id}: left by the last core, not closed: {e}");
            }
        }
    }
    /// Ends session `id`. V2-1b: the queue is closed only once the agent is stopped (a refused close leaves its
    /// waiting items as they are). For the owner, an agent whose holder no longer answers is ended by the core
    /// itself, only as the recorded process (an agent could stop its own holder to keep a close failing).
    /// `window`: the window's own Close (http), which keeps a running session's row and so its done tab; any other
    /// close marks the row `closed_by_command` (ticket 1013 F6).
    pub(crate) fn close(&mut self, id: &str, owner: bool, window: bool) -> Response {
        let (reply, candidate) = self.close_with_head_candidate(id, owner, window);
        if let Some(project) = candidate {
            // No folder check here (Q9 en-b-J6-2: under the registry lock; the path came from a session).
            self.file_project_head(&project);
        }
        reply
    }
    /// Closes `id` without performing any filesystem checks under the registry lock, returning the project
    /// folder candidate that needs an off-lock folder/worktree check before being added to `tree.toml`.
    fn close_with_head_candidate(
        &mut self,
        id: &str,
        owner: bool,
        window: bool,
    ) -> (Response, Option<PathBuf>) {
        if self.close_hold.handoff_stopping.contains(id) {
            return (Err(format!("{id} is busy: not closed")), None);
        }
        if let Some(entry) = self.entries.get_mut(id) {
            entry.delivery.clear_on_close_start();
        }
        self.forget_home(id); // words left in its box that never came home
        if !self.close_hold.exit_proof_holds.contains_key(id) {
            self.close_hold.acp_loading.remove(id); // a resume closed before its load ended: the rows it continued stay
        }
        let entry = match self.entry(id) {
            Ok(e) => e,
            Err(e) => return (Err(e), None),
        };
        let project = entry.meta.project.clone();
        // An account's Login or Logout tab runs in the account's config folder, which is no project (nightly 11-19:
        // closing the login filed that folder in the tree, accounts-login-filing).
        let account_tab = entry.meta.account_tab;
        let linked = entry.linked.clone().or_else(|| entry.meta.repo.clone());
        let side_chat = entry.meta.side_chat;
        let state = entry.meta.state;
        let has_hold = self.close_hold.exit_proof_holds.contains_key(id);
        // V2-6d: a stopped or done session goes in two phases (its turn is over, so nothing is lost by waiting).
        let reply = if !side_chat && !has_hold && state != SessionState::Running {
            self.close_later(id, owner)
        } else {
            let before = match self.entry(id) {
                Ok(e) => std::mem::replace(&mut e.meta.closed_by_command, !window),
                Err(e) => return (Err(e), None),
            };
            let reply = self.close_now(id, owner);
            if reply.is_err()
                && let Ok(e) = self.entry(id)
            {
                e.meta.closed_by_command = before;
            }
            reply
        };
        let candidate = if reply.is_ok() && !account_tab {
            self.prepare_project_head(&project, linked.as_deref())
        } else {
            None
        };
        if reply.is_ok() {
            super::launch_plan::metered::cleanup(&self.home, id);
            crate::library::mcp::cleanup(&self.home, id);
            self.close_hold.acp_loading.remove(id);
            self.coordinator_left(id);
        }
        (reply, candidate)
    }
    /// Look 1117 v10 N5: a project stays in the tree until it is removed. The tree drops the head of an unfiled project
    /// whose rows are all closed (web `withoutClosedHeads`, for Remove from tree), so closing its last live session files
    /// it as added. Remove from tree closes every session first and un-adds it last. The Home folder is no project row.
    /// Q9 en-b-J6-1: a pinned, grouped or named project is filed as added too, else the row's removal (close_later,
    /// finish_close) leaves it unknown and the next edit's or start's prune drops its pin, group and name.
    ///
    /// Never performs disk I/O under the registry lock: returns `Some(project)` when an off-lock folder/worktree
    /// check is needed before filing `project` into `tree.toml` `added`.
    fn prepare_project_head(&mut self, project: &Path, linked: Option<&Path>) -> Option<PathBuf> {
        let name = project.to_str()?;
        let Ok(tree) = &self.tree else {
            return None;
        };
        let added = tree.added.iter().any(|p| p == name);
        let live = self
            .entries
            .values()
            .any(|e| e.meta.project == project && e.meta.state != SessionState::Closed);
        if added
            || live
            || crate::team::Team::open(&self.home).home() == project
            || crate::agent_canary::turn_folder(&self.home, project)
        {
            return None;
        }
        // Q9 en-b-J6-1: preserve explicit user customization (pin, group, or custom name) immediately, even if
        // the folder is missing on disk so Locate still works and prune never drops the user's filing.
        if is_filed_in_tree(tree, name) {
            self.file_project_head(project);
            return None;
        }
        // Never pin a linked git worktree or `.scratch/` workspace as a standalone project (and never auto-add
        // its parent repo on close).
        if linked.is_some() || crate::tree::is_scratch_path(project) {
            return None;
        }
        Some(project.to_path_buf())
    }
    /// Files `project` into `tree.toml` `added` when it still has no live sessions and is not yet added.
    fn file_project_head(&mut self, project: &Path) {
        let Some(name) = project.to_str() else {
            return;
        };
        let Ok(tree) = &self.tree else {
            return;
        };
        let added = tree.added.iter().any(|p| p == name);
        let live = self
            .entries
            .values()
            .any(|e| e.meta.project == project && e.meta.state != SessionState::Closed);
        if added
            || live
            || crate::team::Team::open(&self.home).home() == project
            || crate::agent_canary::turn_folder(&self.home, project)
        {
            return;
        }
        let add = crate::tree::TreeEdit::Add {
            project: name.into(),
            added: true,
        };
        // No folder check here (Q9 en-b-J6-2: under the registry lock; the path came from a session). A full tree is
        // refused: the head then goes as before.
        if let Ok(next) = tree.edited(&add, None)
            && next.save_and_notify(&self.home).is_ok()
        {
            self.tree = Ok(next);
        }
    }
    /// F24: what `leave` would lose, so an automatic swap waits for it: a running ACP chat (a child of this core), a
    /// queued send (`leave` cancels it), a holder below the next core's protocol floor, a sign-in, a sandbox run.
    pub(super) fn exit_blockers(&self, holder_floor: u16) -> usize {
        let sessions = self
            .entries
            .values()
            .filter(|e| {
                e.acp.is_some()
                    || !e.meta.send_queue.is_empty()
                    || e.holder().is_some_and(|(h, _)| h.protocol < holder_floor)
            })
            .count();
        sessions
            + usize::from(self.launching.is_some()) // F24 r3: an agent mid-launch has no holder record to reattach yet
            + crate::account_signin::running()
            + crate::projects::clone::running()
            + crate::sandbox::running(&self.home)
            + room::with_lead(self)
    }
    /// V2-1b (`exit`): lets go of every session without ending it. The store keeps each live session's holder and
    /// token hash for the next core, which reattaches; queued sends and widget runs end with this core.
    pub fn leave(&mut self) -> Result<(), String> {
        crate::account_signin::stop_all(); // round 2: no headless login outlives the core
        crate::projects::clone::stop_all(); // ticket 370: ends its group, removes its folder
        for entry in self.entries.values_mut() {
            cancel_queue(&self.home, entry);
            cap_log(&mut entry.meta.send_log);
        }
        // The saved activity times lag up to `ACTIVITY_CHECKPOINT_MS`; the next core reads them for idle rules and seat order.
        // Serve update, restart and rollback reach this through `ExitIfIdle` (tests/activity_exit.rs).
        if let Err(e) = self.queue.flush_activity() {
            eprintln!("queue activity at exit: {e}");
        }
        self.save()?;
        self.left = true;
        for entry in self.entries.values_mut() {
            if let Some(pty) = entry.pty.take() {
                pty.leave();
            }
            // V2-4a: no holder keeps an ACP agent; the next core restores its row stopped.
            if let Some(mut acp) = entry.acp.take() {
                acp.stop();
            } else if entry.stale.is_some() || entry.agent_live() {
                // A detached holder still needs its paid seat and reservation.
                continue;
            }
            super::launch_plan::metered::cleanup(&self.home, &entry.meta.id);
        }
        crate::sandbox::stop_all(&self.home); // v1b-21 r2: no run outlives the core
        Ok(())
    }
    pub fn stop(&mut self) -> Result<(), String> {
        crate::account_signin::stop_all(); // round 2: no headless login outlives the core
        crate::projects::clone::stop_all(); // ticket 370: ends its group, removes its folder
        self.finish_close(u64::MAX); // V2-6d: a full quit ends the window; nothing waits for a next start
        self.note_asks_ending_at_stop(); // look 11-17 v5 item 3: before the stop closes the items
        if let Err(e) = self.queue.flush_activity() {
            eprintln!("queue activity at stop: {e}"); // as at `leave`
        }
        // v1b-15. S9: the last read before the stop always runs, never held back by the idle board clock.
        self.board.observed = None;
        self.observe_board();
        let mut errors = vec![];
        let mut scrollback = vec![]; // v1a-40
        let mut known = std::collections::BTreeSet::new(); // V2-1b: holders stopped through the registry
        for entry in self.entries.values_mut() {
            if let Some(pty) = entry.pty.as_mut() {
                known.insert(pty.holder().socket.clone());
                match pty.stop() {
                    Ok(()) => {
                        scrollback.push((entry.meta.id.clone(), pty.snapshot()));
                        entry.pty = None;
                        entry.meta.pid = None;
                        stop_queue(&mut self.queue, &entry.meta.id);
                        entry.meta.ended_at.get_or_insert(queue::now_ms());
                        entry.meta.state = if entry.meta.kind != AgentKind::Shell
                            && entry.meta.agent_session_id.is_some()
                        {
                            SessionState::Resumable
                        } else {
                            SessionState::Exited
                        };
                        // v1a-14: cancel queued sends under the one save below; left to the next tick, each
                        // would save on its own (seconds for a long queue) and outlast `serve restart`'s wait.
                        entry.meta.folders.clear(); // the run's folder grants end with it
                        cancel_queue(&self.home, entry);
                        cap_log(&mut entry.meta.send_log);
                        if let Err(e) = remove_hooks(&self.home, &entry.meta.id) {
                            errors.push(e);
                        }
                    }
                    Err(e) => errors.push(e),
                }
            }
        }
        // V2-4a: ACP agents end with the core; a restart restores them stopped (resumable when declared).
        for entry in self.entries.values_mut() {
            if let Some(mut acp) = entry.acp.take() {
                acp.stop();
                entry.meta.pid = None;
                entry.meta.state = resumable(&entry.meta);
                cancel_queue(&self.home, entry);
                stop_queue(&mut self.queue, &entry.meta.id);
                crate::sandbox::daily::remove_daily_profile(&self.home, &entry.meta.id);
            }
        }
        // V2-1b: unattached holders too, and then every holder still listening in this data folder (socket scan),
        // so a full quit leaves none, whatever the registry knows.
        for entry in self.entries.values_mut() {
            let Some(stale) = entry.stale.take() else {
                continue;
            };
            known.insert(stale.record.socket.clone());
            if !stop_stale(&stale, true) {
                errors.push("session holder did not stop; the agent still runs".into());
                entry.stale = Some(stale);
                continue;
            }
            entry.meta.pid = None;
            entry.meta.holder_status = None;
            entry.meta.state = resumable(&entry.meta);
            stop_queue(&mut self.queue, &entry.meta.id);
            crate::sandbox::daily::remove_daily_profile(&self.home, &entry.meta.id);
        }
        for socket in crate::holder::sockets(&self.home) {
            if known.contains(&socket) {
                continue;
            }
            if let Err(e) = crate::holder::stop_at(&socket, None) {
                eprintln!("stopping holder {}: {e}", socket.display());
            }
        }
        crate::sandbox::stop_all(&self.home); // v1b-21 r2: no run outlives the core
        super::launch_plan::metered::finish_ended(self);
        // v1a-40: written before the Stop reply so the next core's resume finds them; the server drains them after
        // releasing the registry lock (`drain_scrollback`).
        for (id, bytes) in scrollback {
            self.queue_save(id, bytes);
        }
        // v1b-21: cancel_queue bypasses finish_send; keep only the hashes of sends still queued.
        let queued: std::collections::BTreeSet<String> = self
            .entries
            .values()
            .flat_map(|e| e.meta.send_queue.iter().map(|s| s.id.clone()))
            .collect();
        self.send_meta.retain_widget_hashes(&queued);
        self.save()?;
        if errors.is_empty() {
            self.halted = true; // only a stop that went through: after a failed one the core keeps serving
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
    /// Ticket 991 A2: a removed worktree's ended sessions close with it (their rows and tabs would offer a Restart
    /// in a folder that is gone). No Undo window: the folder they would come back to is gone.
    /// After one Codex look: `caller` (a session that asked for the remove) closes only what it may close anyway,
    /// itself and the sessions it started; another session's ended row stays for the owner. The owner closes all.
    pub(crate) fn close_ended_in(
        &mut self,
        path: &Path,
        caller: Option<&crate::grants::Caller>,
    ) -> Vec<String> {
        let ended: Vec<String> = self
            .entries
            .values()
            .filter(|e| {
                !self.close_hold.handoff_stopping.contains(&e.meta.id)
                    && caller.is_none_or(|c| e.meta.id == c.id || self.started_by(&e.meta, &c.id))
                    && e.meta.cwd.starts_with(path)
                    && matches!(
                        e.meta.state,
                        SessionState::Exited
                            | SessionState::Failed
                            | SessionState::Resumable
                            | SessionState::Closed
                    )
            })
            .map(|e| e.meta.id.clone())
            .collect();
        if ended.is_empty() {
            return ended;
        }
        let mut removed = std::collections::BTreeSet::new();
        for id in &ended {
            // A row the remove dialog's own "Stop N sessions and remove" closed a moment ago is Closed already (seen
            // in the real app: such rows and tabs stayed and offered a Restart): it goes as an ended one does. A
            // token-started row stays Closed, as in `close_and_drop` (ticket 621).
            if self.entries[id].meta.state == SessionState::Closed {
                if self.token_origin(&self.entries[id].meta).is_none() {
                    removed.insert(id.clone());
                }
                continue;
            }
            self.close_and_drop(id, true);
        }
        remove_entries(self, &removed);
        save_close(self, format_args!("close after worktree remove"));
        ended
    }
}

pub(super) fn save_close(sessions: &Sessions, action: std::fmt::Arguments<'_>) {
    if let Err(e) = sessions.save() {
        crate::digest::faults::record(
            &sessions.home,
            crate::digest::faults::Place::Sessions,
            format_args!("{action}: record not saved: {e}"),
        );
    }
}

/// Closes `id` for the owner and runs any exit-proof probes/waits and folder-state or linked-worktree
/// checks strictly off the registry lock.
pub(crate) fn close_off_lock<'a>(
    sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    id: &str,
    window: bool,
    relock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
) -> Response {
    let (mut sessions, drop_off_lock) =
        match exit_proof::resolve_close_hold_off_lock(sessions, id, true, &relock) {
            exit_proof::CloseHoldOutcome::NoHold(s) => (s, None),
            exit_proof::CloseHoldOutcome::Resolved(s, stopped) => (s, Some(stopped)),
            exit_proof::CloseHoldOutcome::RemovedUnsaved(reply)
            | exit_proof::CloseHoldOutcome::Failed(reply) => return reply,
        };
    let (reply, candidate) = sessions.close_with_head_candidate(id, true, window);
    drop(sessions);
    drop(drop_off_lock);
    if let Some(project) = candidate {
        finish_project_head_off_lock(home, &project, relock);
    }
    reply
}

/// Handles owner close requests so any exit-proof probes/waits and folder-state or linked-worktree
/// checks run strictly off the registry lock.
#[allow(clippy::result_large_err)]
pub(crate) fn close_request_off_lock<'a>(
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    request: Request,
    window: bool,
    relock: impl Fn() -> Option<std::sync::MutexGuard<'a, Sessions>>,
) -> Result<Response, (std::sync::MutexGuard<'a, Sessions>, Request)> {
    match request {
        Request::Session(SessionReq::Close { id }) => {
            if !window {
                sessions.changed();
                if sessions.left {
                    return Ok(Err("core is stopping".into()));
                }
            }
            Ok(close_off_lock(sessions, home, &id, window, relock))
        }
        Request::Session(SessionReq::SessionTidy { id, .. }) => {
            sessions.changed();
            if sessions.left {
                return Ok(Err("core is stopping".into()));
            }
            if let Err(e) = sessions.refresh().and_then(|()| sessions.observe()) {
                return Ok(Err(e));
            }
            Ok(close_off_lock(sessions, home, &id, false, relock))
        }
        Request::Session(SessionReq::CloseIdle { id }) => {
            sessions.changed();
            if sessions.left {
                return Ok(Err("core is stopping".into()));
            }
            if let Err(e) = sessions.refresh().and_then(|()| sessions.observe()) {
                return Ok(Err(e));
            }
            let a = sessions.queue.attention(&id);
            let busy = a.working
                || a.waiting
                || match sessions.entry(&id) {
                    Ok(e) => !e.meta.send_queue.is_empty(),
                    Err(e) => return Ok(Err(e)),
                };
            if busy {
                return Ok(Err(format!("{id} is busy: not closed")));
            }
            Ok(close_off_lock(sessions, home, &id, false, relock))
        }
        other => Err((sessions, other)),
    }
}

/// Checks `project` on disk off the registry lock before filing it into `tree.toml`: a missing folder or
/// linked git worktree (resolved with the home-folder guard) is skipped rather than pinned as a ghost project.
fn finish_project_head_off_lock<'a>(
    home: &Path,
    project: &Path,
    relock: impl FnOnce() -> Option<std::sync::MutexGuard<'a, Sessions>>,
) {
    let state = crate::tree::folder_state_within(project, crate::tree::FOLDER_CHECK_BOUND);
    if state == crate::tree::FolderState::Missing {
        return;
    }
    if state == crate::tree::FolderState::Ok
        && super::settings::linked_worktree::linked_parent(home, project).is_some()
    {
        return;
    }
    if let Some(mut sessions) = relock() {
        sessions.file_project_head(project);
    }
}

pub(super) fn stop_stale(stale: &Stale, owner: bool) -> bool {
    let holder = Some((stale.record.pid, stale.record.started));
    if let Err(e) = crate::holder::stop_at(&stale.record.socket, holder) {
        eprintln!("holder {}: {e}", stale.record.socket.display());
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while crate::peer::running_since(stale.pid, stale.started) && std::time::Instant::now() < until
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    !crate::peer::running_since(stale.pid, stale.started)
        || (owner && end_group(stale.pid, stale.started, &stale.record))
}
/// V2-1b: the owner ends an agent whose holder does not answer: its group, then the holder, each only when the
/// process table shows exactly the recorded process. `true` once the agent is gone.
pub(super) fn end_group(pid: u32, started: Option<u64>, holder: &crate::holder::Record) -> bool {
    let Some(started) = started else {
        return false;
    };
    if crate::peer::is_same(pid, started) {
        unsafe { libc::killpg(pid as i32, libc::SIGKILL) };
    }
    if crate::peer::is_same(holder.pid, holder.started) && holder.pid != std::process::id() {
        unsafe { libc::kill(holder.pid as i32, libc::SIGKILL) };
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while crate::peer::running_since(pid, Some(started)) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    !crate::peer::running_since(pid, Some(started))
}
/// A stop error counts only while the agent still lives: Darwin's killpg can say EPERM after the
/// leader was killed and reaped (a group left with a zombie), and then the restart must still happen.
pub(super) fn agent_stopped(
    result: Result<(), String>,
    pid: u32,
    started: Option<u64>,
) -> Result<(), String> {
    let Err(error) = result else { return Ok(()) };
    // A zombie or a reaped leader counts as dead. V2-1a r2: read from the process table, since the agent is its
    // holder's child, not the core's. V2-1b: another start time on the pid is another process, so the agent is gone.
    let gone = !crate::peer::running_since(pid, started);
    if gone {
        eprintln!("switch: stopping {pid} reported {error}; the agent is gone, restarting");
        Ok(())
    } else {
        Err(format!("Codex did not stop ({error}); nothing changed"))
    }
}
/// Ticket 621: how many Closed rows stay in `entries`, sessions.json and the snapshot, newest first.
pub(super) const CLOSED_KEEP: usize = 50;
/// Ticket 621: the Closed rows older than the newest CLOSED_KEEP that nothing still shows. Kept: a shell whose
/// read-only view is held (`closed_views`), every ancestor (parent or side parent, 16 deep) of a live row, a row that
/// shares a conversation with a live row (the chat chain), and the newest row of each project tree.toml files (a pin,
/// a group or a name; else `Tree::prune` drops that filing at the next `open`). `filed` None (tree.toml unreadable)
/// files every project. Rows in `tokens` (token rows while their records would not fit, ticket 752) are neither dropped
/// nor counted. Their files went at Close.
fn droppable(
    entries: &BTreeMap<String, Entry>,
    views: &std::collections::VecDeque<String>,
    filed: Option<&std::collections::BTreeSet<String>>,
    tokens: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    let closed = |e: &&Entry| e.meta.state == SessionState::Closed && !tokens.contains(&e.meta.id);
    if entries.values().filter(closed).count() <= CLOSED_KEEP {
        return vec![];
    }
    let mut needed: std::collections::BTreeSet<&str> = views.iter().map(String::as_str).collect();
    let mut conversations = std::collections::BTreeSet::new();
    for meta in entries
        .values()
        .map(|e| &e.meta)
        .filter(|m| m.state != SessionState::Closed)
    {
        let mut up: Vec<&str> = [&meta.parent, &meta.side_parent]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        for _ in 0..16 {
            let next: Vec<&str> = up
                .iter()
                .filter(|id| needed.insert(id))
                .filter_map(|id| entries.get(*id))
                .flat_map(|e| {
                    [&e.meta.parent, &e.meta.side_parent]
                        .into_iter()
                        .flatten()
                        .map(String::as_str)
                })
                .collect();
            up = next;
        }
        conversations.extend(meta.conversation.as_deref());
    }
    // Oldest first; a row closed before ticket 621 (no time) is older than any timed one.
    let mut old: Vec<&Session> = entries.values().filter(closed).map(|e| &e.meta).collect();
    old.sort_by_key(|m| (m.closed_at, &m.id));
    let mut newest_of_project = BTreeMap::new();
    for meta in &old {
        let project = meta.project.to_string_lossy();
        if filed.is_none_or(|f| f.contains(project.as_ref())) {
            newest_of_project.insert(project, meta.id.as_str());
        }
    }
    needed.extend(newest_of_project.into_values());
    let over = old.len() - CLOSED_KEEP;
    old[..over]
        .iter()
        .filter(|m| {
            !needed.contains(m.id.as_str())
                && m.conversation
                    .as_ref()
                    .is_none_or(|c| !conversations.contains(c.as_str()))
        })
        .map(|m| m.id.clone())
        .collect()
}
/// True when `tree` already carries explicit user customization (a pin, group membership, or custom name) for `name`.
fn is_filed_in_tree(tree: &crate::tree::Tree, name: &str) -> bool {
    tree.pins.iter().any(|p| p == name)
        || tree.names.contains_key(name)
        || tree
            .groups
            .iter()
            .any(|g| g.projects.iter().any(|p| p == name))
}
/// Ticket 621: the projects tree.toml files by a pin, a group or a name.
fn filed_projects(tree: &crate::tree::Tree) -> std::collections::BTreeSet<String> {
    let groups = tree.groups.iter().flat_map(|g| g.projects.iter());
    groups
        .chain(&tree.pins)
        .chain(tree.names.keys())
        .cloned()
        .collect()
}
impl Sessions {
    /// Ticket 621: drops the `droppable` rows, and their queue state (ticket 750). Ticket 752: a token row counts and
    /// drops like any other, and leaves its conversation and origin in `token_conversations` (saved with the rows in
    /// one write), so a resume of the conversation keeps the token's limits. When every token row's record would not
    /// fit under TOKEN_CONVERSATIONS, no token row is dropped and none counts against CLOSED_KEEP (ticket 621 round 3),
    /// so an origin is never lost.
    pub(super) fn drop_closed(&mut self) {
        let filed = self.tree.as_ref().ok().map(filed_projects);
        let origins: BTreeMap<String, String> = self
            .entries
            .values()
            .filter_map(|e| Some((e.meta.id.clone(), self.token_origin(&e.meta)?)))
            .collect();
        let needed: usize = origins
            .iter()
            .map(|(id, origin)| {
                let meta = &self.entries[id].meta;
                meta.agent_session_ids()
                    .filter(|conv| {
                        !self
                            .token_origins
                            .conversations
                            .contains(&store::TokenConversation {
                                kind: meta.kind,
                                conversation: (*conv).to_string(),
                                origin: origin.clone(),
                            })
                    })
                    .count()
            })
            .sum();
        let room = self.token_origins.conversations.len() + needed <= store::TOKEN_CONVERSATIONS;
        let mut kept: std::collections::BTreeSet<String> = match room {
            true => Default::default(),
            false => origins.keys().cloned().collect(),
        };
        // Ticket 1130 B-L3 round 5: nor a row a resume still loads from or an Undo is about to continue (neither
        // dropped nor counted, as the token rows above): a load that fails must find it in History.
        kept.extend(self.close_hold.acp_loading.values().flatten().cloned());
        kept.extend(self.close_hold.held_rows.iter().cloned());
        let gone: std::collections::BTreeSet<String> = droppable(
            &self.entries,
            &self.close_hold.closed_views,
            filed.as_ref(),
            &kept,
        )
        .into_iter()
        .collect();
        if gone.is_empty() {
            return;
        }
        // A row from before round 6 finds its origin only through its parent chain, which a drop can cut: stored now.
        for (id, origin) in &origins {
            let meta = &mut self.entries.get_mut(id).unwrap().meta;
            meta.token_origin.get_or_insert_with(|| origin.clone());
        }
        for id in &gone {
            let meta = &self.entries[id].meta;
            if let Some(origin) = origins.get(id) {
                for conversation in meta.agent_session_ids() {
                    let record = store::TokenConversation {
                        kind: meta.kind,
                        conversation: conversation.to_string(),
                        origin: origin.clone(),
                    };
                    if !self.token_origins.conversations.contains(&record) {
                        self.token_origins.conversations.push(record);
                    }
                }
            }
        }
        remove_entries(self, &gone);
    }
}
/// Permanently removes sessions `gone` from memory, queue state, and ledger `take_state`.
pub(super) fn remove_entries(sessions: &mut Sessions, gone: &std::collections::BTreeSet<String>) {
    if gone.is_empty() {
        return;
    }
    sessions.entries.retain(|id, _| !gone.contains(id));
    sessions
        .close_hold
        .closed_views
        .retain(|id| !gone.contains(id));
    sessions
        .breaker
        .turn_seen
        .retain(|id, _| !gone.contains(id));
    sessions.breaker.crash_seen.retain(|id| !gone.contains(id));
    let _ = crate::ledger::Ledger::open(&sessions.home).forget_take_states(gone);
    // A failed queue save is retried at the next `open`, which drops every state no row owns.
    if let Err(e) = sessions.queue.retain_sessions(|id| !gone.contains(id)) {
        eprintln!("queue state of dropped sessions not dropped: {e}");
    }
}
/// Closes the session's decision queue and cancels any queued/attempting sends synchronously.
pub(super) fn close_session_queues(sessions: &mut Sessions, id: &str) {
    close_queue(&mut sessions.queue, id, false);
    super::wake::turns::record(sessions);
    if let Some(entry) = sessions.entries.get_mut(id) {
        let canceled: Vec<String> = entry.meta.send_queue.iter().map(|s| s.id.clone()).collect();
        cancel_queue(&sessions.home, entry);
        cap_log(&mut entry.meta.send_log);
        for send_id in canceled {
            sessions.send_meta.widget_hashes.remove(&send_id);
        }
    }
}
/// The session's own files in the core home: its hooks settings and its agent-ended marker (ticket 286).
/// Q9 psn-J4-2: a queue save that fails in `refresh` is logged, as Close's: the pass still saves the scrollback, the
/// rows and the ended card.
/// Ticket 1090: a seat that ends or closes also takes away the owner cards that are its alone: a stall card raised on
/// its check-in and a Codex reset it asked for. Its questions and permissions already leave Decisions (a session that
/// is not live sends no `pending`). Task cards (merge) and cards about other things stay. Not called for the core's own
/// stop or start, where a seat is resumed and its cards still hold. Its browser's Step, Lease and pay hand-off cards go
/// too, with its lease and any yes not yet spent (`browser::step::end`): a seat's end is its kill switch.
pub(super) fn close_queue(queue: &mut Queue, id: &str, failed: bool) {
    let seat_only = |i: &queue::Decision| {
        i.session_id == id
            && matches!(
                i.owner,
                Some(
                    queue::OwnerAsk::Stall { .. }
                        | queue::OwnerAsk::CodexReset { .. }
                        | queue::OwnerAsk::Step { .. }
                        | queue::OwnerAsk::Lease { .. }
                        | queue::OwnerAsk::Handoff { .. }
                        | queue::OwnerAsk::HandsHandoff { .. }
                        | queue::OwnerAsk::HandsFill { .. }
                )
            )
    };
    crate::browser::step::end(queue.home(), id);
    super::hands_steer::release(queue, id);
    let gone: Vec<queue::Decision> = queue
        .owner_items()
        .into_iter()
        .filter(|i| seat_only(i))
        .collect();
    if let Err(error) = queue
        .close(id, failed)
        .and_then(|()| queue.answer_owner(seat_only))
    {
        crate::digest::faults::record(
            queue.home(),
            crate::digest::faults::Place::Sessions,
            format_args!("queue close persistence: {error}"),
        );
    }
    crate::browser::step::drop_shots(queue, &gone);
}
fn stop_queue(queue: &mut Queue, id: &str) {
    if let Err(error) = queue.close(id, false) {
        crate::digest::faults::record(
            queue.home(),
            crate::digest::faults::Place::Sessions,
            format_args!("queue stop persistence: {error}"),
        );
    }
}

pub(super) fn remove_hooks(home: &Path, id: &str) -> Result<(), String> {
    super::launch_plan::cleanup(home, id);
    for path in [
        home.join(format!("hooks-{id}.json")),
        ended_marker(home, id),
        crate::folder_grant::file(home, id), // the run's folder grants end with it
        home.join("browser-shots").join(format!("{id}.png")), // its last `browser screenshot`
    ] {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    crate::sandbox::daily::remove_daily_profile(home, id);
    Ok(())
}
