//! The words of the user and of reviews, whole. The card keeps them shortened; on a home with the task database the
//! history keeps them for good, in the save of the change that they belong to.
use super::{Ledger, Link, Review, Task, redact, review};
use crate::{
    database::{self, save::Step},
    team::Source,
};
use nunchiro_store::{Store, Whose, Words};
use serde_json::json;
use std::collections::HashMap;

/// A save has a limit, and a text is never cut in silence.
const MOST: usize = 1 << 20;

/// What one change brings to the history, as it was written. The save masks each row that it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    Words(Words),
    Step(Step),
}

/// The one mask of each text that the tasks and the history keep: secrets go, also a password in an address. Trap: the
/// mask reads a value on the line of its key only. When the one line masks more, the breaks go.
pub(crate) fn masked(raw: &str) -> String {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (kept, joined) = (review::masked(raw), review::masked(&flat(raw)));
    if flat(&kept) == joined { kept } else { joined }
}
fn cut(raw: &str) -> String {
    redact::shown(raw).trim().into()
}
/// As the history holds it.
fn whole(raw: &str) -> String {
    masked(&cut(raw))
}
pub(super) fn ready(said: Vec<Said>) -> Result<(Vec<Words>, Vec<Step>), String> {
    let (mut words, mut steps) = (vec![], vec![]);
    for said in said {
        match said {
            Said::Step(step) => steps.push(step),
            Said::Words(w) => {
                let text = cut(&w.text);
                if text.len() > MOST {
                    return Err(format!(
                        "a text has {} bytes, and at most {MOST} are kept: put it into a file and name the file",
                        text.len()
                    ));
                }
                if !text.is_empty() {
                    words.push(Words { text, ..w });
                }
            }
        }
    }
    Ok((words, steps))
}
/// What the app knows of the agents and the pull requests that `tasks` got since `before`.
pub(super) fn joined(db: &Store, before: &HashMap<String, Task>, tasks: &[Task]) -> Vec<Step> {
    let mut all = vec![];
    for t in tasks {
        let old = before.get(&t.id).filter(|b| b.created == t.created);
        let had = |session: &str| old.is_some_and(|b| b.seats.iter().any(|s| s.session == session));
        for seat in t.seats.iter().filter(|s| !had(&s.session)) {
            let runs = super::steps::known_run(db, &seat.session).into_iter();
            all.extend(runs.map(|run| ("worker".into(), t.history_key(), run)));
        }
        let pulls = |t: &Task| -> Vec<(String, u32)> {
            let pull = |l: &Link| match l {
                Link::Pr { repo, number, .. } => Some((repo.to_lowercase(), *number)),
                _ => None,
            };
            t.links.iter().filter_map(pull).collect()
        };
        let had = old.map(pulls).unwrap_or_default();
        for (repo, number) in pulls(t).into_iter().filter(|l| !had.contains(l)) {
            let key = t.history_key();
            let merge = super::steps::known_merge(db, &key, &repo, number.into());
            all.extend(merge.map(|merge| ("merge".into(), key, merge)));
        }
    }
    all
}

/// Of the user. The text comes last.
fn words(key: &str, at: u64, part: &str) -> Words {
    Words {
        at: at as i64,
        who: "user".into(),
        session: None,
        whose: Whose::Owner,
        kind: "task".into(),
        key: key.into(),
        part: part.into(),
        text: String::new(),
        heard: true,
        outside: None,
    }
}

impl Ledger {
    /// Whether `raw`, which looks like `shown` on the card, was said before. The card is shortened, so two long texts
    /// can look the same there; with the old files nothing else is known.
    pub(super) fn said_before(
        &self,
        key: &str,
        (part, session): (&str, Option<&str>),
        (raw, shown): (&str, &str),
        since: u64,
    ) -> Result<bool, String> {
        let Some(db) = database::of(self.home())? else {
            return Ok(true);
        };
        let text = whole(raw);
        if text.split_whitespace().eq(shown.split_whitespace()) {
            return Ok(true);
        }
        let session = session.map(Into::into);
        db.has_words(&Words {
            text,
            session,
            ..words(key, since, part)
        })
    }
}

impl Task {
    pub(super) fn history_key(&self) -> String {
        format!("{}@{}", self.id, self.created)
    }
    fn words(&self, at: u64, part: &str) -> Words {
        words(&self.history_key(), at, part)
    }
    fn say(&mut self, raw: &str, words: Words) {
        let text = raw.into();
        self.said.push(Said::Words(Words { text, ..words }));
    }
    /// A step that no field of the task shows.
    pub(super) fn step(&mut self, kind: &str, facts: serde_json::Value) {
        let step = (kind.into(), self.history_key(), facts);
        self.said.push(Said::Step(step));
    }
    /// The user wrote `raw` on the card: a note or one of its lines.
    pub(super) fn user_wrote(&mut self, at: u64, part: &str, raw: &str) {
        self.say(raw, self.words(at, part));
    }
    pub(super) fn user_told(&mut self, at: u64, session: &str, raw: &str) {
        let session = Some(session.into());
        self.say(
            raw,
            Words {
                session,
                ..self.words(at, "told")
            },
        );
    }
    /// The question is of `ask.by`, and so is the text of an option. Of the user is only what the user chose
    /// (`choice`) or wrote.
    pub(super) fn user_answered(
        &mut self,
        ask: &super::Ask,
        (raw, choice): (&str, Option<&str>),
        at: u64,
        outside: Option<Source>,
    ) {
        if whole(raw).is_empty() {
            return;
        }
        let outside = outside.and_then(|o| serde_json::to_string(&o).ok());
        let user = |t: &Self, part: &str| Words {
            session: Some(ask.by.clone()),
            outside: outside.clone(),
            ..t.words(at, part)
        };
        let agent = |t: &Self, part: &str| Words {
            who: ask.by.clone(),
            heard: false,
            outside: outside.clone(),
            ..t.words(ask.at, part)
        };
        self.say(&ask.text, agent(self, "question"));
        match choice {
            Some(choice) => {
                if ask.options.iter().any(|option| option == raw) {
                    self.say(raw, agent(self, "option"));
                }
                self.say(choice, user(self, "choice"));
            }
            None => self.say(raw, user(self, "answer")),
        }
        let answer = choice.unwrap_or("own words");
        self.step(
            "answer",
            json!({"ask": ask.id, "by": ask.by, "asked_at": ask.at, "at": at, "answer": answer}),
        );
    }
    /// The user said no to a merge of `revision`, with words or without.
    pub(super) fn merge_refused(&mut self, revision: &str, raw: &str, at: u64) {
        self.say(raw, self.words(at, "merge refused"));
        let facts =
            json!({"revision": revision, "by": "user", "at": at, "reason": super::line(raw, 500)});
        self.step("merge refused", facts);
    }
    /// Before its note is shortened.
    pub(super) fn reviewed(&mut self, review: &Review) {
        let part = if review.pass { "pass" } else { "changes" };
        let words = Words {
            who: review.by.clone(),
            session: (review.by != "user").then(|| review.by.clone()),
            whose: Whose::Review,
            ..self.words(review.at, part)
        };
        self.say(&review.note, words);
    }
}
