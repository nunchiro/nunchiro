//! What a page reads under the registry lock (`pages::dispatch`): the bot whose seat writes it, and the brief's
//! numbers from the core's own records.
use super::*;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

impl Sessions {
    /// The bot whose live seat `caller` is, and that bot's place: "home", or its project's real path (the team keeps
    /// only real folders), so two projects whose folders share a name are two places.
    pub(crate) fn page_author(
        &self,
        caller: &crate::grants::Caller,
    ) -> Result<(String, String), String> {
        let bot = self
            .entries
            .get(&caller.id)
            .and_then(|e| e.meta.teammate.clone())
            .filter(|bot| self.legacy_role_seat(bot).as_deref() == Some(caller.id.as_str()))
            .ok_or("a page is written from a bot's session; this session is no bot's seat")?;
        let place = crate::team::Team::open(&self.home)
            .list()?
            .into_iter()
            .find(|t| t.id == bot)
            .and_then(|t| t.project)
            .map_or_else(|| "home".to_string(), |p| p.to_string_lossy().into_owned());
        Ok((bot, place))
    }

    /// Each owner card's place, as the window reads it (`placeOfCard`): the `place` its ask carries. A card with none
    /// is left out.
    pub(crate) fn page_card_places(&self) -> std::collections::HashMap<String, String> {
        self.queue
            .owner_items()
            .into_iter()
            .filter_map(|card| {
                let ask = serde_json::to_value(card.owner.as_ref()?).ok()?;
                let place = ask.get("place")?.as_str()?.to_string();
                Some((card.id, place))
            })
            .collect()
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
