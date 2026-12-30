//! A step on one card can say which card its sender saw, and an Undo can bring back the former entry.
use super::{Road, Stage};
use crate::ledger::redact_secrets;
use sha2::Digest;

const CHANGED: &str = "Somebody changed this card. Look again."; // the window translates this line

/// Where a card goes. `before`: the cards that followed that place, nearest first; with none of them left, the end.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    stage: String,
    #[serde(default)]
    before: Vec<String>,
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

    /// Changes with the stored card, its stage and the card before it: a new order in the stage counts too.
    pub(super) fn revision(&self, at: usize) -> String {
        let before = at.checked_sub(1).map(|i| &self.cards[i].id);
        stamp((&self.name, before, &self.cards[at]))
    }
}

impl Road {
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
        let id = step.get(1).ok_or("name the card after --expect")?;
        match self.find(id) {
            Ok((s, i)) if self.stages[s].revision(i) == *revision => Ok(step),
            _ => Err(CHANGED.into()),
        }
    }

    pub(super) fn place_card(&mut self, id: &str, place: &str) -> Result<(), String> {
        let place: Place = serde_json::from_str(place)
            .map_err(|e| format!("place: {}", redact_secrets(&e.to_string())))?;
        let to = self.stage(&redact_secrets(&place.stage))?;
        let (s, i) = self.find(id)?;
        let mut card = self.stages[s].cards.remove(i);
        match place.former {
            Some(former) => {
                card.by = former.by.as_deref().map(redact_secrets);
                card.not_now = former.not_now.as_deref().map(redact_secrets);
            }
            None => card.by = Some("user".into()),
        }
        let cards = &mut self.stages[to].cards;
        let next = |id: &String| {
            let id = redact_secrets(id);
            cards.iter().position(|c| c.id == id)
        };
        let at = place.before.iter().find_map(next).unwrap_or(cards.len());
        cards.insert(at, card);
        Ok(())
    }
}
