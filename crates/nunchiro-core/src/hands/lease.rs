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
    if now_ms < state.last_wall_ms {
        // Backward wall-clock jump: expire all live leases fail-closed.
        for lease in &mut state.leases {
            lease.revoked = true;
        }
        state.leases.clear();
        state.last_wall_ms = now_ms;
        return;
    }
    state.last_wall_ms = now_ms;
    state.leases.retain(|l| l.is_live(now_mono, now_ms));
}

impl LeaseManager {
    /// Sets whether the helper-owned global kill-switch is registered and ready.
    ///
    /// Future kill-switch wiring drives this from live Carbon `RegisterEventHotKey` registration
    /// status to enforce *"No kill-switch, no lease"* fail-closed.
    pub fn set_kill_switch_ready(&self, ready: bool) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.kill_switch_ready = ready;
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

/// Enforces *"No kill-switch, no lease"* before granting or requesting a lease:
/// - Resets `kill_switch_ready = false` if a previously attached helper disconnected.
/// - If already armed, succeeds.
/// - If a verified helper is attached and not yet armed, asks it to register Carbon `⌃⌥⌘.`
///   (`kill_switch_arm`) and refuses fail-closed when registration fails.
pub fn ensure_kill_switch_armed(home: &Path) -> Result<(), String> {
    let leases = for_home(home);
    let broker = super::broker::for_home(home);
    if broker.helper_disconnected_since_attach() {
        leases.set_kill_switch_ready(false);
    }
    if leases.is_kill_switch_ready() {
        return Ok(());
    }
    if !broker.status().available {
        return Err(HandsRefusalCode::AppDenied.format(
            "kill_switch_unavailable: Nunchiro Hands kill-switch is not ready; leases are refused fail-closed",
        ));
    }
    let reply = broker
        .run_with_min_protocol(
            "kill_switch_arm",
            serde_json::json!({ "hotkey": KILL_SWITCH_HOTKEY }),
            nunchiro_wire::HANDS_PROTOCOL_VERSION,
            KILL_SWITCH_ARM_WAIT,
        )
        .map_err(|e| {
            leases.set_kill_switch_ready(false);
            HandsRefusalCode::AppDenied.format(&format!(
                "kill_switch_unavailable: failed to arm global hotkey ({e})"
            ))
        })?;
    let armed = reply
        .get("armed")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if armed {
        leases.set_kill_switch_ready(true);
        Ok(())
    } else {
        leases.set_kill_switch_ready(false);
        let detail = reply
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("hotkey_registration_failed");
        Err(HandsRefusalCode::AppDenied.format(&format!(
            "kill_switch_unavailable: Carbon hotkey {KILL_SWITCH_HOTKEY} registration failed ({detail}); lease refused fail-closed"
        )))
    }
}

/// Disarms the helper hotkey and clears ephemeral witness frames when no active leases remain
/// and a live helper is attached.
pub fn disarm_if_idle(home: &Path) {
    let leases = for_home(home);
    if !leases.list(None, crate::queue::now_ms()).is_empty() {
        return;
    }
    let broker = super::broker::for_home(home);
    if broker.status().available {
        leases.set_kill_switch_ready(false);
        broker.request_disarm();
        super::witness::clear_all(home);
    }
}

/// Core-authored sentence displayed on a Mac-app Hands Lease card.
pub fn lease_sentence(target: &super::step::HandsLeaseTarget) -> String {
    format!(
        "act in {} for up to {} minutes and at most {LEASE_OPS} non-commit actions, without sending, posting, deleting or paying (every commit still asks you; payments always hand off); ends when revoked or closed",
        target.display_name(),
        LEASE_MS / 60_000
    )
}
