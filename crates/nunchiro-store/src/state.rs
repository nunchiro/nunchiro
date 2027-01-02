//! The saved state in memory. A copy shares everything that a save did not change.
use crate::form::Records;
use rusqlite::Connection;
use std::{collections::BTreeMap, sync::Arc};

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The number of the last change. It only rises and belongs to one store id.
    pub n: i64,
    /// How many saves made this state.
    pub saves: i64,
    pub(crate) token: i64,
    pub(crate) records: BTreeMap<String, Arc<BTreeMap<String, Record>>>,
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

    pub(crate) fn numbers(&self) -> (i64, i64, i64) {
        (self.n, self.saves, self.token)
    }
    pub(crate) fn records(db: &Connection) -> rusqlite::Result<Records> {
        let mut records = Records::new();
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
        Ok(records)
    }
    /// Inside one transaction, so that the records belong to the numbers.
    pub(crate) fn load(db: &Connection) -> rusqlite::Result<Self> {
        let records = Self::records(db)?;
        let (n, saves, token) = crate::schema::numbers(db)?;
        Ok(Self {
            n,
            saves,
            token,
            records: records.into_iter().map(|(k, r)| (k, r.into())).collect(),
        })
    }
}
