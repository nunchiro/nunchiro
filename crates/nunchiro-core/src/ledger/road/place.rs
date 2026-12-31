//! A step on one card can say which card its sender saw, and an Undo can bring back the former entry.
use super::{Card, Road, Stage};
use crate::ledger::redact_secrets;
use sha2::Digest;

const CHANGED: &str = "Somebody changed this card. Look again."; // the window translates this line

/// Where a card goes. `before`: the cards that followed that place, nearest first.
/// `after`: the cards that stood before that place, nearest first (for Undo).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    stage: String,
    #[serde(default)]
    before: Vec<String>,
    #[serde(default)]
    after: Option<Vec<String>>,
    /// An Undo: who placed the card before, and why it waited.
    former: Option<Former>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Former {
    by: Option<String>,
    not_now: Option<String>,
}

fn stamp(value: impl serde::Serialize) -> String {
    let bytes = serde_json::to_vec(&value).unwrap_or_default();
    let digest = sha2::Sha256::digest(&bytes);
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

impl Stage {
    pub(super) fn stamp(&self) -> String {
        stamp(self)
    }

    /// Order of one stage: card ids and "Not now" marks, not titles or live states.
    pub(super) fn order_stamp(&self) -> String {
        let order: Vec<_> = self.cards.iter().map(|c| (&c.id, &c.not_now)).collect();
        stamp((&self.name, order))
    }

    /// Changes with the stored card, its stage, and the whole order (ids and "Not now" marks) of its stage.
    pub(super) fn revision(&self, at: usize) -> String {
        stamp((self.order_stamp(), &self.cards[at]))
    }
}

impl Road {
    fn find_stage(&self, name: &str) -> Result<usize, String> {
        self.stage(name)
            .or_else(|_| self.stage(&redact_secrets(name)))
    }

    fn undo_revision(&self, from: usize, at: usize, to: usize) -> String {
        let rev = self.stages[from].revision(at);
        if from == to {
            rev
        } else {
            format!("{rev}:{}", self.stages[to].order_stamp())
        }
    }

    /// Undo of an added stage must never remove a stage somebody has since filled.
    pub(super) fn expected<'a>(&self, words: &'a [&'a str]) -> Result<&'a [&'a str], String> {
        let ["--expect", revision, step @ ..] = words else {
            return Ok(words);
        };
        if let ["stage", "rename" | "delete", name, ..] = step {
            let stage = &self.stages[self.stage(name)?];
            return if stage.stamp() == *revision {
                Ok(step)
            } else {
                Err("road changed, read it again".into())
            };
        }
        if let ["place", id, raw] = step {
            let place: Place = serde_json::from_str(raw)
                .map_err(|e| format!("place: {}", redact_secrets(&e.to_string())))?;
            let Ok((s, i)) = self.find(id) else {
                return Err(CHANGED.into());
            };
            let want = if place.former.is_some() {
                let Ok(to) = self.find_stage(&place.stage) else {
                    return Err(CHANGED.into());
                };
                self.undo_revision(s, i, to)
            } else {
                self.stages[s].revision(i)
            };
            return if *revision == want {
                Ok(step)
            } else {
                Err(CHANGED.into())
            };
        }
        let id = match step {
            ["idea", "edit" | "note" | "delete" | "convert", id, ..] => *id,
            _ => *step.get(1).ok_or("name the card after --expect")?,
        };
        match self.find(id) {
            Ok((s, i)) if self.stages[s].revision(i) == *revision => Ok(step),
            _ => Err(CHANGED.into()),
        }
    }

    pub(super) fn place_card(&mut self, id: &str, place: &str) -> Result<(), String> {
        let place: Place = serde_json::from_str(place)
            .map_err(|e| format!("place: {}", redact_secrets(&e.to_string())))?;
        let to = self.find_stage(&place.stage)?;
        let (s, i) = self.find(id)?;
        let mut card = self.stages[s].cards.remove(i);
        match &place.former {
            Some(former) => {
                card.by = former.by.as_deref().map(redact_secrets);
                card.not_now = former.not_now.as_deref().map(redact_secrets);
            }
            None => card.by = Some("user".into()),
        }
        let cards = &mut self.stages[to].cards;
        let at = place_at(cards, &place);
        cards.insert(at, card);
        Ok(())
    }
}

fn place_at(cards: &[Card], place: &Place) -> usize {
    let pos = |id: &String| {
        let id = redact_secrets(id);
        cards.iter().position(|c| c.id == id)
    };
    if place.former.is_none() {
        return place.before.iter().find_map(pos).unwrap_or(cards.len());
    }
    let earliest_before = place.before.iter().filter_map(&pos).min();
    let Some(after) = place.after.as_deref() else {
        return earliest_before.unwrap_or(cards.len());
    };
    let latest_after = after.iter().filter_map(&pos).max().map(|p| p + 1);
    match (latest_after, earliest_before) {
        (Some(low), Some(high)) if low <= high => low,
        (Some(_), Some(_)) => after.iter().find_map(&pos).map_or(0, |p| p + 1),
        (Some(low), None) => low,
        // It stood first: it goes first again, also before a card that came in later.
        (None, Some(_)) if after.is_empty() => 0,
        (None, Some(high)) => high,
        (None, None) => {
            if after.is_empty() {
                0
            } else {
                cards.len()
            }
        }
    }
}
