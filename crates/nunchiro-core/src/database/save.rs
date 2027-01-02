//! One save of the core in the task database. Inside `together` the edits of this thread wait, and its own reads see them.
use nunchiro_store::{Cause, SaveError, Started, Store, Tx};
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeMap};

thread_local! {
    static CAUSE: RefCell<Option<Cause>> = const { RefCell::new(None) };
}
fn unknown() -> Cause {
    Cause {
        who: "core".into(),
        started: Started::Unknown,
        why: None,
        app: env!("CARGO_PKG_VERSION").into(),
        mask: crate::ledger::masked,
    }
}
fn cause() -> Cause {
    CAUSE.with_borrow(Clone::clone).unwrap_or_else(unknown)
}
/// Who does what follows on this thread, until the answer is dropped. The innermost one counts: what the app does by
/// itself inside a request is not the user's.
#[must_use]
pub(crate) fn acting(who: &str, started: Started, why: Option<&str>) -> Acting {
    let cause = Cause {
        who: who.into(),
        started,
        why: why.map(Into::into),
        ..unknown()
    };
    Acting(CAUSE.replace(Some(cause)))
}
/// A rule of the app, by its name. What it changes goes after 30 days, except a key step.
#[must_use]
pub(crate) fn rule(name: &str) -> Acting {
    acting("core", Started::Rule, Some(name))
}
/// What an Undo brings back was said before, so this save gives nobody new words.
#[must_use]
pub(crate) fn undone() -> Acting {
    let why = Some(nunchiro_store::UNDO.into());
    Acting(CAUSE.replace(Some(Cause { why, ..cause() })))
}
/// A request of `session`, or of the user. The window has said already that it was a button.
#[must_use]
pub(crate) fn asked(session: Option<&str>) -> Acting {
    let button = CAUSE.with_borrow(|c| c.as_ref().is_some_and(|c| c.started == Started::Button));
    let started = if button && session.is_none() {
        Started::Button
    } else {
        Started::Command
    };
    acting(session.unwrap_or("user"), started, None)
}
/// The user pressed something in the window.
pub(crate) fn button<T>(f: impl FnOnce() -> T) -> T {
    let _by = acting("user", Started::Button, None);
    f()
}
pub(crate) struct Acting(Option<Cause>);
impl Drop for Acting {
    fn drop(&mut self) {
        CAUSE.set(self.0.take());
    }
}

/// A step of the history that is no record: kind, key and what is known.
pub(crate) type Step = (String, String, Value);
/// The edits of one save, and what may happen only after it.
#[derive(Default)]
pub(crate) struct Edits {
    /// How many saves made the state that these edits were read from.
    base: i64,
    pub documents: BTreeMap<&'static str, Value>,
    /// Closed tasks that left the list, whole.
    pub left: Vec<Value>,
    pub packages: BTreeMap<String, String>,
    /// Whole texts for the history, and steps that are no record.
    pub said: Vec<nunchiro_store::Words>,
    pub steps: Vec<Step>,
    /// By project, and whether it is the one before.
    pub plans: BTreeMap<(String, bool), Option<String>>,
    /// A refusal that is noted in the history of a card, so an error of the request keeps these edits.
    pub refusal: bool,
    failed: Option<String>,
    after: Vec<Box<dyn FnOnce()>>,
}
thread_local! {
    /// With the address of its store: a save of another home is not part of it.
    static OPEN: RefCell<Option<(usize, Edits)>> = const { RefCell::new(None) };
}
fn address(db: &Store) -> usize {
    std::ptr::from_ref(db) as usize
}
fn with<T>(db: &Store, f: impl FnOnce(&mut Edits) -> T) -> Option<T> {
    OPEN.with_borrow_mut(|open| {
        let (of, edits) = open.as_mut()?;
        (*of == address(db)).then(|| f(edits))
    })
}

pub(crate) fn is_open(db: &Store) -> bool {
    with(db, |_| ()).is_some()
}
pub(crate) fn document(db: &Store, file: &str) -> Result<Option<Value>, String> {
    match with(db, |e| e.documents.get(file).cloned()).flatten() {
        Some(edited) => Ok(Some(edited)),
        None => db.read().document(file),
    }
}
pub(crate) fn package(db: &Store, task: &str) -> Result<Option<String>, String> {
    let edited = with(db, |e| e.packages.get(task).cloned()).flatten();
    match edited {
        Some(text) => Ok(Some(text)),
        None => Ok(db.read().package(task)?.map(|text| text.to_string())),
    }
}
pub(crate) fn plan(db: &Store, project: &str, previous: bool) -> Result<Option<String>, String> {
    let key = (project.to_string(), previous);
    match with(db, |e| e.plans.get(&key).cloned()).flatten() {
        Some(edited) => Ok(edited),
        None => Ok(db
            .read()
            .plan(project, previous)?
            .map(|text| text.to_string())),
    }
}
/// Part of the open save. Without one, nobody kept other changes away since the caller read.
pub(crate) fn edit(db: &Store, f: impl FnOnce(&mut Edits)) -> Result<(), String> {
    with(db, f).ok_or_else(|| "not saved: no save is open".into())
}
/// The first error ends the whole open save, also where its caller goes on.
pub(crate) fn fail(db: &Store, e: &str) {
    with(db, |edits| {
        edits.failed.get_or_insert_with(|| e.into());
    });
}
/// After the open save, or now when none is open.
pub(crate) fn after(db: Option<&Store>, f: impl FnOnce() + 'static) {
    match db.filter(|db| is_open(db)) {
        Some(db) => drop(with(db, |e| e.after.push(Box::new(f)))),
        None => f(),
    }
}

struct Close;
impl Drop for Close {
    fn drop(&mut self) {
        OPEN.set(None);
    }
}
/// `lock` keeps other writers of these records away from the first read to the end of the save.
pub(crate) fn together<T, L>(
    db: &Store,
    lock: L,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    // A save before whose end is not known is settled first, so what `f` reads is what the disk holds.
    save(db, |_| Ok(()))?;
    let base = db.read().saves;
    OPEN.set(Some((
        address(db),
        Edits {
            base,
            ..Edits::default()
        },
    )));
    let close = Close;
    let out = f();
    let edits = OPEN.take().map(|(_, edits)| edits).unwrap_or_default();
    drop(close);
    if let Some(e) = edits.failed {
        return Err(e);
    }
    if out.is_err() && !edits.refusal {
        return out;
    }
    write(db, &edits)?;
    drop(lock);
    edits.after.into_iter().for_each(|f| f());
    out
}

fn write(db: &Store, edits: &Edits) -> Result<(), String> {
    if edits.documents.is_empty()
        && edits.left.is_empty()
        && edits.packages.is_empty()
        && edits.plans.is_empty()
        && edits.said.is_empty()
        && edits.steps.is_empty()
    {
        return Ok(());
    }
    stop("edited");
    save(db, |tx| {
        // A save whose end was not known can count after all. Its changes are not in what these edits were read from.
        if tx.saves != edits.base {
            return Err("not saved: the tasks changed meanwhile, try again".into());
        }
        edits.left.iter().try_for_each(|task| tx.keep_task(task))?;
        for (file, document) in &edits.documents {
            tx.set_document(file, document)?;
            stop("half");
        }
        for (task, text) in &edits.packages {
            tx.set_package(task, Some(text.clone()))?;
        }
        for ((project, previous), text) in &edits.plans {
            tx.set_plan(project, *previous, text.clone())?;
            stop("half");
        }
        edits.said.iter().try_for_each(|w| tx.words(w.clone()))?;
        for (kind, key, facts) in &edits.steps {
            tx.event(kind, key, facts)?;
        }
        stop("given");
        Ok(())
    })?;
    stop("saved");
    Ok(())
}
#[cfg(test)]
use crate::board::database_tests::stop;
#[cfg(not(test))]
fn stop(_: &str) {}
pub(crate) fn save<T>(
    db: &Store,
    f: impl FnOnce(&mut Tx<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let saved = db.save(&cause(), f);
    saved.map(|(out, _)| out).map_err(|e| match e {
        SaveError::Refused(e) => e,
        SaveError::Nested => "not saved: a save inside a save".into(),
        SaveError::NotSaved(e) => format!("not saved: {e}"),
        SaveError::Unclear(e) => format!("not known if it is saved, look again: {e}"),
        SaveError::Closed => {
            "not saved: another program changed the task database. Start Nunchiro again".into()
        }
    })
}
