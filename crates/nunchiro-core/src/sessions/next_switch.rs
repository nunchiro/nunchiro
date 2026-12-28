//! Mid-turn model/effort switch scheduling, boundary application, and restart `carry_over` (UX-MID-01 Part D).
use super::{Sessions, launch::carried_codex_args, model_mode, send, wake::Reached};
use crate::{
    api::{AgentKind, PendingSwitch, Reply, Request, Response, Session, SessionReq},
    queue,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// How long a queued switch retries at rest (e.g. text in box, screen unread) before failing (§5.3).
const SWITCH_HOLD: Duration = Duration::from_secs(10);

fn switch_hold() -> Duration {
    std::env::var("NUNCHIRO_SWITCH_HOLD_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok())
        .map_or(SWITCH_HOLD, |ms| Duration::from_millis(ms.max(50)))
}

static NEXT_NONCE: AtomicU64 = AtomicU64::new(1);
static CODEX_JOBS: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());

const STALE_JOB: &str = "__next_switch_stale__";
const BACKOFF_JOB: &str = "__next_switch_backoff__";

pub(super) enum SwitchState {
    Queued,
    Applying { send: Option<String> },
    Failed(String),
}

pub(super) struct NextSwitch {
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) at_ms: u64,
    pub(super) nonce: u64,
    pub(super) rest_since: Option<Instant>,
    pub(super) state: SwitchState,
}

impl NextSwitch {
    fn queued(model: Option<String>, effort: Option<String>) -> Self {
        Self {
            model,
            effort,
            at_ms: queue::now_ms(),
            nonce: NEXT_NONCE.fetch_add(1, Ordering::SeqCst),
            rest_since: None,
            state: SwitchState::Queued,
        }
    }

    pub(super) fn is_active(&self) -> bool {
        matches!(
            self.state,
            SwitchState::Queued | SwitchState::Applying { .. }
        )
    }

    pub(super) fn is_applying(&self) -> bool {
        matches!(self.state, SwitchState::Applying { .. })
    }

    fn to_wire(&self) -> PendingSwitch {
        let (state, error) = match &self.state {
            SwitchState::Queued => ("queued", None),
            SwitchState::Applying { .. } => ("applying", None),
            SwitchState::Failed(msg) => ("failed", Some(msg.clone())),
        };
        PendingSwitch {
            model: self.model.clone(),
            effort: self.effort.clone(),
            state: state.into(),
            error,
            at: self.at_ms,
        }
    }
}

/// True when the session is busy (working, a blocking decision, or ACP prompting).
fn is_busy(sessions: &Sessions, id: &str, snapshot: &Session) -> bool {
    snapshot.attention.working
        || crate::delivery::blocked(&snapshot.pending)
        || sessions
            .entries
            .get(id)
            .and_then(|e| e.acp.as_ref())
            .is_some_and(crate::acp::Acp::prompting)
}

/// Fast busy check for delivery / send holds without constructing a full snapshot.
fn is_busy_fast(sessions: &Sessions, id: &str) -> bool {
    let Some(entry) = sessions.entries.get(id) else {
        return false;
    };
    sessions.queue.attention(id).working
        || crate::delivery::blocked(&sessions.queue.items_of(id))
        || entry.acp.as_ref().is_some_and(crate::acp::Acp::prompting)
}

/// No new prompt goes in: a switch or a mode walk runs, or a stored switch is due because the session is at rest (§5.3).
/// Nor while its agent stops: what waits goes to the next session, or to the agent itself when it does not stop.
pub(super) fn input_held(sessions: &Sessions, id: &str) -> bool {
    let Some(entry) = sessions.entries.get(id) else {
        return false;
    };
    if entry.switch.is_some()
        || sessions.close_hold.handoff_stopping.contains(id)
        || sessions.walk_hold(id)
        || entry
            .delivery
            .next_switch
            .as_ref()
            .is_some_and(NextSwitch::is_applying)
    {
        return true;
    }
    entry
        .delivery
        .next_switch
        .as_ref()
        .is_some_and(NextSwitch::is_active)
        && !is_busy_fast(sessions, id)
}

/// True when a stored switch is actively applying (refuses raw terminal keys/text except Esc).
pub(super) fn is_applying(sessions: &Sessions, id: &str) -> bool {
    sessions
        .entries
        .get(id)
        .and_then(|e| e.delivery.next_switch.as_ref())
        .is_some_and(NextSwitch::is_applying)
}

/// Wait reason `"switch"` for queued sends waiting on a model change (§4.5 / §5.3).
pub(super) fn send_wait(sessions: &Sessions, id: &str) -> Option<&'static str> {
    let entry = sessions.entries.get(id)?;
    let due = entry.switch.is_some()
        || (entry
            .delivery
            .next_switch
            .as_ref()
            .is_some_and(NextSwitch::is_active)
            && !is_busy_fast(sessions, id));
    due.then_some("switch")
}

/// Wire projection of `EntryDelivery::next_switch` for snapshot responses.
pub(super) fn wire(sessions: &Sessions, id: &str) -> Option<PendingSwitch> {
    sessions
        .entries
        .get(id)?
        .delivery
        .next_switch
        .as_ref()
        .map(NextSwitch::to_wire)
}

fn validate_pick(
    sessions: &Sessions,
    id: &str,
    kind: AgentKind,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    match kind {
        AgentKind::Codex => sessions.check_stored_model(kind, model, effort),
        AgentKind::Claude => model_mode::check_model(kind, model, effort),
        AgentKind::Acp => {
            if model.is_none() && effort.is_none() {
                return Err("pick one of the agent's models".into());
            }
            let acp = sessions
                .entries
                .get(id)
                .and_then(|e| e.acp.as_ref())
                .ok_or("agent is not running")?;
            acp.validate_switch(model, effort)
        }
        AgentKind::Shell => Err("a shell session has no model picker".into()),
    }
}

fn switch_blocked(sessions: &Sessions, id: &str, kind: AgentKind, snapshot: &Session) -> bool {
    let entry = &sessions.entries[id];
    let acp_starting =
        kind == AgentKind::Acp && !entry.acp.as_ref().is_some_and(crate::acp::Acp::handshaken);
    let mode_busy = sessions.walk_hold(id)
        || entry
            .acp
            .as_ref()
            .is_some_and(crate::acp::Acp::mode_in_flight);
    snapshot.starting
        || acp_starting
        || snapshot.limit.is_some()
        || snapshot.attention.stale
        || snapshot.attention.stuck
        || mode_busy
}

/// Owner entry check in `switch_hooks::switch_model` (§5.2), called under the lock BEFORE the Codex hook probe.
/// Returns `Some(Response)` when the request was handled (refused, canceled, or queued); `None` means proceed
/// with today's immediate at-rest switch path.
pub(super) fn try_queue_or_cancel(sessions: &mut Sessions, request: &Request) -> Option<Response> {
    let Request::Session(SessionReq::SwitchModel {
        id,
        model,
        effort,
        ultracode: None,
        fast: None,
    }) = request
    else {
        return None;
    };
    if sessions.left {
        return None;
    }
    if let Err(err) = sessions.refresh().and_then(|()| sessions.observe()) {
        return Some(Err(err));
    }
    let entry = sessions.entries.get(id)?;
    if entry.meta.kind == AgentKind::Shell {
        return None;
    }
    let kind = entry.meta.kind;
    let running_model = entry.meta.model.clone();
    let running_effort = entry.meta.effort.clone();
    if !entry.agent_live() {
        // Keep failed deferred restart dismissible via × (running pair) even after the old session exited.
        if entry
            .delivery
            .next_switch
            .as_ref()
            .is_some_and(|ns| matches!(ns.state, SwitchState::Failed(_)))
            && model.as_deref() == running_model.as_deref()
            && effort.as_deref() == running_effort.as_deref()
        {
            sessions.entries.get_mut(id)?.delivery.next_switch = None;
            sessions.changed();
            return Some(Ok(Reply::Ack));
        }
        return None;
    }
    // 1. Applying -> refuse immediately.
    let applying = entry.switch.is_some()
        || entry
            .delivery
            .next_switch
            .as_ref()
            .is_some_and(NextSwitch::is_applying)
        || entry
            .acp
            .as_ref()
            .is_some_and(crate::acp::Acp::switch_in_flight);
    if applying {
        return Some(Err(
            "a model switch is already running for this session".into()
        ));
    }
    // 2. Picking the running pair: cancel any pending/failed switch, or treat a same-pair busy pick as a no-op Ack
    //    (skipping ACP `(None, None)` when nothing is pending so it still returns "pick one of the agent's models").
    if model.as_deref() == running_model.as_deref()
        && effort.as_deref() == running_effort.as_deref()
    {
        if entry.delivery.next_switch.is_some() {
            sessions.entries.get_mut(id)?.delivery.next_switch = None;
            sessions.changed();
            return Some(Ok(Reply::Ack));
        }
        if kind != AgentKind::Acp || model.is_some() || effort.is_some() {
            return Some(Ok(Reply::Ack));
        }
    }
    let meta = sessions.entries[id].meta.clone();
    let snapshot = sessions.snapshot_session(&meta);
    if switch_blocked(sessions, id, kind, &snapshot) {
        return None;
    }
    // 3 & 4. Busy -> validate now (keeping any earlier valid pick on error), then store/replace pending switch, Ack.
    if is_busy(sessions, id, &snapshot) {
        if let Err(err) = validate_pick(sessions, id, kind, model.as_deref(), effort.as_deref())
            .and_then(|()| {
                super::handoff::check_switch_against_handoffs(
                    &sessions.entries[id],
                    model.as_deref(),
                    effort.as_deref(),
                )
            })
        {
            model_mode::switch_log(id, Some(kind), model, effort, &format!("refused: {err}"));
            return Some(Err(err));
        }
        if let Some(e) = sessions.entries.get_mut(id) {
            e.delivery.next_switch = Some(NextSwitch::queued(model.clone(), effort.clone()));
            sessions.changed();
        }
        return Some(Ok(Reply::Ack));
    }
    // 5. At rest -> proceed with today's immediate path (which runs the off-lock Codex hook check, validates,
    //    logs any refusal, and clears any stale Failed/Queued pending switch on success in `handle_switch_model`).
    None
}

/// Advances all pending switches in `delivery_pass`, after `observe()` and before `deliver()` (§5.3).
pub(super) fn advance(sessions: &mut Sessions) {
    let ids: Vec<String> = sessions
        .entries
        .iter()
        .filter(|(_, e)| e.delivery.next_switch.is_some())
        .map(|(id, _)| id.clone())
        .collect();
    for id in ids {
        advance_one(sessions, &id);
    }
}

fn codex_job_active(nonce: u64) -> bool {
    CODEX_JOBS.lock().is_ok_and(|set| set.contains(&nonce))
}

fn advance_one(sessions: &mut Sessions, id: &str) {
    let Some(entry) = sessions.entries.get(id) else {
        return;
    };
    if !entry.agent_live() {
        // Keep `Failed` visible (e.g. a deferred Codex restart that stopped the old agent and failed to restart),
        // and keep an `Applying` Codex switch while its off-lock job is still active so `finish_codex_job_err`
        // can record the failure reason after the old agent exits.
        let keep_codex_job = entry.meta.kind == AgentKind::Codex
            && entry
                .delivery
                .next_switch
                .as_ref()
                .is_some_and(|ns| ns.is_applying() && codex_job_active(ns.nonce));
        if !keep_codex_job
            && entry
                .delivery
                .next_switch
                .as_ref()
                .is_some_and(NextSwitch::is_active)
            && let Some(e) = sessions.entries.get_mut(id)
        {
            e.delivery.next_switch = None;
            sessions.changed();
        }
        return;
    }
    let kind = entry.meta.kind;
    let is_queued = entry
        .delivery
        .next_switch
        .as_ref()
        .is_some_and(|s| matches!(s.state, SwitchState::Queued));
    let is_applying = entry
        .delivery
        .next_switch
        .as_ref()
        .is_some_and(NextSwitch::is_applying);
    if is_applying {
        settle_applying(sessions, id, kind);
    } else if is_queued {
        try_start_queued(sessions, id, kind);
    }
}

/// Records the concrete Claude picker failure reason onto a matching `Applying` pending switch.
pub(super) fn fail_claude_switch(sessions: &mut Sessions, id: &str, send_id: &str, reason: &str) {
    if let Some(ns) = sessions
        .entries
        .get_mut(id)
        .and_then(|e| e.delivery.next_switch.as_mut())
        && matches!(&ns.state, SwitchState::Applying { send: Some(s) } if s == send_id)
    {
        ns.state = SwitchState::Failed(reason.to_string());
        sessions.changed();
    }
}

fn settle_applying(sessions: &mut Sessions, id: &str, kind: AgentKind) {
    match kind {
        AgentKind::Claude => {
            let Some(entry) = sessions.entries.get(id) else {
                return;
            };
            if entry.switch.is_some() {
                return;
            }
            let send_id = match entry.delivery.next_switch.as_ref().map(|s| &s.state) {
                Some(SwitchState::Applying { send }) => send.clone(),
                _ => return,
            };
            let delivered = send_id.as_deref().is_some_and(|sid| {
                entry
                    .meta
                    .send_log
                    .iter()
                    .any(|r| r.id == sid && r.status == "delivered")
            });
            if let Some(e) = sessions.entries.get_mut(id) {
                if delivered {
                    e.delivery.next_switch = None;
                } else if let Some(ns) = e.delivery.next_switch.as_mut() {
                    ns.state = SwitchState::Failed("model switch failed".into());
                }
                sessions.changed();
            }
        }
        AgentKind::Acp => {
            let Some(entry) = sessions.entries.get_mut(id) else {
                return;
            };
            let Some(acp) = entry.acp.as_mut() else {
                entry.delivery.next_switch = None;
                sessions.changed();
                return;
            };
            if acp.switch_in_flight() {
                return;
            }
            let err = acp.take_switch_error();
            let Some(ns) = entry.delivery.next_switch.as_mut() else {
                return;
            };
            let model_ok = ns
                .model
                .as_deref()
                .is_none_or(|m| entry.meta.model.as_deref() == Some(m));
            let effort_ok = ns
                .effort
                .as_deref()
                .is_none_or(|e| entry.meta.effort.as_deref() == Some(e));
            if err.is_none() && model_ok && effort_ok {
                entry.delivery.next_switch = None;
            } else {
                ns.state =
                    SwitchState::Failed(err.unwrap_or_else(|| "the agent did not switch".into()));
            }
            sessions.changed();
        }
        AgentKind::Codex | AgentKind::Shell => {}
    }
}

fn try_start_queued(sessions: &mut Sessions, id: &str, kind: AgentKind) {
    let meta = sessions.entries[id].meta.clone();
    let snapshot = sessions.snapshot_session(&meta);
    if is_busy(sessions, id, &snapshot) {
        if let Some(ns) = sessions
            .entries
            .get_mut(id)
            .and_then(|e| e.delivery.next_switch.as_mut())
        {
            ns.rest_since = None;
        }
        return;
    }
    let entry = &sessions.entries[id];
    let settling = entry.delivery.pending_enter.is_some()
        || entry
            .meta
            .send_queue
            .iter()
            .any(|s| s.status == "attempting");
    let mode_busy = sessions.walk_hold(id)
        || entry
            .acp
            .as_ref()
            .is_some_and(crate::acp::Acp::mode_in_flight);
    if settling || mode_busy {
        return;
    }
    let (model, effort, rest_since) = {
        let Some(ns) = sessions
            .entries
            .get_mut(id)
            .and_then(|e| e.delivery.next_switch.as_mut())
        else {
            return;
        };
        let since = *ns.rest_since.get_or_insert_with(Instant::now);
        (ns.model.clone(), ns.effort.clone(), since)
    };
    if let Err(reason) = super::handoff::check_switch_against_handoffs(
        &sessions.entries[id],
        model.as_deref(),
        effort.as_deref(),
    ) {
        if let Some(ns) = sessions
            .entries
            .get_mut(id)
            .and_then(|e| e.delivery.next_switch.as_mut())
        {
            ns.state = SwitchState::Failed(reason);
        }
        sessions.changed();
        return;
    }
    let attempt: Result<Option<String>, String> = match kind {
        AgentKind::Claude => sessions
            .switch_model(id, model, effort)
            .map(|reply| match reply {
                Reply::Delivery { send } => Some(send.id),
                _ => None,
            }),
        AgentKind::Acp => sessions.switch_model(id, model, effort).map(|_| None),
        AgentKind::Codex => sessions
            .switch_checks(id, AgentKind::Codex)
            .and_then(|_| carried_codex_args(sessions.entries[id].args.as_deref()))
            .map(|_| None),
        AgentKind::Shell => Err("a shell session has no model picker".into()),
    };
    match attempt {
        Ok(send) => {
            if let Some(ns) = sessions
                .entries
                .get_mut(id)
                .and_then(|e| e.delivery.next_switch.as_mut())
            {
                ns.state = SwitchState::Applying { send };
            }
            sessions.changed();
        }
        Err(reason) if rest_since.elapsed() >= switch_hold() => {
            if let Some(ns) = sessions
                .entries
                .get_mut(id)
                .and_then(|e| e.delivery.next_switch.as_mut())
            {
                ns.state = SwitchState::Failed(reason);
            }
            sessions.changed();
        }
        Err(_) => {}
    }
}

pub(crate) struct CodexJobGuard(u64);
impl Drop for CodexJobGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = CODEX_JOBS.lock() {
            set.remove(&self.0);
        }
    }
}

/// Under-lock TOCTOU check for an off-lock Codex pending-switch job, run immediately before `sessions.handle` (§5.3).
pub(crate) fn check_codex_job(sessions: &mut Sessions, id: &str, nonce: u64) -> Result<(), String> {
    let Some(entry) = sessions.entries.get(id) else {
        return Err(STALE_JOB.into());
    };
    let Some(ns) = entry.delivery.next_switch.as_ref() else {
        return Err(STALE_JOB.into());
    };
    if ns.nonce != nonce || !ns.is_applying() {
        return Err(STALE_JOB.into());
    }
    super::handoff::check_switch_against_handoffs(
        entry,
        ns.model.as_deref(),
        ns.effort.as_deref(),
    )?;
    let rest_since = ns.rest_since;
    let meta = entry.meta.clone();
    let snapshot = sessions.snapshot_session(&meta);
    let settling = entry.delivery.pending_enter.is_some()
        || entry
            .meta
            .send_queue
            .iter()
            .any(|s| s.status == "attempting");
    if is_busy(sessions, id, &snapshot) || settling || sessions.walk_hold(id) {
        if let Some(ns) = sessions
            .entries
            .get_mut(id)
            .and_then(|e| e.delivery.next_switch.as_mut())
        {
            ns.state = SwitchState::Queued;
            ns.rest_since = None;
        }
        sessions.changed();
        return Err(BACKOFF_JOB.into());
    }
    if let Err(err) = sessions.switch_checks(id, AgentKind::Codex) {
        if rest_since.is_some_and(|t| t.elapsed() >= switch_hold()) {
            return Err(err);
        }
        if let Some(ns) = sessions
            .entries
            .get_mut(id)
            .and_then(|e| e.delivery.next_switch.as_mut())
        {
            ns.state = SwitchState::Queued;
        }
        sessions.changed();
        return Err(BACKOFF_JOB.into());
    }
    Ok(())
}

pub(crate) struct DueCodexSwitch {
    pub(crate) id: String,
    pub(crate) guard: CodexJobGuard,
    pub(crate) nonce: u64,
    pub(crate) request: Request,
}

/// Collects live Codex sessions whose pending switch entered `Applying` and claims each nonce once (§5.3).
pub(crate) fn take_due_codex(sessions: &Sessions) -> Vec<DueCodexSwitch> {
    let Ok(mut active) = CODEX_JOBS.lock() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, entry) in &sessions.entries {
        if entry.meta.kind != AgentKind::Codex || !entry.agent_live() {
            continue;
        }
        if let Some(ns) = entry.delivery.next_switch.as_ref()
            && ns.is_applying()
            && active.insert(ns.nonce)
        {
            out.push(DueCodexSwitch {
                id: id.clone(),
                guard: CodexJobGuard(ns.nonce),
                nonce: ns.nonce,
                request: Request::Session(SessionReq::SwitchModel {
                    id: id.clone(),
                    model: ns.model.clone(),
                    effort: ns.effort.clone(),
                    ultracode: None,
                    fast: None,
                }),
            });
        }
    }
    out
}

/// Records a terminal error from an off-lock Codex pending-switch job onto its matching `Applying` switch.
pub(crate) fn finish_codex_job_err(sessions: &mut Sessions, id: &str, nonce: u64, err: String) {
    if err == STALE_JOB || err == BACKOFF_JOB {
        return;
    }
    if let Some(ns) = sessions
        .entries
        .get_mut(id)
        .and_then(|e| e.delivery.next_switch.as_mut())
        && ns.nonce == nonce
        && ns.is_applying()
    {
        ns.state = SwitchState::Failed(err);
        sessions.changed();
    }
}

/// Runs one Codex off-lock pending switch job synchronously in unit tests.
#[cfg(test)]
pub(super) fn run_codex_job(
    registry: &Mutex<Sessions>,
    id: &str,
    nonce: u64,
    model: Option<String>,
    effort: Option<String>,
) {
    let request = Request::Session(SessionReq::SwitchModel {
        id: id.to_string(),
        model,
        effort,
        ultracode: None,
        fast: None,
    });
    let reply = super::switch_hooks::switch_model_checked(registry, request, |sessions| {
        check_codex_job(sessions, id, nonce)
    });
    if let Err(err) = reply
        && let Ok(mut sessions) = registry.lock()
    {
        finish_codex_job_err(&mut sessions, id, nonce, err);
    }
}

/// Queued sends, wake provenance, hand-off picks, and worktree grant taken from an entry right before a resumed restart replaces it.
pub(super) struct Carried {
    wake_keys: BTreeMap<String, (String, Reached, u64)>,
    handoff_picks: BTreeMap<String, (Option<String>, Option<String>)>,
    worktree: Option<PathBuf>,
}

/// Reads queued sends, wake provenance and hand-off picks, and removes the worktree grant, before `start_with_parent`
/// drops `old`. The sends stay on the row of `old` too: each save has them on that one or on the next.
pub(super) fn take(sessions: &mut Sessions, old: &str) -> Carried {
    let worktree = sessions.grants.worktrees.remove(old);
    let Some(entry) = sessions.entries.get(old) else {
        return Carried {
            wake_keys: BTreeMap::new(),
            handoff_picks: BTreeMap::new(),
            worktree,
        };
    };
    let queued = entry
        .meta
        .send_queue
        .iter()
        .filter(|s| s.status == "queued");
    let rows: Vec<_> = queued.cloned().collect();
    let mut wake_keys = BTreeMap::new();
    let mut handoff_picks = BTreeMap::new();
    for row in &rows {
        if let Some(key) = entry.delivery.wake_keys.get(&row.id) {
            wake_keys.insert(row.id.clone(), key.clone());
        }
        if let Some(pick) = entry.delivery.handoff_picks.get(&row.id) {
            handoff_picks.insert(row.id.clone(), pick.clone());
        }
    }
    sessions.send_meta.carried = rows;
    Carried {
        wake_keys,
        handoff_picks,
        worktree,
    }
}

/// Transfers queued sends, wake state, parent/child/worktree grants, and wake provenance from `old` to `new`
/// after a resumed restart succeeds. Runs under the registry lock before one `save()`.
pub(super) fn carry_over(sessions: &mut Sessions, old: &str, new: &str, carried: Carried) {
    let rows = std::mem::take(&mut sessions.send_meta.carried); // none when `spawn` made the new row
    if let Some(entry) = sessions.entries.get_mut(old) {
        entry.meta.send_queue.retain(|s| s.status != "queued");
    }
    if let Some(entry) = sessions.entries.get_mut(new) {
        let actual = (entry.meta.model.clone(), entry.meta.effort.clone());
        for (row_id, pick) in &carried.handoff_picks {
            if !super::handoff::pick_matches(pick, (actual.0.as_deref(), actual.1.as_deref())) {
                sessions.send_meta.spent.insert(row_id.clone());
                eprintln!("session {new} hand-off {row_id}: stopped because model/effort changed");
            }
        }
        entry.meta.send_queue.extend(rows);
        entry.delivery.wake_keys.extend(carried.wake_keys);
        entry.delivery.handoff_picks.extend(carried.handoff_picks);
    }
    if let Some(wt) = carried.worktree {
        sessions.grants.worktrees.insert(new.to_string(), wt);
    }
    if let Some(w) = sessions.wakes.remove(old) {
        sessions.wakes.insert(new.to_string(), w);
    }
    if let Some(seen) = sessions.breaker.turn_seen.remove(old) {
        sessions.breaker.turn_seen.insert(new.to_string(), seen);
    }
    sessions.grants.parents.remove(old);
    if let Some(parent) = sessions
        .entries
        .get(new)
        .and_then(|e| e.meta.parent.clone())
    {
        sessions.grants.parents.insert(new.to_string(), parent);
    }
    let children: Vec<String> = sessions
        .entries
        .iter()
        .filter(|(cid, e)| {
            e.meta.parent.as_deref() == Some(old)
                || sessions.grants.parents.get(*cid).map(String::as_str) == Some(old)
        })
        .map(|(cid, _)| cid.clone())
        .collect();
    for child in &children {
        if let Some(e) = sessions.entries.get_mut(child) {
            e.meta.parent = Some(new.to_string());
        }
        sessions
            .grants
            .parents
            .insert(child.clone(), new.to_string());
    }
    for parent in sessions.grants.parents.values_mut() {
        if parent == old {
            *parent = new.to_string();
        }
    }
    for (eid, entry) in &mut sessions.entries {
        if eid == new {
            continue;
        }
        for row in &mut entry.meta.send_queue {
            if sessions.wake_rows.contains(&row.id) && row.sender == old {
                row.sender = new.to_string();
                if let Some((child_id, _, _)) = entry.delivery.wake_keys.get_mut(&row.id)
                    && child_id == old
                {
                    *child_id = new.to_string();
                }
            }
        }
    }
}

/// Restores the worktree grant onto `old`, and cancels its queued rows
/// through `cancel_own_queue` (enforcing `SEND_LOG_LIMIT` and retiring `widget_hashes`) when a restart fails after stop.
pub(super) fn restore_canceled(sessions: &mut Sessions, old: &str, carried: Carried) {
    if let Some(wt) = carried.worktree {
        sessions.grants.worktrees.insert(old.to_string(), wt);
    }
    sessions.send_meta.carried.clear();
    let _ = send::cancel_own_queue(sessions, old);
}

#[cfg(test)]
pub(super) fn backdate_rest_since(sessions: &mut Sessions, id: &str, ago: Duration) {
    if let Some(ns) = sessions
        .entries
        .get_mut(id)
        .and_then(|e| e.delivery.next_switch.as_mut())
    {
        ns.rest_since = Instant::now().checked_sub(ago);
    }
}
