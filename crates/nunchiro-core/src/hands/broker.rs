//! Off-lock job broker between `nunchiro-core` and `Nunchiro Hands.app`.
//!
//! Mirrors `browser::Broker`: the verified helper long-polls `hands_next` and answers via
//! `hands_done`. Bridge reads and approved writes wait off the session registry lock.
use super::gate::{self, Authority};
use super::lease::OpEnd;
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
/// Waiting cancels, pins and unpins. Each is there once for its session or card, so only a storm reaches the cap.
const CONTROL_QUEUE_MAX: usize = 64;
/// How long an outdated helper gets to exit before a new one is launched.
const OUTDATED_EXIT_WAIT: Duration = Duration::from_secs(2);
const DONE_TTL: Duration = Duration::from_secs(30);
const TAKEN_DEFAULT_TTL: Duration = Duration::from_secs(65);
/// How long a late reply to a job whose caller gave up is still passed on to its session.
const LATE_TTL: Duration = Duration::from_secs(120);

/// The job that registers the helper's hotkey. It runs only through `Broker::arm_kill_switch`.
const ARM_OP: &str = "kill_switch_arm";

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
    /// Whether it writes, and the oldest helper that may have it.
    class: gate::Class,
    /// Of a read of an app or an act in it.
    ticket: Option<AppTicket>,
    /// Who it is for and what must still stand when the helper takes it.
    under: Authority,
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

/// Ends the helper process, unless its pid is another process by now.
fn terminate(proc: HelperProcIdentity) -> bool {
    proc.pid > 1
        && proc.pid != std::process::id() as i32
        && process_start_stamp(proc.pid) == Some((proc.start_sec, proc.start_usec))
        // SAFETY: the pid is positive, not this process, and was just checked to be the helper's.
        && unsafe { libc::kill(proc.pid, libc::SIGTERM) } == 0
}

/// Adds a control op. A newer one for the same session (`hands_cancel`) or the same card (pins) takes the place of the
/// one that still waits: the helper needs the last word only. At the cap the oldest pin goes before any cancel.
fn push_control(queue: &mut VecDeque<(&'static str, Value)>, op: &'static str, args: Value) {
    let key = |op: &str| match op {
        "hands_cancel" => "caller_key",
        _ => "card_id",
    };
    let cancel = op == "hands_cancel";
    queue.retain(|(waiting, old)| {
        (*waiting == "hands_cancel") != cancel || old[key(waiting)] != args[key(op)]
    });
    if queue.len() >= CONTROL_QUEUE_MAX {
        let pin = queue.iter().position(|(op, _)| *op != "hands_cancel");
        queue.remove(pin.unwrap_or(0));
    }
    queue.push_back((op, args));
}

/// The reply to an acting job whose caller had stopped waiting.
#[derive(Debug, Clone, PartialEq)]
pub struct LateReply {
    pub caller_key: String,
    pub result_id: String,
    pub result: Result<Value, String>,
}

impl LateReply {
    /// The line its session hears.
    pub(super) fn line(&self) -> String {
        let id = &self.result_id;
        let why = match &self.result {
            Ok(data) => data
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("handed off"),
            Err(e) => e,
        };
        match OpEnd::of_reply(&self.result) {
            OpEnd::NotStarted => format!(
                "The late answer to your Hands action {id} is here: it did not run ({why}). Take a fresh snapshot before you go on."
            ),
            OpEnd::Ran => format!(
                "The late answer to your Hands action {id} is here: it ran once. Do not repeat it. Take a fresh snapshot to see the result."
            ),
            OpEnd::MayHaveRun => format!(
                "The late answer to your Hands action {id} is here: it may have run ({why}). Do not repeat it. Take a fresh snapshot and look first."
            ),
        }
    }
}

/// Whether a helper job acts in an app. It asks `verbs::verb_act`, the same match that decides how a verb is
/// dispatched, so a verb can never run as acting and be cancelled as a read. A verb this build cannot read acts.
fn acts(op: &str, args: &Value) -> bool {
    let verb_acts = || {
        args.get("verb")
            .and_then(|v| nunchiro_wire::HandVerb::deserialize(v).ok())
            .is_none_or(|verb| super::verbs::verb_act(&verb).is_some())
    };
    op == "guide_preview" || op == super::fill::FILL_OP || (op == "hands_verb" && verb_acts())
}

/// The session an acting job runs for and the steering epoch it was asked under.
fn steered_by(op: &str, args: &Value) -> Option<(String, u64)> {
    let caller = args.get("caller_key").and_then(Value::as_str)?;
    let epoch = args
        .get("steering_epoch")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    acts(op, args).then(|| (caller.to_string(), epoch))
}

/// Upper bits of every job id, new for each core start: the reply to a job of an earlier core never matches a job of
/// this one.
fn boot_nonce() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    static NONCE: OnceLock<u64> = OnceLock::new();
    *NONCE.get_or_init(|| {
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        ((random >> 33) | 1) << 32
    })
}

struct Done {
    at: Instant,
    /// `false`: the job ended in the queue, and the helper never saw it.
    started: bool,
    result: Result<Value, String>,
}

impl Done {
    fn new(started: bool, result: Result<Value, String>) -> Self {
        Self {
            at: Instant::now(),
            started,
            result,
        }
    }
}

#[derive(Default)]
struct State {
    hide_guide: Option<u64>,
    next_id: u64,
    queue: VecDeque<QueuedJob>,
    taken: HashMap<u64, Instant>,
    waiting: HashSet<u64>,
    done: HashMap<u64, Done>,
    polled: Option<Instant>,
    saw_helper: bool,
    kill_switch_exit_pending: Option<Instant>,
    kill_switch_exit_target: Option<HelperProcIdentity>,
    /// The helper is owed a `kill_switch_disarm`. No arm takes it away: it waits while one is on its way (`arming`)
    /// and goes out after that, unless the core is armed by then.
    kill_switch_disarm_pending: bool,
    /// Arms on their way, each from its job to what the core made of the answer (`Broker::arm_kill_switch`).
    arming: usize,
    witness_evict_bundles: VecDeque<String>,
    live_stream_stop_bundles: VecDeque<String>,
    /// `hands_cancel`, `snapshot_pin` and `snapshot_unpin`, in the order they were asked (`push_control`).
    control: VecDeque<(&'static str, Value)>,
    /// Per session: acting jobs asked under an older steering epoch than this never start.
    steer_floor: HashMap<String, u64>,
    /// Per app, in lower case: how often it was closed to reads and acts for a secret (`close_app`).
    closed: HashMap<String, u64>,
    /// Acting jobs the helper took and whose caller gave up, with their session.
    late: HashMap<u64, (Instant, String)>,
    /// Who uses which app, for the helper's menu bar item: what it was told last, and whether that still waits.
    menu: Value,
    menu_waits: bool,
    helper_proc: Option<HelperProcIdentity>,
    helper_version: Option<String>,
    helper_protocol_version: u32,
    granted_apps: Vec<String>,
    #[cfg(test)]
    active_pollers: usize,
}

/// What a read of an app or an act in it was let in with. A secret that goes into the app since then ends it, also when
/// the sign-in lock is gone again by the time anyone looks.
#[derive(Debug, Clone)]
pub struct AppTicket {
    bundle_id: String,
    closed: u64,
}

impl AppTicket {
    pub fn bundle_id(&self) -> &str {
        &self.bundle_id
    }

    fn holds(&self, s: &State) -> bool {
        let now = s.closed.get(&self.bundle_id.to_lowercase());
        now.copied().unwrap_or(0) == self.closed
    }
}

pub struct Broker {
    /// The home whose stops and leases every job is checked against.
    home: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
}

/// One arm on its way. While any is, the helper gets no `kill_switch_disarm`.
struct Arming<'a>(&'a Broker);

impl Drop for Arming<'_> {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        s.arming = s.arming.saturating_sub(1);
        // A poll that waits may hand out the disarm now.
        self.0.wake.notify_all();
    }
}

/// What the one check says of a job at this moment.
enum Verdict {
    Go,
    /// The helper that asks is too old for it: it waits for a newer one.
    Wait,
    /// It never starts, and its caller hears why.
    End(String),
}

/// Returns the per-home hands broker (isolated per `NUNCHIRO_HOME`).
pub fn for_home(home: &Path) -> Arc<Broker> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Broker>>>> = OnceLock::new();
    // The same key as `lease::for_home`: one home, one broker, however it is spelled.
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key.clone())
        .or_insert_with(|| {
            Arc::new(Broker {
                home: key,
                state: Mutex::default(),
                wake: Condvar::default(),
            })
        })
        .clone()
}

fn reap_stale(s: &mut State, now: Instant) {
    s.taken.retain(|_, expires_at| *expires_at > now);
    s.late
        .retain(|_, (at, _)| now.saturating_duration_since(*at) < LATE_TTL);
    s.done.retain(|id, done| {
        s.waiting.contains(id) && now.saturating_duration_since(done.at) < DONE_TTL
    });
    if let Some(at) = s.kill_switch_exit_pending
        && now.saturating_duration_since(at) >= KILL_SWITCH_EXIT_TTL
    {
        s.kill_switch_exit_pending = None;
        s.kill_switch_exit_target = None;
    }
}

fn result_id(job: u64) -> String {
    format!("hr-{job:x}")
}

/// Ends every queued job `hit` picks with the refusal `why`, as a job that never started.
fn end_queued(
    s: &mut State,
    why: &str,
    hit: impl Fn(&HandsJob, Option<&AppTicket>) -> bool,
) -> u32 {
    let (gone, kept): (VecDeque<_>, VecDeque<_>) = s
        .queue
        .drain(..)
        .partition(|queued| hit(&queued.job, queued.ticket.as_ref()));
    s.queue = kept;
    for queued in &gone {
        if s.waiting.contains(&queued.job.id) {
            s.done
                .insert(queued.job.id, Done::new(false, Err(why.to_string())));
        }
    }
    gone.len() as u32
}

/// The next job that jumps the queue and that no caller waits for.
fn control_job(broker: &Broker, s: &mut State) -> Option<HandsJob> {
    let job = |op: &str, args: Value| HandsJob {
        id: 0,
        op: op.into(),
        args,
    };
    if s.kill_switch_exit_pending.take().is_some() {
        s.kill_switch_exit_target = None;
        s.polled = None;
        return Some(job("kill_switch_exit", serde_json::json!({})));
    }
    if let Some(id) = s.hide_guide.take() {
        return Some(job("guide_hide", serde_json::json!({"guide_id":id})));
    }
    if let Some(disarm) = broker.owed_disarm(s) {
        return Some(disarm);
    }
    if let Some(bundle_id) = s.witness_evict_bundles.pop_front() {
        let args = serde_json::json!({ "bundle_id": bundle_id });
        return Some(job("witness_evict", args));
    }
    if let Some(bundle_id) = s.live_stream_stop_bundles.pop_front() {
        let args = if bundle_id == "*" {
            serde_json::json!({})
        } else {
            serde_json::json!({ "bundle_id": bundle_id })
        };
        return Some(job("live_stream_stop", args));
    }
    if std::mem::take(&mut s.menu_waits) {
        return Some(job("menu_status", serde_json::json!({ "rows": s.menu })));
    }
    let (op, args) = s.control.pop_front()?;
    Some(job(op, args))
}

impl Broker {
    /// The one check of a job against the owner's stops, what it was made under, the sign-in lock of its app, the
    /// steering of its chat and the helper's protocol. Asked when the job comes in, when a helper takes it, and for a
    /// read again when its answer is back; nothing else lets a job through.
    fn verdict(
        &self,
        s: &State,
        queued: &QueuedJob,
        helper_protocol: u32,
        dispatch: bool,
    ) -> Verdict {
        if queued.job.args["guide_id"].as_u64().is_some_and(|id| {
            !super::lease::for_home(&self.home)
                .guide_active(id, super::authority::revision(&self.home))
        }) {
            return Verdict::End(super::guide::refused());
        }
        if queued.job.args["batch_until_ms"]
            .as_u64()
            .is_some_and(|end| crate::queue::now_ms() >= end)
        {
            return Verdict::End(NOT_STARTED.into());
        }
        if queued.ticket.as_ref().is_some_and(|t| !t.holds(s)) {
            return Verdict::End(super::steer::SIGNED_IN.told());
        }
        if let Some((caller, epoch)) = steered_by(&queued.job.op, &queued.job.args)
            && s.steer_floor
                .get(&caller)
                .is_some_and(|floor| epoch < *floor)
        {
            return Verdict::End(NOT_STARTED.into());
        }
        // For an actual write under a hold, the check and accounting are one lease transaction.
        if dispatch
            && !queued.class.reads
            && matches!(queued.under, Authority::Op { .. })
            && queued.class.floor <= helper_protocol
        {
            return match gate::sent(&self.home, &queued.under) {
                Ok(()) => Verdict::Go,
                Err(why) => Verdict::End(why),
            };
        }
        if let Some(why) = gate::refusal(&self.home, &queued.under) {
            return Verdict::End(why);
        }
        if queued.class.floor > helper_protocol {
            return Verdict::Wait;
        }
        Verdict::Go
    }

    /// The first waiting job that may go to a helper of `protocol` now. A job that its stop, its lease or its chat's
    /// steering ended is told as not started; one that needs a newer helper stays.
    fn hand_over(&self, s: &mut State, protocol: u32) -> Option<HandsJob> {
        let mut at = 0;
        while at < s.queue.len() {
            let verdict = self.verdict(s, &s.queue[at], protocol, true);
            match verdict {
                Verdict::Go => {
                    let queued = s.queue.remove(at)?;
                    s.taken
                        .insert(queued.job.id, Instant::now() + TAKEN_DEFAULT_TTL);
                    return Some(queued.job);
                }
                Verdict::Wait => at += 1,
                Verdict::End(why) => {
                    let ended = s.queue.remove(at)?;
                    if s.waiting.contains(&ended.job.id) {
                        s.done.insert(ended.job.id, Done::new(false, Err(why)));
                    }
                    self.wake.notify_all();
                }
            }
        }
        None
    }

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
        if s.helper_proc != Some(incoming) {
            // A new process knows nothing yet.
            s.menu_waits = !s.menu.is_null();
        }
        s.helper_proc = Some(incoming);
    }

    /// Tells the helper who uses which app now, when that changed.
    pub(crate) fn show_in_menu(&self, rows: Value) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.menu != rows {
            s.menu = rows;
            s.menu_waits = true;
            self.wake.notify_all();
        }
    }

    /// Signals an attached helper to disarm its global hotkey cleanly (e.g. when the last lease ends). `owed_disarm`
    /// says when it goes out.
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

    /// Tells an attached helper about a pin. A detached helper has none.
    fn request_pin(&self, op: &'static str, args: Value) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            push_control(&mut s.control, op, args);
            self.wake.notify_all();
        }
    }

    /// Keeps the snapshot behind an open card in the helper, whatever else is read meanwhile.
    pub fn pin_snapshot(&self, caller_key: &str, snapshot_id: &str, card_id: &str) {
        self.request_pin(
            "snapshot_pin",
            serde_json::json!({ "caller_key": caller_key, "snapshot_id": snapshot_id, "card_id": card_id }),
        );
    }

    /// The card is closed: its snapshot is an ordinary one again.
    pub fn unpin_snapshot(&self, card_id: &str) {
        self.request_pin("snapshot_unpin", serde_json::json!({ "card_id": card_id }));
    }

    /// The session was steered: its acting jobs asked under an epoch older than `epoch` never start. Queued ones end
    /// as "nothing ran", and a running one is told to stop before its write.
    pub fn abort_queued_for(&self, caller_key: &str, epoch: u64) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let floor = s.steer_floor.entry(caller_key.to_string()).or_default();
        *floor = epoch.max(*floor);
        let cancel = serde_json::json!({ "caller_key": caller_key, "epoch": *floor });
        let aborted = end_queued(&mut s, NOT_STARTED, |job, _| {
            steered_by(&job.op, &job.args)
                .is_some_and(|(key, asked)| key == caller_key && asked < epoch)
        });
        // Under the same lock, so a newer cancel never gives way to this one.
        if s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            push_control(&mut s.control, "hands_cancel", cancel);
        }
        self.wake.notify_all();
        aborted
    }

    /// Lets one read or one act into an app. Take it before the checks of the sign-in lock: a lock that comes after them
    /// ends it.
    pub fn app_ticket(&self, bundle_id: &str) -> AppTicket {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let bundle_id = bundle_id.trim().to_string();
        let closed = s.closed.get(&bundle_id.to_lowercase());
        AppTicket {
            closed: closed.copied().unwrap_or(0),
            bundle_id,
        }
    }

    pub(super) fn hide_guide(&self, id: u64) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.hide_guide = Some(id.max(s.hide_guide.unwrap_or(0)));
        self.wake.notify_all();
    }

    /// Ends every ticket of an app, once its lock is written and before its drain. What still waits for the helper never
    /// starts; the helper takes one job at a time, so its answer to the drain comes after all that it had.
    pub fn close_app(&self, bundle_id: &str) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let app = bundle_id.trim().to_lowercase();
        *s.closed.entry(app.clone()).or_default() += 1;
        let ended = end_queued(&mut s, &super::steer::SIGNED_IN.told(), |_, ticket| {
            ticket.is_some_and(|t| t.bundle_id.to_lowercase() == app)
        });
        if ended > 0 {
            self.wake.notify_all();
        }
    }

    /// Runs `keep` only while the ticket holds, and nothing closes the app meanwhile.
    pub fn if_open<T>(&self, ticket: &AppTicket, keep: impl FnOnce() -> T) -> Option<T> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        ticket.holds(&s).then(keep)
    }

    pub fn is_open(&self, ticket: &AppTicket) -> bool {
        self.if_open(ticket, || ()).is_some()
    }

    /// Aborts all queued mutating jobs (without dropping `kill_switch_arm` or read-only jobs) when
    /// the kill-switch becomes unarmed or the helper disconnects.
    pub fn abort_queued_mutating_jobs(&self) -> u32 {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let why = HandsRefusalCode::AppDenied
            .format("hands kill-switch is not ready; queued mutating job aborted fail-closed");
        let aborted = end_queued(&mut s, &why, |job, _| acts(&job.op, &job.args));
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
        let taken_ids: Vec<u64> = s.taken.drain().map(|(id, _)| id).collect();
        for id in taken_ids {
            in_flight_aborted = in_flight_aborted.saturating_add(1);
            if s.waiting.contains(&id) {
                s.done.insert(
                    id,
                    Done::new(true, Err(KILL_SWITCH_MAY_HAVE_RUN.to_string())),
                );
            }
        }
        let why =
            HandsRefusalCode::Handoff.format("kill_switch: helper stopped before job started");
        let queued_dropped = end_queued(&mut s, &why, |_, _| true);
        s.kill_switch_disarm_pending = false;
        s.witness_evict_bundles.clear();
        s.live_stream_stop_bundles.clear();
        s.control.clear();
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
            && terminate(proc)
        {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if s.helper_proc.is_none() || s.helper_proc == Some(proc) {
                s.polled = None;
                s.helper_proc = None;
            }
        }
        (in_flight_aborted, queued_dropped)
    }

    /// Ends an attached helper older than `min_protocol` that has nothing to do, so the bundled one can take its place
    /// (a helper of an earlier app version keeps running across an update). A helper with a job stays.
    pub(super) fn end_outdated_helper(&self, min_protocol: u32) {
        let proc = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let attached = s.polled.is_some_and(|t| t.elapsed() < ATTACHED);
            let idle = s.queue.is_empty() && s.taken.is_empty();
            if !attached || !idle || s.helper_protocol_version >= min_protocol {
                return;
            }
            s.helper_proc
        };
        let Some(proc) = proc.filter(|p| terminate(*p)) else {
            return;
        };
        let gone = || process_start_stamp(proc.pid) != Some((proc.start_sec, proc.start_usec));
        let deadline = Instant::now() + OUTDATED_EXIT_WAIT;
        while !gone() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if gone() && s.helper_proc == Some(proc) {
            s.polled = None;
            s.helper_proc = None;
        }
    }

    /// The `kill_switch_disarm` the helper is owed, when it may go out now. It waits while an arm is on its way: it
    /// must not reach the helper after that arm, and it must not be lost with an arm that never starts. Once no arm is
    /// on its way, the core's own state decides: armed, and the disarm is answered (the hotkey is needed again); not
    /// armed, and it goes out. The core arms only inside `arm_kill_switch`, so it cannot arm between this look and the
    /// helper's next poll.
    fn owed_disarm(&self, s: &mut State) -> Option<HandsJob> {
        if !s.kill_switch_disarm_pending || s.arming > 0 {
            return None;
        }
        s.kill_switch_disarm_pending = false;
        if super::lease::for_home(&self.home).is_kill_switch_ready() {
            return None;
        }
        Some(HandsJob {
            id: 0,
            op: "kill_switch_disarm".into(),
            args: serde_json::json!({}),
        })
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
            if let Some(job) = control_job(self, &mut s) {
                return Some(job);
            }
            if !control_only && let Some(job) = self.hand_over(&mut s, poller_proto) {
                return Some(job);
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

    /// The jobs that wait for the helper now.
    #[cfg(test)]
    pub fn queued_for_test(&self) -> Vec<HandsJob> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.queue.iter().map(|q| q.job.clone()).collect()
    }

    /// Helper completion report for job `id`. Returns the reply when its caller had already given up on it.
    pub fn done(
        &self,
        id: u64,
        result: Result<Value, String>,
    ) -> Result<Option<LateReply>, String> {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        reap_stale(&mut s, now);
        s.polled = Some(now);
        if id == 0 {
            return Ok(None);
        }
        if let Some((_, caller_key)) = s.late.remove(&id) {
            return Ok(Some(LateReply {
                caller_key,
                result_id: result_id(id),
                result,
            }));
        }
        let was_taken = s.taken.remove(&id).is_some();
        if !was_taken || !s.waiting.contains(&id) {
            return Err("unknown or timed-out hands job id".into());
        }
        s.done.insert(id, Done::new(true, result));
        self.wake.notify_all();
        Ok(None)
    }

    fn finish_timed_out(
        &self,
        s: &mut State,
        id: u64,
        late_caller: Option<String>,
    ) -> (bool, Result<Value, String>) {
        s.waiting.remove(&id);
        let still_queued = s.queue.iter().any(|q| q.job.id == id);
        s.queue.retain(|q| q.job.id != id);
        // Reap the timed-out slot immediately so QUEUE_MAX can never permanently wedge.
        s.taken.remove(&id);
        s.done.remove(&id);
        if still_queued {
            return (false, Err(NOT_STARTED.into()));
        }
        let Some(caller) = late_caller else {
            return (true, Err(MAY_HAVE_RUN.into()));
        };
        s.late.insert(id, (Instant::now(), caller));
        (
            true,
            Err(format!(
                "may_have_run: {MAY_HAVE_RUN}. Do not repeat it: look first. If the app still answers, the result comes as a message with the id {}",
                result_id(id)
            )),
        )
    }

    /// Queues a job and waits up to `wait` for the helper's reply. `under` says who it is for and what must still
    /// stand when the helper takes it; the protocol it needs comes from `gate::class`, never from the caller.
    /// Returns `(started, Result)` so callers (Effect State Machine) can distinguish
    /// `NOT_STARTED` (clean refusal) from `MAY_HAVE_RUN` (`Unknown`, hold resource blocked).
    fn run_detailed(
        &self,
        op: &str,
        args: Value,
        ticket: Option<&AppTicket>,
        under: &Authority,
        wait: Duration,
    ) -> (bool, Result<Value, String>) {
        // A cold helper launch and queue contention consume the same batch budget.
        let batch_deadline = args.get("batch_until_ms").map(|_| Instant::now() + wait);
        let Some(class) = gate::class(&self.home, op, &args) else {
            let why = format!("Nunchiro Hands has no job {op:?}");
            return (false, Err(HandsRefusalCode::UnsupportedOp.format(&why)));
        };
        // Before anything starts the helper: a stop starts none.
        if let Some(why) = gate::no_start(&self.home, under) {
            return (false, Err(why));
        }
        super::stage::ensure_helper_running(&self.home);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        reap_stale(&mut s, now);
        if !s.polled.is_some_and(|t| t.elapsed() < ATTACHED) {
            return (
                false,
                Err(HandsRefusalCode::HelperOffline.format("Nunchiro Hands helper is not running")),
            );
        }
        s.next_id += 1;
        let id = boot_nonce() | s.next_id;
        let queued = QueuedJob {
            job: HandsJob {
                id,
                op: op.to_string(),
                args,
            },
            class,
            ticket: ticket.cloned(),
            under: under.clone(),
        };
        // Under the lock of the queue: a job that comes after the app was closed never gets behind its drain.
        match self.verdict(&s, &queued, s.helper_protocol_version, false) {
            Verdict::Go => {}
            Verdict::End(why) => return (false, Err(why)),
            Verdict::Wait => {
                return (
                    false,
                    Err(HandsRefusalCode::UnsupportedOp.format(&format!(
                        "connected Nunchiro Hands helper speaks protocol v{} (< v{}) and cannot run {op}; upgrade Nunchiro Hands",
                        s.helper_protocol_version, class.floor
                    ))),
                );
            }
        }
        if s.queue.len() + s.taken.len() >= QUEUE_MAX {
            return (
                false,
                Err(HandsRefusalCode::EffectBlocked.format("Nunchiro Hands queue is busy")),
            );
        }
        // An owner preview follows the session's steering epoch but is never its action.
        let late_caller = steered_by(op, &queued.job.args)
            .filter(|_| {
                op != "guide_preview"
                    && !matches!(under, Authority::Owner)
                    && queued.job.args["precheck"] != true
            })
            .map(|(caller, _)| caller);
        s.waiting.insert(id);
        // A copy stays here: the same check is asked again when a read comes back.
        s.queue.push_back(queued.clone());
        self.wake.notify_all();
        let deadline = batch_deadline.unwrap_or(now + wait);
        loop {
            if let Some(done) = s.done.remove(&id) {
                s.waiting.remove(&id);
                // What a read saw after its lease ended, or under a stop, goes to nobody.
                if done.started
                    && class.reads
                    && done.result.is_ok()
                    && let Verdict::End(why) = self.verdict(&s, &queued, u32::MAX, false)
                {
                    return (true, Err(why));
                }
                return (done.started, done.result);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return self.finish_timed_out(&mut s, id, late_caller);
            }
            s = self
                .wake
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// `run` for one `hands_verb`, with whether the helper ever took it: an acting verb that never started costs its
    /// lease nothing.
    pub fn run_verb(
        &self,
        ticket: &AppTicket,
        args: Value,
        under: &Authority,
        wait: Duration,
    ) -> (bool, Result<Value, String>) {
        self.run_detailed("hands_verb", args, Some(ticket), under, wait)
    }

    /// Runs a job that takes a picture of an app. An answer that comes after the app was closed is dropped.
    pub fn run_picture(
        &self,
        op: &str,
        ticket: &AppTicket,
        args: Value,
        under: &Authority,
        wait: Duration,
    ) -> Result<Value, String> {
        self.run_detailed(op, args, Some(ticket), under, wait).1
    }

    /// `run_verb` for the one job that puts a secret into a field.
    pub fn run_fill(
        &self,
        args: Value,
        under: &Authority,
        wait: Duration,
    ) -> (bool, Result<Value, String>) {
        self.run_detailed(super::fill::FILL_OP, args, None, under, wait)
    }

    /// Runs `kill_switch_arm` and lets `settle` turn the helper's answer into the core's own state; `settle` also
    /// hears whether the helper ever took the job. From the first line until `settle` is back the arm is on its way,
    /// and the helper gets no `kill_switch_disarm` (`owed_disarm`).
    pub fn arm_kill_switch<T>(
        &self,
        args: Value,
        under: &Authority,
        wait: Duration,
        settle: impl FnOnce(bool, Result<Value, String>) -> T,
    ) -> T {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).arming += 1;
        let _on_its_way = Arming(self);
        let (started, reply) = self.run_detailed(ARM_OP, args, None, under, wait);
        settle(started, reply)
    }

    /// Runs one job that is no approved Calendar, Reminders or Shortcuts write.
    pub fn run(
        &self,
        op: &str,
        args: Value,
        under: &Authority,
        wait: Duration,
    ) -> Result<Value, String> {
        if crate::outbox::is_helper_op(op) {
            return Err(HandsRefusalCode::EffectBlocked.format(&format!(
                "Layer 1 write op {op:?} requires an owner-approved OutwardPermit via run_outbox_with_permit"
            )));
        }
        if op == ARM_OP {
            return self.arm_kill_switch(args, under, wait, |_, reply| reply);
        }
        self.run_detailed(op, args, None, under, wait).1
    }

    /// Consumes a target-bound, owner-approved `OutwardPermit` at the `OutboxEmit` sink,
    /// re-verifying sink kind, approval status, and exact payload fingerprint before dispatching.
    pub fn run_outbox_with_permit(
        &self,
        permit: nunchiro_safety::OutwardPermit,
        args: Value,
        under: &Authority,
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
        self.run_detailed(&target.target_id, args, None, under, wait)
    }
}
