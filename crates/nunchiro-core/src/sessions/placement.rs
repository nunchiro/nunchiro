//! L3 placement integration: authoritative `SeatClass` derivation (`local_only(class)`),
//! `FleetSnapshot` + `ProjectPlaces` assembly from `Sessions` + `Config.projects` + `MetaFileV2`,
//! `Request::PlaceExplain` dry-run handler, and start placement + bounded retry orchestration.
//! Free functions only (zero `impl Sessions`, zero `Mutex<Sessions>` text) so R4/R8 ratchets stay flat.
use super::{Sessions, Settings};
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

/// Look up a session record by Nunchiro session ID OR agent conversation UUID across
/// live entries, closing entries, and cached remote rows.
fn find_session_by_id_or_agent<'a>(sessions: &'a Sessions, id: &str) -> Option<&'a Session> {
    if let Some(e) = sessions.entries.get(id) {
        return Some(&e.meta);
    }
    if let Some(e) = sessions
        .entries
        .values()
        .find(|e| e.meta.owns_agent_session_id(id))
    {
        return Some(&e.meta);
    }
    if let Some(c) = sessions.close_hold.closing.as_ref()
        && (c.entry.meta.id == id || c.entry.meta.owns_agent_session_id(id))
    {
        return Some(&c.entry.meta);
    }
    sessions
        .remote
        .cache
        .values()
        .flatten()
        .find(|s| s.id == id || s.owns_agent_session_id(id))
}

/// Authoritative seat classification for an existing session record.
pub(crate) fn classify_session(sessions: &Sessions, home: &Path, meta: &Session) -> SeatClass {
    seat_class(&sessions.settings, home, meta)
}
/// `classify_session` off the registry lock: it resolves the session's folder.
pub(super) fn seat_class(settings: &Settings, home: &Path, meta: &Session) -> SeatClass {
    let bot_reach = if let Some(bot_id) = meta.teammate.as_deref() {
        match crate::team::reach::load(home, bot_id) {
            Ok(r) => r,
            Err(_) => return SeatClass::PrivateBot,
        }
    } else {
        None
    };
    let reach = meta.reach.or(bot_reach);
    if reach.is_some_and(|r| r.hands) {
        return SeatClass::Hands;
    }
    let teammate = if let Some(id) = meta.teammate.as_deref() {
        match crate::team::Team::open(home).list() {
            Ok(list) => list.into_iter().find(|t| t.id == id),
            Err(_) => return SeatClass::HomeBot,
        }
    } else {
        None
    };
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
        crate::browser::active_bot_profile_ref(&settings.features, bot_id).is_some()
    });
    let named_private_profile = reach.is_some_and(
        |r| matches!(r.web, WebReach::Named(k) if k != crate::caps::shared_store_key()),
    );
    if meta.browser_epoch.is_some() || named_private_profile || has_bot_profile {
        return SeatClass::ProfileBound;
    }
    if reach.is_some_and(|r| r.private) {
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
    if start.args.iter().any(|a| a == crate::api::HANDS_ARG) {
        return SeatClass::Hands;
    }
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
    if let Some(parent_id) = super::spawn::side_parent(start)
        && let Some(parent_meta) = find_session_by_id_or_agent(sessions, &parent_id)
    {
        let parent_class = classify_session(sessions, home, parent_meta);
        if local_only(parent_class) {
            return parent_class;
        }
    }
    if let Some(resume_id) = start.resume.as_deref()
        && let Some(prior) = find_session_by_id_or_agent(sessions, resume_id)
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
/// Remote sessions never chain onto this Mac's links; Leads may dispatch workers remotely;
/// all other local-only callers fail closed.
pub(crate) fn check_caller_may_remote(
    sessions: &Sessions,
    home: &Path,
    caller_id: &str,
) -> Result<(), String> {
    if sessions.is_remote_session(caller_id) || super::start::lineage_vaulted(sessions, caller_id) {
        return Err("operation not granted".into());
    }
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

/// Destination-side enforcement for remote-origin starts (`Admit`, `MachineStart`, `Forwarded`,
/// or SSH-relayed start): refuses with `local_only_refusal(SeatClass::Hands)` when the start
/// carries `HANDS_ARG` or resumes a local session that `classify_session` rates as `Hands`.
pub(crate) fn check_remote_destination_start(
    sessions: &Sessions,
    home: &Path,
    start: &StartSession,
) -> Result<(), String> {
    if start.args.iter().any(|a| a == crate::api::HANDS_ARG) {
        return Err(local_only_refusal(SeatClass::Hands));
    }
    if let Some(resume_id) = start.resume.as_deref()
        && let Some(prior) = find_session_by_id_or_agent(sessions, resume_id)
        && classify_session(sessions, home, prior) == SeatClass::Hands
    {
        return Err(local_only_refusal(SeatClass::Hands));
    }
    Ok(())
}

/// Extract inner `StartSession` from `Start` / `StartAnyway` if present.
pub(crate) fn inner_start_session(request: &Request) -> Option<&StartSession> {
    match request {
        Request::Session(crate::api::SessionReq::Start { session, .. }) => Some(session),
        Request::Session(crate::api::SessionReq::StartAnyway { start }) => {
            inner_start_session(start)
        }
        _ => None,
    }
}

/// Attach a `PlacedReply` to a `Reply::Started` response (passthrough for all other replies/errors).
pub(crate) fn attach_placed(reply: Response, placed: PlacedReply) -> Response {
    reply.map(|r| match r {
        Reply::Started { mut session, .. } => {
            if session.placed_by.is_none() {
                session.placed_by = placed.to_placed_by();
            }
            Reply::Started {
                session,
                placed: Some(placed),
            }
        }
        other => other,
    })
}

/// Persists non-default placement provenance onto the local session entry or remote cache so
/// subsequent snapshots and the Session Inspector display `Placed by` accurately.
pub(crate) fn record_placed_by(sessions: &mut Sessions, reply: &mut Reply, placed: &PlacedReply) {
    let Some(placed_by) = placed.to_placed_by() else {
        return;
    };
    let Reply::Started { session, .. } = reply else {
        return;
    };
    session.placed_by = Some(placed_by.clone());
    if session.machine.is_none() {
        if let Some(entry) = sessions.entries.get_mut(&session.id) {
            entry.meta.placed_by = Some(placed_by);
            if let Err(e) = sessions.save() {
                crate::digest::faults::record(
                    &sessions.home,
                    crate::digest::faults::Place::Sessions,
                    format_args!("placed_by metadata not saved yet: {e}"),
                );
            }
        }
    } else {
        let live_ids: BTreeSet<&str> = sessions
            .remote
            .cache
            .values()
            .flatten()
            .chain(
                sessions
                    .remote
                    .unseen_starts
                    .values()
                    .flat_map(|m| m.values()),
            )
            .filter(|row| row.state == crate::api::SessionState::Running)
            .map(|row| row.id.as_str())
            .collect();
        sessions
            .remote
            .placed_by
            .insert(session.id.clone(), placed_by.clone(), &live_ids);
        if let Some(alias) = session.machine.as_deref()
            && let Some(rows) = sessions.remote.cache.get_mut(alias)
            && let Some(row) = rows.iter_mut().find(|r| r.id == session.id)
        {
            row.placed_by = Some(placed_by);
        }
    }
}

/// Lightweight metadata extracted under `&Sessions` before off-lock health probes.
pub(crate) struct PeerSnap {
    pub(crate) alias: String,
    pub(crate) reachability: Reachability,
    pub(crate) access: LinkAccess,
    pub(crate) health: Option<health::Snapshot>,
    pub(crate) active: u32,
    pub(crate) starting: u32,
    pub(crate) last_error: Option<String>,
    pub(crate) mapped_folder: Option<PathBuf>,
    pub(crate) needs_health_probe: bool,
    pub(crate) health_stale: bool,
    pub(crate) blocked_by_transition: bool,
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
) -> (Reachability, Option<String>, bool, bool) {
    if sessions
        .remote
        .updating_access
        .iter()
        .any(|a| a.eq_ignore_ascii_case(alias))
    {
        return (
            Reachability::UpdatingAccess,
            Some("updating access".into()),
            false,
            true,
        );
    }
    if sessions
        .remote
        .forgetting
        .iter()
        .any(|a| a.eq_ignore_ascii_case(alias))
    {
        return (
            Reachability::Offline,
            Some("machine is being forgotten".into()),
            false,
            true,
        );
    }
    match sessions.remote.channels.get(alias) {
        Some(c) if c.state == ChannelState::Up => (Reachability::Online, None, true, false),
        Some(c) if c.state == ChannelState::VersionMismatch => (
            Reachability::UpdateNeeded,
            c.error.clone().or_else(|| Some("version mismatch".into())),
            false,
            true,
        ),
        Some(c) if c.state == ChannelState::Connecting => {
            (Reachability::Offline, c.error.clone(), true, false)
        }
        Some(c) => (Reachability::Offline, c.error.clone(), false, false),
        None if has_health => (Reachability::Online, None, true, false),
        None => (Reachability::Offline, None, true, false),
    }
}

fn collect_routes_locked(sessions: &Sessions) -> BTreeMap<String, MachineRef> {
    let mut routes = BTreeMap::new();
    for id in sessions.remote.routes.routes.keys() {
        if let Some(m) = sessions.remote.routes.machine_for(id) {
            routes.insert(id.clone(), MachineRef::alias(m));
        }
    }
    for (alias, rows) in &sessions.remote.cache {
        for s in rows {
            routes
                .entry(s.id.clone())
                .or_insert_with(|| MachineRef::alias(alias.clone()));
            for conv in s.agent_session_ids() {
                routes
                    .entry(conv.to_string())
                    .or_insert_with(|| MachineRef::alias(alias.clone()));
            }
        }
    }
    for (id, entry) in &sessions.entries {
        routes.entry(id.clone()).or_insert(MachineRef::Local);
        for conv in entry.meta.agent_session_ids() {
            routes.entry(conv.to_string()).or_insert(MachineRef::Local);
        }
    }
    if let Some(c) = sessions.close_hold.closing.as_ref() {
        routes
            .entry(c.entry.meta.id.clone())
            .or_insert(MachineRef::Local);
        for conv in c.entry.meta.agent_session_ids() {
            routes.entry(conv.to_string()).or_insert(MachineRef::Local);
        }
    }
    routes
}

fn extract_fleet_locked(
    sessions: &Sessions,
    home: &Path,
    v2: &MetaFileV2,
    caller: Option<&Caller>,
    canon_project: &Path,
    raw_project: &Path,
    now: u64,
) -> Result<ExtractedFleet, String> {
    let writable_aliases = sessions.remote_aliases(known(home)?);
    let mut all_aliases: BTreeSet<String> = writable_aliases.iter().cloned().collect();
    for ro in v2.read_only_aliases() {
        all_aliases.insert(ro);
    }
    let routes = collect_routes_locked(sessions);
    let caller_canon = caller.map(|c| policy::canonical_local_path(&c.project));
    let caller_may_use_project = caller_canon.as_deref().is_none_or(|cc| cc == canon_project);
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
        // For session callers, gate peer readiness by the exact same project rule as `remote_authorize`.
        let mapped_folder = if is_ro || !caller_may_use_project {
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
        let (reachability, last_error, may_probe, blocked_by_transition) =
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
            health_stale: stale,
            blocked_by_transition,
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

pub(crate) fn build_project_places(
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

fn resolve_probe_plan(
    target: &Target,
    continues: Option<&str>,
    routes: &BTreeMap<String, MachineRef>,
    place_cfg: &crate::ledger::Place,
    v2: &MetaFileV2,
) -> (bool, Option<String>) {
    if let Some(cid) = continues
        && let Some(routed) = routes.get(cid)
    {
        return (false, routed.as_alias().map(str::to_string));
    }
    match target {
        Target::Local => return (false, None),
        Target::Machine { alias } => return (false, Some(alias.clone())),
        Target::Unset | Target::Any => {}
    }
    if let Some(alias) = place_cfg
        .default_machine
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return (false, Some(alias.to_string()));
    }
    match place_cfg.runs_on.as_deref().map(str::trim) {
        Some("this") => return (false, None),
        Some("any") => return (true, None),
        Some(alias) if !alias.is_empty() => return (false, Some(alias.to_string())),
        _ => {}
    }
    let will_balance = *target == Target::Any || v2.fleet.runs_on == FleetRunsOn::Any;
    (will_balance, None)
}

fn apply_probe_policy(peers: &mut [PeerSnap], probe_all: bool, single_target: Option<&str>) {
    for peer in peers {
        if peer.access == LinkAccess::ReadOnly || peer.blocked_by_transition {
            peer.needs_health_probe = false;
            continue;
        }
        if probe_all {
            continue;
        }
        if let Some(target_alias) = single_target {
            // Named/pinned/continues target still probes over SSH even if the persistent channel is
            // Reconnecting/Down, without stalling behind unrelated unreachable peers.
            peer.needs_health_probe = peer.alias == target_alias && peer.health_stale;
        } else {
            peer.needs_health_probe = false;
        }
    }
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
            match crate::machines::transport(
                home,
                &peer.alias,
                Request::Machine(crate::api::MachineReq::Health),
            ) {
                Ok(Reply::Health { health: snap }) => {
                    peer.reachability = if !crate::machines::accepts(snap.machine.protocol) {
                        Reachability::UpdateNeeded
                    } else {
                        Reachability::Online
                    };
                    peer.last_error = None;
                    peer.health = Some(snap.clone());
                    if let Ok(mut s) = lock() {
                        crate::machines::learn_peer(&s, &peer.alias, &snap.machine.id);
                        s.remote.health.insert(peer.alias.clone(), snap);
                    }
                }
                Err(e) => {
                    peer.reachability = reachability_for_probe_error(&e);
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
    let clean_needs = policy::validate_needs(&args.needs)?;
    let canon_project = policy::canonical_local_path(&args.project);
    let (caller, caller_class, continues_class, resolved_continues) = {
        let s = lock()?;
        let (caller, cc) = if !owner {
            let caller = crate::machines::check_place_explain_caller(&s, token)?;
            check_caller_may_remote(&s, home, &caller.id)?;
            if policy::canonical_local_path(&caller.project) != canon_project {
                return Err("operation not granted".into());
            }
            let cc = s
                .entries
                .get(&caller.id)
                .map(|e| classify_session(&s, home, &e.meta));
            (Some(caller), cc)
        } else {
            (None, None)
        };
        let cont_meta = args
            .continues
            .as_deref()
            .and_then(|id| find_session_by_id_or_agent(&s, id));
        let cont_class = cont_meta.map(|m| classify_session(&s, home, m));
        let cont_id = cont_meta
            .map(|m| m.id.clone())
            .or_else(|| args.continues.clone());
        (caller, cc, cont_class, cont_id)
    };
    let v2 = policy::load_v2(home)?;
    let place_cfg = crate::ledger::Ledger::open(home).try_place(&canon_project)?;
    let now = now_ms();
    let mut extracted = {
        let s = lock()?;
        extract_fleet_locked(
            &s,
            home,
            &v2,
            caller.as_ref(),
            &canon_project,
            &args.project,
            now,
        )?
    };
    let target = Target::parse_raw(args.machine.as_deref(), &extracted.paired_aliases)?;
    if !owner {
        // Non-owner explain uses cached health only and never leaks raw SSH stderr.
        for peer in &mut extracted.peers {
            peer.needs_health_probe = false;
            peer.last_error = None;
        }
    } else {
        let (probe_all, single_target) = resolve_probe_plan(
            &target,
            resolved_continues.as_deref(),
            &extracted.routes,
            &place_cfg,
            &v2,
        );
        apply_probe_policy(&mut extracted.peers, probe_all, single_target.as_deref());
    }
    let probe = owner && extracted.peers.iter().any(|p| p.needs_health_probe);
    let (fleet, peers, _) = assemble_fleet(home, extracted, probe, &lock);
    let places = build_project_places(&canon_project, &v2, &place_cfg, &peers);
    let inferred_class = if continues_class.is_some_and(local_only) {
        continues_class.unwrap()
    } else if crate::home_lock::in_home(home, &canon_project) {
        SeatClass::HomeBot
    } else if caller_class.is_some_and(|c| local_only(c) && c != SeatClass::Lead) {
        caller_class.unwrap()
    } else {
        SeatClass::Worker
    };
    let class = match args.class {
        Some(explicit) if owner || !local_only(inferred_class) || local_only(explicit) => explicit,
        _ => inferred_class,
    };
    let ask = Ask {
        class,
        kind: args.kind.unwrap_or(AgentKind::Claude),
        mode: args.mode.unwrap_or(PermissionMode::Manual),
        project: &canon_project,
        target,
        needs: &clean_needs,
        continues: resolved_continues.as_deref(),
    };
    let outcome = place::place(&ask, &fleet, &v2, &places);
    Ok(Reply::PlaceExplain {
        explain: ExplainResult::from_outcome(outcome),
    })
}

pub(crate) type PlannedStart = (Decision, BTreeMap<String, PathBuf>);

struct CallerPlanInfo {
    class: SeatClass,
    caller_is_remote: bool,
    caller_is_token: bool,
    resolved_continues: Option<String>,
}

fn check_plan_local_guards(
    info: &CallerPlanInfo,
    explicit_machine: Option<&str>,
) -> Result<Option<PlannedStart>, String> {
    let trimmed = explicit_machine.map(str::trim).filter(|s| !s.is_empty());
    if info.caller_is_remote {
        if trimmed.is_some_and(|m| !place::is_local_word(m)) {
            return Err("operation not granted".into());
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
    if info.caller_is_token {
        if trimmed.is_some_and(|m| !place::is_local_word(m)) {
            return Err("operation not granted to a token on another machine".into());
        }
        return Ok(Some((
            Decision {
                machine: MachineRef::Local,
                rule: "default_local".into(),
                candidates: Vec::new(),
            },
            BTreeMap::new(),
        )));
    }
    if local_only(info.class) {
        if let Some(m) = trimmed
            && !place::is_local_word(m)
            && !m.eq_ignore_ascii_case("auto")
        {
            return Err(local_only_refusal(info.class));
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
    Ok(None)
}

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
    let info = {
        let s = lock()?;
        let class = classify_start_seat(&s, home, caller, session);
        let caller_is_remote = caller.is_some_and(|c| s.is_remote_session(&c.id));
        let caller_is_token = caller.is_some_and(|c| s.token_of(c).is_some());
        let resolved_continues = session.resume.as_deref().map(|r| {
            find_session_by_id_or_agent(&s, r)
                .map(|m| m.id.clone())
                .unwrap_or_else(|| r.to_string())
        });
        CallerPlanInfo {
            class,
            caller_is_remote,
            caller_is_token,
            resolved_continues,
        }
    };
    if let Some(early) = check_plan_local_guards(&info, explicit_machine)? {
        return Ok(Some(early));
    }
    let place_cfg = crate::ledger::Ledger::open(home).try_place(&canon_project)?;
    let v2 = policy::load_v2(home)?;
    // Explicit local worktree folder lives on This Mac; never drop it to open a blank remote worktree.
    if folder.is_some()
        && explicit_machine.is_none()
        && clean_needs.is_empty()
        && place_cfg.needs.is_empty()
    {
        return Ok(None);
    }
    let needs_full = explicit_machine.is_some()
        || !clean_needs.is_empty()
        || !place_cfg.needs.is_empty()
        || place_cfg.default_machine.is_some()
        || place_cfg.runs_on.is_some()
        || session.resume.is_some()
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
        extract_fleet_locked(&s, home, &v2, caller, &canon_project, &session.project, now)?
    };
    let mut target = if explicit_local {
        Target::Local
    } else {
        Target::parse_raw(explicit_machine, &extracted.paired_aliases)?
    };
    if folder.is_some() {
        if matches!(target, Target::Machine { .. }) {
            return Err("folder cannot be combined with a remote machine".into());
        }
        target = Target::Local;
    }
    let (probe_all, single_target) = resolve_probe_plan(
        &target,
        info.resolved_continues.as_deref(),
        &extracted.routes,
        &place_cfg,
        &v2,
    );
    apply_probe_policy(&mut extracted.peers, probe_all, single_target.as_deref());
    let probe = extracted.peers.iter().any(|p| p.needs_health_probe);
    let (fleet, peers, _) = assemble_fleet(home, extracted, probe, lock);
    let places = build_project_places(&canon_project, &v2, &place_cfg, &peers);
    let ask = Ask {
        class: info.class,
        kind: session.kind,
        mode: crate::machines::admission::mode_from_start(session),
        project: &canon_project,
        target,
        needs: &clean_needs,
        continues: info.resolved_continues.as_deref(),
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
    let start = Request::Session(crate::api::SessionReq::Start {
        session: remote_session,
        folder: None,
        env: start_env.clone(),
        receipt: Some(receipt.to_string()),
    });
    if anyway {
        Request::Session(crate::api::SessionReq::StartAnyway {
            start: Box::new(start),
        })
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
    prepared: &std::cell::RefCell<BTreeMap<String, Request>>,
    lock: &impl Fn() -> Result<MutexGuard<'a, Sessions>, String>,
) -> Result<Request, String> {
    if let Some(cached) = prepared.borrow().get(alias) {
        return Ok(cached.clone());
    }
    if req.session.permission_mode.is_some() {
        let s = lock()?;
        crate::machines::check_remote_start_permission_mode(&s, alias)?;
    }
    let remote_project = mapped.get(alias).cloned().ok_or_else(|| {
        crate::api::RefusalCode::ProjectNotAllowed.format(&format!(
            "No folder on {alias} for this project. Map it in Settings > Projects > Folders."
        ))
    })?;
    let receipt = req.receipt.clone().unwrap_or_else(|| {
        format!(
            "place-{}",
            crate::store::new_id().unwrap_or_else(|_| "receipt".into())
        )
    });
    let mut remote_req = build_remote_start_request(
        &req.session,
        remote_project,
        &req.env,
        &receipt,
        flags.anyway,
    );
    if let Some(c) = caller {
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
    prepared
        .borrow_mut()
        .insert(alias.to_string(), remote_req.clone());
    Ok(remote_req)
}

/// Orchestrate `plan_start` + `run_placement_attempts` with per-target prepared request reuse and `placed` attachment.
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
    let prepared: std::cell::RefCell<BTreeMap<String, Request>> =
        std::cell::RefCell::new(BTreeMap::new());
    let run_one = |target: &MachineRef,
                   run_local: &mut dyn FnMut(MutexGuard<'a, Sessions>) -> Response,
                   run_remote: &mut dyn FnMut(&str, Request) -> Response|
     -> Response {
        match target {
            MachineRef::Local => run_local(lock()?),
            MachineRef::Alias { alias } => {
                let remote_req = prepare_remote_attempt(
                    home, caller, req, flags, alias, &mapped, &prepared, &lock,
                )?;
                run_remote(alias, remote_req)
            }
        }
    };
    let run_local_cell = std::cell::RefCell::new(&mut run_local);
    let run_remote_cell = std::cell::RefCell::new(&mut run_remote);
    let (mut reply, placed) = place::run_placement_attempts(
        &decision,
        |t| {
            run_one(
                t,
                *run_local_cell.borrow_mut(),
                *run_remote_cell.borrow_mut(),
            )
        },
        |t| {
            run_one(
                t,
                *run_local_cell.borrow_mut(),
                *run_remote_cell.borrow_mut(),
            )
        },
    )?;
    if let Ok(mut s) = lock() {
        record_placed_by(&mut s, &mut reply, &placed);
    }
    attach_placed(Ok(reply), placed)
}

fn reachability_for_probe_error(err: &str) -> Reachability {
    if nunchiro_wire::is_unsupported_version_error(err) {
        Reachability::UpdateNeeded
    } else {
        Reachability::Offline
    }
}

#[cfg(test)]
mod probe_error_tests {
    use super::*;

    #[test]
    fn reachability_for_probe_error_keeps_malformed_request_offline() {
        assert_eq!(
            reachability_for_probe_error("malformed request"),
            Reachability::Offline
        );
        assert_eq!(
            reachability_for_probe_error("connection refused"),
            Reachability::Offline
        );
        assert_eq!(
            reachability_for_probe_error("version mismatch"),
            Reachability::UpdateNeeded
        );
        assert_eq!(
            reachability_for_probe_error("unknown variant `health`"),
            Reachability::UpdateNeeded
        );
        assert_eq!(
            reachability_for_probe_error("studio runs an older Nunchiro"),
            Reachability::UpdateNeeded
        );
        assert_eq!(
            reachability_for_probe_error("unsupported_version: peer outdated"),
            Reachability::UpdateNeeded
        );
    }
}
