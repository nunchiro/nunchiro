//! The start of the history: what the old files still hold of the words of the owner, of reviews and of assignments.
//! Nothing is invented, so what left the files before is missing here too. Each row has the time that stands beside it.
use crate::{
    facts::{Fact, Mask, Whose, Words},
    form::{self, ARCHIVE, Files},
    state::State,
};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) const USER: &str = "user";

struct Start {
    mask: Mask,
    facts: Vec<Fact>,
    /// The last task of each id, as `<id>@<created>`. A package names only the id.
    tasks: BTreeMap<String, String>,
}
pub(crate) fn history(files: &Files, state: &State, mask: Mask) -> Result<Vec<Fact>, String> {
    let mut start = Start {
        mask,
        facts: vec![],
        tasks: BTreeMap::new(),
    };
    let archive = files.other.get(ARCHIVE).map_or(&[][..], Vec::as_slice);
    for (_, line) in form::archived(archive) {
        start.task(&line.unwrap_or_default().into())?;
    }
    let tasks = files.docs.get("ledger.json").and_then(|l| l.get("tasks"));
    for task in items(tasks) {
        start.task(task)?;
    }
    // The words of a deleted card stand only in its copy for Undo, which goes. An Undo of a Done card brings them back to
    // the card alone, because it has no task any more.
    let list = |name| items(files.docs.get("board.json").and_then(|b| b.get(name)));
    let cards = list("manual").chain(list("deleted").map(|d| &d["card"]));
    for card in cards {
        let (id, words) = (text(card, "id"), &card["words"]);
        let key = start.tasks.get(id).cloned().unwrap_or_else(|| id.into());
        start.card(&key, &words[0], &words[1])?;
    }
    for (name, bytes) in &files.other {
        let id = name.strip_prefix("packages/");
        let id = id.and_then(|n| n.strip_suffix(".json"));
        if let (Some(id), Ok(package)) = (id, serde_json::from_slice(bytes)) {
            start.package(id, &package)?;
        }
    }
    for (project, road) in state.list("road") {
        let road = serde_json::from_str(&road.body).unwrap_or_default();
        let mut words = plan(project, &road).into_iter();
        words.try_for_each(|(_, w)| start.say(w))?;
    }
    Ok(start.facts)
}
pub(crate) fn items(list: Option<&Value>) -> impl Iterator<Item = &Value> {
    list.and_then(Value::as_array).into_iter().flatten()
}
pub(crate) fn text<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or_default()
}

pub(crate) fn named(words: Words) -> Words {
    let who = Some(words.who).filter(|who| !who.is_empty());
    let who = who.unwrap_or_else(|| "unknown".into());
    Words { who, ..words }
}
/// Words of the user as a task holds them.
pub(crate) fn own(key: &str, part: &str, v: &Value) -> Words {
    let outside = v.get("outside").filter(|o| !o.is_null());
    Words {
        at: v["at"].as_i64().unwrap_or(0),
        who: USER.into(),
        session: None,
        whose: Whose::Owner,
        kind: "task".into(),
        key: key.into(),
        part: part.into(),
        text: text(v, "text").into(),
        heard: true,
        outside: outside.map(Value::to_string),
    }
}

impl Start {
    fn say(&mut self, words: Words) -> Result<(), String> {
        if words.text.is_empty() {
            return Ok(());
        }
        let words = Fact::words(named(words));
        self.once(words.map_err(|e| format!("the words of the old files: {e}"))?);
        Ok(())
    }
    /// A task can stand in the archive and in the ledger with the same words and steps.
    fn once(&mut self, fact: Fact) {
        let fact = fact.masked(self.mask);
        if !self.facts.contains(&fact) {
            self.facts.push(fact);
        }
    }
    /// The words of the user in the lines and the notes of a card.
    fn card(&mut self, key: &str, lines: &Value, notes: &Value) -> Result<(), String> {
        for part in ["goal", "now", "next"] {
            let line = &lines[part];
            if text(line, "by") == USER {
                self.say(own(key, part, line))?;
            }
        }
        for note in items(Some(notes)).filter(|n| text(n, "by") == USER) {
            let answer = text(note, "role") == "answer";
            let words = own(
                key,
                if answer {
                    "question and answer"
                } else {
                    "note"
                },
                note,
            );
            // The file holds both in one shortened text, and the question is of somebody else.
            let heard = !answer;
            self.say(Words { heard, ..words })?;
        }
        Ok(())
    }
    fn task(&mut self, task: &Value) -> Result<(), String> {
        let (id, Some(created)) = (text(task, "id"), task["created"].as_u64()) else {
            return Ok(());
        };
        if id.is_empty() {
            return Ok(());
        }
        let key = format!("{id}@{created}");
        self.tasks.insert(id.into(), key.clone());
        self.card(&key, &task["lines"], &task["notes"])?;
        for told in items(task.get("told")) {
            let session = told["session"].as_str().filter(|s| !s.is_empty());
            let session = session.map(Into::into);
            self.say(Words {
                session,
                ..own(&key, "told", told)
            })?;
        }
        let review = &task["review"];
        if review.is_object() {
            self.event("review", &key, review)?;
            let pass = review["pass"].as_bool().unwrap_or_default();
            let by = text(review, "by");
            let seat = items(task.get("seats")).any(|s| !by.is_empty() && text(s, "session") == by);
            self.say(Words {
                who: by.into(),
                session: seat.then(|| by.into()),
                whose: Whose::Review,
                text: text(review, "note").into(),
                ..own(&key, if pass { "pass" } else { "changes" }, review)
            })?;
        }
        for seat in items(task.get("seats")) {
            self.event("worker", &key, seat)?;
        }
        Ok(())
    }
    fn event(&mut self, kind: &str, key: &str, facts: &Value) -> Result<(), String> {
        let event = Fact::event(kind, key, facts);
        self.once(event.map_err(|e| format!("the steps of the old files: {e}"))?);
        Ok(())
    }
    fn package(&mut self, id: &str, package: &Value) -> Result<(), String> {
        let key = self.tasks.get(id).cloned().unwrap_or_else(|| id.into());
        let mut words = self::package(&key, package).into_iter();
        words.try_for_each(|w| self.say(w))
    }
}

/// The words of the user in a package: quotes, the background and what the user approved.
pub(crate) fn package(key: &str, package: &Value) -> Vec<Words> {
    let words = |part: &str, v: &Value, by: &Value| Words {
        at: by["at"].as_i64().unwrap_or(0),
        who: text(by, "by").into(),
        ..own(key, part, v)
    };
    let mut all = vec![];
    for quote in items(package.get("excerpt")) {
        // Without the mark, `who` is what the writer of the quote claims.
        let heard = quote["heard"].as_bool().unwrap_or_default();
        let who = if heard { USER } else { text(quote, "who") };
        all.push(Words {
            who: who.into(),
            heard,
            ..words("quote", quote, quote)
        });
    }
    let background = &package["background"];
    // A session can have these names too, so the row keeps the name and says that nobody checked it.
    if matches!(text(background, "by"), USER | "the user") {
        all.push(Words {
            heard: false,
            ..words("background", background, background)
        });
    }
    for see in items(package.get("see")).filter(|s| s["approved"].is_object()) {
        all.push(words("approved", see, &see["approved"]));
    }
    for link in items(package.get("links")).filter(|l| l["approved"].is_object()) {
        all.push(Words {
            text: text(link, "target").into(),
            ..words("approved", link, &link["approved"])
        });
    }
    all
}
/// The goals and the ideas with their notes, each with the name of its stage or the id of the idea. A plan holds no time
/// and no writer, so nobody checked it.
pub(crate) fn plan(project: &str, plan: &Value) -> Vec<(String, Words)> {
    let words = |part: &str, v: &Value, field: &str| Words {
        kind: "road".into(),
        text: text(v, field).into(),
        heard: false,
        ..own(project, part, &Value::Null)
    };
    let mut all = vec![];
    for stage in items(plan.get("stages")) {
        all.push((text(stage, "name").into(), words("goal", stage, "goal")));
        // A card of a task has the title of the task.
        for idea in items(stage.get("cards")).filter(|c| text(c, "id").starts_with('i')) {
            let id = text(idea, "id");
            all.push((id.into(), words("idea", idea, "title")));
            all.push((id.into(), words("idea note", idea, "note")));
        }
    }
    all
}
