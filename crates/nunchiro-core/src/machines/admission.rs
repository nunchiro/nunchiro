//! SET-2: destination atomic worker admission, 90 s reservation lease, off-lock RAII SlotGuard, and target resolution.
use super::{MachineAccess, meta};
use crate::{
    api::{AgentKind, RefusalCode, Request, Session, StartSession},
    grants::Caller,
    sessions::Sessions,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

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
        sessions.commit_worker_slot(self.token, cap)
    }

    /// Disarm and release the reservation using an already-held `&mut Sessions`.
    #[cfg(test)]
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
        && (meta.parent.is_some() || meta.teammate.is_some() || meta.remote_worker)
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

/// Effective cap on this destination core: `min_some(origin_cap, this_mac.max_workers)`.
/// Fails closed if `machine-meta.v1.json` is corrupt or a symlink.
pub(crate) fn effective_cap(home: &Path, admit_cap: Option<u32>) -> Result<Option<u32>, String> {
    let file = meta::load(home)?;
    Ok(min_some(admit_cap, file.this_mac.max_workers))
}

/// Unwrap `Request::Admit { cap, start }` on the destination core (owner/SSH-relay only, never nested).
pub(crate) fn unwrap_admit(
    request: Request,
    owner: bool,
) -> Result<(Request, Option<u32>, bool), String> {
    let Request::Admit { cap, start } = request else {
        return Ok((request, None, false));
    };
    if !owner {
        return Err("operation not granted".into());
    }
    if let Some(c) = cap
        && !(meta::MAX_WORKERS_MIN..=meta::MAX_WORKERS_MAX).contains(&c)
    {
        return Err(format!(
            "max_workers must be between {} and {}",
            meta::MAX_WORKERS_MIN,
            meta::MAX_WORKERS_MAX
        ));
    }
    let valid_inner = matches!(
        *start,
        Request::Start { .. }
            | Request::StartAnyway { .. }
            | Request::MachineStart { .. }
            | Request::Forwarded { .. }
    );
    if !valid_inner {
        return Err("admit carries a start request only".into());
    }
    if let Request::Forwarded { request: inner, .. } = &*start
        && !matches!(**inner, Request::Start { .. } | Request::StartAnyway { .. })
    {
        return Err("admit carries a start request only".into());
    }
    Ok((*start, cap, true))
}

/// Check if a start's explicit permission args exceed a paired machine's `MachineAccess` ceiling.
pub(crate) fn check_access_ceiling(
    access: MachineAccess,
    start: &StartSession,
) -> Result<(), String> {
    if access == MachineAccess::FullAccess {
        return Ok(());
    }
    let mut asks_bypass = false;
    let mut prev_approval_flag = false;
    let mut prev_perm_flag = false;
    let mut prev_sandbox_flag = false;
    let mut prev_config_flag = false;
    for a in &start.args {
        if a == "--dangerously-skip-permissions"
            || a == "--dangerously-bypass-approvals-and-sandbox"
            || a == "--yolo"
            || a == "--permission-mode=bypassPermissions"
            || a == "--ask-for-approval=never"
            || a == "-a=never"
            || a == "-anever"
            || a == "--sandbox=danger-full-access"
            || a == "-s=danger-full-access"
            || a == "-sdanger-full-access"
            || a == "-c=approval_policy=never"
            || a == "-capproval_policy=never"
            || (prev_perm_flag && a == "bypassPermissions")
            || (prev_approval_flag && a == "never")
            || (prev_sandbox_flag && a == "danger-full-access")
            || (prev_config_flag && a == "approval_policy=never")
        {
            asks_bypass = true;
            break;
        }
        prev_approval_flag = a == "-a" || a == "--ask-for-approval";
        prev_perm_flag = a == "--permission-mode";
        prev_sandbox_flag = a == "-s" || a == "--sandbox";
        prev_config_flag = a == "-c" || a == "--config";
    }
    if asks_bypass {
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
    let Request::Remote { machine, request } = request else {
        return Ok((request, false));
    };
    let is_local_name =
        machine.eq_ignore_ascii_case("this-mac") || machine.eq_ignore_ascii_case("local");
    if !is_local_name
        || !matches!(
            *request,
            Request::Start { .. } | Request::StartAnyway { .. }
        )
    {
        return Ok((Request::Remote { machine, request }, false));
    }
    let known = crate::machines::known(home)?;
    let is_paired = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?
        .remote_aliases(known)
        .iter()
        .any(|a| a == &machine);
    if is_paired {
        return Ok((Request::Remote { machine, request }, false));
    }
    Ok((*request, true))
}

/// SET-2 Rule 2 & 4: Resolve `Place.default_machine` for a local worker start with no explicit machine target.
/// Returns `Ok(None)` to stay local, `Ok(Some((alias, rewritten_request)))` to route remotely, or a typed
/// refusal (`offline:` / `project_not_allowed:`) with zero silent local fallback.
pub(crate) fn project_default_machine(
    home: &Path,
    project: &Path,
) -> Result<Option<String>, String> {
    let canonical = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    Ok(crate::ledger::Ledger::open(home)
        .try_place(&canonical)?
        .default_machine)
}

#[cfg(test)]
pub(crate) fn default_remote_start(
    sessions: &Sessions,
    home: &Path,
    session: &StartSession,
    folder: Option<&PathBuf>,
    start_env: &std::collections::BTreeMap<String, String>,
    receipt: Option<&str>,
    anyway: bool,
) -> Result<Option<(String, Request)>, String> {
    // An explicit local worktree folder lives on This Mac; never drop it to open a blank remote worktree.
    if folder.is_some() {
        return Ok(None);
    }
    // Check Place.default_machine FIRST so a corrupt machines.json never blocks projects with no default machine.
    let Some(alias) = project_default_machine(home, &session.project)? else {
        return Ok(None);
    };
    let aliases = sessions.remote_aliases(crate::machines::known(home)?);
    if !aliases.iter().any(|a| a == &alias) {
        return Err(RefusalCode::Offline
            .format(&format!("project default machine {alias:?} is not paired")));
    }
    let canonical =
        std::fs::canonicalize(&session.project).unwrap_or_else(|_| session.project.clone());
    let cfg = sessions.machine_config(&alias);
    let mapped = cfg
        .projects
        .get(&canonical)
        .or_else(|| cfg.projects.get(&session.project))
        .ok_or_else(|| {
            RefusalCode::ProjectNotAllowed.format(&format!(
                "project default machine {alias:?} has no folder mapping for this project"
            ))
        })?;
    let mut remote_session = session.clone();
    remote_session.project = mapped.clone();
    if folder.is_some() {
        remote_session.worktree = true;
    }
    let start = Request::Start {
        session: remote_session,
        folder: None,
        env: start_env.clone(),
        receipt: receipt.map(str::to_string),
    };
    let routed = if anyway {
        Request::StartAnyway {
            start: Box::new(start),
        }
    } else {
        start
    };
    Ok(Some((alias, routed)))
}

#[cfg(test)]
pub(crate) fn start_receipt_of(request: &Request) -> Option<&str> {
    match request {
        Request::Start { receipt, .. } => receipt.as_deref(),
        Request::StartAnyway { start } => start_receipt_of(start),
        Request::MachineStart { start, .. } | Request::Admit { start, .. } => {
            start_receipt_of(start)
        }
        Request::Forwarded { request, .. } => start_receipt_of(request),
        _ => None,
    }
}

pub(crate) struct StartFlags {
    pub anyway: bool,
    pub machine: Option<MachineAccess>,
    pub admit_cap: Option<u32>,
    pub from_admit: bool,
    pub explicit_local: bool,
}

pub(crate) struct HeldSlot<'a> {
    pub guard: SlotGuard<'a>,
    pub cap: Option<u32>,
    pub receipt: Option<String>,
    pub remote_worker: bool,
}

pub(crate) enum RouteOrLock<'a> {
    Continue(std::sync::MutexGuard<'a, Sessions>),
    Routed(Box<crate::api::Response>),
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
            explicit_local,
        },
    ))
}

/// SET-2 Rule 2: if a worker start targets a project with `Place.default_machine`, dispatch it remotely
/// (failing closed if locked/token/unmapped); otherwise return the `MutexGuard` intact for local execution.
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_route_default_start<'a>(
    registry: &'a Mutex<Sessions>,
    sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    req_token: &str,
    caller: &crate::grants::Caller,
    stopping: &std::sync::atomic::AtomicBool,
    session: &StartSession,
    folder: Option<&PathBuf>,
    start_env: &std::collections::BTreeMap<String, String>,
    receipt: Option<&str>,
    anyway: bool,
) -> RouteOrLock<'a> {
    let routed_err = |e: String| RouteOrLock::Routed(Box::new(Err(e)));
    // An explicit local worktree folder lives on This Mac; never drop it to open a blank remote worktree.
    if folder.is_some() {
        return RouteOrLock::Continue(sessions);
    }
    // Release Mutex<Sessions> before reading ledger/machines.json from disk.
    drop(sessions);
    let alias = match project_default_machine(home, &session.project) {
        Ok(Some(a)) => a,
        Ok(None) => {
            return match registry.lock() {
                Ok(s) => RouteOrLock::Continue(s),
                Err(_) => routed_err("session registry unavailable".into()),
            };
        }
        Err(e) => return routed_err(e),
    };
    let known = match crate::machines::known(home) {
        Ok(k) => k,
        Err(e) => return routed_err(e),
    };
    let sessions = match registry.lock() {
        Ok(s) => s,
        Err(_) => return routed_err("session registry unavailable".into()),
    };
    if !sessions.remote_aliases(known).iter().any(|a| a == &alias) {
        return routed_err(
            RefusalCode::Offline
                .format(&format!("project default machine {alias:?} is not paired")),
        );
    }
    let canonical =
        std::fs::canonicalize(&session.project).unwrap_or_else(|_| session.project.clone());
    let cfg = sessions.machine_config(&alias);
    let Some(mapped) = cfg
        .projects
        .get(&canonical)
        .or_else(|| cfg.projects.get(&session.project))
        .cloned()
    else {
        return routed_err(RefusalCode::ProjectNotAllowed.format(&format!(
            "project default machine {alias:?} has no folder mapping for this project"
        )));
    };
    if sessions.locked(&caller.id) {
        return routed_err("the chief of staff's seat works on this Mac only".into());
    }
    if sessions.token_of(caller).is_some() {
        return routed_err("operation not granted to a token on another machine".into());
    }
    drop(sessions);
    let mut remote_session = session.clone();
    remote_session.project = mapped;
    if folder.is_some() {
        remote_session.worktree = true;
    }
    let start = Request::Start {
        session: remote_session,
        folder: None,
        env: start_env.clone(),
        receipt: receipt.map(str::to_string),
    };
    let mut req = if anyway {
        Request::StartAnyway {
            start: Box::new(start),
        }
    } else {
        start
    };
    if let Err(e) = crate::plugins::check_request(
        home,
        crate::plugins::Asker::Agent,
        &caller.id,
        &mut req,
        true,
    ) {
        return routed_err(e);
    }
    RouteOrLock::Routed(Box::new(crate::grants::dispatch_remote(
        registry, req_token, alias, req, stopping,
    )))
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
    if !is_worker_start(session, caller, from_admit) {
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
    if let Ok(crate::api::Reply::Started { session: s }) = reply {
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
            Some(crate::api::Reply::Started { session: existing }),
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
                let reply =
                    sessions
                        .handle(crate::api::Request::AgentGet { id })
                        .map(|r| match r {
                            crate::api::Reply::Agent { session } => {
                                crate::api::Reply::Started { session }
                            }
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
        // Owner's own interactive Claude tab: NOT a worker
        assert!(!is_worker_entry(
            &base(AgentKind::Claude, None, None, false),
            true
        ));
        // Interactive shell even with parent: NOT a worker
        assert!(!is_worker_entry(
            &base(AgentKind::Shell, Some("lead"), None, false),
            true
        ));
        // Exited agent whose shell lingered (`agent_live = false`): NOT a worker
        assert!(!is_worker_entry(
            &base(AgentKind::Claude, Some("lead"), None, false),
            false
        ));
        // Delegated Claude/Codex/ACP workers: counted
        assert!(is_worker_entry(
            &base(AgentKind::Claude, Some("lead"), None, false),
            true
        ));
        assert!(is_worker_entry(
            &base(AgentKind::Acp, Some("lead"), None, false),
            true
        ));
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
        let bad = Request::Admit {
            cap: Some(2),
            start: Box::new(Request::List),
        };
        assert!(unwrap_admit(bad.clone(), false).is_err());
        assert!(unwrap_admit(bad, true).is_err());

        let nested = Request::Admit {
            cap: Some(2),
            start: Box::new(Request::Admit {
                cap: Some(1),
                start: Box::new(Request::List),
            }),
        };
        assert!(unwrap_admit(nested, true).is_err());

        let zero = Request::Admit {
            cap: Some(0),
            start: Box::new(Request::MachineStart {
                access: MachineAccess::ApprovalRequired,
                start: Box::new(Request::List),
            }),
        };
        assert!(unwrap_admit(zero, true).is_err());
    }
}
