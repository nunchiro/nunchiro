//! L3 placement integration: authoritative `SeatClass` derivation (`local_only(class)`),
//! `FleetSnapshot` + `ProjectPlaces` assembly from `Sessions` + `Config.projects` + `MetaFileV2`,
//! `Request::PlaceExplain` dry-run handler, and start placement + bounded retry orchestration.
//! Free functions only (zero `impl Sessions`, zero `Mutex<Sessions>` text) so R4/R8 ratchets stay flat.
use super::Sessions;
use crate::{
    api::{AgentKind, Reply, Request, Response, Session, StartSession},
    caps::WebReach,
    grants::Caller,
    machines::{
        ChannelState, PROTOCOL, health, known,
        place::{
            self, Ask, Decision, ExplainResult, FleetSnapshot, MachineFacts, MachineRef,
            PermissionMode, PlacedReply, ProjectFolder, ProjectPlaces, Reachability, SeatClass,
            Target, local_only, local_only_refusal,
        },
        policy::{self, FleetRunsOn, LinkAccess, MetaFileV2},
    },
    queue::now_ms,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::MutexGuard,
    time::Instant,
};

const PEER_HEALTH_STALE_MS: u64 = 10_000;

/// Authoritative seat classification for an existing session record.
pub(crate) fn classify_session(sessions: &Sessions, home: &Path, meta: &Session) -> SeatClass {
    if meta.reach.is_some_and(|r| r.hands) {
        return SeatClass::Hands;
    }
    let teammate = meta.teammate.as_deref().and_then(|id| {
        crate::team::Team::open(home)
            .list()
            .ok()
            .and_then(|list| list.into_iter().find(|t| t.id == id))
    });
    if meta.home_lock || crate::home_lock::in_home(home, &meta.project) {
        if teammate.as_ref().is_some_and(|t| !t.lead) {
            return SeatClass::HomeBot;
        }
        return SeatClass::ChiefOfStaff;
    }
    if let Some(ref t) = teammate {
        if t.project.is_none() {
            return SeatClass::HomeBot;
        }
        if t.lead {
            return SeatClass::Lead;
        }
    }
    if crate::ledger::Ledger::open(home)
        .place(&meta.project)
        .coordinator
        .as_deref()
        == Some(meta.id.as_str())
    {
        return SeatClass::Lead;
    }
    let has_bot_profile = meta.teammate.as_deref().is_some_and(|bot_id| {
        crate::browser::active_bot_profile_ref(&sessions.settings.features, bot_id).is_some()
    });
    if meta.browser_epoch.is_some()
        || meta
            .reach
            .is_some_and(|r| matches!(r.web, WebReach::Named(_)))
        || has_bot_profile
    {
        return SeatClass::ProfileBound;
    }
    if meta.reach.is_some_and(|r| r.private) {
        return SeatClass::PrivateBot;
    }
    if meta.parent.is_some() || meta.teammate.is_some() || meta.remote_worker {
        return SeatClass::Worker;
    }
    SeatClass::OwnerSession
}

/// Authoritative seat classification for a seat being started (`Request::Start` / `PlaceStart`).
pub(crate) fn classify_start_seat(
    sessions: &Sessions,
    home: &Path,
    caller: Option<&Caller>,
    start: &StartSession,
) -> SeatClass {
    if crate::home_lock::in_home(home, &start.project) {
        if caller.is_some_and(|c| sessions.locked(&c.id)) {
            return SeatClass::ChiefOfStaff;
        }
        return SeatClass::HomeBot;
    }
    if let Some(c) = caller {
        if let Some(meta) = sessions.entries.get(&c.id).map(|e| &e.meta) {
            let caller_class = classify_session(sessions, home, meta);
            if local_only(caller_class) && caller_class != SeatClass::Lead {
                return caller_class;
            }
        } else if sessions.locked(&c.id) {
            return SeatClass::ChiefOfStaff;
        }
    }
    if let Some(resume_id) = start.resume.as_deref()
        && let Some(prior) = sessions.entries.get(resume_id).map(|e| &e.meta)
    {
        let prior_class = classify_session(sessions, home, prior);
        if local_only(prior_class) {
            return prior_class;
        }
    }
    if caller.is_some() {
        SeatClass::Worker
    } else {
        SeatClass::OwnerSession
    }
}

/// Single core predicate enforcement for a session caller attempting remote forwarding (`Request::Remote`).
/// A Lead runs on This Mac and may dispatch workers remotely; all other local-only callers fail closed.
pub(crate) fn check_caller_may_remote(
    sessions: &Sessions,
    home: &Path,
    caller_id: &str,
) -> Result<(), String> {
    if let Some(meta) = sessions.entries.get(caller_id).map(|e| &e.meta) {
        let class = classify_session(sessions, home, meta);
        if local_only(class) && class != SeatClass::Lead {
            return Err(local_only_refusal(class));
        }
        return Ok(());
    }
    if sessions.locked(caller_id) {
        return Err(local_only_refusal(SeatClass::ChiefOfStaff));
    }
    Ok(())
}

/// Single core predicate enforcement for a start request targeting a remote machine.
pub(crate) fn check_start_may_remote(
    sessions: &Sessions,
    home: &Path,
    caller: Option<&Caller>,
    start: &StartSession,
) -> Result<(), String> {
    let class = classify_start_seat(sessions, home, caller, start);
    if local_only(class) {
        return Err(local_only_refusal(class));
    }
    Ok(())
}

/// Extract inner `StartSession` from `Start` / `StartAnyway` if present.
pub(crate) fn inner_start_session(request: &Request) -> Option<&StartSession> {
    match request {
        Request::Start { session, .. } => Some(session),
        Request::StartAnyway { start } => inner_start_session(start),
        _ => None,
    }
}

/// Attach a `PlacedReply` to a `Reply::Started` response (passthrough for all other replies/errors).
pub(crate) fn attach_placed(reply: Response, placed: PlacedReply) -> Response {
    reply.map(|r| match r {
        Reply::Started { session, .. } => Reply::Started {
            session,
            placed: Some(placed),
        },
        other => other,
    })
}

/// Lightweight metadata extracted under `&Sessions` before off-lock health probes.
struct PeerSnap {
    alias: String,
    reachability: Reachability,
    access: LinkAccess,
    health: Option<health::Snapshot>,
    active: u32,
    starting: u32,
    last_error: Option<String>,
    mapped_folder: Option<PathBuf>,
    needs_health_probe: bool,
}

struct ExtractedFleet {
    local_active: u32,
    local_starting: u32,
    routes: BTreeMap<String, MachineRef>,
    peers: Vec<PeerSnap>,
    paired_aliases: Vec<String>,
}

fn peer_reachability(
    sessions: &Sessions,
    alias: &str,
    has_health: bool,
) -> (Reachability, Option<String>, bool) {
    if sessions.remote.updating_access.contains(alias) {
        return (
            Reachability::UpdatingAccess,
            Some("updating access".into()),
            false,
        );
    }
    match sessions.remote.channels.get(alias) {
        Some(c) if c.state == ChannelState::Up => (Reachability::Online, None, true),
        Some(c) if c.state == ChannelState::VersionMismatch => (
            Reachability::UpdateNeeded,
            c.error.clone().or_else(|| Some("version mismatch".into())),
            false,
        ),
        Some(c) => (Reachability::Offline, c.error.clone(), false),
        None if has_health => (Reachability::Online, None, true),
        None => (Reachability::Offline, None, true),
    }
}

fn extract_fleet_locked(
    sessions: &Sessions,
    home: &Path,
    v2: &MetaFileV2,
    canon_project: &Path,
    raw_project: &Path,
    now: u64,
) -> Result<ExtractedFleet, String> {
    let writable_aliases = sessions.remote_aliases(known(home)?);
    let mut all_aliases: BTreeSet<String> = writable_aliases.iter().cloned().collect();
    for ro in v2.read_only_aliases() {
        all_aliases.insert(ro);
    }
    let mut routes = BTreeMap::new();
    for (id, entry) in &sessions.remote.routes.routes {
        if let Some(m) = sessions.remote.routes.machine_for(id) {
            routes.insert(id.clone(), MachineRef::alias(m));
        } else {
            let _ = entry;
        }
    }
    for id in sessions.entries.keys() {
        routes.entry(id.clone()).or_insert(MachineRef::Local);
    }
    let mut peers = Vec::new();
    for alias in all_aliases {
        let is_ro = v2.is_read_only(&alias);
        let cfg = sessions.machine_config(&alias);
        let access = if is_ro {
            LinkAccess::ReadOnly
        } else {
            LinkAccess::from(cfg.access)
        };
        // Granting store ONLY (`Config.projects`); v2 notes alone NEVER grant a folder!
        let mapped_folder = if is_ro {
            None
        } else {
            cfg.projects
                .iter()
                .find(|(k, _)| {
                    *k == canon_project
                        || *k == raw_project
                        || policy::canonical_local_path(k) == canon_project
                })
                .map(|(_, v)| v.clone())
        };
        let cached_health = sessions.remote.health.get(&alias).cloned();
        let (reachability, last_error, may_probe) =
            peer_reachability(sessions, &alias, cached_health.is_some());
        let stale = cached_health
            .as_ref()
            .is_none_or(|h| now.saturating_sub(h.at_ms) > PEER_HEALTH_STALE_MS);
        let active = sessions.remote_active_workers(&alias).unwrap_or(0);
        let starting = sessions.remote.starting.get(&alias).copied().unwrap_or(0) as u32;
        peers.push(PeerSnap {
            alias,
            reachability,
            access,
            health: cached_health,
            active,
            starting,
            last_error,
            mapped_folder,
            needs_health_probe: may_probe && stale,
        });
    }
    Ok(ExtractedFleet {
        local_active: sessions.local_active_workers(),
        local_starting: sessions.worker_slots.live_count_now(Instant::now()) as u32,
        routes,
        peers,
        paired_aliases: writable_aliases,
    })
}

fn build_project_places(
    canon_project: &Path,
    v2: &MetaFileV2,
    place: &crate::ledger::Place,
    peers: &[PeerSnap],
) -> ProjectPlaces {
    let mut on = BTreeMap::new();
    for p in peers {
        let note = v2.machines.get(&p.alias).and_then(|e| {
            e.folders
                .iter()
                .find(|(k, _)| policy::canonical_local_path(k) == canon_project)
                .map(|(_, n)| n)
        });
        let (state, path) = if p.access == LinkAccess::ReadOnly {
            ("read_only_link".to_string(), None)
        } else if let Some(remote_path) = &p.mapped_folder {
            if note.is_some_and(|n| n.state == "different_repo") {
                ("different_repo".to_string(), Some(remote_path.clone()))
            } else {
                ("ready".to_string(), Some(remote_path.clone()))
            }
        } else if let Some(n) = note {
            // Notes never grant readiness when Config.projects has no mapping.
            let safe_state = if n.state == "ready" {
                "not_found"
            } else {
                n.state.as_str()
            };
            (safe_state.to_string(), n.path.clone())
        } else {
            ("not_found".to_string(), None)
        };
        let source = match note.map(|n| n.source) {
            Some(policy::FolderSource::Auto) => "auto",
            Some(policy::FolderSource::Excluded) => "excluded",
            _ => "owner",
        };
        on.insert(
            p.alias.clone(),
            ProjectFolder {
                path,
                state,
                source: source.into(),
                checked_at_ms: note.map_or(0, |n| n.checked_at_ms),
            },
        );
    }
    ProjectPlaces::from_place(
        canon_project.to_path_buf(),
        place.default_machine.clone(),
        place.runs_on.as_deref(),
        place.needs.clone(),
        on,
        canon_project.is_dir(),
    )
}

fn assemble_fleet<'a>(
    home: &Path,
    mut extracted: ExtractedFleet,
    probe_peers: bool,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
) -> (FleetSnapshot, Vec<PeerSnap>, Vec<String>) {
    let now = now_ms();
    if probe_peers {
        for peer in &mut extracted.peers {
            if !peer.needs_health_probe {
                continue;
            }
            match crate::machines::transport(home, &peer.alias, Request::Health) {
                Ok(Reply::Health { health: snap }) => {
                    peer.reachability = if snap.machine.protocol != PROTOCOL {
                        Reachability::UpdateNeeded
                    } else {
                        Reachability::Online
                    };
                    peer.last_error = None;
                    peer.health = Some(snap.clone());
                    if let Ok(mut s) = lock() {
                        s.remote.health.insert(peer.alias.clone(), snap);
                    }
                }
                Err(e) => {
                    let lower = e.to_ascii_lowercase();
                    if lower.contains("version mismatch")
                        || lower.contains("unknown variant")
                        || lower.contains("older nunchiro")
                    {
                        peer.reachability = Reachability::UpdateNeeded;
                    } else {
                        peer.reachability = Reachability::Offline;
                    }
                    peer.last_error = Some(e);
                }
                _ => {}
            }
        }
    }

    let local_health =
        health::collect_counts(home, extracted.local_active, extracted.local_starting);
    let mut machines = vec![MachineFacts {
        machine: MachineRef::Local,
        reachability: Reachability::Online,
        protocol: Some(PROTOCOL),
        access: LinkAccess::FullAccess,
        health: Some(local_health),
        active: extracted.local_active,
        starting: extracted.local_starting,
        last_error: None,
    }];
    for p in &extracted.peers {
        let proto = p.health.as_ref().map(|h| h.machine.protocol);
        machines.push(MachineFacts {
            machine: MachineRef::alias(p.alias.clone()),
            reachability: p.reachability,
            protocol: proto,
            access: p.access,
            health: p.health.clone(),
            active: p.active,
            starting: p.starting,
            last_error: p.last_error.clone(),
        });
    }
    let fleet = FleetSnapshot {
        now_ms: now,
        expected_protocol: PROTOCOL,
        allow_full_access: policy::allow_full_access_unlocked(home),
        routes: extracted.routes,
        machines,
    };
    (fleet, extracted.peers, extracted.paired_aliases)
}

/// Handle `Request::PlaceExplain` off the registry lock (read-only dry run; starts nothing).
pub(crate) fn dispatch_explain<'a>(
    home: &Path,
    owner: bool,
    token: &str,
    args: place::ExplainArgs,
    lock: impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
) -> Response {
    let (caller_class, continues_class) = {
        let s = lock()?;
        let cc = if !owner {
            let caller = crate::machines::check_place_explain_caller(&s, token)?;
            s.entries
                .get(&caller.id)
                .map(|e| classify_session(&s, home, &e.meta))
        } else {
            None
        };
        let cont = args
            .continues
            .as_deref()
            .and_then(|id| s.entries.get(id))
            .map(|e| classify_session(&s, home, &e.meta));
        (cc, cont)
    };
    let clean_needs = policy::validate_needs(&args.needs)?;
    let canon_project = policy::canonical_local_path(&args.project);
    let v2 = policy::load_v2(home)?;
    let place_cfg = crate::ledger::Ledger::open(home).try_place(&canon_project)?;
    let now = now_ms();
    let extracted = {
        let s = lock()?;
        extract_fleet_locked(&s, home, &v2, &canon_project, &args.project, now)?
    };
    let probe = !extracted.peers.is_empty();
    let (fleet, peers, paired_aliases) = assemble_fleet(home, extracted, probe, &lock);
    let places = build_project_places(&canon_project, &v2, &place_cfg, &peers);
    let target = Target::parse_raw(args.machine.as_deref(), &paired_aliases)?;
    let class = if let Some(explicit) = args.class {
        explicit
    } else if continues_class.is_some_and(local_only) {
        continues_class.unwrap()
    } else if crate::home_lock::in_home(home, &canon_project) {
        SeatClass::HomeBot
    } else if caller_class.is_some_and(|c| local_only(c) && c != SeatClass::Lead) {
        caller_class.unwrap()
    } else {
        SeatClass::Worker
    };
    let ask = Ask {
        class,
        kind: args.kind.unwrap_or(AgentKind::Claude),
        mode: args.mode.unwrap_or(PermissionMode::Manual),
        project: &canon_project,
        target,
        needs: &clean_needs,
        continues: args.continues.as_deref(),
    };
    let outcome = place::place(&ask, &fleet, &v2, &places);
    Ok(Reply::PlaceExplain {
        explain: ExplainResult::from_outcome(outcome),
    })
}

pub(crate) type PlannedStart = (Decision, BTreeMap<String, PathBuf>);

/// Evaluate placement for a real start (`PlaceStart` or default/balanced worker `Start`).
/// Returns `Ok(None)` when the start should skip fleet I/O (1-Mac default local fast path)
/// or `Ok(Some((decision, mapped_folders)))` when full `place()` ran.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_start<'a>(
    home: &Path,
    caller: Option<&Caller>,
    session: &StartSession,
    folder: Option<&PathBuf>,
    explicit_machine: Option<&str>,
    explicit_needs: &[String],
    explicit_local: bool,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
) -> Result<Option<PlannedStart>, String> {
    let clean_needs = policy::validate_needs(explicit_needs)?;
    let canon_project = policy::canonical_local_path(&session.project);
    let class = {
        let s = lock()?;
        classify_start_seat(&s, home, caller, session)
    };
    if local_only(class) {
        if let Some(m) = explicit_machine.map(str::trim).filter(|s| !s.is_empty())
            && !m.eq_ignore_ascii_case("local")
            && !m.eq_ignore_ascii_case("this")
            && !m.eq_ignore_ascii_case("this-mac")
            && !m.eq_ignore_ascii_case("auto")
        {
            return Err(local_only_refusal(class));
        }
        return Ok(Some((
            Decision {
                machine: MachineRef::Local,
                rule: "local_only".into(),
                candidates: Vec::new(),
            },
            BTreeMap::new(),
        )));
    }
    // Explicit local worktree folder lives on This Mac; never drop it to open a blank remote worktree.
    if folder.is_some() && explicit_machine.is_none() && clean_needs.is_empty() {
        return Ok(None);
    }
    let place_cfg = crate::ledger::Ledger::open(home).try_place(&canon_project)?;
    let v2 = policy::load_v2(home)?;
    let needs_full = explicit_machine.is_some()
        || !clean_needs.is_empty()
        || !place_cfg.needs.is_empty()
        || place_cfg.default_machine.is_some()
        || place_cfg.runs_on.as_deref() == Some("any")
        || v2.fleet.runs_on == FleetRunsOn::Any;
    if explicit_local && clean_needs.is_empty() && place_cfg.needs.is_empty() {
        return Ok(Some((
            Decision {
                machine: MachineRef::Local,
                rule: "named".into(),
                candidates: Vec::new(),
            },
            BTreeMap::new(),
        )));
    }
    if !needs_full {
        return Ok(None);
    }
    let now = now_ms();
    let mut extracted = {
        let s = lock()?;
        extract_fleet_locked(&s, home, &v2, &canon_project, &session.project, now)?
    };
    for peer in &mut extracted.peers {
        if peer.access == LinkAccess::ReadOnly {
            peer.needs_health_probe = false;
        }
    }
    let target = if explicit_local {
        Target::Local
    } else {
        Target::parse_raw(explicit_machine, &extracted.paired_aliases)?
    };
    let will_balance = target == Target::Any
        || (target == Target::Unset
            && (place_cfg.runs_on.as_deref() == Some("any")
                || (place_cfg.default_machine.is_none()
                    && place_cfg.runs_on.is_none()
                    && v2.fleet.runs_on == FleetRunsOn::Any)));
    let probe = will_balance
        || matches!(target, Target::Machine { .. })
        || place_cfg.default_machine.is_some();
    let (fleet, peers, _) = assemble_fleet(home, extracted, probe, lock);
    let places = build_project_places(&canon_project, &v2, &place_cfg, &peers);
    let ask = Ask {
        class,
        kind: session.kind,
        mode: crate::machines::admission::mode_from_start(session),
        project: &canon_project,
        target,
        needs: &clean_needs,
        continues: session.resume.as_deref(),
    };
    let decision = place::place(&ask, &fleet, &v2, &places).map_err(|r| r.format_wire())?;
    let mapped = peers
        .into_iter()
        .filter_map(|p| p.mapped_folder.map(|f| (p.alias, f)))
        .collect();
    Ok(Some((decision, mapped)))
}

/// Build the remote `Request::Start` (wrapped in `StartAnyway` if `anyway`), ensuring a launch
/// receipt is always present so lost/ambiguous replies reconcile on the exact same destination.
pub(crate) fn build_remote_start_request(
    session: &StartSession,
    remote_project: PathBuf,
    start_env: &BTreeMap<String, String>,
    receipt: &str,
    anyway: bool,
) -> Request {
    let mut remote_session = session.clone();
    remote_session.project = remote_project;
    let start = Request::Start {
        session: remote_session,
        folder: None,
        env: start_env.clone(),
        receipt: Some(receipt.to_string()),
    };
    if anyway {
        Request::StartAnyway {
            start: Box::new(start),
        }
    } else {
        start
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare_remote_attempt<'a>(
    home: &Path,
    caller: Option<&Caller>,
    req: &crate::machines::admission::StartRequest,
    flags: &crate::machines::admission::StartFlags,
    alias: &str,
    mapped: &BTreeMap<String, PathBuf>,
    receipts: &std::cell::RefCell<BTreeMap<String, String>>,
    check_plugin: bool,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
) -> Result<Request, String> {
    let remote_project = mapped.get(alias).cloned().ok_or_else(|| {
        crate::api::RefusalCode::ProjectNotAllowed.format(&format!(
            "No folder on {alias} for this project. Map it in Settings > Projects > Folders."
        ))
    })?;
    let receipt = receipts
        .borrow_mut()
        .entry(alias.to_string())
        .or_insert_with(|| {
            req.receipt.clone().unwrap_or_else(|| {
                format!(
                    "place-{}",
                    crate::store::new_id().unwrap_or_else(|_| "receipt".into())
                )
            })
        })
        .clone();
    let mut remote_req = build_remote_start_request(
        &req.session,
        remote_project,
        &req.env,
        &receipt,
        flags.anyway,
    );
    if check_plugin && let Some(c) = caller {
        let s = lock()?;
        if s.token_of(c).is_some() {
            return Err("operation not granted to a token on another machine".into());
        }
        drop(s);
        crate::plugins::check_request(
            home,
            crate::plugins::Asker::Agent,
            &c.id,
            &mut remote_req,
            true,
        )?;
    }
    Ok(remote_req)
}

/// Orchestrate `plan_start` + `run_placement_attempts` with per-target receipt reuse and `placed` attachment.
#[allow(clippy::too_many_arguments)]
pub(crate) fn execute_placed_start<'a>(
    home: &Path,
    caller: Option<&Caller>,
    req: &crate::machines::admission::StartRequest,
    flags: &crate::machines::admission::StartFlags,
    lock: impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
    mut run_local: impl FnMut(MutexGuard<'a, Sessions>) -> Response,
    mut run_remote: impl FnMut(&str, Request) -> Response,
) -> Response {
    let planned = plan_start(
        home,
        caller,
        &req.session,
        req.folder.as_ref(),
        req.machine.as_deref(),
        &req.needs,
        flags.explicit_local,
        &lock,
    )?;
    let Some((decision, mapped)) = planned else {
        let sessions = lock()?;
        return attach_placed(
            run_local(sessions),
            PlacedReply::simple(&MachineRef::Local, "default_local", vec![]),
        );
    };
    let receipts: std::cell::RefCell<BTreeMap<String, String>> =
        std::cell::RefCell::new(BTreeMap::new());
    let run_one = |target: &MachineRef,
                   check_plugin: bool,
                   run_local: &mut dyn FnMut(MutexGuard<'a, Sessions>) -> Response,
                   run_remote: &mut dyn FnMut(&str, Request) -> Response|
     -> Response {
        match target {
            MachineRef::Local => run_local(lock()?),
            MachineRef::Alias { alias } => {
                let remote_req = prepare_remote_attempt(
                    home,
                    caller,
                    req,
                    flags,
                    alias,
                    &mapped,
                    &receipts,
                    check_plugin,
                    &lock,
                )?;
                run_remote(alias, remote_req)
            }
        }
    };
    let run_local_cell = std::cell::RefCell::new(&mut run_local);
    let run_remote_cell = std::cell::RefCell::new(&mut run_remote);
    let (reply, placed) = place::run_placement_attempts(
        &decision,
        |t| {
            run_one(
                t,
                true,
                *run_local_cell.borrow_mut(),
                *run_remote_cell.borrow_mut(),
            )
        },
        |t| {
            run_one(
                t,
                false,
                *run_local_cell.borrow_mut(),
                *run_remote_cell.borrow_mut(),
            )
        },
    )?;
    attach_placed(Ok(reply), placed)
}
