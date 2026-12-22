//! A room log whose writes fail, for the tests.
use std::cell::{Cell, RefCell};
use std::io::{Error, Result, Write};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fail {
    Torn,
    Sync,
    /// As `Sync`, and no cut back.
    Stuck,
}
type Look = Box<dyn FnMut()>;
thread_local! {
    static FAIL: Cell<Option<(usize, usize, Fail)>> = const { Cell::new(None) };
    static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
    pub(crate) static READS: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn fail(skip: usize, times: usize, how: Fail) {
    FAIL.set(Some((skip, times, how)));
}
pub(crate) fn heal() {
    FAIL.set(None);
}
pub(super) fn cut() -> Result<()> {
    match FAIL.get() {
        Some((0, _, Fail::Stuck)) => Err(Error::other("the log cannot be cut")),
        _ => Ok(()),
    }
}
pub(super) fn write(file: &mut std::fs::File, line: &[u8]) -> Result<()> {
    let Some((skip, times, how)) = FAIL.get() else {
        return Ok(());
    };
    if skip > 0 {
        FAIL.set(Some((skip - 1, times, how)));
        return Ok(());
    }
    FAIL.set((times > 1).then_some((0, times - 1, how)));
    let end = match how {
        Fail::Torn => line.len() / 2,
        _ => line.len(),
    };
    file.write_all(&line[..end])?;
    Err(Error::other("no space left"))
}
pub(super) fn counted(of_a_question: bool) {
    if of_a_question {
        wrote();
    }
}
pub(crate) fn on_write(look: Option<Look>) {
    LOOK.set(look);
}
pub(crate) fn wrote() {
    let look = LOOK.take();
    LOOK.set(look.map(|mut look| {
        look();
        look
    }));
}
