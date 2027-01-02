use std::path::{Path, PathBuf};

thread_local! {
    pub(crate) static FAIL_WRITE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    /// The file, how many good tries come first, and how many tries then fail.
    pub(crate) static FAIL_READ: std::cell::RefCell<Option<(PathBuf, usize, usize)>> = const { std::cell::RefCell::new(None) };
    static REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a try was refused since the last call; `FAIL_READ` is cleared.
pub(crate) fn read_failed() -> bool {
    FAIL_READ.take();
    REFUSED.take()
}
pub(super) fn check_read(path: &Path) -> Result<(), String> {
    FAIL_READ.with_borrow_mut(|set| match set {
        Some((file, 0, left)) if file == path && *left > 0 => {
            *left -= 1;
            REFUSED.set(true);
            Err(format!("{}: test read refused", path.display()))
        }
        Some((file, good, _)) if file == path && *good > 0 => {
            *good -= 1;
            Ok(())
        }
        _ => Ok(()),
    })
}

pub(super) fn check(path: &Path) -> Result<(), String> {
    if FAIL_WRITE.with_borrow(|p| p.as_deref() == Some(path)) {
        FAIL_WRITE.set(None);
        return Err("test write refused".into());
    }
    Ok(())
}
