//! One save of the core in the task database. Inside `together` the edits of this thread wait, and its own reads see them.
use nunchiro_store::{Cause, SaveError, Started, Store, Tx};
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeMap};

/// The edits of one save, and what may happen only after it.
#[derive(Default)]
pub(crate) struct Edits {
    pub documents: BTreeMap<&'static str, Value>,
    /// Closed tasks that left the list, whole.
    pub left: Vec<Value>,
    pub packages: BTreeMap<String, String>,
    /// Whole texts for the history.
    pub said: Vec<nunchiro_store::Words>,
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
pub(crate) fn package(db: &Store, task: &str) -> Option<String> {
    let edited = with(db, |e| e.packages.get(task).cloned()).flatten();
    edited.or_else(|| db.read().package(task).map(|text| text.to_string()))
}
/// Part of the open save, or a save of its own.
pub(crate) fn edit(db: &Store, f: impl FnOnce(&mut Edits)) -> Result<(), String> {
    let mut f = Some(f);
    if with(db, |e| f.take().map(|f| f(e))).is_none() {
        let mut edits = Edits::default();
        f.take().map(|f| f(&mut edits));
        write(db, &edits)?;
    }
    Ok(())
}
/// The first error ends the whole open save, also where its caller goes on.
pub(crate) fn fail(db: &Store, e: &str) {
    with(db, |edits| {
        edits.failed.get_or_insert_with(|| e.into());
    });
}
/// After the open save, or now when none is open.
pub(crate) fn after(db: Option<&Store>, f: impl FnOnce() + 'static) {
    let mut f = Some(f);
    if let Some(db) = db {
        with(db, |e| {
            e.after
                .extend(f.take().map(|f| Box::new(f) as Box<dyn FnOnce()>));
        });
    }
    if let Some(f) = f {
        f();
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
    OPEN.set(Some((address(db), Edits::default())));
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
    save(db, |tx| {
        edits.left.iter().try_for_each(|task| tx.keep_task(task))?;
        for (file, document) in &edits.documents {
            tx.set_document(file, document)?;
        }
        for (task, text) in &edits.packages {
            tx.set_package(task, Some(text.clone()))?;
        }
        edits.said.iter().try_for_each(|w| tx.words(w.clone()))
    })
}
pub(crate) fn save<T>(
    db: &Store,
    f: impl FnOnce(&mut Tx<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let cause = Cause {
        who: "core".into(),
        started: Started::Unknown,
        why: None,
        app: env!("CARGO_PKG_VERSION").into(),
    };
    let saved = db.save(&cause, f);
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
