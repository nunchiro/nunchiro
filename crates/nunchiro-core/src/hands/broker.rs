//! Off-lock job broker between `nunchiro-core` and `Nunchiro Hands.app`.
//!
//! Mirrors `browser::Broker`: the verified helper long-polls `hands_next` and answers via
//! `hands_done`. Bridge reads and approved writes wait off the session registry lock.
use nunchiro_wire::HandsRefusalCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const POLL_WAIT: Duration = Duration::from_secs(10);
/// Consent-aware bridge read timeout (allows first-use macOS TCC dialogs).
pub const BRIDGE_WAIT: Duration = Duration::from_secs(45);
/// Consent-aware bridge write timeout (allows first-use macOS TCC dialogs without premature Unknown).
pub const BRIDGE_WRITE_WAIT: Duration = Duration::from_secs(60);
const ATTACHED: Duration = Duration::from_secs(15);
const QUEUE_MAX: usize = 8;
const DONE_TTL: Duration = Duration::from_secs(30);
const TAKEN_DEFAULT_TTL: Duration = Duration::from_secs(65);

pub const NOT_STARTED: &str = "Nunchiro Hands did not pick up this job in time; nothing ran";
pub const MAY_HAVE_RUN: &str =
    "Nunchiro Hands took this job but did not reply in time; outcome is unknown";
/// Refusal string returned when Kill-Switch aborts an in-flight helper job.
pub const KILL_SWITCH_MAY_HAVE_RUN: &str = "hands_handoff: may_have_run: kill-switch stopped Nunchiro Hands while this action was in flight; outcome is unknown";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandsJob {
    pub id: u64,
    pub op: String,
    pub args: Value,
}

#[derive(Debug, Clone)]
struct QueuedJob {
    job: HandsJob,
    min_protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperStatus {
    pub available: bool,
    pub helper_version: Option<String>,
    pub granted_apps: Vec<String>,
}

#[derive(Default)]
struct State {
    next_id: u64,
    queue: VecDeque<QueuedJob>,
    taken: HashMap<u64, Instant>,
    waiting: HashSet<u64>,
    done: HashMap<u64, (Instant, Result<Value, String>)>,
    polled: Option<Instant>,
    saw_helper: bool,
    kill_switch_exit_pending: bool,
    kill_switch_disarm_pending: bool,
    helper_version: Option<String>,
    helper_protocol_version: u32,
    granted_apps: Vec<String>,
}

#[derive(Default)]
pub struct Broker {
    state: Mutex<State>,
    wake: Condvar,
}

/// Returns the per-home hands broker (isolated per `NUNCHIRO_HOME`).
pub fn for_home(home: &Path) -> Arc<Broker> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Broker>>>> = OnceLock::new();
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(home.to_path_buf()).or_default().clone()
}

fn reap_stale(s: &mut State, now: Instant) {
    s.taken.retain(|_, expires_at| *expires_at > now);
    s.done.retain(|id, (at, _)| {
        s.waiting.contains(id) && now.saturating_duration_since(*at) < DONE_TTL
    });
}

impl Broker {
    pub fn status(&self) -> HelperStatus {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        reap_stale(&mut s, Instant::now());
        let available = s.polled.is_some_and(|t| t.elapsed() < ATTACHED);
        HelperStatus {
            available,
            helper_version: available.then(|| s.helper_version.clone()).flatten(),
            granted_apps: if available {
                s.granted_apps.clone()
            } else {
                Vec::new()
            },
        }
    }

    /// Waits up to `wait` for a verified helper heartbeat (`next`) to attach.
    pub fn wait_until_attached(&self, wait: Duration) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let deadline = Instant::now() + wait;
        loop {
            if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            s = self
                .wake
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Returns the protocol version advertised by the currently attached helper (`0` if offline).
    pub fn helper_protocol_version(&self) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        reap_stale(&mut s, Instant::now());
        if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            s.helper_protocol_version
        } else {
            0
        }
    }

    /// Helper long-poll: updates heartbeat and waits up to `wait` for the next queued job.
    pub fn next(
        &self,
        helper_version: Option<String>,
        granted_apps: Vec<String>,
        wait: Duration,
    ) -> Option<HandsJob> {
        self.next_with_protocol(helper_version, granted_apps, None, wait)
    }

    /// Returns `true` if a helper previously attached to this home and is now offline/stale.
    pub fn helper_disconnected_since_attach(&self) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        reap_stale(&mut s, Instant::now());
        s.saw_helper && !s.polled.is_some_and(|t| t.elapsed() < ATTACHED)
    }

    /// Signals an attached helper to disarm its global hotkey cleanly (e.g. when the last lease ends).
    pub fn request_disarm(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            s.kill_switch_disarm_pending = true;
            self.wake.notify_all();
        }
    }

    /// Immediately aborts all in-flight helper jobs as `MAY_HAVE_RUN` (`hands_handoff: may_have_run`),
    /// drops queued jobs, wakes all waiting callers without delay, and instructs any polling helper
    /// to exit when triggered from the core/pane.
    pub fn kill_switch_abort(&self, from_helper: bool) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut aborted = 0u32;
        let taken_ids: Vec<u64> = s.taken.drain().map(|(id, _)| id).collect();
        for id in taken_ids {
            aborted = aborted.saturating_add(1);
            if s.waiting.contains(&id) {
                s.done
                    .insert(id, (now, Err(KILL_SWITCH_MAY_HAVE_RUN.to_string())));
            }
        }
        while let Some(queued) = s.queue.pop_front() {
            aborted = aborted.saturating_add(1);
            if s.waiting.contains(&queued.job.id) {
                s.done.insert(
                    queued.job.id,
                    (
                        now,
                        Err(HandsRefusalCode::Handoff
                            .format("kill_switch: helper stopped before job started")),
                    ),
                );
            }
        }
        s.kill_switch_disarm_pending = false;
        if from_helper {
            s.polled = None;
            s.kill_switch_exit_pending = false;
        } else if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            s.kill_switch_exit_pending = true;
        }
        self.wake.notify_all();
        aborted
    }

    /// Helper long-poll recording the helper's wire `protocol_version` (`None` defaults to v1).
    /// Only dequeues queued jobs whose per-job `min_protocol <= poller_protocol_version`.
    pub fn next_with_protocol(
        &self,
        helper_version: Option<String>,
        granted_apps: Vec<String>,
        protocol_version: Option<u32>,
        wait: Duration,
    ) -> Option<HandsJob> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        reap_stale(&mut s, now);
        let poller_proto = protocol_version.unwrap_or(1);
        s.polled = Some(now);
        s.saw_helper = true;
        if helper_version.is_some() {
            s.helper_version = helper_version;
        }
        s.helper_protocol_version = poller_proto;
        s.granted_apps = granted_apps;
        // Wake anyone waiting in `wait_until_attached`.
        self.wake.notify_all();
        let deadline = now + wait;
        loop {
            if s.kill_switch_exit_pending {
                s.kill_switch_exit_pending = false;
                s.polled = None;
                return Some(HandsJob {
                    id: 0,
                    op: "kill_switch_exit".into(),
                    args: serde_json::json!({}),
                });
            }
            if s.kill_switch_disarm_pending {
                s.kill_switch_disarm_pending = false;
                return Some(HandsJob {
                    id: 0,
                    op: "kill_switch_disarm".into(),
                    args: serde_json::json!({}),
                });
            }
            if let Some(pos) = s.queue.iter().position(|q| q.min_protocol <= poller_proto) {
                let queued = s.queue.remove(pos)?;
                s.taken
                    .insert(queued.job.id, Instant::now() + TAKEN_DEFAULT_TTL);
                return Some(queued.job);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            s = self
                .wake
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Helper completion report for job `id`.
    pub fn done(&self, id: u64, result: Result<Value, String>) -> Result<(), String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        reap_stale(&mut s, now);
        s.polled = Some(now);
        if id == 0 {
            return Ok(());
        }
        let was_taken = s.taken.remove(&id).is_some();
        if !was_taken || !s.waiting.contains(&id) {
            return Err("unknown or timed-out hands job id".into());
        }
        s.done.insert(id, (now, result));
        self.wake.notify_all();
        Ok(())
    }

    /// Queues a bridge job and waits up to `wait` for the helper's reply.
    /// Returns `(started, Result)` so callers (Effect State Machine) can distinguish
    /// `NOT_STARTED` (clean refusal) from `MAY_HAVE_RUN` (`Unknown`, hold resource blocked).
    fn run_detailed(
        &self,
        op: &str,
        args: Value,
        min_protocol: u32,
        wait: Duration,
    ) -> (bool, Result<Value, String>) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        reap_stale(&mut s, now);
        if !s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            return (
                false,
                Err(HandsRefusalCode::HelperOffline.format("Nunchiro Hands helper is not running")),
            );
        }
        if min_protocol > 0 && s.helper_protocol_version < min_protocol {
            return (
                false,
                Err(HandsRefusalCode::UnsupportedOp.format(&format!(
                    "connected Nunchiro Hands helper speaks protocol v{} (< v{min_protocol}) and cannot run witnessed precheck; upgrade Nunchiro Hands",
                    s.helper_protocol_version
                ))),
            );
        }
        if s.queue.len() + s.taken.len() >= QUEUE_MAX {
            return (
                false,
                Err(HandsRefusalCode::EffectBlocked.format("Nunchiro Hands queue is busy")),
            );
        }
        s.next_id += 1;
        let id = s.next_id;
        s.waiting.insert(id);
        s.queue.push_back(QueuedJob {
            job: HandsJob {
                id,
                op: op.to_string(),
                args,
            },
            min_protocol,
        });
        self.wake.notify_all();
        let deadline = now + wait;
        loop {
            if let Some((_, res)) = s.done.remove(&id) {
                s.waiting.remove(&id);
                return (true, res);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                s.waiting.remove(&id);
                let still_queued = s.queue.iter().any(|q| q.job.id == id);
                s.queue.retain(|q| q.job.id != id);
                // Reap the timed-out slot immediately so QUEUE_MAX can never permanently wedge.
                s.taken.remove(&id);
                s.done.remove(&id);
                if still_queued {
                    return (false, Err(NOT_STARTED.into()));
                }
                return (true, Err(MAY_HAVE_RUN.into()));
            }
            s = self
                .wake
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    pub fn run(&self, op: &str, args: Value, wait: Duration) -> Result<Value, String> {
        self.run_with_min_protocol(op, args, 0, wait)
    }

    /// Runs a non-outbox helper job only when the attached helper speaks at least `min_protocol`.
    pub fn run_with_min_protocol(
        &self,
        op: &str,
        args: Value,
        min_protocol: u32,
        wait: Duration,
    ) -> Result<Value, String> {
        if crate::outbox::is_helper_op(op) {
            return Err(HandsRefusalCode::EffectBlocked.format(&format!(
                "Layer 1 write op {op:?} requires an owner-approved OutwardPermit via run_outbox_with_permit"
            )));
        }
        self.run_detailed(op, args, min_protocol, wait).1
    }

    /// Consumes a target-bound, owner-approved `OutwardPermit` at the `OutboxEmit` sink,
    /// re-verifying sink kind, approval status, and exact payload fingerprint before dispatching.
    pub fn run_outbox_with_permit(
        &self,
        permit: nunchiro_safety::OutwardPermit,
        args: Value,
        wait: Duration,
    ) -> (bool, Result<Value, String>) {
        if permit.approval() != nunchiro_safety::OutwardApproval::OwnerApproved {
            return (
                false,
                Err(HandsRefusalCode::EffectBlocked
                    .format("outbox emit permit lacks owner approval")),
            );
        }
        let target = permit.consume();
        if target.sink != nunchiro_safety::OutwardSink::OutboxEmit {
            return (
                false,
                Err(HandsRefusalCode::EffectBlocked
                    .format("outbox emit requires an OutboxEmit permit")),
            );
        }
        let actual_hash = crate::approval::outward_call_hash(&target.target_id, &args);
        if target.target_id.trim().is_empty() || actual_hash != target.payload_fingerprint {
            return (
                false,
                Err(HandsRefusalCode::EffectBlocked
                    .format("outbox emit payload does not match permit fingerprint")),
            );
        }
        self.run_detailed(&target.target_id, args, 0, wait)
    }
}
