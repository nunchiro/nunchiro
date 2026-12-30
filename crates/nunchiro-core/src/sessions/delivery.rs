//! Per-session delivery state embedded directly inside each session `Entry`.
//!
//! Co-locating delivery state on `Entry` ensures that removing, closing, or restarting a session
//! automatically drops its in-flight mark, pending Enter, submit-verification check, and composer
//! state by construction, preventing stale cross-incarnation leaks.
use super::wake::Reached;
use crate::api::Session;
use crate::delivery::{Input, SEND_LIMIT};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// In-flight delivery state for a single session after a submit/Enter is written.
#[derive(Clone, Debug)]
pub(super) struct Inflight {
    /// Completion sequence at the time the submit/Enter was written.
    pub(super) completion_seq: u64,
    /// Monotonic time when this delivery entered flight (for idle release).
    pub(super) at: Instant,
    /// Send/request ID that put this session in flight, if initiated by a tracked send.
    /// Kept for diagnostics and test correlation even when `delivery_open` only checks `incarnation`.
    #[allow(dead_code)]
    pub(super) send_id: Option<String>,
    /// Agent process incarnation (`pid:started`) that received the send.
    pub(super) incarnation: Option<String>,
}

/// User send row whose dropped paste was left in the composer, paired with any plain text typed by
/// hand since the drop.
#[derive(Clone, Debug)]
pub(super) struct DroppedCopy {
    pub(super) send_id: String,
    /// Plain text typed by hand since the drop; `None` once an untracked key or control char went in.
    pub(super) hand_typed: Option<String>,
}

/// A bracketed-paste submit whose pasted text was written and whose Enter waits for a later tick.
pub(super) struct PendingEnter {
    pub(super) send: String,
    /// Composer state once the Enter is written; the text-only state is in effect until then.
    pub(super) input: Input,
    pub(super) offset: u64,
    pub(super) written: Instant,
    /// Output offset last seen and when it last changed.
    pub(super) last: u64,
    pub(super) quiet: Instant,
    /// Composer showed this paste at some pass: a composer that stops showing it took something else in.
    pub(super) held: bool,
    /// Paste went over a faint suggestion: Enter goes only once the box shows the paste.
    pub(super) over_suggestion: bool,
}

/// A submit whose words and Enter were written, watched until a turn starts or retries exhaust.
pub(super) struct Submitted {
    pub(super) text: String,
    /// Send ID of the delivery contract created by `entered`, if any.
    pub(super) send: Option<String>,
    /// The most that the session may do to get this Enter (`SendQueueMeta::handoffs`).
    pub(super) most: Option<crate::api::PermissionChoice>,
    /// Agent process incarnation (`pid:start`) at the Enter.
    pub(super) incarnation: Option<String>,
    /// Finished turns when the Enter went: one more, or a turn running, proves the message was taken.
    pub(super) seq: u64,
    /// Monotonic time of the first Enter (`receipt >= first`).
    pub(super) first: Instant,
    pub(super) at: Instant,
    pub(super) tries: u8,
    /// Output offset last seen and when it last changed (the box is read from a still screen only).
    pub(super) last: u64,
    pub(super) quiet: Instant,
}

/// Per-session delivery state owned directly by `Entry`.
#[derive(Default)]
pub(super) struct EntryDelivery {
    pub(super) input: Input,
    pub(super) inflight: Option<Inflight>,
    pub(super) pending_enter: Option<PendingEnter>,
    pub(super) submitted: Option<Submitted>,
    /// Input box still holds an automatic line pasted by the core whose Enter was dropped.
    pub(super) left_typed: bool,
    /// A paste whose Enter was dropped may still be in the box: no Ctrl+U went out for it while the box showed it.
    pub(super) uncleared: bool,
    /// Dropped user paste left in the box, paired with hand-typed edits since the drop.
    pub(super) dropped_copy: Option<DroppedCopy>,
    /// Owner counts as typing in the terminal until this instant.
    pub(super) typing_until: Option<Instant>,
    /// Owner is in Type-in-terminal mode until this instant.
    pub(super) direct_until: Option<Instant>,
    /// Text typed from the window composer that has not been entered yet.
    pub(super) composed: Option<String>,
    /// Composer text was queued behind a dialog or pending Enter; its follow-up Enter writes nothing.
    pub(super) held_enter: bool,
    /// The task answer in an ACP agent's running prompt, until the agent shows that it took it (`Acp::took`).
    pub(super) answer: Option<String>,
    /// Completion sequence mark required before the input box is known empty again (`seat_idle`).
    pub(super) touched: Option<u64>,
    /// Queued parent-wake provenance: `send_id -> (child_id, reached, completion_seq)`.
    pub(super) wake_keys: BTreeMap<String, (String, Reached, u64)>,
    /// Queued non-ACP hand-off picks: `send_id -> (model, effort)` that the seat must run on.
    pub(super) handoff_picks: BTreeMap<String, (Option<String>, Option<String>)>,
    /// UX-MID-01: model/effort switch queued during a turn and applied at the turn boundary.
    pub(super) next_switch: Option<super::next_switch::NextSwitch>,
    /// The mode that words of the user can give Codex (`handoff::codex_delivery`), for the comparison of a hand-off only.
    pub(super) user_mode: Option<crate::api::PermissionChoice>,
}

impl EntryDelivery {
    /// Records an in-flight submit at `completion_seq` correlated with `send_id` and `incarnation`.
    pub(super) fn mark_inflight(
        &mut self,
        completion_seq: u64,
        send_id: Option<String>,
        incarnation: Option<String>,
    ) {
        self.inflight = Some(Inflight {
            completion_seq,
            at: Instant::now(),
            send_id,
            incarnation,
        });
    }

    /// Whether this session may take its next queued send: no in-flight submit, the previous
    /// incarnation ended, a turn finished after it, or the idle composer timed out past
    /// `inflight_idle`.
    pub(super) fn delivery_open(
        &self,
        snapshot: &Session,
        current_incarnation: Option<&str>,
        composer_visible: bool,
        inflight_idle: Duration,
    ) -> bool {
        let Some(inflight) = &self.inflight else {
            return true;
        };
        if inflight.incarnation.as_deref().is_some()
            && inflight.incarnation.as_deref() != current_incarnation
        {
            return true;
        }
        snapshot.completion_seq > inflight.completion_seq
            || !snapshot.attention.working
                && Instant::now().duration_since(inflight.at) >= inflight_idle
                && composer_visible
    }

    /// Whether this entry's input box and delivery state are idle for seat replacement.
    pub(super) fn seat_idle(&self, completion_seq: u64) -> bool {
        self.composed.is_none()
            && self
                .inflight
                .as_ref()
                .is_none_or(|f| completion_seq > f.completion_seq)
            && self.touched.is_some_and(|mark| completion_seq > mark)
            && !self.input.pending()
    }

    /// True when no input, composer, pending Enter, submit check, or in-flight delivery has ever
    /// touched this session.
    pub(super) fn is_untouched(&self) -> bool {
        self.touched.is_none()
            && self.composed.is_none()
            && self.submitted.is_none()
            && self.pending_enter.is_none()
            && self.inflight.is_none()
    }

    /// Marks that text or keys went to this session's input box at the current attention state.
    pub(super) fn touch_input(&mut self, completion_seq: u64, working: bool) {
        self.touched = Some(completion_seq + u64::from(working));
    }

    /// Marks that the owner typed in this session's terminal.
    pub(super) fn mark_typing(&mut self, quiet: Duration) {
        self.typing_until = Some(Instant::now() + quiet);
    }

    /// Records a user send row whose dropped paste remains in the composer.
    pub(super) fn set_dropped_copy(&mut self, send_id: String) {
        self.dropped_copy = Some(DroppedCopy {
            send_id,
            hand_typed: Some(String::new()),
        });
    }

    /// Clears the tracked dropped copy (once cleared, pasted over, or submitted).
    pub(super) fn clear_dropped_copy(&mut self) {
        self.dropped_copy = None;
    }

    /// Whether a dropped user paste is still tracked in the box.
    pub(super) fn has_dropped_copy(&self) -> bool {
        self.dropped_copy.is_some()
    }

    /// Appends plain text typed by hand while a dropped copy is tracked; control characters or
    /// exceeding `SEND_LIMIT` makes the box unprovable (`hand_typed = None`).
    pub(super) fn record_hand_typed(&mut self, text: &str) {
        let Some(copy) = &mut self.dropped_copy else {
            return;
        };
        let plain = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        let body = plain.strip_suffix('\r').unwrap_or(&plain);
        let known = !body.chars().any(char::is_control);
        copy.hand_typed = copy
            .hand_typed
            .take()
            .filter(|t| known && t.len() + body.len() <= SEND_LIMIT)
            .map(|t| t + body);
    }

    /// Marks a tracked dropped copy unprovable after a non-Enter key edit (arrow, backspace, etc.).
    pub(super) fn invalidate_hand_typed(&mut self) {
        if let Some(copy) = &mut self.dropped_copy {
            copy.hand_typed = None;
        }
    }

    pub(super) fn typing_active(&self, now: Instant) -> bool {
        self.typing_until.is_some_and(|t| now < t)
    }

    pub(super) fn direct_active(&self, now: Instant) -> bool {
        self.direct_until.is_some_and(|t| now < t)
    }

    /// Clears composer/touch state when closing a session begins.
    pub(super) fn clear_on_close_start(&mut self) {
        self.held_enter = false;
        self.composed = None;
        self.touched = None;
    }

    /// Clears transient delivery state once a session transitions to `Closed`.
    /// Leaves `pending_enter` intact so `flush_enters`'s `!live` branch cancels the `attempting`
    /// row (and any joined rows) in `send_queue` instead of stranding them.
    pub(super) fn clear_on_closed(&mut self) {
        self.clear_on_close_start();
        self.inflight = None;
        self.submitted = None;
        self.left_typed = false;
        self.uncleared = false;
        self.dropped_copy = None;
        self.typing_until = None;
        self.direct_until = None;
        self.wake_keys.clear();
        self.handoff_picks.clear();
        self.next_switch = None;
    }

    /// Whether this entry has active per-session delivery state needing a delivery pass.
    pub(super) fn has_work(&self) -> bool {
        self.pending_enter.is_some()
            || self.submitted.is_some()
            || self.typing_until.is_some()
            || self.direct_until.is_some()
            || self.next_switch.as_ref().is_some_and(|s| s.is_active())
    }

    /// Whether a pending Enter, submit verification check, or applying/retrying switch wants fine ticks.
    pub(super) fn in_flight(&self) -> bool {
        self.pending_enter.is_some()
            || self.submitted.is_some()
            || self
                .next_switch
                .as_ref()
                .is_some_and(|s| s.is_active() && (s.is_applying() || s.rest_since.is_some()))
    }

    /// Prunes expired timers and stale dropped-copy references no longer in `meta.send_queue`.
    pub(super) fn prune(&mut self, meta: &Session, now: Instant) {
        if self.typing_until.is_some_and(|t| now >= t) {
            self.typing_until = None;
        }
        if self.direct_until.is_some_and(|t| now >= t) {
            self.direct_until = None;
        }
        if let Some(copy) = &self.dropped_copy
            && !meta.send_queue.iter().any(|s| s.id == copy.send_id)
        {
            self.dropped_copy = None;
        }
        self.wake_keys
            .retain(|send_id, _| meta.send_queue.iter().any(|s| s.id == *send_id));
        self.handoff_picks
            .retain(|send_id, _| meta.send_queue.iter().any(|s| s.id == *send_id));
    }

    /// Earliest future deadline for this entry's pending Enter or submit-verification check.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn next_enter_deadline(
        &self,
        now: Instant,
        output_offset: u64,
        behind: bool,
        settle: Duration,
        switch_settle: Duration,
        paste_wait: u32,
        enter_catch_up: Duration,
        submit_check: Duration,
    ) -> Option<Duration> {
        let mut best: Option<Duration> = None;
        let mut take_at = |at: Instant| {
            if let Some(d) = at.checked_duration_since(now) {
                best = Some(best.map_or(d, |cur| cur.min(d)));
            }
        };
        if let Some(enter) = &self.pending_enter {
            let echoed = output_offset > enter.offset;
            if echoed {
                take_at(enter.quiet + switch_settle);
                take_at(enter.written + settle * paste_wait);
            }
            take_at(enter.written + settle);
            if behind {
                take_at(enter.written + enter_catch_up);
            }
        }
        if let Some(check) = &self.submitted {
            let ready = (check.at + submit_check).max(check.quiet + switch_settle);
            if ready > now {
                take_at(ready);
            } else {
                take_at(check.at + submit_check * 5);
            }
        }
        best
    }
}
