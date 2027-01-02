//! The saved state in memory. A copy shares everything that a save did not change.
use crate::{form::Projects, schema};
use rusqlite::{Connection, params};
use std::{collections::BTreeMap, sync::Arc};

/// From `complete_from` to the head each number stands once, as a change or as words, none is higher, and each change has the
/// row of its save. Below that the limits of the history took rows away.
const HISTORY: &str = "
WITH m AS (SELECT (SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'head') AS head,
    (SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'save') AS saves,
    (SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'complete_from') AS first),
  given AS (SELECT n FROM change UNION ALL SELECT n FROM words)
SELECT (SELECT count(*) FROM given WHERE n >= first) = head - first + 1
  AND (SELECT count(*) = count(DISTINCT n) AND coalesce(max(n), 0) <= head FROM given)
  AND NOT EXISTS (SELECT 1 FROM record WHERE n > head)
  AND NOT EXISTS (SELECT 1 FROM change c JOIN record r USING (kind, key) WHERE c.n > r.n)
  AND NOT EXISTS (SELECT 1 FROM change WHERE save NOT IN (SELECT id FROM save))
  AND NOT EXISTS (SELECT 1 FROM save WHERE id > saves) FROM m";

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Its place in the list that it came from.
    pub place: i64,
    pub project: Option<String>,
    /// JSON as the caller wrote it, so that fields unknown to this version stay.
    pub body: Arc<str>,
    /// The number of its last change.
    pub n: i64,
}
/// Bytes of an old file as they came, without their line end.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// `ok`, `damaged` (no JSON object), or `unknown`: a readable file, but nobody knows what it belongs to.
    pub why: String,
    /// It had a line end.
    pub ends: bool,
    pub project: Option<String>,
    pub bytes: Vec<u8>,
}
/// Promised and not sent yet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Send {
    /// They go out in the order in which they came.
    pub place: i64,
    pub kind: String,
    pub dest: String,
    pub body: String,
    pub due: i64,
    /// After a restore nothing is sent by itself.
    pub held: bool,
}
impl Send {
    pub fn write(&self, t: &Connection, id: &str, save: i64) -> rusqlite::Result<()> {
        let state = if self.held { "held" } else { "waiting" };
        let sql = "INSERT OR REPLACE INTO to_send VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
        let all = params![
            id, self.place, self.kind, self.dest, self.body, self.due, state, save
        ];
        t.execute(sql, all).map(drop)
    }
}
pub(crate) type Kind = BTreeMap<String, Record>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The number of the last change. It only rises and belongs to one store id.
    pub n: i64,
    /// How many saves made this state.
    pub saves: i64,
    pub(crate) token: i64,
    pub(crate) records: BTreeMap<String, Arc<Kind>>,
    pub(crate) projects: Arc<Projects>,
    pub(crate) sends: Arc<BTreeMap<String, Send>>,
    /// By file and place. Only the import writes them.
    pub(crate) lines: Arc<BTreeMap<(String, i64), Line>>,
}

impl State {
    pub fn get(&self, kind: &str, key: &str) -> Option<&Record> {
        self.records.get(kind)?.get(key)
    }
    /// Every record of a kind in the order of its list.
    pub fn list(&self, kind: &str) -> Vec<(&str, &Record)> {
        let all = self.records.get(kind).into_iter().flat_map(|r| r.iter());
        let mut all: Vec<_> = all.map(|(k, r)| (k.as_str(), r)).collect();
        all.sort_by_key(|(_, r)| r.place);
        all
    }
    pub fn lines(&self, source: &str) -> Vec<&Line> {
        let all = self.lines.range((source.to_string(), i64::MIN)..);
        let all = all.take_while(|((file, _), _)| file == source);
        all.map(|(_, line)| line).collect()
    }

    pub(crate) fn set(&mut self, kind: &str, key: &str, new: Option<Record>) -> Option<Record> {
        let all = Arc::make_mut(self.records.entry(kind.into()).or_default());
        let old = match new {
            Some(r) => all.insert(key.into(), r),
            None => all.remove(key),
        };
        // As after a restart: a kind without a record is not there.
        if all.is_empty() {
            self.records.remove(kind);
        }
        old
    }
    pub(crate) fn numbers(&self) -> (i64, i64, i64) {
        (self.n, self.saves, self.token)
    }
    /// The one check of a start and of a copy, with the id of the store: what passes here opens. Inside one transaction.
    pub(crate) fn checked(db: &Connection) -> Result<(String, Self), String> {
        schema::healthy(db)?;
        let sql = |e| schema::plain("the task database cannot be opened", &e);
        let strays = db.prepare("PRAGMA foreign_key_check");
        if strays.and_then(|mut s| s.exists([])).map_err(sql)? {
            return Err("the task database names a project that it does not hold".into());
        }
        let found = (schema::id(db).map_err(sql)?, Self::load(db).map_err(sql)?);
        if !db.query_row(HISTORY, [], |r| r.get(0)).map_err(sql)? {
            return Err("the numbers of the history of the task database do not fit".into());
        }
        Ok(found)
    }
    /// Inside one transaction, so that the records belong to the numbers.
    pub(crate) fn load(db: &Connection) -> rusqlite::Result<Self> {
        let mut records: BTreeMap<String, Kind> = BTreeMap::new();
        let mut rows = db.prepare("SELECT kind, key, place, project, body, n FROM record")?;
        let mut rows = rows.query([])?;
        while let Some(r) = rows.next()? {
            let record = Record {
                place: r.get(2)?,
                project: r.get(3)?,
                body: r.get::<_, String>(4)?.into(),
                n: r.get(5)?,
            };
            let kind = records.entry(r.get(0)?).or_default();
            kind.insert(r.get(1)?, record);
        }
        let mut sql = db.prepare("SELECT source, place, why, ends, project, bytes FROM line")?;
        let lines = sql.query_map([], |r| {
            let line = Line {
                why: r.get(2)?,
                ends: r.get(3)?,
                project: r.get(4)?,
                bytes: r.get(5)?,
            };
            Ok(((r.get(0)?, r.get(1)?), line))
        })?;
        let lines: BTreeMap<_, _> = lines.collect::<Result<_, _>>()?;
        let mut sql =
            db.prepare("SELECT id, place, kind, dest, body, due, state = 'held' FROM to_send")?;
        let sends = sql.query_map([], |r| {
            let send = Send {
                place: r.get(1)?,
                kind: r.get(2)?,
                dest: r.get(3)?,
                body: r.get(4)?,
                due: r.get(5)?,
                held: r.get(6)?,
            };
            Ok((r.get(0)?, send))
        })?;
        let sends: BTreeMap<_, _> = sends.collect::<Result<_, _>>()?;
        let (n, saves, token) = crate::schema::numbers(db)?;
        Ok(Self {
            n,
            saves,
            token,
            records: records.into_iter().map(|(k, r)| (k, r.into())).collect(),
            projects: Projects::load(db)?.into(),
            sends: sends.into(),
            lines: lines.into(),
        })
    }
}
