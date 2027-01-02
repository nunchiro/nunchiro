//! What a task's track record (`team::track`) reads off the ledger that the core alone writes: the bot and model family
//! of each seat, as the core knew its session, and what the task touched.
use super::ops::CloseRegistry;
use super::{Ledger, Review, SEATS_KEPT, Seat, Task};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Maximum merge-ready candidates checked with git in one background pass.
pub(crate) const MERGE_PASS_CAP: usize = 4;
static MERGE_PASS_CURSOR: AtomicUsize = AtomicUsize::new(0);

impl Ledger {
    /// The review of what the worktrees hold now. A later review replaces it.
    pub fn review(&self, id: &str, review: Review) -> Result<Task, String> {
        let task = self
            .list()?
            .into_iter()
            .find(|t| t.id == id)
            .ok_or("board item not found")?;
        self.review_shown(&task, review)
    }

    pub(super) fn review_shown(&self, task: &Task, review: Review) -> Result<Task, String> {
        let kind = super::ops::changed(task, Some(&review.revision)).kind();
        if super::round::current(task).as_ref() != Some(&review.revision) {
            return Err("review requires an acknowledged brief for the current revision".into());
        }
        self.record_verdict(&task.id, review, kind, task.seq)
    }

    pub(super) fn record_verdict(
        &self,
        id: &str,
        review: Review,
        kind: Option<String>,
        seq: u64,
    ) -> Result<Task, String> {
        self.change_then(
            |s| {
                let t = s
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == id && t.closed.is_none())
                    .ok_or_else(|| format!("no open task {id}"))?;
                if t.seq != seq || !super::round::valid(t, &review) {
                    return Err(
                        "review requires an acknowledged brief for the current revision".into(),
                    );
                }
                t.updated = review.at;
                t.merge = None; // the yes was for the earlier review's files
                fixed(t, &review);
                t.kind = kind.clone().or(t.kind.take());
                t.review = Some(Review {
                    note: super::note(&review.note),
                    ..review
                });
                Ok(((), true))
            },
            |s, ()| super::task_by_id(s, id),
        )
    }

    /// Closes `t` as `"merged"` when its stored facts and off-lock git check (`check`) hold, and the stored facts
    /// still match under the ledger lock. Returns `true` only when this call closed `t`.
    pub(super) fn close_merged_with(
        &self,
        t: &mut Task,
        now: u64,
        check: impl Fn(&Task) -> bool,
    ) -> Result<bool, String> {
        let Some(expected_rev) = super::merge_revision(t).map(str::to_string) else {
            return Ok(false);
        };
        if !check(t) {
            return Ok(false);
        }
        let expected_merge = t.merge.clone();
        let expected_place = t.place.clone();
        let expected_worktrees = t.worktrees.clone();
        let id = t.id.clone();
        let kind = if t.kind.is_none() {
            self.kind(&id, None)
        } else {
            None
        };
        let (latest, closed_now) = self.change_then(
            |s| {
                let Some(cur) = s.tasks.iter_mut().find(|x| x.id == id) else {
                    return Ok((None, false));
                };
                // Re-check stored conditions under the lock so a concurrent close, reopen, review, merge change,
                // move or worktree edit while git ran is never overwritten.
                if super::merge_revision(cur) != Some(expected_rev.as_str())
                    || cur.merge != expected_merge
                    || cur.place != expected_place
                    || cur.worktrees != expected_worktrees
                {
                    return Ok((None, false));
                }
                // The pass may have started before this approval. Stamp the winning close.
                let now = crate::queue::now_ms().max(now).max(cur.updated);
                cur.closed = Some(super::Closed {
                    at: now,
                    how: "merged".into(),
                    open_work: false,
                });
                self.stamp_skills(cur);
                cur.kind = cur.kind.take().or(kind.clone());
                cur.updated = now;
                cur.redact_text();
                cur.bump_seq();
                // Trimming can archive this very row before the list reply is built.
                Ok((Some(cur.clone()), true))
            },
            |s, closed| {
                let latest = s.tasks.iter().find(|x| x.id == id).cloned();
                let won = closed.is_some();
                Ok((latest.or(closed), won))
            },
        )?;
        if let Some(latest) = latest {
            *t = latest;
        }
        Ok(closed_now)
    }

    /// Closes task `id` and keeps what it touched, for its record.
    pub fn close(&self, id: &str, how: &str, now: u64) -> Result<Task, String> {
        let kind = self.kind(id, None);
        self.change(|s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id)
                .ok_or_else(|| format!("no task {id}"))?;
            if t.closed.is_some() || (how == "merged" && t.departure.is_some()) {
                return Ok((t.clone(), false));
            }
            if how == "dropped" {
                t.departure = None;
            }
            t.closed = Some(super::Closed {
                at: now,
                how: how.into(),
                open_work: how == "done"
                    && super::close::unverified_done(t, self, |_| super::WorkerState::Unknown),
            });
            if t.skills.is_empty()
                && let Some(home) = self.file.parent()
            {
                t.skills = crate::team::skills::active_stamps(home);
            }
            t.kind = t.kind.take().or(kind.clone());
            t.updated = now;
            t.redact_text();
            t.bump_seq();
            let closed = t.clone();
            // A task the core made for a new worktree, dropped before anyone sat on it, leaves no row (real-app look
            // 11-17: a lead made its worktrees, then its own tasks, and the view read "2 dropped today").
            if how == "dropped"
                && closed.auto
                && !super::has_review_evidence(&closed)
                // Its waiters read it as dropped and ask; gone, they would start as if it had landed.
                && !s.tasks.iter().any(|w| w.closed.is_none() && w.after.contains(&closed.id))
                && closed.seats.is_empty()
                && closed.told.is_empty()
                && closed.review.is_none()
                && super::card::blank(&closed)
                // Ticket 1095: a package the lead filled keeps its task's row.
                && self.file.parent().is_some_and(|home| {
                    super::Packages::open(home).get(id).is_ok_and(|p| p.is_empty())
                })
            {
                s.tasks.retain(|t| t.id != id);
                s.pruned = Some(closed.clone());
            }
            Ok((closed, true))
        })
    }

    /// Stamps `(skill, hash8)` onto task `id` for managed-skill track record accounting.
    pub fn stamp_skill(&self, id: &str, skill: &str, hash8: &str) -> Result<(), String> {
        self.change(|s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id)
                .ok_or_else(|| format!("no task {id}"))?;
            let pair = (skill.to_string(), hash8.to_string());
            if t.skills.iter().any(|p| p == &pair)
                && t.skills.iter().filter(|(s, _)| s == skill).count() == 1
            {
                return Ok(((), false));
            }
            t.skills.retain(|(s, _)| s != skill);
            t.skills.push(pair);
            Ok(((), true))
        })
    }

    /// What open or closed task `id` touched now (`team::track::kind_of`), when its worktrees can be read.
    fn kind(&self, id: &str, revision: Option<&str>) -> Option<String> {
        let task = self.list().ok()?.into_iter().find(|t| t.id == id)?;
        super::ops::changed(&task, revision).kind()
    }

    /// Marks the seat of `session` as bot `bot` (a teammate id, or none) running on model family `family`: the tests'
    /// way to set what the core records with a seat (`seat_as`'s `known`). No request carries these words.
    #[cfg(test)]
    pub(crate) fn seated_as(
        &self,
        session: &str,
        bot: Option<&str>,
        family: &str,
    ) -> Result<(), String> {
        self.change(|s| {
            let mut changed = false;
            for seat in s
                .tasks
                .iter_mut()
                .flat_map(|t| t.seats.iter_mut())
                .filter(|seat| seat.session == session)
            {
                seat.bot = bot.map(Into::into);
                seat.family = Some(family.into());
                changed = true;
            }
            Ok(((), changed))
        })
    }
}

/// A review landed on `task`: one that asked for changes is a fix round, and its reviewer is kept as one who asked.
pub(super) fn fixed(task: &mut Task, review: &Review) {
    if review.pass {
        return;
    }
    task.fixes += 1;
    if !task.fixers.contains(&review.by) && task.fixers.len() < SEATS_KEPT {
        task.fixers.push(review.by.clone());
    }
}

/// `seat` reviewing `task` would be its writer's own work: it is the same bot as a writer seat, or its session was
/// started (at any depth) by a writer seat's session, as a builder's own `review…` child is.
pub(crate) fn own_work(task: &Task, seat: &Seat, sessions: &crate::sessions::Sessions) -> bool {
    let writers: Vec<String> = task
        .seats
        .iter()
        .filter(|w| w.writes)
        .map(|w| w.session.clone())
        .chain(task.writer_facts.iter().map(|w| w.session.clone()))
        .collect();
    let bots: Vec<String> = task
        .seats
        .iter()
        .filter(|w| w.writes)
        .filter_map(|w| w.bot.clone())
        .chain(task.writer_facts.iter().filter_map(|w| w.bot.clone()))
        .collect();
    seat.bot.as_ref().is_some_and(|bot| bots.contains(bot))
        || sessions.started_under(&seat.session, &writers, &bots)
}

/// For a seat being recorded: the task's running seats, and the bot and model family the core knows `session` as.
pub(super) fn seat_facts(
    sessions: &crate::sessions::Sessions,
    task: &Task,
    session: &str,
) -> (
    std::collections::BTreeSet<String>,
    Option<(Option<String>, String)>,
) {
    let running = task
        .seats
        .iter()
        .filter(|s| sessions.seat_now(&s.session).live)
        .map(|s| s.session.clone())
        .collect();
    (running, sessions.seat_bot(session))
}

/// The test command of each place a `task list` named, per core home: several git runs each, so the watch pass reads
/// them again and a list waits for git only at its first look at a place. For display: a judge that runs is read anew.
static JUDGES: Mutex<BTreeMap<(PathBuf, PathBuf), Option<String>>> = Mutex::new(BTreeMap::new());

pub(super) fn judge_known(home: &Path, place: &Path) -> Option<String> {
    let key = (home.to_path_buf(), place.to_path_buf());
    let known = JUDGES.lock().ok().and_then(|j| j.get(&key).cloned());
    known.unwrap_or_else(|| {
        let found = super::ops::judge_default(place);
        if let Ok(mut judges) = JUDGES.lock() {
            judges.insert(key, found.clone());
        }
        found
    })
}

/// Background pass (`orch-watch`): what `judge_known` answers from now on. A place whose folder is gone goes too.
pub(crate) fn judges_pass(home: &Path) {
    let keys: Vec<_> = JUDGES
        .lock()
        .map(|j| j.keys().filter(|(h, _)| h == home).cloned().collect())
        .unwrap_or_default();
    for key in keys {
        let found = key.1.is_dir().then(|| super::ops::judge_default(&key.1));
        if let Ok(mut judges) = JUDGES.lock() {
            match found {
                Some(found) => judges.insert(key, found),
                None => judges.remove(&key),
            };
        }
    }
}

/// Background pass (`orch-watch`): closes at most `MERGE_PASS_CAP` merge-ready tasks whose work landed in their
/// project checkout and frees their waiters. Never holds a lock across git.
pub(crate) fn close_merged_pass(registry: &CloseRegistry, home: &Path, now: u64) -> usize {
    let Ok(mut tasks) = Ledger::open(home).list() else {
        return 0;
    };
    match close_merged_in(registry, home, &mut tasks, None, Some(MERGE_PASS_CAP), now) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("merged close pass failed: {e}");
            0
        }
    }
}

/// Shared close-on-merge step for both `orch-watch` and `task next`: inspects only tasks whose stored facts qualify,
/// runs git off every lock, re-checks under the ledger lock, and retires cards / releases waiters once per close.
pub(crate) fn close_merged_in(
    registry: &CloseRegistry,
    home: &Path,
    tasks: &mut [Task],
    place: Option<&Path>,
    limit: Option<usize>,
    now: u64,
) -> Result<usize, String> {
    close_merged_in_with(registry, home, tasks, place, limit, now, super::in_project)
}

pub(super) fn close_merged_in_with(
    registry: &CloseRegistry,
    home: &Path,
    tasks: &mut [Task],
    place: Option<&Path>,
    limit: Option<usize>,
    now: u64,
    check: impl Fn(&Task) -> bool,
) -> Result<usize, String> {
    let ledger = Ledger::open(home);
    let candidates: Vec<usize> = tasks
        .iter()
        .enumerate()
        .filter(|(_, t)| place.is_none_or(|p| p == t.place) && super::merge_revision(t).is_some())
        .map(|(i, _)| i)
        .collect();
    // Rotate capped passes so failing or unmerged candidates never starve later tasks.
    let selected: Vec<usize> = match limit {
        Some(cap) if candidates.len() > cap => {
            let start = MERGE_PASS_CURSOR.fetch_add(cap, Ordering::Relaxed) % candidates.len();
            (0..cap)
                .map(|offset| candidates[(start + offset) % candidates.len()])
                .collect()
        }
        _ => candidates,
    };
    let mut closed = 0;
    let mut err = None;
    for idx in selected {
        match ledger.close_merged_with(&mut tasks[idx], now, &check) {
            Ok(true) => {
                if let Err(e) = registry
                    .lock()
                    .map_err(|_| "session registry unavailable".to_string())
                    .and_then(|mut s| s.retire_merge_card(&tasks[idx].id))
                {
                    err.get_or_insert(e);
                }
                crate::events::tasks(&tasks[idx].place);
                closed += 1;
            }
            Ok(false) => {}
            Err(e) => {
                err.get_or_insert(e);
                break;
            }
        }
    }
    // Each capped watch pass also checks earlier releases whose Lead was away.
    if limit.is_some() || closed > 0 {
        super::after::release(registry, home);
    }
    if closed > 0 {
        crate::team::skills::check_all_regressions_off_lock(registry, home);
    }
    if let Some(e) = err {
        return Err(e);
    }
    Ok(closed)
}
