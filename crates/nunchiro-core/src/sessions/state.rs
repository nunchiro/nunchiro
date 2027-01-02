//! Cohesive per-area in-memory state structs owned by `Sessions`.
//!
//! Pure data holders and small self-contained maintenance helpers (zero `impl Sessions`,
//! zero `use super::*`).
use super::Closing;
use crate::{api::Session, store};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

/// ORCH-2 K7: breaker turn/crash dedup maps (zero steady-state ledger reads).
#[derive(Default)]
pub(super) struct BreakerDedup {
    pub(super) turn_seen: BTreeMap<String, u64>,
    pub(super) crash_seen: BTreeSet<String>,
}

/// Dropped closed-row token conversation origins and loss sentinel (tickets 752, 961).
#[derive(Default)]
pub(super) struct TokenOrigins {
    /// Ticket 752: the conversations of dropped Closed token rows and their origins, saved in sessions.json.
    pub(super) conversations: Vec<store::TokenConversation>,
    /// Ticket 961: a set-aside store's origins could not all be read (`store::load_all`), so any conversation may be
    /// a token's: a token's resume of one with no known origin is refused.
    pub(super) lost: bool,
}

impl TokenOrigins {
    /// Finds a dropped token row's stored origin for `(kind, resume)`, if recorded.
    pub(super) fn find(
        &self,
        kind: crate::api::AgentKind,
        resume: Option<&String>,
    ) -> Option<String> {
        self.conversations
            .iter()
            .find(|t| t.kind == kind && resume == Some(&t.conversation))
            .map(|t| t.origin.clone())
    }
}

/// In-memory send-id-keyed queue metadata (widget hashes, deny notes, steers, retries/drops, gap-rule knocks).
/// Wake-specific sets (`wake_rows`, `core_rows`, `memory_rows`, `joined_rows`) stay separate on `Sessions`.
#[derive(Default)]
pub(crate) struct SendQueueMeta {
    // v1b-20: queued widget acts by send id -> the approved hash their text was rendered from (in memory: a restart
    // never replays a queued send).
    pub(super) widget_hashes: BTreeMap<String, String>,
    /// What waits for a session that restarts (`next_switch::take`): `spawn` puts it on the next row, before its first save.
    pub(super) carried: Vec<crate::delivery::Send>,
    // V2-8e: queued deny instructions by send id (in memory, like `widget_hashes`): each waits until no prompt shows.
    pub(super) deny_notes: BTreeSet<String>,
    /// Look 11-17 v6r B5-S2-3: the answers to a Codex async question by send id (in memory, like `deny_notes`).
    pub(super) steers: BTreeSet<String>,
    /// Ticket 1085: automatic rows put back in the queue once after a dropped Enter, by send id; a second drop fails.
    pub(super) retried: BTreeSet<String>,
    /// Ticket 1094: a user message (by send id) whose Enter was dropped again waits until then before the next try.
    pub(super) retry_at: BTreeMap<String, Instant>,
    /// Ticket 1094: dropped Enters of each queued user row, by send id (in memory).
    pub(super) drops: BTreeMap<String, u32>,
    /// Ticket 1121: queued rows (by send id) the core will not paste again (`Session::stopped_sends`), in memory.
    pub(super) spent: BTreeSet<String>,
    /// Ticket 1121: by send id, when a guarded row first and last found no clean box (`CLEAN_WAIT`).
    pub(super) clean_wait: BTreeMap<String, (Instant, Instant)>,
    /// Gap rule: rows (send id) the owner said to send now: no wait for his typing, no Later.
    pub(super) now_rows: BTreeSet<String>,
    /// Gap rule: rows the owner put off until after his next prompt, by send id: `None` until a submit of his went in,
    /// then the turns finished at that moment; the row waits until a turn ends after it.
    pub(super) later_rows: BTreeMap<String, Option<u64>>,
    /// Gap rule: rows the owner attached to his next prompt; they go in with it, under his words.
    pub(super) attached: BTreeSet<String>,
    /// Why a row (by send id) cannot go in with the skills of the session's role (`role_skills::headed`). It waits until
    /// the user chose them again.
    pub(super) role_holds: BTreeMap<String, String>,
    /// Rows (send id) on which the core put that text in front. In memory only: a restart cancels every row
    /// (`cancel_queue`), so none that has the text goes out after it.
    pub(super) role_rows: BTreeSet<String>,
    /// The queued lines that say where a writer stopped, by send id (in memory): no newer core line cancels them.
    pub(crate) stop_lines: BTreeSet<String>,
    /// Hand-offs to a terminal that ran already, by send id (in memory): the most that it may do when the text goes in, and
    /// whether the log says that it may do more now.
    pub(super) handoffs: BTreeMap<String, (crate::api::PermissionChoice, bool)>,
    /// What `first_message` read off the lock, for the agent's prompt that runs next under it.
    pub(crate) stop_point: Option<crate::ledger::resume::StopPoint>,
}

impl SendQueueMeta {
    pub(super) fn retain_waiting(&mut self, waits: impl Fn(&String) -> bool) {
        self.steers.retain(&waits);
        self.retried.retain(&waits);
        self.drops.retain(|send, _| waits(send));
        self.retry_at.retain(|send, _| waits(send));
        self.spent.retain(&waits);
        self.clean_wait.retain(|send, _| waits(send));
        self.now_rows.retain(&waits);
        self.later_rows.retain(|send, _| waits(send));
        self.attached.retain(&waits);
        self.role_holds.retain(|send, _| waits(send));
        self.role_rows.retain(&waits);
        self.stop_lines.retain(&waits);
        self.handoffs.retain(|send, _| waits(send));
    }

    pub(super) fn clear_idle(&mut self) {
        self.deny_notes.clear();
        self.steers.clear();
        self.retried.clear();
        self.spent.clear();
        self.now_rows.clear();
        self.attached.clear();
        self.role_holds.clear();
        self.role_rows.clear();
        self.stop_lines.clear();
        self.handoffs.clear();
        self.drops.clear();
        self.retry_at.clear();
        self.clean_wait.clear();
        self.later_rows.clear();
    }

    pub(super) fn retain_widget_hashes(&mut self, queued: &BTreeSet<String>) {
        self.widget_hashes.retain(|id, _| queued.contains(id));
    }

    pub(super) fn waiting_retry(&self, send_id: &str) -> bool {
        self.retry_at
            .get(send_id)
            .is_some_and(|t| Instant::now() < *t)
    }

    pub(super) fn record_clean_wait(
        &mut self,
        send_id: &str,
        now: Instant,
        gap: std::time::Duration,
        limit: std::time::Duration,
    ) -> bool {
        let wait = self
            .clean_wait
            .entry(send_id.to_string())
            .or_insert((now, now));
        *wait = if now.duration_since(wait.1) > gap {
            (now, now)
        } else {
            (wait.0, now)
        };
        now.duration_since(wait.0) >= limit
    }
}

/// Cached board observation error, rows, and last observation timestamp (v1b-15, S9).
#[derive(Default)]
pub(super) struct BoardCache {
    pub(super) error: Option<String>,
    pub(super) rows: Option<(u64, Vec<Session>)>,
    pub(super) observed: Option<(u64, Instant)>,
    /// The last tick went well and more follow (`kept_current`), so a read observes nothing itself. A core without its
    /// loop (most tests) never sets it.
    pub(super) ticked: bool,
}

/// Close/resume lifecycle holds: ACP resume rows, Undo hold rows, closed scrollback views, and active undo window.
#[derive(Default)]
pub(super) struct CloseHold {
    /// Ticket 1130 B-L3 round 3: by resumed ACP session, the rows it continues until `session/load` succeeds.
    pub(super) acp_loading: BTreeMap<String, Vec<String>>,
    /// Ticket 1130 B-L3 round 5: rows an Undo is about to continue (`hold_row`), exempt from `drop_closed`.
    pub(super) held_rows: BTreeSet<String>,
    // v1a-68 r3 (needs 78): closed shells whose view is held in memory, oldest first, at most CLOSED_VIEWS.
    pub(super) closed_views: VecDeque<String>,
    // V2-6d: the one stopped or done session closed less than CLOSE_UNDO_MS ago, out of `entries` and sessions.json.
    pub(super) closing: Option<Closing>,
    /// Live writer seats whose process handles were taken off-lock for a stop-first hand-off exit wait.
    pub(super) handoff_stopping: BTreeSet<String>,
    /// Detached rollback targets (e.g. unsaved ACP starts whose initial `save()` failed) awaiting
    /// off-lock stop and exit proof before clearing `handoff_stopping`, `acp_loading`, and removing the row.
    pub(super) pending_off_lock_stops: Vec<super::handoff_acp::OffLockStop>,
    /// Failed stop/rollback exit-proof reservations held across `refresh()` and owner `close()`
    /// until every tracked process/terminal group is proved exited.
    pub(super) exit_proof_holds: BTreeMap<String, super::exit_proof::ExitProofHold>,
}
