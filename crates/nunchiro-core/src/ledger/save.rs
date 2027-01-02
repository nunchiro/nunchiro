//! How a change of the tasks is read, finished and saved. One change at a time, under `CHANGE`.
use super::{
    CHANGE, CLOSED_KEPT, FILE_MAX, Ledger, Place, Stored, Task, archive, cap_owed, card, close,
    finalize_tasks, lessons, pre_m2_backup_path, results, road, standings,
};
use crate::{database, store};
use nunchiro_store::Store;
use std::{collections::HashSet, path::Path, sync::Arc};

fn said(e: impl std::fmt::Display) -> String {
    format!("ledger.json: {e}")
}
/// Everything of one change, and each closed task that left the list whole. The caller holds `CHANGE`, so nobody saved
/// other tasks since they were read.
fn keep(
    db: &Store,
    stored: &Stored,
    left: &[Task],
    (words, steps): (Vec<nunchiro_store::Words>, Vec<database::save::Step>),
) -> Result<(), String> {
    let all = serde_json::to_value(stored).map_err(said)?;
    let left = left.iter().map(serde_json::to_value);
    let left = left.collect::<Result<Vec<_>, _>>().map_err(said)?;
    database::save::edit(db, |e| {
        e.left.extend(left);
        e.said.extend(words);
        e.steps.extend(steps);
        e.documents.insert("ledger.json", all);
    })
}
/// The tasks, and the plans by project and whether each is the one before.
type Held = (
    Option<serde_json::Value>,
    Vec<((String, bool), Option<String>)>,
);
pub(crate) type WayBack = Box<dyn FnOnce() -> Result<(), String>>;
/// A moved project keeps its id, so only its path changes. When the new folder has records already, both are joined as
/// in the files: the tasks stand together, and the plan and the rules of the moved project count.
pub(super) fn locate(
    ledger: &Ledger,
    db: Arc<Store>,
    from: &Path,
    to: &Path,
) -> Result<WayBack, String> {
    let home = ledger.home().to_path_buf();
    let [old, new] = [from, to].map(|path| path.to_string_lossy().into_owned());
    // The mark of a damaged plan stays with the old path: after a move it would read as no plan.
    database::save::plan(&db, &old, false)?;
    database::save::plan(&db, &old, true)?;
    let rename = |db: &Store, from: &str, to: &str| {
        let _one = CHANGE.lock().map_err(|_| "ledger unavailable")?;
        let moved = database::save::save(db, |tx| tx.move_project(from, to))?;
        Ledger::raise_all();
        Ok::<_, String>(moved)
    };
    if rename(&db, &old, &new)? {
        return Ok(Box::new(move || match rename(&db, &new, &old)? {
            true => Ok(()),
            false => Err("the old folder has new records".into()),
        }));
    }
    let keys = [(&old, false), (&old, true), (&new, false), (&new, true)]
        .map(|(path, previous)| (path.clone(), previous));
    let state = move |db: &Store| {
        let plan =
            |key: &(String, bool)| Ok((key.clone(), database::save::plan(db, &key.0, key.1)?));
        let plans = keys.iter().map(plan).collect::<Result<Vec<_>, String>>()?;
        Ok::<Held, String>((database::save::document(db, "ledger.json")?, plans))
    };
    // Without the empty fields that the database leaves out.
    let plain = |(all, plans): Held| {
        let all = all.map(serde_json::from_value::<Stored>).transpose();
        let all = all.and_then(|all| all.map(serde_json::to_value).transpose());
        Ok::<Held, String>((all.map_err(said)?, plans))
    };
    let (before, after) = together(&home, || {
        let before = state(&db)?;
        ledger.move_paths(from, to)?;
        let plans: Vec<_> = before.1.iter().map(|(_, text)| text.clone()).collect();
        for text in plans[2..].iter().flatten() {
            road::keep_aside(&home, to, text)?;
        }
        let moved = [None, None, plans[0].clone(), plans[1].clone()];
        let keys = before.1.iter().map(|(key, _)| key.clone());
        database::save::edit(&db, |e| e.plans.extend(keys.zip(moved)))?;
        Ok((before, plain(state(&db)?)?))
    })?;
    Ok(Box::new(move || {
        together(&home, || {
            if plain(state(&db)?)? != after {
                return Err("they changed after the move".into());
            }
            database::save::edit(&db, |e| {
                e.documents.extend(before.0.map(|all| ("ledger.json", all)));
                e.plans.extend(before.1);
            })
        })?;
        Ledger::raise_all();
        Ok(())
    }))
}
/// On a home with the database every change of tasks, Board and packages in `f` is one save. With files each is its own.
pub(crate) fn together<T>(home: &Path, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    match database::of(home)? {
        Some(db) if !database::save::is_open(&db) => {
            let lock = CHANGE.lock().map_err(|_| "ledger unavailable")?;
            database::save::together(&db, lock, f)
        }
        _ => f(),
    }
}

/// Inode and time of a file, or the number of the last change in the database.
pub(crate) type Stamp = Option<(u64, i64, i64)>;
impl Ledger {
    /// It is another one after each change of the tasks. In the database also after a change of something else.
    pub(crate) fn stamp(home: &Path) -> Stamp {
        use std::os::unix::fs::MetadataExt;
        match database::of(home) {
            Ok(Some(db)) => Some((0, db.read().saves, 0)),
            Ok(None) => {
                let file = std::fs::symlink_metadata(home.join("ledger.json")).ok()?;
                Some((file.ino(), file.mtime(), file.mtime_nsec()))
            }
            Err(_) => None,
        }
    }
    /// A closed task, also one that left the list with the save that closed it.
    pub(crate) fn closed(&self, id: &str) -> Result<Option<Task>, String> {
        let listed = self.list()?.into_iter().find(|t| t.id == id);
        let found = listed.or_else(|| archive::whole(self.home(), |t| t.id == id));
        Ok(found.filter(|t| t.closed.is_some()))
    }
    pub(super) fn read(&self) -> Result<Stored, String> {
        store::unread::noted(&self.file, || self.parse())
    }

    /// What the file holds; none: there is no file.
    fn bytes(&self) -> Result<Option<Vec<u8>>, String> {
        match store::open_regular(&self.file).and_then(|file| store::read_capped(file, FILE_MAX)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("ledger.json: {e}")),
        }
    }

    pub(super) fn parse(&self) -> Result<Stored, String> {
        let read: Result<Option<Stored>, String> = match database::of(self.home())? {
            Some(db) => match database::save::document(&db, "ledger.json")? {
                Some(all) => serde_json::from_value(all).map(Some).map_err(said),
                None => Ok(None),
            },
            None => match self.bytes()? {
                Some(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(said),
                None => Ok(None),
            },
        };
        let mut stored = match read? {
            Some(stored) => stored,
            None => {
                return Ok(Stored {
                    pruned: None,
                    version: 1,
                    next: 1,
                    tasks: vec![],
                    pending_heads: Default::default(),
                    places: Default::default(),
                    hosted: Default::default(),
                    owed: vec![],
                    take_state: Default::default(),
                    classic_migrated: true,
                    defaults_v3_migrated: true,
                });
            }
        };
        if stored.version != 1 && !(stored.version == 2 && !stored.take_state.is_empty()) {
            return Err(format!(
                "ledger.json has version {}, this build reads 1 or 2 with assignment receipts",
                stored.version
            ));
        }
        Self::migrate_departures(&mut stored);
        if !stored.classic_migrated || !stored.defaults_v3_migrated {
            // SF-5 / Phase 3 (O2-11): before the Phase 3 default flip, a place was stored only once
            // the owner changed one of its rules; a place with default rules lived only in its tasks and hosted
            // marks. Each is seeded with `way: "team"` and `seats: "ask"` once, and the next write keeps it.
            let seen = stored.tasks.iter().map(|t| &t.place).chain(&stored.hosted);
            for place in seen.cloned().collect::<Vec<_>>() {
                stored.places.entry(place).or_insert_with(|| Place {
                    way: "team".into(),
                    seats: "ask".into(),
                    ..Place::default()
                });
            }
            stored.classic_migrated = true;
            stored.defaults_v3_migrated = true;
        }
        Ok(stored)
    }

    pub(super) fn migrate_departures(stored: &mut Stored) {
        for task in &mut stored.tasks {
            if task.closed.as_ref().is_some_and(|c| c.how == "dropped") {
                task.departure = None;
            } else if let Some(heads) = stored.pending_heads.remove(&task.id) {
                for (path, tip) in heads {
                    close::mark(task, &path, Some(tip));
                }
            }
        }
    }

    /// Q6 upgrade migration: removes retired budget cap fields (`run_budget`, `day_budget`, `day`, `direction.budget`)
    /// and clears `direction.stopped` when a running goal was halted solely by a budget cap (not past its stop time).
    /// Returns the number of cap-stopped goals cleared; never resumes sessions or re-runs schedules.
    pub fn retire_budget_caps(&self, now_ms: u64) -> Result<usize, String> {
        self.hold_still(|| self.retire_caps_locked(now_ms))?
    }
    fn retire_caps_locked(&self, now_ms: u64) -> Result<usize, String> {
        self.read()?; // marks it, and refuses a version this build does not read: not a ledger without caps
        let db = database::of(self.home())?;
        let raw = match &db {
            Some(db) => database::save::document(db, "ledger.json")?,
            None => match self.bytes()? {
                Some(bytes) => Some(serde_json::from_slice(&bytes).map_err(said)?),
                None => None,
            },
        };
        let Some(mut raw) = raw else {
            return Ok(0);
        };
        if raw.get("version").and_then(|v| v.as_u64()) != Some(1) {
            return Ok(0);
        }
        let (mut changed, mut cleared) = (false, 0usize);
        if let Some(places) = raw.get_mut("places").and_then(|v| v.as_object_mut()) {
            for place in places.values_mut().filter_map(|v| v.as_object_mut()) {
                for key in ["run_budget", "day_budget", "day"] {
                    changed |= place.remove(key).is_some();
                }
                let Some(dir) = place.get_mut("direction").and_then(|v| v.as_object_mut()) else {
                    continue;
                };
                let Some(budget) = dir.remove("budget") else {
                    continue;
                };
                changed = true;
                let halted = budget.get("halted").and_then(|v| v.as_bool()) == Some(true);
                let running = dir.get("started").and_then(|v| v.as_u64()).is_some()
                    && dir.get("ended").is_none_or(|v| v.is_null());
                let past_stop = dir
                    .get("stop_at")
                    .and_then(|v| v.as_u64())
                    .is_some_and(|t| now_ms >= t);
                if halted && running && !past_stop && dir.remove("stopped").is_some() {
                    cleared += 1;
                }
            }
        }
        if changed {
            let mut stored: Stored = serde_json::from_value(raw).map_err(said)?;
            Self::migrate_departures(&mut stored);
            if let Some(db) = &db {
                return keep(db, &stored, &[], (vec![], vec![])).map(|()| cleared);
            }
            self.ensure_pre_m2_backup()?;
            let out = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
            store::write_capped(&self.file, &out, FILE_MAX)?;
        }
        Ok(cleared)
    }

    /// One-time atomic copy of an existing `ledger.json` to `ledger.json.pre-m2` before the first
    /// write, so a rollback can recover the pre-M2 file intact (§5.3). Never overwrites an existing
    /// `.pre-m2` backup.
    pub(super) fn ensure_pre_m2_backup(&self) -> Result<(), String> {
        let backup = pre_m2_backup_path(&self.file);
        if backup.symlink_metadata().is_ok() {
            return Ok(());
        }
        let existing = match store::open_regular(&self.file)
            .and_then(|file| store::read_capped(file, FILE_MAX))
        {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("ledger.json backup read: {e}")),
        };
        store::write_capped(&backup, &existing, FILE_MAX)
    }

    /// The file, and before it the words of each closed task that leaves it. The inner error came from the write itself.
    fn write_file(
        &self,
        stored: &mut Stored,
        mut untrimmed: Option<Vec<Task>>,
        dependencies: &HashSet<String>,
        reopened: impl Fn(&Task) -> bool,
    ) -> Result<Result<(), String>, String> {
        let home = self.home();
        // Never a file its own reader refuses: closed tasks go, oldest first (board-manual first), until it fits.
        let mut bytes = serde_json::to_vec_pretty(&*stored).map_err(|e| e.to_string())?;
        while bytes.len() as u64 > FILE_MAX {
            untrimmed.get_or_insert_with(|| stored.tasks.clone());
            if card::make_room(&mut stored.tasks) {
                bytes = serde_json::to_vec_pretty(&*stored).map_err(|e| e.to_string())?;
                continue;
            }
            // Never one that an open task waits for, or whose mark says that its work left the folder.
            let gone = |t: &Task| {
                t.departure.is_none() && t.closed.is_some() && !dependencies.contains(&t.id)
            };
            let Some(at) = stored
                .tasks
                .iter()
                .position(|t| gone(t) && t.is_board_manual())
                .or_else(|| stored.tasks.iter().position(gone))
            else {
                return Err("the ledger is full: close or drop tasks first".into());
            };
            stored.tasks.remove(at);
            bytes = serde_json::to_vec_pretty(&*stored).map_err(|e| e.to_string())?;
        }
        self.ensure_pre_m2_backup()?;
        if let Some(mut tasks) = untrimmed
            && let Err(why) = archive::save(home, &mut tasks, stored, reopened)
        {
            stored.tasks = tasks;
            bytes = archive::untrimmed(stored, why)?;
        }
        Ok(store::write_capped(&self.file, &bytes, FILE_MAX))
    }

    /// Runs `mutate` under an already-held `CHANGE` lock, persists when `changed` is true, and
    /// appends any dropped lesson task ids into `dropped` for post-unlock cleanup.
    pub(super) fn persist_locked<M, T>(
        &self,
        dropped: &mut Vec<String>,
        mutate: impl FnOnce(&mut Stored) -> Result<(M, bool), String>,
        project: impl FnOnce(&Stored, M) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut stored = self.read()?;
        let mut written = Ok(());
        let (home, db) = (self.home(), database::of(self.home())?);
        let before: std::collections::HashMap<String, Task> = stored
            .tasks
            .iter()
            .map(|t| (t.id.clone(), t.clone()))
            .collect();
        let stood = standings(&stored);
        let (meta, changed) = mutate(&mut stored)?;
        if changed {
            dropped.extend(lessons::dropped(&before, &stored.tasks));
            // A request that named its Lead before the change still brings its task to the present one.
            for t in stored.tasks.iter_mut() {
                if let Some(handed) = stored.places.get(&t.place).and_then(|p| p.handed.as_ref())
                    && before.get(&t.id).is_none_or(|b| b.lead != t.lead)
                    && t.lead.as_ref().is_some_and(|l| handed.from.contains(l))
                    && handed.to.is_some()
                {
                    t.lead.clone_from(&handed.to);
                }
            }
            finalize_tasks(&before, &mut stored.tasks);
            let said = stored.tasks.iter_mut().map(|t| std::mem::take(&mut t.said));
            let said: Vec<_> = said.flatten().collect();
            let counted = results::mark(&before, &mut stored.tasks);
            cap_owed(&mut stored.owed);
            // The oldest closed tasks go first; an open task is never dropped.
            // Non-code board manual items are excluded so they never evict closed code-task history.
            let closed = stored
                .tasks
                .iter()
                .filter(|t| t.closed.is_some() && !t.is_board_manual())
                .count();
            let mut over = closed.saturating_sub(CLOSED_KEPT);
            let reopened = |t: &Task| {
                t.closed.is_none() && before.get(&t.id).is_some_and(|b| b.closed.is_some())
            };
            let untrimmed =
                (over > 0 || stored.pruned.is_some() || stored.tasks.iter().any(reopened))
                    .then(|| stored.tasks.clone());
            let dependencies: HashSet<String> = stored
                .tasks
                .iter()
                .filter(|t| t.closed.is_none())
                .flat_map(|t| t.after.iter().cloned())
                .collect();
            stored.tasks.retain(|t| {
                let drop = over > 0
                    && t.departure.is_none()
                    && t.closed.is_some()
                    && !t.is_board_manual()
                    && !dependencies.contains(&t.id)
                    && !(db.is_some() && close::pending_done(t));
                over -= drop as usize;
                !drop
            });
            // ORCH-2 Phase 2 / Phase 3: the markers go with the first place, task or hosted mark (SF-5: a task's
            // place is a place too), so an empty file stays as it was written and no file this build wrote is
            // migrated again.
            let has_places =
                !stored.places.is_empty() || !stored.tasks.is_empty() || !stored.hosted.is_empty();
            stored.classic_migrated = has_places;
            stored.defaults_v3_migrated = has_places;
            // A v1 writer drops unknown fields. While any session can replay a take,
            // make that writer refuse the file before it can forget the request.
            stored.version = if stored.take_state.is_empty() { 1 } else { 2 };
            written = match &db {
                Some(db) => {
                    let (words, mut steps) = super::said::ready(said)?;
                    steps.extend(super::said::joined(db, &before, &stored.tasks));
                    let mut all = untrimmed.unwrap_or_default();
                    all.extend(stored.pruned.take());
                    let known: HashSet<_> = all.iter().map(|t| t.id.clone()).collect();
                    // A closed card that the user deletes was taken out before.
                    let removed = before.values().filter(|t| !known.contains(&t.id));
                    all.extend(removed.cloned());
                    let stands: HashSet<_> = stored.tasks.iter().map(|t| &t.id).collect();
                    all.retain(|t| t.closed.is_some() && !stands.contains(&t.id));
                    // The cards of a task that is finished now go with it. Later the list may no longer name the task.
                    let finished = |t: &Task| t.closed.is_some() && !close::pending_done(t);
                    let was = |t: &Task| before.get(&t.id).is_none_or(finished);
                    let tasks = all.iter().chain(&stored.tasks);
                    for t in tasks.filter(|t| finished(t) && !was(t)) {
                        let seats: Vec<_> = t.seats.iter().map(|s| s.session.clone()).collect();
                        let how = t.closed.as_ref().map_or("done", |c| &c.how);
                        if let Err(e) = crate::board::retire_task(home, &seats, how) {
                            eprintln!("board: task {} cards not retired: {e}", t.id);
                        }
                    }
                    keep(db, &stored, &all, (words, steps))
                }
                None => self.write_file(&mut stored, untrimmed, &dependencies, reopened)?,
            };
            if written.is_ok() {
                let home = home.to_path_buf();
                database::save::after(db.as_deref(), move || results::add(&home, counted));
            }
            let now = standings(&stored);
            let moved = |of: &&String| stood.get(*of) != now.get(*of);
            let moved: Vec<String> = stood
                .keys()
                .chain(now.keys())
                .filter(moved)
                .cloned()
                .collect();
            let ledger = Self {
                file: self.file.clone(),
            };
            database::save::after(db.as_deref(), move || ledger.raise(moved));
        }
        written.and_then(|()| project(&stored, meta))
    }

    /// Holds `CHANGE` across a compound operation (such as converting a road idea into a task)
    /// and cleans up dropped lessons only after releasing `CHANGE`.
    pub(crate) fn hold_locked<T>(
        &self,
        f: impl FnOnce(&mut LedgerLock<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let db = database::of(self.home())?;
        // The open save of this thread holds the lock already.
        let guard = match db.as_deref().map(database::save::is_open) {
            Some(true) => None,
            Some(false) => return together(self.home(), || self.hold_locked(f)),
            None => Some(CHANGE.lock().map_err(|_| "ledger unavailable")?),
        };
        let mut lock = LedgerLock {
            ledger: self,
            _guard: guard,
            dropped: vec![],
        };
        let out = f(&mut lock);
        let dropped = std::mem::take(&mut lock.dropped);
        drop(lock); // the notes lock is never taken under this one
        if let (Some(db), Err(e)) = (&db, &out) {
            database::save::fail(db, e);
        }
        let home = self.home().to_path_buf();
        // Also after an error: it can come after the rename, and this reads what the file really holds.
        database::save::after(db.as_deref(), move || lessons::drop_tasks(&home, &dropped));
        out
    }

    /// Reads, runs `mutate`, finalizes modified/added tasks (pre-write secret redaction, monotonic
    /// `seq` bump, `OWED_MAX` cap) and persists atomically when `changed` is true, then computes
    /// the return value via `project` against the finalized `Stored` state so callers never
    /// observe stale `seq` or unredacted text.
    pub(super) fn change_then<M, T>(
        &self,
        mutate: impl FnOnce(&mut Stored) -> Result<(M, bool), String>,
        project: impl FnOnce(&Stored, M) -> Result<T, String>,
    ) -> Result<T, String> {
        self.hold_locked(|lock| lock.commit(mutate, project))
    }
}

pub(crate) struct LedgerLock<'a> {
    pub(super) ledger: &'a Ledger,
    _guard: Option<std::sync::MutexGuard<'static, ()>>,
    dropped: Vec<String>,
}

impl LedgerLock<'_> {
    pub(super) fn read(&self) -> Result<Stored, String> {
        self.ledger.read()
    }

    pub(super) fn commit<M, T>(
        &mut self,
        mutate: impl FnOnce(&mut Stored) -> Result<(M, bool), String>,
        project: impl FnOnce(&Stored, M) -> Result<T, String>,
    ) -> Result<T, String> {
        self.ledger
            .persist_locked(&mut self.dropped, mutate, project)
    }
}

impl Ledger {
    /// Reads, runs `f`, and writes when `f` says something changed.
    /// Do not clone a mutated `Task` into the return value inside `f` (redaction and `seq`
    /// bumping run after `f`); use `change_then` when returning a `Task`.
    pub(super) fn change<T>(
        &self,
        f: impl FnOnce(&mut Stored) -> Result<(T, bool), String>,
    ) -> Result<T, String> {
        self.change_then(f, |_, out| Ok(out))
    }
}
