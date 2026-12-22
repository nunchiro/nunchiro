//! Tests only: a failing save, and a look at the files after each write.
use std::cell::{Cell, RefCell};
use std::path::Path;

#[derive(Clone, Copy, Default, PartialEq)]
pub(in crate::sessions::room) enum Save {
    #[default]
    Works,
    Fails,
    FailsAfter,
}
type Look = Box<dyn FnMut()>;
thread_local! {
    static SAVE: Cell<Save> = const { Cell::new(Save::Works) };
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
}

pub(in crate::sessions::room) fn save(mode: Save) {
    SAVE.set(mode);
}
pub(in crate::sessions::room) fn on_write(look: Option<Look>) {
    LOOK.set(look);
}
pub(super) fn wrote() {
    let look = LOOK.take();
    LOOK.set(look.map(|mut look| {
        look();
        look
    }));
}
pub(super) fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if SAVE.get() == Save::Fails {
        return Err("no space left".into());
    }
    crate::store::atomic_write(path, bytes)?;
    match SAVE.get() {
        Save::FailsAfter => Err("the folder did not sync".into()),
        _ => Ok(()),
    }
}
