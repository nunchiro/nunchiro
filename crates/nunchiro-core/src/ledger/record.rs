//! What a task's track record (`team::track`) reads off the ledger that the core alone writes: the bot and model family
//! of each seat, as the core knew its session, and what the task touched.
use super::{Ledger, Review, SEATS_KEPT, Seat, Task};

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

    pub(super) fn close_merged(&self, t: &mut Task, now: u64) -> Result<bool, String> {
        if !super::in_project(t) {
            return Ok(false);
        }
        *t = self.close(&t.id, "merged", now)?;
        Ok(t.closed.as_ref().is_some_and(|c| c.how == "merged"))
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
