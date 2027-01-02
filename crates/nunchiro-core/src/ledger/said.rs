//! The words of the user and of reviews, whole. The card keeps them shortened; on a home with the task database the
//! history keeps them for good, in the save of the change that they belong to.
use super::{Review, Task, redact, review};
use crate::team::Source;
use nunchiro_store::{Whose, Words};

/// A longer text is cut: a save has a limit, and a refused save would lose the change as well.
const MOST: usize = 1 << 20;

/// Masked as on the card, with its lines.
fn whole(raw: &str) -> String {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = redact::shown(raw);
    let (kept, joined) = (review::masked(shown.trim()), review::masked(&flat(&shown)));
    // Trap: the mask reads a value on the line of its key only. When the one line masks more, the breaks go.
    let text = if flat(&kept) == joined { kept } else { joined };
    match text.char_indices().find(|(at, _)| *at >= MOST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

impl Task {
    fn say(&mut self, at: u64, part: &str, raw: &str) -> Option<&mut Words> {
        let text = whole(raw);
        if text.is_empty() {
            return None;
        }
        self.said.push(Words {
            at: at as i64,
            who: "user".into(),
            session: None,
            whose: Whose::Owner,
            kind: "task".into(),
            key: format!("{}@{}", self.id, self.created),
            part: part.into(),
            text,
            heard: true,
            outside: None,
        });
        self.said.last_mut()
    }
    /// The user wrote `raw` on the card: a note or one of its lines.
    pub(super) fn user_wrote(&mut self, at: u64, part: &str, raw: &str) {
        self.say(at, part, raw);
    }
    pub(super) fn user_told(&mut self, at: u64, session: &str, raw: &str) {
        if let Some(words) = self.say(at, "told", raw) {
            words.session = Some(session.into());
        }
    }
    /// The question is of `ask.by`, so it has a row of its own before the answer, which says who asked.
    pub(super) fn user_answered(
        &mut self,
        ask: &super::Ask,
        raw: &str,
        at: u64,
        outside: Option<Source>,
    ) {
        if whole(raw).is_empty() {
            return;
        }
        let outside = outside.and_then(|o| serde_json::to_string(&o).ok());
        if let Some(words) = self.say(at, "question", &ask.text) {
            words.who.clone_from(&ask.by);
            words.heard = false;
            words.outside.clone_from(&outside);
        }
        if let Some(words) = self.say(at, "answer", raw) {
            words.session = Some(ask.by.clone());
            words.outside = outside;
        }
    }
    /// Before its note is shortened.
    pub(super) fn reviewed(&mut self, review: &Review) {
        let part = if review.pass { "pass" } else { "changes" };
        if let Some(words) = self.say(review.at, part, &review.note) {
            words.who.clone_from(&review.by);
            words.session = (review.by != "user").then(|| review.by.clone());
            words.whose = Whose::Review;
        }
    }
}
