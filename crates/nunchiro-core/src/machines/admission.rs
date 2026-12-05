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
    #[allow(dead_code)]
    receipt_key: Option<ReceiptKey>,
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

    pub(crate) fn reserve(
        &mut self,
        active: usize,
        cap: Option<u32>,
        receipt_key: Option<ReceiptKey>,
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
                receipt_key,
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
    pub(crate) fn commit(&mut self, sessions: &mut Sessions, cap: Option<u32>) -> Result<(), String> {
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
        if self.armed
            && let Ok(mut sessions) = self.registry.lock()
        {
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
    if let Request::Forwarded {
        request: inner, ..
    } = &*start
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
    let asks_bypass = start.args.iter().any(|a| {
        a == "--dangerously-skip-permissions"
            || a == "--dangerously-bypass-approvals-and-sandbox"
            || a == "--yolo"
            || a == "bypassPermissions"
            || a == "never"
    });
    if asks_bypass {
        return Err(RefusalCode::ApprovalRequired.format(
            "requested permission flags exceed this machine's access level",
        ));
    }
    Ok(())
}

/// SET-2 Target Resolution Rules 1 & 2:
/// - Rule 1: Explicit target wins (`"this-mac"` / `""` => `Ok(None)` local; unknown alias => `Err(offline: ...)`).
/// - Rule 2: Otherwise `Place.default_machine` for canonical project (`None` => local).
pub(crate) fn resolve_target_machine(
    home: &Path,
    project: &Path,
    explicit: Option<&str>,
    known_aliases: &[String],
) -> Result<Option<String>, String> {
    if let Some(raw) = explicit {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("this-mac") {
            return Ok(None);
        }
        if !known_aliases.iter().any(|a| a == trimmed) {
            return Err(RefusalCode::Offline.format(&format!(
                "machine alias {trimmed:?} is not paired"
            )));
        }
        return Ok(Some(trimmed.to_string()));
    }
    let canonical = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    let place = crate::ledger::Ledger::open(home).place(&canonical);
    let Some(alias) = place.default_machine else {
        return Ok(None);
    };
    if !known_aliases.iter().any(|a| a == &alias) {
        return Err(RefusalCode::Offline.format(&format!(
            "project default machine {alias:?} is not paired"
        )));
    }
    Ok(Some(alias))
}

/// SET-2 Rule 1: `Request::Remote { machine: "this-mac", .. }` (when `"this-mac"` is not a paired SSH alias)
/// explicitly targets This Mac and bypasses `Place.default_machine`.
pub(crate) fn unwrap_explicit_local(
    registry: &Mutex<Sessions>,
    home: &Path,
    request: Request,
) -> (Request, bool) {
    let Request::Remote {
        ref machine,
        ref request,
    } = request
    else {
        return (request, false);
    };
    if !machine.eq_ignore_ascii_case("this-mac")
        || matches!(
            **request,
            Request::Admit { .. } | Request::MachineStart { .. } | Request::Forwarded { .. }
        )
    {
        return (
            Request::Remote {
                machine: machine.clone(),
                request: request.clone(),
            },
            false,
        );
    }
    let is_paired = registry
        .lock()
        .ok()
        .and_then(|s| crate::machines::known(home).ok().map(|k| s.remote_aliases(k)))
        .is_some_and(|aliases| aliases.iter().any(|a| a == machine));
    if is_paired {
        return (
            Request::Remote {
                machine: machine.clone(),
                request: request.clone(),
            },
            false,
        );
    }
    ((**request).clone(), true)
}

/// SET-2 Rule 2 & 4: Resolve `Place.default_machine` for a local worker start with no explicit machine target.
/// Returns `Ok(None)` to stay local, `Ok(Some((alias, rewritten_request)))` to route remotely, or a typed
/// refusal (`offline:` / `project_not_allowed:`) with zero silent local fallback.
pub(crate) fn default_remote_start(
    sessions: &Sessions,
    home: &Path,
    session: &StartSession,
    folder: Option<&PathBuf>,
    start_env: &std::collections::BTreeMap<String, String>,
    receipt: Option<&str>,
    anyway: bool,
) -> Result<Option<(String, Request)>, String> {
    let aliases = sessions.remote_aliases(crate::machines::known(home)?);
    let Some(alias) = resolve_target_machine(home, &session.project, None, &aliases)? else {
        return Ok(None);
    };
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

/// SET-2 Rule 2: if a worker start targets a project with `Place.default_machine`, dispatch it remotely
/// (failing closed if locked/token/unmapped) and return `Some(response)`; otherwise return `None` with
/// the `MutexGuard` intact for local execution.
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_route_default_start<'a>(
    registry: &'a Mutex<Sessions>,
    sessions: std::sync::MutexGuard<'a, Sessions>,
    home: &Path,
    req_token: &str,
    caller: Option<&crate::grants::Caller>,
    stopping: &std::sync::atomic::AtomicBool,
    session: &StartSession,
    folder: Option<&PathBuf>,
    start_env: &std::collections::BTreeMap<String, String>,
    receipt: Option<&str>,
    anyway: bool,
) -> Result<std::sync::MutexGuard<'a, Sessions>, crate::api::Response> {
    let routed = match default_remote_start(&sessions, home, session, folder, start_env, receipt, anyway) {
        Ok(Some(r)) => r,
        Ok(None) => return Ok(sessions),
        Err(e) => return Err(Err(e)),
    };
    let (alias, mut req) = routed;
    if let Some(c) = caller {
        if sessions.locked(&c.id) {
            return Err(Err("the chief of staff's seat works on this Mac only".into()));
        }
        if sessions.token_of(c).is_some() {
            return Err(Err("operation not granted to a token on another machine".into()));
        }
        drop(sessions);
        if let Err(e) = crate::plugins::check_request(home, crate::plugins::Asker::Agent, &c.id, &mut req, true) {
            return Err(Err(e));
        }
        return Err(crate::grants::dispatch_remote(registry, req_token, alias, req, stopping));
    }
    drop(sessions);
    Err(crate::server::remote_from_owner(registry, home, req_token, alias, req, stopping))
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
/// `None`: the receipt is new and now claimed by this start. `Some(None)`: a start with it still runs.
/// `Some(Some(id))`: it started session `id`.
fn receipt_claim(key: &ReceiptKey) -> Option<Option<String>> {
    let mut receipts = RECEIPTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, id)) = receipts.iter().find(|(k, _)| k == key) {
        return Some(id.clone());
    }
    if receipts.len() >= RECEIPTS_MAX {
        // Never drop a claim still starting: its retry would start a second session.
        if let Some(done) = receipts.iter().position(|(_, id)| id.is_some()) {
            receipts.remove(done);
        }
    }
    receipts.push_back((key.clone(), None));
    None
}
/// A claimed receipt; dropped before `started`, it is released so a later retry starts again.
pub(crate) struct ReceiptClaim(Option<ReceiptKey>);
impl ReceiptClaim {
    pub(crate) fn empty() -> Self { Self(None) }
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
) -> Result<(std::sync::MutexGuard<'a, Sessions>, Option<crate::api::Reply>), String> {
    check_receipt(&receipt)?;
    if let Some(existing) = sessions.find_session_by_receipt(caller_id.as_deref(), &receipt) {
        return Ok((sessions, Some(crate::api::Reply::Started { session: existing })));
    }
    let key = (caller_id, receipt);
    let until = std::time::Instant::now() + RECEIPT_WAIT;
    loop {
        match receipt_claim(&key) {
            None => {
                claim.0 = Some(key);
                return Ok((sessions, None));
            }
            Some(Some(id)) => {
                let reply = sessions.handle(crate::api::Request::AgentGet { id }).map(|r| match r {
                    crate::api::Reply::Agent { session } => crate::api::Reply::Started { session },
                    r => r,
                })?;
                return Ok((sessions, Some(reply)));
            }
            Some(None) if std::time::Instant::now() < until => {
                drop(sessions);
                std::thread::sleep(Duration::from_millis(50));
                sessions = registry.lock().map_err(|_| "session registry unavailable")?;
            }
            Some(None) => {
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
        let tok1 = table.reserve(0, Some(2), None, t0).unwrap();
        let tok2 = table.reserve(0, Some(2), None, t0).unwrap();
        let err = table.reserve(0, Some(2), None, t0).unwrap_err();
        assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::CapacityFull));

        // 89 s: still live (valid 75 s worktree start must NOT be aborted)
        assert_eq!(table.live_count(t0 + Duration::from_secs(89)), 2);

        // 90 s: lease expires
        assert_eq!(table.live_count(t0 + SLOT_LEASE), 0);

        // Late commit after lease expiry when another worker filled the cap is refused
        let late = table.commit_check(tok1, 2, Some(2), t0 + SLOT_LEASE).unwrap_err();
        assert_eq!(RefusalCode::parse(&late), Some(RefusalCode::CapacityFull));

        // Late commit when capacity is still free succeeds
        table.commit_check(tok2, 1, Some(2), t0 + SLOT_LEASE).unwrap();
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
                t.lock().unwrap().reserve(1, Some(2), None, Instant::now())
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
            })).unwrap();
            s.parent = parent.map(str::to_string);
            s.teammate = teammate.map(str::to_string);
            s.remote_worker = remote;
            s
        };
        // Owner's own interactive Claude tab: NOT a worker
        assert!(!is_worker_entry(&base(AgentKind::Claude, None, None, false), true));
        // Interactive shell even with parent: NOT a worker
        assert!(!is_worker_entry(&base(AgentKind::Shell, Some("lead"), None, false), true));
        // Exited agent whose shell lingered (`agent_live = false`): NOT a worker
        assert!(!is_worker_entry(&base(AgentKind::Claude, Some("lead"), None, false), false));
        // Delegated Claude/Codex/ACP workers: counted
        assert!(is_worker_entry(&base(AgentKind::Claude, Some("lead"), None, false), true));
        assert!(is_worker_entry(&base(AgentKind::Acp, Some("lead"), None, false), true));
        // Teammate seat: counted
        assert!(is_worker_entry(&base(AgentKind::Codex, None, Some("builder"), false), true));
        // Owner remote-started agent worker: counted
        assert!(is_worker_entry(&base(AgentKind::Claude, None, None, true), true));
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

    #[test]
    fn target_resolution_rules_1_and_2() {
        let dir = std::env::temp_dir().join(format!("nunchiro-adm-{}", crate::store::new_id().unwrap())); std::fs::create_dir_all(&dir).unwrap();
        let proj = dir.as_path().join("repo");
        std::fs::create_dir_all(&proj).unwrap();
        let aliases = vec!["mbp".to_string(), "mini".to_string()];

        // Default with no place setting -> local (None)
        assert_eq!(resolve_target_machine(dir.as_path(), &proj, None, &aliases).unwrap(), None);

        // Set project default_machine = "mbp"
        let ledger = crate::ledger::Ledger::open(dir.as_path());
        let canon = std::fs::canonicalize(&proj).unwrap();
        ledger.set_rule(&canon, |p| { p.default_machine = Some("mbp".into()); Ok(()) }).unwrap();
        assert_eq!(
            resolve_target_machine(dir.as_path(), &proj, None, &aliases).unwrap(),
            Some("mbp".into())
        );

        // Explicit "this-mac" overrides Place.default_machine
        assert_eq!(
            resolve_target_machine(dir.as_path(), &proj, Some("this-mac"), &aliases).unwrap(),
            None
        );

        // Explicit "mini" overrides Place.default_machine
        assert_eq!(
            resolve_target_machine(dir.as_path(), &proj, Some("mini"), &aliases).unwrap(),
            Some("mini".into())
        );

        // Unknown explicit alias fails closed with offline:
        let err = resolve_target_machine(dir.as_path(), &proj, Some("ghost"), &aliases).unwrap_err();
        assert_eq!(RefusalCode::parse(&err), Some(RefusalCode::Offline));
    }
}
