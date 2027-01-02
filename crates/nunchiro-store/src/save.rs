//! One save: collect the edits in memory, count the space, write, COMMIT, publish.
use crate::{
    facts::{Fact, Mask, Words},
    schema,
    state::{Record, State},
    steps::{self, By, Step},
};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::{
    collections::BTreeSet,
    fs::File,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, RwLock},
    thread::ThreadId,
    time::{SystemTime, UNIX_EPOCH},
};

/// From here the log is emptied before the next save.
const LOG_SOFT: u64 = 16 << 20;
/// The log never grows over this: a save that could pass it is not made.
const LOG_HARD: u64 = 64 << 20;
/// An update writes the old and the new body, so it always fits in the log. The largest body of a real home had 22 KB.
pub(crate) const BODY: usize = 4 << 20;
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
/// Who changed something, and what made them: one row for each save.
#[derive(Clone, Debug)]
pub struct Cause {
    pub who: String,
    pub started: Started,
    /// A question, a rule or a note, never an invented reason.
    pub why: Option<String>,
    /// The build that saved.
    pub app: String,
    /// For each text that this save gives to the history. The records stay as the caller wrote them.
    pub mask: Mask,
}

/// The texts of this crate name the step and a position, never a word or a name from a record.
#[derive(Clone, Debug, PartialEq)]
pub enum SaveError {
    /// The caller's own words, or an edit that cannot be stored.
    Refused(String),
    /// A save inside a save: pass the open `Tx` on instead. It ends the outer save too.
    Nested,
    /// Certain: nothing changed.
    NotSaved(String),
    /// It may stand on the disk or not. The next save finds out before it does anything.
    Unclear(String),
    /// Another program changed the file. Nothing more is saved until it is opened again.
    Closed,
}
pub(crate) fn short(what: &str, text: &str, max: usize) -> Result<(), String> {
    let n = text.len();
    if text.is_empty() || text.contains('\0') {
        return Err(format!("{what} is empty or holds a zero byte"));
    }
    (n <= max)
        .then_some(())
        .ok_or_else(|| format!("{what} has {n} bytes, at most {max} are stored"))
}

type Key = (String, String);
/// The edits of one save. They stay in memory until the whole closure has succeeded; only it sees them. It reads like the
/// state that this save will make.
pub struct Tx<'a> {
    pub(crate) next: State,
    edited: BTreeSet<Key>,
    facts: Vec<Fact>,
    inside: &'a Mutex<Inside>,
}
impl Deref for Tx<'_> {
    type Target = State;
    fn deref(&self) -> &State {
        &self.next
    }
}
impl Tx<'_> {
    /// Words that stay for good.
    pub fn words(&mut self, words: Words) -> Result<(), String> {
        self.step(|t| Fact::words(words).map(|w| t.facts.push(w)))
    }
    /// A key step that is no record of its own, as `worker` or `merge`. It stays for good.
    pub fn event(
        &mut self,
        kind: &str,
        key: &str,
        facts: &serde_json::Value,
    ) -> Result<(), String> {
        self.step(|t| Fact::event(kind, key, facts).map(|e| t.facts.push(e)))
    }
    /// It keeps the project of a record: to move one, remove it and put it in the same save.
    pub fn put(
        &mut self,
        kind: &str,
        key: &str,
        place: i64,
        project: Option<&str>,
        body: String,
    ) -> Result<(), String> {
        self.step(|t| {
            short("a record", &body, BODY)?;
            serde_json::from_str::<serde::de::IgnoredAny>(&body).map_err(|e| {
                let (line, column) = (e.line(), e.column());
                format!("a record is no JSON at line {line}, column {column}")
            })?;
            if let Some(project) = project {
                short("a project id", project, 64)?;
            }
            let old = t.get(kind, key);
            if old.is_some_and(|r| r.project.as_deref() != project) {
                return Err("a record of this name belongs to another project".into());
            }
            let record = Record {
                place,
                project: project.map(Into::into),
                body: body.into(),
                n: 0,
            };
            t.edit(kind, key, Some(record))
        })
    }
    pub fn remove(&mut self, kind: &str, key: &str) -> Result<(), String> {
        self.step(|t| t.edit(kind, key, None))
    }
    pub(crate) fn edit(
        &mut self,
        kind: &str,
        key: &str,
        new: Option<Record>,
    ) -> Result<(), String> {
        short("a kind", kind, 64)?;
        short("a key", key, 1024)?;
        if let Some(r) = &new {
            short("a record", &r.body, BODY)?;
        }
        self.next.set(kind, key, new);
        self.edited.insert((kind.into(), key.into()));
        Ok(())
    }
    /// An inner step. Its error ends the whole save, also when the caller goes on.
    pub fn step<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let inside = self.inside;
        f(self).inspect_err(|e| guard(inside).fail(SaveError::Refused(e.clone())))
    }
}

struct Plan {
    /// In the order of their numbers; none: removed.
    changes: Vec<(Key, Option<Record>, Step)>,
    /// Their numbers come after those of the changes.
    facts: Vec<Fact>,
    next: State,
    /// At most so many bytes come to the log.
    space: u64,
}
impl Plan {
    fn of(head: &State, tx: Tx<'_>, by: &By) -> Result<Self, String> {
        let Tx {
            mut next,
            edited,
            mut facts,
            ..
        } = tx;
        next.saves += 1;
        // A row costs its own pages and the path to it, with splits; names and causes are too short for more. First the
        // row of the save and the counters.
        let pages = |bytes: usize| bytes as u64 / 4000 + 12;
        let row = |r: Option<&Record>| pages(r.map_or(0, |r| r.body.len()));
        let (mut changes, mut space) = (vec![], pages(0));
        for at in edited {
            let (old, new) = (head.get(&at.0, &at.1), next.get(&at.0, &at.1).cloned());
            let what = |r: &Record| (r.place, r.project.clone(), r.body.clone());
            if new.as_ref().map(what) == old.map(what) {
                // It can be a new record with the old content: the number stays that of the last change.
                next.set(&at.0, &at.1, old.cloned());
                continue;
            }
            next.n += 1;
            let (step, more) = steps::of((&at.0, &at.1), old, new.as_ref(), &next, by)?;
            facts.extend(more);
            let texts = [&step.was, &step.now].into_iter().flatten();
            space += row(old) + row(new.as_ref()) + pages(texts.map(String::len).sum());
            let new = new.map(|r| Record { n: next.n, ..r });
            next.set(&at.0, &at.1, new.clone());
            changes.push((at, new, step));
        }
        // A save with a key step stays whole.
        let key = |f: &Fact| matches!(f, Fact::Event(..));
        if changes.iter().any(|(.., s)| s.stays == Some(true)) || facts.iter().any(key) {
            for (.., step) in &mut changes {
                step.stays = step.stays.map(|_| true);
            }
        }
        let facts: Vec<_> = facts.into_iter().map(|f| f.masked(by.mask)).collect();
        next.n += facts.len() as i64;
        space += facts.iter().map(|f| pages(f.bytes())).sum::<u64>();
        if next.projects != head.projects {
            let (new, old) = (&next.projects.0, &head.projects.0);
            let new = new.iter().filter(|(id, p)| old.get(*id) != Some(*p));
            space += new.count() as u64 * pages(0);
        }
        if next.sends != head.sends {
            let all = next.sends.iter().chain(head.sends.iter());
            let all = all.filter(|(id, s)| {
                next.sends.get(*id) != Some(*s) || head.sends.get(*id) != Some(*s)
            });
            space += all.map(|(_, s)| pages(s.body.len())).sum::<u64>();
        }
        let space = space * FRAME;
        Ok(Self {
            changes,
            facts,
            next,
            space,
        })
    }
    fn is_empty(&self, head: &State) -> bool {
        let same = self.next.projects == head.projects && self.next.sends == head.sends;
        self.changes.is_empty() && self.facts.is_empty() && same
    }
}

enum Trouble {
    None,
    /// The COMMIT of this state ended with an error.
    Unsettled(State),
    Closed,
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
        Self::Before(schema::plain("the task database took no change", &e))
    }
}

/// The open save: who runs it, and the first error in it, so that no caller can lose one.
#[derive(Default)]
struct Inside {
    thread: Option<ThreadId>,
    failed: Option<SaveError>,
}
impl Inside {
    fn fail(&mut self, e: SaveError) {
        self.failed.get_or_insert(e);
    }
}

/// `now` and `inside` are held for a moment only, never during disk work.
pub struct Store {
    id: String,
    pub(crate) path: PathBuf,
    wal: PathBuf,
    /// One copy at a time; taken before `writer`.
    pub(crate) copying: Mutex<()>,
    writer: Mutex<Writer>,
    inside: Mutex<Inside>,
    now: RwLock<Arc<State>>,
    pub(crate) limits: (u64, u64),
    #[cfg(test)]
    pub(crate) hook: Mutex<Option<crate::tests::Hook>>,
    /// Last, so that it goes after the connection.
    _owner: File,
}
struct Leave<'a>(&'a Mutex<Inside>);
impl Drop for Leave<'_> {
    fn drop(&mut self) {
        *guard(self.0) = Inside::default();
    }
}
/// A panic of a caller leaves only unsaved memory behind, so the lock stays usable.
fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
fn begin(db: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    db.transaction_with_behavior(TransactionBehavior::Immediate)
}

/// The projects and the lines to send that this save changes. A project is never removed.
fn lists(t: &Transaction<'_>, head: &State, next: &State) -> rusqlite::Result<()> {
    if next.projects != head.projects {
        next.projects.write(t, &head.projects)?;
    }
    if next.sends == head.sends {
        return Ok(());
    }
    for id in head.sends.keys().filter(|id| !next.sends.contains_key(*id)) {
        t.execute("DELETE FROM to_send WHERE id = ?1", [id])?;
    }
    for (id, s) in next.sends.iter() {
        if head.sends.get(id) != Some(s) {
            s.write(t, id, next.saves)?;
        }
    }
    Ok(())
}

impl Store {
    /// A new store at a free path; `id` must never have been used before.
    pub fn create(path: &Path, id: &str) -> Result<Self, String> {
        short("the store id", id, 64)?;
        let path = schema::real(path)?;
        let owner = schema::own(&path)?;
        schema::create(&path, id)?;
        Self::start(&path, owner)
    }
    /// A file of another program or version is refused and stays as it is, and so is one that is open already.
    pub fn open(path: &Path) -> Result<Self, String> {
        let path = schema::real(path)?;
        let owner = schema::own(&path)?;
        Self::start(&path, owner)
    }
    /// `owner` comes before the first look at the file and stays until the connection is closed.
    fn start(path: &Path, owner: File) -> Result<Self, String> {
        let sql = |e| schema::plain("the task database cannot be opened", &e);
        schema::look(path)?;
        let mut db = schema::connect(path, false)?;
        let t = db.transaction().map_err(sql)?;
        let (id, now) = State::checked(&t)?;
        drop(t);
        schema::empty_at_close(&db, true).map_err(sql)?;
        Ok(Self {
            id,
            path: path.into(),
            wal: schema::beside(path, "-wal"),
            copying: Mutex::default(),
            writer: Mutex::new(Writer {
                db,
                trouble: Trouble::None,
            }),
            inside: Mutex::default(),
            now: RwLock::new(now.into()),
            limits: (LOG_SOFT, LOG_HARD),
            #[cfg(test)]
            hook: Mutex::new(None),
            _owner: owner,
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    /// What the history says of a step that is no record, as `worker` or `merge`, oldest first.
    pub fn steps(&self, kind: &str, key: &str) -> Result<Vec<serde_json::Value>, String> {
        let sql = "SELECT now FROM change WHERE kind = ?1 AND key = ?2 AND was IS NULL ORDER BY n";
        self.history(|db| {
            let mut sql = db.prepare(sql)?;
            let all = sql.query_map([kind, key], |r| r.get::<_, String>(0))?;
            all.map(|now| Ok(serde_json::from_str(&now?).unwrap_or_default()))
                .collect()
        })
    }
    /// Whether exactly these words of the same writer stand there, not older than `words.at`.
    pub fn has_words(&self, words: &Words) -> Result<bool, String> {
        let sql =
            "SELECT count(*) FROM words WHERE kind = ?1 AND key = ?2 AND part = ?3 AND who = ?4
                   AND session IS ?5 AND text = ?6 AND at >= ?7 AND heard = ?8";
        let w = words;
        let all = params![
            w.kind, w.key, w.part, w.who, w.session, w.text, w.at, w.heard
        ];
        self.history(|db| db.query_row(sql, all, |r| r.get::<_, i64>(0)))
            .map(|n| n > 0)
    }
    fn history<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        if guard(&self.inside).thread == Some(std::thread::current().id()) {
            return Err("the history is not read inside a save".into());
        }
        let writer = guard(&self.writer);
        f(&writer.db).map_err(|e| schema::plain("the history cannot be read", &e))
    }
    /// One complete file at a free path, synced, for a copy. The answer is its last number. Saves wait, readers do not.
    pub fn copy(&self, to: &Path) -> Result<i64, String> {
        if guard(&self.inside).thread == Some(std::thread::current().id()) {
            return Err("no copy inside a save".into());
        }
        let mut writer = guard(&self.writer);
        let head = match self.ready(&mut writer) {
            Ok(()) => self.read(),
            Err(_) => return Err("the last save is not settled, so no copy is made".into()),
        };
        match self.same(&writer.db, &head) {
            Ok(()) => schema::copy(&writer.db, to).map(|()| head.n),
            Err(_) => Err("another program changed the task database".into()),
        }
    }
    /// The last saved state. It never waits for a save. Take it once for each request, so that all its parts agree.
    pub fn read(&self) -> Arc<State> {
        self.now.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn publish(&self, next: State) {
        *self.now.write().unwrap_or_else(|e| e.into_inner()) = next.into();
    }

    /// Runs `f` on the last saved state and saves its edits and their history rows together. The number is that of the last
    /// change. Nothing to change writes nothing.
    pub fn save<T>(
        &self,
        cause: &Cause,
        f: impl FnOnce(&mut Tx<'_>) -> Result<T, String>,
    ) -> Result<(T, i64), SaveError> {
        let me = Some(std::thread::current().id());
        let mut inside = guard(&self.inside);
        if inside.thread == me {
            inside.fail(SaveError::Nested);
            return Err(SaveError::Nested);
        }
        drop(inside);
        for (what, text, max) in [
            ("who", Some(&cause.who), 256),
            ("app", Some(&cause.app), 256),
            ("why", cause.why.as_ref(), 1024),
        ] {
            text.map_or(Ok(()), |t| short(what, t, max))
                .map_err(SaveError::Refused)?;
        }
        let mut writer = guard(&self.writer);
        guard(&self.inside).thread = me;
        let _leave = Leave(&self.inside);
        self.ready(&mut writer)?;
        let head = self.read();
        let mut tx = Tx {
            next: State::clone(&head),
            edited: BTreeSet::new(),
            facts: vec![],
            inside: &self.inside,
        };
        let out = f(&mut tx).map_err(SaveError::Refused)?;
        if let Some(e) = guard(&self.inside).failed.take() {
            return Err(e);
        }
        let at = SystemTime::now().duration_since(UNIX_EPOCH);
        let at = at.map_or(0, |d| d.as_millis() as i64);
        let by = By {
            who: &cause.who,
            at,
            undo: cause.why.as_deref() == Some(steps::UNDO),
            mask: cause.mask,
        };
        let mut plan = Plan::of(&head, tx, &by).map_err(SaveError::Refused)?;
        let (n, saves) = (plan.next.n, plan.next.saves);
        let nothing = plan.is_empty(&head);
        let done = if nothing {
            // "Nothing to change" is true only for the newest state.
            self.same(&writer.db, &head)
        } else {
            self.room(&writer.db, plan.space)?;
            self.write(&mut writer.db, &head, &mut plan, (cause, at))
        };
        match done {
            Ok(()) if nothing => {}
            Ok(()) => self.publish(plan.next),
            Err(Fail::Before(e)) => return Err(SaveError::NotSaved(e)),
            Err(Fail::Foreign) => return Err(self.close(&mut writer)),
            Err(Fail::Commit(e)) => {
                let e = schema::plain("the end of the save failed", &e);
                writer.trouble = Trouble::Unsettled(plan.next);
                match self.ready(&mut writer) {
                    Ok(()) if self.read().saves == saves => {}
                    Ok(()) => return Err(SaveError::NotSaved(e)),
                    Err(SaveError::Closed) => return Err(SaveError::Closed),
                    Err(_) => return Err(SaveError::Unclear(e)),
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
            Trouble::Closed => return Err(SaveError::Closed),
            Trouble::Unsettled(next) => next.clone(),
        };
        let now = self.read();
        // Each try writes to the log again.
        self.room(&w.db, 12 * FRAME)?;
        match self.settle(&mut w.db) {
            Err(e) => {
                let e = schema::plain("the save before is not settled", &e);
                return Err(SaveError::NotSaved(e));
            }
            Ok(s) if s == next.numbers() => self.publish(next),
            Ok(s) if s == now.numbers() => {}
            Ok(_) => return Err(self.close(w)),
        }
        w.trouble = Trouble::None;
        Ok(())
    }
    fn settle(&self, db: &mut Connection) -> rusqlite::Result<(i64, i64, i64)> {
        let t = begin(db)?;
        let sql = "UPDATE meta SET value = CAST(value AS INTEGER) + 1 WHERE key = 'settled'";
        t.execute(sql, [])?;
        let seen = schema::numbers(&t)?;
        self.commit(t)?;
        Ok(seen)
    }
    fn close(&self, w: &mut Writer) -> SaveError {
        w.trouble = Trouble::Closed;
        SaveError::Closed
    }
    /// An alarm: a program that does not know the owner lock changed the file.
    fn same(&self, db: &Connection, head: &State) -> Result<(), Fail> {
        let same = schema::numbers(db)? == head.numbers();
        same.then_some(()).ok_or(Fail::Foreign)
    }

    fn fits(&self, space: u64, limit: u64) -> Result<bool, SaveError> {
        // SQLite makes the log at the open. A log that is gone is not empty: SQLite still writes to it.
        let Ok(log) = std::fs::metadata(&self.wal) else {
            let why = "the size of the log of the task database cannot be read";
            return Err(SaveError::NotSaved(why.into()));
        };
        Ok(log.len() + space <= limit)
    }
    /// Counted before the first byte: afterwards one large save could already be over the limit.
    fn room(&self, db: &Connection, space: u64) -> Result<(), SaveError> {
        let (soft, hard) = self.limits;
        if self.fits(space, soft)? {
            return Ok(());
        }
        if space > hard {
            return Err(SaveError::NotSaved(
                "this change is too large for one save".into(),
            ));
        }
        let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        if self.fits(space, hard)? {
            return Ok(());
        }
        let why = "the log of the task database is full and cannot be emptied";
        Err(SaveError::NotSaved(why.into()))
    }
    fn write(
        &self,
        db: &mut Connection,
        head: &State,
        plan: &mut Plan,
        (cause, at): (&Cause, i64),
    ) -> Result<(), Fail> {
        let t = begin(db)?;
        self.same(&t, head)?;
        plan.next.token = t.query_row("SELECT random()", [], |r| r.get(0))?;
        let started = match cause.started {
            Started::Button => "button",
            Started::Command => "command",
            Started::Schedule => "schedule",
            Started::Rule => "rule",
            Started::Unknown => "unknown",
        };
        let Cause { who, why, app, .. } = cause;
        t.execute(
            "INSERT INTO save VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![plan.next.saves, at, who, started, why, app, plan.next.token],
        )?;
        lists(&t, head, &plan.next)?;
        let mut put = t.prepare(
            "INSERT INTO record VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (kind, key) DO UPDATE SET
             place = excluded.place, project = excluded.project, body = excluded.body, n = excluded.n",
        )?;
        let mut cut = t.prepare("DELETE FROM record WHERE kind = ?1 AND key = ?2")?;
        let mut row = t.prepare("INSERT INTO change VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
        let mut n = head.n;
        for ((kind, key), record, step) in &plan.changes {
            n += 1;
            match record {
                Some(r) => put.execute(params![kind, key, r.place, r.project, &*r.body, n])?,
                None => cut.execute([kind, key])?,
            };
            let Step { was, now, stays } = step;
            row.execute(params![n, plan.next.saves, kind, key, was, now, stays])?;
        }
        for fact in &plan.facts {
            n += 1;
            fact.write(&t, n, plan.next.saves)?;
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
