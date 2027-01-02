//! The per-tick refresh: which sessions still run, and an ended agent's marker and card.
use super::*;

pub(super) fn skip_refresh(hold: &CloseHold, entry: &Entry) -> bool {
    entry.meta.state != SessionState::Running
        || hold.handoff_stopping.contains(&entry.meta.id)
        || hold.exit_proof_holds.contains_key(&entry.meta.id)
}

/// A list of the sessions: it names none of them, so nothing between its token check and its rows needs the lock.
pub(crate) fn is_list(request: &Request) -> bool {
    matches!(
        request,
        Request::Session(SessionReq::List | SessionReq::Snapshot | SessionReq::AgentList { .. })
    )
}
/// The reads that change nothing and that the tick keeps current.
pub(super) fn is_read(request: &Request) -> bool {
    is_list(request)
        || matches!(
            request,
            Request::Session(
                SessionReq::AgentGet { .. }
                    | SessionReq::AgentRead { .. }
                    | SessionReq::Events { .. }
            )
        )
}

/// An agent's terminal is not in `live_leaders` yet; asked before it.
pub(crate) fn terminal_starting(sessions: &Sessions) -> bool {
    let mut agents = sessions.entries.values().filter_map(|e| e.acp.as_ref());
    agents.any(|acp| acp.terminal_starting())
}
/// Before a request: what the sessions did since is read in, and saved when it changed. The reads that agents and
/// windows repeat leave both to the tick.
pub(super) fn bring_current(sessions: &mut Sessions, request: &Request) -> Result<(), String> {
    if sessions.board.ticked && is_read(request) {
        return Ok(());
    }
    sessions.refresh()?;
    sessions.observe()
}
/// Whether the core's last tick brought the registry up to date (`bring_current`).
pub(crate) fn kept_current(sessions: &mut Sessions, yes: bool) {
    sessions.board.ticked = yes;
}

impl Entry {
    /// Whether this entry can parent a Side chat: its agent is live and (for ACP) attached.
    pub(super) fn side_parent_attached(&self) -> bool {
        self.agent_live() && (self.meta.kind != AgentKind::Acp || self.acp.is_some())
    }
}

impl Sessions {
    /// Renews the decision queue's 3 s window-presence lease in-process while an open window WebSocket stays alive.
    pub(crate) fn refresh_queue_client(&mut self) {
        if !self.left {
            self.queue.connect(queue::now_ms());
        }
    }
    /// Refused once `leave` handed the terminals over: a pass would read every session it left running as lost, and
    /// store that for the next core (failed marks, closed side chats, start strikes). The tick stops at `stopped`.
    pub(super) fn refresh(&mut self) -> Result<(), String> {
        if self.left {
            return Err("core is stopping".into());
        }
        #[cfg(test)]
        before_refresh(self);
        self.observe_board();
        self.refresh_unsaved(false)?;
        self.save_unsaved()
    }
    /// Ticket 999: a save only when a pass left rows unsaved (`refresh_unsaved`, `deliver`) and none ran since.
    pub(super) fn save_unsaved(&mut self) -> Result<(), String> {
        if self.unsaved.load(std::sync::atomic::Ordering::SeqCst) {
            return self.save();
        }
        Ok(())
    }
    /// `refresh` without its save: a change is marked `unsaved`, for a tick that saves once after its whole pass.
    pub(super) fn refresh_unsaved(&mut self, tick_board: bool) -> Result<(), String> {
        // v1b-15 & L6-3: background ticks skip board_key() file stats while idle; explicit refresh() checks above.
        if tick_board {
            self.observe_board_tick();
        }
        let mut changed = super::exit_proof::try_release_esrch_exit_proofs(self);
        let (mut saves, mut finished_workers, mut acp_settled) = (vec![], vec![], vec![]);
        let acp_tick = super::handoff_acp::own_auto::begin_tick(self, &mut acp_settled);
        changed |= acp_tick.stopped;
        for entry in self.entries.values_mut() {
            // V1A-89: a probe that outlived Start's wait; a failed or hung one reads as a failed `--version` does.
            let answer = entry
                .version_probe
                .as_ref()
                .and_then(|probe| match probe.try_recv() {
                    Ok(answer) => Some(answer),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Some(Err("version probe ended without an answer".into()))
                    }
                });
            if let Some(answer) = answer {
                entry.version_probe = None;
                let version = answer.unwrap_or_else(|e| {
                    eprintln!("session {}: {e}", entry.meta.id);
                    "unknown".into()
                });
                entry.meta.untested = !crate::chat::tested(
                    entry.meta.kind,
                    Some(&version),
                    crate::chat::TESTED_VERSIONS,
                );
                crate::agent_canary::version_seen(&self.home, entry.meta.kind, &version); // ticket 1100
                entry.meta.agent_version = Some(version);
                changed = true;
            }
            if skip_refresh(&self.close_hold, entry) {
                continue;
            }
            // v1a-33: EPERM/EACCES or no answer within the bound is macOS file access; any other answer is not ours.
            let denied = entry
                .probe
                .as_ref()
                .and_then(|(since, answer)| match answer.try_recv() {
                    Ok(Err(e)) => Some(e.kind() == std::io::ErrorKind::PermissionDenied),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        (since.elapsed() >= PROBE_BOUND).then_some(true)
                    }
                    Ok(Ok(())) | Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(false),
                });
            if let Some(denied) = denied {
                entry.probe = None;
                if denied {
                    entry.meta.blocked = Some(crate::api::Blocked {
                        reason: crate::api::BlockedReason::FileAccess,
                        path: entry.meta.cwd.clone(),
                    });
                    changed = true;
                }
            }
            // V2-1b: an unattached holder: the session runs while its agent does; a silent one is tried again.
            if entry.pty.is_none()
                && let Some(stale) = entry.stale.as_mut()
            {
                if crate::peer::running_since(stale.pid, stale.started) {
                    if entry.meta.holder_status.is_none()
                        && std::time::Instant::now() >= stale.retry
                    {
                        stale.retry = std::time::Instant::now() + STALE_RETRY;
                        changed |= super::persist::attach_again(&self.home, entry, &mut self.queue);
                    }
                    continue;
                }
                entry.stale = None;
                entry.meta.state = resumable(&entry.meta);
                entry.meta.pid = None;
                entry.meta.holder_status = None;
                close_queue(&mut self.queue, &entry.meta.id, false);
                changed = true;
                continue;
            }
            // V2-4a: an ACP agent's messages since the last pass; it ends exited (resumable when it declared
            // `loadSession`) or failed.
            if entry.acp.is_some() {
                let ctx = (
                    &self.settings,
                    self.home.as_path(),
                    &self.close_hold.acp_loading,
                );
                changed |=
                    pump_acp_entry(entry, ctx, &mut self.queue, &mut acp_settled, &acp_tick)?;
                changed |= stop_handoffs(entry, &mut self.send_meta.spent);
                continue;
            }
            let state = match entry.pty.as_mut().map(|p| (p.alive(), p.lost())) {
                Some((Ok(true), _)) => {
                    // Ticket 286: the agent quit and left its shell: what an exit did (below), without the exit.
                    if card_judged(entry, false) {
                        // Ticket 286 r5: a worker (a session another session started) leaves no shell; a session
                        // the user started keeps it. r6: a worker that failed keeps its shell and the why-it-ended
                        // card just raised (Close would clear it).
                        if entry.meta.parent.is_some() && entry.meta.problem.is_none() {
                            finished_workers.push(entry.meta.id.clone());
                        }
                        changed = true;
                        continue;
                    }
                    if check_ended_marker(&self.home, entry, &mut self.queue, &mut finished_workers)
                    {
                        changed = true;
                    }
                    continue;
                }
                // V2-1b: a holder that died took its agent: resumable from the transcript, never running.
                Some((Ok(false), true)) => resumable(&entry.meta),
                Some((Ok(false), false)) => SessionState::Exited,
                status => {
                    eprintln!("session {} wait failed: {:?}", entry.meta.id, status);
                    SessionState::Failed
                }
            };
            // Ticket 488: the shell quit before the agent's card was judged: judged now, as the agent's. Ticket 512: a
            // worker it leaves without a card is finished, as when the card is judged while its shell runs (above).
            if card_judged(entry, true)
                && entry.meta.parent.is_some()
                && entry.meta.problem.is_none()
            {
                finished_workers.push(entry.meta.id.clone());
                changed = true;
                continue;
            }
            // v1a-40: the replay is saved after the registry lock is released (`drain_scrollback`).
            if let Some(pty) = &entry.pty {
                let bytes = pty.snapshot();
                // V2-5b: why it ended, read only now that it has (a running session never gets a card from its screen).
                // Ticket 286: after the agent's shell quits, the card is the agent's, raised when it ended.
                if !entry.agent_ended {
                    entry.meta.problem = crate::problems::ended(
                        entry.meta.kind,
                        &bytes,
                        pty.exit_code(),
                        state == SessionState::Failed || pty.lost(),
                    );
                }
                saves.push((entry.meta.id.clone(), bytes));
            }
            entry.meta.state = state;
            entry.meta.ended_at.get_or_insert(queue::now_ms());
            entry.meta.pid = None;
            close_queue(
                &mut self.queue,
                &entry.meta.id,
                state == SessionState::Failed,
            );
            crate::sandbox::daily::remove_daily_profile(&self.home, &entry.meta.id);
            changed = true;
        }
        for (id, bytes) in saves {
            self.queue_save(id, bytes);
        }
        changed |= self.settle_ended(acp_settled);
        for id in finished_workers {
            if let Err(e) = self.close_unsaved(&id, true) {
                eprintln!("session {id}: finished worker not closed: {e}");
            }
        }
        let ended: Vec<_> = self
            .entries
            .values()
            .filter(|e| {
                e.meta.side_chat
                    && e.meta.state != SessionState::Closed
                    && e.meta.side_parent.as_ref().is_some_and(|p| {
                        // ticket 286: a side chat ends with its parent's agent
                        !self.side_parent_live(p)
                    })
            })
            .map(|e| e.meta.id.clone())
            .collect();
        for id in ended {
            // Q9 psn-J4-1: a close that fails is logged, as a finished worker's: it never fails every request.
            if let Err(e) = self.close_unsaved(&id, true) {
                eprintln!("session {id}: side chat not closed: {e}");
            }
            changed = true;
        }
        self.finish_refresh(changed);
        Ok(())
    }
    fn finish_refresh(&mut self, changed: bool) {
        if changed {
            super::seats::reconcile_briefs(self);
            self.unsaved
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.sync_breaker();
    }

    fn settle_ended(&mut self, settled: Vec<(String, bool)>) -> bool {
        super::launch_plan::metered::finish_ended(self);
        self.settle_acp_loads(settled)
    }
    fn side_parent_live(&self, id: &str) -> bool {
        self.close_hold.handoff_stopping.contains(id)
            || self
                .entries
                .get(id)
                .is_some_and(Entry::side_parent_attached)
    }

    /// ORCH-2 K7 (O2-10): reports newly crashed zero-turn seats and newly completed turns to the 3-strike start
    /// breaker. Only touches the ledger on actual state transitions (zero I/O in steady state).
    pub(crate) fn sync_breaker(&mut self) {
        let mut crashed = vec![];
        let mut turned = vec![];
        for (id, entry) in &self.entries {
            let seq = self.queue.attention(id).completion_seq;
            let seen_seq = self.breaker.turn_seen.get(id).copied().unwrap_or(0);
            if seq > seen_seq {
                self.breaker.turn_seen.insert(id.clone(), seq);
                turned.push(id.clone());
            }
            let failed = entry.meta.state == SessionState::Failed
                || (entry.agent_ended && entry.meta.problem.is_some());
            if failed && seq == 0 && !self.breaker.crash_seen.contains(id) {
                crashed.push(id.clone());
            }
        }
        if crashed.is_empty() && turned.is_empty() {
            return;
        }
        let ledger = crate::ledger::Ledger::open(&self.home);
        for id in turned {
            let _ = ledger.record_breaker_turn(&id);
        }
        let now = queue::now_ms();
        for id in crashed {
            if let Ok((matched, opened)) = ledger.record_breaker_seat_crash_matched(&id) {
                let stale_unseated = !matched
                    && self
                        .entries
                        .get(&id)
                        .and_then(|e| e.meta.started_at)
                        .is_some_and(|at| now.saturating_sub(at) >= 60_000);
                if matched || stale_unseated {
                    self.breaker.crash_seen.insert(id.clone());
                }
                if let Some(task) = opened {
                    self.raise_breaker_card(&ledger, &task, &id);
                }
            }
        }
    }

    fn raise_breaker_card(
        &mut self,
        ledger: &crate::ledger::Ledger,
        task: &crate::ledger::Task,
        seat_id: &str,
    ) {
        if task.ask.is_some() {
            return;
        }
        let now = queue::now_ms();
        let Ok(ask_id) = store::new_id() else {
            return;
        };
        let text = format!(
            "Start breaker open on task {} after {} consecutive start failures without a completed turn. \
             Reset as owner (`nunchiro task resume {}`) or run `nunchiro agent failover {} --account <label>`.",
            task.id,
            crate::ledger::breaker::BREAKER_STRIKES,
            task.id,
            seat_id
        );
        let Ok(item_ask) =
            crate::ledger::Ask::new(format!("breaker-{ask_id}"), &text, vec![], "core", now)
        else {
            return;
        };
        if let Ok(updated) = ledger.change_task_with_wakes(&task.id, |t, _| {
            if t.ask.is_some() || t.closed.is_some() {
                return Ok(false);
            }
            t.set_ask(item_ask.clone())?;
            t.updated = now;
            Ok(true)
        }) && let Some(saved) = &updated.ask
        {
            let _ = self.ask_item("core", &updated, saved);
            crate::events::tasks(&updated.place);
        }
    }
}
/// V2-1b: the state a session takes when its run ended without an exit of its own (a stop, a holder that died).
pub(super) fn resumable(meta: &Session) -> SessionState {
    if !meta.side_chat && meta.kind != AgentKind::Shell && meta.agent_session_id.is_some() {
        SessionState::Resumable
    } else {
        SessionState::Exited
    }
}
/// L6-3: fallback interval for checking an ended-agent marker file while PTY output is unchanged.
const MARKER_FALLBACK: std::time::Duration = std::time::Duration::from_secs(2);
/// L6-3: probes the ended-agent marker only when PTY output advanced (wrapper prints `ENDED_MARK` before
/// writing the marker) or after `MARKER_FALLBACK`, cutting idle `open_regular` syscalls per session.
fn check_ended_marker(
    home: &Path,
    entry: &mut Entry,
    queue: &mut queue::Queue,
    finished_workers: &mut Vec<String>,
) -> bool {
    if entry.agent_ended || entry.meta.kind == AgentKind::Shell {
        return false;
    }
    let pty_end = entry.pty.as_ref().map_or(0, |p| p.end());
    if let Some((last_end, at)) = entry.observer.marker_check
        && last_end == pty_end
        && at.elapsed() < MARKER_FALLBACK
    {
        return false;
    }
    let Some(code) = read_marker(&ended_marker(home, &entry.meta.id))
        // Whole lines only: the wrapper's `echo` truncates before it writes.
        .filter(|c| c.ends_with('\n'))
    else {
        // If `ENDED_MARK` already arrived in the PTY, leave `marker_check` unset so the next tick reads
        // the marker immediately once `echo` finishes writing it.
        let mark_seen = entry.pty.as_ref().is_some_and(ended_mark_in);
        entry.observer.marker_check = (!mark_seen).then(|| (pty_end, std::time::Instant::now()));
        return false;
    };
    entry.observer.marker_check = None;
    entry.agent_ended = true;
    // An answered marker ("seen") is an end an earlier core saw: its time is not now.
    if !code.starts_with("seen ") {
        entry.meta.ended_at.get_or_insert(queue::now_ms());
    }
    let marker = ended_marker(home, &entry.meta.id);
    let code = code.trim().trim_start_matches("seen ").to_string();
    // The wrapper's go-ahead: from here every agent path refuses this session (`agent_live`).
    if let Err(e) = answer_marker(&marker, &code) {
        eprintln!("session {}: agent end not answered: {e}", entry.meta.id);
    }
    // Queued sends and a pending Enter are canceled by the next delivery pass.
    close_queue(queue, &entry.meta.id, false);
    // A core restarted since keeps the card the first read raised (the screen is the shell's now).
    // Ticket 488: else the card waits for the agent's last output (`card_judged`), never here.
    if entry.meta.problem.is_none() && entry.pty.is_some() {
        entry.card_due = Some((
            std::time::Instant::now() + ENDED_MARK_WAIT,
            code.parse().ok(),
        ));
    } else if entry.meta.parent.is_some() && entry.meta.problem.is_none() {
        finished_workers.push(entry.meta.id.clone()); // as `card_judged` below, with no card to wait for
    }
    true
}
/// Ticket 488: what `AGENT_WRAPPER` prints into the terminal after the agent exits and before it writes the marker, an
/// OSC terminals ignore. In the replay it follows all the agent's output, as the marker file cannot.
pub(super) const ENDED_MARK: &[u8] = b"\x1b]7700;nunchiro-agent-ended\x07";
/// Ticket 488: the longest an ended agent's card waits for `ENDED_MARK`, from when the core saw its marker; it is
/// usually in within a few milliseconds. A wrapper from before 488 (a core restarted on old sessions) never prints it.
/// No pass sleeps for it: the card is judged on the first pass that finds the mark or this time gone.
const ENDED_MARK_WAIT: std::time::Duration = std::time::Duration::from_millis(300);
/// Ticket 488: whether the replay's last 4 KiB hold `ENDED_MARK` (keys echoed after it stay within that). An agent that
/// prints the mark itself only gets the read it had before 488. Ticket 505: only this run's output counts; a resumed
/// session's seed holds the earlier run's mark.
fn ended_mark_in(pty: &crate::pty::Pty) -> bool {
    let from = pty.end().saturating_sub(4096).max(pty.run_start());
    matches!(pty.read_at_most(from, 4096), Ok(crate::api::Reply::Output { data, .. })
        if data.windows(ENDED_MARK.len()).any(|w| w == ENDED_MARK))
}
/// Ticket 488: raises an ended agent's pending card once its last output is in (`ENDED_MARK`), its wait is over, or
/// `now` (the session is ending); `true` when it judged one.
pub(super) fn card_judged(entry: &mut Entry, now: bool) -> bool {
    let (Some((due, code)), Some(pty)) = (entry.card_due, &entry.pty) else {
        return false;
    };
    if !now && std::time::Instant::now() < due && !ended_mark_in(pty) {
        return false;
    }
    entry.card_due = None;
    // Ticket 512 (488 review): a card raised meanwhile (a sign-in or start failure) says more than how it ended.
    if entry.meta.problem.is_some() {
        return true;
    }
    // Ticket 505: this run's output only, so a card judged before this run's mark never cuts at an earlier run's.
    let run = match pty.read_at_most(pty.run_start(), usize::MAX) {
        Ok(crate::api::Reply::Output { data, .. }) => data,
        _ => pty.snapshot(),
    };
    entry.meta.problem = crate::problems::ended(entry.meta.kind, agent_output(&run), code, false);
    true
}
/// Ticket 505: the replay up to the last `ENDED_MARK`, the agent's own output. What follows is the wrapper's and the
/// shell's: keys typed into the dead agent, reprinted once per byte the wrapper drains, pushed the agent's sign-in line
/// out of the card's bottom lines when the card was judged after them. With no mark (a pre-488 wrapper), all of it.
pub(super) fn agent_output(replay: &[u8]) -> &[u8] {
    let end = replay
        .windows(ENDED_MARK.len())
        .rposition(|w| w == ENDED_MARK);
    &replay[..end.unwrap_or(replay.len())]
}

impl Sessions {
    /// Ticket 1130 round 3: the rows a resumed ACP session continues leave only now, once its load succeeded (as
    /// `spawn_acp` dropped them at once before); a session that ended before that leaves them where they are. True when
    /// a row left.
    pub(super) fn settle_acp_loads(&mut self, settled: Vec<(String, bool)>) -> bool {
        let mut changed = false;
        for (id, loaded) in settled {
            if let Some(prior) = self.close_hold.acp_loading.remove(&id)
                && loaded
            {
                // R2-MF-3: the loaded run takes the seats of the runs it continues, as a PTY resume does at its spawn
                // (`reseat_resumed`), so one writer per task (K4) and the close guard (K9) follow it.
                // Skip any prior seat on a task that `handoff_send` already reseated to `id` to avoid duplicate seats.
                let ledger = crate::ledger::Ledger::open(&self.home);
                let unseated_prior: Vec<String> = match ledger.list() {
                    Ok(tasks) => prior
                        .iter()
                        .filter(|old| {
                            !tasks.iter().any(|t| {
                                t.seats.iter().any(|s| s.session == id)
                                    && t.seats.iter().any(|s| &s.session == *old)
                            })
                        })
                        .cloned()
                        .collect(),
                    Err(_) => prior.clone(),
                };
                if !unseated_prior.is_empty() {
                    let read_only =
                        self.launched_read_only(&id) || ledger.seats_read_only(&unseated_prior);
                    if let Err(e) = ledger.reseat(&unseated_prior, &id, read_only) {
                        eprintln!("session {id}: ledger seat not moved: {e}");
                    }
                }
                for old in prior {
                    if let Err(e) = remove_hooks(&self.home, &old) {
                        eprintln!("old hook cleanup failed: {e}");
                    }
                    self.entries.remove(&old);
                }
                changed = true;
            }
        }
        changed
    }
}
pub(super) fn ended_marker(home: &Path, id: &str) -> PathBuf {
    home.join(format!("agent-ended-{id}"))
}
/// Ticket 436: `refresh` runs under the registry mutex, so the marker is read only as a regular file (a FIFO or device
/// there is refused by a non-blocking open, never waited on), and at most 64 bytes of it (an exit code line).
pub(super) fn read_marker(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut code = String::new();
    crate::store::open_regular(path)
        .ok()?
        .take(64)
        .read_to_string(&mut code)
        .ok()?;
    Some(code)
}
/// Ticket 436: the wrapper's go-ahead, written as `read_marker` reads: a non-blocking open (a FIFO swapped in without
/// a reader fails at once instead of waiting for one) and a regular file only. A link at the path is refused, never
/// written through (v37-store-nofollow), and the old text is cut only once the handle is known to be a regular file.
pub(super) fn answer_marker(path: &Path, code: &str) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    file.set_len(0)?;
    file.write_all(format!("seen {code}\n").as_bytes())
}

/// OD28-01i: a hand-off whose pick or permission mode did not apply: its text stays shown, stopped (`spent`), never
/// sent on the wrong model or mode; Cancel send puts it back in the box. True when there was one.
fn stop_handoffs(entry: &mut Entry, spent: &mut std::collections::BTreeSet<String>) -> bool {
    let rows = entry.acp.as_mut().map(crate::acp::Acp::take_stopped);
    let before = spent.len();
    spent.extend(rows.into_iter().flatten());
    spent.len() > before
}

pub(super) fn acp_cap(
    caps: &BTreeMap<String, PermissionChoice>,
    id: &str,
    acp: &crate::acp::Acp,
) -> PermissionChoice {
    let mut cap = caps.get(id).copied().unwrap_or(PermissionChoice::Ask);
    if let Some(strict) = acp.strict_mode_ceiling() {
        cap = crate::caps::meet(cap, crate::caps::canonical::to_choice(strict));
    }
    cap
}

pub(super) fn stop_acp_entry(
    entry: &mut Entry,
    home: &Path,
    queue: &mut queue::Queue,
    acp_settled: &mut Vec<(String, bool)>,
    state: SessionState,
) {
    acp_settled.push((entry.meta.id.clone(), false));
    if let Some(acp) = entry.acp.as_mut() {
        acp.stop();
    }
    entry.acp = None;
    entry.meta.state = state;
    entry.meta.ended_at.get_or_insert(queue::now_ms());
    entry.meta.pid = None;
    close_queue(queue, &entry.meta.id, state == SessionState::Failed);
    crate::sandbox::daily::remove_daily_profile(home, &entry.meta.id);
}

pub(super) fn stop_own_auto_entry(sessions: &mut Sessions, id: &str) {
    let mut settled = vec![];
    if let Some(entry) = sessions.entries.get_mut(id) {
        entry.meta.problem = Some(crate::problems::own_auto_stopped());
        stop_acp_entry(
            entry,
            &sessions.home,
            &mut sessions.queue,
            &mut settled,
            SessionState::Failed,
        );
    }
    sessions.settle_ended(settled);
}

fn pump_acp_entry(
    entry: &mut Entry,
    (settings, home, acp_loading): (&Settings, &Path, &BTreeMap<String, Vec<String>>),
    queue: &mut queue::Queue,
    acp_settled: &mut Vec<(String, bool)>,
    tick: &super::handoff_acp::own_auto::TickState,
) -> Result<bool, String> {
    let Some(acp) = entry.acp.as_mut() else {
        return Ok(false);
    };
    let (allow_full, ledger) = (tick.allow_full, tick.ledger.as_ref());
    let cap = acp_cap(&tick.caps, &entry.meta.id, acp);
    let linked = entry.linked.as_deref();
    let auto_rule = acp_auto_rule_with(settings, home, &entry.meta, linked, cap, ledger);
    let eligible = tick.eligible.contains(&entry.meta.id) && auto_rule;
    acp.check_own_auto_right(eligible);
    if acp.take_own_auto_stop() {
        entry.meta.problem = Some(crate::problems::own_auto_stopped());
        stop_acp_entry(entry, home, queue, acp_settled, SessionState::Failed);
        return Ok(true);
    }
    let before = acp_meta_key(&entry.meta);
    let auto_allow = auto_rule && super::memory::seat_marked_outside(home, &entry.meta).is_none();
    acp.set_auto_rule(auto_rule);
    let engaged = acp.own_auto_engaged();
    let pumped = acp.pump(&mut entry.meta, queue, auto_allow, cap, allow_full);
    acp.check_own_auto_right(eligible);
    if acp.take_own_auto_stop() || (pumped.is_err() && (engaged || acp.own_auto_engaged())) {
        entry.meta.problem = Some(crate::problems::own_auto_stopped());
        stop_acp_entry(entry, home, queue, acp_settled, SessionState::Failed);
        return Ok(true);
    }
    let pumped = pumped?;
    let answer = &mut entry.delivery.answer;
    let took = answer.as_ref().and_then(|_| acp.took());
    if let (Some(ok), Some(send)) = (took, answer.take_if(|_| took.is_some())) {
        let _ = task_answers::end(home, &send, ok);
    }
    // Stored modes freeze in memory as soon as an own-Auto switch is sent, so neither the switch nor its stop can widen them.
    if !acp.own_auto_sent() {
        let known = |mode| crate::caps::canonical::from_native(AgentKind::Acp, mode);
        let auto_allow =
            acp_answers_permissions_with(settings, home, &entry.meta, linked, cap, ledger);
        let now = super::read::effective_acp_mode(acp, &entry.meta, cap, allow_full, auto_allow).1;
        let reported = acp.reported_mode().and_then(known);
        let core_auto = auto_allow
            && acp.strict_allows_auto()
            && !acp.mode_unmet()
            && now == Some(crate::api::CanonicalMode::Auto);
        let now = now.filter(|_| acp.spawned_with_skip() || reported.is_some());
        let both = (reported.into_iter().chain(now)).map(crate::caps::canonical::to_choice);
        entry.observer.mode = both.max_by_key(|mode| crate::caps::rank(*mode));
        let modes = [now, entry.meta.ran_mode.as_deref().and_then(known)];
        let modes =
            modes.map(|m| m.map_or(PermissionChoice::Ask, crate::caps::canonical::to_choice));
        entry.meta.start_mode = modes.into_iter().reduce(crate::caps::meet);
        if acp.handshaken() {
            entry.meta.next_mode = Some(if core_auto {
                PermissionChoice::Auto
            } else if !auto_rule
                && entry.meta.ran_mode.is_none()
                && entry.observer.mode == Some(PermissionChoice::Ask)
            {
                // Project answers can leave an Auto limit after the user turns them off.
                PermissionChoice::Ask
            } else {
                acp.next_mode(now, entry.meta.ran_mode.as_deref())
            });
            acp.note_resume(now);
        }
    }
    let state = match pumped {
        Ok(true) if acp.handshaken() && super::launch_plan::conflicting(&entry.meta) => {
            SessionState::Failed
        }
        Ok(true) => {
            let marked = super::memory::seat_marked_outside(home, &entry.meta).is_some();
            acp.try_own_auto_switch(eligible, marked, cap, &entry.meta.cwd);
            if acp.handshaken() && acp_loading.contains_key(&entry.meta.id) {
                acp_settled.push((entry.meta.id.clone(), true));
            }
            return Ok(before != acp_meta_key(&entry.meta)
                || took.is_some()
                || acp.take_mode_dirty()
                || acp.take_steer_dirty()
                || acp.take_switch_dirty());
        }
        Ok(false) => resumable(&entry.meta),
        Err(reason) => {
            eprintln!("session {}: {reason}", entry.meta.id);
            entry.meta.problem = entry
                .meta
                .acp_agent
                .as_deref()
                .filter(|_| !acp.handshaken())
                .and_then(|name| crate::problems::acp_failed(&crate::acp::label_of(name), &reason));
            SessionState::Failed
        }
    };
    stop_acp_entry(entry, home, queue, acp_settled, state);
    Ok(true)
}

/// Fields of an ACP session's metadata whose changes trigger a snapshot save.
fn acp_meta_key(meta: &Session) -> impl PartialEq + use<> {
    (
        meta.agent_session_id.clone(),
        meta.model.clone(),
        meta.effort.clone(),
        meta.ran_mode.clone(),
        meta.start_mode,
        meta.next_mode,
    )
}

/// The core auto-allows an ACP seat's permission asks: its project's switch is on, and never in Home.
pub(super) fn acp_auto_allow(
    settings: &Settings,
    home: &Path,
    project: &Path,
    linked: Option<&Path>,
) -> bool {
    settings.acp_auto_on(project, linked) && !crate::home_lock::in_home(home, project)
}

/// Whether Auto applies to this seat (project switch or `Auto` startup mode, writable and within ceiling),
/// independent of whether outside content stopped automatic answers.
pub(super) fn acp_auto_rule_with(
    settings: &Settings,
    home: &Path,
    meta: &Session,
    linked: Option<&Path>,
    cap: PermissionChoice,
    ledger: Option<&crate::ledger::LedgerSnapshot>,
) -> bool {
    if meta.read_only || meta.home_lock {
        return false;
    }
    let cap_rank = crate::caps::rank(crate::caps::resolve(cap, None)).unwrap_or(0);
    if crate::acp::modes::mode_rank(crate::api::CanonicalMode::Auto) > cap_rank {
        return false;
    }
    // `ran_mode` is the stored (capped) choice, never raised by entry arguments (`acp_capped_ran_mode`).
    let by_mode =
        meta.ran_mode.as_deref() == Some("auto") && !crate::home_lock::in_home(home, &meta.project);
    if !(acp_auto_allow(settings, home, &meta.project, linked) || by_mode) {
        return false;
    }
    let ro = match ledger {
        Some(snap) => snap.seats_read_only(std::slice::from_ref(&meta.id)),
        None => crate::ledger::Ledger::open(home).seats_read_only(std::slice::from_ref(&meta.id)),
    };
    !ro
}

/// `acp_auto_allow` for a seat: never for a locked seat either, which runs at Accept edits or lower, nor for one
/// whose effective ceiling is below `Auto`, nor for one marked as having read outside content (`seat_marked_outside`:
/// the core marks what the seat's own tool calls read, and the pump asks again before each ask it would allow, so a
/// read mid-session stops it at once).
/// Also honors an owner-configured ACP startup mode of `Auto` (`ran_mode == Some("auto")`) on non-Home, untainted seats.
/// Shared by both `pump_acp_entry` and `effective_acp_mode` so displayed mode and core auto-answer never disagree.
pub(super) fn acp_answers_permissions_with(
    settings: &Settings,
    home: &Path,
    meta: &Session,
    linked: Option<&Path>,
    cap: PermissionChoice,
    ledger: Option<&crate::ledger::LedgerSnapshot>,
) -> bool {
    acp_auto_rule_with(settings, home, meta, linked, cap, ledger)
        && super::memory::seat_marked_outside(home, meta).is_none()
}

#[cfg(test)]
pub(super) fn acp_answers_permissions(
    settings: &Settings,
    home: &Path,
    meta: &Session,
    linked: Option<&Path>,
) -> bool {
    acp_answers_permissions_with(
        settings,
        home,
        meta,
        linked,
        PermissionChoice::FullAccess,
        None,
    )
}
