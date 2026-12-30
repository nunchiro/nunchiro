//! Read-only projections of the ledger: task views, project digest rows, and live seat state.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What the registry knows about a seat's session at this moment.
#[derive(Debug, Clone, Default)]
pub struct SeatNow {
    pub live: bool,
    /// `working`, `waiting`, `asks_lead`, `question`, `permission`, `exited`, `failed`, `lost`
    pub state: &'static str,
}

/// The state word. `asks` are the seats' open asks, each as (the asking session, its line). `revision` is the task's
/// revision now (`revision_of`), read outside every lock.
pub fn view(
    mut task: Task,
    seats: &dyn Fn(&str) -> SeatNow,
    asks: Vec<(String, String)>,
    revision: &str,
) -> View {
    if let Some(ask) = &mut task.ask {
        ask.conversation = None; // for the core only
    }
    // Look 1117 v14 N14-S3-3: an ask waits only while its seat's agent lives. One that quit in its shell (`agent_ended`,
    // the session still running) gets no `lost` event (room_lost reads the session state), so its ask stays open.
    let asks: Vec<_> = asks
        .into_iter()
        .filter(|(from, _)| seats(from).live)
        .collect();
    // Look v10 Home S2-3: a seat that waits for its open ask inside its turn (`agent ask --wait`, or a loop on
    // `agent check`) runs a command, but it waits for the answer: it is not working.
    let asking = |s: &Seat| asks.iter().any(|(from, _)| *from == s.session);
    let now: Vec<(&Seat, SeatNow)> = task.seats.iter().map(|s| (s, seats(&s.session))).collect();
    let waiting: Vec<String> = task
        .seats
        .iter()
        .filter(|s| asking(s))
        .map(|s| s.session.clone())
        .collect();
    let live: Vec<String> = now
        .iter()
        .filter(|(_, n)| n.live)
        .map(|(s, _)| s.session.clone())
        .collect();
    // A closed task's files are not read: its review is history, never "changed after the review".
    let stale = task.closed.is_none()
        && task
            .review
            .as_ref()
            .is_some_and(|r| r.revision != revision || !round::valid(&task, r));
    let needs = now
        .iter()
        .any(|(_, n)| n.live && matches!(n.state, "question" | "permission"));
    let reviewing = now
        .iter()
        .any(|(s, n)| n.live && !s.writes && n.state == "working" && !asking(s));
    let working = now
        .iter()
        .any(|(s, n)| n.live && s.writes && n.state == "working" && !asking(s));
    let state = match (&task.closed, &task.review) {
        (Some(c), _) => c.how.as_str(),
        _ if needs => "needs",
        _ if reviewing => "review",
        _ if working => "working",
        // Look v9 B N2-S2-1: a seat whose ask in the room is open waits for that answer (its lead's, by design), not idle.
        _ if !asks.is_empty() => "asked",
        // Changed after the review: the approval (or the asked change) no longer speaks for these files.
        (_, Some(_)) if stale => "review",
        // The user said yes to merging exactly these files.
        (_, Some(r)) if r.pass && task.merge.as_ref().is_some_and(|m| m.revision == revision) => {
            "merge"
        }
        (_, Some(r)) if r.pass => "approved",
        (_, Some(_)) => "changes",
        _ => "idle",
    }
    .to_string();
    View {
        task,
        state,
        stale,
        live,
        asks: asks.into_iter().map(|(_, line)| line).collect(),
        asking: waiting,
        floor: None,
        off_row: None,
        seen: Default::default(),
        waits: None,
        package: None,
        stop_point: None,
        accounts: Default::default(),
        blockers: vec![],
        waiters: 0,
        stuck: None,
        early: None,
        status: None,
        why: None,
        next_actor: None,
        waits_for: None,
        workers: vec![],
        open_work: None,
        close_warning: None,
    }
}

/// Home view change 1 (11-17): one registered project as the Home view's Projects part shows it. Every number is the
/// core's, from the ledger, the decision queue and the sessions; no agent writes one.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct DigestRow {
    pub project: PathBuf,
    /// The project's lead (a coordinator session or teammate id); none: the row is never counted for that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    /// Look 11-17 v5 item 4: "failed" when the lead's seat session failed and none of its sessions runs; look 11-17 v9
    /// (Home S2-3): "missing" when the project's folder is gone; absent else. Either needs the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_state: Option<String>,
    pub open: usize,
    /// Pending decisions only: its sessions' asks and the owner cards about it, as Decisions and the tree count them.
    pub needs: usize,
    /// The oldest of those, which "Answer" opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest: Option<String>,
    pub working: usize,
    /// The newest change: when (ms) and one line (a task's title or a session's name).
    pub at: u64,
    pub line: String,
    /// Since the window was last there (`since`, ms): tasks merged and decisions that came.
    pub merged: usize,
    pub decisions: usize,
}

/// Ticket 993 rule 6: a schedule whose last run failed, for the digest: which schedule (its id, and `line`, the
/// sentence its card would say) and why. It stays until the schedule runs again, is edited or is removed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct FailedRun {
    pub schedule: String,
    pub line: String,
    pub reason: String,
    /// When that run was (ms).
    pub at: u64,
    /// The session it started, when it got that far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A session counts as working for the digest as the tree reads it: its agent runs a turn and nothing waits for the
/// user (look 1117 v3 N2: a real Claude at a permission card still reported its turn as running).
pub(crate) fn working_now(live: bool, attention: &crate::queue::Attention, asks: usize) -> bool {
    live && attention.working && !attention.waiting && asks == 0
}

/// Who leads `place`: the session that the ledger names for it (`named`), else its lead bot.
pub(crate) fn lead_key(home: &Path, place: &Path, named: Option<String>) -> Option<String> {
    named.or_else(|| {
        let team = crate::team::Team::open(home);
        team.lead_of(team.place(place).as_deref()).map(|t| t.id)
    })
}

pub(crate) fn live_project_leader(
    sessions: &crate::sessions::Sessions,
    team: &crate::team::Team,
    project: &Path,
) -> Option<String> {
    let coordinator = Ledger::open(sessions.home())
        .coordinator(project)
        .filter(|id| sessions.seat_now(id).live);
    project_leader(team, project, coordinator)
}

fn project_leader(
    team: &crate::team::Team,
    project: &Path,
    coordinator: Option<String>,
) -> Option<String> {
    coordinator.or_else(|| team.lead_of(Some(project)).map(|lead| lead.id))
}

/// Every registered project's row, needs-you first, then working, then quiet, each newest first. The Home folder is
/// no project.
pub(crate) fn digest(
    tasks: &[Task],
    roots: Vec<PathBuf>,
    mut facts: std::collections::BTreeMap<PathBuf, crate::sessions::DigestFacts>,
    team: &crate::team::Team,
    since: u64,
) -> Vec<DigestRow> {
    let home = team.home();
    let mut rows: Vec<DigestRow> = roots
        .into_iter()
        // Look 11-17 v9 (Home S2-3): a project whose folder was removed while it has a lead stays, as needing the user.
        .filter(|p| *p != home)
        .filter_map(|project| {
            let mut f = facts.remove(&project).unwrap_or_default();
            let lead = project_leader(team, &project, f.coordinator.take());
            (project.is_dir() || lead.is_some()).then_some((project, f, lead))
        })
        .map(|(project, f, lead)| {
            let mine: Vec<&Task> = tasks.iter().filter(|t| t.place == project).collect();
            let open = mine.iter().filter(|t| t.closed.is_none()).count();
            let newest = mine.iter().max_by_key(|t| t.updated);
            let (at, line) = match newest {
                Some(t) if t.updated >= f.last.0 => (t.updated, t.title.clone()),
                _ => f.last.clone(),
            };
            let oldest = f.pending.iter().min_by_key(|p| p.1).map(|p| p.0.clone());
            let lead_state = if !project.is_dir() {
                Some("missing".to_string())
            } else {
                lead.as_ref()
                    .filter(|l| f.seats_failed.contains(*l) && !f.seats_live.contains(*l))
                    .map(|_| "failed".to_string())
            };
            DigestRow {
                lead,
                lead_state,
                open,
                needs: f.pending.len(),
                oldest,
                working: f.working,
                at,
                line,
                merged: mine
                    .iter()
                    .filter(|t| {
                        t.closed
                            .as_ref()
                            .is_some_and(|c| c.how == "merged" && since > 0 && c.at >= since)
                    })
                    .count(),
                decisions: f
                    .pending
                    .iter()
                    .filter(|p| since > 0 && p.1 >= since)
                    .count(),
                project,
            }
        })
        .collect();
    let rank = |r: &DigestRow| {
        if r.needs > 0 || r.lead_state.is_some() {
            0
        } else if r.working > 0 {
            1
        } else {
            2
        }
    };
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b.at.cmp(&a.at)));
    rows
}

/// Each task with its state word now. `open_work`: look for it too (git in every worktree); a list, which a window reads
/// again every few seconds, does not, and the field stays absent.
pub(crate) fn views(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    tasks: Vec<Task>,
    open_work: bool,
) -> Result<Vec<View>, String> {
    // An open task's recorded done signal, newer than its last review.
    let reported: Vec<bool> = tasks
        .iter()
        .map(|t| {
            let since = t.review.as_ref().map_or(0, |r| r.at);
            t.closed.is_none()
                && t.signal
                    .as_ref()
                    .is_some_and(|s| s.outcome == SignalOutcome::Done && s.at > since)
        })
        .collect();
    // Git and the rooms' logs first, with no lock held; a closed task's files are not read. A revision that cannot
    // be read equals no stored one, so its review reads as not holding.
    let revisions: Vec<String> = tasks
        .iter()
        .map(|t| match (&t.closed, &t.review) {
            (None, Some(_)) => round::current(t).unwrap_or_else(|| "unreadable".into()),
            _ => String::new(),
        })
        .collect();
    // Each room's open asks.
    let mut rooms: std::collections::BTreeMap<PathBuf, Vec<crate::room::Message>> =
        Default::default();
    for t in tasks
        .iter()
        .filter(|t| t.closed.is_none() && !t.seats.is_empty())
    {
        if !rooms.contains_key(&t.place) {
            let open = crate::room::Log::open(home, &t.place)
                .scan(|all| {
                    let open = crate::sessions::open_asks(all, |_| true);
                    open.into_iter().cloned().collect()
                })
                .unwrap_or_default();
            rooms.insert(t.place.clone(), open);
        }
    }
    // Under the lock: only what each seat does now, and names.
    let (now, names, levels, seen, accounts, lines) = read_seat_maps(registry, &tasks, &rooms)?;
    let roles = crate::roles::Roles::open(home).list().unwrap_or_default();
    // Every task, for what each waits for and what waits for it.
    let all = Ledger::open(home).list().unwrap_or_default();
    let name = |id: &str| match names.get(id) {
        Some(label) if !label.is_empty() => label.clone(),
        _ if id == crate::room::PERSON => "the user".to_string(),
        _ => id.chars().take(6).collect(),
    };
    let out: Vec<View> = tasks
        .into_iter()
        .zip(revisions)
        .zip(reported)
        .map(|((task, revision), reported)| {
            let asks = rooms
                .get(&task.place)
                .map(|open| {
                    open.iter()
                        .filter(|m| task.seats.iter().any(|s| s.session == m.from))
                        .map(|m| {
                            let words = m.body.split_whitespace().collect::<Vec<_>>().join(" ");
                            let cut: String = words.chars().take(200).collect();
                            (
                                m.from.clone(),
                                format!("{} → {}: {cut}", name(&m.from), name(&m.to)),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            // Ticket 1055 rule 2: the floor could not apply to a reviewing seat whose role names its own model.
            let built = task
                .seats
                .iter()
                .any(|s| s.writes && levels.contains_key(&s.session));
            let floor = task
                .seats
                .iter()
                .filter(|s| built && !s.writes && !levels.contains_key(&s.session))
                .find(|s| {
                    roles
                        .iter()
                        .any(|r| r.name.to_lowercase() == s.role && r.model.is_some())
                })
                .map(|s| {
                    format!(
                        "{} runs its role's own model, so it did not open at its builder's level",
                        s.name
                    )
                });
            let seen = task
                .seats
                .iter()
                .filter_map(|s| {
                    Some((
                        s.session.clone(),
                        *seen.get(&s.session).filter(|t| **t > 0)?,
                    ))
                })
                .collect();
            let v = view(
                task,
                &|s| now.get(s).cloned().unwrap_or_default(),
                asks,
                &revision,
            );
            let waits = match v.state.as_str() {
                "approved" => Some("merge".to_string()),
                "idle" | "asked" | "changes" | "review"
                    if reported && (v.state != "review" || v.stale) && !working(&v, &now) =>
                {
                    Some("review".to_string())
                }
                _ => None,
            };
            let accounts = task_accounts(&v.task, &accounts);
            let blockers = blockers(&v.task, &all);
            let stuck = blockers.iter().find(|b| b.dropped).map(|b| {
                format!(
                    "\"{}\" was dropped, so this cannot start. Stop waiting for it, or drop this too?",
                    b.title
                )
            });
            let early = blockers
                .iter()
                .find(|b| !b.dropped)
                .filter(|_| v.task.closed.is_none() && v.task.seats.iter().any(|s| s.writes))
                .map(|b| format!("started before \"{}\" landed", b.title));
            // It asks the user, unless a seat that writes is at work on it (the board tells the truth).
            let state = match &stuck {
                Some(_) if v.task.closed.is_none() && v.state != "working" => "needs".to_string(),
                _ => v.state.clone(),
            };
            View {
                floor,
                seen,
                waits,
                accounts,
                waiters: waiters(&v.task, &all),
                blockers,
                stuck,
                early,
                state,
                ..v
            }
        })
        .collect();
    Ok(finish_views(home, out, &all, (&now, lines), open_work))
}

fn finish_views(
    home: &Path,
    mut out: Vec<View>,
    all: &[Task],
    (now, mut off_row): (&BTreeMap<String, SeatNow>, BTreeMap<String, String>),
    open_work: bool,
) -> Vec<View> {
    enrich_views(&mut out, now);
    for v in &mut out {
        v.off_row = off_row.remove(&v.task.id);
    }
    lessons::show(home, &mut out);
    if open_work {
        populate_open_work(&mut out, all);
    }
    out
}

/// Populates `View.open_work` off-lock for open items so `task show <id> --json` exposes blockers (§3.5, §3.7).
fn populate_open_work(out: &mut [View], all: &[Task]) {
    for v in out.iter_mut() {
        if v.task.closed.is_some() {
            v.open_work = Some(vec![]);
            continue;
        }
        let open_children: Vec<String> = all
            .iter()
            .filter(|other| {
                other.closed.is_none() && other.parent.as_deref() == Some(v.task.id.as_str())
            })
            .map(|other| other.id.clone())
            .collect();
        let unmerged = super::close::compute_unmerged(&v.task);
        let facts = super::close::Facts {
            workers: v.workers.clone(),
            open_children,
            pr_states: Default::default(),
            unmerged,
            ignore_unmerged: false,
        };
        v.open_work = Some(super::close::open_work(&v.task, &facts));
    }
}

/// Ticket 1120: the accounts of this task's seats only.
fn task_accounts(
    task: &Task,
    all: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    task.seats
        .iter()
        .filter_map(|s| Some((s.session.clone(), all.get(&s.session)?.clone())))
        .collect()
}

/// Ticket 1081: a live seat of the task runs a turn (a Builder at work, or a Reviewer reading).
fn working(v: &View, now: &std::collections::BTreeMap<String, SeatNow>) -> bool {
    v.task.seats.iter().any(|s| {
        now.get(&s.session)
            .is_some_and(|n| n.live && n.state == "working")
    })
}

#[allow(clippy::type_complexity)]
fn read_seat_maps(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    tasks: &[Task],
    rooms: &std::collections::BTreeMap<PathBuf, Vec<crate::room::Message>>,
) -> Result<
    (
        std::collections::BTreeMap<String, SeatNow>,
        std::collections::BTreeMap<String, String>,
        std::collections::BTreeMap<String, crate::team::Level>,
        std::collections::BTreeMap<String, u64>,
        std::collections::BTreeMap<String, String>,
        BTreeMap<String, String>,
    ),
    String,
> {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let levels = tasks
        .iter()
        .flat_map(|t| &t.seats)
        .filter_map(|s| {
            Some((
                s.session.clone(),
                sessions.session_of(&s.session).ok()?.level?,
            ))
        })
        .collect();
    let now = tasks
        .iter()
        .flat_map(|t| &t.seats)
        .map(|s| (s.session.clone(), sessions.seat_now(&s.session)))
        .collect();
    let names = rooms
        .values()
        .flatten()
        .flat_map(|m| [m.from.clone(), m.to.clone()])
        .filter_map(|id| sessions.label_of(&id).map(|l| (id, l)))
        .collect();
    let seen = tasks
        .iter()
        .flat_map(|t| &t.seats)
        .map(|s| (s.session.clone(), sessions.seat_facts(&s.session).last))
        .collect();
    let accounts = tasks
        .iter()
        .flat_map(|t| &t.seats)
        .filter_map(|s| {
            Some((
                s.session.clone(),
                sessions.session_of(&s.session).ok()?.account?,
            ))
        })
        .collect();
    let off_row = |t: &Task| Some((t.id.clone(), staff::off_row(&sessions, t)?));
    let lines = tasks.iter().filter_map(off_row).collect();
    Ok((now, names, levels, seen, accounts, lines))
}
