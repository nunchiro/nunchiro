//! Per-app Hands lease state machine with monotonic time bounds, op budget, automatic
//! revocation, and a fail-closed kill-switch readiness seam.
//!
//! Leases live in memory only so any core restart revokes every active lease fail-closed.
//! Each lease is strictly bound to `(session_id, bundle_id, team_id, generation)` and covers what the app's profile
//! says (`nunchiro_safety::hands_budget`): so many non-commit actions, within a time, and no longer than its idle time
//! after the last use. Time is checked against both a monotonic `Instant` and wall-clock epoch ms, failing closed on
//! backward clock jumps.
//!
//! One app belongs to one session at a time. Every acting verb runs under an `OpHold`: one op set aside first, then
//! started, then settled. An owner card keeps its hold while it waits, so its Yes still runs once after the lease ran
//! out, and a revoke of that lease still kills it.
use super::gate::Authority;
use nunchiro_safety::{HandsBudget, hands_budget};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod runs;
pub use runs::RunLog;
pub(crate) use runs::{Auto, run_over};

/// How long a lease lasts and how many acts it covers at `Careful`, where every app starts.
pub const LEASE_MS: u64 = match CAREFUL.lease_ms {
    Some(ms) => ms,
    None => 0,
};
pub const LEASE_OPS: u32 = CAREFUL.ops;
const CAREFUL: HandsBudget = hands_budget(HandsProfile::Careful);
/// Global kill-switch shortcut label shown in the Hands Control Pane and helper menu bar.
pub const KILL_SWITCH_HOTKEY: &str = "⌃⌥⌘.";
/// How long one held op can wait: the life of an owner card and a little more, so a Yes in the last second still runs.
const HOLD_MS: u64 = crate::browser::step::STEP_EXPIRE_MS + 60_000;
/// A running op that never settles (its thread died) frees the app after this.
const RUN_MAX_MS: u64 = 120_000;
/// Two threads may read the clock and reach the lock in the other order; only a bigger step back is the clock's own.
const WALL_JITTER_MS: u64 = 1_000;
const KILL_SWITCH_ARM_WAIT: Duration = Duration::from_secs(3);

/// Public wire representation of an active Hands per-app lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseView {
    pub lease_id: String,
    pub session_id: String,
    pub bundle_id: String,
    pub team_id: String,
    pub generation: u64,
    pub ops_left: u32,
    /// What the lease started with, for "12 / 300 steps".
    #[serde(default)]
    pub ops_total: u32,
    /// Absent: the lease lasts until the chat ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at_ms: Option<u64>,
    /// The owner let this chat read the window's text under this lease. It ends with the lease.
    #[serde(default)]
    pub read_text: bool,
    #[serde(default)]
    pub profile: HandsProfile,
    /// It started without a card, because the owner lets this bot start here on its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    /// The bot whose own session this is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
}

/// What a lease is given with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Terms {
    pub profile: HandsProfile,
    pub read_text: bool,
    pub auto: bool,
    /// The session's own bot id.
    pub bot: Option<String>,
    /// Who the Digest names. `None`: the owner's own chat, whose work they saw.
    pub who: Option<String>,
    pub app_name: String,
}

impl LeaseView {
    /// What a job of this lease's chat goes to the helper under.
    pub(super) fn under(&self) -> Authority {
        Authority::Lease {
            session_id: self.session_id.clone(),
            lease_id: self.lease_id.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct LeaseRecord {
    lease_id: String,
    session_id: String,
    bundle_id: String,
    team_id: String,
    generation: u64,
    ops_left: u32,
    ops_total: u32,
    /// `None`: until the chat ends.
    expires: Option<(u64, Instant)>,
    idle_ms: u64,
    used: (u64, Instant),
    read_text: bool,
    profile: HandsProfile,
    auto: bool,
    bot: Option<String>,
}

/// One op set aside for one verb. Not `Clone`: it is spent or given back once, by `LeaseManager::settle_op`.
#[derive(Debug)]
pub struct OpHold {
    /// Set only for an action that would ask without the sealed settings.
    pub(super) revision: Option<u64>,
    id: u64,
}

impl OpHold {
    /// What a job that runs this op goes to the helper under. `owner_yes`: the owner said Yes to exactly this, so the
    /// op counts also after its lease ran out.
    pub(super) fn under(&self, owner_yes: bool) -> Authority {
        Authority::Op {
            hold: self.id,
            needs_lease: !owner_yes,
            revision: self.revision,
        }
    }

    /// The helper took this action, as the broker notes it at the hand-over.
    #[cfg(test)]
    pub(crate) fn sent(&self, leases: &LeaseManager) -> bool {
        leases.send_op(self.id, true, || Ok(())).is_ok()
    }
}

/// Distinguish spending the last op from losing the lease during the call.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Settlement {
    Active,
    Spent,
    Gone,
}

/// How a held op ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpEnd {
    Ran,
    MayHaveRun,
    NotStarted,
}

/// Accessibility errors that come back before the app is asked to do anything: the call or the app has no such action,
/// or Accessibility is off. Every other error can also follow an action that went through.
const AX_NOTHING_RAN: [i64; 5] = [
    -25201, // illegal argument
    -25205, // attribute unsupported
    -25206, // action unsupported
    -25208, // not implemented
    -25211, // API disabled
];

impl OpEnd {
    /// How an act the helper took ended. The helper hands off before its write unless the reply carries the error of
    /// the write itself (`ax_error`) or says `may_have_run`. What cannot be told for sure may have run.
    pub(super) fn of_reply(reply: &Result<Value, String>) -> Self {
        reply.as_ref().map_or(Self::MayHaveRun, Self::of_data)
    }

    pub(super) fn of_data(data: &Value) -> Self {
        if data["may_have_run"] == true || data["reason"] == "may_have_run" {
            return Self::MayHaveRun;
        }
        if data.get("handoff").and_then(Value::as_bool) != Some(true) {
            return Self::Ran;
        }
        let unsure = data
            .get("ax_error")
            .is_some_and(|code| !code.as_i64().is_some_and(|c| AX_NOTHING_RAN.contains(&c)));
        if unsure {
            Self::MayHaveRun
        } else {
            Self::NotStarted
        }
    }
}

/// Why a held op cannot start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartRefused {
    /// The session that has the app now. For the owner only: an agent never learns another chat's name.
    Busy(String),
    Revoked,
    /// The lease behind an action nobody said Yes to ran out before the helper took it.
    Over,
    NotReady,
    /// The run nobody watches is over: its budget or the time of one of its apps.
    RunOver,
}

impl StartRefused {
    /// The refusal in an agent's words.
    pub fn told(&self) -> String {
        match self {
            Self::Busy(_) => busy(),
            Self::Revoked => HandsRefusalCode::AppDenied
                .format("the lease behind this action was revoked; nothing ran"),
            Self::Over => HandsRefusalCode::AppDenied.format(
                "the lease behind this action ended before it reached the app; nothing ran",
            ),
            Self::NotReady => HandsRefusalCode::AppDenied.format(
                "hands kill-switch is not ready; leases and mutating verbs are refused fail-closed",
            ),
            Self::RunOver => run_over(),
        }
    }
}

#[derive(Debug)]
struct HoldRecord {
    id: u64,
    lease_id: String,
    session_id: String,
    bundle_id: String,
    until_ms: u64,
    running: bool,
    /// The helper took its action: from then on it may have reached the app, whatever is heard of it later.
    sent: bool,
    log_id: Option<u64>,
}

pub(super) fn busy() -> String {
    HandsRefusalCode::AppDenied.format(
        "app_busy_by_other_chat: another chat is using this app now; stop here and tell the user",
    )
}

fn before(end: (u64, Instant), now_mono: Instant, now_ms: u64) -> bool {
    now_mono < end.1 && now_ms < end.0
}

impl LeaseRecord {
    fn view(&self) -> LeaseView {
        LeaseView {
            lease_id: self.lease_id.clone(),
            session_id: self.session_id.clone(),
            bundle_id: self.bundle_id.clone(),
            team_id: self.team_id.clone(),
            generation: self.generation,
            ops_left: self.ops_left,
            ops_total: self.ops_total,
            expires_at_ms: self.expires.map(|(ms, _)| ms),
            read_text: self.read_text,
            profile: self.profile,
            auto: self.auto,
            bot: self.bot.clone(),
        }
    }

    fn is_live(&self, now_mono: Instant, now_ms: u64) -> bool {
        let before = |end| before(end, now_mono, now_ms);
        let idle_end = (
            self.used.0.saturating_add(self.idle_ms),
            self.used.1 + Duration::from_millis(self.idle_ms),
        );
        before(idle_end) && self.expires.is_none_or(before)
    }
}

#[derive(Default)]
struct LeaseState {
    guide: Option<(u64, Option<String>, u64)>,
    guide_seq: u64,
    next_generation: u64,
    last_wall_ms: u64,
    /// Readiness seam for the helper-owned Carbon `⌃⌥⌘.` global kill-switch ("No kill-switch, no
    /// lease"): defaults to `false` (fail-closed) until the verified helper registers the hotkey.
    kill_switch_ready: bool,
    /// Monotonic epoch bumped on every KillSwitch, disarm, helper disconnect, or unarmed poll so a
    /// stale in-flight `kill_switch_arm` reply can never re-arm across a concurrent stop/disarm.
    arm_epoch: u64,
    /// Set when `purge_stale` transitions the active lease set from non-empty to empty.
    expired_to_empty: bool,
    /// Bundles whose last active lease expired during a staleness sweep (for immediate eviction).
    expired_bundles: Vec<String>,
    leases: Vec<LeaseRecord>,
    next_hold: u64,
    /// Held ops. One outlives its lease's natural end, never a revoke.
    holds: Vec<HoldRecord>,
    /// The run, the breaker and the log of each session that used Hands.
    seats: HashMap<String, runs::Seat>,
}

/// Per-home in-memory manager for active Hands per-app leases.
#[derive(Default)]
pub struct LeaseManager {
    state: Mutex<LeaseState>,
}

/// Returns the isolated per-home Hands `LeaseManager`.
pub fn for_home(home: &Path) -> Arc<LeaseManager> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<LeaseManager>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

fn record_expired_bundle(expired_bundles: &mut Vec<String>, bundle_id: &str) {
    if !expired_bundles
        .iter()
        .any(|b| b.eq_ignore_ascii_case(bundle_id))
    {
        expired_bundles.push(bundle_id.to_string());
    }
}

fn check_ready(state: &LeaseState) -> Result<(), String> {
    if state.kill_switch_ready {
        return Ok(());
    }
    Err(StartRefused::NotReady.told())
}

/// The other session that has `bundle_id` now: a live lease, or an op that runs after its lease ended. An open card
/// does not count, so a chat that waits for the owner never blocks the app.
fn other_holder(state: &LeaseState, session_id: &str, bundle_id: &str) -> Option<String> {
    let other = |session: &str, bundle: &str| {
        session != session_id && bundle.eq_ignore_ascii_case(bundle_id.trim())
    };
    let lease = state.leases.iter().map(|l| (&l.session_id, &l.bundle_id));
    let running = state
        .holds
        .iter()
        .filter(|h| h.running)
        .map(|h| (&h.session_id, &h.bundle_id));
    lease
        .chain(running)
        .find(|(session, bundle)| other(session, bundle))
        .map(|(session, _)| session.clone())
}

/// The index of the session's lease for the app. Only right after `purge_stale`, which drops every lease that is over.
fn live_lease(state: &LeaseState, session: &str, bundle: &str, team: &str) -> Option<usize> {
    state.leases.iter().position(|l| {
        l.session_id == session && l.bundle_id.eq_ignore_ascii_case(bundle) && l.team_id == team
    })
}

fn no_lease(state: &LeaseState, session_id: &str, bundle_id: &str) -> String {
    if other_holder(state, session_id, bundle_id).is_some() {
        return busy();
    }
    HandsRefusalCode::AppDenied.format(
        "mutating Hands verb requires an active per-app lease; request one with hands_lease_request",
    )
}

fn purge_stale(state: &mut LeaseState, now_mono: Instant, now_ms: u64) {
    let had_leases = !state.leases.is_empty();
    if state.clock_went_back(now_ms) {
        // Backward wall-clock jump: expire all live leases and held ops fail-closed.
        for lease in &state.leases {
            record_expired_bundle(&mut state.expired_bundles, &lease.bundle_id);
        }
        state.leases.clear();
        state.holds.clear();
        state.forget_runs();
        state.last_wall_ms = now_ms;
        if had_leases {
            state.expired_to_empty = true;
        }
        return;
    }
    state.last_wall_ms = now_ms.max(state.last_wall_ms);
    state.holds.retain(|h| now_ms < h.until_ms);
    let mut dropped_bundles = Vec::new();
    let mut spent = Vec::new();
    let holds = &state.holds;
    state.leases.retain(|l| {
        // A lease whose last op is held is not over: the op may still come back.
        let ops = l.ops_left > 0 || holds.iter().any(|h| h.lease_id == l.lease_id);
        let live = ops && l.is_live(now_mono, now_ms);
        if !live {
            dropped_bundles.push(l.bundle_id.clone());
            // Not used for a while is no limit: what is left of the budget stays.
            if !ops || !l.expires.is_none_or(|end| before(end, now_mono, now_ms)) {
                spent.push(l.session_id.clone());
            }
        }
        live
    });
    for session_id in spent {
        state.note_spent(&session_id);
    }
    for bid in dropped_bundles {
        if !state
            .leases
            .iter()
            .any(|l| l.bundle_id.eq_ignore_ascii_case(&bid))
        {
            record_expired_bundle(&mut state.expired_bundles, &bid);
        }
    }
    if had_leases && state.leases.is_empty() {
        state.expired_to_empty = true;
    }
}

impl LeaseState {
    fn record(
        &mut self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        terms: &Terms,
        now_mono: Instant,
        now_ms: u64,
    ) -> LeaseRecord {
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        let lease_id = format!(
            "hlease-{}",
            crate::store::new_id().unwrap_or_else(|_| format!("g{generation}"))
        );
        let budget = hands_budget(terms.profile);
        LeaseRecord {
            lease_id,
            session_id: session_id.to_string(),
            bundle_id: bundle_id.to_string(),
            team_id: team_id.to_string(),
            generation,
            ops_left: budget.ops,
            ops_total: budget.ops,
            expires: budget.lease_ms.map(|ms| {
                (
                    now_ms.saturating_add(ms),
                    now_mono + Duration::from_millis(ms),
                )
            }),
            idle_ms: budget.idle_ms,
            used: (now_ms, now_mono),
            read_text: terms.read_text,
            profile: terms.profile,
            auto: terms.auto,
            bot: terms.bot.clone(),
        }
    }
}

impl LeaseManager {
    pub(super) fn start_guide(&self, card: Option<&str>, revision: u64) -> (u64, Option<u64>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.guide_seq = (s.guide_seq + 1).max(crate::queue::now_ms());
        let seq = s.guide_seq;
        let old = s.guide.replace((seq, card.map(str::to_owned), revision));
        (seq, old.map(|g| g.0))
    }
    pub(super) fn guide_for(&self, card: &str) -> Option<u64> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .guide
            .as_ref()
            .filter(|(_, id, _)| id.as_deref() == Some(card))
            .map(|(n, _, _)| *n)
    }
    pub(super) fn guide_active(&self, id: u64, revision: u64) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.kill_switch_ready
            && s.guide
                .as_ref()
                .is_some_and(|(n, _, r)| *n == id && *r == revision)
    }
    pub(super) fn end_guide(&self, id: u64) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .guide
            .take_if(|(n, _, _)| *n == id)
            .is_some()
    }
    /// Returns the current monotonic kill-switch arm epoch.
    pub fn arm_epoch(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .arm_epoch
    }

    /// Disarms the kill-switch fail-closed and bumps `arm_epoch`.
    pub fn disarm_kill_switch(&self) -> u64 {
        self.disarm_and_take_readiness().0
    }

    /// Read and clear readiness under the same lock so a concurrent arm cannot slip between them.
    fn disarm_and_take_readiness(&self) -> (u64, bool) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.guide = None;
        let was_ready = std::mem::take(&mut s.kill_switch_ready);
        s.arm_epoch = s.arm_epoch.saturating_add(1);
        (s.arm_epoch, was_ready)
    }

    /// Handles a passive unarmed helper poll (`HelperNext { kill_switch_ready: Some(false) }`).
    /// ONLY transitions when the manager was previously armed or held live leases: disarms,
    /// bumps `arm_epoch`, and revokes all leases, returning `Some(revoked)`. When already unarmed
    /// with zero leases, returns `None` without bumping `arm_epoch` so pending Hands cards and
    /// in-flight `kill_switch_arm` requests are never sabotaged by idle polling.
    pub fn handle_passive_unarmed_poll(&self) -> Option<Vec<(String, String)>> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.kill_switch_ready && s.leases.is_empty() {
            return None;
        }
        s.kill_switch_ready = false;
        s.arm_epoch = s.arm_epoch.saturating_add(1);
        // As every revoke: what ran and what it spent counts before the holds go.
        Some(s.drop_where(|_, _, _| true))
    }

    /// Arms `kill_switch_ready = true` ONLY if `arm_epoch` is unchanged since `expected_epoch`.
    pub fn try_arm_kill_switch_at_epoch(&self, expected_epoch: u64) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.arm_epoch != expected_epoch {
            return false;
        }
        s.kill_switch_ready = true;
        true
    }

    /// Sets whether the helper-owned global kill-switch is registered and ready.
    ///
    /// Disarming (`false`) always bumps `arm_epoch` so stale in-flight arms cannot overwrite it.
    pub fn set_kill_switch_ready(&self, ready: bool) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.kill_switch_ready = ready;
        if !ready {
            s.arm_epoch = s.arm_epoch.saturating_add(1);
        }
    }

    /// Returns `true` when `(session_id, bundle_id, team_id)` currently holds a non-expired,
    /// non-revoked lease in memory (independent of `kill_switch_ready`, for off-lock re-arming).
    pub fn has_live_lease(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_ms: u64,
    ) -> bool {
        self.live_lease(session_id, bundle_id, team_id, now_ms)
            .is_some()
    }

    /// The session's live lease for the app, whether or not the kill-switch is armed.
    pub(super) fn live_lease(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_ms: u64,
    ) -> Option<LeaseView> {
        let now_mono = Instant::now();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, now_mono, now_ms);
        s.leases
            .iter()
            .find(|l| {
                l.is_live(now_mono, now_ms)
                    && l.session_id == session_id
                    && l.bundle_id.eq_ignore_ascii_case(bundle_id)
                    && l.team_id == team_id
            })
            .map(LeaseRecord::view)
    }

    /// Returns `true` if any active non-expired lease, or an op held for an open card, targets `bundle_id`.
    pub fn has_any_lease_for_bundle(&self, bundle_id: &str, now_ms: u64) -> bool {
        let now_mono = Instant::now();
        let needle = bundle_id.trim();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, now_mono, now_ms);
        s.leases
            .iter()
            .any(|l| l.is_live(now_mono, now_ms) && l.bundle_id.eq_ignore_ascii_case(needle))
            || s.holds
                .iter()
                .any(|h| h.bundle_id.eq_ignore_ascii_case(needle))
    }

    /// Sweeps expired leases at `now_ms` and returns `(expired_to_empty, expired_bundles)` where
    /// `expired_bundles` lists every bundle that no longer has any active lease across all sessions.
    pub fn take_expiry_events(&self, now_ms: u64) -> (bool, Vec<String>) {
        let now_mono = Instant::now();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, now_mono, now_ms);
        let expired_to_empty = std::mem::take(&mut s.expired_to_empty) && s.leases.is_empty();
        let raw = std::mem::take(&mut s.expired_bundles);
        let bundles =
            raw.into_iter()
                .filter(|bid| {
                    !s.leases.iter().any(|l| {
                        l.is_live(now_mono, now_ms) && l.bundle_id.eq_ignore_ascii_case(bid)
                    }) && !s
                        .holds
                        .iter()
                        .any(|h| h.bundle_id.eq_ignore_ascii_case(bid))
                })
                .collect();
        (expired_to_empty, bundles)
    }

    pub fn is_kill_switch_ready(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kill_switch_ready
    }

    /// Fail-closed gate checked on both lease grant and leased verb dispatch.
    pub fn check_kill_switch_ready(&self) -> Result<(), String> {
        check_ready(&self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Grants a new per-app lease bound to `(session_id, bundle_id, team_id, generation)`.
    pub fn grant(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_ms: u64,
    ) -> Result<LeaseView, String> {
        self.grant_at(session_id, bundle_id, team_id, Instant::now(), now_ms)
    }

    /// Deterministic clock variant of `grant()` for unit and integration testing.
    pub fn grant_at(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_mono: Instant,
        now_ms: u64,
    ) -> Result<LeaseView, String> {
        let terms = Terms::default();
        self.replace_at(session_id, bundle_id, team_id, &terms, now_mono, now_ms)
            .map(|(view, _)| view)
    }

    /// `grant` that also says whether the session had a lease or a held op for the app before. Both end here: a new
    /// lease never adds its ops to what an older one set aside.
    pub(crate) fn replace(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        terms: &Terms,
        now_ms: u64,
    ) -> Result<(LeaseView, bool), String> {
        let now_mono = Instant::now();
        self.replace_at(session_id, bundle_id, team_id, terms, now_mono, now_ms)
    }

    fn replace_at(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        terms: &Terms,
        now_mono: Instant,
        now_ms: u64,
    ) -> Result<(LeaseView, bool), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        check_ready(&s)?;
        purge_stale(&mut s, now_mono, now_ms);
        if other_holder(&s, session_id, bundle_id).is_some() {
            return Err(busy());
        }
        let same = |session: &str, bundle: &str| {
            session == session_id && bundle.eq_ignore_ascii_case(bundle_id)
        };
        let before = s.leases.len() + s.holds.len();
        s.leases.retain(|l| !same(&l.session_id, &l.bundle_id));
        s.holds.retain(|h| !same(&h.session_id, &h.bundle_id));
        let replaced = s.leases.len() + s.holds.len() != before;
        let record = s.record(session_id, bundle_id, team_id, terms, now_mono, now_ms);
        let view = record.view();
        s.leases.push(record);
        s.note_lease(session_id, terms, now_ms);
        Ok((view, replaced))
    }

    /// Verifies that `(session_id, bundle_id, team_id)` currently holds a live, non-expired,
    /// non-revoked lease and the kill-switch is ready. `app_busy_by_other_chat` when another session has the app.
    pub fn check_active(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_ms: u64,
    ) -> Result<LeaseView, String> {
        self.check_active_at(session_id, bundle_id, team_id, Instant::now(), now_ms)
    }

    pub fn check_active_at(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_mono: Instant,
        now_ms: u64,
    ) -> Result<LeaseView, String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        check_ready(&s)?;
        purge_stale(&mut s, now_mono, now_ms);
        let Some(idx) = live_lease(&s, session_id, bundle_id, team_id) else {
            return Err(no_lease(&s, session_id, bundle_id));
        };
        // Looking at the app is using it.
        s.leases[idx].used = (now_ms, now_mono);
        s.note_used(session_id, now_ms);
        Ok(s.leases[idx].view())
    }

    /// Sets one op of the live lease aside for a verb that is about to run or for a card that waits for the owner.
    /// The returned hold is the only way to run that op, and `settle_op` is the only way to give it back.
    pub fn reserve_op(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_ms: u64,
    ) -> Result<OpHold, String> {
        self.reserve_op_at(session_id, bundle_id, team_id, Instant::now(), now_ms)
    }

    pub fn reserve_op_at(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_mono: Instant,
        now_ms: u64,
    ) -> Result<OpHold, String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        check_ready(&s)?;
        purge_stale(&mut s, now_mono, now_ms);
        let Some(idx) = live_lease(&s, session_id, bundle_id, team_id) else {
            return Err(no_lease(&s, session_id, bundle_id));
        };
        if s.run_is_over(session_id, now_ms) {
            return Err(run_over());
        }
        if s.leases[idx].ops_left == 0 {
            return Err(HandsRefusalCode::AppDenied.format(
                "this lease has no actions left; request a new one with hands_lease_request",
            ));
        }
        s.leases[idx].ops_left -= 1;
        s.leases[idx].used = (now_ms, now_mono);
        s.note_used(session_id, now_ms);
        s.note_auto_ops(idx);
        s.next_hold += 1;
        let id = s.next_hold;
        let hold = HoldRecord {
            id,
            lease_id: s.leases[idx].lease_id.clone(),
            session_id: session_id.to_string(),
            bundle_id: bundle_id.to_string(),
            until_ms: now_ms.saturating_add(HOLD_MS),
            running: false,
            sent: false,
            log_id: s.log_id(session_id),
        };
        s.holds.push(hold);
        Ok(OpHold { id, revision: None })
    }

    /// The last check before a held op reaches the helper: the hold was not revoked and no other chat has the app.
    /// Takes the app for this one op, also after the hold's lease ran out.
    pub fn start_op(&self, hold: &OpHold, now_ms: u64) -> Result<(), StartRefused> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.kill_switch_ready {
            return Err(StartRefused::NotReady);
        }
        purge_stale(&mut s, Instant::now(), now_ms);
        let Some(idx) = s.holds.iter().position(|h| h.id == hold.id) else {
            return Err(StartRefused::Revoked);
        };
        let (session, bundle) = (
            s.holds[idx].session_id.clone(),
            s.holds[idx].bundle_id.clone(),
        );
        if let Some(other) = other_holder(&s, &session, &bundle) {
            return Err(StartRefused::Busy(other));
        }
        if s.run_is_over(&session, now_ms) {
            return Err(StartRefused::RunOver);
        }
        s.holds[idx].running = true;
        s.holds[idx].until_ms = now_ms.saturating_add(RUN_MAX_MS);
        Ok(())
    }

    /// Commit a dispatch once, while the same lock excludes expiry, disarm, replacement and log flush.
    /// A later reply can refund budget, but cannot change what the helper received.
    pub(super) fn send_op(
        &self,
        hold: u64,
        needs_lease: bool,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        check()?;
        let now_ms = crate::queue::now_ms();
        let idx = Self::validate_op(&mut s, hold, needs_lease, now_ms).map_err(|e| e.told())?;
        let h = &s.holds[idx];
        let session = h.session_id.clone();
        if h.sent || h.log_id != s.log_id(&session) {
            return Err(StartRefused::Revoked.told());
        }
        s.holds[idx].sent = true;
        s.note_ran(&session, now_ms);
        Ok(())
    }

    /// Whether the lease a job was made under is still there: not revoked, not run out, not replaced by a newer one.
    pub(super) fn lease_stands(&self, session_id: &str, lease_id: &str, now_ms: u64) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, Instant::now(), now_ms);
        s.leases
            .iter()
            .any(|l| l.lease_id == lease_id && l.session_id == session_id)
    }

    /// Whether a started op may still reach the helper: the kill-switch is armed, the op was not revoked, and, when
    /// nobody said Yes to exactly it, its lease is still there.
    pub(super) fn op_stands(
        &self,
        hold: u64,
        needs_lease: bool,
        now_ms: u64,
    ) -> Result<(), StartRefused> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        Self::validate_op(&mut s, hold, needs_lease, now_ms).map(drop)
    }

    fn validate_op(
        s: &mut LeaseState,
        hold: u64,
        needs_lease: bool,
        now_ms: u64,
    ) -> Result<usize, StartRefused> {
        if !s.kill_switch_ready {
            return Err(StartRefused::NotReady);
        }
        purge_stale(s, Instant::now(), now_ms);
        let Some(idx) = s.holds.iter().position(|h| h.id == hold && h.running) else {
            return Err(StartRefused::Revoked);
        };
        let held = &s.holds[idx];
        let (session, lease_id) = (held.session_id.clone(), held.lease_id.clone());
        if needs_lease && !s.leases.iter().any(|l| l.lease_id == lease_id) {
            return Err(StartRefused::Over);
        }
        if s.run_is_over(&session, now_ms) {
            return Err(StartRefused::RunOver);
        }
        Ok(idx)
    }

    /// Ends a hold. Only an op that never reached the app goes back to the lease. Returns `true` when that ended the
    /// lease, or when the lease was already gone.
    pub fn settle_op(&self, hold: OpHold, end: OpEnd) -> bool {
        self.settle(hold, end) != Settlement::Active
    }

    pub(super) fn settle(&self, hold: OpHold, end: OpEnd) -> Settlement {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(idx) = s.holds.iter().position(|h| h.id == hold.id) else {
            return Settlement::Gone;
        };
        let hold = s.holds.remove(idx);
        let lease_id = hold.lease_id;
        let Some(idx) = s.leases.iter().position(|l| l.lease_id == lease_id) else {
            return Settlement::Gone;
        };
        if end == OpEnd::NotStarted {
            let lease = &mut s.leases[idx];
            lease.ops_left = lease.ops_left.saturating_add(1).min(lease.ops_total);
            s.note_auto_ops(idx);
        }
        let ended = s.leases[idx].ops_left == 0 && !s.holds.iter().any(|h| h.lease_id == lease_id);
        if ended {
            s.leases.remove(idx);
            s.note_spent(&hold.session_id);
            Settlement::Spent
        } else {
            Settlement::Active
        }
    }

    /// The session other than `session_id` that has this app now, for the owner's eyes only.
    pub fn held_by_other(&self, session_id: &str, bundle_id: &str, now_ms: u64) -> Option<String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, Instant::now(), now_ms);
        other_holder(&s, session_id, bundle_id)
    }

    /// `true` while an open card holds an op: what the card shows is still needed.
    fn op_held(&self) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        !s.holds.is_empty()
    }

    /// `true` while a held op runs: the kill-switch must stay armed for it even when no lease is left.
    pub fn op_running(&self) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.holds.iter().any(|h| h.running)
    }

    /// Lists all active non-expired leases, optionally scoped to one `session_id`.
    pub fn list(&self, session_scope: Option<&str>, now_ms: u64) -> Vec<LeaseView> {
        self.list_at(session_scope, Instant::now(), now_ms)
    }

    pub fn list_at(
        &self,
        session_scope: Option<&str>,
        now_mono: Instant,
        now_ms: u64,
    ) -> Vec<LeaseView> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, now_mono, now_ms);
        s.leases
            .iter()
            .filter(|l| session_scope.is_none_or(|sid| l.session_id == sid))
            .map(LeaseRecord::view)
            .collect()
    }

    /// Revokes one lease by `lease_id`, or all active leases when `lease_id` is `None`, with every op held under it.
    /// A hold can outlive its lease, so an expired lease's id still revokes. Returns the `(session_id, bundle_id)`
    /// pairs that lost something, so callers can close their cards.
    pub fn revoke(&self, lease_id: Option<&str>) -> Vec<(String, String)> {
        self.revoke_where(|id, _, _| lease_id.is_none_or(|want| want == id))
    }

    /// Revokes one lease, and every other lease and held op of the chats and apps it held (`held`, from `held_under`).
    /// A chat that was done with the app and started in it again while the revoke was on its way loses that lease too.
    pub(super) fn revoke_row(
        &self,
        lease_id: &str,
        held: &[(String, String)],
    ) -> Vec<(String, String)> {
        self.revoke_where(|id, session, bundle| {
            id == lease_id
                || held
                    .iter()
                    .any(|(sid, bid)| sid == session && bid.eq_ignore_ascii_case(bundle))
        })
    }

    /// What `revoke(lease_id)` would end now.
    pub(super) fn held_under(&self, lease_id: Option<&str>) -> Vec<(String, String)> {
        let held = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let hit = |id: &str| lease_id.is_none_or(|want| want == id);
            let leases = s.leases.iter().filter(|l| hit(&l.lease_id));
            let holds = s.holds.iter().filter(|h| hit(&h.lease_id));
            leases
                .map(|l| (l.session_id.clone(), l.bundle_id.clone()))
                .chain(holds.map(|h| (h.session_id.clone(), h.bundle_id.clone())))
                .collect()
        };
        #[cfg(test)]
        if let Some(hook) = AFTER_HELD_UNDER.with(|cell| cell.take()) {
            hook();
        }
        held
    }

    /// Immediately revokes all active leases targeting `bundle_id` and returns the sessions that lost something.
    fn revoke_bundle(&self, bundle_id: &str) -> Vec<String> {
        let needle = bundle_id.trim();
        self.revoke_where(|_, _, bundle| bundle.eq_ignore_ascii_case(needle))
            .into_iter()
            .map(|(session, _)| session)
            .collect()
    }

    /// The sessions that have a live lease or a held op for `bundle_id`.
    pub fn holders(&self, bundle_id: &str, now_ms: u64) -> Vec<String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, Instant::now(), now_ms);
        let leases = s.leases.iter().map(|l| (&l.session_id, &l.bundle_id));
        let holds = s.holds.iter().map(|h| (&h.session_id, &h.bundle_id));
        let mut sessions: Vec<String> = leases
            .chain(holds)
            .filter(|(_, bundle)| bundle.eq_ignore_ascii_case(bundle_id.trim()))
            .map(|(session, _)| session.clone())
            .collect();
        sessions.sort_unstable();
        sessions.dedup();
        sessions
    }

    /// Immediately revokes all active leases held by `session_id` and returns their `bundle_id`s.
    pub fn revoke_session(&self, session_id: &str) -> Vec<String> {
        self.revoke_where(|_, session, _| session == session_id)
            .into_iter()
            .map(|(_, bundle)| bundle)
            .collect()
    }

    /// `hit` reads `(lease_id, session_id, bundle_id)`.
    fn revoke_where(&self, hit: impl Fn(&str, &str, &str) -> bool) -> Vec<(String, String)> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.drop_where(hit)
    }
}

impl LeaseState {
    /// Ends the leases and held ops `hit` picks (`(lease_id, session_id, bundle_id)`) and returns the pairs that lost
    /// something. Sent actions already belong to the log. The last op spends the lease even on revocation.
    fn drop_where(&mut self, hit: impl Fn(&str, &str, &str) -> bool) -> Vec<(String, String)> {
        let running: Vec<_> = self
            .holds
            .iter()
            .filter(|h| h.running && hit(&h.lease_id, &h.session_id, &h.bundle_id))
            .map(|h| (h.session_id.clone(), h.lease_id.clone()))
            .collect();
        for (session_id, lease_id) in running {
            if self
                .leases
                .iter()
                .any(|l| l.lease_id == lease_id && l.ops_left == 0)
            {
                self.note_spent(&session_id);
            }
        }
        let mut lost: Vec<(String, String)> = Vec::new();
        let mut note = |session: &str, bundle: &str| {
            if !lost
                .iter()
                .any(|(sid, bid)| sid == session && bid.eq_ignore_ascii_case(bundle))
            {
                lost.push((session.to_string(), bundle.to_string()));
            }
        };
        self.leases.retain(|l| {
            let gone = hit(&l.lease_id, &l.session_id, &l.bundle_id);
            if gone {
                note(&l.session_id, &l.bundle_id);
            }
            !gone
        });
        self.holds.retain(|h| {
            let gone = hit(&h.lease_id, &h.session_id, &h.bundle_id);
            if gone {
                note(&h.session_id, &h.bundle_id);
            }
            !gone
        });
        lost
    }
}

#[cfg(test)]
std::thread_local! {
    static AFTER_HELD_UNDER: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

/// Runs once on this thread, right after the next `held_under` looked: what a chat does while a revoke is on its way.
#[cfg(test)]
pub(crate) fn set_after_held_under_hook(hook: Box<dyn FnOnce()>) {
    AFTER_HELD_UNDER.with(|cell| cell.set(Some(hook)));
}

/// The sessions that lost an app, each with the cards of its other Steps that ended with it.
pub(super) type Lost = Vec<(String, Vec<String>)>;

/// Takes an app away from every session: its leases, held ops and open Steps end, and each session that lost something
/// starts a new epoch, so an act already queued or on its way stops before its write. Returns those sessions with the
/// cards of their Steps in other apps, which the new epoch ended too.
pub(super) fn cut_bundle(home: &Path, bundle_id: &str) -> Lost {
    let lost = for_home(home).revoke_bundle(bundle_id);
    super::step::revoke_bundle(home, bundle_id);
    lost.into_iter()
        .map(|sid| {
            let others = super::steer::advance(home, &sid, super::steer::Steer::Moved);
            (sid, others)
        })
        .collect()
}

/// Synchronizes kill-switch readiness with live helper attachment and lease expiry:
/// - If a previously attached helper disconnected/went stale, disarms (`kill_switch_ready = false`,
///   bumps `arm_epoch`), revokes active leases + pending Step approvals, and aborts queued mutating jobs.
/// - Evicts per-bundle witness PNGs, AX outlines, and helper filters for every bundle whose last
///   active lease expired naturally.
/// - If the last active lease expired naturally and `disarm_helper_if_idle` is `true`, disarms and
///   purges ephemeral witness/outline state.
pub fn refresh_kill_switch_from_broker(home: &Path) {
    refresh_kill_switch_from_broker_at(home, crate::queue::now_ms());
}

/// Same as `refresh_kill_switch_from_broker` using a caller-supplied wall timestamp so callers
/// that already sampled `now_ms` never observe out-of-order timestamps across `purge_stale`.
pub fn refresh_kill_switch_from_broker_at(home: &Path, now_ms: u64) {
    refresh_kill_switch_inner(home, now_ms, true);
}

fn refresh_kill_switch_inner(home: &Path, now_ms: u64, disarm_helper_if_idle: bool) {
    let leases = for_home(home);
    let broker = super::broker::for_home(home);
    if broker.helper_disconnected_since_attach() {
        leases.disarm_kill_switch();
        let revoked = leases.revoke(None);
        super::step::revoke_all(home);
        let _ = broker.abort_queued_mutating_jobs();
        super::live::for_home(home).clear_all();
        if !revoked.is_empty() {
            super::witness::clear_all(home);
            super::log::for_home(home).clear_all();
        }
    }
    let (expired_to_empty, expired_bundles) = leases.take_expiry_events(now_ms);
    if expired_to_empty && disarm_helper_if_idle {
        disarm_if_idle(home);
    }
    // An open card outlives its lease and still shows its picture: then only the other apps' pictures go.
    if expired_to_empty && !leases.op_held() {
        if !disarm_helper_if_idle {
            super::witness::clear_all(home);
            if super::live::for_home(home).clear_all() {
                broker.request_live_stream_stop(None);
            }
            super::log::for_home(home).clear_all();
            for bid in expired_bundles {
                broker.request_witness_evict(&bid);
            }
        }
    } else if !expired_bundles.is_empty() {
        let step_log = super::log::for_home(home);
        let live = super::live::for_home(home);
        for bid in expired_bundles {
            super::witness::clear_bundle(home, &bid);
            let had_live = live.clear_bundle(&bid);
            step_log.clear_outline_for_bundle(&bid);
            broker.request_witness_evict(&bid);
            if had_live {
                broker.request_live_stream_stop(Some(&bid));
            }
        }
    }
    for bid in super::live::for_home(home).reap_expired(now_ms) {
        broker.request_live_stream_stop(Some(&bid));
    }
}

#[cfg(test)]
std::thread_local! {
    pub(super) static TEST_AFTER_ARM_PRECHECK: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Enforces *"No kill-switch, no lease"* before granting or requesting a lease (ALWAYS off-lock):
/// - Syncs disconnect/expiry state WITHOUT queuing `kill_switch_disarm` (never sabotages arming).
/// - A `kill_switch_disarm` the helper is still owed waits in the broker while the arm is on its way
///   (`Broker::arm_kill_switch`). It goes out afterwards unless the core is armed by then, so no arm
///   that fails takes it along. An arm the helper took and that still left the core unarmed asks for
///   one itself when nothing else needs the hotkey (`arm_failed`).
/// - Launches the staged helper if offline or too old (`stage::ensure_helper_running`). A helper that is still too old
///   arms nothing: it would not stop an act at the owner's word.
/// - Captures `arm_epoch` before sending `kill_switch_arm` and ONLY sets `kill_switch_ready = true`
///   if `arm_epoch` is unchanged when `kill_switch_arm` returns `armed == true`.
pub fn ensure_kill_switch_armed(home: &Path, under: &Authority) -> Result<(), String> {
    // The same question the broker asks before it starts the helper for a job: an unsaved stop,
    // waiting marker, or covering stop refuses even when another live lease keeps the hotkey armed.
    if let Some(why) = super::gate::no_start(home, under) {
        return Err(why);
    }
    #[cfg(test)]
    TEST_AFTER_ARM_PRECHECK.with(|hook| {
        if let Some(f) = hook.borrow_mut().as_mut() {
            f();
        }
    });
    refresh_kill_switch_inner(home, crate::queue::now_ms(), false);
    let leases = for_home(home);
    let broker = super::broker::for_home(home);
    if leases.is_kill_switch_ready() {
        return Ok(());
    }
    super::stage::ensure_helper_running(home);
    if !broker.status().available {
        return Err(HandsRefusalCode::AppDenied.format(
            "kill_switch_unavailable: Nunchiro Hands kill-switch is not ready; leases are refused fail-closed",
        ));
    }
    let epoch_before = leases.arm_epoch();
    let hotkey = serde_json::json!({ "hotkey": KILL_SWITCH_HOTKEY });
    broker.arm_kill_switch(hotkey, under, KILL_SWITCH_ARM_WAIT, |started, reply| {
        settle_arm(home, epoch_before, started, reply)
    })
}

/// What the core makes of the helper's answer to `kill_switch_arm`. It sets `kill_switch_ready = true` only when
/// the helper armed and `arm_epoch` is still `epoch_before`.
fn settle_arm(
    home: &Path,
    epoch_before: u64,
    started: bool,
    reply: Result<Value, String>,
) -> Result<(), String> {
    let leases = for_home(home);
    let reply = reply.map_err(|e| {
        arm_failed(home, started);
        HandsRefusalCode::AppDenied.format(&format!(
            "kill_switch_unavailable: failed to arm global hotkey ({e})"
        ))
    })?;
    let armed = reply
        .get("armed")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if armed {
        if leases.try_arm_kill_switch_at_epoch(epoch_before) {
            Ok(())
        } else {
            super::broker::for_home(home).request_disarm();
            Err(HandsRefusalCode::AppDenied.format(
                "kill_switch_unavailable: kill-switch state changed while arming; lease refused fail-closed",
            ))
        }
    } else {
        leases.disarm_kill_switch();
        let detail = reply
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("hotkey_registration_failed");
        Err(HandsRefusalCode::AppDenied.format(&format!(
            "kill_switch_unavailable: Carbon hotkey {KILL_SWITCH_HOTKEY} registration failed ({detail}); lease refused fail-closed"
        )))
    }
}

/// The helper may have registered the hotkey for this arm, or for another arm that succeeded while this one
/// was still queued. Tell it to disarm unless a lease or a running op still needs the hotkey.
fn arm_failed(home: &Path, started: bool) {
    let leases = for_home(home);
    let (_, was_ready) = leases.disarm_and_take_readiness();
    if (was_ready || started)
        && !leases.op_running()
        && leases.list(None, crate::queue::now_ms()).is_empty()
    {
        super::broker::for_home(home).request_disarm();
    }
}

/// After an op ended its lease, or an open Step without a lease closed: evicts the app's witness PNGs, outline and
/// helper filter when nothing else uses the app, and disarms when nothing uses any. Returns `true` when it evicted.
pub fn end_if_unused(home: &Path, bundle_id: &str) -> bool {
    let unused = !for_home(home).has_any_lease_for_bundle(bundle_id, crate::queue::now_ms());
    if unused {
        super::witness::clear_bundle(home, bundle_id);
        let had_live = super::live::for_home(home).clear_bundle(bundle_id);
        super::log::for_home(home).clear_outline_for_bundle(bundle_id);
        let broker = super::broker::for_home(home);
        broker.request_witness_evict(bundle_id);
        if had_live {
            broker.request_live_stream_stop(Some(bundle_id));
        }
    }
    disarm_if_idle(home);
    unused
}

/// Disarms the kill-switch and requests helper disarm if attached when no lease is left and no op runs. Ephemeral
/// witness frames and live pane state go too, unless an open card still shows them.
pub fn disarm_if_idle(home: &Path) {
    let leases = for_home(home);
    {
        let mut state = leases.state.lock().unwrap_or_else(|e| e.into_inner());
        // A running operation may outlive its lease. Leave its clock and hold to the operation.
        if state.guide.is_some() || state.holds.iter().any(|h| h.running) {
            return;
        }
        purge_stale(&mut state, Instant::now(), crate::queue::now_ms());
        if !state.leases.is_empty() {
            return;
        }
        state.kill_switch_ready = false;
        state.arm_epoch = state.arm_epoch.saturating_add(1);
    }
    // Helper's `kill_switch_disarm` handler also stops any active LiveStream & hides BotCursorOverlay.
    super::broker::for_home(home).request_disarm();
    if leases.op_held() {
        return;
    }
    super::witness::clear_all(home);
    super::live::for_home(home).clear_all();
    super::log::for_home(home).clear_all();
}

/// What a lease at `profile` covers, in the words of the card and of the session's own line.
pub fn lease_sentence(target: &super::step::HandsLeaseTarget, profile: HandsProfile) -> String {
    let budget = hands_budget(profile);
    let time = match budget.lease_ms.map(|ms| ms / 60_000) {
        Some(60) => "for up to 1 hour".to_string(),
        Some(minutes) => format!("for up to {} hours", minutes / 60),
        None => "until this chat ends".into(),
    };
    let changes = match profile {
        HandsProfile::TrustedApp => {
            "local changes run without a question, and sending, posting, deleting or paying still asks"
        }
        _ => {
            "without sending, posting, deleting or paying (every commit still asks you; payments always hand off)"
        }
    };
    format!(
        "act in {} {time} and at most {} actions, {changes}; ends after {} minutes without use, or when revoked or closed",
        target.display_name(),
        budget.ops,
        budget.idle_ms / 60_000
    )
}
