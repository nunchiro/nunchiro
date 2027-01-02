//! One save: collect the edits in memory, count the space, write, COMMIT, publish.
use crate::{
    schema,
    state::{Record, State},
};
use rusqlite::{Connection, ErrorCode, Transaction, TransactionBehavior, params};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, RwLock},
    thread::ThreadId,
    time::{SystemTime, UNIX_EPOCH},
};

/// From here the log is emptied before the next save.
const LOG_SOFT: u64 = 16 << 20;
/// The log never grows over this: a save that could pass it is not made.
const LOG_HARD: u64 = 64 << 20;
/// A page with its frame in the log.
const FRAME: u64 = 4096 + 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Started {
    Button,
    Command,
    Schedule,
    Rule,
    Unknown,
}
/// Who changed something, and what made them: it stands in each history row of the save.
#[derive(Clone, Debug)]
pub struct Cause {
    pub who: String,
    pub started: Started,
    /// A question, a rule or a note, never an invented reason.
    pub why: Option<String>,
    /// The build that saved.
    pub app: String,
}

#[derive(Debug, PartialEq)]
pub enum SaveError {
    /// The caller's own error, or the error of an inner step that the caller did not pass on.
    Refused(String),
    /// A save inside a save: pass the open `Tx` on instead.
    Nested,
    /// Certain: nothing changed.
    NotSaved(String),
    /// It may stand on the disk or not. The next save finds out before it does anything.
    Unclear(String),
    /// Another program changed the file. Nothing more is saved until it is opened again.
    Closed(String),
}

type Key = (String, String);
/// The edits of one save. They stay in memory until the whole closure has succeeded; only it sees them.
pub struct Tx<'a> {
    head: &'a State,
    records: BTreeMap<Key, Option<Record>>,
    failed: Option<String>,
}
impl Tx<'_> {
    pub fn get(&self, kind: &str, key: &str) -> Option<&Record> {
        match self.records.get(&(kind.into(), key.into())) {
            Some(edited) => edited.as_ref(),
            None => self.head.get(kind, key),
        }
    }
    pub fn put(
        &mut self,
        kind: &str,
        key: &str,
        place: i64,
        project: Option<&str>,
        body: String,
    ) -> Result<(), String> {
        serde_json::from_str::<serde::de::IgnoredAny>(&body)
            .map_err(|e| format!("{kind} {key}: {e}"))?;
        let record = Record {
            place,
            project: project.map(Into::into),
            body: body.into(),
            n: 0,
        };
        self.records.insert((kind.into(), key.into()), Some(record));
        Ok(())
    }
    pub fn remove(&mut self, kind: &str, key: &str) {
        self.records.insert((kind.into(), key.into()), None);
    }
    /// An inner step. Its error ends the whole save, also when the caller goes on.
    pub fn step<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let out = f(self);
        if let Err(e) = &out {
            self.failed.get_or_insert_with(|| e.clone());
        }
        out
    }
}

struct Plan {
    /// In the order of their numbers; none: removed.
    changes: Vec<(Key, Option<Record>)>,
    next: State,
    /// At most so many bytes come to the log.
    space: u64,
}
impl Plan {
    fn of(head: &State, tx: Tx<'_>) -> Self {
        let mut next = head.clone();
        next.saves += 1;
        // A row costs its own pages and the path to it in each tree, with splits.
        let pages = |bytes: usize| bytes as u64 / 4000 + 12;
        let (mut changes, mut space) = (vec![], pages(0) * 2);
        for (at, mut new) in tx.records {
            let old = head.get(&at.0, &at.1);
            let what = |r: &Record| (r.place, r.project.clone(), r.body.clone());
            if new.as_ref().map(what) == old.map(what) {
                continue;
            }
            next.n += 1;
            let len = |r: Option<&Record>| r.map_or(0, |r| r.body.len());
            space += pages(len(old)) + pages(len(new.as_ref())) + pages(0);
            let kind = Arc::make_mut(next.records.entry(at.0.clone()).or_default());
            if let Some(r) = &mut new {
                r.n = next.n;
                kind.insert(at.1.clone(), r.clone());
            } else {
                kind.remove(&at.1);
            }
            changes.push((at, new));
        }
        let space = space * FRAME;
        Self {
            changes,
            next,
            space,
        }
    }
}

enum Trouble {
    None,
    /// The COMMIT of this state ended with an error.
    Unsettled(State),
    Closed(String),
}
struct Writer {
    db: Connection,
    trouble: Trouble,
}
enum Fail {
    Before(String),
    Foreign,
    Commit(rusqlite::Error),
}
impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        Self::Before(e.to_string())
    }
}

/// Lock order: `writer`, then `log`. `now` and `holder` are held for a moment only, never during disk work.
pub struct Store {
    wal: PathBuf,
    writer: Mutex<Writer>,
    holder: Mutex<Option<ThreadId>>,
    /// A connection of its own: the log is emptied beside the saves.
    log: Mutex<Connection>,
    now: RwLock<Arc<State>>,
    pub(crate) limits: (u64, u64),
    #[cfg(test)]
    pub(crate) hook: Mutex<Option<crate::tests::Hook>>,
}
struct Inside<'a>(&'a Store);
impl Drop for Inside<'_> {
    fn drop(&mut self) {
        *guard(&self.0.holder) = None;
    }
}
/// A panic of a caller leaves only unsaved memory behind, so the lock stays usable.
fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn begin(db: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    db.transaction_with_behavior(TransactionBehavior::Immediate)
}

impl Store {
    /// A new store at a free path; `id` must never have been used before.
    pub fn create(path: &Path, id: &str) -> Result<Self, String> {
        let path = schema::real(path)?;
        schema::create(&path, id)?;
        Self::open(&path)
    }
    /// A file of another program or version is refused and stays as it is.
    pub fn open(path: &Path) -> Result<Self, String> {
        let path = schema::real(path)?;
        schema::look(&path)?;
        let sql = |e: rusqlite::Error| format!("the task database cannot be opened: {e}");
        let db = schema::connect(&path).map_err(sql)?;
        schema::healthy(&db)?;
        let now = State::load(&db).map_err(sql)?;
        Ok(Self {
            wal: schema::beside(&path, "-wal"),
            log: Mutex::new(schema::connect(&path).map_err(sql)?),
            writer: Mutex::new(Writer {
                db,
                trouble: Trouble::None,
            }),
            holder: Mutex::new(None),
            now: RwLock::new(now.into()),
            limits: (LOG_SOFT, LOG_HARD),
            #[cfg(test)]
            hook: Mutex::new(None),
        })
    }
    /// The last saved state. It never waits for a save. Take it once for each request, so that all its parts agree.
    pub fn read(&self) -> Arc<State> {
        self.now.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn publish(&self, next: State) {
        *self.now.write().unwrap_or_else(|e| e.into_inner()) = next.into();
    }

    /// Runs `f` on the last saved state and saves its edits and their history rows together. The number
    /// is that of the last change. Nothing to change writes nothing.
    pub fn save<T>(
        &self,
        cause: &Cause,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, String>,
    ) -> Result<(T, i64), SaveError> {
        let me = std::thread::current().id();
        if *guard(&self.holder) == Some(me) {
            return Err(SaveError::Nested);
        }
        let mut writer = guard(&self.writer);
        *guard(&self.holder) = Some(me);
        let _inside = Inside(self);
        self.ready(&mut writer)?;
        let head = self.read();
        let mut tx = Tx {
            head: &head,
            records: BTreeMap::new(),
            failed: None,
        };
        let out = f(&mut tx).map_err(SaveError::Refused)?;
        if let Some(e) = tx.failed.take() {
            return Err(SaveError::Refused(e));
        }
        let plan = Plan::of(&head, tx);
        if plan.changes.is_empty() {
            return Ok((out, head.n));
        }
        self.room(&writer.db, plan.space)?;
        let (n, saves) = (plan.next.n, plan.next.saves);
        match self.write(&mut writer.db, &head, &plan, cause) {
            Ok(()) => self.publish(plan.next),
            Err(Fail::Before(e)) => return Err(SaveError::NotSaved(e)),
            Err(Fail::Foreign) => return Err(self.close(&mut writer)),
            Err(Fail::Commit(e)) => {
                writer.trouble = Trouble::Unsettled(plan.next);
                // With a full disk the last page, the one that makes the save count, was not written.
                let full = e.sqlite_error_code() == Some(ErrorCode::DiskFull);
                match self.ready(&mut writer) {
                    Ok(()) if self.read().saves == saves => {}
                    Err(SaveError::NotSaved(_)) if !full => {
                        return Err(SaveError::Unclear(e.to_string()));
                    }
                    Err(closed @ SaveError::Closed(_)) => return Err(closed),
                    _ => return Err(SaveError::NotSaved(e.to_string())),
                }
            }
        }
        Ok((out, n))
    }

    /// Settles a COMMIT that ended with an error. The head alone is no proof: its pages can stand in the log, unseen now
    /// and valid after a restart. A second save that succeeds goes over them, and then the head is certain.
    fn ready(&self, w: &mut Writer) -> Result<(), SaveError> {
        let next = match &w.trouble {
            Trouble::None => return Ok(()),
            Trouble::Closed(e) => return Err(SaveError::Closed(e.clone())),
            Trouble::Unsettled(next) => next.clone(),
        };
        let now = self.read();
        match self.settle(&mut w.db) {
            Err(e) => {
                return Err(SaveError::NotSaved(format!(
                    "the save before is not settled: {e}"
                )));
            }
            Ok(s) if s == (next.n, next.saves) => self.publish(next),
            Ok(s) if s == (now.n, now.saves) => {}
            Ok(_) => return Err(self.close(w)),
        }
        w.trouble = Trouble::None;
        Ok(())
    }
    fn settle(&self, db: &mut Connection) -> rusqlite::Result<(i64, i64)> {
        let t = begin(db)?;
        let sql = "UPDATE meta SET value = CAST(value AS INTEGER) + 1 WHERE key = 'settled'";
        t.execute(sql, [])?;
        let seen = (schema::number(&t, "head")?, schema::number(&t, "save")?);
        self.commit(t)?;
        Ok(seen)
    }
    fn close(&self, w: &mut Writer) -> SaveError {
        let why = "another program changed the task database".to_string();
        w.trouble = Trouble::Closed(why.clone());
        SaveError::Closed(why)
    }

    fn log_size(&self) -> u64 {
        std::fs::metadata(&self.wal).map_or(0, |m| m.len())
    }
    /// Counted before the first byte: afterwards one large save could already be over the limit.
    fn room(&self, db: &Connection, space: u64) -> Result<(), SaveError> {
        let (soft, hard) = self.limits;
        let fits = |limit: u64| self.log_size() + space <= limit;
        if fits(soft) {
            return Ok(());
        }
        if space > hard {
            return Err(SaveError::NotSaved(
                "this change is too large for one save".into(),
            ));
        }
        let beside = if fits(hard) {
            self.log.try_lock().ok() // being emptied now, and there is room: no wait
        } else {
            Some(guard(&self.log))
        };
        if beside.is_some() {
            let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        }
        if fits(hard) {
            return Ok(());
        }
        let why = "the log of the task database is full and cannot be emptied";
        Err(SaveError::NotSaved(why.into()))
    }
    /// Moves the log into the file beside the saves. Call it in a pause; `save` empties the log itself when it must.
    pub fn tidy(&self) -> Result<(), String> {
        let log = guard(&self.log);
        let done = log.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()));
        done.map_err(|e| e.to_string())
    }

    fn write(
        &self,
        db: &mut Connection,
        head: &State,
        plan: &Plan,
        cause: &Cause,
    ) -> Result<(), Fail> {
        let t = begin(db)?;
        if (schema::number(&t, "head")?, schema::number(&t, "save")?) != (head.n, head.saves) {
            return Err(Fail::Foreign);
        }
        let at = SystemTime::now().duration_since(UNIX_EPOCH);
        let at = at.map_or(0, |d| d.as_millis() as i64);
        let started = match cause.started {
            Started::Button => "button",
            Started::Command => "command",
            Started::Schedule => "schedule",
            Started::Rule => "rule",
            Started::Unknown => "unknown",
        };
        let mut put = t.prepare(
            "INSERT INTO record VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (kind, key) DO UPDATE SET
             place = excluded.place, project = excluded.project, body = excluded.body, n = excluded.n",
        )?;
        let mut cut = t.prepare("DELETE FROM record WHERE kind = ?1 AND key = ?2")?;
        let mut row = t.prepare(
            "INSERT INTO change VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL, NULL)",
        )?;
        for (i, ((kind, key), record)) in plan.changes.iter().enumerate() {
            let n = head.n + 1 + i as i64;
            match record {
                Some(r) => put.execute(params![kind, key, r.place, r.project, &*r.body, n])?,
                None => cut.execute([kind, key])?,
            };
            let Cause { who, why, app, .. } = cause;
            row.execute(params![
                n,
                plan.next.saves,
                at,
                who,
                started,
                why,
                app,
                kind,
                key
            ])?;
        }
        for (key, value) in [("head", plan.next.n), ("save", plan.next.saves)] {
            t.execute(
                "UPDATE meta SET value = ?2 WHERE key = ?1",
                params![key, value.to_string()],
            )?;
        }
        drop((put, cut, row));
        self.commit(t).map_err(Fail::Commit)
    }
    fn commit(&self, t: Transaction<'_>) -> rusqlite::Result<()> {
        #[cfg(test)]
        if let Some(hook) = guard(&self.hook).as_mut() {
            return hook(t);
        }
        t.commit()
    }
}
