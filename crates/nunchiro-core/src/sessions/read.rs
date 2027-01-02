//! Read-only views: a session's output and transcript plans, the pushed snapshot, and facts tickers ask.
use super::*;
mod leads;
impl Sessions {
    /// CHAT-USAGE: copy only transcript identity; no file I/O or send-path access under the registry lock.
    pub(crate) fn context_target(&self, id: &str) -> Option<crate::session_context::Target> {
        let meta = &self.entries.get(id)?.meta;
        if meta.machine.is_some()
            || !matches!(
                meta.kind,
                AgentKind::Claude | AgentKind::Codex | AgentKind::Acp
            )
        {
            return None;
        }
        let agent_session_id = if meta.kind == AgentKind::Acp {
            meta.agent_session_id.clone().unwrap_or_default()
        } else {
            meta.agent_session_id.clone()?
        };
        Some(crate::session_context::Target {
            kind: meta.kind,
            agent_session_id,
            config_dir: meta.config_dir.clone(),
            codex_home: meta.codex_home.clone(),
            cwd: meta.cwd.clone(),
            transcript: self.entries.get(id)?.observer.transcript.clone(),
            model: meta.model.clone(),
            effort: meta.effort.clone(),
        })
    }
    // v1b-02: capture under the registry lock; execute after releasing it.
    pub(crate) fn chat_plan(
        &mut self,
        id: &str,
        before: Option<u64>,
        after: Option<u64>,
    ) -> Result<crate::chat::ReadPlan, String> {
        let entry = self.entry(id)?;
        let meta = entry.meta.clone();
        let path = entry.observer.transcript.clone();
        self.chat.plan_source(&meta, path, before, after)
    }
    pub(crate) fn chat_stop_plan(
        &mut self,
        id: &str,
        payload: &serde_json::Value,
    ) -> Result<Option<crate::chat::StopPlan>, String> {
        if payload["agent_id"].as_str().is_some_and(|s| !s.is_empty()) {
            return Ok(None);
        }
        let Some(text) = payload["last_assistant_message"].as_str() else {
            return Ok(None);
        };
        let turn = crate::chat::stop_turn(payload, self.queue.attention(id).completion_seq);
        let meta = self.entry(id)?.meta.clone();
        self.chat.stop_plan(&meta, turn, text.into()).map(Some)
    }
    // v1b-11
    /// For a diff request: the session's folder and start commit, so the caller can drop the lock
    /// before `diff::run` (all `git` work). `None` for any other request.
    pub(crate) fn diff_root(
        &self,
        request: &Request,
    ) -> Option<Result<(PathBuf, Option<crate::diff::Base>), String>> {
        let (Request::Chat(crate::api::ChatReq::DiffList { session, .. })
        | Request::Chat(crate::api::ChatReq::DiffFile { session, .. })) = request
        else {
            return None;
        };
        Some(
            self.entries
                .get(session)
                .map(|e| (e.meta.cwd.clone(), e.meta.start_commit.clone()))
                .ok_or_else(|| "session not found".into()),
        )
    }
    /// The folder a session runs in, for the Diff panel's Push (`git_write`), which runs after the lock is released.
    pub(crate) fn session_folder(&self, id: &str) -> Result<PathBuf, String> {
        self.entries
            .get(id)
            .map(|e| e.meta.cwd.clone())
            .ok_or_else(|| "session not found".into())
    }
    /// A session's record, for the form's Write with AI (`text_gen`), which runs after the lock is released.
    pub(crate) fn session_meta(&self, id: &str) -> Result<crate::api::Session, String> {
        self.entries
            .get(id)
            .map(|e| e.meta.clone())
            .ok_or_else(|| "session not found".into())
    }
    /// A session's folder and the terminal output it keeps, for the auto-link of a PR its agent printed.
    pub(crate) fn output_tail(&self, id: &str) -> Option<(PathBuf, Vec<u8>)> {
        let entry = self.entries.get(id)?;
        match read_replay(&self.home, entry, 0) {
            Ok(crate::api::Reply::Output { data, .. }) => Some((entry.meta.cwd.clone(), data)),
            _ => None,
        }
    }
    /// Runs file, diff, image-upload, and owner portrait requests off the registry lock.
    /// Returns `Ok(response)` if handled, or `Err((sessions, request))` to continue under lock.
    #[allow(clippy::result_large_err)] // Ownership handback of stack-resident Request, not an error path.
    pub(crate) fn run_off_lock_io<'a>(
        sessions: std::sync::MutexGuard<'a, Self>,
        home: &Path,
        request: Request,
    ) -> Result<Response, (std::sync::MutexGuard<'a, Self>, Request)> {
        if let Request::FileRead { root, path } = &request
            && let Some(task_id) = root.strip_prefix("task:")
        {
            let roots = sessions.project_roots();
            let (task_id, link_path) = (task_id.to_owned(), path.clone());
            drop(sessions);
            return Ok(read_task_image(home, &roots, &task_id, &link_path));
        }
        if let Some(root) = sessions.file_root(&request) {
            drop(sessions);
            return Ok(root.and_then(|r| crate::files::run(r, request)));
        }
        if let Some(root) = sessions.diff_root(&request) {
            drop(sessions);
            return Ok(root.and_then(|(dir, base)| crate::diff::run(dir, base, request)));
        }
        if let Some(img_home) = sessions.image_home(&request) {
            drop(sessions);
            return Ok(img_home.and_then(|h| crate::images::run(&h, request)));
        }
        if crate::sessions::face::is_owner_face_op(&request) {
            drop(sessions);
            return Ok(crate::team::face::handle_request(home, request));
        }
        if crate::sessions::library::is_model_scout(&request) {
            drop(sessions);
            return Ok(crate::sessions::library::run_model_scout_off_lock(
                home, request,
            ));
        }
        if matches!(
            request,
            Request::Machine(crate::api::MachineReq::MachineList)
        ) {
            let meta_file = crate::machines::meta::load_or_default(home);
            let snap = crate::machines::list_cached_snapshot(&sessions, &meta_file, None);
            drop(sessions);
            return Ok(snap.map(crate::machines::finish_list_cached));
        }
        Err((sessions, request))
    }

    // v1b-05: the data home for an upload to a known session; the write runs after the lock is released.
    pub(crate) fn image_home(
        &self,
        request: &Request,
    ) -> Option<Result<std::path::PathBuf, String>> {
        let Request::Chat(crate::api::ChatReq::ImagePut { session, .. }) = request else {
            return None;
        };
        Some(if self.entries.contains_key(session) {
            Ok(self.home.clone())
        } else {
            Err("session not found".into())
        })
    }
    // v1b-08
    /// For a files request: its root, resolved here so the caller can drop the registry lock and run
    /// `files::run` (all file and `git` work) outside it. A session id names its folder or worktree;
    /// `data` names Nunchiro's data folder. `None` for any other request.
    pub(crate) fn file_root(&self, request: &Request) -> Option<Result<files::Root, String>> {
        let (Request::FilesList { root, .. }
        | Request::FileRead { root, .. }
        | Request::FileWrite { root, .. }
        | Request::FilesSearch { root, .. }) = request
        else {
            return None;
        };
        Some(if root == "data" {
            Ok(files::Root::Data(self.home.clone()))
        } else {
            self.entries
                .get(root)
                .map(|e| files::Root::Folder(e.meta.cwd.clone()))
                .ok_or_else(|| "session not found".into())
        })
    }
    pub(crate) fn transcript_read(
        &mut self,
        id: &str,
        lines: usize,
    ) -> Result<crate::delivery::TranscriptRead, String> {
        if lines == 0 || lines > 10000 {
            return Err("lines must be 1..10000".into());
        }
        let entry = self.entry(id)?;
        Ok(crate::delivery::TranscriptRead {
            session: entry.meta.clone(),
            path: entry.observer.transcript.clone(),
            lines,
        })
    }
    pub(crate) fn transcript_read_current(&self, plan: &crate::delivery::TranscriptRead) -> bool {
        self.entries.get(&plan.session.id).is_some_and(|entry| {
            entry.meta.project == plan.session.project
                && entry.meta.cwd == plan.session.cwd
                && entry.meta.agent_session_id == plan.session.agent_session_id
                && entry.observer.transcript == plan.path
        })
    }
    pub(super) fn agent_read(&mut self, id: &str, source: &str, lines: usize) -> Response {
        if lines == 0 || lines > 10000 {
            return Err("lines must be 1..10000".into());
        }
        // An ACP seat has no terminal and no transcript file: both sources read its chat, which goes when the agent ends.
        if let Some(entry) = self
            .entries
            .get(id)
            .filter(|e| e.meta.kind == AgentKind::Acp)
        {
            let screen = match source {
                "screen" => true,
                "transcript" => false,
                _ => return Err("unknown read source".into()),
            };
            let acp = entry
                .acp
                .as_ref()
                .ok_or("ACP chat is not kept after the agent ended")?;
            return Ok(Reply::Text {
                text: acp.read_tail(lines, screen),
            });
        }
        let text = match source {
            "screen" => self.entry(id)?.observer.screen.text(),
            "transcript" => return Err("transcript read requires off-lock preparation".into()),
            _ => return Err("unknown read source".into()),
        };
        let rows: Vec<_> = text.trim_end().lines().collect();
        Ok(Reply::Text {
            text: rows[rows.len().saturating_sub(lines)..].join("\n"),
        })
    }
    /// Q10: a row of this core (a pushed remote row of the same id never takes its place).
    pub(crate) fn is_local(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }
    /// An ACP seat: its chat is in the core, so `agent read` never plans a transcript file read for it.
    pub(crate) fn is_acp(&self, id: &str) -> bool {
        self.entries
            .get(id)
            .is_some_and(|e| e.meta.kind == AgentKind::Acp)
    }
    pub(super) fn entry(&mut self, id: &str) -> Result<&mut Entry, String> {
        self.entries
            .get_mut(id)
            .ok_or_else(|| "session not found".into())
    }
    pub(super) fn live(&mut self, id: &str) -> Result<&mut Pty, String> {
        self.entry(id)?
            .pty
            .as_mut()
            .ok_or_else(|| "session is not running".into())
    }
    /// Window terminal stream: replay bytes only, without the refresh and screen observation that
    /// `handle` runs (the core tick already does both every 50 ms).
    pub(crate) fn output(&self, id: &str, after: u64) -> Response {
        read_replay(
            &self.home,
            self.entries.get(id).ok_or("session not found")?,
            after,
        )
    }
    /// v1a-27: lets a window loop see new output for `id` without taking the registry.
    pub(crate) fn tail(&self, id: &str) -> Option<crate::pty::Tail> {
        let entry = self.entries.get(id)?;
        match &entry.pty {
            Some(pty) => Some(pty.tail()),
            None => entry.saved.get()?.as_ref().map(|s| s.tail()), // v1a-40
        }
    }
    /// V2-CF5: whether any session is working right now, read-only. `attention.working` is set by the queue's hook
    /// and transcript paths; this only filters it, exactly as `snapshot_session` reports it.
    pub fn any_working(&self) -> bool {
        self.entries
            .keys()
            .any(|id| self.queue.attention(id).working)
    }
    /// V2-CF5: what the keep-awake ticker needs: the setting and whether any session works.
    pub(crate) fn keep_awake_view(&self) -> (bool, bool) {
        (self.settings.keep_awake, self.any_working())
    }
    /// V2-8a: what the auto-clean pass needs: the setting, the worktree root and the folders sessions run in.
    pub(crate) fn auto_clean_view(&self) -> (bool, PathBuf, Vec<PathBuf>) {
        (
            self.settings.auto_clean_worktrees,
            self.worktree_root(),
            self.entries
                .values()
                .filter(|e| e.meta.state == SessionState::Running)
                .map(|e| e.meta.cwd.clone())
                .collect(),
        )
    }
    /// Ticket 335: while `git.auto_pull` is on, the project checkouts and where sessions are running now.
    pub(crate) fn auto_pull_view(
        &self,
    ) -> Option<(std::collections::BTreeSet<String>, Vec<PathBuf>)> {
        self.settings.feature::<bool>("git.auto_pull")?.then(|| {
            let running = self
                .entries
                .values()
                .filter(|e| e.meta.state == SessionState::Running)
                .map(|e| e.meta.cwd.clone())
                .collect();
            (self.project_roots(), running)
        })
    }
    /// v25f: the root of records made before a record kept its own (the auto-clean pass and a plan start from it).
    pub(super) fn worktree_root(&self) -> PathBuf {
        self.settings.legacy_worktree_root(&self.home)
    }
    /// Ticket 259: whether a running session matches `f` (the setup and cleanup tabs).
    pub(crate) fn tab_running(&self, f: impl Fn(&Session) -> bool) -> bool {
        self.entries
            .values()
            .any(|e| e.meta.state == SessionState::Running && f(&e.meta))
    }
    /// What each live agent runs with now, for the history of its task. Claude Code and Codex name the exact model in
    /// their transcript, so before the first answer nothing is said about them.
    pub(crate) fn runs(&self) -> Vec<(String, serde_json::Value)> {
        let live = self.entries.values().filter(|e| e.agent_live());
        let run = |e: &super::Entry| {
            let (meta, ran) = (&e.meta, e.observer.ran.clone());
            let exact = matches!(meta.kind, AgentKind::Claude | AgentKind::Codex);
            let asked = || Some((meta.model.clone().filter(|_| !exact)?, None));
            let (model, effort) = ran.or_else(asked)?;
            let run = serde_json::json!({
                "session": meta.id,
                "model": model,
                "effort": effort.or_else(|| meta.effort.clone()),
                "permission": super::start::own_mode_of(meta),
            });
            Some((meta.id.clone(), run))
        };
        live.filter_map(run).collect()
    }
    pub(crate) fn home(&self) -> &Path {
        &self.home
    }
    /// The extra arguments session `id` was launched with (`None` when not known: restored from disk or a resume), for a
    /// start that replaces it with no wider arguments (a coordinator's turnover).
    /// An internal session's replacement asks for no MCP server again (`NO_MCP_ARG`).
    pub(crate) fn launch_args(&self, id: &str) -> Option<Vec<String>> {
        let e = self.entries.get(id)?;
        let mut args = e.args.clone()?;
        if e.meta.no_mcp {
            args.push(crate::api::NO_MCP_ARG.into());
        }
        Some(args)
    }
    /// True when `life.reach` is explicitly set to `"on"` in settings features.
    pub(crate) fn reach_enabled(&self) -> bool {
        crate::caps::reach_enabled(&self.settings.features)
    }
    /// The Home seat mode in Settings, as the owner set it (the most a seat of it may get).
    pub(crate) fn home_mode(&self) -> crate::home_lock::Mode {
        crate::home_lock::mode(self.settings.features.get(crate::home_lock::MODE_KEY))
    }
    /// True once the owner's Stop or an exit ran: nothing starts after it.
    pub(crate) fn stopped(&self) -> bool {
        self.left || self.halted
    }
    /// Home view change 1: what the digest reads of the registry, per project (a worktree session's is its main
    /// checkout): its working seats, its pending decisions as the tree and Decisions count them (its sessions' asks
    /// and the owner cards about it) and its newest activity (ms, with the session's name). With the registered projects.
    pub(crate) fn digest_facts(&self) -> (Vec<PathBuf>, BTreeMap<PathBuf, DigestFacts>) {
        let mut by: BTreeMap<PathBuf, DigestFacts> = BTreeMap::new();
        // Use the card's own project, including Design questions. Receipts take no answer.
        for i in self.queue.owner_items() {
            let Some(place) = i
                .owner
                .as_ref()
                .filter(|ask| !queue::receipt::is_receipt_ask(ask))
                .and_then(queue::view::owner_place)
            else {
                continue;
            };
            by.entry(place)
                .or_default()
                .pending
                .push((i.id, i.observed_at, i.session_id));
        }
        for e in self.entries.values() {
            if e.meta.state == SessionState::Closed || e.meta.machine.is_some() {
                continue;
            }
            let f = by.entry(e.meta.project.clone()).or_default();
            let live = e.agent_live();
            let attention = self.queue.attention(&e.meta.id);
            let asks = f.pending.len();
            // Look 11-17 v4f N-B: only a live session's asks, as the snapshot's `pending` (Decisions, the tree) counts
            // them; an ended one's items stay on disk as resume evidence only and answer nothing.
            for i in self.queue.items_of(&e.meta.id).into_iter().filter(|_| live) {
                if !matches!(
                    i.kind,
                    queue::Kind::Stale | queue::Kind::Background | queue::Kind::Owner
                ) {
                    f.pending.push((i.id, i.observed_at, e.meta.id.clone()));
                }
            }
            // As the tree reads a session: one that waits for the user is not working (look 1117 v3 N2: a row said
            // "1 working" while its only session sat at a permission card).
            if crate::ledger::working_now(live, &attention, f.pending.len() - asks) {
                f.working += 1;
            }
            if attention.last_activity > f.last.0 {
                f.last = (attention.last_activity, e.meta.label.clone());
            }
            // Look 11-17 v5 item 4: a seat whose session failed, unless another of its sessions runs.
            if let Some(mate) = &e.meta.teammate {
                if live {
                    f.seats_live.insert(mate.clone());
                } else if e.meta.state == SessionState::Failed {
                    f.seats_failed.insert(mate.clone());
                }
            }
        }
        for (place, id) in crate::ledger::Ledger::open(&self.home).coordinator_map() {
            if self.seat_now(&id).live {
                by.entry(place).or_default().coordinator = Some(id);
            }
        }
        let roots = self
            .project_roots()
            .into_iter()
            .map(PathBuf::from)
            .collect();
        (roots, by)
    }
    /// V2.5-17: the snapshot of the state `tick` keeps current, without another refresh and observe pass; each open
    /// window reads one every 100 ms.
    /// Ticket 991: the sessions in the order they were started (the queue's registration time, then the id, which was
    /// the whole order before: random). A window that first sees several sessions together opens their tabs in this
    /// order; it used the pid, which is not the start order once the system's pids wrap around.
    pub(super) fn started_order(&self) -> impl Iterator<Item = &Entry> {
        let mut entries: Vec<&Entry> = self.entries.values().collect();
        entries.sort_by_key(|e| self.queue.registered(&e.meta.id));
        entries.into_iter()
    }
    /// The owner items, each with what its asking session read from outside. A session that has left keeps its written
    /// marks; a card of the core's own or the owner's (`core`, `owner`: no session, so no mark) has none.
    fn owner_items_read(&self) -> Vec<queue::Decision> {
        let mut items = self.queue.owner_items();
        let mut read = std::collections::BTreeMap::new(); // once per session
        for i in &mut items {
            i.after_reading = *read.entry(i.session_id.clone()).or_insert_with(|| {
                match self.entries.contains_key(&i.session_id) {
                    true => self.read_outside(&i.session_id),
                    false => crate::team::outside(&self.home, std::slice::from_ref(&i.session_id)),
                }
            });
            // The card outlives what its chat reads next, so the box is worked out again at every look.
            if let Some(queue::OwnerAsk::Lease { hands: Some(t), .. }) = &mut i.owner {
                t.wants_read = t.wants_read && super::memory::hands_may_read(self, &i.session_id);
            }
            // So are the lessons that wait: one that was kept or dropped since then is not on it.
            // ponytail: reads notes.json at each look while a merge card is open; keep it by mtime if that shows.
            if let Some(queue::OwnerAsk::Merge { task, learned, .. }) = &mut i.owner {
                learned.extend(crate::ledger::lessons::for_card(&self.home, task));
            }
        }
        items
    }
    /// The snapshot as device `dev` may read it: its `asks` and legacy owner items are built for that device here, so no
    /// caller gets the Mac's projection without saying it is the Mac.
    pub(crate) fn snapshot(&self, dev: &queue::view::Device) -> Response {
        if self.left {
            return Err("core is stopping".into());
        }
        let has_live_mode_session = self.entries.values().any(|e| {
            matches!(e.meta.kind, AgentKind::Claude | AgentKind::Acp)
                && e.meta.state == SessionState::Running
                && !(e.agent_ended && e.card_due.is_none())
        });
        let has_live_acp = self.entries.values().any(|e| {
            e.meta.kind == AgentKind::Acp
                && e.meta.state == SessionState::Running
                && !(e.agent_ended && e.card_due.is_none())
        });
        let allow_full = has_live_mode_session
            .then(|| super::settings::allow_full_access(&self.settings, &self.home));
        let ledger = has_live_acp.then(|| crate::ledger::Ledger::open(&self.home).load_snapshot());
        let mut sessions: Vec<Session> = self
            .started_order()
            .map(|e| self.snapshot_session_with(&e.meta, allow_full, ledger.as_ref()))
            .collect();
        leads::mark(&self.home, &mut sessions);
        let local_subagents: BTreeMap<String, u32> = self
            .entries
            .iter()
            .filter_map(|(id, e)| {
                let count = match e.acp.as_ref() {
                    Some(acp) => crate::queue::child_counts::running_subagents(acp.kids()),
                    None => self.queue.running_subagents(id),
                };
                (count > 0).then(|| (id.clone(), count))
            })
            .collect();
        crate::queue::child_counts::populate(
            &mut sessions,
            &crate::machines::meta::local_label(),
            &local_subagents,
            &BTreeMap::new(),
        );
        let owner_decisions = self.owner_items_read(); // v1a-23
        let mut asks = queue::view::all(&sessions, &owner_decisions, dev);
        if dev.mac {
            asks.extend(task_answers::views(self));
        }
        let owner_decisions = queue::view::legacy_for(owner_decisions, dev);
        Ok(Reply::Snapshot {
            sessions,
            keep_awake_held: crate::keep_awake::held(), // V2-CF5
            board_decisions: crate::board::decisions(&self.home), // v1b-18
            owner_decisions,
            asks,
            // v2-5b; ticket 1100: else the canary's card
            problem: crate::problems::set_aside(&self.home)
                .or_else(|| crate::agent_canary::problem(&self.home)),
        })
    }
}

/// Builds a `Reply::Snapshot` for local owner `List` and `AgentList` requests, omitting
/// post-`v0.1.0` `OwnerAsk` variants from `owner_decisions` so an older `v0.1.0` CLI
/// (`update install`, `session list`, `agent list`) can decode the typed reply during an in-app
/// upgrade even when an open window or prior rollback already persisted newer owner cards.
/// `Request::Session(SessionReq::Snapshot)` (`nunchiro snapshot --json`) and `Sessions::snapshot` (the web UI WebSocket)
/// remain unfiltered.
pub(super) fn v010_list_snapshot(sessions: &mut Sessions) -> Response {
    let mut reply = sessions.snapshot(&queue::view::Device::MAC)?;
    if let Reply::Snapshot {
        owner_decisions,
        sessions: rows,
        ..
    } = &mut reply
    {
        for row in rows.iter_mut() {
            row.bot_face = (row.teammate.as_deref())
                .and_then(|bot| crate::team::face::image_sha(&sessions.home, bot));
        }
        owner_decisions.retain(|d| {
            d.owner
                .as_ref()
                .is_none_or(crate::queue::OwnerAsk::known_in_v010)
        });
    }
    Ok(reply)
}

impl Sessions {
    /// The coordinator's part of a snapshot row: its turnover (team/turnover.rs), design first's line on the place's
    /// current coordinator, and the start line's Undo only until the next write to the project notes.
    fn turnover_shown(&self, meta: &mut Session, live: bool) {
        meta.turnover = crate::team::turnover::shown(&self.home, &meta.id);
        // Idle CPU: the place is a canonicalize per row and snapshot, so only for a row that reads it below.
        let reads_place = live
            || matches!(
                &meta.turnover,
                Some(crate::team::turnover::Turnover::TookOver {
                    notes_started: true,
                    ..
                })
            );
        // Design first is the place's: its current coordinator shows the line.
        let place = reads_place
            .then(|| self.session_place(&meta.id).ok())
            .flatten();
        meta.design_first = live
            && place.as_ref().is_some_and(|p| {
                crate::project_notes::designing(&self.home, p)
                    && self
                        .coordinator_key(p)
                        .and_then(|k| self.legacy_role_seat(&k))
                        .as_deref()
                        == Some(meta.id.as_str())
            });
        // The start line's Undo is offered only until the next write to the notes.
        if let Some(crate::team::turnover::Turnover::TookOver { notes_started, .. }) =
            &mut meta.turnover
            && *notes_started
        {
            *notes_started = place
                .as_ref()
                .is_some_and(|p| crate::project_notes::undo_open(&self.home, p));
        }
    }
    fn snapshot_mode_fields(
        &self,
        meta: &mut Session,
        live: bool,
        allow_full: Option<bool>,
        ledger: Option<&crate::ledger::LedgerSnapshot>,
    ) {
        // CHAT-PERMCHIP: read from the live screen, never stored. S9: read once per screen change, not per snapshot.
        let observer = self
            .entries
            .get(&meta.id)
            .filter(|_| live)
            .map(|e| &e.observer);
        meta.starting = observer.is_some_and(|o| o.starting());
        meta.start_held = observer.is_some_and(|o| o.start_holds());
        let allow = || {
            allow_full
                .unwrap_or_else(|| super::settings::allow_full_access(&self.settings, &self.home))
        };
        if live
            && meta.kind == AgentKind::Acp
            && let Some(entry) = self.entries.get(&meta.id)
            && let Some(acp) = entry.acp.as_ref()
        {
            let allow_val = allow();
            let owned_ledger = ledger
                .is_none()
                .then(|| crate::ledger::Ledger::open(&self.home).load_snapshot());
            let led = ledger.or(owned_ledger.as_ref()).unwrap();
            let ceiling =
                super::model_mode::acp_mode_ceiling_with(self, led, &meta.id, meta, allow_val);
            let local_owner =
                super::model_mode::acp_local_mode_allowed(self, led, &meta.id, meta, acp, false);
            let core_auto_active = super::refresh::acp_answers_permissions_with(
                &self.settings,
                &self.home,
                meta,
                entry.linked.as_deref(),
                ceiling,
                Some(led),
            );
            let (perm, canon) = effective_acp_mode(acp, meta, ceiling, allow_val, core_auto_active);
            meta.permission_mode = perm;
            meta.canonical_mode = canon;
            meta.modes = self.shown_modes(meta, live); // W35
            meta.mode_state = Some(acp.mode_state(ceiling, allow_val, local_owner));
            return;
        }
        let claude_entry = self
            .entries
            .get(&meta.id)
            .filter(|_| live && meta.kind == AgentKind::Claude);
        let cached_footer = claude_entry.and_then(|e| {
            e.observer
                .screen
                .read_once(|screen| match footer_mode(screen, meta.kind) {
                    FooterMode::Known(m) => Some(m),
                    FooterMode::DontAsk | FooterMode::Unknown => Some(String::new()),
                    FooterMode::Absent => None,
                })
        });
        let claude_footer_absent = claude_entry.is_some() && cached_footer.is_none();
        let screen_mode = cached_footer.filter(|m| !m.is_empty());
        meta.permission_mode = screen_mode
            // Look 11-17 v3 P5: a resume, before this core read any footer of it, shows the mode it ran in. From the first
            // footer on, a screen without one (a dialog over it) gives none, as before. An explicit unknown footer mode
            // row (`!claude_footer_absent`) fails closed instead of falling back to `ran_mode`.
            .or_else(|| {
                meta.ran_mode.clone().filter(|_| {
                    claude_footer_absent && claude_entry.is_some_and(|e| !e.observer.footer_seen)
                })
            })
            // Ticket 991 (B6 chip): Codex cannot change its mode in a running session; its chip reads the mode this
            // start gave it (`agent_permission::codex_mode`, the names of Settings > Providers).
            .or_else(|| {
                meta.ran_mode
                    .clone()
                    .filter(|_| live && meta.kind == AgentKind::Codex)
            });
        let preserve_claude_ran = claude_footer_absent
            && claude_entry.is_some_and(|e| e.observer.footer_seen && e.walk.is_none());
        meta.canonical_mode = canonical_mode_of(meta, live, preserve_claude_ran);
        meta.modes = self.shown_modes(meta, live); // W35
        meta.mode_state = self.snapshot_mode_state(meta, live, allow); // CHAT-MODELIST
    }
    fn snapshot_mode_state(
        &self,
        meta: &Session,
        live: bool,
        allow_full: impl FnOnce() -> bool,
    ) -> Option<ModeState> {
        let e = self.entries.get(&meta.id).filter(|_| live)?;
        match meta.kind {
            AgentKind::Claude => Some(ModeState {
                skip: skip_state(
                    e,
                    meta.permission_mode.as_deref(),
                    self.claude_asks(),
                    allow_full(),
                ),
                walk: e
                    .walk
                    .as_ref()
                    .map(|w| ModeWalk {
                        target: w.target.clone(),
                        error: None,
                    })
                    .or_else(|| e.walk_error.clone()),
                available: vec![],
                pending_restart_mode: None,
            }),
            _ => None,
        }
    }
    pub(super) fn snapshot_session(&self, meta: &Session) -> Session {
        self.snapshot_session_with(meta, None, None)
    }
    fn snapshot_session_with(
        &self,
        meta: &Session,
        allow_full: Option<bool>,
        ledger: Option<&crate::ledger::LedgerSnapshot>,
    ) -> Session {
        #[cfg(test)]
        self.snapshots
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut meta = meta.clone();
        meta.role_skills = None;
        // The log's rows are shared with the session's, not copied: every `agent get` and every window snapshot
        // comes through here, and a copy per look grew with the log (up to `SEND_LOG_LIMIT` rows a session).
        meta.send_log = meta.send_log.shown_with(&meta.send_queue);
        meta.attention = Box::new(self.attention_of(&meta.id));
        // Ticket 1121: shown only, so an older core never meets it in a store.
        meta.stopped_sends = (meta.send_queue.iter())
            .filter(|s| s.status == "queued" && self.send_meta.spent.contains(&s.id))
            .map(|s| s.id.clone())
            .collect();
        if self.recovery_warnings > 0 {
            let warning = format!(
                "hook journal: {} recovery events quarantined or unavailable",
                self.recovery_warnings
            );
            meta.attention.observer_error = Some(match meta.attention.observer_error.take() {
                Some(error) => format!("{warning}; {error}"),
                None => warning,
            });
        }
        // Look 1117 v9 (A S3-3): a shell has no turns; a command it runs in the foreground reads as working. Shown
        // only, not stored, so the queue's stale clock and turn alerts stay an agent's. A program on the alternate screen
        // (vim, less) stays working too (look 1117 v11 A-S3-7 left open): the window closes an idle shell without asking,
        // and an editor may hold unsaved work (Codex w25-b MUST).
        if meta.kind == AgentKind::Shell
            && meta.state == SessionState::Running
            && let Some(pty) = self.entries.get(&meta.id).and_then(|e| e.pty.as_ref())
            && crate::peer::foreground_job(pty.pid())
        {
            meta.attention.working = true;
        }
        // Look 1117 v12 B N11-S2-3: a turn blocked in `agent ask --wait` reads as waiting for its answer at once (tab,
        // tree row, status bar); shown only, so the turn's own clock, alerts and held messages still see it working.
        meta.attention.asking = if meta.attention.working {
            self.asks_waiting(&meta.id)
        } else {
            super::room::waits(self, &meta.id)
        };
        // v19-Q9-cx: shown only, like `asking`.
        meta.attention.input_blocked = meta.state == SessionState::Running
            && self
                .entries
                .get(&meta.id)
                .and_then(|e| e.pty.as_ref())
                .is_some_and(|p| p.input_blocked());
        meta.completion_seq = meta.attention.completion_seq;
        // Ticket 286: a shell left after its agent quit has no agent footer and answers nothing.
        // Shown only once its card is judged (`card_judged`, at most `ENDED_MARK_WAIT`): before, a crash read as a
        // finished turn (a done row, a "Just finished" line), then as failed.
        let shell_left = self
            .entries
            .get(&meta.id)
            .is_some_and(|e| e.agent_ended && e.card_due.is_none());
        meta.agent_ended = shell_left;
        let live = meta.state == SessionState::Running && !shell_left;
        meta.pending_switch =
            next_switch::wire(self, &meta.id).filter(|ps| live || ps.state == "failed");
        self.snapshot_mode_fields(&mut meta, live, allow_full, ledger);
        meta.limit = self.session_limit(&meta.id, live, queue::now_ms() as i64 / 1000); // ticket 372
        // Look 1117 v13 (Home S3-5): only an ended local row is looked at, so a live one costs no stat per snapshot.
        meta.folder_gone = !live
            && meta.state != SessionState::Closed
            && meta.machine.is_none()
            && fs::metadata(&meta.cwd).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        // Look 1117 v10 N10-S3-3: an ask the stop (or the agent's end) closed unanswered stays in the queue as resume
        // evidence; an ended row names it so the person learns it is gone. Only ended rows are read.
        meta.ended_ask = (!live && meta.state != SessionState::Closed)
            .then(|| {
                self.queue.items_of(&meta.id).into_iter().find(|i| {
                    matches!(
                        i.kind,
                        queue::Kind::Permission | queue::Kind::Question | queue::Kind::Dialog
                    )
                })
            })
            .flatten()
            .map(|ask| room::ask_words(&ask));
        // V2.5-87: an ended session answers nothing; its closed items stay on disk only as resume evidence (V1A-03).
        // S9: so only a live session's own items are read, not a clone of every item of every row.
        let after_reading = live.then(|| self.read_outside(&meta.id)).flatten(); // once per session
        meta.pending = (if live {
            self.queue.items_of(&meta.id)
        } else {
            vec![]
        })
        .into_iter()
        .map(|mut i| {
            // V2-8e; every card says what its session read from outside ("after reading: web").
            self.queue
                .annotate(&mut i, &meta.cwd, meta.home_lock, after_reading);
            i
        })
        .collect();
        // Gap rule: why each queued row waits. Shown only, like `stopped_sends`.
        let blocked = crate::delivery::blocked(&meta.pending);
        meta.draft_home = self.home_drafts.drafts_home.get(&meta.id).cloned(); // home.rs
        meta.take_back = live && self.taken_back_row(&meta.id).is_some(); // home.rs
        self.turnover_shown(&mut meta, live);
        // Type in terminal: the agent's box is on a current screen and nothing asks.
        meta.at_box = live
            && !blocked
            && self.entries.get(&meta.id).is_some_and(|e| {
                e.acp.is_none()
                    && matches!(e.meta.kind, AgentKind::Claude | AgentKind::Codex)
                    && !e.observer.behind
                    && composer(&e.observer.screen.text(), e.meta.kind).is_some()
            });
        meta.send_waits = send_waits_of(self, &meta, blocked);
        // V2-5b: the cards of states v1a-33 and V2-1b keep.
        if meta.problem.is_none() {
            meta.problem = crate::problems::kept(&meta);
        }
        meta
    }
}

fn send_waits_of(sessions: &Sessions, meta: &Session, blocked: bool) -> BTreeMap<String, String> {
    (meta.send_queue.iter())
        .filter(|s| s.status == "queued" && !meta.stopped_sends.contains(&s.id))
        .filter_map(|s| {
            if let Some(why) = role_skills::hold(sessions, &meta.id, &s.id) {
                return Some((s.id.clone(), why.clone()));
            }
            let why = (meta.attention.stuck.then_some("stuck")) // ticket 1191: first, it holds every row
                .or_else(|| acp_steer::send_wait(sessions, &meta.id, &s.id))
                .or_else(|| next_switch::send_wait(sessions, &meta.id))
                .or_else(|| sessions.gap_hold(&meta.id, &s.id, &s.sender, s.submit, &s.content))
                .or_else(|| handoff::rose(sessions, &meta.id, &s.id).then_some("mode"))
                .or_else(|| blocked.then_some("dialog"))
                .or_else(|| meta.attention.working.then_some("turn"))?;
            Some((s.id.clone(), why.to_string()))
        })
        .collect()
}
/// Look 11-17 v8 (area B S2-1): how long a question a hook or the transcript made is kept from the window while the
/// screen has not brought its choices yet (Claude and Codex draw their dialog a moment after the hook; the choices'
/// keys are read there). Past it the question is a card with Cancel only, as before.
const QUESTION_HOLD_MS: u64 = 1000;
/// Remaining time a question with no choices yet is held from the window while the screen pairs its choices.
pub(crate) fn question_hold_left(item: &queue::Decision, now: u64) -> Option<std::time::Duration> {
    if item.kind == queue::Kind::Question
        && item.choices.is_empty()
        && !item.sources.contains("screen")
        && item.sources.iter().any(|s| s == "hook" || s == "transcript")
        // A Codex async question is answered by a message: no dialog brings it choices.
        && !queue::answered_by_message(item)
    {
        let elapsed = now.saturating_sub(item.observed_at);
        if elapsed < QUESTION_HOLD_MS {
            return Some(std::time::Duration::from_millis(QUESTION_HOLD_MS - elapsed));
        }
    }
    None
}

/// A session's metadata and its observed transcript path, if any, for the sub-agent view to fold off the lock.
pub(crate) type KidsFold = (Session, Option<PathBuf>);
/// v2-9a: the projects some session record names, as the tree keeps them.
impl Sessions {
    /// V2.5-11: the projects of the sessions this core knows, as `project_set`.
    pub(crate) fn known_projects(&self) -> std::collections::BTreeSet<String> {
        project_set(&self.entries)
    }
    pub(crate) fn caller_label(&self, id: &str) -> String {
        self.entries
            .get(id)
            .map(|e| e.meta.label.clone())
            .unwrap_or_else(|| id.to_string())
    }
    pub(crate) fn is_scheduled_session(&self, id: &str) -> bool {
        self.entries
            .get(id)
            .is_some_and(|e| e.meta.schedule.is_some())
    }
    /// F15: the session projects and the ones added from the tree (`Open in editor`, `Set icon`).
    pub(crate) fn project_roots(&self) -> std::collections::BTreeSet<String> {
        let known = project_set(&self.entries);
        match &self.tree {
            Ok(tree) => tree.known(&known),
            Err(_) => known,
        }
    }
    /// Ticket 375: what Open in editor may open: the project roots, each local session's folder and each project's
    /// managed worktree folder (`<root>/<project folder name>`, never the whole root, which may be a shared folder).
    /// Editor only: project icons and schedules keep `project_roots`.
    pub(crate) fn editor_roots(&self) -> std::collections::BTreeSet<String> {
        let mut roots = self.project_roots();
        let worktrees: Vec<String> = roots
            .iter()
            .flat_map(|p| {
                let p = Path::new(p);
                // Ticket 1061: worktrees made before the default moved still lie under the old root.
                let roots = [
                    self.settings.worktree_root_for(p).ok(),
                    worktree_root_for(
                        Some(Path::new(PREVIOUS_DEFAULT_DIR)),
                        p,
                        &self.settings.user_home,
                    )
                    .ok(),
                    Some(self.settings.legacy_worktree_root(&self.home)),
                ];
                roots
                    .into_iter()
                    .flatten()
                    .filter_map(|root| Some(root.join(p.file_name()?)))
                    .collect::<Vec<_>>()
            })
            // Codex look 11-20: a link there would make its target a root; only a real folder counts.
            .filter(|r| std::fs::symlink_metadata(r).is_ok_and(|m| m.is_dir()))
            .filter_map(|r| r.to_str().map(String::from))
            .collect();
        roots.extend(worktrees);
        roots.extend(
            self.entries
                .values()
                .filter(|e| e.meta.machine.is_none())
                .filter_map(|e| e.meta.cwd.to_str().map(String::from)),
        );
        roots
    }
}
/// Home view change 1: one project's registry facts for the digest (`Sessions::digest_facts`).
#[derive(Default)]
pub(crate) struct DigestFacts {
    pub coordinator: Option<String>,
    pub working: usize,
    /// (decision id, observed at ms, session id).
    pub pending: Vec<(String, u64, String)>,
    pub last: (u64, String),
    /// Teammate ids with a failed seat session, and with a running one (which wins).
    pub seats_failed: std::collections::BTreeSet<String>,
    pub seats_live: std::collections::BTreeSet<String>,
}
pub(super) fn effective_acp_mode(
    acp: &crate::acp::Acp,
    meta: &Session,
    ceiling: PermissionChoice,
    allow_full: bool,
    core_auto_active: bool,
) -> (Option<String>, Option<crate::api::CanonicalMode>) {
    use crate::acp::modes::mode_rank;
    use crate::api::CanonicalMode;
    if acp.spawned_with_skip() {
        return (
            Some(CanonicalMode::FullAccess.as_str().into()),
            Some(CanonicalMode::FullAccess),
        );
    }
    let strict_rank = acp.strict_mode_ceiling().map(mode_rank);
    let cap_rank = crate::caps::rank(crate::caps::resolve(ceiling, None))
        .unwrap_or(0)
        .min(strict_rank.unwrap_or(u8::MAX));
    let core_auto_active =
        core_auto_active && acp.strict_allows_auto() && mode_rank(CanonicalMode::Auto) <= cap_rank;
    let clamp = |c: CanonicalMode| -> Option<CanonicalMode> {
        if c == CanonicalMode::FullAccess && !allow_full {
            return None;
        }
        (mode_rank(c) <= cap_rank).then_some(c)
    };
    let peer_raw = acp.current_mode();
    let peer_canon = peer_raw
        .and_then(|r| crate::caps::canonical::from_native(AgentKind::Acp, r))
        .and_then(clamp);
    let ran_canon = meta
        .ran_mode
        .as_deref()
        .and_then(|r| crate::caps::canonical::from_native(AgentKind::Acp, r))
        .and_then(clamp);
    if core_auto_active && peer_canon.is_none_or(|p| mode_rank(p) < mode_rank(CanonicalMode::Auto))
    {
        return (
            Some(CanonicalMode::Auto.as_str().into()),
            Some(CanonicalMode::Auto),
        );
    }
    if let Some(p) = peer_canon {
        return (peer_raw.map(String::from), Some(p));
    }
    if let Some(r) = ran_canon
        && (r != CanonicalMode::Auto || core_auto_active)
    {
        return (Some(r.as_str().into()), Some(r));
    }
    (None, None)
}

fn canonical_mode_of(
    meta: &Session,
    live: bool,
    preserve_claude_ran: bool,
) -> Option<crate::api::CanonicalMode> {
    let raw = meta.permission_mode.as_deref().or_else(|| {
        (live
            && (meta.kind == AgentKind::Acp
                || (meta.kind == AgentKind::Claude && preserve_claude_ran)))
            .then_some(meta.ran_mode.as_deref())
            .flatten()
    })?;
    crate::caps::canonical::from_native(meta.kind, raw)
}

/// Only the current local coordinator's own seat can arrange this project's road.
pub(crate) fn road_place(s: &Sessions, caller: &crate::grants::Caller) -> Option<PathBuf> {
    if s.grants.remote.contains(&caller.id) {
        return None;
    }
    let who = s.task_caller(Some(caller), None).ok()?;
    let place = who.place?;
    if !who.decides
        || s.entries.get(&caller.id)?.meta.project != place
        || place == crate::team::Team::open(&s.home).home()
        || !s.project_roots().contains(place.to_str()?)
        || s.seat_in(&s.coordinator_key(&place)?, &place)? != caller.id
    {
        return None;
    }
    Some(place)
}

/// `Sessions::project_roots` and the repositories of its linked worktrees: what the tree can file, name and locate.
/// Schedules, triggers and git auto-pull keep the narrower sets, so they never act on a repository that nobody opened.
pub(super) fn tree_projects(sessions: &Sessions) -> std::collections::BTreeSet<String> {
    let known = tree_set(&sessions.entries);
    match &sessions.tree {
        Ok(tree) => tree.known(&known),
        Err(_) => known,
    }
}
/// `project_set` and each session's `repo`.
pub(super) fn tree_set(entries: &BTreeMap<String, Entry>) -> std::collections::BTreeSet<String> {
    let repos = entries.values().filter_map(|e| e.meta.repo.as_ref());
    let mut known = project_set(entries);
    known.extend(repos.filter_map(|r| r.to_str().map(String::from)));
    known
}
pub(super) fn project_set(entries: &BTreeMap<String, Entry>) -> std::collections::BTreeSet<String> {
    entries
        .values()
        .filter_map(|e| e.meta.project.to_str().map(String::from))
        .collect()
}

/// Reads one stored image link of `task_id` inside its registered project root, off the registry lock.
fn read_task_image(
    home: &Path,
    roots: &std::collections::BTreeSet<String>,
    task_id: &str,
    link_path: &str,
) -> Response {
    let tasks = crate::ledger::Ledger::open(home).list()?;
    let task = tasks
        .into_iter()
        .find(|t| t.id == task_id)
        .ok_or_else(|| format!("no task {task_id}"))?;
    let canon_place = fs::canonicalize(&task.place).map_err(|_| "root unavailable")?;
    let registered = roots.iter().any(|r| {
        let root = Path::new(r);
        task.place == root && canon_place == root
    });
    if !registered {
        return Err("choose a registered project".into());
    }
    let linked = task
        .links
        .iter()
        .any(|l| matches!(l, crate::ledger::Link::File { path } if path == link_path));
    if !linked {
        return Err("not found".into());
    }
    let rel = if Path::new(link_path).is_absolute() {
        Path::new(link_path)
            .strip_prefix(&canon_place)
            .map_err(|_| "outside root")?
    } else {
        Path::new(link_path)
    };
    let rel = rel.to_str().ok_or("path not allowed")?;
    files::read_image(&files::Root::Folder(canon_place), rel).map(Reply::File)
}
