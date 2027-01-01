//! The tick's reads: each session's screen and transcript into state, events, titles and the board.
use super::*;
mod rights; // an edit of a file that holds rights
/// An agent that ends this soon after the user's own keys or text in its terminal (Ctrl-C twice, `/exit`) was ended by
/// the user: long enough for the agent to exit and the next tick to see it, short of a run that ends later by itself.
const USER_END_WINDOW: std::time::Duration = std::time::Duration::from_secs(10);
/// Writes down the mode that the footer shows, in the output up to `read`. True when the row changed.
fn footer_read(entry: &mut Entry, footer: FooterMode, read: u64) -> bool {
    let ask = crate::api::PermissionChoice::Ask;
    let meta = &mut entry.meta;
    let observer = &mut entry.observer;
    // Claude can draw the old mode once more before it reads the key: no footer counts in the 3 s from its first output on.
    let now = std::time::Instant::now();
    let settled = observer
        .mode_key
        .as_mut()
        .is_none_or(|(end, drawn)| read > *end && (now - *drawn.get_or_insert(now)).as_secs() >= 3);
    observer.mode_key = observer.mode_key.filter(|_| !settled);
    observer.recheck |= observer.mode_key.is_some_and(|(_, drawn)| drawn.is_some());
    if footer != FooterMode::Absent {
        observer.dont_ask = footer == FooterMode::DontAsk;
        observer.mode = match &footer {
            FooterMode::Known(mode) if settled => Some(crate::caps::ran_choice(Some(mode))),
            _ => None,
        };
    }
    match footer {
        // The footer takes the place of the mode the start stated, so that it never hides a later change.
        FooterMode::Known(mode) => {
            let before = meta.ran_mode.replace(mode);
            meta.start_mode.take().is_some() || before != meta.ran_mode
        }
        // For what this session starts, a mode that the core does not know is Ask.
        FooterMode::DontAsk | FooterMode::Unknown => meta.start_mode.replace(ask) != Some(ask),
        FooterMode::Absent => false,
    }
}
/// The changes since the last look. A scheduled run of this core can end before that look, or be seen ended before it was
/// recorded: its end is given with a state before it, because "first seen ended" means that the app was closed.
fn with_early_ends(
    events: &mut crate::events::Seen,
    rows: Vec<crate::events::Row>,
    new_runs: &std::collections::BTreeSet<String>,
) -> Vec<(String, Option<&'static str>, &'static str)> {
    let early: Vec<_> = rows
        .iter()
        .filter(|r| new_runs.contains(&r.id) && matches!(r.state, "exited" | "lost" | "failed"))
        .map(|r| (r.id.clone(), Some("waiting"), r.state))
        .collect();
    let mut changes = events.observe(rows);
    changes.retain(|c| !early.iter().any(|e| e.0 == c.0));
    changes.extend(early);
    changes
}

/// The log's baseline is set at Enter, not when a message joined the queue.
fn schedule_turn(
    home: &Path,
    entry: Option<&Entry>,
    send: &str,
    seq: u64,
) -> crate::schedule::Turn {
    use crate::schedule::Turn;
    let Some(entry) = entry else {
        return Turn::Unknown;
    };
    if entry.meta.send_queue.iter().any(|row| row.id == send) {
        return Turn::Queued;
    }
    let Some(row) = entry
        .meta
        .send_log
        .iter()
        .find(|row| row.id == send && row.status == "delivered")
    else {
        return Turn::Unknown;
    };
    let live = entry.agent_live();
    let incarnation = deliver::incarnation_of(entry);
    if live
        && !entry.delivery.inflight.as_ref().is_some_and(|f| {
            f.send_id.as_deref() == Some(send)
                && f.completion_seq == row.completion_seq
                && f.incarnation == incarnation
        })
    {
        return Turn::Unknown;
    }
    if deliver::has_contract(home, send) {
        return Turn::Queued;
    }
    if seq <= row.completion_seq && live {
        return Turn::Submitted;
    }
    let delivered = crate::record::read(home)
        .sends
        .into_iter()
        .rev()
        .find(|r| {
            r.send_id == send
                && r.session == entry.meta.id
                && (!live || r.incarnation == incarnation)
        })
        .is_some_and(|r| r.outcome == "delivered" && r.state.as_deref() == Some("submitted"));
    if !delivered {
        Turn::Unknown
    } else if seq > row.completion_seq {
        Turn::Finished
    } else {
        Turn::Submitted
    }
}

impl Sessions {
    /// The owner's keys or text for a session's terminal (`handle_heard`: the window or the owner's socket, never an
    /// agent or the core's own send) are noted on it, so an agent end soon after is his (`USER_END_WINDOW`).
    pub(super) fn user_input(&mut self, request: &Request) -> &mut Self {
        if let Request::Chat(crate::api::ChatReq::SendText { id, .. })
        | Request::Chat(crate::api::ChatReq::SendKeys { id, .. }) = request
            && let Some(e) = self.entries.get_mut(id)
        {
            e.observer.user_input = Some(std::time::Instant::now());
        }
        self
    }
    /// Ticket 573 slice 2: the state changes since the last tick, into the event log.
    pub(super) fn observe_events(&mut self) {
        let mut new_runs = std::collections::BTreeSet::new();
        for (id, e) in &mut self.entries {
            if std::mem::take(&mut e.observer.new_run) {
                new_runs.insert(id.clone());
            }
        }
        let rows: Vec<crate::events::Row> = self
            .entries
            .values()
            // A closed row stays listed (its view, its Undo); for the log it has ended.
            .filter(|e| e.meta.state != SessionState::Closed)
            .map(|e| {
                let live = e.meta.state == SessionState::Running && !e.agent_ended;
                let asks = if live {
                    self.queue.items_of(&e.meta.id)
                } else {
                    vec![]
                };
                crate::events::Row {
                    id: e.meta.id.clone(),
                    project: e.meta.project.clone(),
                    label: e.meta.label.clone(),
                    state: crate::events::state(
                        e.meta.state,
                        e.agent_ended,
                        live && self.queue.attention(&e.meta.id).working,
                        asks.iter().map(|i| &i.kind),
                    ),
                }
            })
            .collect();
        // A receipt or cancel can arrive between two identical seat states.
        let tracked: Vec<_> = rows
            .iter()
            .filter(|r| self.schedules.tracks(&r.id))
            .map(|r| (r.id.clone(), r.state))
            .collect();
        let mut changes = with_early_ends(&mut self.events, rows, &new_runs);
        for (id, state) in tracked {
            if !changes.iter().any(|c| c.0 == id) {
                changes.push((id, Some(state), state));
            }
        }
        for (id, before, state) in changes {
            // ORCH-2 U4: an end the core observed lifts a system pause waiting on this run; the owner's switch stays.
            if before != Some(state) && crate::policy::run::observed_end(before, state) {
                let receipt = crate::schedule::TerminalReceipt {
                    session: id.clone(),
                    by: crate::ledger::ReceiptBy::Core,
                };
                if self.schedules.lift_unknown(&receipt).unwrap_or(0) > 0 {
                    self.schedules_changed();
                }
            }
            let entry = self.entries.get(&id);
            let seq = self.queue.attention(&id).completion_seq;
            let changed = self.schedules.follow(&id, before, state, |send| {
                schedule_turn(&self.home, entry, send, seq)
            });
            if changed.is_empty() {
                continue;
            }
            // Look 11-17 v8 (Home S2-B): a run that failed after its start is a failed run too: the same card.
            // Lead structure m5 F3: its first failure is run again once (the next tick, at a session's own level); only
            // the retry's failure is the owner's. One the user caused (a close, the app quit, his keys or
            // text in its terminal just before the end) is never run again.
            for e in self.schedules.list().unwrap_or_default() {
                if !changed.contains(&e.id) {
                    continue;
                }
                let Some(last) = e
                    .last
                    .as_ref()
                    .filter(|l| l.session.as_deref() == Some(id.as_str()))
                else {
                    continue;
                };
                let by_user = self
                    .entries
                    .get(&id)
                    .is_none_or(|x| x.meta.state == SessionState::Closed)
                    || last.reason.as_deref() == Some(crate::schedule::APP_CLOSED)
                    || self.entries.get(&id).is_some_and(|x| {
                        x.observer
                            .user_input
                            .is_some_and(|t| t.elapsed() < USER_END_WINDOW)
                    });
                match last.result {
                    Some(crate::schedule::Outcome::Failed)
                        if !by_user && crate::schedule::retry_after(&e.id) =>
                    {
                        self.schedule_reruns.push(crate::schedule::retry_key(&e.id))
                    }
                    Some(crate::schedule::Outcome::Failed) => {
                        self.failed_run_card(&e.id, last.reason.as_deref().unwrap_or_default())
                    }
                    // Done: the mark is forgotten.
                    Some(crate::schedule::Outcome::Finished) => {
                        _ = crate::schedule::retry_after(&e.id)
                    }
                    _ => {}
                }
            }
            self.schedules_changed();
        }
    }
    pub(super) fn observe(&mut self) -> Result<(), String> {
        /// The session's artifact folder as Claude was given it, when it holds nothing Claude would load from it
        /// (settings, skills, memory files, a repository): an agent can write there, so a folder that holds one of
        /// these is the user's to judge.
        fn own_artifacts(home: &Path, meta: &crate::api::Session) -> Option<PathBuf> {
            let id = meta.artifacts.as_deref().unwrap_or(&meta.id);
            unloaded(fs::canonicalize(home.join("artifacts").join(id)).ok()?)
        }
        fn unloaded(folder: PathBuf) -> Option<PathBuf> {
            [
                ".claude",
                ".git",
                ".mcp.json",
                "CLAUDE.md",
                "CLAUDE.local.md",
            ]
            .iter()
            .all(|name| fs::symlink_metadata(folder.join(name)).is_err())
            .then_some(folder)
        }
        // v1b-15. S9 r3: observed by the `refresh` that every call of this one follows, not twice in a row (the board
        // key alone is two stats and a hash of every row); a row this pass moves is observed at the next refresh.
        let now = queue::now_ms();
        let mut ran_changed = false;
        for (id, entry) in &mut self.entries {
            if entry.meta.state != SessionState::Running {
                continue;
            }
            let mut press: Option<&'static [u8]> = None;
            // v1a-19: at most OBSERVE_BYTES per pass.
            if let Some(pty) = &entry.pty
                && let Reply::Output {
                    data,
                    start,
                    end,
                    truncated,
                } = pty.read_at_most(entry.observer.output_offset, OBSERVE_BYTES)?
            {
                entry.observer.read_to(start + (data.len() as u64) < end); // v1a-19 r2
                // w10 item 12: a start question the core answers is read again with no new output.
                if data.is_empty() && !std::mem::take(&mut entry.observer.recheck) {
                    continue;
                }
                if truncated {
                    entry.observer.screen.reset();
                }
                entry.observer.screen.feed(&data);
                // Idle CPU: the window's snapshot key counted these bytes before this read; what the snapshot reads off
                // the screen (at_box, the modes, starting) changed only now.
                if !data.is_empty() {
                    self.revision
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                // Ticket 286: a shell left after its agent quit is fed for the screen gates only: no activity, no
                // decisions read from what the shell prints.
                if entry.agent_ended {
                    entry.observer.output_offset = start + data.len() as u64;
                    continue;
                }
                // Built once for `detect_in` and the limit mark; a shell session has neither reader.
                let text = if entry.meta.kind == AgentKind::Shell {
                    String::new()
                } else {
                    entry.observer.screen.text()
                };
                // Output is activity; a re-read of a still screen is not (the re-read of a working session waits for
                // a still second, and a turn that draws nothing still goes stale).
                if !data.is_empty() {
                    self.queue.activity(id, now)?;
                }
                // Claude 2.1.326+ asks about each `--add-dir` folder at start, cursor on No ("No, exit" / 2.1.337 "No, start without it"). The one folder
                // the core adds is the session's own artifact folder: the core made it, and for exactly that folder,
                // while it holds nothing Claude would load, the core answers yes itself (Down, then Enter once the
                // screen shows the cursor on Yes). Only during the start, once, and on a screen that is current: after
                // Claude's input box showed, the screen can hold an agent's own words. Any other such question stays a
                // dialog for the user.
                let at = std::time::Instant::now();
                // Every pass, also those that read no dialog below: once the box showed, start dialogs are over.
                let past = entry.observer.screen.started();
                entry.observer.screen.note_box(entry.meta.kind, &text);
                ran_changed |= !past && entry.observer.screen.started(); // saved, so a core restart keeps it
                if waiting::screen::past_start(&text) {
                    entry.observer.own_folder = None;
                    entry.observer.trusted = None;
                    entry.observer.before_box = false;
                }
                // w25-m: a question cut off by a short window takes only "No": no key, a card at once (`detect_in`).
                let starting = entry.observer.own_folder.is_some()
                    && !entry.observer.behind
                    && !waiting::screen::cut_off(&text);
                let trusting = starting
                    && text.contains("Accessing workspace:")
                    && !text.contains("Adding a new directory");
                let adding = starting && text.contains("Adding a new directory") || trusting;
                // Ticket 1190: or the folder the owner trusted on the card, answered by this same method.
                let folder = if trusting {
                    (entry.observer.trusted.clone())
                        .or_else(|| own_home(&self.home, &entry.meta).and_then(unloaded))
                } else {
                    adding
                        .then(|| own_artifacts(&self.home, &entry.meta))
                        .flatten()
                };
                let own = folder.as_ref().and_then(|folder| {
                    if trusting {
                        waiting::screen::trust_question(&text, folder)
                    } else {
                        waiting::screen::add_dir_question(&text, folder)
                    }
                });
                // The question while it is still being drawn, or about the session's own folder: no card and no
                // "blocked (question)" line to the lead. Each new seat showed the question for a moment, and the
                // lead spent a turn on every one of those lines (real run 11-17). A question that names another
                // folder is a dialog as before.
                let mine = adding
                    && folder.as_ref().is_some_and(|folder| {
                        if trusting {
                            waiting::screen::trust_folder(&text)
                        } else {
                            waiting::screen::add_dir_folder(&text)
                        }
                        .is_none_or(|shown| shown == folder.to_string_lossy())
                    });
                // v1a-10: Claude's own model picker, opened by a switch, is not a decision to queue.
                let mut asking = false;
                // w10 item 12: a question the core could not answer in `OWN_GIVE_UP` (a key Claude did not take, rows it
                // cannot read) is the user's: no more keys, and it shows as a card, never an idle row.
                // Look 11-17 v5 item 10: the clock runs only while a question about the session's own folder is on the
                // screen. The user's own folder-trust question can wait for minutes; the artifact folder's question
                // after it is still the core's.
                let own = if own.is_some() || mine {
                    let since = *entry.observer.own_folder_since.get_or_insert(at);
                    if at.duration_since(since) > waiting::OWN_GIVE_UP {
                        entry.observer.own_folder = None;
                        entry.observer.trusted = None;
                        entry.observer.own_folder_key = None;
                        entry.observer.own_folder_since = None;
                        None
                    } else {
                        own
                    }
                } else {
                    entry.observer.own_folder_since = None;
                    own
                };
                let mine = mine && entry.observer.own_folder.is_some();
                // Look 11-17 v5 item 1 (rule a): while a model switch runs only its own picker is hidden; any other
                // question on the screen (a start question the switch is waiting behind) is a card.
                let picker =
                    entry.switch.is_some() && text.lines().any(|l| l.trim() == "Select model");
                if let Some(on_yes) = own {
                    // Enter only after the core's own Down: a mark the screen model kept from the dialog before
                    // (the folder-trust question, answered on its Yes row) read as "the cursor is on Yes" while
                    // Claude's cursor was on "No, exit", and the Enter ended Claude (real run 11-17, one lead of five).
                    if on_yes && entry.observer.own_folder_key.is_some() {
                        press = Some(b"\r");
                        // The trust question comes first; the artifact folder's question may follow it.
                        if !trusting {
                            entry.observer.own_folder = None;
                        }
                        entry.observer.trusted = None; // one click, one Enter
                        entry.observer.own_folder_key = None;
                        entry.observer.own_folder_since = None;
                    } else if on_yes {
                        // Not the core's doing: no key. It shows as a dialog once the start window has passed.
                    } else if entry
                        .observer
                        .own_folder_key
                        // 3 s, not 1: Down is a relative key. A second Down sent while Claude's redraw of the first
                        // is only late moves the cursor back to "No, exit", and the Enter that follows ends Claude.
                        .is_none_or(|t| at.duration_since(t) > std::time::Duration::from_secs(3))
                    {
                        press = Some(b"\x1b[B");
                        entry.observer.own_folder_key = Some(at);
                    }
                    self.queue.clear_screen(id)?;
                } else if mine
                    || picker
                    || self
                        .folder_grants
                        .get(id.as_str())
                        .is_some_and(|g| g.adding())
                {
                    self.queue.clear_screen(id)?;
                } else if let Some(item) = entry.observer.screen.detect_in(entry.meta.kind, &text) {
                    asking = true;
                    self.queue
                        .screen(id, item.kind, item.text, item.choices, now)?;
                } else if entry.observer.unredrawn.is_some()
                    && (!entry.observer.screen.drawn() || entry.observer.screen.blank())
                {
                    // A screen a resize blanked and nothing has drawn on since says nothing about the question: the
                    // card stays until the agent redraws or `restore_undrawn` gives the screen back. Lane w96: so does
                    // a redraw read between its clear and its text (two writes; the card went and came back re-keyed).
                } else if entry.observer.before_box
                    && waiting::screen::start_question_left(&text)
                    && entry
                        .observer
                        .quiet_since
                        .is_none_or(|t| t.elapsed() < waiting::startup_quiet())
                {
                    // w25-s: a start question still on the screen that the core cannot read (rows a narrow window
                    // split) has not been answered: its card stays. A screen without it clears the card as before;
                    // `starting`'s quiet valve ends this too, so a box the core misses cannot hold the first message.
                } else {
                    self.queue.clear_screen(id)?;
                }
                // Look 11-17 v3 P1: a question on the screen restarts the quiet time that ends a start.
                asking |= own.is_some() || mine;
                entry.observer.silent_since = None; // it drew: the quiet time rules from here
                if asking {
                    entry.observer.quiet_since = None;
                } else if entry.observer.quiet_since.is_none() {
                    entry.observer.quiet_since = Some(at);
                }
                let finished = self.queue.attention(id).completion_seq;
                entry.observer.expire_interrupt(at, finished); // never ends a later turn
                if entry.observer.interrupted.is_none()
                    || entry.observer.behind
                    || !interrupted_at_prompt(&text)
                {
                    entry.observer.at_box = None;
                } else if at.duration_since(*entry.observer.at_box.get_or_insert(at))
                    >= std::time::Duration::from_millis(REREAD_STILL_MS)
                {
                    entry.observer.interrupted = None;
                    entry.observer.at_box = None;
                    self.queue
                        .observe(id, "Interrupted", &serde_json::json!({}), "screen", now)?;
                }
                // W35: ultracode as Claude last answered `/effort ultracode` (claude_modes.rs).
                ran_changed |= entry.meta.kind == AgentKind::Claude
                    && claude_modes::ultracode_read(&mut entry.meta.modes, &text);
                // Ticket 1010: fast mode's pause and refusal as Claude's footer says them.
                ran_changed |= entry.meta.kind == AgentKind::Claude
                    && claude_modes::fast_read(
                        &mut entry.meta.modes,
                        &mut entry.observer.fast_notice,
                        &text,
                        now as i64 / 1000,
                    );
                // Look 11-17 N2: the mode the session runs in, kept for a resume.
                let footer = footer_mode(&text, entry.meta.kind);
                entry.observer.footer_seen |= matches!(footer, FooterMode::Known(_));
                ran_changed |= footer_read(entry, footer, start + data.len() as u64);
                // Ticket 1100: the canary watches the first session on a new agent version (flags only).
                if let Some(version) = entry.meta.agent_version.as_deref()
                    && crate::agent_canary::watching(&self.home, entry.meta.kind, Some(version))
                    && crate::agent_canary::observed(
                        &self.home,
                        entry.meta.kind,
                        version,
                        id,
                        crate::agent_canary::Pass {
                            box_read: composer(&text, entry.meta.kind).is_some(),
                            footer_read: entry.observer.footer_seen,
                            dialog: asking,
                        },
                    )
                {
                    crate::agent_canary::fresh_start(&self.home, entry.meta.kind, version);
                }
                // V2-2c: the limit mark reads the same screen and writes only its in-memory mark.
                super::launch_plan::observe_quota(
                    &mut self.worker_slots.cooldowns,
                    &self.home,
                    &entry.meta,
                    &text,
                    now,
                );
                entry.observer.output_offset = start + data.len() as u64; // v1a-19
            }
            if let (Some(keys), Some(pty)) = (press, entry.pty.as_mut())
                && let Err(e) = crate::pty::write_seat_text(pty, id, keys)
            {
                eprintln!("session {id}: the artifact folder question was not answered: {e}");
            }
        }
        if ran_changed {
            self.save()?;
        }
        self.settle_walks(); // CHAT-MODELIST r3
        let live = self
            .entries
            .iter()
            .filter(|(_, e)| e.agent_live())
            .map(|(id, _)| id.clone())
            .collect();
        self.queue.tick(
            now,
            self.settings
                .stale_after_ms
                .unwrap_or(queue::DEFAULT_STALE_MS),
            &live,
        )
    }
    pub(crate) fn transcript_jobs(&mut self) -> Vec<waiting::TranscriptJob> {
        let now = std::time::Instant::now();
        self.entries
            .values_mut()
            .filter_map(|entry| {
                if !entry.agent_live()
                    || entry.meta.kind == AgentKind::Shell
                    || (entry.observer.transcript.is_none() && !entry.observer.search_due(now))
                {
                    return None;
                }
                let (key, offset) = self.queue.transcript_cursor(&entry.meta.id);
                // S9 r3: a followed transcript read to its end, same file, same size: nothing to read, so no job (a
                // row clone, an open and a read per live session every 50 ms). `read_batch` keys a file the same way.
                if let Some(path) = &entry.observer.transcript
                    && let Ok(m) = fs::symlink_metadata(path)
                {
                    use std::os::unix::fs::MetadataExt;
                    if m.len() == offset
                        && key == format!("{}:{}:{}", path.display(), m.dev(), m.ino())
                    {
                        return None;
                    }
                }
                Some(waiting::TranscriptJob {
                    session: entry.meta.clone(),
                    path: entry.observer.transcript.clone(),
                    key,
                    offset,
                    discarding: self.queue.transcript_discarding(&entry.meta.id),
                })
            })
            .collect()
    }
    pub(crate) fn apply_transcript(
        &mut self,
        job: waiting::TranscriptJob,
        path: Option<PathBuf>,
        result: Result<Option<waiting::transcript::Batch>, String>,
    ) -> Result<(), String> {
        self.changed(); // a transcript read can change a row without a save
        // v1b-15
        self.observe_board();
        let Some(entry) = self.entries.get_mut(&job.session.id) else {
            return Ok(());
        };
        // A close/resume, new hook path or newer cursor invalidates this read plan.
        if !entry.agent_live()
            || entry.meta.agent_session_id != job.session.agent_session_id
            || entry.observer.transcript != job.path
            || self.queue.transcript_cursor(&entry.meta.id) != (job.key, job.offset)
            || self.queue.transcript_discarding(&entry.meta.id) != job.discarding
        {
            return Ok(());
        }
        entry.observer.transcript = path;
        match result {
            Ok(Some(batch)) => {
                // Look 11-17 N6: Codex sends no prompt hook, so an unnamed Codex session takes its title from its
                // transcript's first own message (after Codex's context blocks), as a Claude one does from its hook.
                // Named, it keeps that name across a resume instead of a window number ("New Codex session 2").
                // Ticket 1042: Claude Code titles a session itself (its small fast model, after the first prompt) and
                // writes an `ai-title` record to the transcript; read here, it costs no call. It replaces the
                // first-message name but never a hand-set one, and without it (no such record) that name stays.
                let title = match entry.meta.kind {
                    AgentKind::Codex => codex_name(&entry.meta, &batch.records),
                    AgentKind::Claude if entry.meta.label.is_empty() || entry.meta.auto_label => {
                        claude_ai_title(&batch.records).filter(|t| *t != entry.meta.label)
                    }
                    _ => None,
                };
                if !entry.meta.side_chat
                    && let Some(title) = title
                {
                    entry.meta.label = title;
                    entry.meta.auto_label = true; // ticket 1017
                    self.title_names_branch(&job.session.id);
                    self.save()?;
                }
                let entry = self
                    .entries
                    .get_mut(&job.session.id)
                    .ok_or("session not found")?;
                entry.observer.read_prompts(entry.meta.kind, &batch.records);
                let codex = entry.meta.kind == AgentKind::Codex;
                let ran = crate::session_context::last_model(&batch.records, codex);
                entry.observer.ran = ran.or(entry.observer.ran.take());
                self.queue
                    .transcript_batch(&entry.meta.id, batch, queue::now_ms())?;
                self.queue.observer_error(&entry.meta.id, None)?;
            }
            Ok(None) => {}
            Err(error) => self.queue.observer_error(&entry.meta.id, Some(error))?,
        }
        Ok(())
    }
    /// Whether anything is in flight that wants fine ticks after agent output (`server::FastWindow`): a send on its
    /// way, a switch or a walk, a start, a turn, or a screen the core waits on. A seat at rest (including one sitting
    /// on a settled permission or question card) has none of these.
    pub(crate) fn in_flight(&self) -> bool {
        !(self.typed_answers.is_empty()
            && self.folder_grants.is_empty()
            && self.home_drafts.homing.is_empty())
            || self.entries.iter().any(|(id, e)| {
                e.delivery.in_flight()
                    || e.card_due.is_some()
                    || e.observer.unredrawn.is_some()
                    || e.agent_live()
                        && (e.switch.is_some()
                            || e.walk.is_some()
                            || !e.meta.send_queue.is_empty()
                            || e.observer.before_box
                            || e.observer.behind
                            || e.observer.at_box.is_some()
                            || e.observer.own_folder_since.is_some()
                            || self.queue.attention(id).working)
            })
    }
    /// L6-3: earliest pending internal timer deadline for deadline-aware core idle sleep.
    pub(crate) fn next_deadline(&self) -> Option<std::time::Duration> {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let now_ms = queue::now_ms();
        let mut best: Option<Duration> = None;
        let mut take = |d: Duration| {
            best = Some(best.map_or(d, |cur| cur.min(d)));
        };
        if let Some(closing) = &self.close_hold.closing {
            take(Duration::from_millis(
                closing.until.saturating_sub(close_clock()),
            ));
        }
        if let Some(d) = self.next_enter_deadline(now) {
            take(d);
        }
        if let Some(d) =
            deliver::next_contract_deadline(&self.home, |id| self.queue.attention(id).working)
        {
            take(d);
        }
        if let Some(d) = self.queue.next_hide_deadline(now_ms) {
            take(d);
        }
        for item in self.queue.items() {
            if let Some(d) = question_hold_left(&item, now_ms) {
                take(d);
            }
        }
        for h in self.home_drafts.homing.values() {
            if let Some(due) = h.deadline() {
                take(due.saturating_duration_since(now));
            }
        }
        let resize_grace = Duration::from_millis(crate::queue::RESIZE_GRACE_MS);
        let reread_still = Duration::from_millis(REREAD_STILL_MS);
        let one_sec = Duration::from_secs(1);
        for (id, e) in &self.entries {
            if let Some((_, at)) = &e.observer.unredrawn {
                take((*at + resize_grace).saturating_duration_since(now));
            }
            if let Some(at) = e.observer.at_box {
                take((at + reread_still).saturating_duration_since(now));
            }
            if e.observer.own_folder.is_some()
                && let Some(since) = e.observer.own_folder_since
            {
                let due = since + one_sec;
                take(due.checked_duration_since(now).unwrap_or(one_sec));
            }
            if let Some((due, _)) = e.card_due {
                take(due.saturating_duration_since(now));
            }
            if !e.meta.send_queue.is_empty() || self.home_drafts.home_ask.contains(id) {
                if let Some(t) = e.delivery.typing_until
                    && t > now
                {
                    take(t.duration_since(now));
                }
                if let Some(t) = e.delivery.direct_until
                    && t > now
                {
                    take(t.duration_since(now));
                }
                for send in &e.meta.send_queue {
                    if send.status == "queued"
                        && let Some(t) = self.send_meta.retry_at.get(&send.id)
                        && *t > now
                    {
                        take(t.duration_since(now));
                    }
                }
            }
        }
        best
    }
    /// Cheap lock-free/syscall-free key for `observe_board`'s `BOARD_IDLE` gate.
    fn board_fast_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.revision(), crate::board::sources::revision()).hash(&mut h);
        h.finish()
    }
    // v1b-15
    pub(super) fn observe_board(&mut self) {
        self.observe_board_inner(false);
    }
    /// L6-3: idle-tick entry that gates `board_key()` filesystem stats behind `BOARD_IDLE` unless atomic revisions moved.
    pub(super) fn observe_board_tick(&mut self) {
        self.observe_board_inner(true);
    }
    fn observe_board_inner(&mut self, skip_file_stat: bool) {
        let fast = self.board_fast_key();
        let fresh_fast = self
            .board
            .observed
            .is_some_and(|(k, at)| k == fast && at.elapsed() < BOARD_IDLE);
        if skip_file_stat && fresh_fast {
            return;
        }
        let key = self.board_key();
        if !skip_file_stat && fresh_fast && self.board.rows.as_ref().is_some_and(|(k, _)| *k == key)
        {
            return;
        }
        self.board.observed = Some((fast, std::time::Instant::now()));
        if !self.core_rows.is_empty() {
            super::seats::reconcile_briefs(self);
        }
        // Rows are built again only when what the board reads of them moved.
        let mut cached = self.board.rows.take().filter(|(k, _)| *k == key);
        let error = crate::board::observe(&self.home, || {
            let rows = cached.get_or_insert_with(|| {
                let rows = self
                    .board_entries()
                    .map(|e| {
                        let mut row = self.snapshot_session(&e.meta);
                        // The board never reads these; the cache keeps rows cheap to hand out.
                        (row.send_log, row.send_queue, row.pending) =
                            (Default::default(), vec![], vec![]);
                        row
                    })
                    .collect();
                (key, rows)
            });
            rows.1.clone()
        })
        .err();
        self.board.rows = cached;
        if error != self.board.error {
            if let Some(error) = &error {
                eprintln!("board observation: {error}");
            } else {
                eprintln!("board observation recovered");
            }
            self.board.error = error;
        }
    }
    /// V2-6d: the closing row's drags hold until the close is final, so the board reads it too.
    fn board_entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries
            .values()
            .chain(self.close_hold.closing.as_ref().map(|c| &c.entry))
    }
    /// S9: a hash of what the board reads: board.json and board.toml as stamped (any edit reads at once), and of each
    /// row (`board::session_state`, `manual_card`, `release_drags`, `reconcile_sessions`) its id, label, project,
    /// lifecycle, agent ended, and the queue's attention for it; and its parent, which `board::rights` reads (it gets
    /// fresh rows from `Sessions::board`, never these, but the key stays a superset).
    fn board_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        use std::os::unix::fs::MetadataExt;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for file in ["board.json", "board.toml"] {
            fs::symlink_metadata(self.home.join(file))
                .ok()
                .map(|m| {
                    (
                        m.ino(),
                        m.len(),
                        m.mtime(),
                        m.mtime_nsec(),
                        m.ctime(),
                        m.ctime_nsec(),
                    )
                })
                .hash(&mut h);
        }
        // S9 r3: a changed integration source moves the key too, so the idle board clock never delays it.
        crate::board::sources::key(&self.home).hash(&mut h);
        for e in self.board_entries() {
            let m = &e.meta;
            (
                &m.id,
                &m.label,
                &m.project,
                &m.parent,
                m.state as u8,
                e.agent_ended,
            )
                .hash(&mut h);
            let a = self.queue.attention(&m.id);
            (
                a.completion_seq,
                a.working,
                a.waiting,
                a.failed,
                a.background,
            )
                .hash(&mut h);
        }
        h.finish()
    }
    /// Validates the conversation and transcript before adoption.
    fn plan_session_start(
        &mut self,
        id: &str,
        payload: &serde_json::Value,
    ) -> Result<Option<(String, bool, Option<PathBuf>)>, String> {
        let entry = self.entry(id)?;
        if !entry.agent_live() {
            return Err("hook session is not running".into());
        }
        let Some(agent_id) = payload
            .get("session_id")
            .or_else(|| payload.get("thread_id"))
            .and_then(|v| v.as_str())
        else {
            return Ok(None);
        };
        let main = is_main_hook(payload);
        let found = payload[crate::identity::FOUND] == true;
        let changed = entry.meta.agent_session_id.as_deref() != Some(agent_id);
        // The main agent has left this conversation even if we cannot adopt its new id.
        if main
            && !found
            && changed
            && (entry.meta.reports_confirmed || !entry.meta.reports_from.is_empty())
        {
            entry.meta.reports_from.clear();
            entry.meta.reports_confirmed = false;
            self.save()?;
        }
        if !store::valid_id(agent_id) {
            return Err("invalid agent session id".into());
        }
        let entry = self.entries.get(id).ok_or("session not found")?;
        if entry.meta.kind == AgentKind::Claude && changed {
            let source_ok = matches!(payload["source"].as_str(), Some("clear" | "compact"));
            if !main
                || !source_ok
                || !verify_hook_cwd(&entry.meta.cwd, payload)
                || self.conversation_in_use(AgentKind::Claude, agent_id)
                || waiting::transcript::claude_transcript_predates_session(&entry.meta, agent_id)
            {
                return Err("Claude session id changed".into());
            }
            if entry
                .meta
                .agent_session_id
                .as_deref()
                .is_some_and(|old| !entry.meta.prior_agent_session_ids.iter().any(|p| p == old))
                && entry.meta.prior_agent_session_ids.len() >= store::MAX_PRIOR_AGENT_SESSION_IDS
            {
                return Err("too many prior Claude conversations on session".into());
            }
            if let Some(record) = self.detached_token_conv(&entry.meta)
                && !self.token_origins.conversations.contains(&record)
                && self.token_origins.conversations.len() >= store::TOKEN_CONVERSATIONS
            {
                return Err("token conversation limit reached".into());
            }
        }
        if entry.meta.kind == AgentKind::Codex && changed {
            // A helper of the agent is in a conversation of its own.
            if !main {
                return Ok(None);
            }
            // A look that was on its way when the agent told its id comes too late.
            if found
                && (entry
                    .observer
                    .identified
                    .load(std::sync::atomic::Ordering::SeqCst)
                    || self.conversation_in_use(AgentKind::Codex, agent_id))
            {
                return Err("that Codex conversation is another session's".into());
            }
        }
        let transcript = if main && let Some(path) = payload["transcript_path"].as_str() {
            let mut candidate = entry.meta.clone();
            candidate.agent_session_id = Some(agent_id.into());
            waiting::transcript::validate_pending_path(&candidate, Path::new(path))?
        } else {
            None
        };
        // The agent told its id itself: the watch has nothing left to look for.
        if !found && main {
            entry.observer.identify();
        }
        Ok(Some((agent_id.into(), changed, transcript)))
    }
    /// Token-origin record for a Claude session's current conversation when detaching it on adoption.
    fn detached_token_conv(&self, meta: &Session) -> Option<store::TokenConversation> {
        (meta.kind == AgentKind::Claude).then(|| {
            Some(store::TokenConversation {
                kind: meta.kind,
                conversation: meta.agent_session_id.clone()?,
                origin: self.token_origin(meta)?,
            })
        })?
    }
    /// Whether any session row (current or prior), pending close, token record, or historical `ran` entry owns `agent_id`.
    fn conversation_in_use(&self, kind: AgentKind, agent_id: &str) -> bool {
        self.board_entries()
            .any(|e| e.meta.kind == kind && e.meta.owns_agent_session_id(agent_id))
            || self
                .token_origins
                .conversations
                .iter()
                .any(|t| t.kind == kind && t.conversation == agent_id)
            || self.ran.lock().map_or(true, |r| r.contains(agent_id))
    }
    /// Commits a previously validated `SessionStart` adoption without clearing outside taint or grants.
    fn apply_session_start(
        &mut self,
        id: &str,
        agent_id: String,
        changed: bool,
        transcript: Option<PathBuf>,
    ) -> Result<(), String> {
        if changed {
            if let Some(record) = self
                .entries
                .get(id)
                .and_then(|e| self.detached_token_conv(&e.meta))
                && !self.token_origins.conversations.contains(&record)
            {
                if self.token_origins.conversations.len() >= store::TOKEN_CONVERSATIONS {
                    return Err("token conversation limit reached".into());
                }
                self.token_origins.conversations.push(record);
            }
            let entry = self.entry(id)?;
            if entry.meta.kind == AgentKind::Claude
                && let Some(old) = entry.meta.agent_session_id.clone()
                && !entry.meta.prior_agent_session_ids.contains(&old)
            {
                if entry.meta.prior_agent_session_ids.len() >= store::MAX_PRIOR_AGENT_SESSION_IDS {
                    return Err("too many prior Claude conversations on session".into());
                }
                entry.meta.prior_agent_session_ids.push(old);
            }
        }
        let entry = self.entry(id)?;
        if changed {
            entry.meta.reports_from.clear();
            entry.meta.reports_confirmed = false;
        } else if !entry.meta.reports_from.is_empty() {
            let identified = &entry.observer.identified;
            entry.meta.reports_confirmed |= identified.load(std::sync::atomic::Ordering::SeqCst);
        }
        entry.meta.agent_session_id = Some(agent_id);
        if let Some(path) = transcript {
            entry.observer.transcript = Some(path);
        } else if changed {
            entry.observer.transcript = None;
            entry.observer.search_soon(std::time::Instant::now());
        }
        self.save()
    }
    /// Handles a session hook event and observes any resulting state transition right away so back-to-back
    /// UserPromptSubmit and Stop hooks between ticks still advance schedule outcomes and the event stream.
    pub(super) fn handle_hook(
        &mut self,
        id: String,
        event: String,
        payload: serde_json::Value,
        marked: Result<(), String>, // `note_report`'s; a failure stops no step before its place
    ) -> Response {
        // Ticket 1036: the status line's `rate_limits` (hook.rs `statusline`), kept for the session's account only;
        // not an event of the session's state, so the queue never sees it.
        if event == "StatusLine" {
            return self.status_line(&id, &payload);
        }
        // The Mac's line for heavy work (`nunchiro hook mac`, sessions/mac.rs).
        if event.starts_with("Mac") {
            return self.mac_hook(&id, &event, &payload);
        }
        let entry = self.entry(&id)?;
        if !entry.agent_live() {
            return Err("hook session is not running".into());
        }
        if let Some(said) = rights::heard(self, &id, &event, &payload) {
            return said;
        }
        // From `nunchiro hook outward`: does a stopped command go back to its agent, or is it a card? The turn is the
        // core's own count of finished ones; nothing that the caller says of its turn is read.
        if event == "OutwardStopped" {
            let turn = self.queue.attention(&id).completion_seq;
            let back = self.entry(&id)?.observer.returns.one_more(turn);
            let next = if back { "return" } else { "card" };
            return Ok(Reply::HookDecision {
                decision: Some(serde_json::json!({"outward": next})),
            });
        }
        // Validate SessionStart identity/cwd/transcript before observing the event.
        let session_start = if event == "SessionStart" {
            self.plan_session_start(&id, &payload)?
        } else {
            None
        };
        // A transcript may exist now (ticket 501); a new prompt ends what an earlier Esc armed.
        self.entry(&id)?.observer.hooked(&event, &payload);
        if let (Some(event_id), Some(created)) = (
            payload["nunchiro_event_id"].as_str(),
            payload["nunchiro_created"].as_u64(),
        ) {
            self.queue.replay(&queue::journal::Event {
                version: 1,
                event_id: event_id.into(),
                session_id: id.clone(),
                event: event.clone(),
                payload: payload.clone(),
                created,
            })?;
        } else {
            self.queue
                .observe(&id, &event, &payload, "hook", queue::now_ms())?;
        }
        super::unattended::keep_hold(self, &payload);
        // Look 11-17 v3 P1: hooks run only after the startup questions; the start is over.
        // Look 11-17 v8 N1: not SessionStart. Claude 2.1.327 fires it before it draws its input box (and, on a
        // slow start, before it reads keys at all): the window sent its held first message at that moment.
        if event != "SessionStart" {
            let entry = self.entry(&id)?;
            (entry.observer.before_box, entry.observer.unlisted) = (false, false);
            if !entry.observer.screen.started() {
                entry.observer.screen.mark_started(); // start dialogs make no card from here
                self.unsaved // saved by the tick, so a core restart keeps it
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        // Peer item 2 (ticket 991): an unnamed agent session takes its title from its first prompt; a name the
        // user gave (any label) is never replaced.
        if event == "UserPromptSubmit"
            && is_main_hook(&payload)
            && let Some(prompt) = payload["prompt"].as_str()
            && let entry = self.entry(&id)?
            && let Some(title) = prompt_title(prompt, entry.meta.role_skills.is_some())
            && entry.meta.label.is_empty()
            && !entry.meta.side_chat
            && entry.meta.kind != AgentKind::Shell
        {
            entry.meta.label = title;
            entry.meta.auto_label = true; // ticket 1017
            self.title_names_branch(&id);
            self.save()?;
        }
        let transcript_handled = if let Some((agent_id, changed, transcript)) = session_start {
            role_skills::cleared(self, &id, changed, &payload);
            self.apply_session_start(&id, agent_id, changed, transcript)?;
            true
        } else {
            false
        };
        if !transcript_handled
            && is_main_hook(&payload)
            && let Some(path) = payload["transcript_path"].as_str()
        {
            let entry = self.entry(&id)?;
            entry.observer.transcript = Some(waiting::transcript::validate_path(
                &entry.meta,
                Path::new(path),
            )?);
        }
        self.outbox_sent(&id, &event, &payload);
        marked?;
        if !self.stopped() {
            self.observe_events();
        }
        // Ticket 571: unread room messages reach a long Claude turn as one context line; a subagent's tool
        // call (non-empty `agent_id`) neither gets it nor uses up the batch.
        match (event == "PostToolUse" && is_main_hook(&payload))
            .then(|| self.room_context(&id))
            .flatten()
        {
            Some(decision) => Ok(Reply::HookDecision {
                decision: Some(decision),
            }),
            None => Ok(Reply::Ack),
        }
    }
}
/// S9: how often the board is observed while no row it reads moves and no board file changed. r3: 1 s, not 100 ms: what
/// else moves its decisions is an integration source's read, which comes at most every 30 s (`INTERVAL_FLOOR_SECS`).
const BOARD_IDLE: std::time::Duration = std::time::Duration::from_secs(1);
// v1a-10: model and effort switch. The Claude catalog matches web/src/picker/catalog.ts (a web test compares them);
// ticket 1100: the Codex one is Codex's own (`agent_models`), served to the window by `agent_models`.
// v1a-19: the most terminal output one observer pass feeds the waiting screen per session; the rest waits for the
// next pass, so a session that floods its terminal never holds the registry lock for long.
pub(crate) const OBSERVE_BYTES: usize = 64 * 1024;
/// Seventh look (B S2-1): how long a working session's screen has been still before a question on it with no card is
/// read again (`tick`).
pub(super) const REREAD_STILL_MS: u64 = 1000;

/// V2-1b: stops an unattached holder through the frozen stop (only the recorded process) and waits briefly for its
/// agent; for the owner, an agent still running is then ended by the core. `true` once the agent is gone.
/// Peer item 2 (ticket 991): a session title from a prompt's first line, cut to about 40 characters at a word boundary.
/// None for a prompt that is not the user's own words (a slash command, a tagged or handoff message).
/// Only a session with skills of a role can have their text in front of its prompt; every other prompt is read whole.
pub(super) fn prompt_title(prompt: &str, skills: bool) -> Option<String> {
    auto_title(if skills {
        crate::library::role_skills::without_head(prompt)
    } else {
        prompt
    })
}
/// The title of a Codex session that has no name yet.
fn codex_name(meta: &Session, records: &[serde_json::Value]) -> Option<String> {
    if !meta.label.is_empty() {
        return None;
    }
    codex_title(records, meta.role_skills.is_some())
}
/// Look 11-17 N6: a Codex session's title, from the first own message in its transcript records.
pub(super) fn codex_title(records: &[serde_json::Value], skills: bool) -> Option<String> {
    records.iter().find_map(|record| {
        crate::chat::project(AgentKind::Codex, record)
            .iter()
            .find(|e| e["kind"] == "message" && e["role"] == "user")
            .and_then(|e| e["text"].as_str())
            .and_then(|text| prompt_title(crate::chat::after_codex_context(text), skills))
    })
}
/// Ticket 1042: the last title Claude Code wrote for the session (`{"type":"ai-title","aiTitle":…}`), held to the
/// rules of a first-message title (one line, masked, cut to about 40 characters).
fn claude_ai_title(records: &[serde_json::Value]) -> Option<String> {
    records
        .iter()
        .rev()
        .find(|r| r["type"] == "ai-title")
        .and_then(|r| r["aiTitle"].as_str())
        .and_then(auto_title)
}
pub(super) fn auto_title(prompt: &str) -> Option<String> {
    let first = prompt.lines().map(str::trim).find(|l| !l.is_empty())?;
    // Typed words hold no control character: a line with one (a pasted colour code) gives no title. Stripping it
    // would leave its letters joined to the next word, which hid a token from the mask below (after two Codex looks).
    if first.chars().any(char::is_control) {
        return None;
    }
    // A title is stored and shown wider than the conversation (sessions.json, the tree, events): a key-like value in
    // the first line is masked as in the logs.
    let line = String::from_utf8_lossy(&crate::logs::mask(first.as_bytes())).into_owned();
    let line = line.trim();
    if line.is_empty()
        || line.starts_with(['/', '<', '\u{1b}'])
        || line.starts_with("Handoff from ")
    {
        return None;
    }
    const MAX: usize = 40;
    if line.chars().count() <= MAX {
        return Some(line.to_string());
    }
    let cut: String = line.chars().take(MAX).collect();
    let words = cut
        .rfind(' ')
        .filter(|&i| i >= MAX / 2)
        .map_or(cut.as_str(), |i| &cut[..i]);
    Some(format!(
        "{}…",
        words.trim_end_matches([' ', ',', '.', ':', ';'])
    ))
}

/// Whether a hook payload belongs to the main session (absent, `null`, or empty `agent_id`; non-strings are rejected).
fn is_main_hook(payload: &serde_json::Value) -> bool {
    payload
        .get("agent_id")
        .is_none_or(|v| v.is_null() || v == "")
}

/// Verifies that a hook payload's `cwd` is an existing absolute directory resolving inside `expected`.
fn verify_hook_cwd(expected: &Path, payload: &serde_json::Value) -> bool {
    let Some(raw) = payload["cwd"].as_str().filter(|s| !s.is_empty()) else {
        return false;
    };
    let path = Path::new(raw);
    if !path.is_absolute() {
        return false;
    }
    let (Ok(expected), Ok(resolved)) = (fs::canonicalize(expected), fs::canonicalize(path)) else {
        return false;
    };
    resolved.is_dir() && resolved.starts_with(&expected)
}

/// Look 11-17 C7: the Home folder the core made for Home teammates, when the session runs in it (and, checked by the
/// caller, it holds nothing Claude would load): Claude's folder-trust question about it is the core's to answer. VC1:
/// so is the throwaway folder of the agent canary's own turn.
fn own_home(home: &Path, meta: &crate::api::Session) -> Option<PathBuf> {
    let cwd = fs::canonicalize(&meta.cwd).ok()?;
    let canary = crate::agent_canary::turn_folder(home, &cwd);
    (canary || cwd == crate::team::Team::open(home).home()).then_some(cwd)
}

/// A background agent can finish without another line in the parent transcript.
pub(crate) struct ChildCheck {
    id: String,
    path: PathBuf,
    kids: crate::chat::kids::Kids,
}

impl ChildCheck {
    pub(crate) fn read(&mut self) {
        crate::chat::kids::finish_children(&self.path, false, &mut self.kids);
    }

    pub(crate) fn apply(self, sessions: &mut Sessions) {
        if sessions
            .entries
            .get(&self.id)
            .is_some_and(|e| e.agent_live() && e.observer.transcript.as_ref() == Some(&self.path))
        {
            sessions.queue.apply_child_ends(&self.id, self.kids);
        }
    }

    pub(crate) fn pending(sessions: &Sessions) -> Vec<Self> {
        sessions
            .entries
            .iter()
            .filter_map(|(id, e)| {
                if !e.agent_live() || e.meta.kind != AgentKind::Claude {
                    return None;
                }
                let kids = sessions.queue.pending_children(id)?;
                Some(ChildCheck {
                    id: id.clone(),
                    path: e.observer.transcript.clone()?,
                    kids,
                })
            })
            .collect()
    }
}
