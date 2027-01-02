//! Staffing a task: what to start for a seat, the account it runs on, and the steps that seat it.
use super::*;
use crate::sessions::launch_plan;
pub use launch_plan::agent_of_model;
pub(super) use launch_plan::{attach, off_row, rows_for_staffing, take};

#[derive(Clone, Copy)]
pub(crate) enum StaffFor<'a> {
    Keyed(Option<&'a str>, &'a str),
    /// The same for `agent start`, which gives the seat its own name and can make a worktree for it.
    Own(Option<&'a str>, &'a str, &'a OwnSeat),
    Hand {
        replacing: Option<&'a String>,
    },
}

impl StaffFor<'_> {
    /// `agent start --read-only`: a role that writes is no answer to it, whatever the caller's side checked before.
    fn check_read_only(self, role: &crate::roles::Role) -> Result<(), String> {
        match self {
            Self::Own(_, _, own) if own.read_only && role.writes => Err(format!(
                "{} writes files, and --read-only asks for a seat that only reads. Nothing was started.",
                role.name
            )),
            _ => Ok(()),
        }
    }

    /// The folder that the seat works in. `agent start` names it with its `--project`.
    fn folder(self, task: &Task, path: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
        let Self::Own(_, _, own) = self else {
            return folder_of(task, path);
        };
        let Some(asked) = &own.project else {
            return folder_of(task, path);
        };
        let asked = std::fs::canonicalize(asked).map_err(|e| e.to_string())?;
        let named = task.worktrees.iter().find(|tree| asked.starts_with(tree));
        let place = std::fs::canonicalize(&task.place).map_err(|e| e.to_string())?;
        if named.is_none() && !asked.starts_with(place) {
            return Err(format!(
                "task {} belongs to {}: start it with this --project. Nothing was started.",
                task.id,
                task.place.display()
            ));
        }
        folder_of(task, named.cloned().or(path))
    }

    fn new_worktree(self) -> bool {
        matches!(self, Self::Own(_, _, own) if own.worktree)
    }
}

/// Slice i: what to start for a seat of `role` on `task` (`Reply::Staff`); `seat_up` then starts it. The lead's
/// `task staff` and the core's auto-advance (ticket 1081 part B) both ask here, so the level floor of ticket 1055
/// holds for both.
#[allow(clippy::too_many_arguments)]
pub(crate) fn staff_plan(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    role: &str,
    path: Option<PathBuf>,
    asked_level: Option<crate::team::Level>,
    asked_effort: Option<String>,
    asked_account: Option<String>,
    asked_kind: Option<crate::api::AgentKind>,
    purpose: StaffFor<'_>,
) -> crate::api::Response {
    // Every seat for a goal run's work passes the run's gate: none while its direction waits, none after its stop
    // (the user's `task staff` and the core's own Reviewers alike).
    let ledger = Ledger::open(home);
    super::goal::seat_gate(&ledger.try_place(&task.place)?, crate::queue::now_ms())?;
    if task.closed.is_some() {
        return Err(format!("task {} is closed", task.id));
    }
    let (role, pin) = planned_role(home, &ledger.try_place(&task.place)?, role, asked_kind)?;
    purpose.check_read_only(&role)?;
    if let StaffFor::Keyed(_, key) | StaffFor::Own(_, key, _) = purpose
        && let Some(reply) = launch_plan::recover(registry, task, &role, key)?
    {
        return Ok(reply);
    }
    // A seat that writes waits with its task; one that plans may start. The start in a worktree checks it again
    // (`writer_free`), under the registry lock.
    if role.writes {
        let waits = blockers(task, &ledger.list()?);
        if !waits.is_empty() {
            return Err(not_started(task, &waits));
        }
    }
    let folder = purpose.folder(task, path)?;
    if purpose.new_worktree() && folder.is_some() {
        return Err(format!(
            "task {} has a worktree already; start the seat without --worktree",
            task.id
        ));
    }
    seat_gates(
        registry,
        home,
        &ledger,
        task,
        SeatGates {
            role: &role,
            folder: folder.as_deref(),
            purpose,
        },
    )?;
    let (caller, prior, key) = match purpose {
        StaffFor::Keyed(by, key) | StaffFor::Own(by, key, _) => (by, None, key),
        StaffFor::Hand { replacing } => (None, replacing.map(String::as_str), ""),
    };
    let staffed = launch_plan::plan(
        registry,
        home,
        launch_plan::Request {
            role: &role,
            task,
            folder,
            caller,
            prior,
            level: asked_level,
            effort: asked_effort,
            account: asked_account,
            pin,
            protected: false,
            key,
        },
    )?;
    match purpose {
        StaffFor::Own(_, _, own) => launch_plan::own_seat(registry, staffed, own),
        _ => Ok(staffed),
    }
}

pub(super) fn planned_role(
    home: &Path,
    place: &Place,
    name: &str,
    kind: Option<crate::api::AgentKind>,
) -> Result<(crate::roles::Role, bool), String> {
    let kind = kind.or_else(|| place.pins.get(&name.to_lowercase()).copied());
    Ok((staff_role(home, name, kind, None)?, kind.is_some()))
}

pub(super) fn staff_role(
    home: &Path,
    role: &str,
    asked_kind: Option<crate::api::AgentKind>,
    asked_agent: Option<&str>,
) -> Result<crate::roles::Role, String> {
    let mut role = crate::roles::Roles::open(home).get(role).ok_or_else(|| {
        let have = crate::roles::Roles::open(home)
            .list()
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.name)
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "no role named {}; the roles are: {have} (the user adds roles in Settings)",
            role.trim()
        )
    })?;
    if role.coordinates {
        return Err(format!(
            "{} coordinates a place; open it with `nunchiro team open`",
            role.name
        ));
    }
    if !role.skills.is_empty() {
        // Before a process starts: a changed copy is refused here, with the words for the user.
        crate::library::role_skills::head(home, &role.name, &role.skills)?;
    }
    on_agent(&mut role, asked_kind, asked_agent);
    if role.kind == crate::api::AgentKind::Acp && role.agent.is_none() {
        return Err(format!(
            "{} is an ACP role with no agent; pick its agent in Settings",
            role.name
        ));
    }
    Ok(role)
}

/// Puts the agent that the project names for this role into it, as a start does. True: the project names one.
pub(crate) fn project_pin(place: &Place, role: &mut crate::roles::Role) -> bool {
    let kind = place.pins.get(&role.name.to_lowercase()).copied();
    on_agent(role, kind, None);
    kind.is_some()
}

fn on_agent(
    role: &mut crate::roles::Role,
    asked_kind: Option<crate::api::AgentKind>,
    asked_agent: Option<&str>,
) {
    // Another agent for this seat (the core's Reviewer of another family): the role's own model is that of its agent.
    if let Some(kind) = asked_kind.filter(|k| *k != role.kind) {
        role.kind = kind;
        role.agent = if kind == crate::api::AgentKind::Acp {
            asked_agent.map(str::to_string)
        } else {
            None
        };
        role.model = None;
        role.effort = None;
    } else if role.kind == crate::api::AgentKind::Acp
        && let Some(agent) = asked_agent
        && role.agent.as_deref() != Some(agent)
    {
        role.agent = Some(agent.to_string());
        role.model = None;
        role.effort = None;
    }
}

/// Resolves a writing non-coordinator role by name (matching manual `assign_seat` / `task staff`).
pub(crate) fn resolve_writer_role(home: &Path, name: &str) -> Result<crate::roles::Role, String> {
    let target = if name.trim().is_empty() {
        "builder"
    } else {
        name.trim()
    };
    let lower = target.to_lowercase();
    crate::roles::Roles::open(home)
        .list()?
        .into_iter()
        .find(|r| r.name.to_lowercase() == lower && !r.coordinates && r.writes)
        .ok_or_else(|| format!("unknown or non-writing role \"{target}\""))
}

/// A staffed role's launch args. MF-4: a role that does not write also carries `READ_ONLY_ARG`, so every agent kind
/// starts read-only by its launch (Codex has no flag of its own): the core records it, refuses its ACP file writes and,
/// with `orch.seatbelt` on, wraps it in Seatbelt, as `task review` does.
/// The seat gets the lower of the place's setting and `limit` (`writer::staffed_args`).
pub(crate) fn staff_args(
    home: &Path,
    ledger: &Ledger,
    task: &Task,
    role: &crate::roles::Role,
    limit: crate::api::PermissionChoice,
) -> Vec<String> {
    use crate::api::PermissionChoice::{AcceptEdits, Auto};
    let mut place = ledger.place(&task.place);
    if crate::caps::rank(limit) < crate::caps::rank(crate::caps::ceiling(&place.seats)) {
        place.seats = match limit {
            AcceptEdits => "edits",
            Auto => "auto",
            _ => "ask",
        }
        .into();
    }
    if role.kind == crate::api::AgentKind::Acp {
        let mut args: Vec<String> = role.agent.clone().into_iter().collect();
        if !crate::caps::staffed(role.kind, role.writes, &place).write {
            args.push(crate::api::READ_ONLY_ARG.into());
        }
        return args;
    }
    let in_home = crate::home_lock::in_home(home, &task.place);
    let mut args = seat_args(role.kind, role.writes, &place.seats, in_home);
    if role.kind != crate::api::AgentKind::Shell
        && !crate::caps::staffed(role.kind, role.writes, &place).write
    {
        args.push(crate::api::READ_ONLY_ARG.into());
    }
    args
}

/// The account a seat of `agent` starts on in `place` when none is asked: the place's where that agent has one by that
/// label, else (ticket 1126) the owner's default for that agent, else (None) the lead's own.
fn seat_account(
    home: &Path,
    place: &Place,
    agent: Option<crate::accounts::Agent>,
) -> Option<String> {
    place
        .account
        .clone()
        .filter(|label| {
            agent.is_some_and(|a| crate::accounts::folder_by_label(home, a, label).is_ok())
        })
        .or_else(|| crate::accounts::default_label(home, agent?))
}

/// The launch args of a seat the core staffs. A role that does not write starts read-only (`caps::read_only_args`);
/// only so does its seat count as read-only under one writer per task. The project's grant (`seats`), not the role's,
/// sets the permission through `caps::staffed` (K3) and the stored-choice mapping: `edits` lets a Claude seat that
/// writes edit files without asking (commands still ask), `auto` runs it in auto mode, and every other Claude seat is
/// manual, named, so Claude's own default mode never decides. No bypass flag goes in below full access. A Codex seat
/// at `Ask` states nothing here: `agent_permission::internal_codex_mode` names its Ask mode at launch. Outside Home a
/// seat starts with no MCP server of the owner's (`NO_MCP_ARG`); in Home the seat lock decides both (owner decision E1)
/// and only a grant above `Ask` is named.
pub(crate) fn seat_args(
    kind: crate::api::AgentKind,
    writes: bool,
    seats: &str,
    in_home: bool,
) -> Vec<String> {
    use crate::api::{
        AgentKind::{Claude, Codex},
        PermissionChoice::Ask,
    };
    let place = Place {
        seats: seats.into(),
        ..Place::default()
    };
    let caps = crate::caps::staffed(kind, writes, &place);
    let mut args = if caps.write {
        vec![]
    } else {
        crate::caps::read_only_args(kind)
    };
    let named = match kind {
        Claude => !in_home || caps.permission != Ask,
        _ => caps.permission != Ask,
    };
    if named {
        args.extend(crate::caps::permission_args(kind, caps.permission));
    }
    if matches!(kind, Claude | Codex) && !in_home {
        args.push(crate::api::NO_MCP_ARG.into());
    }
    args
}

/// The worktree a seat of `task` starts in: the named one (a worktree of the task), its only one, or none.
pub(super) fn folder_of(task: &Task, path: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    Ok(match (&path, task.worktrees.as_slice()) {
        (Some(path), all) => {
            let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
            if !all.contains(&path) {
                return Err("that folder is no worktree of this task".into());
            }
            Some(path)
        }
        (None, [one]) => Some(one.clone()),
        (None, []) => None,
        (None, _) => {
            return Err("this task uses several worktrees: name one with --path".into());
        }
    })
}

impl Ledger {
    /// The agent `session` started as, on its seats: the core's Reviewer reads the writer's family from it.
    pub fn seat_kind(&self, session: &str, kind: crate::api::AgentKind) -> Result<(), String> {
        self.change(|s| {
            let mut changed = false;
            for seat in s.tasks.iter_mut().flat_map(|t| t.seats.iter_mut()) {
                if seat.session == session && seat.kind != Some(kind) {
                    seat.kind = Some(kind);
                    changed = true;
                }
            }
            Ok(((), changed))
        })
    }
}

/// Selects a cross-family Reviewer for `task` regardless of `Place.reviewer_family` (M2 §2.2
/// `task review` default preference with start pre-flight and smooth same-family fallback).
pub(crate) fn reviewer_kind_prefer_other(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
) -> (crate::api::AgentKind, crate::api::AgentKind, String) {
    use crate::api::AgentKind;
    let place = Ledger::open(home).place(&task.place);
    // The core never starts a seat into an agent's question about a folder (only the owner's click answers it): the
    // other family reviews only where its own config, on the account the seat would start on (`reviewer_config`: the
    // seat's, else the lead's own, else "Your own"), already trusts the seat's folder (the task's worktree, as
    // `folder_of`). Only read.
    let own = task.lead.as_deref().and_then(|lead| {
        let mut sessions = registry.lock().ok()?;
        let seat = sessions.legacy_role_seat(lead)?;
        sessions.session_of(&seat).ok()?.account
    });
    let trusts = |agent: crate::accounts::Agent| {
        let config = reviewer_config(home, &place, agent, own.as_deref());
        let folder = task.worktrees.first().unwrap_or(&task.place);
        crate::folder_trust::trusts(agent, folder, config.as_deref())
    };
    let writers: Vec<&Seat> = task.seats.iter().filter(|s| s.writes).collect();
    let latest = writers.iter().max_by_key(|s| s.at);
    let writer = latest.and_then(|s| {
        s.kind.or_else(|| {
            let mut sessions = registry.lock().ok()?;
            sessions.session_of(&s.session).ok().map(|s| s.kind)
        })
    });
    // "Signed in": the owner's picked account for that agent (registered only once signed in), else its "Your own"
    // row as known now; an unchecked row is checked off this pass and this pick stays in the writer's family.
    let ready = |agent: crate::accounts::Agent| match crate::accounts::default_label(home, agent) {
        Some(_) => crate::accounts::SignedIn::Yes,
        None => crate::accounts::own_state_now(home, agent),
    };
    let writer = writer.unwrap_or(AgentKind::Claude);
    let (kind, mut why) = family_pick(writer, &ready, &trusts);
    if writers.len() > 1
        && let Some(s) = latest
    {
        why.push_str(&format!(
            " (the latest of {} writers, {})",
            writers.len(),
            s.name
        ));
    }
    let same = match writer {
        AgentKind::Codex => AgentKind::Codex,
        _ => AgentKind::Claude,
    };
    (kind, same, why)
}

/// The config folder a Reviewer of `agent` starts on in `place` (`None`: "Your own"), as its start picks the account
/// (`Sessions::launch_as`): the seat's (`seat_account`); with no pick of the owner's at all (an explicit "Your own" is
/// one), the lead's own (`own`) where that agent has an account by that label.
fn reviewer_config(
    home: &Path,
    place: &Place,
    agent: crate::accounts::Agent,
    own: Option<&str>,
) -> Option<PathBuf> {
    seat_account(home, place, Some(agent))
        .or_else(|| {
            let picked = crate::accounts::default_pick(home, agent).is_some();
            own.filter(|_| !picked).map(String::from)
        })
        .and_then(|label| crate::accounts::folder_by_label(home, agent, &label).ok())
        .map(|found| found.0)
}

/// The Reviewer's agent for a task written on `writer`: the first family of Claude and Codex that is not the writer's
/// and is signed in and trusts the seat's folder (`trusts`, asked only of a signed-in family), else the writer's own
/// (an ACP writer's: Claude), with the reason in one line. `Unknown`: its check is still running, which the reason
/// says.
pub(crate) fn family_pick(
    writer: crate::api::AgentKind,
    ready: &dyn Fn(crate::accounts::Agent) -> crate::accounts::SignedIn,
    trusts: &dyn Fn(crate::accounts::Agent) -> bool,
) -> (crate::api::AgentKind, String) {
    use crate::accounts::{Agent, SignedIn, agent_of};
    use crate::api::AgentKind;
    let of = |a: Agent| match a {
        Agent::Claude => AgentKind::Claude,
        Agent::Codex => AgentKind::Codex,
    };
    let name = |a: Agent| match a {
        Agent::Claude => "Claude",
        Agent::Codex => "Codex",
    };
    let mine = agent_of(writer);
    let written = mine.map_or("an ACP agent", name);
    let others: Vec<(Agent, SignedIn)> = [Agent::Claude, Agent::Codex]
        .into_iter()
        .filter(|a| Some(*a) != mine)
        .map(|a| (a, ready(a)))
        .collect();
    let checking = others.iter().any(|(_, s)| *s == SignedIn::Unknown);
    let signed_in = |a: Agent| others.contains(&(a, SignedIn::Yes));
    let trusted = others
        .iter()
        .map(|(a, _)| *a)
        .find(|a| signed_in(*a) && trusts(*a));
    match trusted {
        Some(other) => (
            of(other),
            format!(
                "Other family: written on {written}, reviewed on {}",
                name(other)
            ),
        ),
        None => match mine {
            Some(same) => {
                let other = if same == Agent::Claude {
                    Agent::Codex
                } else {
                    Agent::Claude
                };
                let said = if signed_in(other) {
                    crate::folder_trust::reason(name(other))
                } else if checking {
                    format!("Same family: {}'s sign-in is still being checked", name(other))
                } else {
                    format!("Same family: {} is not signed in", name(other))
                };
                (of(same), said)
            }
            // An ACP writer has no family of its own to stay in: Claude, as before, and the reason says what is known.
            None if signed_in(Agent::Claude) || signed_in(Agent::Codex) => (
                AgentKind::Claude,
                "Claude: written on an ACP agent, and no signed-in family has been trusted in this folder yet".into(),
            ),
            None if checking => (
                AgentKind::Claude,
                "Claude: written on an ACP agent, and the sign-in check of Claude and Codex is still running".into(),
            ),
            None => (
                AgentKind::Claude,
                "Claude: written on an ACP agent, and neither Claude nor Codex is signed in".into(),
            ),
        },
    }
}

struct SeatGates<'a> {
    role: &'a crate::roles::Role,
    folder: Option<&'a Path>,
    purpose: StaffFor<'a>,
}

/// Before anything starts: one writer per task (the user's own `task staff` starts with no lead check, and a seat on a
/// task with no worktree is seated only after it starts, `seat_up`) and the hidden safety limit, for the lead's staffing
/// and the core's alike. A Codex role that does not write is noted as staffed: its seat counts as read-only by the role
/// when it starts with the planned args (`take_staffed`); a Claude one is read-only by its launch.
fn seat_gates(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    task: &Task,
    SeatGates {
        role,
        folder,
        purpose,
    }: SeatGates<'_>,
) -> Result<(), String> {
    let (by, replacing) = match purpose {
        StaffFor::Keyed(by, _) | StaffFor::Own(by, _, _) => (by, None),
        StaffFor::Hand { replacing } => (None, replacing),
    };
    if by.is_some() && task.watch.breaker_open {
        return Err(breaker::open_refusal(&task.id));
    }
    let all = ledger.list()?;
    // K4 (§3.4): compute checkout keys outside both the registry and ledger locks.
    // MF-2: an unreadable checkout refuses a writer (`checkout_unresolved`) but in Home, a plain folder by design.
    // The start checks a worktree that it makes itself: before that, nobody can write there.
    let checkout_check = if role.writes && !purpose.new_worktree() {
        let dir = folder.unwrap_or(&task.place);
        match checkout_key(dir) {
            Ok(k) => Some((k, open_worktree_keys(&all))),
            Err(_) if crate::home_lock::in_home(home, dir) => None,
            Err(e) => return Err(e),
        }
    } else {
        None
    };
    let sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let live = |s: &str| replacing.is_none_or(|old| old != s) && sessions.seat_now(s).live;
    if let Some((candidate, wt_keys)) = &checkout_check {
        let seat_keys = sessions.live_writer_keys(replacing.map_or(&[], std::slice::from_ref));
        check_checkout_conflict(&all, candidate, &live, wt_keys, &seat_keys)?;
    }
    admit(
        &all,
        task,
        &ledger.try_place(&task.place)?,
        role.writes,
        &live,
    )
}

/// Shared final gate for staffing a new seat or giving a task to an existing one.
pub(super) fn admit(
    all: &[Task],
    task: &Task,
    place: &Place,
    writes: bool,
    live: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    if writes {
        one_writer(task, live)?;
        let waits = blockers(task, all);
        if !waits.is_empty() {
            return Err(not_started(task, &waits));
        }
    }
    under_limit(all, &task.place, live, &|_| None)?;
    goal::seat_gate(place, crate::queue::now_ms())
}

/// Ticket 1120: the registered account labels (of `agent`, or of both agents), for a refusal; "none" with no account.
fn labels_of(home: &Path, agent: Option<crate::accounts::Agent>) -> String {
    use crate::accounts::Agent;
    let labels: Vec<String> = [Agent::Claude, Agent::Codex]
        .into_iter()
        .filter(|a| agent.is_none_or(|x| x == *a))
        .flat_map(|a| crate::accounts::labels(home, a))
        .collect();
    if labels.is_empty() {
        "none".into()
    } else {
        labels.join(", ")
    }
}

/// Ticket 1120, `task account`: `own` (or nothing) is the lead's own account; a label must be a registered account's.
pub(super) fn known_account(home: &Path, label: &str) -> Result<Option<String>, String> {
    use crate::accounts::Agent;
    if label.is_empty() || label == "own" {
        return Ok(None);
    }
    if [Agent::Claude, Agent::Codex]
        .into_iter()
        .any(|a| crate::accounts::labels(home, a).iter().any(|l| l == label))
    {
        return Ok(Some(label.to_string()));
    }
    Err(format!(
        "unknown account {label:?}; the accounts are: {} (or own)",
        labels_of(home, None)
    ))
}

/// Ticket 1081 part B: the steps after `staff_plan`'s answer, in one place for the lead's `task staff` (the CLI's
/// `call` sends each step as the caller's own request, so every start check holds) and the core's auto-advance
/// (advance.rs runs them in the core, the prompt through its checked core line): start the seat, seat it on a task
/// with no worktree and give it its level, then the first prompt. The task, the started session, and why its level is
/// not the asked one.
pub fn seat_up(
    staff: crate::api::Reply,
    prompt: Option<String>,
    call: &mut dyn FnMut(crate::api::Request) -> crate::api::Response,
) -> Result<(String, crate::api::Session, Option<String>), String> {
    use crate::api::{Reply, Request};
    let Reply::Staff {
        task,
        folder,
        session,
        level,
        why,
        receipt,
        ..
    } = staff
    else {
        return Err("no seat to start".into());
    };
    // Refused before the start, so no seat runs without its prompt.
    if let Some(text) = prompt.as_deref().filter(|t| t.len() > package::BRIEF_MAX) {
        return Err(package::too_long(text));
    }
    let seated = folder.is_some();
    let receipt = receipt.or_else(|| crate::store::new_id().ok().map(|id| format!("staff-{id}")));
    let Reply::Started { session, .. } = call(Request::Session(crate::api::SessionReq::Start {
        session,
        folder,
        env: Default::default(),
        receipt,
    }))?
    else {
        return Err("the seat did not start".into());
    };
    // A seat on a task with no worktree is seated here; either way the seat's level goes with it.
    if !seated || level.is_some() {
        call(Request::Task {
            operation: "assign".into(),
            id: Some(task.clone()),
            text: String::new(),
            accept: vec![],
            project: None,
            path: None,
            session: Some(session.id.clone()),
            cites: None,
            all: false,
            level,
            who: None,
            due: None,
            effort: None,
            package: None,
            why: None,
            explain: None,
            account: None,
            after: vec![],
            item: None,
        })?;
    }
    if let Some(text) = prompt {
        // Ticket 1095: the core keeps the words as the seat's brief and puts the package in front of them.
        let text = match call(Request::Task {
            operation: "brief".into(),
            id: Some(task.clone()),
            text: text.clone(),
            accept: vec![],
            project: None,
            path: None,
            session: Some(session.id.clone()),
            cites: None,
            all: false,
            level: None,
            who: None,
            due: None,
            effort: None,
            package: None,
            why: None,
            explain: None,
            account: None,
            after: vec![],
            item: None,
        }) {
            Ok(Reply::Text { text }) => text,
            // The seat runs: it gets the words without the package rather than no prompt at all.
            Ok(_) => text,
            Err(e) => {
                eprintln!("task {task}: the package did not go with the first prompt: {e}");
                text
            }
        };
        call(Request::Session(crate::api::SessionReq::AgentPrompt {
            id: session.id.clone(),
            text,
        }))?;
    }
    Ok((task, session, why))
}

#[cfg(test)]
#[path = "staff_tests.rs"]
mod staff_tests;

#[cfg(test)]
mod tests {
    use crate::accounts::Agent;
    use crate::api::AgentKind::{Acp, Claude, Codex};

    /// A Reviewer's trust is read on the account its start picks: with no place account and no pick of the owner's,
    /// the lead's own where that agent has an account by that label; an explicit "Your own" pick stays "Your own".
    #[test]
    fn the_reviewers_trust_is_read_on_the_account_its_start_picks() {
        let home = std::env::temp_dir().join(format!("nunchiro-staff-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        let id = "0".repeat(8) + "-0000-4000-8000-0000000000aa";
        let work = crate::accounts::real_folder(&home, Agent::Claude, &id, true).unwrap();
        std::fs::write(
            home.join("accounts.toml"),
            format!(
                "version = 1\n[[accounts]]\nagent = \"claude\"\nid = \"{id}\"\nlabel = \"work\"\n"
            ),
        )
        .unwrap();
        let place = crate::ledger::Ledger::open(&home).place(&home);
        let config = |agent, own| super::reviewer_config(&home, &place, agent, own);
        assert_eq!(config(Agent::Claude, None), None, "no account: Your own");
        assert_eq!(
            config(Agent::Claude, Some("work")),
            Some(work),
            "the lead's own account"
        );
        assert_eq!(
            config(Agent::Codex, Some("work")),
            None,
            "Codex has no account by that label"
        );
        assert_eq!(config(Agent::Claude, Some("gone")), None);
        let own =
            serde_json::json!({"features": {"accounts.default.claude": crate::accounts::OWN}});
        std::fs::write(home.join("settings.json"), own.to_string()).unwrap();
        assert_eq!(
            config(Agent::Claude, Some("work")),
            None,
            "an explicit Your own pick"
        );
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The Reviewer runs on a signed-in family other than the writer's; with only the writer's family signed in, a
    /// fresh session of that family reviews and the reason says so.
    #[test]
    fn a_reviewer_runs_on_another_family_when_one_is_signed_in() {
        use crate::accounts::SignedIn::{No, Unknown, Yes};
        let yes = |b: bool| if b { Yes } else { No };
        let both = |_: Agent| Yes;
        let claude_only = |a: Agent| yes(a == Agent::Claude);
        let codex_only = |a: Agent| yes(a == Agent::Codex);
        let none = |_: Agent| No;
        let checking = |_: Agent| Unknown;
        // Every signed-in family trusts the folder, unless a case says otherwise.
        let family_pick = |writer, ready: &dyn Fn(Agent) -> crate::accounts::SignedIn| {
            super::family_pick(writer, ready, &|_| true)
        };
        // Signed in but not trusted in the seat's folder: the writer's family, and the reason says so; a family
        // that is not signed in is never asked about the folder.
        assert_eq!(
            super::family_pick(Claude, &both, &|a| a != Agent::Codex),
            (
                Claude,
                "Same family: Codex has not been trusted in this folder yet".into()
            )
        );
        assert_eq!(
            super::family_pick(Codex, &both, &|_| false).0,
            Codex,
            "a Codex writer stays on Codex"
        );
        assert_eq!(
            super::family_pick(Claude, &claude_only, &|_| panic!(
                "not signed in: not asked"
            )),
            (Claude, "Same family: Codex is not signed in".into())
        );
        // An ACP writer: the first signed-in family that trusts the folder; with none, Claude as before.
        assert_eq!(
            super::family_pick(Acp, &both, &|a| a == Agent::Codex).0,
            Codex
        );
        assert_eq!(
            super::family_pick(Acp, &both, &|_| false),
            (
                Claude,
                "Claude: written on an ACP agent, and no signed-in family has been trusted in this folder yet".into()
            )
        );
        assert_eq!(
            family_pick(Claude, &both),
            (
                Codex,
                "Other family: written on Claude, reviewed on Codex".into()
            )
        );
        assert_eq!(family_pick(Codex, &both).0, Claude);
        assert_eq!(family_pick(Acp, &codex_only).0, Codex);
        assert_eq!(
            family_pick(Claude, &claude_only),
            (Claude, "Same family: Codex is not signed in".into())
        );
        assert_eq!(
            family_pick(Codex, &none),
            (Codex, "Same family: Claude is not signed in".into())
        );
        assert_eq!(
            family_pick(Claude, &checking),
            (
                Claude,
                "Same family: Codex's sign-in is still being checked".into()
            ),
            "a check still running: this pick stays in the writer's family"
        );
        assert_eq!(
            family_pick(Acp, &checking).1,
            "Claude: written on an ACP agent, and the sign-in check of Claude and Codex is still running"
        );
        assert_eq!(
            family_pick(Acp, &none),
            (
                Claude,
                "Claude: written on an ACP agent, and neither Claude nor Codex is signed in".into()
            )
        );
    }
}
