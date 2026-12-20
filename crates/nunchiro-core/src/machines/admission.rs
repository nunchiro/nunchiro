//! SET-2: destination atomic worker admission, 90 s reservation lease, off-lock RAII SlotGuard, and target resolution.
use super::{MachineAccess, meta};
use crate::{
    api::{AgentKind, MachineReq, RefusalCode, Request, Session, SessionReq, StartSession},
    grants::Caller,
    sessions::Sessions,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// A reach parent can be the old seat itself. It does not imply a new worker.
#[derive(Clone, Copy)]
pub(crate) enum Admission<'a> {
    Tab,
    /// An automatic coordinator change neither staffs a worker nor resumes staffing.
    Turnover,
    Worker,
    PlainChild,
    Reserved,
    Replacement(&'a str),
}

impl<'a> Admission<'a> {
    pub(crate) fn teammate(old: Option<&'a str>) -> Self {
        old.map_or(Self::Worker, Self::Replacement)
    }
}

/// Exceeds the ~75 s worst-case worktree start bound (`server/wait.rs:10-13`) so valid starts never expire mid-spawn.
pub const SLOT_LEASE: Duration = Duration::from_secs(90);

pub(crate) type ReceiptKey = (Option<String>, String);

#[derive(Debug, Clone)]
struct Reservation {
    expires_at: Instant,
}

/// Destination core's in-memory worker slot arbiter, always accessed under `Mutex<Sessions>`.
#[derive(Debug, Default)]
pub(crate) struct SlotTable {
    pub(crate) overflow: crate::providers::openrouter::meter::OverflowMeter,
    pub(crate) pools: PoolLeases,
    pub(crate) cooldowns: crate::staffing::cooldown::Cooldowns,
    pub(crate) check_wakes_at: u64,
    pub(crate) pending: BTreeMap<String, crate::staffing::Pending>,
    next_token: u64,
    slots: BTreeMap<u64, Reservation>,
}

impl SlotTable {
    pub(crate) fn prune(&mut self, now: Instant) {
        self.slots.retain(|_, r| r.expires_at > now);
    }

    pub(crate) fn live_count(&mut self, now: Instant) -> usize {
        self.prune(now);
        self.slots.len()
    }

    pub(crate) fn live_count_now(&self, now: Instant) -> usize {
        self.slots.values().filter(|r| r.expires_at > now).count()
    }

    pub(crate) fn reserve(
        &mut self,
        active: usize,
        cap: Option<u32>,
        now: Instant,
    ) -> Result<u64, String> {
        let reserved = self.live_count(now);
        if let Some(limit) = cap
            && active + reserved >= limit as usize
        {
            return Err(RefusalCode::CapacityFull.format(&format!(
                "worker cap reached ({active} active, {reserved} starting, cap {limit})"
            )));
        }
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let token = self.next_token;
        self.slots.insert(
            token,
            Reservation {
                expires_at: now + SLOT_LEASE,
            },
        );
        Ok(token)
    }

    /// Re-verify capacity at commit time under `Mutex<Sessions>` and consume the reservation token.
    pub(crate) fn commit_check(
        &mut self,
        token: u64,
        active: usize,
        cap: Option<u32>,
        now: Instant,
    ) -> Result<(), String> {
        self.prune(now);
        let had_token = self.slots.remove(&token).is_some();
        let remaining_reserved = self.slots.len();
        if let Some(limit) = cap {
            let over = if had_token {
                // Our slot was reserved; ensure active alone did not already reach/exceed a lowered cap.
                active >= limit as usize
            } else {
                // Reservation expired past SLOT_LEASE; only commit if there is still room beside active + other reservations.
                active + remaining_reserved >= limit as usize
            };
            if over {
                return Err(RefusalCode::CapacityFull.format(&format!(
                    "worker cap reached at commit ({active} active, {remaining_reserved} starting, cap {limit})"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn release(&mut self, token: u64) {
        self.slots.remove(&token);
    }
}

/// Off-lock RAII guard for a reserved worker slot.
///
/// Invariant (SET-2 required fix #3): NEVER drop an armed `SlotGuard` while holding `Mutex<Sessions>`.
/// Inside a locked section, always call `commit(&mut sessions, ...)` or `cancel(&mut sessions)` first,
/// which sets `armed = false` before drop so `Drop` only locks the registry on off-lock early returns/panics.
pub(crate) struct SlotGuard<'a> {
    registry: &'a Mutex<Sessions>,
    token: u64,
    armed: bool,
}

impl<'a> SlotGuard<'a> {
    pub(crate) fn new(registry: &'a Mutex<Sessions>, token: u64) -> Self {
        Self {
            registry,
            token,
            armed: true,
        }
    }

    /// Disarm and validate commit capacity using an already-held `&mut Sessions`.
    pub(crate) fn commit(
        &mut self,
        sessions: &mut Sessions,
        cap: Option<u32>,
    ) -> Result<(), String> {
        self.armed = false;
        let fresh = match effective_cap(sessions.home(), cap) {
            Ok(cap) => cap,
            Err(e) => {
                sessions.release_worker_slot(self.token);
                return Err(e);
            }
        };
        sessions.commit_worker_slot(self.token, fresh)
    }

    /// Disarm and release the reservation using an already-held `&mut Sessions`.
    pub(crate) fn cancel(&mut self, sessions: &mut Sessions) {
        if self.armed {
            self.armed = false;
            sessions.release_worker_slot(self.token);
        }
    }
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut sessions = self.registry.lock().unwrap_or_else(|e| e.into_inner());
            sessions.release_worker_slot(self.token);
        }
    }
}

/// Worker counting predicate (SET-2 §3.2): live non-shell agent started by a session, teammate seat, or remote core.
/// Excludes exited agents whose shell lingered (`!agent_live`) and the owner's own top-level interactive tabs.
pub(crate) fn is_worker_entry(meta: &Session, agent_live: bool) -> bool {
    meta.machine.is_none()
        && agent_live
        && meta.kind != AgentKind::Shell
        && (meta.parent.is_some()
            || meta.teammate.is_some()
            || meta.remote_worker
            || meta
                .start_receipt
                .as_deref()
                .is_some_and(|r| r.starts_with("staff-")))
}

/// Whether an incoming start consumes a worker slot on the destination core.
pub(crate) fn is_worker_start(
    start: &StartSession,
    caller: Option<&Caller>,
    remote_worker: bool,
) -> bool {
    start.kind != AgentKind::Shell && (caller.is_some() || remote_worker)
}

pub(crate) fn min_some(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

/// Bound destination and origin policy by the same kernel limits as machine health.
/// Reads v2 policy store directly so caps > 64 are never dropped; fails closed on corrupt/symlink store.
pub(crate) fn effective_cap(home: &Path, admit_cap: Option<u32>) -> Result<Option<u32>, String> {
    let file = super::policy::load_v2(home)?;
    let owner = min_some(admit_cap, file.this_machine.max_workers);
    let limit = crate::probe::seat_ceiling().0;
    Ok(min_some(owner, Some(limit)))
}

/// Unwrap `Request::Admit { cap, start }` on the destination core (owner/SSH-relay only, never nested).
pub(crate) fn unwrap_admit(
    request: Request,
    owner: bool,
) -> Result<(Request, Option<u32>, bool), String> {
    let Request::Machine(MachineReq::Admit { cap, start }) = request else {
        return Ok((request, None, false));
    };
    if !owner {
        return Err("operation not granted".into());
    }
    if cap == Some(0) {
        return Err(format!(
            "max_workers must be at least {}",
            meta::MAX_WORKERS_MIN
        ));
    }
    let valid_inner = matches!(
        *start,
        Request::Session(SessionReq::Start { .. })
            | Request::Session(SessionReq::StartAnyway { .. })
            | Request::Machine(MachineReq::MachineStart { .. })
            | Request::Machine(MachineReq::Forwarded { .. })
    );
    if !valid_inner {
        return Err("admit carries a start request only".into());
    }
    if let Request::Machine(MachineReq::Forwarded { request: inner, .. }) = &*start
        && !matches!(
            **inner,
            Request::Session(SessionReq::Start { .. })
                | Request::Session(SessionReq::StartAnyway { .. })
        )
    {
        return Err("admit carries a start request only".into());
    }
    Ok((*start, cap, true))
}

/// Derive the requested placement `PermissionMode` from explicit launch arguments and typed
/// `permission_mode`, fail-closed against `Ask` / `AcceptEdits` / `Auto`.
pub(crate) fn mode_from_start(start: &StartSession) -> super::place::PermissionMode {
    use super::place::PermissionMode;
    use crate::api::{CanonicalMode, PermissionChoice};
    let arg_mode = if crate::caps::names_bypass(&start.args).is_some()
        || crate::caps::names_widening(start.kind, PermissionChoice::Auto, &start.args).is_some()
    {
        PermissionMode::FullAccess
    } else if crate::caps::names_widening(start.kind, PermissionChoice::AcceptEdits, &start.args)
        .is_some()
    {
        PermissionMode::Auto
    } else if crate::caps::names_widening(start.kind, PermissionChoice::Ask, &start.args).is_some()
    {
        PermissionMode::AcceptEdits
    } else {
        PermissionMode::Manual
    };
    let typed_mode = match start.permission_mode {
        Some(CanonicalMode::FullAccess) => PermissionMode::FullAccess,
        Some(CanonicalMode::Auto) => PermissionMode::Auto,
        Some(CanonicalMode::AcceptEdits) => PermissionMode::AcceptEdits,
        Some(CanonicalMode::Manual | CanonicalMode::Plan) | None => PermissionMode::Manual,
    };
    if typed_mode.required_link_access() > arg_mode.required_link_access() {
        typed_mode
    } else {
        arg_mode
    }
}

/// Check if a start's explicit permission args exceed a paired machine's effective `LinkAccess` ceiling
/// (clamping `FullAccess -> Auto` when `!allow_full_access`, matching `place.rs` 1:1).
pub(crate) fn check_access_ceiling(
    access: MachineAccess,
    allow_full_access: bool,
    start: &StartSession,
) -> Result<(), String> {
    let link_access = super::policy::LinkAccess::from(access);
    let effective = if !allow_full_access && link_access == super::policy::LinkAccess::FullAccess {
        super::policy::LinkAccess::Auto
    } else {
        link_access
    };
    if effective < mode_from_start(start).required_link_access() {
        return Err(RefusalCode::ApprovalRequired.format(
            "this machine is capped below Full access; its start arguments set their own permission",
        ));
    }
    Ok(())
}

/// SET-2 Rule 1: `Request::Remote { machine: "this-mac", .. }` (when `"this-mac"` is not a paired SSH alias)
/// explicitly targets This Mac and bypasses `Place.default_machine`.
pub(crate) fn unwrap_explicit_local(
    registry: &Mutex<Sessions>,
    home: &Path,
    request: Request,
) -> Result<(Request, bool), String> {
    let Request::Machine(MachineReq::Remote {
        machine,
        user,
        request,
    }) = request
    else {
        return Ok((request, false));
    };
    if !super::place::is_local_word(&machine)
        || !matches!(
            *request,
            Request::Session(SessionReq::Start { .. })
                | Request::Session(SessionReq::StartAnyway { .. })
        )
    {
        return Ok((
            Request::Machine(MachineReq::Remote {
                machine,
                user,
                request,
            }),
            false,
        ));
    }
    let known = crate::machines::known(home)?;
    let is_paired = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?
        .remote_aliases(known)
        .iter()
        .any(|a| a == &machine);
    if is_paired {
        return Ok((
            Request::Machine(MachineReq::Remote {
                machine,
                user,
                request,
            }),
            false,
        ));
    }
    Ok((*request, true))
}

#[cfg(test)]
pub(crate) fn start_receipt_of(request: &Request) -> Option<&str> {
    match request {
        Request::Session(SessionReq::Start { receipt, .. }) => receipt.as_deref(),
        Request::Session(SessionReq::StartAnyway { start }) => start_receipt_of(start),
        Request::Machine(MachineReq::MachineStart { start, .. })
        | Request::Machine(MachineReq::Admit { start, .. }) => start_receipt_of(start),
        Request::Machine(MachineReq::Forwarded { request, .. }) => start_receipt_of(request),
        _ => None,
    }
}

pub(crate) struct StartFlags {
    pub anyway: bool,
    pub machine: Option<MachineAccess>,
    pub admit_cap: Option<u32>,
    pub from_admit: bool,
    pub from_relay: bool,
    pub explicit_local: bool,
}

pub(crate) struct HeldSlot<'a> {
    pub guard: SlotGuard<'a>,
    pub cap: Option<u32>,
    pub receipt: Option<String>,
    pub remote_worker: bool,
}

/// Unwrapped start payload for `server/start.rs::handle_start` (from `Request::Start` or `Request::PlaceStart`).
pub(crate) struct StartRequest {
    pub session: StartSession,
    pub folder: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub receipt: Option<String>,
    pub machine: Option<String>,
    pub needs: Vec<String>,
    pub anyway: bool,
    pub from_place_start: bool,
}

/// Split `Request::Start` or `Request::PlaceStart` out of a dispatch request (after caller/token checks).
pub(crate) fn split_start_request(
    request: Request,
    owner: bool,
) -> Result<std::ops::ControlFlow<StartRequest, Request>, String> {
    use std::ops::ControlFlow;
    match request {
        Request::Session(SessionReq::Start {
            session,
            folder,
            env,
            receipt,
        }) => Ok(ControlFlow::Break(StartRequest {
            session,
            folder,
            env,
            receipt,
            machine: None,
            needs: Vec::new(),
            anyway: false,
            from_place_start: false,
        })),
        Request::Machine(MachineReq::PlaceStart {
            machine,
            needs,
            start,
        }) => {
            let (inner, anyway) = crate::pressure::unwrap_anyway(*start, owner)?;
            let Request::Session(SessionReq::Start {
                session,
                folder,
                env,
                receipt,
            }) = inner
            else {
                return Err("place_start carries a start request only".into());
            };
            Ok(ControlFlow::Break(StartRequest {
                session,
                folder,
                env,
                receipt,
                machine,
                needs,
                anyway,
                from_place_start: true,
            }))
        }
        other => Ok(ControlFlow::Continue(other)),
    }
}

/// Extra reply budget for `Request::PlaceStart`: a placed start may probe peers, dispatch a remote start, and
/// reconcile once on the same destination (`RECEIPT_WAIT`, 60 s) when a reply is lost.
const PLACE_RECONCILE_WAIT: Duration = Duration::from_secs(90);

/// Unwrap start-envelope wrappers (`PlaceStart`, `StartAnyway`, `MachineStart`, `Admit`) for reply timeout calculation.
pub(crate) fn start_envelope_inner(request: &Request) -> Option<(&Request, Duration)> {
    match request {
        Request::Machine(MachineReq::PlaceStart { start, .. }) => {
            Some((start, PLACE_RECONCILE_WAIT))
        }
        Request::Session(SessionReq::StartAnyway { start })
        | Request::Machine(MachineReq::MachineStart { start, .. })
        | Request::Machine(MachineReq::Admit { start, .. }) => Some((start, Duration::ZERO)),
        _ => None,
    }
}

/// True for requests that close or tidy a session and may wait out a slow holder stop plus save.
pub(crate) fn is_close_request(request: &Request) -> bool {
    matches!(
        request,
        Request::Session(SessionReq::Close { .. } | SessionReq::SessionTidy { .. })
    )
}

/// Unwrap explicit local target (`--machine this-mac`), `Admit`, `MachineStart`, and `StartAnyway`.
pub(crate) fn unwrap_start_envelope(
    registry: &Mutex<Sessions>,
    home: &Path,
    request: Request,
    owner: bool,
) -> Result<(Request, StartFlags), String> {
    let (request, explicit_local) = unwrap_explicit_local(registry, home, request)?;
    let (request, admit_cap, from_admit) = unwrap_admit(request, owner)?;
    let (request, machine) = crate::machines::unwrap_machine_start(request, owner)?;
    let (request, anyway) = crate::pressure::unwrap_anyway(request, owner)?;
    Ok((
        request,
        StartFlags {
            anyway,
            machine,
            admit_cap,
            from_admit,
            from_relay: false,
            explicit_local,
        },
    ))
}

/// Reserve a worker slot off-lock (`effective_cap` read before acquiring `Mutex<Sessions>`) for
/// local starts (`server.rs::handle_start`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn reserve_start_slot<'a>(
    registry: &'a Mutex<Sessions>,
    sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    session: &StartSession,
    caller: Option<&crate::grants::Caller>,
    admit_cap: Option<u32>,
    receipt: Option<String>,
    from_admit: bool,
) -> Result<Option<HeldSlot<'a>>, String> {
    drop(sessions);
    // Staff receipts are minted by Ledger::ensure_staff_receipt and persisted
    // even when the owner starts the role with no parent session.
    let staffed = receipt.as_deref().is_some_and(|r| r.starts_with("staff-"));
    if !is_worker_start(session, caller, from_admit || staffed) {
        return Ok(None);
    }
    let cap = effective_cap(home, admit_cap)?;
    let token = registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .reserve_worker_slot(cap)?;
    Ok(Some(HeldSlot {
        guard: SlotGuard::new(registry, token),
        cap,
        receipt,
        remote_worker: from_admit,
    }))
}

/// Run plugin pre-start check off the registry lock when `!anyway`.
pub(crate) fn check_start_plugin<'a>(
    registry: &'a Mutex<Sessions>,
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    caller: Option<&crate::grants::Caller>,
    session: &StartSession,
    anyway: bool,
) -> Result<std::sync::MutexGuard<'a, Sessions>, String> {
    if !anyway {
        let asker = match caller {
            None => crate::plugins::Asker::Owner,
            Some(c) if c.id.starts_with(crate::tokens::CALLER) => crate::plugins::Asker::Token,
            Some(_) => crate::plugins::Asker::Agent,
        };
        drop(sessions);
        crate::plugins::check_start(home, asker, session)?;
        sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
    }
    Ok(sessions)
}

/// Reserve + commit a worker slot in one locked step (for `team::open_seat` Lead starts).
pub(crate) fn check_commit_slot(sessions: &mut Sessions, cap: Option<u32>) -> Result<(), String> {
    let tok = sessions.reserve_worker_slot(cap)?;
    sessions.commit_worker_slot(tok, cap)
}

/// Record start receipt & wake receipt waiters after a local `start_seat`.
pub(crate) fn finish_start_reply(
    registry: &Mutex<Sessions>,
    claim: &mut ReceiptClaim,
    had_slot: bool,
    receipt: Option<String>,
    from_admit: bool,
    reply: &crate::api::Response,
) {
    if let Ok(crate::api::Reply::Started { session: s, .. }) = reply {
        if !had_slot
            && (receipt.is_some() || from_admit)
            && let Ok(mut guard) = registry.lock()
        {
            guard.mark_started_receipt(&s.id, receipt, from_admit);
        }
        claim.started(&s.id);
    }
}

/// Reserve a worker slot off-lock (`effective_cap` read before acquiring `Mutex<Sessions>`) for
/// released memory-pressure holds (`server.rs::hold_session_start`).
pub(crate) fn reserve_held_slot<'a>(
    registry: &'a Mutex<Sessions>,
    session: &StartSession,
    caller: &crate::grants::Caller,
) -> Result<Option<HeldSlot<'a>>, String> {
    if !is_worker_start(session, Some(caller), false) {
        return Ok(None);
    }
    let home = registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .home()
        .to_path_buf();
    let cap = effective_cap(&home, None)?;
    let token = registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .reserve_worker_slot(cap)?;
    Ok(Some(HeldSlot {
        guard: SlotGuard::new(registry, token),
        cap,
        receipt: None,
        remote_worker: false,
    }))
}

/// Ticket 573 slice 2: how long a start retried with a receipt waits for the first start with it.
const RECEIPT_WAIT: Duration = Duration::from_secs(60);
/// Ticket 573: a receipt is 1-128 printable ASCII characters without spaces, so the store stays small.
pub fn check_receipt(receipt: &str) -> Result<(), String> {
    if (1..=128).contains(&receipt.len()) && receipt.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(
            "start_receipt_invalid: a receipt is 1-128 printable ASCII characters, no spaces"
                .into(),
        )
    }
}
/// Start receipts kept, oldest dropped first.
const RECEIPTS_MAX: usize = 1024;
/// (the starting session's id, or `None` for the owner; the receipt)
// shortcut: receipts live in this core's memory, so a retry after a core restart starts again; upgrade by storing the
// receipt with the session record if retries across restarts are needed.
static RECEIPTS: Mutex<std::collections::VecDeque<(ReceiptKey, Option<String>)>> =
    Mutex::new(std::collections::VecDeque::new());
enum ClaimOutcome {
    Claimed,
    InFlight,
    Started(String),
    StaleInFlight,
}
fn receipt_claim(key: &ReceiptKey) -> ClaimOutcome {
    let mut receipts = RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
    // Exact same-caller (same-epoch) match wins before cross-epoch stale check.
    if let Some((_, id)) = receipts.iter().find(|(k, _)| k == key) {
        return match id {
            Some(id) => ClaimOutcome::Started(id.clone()),
            None => ClaimOutcome::InFlight,
        };
    }
    // DF-01: fail closed if the same lead already has an in-flight start for this receipt under
    // an earlier origin `remote_epoch` (e.g. a slow worktree prepare that has not committed yet).
    if let Some(caller_id) = key.0.as_deref()
        && let Some(lead) = crate::machines::caller_lead_id(caller_id)
        && receipts.iter().any(|((other_caller, other_receipt), id)| {
            id.is_none()
                && other_receipt == &key.1
                && other_caller.as_deref().is_some_and(|other| {
                    other != caller_id && crate::machines::caller_lead_id(other) == Some(lead)
                })
        })
    {
        return ClaimOutcome::StaleInFlight;
    }
    if receipts.len() >= RECEIPTS_MAX {
        // Never drop a claim still starting: its retry would start a second session.
        if let Some(done) = receipts.iter().position(|(_, id)| id.is_some()) {
            receipts.remove(done);
        }
    }
    receipts.push_back((key.clone(), None));
    ClaimOutcome::Claimed
}
/// A claimed receipt; dropped before `started`, it is released so a later retry starts again.
pub(crate) struct ReceiptClaim(Option<ReceiptKey>);
impl ReceiptClaim {
    pub(crate) fn empty() -> Self {
        Self(None)
    }
    pub(crate) fn started(&mut self, id: &str) {
        let Some(key) = self.0.take() else { return };
        let mut receipts = RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = receipts.iter_mut().find(|(k, _)| *k == key) {
            row.1 = Some(id.into());
        }
    }
}
impl Drop for ReceiptClaim {
    fn drop(&mut self) {
        if let Some(key) = self.0.take() {
            let mut receipts = RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
            receipts.retain(|(k, _)| *k != key);
        }
    }
}
pub(crate) fn claim_or_wait_receipt<'a>(
    registry: &'a Mutex<Sessions>,
    mut sessions: std::sync::MutexGuard<'a, Sessions>,
    caller_id: Option<String>,
    receipt: String,
    claim: &mut ReceiptClaim,
) -> Result<
    (
        std::sync::MutexGuard<'a, Sessions>,
        Option<crate::api::Reply>,
    ),
    String,
> {
    check_receipt(&receipt)?;
    // Exact same-epoch / same-caller match first so retries on the current epoch deduplicate cleanly.
    if let Some(existing) = sessions.find_session_by_receipt(caller_id.as_deref(), &receipt) {
        return Ok((
            sessions,
            Some(crate::api::Reply::Started {
                session: existing,
                placed: None,
            }),
        ));
    }
    // DF-01: fail closed on a committed session from an earlier origin epoch before claiming.
    if let Some(cid) = caller_id.as_deref()
        && let Some(existing_id) = sessions.find_stale_receipt_session(cid, &receipt)
    {
        return Err(format!(
            "start_receipt_stale: this receipt already started session {existing_id} before the origin core restarted; close that session or use a new receipt"
        ));
    }
    let key = (caller_id, receipt);
    let until = std::time::Instant::now() + RECEIPT_WAIT;
    loop {
        match receipt_claim(&key) {
            ClaimOutcome::Claimed => {
                claim.0 = Some(key);
                return Ok((sessions, None));
            }
            ClaimOutcome::StaleInFlight => {
                return Err(
                    "start_receipt_stale: this receipt is already starting from before the origin core restarted; wait for it to finish and close that session, or use a new receipt"
                        .into(),
                );
            }
            ClaimOutcome::Started(id) => {
                let reply = sessions
                    .handle(crate::api::Request::Session(SessionReq::AgentGet { id }))
                    .map(|r| match r {
                        crate::api::Reply::Agent { session } => crate::api::Reply::Started {
                            session,
                            placed: None,
                        },
                        r => r,
                    })?;
                return Ok((sessions, Some(reply)));
            }
            ClaimOutcome::InFlight if std::time::Instant::now() < until => {
                drop(sessions);
                std::thread::sleep(Duration::from_millis(50));
                sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
            }
            ClaimOutcome::InFlight => {
                return Err("start_receipt_busy: a start with this receipt still runs".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::SessionState;
    use std::sync::{Arc, Barrier};

    #[test]
    fn slot_table_enforces_cap_prunes_90s_lease_and_rechecks_commit() {
        let mut table = SlotTable::default();
        let t0 = Instant::now();
        let tok1 = table.reserve(0, Some(2), t0).unwrap();
        let tok2 = table.reserve(0, Some(2), t0).unwrap();
        let err = table.reserve(0, Some(2), t0).unwrap_err();
        assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::CapacityFull));

        // 89 s: still live (valid 75 s worktree start must NOT be aborted)
        assert_eq!(table.live_count(t0 + Duration::from_secs(89)), 2);

        // 90 s: lease expires
        assert_eq!(table.live_count(t0 + SLOT_LEASE), 0);

        // Late commit after lease expiry when another worker filled the cap is refused
        let late = table
            .commit_check(tok1, 2, Some(2), t0 + SLOT_LEASE)
            .unwrap_err();
        assert_eq!(RefusalCode::parse(&late), Some(RefusalCode::CapacityFull));

        // Late commit when capacity is still free succeeds
        table
            .commit_check(tok2, 1, Some(2), t0 + SLOT_LEASE)
            .unwrap();
    }

    #[test]
    fn slot_table_concurrent_barrier_race_admits_exactly_one() {
        let table = Arc::new(Mutex::new(SlotTable::default()));
        let barrier = Arc::new(Barrier::new(4));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let t = Arc::clone(&table);
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                t.lock().unwrap().reserve(1, Some(2), Instant::now())
            }));
        }
        let mut ok = 0;
        let mut full = 0;
        for h in handles {
            match h.join().unwrap() {
                Ok(_) => ok += 1,
                Err(e) => {
                    assert_eq!(RefusalCode::parse(&e), Some(RefusalCode::CapacityFull));
                    full += 1;
                }
            }
        }
        assert_eq!(ok, 1, "exactly one racer may claim the last slot");
        assert_eq!(full, 3);
        assert_eq!(table.lock().unwrap().live_count(Instant::now()), 1);
    }

    #[test]
    fn worker_predicate_counts_delegated_teammate_remote_and_excludes_owner_and_shells() {
        let base = |kind: AgentKind, parent: Option<&str>, teammate: Option<&str>, remote: bool| {
            let mut s: Session = serde_json::from_value(serde_json::json!({
                "id": "s1",
                "kind": kind,
                "project": "/tmp/p",
                "cwd": "/tmp/p",
                "label": "l",
                "state": SessionState::Running,
                "agent_session_id": null,
                "agent_version": null,
                "untested": false,
                "pid": null,
            }))
            .unwrap();
            s.parent = parent.map(str::to_string);
            s.teammate = teammate.map(str::to_string);
            s.remote_worker = remote;
            s
        };
        let mut hat = base(AgentKind::Claude, None, None, false);
        assert!(!is_worker_entry(&hat, true));
        hat.start_receipt = Some("staff-builder-example".into());
        let saved = serde_json::to_vec(&hat).unwrap();
        let restored: Session = serde_json::from_slice(&saved).unwrap();
        assert!(is_worker_entry(&restored, true));
        assert!(!is_worker_entry(&restored, false));
        hat.start_receipt = Some("ordinary-retry".into());
        assert!(!is_worker_entry(&hat, true));
        hat.start_receipt = Some("staff-core-review".into());
        assert!(is_worker_entry(&hat, true));
        // The marker never turns a retained shell into a worker.
        hat.kind = AgentKind::Shell;
        assert!(!is_worker_entry(&hat, true));
        // Interactive shell even with parent: NOT a worker
        assert!(!is_worker_entry(
            &base(AgentKind::Shell, Some("lead"), None, false),
            true
        ));
        let child = base(AgentKind::Claude, Some("lead"), None, false);
        assert!(!is_worker_entry(&child, false));
        assert!(is_worker_entry(&child, true));
        let acp = base(AgentKind::Acp, Some("lead"), None, false);
        assert!(is_worker_entry(&acp, true));
        // Teammate seat: counted
        assert!(is_worker_entry(
            &base(AgentKind::Codex, None, Some("builder"), false),
            true
        ));
        // Owner remote-started agent worker: counted
        assert!(is_worker_entry(
            &base(AgentKind::Claude, None, None, true),
            true
        ));
    }

    #[test]
    fn unwrap_admit_rejects_non_owner_and_non_start_variants() {
        let bad = Request::Machine(MachineReq::Admit {
            cap: Some(2),
            start: Box::new(Request::Session(SessionReq::List)),
        });
        assert!(unwrap_admit(bad.clone(), false).is_err());
        assert!(unwrap_admit(bad, true).is_err());

        let nested = Request::Machine(MachineReq::Admit {
            cap: Some(2),
            start: Box::new(Request::Machine(MachineReq::Admit {
                cap: Some(1),
                start: Box::new(Request::Session(SessionReq::List)),
            })),
        });
        assert!(unwrap_admit(nested, true).is_err());

        let zero = Request::Machine(MachineReq::Admit {
            cap: Some(0),
            start: Box::new(Request::Machine(MachineReq::MachineStart {
                access: MachineAccess::ApprovalRequired,
                start: Box::new(Request::Session(SessionReq::List)),
            })),
        });
        assert!(unwrap_admit(zero, true).is_err());
    }
}
#[test]
fn a_non_owner_start_never_has_unbounded_cap() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_path_buf();
    let limit = super::health::collect_counts(&home, 0, 0).capacity.limit;
    assert_eq!(effective_cap(&home, None).unwrap(), Some(limit));
    assert_eq!(effective_cap(&home, Some(1)).unwrap(), Some(1));
}

#[derive(Default, Debug)]
pub(crate) struct PoolLeases(std::sync::Arc<Mutex<BTreeMap<String, u32>>>);

#[derive(Debug)]
pub(crate) struct PoolLease {
    counts: std::sync::Arc<Mutex<BTreeMap<String, u32>>>,
    key: String,
}
impl Drop for PoolLease {
    fn drop(&mut self) {
        let mut counts = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = counts.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                counts.remove(&self.key);
            }
        }
    }
}
impl PoolLeases {
    pub(crate) fn reserve(
        &self,
        pool: &nunchiro_vocab::PoolId,
        fp: Option<&str>,
        limit: u32,
    ) -> Option<PoolLease> {
        let key = crate::staffing::InFlight::key(pool, fp);
        let mut counts = self.0.lock().ok()?;
        let n = counts.entry(key.clone()).or_default();
        if *n >= limit {
            return None;
        }
        *n += 1;
        Some(PoolLease {
            counts: self.0.clone(),
            key,
        })
    }
    pub(crate) fn snapshot(&self) -> BTreeMap<String, u32> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
