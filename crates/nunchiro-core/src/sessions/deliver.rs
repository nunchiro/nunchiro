//! Send-when-ready delivery: the queue's delivery pass, pending Enters and the checks that a submit landed.
use super::*;
pub(crate) mod task_answers;
impl Sessions {
    /// S9: `flush_delivery` without its own reads: this tick reads once before delivering and again only when a send
    /// was written, waits for its Enter or was canceled. An idle tick read the same state twice (twice the holder
    /// `alive` round trips and board reads, every 50 ms). Changes are left `unsaved` for the tick's one save.
    pub(super) fn delivery_pass(&mut self) -> Result<(), String> {
        self.refresh_unsaved(true)?;
        self.observe()?;
        next_switch::advance(self);
        if self.deliver()? {
            self.refresh_unsaved(true)?;
            self.observe()?;
        }
        Ok(())
    }
    /// v1a-24 r4: the pending-Enter pass of `flush_delivery`, run on the screen its `observe` just fed; gives the
    /// sessions it handled (they take no other queued send this tick).
    pub(super) fn flush_enters(&mut self) -> Result<std::collections::BTreeSet<String>, String> {
        let pending_ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.delivery.pending_enter.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        if pending_ids.is_empty() {
            return Ok(std::collections::BTreeSet::new());
        }
        let mut delivered = std::collections::BTreeSet::new();
        // Write each pending Enter once the agent echoed the paste into its composer, or at the settle
        // deadline when nothing was drawn since the paste; the session takes no other queued send this tick.
        let settle = settle_duration();
        for id in pending_ids {
            delivered.insert(id.clone());
            let Some(meta) = self.entries.get(&id).map(|e| e.meta.clone()) else {
                continue;
            };
            let snapshot = self.snapshot_session(&meta);
            let entry = self.entries.get_mut(&id).unwrap();
            let offset = entry.observer.output_offset;
            let enter = entry.delivery.pending_enter.as_mut().unwrap();
            if offset != enter.last {
                (enter.last, enter.quiet) = (offset, std::time::Instant::now());
            }
            // The screen is read only once output stayed quiet; a frame may land in more than one
            // read (the box first, a dialog under it after).
            let settled = enter.quiet.elapsed() >= SWITCH_SETTLE;
            let entry = &self.entries[&id];
            // An Enter is never written into the shell an agent left.
            let enter = entry.delivery.pending_enter.as_ref().unwrap();
            let live = entry.agent_live() && task_answers::current(&self.home, entry, &enter.send);
            // Echo counts once observe fed it, so the activity it caused is behind the baseline below.
            let echoed = entry.observer.output_offset > enter.offset;
            let late = enter.written.elapsed() >= settle;
            let screen = entry.observer.screen.text();
            // Only the composer showing this paste counts; a dialog cursor row (`❯ 1. Yes`) does not.
            let paste = meta
                .send_queue
                .iter()
                .find(|s| s.id == enter.send)
                .map_or("", |s| s.content.as_str());
            // An answer that goes into a running turn (`steers`): a working Codex redraws about 30 times a second, so
            // its output is never quiet. The input box showing the paste on an earlier pass and on this one stands in
            // for quiet: a frame cut in two by a read is whole by the next pass.
            let steer = self.send_meta.steers.contains(&enter.send);
            // A wholly faint box row is the agent's suggestion, never the paste drawn: a suggestion whose words start the
            // paste would read as showing it, and Enter would accept the suggestion. `holding` needs `shows`.
            let faint = entry.observer.screen.composer_faint();
            let shown_row = read_box(&screen, meta.kind, (echoed && !steer).then_some(paste));
            let shows = !faint && shown_row.as_deref().is_some_and(|c| holds_paste(c, paste));
            // The box showed the paste on an earlier pass and now shows exactly it, every row, past the settle time:
            // Enter goes even when output is never quiet (e.g. an animated footer row redrawing while the agent is idle).
            // Unread output still holds it back: a dialog or a draft drawn in it would take the Enter.
            let proven = enter.held
                && late
                && box_text(&screen, meta.kind).is_some_and(|t| same_words(&t, paste));
            let holding = (settled || steer && enter.held || proven) && shows;
            // The composer shows words that are not this paste. An empty composer, or none on the screen, is a paste
            // not drawn yet: on a loaded machine an agent may draw it after the settle deadline, so that case waits
            // `PASTE_WAIT` settle times instead of dropping Enter prematurely.
            let other = settled && shown_row.is_some_and(|c| !c.trim().is_empty()) && !shows;
            let held = enter.held || shows;
            let slow = enter.written.elapsed() >= settle * PASTE_WAIT;
            // The agent began a turn between the paste and its Enter (e.g. a wake line right behind another):
            // nothing is judged while it works. A working agent's screen is not its composer, so judging it would
            // misread the paste as lost and drop Enter; Enter goes once the turn ends and the composer holds the paste.
            if live && snapshot.attention.working && !steer {
                continue;
            }
            // Enter on anything but the composer answers it (e.g. a dialog's default choice or the model picker).
            let dropped = if !live {
                None
            } else if crate::delivery::blocked(&snapshot.pending) {
                Some("enter_dropped_blocked")
            } else if entry.switch.is_some() || handoff::rose(self, &id, &enter.send) {
                Some("enter_dropped_switch")
            } else if screen.lines().any(|l| l.trim() == "Select model") {
                Some("enter_dropped_picker")
            } else if entry.observer.behind {
                // Screen is not current; a dialog may sit in the unfed output.
                (enter.written.elapsed() >= ENTER_CATCH_UP).then_some(BEHIND)
            } else if echoed
                && !holding
                && late
                && (other || held && settled && !shows || dialog_up(&screen, meta.kind) || slow)
            {
                // Composer holds other words, showed the paste and lost it, a dialog is up, or the paste never showed.
                Some("enter_dropped_composer")
            } else if late && dialog_up(&screen, meta.kind) {
                // No echo and a dialog is on the screen: the deadline's Enter would answer it.
                Some("enter_dropped_blocked")
            } else if enter.over_suggestion && !(echoed && holding) && slow {
                // The paste went over a faint suggestion and the box never showed it: Enter could accept the suggestion.
                Some("enter_dropped_composer")
            } else {
                None
            };
            // Output that arrived after this pass's read is unread; the next pass decides on it.
            // So is a screen that just changed and reads as a dialog outside the prompt region (`shown_settling`).
            let unread = entry
                .pty
                .as_ref()
                .is_some_and(|pty| pty.end() != offset || shown_settling(entry));
            if live
                && dropped.is_none()
                && (entry.observer.behind
                    || unread
                    // A paste over a suggestion waits past the settle time too: its Enter needs the box to show it.
                    || !(echoed && holding) && (!late || enter.over_suggestion)
                    // Echo of something, the paste not in the composer yet: wait for it (the drop above ends the wait).
                    || echoed && !holding)
            {
                if shows {
                    self.entries
                        .get_mut(&id)
                        .unwrap()
                        .delivery
                        .pending_enter
                        .as_mut()
                        .unwrap()
                        .held = true;
                }
                continue;
            }
            let enter = self
                .entries
                .get_mut(&id)
                .unwrap()
                .delivery
                .pending_enter
                .take()
                .unwrap();
            let entry = self.entry(&id)?;
            // A stop or restore already finished the row; nothing is left to write.
            let Some(row) = entry
                .meta
                .send_queue
                .iter_mut()
                .find(|s| s.id == enter.send)
            else {
                continue;
            };
            if !live {
                // Nothing is written, so the cancel waits for the delivery pass's one save.
                send::mark_send(self, &id, &enter.send, "canceled")?;
                self.unsaved
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                continue;
            }
            if let Some(reason) = dropped {
                // An automatic line stays typed in the box and is cleared before the next submit;
                // only marks every core loads are saved (BEHIND is logged only and maps to composer drop for users).
                let automatic = row.sender != "user";
                row.settle = crate::delivery::saved_mark(reason)
                    .or_else(|| (!automatic).then(|| "enter_dropped_composer".into()));
                self.drop_pending_enter(&id, &enter.send, reason, automatic)?;
                continue;
            }
            if let Err(error) = crate::pty::write_seat_text(self.live(&id)?, &id, b"\r") {
                self.entry(&id)?.delivery.input.mark_uncertain();
                let status = write_failed(self, &id, &enter.send, &error);
                self.finish_send(&id, &enter.send, status)?;
                continue;
            }
            let attention = self.queue.attention(&id);
            let entry = self.entry(&id)?;
            entry.delivery.input = enter.input;
            if let Some(row) = entry
                .meta
                .send_queue
                .iter_mut()
                .find(|s| s.id == enter.send)
            {
                row.completion_seq = attention.completion_seq;
                row.last_activity = attention.last_activity;
                if !echoed {
                    row.settle = crate::delivery::saved_mark("settle_timeout");
                }
            }
            let incarnation = incarnation_of(entry);
            entry.delivery.mark_inflight(
                attention.completion_seq,
                Some(enter.send.clone()),
                incarnation,
            );
            self.entered(&id, &enter.send, paste, echoed);
            self.finish_send(&id, &enter.send, "delivered")?;
        }
        Ok(delivered)
    }
    /// Handles a dropped pending Enter: records the drop, tracks left-typed/copy state and backoff,
    /// and transitions the send back to `queued` (or `failed` after automatic retry exhaustion).
    fn drop_pending_enter(
        &mut self,
        id: &str,
        send_id: &str,
        reason: &str,
        automatic: bool,
    ) -> Result<(), String> {
        self.enter_dropped(id, send_id, reason);
        let again = automatic
            && !send_id.starts_with("answer-")
            && self.send_meta.retried.insert(send_id.into());
        let delivery = &mut self.entry(id)?.delivery;
        delivery.left_typed = true;
        delivery.uncleared = true;
        if !automatic {
            // A user message is never left failed out of sight with its words typed in the box:
            // it waits in the queue with exponential backoff (`RETRY_FIRST`..=`RETRY_MAX`) after the first retry.
            delivery.set_dropped_copy(send_id.into());
            let n = self.send_meta.drops.entry(send_id.into()).or_insert(0);
            *n = n.saturating_add(1);
            if *n > 1 {
                let wait = RETRY_FIRST
                    .saturating_mul(1 << (*n - 2).min(8))
                    .min(RETRY_MAX);
                self.send_meta
                    .retry_at
                    .insert(send_id.into(), std::time::Instant::now() + wait);
            }
        }
        let project = self.entry(id)?.meta.project.clone();
        crate::events::send_dropped(&project, id, reason, again || !automatic);
        if automatic && !again {
            room::tell_failure(self, id, send_id, "dropped", true);
        }
        self.finish_send(
            id,
            send_id,
            if again || !automatic {
                "queued"
            } else {
                "failed"
            },
        )
    }
    /// Ticket 1094: the core's own evidence over a lost signal. A Claude the queue reads as working whose screen shows
    /// its input box with no "esc to interrupt" footer, that drew nothing and reported nothing for IDLE_SETTLE_MS, and
    /// that asks nothing, has ended its turn: a hook the core refused, a prompt replayed from the journal after a
    /// restart (its Stop never journaled), a turn end in a shape this build does not read. A working Claude draws its
    /// spinner many times a second, so it never stays still that long.
    pub(super) fn settle_idle(&mut self) -> Result<(), String> {
        let now = queue::now_ms();
        let idle: Vec<String> = self
            .entries
            .iter()
            .filter(|(id, e)| {
                let a = self.queue.attention(id);
                e.meta.kind == AgentKind::Claude
                    && e.acp.is_none()
                    && e.agent_live()
                    && !e.observer.behind
                    && a.working
                    && now.saturating_sub(a.last_activity) >= IDLE_SETTLE_MS
                    && e.delivery.pending_enter.is_none()
                    && !crate::delivery::blocked(&self.queue.items_of(id))
                    && interrupted_at_prompt(&e.observer.screen.text())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in idle {
            self.queue
                .observe(&id, "Interrupted", &serde_json::json!({}), "screen", now)?;
        }
        Ok(())
    }
    /// Writes `data` to session `id`. `hand`: it comes from a hand or a card, not from the queue's own prompt. Then a CR
    /// or LF anywhere in it may submit the copy of a dropped message that the core left in the box, so each such row
    /// still queued ends first (`stop_row`), and it stays ended when the write breaks off: a part may have arrived. A
    /// write that will be refused stops nothing, and a row whose end nobody would see (`room::hears`) goes again. After a
    /// Shift+Tab nobody knows the mode until Claude draws it (`footer_read`).
    pub(super) fn write_input(&mut self, id: &str, data: &[u8], hand: bool) -> Result<(), String> {
        if hand && data.iter().any(|b| matches!(b, b'\r' | b'\n')) {
            let meta = &self.send_meta;
            let ends = |s: &crate::delivery::Send| {
                s.status == "queued"
                    && !meta.spent.contains(&s.id)
                    && (meta.drops.contains_key(&s.id) || meta.retried.contains(&s.id))
                    && (s.sender == "user" || room::hears(self, id, s))
            };
            let rows = self.entries.get(id).map(|e| e.meta.send_queue.iter());
            let dropped: Vec<String> = (rows.into_iter().flatten())
                .filter(|s| ends(s))
                .map(|s| s.id.clone())
                .collect();
            if !dropped.is_empty() && self.live(id)?.admits(data) {
                for send in dropped {
                    self.stop_row(id, &send, "hand", true)?;
                }
            }
        }
        if super::seats::has_shift_tab_seq(&String::from_utf8_lossy(data)) {
            let end = self.live(id)?.end();
            let observer = &mut self.entry(id)?.observer;
            (observer.mode, observer.mode_key) = (None, Some((end, None)));
        }
        crate::pty::write_seat_text(self.live(id)?, id, data)
    }
    /// The core will not send queued row `send` again: its senders hear why, once. The owner's row stays in the queue
    /// and says so (`Session::stopped_sends`), an agent's fails, and the rows joined to either fail with it. A line of
    /// the core that the owner attached to his message has nobody to tell, so it goes again on its own.
    fn stop_row(&mut self, id: &str, send: &str, why: &str, pasted: bool) -> Result<(), String> {
        let rows = &self.entries[id].meta.send_queue;
        let Some(row) = rows.iter().find(|s| s.id == send && s.status == "queued") else {
            return Ok(()); // it ended with an earlier one
        };
        let automatic = row.sender != "user";
        let seen = !automatic || room::hears(self, id, row);
        // The delivery record: it needs a person, once.
        if self.send_meta.spent.insert(send.into()) {
            self.gave_up(id, send);
            room::tell_failure(self, id, send, why, pasted);
        }
        for joined in self.joined_rows.remove(send).unwrap_or_default() {
            let rows = &self.entries[id].meta.send_queue;
            if let Some(row) = rows.iter().find(|s| s.id == joined) {
                let again = seen && !room::hears(self, id, row);
                let status = if again { "queued" } else { "failed" };
                if again {
                    self.send_meta.retried.insert(joined.clone()); // it went in once, with the head
                }
                send::mark_send(self, id, &joined, status)?;
            }
        }
        if automatic {
            send::mark_send(self, id, send, "failed")?;
        }
        self.unsaved
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.changed();
        Ok(())
    }
    fn needs_clear(&self, id: &str, shown: Option<&str>, drops: u32, content: &str) -> bool {
        // A later row has no drops of its own. It still waits for the failed paste to disappear.
        shown.is_some_and(|line| {
            if drops > 0 {
                holds_paste(line, content)
            } else {
                self.entries[id].delivery.left_typed && !self.box_empty(id)
            }
        }) && !grey_box(&self.entries[id]) // those words are Claude's: no copy to clear
    }

    /// A direct send must wait for the delivery walk to clear a leftover paste and see it disappear.
    pub(super) fn unread_copy(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| {
            e.delivery.left_typed && !self.box_empty(id)
                || e.delivery.has_dropped_copy()
                    && composer(&e.observer.screen.text(), e.meta.kind).is_none()
        })
    }
    /// Ticket 1094 r4: session `id`'s screen shows its input box, and the box is empty: every row of it, not only the
    /// first (a draft may start with a blank line). Claude's grey suggestion counts as empty only when nothing undrawn
    /// can be behind it: no key typed by hand, and no paste that the core did not see and clear.
    pub(super) fn box_empty(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| {
            grey_box(e) && !e.delivery.uncleared && !e.delivery.input.pending()
                || box_text(&e.observer.screen.text(), e.meta.kind)
                    .is_some_and(|t| t.trim().is_empty())
        })
    }
    /// Ticket 1094: whether session `id` may take its next queued send. A delivery is in flight until a turn ends
    /// after it, or until the agent, with no turn running, shows its input box INFLIGHT_IDLE after the write: an idle
    /// agent that took no turn from it (a dropped or refused submit) never holds every later send for ever.
    pub(super) fn delivery_open(&self, id: &str, snapshot: &Session) -> bool {
        // A folder the owner named is being added: its message waits until the seat can reach it.
        !self.granting(id)
            && self.entries.get(id).is_none_or(|e| {
                if e.delivery.inflight.is_none() {
                    return true;
                }
                let inc = incarnation_of(e);
                let visible = composer(&e.observer.screen.text(), e.meta.kind).is_some();
                e.delivery
                    .delivery_open(snapshot, inc.as_deref(), visible, INFLIGHT_IDLE)
            })
    }
    /// L6-2: records an in-memory delivery safety contract for a PTY Claude/Codex prompt whose Enter was written,
    /// then starts the Enter-again check (`submitted`).
    pub(super) fn entered(&mut self, id: &str, send: &str, text: &str, echoed: bool) {
        let Some(entry) = self.entries.get(id).filter(|e| {
            e.acp.is_none() && matches!(e.meta.kind, AgentKind::Claude | AgentKind::Codex)
        }) else {
            return;
        };
        if text.trim().is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        let contract = Contract {
            session: id.into(),
            incarnation: incarnation_of(entry),
            seq: self.queue.attention(id).completion_seq,
            enter_ms: queue::now_ms(),
            first: now,
            last: now,
        };
        {
            let mut contracts = CONTRACTS.lock().unwrap_or_else(|e| e.into_inner());
            contracts.insert((self.home.clone(), send.into()), contract);
            HAS_CONTRACTS.store(true, std::sync::atomic::Ordering::Release);
        }
        if send.starts_with("answer-") {
            return;
        }
        self.submitted(id, text, echoed);
        if let Some(s) = self
            .entries
            .get_mut(id)
            .and_then(|e| e.delivery.submitted.as_mut())
        {
            s.send = Some(send.into());
            s.most = self.send_meta.handoffs.get(send).map(|(most, _)| *most);
            s.first = now;
            s.at = now;
            s.quiet = now;
        }
    }
    /// The core wrote `text` and its Enter into session `id`'s input box (`echoed`: the box showed it first);
    /// `verify_submits` looks once more. A new agent version's delivery check watches it too.
    pub(super) fn submitted(&mut self, id: &str, text: &str, echoed: bool) {
        let agent = self.entries.get(id).is_some_and(|e| {
            e.acp.is_none() && matches!(e.meta.kind, AgentKind::Claude | AgentKind::Codex)
        });
        if !agent || text.trim().is_empty() {
            return;
        }
        if let Some(e) = self.entries.get(id)
            && let Some(version) = e.meta.agent_version.as_deref()
        {
            let seq = self.queue.attention(id).completion_seq;
            crate::agent_canary::sent(&self.home, e.meta.kind, version, id, echoed, seq);
        }
        let now = std::time::Instant::now();
        let seq = self.queue.attention(id).completion_seq;
        if let Some(entry) = self.entries.get_mut(id) {
            let incarnation = incarnation_of(entry);
            entry.delivery.submitted = Some(Submitted {
                text: text.into(),
                send: None,
                most: None,
                incarnation,
                seq,
                first: now,
                at: now,
                tries: 0,
                last: 0,
                quiet: now,
            });
        }
    }
    /// Removes a contract from memory and writes its final state (`submitted` or `uncertain`) to the record.
    /// Every contract leaves memory only through this method; `CONTRACTS` is never held across a record write.
    fn resolve_contract(&mut self, send_id: &str, state: &str, reason: Option<&str>) {
        let contract = {
            let mut contracts = CONTRACTS.lock().unwrap_or_else(|e| e.into_inner());
            let contract = contracts.remove(&(self.home.clone(), send_id.to_string()));
            if contracts.is_empty() {
                HAS_CONTRACTS.store(false, std::sync::atomic::Ordering::Release);
            }
            contract
        };
        let Some(contract) = contract else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(&contract.session)
            && entry
                .delivery
                .submitted
                .as_ref()
                .and_then(|s| s.send.as_deref())
                == Some(send_id)
        {
            entry.delivery.submitted = None;
        }
        if state == "uncertain" {
            eprintln!(
                "session {} send {send_id}: delivery uncertain ({})",
                contract.session,
                reason.unwrap_or("unknown")
            );
        }
        let _ = task_answers::finish(self, send_id, state == "submitted");
        if state == "submitted" {
            self.schedules.submitted(send_id, contract.seq);
        }
        crate::record::resolve(
            &self.home,
            send_id,
            contract.incarnation.as_deref(),
            state,
            reason,
        );
    }
    /// L6-2: resolves every open contract for this home in order: incarnation, submitted, timeout.
    fn settle_contracts(&mut self) {
        if !HAS_CONTRACTS.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let pending: Vec<(String, Contract)> = CONTRACTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|((h, _), _)| h == &self.home)
            .map(|((_, send), c)| (send.clone(), c.clone()))
            .collect();
        for (send_id, c) in pending {
            let same = self
                .entries
                .get(&c.session)
                .is_some_and(|e| e.agent_live() && incarnation_of(e) == c.incarnation);
            if !same {
                self.resolve_contract(&send_id, "uncertain", Some("incarnation"));
                continue;
            }
            let a = self.queue.attention(&c.session);
            let receipt = crate::board::nudge::receipt(&self.home, &c.session)
                .is_some_and(|at| at >= c.first);
            let turn = a.completion_seq > c.seq || a.working && a.working_since >= c.enter_ms;
            if receipt || turn {
                self.resolve_contract(&send_id, "submitted", None);
            } else if !a.working && c.last.elapsed() >= INFLIGHT_IDLE {
                self.resolve_contract(&send_id, "uncertain", Some("timeout"));
            }
        }
    }
    /// Look 11-17 v8 N1 & L6-2: a submit is checked, not assumed. `SUBMIT_CHECK` after its Enter, with no turn begun
    /// (no hook receipt, no finished turn) and the input box on a still, current screen holding exactly the words the
    /// core sent, Enter goes once more; `SUBMIT_TRIES` times at most. The words are never typed again. Any failed gate
    /// ends the check immediately (same incarnation, no receipt, no dialog/picker/settling/pending card/switch/walk).
    fn verify_submits(&mut self) {
        self.settle_contracts();
        self.delivery_check();
        let ids: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, e)| e.delivery.submitted.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let a = self.queue.attention(&id);
            let blocked = crate::delivery::blocked(&self.queue.items_of(&id));
            let hold = self.walk_hold(&id);
            let receipt_at = crate::board::nudge::receipt(&self.home, &id);
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let screen = entry.observer.screen.text();
            let inc = incarnation_of(entry);
            let live = entry.agent_live();
            let switch = entry.switch.is_some();
            let pending_enter = entry.delivery.pending_enter.is_some();
            let screen_blocked = submit_screen_blocked(entry, &screen);
            let offset = entry.observer.output_offset;
            let behind = entry.observer.behind;
            let pty_current = entry.pty.as_ref().is_some_and(|pty| pty.end() == offset);
            let kind = entry.meta.kind;
            let version = entry.meta.agent_version.clone();
            let most = entry.delivery.submitted.as_ref().and_then(|c| c.most);
            let above = most.is_some_and(|most| handoff::may_more(entry, most));
            let Some(check) = entry.delivery.submitted.as_mut() else {
                continue;
            };
            let receipt = receipt_at.is_some_and(|at| at >= check.first);
            if !live
                || inc != check.incarnation
                || receipt
                || a.working
                || a.completion_seq != check.seq
                || blocked
                || hold
                || switch
                || pending_enter
                || screen_blocked
            {
                entry.delivery.submitted = None;
                continue;
            }
            if offset != check.last {
                (check.last, check.quiet) = (offset, std::time::Instant::now());
            }
            if check.at.elapsed() < SUBMIT_CHECK {
                continue;
            }
            let current = !behind && pty_current && check.quiet.elapsed() >= SWITCH_SETTLE;
            // An Enter for a hand-off waits while the session may do more than its giver, as for a current screen.
            if above || !current {
                if check.at.elapsed() >= SUBMIT_CHECK * 5 {
                    entry.delivery.submitted = None;
                }
                continue;
            }
            let holds =
                box_text(&screen, kind).is_some_and(|shown| same_words(&shown, &check.text));
            if !holds {
                entry.delivery.submitted = None;
                continue;
            }
            if check.tries == SUBMIT_TRIES {
                let send = check.send.clone();
                eprintln!(
                    "session {id}: the prompt is still in the input box after {SUBMIT_TRIES} more Enters"
                );
                if let Some(version) = version.as_deref() {
                    crate::agent_canary::enter_not_taken(&self.home, kind, version, &id);
                }
                entry.delivery.submitted = None;
                if let Some(send) = send {
                    self.resolve_contract(&send, "uncertain", Some("timeout"));
                }
                continue;
            }
            let now = std::time::Instant::now();
            let send = check.send.clone();
            (check.tries, check.at) = (check.tries + 1, now);
            eprintln!(
                "session {id}: Enter not taken, pressed again ({})",
                check.tries
            );
            if self
                .live(&id)
                .and_then(|pty| crate::pty::write_seat_text(pty, &id, b"\r"))
                .is_err()
            {
                self.entries.get_mut(&id).unwrap().delivery.submitted = None;
            } else if let Some(send) = send {
                touch_contract_last(&self.home, &send, now);
            }
        }
    }
    /// VC1: the session a new agent version's delivery check watches, one read per pass (`agent_canary::tick`).
    fn delivery_check(&mut self) {
        for kind in [AgentKind::Claude, AgentKind::Codex] {
            crate::agent_canary::overdue(&self.home, kind);
            let Some(id) = crate::agent_canary::watched(&self.home, kind) else {
                continue;
            };
            // A session that went, or whose agent ended, is dropped from the watch with no miss.
            let entry = self.entries.get(&id);
            let version = entry.and_then(|e| e.meta.agent_version.clone());
            let live = entry.is_some_and(|e| e.agent_live());
            let a = self.queue.attention(&id);
            crate::agent_canary::tick(
                &self.home,
                kind,
                version.as_deref(),
                &id,
                live,
                a.working,
                a.completion_seq,
            );
        }
    }
    /// One delivery pass on freshly read state, as a tick runs it (tests drive it directly).
    #[cfg(test)]
    pub(super) fn flush_delivery(&mut self) -> Result<(), String> {
        self.refresh()?;
        self.observe()?;
        self.deliver()?;
        self.save_unsaved()
    }
    /// Cheap idle check: whether any delivery, submit, homing, contract, or canary state needs a pass
    /// (scans only session headers and per-entry delivery state).
    pub(super) fn has_delivery_work(&self) -> bool {
        !self.home_drafts.homing.is_empty()
            || !self.home_drafts.home_ask.is_empty()
            || has_contracts(&self.home)
            || crate::agent_canary::has_active_watches(&self.home)
            || self
                .entries
                .values()
                .any(|e| !e.meta.send_queue.is_empty() || e.delivery.has_work())
    }
    /// Earliest future pending-Enter (`flush_enters`) or Enter-again (`verify_submits`) deadline.
    pub(super) fn next_enter_deadline(
        &self,
        now: std::time::Instant,
    ) -> Option<std::time::Duration> {
        let mut best: Option<std::time::Duration> = None;
        let has_pending = self
            .entries
            .values()
            .any(|e| e.delivery.pending_enter.is_some());
        let settle = if has_pending {
            settle_duration()
        } else {
            SETTLE
        };
        for entry in self.entries.values() {
            if let Some(d) = entry.delivery.next_enter_deadline(
                now,
                entry.observer.output_offset,
                entry.observer.behind,
                settle,
                SWITCH_SETTLE,
                PASTE_WAIT,
                ENTER_CATCH_UP,
                SUBMIT_CHECK,
            ) {
                best = Some(best.map_or(d, |cur| cur.min(d)));
            }
        }
        best
    }
    /// Drops tracking entries for sends no longer queued and expired per-entry timers.
    fn prune_delivery_maps(&mut self) {
        let entries = &self.entries;
        self.send_meta.deny_notes.retain(|send| {
            entries.values().any(|e| {
                e.meta
                    .send_queue
                    .iter()
                    .any(|s| s.status == "queued" && &s.id == send)
            })
        });
        let waits = |send: &String| {
            entries
                .values()
                .any(|e| e.meta.send_queue.iter().any(|s| &s.id == send))
        };
        self.wake_rows.retain(waits);
        self.core_rows.retain(waits);
        self.memory_rows.retain(waits);
        self.joined_rows.retain(|send, _| waits(send));
        self.send_meta.retain_waiting(waits);
        let now = std::time::Instant::now();
        for entry in self.entries.values_mut() {
            entry.delivery.prune(&entry.meta, now);
        }
    }
    /// Idle cleanup when all send queues are empty: clears any leftover send-keyed maps.
    fn prune_if_stale(&mut self) {
        self.send_meta.clear_idle();
        self.wake_rows.clear();
        self.core_rows.clear();
        self.memory_rows.clear();
        self.joined_rows.clear();
        for entry in self.entries.values_mut() {
            entry.delivery.clear_dropped_copy();
            entry.delivery.wake_keys.clear();
            entry.delivery.handoff_picks.clear();
        }
    }
    /// Defense-in-depth: never deliver a queued non-ACP hand-off row whose recorded model/effort
    /// pick no longer matches the seat's running model/effort; stop it so the user can cancel it.
    fn stop_mismatched_handoff(&mut self, id: &str, send_id: &str) -> bool {
        let Some(entry) = self.entries.get(id) else {
            return false;
        };
        let Some(pick) = entry.delivery.handoff_picks.get(send_id) else {
            return false;
        };
        let actual = (entry.meta.model.as_deref(), entry.meta.effort.as_deref());
        if handoff::pick_matches(pick, actual) {
            return false;
        }
        if self.send_meta.spent.insert(send_id.into()) {
            eprintln!("session {id} hand-off {send_id}: stopped because model/effort changed");
            self.changed();
        }
        true
    }
    /// The row `send_id` as it goes in now, or nothing when it waits. The mode of a session can rise while a hand-off waits
    /// for it: the text goes in only when the mode is low enough again.
    fn next_row(&mut self, id: &str, send_id: &str) -> Option<role_skills::Headed> {
        let above = handoff::rose(self, id, send_id);
        if let Some((most, said)) = self.send_meta.handoffs.get_mut(send_id)
            && !std::mem::replace(said, above)
            && above
        {
            eprintln!("hand-off {send_id} to {id}: refused, it may do more than {most:?} now");
        }
        if above {
            return None;
        }
        role_skills::next(self, id, send_id)
    }
    /// The delivery step of `flush_delivery`, on state already read; true when it wrote, held an Enter or canceled.
    /// A cancel is left `unsaved` for the caller's save (ticket 999).
    pub(super) fn deliver(&mut self) -> Result<bool, String> {
        if !self.has_delivery_work() {
            self.prune_if_stale();
            return Ok(false);
        }
        // Ticket 300 step 2: each session's queued sends, in queue order, worked as that session's own queue (as each
        // herdr pane's actor owns its input queue): an ended session's cancel walks its own rows only.
        // V2.5-85: only the ids of sessions with a queued row are collected; rows are read in place where the walk
        // reaches them (herdr's `flush_pending_writes_once` peeks at its queue's front), and only the row being
        // written is copied. The tick runs every 50 ms and most ticks write nothing.
        let ids: Vec<String> = self
            .entries
            .values()
            .filter(|e| e.meta.send_queue.iter().any(|s| s.status == "queued"))
            .map(|e| e.meta.id.clone())
            .collect();
        super::room::before_delivery(self);
        self.prune_delivery_maps();
        self.verify_submits();
        let mut delivered = self.flush_enters()?;
        // Home.rs: `wants_home` holds sessions whose row waits only for the owner's text in the box.
        let (mut canceled, mut wants_home) = (false, Vec::new());
        for id in ids {
            // v1a-10: queued sends wait until a model switch has finished.
            // CHAT-MODELIST r2: and until a mode walk has ended (UX-MID-01: or a due pending switch).
            if delivered.contains(&id) || next_switch::input_held(self, &id) {
                continue;
            }
            if !self.entry(&id)?.agent_live() {
                // Ticket 286: also the queue of an agent that quit and left its shell.
                // Ticket 300: out of the queue now, in queue order; saved once by the caller (ticket 999: the tick's one
                // save, or `flush_delivery`'s), or sooner by the "attempting" save of a later send. A save per row held
                // the registry lock for seconds when an agent exited with a long queue. Until that save lands (a crash),
                // the file still lists them queued, and a restart cancels queued rows anyway (`cancel_queue`).
                send::cancel_own_queue(self, &id)?;
                canceled = true;
                continue;
            }
            // Ticket 300: the session's readiness, read once from one snapshot (a copy per send was quadratic in the
            // queue): nothing below changes it before a write, and a write ends the session's turn this tick.
            let mut ready = None;
            // The row under the walk; a canceled row leaves the queue, so the next one moves into its place.
            let mut at = 0;
            while let Some(send) = self.entries[&id].meta.send_queue.get(at) {
                if send.status != "queued" {
                    at += 1;
                    continue;
                }
                let refused = self.send_refused(&id, send);
                // V2-8e: a deny instruction is never typed while any prompt shows (the denied one may not have redrawn
                // yet, and an answered prompt is not filed again): typed there, its Enter would pick an option.
                let note = self.send_meta.deny_notes.contains(&send.id);
                let steer = self.send_meta.steers.contains(&send.id);
                // Another session's line waits while the box holds words or keys typed by hand: written, it would be
                // refused (`delivery::EDITED`) and lost. After a Stop the next submit clears the box itself.
                // Ticket 1094 r3: so does the user's own row once its Enter was dropped: pasted again behind his hand-typed
                // words (the box is not cleared then), it went in glued to its own earlier copy.
                // r4: an empty box holds none of his words (a raw key such as a dialog's digit also marks it edited).
                let edited = (send.sender != "user"
                    || self.send_meta.drops.contains_key(&send.id) && !self.box_empty(&id))
                    && send.submit
                    && self.box_edited(&id)
                    && !self.entries[&id].observer.clear_box;
                // A user row dropped again waits out its own retry time; newer messages go meanwhile.
                let later = self.send_meta.waiting_retry(&send.id);
                // Drops so far of a row whose Enter was dropped, and its words (guarded below).
                let again = (self.send_meta.drops.get(&send.id).copied())
                    .or_else(|| self.send_meta.retried.contains(&send.id).then_some(1))
                    .map(|n| (n, send.content.clone()));
                // Hold any later submit while the box may still hold a dropped copy: pasting into an
                // unread box would skip Ctrl+U and glue new words onto that copy. A stopped row stays
                // stopped even if a later send cleared the copy tracking.
                let entry_delivery = &self.entries[&id].delivery;
                let guard = (again.is_some()
                    || self.send_meta.spent.contains(&send.id)
                    || send.submit
                        && (entry_delivery.left_typed || entry_delivery.has_dropped_copy()))
                .then(|| (send.id.clone(), send.sender != "user"));
                if refused {
                    let send_id = send.id.clone();
                    send::mark_send(self, &id, &send_id, "canceled")?;
                    canceled = true;
                    continue; // no `at += 1`: the row left the queue and the next one moved into its slot
                }
                let send_id = send.id.clone();
                // A stopped row of the owner writes nothing, so nothing is cleared or brought home for it.
                let stopped = send.sender == "user" && self.send_meta.spent.contains(&send_id);
                if self.stop_mismatched_handoff(&id, &send_id) || stopped {
                    at += 1;
                    continue;
                }
                let send = &self.entries[&id].meta.send_queue[at];
                // Gap rule: attached, Later, text in the box, or the owner typing.
                let why = self.gap_hold(&id, &send.id, &send.sender, send.submit, &send.content);
                let gap = why.is_some() || role_skills::hold(self, &id, &send.id).is_some();
                if why == Some("terminal_text") && !wants_home.contains(&id) {
                    wants_home.push(id.clone());
                }
                let entry = self.entry(&id)?;
                if edited
                    || gap
                    || later
                    || note
                        && entry.acp.is_none()
                        && entry.observer.screen.detect(entry.meta.kind).is_some()
                {
                    at += 1;
                    continue;
                }
                if ready.is_none() {
                    let snapshot = self.snapshot_session(&self.entries[&id].meta);
                    ready = Some(
                        !self.entry(&id)?.observer.behind // v1a-19 r2
                            && self.send_ready(&id, &snapshot)?
                            && self.delivery_open(&id, &snapshot),
                    );
                }
                // An answer to an async question needs only the input box: its turn runs while it waits for the answer.
                if ready == Some(false) && !(steer && self.steer_ready(&id)?) {
                    at += 1;
                    continue;
                }
                // Ticket 1121: a row whose Enter was dropped goes again only into a box the screen reads, free of its
                // earlier copy. Pasted while the box was unread (the clear then wrote no Ctrl+U), the agent got it glued
                // behind that copy, six times over. The copy is cleared and the paste waits for a pass that reads the
                // box without it. A row past REPASTES drops, or with no clean box read for CLEAN_WAIT, is stopped:
                // never pasted again; the user's row waits in the queue (the composer says so), an automatic one fails.
                if let Some((send_id, automatic)) = guard {
                    let (n, content) = again.unwrap_or_default();
                    let e = &self.entries[&id];
                    let shown = composer(&e.observer.screen.text(), e.meta.kind);
                    let copy = self.needs_clear(&id, shown.as_deref(), n, &content);
                    // A row of its own once dropped goes again only into an empty box: Codex's box held the owner's
                    // half-typed words and the copy behind them, read as free of the copy, and took it twice more.
                    // A later row goes behind no copy that may still be in the box, drawn or not.
                    let free = self.box_empty(&id) || n == 0 && !self.unread_copy(&id);
                    let clean = !copy && shown.is_some() && free;
                    let mut give_up = n > REPASTES;
                    if !give_up && !clean {
                        // The wait counts while the row keeps reaching this guard; a pause (a turn, a dialog) starts it again.
                        give_up = self.send_meta.record_clean_wait(
                            &send_id,
                            std::time::Instant::now(),
                            CLEAN_GAP,
                            CLEAN_WAIT,
                        );
                    }
                    // The pass that stops the owner's row clears nothing for it.
                    if copy && (automatic || !give_up) {
                        self.entry(&id)?.observer.clear_box |= n > 0;
                        self.clear_box_first(&id)?;
                    }
                    if give_up || automatic && self.send_meta.spent.contains(&send_id) {
                        self.stop_row(&id, &send_id, "stopped", false)?;
                        canceled = true;
                        break; // rows before `at` may have left the queue with it
                    }
                    if !clean {
                        at += 1;
                        continue;
                    }
                    self.send_meta.clean_wait.remove(&send_id);
                }
                let Some(mut row) = self.next_row(&id, &send_id) else {
                    at += 1;
                    continue;
                };
                // Ticket 1056: queued wake lines go out together as one message, one line per worker; a line whose
                // worker was closed, or whose task is closed, is dropped.
                let mut joined = Vec::new();
                if self.wake_rows.contains(&row.id) {
                    if self.row_gone(&id, &row) {
                        wake::cancel_wake_row(self, &id, &row.id)?;
                        canceled = true;
                        continue;
                    }
                    let rest: Vec<_> = self.entries[&id]
                        .meta
                        .send_queue
                        .iter()
                        .filter(|s| {
                            s.id != row.id
                                && s.status == "queued"
                                && self.wake_rows.contains(&s.id)
                                // A line dropped before goes alone: its next drop would end every line with it.
                                && ![&row.id, &s.id].iter().any(|r| self.send_meta.retried.contains(*r))
                                && !self.send_refused(&id, s)
                                // Gap rule: a line the owner holds (Later, attached, typing) is not carried along.
                                && self.gap_hold(&id, &s.id, &s.sender, s.submit, &s.content).is_none()
                        })
                        .cloned()
                        .collect();
                    for s in rest {
                        let (send, content) = (s.id.clone(), role_skills::words(self, &s));
                        if self.row_gone(&id, &s) {
                            wake::cancel_wake_row(self, &id, &send)?;
                            canceled = true;
                            continue;
                        }
                        // The batch stays inside the send limit; the lines after it go in the next one, in order.
                        if row.content.len() + 1 + content.len() > crate::delivery::SEND_LIMIT {
                            break;
                        }
                        row.content.push('\n');
                        row.content.push_str(content);
                        joined.push(send);
                    }
                    // The queue row carries the whole text: the paste check of its Enter reads it there.
                    role_skills::to_queue(self, &id, &row);
                    for send in &joined {
                        send::mark_send(self, &id, send, "attempting")?;
                    }
                    // A row put back in the queue (an edited box) keeps the lines it already carries.
                    self.joined_rows
                        .entry(row.id.clone())
                        .or_default()
                        .extend(joined);
                }
                if row.sender == "user" && row.submit && joinable(&row.content) {
                    self.join_attached_rows(&id, &mut row)?;
                }
                #[cfg(test)]
                self.send_clones
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.finish_send(&id, &row.id, "attempting")?;
                let result = self.write_send(&id, &row);
                // v1a-15: a pasted submit stays attempting until a later tick writes its Enter.
                if result != Ok(true) {
                    let status = match &result {
                        Ok(_) => "delivered",
                        // Refused for the box as it is, before a byte was written: it waits on (the hold above).
                        Err(e) if e == crate::delivery::EDITED && self.box_edited(&id) => "queued",
                        Err(e) => write_failed(self, &id, &row.id, e),
                    };
                    self.finish_send(&id, &row.id, status)?;
                }
                // One send per session per tick leaves time for the agent to report it is working.
                delivered.insert(id.clone());
                break;
            }
        }
        let homed = self.home_ready_pass(wants_home, &delivered)?;
        if canceled {
            self.unsaved
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(canceled || homed || !delivered.is_empty())
    }
    /// Home.rs: brings terminal box text home on ready sessions whose row waits only on that text.
    fn home_ready_pass(
        &mut self,
        wants_home: Vec<String>,
        delivered: &std::collections::BTreeSet<String>,
    ) -> Result<bool, String> {
        let mut ready_home = Vec::new();
        for id in wants_home {
            if delivered.contains(&id) || next_switch::input_held(self, &id) {
                continue;
            }
            let snapshot = self.snapshot_session(&self.entries[&id].meta);
            if !self.entry(&id)?.observer.behind
                && self.send_ready(&id, &snapshot)?
                && self.delivery_open(&id, &snapshot)
            {
                ready_home.push(id);
            }
        }
        self.home_pass(&ready_home)
    }
    /// Appends queued messages attached by the owner onto the owner's prompt row.
    fn join_attached_rows(
        &mut self,
        id: &str,
        row: &mut crate::delivery::Send,
    ) -> Result<(), String> {
        let rest: Vec<_> = self.entries[id]
            .meta
            .send_queue
            .iter()
            .filter(|s| {
                s.status == "queued"
                    && self.send_meta.attached.contains(&s.id)
                    && !self.send_refused(id, s)
            })
            .cloned()
            .collect();
        let mut joined = Vec::new();
        for s in rest {
            let piece = format!(
                "\n\n[Message from {}, attached by the owner]\n{}",
                self.sender_name(&s.sender),
                role_skills::words(self, &s)
            );
            // Its paste marks and Enter count in the terminal's limit too.
            if row.content.len() + piece.len() + 16 > crate::delivery::SEND_LIMIT {
                break;
            }
            row.content.push_str(&piece);
            joined.push(s.id);
        }
        if !joined.is_empty() {
            if let Some(queued) =
                (self.entry(id)?.meta.send_queue.iter_mut()).find(|s| s.id == row.id)
            {
                queued.content = row.content.clone();
            }
            for send in &joined {
                self.send_meta.attached.remove(send);
                send::mark_send(self, id, send, "attempting")?;
            }
            self.joined_rows
                .entry(row.id.clone())
                .or_default()
                .extend(joined);
        }
        Ok(())
    }
    /// Gap rule: session `id`'s input box shows text the owner put there: not the agent's faint suggestion or
    /// placeholder, not the core's own paste, dropped copy or submit, not a stopped prompt the next submit clears.
    pub(super) fn owner_text(&self, id: &str) -> bool {
        let Some(e) = self.entries.get(id) else {
            return false;
        };
        if e.acp.is_some()
            || !matches!(e.meta.kind, AgentKind::Claude | AgentKind::Codex)
            || e.observer.clear_box
            || e.delivery.left_typed
            || e.delivery.has_dropped_copy()
            || e.delivery.pending_enter.is_some()
        {
            return false;
        }
        let Some(text) = composer(&e.observer.screen.text(), e.meta.kind) else {
            return false;
        };
        !text.trim().is_empty()
            && !e.observer.screen.composer_faint()
            && !e
                .delivery
                .submitted
                .as_ref()
                .is_some_and(|s| same_words(&text, &s.text))
    }
    /// Gap rule: session `id` has a queued message the owner attached to his next prompt.
    pub(super) fn has_attached(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| {
            e.meta
                .send_queue
                .iter()
                .any(|s| s.status == "queued" && self.send_meta.attached.contains(&s.id))
        })
    }
    /// Gap rule: why a queued row of session `id` (`send` is its id, empty for one not queued yet) waits beyond the
    /// turn: attached to his next prompt, Later, text in the box (every sender), or the owner typing (other senders;
    /// an answer into a running turn, a deny note and a widget act do not wait for it). `None`: it may go.
    pub(super) fn gap_hold(
        &self,
        id: &str,
        send: &str,
        sender: &str,
        submit: bool,
        content: &str,
    ) -> Option<&'static str> {
        if self.send_meta.attached.contains(send) {
            return Some("attached");
        }
        let seq = self.queue.attention(id).completion_seq;
        if self
            .send_meta
            .later_rows
            .get(send)
            .is_some_and(|m| m.is_none_or(|at| seq <= at))
        {
            return Some("later");
        }
        let other = sender != "user";
        let unsent = other
            && self.entries.get(id).is_some_and(|e| {
                e.acp.is_none()
                    && e.meta.kind != AgentKind::Shell
                    && e.delivery.input.pending()
                    && !e.delivery.input.edited()
                    && e.delivery.pending_enter.is_none()
                    && !e.delivery.left_typed
            });
        if !content.trim().is_empty() && (self.owner_text(id) || submit && unsent) {
            return Some("terminal_text");
        }
        let exempt = self.send_meta.now_rows.contains(send)
            || self.send_meta.steers.contains(send)
            || self.send_meta.deny_notes.contains(send)
            || crate::delivery::widget_sender(sender);
        let now = std::time::Instant::now();
        if other
            && !exempt
            && !content.trim().is_empty()
            && self
                .entries
                .get(id)
                .is_some_and(|e| e.delivery.direct_active(now))
        {
            return Some("direct");
        }
        if other
            && !exempt
            && !content.trim().is_empty()
            && self
                .entries
                .get(id)
                .is_some_and(|e| e.delivery.typing_active(now))
        {
            return Some("typing");
        }
        None
    }
    /// Gap rule: a submit of the owner's went into session `id`: its Later rows go once a turn ends after this.
    pub(super) fn owner_submitted(&mut self, id: &str) {
        let seq = self.queue.attention(id).completion_seq;
        let Some(e) = self.entries.get_mut(id) else {
            return;
        };
        e.delivery.typing_until = None; // his Enter ends his typing there
        for s in &e.meta.send_queue {
            if let Some(mark @ None) = self.send_meta.later_rows.get_mut(&s.id) {
                *mark = Some(seq);
            }
        }
    }
    /// Gap rule: the owner's choice on another sender's queued message (the knock).
    pub(super) fn knock_choice(&mut self, id: &str, send: &str, choice: Knock) -> Response {
        let row = self
            .entry(id)?
            .meta
            .send_queue
            .iter()
            .find(|s| s.id == send)
            .ok_or("send not found")?;
        if row.status != "queued" {
            return Err("send is not queued".into());
        }
        if row.sender == "user" {
            return Err("your own prompt does not wait for you".into());
        }
        if choice == Knock::Attach && (!row.submit || row.content.trim().is_empty()) {
            return Err("only a message with words can be attached".into());
        }
        if choice == Knock::Detach && !self.send_meta.attached.contains(send) {
            return Err("the message is not attached".into());
        }
        self.send_meta.now_rows.remove(send);
        self.send_meta.later_rows.remove(send);
        self.send_meta.attached.remove(send);
        match choice {
            Knock::Now => {
                self.send_meta.now_rows.insert(send.into());
            }
            Knock::Later | Knock::Detach => {
                self.send_meta.later_rows.insert(send.into(), None);
            }
            Knock::Attach => {
                self.send_meta.attached.insert(send.into());
            }
        }
        Ok(Reply::Ack)
    }
    /// Gap rule: how an attached message is named under the owner's words.
    pub(super) fn sender_name(&self, sender: &str) -> String {
        // The name goes inside a paste: no control character (an ESC would end the paste early, a CR press Enter).
        let name = self.raw_sender_name(sender);
        let shown: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
        if shown.trim().is_empty() {
            "another sender".into()
        } else {
            shown.trim().into()
        }
    }
    fn raw_sender_name(&self, sender: &str) -> String {
        if let Some(e) = self.entries.get(sender) {
            if !e.meta.label.trim().is_empty() {
                return e.meta.label.trim().into();
            }
            if let Some(seat) = &e.meta.teammate {
                return seat.clone();
            }
            return "another session".into();
        }
        if let Some(name) = sender.strip_prefix("widget:") {
            return name.into();
        }
        if sender == CORE {
            return "Nunchiro".into();
        }
        "another sender".into()
    }
    /// A queued row the flush cancels: its sender no longer owns the target, or a widget act lost its grant.
    fn send_refused(&self, id: &str, send: &crate::delivery::Send) -> bool {
        // Ticket 1081: the core's own line has no sender to check; `core_may` checks its target right before the write.
        if self.core_rows.contains(&send.id) || self.memory_rows.contains(&send.id) {
            return false;
        }
        let caller = self
            .entries
            .get(&send.sender)
            // Ticket 286: a sender whose agent quit sends nothing more (its finish line is the core's).
            .filter(|e| e.agent_live() || self.wake_rows.contains(&send.id))
            // Ticket 573 round 6 (review r5 NOTE 3): a token session's send, while its token is live.
            .filter(|e| {
                self.token_origin(&e.meta)
                    .is_none_or(|t| crate::tokens::by_caller(&self.home, &t).is_some())
            })
            .map(|e| crate::grants::Caller {
                id: send.sender.clone(),
                project: e.meta.project.clone(),
            })
            // v1a-06: SSH callers have no PTY entry in this core. Ticket 76: a local stamp is never satisfied by
            // a peer that forwards under the same id after the local session is gone.
            // Ticket 573: an outside token's send, while the token is live.
            .or_else(|| self.token_sender(&send.sender))
            .or_else(|| {
                if send.remote == Some(false) {
                    return None;
                }
                self.remote
                    .callers
                    .get(&send.sender)
                    .map(|c| crate::grants::Caller {
                        id: c.id.clone(),
                        project: c.project.clone(),
                    })
            });
        // v1b-20
        let widget = crate::delivery::widget_sender(&send.sender).then(|| {
            self.send_meta
                .widget_hashes
                .get(&send.id)
                .is_some_and(|hash| self.widget_act_current(&send.sender, hash).is_ok())
        });
        widget == Some(false)
            || (widget.is_none()
                        && send.sender != "user"
                        // Ticket 76: the flag stamped at queue time decides; a row without one fails closed.
                        && caller.as_ref().is_none_or(|c| {
                            send.remote.is_none_or(|remote| {
                                !self.grants.owns_as(remote, c, &self.entries[id].meta)
                            })
                        }))
    }
}
/// The write of a queued row or of its Enter failed: its sender is told. A refusal comes before any byte; a write that
/// broke off marks the box (`edited`).
fn write_failed(s: &mut Sessions, id: &str, send: &str, error: &str) -> &'static str {
    eprintln!("session {id} send {send} failed: {error}");
    let e = &s.entries[id];
    let wrote = e.acp.is_some() || e.delivery.input.edited();
    let why = if wrote { "write_failed" } else { "stopped" };
    room::tell_failure(s, id, send, why, wrote);
    "failed"
}
/// Gap rule: a prompt that starts with `/ ! # &` (a command, bash mode, memory, a background run) takes no attachment.
pub(super) fn joinable(text: &str) -> bool {
    !text.trim_start().starts_with(['/', '!', '#', '&'])
}
/// Gap rule: the owner's choices on a waiting message.
#[derive(PartialEq, Clone, Copy)]
pub(super) enum Knock {
    Now,
    Later,
    Attach,
    Detach,
}
/// Gap rule: another sender's line waits this long after the owner's last key for the session.
pub(super) const TYPING_QUIET: std::time::Duration = std::time::Duration::from_secs(5);
/// Type in terminal ends by itself this long after the last key in that terminal or the window's last renewal.
pub(super) const DIRECT_QUIET: std::time::Duration = std::time::Duration::from_secs(60);
// A step reads the screen only after the agent redrew it and then stayed quiet, never a stale frame. v1a-24 r3:
// an echoed Enter waits for the same quiet.
pub(super) const SWITCH_SETTLE: std::time::Duration = std::time::Duration::from_millis(100);
/// The screen reads as a dialog that the agent's own prompt region does not show, and output changed it less than
/// `SWITCH_SETTLE` ago (`Screen::unsettled`): not current for a delivery, so no text and no Enter is written. A dialog
/// still being drawn over the old input box is whole by then and is a card; text the agent only shows is still
/// there, and the send goes. shortcut: a screen that never stops drawing while it shows such text holds its sends
/// that long.
pub(super) fn shown_settling(entry: &Entry) -> bool {
    let screen = &entry.observer.screen;
    screen.unsettled(entry.meta.kind, SWITCH_SETTLE)
}

// v1a-15: the Enter goes this long after the pasted text at the latest, echoed or not.
pub(super) const SETTLE: std::time::Duration = std::time::Duration::from_secs(3);
// v1a-19 r2: a pending Enter waits this long after the paste for the observer to catch up, then is dropped.
pub(super) const ENTER_CATCH_UP: std::time::Duration = std::time::Duration::from_secs(10);
/// Claude's box shows one wholly grey row: its own suggestion. The mark of a collapsed paste or picture is the owner's,
/// whatever its colour. Known limit: a suggestion on two rows still reads as text (the safe side).
pub(super) fn grey_box(e: &Entry) -> bool {
    let screen = e.observer.screen.text();
    let row = composer(&screen, e.meta.kind).unwrap_or_default();
    e.meta.kind == AgentKind::Claude
        && e.observer.screen.composer_faint()
        && !row.starts_with("[Pasted")
        && !row.starts_with("[Image")
        && box_text(&screen, e.meta.kind).is_some_and(|t| t.trim() == row)
}
/// How long a pasted prompt may take to show in the composer before its Enter is dropped, in settle times
/// (3 s each: 21 s; a test's shorter settle shortens it alike).
pub(super) const PASTE_WAIT: u32 = 7;
// Logged only: the persisted settle marks are a fixed list (`delivery::SETTLE_MARKS`), so the row has none.
pub(super) const BEHIND: &str = "enter_dropped_behind";
/// Ticket 1094: an idle agent that shows its input box this long after a write took no turn from it.
pub(super) const INFLIGHT_IDLE: std::time::Duration = std::time::Duration::from_secs(15);
/// Ticket 1094: the wait before a user message whose Enter was dropped twice is tried again, doubled each time.
const RETRY_FIRST: std::time::Duration = std::time::Duration::from_secs(15);
const RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(300);
/// Ticket 1121: how many times a row whose Enter was dropped is pasted again; after that it waits in the queue.
pub(super) const REPASTES: u32 = 2;
/// Ticket 1121: how long a guarded row waits for a box the screen reads clean before it is stopped, and the pause
/// between two passes that starts that wait again.
pub(super) const CLEAN_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
const CLEAN_GAP: std::time::Duration = std::time::Duration::from_secs(5);
/// Ticket 1094: a Claude the queue reads as working that shows its idle input box and drew nothing this long has
/// ended its turn (ms), whatever signal was lost.
pub(crate) const IDLE_SETTLE_MS: u64 = 30_000;
/// Look 11-17 v8 N1: how long after an Enter the core looks at the input box again, and how many more Enters it
/// writes for one message.
pub(super) const SUBMIT_CHECK: std::time::Duration = std::time::Duration::from_secs(2);
const SUBMIT_TRIES: u8 = 2;
/// L6-2: in-memory delivery safety contract for one `(home, send_id)` after its Enter was written.
/// Kept as a static map (like `nudge::TURNS`) so `Sessions` in `sessions.rs` does not grow.
#[derive(Clone)]
struct Contract {
    session: String,
    incarnation: Option<String>,
    seq: u64,
    enter_ms: u64,
    first: std::time::Instant,
    last: std::time::Instant,
}
static CONTRACTS: std::sync::Mutex<
    std::collections::BTreeMap<(std::path::PathBuf, String), Contract>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());
static HAS_CONTRACTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `NUNCHIRO_SETTLE_MS` override with its safety floor (250 ms), read only when an Enter is pending.
fn settle_duration() -> std::time::Duration {
    std::env::var("NUNCHIRO_SETTLE_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(SETTLE, |ms: u64| {
            std::time::Duration::from_millis(ms.max(250))
        })
}
pub(super) fn incarnation_of(entry: &Entry) -> Option<String> {
    entry
        .pty
        .as_ref()
        .map(|pty| format!("{}:{}", pty.pid(), pty.agent_started().unwrap_or(0)))
}
pub(super) fn has_contract(home: &Path, send: &str) -> bool {
    if !HAS_CONTRACTS.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    CONTRACTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&(home.to_path_buf(), send.to_string()))
}
pub(super) fn has_contracts(home: &Path) -> bool {
    if !HAS_CONTRACTS.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    CONTRACTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .any(|(h, _)| h == home)
}
/// Earliest remaining `INFLIGHT_IDLE` timeout among open L6-2 contracts for `home` on non-working sessions.
pub(super) fn next_contract_deadline(
    home: &Path,
    working: impl Fn(&str) -> bool,
) -> Option<std::time::Duration> {
    if !HAS_CONTRACTS.load(std::sync::atomic::Ordering::Acquire) {
        return None;
    }
    let now = std::time::Instant::now();
    CONTRACTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|((h, _), c)| h == home && !working(&c.session))
        .map(|(_, c)| (c.last + INFLIGHT_IDLE).saturating_duration_since(now))
        .min()
}
fn touch_contract_last(home: &Path, send: &str, now: std::time::Instant) {
    if let Some(c) = CONTRACTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&(home.to_path_buf(), send.to_string()))
    {
        c.last = now;
    }
}
fn submit_screen_blocked(entry: &Entry, screen: &str) -> bool {
    dialog_up(screen, entry.meta.kind)
        || screen.lines().any(|l| l.trim() == "Select model")
        || shown_settling(entry)
}
/// What `mark_send` keeps of a row it retires, for the delivery record (`record_end`).
pub(super) struct Ended {
    send: String,
    /// When it was queued (ms).
    at: u64,
    settle: Option<String>,
    /// Keys, text without Enter, answers and model switches are no prompt.
    prompt: bool,
}
impl Ended {
    pub(super) fn of(row: &crate::delivery::Send) -> Self {
        Self {
            send: row.id.clone(),
            at: row.at,
            settle: row.settle.clone(),
            prompt: row.submit,
        }
    }
}
impl Sessions {
    /// The delivery record's row for send `send` of session `id`, with the agent process it went to (`pid:start`).
    fn sent_row(
        &self,
        id: &str,
        send: &str,
        outcome: &str,
        latency_ms: Option<u64>,
    ) -> crate::record::Sent {
        let incarnation = self.entries.get(id).and_then(incarnation_of);
        let state =
            (outcome == "delivered" && has_contract(&self.home, send)).then(|| "retry".into());
        crate::record::Sent {
            send_id: send.into(),
            session: id.into(),
            incarnation,
            at_ms: queue::now_ms(),
            outcome: outcome.into(),
            latency_ms,
            state,
            reason: None,
        }
    }
    /// A pending Enter of send `send` was dropped for `reason`: logged, and counted in the delivery record.
    fn enter_dropped(&self, id: &str, send: &str, reason: &str) {
        eprintln!("session {id} Enter dropped: {reason}");
        let row = self.sent_row(id, send, reason, None);
        crate::record::sent(&self.home, row, &[reason], false, false);
    }
    /// The core gave up on send `send` (`spent`): it needs a person, counted once by the caller.
    fn gave_up(&self, id: &str, send: &str) {
        let row = self.sent_row(id, send, "gave_up", None);
        crate::record::sent(&self.home, row, &["gave_up"], false, true);
    }
    /// The delivery record of a row `mark_send` retired with `status`. As before, a delivered prompt counts (resent when
    /// its Enter was dropped before: `dropped`), and a failed row once dropped needs a person unless the core gave up on
    /// it already (`spent`). Each prompt's end also keeps its send id, agent process and latency (queued to delivered);
    /// an Enter written unseen at its deadline counts as `settle_timeout`, a failed or canceled prompt by that name.
    pub(super) fn record_end(
        &self,
        id: &str,
        row: &Ended,
        status: &str,
        dropped: bool,
        spent: bool,
    ) {
        let person = status == "failed" && dropped && !spent;
        match status {
            "delivered" if row.prompt => {
                let latency = queue::now_ms().saturating_sub(row.at);
                let unseen = row.settle.as_deref() == Some("settle_timeout");
                let reasons: &[&str] = if unseen { &["settle_timeout"] } else { &[] };
                let sent = self.sent_row(id, &row.send, "delivered", Some(latency));
                crate::record::sent(&self.home, sent, reasons, dropped, false);
            }
            "failed" | "canceled" if row.prompt => {
                let sent = self.sent_row(id, &row.send, status, None);
                crate::record::sent(&self.home, sent, &[status], false, person);
            }
            _ if person => crate::record::count(&self.home, false, false, true),
            _ => {}
        }
    }
}
#[cfg(test)]
impl Sessions {
    pub(super) fn age_submitted_ready(&mut self, id: &str) {
        let by = SUBMIT_CHECK + SWITCH_SETTLE + std::time::Duration::from_millis(100);
        if let Some(entry) = self.entries.get_mut(id) {
            let offset = entry.observer.output_offset;
            if let Some(s) = entry.delivery.submitted.as_mut() {
                s.last = offset;
                s.at = std::time::Instant::now() - by;
                s.quiet = std::time::Instant::now() - by;
            }
        }
    }
    pub(super) fn age_contract(&self, send: &str, by: std::time::Duration) {
        if let Some(c) = CONTRACTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&(self.home.clone(), send.to_string()))
        {
            c.last = std::time::Instant::now() - by;
        }
    }
}
