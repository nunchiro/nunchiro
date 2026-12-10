//! What a page reads under the registry lock (`pages::dispatch`): the bot whose seat writes it, and the brief's
//! numbers from the core's own records.
use super::*;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

impl Sessions {
    /// The bot whose live seat `caller` is, and that bot's place: "home", or its project's folder name.
    pub(crate) fn page_author(
        &self,
        caller: &crate::grants::Caller,
    ) -> Result<(String, String), String> {
        let bot = self
            .entries
            .get(&caller.id)
            .and_then(|e| e.meta.teammate.clone())
            .filter(|bot| self.seat_of(bot).as_deref() == Some(caller.id.as_str()))
            .ok_or("a page is written from a bot's session; this session is no bot's seat")?;
        let place = crate::team::Team::open(&self.home)
            .list()?
            .into_iter()
            .find(|t| t.id == bot)
            .and_then(|t| t.project)
            .map_or_else(|| "home".to_string(), |p| crate::pressure::place_name(&p));
        Ok((bot, place))
    }

    /// The brief's numbers the registry holds: the owner's waiting cards, and the schedules due in the next 24 hours or
    /// whose last run failed (as `task digest`). The open loops are counted off the lock.
    pub(crate) fn page_brief_counts(&self, now_ms: u64) -> crate::pages::BriefCounts {
        let schedules = self.schedules.list().unwrap_or_default();
        crate::pages::BriefCounts {
            waiting_decisions: self.queue.owner_items().len(),
            routines_due: schedules
                .iter()
                .filter(|e| !e.paused && e.next_ms <= now_ms + DAY_MS)
                .count(),
            routines_failed: self.failed_runs().len(),
            ..Default::default()
        }
    }
}
