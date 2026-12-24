//! A call that waits for the owner's answer to its own card. The outcome goes to one place: to the call while it
//! waits, else to the session as a message.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The most one call waits: its answer has to reach the CLI before the CLI gives up.
pub const WAIT_MAX: Duration = Duration::from_secs(45);
/// The wait when the caller names none.
pub const WAIT_DEFAULT: Duration = Duration::from_secs(30);

/// How a card ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The owner said Yes, and what it was for is done.
    Yes,
    /// The owner said No, or nothing ran after a Yes.
    No,
    /// The action was tried once and may have run.
    Unsure,
    /// The card is gone or its action still runs: a message says how it ended.
    Later,
}

impl How {
    pub fn word(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unsure => "unsure",
            Self::Later => "later",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub how: How,
    pub line: String,
}

/// `(home, session, card)`: a call waits at its own session's place, so no other chat can take it or its outcome.
type Key = (PathBuf, String, String);
static WAITING: Mutex<BTreeMap<Key, Option<Outcome>>> = Mutex::new(BTreeMap::new());
static ANSWERED: Condvar = Condvar::new();

fn waiting() -> MutexGuard<'static, BTreeMap<Key, Option<Outcome>>> {
    WAITING.lock().unwrap_or_else(|e| e.into_inner())
}

fn real(home: &Path) -> PathBuf {
    home.canonicalize().unwrap_or_else(|_| home.to_path_buf())
}

fn key(home: &Path, session_id: &str, card_id: &str) -> Key {
    (real(home), session_id.to_string(), card_id.to_string())
}

/// One call's place at a card. Made before the card is looked at, so an answer in between is not lost.
pub struct Place(Option<Key>);

impl Place {
    /// `None` when another call of this session waits for this card already.
    pub fn take(home: &Path, session_id: &str, card_id: &str) -> Option<Self> {
        let key = key(home, session_id, card_id);
        let mut all = waiting();
        if all.contains_key(&key) {
            return None;
        }
        all.insert(key.clone(), None);
        Some(Self(Some(key)))
    }

    /// Waits up to `wait`. After `None` the outcome goes to the session: the place is given up in the same step.
    pub fn wait(mut self, wait: Duration) -> Option<Outcome> {
        let key = self.0.take()?;
        let until = Instant::now() + wait;
        let mut all = waiting();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || all.get(&key).is_none_or(Option::is_some) {
                return all.remove(&key).flatten();
            }
            all = ANSWERED
                .wait_timeout(all, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(key) = &self.0 {
            waiting().remove(key);
        }
    }
}

/// Whether a call of this session waits at the card. A look only: a test that takes the place to find out turns the
/// call away when both come at once.
#[cfg(test)]
pub(crate) fn waits(home: &Path, session_id: &str, card_id: &str) -> bool {
    waiting().contains_key(&key(home, session_id, card_id))
}

/// Gives the outcome to the call of `session_id` that waits for this card. `Err`: nobody waits, so it is the session's.
pub fn hand_over(
    home: &Path,
    session_id: &str,
    card_id: &str,
    outcome: Outcome,
) -> Result<(), Outcome> {
    match waiting().get_mut(&key(home, session_id, card_id)) {
        Some(slot @ None) => {
            *slot = Some(outcome);
            ANSWERED.notify_all();
            Ok(())
        }
        _ => Err(outcome),
    }
}

/// The card is gone: a call that still waits for it has nothing more to wait for. An outcome already given stays.
pub fn close_card(home: &Path, card_id: &str) {
    let home = real(home);
    for (_, slot) in waiting()
        .iter_mut()
        .filter(|((h, _, card), slot)| *h == home && card == card_id && slot.is_none())
    {
        *slot = Some(Outcome {
            how: How::Later,
            line: String::new(),
        });
    }
    ANSWERED.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_session_never_takes_a_place_or_its_outcome() {
        let home = std::env::temp_dir().join("nunchiro-wait-places");
        let yes = || Outcome {
            how: How::Yes,
            line: "lease".into(),
        };
        let other = Place::take(&home, "other", "card").unwrap();
        assert!(
            hand_over(&home, "plain", "card", yes()).is_err(),
            "only the card's own session hears its outcome"
        );
        let plain = Place::take(&home, "plain", "card").expect("its place is free");
        assert!(Place::take(&home, "plain", "card").is_none());
        hand_over(&home, "plain", "card", yes()).unwrap();
        close_card(&home, "card");
        assert_eq!(plain.wait(Duration::from_secs(5)), Some(yes()));
        assert_eq!(
            other.wait(Duration::from_secs(5)).map(|o| o.how),
            Some(How::Later)
        );
    }
}
