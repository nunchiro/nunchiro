//! Explicit release/unrelease and atomic `task next` claim with positive landing proof and monotonic per-session state.
use super::{
    BriefBy, CheckoutKey, CustodyHolder, Ledger, Packages, Place, Ready, Seat, Stored, TakeState,
    Task, blockers, breaker, check_checkout_conflict, checkout_key, close, one_writer,
    open_worktree_keys, package, road, staff, task_by_id, writers,
};
use crate::api::{AgentKind, Reply};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Session/registry facts passed into the ledger for `task next` (facts down, no `Sessions` coupling).
pub(crate) struct NextFacts {
    pub place: PathBuf,
    pub cwd: PathBuf,
    pub label: String,
    pub kind: AgentKind,
    pub bot: Option<(Option<String>, String)>,
    pub account: Option<String>,
    pub config_dir: Option<PathBuf>,
    pub acp_agent: Option<String>,
    pub features: BTreeMap<String, serde_json::Value>,
    pub managed_wt: bool,
    pub seat_keys: BTreeMap<String, CheckoutKey>,
    /// Session ids positively known ended; any writer seat absent here counts as live (fail-closed).
    pub known_ended: BTreeSet<String>,
}

/// Session-registry operations `ledger::next_ops` needs (implemented downwards by `Sessions`).
pub(crate) trait NextHost {
    fn next_facts(&self, id: &str, ask_project: Option<&Path>) -> Result<NextFacts, String>;
    fn refresh_for_next(&mut self) -> Result<(), String>;
    fn queue_take_notice(&mut self, seat: String);
    fn admit_builder(
        &self,
        id: &str,
        task: &Task,
        rule: &Place,
        role: &crate::roles::Role,
        pin: bool,
        rows: &[crate::usage::Row],
    ) -> Result<(), String>;
    fn check_next_authority(
        &self,
        all: &[Task],
        place: &Path,
        rule: &Place,
        giver: Option<&str>,
        builder: &str,
    ) -> Result<(), String>;
    fn take_source(&self, id: &str) -> Option<crate::team::Source>;
    fn install_skills(&mut self, id: &str, skills: Option<RoleSeat>) -> Result<(), String>;
}

use crate::library::role_skills::RoleSeat;
type FileStamp = Option<(u64, SystemTime)>;

#[derive(PartialEq, Eq)]
struct OffLockStamps {
    roles: FileStamp,
    settings: FileStamp,
    cfg_dir: FileStamp,
    creds: FileStamp,
}

pub(super) struct RoleProbe {
    name: String,
    stamp: FileStamp,
}

pub(super) struct NextProbes {
    pub(super) caller_root: PathBuf,
    caller_key: CheckoutKey,
    caller_landed: bool,
    worktree_keys: BTreeMap<PathBuf, CheckoutKey>,
    stamps: OffLockStamps,
    default_branch: Option<String>,
}

pub(super) enum TakeOutcome {
    None,
    Open {
        task: Box<Task>,
        state: Box<TakeState>,
    },
    Closed {
        task_id: String,
        seq: u64,
    },
}

fn file_stamp(p: &Path) -> FileStamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn current_stamps(home: &Path, facts: &NextFacts) -> OffLockStamps {
    let cfg = facts
        .config_dir
        .clone()
        .or_else(|| crate::accounts::config_home(facts.kind, None));
    let cred_name = if facts.kind == AgentKind::Codex {
        "auth.json"
    } else {
        ".credentials.json"
    };
    OffLockStamps {
        roles: file_stamp(&home.join("roles.json")),
        settings: file_stamp(&home.join("settings.json")),
        cfg_dir: cfg.as_deref().and_then(file_stamp),
        creds: cfg.as_deref().and_then(|d| file_stamp(&d.join(cred_name))),
    }
}

/// Off-lock writer-role probe for `task release` so `roles.json` is never read under locks.
pub(super) fn probe_role_off_lock(home: &Path, role_text: &str) -> Result<RoleProbe, String> {
    let path = home.join("roles.json");
    let before = file_stamp(&path);
    let role = staff::resolve_writer_role(home, role_text)?;
    let stamp = file_stamp(&path);
    if before.is_some() && before != stamp {
        return Err("roles changed during release; retry".into());
    }
    Ok(RoleProbe {
        name: role.name,
        stamp,
    })
}

/// Off-lock git, role, and account probes for `task next` (any probe failure fails closed).
pub(super) fn probe_off_lock(
    home: &Path,
    ledger: &Ledger,
    facts: &NextFacts,
) -> Result<NextProbes, String> {
    let default_branch = ledger.try_place(&facts.place)?.default_branch;
    let stamps = current_stamps(home, facts);
    let worktree_keys = open_worktree_keys(&ledger.list()?);
    let caller_root = close::worktree_top(&facts.cwd)
        .ok_or("builder folder is not clean and landed on the main branch")?;
    let caller_key = checkout_key(&caller_root)?;
    // Last off-lock probe. Reading accounts and unrelated checkouts can take seconds.
    let caller_landed = close::folder_landed(&facts.place, &caller_root, default_branch.as_deref());
    Ok(NextProbes {
        caller_root,
        caller_key,
        caller_landed,
        worktree_keys,
        stamps,
        default_branch,
    })
}

/// Lead/Owner `task release` and `task unrelease` under `road::GATE -> CHANGE` (caller holds `registry`).
#[allow(clippy::too_many_arguments)]
pub(super) fn set_ready(
    ledger: &Ledger,
    home: &Path,
    place: &Path,
    by: &str,
    by_session: Option<&str>,
    id: &str,
    role_probe: Option<&RoleProbe>,
    opt_wt: Option<&Path>,
    now: u64,
) -> Result<Task, String> {
    // Both release and unrelease take road::GATE and fail closed on a damaged road.
    let (road_state, _road_gate) = road::lock_for_next(home, place)?;
    if let Some(rp) = role_probe
        && file_stamp(&home.join("roles.json")) != rp.stamp
    {
        return Err("roles changed during release; retry".into());
    }
    ledger.change_then(
        |s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.place == place)
                .ok_or_else(|| format!("no task {id} in this place"))?;
            if t.closed.is_some() {
                return Err(format!("task {id} is closed"));
            }
            if let Some(rp) = role_probe {
                if t.custody.holder == CustodyHolder::Owner {
                    return Err(format!("task {id} is in owner custody; release refused"));
                }
                if t.watch.breaker_open {
                    return Err(breaker::open_refusal(&t.id));
                }
                if let Some(road) = &road_state
                    && road.not_now.contains(&road::card_key(t))
                {
                    return Err(format!(
                        "task {id} is deferred (Not now) on the project road"
                    ));
                }
                t.ready = Some(Ready {
                    at: now,
                    by: by.into(),
                    session: by_session.map(Into::into),
                    role: rp.name.clone(),
                    worktree: opt_wt.map(Path::to_path_buf),
                });
            } else {
                t.ready = None;
            }
            t.updated = now;
            Ok(((), true))
        },
        |s, ()| task_by_id(s, id),
    )
}

fn check_take_seq(stored: &Stored, id: &str, n: u64) -> Result<Option<TakeOutcome>, String> {
    let Some(st) = stored.take_state.get(id) else {
        return if n == 1 {
            Ok(None)
        } else {
            Err(format!("unexpected --request {n}: expected 1"))
        };
    };
    if n == st.seq {
        let same = stored.tasks.iter().find(|t| {
            t.id == st.task_id
                && t.created == st.created
                && t.closed.is_none()
                && t.seats.iter().any(|s| s.session == id)
        });
        return Ok(Some(match same {
            Some(t) => TakeOutcome::Open {
                task: Box::new(t.clone()),
                state: Box::new(st.clone()),
            },
            None => TakeOutcome::Closed {
                task_id: st.task_id.clone(),
                seq: n,
            },
        }));
    }
    let expected = st.seq.saturating_add(1);
    if n != expected {
        return Err(format!(
            "unexpected --request {n}: expected {expected} (or {} to replay)",
            st.seq
        ));
    }
    Ok(None)
}

pub(super) fn replay_take(
    ledger: &Ledger,
    id: &str,
    n: u64,
) -> Result<Option<TakeOutcome>, String> {
    check_take_seq(&ledger.read()?, id, n)
}

pub(super) struct Builder<'a> {
    pub id: &'a str,
    pub facts: &'a NextFacts,
    pub probes: &'a NextProbes,
    pub host: &'a dyn NextHost,
    pub rows: &'a [crate::usage::Row],
}

impl Builder<'_> {
    fn assign(
        &self,
        ledger: &Ledger,
        s: &mut Stored,
        idx: usize,
        role: crate::roles::Role,
        seq: u64,
    ) -> Result<(), String> {
        let Builder {
            id, facts, probes, ..
        } = *self;
        let root = &probes.caller_root;
        let live = |sid: &str| !facts.known_ended.contains(sid);
        let t = &s.tasks[idx];
        let now = crate::queue::now_ms();
        super::goal::seat_gate(
            &s.places.get(&facts.place).cloned().unwrap_or_default(),
            now,
        )?;
        let state = TakeState {
            seq,
            task_id: t.id.clone(),
            created: t.created,
            outside: t
                .ready
                .as_ref()
                .and_then(|r| r.session.as_deref())
                .and_then(|from| self.host.take_source(from)),
            skills: (!role.skills.is_empty()).then(|| RoleSeat {
                role: role.name.clone(),
                skills: role.skills,
                due: false,
            }),
            brief_kept: false,
            briefed: false,
            note_sent: false,
            event_sent: false,
        };
        writers::assign_locked(
            ledger,
            s,
            writers::AssignOnce {
                editor: None,
                id: &state.task_id,
                session: id,
                label: &facts.label,
                role: role.name.to_lowercase(),
                writes: true,
                verdict: None,
                cwd: Some(root),
                worktree: Some(root),
                proof: None,
                now,
                known: facts.bot.clone(),
                kind: Some(facts.kind),
                stamp: super::item_ops::SeatStamp {
                    lines: None,
                    follows: None,
                    keep_open: false,
                    briefed_by: BriefBy::Core,
                    attach_worktree: facts.managed_wt,
                },
            },
            &live,
        )?;
        // The shared assignment needs the old paths to inherit review evidence.
        if facts.managed_wt {
            for old in s.tasks.iter_mut().filter(|t| t.closed.is_some()) {
                old.worktrees.retain(|w| !same_canonical(w, root));
            }
        }
        s.take_state.insert(id.into(), state);

        Ok(())
    }

    fn check(
        &self,
        task: &Task,
        all: &[Task],
        rule: &Place,
        home: &Path,
        role: &crate::roles::Role,
        pin: bool,
    ) -> Result<(), String> {
        let root = &self.probes.caller_root;
        folder_is_free(all, Some(task), self.probes)?;
        self.host
            .admit_builder(self.id, task, rule, role, pin, self.rows)?;
        if current_stamps(home, self.facts) != self.probes.stamps
            || rule.default_branch != self.probes.default_branch
            || !same_canonical(root, root)
        {
            return Err("session, roles or account files changed during take; retry with the same --request number".into());
        }
        Ok(())
    }
}

pub(super) fn take_next(
    ledger: &Ledger,
    home: &Path,
    builder: Builder<'_>,
    seq: u64,
) -> Result<TakeOutcome, String> {
    let Builder {
        id, facts, probes, ..
    } = builder;
    let (road, _road_gate) = road::lock_for_next(home, &facts.place)?;
    ledger.change_then(
        |s| {
            if check_take_seq(s, id, seq)?.is_some() {
                return Ok(((), false));
            }
            if s.tasks
                .iter()
                .any(|t| t.closed.is_none() && t.seats.iter().any(|seat| seat.session == id))
            {
                return Err("builder already holds an open task seat".into());
            }
            let rule = s.places.get(&facts.place).cloned().unwrap_or_default();
            if !place_takes_local(&rule) {
                return Err("project is pinned to a remote machine; local builder refused".into());
            }
            if !probes.caller_landed {
                return Err("builder folder is not clean and landed on the main branch".into());
            }
            let live = |sid: &str| !facts.known_ended.contains(sid);
            let root = &probes.caller_root;
            let mut refusal = None;
            for idx in find(&s.tasks, &facts.place, road.as_ref()) {
                let t = &s.tasks[idx];
                if !t.worktrees.is_empty() && staff::folder_of(t, Some(root.clone())).is_err()
                    || t.ready
                        .as_ref()
                        .and_then(|r| r.worktree.as_ref())
                        .is_some_and(|p| !same_canonical(p, root))
                {
                    continue;
                }
                let ready =
                    task_takeable_now(home, t, &s.tasks, &rule, Some(false), &live, &|from| {
                        builder
                            .host
                            .check_next_authority(&s.tasks, &facts.place, &rule, from, id)
                    });
                let (role, pin) = match ready {
                    Ok(Some(r)) => r,
                    Ok(None) => continue,
                    Err(e) => {
                        refusal.get_or_insert(e);
                        continue;
                    }
                };
                if check_checkout_conflict(
                    &s.tasks,
                    &probes.caller_key,
                    &|sid| sid != id && live(sid),
                    &probes.worktree_keys,
                    &facts.seat_keys,
                )
                .is_err()
                {
                    continue;
                }
                if let Err(e) = builder.check(t, &s.tasks, &rule, home, &role, pin) {
                    refusal.get_or_insert(e);
                    continue;
                }
                builder.assign(ledger, s, idx, role, seq)?;
                return Ok(((), true));
            }
            refusal.map_or(Ok(((), false)), Err)
        },
        |s, ()| Ok(check_take_seq(s, id, seq)?.unwrap_or(TakeOutcome::None)),
    )
}

/// Step 1 (`find`): open released tasks in `place`, excluding `Not now`, ordered by road then `(created, id)`.
fn find(tasks: &[Task], place: &Path, road: Option<&road::NextRoad>) -> Vec<usize> {
    let rank_map: BTreeMap<&str, usize> = road
        .map(|r| {
            r.order
                .iter()
                .enumerate()
                .map(|(i, k)| (k.as_str(), i))
                .collect()
        })
        .unwrap_or_default();
    let mut candidates: Vec<usize> = tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.place == place && t.closed.is_none() && t.ready.is_some())
        .filter(|(_, t)| road.is_none_or(|r| !r.not_now.contains(&road::card_key(t))))
        .map(|(i, _)| i)
        .collect();
    candidates.sort_by(|&a, &b| {
        let (ta, tb) = (&tasks[a], &tasks[b]);
        let ra = rank_map
            .get(road::card_key(ta).as_str())
            .copied()
            .unwrap_or(usize::MAX);
        let rb = rank_map
            .get(road::card_key(tb).as_str())
            .copied()
            .unwrap_or(usize::MAX);
        (ra, ta.created, &ta.id).cmp(&(rb, tb.created, &tb.id))
    });
    candidates
}

/// True when local builders on this Mac may take ready tasks in this place.
pub(crate) fn place_takes_local(rule: &Place) -> bool {
    rule.default_machine.is_none() || rule.runs_on.as_deref() == Some("this")
}

/// True when an open task may be marked ready from the Board (including while blocked or waiting).
/// `not_now`: `Some(false)` = road readable and not deferred; `Some(true)` = deferred; `None` = road damaged.
pub(crate) fn task_can_ready(
    task: &Task,
    rule: &Place,
    not_now: Option<bool>,
    live: &dyn Fn(&str) -> bool,
) -> bool {
    let awaiting_review = task.review.as_ref().is_some_and(|r| r.pass)
        || super::round::open(task).is_some()
        || task.signal.as_ref().is_some_and(|s| {
            s.outcome == super::SignalOutcome::Done
                && task.review.as_ref().is_none_or(|r| s.at > r.at)
        });
    task.closed.is_none()
        && place_takes_local(rule)
        && not_now == Some(false)
        && task.custody.holder != CustodyHolder::Owner
        && task.departure.is_none()
        && task.ask.is_none()
        && !task.watch.breaker_open
        && !awaiting_review
        && one_writer(task, live).is_ok()
}

/// A released task's gates, independent of which free builder asks. Both the
/// Board and the transaction supply their view of the current Lead.
pub(crate) fn task_takeable_now(
    home: &Path,
    task: &Task,
    all: &[Task],
    rule: &Place,
    not_now: Option<bool>,
    live: &dyn Fn(&str) -> bool,
    lead: &dyn Fn(Option<&str>) -> Result<(), String>,
) -> Result<Option<(crate::roles::Role, bool)>, String> {
    let Some(ready) = &task.ready else {
        return Ok(None);
    };
    if !task_can_ready(task, rule, not_now, live)
        || task.seats.iter().any(|s| !s.writes && live(&s.session))
        || task.wait.is_some()
        || !blockers(task, all).is_empty()
        || task.active_claim(crate::queue::now_ms()).is_some()
        || ready.worktree.as_ref().is_some_and(|wt| {
            !wt.is_dir() || !task.worktrees.is_empty() && !task.worktrees.contains(wt)
        })
    {
        return Ok(None);
    }
    lead(ready.session.as_deref())?;
    Ledger::open(home).check_place_start(&task.place)?;
    staff::admit(all, task, rule, true, live)?;
    let (role, pin) = staff::planned_role(home, rule, &ready.role, None)?;
    Ok(role.writes.then_some((role, pin)))
}

pub(super) fn same_canonical(path: &Path, canon_cwd: &Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|c| c == canon_cwd)
}

fn same_or_unreadable(path: &Path, canon_cwd: &Path) -> bool {
    match std::fs::canonicalize(path) {
        Ok(c) => c == canon_cwd,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Checks that no other open, pending-done, or unresolved task holds the builder's worktree root.
fn folder_is_free(
    tasks: &[Task],
    self_task: Option<&Task>,
    probes: &NextProbes,
) -> Result<(), String> {
    let cwd = &probes.caller_root;
    let self_id = self_task.map(|t| t.id.as_str());
    let held = tasks.iter().any(|o| {
        if Some(o.id.as_str()) == self_id {
            return false;
        }
        let busy = o.closed.is_none()
            || o.departure.is_some()
            || o.closed
                .as_ref()
                .is_some_and(|c| c.open_work || c.how == "pending_done");
        busy && (o.worktrees.iter().any(|w| same_or_unreadable(w, cwd))
            || o.seats
                .iter()
                .filter_map(|s| s.worktree.as_deref())
                .any(|w| same_or_unreadable(w, cwd)))
    });
    if held {
        return Err("builder folder is still held by an open or pending-done task".into());
    }
    Ok(())
}

impl TakeState {
    /// Session request numbers never repeat. Include the task incarnation as well.
    fn key(&self, id: &str) -> String {
        format!("take:{id}:{}:{}:{}", self.task_id, self.created, self.seq)
    }

    fn mark(
        &self,
        ledger: &Ledger,
        id: &str,
        update: impl FnOnce(&mut TakeState, &mut Seat),
    ) -> Result<(), String> {
        ledger.change(|s| {
            let st = s
                .take_state
                .get_mut(id)
                .filter(|st| {
                    st.seq == self.seq && st.task_id == self.task_id && st.created == self.created
                })
                .ok_or("take changed during delivery")?;
            let seat = s
                .tasks
                .iter_mut()
                .find(|t| t.id == st.task_id && t.created == st.created && t.closed.is_none())
                .and_then(|t| t.seats.iter_mut().find(|seat| seat.session == id))
                .ok_or("taken seat missing")?;
            update(st, seat);
            Ok(((), true))
        })
    }
    fn brief_told(
        &self,
        ledger: &Ledger,
        #[cfg(test)] home: &Path,
        id: &str,
        seat: &Seat,
    ) -> Result<(), String> {
        if !self.briefed || !seat.briefed {
            #[cfg(test)]
            super::next_tests::boundary("seat", "before", home)?;
            self.mark(ledger, id, |s, seat| {
                seat.briefed = true;
                s.briefed = true;
            })?;
            #[cfg(test)]
            super::next_tests::boundary("seat", "after", home)?;
        }
        Ok(())
    }
}

fn event_seen(home: &Path, key: &str) -> bool {
    let (events, _, _) = crate::events::read(Some(0), |e| {
        e.kind == "tasks" && e.data.as_ref().and_then(|d| d.as_str()) == Some(key)
    });
    !events.is_empty()
        || crate::events::history(home, crate::events::JOURNAL_DAYS)
            .iter()
            .any(|e| e["type"] == "tasks" && e["data"] == key)
}

fn brief_head(home: &Path, task: &Task, seat: &Seat, state: &TakeState) -> Result<String, String> {
    let mut brief = String::new();
    if let Some(role) = &state.skills {
        brief.push_str(&crate::library::role_skills::head(
            home,
            &role.role,
            &role.skills,
        )?);
    }
    brief.push_str(&seat_head(home, task, seat, state.seq.saturating_add(1)));
    brief.push('\n');
    Ok(brief)
}

/// The take lock protects the lookup through delivery. The registry is free during I/O.
pub(super) fn deliver(
    ledger: &Ledger,
    home: &Path,
    id: &str,
    label: &str,
    outcome: TakeOutcome,
    send: impl FnOnce(&Task, &Seat) -> Result<(), String>,
) -> Result<Reply, String> {
    let (task, state) = match outcome {
        TakeOutcome::None => {
            return Ok(Reply::Text {
                text: "no ready task".into(),
            });
        }
        TakeOutcome::Closed { task_id, seq } => {
            return Ok(Reply::Text {
                text: format!(
                    "Already took {task_id} (closed; next: --request {}).",
                    seq.saturating_add(1)
                ),
            });
        }
        TakeOutcome::Open { task, state } => (task, state),
    };
    let next = state.seq.saturating_add(1);
    let seat = task
        .seats
        .iter()
        .find(|s| s.session == id)
        .ok_or("taken seat missing")?;
    let mut brief = brief_head(home, &task, seat, &state)?;
    let packages = Packages::open(home);
    let pkg = packages.get(&task.id)?;
    brief.push_str(&package::prompt(&pkg, ""));
    let mut brief_warn = String::new();
    let same_seat = |b: &package::Brief| b.session == id && b.at == seat.at;
    let saved = pkg.briefs.iter().find(|b| same_seat(b));
    let changed = saved.is_some_and(|b| b.text != package::masked(&brief));
    // With the task database the brief, and that the seat has it, are one save.
    super::together(home, || {
        if !state.brief_kept || changed {
            #[cfg(test)]
            super::next_tests::boundary("brief", "before", home)?;
            if (saved.is_none() || changed)
                && let Err(e) = packages.change(&task.id, |p| {
                    p.briefs.retain(|b| !same_seat(b));
                    package::keep_brief(p, id, label, &brief, seat.at)
                })
            {
                brief_warn = format!(
                    "Warning: brief was not saved to task package. Repeat the same request with `--request {}` to retry the save ({e}).\n",
                    state.seq
                );
            } else {
                #[cfg(test)]
                super::next_tests::boundary("brief", "after", home)?;
                if !state.brief_kept {
                    state.mark(ledger, id, |s, _| s.brief_kept = true)?;
                }
            }
        }
        state.brief_told(
            ledger,
            #[cfg(test)]
            home,
            id,
            seat,
        )
    })?;
    if !state.note_sent {
        #[cfg(test)]
        super::next_tests::boundary("room", "before", home)?;
        match send(&task, seat) {
            Ok(()) => {
                #[cfg(test)]
                super::next_tests::boundary("room", "after", home)?;
                state.mark(ledger, id, |s, _| s.note_sent = true)?;
            }
            Err(e) if e.starts_with("room_full:") => {
                brief_warn.push_str("Warning: the Room is full. The Lead was not notified.\n");
            }
            Err(e) => return Err(e),
        }
    }
    if !state.event_sent {
        #[cfg(test)]
        super::next_tests::boundary("event", "before", home)?;
        let key = state.key(id);
        if !state.briefed || !event_seen(home, &key) {
            crate::events::push(crate::events::Event {
                kind: "tasks".into(),
                project: task.place.clone(),
                data: Some(key.into()),
                ..Default::default()
            });
        }
        #[cfg(test)]
        super::next_tests::boundary("event", "after", home)?;
        state.mark(ledger, id, |s, _| s.event_sent = true)?;
    }
    Ok(Reply::Text {
        text: format!(
            "Took {}: {} (next: --request {next})\n{brief_warn}\n{brief}",
            task.id, task.title
        ),
    })
}

pub(crate) fn seat_head(home: &Path, task: &Task, seat: &Seat, request: u64) -> String {
    let mut head = String::new();
    if let Some(role) = crate::roles::Roles::open(home).get(&seat.role) {
        head += &format!("You sit on a task as {}. {}\n", role.name, role.job);
        if role.writes {
            head += "When you finish, commit your work cleanly or record an outcome with \
                     `nunchiro task settle --outcome done|failed|blocked`, before you send your report.\n";
            head += &format!(
                "When your current task is closed and your folder is clean and landed, run \
                     `nunchiro board next --request {request}` (then the next number each answer gives) \
                     to take the next ready task; if none is ready, end your turn.\n"
            );
        }
    }
    head += &format!("Task {}: {}\n", task.id, task.title);
    for a in &task.accept {
        head += &format!("- accept: {a}\n");
    }
    for n in &task.told {
        head += &format!("- the user told {}: \"{}\"\n", n.name, n.text);
    }
    let notes = crate::notes::Notes::open(home).for_seat(Some(&task.place), Some(&seat.role));
    head += &crate::notes::quote(&notes);
    head
}

impl Task {
    /// Losing a named checkout cancels its release. Never turn it into an unrestricted one.
    pub(super) fn hold_removed_worktree(&mut self, path: &Path, now: u64) -> bool {
        if self.ready.as_ref().and_then(|r| r.worktree.as_deref()) != Some(path) {
            return false;
        }
        self.ready = None;
        self.updated = now;
        true
    }
}

impl Ledger {
    pub(crate) fn retain_take_states(&self, keep: impl Fn(&str) -> bool) -> Result<(), String> {
        self.change(|s| {
            let before = s.take_state.len();
            s.take_state.retain(|k, _| keep(k));
            // A crash can leave a committed assignment before its mark reaches
            // the session. Restore it on startup even before the worker retries.
            for (id, receipt) in &s.take_state {
                if !receipt.briefed
                    && let Some(source) = receipt.outside
                {
                    crate::team::mark_outside(self.file.parent().unwrap(), id, source)?;
                }
            }
            Ok(((), s.take_state.len() != before))
        })
    }

    pub(crate) fn forget_take_states(&self, gone: &BTreeSet<String>) -> Result<(), String> {
        if gone.is_empty() {
            return Ok(());
        }
        self.retain_take_states(|k| !gone.contains(k))
    }
}

#[cfg(test)]
impl Ledger {
    pub(super) fn test_take_state(&self, session: &str) -> Option<TakeState> {
        self.read().ok()?.take_state.remove(session)
    }
}
