//! Per-app Hands lease state machine with monotonic time bounds, op budget, automatic
//! revocation, and a fail-closed kill-switch readiness seam.
//!
//! Leases live in memory only so any core restart revokes every active lease fail-closed.
//! Each lease is strictly bound to `(session_id, bundle_id, team_id, generation)` and covers
//! up to `LEASE_OPS` non-commit actions within `LEASE_MS` (checked against both a monotonic
//! `Instant` and wall-clock epoch ms, failing closed on backward clock jumps).
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Maximum lifetime of one granted per-app Hands lease (10 minutes).
pub const LEASE_MS: u64 = 10 * 60 * 1000;
/// Maximum number of non-commit mutating verbs covered by one per-app Hands lease.
pub const LEASE_OPS: u32 = 20;
/// Global kill-switch shortcut label shown in the Hands Control Pane and helper menu bar.
pub const KILL_SWITCH_HOTKEY: &str = "⌃⌥⌘.";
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
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone)]
struct LeaseRecord {
    lease_id: String,
    session_id: String,
    bundle_id: String,
    team_id: String,
    generation: u64,
    ops_left: u32,
    expires_at_ms: u64,
    expires_at_mono: Instant,
    revoked: bool,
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
            expires_at_ms: self.expires_at_ms,
        }
    }

    fn is_live(&self, now_mono: Instant, now_ms: u64) -> bool {
        !self.revoked
            && self.ops_left > 0
            && now_mono < self.expires_at_mono
            && now_ms < self.expires_at_ms
    }
}

#[derive(Default)]
struct LeaseState {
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
    leases: Vec<LeaseRecord>,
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

fn purge_stale(state: &mut LeaseState, now_mono: Instant, now_ms: u64) {
    let had_leases = !state.leases.is_empty();
    if now_ms < state.last_wall_ms {
        // Backward wall-clock jump: expire all live leases fail-closed.
        for lease in &mut state.leases {
            lease.revoked = true;
        }
        state.leases.clear();
        state.last_wall_ms = now_ms;
        if had_leases {
            state.expired_to_empty = true;
        }
        return;
    }
    state.last_wall_ms = now_ms;
    state.leases.retain(|l| l.is_live(now_mono, now_ms));
    if had_leases && state.leases.is_empty() {
        state.expired_to_empty = true;
    }
}

impl LeaseManager {
    /// Returns the current monotonic kill-switch arm epoch.
    pub fn arm_epoch(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .arm_epoch
    }

    /// Disarms the kill-switch fail-closed and bumps `arm_epoch`.
    pub fn disarm_kill_switch(&self) -> u64 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.kill_switch_ready = false;
        s.arm_epoch = s.arm_epoch.saturating_add(1);
        s.arm_epoch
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
        let now_mono = Instant::now();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, now_mono, now_ms);
        s.leases.iter().any(|l| {
            l.is_live(now_mono, now_ms)
                && l.session_id == session_id
                && l.bundle_id.eq_ignore_ascii_case(bundle_id)
                && l.team_id == team_id
        })
    }

    /// Returns `true` if any active non-expired lease targets `bundle_id`.
    pub fn has_any_lease_for_bundle(&self, bundle_id: &str, now_ms: u64) -> bool {
        let now_mono = Instant::now();
        let needle = bundle_id.trim();
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        purge_stale(&mut s, now_mono, now_ms);
        s.leases
            .iter()
            .any(|l| l.is_live(now_mono, now_ms) && l.bundle_id.eq_ignore_ascii_case(needle))
    }

    /// Consumes and returns whether a prior staleness sweep transitioned leases from non-empty to empty.
    pub fn take_expired_to_empty(&self) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut s.expired_to_empty)
    }

    pub fn is_kill_switch_ready(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .kill_switch_ready
    }

    /// Fail-closed gate checked on both lease grant and leased verb dispatch.
    pub fn check_kill_switch_ready(&self) -> Result<(), String> {
        if !self.is_kill_switch_ready() {
            return Err(HandsRefusalCode::AppDenied.format(
                "hands kill-switch is not ready; leases and mutating verbs are refused fail-closed",
            ));
        }
        Ok(())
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
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.kill_switch_ready {
            return Err(HandsRefusalCode::AppDenied.format(
                "hands kill-switch is not ready; leases and mutating verbs are refused fail-closed",
            ));
        }
        purge_stale(&mut s, now_mono, now_ms);
        s.next_generation = s.next_generation.saturating_add(1);
        let generation = s.next_generation;
        let lease_id = format!(
            "hlease-{}",
            crate::store::new_id().unwrap_or_else(|_| format!("g{generation}"))
        );
        // Replace any previous lease for the same (session, bundle_id).
        s.leases.retain(|l| {
            !(l.session_id == session_id && l.bundle_id.eq_ignore_ascii_case(bundle_id))
        });
        let record = LeaseRecord {
            lease_id,
            session_id: session_id.to_string(),
            bundle_id: bundle_id.to_string(),
            team_id: team_id.to_string(),
            generation,
            ops_left: LEASE_OPS,
            expires_at_ms: now_ms.saturating_add(LEASE_MS),
            expires_at_mono: now_mono + Duration::from_millis(LEASE_MS),
            revoked: false,
        };
        let view = record.view();
        s.leases.push(record);
        Ok(view)
    }

    /// Verifies that `(session_id, bundle_id, team_id)` currently holds a live, non-expired,
    /// non-revoked lease with at least 1 op left and kill-switch ready.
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
        if !s.kill_switch_ready {
            return Err(HandsRefusalCode::AppDenied.format(
                "hands kill-switch is not ready; leases and mutating verbs are refused fail-closed",
            ));
        }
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
            .ok_or_else(|| {
                HandsRefusalCode::AppDenied.format(
                    "mutating Hands verb requires an active per-app lease; request one with hands_lease_request",
                )
            })
    }

    /// Atomically verifies kill-switch + active lease and decrements `ops_left` by 1.
    pub fn consume_op(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_ms: u64,
    ) -> Result<LeaseView, String> {
        self.consume_op_at(session_id, bundle_id, team_id, Instant::now(), now_ms)
    }

    pub fn consume_op_at(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        now_mono: Instant,
        now_ms: u64,
    ) -> Result<LeaseView, String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.kill_switch_ready {
            return Err(HandsRefusalCode::AppDenied.format(
                "hands kill-switch is not ready; leases and mutating verbs are refused fail-closed",
            ));
        }
        purge_stale(&mut s, now_mono, now_ms);
        let Some(idx) = s.leases.iter().position(|l| {
            l.is_live(now_mono, now_ms)
                && l.session_id == session_id
                && l.bundle_id.eq_ignore_ascii_case(bundle_id)
                && l.team_id == team_id
        }) else {
            return Err(HandsRefusalCode::AppDenied.format(
                "mutating Hands verb requires an active per-app lease; request one with hands_lease_request",
            ));
        };
        s.leases[idx].ops_left = s.leases[idx].ops_left.saturating_sub(1);
        let view = s.leases[idx].view();
        if s.leases[idx].ops_left == 0 {
            s.leases.remove(idx);
        }
        Ok(view)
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

    /// Revokes one lease by `lease_id`, or all active leases when `lease_id` is `None`.
    /// Returns the `(session_id, bundle_id)` pairs of all revoked leases so callers can purge
    /// matching pending Step approvals.
    pub fn revoke(&self, lease_id: Option<&str>) -> Vec<(String, String)> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut revoked = Vec::new();
        s.leases.retain_mut(|l| {
            let hit = lease_id.is_none_or(|id| l.lease_id == id);
            if hit {
                l.revoked = true;
                revoked.push((l.session_id.clone(), l.bundle_id.clone()));
            }
            !hit
        });
        revoked
    }

    /// Immediately revokes all active leases targeting `bundle_id` across all sessions.
    pub fn revoke_bundle(&self, bundle_id: &str) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0u32;
        s.leases.retain_mut(|l| {
            let hit = l.bundle_id.eq_ignore_ascii_case(bundle_id.trim());
            if hit {
                l.revoked = true;
                count += 1;
            }
            !hit
        });
        count
    }

    /// Immediately revokes all active leases held by `session_id`.
    pub fn revoke_session(&self, session_id: &str) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0u32;
        s.leases.retain_mut(|l| {
            let hit = l.session_id == session_id;
            if hit {
                l.revoked = true;
                count += 1;
            }
            !hit
        });
        count
    }
}

/// Synchronizes kill-switch readiness with live helper attachment and last-lease expiry:
/// - If a previously attached helper disconnected/went stale, disarms (`kill_switch_ready = false`,
///   bumps `arm_epoch`), revokes active leases + pending Step approvals, and aborts queued mutating jobs.
/// - If the last active lease expired naturally, disarms and purges ephemeral witness/outline state.
pub fn refresh_kill_switch_from_broker(home: &Path) {
    refresh_kill_switch_from_broker_at(home, crate::queue::now_ms());
}

/// Same as `refresh_kill_switch_from_broker` using a caller-supplied wall timestamp so callers
/// that already sampled `now_ms` never observe out-of-order timestamps across `purge_stale`.
pub fn refresh_kill_switch_from_broker_at(home: &Path, now_ms: u64) {
    let leases = for_home(home);
    let broker = super::broker::for_home(home);
    if broker.helper_disconnected_since_attach() {
        leases.disarm_kill_switch();
        let revoked = leases.revoke(None);
        super::step::revoke_all(home);
        let _ = broker.abort_queued_mutating_jobs();
        if !revoked.is_empty() {
            super::witness::clear_all(home);
            super::log::for_home(home).clear_all();
        }
    }
    let remaining = leases.list(None, now_ms);
    if remaining.is_empty() && leases.take_expired_to_empty() {
        disarm_if_idle(home);
    }
}

/// Enforces *"No kill-switch, no lease"* before granting or requesting a lease (ALWAYS off-lock):
/// - Syncs disconnect/expiry state via `refresh_kill_switch_from_broker`.
/// - Launches the staged helper if offline (`stage::ensure_helper_running`).
/// - Captures `arm_epoch` before sending `kill_switch_arm` and ONLY sets `kill_switch_ready = true`
///   if `arm_epoch` is unchanged when `kill_switch_arm` returns `armed == true`.
pub fn ensure_kill_switch_armed(home: &Path) -> Result<(), String> {
    refresh_kill_switch_from_broker(home);
    let leases = for_home(home);
    if leases.is_kill_switch_ready() {
        return Ok(());
    }
    let broker = super::broker::for_home(home);
    if !broker.status().available {
        super::stage::ensure_helper_running(home);
    }
    if !broker.status().available {
        return Err(HandsRefusalCode::AppDenied.format(
            "kill_switch_unavailable: Nunchiro Hands kill-switch is not ready; leases are refused fail-closed",
        ));
    }
    let epoch_before = leases.arm_epoch();
    let reply = broker
        .run_with_min_protocol(
            "kill_switch_arm",
            serde_json::json!({ "hotkey": KILL_SWITCH_HOTKEY }),
            nunchiro_wire::HANDS_PROTOCOL_VERSION,
            KILL_SWITCH_ARM_WAIT,
        )
        .map_err(|e| {
            leases.disarm_kill_switch();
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
            broker.request_disarm();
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

/// Unconditionally disarms the kill-switch, requests helper disarm if attached, and clears
/// ephemeral witness frames + live pane state when no active leases remain.
pub fn disarm_if_idle(home: &Path) {
    let leases = for_home(home);
    if !leases.list(None, crate::queue::now_ms()).is_empty() {
        return;
    }
    leases.disarm_kill_switch();
    super::broker::for_home(home).request_disarm();
    super::witness::clear_all(home);
    super::log::for_home(home).clear_all();
}

/// Core-authored sentence displayed on a Mac-app Hands Lease card.
pub fn lease_sentence(target: &super::step::HandsLeaseTarget) -> String {
    format!(
        "act in {} for up to {} minutes and at most {LEASE_OPS} non-commit actions, without sending, posting, deleting or paying (every commit still asks you; payments always hand off); ends when revoked or closed",
        target.display_name(),
        LEASE_MS / 60_000
    )
}
