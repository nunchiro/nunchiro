//! What a task's track record (`team::track`) reads off the ledger that the core alone writes: the bot and model family
//! of each seat, as the core knew its session, and what the task touched.
use super::{Ledger, Review, SEATS_KEPT, Seat, Task};

impl Ledger {
    /// The review of what the worktrees hold now. A later review replaces it.
    pub fn review(&self, id: &str, review: Review) -> Result<Task, String> {
        let kind = self.kind(id);
        self.change(|s| {
            let t = s
                .tasks
                .iter_mut()
                .find(|t| t.id == id && t.closed.is_none())
                .ok_or_else(|| format!("no open task {id}"))?;
            t.updated = review.at;
            t.merge = None; // the yes was for the earlier review's files
            fixed(t, &review);
            t.kind = kind.clone().or(t.kind.take());
            t.review = Some(Review {
                note: super::note(&review.note),
                ..review
            });
            Ok((t.clone(), true))
        })
    }

    /// What open or closed task `id` touched now (`team::track::kind_of`), when its worktrees can be read.
    pub(super) fn kind(&self, id: &str) -> Option<String> {
        let task = self.list().ok()?.into_iter().find(|t| t.id == id)?;
        crate::team::track::kind_of(&super::ops::changed(&task))
    }

    /// Marks the seat of `session` as bot `bot` (a teammate id, or none) running on model family `family`, as the core
    /// knows the session. Only the core calls it, from its own session record: no request carries these words.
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

/// `seat` is a bot reviewing its own work: a writer seat of `task` is the same bot.
pub(super) fn own_work(task: &Task, seat: &Seat) -> bool {
    seat.bot.is_some() && task.seats.iter().any(|w| w.writes && w.bot == seat.bot)
}
