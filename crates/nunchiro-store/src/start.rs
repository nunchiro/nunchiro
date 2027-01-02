//! The start of the history: what the old files still hold of the words of the owner, of reviews and of assignments.
//! Nothing is invented, so what left the files before is missing here too. Each row has the time that stands beside it.
use crate::{
    facts::{Fact, Whose, Words},
    form::{self, ARCHIVE, Files},
};
use serde_json::Value;
use std::collections::BTreeMap;

const USER: &str = "user";

struct Start {
    facts: Vec<Fact>,
    /// The last task of each id, as `<id>@<created>`. A package names only the id.
    tasks: BTreeMap<String, String>,
}
pub(crate) fn history(files: &Files) -> Result<Vec<Fact>, String> {
    let mut start = Start {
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
    for (name, bytes) in &files.other {
        let id = name.strip_prefix("packages/");
        let id = id.and_then(|n| n.strip_suffix(".json"));
        if let (Some(id), Ok(package)) = (id, serde_json::from_slice(bytes)) {
            start.package(id, &package)?;
        }
    }
    Ok(start.facts)
}
fn items(list: Option<&Value>) -> impl Iterator<Item = &Value> {
    list.and_then(Value::as_array).into_iter().flatten()
}
fn text<'a>(v: &'a Value, field: &str) -> &'a str {
    v[field].as_str().unwrap_or_default()
}

impl Start {
    fn say(&mut self, words: Words) -> Result<(), String> {
        if words.text.is_empty() {
            return Ok(());
        }
        let words = Fact::words(Words {
            who: if words.who.is_empty() {
                "unknown".into()
            } else {
                words.who
            },
            ..words
        })
        .map_err(|e| format!("the words of the old files: {e}"))?;
        // A task can stand in the archive and in the ledger with the same words.
        if !self.facts.contains(&words) {
            self.facts.push(words);
        }
        Ok(())
    }
    fn task(&mut self, task: &Value) -> Result<(), String> {
        let (id, Some(created)) = (text(task, "id"), task["created"].as_u64()) else {
            return Ok(());
        };
        let key = format!("{id}@{created}");
        self.tasks.insert(id.into(), key.clone());
        let words = |part: &str, v: &Value| Words {
            at: v["at"].as_i64().unwrap_or(0),
            who: USER.into(),
            session: None,
            whose: Whose::Owner,
            kind: "task".into(),
            key: key.clone(),
            part: part.into(),
            text: text(v, "text").into(),
            heard: true,
            outside: v
                .get("outside")
                .filter(|o| !o.is_null())
                .map(Value::to_string),
        };
        for part in ["goal", "now", "next"] {
            let line = &task["lines"][part];
            if text(line, "by") == USER {
                self.say(words(part, line))?;
            }
        }
        for note in items(task.get("notes")).filter(|n| text(n, "by") == USER) {
            let answer = text(note, "role") == "answer";
            self.say(words(if answer { "answer" } else { "note" }, note))?;
        }
        for told in items(task.get("told")) {
            let session = told["session"].as_str().filter(|s| !s.is_empty());
            let session = session.map(Into::into);
            self.say(Words {
                session,
                ..words("told", told)
            })?;
        }
        let review = &task["review"];
        if review.is_object() {
            self.event("review", &key, review)?;
            let pass = review["pass"].as_bool().unwrap_or_default();
            self.say(Words {
                who: text(review, "by").into(),
                whose: Whose::Review,
                text: text(review, "note").into(),
                ..words(if pass { "pass" } else { "changes" }, review)
            })?;
        }
        for seat in items(task.get("seats")) {
            self.event("worker", &key, seat)?;
        }
        Ok(())
    }
    fn event(&mut self, kind: &str, key: &str, facts: &Value) -> Result<(), String> {
        let event = Fact::event(kind, key, facts);
        let event = event.map_err(|e| format!("the steps of the old files: {e}"))?;
        self.facts.push(event);
        Ok(())
    }
    fn package(&mut self, id: &str, package: &Value) -> Result<(), String> {
        let key = self.tasks.get(id).cloned().unwrap_or_else(|| id.into());
        let words = |part: &str, v: &Value, by: &Value| Words {
            at: by["at"].as_i64().unwrap_or(0),
            who: text(by, "by").into(),
            session: None,
            whose: Whose::Owner,
            kind: "task".into(),
            key: key.clone(),
            part: part.into(),
            text: text(v, "text").into(),
            heard: true,
            outside: None,
        };
        for quote in items(package.get("excerpt")) {
            // `by` is who wrote the quote down; the words are of `who`.
            self.say(Words {
                who: text(quote, "who").into(),
                heard: quote["heard"].as_bool().unwrap_or_default(),
                ..words("quote", quote, quote)
            })?;
        }
        let background = &package["background"];
        if text(background, "by") == "the user" {
            self.say(words("background", background, background))?;
        }
        for see in items(package.get("see")).filter(|s| s["approved"].is_object()) {
            self.say(words("approved", see, &see["approved"]))?;
        }
        for link in items(package.get("links")).filter(|l| l["approved"].is_object()) {
            self.say(Words {
                text: text(link, "target").into(),
                ..words("approved", link, &link["approved"])
            })?;
        }
        Ok(())
    }
}
