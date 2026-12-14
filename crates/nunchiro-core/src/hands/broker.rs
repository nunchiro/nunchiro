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
pub const CONTROL_POLL_WAIT: Duration = Duration::from_secs(2);
/// Consent-aware bridge read timeout (allows first-use macOS TCC dialogs).
pub const BRIDGE_WAIT: Duration = Duration::from_secs(45);
/// Consent-aware bridge write timeout (allows first-use macOS TCC dialogs without premature Unknown).
pub const BRIDGE_WRITE_WAIT: Duration = Duration::from_secs(60);
const ATTACHED: Duration = Duration::from_secs(15);
const KILL_SWITCH_EXIT_TTL: Duration = Duration::from_secs(15);
const QUEUE_MAX: usize = 8;
const EVICT_QUEUE_MAX: usize = 32;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelperProcIdentity {
    pub pid: i32,
    pub start_sec: u64,
    pub start_usec: u64,
}

/// Reads the kernel process start timestamp `(tv_sec, tv_usec)` for `pid` to defeat PID reuse.
pub fn process_start_stamp(pid: i32) -> Option<(u64, u64)> {
    if pid <= 1 {
        return None;
    }
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let rc = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if rc == size {
        Some((info.pbi_start_tvsec, info.pbi_start_tvusec))
    } else {
        None
    }
}

fn is_mutating_queued_job(job: &HandsJob) -> bool {
    if job.op != "hands_verb" {
        return false;
    }
    matches!(
        job.args
            .get("verb")
            .and_then(|v| v.get("verb"))
            .and_then(Value::as_str),
        Some("press" | "set_value" | "select" | "menu" | "scroll")
    )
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
    kill_switch_exit_pending: Option<Instant>,
    kill_switch_exit_target: Option<HelperProcIdentity>,
    kill_switch_disarm_pending: bool,
    witness_evict_bundles: VecDeque<String>,
    live_stream_stop_bundles: VecDeque<String>,
    helper_proc: Option<HelperProcIdentity>,
    helper_version: Option<String>,
    helper_protocol_version: u32,
    granted_apps: Vec<String>,
    #[cfg(test)]
    active_pollers: usize,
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
    if let Some(at) = s.kill_switch_exit_pending
        && now.saturating_duration_since(at) >= KILL_SWITCH_EXIT_TTL
    {
        s.kill_switch_exit_pending = None;
        s.kill_switch_exit_target = None;
    }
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

    /// Records the verified helper process `(pid, start_stamp)` on `HelperNext` so a core-initiated
    /// kill-switch can preempt it with `SIGTERM` after re-verifying its start timestamp.
    /// If a genuinely new `HelperProcIdentity` (different pid or start timestamp) attaches, clears
    /// any stale `kill_switch_exit_pending` left over from a previous dead helper.
    pub fn record_helper_pid(&self, pid: i32) {
        let Some((start_sec, start_usec)) = process_start_stamp(pid) else {
            return;
        };
        let incoming = HelperProcIdentity {
            pid,
            start_sec,
            start_usec,
        };
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let is_new_proc = s
            .kill_switch_exit_target
            .is_some_and(|prev| prev != incoming)
            || s.helper_proc.is_some_and(|prev| prev != incoming);
        if is_new_proc {
            s.kill_switch_exit_pending = None;
            s.kill_switch_exit_target = None;
        }
        s.helper_proc = Some(incoming);
    }

    /// Cancels any stale pending `kill_switch_disarm` so a queued disarm can never preempt an
    /// incoming `kill_switch_arm`.
    pub fn cancel_pending_disarm(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.kill_switch_disarm_pending = false;
    }

    /// Signals an attached helper to disarm its global hotkey cleanly (e.g. when the last lease ends).
    pub fn request_disarm(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            s.kill_switch_disarm_pending = true;
            self.wake.notify_all();
        }
    }

    /// Signals an attached helper to evict cached `SCContentFilter` handles for `bundle_id`.
    pub fn request_witness_evict(&self, bundle_id: &str) {
        let trimmed = bundle_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            return;
        }
        if !s
            .witness_evict_bundles
            .iter()
            .any(|b| b.eq_ignore_ascii_case(trimmed))
        {
            if s.witness_evict_bundles.len() >= EVICT_QUEUE_MAX {
                s.witness_evict_bundles.pop_front();
            }
            s.witness_evict_bundles.push_back(trimmed.to_string());
        }
        self.wake.notify_all();
    }

    /// Signals an attached helper to stop an active `SCStream` for `bundle_id` (or `"*"` for all).
    pub fn request_live_stream_stop(&self, bundle_id: Option<&str>) {
        let target = bundle_id
            .map(str::trim)
            .filter(|b| !b.is_empty())
            .unwrap_or("*");
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            return;
        }
        if !s
            .live_stream_stop_bundles
            .iter()
            .any(|b| b.eq_ignore_ascii_case(target))
        {
            if s.live_stream_stop_bundles.len() >= EVICT_QUEUE_MAX {
                s.live_stream_stop_bundles.pop_front();
            }
            s.live_stream_stop_bundles.push_back(target.to_string());
        }
        self.wake.notify_all();
    }

    /// Aborts all queued mutating jobs (without dropping `kill_switch_arm` or read-only jobs) when
    /// the kill-switch becomes unarmed or the helper disconnects.
    pub fn abort_queued_mutating_jobs(&self) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut aborted = 0u32;
        let mut kept = VecDeque::with_capacity(s.queue.len());
        while let Some(queued) = s.queue.pop_front() {
            if is_mutating_queued_job(&queued.job) {
                aborted = aborted.saturating_add(1);
                if s.waiting.contains(&queued.job.id) {
                    s.done.insert(
                        queued.job.id,
                        (
                            now,
                            Err(HandsRefusalCode::AppDenied.format(
                                "hands kill-switch is not ready; queued mutating job aborted fail-closed",
                            )),
                        ),
                    );
                }
            } else {
                kept.push_back(queued);
            }
        }
        s.queue = kept;
        if aborted > 0 {
            self.wake.notify_all();
        }
        aborted
    }

    /// Immediately aborts all in-flight helper jobs as `MAY_HAVE_RUN` (`hands_handoff: may_have_run`),
    /// drops queued jobs, wakes all waiting callers without delay, instructs any polling helper to
    /// exit (with a strict 15s TTL), and sends `SIGTERM` to the verified helper process when
    /// triggered from the core/pane. Returns `(in_flight_aborted, queued_dropped)`.
    pub fn kill_switch_abort(&self, from_helper: bool) -> (u32, u32) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let mut in_flight_aborted = 0u32;
        let mut queued_dropped = 0u32;
        let taken_ids: Vec<u64> = s.taken.drain().map(|(id, _)| id).collect();
        for id in taken_ids {
            in_flight_aborted = in_flight_aborted.saturating_add(1);
            if s.waiting.contains(&id) {
                s.done
                    .insert(id, (now, Err(KILL_SWITCH_MAY_HAVE_RUN.to_string())));
            }
        }
        while let Some(queued) = s.queue.pop_front() {
            queued_dropped = queued_dropped.saturating_add(1);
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
        s.witness_evict_bundles.clear();
        s.live_stream_stop_bundles.clear();
        let target_proc = s.helper_proc.take();
        if from_helper {
            s.polled = None;
            s.kill_switch_exit_pending = None;
            s.kill_switch_exit_target = None;
        } else if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            s.kill_switch_exit_pending = Some(now);
            s.kill_switch_exit_target = target_proc;
        }
        self.wake.notify_all();
        drop(s);
        if !from_helper
            && let Some(proc) = target_proc
            && proc.pid > 1
            && proc.pid != std::process::id() as i32
            && process_start_stamp(proc.pid) == Some((proc.start_sec, proc.start_usec))
        {
            let rc = unsafe { libc::kill(proc.pid, libc::SIGTERM) };
            if rc == 0 {
                let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if s.helper_proc.is_none() || s.helper_proc == Some(proc) {
                    s.polled = None;
                    s.helper_proc = None;
                }
            }
        }
        (in_flight_aborted, queued_dropped)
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
        self.next_with_options(helper_version, granted_apps, protocol_version, false, wait)
    }

    /// Helper long-poll supporting `control_only: true` (wakes ONLY on `kill_switch_exit`,
    /// `kill_switch_disarm`, or `witness_evict` and NEVER steals normal queued jobs).
    pub fn next_with_options(
        &self,
        helper_version: Option<String>,
        granted_apps: Vec<String>,
        protocol_version: Option<u32>,
        control_only: bool,
        wait: Duration,
    ) -> Option<HandsJob> {
        #[cfg(test)]
        let _poller_guard = {
            struct PollerGuard<'a>(&'a Broker);
            impl Drop for PollerGuard<'_> {
                fn drop(&mut self) {
                    let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.active_pollers = st.active_pollers.saturating_sub(1);
                }
            }
            PollerGuard(self)
        };
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(test)]
        {
            s.active_pollers = s.active_pollers.saturating_add(1);
        }
        let now = Instant::now();
        reap_stale(&mut s, now);
        let poller_proto = protocol_version.unwrap_or(1);
        s.polled = Some(now);
        s.saw_helper = true;
        if !control_only {
            if helper_version.is_some() {
                s.helper_version = helper_version;
            }
            s.helper_protocol_version = poller_proto;
            s.granted_apps = granted_apps;
        }
        self.wake.notify_all();
        let deadline = now + wait;
        loop {
            let check_now = Instant::now();
            reap_stale(&mut s, check_now);
            if s.kill_switch_exit_pending.take().is_some() {
                s.kill_switch_exit_target = None;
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
            if let Some(bundle_id) = s.witness_evict_bundles.pop_front() {
                return Some(HandsJob {
                    id: 0,
                    op: "witness_evict".into(),
                    args: serde_json::json!({ "bundle_id": bundle_id }),
                });
            }
            if let Some(bundle_id) = s.live_stream_stop_bundles.pop_front() {
                let args = if bundle_id == "*" {
                    serde_json::json!({})
                } else {
                    serde_json::json!({ "bundle_id": bundle_id })
                };
                return Some(HandsJob {
                    id: 0,
                    op: "live_stream_stop".into(),
                    args,
                });
            }
            if !control_only
                && let Some(pos) = s.queue.iter().position(|q| q.min_protocol <= poller_proto)
            {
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

    /// Backdates a pending `kill_switch_exit` timestamp for deterministic 15s TTL tests.
    #[cfg(test)]
    pub fn backdate_kill_switch_exit_for_test(&self, age: Duration) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = s.kill_switch_exit_pending
            && let Some(earlier) = at.checked_sub(age)
        {
            s.kill_switch_exit_pending = Some(earlier);
        }
    }

    /// Deterministically waits until at least `min_pollers` threads are blocked inside `next_with_options`.
    #[cfg(test)]
    pub fn wait_for_poller_for_test(&self, min_pollers: usize, wait: Duration) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (s, _) = self
            .wake
            .wait_timeout_while(s, wait, |st| st.active_pollers < min_pollers)
            .unwrap_or_else(|e| e.into_inner());
        s.active_pollers >= min_pollers
    }

    /// Deterministically waits until at least `min_jobs` jobs are waiting in `queue`.
    #[cfg(test)]
    pub fn wait_for_queued_job_for_test(&self, min_jobs: usize, wait: Duration) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (s, _) = self
            .wake
            .wait_timeout_while(s, wait, |st| st.queue.len() < min_jobs)
            .unwrap_or_else(|e| e.into_inner());
        s.queue.len() >= min_jobs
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
        if op == "kill_switch_arm" {
            // Atomically cancel any stale pending disarm so it can never preempt this incoming arm.
            s.kill_switch_disarm_pending = false;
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
