//! One save of the core in the task database, and its errors in words.
use nunchiro_store::{Cause, SaveError, Started, Store, Tx};

/// Takes no other lock inside `f`: the store is the last one.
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
