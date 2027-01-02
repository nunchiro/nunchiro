//! What stays for good: the words of the owner and of reviews, and the key steps that are no record of their own.
use crate::save::{BODY, short};
use rusqlite::{Connection, params};
use serde_json::Value;

/// Takes the secrets out of a text. The app gives it: this crate knows no secrets. It may see its own result again.
pub type Mask = fn(&str) -> String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Owner,
    Review,
}
/// One text, never shortened for a display. The save masks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    /// Unix milliseconds.
    pub at: i64,
    pub who: String,
    /// The session that they were said in or to.
    pub session: Option<String>,
    pub whose: Whose,
    /// What they belong to: `task` with `<id>@<created>`, or the kind and key of a record.
    pub kind: String,
    pub key: String,
    /// What it was: `note`, `answer`, `told`, `quote`, `approved`, `pass`, `changes` and so on.
    pub part: String,
    pub text: String,
    /// The app itself heard them; else an agent quoted them.
    pub heard: bool,
    /// The mark "read from outside" as JSON.
    pub outside: Option<String>,
}
/// Masks each text in a JSON value. The names of its fields stay.
pub(crate) fn clean(v: &mut Value, mask: Mask) {
    match v {
        Value::String(text) => *text = mask(text),
        Value::Array(all) => all.iter_mut().for_each(|v| clean(v, mask)),
        Value::Object(all) => all.values_mut().for_each(|v| clean(v, mask)),
        _ => {}
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fact {
    Words(Words),
    /// Kind, key and what is known as JSON.
    Event(String, String, String),
}
impl Fact {
    /// Every text that a row holds, also a name. What only joins rows stays: kind, key, part and session.
    pub fn masked(self, mask: Mask) -> Self {
        let json = |text: &str| {
            let mut v = serde_json::from_str(text).unwrap_or_else(|_| Value::from(text));
            clean(&mut v, mask);
            v.to_string()
        };
        match self {
            Self::Event(kind, key, facts) => Self::Event(kind, key, json(&facts)),
            Self::Words(w) => Self::Words(Words {
                who: mask(&w.who),
                text: mask(&w.text),
                outside: w.outside.as_deref().map(json),
                ..w
            }),
        }
    }
    pub fn event(kind: &str, key: &str, facts: &Value) -> Result<Self, String> {
        let facts = facts.to_string();
        short("a kind", kind, 64)?;
        short("a key", key, 1024)?;
        short("an event", &facts, BODY)?;
        Ok(Self::Event(kind.into(), key.into(), facts))
    }
    pub fn words(w: Words) -> Result<Self, String> {
        short("who", &w.who, 256)?;
        short("a kind", &w.kind, 64)?;
        short("a key", &w.key, 1024)?;
        short("a part", &w.part, 64)?;
        short("a text", &w.text, BODY)?;
        for (what, text) in [("a session", &w.session), ("a source", &w.outside)] {
            text.as_ref().map_or(Ok(()), |t| short(what, t, 4096))?;
        }
        Ok(Self::Words(w))
    }
    pub fn bytes(&self) -> usize {
        match self {
            Self::Words(w) => w.text.len() + w.outside.as_ref().map_or(0, String::len),
            Self::Event(_, _, facts) => facts.len(),
        }
    }
    pub fn write(&self, t: &Connection, n: i64, save: i64) -> rusqlite::Result<()> {
        match self {
            Self::Event(kind, key, facts) => t.execute(
                "INSERT INTO change VALUES (?1, ?2, ?3, ?4, NULL, ?5, 1)",
                params![n, save, kind, key, facts],
            )?,
            Self::Words(w) => {
                let whose = match w.whose {
                    Whose::Owner => "owner",
                    Whose::Review => "review",
                };
                t.execute(
                    "INSERT INTO words VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        n, save, w.at, w.who, w.session, whose, w.kind, w.key, w.part, w.text,
                        w.heard, w.outside
                    ],
                )?
            }
        };
        Ok(())
    }
    /// Every row of both tables that stays for good, with its number and save.
    pub fn all(db: &Connection) -> rusqlite::Result<Vec<(i64, i64, Self)>> {
        let mut all = vec![];
        let mut sql = db.prepare("SELECT n, save, kind, key, now FROM change WHERE stays = 1")?;
        let mut rows = sql.query([])?;
        while let Some(r) = rows.next()? {
            let step = Self::Event(r.get(2)?, r.get(3)?, r.get(4)?);
            all.push((r.get(0)?, r.get(1)?, step));
        }
        let mut sql = db.prepare(
            "SELECT n, at, who, session, whose = 'owner', kind, key, part, text, heard, outside, save FROM words",
        )?;
        let mut rows = sql.query([])?;
        while let Some(r) = rows.next()? {
            let owner: bool = r.get(4)?;
            let words = Words {
                at: r.get(1)?,
                who: r.get(2)?,
                session: r.get(3)?,
                whose: if owner { Whose::Owner } else { Whose::Review },
                kind: r.get(5)?,
                key: r.get(6)?,
                part: r.get(7)?,
                text: r.get(8)?,
                heard: r.get(9)?,
                outside: r.get(10)?,
            };
            all.push((r.get(0)?, r.get(11)?, Self::Words(words)));
        }
        all.sort_by_key(|(n, ..)| *n);
        Ok(all)
    }
}
