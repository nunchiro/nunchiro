//! Sending into a session: the gates, text and keys, steer, widget acts, a resize and the send log.
use super::*;
/// v25-sendkeys: a PTY write that failed after Claude's input was marked uncertain may have landed partway, so the
/// window must not type it again; any other write failure is a plain refusal.
pub(super) fn typed_error(error: String, uncertain: bool) -> String {
    if uncertain {
        crate::delivery::UNCERTAIN.into()
    } else {
        error
    }
}
/// The agents whose input box the core follows: keys or words typed there by hand mark it edited (`Input::edited`)
/// until the owner's Enter, and a dropped prompt is never pasted behind them.
pub(super) fn hand_edits(kind: AgentKind) -> bool {
    matches!(kind, AgentKind::Claude | AgentKind::Codex)
}
/// A report of plain numbers (`CSI`, digits and `;`): a cursor position (`row;colR`), a status reply (`0n`) or an
/// ANSI mode reply (`Ps;Pm$y`). The terminal's answer to an agent's question, never a key the owner answers a dialog
/// with (xterm sends F3 with a modifier in the `R` shape; it then counts as no typing).
pub(super) fn number_report(text: &str) -> bool {
    text.strip_prefix("\x1b[")
        .and_then(|t| ["R", "n", "$y"].iter().find_map(|end| t.strip_suffix(end)))
        .is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit() || b == b';'))
}
/// The terminal's own reports, which no key sends: focus, mouse, a cursor position, a status or mode reply, a device
/// or private mode report (`CSI ?` or `CSI >`), a DCS or an OSC string (xterm.js's answers to an agent's questions).
pub(super) fn terminal_report(text: &str) -> bool {
    text == "\x1b[I"
        || text == "\x1b[O"
        || number_report(text)
        || ["\x1b[<", "\x1b[M", "\x1b[?", "\x1b[>", "\x1bP", "\x1b]"]
            .iter()
            .any(|start| text.starts_with(start))
}
impl Sessions {
    /// A report (`terminal_report`) that is not written now. A report is the terminal's doing, not a key of the
    /// owner's, and an agent that does not read one as an answer may take its characters as keys: on a dialog that
    /// takes a digit alone, a digit inside a report would pick an option. This is one possible path, not proven, of a
    /// bot trial in which a Codex folder question was accepted with nobody at the machine. So none is written while a
    /// dialog shows or waits as a card, or while the screen is behind and cannot prove there is none. Decided before
    /// any write; an agent with no window gets no such answer either. A mouse report is the owner's own wheel or click
    /// and goes on, and the shell an ended agent left has no dialog (as `key_gate`).
    /// The Codex clause covers only output that arrives between this request's own read (`handle` observes first) and
    /// this check. It does not cover the box-first order: Codex draws its input box, the core reads it, a report is
    /// written, and the start dialog is drawn a moment later.
    /// A Codex start that may still ask its folder question (`start_holds`) gets no report for as long as it gets no
    /// queued send: its window shows Codex's default colours until the start is over.
    /// shortcut: a report written before a dialog is drawn still goes, to Claude and to a Codex start in a folder its
    /// config lists. Holding every report of every Codex start would cost a light-theme window its colours until the
    /// first turn.
    pub(super) fn report_held(&mut self, id: &str, text: &str) -> Result<bool, String> {
        if text.starts_with("\x1b[<") || text.starts_with("\x1b[M") {
            return Ok(false);
        }
        let e = self.entry(id)?;
        if e.agent_ended {
            return Ok(false);
        }
        if e.observer.start_holds() {
            return Ok(true);
        }
        let unread = e.meta.kind == AgentKind::Codex
            && !e.observer.screen.started()
            && e.pty
                .as_ref()
                .is_some_and(|pty| pty.end() != e.observer.output_offset);
        Ok(unread || self.dialog_on_screen(id).unwrap_or(true))
    }
    /// Ticket 1059: the Context widget's Show breakdown types /context through the send queue, as the user's own text
    /// (sender `user`; delivery.rs refuses it to a session token, and `check_agent` refuses the op to one).
    pub(crate) fn context_send(&mut self, id: &str) -> Result<(), String> {
        self.refresh()?;
        self.observe()?;
        let entry = self.entry(id)?;
        if !entry.agent_live() {
            return Err("agent is not running".into());
        }
        let claude = entry.meta.kind == AgentKind::Claude
            && entry.acp.is_none()
            && entry.meta.machine.is_none();
        let typed = entry.delivery.input.pending() || !entry.meta.send_queue.is_empty();
        let meta = entry.meta.clone();
        let shown = self.snapshot_session(&meta);
        crate::session_context::may_refresh(
            claude,
            shown.attention.working,
            crate::delivery::blocked(&shown.pending),
            typed,
        )?;
        self.send("user", id, "/context".into(), vec![], true)
            .map(drop)
    }
    pub(super) fn resize_pty(&mut self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        // A same-size resize raises no SIGWINCH, so the agent never redraws: blanking the screen would leave it blank.
        let entry = self.entry(id)?;
        let same = entry.pty_size == Some((cols, rows));
        let unread = entry.observer.behind && !entry.observer.only_redraws();
        let live = self.live(id)?;
        if !same && let Err(e) = live.resize(cols, rows) {
            // A holder reply timeout can leave the real size changed or not: unknown, so the next resize is a real one.
            let entry = self.entry(id)?;
            entry.pty_size = None;
            // So the redraw after a takeover must not set the old size again: its way back goes to this size, and one
            // that has made no step ends.
            if let Some(to) = waiting::Redraw::of(entry.meta.kind, Some((cols, rows))) {
                let stepped = entry.observer.redraw.take().filter(|r| r.asked.is_some());
                entry.observer.redraw = stepped.map(|r| waiting::Redraw { size: to.size, ..r });
                entry.observer.read_to(unread);
            }
            return Err(e);
        }
        let entry = self.entry(id)?;
        // A window's size ends the redraw after a takeover, which would set the old size again (its own resizes come
        // with `redraw` taken out). The size the terminal had already makes no agent draw, so it ends nothing.
        let had = |r: &waiting::Redraw| r.size == (cols, rows) && (r.asked.is_none() || r.back);
        entry.observer.redraw = entry.observer.redraw.take().filter(had);
        entry.observer.read_to(unread); // current at once when it ends here
        if same {
            return Ok(());
        }
        entry.pty_size = Some((cols, rows));
        let old = std::mem::replace(
            &mut entry.observer.screen,
            waiting::screen::Screen::new(cols as usize, rows as usize),
        );
        entry.observer.screen.alt = old.alt; // a resize leaves the program in front where it was
        entry.observer.screen.started = old.started().into(); // and a started session past its start dialogs
        // Seventh look (B S1-1): kept for `tick`. A second resize before any redraw keeps the first's screen.
        let last = if old.drawn() {
            Some(old)
        } else {
            entry.observer.unredrawn.take().map(|(screen, _)| screen)
        };
        entry.observer.unredrawn = last.map(|screen| (screen, std::time::Instant::now()));
        Ok(())
    }
    pub(super) fn begin_send(
        &mut self,
        sender: &str,
        id: &str,
        content: String,
        keys: Vec<String>,
        submit: bool,
        status: &str,
    ) -> Result<crate::delivery::Send, String> {
        begin_send_at(self, sender, id, content, keys, submit, status, None)
    }
    pub(super) fn finish_send(&mut self, id: &str, send: &str, status: &str) -> Result<(), String> {
        mark_send(self, id, send, status)?;
        self.save()
    }

    /// ticket 115, 123 and composer text gate: refuse Stop or composer input unless the screen is current and the window has drawn every pending
    /// request (`seen`, empty when the caller sent none): the tick queues a dialog well before the window renders it.
    /// A hook permission whose dialog the screen has not drawn yet also blocks. An Esc on a dialog the window showed
    /// stays the owner's raw deny.
    pub(super) fn key_gate(&mut self, id: &str, seen: &[String]) -> Result<(), String> {
        let e = self.entry(id)?;
        // Ticket 286: the shell an agent left has no dialog; its closed items guard nothing.
        if e.meta.kind == AgentKind::Shell || e.acp.is_some() || e.agent_ended {
            return Ok(());
        }
        all_read(self, id)?;
        for p in self.queue.items() {
            if p.session_id != id
                || !matches!(
                    p.kind,
                    queue::Kind::Dialog | queue::Kind::Permission | queue::Kind::Question
                )
            {
                continue;
            }
            if !seen.contains(&p.id) {
                return Err("a request you have not seen is pending: answer it in the Decisions widget, then try again".into());
            }
            if p.kind == queue::Kind::Permission && p.screen_text.is_none() {
                // Ticket 991 B3: a held hook draws no dialog until its card is answered, so "try again" would be wrong.
                // shortcut: reuses the unseen-request words ("answer it first"); give it its own line if people trip.
                if self.queue.hook_live(&p, queue::now_ms()) {
                    return Err("a request you have not seen is pending: answer it in the Decisions widget, then try again".into());
                }
                return Err("a permission request is not on the screen yet: try again".into());
            }
        }
        Ok(())
    }
    /// Look 11-17 v5 item 1: a start question (folder trust, an added folder, any choice prompt the core reads as a
    /// dialog) is on this session's current screen or held as its card. Text typed into one would answer it.
    /// Look 11-17 v11 N11-S2-1: so would an agent's question (Claude's AskUserQuestion): the text went into its "Type
    /// something" row. Look 1117 v13 N13-S2-3: so would a permission prompt (the text rejected Claude's Write): only its
    /// card answers it.
    pub(super) fn dialog_on_screen(&mut self, id: &str) -> Result<bool, String> {
        let entry = self.entry(id)?;
        if entry.acp.is_some() || !matches!(entry.meta.kind, AgentKind::Claude | AgentKind::Codex) {
            return Ok(false);
        }
        all_read(self, id)?;
        let entry = self.entry(id)?;
        let on_screen = entry
            .observer
            .screen
            .detect(entry.meta.kind)
            .is_some_and(|d| {
                matches!(
                    d.kind,
                    queue::Kind::Dialog | queue::Kind::Question | queue::Kind::Permission
                )
            });
        // The kinds the delivery queue waits behind, so a held send goes in once they are answered.
        Ok(on_screen || crate::delivery::blocked(&self.queue.items_of(id)))
    }
    /// Ticket 1149: a held permission hook ended with no answer. Claude drew its own dialog, which its card pairs with
    /// (`reread_screen`). Codex's only held hook is its outward ask (`nunchiro hook outward --codex`): it has no dialog
    /// and its hook now refuses the call, so its card goes; nothing could answer it. The same for Claude's hook for a
    /// file with rights.
    pub(crate) fn unanswered_hold(&mut self, id: &str, event: &str) {
        let Some(entry) = self.entries.get(id) else {
            return;
        };
        let codex = entry.meta.kind == AgentKind::Codex;
        for item in self.queue.items_of(id) {
            if item.hook_event_id.as_deref() == Some(event)
                && (codex || item.outward.as_deref() == Some(crate::rights_files::MARK))
                && let Err(error) = self.queue.remove(&item.id)
            {
                eprintln!("unanswered outward card not removed: {error}");
            }
        }
    }
    /// Ticket 990 (fourth real-app look): a hook returned with no answer while the agent's dialog stood on a still
    /// screen. The queue passes over frames while the hook is live, and the screen is fed only on new output, so the
    /// card would stay unpaired until the screen next changes (seen: a question at 62 columns). Read it once more.
    pub(crate) fn reread_screen(&mut self, id: &str) {
        let Some(entry) = self.entries.get(id) else {
            return;
        };
        if entry.meta.state != SessionState::Running
            || entry.agent_ended
            || entry.switch.is_some()
            || entry.meta.kind == AgentKind::Shell
        {
            return;
        }
        let Some(item) = entry.observer.screen.detect(entry.meta.kind) else {
            return;
        };
        if let Err(error) =
            self.queue
                .screen(id, item.kind, item.text, item.choices, queue::now_ms())
        {
            eprintln!("screen reread failed: {error}");
        }
    }
    /// Ticket 286 item 1 (card C-20261106-03): the composer writes to the agent only; once the agent ended its text and
    /// Enter would run in the shell it left. Refused before any write; the terminal's own keys (`composer: false`) pass.
    fn composer_live(&mut self, id: &str) -> Result<(), String> {
        if self.close_hold.handoff_stopping.contains(id) {
            return Err("agent is not running".into());
        }
        if self.entry(id)?.agent_ended {
            return Err(crate::delivery::AGENT_ENDED.into());
        }
        Ok(())
    }
    /// Ticket 372: the limit session `id`'s screen shows while its reset is ahead of `now`, for a live session only.
    pub(super) fn session_limit(&self, id: &str, live: bool, now: i64) -> Option<SessionLimit> {
        let (resets, until, shown) = crate::usage::session_mark(&self.home, id).filter(|_| live)?;
        (shown && until > now).then(|| SessionLimit {
            resets,
            until,
            armed: self.limit_resumes.contains_key(id),
        })
    }
    /// Ticket 372 (owner 11-09): the owner's Resume at <time> on one session (`on`), or its Cancel. Arms only a live session
    /// whose screen shows a limit with a reset still ahead; arming again changes nothing, so one press sends at most once.
    pub(super) fn limit_resume(&mut self, id: &str, on: bool, now: i64) -> Response {
        if !on {
            self.limit_resumes.remove(id);
            return Ok(Reply::Ack);
        }
        let live = self.entry(id)?.agent_live();
        let limit = self
            .session_limit(id, live, now)
            .ok_or("no usage limit with a reset time ahead is on this session's screen")?;
        self.limit_resumes.insert(id.into(), limit.until);
        Ok(Reply::Ack)
    }
    /// Ticket 372: each armed session, once, in the tick after `observe` read its screen. Disarmed without a send when its
    /// agent ended, or its limit line left the screen or changed before the reset (the person moved on). At the reset it
    /// is disarmed first, then sent only with nothing pending (T3 UsageLimitRecoveryWorker.ts:17-33,56-70): the fixed
    /// text alone, through the ordinary delivery path, as the owner.
    pub(super) fn fire_resumes(&mut self, now: i64) {
        let armed: Vec<(String, i64)> = self
            .limit_resumes
            .iter()
            .map(|(id, at)| (id.clone(), *at))
            .collect();
        for (id, at) in armed {
            let live = self.entries.get(&id).is_some_and(|e| e.agent_live());
            // Decided by time first: an ended mark may already be gone, since another session's screen pass in the
            // reset's own tick drops it (`observe_limit`), so the mark is asked about only before the reset.
            if now < at {
                let same = crate::usage::session_mark(&self.home, &id)
                    .is_some_and(|(_, until, shown)| shown && until == at);
                if !live || !same {
                    self.limit_resumes.remove(&id);
                }
                continue;
            }
            self.limit_resumes.remove(&id);
            if !live {
                continue;
            }
            let meta = self.entries[&id].meta.clone();
            if !self.snapshot_session(&meta).pending.is_empty()
                || !meta.send_queue.is_empty()
                || self.entries[&id].delivery.pending_enter.is_some()
            {
                continue;
            }
            match self.send("user", &id, CONTINUE_TEXT.into(), vec![], true) {
                // Q9 pin-J5-3: the observer behind at the reset tick passes; armed again, the next tick sends.
                Err(error)
                    if CoreRefusalCode::parse(&error)
                        == Some(CoreRefusalCode::ScreenNotCurrent) =>
                {
                    self.limit_resumes.insert(id, at);
                }
                Err(error) => eprintln!("resume at reset not sent: {error}"),
                Ok(_) => {}
            }
        }
    }
    // v1a-19 r2: fail closed while the observer is behind the output: the screen and queue may hide a dialog.
    pub(super) fn current(&mut self, id: &str) -> Result<(), String> {
        if self.entry(id)?.observer.behind {
            return Err("screen not current, try again".into());
        }
        Ok(())
    }
    pub(super) fn send(
        &mut self,
        sender: &str,
        id: &str,
        text: String,
        keys: Vec<String>,
        submit: bool,
    ) -> Response {
        let said = (!text.trim().is_empty()).then(|| text.clone());
        // Look v20 S2: words another send typed and nobody submitted are in the box. A prompt pasted behind them had its
        // Enter dropped and went in with the next Enter. Gap rule: `send_inner` queues it (`terminal_text`), after every
        // check a written send takes; it goes once the box is free.
        let reply = self.send_inner(sender, id, text, keys, submit, false)?;
        if let Some(said) = said {
            let (row, changed) = match &reply {
                Reply::Delivery { send } => (
                    Some(send.id.clone()),
                    send.replaced.as_ref().map(|r| r.plugin.clone()),
                ),
                _ => (None, None),
            };
            typed_changed(
                self,
                sender,
                id,
                &said,
                crate::room::By::Agent,
                row,
                changed,
            );
        }
        Ok(reply)
    }
    /// Ticket 990: the room keeps what one seat typed into another's terminal: a lead's prompt to its worker, a
    /// worker's finish line to its lead (the core types that one for it). Only between two sessions of one room; the
    /// room's own notice (a seat is its own sender there) and the user's prompts are not such lines. Masked as the
    /// logs are, and cut: the terminal has the whole text.
    pub(super) fn typed(
        &mut self,
        sender: &str,
        id: &str,
        text: &str,
        by: crate::room::By,
        send: Option<String>,
    ) {
        typed_changed(self, sender, id, text, by, send, None)
    }
    /// A line the core itself types into an agent's input box: a worker's finish line, the room's notice. A Claude or
    /// Codex box takes no other session's line while it holds words or keys typed by hand (`delivery::EDITED`). Such a line is
    /// never typed there and never lost: it waits in that session's queue, and `deliver` writes it once the mark is
    /// gone (the user's next Enter there, or the box cleared after a Stop).
    pub(crate) fn send_line(&mut self, sender: &str, id: &str, text: String) -> Response {
        if self.close_hold.handoff_stopping.contains(id) {
            return Err("agent is not running".into());
        }
        if !self.box_edited(id) {
            return self.send_inner(sender, id, text, vec![], true, false);
        }
        crate::delivery::check_text(AgentKind::Claude, &text)?;
        let send = self.begin_send(sender, id, text, vec![], true, "queued")?;
        Ok(Reply::Delivery { send })
    }
    /// A running Claude or Codex whose input box is marked as edited by hand. Codex's mark ends also when its box reads
    /// empty on a current screen: a Stop (Esc) marks it, and Codex has no box clear after a Stop as Claude has
    /// (`interrupted`), so a lead's wake lines waited for the owner's next Enter.
    pub(crate) fn box_edited(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| {
            hand_edits(e.meta.kind)
                && e.agent_live()
                && e.delivery.input.edited()
                && !(e.meta.kind == AgentKind::Codex && !e.observer.behind && self.box_empty(id))
        })
    }
    /// `walking`: this is the mode walk's own Shift+Tab (`set_mode`, `advance_walks`, `end_walk`), the one send a
    /// running walk lets through. Every other send queues behind the walk, as behind a model switch, and a second mode
    /// key is refused: a turn must not start while the footer sits in a mode the owner only passes through.
    pub(super) fn send_inner(
        &mut self,
        sender: &str,
        id: &str,
        text: String,
        keys: Vec<String>,
        submit: bool,
        walking: bool,
    ) -> Response {
        self.refresh()?;
        self.observe()?;
        let meta = self.entry(id)?.meta.clone();
        // Ticket 286: never into the shell an ended agent left; only the user's own terminal keys go there.
        if !self.entry(id)?.agent_live() || self.close_hold.handoff_stopping.contains(id) {
            return Err("agent is not running".into());
        }
        crate::delivery::check_text(meta.kind, &text)?;
        check_home_lock_prefix(sender, meta.home_lock, &text)?;
        if keys.len() > 100 {
            return Err("too many keys".into());
        }
        for key in &keys {
            check_key(sender, meta.kind, key)?;
        }
        // CHAT-PERMCHIP r2: a mode change is never queued (it would land after the owner moved on), never mixed with
        // other input, and needs the composer on screen.
        let mode_key = keys.iter().any(|k| k.eq_ignore_ascii_case("shift+tab"));
        let held = !walking && self.walk_hold(id);
        if mode_key {
            if held {
                return Err(MODE_BUSY.into());
            }
            if keys.len() != 1 || !text.is_empty() || submit {
                return Err("shift+tab is sent alone".into());
            }
            if composer(&self.entry(id)?.observer.screen.text(), meta.kind).is_none() {
                return Err("agent is not at its composer; shift+tab not sent".into());
            }
        }
        let snapshot = self.snapshot_session(&meta);
        let interrupt = interrupt_key(&keys);
        if mode_key {
            self.current(id)?;
        } else if !interrupt {
            all_read(self, id)?; // v1a-19 r2
        }
        let redrawing = self.entry(id)?.observer.only_redraws();
        if !interrupt && crate::delivery::blocked(&snapshot.pending) {
            return Err("agent_blocked".into());
        }
        // v1a-15: an interrupt cancels a pending Enter; any other send queues behind it.
        if interrupt && let Some(enter) = self.entry(id)?.delivery.pending_enter.take() {
            self.finish_send(id, &enter.send, "canceled")?;
        }
        let waiting = self.entry(id)?.delivery.pending_enter.is_some();
        // Ticket 1121: nor a paste into a box the screen does not read while the core's dropped copy may be in it (the
        // clear would write no Ctrl+U): it waits in the queue for a read box (the delivery walk's guard).
        let unread = submit && !text.is_empty() && self.unread_copy(id);
        // Order is kept: with an earlier row still queued this one goes behind it, and the delivery walk writes both
        // in turn. Written now, it went ahead of a seat's brief queued before the agent drew its box, and the brief
        // then waited behind its turn for ever.
        let behind = !mode_key && meta.send_queue.iter().any(|s| s.status == "queued");
        // Gap rule: nothing is typed behind text in the box, another sender's line waits while the owner types, and
        // his prompt that takes attached messages is joined with them by the delivery walk.
        let gap = !interrupt
            && (self.gap_hold(id, "", sender, submit, &text).is_some()
                || role_skills::due(self, id, submit, &text)
                || sender == "user"
                    && submit
                    && !text.trim().is_empty()
                    && joinable(&text)
                    && self.has_attached(id));
        let ready = interrupt
            || self.send_ready(&meta.id, &snapshot)?
                && self.delivery_open(id, &snapshot)
                && (walking || !next_switch::input_held(self, &meta.id))
                && !waiting
                && !unread
                && !behind
                && !redrawing
                && !gap;
        if mode_key && !ready {
            return Err("agent is not at its composer (busy); shift+tab not queued".into());
        }
        if sender.starts_with("answer:") && (!ready || self.box_edited(id)) {
            return Err("agent_blocked".into());
        }
        let mut send = self.begin_send(
            sender,
            id,
            text,
            keys,
            submit,
            if ready { "attempting" } else { "queued" },
        )?;
        if ready {
            let Some(row) = role_skills::next(self, id, &send.id) else {
                send.status = "queued".into(); // held with its reason, as any other row
                self.finish_send(id, &send.id, &send.status)?;
                return Ok(Reply::Delivery { send });
            };
            let result = self.write_send(id, &row);
            if interrupt && result.is_ok() {
                self.interrupted(id)?;
            }
            // v1a-15: a pasted submit stays attempting until a later tick writes its Enter.
            if result == Ok(true) {
                return Ok(Reply::Delivery { send });
            }
            send.status = if result.is_ok() {
                "delivered"
            } else {
                "failed"
            }
            .into();
            self.finish_send(id, &send.id, &send.status)?;
            result?;
        }
        Ok(Reply::Delivery { send })
    }
    /// An interrupt key reached a Claude session: for a while its screen may end the turn (see `observe`).
    pub(super) fn interrupted(&mut self, id: &str) -> Result<(), String> {
        let finished = self.queue.attention(id).completion_seq;
        let entry = self.entry(id)?;
        if entry.meta.kind == AgentKind::Claude {
            entry.observer.interrupted = Some(waiting::Interrupt::new(finished));
            entry.observer.at_box = None;
            entry.observer.clear_box = true;
        }
        Ok(())
    }
    /// Look 11-17 v3 P3: Claude 2.1.326 puts a prompt stopped before any output back into its input box; the next send
    /// was typed after it and both went as one prompt. The first submit after the core's own interrupt clears the box
    /// (Ctrl+U deletes a line, a second one the line break before it) so only the new message goes in.
    /// shortcut: text the user typed into the terminal between the Stop and this send is cleared too; tell it apart
    /// only if that bites.
    pub(super) fn clear_box_first(&mut self, id: &str) -> Result<(), String> {
        // An automatic line left typed after its dropped Enter is the core's own words; words typed by hand
        // since then (`edited`) are the owner's, and nothing is cleared.
        // Ctrl+U is a request. Only a later empty screen confirms the paste is gone.
        if self.entry(id)?.delivery.left_typed && self.box_empty(id) {
            let delivery = &mut self.entry(id)?.delivery;
            (delivery.left_typed, delivery.uncleared) = (false, false);
        }
        let entry = self.entry(id)?;
        let left = entry.delivery.left_typed && !entry.delivery.input.edited();
        if !std::mem::take(&mut entry.observer.clear_box) && !left {
            return Ok(());
        }
        let rows = box_rows(&entry.observer.screen.text());
        if rows == 0 {
            return Ok(());
        }
        crate::pty::write_seat_text(self.live(id)?, id, &b"\x15".repeat(2 * rows + 1))?;
        let entry = self.entry(id)?;
        entry.delivery.uncleared &= entry.observer.screen.composer_faint(); // grey words are no copy
        entry.delivery.clear_dropped_copy();
        entry.delivery.input = Default::default();
        Ok(())
    }
    /// The composer's words to an ACP agent, which has no terminal to type into: one prompt through the ACP send path
    /// (`send` -> `write_send` -> `acp_send`), as the user's `agent_prompt` is, busy queue and all; the composer's Enter
    /// after them is taken as sent (`held_enter`, the SendKeys arm). `None`: not an ACP agent, or no words (the
    /// terminal path refuses it as before).
    pub(super) fn acp_composer(&mut self, id: &str, text: &str) -> Result<Option<Reply>, String> {
        let plain = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        let words = plain.strip_suffix('\r').unwrap_or(&plain).to_string();
        if self.entry(id)?.acp.is_none() || words.trim().is_empty() {
            return Ok(None);
        }
        let reply = self.send("user", id, words.clone(), vec![], true)?;
        if !plain.ends_with('\r') {
            self.entry(id)?.delivery.held_enter = true;
        }
        self.told(id, &words); // ticket 990, as AgentPrompt
        Ok(Some(reply))
    }
    /// v25-sendkeys: Ctrl+Enter. Ticket 1056: a working Claude takes the text into its running turn (no Esc). For
    /// other kinds, and for an empty Ctrl+Enter, the turn is interrupted with the Stop key (Esc, through Stop's gate)
    /// and the text is then submitted through the ordinary `send`, so it is written once, after the turn unwinds. A kind with no turn to interrupt refuses with
    /// `NO_INTERRUPT` and keeps the queue; a failed Esc returns before any text is written, so nothing is sent twice.
    pub(super) fn steer_now(
        &mut self,
        sender: &str,
        id: &str,
        text: String,
        seen: &[String],
    ) -> Response {
        self.refresh()?;
        self.observe()?;
        let meta = self.entry(id)?.meta.clone();
        // Ticket 286: never into the shell an ended agent left; only the user's own terminal keys go there.
        if !self.entry(id)?.agent_live() || self.close_hold.handoff_stopping.contains(id) {
            return Err("agent is not running".into());
        }
        // A shell has no turn to interrupt; an ACP agent queues the steer row and sends `session/cancel`.
        if meta.kind == AgentKind::Shell {
            return Err(crate::delivery::NO_INTERRUPT.into());
        }
        if self.entry(id)?.acp.is_some() {
            return acp_steer::acp_steer(self, sender, id, text);
        }
        crate::delivery::check_text(meta.kind, &text)?;
        all_read(self, id)?;
        // Nothing to interrupt: the queue already goes in now.
        let snapshot = self.snapshot_session(&meta);
        if !snapshot.attention.working {
            if text.is_empty() {
                return Err("nothing to send now".into()); // an interrupt alone has nothing to break
            }
            return self.send(sender, id, text, vec![], true);
        }
        if crate::delivery::blocked(&snapshot.pending) {
            return Err("agent_blocked".into());
        }
        // Ticket 1056: Claude takes text typed while it works and adds it at its next step (the chat's
        // `queued_command`); the turn goes on, as in Claude Code and Orca. No Esc: the tick writes the text once the
        // input box shows (`steers`), never while a request waits. An interrupt alone still presses Esc below.
        if meta.kind == AgentKind::Claude && !text.is_empty() {
            let reply = self.send(sender, id, text, vec![], true)?;
            if let Reply::Delivery { send } = &reply
                && send.status == "queued"
            {
                self.send_meta.steers.insert(send.id.clone());
            }
            return Ok(reply);
        }
        // Stop's gate: the Esc below answers whatever is focused, so the window must have drawn every request.
        self.key_gate(id, seen)?;
        // The interrupt first, as Claude Code's send-now does; its own Esc refuses when the screen cannot be trusted.
        let esc = self.send(sender, id, String::new(), vec!["esc".into()], false)?;
        if let Reply::Delivery { send } = &esc
            && send.status == "failed"
        {
            return Ok(esc);
        }
        if text.is_empty() {
            return Ok(esc); // an interrupt alone: the agent's own queued input is what goes in now
        }
        // Queued while the turn unwinds, then written once by `flush_delivery` when the agent is at its prompt.
        self.send(sender, id, text, vec![], true)
    }
    // v1b-20: a script widget act (widgets::act) enters the V1A-04 delivery path as `widget:<name>`.
    pub(crate) fn widget_send(
        &mut self,
        name: &str,
        id: &str,
        text: String,
        submit: bool,
        hash: &str,
    ) -> Response {
        // The grant is checked again here, under the lock that also writes: launch preparation can take seconds.
        let sender = format!("widget:{name}");
        self.widget_act_current(&sender, hash)?;
        let reply = self.send(&sender, id, text, vec![], submit)?;
        if let Reply::Delivery { send } = &reply
            && send.status == "queued"
        {
            self.send_meta
                .widget_hashes
                .insert(send.id.clone(), hash.into());
        }
        Ok(reply)
    }
    // v1b-20: an act is sent only while the setting is on and the act grant is the one whose content (`hash`)
    // rendered its text; a re-approval with another template in between refuses it.
    pub(super) fn widget_act_current(&self, sender: &str, hash: &str) -> Result<(), String> {
        let name = sender.strip_prefix("widget:").unwrap_or_default();
        let proof = crate::approval::check(&self.home, name)
            .ok()
            .filter(|p| {
                p.level() == crate::approval::Level::Act
                    // v1b-22: the setting and [act] rule per kind
                    && match p.manifest().kind.as_str() {
                        "web" => self.settings.web_widgets, // v1b-22: a web widget has no [act] table
                        _ => self.settings.script_widgets && p.manifest().act.is_some(),
                    }
            })
            .ok_or("act grant changed before the send; nothing sent")?;
        if proof.hash() != hash {
            return Err(crate::widgets::act::CHANGED.into());
        }
        Ok(())
    }
    /// v1a-15: `Ok(true)` when the text is written and its Enter is pending.
    pub(super) fn write_send(
        &mut self,
        id: &str,
        send: &role_skills::Headed,
    ) -> Result<bool, String> {
        let send: &crate::delivery::Send = send;
        if self.entry(id)?.acp.is_some() {
            return self.acp_send(id, send).map(|()| false); // V2-4a
        }
        self.entry(id)?.delivery.submitted = None; // new words or keys (an interrupt) are on their way into the box
        if send.submit && !send.content.is_empty() {
            self.clear_box_first(id)?;
            self.entry(id)?.delivery.clear_dropped_copy(); // pasted over, an Enter now sends this paste as well
        } else if !send.content.is_empty() {
            // Words typed without Enter join the core's dropped copy: the box is no longer only the core's own, so a
            // later send waits for them (`gap_hold`) and never clears them.
            self.entry(id)?.delivery.left_typed = false;
        }
        let mut bytes = send.content.as_bytes().to_vec();
        for key in &send.keys {
            bytes.extend(key_bytes(key)?);
        }
        let entry = self.entry(id)?;
        let restricted = send.sender != "user" && entry.meta.kind == AgentKind::Claude;
        // v1a-15: an agent with bracketed paste on gets the text as one paste and Enter as a later write, so
        // a long text is not taken as a paste that swallows the Enter. check_text refuses ESC and C1 controls,
        // so the text cannot end the paste early.
        let paste = send.submit
            && entry.meta.kind != AgentKind::Shell
            && entry.pty.as_ref().is_some_and(Pty::bracketed_paste);
        // A wholly faint box row is the agent's suggestion (Claude's `/compact` after a turn), not typed words. Read as
        // typed, the suggestion and another session's line were refused together as a slash command. So for a pasted
        // line with shown words the row reads as empty; its Enter then goes only once the box shows the paste, and is
        // dropped otherwise (`over_suggestion`). A bare Enter may take the suggestion, combining marks alone draw no
        // word, and a partly faint row holds typed words: all keep the row as it reads. The owner's own send is never
        // refused for the row, so it keeps it too.
        let screen = entry.observer.screen.text();
        let faint_row = entry.observer.screen.composer_row().filter(|_| {
            restricted
                && paste
                && entry.observer.screen.composer_faint()
                && send.content.chars().any(crate::delivery::visible_non_space)
        });
        let over_suggestion = faint_row.is_some();
        let screen = match faint_row {
            Some(at) => suggestion_cleared(&screen, at),
            None => screen,
        };
        let input = entry
            .delivery
            .input
            .prepare(&screen, send, restricted, paste)?;
        if paste {
            let typed = entry.delivery.input.prepare(
                &screen,
                &crate::delivery::Send {
                    submit: false,
                    ..send.clone()
                },
                restricted,
                paste,
            )?;
            let bytes = [b"\x1b[200~", &bytes[..], b"\x1b[201~"].concat();
            let pty = self.live(id)?;
            let offset = pty.end();
            if let Err(error) = crate::pty::write_seat_text(pty, id, &bytes) {
                // A partial write must not leave the agent inside the paste; best effort, the send fails anyway.
                let _ = crate::pty::write_seat_text(pty, id, b"\x1b[201~");
                self.entry(id)?.delivery.input.mark_uncertain();
                return Err(error);
            }
            let delivery = &mut self.entry(id)?.delivery;
            delivery.input = typed;
            delivery.pending_enter = Some(PendingEnter {
                send: send.id.clone(),
                input,
                offset,
                written: std::time::Instant::now(),
                last: offset,
                quiet: std::time::Instant::now(),
                held: false,
                over_suggestion,
            });
            return Ok(true);
        }
        if send.submit {
            bytes.push(b'\r');
        }
        // Read before the write, whose echo is output too.
        let waiting = self.live(id)?.end() == 0;
        // Loose words or keys are a hand's (`send-keys`); a prompt is the core's own write.
        if let Err(error) = self.write_input(id, &bytes, !send.submit) {
            self.entry(id)?.delivery.input.mark_uncertain();
            return Err(error);
        }
        // The line waits in the terminal's input (written once, never again); the shell starts now and
        // reads it.
        if let Some(go) = self.size_waits.remove(id)
            && waiting
        {
            // create_new: never opens what is already there (a FIFO would block this open under the registry lock,
            // a symlink would be followed); anything already there ends the wait the same way.
            let _ = fs::OpenOptions::new().write(true).create_new(true).open(go);
        }
        self.entry(id)?.delivery.input = input;
        if send.submit && send.keys.is_empty() {
            self.entered(id, &send.id, &send.content, false);
        }
        if self.entry(id)?.meta.kind != AgentKind::Shell
            && (send.submit || send.keys.iter().any(|k| k.eq_ignore_ascii_case("enter")))
        {
            let seq = self.queue.attention(id).completion_seq;
            let entry = self.entry(id)?;
            let incarnation = deliver::incarnation_of(entry);
            entry
                .delivery
                .mark_inflight(seq, Some(send.id.clone()), incarnation);
        }
        Ok(false)
    }
    pub(super) fn agent_keys(
        &mut self,
        sender: &str,
        id: &str,
        keys: Vec<String>,
        enabled: bool,
    ) -> Response {
        self.refresh()?;
        self.observe()?;
        self.touch_input(id); // ticket 992: keys from any caller may change the input box
        // ORCH-2 K3 step 5: a raw Shift+Tab walks Claude's mode cycle past any ceiling; a capped session (child,
        // core-started `no_mcp`, or read-only launch/seat) changes its mode only through `set_mode`.
        if self.claude_mode_capped(id) && keys.iter().any(|k| k.eq_ignore_ascii_case("shift+tab")) {
            return Err(
                "caps_escalation_denied: change this session's mode from its mode list".into(),
            );
        }
        // V2-4a: an ACP agent has no screen: keys never answer its items (Esc cancels the turn).
        if self.entry(id)?.acp.is_some() {
            return self.send(sender, id, String::new(), keys, false);
        }
        all_read(self, id)?; // v1a-19 r2
        let decision = self
            .queue
            .items()
            .into_iter()
            .find(|p| {
                p.session_id == id
                    && matches!(
                        p.kind,
                        queue::Kind::Dialog | queue::Kind::Permission | queue::Kind::Question
                    )
            })
            // V2-8e; the owner's own keys are the owner's yes, whatever the session read from outside.
            .map(|d| match sender {
                "user" => queue::Decision {
                    after_reading: None,
                    ..self.annotated(d)
                },
                _ => self.annotated_for(sender, d),
            });
        if let Some(item) = decision {
            let answer =
                if keys.len() == 1 && matches!(keys[0].to_lowercase().as_str(), "esc" | "escape") {
                    queue::Answer::Deny
                } else {
                    let index = item
                        .choices
                        .iter()
                        .position(|c| c.keys == keys && !c.changes_settings)
                        .ok_or("agent_blocked: unverified answer keys")?;
                    if item.kind == queue::Kind::Permission {
                        // v1b-12: one rule, queue::Choice::allows_once (changes_settings is excluded above).
                        if !item.choices[index].allows_once() {
                            return Err("permission requires verified allow_once or Esc".into());
                        }
                        queue::Answer::AllowOnce
                    } else {
                        queue::Answer::Choose { index }
                    }
                };
            crate::grants::check_answer(&item, &answer, enabled)?;
            let send = self.begin_send(sender, id, String::new(), keys, false, "attempting")?;
            let result = self.answer(&item.id, answer, false);
            self.finish_send(
                id,
                &send.id,
                if result.is_ok() {
                    "delivered"
                } else {
                    "failed"
                },
            )?;
            return result;
        }
        // An Esc or Ctrl+C cancels the due Enter's row (`send_inner`): its sender hears of it.
        let due = self.entry(id)?.delivery.pending_enter.as_ref();
        if let Some(send) = due.map(|p| p.send.clone()).filter(|_| interrupt_key(&keys)) {
            super::room::tell_failure(self, id, &send, "hand", true);
        }
        self.send(sender, id, String::new(), keys, false)
    }
}

/// `Sessions::current` for a message, an answer or a key: the redraw after a takeover alone refuses none of them. A
/// message waits for its end in the queue.
pub(super) fn all_read(sessions: &mut Sessions, id: &str) -> Result<(), String> {
    if sessions.entry(id)?.observer.only_redraws() {
        return Ok(());
    }
    sessions.current(id)
}
pub(super) fn interrupt_key(keys: &[String]) -> bool {
    matches!(keys, [k] if matches!(k.to_ascii_lowercase().as_str(), "esc" | "escape" | "ctrl+c"))
}
/// ticket 115: any key that resolves to a bare Esc byte (`esc`, `escape`, inside a longer send); arrows only start with one.
pub(super) fn has_bare_esc(keys: &[String]) -> Result<bool, String> {
    for key in keys {
        if key_bytes(key)? == [27] {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn key_bytes(key: &str) -> Result<Vec<u8>, String> {
    Ok(match key.to_ascii_lowercase().as_str() {
        "enter" => b"\r".to_vec(),
        "esc" | "escape" => vec![27],
        "tab" => vec![9],
        "backspace" => vec![127],
        "up" => b"\x1b[A".to_vec(),
        "down" => b"\x1b[B".to_vec(),
        "right" => b"\x1b[C".to_vec(),
        "left" => b"\x1b[D".to_vec(),
        "ctrl+c" => vec![3],
        "ctrl+d" => vec![4],
        "ctrl+space" => vec![0],
        "shift+left" => b"\x1b[1;2D".to_vec(),
        "shift+right" => b"\x1b[1;2C".to_vec(),
        "shift+tab" => b"\x1b[Z".to_vec(), // CHAT-PERMCHIP: Claude's permission-mode cycle
        // Lane w102: a choice's number (docs/cli.md names `1`), so send-keys answers a start question send-text holds for.
        d @ ("0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") => d.as_bytes().to_vec(),
        _ => return Err(format!("unsupported key: {key}")),
    })
}

/// `typed` for a line a plugin's check changed: the room's copy names the plugin (`changed_by`).
pub(super) fn typed_changed(
    sessions: &mut Sessions,
    sender: &str,
    id: &str,
    text: &str,
    by: crate::room::By,
    send: Option<String>,
    changed: Option<String>,
) {
    if sender == id || !sessions.entries.contains_key(sender) {
        return;
    }
    let Some(room) = sessions
        .room_project(id)
        .filter(|r| sessions.room_project(sender).as_ref() == Some(r))
    else {
        return;
    };
    let line = String::from_utf8_lossy(&crate::logs::mask(text.trim().as_bytes())).into_owned();
    let cut: String = line.chars().take(2000).collect();
    let body = if cut.len() < line.len() {
        cut + "…"
    } else {
        cut
    };
    if let Err(e) = crate::room::Log::open(&sessions.home, &room)
        .changed_by(changed)
        .typed(sender, id, body, by, send)
    {
        crate::digest::faults::record(
            &sessions.home,
            crate::digest::faults::Place::Room,
            format_args!("typed line not kept in the room: {e}"),
        );
    }
}

/// Ticket 1002 lane 1 (Fable check M5d): agent-sent text never opens a locked seat's bash mode (`!`), a slash
/// command, a memory line or a background run. Shared by `send_inner` and `acp_steer`.
pub(super) fn check_home_lock_prefix(
    sender: &str,
    home_lock: bool,
    text: &str,
) -> Result<(), String> {
    if sender != "user" && home_lock && text.trim_start().starts_with(['!', '/', '#', '&']) {
        return Err("text for the chief of staff's seat may not start with ! / # or &".into());
    }
    Ok(())
}

/// CHAT-PERMCHIP: Shift+Tab cycles Claude's permission mode (it can reach bypass), so only the user's own click
/// presses it, and only into Claude; every other key keeps today's rule.
pub(super) fn check_key(sender: &str, kind: AgentKind, key: &str) -> Result<(), String> {
    key_bytes(key)?;
    if key.eq_ignore_ascii_case("shift+tab") && (sender != "user" || kind != AgentKind::Claude) {
        return Err(format!("unsupported key: {key}"));
    }
    Ok(())
}

/// Interrupted sends are never replayed: every queued or attempting send is logged as canceled
/// and its tracked parent-wake provenance is cleared.
pub(super) fn cancel_queue(home: &Path, entry: &mut Entry) {
    entry.delivery.wake_keys.clear();
    for mut send in entry.meta.send_queue.drain(..) {
        let _ = task_answers::end(home, &send.id, false);
        send.status = "canceled".into();
        entry.meta.send_log.push(send);
    }
}
/// Keeps the newest rows; callers that order by time sort first.
pub(super) fn cap_log(log: &mut crate::delivery::SendLog) {
    let excess = log.len().saturating_sub(crate::delivery::SEND_LOG_LIMIT);
    // Only a log over the limit is changed: a change copies a log that a snapshot still shares.
    if excess > 0 {
        log.drain(..excess);
    }
}

/// A send that reached a final status, taken out of `meta`'s queue by the caller, goes to the same session's log and
/// its widget hash is dropped (v1b-20). The one retire step of `mark_send` and the exit cancel (ticket 300).
pub(super) fn retire_send(
    meta: &mut Session,
    widget_hashes: &mut BTreeMap<String, String>,
    mut send: crate::delivery::Send,
    status: &str,
) {
    send.status = status.into();
    widget_hashes.remove(&send.id);
    // Allocate the bounded buffer up front on the first retired send instead of doubling through intermediate
    // sizes, which leaves freed slabs dirty in macOS xzone.
    let limit = crate::delivery::SEND_LOG_LIMIT;
    let log: &mut Vec<crate::delivery::Send> = &mut meta.send_log;
    let over = (log.len() + 1).saturating_sub(limit);
    log.drain(..over);
    if log.capacity() < limit {
        log.reserve_exact(limit - log.len());
    }
    log.push(send);
}
/// `screen` (a `Screen::text`) with line `at`, the input box row, cut to its mark: the box read as empty. Only when that
/// row is also the one `Input::prepare` reads. An indented mark below it can still hold a command.
pub(super) fn suggestion_cleared(screen: &str, at: usize) -> String {
    let mut lines: Vec<&str> = screen.lines().collect();
    if let Some((row, text)) = crate::delivery::input_row(screen)
        && row == at
        && lines[at].starts_with(['❯', '›', '>'])
    {
        lines[at] = &lines[at][..lines[at].len() - text.len()];
        return lines.join("\n");
    }
    screen.into()
}

pub(super) fn handle_chat_knock(sessions: &mut Sessions, chat: ChatReq) -> Response {
    match chat {
        ChatReq::Typing { id } => {
            sessions.entry(&id)?.delivery.mark_typing(TYPING_QUIET);
            Ok(Reply::Ack)
        }
        ChatReq::SendNow { id, send } => sessions.knock_choice(&id, &send, Knock::Now),
        ChatReq::SendLater { id, send } => sessions.knock_choice(&id, &send, Knock::Later),
        ChatReq::SendAttach { id, send } => sessions.knock_choice(&id, &send, Knock::Attach),
        ChatReq::SendDetach { id, send } => sessions.knock_choice(&id, &send, Knock::Detach),
        ChatReq::Direct { id, on } => {
            let entry = sessions.entry(&id)?;
            if on {
                entry.delivery.direct_until = Some(std::time::Instant::now() + DIRECT_QUIET);
            } else if entry.delivery.direct_until.take().is_some() {
                sessions.home_drafts.home_ask.insert(id); // what he left in the box comes home once he stops
            }
            Ok(Reply::Ack)
        }
        ChatReq::DraftTaken { id, at } => sessions.draft_taken(&id, at),
        ChatReq::DraftPutBack { id, words } => sessions.draft_put_back(&id, words),
        ChatReq::TakeBack { id } => sessions.take_back(&id),
        ChatReq::DiffList { .. } | ChatReq::DiffFile { .. } => {
            Err("diff requests run outside the registry lock".into())
        }
        ChatReq::ImagePut { .. } => Err("image uploads run outside the registry lock".into()),
        ChatReq::ChatPage { .. }
        | ChatReq::HandoffPreview { .. }
        | ChatReq::HandoffSend { .. }
        | ChatReq::Subagents { .. }
        | ChatReq::SessionContext { .. }
        | ChatReq::SteerNow { .. }
        | ChatReq::CancelSend { .. }
        | ChatReq::SendText { .. }
        | ChatReq::SendKeys { .. } => Err(format!(
            "unexpected chat request `{}` in knock handler",
            chat.op_name()
        )),
    }
}

/// Owner prompt handler extracted from `Sessions::handle`: queues behind a terminal dialog instead
/// of refusing with `agent_blocked`.
pub(super) fn handle_agent_prompt(sessions: &mut Sessions, id: &str, text: String) -> Response {
    // The owner's words to a session waiting at a terminal start question (e.g. folder trust) are
    // kept in the queue rather than refused: typing them now would answer the question, so they go
    // once the dialog is answered. Non-owner prompts are still refused.
    let reply = match sessions.send("user", id, text.clone(), vec![], true) {
        Err(e)
            if CoreRefusalCode::parse(&e) == Some(CoreRefusalCode::AgentBlocked)
                && sessions
                    .queue
                    .items_of(id)
                    .iter()
                    .any(|item| item.kind == queue::Kind::Dialog) =>
        {
            Reply::Delivery {
                send: sessions.begin_send("user", id, text.clone(), vec![], true, "queued")?,
            }
        }
        sent => sent?,
    };
    // A sub-bot's lead learns what the user said to it, without the package the core put in front.
    sessions.told(id, crate::ledger::package::own_words(&text));
    Ok(reply)
}

/// Explicit cancellation of a queued send row.
pub(super) fn handle_cancel_send(sessions: &mut Sessions, id: &str, send: &str) -> Response {
    let row = sessions
        .entry(id)?
        .meta
        .send_queue
        .iter()
        .find(|s| s.id == send)
        .ok_or("send not found")?;
    if row.status != "queued" {
        return Err("send is not queued".into());
    }
    // A prompt canceled after a dropped Enter needed human intervention (counted once).
    if (sessions.send_meta.drops.contains_key(send) || sessions.send_meta.retried.contains(send))
        && !sessions.send_meta.spent.contains(send)
    {
        crate::record::count(&sessions.home, false, false, true);
    }
    sessions.finish_send(id, send, "canceled")?;
    if let Some(acp) = sessions.entries.get_mut(id).and_then(|e| e.acp.as_mut()) {
        acp.steer_drop(send);
    }
    Ok(Reply::Ack)
}

/// Only an intact queued paste can be cleared inline. Take Back covers other senders,
/// while a dropped owner paste must match the specific row we still track.
fn replaceable_copy(sessions: &Sessions, id: &str) -> bool {
    let entry = &sessions.entries[id];
    let Some(copy) = &entry.delivery.dropped_copy else {
        return sessions
            .taken_back_row(id)
            .is_some_and(|row| !sessions.send_meta.clean_wait.contains_key(&row));
    };
    if !entry.delivery.left_typed
        || entry.observer.behind
        || entry.delivery.input.edited()
        || copy.hand_typed.as_deref() != Some("")
        || sessions.send_meta.clean_wait.contains_key(&copy.send_id)
    {
        return false;
    }
    let shown = box_text(&entry.observer.screen.text(), entry.meta.kind);
    entry.meta.send_queue.iter().any(|row| {
        row.id == copy.send_id
            && row.sender == "user"
            && row.status == "queued"
            && shown.as_deref() == Some(row.content.as_str())
    })
}

/// Composer-mode gate for `SendText`: handles ACP, dialogs, pending Enters, and gap-rule queuing.
/// Returns `Ok(Some(reply))` when the text was handled or queued without writing raw PTY bytes.
fn composer_send_text(
    sessions: &mut Sessions,
    id: &str,
    text: &str,
    seen: &[String],
) -> Result<Option<Reply>, String> {
    sessions.composer_live(id)?;
    // An ACP agent has no terminal: one prompt path.
    if let Some(reply) = sessions.acp_composer(id, text)? {
        return Ok(Some(reply));
    }
    // Typed into a start question or pending request, the text's Enter would answer it; hold in
    // the queue and deliver once the input box is back.
    if sessions.dialog_on_screen(id)? {
        let stripped = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        // Validate size before queueing so an oversized row is never written to sessions.json.
        crate::delivery::check_text(sessions.entry(id)?.meta.kind, &stripped)?;
        sessions.begin_send("user", id, stripped, vec![], true, "queued")?;
        sessions.entry(id)?.delivery.held_enter = true;
        return Ok(Some(Reply::Ack));
    }
    sessions.key_gate(id, seen)?;
    // The core already pasted a line here and its Enter is pending: typing now would glue the
    // owner's words onto that line and submit both as one message, so queue them after it.
    if sessions.entry(id)?.delivery.pending_enter.is_some() {
        let stripped = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        crate::delivery::check_text(sessions.entry(id)?.meta.kind, &stripped)?;
        sessions.begin_send("user", id, stripped, vec![], true, "queued")?;
        sessions.entry(id)?.delivery.held_enter = true;
        return Ok(Some(Reply::Ack));
    }
    // The user's messages go in in order, but newer ones pass one that was stopped or had its Enter dropped.
    let (queue, sends) = (&sessions.entries[id].meta.send_queue, &sessions.send_meta);
    let row = queue.iter().any(|s| {
        let passed = sends.spent.contains(&s.id) || sends.drops.contains_key(&s.id);
        s.sender == "user" && s.status == "queued" && !passed
    });
    // UX-MID-01 §5.3: hold composer text before raw paste while a model switch is due or applying, or while the agent
    // draws its screen again after a takeover. Also while a resumed agent has written nothing yet: it may still set its
    // terminal up, which throws away what was typed.
    let entry = sessions.entry(id)?;
    let undrawn = !entry.meta.resumed_from.is_empty()
        && matches!(entry.meta.kind, AgentKind::Claude | AgentKind::Codex)
        && entry.observer.silent_since.is_some();
    let redraws = entry.observer.only_redraws();
    if row || undrawn || redraws || next_switch::input_held(sessions, id) {
        let plain = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        let words = plain.strip_suffix('\r').unwrap_or(&plain).to_string();
        if !words.trim().is_empty() {
            crate::delivery::check_text(sessions.entry(id)?.meta.kind, &words)?;
            sessions.begin_send("user", id, words, vec![], true, "queued")?;
            if !plain.ends_with('\r') {
                sessions.entry(id)?.delivery.held_enter = true;
            }
            return Ok(Some(Reply::Ack));
        }
        sessions.current(id)?; // an Enter alone, as in `composer_enter_gate`
    }
    // Gap rule: nothing is typed behind text in the agent's box, and a prompt with attached
    // messages is joined with them by the delivery walk.
    let plain = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
    let words = plain.strip_suffix('\r').unwrap_or(&plain).to_string();
    if !words.trim().is_empty()
        && (sessions.owner_text(id)
            || sessions.unread_copy(id) && !replaceable_copy(sessions, id)
            || joinable(&words) && sessions.has_attached(id)
            || role_skills::due(sessions, id, true, &words))
    {
        crate::delivery::check_text(sessions.entry(id)?.meta.kind, &words)?;
        sessions.begin_send("user", id, words, vec![], true, "queued")?;
        if !plain.ends_with('\r') {
            sessions.entry(id)?.delivery.held_enter = true;
        }
        return Ok(Some(Reply::Ack));
    }
    sessions.entry(id)?.delivery.held_enter = false;
    sessions.clear_box_first(id)?;
    Ok(None)
}

const ACP_NO_TERMINAL: &str =
    "an ACP agent has no terminal: send words, or use send-keys <id> esc to stop its turn";

/// Non-composer `SendText` on an ACP session (§5.6): one `send-text` is one whole prompt,
/// `\x1b` alone stops a running turn (`Ack` at rest), terminal reports are `Ack` no-ops,
/// and blank/control text returns a clear error instead of `session is not running`.
fn acp_send_text(sessions: &mut Sessions, id: &str, text: &str) -> Response {
    let entry = sessions.entry(id)?;
    if !entry.agent_live() || entry.acp.is_none() {
        return Err("agent is not running".into());
    }
    if terminal_report(text) {
        return Ok(Reply::Ack);
    }
    if text == "\x1b" {
        let prompting = entry.acp.as_ref().is_some_and(crate::acp::Acp::prompting);
        if !prompting {
            return Ok(Reply::Ack);
        }
        return sessions.send("user", id, String::new(), vec!["esc".into()], false);
    }
    let plain = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
    let words = plain.strip_suffix('\r').unwrap_or(&plain).to_string();
    if words.trim().is_empty() || crate::delivery::check_text(AgentKind::Acp, &words).is_err() {
        return Err(ACP_NO_TERMINAL.into());
    }
    let reply = sessions.send("user", id, words.clone(), vec![], true)?;
    sessions.entry(id)?.delivery.held_enter = !plain.ends_with('\r');
    sessions.told(id, &words);
    Ok(reply)
}

/// Non-composer `SendKeys` on an ACP session (§5.6): `esc`/`ctrl+c` stops a running turn,
/// `enter` alone right after `send-text` consumes `held_enter` (`Ack`), any other key errors clearly.
fn acp_send_keys(sessions: &mut Sessions, id: &str, keys: &[String]) -> Response {
    let entry = sessions.entry(id)?;
    if !entry.agent_live() || entry.acp.is_none() {
        return Err("agent is not running".into());
    }
    if interrupt_key(keys) {
        let prompting = entry.acp.as_ref().is_some_and(crate::acp::Acp::prompting);
        if !prompting {
            return Ok(Reply::Ack);
        }
        return sessions.send("user", id, String::new(), keys.to_vec(), false);
    }
    if matches!(keys, [k] if k.eq_ignore_ascii_case("enter"))
        && std::mem::take(&mut sessions.entry(id)?.delivery.held_enter)
    {
        return Ok(Reply::Ack);
    }
    Err(ACP_NO_TERMINAL.into())
}

/// Raw terminal / composer `SendText` handler extracted from `Sessions::handle`.
pub(super) fn handle_send_text(
    sessions: &mut Sessions,
    id: String,
    text: String,
    seen: Vec<String>,
    composer: bool,
) -> Response {
    // Enter or a letter in an open model picker would save a default model; raw terminal input and
    // blank composer text are refused while a switch is applying (non-empty composer text is held
    // in `composer_send_text`).
    let composer_words = composer
        && !text
            .replace("\x1b[200~", "")
            .replace("\x1b[201~", "")
            .trim()
            .is_empty();
    if (sessions.entry(&id)?.switch.is_some() || next_switch::is_applying(sessions, &id))
        && !composer_words
        && text != "\x1b"
    {
        return Err("model switch in progress".into());
    }
    // Nothing is typed while a mode walk passes through modes the owner did not pick.
    if sessions.walk_hold(&id) && text != "\x1b" {
        return Err(MODE_BUSY.into());
    }
    sessions.check_send_text_caps(&id, &text)?;
    sessions.lead_enter(&id, &text)?;
    if composer && let Some(reply) = composer_send_text(sessions, &id, &text, &seen)? {
        return Ok(reply);
    }
    if !composer && sessions.entry(&id)?.meta.kind == AgentKind::Acp {
        return acp_send_text(sessions, &id, &text);
    }
    // Terminal reports (focus, mouse, device/mode answers) are not user input and must not mark
    // the input box as hand-edited (otherwise focus reports block automatic wake lines).
    let report = terminal_report(&text);
    if report && sessions.report_held(&id, &text)? {
        return Ok(Reply::Ack);
    }
    if !report && !composer && !text.ends_with('\r') {
        // A key in the terminal means the owner is typing there.
        sessions.entry(&id)?.delivery.mark_typing(TYPING_QUIET);
    }
    if !report
        && !composer
        && let Some(until) = sessions.entry(&id)?.delivery.direct_until.as_mut()
    {
        // Keys in Type-in-terminal mode keep it active.
        *until = std::time::Instant::now() + DIRECT_QUIET;
    }
    if !report && text.ends_with('\r') {
        // Owner's Enter releases a queued Later after its turn.
        sessions.owner_submitted(&id);
    }
    let uncertain = !report && hand_edits(sessions.entry(&id)?.meta.kind);
    if !report {
        let delivery = &mut sessions.entry(&id)?.delivery;
        // The box holds the user's own words from here; nothing in it should be cleared as core's.
        delivery.submitted = None;
        delivery.left_typed = false;
        if uncertain {
            delivery.input.mark_uncertain();
        }
        // Track plain text typed while a dropped copy may sit in the box; non-plain input or
        // text exceeding `SEND_LIMIT` makes the box unprovable.
        delivery.record_hand_typed(&text);
    }
    // If the write fails after marking uncertain, bytes may have landed partway so the window must not re-type.
    sessions.live(&id)?;
    sessions
        .write_input(&id, text.as_bytes(), true)
        .map_err(|error| typed_error(error, uncertain))?;
    if text.ends_with('\r') {
        let entry = sessions.entry(&id)?;
        if hand_edits(entry.meta.kind) {
            entry.delivery.input = Default::default();
        }
        // His Enter sent the box, including any dropped copy that was there.
        entry.delivery.clear_dropped_copy();
        entry.delivery.uncleared = false;
    }
    if !report {
        sessions.touch_input(&id);
    }
    if composer {
        // Strip bracketed-paste wrappers so the room log records plain composer words.
        sessions.entry(&id)?.delivery.composed =
            Some(text.replace("\x1b[200~", "").replace("\x1b[201~", ""));
    }
    Ok(Reply::Ack)
}

/// Composer-mode gate for `SendKeys`: returns `Ok(true)` when the follow-up Enter was already held
/// by a queued send and no raw bytes should be written.
fn composer_enter_gate(
    sessions: &mut Sessions,
    id: &str,
    data: &[u8],
    seen: &[String],
) -> Result<bool, String> {
    sessions.composer_live(id)?;
    // The composer's follow-up Enter takes the same gate; the flag never widens past one Enter.
    if data != b"\r" {
        return Err("composer gate: only a single enter".into());
    }
    // The Enter of a text the core queued goes with it; never let it answer a question.
    if std::mem::take(&mut sessions.entry(id)?.delivery.held_enter) {
        return Ok(true);
    }
    // An Enter alone does not wait for the redraw after a takeover: the screen may lack the question it would answer.
    if sessions.entry(id)?.observer.only_redraws() {
        sessions.current(id)?;
    }
    if let Err(reason) = sessions.key_gate(id, seen) {
        let entry = sessions.entry(id)?;
        // A stale screen cannot prove Ctrl+U will miss a dialog; a hook can also queue a request
        // before its dialog draws.
        if entry.observer.behind || entry.observer.screen.detect(entry.meta.kind).is_some() {
            return Err(format!(
                "{reason}; current line not cleared: a dialog is focused or the screen is not current"
            ));
        }
        // Ctrl+U clears only the cursor line, so earlier pasted lines can remain.
        crate::pty::write_seat_text(sessions.live(id)?, id, b"\x15")
            .map_err(|error| format!("{reason}; current line could not be cleared: {error}"))?;
        sessions.entry(id)?.delivery.input.mark_uncertain();
        return Err(format!("{reason}; current line cleared"));
    }
    // After the key gate (which clears a line typed before an unseen request): on a permission
    // prompt this Enter would pick its first option.
    if sessions.dialog_on_screen(id)? {
        return Err("agent_blocked: a question is on the screen; answer it first".into());
    }
    Ok(false)
}

/// Raw terminal / composer `SendKeys` handler extracted from `Sessions::handle`.
pub(super) fn handle_send_keys(
    sessions: &mut Sessions,
    id: String,
    keys: Vec<String>,
    seen: Vec<String>,
    composer: bool,
) -> Response {
    // Up arrow can recall an old prompt into the box, so mark input touched.
    sessions.touch_input(&id);
    if let Some(entry) = sessions.entries.get_mut(&id) {
        // A user key (e.g. Stop putting a stopped prompt back in the box) invalidates submit watch.
        entry.delivery.submitted = None;
    }
    // Shift+Tab changes a mode, so even the owner's raw keys take the one gate.
    if keys.iter().any(|k| k.eq_ignore_ascii_case("shift+tab")) {
        return sessions.agent_keys("user", &id, keys, true);
    }
    let is_esc = matches!(keys.as_slice(), [k] if k.eq_ignore_ascii_case("esc"));
    let held_enter = (composer || sessions.entry(&id)?.meta.kind == AgentKind::Acp)
        && matches!(keys.as_slice(), [k] if k.eq_ignore_ascii_case("enter"))
        && sessions.entry(&id)?.delivery.held_enter;
    if (sessions.entry(&id)?.switch.is_some() || next_switch::is_applying(sessions, &id))
        && !is_esc
        && !held_enter
    {
        return Err("model switch in progress".into());
    }
    if sessions.walk_hold(&id) && !is_esc {
        return Err(MODE_BUSY.into());
    }
    if !composer && sessions.entry(&id)?.meta.kind == AgentKind::Acp {
        return acp_send_keys(sessions, &id, &keys);
    }
    let mut data = Vec::new();
    for key in &keys {
        data.extend(key_bytes(key)?);
    }
    // Stop is a lone Esc; one sent before a dialog's snapshot would answer that dialog (deny).
    if has_bare_esc(&keys)? && sessions.entry(&id)?.switch.is_none() {
        sessions.key_gate(&id, &seen)?;
    }
    if composer && composer_enter_gate(sessions, &id, &data, &seen)? {
        return Ok(Reply::Ack);
    }
    let uncertain = hand_edits(sessions.entry(&id)?.meta.kind);
    if uncertain {
        sessions.entry(&id)?.delivery.input.mark_uncertain();
    }
    // A key other than Enter (arrow, backspace, etc.) edits the box in ways not followed.
    if data != b"\r" {
        sessions.entry(&id)?.delivery.invalidate_hand_typed();
    }
    sessions.live(&id)?;
    sessions
        .write_input(&id, &data, true)
        .map_err(|error| typed_error(error, uncertain))?;
    if interrupt_key(&keys) {
        sessions.interrupted(&id)?;
    }
    if data.ends_with(b"\r") {
        let entry = sessions.entry(&id)?;
        if hand_edits(entry.meta.kind) {
            entry.delivery.input = Default::default();
        }
        // His Enter sent the box, including any dropped copy that was there.
        entry.delivery.clear_dropped_copy();
        entry.delivery.uncleared = false;
    }
    if data.ends_with(b"\r") {
        // Owner's Enter releases a queued Later after its turn.
        sessions.owner_submitted(&id);
    }
    // The composer's Enter sends what it typed: a sub-bot's lead learns it in one line.
    if composer && let Some(text) = sessions.entry(&id)?.delivery.composed.take() {
        sessions.submitted(&id, &text, true);
        sessions.told(&id, &text);
    }
    Ok(Reply::Ack)
}

/// `finish_send` without its save, for callers that save once after many rows.
pub(super) fn mark_send(
    sessions: &mut Sessions,
    id: &str,
    send: &str,
    status: &str,
) -> Result<(), String> {
    // An answer goes in once or never: it does not wait in the queue again.
    let again = status == "queued" && send.starts_with("answer-");
    let status = if again { "canceled" } else { status };
    let asked = status == "delivered" && sessions.entries.get(id).is_some_and(|e| e.acp.is_some());
    // These end their answer later: an ACP agent by its first sign, a written Enter by its contract.
    if status != "attempting" && !asked && !deliver::has_contract(&sessions.home, send) {
        let _ = task_answers::finish(sessions, send, false);
    }
    if status == "attempting" {
        // The queued prompt goes into the box now (not at "delivered", when its turn may already run).
        sessions.touch_input(id);
    }
    let attention = sessions.queue.attention(id);
    // A row whose Enter was dropped before went again by the core's own hand; one the core gave up
    // on (`spent`) was counted as needing a person then.
    let dropped =
        sessions.send_meta.drops.contains_key(send) || sessions.send_meta.retried.contains(send);
    let spent = sessions.send_meta.spent.contains(send);
    let entry = sessions.entries.get_mut(id).ok_or("session not found")?;
    let meta = &mut entry.meta;
    let index = meta
        .send_queue
        .iter()
        .position(|s| s.id == send)
        .ok_or("send not found")?;
    if !matches!(status, "queued" | "attempting") {
        let mut row = meta.send_queue.remove(index);
        if asked {
            sessions.schedules.submitted(send, row.completion_seq);
        }
        let headed = sessions.send_meta.role_rows.remove(send);
        if status == "delivered" {
            role_skills::went(meta, &row);
        } else if headed {
            // Sent again from the log, it is the sender's own words.
            row.content = crate::library::role_skills::without_head(&row.content).into();
        }
        entry.delivery.wake_keys.remove(send);
        let review_delivery = row.sender == CORE && status == "delivered";
        if row.sender == CORE && !review_delivery {
            crate::ledger::round::failed(&crate::ledger::Ledger::open(&sessions.home), id, send);
        }
        let agent = row.sender != "user";
        let owner_sent = !agent && row.submit && status == "delivered";
        let ended = deliver::Ended::of(&row);
        retire_send(meta, &mut sessions.send_meta.widget_hashes, row, status);
        if status == "delivered" {
            super::room::line_delivered(sessions, send);
        }
        if review_delivery {
            crate::ledger::round::delivered(&crate::ledger::Ledger::open(&sessions.home), id, send);
        }
        // Record delivery time in the room's cursors.json (never onto the send row, so older cores
        // do not reject an unknown key).
        if agent
            && status == "delivered"
            && let Some(room) = sessions.room_project(id)
            && let Err(e) =
                crate::room::Log::open(&sessions.home, &room).reached(&[send.to_string()])
        {
            crate::digest::faults::record(
                &sessions.home,
                crate::digest::faults::Place::Room,
                format_args!("delivery time not kept in the room: {e}"),
            );
        }
        // Wake lines joined into this row went, failed, or were canceled with it.
        for joined in sessions.joined_rows.remove(send).unwrap_or_default() {
            if sessions.entries[id]
                .meta
                .send_queue
                .iter()
                .any(|s| s.id == joined)
            {
                mark_send(sessions, id, &joined, status)?;
            }
        }
        if owner_sent {
            // A Later waits until after the turn this prompt starts.
            sessions.owner_submitted(id);
        }
        sessions.record_end(id, &ended, status, dropped, spent);
        return Ok(());
    }
    let row = &mut meta.send_queue[index];
    if status == "attempting" {
        row.completion_seq = attention.completion_seq;
        row.last_activity = attention.last_activity;
    }
    row.status = status.into();
    Ok(())
}

/// `begin_send` with an optional explicit queue index (used by `acp_steer` to order steer rows).
#[allow(clippy::too_many_arguments)]
pub(super) fn begin_send_at(
    sessions: &mut Sessions,
    sender: &str,
    id: &str,
    content: String,
    keys: Vec<String>,
    submit: bool,
    status: &str,
    explicit_at: Option<usize>,
) -> Result<crate::delivery::Send, String> {
    if sessions.close_hold.handoff_stopping.contains(id) {
        return Err("agent is not running".into());
    }
    sessions.touch_input(id); // ticket 992: a prompt or keys on their way into the box
    let attention = sessions.queue.attention(id);
    let mut send = crate::delivery::Send {
        completion_seq: attention.completion_seq,
        last_activity: attention.last_activity,
        id: store::new_id()?,
        sender: sender.into(),
        at: queue::now_ms(),
        content: content.clone(),
        keys,
        submit,
        status: status.into(),
        settle: None, // v1a-15
        // Ticket 76: the flush reads this, not the lasting set (a peer may later forward under the same id).
        remote: (sender != "user").then(|| sessions.grants.remote.contains(sender)),
        replaced: crate::plugins::take_replaced(sender, id, &content),
    };
    if sender.starts_with("answer:") {
        task_answers::start(sessions, id, &mut send)?;
    }
    let at = match explicit_at {
        Some(pos) => pos.min(sessions.entry(id)?.meta.send_queue.len()),
        None => {
            // Ticket 1056: the user's words go ahead of every queued worker wake line, whatever its age.
            let wake_rows = &sessions.wake_rows;
            let ahead = (sender == "user")
                .then(|| {
                    sessions
                        .entries
                        .get(id)?
                        .meta
                        .send_queue
                        .iter()
                        .position(|s| s.status == "queued" && wake_rows.contains(&s.id))
                })
                .flatten();
            ahead.unwrap_or_else(|| sessions.entries[id].meta.send_queue.len())
        }
    };
    let queue = &mut sessions.entry(id)?.meta.send_queue;
    queue.insert(at, send.clone());
    if let Err(e) = sessions.save() {
        sessions.entry(id)?.meta.send_queue.remove(at);
        let _ = task_answers::finish(sessions, &send.id, false);
        return Err(e);
    }
    Ok(send)
}

/// Cancels an ended session's queued sends in FIFO order through `retire_send`.
pub(super) fn cancel_own_queue(sessions: &mut Sessions, id: &str) -> Result<(), String> {
    let entry = sessions.entries.get_mut(id).ok_or("session not found")?;
    let meta = &mut entry.meta;
    #[cfg(test)]
    sessions
        .exit_walked
        .fetch_add(meta.send_queue.len(), std::sync::atomic::Ordering::SeqCst);
    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut meta.send_queue)
        .into_iter()
        .partition(|s| s.status == "queued");
    meta.send_queue = kept;
    for send in gone {
        entry.delivery.wake_keys.remove(&send.id);
        retire_send(
            meta,
            &mut sessions.send_meta.widget_hashes,
            send,
            "canceled",
        );
    }
    Ok(())
}

/// The next step of each full redraw after a takeover (`waiting::Redraw`). Until it is done the screen counts as
/// not current (`Observer::read_to`), so nothing is typed on a screen that lacks the input box: messages wait in the queue.
pub(super) fn redraw_taken_over(sessions: &mut Sessions) {
    let due = sessions
        .entries
        .iter()
        .filter(|(_, e)| e.observer.redraw.is_some());
    for id in due.map(|(id, _)| id.clone()).collect::<Vec<_>>() {
        let card = crate::delivery::blocked(&sessions.queue.items_of(&id));
        let taken = |e: &mut Entry| {
            let seen = &mut e.observer;
            seen.redraw.take().inspect(|r| seen.read_to(r.unread))
        };
        let Some(mut redraw) = sessions.entries.get_mut(&id).and_then(taken) else {
            continue;
        };
        let entry = &sessions.entries[&id];
        // Also a question without a card: the resize would blank it, and an Enter would answer it unseen.
        let card = card || entry.observer.screen.has_non_bg_dialog(entry.meta.kind);
        let (cols, rows) = redraw.size;
        // An agent that ended draws nothing; the shell it left still gets the terminal's own size back.
        let over = !entry.agent_live() && (redraw.asked.is_none() || redraw.back);
        if over || entry.meta.state != SessionState::Running {
            continue;
        }
        redraw.card = card;
        // Once a card is gone the whole box can be there again: then there is nothing to draw.
        if redraw.asked.is_none() && whole_box(&entry.observer.screen.text(), entry.meta.kind) {
            continue;
        }
        // `pty_size` is unknown after a resize that failed: it is tried again after the wait, not at every tick.
        let drawn = entry.pty_size.is_some()
            && (card
                || !entry.agent_live()
                || composer(&entry.observer.screen.text(), entry.meta.kind).is_some());
        let wait = redraw
            .asked
            .is_some_and(|at| !drawn && at.elapsed() < waiting::REDRAW_WAIT);
        if !wait && !(card && redraw.asked.is_none()) {
            if redraw.back || redraw.tries == waiting::REDRAW_TRIES {
                continue;
            }
            let first = redraw.asked.is_none();
            let asked = sessions.resize_pty(&id, cols, rows - u16::from(first));
            sessions.queue.resized(&id, queue::now_ms()); // a question that came in between keeps its card
            redraw.back = !first && asked.is_ok();
            redraw.asked = Some(std::time::Instant::now());
            redraw.tries += 1;
        }
        if let Some(entry) = sessions.entries.get_mut(&id) {
            entry.observer.behind |= !redraw.card;
            entry.observer.redraw = Some(redraw);
        }
    }
}
