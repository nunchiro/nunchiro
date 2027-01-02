//! Team seats: a teammate's seat session, its lead, and the cards and notes a lead's work raises.
use super::start::limit::{rows, set_parent, take_line};
use super::*;
use crate::ledger::resume::StopPoint;
pub(super) fn lead_origin<'a>(s: &'a Sessions, id: &str) -> Option<(String, &'a Path)> {
    let ledger = crate::ledger::Ledger::open(&s.home).load_snapshot();
    lead_origin_in(s, id, &ledger).ok()?
}
pub(super) fn lead_origin_in<'a>(
    s: &'a Sessions,
    id: &str,
    ledger: &crate::ledger::LedgerSnapshot,
) -> Result<Option<(String, &'a Path)>, String> {
    let all = crate::team::Team::open(&s.home).list()?;
    let leads = |id: &String| all.iter().any(|t| t.lead && t.id == *id);
    let mut next = Some(id);
    for _ in 0..32 {
        let Some(entry) = next.and_then(|id| s.entries.get(id)) else {
            break;
        };
        let meta = &entry.meta;
        if ledger.coordinates(&meta.id) {
            return Ok(Some((meta.id.clone(), &meta.project)));
        }
        if let Some(t) = meta.teammate.as_ref().filter(|t| leads(t)) {
            return Ok(Some((t.clone(), &meta.project)));
        }
        next = meta.parent.as_deref();
    }
    Ok(None)
}

/// Whether `id` itself currently holds the Lead seat of `project` (no ancestor walk).
pub(in crate::sessions) fn is_project_lead(
    s: &Sessions,
    id: &str,
    project: &Path,
    linked: Option<&Path>,
    ledger: &crate::ledger::LedgerSnapshot,
) -> bool {
    let Some(meta) = s.entries.get(id).map(|e| &e.meta) else {
        return false;
    };
    let base = base_place(s, linked.unwrap_or(project));
    if !chat_in(s, meta, &base) {
        return false;
    }
    let named = ledger
        .place(&base)
        .coordinator
        .or_else(|| ledger.place(project).coordinator);
    let Some(lead) = lead_key(&s.home, &base, named) else {
        return false;
    };
    meta.id == lead || meta.teammate.as_deref() == Some(lead.as_str())
}

impl Entry {
    /// A worker started directly in a linked checkout reports to its repository.
    /// Use the verified link kept at start, never the display hint on the row.
    pub(super) fn message_project(&self) -> &Path {
        if self.meta.teammate.is_none()
            && let Some(repo) = &self.linked
        {
            return repo;
        }
        &self.meta.project
    }
}

pub(crate) fn normal_place(path: &Path) -> PathBuf {
    crate::home_lock::canonical_ancestor(path).unwrap_or_else(|| path.to_path_buf())
}
/// The place that a start in `place` gets: a chat in a recorded worktree has the parent repository as its project,
/// so all recorded worktrees of one repository are one place with it.
pub(crate) fn base_place(s: &Sessions, place: &Path) -> PathBuf {
    let place = normal_place(place);
    s.recorded_worktree_project(&place).unwrap_or(place)
}
/// Whether a chat is in `place`. The disk is asked only when the paths differ.
pub(crate) fn chat_in(s: &Sessions, meta: &Session, place: &Path) -> bool {
    meta.project == place || meta.project == base_place(s, place)
}

/// Only for the busy check and idle cleanup. Never return a delivery address.
pub(crate) fn elsewhere(s: &Sessions, key: &str, here: &Path) -> Option<PathBuf> {
    s.entries
        .values()
        .filter(|e| {
            e.meta.teammate.as_deref() == Some(key) && e.agent_live() && !chat_in(s, &e.meta, here)
        })
        .max_by_key(|e| (s.seat_busy(&e.meta.id), !s.seat_idle(&e.meta.id)))
        .map(|e| e.meta.project.clone())
}
/// The teammate's newest seat, also an ended one.
pub(super) fn last_seat<'a>(
    sessions: &'a Sessions,
    teammate: &str,
    place: Option<&Path>,
) -> Option<&'a Session> {
    rows(sessions)
        .filter(|m| m.teammate.as_deref() == Some(teammate))
        .filter(|m| place.is_none_or(|p| chat_in(sessions, m, p)))
        .max_by_key(|m| {
            let a = sessions.queue.attention(&m.id);
            (a.last_activity, a.completion_seq)
        })
}
/// From now the mode of `new` limits what the workers of `old` start, the ended ones too.
pub(super) fn join(sessions: &mut Sessions, new: &str, old: &str) {
    take_line(sessions, new, old);
    if let Some(parent) = (sessions.entries.get(new)).and_then(|e| e.meta.parent.clone()) {
        sessions.set_core_parent(new, &parent);
    }
}
/// Clears its flag when dropped: a "one at a time" flag of a thread stays right however the thread ends.
pub(crate) struct ClearOnDrop(pub &'static std::sync::atomic::AtomicBool);
impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
/// The asker of the playbook card: the user's own rules file, no session.
pub(crate) const PLAYBOOK_ASKER: &str = "user";
pub(super) use crate::ledger::lead_key;
/// Resolves a live local session of `place` by session id or label (for `task hand --to`).
pub(crate) fn resolve_seat_in_place(s: &Sessions, target: &str, place: &Path) -> Option<String> {
    if let Some(e) = s.entries.get(target)
        && e.agent_live()
        && e.meta.project == place
    {
        return Some(e.meta.id.clone());
    }
    s.entries
        .values()
        .find(|e| e.agent_live() && e.meta.project == place && e.meta.label == target)
        .map(|e| e.meta.id.clone())
}

/// The name of a closed coordinator, for the window.
pub(super) fn gone_name(sessions: &Sessions, id: &str) -> String {
    let label = sessions.entries.get(id).map(|e| e.meta.label.clone());
    let label = label.filter(|label| !label.is_empty());
    label.unwrap_or_else(|| id[..id.len().min(6)].to_string())
}
impl Sessions {
    /// Ticket 990: the live session that is this teammate's seat, by the id the core stored on it when it opened the
    /// seat (a renamed tab is still the seat; a tab that only shares the name is not).
    /// A lead key's live seat: a teammate's seat, or the session itself when the key is a coordinator session's id
    /// (`coordinator_key`).
    /// Mockup m5 F4: a one-writer refusal is said in the place's room too ("Refused by Nunchiro"), so the user sees
    /// it where the coordinator's work shows, not only in the agent's own tool output.
    pub(crate) fn writer_refused(&mut self, place: &Path, why: &str) {
        let key = format!("{}\n{why}", place.display());
        if !crate::ledger::writer_refusal(why) || !crate::ledger::refusal_due(&key, queue::now_ms())
        {
            return;
        }
        let lead = self.coordinator_key(place).unwrap_or_default();
        let name: String = why
            .trim_start_matches("Refused: ")
            .chars()
            .take(300)
            .collect();
        let note = crate::room::TeamNote {
            what: "refused".into(),
            worktree: None,
            name: Some(name),
            branch: None,
            merged: None,
            seat: None,
        };
        self.team_note(
            place,
            &lead,
            None,
            format!("Refused by Nunchiro. {why}"),
            note,
        );
    }
    /// Whether `id`, assigned to `task`, is a read-only seat: the flag its start recorded when it already sits there;
    /// else its launch (`launched_read_only`). Never by its name alone.
    pub(crate) fn seat_read_only(&self, task: &crate::ledger::Task, id: &str) -> bool {
        if let Some(seat) = task.seats.iter().find(|s| s.session == id) {
            return !seat.writes;
        }
        self.launched_read_only(id)
    }
    /// MF-2 (K4): the checkout key of every live agent that writes, but `except` (the session being seated, or the runs
    /// a resume continues). A writer whose key was never read counts by its folder, compared as a path. No `git` here.
    pub(crate) fn live_writer_keys(
        &self,
        except: &[String],
    ) -> BTreeMap<String, crate::ledger::CheckoutKey> {
        self.entries
            .iter()
            .filter(|(id, e)| {
                e.agent_live()
                    && e.meta.kind != AgentKind::Shell
                    && !except.contains(id)
                    && !self.launched_read_only(id)
            })
            .map(|(id, e)| {
                let key = e
                    .checkout_key
                    .clone()
                    .unwrap_or_else(|| (e.meta.cwd.clone(), e.meta.cwd.clone()));
                (id.clone(), key)
            })
            .collect()
    }
    /// Whether this session's launch held it to reading (`caps::launched_read_only`), as its row keeps it across a core
    /// restart (R2-MF-2); a launch the core no longer knows on a row from before that counts as one that writes.
    pub(crate) fn launched_read_only(&self, id: &str) -> bool {
        self.grants.read_only.contains(id)
            || self.entries.get(id).is_some_and(|e| {
                e.read_only
                    || e.meta.read_only
                    || e.args
                        .as_deref()
                        .is_some_and(|args| crate::caps::launched_read_only(e.meta.kind, args))
            })
    }
    pub(crate) fn is_keep_open(&self, id: &str) -> bool {
        self.grants.keep_open.contains(id)
    }
    /// A live bot or named coordinator in the project that owns this message.
    pub(crate) fn seat_in(&self, key: &str, place: &Path) -> Option<String> {
        let here = |e: &Entry| e.agent_live() && chat_in(self, &e.meta, place);
        self.entries
            .values()
            .find(|e| e.meta.teammate.as_deref() == Some(key) && here(e))
            .or_else(|| self.entries.get(key).filter(|e| here(e)))
            .map(|e| e.meta.id.clone())
    }

    /// Sets `parent` on a newly started core-owned session (e.g. `task review` when a non-writer coordinator exists).
    pub(crate) fn set_core_parent(&mut self, child: &str, parent: &str) {
        set_parent(self, child, parent);
        let _ = self.save();
    }
    /// ORCH-2 K3 step 5: whether a Claude session's live permission mode is bounded by a ceiling (child, core-started
    /// `no_mcp`, read-only launch, or read-only ledger seat).
    pub(crate) fn claude_mode_capped(&self, id: &str) -> bool {
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        if entry.meta.kind != AgentKind::Claude {
            return false;
        }
        !super::settings::allow_full_access(&self.settings, &self.home)
            || entry
                .meta
                .machine_access
                .is_some_and(|a| a < crate::machines::MachineAccess::FullAccess)
            || entry.meta.parent.is_some()
            || entry.meta.no_mcp
            || self.launched_read_only(id)
            || crate::ledger::Ledger::open(&self.home)
                .seats_read_only(&[id.to_string()])
                .unwrap_or(true)
    }
    /// ORCH-2 K3 step 5: raw Shift+Tab escapes cycle Claude's mode past its ceiling; a capped session changes mode
    /// only through `set_mode`.
    pub(super) fn check_send_text_caps(&self, id: &str, text: &str) -> Result<(), String> {
        if self.claude_mode_capped(id) && has_shift_tab_seq(text) {
            return Err(
                "caps_escalation_denied: change this session's mode from its mode list".into(),
            );
        }
        Ok(())
    }
    pub(super) fn lead_enter(&mut self, id: &str, text: &str) -> Result<(), String> {
        if text.ends_with('\r') {
            let meta = &self.entry(id)?.meta;
            let (seat, project) = (meta.teammate.clone(), meta.project.clone());
            if seat.is_some() && self.team_lead_of(id) == seat {
                crate::events::owner_prompt(&project, id);
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn seat_of(&self, teammate: &str) -> Option<String> {
        self.legacy_role_seat(teammate)
    }
    /// Existing role and display rules only. Use seat_in for actions.
    pub(crate) fn legacy_role_seat(&self, teammate: &str) -> Option<String> {
        self.entries
            .values()
            .find(|e| e.agent_live() && e.meta.teammate.as_deref() == Some(teammate))
            .or_else(|| self.entries.get(teammate).filter(|e| e.agent_live()))
            .map(|e| e.meta.id.clone())
    }
    /// The lead key of a place: the session the user made its coordinator, else its lead bot's id. Tasks, room lines
    /// and the core's nudges go to this key's seat (`seat_in`).
    pub(crate) fn coordinator_key(&self, place: &Path) -> Option<String> {
        // Not the lead bot's id while nobody knows whom the user named.
        let rules = crate::ledger::Ledger::open(&self.home)
            .try_place(place)
            .ok()?;
        lead_key(&self.home, place, rules.coordinator)
    }
    /// A session's close of a place's coordinator is refused: the coordinator is the user's choice, and its close would
    /// clear it. The user's own close still does.
    pub(crate) fn not_the_coordinator(&self, id: &str) -> Result<(), String> {
        let places = crate::ledger::Ledger::open(&self.home).places()?;
        let its = |p: &crate::ledger::Place| p.coordinator.as_deref() == Some(id);
        match places.into_iter().find(|(_, p)| its(p)) {
            Some((place, _)) => Err(format!(
                "that session coordinates {}: only the user closes it",
                place.file_name().unwrap_or_default().to_string_lossy()
            )),
            None => Ok(()),
        }
    }
    /// A coordinator session closed: its place falls back to its lead bot (or none), its open tasks follow, and the
    /// window says no session coordinates there now.
    pub(crate) fn coordinator_left(&mut self, id: &str) {
        let ledger = crate::ledger::Ledger::open(&self.home);
        let Some(place) = ledger.coordinated_by(id) else {
            return;
        };
        let to = lead_key(&self.home, &place, None);
        let done = ledger.lead_change(&place, None, to.as_deref(), |p| {
            p.coordinator = None;
            p.coordinator_gone = Some(gone_name(self, id));
            // Else `follow` takes it, when its row is gone, for a restart that made no session.
            if let Some(h) = &mut p.handed
                && h.over.as_ref().is_some_and(|(_, new)| new == id)
            {
                (h.over, h.workers) = Default::default();
            }
            Ok(())
        });
        if let Err(e) = done {
            eprintln!(
                "coordinator of {} not cleared after its close: {e}",
                place.display()
            );
            return;
        }
        crate::events::tasks(&place);
    }
    /// Codex's weekly share lives in its own records, read when the window reads usage. With the window closed, a
    /// live Codex agent still counts against the budgets: the core reads the limits itself every few minutes, off the
    /// registry lock and on its own thread (one at a time).
    pub(crate) fn usage_tick(registry: &std::sync::Arc<std::sync::Mutex<Sessions>>, home: &Path) {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        static LAST: AtomicU64 = AtomicU64::new(0);
        static BUSY: AtomicBool = AtomicBool::new(false);
        const EVERY_MS: u64 = 5 * 60_000;
        let now = queue::now_ms();
        if now.saturating_sub(LAST.load(Ordering::Relaxed)) < EVERY_MS {
            return;
        }
        let codex = registry.lock().is_ok_and(|s| {
            s.entries
                .values()
                .any(|e| e.agent_live() && e.meta.kind == AgentKind::Codex)
        });
        if !codex || BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        LAST.store(now, Ordering::Relaxed);
        let (registry, home) = (registry.clone(), home.to_path_buf());
        let spawned = std::thread::Builder::new()
            .name("budget-usage".into())
            .spawn(move || {
                // Cleared however the thread ends, a panic included, so a later tick reads again.
                let _busy = ClearOnDrop(&BUSY);
                let reply = crate::usage::reply(&home, true, false, false);
                crate::account_near::after_usage(&registry, &home, &reply, now as i64 / 1000);
            });
        if spawned.is_err() {
            BUSY.store(false, Ordering::SeqCst);
        }
    }
    /// A schedule's new teammate seat: a goal run waiting for Start or past its stop time (`goal::seat_gate`) holds.
    pub(crate) fn scheduled_launch(
        &self,
        project: Option<&Path>,
        start: &StartSession,
    ) -> Result<Launch, String> {
        let ledger = crate::ledger::Ledger::open(&self.home);
        let place = project.map(|p| ledger.try_place(p)).transpose()?;
        let place = place.unwrap_or_default();
        crate::ledger::goal::seat_gate(&place, queue::now_ms())?;
        self.launch_as(None, start.clone(), false)
    }
    /// The user's rules for a project as the ledger keeps them (the defaults when it keeps none).
    pub(crate) fn ledger_place(&self, project: &Path) -> crate::ledger::Place {
        crate::ledger::Ledger::open(&self.home).place(project)
    }
}

impl Sessions {
    /// A goal run's stop time came (`now`): the coordinator hears it in its room (wrap up, finish or park the open
    /// tasks, report) and the window draws the card again as the stopped run's report. Running seats go on.
    /// The ledger is read only when its file changed or the next stop time is due (one stat a tick otherwise).
    pub(crate) fn goal_stops(&mut self, now: u64) {
        static NEXT: std::sync::Mutex<Option<(std::time::SystemTime, Option<u64>)>> =
            std::sync::Mutex::new(None);
        static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let ledger = crate::ledger::Ledger::open(&self.home);
        let stamp = fs::metadata(self.home.join("ledger.json"))
            .and_then(|m| m.modified())
            .ok();
        let Ok(mut next) = NEXT.lock() else { return };
        if let (Some(stamp), Some((seen, due))) = (stamp, *next)
            && seen == stamp
            && due.is_none_or(|t| now < t)
        {
            return;
        }
        let stopped = match ledger.stop_goal_runs(now) {
            Ok(s) => s,
            Err(e) => {
                // One line a minute at most.
                if now.saturating_sub(SAID.swap(now, std::sync::atomic::Ordering::Relaxed))
                    >= 60_000
                {
                    eprintln!("goal run stop times not read: {e}");
                }
                return;
            }
        };
        *next = fs::metadata(self.home.join("ledger.json"))
            .and_then(|m| m.modified())
            .ok()
            .map(|stamp| (stamp, ledger.next_goal_stop()));
        drop(next);
        for (place, d) in stopped {
            if let Some(lead) = self.coordinator_key(&place) {
                self.team_note(
                    &place,
                    &lead,
                    None,
                    crate::ledger::goal::stop_line(&d),
                    crate::room::TeamNote {
                        what: "goal-stopped".into(),
                        worktree: None,
                        name: d.stop.clone(),
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                );
            }
            crate::events::tasks(&place);
        }
    }
    /// The project a session works in, as the ledger keys a place.
    pub(crate) fn session_place(&self, id: &str) -> Result<PathBuf, String> {
        let project = &self.entries.get(id).ok_or("unknown session")?.meta.project;
        Ok(fs::canonicalize(project).unwrap_or_else(|_| project.clone()))
    }
    /// Ticket 992: the level of the teammate's newest seat when only its run ended (see `seat_to_resume`).
    pub(crate) fn last_seat_level(
        &self,
        teammate: &str,
        place: &Path,
    ) -> Option<crate::team::Level> {
        last_seat(self, teammate, Some(place))
            .filter(|m| m.state == SessionState::Resumable)
            .and_then(|m| m.level)
    }
    /// The conversation a plain open of this teammate continues: its newest seat's, when that seat ended without being
    /// closed (a core restart leaves it Resumable) and can resume in `start`'s agent and folder. Claude writes its
    /// transcript at the first finished turn, so before that there is nothing to resume (as `handoff_target`).
    /// Ticket 992: only a seat that ran at `level`, the level this open uses, so the model never changes inside a
    /// conversation.
    /// Ticket 1130 B-L3: `undo` names the seat instead (the window's Undo of a new conversation): any seat of this
    /// teammate that no longer runs, a closed one too.
    pub(crate) fn seat_to_resume(
        &self,
        teammate: &str,
        start: &StartSession,
        level: Option<crate::team::Level>,
        undo: Option<&str>,
    ) -> Option<String> {
        let newest = |e: &&Entry| {
            let a = self.queue.attention(&e.meta.id);
            (a.last_activity, a.completion_seq)
        };
        // The exact path, as the start looks for the earlier run. A chat of a recorded worktree has another project, so
        // its bot gets a new conversation after a restart.
        let project = fs::canonicalize(&start.project).ok();
        let mut seats = self.entries.values().filter(|e| {
            e.meta.teammate.as_deref() == Some(teammate)
                && Some(&e.meta.project) == project.as_ref()
        });
        let last = match undo {
            Some(old) => seats.find(|e| e.meta.id == old && !e.agent_live())?,
            None => seats.max_by_key(newest)?,
        };
        let meta = &last.meta;
        ((meta.state == SessionState::Resumable || undo.is_some())
            && meta.kind == start.kind
            && (meta.level.is_none() || meta.level == level) // a seat from before levels has none
            && (meta.kind == AgentKind::Codex || self.queue.attention(&meta.id).completion_seq > 0))
            .then(|| meta.agent_session_id.clone())
            .flatten()
    }
    /// Text or keys go to this session's input box now.
    pub(super) fn touch_input(&mut self, id: &str) {
        let a = self.queue.attention(id);
        if let Some(entry) = self.entries.get_mut(id) {
            entry.delivery.touch_input(a.completion_seq, a.working);
        }
    }
    /// A seat with no turn running, no question waiting, nothing queued or on its way, and a turn
    /// finished since the last text or key went to its input box.
    pub(crate) fn seat_idle(&self, id: &str) -> bool {
        let a = self.queue.attention(id);
        !a.working
            && !a.waiting
            && self.entries.get(id).is_some_and(|e| {
                e.meta.send_queue.is_empty() && e.delivery.seat_idle(a.completion_seq)
            })
    }
    /// Ticket 1130 B-L3: a turn runs or waits at a question: "New conversation" stops such a seat at once. One between
    /// turns is not busy (a Lead then hands over first).
    pub(crate) fn seat_busy(&self, id: &str) -> bool {
        let a = self.queue.attention(id);
        a.working || a.waiting
    }
    /// Ticket 1191: the agent process of this seat makes no progress: it is stopped (kill -STOP, a tracer). Read
    /// from the kernel, so a slow agent that still runs (silent, waiting on the network) is never stuck. Read live, not
    /// kept: a stopped agent draws nothing, and the window's snapshot is built each `SNAPSHOT_FORCE` (1 s) anyway.
    /// shortcut: only the stopped state; a process that runs but is hung (no output and no CPU while a prompt waits)
    /// still reads idle. Add that reading if a drive shows such a hang.
    pub(crate) fn seat_stuck(&self, id: &str) -> bool {
        self.agent_pid(id).is_some_and(crate::peer::stopped)
    }
    /// The agent process of a live local seat (its terminal's, or an ACP agent's); none for a remote one.
    pub(crate) fn agent_pid(&self, id: &str) -> Option<u32> {
        let e = self.entries.get(id)?;
        // Not a Shell seat: its pid is the user's own shell, whose stopped job (Ctrl-Z) is no stuck agent.
        (e.meta.state == SessionState::Running
            && e.meta.machine.is_none()
            && !e.agent_ended
            && e.meta.kind != AgentKind::Shell)
            .then(|| {
                e.pty
                    .as_ref()
                    .map(|p| p.pid())
                    .or_else(|| e.acp.as_ref().map(|a| a.pid()))
            })?
    }
    /// Ticket 1130 B-L3 round 2: ends a seat for a new conversation; its row always stays (History). A seat whose run
    /// ended a moment ago is left as it is: `close` takes the two-phase path for such a row (`close_later`), and the
    /// row with its conversation id would be gone ten seconds later.
    /// Round 5: otherwise it is the ordinary close, as the window's Close and ticket 1096 make it. An ACP seat's chat
    /// feed ends with its run there too (`acp_chat`'s shortcut: kept in memory only), and an agent without
    /// `loadSession` leaves no conversation id; neither is changed here.
    pub(crate) fn end_seat(&mut self, id: &str) -> Result<(), String> {
        if self.entry(id)?.meta.state != SessionState::Running {
            return Ok(());
        }
        self.close(id, true, false).map(|_| ())
    }
    /// Ticket 1130 B-L3 round 5: holds row `id` out of the Closed-row bound while an Undo that continues it runs.
    pub(crate) fn hold_row(&mut self, id: &str, on: bool) {
        if on {
            self.close_hold.held_rows.insert(id.into());
        } else {
            self.close_hold.held_rows.remove(id);
        }
    }
    /// Ticket 1130 B-L3 round 2: a teammate's new conversation keeps the session that started its old seat (its Lead),
    /// as a resumed run does (V2.5-30), so its wake lines and questions still reach that Lead.
    pub(crate) fn seat_parent(&mut self, id: &str, parent: &str) -> Result<Session, String> {
        self.entry(id)?;
        set_parent(self, id, parent);
        if let Err(e) = self.save() {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Sessions,
                format_args!("parent link not saved yet: {e}"),
            );
        }
        let meta = self.entry(id)?.meta.clone();
        Ok(self.snapshot_session(&meta))
    }
    /// Ticket 990: the teammate a lead may open: the caller is the live seat of its place's lead, and `name` is another
    /// teammate of that place. Gives the teammate's id.
    pub(crate) fn lead_may_open(
        &self,
        caller: &crate::grants::Caller,
        name: &str,
    ) -> Result<String, String> {
        let team = crate::team::Team::open(&self.home);
        let all = team.list()?;
        let ledger = crate::ledger::Ledger::open(&self.home).snapshot()?;
        let seat = self
            .entries
            .get(&caller.id)
            .filter(|e| e.agent_live())
            .and_then(|e| e.meta.teammate.as_deref());
        // The coordinator the user named, or the place's lead bot's seat when the user named none.
        let place = match ledger.coordinated_by(&caller.id) {
            Some(p) if self.entries.get(&caller.id).is_some_and(|e| e.agent_live()) => {
                Some(team.place(&p))
            }
            _ => all
                .iter()
                .find(|t| t.lead && Some(t.id.as_str()) == seat)
                .filter(|t| {
                    let place = t.project.clone().unwrap_or_else(|| team.home());
                    ledger.place(&place).coordinator.is_none()
                })
                .map(|t| t.project.clone()),
        }
        .ok_or("only the coordinator of a place opens its teammates")?;
        // A goal run's gate holds for a teammate's seat too.
        if let Some(p) = &place {
            crate::ledger::goal::seat_gate(&ledger.place(p), queue::now_ms())?;
        }
        all.iter()
            .find(|t| {
                Some(t.id.as_str()) != seat
                    && t.project == place
                    && t.name.to_lowercase() == name.trim().to_lowercase()
            })
            .map(|t| t.id.clone())
            .ok_or_else(|| format!("no teammate named {} in this place", name.trim()))
    }
    /// Ticket 990: the lead (teammate id) a session works for: itself when it is a lead's seat, else the first lead's
    /// seat up its parent chain. A worktree such a session makes joins that lead's team.
    /// A session the user made a place's coordinator is its own lead key, and the sessions it started are its team.
    pub(crate) fn team_lead_of(&self, id: &str) -> Option<String> {
        lead_origin(self, id).map(|(key, _)| key)
    }
    /// What the orchestration watch reads of a seat's session; a session the registry does not hold is not live.
    pub(crate) fn seat_facts(&self, id: &str) -> crate::liveness::Facts {
        let Some(e) = self.entries.get(id) else {
            return Default::default();
        };
        let s = self.snapshot_session(&e.meta);
        crate::liveness::Facts {
            live: e.agent_live(),
            working: s.attention.working,
            waits: s.attention.asking
                || s.attention.mac_wait.is_some()
                || crate::delivery::blocked(&s.pending)
                || crate::browser::step::waiting(&self.queue, id)
                || crate::hands::step::waiting(&self.queue, id),
            last: s.attention.last_activity,
            queued: e
                .meta
                .send_queue
                .iter()
                .filter(|r| r.status == "queued")
                .min_by_key(|r| r.at)
                .map(|r| (r.id.clone(), r.at)),
        }
    }
    /// ORCH-2 §2.4, §2.5 (O2-10): exact live seat facts for `liveness::live`, including direct hold cause and quota.
    /// A session the registry does not hold is unobserved, unless its close is pending or its machine says it ended.
    pub(crate) fn live_seat_facts(&self, id: &str) -> crate::liveness::live::LiveSeat {
        use crate::liveness::live::{LiveSeat, ended_word};
        let Some(e) = self.entries.get(id) else {
            let closing = self.close_hold.closing.as_ref();
            let ended = closing.is_some_and(|c| c.entry.meta.id == id)
                || ended_word(self.seat_now(id).state);
            return if ended {
                LiveSeat::default()
            } else {
                LiveSeat::unseen()
            };
        };
        let s = self.snapshot_session(&e.meta);
        let dialog = s.pending.iter().any(|p| p.kind == queue::Kind::Dialog);
        LiveSeat {
            name: e.meta.label.clone(),
            unobserved: false,
            live: e.agent_live(),
            working: s.attention.working,
            waits: s.attention.asking
                || s.attention.mac_wait.is_some()
                || crate::delivery::blocked(&s.pending)
                || crate::browser::step::waiting(&self.queue, id)
                || crate::hands::step::waiting(&self.queue, id),
            dialog,
            composer_draft: self.box_edited(id),
            quota: self.quota_until(id).is_some(),
            last: s.attention.last_activity,
            queued: e
                .meta
                .send_queue
                .iter()
                .filter(|r| r.status == "queued" && !self.core_rows.contains(&r.id))
                .min_by_key(|r| r.at)
                .map(|r| (r.id.clone(), r.at)),
        }
    }
    /// Ticket 1081 (security look 2): the one check an auto-advance line passes, before it is written now and again
    /// before its queued row is written. The line is the core's, sent under no seat's or token's identity, so it goes
    /// only to a live session that is a seat (or the lead's seat, a Lead bot's or the coordinator session) of an open task, in a place that still exists with
    /// auto-advance on, and whose own token (or the token it was started under) is not revoked.
    pub(crate) fn core_may(&self, id: &str) -> Result<(), crate::liveness::CoreLineErr> {
        self.line_allowed(id, None)
    }
    fn line_allowed(
        &self,
        id: &str,
        brief: Option<&str>,
    ) -> Result<(), crate::liveness::CoreLineErr> {
        use crate::liveness::CoreLineErr;
        let meta = &self
            .entries
            .get(id)
            .filter(|e| e.agent_live())
            .ok_or(CoreLineErr::Skipped("skipped: the seat is not running"))?
            .meta;
        if self
            .token_origin(meta)
            .is_some_and(|t| crate::tokens::by_caller(&self.home, &t).is_none())
        {
            return Err(CoreLineErr::Skipped(
                "skipped: the seat's token was revoked",
            ));
        }
        let ledger = crate::ledger::Ledger::open(&self.home);
        // The lead key is a Lead bot's id, or the session itself while the user has it coordinate the task's place.
        ledger
            .list()
            .map_err(CoreLineErr::Failed)?
            .iter()
            .filter(|t| t.closed.is_none())
            .filter(|t| {
                t.seats.iter().any(|s| s.session == id)
                    || t.lead.as_deref().is_some_and(|l| {
                        meta.teammate.as_deref() == Some(l)
                            || l == id && ledger.coordinator(&t.place).as_deref() == Some(id)
                    })
            })
            .any(|t| {
                t.place.is_dir()
                    && match brief {
                        Some(send) => crate::ledger::round::matches_brief(t, id, send),
                        None => ledger.place(&t.place).auto,
                    }
            })
            .then_some(())
            .ok_or(CoreLineErr::Skipped(
                "skipped: the seat is on no open task of a place with auto-advance on",
            ))
    }
    /// A queued wake or core line no longer to be written: a wake line's worker was closed, its
    /// task closed, or its recorded wake state is stale; a core line's target fails `core_may` now.
    pub(super) fn row_gone(&self, id: &str, row: &crate::delivery::Send) -> bool {
        if self.memory_rows.contains(&row.id) {
            return false;
        }
        if self.core_rows.contains(&row.id) {
            return self.core_may(id).is_err() && self.line_allowed(id, Some(&row.id)).is_err();
        }
        if wake::is_joined_batch_row(self, &row.id) {
            return false;
        }
        self.wake_gone(&row.sender) || wake::wake_stale(self, id, row)
    }
    /// A start that waited for memory tells its asker how it ended (`pressure::wait`): a line as `CORE` through the
    /// normal send path, queued behind the user's rows as a wake line is. Unlike `core_line` it needs no task.
    pub(crate) fn memory_line(&mut self, id: &str, text: String) -> Result<(), String> {
        if let Reply::Delivery { send } = self.send_line(CORE, id, text)? {
            if send.status == "queued" {
                self.wake_rows.insert(send.id.clone());
            }
            // Also when written at once: its Enter may be dropped, and the row then waits in the queue.
            if matches!(send.status.as_str(), "queued" | "attempting") {
                self.memory_rows.insert(send.id);
            }
        }
        Ok(())
    }
    /// Ticket 1081: a line the core itself types into `id` through the normal send path, as `CORE` (no seat's or
    /// token's identity is borrowed). `core_may` decides before the write here and before a queued row is written
    /// (`row_gone`). Distinguishes benign TOCTOU skips from delivery failures so callers never pollute project
    /// rooms on a skip.
    pub(crate) fn core_line(
        &mut self,
        id: &str,
        text: String,
    ) -> Result<Option<crate::delivery::Send>, crate::liveness::CoreLineErr> {
        self.core_may(id)?;
        self.send_core_line(id, text)
    }
    fn send_core_line(
        &mut self,
        id: &str,
        text: String,
    ) -> Result<Option<crate::delivery::Send>, crate::liveness::CoreLineErr> {
        use crate::liveness::CoreLineErr;
        let older: Vec<String> = self
            .entries
            .get(id)
            .map(|e| {
                e.meta
                    .send_queue
                    .iter()
                    // A stall line names one seat and its step, and only a stop line says where the last writer
                    // stopped: a newer core line does not replace them.
                    .filter(|s| s.status == "queued" && self.core_rows.contains(&s.id))
                    .filter(|s| !s.content.starts_with("Stalled: "))
                    .filter(|s| !self.send_meta.stop_lines.contains(&s.id))
                    .map(|s| s.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        let Reply::Delivery { send } = self
            .send_line(CORE, id, text)
            .map_err(CoreLineErr::Failed)?
        else {
            return Ok(None);
        };
        if matches!(send.status.as_str(), "queued" | "attempting") {
            self.core_rows.insert(send.id.clone());
        }
        if send.status == "queued" {
            self.wake_rows.insert(send.id.clone());
            for old in older {
                self.finish_send(id, &old, "canceled")
                    .map_err(CoreLineErr::Failed)?;
            }
        }
        Ok(Some(send))
    }
    /// Ticket 990 slice g: what the registry knows about a session now, for a task's state word.
    /// A seat recorded on a ledger task: the level `task staff` opened it at, when it named one, and the skills of the
    /// `role` it works in.
    pub(crate) fn seated(
        &mut self,
        session: &str,
        level: Option<crate::team::Level>,
        role: Option<&str>,
    ) -> Result<(), String> {
        level.map_or(Ok(()), |level| self.role_seat_level(session, level))?;
        role.map_or(Ok(()), |role| role_skills::carry(self, session, role))
    }
    /// `id` was started, at any depth, by one of `of`: a child a writer seat's session started. A chain longer than
    /// 32 counts as started by them (fails closed); one whose starter left the registry ends there.
    /// `bots`: a starter that is a seat of one of these bots counts too, as when the bot's next seat adopted the child.
    pub(crate) fn started_under(&self, id: &str, of: &[String], bots: &[String]) -> bool {
        let Some(mut meta) = self.entries.get(id).map(|e| &e.meta) else {
            return false;
        };
        for _ in 0..32 {
            let Some(parent) = meta.parent.as_ref() else {
                return false;
            };
            if of.contains(parent) {
                return true;
            }
            match self.entries.get(parent) {
                Some(e) if e.meta.teammate.as_ref().is_some_and(|t| bots.contains(t)) => {
                    return true;
                }
                Some(e) => meta = &e.meta,
                None => return false,
            }
        }
        true
    }
    /// The bot (a teammate id) and model family the core knows session `id` as, for its ledger seat (`team::track`).
    pub(crate) fn seat_bot(&self, id: &str) -> Option<(Option<String>, String)> {
        let m = &self.entries.get(id)?.meta;
        let family = crate::team::track::family(m.kind, m.acp_agent.as_deref());
        Some((m.teammate.clone(), family))
    }

    #[cfg(test)]
    pub(crate) fn shell_exit_code(&self, id: &str) -> Option<i32> {
        self.entries.get(id)?.pty.as_ref()?.exit_code()
    }

    pub(crate) fn seat_now(&self, id: &str) -> crate::ledger::SeatNow {
        // R2-MF-3: a seat whose run is being resumed over ACP is that live run until its load ends (`settle_acp_loads`
        // moves the seat then), so neither K4 nor K9 reads it as stopped in between.
        let id = self
            .close_hold
            .acp_loading
            .iter()
            .find(|(next, prior)| {
                prior.iter().any(|p| p == id)
                    && self.entries.get(*next).is_some_and(Entry::agent_live)
            })
            .map_or(id, |(next, _)| next.as_str());
        let Some(e) = self.entries.get(id) else {
            if let Some(row) = self.remote.cache.values().flatten().find(|r| r.id == id) {
                let live = row.state == SessionState::Running && !row.agent_ended;
                return crate::ledger::SeatNow {
                    live,
                    state: crate::events::state(
                        row.state,
                        row.agent_ended,
                        live && row.attention.working,
                        row.pending.iter().map(|i| &i.kind),
                    ),
                };
            }
            return Default::default();
        };
        let live = e.agent_live();
        let asks = if live {
            self.queue.items_of(id)
        } else {
            vec![]
        };
        let state = crate::events::state(
            e.meta.state,
            e.agent_ended,
            live && self.queue.attention(id).working,
            asks.iter().map(|i| &i.kind),
        );
        let rests = state == "waiting";
        let state = match state {
            _ if live && super::room::waits_for_owner(self, id) => "question",
            _ if rests && super::room::waits(self, id) => "asks_lead",
            _ => state,
        };
        crate::ledger::SeatNow { live, state }
    }
    /// Ask the owner to approve this revision with its review evidence and any fallback reason.
    pub(crate) fn ask_merge(
        &mut self,
        session: &str,
        task: &crate::ledger::Task,
        revision: &str,
        reason: Option<&str>,
    ) -> Result<String, String> {
        // The card stores only what stands on the task. `owner_items_read` adds the lessons that wait, at each look.
        let on_task = task.learned.iter().filter(|l| l.id.is_none());
        let on_task = on_task.cloned().collect();
        let id = self.queue.ask_owner(
            session,
            queue::OwnerAsk::Merge {
                task: task.id.clone(),
                title: task.title.clone(),
                place: task.place.clone(),
                revision: revision.into(),
                learned: on_task,
                reason: reason.map(Into::into),
            },
        )?;
        // Look 11-17 v5 item 8: the task's board cards wait with the card, in the needs-decision column.
        if let Err(e) = crate::board::park_task(&self.home, task, true) {
            eprintln!(
                "board: task {} cards not moved to needs-decision: {e}",
                task.id
            );
        }
        Ok(id)
    }
    /// The user's rules granted the route with no card: a merge card that was asked only for a reason that held then
    /// (no judge, the host gone) goes, since its words would no longer be true. A card the rule itself asked for stays.
    pub(crate) fn retire_reasoned_merge_card(
        &mut self,
        task: &crate::ledger::Task,
    ) -> Result<(), String> {
        let reasoned = |i: &queue::Decision| {
            matches!(&i.owner, Some(queue::OwnerAsk::Merge { task: t, reason, .. })
                if *t == task.id && matches!(reason.as_deref(),
                    Some("no_judge" | "host_gone" | "proved_no_judge" | "proved_host_gone")))
        };
        if !self.queue.owner_items().iter().any(reasoned) {
            return Ok(());
        }
        self.queue.answer_owner(reasoned)?;
        // Its board cards leave the needs-decision column with it.
        if let Err(e) = crate::board::park_task(&self.home, task, false) {
            eprintln!("board: task {} cards not moved back: {e}", task.id);
        }
        Ok(())
    }
    /// M2 §3.1: raises one Decision item for an open `task ask` on a Work Item.
    pub(crate) fn ask_item(
        &mut self,
        session: &str,
        task: &crate::ledger::Task,
        ask: &crate::ledger::Ask,
    ) -> Result<String, String> {
        let (session, card) = question_card(self, session, task, ask);
        self.queue.ask_owner(&session, card)
    }
    /// A newer question can be on the ledger by the time the previous answer gets this lock.
    pub(crate) fn retire_item_ask(&mut self, task: &str) -> Result<(), String> {
        let open = crate::ledger::Ledger::open(&self.home)
            .list()?
            .into_iter()
            .find(|t| t.id == task && t.closed.is_none())
            .and_then(|t| t.ask);
        self.queue.answer_owner(
            |i| matches!(&i.owner, Some(queue::OwnerAsk::ItemAsk { task: t, ask_id, .. }) if t == task
                && !ask_id.starts_with(crate::room::LEAD_FIRST) && open.as_ref().is_none_or(|a| a.id != *ask_id)),
        )
    }
    /// A closed task has no merge card: a task the user dropped kept its card, and a yes there would have kept
    /// lessons of a dropped branch (real look 11-17).
    pub(crate) fn retire_merge_card(&mut self, task: &str) -> Result<(), String> {
        // N24: its board cards leave Needs you too.
        let ledger = crate::ledger::Ledger::open(&self.home);
        if let Some(t) = ledger.list()?.into_iter().find(|t| t.id == task)
            && let Some(closed) = &t.closed
        {
            let seats: Vec<String> = t.seats.iter().map(|s| s.session.clone()).collect();
            if let Err(e) = crate::board::retire_task(&self.home, &seats, &closed.how) {
                eprintln!("board: task {task} cards not retired: {e}");
            }
        }
        // Ticket 1004: nor a stall card or receipt. M2: nor an open item ask card.
        self.queue.clear_stall_receipt(task);
        self.retire_item_ask(task)?;
        self.queue.answer_owner(|i| {
            matches!(
                &i.owner,
                Some(queue::OwnerAsk::Merge { task: t, .. } | queue::OwnerAsk::Stall { task: t, .. })
                    if t == task
            )
        })
    }
    /// The lessons that stand on the task, as its open merge card `card` shows them; `None` when that card is gone or
    /// was replaced.
    pub(crate) fn merge_lessons(
        &self,
        card: &str,
        task: &str,
    ) -> Option<Vec<crate::ledger::Lesson>> {
        match self.queue.owner_decision(card)?.owner {
            Some(queue::OwnerAsk::Merge {
                task: t, learned, ..
            }) if t == task => Some(learned),
            _ => None,
        }
    }
    /// Ticket 990 slice h: the notes a seat reads, in front of the first prompt a lead sends it. Once per seat.
    pub(crate) fn with_notes(
        &self,
        id: &str,
        text: &str,
        stop_point: Option<&StopPoint>,
    ) -> Option<String> {
        let task = crate::ledger::Ledger::open(&self.home).of_seat(id)?;
        let mut due = task.seats.iter().filter(|s| !s.briefed);
        let seat = due.find(|s| s.session == id)?;
        let mut head = Self::seat_head(&self.home, &task, seat) + "\n";
        if let Some(block) = stop_point.and_then(|p| p.text_for(&task, id)) {
            head += &format!("{block}\n");
        }
        Some(head + text)
    }
    fn seat_head(home: &Path, task: &crate::ledger::Task, seat: &crate::ledger::Seat) -> String {
        crate::ledger::seat_head(home, task, seat, 1)
    }
    #[cfg(test)]
    pub(crate) fn test_edit_entry(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Session, &mut bool, &mut bool),
    ) {
        if let Some(e) = self.entries.get_mut(id) {
            f(&mut e.meta, &mut e.read_only, &mut e.agent_ended);
        }
    }
    #[cfg(test)]
    pub(crate) fn test_set_feature(&mut self, key: &str, value: serde_json::Value) {
        self.settings.features.insert(key.into(), value);
    }
    #[cfg(test)]
    pub(crate) fn test_mark_remote(&mut self, id: &str, remote: bool) {
        if remote {
            self.grants.remote.insert(id.into());
        } else {
            self.grants.remote.remove(id);
        }
    }
    /// A bot offers the user a new bot, as a card for the owner. Only the session the core itself marked as a bot's
    /// seat may: a worker says it to its lead, and a session that only carries a bot's name is no seat.
    pub(super) fn bot_offer(
        &mut self,
        caller: &crate::grants::Caller,
        name: &str,
        job: &str,
        why: &str,
    ) -> Response {
        let team = crate::team::Team::open(&self.home);
        let from = self
            .entries
            .get(&caller.id)
            .and_then(|e| e.meta.teammate.clone())
            .filter(|id| self.legacy_role_seat(id).as_deref() == Some(caller.id.as_str()))
            .and_then(|id| team.list().ok()?.into_iter().find(|t| t.id == id))
            .ok_or("only a bot offers a bot: a worker says it to its lead")?;
        let (name, job, why, by) = team.offer(&from, name, job, why)?;
        let place = from.project.clone().unwrap_or_else(|| team.home());
        self.queue.ask_owner(
            &caller.id,
            queue::OwnerAsk::Bot {
                name,
                job,
                why,
                from: by,
                place,
            },
        )?;
        Ok(Reply::Ack)
    }
    /// A goal run with no judge: the coordinator's done becomes the user's card; only its yes ends the run.
    pub(crate) fn ask_goal_end(
        &mut self,
        session: &str,
        place: &Path,
        d: &crate::ledger::goal::Direction,
    ) -> Result<String, String> {
        self.queue.ask_owner(
            session,
            queue::OwnerAsk::GoalEnd {
                place: place.to_path_buf(),
                goal: d.goal.clone(),
                at: d.at,
                started: d.started,
            },
        )
    }
    /// The place's playbook.toml as it is on disk against the rules in force: an edit made outside Settings raises (or
    /// replaces) its card; a file that says the rules in force again takes the card away.
    pub(crate) fn playbook_check(&mut self, place: &Path) -> Result<(), String> {
        let current = crate::ledger::Ledger::open(&self.home).try_place(place)?;
        let mine = |i: &queue::Decision| matches!(&i.owner, Some(queue::OwnerAsk::Playbook { place: p, .. }) if p == place);
        // The file is read once: the card shows, keeps and applies the same bytes.
        let Some(edit) = crate::playbook::edited(place, &current) else {
            if self.queue.owner_items().iter().any(&mine) {
                self.queue.answer_owner(mine)?;
            }
            return Ok(());
        };
        let (changes, full, cut, unreadable) = match &edit.next {
            Ok(next) => {
                let (line, cut) = crate::playbook::changes(&current, next);
                (
                    line,
                    crate::playbook::change_list(&current, next),
                    cut,
                    false,
                )
            }
            Err(e) => (
                crate::playbook::bounded(vec![e.clone()]),
                vec![e.clone()],
                false,
                true,
            ),
        };
        // Addressed to the user, not a session: it needs no live seat.
        self.queue.ask_owner(
            PLAYBOOK_ASKER,
            queue::OwnerAsk::Playbook {
                place: place.to_path_buf(),
                text: edit.text,
                hash: edit.hash,
                unreadable,
                changes,
                full,
                cut,
            },
        )?;
        Ok(())
    }
    /// Home view change 4: the Home lead's goal for a project's lead, as a card for the owner.
    pub(crate) fn ask_goal(
        &mut self,
        session: &str,
        place: PathBuf,
        lead: String,
        from: String,
        text: String,
    ) -> Result<String, String> {
        self.queue.ask_owner(
            session,
            queue::OwnerAsk::Goal {
                place,
                lead,
                from,
                text,
            },
        )
    }
    /// Ticket 990 slice g: who asks the ledger. The owner names a project (none: every place); a session's place is
    /// its lead's, or its own room's project when it works for no lead.
    pub(crate) fn task_caller(
        &self,
        caller: Option<&crate::grants::Caller>,
        project: Option<&Path>,
    ) -> Result<crate::ledger::Who, String> {
        let team = crate::team::Team::open(&self.home);
        let Some(caller) = caller else {
            let place = project
                .map(fs::canonicalize)
                .transpose()
                .map_err(|e| e.to_string())?;
            let lead = place.as_deref().and_then(|p| self.coordinator_key(p));
            return Ok(crate::ledger::Who {
                conversation: None,
                place,
                lead,
                decides: true,
                session: None,
                name: "user".into(),
            });
        };
        let meta = &self.entries.get(&caller.id).ok_or("unknown session")?.meta;
        let ledger = crate::ledger::Ledger::open(&self.home).snapshot()?;
        let lead = lead_origin_in(self, &caller.id, &ledger)?.map(|(key, _)| key);
        let place = match &lead {
            Some(lead) => match team.list()?.into_iter().find(|t| t.id == *lead) {
                Some(t) => Some(t.project.unwrap_or_else(|| team.home())),
                None => ledger.coordinated_by(lead),
            },
            None => self.room_project(&caller.id),
        }
        .ok_or("no place for this session")?;
        // The coordinator decides: the session the user named, else the place's lead bot's seat when none is named.
        let decides = match ledger.place(&place).coordinator {
            Some(c) => c == caller.id && self.legacy_role_seat(&c).is_some(),
            None => lead
                .as_ref()
                .is_some_and(|l| self.legacy_role_seat(l).as_deref() == Some(caller.id.as_str())),
        };
        Ok(crate::ledger::Who {
            conversation: meta.agent_session_id.clone(),
            place: Some(place),
            decides,
            lead,
            session: Some(caller.id.clone()),
            name: meta.label.clone(),
        })
    }
    /// Ticket 990: one line in the project's room about a lead's team, to the lead's live seat (the person when the
    /// lead is not running, or did it itself): the window draws the lead's list of delegated work from these, and the
    /// lead hears what it did not do itself.
    /// Look 1117 v12 S2-B: a yes on a merge card while the lead's seat was not running went to the room log only, and
    /// a resumed conversation gets no brief, so the lead never heard it. The yes is kept in the ledger: a resumed run
    /// of a lead's seat hears each yes still waiting on it, as its next prompt.
    pub(super) fn merge_yes_on_resume(&mut self, id: &str) {
        let Some(lead) = self.entries.get(id).and_then(|e| e.meta.teammate.clone()) else {
            return;
        };
        let tasks = match crate::ledger::Ledger::open(&self.home).list() {
            Ok(tasks) => tasks,
            Err(e) => {
                eprintln!("merge yes for {id} not read: {e}");
                return;
            }
        };
        for t in tasks.iter().filter(|t| crate::ledger::close::mergeable(t)) {
            if let Some(yes) = &t.merge
                && self.seat_in(&lead, &t.place).as_deref() == Some(id)
                && merge_recipient(self, Some(t), &t.place, &t.id, false)
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some(&lead)
                && let Err(e) =
                    self.prompt_as_user(id, merge_yes_line(&t.id, &t.title, &yes.revision))
            {
                eprintln!("merge yes for task {} not sent to {id}: {e}", t.id);
            }
        }
    }
    pub(crate) fn team_note(
        &mut self,
        project: &Path,
        lead: &str,
        actor: Option<&str>,
        body: String,
        note: crate::room::TeamNote,
    ) {
        let seat = self
            .seat_in(lead, project)
            .filter(|s| Some(s.as_str()) != actor);
        let to = seat.as_deref().unwrap_or(crate::room::PERSON);
        match crate::room::Log::open(&self.home, project).team(to, body, note) {
            Ok(_) => {
                if let Some(seat) = seat {
                    self.room_told(&seat);
                }
            }
            Err(e) => crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Room,
                format_args!("team note not written: {e}"),
            ),
        }
    }
    /// Ticket 990: the user spoke to a sub-bot directly (the window's prompt to a session that works for a lead):
    /// the lead learns it in one line. A prompt to the lead itself, or with no lead running, says nothing.
    pub(super) fn told(&mut self, id: &str, text: &str) {
        // Ticket 993: the user is here now, so the session is no unattended scheduled run any more.
        if self
            .entries
            .get_mut(id)
            .is_some_and(|e| e.meta.schedule.take().is_some())
            && let Err(e) = self.save()
        {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Schedules,
                format_args!("scheduled-run mark not cleared on disk yet: {e}"),
            );
        }
        let Some(entry) = self.entries.get(id) else {
            return;
        };
        let meta = &entry.meta;
        let lead = self
            .recorded_worktree(&meta.cwd)
            .and_then(|w| w.team)
            .or_else(|| self.team_lead_of(id));
        let (label, project, cwd) = (meta.label.clone(), meta.project.clone(), meta.cwd.clone());
        // After one Codex look: the line goes into the room's log and to another agent, so what the logs mask (known
        // tokens, key-like values) is masked here too, before the cut.
        let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = String::from_utf8_lossy(&crate::logs::mask(line.as_bytes())).into_owned();
        let name = if label.is_empty() {
            id[..id.len().min(6)].to_string()
        } else {
            label
        };
        // Ticket 990 slice g: the task's record takes the user's words whether a lead runs or not, so a lead's next
        // conversation reads them.
        match crate::ledger::Ledger::open(&self.home).told(id, &cwd, &name, &line, queue::now_ms())
        {
            Ok(true) => {
                if let Some(task) = crate::ledger::Ledger::open(&self.home).of_seat(id) {
                    crate::events::tasks(&task.place);
                }
            }
            Ok(false) => {}
            Err(e) => crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Tasks,
                format_args!("ledger: what the user told {name} was not recorded: {e}"),
            ),
        }
        let Some(lead) = lead else { return };
        let Some(seat) = self.legacy_role_seat(&lead).filter(|s| s != id) else {
            return;
        };
        let Some(room) = self.room_project(&seat).filter(|r| *r == project) else {
            return;
        };
        let cut: String = line.chars().take(300).collect();
        let more = if cut.len() < line.len() { "…" } else { "" };
        self.team_note(
            &room,
            &lead,
            None,
            format!("The user told {name} directly: \"{cut}{more}\""),
            crate::room::TeamNote {
                what: "told".into(),
                worktree: None,
                name: None,
                branch: None,
                merged: None,
                seat: Some(id.into()),
            },
        );
    }
    pub(crate) fn session_of(&mut self, id: &str) -> Result<Session, String> {
        let meta = self.entry(id)?.meta.clone();
        Ok(self.snapshot_session(&meta))
    }
    /// Ticket 994: an ACP seat's model and thinking level, set once its agent has listed its options.
    pub(crate) fn seat_wants(&mut self, id: &str, model: Option<String>, effort: Option<String>) {
        if let Some(acp) = self.entries.get_mut(id).and_then(|e| e.acp.as_mut()) {
            acp.want(model, effort);
        }
    }
    /// Look v9 B N-S3-6: the level a role's seat on a task opened at (`task staff`), as a teammate's seat has it. A
    /// teammate's own seat keeps the level its teammate opened it at.
    fn role_seat_level(&mut self, id: &str, level: crate::team::Level) -> Result<(), String> {
        let meta = &mut self.entry(id)?.meta;
        if meta.teammate.is_some() || meta.level == Some(level) {
            return Ok(());
        }
        meta.level = Some(level);
        self.save()
    }
    /// Ticket 990: marks a session as a teammate's seat. The session already runs, so a failed save is logged; the
    /// next save writes it.
    pub(crate) fn seat_session(
        &mut self,
        id: &str,
        teammate: &str,
        level: Option<crate::team::Level>,
    ) -> Result<Session, String> {
        self.entry(id)?.meta.teammate = Some(teammate.into());
        self.entry(id)?.meta.level = level; // ticket 992
        self.adopt_workers(id, teammate);
        if let Err(e) = self.save() {
            crate::digest::faults::record(
                &self.home,
                crate::digest::faults::Place::Sessions,
                format_args!("teammate seat not saved yet: {e}"),
            );
        }
        let meta = self.entry(id)?.meta.clone();
        Ok(self.snapshot_session(&meta))
    }
    /// `new` takes over from the named Lead `old` (team/turnover.rs) in one write, and the running sessions that `old`
    /// started follow at once. When `new` does not lead after it, it is closed again; when nobody can read who leads,
    /// nothing is.
    pub(crate) fn take_role(&mut self, place: &Path, old: &str, new: &str) -> Result<(), String> {
        // An open takeover ends first: the next one writes a list of its own.
        super::wake::follow(self);
        let ready =
            self.grants.followed.then_some(()).ok_or(
                "the fresh session did not start: the last change of the Lead is not saved yet",
            );
        let live = self.entries.values().filter(|e| e.agent_live());
        let workers = live
            .filter(|e| e.meta.parent.as_deref() == Some(old) && e.meta.id != new)
            .map(|e| e.meta.id.clone())
            .collect();
        self.grants.followed = false;
        let ledger = crate::ledger::Ledger::open(&self.home);
        let done = (ready.map_err(String::from))
            .and_then(|()| ledger.name_lead(place, Some((old, workers)), new));
        // The write can fail after the file was replaced: what the file says now counts.
        if let Err(e) = done
            && ledger.try_place(place)?.coordinator.as_deref() != Some(new)
        {
            let _ = self.close(new, true, false);
            return Err(e);
        }
        join(self, new, old);
        super::wake::follow(self);
        Ok(())
    }
    /// Ticket 990 slice g (seen in the recovery experiment with real Claude: reviewers finished and the lead's new
    /// conversation never heard it, because their wake lines went to the closed session that had started them). A
    /// teammate's new seat takes over the running sessions its earlier seats started, and the seats of its tasks:
    /// their parent is this seat from now, so wake lines, unaddressed room messages and the room's project follow.
    fn adopt_workers(&mut self, seat: &str, teammate: &str) {
        let ledger = crate::ledger::Ledger::open(&self.home)
            .list()
            .unwrap_or_default();
        let earlier = |parent: &str| {
            parent != seat
                && self
                    .entries
                    .get(parent)
                    .is_none_or(|p| !p.agent_live() && p.meta.teammate.as_deref() == Some(teammate))
        };
        let adopted: Vec<String> = self
            .entries
            .values()
            .filter(|e| e.meta.id != seat && e.agent_live())
            .filter(|e| match e.meta.parent.as_deref() {
                // Started by an earlier seat of this teammate that no longer runs.
                Some(parent) if self.entries.contains_key(parent) => earlier(parent),
                // Its starter's row is gone: it is this teammate's when it sits on one of its tasks.
                Some(_) => ledger.iter().any(|t| {
                    t.closed.is_none()
                        && t.lead.as_deref() == Some(teammate)
                        && t.seats.iter().any(|s| s.session == e.meta.id)
                }),
                None => false,
            })
            .map(|e| e.meta.id.clone())
            .collect();
        for child in adopted {
            set_parent(self, &child, seat);
        }
    }
    /// Ticket 981: a schedule's task, sent as the owner's own prompt (the schedule is the owner's).
    /// A session at a question refuses a send (a new seat may show a startup question at once: a seat's Open failed
    /// with "agent_blocked" 1 to 3 times in 16 under load, look 11-17). The prompt then waits in the session's queue
    /// and goes in once the agent takes input, as the window's held message does.
    pub(crate) fn prompt_as_user(&mut self, id: &str, text: String) -> Result<(), String> {
        match self.send("user", id, text.clone(), vec![], true) {
            Err(e)
                if matches!(
                    CoreRefusalCode::parse(&e),
                    Some(CoreRefusalCode::AgentBlocked | CoreRefusalCode::ScreenNotCurrent)
                ) =>
            {
                self.begin_send("user", id, text, vec![], true, "queued")
                    .map(|_| ())
            }
            sent => sent.map(|_| ()),
        }
    }
    /// `prompt_as_user` for words of the owner or of another agent: what the seat knew of a Mac app is from before them.
    /// Without `text` the seat has the words already.
    pub(crate) fn prompt_and_steer(
        &mut self,
        id: &str,
        text: impl Into<Option<String>>,
        why: crate::hands::steer::Steer,
    ) -> Result<(), String> {
        if let Some(text) = text.into() {
            self.prompt_as_user(id, text)?;
        }
        super::hands_steer::steered(self, id, why);
        Ok(())
    }
    /// Ticket 1034: a renamed teammate's seats (open, or resumable) take the new name as their label, which the tab,
    /// the header and the room read. A seat whose tab the user renamed no longer carries the old name and keeps its own.
    pub(crate) fn teammate_renamed(
        &mut self,
        teammate: &str,
        old: &str,
        new: &str,
    ) -> Result<(), String> {
        let mut changed = false;
        for e in self.entries.values_mut() {
            if e.meta.teammate.as_deref() == Some(teammate)
                && e.meta.state != SessionState::Closed
                && e.meta.label == old
            {
                e.meta.label = new.to_string();
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }
    /// Look 1117 v11 (C NC3): a removed teammate leaves nothing running as it. Its seat closes as Close session does
    /// (a running one is stopped, then its Closed row goes, so no tab or Resume is left), and its schedules switch off:
    /// they stay listed, and one switched on again after a teammate of the same name was added runs as that teammate
    /// (`schedule::teammate_of`).
    /// Codex look of wave 18 (NOTE): what could not be stopped is returned, so the owner is told instead of a success.
    /// Look 1117 v13 Home S3-1: the room keeps each closed seat's `name`, as its row goes while its lines stay.
    pub(crate) fn teammate_removed(&mut self, teammate: &str, name: &str) -> Result<(), String> {
        let mut left: Vec<String> = vec![];
        self.retire_face_offers(teammate);
        if let Err(e) = crate::hands::authority::forget_bot(&self.home, teammate) {
            left.push(format!(
                "its Mac apps could not be taken back ({e}); do that in Settings"
            ));
        }
        let seats: Vec<String> = self
            .entries
            .values()
            .filter(|e| {
                e.meta.teammate.as_deref() == Some(teammate) && e.meta.state != SessionState::Closed
            })
            .map(|e| e.meta.id.clone())
            .collect();
        for id in seats {
            if let Some(room) = self.room_project(&id)
                && let Err(e) = crate::room::Log::open(&self.home, &room).name_seat(&id, name)
            {
                eprintln!("teammate {teammate} removed: the room keeps no name for seat {id}: {e}");
            }
            let running = self.entries[&id].meta.state == SessionState::Running;
            let closed = self.close(&id, true, false).and_then(|r| {
                if running && self.entries.contains_key(&id) {
                    self.close(&id, true, false)
                } else {
                    Ok(r)
                }
            });
            if let Err(e) = closed {
                eprintln!("teammate {teammate} removed: seat {id} not closed: {e}");
                left.push(format!(
                    "its seat could not be stopped ({e}); stop it from its row"
                ));
            }
        }
        let listed = self.schedules.list().unwrap_or_else(|e| {
            left.push(format!(
                "its schedules could not be read ({e}); switch them off in Schedules"
            ));
            vec![]
        });
        let on: Vec<String> = listed
            .into_iter()
            .filter(|e| e.run.teammate.as_deref() == Some(teammate) && !e.paused)
            .map(|e| e.id)
            .collect();
        for id in &on {
            match self.schedules.pause(
                id,
                true,
                crate::queue::now_ms(),
                &crate::usage::local_offset,
            ) {
                Ok(()) => self.drop_failed_card(id),
                Err(e) => {
                    eprintln!("teammate {teammate} removed: schedule {id} not switched off: {e}");
                    left.push(format!(
                        "a schedule could not be switched off ({e}); switch it off in Schedules"
                    ));
                }
            }
        }
        if !on.is_empty() {
            self.schedules_changed();
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("The teammate is removed, but {}.", left.join("; ")))
        }
    }
}

/// Whether raw terminal bytes carry a Shift+Tab escape sequence (CSI `Z` / BackTab, Kitty keyboard protocol
/// `CSI 9;<mod>u`, or xterm `modifyOtherKeys` `CSI 27;<mod>;9~`), in either 7-bit (`ESC [`) or 8-bit (`U+009B`) CSI.
pub(super) fn has_shift_tab_seq(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let start = if matches!(bytes.get(i..i + 2), Some([0x1b, b'['] | [0xc2, 0x9b])) {
            i + 2
        } else {
            i += 1;
            continue;
        };
        let mut p = start;
        while p < bytes.len() && (0x30..=0x3f).contains(&bytes[p]) {
            p += 1;
        }
        let params = &text[start..p];
        let mut q = p;
        while q < bytes.len() && (0x20..=0x2f).contains(&bytes[q]) {
            q += 1;
        }
        let Some(&fin) = bytes.get(q) else {
            break;
        };
        if (0x40..=0x7e).contains(&fin) {
            if fin == b'Z' {
                return true;
            }
            if fin == b'u'
                && params.contains(';')
                && params.split(';').next().and_then(|k| k.split(':').next()) == Some("9")
            {
                return true;
            }
            if fin == b'~' {
                let mut parts = params.split(';');
                if parts.next() == Some("27")
                    && parts.next().is_some()
                    && parts.next() == Some("9")
                    && parts.next().is_none()
                {
                    return true;
                }
            }
            i = q + 1;
        } else {
            i = start;
        }
    }
    false
}

#[test]
fn merge_policy_retires_only_fallback_cards() {
    let home = std::env::temp_dir().join(crate::store::new_id().unwrap());
    std::fs::create_dir_all(&home).unwrap();
    let mut sessions = Sessions::open(&home).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    let mut kept = Vec::new();
    for reason in [
        None,
        Some("reviewed"),
        Some("proved"),
        Some("manual"),
        Some("no_judge"),
        Some("host_gone"),
        Some("proved_no_judge"),
        Some("proved_host_gone"),
    ] {
        let (task, _) = ledger
            .make(
                &home,
                Some("lead"),
                reason.unwrap_or("legacy"),
                &[],
                false,
                1,
            )
            .unwrap();
        let id = sessions
            .ask_merge("lead", &task, "abcdef0123", reason)
            .unwrap();
        sessions.retire_reasoned_merge_card(&task).unwrap();
        if sessions.queue.owner_decision(&id).is_some() {
            kept.push(reason);
        }
    }
    std::fs::remove_dir_all(home).unwrap();
    assert_eq!(
        kept,
        [None, Some("reviewed"), Some("proved"), Some("manual")]
    );
}

// Queue cancellation at shutdown or session exit can bypass finish_send.
pub(super) fn reconcile_briefs(sessions: &Sessions) {
    use crate::ledger::{Ledger, round};
    let ledger = Ledger::open(&sessions.home);
    let Ok(tasks) = ledger.list() else { return };
    for task in tasks
        .iter()
        .filter(|t| t.closed.is_none() && round::pending(t))
    {
        let Some(seat) = round::latest(task) else {
            continue;
        };
        let Some(d) = seat.brief_delivery.as_ref() else {
            continue;
        };
        let id = &seat.session;
        let send = d.send.as_deref().unwrap_or_default();
        if !sessions.seat_now(id).live
            || sessions.entries.get(id).is_some_and(|e| {
                e.meta
                    .send_log
                    .iter()
                    .any(|r| r.id == send && matches!(r.status.as_str(), "failed" | "canceled"))
            })
        {
            round::failed(&ledger, id, send);
        }
    }
}

/// The card of the question `ask` on `task`, and the session it stands under.
fn question_card(
    sessions: &Sessions,
    session: &str,
    task: &crate::ledger::Task,
    ask: &crate::ledger::Ask,
) -> (String, queue::OwnerAsk) {
    let source = super::memory::question_source(sessions, &ask.by);
    // `policy::identity` is no session id, and the queue refuses a card under it. `by` keeps it.
    let session = match session.starts_with("policy:") {
        true => CORE,
        false => session,
    };
    let card = queue::OwnerAsk::ItemAsk {
        source: Some(source.unwrap_or(crate::team::Source::Conversation)),
        task: task.id.clone(),
        title: task.title.clone(),
        place: task.place.clone(),
        ask_id: ask.id.clone(),
        text: ask.text.clone(),
        options: ask.options.clone(),
        by: ask.by.clone(),
    };
    (session.into(), card)
}

/// A question can stand on its task without a card: an earlier version stored it so, or the core stopped between the
/// two writes. `answered`: the questions that have an answer, also where the task did not take it yet.
pub(super) fn show_stored_questions(sessions: &mut Sessions, answered: &[(String, String)]) {
    let ledger = crate::ledger::Ledger::open(&sessions.home);
    let mut cards = vec![];
    for task in ledger.list().unwrap_or_default() {
        let has_answer = |id: &str| answered.iter().any(|(t, a)| *t == task.id && a == id);
        if let Some(ask) = &task.ask
            && task.closed.is_none()
            && sessions.queue.card_of_ask(&task.id, &ask.id).is_none()
            && !has_answer(&ask.id)
        {
            cards.push(question_card(sessions, &ask.by, &task, ask));
        }
    }
    if let Err(e) = sessions.queue.ask_owners(cards) {
        eprintln!("stored questions have no card: {e}");
    }
}

/// A message of a session, checked and complete before it goes to its seat: off the registry lock.
pub(crate) fn first_message(
    home: &Path,
    asker: crate::plugins::Asker,
    sender: &str,
    request: &mut Request,
) -> Result<Option<StopPoint>, String> {
    crate::plugins::check_request(home, asker, sender, request, false)?;
    let Request::Session(SessionReq::AgentPrompt { id, text }) = request else {
        return Ok(None);
    };
    let task = crate::ledger::Ledger::open(home).of_seat(id);
    let seat = task.as_ref().and_then(|t| {
        let seat = t.seats.iter().find(|s| s.session == *id && !s.briefed)?;
        Some((t, seat, crate::ledger::resume::of(home, t, seat)?))
    });
    let Some((task, seat, block)) = seat else {
        return Ok(None);
    };
    let head = Sessions::seat_head(home, task, seat).len() + 1;
    let room = crate::ledger::review::brief_room(home, &seat.role).saturating_sub(head);
    // A brief is never cut: its end can hold the most important rule.
    let fits = |b: &&String| b.len() + 1 + text.len() <= room;
    let Some(text) = [&block.full, &block.short].into_iter().find(fits) else {
        return Err(format!(
            "this first message is too long: {} bytes. Beside the role, the task and the place where the last worker \
             stopped, there is room for {} bytes. Shorten it or put a part into a file.",
            text.len(),
            room.saturating_sub(block.short.len() + 1)
        ));
    };
    Ok(Some(StopPoint {
        task: task.id.clone(),
        folder: seat.worktree.clone(),
        text: text.clone(),
    }))
}

pub(super) fn agent_prompt(
    sessions: &mut Sessions,
    caller_id: &str,
    id: &str,
    text: String,
    stop_point: Option<StopPoint>,
) -> Response {
    // Ticket 990 slice h.
    let Some(first) = sessions.with_notes(id, &text, stop_point.as_ref()) else {
        return sessions.send(caller_id, id, text, vec![], true);
    };
    // A refused message did not arrive: the next one is the first again.
    let reply = sessions.send(caller_id, id, first, vec![], true)?;
    if let Err(e) = crate::ledger::Ledger::open(&sessions.home).briefed(id) {
        eprintln!("ledger: seat not marked as briefed: {e}");
    }
    Ok(reply)
}

pub(crate) fn review_line(
    sessions: &mut Sessions,
    id: &str,
    text: String,
) -> Result<Option<crate::delivery::Send>, crate::liveness::CoreLineErr> {
    sessions.line_allowed(id, Some(""))?;
    sessions.send_core_line(id, text)
}

impl crate::ledger::NextHost for Sessions {
    fn next_facts(
        &self,
        id: &str,
        ask_project: Option<&Path>,
    ) -> Result<crate::ledger::NextFacts, String> {
        let entry = self
            .entries
            .get(id)
            .ok_or("task next requires a live local builder session")?;
        let meta = &entry.meta;
        if !entry.agent_live() || self.is_remote_session(id) {
            return Err("task next requires a live local builder session".into());
        }
        if meta.kind == AgentKind::Shell
            || meta.teammate.is_some()
            || meta
                .skill_seat
                .as_ref()
                .is_some_and(|seat| seat.hat.is_some())
            || self.not_the_coordinator(id).is_err()
            || self.is_core_review_seat(id)?
            || meta.read_only
            || self.launched_read_only(id)
            || meta.home_lock
            || crate::home_lock::in_home(&self.home, &meta.cwd)
            || crate::home_lock::in_home(&self.home, &meta.project)
            || super::start::lineage_vaulted(self, id)
        {
            return Err("this session cannot take project writer tasks".into());
        }
        let place = fs::canonicalize(&meta.project).unwrap_or_else(|_| meta.project.clone());
        if let Some(p) = ask_project {
            let asked = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            if asked != place {
                return Err("session belongs to a different project".into());
            }
        }
        let cwd = fs::canonicalize(&meta.cwd).unwrap_or_else(|_| meta.cwd.clone());
        let label = if meta.label.is_empty() {
            id.to_string()
        } else {
            meta.label.clone()
        };
        let acp_live: std::collections::BTreeSet<&str> = self
            .close_hold
            .acp_loading
            .iter()
            .filter(|(next, _)| self.entries.get(*next).is_some_and(Entry::agent_live))
            .flat_map(|(_, prior)| prior.iter().map(String::as_str))
            .collect();
        let mut known_ended = std::collections::BTreeSet::new();
        for (sid, e) in &self.entries {
            if !e.agent_live() && !acp_live.contains(sid.as_str()) {
                known_ended.insert(sid.clone());
            }
        }
        for row in self.remote.cache.values().flatten() {
            let live = row.state == SessionState::Running && !row.agent_ended;
            if !self.entries.contains_key(&row.id) && !live && !acp_live.contains(row.id.as_str()) {
                known_ended.insert(row.id.clone());
            }
        }
        let managed_wt = self
            .recorded_worktree(&cwd)
            .is_some_and(|w| w.project == place && !w.missing);
        Ok(crate::ledger::NextFacts {
            place,
            cwd,
            label,
            kind: meta.kind,
            bot: self.seat_bot(id),
            account: meta.account.clone(),
            config_dir: meta.config_dir.clone(),
            acp_agent: meta.acp_agent.clone(),
            features: self.settings.features.clone(),
            managed_wt,
            seat_keys: self.live_writer_keys(&[id.to_string()]),
            known_ended,
        })
    }

    fn refresh_for_next(&mut self) -> Result<(), String> {
        self.refresh()?;
        self.observe()
    }

    fn queue_take_notice(&mut self, seat: String) {
        self.room.due.insert(seat);
    }

    fn take_source(&self, id: &str) -> Option<crate::team::Source> {
        super::memory::passes_on(self, id)
    }

    fn install_skills(
        &mut self,
        id: &str,
        skills: Option<crate::library::role_skills::RoleSeat>,
    ) -> Result<(), String> {
        let entry = self.entries.get_mut(id).ok_or("session not found")?;
        if entry.meta.role_skills != skills {
            entry.meta.role_skills = skills;
            self.unsaved
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.save()
    }

    fn admit_builder(
        &self,
        id: &str,
        task: &crate::ledger::Task,
        rule: &crate::ledger::Place,
        role: &crate::roles::Role,
        pin: bool,
        rows: &[crate::usage::Row],
    ) -> Result<(), String> {
        super::launch_plan::admit_existing(self, id, task, rule, role, pin, rows)
    }

    fn check_next_authority(
        &self,
        all: &[crate::ledger::Task],
        place: &Path,
        rule: &crate::ledger::Place,
        giver: Option<&str>,
        builder: &str,
    ) -> Result<(), String> {
        super::handoff::check_next_authority(self, all, place, rule, giver, builder)
    }
}

#[cfg(test)]
pub(crate) fn test_set_mode(sessions: &mut Sessions, id: &str, mode: Option<PermissionChoice>) {
    if let Some(e) = sessions.entries.get_mut(id) {
        e.observer.mode = mode;
    }
}

#[cfg(test)]
pub(crate) fn test_set_user_mode(
    sessions: &mut Sessions,
    id: &str,
    mode: Option<PermissionChoice>,
) {
    if let Some(e) = sessions.entries.get_mut(id) {
        e.delivery.user_mode = mode;
    }
}
